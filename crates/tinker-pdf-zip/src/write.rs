//! Writing a ZIP, one entry after another, to a sink that is only written to
//! (PKWARE's APPNOTE, whose clauses are named below).
//!
//! # What is held
//!
//! An entry that is there whole ([`Writer::add`]) has its sizes and its checksum
//! in front of its data, where a reader that has not come to the directory yet
//! finds them. One whose data comes a piece at a time ([`Writer::begin`],
//! [`Writer::write`]) has them behind it, in a data descriptor (4.3.9), because
//! the sink is not gone back in. So what the writer holds of an archive is the
//! directory it ends with, a record for each entry, whatever the entries come to.
//!
//! # The same calls write the same bytes
//!
//! When a file was changed and what attributes it has are what the caller says,
//! and what it does not say is a constant ([`Modified::FIRST`], no attributes):
//! nothing is asked of a clock or of a file system. Nor does it show how data was
//! cut into the pieces it came in.
//!
//! # ZIP64
//!
//! The fields of a plain ZIP hold sizes and places below 4 GiB, and fewer than
//! 65 535 entries. Whatever passes that is written in the records of 4.3.14 and
//! 4.5.3, and nothing else is, so that an archive no reader needs them for has
//! none. An entry whose data has not all come may still pass it, so it is written
//! for that unless its caller says at most how long it will be.

use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt;
use std::io::{self, Write};

use tinker_pdf_filters::{crc32, deflate_at, Crc32, DeflateLevel, Deflater};

use crate::local::{
    CENTRAL_SIG, DESCRIPTOR_SIG, EOCD_SIG, FLAG_STREAMED, FLAG_UTF8, LOCAL_SIG, ZIP64_EOCD_SIG,
    ZIP64_LOCATOR_SIG,
};
use crate::BZIP2;

#[cfg(test)]
mod tests;

/// A 32-bit field that says to look in the ZIP64 record (4.4.8, 4.4.16, 4.4.23).
const WIDE: u32 = u32::MAX;
/// The same of a 16-bit one (4.4.21).
const WIDE_COUNT: u16 = u16::MAX;
/// 4.4.2.3: the version of the specification that this is written by, 6.3.
const MADE_BY: u8 = 63;
/// 4.4.3.2: the version a ZIP64 record needs, 4.5.
const NEEDS_ZIP64: u16 = 45;
/// The longest name: 4.4.10 has a directory record's length, with everything in
/// it, be no more than 65 535 bytes, and 46 of them are its fields and 28 a whole
/// ZIP64 extra field.
const LONGEST_NAME: usize = 65_535 - 46 - 28;
/// 4.4.4: the general-purpose flags that are of an entry's method.
const CODING_FLAGS: u16 = 0b110;
/// 4.4.15 for MS-DOS: the bit of the directory attribute byte that says one.
const DOS_DIRECTORY: u32 = 0x10;
/// The most that may come of an entry that is written without ZIP64's records before
/// its sizes are known: what is left below 4 GiB is far more than deflating adds to data
/// that does not get smaller, five bytes to a block of 16 KiB or more.
const MOST_NARROW: u64 = 0xFF00_0000;

/// How an entry's data is kept (4.4.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packing {
    /// As it is, method 0: for what is compressed already, as a picture is.
    Stored,
    /// Deflated, method 8.
    Deflated(DeflateLevel),
}

/// When a file was last changed, as a ZIP says it (4.4.6): the date and the time of
/// day of MS-DOS, from 1980 to 2107 and to two seconds, of whatever zone its reader
/// takes it to be in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Modified {
    date: u16,
    time: u16,
}

impl Modified {
    /// The first there is, midnight of the first of January 1980: what is written for
    /// an entry whose caller says nothing of it.
    pub const FIRST: Modified = Modified {
        date: (1 << 5) | 1,
        time: 0,
    };

    /// A date and a time of day, the second taken down to an even one, or `None` for
    /// one that a ZIP cannot say or that no calendar has.
    #[must_use]
    pub fn new(
        (year, month, day): (u16, u8, u8),
        (hour, minute, second): (u8, u8, u8),
    ) -> Option<Modified> {
        let since = year.checked_sub(1980).filter(|since| *since < 128)?;
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match month {
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            1..=12 => 31,
            _ => return None,
        };
        if !(1..=days).contains(&day) || hour > 23 || minute > 59 || second > 59 {
            return None;
        }
        Some(Modified {
            date: (since << 9) | (u16::from(month) << 5) | u16::from(day),
            time: (u16::from(hour) << 11) | (u16::from(minute) << 5) | u16::from(second / 2),
        })
    }
}

/// The attributes of a file as the system it is of has them (4.4.15), and which that is.
///
/// Its default is a file of MS-DOS with none, which every reader takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attributes {
    /// The system, by its number in 4.4.2.2: 0 is MS-DOS, 3 UNIX.
    pub system: u8,
    /// The attributes, in whatever form that system has them there.
    pub external: u32,
}

/// What an entry is written with, beside its name and its data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryOptions {
    /// How its data is kept.
    pub packing: Packing,
    /// When it was changed.
    pub modified: Modified,
    /// What its system says of it.
    pub attributes: Attributes,
}

impl EntryOptions {
    /// Data kept as it is, and nothing said of the file.
    pub const STORED: EntryOptions = EntryOptions {
        packing: Packing::Stored,
        modified: Modified::FIRST,
        attributes: Attributes {
            system: 0,
            external: 0,
        },
    };

    /// Data deflated at [`DeflateLevel::Ratio`], and nothing said of the file.
    pub const DEFLATED: EntryOptions = EntryOptions {
        packing: Packing::Deflated(DeflateLevel::Ratio),
        ..EntryOptions::STORED
    };
}

impl Default for EntryOptions {
    fn default() -> EntryOptions {
        EntryOptions::DEFLATED
    }
}

/// Data that is coded already, handed over as it is with what its entry has to say of it:
/// an entry of one archive put in another, or one whose coder this crate has not got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Precoded {
    /// The method, by its number in 4.4.5: 0 for data that is not coded at all.
    pub method: u16,
    /// The CRC-32 of the data before it was coded.
    pub crc: u32,
    /// How long that is.
    pub uncompressed_size: u64,
    /// What the entry's general-purpose flags say of how it is coded, bits 1 and 2 of
    /// 4.4.4: for LZMA, whether the data ends in a marker. What else is set of them here
    /// is passed over, for the rest are of how it is written.
    pub coding_flags: u16,
}

/// When the records of ZIP64 are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zip64 {
    /// For what the plain ones have no room for.
    #[default]
    WhenNeeded,
    /// For everything, as 4.3.9.2 allows whatever the sizes.
    Always,
}

/// Why an entry has no name that a ZIP can have (4.4.17.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NameFault {
    /// It has none.
    Empty,
    /// It is longer than an entry has room for.
    TooLong,
    /// It begins with a slash or with the letter of a drive.
    Absolute,
    /// It has a backslash in it: every separator is a `/`.
    Backslash,
    /// It ends in a `/`, which is a directory's ([`Writer::add_directory`]).
    Directory,
    /// The archive has an entry of that name.
    Taken,
}

impl fmt::Display for NameFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NameFault::Empty => "an entry needs a name",
            NameFault::TooLong => "the name is longer than an entry has room for",
            NameFault::Absolute => "the name begins at a root or a drive",
            NameFault::Backslash => "the name has a backslash in it",
            NameFault::Directory => "the name is a directory's",
            NameFault::Taken => "the archive has an entry of that name",
        })
    }
}

/// Why something was not written.
#[derive(Debug)]
#[non_exhaustive]
pub enum WriteError {
    /// The entry's name is not one. Nothing was written, and the archive goes on.
    Name(NameFault),
    /// [`Writer::write`] with no entry begun.
    NoEntry,
    /// An entry is longer than its caller said it would be at most
    /// ([`Writer::begin`]). The archive ends there.
    TooLong {
        /// What was said.
        at_most: u64,
    },
    /// The sink gave an error. The archive ends there.
    Sink(io::Error),
    /// An earlier call ended the archive.
    Ended,
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WriteError::Name(fault) => fault.fmt(f),
            WriteError::NoEntry => f.write_str("there is no entry to write to"),
            WriteError::TooLong { at_most } => {
                write!(
                    f,
                    "the entry is longer than the {at_most} bytes it was to be"
                )
            }
            WriteError::Sink(error) => write!(f, "the archive could not be written: {error}"),
            WriteError::Ended => f.write_str("the archive ended at an earlier error"),
        }
    }
}

impl std::error::Error for WriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            WriteError::Sink(error) => Some(error),
            _ => None,
        }
    }
}

/// Writes a ZIP to a sink.
///
/// ```
/// use tinker_pdf_zip::write::{EntryOptions, Writer};
///
/// # fn main() -> Result<(), tinker_pdf_zip::write::WriteError> {
/// let mut zip = Writer::new(Vec::new());
/// zip.add("mimetype", b"application/epub+zip", &EntryOptions::STORED)?;
/// zip.begin("chapter.xhtml", None, &EntryOptions::DEFLATED)?;
/// zip.write(b"<html>")?;
/// zip.write(b"</html>")?;
/// let archive: Vec<u8> = zip.finish()?;
/// # assert_eq!(&archive[30..58], b"mimetypeapplication/epub+zip");
/// # Ok(())
/// # }
/// ```
pub struct Writer<W: Write> {
    sink: W,
    /// How many bytes the sink has taken: where the next record goes.
    position: u64,
    zip64: Zip64,
    /// The directory records of the entries that are whole.
    directory: Vec<u8>,
    entries: u64,
    names: HashSet<String>,
    open: Option<Open>,
    /// Whether an error ended the archive.
    ended: bool,
}

/// An entry whose data is coming.
struct Open {
    name: String,
    options: EntryOptions,
    coding: Coding,
    /// The most its data will come to, where that was said.
    at_most: Option<u64>,
    /// Where its header is, once there is one, which is when its first data comes.
    header: Option<u64>,
    /// Whether that is one of ZIP64, and so its descriptor.
    zip64: bool,
    crc: Crc32,
    /// The bytes that came.
    taken: u64,
    /// The bytes of its data that went to the sink.
    compressed: u64,
}

/// What is done to an entry's data on its way.
enum Coding {
    Stored,
    /// Deflated, by what is there until the last of it has come.
    Deflated(Option<Box<Deflater>>),
    /// Nothing, for it is coded already.
    Precoded(Precoded),
}

/// What an entry's two records say of it alike.
struct Record<'r> {
    name: &'r str,
    options: &'r EntryOptions,
    method: u16,
    /// [`Precoded::coding_flags`].
    coding_flags: u16,
    /// General-purpose bit 3 (4.4.4): the sizes and the checksum are after the data.
    streamed: bool,
    /// Whether its header has ZIP64's extra field.
    zip64: bool,
    crc: u32,
    compressed: u64,
    uncompressed: u64,
}

impl Record<'_> {
    /// 4.4.4's flags.
    fn flags(&self) -> u16 {
        // D.1 and D.2: a name of ASCII is the same bytes in the old encoding and in UTF-8,
        // and without the flag a reader that knows only the old one reads it too.
        let utf8 = if self.name.is_ascii() { 0 } else { FLAG_UTF8 };
        let streamed = if self.streamed { FLAG_STREAMED } else { 0 };
        utf8 | streamed | (self.coding_flags & CODING_FLAGS)
    }

    /// The least version of the specification that a reader of the entry is to know
    /// (4.4.3.2), where one of its records is of ZIP64 or none is.
    fn needs(&self, zip64: bool) -> u16 {
        let method = match self.method {
            0 if !self.name.ends_with('/') => 10,
            0 | 8 => 20,
            9 => 21,
            10 => 25,
            BZIP2 => 46,
            // LZMA's and PPMd's, and the last that the table has a method for.
            _ => 63,
        };
        if zip64 || self.zip64 {
            method.max(NEEDS_ZIP64)
        } else {
            method
        }
    }

    /// The fields from the version that is needed to the checksum, which 4.3.7 and 4.3.12
    /// have in one order.
    fn begin(&self, needs: u16, crc: u32, out: &mut Vec<u8>) {
        let Modified { date, time } = self.options.modified;
        for field in [needs, self.flags(), self.method, time, date] {
            out.extend_from_slice(&field.to_le_bytes());
        }
        out.extend_from_slice(&crc.to_le_bytes());
    }

    /// 4.3.7's header. ZIP64's extra field has both sizes in one of those (4.5.3), and an
    /// entry that says them after its data has zeros here (4.4.4), in whichever field they
    /// are.
    fn local_header(&self) -> Vec<u8> {
        let (crc, compressed, uncompressed) = match self.streamed {
            true => (0, 0, 0),
            false => (self.crc, self.compressed, self.uncompressed),
        };
        let mut out = LOCAL_SIG.to_vec();
        self.begin(self.needs(false), crc, &mut out);
        for size in [compressed, uncompressed] {
            out.extend_from_slice(&narrow(size, self.zip64).to_le_bytes());
        }
        out.extend_from_slice(&length(self.name.len()));
        out.extend_from_slice(&length(if self.zip64 { 20 } else { 0 }));
        out.extend_from_slice(self.name.as_bytes());
        if self.zip64 {
            extra(&[uncompressed, compressed], &mut out);
        }
        out
    }

    /// 4.3.9's descriptor, after the data of an entry that has one: its sizes are of eight
    /// bytes where the header has ZIP64's extra field (4.3.9.2).
    fn descriptor(&self) -> Vec<u8> {
        let mut out = DESCRIPTOR_SIG.to_vec();
        out.extend_from_slice(&self.crc.to_le_bytes());
        for size in [self.compressed, self.uncompressed] {
            match self.zip64 {
                true => out.extend_from_slice(&size.to_le_bytes()),
                false => out.extend_from_slice(&narrow(size, false).to_le_bytes()),
            }
        }
        out
    }

    /// 4.3.12's record of the entry, whose header is at `header`. A field that has no room
    /// for its number has it in ZIP64's extra field, which has those and no others (4.5.3);
    /// or all of them have, where they `always` are to.
    fn directory_record(&self, header: u64, always: bool, out: &mut Vec<u8>) {
        let is_wide = |number: u64| always || number >= u64::from(WIDE);
        let numbers = [self.uncompressed, self.compressed, header];
        let wide: Vec<u64> = numbers.into_iter().filter(|n| is_wide(*n)).collect();
        out.extend_from_slice(&CENTRAL_SIG);
        out.extend_from_slice(&[MADE_BY, self.options.attributes.system]);
        self.begin(self.needs(!wide.is_empty()), self.crc, out);
        for size in [self.compressed, self.uncompressed] {
            out.extend_from_slice(&narrow(size, is_wide(size)).to_le_bytes());
        }
        out.extend_from_slice(&length(self.name.len()));
        out.extend_from_slice(&length(match wide.len() {
            0 => 0,
            wide => 4 + 8 * wide,
        }));
        // No comment, the first disk, and nothing said of whether it is text.
        out.extend_from_slice(&[0; 6]);
        out.extend_from_slice(&self.options.attributes.external.to_le_bytes());
        out.extend_from_slice(&narrow(header, is_wide(header)).to_le_bytes());
        out.extend_from_slice(self.name.as_bytes());
        if !wide.is_empty() {
            extra(&wide, out);
        }
    }
}

/// A number in a 32-bit field, or what says that it is in the ZIP64 record.
fn narrow(number: u64, wide: bool) -> u32 {
    match u32::try_from(number) {
        Ok(number) if !wide => number,
        _ => WIDE,
    }
}

/// A length in a 16-bit field. Each is of something this module bounds below that.
fn length(length: usize) -> [u8; 2] {
    u16::try_from(length).unwrap_or(u16::MAX).to_le_bytes()
}

/// 4.5.3's extra field of these numbers.
fn extra(numbers: &[u64], out: &mut Vec<u8>) {
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&length(8 * numbers.len()));
    for number in numbers {
        out.extend_from_slice(&number.to_le_bytes());
    }
}

impl<W: Write> Writer<W> {
    /// A writer of an archive whose first byte is the next that `sink` takes.
    pub fn new(sink: W) -> Writer<W> {
        Writer {
            sink,
            position: 0,
            zip64: Zip64::WhenNeeded,
            directory: Vec::new(),
            entries: 0,
            names: HashSet::new(),
            open: None,
            ended: false,
        }
    }

    /// The same writer, with ZIP64's records written when `zip64` says, for every entry
    /// from here on and for the end of the archive.
    #[must_use]
    pub fn with_zip64(mut self, zip64: Zip64) -> Writer<W> {
        self.zip64 = zip64;
        self
    }

    /// How many bytes the sink has taken.
    #[must_use]
    pub fn written(&self) -> u64 {
        self.position
    }

    /// Adds a file whose data is here, after the entry that was begun, if one was.
    ///
    /// One of no length is stored, however it was to be kept: 4.3.8 has nothing follow
    /// its header.
    ///
    /// # Errors
    ///
    /// [`WriteError`].
    pub fn add(
        &mut self,
        name: &str,
        data: &[u8],
        options: &EntryOptions,
    ) -> Result<(), WriteError> {
        self.end()?;
        self.take_name(name)?;
        let (method, coded) = match options.packing {
            Packing::Deflated(level) if !data.is_empty() => {
                (8, Cow::Owned(deflate_at(data, level)))
            }
            _ => (0, Cow::Borrowed(data)),
        };
        let precoded = Precoded {
            method,
            crc: crc32(data),
            uncompressed_size: data.len() as u64,
            coding_flags: 0,
        };
        self.put_whole(name, &coded, &precoded, options)
    }

    /// Adds a file whose data is here and coded already. What `options` say of how it is
    /// kept is passed over.
    ///
    /// # Errors
    ///
    /// [`WriteError`].
    pub fn add_precoded(
        &mut self,
        name: &str,
        data: &[u8],
        precoded: &Precoded,
        options: &EntryOptions,
    ) -> Result<(), WriteError> {
        self.end()?;
        self.take_name(name)?;
        self.put_whole(name, data, precoded, options)
    }

    /// Adds a directory, which is an entry with a name that ends in a `/` and with no
    /// data (4.4.17.1): the slash is put at the end of one that has none.
    ///
    /// # Errors
    ///
    /// [`WriteError`].
    pub fn add_directory(&mut self, name: &str, options: &EntryOptions) -> Result<(), WriteError> {
        self.end()?;
        let path = name.strip_suffix('/').unwrap_or(name);
        let name = format!("{path}/");
        check_name(path).map_err(WriteError::Name)?;
        self.claim(&name)?;
        let mut options = *options;
        if options.attributes.system == 0 {
            options.attributes.external |= DOS_DIRECTORY;
        }
        self.put_whole(&name, &[], &NOTHING, &options)
    }

    /// Begins a file whose data is to come ([`Writer::write`]), after the entry that was
    /// begun before it, if one was. The next entry ends it, and so do [`Writer::end`] and
    /// [`Writer::finish`].
    ///
    /// `at_most` is the most that its data will come to, where that is known. An entry that
    /// stays well below 4 GiB is then written without the ZIP64 records that one of any
    /// length may come to need, which not every reader has.
    ///
    /// # Errors
    ///
    /// [`WriteError`].
    pub fn begin(
        &mut self,
        name: &str,
        at_most: Option<u64>,
        options: &EntryOptions,
    ) -> Result<(), WriteError> {
        let coding = match options.packing {
            Packing::Stored => Coding::Stored,
            Packing::Deflated(level) => Coding::Deflated(Some(Box::new(Deflater::new(level)))),
        };
        self.open(name, at_most, coding, options)
    }

    /// [`Writer::begin`], of a file whose data is coded already: what is written of it is
    /// what is handed over, and `at_most` is of that.
    ///
    /// # Errors
    ///
    /// [`WriteError`].
    pub fn begin_precoded(
        &mut self,
        name: &str,
        at_most: Option<u64>,
        precoded: &Precoded,
        options: &EntryOptions,
    ) -> Result<(), WriteError> {
        self.open(name, at_most, Coding::Precoded(*precoded), options)
    }

    fn open(
        &mut self,
        name: &str,
        at_most: Option<u64>,
        coding: Coding,
        options: &EntryOptions,
    ) -> Result<(), WriteError> {
        self.end()?;
        self.take_name(name)?;
        self.open = Some(Open {
            name: name.to_owned(),
            options: *options,
            coding,
            at_most,
            header: None,
            zip64: false,
            crc: Crc32::new(),
            taken: 0,
            compressed: 0,
        });
        Ok(())
    }

    /// Writes some more of the entry that was begun.
    ///
    /// # Errors
    ///
    /// [`WriteError`].
    pub fn write(&mut self, data: &[u8]) -> Result<(), WriteError> {
        self.check()?;
        let mut open = self.open.take().ok_or(WriteError::NoEntry)?;
        let written = self.write_to(&mut open, data);
        self.open = Some(open);
        self.or_ended(written)
    }

    fn write_to(&mut self, open: &mut Open, data: &[u8]) -> Result<(), WriteError> {
        if data.is_empty() {
            return Ok(());
        }
        open.taken = open.taken.saturating_add(data.len() as u64);
        if let Some(at_most) = open.at_most.filter(|at_most| open.taken > *at_most) {
            return Err(WriteError::TooLong { at_most });
        }
        if open.header.is_none() {
            let coming = open.at_most.unwrap_or(u64::MAX);
            open.zip64 = self.zip64 == Zip64::Always
                || coming > MOST_NARROW
                || open.stated().uncompressed_size >= u64::from(WIDE);
            open.header = Some(self.position);
            self.put(&open.record().local_header())?;
        }
        let mut coded = Vec::new();
        let data = match &mut open.coding {
            Coding::Precoded(_) => data,
            Coding::Stored => {
                open.crc.update(data);
                data
            }
            Coding::Deflated(deflater) => {
                open.crc.update(data);
                if let Some(deflater) = deflater {
                    deflater.write(data, &mut coded);
                }
                &coded
            }
        };
        open.compressed = open.compressed.saturating_add(data.len() as u64);
        self.put(data)
    }

    /// Ends the entry that was begun, if one was.
    ///
    /// # Errors
    ///
    /// [`WriteError`].
    pub fn end(&mut self) -> Result<(), WriteError> {
        self.check()?;
        let Some(open) = self.open.take() else {
            return Ok(());
        };
        let ended = self.end_of(open);
        self.or_ended(ended)
    }

    fn end_of(&mut self, mut open: Open) -> Result<(), WriteError> {
        let Some(header) = open.header else {
            // Nothing came, so all is known of it that a file with its data here says.
            let nothing = match open.coding {
                Coding::Precoded(precoded) => precoded,
                Coding::Stored | Coding::Deflated(_) => NOTHING,
            };
            return self.put_whole(&open.name, &[], &nothing, &open.options);
        };
        if let Coding::Deflated(deflater) = &mut open.coding {
            let mut rest = Vec::new();
            if let Some(deflater) = deflater.take() {
                deflater.finish(&mut rest);
            }
            open.compressed = open.compressed.saturating_add(rest.len() as u64);
            self.put(&rest)?;
        }
        let record = open.record();
        self.put(&record.descriptor())?;
        self.note(&record, header);
        Ok(())
    }

    /// Ends the archive with its directory, and gives the sink back.
    ///
    /// # Errors
    ///
    /// [`WriteError`].
    pub fn finish(mut self) -> Result<W, WriteError> {
        self.end()?;
        let start = self.position;
        let directory = std::mem::take(&mut self.directory);
        self.put(&directory)?;
        let size = self.position - start;
        let always = self.zip64 == Zip64::Always;
        let is_wide = |number: u64| always || number >= u64::from(WIDE);
        let count = u16::try_from(self.entries).unwrap_or(WIDE_COUNT);
        let count = if always { WIDE_COUNT } else { count };
        let mut out = Vec::new();
        if count == WIDE_COUNT || is_wide(size) || is_wide(start) {
            // 4.3.14: what is left of the record after its first two fields.
            out.extend_from_slice(&ZIP64_EOCD_SIG);
            out.extend_from_slice(&44u64.to_le_bytes());
            out.extend_from_slice(&u16::from(MADE_BY).to_le_bytes());
            out.extend_from_slice(&NEEDS_ZIP64.to_le_bytes());
            // This disk and the one the directory begins on.
            out.extend_from_slice(&[0; 8]);
            for number in [self.entries, self.entries, size, start] {
                out.extend_from_slice(&number.to_le_bytes());
            }
            // 4.3.15: where that record is, on the first disk of one.
            out.extend_from_slice(&ZIP64_LOCATOR_SIG);
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&self.position.to_le_bytes());
            out.extend_from_slice(&1u32.to_le_bytes());
        }
        out.extend_from_slice(&EOCD_SIG);
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&narrow(size, is_wide(size)).to_le_bytes());
        out.extend_from_slice(&narrow(start, is_wide(start)).to_le_bytes());
        // No comment.
        out.extend_from_slice(&[0; 2]);
        self.put(&out)?;
        self.sink.flush().map_err(WriteError::Sink)?;
        Ok(self.sink)
    }

    /// Writes an entry whose data is here, coded as `precoded` says.
    fn put_whole(
        &mut self,
        name: &str,
        data: &[u8],
        precoded: &Precoded,
        options: &EntryOptions,
    ) -> Result<(), WriteError> {
        let (compressed, uncompressed) = (data.len() as u64, precoded.uncompressed_size);
        let wide = compressed.max(uncompressed) >= u64::from(WIDE);
        let record = Record {
            name,
            options,
            method: precoded.method,
            coding_flags: precoded.coding_flags,
            streamed: false,
            zip64: wide || self.zip64 == Zip64::Always,
            crc: precoded.crc,
            compressed,
            uncompressed,
        };
        let header = self.position;
        let put = self.put(&record.local_header());
        let put = put.and_then(|()| self.put(data));
        self.or_ended(put)?;
        self.note(&record, header);
        Ok(())
    }

    /// Puts an entry that is whole in the directory.
    fn note(&mut self, record: &Record<'_>, header: u64) {
        let always = self.zip64 == Zip64::Always;
        record.directory_record(header, always, &mut self.directory);
        self.entries += 1;
    }

    /// Takes the name of a file that is no other entry's.
    fn take_name(&mut self, name: &str) -> Result<(), WriteError> {
        if name.ends_with('/') {
            return Err(WriteError::Name(NameFault::Directory));
        }
        check_name(name).map_err(WriteError::Name)?;
        self.claim(name)
    }

    fn claim(&mut self, name: &str) -> Result<(), WriteError> {
        match self.names.insert(name.to_owned()) {
            true => Ok(()),
            false => Err(WriteError::Name(NameFault::Taken)),
        }
    }

    fn put(&mut self, bytes: &[u8]) -> Result<(), WriteError> {
        self.sink.write_all(bytes).map_err(WriteError::Sink)?;
        self.position = self.position.saturating_add(bytes.len() as u64);
        Ok(())
    }

    fn check(&self) -> Result<(), WriteError> {
        match self.ended {
            true => Err(WriteError::Ended),
            false => Ok(()),
        }
    }

    /// Ends the archive where something was not written whole: what would follow it would
    /// not be where the directory says.
    fn or_ended(&mut self, written: Result<(), WriteError>) -> Result<(), WriteError> {
        self.ended |= written.is_err();
        written
    }
}

impl Open {
    /// What the data is before it is coded and what it is coded by, as far as it has come,
    /// or as whoever coded it says.
    fn stated(&self) -> Precoded {
        let coded = |method| Precoded {
            method,
            crc: self.crc.finish(),
            uncompressed_size: self.taken,
            coding_flags: 0,
        };
        match &self.coding {
            Coding::Precoded(precoded) => *precoded,
            Coding::Stored => coded(0),
            Coding::Deflated(_) => coded(8),
        }
    }

    fn record(&self) -> Record<'_> {
        let stated = self.stated();
        Record {
            name: &self.name,
            options: &self.options,
            method: stated.method,
            coding_flags: stated.coding_flags,
            streamed: true,
            zip64: self.zip64,
            crc: stated.crc,
            compressed: self.compressed,
            uncompressed: stated.uncompressed_size,
        }
    }
}

/// A file of no length: 4.3.8 has no data follow the header of one, so it is stored however
/// its entry was to be kept.
const NOTHING: Precoded = Precoded {
    method: 0,
    crc: 0,
    uncompressed_size: 0,
    coding_flags: 0,
};

/// Whether a path is one that an entry can have (4.4.17.1), but for the `/` that a
/// directory's ends in.
fn check_name(name: &str) -> Result<(), NameFault> {
    let mut letters = name.chars();
    let is_drive = matches!(
        (letters.next(), letters.next()),
        (Some(letter), Some(':')) if letter.is_ascii_alphabetic()
    );
    if name.is_empty() {
        Err(NameFault::Empty)
    } else if name.len() >= LONGEST_NAME {
        Err(NameFault::TooLong)
    } else if name.starts_with('/') || is_drive {
        Err(NameFault::Absolute)
    } else if name.contains('\\') {
        Err(NameFault::Backslash)
    } else {
        Ok(())
    }
}
