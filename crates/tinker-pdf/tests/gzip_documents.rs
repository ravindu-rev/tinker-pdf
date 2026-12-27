//! A document in a gzip file (RFC 1952), opened as what is in it.
//!
//! What a gzip file wraps is told by its own bytes, so the claim held here is an
//! equality over every committed file: a copy of it, deflated by this repository's
//! own deflater, opens as the original does, or is refused as the original is. The
//! rest is what a damaged wrapping is, what is in it in the clear, how much one
//! open unwraps, and a file that is still arriving.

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
use std::sync::Arc;

use arriving_support::arriving;
use tinker_pdf::{
    Document, GzipError, GzipRefusal, OpenError, OpenOptions, ShreddedSource, SliceSource,
    MAX_GZIP_NESTING,
};
use tinker_pdf_cos::{CosDocument, CHUNK_SIZE};
use tinker_pdf_filters::{crc32, deflate_at, DeflateLevel};
use written_support::synthesised;

/// A member of a gzip file: `deflated` under the least header there is, with the
/// check and the size of `data` (RFC 1952 2.3).
fn member_of(data: &[u8], deflated: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
    out.extend_from_slice(deflated);
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// `data` as a gzip file of one member.
fn gzip(data: &[u8]) -> Vec<u8> {
    member_of(data, &deflate_at(data, DeflateLevel::Ratio))
}

/// The same, with nothing deflated: RFC 1951 3.2.4's stored blocks, as a compressor
/// writes what it can make no shorter, and all of the file in the clear.
fn stored(data: &[u8]) -> Vec<u8> {
    let mut blocks = Vec::new();
    let mut chunks = data.chunks(65_535).peekable();
    while let Some(chunk) = chunks.next() {
        blocks.push(u8::from(chunks.peek().is_none()));
        let len = chunk.len() as u16;
        blocks.extend_from_slice(&len.to_le_bytes());
        blocks.extend_from_slice(&(!len).to_le_bytes());
        blocks.extend_from_slice(chunk);
    }
    member_of(data, &blocks)
}

/// `data` in three members, the first with every field a header may have, and the
/// second of nothing.
fn in_members(data: &[u8]) -> Vec<u8> {
    let (first, last) = data.split_at(data.len() / 3);
    let mut out = vec![0x1f, 0x8b, 8, 0x1f, 0x25, 0x7d, 0x93, 0x65, 2, 3];
    out.extend_from_slice(b"\x06\0AB\x02\0xy");
    out.extend_from_slice(b"a report.pdf\0and what somebody says of it\0");
    let check = crc32(&out) as u16;
    out.extend_from_slice(&check.to_le_bytes());
    out.extend_from_slice(&gzip(first)[10..]);
    out.extend_from_slice(&gzip(b""));
    out.extend_from_slice(&member_of(last, &deflate_at(last, DeflateLevel::Fast)));
    out
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every committed file of the directories the documents of the tests are in, by
/// its path from the root: the PDFs, one of each format, the comics, the books, the
/// fixed documents and the pictures, and what lies among them that is none.
fn committed() -> Vec<(String, Vec<u8>)> {
    let images = "crates/tinker-pdf-filters/tests/images";
    let mut found = Vec::new();
    for directory in [
        "testdata",
        "testdata/formats",
        "testdata/versions",
        "crates/tinker-pdf/tests/cbz",
        "crates/tinker-pdf/tests/epub",
        "crates/tinker-pdf/tests/xps",
        &format!("{images}/bmp"),
        &format!("{images}/bmpsuite"),
        &format!("{images}/gif"),
        &format!("{images}/tiff"),
        &format!("{images}/webp"),
    ] {
        let before = found.len();
        for entry in std::fs::read_dir(root().join(directory)).expect(directory) {
            let path = entry.expect("an entry").path();
            if path.is_file() {
                let name = path.file_name().expect("a name").to_string_lossy();
                let bytes = std::fs::read(&path).expect("its bytes");
                found.push((format!("{directory}/{name}"), bytes));
            }
        }
        assert!(found.len() > before, "{directory} is empty");
    }
    found.sort();
    found
}

/// All that a document says of itself, as one string beside the PDF's own bytes.
fn says(document: &Document) -> (String, Vec<u8>) {
    let report = document.archive().map(|report| format!("{report:?}"));
    let said = format!(
        "{:?} {:?} {:?} {report:?}",
        document.ladder_level(),
        document.page_count(),
        document.warnings(),
    );
    (said, document.cos().bytes().to_vec())
}

/// Two answers of an open, which have to be one.
#[track_caller]
fn is_one(label: &str, one: Result<Document, OpenError>, other: Result<Document, OpenError>) {
    match (&one, &other) {
        (Ok(one), Ok(other)) => {
            let ((one, one_bytes), (other, other_bytes)) = (says(one), says(other));
            assert_eq!(one, other, "{label}");
            assert!(one_bytes == other_bytes, "{label}: another PDF");
        }
        _ => assert_eq!(one.err(), other.err(), "{label}"),
    }
}

fn streamed(bytes: &[u8]) -> Result<Document, OpenError> {
    let source = ShreddedSource::new(SliceSource::new(bytes.to_vec()));
    Document::open_streaming(Arc::new(source))
}

/// **A gzipped copy of every committed file opens as the original**, the same PDF
/// and the same report byte for byte, and is refused as it is where that is no
/// document: deflated, stored, in members, and from a source.
#[test]
fn a_gzipped_copy_of_every_committed_file_opens_as_the_original() {
    let (mut documents, mut refused) = (0, 0);
    for (name, bytes) in committed() {
        let open = || Document::open(bytes.clone());
        match open() {
            Ok(document) => {
                assert_eq!(document.gzip_layers(), 0, "{name}");
                if document.archive().is_some() {
                    synthesised(&name, document);
                }
                documents += 1;
            }
            Err(_) => refused += 1,
        }
        for (how, wrapped) in [
            ("deflated", gzip(&bytes)),
            ("stored", stored(&bytes)),
            ("in members", in_members(&bytes)),
        ] {
            let label = format!("{name}, {how}");
            let opened = Document::open(wrapped.clone());
            if let Ok(opened) = &opened {
                assert_eq!(opened.gzip_layers(), 1, "{label}");
            }
            is_one(&label, opened, open());
            is_one(&format!("{label}, streamed"), streamed(&wrapped), open());
        }
    }
    let least = if cfg!(feature = "full") { 100 } else { 5 };
    assert!(documents >= least, "only {documents} documents");
    assert!(refused >= 10, "only {refused} files that are none");
}

/// A Markdown file, which only its caller can name, is read out of its wrapping by
/// that name; and one that does not read is refused, where its bytes read as text
/// would be a page of nothing.
#[cfg(feature = "markdown")]
#[test]
fn a_gzipped_markdown_file_is_read_as_markdown() {
    let notes = std::fs::read(root().join("testdata/formats/notes.md")).expect("the notes");
    let options = OpenOptions::default();
    let open = |bytes: Vec<u8>| Document::open_markdown(bytes, &options);
    synthesised("the notes", open(notes.clone()).expect("they open"));
    is_one("notes.md.gz", open(gzip(&notes)), open(notes.clone()));
    is_one("twice", open(gzip(&stored(&notes))), open(notes.clone()));

    let mut damaged = gzip(&notes);
    let last = damaged.len() - 8;
    damaged[last] ^= 1;
    assert!(matches!(
        open(damaged).err(),
        Some(OpenError::Gzip(GzipRefusal::Unreadable(
            GzipError::Crc { .. }
        )))
    ));
}

/// **What does not read is refused by what is wrong with it**, a checksum that is
/// not its data's first of all.
#[test]
fn a_damaged_gzip_file_is_a_typed_error() {
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"/>"#;
    let whole = gzip(svg);
    let at_the_end = |back: usize, change: u8| {
        let mut bytes = whole.clone();
        let at = bytes.len() - back;
        bytes[at] ^= change;
        bytes
    };
    let cut = |keep: usize| whole[..keep].to_vec();
    let (check, len) = (crc32(svg), svg.len() as u32);
    let cases = [
        (
            "a checksum of other data",
            at_the_end(8, 1),
            GzipError::Crc {
                stated: check ^ 1,
                computed: check,
            },
        ),
        (
            "a size it has not",
            at_the_end(4, 2),
            GzipError::Size {
                stated: len ^ 2,
                computed: len,
            },
        ),
        (
            "cut in its trailer",
            cut(whole.len() - 1),
            GzipError::TruncatedTrailer,
        ),
        (
            "cut in its data",
            cut(whole.len() - 12),
            GzipError::TruncatedData,
        ),
        ("cut in its header", cut(9), GzipError::NotGzip),
        (
            "a field RFC 1952 has none for",
            [&whole[..3], &[0x80], &whole[4..]].concat(),
            GzipError::ReservedFlags(0x80),
        ),
        (
            "data that is no deflate",
            [&whole[..10], &[0x07], &whole[11..]].concat(),
            GzipError::CorruptData,
        ),
        (
            "bytes after it that begin no member",
            [&whole[..], b"\0\0"].concat(),
            GzipError::TrailingBytes { at: whole.len() },
        ),
    ];
    for (what, bytes, why) in cases {
        let refusal = OpenError::Gzip(GzipRefusal::Unreadable(why));
        assert_eq!(Document::open(bytes.clone()).err(), Some(refusal), "{what}");
        let streamed = streamed(&bytes).err();
        assert_eq!(
            streamed,
            Some(OpenError::Gzip(GzipRefusal::Unreadable(why)))
        );
    }
    // Two bytes are how anything may begin: without the one method there is, a file
    // that begins so is as unknown as it was.
    for bytes in [b"\x1f\x8b".as_slice(), b"\x1f\x8b\x07 and more after it"] {
        assert_eq!(Document::open(bytes).err(), Some(OpenError::NotAPdf));
    }
    // What is in it is what is refused, where the wrapping is whole.
    for (inner, why) in [
        (b"".as_slice(), OpenError::Empty),
        (b"a text, and no document", OpenError::NotAPdf),
    ] {
        assert_eq!(Document::open(gzip(inner)).err(), Some(why));
    }
}

/// **A PDF that lies in a damaged wrapping in the clear opens as it did**: a
/// compressor stores what it cannot shorten, so the parser reads such a file as a
/// PDF with junk in front of it, and what is wrong with the wrapping takes nothing
/// of that away. One that is deflated is not there to be read.
#[test]
fn a_pdf_stored_in_a_damaged_wrapping_opens_as_the_parser_reads_it() {
    let pdfs = committed()
        .into_iter()
        .filter(|(name, _)| name.starts_with("testdata/") && name.ends_with(".pdf"));
    let mut read = 0;
    for (name, pdf) in pdfs {
        for back in [8, 4] {
            let damaged = |mut bytes: Vec<u8>| {
                let at = bytes.len() - back;
                bytes[at] ^= 0x10;
                bytes
            };
            let bytes = damaged(stored(&pdf));
            let document = Document::open(bytes.clone()).expect("it opens as it did");
            let parsed = CosDocument::open(bytes).expect("the parser reads it");
            assert_eq!(document.gzip_layers(), 0, "{name}: nothing was unwrapped");
            assert_eq!(document.ladder_level(), parsed.ladder_level(), "{name}");
            assert_eq!(document.cos().trailer(), parsed.trailer(), "{name}");
            assert!(document.cos().bytes() == parsed.bytes(), "{name}");
            read += document.page_count();

            let refusal = Document::open(damaged(gzip(&pdf))).err();
            assert!(
                matches!(refusal, Some(OpenError::Gzip(GzipRefusal::Unreadable(_)))),
                "{name}, deflated: {refusal:?}"
            );
        }
    }
    assert!(read > 10, "only {read} pages");
}

/// **What lies in the clear is read only where it is a document**, and where what
/// the file wraps is none: a PDF after a member that wraps nothing, which was
/// always opened by its header, and one in an archive of other things; but not the
/// few objects that a compressor left as they were of a file it did shorten, which
/// would open as a document of no page.
#[test]
fn what_lies_in_the_clear_is_read_where_it_is_a_document() {
    let pdf = std::fs::read(root().join("testdata/simple-text.pdf")).expect("a PDF");
    let pages = Document::open(pdf.clone()).expect("it opens").page_count();
    let mut header = [0u8; 512];
    header[..5].copy_from_slice(b"a.pdf");
    header[257..263].copy_from_slice(b"ustar\0");
    let tar = [&header[..], &pdf].concat();
    assert!(
        Document::open(tar.clone()).is_err(),
        "an archive of no picture"
    );
    for (what, bytes) in [
        (
            "a PDF after a member",
            [&gzip(b"a note")[..], &pdf].concat(),
        ),
        ("a PDF in an archive", stored(&tar)),
    ] {
        let document = Document::open(bytes.clone()).expect(what);
        assert_eq!(document.gzip_layers(), 0, "{what}");
        assert!(document.archive().is_none(), "{what}");
        assert_eq!(document.page_count(), pages, "{what}");
        assert!(document.cos().bytes() == &bytes[..], "{what}: other bytes");
    }

    let mut few = stored(b"\n4 0 obj\n<< /Length 9 >>\nendobj\n");
    CosDocument::open(few.clone()).expect("the parser finds an object in it");
    assert_eq!(
        Document::open(few.clone())
            .expect("as what is wrapped")
            .page_count(),
        0
    );
    let last = few.len() - 8;
    few[last] ^= 1;
    assert!(matches!(
        Document::open(few).err(),
        Some(OpenError::Gzip(GzipRefusal::Unreadable(
            GzipError::Crc { .. }
        )))
    ));
}

/// **A gzip file in a gzip file is followed for so many and no further.**
#[cfg(feature = "markdown")]
#[test]
fn a_gzip_in_a_gzip_is_followed_to_its_stated_depth() {
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"/>"#;
    let plain = || Document::open(svg.to_vec());
    let mut bytes = svg.to_vec();
    for layer in 1..=MAX_GZIP_NESTING {
        bytes = gzip(&bytes);
        let document = Document::open(bytes.clone()).expect("it opens");
        assert_eq!(document.gzip_layers(), layer);
        let document = synthesised("a drawing", document);
        is_one(&format!("{layer} times"), Ok(document), plain());
    }
    let refusal = Some(OpenError::Gzip(GzipRefusal::TooDeep));
    assert_eq!(Document::open(gzip(&bytes)).err(), refusal);
    assert_eq!(streamed(&gzip(&bytes)).err(), refusal);
    let options = OpenOptions::default();
    let markdown = Document::open_markdown(gzip(&bytes), &options).err();
    assert_eq!(markdown, refusal);
}

/// **Bytes made at random after a gzip's first three are refused**, by name, and
/// open nothing.
#[test]
fn what_begins_as_a_gzip_file_and_is_none_is_refused() {
    let mut state = 0x6A09_E667_F3BC_C908u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..400 {
        let len = (next() % 600) as usize;
        let mut bytes = vec![0x1f, 0x8b, 8, (next() % 32) as u8];
        bytes.extend((0..len).map(|_| next() as u8));
        let refusal = Document::open(bytes.clone()).err();
        assert!(matches!(refusal, Some(OpenError::Gzip(_))), "{refusal:?}");
        assert_eq!(streamed(&bytes).err(), refusal);
    }
}

/// **A file that has not all come says which part it lacks**, and opens once it has:
/// a gzip file says nothing of what it holds before it is whole.
#[cfg(feature = "epub")]
#[test]
fn a_gzip_file_still_arriving_says_what_it_lacks() {
    let book = std::fs::read(root().join("testdata/formats/book.epub")).expect("the book");
    let bytes = [stored(&book), gzip(&vec![b' '; 40_000])].concat();
    let whole = Document::open(bytes.clone()).expect("it opens");
    synthesised("the book", whole.clone());
    for part in 0..(bytes.len() as u64).div_ceil(CHUNK_SIZE) {
        let lacks = part * CHUNK_SIZE..(part + 1) * CHUNK_SIZE;
        let source = arriving(&bytes, lacks.clone());
        let open = || Document::open_streaming_with(source.clone(), &OpenOptions::default());
        match open() {
            Err(OpenError::SourceUnavailable(miss)) => {
                assert!(lacks.contains(&miss.needed.start), "{miss}");
            }
            other => panic!("without part {part}: {:?}", other.err()),
        }
        source.come();
        is_one("it has all come", open(), Ok(whole.clone()));
    }
}
