//! A document written to a sink as its objects come (`docs/features/writing.md`, *A file
//! written as it is made*): its bytes are those that the writer of whole documents makes.

mod written_support;

use std::cell::Cell;
use std::io::{self, Write};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use tinker_pdf_cos::write::{rewrite, SinkRefusal, SinkWriter};
use tinker_pdf_cos::{
    BrotliLevel, CosDocument, DeflateLevel, Dict, Encryption, FileIdentifier, LadderLevel, Name,
    NameTable, ObjRef, Object, ObjectSet, ObjectSyntax, Parallelism, PdfString, StreamCoding,
    StreamData, StreamRoles, WriteMode, WriteOptions, Written,
};
use written_support::{authored, rewritten, Handed, Key, Locked};

const PASSWORD: &str = "as it comes";

const CONTENT: &[u8] = b"BT /F 12 Tf 20 60 Td (Written as it comes) Tj ET\n";

/// What a document is written of, and the file it was read from, where it was.
struct Of {
    what: &'static str,
    objects: ObjectSet,
    trailer: Dict,
    names: Arc<NameTable>,
    file: Option<Vec<u8>>,
}

fn to(num: u32) -> Object {
    Object::Ref(ObjRef::new(num, 0))
}

fn dict(names: &NameTable, entries: &[(&str, Object)]) -> Dict {
    let entry = |(key, value): &(&str, Object)| (names.intern(key.as_bytes()), value.clone());
    entries.iter().map(entry).collect()
}

/// A document of two pages, with a stream of every kind that a write tells from another,
/// and numbers here and there that nothing has.
fn made() -> Of {
    let names = Arc::new(NameTable::new());
    let name = |name: &str| Object::Name(names.intern(name.as_bytes()));
    let dict = |entries: &[(&str, Object)]| dict(&names, entries);
    let ints = |ints: &[i64]| Object::Array(ints.iter().copied().map(Object::Int).collect());
    let mut objects = ObjectSet::new();
    let mut put = |num: u32, entries: &[(&str, Object)]| {
        objects.insert(num, Object::Dict(dict(entries)));
    };
    put(
        1,
        &[
            ("Type", name("Catalog")),
            ("Pages", to(2)),
            ("Metadata", to(12)),
        ],
    );
    let kids = Object::Array(vec![to(3), to(8)]);
    put(
        2,
        &[
            ("Type", name("Pages")),
            ("Kids", kids),
            ("Count", Object::Int(2)),
        ],
    );
    let fonts = Object::Dict(dict(&[("F", to(5))]));
    let images = Object::Dict(dict(&[("Im", to(7)), ("Coded", to(10))]));
    let resources = Object::Dict(dict(&[("Font", fonts), ("XObject", images)]));
    for (page, contents) in [(3, 4), (8, 9)] {
        put(
            page,
            &[
                ("Type", name("Page")),
                ("Parent", to(2)),
                ("MediaBox", ints(&[0, 0, 200, 100])),
                ("Resources", resources.clone()),
                ("Contents", to(contents)),
            ],
        );
    }
    put(
        5,
        &[
            ("Type", name("Font")),
            ("Subtype", name("Type1")),
            ("BaseFont", name("Helvetica")),
        ],
    );
    let text = |bytes: &[u8]| Object::String(PdfString::literal(bytes.to_vec()));
    put(
        16,
        &[
            ("Title", text(b"Written (as it comes) \\ \r\n")),
            (
                "Author",
                Object::String(PdfString::hex(vec![0xFE, 0xFF, 1, 2])),
            ),
        ],
    );
    // What another file said of its layout, which no file that is written has.
    put(17, &[("Linearized", Object::Int(1)), ("N", Object::Int(2))]);

    let mut stream = |num: u32, entries: &[(&str, Object)], data: Vec<u8>| {
        let dict = dict(entries);
        objects.insert_stream(num, StreamData { dict, data });
    };
    stream(4, &[], CONTENT.repeat(40));
    let gray = [
        ("Type", name("XObject")),
        ("Subtype", name("Image")),
        ("Width", Object::Int(64)),
        ("Height", Object::Int(64)),
        ("ColorSpace", name("DeviceGray")),
        ("BitsPerComponent", Object::Int(8)),
    ];
    let samples: Vec<u8> = (0..64 * 64).map(|at: u32| (at / 64) as u8).collect();
    stream(7, &gray, samples.clone());
    let digits = tinker_pdf_filters::ascii_hex_encode(CONTENT);
    let filter = ("Filter", name("ASCIIHexDecode"));
    stream(9, std::slice::from_ref(&filter), digits);
    let coded = tinker_pdf_filters::zlib_compress(&samples);
    let filter = ("Filter", Object::Array(vec![name("FlateDecode")]));
    let parms = Object::Array(vec![Object::Dict(dict(&[("Predictor", Object::Int(1))]))]);
    let coded_as = [&gray[..], &[filter, ("DecodeParms", parms)]].concat();
    stream(10, &coded_as, coded);
    stream(
        12,
        &[("Type", name("Metadata")), ("Subtype", name("XML"))],
        PACKET.to_vec(),
    );

    let id = |byte: u8| Object::String(PdfString::hex(vec![byte; 16]));
    let trailer = dict(&[
        ("Root", to(1)),
        ("Info", to(16)),
        ("ID", Object::Array(vec![id(1), id(2)])),
        ("Size", Object::Int(5)),
        ("Prev", Object::Int(9)),
        ("XRefStm", Object::Int(9)),
    ]);
    Of {
        what: "one that is made",
        objects,
        trailer,
        names,
        file: None,
    }
}

const PACKET: &[u8] = b"<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
    <x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF \
    xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"/></x:xmpmeta>\n\
    <?xpacket end=\"w\"?>";

/// `object` of `from`, in the names of `into`.
fn moved(object: &Object, from: &NameTable, into: &NameTable) -> Object {
    let named = |name: Name| into.intern(&from.bytes(name).expect("a name it has"));
    let of_dict = |dict: &Dict| -> Dict {
        let entries = dict.iter();
        entries
            .map(|(key, value)| (named(*key), moved(value, from, into)))
            .collect()
    };
    match object {
        Object::Name(name) => Object::Name(named(*name)),
        Object::Dict(dict) => Object::Dict(of_dict(dict)),
        Object::Array(items) => {
            Object::Array(items.iter().map(|item| moved(item, from, into)).collect())
        }
        other => other.clone(),
    }
}

/// The objects of a committed document.
fn read(file: &'static str) -> Of {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
    let bytes = std::fs::read(path.join(file)).expect("a committed document");
    let doc = CosDocument::open(bytes.clone()).expect("it opens");
    let (from, names) = (doc.names_table(), Arc::new(NameTable::new()));
    let of_dict = |dict: &Dict| match moved(&Object::Dict(dict.clone()), from, &names) {
        Object::Dict(dict) => dict,
        _ => Dict::new(),
    };
    let mut objects = ObjectSet::new();
    for (num, _) in doc.xref().iter().filter(|(num, _)| *num > 0) {
        let at = ObjRef::new(num, 0);
        match &*doc.get(at).expect("it is read") {
            Object::Stream(stream) => {
                let dict = of_dict(&stream.dict);
                let data = doc.stream_raw(at).expect("its data");
                objects.insert_stream(num, StreamData { dict, data });
            }
            object => objects.insert(num, moved(object, from, &names)),
        }
    }
    let trailer = of_dict(doc.trailer());
    Of {
        what: file,
        objects,
        trailer,
        names,
        file: Some(bytes),
    }
}

fn plain() -> WriteOptions {
    WriteOptions::default()
}

fn encryption() -> Option<Encryption> {
    Some(Encryption {
        user_password: PASSWORD.into(),
        owner_password: "whose it is".into(),
        permissions: -4,
        entropy: std::array::from_fn(|at| at as u8),
    })
}

/// Every option that a document can be written by as its objects come.
fn asked() -> Vec<(&'static str, WriteOptions)> {
    let compressed = || WriteOptions {
        compress: true,
        ..plain()
    };
    let threads = Parallelism::Threads(3);
    vec![
        ("as they are", plain()),
        ("compressed", compressed()),
        (
            "compressed, fast",
            WriteOptions {
                effort: DeflateLevel::Fast,
                ..compressed()
            },
        ),
        (
            "compressed, dense",
            WriteOptions {
                effort: DeflateLevel::Dense,
                ..compressed()
            },
        ),
        (
            "compressed on threads",
            WriteOptions {
                parallelism: threads,
                ..compressed()
            },
        ),
        (
            "for people",
            WriteOptions {
                syntax: ObjectSyntax::Pretty,
                ..plain()
            },
        ),
        (
            "a line for each object, that says what it was, which is nothing",
            WriteOptions {
                syntax: ObjectSyntax::Line,
                original_numbers: true,
                ..plain()
            },
        ),
        (
            "compact, for PDF 2.0",
            WriteOptions {
                syntax: ObjectSyntax::Compact,
                version: (2, 0),
                ..plain()
            },
        ),
        (
            "as text",
            WriteOptions {
                armour: true,
                ..plain()
            },
        ),
        (
            "as text, compressed",
            WriteOptions {
                armour: true,
                ..compressed()
            },
        ),
        (
            "known by what they were",
            WriteOptions {
                identifier: FileIdentifier::Kept,
                ..plain()
            },
        ),
        (
            "known by nothing they were",
            WriteOptions {
                identifier: FileIdentifier::Regenerated,
                ..plain()
            },
        ),
        (
            "known as every other, its streams ending on their last line",
            WriteOptions {
                identifier: FileIdentifier::Static,
                newline_before_endstream: false,
                ..plain()
            },
        ),
        (
            "with the object streams it came in, which are none",
            WriteOptions {
                keep_object_streams: true,
                ..plain()
            },
        ),
        (
            "encrypted",
            WriteOptions {
                encryption: encryption(),
                ..plain()
            },
        ),
        (
            "encrypted, compressed on threads",
            WriteOptions {
                encryption: encryption(),
                parallelism: threads,
                ..compressed()
            },
        ),
    ]
}

/// The file `of` is written as where its objects are handed over `at_once` at a time.
fn sunk(of: &Of, options: &WriteOptions, at_once: usize) -> Vec<u8> {
    let writer = SinkWriter::new(Vec::new(), options, Arc::clone(&of.names));
    let mut writer = writer.expect("it can be written as it comes");
    let entries: Vec<(u32, &Written)> = of.objects.iter().map(|(num, at)| (*num, at)).collect();
    for entries in entries.chunks(at_once) {
        let written = match entries {
            [(num, entry)] => writer.write(*num, entry),
            _ => writer.write_all(entries),
        };
        written.expect("a vector takes it");
    }
    writer.finish(&of.trailer).expect("a vector takes it")
}

/// Holds `bytes` to be a document as good as the one it is of.
fn held(what: &str, of: &Of, options: &WriteOptions, bytes: &[u8]) -> CosDocument {
    let handed = match options.encryption {
        Some(_) => Handed::from(Locked {
            bytes: bytes.to_vec(),
            key: Key::Password(PASSWORD),
        }),
        None => Handed::from(bytes),
    };
    match &of.file {
        Some(input) => rewritten(what, input, handed),
        None => authored(what, handed),
    }
}

/// **The sink writer matches the whole writer**: for objects that come in the order of
/// their numbers, one after another or several at once, the bytes are those that the writer
/// of whole documents makes of them, whichever options it is written by.
#[test]
fn the_sink_writer_matches_the_whole_writer() {
    let documents = [
        made(),
        read("simple-text.pdf"),
        read("outline-3level.pdf"),
        read("form-fields.pdf"),
        read("annotations.pdf"),
    ];
    for of in &documents {
        for (how, options) in asked() {
            // A key takes long to derive, and the first has every kind of thing to seal.
            if options.encryption.is_some() && of.file.is_some() {
                continue;
            }
            let what = format!("{} {how}", of.what);
            let whole = rewrite(&of.objects, &of.trailer, &options, &of.names);
            for at_once in [1, 3, of.objects.len()] {
                assert!(sunk(of, &options, at_once) == whole, "{what}, {at_once}");
            }
            held(&what, of, &options, &whole);
        }
    }
}

/// Objects may come in any order: the file has the same objects under the same numbers, and
/// its table is one that a reader finds nothing to mend in.
#[test]
fn objects_may_come_in_any_order() {
    let of = made();
    let mut entries: Vec<(u32, &Written)> = of.objects.iter().map(|(num, at)| (*num, at)).collect();
    entries.reverse();
    entries.swap(2, 7);
    let options = plain();
    let writer = SinkWriter::new(Vec::new(), &options, Arc::clone(&of.names));
    let mut writer = writer.expect("it can be written as it comes");
    for (num, entry) in &entries {
        writer.write(*num, entry).expect("a vector takes it");
    }
    let bytes = writer.finish(&of.trailer).expect("a vector takes it");
    let doc = held("objects in another order", &of, &options, &bytes);
    assert_eq!(doc.ladder_level(), LadderLevel::Trust);

    let whole = rewrite(&of.objects, &of.trailer, &options, &of.names);
    let whole = CosDocument::open(whole).expect("it opens");
    let numbers = |doc: &CosDocument| doc.xref().iter().map(|(num, _)| num).collect::<Vec<_>>();
    assert_eq!(numbers(&doc), numbers(&whole));
    for num in numbers(&doc).into_iter().filter(|num| *num > 0) {
        let at = Object::Ref(ObjRef::new(num, 0));
        assert_eq!(doc.difference(&at, &whole, &at), None, "{num}");
    }
}

/// Counts what it is given.
struct Counted(Rc<Cell<usize>>);

impl Write for Counted {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.set(self.0.get() + bytes.len());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// An object is in the sink once it is handed over: nothing of it waits for the next.
#[test]
fn an_object_is_written_as_it_comes() {
    let of = made();
    let taken = Rc::new(Cell::new(0));
    let sink = Counted(Rc::clone(&taken));
    let options = plain();
    let writer = SinkWriter::new(sink, &options, Arc::clone(&of.names));
    let mut writer = writer.expect("it can be written as it comes");
    assert_eq!(taken.get(), 0, "nothing before the first");
    for (num, entry) in of.objects.iter() {
        let before = taken.get();
        writer.write(*num, entry).expect("it takes it");
        let len = match entry {
            Written::Stream(stream) => stream.data.len(),
            Written::Object(_) => 0,
        };
        assert!(taken.get() > before + len, "{num}");
    }
    let whole = rewrite(&of.objects, &of.trailer, &options, &of.names);
    assert!(writer.finish(&of.trailer).is_ok());
    assert_eq!(taken.get(), whole.len());
}

/// **What takes a whole document is refused before anything is written**, each option by its
/// own reason.
#[test]
fn what_takes_a_whole_document_is_refused() {
    let refused = [
        (
            WriteOptions {
                mode: WriteMode::Incremental,
                ..plain()
            },
            SinkRefusal::Update,
        ),
        (
            WriteOptions {
                linearize: true,
                ..plain()
            },
            SinkRefusal::Linearized,
        ),
        (
            WriteOptions {
                object_streams: true,
                ..plain()
            },
            SinkRefusal::ObjectStreams,
        ),
        (
            WriteOptions {
                garbage_collect: true,
                ..plain()
            },
            SinkRefusal::GarbageCollection,
        ),
        (
            WriteOptions {
                deduplicate_streams: true,
                ..plain()
            },
            SinkRefusal::Deduplication,
        ),
        (
            WriteOptions {
                compress: true,
                roles: StreamRoles {
                    images: false,
                    ..StreamRoles::ALL
                },
                ..plain()
            },
            SinkRefusal::Roles,
        ),
        (
            WriteOptions {
                compress: true,
                coding: StreamCoding::Brotli(BrotliLevel::Fast),
                ..plain()
            },
            SinkRefusal::Brotli,
        ),
        (
            WriteOptions {
                undo_filters: true,
                ..plain()
            },
            SinkRefusal::UndoneFilters,
        ),
        (
            WriteOptions {
                verbatim_metadata: true,
                ..plain()
            },
            SinkRefusal::VerbatimMetadata,
        ),
    ];
    let mut said = Vec::new();
    for (options, why) in refused {
        assert_eq!(SinkRefusal::of(&options), Some(why));
        let writer = SinkWriter::new(Vec::new(), &options, Arc::new(NameTable::new()));
        assert_eq!(writer.err(), Some(why));
        let why = why.to_string();
        assert!(!why.is_empty() && !said.contains(&why), "{why}");
        said.push(why);
    }
    for (how, options) in asked() {
        assert_eq!(SinkRefusal::of(&options), None, "{how}");
    }
}

/// A stream whose filters are an object of their own, which may be written long before it or
/// after it, has them as it came, and its data under them, whatever the others are given.
#[test]
fn a_stream_whose_filters_are_elsewhere_keeps_them() {
    let of = made();
    let name = |name: &[u8]| Object::Name(of.names.intern(name));
    let filters = Object::Array(vec![name(b"ASCIIHexDecode"), name(b"FlateDecode")]);
    let content = CONTENT.repeat(3);
    let data = tinker_pdf_filters::ascii_hex_encode(&tinker_pdf_filters::zlib_compress(&content));
    let its = dict(&of.names, &[("Filter", to(30))]);
    let content_of_its = Written::Stream(StreamData { dict: its, data });
    for (how, options) in asked() {
        let writer = SinkWriter::new(Vec::new(), &options, Arc::clone(&of.names));
        let mut writer = writer.expect("it can be written as it comes");
        for (num, entry) in of.objects.iter() {
            let entry = if *num == 4 { &content_of_its } else { entry };
            writer.write(*num, entry).expect("a vector takes it");
        }
        let list = Written::Object(filters.clone());
        writer.write(30, &list).expect("a vector takes it");
        let bytes = writer.finish(&of.trailer).expect("a vector takes it");
        let doc = held(how, &of, &options, &bytes);
        let at = ObjRef::new(4, 0);
        assert_eq!(doc.stream_decoded(at).ok(), Some(content.clone()), "{how}");
        let its = doc.get(at).expect("it is read");
        let its = its.as_dict().expect("a stream's dictionary");
        assert_eq!(its.get_ref(Name::FILTER), Some(ObjRef::new(30, 0)), "{how}");
    }
}
