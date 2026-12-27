//! Days, in figures and with the names of their months.

use std::ops::Range;

use super::text::{Text, LINE_END};
use super::{Found, PatternKind};

/// The names of the months, each from January on, as a day is written with them: in English,
/// German, French, Spanish, Italian, Portuguese, Dutch, Swedish, Danish and Norwegian, Polish,
/// Czech and Finnish. After them the short forms English has.
const MONTHS: [&str; 13] = [
    "january february march april may june july august september october november december",
    "januar februar märz april mai juni juli august september oktober november dezember",
    "janvier février mars avril mai juin juillet août septembre octobre novembre décembre",
    "enero febrero marzo abril mayo junio julio agosto septiembre octubre noviembre diciembre",
    "gennaio febbraio marzo aprile maggio giugno luglio agosto settembre ottobre novembre dicembre",
    "janeiro fevereiro março abril maio junho julho agosto setembro outubro novembro dezembro",
    "januari februari maart april mei juni juli augustus september oktober november december",
    "januari februari mars april maj juni juli augusti september oktober november december",
    "januar februar mars april mai juni juli august september oktober november desember",
    "stycznia lutego marca kwietnia maja czerwca lipca sierpnia września października listopada \
     grudnia",
    "ledna února března dubna května června července srpna září října listopadu prosince",
    "tammikuuta helmikuuta maaliskuuta huhtikuuta toukokuuta kesäkuuta heinäkuuta elokuuta \
     syyskuuta lokakuuta marraskuuta joulukuuta",
    "jan feb mar apr may jun jul aug sep oct nov dec",
];

/// The longest of them, in characters.
const LONGEST_NAME: usize = 13;

/// Whether the calendar has `day` in `month`, of `year` or, where that is not said, of some.
pub(super) fn is_a_day(year: Option<u32>, month: u32, day: u32) -> bool {
    let is_leap = |year: u32| year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year.is_none_or(is_leap) => 29,
        2 => 28,
        _ => 0,
    };
    (1..=days).contains(&day)
}

/// The days that `text` names.
pub(super) fn all(text: &Text, out: &mut Vec<Found>) {
    let mut from = 0;
    while from < text.chars.len() {
        let is_a_start = !text.before(from).is_alphanumeric();
        let found = match text.at(from) {
            _ if !is_a_start => None,
            digit if digit.is_ascii_digit() => {
                in_figures(text, from).or_else(|| day_first(text, from))
            }
            letter if letter.is_alphabetic() => month_first(text, from),
            _ => None,
        };
        from = found.as_ref().map_or(from + 1, |found| found.at.end);
        out.extend(found);
    }
}

/// The number at `at` of `most` digits at most, how many it has, and where it ends.
fn number(text: &Text, at: usize, most: usize) -> Option<(u32, usize, usize)> {
    let mut end = at;
    while text.at(end).is_ascii_digit() {
        end += 1;
    }
    let length = end - at;
    let digits = text.chars.get(at..end)?.iter();
    let value = digits.fold(0, |value: u32, digit| {
        value
            .saturating_mul(10)
            .saturating_add(digit.to_digit(10).unwrap_or(0))
    });
    (1..=most).contains(&length).then_some((value, length, end))
}

/// Where what follows a space, or the end of a line, begins.
fn past_a_space(text: &Text, at: usize) -> usize {
    if text.is_space(at) {
        at + 1
    } else {
        at
    }
}

fn found(text: &Text, at: Range<usize>, sure: Option<(u32, u32, u32)>) -> Option<Found> {
    text.is_alone(&at).then(|| Found {
        kind: PatternKind::Date,
        value: match sure {
            Some((year, month, day)) => format!("{year:04}-{month:02}-{day:02}"),
            None => text.written(&at),
        },
        at,
    })
}

/// A year that is written with four digits.
fn is_a_year(year: u32) -> bool {
    (1000..3000).contains(&year)
}

/// Three numbers with one sign between each two, `2024-03-12`, `12.03.2024` or `3/12/24`; or with
/// the characters for the year, the month and the day behind them.
fn in_figures(text: &Text, from: usize) -> Option<Found> {
    let (first, first_length, end) = number(text, from, 4)?;
    let sign = text.at(end);
    if matches!(sign, '年' | '년') {
        let (month, _, end) = number(text, past_a_space(text, end + 1), 2)?;
        let is_month = matches!(text.at(end), '月' | '월');
        let (day, _, end) = number(text, past_a_space(text, end + 1), 2)?;
        let is_day = is_month && matches!(text.at(end), '日' | '일');
        let is_it = is_day && is_a_year(first) && is_a_day(Some(first), month, day);
        // What follows is a letter where the next word does: nothing parts them.
        return is_it.then(|| Found {
            kind: PatternKind::Date,
            at: from..end + 1,
            value: format!("{first:04}-{month:02}-{day:02}"),
        });
    }
    if !matches!(sign, '-' | '.' | '/') {
        return None;
    }
    // In some languages a space follows the full stop.
    let next = |end: usize| match sign {
        '.' => past_a_space(text, end + 1),
        _ if text.at(end + 1) == LINE_END => end + 2,
        _ => end + 1,
    };
    let (second, second_length, end) = number(text, next(end), 2)?;
    if text.at(end) != sign {
        return None;
    }
    let (third, third_length, end) = number(text, next(end), 4)?;
    let at = from..end;
    match (first_length, second_length, third_length) {
        (4, _, 1 | 2) => {
            let is_it = is_a_year(first) && is_a_day(Some(first), second, third);
            let is_it = is_it && (sign != '-' || second_length == third_length);
            found(text, at, Some((first, second, third))).filter(|_| is_it)
        }
        (1 | 2, _, 4) if is_a_year(third) => {
            let day_first = is_a_day(Some(third), second, first);
            let month_first = sign != '.' && is_a_day(Some(third), first, second);
            let sure = match (day_first, month_first) {
                // Both numbers may be the month.
                (true, true) if first != second => None,
                (true, _) => Some((third, second, first)),
                (false, true) => Some((third, first, second)),
                (false, false) => return None,
            };
            found(text, at, sure)
        }
        // A year in two digits needs the others in two as well, but after a slash: `1.2.24` is
        // what a clause may be called.
        (1 | 2, _, 2) if sign == '/' || (first_length, second_length) == (2, 2) => {
            let day_first = is_a_day(None, second, first);
            let month_first = sign != '.' && is_a_day(None, first, second);
            found(text, at, None).filter(|_| day_first || month_first)
        }
        _ => None,
    }
}

/// The month whose name stands at `at`, and where that ends: a word of its own, in any case, with
/// a full stop behind it where it is a short form.
fn month(text: &Text, at: usize) -> Option<(u32, usize)> {
    let most = text.chars.len().min(at + LONGEST_NAME);
    let letters = (at..most).take_while(|at| text.at(*at).is_alphabetic());
    let end = at + letters.count();
    let word: String = text
        .chars
        .get(at..end)?
        .iter()
        .flat_map(|own| own.to_lowercase())
        .collect();
    let is_a_word = word.len() > 2 && !text.at(end).is_alphanumeric();
    let of = |names: &str| names.split_whitespace().position(|name| name == word);
    let month = MONTHS
        .iter()
        .filter(|_| is_a_word)
        .find_map(|names| of(names));
    let month = month.or_else(|| (word == "sept").then_some(8))?;
    let is_short = text.at(end) == '.' && word.chars().count() <= 4;
    let month = u32::try_from(month + 1).ok()?;
    Some((month, if is_short { end + 1 } else { end }))
}

/// The year at `at`, of four digits, after a space, a comma and a space, or a word for *of*.
fn year(text: &Text, at: usize) -> Option<(u32, usize)> {
    let at = if text.at(at) == ',' { at + 1 } else { at };
    let mut now = past_a_space(text, at);
    if now == at && text.at(at) != '-' {
        return None;
    }
    now += usize::from(text.at(now) == '-');
    now = past_a_word(text, now, &["de", "del", "do"]);
    let (year, length, end) = number(text, now, 4)?;
    (length == 4 && is_a_year(year)).then_some((year, end))
}

/// Where what follows one of `words` and a space begins, or `at` where none of them is there.
fn past_a_word(text: &Text, at: usize, words: &[&str]) -> usize {
    let is_here = |word: &&&str| {
        let mut own = word.chars().enumerate();
        own.all(|(place, letter)| text.at(at + place).to_ascii_lowercase() == letter)
            && text.is_space(at + word.chars().count())
    };
    let word = words.iter().find(is_here);
    at + word.map_or(0, |word| word.chars().count() + 1)
}

/// `12 March 2024`, `12. März 2024`, `12th of March 2024`, `12 de marzo de 2024`, `12-Mar-2024`.
fn day_first(text: &Text, from: usize) -> Option<Found> {
    let (day, _, end) = number(text, from, 2)?;
    let suffixed = ["st", "nd", "rd", "th", "er", "º", "."];
    let suffix = suffixed.iter().find(|suffix| {
        let mut own = suffix.chars().enumerate();
        own.all(|(place, letter)| text.at(end + place) == letter)
    });
    let end = end + suffix.map_or(0, |suffix| suffix.chars().count());
    let now = match text.at(end) {
        '-' => end + 1,
        _ if text.is_space(end) => end + 1,
        // `12.März`.
        _ if suffix == Some(&".") => end,
        _ => return None,
    };
    let now = past_a_word(text, now, &["of", "de", "di"]);
    let (month, end) = month(text, now)?;
    let (year, end) = year(text, end)?;
    let sure = Some((year, month, day));
    found(text, from..end, sure).filter(|_| is_a_day(Some(year), month, day))
}

/// `March 12, 2024`.
fn month_first(text: &Text, from: usize) -> Option<Found> {
    let (month, end) = month(text, from)?;
    let now = past_a_space(text, end);
    let (day, _, end) = number(text, now, 2).filter(|_| now > end)?;
    let is_ordinal = ["st", "nd", "rd", "th"].iter().any(|suffix| {
        let mut own = suffix.chars().enumerate();
        own.all(|(place, letter)| text.at(end + place) == letter)
    });
    let (year, end) = year(text, if is_ordinal { end + 2 } else { end })?;
    let sure = Some((year, month, day));
    found(text, from..end, sure).filter(|_| is_a_day(Some(year), month, day))
}
