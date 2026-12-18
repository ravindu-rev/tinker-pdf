//! Search patterns (`docs/design/regex-search.md`, ROADMAP row FT-20): a
//! pattern and a text carved from the input, parsed, compiled and matched.
//!
//! A pattern is untrusted input wherever a caller passes an end user's query
//! through, so the parser's explicit stack, the compiler's four programs and
//! the simulation each meet arbitrary bytes here. What is asserted beyond "it
//! did not panic":
//!
//! - **every refusal is a typed error**: `SearchPattern::parse` refuses with a
//!   `PatternError` that names a byte of the pattern — the construct's own,
//!   `MAX_PATTERN_BYTES` for a pattern longer than that, 0 for a pattern whose
//!   program would pass the state cap — and an accepted pattern is no longer
//!   than `MAX_PATTERN_BYTES` and compiles to at most `MAX_PATTERN_STATES`
//!   states, so nothing is accepted truncated;
//! - **the work tally stays within the program's size times one more than the
//!   text's length**: `matches_counted` over the text as written, and
//!   `search_pattern_counted` over a page holding the text as one line, a
//!   glyph a character, under the options the knob byte names, each enter at
//!   most `states()` times one more than the length in characters of the text
//!   they read — the page's in the fold the options name;
//! - the counted answers are the uncounted ones, and every hit of
//!   `matches` is a non-empty range of the text on character boundaries, in
//!   order and never overlapping.
//!
//! # What this target cannot find, and what covers it instead
//!
//! Every assertion is about **shape and cost**: a refusal names a byte, a hit
//! is a range of the text, and the work is within its bound. None asks
//! whether a hit is the one the syntax means, so a matcher that is
//! consistently wrong — that took the second alternative first, or matched a
//! class's complement — passes this target exactly as a right one does.
//! What a match is lives in `crates/tinker-pdf-content/tests/regex_match.rs`,
//! which holds every construct to hits worked out by hand and the one pass to
//! a backtracking reading written from the rules; what a page search finds in
//! `crates/tinker-pdf/tests/regex_search.rs`, which holds a pattern of
//! literals to `search_with` under every option set.
//!
//! # The carving
//!
//! The first byte is the knobs: bit 0 makes case significant, bit 1 asks for
//! whole words and bit 2 makes diacritics insignificant. The rest is the
//! pattern up to its first NUL byte and the text after it, each read as UTF-8
//! with a malformed sequence replaced, since a pattern is a `&str`; a body with
//! no NUL is a pattern and no text. `crates/tinker-pdf-content/tests/regex_seeds.rs`
//! restates the carving and replays every committed seed through it.
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf_content::{
    PatternErrorKind, Quad, SearchOptions, SearchPattern, TextBlock, TextChar, TextLine, TextPage,
    WritingMode, MAX_PATTERN_BYTES, MAX_PATTERN_STATES,
};

/// A page holding `text` as one line, each character a glyph half an em wide
/// at ten points.
fn page_of(text: &str) -> TextPage {
    let quad = |i: usize| {
        let x = i as f64 * 5.0;
        Quad {
            ll: (x, -2.0),
            lr: (x + 5.0, -2.0),
            ul: (x, 8.0),
            ur: (x + 5.0, 8.0),
        }
    };
    let chars: Vec<TextChar> = text
        .chars()
        .enumerate()
        .map(|(i, c)| TextChar {
            flags: Default::default(),
            inserted: false,
            text: c.to_string(),
            quad: quad(i),
            size: 10.0,
            origin: (i as f64 * 5.0, 0.0),
            mcid: None,
            stream: 0,
            font: None,
            stated: None,
            artifact: false,
            glyph: None,
            show: None,
            lang: None,
        })
        .collect();
    let line = TextLine {
        quad: chars.first().map_or(quad(0), |c| c.quad),
        text: text.to_string(),
        chars,
        wmode: WritingMode::Horizontal,
        rtl: false,
        size: 10.0,
    };
    let block = TextBlock {
        quad: line.quad,
        lines: vec![line],
        align: None,
    };
    TextPage::new(vec![block], Default::default(), Vec::new(), Vec::new())
}

fuzz_target!(|data: &[u8]| {
    let (control, body) = data.split_at(data.len().min(1));
    let knobs = control.first().copied().unwrap_or(0);
    let (pattern, text) = match body.iter().position(|&byte| byte == 0) {
        Some(at) => (&body[..at], &body[at + 1..]),
        None => (body, &[][..]),
    };
    let pattern = String::from_utf8_lossy(pattern);
    let text = String::from_utf8_lossy(text);
    let options = SearchOptions {
        case_sensitive: knobs & 1 != 0,
        whole_word: knobs & 2 != 0,
        diacritic_insensitive: knobs & 4 != 0,
    };

    let parsed = match SearchPattern::parse(&pattern) {
        Ok(parsed) => parsed,
        Err(error) => {
            match error.kind {
                PatternErrorKind::TooLong => {
                    assert!(pattern.len() > MAX_PATTERN_BYTES);
                    assert_eq!(error.offset, MAX_PATTERN_BYTES);
                }
                PatternErrorKind::ProgramTooLarge => assert_eq!(error.offset, 0),
                _ => assert!(
                    error.offset < pattern.len(),
                    "{error} names no byte of a {}-byte pattern",
                    pattern.len()
                ),
            }
            assert!(!error.to_string().is_empty());
            return;
        }
    };
    assert!(pattern.len() <= MAX_PATTERN_BYTES);
    let states = parsed.states() as u64;
    assert!(states as usize <= MAX_PATTERN_STATES);

    // The matcher on its own, over the text as written.
    let (hits, stats) = parsed.matches_counted(&text);
    assert_eq!(hits, parsed.matches(&text));
    let bound = states * (text.chars().count() as u64 + 1);
    assert!(
        stats.pattern_states_entered <= bound,
        "{} states entered over the text, past {bound}",
        stats.pattern_states_entered
    );
    let mut end = 0;
    for hit in &hits {
        assert!(end <= hit.start && hit.start < hit.end && hit.end <= text.len());
        assert!(text.is_char_boundary(hit.start) && text.is_char_boundary(hit.end));
        end = hit.end;
    }

    // The page search, in the fold the knobs name.
    let page = page_of(&text);
    let (quads, stats) = page.search_pattern_counted(&parsed, &options);
    assert_eq!(quads, page.search_pattern(&parsed, &options));
    let folded: u64 = page
        .folded_lines(&options)
        .iter()
        .map(|line| line.text().chars().count() as u64 + 1)
        .sum();
    assert!(
        stats.pattern_states_entered <= states * folded,
        "{} states entered over the page, past {}",
        stats.pattern_states_entered,
        states * folded
    );
    assert!(quads.len() <= text.chars().count());
});
