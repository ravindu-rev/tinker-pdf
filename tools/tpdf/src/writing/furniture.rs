//! `header-footer`: what is laid on the pages of a document and can be
//! changed there or taken off again.
//!
//! The facade does it ([`tinker_pdf::pagination`]): it sets the texts, records
//! what they were made from and finds them again. What this adds is what a
//! host has and the engine asks its caller for: the bytes of the fonts, the
//! name of the file that is written, and the time.

use std::path::Path;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use tinker_pdf::pagination::{
    HeaderFooter, PageSet, Paginated, PaginationError, Parity, RecordedStyle, Tokens,
};
use tinker_pdf::typeset::{TextFont, TextStyle};
use tinker_pdf::Date;

use super::{check, needs_out, only_input, open_input, pages, rewrite, save_to, takes, within};
use crate::{Options, BUNDLED};

/// The flags of this module's commands, as they were given.
#[derive(Clone, Debug, Default)]
pub(crate) struct Furniture {
    /// `--font FILE`, once for each, the first choice first.
    fonts: Vec<String>,
    /// `--size N`, in points.
    size: Option<f64>,
    /// `--color RRGGBB`.
    color: Option<[f64; 3]>,
    /// `--margins N` or `--margins LEFT,BOTTOM,RIGHT,TOP`, in points.
    margins: Option<[f64; 4]>,
    /// `--date YYYY-MM-DD`, or with a time after a `T`.
    date: Option<Date>,
    /// `--odd` or `--even`.
    parity: Option<Parity>,
    /// `--start N`: the number of the first page.
    start: Option<u32>,
    /// `--header-left`, `--header-center` and `--header-right`.
    header: [Option<String>; 3],
    /// `--footer-left`, `--footer-center` and `--footer-right`.
    footer: [Option<String>; 3],
    /// `--update` or `--remove`.
    update: bool,
    remove: bool,
}

/// The flags that say what is laid.
const LAID: [&str; 12] = [
    "--header-left",
    "--header-center",
    "--header-right",
    "--footer-left",
    "--footer-center",
    "--footer-right",
    "--font",
    "--size",
    "--color",
    "--margins",
    "--date",
    "--start",
];

/// The flags that say on which pages.
const PAGES: [&str; 4] = ["--page", "--pages", "--odd", "--even"];

impl Furniture {
    /// Reads `flag` if it is one of these, `value` being what gives the
    /// argument after it. Returns whether it is.
    pub(crate) fn take(
        &mut self,
        flag: &str,
        mut value: impl FnMut() -> Result<String, String>,
    ) -> Result<bool, String> {
        match flag {
            "--font" => self.fonts.push(value()?),
            "--size" => self.size = Some(read(flag, &value()?, "a size in points", size)?),
            "--color" => self.color = Some(read(flag, &value()?, "a colour `RRGGBB`", color)?),
            "--margins" => {
                let what = "a margin, or four `LEFT,BOTTOM,RIGHT,TOP`, in points";
                self.margins = Some(read(flag, &value()?, what, margins)?);
            }
            "--date" => {
                let what = "a date `YYYY-MM-DD`, or a date and a time `YYYY-MM-DDThh:mm:ss`";
                self.date = Some(read(flag, &value()?, what, date)?);
            }
            "--odd" | "--even" => {
                let parity = match flag {
                    "--odd" => Parity::Odd,
                    _ => Parity::Even,
                };
                if self.parity.is_some_and(|had| had != parity) {
                    return Err("choose one of --odd and --even".to_string());
                }
                self.parity = Some(parity);
            }
            "--start" => self.start = Some(read(flag, &value()?, "a page number", parsed)?),
            "--update" | "--remove" => {
                self.update |= flag == "--update";
                self.remove |= flag == "--remove";
                if self.update && self.remove {
                    return Err("choose one of --update and --remove".to_string());
                }
            }
            _ => {
                let band = match flag.strip_prefix("--header-") {
                    Some(place) => Some((&mut self.header, place)),
                    None => flag
                        .strip_prefix("--footer-")
                        .map(|place| (&mut self.footer, place)),
                };
                let at = |place: &str| ["left", "center", "right"].iter().position(|p| *p == place);
                let text = band.and_then(|(band, place)| band.get_mut(at(place)?));
                match text {
                    Some(text) => *text = Some(value()?),
                    None => return Ok(false),
                }
            }
        }
        Ok(true)
    }

    /// Whether any text was given.
    fn has_texts(&self) -> bool {
        self.header.iter().chain(&self.footer).any(Option::is_some)
    }

    /// What the texts of `command` are set in: as `had`, but for the size and
    /// the fonts that were given.
    fn style(&self, command: &str, had: Option<&RecordedStyle>) -> Result<TextStyle, String> {
        let fonts = self.fonts.iter().map(|name| font(name));
        let fonts = fonts.collect::<Result<Vec<TextFont>, String>>()?;
        let needs = |what: &str| format!("{command} needs {what}");
        let first = fonts
            .first()
            .ok_or_else(|| needs("--font FILE, the face to set its text in"))?;
        let size = self.size.or(had.map(|had| had.size));
        let mut style = TextStyle::new(first, size.ok_or_else(|| needs("--size N, in points"))?);
        if let Some(had) = had {
            style.direction = had.direction;
            style.leading = had.leading;
        }
        style.fonts = fonts;
        Ok(style)
    }

    /// `settings`, but for what was given, for the file that is written as
    /// `out`.
    fn change(&self, settings: &mut HeaderFooter, out: &str) {
        for (texts, band) in [
            (&self.header, &mut settings.header),
            (&self.footer, &mut settings.footer),
        ] {
            let places = [&mut band.left, &mut band.center, &mut band.right];
            for (given, text) in texts.iter().zip(places) {
                if let Some(given) = given {
                    given.clone_into(text);
                }
            }
        }
        settings.margins = self.margins.unwrap_or(settings.margins);
        settings.color = self.color.or(settings.color);
        let tokens = &mut settings.tokens;
        tokens.file = Some(file_name(out));
        tokens.date = self.date.unwrap_or(tokens.date);
        tokens.start = self.start.or(tokens.start);
    }

    /// The pages asked for, in a document of `count`: every one where
    /// nothing is said.
    fn pages(&self, options: &Options, count: u32, path: &str) -> Result<PageSet, String> {
        let mut set = PageSet {
            parity: self.parity.unwrap_or_default(),
            ..PageSet::default()
        };
        if let Some(ranges) = options.ranges() {
            within(&ranges, count, path)?;
            let [(first, last)] = ranges[..] else {
                return Err("the pages are numbered as one run: give --pages one range".to_string());
            };
            (set.first, set.last) = (first, Some(last));
        }
        Ok(set)
    }
}

/// `tpdf header-footer <file.pdf> --header-left TEXT... --font FILE --size N
/// --out FILE`: up to three texts at the top of the pages and three at their
/// foot, each with tokens for what differs from page to page ([`Tokens`]).
///
/// `--update` changes those the file has in what is given and in nothing
/// else, and `--remove` takes them off: every one there is, or those that are
/// on none but the pages given. What the file has is what
/// [`HeaderFooter::recorded`] finds, which is what this command and other
/// callers of the engine put there; a file with none is refused, since what
/// another program drew is still on its pages.
pub(crate) fn header_footer(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "header-footer";
    let asked = &options.furniture;
    match asked.remove {
        true => takes(options, COMMAND, &[&PAGES[..], &["--remove"]].concat())?,
        false => takes(
            options,
            COMMAND,
            &[&LAID[..], &PAGES, &["--update"]].concat(),
        )?,
    }
    let out = needs_out(options, COMMAND, "FILE")?;
    let path = only_input(options, COMMAND)?;
    if !asked.has_texts() && !asked.update && !asked.remove {
        return Err(format!(
            "{COMMAND} needs a text: --header-left, --header-center, --header-right, \
             --footer-left, --footer-center or --footer-right; or --update or --remove"
        ));
    }
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    let inputs = [(path, doc.is_encrypted())];
    check(&editor, &rewrite(), &inputs, "changing its headers")?;
    let set = asked.pages(options, doc.page_count(), path)?;
    let laid = |laid: Result<Paginated, PaginationError>, done: &str| match laid {
        Ok(laid) => Ok(said(path, done, &laid)),
        Err(e) => Err(format!("{path}: {e}")),
    };

    let mut lines = Vec::new();
    if asked.update || asked.remove {
        let mut recorded = HeaderFooter::recorded(&editor);
        recorded.retain(|had| had.pages.iter().all(|page| set.contains(*page)));
        if recorded.is_empty() {
            return Err(format!(
                "{path} has no header or footer that {COMMAND} put on these pages alone"
            ));
        }
        for had in recorded {
            if asked.remove {
                lines.push(format!("  {path}: taken off {}", pages(had.pages.len())));
                had.remove(&mut editor);
                continue;
            }
            let mut settings = had.settings.clone();
            asked.change(&mut settings, out);
            let style = asked.style(COMMAND, Some(&had.style))?;
            lines.extend(laid(
                had.replace(&mut editor, &settings, &style),
                "changed on",
            )?);
        }
    } else {
        let mut settings = HeaderFooter::new(Tokens::new(now()));
        settings.tokens.pages = set;
        asked.change(&mut settings, out);
        let style = asked.style(COMMAND, None)?;
        lines.extend(laid(settings.add(&mut editor, &style), "put on")?);
    }
    lines.extend(save_to(options, &mut editor, out, rewrite())?);
    Ok(lines)
}

/// What was `done` to the pages of `path`, and what could not be.
fn said(path: &str, done: &str, laid: &Paginated) -> Vec<String> {
    let mut lines = vec![format!("  {path}: {done} {}", pages(laid.pages.len()))];
    let listed = |items: Vec<String>| items.join(", ");
    if !laid.without_room.is_empty() {
        let numbers = laid.without_room.iter().map(|page| (page + 1).to_string());
        let numbers = listed(numbers.collect());
        lines.push(format!("  no room between the margins of page {numbers}"));
    }
    if !laid.missing.is_empty() {
        let named = laid.missing.iter();
        let named = named.map(|c| format!("`{c}` (U+{:04X})", u32::from(*c)));
        let named = listed(named.collect());
        lines.push(format!("  no --font has a glyph for {named}"));
    }
    lines
}

/// What `--font` names: a file, or the sans serif face this build carries.
fn font(name: &str) -> Result<TextFont, String> {
    let bytes = match name {
        BUNDLED => bundled()?,
        path => std::fs::read(path).map_err(|e| format!("--font {path}: {e}"))?,
    };
    TextFont::new(bytes).map_err(|e| format!("--font {name}: {e}"))
}

/// The face a build with `bundled-fonts` draws Helvetica in.
#[cfg(feature = "bundled-fonts")]
fn bundled() -> Result<Vec<u8>, String> {
    use tinker_pdf::{fonts::BundledFonts, FontProvider, FontRequest};
    let request = FontRequest {
        base_font: "Helvetica".to_string(),
        ..FontRequest::default()
    };
    let face = BundledFonts.substitute(&request);
    face.map(|face| face.to_vec())
        .ok_or_else(|| "--font bundled: this build carries no such face".to_string())
}

/// Refused in a build with no faces, as `--fonts bundled` is.
#[cfg(not(feature = "bundled-fonts"))]
fn bundled() -> Result<Vec<u8>, String> {
    Err(
        "--font bundled: this build carries no faces. Rebuild with `--features bundled-fonts`, \
         or name a file"
            .to_string(),
    )
}

/// The name of the file at `path`, without where it is.
fn file_name(path: &str) -> String {
    let name = Path::new(path).file_name();
    name.map_or_else(
        || path.to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// `raw`, which `flag` was given, as `reads` reads it.
fn read<T>(
    flag: &str,
    raw: &str,
    what: &str,
    reads: impl FnOnce(&str) -> Option<T>,
) -> Result<T, String> {
    reads(raw).ok_or_else(|| format!("`{flag} {raw}` is not {what}"))
}

fn parsed<T: FromStr>(raw: &str) -> Option<T> {
    raw.parse().ok()
}

fn finite(raw: &str) -> Option<f64> {
    parsed(raw.trim()).filter(|number: &f64| number.is_finite())
}

fn size(raw: &str) -> Option<f64> {
    finite(raw).filter(|size| *size > 0.0)
}

/// One margin for the four sides, or each side's.
fn margins(raw: &str) -> Option<[f64; 4]> {
    let read: Option<Vec<f64>> = raw.split(',').map(finite).collect();
    match read?.as_slice() {
        [all] => Some([*all; 4]),
        [left, bottom, right, top] => Some([*left, *bottom, *right, *top]),
        _ => None,
    }
}

/// Six hexadecimal digits, two each for red, green and blue.
fn color(raw: &str) -> Option<[f64; 3]> {
    if raw.len() != 6 || !raw.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let number = u32::from_str_radix(raw, 16).ok()?;
    let part = |shift: u32| f64::from((number >> shift) & 0xff) / 255.0;
    Some([part(16), part(8), part(0)])
}

/// `YYYY-MM-DD`, and after a `T` the time, `hh:mm` or `hh:mm:ss`.
fn date(raw: &str) -> Option<Date> {
    let (day, time) = raw.split_once('T').unwrap_or((raw, "00:00"));
    let digits = |text: &str, count: usize| {
        text.len() == count && text.bytes().all(|digit| digit.is_ascii_digit())
    };
    let pairs = |text: &str, between: char| -> Option<Vec<u8>> {
        let pair = |pair: &str| digits(pair, 2).then(|| parsed(pair)).flatten();
        text.split(between).map(pair).collect()
    };
    let (year, day) = day.split_once('-')?;
    let [month @ 1..=12, day @ 1..=31] = pairs(day, '-')?[..] else {
        return None;
    };
    let (hour, minute, second) = match pairs(time, ':')?[..] {
        [hour, minute] => (hour, minute, 0),
        [hour, minute, second] => (hour, minute, second),
        _ => return None,
    };
    (digits(year, 4) && hour < 24 && minute < 60 && second < 60).then_some(Date {
        year: parsed(year)?,
        month,
        day,
        hour,
        minute,
        second,
        utc_offset_minutes: None,
    })
}

/// The time now, in UTC: the engine asks no clock, and this is a host.
fn now() -> Date {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    at_second(since.map_or(0, |since| since.as_secs()))
}

/// The date and the time `seconds` after 1970 began, in UTC.
fn at_second(seconds: u64) -> Date {
    // Days are counted from the first of March of the year 0, 719 468 of them
    // before 1970: a leap day is then the last of its year, and 400 years are
    // always 146 097 days.
    let days = seconds / 86_400 + 719_468;
    let (cycles, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    // From March, the months are 31, 30, 31, 30 and 31 days long, and again.
    let month = (5 * day + 2) / 153;
    let part = |value: u64| u8::try_from(value).unwrap_or_default();
    let time = seconds % 86_400;
    Date {
        year: i32::try_from(400 * cycles + year + u64::from(month >= 10)).unwrap_or(i32::MAX),
        month: part(if month < 10 { month + 3 } else { month - 9 }),
        day: part(day - (153 * month + 2) / 5 + 1),
        hour: part(time / 3_600),
        minute: part(time / 60 % 60),
        second: part(time % 60),
        utc_offset_minutes: Some(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whole days and the seconds either side of a leap day, a century that
    /// has none and one that has.
    #[test]
    fn a_second_is_a_date() {
        for (seconds, year, rest) in [
            (0, 1970, [1, 1, 0, 0, 0]),
            (951_782_399, 2000, [2, 28, 23, 59, 59]),
            (951_782_400, 2000, [2, 29, 0, 0, 0]),
            (951_868_800, 2000, [3, 1, 0, 0, 0]),
            (978_307_199, 2000, [12, 31, 23, 59, 59]),
            (1_773_039_904, 2026, [3, 9, 7, 5, 4]),
            (4_107_542_399, 2100, [2, 28, 23, 59, 59]),
            (4_107_542_400, 2100, [3, 1, 0, 0, 0]),
        ] {
            let date = at_second(seconds);
            let said = [date.month, date.day, date.hour, date.minute, date.second];
            assert_eq!((date.year, said), (year, rest), "{seconds}");
            assert_eq!(date.utc_offset_minutes, Some(0));
        }
    }

    /// What a flag's value says, and what says nothing.
    #[test]
    fn a_value_is_read_or_refused() {
        let day = date("2026-03-09").expect("a day");
        assert_eq!((day.year, day.month, day.day), (2026, 3, 9));
        assert_eq!((day.hour, day.minute, day.second), (0, 0, 0));
        assert_eq!(day.utc_offset_minutes, None);
        let time = date("2026-03-09T07:05").expect("a day and a time");
        assert_eq!((time.hour, time.minute, time.second), (7, 5, 0));
        let time = date("2026-03-09T07:05:04").expect("to the second");
        assert_eq!((time.hour, time.minute, time.second), (7, 5, 4));
        for wrong in [
            "",
            "2026",
            "2026-3-9",
            "26-03-09",
            "2026-13-09",
            "2026-03-32",
            "2026-00-01",
            "2026-03-09T",
            "2026-03-09T24:00",
            "2026-03-09T07:60",
            "2026-03-09T7:05",
            "2026-03-09 07:05",
            "+026-03-09",
        ] {
            assert!(date(wrong).is_none(), "{wrong}");
        }
        assert_eq!(margins("18"), Some([18.0; 4]));
        assert_eq!(margins("1, 2,3.5,-4"), Some([1.0, 2.0, 3.5, -4.0]));
        for wrong in ["", "1,2", "1,2,3,4,5", "x", "inf", "1,,2,3"] {
            assert!(margins(wrong).is_none(), "{wrong}");
        }
        assert_eq!(color("00ff33"), Some([0.0, 1.0, 0.2]));
        for wrong in ["", "fff", "#00ff33", "00ff3g", "+0ff33", "00ff33 "] {
            assert!(color(wrong).is_none(), "{wrong}");
        }
        assert_eq!(size("10.5"), Some(10.5));
        for wrong in ["0", "-1", "nan", "inf", "ten"] {
            assert!(size(wrong).is_none(), "{wrong}");
        }
        assert_eq!(file_name("a/b.c/report.pdf"), "report.pdf");
        assert_eq!(file_name(".."), "..");
    }
}
