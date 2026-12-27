//! A document as JSON (RFC 8259), with nothing of it lost: every object of the file with its
//! number and generation, the data of its streams, its trailer, and what its cross-reference says
//! of where each object is.
//!
//! Feature documentation: `docs/features/inspection.md`.
//!
//! JSON has five kinds of value and PDF nine (7.3), so which kind a value is of is told by how it
//! is written, and by nothing beside it:
//!
//! | PDF | JSON |
//! | --- | --- |
//! | null, a boolean | the same |
//! | an integer | a number without a point: `12` |
//! | a real | a number with one: `0.5`, `12.0` |
//! | a name | a string from its `/` on, spelled as 7.3.5 has it: `"/Type"`, `"/A#20B"` |
//! | a string between parentheses | a string between parentheses, a character for each byte, U+0000 to U+00FF: `"(Hello)"` |
//! | a string of digits | its digits between angle brackets: `"<48656C6C6F>"` |
//! | an array | an array |
//! | a dictionary | an object, its keys spelled as names: `{"/Type": "/Page"}` |
//! | a reference | a string: `"12 0 R"` |
//!
//! A stream is no value but an object of its own (7.3.8), whose data stands beside its dictionary.
//! Each number has the digits it takes to be read back as the very one.
//!
//! # A document, as JSON
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
//! #     page.text(b"F1", 12.0, 20.0, 150.0, "Water is 31.20.");
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::json_form::{to_json, JSON_FORM_VERSION, MAX_JSON_MULTIPLE};
//!
//! let json = to_json(&document)?;
//! // A program that reads it looks at the version of the form first.
//! assert!(json.contains(&format!("\"version\": {},", JSON_FORM_VERSION)));
//! assert!(json.contains("\"trailer\""));
//! // It is no longer than this for each byte of a file, which counts as a megabyte at the least.
//! assert!((json.len() as u64) < MAX_JSON_MULTIPLE << 20);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! One that is locked has none:
//!
//! ```
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
//! # let document = tinker_pdf::Document::open(std::fs::read(path)?)?;
//! use tinker_pdf::json_form::{to_json, JsonFormError};
//!
//! assert!(matches!(to_json(&document), Err(JsonFormError::Unreadable(_))));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::fmt;

use tinker_pdf_cos::{
    xref_sections, CosDocument, Dict, Name, ObjRef, Object, SectionKind, XrefEntry,
};

use crate::{Document, DocumentError, LadderLevel};

/// The number of this form of a document, which a change of it that a reader of the one before
/// would not follow makes another.
pub const JSON_FORM_VERSION: u32 = 1;

/// How many bytes of JSON a document has for each byte of its file.
///
/// A file of less than 1 MiB has as much as one of 1 MiB. Data is a third longer in JSON than in
/// the file, and what stands in an object stream is as much longer as Flate made it shorter, with
/// its number and its place beside it: a file of nothing but the smallest objects has sixty bytes
/// for each of its own. One that asks for more holds one byte a million times over, and is
/// refused, [`JsonFormError::TooLarge`].
///
/// | | Bytes of JSON for each of the file's |
/// | --- | --- |
/// | The most any fixture in this repository has | 4 |
/// | A 200-page comic archive | 2 |
/// | A 200-page fixed document | 2 |
/// | A 300-page reflowable book | 2 |
/// | **This cap** | **256** |
///
/// The last three are arithmetic, rounded up: pictures and content are streams, which base64
/// makes four thirds as long.
pub const MAX_JSON_MULTIPLE: u64 = 256;

/// The length that a shorter file is taken to have.
const LEAST_LENGTH: u64 = 1 << 20;

/// Why a document has no JSON.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum JsonFormError {
    /// It cannot be read: its strings and its streams would be said to be what they are not.
    Unreadable(DocumentError),
    /// It would have more than [`MAX_JSON_MULTIPLE`] bytes for each byte of the file.
    ///
    /// Remedy: look at the document: one that says so much in so few bytes may
    /// be made to exhaust its reader.
    TooLarge,
}

impl fmt::Display for JsonFormError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JsonFormError::Unreadable(why) => write!(f, "the document cannot be read: {why}"),
            JsonFormError::TooLarge => write!(
                f,
                "the document has more than {MAX_JSON_MULTIPLE} bytes of JSON for each of its file"
            ),
        }
    }
}

impl std::error::Error for JsonFormError {}

/// `document` as JSON: an object with
///
/// - `form`, `"tinker-pdf"`, and `version`, [`JSON_FORM_VERSION`];
/// - `pdf`, the version that the header states, or null, `length`, the bytes of the file, and
///   `encrypted` and `repaired`, whether its strings and streams were decrypted for this, and
///   whether its cross-reference did not lead to its objects, so that they were looked for;
/// - `trailer`, the dictionary that all its sections make together (7.5.6);
/// - `objects`, each an object with its number and generation, `object`, where it is, `offset`, or
///   `stream` and `index` where it is in an object stream (7.5.7), and its `value`. One that is a
///   stream has its dictionary for a value and its `data`, in base64 (RFC 4648) as the file has it
///   behind its filters; null where that cannot be read;
/// - `sections`, each section of the cross-reference as the file spells it, the newest first: its
///   `offset`, its `kind`, `table` or `stream`, its `trailer`, and its `entries`, each with its
///   `number` and with `offset` and `generation`, or `stream` and `index`, or, for a free one,
///   `next` and `generation`.
///
/// A document that was no PDF is the one it was written as.
///
/// # Errors
///
/// [`JsonFormError`]: a document that is encrypted and that nobody has authenticated, and one
/// whose JSON would be longer than there is a use for.
pub fn to_json(document: &Document) -> Result<String, JsonFormError> {
    let length = document.inner.bytes().len() as u64;
    let most = length.max(LEAST_LENGTH).saturating_mul(MAX_JSON_MULTIPLE);
    to_json_within(document, usize::try_from(most).unwrap_or(usize::MAX))
}

/// [`to_json`], which has `most` bytes at most.
fn to_json_within(document: &Document, most: usize) -> Result<String, JsonFormError> {
    document.readable().map_err(JsonFormError::Unreadable)?;
    let doc = &document.inner;
    let mut out = Writer {
        doc,
        out: String::with_capacity((doc.bytes().len() / 2 * 3).min(most)),
        most,
        is_over: false,
    };
    out.put("{\n\"form\": \"tinker-pdf\",\n\"version\": ");
    out.put(&JSON_FORM_VERSION.to_string());
    out.put(",\n\"pdf\": ");
    match doc.header_version() {
        Some(version) => out.text(&version),
        None => out.put("null"),
    }
    out.put(&format!(",\n\"length\": {}", doc.bytes().len()));
    let is_repaired = doc.ladder_level() != LadderLevel::Trust;
    for (name, is) in [
        ("encrypted", document.is_encrypted()),
        ("repaired", is_repaired),
    ] {
        out.put(&format!(",\n\"{name}\": {is}"));
    }
    out.put(",\n\"trailer\": ");
    out.dict(doc.trailer());
    out.put(",\n\"objects\": [");
    let mut is_first = true;
    for (num, entry) in doc.xref().iter() {
        if out.is_over {
            break;
        }
        if !matches!(entry, XrefEntry::Free { .. }) {
            out.apart(&mut is_first);
            out.object(num, entry);
        }
    }
    out.put("\n],\n\"sections\": [");
    let mut is_first = true;
    let sections = match out.is_over {
        true => None,
        // An entry has more characters than this in any form.
        false => xref_sections(doc, most / 32),
    };
    out.is_over |= sections.is_none();
    for section in sections.into_iter().flatten() {
        out.apart(&mut is_first);
        let kind = match section.kind {
            SectionKind::Table => "table",
            SectionKind::Stream => "stream",
        };
        let at = section.offset;
        out.put(&format!(
            "{{\"offset\": {at}, \"kind\": \"{kind}\", \"trailer\": "
        ));
        out.dict(&section.trailer);
        out.put(", \"entries\": [");
        let mut is_first = true;
        for (num, entry) in section.entries {
            out.apart(&mut is_first);
            out.put(&format!("{{\"number\": {num}, {}}}", place(entry)));
        }
        out.put("\n]}");
    }
    out.put("\n]\n}\n");
    match out.is_over {
        true => Err(JsonFormError::TooLarge),
        false => Ok(out.out),
    }
}

/// Where an object is, as its entry says.
fn place(entry: XrefEntry) -> String {
    match entry {
        XrefEntry::Offset { offset, gen } => {
            format!("\"offset\": {offset}, \"generation\": {gen}")
        }
        XrefEntry::InStream { stream_num, idx } => {
            format!("\"stream\": {stream_num}, \"index\": {idx}")
        }
        XrefEntry::Free { next, gen } => format!("\"next\": {next}, \"generation\": {gen}"),
    }
}

struct Writer<'a> {
    doc: &'a CosDocument,
    out: String,
    /// How many bytes it may have.
    most: usize,
    /// Whether it was to have more: nothing is added to it then.
    is_over: bool,
}

impl Writer<'_> {
    fn put(&mut self, text: &str) {
        self.is_over |= text.len() > self.most.saturating_sub(self.out.len());
        if !self.is_over {
            self.out.push_str(text);
        }
    }

    /// Sets one item of a list off from the one before it, each on a line of its own.
    fn apart(&mut self, is_first: &mut bool) {
        self.put(if *is_first { "\n" } else { ",\n" });
        *is_first = false;
    }

    fn object(&mut self, num: u32, entry: XrefEntry) {
        let (gen, place) = match entry {
            XrefEntry::Offset { offset, gen } => (gen, format!("\"offset\": {offset}")),
            entry => (0, place(entry)),
        };
        self.put(&format!(
            "{{\"object\": \"{num} {gen} R\", {place}, \"value\": "
        ));
        let object = ObjRef::new(num, gen);
        let value = self.doc.get(object).ok();
        match value.as_deref() {
            Some(value) => self.value(value),
            // A slot that the cross-reference has and the file does not.
            None => self.put("null"),
        }
        let is_stream = value.is_some_and(|value| value.as_stream().is_some());
        if is_stream && !self.is_over {
            self.put(", \"data\": ");
            match self.doc.stream_raw(object) {
                Ok(data) => {
                    self.put("\"");
                    // Three bytes at a time are four characters, and so is any number of threes.
                    for data in data.chunks(3 << 10) {
                        self.put(&crate::svg_out::base64(data));
                    }
                    self.put("\"");
                }
                Err(_) => self.put("null"),
            }
        }
        self.put("}");
    }

    /// `value`, which nests no deeper than the reader has one nest
    /// ([`tinker_pdf_cos::limits::MAX_NEST_DEPTH`]).
    fn value(&mut self, value: &Object) {
        if self.is_over {
            return;
        }
        match value {
            Object::Null => self.put("null"),
            Object::Bool(is) => self.put(if *is { "true" } else { "false" }),
            Object::Int(number) => self.put(&number.to_string()),
            // Both are digits and a point, as a file has them.
            Object::Real(_) => {
                let spelled = self.spelled(value);
                self.put(&spelled);
            }
            Object::Name(name) => self.name(*name),
            Object::Ref(to) => self.text(&to.to_string()),
            Object::String(string) if string.hex => {
                let spelled = self.spelled(value);
                self.text(&spelled);
            }
            Object::String(string) => {
                let bytes = string.bytes.iter().map(|byte| char::from(*byte));
                let text: String = std::iter::once('(').chain(bytes).chain([')']).collect();
                self.text(&text);
            }
            Object::Array(items) => {
                self.put("[");
                for (at, item) in items.iter().enumerate() {
                    if at > 0 {
                        self.put(", ");
                    }
                    self.value(item);
                }
                self.put("]");
            }
            Object::Dict(dict) => self.dict(dict),
            Object::Stream(stream) => self.dict(&stream.dict),
        }
    }

    fn dict(&mut self, dict: &Dict) {
        self.put("{");
        for (at, (key, value)) in dict.iter().enumerate() {
            if at > 0 {
                self.put(", ");
            }
            self.name(*key);
            self.put(": ");
            self.value(value);
        }
        self.put("}");
    }

    /// A name, by the characters a file spells it with.
    fn name(&mut self, name: Name) {
        let mut spelled = Vec::new();
        let bytes = self.doc.name_bytes(name);
        tinker_pdf_cos::write::write_name(&mut spelled, bytes.as_deref().unwrap_or_default());
        self.text(&String::from_utf8_lossy(&spelled));
    }

    /// `value` as a file spells it, which is in ASCII.
    fn spelled(&self, value: &Object) -> String {
        let mut out = Vec::new();
        tinker_pdf_cos::write::write_object_line(&mut out, value, self.doc.names_table());
        String::from_utf8_lossy(&out).into_owned()
    }

    /// `text` as a string of JSON's (RFC 8259, 7).
    fn text(&mut self, text: &str) {
        self.put("\"");
        let mut rest = text;
        while let Some(at) = rest.find(|c: char| matches!(c, '"' | '\\') || c < ' ') {
            let (plain, special) = rest.split_at(at);
            self.put(plain);
            let mut special = special.chars();
            match special.next() {
                Some('\n') => self.put("\\n"),
                Some('\r') => self.put("\\r"),
                Some('\t') => self.put("\\t"),
                Some(c @ ('"' | '\\')) => self.put(if c == '"' { "\\\"" } else { "\\\\" }),
                Some(c) => self.put(&format!("\\u{:04X}", u32::from(c))),
                None => {}
            }
            rest = special.as_str();
            if self.is_over {
                return;
            }
        }
        self.put(rest);
        self.put("\"");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A document has no more JSON than it is let have**, and is refused where it has more,
    /// whether what does not fit is a value, a stream's data or a section: at one byte less than
    /// it has, at half of them and at none. What it has is all there otherwise.
    #[test]
    fn a_document_of_more_json_than_there_is_room_for_is_refused() {
        let bytes: &[u8] = include_bytes!("../../../testdata/annotations.pdf");
        let document = Document::open(bytes.to_vec()).expect("it opens");
        let whole = to_json(&document).expect("it is short");
        assert_eq!(to_json_within(&document, whole.len()).as_ref(), Ok(&whole));
        for most in (0..whole.len()).step_by(97).chain([whole.len() - 1]) {
            let refused = to_json_within(&document, most);
            assert_eq!(refused, Err(JsonFormError::TooLarge), "{most}");
        }
        let told = JsonFormError::TooLarge.to_string();
        assert!(told.contains("256 bytes"), "{told}");
    }
}
