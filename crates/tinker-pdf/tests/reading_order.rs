//! Inferred reading order (`docs/design/reading-order.md`), held by the
//! scores that design defines, over a first-party holdout set.
//!
//! # The holdout set, and what it can stand for
//!
//! The design's adjudicator is the 1 078 tagged files of the fetched corpora,
//! scored with their trees hidden; that census is `reading_order_census.rs`,
//! and it runs where the corpora are. What runs everywhere is this:
//!
//! - **Pages built here with the tagging API**, each drawn in one order and
//!   tagged in another, so the content stream says one thing and the
//!   structure tree — the answer key — another. Every multi-column fixture
//!   asserts a pair-agreement floor that the stream's own order **does not
//!   meet**, so a pass is evidence the inference added something rather than
//!   that the fixture was easy; and every one-column fixture asserts that
//!   nothing moved, which is the design's set where nothing may move.
//! - **The committed EPUB books**, converted by this engine into tagged PDF
//!   whose tree `epub_structure.rs` holds to the XHTML source — the author's
//!   statement of the order, which this engine did not choose.
//!
//! What it cannot show is stated rather than absorbed: the layout engine that
//! placed an EPUB's columns and the inference that finds them share an author,
//! and a builder fixture's answer key is this repository's. These are
//! arithmetic fixtures with known answers — the design's "every threshold has
//! an arithmetic fixture beside it" — not a measurement of the world.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod epub_support;
mod reading_order_support;
mod written_support;

use epub_support::book::styled_book;
use std::collections::BTreeSet;

use reading_order_support::{pair_agreement, Agreement, Key, Scored};
use tinker_pdf::reading_order::{COLUMN_GAP_EMS, MIN_COLUMN_LINES};
use tinker_pdf::{
    DeclineReason, Document, InferenceOptions, InferenceWarning, OrderedText, ReadingOrder,
    RegionItem, RegionRole, Role, TableEvidence, TableOptions,
};
use tinker_pdf_cos::build::DocumentBuilder;

// ---- fixtures ---------------------------------------------------------------

/// One `text` call: where, how big, what.
#[derive(Clone, Debug)]
struct Run {
    x: f64,
    y: f64,
    size: f64,
    text: String,
}

fn run(x: f64, y: f64, size: f64, text: impl Into<String>) -> Run {
    Run {
        x,
        y,
        size,
        text: text.into(),
    }
}

const WORDS: &[&str] = &[
    "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliett",
    "kilo", "lima", "mike", "november", "oscar", "papa", "quebec", "romeo", "sierra", "tango",
    "uniform", "victor", "whiskey", "xray", "yankee", "zulu",
];

/// A line of words, deterministic in `seed`, at least `length` characters.
fn prose(seed: usize, length: usize) -> String {
    let mut out = String::new();
    let mut at = seed.wrapping_mul(7);
    while out.len() < length {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(WORDS[at % WORDS.len()]);
        at = at.wrapping_mul(31).wrapping_add(17);
    }
    out
}

/// A one-page document, `width` by `height`, drawing `runs` in the order
/// `draw` names them. With `read`, each run is its own `/P`, read at the
/// position `read` gives it.
fn page(width: f64, height: f64, runs: &[Run], draw: &[usize], read: Option<&[u64]>) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(width, height, |page| {
        for &at in draw {
            let r = &runs[at];
            match read {
                Some(read) => page.tagged_keyed(b"P", at as u64 + 1, read[at], |p| {
                    p.text(b"F1", r.size, r.x, r.y, &r.text);
                }),
                None => page.text(b"F1", r.size, r.x, r.y, &r.text),
            }
        }
    });
    built("page", builder)
}

/// A US letter page with two columns of `rows` lines each, at 10 points:
/// column one at x = 72, column two at x = 324, paragraphs of five lines
/// whose last line is short.
fn two_columns(rows: usize) -> Vec<Run> {
    let mut runs = Vec::new();
    for column in 0..2 {
        let x = if column == 0 { 72.0 } else { 324.0 };
        let mut y = 720.0;
        for row in 0..rows {
            let last = row % 5 == 4;
            let length = if last { 18 } else { 40 };
            runs.push(run(x, y, 10.0, prose(column * 1000 + row, length)));
            y -= if last { 22.0 } else { 12.0 };
        }
    }
    runs
}

/// Every index of `runs`, row by row across the columns — the order a
/// producer that writes line by line across the page draws in.
fn across(rows: usize, columns: usize) -> Vec<usize> {
    let mut out = Vec::new();
    for row in 0..rows {
        for column in 0..columns {
            out.push(column * rows + row);
        }
    }
    out
}

fn identity(n: usize) -> Vec<u64> {
    (0..n as u64).collect()
}

fn hidden() -> InferenceOptions {
    InferenceOptions {
        hide_structure: true,
    }
}

fn open(bytes: Vec<u8>) -> Document {
    converted("open", Document::open(bytes).expect("the fixture opens"))
}

/// The fixture's text in the order the answer reads it.
fn read_text(runs: &[Run], read: &[u64]) -> String {
    let mut order: Vec<usize> = (0..runs.len()).collect();
    order.sort_by_key(|at| read[*at]);
    order
        .iter()
        .map(|at| format!("{}\n", runs[*at].text))
        .collect()
}

// ---- the label, and the default that does not move ---------------------------

/// **The default is untouched**: `Page::text`, and `text_in(Stream)`, are the
/// stream's order to the byte on every committed document, and `Stated` is
/// the structured view's.
#[test]
fn the_stream_and_stated_orders_are_what_already_existed() {
    for (name, doc) in committed() {
        for page in doc.pages() {
            let text = page.text().plain_text();
            let stream = page.text_in(ReadingOrder::Stream).expect("always");
            assert_eq!(stream.order(), ReadingOrder::Stream);
            assert_eq!(stream.plain_text(), text, "{name}");
            match (page.text_in(ReadingOrder::Stated), page.structured_text()) {
                (Some(stated), Some(view)) => {
                    assert_eq!(stated.order(), ReadingOrder::Stated);
                    assert_eq!(stated.plain_text(), view.plain_text(), "{name}");
                }
                (None, None) => {}
                _ => panic!("{name}: Stated and structured_text disagree about the tree"),
            }
        }
    }
}

/// **The inference reads the page `Page::text` reads**, character for
/// character: the observer is a tee into the same text device, and this is
/// the assertion that it is.
///
/// For every page of every committed untagged document, every character of
/// the inferred order is the character of `Page::text` its permutation
/// names — same text, same quad, same origin, same flags, the clip among
/// them that the tee and the text device read as one — and the permutation
/// is one.
#[test]
fn the_inference_reads_the_same_page_text_reads() {
    let mut pages = 0usize;
    for (name, doc) in committed() {
        if doc.structure().is_some() {
            continue;
        }
        for page in doc.pages() {
            let text = page.text();
            let stream: Vec<_> = text
                .lines()
                .into_iter()
                .flat_map(|l| l.chars.iter())
                .collect();
            let order = page.inferred_order(&InferenceOptions::default());
            assert_permutation(&order.permutation, stream.len(), &name);
            for (c, from) in order.chars().into_iter().zip(&order.permutation) {
                let s = stream[*from];
                assert_eq!(
                    (&c.text, c.quad, c.origin, c.flags),
                    (&s.text, s.quad, s.origin, s.flags),
                    "{name}"
                );
            }
            pages += 1;
        }
    }
    assert!(pages > 0, "no untagged page was compared");
}

fn assert_permutation(permutation: &[usize], n: usize, name: &str) {
    assert_eq!(permutation.len(), n, "{name}: the permutation is not total");
    let mut seen = vec![false; n];
    for at in permutation {
        assert!(!seen[*at], "{name}: {at} appears twice");
        seen[*at] = true;
    }
}

/// **A guess is never preferred to a statement.** On a tagged page,
/// `text_in(Inferred)` is the tree's order, labelled `Stated`, and
/// `inferred_order` declines with the stream's blocks unmoved; only
/// `hide_structure` infers, and says the tree was there.
#[test]
fn a_tagged_page_answers_with_its_tree_unless_the_tree_is_hidden() {
    let runs = two_columns(10);
    let read = identity(runs.len());
    let doc = open(page(612.0, 792.0, &runs, &across(10, 2), Some(&read)));
    let page = doc.page(0).expect("a page");

    let asked = page.text_in(ReadingOrder::Inferred).expect("an answer");
    assert_eq!(
        asked.order(),
        ReadingOrder::Stated,
        "a guess replaced a statement"
    );
    assert!(matches!(asked, OrderedText::Stated(_)));

    let declined = page.inferred_order(&InferenceOptions::default());
    assert_eq!(declined.declined(), Some(DeclineReason::TreePresent));
    assert_eq!(declined.moved(), 0, "a declined inference moved something");
    assert!(declined.blocks.iter().all(|b| b.role == Role::Unplaced));
    assert_eq!(declined.plain_text(), page.text().plain_text());

    let measured = page.inferred_order(&hidden());
    assert_eq!(measured.declined(), None);
    assert!(measured.warnings.contains(&InferenceWarning::TreePresent));
    assert_eq!(measured.columns, 2);
}

#[test]
fn a_page_with_no_text_says_so() {
    let doc = open(page(300.0, 300.0, &[], &[], None));
    let order = doc
        .page(0)
        .expect("a page")
        .inferred_order(&InferenceOptions::default());
    assert!(order.blocks.is_empty());
    assert_eq!(order.warnings, vec![InferenceWarning::NoBodyText]);
}

// ---- the instrument -----------------------------------------------------------

/// **The characters out of stream order are the fewest** whose removal leaves
/// the rest where the stream drew them: the positions outside a longest
/// increasing subsequence of the permutation, checked on written ones. A
/// block read after a longer one is out of place and the longer one is not;
/// a head read first and a number read last around a longer body are; a
/// swap of neighbours costs one, not two; a reversal keeps one in place.
#[test]
fn the_fewest_characters_out_of_stream_order_are_found() {
    let out = |permutation: &[usize]| -> Vec<usize> {
        reading_order_support::out_of_stream_order(permutation)
            .iter()
            .enumerate()
            .filter(|(_, out)| **out)
            .map(|(at, _)| at)
            .collect()
    };
    assert_eq!(out(&[]), Vec::<usize>::new());
    assert_eq!(out(&[0, 1, 2, 3]), Vec::<usize>::new(), "nothing moved");
    assert_eq!(out(&[2, 3, 4, 5, 6, 0, 1]), [5, 6]);
    assert_eq!(out(&[5, 6, 7, 1, 2, 3, 4, 0]), [0, 1, 2, 7]);
    assert_eq!(out(&[1, 0, 2, 3]).len(), 1);
    assert_eq!(out(&[4, 3, 2, 1, 0]).len(), 4);

    // `moved()` counts every index that changed: on the head-and-number
    // permutation, all eight characters, where four were read out of place.
    let order = tinker_pdf::InferredOrder {
        permutation: vec![5, 6, 7, 1, 2, 3, 4, 0],
        ..tinker_pdf::InferredOrder::default()
    };
    assert_eq!(order.moved(), 8);
}

/// **The pair score counts inversions**, checked against arithmetic: the
/// identity agrees on all `n(n-1)/2` pairs, the reversal on none, one swap of
/// neighbours costs one pair, and a character the answer does not hold is not
/// a pair at all.
#[test]
fn the_pair_score_counts_inversions() {
    let keys: Vec<Key> = (0..40u64).map(|i| (i, 0, "x".to_string())).collect();
    let n = keys.len() as u64;
    let all = n * (n - 1) / 2;
    assert_eq!(
        pair_agreement(&keys, &keys),
        Agreement {
            pairs: all,
            agreeing: all
        }
    );
    let reversed: Vec<Key> = keys.iter().rev().cloned().collect();
    assert_eq!(pair_agreement(&keys, &reversed).agreeing, 0);
    let mut swapped = keys.clone();
    swapped.swap(10, 11);
    assert_eq!(pair_agreement(&keys, &swapped).agreeing, all - 1);
    let mut extra = keys.clone();
    extra.push((999, 0, "y".to_string()));
    assert_eq!(pair_agreement(&keys, &extra).pairs, all);
    // A repeated key is told apart by occurrence, so a fake bold is two
    // characters and not one.
    let doubled = vec![keys[0].clone(), keys[0].clone(), keys[1].clone()];
    assert_eq!(pair_agreement(&doubled, &doubled).pairs, 3);
}

/// **The baseline, before the inference**: the content stream's order scored
/// against the tree on the headline builder fixture. A multi-column fixture
/// is fit for purpose only if the stream falls short of the tree, and a
/// one-column one only if it does not, so both are asserted here, where
/// nothing else is being measured.
#[test]
fn the_streams_baseline_on_the_fixtures_is_measured_first() {
    let rows = 30;
    let runs = two_columns(rows);
    let read = identity(runs.len());
    let interleaved = open(page(612.0, 792.0, &runs, &across(rows, 2), Some(&read)));
    let scored = Scored::read(&interleaved, 0).expect("a tagged page");
    let stream = scored.stream_agreement();
    println!(
        "two interleaved columns: stream {:.4} ({} of {} pairs)",
        stream.score(),
        stream.agreeing,
        stream.pairs
    );
    assert!(stream.pairs > 0);
    assert!(
        !stream.at_least(9, 10),
        "the stream scores {}: too near agreement for the fixture to test anything",
        stream.score()
    );

    let draw: Vec<usize> = (0..runs.len()).collect();
    let in_order = open(page(612.0, 792.0, &runs, &draw, Some(&read)));
    let scored = Scored::read(&in_order, 0).expect("a tagged page");
    assert!(scored.stream_agreement().at_least(1, 1));
}

/// **The score sees a page drawn out of order.** One column, its lines drawn
/// in a seeded shuffle and tagged in reading order: the stream's agreement
/// falls from 1 to well below it, which is the measurement the census rests
/// on — an instrument that read a shuffled page as agreeing would make every
/// later number meaningless.
#[test]
fn the_score_sees_a_shuffled_page() {
    let runs: Vec<Run> = (0..40)
        .map(|row| run(72.0, 740.0 - row as f64 * 12.0, 10.0, prose(row, 70)))
        .collect();
    let read = identity(runs.len());
    let mut draw: Vec<usize> = (0..runs.len()).collect();
    // A fixed linear-congruential shuffle: the same order on every run.
    let mut state = 0x2545_f491_u64;
    for i in (1..draw.len()).rev() {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let j = (state >> 33) as usize % (i + 1);
        draw.swap(i, j);
    }
    let shuffled = open(page(612.0, 792.0, &runs, &draw, Some(&read)));
    let stream = Scored::read(&shuffled, 0)
        .expect("tagged")
        .stream_agreement();
    println!("shuffled column: stream {:.4}", stream.score());
    assert!(!stream.at_least(3, 4), "stream {}", stream.score());
    let in_order: Vec<usize> = (0..runs.len()).collect();
    let ordered = open(page(612.0, 792.0, &runs, &in_order, Some(&read)));
    assert!(Scored::read(&ordered, 0)
        .expect("tagged")
        .stream_agreement()
        .at_least(1, 1));
}

// ---- columns ----------------------------------------------------------------

/// **The headline fixture.** Two columns drawn line by line across the page,
/// tagged column by column: the stream interleaves them and the tree does not.
///
/// The stream's pair agreement with the tree is printed and asserted to fall
/// short of the floor; the inference's, with the tree hidden, is asserted at
/// it — every pair the right way round — and walking the tree crosses no
/// column the inference found.
#[test]
fn two_interleaved_columns_read_down_one_and_then_the_other() {
    let rows = 30;
    let runs = two_columns(rows);
    let read = identity(runs.len());
    let doc = open(page(612.0, 792.0, &runs, &across(rows, 2), Some(&read)));
    let scored = Scored::read(&doc, 0).expect("a tagged page");

    let stream = scored.stream_agreement();
    let inferred = scored.inferred_agreement();
    println!(
        "two interleaved columns: stream {:.4} ({} of {} pairs), inferred {:.4}",
        stream.score(),
        stream.agreeing,
        stream.pairs,
        inferred.score()
    );
    assert!(stream.pairs > 0 && stream.pairs == inferred.pairs);
    assert!(
        !stream.at_least(1, 1),
        "the stream already reads the fixture right, so it proves nothing"
    );
    assert!(
        stream.score() < 0.9,
        "the stream scores {}, too near the floor to be a test",
        stream.score()
    );
    assert!(
        inferred.at_least(1, 1),
        "the inference scored {} against the tree",
        inferred.score()
    );
    assert_eq!(scored.inferred.columns, 2);
    assert_eq!(scored.crossings(), 0);
    // And the same page untagged reads the same, with no tree to hide.
    let untagged = open(page(612.0, 792.0, &runs, &across(rows, 2), None));
    let order = untagged
        .page(0)
        .expect("a page")
        .inferred_order(&InferenceOptions::default());
    assert_eq!(order.plain_text(), read_text(&runs, &read));
    assert!(order.warnings.is_empty(), "{:?}", order.warnings);
}

/// **Where the stream was already right, nothing moves**: two columns drawn
/// column by column.
#[test]
fn columns_drawn_in_order_are_left_in_order() {
    let runs = two_columns(30);
    let draw: Vec<usize> = (0..runs.len()).collect();
    let doc = open(page(612.0, 792.0, &runs, &draw, None));
    let order = doc
        .page(0)
        .expect("a page")
        .inferred_order(&InferenceOptions::default());
    assert_eq!(order.columns, 2);
    assert_eq!(order.moved(), 0, "{}", order.plain_text());
    assert!(order
        .blocks
        .iter()
        .all(|b| b.role == Role::Body && b.column.is_some()));
}

/// **A heading across both columns reads before them, and a paragraph across
/// both in the middle of the page between the columns above it and the
/// columns below** (`css-multicol-1` §6's `column-span: all`, drawn by hand).
/// The stream draws the lower set first, the spanning paragraph last and the
/// heading in the middle.
#[test]
fn a_spanning_block_is_read_between_the_column_sets_it_divides() {
    // At sixteen points the heading runs from 72 to about 420, well across
    // the gap at 280 to 324.
    let mut runs = vec![run(
        72.0,
        740.0,
        16.0,
        "A Heading Set Across Both The Columns",
    )];
    // Upper set: two columns of eight lines.
    for column in 0..2 {
        let x = if column == 0 { 72.0 } else { 324.0 };
        for row in 0..8 {
            runs.push(run(
                x,
                700.0 - row as f64 * 12.0,
                10.0,
                prose(column * 100 + row, 40),
            ));
        }
    }
    // The spanning paragraph, two lines across the whole measure.
    runs.push(run(72.0, 590.0, 10.0, prose(500, 96)));
    runs.push(run(72.0, 578.0, 10.0, prose(501, 60)));
    // Lower set: two columns of eight lines.
    for column in 0..2 {
        let x = if column == 0 { 72.0 } else { 324.0 };
        for row in 0..8 {
            runs.push(run(
                x,
                550.0 - row as f64 * 12.0,
                10.0,
                prose(column * 100 + 50 + row, 40),
            ));
        }
    }
    let read = identity(runs.len());
    // Lower set first, then the heading, then the upper set, then the span.
    let mut draw: Vec<usize> = (19..runs.len()).collect();
    draw.push(0);
    draw.extend(1..17);
    draw.extend([17, 18]);
    let doc = open(page(612.0, 792.0, &runs, &draw, Some(&read)));
    let scored = Scored::read(&doc, 0).expect("tagged");
    let stream = scored.stream_agreement();
    let inferred = scored.inferred_agreement();
    println!(
        "spanning blocks: stream {:.4}, inferred {:.4}",
        stream.score(),
        inferred.score()
    );
    assert!(!stream.at_least(1, 1));
    assert!(inferred.at_least(1, 1), "inferred {}", inferred.score());
    assert_eq!(scored.inferred.columns, 2);
    assert_eq!(scored.crossings(), 0);
    let spanners: Vec<_> = scored
        .inferred
        .blocks
        .iter()
        .filter(|b| b.column.is_none())
        .collect();
    assert_eq!(spanners.len(), 2, "the heading and the spanning paragraph");
}

/// Three columns are two gaps, found in one pass.
#[test]
fn three_columns_read_left_to_right() {
    let rows = 20;
    let mut runs = Vec::new();
    for column in 0..3 {
        let x = 54.0 + column as f64 * 176.0;
        for row in 0..rows {
            runs.push(run(
                x,
                720.0 - row as f64 * 12.0,
                10.0,
                prose(column * 1000 + row, 26),
            ));
        }
    }
    let read = identity(runs.len());
    let doc = open(page(612.0, 792.0, &runs, &across(rows, 3), Some(&read)));
    let scored = Scored::read(&doc, 0).expect("tagged");
    assert!(!scored.stream_agreement().at_least(1, 1));
    assert!(scored.inferred_agreement().at_least(1, 1));
    assert_eq!(scored.inferred.columns, 3);
    assert_eq!(scored.crossings(), 0);
}

/// The column rule is in ems: the same two-column page at 7 and at 14 points,
/// its gap a fixed one and a half ems, is two columns at both sizes; and a gap
/// of three quarters of an em — below [`COLUMN_GAP_EMS`] and within a factor
/// of two of it — is one column at both, with the near miss named.
#[test]
fn the_column_gap_is_measured_in_ems_of_the_page() {
    for size in [7.0, 14.0] {
        for (gap_ems, columns) in [(1.5, 2usize), (0.75, 1usize)] {
            assert!((gap_ems >= COLUMN_GAP_EMS) == (columns == 2));
            let rows = 20;
            // Each line is exactly `width` points of `x`: one character per
            // half em, so the gap is what the arithmetic says.
            let chars = 30usize;
            let width = chars as f64 * size * 0.5; // Helvetica's `x` is 500 units
            let mut runs = Vec::new();
            for column in 0..2 {
                let x = 40.0 + column as f64 * (width + gap_ems * size);
                for row in 0..rows {
                    runs.push(run(
                        x,
                        740.0 - row as f64 * size * 1.2,
                        size,
                        "x".repeat(chars),
                    ));
                }
            }
            let doc = open(page(1400.0, 792.0, &runs, &across(rows, 2), None));
            let order = doc
                .page(0)
                .expect("a page")
                .inferred_order(&InferenceOptions::default());
            assert_eq!(order.columns, columns, "{size} pt, {gap_ems} em");
            if columns == 1 {
                assert!(
                    order
                        .warnings
                        .iter()
                        .any(|w| matches!(w, InferenceWarning::ColumnsAmbiguous { .. })),
                    "{size} pt: the near miss was not named: {:?}",
                    order.warnings
                );
                assert_eq!(order.moved(), 0, "one column, drawn in order, moved");
            }
        }
    }
}

/// **Labels beside their values are not two columns.** Short labels at the
/// left, each value on the label's baseline: the whitespace between them is a
/// gap by width and height, and reading every label before any value is the
/// one order nobody wants. The labels are a column narrower than
/// [`tinker_pdf::reading_order::COLUMN_MIN_WIDTH_EMS`], so the page is one
/// column and the near miss is named.
#[test]
fn labels_beside_their_values_are_one_column() {
    let labels = [
        "Name",
        "Address",
        "City",
        "Telephone",
        "Account",
        "Reference",
        "Date",
        "Signed",
    ];
    let mut runs = Vec::new();
    let mut draw = Vec::new();
    for (row, label) in labels.iter().enumerate() {
        let y = 700.0 - row as f64 * 14.0;
        draw.push(runs.len());
        runs.push(run(72.0, y, 10.0, *label));
        draw.push(runs.len());
        runs.push(run(200.0, y, 10.0, prose(row, 50)));
    }
    let doc = open(page(612.0, 792.0, &runs, &draw, None));
    let order = doc
        .page(0)
        .expect("a page")
        .inferred_order(&InferenceOptions::default());
    assert_eq!(order.columns, 1, "{}", order.plain_text());
    assert_eq!(order.moved(), 0);
    assert!(order
        .warnings
        .iter()
        .any(|w| matches!(w, InferenceWarning::ColumnsAmbiguous { .. })));
    // The table inference finds an aligned table here; nothing the page drew
    // bounds it, so it is not handed off, and the lines are read as lines.
    let tables = doc
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    assert_eq!(tables.tables.len(), 1);
    assert_eq!(tables.tables[0].evidence, TableEvidence::Aligned);
    assert!(!order
        .warnings
        .iter()
        .any(|w| matches!(w, InferenceWarning::TableSuspected { .. })));
}

/// **Right-to-left columns read right to left.** Two columns of Hebrew,
/// drawn left column first; the tree reads the right column first, as a
/// Hebrew page is read, and so does the inference, because most of the
/// page's lines are right-to-left.
#[test]
fn right_to_left_columns_read_from_the_right() {
    use epub_support::typeface::Face;
    use tinker_pdf_cos::build::{Glyph, PlacedGlyph};
    const LETTERS: &str = "\u{5D0}\u{5D1}\u{5D2}\u{5D3}\u{5D4}\u{5D5}\u{5D6}\u{5D7}\u{5D8}\u{5D9}";
    let face = Face::new("Fixture Hebrew", &format!("{LETTERS} "));
    let program = face.build();
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F0", b"FixtureHebrew", &program));
    let letters: Vec<char> = LETTERS.chars().collect();
    let rows = 12usize;
    // The face's 500-unit advance at ten points.
    let (size, advance) = (10.0, 5.0);
    // (x of the column's left edge, its position in reading order): the
    // right column is read first.
    let columns = [(60.0, 1u64), (330.0, 0u64)];
    let mut lines: Vec<(Vec<u8>, u64)> = Vec::new();
    for (left, reading) in columns {
        for row in 0..rows {
            // Forty glyphs in visual order, a space every fifth.
            let texts: Vec<String> = (0..40)
                .map(|i| {
                    if i % 5 == 4 {
                        " ".to_string()
                    } else {
                        letters[(row * 3 + i + reading as usize) % letters.len()].to_string()
                    }
                })
                .collect();
            let glyphs: Vec<PlacedGlyph<'_>> = texts
                .iter()
                .enumerate()
                .map(|(i, text)| PlacedGlyph {
                    glyph: Glyph {
                        id: face
                            .glyph_of(text.chars().next().expect("one character"))
                            .expect("the face covers the page"),
                        text,
                    },
                    x: i as f64 * advance,
                    rise: 0.0,
                })
                .collect();
            let mut content = Vec::new();
            let y = 720.0 - row as f64 * 12.0;
            assert!(builder.glyph_run(
                &mut content,
                b"F0",
                size,
                [1.0, 0.0, 0.0, 1.0, left, y],
                &glyphs
            ));
            lines.push((content, reading * rows as u64 + row as u64));
        }
    }
    builder.add_page(612.0, 792.0, |page| {
        for (content, order) in &lines {
            page.tagged_keyed(b"P", order + 1, *order, |p| p.raw(content));
        }
    });
    let doc = open(built("right to left columns read from the right", builder));
    let scored = Scored::read(&doc, 0).expect("tagged");
    let stream = scored.stream_agreement();
    println!("right-to-left columns: stream {:.4}", stream.score());
    assert!(!stream.at_least(1, 1), "the stream already reads it right");
    assert!(
        scored.inferred_agreement().at_least(1, 1),
        "inferred {}",
        scored.inferred_agreement().score()
    );
    assert_eq!(scored.inferred.columns, 2);
    // Column 0 is the one read first, which is the right-hand one.
    let first = scored.inferred.blocks.first().expect("blocks");
    assert_eq!(first.column, Some(0));
    assert!(
        first.quad.ll.0 > 300.0,
        "the first block read is not the right column"
    );
}

// ---- running heads, running feet and page numbers ------------------------------

/// One page of a book with page furniture: a running head (`head`, at the
/// top, left or right), the page's number centred at the foot, and between
/// them two columns of body text drawn line by line across both, tagged
/// column by column. The furniture is drawn as `/Artifact /Pagination`
/// (14.8.2.2) where `marked`, which is what a producer that marks it writes,
/// and as plain content where not; the stream draws the number first, the
/// body next and the head last.
fn furnished_page(
    builder: &mut DocumentBuilder,
    head: &str,
    head_right: bool,
    number: &str,
    seed: usize,
    marked: bool,
) {
    let rows = 20;
    let runs = two_columns(rows)
        .into_iter()
        .enumerate()
        .map(|(at, r)| Run {
            text: prose(seed * 1000 + at, r.text.len()),
            ..r
        })
        .collect::<Vec<_>>();
    let draw = across(rows, 2);
    builder.add_page(612.0, 792.0, |page| {
        let artifact = |page: &mut tinker_pdf_cos::build::PageBuilder,
                        subtype: &str,
                        x: f64,
                        y: f64,
                        text: &str| {
            if marked {
                page.raw(
                    format!("/Artifact <</Type /Pagination /Subtype /{subtype}>> BDC\n").as_bytes(),
                );
            }
            page.text(b"F1", 9.0, x, y, text);
            if marked {
                page.raw(b"EMC\n");
            }
        };
        artifact(page, "Footer", 300.0, 40.0, number);
        for &at in &draw {
            let r = &runs[at];
            page.tagged_keyed(b"P", at as u64 + 1, at as u64, |p| {
                p.text(b"F1", r.size, r.x, r.y, &r.text);
            });
        }
        let x = if head_right { 420.0 } else { 72.0 };
        artifact(page, "Header", x, 760.0, head);
    });
}

/// A book with a verso head, a recto head and page numbers, its furniture
/// `marked` or not.
fn furnished_book(pages: usize, marked: bool) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    for at in 0..pages {
        let (head, right) = if at % 2 == 0 {
            ("A Treatise On Columns", false)
        } else {
            ("Chapter Two: The Gap", true)
        };
        furnished_page(&mut builder, head, right, &(at + 1).to_string(), at, marked);
    }
    open(built("furnished book", builder))
}

/// The characters of page `index`'s lines that read one of `texts`: the
/// truth for furniture drawn unmarked, which the fixture knows by its words.
fn line_keys(doc: &Document, index: u32, texts: &[&str]) -> BTreeSet<Key> {
    doc.page(index)
        .expect("a page")
        .text()
        .lines()
        .iter()
        .filter(|line| texts.contains(&line.text.as_str()))
        .flat_map(|line| line.chars.iter())
        .map(reading_order_support::key)
        .collect()
}

/// **Running heads and page numbers are found by their recurring, and set
/// aside first and last.** Six pages, a verso head and a recto head each
/// recurring on every other page, a page number at each foot counting up,
/// and two columns of body between them drawn across the page, the furniture
/// drawn unmarked, as a producer that marks nothing draws it: marked, it
/// keeps its stream place instead (MS-16). The truth is each page's head and
/// number, known by their words; the stream's order calls nothing furniture,
/// so its recall is zero and the inference's is asserted at one, with
/// precision one.
#[test]
fn running_heads_and_page_numbers_are_found_by_recurring_and_set_aside() {
    let doc = furnished_book(6, false);
    let furniture = [Role::RunningHead, Role::RunningFoot, Role::PageNumber];
    let mut total = reading_order_support::RoleScore::default();
    for index in 0..doc.page_count() {
        let scored = Scored::read(&doc, index).expect("tagged");
        let head = if index % 2 == 0 {
            "A Treatise On Columns"
        } else {
            "Chapter Two: The Gap"
        };
        let number = (index + 1).to_string();
        let truth = line_keys(&doc, index, &[head, &number]);
        assert_eq!(
            truth.len(),
            head.chars().count() + number.len(),
            "page {index}: the head and the number, each a line of the page"
        );
        let score = reading_order_support::role_score(&scored.inferred, &furniture, &truth);
        total = total.plus(score);

        let blocks = &scored.inferred.blocks;
        let first = blocks.first().expect("blocks");
        let last = blocks.last().expect("blocks");
        assert_eq!(first.role, Role::RunningHead, "page {index}");
        assert_eq!(last.role, Role::PageNumber, "page {index}");
        assert_eq!(last.lines[0].text, (index + 1).to_string());
        assert!(blocks[1..blocks.len() - 1]
            .iter()
            .all(|b| b.role == Role::Body));
        // The body between them reads down its columns.
        assert!(scored.inferred_agreement().at_least(1, 1), "page {index}");
        assert!(!scored.stream_agreement().at_least(9, 10), "page {index}");
        assert_eq!(scored.inferred.columns, 2);
    }
    println!(
        "furniture: called {} correct {}, truth {} chars found {}",
        total.called, total.correct, total.truth, total.found
    );
    assert!(total.precision_at_least(1, 1), "{total:?}");
    assert!(total.recall_at_least(1, 1), "{total:?}");
}

/// **Marked furniture is read where its stream drew it**, with the tree
/// hidden (MS-16): the same six pages, their heads and numbers drawn as
/// `/Artifact /Pagination`, read the number first and the head last, as the
/// stream drew them, each an `Artifact` block holding exactly the marked
/// characters, and call nothing furniture; the body between them still reads
/// down its columns.
#[test]
fn marked_furniture_is_read_where_its_stream_drew_it() {
    let doc = furnished_book(6, true);
    for index in 0..doc.page_count() {
        let scored = Scored::read(&doc, index).expect("tagged");
        let blocks = &scored.inferred.blocks;
        let first = blocks.first().expect("blocks");
        let last = blocks.last().expect("blocks");
        assert_eq!(first.role, Role::Artifact, "page {index}");
        assert_eq!(first.lines[0].text, (index + 1).to_string());
        assert_eq!(last.role, Role::Artifact, "page {index}");
        assert!(
            ["A Treatise On Columns", "Chapter Two: The Gap"]
                .contains(&last.lines[0].text.as_str()),
            "page {index}: {}",
            last.lines[0].text
        );
        assert!(blocks.iter().all(|b| !matches!(
            b.role,
            Role::RunningHead | Role::RunningFoot | Role::PageNumber
        )));
        let read: BTreeSet<Key> = blocks
            .iter()
            .filter(|b| b.role == Role::Artifact)
            .flat_map(|b| b.lines.iter().flat_map(|l| l.chars.iter()))
            .map(reading_order_support::key)
            .collect();
        assert_eq!(
            read,
            reading_order_support::artifact_keys(&doc, index),
            "page {index}: the artifact blocks hold the marked characters"
        );
        assert!(scored.inferred_agreement().at_least(1, 1), "page {index}");
    }
}

/// **A book drawn in its reading order moves nothing with its furniture
/// marked** (MS-16): six pages of one column, each drawing its number at the
/// foot first, its lines top to bottom and its head last, the two marked
/// `/Artifact /Pagination`, read with the tree hidden, keep every character
/// where the stream drew it. Drawn unmarked, the same furniture is found by
/// its recurring and read first and last.
#[test]
fn a_book_drawn_in_reading_order_moves_nothing_with_its_furniture_marked() {
    let book = |marked: bool| {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        for at in 0..6 {
            builder.add_page(612.0, 792.0, |page| {
                let furniture = |page: &mut tinker_pdf_cos::build::PageBuilder,
                                 subtype: &str,
                                 y: f64,
                                 text: &str| {
                    if marked {
                        page.raw(
                            format!("/Artifact <</Type /Pagination /Subtype /{subtype}>> BDC\n")
                                .as_bytes(),
                        );
                    }
                    page.text(b"F1", 9.0, 300.0, y, text);
                    if marked {
                        page.raw(b"EMC\n");
                    }
                };
                furniture(page, "Footer", 40.0, &(at + 1).to_string());
                for row in 0..20 {
                    let y = 700.0 - row as f64 * 14.0;
                    page.text(b"F1", 10.0, 72.0, y, &prose(at * 100 + row, 70));
                }
                furniture(page, "Header", 760.0, "A Treatise On Columns");
            });
        }
        open(built(
            "a book drawn in reading order moves nothing with its furniture marked",
            builder,
        ))
    };
    let marked = book(true);
    for index in 0..marked.page_count() {
        let order = marked.inferred_order(index, &hidden()).expect("a page");
        assert_eq!(order.moved(), 0, "page {index}: {}", order.plain_text());
    }
    let unmarked = book(false);
    let order = unmarked.inferred_order(2, &hidden()).expect("page three");
    assert_eq!(
        order.blocks.first().map(|b| b.role),
        Some(Role::RunningHead)
    );
    assert_eq!(order.blocks.last().map(|b| b.role), Some(Role::PageNumber));
    assert!(order.moved() > 0, "{}", order.plain_text());
}

/// **Artifact text is read where its stream drew it, not where it lies**
/// (MS-16): a page of one column drawn top to bottom and, after it, a line an
/// `/Artifact` scope marks, set between the column's first two lines, read
/// with the tree hidden, stays last, as drawn, and nothing moves.
#[test]
fn artifact_text_is_read_where_its_stream_drew_it_not_where_it_lies() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        for row in 0..10 {
            let y = 600.0 - row as f64 * 24.0;
            page.text(b"F1", 10.0, 72.0, y, &prose(row, 60));
        }
        page.raw(b"/Artifact BMC\n");
        page.text(b"F1", 10.0, 72.0, 588.0, "a note set between two lines");
        page.raw(b"EMC\n");
    });
    let doc = open(built(
        "artifact text is read where its stream drew it not where it lies",
        builder,
    ));
    let order = doc.inferred_order(0, &hidden()).expect("the page");
    assert_eq!(order.moved(), 0, "{}", order.plain_text());
    let last = order.blocks.last().expect("blocks");
    assert_eq!(last.role, Role::Artifact);
    assert_eq!(last.lines[0].text, "a note set between two lines");
    let unmarked = doc
        .inferred_order(0, &InferenceOptions::default())
        .expect("the page");
    assert!(
        unmarked
            .plain_text()
            .lines()
            .all(|line| line != "a note set between two lines"),
        "read as an artifact, it is not the page's text"
    );
}

/// **One page has nothing to compare**: its margin blocks are `Unplaced`
/// where they stand, with the warning that says why, and no block is called a
/// running head or a page number on no evidence.
#[test]
fn a_single_page_has_no_running_heads_only_unplaced_margins() {
    let doc = furnished_book(1, false);
    let order = doc.inferred_order(0, &hidden()).expect("a page");
    assert!(order.blocks.iter().all(|b| !matches!(
        b.role,
        Role::RunningHead | Role::RunningFoot | Role::PageNumber
    )));
    let unplaced: Vec<&str> = order
        .blocks
        .iter()
        .filter(|b| b.role == Role::Unplaced)
        .flat_map(|b| b.lines.iter().map(|l| l.text.as_str()))
        .collect();
    assert_eq!(
        unplaced,
        ["A Treatise On Columns", "1"],
        "{}",
        order.plain_text()
    );
    assert!(order
        .warnings
        .contains(&InferenceWarning::NoCrossPageEvidence {
            pages: 0,
            blocks: 2
        }));
}

/// **A page number needs one neighbour, a running head two.** Two pages: each
/// number is confirmed by the other's, one more than or one less than its
/// own, but each head has one recurrence where two are asked, so it is left
/// `Unplaced` and named.
#[test]
fn two_pages_confirm_their_numbers_and_not_their_heads() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    for at in 0..2 {
        furnished_page(
            &mut builder,
            "A Treatise On Columns",
            false,
            &(at + 7).to_string(),
            at,
            false,
        );
    }
    let doc = open(built(
        "two pages confirm their numbers and not their heads",
        builder,
    ));
    for index in 0..2 {
        let order = doc.inferred_order(index, &hidden()).expect("a page");
        let last = order.blocks.last().expect("blocks");
        assert_eq!(last.role, Role::PageNumber, "page {index}");
        let head = order
            .blocks
            .iter()
            .find(|b| b.lines.iter().any(|l| l.text == "A Treatise On Columns"))
            .expect("the head");
        assert_eq!(head.role, Role::Unplaced, "page {index}");
        assert!(order
            .warnings
            .contains(&InferenceWarning::NoCrossPageEvidence {
                pages: 1,
                blocks: 1
            }));
    }
}

/// **A margin line that recurs nowhere is body**, on a document with pages
/// to compare: a chapter's title at the top of its first page is read where
/// it stands, and so is a numeral that does not count.
#[test]
fn a_margin_line_that_does_not_recur_is_body() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    for at in 0..5 {
        builder.add_page(612.0, 792.0, |page| {
            if at == 2 {
                page.text(b"F1", 16.0, 72.0, 750.0, "Chapter Three");
            }
            // The same numeral on every page is not a page number; it
            // recurs, so it is a running foot.
            page.text(b"F1", 9.0, 300.0, 30.0, "2026");
            for row in 0..20 {
                page.text(
                    b"F1",
                    10.0,
                    72.0,
                    700.0 - row as f64 * 12.0,
                    &prose(at * 50 + row, 80),
                );
            }
        });
    }
    let doc = open(built("a margin line that does not recur is body", builder));
    let order = doc
        .inferred_order(2, &InferenceOptions::default())
        .expect("page 3");
    let title = order
        .blocks
        .iter()
        .find(|b| b.lines.iter().any(|l| l.text == "Chapter Three"))
        .expect("the title");
    assert_eq!(title.role, Role::Body);
    let foot = order.blocks.last().expect("blocks");
    assert_eq!(foot.lines[0].text, "2026");
    assert_eq!(foot.role, Role::RunningFoot);
    assert!(order.warnings.is_empty(), "{:?}", order.warnings);
}

/// **The same words elsewhere on the band are not a running head.** Five
/// pages each open with a one-word line, the same word, set at a different
/// place along the top band on every page: it recurs, but never where it
/// stood, so it is body every time.
#[test]
fn a_recurrence_elsewhere_on_the_band_is_not_a_running_head() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    for at in 0..5 {
        builder.add_page(612.0, 792.0, |page| {
            page.text(b"F1", 10.0, 72.0 + at as f64 * 90.0, 760.0, "Summary");
            for row in 0..20 {
                page.text(
                    b"F1",
                    10.0,
                    72.0,
                    700.0 - row as f64 * 12.0,
                    &prose(at * 50 + row, 80),
                );
            }
        });
    }
    let doc = open(built(
        "a recurrence elsewhere on the band is not a running head",
        builder,
    ));
    for index in 0..5 {
        let order = doc
            .inferred_order(index, &InferenceOptions::default())
            .expect("a page");
        assert!(
            order.blocks.iter().all(|b| b.role == Role::Body),
            "page {index}: {:?}",
            order.blocks.iter().map(|b| b.role).collect::<Vec<_>>()
        );
    }
}

/// **"Page 3 of 9" recurs**, its digits masked; and a roman page number
/// counts like an arabic one.
#[test]
fn masked_and_roman_page_furniture_is_found() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    let romans = ["iii", "iv", "v", "vi", "vii"];
    for (at, roman) in romans.iter().enumerate() {
        builder.add_page(612.0, 792.0, |page| {
            page.text(b"F1", 9.0, 72.0, 760.0, &format!("Page {} of 9", at + 3));
            page.text(b"F1", 9.0, 300.0, 30.0, roman);
            for row in 0..20 {
                page.text(
                    b"F1",
                    10.0,
                    72.0,
                    700.0 - row as f64 * 12.0,
                    &prose(at * 50 + row, 80),
                );
            }
        });
    }
    let doc = open(built("masked and roman page furniture is found", builder));
    for index in 0..5 {
        let order = doc
            .inferred_order(index, &InferenceOptions::default())
            .expect("a page");
        assert_eq!(
            order.blocks.first().map(|b| b.role),
            Some(Role::RunningHead),
            "page {index}"
        );
        assert_eq!(
            order.blocks.last().map(|b| b.role),
            Some(Role::PageNumber),
            "page {index}"
        );
    }
}

/// **The answer for a page does not depend on how it was asked for**: one page
/// at a time and the whole document at once give the same order, role for
/// role, with the furniture found across the pages and with it marked.
#[test]
fn every_way_of_asking_gives_the_same_order() {
    for marked in [false, true] {
        every_way_of_asking_gives_the_same_order_of(&furnished_book(6, marked));
    }
}

fn every_way_of_asking_gives_the_same_order_of(doc: &Document) {
    let all = doc.inferred_orders(0..doc.page_count(), &hidden());
    assert_eq!(all.len(), 6);
    for (index, together) in all.iter().enumerate() {
        let alone = doc.inferred_order(index as u32, &hidden()).expect("a page");
        let page = doc
            .page(index as u32)
            .expect("a page")
            .inferred_order(&hidden());
        for other in [&alone, &page] {
            assert_eq!(other.plain_text(), together.plain_text(), "page {index}");
            assert_eq!(other.permutation, together.permutation, "page {index}");
            let roles =
                |o: &tinker_pdf::InferredOrder| o.blocks.iter().map(|b| b.role).collect::<Vec<_>>();
            assert_eq!(roles(other), roles(together), "page {index}");
        }
    }
}

/// An untagged book of `pages` pages: a verso head and a recto head, the
/// page's number at its foot, and two columns of body drawn line by line
/// across both, so each page's furniture is found only by reading the pages
/// around it.
fn untagged_book(pages: usize) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    for at in 0..pages {
        let runs: Vec<Run> = two_columns(16)
            .into_iter()
            .enumerate()
            .map(|(line, r)| Run {
                text: prose(at * 1000 + line, r.text.len()),
                ..r
            })
            .collect();
        builder.add_page(612.0, 792.0, |page| {
            let head = if at % 2 == 0 {
                "A Treatise On Columns"
            } else {
                "Chapter Two: The Gap"
            };
            page.text(b"F1", 9.0, 72.0, 760.0, head);
            for line in across(16, 2) {
                let r = &runs[line];
                page.text(b"F1", r.size, r.x, r.y, &r.text);
            }
            page.text(b"F1", 9.0, 300.0, 40.0, &(at + 1).to_string());
        });
    }
    open(built("untagged book", builder))
}

/// Everything an inferred order says, to compare two of one page.
fn said(order: &tinker_pdf::InferredOrder) -> String {
    let blocks: Vec<_> = order
        .blocks
        .iter()
        .map(|b| (b.role, b.section, b.column, b.start, b.lines.len()))
        .collect();
    format!(
        "{}\n{blocks:?}\n{} columns\n{:?}\n{:?}",
        order.plain_text(),
        order.columns,
        order.permutation,
        order.warnings
    )
}

/// **P-02.7: batch inference interprets each page once.** Over a book of 40
/// pages whose furniture is found only by reading the pages around each, a
/// batch interprets 40 pages — each page once, for its own order and for its
/// neighbours' margin bands — where asking a page at a time interprets each
/// page and the up to 16 around it again; and every page's order is the one
/// it is given alone. A batch over part of the book interprets its pages and
/// the neighbours outside it once each, and a tagged book's pages, declined
/// for their tree, once each.
#[test]
fn batch_inference_interprets_each_page_once() {
    const PAGES: u32 = 40;
    let doc = untagged_book(PAGES as usize);
    let options = InferenceOptions::default();
    let (orders, stats) = doc.inferred_orders_counted(0..PAGES, &options);
    assert_eq!(orders.len(), PAGES as usize);
    assert_eq!(stats.pages_interpreted, u64::from(PAGES), "{stats:?}");
    for (index, together) in (0..PAGES).zip(&orders) {
        let alone = doc.page(index).expect("a page").inferred_order(&options);
        assert_eq!(said(&alone), said(together), "page {index}");
        assert_eq!(
            together.blocks.first().map(|b| b.role),
            Some(Role::RunningHead),
            "page {index}: the furniture is found across the pages"
        );
    }
    // The orders handed out a page at a time are the orders listed.
    let streamed: Vec<(u32, String)> = doc
        .inferred_pages(0..PAGES, &options)
        .map(|(index, order)| (index, said(&order)))
        .collect();
    let listed: Vec<(u32, String)> = (0..PAGES).zip(orders.iter().map(said)).collect();
    assert_eq!(streamed, listed);

    // A page at a time reads its whole window again: itself and up to eight
    // on either side, 608 pages for the book where the batch reads 40.
    let half = 8u32;
    let window = |index: u32| u64::from(1 + index.min(half) + (PAGES - 1 - index).min(half));
    let windows: u64 = (0..PAGES).map(window).sum();
    for index in [0, 1, 7, 8, 20, 32, 39] {
        let (_, alone) = doc.inferred_orders_counted(index..index + 1, &options);
        assert_eq!(alone.pages_interpreted, window(index), "page {index}");
    }

    // Part of the book: pages 10 to 19 and the eight on either side.
    let (part, stats) = doc.inferred_orders_counted(10..20, &options);
    assert_eq!(part.len(), 10);
    assert_eq!(stats.pages_interpreted, 10 + 2 * u64::from(half));
    for (index, together) in (10..20).zip(&part) {
        assert_eq!(
            said(together),
            said(&orders[index as usize]),
            "page {index}"
        );
    }

    // A tagged book declines for its tree, reading each page once; with the
    // tree hidden it is inferred, each page once too.
    let tagged = furnished_book(PAGES as usize, false);
    for options in [InferenceOptions::default(), hidden()] {
        let (orders, stats) = tagged.inferred_orders_counted(0..PAGES, &options);
        assert_eq!(stats.pages_interpreted, u64::from(PAGES), "{options:?}");
        for (index, together) in (0..PAGES).zip(&orders) {
            let alone = tagged.page(index).expect("a page").inferred_order(&options);
            assert_eq!(said(&alone), said(together), "{options:?}, page {index}");
        }
    }
    println!(
        "batch-inference: RAN {PAGES} pages interpreted once each, against {windows} a page at a time"
    );
}

// ---- footnotes ------------------------------------------------------------------

/// How a footnote fixture marks and separates its notes.
#[derive(Clone, Copy)]
struct Notes {
    /// A half-point rule a third of the measure wide over the notes.
    rule: bool,
    /// Note markers raised with `Ts`; otherwise set on the baseline.
    raised: bool,
    /// The body's reference marks raised with `Ts`; otherwise none at all.
    references: bool,
    /// Note 2 set above note 1 on the page, the reverse of its marks.
    swapped: bool,
    /// The notes drawn one after the other after the body, so the text
    /// device makes one block of both.
    together: bool,
}

/// A page of body text with two reference marks and two footnotes, tagged in
/// reading order — every body line a `/P`, every note a `/Note` after the
/// body, in mark order — and drawn note 2 first, then the body, then note 1.
fn footnoted(notes: Notes) -> Document {
    let rows = 20usize;
    let mut body: Vec<String> = Vec::new();
    for row in 0..rows {
        let y = 720.0 - row as f64 * 12.0;
        let text = prose(row, 70);
        let mark = match row {
            3 => Some("1"),
            12 => Some("2"),
            _ => None,
        };
        body.push(match (mark, notes.references) {
            (Some(m), true) => format!(
                "BT /F1 10 Tf 72 {y} Td ({text}) Tj /F1 6 Tf 4 Ts ({m}) Tj 0 Ts /F1 10 Tf ( more) Tj ET\n"
            ),
            _ => format!("BT /F1 10 Tf 72 {y} Td ({text}) Tj ET\n"),
        });
    }
    let note = |mark: &str, y: f64, first: &str, second: &str| -> String {
        let opener = if notes.raised {
            format!("/F1 5 Tf 3 Ts ({mark}) Tj 0 Ts /F1 8 Tf ( {first}) Tj")
        } else {
            format!("/F1 8 Tf ({mark} {first}) Tj")
        };
        format!(
            "BT 72 {y} Td {opener} ET BT /F1 8 Tf 72 {} Td ({second}) Tj ET\n",
            y - 10.0
        )
    };
    let (y1, y2) = if notes.swapped {
        (82.0, 105.0)
    } else {
        (105.0, 82.0)
    };
    let note1 = note(
        "1",
        y1,
        "The first note, at the foot",
        "of the page it annotates.",
    );
    let note2 = note(
        "2",
        y2,
        "The second note, after it.",
        "And its second line.",
    );
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        let key = rows as u64;
        if !notes.together {
            page.tagged_keyed(b"Note", key + 2, key + 1, |p| p.raw(note2.as_bytes()));
        }
        for (row, line) in body.iter().enumerate() {
            page.tagged_keyed(b"P", row as u64 + 1, row as u64, |p| p.raw(line.as_bytes()));
        }
        if notes.rule {
            page.raw(b"0.5 w 72 120 m 222 120 l S\n");
        }
        page.tagged_keyed(b"Note", key + 1, key, |p| p.raw(note1.as_bytes()));
        if notes.together {
            page.tagged_keyed(b"Note", key + 2, key + 1, |p| p.raw(note2.as_bytes()));
        }
    });
    open(built("footnoted", builder))
}

const ALL: Notes = Notes {
    rule: true,
    raised: true,
    references: true,
    swapped: false,
    together: false,
};

/// **Footnotes are read after the body, in the order of their marks.** Two
/// notes under a separator rule, each opening with a raised marker, set at
/// eight points under ten-point body text with two raised reference marks;
/// drawn note 2, body, note 1, and tagged body then the notes. With the tree
/// hidden the inference reads every pair the tree's way, where the stream
/// does not; it calls exactly the two notes footnotes — precision and recall
/// one against the producer's `/Note` elements, where the stream calls none.
#[test]
fn footnotes_are_read_after_the_body_in_mark_order() {
    let doc = footnoted(ALL);
    let scored = Scored::read(&doc, 0).expect("tagged");
    let (stream, inferred) = (scored.stream_agreement(), scored.inferred_agreement());
    println!(
        "footnotes: stream {:.4} inferred {:.4}",
        stream.score(),
        inferred.score()
    );
    assert!(!stream.at_least(1, 1), "the stream already reads it right");
    assert!(inferred.at_least(1, 1), "inferred {}", inferred.score());
    let truth = reading_order_support::note_keys(&doc, 0);
    let score = reading_order_support::role_score(&scored.inferred, &[Role::Footnote], &truth);
    println!("{score:?}");
    assert_eq!((score.called, score.correct), (2, 2));
    assert!(score.recall_at_least(1, 1));
    let notes: Vec<String> = scored
        .inferred
        .blocks
        .iter()
        .filter(|b| b.role == Role::Footnote)
        .map(|b| {
            b.lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    assert!(notes[0].starts_with("1 The first note"), "{notes:?}");
    assert!(notes[1].starts_with("2 The second note"), "{notes:?}");
}

/// **Either sign is enough, and neither is not.** A rule over notes with
/// markers on the baseline: footnotes. Raised markers and no rule:
/// footnotes. Small text at the foot with neither: body, where it stands.
#[test]
fn a_rule_or_a_raised_marker_makes_a_note_and_neither_does_not() {
    for (notes, expect) in [
        (
            Notes {
                raised: false,
                ..ALL
            },
            2usize,
        ),
        (Notes { rule: false, ..ALL }, 2),
        (
            Notes {
                rule: false,
                raised: false,
                ..ALL
            },
            0,
        ),
    ] {
        let doc = footnoted(notes);
        let order = doc.inferred_order(0, &hidden()).expect("a page");
        let found = order
            .blocks
            .iter()
            .filter(|b| b.role == Role::Footnote)
            .count();
        assert_eq!(found, expect, "rule {} raised {}", notes.rule, notes.raised);
    }
}

/// **Mark order, not position order**: note 2 set above note 1 on the page
/// still reads after it, because the body marks 1 first; with no reference
/// marks in the body to go by, the notes read in the order they stand.
#[test]
fn notes_follow_their_marks_and_else_their_places() {
    let doc = footnoted(Notes {
        swapped: true,
        ..ALL
    });
    let order = doc.inferred_order(0, &hidden()).expect("a page");
    let notes: Vec<&str> = order
        .blocks
        .iter()
        .filter(|b| b.role == Role::Footnote)
        .filter_map(|b| b.lines.first().map(|l| l.text.as_str()))
        .collect();
    assert!(
        notes[0].starts_with('1') && notes[1].starts_with('2'),
        "{notes:?}"
    );

    let doc = footnoted(Notes {
        swapped: true,
        references: false,
        ..ALL
    });
    let order = doc.inferred_order(0, &hidden()).expect("a page");
    let notes: Vec<&str> = order
        .blocks
        .iter()
        .filter(|b| b.role == Role::Footnote)
        .filter_map(|b| b.lines.first().map(|l| l.text.as_str()))
        .collect();
    assert!(
        notes[0].starts_with('2') && notes[1].starts_with('1'),
        "{notes:?}"
    );
}

/// **Notes set one after the other are cut at their markers.** Drawn
/// together after the body, the two notes are one block of the text
/// device's; each line opening with a raised marker starts a note of its own.
#[test]
fn notes_set_together_are_cut_at_their_markers() {
    let doc = footnoted(Notes {
        together: true,
        ..ALL
    });
    let order = doc.inferred_order(0, &hidden()).expect("a page");
    let notes: Vec<Vec<&str>> = order
        .blocks
        .iter()
        .filter(|b| b.role == Role::Footnote)
        .map(|b| b.lines.iter().map(|l| l.text.as_str()).collect())
        .collect();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert_eq!(notes[0].len(), 2);
    assert_eq!(notes[1].len(), 2);
}

/// **A rise of zero everywhere changes nothing**: the same page with no
/// glyph raised and no rule drawn calls nothing a footnote, and reads its
/// foot where the columns put it — the monotone property `Glyph::baseline`'s
/// documentation states, asserted on the inference that reads it.
#[test]
fn a_rise_of_zero_everywhere_changes_nothing() {
    let flat = footnoted(Notes {
        rule: false,
        raised: false,
        references: false,
        swapped: false,
        together: false,
    });
    let order = flat.inferred_order(0, &hidden()).expect("a page");
    assert!(order.blocks.iter().all(|b| b.role != Role::Footnote));
    // Read top to bottom: the notes at the foot, in the order they stand.
    let text = order.plain_text();
    let first = text.find("1 The first note").expect("note 1");
    let second = text.find("2 The second note").expect("note 2");
    assert!(first < second);
    assert!(text.find("alpha").expect("body") < first);
}
// ---- one column: the set where nothing may move ------------------------------

/// **One column drawn top to bottom moves nothing**, whatever is in it: a
/// heading over paragraphs, a list, a short last line, a line set larger.
#[test]
fn a_one_column_page_drawn_in_order_moves_nothing() {
    let mut runs = vec![run(72.0, 740.0, 18.0, "One Column")];
    let mut y = 710.0;
    for paragraph in 0..4 {
        for line in 0..6 {
            let length = if line == 5 { 30 } else { 90 };
            runs.push(run(72.0, y, 10.0, prose(paragraph * 10 + line, length)));
            y -= 12.0;
        }
        y -= 10.0;
    }
    for item in 0..4 {
        runs.push(run(90.0, y, 10.0, format!("- {}", prose(90 + item, 30))));
        y -= 12.0;
    }
    let read = identity(runs.len());
    let draw: Vec<usize> = (0..runs.len()).collect();
    let doc = open(page(612.0, 792.0, &runs, &draw, Some(&read)));
    let scored = Scored::read(&doc, 0).expect("tagged");
    assert!(scored.stream_agreement().at_least(1, 1));
    assert!(scored.inferred_agreement().at_least(1, 1));
    assert_eq!(scored.inferred.moved(), 0);
    assert_eq!(scored.inferred.columns, 1);
}

/// **A ragged right edge is not a near miss.** One column of lines from three
/// to nine words long, in order: the whitespace past the short lines' ends is
/// as wide as a gap and as empty, but it has text on one side only, so it is
/// the column's margin and nothing is named.
#[test]
fn a_ragged_edge_is_a_margin_and_not_a_gap() {
    let runs: Vec<Run> = (0..30)
        .map(|row| {
            run(
                72.0,
                720.0 - row as f64 * 12.0,
                10.0,
                prose(row, 20 + (row * 17) % 60),
            )
        })
        .collect();
    let draw: Vec<usize> = (0..runs.len()).collect();
    let doc = open(page(612.0, 792.0, &runs, &draw, None));
    let order = doc
        .page(0)
        .expect("a page")
        .inferred_order(&InferenceOptions::default());
    assert_eq!(order.columns, 1);
    assert_eq!(order.moved(), 0);
    assert!(order.warnings.is_empty(), "{:?}", order.warnings);
}

/// **A page of ten thousand scattered one-glyph lines is inferred, not
/// squared.** Every line its own fragment at its own `x`, which is the input
/// that made each of the column finder's questions a walk over every fragment
/// before they became binary searches; the inference must finish, find no
/// column, and give back a permutation of the page.
#[test]
fn a_page_of_scattered_glyphs_is_inferred_in_bounded_work() {
    let mut content = String::new();
    let mut state = 0x9E37_79B9_u64;
    for _ in 0..10_000 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let x = 20.0 + ((state >> 20) % 5_720) as f64 / 10.0;
        let y = 20.0 + ((state >> 40) % 7_520) as f64 / 10.0;
        content.push_str(&format!("BT /F1 4 Tf {x:.1} {y:.1} Td (o) Tj ET\n"));
    }
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| page.raw(content.as_bytes()));
    let doc = open(built(
        "a page of scattered glyphs is inferred in bounded work",
        builder,
    ));
    let page = doc.page(0).expect("a page");
    let started = std::time::Instant::now();
    let order = page.inferred_order(&InferenceOptions::default());
    println!("10 000 scattered glyphs: {:?}", started.elapsed());
    assert_permutation(
        &order.permutation,
        page.text().lines().iter().map(|l| l.chars.len()).sum(),
        "scattered",
    );
}

/// **Nothing on a committed untagged page moves** that its stream drew top to
/// bottom in one column. `testdata/` is mutool's output and holds no
/// multi-column page; every page there is in the set where nothing may move,
/// and this asserts it is.
#[test]
fn no_committed_untagged_page_moves() {
    let mut pages = 0usize;
    for (name, doc) in committed() {
        if doc.structure().is_some() {
            continue;
        }
        for page in doc.pages() {
            let order = page.inferred_order(&InferenceOptions::default());
            assert_eq!(
                order.moved(),
                0,
                "{name} page {}: {:?}",
                page.index(),
                order.warnings
            );
            pages += 1;
        }
    }
    assert!(pages > 0);
}

// ---- what the inference will not guess -----------------------------------------

#[test]
fn a_sparse_page_looks_for_no_columns() {
    let runs = vec![
        run(72.0, 700.0, 10.0, "left"),
        run(400.0, 700.0, 10.0, "right"),
    ];
    let doc = open(page(612.0, 792.0, &runs, &[0, 1], None));
    let order = doc
        .page(0)
        .expect("a page")
        .inferred_order(&InferenceOptions::default());
    assert_eq!(order.columns, 1);
    assert_eq!(order.moved(), 0);
    assert!(order
        .warnings
        .contains(&InferenceWarning::PageTooSparse { lines: 2 }));
    const { assert!(MIN_COLUMN_LINES > 2) };
}

/// A line drawn at an angle is read where its stream drew it, among the
/// body, as `Unplaced`, and named; a page that is mostly such lines is
/// declined rather than guessed at.
#[test]
fn rotated_lines_are_unplaced_and_a_rotated_page_is_declined() {
    let rotated = |text: &str, y: f64| {
        format!("BT /F1 10 Tf 0.7071 0.7071 -0.7071 0.7071 300 {y} Tm ({text}) Tj ET")
    };
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        page.raw(rotated("DRAFT", 400.0).as_bytes());
        for row in 0..5 {
            page.text(
                b"F1",
                10.0,
                72.0,
                700.0 - row as f64 * 12.0,
                &prose(row, 60),
            );
        }
    });
    builder.add_page(612.0, 792.0, |page| {
        for row in 0..5 {
            page.raw(rotated(&prose(row, 20), 100.0 + row as f64 * 40.0).as_bytes());
        }
        page.text(b"F1", 10.0, 72.0, 700.0, "upright");
    });
    builder.add_page(612.0, 792.0, |page| {
        for row in 0..6 {
            if row == 3 {
                page.raw(rotated("DRAFT", 400.0).as_bytes());
            }
            page.text(
                b"F1",
                10.0,
                72.0,
                700.0 - row as f64 * 12.0,
                &prose(row, 60),
            );
        }
    });
    let doc = open(built(
        "rotated lines are unplaced and a rotated page is declined",
        builder,
    ));
    let order = doc
        .inferred_order(0, &InferenceOptions::default())
        .expect("page one");
    // The text device, not this inference, decides what a line is, and it
    // makes more than one of a word set at 45 degrees; every one of them is
    // counted and read where the stream drew it, first, before the body.
    let first = order.blocks.first().expect("blocks");
    assert_eq!(first.role, Role::Unplaced);
    let unplaced: String = first.lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(unplaced, "DRAFT");
    assert!(order.warnings.contains(&InferenceWarning::RotatedText {
        lines: first.lines.len()
    }));
    assert!(
        order.blocks.iter().skip(1).all(|b| b.role == Role::Body),
        "the upright body is read as body"
    );
    assert_eq!(order.moved(), 0, "{}", order.plain_text());

    // Drawn among the body, it is read among the body, where it was drawn.
    let order = doc
        .inferred_order(2, &InferenceOptions::default())
        .expect("page three");
    assert_eq!(order.moved(), 0, "{}", order.plain_text());
    let at = order
        .blocks
        .iter()
        .position(|b| b.role == Role::Unplaced)
        .expect("the rotated line");
    assert!(
        at > 0 && at + 1 < order.blocks.len(),
        "{at} of {}",
        order.blocks.len()
    );

    let order = doc
        .inferred_order(1, &InferenceOptions::default())
        .expect("page two");
    assert_eq!(order.declined(), Some(DeclineReason::RotatedText));
    assert_eq!(order.moved(), 0);
}

/// Two pages drawn with a vertical composite font (`/Identity-V`, 9.7.4.3)
/// beside Helvetica: on the first, five lines across and one down; on the
/// second, four down and one across. Assembled by hand, because the
/// document builder writes no vertical font; text extraction needs no font
/// program, so none is embedded.
fn vertical_pages() -> Document {
    let down = |x: f64, text: &str| {
        let codes: String = text.bytes().map(|b| format!("{b:04X}")).collect();
        format!("BT /F0 12 Tf {x} 700 Td <{codes}> Tj ET\n")
    };
    let across = |y: f64, text: &str| format!("BT /F1 10 Tf 72 {y} Td ({text}) Tj ET\n");
    let mut first = down(540.0, "VERTICAL");
    for row in 0..5 {
        first.push_str(&across(600.0 - row as f64 * 12.0, &prose(row, 40)));
    }
    let mut second = across(100.0, "across");
    for column in 0..4 {
        second.push_str(&down(500.0 - column as f64 * 30.0, "COLUMNS"));
    }
    let to_unicode = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
        /CMapName /Fixture-UCS def\n\
        1 begincodespacerange <0000> <FFFF> endcodespacerange\n\
        1 beginbfrange <0041> <005A> <0041> endbfrange\n\
        endcmap CMapName currentdict /CMap defineresource pop end end";
    let objects: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
         /Resources << /Font << /F0 5 0 R /F1 6 0 R >> >> /Contents 9 0 R >>"
            .into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
         /Resources << /Font << /F0 5 0 R /F1 6 0 R >> >> /Contents 10 0 R >>"
            .into(),
        "<< /Type /Font /Subtype /Type0 /BaseFont /Fixture /Encoding /Identity-V \
         /DescendantFonts [7 0 R] /ToUnicode 8 0 R >>"
            .into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Fixture \
         /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
         /DW 1000 /CIDToGIDMap /Identity >>"
            .into(),
        format!(
            "<< /Length {} >>\nstream\n{to_unicode}\nendstream",
            to_unicode.len()
        ),
        format!("<< /Length {} >>\nstream\n{first}\nendstream", first.len()),
        format!(
            "<< /Length {} >>\nstream\n{second}\nendstream",
            second.len()
        ),
    ];
    let mut out = String::from("%PDF-1.7\n");
    for (at, object) in objects.iter().enumerate() {
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", at + 1));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\n%%EOF\n",
        objects.len() + 1
    ));
    open(out.into_bytes())
}

/// **A vertical line is read where its stream drew it, as `Unplaced`, and
/// named; a page that is mostly vertical is declined** — the order of
/// vertical lines is not a question this inference answers.
#[test]
fn vertical_lines_are_unplaced_and_a_vertical_page_is_declined() {
    let doc = vertical_pages();
    let page = doc.page(0).expect("page one");
    let vertical: Vec<String> = page
        .text()
        .lines()
        .iter()
        .filter(|l| l.wmode == tinker_pdf::WritingMode::Vertical)
        .map(|l| l.text.clone())
        .collect();
    assert_eq!(
        vertical,
        ["VERTICAL"],
        "the fixture draws one vertical line"
    );
    let order = page.inferred_order(&InferenceOptions::default());
    assert!(
        order
            .warnings
            .contains(&InferenceWarning::VerticalWriting { lines: 1 }),
        "{:?}",
        order.warnings
    );
    // Drawn first, it is read first.
    let first = order.blocks.first().expect("blocks");
    assert_eq!(first.role, Role::Unplaced);
    assert_eq!(first.lines.len(), 1);
    assert_eq!(first.lines[0].text, "VERTICAL");
    assert!(order.blocks.iter().skip(1).all(|b| b.role == Role::Body));
    assert_eq!(order.moved(), 0, "{}", order.plain_text());

    let order = doc
        .inferred_order(1, &InferenceOptions::default())
        .expect("page two");
    assert_eq!(order.declined(), Some(DeclineReason::VerticalWriting));
    assert_eq!(order.moved(), 0);
    assert!(order.blocks.iter().all(|b| b.role == Role::Unplaced));
}

// ---- tables, handed off ---------------------------------------------------------

/// A cell of [`table_page`]'s table: its row, its column, its lines.
const CELLS: [(usize, usize, &[&str]); 6] = [
    (0, 0, &["alpha first", "alpha second"]),
    (0, 1, &["bravo"]),
    (0, 2, &["charlie"]),
    (1, 0, &["delta first", "delta second"]),
    (1, 1, &["echo"]),
    (1, 2, &["foxtrot"]),
];

/// A page holding three lines of a paragraph, a ruled table of two rows by
/// three columns, 72 to 432 across (to 282 in a column) and 600 to 540 down, whose first column's
/// cells each hold two lines, and three lines of a second paragraph. Every
/// paragraph line and every cell is one element of the tree, read in that
/// order, a cell's two lines one element; the text is drawn **baseline by
/// baseline across the page**, as a producer writing lines draws it, so the
/// stream reads a first-column cell's second line after the rest of its row.
///
/// `close` sets the paragraphs one ordinary line from the table's rules,
/// where the text device may run one block through it; otherwise they stand
/// two lines off. With `columns`, the whole is set in the left column of a
/// two-column page, beside a right column of twenty lines drawn
/// interleaved with it.
fn table_page(close: bool, columns: bool, tag: bool) -> Vec<u8> {
    let (above, below) = if close {
        (606.0, 528.0)
    } else {
        (630.0, 510.0)
    };
    let (width, length) = if columns { (210.0, 30) } else { (360.0, 60) };
    let mut lines: Vec<(f64, f64, String, u64)> = Vec::new(); // (x, y, text, element)
    for row in 0..3 {
        lines.push((
            72.0,
            above + (2 - row) as f64 * 12.0,
            prose(row, length),
            row as u64,
        ));
    }
    for (at, (row, column, texts)) in CELLS.iter().enumerate() {
        for (line, text) in texts.iter().enumerate() {
            lines.push((
                76.0 + *column as f64 * width / 3.0,
                588.0 - *row as f64 * 30.0 - line as f64 * 12.0,
                (*text).to_string(),
                3 + at as u64,
            ));
        }
    }
    for row in 0..3 {
        lines.push((
            72.0,
            below - row as f64 * 12.0,
            prose(10 + row, length),
            9 + row as u64,
        ));
    }
    if columns {
        for row in 0..20 {
            lines.push((
                340.0,
                654.0 - row as f64 * 12.0,
                prose(20 + row, 30),
                12 + row as u64,
            ));
        }
    }
    // Baseline by baseline down the page, left to right along each.
    let mut draw: Vec<usize> = (0..lines.len()).collect();
    draw.sort_by(|a, b| {
        let (la, lb) = (&lines[*a], &lines[*b]);
        lb.1.total_cmp(&la.1).then(la.0.total_cmp(&lb.0))
    });
    let mut rules = String::from("0.5 w\n");
    for y in [600.0, 570.0, 540.0] {
        rules.push_str(&format!("72 {y} m {} {y} l S\n", 72.0 + width));
    }
    for column in 0..4 {
        let x = 72.0 + column as f64 * width / 3.0;
        rules.push_str(&format!("{x} 540 m {x} 600 l S\n"));
    }
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        page.raw(rules.as_bytes());
        for at in draw {
            let (x, y, text, element) = &lines[at];
            if tag {
                page.tagged_keyed(b"P", element + 1, *element, |p| {
                    p.text(b"F1", 10.0, *x, *y, text)
                });
            } else {
                page.text(b"F1", 10.0, *x, *y, text);
            }
        }
    });
    built("table page", builder)
}

/// The table's text in its own order: each cell's lines, cell by cell, row
/// by row.
fn table_text() -> Vec<String> {
    CELLS
        .iter()
        .flat_map(|(_, _, texts)| texts.iter().map(|t| (*t).to_string()))
        .collect()
}

/// **A ruled table is read as one block, in its own order, where it
/// stands** — the sibling design's `TableSuspected` handoff, on a ruled-table
/// page. The tree reads each cell whole; the stream reads a first-column
/// cell's second line after the rest of its row, and the inference, which
/// reads lines, would do the same or worse. Handed the table the table
/// inference found, the order agrees with the tree on every pair, the table
/// is one `Table` block whose lines are the table's permutation, and nothing
/// outside it moves — whether the paragraphs stand off the table or one line
/// from its rules.
#[test]
fn a_ruled_table_is_read_as_one_block_in_its_own_order() {
    for close in [false, true] {
        let doc = open(table_page(close, false, true));
        let scored = Scored::read(&doc, 0).expect("a tagged page");
        let stream = scored.stream_agreement();
        let inferred = scored.inferred_agreement();
        println!(
            "ruled table, close {close}: stream {:.4} ({} of {} pairs), inferred {:.4}",
            stream.score(),
            stream.agreeing,
            stream.pairs,
            inferred.score()
        );
        assert!(stream.pairs > 0 && !stream.at_least(1, 1));
        assert!(inferred.at_least(1, 1), "inferred {}", inferred.score());
        assert_eq!(
            scored.inferred.warnings,
            [
                InferenceWarning::TreePresent,
                InferenceWarning::TableSuspected { tables: 1 }
            ]
        );

        let untagged = open(table_page(close, false, false));
        let page = untagged.page(0).expect("a page");
        let order = page.inferred_order(&InferenceOptions::default());
        assert_eq!(
            order.warnings,
            [InferenceWarning::TableSuspected { tables: 1 }]
        );
        let tables: Vec<_> = order
            .blocks
            .iter()
            .filter(|b| b.role == Role::Table)
            .collect();
        assert_eq!(tables.len(), 1);
        let table = tables[0];
        let read: Vec<String> = table.lines.iter().map(|l| l.text.clone()).collect();
        assert_eq!(read, table_text());
        assert_eq!(table.column, Some(0));
        // Its characters are the table inference's, in its order.
        let found = page.inferred_tables(&TableOptions::default());
        assert_eq!(found.tables.len(), 1);
        let held = &found.tables[0].permutation;
        assert_eq!(
            order.permutation.get(table.start..table.start + held.len()),
            Some(held.as_slice())
        );
        // Nothing outside the table moved.
        let span = table.start..table.start + held.len();
        assert!(order
            .permutation
            .iter()
            .enumerate()
            .all(|(at, from)| span.contains(&at) || at == *from));
        assert!(order.moved() > 0);
    }
}

/// **A table in a column is read in that column.** The same page set in the
/// left column of two, its lines drawn interleaved with the right column's:
/// two columns found from the lines outside the table, the table read whole
/// between the left column's paragraphs, and every pair the tree's way —
/// where the stream reads across both columns.
#[test]
fn a_table_in_a_column_is_read_in_that_column() {
    let doc = open(table_page(false, true, true));
    let scored = Scored::read(&doc, 0).expect("a tagged page");
    let stream = scored.stream_agreement();
    let inferred = scored.inferred_agreement();
    println!(
        "ruled table in a column: stream {:.4} ({} of {} pairs), inferred {:.4}",
        stream.score(),
        stream.agreeing,
        stream.pairs,
        inferred.score()
    );
    assert!(stream.score() < 0.9, "stream {}", stream.score());
    assert!(inferred.at_least(1, 1), "inferred {}", inferred.score());
    assert_eq!(scored.inferred.columns, 2);
    let table = scored
        .inferred
        .blocks
        .iter()
        .find(|b| b.role == Role::Table)
        .expect("the table");
    assert_eq!(table.column, Some(0));
    assert_eq!(scored.crossings(), 0);
}

/// **A table across the columns is read between the column sets it
/// divides**, as a heading across them is: two columns of ten lines, a ruled
/// table the width of both, and two more columns of ten lines, drawn line by
/// line across the page and tagged column by column with the table between.
#[test]
fn a_table_across_the_columns_is_read_between_them() {
    // (x, y, text, element)
    let mut lines: Vec<(f64, f64, String, u64)> = Vec::new();
    let mut element = 0u64;
    let mut columns = |top: f64, lines: &mut Vec<(f64, f64, String, u64)>| {
        for x in [72.0, 324.0] {
            for row in 0..10 {
                lines.push((
                    x,
                    top - row as f64 * 12.0,
                    prose(element as usize, 40),
                    element,
                ));
                element += 1;
            }
        }
    };
    columns(690.0, &mut lines);
    let cells = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot"];
    let table_first = 20u64;
    for (at, text) in cells.iter().enumerate() {
        let (row, column) = (at / 3, at % 3);
        lines.push((
            76.0 + column as f64 * 156.0,
            548.0 - row as f64 * 30.0,
            (*text).to_string(),
            table_first + at as u64,
        ));
    }
    let mut element = 26u64;
    for x in [72.0, 324.0] {
        for row in 0..10 {
            lines.push((
                x,
                480.0 - row as f64 * 12.0,
                prose(element as usize, 40),
                element,
            ));
            element += 1;
        }
    }
    let mut draw: Vec<usize> = (0..lines.len()).collect();
    draw.sort_by(|a, b| {
        let (la, lb) = (&lines[*a], &lines[*b]);
        lb.1.total_cmp(&la.1).then(la.0.total_cmp(&lb.0))
    });
    let mut rules = String::from("0.5 w\n");
    for y in [560.0, 530.0, 500.0] {
        rules.push_str(&format!("72 {y} m 540 {y} l S\n"));
    }
    for x in [72.0, 228.0, 384.0, 540.0] {
        rules.push_str(&format!("{x} 500 m {x} 560 l S\n"));
    }
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        page.raw(rules.as_bytes());
        for at in draw {
            let (x, y, text, element) = &lines[at];
            page.tagged_keyed(b"P", element + 1, *element, |p| {
                p.text(b"F1", 10.0, *x, *y, text)
            });
        }
    });
    let doc = open(built(
        "a table across the columns is read between them",
        builder,
    ));
    let scored = Scored::read(&doc, 0).expect("a tagged page");
    let stream = scored.stream_agreement();
    let inferred = scored.inferred_agreement();
    println!(
        "a table across the columns: stream {:.4}, inferred {:.4}",
        stream.score(),
        inferred.score()
    );
    assert!(stream.score() < 0.9, "stream {}", stream.score());
    assert!(inferred.at_least(1, 1), "inferred {}", inferred.score());
    assert_eq!(scored.inferred.columns, 2);
    let table = scored
        .inferred
        .blocks
        .iter()
        .find(|b| b.role == Role::Table)
        .expect("the table");
    assert_eq!(table.column, None);
    assert_eq!(table.section, 1);
    let read: Vec<&str> = table.lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(read, cells);
}

/// **A page that is mostly a ruled table is declined**: its order is the
/// table's, which [`tinker_pdf::Page::inferred_tables`] gives, and not a
/// reading order's. The blocks are the stream's, unplaced, and nothing moves.
#[test]
fn a_page_that_is_mostly_a_table_is_declined() {
    let mut content = String::from("0.5 w\n");
    for row in 0..=6 {
        let y = 700.0 - row as f64 * 20.0;
        content.push_str(&format!("72 {y} m 472 {y} l S\n"));
    }
    for column in 0..=4 {
        let x = 72.0 + column as f64 * 100.0;
        content.push_str(&format!("{x} 580 m {x} 700 l S\n"));
    }
    for column in 0..4 {
        for row in 0..6 {
            let (x, y) = (76.0 + column as f64 * 100.0, 686.0 - row as f64 * 20.0);
            content.push_str(&format!(
                "BT /F1 10 Tf {x} {y} Td ({}) Tj ET\n",
                prose(row * 4 + column, 8)
            ));
        }
    }
    content.push_str("BT /F1 10 Tf 72 540 Td (Notes) Tj ET\n");
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| page.raw(content.as_bytes()));
    let doc = open(built("a page that is mostly a table is declined", builder));
    let order = doc
        .inferred_order(0, &InferenceOptions::default())
        .expect("a page");
    assert_eq!(order.declined(), Some(DeclineReason::Table));
    assert_eq!(
        order.warnings,
        [
            InferenceWarning::TableSuspected { tables: 1 },
            InferenceWarning::Declined {
                reason: DeclineReason::Table
            }
        ]
    );
    assert_eq!(order.moved(), 0);
    assert!(order.blocks.iter().all(|b| b.role == Role::Unplaced));
}

/// **A held table's own rules are no footnote separator.** A paragraph, a
/// ruled table, and under the table's bottom rule a line set small — a
/// table's source line, the last thing in the column. Small text under a
/// rule is how a footnote looks; the rule is the table's, so the line is
/// body.
#[test]
fn a_tables_rules_do_not_make_a_footnote() {
    let mut content = String::from("0.5 w\n");
    for y in [600.0, 570.0, 540.0] {
        content.push_str(&format!("72 {y} m 432 {y} l S\n"));
    }
    for x in [72.0, 252.0, 432.0] {
        content.push_str(&format!("{x} 540 m {x} 600 l S\n"));
    }
    for (x, y, text) in [
        (76.0, 588.0, "alpha"),
        (256.0, 588.0, "bravo"),
        (76.0, 558.0, "charlie"),
        (256.0, 558.0, "delta"),
    ] {
        content.push_str(&format!("BT /F1 10 Tf {x} {y} Td ({text}) Tj ET\n"));
    }
    for row in 0..3 {
        content.push_str(&format!(
            "BT /F1 10 Tf 72 {} Td ({}) Tj ET\n",
            650.0 - row as f64 * 12.0,
            prose(row, 60)
        ));
    }
    content.push_str("BT /F1 7 Tf 72 528 Td (Source: the fixture itself) Tj ET\n");
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| page.raw(content.as_bytes()));
    let doc = open(built("a tables rules do not make a footnote", builder));
    let order = doc
        .inferred_order(0, &InferenceOptions::default())
        .expect("a page");
    assert!(order
        .warnings
        .contains(&InferenceWarning::TableSuspected { tables: 1 }));
    let last = order.blocks.last().expect("blocks");
    assert_eq!(last.lines[0].text, "Source: the fixture itself");
    assert_eq!(
        last.role,
        Role::Body,
        "{:?}",
        order.blocks.iter().map(|b| b.role).collect::<Vec<_>>()
    );
    assert!(order.blocks.iter().all(|b| b.role != Role::Footnote));
}

/// **A book's bordered table is one block, and nothing moves.** The EPUB
/// writer draws a page in the order it tags it, so a table it borders is in
/// the set where nothing may move: with the tree hidden, every page reads
/// every pair the tree's way, no character moves, and the table is handed
/// off as one `Table` block.
#[cfg(feature = "epub")]
#[test]
fn a_books_bordered_table_is_one_block_and_nothing_moves() {
    let mut body = String::from("<p>Before the table, a paragraph of its own.</p><table>");
    for (name, weight, price) in [
        ("Apple", "150", "1.20"),
        ("Banana", "120", "0.80"),
        ("Cherry", "5", "0.10"),
    ] {
        body.push_str(&format!(
            "<tr><td>{name}</td><td>{weight}</td><td>{price}</td></tr>"
        ));
    }
    body.push_str("</table><p>After the table, another.</p>");
    let doc = open(styled_book(
        "en",
        "table { border-collapse: collapse } td { border: 1px solid black; padding: 4px }",
        &body,
    ));
    let mut tables = 0;
    for index in 0..doc.page_count() {
        let Some(scored) = Scored::read(&doc, index) else {
            continue;
        };
        assert!(scored.inferred_agreement().at_least(1, 1));
        assert_eq!(scored.inferred.moved(), 0);
        tables += scored
            .inferred
            .blocks
            .iter()
            .filter(|b| b.role == Role::Table)
            .count();
    }
    assert_eq!(tables, 1);
}

// ---- the EPUB books ------------------------------------------------------------

/// **Every committed book, scored with its tree hidden.** The tree is the
/// book's own order, written by this engine from the XHTML and held to it by
/// `epub_structure.rs`; the stream is the order this engine's layout drew.
///
/// Measured when milestone 2 landed: every book's stream agrees exactly,
/// because the EPUB writer draws a page in the order it tags it. The books are
/// therefore in the set where nothing may move, and the inference is held to
/// exactly that: on every page of every book, no character moved and every
/// pair agrees.
#[cfg(feature = "epub")]
#[test]
fn the_committed_books_read_in_their_own_order() {
    let mut stream_total = Agreement::default();
    let mut inferred_total = Agreement::default();
    for (name, doc) in committed() {
        if !name.ends_with(".epub") || doc.structure().is_none() {
            continue;
        }
        let mut stream = Agreement::default();
        let mut inferred = Agreement::default();
        let mut moved = 0usize;
        for index in 0..doc.page_count() {
            let Some(scored) = Scored::read(&doc, index) else {
                continue;
            };
            stream = stream.plus(scored.stream_agreement());
            inferred = inferred.plus(scored.inferred_agreement());
            moved += scored.inferred.moved();
        }
        println!(
            "{name:<28} stream {:.6} inferred {:.6} ({} pairs, {moved} moved)",
            stream.score(),
            inferred.score(),
            stream.pairs
        );
        assert!(stream.at_least(1, 1), "{name}: the stream disagrees");
        assert!(inferred.at_least(1, 1), "{name}: the inference disagrees");
        assert_eq!(moved, 0, "{name}: the inference moved a book's text");
        stream_total = stream_total.plus(stream);
        inferred_total = inferred_total.plus(inferred);
    }
    println!(
        "all books: stream {:.6} inferred {:.6} ({} pairs)",
        stream_total.score(),
        inferred_total.score(),
        stream_total.pairs
    );
    assert!(stream_total.pairs > 0, "no book was scored");
}

/// The body of a book laid out in two columns: twelve justified paragraphs of
/// prose in one `column-count: 2` container, at the CSS default gap of one
/// em — which, justified, is exactly the whitespace between the columns.
fn two_column_book() -> Document {
    let mut body = String::from(r#"<div class="mc">"#);
    for paragraph in 0..12 {
        body.push_str(&format!("<p>{}</p>", prose(paragraph * 37, 420)));
    }
    body.push_str("</div>");
    open(styled_book(
        "en",
        ".mc { column-count: 2 } p { margin: 0 0 1em 0; text-align: justify }",
        &body,
    ))
}

/// **A two-column book reads down its columns** (`css-multicol-1`, laid out
/// by this engine at the default `column-gap: normal`, which §4.1 makes one
/// em). The answer key is the XHTML's paragraph order, through the tree this
/// engine wrote for it; the stream already agrees, so what is asserted is
/// that the inference *finds* the columns the layout made — two on every page
/// with text on both sides of the gap, and walking the tree crosses none of
/// them — and moves nothing in doing so.
///
/// At the design's 1.5 em the gap is one column with a near miss, which is
/// why [`COLUMN_GAP_EMS`] is below one em.
#[cfg(feature = "epub")]
#[test]
fn a_two_column_book_reads_down_its_columns() {
    let doc = two_column_book();
    let mut both = 0usize;
    for index in 0..doc.page_count() {
        let scored = Scored::read(&doc, index).expect("a tagged book");
        assert!(scored.inferred_agreement().at_least(1, 1), "page {index}");
        assert_eq!(scored.inferred.moved(), 0, "page {index}");
        assert_eq!(scored.crossings(), 0, "page {index}");
        // A page with lines starting on both halves is a page the layout
        // set in two columns; the book's last page, balanced short, may not
        // be one.
        let page = doc.page(index).expect("a page");
        let middle = (page.media_box().0 + page.media_box().2) / 2.0;
        let text = page.text();
        let starts: Vec<f64> = text.lines().iter().map(|l| l.quad.bounds().0).collect();
        let two_sided = starts.iter().any(|x| *x < middle) && starts.iter().any(|x| *x >= middle);
        println!(
            "page {index}: {} lines, {} columns{}",
            starts.len(),
            scored.inferred.columns,
            if two_sided { ", set in two" } else { "" }
        );
        assert_eq!(
            scored.inferred.columns,
            if two_sided { 2 } else { 1 },
            "page {index}"
        );
        if two_sided {
            both += 1;
        }
    }
    assert!(both >= 2, "the book is meant to fill pages in two columns");
}

/// **The same book drawn as a producer that writes across the page would draw
/// it**, and read back in the author's order.
///
/// Each page of the two-column book is drawn again — every line where this
/// engine's layout put it, word by word in the book's own standard face at
/// each word's own origin — but in the order a line-by-line producer emits: down the page by
/// baseline, left to right across the columns. Each line is tagged with its
/// position in the book's own tree, so the answer key is still the XHTML's.
/// The stream of the redrawn page interleaves the columns and falls well
/// short of the tree; the inference, tree hidden, is asserted at every pair.
#[cfg(feature = "epub")]
#[test]
fn the_two_column_book_redrawn_across_the_page_reads_in_the_authors_order() {
    let book = two_column_book();
    let mut stream_total = Agreement::default();
    let mut inferred_total = Agreement::default();
    for index in 0..book.page_count() {
        if book.page(index).expect("a page").text().lines().is_empty() {
            continue;
        }
        let original = Scored::read(&book, index).expect("a tagged book");
        let page = book.page(index).expect("a page");
        let (width, height) = {
            let (x0, y0, x1, y1) = page.media_box();
            (x1 - x0, y1 - y0)
        };
        // Where each character stands in the book's own order.
        let mut position: std::collections::BTreeMap<Key, usize> = Default::default();
        for (at, key) in original.answer.iter().enumerate() {
            position.entry(key.clone()).or_insert(at);
        }
        let lines: Vec<tinker_pdf::TextLine> = page.text().lines().into_iter().cloned().collect();
        let mut keyed: Vec<(usize, &tinker_pdf::TextLine)> = lines
            .iter()
            .filter_map(|line| {
                let first = line.chars.first()?;
                Some((*position.get(&reading_order_support::key(first))?, line))
            })
            .collect();
        keyed.sort_by_key(|(at, _)| *at);
        // Drawn by baseline, top first, then left to right.
        let mut draw: Vec<usize> = (0..keyed.len()).collect();
        draw.sort_by(|a, b| {
            let (la, lb) = (keyed[*a].1, keyed[*b].1);
            let (ya, yb) = (la.chars[0].origin.1, lb.chars[0].origin.1);
            yb.total_cmp(&ya)
                .then(la.chars[0].origin.0.total_cmp(&lb.chars[0].origin.0))
        });
        // The book is set in a standard face, so the redrawn page sets every
        // word in the same face at the same size, and its geometry is the
        // book's to the advance.
        let face = keyed
            .first()
            .and_then(|(_, line)| line.chars.first())
            .and_then(|c| c.font.as_deref().map(str::to_owned))
            .unwrap_or_else(|| "Times-Roman".to_owned());
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", face.as_bytes());
        builder.add_page(width, height, |p| {
            for at in &draw {
                let line = keyed[*at].1;
                p.tagged_keyed(b"P", *at as u64 + 1, *at as u64, |p| {
                    for (x, y, size, word) in words(line) {
                        p.text(b"F1", size, x, y, &word);
                    }
                });
            }
        });
        let redrawn = open(built(
            "the two column book redrawn across the page reads in the authors order",
            builder,
        ));
        let scored = Scored::read(&redrawn, 0).expect("tagged");
        let (stream, inferred) = (scored.stream_agreement(), scored.inferred_agreement());
        println!(
            "page {index}: stream {:.4} inferred {:.4}, {} columns",
            stream.score(),
            inferred.score(),
            scored.inferred.columns
        );
        assert!(
            inferred.at_least(1, 1),
            "page {index}: inferred {}",
            inferred.score()
        );
        if scored.inferred.columns == 2 {
            assert!(
                !stream.at_least(9, 10),
                "page {index}: the stream is already right"
            );
        }
        stream_total = stream_total.plus(stream);
        inferred_total = inferred_total.plus(inferred);
    }
    println!(
        "redrawn book: stream {:.4} inferred {:.4} ({} pairs)",
        stream_total.score(),
        inferred_total.score(),
        stream_total.pairs
    );
    assert!(!stream_total.at_least(9, 10));
}

/// A line's words, each with the origin and size of its first character.
fn words(line: &tinker_pdf::TextLine) -> Vec<(f64, f64, f64, String)> {
    let mut out: Vec<(f64, f64, f64, String)> = Vec::new();
    let mut current: Option<(f64, f64, f64, String)> = None;
    for c in &line.chars {
        if c.text.trim().is_empty() {
            out.extend(current.take());
            continue;
        }
        match current.as_mut() {
            Some(word) => word.3.push_str(&c.text),
            None => current = Some((c.origin.0, c.origin.1, c.size, c.text.clone())),
        }
    }
    out.extend(current);
    out
}

// ---- helpers ----------------------------------------------------------------

/// Every committed document: `testdata/`'s PDFs that open without a password,
/// and the nine EPUB books.
fn committed() -> Vec<(String, Document)> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata");
    let books = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/epub");
    let mut out = Vec::new();
    for dir in [root, books] {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .expect("the committed fixtures are present")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("pdf" | "epub")))
            .collect();
        entries.sort();
        for path in entries {
            let bytes = std::fs::read(&path).expect("readable");
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if let Ok(doc) = Document::open(bytes) {
                out.push((name, converted("a committed fixture", doc)));
            }
        }
    }
    out
}

// ---- regions ---------------------------------------------------------------------

/// The spanning fixture, untagged: a heading across both columns, two sets of
/// two columns, and a paragraph across both between them, drawn lower set
/// first.
fn spanning_page() -> Document {
    let mut runs = vec![run(
        72.0,
        740.0,
        16.0,
        "A Heading Set Across Both The Columns",
    )];
    for (top, seed) in [(700.0, 0usize), (550.0, 50)] {
        for column in 0..2 {
            let x = if column == 0 { 72.0 } else { 324.0 };
            for row in 0..8 {
                runs.push(run(
                    x,
                    top - row as f64 * 12.0,
                    10.0,
                    prose(column * 100 + seed + row, 40),
                ));
            }
        }
        if seed == 0 {
            runs.push(run(72.0, 590.0, 10.0, prose(500, 96)));
            runs.push(run(72.0, 578.0, 10.0, prose(501, 60)));
        }
    }
    let mut draw: Vec<usize> = (19..runs.len()).collect();
    draw.push(0);
    draw.extend(1..19);
    open(page(612.0, 792.0, &runs, &draw, None))
}

/// The three-column fixture, untagged, drawn across the columns.
fn three_column_page() -> Document {
    let rows = 20;
    let mut runs = Vec::new();
    for column in 0..3 {
        let x = 54.0 + column as f64 * 176.0;
        for row in 0..rows {
            runs.push(run(
                x,
                720.0 - row as f64 * 12.0,
                10.0,
                prose(column * 1000 + row, 26),
            ));
        }
    }
    open(page(612.0, 792.0, &runs, &across(rows, 3), None))
}

/// The right-to-left fixture, untagged: two columns of Hebrew in a face the
/// test makes, drawn left column first.
fn right_to_left_page() -> Document {
    use epub_support::typeface::Face;
    use tinker_pdf_cos::build::{Glyph, PlacedGlyph};
    const LETTERS: &str = "\u{5D0}\u{5D1}\u{5D2}\u{5D3}\u{5D4}\u{5D5}\u{5D6}\u{5D7}\u{5D8}\u{5D9}";
    let face = Face::new("Fixture Hebrew", &format!("{LETTERS} "));
    let program = face.build();
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F0", b"FixtureHebrew", &program));
    let letters: Vec<char> = LETTERS.chars().collect();
    let mut lines: Vec<Vec<u8>> = Vec::new();
    for (left, seed) in [(60.0, 1usize), (330.0, 0usize)] {
        for row in 0..12usize {
            let texts: Vec<String> = (0..40)
                .map(|i| {
                    if i % 5 == 4 {
                        " ".to_string()
                    } else {
                        letters[(row * 3 + i + seed) % letters.len()].to_string()
                    }
                })
                .collect();
            let glyphs: Vec<PlacedGlyph<'_>> = texts
                .iter()
                .enumerate()
                .map(|(i, text)| PlacedGlyph {
                    glyph: Glyph {
                        id: face
                            .glyph_of(text.chars().next().expect("one character"))
                            .expect("the face covers the page"),
                        text,
                    },
                    x: i as f64 * 5.0,
                    rise: 0.0,
                })
                .collect();
            let mut content = Vec::new();
            assert!(builder.glyph_run(
                &mut content,
                b"F0",
                10.0,
                [1.0, 0.0, 0.0, 1.0, left, 720.0 - row as f64 * 12.0],
                &glyphs
            ));
            lines.push(content);
        }
    }
    builder.add_page(612.0, 792.0, |page| {
        for content in &lines {
            page.raw(content);
        }
    });
    open(built("right to left regions", builder))
}

/// What a walk of `regions` meets, depth first in reading order: each block
/// with the region holding it.
fn walk(regions: &tinker_pdf::PageRegions) -> Vec<(usize, Option<usize>)> {
    fn items(
        regions: &tinker_pdf::PageRegions,
        items: &[RegionItem],
        holder: Option<usize>,
        out: &mut Vec<(usize, Option<usize>)>,
    ) {
        for item in items {
            match *item {
                RegionItem::Block(block) => out.push((block, holder)),
                RegionItem::Region(region) => items_of(regions, region, out),
            }
        }
    }
    fn items_of(
        regions: &tinker_pdf::PageRegions,
        region: usize,
        out: &mut Vec<(usize, Option<usize>)>,
    ) {
        let content = &regions.regions[region].content;
        items(regions, content, Some(region), out);
    }
    let mut out = Vec::new();
    items(regions, &regions.root, None, &mut out);
    out
}

/// Whether `inner` lies inside `outer`, edges included.
fn holds(outer: (f64, f64, f64, f64), inner: (f64, f64, f64, f64)) -> bool {
    outer.0 <= inner.0 && outer.1 <= inner.1 && outer.2 >= inner.2 && outer.3 >= inner.3
}

/// The partition [`regions_partition_the_inferred_blocks`] asserts of one
/// page: every block in exactly one region, which holds its quad; the walk
/// meeting the blocks in the order's order; each band's columns apart and in
/// the order's order; and the regions the order's own, read with the same
/// options. Returns the regions.
#[track_caller]
fn partitioned(doc: &Document, index: u32, options: &InferenceOptions) -> tinker_pdf::PageRegions {
    let page = doc.page(index).expect("a page");
    let regions = page.regions(options);
    let order = page.inferred_order(options);
    assert_eq!(
        regions.order.permutation, order.permutation,
        "the same order"
    );
    assert_eq!(regions.order.plain_text(), order.plain_text());
    assert_eq!(regions.order.warnings, order.warnings);
    let blocks = &regions.order.blocks;
    assert!(!blocks.is_empty(), "a page with text");

    let met = walk(&regions);
    let order_of: Vec<usize> = met.iter().map(|(block, _)| *block).collect();
    assert_eq!(
        order_of,
        (0..blocks.len()).collect::<Vec<_>>(),
        "the walk meets every block once, in the order's order"
    );
    for (block, holder) in &met {
        let holder = holder.expect("every block lies in a region");
        assert!(
            holds(regions.regions[holder].rect, blocks[*block].quad.bounds()),
            "block {block}'s region {:?} holds its quad {:?}",
            regions.regions[holder],
            blocks[*block].quad.bounds()
        );
    }
    for band in regions
        .regions
        .iter()
        .filter(|r| r.role == RegionRole::Band)
    {
        let columns: Vec<&tinker_pdf::Region> = band
            .content
            .iter()
            .filter_map(|item| match item {
                RegionItem::Region(at) => Some(&regions.regions[*at]),
                RegionItem::Block(_) => None,
            })
            .filter(|r| r.role == RegionRole::Column)
            .collect();
        for pair in columns.windows(2) {
            assert!(
                pair[0].column < pair[1].column,
                "a band's columns come in the inference's order: {columns:?}"
            );
        }
        for (a, x) in columns.iter().enumerate() {
            for y in &columns[a + 1..] {
                let apart = x.rect.2 <= y.rect.0
                    || y.rect.2 <= x.rect.0
                    || x.rect.3 <= y.rect.1
                    || y.rect.3 <= x.rect.1;
                assert!(apart, "a band's columns do not overlap: {x:?} and {y:?}");
            }
        }
    }
    regions
}

/// **The regions partition the inferred blocks** (FT-30.2): on the
/// two-column, spanning, three-column, right-to-left, furnished, footnoted
/// and table fixtures, every block of the inferred order lies in exactly one
/// region, whose rectangle holds its quad; a walk of the regions meets the
/// blocks in the inferred order; a band's columns do not overlap and come in
/// the inference's order; each fixture's regions are the ones it draws — its
/// columns, its spanning blocks, its furniture, its notes and its table,
/// whose region is the table's frame; and a page the inference declined is
/// one unplaced region a block.
#[test]
fn regions_partition_the_inferred_blocks() {
    let defaults = InferenceOptions::default();
    let roles = |regions: &tinker_pdf::PageRegions, role: RegionRole| {
        regions.regions.iter().filter(|r| r.role == role).count()
    };

    // Two columns, one band of them.
    let two = open(page(612.0, 792.0, &two_columns(30), &across(30, 2), None));
    let regions = partitioned(&two, 0, &defaults);
    assert_eq!(roles(&regions, RegionRole::Band), 1);
    assert_eq!(roles(&regions, RegionRole::Column), 2);

    // A heading and a paragraph across the columns, each heading a band.
    let regions = partitioned(&spanning_page(), 0, &defaults);
    assert_eq!(roles(&regions, RegionRole::Spanner), 2);
    assert_eq!(roles(&regions, RegionRole::Band), 2);
    assert_eq!(roles(&regions, RegionRole::Column), 4);
    for band in regions
        .regions
        .iter()
        .filter(|r| r.role == RegionRole::Band)
    {
        let first = band.content.first().expect("a band holds something");
        assert!(
            matches!(first, RegionItem::Region(at) if regions.regions[*at].role == RegionRole::Spanner),
            "the spanning block heads its band"
        );
    }

    // Three columns.
    let regions = partitioned(&three_column_page(), 0, &defaults);
    assert_eq!(roles(&regions, RegionRole::Column), 3);

    // Right to left: the band's first column is the right one.
    let regions = partitioned(&right_to_left_page(), 0, &defaults);
    let columns: Vec<&tinker_pdf::Region> = regions
        .regions
        .iter()
        .filter(|r| r.role == RegionRole::Column)
        .collect();
    assert_eq!(columns.len(), 2);
    assert_eq!(columns[0].column, Some(0));
    assert!(columns[0].rect.0 > columns[1].rect.2, "read from the right");

    // Running furniture, set aside at the page's top level, head first and
    // number last; the book is tagged, so its tree is hidden.
    let book = furnished_book(6, false);
    let regions = partitioned(&book, 2, &hidden());
    let top: Vec<RegionRole> = regions
        .root
        .iter()
        .map(|item| match item {
            RegionItem::Region(at) => regions.regions[*at].role,
            RegionItem::Block(_) => panic!("a block at the top level of an inferred page"),
        })
        .collect();
    assert_eq!(top.first(), Some(&RegionRole::RunningHead), "{top:?}");
    assert_eq!(top.last(), Some(&RegionRole::PageNumber), "{top:?}");
    assert!(top.contains(&RegionRole::Band));

    // Footnotes, after the body, at the top level.
    let regions = partitioned(&footnoted(ALL), 0, &hidden());
    let notes: Vec<&tinker_pdf::Region> = regions
        .regions
        .iter()
        .filter(|r| r.role == RegionRole::Footnotes)
        .collect();
    assert!(!notes.is_empty());
    let held: usize = notes
        .iter()
        .flat_map(|r| r.content.iter())
        .filter(|item| matches!(item, RegionItem::Block(_)))
        .count();
    assert_eq!(
        held,
        regions
            .order
            .blocks
            .iter()
            .filter(|b| b.role == Role::Footnote)
            .count(),
        "every note is in the notes"
    );
    assert!(matches!(
        regions.root.last(),
        Some(RegionItem::Region(at)) if regions.regions[*at].role == RegionRole::Footnotes
    ));

    // A ruled table: its region is its frame, in the column it stands in.
    for columns in [false, true] {
        let table = open(table_page(false, columns, false));
        let regions = partitioned(&table, 0, &defaults);
        let frames: Vec<(f64, f64, f64, f64)> = table
            .page(0)
            .expect("a page")
            .inferred_tables(&TableOptions::default())
            .tables
            .iter()
            .map(|t| t.bounds.bounds())
            .collect();
        let tables: Vec<&tinker_pdf::Region> = regions
            .regions
            .iter()
            .filter(|r| r.role == RegionRole::Table)
            .collect();
        assert_eq!(tables.len(), 1);
        assert_eq!(frames, [tables[0].rect], "the table's frame");
        assert_eq!(tables[0].column, Some(0));
    }

    // A page the inference declines is its blocks, unplaced, one region each.
    let vertical = vertical_pages();
    let page = vertical.page(1).expect("page two");
    let regions = page.regions(&defaults);
    assert_eq!(
        regions.order.declined(),
        Some(DeclineReason::VerticalWriting)
    );
    assert_eq!(regions.root.len(), regions.order.blocks.len());
    for (at, item) in regions.root.iter().enumerate() {
        let RegionItem::Region(region) = item else {
            panic!("a declined page's top level is regions");
        };
        let region = &regions.regions[*region];
        assert_eq!(region.role, RegionRole::Unplaced);
        assert_eq!(region.content, [RegionItem::Block(at)]);
        assert_eq!(region.rect, regions.order.blocks[at].quad.bounds());
        assert_eq!((region.section, region.column), (None, None));
    }
}

/// What `builder` writes, held to the validate-on-save helper as a document
/// this engine wrote from nothing it did not write.
#[track_caller]
fn built(label: &str, builder: tinker_pdf::DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}

/// `document`, and what `Document::open` synthesised for it held to the
/// validate-on-save helper. A PDF is opened, not written, and is handed back
/// as it is.
#[track_caller]
fn converted(label: &str, document: tinker_pdf::Document) -> tinker_pdf::Document {
    if document.archive().is_some() {
        written_support::synthesised(label, document)
    } else {
        document
    }
}

// ---- image regions -------------------------------------------------------------

/// The image regions' page's text: a band of two columns of paragraphs,
/// the left column with room left between its first two and both with room
/// before their last, and under it a paragraph across both columns heading a
/// second band whose text is in the left column alone.
fn imaged_text() -> Vec<Run> {
    // Each paragraph: where it starts and how many lines it has.
    let left: [(f64, f64, usize); 4] = [
        (72.0, 720.0, 10),
        (72.0, 528.0, 11),
        (72.0, 324.0, 5),
        (72.0, 228.0, 5),
    ];
    let right: [(f64, f64, usize); 3] = [(324.0, 720.0, 10), (324.0, 600.0, 17), (324.0, 324.0, 5)];
    let mut runs = Vec::new();
    for (seed, (x, top, lines)) in left.into_iter().chain(right).enumerate() {
        for row in 0..lines {
            runs.push(run(
                x,
                top - row as f64 * 12.0,
                10.0,
                prose(seed * 100 + row, 28),
            ));
        }
    }
    runs.push(run(72.0, 250.0, 10.0, prose(900, 88)));
    runs
}

/// An image in the first band's left column, between two of its paragraphs.
const IN_A_COLUMN: (f64, f64, f64, f64) = (72.0, 545.0, 240.0, 595.0);
/// An image across both of the first band's columns.
const ACROSS: (f64, f64, f64, f64) = (72.0, 340.0, 540.0, 390.0);
/// An image in the second band's right column, which holds no text.
const IN_AN_EMPTY_COLUMN: (f64, f64, f64, f64) = (340.0, 185.0, 520.0, 235.0);
/// An image above the body, in no band's height.
const ABOVE: (f64, f64, f64, f64) = (72.0, 740.0, 130.0, 770.0);

/// The image regions' page: [`imaged_text`], with `images` drawn over it,
/// `hidden` drawn in a layer that is off, and `tiles` one-point images in a
/// grid in the first band's left column.
fn imaged_page(
    label: &str,
    images: &[(f64, f64, f64, f64)],
    hidden: &[(f64, f64, f64, f64)],
    tiles: usize,
) -> Document {
    use tinker_pdf_cos::build::ImageData;
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    let grey = [128u8; 4];
    assert!(builder.add_image(
        b"Im0",
        &ImageData::Gray8 {
            width: 2,
            height: 2,
            data: &grey,
        }
    ));
    let layer = builder.add_layer("Hidden figures", false).expect("a layer");
    let runs = imaged_text();
    builder.add_page(612.0, 792.0, |page| {
        for r in &runs {
            page.text(b"F1", r.size, r.x, r.y, &r.text);
        }
        for &(x0, y0, x1, y1) in images {
            page.image(b"Im0", x0, y0, x1 - x0, y1 - y0);
        }
        if !hidden.is_empty() {
            assert!(page.optional(layer, |page| {
                for &(x0, y0, x1, y1) in hidden {
                    page.image(b"Im0", x0, y0, x1 - x0, y1 - y0);
                }
            }));
        }
        for at in 0..tiles {
            let (x, y) = (80.0 + (at % 128) as f64, 470.0 + (at / 128) as f64 * 0.5);
            page.image(b"Im0", x, y, 1.0, 1.0);
        }
    });
    open(built(label, builder))
}

/// The region holding region `at`, if a region does.
fn holder_of(regions: &tinker_pdf::PageRegions, at: usize) -> Option<usize> {
    regions
        .regions
        .iter()
        .position(|r| r.content.contains(&RegionItem::Region(at)))
}

/// The image regions of `regions`, by index.
fn images_of(regions: &tinker_pdf::PageRegions) -> Vec<usize> {
    (0..regions.regions.len())
        .filter(|at| regions.regions[*at].role == RegionRole::Image)
        .collect()
}

/// **An image is a region where it is drawn** (FT-30.3): on a page of two
/// columns, an image in one column stands in that column, between the
/// paragraphs above and below it; one across both columns is a band of its
/// own, set among the bands by its top; one in a band's column that holds no
/// text has a column region made for it; and one above the body, in no
/// band's height, stands at the page's top level by its top — each an image
/// region holding nothing, its rectangle its placement's box, the walk still
/// meeting every block once in the order's order and the regions numbered in
/// the order the walk meets them. A page with no image, and one whose images
/// are in a hidden layer, have no image region and the same regions; a page
/// of `MAX_TABLE_RULES` images keeps them all, and one of a single image more
/// keeps none and says so, `InferenceWarning::TooManyImages`.
#[test]
fn an_image_is_a_region_where_it_is_drawn() {
    use tinker_pdf::tables::MAX_TABLE_RULES;
    let defaults = InferenceOptions::default();
    let drawn = [IN_A_COLUMN, ACROSS, IN_AN_EMPTY_COLUMN, ABOVE];
    let doc = imaged_page("a page of images in its regions", &drawn, &[], 0);
    let regions = partitioned(&doc, 0, &defaults);
    let images = images_of(&regions);
    let rects: Vec<(f64, f64, f64, f64)> =
        images.iter().map(|at| regions.regions[*at].rect).collect();
    assert_eq!(rects.len(), 4, "{:#?}", regions.regions);
    for image in drawn {
        assert!(
            rects.contains(&image),
            "{image:?} is a region, its box its placement's"
        );
    }
    for at in &images {
        assert!(
            regions.regions[*at].content.is_empty(),
            "an image holds nothing"
        );
    }
    let image = |rect| {
        images
            .iter()
            .copied()
            .find(|at| regions.regions[*at].rect == rect)
            .expect("placed")
    };

    // In the left column of the first band, between its first two
    // paragraphs.
    let a = image(IN_A_COLUMN);
    let column = holder_of(&regions, a).expect("held");
    let held = &regions.regions[column];
    assert_eq!(
        (held.role, held.section, held.column),
        (RegionRole::Column, Some(0), Some(0))
    );
    assert_eq!(
        (regions.regions[a].section, regions.regions[a].column),
        (Some(0), Some(0))
    );
    let place = held
        .content
        .iter()
        .position(|item| *item == RegionItem::Region(a))
        .expect("held");
    let top = |item: &RegionItem| match *item {
        RegionItem::Block(at) => regions.order.blocks[at].quad.bounds().3,
        RegionItem::Region(at) => regions.regions[at].rect.3,
    };
    assert!(
        place > 0 && place + 1 < held.content.len(),
        "{:?}",
        held.content
    );
    assert!(top(&held.content[place - 1]) > IN_A_COLUMN.3);
    assert!(top(&held.content[place + 1]) < IN_A_COLUMN.3);
    let band = holder_of(&regions, column).expect("in a band");
    assert_eq!(regions.regions[band].role, RegionRole::Band);
    assert!(holds(regions.regions[band].rect, IN_A_COLUMN));

    // Across the columns: a band of its own, after the band it lies in.
    let b = image(ACROSS);
    let own = holder_of(&regions, b).expect("held");
    let own_band = &regions.regions[own];
    assert_eq!(
        (own_band.role, own_band.section, own_band.column),
        (RegionRole::Band, None, None)
    );
    assert_eq!(own_band.content, [RegionItem::Region(b)]);
    assert_eq!(own_band.rect, ACROSS);
    assert_eq!(
        (regions.regions[b].section, regions.regions[b].column),
        (None, None)
    );
    let root_at = |at: usize| {
        regions
            .root
            .iter()
            .position(|item| *item == RegionItem::Region(at))
    };
    assert_eq!(
        root_at(own),
        root_at(band).map(|at| at + 1),
        "after its band: {:?}",
        regions.root
    );

    // In the second band's right column, made for it after the left.
    let c = image(IN_AN_EMPTY_COLUMN);
    let made = holder_of(&regions, c).expect("held");
    let made_column = &regions.regions[made];
    assert_eq!(
        (made_column.role, made_column.section, made_column.column),
        (RegionRole::Column, Some(1), Some(1))
    );
    assert_eq!(made_column.content, [RegionItem::Region(c)]);
    assert_eq!(made_column.rect, IN_AN_EMPTY_COLUMN);
    let second = holder_of(&regions, made).expect("in a band");
    let columns: Vec<Option<usize>> = regions.regions[second]
        .content
        .iter()
        .filter_map(|item| match item {
            RegionItem::Region(at) if regions.regions[*at].role == RegionRole::Column => {
                Some(regions.regions[*at].column)
            }
            _ => None,
        })
        .collect();
    assert_eq!(columns, [Some(0), Some(1)]);

    // Above the body: at the top level, first by its top.
    let d = image(ABOVE);
    assert_eq!(holder_of(&regions, d), None);
    assert_eq!(regions.root.first(), Some(&RegionItem::Region(d)));
    assert_eq!(
        (regions.regions[d].section, regions.regions[d].column),
        (None, None)
    );

    // The regions are numbered in the order a walk of the root meets them.
    let mut met = Vec::new();
    let mut stack: Vec<RegionItem> = regions.root.iter().rev().copied().collect();
    while let Some(item) = stack.pop() {
        if let RegionItem::Region(at) = item {
            met.push(at);
            stack.extend(regions.regions[at].content.iter().rev().copied());
        }
    }
    assert_eq!(met, (0..regions.regions.len()).collect::<Vec<_>>());

    // No image, or images only in a hidden layer: no image region, and the
    // same regions as the text alone.
    let plain = partitioned(
        &imaged_page("the page with no image", &[], &[], 0),
        0,
        &defaults,
    );
    assert!(images_of(&plain).is_empty());
    let hidden = partitioned(
        &imaged_page("the page with its images hidden", &[], &drawn, 0),
        0,
        &defaults,
    );
    assert_eq!(hidden.regions, plain.regions);
    assert_eq!(hidden.root, plain.root);
    assert_eq!(hidden.order.warnings, plain.order.warnings);

    // At the cap every image is kept; past it none is, and the page says so.
    let full = imaged_page(
        "a page of as many images as are kept",
        &[],
        &[],
        MAX_TABLE_RULES,
    );
    let regions = full.page(0).expect("a page").regions(&defaults);
    assert_eq!(images_of(&regions).len(), MAX_TABLE_RULES);
    assert!(!regions
        .order
        .warnings
        .iter()
        .any(|w| matches!(w, InferenceWarning::TooManyImages { .. })));
    let crowded = imaged_page("a page of an image too many", &[], &[], MAX_TABLE_RULES + 1);
    let regions = partitioned(&crowded, 0, &defaults);
    assert!(images_of(&regions).is_empty(), "past the cap none is kept");
    let told = InferenceWarning::TooManyImages {
        images: MAX_TABLE_RULES + 1,
    };
    assert!(
        regions.order.warnings.contains(&told),
        "{:?}",
        regions.order.warnings
    );
    assert_eq!(regions.regions, plain.regions);
}
