//! ZIP containers: bytes in, entries out, and entries in, bytes out ([`write`]),
//! with no PDF vocabulary anywhere.
//!
//! Feature documentation: `docs/features/cbz.md`.
//!
//! A CBZ is a ZIP of page images and an XPS document is an OPC package, which
//! is also a ZIP, so this is a leaf crate rather than a module in whatever
//! opens the first of them. It knows about APPNOTE 6.3.10 and nothing else: no
//! catalog, no page tree, no image format, no idea what any entry is *for*.
//! Deciding which entries are pages is the facade's job (ruling 8), and this
//! crate would be wrong to have an opinion.
//!
//! # The three things it is worth knowing before reading further
//!
//! **The central directory wins, and the local header is consulted for one
//! thing.** [`Archive::read`] computes where an entry's data starts from the
//! local header — it must, because the local extra field may be a different
//! length from the central one — and takes the CRC, the sizes, the method and
//! the flags from the central directory. A local header that disagrees is
//! recorded as [`Warning::LocalHeaderDisagrees`] and not followed. The reason
//! is not a preference for one record over another: an entry written with
//! general-purpose bit 3 set has **zeros** in its local header by design
//! (APPNOTE 4.3.9), because its producer did not know the sizes when it wrote
//! them, so "the local header disagrees" is the *normal* state of a streamed
//! entry and a reader that followed it would refuse every one of them.
//!
//! **Deflated entries go through [`tinker_pdf_filters::inflate_raw`] and never
//! through `flate_decode`.** Method 8 is RFC 1951 with no wrapper by
//! definition (APPNOTE 4.4.5), so a caller here knows a priori what it holds;
//! the sniffing door treats raw DEFLATE as a *fallback* and would raise a
//! [`Warning::Inflate`] carrying `RawDeflateFallback` on every deflated entry
//! of every archive, which is why gap 29 made the raw door public in its own
//! milestone before this one existed. `no_deflated_entry_is_read_through_the
//! _sniffing_door` is the tripwire: the wrong door is visible from outside
//! this crate, so a later refactor cannot quietly take it.
//!
//! **Every entry is checksummed, and an entry that cannot be is refused.**
//! Gap 29's design copies image bytes verbatim into a PDF stream, so nothing
//! in this engine ever looks at them again — the archive's CRC is the only
//! integrity evidence that will ever exist for them, and a CRC read and not
//! compared is gap 16's `let (gray, _) = ccitt_decode(...)` with a checksum.
//! An entry whose checksum the archive never recorded (the recovery route,
//! with an unsigned data descriptor) is listed so the count stays honest and
//! refused at [`Archive::read`], because handing back unchecked bytes is the
//! one answer this crate may not give.
//!
//! # The ladder
//!
//! The central directory is the route. When there is no end-of-central-
//! directory record, or its offsets do not land on `PK\x01\x02`, the archive
//! is recovered by scanning for local file headers — the posture
//! `tinker-pdf-cos` already takes for a damaged cross-reference table, and for
//! the same reason: a truncated archive still holds the entries it has.
//! [`Archive::route`] says which was used and [`Warning`] records why.

#![forbid(unsafe_code)]

mod cp437;
mod dir;
mod le;
pub mod limits;
mod local;
mod ranges;
mod scan;
pub mod write;

#[cfg(test)]
mod build;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;

use tinker_pdf_filters::{crc32, inflate_raw, Limits as InflateLimits};

#[doc(hidden)]
pub use ranges::Ranges;
pub use tinker_pdf_filters::Warning as InflateWarning;

use ranges::{Bytes, Short, Span};

/// Resource ceilings, defaulting to the constants in [`limits`].
///
/// Separate fields rather than one number because they bound different things
/// and one of them is a **total**: [`Limits::max_inflated_total`] is spent
/// across every entry of an archive and never refunded, and
/// [`Limits::max_entry_bytes`] bounds one entry and is not that total. Reading
/// the second as the first is the mistake `MAX_SCRIPT_TOTAL` and
/// `MAX_TILE_WORK` each exist to name.
///
/// ```
/// # let zip = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\0\0\x0F\0\0\0\x05\0\0\0a.txtPai\
/// #     d on 9 MarchPK\x03\x04\x14\0\0\0\x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\
/// #     \0b.txtK\xAATpLI\xD4QH\"\x93\x06\0PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\
/// #     \0\0\x0F\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0a.txtPK\x01\x02\x14\0\x14\0\0\0\
/// #     \x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\02\0\0\0b.t\
/// #     xtPK\x05\x06\0\0\0\0\x02\0\x02\0f\0\0\0b\0\0\0\0\0";
/// use tinker_pdf_zip::{Archive, EntryError, Limits};
///
/// // `zip` has a stored entry of 15 bytes and a deflated one that inflates to 64.
/// let limits = Limits { max_inflated_total: 50, ..Limits::DEFAULT };
/// let mut archive = Archive::open(zip, &limits)?;
/// assert_eq!(archive.limits(), &limits);
/// assert_eq!(archive.read(1), Err(EntryError::ArchiveBudgetSpent));
/// // Nothing is inflated for the other.
/// assert_eq!(archive.read(0).map(|data| data.len()), Ok(15));
/// # Ok::<(), tinker_pdf_zip::ArchiveError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Entries enumerated from either route. See [`limits::MAX_ZIP_ENTRIES`].
    pub max_entries: usize,
    /// Bytes one entry may inflate to. **Not the total.** See
    /// [`limits::MAX_ZIP_ENTRY_BYTES`].
    pub max_entry_bytes: usize,
    /// Bytes one archive may inflate, across every entry. See
    /// [`limits::MAX_ZIP_INFLATED`].
    pub max_inflated_total: usize,
    /// Decoded bytes of one entry name; longer names truncate and warn. See
    /// [`limits::MAX_ZIP_NAME_LEN`].
    pub max_name_len: usize,
}

impl Limits {
    /// The constants in [`limits`], which is what [`Default`] hands back.
    pub const DEFAULT: Self = Self {
        max_entries: limits::MAX_ZIP_ENTRIES,
        max_entry_bytes: limits::MAX_ZIP_ENTRY_BYTES,
        max_inflated_total: limits::MAX_ZIP_INFLATED,
        max_name_len: limits::MAX_ZIP_NAME_LEN,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Where an archive's entry list came from.
///
/// ```
/// # let zip = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\0\0\x0F\0\0\0\x05\0\0\0a.txtPai\
/// #     d on 9 MarchPK\x03\x04\x14\0\0\0\x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\
/// #     \0b.txtK\xAATpLI\xD4QH\"\x93\x06\0PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\
/// #     \0\0\x0F\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0a.txtPK\x01\x02\x14\0\x14\0\0\0\
/// #     \x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\02\0\0\0b.t\
/// #     xtPK\x05\x06\0\0\0\0\x02\0\x02\0f\0\0\0b\0\0\0\0\0";
/// use tinker_pdf_zip::{Archive, Limits, Route};
///
/// // `zip` without the directory at its end, as a download that broke off leaves it.
/// let mut archive = Archive::open(&zip[..98], &Limits::DEFAULT)?;
/// assert_eq!(archive.route(), Route::LocalHeaderScan);
/// assert_eq!(archive.entries().len(), 2);
/// assert_eq!(archive.read(0).as_deref(), Ok(&b"Paid on 9 March"[..]));
/// # Ok::<(), tinker_pdf_zip::ArchiveError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    /// The end-of-central-directory record and the directory it points at.
    CentralDirectory,
    /// Local file headers, found by scanning. The recovery rung.
    LocalHeaderScan,
}

/// How an entry's data is stored (APPNOTE 4.4.5).
///
/// ```
/// # let zip = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\0\0\x0F\0\0\0\x05\0\0\0a.txtPai\
/// #     d on 9 MarchPK\x03\x04\x14\0\0\0\x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\
/// #     \0b.txtK\xAATpLI\xD4QH\"\x93\x06\0PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\
/// #     \0\0\x0F\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0a.txtPK\x01\x02\x14\0\x14\0\0\0\
/// #     \x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\02\0\0\0b.t\
/// #     xtPK\x05\x06\0\0\0\0\x02\0\x02\0f\0\0\0b\0\0\0\0\0";
/// # let mut zip = zip.to_vec();
/// # zip[108] = 14;
/// use tinker_pdf_zip::{Archive, EntryError, Limits, Method};
///
/// // `zip` says of its first entry that it is in LZMA, which `read` has no decoder for.
/// let mut archive = Archive::open(zip, &Limits::DEFAULT)?;
/// let methods: Vec<Method> = archive.entries().iter().map(|entry| entry.method).collect();
/// assert_eq!(methods, [Method::Other(14), Method::Deflated]);
/// assert_eq!(archive.read(0), Err(EntryError::UnsupportedMethod(14)));
/// # Ok::<(), tinker_pdf_zip::ArchiveError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Method {
    /// Method 0: the data is the entry, uncompressed.
    Stored,
    /// Method 8: raw DEFLATE, RFC 1951, no wrapper.
    Deflated,
    /// Anything else — shrink, implode, bzip2, LZMA, Zstandard. Named rather
    /// than collapsed, so a refusal can say which.
    ///
    /// `Other(14)` is LZMA, `Other(12)` bzip2 and `Other(93)` Zstandard, and
    /// they are the ones of these a caller can have read:
    /// [`Archive::read_coded`] reads their framing and takes the decoder this
    /// crate does not carry (see [`LZMA`], [`BZIP2`] and [`ZSTANDARD`]), and
    /// [`Archive::read_with`] does the same for method 14 alone.
    /// [`Archive::read`] still refuses all three by number.
    Other(u16),
}

/// APPNOTE 4.4.5's code for LZMA, one of the [`Method::Other`]s a caller can
/// have read through [`Archive::read_coded`] or [`Archive::read_with`].
pub const LZMA: u16 = 14;

/// APPNOTE 4.4.5's code for bzip2, a [`Method::Other`] a caller can have read
/// through [`Archive::read_coded`].
pub const BZIP2: u16 = 12;

/// APPNOTE 4.4.5's code for Zstandard, a [`Method::Other`] a caller can have
/// read through [`Archive::read_coded`]. APPNOTE 6.3.7 first gave Zstandard
/// method 20 and 6.3.8 moved it here to resolve a conflict; 4.4.5 now lists
/// 20 as "deprecated (use method 93 for zstd)", and 20 stays refused by
/// number.
pub const ZSTANDARD: u16 = 93;

/// An entry coded with a method whose framing this crate reads and whose
/// decoder it does not carry, handed to the decoder [`Archive::read_coded`]
/// takes.
///
/// One variant per method this crate knows the *framing* of, because that is
/// the part that is ZIP's: APPNOTE 5.8.8's header on an LZMA entry is read
/// here, and bzip2 and Zstandard entries have no framing at all — the data of
/// each is a whole stream of its format, `BZh` and all, or frames and all. Everything else ZIP asks of an entry — the ceiling,
/// the total, the produced length and the CRC-32 — is enforced by
/// [`Archive::read_coded`] around the decoder, exactly as for method 14.
/// `#[non_exhaustive]`, so a method added later is not a break.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Coded<'a> {
    /// Method 14, with APPNOTE 5.8.8's header read and checked.
    Lzma(LzmaStream<'a>),
    /// Method 12: a bzip2 stream, exactly the entry's compressed size.
    Bzip2 {
        /// The entry's data, from the end of its local header to its
        /// compressed size.
        stream: &'a [u8],
        /// The declared uncompressed size, bounded and charged exactly as
        /// [`LzmaStream::unpacked`] is.
        unpacked: usize,
    },
    /// Method 93: Zstandard frames, exactly the entry's compressed size.
    Zstandard {
        /// The entry's data, from the end of its local header to its
        /// compressed size.
        stream: &'a [u8],
        /// The declared uncompressed size, bounded and charged exactly as
        /// [`LzmaStream::unpacked`] is.
        unpacked: usize,
    },
}

impl Coded<'_> {
    /// The APPNOTE 4.4.5 method this entry was coded with.
    #[must_use]
    pub fn method(&self) -> u16 {
        match self {
            Coded::Lzma(_) => LZMA,
            Coded::Bzip2 { .. } => BZIP2,
            Coded::Zstandard { .. } => ZSTANDARD,
        }
    }

    /// The declared uncompressed size, already bounded by
    /// [`Limits::max_entry_bytes`] and charged against
    /// [`Limits::max_inflated_total`]: the decoder's ceiling.
    #[must_use]
    pub fn unpacked(&self) -> usize {
        match self {
            Coded::Lzma(stream) => stream.unpacked,
            Coded::Bzip2 { unpacked, .. } | Coded::Zstandard { unpacked, .. } => *unpacked,
        }
    }
}

/// A method-14 entry with APPNOTE 5.8.8's header read and checked, handed to
/// the decoder a caller passes [`Archive::read_with`].
///
/// # Why the decoder is the caller's and the header is this crate's
///
/// This crate's one dependency is `tinker-pdf-filters`, and the LZMA range
/// decoder lives in `tinker-pdf-archive`, where 7z needed it first. A second
/// leaf-to-leaf edge for one compression method would be an architecture
/// amendment bought for a fraction of one format, and the facade already
/// depends on both — so the decode is handed in rather than depended on.
///
/// What stays here is everything that is *ZIP*: 5.8.8's header, which is a
/// ZIP framing and not part of LZMA, the per-entry ceiling, the archive's
/// total, the produced length and the CRC-32. A decoder that is wrong about a
/// single byte fails the archive's own checksum inside [`Archive::read_with`],
/// so the format adjudicates the decoder exactly as a 7z's does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LzmaStream<'a> {
    /// The `lc`/`lp`/`pb` byte, the first of 5.8.8's five property bytes,
    /// already known to be below 225 — the range `(pb * 5 + lp) * 9 + lc`
    /// can reach.
    pub properties: u8,
    /// The dictionary size, the other four property bytes, little-endian.
    /// Carried, not enforced: a decoder whose window is its whole output has
    /// no use for it, and a distance past it is still caught as one past the
    /// output.
    pub dictionary_size: u32,
    /// The range-coded stream after the nine header bytes.
    pub stream: &'a [u8],
    /// The entry's declared uncompressed size, **already bounded** by
    /// [`Limits::max_entry_bytes`] and **already charged** against
    /// [`Limits::max_inflated_total`]. It is the decoder's ceiling, and the
    /// length the output is then checked against.
    pub unpacked: usize,
}

/// APPNOTE 5.8.8's header on a method-14 entry: two version bytes, a two-byte
/// properties size, and then that many property bytes.
const LZMA_HEADER: usize = 4;
/// 5.8.8: LZMA's properties are five bytes, one for `lc`/`lp`/`pb` and four
/// for the dictionary size. A different size is a different coder (LZMA2
/// carries one byte) or a damaged header, and either way not this one.
const LZMA_PROPERTIES: usize = 5;

/// Reads 5.8.8's header off the front of a method-14 entry's data.
///
/// The two version bytes name the LZMA SDK the producer used and are
/// informational — CPython writes 9.4, 7-Zip its own — so they are skipped
/// rather than judged.
fn lzma_header(data: &[u8], unpacked: usize) -> Result<LzmaStream<'_>, EntryError> {
    let size = le::u16le(data, 2).ok_or(EntryError::LzmaHeader)?;
    if usize::from(size) != LZMA_PROPERTIES {
        return Err(EntryError::LzmaHeader);
    }
    let properties = *data.get(LZMA_HEADER).ok_or(EntryError::LzmaHeader)?;
    // `(pb * 5 + lp) * 9 + lc` with each at its format maximum is 224.
    if properties >= 9 * 5 * 5 {
        return Err(EntryError::LzmaHeader);
    }
    let dictionary_size = le::u32le(data, LZMA_HEADER + 1).ok_or(EntryError::LzmaHeader)?;
    let stream = data
        .get(LZMA_HEADER + LZMA_PROPERTIES..)
        .ok_or(EntryError::LzmaHeader)?;
    Ok(LzmaStream {
        properties,
        dictionary_size,
        stream,
        unpacked,
    })
}

impl Method {
    /// APPNOTE 4.4.5's compression method, as a value rather than a number.
    ///
    /// Every method but the two this build reads keeps its code, so a refusal
    /// can name it: "method 14" tells a reader the archive used LZMA, where a
    /// bare "unsupported" tells them nothing they can act on.
    pub(crate) const fn from_code(code: u16) -> Method {
        match code {
            0 => Method::Stored,
            8 => Method::Deflated,
            other => Method::Other(other),
        }
    }
}

/// One entry of the archive's directory.
///
/// **Every number here is a claim the archive made**, and none of them is
/// trusted to be true: [`Archive::read`] bounds the declared size before it
/// inflates anything, and checks both the produced length and the CRC against
/// what was declared before it returns a byte.
///
/// ```
/// # let zip = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\0\0\x0F\0\0\0\x05\0\0\0a.txtPai\
/// #     d on 9 MarchPK\x03\x04\x14\0\0\0\x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\
/// #     \0b.txtK\xAATpLI\xD4QH\"\x93\x06\0PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\
/// #     \0\0\x0F\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0a.txtPK\x01\x02\x14\0\x14\0\0\0\
/// #     \x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\02\0\0\0b.t\
/// #     xtPK\x05\x06\0\0\0\0\x02\0\x02\0f\0\0\0b\0\0\0\0\0";
/// use tinker_pdf_zip::{Archive, Entry, Limits};
///
/// let archive = Archive::open(zip, &Limits::DEFAULT)?;
/// let entry: &Entry = &archive.entries()[1];
/// assert_eq!((entry.name.as_str(), entry.index), ("b.txt", 1));
/// assert_eq!((entry.compressed_size, entry.uncompressed_size), (13, 64));
/// assert!(!entry.is_directory() && !entry.encrypted);
/// # Ok::<(), tinker_pdf_zip::ArchiveError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The stored path, decoded as UTF-8 under general-purpose bit 11 and as
    /// CP437 otherwise (APPNOTE D.1), truncated at
    /// [`Limits::max_name_len`]. Separators are `/` per 4.4.17.1; this crate
    /// neither normalises the path nor resolves `..`, because it never touches
    /// a filesystem and inventing a canonical form would be a claim about one.
    pub name: String,
    pub method: Method,
    /// The CRC-32 of the uncompressed data, or `None` when the archive never
    /// recorded one this crate could find — the recovery route with an
    /// unsigned data descriptor. Such an entry is refused rather than read.
    pub crc: Option<u32>,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    /// General-purpose bit 0. The entry is refused at [`Archive::read`]:
    /// neither ZipCrypto nor the AES extensions are in scope, and both are
    /// named non-goals in gap 29.
    pub encrypted: bool,
    /// General-purpose bit 3: the sizes and CRC follow the data rather than
    /// preceding it.
    pub streamed: bool,
    /// Where the local file header sits. Not the data — the data starts after
    /// the header's own name and extra fields.
    pub header_offset: u64,
    /// Position in the directory, which is the archive's own order. Ties in
    /// any sort a caller applies break on this, so the order is total.
    pub index: usize,
}

impl Entry {
    /// A directory entry rather than a file: 4.4.17.1 says a stored path that
    /// ends in `/` is one.
    #[must_use]
    pub fn is_directory(&self) -> bool {
        self.name.ends_with('/')
    }

    /// Its checksum, or why a read refuses it by this record alone: that it is encrypted, or
    /// has no checksum, or is of a method that is neither of the two read here nor one that
    /// the caller `accepts`.
    fn admitted(&self, accepts: &[u16]) -> Result<u32, EntryError> {
        if self.encrypted {
            return Err(EntryError::Encrypted);
        }
        let crc = self.crc.ok_or(EntryError::NoChecksum)?;
        match self.method {
            Method::Other(m) if !accepts.contains(&m) => Err(EntryError::UnsupportedMethod(m)),
            _ => Ok(crc),
        }
    }

    /// How many bytes it may inflate to.
    ///
    /// The declared size is **bounded before it is believed**. It is used
    /// as the decode's ceiling and as the charge against the total, and
    /// never as a length to allocate: a 4 GB declaration costs a refusal
    /// here rather than 4 GB of `Vec`.
    fn permitted(&self, limits: &Limits) -> Result<usize, EntryError> {
        let declared = usize::try_from(self.uncompressed_size).unwrap_or(usize::MAX);
        match declared < limits.max_entry_bytes {
            true => Ok(declared),
            false => Err(EntryError::EntryTooLarge),
        }
    }
}

/// What reading a ZIP tolerated, as data rather than a log line (ruling 10).
///
/// The set is closed and each variant is recorded **at most once per
/// archive**: an archive of two hundred entries with two hundred disagreeing
/// local headers yields one [`Warning::LocalHeaderDisagrees`], not two
/// hundred. That is the same contract `tinker_pdf_filters::Warning` carries,
/// and it is what keeps "it opened" and "it opened cleanly" distinguishable
/// for a format whose entry count is chosen by the file.
///
/// ```
/// # let zip = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\0\0\x0F\0\0\0\x05\0\0\0a.txtPai\
/// #     d on 9 MarchPK\x03\x04\x14\0\0\0\x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\
/// #     \0b.txtK\xAATpLI\xD4QH\"\x93\x06\0PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\
/// #     \0\0\x0F\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0a.txtPK\x01\x02\x14\0\x14\0\0\0\
/// #     \x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\02\0\0\0b.t\
/// #     xtPK\x05\x06\0\0\0\0\x02\0\x02\0f\0\0\0b\0\0\0\0\0";
/// use tinker_pdf_zip::{Archive, Limits, Warning};
///
/// // `zip` without the directory at its end.
/// let archive = Archive::open(&zip[..98], &Limits::DEFAULT)?;
/// let told = [Warning::NoEndOfCentralDirectory, Warning::RecoveredFromLocalHeaders];
/// assert_eq!(archive.warnings(), told);
/// # Ok::<(), tinker_pdf_zip::ArchiveError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Warning {
    /// No end-of-central-directory record was found anywhere in the last
    /// 64 KiB plus the record's own length, which is as far as a comment can
    /// legally push it.
    ///
    /// Remedy: look whether every file is there: the archive may be cut short.
    NoEndOfCentralDirectory,
    /// The record was found and the directory it named was not there: an
    /// offset past the archive, or one that does not land on `PK\x01\x02`.
    /// A self-extracting archive with a stub in front of it lands here, since
    /// every offset in it is short by the length of the stub.
    ///
    /// Remedy: look whether every file is there, and pack them again.
    CentralDirectoryUnreadable,
    /// The entry list was recovered by scanning for local file headers. The
    /// route, named, rather than left to be inferred from the two above.
    ///
    /// Remedy: look whether every file is there, and pack them again.
    RecoveredFromLocalHeaders,
    /// The end-of-central-directory record's entry count is not the number of
    /// records the directory actually holds. The records win; the count is a
    /// claim a 22-byte record can make about four billion entries.
    ///
    /// Remedy: none is needed: the files that are there are listed.
    EntryCountDisagrees,
    /// A local file header's method, flags, CRC or sizes differ from the
    /// central directory's. The central directory was followed.
    ///
    /// Remedy: none is needed where the files read as they should. Otherwise
    /// pack them again.
    LocalHeaderDisagrees,
    /// A data descriptor was absent from where the entry's own length says it
    /// is, or disagreed with the central directory. The central directory was
    /// followed.
    ///
    /// Remedy: none is needed where the files read as they should. Otherwise
    /// pack them again.
    DataDescriptorDisagrees,
    /// A deflate stream ended somewhere other than the compressed size the
    /// directory declared. The stream's own end was used, because a DEFLATE
    /// stream says where it stops and a directory record only claims to.
    ///
    /// Remedy: none is needed: the file is checked against its own sum.
    CompressedSizeDisagrees,
    /// General-purpose bit 11 said the name is UTF-8 and it was not valid
    /// UTF-8; it was read as CP437 instead.
    ///
    /// Remedy: none is needed for what the files hold. The order of the pages
    /// goes by their names.
    NameNotUtf8,
    /// A name longer than [`Limits::max_name_len`] was truncated. The entry is
    /// kept: dropping it would drop a page and renumber every page after it.
    ///
    /// Remedy: give the files shorter names, where the order of the pages goes
    /// by them.
    NameTruncated,
    /// What the inflater reported, carried verbatim.
    ///
    /// On a healthy archive this never appears, which is what makes it a
    /// tripwire as well as a record: `RawDeflateFallback` here would mean this
    /// crate had been rewired to `flate_decode`, and `OutputCapHit` would mean
    /// an entry produced more than it declared.
    Inflate(InflateWarning),
}

/// Why a whole archive was refused.
///
/// Each of these is a refusal **by name**, which is gap 29's feature rather
/// than its absence: "this is a comic archive and here is why I will not open
/// it" is a different sentence from "this is not a document", and a host shows
/// different things for them.
///
/// ```
/// # let zip = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\0\0\x0F\0\0\0\x05\0\0\0a.txtPai\
/// #     d on 9 MarchPK\x03\x04\x14\0\0\0\x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\
/// #     \0b.txtK\xAATpLI\xD4QH\"\x93\x06\0PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\
/// #     \0\0\x0F\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0a.txtPK\x01\x02\x14\0\x14\0\0\0\
/// #     \x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\02\0\0\0b.t\
/// #     xtPK\x05\x06\0\0\0\0\x02\0\x02\0f\0\0\0b\0\0\0\0\0";
/// use tinker_pdf_zip::{Archive, ArchiveError, Limits};
///
/// let why = |bytes: &[u8], limits: &Limits| Archive::open(bytes, limits).err();
/// assert_eq!(why(zip, &Limits::DEFAULT), None);
/// assert_eq!(why(b"%PDF-1.7", &Limits::DEFAULT), Some(ArchiveError::NotAZip));
/// let one = Limits { max_entries: 1, ..Limits::DEFAULT };
/// assert_eq!(why(zip, &one), Some(ArchiveError::TooManyEntries));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArchiveError {
    /// Not a ZIP at all: no end-of-central-directory record and no local file
    /// header anywhere in the bytes.
    ///
    /// Remedy: look at what the file is: it is no ZIP archive.
    NotAZip,
    /// ZIP structure is present and nothing could be recovered from it.
    ///
    /// Remedy: get the archive again from where it came.
    Damaged,
    /// Spanned or multi-disk. A disk number other than zero refuses the
    /// archive rather than reading the fragment that happens to be here.
    ///
    /// Remedy: put the parts together with the program that split them, and
    /// give the whole archive.
    MultiDisk,
    /// A Zip64 locator or record declares a size or offset the archive cannot
    /// contain, or one this platform's `usize` cannot hold.
    ///
    /// Remedy: get the archive again from where it came: this copy is damaged.
    Zip64OutOfBounds,
    /// More entries than [`Limits::max_entries`]. The archive is refused
    /// rather than truncated to the cap: a truncated entry list is a document
    /// with pages missing from the end and nothing saying so.
    ///
    /// Remedy: raise `Limits::max_entries`, for a document `zip.max_entries`,
    /// of `OpenOptions::limits`, or pack fewer files.
    TooManyEntries,
}

impl fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self {
            Self::NotAZip => "not a ZIP archive",
            Self::Damaged => "ZIP structure found, no entries recoverable",
            Self::MultiDisk => "spanned or multi-disk archive",
            Self::Zip64OutOfBounds => "a Zip64 value the archive cannot contain",
            Self::TooManyEntries => "more entries than the cap allows",
        };
        f.write_str(what)
    }
}

impl std::error::Error for ArchiveError {}

/// Why one entry was refused.
///
/// A refusal here is per-entry and leaves the rest of the archive alone: gap
/// 29 refuses an archive of a hundred JPEGs and one GIF at the *page* level,
/// because refusing the archive would throw away a hundred readable pages.
///
/// Remedy: get the archive again from where it came: this copy is damaged.
///
/// ```
/// # let zip = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\0\0\x0F\0\0\0\x05\0\0\0a.txtPai\
/// #     d on 9 MarchPK\x03\x04\x14\0\0\0\x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\
/// #     \0b.txtK\xAATpLI\xD4QH\"\x93\x06\0PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\
/// #     \0\0\x0F\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0a.txtPK\x01\x02\x14\0\x14\0\0\0\
/// #     \x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\02\0\0\0b.t\
/// #     xtPK\x05\x06\0\0\0\0\x02\0\x02\0f\0\0\0b\0\0\0\0\0";
/// use tinker_pdf_zip::{Archive, EntryError, Limits};
///
/// // One byte of the first entry's data is another than was packed.
/// let mut damaged = zip.to_vec();
/// damaged[35] = b'S';
/// let mut archive = Archive::open(damaged, &Limits::DEFAULT)?;
/// assert!(matches!(archive.read(0), Err(EntryError::ChecksumMismatch { .. })));
/// // The entry beside it is as good as it was.
/// assert_eq!(archive.read(1).map(|data| data.len()), Ok(64));
/// # Ok::<(), tinker_pdf_zip::ArchiveError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EntryError {
    /// No entry with that index. A caller's bug rather than a file's.
    ///
    /// Remedy: ask for an entry that the archive lists. Entries count from 0.
    NoSuchEntry,
    /// General-purpose bit 0. ZipCrypto and the AES extensions are non-goals.
    ///
    /// Remedy: unpack the archive with the program that has its password, and
    /// pack the files without one.
    Encrypted,
    /// A compression method other than stored or deflated, named — or method
    /// 14, 12 or 93 through [`Archive::read`], which carries no decoder for
    /// any of them, and 12 or 93 through [`Archive::read_with`], whose
    /// decoder is LZMA's alone.
    ///
    /// Remedy: pack the files again with deflate, which every ZIP program has.
    UnsupportedMethod(u16),
    /// A method-14 entry whose APPNOTE 5.8.8 header is not one an LZMA
    /// decoder can start from: shorter than its nine bytes, a properties size
    /// other than five, or a `lc`/`lp`/`pb` byte outside the range the format
    /// can encode (or, from the decoder, one whose `lc + lp` is past 4).
    ///
    /// Its own name rather than [`EntryError::Corrupt`], because the header
    /// is where a wrong offset or a different coder shows first, and "the
    /// LZMA header is damaged" is a sentence about the archive where
    /// "corrupt" is a sentence about the stream.
    LzmaHeader,
    /// The archive recorded no CRC for this entry that could be found, so
    /// there is nothing to check the bytes against and they are not handed
    /// back unchecked.
    NoChecksum,
    /// The local file header the directory pointed at is not there.
    LocalHeaderLost,
    /// The entry's data runs past the end of the archive, or its deflate
    /// stream ended in the middle of a block.
    Truncated,
    /// The deflate stream was structurally invalid.
    Corrupt,
    /// A method-12 or method-93 stream asking for a feature of its own format
    /// that the decoder handed to [`Archive::read_coded`] refuses by name —
    /// see [`MethodFeature`].
    ///
    /// Its own variant rather than [`EntryError::Corrupt`], for
    /// [`EntryError::LzmaHeader`]'s reason and a stronger one: the stream may
    /// be perfectly well formed, and "corrupt" would tell a host the entry is
    /// broken when it is only something this build does not read.
    ///
    /// Remedy: pack the files again with deflate, which every ZIP program has.
    UnsupportedFeature(MethodFeature),
    /// The stream had more to give than the entry's declared uncompressed
    /// size. The declaration is what bounded the decode, so the excess is
    /// evidence the declaration was a lie rather than a size to allocate for.
    OversizedStream { declared: u64 },
    /// What came out is not the length that was declared.
    SizeMismatch { declared: u64, produced: u64 },
    /// The CRC-32 of the data is not the one the archive recorded. **The
    /// entry is refused, not warned about**: this is the only check that is ever
    /// made of bytes that are passed through untouched.
    ChecksumMismatch { declared: u32, computed: u32 },
    /// The entry's declared size is at or past [`Limits::max_entry_bytes`], so
    /// it was refused before anything was inflated. Per-entry, and not the
    /// archive's total.
    ///
    /// Remedy: raise `Limits::max_entry_bytes`, for a document
    /// `zip.max_entry_bytes`, of `OpenOptions::limits`, where the archive comes
    /// from somebody who is trusted.
    EntryTooLarge,
    /// [`Limits::max_inflated_total`] is spent. The archive's total, which a
    /// per-entry cap is not.
    ///
    /// Remedy: raise `Limits::max_inflated_total`, for a document
    /// `zip.max_inflated_total`, of `OpenOptions::limits`, where the archive
    /// comes from somebody who is trusted.
    ArchiveBudgetSpent,
}

impl fmt::Display for EntryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchEntry => f.write_str("no entry with that index"),
            Self::Encrypted => f.write_str("encrypted entry"),
            Self::UnsupportedMethod(m) => write!(f, "compression method {m} is not read here"),
            Self::LzmaHeader => f.write_str("the entry's LZMA header (APPNOTE 5.8.8) is damaged"),
            Self::NoChecksum => f.write_str("no CRC-32 was recorded for this entry"),
            Self::LocalHeaderLost => f.write_str("no local file header where the directory said"),
            Self::Truncated => f.write_str("the entry's data ends before the entry does"),
            Self::Corrupt => f.write_str("the deflate stream is structurally invalid"),
            Self::UnsupportedFeature(feature) => write!(f, "{feature}, which is not read here"),
            Self::OversizedStream { declared } => {
                write!(
                    f,
                    "the stream produces more than the {declared} bytes declared"
                )
            }
            Self::SizeMismatch { declared, produced } => {
                write!(f, "declared {declared} bytes, produced {produced}")
            }
            Self::ChecksumMismatch { declared, computed } => {
                write!(
                    f,
                    "CRC-32 {computed:#010x}, the archive says {declared:#010x}"
                )
            }
            Self::EntryTooLarge => f.write_str("the entry is past the per-entry ceiling"),
            Self::ArchiveBudgetSpent => f.write_str("the archive's inflation total is spent"),
        }
    }
}

impl std::error::Error for EntryError {}

/// A feature of a compression method's own format that a decoder refuses by
/// name: the entry asks for something this build does not read, rather than
/// being damaged. Carried by [`EntryError::UnsupportedFeature`].
///
/// This crate frames methods 12 and 93 and decodes neither, so the names are
/// the caller's decoder's to give; they live here because a ZIP entry's
/// refusal is spoken in this crate's vocabulary.
///
/// ```
/// use tinker_pdf_zip::MethodFeature;
///
/// // Which method an entry is in whose decoder stopped at the feature.
/// assert_eq!(MethodFeature::Bzip2Randomised.method(), 12);
/// assert_eq!(MethodFeature::ZstandardDictionary.method(), 93);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MethodFeature {
    /// A Zstandard frame (method 93) whose header names a dictionary — RFC
    /// 8878 §3.1.1.1.3's `Dictionary_ID`. APPNOTE gives a ZIP nowhere to
    /// carry one, so no reader of the archive alone can decode the entry.
    ZstandardDictionary,
    /// A bzip2 block (method 12) with its randomised bit set, which bzip2
    /// 0.9.0 alone wrote and nothing has written since 0.9.5.
    Bzip2Randomised,
}

impl MethodFeature {
    /// The APPNOTE 4.4.5 method the feature belongs to.
    #[must_use]
    pub fn method(self) -> u16 {
        match self {
            MethodFeature::ZstandardDictionary => ZSTANDARD,
            MethodFeature::Bzip2Randomised => BZIP2,
        }
    }
}

impl fmt::Display for MethodFeature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            MethodFeature::ZstandardDictionary => "a Zstandard frame that names a dictionary",
            MethodFeature::Bzip2Randomised => "a randomised bzip2 block",
        })
    }
}

/// The total, spent and never refunded.
///
/// A per-entry ceiling times an entry count the file chose is not a bound,
/// which is `5adf502`'s finding restated for a format that needs no nesting to
/// be dangerous. What is charged is what an entry was **permitted** to
/// produce, decided before it is read: a permit is the number of bytes this
/// crate has undertaken to hand back, and an entry that was allowed a
/// gigabyte has cost the archive a gigabyte whether or not it delivered one.
/// Charging what happened to arrive instead would let a file ask for the
/// budget over and over by delivering nothing.
///
/// Nothing is refunded, including by an entry that is then refused: a bomb
/// that fails its checksum has still been read.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Budget {
    spent: usize,
    cap: usize,
}

impl Budget {
    /// What is left, which is what a decode may be offered rather than what it
    /// would like. Offering a ceiling the total cannot cover would inflate
    /// bytes that are then refused, which is the work the cap exists to
    /// prevent being done anyway.
    pub(crate) fn remaining(&self) -> usize {
        self.cap.saturating_sub(self.spent)
    }

    pub(crate) fn spend(&mut self, permit: usize) -> Result<(), EntryError> {
        let after = self.spent.checked_add(permit);
        match after {
            Some(after) if after <= self.cap => {
                self.spent = after;
                Ok(())
            }
            _ => Err(EntryError::ArchiveBudgetSpent),
        }
    }
}

/// Warnings, deduplicated, in first-occurrence order — and the steps a
/// listing took, which ride the same accumulator every route is handed
/// (`docs/design/resource-exhaustion.md`, "The counters").
#[derive(Clone, Debug, Default)]
pub(crate) struct Warnings {
    list: Vec<Warning>,
    steps: u64,
}

impl Warnings {
    pub(crate) fn push(&mut self, w: Warning) {
        if !self.list.contains(&w) {
            self.list.push(w);
        }
    }

    /// `n` steps more, saturating.
    pub(crate) fn step(&mut self, n: usize) {
        self.steps = self
            .steps
            .saturating_add(u64::try_from(n).unwrap_or(u64::MAX));
    }
}

/// A ZIP archive's directory, read; its entries, not yet.
///
/// Opening walks the directory and decodes the names. It inflates nothing,
/// except in the recovery route where a streamed entry's extent cannot be
/// known any other way, so opening a 700 MB archive costs the directory and
/// not the archive.
///
/// ```
/// # let zip = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\0\0\x0F\0\0\0\x05\0\0\0a.txtPai\
/// #     d on 9 MarchPK\x03\x04\x14\0\0\0\x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\
/// #     \0b.txtK\xAATpLI\xD4QH\"\x93\x06\0PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\
/// #     \0\0\x0F\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0a.txtPK\x01\x02\x14\0\x14\0\0\0\
/// #     \x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\02\0\0\0b.t\
/// #     xtPK\x05\x06\0\0\0\0\x02\0\x02\0f\0\0\0b\0\0\0\0\0";
/// use tinker_pdf_zip::{Archive, Limits, Route};
///
/// // `zip` has a stored entry that says "Paid on 9 March" and a deflated one of 64 bytes.
/// let mut archive = Archive::open(zip, &Limits::DEFAULT)?;
/// let names: Vec<&str> = archive.entries().iter().map(|entry| entry.name.as_str()).collect();
/// assert_eq!(names, ["a.txt", "b.txt"]);
/// assert_eq!(archive.read(0)?, &b"Paid on 9 March"[..]);
/// assert_eq!(archive.read(1)?.len(), 64);
/// // What an archive may inflate to in all is spent on the second alone.
/// assert_eq!(archive.inflated(), 64);
/// assert!(archive.route() == Route::CentralDirectory && archive.warnings().is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct Archive<'a> {
    /// Lent to it, or its own where whoever opened it handed them over, or read from
    /// wherever they are.
    bytes: Bytes<'a>,
    limits: Limits,
    entries: Vec<Entry>,
    route: Route,
    warnings: Warnings,
    budget: Budget,
    /// Each entry, by index, whose bytes have matched their recorded CRC-32
    /// on a read that can only ever produce those bytes again: a stored
    /// entry's subslice, or this crate's own inflate of a deflated one. A
    /// later read of one hands the bytes back without a second pass over
    /// them. An entry that failed its checksum is never set, so it fails on
    /// every read, and one read through a caller's decoder is never set,
    /// since the decoder is the caller's and may answer otherwise next time.
    verified: Vec<bool>,
    /// Bytes checksummed, for the test that holds a second read to none.
    #[cfg(test)]
    checksummed: u64,
}

impl<'a> Archive<'a> {
    /// Reads the directory of an archive whose bytes are lent to it, or are
    /// handed over to be its own.
    ///
    /// # Errors
    ///
    /// [`ArchiveError`], one variant per refusal, each of them by name.
    pub fn open(bytes: impl Into<Cow<'a, [u8]>>, limits: &Limits) -> Result<Self, ArchiveError> {
        Self::open_counted(bytes, limits).0
    }

    /// [`Archive::open`], and the steps the listing took
    /// (`docs/design/resource-exhaustion.md`, "The counters"): each central
    /// directory record and each local header read, each position a search
    /// for a signature examined — the end record's, a local header's, a data
    /// descriptor's — each byte of a name decoded, and each byte a streamed
    /// entry inflated to find its end. The archive is the one [`Archive::open`]
    /// returns, and the steps are counted whether or not it opened.
    #[doc(hidden)]
    pub fn open_counted(
        bytes: impl Into<Cow<'a, [u8]>>,
        limits: &Limits,
    ) -> (Result<Self, ArchiveError>, u64) {
        let bytes = Bytes::Here(bytes.into());
        let mut warnings = Warnings::default();
        let mut budget = Budget {
            spent: 0,
            cap: limits.max_inflated_total,
        };
        let listed = Self::list(&bytes, limits, &mut warnings, &mut budget);
        let steps = warnings.steps;
        let opened = listed.map(|(entries, route)| {
            Self::listed(bytes, limits, (entries, route), warnings, budget)
        });
        (opened, steps)
    }

    /// Reads the directory of an archive whose bytes are read from `source` as they are
    /// asked for: what is at the end of it, where the directory is, and of the rest no more
    /// than its first bytes. An entry is read from `source` when it is read.
    ///
    /// It is the archive that [`Archive::open`] has of the same bytes, with the entries and
    /// the warnings of that one. An entry whose bytes are not to be had now is refused as
    /// [`EntryError::Truncated`], as it would be if the archive ended there. One that does
    /// not lie between where it begins and where the next one does, or whose data does not
    /// end there, has all of the archive read, once.
    ///
    /// `None` where there is no directory to read, so that only a look at every byte says
    /// what the archive holds, which is [`Archive::open`]'s; or where what there is of it is
    /// not to be had now.
    ///
    /// # Errors
    ///
    /// [`ArchiveError`], as [`Archive::open`].
    #[doc(hidden)]
    pub fn open_ranges(
        source: Arc<dyn Ranges>,
        limits: &Limits,
    ) -> Result<Option<Self>, ArchiveError> {
        let Some(mut bytes) = Bytes::apart(source) else {
            return Ok(None);
        };
        let mut warnings = Warnings::default();
        let Some(directory) = dir::central_directory(&bytes, limits, &mut warnings)? else {
            return Ok(None);
        };
        bytes.listed(&directory.entries, directory.start);
        let budget = Budget {
            spent: 0,
            cap: limits.max_inflated_total,
        };
        let listed = (directory.entries, Route::CentralDirectory);
        Ok(Some(Self::listed(bytes, limits, listed, warnings, budget)))
    }

    /// An archive whose entries have been listed, and by which route.
    fn listed(
        bytes: Bytes<'a>,
        limits: &Limits,
        (entries, route): (Vec<Entry>, Route),
        warnings: Warnings,
        budget: Budget,
    ) -> Self {
        Self {
            bytes,
            limits: *limits,
            verified: vec![false; entries.len()],
            entries,
            route,
            warnings,
            budget,
            #[cfg(test)]
            checksummed: 0,
        }
    }

    /// The entries and the route that found them, by the ladder.
    fn list(
        all: &Bytes<'_>,
        limits: &Limits,
        warnings: &mut Warnings,
        budget: &mut Budget,
    ) -> Result<(Vec<Entry>, Route), ArchiveError> {
        match dir::central_directory(all, limits, warnings)? {
            Some(directory) => Ok((directory.entries, Route::CentralDirectory)),
            None => {
                let bytes = all.front();
                warnings.push(Warning::RecoveredFromLocalHeaders);
                let entries = scan::local_headers(bytes, limits, warnings, budget)?;
                if entries.is_empty() {
                    // Two different answers, and the difference is the whole
                    // point of refusing by name: a JPEG is not a damaged
                    // archive, and a truncated CBZ is not "not a PDF".
                    let local = le::find(bytes, 0, &local::LOCAL_SIG);
                    warnings.step(le::searched(bytes.len(), 0, local));
                    let end = if local.is_none() {
                        let end = le::rfind(bytes, &local::EOCD_SIG);
                        warnings.step(le::searched_back(bytes.len(), end));
                        end
                    } else {
                        None
                    };
                    return Err(if local.is_none() && end.is_none() {
                        ArchiveError::NotAZip
                    } else {
                        ArchiveError::Damaged
                    });
                }
                Ok((entries, Route::LocalHeaderScan))
            }
        }
    }

    /// The entries, in the archive's own order.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Which route produced [`Archive::entries`].
    #[must_use]
    pub fn route(&self) -> Route {
        self.route
    }

    /// The bounds this archive was opened under.
    ///
    /// Public for a caller that joins entries into something larger than one
    /// of them — OPC's interleaved pieces, which make one part out of several
    /// entries — and must hold the joined whole to the same
    /// [`Limits::max_entry_bytes`] a single entry is held to, rather than to a
    /// copy of the number that could disagree with the one this archive used.
    ///
    /// ```
    /// # let zip = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\0\0\x0F\0\0\0\x05\0\0\0a.txtPai\
    /// #     d on 9 MarchPK\x03\x04\x14\0\0\0\x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\
    /// #     \0b.txtK\xAATpLI\xD4QH\"\x93\x06\0PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\
    /// #     \0\0\x0F\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0a.txtPK\x01\x02\x14\0\x14\0\0\0\
    /// #     \x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\02\0\0\0b.t\
    /// #     xtPK\x05\x06\0\0\0\0\x02\0\x02\0f\0\0\0b\0\0\0\0\0";
    /// use tinker_pdf_zip::{Archive, Limits};
    ///
    /// // What a caller holds a file to that lies in the archive as several entries.
    /// let archive = Archive::open(zip, &Limits::DEFAULT)?;
    /// assert_eq!(archive.limits().max_entry_bytes, 128 << 20);
    /// # Ok::<(), tinker_pdf_zip::ArchiveError>(())
    /// ```
    #[must_use]
    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Everything tolerated so far, including by reads already made.
    #[must_use]
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings.list
    }

    /// Bytes of [`Limits::max_inflated_total`] spent so far.
    ///
    /// Public because a bound nobody can measure is a bound nobody can check:
    /// this is what the ledger's "the most any fixture spends" column is read
    /// from, rather than asserted about in prose.
    #[must_use]
    pub fn inflated(&self) -> usize {
        self.budget.spent
    }

    /// One entry's **local** extra area (4.3.7), as bytes.
    ///
    /// `None` when there is no such entry or its local header is not where the
    /// directory said. An entry with no extra field answers `Some(&[])`, and
    /// the two are different sentences: "there is no header to ask" and "the
    /// header says none". Of an archive that is read by ranges
    /// ([`Archive::open_ranges`]) only a header in its first bytes is asked, for the
    /// others are not here.
    ///
    /// # Why this is a method and not a field on [`Entry`]
    ///
    /// 4.4.11 lets the local extra area differ from the central directory's,
    /// and routinely it does — so a field on `Entry`, which is the directory's
    /// view, would answer a different question from the one asked. Filling one
    /// in from the local header instead would mean parsing every local header
    /// at [`Archive::open`], and this reader's whole posture is that opening a
    /// 700 MB archive costs the directory and not the archive.
    ///
    /// So it is computed on demand, for the entries a caller asks about. The
    /// caller that asks is EPUB 3.3 OCF §4.3.2, which requires the `mimetype`
    /// entry to be first, uncompressed and to carry **no extra field** — the
    /// three clauses together are what put the twenty bytes of
    /// `application/epub+zip` at a fixed offset in every conforming container.
    /// Nothing else in this workspace has ever needed to know.
    ///
    /// The area is handed back rather than its length, because a caller that
    /// wants to know it is empty asks `is_empty()` and one that wants to know
    /// *what* is in it — a Zip64 record, a timestamp, a Unix uid — has it.
    ///
    /// ```
    /// # let zip = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\0\0\x0F\0\0\0\x05\0\0\0a.txtPai\
    /// #     d on 9 MarchPK\x03\x04\x14\0\0\0\x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\
    /// #     \0b.txtK\xAATpLI\xD4QH\"\x93\x06\0PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\
    /// #     \0\0\x0F\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0a.txtPK\x01\x02\x14\0\x14\0\0\0\
    /// #     \x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\02\0\0\0b.t\
    /// #     xtPK\x05\x06\0\0\0\0\x02\0\x02\0f\0\0\0b\0\0\0\0\0";
    /// use tinker_pdf_zip::{Archive, Limits};
    ///
    /// // The first entry of a book has to have no extra field.
    /// let archive = Archive::open(zip, &Limits::DEFAULT)?;
    /// assert_eq!(archive.local_extra(0), Some(&[][..]));
    /// // There is no tenth entry to ask.
    /// assert_eq!(archive.local_extra(9), None);
    /// # Ok::<(), tinker_pdf_zip::ArchiveError>(())
    /// ```
    #[must_use]
    pub fn local_extra(&self, index: usize) -> Option<&[u8]> {
        let entry = self.entries.get(index)?;
        let bytes = self.bytes.front();
        let at = le::offset(entry.header_offset, bytes.len())?;
        let header = local::parse_local(bytes, at)?;
        let start = header.data_offset.checked_sub(header.extra_len)?;
        bytes.get(start..header.data_offset)
    }

    /// Reads one entry, checked.
    ///
    /// A stored entry is handed back **borrowed** — it is a subslice of the
    /// archive, copied nowhere, which is what keeps gap 29's pass-through a
    /// pass-through — but out of an archive whose bytes are its own or are read by
    /// ranges, which hands a copy back. A deflated entry is inflated once, into an
    /// owned buffer.
    /// An LZMA, bzip2 or Zstandard entry is refused here by its number, 14, 12
    /// or 93, because this crate carries no decoder for any of them;
    /// [`Archive::read_coded`] is the door that takes one.
    ///
    /// Both are checked the same way before they are returned: the produced
    /// length must be the declared length, and the CRC-32 must be the one the
    /// archive recorded. A mismatch **refuses the entry**; it does not warn
    /// and hand the bytes over.
    ///
    /// # Errors
    ///
    /// [`EntryError`], one variant per refusal.
    pub fn read(&mut self, index: usize) -> Result<Cow<'a, [u8]>, EntryError> {
        self.read_checked(
            index,
            &[],
            None::<fn(&Coded<'_>) -> Result<Vec<u8>, EntryError>>,
        )
    }

    /// Reads one entry, checked, with `lzma` as the decoder for method 14.
    ///
    /// Exactly [`Archive::read`] for every other method, including every
    /// refusal. For an LZMA entry this crate still does everything that is
    /// ZIP's to do, **before and after** the decoder runs: it refuses an
    /// encrypted or unchecksummed entry, bounds the declared size by
    /// [`Limits::max_entry_bytes`] and charges it against
    /// [`Limits::max_inflated_total`] the way a deflated entry is charged,
    /// reads and checks APPNOTE 5.8.8's header ([`EntryError::LzmaHeader`]),
    /// and then holds whatever the decoder returns to the declared length and
    /// the recorded CRC-32. The decoder sees an [`LzmaStream`] and nothing
    /// else, and cannot hand back bytes this crate has not checked.
    ///
    /// # Errors
    ///
    /// [`EntryError`], one variant per refusal, including whatever the
    /// decoder returned.
    #[doc(hidden)]
    pub fn read_with<F>(&mut self, index: usize, lzma: F) -> Result<Cow<'a, [u8]>, EntryError>
    where
        F: FnOnce(&LzmaStream<'_>) -> Result<Vec<u8>, EntryError>,
    {
        self.read_checked(
            index,
            &[LZMA],
            Some(move |coded: &Coded<'_>| match coded {
                Coded::Lzma(stream) => lzma(stream),
                other => Err(EntryError::UnsupportedMethod(other.method())),
            }),
        )
    }

    /// Reads one entry, checked, with `decode` as the decoder for every
    /// method this crate reads the framing of: LZMA (14), bzip2 (12) and
    /// Zstandard (93).
    ///
    /// [`Archive::read_with`] generalised, and everything that method says
    /// holds for each method here: the entry is refused if encrypted or
    /// unchecksummed, its declared size is bounded by
    /// [`Limits::max_entry_bytes`], its framing is read (APPNOTE 5.8.8's
    /// header for LZMA; bzip2 and Zstandard entries have none) **before** it is charged
    /// against [`Limits::max_inflated_total`], and whatever the decoder
    /// returns is held to the declared length and the recorded CRC-32. The
    /// decoder sees a [`Coded`] and nothing else.
    ///
    /// # Errors
    ///
    /// [`EntryError`], one variant per refusal, including whatever the
    /// decoder returned.
    #[doc(hidden)]
    pub fn read_coded<F>(&mut self, index: usize, decode: F) -> Result<Cow<'a, [u8]>, EntryError>
    where
        F: FnOnce(&Coded<'_>) -> Result<Vec<u8>, EntryError>,
    {
        self.read_checked(index, &[LZMA, BZIP2, ZSTANDARD], Some(decode))
    }

    /// What the data of an entry begins with: `most` bytes of it, or all there are of a
    /// shorter one. For a caller who tells by that what an entry is, and who reads of an
    /// archive that comes by ranges ([`Archive::open_ranges`]) the front of each entry and no
    /// more.
    ///
    /// `None` for an entry that only a read says it of: one of a method other than stored and
    /// deflated, or whose front, as it lies in the archive, has less of it. Nothing of what is
    /// handed back is checked, for neither the length nor the checksum of the rest is known,
    /// and nothing is charged for it.
    ///
    /// # Errors
    ///
    /// [`EntryError`], for an entry that [`Archive::read`] refuses whatever its data is, or
    /// whose bytes are not to be had now.
    #[doc(hidden)]
    ///
    /// ```
    /// # let zip = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\0\0\x0F\0\0\0\x05\0\0\0a.txtPai\
    /// #     d on 9 MarchPK\x03\x04\x14\0\0\0\x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\
    /// #     \0b.txtK\xAATpLI\xD4QH\"\x93\x06\0PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\
    /// #     \0\0\x0F\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0a.txtPK\x01\x02\x14\0\x14\0\0\0\
    /// #     \x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\02\0\0\0b.t\
    /// #     xtPK\x05\x06\0\0\0\0\x02\0\x02\0f\0\0\0b\0\0\0\0\0";
    /// use tinker_pdf_zip::{Archive, Limits};
    ///
    /// let archive = Archive::open(zip, &Limits::DEFAULT)?;
    /// assert_eq!(archive.peek(0, 4)?.as_deref(), Some(&b"Paid"[..]));
    /// // All there is of an entry that is shorter.
    /// assert_eq!(archive.peek(0, 100)?.map(|data| data.len()), Some(15));
    /// assert_eq!(archive.inflated(), 0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn peek(&self, index: usize, most: usize) -> Result<Option<Vec<u8>>, EntryError> {
        let entry = self.entries.get(index).ok_or(EntryError::NoSuchEntry)?;
        if entry.encrypted {
            return Err(EntryError::Encrypted);
        }
        let (bytes, at) = self.bytes.front_of(entry).map_err(|short| match short {
            Short::Lost | Short::Irregular => EntryError::LocalHeaderLost,
            Short::Missing => EntryError::Truncated,
        })?;
        let header = local::parse_local(&bytes, at).ok_or(EntryError::LocalHeaderLost)?;
        let declared = usize::try_from(entry.uncompressed_size).unwrap_or(usize::MAX);
        let wanted = declared.min(most);
        let data = bytes.get(header.data_offset..).unwrap_or_default();
        let begins = match entry.method {
            Method::Stored => data.get(..wanted).map(<[u8]>::to_vec),
            Method::Deflated => Some(inflate_raw(data, &InflateLimits::new(wanted)).data),
            Method::Other(_) => None,
        };
        Ok(begins.filter(|begins| begins.len() >= wanted))
    }

    /// Spends on an entry what a read of it spends of the archive's total
    /// ([`Limits::max_inflated_total`]), by what the directory says of it, and reads nothing.
    /// For a caller who reads one entry of many as it is read when those before it have been;
    /// `accepts` is the methods beyond stored and deflated that it has a decoder for.
    ///
    /// # Errors
    ///
    /// [`EntryError`], for an entry that a read refuses by its record in the directory alone:
    /// one that is encrypted, or of a method that nobody reads, or past a limit. Nothing is
    /// spent on it.
    #[doc(hidden)]
    ///
    /// ```
    /// # let zip = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\0\0\x0F\0\0\0\x05\0\0\0a.txtPai\
    /// #     d on 9 MarchPK\x03\x04\x14\0\0\0\x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\
    /// #     \0b.txtK\xAATpLI\xD4QH\"\x93\x06\0PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\x18bob\x0F\0\
    /// #     \0\0\x0F\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0a.txtPK\x01\x02\x14\0\x14\0\0\0\
    /// #     \x08\0\0\0\0\0\xD8\xF2\x08\xDB\r\0\0\0@\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\02\0\0\0b.t\
    /// #     xtPK\x05\x06\0\0\0\0\x02\0\x02\0f\0\0\0b\0\0\0\0\0";
    /// use tinker_pdf_zip::{Archive, Limits};
    ///
    /// // The second entry inflates to 64 bytes, by the directory.
    /// let mut archive = Archive::open(zip, &Limits::DEFAULT)?;
    /// archive.charge(1, &[])?;
    /// assert_eq!(archive.inflated(), 64);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn charge(&mut self, index: usize, accepts: &[u16]) -> Result<(), EntryError> {
        let entry = self.entries.get(index).ok_or(EntryError::NoSuchEntry)?;
        entry.admitted(accepts)?;
        match entry.method {
            // Nothing is inflated of it.
            Method::Stored => Ok(()),
            _ => self.budget.spend(entry.permitted(&self.limits)?),
        }
    }

    /// The one read path: `accepts` is the methods beyond stored and deflated
    /// the caller supplied a decoder for, and every other is refused by
    /// number before anything is charged.
    fn read_checked<F>(
        &mut self,
        index: usize,
        accepts: &[u16],
        decode: Option<F>,
    ) -> Result<Cow<'a, [u8]>, EntryError>
    where
        F: FnOnce(&Coded<'_>) -> Result<Vec<u8>, EntryError>,
    {
        let entry = self
            .entries
            .get(index)
            .ok_or(EntryError::NoSuchEntry)?
            .clone();

        let declared_crc = entry.admitted(accepts)?;
        let mut decode = decode;
        let before = (self.warnings.clone(), self.budget);
        let mut read = self.read_data(&entry, &mut decode)?;
        if read.is_none() {
            // It is not where an entry read by itself is. All of the archive says what it
            // is, and nothing was read of it till then.
            (self.warnings, self.budget) = before;
            if self.bytes.gather() {
                read = self.read_data(&entry, &mut decode)?;
            }
        }
        let data = read.ok_or(EntryError::Truncated)?;

        // The two checks that make a pass-through honest, in the order that
        // reports the more specific failure: a length that is wrong says so,
        // rather than arriving as a checksum that does not match.
        let produced = data.len() as u64;
        if produced != entry.uncompressed_size {
            return Err(EntryError::SizeMismatch {
                declared: entry.uncompressed_size,
                produced,
            });
        }
        // Milestone 1 built `Crc32` resumable so an entry could be checksummed
        // *as* it inflated, and that is not what happens here, so the reason
        // belongs in the code rather than in a plan nobody reads next to it:
        // `inflate_raw` returns a finished `Vec`, not a stream of chunks, so
        // there is no interleaving to do without giving that function a
        // callback shape it does not have and no other caller wants. A stored
        // entry has no inflation to interleave with at all.
        //
        // So this is one pass over the finished bytes, and it is the only pass
        // anything in this engine makes over them — gap 29 hands the same
        // buffer to a PDF stream without re-reading it. The resumable form
        // stays worth having for the PNG decoder, whose chunks arrive
        // separately by construction.
        //
        // And it is made once an entry. A stored entry's bytes are a subslice
        // of an archive that cannot change under this borrow, and a deflated
        // one's are this crate's inflate of such a subslice under the same
        // ceiling, so bytes that matched their CRC once are those bytes on
        // every later read, and the length check above is all that read
        // needs. A caller's decoder is not this crate's, and is checked every
        // time.
        let repeatable = matches!(entry.method, Method::Stored | Method::Deflated);
        if repeatable && self.verified.get(index).copied().unwrap_or(false) {
            return Ok(data);
        }
        let computed = crc32(&data);
        #[cfg(test)]
        {
            self.checksummed += data.len() as u64;
        }
        if computed != declared_crc {
            return Err(EntryError::ChecksumMismatch {
                declared: declared_crc,
                computed,
            });
        }
        if repeatable {
            if let Some(slot) = self.verified.get_mut(index) {
                *slot = true;
            }
        }

        Ok(data)
    }

    /// One entry's data as its method has it, or `None` where only all of an archive that
    /// is read by ranges says what that is.
    fn read_data<F>(
        &mut self,
        entry: &Entry,
        decode: &mut Option<F>,
    ) -> Result<Option<Cow<'a, [u8]>>, EntryError>
    where
        F: FnOnce(&Coded<'_>) -> Result<Vec<u8>, EntryError>,
    {
        let (span, at) = match self.bytes.of_entry(entry) {
            Ok(found) => found,
            Err(Short::Lost) => return Err(EntryError::LocalHeaderLost),
            Err(Short::Missing) => return Err(EntryError::Truncated),
            Err(Short::Irregular) => return Ok(None),
        };
        let header = local::parse_local(span.bytes(), at).ok_or(EntryError::LocalHeaderLost)?;
        if self.route == Route::CentralDirectory && header_disagrees(&header, entry) {
            self.warnings.push(Warning::LocalHeaderDisagrees);
        }

        let mut reading = Reading {
            header: &header,
            entry,
            limits: &self.limits,
            warnings: &mut self.warnings,
            budget: &mut self.budget,
        };
        let data = match entry.method {
            Method::Stored => reading.stored(span)?,
            Method::Deflated => match reading.deflated(span.bytes()) {
                Err(EntryError::Truncated) if span.is_cut() => return Ok(None),
                inflated => Cow::Owned(inflated?),
            },
            Method::Other(m) => {
                let decode = decode.take().ok_or(EntryError::UnsupportedMethod(m))?;
                Cow::Owned(reading.decoded(span.bytes(), m, decode)?)
            }
        };
        Ok(Some(data))
    }
}

/// One entry being read out of its archive's bytes: what its two records say of it, and
/// what reading it spends and finds.
struct Reading<'r> {
    header: &'r local::LocalHeader,
    entry: &'r Entry,
    limits: &'r Limits,
    warnings: &'r mut Warnings,
    budget: &'r mut Budget,
}

impl Reading<'_> {
    /// Method 0: the data is a subslice, so there is nothing to inflate and
    /// nothing to charge. Stored bytes cannot expand and are already bounded
    /// by the archive's own length, which is the reason the total counts
    /// inflation rather than output.
    fn stored<'a>(&mut self, span: Span<'_, 'a>) -> Result<Cow<'a, [u8]>, EntryError> {
        let start = self.header.data_offset;
        let n = usize::try_from(self.entry.compressed_size).map_err(|_| EntryError::Truncated)?;
        let end = start.checked_add(n).ok_or(EntryError::Truncated)?;
        if end > span.bytes().len() {
            return Err(EntryError::Truncated);
        }
        if self.entry.streamed {
            self.check_descriptor(span.bytes(), n);
        }
        span.part(start..end).ok_or(EntryError::Truncated)
    }

    /// Method 8: raw DEFLATE, through the raw door.
    fn deflated(&mut self, bytes: &[u8]) -> Result<Vec<u8>, EntryError> {
        let entry = self.entry;
        let declared = entry.permitted(self.limits)?;
        self.budget.spend(declared)?;

        let tail = bytes
            .get(self.header.data_offset..)
            .ok_or(EntryError::Truncated)?;
        let r = inflate_raw(tail, &InflateLimits::new(declared));
        for w in &r.warnings {
            self.warnings.push(Warning::Inflate(*w));
        }
        if r.capped {
            return Err(EntryError::OversizedStream {
                declared: entry.uncompressed_size,
            });
        }
        if !r.complete {
            return Err(
                if r.warnings.contains(&InflateWarning::CorruptDeflateStream) {
                    EntryError::Corrupt
                } else {
                    EntryError::Truncated
                },
            );
        }

        // `end` is read **here and nowhere else**, because here is the only
        // place `complete` is known to be true. A capped or truncated decode
        // records where this decoder gave up rather than where the stream
        // ends, and a consumer that took it for a stream end would look for
        // the data descriptor inside the entry's own bytes.
        let consumed = r.end;
        if consumed as u64 != entry.compressed_size {
            self.warnings.push(Warning::CompressedSizeDisagrees);
        }
        if entry.streamed {
            self.check_descriptor(bytes, consumed);
        }
        Ok(r.data)
    }

    /// Methods 14, 12 and 93: the method's framing, then the caller's decoder.
    ///
    /// Budgeted the way [`Reading::deflated`] is — bounded before it is
    /// believed, charged on what it is *permitted* to produce — with one
    /// difference in order: the framing is read before the charge, because an
    /// entry refused for its nine LZMA header bytes was never permitted to
    /// produce anything, and charging it would spend the total on a refusal
    /// that did no work.
    ///
    /// The extent is the directory's compressed size and not the stream's own
    /// end. An LZMA stream may carry an end marker (general-purpose bit 1) and
    /// need not, a bzip2 stream ends at a marker padded to a byte, Zstandard
    /// frames end at their last block and may be followed by more, and the
    /// compressed size is the one extent every shape shares.
    fn decoded<F>(&mut self, bytes: &[u8], method: u16, decode: F) -> Result<Vec<u8>, EntryError>
    where
        F: FnOnce(&Coded<'_>) -> Result<Vec<u8>, EntryError>,
    {
        let entry = self.entry;
        let declared = entry.permitted(self.limits)?;
        let start = self.header.data_offset;
        let n = usize::try_from(entry.compressed_size).map_err(|_| EntryError::Truncated)?;
        let end = start.checked_add(n).ok_or(EntryError::Truncated)?;
        let data = bytes.get(start..end).ok_or(EntryError::Truncated)?;
        let coded = match method {
            LZMA => Coded::Lzma(lzma_header(data, declared)?),
            BZIP2 => Coded::Bzip2 {
                stream: data,
                unpacked: declared,
            },
            ZSTANDARD => Coded::Zstandard {
                stream: data,
                unpacked: declared,
            },
            other => return Err(EntryError::UnsupportedMethod(other)),
        };
        self.budget.spend(declared)?;

        let out = decode(&coded)?;
        if entry.streamed {
            self.check_descriptor(bytes, n);
        }
        Ok(out)
    }

    /// The descriptor an entry with general-purpose bit 3 carries after its
    /// data (APPNOTE 4.3.9), checked against the directory rather than read
    /// in place of it.
    fn check_descriptor(&mut self, bytes: &[u8], consumed: usize) {
        let Some(at) = self.header.data_offset.checked_add(consumed) else {
            return;
        };
        let entry = self.entry;
        match local::parse_descriptor(bytes, at, consumed as u64, self.header.zip64) {
            Some(d)
                if Some(d.crc) == entry.crc
                    && d.uncompressed_size == entry.uncompressed_size
                    && d.compressed_size == entry.compressed_size => {}
            _ => self.warnings.push(Warning::DataDescriptorDisagrees),
        }
    }
}

/// Whether the local header contradicts the directory on anything that is not
/// allowed to differ.
///
/// The sizes and the CRC are compared **only when bit 3 is clear**, because
/// with it set the producer wrote zeros there on purpose and a comparison
/// would fire on every correctly written streamed entry in the world.
fn header_disagrees(header: &local::LocalHeader, entry: &Entry) -> bool {
    let method = match entry.method {
        Method::Stored => 0,
        Method::Deflated => 8,
        Method::Other(m) => m,
    };
    if header.method != method {
        return true;
    }
    if (header.flags & local::FLAG_STREAMED != 0) != entry.streamed {
        return true;
    }
    if (header.flags & local::FLAG_ENCRYPTED != 0) != entry.encrypted {
        return true;
    }
    if entry.streamed {
        return false;
    }
    Some(header.crc) != entry.crc
        || header.compressed_size != entry.compressed_size
        || header.uncompressed_size != entry.uncompressed_size
}

/// Decodes one entry name, under the rules general-purpose bit 11 sets.
pub(crate) fn decode_name(raw: &[u8], flags: u16, limits: &Limits, w: &mut Warnings) -> String {
    w.step(raw.len());
    let mut name = if flags & local::FLAG_UTF8 != 0 {
        match std::str::from_utf8(raw) {
            Ok(s) => s.to_string(),
            Err(_) => {
                // The bit is a claim like every other field here. CP437 is
                // total over every byte, so there is always an answer, and it
                // is the answer the archive would have had without the claim.
                w.push(Warning::NameNotUtf8);
                cp437::decode(raw)
            }
        }
    } else {
        cp437::decode(raw)
    };

    if name.len() > limits.max_name_len {
        let mut cut = limits.max_name_len;
        while cut > 0 && !name.is_char_boundary(cut) {
            cut -= 1;
        }
        name.truncate(cut);
        w.push(Warning::NameTruncated);
    }
    name
}
