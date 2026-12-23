//! `/BrotliDecode` on write: [`StreamCoding::Brotli`], the coding a rewrite
//! compresses its streams with when it is asked to.
//!
//! The filter is the PDF Association's extension of PDF 2.0 and in no edition
//! of ISO 32000, so there are two things to hold beside the bytes: that the
//! document **says** it uses the extension, where a reader without the filter
//! can still read it, and that nothing is said where nothing was used.
//!
//! The documents are the ones the tree commits: the PDFs of `testdata/`, and
//! the books and fixed documents this engine converts, each as the PDF it
//! wrote of them. What Brotli saves on them is a table beside this file,
//! `brotli_savings.tsv`, which `brotli_savings` writes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tinker_pdf::{
    BrotliLevel, Dict, Document, DocumentBuilder, Encryption, ImageData, ObjRef, Object,
    Parallelism, RenderOptions, StreamCoding, WriteMode, WriteOptions,
};
use tinker_pdf_cos::StreamData;

mod written_support;
use written_support::{authored, rewritten, Key, Locked};

/// Where the committed documents are, and the extensions they have there.
const COMMITTED: [(&str, &[&str]); 3] = [
    ("testdata", &["pdf"]),
    ("crates/tinker-pdf/tests/epub", &["epub"]),
    ("crates/tinker-pdf/tests/xps", &["xps", "oxps"]),
];

/// The user passwords `testdata/README.md` gives its two encrypted files.
fn password(name: &str) -> Option<&'static str> {
    match name {
        "testdata/encrypted-aes256.pdf" => Some("open-sesame"),
        "testdata/permissions-noprint.pdf" => Some("user"),
        _ => None,
    }
}

/// The repository's root.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every committed document's name, in order: its path from the root.
fn committed() -> Vec<String> {
    let mut names = Vec::new();
    for (directory, extensions) in COMMITTED {
        let entries = std::fs::read_dir(root().join(directory)).expect("a committed directory");
        let before = names.len();
        for entry in entries {
            let path = entry.expect("an entry").path();
            let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if extensions.contains(&extension) {
                let file = path.file_name().and_then(|n| n.to_str()).expect("a name");
                names.push(format!("{directory}/{file}"));
            }
        }
        names[before..].sort();
        assert!(names.len() > before, "{directory} holds its documents");
    }
    names
}

/// A committed document as a PDF: the file itself, or the PDF this engine
/// converts it to.
struct Source {
    name: String,
    /// The PDF's bytes.
    bytes: Vec<u8>,
    /// Whether this engine wrote it.
    converted: bool,
    /// It, open and authenticated.
    doc: Document,
    /// What each of its pages shows.
    pages: Vec<(Vec<u8>, String)>,
}

impl Source {
    fn open(name: &str) -> Source {
        let bytes = std::fs::read(root().join(name)).expect("a committed document");
        let read = Document::open(bytes.clone()).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let converted = read.archive().is_some();
        let (bytes, doc) = if converted {
            let written = read.cos().bytes().to_vec();
            let doc = Document::open(written.clone()).expect("the PDF it was converted to");
            (written, doc)
        } else {
            (bytes, read)
        };
        if let Some(password) = password(name) {
            doc.authenticate(password).expect("the password it lists");
        }
        Source {
            name: name.to_string(),
            bytes,
            converted,
            pages: shown(&doc),
            doc,
        }
    }

    /// The file, with what opens it where it is locked.
    fn locked(&self) -> written_support::Handed<'static> {
        match password(&self.name) {
            Some(password) => Locked {
                bytes: self.bytes.clone(),
                key: Key::Password(password),
            }
            .into(),
            None => self.bytes.clone().into(),
        }
    }

    /// Saves it with `options` and holds what was written: strictly valid,
    /// every page drawn and read as the source draws and reads it.
    #[track_caller]
    fn saved(&self, how: &str, options: &WriteOptions) -> (Vec<u8>, Document) {
        let bytes = self.doc.editor().save(options);
        let label = format!("{}, {how}", self.name);
        let key = options
            .encryption
            .as_ref()
            .map(|encryption| Key::Password(&encryption.user_password));
        let output: written_support::Handed<'_> = match key {
            Some(key) => Locked {
                bytes: bytes.clone(),
                key,
            }
            .into(),
            None => bytes.clone().into(),
        };
        let written = if self.converted {
            authored(&label, output)
        } else {
            rewritten(&label, self.locked(), output)
        };
        assert!(shown(&written) == self.pages, "{label}: its pages");
        (bytes, written)
    }
}

/// What each page shows: its pixels, and its text.
fn shown(doc: &Document) -> Vec<(Vec<u8>, String)> {
    (0..doc.page_count())
        .map(|page| {
            let page = doc.page(page).expect("a page");
            let bitmap = page.render(&RenderOptions::at_dpi(36.0));
            (bitmap.data, page.text().plain_text())
        })
        .collect()
}

/// A stream of a document: its filters, its `/Type`, and its bytes as they
/// are stored.
struct Stored {
    filters: Vec<String>,
    kind: Option<String>,
    raw: Vec<u8>,
}

impl Stored {
    fn brotli(&self) -> bool {
        self.filters == ["BrotliDecode"]
    }
}

/// Every stream of `doc`, by object number.
fn streams(doc: &Document) -> BTreeMap<u32, Stored> {
    let cos = doc.cos();
    let named = |object: &Object| -> Option<String> {
        let name = cos.name_bytes(cos.resolve(object).as_name()?)?;
        Some(String::from_utf8_lossy(&name).into_owned())
    };
    let mut out = BTreeMap::new();
    for (num, _) in cos.xref().iter() {
        let at = ObjRef::new(num, 0);
        let Ok(object) = cos.get(at) else { continue };
        let Some(stream) = object.as_stream() else {
            continue;
        };
        let filter = cos.resolve_key(&stream.dict, cos.intern(b"Filter"));
        let filters = match filter.as_ref() {
            Object::Array(chain) => chain.iter().filter_map(named).collect(),
            one => named(one).into_iter().collect(),
        };
        out.insert(
            num,
            Stored {
                filters,
                kind: named(&cos.resolve_key(&stream.dict, cos.intern(b"Type"))),
                raw: cos.stream_raw(at).expect("a stream's bytes"),
            },
        );
    }
    out
}

fn brotli(level: BrotliLevel) -> WriteOptions {
    WriteOptions {
        compress: true,
        coding: StreamCoding::Brotli(level),
        ..WriteOptions::default()
    }
}

/// The version `bytes`' header states.
fn header(bytes: &[u8]) -> &str {
    let line = bytes.split(|byte| *byte == b'\n').next().expect("a line");
    std::str::from_utf8(line).expect("the header")
}

/// What `doc`'s catalog says of the prefix the PDF Association registered:
/// each entry's base version, level and revision.
fn declarations(doc: &Document) -> Vec<(String, i64, Vec<u8>)> {
    let cos = doc.cos();
    let catalog = cos.catalog().expect("a catalog");
    let direct = |dict: &Dict, key: &[u8]| dict.get(cos.intern(key)).cloned();
    let Some(Object::Dict(extensions)) = direct(&catalog, b"Extensions") else {
        return Vec::new();
    };
    let entries = match direct(&extensions, b"PDFa") {
        Some(Object::Array(entries)) => entries,
        Some(entry) => vec![entry],
        None => Vec::new(),
    };
    entries
        .iter()
        .map(|entry| {
            let entry = entry.as_dict().expect("a direct dictionary (7.12.1)");
            let base = direct(entry, b"BaseVersion").expect("the base version");
            let base = cos
                .name_bytes(base.as_name().expect("a name"))
                .expect("spelled");
            let level = direct(entry, b"ExtensionLevel").expect("the level");
            let revision = direct(entry, b"ExtensionRevision").expect("the revision");
            (
                String::from_utf8_lossy(&base).into_owned(),
                level.as_int().expect("an integer"),
                revision.as_string().expect("a string").bytes.clone(),
            )
        })
        .collect()
}

/// Holds that `doc`, written as `bytes`, says what its streams were coded
/// with: the extension's declaration, as its specification prints it, and a
/// version of 2.0 where one of them is Brotli's, and neither where none is.
/// Answers whether one is.
#[track_caller]
fn says_what_it_uses(label: &str, bytes: &[u8], doc: &Document) -> bool {
    let uses = streams(doc).values().any(Stored::brotli);
    let (version, declared) = if uses {
        let extension = ("2.0".to_string(), 1, b"2026".to_vec());
        ("%PDF-2.0", vec![extension])
    } else {
        ("%PDF-1.7", Vec::new())
    };
    assert_eq!(header(bytes), version, "{label}");
    assert_eq!(declarations(doc), declared, "{label}");
    uses
}

/// **Every committed document written with Brotli validates, and reads and
/// renders as it did.** Every stream that came with no filter and that Brotli
/// makes smaller is coded, one that has a filter is carried through byte for
/// byte, and the document's metadata stays in the clear, where a scanner that
/// reads no PDF looks for it (14.3.2). `testdata/`'s pages are a line of text
/// each, some too short for any coding to shorten: a document of those is
/// written as it would have been without the option, and says so.
#[test]
fn every_committed_document_is_written_with_brotli_and_reads_the_same() {
    for name in committed() {
        let source = Source::open(&name);
        let (bytes, written) = source.saved("coded with Brotli", &brotli(BrotliLevel::Ratio));
        let (before, after) = (streams(&source.doc), streams(&written));
        assert_eq!(
            before.keys().collect::<Vec<_>>(),
            after.keys().collect::<Vec<_>>(),
            "{name}: a rewrite keeps its objects' numbers"
        );
        let mut coded = false;
        for (num, was) in &before {
            let is = &after[num];
            let packed = tinker_pdf_filters::brotli_compress(&was.raw, BrotliLevel::Ratio);
            let metadata = was.kind.as_deref() == Some("Metadata");
            if was.filters.is_empty() && !metadata && packed.len() < was.raw.len() {
                assert!(is.brotli(), "{name}, object {num}: {:?}", is.filters);
                assert!(is.raw == packed, "{name}, object {num}: its own coding");
                coded = true;
            } else {
                assert_eq!(is.filters, was.filters, "{name}, object {num}");
                assert!(is.raw == was.raw, "{name}, object {num}: carried through");
            }
        }
        assert_eq!(says_what_it_uses(&name, &bytes, &written), coded);
        assert!(
            coded || !source.converted,
            "{name}: a converted document's pages are long enough to code"
        );
    }
}

/// **Every layout says what it uses.** Object streams, the linearized layout,
/// a password, and compression on four threads, alone and together, each
/// write the same pages and the same declaration; the threads write the
/// serial writer's bytes. The catalog is never inside the object stream,
/// which is coded itself: a reader without the filter reads the declaration.
#[test]
fn every_layout_declares_the_extension_where_a_reader_looks() {
    let encryption = Some(Encryption {
        user_password: "reader".to_string(),
        owner_password: "owner".to_string(),
        permissions: -1,
        entropy: [0x5A; 48],
    });
    let layouts: [(&str, WriteOptions); 6] = [
        ("plain", WriteOptions::default()),
        (
            "in object streams",
            WriteOptions {
                object_streams: true,
                ..WriteOptions::default()
            },
        ),
        (
            "linearized",
            WriteOptions {
                linearize: true,
                ..WriteOptions::default()
            },
        ),
        (
            "encrypted",
            WriteOptions {
                encryption: encryption.clone(),
                ..WriteOptions::default()
            },
        ),
        (
            "encrypted, in object streams, with nothing unreachable",
            WriteOptions {
                encryption: encryption.clone(),
                object_streams: true,
                garbage_collect: true,
                ..WriteOptions::default()
            },
        ),
        (
            "encrypted and linearized",
            WriteOptions {
                encryption,
                linearize: true,
                ..WriteOptions::default()
            },
        ),
    ];
    // The encrypted ones over one document: a key is slow to derive.
    let (clear, _) = layouts.split_at(3);
    for (name, layouts) in [
        ("testdata/form-fields.pdf", clear),
        ("crates/tinker-pdf/tests/epub/pandoc-plates.epub", clear),
        (
            "crates/tinker-pdf/tests/xps/wpf-three-pages.xps",
            &layouts[..],
        ),
    ] {
        let source = Source::open(name);
        for (layout, options) in layouts {
            let options = WriteOptions {
                compress: true,
                coding: StreamCoding::Brotli(BrotliLevel::Fast),
                ..options.clone()
            };
            let (bytes, written) = source.saved(layout, &options);
            let label = format!("{name}, {layout}");
            let uses = says_what_it_uses(&label, &bytes, &written);
            assert!(uses || !source.converted, "{label}: a stream was coded");
            assert_eq!(
                find(&bytes, b"/ExtensionLevel 1").is_some(),
                uses,
                "{label}: the declaration is in the clear"
            );
            assert_eq!(
                find(&bytes, b"/Linearized").is_some(),
                options.linearize,
                "{label}"
            );
            if options.object_streams {
                let (_, container) = streams(&written)
                    .into_iter()
                    .find(|(_, stream)| stream.kind.as_deref() == Some("ObjStm"))
                    .expect("an object stream");
                assert!(container.brotli(), "{label}: it is coded as the rest are");
            }

            let four = WriteOptions {
                parallelism: Parallelism::Threads(4),
                ..options.clone()
            };
            assert!(
                source.doc.editor().save(&four) == bytes,
                "{label}: on four threads"
            );
        }
    }
}

/// Each level writes a document that reads the same, and over this one's
/// streams a slower level writes no more than a faster one.
#[test]
fn every_level_writes_the_same_document() {
    let source = Source::open("crates/tinker-pdf/tests/xps/wpf-three-pages.xps");
    let mut last = usize::MAX;
    for level in BrotliLevel::ALL {
        let label = format!("at {level:?}");
        let (bytes, written) = source.saved(&label, &brotli(level));
        assert!(says_what_it_uses(&label, &bytes, &written));
        assert!(bytes.len() <= last, "{label}: {} bytes", bytes.len());
        last = bytes.len();
    }
}

/// Where `needle` begins in `haystack`.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// **The extension is declared by a document that uses it, whoever coded it,
/// and by no other.** A document already coded has nothing left to code: with
/// Flate it stays the version it was asked for and says nothing. One coded
/// with Brotli says it still after a save that compresses nothing and asks
/// for an earlier version, and says it once.
#[test]
fn a_document_declares_the_extension_as_long_as_it_uses_it() {
    let source = Source::open("crates/tinker-pdf/tests/epub/pandoc-plates.epub");
    let flate = WriteOptions {
        compress: true,
        ..WriteOptions::default()
    };
    let (bytes, packed) = source.saved("coded with Flate", &flate);
    assert!(!says_what_it_uses("coded with Flate", &bytes, &packed));

    // Coding with Brotli a document Flate coded throughout.
    let label = "coded with Flate, then asked for Brotli";
    let again = packed.editor().save(&brotli(BrotliLevel::Ratio));
    let still = authored(label, again.clone());
    assert!(!says_what_it_uses(label, &again, &still));

    // And a document Brotli coded, saved with no coding asked for.
    let (_, coded) = source.saved("coded with Brotli", &brotli(BrotliLevel::Ratio));
    for (how, options) in [
        ("as it is", WriteOptions::default()),
        (
            "in object streams",
            WriteOptions {
                object_streams: true,
                compress: true,
                version: (1, 5),
                ..WriteOptions::default()
            },
        ),
        (
            "linearized",
            WriteOptions {
                linearize: true,
                ..WriteOptions::default()
            },
        ),
        ("with Brotli again", brotli(BrotliLevel::Fast)),
    ] {
        let bytes = coded.editor().save(&options);
        let label = format!("a Brotli document, saved {how}");
        let written = authored(&label, bytes.clone());
        assert!(says_what_it_uses(&label, &bytes, &written));
        assert!(shown(&written) == source.pages, "{label}: its pages");
    }
}

/// An incremental update compresses with Flate whatever coding is named: it
/// appends to a header it cannot raise, and 7.12.3 has the version an
/// extension extends no later than the header's.
#[test]
fn an_update_never_codes_with_brotli() {
    let source = Source::open("crates/tinker-pdf/tests/xps/wpf-three-pages.xps");
    let cos = source.doc.cos();
    let page = tinker_pdf_cos::pages::collect(cos)[0].reference;
    let page = cos.get(page).expect("the page's dictionary");
    let content = page
        .as_dict()
        .and_then(|page| page.get_ref(cos.intern(b"Contents")))
        .expect("the page's content stream");
    let mut editor = source.doc.editor();
    editor.put_stream(
        content,
        StreamData {
            dict: Dict::new(),
            data: b"0 0 m 100 100 l S ".repeat(40),
        },
    );
    let options = WriteOptions {
        mode: WriteMode::Incremental,
        ..brotli(BrotliLevel::Dense)
    };
    let bytes = editor.save(&options);
    let label = "an update asked for Brotli";
    let written = authored(label, bytes.clone());
    assert!(!says_what_it_uses(label, &bytes, &written));
    assert_eq!(streams(&written)[&content.num].filters, ["FlateDecode"]);
    assert!(
        editor.save_update(&options) == bytes[source.bytes.len()..],
        "the update alone is the one the save appends"
    );
}

/// A page of two pictures, whose stored bytes Brotli is one step of: the samples of one
/// are predicted, coded and spelled in hexadecimal, and the other is a JPEG coded once
/// more. Their filters and the filters' parameters are objects of their own.
fn chained() -> Document {
    use tinker_pdf_filters::{
        brotli_compress, jpeg_encode, JpegOptions, JpegSource, JpegSourceColour,
    };
    let samples: Vec<u8> = (0..192u32).map(|at| (at * 37 % 251) as u8).collect();
    let jpeg = JpegSource {
        width: 8,
        height: 8,
        colour: JpegSourceColour::Gray,
        stride: 8,
        data: &samples[..64],
    };
    let jpeg = jpeg_encode(&jpeg, &JpegOptions::default()).expect("a JPEG");
    let mut builder = DocumentBuilder::new();
    let rgb = ImageData::Rgb8 {
        width: 8,
        height: 8,
        data: &samples,
    };
    assert!(builder.add_image(b"Rgb", &rgb) && builder.add_image(b"Jpeg", &ImageData::Jpeg(&jpeg)));
    builder.add_page(16.0, 8.0, |page| {
        page.image(b"Rgb", 0.0, 0.0, 8.0, 8.0);
        page.image(b"Jpeg", 8.0, 0.0, 8.0, 8.0);
    });
    let doc = authored("two pictures", builder.finish());

    let cos = doc.cos();
    let mut editor = doc.editor();
    for (num, stored) in streams(&doc) {
        if stored.kind.as_deref() != Some("XObject") {
            continue;
        }
        let name = |text: &str| Object::Name(cos.intern(text.as_bytes()));
        let (filters, parameters, raw) = if stored.filters == ["DCTDecode"] {
            let filters = vec![name("BrotliDecode"), name("DCTDecode")];
            (filters, vec![("ColorTransform", 0)], stored.raw)
        } else {
            // Each row after the one above it, as the PNG predictor `Up` has it (7.4.4.4).
            let above = [&[0; 24][..], &samples].concat();
            let rows = samples
                .chunks(24)
                .zip(above.chunks(24))
                .flat_map(|(row, above)| {
                    let less = row
                        .iter()
                        .zip(above)
                        .map(|(byte, above)| byte.wrapping_sub(*above));
                    std::iter::once(2).chain(less).collect::<Vec<u8>>()
                });
            let filters = vec![name("ASCIIHexDecode"), name("BrotliDecode")];
            let parameters = vec![("Predictor", 12), ("Colors", 3), ("Columns", 8)];
            (filters, parameters, rows.collect())
        };
        let mut data = brotli_compress(&raw, BrotliLevel::Ratio);
        if stored.filters != ["DCTDecode"] {
            let spelled: String = data.iter().map(|byte| format!("{byte:02x}")).collect();
            data = (spelled + ">").into_bytes();
        }
        let mut own = Dict::new();
        for (key, value) in parameters {
            own.insert(cos.intern(key.as_bytes()), Object::Int(value));
        }
        let mut add = |object: Object| {
            let at = editor.allocate();
            editor.put(at, object);
            Object::Ref(at)
        };
        let own = add(Object::Dict(own));
        let parameters = add(Object::Array(vec![Object::Null, own]));
        let filters = add(Object::Array(filters));
        let at = ObjRef::new(num, 0);
        let image = cos.get(at).expect("the picture");
        let mut dict = Dict::new();
        for (key, value) in image.as_stream().expect("a stream").dict.iter() {
            if ![&b"Length"[..], b"Filter"].contains(&&*cos.name_bytes(*key).expect("a key")) {
                dict.insert(*key, value.clone());
            }
        }
        dict.insert(cos.intern(b"Filter"), filters);
        dict.insert(cos.intern(b"DecodeParms"), parameters);
        editor.put_stream(at, StreamData { dict, data });
    }
    let coded = authored(
        "two pictures, chained",
        editor.save(&WriteOptions::default()),
    );
    assert!(shown(&coded) == shown(&doc), "the same pictures");
    coded
}

/// **A page brought into an update leaves the extension behind** (7.12.3): the document
/// it comes from declares it, and the one it goes to cannot, so its streams are coded
/// with Flate there, with whatever stood after Brotli in a chain as it was. A document
/// that declares the extension already takes them as they are.
#[test]
fn a_page_brought_into_an_update_is_coded_as_its_document_can_say() {
    let book = Source::open("crates/tinker-pdf/tests/epub/pandoc-plates.epub");
    let (_, coded) = book.saved("coded with Brotli", &brotli(BrotliLevel::Ratio));
    let plain = Source::open("crates/tinker-pdf/tests/xps/wpf-three-pages.xps");
    let update = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    let brought = |from: &Document, into: &Document, label: &str| {
        let mut editor = into.editor();
        editor.import_page(from.cos(), 0, 0).expect("the page");
        let bytes = editor.save(&update);
        let written = authored(label, bytes.clone());
        let pages = shown(&written);
        assert!(pages[0] == shown(from)[0], "{label}: the page it took");
        assert!(pages[1..] == shown(into), "{label}: the pages it had");
        (says_what_it_uses(label, &bytes, &written), written)
    };
    assert!(!brought(&coded, &plain.doc, "a coded page, brought").0);
    assert!(brought(&coded, &coded, "a coded page, twice").0);

    let (uses, written) = brought(&chained(), &plain.doc, "chained pictures, brought");
    assert!(!uses);
    let cos = written.cos();
    let mut found = Vec::new();
    let after = plain.doc.cos().max_object_number() + 1;
    for (num, stored) in streams(&written).split_off(&after) {
        if stored.kind.as_deref() == Some("XObject") {
            let image = cos.get(ObjRef::new(num, 0)).expect("the picture");
            let dict = &image.as_stream().expect("a stream").dict;
            let parameters = dict.get(cos.intern(b"DecodeParms"));
            let shape = parameters.map(|all| all.as_array().map(<[Object]>::len));
            found.push((stored.filters.join(" "), shape));
        }
    }
    found.sort();
    let jpeg = ("FlateDecode DCTDecode".to_string(), Some(Some(2)));
    assert_eq!(found, [("FlateDecode".to_string(), None), jpeg]);
}

// ---- what it saves --------------------------------------------------------

/// The table [`brotli_savings`] writes, committed beside this file: ruling 16
/// puts a measured figure in data, and `docs/features/writing.md` points here.
const SAVINGS: &str = include_str!("brotli_savings.tsv");

/// The table's header: a document, how many of its streams come with no
/// filter, and what those hold, in bytes, in the clear and as a save writes
/// them with each coding.
const SAVINGS_HEADER: &str =
    "document\tstreams\tclear\tFlate\tBrotli, Fast\tBrotli, Ratio\tBrotli, Dense";

/// The codings the table prices, in its order.
fn priced() -> impl Iterator<Item = StreamCoding> {
    let brotli = BrotliLevel::ALL.into_iter().map(StreamCoding::Brotli);
    std::iter::once(StreamCoding::Flate).chain(brotli)
}

/// One document's row: its streams with no filter, the metadata stream no
/// save compresses left out, weighed as they come and as a rewrite writes
/// them with each coding. A stream a coding would not shorten is written as it
/// is, and weighs what it weighs.
fn savings_of(name: &str) -> Vec<usize> {
    let source = Source::open(name);
    let unfiltered: Vec<(u32, usize)> = streams(&source.doc)
        .into_iter()
        .filter(|(_, s)| s.filters.is_empty() && s.kind.as_deref() != Some("Metadata"))
        .map(|(num, stream)| (num, stream.raw.len()))
        .collect();
    let mut row = vec![
        unfiltered.len(),
        unfiltered.iter().map(|(_, bytes)| bytes).sum(),
    ];
    for coding in priced() {
        let options = WriteOptions {
            compress: true,
            coding,
            ..WriteOptions::default()
        };
        let written = Document::open(source.doc.editor().save(&options)).expect("it opens");
        let written = streams(&written);
        row.push(
            unfiltered
                .iter()
                .map(|(num, _)| written[num].raw.len())
                .sum(),
        );
    }
    row
}

/// The table's rows, each a document and its figures.
fn savings_table() -> Vec<(&'static str, Vec<usize>)> {
    let mut lines = SAVINGS.lines();
    assert_eq!(lines.next(), Some(SAVINGS_HEADER));
    lines
        .map(|line| {
            let (name, figures) = line.split_once('\t').expect("a document and its figures");
            let figures = figures.split('\t').map(|n| n.parse().expect("a number"));
            (name, figures.collect())
        })
        .collect()
}

/// **The census of what Brotli saves**: every committed document's streams
/// weighed in each coding ([`savings_of`]) and their total, written to
/// `brotli_savings.tsv`, where they are committed. Run it again when a
/// converted document's streams or an encoder's output changes:
///
/// ```text
/// cargo test -p tinker-pdf --test brotli_write -- --ignored brotli_savings --exact
/// ```
#[test]
#[ignore = "the census: writes brotli_savings.tsv, which is committed"]
fn brotli_savings() {
    let mut table = format!("{SAVINGS_HEADER}\n");
    let mut total = Vec::new();
    let mut add = |name: &str, row: &[usize]| {
        let figures: Vec<String> = row.iter().map(usize::to_string).collect();
        println!("brotli-savings {name}: {}", figures.join(", "));
        table.push_str(&format!("{name}\t{}\n", figures.join("\t")));
    };
    for name in committed() {
        let row = savings_of(&name);
        total.resize(row.len(), 0);
        for (total, figure) in total.iter_mut().zip(&row) {
            *total += figure;
        }
        add(&name, &row);
    }
    add("total", &total);
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/brotli_savings.tsv");
    std::fs::write(&path, table).expect("the table is written beside this file");
}

/// The committed table is the census's: a row for each committed document in
/// its order and their total, `testdata/`'s weighed again here. No coding
/// writes a stream larger than it came, and over them all Brotli's streams at
/// its two slower levels are smaller than Flate's.
#[test]
fn the_savings_table_is_the_censuss() {
    let mut rows = savings_table();
    let (name, total) = rows.pop().expect("a total");
    assert_eq!(name, "total");
    let names: Vec<&str> = rows.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, committed());

    let figures = 2 + priced().count();
    let mut sum = vec![0; figures];
    for (name, row) in &rows {
        assert_eq!(row.len(), figures, "{name}");
        assert!(row[2..].iter().all(|coded| *coded <= row[1]), "{name}");
        for (sum, figure) in sum.iter_mut().zip(row) {
            *sum += figure;
        }
        if name.starts_with("testdata/") {
            assert_eq!(*row, savings_of(name), "{name}");
        }
    }
    assert_eq!(sum, total);
    assert!(total[4..].iter().all(|brotli| *brotli < total[2]));
}
