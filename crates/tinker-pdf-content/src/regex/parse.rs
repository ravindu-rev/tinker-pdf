//! The pattern parser: one pass, left to right, the open groups on an
//! explicit stack (`docs/design/regex-search.md`, "The syntax").
//!
//! Nothing here recurses, so a pattern's nesting costs the parser heap rather
//! than stack, and the nesting cap is checked as each group opens.

use super::{
    Assertion, ClassMember, PatternError, PatternErrorKind, Shorthand, Syntax, MAX_PATTERN_BYTES,
    MAX_PATTERN_NESTING, MAX_PATTERN_REPETITION,
};

/// Reads `pattern` into its tree, or names its first malformed construct.
pub(super) fn parse(pattern: &str) -> Result<Syntax, PatternError> {
    // The length is checked before a byte is read.
    if pattern.len() > MAX_PATTERN_BYTES {
        return Err(error(MAX_PATTERN_BYTES, PatternErrorKind::TooLong));
    }
    let mut cursor = Cursor {
        text: pattern,
        at: 0,
    };
    // The group being read — the pattern itself at first — and the groups
    // around it, outermost first.
    let mut current = Frame::new(None);
    let mut outer: Vec<Frame> = Vec::new();
    while let Some((at, c)) = cursor.next() {
        match c {
            '(' => {
                opening(&mut cursor, at)?;
                if outer.len() >= MAX_PATTERN_NESTING {
                    return Err(error(at, PatternErrorKind::TooDeep));
                }
                outer.push(core::mem::replace(&mut current, Frame::new(Some(at))));
            }
            ')' => {
                let Some(parent) = outer.pop() else {
                    return Err(error(at, PatternErrorKind::Unescaped));
                };
                let group = core::mem::replace(&mut current, parent).finish();
                current.atom(Syntax::Group(Box::new(group)));
            }
            '|' => current.alternative(),
            '[' => current.atom(class(&mut cursor, at)?),
            ']' | '}' => return Err(error(at, PatternErrorKind::Unescaped)),
            '{' => {
                let Some((min, max)) = brace(&mut cursor) else {
                    return Err(error(at, PatternErrorKind::Unescaped));
                };
                current.repeat(min, max, at, &mut cursor)?;
            }
            '*' => current.repeat(0, None, at, &mut cursor)?,
            '+' => current.repeat(1, None, at, &mut cursor)?,
            '?' => current.repeat(0, Some(1), at, &mut cursor)?,
            '.' => current.atom(Syntax::Any),
            '^' => current.assertion(Assertion::LineStart),
            '$' => current.assertion(Assertion::LineEnd),
            '\\' => match escape(&mut cursor, at)? {
                Escape::Char(c) => current.atom(Syntax::Char(c)),
                Escape::Shorthand(shorthand) => current.atom(Syntax::Class {
                    negated: false,
                    members: vec![ClassMember::Shorthand(shorthand)],
                }),
                Escape::Assertion(assertion) => current.assertion(assertion),
            },
            c => current.atom(Syntax::Char(c)),
        }
    }
    // The innermost group still open is the one the pattern ended in.
    if let Some(open) = current.open {
        return Err(error(open, PatternErrorKind::UnclosedGroup));
    }
    Ok(current.finish())
}

fn error(offset: usize, kind: PatternErrorKind) -> PatternError {
    PatternError { offset, kind }
}

/// A position in the pattern, always on a character boundary.
struct Cursor<'a> {
    text: &'a str,
    at: usize,
}

impl Cursor<'_> {
    /// The next character, not taken.
    fn peek(&self) -> Option<char> {
        self.text.get(self.at..)?.chars().next()
    }

    /// The character after the next, not taken.
    fn peek_second(&self) -> Option<char> {
        let mut chars = self.text.get(self.at..)?.chars();
        chars.next();
        chars.next()
    }

    /// The next character and the byte it starts at, taken.
    fn next(&mut self) -> Option<(usize, char)> {
        let c = self.peek()?;
        let at = self.at;
        self.at += c.len_utf8();
        Some((at, c))
    }

    /// Takes the next character if it is `c`.
    fn eat(&mut self, c: char) -> bool {
        let next = self.peek() == Some(c);
        if next {
            self.at += c.len_utf8();
        }
        next
    }
}

/// The pattern, or one group of it, as far as it has been read.
struct Frame {
    /// Where the group's `(` is; `None` for the pattern itself.
    open: Option<usize>,
    /// The alternatives finished so far, in order.
    alternatives: Vec<Syntax>,
    /// The alternative being read.
    items: Vec<Syntax>,
    /// Whether the last item is an atom a quantifier may repeat: not at an
    /// alternative's start, after an assertion or after a quantifier.
    repeatable: bool,
}

impl Frame {
    fn new(open: Option<usize>) -> Frame {
        Frame {
            open,
            alternatives: Vec::new(),
            items: Vec::new(),
            repeatable: false,
        }
    }

    /// A literal, `.`, a class or a group, which a quantifier may follow.
    fn atom(&mut self, atom: Syntax) {
        self.items.push(atom);
        self.repeatable = true;
    }

    /// A zero-width assertion, which no quantifier may follow.
    fn assertion(&mut self, assertion: Assertion) {
        self.items.push(Syntax::Assert(assertion));
        self.repeatable = false;
    }

    /// `|`: the alternative read so far is finished.
    fn alternative(&mut self) {
        let items = core::mem::take(&mut self.items);
        self.alternatives.push(concat(items));
        self.repeatable = false;
    }

    /// A quantifier at `at` repeating the last item from `min` to `max`
    /// times, lazy where a `?` follows it.
    fn repeat(
        &mut self,
        min: u32,
        max: Option<u32>,
        at: usize,
        cursor: &mut Cursor<'_>,
    ) -> Result<(), PatternError> {
        if !self.repeatable {
            return Err(error(at, PatternErrorKind::NothingToRepeat));
        }
        if min > MAX_PATTERN_REPETITION || max.is_some_and(|max| max > MAX_PATTERN_REPETITION) {
            return Err(error(at, PatternErrorKind::RepetitionTooLarge));
        }
        if max.is_some_and(|max| max < min) {
            return Err(error(at, PatternErrorKind::ReversedRepetition));
        }
        let Some(inner) = self.items.pop() else {
            return Err(error(at, PatternErrorKind::NothingToRepeat));
        };
        let greedy = !cursor.eat('?');
        self.items.push(Syntax::Repeat {
            inner: Box::new(inner),
            min,
            max,
            greedy,
        });
        self.repeatable = false;
        Ok(())
    }

    /// The group's tree: its alternatives, or its one alternative.
    fn finish(mut self) -> Syntax {
        let last = concat(core::mem::take(&mut self.items));
        if self.alternatives.is_empty() {
            return last;
        }
        self.alternatives.push(last);
        Syntax::Alternate(self.alternatives)
    }
}

/// An alternative's tree: nothing, its one item, or its items in order.
fn concat(mut items: Vec<Syntax>) -> Syntax {
    if items.len() > 1 {
        return Syntax::Concat(items);
    }
    items.pop().unwrap_or(Syntax::Empty)
}

/// After a `(` at `at`: takes the `?:` of a non-capturing group, and refuses
/// every other `(?` form, look-around by name.
fn opening(cursor: &mut Cursor<'_>, at: usize) -> Result<(), PatternError> {
    if !cursor.eat('?') {
        return Ok(());
    }
    match (cursor.peek(), cursor.peek_second()) {
        (Some(':'), _) => {
            cursor.next();
            Ok(())
        }
        (Some('=' | '!'), _) | (Some('<'), Some('=' | '!')) => {
            Err(error(at, PatternErrorKind::LookAround))
        }
        _ => Err(error(at, PatternErrorKind::GroupSyntax)),
    }
}

/// After a `{`: the counts of `{n}`, `{n,}` or `{n,m}` — the most `None` where
/// it is unbounded — or `None` where the brace begins no repetition. A count
/// past `u32` reads as `u32::MAX`, which the cap refuses.
fn brace(cursor: &mut Cursor<'_>) -> Option<(u32, Option<u32>)> {
    let min = count(cursor)?;
    if cursor.eat('}') {
        return Some((min, Some(min)));
    }
    if !cursor.eat(',') {
        return None;
    }
    if cursor.eat('}') {
        return Some((min, None));
    }
    let max = count(cursor)?;
    cursor.eat('}').then_some((min, Some(max)))
}

/// A run of ASCII decimal digits, saturating, or `None` where there is none.
fn count(cursor: &mut Cursor<'_>) -> Option<u32> {
    let mut value: Option<u32> = None;
    while let Some(digit) = cursor.peek().and_then(|c| c.to_digit(10)) {
        cursor.next();
        value = Some(value.unwrap_or(0).saturating_mul(10).saturating_add(digit));
    }
    value
}

/// What an escape is.
enum Escape {
    /// A character: escaped punctuation, a control escape or a code point.
    Char(char),
    /// `\d`, `\w`, `\s` and their negations.
    Shorthand(Shorthand),
    /// `\b` or `\B`.
    Assertion(Assertion),
}

/// The escape whose `\` is at `at`, its `\` already taken.
fn escape(cursor: &mut Cursor<'_>, at: usize) -> Result<Escape, PatternError> {
    let Some((_, c)) = cursor.next() else {
        return Err(error(at, PatternErrorKind::UnknownEscape));
    };
    Ok(match c {
        c if c.is_ascii_punctuation() => Escape::Char(c),
        't' => Escape::Char('\t'),
        'n' => Escape::Char('\n'),
        'v' => Escape::Char('\u{B}'),
        'f' => Escape::Char('\u{C}'),
        'r' => Escape::Char('\r'),
        'x' => match code_point(cursor) {
            Some(c) => Escape::Char(c),
            None => return Err(error(at, PatternErrorKind::CodePoint)),
        },
        'd' => Escape::Shorthand(Shorthand::Digit),
        'D' => Escape::Shorthand(Shorthand::NotDigit),
        'w' => Escape::Shorthand(Shorthand::Word),
        'W' => Escape::Shorthand(Shorthand::NotWord),
        's' => Escape::Shorthand(Shorthand::Space),
        'S' => Escape::Shorthand(Shorthand::NotSpace),
        'b' => Escape::Assertion(Assertion::WordBoundary),
        'B' => Escape::Assertion(Assertion::NotWordBoundary),
        '1'..='9' | 'k' => return Err(error(at, PatternErrorKind::Backreference)),
        _ => return Err(error(at, PatternErrorKind::UnknownEscape)),
    })
}

/// After `\x`: two hex digits, or one to six in braces, naming a Unicode
/// scalar value; `None` for anything else.
fn code_point(cursor: &mut Cursor<'_>) -> Option<char> {
    let value = if cursor.eat('{') {
        let mut value = 0u32;
        let mut digits = 0;
        loop {
            let (_, c) = cursor.next()?;
            if c == '}' {
                break;
            }
            digits += 1;
            if digits > 6 {
                return None;
            }
            // Six hex digits at most, so the value stays below 2^24.
            value = value * 16 + c.to_digit(16)?;
        }
        if digits == 0 {
            return None;
        }
        value
    } else {
        let high = cursor.next()?.1.to_digit(16)?;
        let low = cursor.next()?.1.to_digit(16)?;
        high * 16 + low
    };
    char::from_u32(value)
}

/// One character of a class, or a shorthand.
#[derive(Clone, Copy)]
enum Member {
    Char(char),
    Shorthand(Shorthand),
}

/// The class whose `[` is at `open`, its `[` already taken.
fn class(cursor: &mut Cursor<'_>, open: usize) -> Result<Syntax, PatternError> {
    let negated = cursor.eat('^');
    let mut members = Vec::new();
    // A `]` first is a member, not the class's end.
    let mut first = true;
    loop {
        let Some((at, c)) = cursor.next() else {
            return Err(error(open, PatternErrorKind::UnclosedClass));
        };
        if c == ']' && !first {
            break;
        }
        first = false;
        let start = member(cursor, at, c)?;
        if !joins(cursor) {
            members.push(match start {
                Member::Char(c) => ClassMember::Char(c),
                Member::Shorthand(shorthand) => ClassMember::Shorthand(shorthand),
            });
            continue;
        }
        // A `-` neither first nor last, between two members: a range.
        let Some((dash, _)) = cursor.next() else {
            return Err(error(open, PatternErrorKind::UnclosedClass));
        };
        let Some((end_at, end)) = cursor.next() else {
            return Err(error(open, PatternErrorKind::UnclosedClass));
        };
        let end = member(cursor, end_at, end)?;
        let (Member::Char(first_char), Member::Char(last_char)) = (start, end) else {
            return Err(error(dash, PatternErrorKind::ClassSyntax));
        };
        if last_char < first_char {
            return Err(error(at, PatternErrorKind::ReversedRange));
        }
        members.push(ClassMember::Range(first_char, last_char));
        // A `-` straight after a range would join the range to a member.
        if joins(cursor) {
            return Err(error(cursor.at, PatternErrorKind::ClassSyntax));
        }
    }
    Ok(Syntax::Class { negated, members })
}

/// Whether the next character is a `-` that joins the member before it to
/// the one after: unescaped, and neither the class's last character nor the
/// pattern's.
fn joins(cursor: &Cursor<'_>) -> bool {
    cursor.peek() == Some('-') && !matches!(cursor.peek_second(), Some(']') | None)
}

/// The member that starts with `c` at `at`, `c` already taken.
fn member(cursor: &mut Cursor<'_>, at: usize, c: char) -> Result<Member, PatternError> {
    match c {
        '[' => Err(error(at, PatternErrorKind::ClassSyntax)),
        '\\' => match escape(cursor, at)? {
            Escape::Char(c) => Ok(Member::Char(c)),
            Escape::Shorthand(shorthand) => Ok(Member::Shorthand(shorthand)),
            Escape::Assertion(_) => Err(error(at, PatternErrorKind::ClassSyntax)),
        },
        c => Ok(Member::Char(c)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The parser's own cursor never leaves a character boundary, so every
    /// offset it hands an error is one, whatever the pattern holds.
    #[test]
    fn every_offset_is_on_a_character_boundary() {
        for pattern in ["é(", "[é", "aé\\q", "é{", "é)", "[é-a]", "éé\\x{D800}"] {
            let error = parse(pattern).expect_err(pattern);
            assert!(pattern.is_char_boundary(error.offset), "{pattern}: {error}");
        }
    }

    /// A brace reads its counts, saturating past `u32`, and gives up on every
    /// shape that is not `{n}`, `{n,}` or `{n,m}`.
    #[test]
    fn a_brace_reads_its_counts_or_begins_no_repetition() {
        let read = |text: &str| brace(&mut Cursor { text, at: 0 });
        assert_eq!(read("3}"), Some((3, Some(3))));
        assert_eq!(read("3,}"), Some((3, None)));
        assert_eq!(read("3,07}"), Some((3, Some(7))));
        assert_eq!(read("99999999999}"), Some((u32::MAX, Some(u32::MAX))));
        for text in [
            "}", ",3}", "3", "3,", "3,4", " 3}", "3 }", "x}", "3,x}", "-1}",
        ] {
            assert_eq!(read(text), None, "{text:?}");
        }
    }
}
