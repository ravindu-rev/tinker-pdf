//! A document written to a sink as its objects come (`docs/design/streaming-open.md`,
//! *Streaming write*).
//!
//! What [`super::rewrite`] does with a set of objects this does with each as it is handed
//! over, and lets go of it: it is spelled, coded and sealed by the same functions, and of
//! what is written there is kept where it begins. So whatever takes all of a document to
//! know is not to be had here, and is refused before anything is written
//! ([`SinkRefusal`]).

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::sync::Arc;

use super::chain::Lookup;
use super::ready::{write_entries, Making, Passes, Serialising};
use super::sealing::{build_sealing, FreshCipher, Sealing};
use super::xref::{
    classic_row, classic_section, write_xref_stream, ClassicRow, Rows, CLASSIC_FREE_HEAD,
    FURTHEST_IN_A_TABLE,
};
use super::{
    header, is_stale, with_identifier, write_entry, Codings, Enclosing, Identity, ObjectCipher,
    Spelling, StreamCoding, StreamRoles, WriteMode, WriteOptions, Written,
};
use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object};
use crate::pieces::Pieces;
use crate::resolve::Looked;
use crate::xref::unused_from;

/// Why a document cannot be written as it is built by the options asked for. Each of them
/// is of a whole document, which there is not yet, or of one that was there before; a file
/// that is to have it is opened once it is written, and saved by them.
///
/// Remedy: build the document first, open what was written, and save it with
/// the option.
/// ```
/// # use tinker_pdf_cos::{DocumentBuilder, SinkRefusal, WriteOptions};
/// let wished = WriteOptions { compress: true, linearize: true, ..WriteOptions::default() };
/// // A document whose first page comes first in its file is written once it is all there.
/// assert_eq!(SinkRefusal::of(&wished), Some(SinkRefusal::Linearized));
/// let options = WriteOptions { linearize: false, ..wished };
/// assert_eq!(SinkRefusal::of(&options), None);
/// let builder = DocumentBuilder::new().stream_to(Vec::new(), &options)?;
/// # assert!(builder.finish().is_ok());
/// # Ok::<(), SinkRefusal>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SinkRefusal {
    /// [`WriteMode::Incremental`]: an update follows the file it is of.
    ///
    /// Remedy: write a whole file: an update is of a document that is there.
    Update,
    /// [`WriteOptions::linearize`]: the first page, and where every other one is, stand
    /// before the rest of the file.
    Linearized,
    /// [`WriteOptions::object_streams`]: every object that is no stream would be held until
    /// the last is there to pack it with.
    ObjectStreams,
    /// [`WriteOptions::garbage_collect`]: the last object may refer to the first.
    GarbageCollection,
    /// [`WriteOptions::deduplicate_streams`]: what refers to a stream is written before one
    /// like it comes.
    Deduplication,
    /// [`WriteOptions::roles`]: what refers to a stream says what it is for.
    Roles,
    /// [`StreamCoding::Brotli`]: a file with a stream of it says so in its header, which is
    /// written before any stream is coded.
    ///
    /// Remedy: compress with deflate, or build the document first and save it
    /// with Brotli.
    Brotli,
    /// [`WriteOptions::undo_filters`]: what is built has the filters it is given.
    UndoneFilters,
    /// [`WriteOptions::verbatim_metadata`]: what is built came from no file.
    VerbatimMetadata,
    /// Another sink has the document already
    /// ([`crate::DocumentBuilder::stream_to`]).
    ///
    /// Remedy: finish the document into the sink that has it, or begin another.
    Streamed,
    /// [`WriteOptions::legacy_encryption`]: before revision 6 the key is made of the file's
    /// identifier too, and that of every object.
    ///
    /// Remedy: encrypt at revision 6 (`WriteOptions::encryption`), or build the
    /// document first and save it with the older one.
    LegacyEncryption,
}

impl SinkRefusal {
    /// The first thing `options` ask for that is refused, and `None` for options a document
    /// can be written by as it is built.
    #[must_use]
    pub fn of(options: &WriteOptions) -> Option<SinkRefusal> {
        let refusals = [
            (options.mode == WriteMode::Incremental, SinkRefusal::Update),
            (options.linearize, SinkRefusal::Linearized),
            (options.object_streams, SinkRefusal::ObjectStreams),
            (options.garbage_collect, SinkRefusal::GarbageCollection),
            (options.deduplicate_streams, SinkRefusal::Deduplication),
            (options.roles != StreamRoles::ALL, SinkRefusal::Roles),
            (options.coding != StreamCoding::Flate, SinkRefusal::Brotli),
            (options.undo_filters, SinkRefusal::UndoneFilters),
            (options.verbatim_metadata, SinkRefusal::VerbatimMetadata),
            (
                options.legacy_encryption.is_some(),
                SinkRefusal::LegacyEncryption,
            ),
        ];
        let asked = refusals.into_iter().find(|(is_asked, _)| *is_asked);
        asked.map(|(_, refusal)| refusal)
    }
}

impl std::fmt::Display for SinkRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let asked = match self {
            SinkRefusal::Update => "an update of another file",
            SinkRefusal::Linearized => "linearization",
            SinkRefusal::ObjectStreams => "object streams",
            SinkRefusal::GarbageCollection => "leaving out what nothing refers to",
            SinkRefusal::Deduplication => "writing once what is there twice",
            SinkRefusal::Roles => "compression by what a stream is for",
            SinkRefusal::Brotli => "Brotli compression",
            SinkRefusal::UndoneFilters => "undoing the filters streams come with",
            SinkRefusal::VerbatimMetadata => "metadata left as it came",
            SinkRefusal::LegacyEncryption => "encryption older than revision 6",
            SinkRefusal::Streamed => {
                return f.write_str(
                    "the document is written to a sink already, and there is one of it",
                );
            }
        };
        write!(
            f,
            "{asked} takes a document that is all there, and this one is written as it is built"
        )
    }
}

impl std::error::Error for SinkRefusal {}

/// How many bytes of streams are made ready before they go to the sink: enough of them for
/// the threads to share, and few enough to be a small part of a file.
const TOGETHER: usize = 4 << 20;

/// How many bytes of the table are spelled before they go to the sink.
const TABLE_PIECE: usize = 32 << 10;

/// Writes a document to a sink an object at a time, in whatever order they come.
///
/// Each object goes out as it is handed over ([`SinkWriter::write`]), under the number it is
/// given, and [`SinkWriter::finish`] ends the file with the table of where they are. For
/// objects that come in the order of their numbers the bytes are those that
/// [`super::rewrite`] writes of the set of them.
///
/// ```
/// use std::sync::Arc;
/// use tinker_pdf_cos::write::{SinkWriter, WriteOptions, Written};
/// use tinker_pdf_cos::{Dict, Name, NameTable, ObjRef, Object};
///
/// let names = Arc::new(NameTable::new());
/// let named = |entries: Vec<(&[u8], Object)>| {
///     entries.into_iter().map(|(key, value)| (names.intern(key), value)).collect::<Dict>()
/// };
/// let name = |name: &[u8]| Object::Name(names.intern(name));
/// let options = WriteOptions::default();
/// let mut writer = SinkWriter::new(Vec::new(), &options, Arc::clone(&names))?;
///
/// // The catalog refers to an object that is written after it.
/// let pages = Object::Ref(ObjRef::new(2, 0));
/// let catalog = named(vec![(b"Type", name(b"Catalog")), (b"Pages", pages)]);
/// writer.write(1, &Written::Object(Object::Dict(catalog)))?;
/// let kids = Object::Array(Vec::new());
/// let tree = named(vec![(b"Type", name(b"Pages")), (b"Kids", kids), (b"Count", Object::Int(0))]);
/// writer.write(2, &Written::Object(Object::Dict(tree)))?;
///
/// let trailer = named(vec![(b"Root", Object::Ref(ObjRef::new(1, 0)))]);
/// let file = writer.finish(&trailer)?;
/// assert!(tinker_pdf_cos::CosDocument::open(file).is_ok());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct SinkWriter<W> {
    sink: W,
    names: Arc<NameTable>,
    options: WriteOptions,
    /// The `/Encrypt` dictionary and the cipher it is of, where the file is encrypted.
    encryption: Option<(Dict, FreshCipher)>,
    /// How many bytes the sink has.
    len: u64,
    offsets: Offsets,
    identity: Identity,
    /// What the next bytes for the sink are spelled into.
    out: Vec<u8>,
    /// How the sink failed, where it did. There is no telling what it took of the bytes it
    /// was given then, so it is given no more.
    failed: Option<io::ErrorKind>,
}

impl<W: Write> SinkWriter<W> {
    /// A writer to `sink` by `options`, of objects whose names are in `names`. Nothing is
    /// written yet.
    ///
    /// # Errors
    /// The first of `options` that takes the whole of a document.
    pub fn new(
        sink: W,
        options: &WriteOptions,
        names: Arc<NameTable>,
    ) -> Result<SinkWriter<W>, SinkRefusal> {
        if let Some(refusal) = SinkRefusal::of(options) {
            return Err(refusal);
        }
        let sealing = Sealing::from_options(options);
        Ok(SinkWriter {
            sink,
            // What is refused above is the one encryption that asks for a trailer.
            encryption: sealing.and_then(|sealing| build_sealing(sealing, &Dict::new(), &names)),
            names,
            options: options.clone(),
            len: 0,
            offsets: Offsets::default(),
            identity: Identity::default(),
            out: Vec::new(),
            failed: None,
        })
    }

    /// Writes `entry` as object `num`.
    ///
    /// What it refers to is not looked up, since it may be written already or not be there
    /// yet. So a stream whose `/Filter` or `/DecodeParms` is an object of its own keeps its
    /// data as it is, and is encrypted as one that names no filter of encryption (7.4.10):
    /// one that does states it in its own dictionary.
    ///
    /// # Errors
    /// The sink's, after which every call has an error of the same kind; and
    /// [`io::ErrorKind::InvalidInput`], with nothing written and the writer as it was, for
    /// the number zero, for one that an object was written under already, and for a stream
    /// coded with Brotli ([`SinkRefusal::Brotli`]).
    pub fn write(&mut self, num: u32, entry: &Written) -> io::Result<()> {
        self.write_all(&[(num, entry)])
    }

    /// Writes each of `entries` under its number, in their order: the streams among them
    /// side by side on the threads [`WriteOptions::parallelism`] gives, to the same bytes as
    /// one after another.
    ///
    /// # Errors
    /// Those of [`SinkWriter::write`], for any of them.
    pub fn write_all(&mut self, entries: &[(u32, &Written)]) -> io::Result<()> {
        self.has_failed()?;
        let mut new = BTreeSet::new();
        for (num, entry) in entries {
            if *num == 0 || self.offsets.has(*num) || !new.insert(*num) {
                let why = format!("object {num} cannot be written: it is there already");
                return Err(io::Error::new(io::ErrorKind::InvalidInput, why));
            }
            self.admit(entry)?;
        }
        if self.len == 0 {
            let version = self.options.version;
            self.put(&header(version))?;
        }
        let mut rest = entries;
        while !rest.is_empty() {
            let (now, later) = rest.split_at(together(rest));
            self.write_together(now)?;
            rest = later;
        }
        Ok(())
    }

    /// Refuses a stream whose filters the header would have had to speak of.
    fn admit(&self, entry: &Written) -> io::Result<()> {
        let Written::Stream(stream) = entry else {
            return Ok(());
        };
        let extended = [super::coding::FILTER];
        let filter = stream.dict.get(Name::FILTER);
        if filter.is_some_and(|filter| super::coding::is_among(filter, &extended, &self.names)) {
            let kind = io::ErrorKind::InvalidInput;
            return Err(io::Error::new(kind, SinkRefusal::Brotli));
        }
        Ok(())
    }

    fn write_together(&mut self, entries: &[(u32, &Written)]) -> io::Result<()> {
        let hollow = Written::Object(Object::Dict(Dict::new()));
        let mut now: Vec<(u32, &Written)> = Vec::with_capacity(entries.len());
        for &(num, entry) in entries {
            self.identity.take(num, entry, &self.names, &mut self.out);
            let is_stale = is_stale(entry, &self.names);
            now.push((num, if is_stale { &hollow } else { entry }));
        }

        let making = making(&self.options, &self.names, self.encryption.is_some());
        let crypt = self.encryption.as_ref();
        let how = Serialising {
            making,
            speller: making.speller(),
            crypt: crypt.map(|(_, cipher)| cipher as &dyn ObjectCipher),
            parallelism: self.options.parallelism,
        };
        let mut out = std::mem::take(&mut self.out);
        out.clear();
        let mut offsets = Vec::with_capacity(now.len());
        write_entries(&mut out, &mut offsets, &now, how);
        for (num, at) in offsets {
            self.offsets.push(num, self.len.saturating_add(at));
        }
        self.put(&out)?;
        // What one large object took is not held for the rest of them.
        if out.capacity() <= TOGETHER {
            self.out = out;
        }
        Ok(())
    }

    fn put(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.has_failed()?;
        let put = self.sink.write_all(bytes);
        put.inspect_err(|error| self.failed = Some(error.kind()))?;
        self.len = self.len.saturating_add(bytes.len() as u64);
        Ok(())
    }

    fn has_failed(&self) -> io::Result<()> {
        match self.failed {
            Some(kind) => Err(io::Error::new(kind, "the sink failed before this")),
            None => Ok(()),
        }
    }

    /// Ends the file: writes its `/Encrypt` where it is encrypted, the table of where every
    /// object is, and `trailer`, with the `/ID`, `/Size` and `/Encrypt` of this file. Gives
    /// back the sink, flushed.
    ///
    /// A classic table (7.5.4), but for a file that runs past what its ten digits place an
    /// object in, which has a cross-reference stream (7.5.8).
    ///
    /// # Errors
    /// The sink's.
    pub fn finish(mut self, trailer: &Dict) -> io::Result<W> {
        self.write_all(&[])?;
        let names = Arc::clone(&self.names);
        let making = making(&self.options, &names, self.encryption.is_some());
        let speller = making.speller();
        let entropy = Sealing::from_options(&self.options).map(Sealing::identifier_entropy);
        let identity = std::mem::take(&mut self.identity);
        let choice = self.options.identifier;
        let identified =
            with_identifier(trailer, || identity, &names, entropy, &Gone, choice, false);
        let mut trailer = crate::edit::without(&identified, Name::PREV);
        trailer = crate::edit::without(&trailer, Name::XREF_STM);

        // The numbers a document has them under that is written whole.
        let numbers = || self.offsets.iter().map(|(num, _)| num);
        let own = unused_from(self.offsets.last(), numbers);
        let past_encrypt = u32::from(self.encryption.is_some());
        if let Some((dict, _)) = self.encryption.take() {
            let num = own.saturating_add(1);
            let mut out = Vec::new();
            write_entry(
                &mut out,
                num,
                &Written::Object(Object::Dict(dict)),
                speller,
                None,
            );
            self.offsets.push(num, self.len);
            self.put(&out)?;
            trailer.insert(Name::ENCRYPT, Object::Ref(ObjRef::new(num, 0)));
        }

        let at = self.len;
        let mut out = Vec::new();
        if self.offsets.furthest() > FURTHEST_IN_A_TABLE {
            let rows = Rows::of(self.offsets.iter().map(ClassicRow::first));
            let num = own.saturating_add(2 * past_encrypt);
            write_xref_stream(&mut out, (num, at), rows, &trailer, speller);
        } else {
            self.write_table()?;
            let size = i64::from(self.offsets.last()) + 1;
            trailer.insert(Name::SIZE, Object::Int(size));
            out.extend_from_slice(b"trailer\n");
            speller.dict(&mut out, &trailer);
        }
        out.extend_from_slice(format!("\nstartxref\n{at}\n%%EOF\n").as_bytes());
        self.put(&out)?;
        self.sink.flush()?;
        Ok(self.sink)
    }

    /// Writes the classic table, a piece of it at a time.
    fn write_table(&mut self) -> io::Result<()> {
        let offsets = std::mem::take(&mut self.offsets);
        let mut out = b"xref\n".to_vec();
        if offsets.sections().next().is_none_or(|(first, _)| first > 1) {
            out.extend_from_slice(CLASSIC_FREE_HEAD);
        }
        let mut entries = offsets.iter();
        for (first, count) in offsets.sections() {
            classic_section(&mut out, first, count);
            for (_, offset) in entries.by_ref().take(count as usize) {
                classic_row(&mut out, offset, 0);
                if out.len() >= TABLE_PIECE {
                    self.put(&out)?;
                    out.clear();
                }
            }
        }
        drop(entries);
        self.offsets = offsets;
        self.put(&out)
    }
}

/// How many of `entries` are made ready together: as many as come to [`TOGETHER`] bytes of
/// streams, and one at the least.
fn together(entries: &[(u32, &Written)]) -> usize {
    let mut held = 0usize;
    for (at, (_, entry)) in entries.iter().enumerate() {
        if let Written::Stream(stream) = entry {
            held = held.saturating_add(stream.data.len());
        }
        if held >= TOGETHER {
            return at + 1;
        }
    }
    entries.len()
}

/// What a write by `options` makes an object ready with that knows of no other.
fn making<'a>(options: &WriteOptions, names: &'a NameTable, is_sealed: bool) -> Making<'a> {
    Making {
        names,
        codings: Codings::of_a_stream(options, names),
        roles: None,
        metadata: None,
        spelling: Spelling::of(options),
        plainly: None,
        enclosing: Enclosing::of_a_rewrite(is_sealed),
        lookup: &Gone,
        passes: Passes::default(),
    }
}

/// Where what an object refers to is looked for once it is written: nowhere. A stream whose
/// filters are an object of their own keeps them as they are, and every object is at the
/// generation that all of a file written whole are.
struct Gone;

impl Lookup for Gone {
    fn look<'a>(&'a self, object: &'a Object) -> Looked<'a> {
        match self.finds(object) {
            true => Looked::Held(object),
            false => Looked::NULL,
        }
    }

    fn finds(&self, object: &Object) -> bool {
        !matches!(object, Object::Ref(_))
    }

    fn generation(&self, _: ObjRef) -> u16 {
        0
    }
}

/// Where the objects of a file begin, by their numbers, in the order they are written.
///
/// Objects are written in runs of numbers that follow one another, so of most there is kept
/// how much further into the file it begins than the one before it, which is a byte or two;
/// a file of any length places all of its objects in little.
#[derive(Default)]
struct Offsets {
    /// The runs, each by its first number.
    runs: BTreeMap<u32, Run>,
    /// How far each object of a run is from the one before it, run after run, in groups of
    /// seven bits with the lowest first.
    steps: Pieces<u8>,
    /// The first number of the run that is written to, and the last object.
    now: Option<(u32, u32, u64)>,
}

/// Objects written one after another, each with the number after the one before.
struct Run {
    /// Where the first begins.
    at: u64,
    /// How many there are.
    count: u32,
    /// Where in [`Offsets::steps`] theirs begin.
    steps: usize,
}

impl Offsets {
    /// Whether an object of this number is written.
    fn has(&self, num: u32) -> bool {
        let before = self.runs.range(..=num).next_back();
        before.is_some_and(|(first, run)| num - first < run.count)
    }

    /// Notes that object `num` begins at `offset`, which is past all the others. `false`,
    /// with nothing noted, where one of that number does already.
    fn push(&mut self, num: u32, offset: u64) -> bool {
        if self.has(num) {
            return false;
        }
        let before = self
            .now
            .filter(|(_, last, _)| last.checked_add(1) == Some(num));
        let run = before.and_then(|(first, _, at)| Some((first, at, self.runs.get_mut(&first)?)));
        let first = match run {
            Some((first, at, run)) => {
                run.count += 1;
                step(&mut self.steps, offset.saturating_sub(at));
                first
            }
            None => {
                let run = Run {
                    at: offset,
                    count: 1,
                    steps: self.steps.len(),
                };
                self.runs.insert(num, run);
                num
            }
        };
        self.now = Some((first, num, offset));
        true
    }

    /// The highest number there is, and zero where there is none.
    fn last(&self) -> u32 {
        let last = self.runs.last_key_value();
        last.map_or(0, |(first, run)| first.saturating_add(run.count - 1))
    }

    /// Where the last of the objects written begins.
    fn furthest(&self) -> u64 {
        self.now.map_or(0, |(_, _, offset)| offset)
    }

    /// Every number, ascending, with where its object begins.
    fn iter(&self) -> impl Iterator<Item = (u32, u64)> + '_ {
        self.runs.iter().flat_map(|(first, run)| {
            let mut steps = self.steps.from(run.steps);
            let mut at = run.at;
            (0..run.count).map(move |nth| {
                if nth > 0 {
                    at = at.saturating_add(stepped(&mut steps));
                }
                (first.saturating_add(nth), at)
            })
        })
    }

    /// The first number and the count of every stretch of numbers without a gap, ascending.
    fn sections(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        let mut runs = self
            .runs
            .iter()
            .map(|(first, run)| (*first, run.count))
            .peekable();
        std::iter::from_fn(move || {
            let (first, mut count) = runs.next()?;
            while let Some((_, more)) =
                runs.next_if(|(next, _)| first.checked_add(count) == Some(*next))
            {
                count = count.saturating_add(more);
            }
            Some((first, count))
        })
    }
}

/// Writes `step` in groups of seven bits, the lowest first.
fn step(steps: &mut Pieces<u8>, mut step: u64) {
    while step >= 0x80 {
        steps.push(0x80 | (step & 0x7f) as u8);
        step >>= 7;
    }
    steps.push(step as u8);
}

/// The next of the steps that [`step`] wrote.
fn stepped(steps: &mut impl Iterator<Item = u8>) -> u64 {
    let (mut step, mut shift) = (0u64, 0u32);
    for byte in steps {
        step |= u64::from(byte & 0x7f).checked_shl(shift).unwrap_or(0);
        shift += 7;
        if byte < 0x80 {
            break;
        }
    }
    step
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write::StreamData;

    /// Whatever order objects come in, each is placed where it begins, once, and the numbers
    /// without a gap between them are one section.
    #[test]
    fn objects_are_placed_in_whatever_order_they_come() {
        let mut offsets = Offsets::default();
        let written = [
            (3, 15),
            (4, 16),
            (5, 400),
            (9, 20_000),
            (10, 1 << 40),
            (1, 1 << 41),
            (2, u64::MAX - 1),
            (u32::MAX, u64::MAX),
        ];
        assert_eq!((offsets.last(), offsets.furthest()), (0, 0));
        for (num, at) in written {
            assert!(!offsets.has(num));
            assert!(offsets.push(num, at));
            assert!(offsets.has(num));
            assert!(!offsets.push(num, u64::MAX), "{num} is there");
            assert_eq!(offsets.furthest(), at);
        }
        for absent in [0, 6, 8, 11, u32::MAX - 1] {
            assert!(!offsets.has(absent), "{absent}");
        }
        let mut sorted = written;
        sorted.sort_unstable();
        assert!(offsets.iter().eq(sorted));
        assert!(offsets.sections().eq([(1, 5), (9, 2), (u32::MAX, 1)]));
        assert_eq!(offsets.last(), u32::MAX);
    }

    /// A file that runs past what a classic table can say of it has a cross-reference
    /// stream, which places its objects as far in as they are.
    #[test]
    fn a_file_past_ten_digits_is_placed_by_a_stream() {
        let names = Arc::new(NameTable::new());
        let named = |entries: Vec<(&[u8], Object)>| -> Dict {
            let entry = |(key, value): (&[u8], Object)| (names.intern(key), value);
            entries.into_iter().map(entry).collect()
        };
        let trailer = named(vec![(b"Root", Object::Ref(ObjRef::new(1, 0)))]);
        for (before, is_a_table) in [
            (FURTHEST_IN_A_TABLE, true),
            (FURTHEST_IN_A_TABLE + 1, false),
        ] {
            let options = WriteOptions::default();
            let mut writer = SinkWriter::new(Vec::new(), &options, Arc::clone(&names));
            let writer = writer.as_mut().expect("nothing is refused");
            // As though so much had been written.
            writer.len = before;
            let catalog = named(vec![(b"Type", Object::Name(names.intern(b"Catalog")))]);
            let written = writer.write(1, &Written::Object(Object::Dict(catalog)));
            written.expect("a vector takes it");
            let taken = std::mem::replace(
                writer,
                SinkWriter::new(Vec::new(), &options, Arc::clone(&names)).expect("nothing is"),
            );
            let end = taken.finish(&trailer).expect("a vector takes it");
            let text = String::from_utf8_lossy(&end);
            assert_eq!(text.contains("\nxref\n0 2\n"), is_a_table, "{text}");
            assert_eq!(text.contains("/Type /XRef"), !is_a_table, "{text}");
            match is_a_table {
                true => assert!(text.contains(&format!("{before:010} 00000 n \n"))),
                false => {
                    let row = [&[1], &before.to_be_bytes()[3..], &[0, 0]].concat();
                    assert!(end.windows(row.len()).any(|at| at == row));
                }
            }
        }
    }

    /// What is refused of an object leaves the file as it was.
    #[test]
    fn an_object_that_is_refused_is_not_written() {
        let names = Arc::new(NameTable::new());
        let options = WriteOptions::default();
        let writer = SinkWriter::new(Vec::new(), &options, Arc::clone(&names));
        let mut writer = writer.expect("nothing is refused");
        let object = Written::Object(Object::Int(5));
        assert!(writer.write(3, &object).is_ok());
        let len = writer.len;

        let filter = Object::Name(names.intern(b"BrotliDecode"));
        let coded = Written::Stream(StreamData {
            dict: [(Name::FILTER, filter)].into_iter().collect(),
            data: vec![1, 2],
        });
        for (num, entry) in [(0, &object), (3, &object), (4, &coded)] {
            let refused = writer.write(num, entry).expect_err("it is refused");
            assert_eq!(refused.kind(), io::ErrorKind::InvalidInput);
            assert_eq!((writer.len, writer.offsets.last()), (len, 3), "{num}");
        }
        for batch in [[(5, &object), (5, &object)], [(6, &object), (3, &object)]] {
            let twice = writer
                .write_all(&batch)
                .expect_err("a number is there twice");
            assert_eq!(twice.kind(), io::ErrorKind::InvalidInput);
            assert_eq!((writer.len, writer.offsets.last()), (len, 3));
        }
        assert!(writer.write_all(&[(5, &object), (6, &object)]).is_ok());
    }

    /// Takes `room` bytes, and fails at the one after them.
    struct Full {
        room: usize,
        failures: usize,
    }

    impl Write for Full {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            match self.room.min(bytes.len()) {
                0 => {
                    self.failures += 1;
                    Err(io::Error::new(io::ErrorKind::StorageFull, "no room"))
                }
                taken => {
                    self.room -= taken;
                    Ok(taken)
                }
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A sink that failed is given nothing more, and whatever is asked of the writer then has
    /// the sink's error: a file with a hole in it never ends as though it were whole.
    #[test]
    fn a_sink_that_failed_is_given_nothing_more() {
        let names = Arc::new(NameTable::new());
        let sink = Full {
            room: 40,
            failures: 0,
        };
        let writer = SinkWriter::new(sink, &WriteOptions::default(), names);
        let mut writer = writer.expect("nothing is refused");
        let object = Written::Object(Object::Int(5));
        let mut num = 1;
        let error = loop {
            match writer.write(num, &object) {
                Ok(()) => num += 1,
                Err(error) => break error,
            }
        };
        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
        assert!(num > 1, "it took one before that");
        writer.sink.room = 1 << 20;
        let again = writer.write(num + 1, &object).expect_err("it failed");
        assert_eq!(again.kind(), io::ErrorKind::StorageFull);
        assert_eq!(writer.sink.failures, 1);
        let ended = writer.finish(&Dict::new());
        assert_eq!(
            ended.err().map(|error| error.kind()),
            Some(io::ErrorKind::StorageFull)
        );
    }
}
