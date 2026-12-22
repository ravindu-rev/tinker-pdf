//! What a script says: the string literals in it (ECMA-262 5.1, 7.8.4).
//!
//! The script is read and not run, so nothing in it is refused. What the
//! interpreter beside this has no grammar for, a function, a regular
//! expression, a template, is read past for what it is, and text that is no
//! script is read as far as it can be.

use std::str::Chars;

/// The words after which a solidus begins a regular expression, as it does
/// after a mark; after any other word it divides.
const OPENING: &[&str] = &[
    "case",
    "delete",
    "do",
    "else",
    "in",
    "instanceof",
    "new",
    "of",
    "return",
    "throw",
    "typeof",
    "void",
];

/// Hands `said` each string literal of `source`, its escapes read, in the order
/// they stand.
///
/// One that nothing closes ends with its line, so that a stray quotation mark
/// does not turn the rest inside out. A template says a literal for each run of
/// text in it.
pub fn literals(source: &str, said: &mut dyn FnMut(&str)) {
    let mut reader = Reader {
        rest: source.chars(),
    };
    // How many braces are open in each substitution being read, the outermost
    // template's first.
    let mut open: Vec<usize> = Vec::new();
    // Whether what was read last ends an expression, so that a solidus after it
    // divides.
    let mut ended = false;
    while let Some(c) = reader.rest.next() {
        match c {
            _ if c.is_whitespace() => {}
            '/' if reader.eat('/') => reader.skip_line(),
            '/' if reader.eat('*') => reader.skip_comment(),
            '/' if !ended => {
                reader.skip_regex();
                ended = true;
            }
            '"' | '\'' => {
                said(&reader.string(c));
                ended = true;
            }
            '`' => ended = reader.template(said, &mut open),
            '{' => {
                if let Some(open) = open.last_mut() {
                    *open += 1;
                }
                ended = false;
            }
            '}' => {
                let closes = open.last() == Some(&0);
                if let Some(open) = open.last_mut() {
                    *open = open.saturating_sub(1);
                }
                ended = closes;
                if closes {
                    open.pop();
                    ended = reader.template(said, &mut open);
                }
            }
            ')' | ']' => ended = true,
            // A point is part of a number or before a name, and a number may
            // end with one.
            '.' => {}
            // Written twice they are one operator, which leaves an expression
            // before it one.
            '+' | '-' if reader.eat(c) => {}
            _ if is_word(c) => ended = !OPENING.contains(&reader.word(c).as_str()),
            _ => ended = false,
        }
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// What ends a line (7.3).
fn ends_line(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// The source that is still to be read.
struct Reader<'s> {
    rest: Chars<'s>,
}

impl Reader<'_> {
    fn peek(&self) -> Option<char> {
        self.rest.clone().next()
    }

    /// Reads `c`, where it comes next.
    fn eat(&mut self, c: char) -> bool {
        let next = self.peek() == Some(c);
        if next {
            self.rest.next();
        }
        next
    }

    fn skip_line(&mut self) {
        while self.rest.next().is_some_and(|c| !ends_line(c)) {}
    }

    /// Skips to the end of a comment; one that nothing closes is all there is.
    fn skip_comment(&mut self) {
        while let Some(c) = self.rest.next() {
            if c == '*' && self.eat('/') {
                return;
            }
        }
    }

    /// Skips a regular expression (7.8.5), whose flags are then a word.
    fn skip_regex(&mut self) {
        let mut in_class = false;
        while let Some(c) = self.peek().filter(|c| !ends_line(*c)) {
            self.rest.next();
            match c {
                '\\' if self.peek().is_some_and(|c| !ends_line(c)) => {
                    self.rest.next();
                }
                '[' => in_class = true,
                ']' => in_class = false,
                '/' if !in_class => return,
                _ => {}
            }
        }
    }

    /// The word that begins with `c`.
    fn word(&mut self, c: char) -> String {
        let mut word = String::from(c);
        while let Some(c) = self.peek().filter(|c| is_word(*c)) {
            self.rest.next();
            word.push(c);
        }
        word
    }

    /// The string that `quote` opened.
    fn string(&mut self, quote: char) -> String {
        let mut text = Vec::new();
        while let Some(c) = self.peek().filter(|c| !ends_line(*c)) {
            self.rest.next();
            match c {
                '\\' => self.escape(&mut text),
                _ if c == quote => break,
                _ => push(&mut text, c),
            }
        }
        String::from_utf16_lossy(&text)
    }

    /// Reads a template from where its text goes on, and returns whether it
    /// ends there; where a substitution begins instead, it is one more `open`.
    fn template(&mut self, said: &mut dyn FnMut(&str), open: &mut Vec<usize>) -> bool {
        let mut text = Vec::new();
        let mut ends = true;
        while let Some(c) = self.rest.next() {
            match c {
                '\\' => self.escape(&mut text),
                '`' => break,
                '$' if self.eat('{') => {
                    open.push(0);
                    ends = false;
                    break;
                }
                _ => push(&mut text, c),
            }
        }
        if !text.is_empty() {
            said(&String::from_utf16_lossy(&text));
        }
        ends
    }

    /// Reads what an escape stands for. A character outside the first plane is
    /// two of them, so a text is put together of UTF-16.
    fn escape(&mut self, text: &mut Vec<u16>) {
        let Some(c) = self.rest.next() else {
            return;
        };
        let code = match c {
            'n' => 0x0A,
            't' => 0x09,
            'r' => 0x0D,
            'b' => 0x08,
            'f' => 0x0C,
            'v' => 0x0B,
            // Three digits at most, and no more than a byte (B.1.2).
            '0'..='3' => self.digits(8, 2, c),
            '4'..='7' => self.digits(8, 1, c),
            'x' => self.digits(16, 2, '0'),
            'u' if self.eat('{') => {
                let code = self.digits(16, 6, '0');
                self.eat('}');
                code
            }
            'u' => self.digits(16, 4, '0'),
            // A line that goes on in the next.
            '\r' => {
                self.eat('\n');
                return;
            }
            _ if ends_line(c) => return,
            _ => return push(text, c),
        };
        match u16::try_from(code) {
            Ok(unit) => text.push(unit),
            Err(_) => push(text, char::from_u32(code).unwrap_or('\u{fffd}')),
        }
    }

    /// The number of up to `most` digits that come next, after `first`.
    fn digits(&mut self, radix: u32, most: usize, first: char) -> u32 {
        let mut number = first.to_digit(radix).unwrap_or(0);
        for _ in 0..most {
            let Some(digit) = self.peek().and_then(|c| c.to_digit(radix)) else {
                break;
            };
            self.rest.next();
            number = number * radix + digit;
        }
        number
    }
}

fn push(text: &mut Vec<u16>, c: char) {
    text.extend_from_slice(c.encode_utf16(&mut [0; 2]));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(source: &str) -> Vec<String> {
        let mut all = Vec::new();
        literals(source, &mut |text| all.push(text.to_string()));
        all
    }

    #[test]
    fn literals_are_read_with_their_escapes() {
        assert_eq!(said(r#"f("a.b", 'it\'s');"#), ["a.b", "it's"]);
        assert_eq!(said(r#""\x41\u0042\u{43}\104\n""#), ["ABCD\n"]);
        assert_eq!(said(r#""\uD83D\uDE00 \8""#), ["\u{1F600} 8"]);
        assert_eq!(said("'a\\\r\nb'"), ["ab"]);
        assert_eq!(said(""), Vec::<String>::new());
    }

    /// What is in a comment or a regular expression is no string, and a solidus
    /// that divides begins neither.
    #[test]
    fn what_is_no_string_is_read_past() {
        let source = "// 'a'\nx = /'[/']/g; /* 'b' */ y = 'c'; n = (1) / 2 / w['d'];";
        assert_eq!(said(source), ["c", "d"]);
        assert_eq!(said("return /\"/.test('a')"), ["a"]);
        assert_eq!(said("i++ / 'a' / 1. / 'b'"), ["a", "b"]);
        assert_eq!(said("/* 'a'"), Vec::<String>::new());
    }

    #[test]
    fn a_template_says_its_text_and_what_is_said_in_it() {
        let source = "`a${ f({ b: 'c' }) }d${`e`}` + 'f'";
        assert_eq!(said(source), ["a", "c", "d", "e", "f"]);
    }

    /// A string nothing closes ends with its line.
    #[test]
    fn a_stray_quotation_mark_ends_with_its_line() {
        assert_eq!(said("don't\nf('a')"), ["t", "a"]);
        assert_eq!(said("'a\\"), ["a"]);
        assert_eq!(said("`a${'b"), ["a", "b"]);
        assert_eq!(said("}}'a'"), ["a"]);
        assert_eq!(said("x = /[/\n'a'"), ["a"]);
    }
}
