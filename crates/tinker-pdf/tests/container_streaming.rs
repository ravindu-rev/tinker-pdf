//! Books, fixed documents and comics that are read by ranges
//! (`docs/design/streaming-open.md`, *A container by ranges*): a page is drawn once what it is
//! made of has come, and what is asked for after that is what else is asked.

#[allow(clippy::duplicate_mod)]
mod cbz_support;
mod epub_support;
mod written_support;
mod xps_support;

use std::ops::Range;
use std::sync::{Arc, Mutex};

use cbz_support::{rgb_png, zip, Damage, ZipFile};
use epub_support::book::{chapter, packaged_book};
use epub_support::typeface::covering;
use tinker_pdf::cbz::{self, PageDefect, ZipLimits};
use tinker_pdf::epub::SpineDefect;
use tinker_pdf::{
    ArchiveRefusal, ArchiveTotal, ArchiveWarning, ByteSource, CountingSource, Document,
    InferenceOptions, LineBreaking, MathOptions, OpenError, OpenOptions, Page, RegionRole,
    RenderOptions, ResourceName, SliceSource, SourceMiss, TableSource, Typography,
};
use written_support::synthesised;

type Counted = CountingSource<SliceSource>;

fn counted(bytes: &[u8]) -> Arc<Counted> {
    Arc::new(CountingSource::new(SliceSource::new(bytes.to_vec())))
}

/// Where each entry of an archive lies in it, from its header to the next one's.
fn spans(bytes: &[u8]) -> Vec<(String, Range<u64>)> {
    let archive = cbz::open_archive(bytes, &ZipLimits::DEFAULT).expect("an archive");
    let end = bytes.len() - 22;
    let field = |at: usize| u64::from(u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()));
    let mut starts: Vec<u64> = archive.entries().iter().map(|e| e.header_offset).collect();
    starts.push(field(end + 16));
    let spans = archive.entries().iter().zip(starts.windows(2));
    spans
        .map(|(entry, ends)| (entry.name.clone(), ends[0]..ends[1]))
        .collect()
}

/// What of an entry lies apart from the ends of its archive, which are read to open it: the
/// first kilobyte, which says that it is one, and as much of the end as may hold the record
/// that says where the directory is.
fn between_ends(bytes: &[u8], span: &Range<u64>) -> Range<u64> {
    let end = (bytes.len() as u64).saturating_sub(65_557);
    let start = span.start.max(1_024);
    start..span.end.min(end).max(start)
}

/// The entries that something was asked for of since the counting began, beside the ends of
/// the archive.
fn entries_read(source: &Counted, bytes: &[u8]) -> Vec<String> {
    let is_read = |span: &Range<u64>| {
        let span = between_ends(bytes, span);
        !span.is_empty() && source.touched(&span)
    };
    let spans = spans(bytes).into_iter();
    let read = spans.filter(|(_, span)| is_read(span));
    read.map(|(name, _)| name).collect()
}

/// Those of `names` of which something lies between the ends of the archive.
fn apart(bytes: &[u8], names: &[&str]) -> Vec<String> {
    let is_one = |(name, span): &(String, Range<u64>)| {
        names.contains(&name.as_str()) && !between_ends(bytes, span).is_empty()
    };
    let spans = spans(bytes).into_iter().filter(is_one);
    spans.map(|(name, _)| name).collect()
}

/// Holds a source to having been asked for each byte once at most.
#[track_caller]
fn assert_no_byte_twice(source: &Counted) {
    let mut ranges = source.ranges();
    ranges.sort_by_key(|range| range.start);
    let twice = ranges.windows(2).find(|pair| pair[1].start < pair[0].end);
    assert!(twice.is_none(), "{twice:?}");
}

/// Holds one page to another: as large, with the same text, drawn the same.
#[track_caller]
fn assert_alike(what: &str, page: Option<Page>, other: Option<Page>) {
    let (page, other) = match (page, other) {
        (Some(page), Some(other)) => (page, other),
        (page, other) => {
            assert!(page.is_none() && other.is_none(), "{what}: one is there");
            return;
        }
    };
    assert_eq!(page.index(), other.index(), "{what}");
    assert_eq!(page.media_box(), other.media_box(), "{what}");
    assert_eq!(page.user_unit(), other.user_unit(), "{what}");
    assert_eq!(
        page.text().plain_text(),
        other.text().plain_text(),
        "{what}"
    );
    let drawn = |page: &Page| page.render(&RenderOptions::default());
    let (page, other) = (drawn(&page), drawn(&other));
    assert_eq!(
        (page.width, page.height),
        (other.width, other.height),
        "{what}"
    );
    assert!(page.data == other.data, "{what}");
}

/// Holds a document that has all of its pages to the one that the same bytes open as.
#[track_caller]
fn assert_same(what: &str, streamed: &Document, whole: &Document) {
    assert!(streamed.cos().answers_as_buffered(), "{what}");
    assert!(streamed.cos().bytes() == whole.cos().bytes(), "{what}");
    assert_eq!(streamed.page_count(), whole.page_count(), "{what}");
    let report = |document: &Document| {
        let report = document.archive().expect("a report");
        (report.warnings().to_vec(), report.pages().to_vec())
    };
    assert_eq!(report(streamed), report(whole), "{what}");
}

/// Bytes that no deflater makes smaller, others for each `seed`.
fn noise(seed: u32, length: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(2) | 1;
    let next = |_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 11) as u8
    };
    (0..length).map(next).collect()
}

/// A picture that is as long as its pixels.
fn picture(seed: u32, width: u32, height: u32) -> Vec<u8> {
    rgb_png(width, height, &noise(seed, (width * height * 3) as usize))
}

const XHTML: &str = "application/xhtml+xml";

/// A manifest item, with an `id` that is its `href`.
fn item(href: &str, media_type: &str) -> String {
    format!(r#"<item id="{href}" href="{href}" media-type="{media_type}"/>"#)
}

fn itemrefs(hrefs: &[&str]) -> String {
    let refs = hrefs
        .iter()
        .map(|href| format!(r#"<itemref idref="{href}"/>"#));
    refs.collect()
}

/// Six chapters, each with a picture, one style sheet for them all, a table of contents, and a
/// narration that nothing shows, which is what lies at the end of the file.
fn a_book() -> Vec<u8> {
    let chapters: Vec<Vec<u8>> = (0..6)
        .map(|number| {
            let next = (number + 1) % 6;
            let words = format!("The words of chapter {number}, which go on. ").repeat(90);
            chapter(
                r#"<link rel="stylesheet" href="book.css"/>"#,
                &format!(
                    concat!(
                        r#"<h1 id="h">Chapter {}</h1><p><img src="{}.png"/></p>"#,
                        r#"<p>{}</p><p><a href="{}.xhtml#h">On</a></p>"#
                    ),
                    number, number, words, next
                ),
            )
        })
        .collect();
    let pictures: Vec<Vec<u8>> = (0..6).map(|number| picture(number, 200, 160)).collect();
    let entries: String = (0..6)
        .map(|number| format!(r#"<li><a href="{number}.xhtml">Chapter {number}</a></li>"#))
        .collect();
    let nav = chapter(
        "",
        &format!(r#"<nav epub:type="toc"><ol>{entries}</ol></nav>"#),
    );
    let sheet = b"h1 { background: #135; color: #fff } p { margin: 1em 0; background: #eee }";
    let narration = noise(99, 120_000);
    let mut items = String::from(
        r#"<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#,
    );
    items += &item("book.css", "text/css");
    items += &item("all.mp3", "audio/mpeg");
    let names: Vec<(String, String)> = (0..6)
        .map(|number| (format!("EPUB/{number}.xhtml"), format!("EPUB/{number}.png")))
        .collect();
    let mut files: Vec<(&str, &[u8])> = vec![("EPUB/nav.xhtml", &nav)];
    for (number, (text, image)) in names.iter().enumerate() {
        files.push((text, &chapters[number]));
        files.push((image, &pictures[number]));
        items += &item(&text[5..], XHTML);
        items += &item(&image[5..], "image/png");
    }
    files.push(("EPUB/book.css", sheet));
    files.push(("EPUB/all.mp3", &narration));
    let spine: Vec<&str> = names.iter().map(|(text, _)| &text[5..]).collect();
    packaged_book(&items, &itemrefs(&spine), &files)
}

/// **A streamed book's first page draws after only its parts were fetched**: the directory, the
/// package, and the chapter with its style sheet and its picture. The rest of the chapter is
/// there with it. Anything of the document as a whole takes what is on its other pages, and
/// never what is on none, and it is then the document that all of the bytes open as.
#[test]
fn a_books_first_page_draws_after_fetching_only_its_parts() {
    let bytes = a_book();
    let whole = synthesised("a book", Document::open(bytes.clone()).expect("a book"));
    let source = counted(&bytes);
    let document = Document::open_streaming(source.clone()).expect("a book");
    assert!(document.is_streamed() && !document.whole_file_fetched());
    let mut expected = vec!["mimetype", "META-INF/container.xml", "EPUB/content.opf"];
    assert_eq!(entries_read(&source, &bytes), apart(&bytes, &expected));

    assert_alike("the first page", document.page(0), whole.page(0));
    expected.extend(["EPUB/0.xhtml", "EPUB/0.png", "EPUB/book.css"]);
    assert_eq!(entries_read(&source, &bytes), apart(&bytes, &expected));
    assert!(apart(&bytes, &["EPUB/0.png"]).len() == 1);
    let read = source.bytes_read();
    assert!(read < bytes.len() as u64 / 3, "{read} of {}", bytes.len());

    // The chapter's other pages are there with the first.
    let reads = source.reads();
    let in_chapter = whole.archive().expect("a report").pages();
    let in_chapter = in_chapter.iter().filter(|page| page.name == "EPUB/0.xhtml");
    let in_chapter = in_chapter.count() as u32;
    assert!(in_chapter > 1);
    for index in 1..in_chapter {
        assert_alike(
            "a page of the chapter",
            document.page(index),
            whole.page(index),
        );
    }
    // And so is what a document says before its pages: that it is no encrypted one, and what
    // it is called.
    assert!(!document.is_encrypted() && document.readable().is_ok());
    assert_eq!(document.metadata(), whole.metadata());
    assert_eq!(
        document.metadata().title.as_deref(),
        Some("A Packaged Book")
    );
    assert_eq!(document.language(), whole.language());
    assert_eq!(document.ladder_level(), whole.ladder_level());
    assert!(document.warnings().is_empty());
    assert_eq!(source.reads(), reads);
    assert!(!document.whole_file_fetched());

    let before = document.page(0).expect("a page");
    assert_eq!(document.page_count(), whole.page_count());
    assert!(document.whole_file_fetched());
    let everything = spans(&bytes);
    let everything = everything.iter().map(|(name, _)| name.as_str());
    let shown: Vec<&str> = everything.filter(|name| *name != "EPUB/all.mp3").collect();
    assert_eq!(entries_read(&source, &bytes), apart(&bytes, &shown));
    assert_no_byte_twice(&source);
    assert_same("a book", &document, &whole);
    let last = whole.page_count() - 1;
    for index in [0, in_chapter, last, last + 1] {
        assert_alike(
            "a page of the book",
            document.page(index),
            whole.page(index),
        );
    }

    // A page that was handed out before that still says where it leads to.
    let links =
        |page: &Page| -> Vec<_> { page.links().into_iter().map(|link| link.target).collect() };
    let first = whole.page(in_chapter - 1).expect("a page");
    assert_eq!(links(&before), links(&whole.page(0).expect("a page")));
    assert_eq!(links(&first).len(), 1);
}

/// What a page says that its marks alone do not: by the structure they are in, by the pages
/// around it, and by where it leads to.
fn told(page: &Page) -> Vec<(&'static str, String)> {
    let order = InferenceOptions {
        hide_structure: true,
    };
    vec![
        ("words", format!("{:?}", page.text())),
        ("structure", format!("{:?}", page.structured_text())),
        (
            "tables",
            format!("{:?}", page.tables(TableSource::Inferred)),
        ),
        (
            "formulas",
            format!("{:?}", page.math(&MathOptions::default())),
        ),
        ("links", format!("{:?}", page.links())),
        ("annotations", format!("{:?}", page.annotations())),
        ("order", format!("{:?}", page.inferred_order(&order))),
        ("regions", format!("{:?}", page.regions(&order))),
    ]
}

/// What was said, without the tags of the subsets that fonts are embedded as: the glyphs of
/// the page that a font is embedded for name them (9.6.4), and the document has more pages.
fn untagged(said: &str) -> String {
    let mut out = String::new();
    let mut rest = said;
    while let Some((before, after)) = rest.split_once('+') {
        let name = before.trim_end_matches(|c: char| c.is_ascii_uppercase());
        match before.len() - name.len() {
            6 => out.push_str(name),
            _ => out.extend([before, "+"]),
        }
        rest = after;
    }
    out + rest
}

/// **What a page says of the others is what it says among them**, though it was made without
/// them: a link into another chapter goes there, and a running head is one.
#[test]
fn a_page_by_itself_says_of_the_others_what_it_says_among_them() {
    let (book, fixed) = (a_book(), a_fixed_document());
    for (what, bytes, pages) in [("a book", book, 0..2), ("a fixed document", fixed, 0..5)] {
        let whole = Document::open(bytes.clone()).expect(what);
        for index in pages {
            let document = Document::open_streaming(counted(&bytes)).expect(what);
            let page = document.page(index).expect("a page");
            assert!(!document.whole_file_fetched(), "{what}");
            let among = whole.page(index).expect("a page");
            for ((about, said), (_, expected)) in told(&page).into_iter().zip(told(&among)) {
                let (said, expected) = (untagged(&said), untagged(&expected));
                assert_eq!(said, expected, "the {about} of page {index} of {what}");
            }
            assert!(document.whole_file_fetched(), "{what}");
        }
    }
    let whole = Document::open(a_fixed_document()).expect("a fixed document");
    let regions = whole
        .page(2)
        .expect("a page")
        .regions(&InferenceOptions::default());
    let mut roles = regions.regions.iter().map(|region| region.role);
    assert!(
        roles.any(|role| role == RegionRole::RunningHead),
        "{regions:?}"
    );
}

/// A comic of six pages, what it says of itself, and a file that is no page, which is what lies
/// at the end of the archive.
fn a_comic(damaged: usize) -> Vec<u8> {
    let info = concat!(
        "<ComicInfo><Title>The First Part</Title><Series>Six Pages</Series>",
        "<Writer>Somebody</Writer></ComicInfo>"
    );
    let mut files = vec![ZipFile::deflated("ComicInfo.xml", info.as_bytes())];
    for number in 0..6 {
        let page = picture(number + 1, 150 + number * 10, 200);
        let name = format!("pages/{number}.png");
        let mut file = match number % 2 {
            0 => ZipFile::stored(&name, &page),
            _ => ZipFile::deflated(&name, &page),
        };
        if number as usize == damaged {
            file = file.corrupt();
        }
        files.push(file);
    }
    files.push(ZipFile::deflated("pages/readme.txt", &noise(7, 30_000)));
    files.push(ZipFile::stored("zz/credits.dat", &noise(8, 100_000)));
    zip(&files, Damage::None)
}

/// **A comic's page is its entry**: any page is drawn from that and from the beginnings of the
/// entries before it, and how many there are is said by the beginnings of them all.
#[test]
fn a_comics_page_is_drawn_from_its_entry() {
    let bytes = a_comic(usize::MAX);
    let whole = synthesised("a comic", Document::open(bytes.clone()).expect("a comic"));
    let source = counted(&bytes);
    let document = Document::open_streaming(source.clone()).expect("a comic");
    assert_eq!(document.metadata(), whole.metadata());
    assert_eq!(document.metadata().title.as_deref(), Some("The First Part"));

    source.reset();
    assert_alike("the fourth page", document.page(3), whole.page(3));
    let beginnings = 4 * 5_000;
    let span = &spans(&bytes)[4].1;
    let read = source.bytes_read();
    assert!(read <= span.end - span.start + beginnings, "{read}");
    assert!(source.touched(span));

    source.reset();
    assert_eq!(document.page_count(), 6);
    assert!(source.bytes_read() < beginnings, "{}", source.bytes_read());
    source.reset();
    assert_eq!(document.page_count(), 6);
    assert_alike("the fourth page again", document.page(3), whole.page(3));
    assert_eq!(source.reads(), 0);

    for index in [5, 0, 1, 2, 4, 3, 6, u32::MAX] {
        assert_alike("a page", document.page(index), whole.page(index));
    }
    assert!(!document.whole_file_fetched());
    assert_same("a comic", &document, &whole);
    assert!(document.whole_file_fetched());
    for index in 0..6 {
        assert_alike(
            "a page of the comic",
            document.page(index),
            whole.page(index),
        );
    }
}

/// A page that cannot be drawn keeps its place and has the size of the first that can, which is
/// read to see that.
#[test]
fn a_damaged_page_of_a_comic_keeps_its_place() {
    for damaged in [0, 2] {
        let bytes = a_comic(damaged);
        let whole = synthesised("a comic", Document::open(bytes.clone()).expect("a comic"));
        let document = Document::open_streaming(counted(&bytes)).expect("a comic");
        for index in 0..7 {
            let what = format!("page {index} of one with {damaged} damaged");
            assert_alike(&what, document.page(index), whole.page(index));
        }
        assert!(!document.whole_file_fetched());
        assert_same("a damaged comic", &document, &whole);
        let warnings = document.archive().expect("a report").warnings();
        let placeholder = |warning: &ArchiveWarning| {
            matches!(warning, ArchiveWarning::PlaceholderPage { page, defect: PageDefect::EntryRefused(_) }
                if *page as usize == damaged)
        };
        assert!(warnings.iter().any(placeholder), "{warnings:?}");
    }
}

/// An XPS document of five pages, each with a picture, some words and the same words at its
/// head.
fn a_fixed_document() -> Vec<u8> {
    let words = |top: u32, words: &str| {
        format!(
            concat!(
                r##"<Glyphs OriginX="60" OriginY="{}" FontRenderingEmSize="16" "##,
                r##"FontUri="/Fonts/words.ttf" Fill="#000000" UnicodeString="{}"/>"##
            ),
            top, words
        )
    };
    let picture_of = |at: usize| {
        format!(
            concat!(
                r#"<Path Data="M 0,100 L 400,100 400,400 0,400 Z"><Path.Fill><ImageBrush "#,
                r#"ImageSource="/Images/{}.png" Viewbox="0,0,150,150" "#,
                r#"Viewport="0,100,400,300" ViewboxUnits="Absolute" ViewportUnits="Absolute" "#,
                r#"TileMode="None"/></Path.Fill></Path>"#
            ),
            at
        )
    };
    let pages: Vec<String> = (0..5).map(|at| format!("Pages/{at}.fpage")).collect();
    let names: Vec<&str> = pages.iter().map(String::as_str).collect();
    let kinds = r#"<Default Extension="ttf" ContentType="application/vnd.ms-opentype"/>"#;
    let face = covering("Words", "abcdefghijklmnopqrstuvwxyz0123456789 ");
    let mut parts = vec![
        xps_support::part(
            "[Content_Types].xml",
            &xps_support::content_types_with(kinds),
        ),
        xps_support::part(
            "_rels/.rels",
            &xps_support::package_rels("/FixedDocSeq.fdseq"),
        ),
        xps_support::part(
            "FixedDocSeq.fdseq",
            &xps_support::sequence(&["/FixedDoc.fdoc"]),
        ),
        xps_support::part("FixedDoc.fdoc", &xps_support::document(&names)),
    ];
    for (at, name) in pages.iter().enumerate() {
        let width = (600 + 20 * at).to_string();
        let page = xps_support::fixed_page_with(&width, "800", "");
        let drawn = [
            words(30, "the head of every page"),
            picture_of(at),
            words(500, &format!("the words that page {at} has and no other")),
            words(520, "and more of them on a line below"),
        ];
        let page = page.replace("/>", &format!(">{}</FixedPage>", drawn.concat()));
        assert!(page.contains("ImageBrush"), "{page}");
        parts.push(xps_support::part(name, &page));
        parts.push(xps_support::binary_part(
            &format!("Images/{at}.png"),
            picture(at as u32 + 20, 150, 150),
        ));
    }
    parts.push(xps_support::binary_part("Fonts/words.ttf", face));
    parts.push(xps_support::binary_part(
        "Images/unused.png",
        noise(3, 100_000),
    ));
    xps_support::archive(parts)
}

/// **A fixed document's page is its part and what that names**, and how many there are is said
/// by the documents that name them.
#[test]
fn a_fixed_page_is_drawn_from_its_parts() {
    let bytes = a_fixed_document();
    let whole = synthesised("a document", Document::open(bytes.clone()).expect("an XPS"));
    let source = counted(&bytes);
    let document = Document::open_streaming(source.clone()).expect("an XPS");
    source.reset();
    assert_eq!(document.page_count(), 5);
    assert_eq!(source.reads(), 0);
    assert_alike("the third page", document.page(2), whole.page(2));
    let read = entries_read(&source, &bytes);
    assert!(read.iter().any(|name| name == "Images/2.png"), "{read:?}");
    let others = read
        .iter()
        .filter(|name| name.starts_with("Images/") || name.starts_with("Pages/"));
    assert_eq!(others.count(), 2, "{read:?}");
    for index in [0, 1, 3, 4, 5] {
        assert_alike("a page", document.page(index), whole.page(index));
    }
    assert!(!document.whole_file_fetched());
    assert_same("a fixed document", &document, &whole);
    assert_no_byte_twice(&source);
}

/// A source that has what has been fetched of a file, and takes down what it was asked for and
/// has not got.
struct Fetching {
    bytes: Vec<u8>,
    state: Mutex<Fetched>,
}

/// What a source has of its file, and what it was asked for since the last fetch.
#[derive(Default)]
struct Fetched {
    here: Vec<Range<u64>>,
    wanted: Vec<Range<u64>>,
}

impl Fetching {
    fn new(bytes: &[u8]) -> Arc<Fetching> {
        Arc::new(Fetching {
            bytes: bytes.to_vec(),
            state: Mutex::default(),
        })
    }

    /// Fetches what it was asked for since the last time, and says how many ranges that was.
    fn fetch(&self) -> usize {
        let mut state = self.state.lock().expect("a lock");
        let wanted = std::mem::take(&mut state.wanted);
        let count = wanted.len();
        state.here.extend(wanted);
        count
    }
}

impl ByteSource for Fetching {
    fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
        let mut state = self.state.lock().expect("a lock");
        let range = range.start..range.end.min(self.len());
        let has = |held: &Range<u64>| held.start <= range.start && range.start < held.end;
        match state.here.iter().find(|held| has(held)) {
            Some(held) => {
                let end = held.end.min(range.end);
                Ok(Arc::from(&self.bytes[range.start as usize..end as usize]))
            }
            None => {
                state.wanted.push(range.clone());
                Err(SourceMiss::at(range))
            }
        }
    }
}

/// Asks until there is an answer, fetching what each time was wanted, and says how many times
/// that was.
fn fetched<T>(source: &Fetching, mut ask: impl FnMut() -> Option<T>) -> (T, usize) {
    for rounds in 0..100 {
        if let Some(answer) = ask() {
            return (answer, rounds);
        }
        assert!(
            source.fetch() > 0,
            "nothing was asked for, and nothing is there"
        );
    }
    panic!("a hundred fetches were not enough");
}

/// **What has not come is asked for again, and nothing that was made without it is kept**: the
/// open says what range it wants, a page is not there until all that it is made of is, and a
/// document of which something is missing has nothing in it rather than a part.
#[test]
fn what_has_not_come_is_asked_for_again() {
    for (what, bytes) in [
        ("a book", a_book()),
        ("a comic", a_comic(usize::MAX)),
        ("a fixed document", a_fixed_document()),
    ] {
        let whole = Document::open(bytes.clone()).expect(what);
        let source = Fetching::new(&bytes);
        let (document, rounds) = fetched(&source, || {
            match Document::open_streaming(source.clone() as Arc<dyn ByteSource>) {
                Ok(document) => Some(document),
                Err(OpenError::SourceUnavailable(miss)) => {
                    assert!(!miss.needed.is_empty(), "{what}");
                    None
                }
                Err(why) => panic!("{what}: {why}"),
            }
        });
        assert!(rounds <= 8, "{what}: {rounds} fetches before it opened");
        let (page, rounds) = fetched(&source, || document.page(0));
        assert!(
            rounds <= 4,
            "{what}: {rounds} fetches before its first page"
        );
        assert_alike(what, Some(page), whole.page(0));

        // Nothing is there of all of it until all of it is.
        assert!(document.structure().is_none(), "{what}");
        let read = document.cos().misses().from_now();
        assert!(document.pages().is_empty(), "{what}");
        assert!(!read.is_whole() && read.missed().is_some(), "{what}");
        assert!(document.editor().page_count() == 0, "{what}");
        let edited = document.editor().if_arrived(|editor| editor.page_count());
        assert!(edited.is_err(), "{what}");
        let (_, rounds) = fetched(&source, || {
            let pages = document.pages();
            (!pages.is_empty()).then_some(pages)
        });
        assert!(rounds <= 6, "{what}: {rounds} fetches before all of it");
        assert_same(what, &document, &whole);
        assert!(document.whole_file_fetched(), "{what}");
    }
}

/// How a source splits its answers is nothing that a document shows.
#[test]
fn a_container_is_the_same_whatever_pieces_it_comes_in() {
    use tinker_pdf::ShreddedSource;
    let picture = picture(5, 12, 9);
    let page = chapter(
        "",
        r#"<p style="background: #abc">One <img src="a.png"/></p>"#,
    );
    let book = packaged_book(
        &[
            item("a.xhtml", XHTML),
            item("b.xhtml", XHTML),
            item("a.png", "image/png"),
        ]
        .concat(),
        &itemrefs(&["a.xhtml", "b.xhtml"]),
        &[
            ("EPUB/a.xhtml", &page),
            ("EPUB/b.xhtml", &page),
            ("EPUB/a.png", &picture),
        ],
    );
    let whole = Document::open(book.clone()).expect("a book");
    let source = ShreddedSource::new(SliceSource::new(book));
    let document = Document::open_streaming(Arc::new(source)).expect("a book");
    assert_alike("the first page", document.page(0), whole.page(0));
    assert_same("in pieces", &document, &whole);
}

/// **What only all of the bytes say is asked of all of them**: a ZIP without a directory that
/// reads, and each container that is known by reading through it, opens as it does from its
/// bytes and says that it was fetched whole.
#[test]
fn what_only_all_of_a_file_says_has_it_fetched_whole() {
    let mut cut = a_comic(usize::MAX);
    cut.truncate(cut.len() - 40);
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cbz/");
    let read = |name: &str| std::fs::read(format!("{folder}{name}")).expect("a fixture");
    for (what, bytes) in [
        ("without its end", cut),
        ("a tar", read("7z-tar.cbt")),
        ("a 7z", read("7z-lzma2.cb7")),
        ("a RAR", read("winrar-rar5.cbr")),
    ] {
        let whole = Document::open(bytes.clone()).expect(what);
        let source = counted(&bytes);
        let document = Document::open_streaming(source.clone()).expect(what);
        assert!(
            document.whole_file_fetched() && !document.is_streamed(),
            "{what}"
        );
        assert!(source.bytes_read() >= bytes.len() as u64, "{what}");
        assert_same(what, &document, &whole);
    }
}

/// **A container that is refused is refused when it is opened by its ranges, by the same
/// name**: for what it is, and for what its directory says is more than a document has room
/// for.
#[test]
fn a_container_that_is_refused_is_refused_by_its_ranges() {
    let page = chapter("", "<p>One</p>");
    let no_spine = packaged_book(&item("a.xhtml", XHTML), "", &[("EPUB/a.xhtml", &page)]);
    let sealed = |name: &str| ZipFile::stored(name, &noise(1, 40)).encrypted();
    let dot = rgb_png(1, 1, &[1, 2, 3]);
    let many = |count: usize, page: &[u8]| {
        let named = |at| ZipFile::stored(&format!("{at}.png"), page);
        zip(&(0..count).map(named).collect::<Vec<_>>(), Damage::None)
    };
    let files = |files: &[ZipFile]| zip(files, Damage::None);
    let too_large = Some(ArchiveRefusal::TooLarge);
    for (what, bytes, expected) in [
        (
            "a book without a spine",
            no_spine,
            Some(ArchiveRefusal::EmptySpine),
        ),
        (
            "no pictures",
            files(&[ZipFile::stored("a.txt", b"a"), ZipFile::stored("b", b"b")]),
            Some(ArchiveRefusal::NoImages),
        ),
        (
            "encrypted",
            files(&[sealed("1.jpg"), sealed("2.jpg")]),
            Some(ArchiveRefusal::Encrypted),
        ),
        (
            "a package that is broken",
            xps_support::archive(vec![
                xps_support::part("[Content_Types].xml", &xps_support::content_types_with("")),
                xps_support::part("_rels/.rels", "<Relationships"),
            ]),
            Some(ArchiveRefusal::UnreadablePackage),
        ),
        (
            "a page too many",
            many(cbz::MAX_CBZ_PAGES + 1, &dot),
            too_large,
        ),
        (
            "an entry too many",
            many(cbz::zip_limits::MAX_ZIP_ENTRIES + 1, b"."),
            too_large,
        ),
        // It has no entry, so that nothing at its beginning says that it is a container.
        ("an empty archive", files(&[]), None),
    ] {
        let expected = match expected {
            Some(why) => OpenError::UnsupportedArchive(why),
            None => OpenError::NotAPdf,
        };
        let whole = Document::open(bytes.clone()).err();
        assert_eq!(whole.as_ref(), Some(&expected), "{what}");
        let streamed = Document::open_streaming(counted(&bytes)).err();
        assert_eq!(streamed, whole, "{what}");
    }
}

/// A TIFF of so many pages, each a dot, over one strip.
fn tiff_of(pages: u32) -> Vec<u8> {
    // Its width, height, coding, colours, strip, rows in it and the strip's length: a tag, the
    // type of its value, SHORT or LONG, and that.
    const FIELDS: [(u16, u16, u32); 7] = [
        (256, 3, 1),
        (257, 3, 1),
        (259, 3, 1),
        (262, 3, 1),
        (273, 4, 8),
        (278, 3, 1),
        (279, 4, 1),
    ];
    let mut out = [&b"II*\0"[..], &12u32.to_le_bytes(), &[0xFF, 0, 0, 0]].concat();
    for page in 1..=pages {
        out.extend((FIELDS.len() as u16).to_le_bytes());
        for (tag, kind, value) in FIELDS {
            out.extend(tag.to_le_bytes());
            out.extend(kind.to_le_bytes());
            out.extend(1u32.to_le_bytes());
            out.extend(value.to_le_bytes());
        }
        let next = if page == pages {
            0
        } else {
            out.len() as u32 + 4
        };
        out.extend(next.to_le_bytes());
    }
    out
}

/// **A comic whose pages pass a total that its directory does not state has each of them by
/// its ranges**, one at a time, and says which total it is that no document of them all is
/// for. By its bytes it is refused.
#[test]
fn a_comic_that_passes_a_total_has_its_pages_one_at_a_time() {
    const EACH: usize = 64;
    let count = cbz::MAX_CBZ_PAGES / EACH + 1;
    let pages = tiff_of(EACH as u32);
    let files: Vec<ZipFile> = (0..count)
        .map(|at| ZipFile::deflated(&format!("{at}.tif"), &pages))
        .collect();
    let bytes = zip(&files, Damage::None);
    let refused = OpenError::UnsupportedArchive(ArchiveRefusal::TooLarge);
    assert_eq!(Document::open(bytes.clone()).err(), Some(refused));

    let document = Document::open_streaming(counted(&bytes)).expect("it opens");
    let count = (count * EACH) as u32;
    assert_eq!(document.page_count(), count);
    let size = |index: u32| document.page(index).map(|page| page.size());
    assert_eq!([size(0), size(count - 1)], [Some((1.0, 1.0)); 2]);
    assert_eq!(size(count), None);
    let warnings = document.archive().expect("a report").warnings();
    assert_eq!(warnings, [ArchiveWarning::PagesApart(ArchiveTotal::Pages)]);
    // There is nothing to read of a document of them all, or to save.
    assert!(!document.cos().answers_as_buffered());
    let edited = document.editor().if_arrived(|editor| editor.page_count());
    assert!(edited.is_err());
    assert!(!document.whole_file_fetched());
    let pages = document.pages();
    assert_eq!(pages.len(), count as usize);
    assert!((0..count).eq(pages.iter().map(Page::index)));
}

/// The first chapter is drawn by itself where nothing else has a say in it, and by all of the
/// book where a face that its own sheets do not declare may be another chapter's.
#[test]
fn a_first_page_waits_for_the_faces_of_the_book() {
    let face = covering("Another", "A ");
    let declares = r#"<style>@font-face { font-family: Another; src: url(a.otf) }</style>"#;
    let words = r#"<p style="font-family: Another">AAA</p>"#;
    let cover = r#"<div style="background: #246; height: 50px"></div>"#;
    let filler = noise(3, 90_000);
    let book = |first: Vec<u8>| {
        let second = chapter(declares, words);
        let items = [
            item("a.xhtml", XHTML),
            item("b.xhtml", XHTML),
            item("a.otf", "font/otf"),
        ];
        packaged_book(
            &items.concat(),
            &itemrefs(&["a.xhtml", "b.xhtml"]),
            &[
                ("EPUB/a.xhtml", &first),
                ("EPUB/b.xhtml", &second),
                ("EPUB/a.otf", &face),
                ("EPUB/filler.bin", &filler),
            ],
        )
    };
    for (what, first, waits) in [
        ("words in another's face", chapter("", words), true),
        ("words in its own", chapter(declares, words), false),
        ("no words", chapter("", cover), false),
    ] {
        let bytes = book(first);
        let whole = Document::open(bytes.clone()).expect("a book");
        let document = Document::open_streaming(counted(&bytes)).expect("a book");
        assert_alike(what, document.page(0), whole.page(0));
        assert_eq!(document.whole_file_fetched(), waits, "{what}");
    }
}

/// **The options of the open are those of the first page**: how large it is, how large its
/// text, and what the host answers for what the book has outside itself, which it is asked for
/// once a name however much of the book is made.
#[test]
fn a_first_page_is_laid_out_as_the_options_say() {
    let page = |name: &str| {
        let body = format!(
            r#"<p style="background: #cde">Some words that are set on a line or two.</p>
            <p><img src="https://example.com/{name}.png"/> <img src="https://example.com/no"/></p>"#
        );
        chapter("", &body)
    };
    let (first, second) = (page("one"), page("two"));
    let remote = r#"properties="remote-resources""#;
    let item = |href: &str| item(href, XHTML).replace("/>", &format!(" {remote}/>"));
    let bytes = packaged_book(
        &[item("a.xhtml"), item("b.xhtml")].concat(),
        &itemrefs(&["a.xhtml", "b.xhtml"]),
        &[("EPUB/a.xhtml", &first), ("EPUB/b.xhtml", &second)],
    );
    let options = |asked: &Arc<Mutex<Vec<String>>>| {
        let asked = Arc::clone(asked);
        let host = move |name: &ResourceName| {
            asked.lock().expect("a lock").push(name.to_string());
            let is_there = name.as_str().ends_with(".png");
            is_there.then(|| picture(name.as_str().len() as u32, 30, 20))
        };
        let mut options = OpenOptions::default().with_resources(Arc::new(host));
        (options.page, options.font_size) = ((240.0, 300.0), 19.0);
        options
    };
    let asked: [Arc<Mutex<Vec<String>>>; 2] = Default::default();
    let whole = Document::open_with(bytes.clone(), &options(&asked[0])).expect("a book");
    let streamed = Document::open_streaming_with(counted(&bytes), &options(&asked[1]));
    let streamed = streamed.expect("a book");
    let page = streamed.page(0);
    assert_eq!(page.as_ref().map(Page::size), Some((240.0, 300.0)));
    assert_eq!(page.as_ref().map(|page| page.images().len()), Some(1));
    assert_alike("the first page", page, whole.page(0));
    assert_eq!(asked[1].lock().expect("a lock").len(), 2);
    assert_same("with options", &streamed, &whole);
    let tally = |document: &Document| document.archive().and_then(|report| report.host_tally());
    assert_eq!(tally(&streamed), tally(&whole));
    assert_eq!(
        tally(&whole).map(|tally| (tally.answered, tally.unanswered)),
        Some((2, 1))
    );
    let [asked, of_streamed] = asked.map(|asked| asked.lock().expect("a lock").clone());
    assert_eq!(asked, of_streamed);
}

/// The first page by itself has its lines broken, and hung past the edges of the column, as the
/// options of the open say ([`Typography`]), and is the page that the whole book has.
#[test]
fn a_first_page_is_set_as_finely_as_the_options_say() {
    let words = "A paragraph, broken as a whole, is even; a line by itself is not. ";
    let sheet = r#"<style>@font-face { font-family: Own; src: url(a.otf) }
        p { font-family: Own; text-align: justify }</style>"#;
    let first = chapter(sheet, &format!("<p>{}</p>", words.repeat(12)));
    let items = [
        item("a.xhtml", XHTML),
        item("b.xhtml", XHTML),
        item("a.otf", "font/otf"),
    ];
    let bytes = packaged_book(
        &items.concat(),
        &itemrefs(&["a.xhtml", "b.xhtml"]),
        &[
            ("EPUB/a.xhtml", &first),
            ("EPUB/b.xhtml", &chapter("", "<p>two</p>")),
            ("EPUB/a.otf", &covering("Own", words)),
        ],
    );
    let ranged = |options: &OpenOptions| {
        Document::open_streaming_with(counted(&bytes), options).expect("a book")
    };
    let mut typography = Typography::default();
    typography.line_breaking = LineBreaking::Optimal;
    typography.optical_margins = true;
    let finely = OpenOptions::default().with_typography(typography);
    let drawn = |document: &Document| {
        let page = document.page(0).expect("a first page");
        page.render(&RenderOptions::default()).data
    };
    let whole = Document::open_with(bytes.clone(), &finely).expect("a book");
    assert!(
        drawn(&whole) != drawn(&ranged(&OpenOptions::default())),
        "nothing here shows how finely it is set"
    );
    assert_alike("the first page", ranged(&finely).page(0), whole.page(0));
}

/// A first chapter that is not there is a page that says so, by its ranges as by its bytes, and
/// a provider that is attached to a book after it was opened is warned of.
#[test]
fn a_streamed_book_reports_what_one_in_memory_does() {
    let page = chapter("", "<p>Two</p>");
    let bytes = packaged_book(
        &[item("gone.xhtml", XHTML), item("b.xhtml", XHTML)].concat(),
        &itemrefs(&["gone.xhtml", "b.xhtml"]),
        &[("EPUB/b.xhtml", &page)],
    );
    let whole = Document::open(bytes.clone()).expect("a book");
    let document = Document::open_streaming(counted(&bytes)).expect("a book");
    assert_alike("a page that is not there", document.page(0), whole.page(0));
    assert_same("a book with a chapter missing", &document, &whole);
    let missing = ArchiveWarning::SpinePage {
        page: 0,
        defect: SpineDefect::ResourceMissing,
    };
    assert!(document
        .archive()
        .expect("a report")
        .warnings()
        .contains(&missing));

    struct NoFaces;
    impl tinker_pdf::FontProvider for NoFaces {
        fn substitute(&self, _: &tinker_pdf::FontRequest) -> Option<Arc<Vec<u8>>> {
            None
        }
    }
    let provided = |document: Document| {
        let document = document.with_fonts(Arc::new(NoFaces));
        document.archive().expect("a report").warnings().to_vec()
    };
    let late = provided(Document::open_streaming(counted(&bytes)).expect("a book"));
    assert_eq!(late, provided(whole));
    assert_eq!(
        late.last(),
        Some(&ArchiveWarning::FontsAttachedAfterPagination)
    );
}

/// Holds what bytes open as by their ranges to what they open as, and says whether they do.
#[track_caller]
fn assert_opens_alike(what: &str, bytes: &[u8]) -> bool {
    let whole = Document::open(bytes.to_vec());
    let document = Document::open_streaming(counted(bytes));
    match (whole, document) {
        (Ok(whole), Ok(document)) => {
            assert_alike(what, document.page(0), whole.page(0));
            assert_same(what, &document, &whole);
            true
        }
        (whole, document) => {
            assert_eq!(whole.err(), document.err(), "{what}");
            false
        }
    }
}

/// **A container is by its ranges what it is by its bytes, damaged as it may be**: a byte
/// changed anywhere, or its end cut off, is refused or drawn the same.
#[test]
fn a_damaged_container_is_the_same_by_its_ranges() {
    let page = chapter(
        "",
        r#"<p style="background: #cde">One <img src="a.png"/></p>"#,
    );
    let small = picture(2, 5, 4);
    let book = packaged_book(
        &[
            item("a.xhtml", XHTML),
            item("b.xhtml", XHTML),
            item("a.png", "image/png"),
        ]
        .concat(),
        &itemrefs(&["a.xhtml", "b.xhtml"]),
        &[
            ("EPUB/a.xhtml", &page),
            ("EPUB/b.xhtml", &page),
            ("EPUB/a.png", &small),
        ],
    );
    let comic = zip(
        &[
            ZipFile::stored("1.png", &small),
            ZipFile::deflated("2.txt", b"no page"),
            ZipFile::deflated("3.png", &small),
        ],
        Damage::None,
    );
    let mut opened = 0;
    for (what, bytes) in [("a book", &book), ("a comic", &comic)] {
        let step = bytes.len() / 90;
        for at in (0..bytes.len()).step_by(step) {
            let mut changed = bytes.clone();
            changed[at] ^= 0x41;
            opened += usize::from(assert_opens_alike(
                &format!("{what}, {at} changed"),
                &changed,
            ));
            let cut = &bytes[..at];
            opened += usize::from(assert_opens_alike(&format!("{what}, cut at {at}"), cut));
        }
    }
    assert!(opened > 90, "{opened}");
}

/// The books, the fixed documents and the comics of this repository are, by their ranges, what
/// they are by their bytes.
#[test]
fn every_committed_container_is_the_same_by_its_ranges() {
    let mut opened = 0;
    for folder in ["epub", "xps", "cbz"] {
        let folder = format!("{}/tests/{folder}", env!("CARGO_MANIFEST_DIR"));
        let mut files: Vec<_> = std::fs::read_dir(folder)
            .expect("a folder")
            .map(|file| file.expect("a file").path())
            .filter(|path| {
                let kind = path.extension().and_then(|kind| kind.to_str());
                matches!(kind, Some("epub" | "xps" | "cbz" | "cbt" | "cb7" | "cbr"))
            })
            .collect();
        files.sort();
        for path in files {
            let what = path.display().to_string();
            let bytes = std::fs::read(&path).expect("a file");
            opened += usize::from(assert_opens_alike(&what, &bytes));
        }
    }
    assert!(opened > 25, "{opened}");
}
