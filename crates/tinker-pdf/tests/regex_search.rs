//! A pattern inside the search options (`docs/design/regex-search.md`,
//! ROADMAP row FT-20): `TextPage::search_pattern`.
//!
//! Every page is built as `selection.rs` builds its pages — a face
//! synthesised to cover exactly what the page draws (`epub_support::typeface`)
//! and `DocumentBuilder::glyph_run`, which places every glyph and states the
//! text it stands for — so the default and `bundled-fonts` builds read the
//! same text. Every expected quad is worked out here from the glyph boxes
//! `Page::text` reports, by the rule restated in this file, and every
//! expected hit by hand from the pattern and the line. No clock is read here.

mod epub_support;
mod written_support;

use epub_support::typeface::Face;
use tinker_pdf::{Document, Quad, SearchOptions, SearchPattern, TextPage};
use tinker_pdf_cos::build::{DocumentBuilder, Glyph, PlacedGlyph};

/// The font size: the face's 500 units of a 1000-unit em at twenty points is
/// an advance of ten.
const SIZE: f64 = 20.0;
const ADVANCE: f64 = 10.0;

/// One glyph of a line: the glyph of `glyph` in the face, standing for
/// `text`.
struct Drawn {
    glyph: char,
    text: String,
}

/// `text` a glyph a character, each standing for itself.
fn each(text: &str) -> Vec<Drawn> {
    text.chars()
        .map(|c| Drawn {
            glyph: c,
            text: c.to_string(),
        })
        .collect()
}

/// A one-page document of `lines`, each a run of glyphs an advance apart from
/// the left margin, thirty points under the one before, in a face covering
/// every glyph they draw.
fn page(label: &str, lines: &[Vec<Drawn>]) -> TextPage {
    let mut covers: Vec<char> = lines.iter().flatten().map(|drawn| drawn.glyph).collect();
    covers.sort_unstable();
    covers.dedup();
    let covers: String = covers.into_iter().collect();
    let face = Face::new("Fixture Patterns", &covers);
    let program = face.build();
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F0", b"FixturePatterns", &program));
    let mut content = Vec::new();
    for (row, line) in lines.iter().enumerate() {
        let glyphs: Vec<PlacedGlyph<'_>> = line
            .iter()
            .enumerate()
            .map(|(i, drawn)| PlacedGlyph {
                glyph: Glyph {
                    id: face
                        .glyph_of(drawn.glyph)
                        .expect("the face covers what the page draws"),
                    text: &drawn.text,
                },
                x: i as f64 * ADVANCE,
                rise: 0.0,
            })
            .collect();
        let y = 700.0 - 30.0 * row as f64;
        assert!(builder.glyph_run(
            &mut content,
            b"F0",
            SIZE,
            [1.0, 0.0, 0.0, 1.0, 40.0, y],
            &glyphs
        ));
    }
    builder.add_page(600.0, 800.0, |page| page.raw(&content));
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    Document::open(bytes)
        .expect("the page opens")
        .page(0)
        .expect("a page")
        .text()
}

/// The quad a hit covering glyphs `first..=last` of `line` is boxed by, for a
/// line drawn left to right: from the first glyph's left edge to the last's
/// right edge, as `search_with` boxes its own.
fn boxed(text: &TextPage, (line, first, last): (usize, usize, usize)) -> Quad {
    let chars = &text.lines()[line].chars;
    Quad {
        ul: chars[first].quad.ul,
        ll: chars[first].quad.ll,
        ur: chars[last].quad.ur,
        lr: chars[last].quad.lr,
    }
}

#[track_caller]
fn parses(pattern: &str) -> SearchPattern {
    SearchPattern::parse(pattern).unwrap_or_else(|error| panic!("{pattern:?}: {error}"))
}

/// Case and accents significant, anywhere in a line: the fold that changes
/// nothing, so a construct is matched against the page's text as it stands.
const EXACT: SearchOptions = SearchOptions {
    case_sensitive: true,
    whole_word: false,
    diacritic_insensitive: false,
};

/// The constructs page's four lines. `३` is DEVANAGARI DIGIT THREE, a digit
/// of `General_Category` `Nd` beyond ASCII.
const LINES: [&str; 4] = [
    "Tinker 2024 (draft) v1.2",
    "caf\u{e9} au lait, r\u{e9}sum\u{e9} and resume",
    "aaa ab abb abbb",
    "M\u{fc}ller's \u{969}.14 data_set",
];

/// One construct's row: a pattern and its hits, each a line and the first
/// and last glyph it covers, in the order the search finds them.
type Row = (&'static str, &'static [(usize, usize, usize)]);

/// The rows, each worked out by hand from the four lines, whose glyphs are
/// numbered from 0:
///
/// ```text
/// 0  T i n k e r _ 2 0 2 4 _ ( d r a f t ) _ v 1 . 2
/// 1  c a f é _ a u _ l a i t , _ r é s u m é _ a n d _ r e s u m e
/// 2  a a a _ a b _ a b b _ a b b b
/// 3  M ü l l e r ' s _ ३ . 1 4 _ d a t a _ s e t
/// ```
const ROWS: &[Row] = &[
    // A literal, and an escaped character.
    ("lait", &[(1, 8, 11)]),
    ("\\.", &[(0, 22, 22), (3, 10, 10)]),
    ("\\(draft\\)", &[(0, 12, 18)]),
    // A control escape: a page's text holds no control character.
    ("\\t", &[]),
    // A code point, both spellings.
    ("\\xE9", &[(1, 3, 3), (1, 15, 15), (1, 19, 19)]),
    ("M\\x{FC}ller", &[(3, 0, 5)]),
    // Any character.
    ("caf.", &[(1, 0, 3)]),
    ("d..ft", &[(0, 13, 17)]),
    // A class with a range, a class holding a shorthand and a punctuation
    // mark, and a negated class of two shorthands.
    (
        "[0-9]+",
        &[(0, 7, 10), (0, 21, 21), (0, 23, 23), (3, 11, 12)],
    ),
    ("[\\d.]+", &[(0, 7, 10), (0, 21, 23), (3, 9, 12)]),
    (
        "[^\\w\\s]",
        &[
            (0, 12, 12),
            (0, 18, 18),
            (0, 22, 22),
            (1, 12, 12),
            (3, 6, 6),
            (3, 10, 10),
        ],
    ),
    // The shorthands: `\d` holds the Devanagari three, `\w` the accented
    // letters and the connector, `\s` the spaces.
    (
        "\\d+",
        &[(0, 7, 10), (0, 21, 21), (0, 23, 23), (3, 9, 9), (3, 11, 12)],
    ),
    ("\\d\\D\\d", &[(0, 21, 23), (3, 9, 11)]),
    ("\\s\\d", &[(0, 6, 7), (3, 8, 9)]),
    ("\\W\\(", &[(0, 11, 12)]),
    // The line anchors.
    ("^\\w+", &[(0, 0, 5), (1, 0, 3), (2, 0, 2), (3, 0, 5)]),
    (
        "\\S+$",
        &[(0, 20, 23), (1, 25, 30), (2, 11, 14), (3, 14, 21)],
    ),
    // The word boundaries: `ab` beginning a word, and every `b` inside one.
    ("\\bab", &[(2, 4, 5), (2, 7, 8), (2, 11, 12)]),
    (
        "\\Bb",
        &[
            (2, 5, 5),
            (2, 8, 8),
            (2, 9, 9),
            (2, 12, 12),
            (2, 13, 13),
            (2, 14, 14),
        ],
    ),
    // Alternation, and a group holding one.
    ("au|and", &[(1, 5, 6), (1, 21, 23)]),
    ("r(\\xE9|e)sum(?:\\xE9|e)", &[(1, 14, 19), (1, 25, 30)]),
    // Greedy repetition.
    ("\\bab*\\b", &[(2, 4, 5), (2, 7, 9), (2, 11, 14)]),
    ("ab+", &[(2, 4, 5), (2, 7, 9), (2, 11, 14)]),
    ("abb?", &[(2, 4, 5), (2, 7, 9), (2, 11, 13)]),
    ("\\d{4}", &[(0, 7, 10)]),
    ("ab{2,}", &[(2, 7, 9), (2, 11, 14)]),
    ("\\d{2,3}", &[(0, 7, 9), (3, 11, 12)]),
    ("\\ba{3}\\b", &[(2, 0, 2)]),
    ("d.*a", &[(0, 13, 15), (3, 14, 17)]),
    // Lazy repetition: as few as can be first.
    ("d.*?a", &[(0, 13, 15), (3, 14, 15)]),
    ("ab+?", &[(2, 4, 5), (2, 7, 8), (2, 11, 12)]),
    ("ab??\\b", &[(2, 2, 2), (2, 4, 5)]),
    ("ab{2,}?", &[(2, 7, 9), (2, 11, 13)]),
    ("\\d{2,3}?", &[(0, 7, 8), (0, 9, 10), (3, 11, 12)]),
];

/// The constructs page.
fn constructs_page() -> TextPage {
    let lines: Vec<Vec<Drawn>> = LINES.iter().map(|line| each(line)).collect();
    let text = page("a page of every construct", &lines);
    let read: Vec<&str> = text.lines().iter().map(|l| l.text.as_str()).collect();
    assert_eq!(read, LINES, "the page reads as drawn");
    for (line, drawn) in text.lines().iter().zip(LINES) {
        assert_eq!(
            line.chars.len(),
            drawn.chars().count(),
            "a glyph a character"
        );
    }
    text
}

/// **Every construct finds its known hits on a page**: per construct of the
/// syntax a pattern and the glyphs of each of its hits, worked out by hand —
/// literals and escapes, code points, `.`, classes and the six shorthands
/// over characters beyond ASCII, both anchors, both word boundaries,
/// alternation, groups, and greedy and lazy quantifiers — each hit's quad
/// computed from the glyph boxes `Page::text` reports, from its first
/// glyph's left edge to its last glyph's right edge, and held to the bit.
/// The counted search finds the same quads, within its bound.
#[test]
fn each_construct_finds_its_known_hits_on_a_page() {
    let text = constructs_page();
    for (pattern, hits) in ROWS {
        let parsed = parses(pattern);
        let found = text.search_pattern(&parsed, &EXACT);
        let expected: Vec<Quad> = hits.iter().map(|&hit| boxed(&text, hit)).collect();
        assert_eq!(found, expected, "{pattern:?}");
        let (counted, stats) = text.search_pattern_counted(&parsed, &EXACT);
        assert_eq!(counted, found, "{pattern:?}: counting changed the hits");
        let bound: u64 = LINES
            .iter()
            .map(|line| parsed.states() as u64 * (line.chars().count() as u64 + 1))
            .sum();
        assert!(
            stats.pattern_states_entered > 0 && stats.pattern_states_entered <= bound,
            "{pattern:?}: {} states entered, against {bound}",
            stats.pattern_states_entered
        );
    }
}

/// Every combination of the three switches.
fn every_option_set() -> Vec<SearchOptions> {
    (0..8u8)
        .map(|bits| SearchOptions {
            case_sensitive: bits & 1 != 0,
            whole_word: bits & 2 != 0,
            diacritic_insensitive: bits & 4 != 0,
        })
        .collect()
}

/// `needle` as a pattern of literals, each metacharacter escaped — and each
/// character outside ASCII written as the code point it is, so the twin
/// spells the needle in the syntax's two ways.
fn twin(needle: &str) -> String {
    let mut pattern = String::new();
    for c in needle.chars() {
        if "\\.[](){}*+?|^$".contains(c) {
            pattern.push('\\');
            pattern.push(c);
        } else if c.is_ascii() {
            pattern.push(c);
        } else {
            pattern.push_str(&format!("\\x{{{:X}}}", u32::from(c)));
        }
    }
    pattern
}

/// The options page: capitals and lower case, an accent precomposed and the
/// same accent as a glyph of its own, a ligature glyph standing for `ffi`, a
/// capital I with a dot, and a Greek word in capitals ending in sigma.
fn options_page() -> TextPage {
    let mut lines = vec![
        each("Tinker tinker TINKER tinkers"),
        each("R\u{c9}SUM\u{c9} r\u{e9}sum\u{e9} resume"),
        // `re´sume´`, each accent a glyph of its own after its letter.
        each("re\u{301}sume\u{301} cafe\u{301}"),
    ];
    // `office`, its `ffi` one glyph.
    let mut office = each("o");
    office.push(Drawn {
        glyph: '\u{fb03}',
        text: "ffi".to_string(),
    });
    office.extend(each("ce"));
    lines.push(office);
    lines.push(each(
        "\u{130}stanbul \u{39f}\u{394}\u{39f}\u{3a3} \u{39f}\u{394}\u{39f}\u{3a3}",
    ));
    let text = page("a page the options part", &lines);
    let read: Vec<&str> = text.lines().iter().map(|l| l.text.as_str()).collect();
    assert_eq!(
        read,
        [
            "Tinker tinker TINKER tinkers",
            "R\u{c9}SUM\u{c9} r\u{e9}sum\u{e9} resume",
            "re\u{301}sume\u{301} cafe\u{301}",
            "office",
            "\u{130}stanbul \u{39f}\u{394}\u{39f}\u{3a3} \u{39f}\u{394}\u{39f}\u{3a3}",
        ],
        "the page reads as drawn"
    );
    text
}

/// **The options compose with a pattern**: case, diacritics and whole word,
/// in each of their eight combinations, each hold a pattern to its literal
/// twin — the pattern spelling a needle, its metacharacters escaped and its
/// characters beyond ASCII written as code points — whose quads are
/// `search_with`'s for that needle, to the bit; and each switch changes what
/// a pattern finds as it changes what its twin finds. The one difference
/// the design names is pinned: a needle lower-cased whole ends a word's
/// capital sigma in `ς`, and a pattern folded a character at a time, as the
/// page is, in `σ`, so only the pattern finds the page's word.
#[test]
fn the_options_compose_with_a_pattern() {
    let text = options_page();
    let needles = [
        "tinker",
        "Tinker",
        "TINKER",
        "tinkers",
        "r\u{e9}sum\u{e9}",
        "R\u{c9}SUM\u{c9}",
        "resume",
        "re\u{301}sume\u{301}",
        "cafe",
        "caf\u{e9}",
        "e\u{301}",
        "office",
        "ffi",
        "ice",
        "\u{130}stanbul",
        "i\u{307}stanbul",
        "r",
        "e",
        "zz",
    ];
    for options in every_option_set() {
        for needle in needles {
            let pattern = parses(&twin(needle));
            assert_eq!(
                text.search_pattern(&pattern, &options),
                text.search_with(needle, &options),
                "{needle:?} as {:?} under {options:?}",
                twin(needle)
            );
        }
    }

    // Each switch changes what a pattern finds as it changes its twin.
    let count = |pattern: &str, options: SearchOptions| {
        text.search_pattern(&parses(pattern), &options).len()
    };
    let default = SearchOptions::default();
    let case = SearchOptions {
        case_sensitive: true,
        ..default
    };
    let accents = SearchOptions {
        diacritic_insensitive: true,
        ..default
    };
    let word = SearchOptions {
        whole_word: true,
        ..default
    };
    assert_eq!(count("tinker", default), 4);
    assert_eq!(count("tinker", case), 2);
    assert_eq!(count("tinker", word), 3, "not inside tinkers");
    assert_eq!(count("r\\xE9sum\\xE9", default), 2);
    assert_eq!(count("r\\xE9sum\\xE9", case), 1);
    assert_eq!(count("r\\xE9sum\\xE9", accents), 4);
    // A class composes the same way: `[eé]` is `e` without diacritics, and
    // `[a-z]` takes every capital's image without case.
    assert_eq!(count("r[e\\xE9]sum[e\\xE9]", default), 3);
    assert_eq!(count("r[e\\xE9]sum[e\\xE9]", accents), 4);
    assert_eq!(count("\\b[a-z]+ker\\b", default), 3);
    assert_eq!(count("\\b[a-z]+ker\\b", case), 1);
    assert_eq!(count("[a-z]+ker", word), 3);

    // The sigma: the needle's last letter lower-cases whole to `ς`, which the
    // page, folded a glyph at a time, holds as `σ`.
    let greek = "\u{39f}\u{394}\u{39f}\u{3a3}";
    assert_eq!(text.search_with(greek, &case).len(), 2);
    assert_eq!(text.search_with(greek, &default).len(), 0);
    assert_eq!(count(&twin(greek), default), 2);
    assert_eq!(count(&twin(greek), case), 2);
}
