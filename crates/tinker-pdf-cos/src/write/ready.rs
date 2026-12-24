//! Objects made ready and serialised: a stream's filters undone and its bytes
//! coded as the write asks, then sealed with its cipher, a window of streams at a
//! time.

use std::borrow::Cow;

use tinker_pdf_pool::Parallelism;

use super::chain::{restated, Clear, Enclosing, Lookup, Stage, Treatment};
use super::coding::Codings;
use super::syntax::{is_text, Speller};
use super::{ObjectCipher, StreamCoding, StreamData, Written};
use crate::limits;
use crate::name::{Name, NameTable};
use crate::object::{Dict, Object};
use crate::work::Work;

/// Compresses a stream's data and records the filter, when asked and when it
/// helps.
///
/// A stream that already declares a `/Filter` is left alone: its bytes are
/// already encoded, and wrapping them again would need the filter array
/// rewritten and would usually make them larger. A result no smaller than the
/// input is discarded for the same reason — an already-compressed image does
/// not compress twice.
///
/// # The first of those is a contract, not an optimisation
///
/// [`crate::ImageData::Compressed`] depends on it. That variant's whole point
/// is that a PNG's IDAT reaches a page **unmodified**, as `/FlateDecode` with
/// `/Predictor 15`; a writer that re-deflated it would produce a stream whose
/// declared filter describes the inner encoding and whose bytes are the outer
/// one, which no reader can undo. The dictionary is the only signal available
/// here — the bytes cannot be asked whether they are encoded — so the rule is
/// exactly "a `/Filter` key means hands off", and
/// `a_stream_that_already_declares_a_filter_is_handed_through_untouched`
/// asserts it rather than leaving it to be re-derived from this comment. A
/// write asked to undo filters has them off the stream, and out of its
/// dictionary, before it comes here ([`Making::ready`]).
pub(crate) fn maybe_compress<'d>(
    data: impl Into<Cow<'d, [u8]>>,
    dict: &mut Dict,
    names: &NameTable,
    coding: Option<StreamCoding>,
) -> Vec<u8> {
    let data = data.into();
    let Some(coding) = coding else {
        return data.into_owned();
    };
    if data.is_empty() || dict.contains_key(Name::FILTER) {
        return data.into_owned();
    }
    // 14.3.2: a metadata stream is written for tools that read XMP without
    // reading PDF — a packet scanner looks for `<?xpacket` in the raw bytes —
    // and ISO 19005 forbids a `/Filter` on one outright. So compression never
    // reaches it, whatever the caller asked for.
    if is_metadata(dict, names) {
        return data.into_owned();
    }

    let (packed, filter) = coding.code(&data);
    if packed.len() >= data.len() {
        return data.into_owned();
    }

    // 7.3.8.2: `/DecodeParms` are the parameters of the filters `/Filter`
    // names. This stream named none, so any it carries described nothing, and
    // left beside the filter written here they would be read as its own —
    // under Table 6's abbreviation too, which this engine reads in a stream
    // dictionary as producers write it.
    for key in [Some(Name::DECODE_PARMS), names.lookup(b"DP")] {
        if let Some(key) = key.filter(|key| dict.contains_key(*key)) {
            *dict = crate::edit::without(dict, key);
        }
    }
    dict.insert(Name::FILTER, Object::Name(names.intern(filter)));
    packed
}

/// Whether `dict` is a metadata stream's, which a write gives no filter that
/// has none.
fn is_metadata(dict: &Dict, names: &NameTable) -> bool {
    dict.get_name(Name::TYPE) == Some(names.intern(b"Metadata"))
}

/// One numbered object as it is serialised: an object as it stands, or a
/// stream's dictionary and bytes once [`Making::ready`] has made of them what
/// the write asks.
pub(crate) enum Ready<'a> {
    /// An object, written as it stands.
    Object(&'a Object),
    /// A stream.
    Stream(ReadyStream),
}

impl Ready<'_> {
    /// Whether it is a stream this write gave the extension's filter, or left
    /// it on where it was asked to undo it ([`Codings::extends`]).
    pub(crate) fn is_extended(&self) -> bool {
        matches!(self, Ready::Stream(stream) if stream.is_extended)
    }
}

/// A stream made ready to serialise.
pub(crate) struct ReadyStream {
    /// Its dictionary, with no `/Length` yet.
    pub(crate) dict: Dict,
    /// Its bytes, coded as asked.
    pub(crate) data: Vec<u8>,
    /// What of it stays as it is in a file whose streams are sealed
    /// ([`Treatment`]).
    pub(crate) clear: Clear,
    /// [`Ready::is_extended`].
    is_extended: bool,
}

impl ReadyStream {
    /// A stream of the writer's own, which nothing is done to but to seal it.
    pub(crate) fn own(dict: Dict, data: Vec<u8>, clear: Clear) -> ReadyStream {
        ReadyStream {
            dict,
            data,
            clear,
            is_extended: false,
        }
    }

    /// The stream in hexadecimal digits, `stages` being the filters it has:
    /// ahead of them all but for a `/Crypt` filter, which 7.4.10 has first.
    fn armoured(self, stages: Vec<Stage>, names: &NameTable) -> ReadyStream {
        let digits = Stage::plain(names.intern(b"ASCIIHexDecode"));
        let crypt = names.lookup(b"Crypt");
        let (mut first, mut rest): (Vec<Stage>, Vec<Stage>) = stages
            .into_iter()
            .partition(|stage| Some(stage.name) == crypt);
        first.push(digits);
        first.append(&mut rest);
        ReadyStream {
            dict: restated(&self.dict, first, names),
            data: tinker_pdf_filters::ascii_hex_encode(&self.data),
            ..self
        }
    }

    /// A stream of the writer's own that has no filter, in hexadecimal digits.
    pub(crate) fn in_digits(self, names: &NameTable) -> ReadyStream {
        self.armoured(Vec::new(), names)
    }
}

/// What a write makes its streams ready with, on whichever thread it does.
#[derive(Clone, Copy)]
pub(crate) struct Making<'a> {
    pub(crate) names: &'a NameTable,
    /// What it does to the filters they come with, and what it codes them
    /// with.
    pub(crate) codings: Codings,
    /// What the file they go into says of their encryption.
    pub(crate) enclosing: Enclosing,
    /// Where a stream's dictionary finds what it refers to.
    pub(crate) lookup: &'a dyn Lookup,
    /// What the save has done before them.
    pub(crate) passes: Passes<'a>,
}

/// What a save that runs passes of its own before the writer hands it of them.
#[derive(Clone, Copy, Default)]
pub(crate) struct Passes<'a> {
    /// The tally they counted into, where the save counts, which the writer's
    /// decoding and sealing count into as well.
    pub(crate) work: Option<&'a Work>,
    /// The bytes they added to the file by undoing filters, out of the
    /// [`limits::MAX_UNDONE_BYTES`] one save may add.
    pub(crate) undone: usize,
}

impl<'a> Passes<'a> {
    /// None, of a save that counts into `work`.
    pub(crate) fn counting(work: Option<&'a Work>) -> Passes<'a> {
        Passes { work, undone: 0 }
    }
}

impl Making<'_> {
    /// Whether a stream that is not text is put in hexadecimal digits: not in
    /// a file whose streams are sealed, where the cipher's bytes stand
    /// outermost and nothing says that they are digits.
    pub(crate) fn armours(&self) -> bool {
        self.codings.armours && !self.enclosing.is_sealed
    }

    /// Whether the write changes a filter that a stream comes with, or puts
    /// one before it.
    pub(super) fn changes_filters(&self) -> bool {
        self.codings.undoing.is_some() || self.armours()
    }

    /// Object `num` made ready to serialise: a stream rid of the filters the
    /// write undoes, compressed as [`maybe_compress`] compresses it, and put
    /// in digits where the write is to be text.
    pub(crate) fn ready<'e>(&self, num: u32, entry: &'e Written) -> Ready<'e> {
        match entry {
            Written::Object(object) => Ready::Object(object),
            Written::Stream(stream) => {
                Ready::Stream(self.made(num, stream, Treatment::of(stream, self)))
            }
        }
    }

    fn made(&self, num: u32, stream: &StreamData, treatment: Treatment) -> ReadyStream {
        let Treatment {
            clear,
            stages,
            is_restated,
            undoing,
        } = treatment;
        let undone = undoing.and_then(|undoing| {
            let data = undoing.run(num, &stream.data, self)?;
            let dict = restated(&stream.dict, undoing.left.clone(), self.names);
            let coded = self.coded(dict, Some(undoing.left), Cow::Owned(data));
            // A write that compresses has filters off to put its own in their
            // place, which is no use where they did as well.
            let is_kept = self.codings.coding.is_some() && coded.data.len() >= stream.data.len();
            (!is_kept).then_some(coded)
        });
        let Coded { dict, stages, data } = undone.unwrap_or_else(|| {
            let dict = match &stages {
                Some(stages) if is_restated => restated(&stream.dict, stages.clone(), self.names),
                _ => stream.dict.clone(),
            };
            self.coded(dict, stages, Cow::Borrowed(&stream.data))
        });

        // A metadata stream that has no filter is there for tools that read no
        // PDF, and gets none ([`maybe_compress`]).
        let is_found = !dict.contains_key(Name::FILTER) && is_metadata(&dict, self.names);
        let is_armoured = self.armours() && !is_found && !is_text(data.as_slice());
        let made = ReadyStream {
            is_extended: self.codings.is_extended(stages.as_deref(), self.names),
            dict,
            data,
            clear,
        };
        match stages.filter(|_| is_armoured) {
            Some(stages) => made.armoured(stages, self.names),
            None => made,
        }
    }

    /// `data` under `dict`, compressed as [`maybe_compress`] compresses it.
    /// `stages` are the filters `dict` has, where they were read.
    fn coded(&self, mut dict: Dict, stages: Option<Vec<Stage>>, data: Cow<'_, [u8]>) -> Coded {
        let is_bare = !dict.contains_key(Name::FILTER);
        let data = maybe_compress(data, &mut dict, self.names, self.codings.coding);
        let ours = dict.get_name(Name::FILTER).filter(|_| is_bare);
        let stages = match is_bare {
            true => Some(ours.into_iter().map(Stage::plain).collect()),
            false => stages,
        };
        Coded { dict, stages, data }
    }
}

/// A stream under the filters it is written with, but for digits.
struct Coded {
    dict: Dict,
    /// Those filters, where they were read.
    stages: Option<Vec<Stage>>,
    data: Vec<u8>,
}

/// What undoing the filters of a file's streams may still add to it
/// ([`limits::MAX_UNDONE_BYTES`]), spent in the order the streams are written,
/// so that it is spent on the same ones whatever the threads.
pub(crate) struct Room(usize);

impl Room {
    /// What the save's passes left of it, for a file nothing is written of.
    pub(crate) fn after(passes: Passes<'_>) -> Room {
        Room(limits::MAX_UNDONE_BYTES.saturating_sub(passes.undone))
    }

    /// `made`, object `num` of the file as `entry` was made ready, where there
    /// is room for what undoing its filters added; and with them on it where
    /// there is not.
    pub(crate) fn admit<'e>(
        &mut self,
        (num, entry): (u32, &'e Written),
        made: Ready<'e>,
        how: &Making<'_>,
    ) -> Ready<'e> {
        let (Written::Stream(stream), Ready::Stream(ready)) = (entry, &made) else {
            return made;
        };
        if how.codings.undoing.is_none() {
            return made;
        }
        let added = ready.data.len().saturating_sub(stream.data.len());
        match self.0.checked_sub(added) {
            Some(left) => {
                self.0 = left;
                made
            }
            None => {
                let codings = how.codings.leaving_filters();
                Making { codings, ..*how }.ready(num, entry)
            }
        }
    }
}

#[cfg(test)]
pub(crate) static COMPRESSED: std::sync::Mutex<Vec<(std::thread::ThreadId, bool)>> =
    std::sync::Mutex::new(Vec::new());

/// Records, under `cfg(test)` only, that a stream of a pooled write called on
/// `caller`'s thread was made ready on a worker or not: what
/// `compression_on_four_threads_runs_on_no_caller_thread` reads, its own
/// thread's entries apart from every other test's.
#[cfg(test)]
fn compressed_on(caller: std::thread::ThreadId) {
    if let Ok(mut compressed) = COMPRESSED.lock() {
        compressed.push((caller, tinker_pdf_pool::on_worker()));
    }
}

/// Nothing is recorded outside a test.
#[cfg(not(test))]
fn compressed_on(_caller: std::thread::ThreadId) {}

/// Every stream of `entries`, each under its number, made ready
/// ([`Making::ready`]) on the threads `parallelism` names, each into a
/// pre-sized slot of its own, in entry order; `None` for an entry that is no
/// stream.
pub(crate) fn ready_all<'e>(
    entries: &[(u32, &'e Written)],
    how: &Making<'_>,
    parallelism: Parallelism,
) -> Vec<Option<Ready<'e>>> {
    let streams: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, (_, entry))| matches!(entry, Written::Stream(_)))
        .map(|(at, _)| at)
        .collect();
    let caller = std::thread::current().id();
    let made = tinker_pdf_pool::map(&parallelism, streams.len(), |slot| {
        compressed_on(caller);
        streams
            .get(slot)
            .and_then(|at| entries.get(*at))
            .map(|(num, entry)| how.ready(*num, entry))
    });
    let mut out: Vec<Option<Ready<'e>>> = entries.iter().map(|_| None).collect();
    for (at, made) in streams.into_iter().zip(made) {
        if let Some(slot) = out.get_mut(at) {
            *slot = made;
        }
    }
    out
}

/// Whether a write compresses on the pool: it compresses at all, and was
/// asked for threads.
pub(crate) fn pooled(coding: Option<StreamCoding>, parallelism: Parallelism) -> bool {
    coding.is_some() && matches!(parallelism, Parallelism::Threads(threads) if threads > 0)
}

/// How many streams a window of a pooled write holds for each worker it may
/// start: enough that one slow stream does not leave the rest idle for long,
/// few enough that a window's compressed bytes are a small part of the file.
const WINDOW_PER_WORKER: usize = 8;

/// How many streams a window of a serial write that encrypts holds: as many
/// as the AES core seals side by side in one pass, so that the window's
/// streams fill its lanes and the extra memory is a few streams.
pub(crate) const SEALED_TOGETHER: usize = tinker_pdf_crypto::aes::SIDE_BY_SIDE;

/// How many bytes of streams made ready a serial window that encrypts holds
/// before it closes short of [`SEALED_TOGETHER`]: a stream whose filters were
/// undone may be a thousand times what the file had of it.
const HELD_TOGETHER: usize = 32 << 20;

/// How a run of numbered objects is serialised ([`write_entries`]): what its
/// streams are made ready with, how its objects are spelled, the cipher that
/// seals them, and the threads compression may take.
#[derive(Clone, Copy)]
pub(crate) struct Serialising<'a> {
    pub(crate) making: Making<'a>,
    pub(crate) speller: Speller<'a>,
    pub(crate) crypt: Option<&'a dyn ObjectCipher>,
    pub(crate) parallelism: Parallelism,
}

/// Writes `entries` into `out` in their order, recording where each begins in
/// `offsets`, and answers whether any of them is a stream that has the
/// document use the extension ([`Ready::is_extended`]).
///
/// A write that neither compresses on the pool nor encrypts makes each object
/// ready ([`Making::ready`]) and writes it in turn. Otherwise the entries go a
/// window at a time: on the pool ([`pooled`]) a window holds the streams its
/// workers take, made ready side by side, each into a slot of its own
/// ([`ready_all`]); serially it holds [`SEALED_TOGETHER`] streams, made ready
/// in turn. Under a cipher the window's streams are then sealed
/// together ([`seal_window`]) — side by side through the AES core, where the
/// cipher seals so — and its objects serialised in their order, each string
/// sealed as it is written. Every stream's bytes are those sealing it alone
/// writes, so the output is the serial writer's whichever way, and the extra
/// memory one window's streams.
pub(super) fn write_entries(
    out: &mut Vec<u8>,
    offsets: &mut Vec<(u32, u64)>,
    entries: &[(u32, &Written)],
    how: Serialising<'_>,
) -> bool {
    let mut any = false;
    let mut room = Room::after(how.making.passes);
    let making = &how.making;
    let on_pool = pooled(making.codings.coding, how.parallelism);
    if !on_pool && how.crypt.is_none() {
        for &(num, entry) in entries {
            offsets.push((num, out.len() as u64));
            let made = room.admit((num, entry), making.ready(num, entry), making);
            any |= made.is_extended();
            write_ready(out, num, made, how.speller, None, None);
        }
        return any;
    }
    let window = if on_pool {
        how.parallelism
            .workers(entries.len())
            .max(1)
            .saturating_mul(WINDOW_PER_WORKER)
    } else {
        SEALED_TOGETHER
    };
    let mut rest = entries;
    while !rest.is_empty() {
        let len = window_len(rest.iter().map(|(_, entry)| *entry), window);
        let now = rest.get(..len).unwrap_or(rest);
        let made: Vec<Ready<'_>> = if on_pool {
            ready_all(now, making, how.parallelism)
                .into_iter()
                .zip(now)
                .map(|(made, &(num, entry))| {
                    let made = made.unwrap_or_else(|| making.ready(num, entry));
                    room.admit((num, entry), made, making)
                })
                .collect()
        } else {
            ready_window(now, making, &mut room)
        };
        any |= made.iter().any(Ready::is_extended);
        let (now, later) = rest.split_at(made.len().min(rest.len()));
        let sealed = seal_window(
            now.iter().map(|(num, _)| *num),
            &made,
            how.crypt,
            making.passes.work,
        );
        for ((&(num, _), made), sealed) in now.iter().zip(made).zip(sealed) {
            offsets.push((num, out.len() as u64));
            write_ready(out, num, made, how.speller, how.crypt, sealed);
        }
        rest = later;
    }
    any
}

/// The first of `entries` made ready in turn on this thread: all of them, or
/// as many as hold [`HELD_TOGETHER`] bytes of streams.
pub(crate) fn ready_window<'e>(
    entries: &[(u32, &'e Written)],
    how: &Making<'_>,
    room: &mut Room,
) -> Vec<Ready<'e>> {
    let mut held = 0usize;
    let mut out = Vec::with_capacity(entries.len());
    for &(num, entry) in entries {
        let made = room.admit((num, entry), how.ready(num, entry), how);
        if let Ready::Stream(stream) = &made {
            held = held.saturating_add(stream.data.len());
        }
        out.push(made);
        if held >= HELD_TOGETHER {
            break;
        }
    }
    out
}

/// How many of `entries` a window takes: those up to and including its
/// `window`th stream, or all of them where they hold fewer.
pub(crate) fn window_len<'a>(entries: impl Iterator<Item = &'a Written>, window: usize) -> usize {
    let mut streams = 0;
    let mut len = 0;
    for entry in entries {
        len += 1;
        if matches!(entry, Written::Stream(_)) {
            streams += 1;
            if streams == window {
                break;
            }
        }
    }
    len
}

/// The bytes each object of a window is written with where it is a stream,
/// the window's streams sealed together by `crypt`
/// ([`ObjectCipher::encrypt_streams`]), which counts what it ran into `work`:
/// `numbers` are the window's object numbers and `made` its objects made
/// ready. `None` for an object that is no stream and for one that stays in the
/// clear, and for every object where nothing seals.
pub(crate) fn seal_window(
    numbers: impl Iterator<Item = u32>,
    made: &[Ready<'_>],
    crypt: Option<&dyn ObjectCipher>,
    work: Option<&Work>,
) -> Vec<Option<Vec<u8>>> {
    let Some(cipher) = crypt else {
        return made.iter().map(|_| None).collect();
    };
    let streams: Vec<(&[u8], u32)> = numbers
        .zip(made)
        .filter_map(|(num, made)| match made {
            Ready::Stream(stream) if stream.clear == Clear::Nothing => {
                Some((stream.data.as_slice(), num))
            }
            _ => None,
        })
        .collect();
    let mut sealed = cipher.encrypt_streams(&streams, work).into_iter();
    made.iter()
        .map(|made| match made {
            Ready::Stream(stream) if stream.clear == Clear::Nothing => sealed.next(),
            _ => None,
        })
        .collect()
}

/// Writes one numbered object as it stands, whichever kind it is, with
/// nothing compressed and a stream sealed whatever it is.
pub(crate) fn write_entry(
    out: &mut Vec<u8>,
    num: u32,
    entry: &Written,
    speller: Speller<'_>,
    crypt: Option<&dyn ObjectCipher>,
) {
    let made = match entry {
        Written::Object(object) => Ready::Object(object),
        Written::Stream(StreamData { dict, data }) => {
            Ready::Stream(ReadyStream::own(dict.clone(), data.clone(), Clear::Nothing))
        }
    };
    write_ready(out, num, made, speller, crypt, None);
}

/// Writes one numbered object made ready ([`Making::ready`]), header to
/// `endobj`, encrypting it with `crypt` as it goes: a stream with `sealed`,
/// where its window sealed it already ([`seal_window`]), and sealed alone here
/// where not. What a caller measures afterwards is the length of what is in
/// the file.
pub(crate) fn write_ready(
    out: &mut Vec<u8>,
    num: u32,
    entry: Ready<'_>,
    speller: Speller<'_>,
    crypt: Option<&dyn ObjectCipher>,
    sealed: Option<Vec<u8>>,
) {
    out.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
    match entry {
        Ready::Object(object) => match crypt {
            // 7.6.2: every string in the file is encrypted too, not only the
            // streams. Leaving them in the clear puts titles, form values and
            // annotation contents in plain sight inside a file that claims to
            // be encrypted.
            Some(cipher) => speller.object(out, &cipher.encrypt_strings(object, num)),
            None => speller.object(out, object),
        },
        Ready::Stream(ReadyStream {
            mut dict,
            data,
            clear,
            ..
        }) => {
            // 7.3.8.2: /Length must agree with the bytes that follow, so the
            // writer computes it rather than trusting whatever was there.
            // Encryption is the last thing applied and the first thing undone,
            // so it wraps the compressed bytes rather than the other way round.
            let data = match (sealed, crypt) {
                (Some(sealed), _) => sealed,
                (None, Some(cipher)) if clear == Clear::Nothing => {
                    cipher.encrypt_stream(&data, num)
                }
                (None, _) => data,
            };
            dict.insert(Name::LENGTH, Object::Int(data.len() as i64));
            match crypt.filter(|_| clear != Clear::Everything) {
                // 7.6.2 again: a stream's dictionary holds strings as any
                // object does — an embedded file's `/Params` `/CheckSum` and
                // `/ModDate`, a form's `/PieceInfo` — and the reader decrypts
                // them there. Writing it as given put those in the clear in a
                // file sealed everywhere else, and a reader then decrypted the
                // clear bytes into garbage. One walk over the whole dictionary,
                // so its strings take the object's string nonces, which start
                // above the stream's own.
                Some(cipher) => {
                    speller.object(out, &cipher.encrypt_strings(&Object::Dict(dict), num));
                }
                None => speller.dict(out, &dict),
            }
            out.extend_from_slice(b"\nstream\n");
            out.extend_from_slice(&data);
            out.extend_from_slice(b"\nendstream");
        }
    }
    out.extend_from_slice(b"\nendobj\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::ObjRef;
    use crate::write::{
        incremental_update_reserving, rewrite, ObjectSet, StreamData, UpdatePlan, WriteOptions,
    };

    fn names() -> NameTable {
        NameTable::new()
    }

    #[test]
    fn a_streams_length_is_written_for_it() {
        let table = names();
        let mut out = Vec::new();
        write_entry(
            &mut out,
            4,
            &Written::Stream(StreamData {
                dict: Dict::new(),
                data: b"hello".to_vec(),
            }),
            Speller::plain(&table),
            None,
        );
        let text = String::from_utf8_lossy(&out);

        assert!(text.contains("/Length 5"), "got {text}");
        assert!(text.contains("stream\nhello\nendstream"), "got {text}");
    }

    /// The contract [`ImageData::Compressed`] rests on, asserted rather than
    /// inferred from `maybe_compress`'s shape.
    ///
    /// The bytes below are highly compressible on purpose — a run of one value,
    /// which `zlib_compress` shortens by an order of magnitude — so "no smaller
    /// than the input" cannot be what spares them. Only the `/Filter` key can.
    /// Both directions are checked, because a test that only pinned the
    /// declining half would pass on a `maybe_compress` that had stopped
    /// compressing anything at all.
    #[test]
    fn a_stream_that_already_declares_a_filter_is_handed_through_untouched() {
        let table = names();
        let data = vec![0x5Au8; 4096];

        let mut bare = Dict::new();
        let packed = maybe_compress(&data, &mut bare, &table, Some(StreamCoding::Flate));
        assert!(
            packed.len() < data.len() / 4,
            "an unfiltered stream is compressed: {} bytes",
            packed.len()
        );
        assert!(
            bare.contains_key(Name::FILTER),
            "and the writer records that it did"
        );

        let mut declared = Dict::new();
        declared.insert(Name::FILTER, Object::Name(table.intern(b"FlateDecode")));
        declared.insert(Name::DECODE_PARMS, {
            let mut parms = Dict::new();
            parms.insert(table.intern(b"Predictor"), Object::Int(15));
            Object::Dict(parms)
        });
        let before = declared.clone();
        let through = maybe_compress(&data, &mut declared, &table, Some(StreamCoding::Flate));

        assert_eq!(through, data, "the bytes are the bytes that were handed in");
        assert_eq!(
            declared, before,
            "and the dictionary is untouched, /DecodeParms included"
        );

        // The same holds for a filter that is not this writer's own, since the
        // rule is the key's presence and never which codec it names.
        let mut dct = Dict::new();
        dct.insert(Name::FILTER, Object::Name(table.intern(b"DCTDecode")));
        assert_eq!(
            maybe_compress(&data, &mut dct, &table, Some(StreamCoding::Flate)),
            data
        );
    }

    /// **Parameters that belong to no filter are not left for the one the
    /// writer adds** (7.3.8.2). A stream with a predictor in its
    /// `/DecodeParms`, or in the `/DP` the reader takes for it, and no
    /// `/Filter` is its bytes as they stand; compressed with the predictor
    /// kept, it would read back as rows nothing had predicted. A write that
    /// does not compress it says what it was given.
    #[test]
    fn parameters_of_no_filter_are_not_left_for_the_writers_own() {
        for (key, compress) in [
            ("DecodeParms", false),
            ("DecodeParms", true),
            ("DP", false),
            ("DP", true),
        ] {
            let table = names();
            let (mut objects, trailer) = a_set_of_streams(1, &table);
            let data: Vec<u8> = b"0 0 m 100 100 l S ".repeat(40);
            let mut parms = Dict::new();
            parms.insert(table.intern(b"Predictor"), Object::Int(12));
            parms.insert(table.intern(b"Columns"), Object::Int(4));
            let mut dict = Dict::new();
            dict.insert(table.intern(key.as_bytes()), Object::Dict(parms));
            objects.insert_stream(
                2,
                StreamData {
                    dict,
                    data: data.clone(),
                },
            );
            let options = WriteOptions {
                compress,
                ..WriteOptions::default()
            };
            let bytes = rewrite(&objects, &trailer, &options, &table);
            crate::written_support::authored("a stream with parameters and no filter", &bytes);
            let doc = crate::CosDocument::open(bytes).expect("it opens");
            let stream = doc.get(ObjRef::new(2, 0)).expect("the stream");
            let dict = stream.as_stream().expect("a stream").dict.clone();
            assert_eq!(dict.contains_key(Name::FILTER), compress);
            let kept = dict.contains_key(doc.names_table().intern(key.as_bytes()));
            assert_eq!(kept, !compress, "/{key}");
            assert_eq!(
                doc.stream_decoded(ObjRef::new(2, 0)).ok(),
                Some(data.clone()),
                "/{key}, compress: {compress}"
            );
        }
    }

    /// A stream of `data` under the dictionary `text` spells.
    fn stream(table: &NameTable, text: &str, data: &[u8]) -> StreamData {
        let mut sink = crate::warn::WarningSink::new();
        let parsed = crate::parse::parse_object_at(text.as_bytes(), 0, table, &mut sink);
        StreamData {
            dict: parsed.object.as_dict().cloned().expect("a dictionary"),
            data: data.to_vec(),
        }
    }

    /// `given` as object 1 of a file written with `options`, sealed or not, its
    /// dictionary spelled and its data.
    fn made(
        table: &NameTable,
        given: StreamData,
        options: &WriteOptions,
        is_sealed: bool,
    ) -> (String, Vec<u8>) {
        let objects = ObjectSet::new();
        let making = Making {
            names: table,
            codings: Codings::of_an_update(options, table),
            enclosing: Enclosing::of_a_rewrite(is_sealed),
            lookup: &objects,
            passes: Passes::default(),
        };
        let entry = Written::Stream(given);
        let Ready::Stream(made) = making.ready(1, &entry) else {
            panic!("a stream is made ready as one");
        };
        let mut out = Vec::new();
        crate::write::write_object(&mut out, &Object::Dict(made.dict), table);
        (String::from_utf8(out).expect("text"), made.data)
    }

    /// Every filter a stream may come behind is undone, whatever stands with
    /// it, and what it was given goes with it; what a write cannot undo stays
    /// whole.
    #[test]
    fn a_write_undoes_what_it_can_and_leaves_the_rest_whole() {
        let table = names();
        let text = b"0 0 m 100 100 l S ".repeat(40);
        let zlib = tinker_pdf_filters::zlib_compress(&text);
        let digits = tinker_pdf_filters::ascii_hex_encode;
        let rows: Vec<u8> = text.chunks(18).fold(Vec::new(), |mut rows, row| {
            rows.push(0);
            rows.extend_from_slice(row);
            rows
        });
        let predicted = tinker_pdf_filters::zlib_compress(&rows);
        let dense = tinker_pdf_filters::BrotliLevel::Dense;
        let brotli = tinker_pdf_filters::brotli_compress(&text, dense);
        let mut torn = zlib.clone();
        torn.truncate(zlib.len() / 2);
        let mut mistold = zlib.clone();
        if let Some(last) = mistold.last_mut() {
            *last ^= 1;
        }
        let undo = WriteOptions {
            undo_filters: true,
            ..WriteOptions::default()
        };
        for (given, data, wanted) in [
            // Nothing to undo.
            ("<</K 1>>", &text, Some("<</K 1>>")),
            ("<</Filter[]/K 1>>", &text, Some("<</K 1>>")),
            // Filters alone, together, abbreviated and given what they need.
            ("<</Filter/FlateDecode>>", &zlib, Some("<<>>")),
            ("<</Filter[/Fl]/DL 720>>", &zlib, Some("<</DL 720>>")),
            ("<</Filter/BrotliDecode>>", &brotli, Some("<<>>")),
            (
                "<</Filter[/ASCIIHexDecode/FlateDecode]/DecodeParms[null null]/K 1>>",
                &digits(&zlib),
                Some("<</K 1>>"),
            ),
            (
                "<</Filter/FlateDecode/DP<</Predictor 12/Columns 18>>>>",
                &predicted,
                Some("<<>>"),
            ),
            // One that is no filter of a file that seals nothing.
            ("<</Filter[/Crypt/FlateDecode]>>", &zlib, Some("<<>>")),
            // A filter nobody has, one whose data is cut short, one whose data
            // is not what its checksum says, and one that is given nothing it
            // can take.
            ("<</Filter/NoSuchDecode>>", &zlib, None),
            ("<</Filter[/FlateDecode/NoSuchDecode]>>", &zlib, None),
            ("<</Filter/FlateDecode>>", &torn, None),
            ("<</Filter/FlateDecode>>", &mistold, None),
            (
                "<</Filter/FlateDecode/DecodeParms<</Predictor 12/Columns 0>>>>",
                &zlib,
                None,
            ),
            // Data that is in a file of its own.
            ("<</F(data)/Filter/FlateDecode>>", &zlib, None),
        ] {
            let (dict, bytes) = made(&table, stream(&table, given, data), &undo, false);
            match wanted {
                Some(wanted) => {
                    let wanted = made(&table, stream(&table, wanted, &text), &undo, false);
                    assert_eq!(dict, wanted.0, "{given}");
                    assert!(bytes == text, "{given}: the text it codes");
                }
                None => {
                    let left = WriteOptions::default();
                    let left = made(&table, stream(&table, given, data), &left, false);
                    assert!((dict, bytes) == left, "{given}: as it came");
                }
            }
        }
    }

    /// An image codec codes samples: it stays, with what it is given, and only
    /// what stands before it goes. One that a filter follows is nothing a
    /// reader has a meaning for, and stays as it is.
    #[test]
    fn an_image_codec_keeps_its_bytes() {
        let table = names();
        let codec = b"the codec's own bytes, which nothing here reads".to_vec();
        let zlib = tinker_pdf_filters::zlib_compress(&codec);
        let undo = WriteOptions {
            undo_filters: true,
            ..WriteOptions::default()
        };
        for (given, data, wanted, left) in [
            (
                "<</Filter/DCTDecode/DecodeParms<</ColorTransform 0>>>>",
                &codec,
                "<</Filter /DCTDecode/DecodeParms <</ColorTransform 0>>>>",
                &codec,
            ),
            (
                "<</Filter[/FlateDecode/CCITTFaxDecode]/DecodeParms[null<</K -1>>]>>",
                &zlib,
                "<</Filter /CCITTFaxDecode/DecodeParms <</K -1>>>>",
                &codec,
            ),
            (
                "<</Filter[/FlateDecode/JPXDecode]>>",
                &zlib,
                "<</Filter /JPXDecode>>",
                &codec,
            ),
            (
                "<</Filter[/DCTDecode/FlateDecode]>>",
                &codec,
                "<</Filter [/DCTDecode /FlateDecode]>>",
                &codec,
            ),
        ] {
            let (dict, bytes) = made(&table, stream(&table, given, data), &undo, false);
            assert_eq!(dict, wanted, "{given}");
            assert!(bytes == *left, "{given}");
        }
    }

    /// A file that seals its streams tells one it leaves in the clear by the
    /// `/Crypt` filter on it, which therefore stays when the rest are undone:
    /// first, as 7.4.10 has it, wherever it stood.
    #[test]
    fn a_crypt_filter_stays_in_a_file_that_seals_its_streams() {
        let table = names();
        let text = b"0 0 m 100 100 l S ".repeat(40);
        let zlib = tinker_pdf_filters::zlib_compress(&text);
        let undo = WriteOptions {
            undo_filters: true,
            ..WriteOptions::default()
        };
        for (given, wanted) in [
            (
                "<</Filter[/Crypt/FlateDecode]/DecodeParms[<</Name/Identity>>null]>>",
                "<</Filter /Crypt/DecodeParms <</Name /Identity>>>>",
            ),
            (
                "<</Filter[/FlateDecode/JPXDecode/Crypt/Crypt]>>",
                "<</Filter [/Crypt /JPXDecode]>>",
            ),
        ] {
            let (dict, bytes) = made(&table, stream(&table, given, &zlib), &undo, true);
            assert_eq!(dict, wanted, "{given}");
            assert!(bytes == text, "{given}");
        }
    }

    /// A write that undoes and compresses codes a stream anew, and keeps what
    /// it came with where that is as short.
    #[test]
    fn a_stream_coded_anew_is_never_longer() {
        let table = names();
        let text = b"0 0 m 100 100 l S ".repeat(400);
        let zlib = tinker_pdf_filters::zlib_compress(&text);
        let digits = tinker_pdf_filters::ascii_hex_encode(&text);
        let dense = tinker_pdf_filters::BrotliLevel::Dense;
        let brotli = tinker_pdf_filters::brotli_compress(&text, dense);
        assert!(brotli.len() < zlib.len());
        let anew = WriteOptions {
            undo_filters: true,
            compress: true,
            ..WriteOptions::default()
        };
        for (given, data, wanted, left) in [
            ("<</K 1>>", &text, "<</K 1/Filter /FlateDecode>>", &zlib),
            (
                "<</Filter/ASCIIHexDecode>>",
                &digits,
                "<</Filter /FlateDecode>>",
                &zlib,
            ),
            (
                "<</Filter/FlateDecode/K 1>>",
                &zlib,
                "<</Filter /FlateDecode/K 1>>",
                &zlib,
            ),
            (
                "<</Filter/BrotliDecode>>",
                &brotli,
                "<</Filter /BrotliDecode>>",
                &brotli,
            ),
        ] {
            let (dict, bytes) = made(&table, stream(&table, given, data), &anew, false);
            assert_eq!(dict, wanted, "{given}");
            assert!(bytes == *left, "{given}: {} bytes", bytes.len());
        }
    }

    /// A stream that is not text is put in digits ahead of the filters it has,
    /// but for a `/Crypt` filter, which 7.4.10 has first. Text, metadata in the
    /// clear, and all of a file that seals its streams stay as they are.
    #[test]
    fn a_stream_that_is_no_text_is_put_in_digits() {
        let table = names();
        let text = b"0 0 m 100 100 l S\t\r\n".to_vec();
        let binary = [0u8, 255, 10].repeat(30);
        let digits = tinker_pdf_filters::ascii_hex_encode(&binary);
        let armour = WriteOptions {
            armour: true,
            ..WriteOptions::default()
        };
        for (given, data, is_sealed, wanted, left) in [
            ("<</K 1>>", &text, false, "<</K 1>>", &text),
            (
                "<</K 1>>",
                &binary,
                false,
                "<</K 1/Filter /ASCIIHexDecode>>",
                &digits,
            ),
            ("<</K 1>>", &binary, true, "<</K 1>>", &binary),
            (
                "<</Filter/DCTDecode/DecodeParms<</ColorTransform 0>>>>",
                &binary,
                false,
                "<</Filter [/ASCIIHexDecode /DCTDecode]/DecodeParms [null <</ColorTransform 0>>]>>",
                &digits,
            ),
            (
                "<</Filter[/FlateDecode/Crypt]>>",
                &binary,
                false,
                "<</Filter [/Crypt /ASCIIHexDecode /FlateDecode]>>",
                &digits,
            ),
            (
                "<</Type/Metadata>>",
                &binary,
                false,
                "<</Type /Metadata>>",
                &binary,
            ),
            (
                "<</Type/Metadata/Filter/FlateDecode>>",
                &binary,
                false,
                "<</Type /Metadata/Filter [/ASCIIHexDecode /FlateDecode]>>",
                &digits,
            ),
        ] {
            let given_to = stream(&table, given, data);
            let (dict, bytes) = made(&table, given_to, &armour, is_sealed);
            assert_eq!(dict, wanted, "{given}, sealed: {is_sealed}");
            assert!(bytes == *left, "{given}, sealed: {is_sealed}");
        }
    }

    /// What undoing adds to a file is spent in the order its streams are
    /// written, on whatever threads: one there is no room for keeps its
    /// filters, and a smaller one after it may still lose them.
    #[test]
    fn what_undoing_adds_to_a_file_is_bounded() {
        let table = names();
        let objects = ObjectSet::new();
        let options = WriteOptions {
            undo_filters: true,
            ..WriteOptions::default()
        };
        let making = Making {
            names: &table,
            codings: Codings::of_an_update(&options, &table),
            enclosing: Enclosing::of_a_rewrite(false),
            lookup: &objects,
            passes: Passes::default(),
        };
        let of = |len: usize| {
            let zlib = tinker_pdf_filters::zlib_compress(&vec![b' '; len]);
            let added = len - zlib.len();
            let given = stream(&table, "<</Filter/FlateDecode>>", &zlib);
            (Written::Stream(given), added)
        };
        let [(large, most), (larger, _), (small, some)] = [40_000, 50_000, 1_000].map(of);
        let mut room = Room(most + some);
        let undone = [&large, &larger, &small, &small].map(|entry| {
            let made = room.admit((1, entry), making.ready(1, entry), &making);
            matches!(made, Ready::Stream(made) if !made.dict.contains_key(Name::FILTER))
        });
        assert_eq!(undone, [true, false, true, false]);
        assert_eq!(room.0, 0, "all of it is spent");
        let after = |undone| Room::after(Passes { work: None, undone }).0;
        assert_eq!(after(0), limits::MAX_UNDONE_BYTES);
        assert_eq!(after(limits::MAX_UNDONE_BYTES - 7), 7);
        assert_eq!(after(usize::MAX), 0);
    }

    /// A catalog, and `streams` streams of text that deflates, each its own,
    /// with a dictionary between every pair of them.
    fn a_set_of_streams(streams: u32, table: &NameTable) -> (ObjectSet, Dict) {
        let mut objects = ObjectSet::new();
        let mut catalog = Dict::new();
        catalog.insert(Name::TYPE, Object::Name(table.intern(b"Catalog")));
        objects.insert(1, Object::Dict(catalog));
        for index in 0..streams {
            let text: String = (0..60)
                .map(|line| format!("({index} {line}) Tj T* "))
                .collect();
            objects.insert_stream(
                2 + 2 * index,
                StreamData {
                    dict: Dict::new(),
                    data: text.into_bytes(),
                },
            );
            objects.insert(3 + 2 * index, Object::Int(i64::from(index)));
        }
        let mut trailer = Dict::new();
        trailer.insert(Name::ROOT, Object::Ref(ObjRef::new(1, 0)));
        (objects, trailer)
    }

    /// This thread's records of where a pooled write made its streams ready,
    /// taken out of the shared record.
    fn taken() -> Vec<bool> {
        let me = std::thread::current().id();
        let mut taken = Vec::new();
        if let Ok(mut compressed) = COMPRESSED.lock() {
            compressed.retain(|(caller, on_worker)| {
                if *caller == me {
                    taken.push(*on_worker);
                    false
                } else {
                    true
                }
            });
        }
        taken
    }

    /// **Compression on four threads runs on no caller thread.** A rewrite of
    /// forty streams compressing on four threads — two windows, of thirty-two
    /// streams and of eight — makes every stream ready on a worker and none
    /// on the calling thread; on `wasm32-wasip1`, where no thread starts, all
    /// forty on the caller. The same rewrite serially, and one on four
    /// threads that compresses nothing, put no stream on the pool at all.
    #[test]
    fn compression_on_four_threads_runs_on_no_caller_thread() {
        let table = names();
        let (objects, trailer) = a_set_of_streams(40, &table);
        let _ = taken();

        let four = WriteOptions {
            compress: true,
            parallelism: Parallelism::Threads(4),
            ..WriteOptions::default()
        };
        let pooled = rewrite(&objects, &trailer, &four, &table);
        let ran = taken();
        crate::written_support::authored("forty streams compressed on four threads", &pooled);
        assert_eq!(ran.len(), 40, "every stream was made ready on the pool");
        if cfg!(target_family = "wasm") {
            assert!(ran.iter().all(|on_worker| !on_worker), "the caller ran all");
        } else {
            assert!(
                ran.iter().all(|on_worker| *on_worker),
                "a stream was compressed on the calling thread"
            );
        }

        let serial = rewrite(
            &objects,
            &trailer,
            &WriteOptions {
                compress: true,
                ..WriteOptions::default()
            },
            &table,
        );
        assert!(taken().is_empty(), "a serial write uses no pool");
        assert!(pooled == serial, "and writes the pooled write's bytes");

        let _ = rewrite(
            &objects,
            &trailer,
            &WriteOptions {
                parallelism: Parallelism::Threads(4),
                ..WriteOptions::default()
            },
            &table,
        );
        assert!(taken().is_empty(), "nothing to compress, nothing pooled");
    }

    /// **A pooled write is the serial write at every window's edge.** Sets of
    /// one, two, seven, eight, nine, thirty-one to thirty-three and sixty-five
    /// streams — windows exactly full, one short, one over, and a window of a
    /// single stream — rewritten and appended as an update on 1, 2, 3, 4 and 7
    /// threads, each byte for byte the serial write.
    #[test]
    fn a_pooled_write_is_the_serial_write_at_every_window_edge() {
        let table = names();
        for streams in [1u32, 2, 7, 8, 9, 31, 32, 33, 65] {
            let (objects, trailer) = a_set_of_streams(streams, &table);
            let options = |parallelism| WriteOptions {
                compress: true,
                parallelism,
                ..WriteOptions::default()
            };
            let serial = rewrite(&objects, &trailer, &options(Parallelism::Serial), &table);
            let original = rewrite(&objects, &trailer, &WriteOptions::default(), &table);
            let update = |parallelism| {
                let plan = UpdatePlan {
                    parallelism,
                    ..UpdatePlan::of_a_set(&objects, &table, true, None)
                };
                incremental_update_reserving(&original, &objects, &trailer, 0, &plan).0
            };
            let serial_update = update(Parallelism::Serial);
            crate::written_support::authored("streams compressed serially", &serial);
            crate::written_support::authored("streams updated serially", &serial_update);
            for threads in [1usize, 2, 3, 4, 7] {
                let pooled = rewrite(
                    &objects,
                    &trailer,
                    &options(Parallelism::Threads(threads)),
                    &table,
                );
                assert!(
                    pooled == serial,
                    "{streams} streams on {threads} threads: the rewrite differs"
                );
                assert!(
                    update(Parallelism::Threads(threads)) == serial_update,
                    "{streams} streams on {threads} threads: the update differs"
                );
            }
        }
        let _ = taken();
    }
}
