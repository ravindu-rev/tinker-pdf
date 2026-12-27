//! A page's device trace (`docs/features/rendering.md`, "The device trace") over the
//! documents of `testdata/`: read back through this repository's XML reader, it is
//! the calls that the page's own command stream was written from.
//!
//! `trace_out/tests.rs` holds the trace to a display list's calls themselves, field
//! for field. A command stream is what a caller of the facade has of them, and leaves
//! out four things that a drawing of it does without: whether a state is under a soft
//! mask, a mask's `/TR` as a function beside its table, how many bytes a code was and
//! whether its font is bold. So both are read through the stream's codec here.

mod trace_support;

use std::io::Write as _;
use std::path::{Path, PathBuf};

use tinker_pdf::{CommandStream, Document, Page, TraceOptions, TraceWriter};
use tinker_pdf_content::commands::{decode_events, encode_events, Budgets, EventReader, Meter};
use tinker_pdf_content::Event;
use trace_support::{calls, read};

/// The PDF files under `directory`, at any depth, in order.
fn files(directory: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(directory).expect("the fixtures");
    let mut paths: Vec<PathBuf> = entries
        .map(|entry| entry.expect("an entry").path())
        .collect();
    paths.sort();
    let mut files = Vec::new();
    for path in paths {
        if path.is_dir() {
            files.extend(self::files(&path));
        } else if path.extension().is_some_and(|extension| extension == "pdf") {
            files.push(path);
        }
    }
    files
}

/// A fixture, open, by the password `testdata/README.md` gives where it has one.
fn opened(path: &Path) -> Document {
    let bytes = std::fs::read(path).expect("a fixture");
    let document = Document::open(bytes).expect("it opens");
    let password = match path.file_name().and_then(|name| name.to_str()) {
        Some("encrypted-aes256.pdf") => "open-sesame",
        Some("permissions-noprint.pdf") => "user",
        _ => return document,
    };
    document.authenticate(password).expect("its password");
    document
}

/// The calls a page's command stream has, its content's and then its annotations'.
fn recorded(page: &Page) -> Vec<Event> {
    let stream = CommandStream::parse(&page.command_stream()).expect("a stream reads back");
    let mut reader = EventReader::new(stream.version().1);
    let mut meter = Meter::new(Budgets::DEFAULT);
    let mut events = Vec::new();
    for record in stream.records() {
        let read = reader.read(record, &mut events, &mut meter);
        read.expect("a record that the stream was read with");
    }
    events
}

/// **The trace re-parsed equals the recorded events**, for every page of `testdata/`,
/// whether it is made from the page's list or from its content.
#[test]
fn a_trace_re_parsed_is_the_recorded_calls() {
    let testdata = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
    let options = TraceOptions::default();
    let (mut pages, mut told) = (0, 0);
    for path in files(&testdata) {
        let document = opened(&path);
        let mut whole = TraceWriter::new(options.clone(), Vec::new());
        for index in 0..document.page_count() {
            let page = document.page(index).expect("a page");
            let what = format!("{}, page {}", path.display(), index + 1);
            let trace = page.trace(&options);
            assert_eq!(page.display_list().trace(&options), trace, "{what}");
            let traced: Vec<Event> = calls(&read(&trace).children[0])
                .into_iter()
                .map(|(_, event)| event)
                .collect();
            let carried = decode_events(&encode_events(&traced), &Budgets::DEFAULT);
            let (carried, recorded) = (carried.expect("they nest"), recorded(&page));
            assert_eq!(carried.len(), recorded.len(), "{what}");
            for (at, (traced, recorded)) in carried.iter().zip(&recorded).enumerate() {
                assert_eq!(traced, recorded, "{what}, call {at}");
            }
            whole.page(&page).expect("memory takes it");
            (pages, told) = (pages + 1, told + traced.len());
        }
        // Its pages one after another are one document.
        let mut out = whole.finish().expect("memory takes it");
        out.flush().expect("memory takes it");
        let whole = read(core::str::from_utf8(&out).expect("text"));
        assert_eq!(whole.children.len(), document.page_count() as usize);
    }
    assert!(pages > 8 && told > 1_000, "{pages} pages, {told} calls");
}
