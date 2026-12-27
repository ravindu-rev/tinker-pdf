//! Search patterns: the documented linear-time subset of regular expressions
//! H-17 settled (ruling 23), read into a syntax tree and compiled into an
//! automaton matched in one pass over a line.
//!
//! The design is `docs/design/regex-search.md`. A pattern is a `&str`, so it
//! is Unicode by construction, and every offset an error carries is a byte
//! offset into it. [`SearchPattern::parse`] checks the pattern's length before
//! a byte of it is read, then reads it once, left to right, keeping its open
//! groups on an explicit stack — so no pattern, however nested, recurses the
//! parser — into a [`Syntax`] tree, or says at which byte it is malformed; and
//! compiles the tree into a program of at most [`MAX_PATTERN_STATES`] states,
//! which [`SearchPattern::matches`] runs over a line.
//!
//! # The syntax
//!
//! | Construct | Written | Read as |
//! | --- | --- | --- |
//! | A literal | any character but `\ . [ ] ( ) { } * + ? \| ^ $` | [`Syntax::Char`] |
//! | An escaped character | `\` and any ASCII punctuation character | [`Syntax::Char`], that character |
//! | A control escape | `\t` `\n` `\v` `\f` `\r` | [`Syntax::Char`], U+0009 to U+000D in that order |
//! | A code point | `\xHH`, two hex digits; `\x{H…}`, one to six | [`Syntax::Char`], the Unicode scalar value it names |
//! | Any character | `.` | [`Syntax::Any`] |
//! | A class | `[…]`; `[^…]` | [`Syntax::Class`], its members as written |
//! | A shorthand | `\d` `\w` `\s`; `\D` `\W` `\S` | [`Syntax::Class`] of the one [`Shorthand`] |
//! | A line anchor | `^`; `$` | [`Syntax::Assert`] |
//! | A word boundary | `\b`; `\B` | [`Syntax::Assert`] |
//! | Alternation | `x\|y` | [`Syntax::Alternate`], in priority order |
//! | A group | `(x)`, `(?:x)` | [`Syntax::Group`] |
//! | Greedy repetition | `x*` `x+` `x?` `x{n}` `x{n,}` `x{n,m}` | [`Syntax::Repeat`], `greedy` |
//! | Lazy repetition | each of those followed by `?` | [`Syntax::Repeat`], not `greedy` |
//!
//! The rules the table leaves:
//!
//! - **Metacharacters.** The fourteen in the first row are each syntax where
//!   they stand or an error: a `)`, `]` or `}` with nothing open is an error,
//!   and so is a `{` that begins no repetition. Each is written as a literal
//!   escaped.
//! - **Escapes.** A backslash before ASCII punctuation is that character.
//!   Before anything else it is one of the table's escapes or an error: `\1`
//!   to `\9` and `\k` are refused as backreferences by name, and every other
//!   escape the table does not name (`\p`, `\A`, `\0`, `\é`, a backslash that
//!   ends the pattern) is refused as unknown.
//! - **Classes.** A member is a character — a literal, an escaped character,
//!   a control escape or a code point — a range of two characters joined by
//!   `-`, or a shorthand. Inside a class only `\`, `]`, `[`, `-` and a leading
//!   `^` are special. A `]` first, after the `^` of a negated class if there
//!   is one, is a member, so `[]]` is a class and `[]` an unclosed one. A `-`
//!   first, last or escaped is a member; between two members it joins them
//!   into a range, and is an error when either is a shorthand or a range. An
//!   unescaped `[`, and `\b` or `\B`, are errors inside a class, and so is a
//!   range whose end is below its start.
//! - **Repetition.** A quantifier follows an atom: a literal, `.`, a class or
//!   a group. At the start of the pattern, of a group or of an alternative,
//!   after an assertion, or after another quantifier — the `?` that makes one
//!   lazy aside — it has nothing to repeat and is an error. A count is
//!   decimal, with no space, at most [`MAX_PATTERN_REPETITION`], and `n` at
//!   most `m`; `x{,m}` begins no repetition.
//! - **Groups.** `(` and `(?:` open a group, which only groups. `(?=`, `(?!`,
//!   `(?<=` and `(?<!` are refused as look-around by name, and every other
//!   `(?` form, inline flags and named groups among them, is refused.
//!
//! # The tree
//!
//! An empty pattern, alternative or group is [`Syntax::Empty`]; an
//! alternative of one item is that item, and of several a
//! [`Syntax::Concat`]; a pattern or group of one alternative is that
//! alternative, and of several a [`Syntax::Alternate`]. A group stays a
//! [`Syntax::Group`] node, so the tree says where the pattern's parentheses
//! stand. The nesting cap bounds the tree's depth — a group adds at most four
//! levels, a repetition, the group, its alternation and an alternative's
//! concatenation — so a walk that recurses over it stays as shallow as the
//! cap.
//!
//! # Matching
//!
//! [`SearchPattern::matches`] finds a pattern's hits in one line of text, read
//! as written — case and accents significant — by simulating its program in
//! lockstep over the line's characters: every hit in one pass, each state
//! entered at most once at each position whatever the pattern, `(a*)*b` over
//! a line of `a`s included.
//!
//! - **Leftmost-first.** A search takes the match that starts leftmost in the
//!   line, and of the matches starting there the one a backtracking reading
//!   reaches first: alternatives left to right, a greedy quantifier's most
//!   repetitions first and a lazy one's fewest. One rule a backtracking
//!   reading lacks: an iteration of a repetition past the ones its count
//!   requires that consumes nothing fails rather than repeating, so `(a*)*`
//!   and `(a|)*` end, and `(|a)*` over `a` takes the `a`, since the empty
//!   alternative's iteration fails.
//! - **Hits.** A line's hits are its leftmost-first match, then the one from
//!   where that ends, and so on: never overlapping, in order, each a byte
//!   range of the line. A match that covers no character is no hit, and the
//!   next search starts one character past it, so a pattern that matches only
//!   the empty string (an empty pattern, `a*?`, `\b`) finds nothing, and one
//!   whose preferred match at a position is empty (`|a`) finds nothing there.
//! - **A line at a time.** `^` holds at the start of the line's text and `$`
//!   at its end. `\b` holds at the line's UAX #29 word boundaries, the ones
//!   [`crate::words::word_boundaries`] returns, and `\B` at every other
//!   position: so `\b` holds at both ends of a non-empty line and between two
//!   punctuation marks, and not inside `can't` or `3.14`.
//! - **The classes.** `\d` is `General_Category` `Nd`, `\s` is `White_Space`,
//!   and `\w` is UTS #18 Annex C's word class — `Alphabetic`,
//!   `General_Category` `Mn`, `Mc`, `Me`, `Nd` and `Pc`, and `Join_Control` —
//!   each compiled by the crate's `build.rs` from the vendored Unicode 17.0.0
//!   tree, never from the toolchain's `char` methods; `\D`, `\W` and `\S` are
//!   their complements. A bracket class matches a character one of its members
//!   names, `[^…]` one none of them names, and `.` any character.
//!
//! # The program
//!
//! The tree compiles into a Thompson automaton: a state for each literal,
//! class, `.` and assertion, a split for each alternation and each
//! quantifier's choice, its first way the greedy or the lazy preference, and
//! one match state. A counted repetition is written out: `x{n,m}` as `n`
//! copies of `x` and `m − n` nested optional ones, and `x{n,}` as `n` copies
//! and a loop — so `x+` is `x` and `x*`, and `x*` a loop alone. An optional
//! iteration — an optional copy, or a loop's — of an `x` that can match
//! without consuming (`(a?){0,3}`, `(a*)*`) is entered by a second way: the
//! states of `x` it passes before it reads, written again, from which a way
//! out of `x` goes to a failure state and a way into a state that reads goes
//! on in `x` as written. So an iteration that consumes nothing fails, as the
//! rule above says, and which way an iteration went in by is written into the
//! state a thread is in, at every depth the repetitions nest.
//! [`SearchPattern::states`] is the program's size, at most
//! [`MAX_PATTERN_STATES`], and a pattern past it is refused whole.
//!
//! # Four programs, one a fold
//!
//! A page search ([`crate::TextPage::search_pattern`]) reads a page's text in
//! the fold its options name — lower-cased unless case is significant, its
//! diacritics removed unless they are — so [`SearchPattern::parse`] compiles
//! the tree once for each of the four folds, each character the pattern names
//! taken to its **image** there: the character lower-cased on its own
//! (`char::to_lowercase`), then its diacritics removed as
//! [`crate::fold_diacritics`] removes them. A literal matches its image — one
//! character, several in a row, or none. A class matches one character that is
//! a member's image of one character, or the several characters a member's
//! longer image is, the longer image first; `[^…]`, `\D`, `\W` and `\S`
//! match one character that is no member's image of one character, so the
//! complement is taken after folding and a longer image takes no part in it.
//! An image is computed from the lists of what each fold changes, never by
//! walking a range's characters. A class with longer images reads the rest of
//! one in states of its own, one for each further character of its longest:
//! each looks back at the characters the image has read, which are the line's
//! last ones. [`SearchPattern::states`] is the largest of the four programs,
//! so whether a pattern parses never depends on the options it is searched
//! with; [`SearchPattern::matches`] runs the first, which folds nothing.
//!
//! The simulation keeps, at each position, the threads waiting to read the
//! next character, in priority order, and enters each state at most once
//! there, whichever thread reaches it first: a thread that comes to a state
//! entered there already is dropped, since the state is the whole of how a
//! thread goes on and the one that entered it is above it. Every hit of the
//! line is found in the same pass: when a search records a match, the search
//! that would follow it starts at once, its threads below every thread of the
//! search before it, and a match the earlier search later replaces discards
//! it for one started anew — so a line is read once, and the hits are those
//! searches run one after another would find (`x*y|x` over `n` `x`s is `n`
//! hits, not `n²/2` characters read). The one place a dropped thread would
//! have done otherwise is where a match ends: a state the earlier search
//! entered there, from which the match state is reached without reading,
//! leads the search that begins there to an empty match of its own, so that
//! search's start, coming to such a state, records that match rather than
//! being dropped. [`SearchPattern::matches_counted`] counts every state entered as
//! `Stats::pattern_states_entered`: at most [`SearchPattern::states`] times
//! one more than the line's length in characters.
//!
//! # Errors
//!
//! | Kind | Raised for | Offset |
//! | --- | --- | --- |
//! | [`PatternErrorKind::TooLong`] | a pattern of more than [`MAX_PATTERN_BYTES`] bytes | [`MAX_PATTERN_BYTES`] |
//! | [`PatternErrorKind::TooDeep`] | a group opened inside [`MAX_PATTERN_NESTING`] open groups | its `(` |
//! | [`PatternErrorKind::UnclosedGroup`] | a `(` with no `)`: the innermost group open where the pattern ends | the `(` |
//! | [`PatternErrorKind::UnclosedClass`] | a `[` with no `]` | the `[` |
//! | [`PatternErrorKind::Unescaped`] | a `)`, `]` or `}` with nothing open, or a `{` that begins no repetition | the character |
//! | [`PatternErrorKind::ClassSyntax`] | an unescaped `[`, a `\b` or `\B`, or a `-` joining a shorthand or a range, inside a class | the `[`, the `\` or the `-` |
//! | [`PatternErrorKind::ReversedRange`] | a range whose end is below its start | the range's first character |
//! | [`PatternErrorKind::NothingToRepeat`] | a quantifier with no atom before it | the quantifier |
//! | [`PatternErrorKind::ReversedRepetition`] | `x{n,m}` with `m` below `n` | the `{` |
//! | [`PatternErrorKind::RepetitionTooLarge`] | a count above [`MAX_PATTERN_REPETITION`] | the `{` |
//! | [`PatternErrorKind::UnknownEscape`] | an escape the syntax does not name | the `\` |
//! | [`PatternErrorKind::CodePoint`] | a `\x` escape that names no Unicode scalar value | the `\` |
//! | [`PatternErrorKind::Backreference`] | `\1` to `\9`, or `\k` | the `\` |
//! | [`PatternErrorKind::LookAround`] | `(?=`, `(?!`, `(?<=` or `(?<!` | the `(` |
//! | [`PatternErrorKind::GroupSyntax`] | any other `(?` form but `(?:` | the `(` |
//! | [`PatternErrorKind::ProgramTooLarge`] | a pattern one of whose four programs would pass [`MAX_PATTERN_STATES`] | 0, the pattern as a whole |
//!
//! The pattern is read left to right and the first malformed construct met is
//! the error, so `(a]` is the `]` and not the unclosed group. A look-around or
//! a group form the syntax refuses is named as such before the nesting cap is
//! asked about it. No input panics: every refusal is a [`PatternError`], and
//! none is a truncated pattern. A pattern is compiled only once it has been
//! read whole, so `ProgramTooLarge` is never the answer for a malformed one.

mod compile;
mod fold;
mod parse;
mod vm;

use core::fmt;
use core::ops::Range;

use tinker_pdf_cos::Stats;

use crate::search::Fold;
use crate::words::word_boundaries;

/// The most bytes a pattern may hold, checked before a byte of it is parsed:
/// a few hundred words in an alternation fit.
///
/// A bound on input: everything the parser builds is at most a constant times
/// the pattern, so this bounds the tree too. Past it the pattern is refused
/// with [`PatternErrorKind::TooLong`].
///
/// | | Bytes |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 4 096 |
/// | Any other fixture here: `tests/regex_syntax.rs`'s patterns | under 512 |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 0 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **4 096** |
///
/// The three zeros are facts about what those paths do: none of them parses
/// a pattern, which only a caller hands the engine.
///
/// ```
/// use tinker_pdf_content::{PatternErrorKind, SearchPattern, MAX_PATTERN_BYTES};
///
/// let why = |len: usize| SearchPattern::parse(&"a".repeat(len)).err().map(|error| error.kind);
/// assert_eq!(why(MAX_PATTERN_BYTES), None);
/// assert_eq!(why(MAX_PATTERN_BYTES + 1), Some(PatternErrorKind::TooLong));
/// ```
pub const MAX_PATTERN_BYTES: usize = 4_096;

/// The most groups a pattern may hold open at once, and with them the depth of
/// every walk of its tree: a group opened inside this many open groups is
/// refused with [`PatternErrorKind::TooDeep`].
///
/// A bound on depth: the parser keeps its open groups on an explicit stack,
/// so it is the tree's walks — compiling it, dropping it — that this keeps
/// shallow.
///
/// | | Groups open at once |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 64 |
/// | Any other fixture here: `tests/regex_syntax.rs`'s patterns | under 4 |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 0 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **64** |
///
/// ```
/// use tinker_pdf_content::{PatternErrorKind, SearchPattern, MAX_PATTERN_NESTING};
///
/// let nested = |deep: usize| format!("{}a{}", "(".repeat(deep), ")".repeat(deep));
/// let why = |deep: usize| SearchPattern::parse(&nested(deep)).err().map(|error| error.kind);
/// assert_eq!(why(MAX_PATTERN_NESTING), None);
/// assert_eq!(why(MAX_PATTERN_NESTING + 1), Some(PatternErrorKind::TooDeep));
/// ```
pub const MAX_PATTERN_NESTING: usize = 64;

/// The largest count a brace may state, `x{n}`, `x{n,}` or `x{n,m}`: a count
/// above it is refused with [`PatternErrorKind::RepetitionTooLarge`].
///
/// A bound on what a pattern asks to be written out: a counted repetition is
/// compiled as its copies, so the count multiplies the program.
///
/// | | Count |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 1 000 |
/// | Any other fixture here: `tests/regex_syntax.rs`'s patterns | under 8 |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 0 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **1 000** |
///
/// ```
/// use tinker_pdf_content::{PatternErrorKind, SearchPattern, MAX_PATTERN_REPETITION};
///
/// let why = |count: u32| SearchPattern::parse(&format!("a{{{count}}}")).err().map(|e| e.kind);
/// assert_eq!(why(MAX_PATTERN_REPETITION), None);
/// assert_eq!(why(MAX_PATTERN_REPETITION + 1), Some(PatternErrorKind::RepetitionTooLarge));
/// ```
pub const MAX_PATTERN_REPETITION: u32 = 1_000;

/// The most states any of a pattern's four programs may hold, and with it a
/// line's work: at most this many states entered at each position of a line.
/// A pattern one of whose programs would pass it is refused with
/// [`PatternErrorKind::ProgramTooLarge`].
///
/// A bound on what a pattern compiles to: counted repetitions nest, so a
/// pattern of a few bytes asks for a program of any size, and the compiler
/// counts the states as it writes them and stops at the cap, so a refusal
/// costs at most the cap.
///
/// | | States |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 8 192 |
/// | Any other fixture here: the other patterns of `tests/regex_syntax.rs` and `tests/regex_match.rs` | at most 4 097 |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 0 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **8 192** |
///
/// The three zeros are facts about what those paths do: none of them compiles
/// a pattern, which only a caller hands the engine.
///
/// ```
/// use tinker_pdf_content::{PatternErrorKind, SearchPattern, MAX_PATTERN_STATES};
///
/// assert!(SearchPattern::parse("(a{100}){10}")?.states() <= MAX_PATTERN_STATES);
/// // Fifteen bytes that ask for a million states.
/// let refused = SearchPattern::parse("(a{1000}){1000}").err().map(|error| error.kind);
/// assert_eq!(refused, Some(PatternErrorKind::ProgramTooLarge));
/// # Ok::<(), tinker_pdf_content::PatternError>(())
/// ```
pub const MAX_PATTERN_STATES: usize = 8_192;

/// A parsed pattern: its syntax tree, and the four programs it compiles to,
/// one for each way a page search folds a page's text.
///
/// Immutable, `Send` and `Sync`: parsed once, it is read from as many threads
/// as read it, and each match allocates its own threads, sized by the
/// program.
///
/// ```
/// use tinker_pdf_content::SearchPattern;
///
/// let amount = SearchPattern::parse(r"\d+\.\d{2}")?;
/// let line = "Paper 4.20, ink 18.00";
/// let found: Vec<&str> = amount.matches(line).into_iter().map(|at| &line[at]).collect();
/// assert_eq!(found, ["4.20", "18.00"]);
/// # Ok::<(), tinker_pdf_content::PatternError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchPattern {
    syntax: Syntax,
    /// The program for each fold, at the fold's index: case and accents
    /// significant first, the one [`SearchPattern::matches`] runs.
    programs: [compile::Program; 4],
}

/// What [`SearchPattern::search_folded`] found in one line of a page's
/// folded text, and what it did.
pub(crate) struct LineHits {
    /// The hits, as byte ranges of the line's folded text, in order.
    pub(crate) hits: Vec<Range<usize>>,
    /// The states the simulation entered.
    pub(crate) entered: u64,
    /// The word boundaries the simulation's cursor moved past.
    pub(crate) steps: u64,
}

impl SearchPattern {
    /// Reads `pattern` in the syntax the module documentation names and
    /// compiles it, once for each of the four ways a page search folds a
    /// page's text (`docs/design/regex-search.md`, "Folding a pattern").
    ///
    /// # Errors
    ///
    /// A [`PatternError`] naming the first malformed construct and the byte
    /// it starts at, or a cap the pattern passes — the state cap by the
    /// largest of its four programs, so whether a pattern parses never
    /// depends on the options it is searched with.
    pub fn parse(pattern: &str) -> Result<SearchPattern, PatternError> {
        let syntax = parse::parse(pattern)?;
        let compiled = |fold: Fold| {
            compile::compile(&syntax, fold).ok_or(PatternError {
                offset: 0,
                kind: PatternErrorKind::ProgramTooLarge,
            })
        };
        let programs = [
            compiled(Fold::Exact)?,
            compiled(Fold::Lower)?,
            compiled(Fold::Unaccented)?,
            compiled(Fold::LowerUnaccented)?,
        ];
        Ok(SearchPattern { syntax, programs })
    }

    /// The pattern's syntax tree.
    ///
    /// ```
    /// use tinker_pdf_content::{SearchPattern, Syntax};
    ///
    /// // An escaped mark is the mark, and one that is not is any character.
    /// assert_eq!(SearchPattern::parse(r"\.")?.syntax(), &Syntax::Char('.'));
    /// assert_eq!(SearchPattern::parse(".")?.syntax(), &Syntax::Any);
    /// # Ok::<(), tinker_pdf_content::PatternError>(())
    /// ```
    #[must_use]
    pub fn syntax(&self) -> &Syntax {
        &self.syntax
    }

    /// The number of states the largest of the pattern's four programs
    /// holds, its match state among them: at most [`MAX_PATTERN_STATES`].
    #[must_use]
    pub fn states(&self) -> usize {
        self.programs
            .iter()
            .map(compile::Program::len)
            .max()
            .unwrap_or(0)
    }

    /// The program compiled for `fold`.
    fn program(&self, fold: Fold) -> &compile::Program {
        // `index` is below four, the array's length, for every fold.
        &self.programs[fold.index()]
    }

    /// The hits of the pattern in `line`, read as written — case and accents
    /// significant — as byte ranges of it, in order and never overlapping:
    /// the leftmost-first match, then the one from where it ends, and so on,
    /// a match that covers no character being no hit (the module
    /// documentation, "Matching").
    #[must_use]
    pub fn matches(&self, line: &str) -> Vec<Range<usize>> {
        self.matches_counted(line).0
    }

    /// [`SearchPattern::matches`], with a count of what the match did: its
    /// hits are `matches`' for the same line, and its [`Stats`] counts
    /// `pattern_states_entered`, every state the simulation entered — at most
    /// [`SearchPattern::states`] times one more than the line's length in
    /// characters.
    ///
    /// ```
    /// use tinker_pdf_content::SearchPattern;
    ///
    /// // A pattern a backtracking reader takes twice as long over for each letter more.
    /// let nested = SearchPattern::parse("(a*)*b")?;
    /// let line = "a".repeat(1_000);
    /// let (hits, stats) = nested.matches_counted(&line);
    /// assert!(hits.is_empty());
    /// assert!(stats.pattern_states_entered <= (nested.states() * (line.len() + 1)) as u64);
    /// # Ok::<(), tinker_pdf_content::PatternError>(())
    /// ```
    #[must_use]
    pub fn matches_counted(&self, line: &str) -> (Vec<Range<usize>>, Stats) {
        let program = self.program(Fold::Exact);
        let boundaries = if program.reads_boundaries {
            word_boundaries(line)
        } else {
            Vec::new()
        };
        let outcome = vm::run(program, line, &boundaries, false);
        let mut stats = Stats::default();
        stats.pattern_states_entered = outcome.entered;
        (outcome.hits, stats)
    }

    /// Whether the program for `fold` reads a line's word boundaries.
    pub(crate) fn reads_boundaries(&self, fold: Fold) -> bool {
        self.program(fold).reads_boundaries
    }

    /// The hits of the pattern's program for `fold` in `text`, one line of a
    /// page's text in that fold, whose word boundaries are `boundaries` —
    /// empty where neither the program nor `whole_word` reads them — each
    /// beginning and ending on one of them where `whole_word`.
    pub(crate) fn search_folded(
        &self,
        fold: Fold,
        text: &str,
        boundaries: &[usize],
        whole_word: bool,
    ) -> LineHits {
        let outcome = vm::run(self.program(fold), text, boundaries, whole_word);
        LineHits {
            hits: outcome.hits,
            entered: outcome.entered,
            steps: outcome.steps,
        }
    }
}

/// A pattern's syntax tree: nine kinds of node.
///
/// ```
/// use tinker_pdf_content::{SearchPattern, Syntax};
///
/// let pattern = SearchPattern::parse("a|b+")?;
/// let Syntax::Alternate(either) = pattern.syntax() else { panic!("two alternatives") };
/// assert_eq!(either[0], Syntax::Char('a'));
/// assert!(matches!(either[1], Syntax::Repeat { min: 1, max: None, greedy: true, .. }));
/// # Ok::<(), tinker_pdf_content::PatternError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Syntax {
    /// An empty pattern, alternative or group.
    Empty,
    /// A literal, written or escaped.
    Char(char),
    /// `.`: any one character.
    Any,
    /// A class, `[…]` or `[^…]`, or one of the six shorthands written outside
    /// brackets, which is a class of that one shorthand.
    Class {
        /// Whether the class is written `[^…]`.
        negated: bool,
        /// Its members, as written and in order.
        members: Vec<ClassMember>,
    },
    /// `^`, `$`, `\b` or `\B`.
    Assert(Assertion),
    /// Items one after another, two or more.
    Concat(Vec<Syntax>),
    /// Alternatives, two or more, in priority order: the first is preferred.
    Alternate(Vec<Syntax>),
    /// `*`, `+`, `?` or a brace, and the item it repeats.
    Repeat {
        /// What is repeated.
        inner: Box<Syntax>,
        /// The fewest repetitions.
        min: u32,
        /// The most, or `None` where the count is unbounded.
        max: Option<u32>,
        /// `true` where the most repetitions are preferred, `false` for a
        /// quantifier made lazy by a trailing `?`.
        greedy: bool,
    },
    /// `(…)` or `(?:…)`: a group, which only groups — nothing is captured.
    Group(Box<Syntax>),
}

/// One member of a class.
///
/// ```
/// use tinker_pdf_content::{ClassMember, SearchPattern, Shorthand, Syntax};
///
/// let pattern = SearchPattern::parse(r"[a-f\d_]")?;
/// let Syntax::Class { members, negated: false } = pattern.syntax() else { panic!("a class") };
/// assert_eq!(members[0], ClassMember::Range('a', 'f'));
/// assert_eq!(members[1], ClassMember::Shorthand(Shorthand::Digit));
/// assert_eq!(members[2], ClassMember::Char('_'));
/// # Ok::<(), tinker_pdf_content::PatternError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassMember {
    /// A character: a literal, an escaped character, a control escape or a
    /// code point.
    Char(char),
    /// Every character from the first to the second, both included; the
    /// second is never below the first.
    Range(char, char),
    /// A shorthand, as written.
    Shorthand(Shorthand),
}

/// The six shorthand classes, as written: each a table compiled from the
/// vendored UCD (`docs/design/regex-search.md`, "The classes").
///
/// ```
/// use tinker_pdf_content::{ClassMember, SearchPattern, Shorthand, Syntax};
///
/// // Outside brackets one is a class of itself alone.
/// let space = SearchPattern::parse(r"\s")?;
/// let members = vec![ClassMember::Shorthand(Shorthand::Space)];
/// assert_eq!(space.syntax(), &Syntax::Class { negated: false, members });
/// // It is every white space there is, a no-break space among it.
/// assert_eq!(space.matches("a\u{a0}b"), [1..3]);
/// # Ok::<(), tinker_pdf_content::PatternError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shorthand {
    /// `\d`: General_Category `Nd`.
    Digit,
    /// `\D`: a character `\d` does not match.
    NotDigit,
    /// `\w`: UTS #18 Annex C's word class.
    Word,
    /// `\W`: a character `\w` does not match.
    NotWord,
    /// `\s`: `White_Space`.
    Space,
    /// `\S`: a character `\s` does not match.
    NotSpace,
}

/// The four zero-width assertions.
///
/// ```
/// use tinker_pdf_content::{Assertion, SearchPattern, Syntax};
///
/// // A number that a line begins with.
/// let numbered = SearchPattern::parse(r"^\d+")?;
/// let Syntax::Concat(parts) = numbered.syntax() else { panic!("two parts") };
/// assert_eq!(parts[0], Syntax::Assert(Assertion::LineStart));
/// assert_eq!(numbered.matches("12 of 30"), [0..2]);
/// # Ok::<(), tinker_pdf_content::PatternError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Assertion {
    /// `^`: the start of a line's text.
    LineStart,
    /// `$`: the end of a line's text.
    LineEnd,
    /// `\b`: a UAX #29 word boundary.
    WordBoundary,
    /// `\B`: any position that is not a UAX #29 word boundary.
    NotWordBoundary,
}

/// Why a pattern is refused, and where.
///
/// ```
/// use tinker_pdf_content::{PatternError, PatternErrorKind, SearchPattern};
///
/// // The group that is never closed begins at the fourth byte.
/// let refused = SearchPattern::parse("ab (c|d");
/// assert_eq!(refused, Err(PatternError { offset: 3, kind: PatternErrorKind::UnclosedGroup }));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatternError {
    /// The byte of the pattern the refused construct starts at; the table in
    /// the module documentation says which byte each kind names.
    pub offset: usize,
    /// What is wrong there.
    pub kind: PatternErrorKind,
}

/// What [`PatternError`] refuses.
///
/// ```
/// use tinker_pdf_content::{PatternErrorKind, SearchPattern};
///
/// let why = |pattern: &str| SearchPattern::parse(pattern).err().map(|error| error.kind);
/// // What no automaton finds in time linear in the text is refused by its name.
/// assert_eq!(why("(?=a)"), Some(PatternErrorKind::LookAround));
/// assert_eq!(why(r"(a)\1"), Some(PatternErrorKind::Backreference));
/// assert_eq!(why("*a"), Some(PatternErrorKind::NothingToRepeat));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PatternErrorKind {
    /// The pattern is longer than [`MAX_PATTERN_BYTES`].
    ///
    /// Remedy: shorten the pattern, or search for its parts one after another.
    TooLong,
    /// A group is opened inside [`MAX_PATTERN_NESTING`] open groups.
    ///
    /// Remedy: write the pattern with fewer groups inside each other.
    TooDeep,
    /// A `(` has no `)`.
    ///
    /// Remedy: write the `)`, or `\(` where a bracket itself is meant.
    UnclosedGroup,
    /// A `[` has no `]`.
    ///
    /// Remedy: write the `]`, or `\[` where a bracket itself is meant.
    UnclosedClass,
    /// A `)`, `]` or `}` with nothing open, or a `{` that begins no repetition.
    ///
    /// Remedy: write a `\` before the character, which stands for itself then.
    Unescaped,
    /// Inside a class, an unescaped `[`, a `\b` or `\B`, or a `-` joining a
    /// shorthand or a range.
    ///
    /// Remedy: write a `\` before the character, which stands for itself then.
    ClassSyntax,
    /// A range whose end is below its start.
    ///
    /// Remedy: write the range the other way round.
    ReversedRange,
    /// A quantifier with no atom before it.
    ///
    /// Remedy: write what is to be repeated before the sign, or a `\` where the
    /// sign itself is meant.
    NothingToRepeat,
    /// A brace whose maximum is below its minimum.
    ///
    /// Remedy: write the smaller number first.
    ReversedRepetition,
    /// A brace count above [`MAX_PATTERN_REPETITION`].
    ///
    /// Remedy: write a smaller number, or `*` or `+` where any number will do.
    RepetitionTooLarge,
    /// An escape the syntax does not name.
    ///
    /// Remedy: write the character without the `\`, or one of the escapes that
    /// `docs/features/content-and-text.md` lists.
    UnknownEscape,
    /// A `\x` escape that names no Unicode scalar value.
    ///
    /// Remedy: write the number of a character that there is, up to 10FFFF.
    CodePoint,
    /// A backreference, `\1` to `\9` or `\k`, which no automaton matches in
    /// time linear in the text.
    ///
    /// Remedy: search without it, and compare the two parts in the program that
    /// asks.
    Backreference,
    /// A look-around group, `(?=`, `(?!`, `(?<=` or `(?<!`, which no
    /// automaton matches in time linear in the text.
    ///
    /// Remedy: search without it, and look at what stands around each match in
    /// the program that asks.
    LookAround,
    /// A `(?` form the syntax does not name: inline flags, a named group.
    ///
    /// Remedy: write the group as `(` or `(?:`, and what the flag says as an
    /// option of the search.
    GroupSyntax,
    /// A pattern one of whose four programs would pass
    /// [`MAX_PATTERN_STATES`] states.
    ///
    /// Remedy: write smaller numbers of repetitions, or search for the parts
    /// one after another.
    ProgramTooLarge,
}

impl fmt::Display for PatternErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            PatternErrorKind::TooLong => "a pattern longer than 4 096 bytes",
            PatternErrorKind::TooDeep => "a group inside 64 open groups",
            PatternErrorKind::UnclosedGroup => "a group with no `)`",
            PatternErrorKind::UnclosedClass => "a class with no `]`",
            PatternErrorKind::Unescaped => "a metacharacter that must be escaped here",
            PatternErrorKind::ClassSyntax => "a character a class cannot hold here",
            PatternErrorKind::ReversedRange => "a range whose end is below its start",
            PatternErrorKind::NothingToRepeat => "a quantifier with nothing to repeat",
            PatternErrorKind::ReversedRepetition => {
                "a repetition whose maximum is below its minimum"
            }
            PatternErrorKind::RepetitionTooLarge => "a repetition count above 1 000",
            PatternErrorKind::UnknownEscape => "an escape the syntax does not name",
            PatternErrorKind::CodePoint => "a `\\x` escape that names no Unicode scalar value",
            PatternErrorKind::Backreference => "a backreference, which the syntax refuses",
            PatternErrorKind::LookAround => "a look-around group, which the syntax refuses",
            PatternErrorKind::GroupSyntax => "a group form the syntax does not name",
            PatternErrorKind::ProgramTooLarge => "a pattern whose program would pass 8 192 states",
        };
        f.write_str(text)
    }
}

impl fmt::Display for PatternError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.kind, self.offset)
    }
}

impl std::error::Error for PatternError {}
