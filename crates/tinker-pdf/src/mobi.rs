//! The books of Mobipocket's family, MOBI and PRC and the PalmDOC they come from, as
//! what is in the file: a Palm database of records, the headers in its first record, and
//! the text in those that follow.
//!
//! Feature documentation: `docs/features/epub.md`, "What a Mobipocket file holds".
//!
//! Written from the format's published descriptions, the MobileRead wiki's pages on PDB,
//! PalmDOC and MOBI. Three layers, each a value to be had by itself:
//!
//! 1. [`PalmDatabase`] is the container: a header of 78 bytes, a list of where each
//!    record begins, and the records, one after another.
//! 2. [`MobiBook`] is the database of a book. Its first record has a [`TextHeader`], which
//!    says how the text is compressed and how many records it is in, and in most files a
//!    [`MobiHeader`] behind it, with the book's name and its [`ExthRecord`]s.
//! 3. [`MobiBook::text_record`] is one record of the text, without the entries that may
//!    stand behind it, and as it was before it was compressed.
//!
//! What the text is, markup with places in it, and the pictures and tables that the other
//! records are, is not read here.
//!
//! # A book, read
//!
//! Its name, who wrote it and the text, which is markup:
//!
//! ```
//! # let file = b"The_mill\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0_\0\0\0\0\0\
//! #     \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0BOOKMOBI\0\0\0\0\0\0\0\0\0\x02\0\0\0`\0\0\0\0\0\0\
//! #     \x017\0\0\0\x02\0\0\0\x02\0\0\0\0\0`\0\x01\x10\0\0\0\0\0MOBI\0\0\0t\0\0\0\x02\0\0\xFD\
//! #     \xE9\0\0\0M\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\0\0\0\0\0\0\x02\0\0\0\xB8\0\0\0\x1F\0\0\0\t\0\0\0\0\0\0\0\0\0\0\0\x04\xFF\
//! #     \xFF\xFF\xFF\xFF\xFF\xFF\xFF\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0@EXTH\0\0\02\0\0\0\x03\0\0\
//! #     \0d\0\0\0\x10J. Marsh\0\0\x02\x0C\0\0\0\nen\0\0\0\xC9\0\0\0\x0C\0\0\0\0\0\0The mill, \
//! #     and what became of it<html><body><h1>The\xEDill</\x80h<p>It\xF3tood\xE2y\xF4\x80\xE0r\
//! #     iver\xF5ntil\x80\x87\xF4ook\xE9t.</p></\x82k/\x82\xD2";
//! use tinker_pdf::mobi::{MobiBook, TextEncoding};
//!
//! let book = MobiBook::read(file.to_vec())?;
//! assert_eq!(book.title()?, "The mill, and what became of it");
//! let encoding: TextEncoding = book.encoding()?;
//! // An author is a record of kind 100.
//! let metadata = book.metadata()?;
//! let author = metadata.iter().find(|record| record.kind == 100).ok_or("an author")?;
//! assert_eq!(encoding.decode(&author.data), "J. Marsh");
//! let text = encoding.decode(&book.text()?);
//! assert!(text.starts_with("<html><body><h1>The mill</h1><p>It stood by the river"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What the headers say is there by the names of its fields, and what has none
//! of this module's by where it stands:
//!
//! ```
//! # let file = b"The_mill\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0_\0\0\0\0\0\
//! #     \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0BOOKMOBI\0\0\0\0\0\0\0\0\0\x02\0\0\0`\0\0\0\0\0\0\
//! #     \x017\0\0\0\x02\0\0\0\x02\0\0\0\0\0`\0\x01\x10\0\0\0\0\0MOBI\0\0\0t\0\0\0\x02\0\0\xFD\
//! #     \xE9\0\0\0M\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\0\0\0\0\0\0\x02\0\0\0\xB8\0\0\0\x1F\0\0\0\t\0\0\0\0\0\0\0\0\0\0\0\x04\xFF\
//! #     \xFF\xFF\xFF\xFF\xFF\xFF\xFF\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0@EXTH\0\0\02\0\0\0\x03\0\0\
//! #     \0d\0\0\0\x10J. Marsh\0\0\x02\x0C\0\0\0\nen\0\0\0\xC9\0\0\0\x0C\0\0\0\0\0\0The mill, \
//! #     and what became of it<html><body><h1>The\xEDill</\x80h<p>It\xF3tood\xE2y\xF4\x80\xE0r\
//! #     iver\xF5ntil\x80\x87\xF4ook\xE9t.</p></\x82k/\x82\xD2";
//! use tinker_pdf::mobi::{
//!     ExthRecord, MobiBook, MobiHeader, PalmRecord, TextCompression, TextHeader,
//! };
//!
//! let book = MobiBook::read(file.to_vec())?;
//! let header: TextHeader = book.header;
//! assert_eq!((header.compression, header.text_length), (TextCompression::PalmDoc, 96));
//! // The language is at offset 92 of the first record, and 9 is English.
//! let mobi: &MobiHeader = book.mobi.as_ref().ok_or("it is no PalmDOC")?;
//! assert_eq!((mobi.locale, mobi.word(92)), (Some(9), Some(9)));
//! // Kind 201 says which of the pictures the cover is.
//! let metadata = book.metadata()?;
//! let cover = metadata.iter().find(|record| record.kind == 201);
//! assert_eq!(cover.and_then(ExthRecord::number), Some(0));
//! let text: &PalmRecord = &book.database.records[1];
//! assert_eq!(text.range.end, file.len());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! One whose text is damaged still has a name, and says which record of the
//! text it is:
//!
//! ```
//! # let file = b"The_mill\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0_\0\0\0\0\0\
//! #     \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0BOOKMOBI\0\0\0\0\0\0\0\0\0\x02\0\0\0`\0\0\0\0\0\0\
//! #     \x017\0\0\0\x02\0\0\0\x02\0\0\0\0\0`\0\x01\x10\0\0\0\0\0MOBI\0\0\0t\0\0\0\x02\0\0\xFD\
//! #     \xE9\0\0\0M\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\
//! #     \0\0\0\0\0\0\0\0\0\0\0\x02\0\0\0\xB8\0\0\0\x1F\0\0\0\t\0\0\0\0\0\0\0\0\0\0\0\x04\xFF\
//! #     \xFF\xFF\xFF\xFF\xFF\xFF\xFF\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0@EXTH\0\0\02\0\0\0\x03\0\0\
//! #     \0d\0\0\0\x10J. Marsh\0\0\x02\x0C\0\0\0\nen\0\0\0\xC9\0\0\0\x0C\0\0\0\0\0\0The mill, \
//! #     and what became of it<html><body><h1>The\xEDill</\x80h<p>It\xF3tood\xE2y\xF4\x80\xE0r\
//! #     iver\xF5ntil\x80\x87\xF4ook\xE9t.</p></\x82k/\x82\xD2";
//! use tinker_pdf::mobi::{MobiBook, MobiError};
//!
//! // Without its last byte, as a download that broke off leaves it.
//! let book = MobiBook::read(file[..file.len() - 1].to_vec())?;
//! assert_eq!(book.title()?, "The mill, and what became of it");
//! assert_eq!(book.text_record(0), Err(MobiError::TextMalformed(0)));
//! assert_eq!(book.text_record(1), Err(MobiError::NoSuchRecord(1)));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What refuses, and what that costs
//!
//! A record that is not as the description has it is a [`MobiError`] that says which it is
//! and why, and nothing is guessed at. **Each is refused where it is asked for**: a book
//! whose title lies outside its first record still has a text, and one whose hundredth
//! record of it is damaged has the ninety-nine before it.
//!
//! No bound of this module's own is needed. There are no more records than two bytes
//! count, none of them overlaps another, and a compressed one comes to no more than five
//! times its length, ten bytes to a pair of two.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use tinker_pdf_xml::encoding::SingleByte;

/// Where a database's list of records begins (PDB, *Palm Database Format*).
const RECORD_LIST: usize = 78;

/// How long an entry of that list is.
const RECORD_ENTRY: usize = 8;

/// How long a [`TextHeader`] is, behind which a [`MobiHeader`] begins.
const TEXT_HEADER: usize = 16;

/// The number that stands for a record or a table there is none of.
const NONE: u32 = u32::MAX;

/// Seconds from the beginning of 1904 to that of 1970.
const FROM_1904: i64 = 2_082_844_800;

/// Why something of a book cannot be read.
///
/// Remedy: get the book again from where it came: this copy is damaged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MobiError {
    /// The bytes end inside the header of a database or its list of records.
    Truncated,
    /// A record, by its number, that begins before the one in front of it ends, inside
    /// the list of the records, or past the end of the file.
    RecordOutOfPlace(usize),
    /// The database is none of a book's: its type and its creator are neither
    /// `BOOK` and `MOBI` nor those of a PalmDOC, `TEXt` and `REAd` or `TlDc`.
    ///
    /// Remedy: look at what the file is: it is no book of this format.
    NotABook,
    /// There is no such record in the database, or, asked for one of the text, none in
    /// that.
    ///
    /// Remedy: ask for a record that the book has. Records count from 0.
    NoSuchRecord(usize),
    /// The first record ends inside a header that is in it, or the header says that it
    /// is shorter than what says so.
    HeaderCut,
    /// The first record says that there are more records of text than there are records.
    TooFewRecords,
    /// The text is compressed in a way that none of the format's numbers, which this is,
    /// stands for.
    ///
    /// Remedy: read the book with the program that made it, or have it as EPUB.
    UnknownCompression(u16),
    /// The text is compressed by *HUFF/CDIC*, which is not read here.
    ///
    /// Remedy: have the book written as EPUB, or as MOBI with the older
    /// compression.
    HuffmanCompressed,
    /// The text is encrypted, by the scheme of this number.
    ///
    /// Remedy: read the book with the program that has its key. The engine has
    /// none.
    Encrypted(u16),
    /// The header names an encoding, by this number, that is neither windows-1252
    /// (1252) nor UTF-8 (65001).
    ///
    /// Remedy: have the book written as EPUB, or in UTF-8.
    UnknownEncoding(u32),
    /// The header says that it has records of metadata and they do not stand behind it,
    /// or one of them is not in them whole.
    MetadataMalformed,
    /// The name of the book is not inside the first record.
    TitleOutOfPlace,
    /// What stands behind the text in one of its records, by its number, is longer than
    /// the record is.
    TrailerMalformed(usize),
    /// A compressed record of the text, by its number, ends inside a pair or a run of
    /// literals, or copies from before its beginning.
    TextMalformed(usize),
}

impl fmt::Display for MobiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MobiError::Truncated => f.write_str("the file ends inside the list of its records"),
            MobiError::RecordOutOfPlace(record) => {
                write!(f, "record {record} does not lie behind the one before it")
            }
            MobiError::NotABook => f.write_str("the database is not a book's"),
            MobiError::NoSuchRecord(record) => write!(f, "there is no record {record}"),
            MobiError::HeaderCut => f.write_str("the first record ends inside its header"),
            MobiError::TooFewRecords => f.write_str("there are fewer records than the text is in"),
            MobiError::UnknownCompression(number) => {
                write!(f, "no compression has the number {number}")
            }
            MobiError::HuffmanCompressed => {
                f.write_str("the text is compressed by HUFF/CDIC, which is not read")
            }
            MobiError::Encrypted(scheme) => write!(f, "the text is encrypted, by scheme {scheme}"),
            MobiError::UnknownEncoding(number) => {
                write!(f, "no encoding of a book has the number {number}")
            }
            MobiError::MetadataMalformed => f.write_str("the book's metadata are malformed"),
            MobiError::TitleOutOfPlace => {
                f.write_str("the book's name is not inside the first record")
            }
            MobiError::TrailerMalformed(record) => {
                write!(
                    f,
                    "what stands behind the text of record {record} is malformed"
                )
            }
            MobiError::TextMalformed(record) => {
                write!(f, "the compressed text of record {record} is malformed")
            }
        }
    }
}

impl std::error::Error for MobiError {}

/// Two bytes of `bytes` at an offset, the most significant first, as every number of the
/// format is.
fn half(bytes: &[u8], at: usize) -> Option<u16> {
    let bytes = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes(bytes.try_into().ok()?))
}

/// Four bytes, likewise.
fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

fn four(bytes: &[u8], at: usize) -> Option<[u8; 4]> {
    word(bytes, at).map(u32::to_be_bytes)
}

/// A Palm database: a file of records, each a run of bytes with a number for a name.
///
/// ```
/// # fn main() -> Result<(), tinker_pdf::mobi::MobiError> {
/// # let mut file = vec![0u8; 78 + 8];
/// # file[..5].copy_from_slice(b"Notes");
/// # file[60..68].copy_from_slice(b"DATALSdb");
/// # file[77] = 1;
/// # file[81] = 86;
/// # file.extend_from_slice(b"one");
/// use tinker_pdf::mobi::PalmDatabase;
///
/// let database = PalmDatabase::read(file)?;
/// assert_eq!(database.name, "Notes");
/// assert_eq!((&database.kind, &database.creator), (b"DATA", b"LSdb"));
/// assert_eq!(database.record(0), Some(b"one".to_vec()));
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PalmDatabase {
    bytes: Arc<[u8]>,
    /// What the database is called, of 31 characters at the most: for a book its title as
    /// a rule, as much of it as that has room for. Its bytes past ASCII are read as
    /// windows-1252, since nothing says what they are in.
    pub name: String,
    /// Its attributes, a bit to each.
    pub attributes: u16,
    /// The version of its application's format that it is in.
    pub version: u16,
    /// When it was made, in seconds from the beginning of 1970; `None` where it does not
    /// say. The format has these times count from 1904 and many a writer from 1970, and
    /// which of the two one does is told by its highest bit.
    pub created: Option<i64>,
    /// When it was last changed, likewise.
    pub modified: Option<i64>,
    /// When it was last backed up, likewise.
    pub backed_up: Option<i64>,
    /// What kind of database it is, by four characters.
    pub kind: [u8; 4],
    /// The application whose it is, likewise.
    pub creator: [u8; 4],
    /// What its list says of each record, in their order.
    pub records: Vec<PalmRecord>,
}

/// What a database's list says of one record.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PalmRecord {
    /// Its attributes, and in the lowest four bits the category it is in.
    pub attributes: u8,
    /// The number that it keeps whatever its place is.
    pub unique_id: u32,
    /// Where it is in the file.
    pub range: Range<usize>,
}

/// A time of a database.
fn seconds(stated: u32) -> Option<i64> {
    match stated {
        0 => None,
        // The highest bit is set of every time since 1972 that counts from 1904, and of
        // none before 2038 that counts from 1970.
        stated if stated >> 31 == 1 => Some(i64::from(stated) - FROM_1904),
        stated => Some(i64::from(stated)),
    }
}

impl PalmDatabase {
    /// Reads a database's header and the list of its records.
    ///
    /// # Errors
    /// [`MobiError::Truncated`] and [`MobiError::RecordOutOfPlace`].
    pub fn read(bytes: impl Into<Arc<[u8]>>) -> Result<PalmDatabase, MobiError> {
        let bytes: Arc<[u8]> = bytes.into();
        let cut = MobiError::Truncated;
        let at = |at| word(&bytes, at).ok_or(cut);
        let name = bytes.get(..32).ok_or(cut)?;
        let name = name.split(|&b| b == 0).next().unwrap_or_default();
        let count = usize::from(half(&bytes, 76).ok_or(cut)?);
        let list = RECORD_LIST..RECORD_LIST + count * RECORD_ENTRY;
        let entries = bytes.get(list.clone()).ok_or(cut)?;
        let mut records: Vec<PalmRecord> = Vec::with_capacity(count);
        for (number, entry) in entries.chunks_exact(RECORD_ENTRY).enumerate() {
            let begins = word(entry, 0).and_then(|begins| usize::try_from(begins).ok());
            let begins = begins.ok_or(MobiError::RecordOutOfPlace(number))?;
            let before = records.last().map_or(list.end, |before| before.range.start);
            if begins < before || begins > bytes.len() {
                return Err(MobiError::RecordOutOfPlace(number));
            }
            if let Some(before) = records.last_mut() {
                before.range.end = begins;
            }
            let named = word(entry, 4).unwrap_or_default();
            records.push(PalmRecord {
                attributes: (named >> 24) as u8,
                unique_id: named & 0xFF_FFFF,
                range: begins..bytes.len(),
            });
        }
        Ok(PalmDatabase {
            name: SingleByte::Windows1252.decode(name).0,
            attributes: half(&bytes, 32).ok_or(cut)?,
            version: half(&bytes, 34).ok_or(cut)?,
            created: seconds(at(36)?),
            modified: seconds(at(40)?),
            backed_up: seconds(at(44)?),
            kind: four(&bytes, 60).ok_or(cut)?,
            creator: four(&bytes, 64).ok_or(cut)?,
            records,
            bytes,
        })
    }

    /// The bytes of the record of that number, the first of which is nought.
    #[must_use]
    pub fn record(&self, number: usize) -> Option<Vec<u8>> {
        self.bytes_of(number).map(<[u8]>::to_vec)
    }

    /// [`PalmDatabase::record`], where they are in the file.
    fn bytes_of(&self, number: usize) -> Option<&[u8]> {
        self.bytes.get(self.records.get(number)?.range.clone())
    }
}

/// How the records of a book's text are compressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextCompression {
    /// They are the text.
    Stored,
    /// By PalmDOC's pairs of a distance and a length.
    PalmDoc,
    /// By *HUFF/CDIC*, codes of a table that is in records of its own.
    Huffman,
}

/// What the first sixteen bytes of a book's first record say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextHeader {
    /// How the text is compressed.
    pub compression: TextCompression,
    /// How many bytes all of the text is, before it was compressed.
    pub text_length: u32,
    /// How many records the text is in, which follow the first.
    pub text_records: u16,
    /// How many bytes of the text a record has at the most.
    pub record_size: u16,
    /// The number of the scheme that the text is encrypted by, and nought where it is not.
    /// Of a PalmDOC, which has none, what stands there is where its reader had got to.
    pub encryption: u16,
}

/// What encoding a book's text and its metadata are in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextEncoding {
    /// windows-1252, which the header has as 1252, and a book without one is in.
    Windows1252,
    /// UTF-8, which it has as 65001.
    Utf8,
}

impl TextEncoding {
    /// Bytes in this encoding as text, what is none of it as U+FFFD.
    #[must_use]
    pub fn decode(self, bytes: &[u8]) -> String {
        match self {
            TextEncoding::Windows1252 => SingleByte::Windows1252.decode(bytes).0,
            TextEncoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        }
    }
}

/// The header that begins with `MOBI`, behind the [`TextHeader`]: what it says that is
/// known, each `None` where it is too short to have it, and where it says that there is
/// none.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MobiHeader {
    bytes: Vec<u8>,
    /// What kind of publication this is, by its number: 2 is a book of Mobipocket's, and
    /// 248 one of the format 8.
    pub kind: u32,
    /// What the text is in, by its number ([`MobiBook::encoding`]).
    pub encoding: u32,
    /// The number that is this book's.
    pub unique_id: u32,
    /// The version of the format that the file is in.
    pub version: u32,
    /// The first record that is none of the text's.
    pub first_non_text: Option<u32>,
    /// The language that the book is in, a Windows locale: the main one in its lowest
    /// byte and the dialect in the next.
    pub locale: Option<u32>,
    /// The version of the format that a reader has to know.
    pub minimum_version: Option<u32>,
    /// The first record that is a picture.
    pub first_image: Option<u32>,
    /// The first record of the tables that a [`TextCompression::Huffman`] text is read
    /// by.
    pub first_huffman: Option<u32>,
    /// How many of them there are.
    pub huffman_records: Option<u32>,
    /// The first record of the index that the book's table of contents is.
    pub contents_index: Option<u32>,
    /// What stands behind the text in each of its records, a bit to each.
    pub trailers: u32,
}

impl MobiHeader {
    /// The four bytes at `offset` of the first record as a number, the way the format's
    /// descriptions count: the header begins at 16. `None` for what is not inside it.
    #[must_use]
    pub fn word(&self, offset: usize) -> Option<u32> {
        word(&self.bytes, offset.checked_sub(TEXT_HEADER)?)
    }

    /// The number of a record that stands there, or of a table.
    fn number(&self, offset: usize) -> Option<u32> {
        self.word(offset).filter(|&number| number != NONE)
    }
}

/// One record of a book's metadata, of the header that begins with `EXTH`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExthRecord {
    /// What it is of, by its number: 100 is an author, 101 the publisher, 103 a
    /// description, 105 a subject, 503 the title, 524 the language.
    pub kind: u32,
    /// What it says: text in the book's encoding, or a number, by its kind.
    pub data: Vec<u8>,
}

impl ExthRecord {
    /// What it says as a number, where that is of four bytes.
    #[must_use]
    pub fn number(&self) -> Option<u32> {
        word(&self.data, 0).filter(|_| self.data.len() == 4)
    }
}

/// The database of a book, and the headers in its first record.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MobiBook {
    /// The database it is.
    pub database: PalmDatabase,
    /// What its first record begins with.
    pub header: TextHeader,
    /// What it has besides, which a PalmDOC has not.
    pub mobi: Option<MobiHeader>,
}

impl MobiBook {
    /// Reads a database and the headers of the book that it is.
    ///
    /// # Errors
    /// [`PalmDatabase::read`]'s; [`MobiError::NotABook`], [`MobiError::HeaderCut`],
    /// [`MobiError::UnknownCompression`] and [`MobiError::TooFewRecords`].
    pub fn read(bytes: impl Into<Arc<[u8]>>) -> Result<MobiBook, MobiError> {
        let database = PalmDatabase::read(bytes)?;
        let is_a_book = matches!(
            (&database.kind, &database.creator),
            (b"BOOK", b"MOBI") | (b"TEXt", b"REAd" | b"TlDc")
        );
        if !is_a_book {
            return Err(MobiError::NotABook);
        }
        let first = database.bytes_of(0).ok_or(MobiError::NoSuchRecord(0))?;
        let cut = MobiError::HeaderCut;
        let at = |at| half(first, at).ok_or(cut);
        let header = TextHeader {
            compression: match at(0)? {
                1 => TextCompression::Stored,
                2 => TextCompression::PalmDoc,
                17_480 => TextCompression::Huffman,
                other => return Err(MobiError::UnknownCompression(other)),
            },
            text_length: word(first, 4).ok_or(cut)?,
            text_records: at(8)?,
            record_size: at(10)?,
            encryption: at(12)?,
        };
        half(first, TEXT_HEADER - 2).ok_or(cut)?;
        if usize::from(header.text_records) >= database.records.len() {
            return Err(MobiError::TooFewRecords);
        }
        let is_mobi = &database.kind == b"BOOK" && four(first, TEXT_HEADER) == Some(*b"MOBI");
        let mobi = is_mobi.then(|| mobi_header(first)).transpose()?;
        Ok(MobiBook {
            header,
            mobi,
            database,
        })
    }

    /// What the text and the metadata are in: what the header says, and windows-1252
    /// where there is none.
    ///
    /// # Errors
    /// [`MobiError::UnknownEncoding`].
    pub fn encoding(&self) -> Result<TextEncoding, MobiError> {
        match self.mobi.as_ref().map(|mobi| mobi.encoding) {
            None | Some(1_252) => Ok(TextEncoding::Windows1252),
            Some(65_001) => Ok(TextEncoding::Utf8),
            Some(other) => Err(MobiError::UnknownEncoding(other)),
        }
    }

    /// The name of the book, whole, where its header has one, and else that of the
    /// database.
    ///
    /// # Errors
    /// [`MobiError::TitleOutOfPlace`] and [`MobiBook::encoding`]'s.
    pub fn title(&self) -> Result<String, MobiError> {
        let stated = self
            .mobi
            .as_ref()
            .and_then(|mobi| Some((mobi.word(84)?, mobi.word(88)?)));
        let Some((begins, length)) = stated else {
            return Ok(self.database.name.clone());
        };
        let at = |number| usize::try_from(number).ok();
        let first = self.database.bytes_of(0).unwrap_or_default();
        let name = at(begins).and_then(|begins| {
            let ends = begins.checked_add(at(length)?)?;
            first.get(begins..ends)
        });
        let name = name.ok_or(MobiError::TitleOutOfPlace)?;
        Ok(self.encoding()?.decode(name))
    }

    /// The book's metadata, in the order of the file: none where its header says that
    /// there are none, or there is no header.
    ///
    /// # Errors
    /// [`MobiError::MetadataMalformed`].
    pub fn metadata(&self) -> Result<Vec<ExthRecord>, MobiError> {
        let Some(mobi) = &self.mobi else {
            return Ok(Vec::new());
        };
        if mobi.word(128).is_none_or(|flags| flags & 0x40 == 0) {
            return Ok(Vec::new());
        }
        let first = self.database.bytes_of(0).unwrap_or_default();
        records(
            first
                .get(TEXT_HEADER + mobi.bytes.len()..)
                .unwrap_or_default(),
        )
        .ok_or(MobiError::MetadataMalformed)
    }

    /// The bytes of a record of the text, the first of which is nought, as they were
    /// before they were compressed. What stands behind them for other uses is left out,
    /// and so is the rest of a character that is cut in two, with which the next record
    /// begins.
    ///
    /// # Errors
    /// [`MobiError::NoSuchRecord`], [`MobiError::Encrypted`],
    /// [`MobiError::HuffmanCompressed`], [`MobiError::TrailerMalformed`] and
    /// [`MobiError::TextMalformed`].
    pub fn text_record(&self, number: usize) -> Result<Vec<u8>, MobiError> {
        let is_there = number < usize::from(self.header.text_records);
        let record = self.database.bytes_of(number + 1).filter(|_| is_there);
        let record = record.ok_or(MobiError::NoSuchRecord(number))?;
        if let Some(mobi) = &self.mobi {
            if self.header.encryption != 0 {
                return Err(MobiError::Encrypted(self.header.encryption));
            }
            let text = without_trailers(record, mobi.trailers);
            let text = text.ok_or(MobiError::TrailerMalformed(number))?;
            return self.decompressed(text, number);
        }
        self.decompressed(record, number)
    }

    fn decompressed(&self, record: &[u8], number: usize) -> Result<Vec<u8>, MobiError> {
        match self.header.compression {
            TextCompression::Stored => Ok(record.to_vec()),
            TextCompression::PalmDoc => {
                decompressed(record).ok_or(MobiError::TextMalformed(number))
            }
            TextCompression::Huffman => Err(MobiError::HuffmanCompressed),
        }
    }

    /// All of the text: every record of it, one after another.
    ///
    /// # Errors
    /// Those of [`MobiBook::text_record`], for the first record that has one.
    pub fn text(&self) -> Result<Vec<u8>, MobiError> {
        let mut text = Vec::new();
        for number in 0..usize::from(self.header.text_records) {
            text.append(&mut self.text_record(number)?);
        }
        Ok(text)
    }
}

/// The header that begins with `MOBI` in a book's first record.
fn mobi_header(first: &[u8]) -> Result<MobiHeader, MobiError> {
    let cut = MobiError::HeaderCut;
    // Its length has the eight bytes that it is said in.
    let length = word(first, TEXT_HEADER + 4).and_then(|length| usize::try_from(length).ok());
    let bytes = length.and_then(|length| first.get(TEXT_HEADER..TEXT_HEADER.checked_add(length)?));
    let mut header = MobiHeader {
        bytes: bytes.ok_or(cut)?.to_vec(),
        kind: 0,
        encoding: 0,
        unique_id: 0,
        version: 0,
        first_non_text: None,
        locale: None,
        minimum_version: None,
        first_image: None,
        first_huffman: None,
        huffman_records: None,
        contents_index: None,
        trailers: 0,
    };
    // The first six fields are in every one.
    header.kind = header.word(24).ok_or(cut)?;
    header.encoding = header.word(28).ok_or(cut)?;
    header.unique_id = header.word(32).ok_or(cut)?;
    header.version = header.word(36).ok_or(cut)?;
    header.first_non_text = header.number(80);
    header.locale = header.word(92);
    header.minimum_version = header.word(104);
    header.first_image = header.number(108);
    header.first_huffman = header.number(112);
    header.huffman_records = header.word(116);
    header.contents_index = header.number(244);
    // Only a header of version 5 and later has them, which is long enough to.
    header.trailers = header
        .word(240)
        .filter(|_| header.version >= 5)
        .unwrap_or(0);
    Ok(header)
}

/// The records of metadata that stand at the beginning of `bytes`, behind the header
/// that counts them; `None` where it is not there or they are not in it.
fn records(bytes: &[u8]) -> Option<Vec<ExthRecord>> {
    if four(bytes, 0)? != *b"EXTH" {
        return None;
    }
    // Its length has the twelve bytes of the header, and not what fills it up to a
    // multiple of four.
    let bytes = bytes.get(..usize::try_from(word(bytes, 4)?).ok()?)?;
    let count = word(bytes, 8)?;
    let mut rest = bytes.get(12..)?;
    let mut records = Vec::new();
    for _ in 0..count {
        let length = usize::try_from(word(rest, 4)?).ok()?;
        records.push(ExthRecord {
            kind: word(rest, 0)?,
            data: rest.get(8..length)?.to_vec(),
        });
        rest = rest.get(length..)?;
    }
    Some(records)
}

/// A record of the text without the entries behind it, one to each bit of `trailers`
/// that is set (MOBI, *Trailing entries*): that of the lowest stands first, and all the
/// others end in how long they are. `None` where one is longer than what is left.
fn without_trailers(record: &[u8], trailers: u32) -> Option<&[u8]> {
    let mut rest = record;
    for _ in 0..(trailers >> 1).count_ones() {
        let size = backward(rest)?;
        rest = rest.get(..rest.len().checked_sub(size)?)?;
    }
    if trailers & 1 == 1 {
        // The bytes of a character that goes on in the next record, up to three of them,
        // and how many there are.
        let size = usize::from(*rest.last()? & 3) + 1;
        rest = rest.get(..rest.len().checked_sub(size)?)?;
    }
    Some(rest)
}

/// The number that `bytes` end in, seven bits to a byte, the first of which has its
/// highest bit set (MOBI, *Variable-width integers*): how long an entry is, itself among
/// it. `None` where it does not begin in the last four, and for nought, which is shorter
/// than itself.
fn backward(bytes: &[u8]) -> Option<usize> {
    let mut number = 0;
    for (&byte, place) in bytes.iter().rev().zip([0, 7, 14, 21]) {
        number |= usize::from(byte & 0x7F) << place;
        if byte & 0x80 != 0 {
            return (number > 0).then_some(number);
        }
    }
    None
}

/// A record of PalmDOC's compression as it was before (PalmDOC, *PalmDoc byte pair
/// compression*). `None` where it ends inside something or copies from before its
/// beginning.
fn decompressed(record: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(record.len() * 2);
    let mut rest = record;
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        match byte {
            // So many bytes that are themselves.
            0x01..=0x08 => {
                let (literals, after) = rest.split_at_checked(usize::from(byte))?;
                out.extend_from_slice(literals);
                rest = after;
            }
            0x00 | 0x09..=0x7F => out.push(byte),
            // Eleven bits of how far back, and three of how many, less three.
            0x80..=0xBF => {
                let (&next, after) = rest.split_first()?;
                rest = after;
                let pair = usize::from(byte & 0x3F) << 8 | usize::from(next);
                let (distance, length) = (pair >> 3, (pair & 7) + 3);
                let from = out.len().checked_sub(distance).filter(|_| distance > 0)?;
                // What it copies may be what it has just written.
                for at in from..from + length {
                    out.push(*out.get(at)?);
                }
            }
            // A space and the letter behind it.
            0xC0..=0xFF => out.extend_from_slice(&[b' ', byte ^ 0x80]),
        }
    }
    Some(out)
}
