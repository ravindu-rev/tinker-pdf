//! Comma-separated values (RFC 4180): records read one after another, and written.

use std::borrow::Cow;

/// One value of a record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Cell<'t> {
    pub(super) text: Cow<'t, str>,
    /// Whether it stands in quotation marks, which tells one that is empty from none: to the
    /// format the two are one.
    pub(super) is_quoted: bool,
}

impl Cell<'_> {
    pub(super) fn is_none(&self) -> bool {
        self.text.is_empty() && !self.is_quoted
    }
}

/// Why a text is none of these, and the line it is none on: what was to be there.
pub(super) type NotCsv = (u32, &'static str);

/// The records of a text, each ended by a carriage return and a line feed, as the format
/// has it, by either of them, or by the end of the text.
pub(super) struct Records<'t> {
    left: &'t str,
    line: u32,
}

impl<'t> Records<'t> {
    pub(super) fn of(text: &'t str) -> Records<'t> {
        Records {
            left: text.strip_prefix('\u{FEFF}').unwrap_or(text),
            line: 1,
        }
    }

    /// Reads the next record into `cells`. The line that it begins on, or `None` after the
    /// last: what ends that one begins none.
    pub(super) fn next(&mut self, cells: &mut Vec<Cell<'t>>) -> Result<Option<u32>, NotCsv> {
        cells.clear();
        if self.left.is_empty() {
            return Ok(None);
        }
        let begins = self.line;
        loop {
            cells.push(match self.left.strip_prefix('"') {
                Some(inside) => self.quoted(inside)?,
                None => self.plain()?,
            });
            if let Some(rest) = self.left.strip_prefix(',') {
                self.left = rest;
                continue;
            }
            let ends = ["\r\n", "\n", "\r"];
            if let Some(rest) = ends.iter().find_map(|end| self.left.strip_prefix(end)) {
                self.left = rest;
                self.line = self.line.saturating_add(1);
            } else if !self.left.is_empty() {
                return Err((self.line, "a comma or the end of the line"));
            }
            return Ok(Some(begins));
        }
    }

    /// A value with no quotation marks around it, up to what ends it.
    fn plain(&mut self) -> Result<Cell<'t>, NotCsv> {
        let end = self.left.find([',', '\r', '\n']).unwrap_or(self.left.len());
        let (text, rest) = self.left.split_at_checked(end).unwrap_or((self.left, ""));
        if text.contains('"') {
            return Err((self.line, "quotation marks around a value that has one"));
        }
        self.left = rest;
        Ok(Cell {
            text: Cow::Borrowed(text),
            is_quoted: false,
        })
    }

    /// The value that `inside` begins with, after its first quotation mark.
    fn quoted(&mut self, inside: &'t str) -> Result<Cell<'t>, NotCsv> {
        let mut text = Cow::Borrowed("");
        let mut left = inside;
        loop {
            let Some((read, rest)) = left.split_once('"') else {
                return Err((self.line, "the quotation mark after a value"));
            };
            match &mut text {
                Cow::Borrowed("") => text = Cow::Borrowed(read),
                more => more.to_mut().push_str(read),
            }
            left = rest;
            // Two of them are one of the value's.
            let Some(rest) = left.strip_prefix('"') else {
                break;
            };
            text.to_mut().push('"');
            left = rest;
        }
        let lines = text.as_bytes().iter().enumerate().filter(|(at, byte)| {
            let is_followed = text.as_bytes().get(at + 1) == Some(&b'\n');
            **byte == b'\n' || **byte == b'\r' && !is_followed
        });
        let lines = u32::try_from(lines.count()).unwrap_or(u32::MAX);
        self.line = self.line.saturating_add(lines);
        self.left = left;
        Ok(Cell {
            text,
            is_quoted: true,
        })
    }
}

/// Writes a record of `cells`: `None` for no value, which an empty one is not.
pub(super) fn write_record<'t>(
    out: &mut String,
    cells: impl Iterator<Item = Option<Cow<'t, str>>>,
) {
    for (at, cell) in cells.enumerate() {
        if at > 0 {
            out.push(',');
        }
        let Some(cell) = cell else {
            continue;
        };
        // Rule 4 has a space be the value's own, and many a reader trims one that no
        // quotation mark is around.
        let is_quoted = cell.is_empty()
            || cell.contains(['"', ',', '\r', '\n'])
            || cell.starts_with(char::is_whitespace)
            || cell.ends_with(char::is_whitespace);
        if is_quoted {
            out.push('"');
            out.push_str(&cell.replace('"', "\"\""));
            out.push('"');
        } else {
            out.push_str(&cell);
        }
    }
    out.push_str("\r\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    type Read = Result<Vec<(u32, Vec<Option<String>>)>, NotCsv>;

    /// The records of `text` with their lines, `None` for a value that is empty and in no
    /// quotation marks.
    fn read(text: &str) -> Read {
        let mut records = Records::of(text);
        let mut cells = Vec::new();
        let mut out = Vec::new();
        while let Some(line) = records.next(&mut cells)? {
            let cells = cells.iter();
            let cells = cells.map(|cell| (!cell.is_none()).then(|| cell.text.to_string()));
            out.push((line, cells.collect()));
        }
        Ok(out)
    }

    fn some(texts: &[&str]) -> Vec<Option<String>> {
        texts.iter().map(|text| Some((*text).to_owned())).collect()
    }

    /// RFC 4180, section 2, by its rules.
    #[test]
    fn records_are_read_by_the_rules_of_the_format() {
        let plain = Ok(vec![
            (1, some(&["aaa", "bbb", "ccc"])),
            (2, some(&["zzz", "yyy", "xxx"])),
        ]);
        // 1 and 2: the last record may be ended, or not.
        assert_eq!(read("aaa,bbb,ccc\r\nzzz,yyy,xxx\r\n"), plain);
        assert_eq!(read("aaa,bbb,ccc\r\nzzz,yyy,xxx"), plain);
        // Records ended otherwise than by both, and a byte order mark.
        assert_eq!(read("\u{FEFF}aaa,bbb,ccc\nzzz,yyy,xxx\n"), plain);
        assert_eq!(read("aaa,bbb,ccc\rzzz,yyy,xxx\r"), plain);
        // 4: a space is the value's.
        assert_eq!(read(" a , b"), Ok(vec![(1, some(&[" a ", " b"]))]));
        // 5: with quotation marks or without.
        let quoted = read("\"aaa\",\"bbb\",\"ccc\"\r\nzzz,yyy,xxx");
        assert_eq!(quoted, plain);
        // 6: the end of a line, a comma and a quotation mark in them; the lines count.
        let within = read("\"aaa\",\"b\r\nb,b\",\"ccc\"\r\nzzz,\"y\ry\ny\",xxx\r\nw");
        let expected = Ok(vec![
            (1, some(&["aaa", "b\r\nb,b", "ccc"])),
            (3, some(&["zzz", "y\ry\ny", "xxx"])),
            (6, some(&["w"])),
        ]);
        assert_eq!(within, expected);
        // 7: two of them are one.
        let doubled = read("\"aaa\",\"b\"\"bb\",\"\"\"\",\"\"\"a\"\"\"\"\"");
        assert_eq!(
            doubled,
            Ok(vec![(1, some(&["aaa", "b\"bb", "\"", "\"a\"\""]))])
        );
        // One that is empty in quotation marks is told from none.
        let empty = Ok(vec![
            (1, vec![None, Some(String::new()), None]),
            (2, vec![None]),
            (3, vec![None, None]),
        ]);
        assert_eq!(read(",\"\",\n\n,"), empty);
        assert_eq!(read(""), Ok(vec![]));
    }

    #[test]
    fn what_is_no_record_is_told_with_its_line() {
        let around = "quotation marks around a value that has one";
        let after = "the quotation mark after a value";
        let next = "a comma or the end of the line";
        for (text, expected) in [
            ("a,b\"c", (1, around)),
            ("a\nb,\"c", (2, after)),
            ("a\n\"b\"\"", (2, after)),
            ("a\n\"b\nb\"c", (3, next)),
            ("\"a\" ,b", (1, next)),
        ] {
            assert_eq!(read(text), Err(expected), "{text:?}");
        }
    }

    #[test]
    fn a_record_is_read_as_it_was_written() {
        let record = |cells: &[Option<&str>]| {
            let mut out = String::new();
            let cells = cells.iter().map(|cell| cell.map(Cow::Borrowed));
            write_record(&mut out, cells);
            out
        };
        assert_eq!(record(&[Some("a b"), None, Some("")]), "a b,,\"\"\r\n");
        let texts = [
            "plain",
            "",
            "a,b",
            "\"",
            "\r",
            "\n",
            " a",
            "a\t",
            "\u{8}",
            "\u{1F600}é",
        ];
        let mut cells: Vec<_> = texts.iter().map(|text| Some(*text)).collect();
        cells.push(None);
        let mut expected = some(&texts);
        expected.push(None);
        assert_eq!(read(&record(&cells)), Ok(vec![(1, expected)]));
    }
}
