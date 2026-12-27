//! A text as the detectors read it: every way to write a digit, a dash or a space as one, and
//! where each character came from.

use std::ops::Range;

/// The end of a line, which a value may go on over.
pub(super) const LINE_END: char = '\n';

/// The gap between two columns, which no value goes over, and between a value and its name.
const GAP: char = '\u{1}';

/// The end of a block, over which nothing goes.
const PART: char = '\0';

/// How far before a value its name may stand ([`Text::is_named`]), in characters.
const NAME_REACH: usize = 40;

/// A text, each character in its plain form.
#[derive(Default)]
pub(super) struct Text {
    /// The characters. A space is `' '` whichever it was, a dash is `'-'`, and a digit, a letter
    /// or a sign of the full-width forms the one of ASCII.
    pub(super) chars: Vec<char>,
    /// What of the source each is of.
    from: Vec<usize>,
    /// Whether the last that was read is a soft hyphen, at which a word goes on over the end of
    /// a line.
    is_soft: bool,
}

impl Text {
    /// Adds `character`, which is of `from`.
    pub(super) fn push(&mut self, character: char, from: usize) {
        let was_soft = std::mem::replace(&mut self.is_soft, character == '\u{AD}');
        let mut add = |plain: char| {
            self.chars.push(plain);
            self.from.push(from);
        };
        match character {
            // What is not seen.
            '\u{AD}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}' => {}
            '\n' | '\r' | '\u{85}' | '\u{2028}' => {
                self.is_soft = was_soft;
                self.end_line();
            }
            '\u{2029}' | '\u{C}' => self.part(),
            '\u{2010}'..='\u{2013}' | '\u{2212}' | '\u{FE63}' => add('-'),
            // U+FF01 to U+FF5E are U+0021 to U+007E, in full width.
            '\u{FF01}'..='\u{FF5E}' => {
                let plain = u32::from(character) - 0xFF01 + 0x21;
                add(char::from_u32(plain).unwrap_or(character));
            }
            '\u{FB00}' => "ff".chars().for_each(add),
            '\u{FB01}' => "fi".chars().for_each(add),
            '\u{FB02}' => "fl".chars().for_each(add),
            '\u{FB03}' => "ffi".chars().for_each(add),
            '\u{FB04}' => "ffl".chars().for_each(add),
            '\u{FB05}' | '\u{FB06}' => "st".chars().for_each(add),
            '\t' => self.gap(),
            space if space.is_whitespace() => {
                if self.chars.last() != Some(&LINE_END) {
                    self.chars.push(' ');
                    self.from.push(from);
                }
            }
            other => add(other),
        }
    }

    /// Ends a line, but where a soft hyphen has the word go on.
    pub(super) fn end_line(&mut self) {
        while self.chars.last() == Some(&' ') {
            self.chars.pop();
            self.from.pop();
        }
        let last = self.from.last().copied();
        let is_over = std::mem::take(&mut self.is_soft);
        if let Some(last) = last.filter(|_| !is_over) {
            self.chars.push(LINE_END);
            self.from.push(last);
        }
    }

    /// Ends a column: what one value may be in, but not what the name of the next may be.
    pub(super) fn gap(&mut self) {
        self.end(GAP);
    }

    /// Ends a block.
    pub(super) fn part(&mut self) {
        self.end(PART);
    }

    fn end(&mut self, sign: char) {
        let last = self.from.last().copied().unwrap_or(0);
        self.chars.push(sign);
        self.from.push(last);
    }

    /// The character at `at`, or what no value goes over where there is none.
    pub(super) fn at(&self, at: usize) -> char {
        self.chars.get(at).copied().unwrap_or(PART)
    }

    /// The character before `at`.
    pub(super) fn before(&self, at: usize) -> char {
        at.checked_sub(1).map_or(PART, |at| self.at(at))
    }

    /// Whether a value may go on after `at` in the next group: a space is there, or the line
    /// ends.
    pub(super) fn is_space(&self, at: usize) -> bool {
        matches!(self.at(at), ' ' | LINE_END)
    }

    /// Whether `at`, some of the text, stands by itself: no letter and no digit is beside it, no
    /// plus sign is before it, and it is no part of a longer number that goes on after a sign.
    pub(super) fn is_alone(&self, at: &Range<usize>) -> bool {
        let goes_on = |sign: char| matches!(sign, '-' | '.' | '/' | ',' | ':');
        let before = self.before(at.start);
        let after = self.at(at.end);
        let two_before = at.start.checked_sub(2).map_or(PART, |at| self.at(at));
        !before.is_alphanumeric()
            && !after.is_alphanumeric()
            && before != '+'
            && !(goes_on(before) && two_before.is_ascii_digit())
            && !(goes_on(after) && self.at(at.end + 1).is_ascii_digit())
    }

    /// Whether a digit stands one space before or after `at`: what is written in groups of digits
    /// is then more of them than were looked at.
    pub(super) fn is_in_a_row(&self, at: &Range<usize>) -> bool {
        let two_before = at.start.checked_sub(2).map_or(PART, |at| self.at(at));
        self.before(at.start) == ' ' && two_before.is_ascii_digit()
            || self.at(at.end) == ' ' && self.at(at.end + 1).is_ascii_digit()
    }

    /// Whether one of `names` stands before `at`, at most forty characters away and in the same
    /// block, also in a column beside it: in any case, and as a word of its own.
    pub(super) fn is_named(&self, at: usize, names: &[&str]) -> bool {
        let start = at.saturating_sub(NAME_REACH);
        let before = self.chars.get(start..at).unwrap_or_default();
        let before = before.rsplit(|character| *character == PART).next();
        let before = before.unwrap_or_default().iter();
        let before: String = before
            .map(|character| match *character {
                LINE_END | GAP => ' ',
                other => other,
            })
            .flat_map(char::to_lowercase)
            .collect();
        names.iter().any(|name| {
            before.match_indices(name).any(|(found, _)| {
                // Chinese and Japanese have nothing between two words.
                let is_worded = |own: char| own.is_alphanumeric() && own < '\u{2E80}';
                let is_apart = |beside: Option<char>, of_name: Option<char>| {
                    !(of_name.is_some_and(is_worded) && beside.is_some_and(is_worded))
                };
                let ends = found + name.len();
                let (left, right) = (before.get(..found), before.get(ends..));
                is_apart(
                    left.and_then(|left| left.chars().next_back()),
                    name.chars().next(),
                ) && is_apart(
                    right.and_then(|right| right.chars().next()),
                    name.chars().next_back(),
                )
            })
        })
    }

    /// What of the source the first and the last character of `at` are of, those that stand for
    /// something in it.
    pub(super) fn ends(&self, at: &Range<usize>) -> Option<(usize, usize)> {
        let from = self.from.get(at.clone())?;
        Some((*from.first()?, *from.last()?))
    }

    /// The characters of `at` as they are, with a space where a line ends.
    pub(super) fn written(&self, at: &Range<usize>) -> String {
        let chars = self.chars.get(at.clone()).unwrap_or_default().iter();
        chars
            .map(|character| {
                if *character == LINE_END {
                    ' '
                } else {
                    *character
                }
            })
            .collect()
    }
}
