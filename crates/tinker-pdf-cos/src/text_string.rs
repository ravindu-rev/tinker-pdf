//! Text strings and dates (7.9.2, 7.9.4).
//!
//! A PDF string is bytes. Turning it into text needs the document's own rules:
//! UTF-16BE when a byte-order mark says so, UTF-8 when PDF 2.0's mark does,
//! and otherwise PDFDocEncoding — which is Latin-1 with a different set of
//! characters in the 0x18..0x20 range and a handful of substitutions above
//! 0x7F.
//!
//! [`encode_text_string`] is the one writer, and it is the decoder's inverse:
//! every string this crate writes as text goes through it, so what a caller
//! set is what [`decode_text_string`] reads back.

use crate::object::PdfString;

/// PDFDocEncoding for the bytes that differ from Latin-1 (Annex D.2).
///
/// Codes 0x00..0x17, 0x20..0x7E and 0xA1..0xFF map to themselves as Latin-1
/// does; only these two ranges and 0xA0, the Euro sign, need a table.
const PDF_DOC_18_1F: [char; 8] = [
    '\u{02D8}', // 0x18 breve
    '\u{02C7}', // 0x19 caron
    '\u{02C6}', // 0x1A modifier circumflex
    '\u{02D9}', // 0x1B dot above
    '\u{02DD}', // 0x1C double acute
    '\u{02DB}', // 0x1D ogonek
    '\u{02DA}', // 0x1E ring above
    '\u{02DC}', // 0x1F small tilde
];

const PDF_DOC_80_9F: [char; 32] = [
    '\u{2022}', // 0x80 bullet
    '\u{2020}', // 0x81 dagger
    '\u{2021}', // 0x82 double dagger
    '\u{2026}', // 0x83 ellipsis
    '\u{2014}', // 0x84 em dash
    '\u{2013}', // 0x85 en dash
    '\u{0192}', // 0x86 florin
    '\u{2044}', // 0x87 fraction slash
    '\u{2039}', // 0x88 single left guillemet
    '\u{203A}', // 0x89 single right guillemet
    '\u{2212}', // 0x8A minus
    '\u{2030}', // 0x8B per mille
    '\u{201E}', // 0x8C double low quote
    '\u{201C}', // 0x8D left double quote
    '\u{201D}', // 0x8E right double quote
    '\u{2018}', // 0x8F left single quote
    '\u{2019}', // 0x90 right single quote
    '\u{201A}', // 0x91 single low quote
    '\u{2122}', // 0x92 trade mark
    '\u{FB01}', // 0x93 fi ligature
    '\u{FB02}', // 0x94 fl ligature
    '\u{0141}', // 0x95 L with stroke
    '\u{0152}', // 0x96 OE
    '\u{0160}', // 0x97 S with caron
    '\u{0178}', // 0x98 Y with diaeresis
    '\u{017D}', // 0x99 Z with caron
    '\u{0131}', // 0x9A dotless i
    '\u{0142}', // 0x9B l with stroke
    '\u{0153}', // 0x9C oe
    '\u{0161}', // 0x9D s with caron
    '\u{017E}', // 0x9E z with caron
    '\u{FFFD}', // 0x9F undefined
];

/// Decodes a text string (7.9.2.2).
///
/// Never fails: an unpaired surrogate or a truncated code unit becomes
/// U+FFFD, because a document's title is worth showing imperfectly.
#[must_use]
pub fn decode_text_string(bytes: &[u8]) -> String {
    // 7.9.2.2: UTF-16BE is announced by FE FF, and PDF 2.0's UTF-8 by
    // EF BB BF. Anything else is PDFDocEncoded.
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16be(rest);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    decode_pdf_doc(bytes)
}

fn decode_utf16be(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
        .collect();
    let mut out = String::from_utf16_lossy(&units);
    if bytes.len() % 2 != 0 {
        out.push('\u{FFFD}');
    }
    out
}

/// Decodes PDFDocEncoding (Annex D.2).
#[must_use]
pub fn decode_pdf_doc(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| match b {
            0x18..=0x1F => PDF_DOC_18_1F
                .get(usize::from(b - 0x18))
                .copied()
                .unwrap_or('\u{FFFD}'),
            0x80..=0x9F => PDF_DOC_80_9F
                .get(usize::from(b - 0x80))
                .copied()
                .unwrap_or('\u{FFFD}'),
            // Annex D.2 Table D.2 puts the Euro sign at 0xA0 (octal 240),
            // where Latin-1 has a no-break space. Reading it as Latin-1 turned
            // every "€" a PDFDocEncoded string carried into a blank.
            0xA0 => '\u{20AC}',
            // The rest coincides with Latin-1.
            _ => char::from(b),
        })
        .collect()
}

/// The PDFDocEncoding code for `c`, when it has one every reader agrees on.
///
/// The inverse of [`decode_pdf_doc`] over the codes Annex D.2 defines: tab,
/// line feed and carriage return, printable ASCII, the two substitution
/// ranges, the Euro sign at 0xA0, and Latin-1 from 0xA1 up. Left out are the
/// codes the table leaves undefined — the other C0 controls, 0x7F, 0x9F and
/// 0xAD — because a reader may map an undefined code to anything, and the
/// point of choosing an encoding here is that the text comes back.
pub(crate) fn pdf_doc_code(c: char) -> Option<u8> {
    match c {
        '\t' | '\n' | '\r' | ' '..='~' => u8::try_from(c).ok(),
        '\u{20AC}' => Some(0xA0),
        '\u{AD}' => None,
        '\u{A1}'..='\u{FF}' => u8::try_from(c).ok(),
        _ => {
            if let Some(i) = PDF_DOC_18_1F.iter().position(|&m| m == c) {
                return u8::try_from(0x18 + i).ok();
            }
            // 0x9F is undefined, and the table holds U+FFFD there only so the
            // decoder has something to return; the replacement character is
            // not encoded as an undefined code.
            PDF_DOC_80_9F
                .iter()
                .take(0x1F)
                .position(|&m| m == c)
                .and_then(|i| u8::try_from(0x80 + i).ok())
        }
    }
}

/// Encodes `text` as a text string (7.9.2.2) for a document declaring PDF
/// `version`, in a form [`decode_text_string`] reads back exactly.
///
/// - **PDFDocEncoding** when every character has a code there, written as a
///   literal: the form every reader of every version accepts, one byte per
///   character, and legible in the file.
/// - Otherwise **UTF-16BE** behind `FE FF` (ISO 32000-1 7.9.2.2), which
///   carries any text.
/// - Except that a document declaring **2.0 or later** gets **UTF-8** behind
///   `EF BB BF` (ISO 32000-2 7.9.2.2) instead. That form is new in 2.0, so a
///   1.x reader would take the mark for three PDFDocEncoded characters and
///   show them; it is offered only where the version makes it a promise.
///
/// Both marked forms are written as hex strings, as a viewer does.
///
/// One trap the first form has: PDFDocEncoding gives `þÿ` the bytes `FE FF`
/// and `ï»¿` the bytes `EF BB BF`, so text *beginning* with either would read
/// back as a byte-order mark followed by nonsense. Such text takes a marked
/// form instead.
///
/// PDF 2.0's language escape (U+001B, 7.9.2.2.1) is not produced: this takes
/// text, not text plus a language, and a U+001B in `text` is written as the
/// character it is.
#[must_use]
pub fn encode_text_string(text: &str, version: (u8, u8)) -> PdfString {
    let pdf_doc: Option<Vec<u8>> = text.chars().map(pdf_doc_code).collect();
    if let Some(bytes) = pdf_doc {
        if !bytes.starts_with(&[0xFE, 0xFF]) && !bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            return PdfString::literal(bytes);
        }
    }
    if version >= (2, 0) {
        let mut bytes = Vec::with_capacity(text.len() + 3);
        bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
        bytes.extend_from_slice(text.as_bytes());
        return PdfString::hex(bytes);
    }
    let mut bytes = Vec::with_capacity(text.len() * 2 + 2);
    bytes.extend_from_slice(&[0xFE, 0xFF]);
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    PdfString::hex(bytes)
}

/// A date from a `D:` string (7.9.4), with everything after the year optional
/// because producers truncate wherever they please.
///
/// Two moments that are told in different zones, and one that is told in none:
///
/// ```
/// use tinker_pdf_cos::{parse_date, Date};
///
/// let berlin: Date = parse_date("D:20260301100000+01'00'").ok_or("no date")?;
/// assert_eq!((berlin.year, berlin.month, berlin.hour), (2026, 3, 10));
/// assert_eq!(berlin.utc_offset_minutes, Some(60));
///
/// let london = parse_date("D:20260301090000Z").ok_or("no date")?;
/// assert_eq!(berlin.unix_seconds(), london.unix_seconds());
///
/// let of_a_year = parse_date("D:1998").ok_or("no date")?;
/// assert_eq!((of_a_year.month, of_a_year.day, of_a_year.utc_offset_minutes), (1, 1, None));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Date {
    /// Four-digit year.
    pub year: i32,
    /// 1..=12; 1 when absent, as the specification's defaults say.
    pub month: u8,
    /// 1..=31.
    pub day: u8,
    /// 0..=23.
    pub hour: u8,
    /// 0..=59.
    pub minute: u8,
    /// 0..=59.
    pub second: u8,
    /// Offset from UT in minutes, or `None` for an unspecified zone.
    pub utc_offset_minutes: Option<i32>,
}

impl Date {
    /// The moment this is, in seconds from the beginning of 1970 in Universal Time and
    /// negative before that: of two dates the earlier has the smaller number, whatever zone
    /// each is told in. A date that names no zone is taken to be told in Universal Time
    /// (7.9.4).
    ///
    /// The calendar is the Gregorian one throughout, and the arithmetic is of integers.
    #[must_use]
    pub fn unix_seconds(&self) -> i64 {
        // Days from the civil epoch, of a year that begins in March: the leap day is its
        // last, and the days before each month are then an arithmetic progression.
        let year = i64::from(self.year) - i64::from(self.month <= 2);
        let era = year.div_euclid(400);
        let of_era = year - era * 400;
        let month = i64::from(self.month);
        let since_march = month + if month > 2 { -3 } else { 9 };
        let day = (153 * since_march + 2) / 5 + i64::from(self.day) - 1;
        let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + day - 719_468;
        let minutes = days * 1440 + i64::from(self.hour) * 60 + i64::from(self.minute);
        let minutes = minutes - i64::from(self.utc_offset_minutes.unwrap_or(0));
        minutes * 60 + i64::from(self.second)
    }
}

/// Parses a PDF date string (7.9.4).
///
/// Leniency, all of it seen in real files: the `D:` prefix is optional, any
/// trailing component may be missing, the apostrophes in the zone offset may
/// be absent or doubled, and trailing junk is ignored. A component is given
/// only where all of those before it are, so nothing after one that is not
/// there is read, but for the zone of a time without minutes or seconds.
/// Returns `None` only when there is not even a year.
#[must_use]
pub fn parse_date(text: &str) -> Option<Date> {
    let s = text.trim();
    let s = s.strip_prefix("D:").unwrap_or(s);
    let digits: Vec<u8> = s.bytes().collect();

    let num = |start: usize, len: usize| -> Option<i32> {
        let slice = digits.get(start..start + len)?;
        if !slice.iter().all(u8::is_ascii_digit) {
            return None;
        }
        std::str::from_utf8(slice).ok()?.parse().ok()
    };

    let year = num(0, 4)?;
    // Where the next component is, which stays where one is not.
    let mut at = 4;
    let mut next = |least: i32, most: i32| {
        let Some(given) = num(at, 2) else {
            return least as u8;
        };
        at += 2;
        given.clamp(least, most) as u8
    };
    let month = next(1, 12);
    let day = next(1, 31);
    let hour = next(0, 23);
    let minute = next(0, 59);
    // 60 occurs: a leap second, or a producer that cannot count.
    let second = next(0, 59);

    let has_time = at >= 10;
    let zone = digits.get(at).filter(|_| has_time);
    let utc_offset_minutes = zone.and_then(|&sign| {
        let signum = match sign {
            b'+' => 1,
            b'-' => -1,
            // 'Z' means UT exactly; anything else is not an offset.
            b'Z' => return Some(0),
            _ => return None,
        };
        let h = num(at + 1, 2).unwrap_or(0).clamp(0, 23);
        // The apostrophe is required by the specification and routinely
        // omitted, so look for the minutes at either position.
        let m = num(at + 4, 2).or_else(|| num(at + 3, 2));
        let m = m.unwrap_or(0).clamp(0, 59);
        Some(signum * (h * 60 + m))
    });

    Some(Date {
        year,
        month,
        day,
        hour,
        minute,
        second,
        utc_offset_minutes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16be_with_a_byte_order_mark() {
        let bytes = [0xFE, 0xFF, 0x00, 0x48, 0x00, 0x69];
        assert_eq!(decode_text_string(&bytes), "Hi");
    }

    #[test]
    fn utf16be_surrogate_pairs_survive() {
        // U+1F600, as a surrogate pair.
        let bytes = [0xFE, 0xFF, 0xD8, 0x3D, 0xDE, 0x00];
        assert_eq!(decode_text_string(&bytes), "\u{1F600}");
    }

    #[test]
    fn a_truncated_code_unit_becomes_a_replacement() {
        let bytes = [0xFE, 0xFF, 0x00, 0x48, 0x00];
        assert_eq!(decode_text_string(&bytes), "H\u{FFFD}");
    }

    #[test]
    fn pdf_doc_encoding_differs_from_latin1_where_it_should() {
        assert_eq!(decode_text_string(b"Plain ASCII"), "Plain ASCII");
        // 0x92 is a trade mark sign here, not Latin-1's control character.
        assert_eq!(decode_text_string(&[0x92]), "\u{2122}");
        assert_eq!(decode_text_string(&[0x18]), "\u{02D8}");
        // 0xE9 coincides with Latin-1.
        assert_eq!(decode_text_string(&[0xE9]), "é");
    }

    /// Annex D.2 Table D.2: 0xA0 is the Euro sign in PDFDocEncoding, where
    /// Latin-1 has a no-break space.
    #[test]
    fn the_euro_sign_is_at_a0() {
        assert_eq!(decode_text_string(&[0x35, 0xA0]), "5€");
        assert_eq!(encode_text_string("5€", (1, 7)).bytes, [0x35, 0xA0]);
        // So a no-break space has no PDFDocEncoding code, and needs a mark.
        let nbsp = encode_text_string("5\u{A0}", (1, 7));
        assert_eq!(nbsp.bytes, [0xFE, 0xFF, 0x00, 0x35, 0x00, 0xA0]);
    }

    #[test]
    fn utf8_with_pdf2_mark() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice("héllo".as_bytes());
        assert_eq!(decode_text_string(&bytes), "héllo");
    }

    #[test]
    fn a_full_date_parses() {
        let d = parse_date("D:20260809143000+05'30'").expect("a date");
        assert_eq!(
            (d.year, d.month, d.day, d.hour, d.minute, d.second),
            (2026, 8, 9, 14, 30, 0)
        );
        assert_eq!(d.utc_offset_minutes, Some(5 * 60 + 30));
    }

    #[test]
    fn truncated_dates_take_the_specifications_defaults() {
        assert_eq!(
            parse_date("D:2026"),
            Some(Date {
                year: 2026,
                month: 1,
                day: 1,
                ..Date::default()
            })
        );
        let d = parse_date("D:202608").expect("year and month");
        assert_eq!((d.year, d.month, d.day), (2026, 8, 1));
    }

    /// 7.9.4: a component is given only where all of those before it are.
    #[test]
    fn nothing_is_read_after_a_component_that_is_not_there() {
        let year = Date {
            year: 2026,
            month: 1,
            day: 1,
            ..Date::default()
        };
        for text in ["2026-01-31", "D:2026-01-31T12:30:00Z", "D:2026 131"] {
            assert_eq!(parse_date(text), Some(year), "{text}");
        }
        let day = Date {
            month: 3,
            day: 31,
            ..year
        };
        for text in ["D:20260331T1230", "D:20260331-05'00'"] {
            assert_eq!(parse_date(text), Some(day), "{text}");
        }
        // The zone of a time is after what is given of it.
        for (text, minute) in [("D:2026033112+01'30", 0), ("D:202603311245+0130", 45)] {
            let time = Date {
                hour: 12,
                minute,
                utc_offset_minutes: Some(90),
                ..day
            };
            assert_eq!(parse_date(text), Some(time), "{text}");
        }
    }

    #[test]
    fn zone_leniency_covers_what_producers_actually_write() {
        assert_eq!(
            parse_date("D:20260809120000Z").and_then(|d| d.utc_offset_minutes),
            Some(0)
        );
        // Apostrophes omitted entirely.
        assert_eq!(
            parse_date("D:20260809120000-0800").and_then(|d| d.utc_offset_minutes),
            Some(-8 * 60)
        );
        // No zone at all.
        assert_eq!(
            parse_date("20260809120000").and_then(|d| d.utc_offset_minutes),
            None
        );
    }

    /// A date is one moment, whatever zone it is told in, and one that names none is told in
    /// Universal Time (7.9.4).
    #[test]
    fn a_date_is_a_moment() {
        let at = |text: &str| parse_date(text).expect("a date").unix_seconds();
        assert_eq!(at("D:19700101000000Z"), 0);
        assert_eq!(at("D:19691231235959Z"), -1);
        assert_eq!(at("D:20000229120000Z"), 951_825_600);
        assert_eq!(at("D:20260809143000+05'30'"), at("D:20260809090000Z"));
        assert_eq!(at("D:20260809010000-0800"), at("D:20260809090000"));
    }

    /// Days-from-civil, against dates whose answers are fixed points, and every day one
    /// after the day before it through four centuries.
    #[test]
    fn the_civil_calendar_is_integer_arithmetic() {
        const DAY: i64 = 86_400;
        let at = |year, month, day| {
            let date = Date {
                year,
                month,
                day,
                ..Date::default()
            };
            date.unix_seconds()
        };
        assert_eq!(at(1970, 1, 1), 0);
        assert_eq!(at(1970, 1, 2), DAY);
        assert_eq!(at(1969, 12, 31), -DAY);
        // 2000 was a leap year and 1900 was not, which is the whole of the
        // Gregorian correction and the part a naive formula gets wrong.
        assert_eq!(at(2000, 3, 1) - at(2000, 2, 28), 2 * DAY);
        assert_eq!(at(1900, 3, 1) - at(1900, 2, 28), DAY);
        let mut before = at(1899, 12, 31);
        for year in 1900..2300 {
            for month in 1..=12u8 {
                let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
                let last = match month {
                    2 => 28 + u8::from(leap),
                    4 | 6 | 9 | 11 => 30,
                    _ => 31,
                };
                for day in 1..=last {
                    let next = at(year, month, day);
                    assert_eq!(next, before + DAY, "{year}-{month}-{day}");
                    before = next;
                }
            }
        }
        // What no calendar has is some number.
        for year in [i32::MIN, i32::MAX] {
            let odd = Date {
                year,
                month: 255,
                day: 255,
                hour: 255,
                ..Date::default()
            };
            assert_ne!(odd.unix_seconds(), 0);
        }
    }

    #[test]
    fn nonsense_is_rejected_or_clamped_but_never_panics() {
        assert_eq!(parse_date(""), None);
        assert_eq!(parse_date("D:"), None);
        assert_eq!(parse_date("not a date"), None);
        let d = parse_date("D:20269999999999").expect("a year is enough");
        assert_eq!((d.month, d.day, d.hour), (12, 31, 23));
        for text in ["D:2026080", "D:20260809+", "D:20260809120000+9"] {
            let _ = parse_date(text);
        }
    }
}
