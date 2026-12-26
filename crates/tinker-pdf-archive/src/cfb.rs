//! Compound files, [MS-CFB]: a file system in one file, which Office's binary
//! formats and Outlook's messages are kept in.
//!
//! A compound file holds *storages*, which are its folders, and *streams*, which
//! are its files, all under one root. Its bytes are sectors of one size, 512 in
//! version 3 and 4 096 in version 4, the first of which is the header. One table
//! of a number to a sector, the FAT, says which sector follows each, so a stream is
//! a chain through it; and where the FAT's own sectors are, a list called the DIFAT
//! says, which begins in the header. A stream shorter than 4 096 bytes is a chain
//! of 64-byte sectors of the *mini stream*, which is a chain of the FAT's in its
//! turn, through a table of its own, the mini FAT.
//!
//! # What a chain is held to
//!
//! A sector is in one chain, once (2.1). [`Archive::open`] follows every chain and
//! writes down whose each sector is, so it finds there the chain that comes back to
//! itself, the one that runs into another's sectors, and the one that leads out of
//! the file or ends before its stream does: in time linear in the file, whatever it
//! states, and with all its streams together no longer than it is. An entry whose
//! chain is any of those is listed as every other is, and [`Archive::read`] refuses
//! it by name.
//!
//! **Where two streams claim one sector, both are refused.** Each of them states it
//! alike, and nothing else in the file says whose it was; the bytes of another
//! stream, handed out as this one's, would be worse than none. What the file's own
//! tables stand in is theirs, and a stream that claims it is refused alone.
//!
//! # What is not relied on
//!
//! The entries of a storage are a tree sorted by name, coloured so that it stays
//! shallow (2.6.4). It is walked here by its links alone, every entry once, and a
//! name is looked for among all of its siblings: neither the order nor the colours
//! are asked about, so a writer that got one of them wrong has hidden nothing.
//!
//! No sector is copied to be looked at. A stream whose sectors lie one after the
//! other in the file is lent out of it, as [`crate::tar`]'s entries are, and only
//! one that is in pieces is put together.

use std::borrow::Cow;
use std::ops::Range;

use crate::cfb::limits::MAX_CFB_ENTRIES;

pub mod limits;

/// The eight bytes that a compound file begins with (2.2, *Header Signature*).
const SIGNATURE: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// The bytes of the header that say something, in a sector of either size (2.2).
const HEADER_LEN: usize = 512;

/// Where the header's own part of the DIFAT begins, and how many it lists (2.2).
const HEADER_DIFAT: usize = 76;
const HEADER_DIFAT_LEN: usize = 109;

/// The last number that is a sector's (2.1, `MAXREGSECT`). Those above it say that
/// a sector is free, that a chain ends, or that a sector is the FAT's or the
/// DIFAT's own.
const LAST_SECTOR: u32 = 0xFFFF_FFFA;

/// The number that ends a chain (2.1, `ENDOFCHAIN`).
const END_OF_CHAIN: u32 = 0xFFFF_FFFE;

/// The number of a sector that nothing is in (2.1, `FREESECT`), and here of one
/// that nothing is known of.
const FREE: u32 = 0xFFFF_FFFF;

/// Bytes in a sector of the mini stream (2.2, *Mini Sector Shift*).
const MINI_SECTOR: usize = 64;

/// Bytes in an entry of the directory (2.6.1).
const ENTRY_LEN: usize = 128;

/// Where the sector stands that no chain may lead to, in a file that reaches so
/// far: a file's writers lock its bytes to keep out of each other's way (2.8).
const RANGE_LOCK_AT: u64 = 0x7FFF_FFFF;

/// Resource ceilings. Mandatory rather than defaulted, as [`crate::tar::Limits`]
/// are.
///
/// There is no cap on a stream or on all of them: nothing here is compressed, and
/// the chains of a file cross nowhere, so its length is the bound on both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Storages and streams listed. See [`limits::MAX_CFB_ENTRIES`].
    pub max_entries: usize,
}

impl Limits {
    /// The constant in [`limits`], which is what [`Default`] hands back.
    pub const DEFAULT: Self = Self {
        max_entries: MAX_CFB_ENTRIES,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Why a compound file could not be opened at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Error {
    /// The file does not begin with the signature (2.2).
    NotACompoundFile,
    /// A major version that is neither 3 nor 4, which the format says to refuse
    /// (1.6).
    UnsupportedVersion(u16),
    /// The header is cut off, or states a size of sectors that the format has not:
    /// there is no telling where anything in the file is.
    BadHeader,
    /// The first sector of the directory is not in the file, or its first entry is
    /// not the root (2.6.2).
    NoRoot,
    /// Past [`Limits::max_entries`].
    TooManyEntries,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::NotACompoundFile => f.write_str("not a compound file"),
            Error::UnsupportedVersion(version) => {
                write!(f, "a compound file of version {version}, which is unknown")
            }
            Error::BadHeader => f.write_str("the compound file's header is damaged"),
            Error::NoRoot => f.write_str("the compound file's directory has no root"),
            Error::TooManyEntries => f.write_str("more entries than this build reads"),
        }
    }
}

impl std::error::Error for Error {}

/// Why one entry's bytes were not handed over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EntryError {
    /// No entry with that index. A caller's bug rather than a file's.
    NoSuchEntry,
    /// A storage, which holds other entries and no bytes.
    NotAStream,
    /// Its chain of sectors ends before the stream does, or leads out of the file.
    Truncated,
    /// Its chain of sectors comes back to itself.
    Loops,
    /// A sector of its chain is also another stream's, or one that the file's own
    /// tables stand in: see the module header.
    Crosses,
}

impl core::fmt::Display for EntryError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            EntryError::NoSuchEntry => "no entry with that index",
            EntryError::NotAStream => "a storage, which holds no bytes of its own",
            EntryError::Truncated => "its chain of sectors ends before the stream does",
            EntryError::Loops => "its chain of sectors comes back to itself",
            EntryError::Crosses => "a sector of its chain is also another's",
        })
    }
}

impl std::error::Error for EntryError {}

/// What reading a compound file tolerated (ruling 10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Warning {
    /// The header states a number of sectors that one of the file's tables is not
    /// of, or a size of sectors that its version has not. What is in the file was
    /// read.
    HeaderDisagrees,
    /// A sector of the FAT, of the DIFAT or of the mini FAT is not in the file, or
    /// was taken already. What it would say of the sectors is unknown, and the
    /// chains that need it end there.
    TableCut,
    /// The directory's chain does not end as it should: the entries on the sectors
    /// before that are the file's.
    DirectoryCut,
    /// The mini stream is shorter than the root says it is. The streams that lie in
    /// what is there are read.
    MiniStreamCut,
    /// The tree of names leads to a directory entry that is not there, that it has
    /// led to before, or that is neither a storage nor a stream. By its number, the
    /// file's *stream ID*.
    BadEntry { id: u32 },
    /// A name whose stated length is none that the format allows, or that is not
    /// UTF-16: it is read as far as it goes, U+FFFD for what is no character.
    BadName { index: usize },
}

/// What an entry is (2.6.1, *Object Type*).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// The storage that all others are in, the first entry of every file.
    Root,
    /// A folder.
    Storage,
    /// A file.
    Stream,
}

/// One storage or stream, as its directory entry describes it (2.6.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its name, which only it has in its storage. The formats kept in compound
    /// files begin some with a control character.
    pub name: String,
    /// What it is.
    pub kind: Kind,
    /// How many bytes a stream is; none for a storage.
    pub size: u64,
    /// The storage it is in, by its index; `None` for the root alone.
    pub parent: Option<usize>,
    /// The entries that are in it, which stand side by side in
    /// [`Archive::entries`], ordered as the file orders them.
    pub children: Range<usize>,
    /// The class of what a storage is the data of, a GUID as its sixteen bytes
    /// stand; zeros where it states none, and for every stream.
    pub class_id: [u8; 16],
    /// The flags that whoever wrote a storage keeps with it.
    pub state_bits: u32,
    /// When a storage was made and when it was last changed, each in tenths of a
    /// microsecond since the beginning of 1601 in UTC (a `FILETIME`), zero where it
    /// was not written down.
    pub created: u64,
    /// See [`Entry::created`].
    pub modified: u64,
    /// Its place in [`Archive::entries`].
    pub index: usize,
}

/// A compound file, read.
///
/// Holds the input rather than copying out of it. `PartialEq` compares what the
/// file says, its entries and warnings, and its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Archive<'a> {
    /// Lent to it, or its own where whoever opened it handed them over.
    bytes: Cow<'a, [u8]>,
    entries: Vec<Entry>,
    /// Of each entry, the sector its stream begins at, or why it cannot be read.
    starts: Vec<Result<u32, EntryError>>,
    warnings: Vec<Warning>,
    tables: Tables,
}

/// Where the sectors of the file's own tables are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Tables {
    /// Bytes in a sector: 512 or 4 096.
    sector: usize,
    /// How many sectors the file has, the last whether or not it is all there.
    count: u32,
    /// The sectors of the FAT, in its order; [`FREE`] for one that cannot be had.
    fat: Vec<u32>,
    /// Those of the mini FAT.
    mini_fat: Vec<u32>,
    /// Those of the mini stream.
    mini: Vec<u32>,
    /// A stream shorter than this lies in the mini stream.
    cutoff: u64,
}

/// Whether `bytes` begin as a compound file does (2.2).
#[must_use]
pub fn is_compound_file(bytes: &[u8]) -> bool {
    bytes.starts_with(&SIGNATURE)
}

impl<'a> Archive<'a> {
    /// Reads the tables and the directory of a compound file whose bytes are lent
    /// to it, or are handed over to be its own.
    ///
    /// # Errors
    /// [`Error`], when nothing in the file can be found by what its header says.
    pub fn open(bytes: impl Into<Cow<'a, [u8]>>, limits: &Limits) -> Result<Archive<'a>, Error> {
        Self::open_counted(bytes, limits).0
    }

    /// [`Archive::open`], and the steps it took
    /// (`docs/design/resource-exhaustion.md`, "The counters"): each number of the
    /// DIFAT read, each link of a chain followed, each link of the directory's tree
    /// and each code unit of a name. The steps are counted whether or not it opened.
    #[doc(hidden)]
    pub fn open_counted(
        bytes: impl Into<Cow<'a, [u8]>>,
        limits: &Limits,
    ) -> (Result<Archive<'a>, Error>, u64) {
        let mut steps = 0u64;
        let opened = Self::read_tables(bytes.into(), limits, &mut steps);
        (opened, steps)
    }

    fn read_tables(
        own: Cow<'a, [u8]>,
        limits: &Limits,
        steps: &mut u64,
    ) -> Result<Archive<'a>, Error> {
        let bytes: &[u8] = &own;
        if !is_compound_file(bytes) {
            return Err(Error::NotACompoundFile);
        }
        let header = Header::read(bytes)?;
        let mut warnings = Vec::new();
        // What is said of a table is said once; what is said of an entry is said of
        // one that nothing else is said of, and is not looked for among the rest.
        let mut warn = |warning: Warning| {
            let is_of_an_entry =
                matches!(warning, Warning::BadEntry { .. } | Warning::BadName { .. });
            if is_of_an_entry || !warnings.contains(&warning) {
                warnings.push(warning);
            }
        };
        let mut tables = Tables {
            sector: header.sector,
            count: sectors_in(bytes.len(), header.sector),
            cutoff: header.cutoff,
            ..Tables::default()
        };
        let mut owners = vec![NOBODY; tables.count as usize];
        if bytes.len() as u64 > RANGE_LOCK_AT {
            // Only a file of the larger sectors is ever so long (2.9).
            let at = (RANGE_LOCK_AT / header.sector as u64).saturating_sub(1);
            if let Some(owner) = usize::try_from(at).ok().and_then(|at| owners.get_mut(at)) {
                *owner = TABLES;
            }
        }

        let lists = tables.read_fat(bytes, &header, &mut owners, steps, &mut warn);
        let mut directory = Vec::new();
        let whole = tables.follow(bytes, &mut owners, header.directory, steps, &mut directory);
        if directory.is_empty() {
            return Err(Error::NoRoot);
        }
        if !whole {
            warn(Warning::DirectoryCut);
        }
        let mut mini_fat = Vec::new();
        if header.mini_fat_len != 0 {
            let start = header.mini_fat;
            if !tables.follow(bytes, &mut owners, start, steps, &mut mini_fat) {
                warn(Warning::TableCut);
            }
        }
        let is_v3 = header.version == 3;
        let is_len = |found: usize, stated: u32| found as u64 == u64::from(stated);
        let agrees = lists == (header.fat_len, header.difat_len)
            && is_len(mini_fat.len(), header.mini_fat_len)
            && (is_v3 || is_len(directory.len(), header.directory_len))
            && header.sector == if is_v3 { 512 } else { 4_096 };
        if !agrees {
            warn(Warning::HeaderDisagrees);
        }
        tables.mini_fat = mini_fat;

        let directory = Directory {
            bytes,
            tables: &tables,
            sectors: &directory,
            is_v3,
        };
        let root = directory
            .entry(0)
            .filter(|raw| raw.kind == Some(Kind::Root));
        let root = root.ok_or(Error::NoRoot)?;
        let (entries, starts) = directory.tree(&root, limits, steps, &mut warn)?;

        // The mini stream is the root's own, and before any stream's.
        let mut mini = Vec::new();
        if root.size > 0 {
            tables.follow(bytes, &mut owners, root.start, steps, &mut mini);
            if (mini.len() as u64).saturating_mul(tables.sector as u64) < root.size {
                warn(Warning::MiniStreamCut);
            }
        }
        tables.mini = mini;

        let mut archive = Archive {
            starts: starts.into_iter().map(Ok).collect(),
            entries,
            warnings,
            tables,
            bytes: Cow::Borrowed(&[]),
        };
        archive.follow_streams(bytes, &mut owners, steps);
        archive.bytes = own;
        Ok(archive)
    }

    /// Follows the chain of every stream, and writes down of each that is not
    /// whole and its own why it is not.
    fn follow_streams(&mut self, bytes: &[u8], owners: &mut [u32], steps: &mut u64) {
        let per_sector = self.tables.sector / MINI_SECTOR;
        let mut mini_owners = vec![NOBODY; self.tables.mini.len().saturating_mul(per_sector)];
        for index in 0..self.entries.len() {
            let Some(&Entry { kind, size, .. }) = self.entries.get(index) else {
                break;
            };
            let Some(&Ok(start)) = self.starts.get(index) else {
                continue;
            };
            if kind != Kind::Stream || size == 0 {
                continue;
            }
            let is_mini = self.tables.is_mini(size);
            let (table, owners) = if is_mini {
                (&self.tables.mini_fat, &mut mini_owners[..])
            } else {
                (&self.tables.fat, &mut *owners)
            };
            let owner = FIRST_ENTRY.saturating_add(u32::try_from(index).unwrap_or(u32::MAX));
            let links = size.div_ceil(self.tables.sector_len(is_mini) as u64);
            // A chain is no longer than the sectors that there are.
            let mut found = Err(Broken::Short);
            if links <= owners.len() as u64 {
                found = Ok(());
                let mut at = start;
                for _ in 0..links {
                    if let Err(broken) = claim(owners, owner, at, steps) {
                        found = Err(broken);
                        break;
                    }
                    at = self.tables.next(bytes, table, at);
                }
            }
            let Err(broken) = found else { continue };
            let why = match broken {
                Broken::Short => EntryError::Truncated,
                Broken::Taken(by) if by == owner => EntryError::Loops,
                Broken::Taken(by) => {
                    // Neither of two streams can be told to be the right one.
                    let other = by.checked_sub(FIRST_ENTRY).map(|other| other as usize);
                    if let Some(other) = other.and_then(|other| self.starts.get_mut(other)) {
                        if other.is_ok() {
                            *other = Err(EntryError::Crosses);
                        }
                    }
                    EntryError::Crosses
                }
            };
            if let Some(start) = self.starts.get_mut(index) {
                *start = Err(why);
            }
        }
    }

    /// Every storage and stream. The root is the first, and what is in one storage
    /// stands side by side.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// What was tolerated, each of them once (ruling 10).
    #[must_use]
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    /// The entries that are in the one at `index`: none for a stream, and for an
    /// index that is no entry's.
    #[must_use]
    pub fn children(&self, index: usize) -> &[Entry] {
        self.entries
            .get(index)
            .and_then(|entry| self.entries.get(entry.children.clone()))
            .unwrap_or_default()
    }

    /// The entry of that name in the storage at `index`, the case of the letters
    /// aside, as the format has two names be one (2.6.4).
    #[must_use]
    pub fn child(&self, index: usize, name: &str) -> Option<&Entry> {
        let mut children = self.children(index).iter();
        children.find(|entry| is_same_name(&entry.name, name))
    }

    /// The entry at `path`, the names of the storages down to it from the root and
    /// its own, `/` between them: a character that no name holds (2.6.1).
    #[must_use]
    pub fn find(&self, path: &str) -> Option<&Entry> {
        let root = self.entries.first()?;
        path.split('/')
            .try_fold(root, |entry, name| self.child(entry.index, name))
    }

    /// One stream's bytes: **borrowed** where its sectors lie one after another in
    /// bytes that were lent to the archive, and a copy where they do not.
    ///
    /// # Errors
    /// [`EntryError`], one variant per reason there are no bytes to hand over.
    pub fn read(&self, index: usize) -> Result<Cow<'a, [u8]>, EntryError> {
        let entry = self.entries.get(index).ok_or(EntryError::NoSuchEntry)?;
        if entry.kind != Kind::Stream {
            return Err(EntryError::NotAStream);
        }
        let start = self.starts.get(index).copied();
        let start = start.unwrap_or(Err(EntryError::NoSuchEntry))?;
        let size = usize::try_from(entry.size).map_err(|_| EntryError::Truncated)?;
        let pieces = self
            .tables
            .pieces(&self.bytes, start, size)
            .ok_or(EntryError::Truncated)?;
        if let ([] | [_], Cow::Borrowed(bytes)) = (&pieces[..], &self.bytes) {
            let piece = pieces.first().cloned().unwrap_or_default();
            return bytes
                .get(piece)
                .map(Cow::Borrowed)
                .ok_or(EntryError::Truncated);
        }
        let mut out = Vec::with_capacity(size);
        for piece in pieces {
            out.extend_from_slice(self.bytes.get(piece).ok_or(EntryError::Truncated)?);
        }
        Ok(Cow::Owned(out))
    }
}

/// What the header says that anything is found by (2.2).
struct Header {
    version: u16,
    sector: usize,
    directory_len: u32,
    fat_len: u32,
    directory: u32,
    cutoff: u64,
    mini_fat: u32,
    mini_fat_len: u32,
    difat: u32,
    difat_len: u32,
}

impl Header {
    fn read(bytes: &[u8]) -> Result<Header, Error> {
        if bytes.len() < HEADER_LEN {
            return Err(Error::BadHeader);
        }
        let short = |at| le16(bytes, at).unwrap_or(0);
        let long = |at| le32(bytes, at).unwrap_or(0);
        let version = short(26);
        if version != 3 && version != 4 {
            return Err(Error::UnsupportedVersion(version));
        }
        // The size is what the field says it is, whichever the version goes with.
        // The byte order is not asked about: the format has one.
        let sector = match (short(30), short(32)) {
            (9, 6) => 512,
            (12, 6) => 4_096,
            _ => return Err(Error::BadHeader),
        };
        Ok(Header {
            version,
            sector,
            directory_len: long(40),
            fat_len: long(44),
            directory: long(48),
            cutoff: u64::from(long(56)),
            mini_fat: long(60),
            mini_fat_len: long(64),
            difat: long(68),
            difat_len: long(72),
        })
    }
}

/// How many sectors a file of `len` bytes has behind its header, of which the last
/// may be there in part.
fn sectors_in(len: usize, sector: usize) -> u32 {
    let behind = len.saturating_sub(sector).div_ceil(sector);
    u32::try_from(behind)
        .unwrap_or(u32::MAX)
        .min(LAST_SECTOR + 1)
}

/// Whose a sector is while the chains are followed: nobody's, the file's own
/// tables', or that of the entry which is this many less one of [`FIRST_ENTRY`].
const NOBODY: u32 = 0;
const TABLES: u32 = 1;
const FIRST_ENTRY: u32 = 2;

/// Why a chain cannot be followed on.
enum Broken {
    /// It ends, or leads to a sector that there is none of.
    Short,
    /// It leads to a sector that is this owner's already.
    Taken(u32),
}

/// Writes down that sector `at` is `owner`'s.
fn claim(owners: &mut [u32], owner: u32, at: u32, steps: &mut u64) -> Result<(), Broken> {
    step(steps, 1);
    let slot = owners.get_mut(at as usize).ok_or(Broken::Short)?;
    if *slot != NOBODY {
        return Err(Broken::Taken(*slot));
    }
    *slot = owner;
    Ok(())
}

impl Tables {
    /// Where sector `at` begins in the file: `(at + 1) x size`, the header being in
    /// front of the first (2.3).
    fn offset(&self, at: u32) -> Option<usize> {
        if at >= self.count {
            return None;
        }
        let behind = usize::try_from(at).ok()?.checked_add(1)?;
        behind.checked_mul(self.sector)
    }

    /// The `place`-th number of sector `at`.
    fn number(&self, bytes: &[u8], at: u32, place: usize) -> Option<u32> {
        le32(bytes, self.offset(at)?.checked_add(place.checked_mul(4)?)?)
    }

    /// What `table`, whose own sectors these are, says follows sector `at`:
    /// [`FREE`] where it says nothing.
    fn next(&self, bytes: &[u8], table: &[u32], at: u32) -> u32 {
        let per_sector = self.sector / 4;
        let at = at as usize;
        table
            .get(at / per_sector)
            .and_then(|&sector| self.number(bytes, sector, at % per_sector))
            .unwrap_or(FREE)
    }

    /// Finds the sectors of the FAT by the DIFAT (2.5), and gives how many of them
    /// it lists and how many sectors it has of its own.
    fn read_fat(
        &mut self,
        bytes: &[u8],
        header: &Header,
        owners: &mut [u32],
        steps: &mut u64,
        warn: &mut impl FnMut(Warning),
    ) -> (u32, u32) {
        let per_sector = self.sector / 4;
        // What the FAT says past the end of the file it says of nothing.
        let needed = (self.count as usize).div_ceil(per_sector);
        let mut fat = Vec::new();
        let mut listed = 0u32;
        let mut list = |sector: Option<u32>, owners: &mut [u32], steps: &mut u64| {
            step(steps, 1);
            // The rest of a list is free, and a place in it that is free before one
            // that is not is of a part of the FAT that is nowhere.
            let mut found = sector.unwrap_or(FREE);
            if found != FREE {
                listed = listed.saturating_add(1);
                if claim(owners, TABLES, found, steps).is_err() {
                    warn(Warning::TableCut);
                    found = FREE;
                }
            }
            if fat.len() < needed {
                fat.push(found);
            }
        };
        for place in 0..HEADER_DIFAT_LEN {
            list(le32(bytes, HEADER_DIFAT + 4 * place), owners, steps);
        }
        // A file that needs no more of the list may have anything for where it goes
        // on.
        let mut own = 0u32;
        let mut is_cut = false;
        if header.difat_len != 0 || header.fat_len as usize > HEADER_DIFAT_LEN {
            let mut at = header.difat;
            while at != END_OF_CHAIN && !is_cut {
                is_cut = claim(owners, TABLES, at, steps).is_err();
                if !is_cut {
                    own = own.saturating_add(1);
                    for place in 0..per_sector - 1 {
                        list(self.number(bytes, at, place), owners, steps);
                    }
                    at = self.number(bytes, at, per_sector - 1).unwrap_or(FREE);
                }
            }
        }
        if is_cut {
            warn(Warning::TableCut);
        }
        self.fat = fat;
        (listed, own)
    }

    /// Follows a chain of the FAT's that is one of the file's own to its end, and
    /// puts its sectors into `out`. Whether it ended as a chain does.
    fn follow(
        &self,
        bytes: &[u8],
        owners: &mut [u32],
        start: u32,
        steps: &mut u64,
        out: &mut Vec<u32>,
    ) -> bool {
        let mut at = start;
        while at != END_OF_CHAIN {
            if claim(owners, TABLES, at, steps).is_err() {
                return false;
            }
            out.push(at);
            at = self.next(bytes, &self.fat, at);
        }
        true
    }

    fn is_mini(&self, size: u64) -> bool {
        size < self.cutoff
    }

    fn sector_len(&self, is_mini: bool) -> usize {
        if is_mini {
            MINI_SECTOR
        } else {
            self.sector
        }
    }

    /// Where the `size` bytes are of a stream that begins at `start` and whose
    /// chain is known to be whole, those that lie side by side as one.
    fn pieces(&self, bytes: &[u8], start: u32, size: usize) -> Option<Vec<Range<usize>>> {
        let is_mini = self.is_mini(size as u64);
        let len = self.sector_len(is_mini);
        let table = if is_mini { &self.mini_fat } else { &self.fat };
        let mut pieces: Vec<Range<usize>> = Vec::new();
        let mut left = size;
        let mut at = start;
        while left > 0 {
            let from = if is_mini {
                let from = (at as usize).checked_mul(MINI_SECTOR)?;
                let sector = *self.mini.get(from / self.sector)?;
                self.offset(sector)?.checked_add(from % self.sector)?
            } else {
                self.offset(at)?
            };
            let taken = left.min(len);
            let to = from.checked_add(taken)?;
            // The last sector of a file that was cut off is there in part.
            if to > bytes.len() {
                return None;
            }
            match pieces.last_mut() {
                Some(last) if last.end == from => last.end = to,
                _ => pieces.push(from..to),
            }
            left -= taken;
            at = self.next(bytes, table, at);
        }
        Some(pieces)
    }
}

/// The directory: its sectors, in the order of its chain (2.6).
struct Directory<'b> {
    bytes: &'b [u8],
    tables: &'b Tables,
    sectors: &'b [u32],
    is_v3: bool,
}

/// An entry of it, as it stands.
struct Raw<'b> {
    bytes: &'b [u8],
    kind: Option<Kind>,
    left: u32,
    right: u32,
    child: u32,
    start: u32,
    size: u64,
}

impl<'b> Directory<'b> {
    /// How many entries there is room for.
    fn len(&self) -> usize {
        self.sectors.len() * (self.tables.sector / ENTRY_LEN)
    }

    fn entry(&self, id: u32) -> Option<Raw<'b>> {
        let per_sector = self.tables.sector / ENTRY_LEN;
        let id = usize::try_from(id).ok()?;
        let at = self.tables.offset(*self.sectors.get(id / per_sector)?)?;
        let at = at.checked_add((id % per_sector) * ENTRY_LEN)?;
        let bytes = self.bytes.get(at..at.checked_add(ENTRY_LEN)?)?;
        let size = le64(bytes, 120)?;
        Some(Raw {
            bytes,
            kind: match *bytes.get(66)? {
                1 => Some(Kind::Storage),
                2 => Some(Kind::Stream),
                5 => Some(Kind::Root),
                _ => None,
            },
            left: le32(bytes, 68)?,
            right: le32(bytes, 72)?,
            child: le32(bytes, 76)?,
            start: le32(bytes, 116)?,
            // The upper half of a version 3 file's sizes is what its writer had in
            // memory (2.6.1, *Stream Size*).
            size: if self.is_v3 { size & 0xFFFF_FFFF } else { size },
        })
    }

    /// Every entry that the tree of names leads to, those of one storage side by
    /// side, and where the stream of each begins.
    ///
    /// Each storage's entries are a binary tree of siblings, which is walked in its
    /// order with a stack that holds the entries yet to be passed: a tree may be as
    /// deep as the directory is long. An entry is one of one storage, so each is
    /// looked at once, whatever leads to it.
    fn tree(
        &self,
        root: &Raw<'_>,
        limits: &Limits,
        steps: &mut u64,
        warn: &mut impl FnMut(Warning),
    ) -> Result<(Vec<Entry>, Vec<u32>), Error> {
        let mut seen = vec![false; self.len()];
        if let Some(first) = seen.first_mut() {
            *first = true;
        }
        let mut entries = vec![root.entry(Kind::Root, None, 0, steps, warn)];
        let mut starts = vec![root.start];
        // The first of the siblings in each storage; nothing for a stream.
        let mut trees = vec![root.child];
        if limits.max_entries == 0 {
            return Err(Error::TooManyEntries);
        }
        let mut storage = 0;
        while let Some(&tree) = trees.get(storage) {
            let first = entries.len();
            let mut open: Vec<Raw<'_>> = Vec::new();
            let mut at = tree;
            loop {
                while at != FREE {
                    step(steps, 1);
                    let is_new = usize::try_from(at)
                        .ok()
                        .and_then(|at| seen.get_mut(at))
                        .is_some_and(|seen| !std::mem::replace(seen, true));
                    let Some(raw) = is_new.then(|| self.entry(at)).flatten() else {
                        warn(Warning::BadEntry { id: at });
                        break;
                    };
                    if !matches!(raw.kind, Some(Kind::Storage | Kind::Stream)) {
                        // Its place in the tree is still a place in it.
                        warn(Warning::BadEntry { id: at });
                    }
                    at = raw.left;
                    open.push(raw);
                }
                let Some(raw) = open.pop() else { break };
                at = raw.right;
                let Some(kind @ (Kind::Storage | Kind::Stream)) = raw.kind else {
                    continue;
                };
                let index = entries.len();
                if index >= limits.max_entries {
                    return Err(Error::TooManyEntries);
                }
                entries.push(raw.entry(kind, Some(storage), index, steps, warn));
                starts.push(raw.start);
                trees.push(if kind == Kind::Storage {
                    raw.child
                } else {
                    FREE
                });
            }
            let children = first..entries.len();
            if let Some(entry) = entries.get_mut(storage) {
                entry.children = children;
            }
            storage += 1;
        }
        Ok((entries, starts))
    }
}

impl Raw<'_> {
    fn entry(
        &self,
        kind: Kind,
        parent: Option<usize>,
        index: usize,
        steps: &mut u64,
        warn: &mut impl FnMut(Warning),
    ) -> Entry {
        let bytes = self.bytes;
        let is_storage = kind != Kind::Stream;
        let time = |at| {
            if is_storage {
                le64(bytes, at).unwrap_or(0)
            } else {
                0
            }
        };
        let class_id = bytes.get(80..96).and_then(|id| id.try_into().ok());
        Entry {
            name: self.name(index, steps, warn),
            kind,
            size: if is_storage { 0 } else { self.size },
            parent,
            children: index..index,
            class_id: class_id.filter(|_| is_storage).unwrap_or_default(),
            state_bits: if is_storage {
                le32(bytes, 96).unwrap_or(0)
            } else {
                0
            },
            created: time(100),
            modified: time(108),
            index,
        }
    }

    /// The name: UTF-16 to the null that ends it, which the length counts (2.6.1).
    fn name(&self, index: usize, steps: &mut u64, warn: &mut impl FnMut(Warning)) -> String {
        let field = self.bytes.get(..64).unwrap_or_default();
        let stated = usize::from(le16(self.bytes, 64).unwrap_or(0));
        let is_stated = (2..=64).contains(&stated) && stated % 2 == 0;
        let field = if is_stated {
            field.get(..stated).unwrap_or(field)
        } else {
            field
        };
        let units = field
            .chunks_exact(2)
            .map(|unit| u16::from_le_bytes([unit[0], unit[1]]))
            .take_while(|&unit| unit != 0);
        let mut is_text = true;
        let mut len = 0;
        let name: String = char::decode_utf16(units)
            .map(|c| {
                len += 1;
                c.unwrap_or_else(|_| {
                    is_text = false;
                    char::REPLACEMENT_CHARACTER
                })
            })
            .collect();
        step(steps, len);
        if !is_stated || !is_text {
            warn(Warning::BadName { index });
        }
        name
    }
}

/// Whether two names are one (2.6.4): as long in UTF-16, and the same unit for unit
/// where each is made a capital by the mapping that gives one character for one.
fn is_same_name(a: &str, b: &str) -> bool {
    a.encode_utf16()
        .map(capital)
        .eq(b.encode_utf16().map(capital))
}

/// `unit` as a capital. Half of a surrogate pair is never one (2.6.4).
fn capital(unit: u16) -> u16 {
    let Some(mut mapped) = char::from_u32(u32::from(unit)).map(char::to_uppercase) else {
        return unit;
    };
    match (mapped.next(), mapped.next()) {
        (Some(one), None) => u16::try_from(u32::from(one)).unwrap_or(unit),
        _ => unit,
    }
}

/// `n` steps more, saturating.
fn step(steps: &mut u64, n: usize) {
    *steps = steps.saturating_add(u64::try_from(n).unwrap_or(u64::MAX));
}

fn le16(bytes: &[u8], at: usize) -> Option<u16> {
    let field = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(field.try_into().ok()?))
}

fn le32(bytes: &[u8], at: usize) -> Option<u32> {
    let field = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(field.try_into().ok()?))
}

fn le64(bytes: &[u8], at: usize) -> Option<u64> {
    let field = bytes.get(at..at.checked_add(8)?)?;
    Some(u64::from_le_bytes(field.try_into().ok()?))
}

#[cfg(test)]
mod tests;
