//! What the rows and the blocks of a page are, by how they are set and what they
//! open with: the rules `docs/design/markdown-export.md` states once, for the
//! export and for whatever else classifies the same text.
//!
//! A row is given as what the rules read of it, its [`Setting`]. Which rows start
//! a paragraph the document's own say between them ([`paragraphs`]); a paragraph
//! is a heading or none by the size and the weight of its letters
//! ([`Body::heading`]); and those that open with a mark ([`Mark`]) are the items
//! of lists ([`lists`]).

use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_content::sentence_boundaries;
use tinker_pdf_cos::ListNumbering;

pub(crate) mod lists;
pub(crate) mod paragraphs;

/// How a row of text is set. Its places are along the way it runs, in the page's
/// units, and further in is always more: in text read from the right they are
/// counted from there.
#[derive(Clone, Debug, Default)]
pub(crate) struct Setting {
    /// The column of a page or the cell of a table it is in, by a number no other
    /// has.
    pub(crate) flow: usize,
    /// The rows that end where it may: those of its flow, or those that stand
    /// beside one picture.
    pub(crate) edge: usize,
    /// Which way it runs, as a vector one long.
    pub(crate) along: (f64, f64),
    /// Where it starts and where it ends.
    pub(crate) from: f64,
    pub(crate) to: f64,
    /// Its foot and its top, up from the way it runs, with all that stands on it.
    pub(crate) rise: (f64, f64),
    pub(crate) size: f64,
    /// How wide its first word is, as far as a line may end after it.
    pub(crate) word: f64,
    /// What its first letter or digit is.
    pub(crate) opens: Opens,
    /// Whether it ends as a sentence does ([`ends_a_sentence`]), and its last
    /// character.
    pub(crate) ends: bool,
    pub(crate) last: Option<char>,
    /// Whether a gap that no space of a line is as wide as, or a leader, sets its
    /// parts apart.
    pub(crate) parts: bool,
    /// Whether it is a formula set apart from the text.
    pub(crate) apart: bool,
    pub(crate) letters: Letters,
    /// The mark it opens with, where that may be the mark of a list's item.
    pub(crate) mark: Option<Mark>,
}

impl Setting {
    /// Takes it to start `less` further out than it does, with the mark it opens with.
    pub(crate) fn set_out(&mut self, less: f64) {
        self.from -= less;
        if let Some(mark) = &mut self.mark {
            mark.from -= less;
            mark.text -= less;
        }
    }
}

/// What the first letter or digit of a row says of the row before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Opens {
    /// That it goes on: a small letter.
    Low,
    /// Nothing: a letter of a script that has none.
    #[default]
    Even,
    /// That it may end there: a capital or a digit.
    High,
}

impl Opens {
    pub(crate) fn of(text: &str) -> Opens {
        match text.chars().find(|c| c.is_alphanumeric()) {
            Some(c) if c.is_lowercase() => Opens::Low,
            Some(c) if c.is_uppercase() || c.is_numeric() => Opens::High,
            _ => Opens::Even,
        }
    }
}

/// How the characters of a row or of a block are set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Letters {
    /// How many are set at each size, in tenths of a point, white space aside.
    sizes: BTreeMap<u32, usize>,
    /// How many are letters, how many of those are bold, and the least size one
    /// is set at.
    count: usize,
    bold: usize,
    least: u32,
}

impl Letters {
    /// Counts the characters of `text`, set at `size` tenths of a point and `bold`
    /// or not.
    pub(crate) fn count(&mut self, text: &str, size: u32, bold: bool) {
        let mut all = 0usize;
        for c in text.chars().filter(|c| !c.is_whitespace()) {
            all += 1;
            if c.is_alphabetic() {
                self.least = if self.count == 0 {
                    size
                } else {
                    self.least.min(size)
                };
                self.count += 1;
                self.bold += usize::from(bold);
            }
        }
        if all > 0 {
            *self.sizes.entry(size).or_default() += all;
        }
    }

    pub(crate) fn add(&mut self, other: &Letters) {
        for (size, count) in &other.sizes {
            *self.sizes.entry(*size).or_default() += count;
        }
        self.least = match (self.count, other.count) {
            (0, _) => other.least,
            (_, 0) => self.least,
            _ => self.least.min(other.least),
        };
        self.count += other.count;
        self.bold += other.bold;
    }

    /// The size the most of them are set at, the smaller on a tie.
    fn size(&self) -> Option<u32> {
        most(self.sizes.iter().map(|(size, count)| (*size, *count)))
    }

    fn are_bold(&self) -> bool {
        self.count > 0 && self.bold == self.count
    }

    /// Whether the two are of one size and one weight.
    fn are_set_as(&self, other: &Letters) -> bool {
        self.size() == other.size() && self.are_bold() == other.are_bold()
    }
}

/// The most common of `counted`, the first on a tie.
fn most<T>(counted: impl Iterator<Item = (T, usize)>) -> Option<T> {
    let mut most: Option<(T, usize)> = None;
    for (value, count) in counted {
        if most.as_ref().is_none_or(|(_, held)| count > *held) {
            most = Some((value, count));
        }
    }
    most.map(|(value, _)| value)
}

/// `size` in tenths of a point.
pub(crate) fn tenths(size: f64) -> u32 {
    (size * 10.0).round() as u32
}

/// How the text of a document is set, which its headings are told from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Body {
    /// The size the most of its characters are set at, in tenths of a point.
    size: u32,
    /// Whether the most of its letters are bold, so that boldness says nothing.
    bold: bool,
}

/// The most rows a heading is set in.
const MAX_HEADING_ROWS: usize = 3;

impl Body {
    /// What the `letters` of a document's text say; `None` where it has none.
    pub(crate) fn of(letters: &Letters) -> Option<Body> {
        Some(Body {
            size: letters.size()?,
            bold: letters.bold * 2 > letters.count,
        })
    }

    /// Whether `letters` are each set larger than the text by the least step of a
    /// typographic scale or more, 1.15 times its size.
    fn is_under(&self, letters: &Letters) -> bool {
        letters.count > 0 && u64::from(letters.least) * 100 >= u64::from(self.size) * 115
    }

    /// The size, in tenths of a point, of the heading that `rows` are: up to three
    /// rows whose letters are all set larger than the text, or are all bold and no
    /// smaller than it, one row where they are of its size. A row that ends as a
    /// sentence does is the end of none, though one set larger may ask or exclaim.
    fn heading(&self, rows: &[&Setting]) -> Option<u32> {
        let last = rows.last().and_then(|row| row.last)?;
        let mut letters = Letters::default();
        rows.iter().for_each(|row| letters.add(&row.letters));
        let larger = self.is_under(&letters);
        let ends = match last {
            '.' | ',' | ';' | ':' => true,
            '\u{3001}' | '\u{3002}' | '\u{FF0C}' | '\u{FF0E}' | '\u{FF1A}' | '\u{FF1B}' => true,
            '!' | '?' | '\u{FF01}' | '\u{FF1F}' => !larger,
            _ => false,
        };
        // A size is a tenth of a point near. What is in parts is a line of a table, or
        // of a list of the headings.
        let parts = rows.iter().any(|row| row.parts);
        let bold = !(self.bold || parts) && letters.are_bold() && letters.least + 1 >= self.size;
        let rows =
            rows.len() == 1 || letters.least > self.size + 1 && rows.len() <= MAX_HEADING_ROWS;
        ((larger || bold) && rows && !ends)
            .then(|| letters.size())
            .flatten()
    }
}

/// Whether the words of a row, each with where it starts and where it ends, are set
/// in parts, each at a place of its own: a gap no line's spaces are as wide as sets
/// two of them apart, the one after a leading number aside, or a leader does.
pub(crate) fn is_in_parts<'w>(
    words: impl Iterator<Item = (&'w str, (f64, f64))>,
    size: f64,
) -> bool {
    let is_number = |word: &str| {
        let one = word.chars().count() == 1;
        let mut numbers = word.chars().filter(|c| !".()".contains(*c));
        one || MarkKind::of(word).is_some() || numbers.all(char::is_numeric)
    };
    let mut dots = 0usize;
    let mut end: Option<f64> = None;
    for (at, (word, (from, to))) in words.enumerate() {
        if end.is_some_and(|end| from - end >= PARTS * size) {
            return true;
        }
        end = (at > 0 || !is_number(word)).then_some(to);
        for c in word.chars() {
            dots = match c {
                '.' | '\u{B7}' | '_' => dots + 1,
                '\u{2026}' => dots + 3,
                _ => 0,
            };
            if dots >= LEADER {
                return true;
            }
        }
    }
    false
}

/// How wide the gap between two parts of a row is, in ems, and how many dots there
/// are in the leader between two.
const PARTS: f64 = 2.0;
const LEADER: usize = 4;

/// The level of the headings of each of `sizes`, in tenths of a point: those within
/// a twentieth of the next larger are of its level, the largest of the first, and
/// what comes after the sixth is of the sixth.
pub(crate) fn levels(sizes: &BTreeSet<u32>) -> BTreeMap<u32, u8> {
    let mut levels = BTreeMap::new();
    let mut level = 0u8;
    let mut above: Option<u32> = None;
    for size in sizes.iter().rev() {
        let near = |above: u32| u64::from(*size) * 20 >= u64::from(above) * 19;
        if !above.replace(*size).is_some_and(near) {
            level = (level + 1).min(6);
        }
        levels.insert(*size, level);
    }
    levels
}

/// What a row opens with, where an item of a list opens so.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mark {
    /// It as the page draws it.
    pub(crate) label: String,
    pub(crate) kind: MarkKind,
    /// Where it starts, and where the text after it does.
    pub(crate) from: f64,
    pub(crate) text: f64,
    /// Whether an artifact scope draws it before the text, as nothing but the mark
    /// of an item is drawn.
    pub(crate) aside: bool,
    /// Whether the number before it or the one after it stands where it does in the
    /// document ([`lists::pair`]).
    pub(crate) paired: bool,
}

impl Mark {
    /// Whether the row it opens is the first of an item whatever is round it.
    fn is_sure(&self) -> bool {
        self.kind == MarkKind::Bullet || self.aside || self.paired
    }
}

/// What the mark of an item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum MarkKind {
    /// A bullet, which text has nowhere else.
    Bullet,
    /// A dash, an asterisk, a plus sign or a middle dot, which it has.
    Dash,
    /// A number with a full stop after it.
    Stopped,
    /// A number with a bracket after it.
    Closed,
    /// A number in brackets.
    Enclosed,
}

impl MarkKind {
    /// What `label`, the first word of a row, is; `None` where no item opens so.
    pub(crate) fn of(label: &str) -> Option<MarkKind> {
        let mut chars = label.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            return match c {
                '-' | '*' | '+' | '\u{B7}' | '\u{2013}' | '\u{2014}' => Some(MarkKind::Dash),
                _ => is_bullet(c).then_some(MarkKind::Bullet),
            };
        }
        let enclosed = label
            .strip_prefix('(')
            .and_then(|rest| rest.strip_suffix(')'));
        let (kind, number) = match (enclosed, label.strip_suffix('.')) {
            (Some(number), _) => (MarkKind::Enclosed, number),
            (None, Some(number)) => (MarkKind::Stopped, number),
            (None, None) => (MarkKind::Closed, label.strip_suffix(')')?),
        };
        let reads = |numbering: Numbering| numbering.read(number).is_some();
        Numbering::ALL.into_iter().any(reads).then_some(kind)
    }

    pub(crate) fn is_number(self) -> bool {
        !matches!(self, MarkKind::Bullet | MarkKind::Dash)
    }
}

/// Whether `c` by itself is a bullet: U+2022, U+2023 or U+2043, a geometric shape, a
/// ballot box, a dingbat that is no number and no quotation mark, or a code of a
/// face of symbols, which stand in the private use area from U+F020 on.
fn is_bullet(c: char) -> bool {
    matches!(
        c,
        '\u{2022}'
            | '\u{2023}'
            | '\u{2043}'
            | '\u{25A0}'..='\u{25FF}'
            | '\u{2610}'..='\u{2612}'
            | '\u{2700}'..='\u{275A}'
            | '\u{2761}'..='\u{2767}'
            | '\u{2794}'..='\u{27BF}'
            | '\u{F020}'..='\u{F0FF}'
    )
}

/// Whether `label`, one character in the face `face` before text in the face
/// `text`, is a bullet by its face: one of symbols, whatever its code reads as, or
/// for the letter `o` a typewriter's, as word processors draw the bullets of lists
/// in lists.
pub(crate) fn is_bullet_by_face(label: &str, face: &str, text: &str) -> bool {
    const SYMBOLS: [&str; 4] = ["symbol", "wingdings", "webdings", "dingbats"];
    let one = label.chars().count() == 1;
    let (face, text) = (face.to_ascii_lowercase(), text.to_ascii_lowercase());
    let alone = |name: &str| face.contains(name) && !text.contains(name);
    one && (SYMBOLS.into_iter().any(alone) || label == "o" && alone("courier"))
}

/// Whether `word`, the last of a row, ends a sentence, or ends as what introduces
/// another text does, in a colon or a semicolon.
pub(crate) fn ends_a_sentence(word: &str) -> bool {
    let closes = |c: char| ")]}\"'\u{BB}\u{2019}\u{201D}\u{300D}".contains(c);
    let introduces = [':', ';', '\u{2026}', '\u{FF1A}', '\u{FF1B}'];
    let next = format!("{word} A");
    word.trim_end_matches(closes).ends_with(introduces)
        || sentence_boundaries(&next).contains(&(next.len() - 1))
}

/// How the items of a list are numbered, in letters of either case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Numbering {
    /// `1`, `2`, `3`.
    Decimal,
    /// `a`, `b`, `c`, and after `z`, `aa`.
    Alphabetic,
    /// `i`, `ii`, `iii`.
    Roman,
}

impl Numbering {
    /// The numbering a list's `/ListNumbering` states (14.8.5.5), or `None`
    /// where it says no more than that there is one.
    pub(crate) fn stated(numbering: ListNumbering) -> Option<Numbering> {
        match numbering {
            ListNumbering::Decimal => Some(Numbering::Decimal),
            ListNumbering::UpperAlpha | ListNumbering::LowerAlpha => Some(Numbering::Alphabetic),
            ListNumbering::UpperRoman | ListNumbering::LowerRoman => Some(Numbering::Roman),
            _ => None,
        }
    }

    const ALL: [Numbering; 3] = [Numbering::Decimal, Numbering::Roman, Numbering::Alphabetic];

    /// The number `body` writes, a label with nothing about it.
    fn read(self, body: &str) -> Option<i32> {
        match self {
            Numbering::Decimal => {
                let digits = body.len() <= MAX_DIGITS && body.bytes().all(|b| b.is_ascii_digit());
                body.parse().ok().filter(|_| digits)
            }
            Numbering::Alphabetic => {
                let mut letters = body.bytes();
                let first = letters.next().filter(u8::is_ascii_alphabetic)?;
                let alike = letters.clone().all(|b| b == first) && body.len() <= MAX_ALPHABETIC;
                let place = i32::from(first.to_ascii_lowercase() - b'a') + 1;
                let times = i32::try_from(letters.len()).ok()?;
                // `aa` after `z`, as a word processor numbers on.
                alike.then(|| times * 26 + place)
            }
            Numbering::Roman => roman(body),
        }
    }
}

/// The most digits a list's number has: CommonMark's (5.2).
pub(crate) const MAX_DIGITS: usize = 9;

/// The most letters of an alphabetic number: `zz` is the fifty-second.
const MAX_ALPHABETIC: usize = 2;

/// The most letters of a roman number: `lxxxiii`, and every number under it.
const MAX_ROMAN: usize = 7;

/// The number `body` writes in roman numerals, of one case and in their one
/// form.
fn roman(body: &str) -> Option<i32> {
    const PARTS: [(&str, i32); 13] = [
        ("m", 1000),
        ("cm", 900),
        ("d", 500),
        ("cd", 400),
        ("c", 100),
        ("xc", 90),
        ("l", 50),
        ("xl", 40),
        ("x", 10),
        ("ix", 9),
        ("v", 5),
        ("iv", 4),
        ("i", 1),
    ];
    let one_case = body.bytes().all(|b| b.is_ascii_lowercase())
        || body.bytes().all(|b| b.is_ascii_uppercase());
    if body.is_empty() || body.len() > MAX_ROMAN || !one_case {
        return None;
    }
    let body = body.to_ascii_lowercase();
    let mut rest = body.as_str();
    let mut value = 0;
    for (part, worth) in PARTS {
        while let Some(after) = rest.strip_prefix(part) {
            (rest, value) = (after, value + worth);
        }
    }
    let mut written = String::new();
    let mut left = value;
    for (part, worth) in PARTS {
        while left >= worth {
            written.push_str(part);
            left -= worth;
        }
    }
    (rest.is_empty() && written == body).then_some(value)
}

/// What a label says with the marks about it taken off: `1` of `1.`, `(1)`,
/// `1)` and `1`, and the last of the numbers of `2.1.`.
fn body(label: &str) -> &str {
    let label = label.trim();
    let inner = label
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
        .or_else(|| label.strip_suffix(['.', ')']))
        .unwrap_or(label);
    match inner.rsplit_once('.') {
        Some((before, last))
            if before.bytes().all(|b| b.is_ascii_digit() || b == b'.') && !before.is_empty() =>
        {
            last
        }
        _ => inner,
    }
}

/// The number each of `labels` has, as the labels of one list: read as
/// `stated` says they are, or else as the first two of them follow one
/// another, or as the first reads by itself: one letter as that letter, but
/// `i`, which a list begins at, as the numeral. All `None` where the first is
/// no number.
pub(crate) fn numbered(labels: &[Option<&str>], stated: Option<Numbering>) -> Vec<Option<i32>> {
    let label = |at: usize| labels.get(at).copied().flatten().map(body);
    let reads = |numbering: &Numbering| label(0).and_then(|body| numbering.read(body));
    let goes_on = |numbering: &Numbering| {
        let second = label(1).and_then(|body| numbering.read(body));
        reads(numbering)
            .zip(second)
            .is_some_and(|(a, b)| a.checked_add(1) == Some(b))
    };
    let of = stated
        .or_else(|| Numbering::ALL.into_iter().find(goes_on))
        .or_else(|| {
            let mut others = Numbering::ALL;
            if label(0).is_some_and(|body| body.len() == 1 && !body.eq_ignore_ascii_case("i")) {
                others.reverse();
            }
            others
                .into_iter()
                .find(|numbering| reads(numbering).is_some())
        });
    (0..labels.len())
        .map(|at| of.and_then(|numbering| numbering.read(label(at)?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Setting {
        /// A row of the flow 0 that says `text` in letters six wide and ten high from
        /// `from` on, `at` rows down, with the mark it opens with.
        pub(crate) fn row(at: usize, from: f64, text: &str) -> Setting {
            let mut letters = Letters::default();
            letters.count(text, 100, false);
            let width = |text: &str| 6.0 * text.chars().count() as f64;
            let word = text.split(' ').next().unwrap_or("");
            let mark = MarkKind::of(word).map(|kind| Mark {
                label: word.to_string(),
                kind,
                from,
                text: from + width(word) + 6.0,
                aside: false,
                paired: false,
            });
            Setting {
                along: (1.0, 0.0),
                from,
                to: from + width(text),
                rise: (-12.0 * at as f64, 10.0 - 12.0 * at as f64),
                size: 10.0,
                word: width(word),
                opens: Opens::of(text),
                ends: ends_a_sentence(text.rsplit(' ').next().unwrap_or("")),
                last: text.chars().next_back(),
                letters,
                mark,
                ..Setting::default()
            }
        }

        fn set(mut self, size: u32, bold: bool, text: &str) -> Setting {
            self.letters = Letters::default();
            self.letters.count(text, size, bold);
            self
        }
    }

    /// The size of the heading a row of `text` set at `size` tenths and `bold` or not
    /// is, `rows` times over, where the text of the document is of ten points.
    fn heading(size: u32, bold: bool, text: &str, rows: usize) -> Option<u32> {
        let mut letters = Letters::default();
        letters.count("the text of the document", 100, false);
        let body = Body::of(&letters).expect("it has letters");
        let row = Setting::row(0, 0.0, text).set(size, bold, text);
        body.heading(&vec![&row; rows])
    }

    #[test]
    fn a_heading_is_larger_than_the_text_or_bold() {
        assert_eq!(heading(115, false, "Larger", 1), Some(115));
        assert_eq!(heading(114, false, "Not by a step", 1), None);
        assert_eq!(heading(100, true, "Bold", 1), Some(100));
        assert_eq!(heading(99, true, "Bold, but for the rounding", 1), Some(99));
        assert_eq!(heading(98, true, "Bold and small", 1), None);
        assert_eq!(heading(200, false, "On three rows", 3), Some(200));
        assert_eq!(heading(200, false, "On four", 4), None);
        assert_eq!(heading(100, true, "Bold on two", 2), None);
        // What ends as a sentence does.
        for text in ["It ends.", "This too:", "\u{5b8c}\u{3002}"] {
            assert_eq!(heading(200, true, text, 1), None, "{text}");
        }
        assert_eq!(heading(200, false, "Does it?", 1), Some(200));
        assert_eq!(heading(100, true, "Does it?", 1), None);
        // No letters: a number by itself.
        assert_eq!(heading(200, false, "12", 1), None);
    }

    #[test]
    fn one_word_that_is_not_bold_or_not_larger_is_enough_for_none() {
        let mut letters = Letters::default();
        letters.count("the text of the document", 100, false);
        let body = Body::of(&letters).expect("it has letters");
        let mut row = Setting::row(0, 0.0, "Most of it").set(100, true, "Most of");
        row.letters.count("it", 100, false);
        assert_eq!(body.heading(&[&row]), None);
        let mut row = Setting::row(0, 0.0, "Most of it").set(200, false, "Most of");
        row.letters.count("it", 100, false);
        assert_eq!(body.heading(&[&row]), None);
        // Where the text is bold, boldness says nothing.
        letters.count("and the most of it is bold as this is", 100, true);
        let body = Body::of(&letters).expect("it has letters");
        let row = Setting::row(0, 0.0, "Bold").set(100, true, "Bold");
        assert_eq!(body.heading(&[&row]), None);
    }

    #[test]
    fn sizes_within_a_twentieth_are_of_one_level() {
        let levels = levels(&BTreeSet::from([
            240, 180, 172, 164, 140, 120, 110, 100, 80,
        ]));
        let levels: Vec<u8> = levels.values().rev().copied().collect();
        assert_eq!(levels, [1, 2, 2, 2, 3, 4, 5, 6, 6]);
    }

    #[test]
    fn a_mark_is_of_the_kind_it_is_drawn_as() {
        let kinds = [
            ("\u{2022}", Some(MarkKind::Bullet)),
            ("\u{25aa}", Some(MarkKind::Bullet)),
            ("\u{f0b7}", Some(MarkKind::Bullet)),
            ("-", Some(MarkKind::Dash)),
            ("\u{b7}", Some(MarkKind::Dash)),
            ("1.", Some(MarkKind::Stopped)),
            ("iv.", Some(MarkKind::Stopped)),
            ("b)", Some(MarkKind::Closed)),
            ("(12)", Some(MarkKind::Enclosed)),
            // A numeral among the dingbats, a number alone or with a point in it, and
            // words with a stop.
            ("\u{2776}", None),
            ("1", None),
            ("3.5", None),
            ("2.1.", None),
            ("Mr.", None),
            ("o", None),
            ("--", None),
            ("", None),
        ];
        for (label, kind) in kinds {
            assert_eq!(MarkKind::of(label), kind, "{label}");
        }
        assert!(is_bullet_by_face(
            "\u{2021}",
            "ABCDEF+SymbolMT",
            "Times-Roman"
        ));
        assert!(is_bullet_by_face("o", "CourierNewPSMT", "Calibri"));
        assert!(!is_bullet_by_face("o", "Courier", "Courier"));
        assert!(!is_bullet_by_face("a", "Courier", "Calibri"));
        assert!(!is_bullet_by_face("ab", "Symbol", "Calibri"));
    }

    #[test]
    fn a_row_is_in_parts_where_a_gap_or_a_leader_is() {
        let parts = |words: &[(&str, f64, f64)]| {
            let words = words.iter().map(|(word, from, to)| (*word, (*from, *to)));
            is_in_parts(words, 10.0)
        };
        assert!(!parts(&[("a", 0.0, 6.0), ("line", 9.0, 30.0)]));
        assert!(parts(&[("Name", 0.0, 24.0), ("Size", 44.0, 60.0)]));
        // The gap after a number is its own.
        assert!(!parts(&[("1.2", 0.0, 18.0), ("Size", 44.0, 60.0)]));
        assert!(parts(&[
            ("One", 0.0, 18.0),
            ("....", 20.0, 30.0),
            ("7", 31.0, 37.0)
        ]));
        let dots = [
            (".", 20.0, 22.0),
            (".", 24.0, 26.0),
            (".", 28.0, 30.0),
            (".", 32.0, 34.0),
        ];
        assert!(parts(&dots));
        assert!(!parts(&dots[..3]));
    }

    #[test]
    fn a_row_ends_a_sentence_in_its_marks_or_what_introduces_another() {
        for word in [
            "end.",
            "end?",
            "end.\u{201d}",
            "these:",
            "wait\u{2026}",
            "\u{5b8c}\u{3002}",
        ] {
            assert!(ends_a_sentence(word), "{word}");
        }
        for word in ["and", "one,", "3.5", ""] {
            assert!(!ends_a_sentence(word), "{word}");
        }
    }

    fn read(labels: &[&str]) -> Vec<Option<i32>> {
        let labels: Vec<Option<&str>> = labels.iter().map(|label| Some(*label)).collect();
        numbered(&labels, None)
    }

    #[test]
    fn a_label_reads_as_the_number_its_list_goes_on_from() {
        assert_eq!(read(&["1.", "2.", "3."]), [Some(1), Some(2), Some(3)]);
        assert_eq!(read(&["(7)", "(9)"]), [Some(7), Some(9)]);
        assert_eq!(read(&["a)", "b)"]), [Some(1), Some(2)]);
        assert_eq!(read(&["z.", "aa."]), [Some(26), Some(27)]);
        assert_eq!(read(&["2.1", "2.2."]), [Some(1), Some(2)]);
        // One letter is that letter or a numeral, as the list goes on.
        assert_eq!(read(&["i.", "ii."]), [Some(1), Some(2)]);
        assert_eq!(read(&["i.", "j."]), [Some(9), Some(10)]);
        assert_eq!(read(&["i."]), [Some(1)]);
        assert_eq!(read(&["v."]), [Some(22)]);
        assert_eq!(read(&["iv."]), [Some(4)]);
        assert_eq!(read(&["C.", "D."]), [Some(3), Some(4)]);
        // No numbers: a bullet, a word, a numeral in no form, too many digits.
        for label in ["\u{2022}", "Note", "iiii.", "1234567890.", "", "Iv."] {
            assert_eq!(read(&[label, "2."])[0], None, "{label}");
        }
    }

    #[test]
    fn a_stated_numbering_says_what_a_letter_is() {
        let labels = [Some("c."), Some("d.")];
        let roman = numbered(&labels, Some(Numbering::Roman));
        assert_eq!(roman, [Some(100), Some(500)]);
        assert_eq!(numbered(&labels, Some(Numbering::Decimal)), [None, None]);
        assert_eq!(numbered(&[], None), []);
    }
}
