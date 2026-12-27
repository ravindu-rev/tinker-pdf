//! What a build does not have, it says by name (`docs/architecture.md`, *What a build leaves
//! out*): in whatever build these tests are made, a file of each format opens where the part
//! that opens it is there, and is refused by the name of its feature where it is not.

mod written_support;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tinker_pdf::standalone::SNIFF_WINDOW;
use tinker_pdf::{BuildFeature, CountingSource, Document, OpenError, OpenOptions, SliceSource};
use tinker_pdf_filters::crc32;
use written_support::synthesised;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A committed file of each format that a part opens, and the part.
fn files() -> Vec<(&'static str, Vec<u8>, BuildFeature)> {
    [
        ("testdata/formats/book.epub", BuildFeature::Epub),
        ("testdata/formats/comic.cbz", BuildFeature::Comics),
        ("testdata/formats/pages.xps", BuildFeature::Xps),
        ("testdata/formats/picture.png", BuildFeature::Images),
        (
            "crates/tinker-pdf-filters/tests/images/bmp/pillow-rgb-13x7.bmp",
            BuildFeature::Images,
        ),
        (
            "crates/tinker-pdf/tests/cbz/7z-tar.cbt",
            BuildFeature::Comics,
        ),
        (
            "crates/tinker-pdf/tests/cbz/7z-lzma2.cb7",
            BuildFeature::Comics,
        ),
        (
            "crates/tinker-pdf/tests/cbz/winrar-rar5.cbr",
            BuildFeature::Comics,
        ),
        (
            "crates/tinker-pdf/tests/xps/xpsom-image-and-text.oxps",
            BuildFeature::Xps,
        ),
    ]
    .map(|(name, part)| {
        let bytes = std::fs::read(root().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        (name, bytes, part)
    })
    .into()
}

/// `data` as a gzip file of stored blocks (RFC 1952, RFC 1951 3.2.4).
fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
    let mut chunks = data.chunks(65_535).peekable();
    while let Some(chunk) = chunks.next() {
        out.push(u8::from(chunks.peek().is_none()));
        let len = chunk.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// **A file of a part that is there opens, and one of a part that is left out is refused by
/// the name of its feature**: from its bytes, by its ranges, and out of a gzip file.
#[test]
fn a_file_of_a_part_that_is_left_out_is_refused_by_the_name_of_its_feature() {
    for (name, bytes, part) in files() {
        let source = Arc::new(SliceSource::new(bytes.clone()));
        for (how, opened) in [
            ("from its bytes", Document::open(bytes.clone())),
            ("by its ranges", Document::open_streaming(source)),
            ("out of a gzip file", Document::open(gzip(&bytes))),
        ] {
            match opened {
                Ok(document) => {
                    assert!(part.is_on(), "{name} opens {how} without `{part}`");
                    assert!(document.page_count() > 0, "{name}, {how}");
                    if how == "from its bytes" {
                        synthesised(name, document);
                    }
                }
                Err(error) => {
                    assert!(!part.is_on(), "{name}, {how}: {error}");
                    assert_eq!(error, OpenError::NotInThisBuild(part), "{name}, {how}");
                    let said = error.to_string();
                    assert!(said.contains(&format!("the feature `{part}`")), "{said}");
                }
            }
        }
    }
}

/// **A host's handler is asked for a file whose part is left out**, as for any that nothing
/// opens, and for none whose part is there; one that has no answer leaves the refusal as it is.
#[test]
fn a_handler_is_asked_for_what_is_left_out() {
    for (name, bytes, part) in files() {
        let count = Arc::new(Mutex::new(0));
        let asked = Arc::clone(&count);
        let handler = move |_: &[u8]| -> Option<Vec<u8>> {
            *asked.lock().expect("the count") += 1;
            None
        };
        let options = OpenOptions::default().with_handler(Arc::new(handler));
        let source = Arc::new(SliceSource::new(bytes.clone()));
        let refusals = [
            Document::open_with(bytes, &options).err(),
            Document::open_streaming_with(source, &options).err(),
        ];
        let left_out = (!part.is_on()).then_some(OpenError::NotInThisBuild(part));
        assert_eq!(refusals, [left_out.clone(), left_out], "{name}");
        let times = if part.is_on() { 0 } else { 2 };
        assert_eq!(*count.lock().expect("the count"), times, "{name}");
    }
}

/// **What the beginning of a file says is asked before all of it is fetched**: an archive that
/// is no ZIP is refused, where its part is left out, by as much of it as tells what it is.
#[test]
fn a_file_of_a_part_that_is_left_out_is_not_fetched_whole() {
    let mut tar = vec![0; 3 << 20];
    tar[257..262].copy_from_slice(b"ustar");
    let source = Arc::new(CountingSource::new(SliceSource::new(tar)));
    let refused = Document::open_streaming(source.clone()).err();
    let left_out = Some(OpenError::NotInThisBuild(BuildFeature::Comics));
    assert_eq!(refused == left_out, !BuildFeature::Comics.is_on());
    let is_whole = source.bytes_read() > 4 * SNIFF_WINDOW as u64;
    assert_eq!(is_whole, BuildFeature::Comics.is_on());
}
