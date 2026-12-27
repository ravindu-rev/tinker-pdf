//! Text with tokens in it, and what each stands for on a page.

use core::fmt::Write as _;

use tinker_pdf_cos::outline::{format_number, LabelStyle};
use tinker_pdf_cos::{Date, Object};

use crate::marks::{Entries, Said};

/// Which pages of a document something is put on: a run of them, or every
/// other one of a run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageSet {
    /// The place of the first, counted from zero.
    pub first: u32,
    /// The place of the last, or `None` for the document's last page.
    pub last: Option<u32>,
    /// Whether it is all of them, or those on one side.
    pub parity: Parity,
}

/// Every page of a run, or every other one: by its place in the document,
/// whatever number it bears.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Parity {
    /// Every page.
    #[default]
    All,
    /// The first page of the document, the third and so on: the right-hand
    /// pages of a book read from the left.
    Odd,
    /// The second, the fourth and so on.
    Even,
}

impl PageSet {
    /// Whether the page at `index` is one of them.
    #[must_use]
    pub fn contains(&self, index: u32) -> bool {
        let on_side = match self.parity {
            Parity::All => true,
            Parity::Odd => index % 2 == 0,
            Parity::Even => index % 2 == 1,
        };
        on_side && index >= self.first && self.last.is_none_or(|last| index <= last)
    }

    /// Those a document of `count` pages has, by their places.
    pub fn of(self, count: u32) -> impl Iterator<Item = u32> {
        (self.first..self.end(count)).filter(move |index| self.contains(*index))
    }

    /// The place after the last page of the run, in a document of `count`.
    fn end(&self, count: u32) -> u32 {
        self.last
            .map_or(count, |last| last.saturating_add(1).min(count))
    }

    /// How many of them come before the page at `index`.
    fn before(&self, index: u32) -> u32 {
        let run = index.saturating_sub(self.first);
        match self.parity {
            Parity::All => run,
            // The first of the run is one of them, or the one after it is.
            _ if self.contains(self.first) => run.div_ceil(2),
            _ => run / 2,
        }
    }

    /// The entries of a set's dictionary that say which pages it is for.
    pub(crate) fn write(&self, made: &mut Entries<'_>) {
        let whole = |place: u32| Object::Int(i64::from(place));
        made.put(b"First", whole(self.first));
        if let Some(last) = self.last {
            made.put(b"Last", whole(last));
        }
        match self.parity {
            Parity::All => {}
            Parity::Odd => made.name(b"Parity", b"Odd"),
            Parity::Even => made.name(b"Parity", b"Even"),
        }
    }

    /// The same read back.
    pub(crate) fn read(said: &Said<'_>) -> PageSet {
        PageSet {
            first: said.whole(b"First").unwrap_or_default(),
            last: said.whole(b"Last"),
            parity: match said.name(b"Parity").as_deref() {
                Some(b"Odd") => Parity::Odd,
                Some(b"Even") => Parity::Even,
                _ => Parity::All,
            },
        }
    }
}

/// The number a page is known by in a set of documents, whatever document it
/// is in: every page has the number after the last one's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatesCounter {
    /// What stands before the digits.
    pub prefix: String,
    /// What stands after them.
    pub suffix: String,
    /// How many digits there are at the least: a number with fewer has zeros
    /// before it.
    pub digits: u8,
    /// The number of the first page.
    pub start: u64,
}

impl Default for BatesCounter {
    /// Six digits from 1, with nothing before or after them.
    fn default() -> BatesCounter {
        BatesCounter {
            prefix: String::new(),
            suffix: String::new(),
            digits: 6,
            start: 1,
        }
    }
}

impl BatesCounter {
    /// `number` as a page bears it.
    #[must_use]
    pub fn text(&self, number: u64) -> String {
        let width = usize::from(self.digits);
        format!("{}{number:0width$}{}", self.prefix, self.suffix)
    }
}

/// What the tokens of a text stand for: which pages the text is on and how
/// they are numbered, the date, the name of the file, and a Bates counter.
///
/// | Token | What it stands for |
/// | --- | --- |
/// | `{page}` | the number of the page |
/// | `{last}` | the number of the last page of the run |
/// | `{pages}` | how many pages the document has |
/// | `{label}` | the page's label (12.4.2), or its place, counted from one, in a document that has none |
/// | `{date}` | the date, `2026-03-09` |
/// | `{file}` | the name of the file |
/// | `{bates}` | the page's Bates number |
/// | `{{`, `}}` | a brace |
///
/// Some take a format after a colon:
///
/// - a number: `i`, `I`, `a` or `A` for one in small or capital Roman
///   numerals or letters, as 12.4.2 counts them, and zeros for how many digits
///   it has at the least: `{page:000}` is `007`;
/// - `{date}`: `YYYY` or `YY`, `MM` or `M`, `DD` or `D`, `hh` or `h`, `mm` or
///   `m` and `ss` or `s`, two of a letter for two digits, and anything but
///   the letters from A to Z for itself: `{date:D.M.YYYY}` is `9.3.2026`;
/// - `{file:stem}` is the name without its extension.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tokens {
    /// The pages the text is on.
    pub pages: PageSet,
    /// The number of the first page of the run: `None`, unless it is set, for
    /// its place in the document, counted from one.
    pub start: Option<u32>,
    /// The date. It is the caller's: nothing here asks a clock.
    pub date: Date,
    /// The name of the file.
    pub file: Option<String>,
    /// How the pages are numbered with a Bates number, the first of those the
    /// text is on the first.
    pub bates: Option<BatesCounter>,
}

impl Tokens {
    /// Every page, numbered from one, on `date`.
    #[must_use]
    pub fn new(date: Date) -> Tokens {
        Tokens {
            pages: PageSet::default(),
            start: None,
            date,
            file: None,
            bates: None,
        }
    }

    /// What `text` says on the page at `index` of a document of `count` pages
    /// whose labels are `labels`, as [`crate::Document::page_labels`] has
    /// them; or `None` for a page the text is not on.
    ///
    /// # Errors
    ///
    /// [`TokenError`] for a token there is none of, or one that stands for
    /// something these tokens do not have.
    pub fn expand(
        &self,
        text: &str,
        index: u32,
        count: u32,
        labels: &[String],
    ) -> Result<Option<String>, TokenError> {
        let template = Template::new(text, self)?;
        let on = index < count && self.pages.contains(index);
        Ok(on.then(|| template.fill(self, index, count, labels)))
    }

    /// The entries of a set's dictionary that say all of this
    /// (`crate::marks`).
    pub(super) fn write(&self, made: &mut Entries<'_>) {
        let whole = |number: u32| Object::Int(i64::from(number));
        self.pages.write(made);
        if let Some(start) = self.start {
            made.put(b"Start", whole(start));
        }
        made.date(b"Date", self.date);
        if let Some(file) = &self.file {
            made.text(b"File", file);
        }
        if let Some(counter) = &self.bates {
            made.within(b"Bates", |made| {
                made.text(b"Prefix", &counter.prefix);
                made.text(b"Suffix", &counter.suffix);
                made.put(b"Digits", whole(u32::from(counter.digits)));
                // In digits, since an integer object has no more than 32 bits
                // everywhere (Annex C).
                made.text(b"Start", &counter.start.to_string());
            });
        }
    }

    /// The same read back.
    pub(super) fn read(said: &Said<'_>) -> Tokens {
        let mut tokens = Tokens::new(said.date(b"Date").unwrap_or_default());
        tokens.pages = PageSet::read(said);
        tokens.start = said.whole(b"Start");
        tokens.file = said.text(b"File");
        tokens.bates = said.within(b"Bates", |said| BatesCounter {
            prefix: said.text(b"Prefix").unwrap_or_default(),
            suffix: said.text(b"Suffix").unwrap_or_default(),
            digits: said.whole(b"Digits").unwrap_or_default(),
            start: said
                .text(b"Start")
                .and_then(|start| start.parse().ok())
                .unwrap_or_default(),
        });
        tokens
    }

    /// The number of the page at `index`.
    fn number(&self, index: u32) -> u64 {
        let first = self.start.unwrap_or(self.pages.first.saturating_add(1));
        u64::from(first) + u64::from(index.saturating_sub(self.pages.first))
    }

    /// The Bates number of the page at `index`.
    pub(crate) fn bates(&self, index: u32) -> Option<u64> {
        let before = u64::from(self.pages.before(index));
        Some(self.bates.as_ref()?.start.saturating_add(before))
    }
}

/// A token that stands for nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenError {
    /// Where in the text it starts, in bytes.
    pub at: usize,
    /// What is wrong with it.
    pub problem: TokenProblem,
}

/// What is wrong with a token.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TokenProblem {
    /// A `{` that no `}` follows.
    ///
    /// Remedy: write the `}`, or `{{` where a brace itself is meant.
    Unclosed,
    /// A `}` with no `{` before it. One meant as itself is written twice.
    ///
    /// Remedy: write `}}` where a brace itself is meant.
    Unopened,
    /// There is no token of this name.
    ///
    /// Remedy: write one of the tokens that `docs/features/editing.md` lists.
    Unknown(String),
    /// The token does not take this format.
    ///
    /// Remedy: write the format that the token takes, or none.
    Format(String),
    /// `{file}`, and there is no file name.
    ///
    /// Remedy: say the file's name, or leave the token out.
    NoFileName,
    /// `{bates}`, and there is no counter.
    ///
    /// Remedy: write the number where a Bates numbering is asked for, or leave
    /// the token out.
    NoCounter,
}

impl core::fmt::Display for TokenError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match &self.problem {
            TokenProblem::Unclosed => f.write_str("a `{` that no `}` closes")?,
            TokenProblem::Unopened => f.write_str("a `}` that no `{` opens")?,
            TokenProblem::Unknown(name) => write!(f, "no token is named `{name}`")?,
            TokenProblem::Format(format) => write!(f, "no format `{format}` of this token")?,
            TokenProblem::NoFileName => f.write_str("`{file}` with no file name given")?,
            TokenProblem::NoCounter => f.write_str("`{bates}` with no counter given")?,
        }
        write!(f, ", at byte {}", self.at)
    }
}

impl std::error::Error for TokenError {}

/// A text taken apart at its tokens, each one that can be filled in.
pub(crate) struct Template {
    parts: Vec<Part>,
}

enum Part {
    Text(String),
    Page(Digits),
    Last(Digits),
    Pages(Digits),
    Label,
    Date(Vec<Component>),
    File { stem: bool },
    Bates,
}

/// How a number is written.
#[derive(Clone, Copy)]
enum Digits {
    /// In digits, so many at the least.
    AtLeast(usize),
    Style(LabelStyle),
}

/// A piece of a date.
enum Component {
    Text(char),
    /// The year, whole or its last two digits.
    Year {
        whole: bool,
    },
    /// The month, day, hour, minute or second, in two digits or as few as it
    /// takes.
    Part {
        of: char,
        two: bool,
    },
}

impl Template {
    /// `text`, whose tokens are to stand for what `tokens` has.
    pub(crate) fn new(text: &str, tokens: &Tokens) -> Result<Template, TokenError> {
        let mut parts = Vec::new();
        let mut plain = String::new();
        let mut rest = text;
        while let Some(brace) = rest.find(['{', '}']) {
            let at = text.len() - rest.len() + brace;
            let wrong = |problem| TokenError { at, problem };
            let (before, from) = rest.split_at(brace);
            plain.push_str(before);
            if let Some(after) = from.strip_prefix("{{") {
                plain.push('{');
                rest = after;
            } else if let Some(after) = from.strip_prefix("}}") {
                plain.push('}');
                rest = after;
            } else if let Some(inner) = from.strip_prefix('{') {
                let Some((token, after)) = inner.split_once('}') else {
                    return Err(wrong(TokenProblem::Unclosed));
                };
                if !plain.is_empty() {
                    parts.push(Part::Text(std::mem::take(&mut plain)));
                }
                parts.push(Part::of(token, tokens).map_err(wrong)?);
                rest = after;
            } else {
                return Err(wrong(TokenProblem::Unopened));
            }
        }
        plain.push_str(rest);
        if !plain.is_empty() {
            parts.push(Part::Text(plain));
        }
        Ok(Template { parts })
    }

    /// Whether it has the page's Bates number in it.
    pub(super) fn counts(&self) -> bool {
        self.parts.iter().any(|part| matches!(part, Part::Bates))
    }

    /// The text on the page at `index` ([`Tokens::expand`]).
    pub(crate) fn fill(
        &self,
        tokens: &Tokens,
        index: u32,
        count: u32,
        labels: &[String],
    ) -> String {
        let mut out = String::new();
        for part in &self.parts {
            match part {
                Part::Text(text) => out.push_str(text),
                Part::Page(digits) => digits.write(&mut out, tokens.number(index)),
                Part::Last(digits) => {
                    let last = tokens.pages.end(count).saturating_sub(1);
                    digits.write(&mut out, tokens.number(last));
                }
                Part::Pages(digits) => digits.write(&mut out, u64::from(count)),
                Part::Label => match labels.get(index as usize) {
                    Some(label) => out.push_str(label),
                    None => out.push_str(&(u64::from(index) + 1).to_string()),
                },
                Part::Date(components) => {
                    for component in components {
                        component.write(&mut out, &tokens.date);
                    }
                }
                Part::File { stem } => {
                    let name = tokens.file.as_deref().unwrap_or_default();
                    let cut = name
                        .rsplit_once('.')
                        .filter(|(cut, _)| *stem && !cut.is_empty());
                    out.push_str(cut.map_or(name, |(cut, _)| cut));
                }
                Part::Bates => {
                    if let (Some(counter), Some(number)) = (&tokens.bates, tokens.bates(index)) {
                        out.push_str(&counter.text(number));
                    }
                }
            }
        }
        out
    }
}

impl Part {
    /// The token `token`, what stands between its braces.
    fn of(token: &str, tokens: &Tokens) -> Result<Part, TokenProblem> {
        let (name, format) = match token.split_once(':') {
            Some((name, format)) => (name, Some(format)),
            None => (token, None),
        };
        let refused = |format: &str| Err(TokenProblem::Format(format.to_owned()));
        let part = match name {
            "page" => return Digits::of(format).map(Part::Page),
            "last" => return Digits::of(format).map(Part::Last),
            "pages" => return Digits::of(format).map(Part::Pages),
            "date" => return Component::all(format.unwrap_or("YYYY-MM-DD")).map(Part::Date),
            "file" => match (&tokens.file, format) {
                (None, _) => return Err(TokenProblem::NoFileName),
                (Some(_), None) => return Ok(Part::File { stem: false }),
                (Some(_), Some("stem")) => return Ok(Part::File { stem: true }),
                (Some(_), Some(format)) => return refused(format),
            },
            "label" => Part::Label,
            "bates" if tokens.bates.is_some() => Part::Bates,
            "bates" => return Err(TokenProblem::NoCounter),
            _ => return Err(TokenProblem::Unknown(name.to_owned())),
        };
        match format {
            Some(format) => refused(format),
            None => Ok(part),
        }
    }
}

impl Digits {
    fn of(format: Option<&str>) -> Result<Digits, TokenProblem> {
        let style = match format {
            None => return Ok(Digits::AtLeast(1)),
            Some("i") => LabelStyle::RomanLower,
            Some("I") => LabelStyle::RomanUpper,
            Some("a") => LabelStyle::LettersLower,
            Some("A") => LabelStyle::LettersUpper,
            Some(zeros)
                if !zeros.is_empty() && zeros.len() <= 20 && zeros.trim_matches('0').is_empty() =>
            {
                return Ok(Digits::AtLeast(zeros.len()));
            }
            Some(other) => return Err(TokenProblem::Format(other.to_owned())),
        };
        Ok(Digits::Style(style))
    }

    fn write(self, out: &mut String, number: u64) {
        match self {
            Digits::AtLeast(width) => {
                let _ = write!(out, "{number:0width$}");
            }
            Digits::Style(style) => {
                out.push_str(&format_number(
                    style,
                    i64::try_from(number).unwrap_or(i64::MAX),
                ));
            }
        }
    }
}

impl Component {
    /// The pieces of a date written as `format`.
    fn all(format: &str) -> Result<Vec<Component>, TokenProblem> {
        let refused = || TokenProblem::Format(format.to_owned());
        let mut out = Vec::new();
        let mut rest = format;
        while let Some(first) = rest.chars().next() {
            let after = rest.trim_start_matches(first);
            let run = rest.len() - after.len();
            if !first.is_ascii_alphabetic() {
                out.push(Component::Text(first));
                rest = rest.get(first.len_utf8()..).unwrap_or_default();
                continue;
            }
            out.push(match (first, run) {
                ('Y', 4) => Component::Year { whole: true },
                ('Y', 2) => Component::Year { whole: false },
                ('M' | 'D' | 'h' | 'm' | 's', 1 | 2) => Component::Part {
                    of: first,
                    two: run == 2,
                },
                _ => return Err(refused()),
            });
            rest = after;
        }
        if out.is_empty() {
            return Err(refused());
        }
        Ok(out)
    }

    fn write(&self, out: &mut String, date: &Date) {
        let _ = match self {
            Component::Text(c) => out.write_char(*c),
            Component::Year { whole: true } => write!(out, "{:04}", date.year),
            Component::Year { whole: false } => write!(out, "{:02}", date.year.rem_euclid(100)),
            Component::Part { of, two } => {
                let value = match of {
                    'M' => date.month,
                    'D' => date.day,
                    'h' => date.hour,
                    'm' => date.minute,
                    _ => date.second,
                };
                let width = if *two { 2 } else { 1 };
                write!(out, "{value:0width$}")
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_counted_among_those_of_its_set() {
        for parity in [Parity::All, Parity::Odd, Parity::Even] {
            for (first, last) in [
                (0, None),
                (1, None),
                (2, Some(6)),
                (3, Some(6)),
                (9, Some(2)),
            ] {
                let set = PageSet {
                    first,
                    last,
                    parity,
                };
                let of: Vec<u32> = set.of(8).collect();
                let expected: Vec<u32> = (0..8)
                    .filter(|index| *index >= first && last.is_none_or(|last| *index <= last))
                    .filter(|index| match parity {
                        Parity::All => true,
                        Parity::Odd => [0, 2, 4, 6].contains(index),
                        Parity::Even => [1, 3, 5, 7].contains(index),
                    })
                    .collect();
                assert_eq!(of, expected, "{set:?}");
                for (before, index) in (0..).zip(of) {
                    assert_eq!(set.before(index), before, "{index} of {set:?}");
                }
            }
        }
    }

    #[test]
    fn a_bates_number_has_its_digits_at_the_least() {
        let counter = BatesCounter {
            prefix: "ABC-".to_owned(),
            suffix: "/x".to_owned(),
            digits: 4,
            start: 1,
        };
        assert_eq!(counter.text(7), "ABC-0007/x");
        assert_eq!(counter.text(123_456), "ABC-123456/x");
        assert_eq!(BatesCounter::default().text(1), "000001");
    }
}
