//! A JSON reader (RFC 8259), small and strict, for reading the structured-text
//! writer back: `text_serialize.rs`, which holds the writer to its own output,
//! and `text_format_fields.rs`, which pins the version-1 fields of every
//! committed fixture (`docs/design/structured-text.md`, FT-18.2). And the page
//! that shows every field the text model adds ([`every_field_page`]), which
//! `text_serialize.rs` reads back and `determinism.rs` fingerprints.
//!
//! Hand-written, like the writer, because the tree carries no JSON crate and
//! none is wanted. It is strict where the writer could go wrong — a trailing
//! comma, a raw control character, a bad escape, a lone surrogate, a number
//! RFC 8259 §6 does not allow — so that "it parsed" says something about the
//! writer before any value is compared.
//!
//! A number keeps its lexeme, the text the writer wrote ([`Json::Number`]):
//! a reader that holds a field byte for byte reads that, and [`Json::num`]
//! reads its value.
//!
//! # Why the allow
//!
//! Each test binary that takes this module compiles its own copy and uses a
//! different subset of it.

#![allow(
    dead_code,
    reason = "shared by several test binaries; each uses a different subset"
)]

/// A JSON value.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    /// A number, as its lexeme: RFC 8259 §6's grammar, checked.
    Number(String),
    String(String),
    Array(Vec<Json>),
    /// An object's members, in the order written.
    Object(Vec<(String, Json)>),
}

impl Json {
    /// The value of `key`, for an object holding it.
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(members) => members.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn str(&self) -> Option<&str> {
        match self {
            Json::String(s) => Some(s),
            _ => None,
        }
    }

    /// A number's value, read by the standard library from its lexeme.
    pub fn num(&self) -> Option<f64> {
        match self {
            Json::Number(lexeme) => lexeme.parse().ok(),
            _ => None,
        }
    }

    pub fn arr(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }
}

/// `text` as one JSON value, with nothing but white space after it.
pub fn parse(text: &str) -> Result<Json, String> {
    let mut parser = Parser {
        bytes: text.as_bytes(),
        at: 0,
    };
    let value = parser.value(0)?;
    parser.space();
    if parser.at != parser.bytes.len() {
        return Err(format!("trailing bytes at {}", parser.at));
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), String> {
        if self.peek() == Some(byte) {
            self.at += 1;
            Ok(())
        } else {
            Err(format!("expected {:?} at {}", char::from(byte), self.at))
        }
    }

    fn literal(&mut self, word: &str, value: Json) -> Result<Json, String> {
        if self.bytes.get(self.at..self.at + word.len()) == Some(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(format!("bad literal at {}", self.at))
        }
    }

    fn value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > 64 {
            return Err("nested too deep".to_string());
        }
        self.space();
        match self.peek() {
            Some(b'{') => {
                self.at += 1;
                let mut members = Vec::new();
                self.space();
                if self.peek() == Some(b'}') {
                    self.at += 1;
                    return Ok(Json::Object(members));
                }
                loop {
                    self.space();
                    let key = self.string()?;
                    self.space();
                    self.expect(b':')?;
                    let value = self.value(depth + 1)?;
                    members.push((key, value));
                    self.space();
                    match self.peek() {
                        Some(b',') => self.at += 1,
                        Some(b'}') => {
                            self.at += 1;
                            return Ok(Json::Object(members));
                        }
                        _ => return Err(format!("expected , or }} at {}", self.at)),
                    }
                }
            }
            Some(b'[') => {
                self.at += 1;
                let mut items = Vec::new();
                self.space();
                if self.peek() == Some(b']') {
                    self.at += 1;
                    return Ok(Json::Array(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    self.space();
                    match self.peek() {
                        Some(b',') => self.at += 1,
                        Some(b']') => {
                            self.at += 1;
                            return Ok(Json::Array(items));
                        }
                        _ => return Err(format!("expected , or ] at {}", self.at)),
                    }
                }
            }
            Some(b'"') => self.string().map(Json::String),
            Some(b't') => self.literal("true", Json::Bool(true)),
            Some(b'f') => self.literal("false", Json::Bool(false)),
            Some(b'n') => self.literal("null", Json::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(format!("unexpected byte at {}", self.at)),
        }
    }

    /// RFC 8259 §6's grammar, checked, the lexeme kept.
    fn number(&mut self) -> Result<Json, String> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        let digits = |p: &mut Parser<'_>| {
            let from = p.at;
            while matches!(p.peek(), Some(b'0'..=b'9')) {
                p.at += 1;
            }
            p.at - from
        };
        let int_start = self.at;
        let int = digits(self);
        if int == 0 || (int > 1 && self.bytes.get(int_start) == Some(&b'0')) {
            return Err(format!("bad integer part at {start}"));
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            if digits(self) == 0 {
                return Err(format!("bad fraction at {start}"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if digits(self) == 0 {
                return Err(format!("bad exponent at {start}"));
            }
        }
        let lexeme = std::str::from_utf8(&self.bytes[start..self.at]).map_err(|e| e.to_string())?;
        // The grammar admits only what the standard library reads, and a
        // lexeme it could not read is not a number this reader hands on.
        lexeme.parse::<f64>().map_err(|e| e.to_string())?;
        Ok(Json::Number(lexeme.to_string()))
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let digits = self
            .bytes
            .get(self.at..self.at + 4)
            .and_then(|d| std::str::from_utf8(d).ok())
            .ok_or_else(|| format!("short \\u escape at {}", self.at))?;
        let value = u32::from_str_radix(digits, 16).map_err(|e| e.to_string())?;
        self.at += 4;
        Ok(value)
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let Some(byte) = self.peek() else {
                return Err("unterminated string".to_string());
            };
            match byte {
                b'"' => {
                    self.at += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.at += 1;
                    let escape = self.peek().ok_or("unterminated escape")?;
                    self.at += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let first = self.hex4()?;
                            let code = if (0xD800..0xDC00).contains(&first) {
                                self.expect(b'\\')?;
                                self.expect(b'u')?;
                                let second = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&second) {
                                    return Err("unpaired surrogate".to_string());
                                }
                                0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
                            } else {
                                first
                            };
                            out.push(char::from_u32(code).ok_or("lone surrogate")?);
                        }
                        other => return Err(format!("bad escape \\{}", char::from(other))),
                    }
                }
                // §7: every control character must be escaped.
                0x00..=0x1F => return Err(format!("raw control byte at {}", self.at)),
                _ => {
                    // One whole UTF-8 sequence; the input is a `str`, so it is
                    // well formed and its length is in its first byte.
                    let len = match byte {
                        0x00..=0x7F => 1,
                        0xC0..=0xDF => 2,
                        0xE0..=0xEF => 3,
                        _ => 4,
                    };
                    let piece = self
                        .bytes
                        .get(self.at..self.at + len)
                        .and_then(|p| std::str::from_utf8(p).ok())
                        .ok_or_else(|| format!("bad UTF-8 at {}", self.at))?;
                    out.push_str(piece);
                    self.at += len;
                }
            }
        }
    }
}

/// The names a character's flags are written by, in their order
/// (`docs/design/structured-text.md`, "The format"); `inserted` follows them.
pub const CHAR_NAMES: [(tinker_pdf::CharFlags, &str); 8] = [
    (tinker_pdf::CharFlags::FILLED, "filled"),
    (tinker_pdf::CharFlags::STROKED, "stroked"),
    (tinker_pdf::CharFlags::BOLD, "bold"),
    (tinker_pdf::CharFlags::SYNTHETIC_BOLD, "synthetic-bold"),
    (tinker_pdf::CharFlags::CLIPPED, "clipped"),
    (tinker_pdf::CharFlags::CLIP_UNKNOWN, "clip-unknown"),
    (tinker_pdf::CharFlags::UNDERLINE, "underline"),
    (tinker_pdf::CharFlags::STRIKE_OUT, "strike-out"),
];

/// The names a vector block's flags are written by, in their order.
pub const VECTOR_NAMES: [(tinker_pdf::VectorFlags, &str); 9] = [
    (tinker_pdf::VectorFlags::FILLED, "filled"),
    (tinker_pdf::VectorFlags::STROKED, "stroked"),
    (tinker_pdf::VectorFlags::RECTANGLE, "rectangle"),
    (tinker_pdf::VectorFlags::RULE, "rule"),
    (tinker_pdf::VectorFlags::UNDERLINE, "underline"),
    (tinker_pdf::VectorFlags::STRIKE_OUT, "strike-out"),
    (tinker_pdf::VectorFlags::HIGHLIGHT, "highlight"),
    (tinker_pdf::VectorFlags::ARTIFACT, "artifact"),
    (tinker_pdf::VectorFlags::CLIP_UNKNOWN, "clip-unknown"),
];

/// A page showing every field the text model adds, with its paths or without
/// (`docs/design/structured-text.md`): every character flag and an inserted
/// space, spans whose language changes inside them, a block set left and every
/// kind of vector block, all drawn through `matrix`, the six numbers of a `cm`,
/// where one is given. Helvetica is `/F1` and Helvetica-Bold `/F2`, on a page
/// 500 by 300 points whose catalog states no language. `text_serialize.rs`
/// reads it back in each format and `determinism.rs` fingerprints it.
pub fn every_field_page(paths: bool, matrix: Option<&str>) -> Vec<u8> {
    let text = [
        // A highlight, painted before the text it covers, the colour put back.
        ("1 1 0 rg 18 238 52 16 re f 0 g", true),
        ("BT /F1 12 Tf 20 240 Td (marked) Tj ET", false),
        // A word underlined and one struck out, the rules after them.
        ("BT /F1 12 Tf 100 240 Td (under) Tj ET", false),
        ("100 237.5 30 1 re f", true),
        ("BT /F1 12 Tf 200 240 Td (struck) Tj ET", false),
        ("200 243 30 1 re f", true),
        // Stroked text, a thick stroke over the fill and a bold face.
        (
            "BT /F1 10 Tf 0.2 w 20 200 Td 2 Tr (thick) Tj 60 0 Td 1 Tr (hollow) Tj 0 Tr ET",
            false,
        ),
        ("BT /F2 12 Tf 200 200 Td (bold) Tj ET", false),
        // One word inside a rectangular clip and one outside it.
        (
            "q 300 150 60 40 re W n BT /F1 12 Tf 310 160 Td (in) Tj 100 0 Td (out) Tj ET Q",
            false,
        ),
        // A word, and a filled square, under a triangle's clip.
        (
            "q 20 100 m 140 100 l 80 160 l h W n BT /F1 12 Tf 50 110 Td (tri) Tj ET",
            false,
        ),
        ("70 125 10 10 re f", true),
        ("Q", false),
        // An inserted space: a gap of half an em with no space drawn.
        ("BT /F1 12 Tf 200 120 Td [(gap) -500 (here)] TJ ET", false),
        // A block of two lines set left, the languages changing inside
        // its spans: none, then German; French, then none, then the empty
        // tag.
        (
            "BT /F1 12 Tf 200 60 Td (one ) Tj /Span << /Lang (de) >> BDC (zwei) Tj EMC ET",
            false,
        ),
        (
            "BT /F1 12 Tf 200 46 Td /Span << /Lang (fr) >> BDC (trois ) Tj EMC (four ) Tj \
             /Span << /Lang () >> BDC (cinq) Tj EMC (longer) Tj ET",
            false,
        ),
        // A stroked rectangle, an artifact's rule and a filled curve.
        ("1 w 300 20 50 20 re S", true),
        ("/Artifact BMC 1 w 400 30 m 480 30 l S EMC", true),
        ("400 200 m 420 260 440 260 460 200 c f", true),
    ];
    let content: Vec<&str> = text
        .iter()
        .filter(|(_, path)| paths || !path)
        .map(|(piece, _)| *piece)
        .collect();
    let content = content.join("\n");
    let content = match matrix {
        Some(matrix) => format!("q {matrix} cm\n{content}\nQ"),
        None => content,
    };
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 300] \
         /Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> /Contents 4 0 R >>"
            .to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>"
            .to_owned(),
    ];
    let mut out = String::from("%PDF-1.7\n");
    for (index, object) in objects.iter().enumerate() {
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\n%%EOF\n",
        objects.len() + 1
    ));
    out.into_bytes()
}
