//! The search pattern matcher, held to what a match is
//! (`docs/design/regex-search.md`, "What a match is" and "The simulation";
//! ROADMAP row FT-20).
//!
//! Every construct the syntax admits is a row of a table with a line and the
//! hits worked out by hand; the leftmost-first choices are rows of their own;
//! the counted guard holds four hostile patterns to the bound the simulation
//! promises, a program's states times one more than the line's length; the
//! state cap is driven to its edge and one past it; and over generated
//! patterns and lines the one pass finds exactly what searches run one after
//! another find, by a backtracking reading written here from the rules. No
//! clock is read here.

use proptest::prelude::*;
use tinker_pdf_content::regex::{
    Assertion, ClassMember, PatternError, PatternErrorKind, SearchPattern, Shorthand, Syntax,
    MAX_PATTERN_BYTES, MAX_PATTERN_STATES,
};
use tinker_pdf_content::word_boundaries;

#[track_caller]
fn parses(pattern: &str) -> SearchPattern {
    SearchPattern::parse(pattern).unwrap_or_else(|error| panic!("{pattern:?}: {error}"))
}

/// The hits of `pattern` in `line`, as byte offsets, and the work bound held
/// on the way: counting changes no hit, and no position enters more states
/// than the program has.
#[track_caller]
fn hits(pattern: &str, line: &str) -> Vec<(usize, usize)> {
    let parsed = parses(pattern);
    let found = parsed.matches(line);
    let (counted, stats) = parsed.matches_counted(line);
    assert_eq!(
        found, counted,
        "{pattern:?} over {line:?}: counting changed the hits"
    );
    let bound = parsed.states() as u64 * (line.chars().count() as u64 + 1);
    assert!(
        stats.pattern_states_entered <= bound,
        "{pattern:?} over {line:?}: {} states entered, past {bound}",
        stats.pattern_states_entered
    );
    found.into_iter().map(|hit| (hit.start, hit.end)).collect()
}

// ---- the constructs ----------------------------------------------------------

/// A pattern, a line, and the hits worked out by hand, as byte offsets.
type Fixture = (&'static str, &'static str, &'static [(usize, usize)]);

/// **Every construct H-17 admits matches its fixtures**: per construct a
/// pattern, a line and its hits, each worked out by hand from the rules —
/// literals and escapes, `.`, classes and their members, the six shorthands
/// over the vendored UCD's members beyond ASCII, both anchors, both word
/// boundaries on UAX #29's segmentation, alternation, groups, and every
/// greedy and lazy quantifier. A hit is a byte range; hits never overlap; a
/// match that covers no character is no hit.
#[test]
fn every_construct_matches_its_fixtures() {
    let table: &[Fixture] = &[
        // Literals: every occurrence, never overlapping, case and accents
        // significant, multi-byte characters by their bytes.
        ("a", "banana", &[(1, 2), (3, 4), (5, 6)]),
        ("an", "banana", &[(1, 3), (3, 5)]),
        ("ana", "banana", &[(1, 4)]),
        ("a b", "a ba b", &[(0, 3), (3, 6)]),
        ("A", "aA", &[(1, 2)]),
        ("e", "\u{E9}e", &[(2, 3)]),
        ("\u{E9}", "caf\u{E9} \u{E9}", &[(3, 5), (6, 8)]),
        ("\u{1F600}", "a\u{1F600}b", &[(1, 5)]),
        ("x", "", &[]),
        // Escaped characters: a metacharacter, and punctuation that needs no
        // escape.
        ("\\.", "a.b.", &[(1, 2), (3, 4)]),
        ("\\(\\)", "f()", &[(1, 3)]),
        ("\\\\", "a\\b", &[(1, 2)]),
        ("\\-", "a-b", &[(1, 2)]),
        ("\\$\\^", "^$^", &[(1, 3)]),
        // Control escapes.
        ("\\t", "a\tb", &[(1, 2)]),
        ("\\n|\\r", "a\r\nb", &[(1, 2), (2, 3)]),
        ("\\v\\f", "\u{B}\u{C}", &[(0, 2)]),
        // Code points, two digits and braced.
        ("\\x41", "BAB", &[(1, 2)]),
        ("\\x{e9}", "caf\u{E9}", &[(3, 5)]),
        ("\\x{1F600}", "\u{1F600}\u{1F600}", &[(0, 4), (4, 8)]),
        // Any character: one character, a line feed and a multi-byte one
        // among them.
        (".", "a\u{E9}", &[(0, 1), (1, 3)]),
        ("a.c", "abc a c a\nc", &[(0, 3), (4, 7), (8, 11)]),
        // Classes: characters, ranges, negation, a `]` or `-` as a member,
        // shorthands inside brackets.
        ("[aeiou]", "hello", &[(1, 2), (4, 5)]),
        ("[a-c]", "abcd", &[(0, 1), (1, 2), (2, 3)]),
        ("[^a-c]", "abcd", &[(3, 4)]),
        ("[]a]", "a]b", &[(0, 1), (1, 2)]),
        ("[-a]", "-ab", &[(0, 1), (1, 2)]),
        ("[a-]", "-ab", &[(0, 1), (1, 2)]),
        ("[\u{E9}-\u{EA}]", "e\u{E9}\u{EA}\u{EB}", &[(1, 3), (3, 5)]),
        ("[\\d.]", "v1.2", &[(1, 2), (2, 3), (3, 4)]),
        ("[^\\s]", "a b", &[(0, 1), (2, 3)]),
        ("[\\W]", "a-b", &[(1, 2)]),
        ("[^\\d\\s]", "1 a", &[(2, 3)]),
        // `\d`: `Nd`, an Arabic-Indic digit among them, a superscript not.
        ("\\d", "a1\u{663}\u{B2}", &[(1, 2), (2, 4)]),
        ("\\d+", "x123y45", &[(1, 4), (5, 7)]),
        ("\\D", "1a2", &[(1, 2)]),
        // `\w`: letters, digits, the connector `_`, a combining mark and a
        // joiner; `\W` the rest.
        ("\\w+", "foo_bar, x2!", &[(0, 7), (9, 11)]),
        ("\\w", "e\u{301}", &[(0, 1), (1, 3)]),
        ("\\w", "\u{200D}", &[(0, 3)]),
        ("\\w+", "\u{4E2D}\u{6587} \u{2160}", &[(0, 6), (7, 10)]),
        ("\\W", "a b-c", &[(1, 2), (3, 4)]),
        // `\s`: `White_Space`, the ideographic and no-break spaces among
        // them; `\S` the rest.
        ("\\s", "a b\u{3000}c\u{A0}", &[(1, 2), (3, 6), (7, 9)]),
        ("\\s", "a\u{200B}b", &[]),
        ("\\S+", " ab  c ", &[(1, 3), (5, 6)]),
        // Line anchors.
        ("^a", "aa", &[(0, 1)]),
        ("a$", "aa", &[(1, 2)]),
        ("^ab$", "ab", &[(0, 2)]),
        ("^b", "ab", &[]),
        ("^$", "", &[]),
        // Word boundaries: UAX #29's, so none inside `concat`, `cat's` or
        // `3.145`, and one between two punctuation marks.
        ("\\bcat\\b", "cat concat cat's cat.", &[(0, 3), (17, 20)]),
        ("\\b3\\.14\\b", "3.14 3.145", &[(0, 4)]),
        ("t\\b", "it's tit", &[(7, 8)]),
        ("!\\b\\?", "!?", &[(0, 2)]),
        ("\\Bat", "cat at", &[(1, 3)]),
        ("\\b", "ab", &[]),
        // Alternation.
        ("cat|dog", "dog cat", &[(0, 3), (4, 7)]),
        ("a|b|c", "cab", &[(0, 1), (1, 2), (2, 3)]),
        ("a|", "ba", &[(1, 2)]),
        // Groups, which only group.
        ("(ab)+", "ababab", &[(0, 6)]),
        ("(?:ab)+", "abab", &[(0, 4)]),
        ("a(b|c)d", "abd acd aed", &[(0, 3), (4, 7)]),
        ("()a", "a", &[(0, 1)]),
        // Greedy repetition, as many as can be first.
        ("a*", "baaa", &[(1, 4)]),
        ("a+", "baaab", &[(1, 4)]),
        ("a?", "ab", &[(0, 1)]),
        ("a{2}", "aaaaa", &[(0, 2), (2, 4)]),
        ("a{2,}", "aaaaa", &[(0, 5)]),
        ("a{2,3}", "aaaaa", &[(0, 3), (3, 5)]),
        ("a{0,1}b", "ab b", &[(0, 2), (3, 4)]),
        ("x{1,2}y", "xxxy", &[(1, 4)]),
        ("a{0}b", "ab", &[(1, 2)]),
        ("<.+>", "<a><b>", &[(0, 6)]),
        // Lazy repetition, as few as can be first.
        ("a*?b", "aab", &[(0, 3)]),
        ("a+?", "aaa", &[(0, 1), (1, 2), (2, 3)]),
        ("a??", "a", &[]),
        ("a??b", "ab", &[(0, 2)]),
        ("a{2}?", "aaa", &[(0, 2)]),
        ("a{2,}?", "aaaa", &[(0, 2), (2, 4)]),
        ("a{1,3}?", "aaa", &[(0, 1), (1, 2), (2, 3)]),
        ("<.+?>", "<a><b>", &[(0, 3), (3, 6)]),
    ];
    for (pattern, line, expected) in table {
        assert_eq!(&hits(pattern, line), expected, "{pattern:?} over {line:?}");
    }
}

/// **Leftmost-first picks the documented alternative**: the match that starts
/// leftmost, and of those starting there the one a backtracking reading
/// reaches first — alternatives left to right, a greedy quantifier's most
/// repetitions first, a lazy one's fewest — never the longest for its own
/// sake; an iteration of a repetition past the ones its count requires that
/// consumes nothing fails rather than repeating; and an empty preferred match
/// is no hit and hides the longer one behind it.
#[test]
fn leftmost_first_picks_the_documented_alternative() {
    let table: &[Fixture] = &[
        // The leftmost start wins over the preferred alternative.
        ("b|ab", "ab", &[(0, 2)]),
        // Alternatives left to right, the first that leads to a match.
        ("a|ab", "ab", &[(0, 1)]),
        ("ab|a", "ab", &[(0, 2)]),
        ("(a|ab)c?", "abc", &[(0, 1)]),
        ("(a|ab)(c|bcd)", "abcd", &[(0, 4)]),
        // A greedy quantifier takes as many as still lead to a match, a lazy
        // one as few.
        ("a*a", "aaa", &[(0, 3)]),
        ("a*?a", "aaa", &[(0, 1), (1, 2), (2, 3)]),
        ("a{1,3}a", "aaaa", &[(0, 4)]),
        ("a{1,3}?a", "aaaa", &[(0, 2), (2, 4)]),
        ("(a+?)b", "aab", &[(0, 3)]),
        // A preferred empty match is no hit, and the longer match behind it
        // is not taken.
        ("|a", "a", &[]),
        ("x*|y+", "yy", &[]),
        ("y+|x*", "yy", &[(0, 2)]),
        // An iteration that consumes nothing fails rather than repeating:
        // the loops end, and the empty alternative's iteration gives way to
        // the one that consumes.
        ("(a*)*b", "aab", &[(0, 3)]),
        ("(a|)*", "aab", &[(0, 2)]),
        ("(|a)*", "aab", &[(0, 2)]),
        ("(|a)+", "a", &[(0, 1)]),
        ("(|a)*?b", "aab", &[(0, 3)]),
        // At every depth: a new iteration of the outer loop that consumes
        // nothing fails, so the inner lazy one's iteration that reads is
        // taken before the outer loop's way out.
        ("(?:b*?)*", "bb", &[(0, 2)]),
        ("(?:(?:a|)*)*b", "aab", &[(0, 3)]),
        // In a counted repetition too: each optional copy that consumes
        // nothing fails, where the copies the count requires may consume
        // nothing.
        ("(|a){0,2}", "a", &[(0, 1)]),
        ("(|a){0,2}", "aaa", &[(0, 2), (2, 3)]),
        ("(|a){2}", "a", &[]),
        ("(|a){1,2}", "aa", &[(0, 1), (1, 2)]),
        ("(a?){2}b", "ab", &[(0, 2)]),
        ("(\\b){0,3}a", "a", &[(0, 1)]),
    ];
    for (pattern, line, expected) in table {
        assert_eq!(&hits(pattern, line), expected, "{pattern:?} over {line:?}");
    }
}

// ---- the counted guard -------------------------------------------------------

/// The line lengths the guard runs at: `N` and twice it.
const N: usize = 5_000;

/// **The counted guard: a hostile pattern costs work linear in the text.**
/// `(a*)*b`, `(a|aa)*c`, `(x+x+)+y` and `x*y|x`, each over a line of
/// `N` and of `2N` of the character it repeats — the lines a backtracking
/// reading takes time exponential or quadratic in — enter at most the
/// program's states times one more than the line's length, read the whole
/// line, and `x*y|x` finds its `n` hits, one a character. A count against a
/// bound, never a clock: it holds on every target the guard suite runs on.
#[test]
fn a_hostile_pattern_costs_work_linear_in_the_text() {
    for (pattern, letter) in [
        ("(a*)*b", 'a'),
        ("(a|aa)*c", 'a'),
        ("(x+x+)+y", 'x'),
        ("x*y|x", 'x'),
    ] {
        let parsed = parses(pattern);
        let states = parsed.states() as u64;
        for n in [N, 2 * N] {
            let line: String = std::iter::repeat_n(letter, n).collect();
            let (found, stats) = parsed.matches_counted(&line);
            let entered = stats.pattern_states_entered;
            let bound = states * (n as u64 + 1);
            assert!(
                entered <= bound,
                "{pattern:?} over {n} characters entered {entered} states, past {bound}"
            );
            assert!(
                entered > n as u64,
                "{pattern:?} over {n} characters entered {entered} states: it did not read the line"
            );
            if pattern == "x*y|x" {
                let expected: Vec<_> = (0..n).map(|i| i..i + 1).collect();
                assert_eq!(found, expected, "{pattern:?} finds a hit a character");
            } else {
                assert!(found.is_empty(), "{pattern:?} has nothing to find");
            }
            assert_eq!(stats.work(), entered, "the states entered are the steps");
        }
    }
}

// ---- the cap -----------------------------------------------------------------

/// **`MAX_PATTERN_STATES` fires**, by its own refusal: a program of exactly
/// the cap — 8 191 literals in counted copies and the match state — parses,
/// one literal more is `ProgramTooLarge` at offset 0, the pattern as a whole;
/// counted repetitions nested past any size are refused the same way; and a
/// malformed pattern is refused for what is malformed, never for its size.
#[test]
fn a_program_past_the_state_cap_is_refused() {
    let at_cap = parses("(?:a{1000}){8}a{191}");
    assert_eq!(at_cap.states(), MAX_PATTERN_STATES);
    let whole = at_cap.matches(&"a".repeat(8_191));
    assert!(
        matches!(whole.as_slice(), [hit] if *hit == (0..8_191)),
        "{whole:?}"
    );
    let too_large = Err(PatternError {
        offset: 0,
        kind: PatternErrorKind::ProgramTooLarge,
    });
    for pattern in [
        "(?:a{1000}){8}a{192}",
        "((a{1000}){1000}){1000}",
        "(?:(?:\\w{1000}){1000}){1000}x",
        // Each optional copy of a body that can match nothing is four
        // states, its split, the body and the body's split again: 2 100
        // copies are 8 400.
        "(?:a?){0,1000}(?:b?){0,1000}(?:c?){0,100}",
    ] {
        assert_eq!(SearchPattern::parse(pattern), too_large, "{pattern}");
    }
    // And 2 000 of them, the failure state and the match state are within it.
    assert_eq!(parses("(?:a?){0,1000}(?:b?){0,1000}").states(), 8_002);
    assert_eq!(
        SearchPattern::parse("((a{1000}){1000}){1000}("),
        Err(PatternError {
            offset: 23,
            kind: PatternErrorKind::UnclosedGroup,
        })
    );
    // The longest pattern of literals the length cap admits is well under
    // the state cap.
    assert_eq!(
        parses(&"a".repeat(MAX_PATTERN_BYTES)).states(),
        MAX_PATTERN_BYTES + 1
    );
}

// ---- a backtracking reading, from the rules ---------------------------------

/// The characters generated lines are made of, and what each shorthand
/// holds of them, written here from the classes' definitions: `1` is `Nd`
/// and a word character, the letters are word characters, the space is
/// `White_Space`, and `-` is none of them.
const ALPHABET: [char; 6] = ['a', 'b', ' ', '-', '1', '\u{E9}'];

fn shorthand_holds(shorthand: Shorthand, c: char) -> bool {
    let digit = c == '1';
    let word = matches!(c, 'a' | 'b' | '1' | '\u{E9}');
    let space = c == ' ';
    match shorthand {
        Shorthand::Digit => digit,
        Shorthand::NotDigit => !digit,
        Shorthand::Word => word,
        Shorthand::NotWord => !word,
        Shorthand::Space => space,
        Shorthand::NotSpace => !space,
    }
}

fn class_holds(negated: bool, members: &[ClassMember], c: char) -> bool {
    let named = members.iter().any(|member| match *member {
        ClassMember::Char(m) => m == c,
        ClassMember::Range(first, last) => (first..=last).contains(&c),
        ClassMember::Shorthand(shorthand) => shorthand_holds(shorthand, c),
    });
    named != negated
}

/// A line and its word boundaries.
struct Line<'a> {
    text: &'a str,
    boundaries: Vec<usize>,
}

impl Line<'_> {
    fn char_at(&self, at: usize) -> Option<char> {
        self.text.get(at..)?.chars().next()
    }
}

/// Whether `node` matches at `at` in a way `k` accepts the end of, trying the
/// ways in a backtracking reading's order.
fn walk(node: &Syntax, line: &Line<'_>, at: usize, k: &mut dyn FnMut(usize) -> bool) -> bool {
    match node {
        Syntax::Empty => k(at),
        Syntax::Char(c) => line.char_at(at) == Some(*c) && k(at + c.len_utf8()),
        Syntax::Any => line.char_at(at).is_some_and(|c| k(at + c.len_utf8())),
        Syntax::Class { negated, members } => line
            .char_at(at)
            .is_some_and(|c| class_holds(*negated, members, c) && k(at + c.len_utf8())),
        Syntax::Assert(assertion) => {
            let boundary = line.boundaries.contains(&at);
            let holds = match assertion {
                Assertion::LineStart => at == 0,
                Assertion::LineEnd => at == line.text.len(),
                Assertion::WordBoundary => boundary,
                Assertion::NotWordBoundary => !boundary,
            };
            holds && k(at)
        }
        Syntax::Group(inner) => walk(inner, line, at, k),
        Syntax::Concat(items) => sequence(items, line, at, k),
        Syntax::Alternate(alternatives) => alternatives
            .iter()
            .any(|alternative| walk(alternative, line, at, &mut *k)),
        Syntax::Repeat {
            inner,
            min,
            max,
            greedy,
        } => repeat(inner, (*min, *max, *greedy), 0, line, at, k),
    }
}

fn sequence(
    items: &[Syntax],
    line: &Line<'_>,
    at: usize,
    k: &mut dyn FnMut(usize) -> bool,
) -> bool {
    match items.split_first() {
        None => k(at),
        Some((first, rest)) => walk(first, line, at, &mut |end| sequence(rest, line, end, k)),
    }
}

/// `count` iterations made: another, and the ones after it, or none — the
/// greedy order or the lazy one — where an iteration past the `min` required
/// that consumes nothing fails.
fn repeat(
    inner: &Syntax,
    (min, max, greedy): (u32, Option<u32>, bool),
    count: u32,
    line: &Line<'_>,
    at: usize,
    k: &mut dyn FnMut(usize) -> bool,
) -> bool {
    if max == Some(count) {
        return k(at);
    }
    let again = |k: &mut dyn FnMut(usize) -> bool| {
        walk(inner, line, at, &mut |end| {
            if count >= min && end == at {
                return false;
            }
            repeat(inner, (min, max, greedy), count + 1, line, end, k)
        })
    };
    if count < min {
        again(k)
    } else if greedy {
        again(&mut *k) || k(at)
    } else {
        k(at) || again(k)
    }
}

/// The hits searches run one after another find: each the leftmost-first
/// match from where the last ended, a character further after an empty one,
/// which is no hit.
fn searched(pattern: &SearchPattern, text: &str) -> Vec<(usize, usize)> {
    let line = Line {
        text,
        boundaries: word_boundaries(text),
    };
    let starts: Vec<usize> = text
        .char_indices()
        .map(|(at, _)| at)
        .chain([text.len()])
        .collect();
    let mut hits = Vec::new();
    let mut from = 0;
    loop {
        let found = starts
            .iter()
            .filter(|&&start| start >= from)
            .find_map(|&start| {
                let mut end = None;
                walk(pattern.syntax(), &line, start, &mut |at| {
                    end = Some(at);
                    true
                })
                .then_some(())?;
                Some((start, end?))
            });
        let Some((start, end)) = found else {
            return hits;
        };
        if start < end {
            hits.push((start, end));
            from = end;
        } else {
            match starts.iter().find(|&&at| at > start) {
                Some(&next) => from = next,
                None => return hits,
            }
        }
    }
}

/// A pattern of the alphabet's characters, `.`, classes, shorthands and
/// assertions, joined, alternated, grouped and repeated by every quantifier.
fn generated_pattern() -> impl Strategy<Value = String> {
    let leaf = proptest::sample::select(vec![
        "a", "b", " ", "-", "1", "\u{E9}", ".", "[ab]", "[^a]", "[a-b]", "[\\w-]", "[^\\s1]",
        "\\d", "\\w", "\\s", "\\D", "\\W", "\\S", "^", "$", "\\b", "\\B", "",
    ])
    .prop_map(String::from);
    leaf.prop_recursive(4, 24, 3, |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 1..4).prop_map(|items| items.concat()),
            proptest::collection::vec(inner.clone(), 2..4)
                .prop_map(|items| format!("(?:{})", items.join("|"))),
            (
                inner,
                proptest::sample::select(vec![
                    "*", "+", "?", "*?", "+?", "??", "{2}", "{0,2}", "{1,}", "{1,3}?", "{0}",
                    "{2,}?", "{0,1}",
                ])
            )
                .prop_map(|(item, quantifier)| format!("(?:{item}){quantifier}")),
        ]
    })
}

fn generated_line() -> impl Strategy<Value = String> {
    proptest::collection::vec(proptest::sample::select(ALPHABET.to_vec()), 0..9)
        .prop_map(|chars| chars.into_iter().collect())
}

proptest! {
    /// **The one pass finds what searches run one after another find**, by a
    /// backtracking reading of the tree written here from the rules —
    /// leftmost-first, an iteration past the count's required ones that
    /// consumes nothing failing — over generated patterns and lines, within
    /// the work bound.
    #[test]
    fn the_one_pass_finds_what_searches_run_one_after_another_find(
        pattern in generated_pattern(),
        line in generated_line(),
    ) {
        let parsed = SearchPattern::parse(&pattern);
        prop_assert!(parsed.is_ok(), "{:?}: {:?}", pattern, parsed);
        if let Ok(parsed) = parsed {
            let (found, stats) = parsed.matches_counted(&line);
            let found: Vec<(usize, usize)> =
                found.into_iter().map(|hit| (hit.start, hit.end)).collect();
            prop_assert_eq!(found, searched(&parsed, &line), "{:?} over {:?}", pattern, line);
            let bound = parsed.states() as u64 * (line.chars().count() as u64 + 1);
            prop_assert!(stats.pattern_states_entered <= bound);
        }
    }

    /// **No pattern and no line panics the matcher**, and the work bound
    /// holds over arbitrary ones: a pattern the parser refuses is refused
    /// with its error, and one it compiles is run.
    #[test]
    fn arbitrary_patterns_match_within_the_bound(
        pattern in prop_oneof![
            any::<String>(),
            proptest::collection::vec(
                proptest::sample::select(vec![
                    '\\', '.', '[', ']', '(', ')', '{', '}', '*', '+', '?', '|', '^', '$', '-',
                    ',', ':', 'a', 'b', 'd', 'w', 's', 'B', '0', '1', '2', '9', '\u{E9}', ' ',
                ]),
                0..64,
            )
            .prop_map(|chars| chars.into_iter().collect::<String>()),
        ],
        line in any::<String>(),
    ) {
        if let Ok(parsed) = SearchPattern::parse(&pattern) {
            prop_assert!(parsed.states() <= MAX_PATTERN_STATES);
            let (found, stats) = parsed.matches_counted(&line);
            let bound = parsed.states() as u64 * (line.chars().count() as u64 + 1);
            prop_assert!(stats.pattern_states_entered <= bound);
            let mut last = 0;
            for hit in &found {
                prop_assert!(hit.start >= last && hit.start < hit.end && hit.end <= line.len());
                prop_assert!(line.is_char_boundary(hit.start) && line.is_char_boundary(hit.end));
                last = hit.end;
            }
        }
    }
}
