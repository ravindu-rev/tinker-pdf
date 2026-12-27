//! A format the engine does not read, made into documents by the host
//! (`tinker_pdf::DocumentHandler`).
//!
//! What is held: a test handler's format opens, buffered, streamed and out of a
//! gzip file, as exactly the document its builder makes; a handler is asked last,
//! for what nothing else opens and for nothing that anything does; the first of
//! several that answers is the one; and with none that does, a refusal is the
//! refusal it was.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod arriving_support;
mod written_support;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use arriving_support::arriving;
use tinker_pdf::standalone::SNIFF_WINDOW;
use tinker_pdf::{
    ArchiveRefusal, ByteSource, Document, DocumentBuilder, DocumentHandler, OpenError, OpenOptions,
    ShreddedSource, SliceSource,
};
use tinker_pdf_cos::CHUNK_SIZE;
use tinker_pdf_filters::{crc32, deflate};
use written_support::authored;

/// The test's own format: `NOTICE`, and after it a line for each page, which is
/// what the page says.
struct Notices;

const MAGIC: &[u8] = b"NOTICE\n";

/// The document a file of the format is, as the test makes one by itself.
fn notices(bytes: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(bytes.strip_prefix(MAGIC)?).ok()?;
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F", b"Helvetica");
    for line in text.lines().filter(|line| !line.starts_with('#')) {
        builder.add_page(300.0, 200.0, |page| {
            page.text(b"F", 18.0, 36.0, 120.0, line);
        });
    }
    Some(builder.finish())
}

impl DocumentHandler for Notices {
    fn recognises(&self, head: &[u8]) -> bool {
        head.starts_with(MAGIC)
    }

    fn document(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        notices(bytes)
    }
}

/// A handler that says of every file that it may be its own, makes a document of
/// none, and remembers what it was asked.
#[derive(Default)]
struct Asked {
    heads: Mutex<Vec<Vec<u8>>>,
    files: Mutex<Vec<Vec<u8>>>,
}

impl DocumentHandler for Asked {
    fn recognises(&self, head: &[u8]) -> bool {
        self.heads.lock().expect("the heads").push(head.to_vec());
        true
    }

    fn document(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        self.files.lock().expect("the files").push(bytes.to_vec());
        None
    }
}

impl Asked {
    fn files(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut *self.files.lock().expect("the files"))
    }

    fn heads(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut *self.heads.lock().expect("the heads"))
    }
}

fn with(handler: Arc<dyn DocumentHandler>) -> OpenOptions {
    OpenOptions::default().with_handler(handler)
}

fn streamed(bytes: &[u8], options: &OpenOptions) -> Result<Document, OpenError> {
    let source: Arc<dyn ByteSource> =
        Arc::new(ShreddedSource::new(SliceSource::new(bytes.to_vec())));
    Document::open_streaming_with(source, options)
}

/// `data` as a gzip file (RFC 1952 2.3).
fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
    out.extend_from_slice(&deflate(data));
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// **A host's format opens as the document its builder makes**, the same bytes:
/// from a buffer, from a source that answers a byte at a time, and out of a gzip
/// file.
#[test]
fn a_test_handlers_format_opens() {
    let file = b"NOTICE\nThe lift is out of order.\n# not for the wall\nBack on Monday.\n";
    let options = with(Arc::new(Notices));
    let made = notices(file).expect("a file of the format");
    authored("the notices", &made);
    let wrapped = gzip(file);
    for (how, opened, gzips) in [
        ("whole", Document::open_with(file.as_slice(), &options), 0),
        ("streamed", streamed(file, &options), 0),
        (
            "in a gzip file",
            Document::open_with(&wrapped[..], &options),
            1,
        ),
        ("in one, streamed", streamed(&wrapped, &options), 1),
    ] {
        let document = opened.unwrap_or_else(|e| panic!("{how}: {e:?}"));
        assert!(document.cos().bytes() == &made[..], "{how}: other bytes");
        assert_eq!(document.handled_by(), Some(0), "{how}");
        assert_eq!(document.gzip_layers(), gzips, "{how}");
        assert!(document.archive().is_none(), "{how}: nothing was converted");
        let said: Vec<String> = (0..document.page_count())
            .map(|page| document.page(page).expect("a page").text().plain_text())
            .map(|text| text.trim().to_owned())
            .collect();
        assert_eq!(
            said,
            ["The lift is out of order.", "Back on Monday."],
            "{how}"
        );
    }
    // Without the handler it is no document.
    let refusal = Document::open(file.as_slice()).err();
    assert_eq!(refusal, Some(OpenError::NotAPdf));
}

/// A function is a handler too, asked of every file that nothing opens.
#[test]
fn a_function_is_a_handler() {
    let options = with(Arc::new(|bytes: &[u8]| notices(bytes)));
    let document = Document::open_with(b"NOTICE\none\n".as_slice(), &options).expect("it opens");
    assert_eq!(document.page_count(), 1);
    let refusal = Document::open_with(b"something else".as_slice(), &options).err();
    assert_eq!(refusal, Some(OpenError::NotAPdf));
}

/// **What a handler answers with is opened as a PDF and as nothing else**: the file it
/// was asked of again, a file of its own format, a picture and no bytes at all are
/// each no PDF, and no handler is asked of them.
#[test]
fn an_answer_that_is_no_pdf_is_refused() {
    let picture = std::fs::read(root().join("testdata/formats/picture.png"));
    let answers = [
        b"something else".to_vec(),
        b"NOTICE\none\n".to_vec(),
        picture.expect("the committed picture"),
        Vec::new(),
    ];
    for answer in answers {
        let count = Arc::new(Mutex::new(0));
        let asked = Arc::clone(&count);
        let options = with(Arc::new(move |_: &[u8]| {
            *asked.lock().expect("the count") += 1;
            Some(answer.clone())
        }));
        let refusal = Document::open_with(b"something else".as_slice(), &options).err();
        assert_eq!(refusal, Some(OpenError::NotAPdf));
        assert_eq!(*count.lock().expect("the count"), 1, "asked once");
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every committed file of the directories the tests' documents are in.
fn committed() -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    for directory in [
        "testdata",
        "testdata/formats",
        "crates/tinker-pdf/tests/cbz",
        "crates/tinker-pdf/tests/epub",
        "crates/tinker-pdf/tests/xps",
    ] {
        for entry in std::fs::read_dir(root().join(directory)).expect(directory) {
            let path = entry.expect("an entry").path();
            if path.is_file() {
                let bytes = std::fs::read(&path).expect("its bytes");
                found.push((path.display().to_string(), bytes));
            }
        }
    }
    found.sort();
    found
}

/// **A handler is asked for what nothing else opens, and for that alone**: over
/// every committed file, whole and cut short, one that claims them all is handed no
/// file which opens, and each that does not; and what opens is what opens without
/// it, and what is refused is refused as it is.
#[test]
fn a_handler_is_asked_last_and_for_nothing_that_opens() {
    let asked = Arc::new(Asked::default());
    let options = with(Arc::clone(&asked) as Arc<dyn DocumentHandler>);
    let (mut opened, mut refused) = (0, 0);
    for (name, bytes) in committed() {
        for keep in [bytes.len(), bytes.len() / 2, 40.min(bytes.len())] {
            let bytes = &bytes[..keep];
            let label = format!("{name}, {keep} bytes of it");
            let plain = Document::open(bytes);
            let handled = Document::open_with(bytes, &options);
            let files = asked.files();
            match (plain, handled) {
                (Ok(plain), Ok(handled)) => {
                    assert!(files.is_empty(), "{label}: asked for what opens");
                    assert!(plain.cos().bytes() == handled.cos().bytes(), "{label}");
                    assert_eq!(handled.handled_by(), None, "{label}");
                    opened += 1;
                }
                (plain, handled) => {
                    assert_eq!(files, [bytes], "{label}: asked once, with all of it");
                    assert_eq!(handled.err(), plain.err(), "{label}");
                    refused += 1;
                }
            }
            for head in asked.heads() {
                let first = &bytes[..keep.min(SNIFF_WINDOW)];
                assert!(head == first, "{label}: another head");
            }
        }
    }
    // The PDFs open in every build, and the files of the parts that this one has.
    let least = if cfg!(feature = "full") { 100 } else { 5 };
    assert!(
        opened > least && refused > 30,
        "{opened} opened, {refused} refused"
    );
}

/// **A container this build knows and cannot open is a host's to open**: a RAR 4,
/// and a ZIP with no picture in it, as an office document is.
#[cfg(feature = "comics")]
#[test]
fn a_container_that_is_refused_is_handed_over() {
    // A local header, a name and no data, and the directory that lists it.
    let mut zip =
        b"PK\x03\x04\x0a\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x05\0\0\0a.xml".to_vec();
    let at = zip.len() as u32;
    zip.extend_from_slice(b"PK\x01\x02\x0a\0\x0a\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0");
    zip.extend_from_slice(b"\x05\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0a.xml");
    let size = zip.len() as u32 - at;
    zip.extend_from_slice(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    zip.extend_from_slice(&size.to_le_bytes());
    zip.extend_from_slice(&at.to_le_bytes());
    zip.extend_from_slice(&[0, 0]);
    let one_page = |bytes: &[u8]| {
        let mut builder = DocumentBuilder::new();
        builder.add_page(bytes.len() as f64, 100.0, |_| {});
        Some(builder.finish())
    };
    let options = with(Arc::new(one_page));
    for (what, bytes, why) in [
        (
            "a RAR 4",
            b"Rar!\x1a\x07\0 and the rest of it".to_vec(),
            ArchiveRefusal::NotAZip,
        ),
        ("a ZIP of no picture", zip, ArchiveRefusal::NoImages),
    ] {
        let refusal = Document::open(bytes.clone()).err();
        assert_eq!(refusal, Some(OpenError::UnsupportedArchive(why)), "{what}");
        for opened in [
            Document::open_with(bytes.clone(), &options),
            streamed(&bytes, &options),
        ] {
            let document = opened.unwrap_or_else(|e| panic!("{what}: {e:?}"));
            authored(what, document.cos().bytes());
            assert_eq!(document.handled_by(), Some(0), "{what}");
            let size = document.page(0).expect("a page").size();
            assert_eq!(size, (bytes.len() as f64, 100.0), "{what}");
        }
    }
}

/// **The first handler that makes a document is the one**: those before it that do
/// not know the file by its first bytes are not handed the rest, and one that finds
/// it is none of its own after all passes it on.
#[test]
fn handlers_are_asked_in_order() {
    struct Never(Arc<Asked>);
    impl DocumentHandler for Never {
        fn recognises(&self, _: &[u8]) -> bool {
            false
        }
        fn document(&self, bytes: &[u8]) -> Option<Vec<u8>> {
            self.0.document(bytes)
        }
    }
    let (never, passes) = (Arc::new(Asked::default()), Arc::new(Asked::default()));
    let options = OpenOptions::default()
        .with_handler(Arc::new(Never(Arc::clone(&never))))
        .with_handler(Arc::clone(&passes) as Arc<dyn DocumentHandler>)
        .with_handler(Arc::new(Notices))
        .with_handler(Arc::clone(&never) as Arc<dyn DocumentHandler>);
    assert_eq!(options.handlers.len(), 4);
    let file = b"NOTICE\none\n";
    let document = Document::open_with(file.as_slice(), &options).expect("it opens");
    assert_eq!(document.handled_by(), Some(2));
    assert_eq!(passes.files(), [file.to_vec()]);
    assert!(never.files().is_empty(), "asked though it knows none of it");
    // A revision of it is that one's still.
    let revision = document.at_revision(1).expect("the file as it was made");
    assert_eq!(revision.handled_by(), Some(2));
}

/// **A file that has not all come says which part it lacks**: a file that a handler
/// knows by its beginning is read whole, and one that none does is read as any other
/// is, and asked of nobody.
#[test]
fn a_file_still_arriving_says_what_it_lacks() {
    let mut file = MAGIC.to_vec();
    for line in 0..900 {
        file.extend_from_slice(format!("# line {line} of a comment\n").as_bytes());
    }
    file.extend_from_slice(b"one\n");
    let options = with(Arc::new(Notices));
    for part in 0..(file.len() as u64).div_ceil(CHUNK_SIZE) {
        let lacks = part * CHUNK_SIZE..(part + 1) * CHUNK_SIZE;
        let source = arriving(&file, lacks.clone());
        let open = || Document::open_streaming_with(source.clone(), &options);
        match open() {
            Err(OpenError::SourceUnavailable(miss)) => {
                assert!(lacks.contains(&miss.needed.start), "{miss}");
            }
            other => panic!("without part {part}: {:?}", other.err()),
        }
        source.come();
        let document = open().expect("it has all come");
        assert_eq!((document.page_count(), document.handled_by()), (1, Some(0)));
    }
    let other = vec![b'x'; 3 * CHUNK_SIZE as usize];
    assert_eq!(streamed(&other, &options).err(), Some(OpenError::NotAPdf));
}
