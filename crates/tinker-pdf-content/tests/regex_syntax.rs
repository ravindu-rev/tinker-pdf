//! The search pattern parser, held to the syntax H-17 settled
//! (`docs/design/regex-search.md`, "The syntax"; ROADMAP row FT-20).
//!
//! Every construct the syntax admits is a row of a table with the tree it is
//! read into, worked out by hand from the design's rules; every malformed
//! pattern is a row with the byte its error names and the kind; the three
//! caps on input are each driven to their edge and one past it; and two
//! properties hold over arbitrary text: no pattern panics the parser, and a
//! needle with its punctuation escaped is read as its characters. No clock is
//! read here.

use proptest::prelude::*;
use tinker_pdf_content::regex::{
    Assertion, ClassMember, PatternError, PatternErrorKind, SearchPattern, Shorthand, Syntax,
    MAX_PATTERN_BYTES, MAX_PATTERN_NESTING, MAX_PATTERN_REPETITION,
};

// ---- building trees by hand ------------------------------------------------

fn c(ch: char) -> Syntax {
    Syntax::Char(ch)
}

fn cat(items: Vec<Syntax>) -> Syntax {
    Syntax::Concat(items)
}

fn alt(items: Vec<Syntax>) -> Syntax {
    Syntax::Alternate(items)
}

fn group(inner: Syntax) -> Syntax {
    Syntax::Group(Box::new(inner))
}

fn rep(inner: Syntax, min: u32, max: Option<u32>, greedy: bool) -> Syntax {
    Syntax::Repeat {
        inner: Box::new(inner),
        min,
        max,
        greedy,
    }
}

fn class(negated: bool, members: Vec<ClassMember>) -> Syntax {
    Syntax::Class { negated, members }
}

fn short(shorthand: Shorthand) -> Syntax {
    class(false, vec![ClassMember::Shorthand(shorthand)])
}

fn chars(text: &str) -> Vec<ClassMember> {
    text.chars().map(ClassMember::Char).collect()
}

fn range(first: char, last: char) -> ClassMember {
    ClassMember::Range(first, last)
}

fn assert(assertion: Assertion) -> Syntax {
    Syntax::Assert(assertion)
}

/// The tree's depth, walked on a heap stack so the walk itself stays shallow.
fn depth(syntax: &Syntax) -> usize {
    let mut deepest = 0;
    let mut stack = vec![(syntax, 1usize)];
    while let Some((node, at)) = stack.pop() {
        deepest = deepest.max(at);
        match node {
            Syntax::Concat(items) | Syntax::Alternate(items) => {
                stack.extend(items.iter().map(|item| (item, at + 1)));
            }
            Syntax::Repeat { inner, .. } | Syntax::Group(inner) => stack.push((inner, at + 1)),
            _ => {}
        }
    }
    deepest
}

#[track_caller]
fn parses(pattern: &str) -> SearchPattern {
    SearchPattern::parse(pattern).unwrap_or_else(|error| panic!("{pattern:?}: {error}"))
}

// ---- the constructs ----------------------------------------------------------

/// **Every construct H-17 admits, read into its tree**: literals, escaped
/// characters, control escapes, code points, `.`, classes and their members,
/// the six shorthands, both anchors, both word boundaries, alternation,
/// groups, and every greedy and lazy quantifier, alone and in combination.
#[test]
fn every_construct_parses_to_its_tree() {
    use Assertion::{LineEnd, LineStart, NotWordBoundary, WordBoundary};
    use Shorthand::{Digit, NotDigit, NotSpace, NotWord, Space, Word};
    let table: Vec<(&str, Syntax)> = vec![
        // The empty pattern, and literals: every character but the fourteen
        // metacharacters, punctuation and non-Latin text among them.
        ("", Syntax::Empty),
        ("a", c('a')),
        ("abc", cat(vec![c('a'), c('b'), c('c')])),
        ("é\u{1F600}", cat(vec![c('é'), c('\u{1F600}')])),
        (
            "a -,#'\"/",
            cat(vec![
                c('a'),
                c(' '),
                c('-'),
                c(','),
                c('#'),
                c('\''),
                c('"'),
                c('/'),
            ]),
        ),
        ("\t\n", cat(vec![c('\t'), c('\n')])),
        // Each metacharacter escaped, and punctuation that needs no escape
        // escaped all the same.
        ("\\\\", c('\\')),
        ("\\.", c('.')),
        ("\\[", c('[')),
        ("\\]", c(']')),
        ("\\(", c('(')),
        ("\\)", c(')')),
        ("\\{", c('{')),
        ("\\}", c('}')),
        ("\\*", c('*')),
        ("\\+", c('+')),
        ("\\?", c('?')),
        ("\\|", c('|')),
        ("\\^", c('^')),
        ("\\$", c('$')),
        (
            "\\-\\#\\/\\_\\~\\@\\`",
            cat("-#/_~@`".chars().map(c).collect()),
        ),
        // Control escapes, U+0009 to U+000D in the order the table gives.
        ("\\t", c('\u{9}')),
        ("\\n", c('\u{A}')),
        ("\\v", c('\u{B}')),
        ("\\f", c('\u{C}')),
        ("\\r", c('\u{D}')),
        // Code points: two hex digits, or one to six in braces.
        ("\\x41", c('A')),
        ("\\x4a\\x4A", cat(vec![c('J'), c('J')])),
        ("\\xFF", c('\u{FF}')),
        ("\\x{0}", c('\u{0}')),
        ("\\x{1F600}", c('\u{1F600}')),
        ("\\x{00000A}", c('\n')),
        ("\\x{10FFFF}", c('\u{10FFFF}')),
        // Any character.
        (".", Syntax::Any),
        ("a.b", cat(vec![c('a'), Syntax::Any, c('b')])),
        // Classes: members, ranges, negation, and the places `]`, `-` and
        // `^` are members.
        ("[abc]", class(false, chars("abc"))),
        ("[^abc]", class(true, chars("abc"))),
        (
            "[a-z0-9]",
            class(false, vec![range('a', 'z'), range('0', '9')]),
        ),
        ("[a-a]", class(false, vec![range('a', 'a')])),
        ("[]a]", class(false, chars("]a"))),
        ("[^]a]", class(true, chars("]a"))),
        ("[-a]", class(false, chars("-a"))),
        ("[^-a]", class(true, chars("-a"))),
        ("[a-]", class(false, chars("a-"))),
        (
            "[a-c-]",
            class(false, vec![range('a', 'c'), ClassMember::Char('-')]),
        ),
        ("[--a]", class(false, vec![range('-', 'a')])),
        ("[!--]", class(false, vec![range('!', '-')])),
        ("[]-a]", class(false, vec![range(']', 'a')])),
        ("[a\\-z]", class(false, chars("a-z"))),
        ("[a^]", class(false, chars("a^"))),
        ("[^^]", class(true, chars("^"))),
        ("[\\]\\[\\\\\\^]", class(false, chars("][\\^"))),
        ("[.*+?|(){}$]", class(false, chars(".*+?|(){}$"))),
        ("[\\t-\\r]", class(false, vec![range('\t', '\r')])),
        ("[\\x{41}-\\x5A]", class(false, vec![range('A', 'Z')])),
        (
            "[é-ü\u{1F600}]",
            class(false, vec![range('é', 'ü'), ClassMember::Char('\u{1F600}')]),
        ),
        (
            "[\\d\\W\\s-]",
            class(
                false,
                vec![
                    ClassMember::Shorthand(Digit),
                    ClassMember::Shorthand(NotWord),
                    ClassMember::Shorthand(Space),
                    ClassMember::Char('-'),
                ],
            ),
        ),
        // The six shorthands, each a class of itself.
        ("\\d", short(Digit)),
        ("\\D", short(NotDigit)),
        ("\\w", short(Word)),
        ("\\W", short(NotWord)),
        ("\\s", short(Space)),
        ("\\S", short(NotSpace)),
        // Anchors and word boundaries.
        ("^", assert(LineStart)),
        ("$", assert(LineEnd)),
        ("^a$", cat(vec![assert(LineStart), c('a'), assert(LineEnd)])),
        ("\\b", assert(WordBoundary)),
        ("\\B", assert(NotWordBoundary)),
        (
            "\\bcat\\B",
            cat(vec![
                assert(WordBoundary),
                c('c'),
                c('a'),
                c('t'),
                assert(NotWordBoundary),
            ]),
        ),
        // Alternation, in priority order, with empty alternatives.
        ("a|b", alt(vec![c('a'), c('b')])),
        ("a|b|c", alt(vec![c('a'), c('b'), c('c')])),
        (
            "ab|cd",
            alt(vec![cat(vec![c('a'), c('b')]), cat(vec![c('c'), c('d')])]),
        ),
        ("a|", alt(vec![c('a'), Syntax::Empty])),
        ("|a", alt(vec![Syntax::Empty, c('a')])),
        ("|", alt(vec![Syntax::Empty, Syntax::Empty])),
        // Groups, which only group.
        ("(a)", group(c('a'))),
        ("(?:a)", group(c('a'))),
        ("()", group(Syntax::Empty)),
        ("(?:)", group(Syntax::Empty)),
        ("((a))", group(group(c('a')))),
        (
            "(a|b)c",
            cat(vec![group(alt(vec![c('a'), c('b')])), c('c')]),
        ),
        ("(|)", group(alt(vec![Syntax::Empty, Syntax::Empty]))),
        // Greedy repetition.
        ("a*", rep(c('a'), 0, None, true)),
        ("a+", rep(c('a'), 1, None, true)),
        ("a?", rep(c('a'), 0, Some(1), true)),
        ("a{3}", rep(c('a'), 3, Some(3), true)),
        ("a{2,}", rep(c('a'), 2, None, true)),
        ("a{2,5}", rep(c('a'), 2, Some(5), true)),
        ("a{0}", rep(c('a'), 0, Some(0), true)),
        ("a{0,0}", rep(c('a'), 0, Some(0), true)),
        ("a{007}", rep(c('a'), 7, Some(7), true)),
        // Lazy repetition.
        ("a*?", rep(c('a'), 0, None, false)),
        ("a+?", rep(c('a'), 1, None, false)),
        ("a??", rep(c('a'), 0, Some(1), false)),
        ("a{3}?", rep(c('a'), 3, Some(3), false)),
        ("a{2,}?", rep(c('a'), 2, None, false)),
        ("a{2,5}?", rep(c('a'), 2, Some(5), false)),
        // A quantifier repeats the atom before it: a literal, an escape, `.`,
        // a class, a shorthand or a group.
        ("ab*", cat(vec![c('a'), rep(c('b'), 0, None, true)])),
        ("a|b*", alt(vec![c('a'), rep(c('b'), 0, None, true)])),
        ("\\.+", rep(c('.'), 1, None, true)),
        ("\\x41*", rep(c('A'), 0, None, true)),
        (".*", rep(Syntax::Any, 0, None, true)),
        ("[ab]+", rep(class(false, chars("ab")), 1, None, true)),
        ("\\d{4}", rep(short(Digit), 4, Some(4), true)),
        (
            "(ab)*",
            rep(group(cat(vec![c('a'), c('b')])), 0, None, true),
        ),
        ("a{2}?b", cat(vec![rep(c('a'), 2, Some(2), false), c('b')])),
        (
            "x(?:a|b)*?y",
            cat(vec![
                c('x'),
                rep(group(alt(vec![c('a'), c('b')])), 0, None, false),
                c('y'),
            ]),
        ),
        (
            "^(\\w+)@[a-z.]+$",
            cat(vec![
                assert(LineStart),
                group(rep(short(Word), 1, None, true)),
                c('@'),
                rep(
                    class(false, vec![range('a', 'z'), ClassMember::Char('.')]),
                    1,
                    None,
                    true,
                ),
                assert(LineEnd),
            ]),
        ),
    ];
    for (pattern, tree) in &table {
        assert_eq!(parses(pattern).syntax(), tree, "{pattern:?}");
    }
}

// ---- the errors --------------------------------------------------------------

/// **Every malformed pattern is a typed error at its offset**: an unclosed
/// group and an unclosed class, an unescaped metacharacter, a class that
/// holds what it cannot, a reversed range, a quantifier with nothing to
/// repeat, a reversed or too large count, an unknown escape and a code point
/// that names nothing, and a backreference, a look-around and every other
/// `(?` form refused by name — each at the byte the design's table says.
#[test]
fn malformed_patterns_are_errors_at_their_offset() {
    use PatternErrorKind::{
        Backreference, ClassSyntax, CodePoint, GroupSyntax, LookAround, NothingToRepeat,
        RepetitionTooLarge, ReversedRange, ReversedRepetition, TooDeep, TooLong, UnclosedClass,
        UnclosedGroup, Unescaped, UnknownEscape,
    };
    let long = "a".repeat(MAX_PATTERN_BYTES + 1);
    let deep = "(".repeat(MAX_PATTERN_NESTING + 1);
    let table: Vec<(&str, usize, PatternErrorKind)> = vec![
        (long.as_str(), MAX_PATTERN_BYTES, TooLong),
        (deep.as_str(), MAX_PATTERN_NESTING, TooDeep),
        // A group with no `)`: the innermost one the pattern ends in.
        ("(", 0, UnclosedGroup),
        ("(ab", 0, UnclosedGroup),
        ("(?:a", 0, UnclosedGroup),
        ("a(b(c)", 1, UnclosedGroup),
        ("(a(b", 2, UnclosedGroup),
        // A class with no `]`; a `]` first is a member.
        ("[", 0, UnclosedClass),
        ("[ab", 0, UnclosedClass),
        ("x[]", 1, UnclosedClass),
        ("[^]", 0, UnclosedClass),
        ("[a-", 0, UnclosedClass),
        ("[a\\]", 0, UnclosedClass),
        // A closer with nothing open, and a brace that begins no repetition.
        (")", 0, Unescaped),
        ("a)", 1, Unescaped),
        ("(a))", 3, Unescaped),
        ("]", 0, Unescaped),
        ("a]", 1, Unescaped),
        ("(a]", 2, Unescaped),
        ("}", 0, Unescaped),
        ("a{2}}", 4, Unescaped),
        ("{", 0, Unescaped),
        ("a{", 1, Unescaped),
        ("a{,3}", 1, Unescaped),
        ("a{x}", 1, Unescaped),
        ("a{ 3}", 1, Unescaped),
        ("a{3 }", 1, Unescaped),
        ("a{3", 1, Unescaped),
        ("a{3,", 1, Unescaped),
        ("a{3,4", 1, Unescaped),
        ("a{-1}", 1, Unescaped),
        ("{abc}", 0, Unescaped),
        // What a class cannot hold: an unescaped `[`, `\b` or `\B`, and a `-`
        // joining a shorthand or a range to a member.
        ("[a[]", 2, ClassSyntax),
        ("[[:alpha:]]", 1, ClassSyntax),
        ("[\\b]", 1, ClassSyntax),
        ("[a\\B]", 2, ClassSyntax),
        ("[\\d-z]", 3, ClassSyntax),
        ("[a-\\w]", 2, ClassSyntax),
        ("[\\s-\\S]", 3, ClassSyntax),
        ("[a-c-e]", 4, ClassSyntax),
        ("[a-[]", 3, ClassSyntax),
        // A range whose end is below its start, at its first character.
        ("[z-a]", 1, ReversedRange),
        ("x[b-a]", 2, ReversedRange),
        ("[\\x{7A}-a]", 1, ReversedRange),
        ("[a--]", 1, ReversedRange),
        // A quantifier with nothing to repeat: at the start of the pattern, a
        // group or an alternative, after an assertion, after a quantifier.
        ("*", 0, NothingToRepeat),
        ("+a", 0, NothingToRepeat),
        ("?", 0, NothingToRepeat),
        ("{2}", 0, NothingToRepeat),
        ("a|*b", 2, NothingToRepeat),
        ("|?", 1, NothingToRepeat),
        ("(*a)", 1, NothingToRepeat),
        ("(?:+)", 3, NothingToRepeat),
        ("^*", 1, NothingToRepeat),
        ("a$+", 2, NothingToRepeat),
        ("\\b?", 2, NothingToRepeat),
        ("\\B{2}", 2, NothingToRepeat),
        ("a**", 2, NothingToRepeat),
        ("a*+", 2, NothingToRepeat),
        ("a*??", 3, NothingToRepeat),
        ("a{2}{3}", 4, NothingToRepeat),
        // A brace whose maximum is below its minimum.
        ("a{3,2}", 1, ReversedRepetition),
        ("a{10,9}?", 1, ReversedRepetition),
        // A count above the cap, however it is written.
        ("a{1001}", 1, RepetitionTooLarge),
        ("a{1001,}", 1, RepetitionTooLarge),
        ("a{0,1001}", 1, RepetitionTooLarge),
        ("a{2000,5}", 1, RepetitionTooLarge),
        ("a{99999999999999999999}", 1, RepetitionTooLarge),
        // An escape the syntax does not name, a backslash ending the pattern
        // among them.
        ("\\", 0, UnknownEscape),
        ("a\\", 1, UnknownEscape),
        ("\\p{L}", 0, UnknownEscape),
        ("\\A", 0, UnknownEscape),
        ("\\z", 0, UnknownEscape),
        ("\\0", 0, UnknownEscape),
        ("\\a", 0, UnknownEscape),
        ("\\e", 0, UnknownEscape),
        ("\\X41", 0, UnknownEscape),
        ("\\u0041", 0, UnknownEscape),
        ("a\\é", 1, UnknownEscape),
        ("[\\q]", 1, UnknownEscape),
        ("[\\", 1, UnknownEscape),
        // A `\x` escape that names no Unicode scalar value.
        ("\\x", 0, CodePoint),
        ("\\x4", 0, CodePoint),
        ("\\xG1", 0, CodePoint),
        ("\\x{}", 0, CodePoint),
        ("\\x{41", 0, CodePoint),
        ("\\x{1234567}", 0, CodePoint),
        ("\\x{110000}", 0, CodePoint),
        ("\\x{D800}", 0, CodePoint),
        ("\\x{DFFF}", 0, CodePoint),
        ("a[\\x{G}]", 2, CodePoint),
        // Refused by name: backreferences and look-around.
        ("(a)\\1", 3, Backreference),
        ("\\9", 0, Backreference),
        ("\\k<a>", 0, Backreference),
        ("[\\1]", 1, Backreference),
        ("(?=a)", 0, LookAround),
        ("(?!a)", 0, LookAround),
        ("(?<=a)", 0, LookAround),
        ("(?<!a)", 0, LookAround),
        ("x(?=a)", 1, LookAround),
        // Every other `(?` form: inline flags, named groups, comments.
        ("(?", 0, GroupSyntax),
        ("x(?)", 1, GroupSyntax),
        ("(?i)a", 0, GroupSyntax),
        ("(?<n>a)", 0, GroupSyntax),
        ("(?P<n>a)", 0, GroupSyntax),
        ("(?<a)", 0, GroupSyntax),
        ("(?#c)", 0, GroupSyntax),
    ];
    for (pattern, offset, kind) in table {
        assert_eq!(
            SearchPattern::parse(pattern),
            Err(PatternError { offset, kind }),
            "{pattern:?}"
        );
    }

    // An error names its kind and its offset.
    let error = SearchPattern::parse("(a(b").expect_err("unclosed");
    assert_eq!(error.to_string(), "a group with no `)` at byte 2");
    let error = SearchPattern::parse("x(?<=a)").expect_err("look-around");
    assert_eq!(
        error.to_string(),
        "a look-around group, which the syntax refuses at byte 1"
    );
}

// ---- the caps ----------------------------------------------------------------

/// **`MAX_PATTERN_BYTES` fires**, by its own refusal: a pattern of the cap's
/// length parses, one byte more is `TooLong` at the cap — counted in bytes,
/// not characters — and the length is checked before a byte is read, so a
/// pattern malformed at its first byte is refused for its length.
#[test]
fn a_pattern_past_the_length_cap_is_refused() {
    let at_cap = "a".repeat(MAX_PATTERN_BYTES);
    match parses(&at_cap).syntax() {
        Syntax::Concat(items) => assert_eq!(items.len(), MAX_PATTERN_BYTES),
        other => panic!("{other:?}"),
    }
    let too_long = Err(PatternError {
        offset: MAX_PATTERN_BYTES,
        kind: PatternErrorKind::TooLong,
    });
    assert_eq!(
        SearchPattern::parse(&"a".repeat(MAX_PATTERN_BYTES + 1)),
        too_long
    );
    assert_eq!(
        SearchPattern::parse(&")".repeat(MAX_PATTERN_BYTES + 1)),
        too_long
    );
    // Two bytes a character: half the cap in characters is the cap in bytes.
    parses(&"é".repeat(MAX_PATTERN_BYTES / 2));
    assert_eq!(
        SearchPattern::parse(&"é".repeat(MAX_PATTERN_BYTES / 2 + 1)),
        too_long
    );
}

/// **`MAX_PATTERN_NESTING` fires**, by its own refusal, on a thread whose
/// stack is 64 KiB: a pattern of nothing but `(` is refused at the group the
/// cap does not admit, and so are well-formed groups one past the cap, `(`
/// or `(?:`; and at the cap the deepest tree the syntax builds — each level a
/// repetition of a group of an alternation whose second alternative is a
/// concatenation ending in the next level — parses, is walked and is dropped
/// on that stack.
#[test]
fn nesting_past_the_cap_is_refused_on_a_64_kib_stack() {
    let run = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(|| {
            let too_deep = |offset| {
                Err(PatternError {
                    offset,
                    kind: PatternErrorKind::TooDeep,
                })
            };
            let opened = "(".repeat(MAX_PATTERN_BYTES);
            assert_eq!(SearchPattern::parse(&opened), too_deep(MAX_PATTERN_NESTING));
            let past = MAX_PATTERN_NESTING + 1;
            let groups = format!("{}a{}", "(".repeat(past), ")".repeat(past));
            assert_eq!(SearchPattern::parse(&groups), too_deep(MAX_PATTERN_NESTING));
            let plain = format!("{}a{}", "(?:".repeat(past), ")".repeat(past));
            assert_eq!(
                SearchPattern::parse(&plain),
                too_deep(3 * MAX_PATTERN_NESTING)
            );

            let mut pattern = String::from("z");
            for _ in 0..MAX_PATTERN_NESTING {
                pattern = format!("(x|y{pattern})*");
            }
            let parsed = parses(&pattern);
            assert_eq!(depth(parsed.syntax()), 4 * MAX_PATTERN_NESTING + 1);
            drop(parsed);
        })
        .expect("a thread with a 64 KiB stack starts");
    assert!(
        run.join().is_ok(),
        "the parser overflowed or failed on a 64 KiB stack"
    );
}

/// **`MAX_PATTERN_REPETITION` fires**, by its own refusal: every brace at the
/// cap parses to its counts, and every brace with a count one past it, or a
/// count past any integer, is `RepetitionTooLarge` at its `{`.
#[test]
fn a_count_past_the_repetition_cap_is_refused() {
    let cap = MAX_PATTERN_REPETITION;
    for (pattern, min, max, greedy) in [
        (format!("a{{{cap}}}"), cap, Some(cap), true),
        (format!("a{{{cap},}}"), cap, None, true),
        (format!("a{{0,{cap}}}"), 0, Some(cap), true),
        (format!("a{{{cap},{cap}}}?"), cap, Some(cap), false),
    ] {
        assert_eq!(
            parses(&pattern).syntax(),
            &rep(c('a'), min, max, greedy),
            "{pattern}"
        );
    }
    let past = cap + 1;
    for pattern in [
        format!("a{{{past}}}"),
        format!("a{{{past},}}"),
        format!("a{{0,{past}}}"),
        format!("a{{{past},{past}}}"),
        format!("a{{{}}}", u64::MAX),
        format!("a{{1{}}}", "0".repeat(100)),
    ] {
        assert_eq!(
            SearchPattern::parse(&pattern),
            Err(PatternError {
                offset: 1,
                kind: PatternErrorKind::RepetitionTooLarge,
            }),
            "{pattern}"
        );
    }
}

// ---- properties --------------------------------------------------------------

/// Characters a malformed pattern is made of, weighted toward the syntax.
const ALPHABET: &[char] = &[
    '\\', '.', '[', ']', '(', ')', '{', '}', '*', '+', '?', '|', '^', '$', '-', ',', ':', '=', '!',
    '<', 'a', 'b', 'x', 'd', 'D', 'w', 'k', 'p', '0', '1', '9', 'F', 'é', ' ',
];

/// A needle with every ASCII punctuation character escaped: what a caller
/// writes to search for text literally.
fn literal(needle: &str) -> String {
    let mut pattern = String::new();
    for ch in needle.chars() {
        if ch.is_ascii_punctuation() {
            pattern.push('\\');
        }
        pattern.push(ch);
    }
    pattern
}

proptest! {
    /// **No text panics the parser**, and every answer is well formed: an
    /// error's offset is a character boundary inside the pattern (the
    /// length's own refusal names the cap), and a tree is no deeper than the
    /// nesting cap allows.
    #[test]
    fn arbitrary_text_never_panics(
        pattern in prop_oneof![
            any::<String>(),
            proptest::collection::vec(proptest::sample::select(ALPHABET), 0..96)
                .prop_map(|chars| chars.into_iter().collect::<String>()),
        ]
    ) {
        match SearchPattern::parse(&pattern) {
            Err(error) if error.kind == PatternErrorKind::TooLong => {
                prop_assert!(pattern.len() > MAX_PATTERN_BYTES);
                prop_assert_eq!(error.offset, MAX_PATTERN_BYTES);
            }
            Err(error) => {
                prop_assert!(error.offset < pattern.len(), "{}", error);
                prop_assert!(pattern.is_char_boundary(error.offset), "{}", error);
            }
            Ok(parsed) => {
                prop_assert!(depth(parsed.syntax()) <= 4 * (MAX_PATTERN_NESTING + 1) + 1);
            }
        }
    }

    /// **A needle with its punctuation escaped is its characters**, in
    /// order: every metacharacter is ASCII punctuation, so escaping all of it
    /// leaves nothing but literals.
    #[test]
    fn a_needle_with_its_punctuation_escaped_reads_as_its_characters(
        needle in any::<String>()
    ) {
        let pattern = literal(&needle);
        prop_assume!(pattern.len() <= MAX_PATTERN_BYTES);
        let mut items: Vec<Syntax> = needle.chars().map(Syntax::Char).collect();
        let expected = match items.len() {
            0 => Syntax::Empty,
            1 => items.remove(0),
            _ => Syntax::Concat(items),
        };
        let parsed = SearchPattern::parse(&pattern);
        prop_assert!(parsed.is_ok(), "{:?}", parsed);
        if let Ok(parsed) = parsed {
            prop_assert_eq!(parsed.syntax(), &expected);
        }
    }
}
