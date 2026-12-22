//! The text group: text read out of pages.
//!
//! The harness, the sampling and the rules every name here keeps are
//! `support/mod.rs`'s; `baseline.json`'s `text` list names these operations
//! in this order. Each input is asserted to be what its operation reads
//! before that operation is timed: its pages, its face embedded, its text
//! holding what each search finds.
//!
//! Each operation is sized into the set's 20-300 ms window on the hosted
//! runner (`docs/design/performance.md`): five dense pages where a whole
//! read of the dense text is longer, twenty standard-14 pages, 4 000 small
//! pages beside 1 000, and the shorter ones repeated inside an iteration,
//! their unit counting every call.
//!
//! Beside the two searches of the 100 pages' prebuilt text, an operation for
//! each phase of each: the work `TextPage::search` and `TextPage::search_with`
//! do on every call, split where its cost could be — folding and joining each
//! line, the whole-word search's UAX #29 boundaries, `str::find` with its
//! restarts, and mapping each hit back to glyphs — each run from the content
//! crate's public pieces as the search runs them, over what the phases before
//! it produce, made once beforehand and checked to find the search's own
//! quads. `cargo xtask search-split` reads a run of this group and prints
//! each phase's share of its search, failing where the phases together are
//! not within a tenth of it (`docs/verification.md`, "Where prebuilt-text
//! search spends its time").

//!
//! Beside the reads they extend stand the text layer's other capabilities:
//! outline boxes, layout text, an annotation's text, the text model, a search
//! of a document from either end, a search for patterns, a selection copied,
//! the word-box formats, and a text index built and asked. Tier P's table
//! lists none of them and no run has timed one, so the design's text table
//! gives their window as untimed; the planning baseline, which has none, does
//! at each the nearest work it has, which the arm there names.

mod support;

use std::cell::LazyCell;
use std::hint::black_box;
use std::path::Path;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion};
use support::cli::Cli;
use support::{inputs, Group, Per};
#[cfg(tinker_planning_baseline)]
use tinker_pdf::PageFrame;
#[cfg(not(tinker_planning_baseline))]
use tinker_pdf::{
    CharBoxes, DocumentId, DocumentSearchOptions, HitPlace, IndexOptions, LayoutOptions,
    ModelOptions, Query, SearchHit, SearchPattern, SearchPosition, Snap, TextIndex, TextOptions,
    WordBoxOptions, WordBoxes,
};
use tinker_pdf::{Document, Page, Quad, SearchOptions, TextFormat, TextLine, TextPage, TextWriter};
use tinker_pdf_content::{fold_diacritics, word_boundaries};

fn text(c: &mut Criterion) {
    let dense = LazyCell::new(|| dense_pages(100));
    let dense_5 = LazyCell::new(|| dense_pages(5));
    let unaccented = SearchOptions {
        whole_word: true,
        diacritic_insensitive: true,
        ..SearchOptions::default()
    };
    let prebuilt = LazyCell::new(|| {
        let held = Document::open(Arc::clone(&dense)).expect("it opens");
        let prebuilt: Vec<TextPage> = held.pages().iter().map(|page| page.text()).collect();
        for (index, text) in prebuilt.iter().enumerate() {
            assert!(
                text.plain_text().contains(inputs::PHRASE),
                "dense page {index} does not read its phrase"
            );
            assert!(
                !text.search(inputs::PHRASE).is_empty(),
                "the phrase is not found on dense page {index}"
            );
            assert!(
                !text.search_with(inputs::UNACCENTED, &unaccented).is_empty(),
                "`{}` is not found, whole and unaccented, on dense page {index}",
                inputs::UNACCENTED
            );
        }
        prebuilt
    });
    // The two searches' lines as each reads them, every phase's output made
    // once, so that a phase is timed over what the phases before it produce.
    let plain = LazyCell::new(|| {
        Prepared::of(&prebuilt, inputs::PHRASE, &lowercase, false, |text| {
            text.search(inputs::PHRASE)
        })
    });
    let unaccented_lines = LazyCell::new(|| {
        Prepared::of(&prebuilt, inputs::UNACCENTED, &unaccent, true, |text| {
            text.search_with(inputs::UNACCENTED, &unaccented)
        })
    });
    let small_1000 = LazyCell::new(|| small_pages(1000));
    let small_4000 = LazyCell::new(|| small_pages(4000));
    let dense_pdf = LazyCell::new(|| inputs::store().file("dense-5.pdf", || dense_5.to_vec()));

    let mut group = Group::new(c, "text");

    group.operation("extract a page of text", |op| {
        let doc = Document::open(inputs::store().bytes("three-pages.pdf", inputs::three_pages))
            .expect("it opens");
        let page = doc.page(0).expect("a page");
        op.per(Per::Pages(1));
        op.iter(move || black_box(page.text().plain_text()));
    });

    group.operation("text of 5 dense pages", |op| {
        op.per(Per::Pages(5));
        op.iter(|| black_box(every_page_text(&dense_5)));
    });

    // FT-17.13: the same pages read with each character's box its glyph's
    // outline, the option that reads the font programs the default never
    // opens.
    group.operation("text of 5 dense pages, outline boxes", |op| {
        #[cfg(not(tinker_planning_baseline))]
        {
            let doc = Document::open(Arc::clone(&dense_5)).expect("it opens");
            let page = doc.page(0).expect("a page");
            let (em, outlined) = (page.text(), page.text_with(&outlined()));
            assert_eq!(outlined.plain_text(), em.plain_text(), "one text");
            let moved = em
                .lines()
                .iter()
                .zip(outlined.lines())
                .flat_map(|(a, b)| a.chars.iter().zip(&b.chars))
                .filter(|(a, b)| a.quad != b.quad)
                .count();
            assert!(moved > 4_000, "{moved} characters boxed by their outlines");
        }
        op.per(Per::Pages(5));
        op.iter(|| black_box(every_page_outlined(&dense_5)));
    });

    // FT-19.8: the same pages laid out as a grid of fixed-width cells, beside
    // their plain text above.
    group.operation("layout text of 5 dense pages", |op| {
        #[cfg(not(tinker_planning_baseline))]
        {
            let doc = Document::open(Arc::clone(&dense_5)).expect("it opens");
            let laid = doc.layout_text(0..5, &LayoutOptions::default());
            assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
            let laid = String::from_utf8(laid.bytes).expect("UTF-8");
            let plain: String = doc
                .pages()
                .iter()
                .map(|page| page.text().plain_text())
                .collect();
            let unspaced =
                |text: &str| -> String { text.chars().filter(|c| !c.is_whitespace()).collect() };
            assert_eq!(unspaced(&laid), unspaced(&plain), "one text, laid out");
            assert_eq!(laid.matches('\u{c}').count(), 5, "a break a page");
        }
        op.per(Per::Pages(5));
        op.iter(|| black_box(laid_out(&dense_5)));
    });

    group.operation("text of 20 standard-14 pages", |op| {
        let producer = pages(
            inputs::store().bytes("producer-20.pdf", || inputs::producer(20)),
            20,
        );
        let standard = Document::open(Arc::clone(&producer)).expect("it opens");
        assert!(
            standard
                .page(0)
                .expect("a page")
                .text()
                .plain_text()
                .contains(inputs::PHRASE),
            "the standard-14 pages do not read their phrase"
        );
        op.per(Per::Pages(20));
        op.iter(move || black_box(every_page_text(&producer)));
    });

    // FT-27.4: the text of an annotation of each subtype with an appearance,
    // read from each appearance as a page's text is read from its content.
    group.operation("extract the text of a page's annotations", |op| {
        let doc =
            Document::open(inputs::store().bytes("annotated-kinds.pdf", inputs::annotated_kinds))
                .expect("it opens");
        let content = doc.page(1).expect("a page").text().plain_text().len();
        assert!(content > 4_000, "{content} bytes of text");
        assert_eq!(annotation_text(&doc), content, "the text the forms write");
        op.per(Per::Pages(10));
        op.iter(move || {
            for _ in 0..10 {
                black_box(annotation_text(&doc));
            }
        });
    });

    group.operation("text of 1000 small pages", |op| {
        op.per(Per::Pages(2 * 1000));
        op.iter(|| {
            for _ in 0..2 {
                black_box(every_page_text(&small_1000));
            }
        });
    });

    group.operation("text of 4000 small pages", |op| {
        op.per(Per::Pages(4000));
        op.iter(|| black_box(every_page_text(&small_4000)));
    });

    group.operation("structured JSON of 5 pages", |op| {
        op.per(Per::Pages(5));
        op.iter(|| black_box(structured_json(&dense_5)));
    });

    // FT-18.12: the text model of the same text marked up with rules and
    // fills, written as the JSON above: each path a vector block, merged
    // where rules abut and read against the lines it decorates.
    group.operation("structured JSON of 5 ruled pages, vector blocks", |op| {
        let ruled = pages(
            inputs::store().bytes("ruled-5.pdf", || inputs::ruled(5, 0)),
            5,
        );
        #[cfg(not(tinker_planning_baseline))]
        assert!(
            Document::open(Arc::clone(&ruled))
                .expect("it opens")
                .text_model(0..5, &ModelOptions::default())
                .pages
                .iter()
                .all(|page| page.vectors.len() == 48 && page.warnings.is_empty()),
            "each page's paths are 48 vector blocks"
        );
        op.per(Per::Pages(5));
        op.iter(move || black_box(model_json(&ruled)));
    });

    group.operation("search a phrase over 5 pages from scratch", |op| {
        op.per(Per::Pages(5));
        op.iter(|| {
            let doc = Document::open(Arc::clone(&dense_5)).expect("it opens");
            let mut hits = 0usize;
            for index in 0..doc.page_count() {
                if let Some(page) = doc.page(index) {
                    hits += page.text().search(inputs::PHRASE).len();
                }
            }
            black_box(hits)
        });
    });

    // FT-21.6: the document search from a hit on the first of twenty dense
    // pages to the next, on the last, and from that one back to the first,
    // each page's text read as the cursor reaches it.
    let bookended = LazyCell::new(|| {
        let bytes = pages(
            inputs::store().bytes("bookended-20.pdf", || inputs::bookended(20, 0)),
            20,
        );
        let held = Document::open(Arc::clone(&bytes)).expect("it opens");
        let on: Vec<u32> = held
            .pages()
            .iter()
            .filter(|page| page.text().plain_text().contains(inputs::BOOKEND))
            .map(Page::index)
            .collect();
        assert_eq!(on, [0, 19], "the pages the phrase stands on");
        bytes
    });
    group.operation("search 20 dense pages, first to last", |op| {
        assert_eq!(first_to_last(&bookended), [0, 19]);
        op.per(Per::Pages(20));
        op.iter(|| black_box(first_to_last(&bookended)));
    });
    group.operation("search 20 dense pages, last to first", |op| {
        assert_eq!(last_to_first(&bookended), [19, 0]);
        op.per(Per::Pages(20));
        op.iter(|| black_box(last_to_first(&bookended)));
    });

    group.operation("search 100 pages' prebuilt text", |op| {
        op.per(Per::Pages(500));
        op.iter(|| {
            let mut hits = 0usize;
            for _ in 0..5 {
                for text in prebuilt.iter() {
                    hits += text.search(inputs::PHRASE).len();
                }
            }
            black_box(hits)
        });
    });

    group.operation(
        "search 100 pages' prebuilt text, whole words, unaccented",
        |op| {
            op.per(Per::Pages(200));
            op.iter(|| {
                let mut hits = 0usize;
                for _ in 0..2 {
                    for text in prebuilt.iter() {
                        hits += text.search_with(inputs::UNACCENTED, &unaccented).len();
                    }
                }
                black_box(hits)
            });
        },
    );

    // FT-20.6: the same text searched for each of `PATTERNS`, one a family
    // of the syntax's constructs, read once beforehand.
    group.operation("search 100 pages' prebuilt text, patterns", |op| {
        let patterns = Patterns::read();
        let prebuilt: &[TextPage] = &prebuilt;
        for (index, (family, pattern)) in PATTERNS.into_iter().enumerate() {
            let hits: usize = prebuilt.iter().map(|text| patterns.hits(text, index)).sum();
            assert!(hits > 0, "{family}, `{pattern}`, finds nothing");
        }
        op.per(Per::Pages(100));
        op.iter(move || {
            let mut hits = 0usize;
            for text in prebuilt {
                for index in 0..PATTERNS.len() {
                    hits += patterns.hits(text, index);
                }
            }
            black_box(hits)
        });
    });

    // FT-23.4: a drag from the upper left corner of each page's text to its
    // lower right one, and what it selects copied: the whole of it.
    group.operation("select and copy 100 pages' prebuilt text", |op| {
        let dragged: Vec<(&TextPage, Drag)> =
            prebuilt.iter().map(|text| (text, across(text))).collect();
        for (index, (text, drag)) in dragged.iter().enumerate() {
            assert!(
                selected(text, *drag) == text.plain_text().trim_end(),
                "dense page {index} is not copied whole"
            );
        }
        op.per(Per::Pages(4 * 100));
        op.iter(move || {
            for _ in 0..4 {
                for (text, drag) in &dragged {
                    black_box(selected(text, *drag));
                }
            }
        });
    });

    // FT-24.6: the words of twenty dense pages and their boxes, read
    // beforehand, written in each of the five word-box formats.
    group.operation("write 20 dense pages' word boxes, five formats", |op| {
        let boxed = Boxed::of(&dense_pages(20));
        #[cfg(not(tinker_planning_baseline))]
        {
            let blocks = boxed.0.pages.iter().flat_map(|page| &page.blocks);
            let words: usize = blocks
                .flat_map(|block| &block.paragraphs)
                .flat_map(|paragraph| &paragraph.lines)
                .map(|line| line.words.len())
                .sum();
            assert!(words > 20_000, "{words} words boxed");
            let tsv = boxed.0.tsv();
            let rows = tsv.lines().filter(|row| row.starts_with("5\t")).count();
            assert_eq!(rows, words, "a row a word");
        }
        op.per(Per::Pages(20));
        op.iter(move || black_box(boxed.written()));
    });

    // FT-22.6: a text index built from the text of a hundred pages, a third
    // of A4 each way so that reading them stays inside the window, and a
    // table of typed queries answered from one built beforehand.
    let third_size = LazyCell::new(|| {
        pages(
            inputs::store().bytes("dense-third-100.pdf", || inputs::dense_part(100, 0, 3)),
            100,
        )
    });
    group.operation("build a text index of 100 third-size pages", |op| {
        #[cfg(not(tinker_planning_baseline))]
        {
            let index = Index::of(&third_size);
            let words = index.0.word_count(DocumentId(0)).expect("its document");
            assert!(words > 10_000, "{words} words indexed");
        }
        op.per(Per::Pages(100));
        op.iter(|| black_box(Index::of(&third_size)));
    });
    group.operation("answer a query table from a text index", |op| {
        let index = Index::of(&third_size);
        #[cfg(not(tinker_planning_baseline))]
        for query in queries() {
            let hits = index.0.query(&query).expect("a query").len();
            assert!(hits > 0, "{query:?} finds nothing");
        }
        op.per(Per::Pages(60 * 100));
        op.iter(move || {
            for _ in 0..60 {
                black_box(index.answers());
            }
        });
    });

    // The two searches phase by phase, each phase a call at a time as its
    // search's operation makes them: five over the 100 pages for the plain
    // search, two for the whole-word one.
    group.operation("plain prebuilt search, folding and joining", |op| {
        op.per(Per::Pages(500));
        op.iter(|| {
            let mut folded = 0usize;
            for _ in 0..5 {
                for text in prebuilt.iter() {
                    folded += fold_and_join(text, inputs::PHRASE, &lowercase);
                }
            }
            black_box(folded)
        });
    });
    group.operation("plain prebuilt search, find and its restarts", |op| {
        op.per(Per::Pages(500));
        op.iter(|| {
            let mut found = 0usize;
            for _ in 0..5 {
                for line in plain.lines() {
                    found += find_hits(&line.joined, &plain.needle, None).len();
                }
            }
            black_box(found)
        });
    });
    group.operation("plain prebuilt search, mapping hits to glyphs", |op| {
        op.per(Per::Pages(500));
        op.iter(|| {
            let mut mapped = 0usize;
            for _ in 0..5 {
                for line in plain.lines() {
                    mapped += map_hits(line).len();
                }
            }
            black_box(mapped)
        });
    });
    group.operation("unaccented whole-word search, folding and joining", |op| {
        op.per(Per::Pages(200));
        op.iter(|| {
            let mut folded = 0usize;
            for _ in 0..2 {
                for text in prebuilt.iter() {
                    folded += fold_and_join(text, inputs::UNACCENTED, &unaccent);
                }
            }
            black_box(folded)
        });
    });
    group.operation(
        "unaccented whole-word search, UAX 29 word boundaries",
        |op| {
            op.per(Per::Pages(200));
            op.iter(|| {
                let mut bounded = 0usize;
                for _ in 0..2 {
                    for line in unaccented_lines.lines() {
                        bounded += black_box(word_boundaries(&line.joined)).len();
                    }
                }
                black_box(bounded)
            });
        },
    );
    group.operation(
        "unaccented whole-word search, find and its restarts",
        |op| {
            op.per(Per::Pages(200));
            op.iter(|| {
                let mut found = 0usize;
                for _ in 0..2 {
                    for line in unaccented_lines.lines() {
                        let boundaries = Some(line.boundaries.as_slice());
                        found +=
                            find_hits(&line.joined, &unaccented_lines.needle, boundaries).len();
                    }
                }
                black_box(found)
            });
        },
    );
    group.operation(
        "unaccented whole-word search, mapping hits to glyphs",
        |op| {
            op.per(Per::Pages(200));
            op.iter(|| {
                let mut mapped = 0usize;
                for _ in 0..2 {
                    for line in unaccented_lines.lines() {
                        mapped += map_hits(line).len();
                    }
                }
                black_box(mapped)
            });
        },
    );

    // The same text through the CLI, one child a call: plain text with a
    // form feed after every page, and the structured text as JSON.
    group.operation("text of 5 dense pages, CLI", |op| {
        let dense_pdf: &Path = &dense_pdf;
        let dense_text = Cli::new("text-dense-5");
        let ran = dense_text.clone();
        op.per(Per::Pages(5));
        op.iter(move || dense_text.run(&[&"text", &dense_pdf]));
        op.after(move || {
            assert_eq!(ran.stdout().matches('\u{c}').count(), 5);
            assert_eq!(
                ran.stdout().matches(inputs::PHRASE).count(),
                5,
                "every dense page's phrase"
            );
        });
    });
    group.operation("text of 1000 small pages, CLI", |op| {
        let small_1000_pdf = inputs::store().file("small-1000.pdf", || small_1000.to_vec());
        let small_text = Cli::new("text-small-1000");
        let ran = small_text.clone();
        op.per(Per::Pages(2 * 1000));
        op.iter(move || {
            for _ in 0..2 {
                small_text.run(&[&"text", &small_1000_pdf]);
            }
        });
        op.after(move || assert_eq!(ran.stdout().matches('\u{c}').count(), 1000));
    });
    group.operation("text of 4000 small pages, CLI", |op| {
        let small_4000_pdf = inputs::store().file("small-4000.pdf", || small_4000.to_vec());
        let more_text = Cli::new("text-small-4000");
        let ran = more_text.clone();
        op.per(Per::Pages(4000));
        op.iter(move || more_text.run(&[&"text", &small_4000_pdf]));
        op.after(move || assert_eq!(ran.stdout().matches('\u{c}').count(), 4000));
    });
    group.operation("structured JSON of 5 pages, CLI", |op| {
        let dense_pdf: &Path = &dense_pdf;
        let json = Cli::new("text-json-5");
        let ran = json.clone();
        op.per(Per::Pages(5));
        op.iter(move || json.run(&[&"text", &dense_pdf, &"--json"]));
        op.after(move || {
            let written = ran.stdout();
            assert!(written.starts_with("{\"format\":\"tinker-pdf/text\""));
            assert_eq!(
                written.matches("{\"index\":").count(),
                5,
                "the JSON's pages"
            );
        });
    });

    group.finish();
}

/// The pages the document opened from `bytes` holds [`inputs::BOOKEND`] on, as
/// a search of it finds them from its start.
#[cfg(not(tinker_planning_baseline))]
fn first_to_last(bytes: &Arc<[u8]>) -> Vec<u32> {
    let doc = Document::open(Arc::clone(bytes)).expect("it opens");
    let search = doc.search(inputs::BOOKEND, &DocumentSearchOptions::default());
    search.map(|hit| page_of(&hit)).collect()
}

/// The same pages, as the search finds them from the document's end back.
#[cfg(not(tinker_planning_baseline))]
fn last_to_first(bytes: &Arc<[u8]>) -> Vec<u32> {
    let doc = Document::open(Arc::clone(bytes)).expect("it opens");
    let mut search = doc.search(inputs::BOOKEND, &DocumentSearchOptions::default());
    search.seek(SearchPosition::end());
    std::iter::from_fn(|| search.previous())
        .map(|hit| page_of(&hit))
        .collect()
}

/// The page a hit of the page text is on.
#[cfg(not(tinker_planning_baseline))]
fn page_of(hit: &SearchHit) -> u32 {
    match &hit.place {
        HitPlace::Pages(pages) => pages[0].page,
        other => panic!("a hit in the page text, not {other:?}"),
    }
}

/// The planning baseline searches a page at a time and no document: its arms
/// read and search every page for the same words, in order and in reverse.
#[cfg(tinker_planning_baseline)]
fn first_to_last(bytes: &Arc<[u8]>) -> Vec<u32> {
    let doc = Document::open(Arc::clone(bytes)).expect("it opens");
    (0..doc.page_count())
        .filter(|&index| holds_bookend(&doc, index))
        .collect()
}

#[cfg(tinker_planning_baseline)]
fn last_to_first(bytes: &Arc<[u8]>) -> Vec<u32> {
    let doc = Document::open(Arc::clone(bytes)).expect("it opens");
    (0..doc.page_count())
        .rev()
        .filter(|&index| holds_bookend(&doc, index))
        .collect()
}

/// Whether the page's own search finds the words on page `index`.
#[cfg(tinker_planning_baseline)]
fn holds_bookend(doc: &Document, index: u32) -> bool {
    let page = doc.page(index).expect("a page");
    !page.text().search(inputs::BOOKEND).is_empty()
}

/// The patterns the pattern search finds, each a construct family of the
/// syntax (`docs/design/regex-search.md`, "The syntax") and written to hit the
/// dense pages' text.
const PATTERNS: [(&str, &str); 9] = [
    (
        "literals, escaped and by code point",
        r"cr\x{E8}me br\xFBl\xE9e\;",
    ),
    ("any character", "q.ick"),
    ("a class", "[jq]u[a-z]"),
    ("the shorthands", r"\w\W\d\d\d\d\s"),
    ("the line anchors", r"^the .*;$"),
    ("a word boundary", r"\bfox\b"),
    (
        "alternation in a group",
        "(?:quick|brown|lazy) (fox|brown|dog)",
    ),
    ("greedy repetition", "e{2}[a-z]*"),
    ("lazy repetition", "quick.*?over"),
];

/// [`PATTERNS`], read.
#[cfg(not(tinker_planning_baseline))]
struct Patterns(Vec<SearchPattern>);

#[cfg(not(tinker_planning_baseline))]
impl Patterns {
    fn read() -> Patterns {
        Patterns(
            PATTERNS
                .into_iter()
                .map(|(family, pattern)| {
                    SearchPattern::parse(pattern)
                        .unwrap_or_else(|error| panic!("{family}, `{pattern}`: {error:?}"))
                })
                .collect(),
        )
    }

    /// How many hits the pattern at `index` has on a page's text.
    fn hits(&self, text: &TextPage, index: usize) -> usize {
        text.search_pattern(&self.0[index], &SearchOptions::default())
            .len()
    }
}

/// The planning baseline reads no pattern: its arm searches the same text for
/// the phrase, once for each of [`PATTERNS`].
#[cfg(tinker_planning_baseline)]
struct Patterns;

#[cfg(tinker_planning_baseline)]
impl Patterns {
    fn read() -> Patterns {
        Patterns
    }

    /// How many hits the phrase has on a page's text.
    fn hits(&self, text: &TextPage, _index: usize) -> usize {
        text.search(inputs::PHRASE).len()
    }
}

/// The two points of a drag.
type Drag = ((f64, f64), (f64, f64));

/// The drag across a page's text, from the upper left corner of its first
/// character to the lower right one of its last.
fn across(text: &TextPage) -> Drag {
    let lines = text.lines();
    let first = lines.first().and_then(|line| line.chars.first());
    let last = lines.last().and_then(|line| line.chars.last());
    (
        first.expect("a character").quad.ul,
        last.expect("a character").quad.lr,
    )
}

/// What `drag` selects of a page's text, copied: the characters nearest its
/// two points and every one between them, a quad for each line.
#[cfg(not(tinker_planning_baseline))]
fn selected(text: &TextPage, (from, to): Drag) -> String {
    let selection = text.select(from, to, Snap::Character).expect("a selection");
    let copied = text.selection_text(&selection);
    black_box(selection);
    copied
}

/// The planning baseline selects nothing: its arm writes the page's text, as
/// copying the whole page gives it.
#[cfg(tinker_planning_baseline)]
fn selected(text: &TextPage, _drag: Drag) -> String {
    text.plain_text().trim_end().to_string()
}

/// A document's words with their boxes, at 300 pixels an inch.
#[cfg(not(tinker_planning_baseline))]
struct Boxed(WordBoxes);

#[cfg(not(tinker_planning_baseline))]
impl Boxed {
    fn of(bytes: &Arc<[u8]>) -> Boxed {
        let doc = Document::open(Arc::clone(bytes)).expect("it opens");
        Boxed(doc.word_boxes(&WordBoxOptions::at_dpi(300.0)))
    }

    /// The words written as TSV, bbox HTML, hOCR, ALTO and a PAGE document a
    /// page. How many bytes.
    fn written(&self) -> usize {
        let alto = self.0.alto().expect("pages");
        let pages: usize = self.0.page_xml().iter().map(String::len).sum();
        let others = [self.0.tsv(), self.0.bbox_html(), self.0.hocr(), alto];
        pages + others.iter().map(String::len).sum::<usize>()
    }
}

/// The planning baseline boxes no words: its arm writes the pages' text, read
/// beforehand, in the three structured formats it has.
#[cfg(tinker_planning_baseline)]
struct Boxed(Vec<(PageFrame, TextPage)>);

#[cfg(tinker_planning_baseline)]
impl Boxed {
    fn of(bytes: &Arc<[u8]>) -> Boxed {
        let doc = Document::open(Arc::clone(bytes)).expect("it opens");
        let read = |page: &Page| (page.text_frame(), page.text());
        Boxed(doc.pages().iter().map(read).collect())
    }

    fn written(&self) -> usize {
        let formats = [TextFormat::Json, TextFormat::Xml, TextFormat::Html];
        let written = formats.map(|format| {
            let mut writer = TextWriter::new(format);
            for (frame, text) in &self.0 {
                writer.page(frame, text);
            }
            writer.finish().len()
        });
        written.iter().sum()
    }
}

/// The queries the index answers: a term, a phrase, each boolean operator, a
/// proximity of terms and of a phrase, and error-tolerant terms alone and
/// composed, over the words the dense pages are drawn from.
#[cfg(not(tinker_planning_baseline))]
fn queries() -> Vec<Query> {
    let term = |word: &str| Query::Term(word.to_string());
    let phrase =
        |words: &[&str]| Query::Phrase(words.iter().map(|word| (*word).to_string()).collect());
    let fuzzy = |word: &str, distance: u8| Query::Fuzzy {
        term: word.to_string(),
        distance,
    };
    let near = |left: Query, right: Query, within: u32| Query::Near {
        left: Box::new(left),
        right: Box::new(right),
        within,
    };
    vec![
        term("page"),
        phrase(&["quick", "brown", "fox"]),
        Query::And(vec![term("reader"), term("order")]),
        Query::Or(vec![term("line"), term("glyph"), term("naïve")]),
        Query::Not {
            include: Box::new(term("about")),
            exclude: Box::new(term("their")),
        },
        near(term("page"), term("line"), 5),
        near(phrase(&["quick", "brown"]), term("the"), 3),
        fuzzy("readr", 1),
        fuzzy("whcih", 2),
        Query::And(vec![fuzzy("glyp", 1), term("which")]),
    ]
}

/// An index of one document's pages, and the queries asked of it.
#[cfg(not(tinker_planning_baseline))]
struct Index(TextIndex, Vec<Query>);

#[cfg(not(tinker_planning_baseline))]
impl Index {
    /// The document opened from `bytes` and every word of it indexed.
    fn of(bytes: &Arc<[u8]>) -> Index {
        let doc = Document::open(Arc::clone(bytes)).expect("it opens");
        let mut index = TextIndex::new(&IndexOptions::default());
        index.add(&doc).expect("the document is indexed");
        Index(index, queries())
    }

    /// How many hits the table has.
    fn answers(&self) -> usize {
        let answered = self.1.iter().map(|query| self.0.query(query));
        answered.map(|hits| hits.expect("a query").len()).sum()
    }
}

/// The planning baseline has no index: its arm reads the text an index is
/// built from, and answers the table's phrase alone, by searching each page.
#[cfg(tinker_planning_baseline)]
struct Index(Vec<TextPage>);

#[cfg(tinker_planning_baseline)]
impl Index {
    fn of(bytes: &Arc<[u8]>) -> Index {
        let doc = Document::open(Arc::clone(bytes)).expect("it opens");
        Index(doc.pages().iter().map(|page| page.text()).collect())
    }

    fn answers(&self) -> usize {
        let found = self.0.iter().map(|text| text.search(inputs::PHRASE).len());
        found.sum()
    }
}

/// `count` dense pages, their face asserted embedded.
fn dense_pages(count: u32) -> Arc<[u8]> {
    let dense = pages(
        inputs::store().bytes(&format!("dense-{count}.pdf"), || {
            inputs::dense(count as usize, 0)
        }),
        count,
    );
    let held = Document::open(Arc::clone(&dense)).expect("it opens");
    assert!(
        held.fonts()
            .iter()
            .any(|font| font.name == "LiberationSerif" && font.program.is_some()),
        "the dense pages embed their face"
    );
    dense
}

/// `small(count)`, which opens to its pages.
fn small_pages(count: u32) -> Arc<[u8]> {
    pages(
        inputs::store().bytes(&format!("small-{count}.pdf"), || {
            inputs::small(count as usize)
        }),
        count,
    )
}

/// `bytes`, which open to `count` pages.
fn pages(bytes: Vec<u8>, count: u32) -> Arc<[u8]> {
    let bytes: Arc<[u8]> = bytes.into();
    let doc = Document::open(Arc::clone(&bytes)).expect("it opens");
    assert_eq!(doc.page_count(), count, "the input's pages");
    bytes
}

/// `TextPage::search`'s fold: `str::to_lowercase`, which is lower-casing and
/// not Unicode case folding.
fn lowercase(text: &str) -> String {
    text.to_lowercase()
}

/// `TextPage::search_with`'s fold for a case- and diacritic-insensitive
/// search: lower-cased, then `fold_diacritics`.
fn unaccent(text: &str) -> String {
    fold_diacritics(&text.to_lowercase())
}

/// The first phase of a search of one page, as every call makes it: the
/// needle folded, then each line's glyph texts folded one by one, so that a
/// hit maps back to the glyphs it covers, and joined.
fn fold_and_join(text: &TextPage, needle: &str, fold: &impl Fn(&str) -> String) -> usize {
    let mut folded = black_box(fold(needle)).len();
    for line in text.lines() {
        let pieces: Vec<String> = line.chars.iter().map(|c| fold(&c.text)).collect();
        let joined: String = pieces.concat();
        folded += black_box(&pieces).len() + black_box(&joined).len();
    }
    folded
}

/// The third phase on one line: `str::find` from each restart. A hit
/// resumes the search past itself; where `boundaries` holds the line's UAX
/// #29 word boundaries, a candidate that does not begin and end on two of
/// them is no hit and resumes the search one character on, since it may
/// overlap one that is. The byte range of each hit.
fn find_hits(joined: &str, needle: &str, boundaries: Option<&[usize]>) -> Vec<(usize, usize)> {
    let mut hits = Vec::new();
    let mut from = 0usize;
    while let Some(found) = joined.get(from..).and_then(|s| s.find(needle)) {
        let start = from + found;
        let end = start + needle.len();
        let whole = boundaries.is_none_or(|boundaries| {
            boundaries.binary_search(&start).is_ok() && boundaries.binary_search(&end).is_ok()
        });
        if whole {
            hits.push((start, end));
            from = end;
        } else {
            from = start
                + joined
                    .get(start..)
                    .and_then(|s| s.chars().next())
                    .map_or(1, char::len_utf8);
        }
        if from >= joined.len() {
            break;
        }
    }
    hits
}

/// The last phase on one line: each hit's byte range walked back to the
/// glyphs it covers from the line's start, and the quad over them.
fn map_hits(line: &Searched<'_>) -> Vec<Quad> {
    let mut quads = Vec::new();
    for &(start, end) in &line.hits {
        let mut at = 0usize;
        let mut first = None;
        let mut last = None;
        for (i, piece) in line.pieces.iter().enumerate() {
            let next = at + piece.len();
            if first.is_none() && next > start {
                first = Some(i);
            }
            if at < end {
                last = Some(i);
            }
            at = next;
        }
        if let (Some(a), Some(b)) = (first, last) {
            if let Some(quad) = span_quad(line.line, a, b) {
                quads.push(quad);
            }
        }
    }
    quads
}

/// The quad over glyphs `a..=b` of `line`, as the content crate makes one
/// for a hit: its left edge from whichever of the two ends starts first along
/// the first's baseline, so a right-to-left line in logical order gives a
/// quad the right way out.
fn span_quad(line: &TextLine, a: usize, b: usize) -> Option<Quad> {
    let mut first = line.chars.get(a)?;
    let mut last = line.chars.get(b)?;
    let (ux, uy) = (
        first.quad.lr.0 - first.quad.ll.0,
        first.quad.lr.1 - first.quad.ll.1,
    );
    let along = |p: (f64, f64)| p.0 * ux + p.1 * uy;
    if along(last.quad.lr) < along(first.quad.ll) {
        std::mem::swap(&mut first, &mut last);
    }
    Some(Quad {
        ul: first.quad.ul,
        ll: first.quad.ll,
        ur: last.quad.ur,
        lr: last.quad.lr,
    })
}

/// One line of a prebuilt page as a search reads it: its glyph texts
/// folded, joined, the joined text's UAX #29 boundaries where the search is
/// whole-word, and the byte range of each hit.
struct Searched<'p> {
    line: &'p TextLine,
    pieces: Vec<String>,
    joined: String,
    boundaries: Vec<usize>,
    hits: Vec<(usize, usize)>,
}

/// Every line of the 100 pages as one search reads it, and its needle
/// folded.
struct Prepared<'p> {
    needle: String,
    pages: Vec<Vec<Searched<'p>>>,
}

impl<'p> Prepared<'p> {
    /// `pages` read for `needle` by the phases in turn, folding as `fold`
    /// does and holding hits to word boundaries where `whole_word` says, and
    /// asserted to find on every page exactly the quads `search` finds there:
    /// the phases are the search, split.
    fn of(
        pages: &'p [TextPage],
        needle: &str,
        fold: &impl Fn(&str) -> String,
        whole_word: bool,
        search: impl Fn(&TextPage) -> Vec<Quad>,
    ) -> Prepared<'p> {
        let needle = fold(needle);
        let prepared: Vec<Vec<Searched<'p>>> = pages
            .iter()
            .map(|text| {
                text.lines()
                    .into_iter()
                    .map(|line| {
                        let pieces: Vec<String> =
                            line.chars.iter().map(|c| fold(&c.text)).collect();
                        let joined = pieces.concat();
                        let boundaries = if whole_word {
                            word_boundaries(&joined)
                        } else {
                            Vec::new()
                        };
                        let hits =
                            find_hits(&joined, &needle, whole_word.then_some(&boundaries[..]));
                        Searched {
                            line,
                            pieces,
                            joined,
                            boundaries,
                            hits,
                        }
                    })
                    .collect()
            })
            .collect();
        for (index, (text, lines)) in pages.iter().zip(&prepared).enumerate() {
            let quads: Vec<Quad> = lines.iter().flat_map(map_hits).collect();
            assert!(!quads.is_empty(), "page {index} holds `{needle}`");
            assert_eq!(
                quads,
                search(text),
                "page {index}: the phases find the quads the search finds"
            );
        }
        Prepared {
            needle,
            pages: prepared,
        }
    }

    /// Every line of every page, in order.
    fn lines(&self) -> impl Iterator<Item = &Searched<'p>> {
        self.pages.iter().flatten()
    }
}

/// The document opened from `bytes`, and every page's text read, by index,
/// as `tpdf text` reads it.
fn every_page_text(bytes: &Arc<[u8]>) -> usize {
    every_page_read(bytes, Page::text)
}

/// [`every_page_text`], each page's text read by `read`.
fn every_page_read(bytes: &Arc<[u8]>, read: impl Fn(&Page) -> TextPage) -> usize {
    let doc = Document::open(Arc::clone(bytes)).expect("it opens");
    let mut length = 0usize;
    for index in 0..doc.page_count() {
        if let Some(page) = doc.page(index) {
            length += read(&page).plain_text().len();
        }
    }
    length
}

/// The document opened from `bytes`, its pages' text model read and written as
/// JSON, vector blocks and all.
#[cfg(not(tinker_planning_baseline))]
fn model_json(bytes: &Arc<[u8]>) -> usize {
    let doc = Document::open(Arc::clone(bytes)).expect("it opens");
    let model = doc.text_model(0..doc.page_count(), &ModelOptions::default());
    model.write(TextFormat::Json).len()
}

/// The planning baseline has no text model: its arm writes the same pages'
/// text as JSON, as `structured JSON of 5 pages` writes the plain ones'.
#[cfg(tinker_planning_baseline)]
fn model_json(bytes: &Arc<[u8]>) -> usize {
    structured_json(bytes)
}

/// The document opened from `bytes`, and every page's text written as JSON,
/// as `tpdf text --json` writes it.
fn structured_json(bytes: &Arc<[u8]>) -> usize {
    let doc = Document::open(Arc::clone(bytes)).expect("it opens");
    let mut writer = TextWriter::new(TextFormat::Json);
    let mut written = 0usize;
    for index in 0..doc.page_count() {
        if let Some(page) = doc.page(index) {
            writer.page(&page.text_frame(), &page.text());
            written += writer.take().len();
        }
    }
    written + writer.finish().len()
}

/// The document opened from `bytes` and its layout text written, as `tpdf
/// text --layout` writes it.
#[cfg(not(tinker_planning_baseline))]
fn laid_out(bytes: &Arc<[u8]>) -> usize {
    let doc = Document::open(Arc::clone(bytes)).expect("it opens");
    doc.layout_text(0..doc.page_count(), &LayoutOptions::default())
        .bytes
        .len()
}

/// The planning baseline lays no page out: its arm reads the plain text, the
/// operation the gate pairs this one with.
#[cfg(tinker_planning_baseline)]
fn laid_out(bytes: &Arc<[u8]>) -> usize {
    every_page_text(bytes)
}

/// The text of each annotation of the document's first page.
#[cfg(not(tinker_planning_baseline))]
fn annotation_text(doc: &Document) -> usize {
    let page = doc.page(0).expect("a page");
    (0..inputs::ANNOTATION_SUBTYPES.len())
        .map(|index| {
            let text = page.annotation_text(index).expect("an appearance");
            text.plain_text().len()
        })
        .sum()
}

/// The planning baseline reads no annotation's text: its arm reads the second
/// page, whose content draws the annotations' appearances.
#[cfg(tinker_planning_baseline)]
fn annotation_text(doc: &Document) -> usize {
    doc.page(1).expect("a page").text().plain_text().len()
}

/// The options that report each character with the box of its glyph's outline
/// (`docs/design/extraction-options.md`, option 6), the rest the defaults.
#[cfg(not(tinker_planning_baseline))]
fn outlined() -> TextOptions {
    TextOptions {
        boxes: CharBoxes::Outline,
        ..TextOptions::default()
    }
}

/// [`every_page_text`] under [`outlined`]'s options.
#[cfg(not(tinker_planning_baseline))]
fn every_page_outlined(bytes: &Arc<[u8]>) -> usize {
    every_page_read(bytes, |page| page.text_with(&outlined()))
}

/// The planning baseline has no box to choose: its arm reads the text with
/// its em boxes, the operation the gate pairs this one with.
#[cfg(tinker_planning_baseline)]
fn every_page_outlined(bytes: &Arc<[u8]>) -> usize {
    every_page_text(bytes)
}

criterion_group! {
    name = benches;
    config = support::config();
    targets = text
}
criterion_main!(benches);
