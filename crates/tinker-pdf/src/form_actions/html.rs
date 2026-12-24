//! The data of a form as those of an HTML form are sent (HTML 4.01, 17.13): escaped, in a URL
//! or in a body, or in a body of parts where a file is among them.

use std::borrow::Cow;
use std::fmt::Write;

use tinker_pdf_crypto::sha2::Sha256;

use crate::layout_text::TextEncoding;

/// The type of a body that is escaped (17.13.4.1).
pub(super) const URL_ENCODED: &str = "application/x-www-form-urlencoded";

/// One of the data: a name, and what is said of it.
pub(super) struct Entry<'a> {
    name: Cow<'a, str>,
    content: Content<'a>,
}

pub(super) enum Content<'a> {
    /// The name alone.
    Nothing,
    Text(Cow<'a, str>),
    File {
        /// What the file is called, without where it is.
        name: &'a str,
        data: Vec<u8>,
    },
}

impl<'a> Entry<'a> {
    pub(super) fn new(name: impl Into<Cow<'a, str>>, content: Content<'a>) -> Entry<'a> {
        Entry {
            name: name.into(),
            content,
        }
    }

    pub(super) fn is_file(&self) -> bool {
        matches!(self.content, Content::File { .. })
    }
}

/// The encoding that an action's `/CharSet` names, and UTF-8 where it names none.
///
/// It is one that an HTML form is sent in (the Encoding Standard, 4.3: *get an output
/// encoding*), which no UTF-16 is: UTF-8 stands for it.
pub(super) fn encoding_of(char_set: Option<&str>) -> TextEncoding {
    let label = char_set.map_or("utf-8", str::trim);
    // The two names of ISO 32000-2's that the standard has no label of.
    let label = match label.to_ascii_lowercase().as_str() {
        "bigfive" => "big5",
        "uhc" => "euc-kr",
        _ => label,
    };
    match TextEncoding::for_label(label) {
        Some(TextEncoding::Utf16Le | TextEncoding::Utf16Be) | None => TextEncoding::Utf8,
        Some(encoding) => encoding,
    }
}

/// `text` in `encoding`, its lines ended by a carriage return and a line feed (17.13.4), and
/// what the encoding has no character for as the reference to it that a page would have.
fn encoded(text: &str, encoding: TextEncoding) -> Vec<u8> {
    let mut held = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(c) = characters.next() {
        match c {
            '\r' | '\n' => {
                if c == '\r' && characters.peek() == Some(&'\n') {
                    characters.next();
                }
                held.push_str("\r\n");
            }
            c if encoding.holds(c) => held.push(c),
            c => {
                let _ = write!(held, "&#{};", u32::from(c));
            }
        }
    }
    encoding.encode(&held, false).0
}

/// The data in one line (17.13.4.1): a space is a plus sign, and any byte but a letter, a
/// digit or one of `*-._` is written by its number. A name that nothing is said of has no
/// equals sign after it.
pub(super) fn url_encoded(entries: &[Entry<'_>], encoding: TextEncoding) -> String {
    let mut out = String::new();
    let escaped = |out: &mut String, text: &str| {
        for byte in encoded(text, encoding) {
            match byte {
                b' ' => out.push('+'),
                b'*' | b'-' | b'.' | b'_' => out.push(char::from(byte)),
                byte if byte.is_ascii_alphanumeric() => out.push(char::from(byte)),
                byte => {
                    let _ = write!(out, "%{byte:02X}");
                }
            }
        }
    };
    for (at, entry) in entries.iter().enumerate() {
        if at > 0 {
            out.push('&');
        }
        escaped(&mut out, &entry.name);
        if let Content::Text(text) = &entry.content {
            out.push('=');
            escaped(&mut out, text);
        }
    }
    out
}

/// `url` with `data` for its query (17.13.3.4), after the one that it has and before its
/// fragment.
pub(super) fn with_query(url: &str, data: &str) -> String {
    let (url, fragment) = url.split_at(url.find('#').unwrap_or(url.len()));
    let mark = match url.split_once('?') {
        None => "?",
        Some((_, query)) if query.is_empty() || data.is_empty() => "",
        Some(_) => "&",
    };
    format!("{url}{mark}{data}{fragment}")
}

/// The data in parts, a file among them (17.13.4.2, RFC 7578): the type of the body, and the
/// body.
pub(super) fn multipart(entries: &[Entry<'_>], encoding: TextEncoding) -> (String, Vec<u8>) {
    // What would end a name in quotation marks, or its line, is written by its number.
    let quoted = |part: &mut Vec<u8>, name: &str| {
        part.push(b'"');
        for byte in encoded(name, encoding) {
            match byte {
                b'"' | b'\r' | b'\n' => part.extend_from_slice(format!("%{byte:02X}").as_bytes()),
                byte => part.push(byte),
            }
        }
        part.push(b'"');
    };
    let parts = entries.iter().map(|entry| {
        let mut part = b"Content-Disposition: form-data; name=".to_vec();
        quoted(&mut part, &entry.name);
        match &entry.content {
            Content::Nothing => part.extend_from_slice(b"\r\n\r\n"),
            Content::Text(text) => {
                part.extend_from_slice(b"\r\n\r\n");
                part.extend_from_slice(&encoded(text, encoding));
            }
            Content::File { name, data } => {
                part.extend_from_slice(b"; filename=");
                quoted(&mut part, name);
                part.extend_from_slice(b"\r\nContent-Type: application/octet-stream\r\n\r\n");
                part.extend_from_slice(data);
            }
        }
        part
    });
    let parts: Vec<Vec<u8>> = parts.collect();
    let boundary = boundary_of(&parts);
    let mut body = Vec::new();
    for part in &parts {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(part);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

/// What stands between `parts` (RFC 2046, 5.1.1), which none of them may have in it: a digest
/// of them all, so that the same data are sent the same.
fn boundary_of(parts: &[Vec<u8>]) -> String {
    let mut digest = Sha256::new();
    for part in parts {
        digest.update(part);
    }
    let digest = digest.finish();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text<'a>(name: &'a str, text: &'a str) -> Entry<'a> {
        Entry::new(name, Content::Text(text.into()))
    }

    /// 17.13.4.1: the lines of a text end alike however they were ended, and a name of which
    /// there is nothing is not one of an empty text.
    #[test]
    fn data_are_escaped() {
        let entries = [
            text("a b", "1\n2\r3\r\n4\n\r5"),
            Entry::new("n&=o", Content::Nothing),
            text("e", ""),
            text("*-._", "~!'()+\0\u{1F600}"),
        ];
        assert_eq!(
            url_encoded(&entries, TextEncoding::Utf8),
            "a+b=1%0D%0A2%0D%0A3%0D%0A4%0D%0A%0D%0A5&n%26%3Do&e=\
             &*-._=%7E%21%27%28%29%2B%00%F0%9F%98%80"
        );
        assert_eq!(url_encoded(&[], TextEncoding::Utf8), "");
    }

    /// The data are in the query of a URL, after what it has there and before the place in
    /// what it leads to.
    #[test]
    fn data_are_put_in_a_url() {
        for (url, expected) in [
            ("http://e.org/a", "http://e.org/a?x=1"),
            ("http://e.org/a?", "http://e.org/a?x=1"),
            ("http://e.org/a?b=2", "http://e.org/a?b=2&x=1"),
            ("http://e.org/a#p?q", "http://e.org/a?x=1#p?q"),
            ("http://e.org/a?b#p", "http://e.org/a?b&x=1#p"),
        ] {
            assert_eq!(with_query(url, "x=1"), expected);
        }
        assert_eq!(with_query("http://e.org/a?b=2", ""), "http://e.org/a?b=2");
    }

    /// RFC 7578: a part for each of the data, and what is between them is in none.
    #[test]
    fn data_are_sent_in_parts() {
        let file = |data: &[u8]| {
            let content = Content::File {
                name: "a\"b\n.txt",
                data: data.to_vec(),
            };
            [text("t\u{e9}", "x\ny"), Entry::new("f", content)]
        };
        let (kind, body) = multipart(&file(b"--\xFF\r\n"), TextEncoding::Utf8);
        let boundary = kind.strip_prefix("multipart/form-data; boundary=");
        let boundary = boundary.expect("a boundary");
        let expected = [
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"t\u{e9}\"\r\n\r\nx\r\ny\r\n\
                 --{boundary}\r\nContent-Disposition: form-data; name=\"f\"; \
                 filename=\"a%22b%0D%0A.txt\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
            b"--\xFF\r\n",
            format!("\r\n--{boundary}--\r\n").as_bytes(),
        ]
        .concat();
        assert_eq!(body, expected);
        let (other, _) = multipart(&file(b"--\xFE\r\n"), TextEncoding::Utf8);
        assert_ne!(kind, other);
    }
}
