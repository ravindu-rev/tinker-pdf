//! The multi-document full-text index (ROADMAP row FT-22,
//! `docs/design/text-index.md`): its build — every word of each document's
//! text, as a document search reads it, posted at its position under its term
//! in the folds the options name — counted linear in the documents, and a
//! document it cannot read or that brings too many words refused whole.
//!
//! The expected words are worked out here from what `Page::text` reports,
//! `TextLine::words` on each line and the hyphen joins between lines, and
//! never from the index's own reading, so a word the index misplaces, drops
//! or invents fails against an answer it did not compute.

mod written_support;

use tinker_pdf::{
    Document, DocumentId, Encryption, IndexError, IndexOptions, IndexedWord, PageQuads, Posting,
    SearchOptions, Stats, TextIndex, UnsearchedReason, WriteOptions, MAX_DOCUMENT_WORDS,
};
use tinker_pdf_content::hyphen_join;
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
    text: String,
    quads: Vec<PageQuads>,
}

/// A word of one line: its page, its text and the glyphs it covers.
struct LineWord {
    page: u32,
    text: String,
    first: usize,
    last: usize,
}

/// Every word of `doc` as an index with the default options reads it: each
/// line's `TextLine::words`, in page, block and line order, every line joined
/// to the next with text, and a word a hyphen join breaks at a line's end —
/// `hyphen_join`'s rule, between a line and the next line with text, across
/// blocks and pages — mended with the first word of that line: one word, its
/// text the two halves', boxed on each line from its first glyph to its last,
/// the hyphen the join removed among them.
fn expected_words(doc: &Document) -> Vec<Expected> {
    // Every line with text, in order, with its page.
    let mut lines = Vec::new();
    for index in 0..doc.page_count() {
        let text = doc.page(index).expect("a page").text();
        for block in text.blocks() {
            for line in &block.lines {
                if line.chars.iter().any(|c| !c.text.trim().is_empty()) {
                    lines.push((index, line.clone()));
                }
            }
        }
    }
    let mut out: Vec<Expected> = Vec::new();
    // The word a hyphen broke at the end of the line before, waiting for its
    // second half.
    let mut broken: Option<Expected> = None;
    for (at, (page, line)) in lines.iter().enumerate() {
        let words: Vec<LineWord> = line
            .words()
            .into_iter()
            .map(|word| LineWord {
                page: *page,
                text: word.text,
                first: word.chars.start,
                last: word.chars.end - 1,
            })
            .collect();
        let next = lines.get(at + 1).map(|(_, next)| next.text.as_str());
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
            let whole = Expected {
                page: word.page,
                text: word.text,
                quads: vec![PageQuads {
                    page: word.page,
                    quads: vec![quad],
                }],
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
                    run: 0,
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
