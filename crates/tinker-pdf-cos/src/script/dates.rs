//! The dates that fields hold, in the one syntax that PDF has for them (7.9.4).
//!
//! No entry of a field says that what it holds is a date: only the scripts that format it and
//! watch what is typed do (12.7.5.2 Table 237, NOTE 1), and it is written as their patterns
//! have it.

use std::fmt::Write;

use super::{expand_year, lex, month_from_name, parse_date, ScriptLimits, Tok};

/// How many bytes a date is written in, at most: with the names of its day and its month, its
/// time and what may stand between them it has half of these. A script may have as many
/// patterns as there is room for, and each reads the value.
const MAX_DATE_BYTES: usize = 128;

/// `value` as 7.9.4 writes a date, where `script`, which is what formats the field that has it
/// or watches over what is typed there, takes it for one.
///
/// It is read by the pattern that the script has, `dd.mm.yyyy` as `mm/dd/yy h:MM tt`, however
/// the parts stand apart in it, and else with the month before the day where both are numbers,
/// unless it begins with a year of four digits. As much is written as it says, from the year
/// on. `None` where the script has nothing to do with dates, where the value is none, where it
/// does not say its year, and where no more than a pattern would tell which part of it that
/// is: `10-01-31` begins with it or ends with it.
#[must_use]
pub fn canonical_date(script: &str, value: &str) -> Option<String> {
    if value.len() > MAX_DATE_BYTES {
        return None;
    }
    let patterns = patterns_of(script)?;
    let mut read = patterns
        .iter()
        .filter_map(|pattern| read_by(pattern, value));
    let written = read.find_map(|moment| moment.written());
    written.or_else(|| {
        let mut numbers = value.split(|c: char| !c.is_ascii_digit());
        let is_told = !patterns.is_empty()
            || value.contains(|c: char| c == '/' || c.is_alphabetic())
            || numbers.any(|number| number.len() == 4);
        let date = parse_date(value).filter(|_| is_told)?;
        let moment = Moment {
            year: Some(date.year),
            month: Some(date.month),
            day: Some(date.day),
            ..Moment::default()
        };
        moment.written()
    })
}

/// The patterns that `script` has of a date, those that it reads one by before those that it
/// writes one by; `None` where it does neither.
fn patterns_of(script: &str) -> Option<Vec<String>> {
    let tokens = lex(script, &ScriptLimits::DEFAULT).ok()?;
    let (mut reads, mut writes) = (Vec::new(), Vec::new());
    let mut is_of_dates = false;
    for (at, token) in tokens.iter().enumerate() {
        let Tok::Word(called) = token else {
            continue;
        };
        let patterns = match called.as_str() {
            "scand" => &mut reads,
            "printd" | "AFDate_Format" | "AFDate_FormatEx" | "AFDate_Keystroke"
            | "AFDate_KeystrokeEx" => &mut writes,
            _ => continue,
        };
        is_of_dates = true;
        if let Some([Tok::Punct("("), Tok::Str(pattern)]) = tokens.get(at + 1..at + 3) {
            patterns.push(pattern.clone());
        }
    }
    reads.append(&mut writes);
    is_of_dates.then_some(reads)
}

/// What a value says of a moment, each part where it does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Moment {
    year: Option<i32>,
    month: Option<u32>,
    day: Option<u32>,
    hour: Option<u32>,
    minute: Option<u32>,
    second: Option<u32>,
    /// Whether an hour of twelve is after noon.
    is_after_noon: Option<bool>,
}

impl Moment {
    /// 7.9.4's string, with each part before which there is none missing; `None` for a part
    /// that no date has, and without a year.
    fn written(self) -> Option<String> {
        let year = self.year.filter(|year| (1..=9999).contains(year))?;
        let hour = match (self.hour, self.is_after_noon) {
            (Some(hour @ 1..=12), Some(after)) => Some(hour % 12 + if after { 12 } else { 0 }),
            (hour, _) => hour,
        };
        let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match self.month {
            Some(2) if is_leap => 29,
            Some(2) => 28,
            Some(4 | 6 | 9 | 11) => 30,
            _ => 31,
        };
        let parts = [
            (self.month, 1..=12),
            (self.day, 1..=days),
            (hour, 0..=23),
            (self.minute, 0..=59),
            (self.second, 0..=59),
        ];
        let is_one = |(part, range): &(Option<u32>, std::ops::RangeInclusive<u32>)| {
            part.is_none_or(|part| range.contains(&part))
        };
        if !parts.iter().all(is_one) {
            return None;
        }
        let mut out = format!("D:{year:04}");
        for part in parts.into_iter().map_while(|(part, _)| part) {
            let _ = write!(out, "{part:02}");
        }
        Some(out)
    }
}

/// A piece of a pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Piece {
    /// So many of a letter that stands for a part.
    Part(char, usize),
    /// A character that stands for itself.
    Itself(char),
}

fn pieces(pattern: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut rest = pattern.chars().peekable();
    while let Some(c) = rest.next() {
        match c {
            '\\' => pieces.extend(rest.next().map(Piece::Itself)),
            'd' | 'm' | 'y' | 'H' | 'h' | 'M' | 's' | 't' => {
                let mut count = 1;
                while rest.next_if_eq(&c).is_some() {
                    count += 1;
                }
                pieces.push(Piece::Part(c, count));
            }
            c => pieces.push(Piece::Itself(c)),
        }
    }
    pieces
}

/// What `value` says as `pattern` has the parts in order; `None` where it is not in it.
///
/// What is no letter and no digit stands anywhere between two parts. A month is its name or
/// its number whichever the pattern has, the name of the day may be left out, and a value may
/// end before its pattern does.
fn read_by(pattern: &str, value: &str) -> Option<Moment> {
    let pieces = pieces(pattern);
    let mut moment = Moment::default();
    let mut rest = value;
    for (at, piece) in pieces.iter().enumerate() {
        rest = rest.trim_start_matches(|c: char| !c.is_alphanumeric());
        if rest.is_empty() {
            break;
        }
        let (letter, count) = match *piece {
            Piece::Part(letter, count) => (letter, count),
            Piece::Itself(c) if c.is_alphanumeric() => {
                rest = rest.strip_prefix(c)?;
                continue;
            }
            Piece::Itself(_) => continue,
        };
        // A part that the next stands right after is as long as the pattern has it.
        let is_joined = matches!(pieces.get(at + 1), Some(Piece::Part(..)));
        let most = match (letter, count) {
            ('y', 1..=2) if is_joined => 2,
            ('y', _) => 4,
            _ => 2,
        };
        let length = |is_of: &dyn Fn(char) -> bool| {
            let end = rest.find(|c: char| !is_of(c));
            end.unwrap_or(rest.len())
        };
        let letters = length(&char::is_alphabetic);
        let digits = length(&|c| c.is_ascii_digit());
        if digits > most && !is_joined {
            return None;
        }
        let (text, after) = rest.split_at(letters.max(digits.min(most)));
        match (letter, text.parse::<u32>().ok()) {
            ('d', _) if count > 2 => {
                if !is_name_of_a_day(text) {
                    continue;
                }
            }
            ('d', day @ Some(_)) => moment.day = day,
            ('m', None) => moment.month = Some(month_from_name(text)?),
            ('m', month) => moment.month = month,
            ('y', Some(year)) => moment.year = Some(expand_year(year as i32, text.len())),
            ('H' | 'h', hour @ Some(_)) => moment.hour = hour,
            ('M', minute @ Some(_)) => moment.minute = minute,
            ('s', second @ Some(_)) => moment.second = second,
            ('t', None) => {
                moment.is_after_noon = Some(match text.chars().next()? {
                    'a' | 'A' => false,
                    'p' | 'P' => true,
                    _ => return None,
                });
                // `a.m.`
                rest = after.trim_start_matches(['.', 'm', 'M']);
                continue;
            }
            _ => return None,
        }
        rest = after;
    }
    let is_read = !rest.contains(|c: char| c.is_alphanumeric());
    is_read.then_some(moment)
}

fn is_name_of_a_day(text: &str) -> bool {
    let begins = text.get(..3).unwrap_or_default().to_ascii_lowercase();
    ["mon", "tue", "wed", "thu", "fri", "sat", "sun"].contains(&begins.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by(pattern: &str, value: &str) -> Option<String> {
        canonical_date(&format!("AFDate_FormatEx(\"{pattern}\");"), value)
    }

    /// A date is read as its pattern has the day and the month in order, however its parts
    /// stand apart, and written as far as it goes.
    #[test]
    fn a_date_is_read_by_its_pattern() {
        for (pattern, value, date) in [
            ("dd/mm/yyyy", "01/02/2024", "D:20240201"),
            ("mm/dd/yyyy", "01/02/2024", "D:20240102"),
            ("dd.mm.yy", "1.2.24", "D:20240201"),
            ("dd.mm.yy", "1-2-1999", "D:19990201"),
            ("d-mmm-yy", "9-Dec-50", "D:19501209"),
            ("d-mmm-yy", "9/12/49", "D:20491209"),
            ("mmmm d, yyyy", "February 29, 2024", "D:20240229"),
            ("dddd, mmmm d, yyyy", "Monday, July 1, 2024", "D:20240701"),
            ("dddd, mmmm d, yyyy", "July 1, 2024", "D:20240701"),
            ("yyyymmdd", "20240131", "D:20240131"),
            ("yymmdd", "240131", "D:20240131"),
            ("mm/yyyy", "3/2024", "D:202403"),
            ("yyyy", "2024", "D:2024"),
            ("d \\\\de mmmm yyyy", "3 de May 2024", "D:20240503"),
            ("m/d/yy h:MM tt", "1/2/24 12:05 am", "D:202401020005"),
            ("m/d/yy h:MM tt", "1/2/24 3:05 p.m.", "D:202401021505"),
            ("m/d/yy h:MM tt", "1/2/24", "D:20240102"),
            (
                "yyyy-mm-dd HH:MM:ss",
                "2024-01-02 23:59:58",
                "D:20240102235958",
            ),
            // The day between the month and the year is not said.
            ("mm yyyy HH:MM", "3 2024 10:00", "D:202403"),
            // In another order than the pattern's, and no other date.
            ("dd/mm/yyyy", "2024-12-31", "D:20241231"),
            ("dd/mm/yyyy", "12/31/2024", "D:20241231"),
        ] {
            assert_eq!(
                by(pattern, value).as_deref(),
                Some(date),
                "{pattern}: {value}"
            );
        }
    }

    /// What is no date is none: neither one that no month has, nor a part of one without its
    /// year, nor another text.
    #[test]
    fn what_is_no_date_is_left() {
        for (pattern, value) in [
            ("dd/mm/yyyy", ""),
            ("dd/mm/yyyy", "tomorrow"),
            ("dd/mm/yyyy", "29/02/2023"),
            ("dd/mm/yyyy", "31/04/2024"),
            ("dd/mm/yyyy", "1/2/20245"),
            ("dd/mm/yy", "2012-12"),
            ("dd/mm/yyyy", "1/2/2024 or later"),
            ("mm/dd", "12/31"),
            ("d mmm yyyy", "1 Foo 2024"),
            ("m/d/yy h:MM tt", "1/2/24 25:05"),
            ("m/d/yy h:MM tt", "1/2/24 3:05 xm"),
        ] {
            assert_eq!(by(pattern, value), None, "{pattern}: {value}");
        }
    }

    /// Which scripts are of dates, by the calls they make: the pattern that one reads by goes
    /// before the one that it writes by.
    #[test]
    fn a_script_says_what_is_a_date() {
        let read = |script: &str| canonical_date(script, "01/02/2024");
        let as_date = |date: &str| Some(date.to_owned());
        for script in [
            "AFDate_KeystrokeEx('dd/mm/yyyy');",
            "event.value = util.printd(\"mm/dd/yyyy\", util.scand(\"dd/mm/yyyy\", event.value));",
            "/* AFDate_FormatEx(\"mm/dd/yyyy\") */ AFDate_FormatEx ( 'dd/mm/yyyy' );",
        ] {
            assert_eq!(read(script), as_date("D:20240201"), "{script}");
        }
        // By a number, with no pattern: the month first, as a script reads such a value.
        for script in [
            "AFDate_Format(4);",
            "AFDate_Keystroke(4)",
            "util.printd(0, d)",
        ] {
            assert_eq!(read(script), as_date("D:20240102"), "{script}");
        }
        for (value, date) in [
            ("1/31/10", as_date("D:20100131")),
            ("31-Jan-10", as_date("D:20100131")),
            ("2010-01-31", as_date("D:20100131")),
            ("10-01-31", None),
        ] {
            assert_eq!(canonical_date("AFDate_Format(7);", value), date, "{value}");
        }
        for script in [
            "",
            "AFNumber_Format(2, 0, 0, 0, \"\", true);",
            "// AFDate_FormatEx(\"dd/mm/yyyy\")",
            "var AFDate = \"scand\";",
            "\"unclosed",
        ] {
            assert_eq!(read(script), None, "{script}");
        }
    }
}
