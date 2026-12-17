//! Search patterns: the documented linear-time subset of regular expressions
//! H-17 settled (ruling 23), read into a syntax tree.
//!
//! The design is `docs/design/regex-search.md`. A pattern is a `&str`, so it
//! is Unicode by construction, and every offset an error carries is a byte
//! offset into it. [`SearchPattern::parse`] checks the pattern's length before
//! a byte of it is read, then reads it once, left to right, keeping its open
//! groups on an explicit stack — so no pattern, however nested, recurses the
//! parser — into a [`Syntax`] tree, or says at which byte it is malformed.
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
//!
//! The pattern is read left to right and the first malformed construct met is
//! the error, so `(a]` is the `]` and not the unclosed group. A look-around or
//! a group form the syntax refuses is named as such before the nesting cap is
//! asked about it. No input panics: every refusal is a [`PatternError`], and
//! none is a truncated pattern.

mod parse;

use core::fmt;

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
pub const MAX_PATTERN_REPETITION: u32 = 1_000;

/// A parsed pattern: its syntax tree.
///
/// Immutable, `Send` and `Sync`: parsed once, it is read from as many threads
/// as read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchPattern {
    syntax: Syntax,
}

impl SearchPattern {
    /// Reads `pattern` in the syntax the module documentation names.
    ///
    /// # Errors
    ///
    /// A [`PatternError`] naming the first malformed construct and the byte
    /// it starts at, or a cap the pattern passes.
    pub fn parse(pattern: &str) -> Result<SearchPattern, PatternError> {
        parse::parse(pattern).map(|syntax| SearchPattern { syntax })
    }

    /// The pattern's syntax tree.
    #[must_use]
    pub fn syntax(&self) -> &Syntax {
        &self.syntax
    }
}

/// A pattern's syntax tree: nine kinds of node.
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatternError {
    /// The byte of the pattern the refused construct starts at; the table in
    /// the module documentation says which byte each kind names.
    pub offset: usize,
    /// What is wrong there.
    pub kind: PatternErrorKind,
}

/// What [`PatternError`] refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PatternErrorKind {
    /// The pattern is longer than [`MAX_PATTERN_BYTES`].
    TooLong,
    /// A group is opened inside [`MAX_PATTERN_NESTING`] open groups.
    TooDeep,
    /// A `(` has no `)`.
    UnclosedGroup,
    /// A `[` has no `]`.
    UnclosedClass,
    /// A `)`, `]` or `}` with nothing open, or a `{` that begins no repetition.
    Unescaped,
    /// Inside a class, an unescaped `[`, a `\b` or `\B`, or a `-` joining a
    /// shorthand or a range.
    ClassSyntax,
    /// A range whose end is below its start.
    ReversedRange,
    /// A quantifier with no atom before it.
    NothingToRepeat,
    /// A brace whose maximum is below its minimum.
    ReversedRepetition,
    /// A brace count above [`MAX_PATTERN_REPETITION`].
    RepetitionTooLarge,
    /// An escape the syntax does not name.
    UnknownEscape,
    /// A `\x` escape that names no Unicode scalar value.
    CodePoint,
    /// A backreference, `\1` to `\9` or `\k`, which no automaton matches in
    /// time linear in the text.
    Backreference,
    /// A look-around group, `(?=`, `(?!`, `(?<=` or `(?<!`, which no
    /// automaton matches in time linear in the text.
    LookAround,
    /// A `(?` form the syntax does not name: inline flags, a named group.
    GroupSyntax,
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
