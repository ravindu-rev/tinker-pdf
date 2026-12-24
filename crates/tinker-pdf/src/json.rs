//! JSON (RFC 8259) read whole: the little of it a text form of this crate's is
//! read back by. What writes JSON writes it as it goes and needs none of this.

use std::fmt;

/// A value, and the line it begins on, counted from one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Json {
    pub(crate) line: u32,
    pub(crate) value: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Null,
    Bool(bool),
    Number(Number),
    Text(String),
    List(Vec<Json>),
    /// The members in the order they are written, a name written twice twice.
    Object(Vec<(String, Json)>),
}

/// A number, and the characters it is written in: an account's digits are a number to JSON,
/// and more of them than an `f64` holds.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Number {
    pub(crate) value: f64,
    pub(crate) written: String,
}

/// Why a text is no JSON, and the line it is none on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NotJson {
    pub(crate) line: u32,
    pub(crate) defect: Defect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Defect {
    /// Something else was to stand there.
    Expected(&'static str),
    /// Lists and objects in one another past the depth asked for.
    TooDeep,
}

impl fmt::Display for Defect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Defect::Expected(what) => write!(f, "{what} was to be there"),
            Defect::TooDeep => f.write_str("it is nested too deeply"),
        }
    }
}

/// Reads `text`, which is one value, whose lists and objects are at most `depth`
/// in one another.
pub(crate) fn read(text: &str, depth: u32) -> Result<Json, NotJson> {
    let mut reader = Reader {
        // RFC 8259, 8.1: a byte order mark may be there, and says nothing.
        left: text.strip_prefix('\u{FEFF}').unwrap_or(text),
        line: 1,
    };
    let value = reader.value(depth)?;
    reader.space();
    match reader.left.is_empty() {
        true => Ok(value),
        false => Err(reader.expected("the end of the text")),
    }
}

struct Reader<'t> {
    left: &'t str,
    line: u32,
}

/// A list or an object that is being read: what is read of it, and the name that the
/// next value of an object has.
enum Open {
    List(Vec<Json>),
    Object(Vec<(String, Json)>, String),
}

impl Reader<'_> {
    fn expected(&self, what: &'static str) -> NotJson {
        NotJson {
            line: self.line,
            defect: Defect::Expected(what),
        }
    }

    fn space(&mut self) {
        let rest = self.left.trim_start_matches([' ', '\t', '\n', '\r']);
        let passed = self.left.len() - rest.len();
        let passed = self.left.as_bytes().get(..passed).unwrap_or_default();
        let lines = passed.iter().filter(|byte| **byte == b'\n').count();
        let lines = u32::try_from(lines).unwrap_or(u32::MAX);
        self.line = self.line.saturating_add(lines);
        self.left = rest;
    }

    /// Whether `token` stood there; it is passed then.
    fn take(&mut self, token: &str) -> bool {
        match self.left.strip_prefix(token) {
            Some(rest) => {
                self.left = rest;
                true
            }
            None => false,
        }
    }

    /// The value that is next. Those in one another are kept here and not on the
    /// stack, so that how deep they are is the caller's to say.
    fn value(&mut self, depth: u32) -> Result<Json, NotJson> {
        // The lists and objects that the value in hand is in, the outermost first, each
        // with the line it begins on.
        let mut within: Vec<(u32, Open)> = Vec::new();
        loop {
            self.space();
            let line = self.line;
            let value = match self.left.bytes().next() {
                Some(b'"') => Value::Text(self.string()?),
                Some(b'-' | b'0'..=b'9') => Value::Number(self.number()?),
                Some(b'[' | b'{') => {
                    if within.len() >= depth as usize {
                        return Err(NotJson {
                            line,
                            defect: Defect::TooDeep,
                        });
                    }
                    match self.opened()? {
                        Ok(open) => {
                            within.push((line, open));
                            continue;
                        }
                        Err(empty) => empty,
                    }
                }
                _ if self.take("true") => Value::Bool(true),
                _ if self.take("false") => Value::Bool(false),
                _ if self.take("null") => Value::Null,
                _ => return Err(self.expected("a value")),
            };
            let mut read = Json { line, value };
            // What it is the last of is read with it.
            loop {
                let Some((line, open)) = within.pop() else {
                    return Ok(read);
                };
                match self.goes_on(open, read)? {
                    Ok(open) => {
                        within.push((line, open));
                        break;
                    }
                    Err(value) => read = Json { line, value },
                }
            }
        }
    }

    /// The list or the object that begins here, open for its first value, or the value
    /// it is where it has none.
    fn opened(&mut self) -> Result<Result<Open, Value>, NotJson> {
        if self.take("[") {
            self.space();
            return Ok(match self.take("]") {
                true => Err(Value::List(Vec::new())),
                false => Ok(Open::List(Vec::new())),
            });
        }
        self.take("{");
        self.space();
        Ok(match self.take("}") {
            true => Err(Value::Object(Vec::new())),
            false => Ok(Open::Object(Vec::new(), self.name()?)),
        })
    }

    /// `open` with `read` in it, open for the next value, or the value it is where that
    /// was the last.
    fn goes_on(&mut self, open: Open, read: Json) -> Result<Result<Open, Value>, NotJson> {
        self.space();
        match open {
            Open::List(mut items) => {
                items.push(read);
                if self.take("]") {
                    return Ok(Err(Value::List(items)));
                }
                match self.take(",") {
                    true => Ok(Ok(Open::List(items))),
                    false => Err(self.expected("`,` or `]`")),
                }
            }
            Open::Object(mut members, name) => {
                members.push((name, read));
                if self.take("}") {
                    return Ok(Err(Value::Object(members)));
                }
                match self.take(",") {
                    true => Ok(Ok(Open::Object(members, self.name()?))),
                    false => Err(self.expected("`,` or `}`")),
                }
            }
        }
    }

    /// The name of a member, up to its value.
    fn name(&mut self) -> Result<String, NotJson> {
        self.space();
        if !self.left.starts_with('"') {
            return Err(self.expected("a name in quotes"));
        }
        let name = self.string()?;
        self.space();
        match self.take(":") {
            true => Ok(name),
            false => Err(self.expected("`:`")),
        }
    }

    fn number(&mut self) -> Result<Number, NotJson> {
        let bytes = self.left.as_bytes();
        let mut end = 0;
        let digits = |end: &mut usize| {
            let from = *end;
            while bytes.get(*end).is_some_and(u8::is_ascii_digit) {
                *end += 1;
            }
            *end - from
        };
        if bytes.first() == Some(&b'-') {
            end += 1;
        }
        let leads = bytes.get(end) == Some(&b'0');
        let whole = digits(&mut end);
        let mut is_one = whole == 1 || (whole > 1 && !leads);
        if bytes.get(end) == Some(&b'.') {
            end += 1;
            is_one &= digits(&mut end) > 0;
        }
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            end += 1;
            if matches!(bytes.get(end), Some(b'+' | b'-')) {
                end += 1;
            }
            is_one &= digits(&mut end) > 0;
        }
        let (written, rest) = self.left.split_at_checked(end).unwrap_or(("", self.left));
        let value = written.parse().ok().filter(|_| is_one);
        let value = value.ok_or(self.expected("a number"))?;
        self.left = rest;
        Ok(Number {
            value,
            written: written.to_owned(),
        })
    }

    fn string(&mut self) -> Result<String, NotJson> {
        let (text, rest) = quoted(self.left).map_err(|what| self.expected(what))?;
        self.left = rest;
        Ok(text)
    }
}

/// The string that `text` begins with, a quotation mark first, and what is after
/// it; or what was to be there.
pub(crate) fn quoted(text: &str) -> Result<(String, &str), &'static str> {
    let mut left = text.strip_prefix('"').ok_or("a string")?;
    let mut read = String::new();
    loop {
        let plain = left.find(['"', '\\']).unwrap_or(left.len());
        let (plain, rest) = left.split_at_checked(plain).unwrap_or(("", left));
        if plain.bytes().any(|byte| byte < 0x20) {
            return Err("a control character's escape");
        }
        read.push_str(plain);
        if let Some(after) = rest.strip_prefix('"') {
            return Ok((read, after));
        }
        let escape = rest
            .strip_prefix('\\')
            .ok_or("the quotation mark after a string")?;
        let mut chars = escape.chars();
        read.push(match chars.next() {
            Some(same @ ('"' | '\\' | '/')) => same,
            Some('b') => '\u{8}',
            Some('f') => '\u{c}',
            Some('n') => '\n',
            Some('r') => '\r',
            Some('t') => '\t',
            Some('u') => {
                let (unit, rest) = code_unit(chars.as_str())?;
                // A character past U+FFFF is two of them, in UTF-16.
                let (read, rest) = match unit {
                    0xD800..=0xDBFF => {
                        let second = rest.strip_prefix("\\u").ok_or(PAIR)?;
                        let (second, rest) = code_unit(second)?;
                        let mut pair = char::decode_utf16([unit, second]);
                        (pair.next().and_then(Result::ok), rest)
                    }
                    _ => (char::from_u32(u32::from(unit)), rest),
                };
                chars = rest.chars();
                read.ok_or(PAIR)?
            }
            _ => return Err("an escape there is"),
        });
        left = chars.as_str();
    }
}

const PAIR: &str = "the other half of a character";

/// The four hexadecimal digits that `text` begins with, and what is after them.
fn code_unit(text: &str) -> Result<(u16, &str), &'static str> {
    const DIGITS: &str = "four hexadecimal digits";
    let (digits, rest) = text.split_at_checked(4).ok_or(DIGITS)?;
    if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return Err(DIGITS);
    }
    let unit = u16::from_str_radix(digits, 16).map_err(|_| DIGITS)?;
    Ok((unit, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> Result<Value, (u32, Defect)> {
        read(text, 4)
            .map(|read| read.value)
            .map_err(|no| (no.line, no.defect))
    }

    fn number(value: f64, written: &str) -> Value {
        Value::Number(Number {
            value,
            written: written.to_owned(),
        })
    }

    #[test]
    fn a_text_of_every_kind_of_value_is_read() {
        let of = |line, value| Json { line, value };
        let read = read(
            "\u{FEFF} {\"a\": [1, -0.5e2,\n true, false, null],\r\n\t\"b\\u00e9\":\n{}, \"a\": [] } \n",
            2,
        );
        assert_eq!(
            read,
            Ok(of(
                1,
                Value::Object(vec![
                    (
                        "a".to_string(),
                        of(
                            1,
                            Value::List(vec![
                                of(1, number(1.0, "1")),
                                of(1, number(-50.0, "-0.5e2")),
                                of(2, Value::Bool(true)),
                                of(2, Value::Bool(false)),
                                of(2, Value::Null),
                            ])
                        )
                    ),
                    ("b\u{e9}".to_string(), of(4, Value::Object(Vec::new()))),
                    ("a".to_string(), of(4, Value::List(Vec::new()))),
                ])
            ))
        );
    }

    #[test]
    fn a_string_is_read_to_its_end() {
        for (text, expected) in [
            (r#""""#, ""),
            (r#""plain""#, "plain"),
            (r#""\"\\\/\b\f\n\r\t""#, "\"\\/\u{8}\u{c}\n\r\t"),
            (r#""\u0041\u00E9\u20ac""#, "A\u{e9}\u{20ac}"),
            (r#""\ud83d\udE00!""#, "\u{1F600}!"),
            ("\"\u{1F600}\u{2028}\"", "\u{1F600}\u{2028}"),
        ] {
            assert_eq!(line(text), Ok(Value::Text(expected.to_string())), "{text}");
        }
        for (text, expected) in [
            ("\"", "the quotation mark after a string"),
            ("\"a\nb\"", "a control character's escape"),
            (r#""\x""#, "an escape there is"),
            (r#""\"#, "an escape there is"),
            (r#""\u12""#, "four hexadecimal digits"),
            (r#""\u+123""#, "four hexadecimal digits"),
            (r#""\ud83d""#, PAIR),
            (r#""\ud83d\u0041""#, PAIR),
            (r#""\ude00""#, PAIR),
        ] {
            assert_eq!(line(text), Err((1, Defect::Expected(expected))), "{text}");
        }
    }

    #[test]
    fn a_number_is_as_the_standard_has_one() {
        for (text, expected) in [
            ("0", 0.0),
            ("-0", 0.0),
            ("10.25", 10.25),
            ("1e3", 1000.0),
            ("2.5E-1", 0.25),
            ("9007199254740991", 9_007_199_254_740_991.0),
            ("9007199254740993", 9_007_199_254_740_992.0),
        ] {
            assert_eq!(line(text), Ok(number(expected, text)), "{text}");
        }
        for text in ["-", "01", "-01", "1.", "1.e3", "1e", "1e+", "--1"] {
            let expected = Err((1, Defect::Expected("a number")));
            assert_eq!(line(text), expected, "{text}");
        }
    }

    #[test]
    fn what_is_no_json_is_told_with_its_line() {
        for (text, on, expected) in [
            ("", 1, "a value"),
            ("\n\n", 3, "a value"),
            ("+1", 1, "a value"),
            ("nul", 1, "a value"),
            ("[1\n2]", 2, "`,` or `]`"),
            ("[1,]", 1, "a value"),
            ("[1", 1, "`,` or `]`"),
            ("{", 1, "a name in quotes"),
            ("{\n\"a\"\n\n1}", 4, "`:`"),
            ("{\"a\":1,}", 1, "a name in quotes"),
            ("{\"a\":1 \"b\":2}", 1, "`,` or `}`"),
            ("{a:1}", 1, "a name in quotes"),
            ("1\n1", 2, "the end of the text"),
        ] {
            assert_eq!(line(text), Err((on, Defect::Expected(expected))), "{text}");
        }
        assert!(line("[[[[1]]]]").is_ok());
        assert_eq!(line("[[[\n[[1]]]]]"), Err((2, Defect::TooDeep)));
        assert_eq!(line("[{\"a\":[{\"b\":{}}]}]"), Err((1, Defect::TooDeep)));

        // How deep it may be is not the stack's to say.
        let deep = 20_000;
        let text = format!("{}{}", "[".repeat(deep), "]".repeat(deep));
        let mut left = read(&text, 20_000).map(|read| read.value);
        let mut depth = 0;
        while let Ok(Value::List(mut items)) = left {
            depth += 1;
            left = Ok(items.pop().map_or(Value::Null, |item| item.value));
        }
        assert_eq!((depth, left), (deep, Ok(Value::Null)));
        let defect = read(&text, 19_999).map_err(|no| no.defect);
        assert_eq!(defect, Err(Defect::TooDeep));
    }
}
