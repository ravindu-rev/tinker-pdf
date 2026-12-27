//! How a number is written: a form, matched against a text a character at a time.

use std::ops::Range;

use super::text::{Text, LINE_END};

/// Where what `form` says stands in `text` from `at` on, and its digits and letters by
/// themselves, the letters in upper case.
///
/// In a form `9` is a digit, `A` is a letter of ASCII in either case and `*` is either of these;
/// a space is a space or the end of a line, and any other character is itself, after which a
/// line may end.
pub(super) fn written(text: &Text, at: usize, form: &str) -> Option<(Range<usize>, String)> {
    let mut value = String::new();
    let mut now = at;
    for wanted in form.chars() {
        let found = text.at(now);
        let is_it = match wanted {
            '9' => found.is_ascii_digit(),
            'A' => found.is_ascii_alphabetic(),
            '*' => found.is_ascii_alphanumeric(),
            ' ' => text.is_space(now),
            own => own == found,
        };
        if !is_it {
            return None;
        }
        if found.is_ascii_alphanumeric() {
            value.push(found.to_ascii_uppercase());
        }
        now += 1;
        let is_a_sign = !matches!(wanted, '9' | 'A' | '*' | ' ');
        if is_a_sign && text.at(now) == LINE_END {
            now += 1;
        }
    }
    Some((at..now, value))
}

/// Groups of digits that follow each other, one sign between two of them.
#[derive(Default)]
pub(super) struct Groups {
    /// Where each stands.
    pub(super) at: Vec<Range<usize>>,
    /// What parts each from the one after it: a space, also for the end of a line, or a dash.
    pub(super) signs: Vec<char>,
}

impl Groups {
    /// Those that begin at `at`, where a digit is: `most` digits at most.
    pub(super) fn at(text: &Text, at: usize, most: usize) -> Groups {
        let mut groups = Groups::default();
        let (mut now, mut digits) = (at, 0);
        loop {
            let start = now;
            while text.at(now).is_ascii_digit() {
                now += 1;
            }
            digits += now - start;
            groups.at.push(start..now);
            if digits >= most {
                return groups;
            }
            let sign = match text.at(now) {
                LINE_END => ' ',
                other => other,
            };
            let next = match (sign, text.at(now + 1)) {
                ('-', LINE_END) => now + 2,
                _ => now + 1,
            };
            if !matches!(sign, ' ' | '-') || !text.at(next).is_ascii_digit() {
                return groups;
            }
            groups.signs.push(sign);
            now = next;
        }
    }

    /// How many digits each of the first `count` groups has.
    pub(super) fn lengths(&self, count: usize) -> Vec<usize> {
        self.at.iter().take(count).map(Range::len).collect()
    }
}
