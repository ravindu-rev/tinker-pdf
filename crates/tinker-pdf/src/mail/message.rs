//! A message read into what it says and what it carries: the fields at its head (RFC
//! 5322) and the tree of parts that MIME has its body be (RFC 2045, RFC 2046).
//!
//! One thing refuses: bytes that begin with no field are no message. A message is
//! written by strangers and mended by every server on its way, so whatever else is out
//! of order is read as the RFCs have a reader take it, or as it stands, and what cannot
//! be read at all is carried as it came.

use std::borrow::Cow;

use tinker_pdf_cos::Date;

use super::coding::{self, characters, hexadecimal, Defects};
use crate::cbz::{image_format, ImageFormat};
use crate::standalone::TranslationDefect;
use crate::DocumentLimits;

/// How deep the parts of a mail are followed: a message in a message is a level, and so
/// are the parts of a part that has some.
///
/// | | Levels |
/// | --- | --- |
/// | The most any fixture in this repository spends | 33 (the message built past this cap) |
/// | A message forwarded ten times over, each with a text, markup and its pictures | 23 |
/// | A message with markup, its pictures and files | 3 |
/// | **This cap** | **32** |
///
/// What bounds it is the reader's own stack, a call to a level, and that a part is read
/// through at each. What is deeper is not lost: a part at the cap is attached as the
/// file it is ([`TranslationDefect::NestingTooDeep`]).
///
/// Reachable: 33 boundaries, one in the other.
/// `mail/tests.rs`'s `a_part_that_is_too_deep_is_a_file` writes them.
///
/// A message of one part in another, one level deeper than is read: the last is
/// a file of the document, and nothing of it is lost.
///
/// ```
/// use tinker_pdf::standalone::TranslationDefect;
/// use tinker_pdf::{ArchiveWarning, Document, OpenOptions, MAX_MAIL_NESTING};
///
/// let mut mail = String::from("Subject: The order\r\n");
/// for level in 0..=MAX_MAIL_NESTING {
///     mail += &format!("Content-Type: multipart/mixed; boundary=b{level}\r\n\r\n--b{level}\r\n");
/// }
/// mail += "\r\nTen sacks of flour\r\n";
/// let document = Document::open_mail(mail.into_bytes(), &OpenOptions::default())?;
/// assert_eq!(document.attachments().len(), 1);
/// let report = document.archive().ok_or("a report")?;
/// let ArchiveWarning::Translation { defect, .. } = &report.warnings()[0] else {
///     return Err("a part is too deep".into());
/// };
/// assert_eq!(*defect, TranslationDefect::NestingTooDeep);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const MAX_MAIL_NESTING: usize = 32;

/// How many parts of one mail are read, of every depth, those that have parts of their
/// own among them.
///
/// | | Parts |
/// | --- | --- |
/// | The most any fixture in this repository spends | 1 001 (the message built past this cap) |
/// | A digest of a mailing list's day, a hundred messages of three parts each | 401 |
/// | A message with markup, its pictures and files | 10 |
/// | **This cap** | **1 000** |
///
/// A part is five bytes of a message and a boundary, and on the page it is a block of
/// its own or a file in a tree that is written again for each. Those past the cap are
/// left out and counted ([`TranslationDefect::PartsLeftOut`]).
///
/// Reachable: `mail/tests.rs`'s `parts_past_the_cap_are_counted` writes one more.
///
/// What is told of a mail that has more of them:
///
/// ```
/// use tinker_pdf::standalone::TranslationDefect;
/// use tinker_pdf::{ArchiveWarning, Document, OpenOptions, MAX_MAIL_PARTS};
///
/// let mut mail = String::from("Content-Type: multipart/mixed; boundary=b\r\n");
/// mail += &"\r\n--b\r\n\r\nx".repeat(MAX_MAIL_PARTS + 4);
/// let document = Document::open_mail(mail.into_bytes(), &OpenOptions::default())?;
/// let report = document.archive().ok_or("a report")?;
/// // The message is a part itself.
/// let defect = TranslationDefect::PartsLeftOut;
/// let left_out = ArchiveWarning::Translation { item: String::new(), defect, count: 5 };
/// assert_eq!(report.warnings(), [left_out]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const MAX_MAIL_PARTS: usize = 1_000;

/// How often a text may go from one depth of quotation to another before it is shown as
/// the lines it came in: a block of its own is made for each.
const MOST_QUOTATIONS: usize = 10_000;

/// How many parameters of a field are read, each piece of one that is written in pieces
/// among them.
const MOST_PARAMETERS: usize = 1_000;

/// The fields of a message that are shown, in the order they are, and whether each is of
/// names and addresses.
const SHOWN: [(&str, bool); 8] = [
    ("From", true),
    ("Sender", true),
    ("Reply-To", true),
    ("To", true),
    ("Cc", true),
    ("Bcc", true),
    ("Date", false),
    ("Subject", false),
];

/// All that a message came to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Message {
    pub(super) mail: Mail,
    pub(super) files: Vec<File>,
    pub(super) defects: Defects,
}

/// A message, the one that was opened or one in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Mail {
    /// Where it is among the parts, and nothing for the one that was opened.
    pub(super) section: String,
    /// What stands at its head: each field's name, and what it says.
    pub(super) fields: Vec<(&'static str, String)>,
    /// What is shown of its body, in order.
    pub(super) shown: Vec<Shown>,
    /// Which of the files are its own, and of no message in it.
    pub(super) files: Vec<usize>,
}

impl Mail {
    /// What the field of that name says, where the message has it.
    pub(super) fn field(&self, name: &str) -> Option<&str> {
        let mut fields = self.fields.iter();
        let found = fields.find(|(known, _)| *known == name);
        found.map(|(_, said)| said.as_str())
    }
}

/// Something of a message's body that a page shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Shown {
    Text(Text),
    /// Markup: in UTF-8 behind its mark where the message says what it is in, and else
    /// as it came.
    Markup(Vec<u8>),
    /// The picture that a file is, by its place among them.
    Picture(usize),
    /// A message in it.
    Message(Mail),
}

/// A text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Text {
    /// Whether its lines are there to be laid out anew (RFC 3676), and are its
    /// paragraphs by now; else each is a line as it was typed.
    pub(super) is_flowed: bool,
    /// Its lines, in stretches that are quoted as deep, with how deep.
    pub(super) stretches: Vec<(usize, String)>,
}

impl Text {
    /// One whose lines are as they were typed, quotations and all.
    pub(super) fn typed(text: String) -> Text {
        Text {
            is_flowed: false,
            stretches: vec![(0, text)],
        }
    }
}

/// A part that is a file: attached, or asked for by the markup beside it, or shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct File {
    /// What it calls itself: the last of the names on a path. None where it says none.
    pub(super) name: Option<String>,
    /// Where it is among the parts: `2.1` is the first part of the second.
    pub(super) section: String,
    /// Its media type, in lower case.
    pub(super) mime: String,
    pub(super) description: Option<String>,
    pub(super) created: Option<Date>,
    pub(super) modified: Option<Date>,
    /// What markup asks for it by behind a `cid:` (RFC 2392).
    pub(super) id: Option<String>,
    /// Whether the message says that it is attached, and is no part of its text.
    pub(super) is_attached: bool,
    /// Its bytes, as they were before they were written to be sent.
    pub(super) data: Vec<u8>,
}

/// Reads an Internet Message; `None` where the bytes begin with no field of one.
pub(super) fn read(bytes: &[u8], limits: &DocumentLimits) -> Option<Message> {
    let bytes = after_envelope(bytes);
    field(line(bytes).0)?;
    let mut reader = Reader {
        most: limits.formats.max_mail_parts,
        deepest: limits.formats.max_mail_nesting,
        ..Reader::default()
    };
    let mail = reader.message(bytes, "", 0);
    Some(Message {
        mail,
        files: reader.files,
        defects: reader.defects,
    })
}

/// A message without what may stand before it: blank lines, and the line that a file of
/// many messages has in front of each, which begins `From ` and has no colon there.
fn after_envelope(bytes: &[u8]) -> &[u8] {
    let start = bytes.iter().position(|b| !matches!(b, b'\r' | b'\n'));
    let bytes = bytes.get(start.unwrap_or(0)..).unwrap_or_default();
    match bytes.starts_with(b"From ") {
        true => line(bytes).1,
        false => bytes,
    }
}

/// The first line of `bytes`, without its end, and what follows that.
fn line(bytes: &[u8]) -> (&[u8], &[u8]) {
    let Some(at) = bytes.iter().position(|&b| b == b'\n') else {
        return (bytes, &[]);
    };
    let (line, rest) = bytes.split_at(at);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    (line, rest.get(1..).unwrap_or_default())
}

/// A line that begins a field (RFC 5322 2.2): its name, which is of printable ASCII, and
/// what stands behind the colon.
fn field(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let colon = line.iter().position(|&b| b == b':')?;
    let (name, value) = line.split_at(colon);
    let name = name.trim_ascii_end();
    let is_name = !name.is_empty() && name.iter().all(u8::is_ascii_graphic);
    is_name.then_some((name, value.get(1..)?))
}

/// An entity (RFC 2045 2.4): a message or a part of one.
struct Entity<'m> {
    whole: &'m [u8],
    header: &'m [u8],
    body: &'m [u8],
}

impl<'m> Entity<'m> {
    /// Finds where the header ends: at the first blank line, or at a line that neither
    /// begins a field nor goes on with one, which is of a body whose blank line was lost.
    fn read(bytes: &'m [u8]) -> Entity<'m> {
        let mut rest = bytes;
        let mut has_field = false;
        loop {
            let (first, after) = line(rest);
            let goes_on = has_field && is_folded(first);
            if first.is_empty() || !(goes_on || field(first).is_some()) {
                return Entity {
                    whole: bytes,
                    header: bytes.get(..bytes.len() - rest.len()).unwrap_or_default(),
                    body: if first.is_empty() { after } else { rest },
                };
            }
            has_field = true;
            rest = after;
        }
    }

    /// What each field of that name says, one that goes on over lines as one (RFC 5322
    /// 2.2.3).
    fn all<'e>(&'e self, name: &'e str) -> impl Iterator<Item = Cow<'m, [u8]>> + 'e {
        let mut rest = self.header;
        std::iter::from_fn(move || loop {
            if rest.is_empty() {
                return None;
            }
            let (first, after) = line(rest);
            rest = after;
            let Some((known, value)) = field(first).filter(|_| !is_folded(first)) else {
                continue;
            };
            if !known.eq_ignore_ascii_case(name.as_bytes()) {
                continue;
            }
            let mut value = Cow::Borrowed(value);
            loop {
                let (next, after) = line(rest);
                if !is_folded(next) {
                    return Some(value);
                }
                value.to_mut().extend_from_slice(next);
                rest = after;
            }
        })
    }

    /// What the first of them says.
    fn field(&self, name: &str) -> Option<Cow<'m, [u8]>> {
        self.all(name).next()
    }
}

/// Whether a line goes on with the field above it.
fn is_folded(line: &[u8]) -> bool {
    matches!(line.first(), Some(b' ' | b'\t'))
}

/// A field of MIME's (RFC 2045 5.1, RFC 2183 2): a value, and parameters by their
/// names, both without the comments and the quotes they may be written with.
#[derive(Default)]
struct Stated {
    value: String,
    parameters: Vec<(String, Vec<u8>)>,
}

impl Stated {
    fn read(text: &[u8]) -> Stated {
        let mut rest = text;
        let lower = |name: Vec<u8>| String::from_utf8_lossy(&name).to_ascii_lowercase();
        let value = lower(taken(&mut rest, b";", false));
        let mut parameters = Vec::new();
        while let Some(after) = rest.strip_prefix(b";") {
            if parameters.len() == MOST_PARAMETERS {
                break;
            }
            rest = after;
            let name = lower(taken(&mut rest, b";=", false));
            let Some(after) = rest.strip_prefix(b"=") else {
                continue;
            };
            rest = after;
            // A bracket in the name of a file that is written without quotes begins no
            // comment.
            let is_a_name = name.starts_with("filename") || name.starts_with("name");
            parameters.push((name, taken(&mut rest, b";", is_a_name)));
        }
        Stated { value, parameters }
    }

    /// A parameter as its bytes.
    fn raw(&self, name: &str) -> Option<&[u8]> {
        let mut parameters = self.parameters.iter();
        let found = parameters.find(|(known, _)| known == name);
        found.map(|(_, value)| value.as_slice())
    }

    /// A parameter as text. One that is written in pieces, or with the name of its
    /// encoding, or both (RFC 2231), is it before one that is written plainly, which may
    /// be of the words that RFC 2047 has for other fields and many a writer puts here.
    fn text(&self, name: &str, defects: &mut Defects) -> Option<String> {
        let mut pieces: Vec<(usize, bool, &[u8])> = Vec::new();
        for (known, value) in &self.parameters {
            let mark = known.strip_prefix(name).and_then(|m| m.strip_prefix('*'));
            let (place, is_encoded) = match mark {
                None => continue,
                // `name*` is all of it, and `name*0*` its first piece.
                Some("") => (Some(0), true),
                Some(mark) => match mark.strip_suffix('*') {
                    Some(place) => (place.parse().ok(), true),
                    None => (mark.parse().ok(), false),
                },
            };
            pieces.extend(place.map(|place| (place, is_encoded, value.as_slice())));
        }
        if pieces.is_empty() {
            return self.raw(name).map(|value| words(value, defects));
        }
        crate::sort::by_key(&mut pieces, |piece| piece.0);
        let mut bytes = Vec::new();
        let mut charset = None;
        for (at, &(place, is_encoded, piece)) in pieces.iter().enumerate() {
            // They count up from nought without a gap (3).
            if place != at {
                break;
            }
            let mut piece = piece;
            if at == 0 && is_encoded {
                // The encoding, a language, and what is said.
                let mut marks = piece.iter().enumerate().filter(|(_, &b)| b == b'\'');
                if let (Some((first, _)), Some((second, _))) = (marks.next(), marks.next()) {
                    charset = piece.get(..first).map(String::from_utf8_lossy);
                    piece = piece.get(second + 1..).unwrap_or_default();
                }
            }
            match is_encoded {
                true => percent_decoded(piece, &mut bytes),
                false => bytes.extend_from_slice(piece),
            }
        }
        Some(characters(&bytes, charset.as_deref(), defects))
    }
}

/// What stands in `rest` up to the first of `ends`, or to its end: a quoted string as
/// what is in it (RFC 5322 3.2.4), and comments (3.2.2) and the white space round it all
/// left out.
fn taken(rest: &mut &[u8], ends: &[u8], keeps_brackets: bool) -> Vec<u8> {
    let mut out = Vec::new();
    // How long it is without the white space at its end.
    let mut kept = 0;
    while let Some((&byte, after)) = rest.split_first() {
        match byte {
            b'"' => {
                *rest = quoted(after, &mut out);
                kept = out.len();
                continue;
            }
            b'(' if !keeps_brackets => {
                *rest = past_comment(after);
                continue;
            }
            _ if ends.contains(&byte) => break,
            b' ' | b'\t' if kept == 0 => {}
            b' ' | b'\t' => out.push(byte),
            _ => {
                out.push(byte);
                kept = out.len();
            }
        }
        *rest = after;
    }
    out.truncate(kept);
    out
}

/// Writes what a quoted string holds, and gives what follows its closing quote. A
/// backslash stands before a character that needs one, and else is a character of its
/// own, as on a path of a system that has them there.
fn quoted<'t>(text: &'t [u8], out: &mut Vec<u8>) -> &'t [u8] {
    let mut rest = text;
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        match (byte, after.first()) {
            (b'"', _) => break,
            (b'\\', Some(&next @ (b'"' | b'\\'))) => {
                out.push(next);
                rest = after.get(1..).unwrap_or_default();
            }
            _ => out.push(byte),
        }
    }
    rest
}

/// What follows the comment that `text` is in, which may have comments in it.
fn past_comment(text: &[u8]) -> &[u8] {
    let mut depth = 1usize;
    let mut rest = text;
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        match byte {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'\\' => rest = after.get(1..).unwrap_or_default(),
            _ => {}
        }
        if depth == 0 {
            break;
        }
    }
    rest
}

/// Writes `text` with each `%` and two hexadecimal digits the byte they are.
fn percent_decoded(text: &[u8], out: &mut Vec<u8>) {
    let mut rest = text;
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        match hexadecimal(after).filter(|_| byte == b'%') {
            Some(value) => {
                out.push(value);
                rest = after.get(2..).unwrap_or_default();
            }
            None => out.push(byte),
        }
    }
}

/// The *Content-ID* that a `cid:` names, its escapes undone (RFC 2392 2).
pub(super) fn content_id(reference: &str) -> String {
    let mut bytes = Vec::with_capacity(reference.len());
    percent_decoded(reference.as_bytes(), &mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The text of a field, as a reader sees it: its encoded words decoded (RFC 2047), with
/// no space between two that stand beside each other (6.2), and its white space a
/// space.
///
/// Two of one encoding are decoded together: a writer that cuts a text by its bytes
/// leaves a character half in one and half in the next.
fn words(raw: &[u8], defects: &mut Defects) -> String {
    let mut out = String::new();
    // The words that are not decoded yet, and what they are in.
    let mut held: Option<(String, Vec<u8>)> = None;
    // Behind the last place that one ends no other does, however many begin.
    let last_end = raw.windows(2).rposition(|pair| pair == b"?=").unwrap_or(0);
    let mut plain = 0;
    let mut at = 0;
    while let Some(found) = raw.get(at..).and_then(|rest| position(rest, b"=?")) {
        let start = at + found;
        let Some((charset, bytes, end)) = word(raw, start, last_end) else {
            at = start + 2;
            continue;
        };
        let between = raw.get(plain..start).unwrap_or_default();
        let is_beside = held.is_some() && between.trim_ascii().is_empty();
        let is_more = |(known, _): &(String, Vec<u8>)| known.eq_ignore_ascii_case(&charset);
        match held.as_mut().filter(|held| is_beside && is_more(held)) {
            Some((_, before)) => before.extend_from_slice(&bytes),
            None => {
                if let Some((charset, bytes)) = held.replace((charset, bytes)) {
                    out.push_str(&characters(&bytes, Some(&charset), defects));
                }
                if !is_beside {
                    out.push_str(&characters(between, None, defects));
                }
            }
        }
        plain = end;
        at = end;
    }
    if let Some((charset, bytes)) = held {
        out.push_str(&characters(&bytes, Some(&charset), defects));
    }
    let rest = raw.get(plain..).unwrap_or_default();
    out.push_str(&characters(rest, None, defects));
    let is_text = |c: &char| !c.is_control() || c.is_whitespace();
    let out: String = out.chars().filter(is_text).collect();
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The encoded word (RFC 2047 2) that begins at `start` of `raw`: the name of its
/// encoding, its bytes, and where it ends, which is no later than `last_end` and its
/// two characters. A language behind the name (RFC 2231 5) is left out.
fn word(raw: &[u8], start: usize, last_end: usize) -> Option<(String, Vec<u8>, usize)> {
    let charset_at = start + 2;
    let rest = raw.get(charset_at..)?;
    let charset = rest.get(
        ..rest
            .iter()
            .position(|&b| !b.is_ascii_graphic() || b == b'?')?,
    )?;
    let coding_at = charset_at + charset.len();
    let text_at = coding_at + 3;
    let coded = |bytes: fn(&[u8]) -> Vec<u8>| {
        let text = raw.get(text_at..last_end + 2)?;
        let text = text.get(..position(text, b"?=")?)?;
        Some((bytes(text), text_at + text.len() + 2))
    };
    let (bytes, end) = match raw.get(coding_at..text_at)? {
        _ if charset.is_empty() => return None,
        b"?B?" | b"?b?" => coded(|text| coding::base64(text).0)?,
        b"?Q?" | b"?q?" => coded(coding::q)?,
        _ => return None,
    };
    let charset = charset.split(|&b| b == b'*').next().unwrap_or_default();
    Some((String::from_utf8_lossy(charset).into_owned(), bytes, end))
}

fn position(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|at| at == needle)
}

/// The text of a field of names and addresses: [`words`], without the quotes round a
/// name, which are there for its commas.
fn names(raw: &[u8], defects: &mut Defects) -> String {
    let mut plain = Vec::with_capacity(raw.len());
    let mut rest = raw;
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        match byte {
            b'"' => rest = quoted(after, &mut plain),
            _ => plain.push(byte),
        }
    }
    words(&plain, defects)
}

/// A number of digits and of nothing else.
fn number<T: std::str::FromStr>(text: &str) -> Option<T> {
    let is_digits = text.bytes().all(|b| b.is_ascii_digit());
    text.parse().ok().filter(|_| is_digits)
}

/// A date and a time (RFC 5322 3.3, and the years and zones of 4.3).
pub(super) fn date(text: &str) -> Option<Date> {
    let text = text.split_once(',').map_or(text, |(_, rest)| rest);
    let mut fields = text.split_ascii_whitespace();
    let day: u8 = number(fields.next()?)?;
    let month = fields.next()?.get(..3)?.to_ascii_lowercase();
    let months = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let month = months.iter().zip(1..).find(|(name, _)| **name == month)?.1;
    let written = fields.next()?;
    let year: i32 = number(written)?;
    let year = match (written.len(), year) {
        (2, 0..=49) => year + 2_000,
        (2 | 3, _) => year + 1_900,
        _ => year,
    };
    let mut clock = fields.next()?.split(':').map(number::<u8>);
    let (hour, minute) = (clock.next()??, clock.next()??);
    let second = clock.next().unwrap_or(Some(0))?;
    let is_a_day = (1..=31).contains(&day) && (0..=9_999).contains(&year);
    let is_a_time = hour < 24 && minute < 60 && second <= 60;
    (is_a_day && is_a_time).then(|| Date {
        year,
        month,
        day,
        hour,
        minute,
        // A PDF's dates have no leap second.
        second: second.min(59),
        utc_offset_minutes: fields.next().and_then(zone),
    })
}

/// How far a zone is from Universal Time, in minutes; `None` where it says that it does
/// not know.
fn zone(text: &str) -> Option<i32> {
    let known = [
        ("UT", 0),
        ("GMT", 0),
        ("UTC", 0),
        ("EST", -5),
        ("EDT", -4),
        ("CST", -6),
        ("CDT", -5),
        ("MST", -7),
        ("MDT", -6),
        ("PST", -8),
        ("PDT", -7),
    ];
    if let Some((_, hours)) = known.iter().find(|(name, _)| *name == text) {
        return Some(hours * 60);
    }
    let (sign, digits) = match text.split_at_checked(1)? {
        ("+", digits) => (1, digits),
        ("-", digits) if digits != "0000" => (-1, digits),
        _ => return None,
    };
    let offset: i32 = number(digits).filter(|_| digits.len() == 4)?;
    let (hours, minutes) = (offset / 100, offset % 100);
    (hours < 24 && minutes < 60).then_some(sign * (hours * 60 + minutes))
}

/// The parts between the lines that `boundary` makes (RFC 2046 5.1.1), each without the
/// end of the line in front of the next of them, which is that one's. What stands
/// before the first is nobody's, and nor is what stands behind the one that says it is
/// the last.
fn between<'m>(body: &'m [u8], boundary: &[u8]) -> Vec<&'m [u8]> {
    let mut parts = Vec::new();
    let mut open: Option<usize> = None;
    let mut at = 0;
    while at < body.len() {
        let (line, after) = line(body.get(at..).unwrap_or_default());
        let next = body.len() - after.len();
        let mark = line
            .strip_prefix(b"--")
            .and_then(|l| l.strip_prefix(boundary));
        let is_last = mark.is_some_and(|mark| mark.starts_with(b"--"));
        // White space behind it was put there on the way.
        if is_last || mark.is_some_and(|mark| mark.trim_ascii().is_empty()) {
            if let Some(from) = open.take() {
                let part = body.get(from..at).unwrap_or_default();
                let part = part.strip_suffix(b"\n").unwrap_or(part);
                parts.push(part.strip_suffix(b"\r").unwrap_or(part));
            }
            if is_last {
                return parts;
            }
            open = Some(next);
        }
        at = next;
    }
    // A message that was cut off has its last part as far as it goes.
    parts.extend(open.and_then(|from| body.get(from..)));
    parts
}

/// The boundary of a body whose field does not say it: that of the first line which
/// looks like one.
fn found_boundary(body: &[u8]) -> Option<&[u8]> {
    let mut rest = body;
    while !rest.is_empty() {
        let (line, after) = line(rest);
        let boundary = line.strip_prefix(b"--").map(<[u8]>::trim_ascii_end);
        if let Some(boundary) = boundary.filter(|boundary| !boundary.is_empty()) {
            return Some(boundary);
        }
        rest = after;
    }
    None
}

/// The last of the names that a file's is a path of (RFC 2183 2.3): where it was on
/// another's disk is no business of a reader's, and no place to write it to. Characters
/// that steer a machine are left out, and those that have what follows them be read
/// backwards, behind which a name ends otherwise than it seems to. `None` where that
/// leaves none, or a name for a folder.
fn last_name(name: &str) -> Option<String> {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let steers =
        |c: &char| c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    let last: String = last.chars().filter(|c| !steers(c)).collect();
    let last = last.trim();
    (!last.trim_matches('.').is_empty()).then(|| last.to_owned())
}

/// What a part says that it is, before its body is looked at.
struct Kind {
    content: Stated,
    disposition: Stated,
    /// Its media type, and `text/plain` where what it says is none (RFC 2045 5.2).
    mime: String,
    name: Option<String>,
    /// Whether it says that it is attached.
    is_attached: bool,
}

/// Whether a media type is of two names and a slash.
fn is_a_media_type(mime: &str) -> bool {
    let is_name = |name: &str| !name.is_empty() && name.bytes().all(|b| b.is_ascii_graphic());
    let halves = mime.split_once('/');
    halves.is_some_and(|(of, kind)| is_name(of) && is_name(kind) && !kind.contains('/'))
}

/// What a message is read by.
#[derive(Default)]
struct Reader {
    files: Vec<File>,
    /// Which of them are of the message that is being read.
    own: Vec<usize>,
    defects: Defects,
    /// How many parts have been met.
    parts: usize,
    /// As many of them as are read, [`MAX_MAIL_PARTS`] where nobody set it.
    most: usize,
    /// As deep as they nest, [`MAX_MAIL_NESTING`] likewise.
    deepest: usize,
}

impl Reader {
    /// Reads a message that is the part `section` of another, or of none.
    fn message(&mut self, bytes: &[u8], section: &str, depth: usize) -> Mail {
        let entity = Entity::read(bytes);
        let mut fields = Vec::new();
        for (name, has_names) in SHOWN {
            let read = if has_names { names } else { words };
            let mut all = String::new();
            for raw in entity.all(name) {
                let said = read(&raw, &mut self.defects);
                if !(all.is_empty() || said.is_empty()) {
                    all.push_str(", ");
                }
                all.push_str(&said);
            }
            if !all.is_empty() {
                fields.push((name, all));
            }
        }
        let before = std::mem::take(&mut self.own);
        let kind = self.kind(&entity, "text/plain");
        // The parts of a message are counted from it, and its body is its first.
        let is_in_parts = kind.mime.starts_with("multipart/");
        let first = if is_in_parts {
            String::new()
        } else {
            "1".to_owned()
        };
        let place = match (section, first.as_str()) {
            ("", first) => first.to_owned(),
            (section, "") => section.to_owned(),
            (section, first) => format!("{section}.{first}"),
        };
        let shown = self.part(&entity, &place, depth, kind, true);
        Mail {
            section: section.to_owned(),
            fields,
            shown,
            files: std::mem::replace(&mut self.own, before),
        }
    }

    fn kind(&mut self, entity: &Entity<'_>, default: &str) -> Kind {
        let read = |name| entity.field(name).map(|raw| Stated::read(&raw));
        let content = read("Content-Type").unwrap_or_default();
        let disposition = read("Content-Disposition").unwrap_or_default();
        let mime = match content.value.as_str() {
            "" => default,
            mime if is_a_media_type(mime) => mime,
            _ => "text/plain",
        };
        let name = disposition
            .text("filename", &mut self.defects)
            .or_else(|| content.text("name", &mut self.defects))
            .and_then(|name| last_name(&name));
        // A disposition that is unknown is an attachment's (RFC 2183 2.8), and so is
        // none on a part that has the name of a file.
        let is_attached = match disposition.value.as_str() {
            "inline" => false,
            "" => name.is_some(),
            _ => true,
        };
        Kind {
            mime: mime.to_owned(),
            content,
            disposition,
            name,
            is_attached,
        }
    }

    /// Reads a part, and gives what a page shows of it. One that `is_body` is a whole
    /// message's and is shown whatever it says of itself.
    fn part(
        &mut self,
        entity: &Entity<'_>,
        section: &str,
        depth: usize,
        mut kind: Kind,
        is_body: bool,
    ) -> Vec<Shown> {
        self.parts += 1;
        let subtype = kind.mime.strip_prefix("multipart/");
        let mut is_read = is_body || !kind.is_attached;
        let has_parts = subtype.is_some() || is_a_message(&kind.mime);
        if is_read && has_parts && depth >= self.deepest {
            self.defects.add(TranslationDefect::NestingTooDeep, 1);
            is_read = false;
        }
        if let Some(subtype) = subtype {
            if is_read {
                return self.parts_of(entity, subtype, &kind.content, section, depth);
            }
            // What its parts are told by is in its header, so the file has that too.
            kind.mime = "message/rfc822".to_owned();
            self.file(entity, &kind, section, entity.whole.to_vec());
            return Vec::new();
        }
        let coding = entity.field("Content-Transfer-Encoding");
        let coding = coding.map(|coding| Stated::read(&coding).value);
        let body = coding::decoded(entity.body, coding.as_deref(), &mut self.defects);
        let mut shown = Vec::new();
        if is_read && is_a_message(&kind.mime) {
            let mail = self.message(after_envelope(&body), section, depth + 1);
            shown.push(Shown::Message(mail));
        } else if is_read && is_markup(&kind.mime) {
            shown.push(Shown::Markup(self.markup(&kind, &body)));
        } else if is_read && is_plain(&kind.mime) {
            shown.push(Shown::Text(self.text(&kind, &body)));
        } else if is_read && is_drawn(&body) {
            shown.push(Shown::Picture(self.files.len()));
        }
        // What has a name is a file as well, whatever a page shows of it.
        let is_carried = matches!(shown.first(), None | Some(Shown::Picture(_)));
        if is_carried || kind.name.is_some() {
            self.file(entity, &kind, section, body.into_owned());
        }
        shown
    }

    /// Markup that is ready to be read. Where the message says which characters its bytes
    /// are, nothing in the markup says otherwise (RFC 2854 6), and nothing does that is
    /// behind the mark of UTF-8.
    fn markup(&mut self, kind: &Kind, body: &[u8]) -> Vec<u8> {
        match kind.content.text("charset", &mut self.defects) {
            Some(charset) => {
                let text = characters(body, Some(&charset), &mut self.defects);
                [b"\xEF\xBB\xBF", text.as_bytes()].concat()
            }
            None => body.to_vec(),
        }
    }

    fn text(&mut self, kind: &Kind, body: &[u8]) -> Text {
        let defects = &mut self.defects;
        let charset = kind.content.text("charset", defects);
        let text = characters(body, charset.as_deref(), defects);
        let mut says = |name, value: &str| {
            let said = kind.content.text(name, defects);
            said.is_some_and(|said| said.eq_ignore_ascii_case(value))
        };
        if kind.mime == "text/plain" && says("format", "flowed") {
            if let Some(stretches) = unwrapped(&text, says("delsp", "yes")) {
                return Text {
                    is_flowed: true,
                    stretches,
                };
            }
        }
        Text::typed(text)
    }

    /// The parts of a multipart one (RFC 2046 5.1).
    fn parts_of(
        &mut self,
        entity: &Entity<'_>,
        subtype: &str,
        content: &Stated,
        section: &str,
        depth: usize,
    ) -> Vec<Shown> {
        let stated = content
            .raw("boundary")
            .filter(|boundary| !boundary.is_empty());
        let mut bodies = match stated {
            Some(boundary) => between(entity.body, boundary),
            None => Vec::new(),
        };
        if bodies.is_empty() {
            if let Some(boundary) = found_boundary(entity.body) {
                bodies = between(entity.body, boundary);
            }
            // It has parts, by what it says, and none that can be told: what is there
            // is a text.
            self.defects.add(TranslationDefect::PartsNotFound, 1);
            if bodies.is_empty() {
                let text = characters(entity.body, None, &mut self.defects);
                return vec![Shown::Text(Text::typed(text))];
            }
        }
        let default = match subtype {
            "digest" => "message/rfc822",
            _ => "text/plain",
        };
        let mut shown: Vec<Vec<Shown>> = Vec::new();
        for (body, nth) in bodies.into_iter().zip(1..) {
            if self.parts >= self.most {
                self.defects.add(TranslationDefect::PartsLeftOut, 1);
                continue;
            }
            let part = Entity::read(body);
            let section = match section {
                "" => format!("{nth}"),
                section => format!("{section}.{nth}"),
            };
            let kind = self.kind(&part, default);
            shown.push(self.part(&part, &section, depth + 1, kind, false));
        }
        if subtype != "alternative" {
            return shown.concat();
        }
        // The last that can be shown is the one that is nearest to what was written
        // (5.1.4), and the rest are the same in other words.
        let mut shown = shown.into_iter().rev();
        shown.find(|shown| !shown.is_empty()).unwrap_or_default()
    }

    fn file(&mut self, entity: &Entity<'_>, kind: &Kind, section: &str, data: Vec<u8>) {
        let mut dated = |name| {
            let text = kind.disposition.text(name, &mut self.defects)?;
            date(&text)
        };
        let (created, modified) = (dated("creation-date"), dated("modification-date"));
        let description = entity.field("Content-Description");
        let description = description.map(|raw| words(&raw, &mut self.defects));
        let id = entity.field("Content-ID").map(|id| {
            let id = id.trim_ascii();
            let id = id.strip_prefix(b"<").unwrap_or(id);
            let id = id.strip_suffix(b">").unwrap_or(id);
            String::from_utf8_lossy(id).into_owned()
        });
        self.own.push(self.files.len());
        self.files.push(File {
            name: kind.name.clone(),
            section: section.to_owned(),
            mime: kind.mime.clone(),
            description: description.filter(|text| !text.is_empty()),
            created,
            modified,
            id: id.filter(|id| !id.is_empty()),
            is_attached: kind.is_attached,
            data,
        });
    }
}

fn is_a_message(mime: &str) -> bool {
    matches!(mime, "message/rfc822" | "message/global")
}

fn is_markup(mime: &str) -> bool {
    matches!(mime, "text/html" | "application/xhtml+xml")
}

/// Whether a kind of text is one that is written to be read as it is. Another, a
/// calendar's entry or a table's rows, is data, and the file it is.
fn is_plain(mime: &str) -> bool {
    matches!(
        mime,
        "text/plain" | "text/enriched" | "text/richtext" | "text/markdown" | "text/x-markdown"
    )
}

/// Whether a page of markup draws the picture that these bytes are.
pub(super) fn is_drawn(bytes: &[u8]) -> bool {
    matches!(
        image_format(bytes),
        Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::Gif | ImageFormat::WebP)
    )
}

/// The paragraphs of a text whose lines are there to be laid out anew (RFC 3676 4), each
/// a line, in stretches that are quoted as deep: a line that ends in a space goes on in
/// the next one where that is quoted as deep as it is. `None` past [`MOST_QUOTATIONS`]
/// of them.
fn unwrapped(text: &str, deletes_space: bool) -> Option<Vec<(usize, String)>> {
    let mut stretches: Vec<(usize, String)> = Vec::new();
    let mut goes_on = false;
    for line in text.lines() {
        let unquoted = line.trim_start_matches('>');
        let depth = line.len() - unquoted.len();
        let line = unquoted.strip_prefix(' ').unwrap_or(unquoted);
        // What a signature begins with is a line by itself (4.3).
        let is_signature = line == "-- ";
        let is_flowed = line.ends_with(' ') && !is_signature;
        let kept = match is_flowed && deletes_space {
            true => line.strip_suffix(' ').unwrap_or(line),
            false => line,
        };
        let count = stretches.len();
        match stretches.last_mut() {
            Some((before, stretch)) if *before == depth => {
                if !goes_on || is_signature {
                    stretch.push('\n');
                }
                stretch.push_str(kept);
            }
            _ if count == MOST_QUOTATIONS => return None,
            _ => stretches.push((depth, kept.to_owned())),
        }
        goes_on = is_flowed;
    }
    Some(stretches)
}
