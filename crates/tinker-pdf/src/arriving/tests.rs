//! What is asked of a container's source and when, and which total its pages pass.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

use super::*;
use crate::cbz::ArchiveTotal;
use crate::xps;
use crate::Typography;
use tinker_pdf_zip::write::{EntryOptions, Writer};

#[path = "../../tests/epub_support/typeface.rs"]
#[allow(
    dead_code,
    reason = "shared with integration tests, which use more of it"
)]
#[allow(clippy::duplicate_mod)]
mod typeface;

/// A source that has the first `has` bytes of a file, gives them a few at a time, and takes
/// down what it was asked for.
struct Coming {
    bytes: Vec<u8>,
    has: Mutex<u64>,
    asked: Mutex<Vec<Range<u64>>>,
}

impl Coming {
    fn new(length: u32, has: u64) -> Arc<Coming> {
        Arc::new(Coming {
            bytes: (0..length).map(|at| (at * 7 % 251) as u8).collect(),
            has: Mutex::new(has),
            asked: Mutex::default(),
        })
    }

    /// What was asked for since the last time, from where to where.
    fn asked(&self) -> Vec<(u64, u64)> {
        let asked = std::mem::take(&mut *lock(&self.asked));
        asked
            .into_iter()
            .map(|range| (range.start, range.end))
            .collect()
    }
}

impl ByteSource for Coming {
    fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
        lock(&self.asked).push(range.clone());
        if range.end > *lock(&self.has) {
            return Err(SourceMiss::at(range));
        }
        let end = range.end.min(range.start + 11);
        Ok(Arc::from(&self.bytes[range.start as usize..end as usize]))
    }
}

/// **Each byte is asked for once**, whatever ranges are read in whatever order, and each of
/// those is what the file has there.
#[test]
fn each_byte_is_asked_for_once() {
    let source = Coming::new(300, 300);
    let fetched = Fetched::new(source.clone(), &source.bytes[..20]);
    let mut state = 5u64;
    let mut place = || {
        state = state * 1_103_515_245 % 2_147_483_647;
        state % 301
    };
    let mut ranges: Vec<Range<u64>> = (0..60)
        .map(|_| {
            // Short ones, so that there is something between what has come for a while.
            let (start, length) = (place(), place() % 30);
            start..(start + length).min(300)
        })
        .collect();
    ranges.push(0..300);
    let mut had = vec![false; 300];
    had[..20].fill(true);
    for range in ranges {
        let expected = &source.bytes[range.start as usize..range.end as usize];
        let read = fetched.read(range.clone());
        assert_eq!(read.as_deref(), Some(expected), "{range:?}");
        // The source gives eleven bytes at a time, and is asked for the rest again.
        let mut asked = source.asked();
        asked.dedup_by_key(|(_, end)| *end);
        for at in asked.into_iter().flat_map(|(start, end)| start..end) {
            assert!(range.contains(&at) && !had[at as usize], "{at}: {range:?}");
            had[at as usize] = true;
        }
    }
    assert!(had.iter().all(|had| *had));
}

/// **What did not come is asked for again**, before anything is made, and nothing that was
/// made meanwhile is handed out.
#[test]
fn what_did_not_come_is_asked_for_first() {
    let source = Coming::new(100, 30);
    let fetched = Fetched::new(source.clone(), &source.bytes[..10]);
    let awaited = Mutex::default();
    let made = std::cell::Cell::new(0);
    let sum = || {
        made.set(made.get() + 1);
        let parts = [5..15, 40..50, 70..80].map(|range| fetched.read(range));
        parts.iter().flatten().map(|part| part.len()).sum::<usize>()
    };
    let missed = |range| Err(SourceMiss::at(range));
    assert_eq!(fetched.attempt_once_here(&awaited, sum), missed(40..50));
    assert_eq!(
        (made.get(), source.asked()),
        (1, vec![(10, 15), (40, 50), (70, 80)])
    );
    *lock(&source.has) = 60;
    // One of the two is there now, so that there is no use in making anything.
    assert_eq!(fetched.attempt_once_here(&awaited, sum), missed(70..80));
    assert_eq!((made.get(), source.asked()), (1, vec![(40, 50), (70, 80)]));
    *lock(&source.has) = 100;
    assert_eq!(fetched.attempt_once_here(&awaited, sum), Ok(30));
    assert_eq!((made.get(), source.asked()), (2, vec![(70, 80)]));
    assert_eq!(fetched.attempt_once_here(&awaited, sum), Ok(30));
    assert_eq!(source.asked(), []);
}

/// What an attempt is told of itself: whether it is short of something, and not whether
/// another before it was.
#[test]
fn an_attempt_knows_when_it_is_short_of_something() {
    let source = Coming::new(100, 50);
    let fetched = Fetched::new(source.clone(), &[]);
    let made = fetched.attempt(|is_short| {
        let before = is_short();
        let within = fetched.attempt(|_| fetched.read(80..90)).is_err();
        let inner = fetched.attempt(|is_short| is_short()).ok();
        (before, within, inner, is_short())
    });
    let short = made.expect_err("it is short of something");
    assert!(short.ranges.into_iter().flatten().eq(80..90));
    let made = fetched.attempt(|is_short| (fetched.read(20..30).is_some(), is_short()));
    assert_eq!(made.ok(), Some((true, false)));
}

fn archive(files: &[(&str, &[u8])]) -> ZipArchive<'static> {
    let mut zip = Writer::new(Vec::new());
    for (name, data) in files {
        let added = zip.add(name, data, &EntryOptions::DEFLATED);
        added.expect("an entry");
    }
    let bytes = zip.finish().expect("an archive");
    cbz::open_archive(bytes, &ZipLimits::DEFAULT).expect("an archive")
}

/// The least number that is enough.
fn least(is_enough: impl Fn(usize) -> bool) -> usize {
    let (mut below, mut enough) = (0, 1 << 20);
    assert!(!is_enough(below) && is_enough(enough));
    while enough - below > 1 {
        let middle = below + (enough - below) / 2;
        match is_enough(middle) {
            true => enough = middle,
            false => below = middle,
        }
    }
    enough
}

/// An XPS document of two pages, each with a triangle, `words`, and glyphs of `faces` faces of
/// which the package has one.
#[cfg(feature = "xps")]
fn a_fixed_document(words: &str, faces: usize) -> ZipArchive<'static> {
    const TYPES: &str = concat!(
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
        r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
        r#"<Default Extension="fdseq" ContentType="application/vnd.ms-package.xps-fixeddocumentsequence+xml"/>"#,
        r#"<Default Extension="fdoc" ContentType="application/vnd.ms-package.xps-fixeddocument+xml"/>"#,
        r#"<Default Extension="fpage" ContentType="application/vnd.ms-package.xps-fixedpage+xml"/>"#,
        r#"<Default Extension="ttf" ContentType="application/vnd.ms-opentype"/></Types>"#
    );
    const ROOT: &str = concat!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        r#"<Relationship Type="http://schemas.microsoft.com/xps/2005/06/fixedrepresentation" "#,
        r#"Target="/all.fdseq" Id="R0"/></Relationships>"#
    );
    const XPS: &str = r#"xmlns="http://schemas.microsoft.com/xps/2005/06""#;
    let sequence = format!(
        r#"<FixedDocumentSequence {XPS}><DocumentReference Source="/one.fdoc"/></FixedDocumentSequence>"#
    );
    let document = format!(
        r#"<FixedDocument {XPS}><PageContent Source="/1.fpage"/><PageContent Source="/2.fpage"/></FixedDocument>"#
    );
    let page = |faces: usize| {
        let glyphs = |at: usize| {
            format!(
                concat!(
                    r##"<Glyphs OriginX="9" OriginY="90" FontRenderingEmSize="9" "##,
                    r##"FontUri="/{}.ttf" Fill="#000000" UnicodeString="{}"/>"##
                ),
                at, words
            )
        };
        let glyphs: String = (0..faces).map(glyphs).collect();
        format!(
            r##"<FixedPage {XPS} Width="99" Height="99"><Path Data="M 0,0 L 9,0 9,9 Z" Fill="#FF0000"/>{glyphs}</FixedPage>"##
        )
    };
    let face = typeface::covering("Words", "abcdefghij ");
    archive(&[
        ("[Content_Types].xml", TYPES.as_bytes()),
        ("_rels/.rels", ROOT.as_bytes()),
        ("all.fdseq", sequence.as_bytes()),
        ("one.fdoc", document.as_bytes()),
        ("1.fpage", page(1).as_bytes()),
        ("2.fpage", page(faces).as_bytes()),
        ("0.ttf", &face),
    ])
}

/// **The total that the pages of a fixed document pass together is named**, whichever it is,
/// and each of them has a document by itself.
#[cfg(feature = "xps")]
#[test]
fn each_total_that_a_fixed_document_passes_is_named() {
    type Of = fn(usize) -> xps::Limits;
    let totals: [(ArchiveTotal, Of); 4] = [
        (ArchiveTotal::Elements, |max_elements| xps::Limits {
            max_elements,
            ..xps::Limits::DEFAULT
        }),
        (ArchiveTotal::Segments, |max_segments| xps::Limits {
            max_segments,
            ..xps::Limits::DEFAULT
        }),
        (ArchiveTotal::Glyphs, |max_glyphs| xps::Limits {
            max_glyphs,
            ..xps::Limits::DEFAULT
        }),
        (ArchiveTotal::Bytes, |max_synthesised| xps::Limits {
            max_synthesised,
            ..xps::Limits::DEFAULT
        }),
    ];
    let package = a_fixed_document(&"abcdefghij ".repeat(400), 1);
    let refusal = |limits: &xps::Limits| xps::routed(package.clone(), limits).err();
    for (total, limits) in totals {
        let limits = limits(least(|most| refusal(&limits(most)).is_none()) - 1);
        assert_eq!(refusal(&limits), Some(Refused::Past(total)), "{total:?}");
        assert!(matches!(
            xps::route(package.clone(), &limits),
            xps::Routing::Refused(ArchiveRefusal::TooLarge)
        ));
        let pages = FixedPages::of(package.clone(), &limits).ok().flatten();
        let pages = pages.expect("a fixed document");
        for nth in 0..2 {
            let page = pages.part(&package, nth, &limits, &|| false);
            assert!(
                page.is_ok_and(|(_, report)| report.pages().len() == 1),
                "{total:?}"
            );
        }
    }

    // A page that names more faces than a package may have parts has none, and the other has.
    let limits = xps::Limits {
        max_parts: 7,
        ..xps::Limits::DEFAULT
    };
    let package = a_fixed_document("a", 8);
    let refused = Some(Refused::Past(ArchiveTotal::Parts));
    assert_eq!(xps::routed(package.clone(), &limits).err(), refused);
    let pages = FixedPages::of(package.clone(), &limits).ok().flatten();
    let pages = pages.expect("a fixed document");
    let refusal = |nth| pages.part(&package, nth, &limits, &|| false).err();
    assert_eq!([refusal(0), refusal(1)], [None, refused]);
}

/// The same of a book, whose first chapter has a document by itself.
#[cfg(feature = "epub")]
#[test]
fn the_total_that_a_book_passes_is_named() {
    let container = concat!(
        r#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">"#,
        r#"<rootfiles><rootfile full-path="book.opf" "#,
        r#"media-type="application/oebps-package+xml"/></rootfiles></container>"#
    );
    let package = concat!(
        r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="i">"#,
        r#"<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="i">1"#,
        r#"</dc:identifier><dc:title>Two</dc:title><dc:language>en</dc:language></metadata>"#,
        r#"<manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/>"#,
        r#"<item id="b" href="b.xhtml" media-type="application/xhtml+xml"/></manifest>"#,
        r#"<spine><itemref idref="a"/><itemref idref="b"/></spine></package>"#
    );
    let lines = r#"<p style="background: #abc">A line of it.</p>"#.repeat(200);
    let chapter = format!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>T</title></head><body>{lines}</body></html>"#
    );
    let book = archive(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", container.as_bytes()),
        ("book.opf", package.as_bytes()),
        ("a.xhtml", chapter.as_bytes()),
        ("b.xhtml", chapter.as_bytes()),
    ]);
    let layout = epub::BookLayout::default();
    let limits = |max_synthesised| epub::Limits {
        max_synthesised,
        ..epub::Limits::DEFAULT
    };
    let plain = Typography::default();
    let refusal =
        |limits: &epub::Limits| epub::routed(book.clone(), limits, &layout, plain, None).err();
    let limits = limits(least(|most| refusal(&limits(most)).is_none()) - 1);
    assert_eq!(refusal(&limits), Some(Refused::Past(ArchiveTotal::Bytes)));
    let mut opened = Ocf::open(book.clone(), &limits);
    let package = epub::package_of(&mut opened, &limits).expect("a package");
    let first = epub::synthesise_first(&mut opened, &package, &limits, &layout, plain);
    assert!(first.is_ok_and(|first| first.is_some()));
}
