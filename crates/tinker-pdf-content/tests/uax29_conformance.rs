//! Unicode's own conformance files for word and sentence boundaries.
//!
//! `WordBreakTest.txt` and `SentenceBreakTest.txt`, vendored beside the
//! property files they test (THIRDPARTY.md): 1 944 and 512 cases, each of
//! which names every position in a short string as `×` (no boundary) or `÷`
//! (a boundary).
//!
//! They are the assertion a space-scanner cannot satisfy, and they are
//! vendored rather than fetched for the reason `LineBreakTest.txt` is one
//! crate over: a skipped oracle exits 0 and reads exactly like a pass. They
//! drive [`word_boundaries`] — the function `TextLine::words` itself calls, so
//! what is proved conformant is the shipped path and not a copy of it — and
//! [`sentence_boundaries`].

use tinker_pdf_content::words::ends_sentence;
use tinker_pdf_content::{sentence_boundaries, word_boundaries};

const CASES: &str = include_str!("../data/ucd/WordBreakTest.txt");

/// The number of data lines in the vendored 17.0.0 file, counted once and
/// pinned, so that a truncated or swapped file fails rather than passing
/// on fewer cases.
const EXPECTED_CASES: usize = 1_944;

const SENTENCE_CASES: &str = include_str!("../data/ucd/SentenceBreakTest.txt");

/// The number of data lines in the vendored 17.0.0 sentence file, pinned for
/// the same reason.
const EXPECTED_SENTENCE_CASES: usize = 512;

/// One line of a file: the string, and the byte offsets it says are
/// boundaries.
struct Case {
    line: usize,
    text: String,
    boundaries: Vec<usize>,
    source: String,
}

/// Every case of a conformance file, and how many name a code point a Rust
/// string cannot hold.
fn parse(file: &str) -> (Vec<Case>, usize) {
    let mut out = Vec::new();
    let mut unusable = 0usize;
    for (number, raw) in file.lines().enumerate() {
        let raw = raw.trim_end_matches('\r');
        let body = match raw.find('#') {
            Some(0) => continue,
            Some(at) => &raw[..at],
            None => raw,
        };
        let body = body.trim();
        if body.is_empty() {
            continue;
        }
        let mut text = String::new();
        let mut boundaries = Vec::new();
        let mut usable = true;
        for token in body.split_whitespace() {
            match token {
                "\u{00f7}" => boundaries.push(text.len()),
                "\u{00d7}" => {}
                hex => match u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                    Some(ch) => text.push(ch),
                    // A lone surrogate is not a `char` and cannot be in a
                    // `&str`. Counted, and the count is asserted.
                    None => usable = false,
                },
            }
        }
        if !usable {
            unusable += 1;
            continue;
        }
        out.push(Case {
            line: number + 1,
            text,
            boundaries,
            source: body.to_string(),
        });
    }
    (out, unusable)
}

/// Every case of `file`, which holds `expected` of them, against `segment`.
fn conforms(name: &str, file: &str, expected: usize, segment: fn(&str) -> Vec<usize>) {
    let (cases, unusable) = parse(file);
    assert_eq!(
        unusable, 0,
        "{unusable} cases of {name} name a code point a Rust string cannot hold"
    );
    assert_eq!(
        cases.len(),
        expected,
        "the vendored {name} parsed to {} cases, not the {expected} it holds",
        cases.len()
    );

    let mut failures = Vec::new();
    for case in &cases {
        let ours = segment(&case.text);
        if ours != case.boundaries {
            failures.push(format!(
                "line {}: {}\n  expected {:?}\n  ours     {:?}",
                case.line, case.source, case.boundaries, ours
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} cases of {name} disagree:\n{}",
        failures.len(),
        cases.len(),
        failures
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    println!(
        "uax29-conformance: {name}: {} of {} cases pass",
        cases.len(),
        cases.len()
    );
}

/// Every case in Unicode's word file, against the shipped segmenter.
#[test]
fn the_whole_of_unicodes_own_word_break_test() {
    conforms("WordBreakTest.txt", CASES, EXPECTED_CASES, word_boundaries);
}

/// Every case in Unicode's sentence file, against [`sentence_boundaries`].
#[test]
fn sentence_boundaries_match_the_conformance_file() {
    conforms(
        "SentenceBreakTest.txt",
        SENTENCE_CASES,
        EXPECTED_SENTENCE_CASES,
        sentence_boundaries,
    );
}

/// A sentence ends nowhere in Unicode's cases but after a character
/// [`ends_sentence`] says one may end after, the ones folded into it aside; and
/// it says so of no letter, no digit and no comma.
#[test]
fn a_sentence_ends_only_where_one_may() {
    let (cases, _) = parse(SENTENCE_CASES);
    let mut inside = 0usize;
    for case in &cases {
        let ends = case.boundaries.iter().copied();
        for end in ends.filter(|end| (1..case.text.len()).contains(end)) {
            let says = case.text[..end].chars().rev().find_map(ends_sentence);
            assert_eq!(says, Some(true), "line {}: {}", case.line, case.source);
            inside += 1;
        }
    }
    assert!(inside > 0, "some case has two sentences");
    for c in ['a', '\u{5D0}', '\u{4E00}', '7', ',', '-'] {
        assert_eq!(ends_sentence(c), Some(false), "{c:?}");
    }
}

/// Each file is the 17.0.0 one the tables were compiled beside, and every
/// data line in it was parsed rather than skipped.
#[test]
fn the_conformance_file_is_the_one_that_was_vendored() {
    for (file, header, expected) in [
        (CASES, "# WordBreakTest-17.0.0.txt", EXPECTED_CASES),
        (
            SENTENCE_CASES,
            "# SentenceBreakTest-17.0.0.txt",
            EXPECTED_SENTENCE_CASES,
        ),
    ] {
        assert!(
            file.starts_with(header),
            "the vendored conformance file is not the 17.0.0 one the tables came from: \
             {header} expected"
        );
        let total = file
            .lines()
            .filter(|l| !l.trim_start().starts_with('#') && !l.trim().is_empty())
            .count();
        assert_eq!(total, expected, "{header}");
    }
}
