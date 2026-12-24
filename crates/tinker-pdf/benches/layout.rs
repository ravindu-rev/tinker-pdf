//! The layout group: reflowable documents laid out into pages, and the
//! containers whose pages are synthesised.
//!
//! The harness, the sampling and the rules every name here keeps are
//! `support/mod.rs`'s; `baseline.json`'s `layout` list names these operations
//! in this order. Each input is asserted before its operation is timed:
//! every committed book paginates and renders every page, each generated book has
//! a page a chapter, the hyphenated one ends a line at an automatic point, the
//! HTML and Markdown documents and the report made in code have their 20 pages, and
//! every container
//! fixture's first page renders, from the container and from its synthesised
//! PDF.
//!
//! Each operation is sized into the set's 20-300 ms window on the hosted
//! runner (`docs/design/performance.md`): the generated books at ten and
//! thirty chapters, and the shorter operations repeated inside an iteration,
//! their unit counting every call.
//!
//! The two metric-matching operations open a committed book with a host's
//! face, Liberation Serif, paginate it and render every page, with the
//! document's metric matching off and on (FT-14.5a,
//! `docs/design/metric-substitution.md`); the planning baseline, which has no
//! metric matching, opens the book off in the on one's place.
//!
//! The two justified operations open the justified Arabic book, paginate it
//! and render every page, under `text-justify: auto` and under
//! `inter-character`, whose lines the face's `JSTF` and kashida elongate
//! (FT-07e.8a, `docs/design/shaping.md`, *The price of the default*): the
//! `auto-elongation` feature sets `auto` as `inter-character` is, so the
//! pair prices it in a build without it. The planning baseline, which reads
//! no `text-justify`, times the book under `auto` in the second's place.
//!
//! The hyphenated book's operation needs the `hyphenation` feature's
//! dictionaries, so the set is built with `--features hyphenation`
//! (`docs/verification.md`, "The benches") and a build without it leaves that
//! operation out; the planning baseline, which has no `hyphens: auto`, lays the
//! same book out without breaking a word in its place.
//!
//! The book of every fallback script (FT-02.9) needs the faces `fallback-fonts`
//! carries, and is built apart (`support/mod.rs`, "Operations built apart"): a
//! build with that feature runs it and no other operation of the set, since
//! under it the committed books' text in the standard fonts, which no face
//! draws in the set's build, is drawn.

mod support;

use std::borrow::Borrow;
use std::cell::LazyCell;
use std::hint::black_box;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion};
use support::cli::Cli;
use support::{inputs, Group, Op, Per};
#[cfg(tinker_planning_baseline)]
use tinker_pdf::PageBox;
#[cfg(not(tinker_planning_baseline))]
use tinker_pdf::{annotate, Annotation, HtmlBox, RichText, WarningKind, WriteOptions};
use tinker_pdf::{
    Document, DocumentBuilder, FontProvider, FromHtml, OpenOptions, RenderOptions, RenderWarning,
    SimpleFontProvider,
};

/// The box a book is opened at here: the default, 432 × 648 pt.
fn at_box() -> OpenOptions {
    OpenOptions::at_page(432.0, 648.0)
}

/// A book's bytes and its page count at [`at_box`].
struct Book {
    bytes: Arc<[u8]>,
    pages: u64,
}

/// A committed book, by file name, asserted to paginate and to render every
/// page.
fn committed(name: &str) -> Book {
    let bytes: Arc<[u8]> = inputs::store()
        .bytes(name, || inputs::committed_book(name))
        .into();
    let doc = Document::open_with(Arc::clone(&bytes), &at_box()).expect("the book opens");
    let pages = doc.page_count();
    assert!(pages > 0, "{name} paginates");
    let rendered = render_every_page(&doc);
    assert_eq!(rendered, pages, "{name} renders every page");
    Book {
        bytes,
        pages: u64::from(pages),
    }
}

/// Every page of `doc` at 72 dpi. How many rendered to a bitmap with pixels.
fn render_every_page(doc: &Document) -> u32 {
    let options = RenderOptions::at_dpi(72.0);
    let mut rendered = 0;
    for page in doc.pages() {
        let bitmap = black_box(page.render(&options));
        if bitmap.width > 0 && bitmap.height > 0 {
            rendered += 1;
        }
    }
    rendered
}

/// `calls` opens of `book` at [`at_box`], each paginating it: every page
/// each call laid out.
fn paginate<'d>(op: &mut Op<'d>, book: &'d Book, calls: u64) {
    op.per(Per::Pages(calls * book.pages));
    op.iter(move || {
        for _ in 0..calls {
            black_box(
                Document::open_with(Arc::clone(&book.bytes), &at_box())
                    .expect("it opens")
                    .page_count(),
            );
        }
    });
}

/// Every one of the `pages` of `doc`, opened once untimed, rendered at
/// 72 dpi, `calls` times.
fn render<'d>(op: &mut Op<'d>, doc: impl Borrow<Document> + 'd, pages: u64, calls: u64) {
    op.per(Per::Pages(calls * pages));
    op.iter(move || {
        for _ in 0..calls {
            black_box(render_every_page(doc.borrow()));
        }
    });
}

/// [`at_box`] with Liberation Serif as the host's provider and the
/// document's metric matching `on`: off in the planning baseline, which has
/// none.
fn matched_box(on: bool) -> OpenOptions {
    let provider: Arc<dyn FontProvider> = Arc::new(SimpleFontProvider::new(inputs::serif()));
    let options = at_box().with_fonts(provider);
    #[cfg(not(tinker_planning_baseline))]
    let options = options.with_metric_matching(on);
    #[cfg(tinker_planning_baseline)]
    let _ = on;
    options
}

/// `book` opened at [`matched_box`], paginated and every page rendered at
/// 72 dpi, `calls` times: held before it is timed to render every page
/// through the face, reporting nothing, and, on, to draw some page otherwise
/// than the book off does.
fn paginate_and_render<'d>(op: &mut Op<'d>, book: &'d Book, on: bool, calls: u64) {
    let options = matched_box(on);
    let opened = |options: &OpenOptions| {
        Document::open_with(Arc::clone(&book.bytes), options).expect("the book opens")
    };
    let drawn = |doc: &Document| -> Vec<Vec<u8>> {
        doc.pages()
            .into_iter()
            .map(|page| {
                let bitmap = page.render(&RenderOptions::at_dpi(72.0));
                assert!(
                    !bitmap.warnings.contains(&RenderWarning::UnreadableFont),
                    "the book draws through the face: {:?}",
                    bitmap.warnings
                );
                bitmap.data
            })
            .collect()
    };
    let doc = opened(&options);
    let pages = drawn(&doc);
    assert_eq!(pages.len() as u64, book.pages, "every page renders");
    #[cfg(not(tinker_planning_baseline))]
    if on {
        assert!(
            pages != drawn(&opened(&matched_box(false))),
            "metric matching changes what the book draws"
        );
    }
    op.per(Per::Pages(calls * book.pages));
    op.iter(move || {
        for _ in 0..calls {
            black_box(render_every_page(&opened(&options)));
        }
    });
}

/// The justified Arabic book's pages at [`at_box`], under either
/// `text-justify` (`inputs::justified_arabic_book`).
const JUSTIFIED_PAGES: u32 = 7;

/// The justified Arabic book under `text-justify: {justify}`, asserted to
/// paginate to [`JUSTIFIED_PAGES`], the count `baseline.json` commits, and to
/// render every page. The planning baseline, whose count no list commits, is
/// held to paginate.
fn justified_book(justify: &str) -> Book {
    let bytes: Arc<[u8]> = inputs::store()
        .bytes(&format!("justified-arabic-{justify}.epub"), || {
            inputs::justified_arabic_book(justify)
        })
        .into();
    let doc = Document::open_with(Arc::clone(&bytes), &at_box()).expect("the book opens");
    let pages = doc.page_count();
    if cfg!(tinker_planning_baseline) {
        assert!(pages > 0, "the justified book paginates");
    } else {
        assert_eq!(pages, JUSTIFIED_PAGES, "the justified book's pages");
    }
    assert_eq!(render_every_page(&doc), pages, "it renders every page");
    Book {
        bytes,
        pages: u64::from(pages),
    }
}

/// Every page of `doc` at 72 dpi, its pixels.
#[cfg_attr(tinker_planning_baseline, allow(dead_code))]
fn pixels(doc: &Document) -> Vec<Vec<u8>> {
    let options = RenderOptions::at_dpi(72.0);
    doc.pages()
        .into_iter()
        .map(|page| page.render(&options).data)
        .collect()
}

/// `book` opened at [`at_box`], paginated and every page rendered at 72 dpi,
/// `calls` times. Under `inter-character`, held before it is timed to draw
/// otherwise than `auto` draws the same book — alike in a build with
/// `auto-elongation`, which sets `auto` as `inter-character` is. The planning
/// baseline, which reads no `text-justify` and cannot express the pairing,
/// times the `auto` book in its place.
fn paginate_and_render_justified<'d>(
    op: &mut Op<'d>,
    book: &'d Book,
    auto: Option<&'d Book>,
    calls: u64,
) {
    #[cfg(not(tinker_planning_baseline))]
    if let Some(auto) = auto {
        let opened = |book: &Book| {
            Document::open_with(Arc::clone(&book.bytes), &at_box()).expect("it opens")
        };
        let (elongated, spread) = (pixels(&opened(book)), pixels(&opened(auto)));
        if cfg!(feature = "auto-elongation") {
            assert!(elongated == spread, "auto is set as inter-character is");
        } else {
            assert!(elongated != spread, "inter-character elongates the book");
        }
    }
    #[cfg(tinker_planning_baseline)]
    let book = auto.unwrap_or(book);
    op.per(Per::Pages(calls * book.pages));
    op.iter(move || {
        for _ in 0..calls {
            black_box(render_every_page(
                &Document::open_with(Arc::clone(&book.bytes), &at_box()).expect("it opens"),
            ));
        }
    });
}

/// `tpdf render` over the committed book `name` at 72 dpi, `calls` times,
/// then what it wrote held to the book's pages: a PNG a page, in order. The
/// child reads the book from the store, as `book`'s bytes were read.
fn render_book_cli<'d>(op: &mut Op<'d>, name: &str, book: &'d Book, calls: u64) {
    let cli = Cli::new(&format!("layout-render-{name}"));
    let out = cli.out("png");
    let path = inputs::store().file(&format!("{name}.epub"), || book.bytes.to_vec());
    let (ran, written, name) = (cli.clone(), out.clone(), name.to_string());
    op.per(Per::Pages(calls * book.pages));
    op.iter(move || {
        for _ in 0..calls {
            cli.run(&[&"render", &path, &"--out", &out, &"--dpi", &"72"]);
        }
    });
    op.after(move || {
        let pngs = ran.pngs(&written);
        assert_eq!(pngs.len() as u64, book.pages, "{name}: a PNG a page");
        for (at, (png, width, height)) in pngs.iter().enumerate() {
            assert_eq!(png, &format!("{name}-{:04}.png", at + 1));
            assert!(*width > 0 && *height > 0, "{png} has pixels");
        }
    });
}

/// A generated book of `chapters` chapters, asserted to have a page a
/// chapter, and the document it opens to.
fn generated(chapters: usize) -> (Arc<[u8]>, Document) {
    let bytes: Arc<[u8]> = inputs::store()
        .bytes(&format!("book-{chapters}.epub"), || inputs::book(chapters))
        .into();
    let doc = Document::open_with(Arc::clone(&bytes), &at_box()).expect("the book opens");
    assert_eq!(
        doc.page_count() as usize,
        chapters,
        "the generated book has a page for each of its chapters"
    );
    (bytes, doc)
}

/// A generated book of `chapters` chapters set in `hyphens: auto`
/// ([`inputs::hyphenated_book`]), asserted to have a page a chapter and,
/// where the build has the dictionaries, to end at least one line at an
/// automatic point — its text holds no hyphen of its own, so a line ending in
/// one broke at a dictionary's point, and the operation times hyphenation —
/// and the document it opens to.
#[cfg(any(feature = "hyphenation", tinker_planning_baseline))]
fn hyphenated(chapters: usize) -> (Arc<[u8]>, Document) {
    let bytes: Arc<[u8]> = inputs::store()
        .bytes(&format!("hyphenated-book-{chapters}.epub"), || {
            inputs::hyphenated_book(chapters)
        })
        .into();
    let doc = Document::open_with(Arc::clone(&bytes), &at_box()).expect("the book opens");
    assert_eq!(
        doc.page_count() as usize,
        chapters,
        "the hyphenated book has a page for each of its chapters"
    );
    #[cfg(not(tinker_planning_baseline))]
    {
        let automatic: usize = doc
            .pages()
            .iter()
            .map(|page| {
                page.text()
                    .lines()
                    .iter()
                    .filter(|line| line.text.trim_end().ends_with('-'))
                    .count()
            })
            .sum();
        assert!(
            automatic > 0,
            "the hyphenated book ends none of its lines at an automatic point, so the \
             operation would time no hyphenation"
        );
    }
    (bytes, doc)
}

/// The book of every script a fallback face serves ([`inputs::scripts_book`]),
/// asserted, where the build carries the faces, to draw every letter of it in
/// one: nothing counted without a glyph, and a face embedded for nearly every
/// script. Its bytes and its page count.
#[cfg(any(feature = "fallback-fonts", tinker_planning_baseline))]
fn scripts() -> (Arc<[u8]>, u64) {
    let bytes: Arc<[u8]> = inputs::store()
        .bytes("scripts-book.epub", inputs::scripts_book)
        .into();
    let doc = Document::open_with(Arc::clone(&bytes), &at_box()).expect("the book opens");
    #[cfg(not(tinker_planning_baseline))]
    {
        let warnings = doc.archive().expect("a synthesised document").warnings();
        assert!(warnings.is_empty(), "{warnings:?}");
        let fonts = doc.fonts();
        let embedded = fonts.iter().filter(|font| font.program.is_some()).count();
        assert!(embedded > 150, "{embedded} faces embedded");
    }
    (bytes, u64::from(doc.page_count()))
}

/// [`open_and_render`] `calls` times an iteration, a page a fixture a call.
fn containers_rendered<'d>(op: &mut Op<'d>, fixtures: &'d [inputs::Fixture], calls: u64) {
    op.per(Per::Pages(calls * fixtures.len() as u64));
    op.iter(move || {
        for _ in 0..calls {
            black_box(open_and_render(fixtures));
        }
    });
}

/// Each fixture of one format opened and its first page rendered at 72 dpi:
/// one call of the container operations. How many rendered.
fn open_and_render(fixtures: &[inputs::Fixture]) -> usize {
    let options = RenderOptions::at_dpi(72.0);
    fixtures
        .iter()
        .filter(|fixture| {
            let doc = Document::open(Arc::clone(&fixture.bytes)).expect("the fixture opens");
            let bitmap = black_box(doc.page(0).expect("a first page").render(&options));
            bitmap.width > 0 && bitmap.height > 0
        })
        .count()
}

/// Each fixture's synthesised PDF, the bytes the facade wrote for it.
fn synthesised(fixtures: &[inputs::Fixture]) -> Vec<inputs::Fixture> {
    fixtures
        .iter()
        .map(|fixture| {
            let doc = Document::open(Arc::clone(&fixture.bytes))
                .unwrap_or_else(|error| panic!("{} opens: {error}", fixture.name));
            inputs::Fixture {
                name: fixture.name.clone(),
                bytes: doc.cos().bytes().to_vec().into(),
            }
        })
        .collect()
}

/// A format's `count` fixtures, each asserted to render its first page.
fn containers(fixtures: Vec<inputs::Fixture>, count: usize) -> Vec<inputs::Fixture> {
    assert_eq!(fixtures.len(), count, "the committed fixtures");
    assert_eq!(
        open_and_render(&fixtures),
        count,
        "each renders its first page"
    );
    fixtures
}

/// The PDFs the facade synthesised for a format's `count` fixtures, each
/// asserted to render its first page.
fn synthesised_pdfs(pdfs: Vec<inputs::Fixture>, count: usize) -> Vec<inputs::Fixture> {
    assert_eq!(pdfs.len(), count, "the synthesised PDFs");
    assert_eq!(
        open_and_render(&pdfs),
        count,
        "and from its synthesised PDF"
    );
    pdfs
}

/// `document` saved with each line of `sections`, which are markup, in a box of 240 by
/// 200 points on a page of its own.
#[cfg(not(tinker_planning_baseline))]
fn boxed(document: &Document, sections: &str) -> Vec<u8> {
    let mut place = HtmlBox::new([40.0, 60.0, 280.0, 260.0]);
    place.least_scale = 0.25;
    let mut editor = document.editor();
    for (page, section) in (0u32..).zip(sections.lines()) {
        let laid = place.lay_out(section, inputs::SECTION_SHEET);
        let laid = laid.expect("the section is laid out");
        laid.place(&mut editor, &[page]).expect("it is put there");
    }
    editor.save(&WriteOptions::default())
}

/// The planning baseline puts no HTML on a page that is there: each section is a
/// document of its own, of pages as large as the box, and what they are end to end is
/// what it answers.
#[cfg(tinker_planning_baseline)]
fn boxed(_: &Document, sections: &str) -> Vec<u8> {
    let mut written = Vec::new();
    for section in sections.lines() {
        let page_box = PageBox::new(240.0, 200.0).with_margin(0.0);
        let (builder, _) = DocumentBuilder::from_html(section, inputs::SECTION_SHEET, page_box)
            .expect("the section lays out");
        written.extend(builder.finish());
    }
    written
}

/// Before its runs, every page of `saved` has its section whole beside its own line.
#[cfg(not(tinker_planning_baseline))]
fn holds_the_sections(saved: &[u8]) {
    let document = Document::open(saved.to_vec()).expect("the document opens");
    assert_eq!(document.page_count(), 20, "a page a section");
    for (number, page) in (1..).zip(document.pages()) {
        let text = page.text().plain_text();
        for said in [
            format!("Page {}, line 0", number - 1),
            format!("Section {number}"),
            format!("{number}.5"),
        ] {
            assert!(text.contains(&said), "page {number} has {said}: {text}");
        }
    }
}

/// The planning baseline's sections are documents of their own.
#[cfg(tinker_planning_baseline)]
fn holds_the_sections(saved: &[u8]) {
    assert!(!saved.is_empty(), "the sections lay out");
}

/// `document` saved with a text box on each page, 240 points wide and 200 high, whose rich
/// text is a line of `notes`, which are markup, as large as all of it fits.
#[cfg(not(tinker_planning_baseline))]
fn noted(document: &Document, notes: &str) -> Vec<u8> {
    let mut editor = document.editor();
    for (page, note) in (0u32..).zip(notes.lines()) {
        let place = (40.0, 60.0, 280.0, 260.0);
        let mut text_box = Annotation::free_text(place, "", "/Helv 0 Tf 0 g");
        text_box.rich_text = Some(RichText::Text(note.to_owned()));
        annotate::add(&mut editor, page, &text_box).expect("it is added");
    }
    editor.save(&WriteOptions::default())
}

/// The planning baseline shows no rich text: each note is a document of its own, of pages as
/// large as the box, and what they are end to end is what it answers.
#[cfg(tinker_planning_baseline)]
fn noted(document: &Document, notes: &str) -> Vec<u8> {
    boxed(document, notes)
}

/// Before its runs, every text box of `saved` shows its rich text, whole and as it says.
#[cfg(not(tinker_planning_baseline))]
fn holds_the_notes(document: &Document, saved: &[u8]) {
    let warnings = document.warnings();
    let faults = warnings.iter();
    let mut faults = faults.filter(|warning| matches!(warning.kind, WarningKind::RichText(_)));
    assert!(faults.next().is_none(), "{warnings:?}");
    let document = Document::open(saved.to_vec()).expect("the document opens");
    assert_eq!(document.page_count(), 20, "a page a note");
    for (number, page) in (1..).zip(document.pages()) {
        let text = page.annotation_text(0).expect("it is drawn").plain_text();
        for said in [format!("Note {number}"), format!("End of {number}")] {
            assert!(text.contains(&said), "page {number} has {said}: {text}");
        }
    }
}

/// The planning baseline's notes are documents of their own.
#[cfg(tinker_planning_baseline)]
fn holds_the_notes(_: &Document, saved: &[u8]) {
    holds_the_sections(saved);
}

fn layout(c: &mut Criterion) {
    let calibre_book_cover = LazyCell::new(|| committed("calibre-book-cover.epub"));
    let calibre_book_nocover = LazyCell::new(|| committed("calibre-book-nocover.epub"));
    let calibre_embedded_font = LazyCell::new(|| committed("calibre-embedded-font.epub"));
    let kcc_fixed_layout = LazyCell::new(|| committed("kcc-fixed-layout.epub"));
    let pandoc_book_cover = LazyCell::new(|| committed("pandoc-book-cover.epub"));
    let pandoc_book_epub2 = LazyCell::new(|| committed("pandoc-book-epub2.epub"));
    let pandoc_book_nocover = LazyCell::new(|| committed("pandoc-book-nocover.epub"));
    let pandoc_embedded_font = LazyCell::new(|| committed("pandoc-embedded-font.epub"));
    let pandoc_plates = LazyCell::new(|| committed("pandoc-plates.epub"));
    let opened = |book: &Book| {
        Document::open_with(Arc::clone(&book.bytes), &at_box()).expect("the book opens")
    };

    let justified_auto = LazyCell::new(|| justified_book("auto"));
    let justified_inter_character = LazyCell::new(|| justified_book("inter-character"));

    let thirty = LazyCell::new(|| generated(30));
    let ten = LazyCell::new(|| generated(10));
    #[cfg(any(feature = "hyphenation", tinker_planning_baseline))]
    let hyphenated_ten = LazyCell::new(|| hyphenated(10));

    // Each set of fixtures, and the PDFs the facade synthesised for it, which
    // are written from the committed fixtures themselves, so a process timing
    // the synthesised set writes that set alone.
    let store = inputs::store();
    let svg = LazyCell::new(|| containers(store.set("svg.bundle", inputs::svg_fixtures), 17));
    let svg_pdfs = LazyCell::new(|| {
        synthesised_pdfs(
            store.set("svg-synthesised.bundle", || {
                synthesised(&inputs::svg_fixtures())
            }),
            17,
        )
    });
    let xps = LazyCell::new(|| containers(store.set("xps.bundle", inputs::xps_fixtures), 19));
    let xps_pdfs = LazyCell::new(|| {
        synthesised_pdfs(
            store.set("xps-synthesised.bundle", || {
                synthesised(&inputs::xps_fixtures())
            }),
            19,
        )
    });
    let cbz = LazyCell::new(|| containers(store.set("cbz.bundle", inputs::cbz_fixtures), 9));
    let cbz_pdfs = LazyCell::new(|| {
        synthesised_pdfs(
            store.set("cbz-synthesised.bundle", || {
                synthesised(&inputs::cbz_fixtures())
            }),
            9,
        )
    });

    let mut group = Group::new(c, "layout");

    // The one whose answer is not a property of the file: an EPUB's page count
    // is a function of the box it is asked for (ruling 4's second half), so
    // this measures pagination rather than parsing.
    group.operation("paginate a book at 432x648 pt", |op| {
        let name = "pandoc-book-cover.epub";
        let epub = store.bytes(name, || inputs::committed_book(name));
        let pages = Document::open_with(epub.clone(), &OpenOptions::at_page(432.0, 648.0))
            .expect("it opens")
            .page_count();
        op.per(Per::Pages(u64::from(pages)));
        op.iter(move || {
            black_box(
                Document::open_with(epub.clone(), &OpenOptions::at_page(432.0, 648.0))
                    .expect("it opens")
                    .page_count(),
            )
        });
    });

    // Each committed book opened and paginated as many times an iteration as
    // bring it inside the window. One call a book, each with its name as a
    // literal, because `cargo xtask baseline` reads a group's names from its
    // `operation` calls.
    group.operation(
        "open and paginate calibre-book-cover.epub at 432x648 pt",
        |op| paginate(op, &calibre_book_cover, 18),
    );
    group.operation(
        "open and paginate calibre-book-nocover.epub at 432x648 pt",
        |op| paginate(op, &calibre_book_nocover, 19),
    );
    group.operation(
        "open and paginate calibre-embedded-font.epub at 432x648 pt",
        |op| paginate(op, &calibre_embedded_font, 4),
    );
    group.operation(
        "open and paginate kcc-fixed-layout.epub at 432x648 pt",
        |op| paginate(op, &kcc_fixed_layout, 86),
    );
    group.operation(
        "open and paginate pandoc-book-cover.epub at 432x648 pt",
        |op| paginate(op, &pandoc_book_cover, 4),
    );
    group.operation(
        "open and paginate pandoc-book-epub2.epub at 432x648 pt",
        |op| paginate(op, &pandoc_book_epub2, 4),
    );
    group.operation(
        "open and paginate pandoc-book-nocover.epub at 432x648 pt",
        |op| paginate(op, &pandoc_book_nocover, 4),
    );
    group.operation(
        "open and paginate pandoc-embedded-font.epub at 432x648 pt",
        |op| paginate(op, &pandoc_embedded_font, 4),
    );
    group.operation("open and paginate pandoc-plates.epub at 432x648 pt", |op| {
        paginate(op, &pandoc_plates, 17)
    });

    // Each committed book's every page, the book opened once untimed.
    group.operation(
        "render every page of calibre-book-cover.epub at 72 dpi",
        |op| {
            render(
                op,
                opened(&calibre_book_cover),
                calibre_book_cover.pages,
                12,
            )
        },
    );
    group.operation(
        "render every page of calibre-book-nocover.epub at 72 dpi",
        |op| {
            render(
                op,
                opened(&calibre_book_nocover),
                calibre_book_nocover.pages,
                15,
            )
        },
    );
    group.operation(
        "render every page of calibre-embedded-font.epub at 72 dpi",
        |op| {
            render(
                op,
                opened(&calibre_embedded_font),
                calibre_embedded_font.pages,
                7,
            )
        },
    );
    group.operation(
        "render every page of kcc-fixed-layout.epub at 72 dpi",
        |op| render(op, opened(&kcc_fixed_layout), kcc_fixed_layout.pages, 32),
    );
    group.operation(
        "render every page of pandoc-book-cover.epub at 72 dpi",
        |op| render(op, opened(&pandoc_book_cover), pandoc_book_cover.pages, 9),
    );
    group.operation(
        "render every page of pandoc-book-epub2.epub at 72 dpi",
        |op| render(op, opened(&pandoc_book_epub2), pandoc_book_epub2.pages, 9),
    );
    group.operation(
        "render every page of pandoc-book-nocover.epub at 72 dpi",
        |op| {
            render(
                op,
                opened(&pandoc_book_nocover),
                pandoc_book_nocover.pages,
                11,
            )
        },
    );
    group.operation(
        "render every page of pandoc-embedded-font.epub at 72 dpi",
        |op| {
            render(
                op,
                opened(&pandoc_embedded_font),
                pandoc_embedded_font.pages,
                5,
            )
        },
    );
    group.operation("render every page of pandoc-plates.epub at 72 dpi", |op| {
        render(op, opened(&pandoc_plates), pandoc_plates.pages, 13)
    });

    // FT-14.5a: `pandoc-book-cover.epub` through Liberation Serif, opened
    // and paginated and every page rendered, with the document's metric
    // matching off and on; on, each glyph its standard faces lay out is
    // fitted to its width and drawn unhinted. Three calls an iteration, 21
    // pages, about the twenty pages the embedded-font book's render draws
    // with its glyphs.
    group.operation(
        "paginate and render a book at 432x648 pt, metric matching off",
        |op| paginate_and_render(op, &pandoc_book_cover, false, 3),
    );
    group.operation(
        "paginate and render a book at 432x648 pt, metric matching on",
        |op| paginate_and_render(op, &pandoc_book_cover, true, 3),
    );

    // FT-07e.8a: the justified Arabic book, opened and paginated and every
    // page rendered, under `text-justify: auto`, its lines spread over their
    // spaces, and under `inter-character`, each justified line elongated by
    // the face's `JSTF` and kashida. Three calls an iteration of its seven
    // pages, as the metric-matching book beside it.
    group.operation(
        "paginate and render the justified Arabic book, auto",
        |op| paginate_and_render_justified(op, &justified_auto, None, 3),
    );
    group.operation(
        "paginate and render the justified Arabic book, inter-character",
        |op| {
            paginate_and_render_justified(op, &justified_inter_character, Some(&*justified_auto), 3)
        },
    );

    // The generated books: a page a chapter, so thirty chapters against ten
    // is the linearity relation, each call's figure against the other's.
    group.calibrated("open and paginate the 30-chapter book", |op| {
        let (bytes, _) = &*thirty;
        op.per(Per::Pages(30));
        op.iter(move || {
            black_box(
                Document::open_with(Arc::clone(bytes), &at_box())
                    .expect("it opens")
                    .page_count(),
            )
        });
    });
    group.calibrated("render the 30-chapter book at 72 dpi", |op| {
        render(op, &thirty.1, 30, 1)
    });
    group.operation("open and paginate the 10-chapter book", |op| {
        let (bytes, _) = &*ten;
        op.per(Per::Pages(2 * 10));
        op.iter(move || {
            for _ in 0..2 {
                black_box(
                    Document::open_with(Arc::clone(bytes), &at_box())
                        .expect("it opens")
                        .page_count(),
                );
            }
        });
    });
    group.operation("render the 10-chapter book at 72 dpi", |op| {
        render(op, &ten.1, 10, 1)
    });
    // The 10-chapter book's shape in British English set in `hyphens: auto`
    // (FT-15.8): each paragraph long words the vendored `en-GB` dictionary
    // breaks at a line's end, opened and paginated twice an iteration as the
    // 10-chapter book is. A build without the `hyphenation` feature leaves it
    // out; the planning baseline, which has no `hyphens: auto`, paginates the
    // same book without breaking a word in its place.
    #[cfg(any(feature = "hyphenation", tinker_planning_baseline))]
    group.operation("open and paginate the 10-chapter hyphenated book", |op| {
        let (bytes, _) = &*hyphenated_ten;
        op.per(Per::Pages(2 * 10));
        op.iter(move || {
            for _ in 0..2 {
                black_box(
                    Document::open_with(Arc::clone(bytes), &at_box())
                        .expect("it opens")
                        .page_count(),
                );
            }
        });
    });

    // A book of a sample of every script a fallback face serves (FT-02.9),
    // each paragraph drawn in the face the lookup gives its script, embedded
    // and cut to its letters. It needs the faces, under which the books above
    // set in the standard fonts would draw text the set's build leaves
    // undrawn, so its list builds it apart, with `fallback-fonts`. The
    // planning baseline, which has no fallback face, opens the same book and
    // draws what its own fonts cover of it.
    #[cfg(any(feature = "fallback-fonts", tinker_planning_baseline))]
    group.operation("open and paginate a book of every fallback script", |op| {
        let (bytes, pages) = scripts();
        op.per(Per::Pages(pages));
        op.iter(move || {
            black_box(
                Document::open_with(Arc::clone(&bytes), &at_box())
                    .expect("it opens")
                    .page_count(),
            )
        });
    });

    // Markup laid out and written as a PDF.
    group.calibrated("the 20-page HTML report to PDF", |op| {
        let report = store.text("report.html", inputs::html_report);
        let page_box = inputs::default_box();
        let (_, laid) =
            DocumentBuilder::from_html(&report, "", page_box).expect("the report lays out");
        assert_eq!(laid.pages(), 20, "the HTML report's pages");
        op.per(Per::Pages(3 * 20));
        op.iter(move || {
            for _ in 0..3 {
                let (builder, _) =
                    DocumentBuilder::from_html(&report, "", page_box).expect("it lays out");
                black_box(builder.finish());
            }
        });
    });
    // The report's sections in a box on a page each (ED-43.1): each laid out at the
    // largest scale that all of it is in the box at, and put on its page through the
    // editor, the document saved. The planning baseline, which puts no HTML on a page
    // that is there, lays each section out as a document of its own.
    group.operation("a section of HTML in a box on each of 20 pages", |op| {
        let pages = store.bytes("small-20.pdf", || inputs::small(20));
        let sections = store.text("report-sections.html", || {
            inputs::report_sections().join("\n")
        });
        let document = Document::open(pages).expect("the pages open");
        holds_the_sections(&boxed(&document, &sections));
        op.per(Per::Pages(20));
        op.iter(move || black_box(boxed(&document, &sections)));
    });
    // A text box a page whose look its editor draws from its rich text (AN-16.2b), tried at
    // each size until all of it is in the box, the document saved. The planning baseline,
    // which shows no rich text, lays each note out as a document of its own.
    group.operation("a text box of rich text drawn on each of 20 pages", |op| {
        let pages = store.bytes("small-20.pdf", || inputs::small(20));
        let notes = store.text("rich-notes.html", || inputs::rich_notes().join("\n"));
        let document = Document::open(pages).expect("the pages open");
        holds_the_notes(&document, &noted(&document, &notes));
        op.per(Per::Pages(20));
        op.iter(move || black_box(noted(&document, &notes)));
    });
    group.calibrated("the 20-page Markdown document to PDF", |op| {
        let markdown = store.text("report.md", inputs::markdown);
        let markdown_doc =
            Document::open_markdown(markdown.as_bytes().to_vec(), &OpenOptions::default())
                .expect("the Markdown document lays out");
        assert_eq!(
            markdown_doc.page_count(),
            20,
            "the Markdown document's pages"
        );
        op.per(Per::Pages(3 * 20));
        op.iter(move || {
            for _ in 0..3 {
                black_box(
                    Document::open_markdown(markdown.as_bytes().to_vec(), &OpenOptions::default())
                        .expect("it lays out"),
                );
            }
        });
    });

    // A report of twenty pages made in code (ED-44.8): its elements made, laid out
    // and written, three times an iteration. The planning baseline, which has no
    // layout API, lays out the markup that says the same in its place.
    group.operation("the 20-page report made in code to PDF", |op| {
        let files = inputs::ReportFiles {
            regular: store.bytes("report-regular.ttf", || inputs::report_files().regular),
            bold: store.bytes("report-bold.ttf", || inputs::report_files().bold),
            seal: store.bytes("report-seal.png", || inputs::report_files().seal),
        };
        let page_box = inputs::default_box();
        let (_, laid) = inputs::made_in_code(&files, page_box);
        if cfg!(tinker_planning_baseline) {
            assert!(laid.pages() > 0, "the report made in code paginates");
        } else {
            assert_eq!(laid.pages(), inputs::MADE_PAGES, "the report's pages");
            assert!(laid.warnings().is_empty(), "{:?}", laid.warnings());
        }
        op.per(Per::Pages(3 * 20));
        op.iter(move || {
            for _ in 0..3 {
                black_box(inputs::made_in_code(&files, page_box));
            }
        });
    });

    // Each format a set at a time, every fixture of it in one iteration,
    // beside the same pages from the PDF the facade synthesised for each.
    group.operation("open each SVG fixture, render page 1", |op| {
        containers_rendered(op, &svg, 4)
    });
    group.operation("render each SVG fixture's synthesised PDF", |op| {
        containers_rendered(op, &svg_pdfs, 5)
    });
    group.operation("open each XPS fixture, render page 1", |op| {
        containers_rendered(op, &xps, 1)
    });
    group.operation("render each XPS fixture's synthesised PDF", |op| {
        containers_rendered(op, &xps_pdfs, 1)
    });
    group.operation("open each CBZ fixture, render page 1", |op| {
        containers_rendered(op, &cbz, 8)
    });
    group.operation("render each CBZ fixture's synthesised PDF", |op| {
        containers_rendered(op, &cbz_pdfs, 14)
    });

    // Each committed book's every page through the CLI, read from the
    // store: a PNG a page, as `tpdf render` writes them.
    group.operation(
        "render every page of calibre-book-cover.epub at 72 dpi, CLI",
        |op| render_book_cli(op, "calibre-book-cover", &calibre_book_cover, 1),
    );
    group.operation(
        "render every page of calibre-book-nocover.epub at 72 dpi, CLI",
        |op| render_book_cli(op, "calibre-book-nocover", &calibre_book_nocover, 1),
    );
    group.operation(
        "render every page of calibre-embedded-font.epub at 72 dpi, CLI",
        |op| render_book_cli(op, "calibre-embedded-font", &calibre_embedded_font, 1),
    );
    group.operation(
        "render every page of kcc-fixed-layout.epub at 72 dpi, CLI",
        |op| render_book_cli(op, "kcc-fixed-layout", &kcc_fixed_layout, 7),
    );
    group.operation(
        "render every page of pandoc-book-cover.epub at 72 dpi, CLI",
        |op| render_book_cli(op, "pandoc-book-cover", &pandoc_book_cover, 1),
    );
    group.operation(
        "render every page of pandoc-book-epub2.epub at 72 dpi, CLI",
        |op| render_book_cli(op, "pandoc-book-epub2", &pandoc_book_epub2, 1),
    );
    group.operation(
        "render every page of pandoc-book-nocover.epub at 72 dpi, CLI",
        |op| render_book_cli(op, "pandoc-book-nocover", &pandoc_book_nocover, 1),
    );
    group.operation(
        "render every page of pandoc-embedded-font.epub at 72 dpi, CLI",
        |op| render_book_cli(op, "pandoc-embedded-font", &pandoc_embedded_font, 1),
    );
    group.operation(
        "render every page of pandoc-plates.epub at 72 dpi, CLI",
        |op| render_book_cli(op, "pandoc-plates", &pandoc_plates, 1),
    );

    group.finish();
}

criterion_group! {
    name = benches;
    config = support::config();
    targets = layout
}
criterion_main!(benches);
