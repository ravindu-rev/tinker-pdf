//! What `Document::open` takes bytes for where they say little of themselves: a
//! bare BMP, whose signature is two letters, and a markup document whose root
//! element stands behind a long prolog (`tinker_pdf::standalone`, "The sniff, and
//! why a PDF always wins it").
//!
//! Three things are held here, over the committed files and over generated ones:
//! each of the two opens, buffered and streamed, as the same document it is said
//! plainly; a file that the PDF parser opens is that PDF, whatever it begins with;
//! and what is no document is refused as before.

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
mod cbz_support;
mod written_support;

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arriving_support::arriving;
use cbz_support::{zip, Damage, ZipFile};
use tinker_pdf::cbz::PageDefect;
use tinker_pdf::standalone::{sniff, MAX_PROLOG_BYTES, SNIFF_WINDOW};
use tinker_pdf::{
    Document, OpenError, OpenOptions, RenderOptions, ShreddedSource, SimpleFontProvider,
    SliceSource, Standalone,
};
use tinker_pdf_cos::{CosDocument, CHUNK_SIZE};
use written_support::synthesised;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The files of `directory` whose names end in `extension`, in order.
fn files(directory: &str, extension: &str) -> Vec<(String, Vec<u8>)> {
    let mut found: Vec<(String, Vec<u8>)> = std::fs::read_dir(root().join(directory))
        .expect("a committed directory")
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| path.extension().is_some_and(|e| e == extension))
        .map(|path| {
            let name = path.file_name().expect("a name").to_string_lossy();
            (name.into_owned(), std::fs::read(&path).expect("its bytes"))
        })
        .collect();
    found.sort();
    assert!(
        !found.is_empty(),
        "{directory} has none, and proves nothing"
    );
    found
}

/// The committed bitmaps, each a third-party encoder's or bmpsuite's.
fn bitmaps() -> Vec<(String, Vec<u8>)> {
    let images = "crates/tinker-pdf-filters/tests/images";
    let mut found = files(&format!("{images}/bmp"), "bmp");
    found.extend(files(&format!("{images}/bmpsuite"), "bmp"));
    found
}

/// The committed PDFs that no password locks.
fn pdfs() -> Vec<(String, Vec<u8>)> {
    let mut found = files("testdata", "pdf");
    found
        .retain(|(name, _)| !matches!(&**name, "encrypted-aes256.pdf" | "permissions-noprint.pdf"));
    found
}

fn streamed(bytes: &[u8]) -> Result<Document, OpenError> {
    let source = ShreddedSource::new(SliceSource::new(bytes.to_vec()));
    Document::open_streaming(Arc::new(source))
}

/// What a reader has of a document: of each page its size, its text and its
/// pixels, drawn with a face where the document embeds none.
type Read = Vec<((f64, f64), String, Vec<u8>)>;

fn read(document: &Document) -> Read {
    let face = std::fs::read(root().join("testdata/formats/colour.ttf")).expect("a face");
    let document = document
        .clone()
        .with_fonts(Arc::new(SimpleFontProvider::new(face)));
    (0..document.page_count())
        .map(|index| {
            let page = document.page(index).expect("a page");
            let bitmap = page.render(&RenderOptions::at_dpi(36.0));
            (page.size(), page.text().plain_text(), bitmap.data)
        })
        .collect()
}

/// `bytes` opened from a buffer and from a source that answers a byte at a time,
/// which have to be one document, converted from something that is no PDF.
#[track_caller]
fn converted(label: &str, bytes: &[u8]) -> Document {
    let document = Document::open(bytes.to_vec()).unwrap_or_else(|e| panic!("{label}: {e:?}"));
    let document = synthesised(label, document);
    let other = streamed(bytes).unwrap_or_else(|e| panic!("{label}, streamed: {e:?}"));
    let is_one = other.cos().bytes() == document.cos().bytes();
    assert!(is_one, "{label}: streamed, it is another document");
    document
}

/// `bytes` refused as no document, whole and streamed.
#[track_caller]
fn refused(label: &str, bytes: &[u8]) {
    let whole = Document::open(bytes.to_vec()).err();
    assert_eq!(whole, Some(OpenError::NotAPdf), "{label}");
    assert_eq!(streamed(bytes).err(), whole, "{label}: streamed");
}

// ---- a bare BMP --------------------------------------------------------------

/// **A bare BMP is the comic of its one picture**, as every other bare picture
/// is: each committed bitmap has the page, the pixels and the warnings it has as
/// the one entry of an archive.
#[cfg(feature = "comics")]
#[test]
fn a_bare_bmp_opens_as_the_one_page_of_a_comic() {
    let bitmaps = bitmaps();
    assert!(bitmaps.len() >= 30, "only {} bitmaps", bitmaps.len());
    for (name, bytes) in bitmaps {
        let bare = converted(&name, &bytes);
        assert_eq!(bare.page_count(), 1, "{name}");
        let comic = Document::open(zip(&[ZipFile::stored(&name, &bytes)], Damage::None))
            .expect("the archive opens");
        assert_eq!(read(&bare), read(&comic), "{name}");
        let report = |document: &Document| {
            let report = document.archive().expect("a report").clone();
            let defects: Vec<_> = report.pages().iter().map(|page| page.defect).collect();
            (defects, report.warnings().len())
        };
        let (defects, warnings) = report(&bare);
        assert_eq!((defects.clone(), warnings), report(&comic), "{name}");
        assert_eq!(defects, [None], "{name}: a placeholder proves nothing");
    }
}

/// **A bitmap that will not decode is a page saying so**, and a text that begins
/// with its two letters is no document.
#[cfg(feature = "images")]
#[test]
fn a_bitmap_that_does_not_read_is_a_placeholder_and_a_text_is_refused() {
    let whole = files("crates/tinker-pdf-filters/tests/images/bmp", "bmp")
        .remove(0)
        .1;
    // `biBitCount` 64: scRGB, which the decoder refuses by name.
    let mut scrgb = whole.clone();
    scrgb[28] = 64;
    let document = converted("an scRGB bitmap", &scrgb);
    let report = document.archive().expect("a report");
    assert_eq!(report.pages()[0].defect, Some(PageDefect::Undecodable));

    for text in [
        "BM",
        "BMW reports a record year, and so on",
        "BM a two-byte signature, and thirty letters past it that no bitmap has",
        "BM\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
    ] {
        refused(text, text.as_bytes());
    }
    refused("cut before its depth", &whole[..29]);
    refused("the letters and zeros", &[b"BM", &[0; 100][..]].concat());
}

// ---- a root past the window --------------------------------------------------

const SVG: &str = concat!(
    r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">"##,
    r##"<rect x="0" y="0" width="100" height="100" fill="#ff0000"/>"##,
    r##"<text x="110" y="60" font-size="20">Hello</text></svg>"##
);

const XHTML: &str = concat!(
    r##"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>A title</title>"##,
    r##"<style>h1 { color: #0000ff }</style></head><body><h1>A heading</h1>"##,
    r##"<p>and a paragraph after it</p></body></html>"##
);

const SOUP: &str = "<HTML><title>Soup</title><p>one<p>two<br><b>three";

const FB2: &str = concat!(
    r##"<FictionBook xmlns="http://www.gribuser.ru/xml/fictionbook/2.0"><description>"##,
    r##"<title-info><book-title>A book</book-title></title-info></description><body>"##,
    r##"<section><title><p>One</p></title><p>Its text</p></section></body></FictionBook>"##
);

/// A licence of so many bytes, more or less, as the lines of a comment have it.
fn licence(bytes: usize) -> String {
    let line = "  Permission is hereby granted, free of charge, to any person (see below)\n";
    line.repeat(bytes.div_ceil(line.len()))
}

/// What stands before a root, by name: one of each construct a prolog has, short
/// and past the window.
fn prologs(long: bool) -> Vec<(&'static str, String)> {
    let size = if long { SNIFF_WINDOW + 700 } else { 60 };
    let entities: String = (0..size / 40)
        .map(|n| format!("<!ENTITY ns_{n} \"http://ns.example.com/{n}/>\">\n"))
        .collect();
    vec![
        ("a licence", format!("<!--\n{}-->\n", licence(size))),
        (
            "a declaration and a licence",
            format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!--{}-->",
                licence(size)
            ),
        ),
        ("blank lines", "\r\n".repeat(size / 2)),
        (
            "a processing instruction",
            format!("<?generator {}?>", "x".repeat(size)),
        ),
        (
            "a list of entities",
            format!("<!DOCTYPE svg [\n{entities}]>\n"),
        ),
        (
            "comments",
            "<!-- one of many -->\n".repeat(size.div_ceil(21)),
        ),
    ]
}

/// **A document whose root stands past the first 4 096 bytes is the document it
/// is with a short prolog**: the same pages, text and pixels, for an SVG, a
/// well-formed XHTML file, tag soup and an FB2, behind each construct a prolog
/// has.
///
/// An internal subset, which the XML reader refuses by name, makes a page that
/// says so of the one and of the other. HTML has none (WHATWG HTML §13.2.5's DOCTYPE
/// states), and reads what follows its first `>` as text, so that a longer one is
/// another page.
#[cfg(all(feature = "fb2", feature = "svg"))]
#[test]
fn a_root_past_the_window_opens_as_it_does_inside_it() {
    for (what, kind, markup) in [
        ("an SVG", Standalone::Svg, SVG),
        ("an XHTML file", Standalone::Html, XHTML),
        ("tag soup", Standalone::Html, SOUP),
        ("an FB2", Standalone::Fb2, FB2),
    ] {
        for ((prolog, short), (_, long)) in prologs(false).into_iter().zip(prologs(true)) {
            let label = format!("{what} behind {prolog}");
            if kind == Standalone::Html && prolog == "a list of entities" {
                continue;
            }
            let near = format!("{short}{markup}");
            let far = format!("{long}{markup}");
            assert!(near.len() - markup.len() < SNIFF_WINDOW / 2, "{label}");
            assert!(far.len() - markup.len() > SNIFF_WINDOW, "{label}");
            assert_eq!(sniff(far.as_bytes()), Some(kind), "{label}");
            let near = converted(&label, near.as_bytes());
            let far = converted(&label, far.as_bytes());
            assert_eq!(read(&far), read(&near), "{label}");
            assert_eq!(
                far.archive().expect("a report").warnings(),
                near.archive().expect("a report").warnings(),
                "{label}"
            );
            let is_one = far.cos().bytes() == near.cos().bytes();
            assert!(is_one, "{label}: written otherwise");
        }
    }
    // And they are the documents they are, not two blank ones alike.
    let far = format!("<!--{}-->{SVG}", licence(SNIFF_WINDOW));
    let pages = read(&converted("an SVG", far.as_bytes()));
    assert_eq!(pages.len(), 1);
    assert_eq!((pages[0].0, pages[0].1.trim()), ((150.0, 75.0), "Hello"));
    assert!(pages[0].2.chunks_exact(4).any(|p| p[..3] == [255, 0, 0]));
}

/// The walk goes over UTF-16 as it goes over UTF-8, in both byte orders, marked
/// or not, and past the window too.
#[cfg(feature = "html")]
#[test]
fn a_root_past_the_window_is_found_in_utf_16() {
    let text = format!("<!--{}-->{XHTML}", licence(SNIFF_WINDOW));
    let near = converted("in UTF-8", XHTML.as_bytes());
    for (mark, big_endian) in [(true, false), (true, true), (false, false), (false, true)] {
        let mark = if mark { "\u{FEFF}" } else { "" };
        let bytes: Vec<u8> = [mark, &text]
            .concat()
            .encode_utf16()
            .flat_map(|unit| match big_endian {
                true => unit.to_be_bytes(),
                false => unit.to_le_bytes(),
            })
            .collect();
        let label = format!("marked {}, big-endian {big_endian}", !mark.is_empty());
        assert_eq!(sniff(&bytes), Some(Standalone::Html), "{label}");
        assert_eq!(read(&converted(&label, &bytes)), read(&near), "{label}");
    }
}

/// An FB2 packed alone in a ZIP is told by the bytes in it, a long prolog or not.
#[cfg(feature = "fb2")]
#[test]
fn a_zipped_fb2_with_a_long_prolog_is_the_book() {
    let far = format!("<!--{}-->{FB2}", licence(SNIFF_WINDOW));
    let packed = zip(&[ZipFile::deflated("b.fb2", far.as_bytes())], Damage::None);
    let book = converted("zipped", &packed);
    assert_eq!(read(&book), read(&converted("loose", FB2.as_bytes())));
}

/// **The walk ends at its cap**: a root whose name, and the byte after it, end
/// with the last byte of [`MAX_PROLOG_BYTES`] is told, and one a byte further on
/// is no document.
#[cfg(feature = "svg")]
#[test]
fn a_root_past_the_cap_is_no_document() {
    let behind = |bytes: usize| {
        let open = "<!--";
        let shut = "--><svg ";
        let fill = bytes - open.len() - shut.len();
        let body = r##"xmlns="http://www.w3.org/2000/svg" width="40" height="20"/>"##;
        [open, &"-".repeat(fill), shut, body].concat()
    };
    let at = behind(MAX_PROLOG_BYTES);
    assert_eq!(sniff(at.as_bytes()), Some(Standalone::Svg));
    let document = synthesised(
        "at the cap",
        Document::open(at.into_bytes()).expect("opens"),
    );
    assert_eq!(document.page(0).expect("a page").size(), (30.0, 15.0));

    let past = behind(MAX_PROLOG_BYTES + 1);
    assert_eq!(sniff(past.as_bytes()), None);
    let refusal = Document::open(past.into_bytes()).err();
    assert_eq!(refusal, Some(OpenError::NotAPdf));
}

// ---- a PDF stays the PDF it is -----------------------------------------------

/// What a file may begin with that says it is something else, none of it with a
/// PDF header in it: `(what, bytes)`.
fn beginnings() -> Vec<(String, Vec<u8>)> {
    let mut all = Vec::new();
    for (name, bytes) in bitmaps().into_iter().step_by(7) {
        all.push((format!("the bitmap {name}"), bytes));
    }
    for (what, prolog) in prologs(true) {
        for markup in [SVG, SOUP, FB2] {
            all.push((what.to_owned(), format!("{prolog}{markup}").into_bytes()));
        }
    }
    all
}

/// `document` is what the parser makes of `bytes`, fact for fact, and nothing was
/// converted.
#[track_caller]
fn is_the_pdf(label: &str, document: &Document, parsed: &CosDocument) {
    assert!(document.archive().is_none(), "{label}: converted");
    let cos = document.cos();
    assert_eq!(cos.ladder_level(), parsed.ladder_level(), "{label}");
    assert_eq!(cos.trailer(), parsed.trailer(), "{label}");
    let entries = |cos: &CosDocument| cos.xref().iter().collect::<Vec<_>>();
    assert_eq!(entries(cos), entries(parsed), "{label}");
    assert!(cos.bytes() == parsed.bytes(), "{label}: other bytes");
}

/// **A file with a PDF header in its first 4 096 bytes is a PDF, whatever else it
/// is**, over every committed PDF: behind a bitmap's header and behind the
/// beginning of a prolog that a root follows, the parser reads it as before.
#[cfg(feature = "svg")]
#[test]
fn a_pdf_header_in_the_window_wins() {
    let bitmap = &bitmaps()[0].1[..30];
    for (name, pdf) in pdfs() {
        for (what, before) in [
            ("a bitmap's header", bitmap.to_vec()),
            (
                "a root",
                b"<svg xmlns=\"http://www.w3.org/2000/svg\">".to_vec(),
            ),
            (
                "a comment",
                b"<!-- never closed, or not before the PDF is".to_vec(),
            ),
            (
                "a comment and a root",
                format!("<!--{}--><html>", licence(3_000)).into_bytes(),
            ),
        ] {
            let label = format!("{name} behind {what}");
            let bytes = [&before[..], &pdf, b"--><svg/>"].concat();
            assert_eq!(sniff(&bytes), None, "{label}");
            let parsed = CosDocument::open(bytes.clone()).expect("the parser reads it");
            let document = Document::open(bytes.clone()).expect("it opens");
            is_the_pdf(&label, &document, &parsed);
            assert!(document.page_count() > 0, "{label}: no page of it");
            let other = streamed(&bytes).expect("it opens streamed");
            assert!(other.archive().is_none(), "{label}: streamed");
            assert_eq!(other.page_count(), document.page_count(), "{label}");
        }
    }

    // A header and no PDF after it is no document, as it was.
    let nothing = [bitmap, b"%PDF-1.7 and not one object"].concat();
    refused("a bitmap that has a header in it", &nothing);
    let nothing = format!("<!-- %PDF-1.7 {}--><svg/>", licence(SNIFF_WINDOW));
    refused("a comment that has a header in it", nothing.as_bytes());
}

/// **A PDF whose header is out of the parser's reach, which it opens by the
/// objects in the file, is that PDF still**, although what it begins with is a
/// whole bitmap or a whole markup document behind a long prolog.
#[cfg(all(feature = "fb2", feature = "svg"))]
#[test]
fn a_pdf_the_parser_opens_without_its_header_stays_that_pdf() {
    let mut opened = 0;
    for (name, pdf) in pdfs() {
        for (what, before) in beginnings() {
            let label = format!("{name} behind {what}");
            // Past the window, so that the header is not found; and past the
            // walk's end, so that the root is.
            let mut bytes = before;
            bytes.resize(bytes.len().max(SNIFF_WINDOW), b' ');
            bytes.push(b'\n');
            bytes.extend_from_slice(&pdf);
            let parsed = CosDocument::open(bytes.clone()).expect("its objects are found");
            let document = Document::open(bytes.clone()).expect("it opens");
            is_the_pdf(&label, &document, &parsed);
            assert_eq!(
                document.warnings().len(),
                parsed.warnings().len(),
                "{label}"
            );
            opened += document.page_count();
            let other = streamed(&bytes).expect("it opens streamed");
            assert!(other.archive().is_none(), "{label}: streamed");
            assert_eq!(other.page_count(), document.page_count(), "{label}");
        }
    }
    assert!(opened > 0, "no page of any of them was reached");
}

// ---- what is no document -----------------------------------------------------

/// xorshift64: the same cases on every machine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

/// **What is no document is refused, as before**: texts and bytes made at random,
/// those that begin as a bitmap or a prolog does among them.
#[test]
fn what_is_no_document_is_refused() {
    let mut rng = Rng(0x5117_FF1D_0B5E_55ED);
    let words = [
        "BM", "BMW", "<", "a", "table", "svg", "html", "of", "\n", "\t", "&amp;", "1", "0", "obj",
        "€", "end", "--", ">", "?", "!",
    ];
    let starts: [&[u8]; 9] = [
        b"",
        b"BM",
        b"BM\x36\x0c\0\0\0\0\0\0\x36\0\0\0",
        b"<!-- ",
        b"<?xml ",
        b"<!DOCTYPE svg [",
        b"<books>",
        b"\xEF\xBB\xBF",
        b"\xFF\xFE",
    ];
    for case in 0..600 {
        let mut bytes = starts[rng.below(starts.len())].to_vec();
        let length = rng.below(3 * SNIFF_WINDOW);
        if case % 2 == 0 {
            while bytes.len() < length {
                bytes.extend_from_slice(words[rng.below(words.len())].as_bytes());
                bytes.push(b' ');
            }
        } else {
            bytes.extend((0..length).map(|_| rng.next() as u8));
        }
        // A header or a root that chance wrote is not what this is about.
        let is_told = sniff(&bytes).is_some() || CosDocument::open(bytes.clone()).is_ok();
        if bytes.is_empty() || is_told {
            continue;
        }
        refused(&format!("case {case}"), &bytes);
    }
}

// ---- a file that is still arriving -------------------------------------------

/// **A file that has not all come says which part it lacks**, and opens once it
/// has: a bitmap and a document with a long prolog are read whole.
#[cfg(all(feature = "html", feature = "images"))]
#[test]
fn a_file_still_arriving_says_what_it_lacks() {
    let bitmap = bitmaps()
        .into_iter()
        .map(|(_, bytes)| bytes)
        .find(|bytes| bytes.len() as u64 > CHUNK_SIZE)
        .expect("a bitmap of more than a chunk");
    let markup = format!("<!--{}-->{XHTML}", licence(2 * SNIFF_WINDOW)).into_bytes();
    for (label, bytes) in [("a bitmap", bitmap), ("a page", markup)] {
        let whole = Document::open(bytes.clone()).expect("it opens");
        for part in 0..(bytes.len() as u64).div_ceil(CHUNK_SIZE) {
            let lacks: Range<u64> = part * CHUNK_SIZE..(part + 1) * CHUNK_SIZE;
            let source = arriving(&bytes, lacks.clone());
            let open = || Document::open_streaming_with(source.clone(), &OpenOptions::default());
            match open() {
                Err(OpenError::SourceUnavailable(miss)) => {
                    assert!(lacks.contains(&miss.needed.start), "{label}: {miss}");
                }
                other => panic!("{label} without part {part}: {:?}", other.err()),
            }
            source.come();
            let document = open().expect("it has all come");
            assert!(document.cos().bytes() == whole.cos().bytes(), "{label}");
        }
    }
}
