//! What the suites over published vectors share: hexadecimal, the JSON the
//! Wycheproof files are, and the selections of them that `select.py` writes
//! (`tests/data/wycheproof/`, `THIRDPARTY.md`).

#![allow(dead_code)]

use std::collections::BTreeMap;

/// Reads hex, an even number of digits.
pub fn unhex(text: &str) -> Vec<u8> {
    let text = text.trim();
    assert!(text.len() % 2 == 0, "an odd number of hex digits: {text}");
    text.as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let digits = std::str::from_utf8(pair).expect("ASCII");
            u8::from_str_radix(digits, 16).expect("a hex digit pair")
        })
        .collect()
}

/// Octets as lower-case hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A big-endian integer without the sign octets DER and JSON put in front.
pub fn magnitude(bytes: &[u8]) -> &[u8] {
    let zeros = bytes.iter().take_while(|&&byte| byte == 0).count();
    bytes.get(zeros..).unwrap_or(&[])
}

/// A JSON value, as much of RFC 8259 as the vector files use: no number is
/// read as anything but its digits, which is all a test id or a size needs.
#[derive(Debug)]
pub enum Json {
    Null,
    True,
    False,
    Number(String),
    Text(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(members) => members
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn text(&self) -> &str {
        match self {
            Json::Text(text) => text,
            other => panic!("not a string: {other:?}"),
        }
    }

    pub fn items(&self) -> &[Json] {
        match self {
            Json::Array(items) => items,
            other => panic!("not an array: {other:?}"),
        }
    }

    pub fn number(&self) -> u64 {
        match self {
            Json::Number(digits) => digits.parse().expect("a whole number"),
            other => panic!("not a number: {other:?}"),
        }
    }

    pub fn field(&self, key: &str) -> &Json {
        self.get(key)
            .unwrap_or_else(|| panic!("no field `{key}` in {self:?}"))
    }
}

/// A recursive-descent reader over the bytes of one document.
pub struct JsonReader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl JsonReader<'_> {
    pub fn document(bytes: &[u8]) -> Json {
        let mut reader = JsonReader { bytes, at: 0 };
        let value = reader.value();
        reader.space();
        assert_eq!(reader.at, bytes.len(), "nothing follows the document");
        value
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn take_byte(&mut self) -> u8 {
        let byte = self.peek().expect("the document does not end mid-value");
        self.at += 1;
        byte
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn expect(&mut self, word: &[u8]) {
        for &expected in word {
            assert_eq!(self.take_byte(), expected, "malformed JSON at {}", self.at);
        }
    }

    fn value(&mut self) -> Json {
        self.space();
        match self.peek().expect("a value") {
            b'{' => {
                self.at += 1;
                let mut members = Vec::new();
                self.space();
                if self.peek() == Some(b'}') {
                    self.at += 1;
                    return Json::Object(members);
                }
                loop {
                    self.space();
                    let Json::Text(name) = self.value() else {
                        panic!("an object key that is not a string at {}", self.at);
                    };
                    self.space();
                    self.expect(b":");
                    let value = self.value();
                    members.push((name, value));
                    self.space();
                    match self.take_byte() {
                        b',' => continue,
                        b'}' => return Json::Object(members),
                        other => panic!("unexpected {:?} in an object", other as char),
                    }
                }
            }
            b'[' => {
                self.at += 1;
                let mut items = Vec::new();
                self.space();
                if self.peek() == Some(b']') {
                    self.at += 1;
                    return Json::Array(items);
                }
                loop {
                    items.push(self.value());
                    self.space();
                    match self.take_byte() {
                        b',' => continue,
                        b']' => return Json::Array(items),
                        other => panic!("unexpected {:?} in an array", other as char),
                    }
                }
            }
            b'"' => {
                self.at += 1;
                let mut text = String::new();
                loop {
                    match self.take_byte() {
                        b'"' => return Json::Text(text),
                        b'\\' => match self.take_byte() {
                            b'"' => text.push('"'),
                            b'\\' => text.push('\\'),
                            b'/' => text.push('/'),
                            b'b' => text.push('\u{8}'),
                            b'f' => text.push('\u{c}'),
                            b'n' => text.push('\n'),
                            b'r' => text.push('\r'),
                            b't' => text.push('\t'),
                            b'u' => {
                                let digits: Vec<u8> = (0..4).map(|_| self.take_byte()).collect();
                                let digits = std::str::from_utf8(&digits).expect("ASCII");
                                let code =
                                    u32::from_str_radix(digits, 16).expect("four hex digits");
                                text.push(char::from_u32(code).expect("a scalar value"));
                            }
                            other => panic!("unknown escape \\{}", other as char),
                        },
                        byte if byte < 0x80 => text.push(char::from(byte)),
                        lead => {
                            // A multi-byte UTF-8 sequence, copied whole.
                            let start = self.at - 1;
                            let width = match lead {
                                0xc0..=0xdf => 2,
                                0xe0..=0xef => 3,
                                _ => 4,
                            };
                            self.at = start + width;
                            let sequence =
                                self.bytes.get(start..self.at).expect("a whole sequence");
                            text.push_str(std::str::from_utf8(sequence).expect("UTF-8"));
                        }
                    }
                }
            }
            b't' => {
                self.expect(b"true");
                Json::True
            }
            b'f' => {
                self.expect(b"false");
                Json::False
            }
            b'n' => {
                self.expect(b"null");
                Json::Null
            }
            _ => {
                let start = self.at;
                while matches!(
                    self.peek(),
                    Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
                ) {
                    self.at += 1;
                }
                let digits = self.bytes.get(start..self.at).expect("in bounds");
                assert!(!digits.is_empty(), "a value at {start}");
                Json::Number(String::from_utf8(digits.to_vec()).expect("ASCII"))
            }
        }
    }
}

/// A selection of a Wycheproof file: what it says it was made from, and its
/// groups.
pub struct Selection {
    pub document: Json,
}

/// One test of a group, whatever its group tests.
pub struct Case<'a> {
    pub id: u64,
    pub comment: &'a str,
    pub flags: Vec<&'a str>,
    /// `valid`, `invalid` or `acceptable`.
    pub result: &'a str,
    pub fields: &'a Json,
}

impl Case<'_> {
    pub fn octets(&self, field: &str) -> Vec<u8> {
        unhex(self.fields.field(field).text())
    }
}

impl Selection {
    /// Reads a selection and holds it to what it says of itself: that it is a
    /// changed copy under the project's licence, the commit and the SHA-256 of
    /// what it was taken from, and how many tests it has.
    pub fn read(bytes: &[u8]) -> Self {
        let document = JsonReader::document(bytes);
        let said = document.field("selection").text();
        for part in ["Project Wycheproof", "commit ", "SHA-256 ", "CHANGED"] {
            assert!(said.contains(part), "`{part}` in {said}");
        }
        assert_eq!(document.field("license").text(), "Apache-2.0");
        let selection = Self { document };
        let tests: usize = selection
            .groups()
            .iter()
            .map(|group| Self::cases(group).len())
            .sum();
        assert_eq!(
            selection.document.field("numberOfTests").number(),
            tests as u64
        );
        selection
    }

    pub fn groups(&self) -> &[Json] {
        self.document.field("testGroups").items()
    }

    pub fn cases(group: &Json) -> Vec<Case<'_>> {
        group
            .field("tests")
            .items()
            .iter()
            .map(|test| Case {
                id: test.field("tcId").number(),
                comment: test.field("comment").text(),
                flags: test.field("flags").items().iter().map(Json::text).collect(),
                result: test.field("result").text(),
                fields: test,
            })
            .collect()
    }
}

/// How many tests of each `result` a run went through, and of each flag: what
/// a suite asserts, so that a reader that matched nothing cannot pass.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Tally {
    pub results: BTreeMap<String, usize>,
    pub flags: BTreeMap<String, usize>,
}

impl Tally {
    pub fn count(&mut self, case: &Case<'_>) {
        *self.results.entry(case.result.to_string()).or_default() += 1;
        for flag in &case.flags {
            *self.flags.entry((*flag).to_string()).or_default() += 1;
        }
    }
}

/// The blocks of `Name = value` lines a CAVP file or one of OpenSSL's outputs
/// is, comments left out: every `[...]` line, and every assignment.
pub fn assignments(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|line| {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        if let Some(group) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            return Some(("[]", group));
        }
        // An empty value is written with nothing after the sign.
        line.split_once('=')
            .map(|(name, value)| (name.trim(), value.trim()))
    })
}
