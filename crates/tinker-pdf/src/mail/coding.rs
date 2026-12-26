//! The codings of a message: how the bytes of a body are written so that a mail
//! server lets them pass (RFC 2045 6), and which characters bytes are (RFC 2046
//! 4.1.2).
//!
//! What is malformed is passed over as the RFCs ask of whoever reads, and counted.

use std::borrow::Cow;

use tinker_pdf_xml::encoding::{self, Label, MultiByte, SingleByte};

use crate::plain_text::{utf_16, utf_8_or_guess};
use crate::standalone::{lossy_utf8, TranslationDefect};

/// What was found wrong while a message was read, each with how often.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Defects(Vec<(TranslationDefect, usize)>);

impl Defects {
    pub(super) fn add(&mut self, defect: TranslationDefect, count: usize) {
        if count == 0 {
            return;
        }
        match self.0.iter_mut().find(|(known, _)| *known == defect) {
            Some((_, before)) => *before = before.saturating_add(count),
            None => self.0.push((defect, count)),
        }
    }

    pub(super) fn into_iter(self) -> impl Iterator<Item = (TranslationDefect, usize)> {
        self.0.into_iter()
    }
}

/// A body as it was before it was written in `coding`, its
/// *Content-Transfer-Encoding*.
pub(super) fn decoded<'m>(
    body: &'m [u8],
    coding: Option<&str>,
    defects: &mut Defects,
) -> Cow<'m, [u8]> {
    let coding = coding.unwrap_or("7bit").trim().to_ascii_lowercase();
    let (bytes, malformed) = match coding.as_str() {
        "base64" => base64(body),
        "quoted-printable" => quoted_printable(body),
        // The three that are the bytes themselves, and one nobody defines: what
        // it is of is not known, and the bytes are kept as they came (6.4).
        "7bit" | "8bit" | "binary" | "" => return Cow::Borrowed(body),
        _ => {
            defects.add(TranslationDefect::TransferCodingUnknown, 1);
            return Cow::Borrowed(body);
        }
    };
    defects.add(TranslationDefect::TransferCodingDamaged, malformed);
    Cow::Owned(bytes)
}

/// Base64 (6.8), and how many of its characters are of no use: any that is not in
/// its alphabet is passed over, and only white space is meant to be. A pad ends a
/// group of four, and another may follow it, as where two were joined.
pub(super) fn base64(text: &[u8]) -> (Vec<u8>, usize) {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut held) = (0u32, 0u32);
    let mut malformed = 0;
    for &byte in text {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                // One character of a group is six bits and no byte.
                malformed += usize::from(held >= 6);
                (bits, held) = (0, 0);
                continue;
            }
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => {
                malformed += 1;
                continue;
            }
        };
        bits = bits << 6 | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held & 0xFF) as u8);
        }
    }
    (out, malformed + usize::from(held >= 6))
}

/// Quoted-printable (6.7), and how many of its escapes are none: those stand as they
/// are written, and white space at the end of a line was put there on the way.
pub(super) fn quoted_printable(text: &[u8]) -> (Vec<u8>, usize) {
    let mut out = Vec::with_capacity(text.len());
    let mut malformed = 0;
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.iter().position(|&b| b == b'\n').map(|at| at + 1);
        let (line, after) = rest.split_at(end.unwrap_or(rest.len()));
        rest = after;
        let words = line.trim_ascii_end();
        // What ends the line, of all the white space that does.
        let end = match line {
            [.., b'\r', b'\n'] => &b"\r\n"[..],
            [.., b'\n'] => b"\n",
            _ => b"",
        };
        let (words, is_soft) = match words {
            [words @ .., b'='] => (words, true),
            words => (words, false),
        };
        malformed += escaped(words, &mut out);
        if !is_soft {
            out.extend_from_slice(end);
        }
    }
    (out, malformed)
}

/// Writes `text` with each `=` and two hexadecimal digits the byte they are, and gives
/// how many `=` are followed by anything else.
fn escaped(text: &[u8], out: &mut Vec<u8>) -> usize {
    let mut malformed = 0;
    let mut rest = text;
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        if byte != b'=' {
            out.push(byte);
            continue;
        }
        match hexadecimal(after) {
            Some(value) => {
                out.push(value);
                rest = after.get(2..).unwrap_or_default();
            }
            None => {
                out.push(byte);
                malformed += 1;
            }
        }
    }
    malformed
}

/// The byte that the first two characters of `text` are in hexadecimal.
pub(super) fn hexadecimal(text: &[u8]) -> Option<u8> {
    let digit = |at: usize| char::from(*text.get(at)?).to_digit(16);
    u8::try_from(digit(0)? << 4 | digit(1)?).ok()
}

/// `text` of an encoded word in its `Q` (RFC 2047 4.2).
pub(super) fn q(text: &[u8]) -> Vec<u8> {
    let text: Vec<u8> = text
        .iter()
        .map(|&b| if b == b'_' { b' ' } else { b })
        .collect();
    let mut out = Vec::with_capacity(text.len());
    escaped(&text, &mut out);
    out
}

/// Bytes as the characters they are in `charset`, by any of the names that the
/// Encoding Standard has for an encoding, which are more than MIME registers.
///
/// Where nothing says which it is, that is US-ASCII (RFC 2046 4.1.2), of which UTF-8
/// has all; and bytes past it are UTF-8 where they are that, and else windows-1252.
pub(super) fn characters(bytes: &[u8], charset: Option<&str>, defects: &mut Defects) -> String {
    let Some(charset) = charset.map(str::trim).filter(|name| !name.is_empty()) else {
        return guessed(bytes, defects);
    };
    let replaced = |(text, malformed): (String, usize), defects: &mut Defects| {
        defects.add(TranslationDefect::MalformedText, malformed);
        text
    };
    match encoding::lookup(charset) {
        // ASCII is one of windows-1252's names there, and a message that says it is in
        // ASCII and has more in it says nothing.
        Some(Label::SingleByte(SingleByte::Windows1252))
            if charset.to_ascii_lowercase().contains("ascii") =>
        {
            guessed(bytes, defects)
        }
        Some(Label::Utf8) => replaced(lossy_utf8(unmarked(bytes)), defects),
        Some(Label::Utf16LittleEndian) => match bytes.strip_prefix(&[0xFE, 0xFF]) {
            // The mark says more than the name, which is of either order.
            Some(rest) => replaced(utf_16(rest, u16::from_be_bytes), defects),
            None => {
                let rest = bytes.strip_prefix(&[0xFF, 0xFE]).unwrap_or(bytes);
                replaced(utf_16(rest, u16::from_le_bytes), defects)
            }
        },
        Some(Label::Utf16BigEndian) => {
            let rest = bytes.strip_prefix(&[0xFE, 0xFF]).unwrap_or(bytes);
            replaced(utf_16(rest, u16::from_be_bytes), defects)
        }
        Some(Label::SingleByte(single)) => {
            let (text, unmapped) = single.decode(bytes);
            defects.add(TranslationDefect::UnmappedByte, unmapped);
            text
        }
        // One of the multi-byte encodings, or one that nothing here reads.
        other => {
            let name = match other {
                Some(Label::Unsupported(name)) => MultiByte::named(name),
                _ => None,
            };
            match name.and_then(|encoding| encoding.decode(bytes)) {
                Some(read) => replaced(read, defects),
                None => {
                    defects.add(TranslationDefect::CharsetNotDecoded, 1);
                    guessed(bytes, defects)
                }
            }
        }
    }
}

fn guessed(bytes: &[u8], defects: &mut Defects) -> String {
    let (text, defect) = utf_8_or_guess(unmarked(bytes));
    if let Some((defect, count)) = defect {
        defects.add(defect, count);
    }
    text.into_owned()
}

fn unmarked(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)
}
