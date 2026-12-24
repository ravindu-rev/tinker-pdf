//! Objects made ready and serialised: a stream's bytes compressed as the write
//! asks and sealed with its cipher, a window of streams at a time.

use tinker_pdf_pool::Parallelism;

use super::chain::{restated, Clear, Enclosing, Lookup, Treatment};
use super::syntax::write_dict;
use super::{write_object, ObjectCipher, StreamCoding, Written};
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
/// asserts it rather than leaving it to be re-derived from this comment.
pub(crate) fn maybe_compress(
    data: &[u8],
    dict: &mut Dict,
    names: &NameTable,
    coding: Option<StreamCoding>,
) -> Vec<u8> {
    let Some(coding) = coding else {
        return data.to_vec();
    };
    if data.is_empty() || dict.contains_key(Name::FILTER) {
        return data.to_vec();
    }
    // 14.3.2: a metadata stream is written for tools that read XMP without
    // reading PDF — a packet scanner looks for `<?xpacket` in the raw bytes —
    // and ISO 19005 forbids a `/Filter` on one outright. So compression never
    // reaches it, whatever the caller asked for.
    if dict.get_name(Name::TYPE) == Some(names.intern(b"Metadata")) {
        return data.to_vec();
    }

    let (packed, filter) = coding.code(data);
    if packed.len() >= data.len() {
        return data.to_vec();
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

/// One numbered object as it is serialised: an object as it stands, or a
/// stream's dictionary and bytes once [`maybe_compress`] has made of them what
/// the write asks.
pub(crate) enum Ready<'a> {
    /// An object, written as it stands.
    Object(&'a Object),
    /// A stream.
    Stream(ReadyStream),
}

/// A stream made ready to serialise.
pub(crate) struct ReadyStream {
    /// Its dictionary, with no `/Length` yet.
    pub(crate) dict: Dict,
    /// Its bytes, compressed as asked.
    pub(crate) data: Vec<u8>,
    /// What of it stays as it is in a file whose streams are sealed
    /// ([`Treatment`]).
    pub(crate) clear: Clear,
}

/// `entry` made ready to serialise: a stream with the filters `treatment` has
/// for it, compressed as [`maybe_compress`] compresses it.
pub(crate) fn ready<'a>(
    entry: &'a Written,
    treatment: &Treatment,
    names: &NameTable,
    coding: Option<StreamCoding>,
) -> Ready<'a> {
    match entry {
        Written::Object(object) => Ready::Object(object),
        Written::Stream(stream) => {
            let mut dict = match &treatment.stages {
                Some(stages) => restated(&stream.dict, stages.clone(), names),
                None => stream.dict.clone(),
            };
            let data = maybe_compress(&stream.data, &mut dict, names, coding);
            Ready::Stream(ReadyStream {
                dict,
                data,
                clear: treatment.clear,
            })
        }
    }
}

/// Whether making `entry` ready coded it: a stream that came with no filter
/// and is written with one.
pub(crate) fn coded(entry: &Written, made: &Ready<'_>) -> bool {
    match (entry, made) {
        (Written::Stream(given), Ready::Stream(made)) => {
            !given.dict.contains_key(Name::FILTER) && made.dict.contains_key(Name::FILTER)
        }
        _ => false,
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

/// Every stream of `entries`, each with its treatment, made ready ([`ready`])
/// on the threads `parallelism` names, each into a pre-sized slot of its own,
/// in entry order; `None` for an entry that is no stream.
pub(crate) fn ready_all<'a>(
    entries: &[(&'a Written, Treatment)],
    names: &NameTable,
    coding: Option<StreamCoding>,
    parallelism: Parallelism,
) -> Vec<Option<Ready<'a>>> {
    let streams: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, (entry, _))| matches!(entry, Written::Stream(_)))
        .map(|(at, _)| at)
        .collect();
    let caller = std::thread::current().id();
    let made = tinker_pdf_pool::map(&parallelism, streams.len(), |slot| {
        compressed_on(caller);
        streams
            .get(slot)
            .and_then(|at| entries.get(*at))
            .map(|(entry, treatment)| ready(entry, treatment, names, coding))
    });
    let mut out: Vec<Option<Ready<'a>>> = entries.iter().map(|_| None).collect();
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

/// How a run of numbered objects is serialised ([`write_entries`]): the
/// names they are written with, what their streams are compressed with if
/// they are, the cipher that seals them, what the file says of that and where
/// a stream's dictionary finds what it refers to, the threads compression may
/// take, and the tally the sealing counts into.
#[derive(Clone, Copy)]
pub(crate) struct Serialising<'a> {
    pub(crate) names: &'a NameTable,
    pub(crate) coding: Option<StreamCoding>,
    pub(crate) crypt: Option<&'a dyn ObjectCipher>,
    pub(crate) enclosing: Enclosing,
    pub(crate) lookup: &'a dyn Lookup,
    pub(crate) parallelism: Parallelism,
    pub(crate) work: Option<&'a Work>,
}

impl Serialising<'_> {
    /// What becomes of `entry` ([`Treatment::of`]).
    fn treatment(&self, entry: &Written) -> Treatment {
        Treatment::of(entry, self.enclosing, self.names, self.lookup)
    }

    /// `entry` made ready on this thread.
    fn ready<'e>(&self, entry: &'e Written) -> Ready<'e> {
        ready(entry, &self.treatment(entry), self.names, self.coding)
    }
}

/// Writes `entries` into `out` in their order, recording where each begins in
/// `offsets`, and answers whether it coded any stream of them ([`coded`]).
///
/// A write that neither compresses on the pool nor encrypts makes each object
/// ready ([`ready`]) and writes it in turn. Otherwise the entries go a window
/// at a time: on the pool ([`pooled`]) a window holds the streams its workers
/// take, made ready side by side, each into a slot of its own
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
    let on_pool = pooled(how.coding, how.parallelism);
    if !on_pool && how.crypt.is_none() {
        for (num, entry) in entries {
            offsets.push((*num, out.len() as u64));
            let made = how.ready(entry);
            any |= coded(entry, &made);
            write_ready(out, *num, made, how.names, None, None);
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
        let (now, later) = rest.split_at(len.min(rest.len()));
        let made: Vec<Ready<'_>> = if on_pool {
            let inner: Vec<(&Written, Treatment)> = now
                .iter()
                .map(|(_, entry)| (*entry, how.treatment(entry)))
                .collect();
            ready_all(&inner, how.names, how.coding, how.parallelism)
                .into_iter()
                .zip(now)
                .map(|(made, (_, entry))| made.unwrap_or_else(|| how.ready(entry)))
                .collect()
        } else {
            now.iter().map(|(_, entry)| how.ready(entry)).collect()
        };
        any |= now
            .iter()
            .zip(&made)
            .any(|((_, entry), made)| coded(entry, made));
        let sealed = seal_window(now.iter().map(|(num, _)| *num), &made, how.crypt, how.work);
        for (((num, _), made), sealed) in now.iter().zip(made).zip(sealed) {
            offsets.push((*num, out.len() as u64));
            write_ready(out, *num, made, how.names, how.crypt, sealed);
        }
        rest = later;
    }
    any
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
pub(super) fn write_entry(
    out: &mut Vec<u8>,
    num: u32,
    entry: &Written,
    names: &NameTable,
    crypt: Option<&dyn ObjectCipher>,
) {
    let made = ready(entry, &Treatment::default(), names, None);
    write_ready(out, num, made, names, crypt, None);
}

/// Writes one numbered object made ready ([`ready`]), encrypting it with
/// `crypt` as it goes: a stream with `sealed`, where its window sealed it
/// already ([`seal_window`]), and sealed alone here where not.
fn write_ready(
    out: &mut Vec<u8>,
    num: u32,
    entry: Ready<'_>,
    names: &NameTable,
    crypt: Option<&dyn ObjectCipher>,
    sealed: Option<Vec<u8>>,
) {
    out.extend_from_slice(
        format!(
            "{num} 0 obj
"
        )
        .as_bytes(),
    );
    match entry {
        Ready::Object(object) => match crypt {
            // 7.6.2: every string in the file is encrypted too, not only the
            // streams. Leaving them in the clear puts titles, form values and
            // annotation contents in plain sight inside a file that claims to
            // be encrypted.
            Some(cipher) => write_object(out, &cipher.encrypt_strings(object, num), names),
            None => write_object(out, object, names),
        },
        Ready::Stream(ReadyStream {
            mut dict,
            data,
            clear,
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
                Some(cipher) => write_object(
                    out,
                    &cipher.encrypt_strings(&Object::Dict(dict), num),
                    names,
                ),
                None => write_dict(out, &dict, names, 0),
            }
            out.extend_from_slice(
                b"
stream
",
            );
            out.extend_from_slice(&data);
            out.extend_from_slice(
                b"
endstream",
            );
        }
    }
    out.extend_from_slice(
        b"
endobj
",
    );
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
            &table,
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
                incremental_update_reserving(
                    &original,
                    &objects,
                    &trailer,
                    0,
                    &UpdatePlan {
                        names: &table,
                        compress: true,
                        crypt: None,
                        clear_metadata: false,
                        lookup: &objects,
                        reserved: None,
                        parallelism,
                        work: None,
                        standing: &[],
                    },
                )
                .0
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
