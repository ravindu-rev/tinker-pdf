//! The committed search pattern fuzz seeds, replayed on stable.
//!
//! `fuzz/corpus/regex/` is the seed corpus of `fuzz/fuzz_targets/regex.rs`,
//! a seed for every construct of the syntax and for each hostile family, and
//! the target that consumes them needs nightly, so nothing would read the
//! seeds unless somebody ran `cargo fuzz`. A seed the carving stops — a
//! pattern refused before anything is compiled, or no text after it — runs
//! the parser's refusal and nothing else, and reads as coverage it is not, the
//! defect `jpx_seeds.rs` found in its own corpus.
//!
//! This restates the target's carving, as `jpx_seeds.rs` restates its knob
//! reading, and replays each seed through the target's assertions, minus the
//! mutation. It is not fuzzing and does not pretend to be: it shows that every
//! committed seed reaches the matcher.

use std::path::{Path, PathBuf};

use tinker_pdf_content::{
    Quad, SearchOptions, SearchPattern, TextBlock, TextChar, TextLine, TextPage, WritingMode,
    MAX_PATTERN_BYTES, MAX_PATTERN_STATES,
};

/// The seed directory, from this crate rather than from the working directory.
fn seeds() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/regex")
}

/// The target's own carving, restated so a seed means here exactly what it
/// means there: the first byte the knobs — case significant, whole words,
/// diacritics insignificant, a bit each from the lowest — and the rest the
/// pattern up to its first NUL and the text after it, each read as UTF-8 with
/// a malformed sequence replaced.
fn carve(data: &[u8]) -> (SearchOptions, String, String) {
    let (control, body) = data.split_at(data.len().min(1));
    let knobs = control.first().copied().unwrap_or(0);
    let (pattern, text) = match body.iter().position(|&byte| byte == 0) {
        Some(at) => (&body[..at], &body[at + 1..]),
        None => (body, &[][..]),
    };
    let options = SearchOptions {
        case_sensitive: knobs & 1 != 0,
        whole_word: knobs & 2 != 0,
        diacritic_insensitive: knobs & 4 != 0,
    };
    (
        options,
        String::from_utf8_lossy(pattern).into_owned(),
        String::from_utf8_lossy(text).into_owned(),
    )
}

/// The target's page: `text` as one line, each character a glyph half an em
/// wide at ten points.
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

/// **Every seed reaches the matcher.** Each committed seed, carved as the
/// target carves it, is a pattern the parser accepts — within the length cap,
/// its programs within the state cap — and a text that is not empty, and the
/// target's two runs over it are held to the target's assertions: the
/// matcher over the text as written and the page search in the fold the
/// knobs name each enter at least one state and at most the program's states
/// times one more than the length of what they read, the counted answers are
/// the uncounted ones, and every hit is a non-empty range of the text on
/// character boundaries, in order. The hostile families find what the
/// design says they find, and between them the seeds find hits.
#[test]
fn every_seed_reaches_the_matcher() {
    let dir = seeds();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    files.sort();
    assert!(files.len() >= 20, "{} seeds", files.len());
    let mut found = 0usize;
    for path in &files {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        let data = std::fs::read(path).expect("a committed seed");
        let (options, pattern, text) = carve(&data);
        let parsed = SearchPattern::parse(&pattern)
            .unwrap_or_else(|e| panic!("{name}: {pattern:?} stops at the parser: {e}"));
        assert!(pattern.len() <= MAX_PATTERN_BYTES, "{name}");
        assert!(parsed.states() <= MAX_PATTERN_STATES, "{name}");
        assert!(!text.is_empty(), "{name}: no text after the pattern");
        let states = parsed.states() as u64;

        let (hits, stats) = parsed.matches_counted(&text);
        assert_eq!(hits, parsed.matches(&text), "{name}");
        let bound = states * (text.chars().count() as u64 + 1);
        assert!(
            stats.pattern_states_entered > 0 && stats.pattern_states_entered <= bound,
            "{name}: {} states entered over the text, against {bound}",
            stats.pattern_states_entered
        );
        let mut end = 0;
        for hit in &hits {
            assert!(
                end <= hit.start && hit.start < hit.end && hit.end <= text.len(),
                "{name}: {hits:?}"
            );
            assert!(text.is_char_boundary(hit.start) && text.is_char_boundary(hit.end));
            end = hit.end;
        }

        let page = page_of(&text);
        let (quads, stats) = page.search_pattern_counted(&parsed, &options);
        assert_eq!(quads, page.search_pattern(&parsed, &options), "{name}");
        let folded: u64 = page
            .folded_lines(&options)
            .iter()
            .map(|line| line.text().chars().count() as u64 + 1)
            .sum();
        assert!(
            stats.pattern_states_entered > 0 && stats.pattern_states_entered <= states * folded,
            "{name}: {} states entered over the page, against {}",
            stats.pattern_states_entered,
            states * folded
        );
        found += hits.len() + quads.len();

        // The hostile families: a hundred characters, nothing to find but
        // for `x*y|x`, which finds a hit a character.
        match name.as_str() {
            "hostile-nested-star" | "hostile-alternation" | "hostile-nested-plus" => {
                assert!(hits.is_empty() && quads.is_empty(), "{name}");
            }
            "hostile-quadratic" => assert_eq!((hits.len(), quads.len()), (100, 100)),
            _ => {}
        }
    }
    assert!(found > 0, "the seeds find nothing");
}
