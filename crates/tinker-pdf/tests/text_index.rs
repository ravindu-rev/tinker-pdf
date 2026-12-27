//! The multi-document full-text index (ROADMAP row FT-22,
//! `docs/design/text-index.md`): its build — every word of each document's
//! text, as a document search reads it, posted at its position under its term
//! in the folds the options name — counted linear in the documents, and a
//! document it cannot read or that brings too many words refused whole; and
//! its typed queries — terms, phrases, AND, OR, NOT, proximity and terms
//! within an edit distance — each answered as a brute-force scan of the same
//! words answers it, the error-tolerant walk counted within the prefixes it
//! can accept.
//!
//! The expected words are worked out here from what `Page::text` reports,
//! `TextLine::words` on each line and the hyphen joins between lines, and
//! never from the index's own reading, so a word the index misplaces, drops
//! or invents fails against an answer it did not compute. The brute force
//! ([`brute`]) reads those words alone, every operator by its definition and
//! every candidate checked, and shares no code with the index's merges.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod written_support;

use std::collections::BTreeSet;

use tinker_pdf::{
    Document, DocumentId, Encryption, IndexError, IndexHit, IndexOptions, IndexedWord, PageQuads,
    Posting, Query, QueryError, SearchOptions, Stats, TextIndex, UnsearchedReason, WriteOptions,
    MAX_DOCUMENT_WORDS, MAX_EDIT_DISTANCE, MAX_PROXIMITY,
};
use tinker_pdf_content::{hyphen_join, Quad};
use tinker_pdf_cos::build::DocumentBuilder;

/// `line` as a PDF literal string's body in `WinAnsiEncoding`: ASCII as it
/// is, a Latin-1 letter by its code as an octal escape (`\351` is `é`).
fn escape(line: &str) -> String {
    let mut out = String::new();
    for c in line.chars() {
        match c {
            '\\' | '(' | ')' => {
                out.push('\\');
                out.push(c);
            }
            ' '..='~' => out.push(c),
            '\u{A0}'..='\u{FF}' => out.push_str(&format!("\\{:03o}", u32::from(c))),
            other => panic!("{other:?} is no character this fixture's encoding draws"),
        }
    }
    out
}

/// A document of Helvetica pages, held to the validate-on-save helper: each
/// page its blocks, each block its lines, the lines of a block 14 points
/// apart at 12 points and the blocks 60 apart, far enough for the reader to
/// part them.
fn helvetica(label: &str, pages: &[&[&[&str]]]) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    for blocks in pages {
        let mut content = String::from("BT /F0 12 Tf ");
        let mut y = 760.0;
        for block in *blocks {
            for line in *block {
                content.push_str(&format!("1 0 0 1 40 {y} Tm ({}) Tj ", escape(line)));
                y -= 14.0;
            }
            y -= 46.0;
        }
        content.push_str("ET");
        builder.add_page(612.0, 792.0, |page| page.raw(content.as_bytes()));
    }
    let bytes = builder.finish();
    written_support::authored(label, &bytes)
}

/// One word as the index should keep it, worked out from `TextLine::words`.
#[derive(Debug)]
struct Expected {
    page: u32,
    /// The run it is in: 0 throughout with the default options, and a run a
    /// block with `keep_paragraphs`.
    run: u32,
    text: String,
    quads: Vec<PageQuads>,
    /// The box `TextLine::words` gives it, for a word on one line that no
    /// hyphen join touches.
    word_quad: Option<Quad>,
}

/// A word of one line: its page, its text, the glyphs it covers and the box
/// `TextLine::words` gives it.
struct LineWord {
    page: u32,
    text: String,
    first: usize,
    last: usize,
    quad: Quad,
}

/// Every word of `doc` as an index with the default options reads it: each
/// line's `TextLine::words`, in page, block and line order, every line joined
/// to the next with text, and a word a hyphen join breaks at a line's end —
/// `hyphen_join`'s rule, between a line and the next line with text, across
/// blocks and pages — mended with the first word of that line: one word, its
/// text the two halves', boxed on each line from its first glyph to its last,
/// the hyphen the join removed among them.
fn expected_words(doc: &Document) -> Vec<Expected> {
    expected_words_with(doc, false)
}

/// [`expected_words`], read with `keep_paragraphs` as an index with that
/// option reads it where it is set: every block's end, and so every page's,
/// a boundary no hyphen join crosses, and each block its own run.
fn expected_words_with(doc: &Document, keep_paragraphs: bool) -> Vec<Expected> {
    // Every line with text, in order, with its page and its block there.
    let mut lines = Vec::new();
    for index in 0..doc.page_count() {
        let text = doc.page(index).expect("a page").text();
        for (block_at, block) in text.blocks().iter().enumerate() {
            for line in &block.lines {
                if line.chars.iter().any(|c| !c.text.trim().is_empty()) {
                    lines.push((index, block_at, line.clone()));
                }
            }
        }
    }
    let mut out: Vec<Expected> = Vec::new();
    // The word a hyphen broke at the end of the line before, waiting for its
    // second half.
    let mut broken: Option<Expected> = None;
    let mut run = 0u32;
    for (at, (page, block, line)) in lines.iter().enumerate() {
        let one_run =
            |other: &(u32, usize, _)| !keep_paragraphs || (other.0, other.1) == (*page, *block);
        if at > 0 && !lines.get(at - 1).is_some_and(one_run) {
            run += 1;
        }
        let words: Vec<LineWord> = line
            .words()
            .into_iter()
            .map(|word| LineWord {
                page: *page,
                text: word.text,
                first: word.chars.start,
                last: word.chars.end - 1,
                quad: word.quad,
            })
            .collect();
        let next = lines
            .get(at + 1)
            .filter(|next| one_run(next))
            .map(|(_, _, next)| next.text.as_str());
        let joins = hyphen_join(&line.text, next).is_some();
        // The hyphen the join removes: the line's last glyph that is not
        // white space, boxed with the half before it.
        let hyphen = line
            .chars
            .iter()
            .rposition(|c| !c.text.trim().is_empty())
            .expect("a line with text");
        let count = words.len();
        for (i, word) in words.into_iter().enumerate() {
            let last = if joins && i + 1 == count {
                hyphen
            } else {
                word.last
            };
            let quad = line.span_quad(word.first, last).expect("its glyphs");
            // The line's first word finishes the word the line before broke.
            let half = if i == 0 { broken.take() } else { None };
            if let Some(mut half) = half {
                half.text.push_str(&word.text);
                half.word_quad = None;
                match half.quads.last_mut() {
                    Some(on) if on.page == word.page => on.quads.push(quad),
                    _ => half.quads.push(PageQuads {
                        page: word.page,
                        quads: vec![quad],
                    }),
                }
                if joins && count == 1 {
                    broken = Some(half);
                } else {
                    out.push(half);
                }
                continue;
            }
            let joined = joins && i + 1 == count;
            let whole = Expected {
                page: word.page,
                run,
                text: word.text,
                quads: vec![PageQuads {
                    page: word.page,
                    quads: vec![quad],
                }],
                word_quad: (!joined).then_some(word.quad),
            };
            if joins && i + 1 == count {
                broken = Some(whole);
            } else {
                out.push(whole);
            }
        }
    }
    out.extend(broken);
    out
}

/// The two documents `every_word_is_posted_at_its_position` indexes: words
/// repeated within and across them, in any case, a word hyphenated across a
/// line and one across a page break, punctuation and numbers between words,
/// two blocks on a page, and an empty page.
fn posted_documents() -> [Document; 2] {
    [
        helvetica(
            "the first indexed document",
            &[
                &[
                    &["The quick brown fox jumps", "over the lazy dog's back, and"],
                    &[
                        "a second block: 3.14 and can't, then a docu-",
                        "ment broken here",
                    ],
                ],
                &[&["and the end of the first page-"]],
                &[&["break where the fox and THE dog meet"]],
            ],
        ),
        helvetica(
            "the second indexed document",
            &[
                &[&["the quick dog", "and the slow fox"]],
                &[],
                &[&["e.g. well-known words, the end."]],
            ],
        ),
    ]
}

/// **Every word is posted at its position**: two documents indexed with the
/// default options, and every word `TextLine::words` and the hyphen joins
/// give is in the index at its ordinal — its page, its text as the page
/// states it, its run and a quad for each line it lies on, the quad
/// `TextLine::span_quad` gives its glyphs — and posted under its folded term
/// at exactly the positions that term has, in document and position order;
/// and the dictionary is every term, sorted.
#[test]
fn every_word_is_posted_at_its_position() {
    let documents = posted_documents();
    let options = IndexOptions::default();
    let mut index = TextIndex::new(&options);
    let mut expected = Vec::new();
    for (at, document) in documents.iter().enumerate() {
        let id = index.add(document).expect("a readable document");
        assert_eq!(id, DocumentId(at as u32), "ids count from 0 in order");
        expected.push(expected_words(document));
    }
    assert_eq!(index.documents(), 2);

    // The joins are there to be read: a word mended across a line and one
    // across a page break.
    let first = &expected[0];
    let texts: Vec<&str> = first.iter().map(|word| word.text.as_str()).collect();
    assert!(texts.contains(&"document"), "{texts:?}");
    let mended = first
        .iter()
        .find(|word| word.text == "pagebreak")
        .expect("the word broken across a page");
    assert_eq!(
        mended.quads.iter().map(|on| on.page).collect::<Vec<_>>(),
        [1, 2],
        "boxed on both pages"
    );

    let fold = |text: &str| options.search.fold(text);
    let mut postings: std::collections::BTreeMap<String, Vec<Posting>> = Default::default();
    for (at, words) in expected.iter().enumerate() {
        let document = DocumentId(at as u32);
        assert_eq!(
            index.word_count(document),
            Some(words.len() as u32),
            "document {at}'s words"
        );
        for (position, word) in words.iter().enumerate() {
            let position = position as u32;
            assert_eq!(
                index.word(document, position),
                Some(IndexedWord {
                    position,
                    page: word.page,
                    run: word.run,
                    text: word.text.clone(),
                    quads: word.quads.clone(),
                }),
                "document {at}, position {position}"
            );
            postings.entry(fold(&word.text)).or_default().push(Posting {
                document,
                page: word.page,
                position,
            });
        }
        assert_eq!(index.word(document, words.len() as u32), None);
    }
    for (term, at) in &postings {
        assert_eq!(&index.postings(term), at, "{term:?}");
    }
    // A term is found by any spelling that folds to it, and nothing else is.
    assert_eq!(index.postings("THE"), postings["the"]);
    assert!(
        index.postings("the quick").is_empty(),
        "two words are no term"
    );
    assert!(
        index.postings("docu").is_empty(),
        "half a mended word is none"
    );
    assert!(index.postings("").is_empty());
    assert_eq!(
        index.terms(),
        postings.keys().cloned().collect::<Vec<_>>(),
        "the dictionary is every term, sorted"
    );
    assert_eq!(index.word(DocumentId(2), 0), None, "no third document");
}

/// **Folding follows the options the index was built with**: one page of
/// words that differ in case and in accents, indexed in each of the four
/// folds, has as its terms exactly its words folded by those options, and a
/// word is found by every spelling its fold takes to it and by no other.
#[test]
fn folding_follows_the_options_the_index_was_built_with() {
    let document = helvetica(
        "words in every case and accent",
        &[&[&[
            "R\u{e9}sum\u{e9} resume RESUME Resume",
            "caf\u{e9} CAF\u{c9} cafe na\u{ef}ve",
        ]]],
    );
    let words: Vec<String> = expected_words(&document)
        .into_iter()
        .map(|word| word.text)
        .collect();
    assert_eq!(words.len(), 8);
    let folds = [(false, false), (true, false), (false, true), (true, true)];
    for (case_sensitive, diacritic_insensitive) in folds {
        let search = SearchOptions {
            case_sensitive,
            diacritic_insensitive,
            ..SearchOptions::default()
        };
        let options = IndexOptions {
            search,
            ..IndexOptions::default()
        };
        let mut index = TextIndex::new(&options);
        let id = index.add(&document).expect("readable");
        let label = format!("case {case_sensitive}, diacritics ignored {diacritic_insensitive}");

        let mut terms: Vec<String> = words.iter().map(|word| search.fold(word)).collect();
        terms.sort();
        terms.dedup();
        assert_eq!(index.terms(), terms, "{label}");
        for (position, word) in words.iter().enumerate() {
            // Each word is found at every position whose word folds alike,
            // and keeps the text the page states.
            let at: Vec<u32> = words
                .iter()
                .enumerate()
                .filter(|(_, other)| search.fold(other) == search.fold(word))
                .map(|(other, _)| other as u32)
                .collect();
            let found: Vec<u32> = index.postings(word).iter().map(|p| p.position).collect();
            assert_eq!(found, at, "{word:?}, {label}");
            assert_eq!(
                index.word(id, position as u32).map(|kept| kept.text),
                Some(word.clone()),
                "{label}"
            );
        }
    }

    // The four folds named, so a fold that read the options wrong cannot
    // pass by matching itself.
    let terms = |case_sensitive, diacritic_insensitive| {
        let mut index = TextIndex::new(&IndexOptions {
            search: SearchOptions {
                case_sensitive,
                diacritic_insensitive,
                ..SearchOptions::default()
            },
            ..IndexOptions::default()
        });
        index.add(&document).expect("readable");
        index.terms()
    };
    assert_eq!(
        terms(false, false),
        [
            "cafe",
            "caf\u{e9}",
            "na\u{ef}ve",
            "resume",
            "r\u{e9}sum\u{e9}"
        ]
    );
    assert_eq!(
        terms(true, false),
        [
            "CAF\u{c9}",
            "RESUME",
            "Resume",
            "R\u{e9}sum\u{e9}",
            "cafe",
            "caf\u{e9}",
            "na\u{ef}ve",
            "resume"
        ]
    );
    assert_eq!(terms(false, true), ["cafe", "naive", "resume"]);
    assert_eq!(
        terms(true, true),
        ["CAFE", "RESUME", "Resume", "cafe", "naive", "resume"]
    );
}

/// The bound MS-01's A2 guard holds text extraction to: the work at four
/// times the input at most 1.1 times four times the work at the input
/// (`guards.rs`'s `A2_BOUND`).
const A2_BOUND: f64 = 1.1 * 4.0;

/// A PDF of `objects`, numbered from 1 in order, the first its catalog, with a
/// cross-reference table so that it opens without repair.
fn pdf(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A document whose pages are `contents`, each page drawing the content
/// stream its index names, in Helvetica: written object by object, so that a
/// thousand pages can share one stream.
fn shared_pages(contents: &[String], pages: &[usize]) -> Document {
    // 1 the catalog, 2 the page tree, 3 the font, then each content, then
    // each page.
    let first_page = 4 + contents.len();
    let kids: Vec<String> = (0..pages.len())
        .map(|at| format!("{} 0 R", first_page + at))
        .collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!(
            "<< /Type /Pages /Count {} /Kids [{}] >>",
            pages.len(),
            kids.join(" ")
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    for content in contents {
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
    }
    for &content in pages {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
             /Resources << /Font << /F0 3 0 R >> >> /Contents {} 0 R >>",
            4 + content
        ));
    }
    Document::open(pdf(&objects)).expect("the document opens")
}

/// `lines` as one content stream: a line each, 12 points apart, in Helvetica
/// at `size`.
fn content(lines: &[String], size: f64) -> String {
    let mut out = format!("BT /F0 {size} Tf ");
    let mut y = 780.0;
    for line in lines {
        out.push_str(&format!("1 0 0 1 10 {y} Tm ({line}) Tj "));
        y -= size * 1.2;
    }
    out.push_str("ET");
    out
}

/// `value` written in `digits` lower-case letters, base 26.
fn letters(mut value: usize, digits: usize) -> String {
    let mut out = vec![b'a'; digits];
    for slot in out.iter_mut().rev() {
        *slot = b'a' + (value % 26) as u8;
        value /= 26;
    }
    String::from_utf8(out).expect("ASCII")
}

/// One of the guard's documents: a page of eight lines of eight words, each
/// word document `at`'s own — three letters naming the document, two naming
/// the word — so that every document brings sixty-four terms of its own and
/// costs what every other does.
fn own_words(at: usize) -> Document {
    let lines: Vec<String> = (0..8)
        .map(|line| {
            (0..8)
                .map(|word| format!("{}{}", letters(at, 3), letters(line * 8 + word, 2)))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    shared_pages(&[content(&lines, 10.0)], &[0])
}

/// The work of indexing documents `0..count` of [`own_words`] into one index,
/// every addition's tally summed.
fn indexing_work(count: usize) -> Stats {
    let mut index = TextIndex::new(&IndexOptions::default());
    let mut total = Stats::default();
    for at in 0..count {
        let (added, stats) = index.add_counted(&own_words(at));
        added.expect("readable");
        total += stats;
    }
    assert_eq!(
        index.terms().len(),
        64 * count,
        "every document's own terms"
    );
    total
}

/// **Building the index is counted linear** (MS-01's guard suite): the work
/// of indexing `4n` generated one-page documents, each bringing sixty-four
/// words of its own, is at most A2's bound times the work of indexing `n` —
/// the dictionary grows with every document, and a term still costs its
/// length. One addition's own counts are what the design states: a word read
/// and a posting written a word, and a node entered a scalar value of each
/// distinct term, `2W + C` in all.
#[test]
fn building_the_index_is_counted_linear() {
    let mut index = TextIndex::new(&IndexOptions::default());
    let (added, one) = index.add_counted(&own_words(7));
    added.expect("readable");
    assert_eq!(
        (one.index_words, one.index_postings, one.index_term_steps),
        (64, 64, 64 * 5),
        "W words and postings, and C scalar values"
    );
    let plain = {
        let mut plain = TextIndex::new(&IndexOptions::default());
        plain.add(&own_words(7)).expect("readable");
        plain
    };
    assert_eq!(index, plain, "counting changes nothing it builds");

    let n = 40;
    let (small, large) = (indexing_work(n), indexing_work(4 * n));
    assert!(small.work() > 0, "indexing counted nothing");
    let ratio = large.work() as f64 / small.work() as f64;
    let each = |a: u64, b: u64| if a == 0 { 0.0 } else { b as f64 / a as f64 };
    let counters = format!(
        "words {:.2}, postings {:.2}, nodes {:.2}, page nodes {:.2}, streams {:.2}",
        each(small.index_words, large.index_words),
        each(small.index_postings, large.index_postings),
        each(small.index_term_steps, large.index_term_steps),
        each(small.page_nodes_visited, large.page_nodes_visited),
        each(small.streams_decoded, large.streams_decoded),
    );
    assert!(
        ratio <= A2_BOUND,
        "indexing: work {} over {} documents against {} over {n}, {ratio:.2}x, over \
         {A2_BOUND}; {counters}",
        large.work(),
        4 * n,
        small.work()
    );
    println!("guard-text-index: RAN {ratio:.2}x within {A2_BOUND}; {counters}");
}

/// **A document no password has opened is refused by name, the index
/// unchanged** (ruling 10): an encrypted document is
/// `Unreadable(PasswordRequired)` and leaves the index equal to what it was,
/// and is added once its password has opened it.
#[test]
fn an_unreadable_document_is_refused_with_the_index_unchanged() {
    let mut plain = DocumentBuilder::new();
    plain.add_base_font(b"F0", b"Helvetica");
    plain.add_page(612.0, 792.0, |page| {
        page.raw(b"BT /F0 12 Tf 40 700 Td (a locked secret) Tj ET")
    });
    let bytes = plain.finish();
    let open = written_support::authored("a page to encrypt", &bytes);
    let encrypted = open.editor().save(&WriteOptions {
        encryption: Some(Encryption {
            user_password: "secret".to_string(),
            owner_password: "owner".to_string(),
            permissions: -4,
            entropy: [0x3C; 48],
        }),
        ..WriteOptions::default()
    });
    written_support::rewritten(
        "a page encrypted with a user password",
        bytes.as_slice(),
        written_support::Locked {
            bytes: encrypted.clone(),
            key: written_support::Key::Password("secret"),
        },
    );

    let mut index = TextIndex::new(&IndexOptions::default());
    index
        .add(&helvetica(
            "a page already indexed",
            &[&[&["already here"]]],
        ))
        .expect("readable");
    let before = index.clone();
    let locked = Document::open(encrypted).expect("it opens");
    assert_eq!(
        index.add(&locked),
        Err(IndexError::Unreadable(UnsearchedReason::PasswordRequired))
    );
    assert_eq!(
        index, before,
        "a refused document leaves the index as it was"
    );
    let (refused, stats) = index.add_counted(&locked);
    assert!(refused.is_err());
    assert_eq!(stats, Stats::default(), "nothing read");
    assert_eq!(index, before);

    locked.authenticate("secret").expect("the user password");
    assert_eq!(index.add(&locked), Ok(DocumentId(1)));
    assert_eq!(index.postings("secret").len(), 1);
}

/// A `/ToUnicode` CMap naming each of a simple font's codes `A` and `B` the
/// text it stands for: `A` eight one-letter words, each followed by a space,
/// and `B` the one word `z`.
const EIGHT_WORDS: &str = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
     /CMapName /EightWords def /CMapType 2 def\n\
     1 begincodespacerange <00> <FF> endcodespacerange\n\
     2 beginbfchar\n\
     <41> <00610020006200200063002000640020006500200066002000670020006800200020>\n\
     <42> <007A>\n\
     endbfchar\n\
     endcmap CMapName currentdict /CMap defineresource pop end end";

/// A document of 1 024 pages that each draw one shared stream of sixteen
/// lines of thirty-two `A`s, eight words a glyph by [`EIGHT_WORDS`] — 4 096
/// words a page, `MAX_DOCUMENT_WORDS` in all — and a page that draws one `B`,
/// one word more. Eight words a glyph reach the cap in an eighth of the
/// glyphs a page of prose draws, and each of them is read as a ligature's
/// halves are: boxed by its glyph, which states the glyph's text.
fn past_the_cap() -> Document {
    let full = content(&vec!["A".repeat(32); 16], 6.0);
    let one = content(&["B".to_string()], 6.0);
    let pages = MAX_DOCUMENT_WORDS / 4_096 + 1;
    // 1 the catalog, 2 the page tree, 3 the font, 4 its CMap, 5 and 6 the
    // two contents, then each page.
    let kids: Vec<String> = (0..pages).map(|at| format!("{} 0 R", 7 + at)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!(
            "<< /Type /Pages /Count {pages} /Kids [{}] >>",
            kids.join(" ")
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /ToUnicode 4 0 R >>".to_string(),
    ];
    for stream in [EIGHT_WORDS, &full, &one] {
        objects.push(format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
        ));
    }
    for at in 0..pages {
        let content = if at + 1 == pages { 6 } else { 5 };
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
             /Resources << /Font << /F0 3 0 R >> >> /Contents {content} 0 R >>"
        ));
    }
    Document::open(pdf(&objects)).expect("the document opens")
}

/// **A document past `MAX_DOCUMENT_WORDS` is refused by name, the index
/// unchanged**: a document of one word more than the cap ([`past_the_cap`])
/// is `TooManyWords` and leaves the index equal to what it was, rather than
/// indexed in part, having read to the word past the cap and no further.
#[test]
fn a_document_past_the_word_cap_is_refused_with_the_index_unchanged() {
    assert_eq!(MAX_DOCUMENT_WORDS, 1 << 22);
    let document = past_the_cap();
    assert_eq!(document.page_count(), 1_025);
    let first = document.page(0).expect("a page").text();
    let line = &first.blocks()[0].lines[0];
    assert_eq!(line.words().len(), 32 * 8, "eight words a glyph");
    let last = document.page(1_024).expect("the last page").text();
    assert_eq!(last.blocks()[0].lines[0].text, "z");

    let mut index = TextIndex::new(&IndexOptions::default());
    index.add(&own_words(0)).expect("readable");
    let before = index.clone();
    let (refused, stats) = index.add_counted(&document);
    assert_eq!(refused, Err(IndexError::TooManyWords));
    assert_eq!(
        index, before,
        "a refused document leaves the index as it was"
    );
    assert_eq!(
        stats.index_words,
        MAX_DOCUMENT_WORDS as u64 + 1,
        "read to one word past the cap"
    );
    assert_eq!((stats.index_postings, stats.index_term_steps), (0, 0));
}

// ---- Queries ----------------------------------------------------------------

/// One word as the brute force reads it: its page, its run and its term.
struct Scanned {
    page: u32,
    run: u32,
    term: String,
}

/// The words of each of `documents` as an index built with `options` reads
/// them ([`expected_words_with`]), each with its term in the options' fold.
fn scanned(documents: &[Document], options: &IndexOptions) -> Vec<Vec<Scanned>> {
    documents
        .iter()
        .map(|document| {
            expected_words_with(document, options.keep_paragraphs)
                .into_iter()
                .map(|word| Scanned {
                    page: word.page,
                    run: word.run,
                    term: options.search.fold(&word.text),
                })
                .collect()
        })
        .collect()
}

/// A set of matches, each a document and its word positions in order: sorted
/// as hits come, by document, then by the positions compared as lists.
type Found = BTreeSet<(u32, Vec<u32>)>;

/// The answer to `query` over `words` worked out by brute force, each
/// operator by its definition (`docs/design/text-index.md`, "Queries"): every
/// position tried for a term and a phrase, every page of every document for
/// AND and NOT, and every pair of a left and a right match for NEAR, their
/// distance the least over every pair of their words.
fn brute(query: &Query, words: &[Vec<Scanned>], fold: &dyn Fn(&str) -> String) -> Found {
    let page =
        |document: u32, positions: &[u32]| words[document as usize][positions[0] as usize].page;
    let run = |document: u32, position: u32| words[document as usize][position as usize].run;
    let mut out = Found::new();
    match query {
        Query::Term(text) => {
            let term = fold(text);
            for (document, scanned) in words.iter().enumerate() {
                for (position, word) in scanned.iter().enumerate() {
                    if word.term == term {
                        out.insert((document as u32, vec![position as u32]));
                    }
                }
            }
        }
        Query::Phrase(texts) => {
            let terms: Vec<String> = texts.iter().map(|text| fold(text)).collect();
            for (document, scanned) in words.iter().enumerate() {
                let document = document as u32;
                for start in 0..scanned.len() {
                    let stands = terms.iter().enumerate().all(|(i, term)| {
                        scanned
                            .get(start + i)
                            .is_some_and(|word| &word.term == term)
                    });
                    if !stands {
                        continue;
                    }
                    let positions: Vec<u32> =
                        (start..start + terms.len()).map(|p| p as u32).collect();
                    let first = run(document, start as u32);
                    if positions.iter().all(|&p| run(document, p) == first) {
                        out.insert((document, positions));
                    }
                }
            }
        }
        Query::And(operands) => {
            let sets: Vec<Found> = operands
                .iter()
                .map(|operand| brute(operand, words, fold))
                .collect();
            for (document, scanned) in words.iter().enumerate() {
                let document = document as u32;
                let pages: BTreeSet<u32> = scanned.iter().map(|word| word.page).collect();
                for on in pages {
                    let mut all = BTreeSet::new();
                    let mut every = true;
                    for set in &sets {
                        let here: Vec<&Vec<u32>> = set
                            .iter()
                            .filter(|(d, positions)| *d == document && page(*d, positions) == on)
                            .map(|(_, positions)| positions)
                            .collect();
                        every &= !here.is_empty();
                        all.extend(here.into_iter().flatten().copied());
                    }
                    if every {
                        out.insert((document, all.into_iter().collect()));
                    }
                }
            }
        }
        Query::Or(operands) => {
            for operand in operands {
                out.extend(brute(operand, words, fold));
            }
        }
        Query::Not { include, exclude } => {
            let excluded: BTreeSet<(u32, u32)> = brute(exclude, words, fold)
                .iter()
                .map(|(d, positions)| (*d, page(*d, positions)))
                .collect();
            out = brute(include, words, fold)
                .into_iter()
                .filter(|(d, positions)| !excluded.contains(&(*d, page(*d, positions))))
                .collect();
        }
        Query::Near {
            left,
            right,
            within,
        } => {
            let rights = brute(right, words, fold);
            for (document, positions) in brute(left, words, fold) {
                let runs: BTreeSet<u32> = positions.iter().map(|&p| run(document, p)).collect();
                if runs.len() != 1 {
                    continue;
                }
                // The rights are in hit order, so the first found at the least
                // distance is the earlier of a tie.
                let mut best: Option<(u32, &Vec<u32>)> = None;
                for (other_document, other) in &rights {
                    if *other_document != document
                        || other.iter().any(|&p| !runs.contains(&run(document, p)))
                        || other.iter().any(|p| positions.contains(p))
                    {
                        continue;
                    }
                    let apart = positions
                        .iter()
                        .flat_map(|&a| other.iter().map(move |&b| a.abs_diff(b)))
                        .min()
                        .expect("a match holds a word");
                    if apart <= *within && best.is_none_or(|(nearest, _)| apart < nearest) {
                        best = Some((apart, other));
                    }
                }
                if let Some((_, other)) = best {
                    let all: BTreeSet<u32> = positions.iter().chain(other).copied().collect();
                    out.insert((document, all.into_iter().collect()));
                }
            }
        }
        Query::Fuzzy { term, distance } => {
            let term = fold(term);
            for (document, scanned) in words.iter().enumerate() {
                for (position, word) in scanned.iter().enumerate() {
                    if edit_distance(&word.term, &term) <= usize::from(*distance) {
                        out.insert((document as u32, vec![position as u32]));
                    }
                }
            }
        }
        other => panic!("{other:?} is no query this suite's brute force reads"),
    }
    out
}

/// Levenshtein's distance between `one` and `other` over scalar values, by
/// dynamic programming, a row of the table at a time: the fewest insertions,
/// deletions and substitutions of one value that turn one into the other.
fn edit_distance(one: &str, other: &str) -> usize {
    let other: Vec<char> = other.chars().collect();
    // The distances from the part of `one` read so far to each prefix of
    // `other`.
    let mut row: Vec<usize> = (0..=other.len()).collect();
    for (i, value) in one.chars().enumerate() {
        let mut next = vec![i + 1];
        for (j, wanted) in other.iter().enumerate() {
            let substitution = row[j] + usize::from(value != *wanted);
            next.push(substitution.min(row[j + 1] + 1).min(next[j] + 1));
        }
        row = next;
    }
    row[other.len()]
}

/// `hits` as the brute force states its answer, each hit held to stand on its
/// first word's page.
fn found(hits: &[IndexHit]) -> Vec<(u32, Vec<u32>)> {
    hits.iter()
        .map(|hit| {
            assert_eq!(
                Some(hit.page),
                hit.words.first().map(|word| word.page),
                "a hit stands on its first word's page"
            );
            (
                hit.document.0,
                hit.words.iter().map(|word| word.position).collect(),
            )
        })
        .collect()
}

/// `documents` indexed with `options`, in order.
fn indexed(documents: &[Document], options: &IndexOptions) -> TextIndex {
    let mut index = TextIndex::new(options);
    for document in documents {
        index.add(document).expect("a readable document");
    }
    index
}

/// Each of `queries` answered by an index of `documents` built with `options`
/// exactly as the brute force answers it over the same words, hit for hit and
/// in its order; the answers, for the caller to look into.
fn agreed(
    documents: &[Document],
    options: &IndexOptions,
    queries: &[Query],
) -> Vec<Vec<(u32, Vec<u32>)>> {
    let index = indexed(documents, options);
    let words = scanned(documents, options);
    let fold = |text: &str| options.search.fold(text);
    queries
        .iter()
        .map(|query| {
            let hits = index
                .query(query)
                .unwrap_or_else(|error| panic!("{query:?} refused: {error}"));
            let answer = found(&hits);
            let expected: Vec<(u32, Vec<u32>)> = brute(query, &words, &fold).into_iter().collect();
            assert_eq!(answer, expected, "{query:?}, {options:?}");
            answer
        })
        .collect()
}

fn term(text: &str) -> Query {
    Query::Term(text.to_string())
}

fn phrase(texts: &[&str]) -> Query {
    Query::Phrase(texts.iter().map(|text| text.to_string()).collect())
}

fn not(include: Query, exclude: Query) -> Query {
    Query::Not {
        include: Box::new(include),
        exclude: Box::new(exclude),
    }
}

fn fuzzy(text: &str, distance: u8) -> Query {
    Query::Fuzzy {
        term: text.to_string(),
        distance,
    }
}

fn near(left: Query, right: Query, within: u32) -> Query {
    Query::Near {
        left: Box::new(left),
        right: Box::new(right),
        within,
    }
}

/// The documents the boolean queries ask: three, of several pages, sharing a
/// small vocabulary in either case, an empty page among them.
fn boolean_documents() -> [Document; 3] {
    [
        helvetica(
            "a fox and a dog over three pages",
            &[
                &[
                    &[
                        "the quick brown fox jumps over",
                        "the lazy dog by the river",
                    ],
                    &["a red fox and a brown hare"],
                ],
                &[&["the dog sleeps while the cat watches"]],
                &[&["brown bread and red wine"]],
            ],
        ),
        helvetica(
            "the same animals again",
            &[
                &[&["fox and dog and cat"]],
                &[&["nothing of note here"], &["The hare runs"]],
            ],
        ),
        helvetica(
            "cats alone, then a fox",
            &[&[&["cat cat cat"]], &[], &[&["The fox, the dog; the end."]]],
        ),
    ]
}

/// **Boolean queries are the set algebra of their terms**, on the page: over
/// three built documents of several pages, every term, AND, OR and NOT — one
/// operand and several, nested, a phrase and a proximity among the operands,
/// a word no document holds — answers exactly what a brute-force scan of the
/// extracted words gives, in the default fold and with case significant. AND
/// is the pages every operand has a match on, each one match of all their
/// words there; OR every operand's matches, each once; NOT the matches of its
/// first operand on the pages its second has none on.
#[test]
fn boolean_queries_are_the_set_algebra_of_their_terms() {
    let documents = boolean_documents();
    let queries = [
        term("fox"),
        term("FOX"),
        term("hare"),
        term("zebra"),
        Query::And(vec![term("fox"), term("dog")]),
        Query::And(vec![term("fox"), term("brown")]),
        Query::And(vec![term("the"), term("cat"), term("dog")]),
        Query::And(vec![term("cat")]),
        Query::And(vec![term("fox"), term("zebra")]),
        Query::Or(vec![term("fox"), term("cat")]),
        Query::Or(vec![term("fox"), term("fox")]),
        Query::Or(vec![term("hare"), term("wine"), term("zebra")]),
        not(term("fox"), term("hare")),
        not(term("the"), term("cat")),
        not(term("cat"), term("zebra")),
        Query::And(vec![
            Query::Or(vec![term("fox"), term("hare")]),
            term("the"),
        ]),
        Query::Or(vec![
            Query::And(vec![term("fox"), term("dog")]),
            term("wine"),
        ]),
        not(Query::And(vec![term("the"), term("dog")]), term("cat")),
        Query::And(vec![phrase(&["lazy", "dog"]), term("fox")]),
        Query::Or(vec![near(term("fox"), term("dog"), 3), term("wine")]),
        not(
            Query::Or(vec![term("red"), term("brown")]),
            Query::And(vec![term("fox")]),
        ),
    ];
    let answers = agreed(&documents, &IndexOptions::default(), &queries);

    // The answers are worth comparing: the pages and words they hold.
    let pages = |answer: &[(u32, Vec<u32>)]| answer.iter().map(|(d, _)| *d).collect::<Vec<_>>();
    assert_eq!(answers[0].len(), 4, "fox, in every document");
    assert_eq!(answers[0], answers[1], "FOX folds to fox");
    assert!(answers[3].is_empty(), "no document holds zebra");
    assert_eq!(
        pages(&answers[4]),
        [0, 1, 2],
        "a page with a fox and a dog in each document"
    );
    assert_eq!(
        answers[4][0].1.len(),
        3,
        "the first page's two foxes and its dog"
    );
    assert!(
        answers[8].is_empty(),
        "an operand with no match empties AND"
    );
    assert_eq!(
        answers[7].len(),
        3,
        "each page with a cat, its cats one match"
    );
    assert_eq!(
        answers[7][2].1,
        [0, 1, 2],
        "three cats on one page, one match"
    );
    assert_eq!(answers[11].len(), 3, "two hares and the wine");
    assert_eq!(
        pages(&answers[12]),
        [1, 2],
        "the fox of each page with no hare"
    );
    assert_eq!(
        answers[13].iter().filter(|(d, _)| *d == 0).count(),
        3,
        "the of each page with no cat"
    );

    // With case significant `The` is no `the`: the algebra follows the fold.
    let case = IndexOptions {
        search: SearchOptions {
            case_sensitive: true,
            ..SearchOptions::default()
        },
        ..IndexOptions::default()
    };
    let cased = agreed(&documents, &case, &queries);
    assert!(cased[1].is_empty(), "FOX is no fox with case significant");
    assert_ne!(
        cased[15], answers[15],
        "the capitalised The answers otherwise"
    );
}

/// The documents the phrases are asked of: a phrase across two blocks, across
/// a page break, across two lines of a block and across a hyphen join, and the
/// same phrases on one line of another document.
fn phrase_documents() -> [Document; 2] {
    [
        helvetica(
            "phrases across a page break and a block",
            &[
                &[
                    &["the quick brown fox jumps over"],
                    &["the lazy dog, quick"],
                ],
                &[&["brown fox again; the quick red fox"]],
                &[&["a docu-", "ment broken here and the lazy", "dog sleeps"]],
            ],
        ),
        helvetica(
            "the phrases on one line each",
            &[&[&["quick brown fox", "jumps over the lazy dog"]]],
        ),
    ]
}

/// **A phrase needs consecutive positions**, in one run: over two built
/// documents each phrase answers exactly what a brute-force scan of the
/// extracted words gives, with the default options and with
/// `keep_paragraphs`. A phrase across a page break is found where the options
/// join the pages, as a document search's cursor reads them, and one across a
/// block is found by default and not where `keep_paragraphs` makes the block's
/// end a boundary; a phrase across two lines of a block and one through a word
/// a hyphen join mends are found either way; words in the phrase's order with
/// another between, or out of its order, are no hit.
#[test]
fn a_phrase_needs_consecutive_positions() {
    let documents = phrase_documents();
    let queries = [
        phrase(&["quick", "brown", "fox"]),
        phrase(&["jumps", "over", "the", "lazy"]),
        phrase(&["the", "lazy", "dog"]),
        phrase(&["document", "broken"]),
        phrase(&["quick", "fox"]),
        phrase(&["fox", "brown"]),
        phrase(&["the", "quick"]),
        phrase(&["over", "the"]),
        phrase(&["fox"]),
        phrase(&["QUICK", "Brown", "Fox"]),
    ];
    let joined = agreed(&documents, &IndexOptions::default(), &queries);
    let kept = agreed(
        &documents,
        &IndexOptions {
            keep_paragraphs: true,
            ..IndexOptions::default()
        },
        &queries,
    );

    // Across the page break: the first document's last `quick` of its first
    // page and `brown fox` opening its second.
    assert_eq!(joined[0].len(), 3, "{:?}", joined[0]);
    assert_eq!(
        kept[0].len(),
        2,
        "no phrase across a page's end with keep_paragraphs"
    );
    let index = indexed(&documents, &IndexOptions::default());
    let across = index
        .query(&queries[0])
        .expect("a phrase")
        .into_iter()
        .find(|hit| hit.words.iter().any(|word| word.page != hit.page))
        .expect("the phrase across the page break");
    assert_eq!(across.page, 0, "on its first word's page");
    assert_eq!(
        across
            .words
            .iter()
            .map(|word| word.page)
            .collect::<Vec<_>>(),
        [0, 1, 1]
    );
    // Across the two blocks of the first page.
    assert_eq!(joined[1].len(), 2);
    assert_eq!(
        kept[1],
        [(1, vec![3, 4, 5, 6])],
        "the second document's alone"
    );
    assert_eq!(joined[7].len(), 2);
    assert_eq!(kept[7].len(), 1);
    // Across two lines of a block, and through a mended word.
    assert_eq!(joined[2].len(), 3);
    assert_eq!(kept[2], joined[2], "lines of one block join either way");
    assert_eq!(joined[3].len(), 1);
    assert_eq!(kept[3], joined[3]);
    // Out of order or apart is nothing; one word is its term; case folds.
    assert!(joined[4].is_empty() && joined[5].is_empty());
    assert_eq!(joined[6].len(), 2);
    assert_eq!(joined[8].len(), 4);
    assert_eq!(joined[9], joined[0]);
}

/// The documents the proximity queries ask: `alpha` and `beta` at several
/// distances, a `beta` before an `alpha` and one after, two at one distance on
/// either side, and blocks and a page between them.
fn proximity_documents() -> [Document; 2] {
    [
        helvetica(
            "words near each other",
            &[
                &[
                    &["alpha beta gamma delta alpha epsilon zeta beta"],
                    &["eta alpha theta"],
                ],
                &[&["beta iota kappa alpha lambda mu nu beta"]],
            ],
        ),
        helvetica(
            "words in either order",
            &[&[&["beta one alpha two three beta", "four alpha five"]]],
        ),
    ]
}

/// **Proximity counts words in either order**: over two built documents,
/// `Near` at every distance from 0 to 8 and at `MAX_PROXIMITY`, its operands
/// either way round, terms and phrases, answers exactly what a brute-force
/// scan of the extracted words gives, with the default options and with
/// `keep_paragraphs`. A `beta` before an `alpha` counts as one after it does,
/// the nearer of two is taken and the earlier of two at one distance, and a
/// match in another run — another block where `keep_paragraphs` is set — is
/// none.
#[test]
fn proximity_counts_words_in_either_order() {
    let documents = proximity_documents();
    let mut queries = Vec::new();
    for within in (0..=8).chain([MAX_PROXIMITY]) {
        queries.push(near(term("alpha"), term("beta"), within));
        queries.push(near(term("beta"), term("alpha"), within));
        queries.push(near(term("alpha"), term("alpha"), within));
        queries.push(near(phrase(&["alpha", "beta"]), term("gamma"), within));
        queries.push(near(term("delta"), phrase(&["alpha", "epsilon"]), within));
        queries.push(near(
            term("theta"),
            Query::Or(vec![term("zeta"), term("iota")]),
            within,
        ));
    }
    let joined = agreed(&documents, &IndexOptions::default(), &queries);
    let kept_options = IndexOptions {
        keep_paragraphs: true,
        ..IndexOptions::default()
    };
    let kept = agreed(&documents, &kept_options, &queries);

    // `alpha beta` at 1: the first document's `beta` after its `alpha`, and
    // in the second document, `beta one alpha` at 2 puts it before.
    let at = |within: usize, shape: usize| &joined[within * 6 + shape];
    assert_eq!(
        at(0, 0),
        &Vec::<(u32, Vec<u32>)>::new(),
        "nothing is within 0"
    );
    assert_eq!(at(1, 0), &vec![(0, vec![0, 1])]);
    assert_eq!(
        at(2, 0),
        &vec![
            (0, vec![0, 1]),
            (0, vec![7, 9]),
            (1, vec![0, 2]),
            (1, vec![5, 7])
        ]
    );
    // The `alpha` at 4 has a `beta` three either side: the earlier is taken.
    assert!(at(3, 0).contains(&(0, vec![1, 4])), "{:?}", at(3, 0));
    assert!(!at(3, 0).contains(&(0, vec![4, 7])));
    // The `alpha` at 9, in a block of its own between two `beta`s.
    assert!(at(2, 0).contains(&(0, vec![7, 9])));
    let kept_at = |within: usize| &kept[within * 6];
    assert!(
        !kept_at(8)
            .iter()
            .any(|(d, words)| *d == 0 && words.contains(&9)),
        "no beta in the alpha's own block"
    );
    // A phrase is near by its nearest word, either side.
    assert_eq!(at(1, 3), &vec![(0, vec![0, 1, 2])]);
    assert_eq!(at(1, 4), &vec![(0, vec![3, 4, 5])]);
}

/// **A hit's boxes are its words' boxes**: every word of every hit — the
/// terms of two built documents, each asked alone, and phrases through a word
/// a hyphen join mends across a line and across a page break — has the page,
/// the text and the quads its word has: on a line no join touches, exactly
/// the box `TextLine::words` gives the word; across a join, a quad on each
/// line from its first glyph to its last, the hyphen among them, on each page
/// it lies on.
#[test]
fn a_hit_s_boxes_are_its_words_boxes() {
    let documents = posted_documents();
    let options = IndexOptions::default();
    let index = indexed(&documents, &options);
    let expected: Vec<Vec<Expected>> = documents.iter().map(expected_words).collect();
    let mut queries: Vec<Query> = index
        .terms()
        .iter()
        .map(|term| Query::Term(term.clone()))
        .collect();
    queries.push(phrase(&["a", "document", "broken"]));
    queries.push(phrase(&["first", "pagebreak", "where"]));
    queries.push(near(term("fox"), term("dog"), 4));
    let (mut words, mut boxed, mut mended) = (0usize, 0usize, 0usize);
    for query in &queries {
        let hits = index.query(query).expect("a query");
        assert!(!hits.is_empty(), "{query:?} finds what the documents hold");
        for hit in &hits {
            for word in &hit.words {
                let want = &expected[hit.document.0 as usize][word.position as usize];
                assert_eq!(word.page, want.page, "{query:?}");
                assert_eq!(word.text, want.text, "{query:?}");
                assert_eq!(word.quads, want.quads, "{query:?}, {}", word.text);
                if let Some(quad) = want.word_quad {
                    assert_eq!(
                        word.quads,
                        [PageQuads {
                            page: word.page,
                            quads: vec![quad],
                        }],
                        "{}: TextLine::words' box",
                        word.text
                    );
                    boxed += 1;
                } else {
                    mended += 1;
                }
                words += 1;
            }
        }
    }
    let across = index
        .query(&queries[queries.len() - 2])
        .expect("a phrase")
        .remove(0);
    assert_eq!(
        across.words[1]
            .quads
            .iter()
            .map(|on| on.page)
            .collect::<Vec<_>>(),
        [1, 2],
        "the mended word boxed on both pages"
    );
    assert!(
        boxed > 40 && mended >= 4,
        "{words} words, {boxed} boxed by TextLine::words, {mended} mended"
    );
}

/// **A query past a cap, or with nothing in it, is refused by name**
/// (`QueryError`), reading nothing: a `Near` of `MAX_PROXIMITY` + 1 positions
/// is `OverCap`, at any depth, and one of `MAX_PROXIMITY` answers; a string
/// that folds to no word or to two is `NotOneWord`, naming it, wherever it
/// stands; an empty `And`, `Or` or `Phrase` is `Empty`. A string with space or
/// punctuation beside its one word is that word.
#[test]
fn a_query_past_a_cap_is_refused() {
    assert_eq!(MAX_PROXIMITY, 1_000);
    let index = indexed(&proximity_documents(), &IndexOptions::default());
    let past = near(term("alpha"), term("beta"), MAX_PROXIMITY + 1);
    let over = Err(QueryError::OverCap {
        asked: MAX_PROXIMITY + 1,
        cap: MAX_PROXIMITY,
    });
    assert_eq!(index.query(&past), over);
    assert_eq!(
        index.query(&Query::Or(vec![term("alpha"), not(term("beta"), past)])),
        over
    );
    assert!(index
        .query(&near(term("alpha"), term("beta"), MAX_PROXIMITY))
        .is_ok_and(|hits| !hits.is_empty()));

    let not_one = |text: &str| Err(QueryError::NotOneWord(text.to_string()));
    assert_eq!(index.query(&term("alpha beta")), not_one("alpha beta"));
    assert_eq!(index.query(&term("")), not_one(""));
    assert_eq!(index.query(&term(" -- ")), not_one(" -- "));
    assert_eq!(
        index.query(&phrase(&["alpha", "beta gamma"])),
        not_one("beta gamma")
    );
    assert_eq!(
        index.query(&Query::Phrase(Vec::new())),
        Err(QueryError::Empty)
    );
    assert_eq!(index.query(&Query::And(Vec::new())), Err(QueryError::Empty));
    assert_eq!(
        index.query(&not(term("alpha"), Query::Or(Vec::new()))),
        Err(QueryError::Empty)
    );
    assert_eq!(index.query(&term(" Alpha, ")), index.query(&term("alpha")));

    // An error-tolerant term past its cap, at any depth; at the cap it answers.
    assert_eq!(MAX_EDIT_DISTANCE, 2);
    let far = Err(QueryError::OverCap {
        asked: u32::from(MAX_EDIT_DISTANCE) + 1,
        cap: u32::from(MAX_EDIT_DISTANCE),
    });
    assert_eq!(index.query(&fuzzy("alpha", MAX_EDIT_DISTANCE + 1)), far);
    assert_eq!(
        index.query(&near(term("beta"), fuzzy("alpha", u8::MAX), 3)),
        Err(QueryError::OverCap {
            asked: u32::from(u8::MAX),
            cap: u32::from(MAX_EDIT_DISTANCE),
        })
    );
    assert!(index
        .query(&fuzzy("alpah", MAX_EDIT_DISTANCE))
        .is_ok_and(|hits| !hits.is_empty()));
    assert_eq!(index.query(&fuzzy("alpha beta", 1)), not_one("alpha beta"));
    let (refused, stats) = index.query_counted(&fuzzy("alpha", MAX_EDIT_DISTANCE + 1));
    assert_eq!(refused, far);
    assert_eq!(stats.fuzzy_prefixes, 0, "a refused query walks nothing");
}

/// The documents the error-tolerant terms are asked of: spellings a few edits
/// apart — British and American, a transposition, a doubled and a dropped
/// letter, accents and case — across two documents and their pages.
fn fuzzy_documents() -> [Document; 2] {
    [
        helvetica(
            "spellings a few edits apart",
            &[
                &[
                    &[
                        "the colour of the color is colours",
                        "a cooler dolor and a collar",
                    ],
                    &["form from forms farm firm"],
                ],
                &[&["flavour flavor favour fervour labour"]],
                &[&["R\u{e9}sum\u{e9} resume resumes presume CAF\u{c9} cafe"]],
            ],
        ),
        helvetica(
            "the same words again, and others",
            &[
                &[&["colour red, color blue; colours green"]],
                &[&["a red colour beside the farm, from the cafe"]],
            ],
        ),
    ]
}

/// The error-tolerant terms the suite asks, each at every distance up to the
/// cap: words the documents hold, words a few edits from them, a word of one
/// letter, which reaches every short term, and a word nothing is near.
const FUZZY_TERMS: [&str; 9] = [
    "colour", "COLOR", "from", "flavor", "resume", "cafe", "a", "lbaour", "zzzzzzzz",
];

/// **A fuzzy term finds exactly the terms within its distance**: over two
/// built documents, in the default fold and with diacritics ignored, every
/// term of [`FUZZY_TERMS`] at every distance from 0 to the cap answers
/// exactly the places of the dictionary terms within that distance of it —
/// every dictionary term checked by a dynamic-programming edit distance
/// written here — and nothing else, in document and position order. A
/// transposition costs two, and a distance of 0 is the term itself.
#[test]
fn a_fuzzy_term_finds_exactly_the_terms_within_its_distance() {
    let documents = fuzzy_documents();
    let unaccented = IndexOptions {
        search: SearchOptions {
            diacritic_insensitive: true,
            ..SearchOptions::default()
        },
        ..IndexOptions::default()
    };
    for options in [IndexOptions::default(), unaccented] {
        let index = indexed(&documents, &options);
        let words = scanned(&documents, &options);
        let terms = index.terms();
        for text in FUZZY_TERMS {
            let folded = options.search.fold(text);
            for distance in 0..=MAX_EDIT_DISTANCE {
                // Every dictionary term within the distance, by the table.
                let near: BTreeSet<&String> = terms
                    .iter()
                    .filter(|term| edit_distance(term, &folded) <= usize::from(distance))
                    .collect();
                let hits = index
                    .query(&fuzzy(text, distance))
                    .expect("a term at the cap");
                let found_terms: BTreeSet<String> = hits
                    .iter()
                    .map(|hit| options.search.fold(&hit.words[0].text))
                    .collect();
                assert_eq!(
                    found_terms.iter().collect::<BTreeSet<_>>(),
                    near,
                    "{text:?} within {distance}, {options:?}"
                );
                // And every place each of them stands, in order.
                let expected: Vec<(u32, Vec<u32>)> = words
                    .iter()
                    .enumerate()
                    .flat_map(|(document, scanned)| {
                        scanned
                            .iter()
                            .enumerate()
                            .filter(|(_, word)| near.contains(&word.term))
                            .map(move |(position, _)| (document as u32, vec![position as u32]))
                    })
                    .collect();
                assert_eq!(found(&hits), expected, "{text:?} within {distance}");
                if distance == 0 {
                    assert_eq!(
                        hits,
                        index.query(&term(text)).expect("a term"),
                        "a distance of 0 is the term itself"
                    );
                }
            }
        }
        // Each spelling reaches the others it should, and no further.
        let within = |text: &str, distance: u8| -> BTreeSet<String> {
            index
                .query(&fuzzy(text, distance))
                .expect("a term")
                .iter()
                .map(|hit| options.search.fold(&hit.words[0].text))
                .collect()
        };
        assert!(within("colour", 1).contains("color") && within("colour", 1).contains("colours"));
        assert!(!within("colour", 1).contains("collar") && within("colour", 2).contains("collar"));
        assert!(!within("form", 1).contains("from") && within("form", 2).contains("from"));
        assert!(
            within("lbaour", 2).contains("labour"),
            "a transposition is two edits"
        );
        assert!(within("zzzzzzzz", 2).is_empty());
    }
}

/// **Fuzzy terms compose with the boolean operators**: an error-tolerant term
/// stands wherever a term does — in AND, OR and NOT on either side, in NEAR on
/// either side, and nested — and every such query over the fuzzy documents
/// answers exactly what the brute-force scan gives, its fuzzy operands found by
/// the edit distance written here, with the default options and with
/// `keep_paragraphs`.
#[test]
fn fuzzy_terms_compose_with_the_boolean_operators() {
    let documents = fuzzy_documents();
    let queries = [
        Query::And(vec![fuzzy("colour", 1), term("red")]),
        Query::And(vec![fuzzy("colour", 1), fuzzy("farm", 1)]),
        Query::Or(vec![fuzzy("flavor", 1), term("blue"), fuzzy("cafe", 0)]),
        Query::Or(vec![fuzzy("colour", 2), fuzzy("color", 2)]),
        not(fuzzy("colour", 2), term("red")),
        not(term("the"), fuzzy("flavour", 1)),
        near(fuzzy("colour", 1), term("red"), 2),
        near(term("a"), fuzzy("collar", 1), 3),
        near(fuzzy("from", 2), fuzzy("farm", 0), 4),
        Query::And(vec![
            Query::Or(vec![fuzzy("flavor", 2), fuzzy("resume", 1)]),
            not(fuzzy("labour", 1), term("zzz")),
        ]),
        Query::And(vec![phrase(&["the", "colour"]), fuzzy("cooler", 2)]),
    ];
    let joined = agreed(&documents, &IndexOptions::default(), &queries);
    agreed(
        &documents,
        &IndexOptions {
            keep_paragraphs: true,
            ..IndexOptions::default()
        },
        &queries,
    );
    // The answers hold something for the brute force to have agreed with.
    for (query, answer) in queries.iter().zip(&joined) {
        assert!(!answer.is_empty(), "{query:?} finds nothing to compare");
    }
    // `colour` within 1 on a page with `red`: the second document's two pages.
    assert_eq!(
        joined[0].iter().map(|(d, _)| *d).collect::<Vec<_>>(),
        [1, 1]
    );
}

/// The terms the fuzzy walk's guard reads: every word of `count` of the
/// build guard's documents, each document's sixty-four of their own, five
/// letters each, which share prefixes of one to three letters.
fn guard_index(count: usize) -> TextIndex {
    let mut index = TextIndex::new(&IndexOptions::default());
    for at in 0..count {
        index.add(&own_words(at)).expect("readable");
    }
    index
}

/// Every prefix of every term of `terms`, the empty one among them, each once.
fn prefixes(terms: &[String]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for term in terms {
        let mut prefix = String::new();
        out.insert(prefix.clone());
        for value in term.chars() {
            prefix.push(value);
            out.insert(prefix.clone());
        }
    }
    out
}

/// **The fuzzy walk enters only prefixes it can accept** (MS-01's guard
/// suite): for every term asked at every distance up to the cap — of the
/// guard index's own words, a few edits from them, short and long, and of the
/// fuzzy documents — the prefixes the walk entered (`Stats::fuzzy_prefixes`,
/// from `query_counted`) are no more than the dictionary prefixes a brute
/// force finds within the distance of a prefix of the term, by the edit
/// distance written here. The bound is stated over prefixes, so it holds
/// whatever layout the dictionary takes; the counted answer is the uncounted
/// one, and a query with no fuzzy term walks nothing.
#[test]
fn the_fuzzy_walk_enters_only_prefixes_it_can_accept() {
    let guard = guard_index(40);
    let fuzzy_index = indexed(&fuzzy_documents(), &IndexOptions::default());
    let asked: [(&TextIndex, &[&str]); 2] = [
        (
            &guard,
            &[
                "aabaa",
                "aabab",
                "abaca",
                "zzzzz",
                "aab",
                "a",
                "aabaaaabaa",
                "bbbbbb",
            ],
        ),
        (&fuzzy_index, &FUZZY_TERMS),
    ];
    let (mut walked, mut bound) = (0u64, 0u64);
    for (index, terms) in asked {
        let dictionary = index.terms();
        let all = prefixes(&dictionary);
        for text in terms {
            let folded: Vec<char> = SearchOptions::default().fold(text).chars().collect();
            let query_prefixes: Vec<String> = (0..=folded.len())
                .map(|end| folded[..end].iter().collect())
                .collect();
            for distance in 0..=MAX_EDIT_DISTANCE {
                let query = fuzzy(text, distance);
                let (answer, stats) = index.query_counted(&query);
                assert_eq!(answer, index.query(&query), "counting changes no answer");
                let within = all
                    .iter()
                    .filter(|prefix| {
                        query_prefixes
                            .iter()
                            .any(|q| edit_distance(prefix, q) <= usize::from(distance))
                    })
                    .count() as u64;
                assert!(stats.fuzzy_prefixes > 0, "the walk enters the empty prefix");
                assert!(
                    stats.fuzzy_prefixes <= within,
                    "{text:?} within {distance}: the walk entered {} prefixes, and {within} of \
                     the dictionary's {} are within the distance of a prefix of the term",
                    stats.fuzzy_prefixes,
                    all.len()
                );
                assert_eq!(
                    stats.work(),
                    stats.fuzzy_prefixes,
                    "the walk alone is counted"
                );
                walked += stats.fuzzy_prefixes;
                bound += within;
            }
        }
        let (_, plain) = index.query_counted(&Query::Or(vec![term("aabaa"), phrase(&["a", "b"])]));
        assert_eq!(plain.fuzzy_prefixes, 0, "no fuzzy term, no walk");
    }
    println!("guard-fuzzy-walk: RAN {walked} prefixes entered within {bound}");
}

// ---- The committed fixtures (FT-22.5) ----------------------------------------

/// The user passwords `testdata/README.md` gives the encrypted fixtures.
const PASSWORDS: [(&str, &str); 2] = [
    ("encrypted-aes256.pdf", "open-sesame"),
    ("permissions-noprint.pdf", "user"),
];

/// Every committed fixture, named by its file, in the order of the names:
/// the PDFs in `testdata/`, each encrypted one opened with the user password
/// `testdata/README.md` gives it ([`PASSWORDS`]), and then the books in
/// `tests/epub/`, opened through the EPUB path, what the conversion
/// synthesised held to the validate-on-save helper.
fn committed_fixtures() -> Vec<(String, Document)> {
    let pdfs = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata");
    let books = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/epub");
    let mut out = Vec::new();
    for (dir, extension) in [(pdfs, "pdf"), (books, "epub")] {
        let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
            .expect("the committed fixtures are present")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|found| found == extension))
            .collect();
        paths.sort();
        for path in paths {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let bytes = std::fs::read(&path).expect("a committed fixture is readable");
            let document =
                Document::open(bytes).unwrap_or_else(|error| panic!("{name}: {error:?}"));
            let password = PASSWORDS
                .iter()
                .find(|(file, _)| *file == name)
                .map(|(_, password)| *password);
            assert_eq!(
                document.is_encrypted(),
                password.is_some(),
                "{name}: the README gives a password to each encrypted fixture and no other"
            );
            if let Some(password) = password {
                document
                    .authenticate(password)
                    .unwrap_or_else(|error| panic!("{name}: {error:?}"));
            }
            let document = if document.archive().is_some() {
                written_support::synthesised(&name, document)
            } else {
                document
            };
            out.push((name, document));
        }
    }
    out
}

/// The committed query table: what each row asks of the committed fixtures,
/// and whether they hold an answer to it. A row that has one is held to a
/// non-empty answer, and a row that has none to an empty one, so an index of
/// nothing fails, and so does one that answers everything.
fn query_table() -> Vec<(&'static str, Query, bool)> {
    vec![
        ("a term the PDFs hold", term("fixture"), true),
        ("a term in another case", term("TINKER"), true),
        ("a term the books hold", term("container"), true),
        ("a term no fixture holds", term("xylophone"), false),
        ("a phrase", phrase(&["Tinker", "fixture"]), true),
        (
            "a phrase of a book's heading",
            phrase(&["what", "a", "container", "is"]),
            true,
        ),
        (
            "a phrase the encrypted fixture opens to",
            phrase(&["encrypted", "with", "AES", "256"]),
            true,
        ),
        (
            "a phrase the other encrypted fixture opens to",
            phrase(&["printing", "is", "denied"]),
            true,
        ),
        (
            "a phrase across a page break",
            phrase(&["3", "Tinker", "fixture"]),
            true,
        ),
        (
            "a phrase in the wrong order",
            phrase(&["fixture", "Tinker"]),
            false,
        ),
        (
            "AND on a page",
            Query::And(vec![term("page"), term("fixture")]),
            true,
        ),
        (
            "AND in a book",
            Query::And(vec![term("central"), term("directory")]),
            true,
        ),
        (
            "AND of words no page holds together",
            Query::And(vec![term("fixture"), term("container")]),
            false,
        ),
        (
            "OR",
            Query::Or(vec![term("outline"), term("plate"), term("xylophone")]),
            true,
        ),
        ("NOT", not(term("fixture"), term("outline")), true),
        (
            "NOT of every page its words are on",
            not(term("outline"), term("fixture")),
            false,
        ),
        (
            "NOT of an OR",
            not(Query::Or(vec![term("page"), term("plate")]), term("tinker")),
            true,
        ),
        (
            "NEAR, adjacent",
            near(term("central"), term("directory"), 1),
            true,
        ),
        (
            "NEAR, a word between",
            near(term("tinker"), term("page"), 2),
            true,
        ),
        (
            "NEAR, too far",
            near(term("tinker"), term("page"), 1),
            false,
        ),
        (
            "NEAR of a phrase and a term",
            near(phrase(&["central", "directory"]), term("lists"), 3),
            true,
        ),
        ("a term a letter out", fuzzy("contaner", 1), true),
        ("a transposition, two edits", fuzzy("fixtrue", 2), true),
        (
            "a transposition within one edit",
            fuzzy("fixtrue", 1),
            false,
        ),
        ("an exact error-tolerant term", fuzzy("spine", 0), true),
        (
            "an error-tolerant term with AND",
            Query::And(vec![fuzzy("archve", 1), term("order")]),
            true,
        ),
    ]
}

/// **The committed fixtures answer the query table** (FT-22.5): one index of
/// every committed fixture ([`committed_fixtures`]) — the PDFs in
/// `testdata/`, the encrypted ones opened with the passwords
/// `testdata/README.md` gives, and the nine committed books — answers every
/// row of [`query_table`], terms, phrases, each boolean operator, proximity
/// and error-tolerant terms, alone and composed, exactly as the brute force
/// answers it over the same extracted words, hit for hit and in its order;
/// and each row holds an answer where the table says the fixtures have one
/// and none where they have none.
#[cfg(feature = "epub")]
#[test]
fn the_committed_fixtures_answer_the_query_table() {
    let fixtures = committed_fixtures();
    let names: Vec<&str> = fixtures.iter().map(|(name, _)| name.as_str()).collect();
    let count = |extension: &str| {
        names
            .iter()
            .filter(|name| name.ends_with(extension))
            .count()
    };
    // A directory read as empty would leave nothing to index, so the
    // committed fixtures are counted: a fixture added moves this.
    assert_eq!(
        (count(".pdf"), count(".epub")),
        (6, 9),
        "the committed fixtures: {names:?}"
    );
    let documents: Vec<Document> = fixtures
        .iter()
        .map(|(_, document)| document.clone())
        .collect();
    let table = query_table();
    let queries: Vec<Query> = table.iter().map(|(_, query, _)| query.clone()).collect();
    let answers = agreed(&documents, &IndexOptions::default(), &queries);

    let wrong: Vec<String> = table
        .iter()
        .zip(&answers)
        .filter(|((_, _, answered), answer)| answer.is_empty() == *answered)
        .map(|((what, query, answered), answer)| {
            format!(
                "{what}: {query:?} answered {} hits, and the table says {}",
                answer.len(),
                if *answered { "some" } else { "none" }
            )
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} of {} rows:\n{}",
        wrong.len(),
        table.len(),
        wrong.join("\n")
    );
    // The answers reach a book's pages and each encrypted fixture's, which
    // only its password opens.
    let answered: BTreeSet<&str> = answers
        .iter()
        .flatten()
        .map(|(document, _)| names[*document as usize])
        .collect();
    assert!(
        answered.iter().any(|name| name.ends_with(".epub"))
            && answered.contains("encrypted-aes256.pdf")
            && answered.contains("permissions-noprint.pdf"),
        "the fixtures answered: {answered:?}"
    );
}
