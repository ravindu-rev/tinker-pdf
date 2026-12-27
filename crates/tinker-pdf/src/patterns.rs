//! What a text has in it that says who somebody is or what they pay with: the numbers of cards
//! and bank accounts, the numbers a state gives a person, telephone numbers, e-mail addresses,
//! dates and the addresses of machines ([`Document::patterns`]).
//!
//! Each kind is told by how it is written and by a rule that a number which only looks like one
//! mostly breaks: a check digit, the length that a country gives its numbers, a day that the
//! calendar has. Where such a rule lets more than one number in a hundred of its length through,
//! the kind has to say its name as well ([`NationalId`]). Nothing is looked up anywhere, so what
//! is found has the shape of a number that somebody may have, and need not be one that anybody
//! does; and a number written as nobody writes them is not found.
//!
//! ```
//! use tinker_pdf::patterns::{self, PatternKind, PatternOptions};
//!
//! let text = "Paid by 4111-1111-1111-1111, refund to DE89 3704 0044 0532 0130 00.";
//! let found = patterns::find(text, &PatternOptions::default());
//! let found: Vec<(PatternKind, &str)> = found
//!     .iter()
//!     .map(|found| (found.kind, found.value.as_str()))
//!     .collect();
//! assert_eq!(
//!     found,
//!     [
//!         (PatternKind::CardNumber, "4111111111111111"),
//!         (PatternKind::Iban, "DE89370400440532013000"),
//!     ]
//! );
//!
//! // One digit is another: the card's check digit is not for this number.
//! assert!(patterns::find("4111-1111-1111-1112", &PatternOptions::default()).is_empty());
//! ```
//!
//! # How a text is read
//!
//! A page's text is [`Page::text`]'s, block by block in its order and line by line in each. A
//! value may go on over the end of a line, and not over the end of a block: what stands last in
//! one paragraph, column or cell and first in the next is not one value.
//!
//! - **Spaces.** Every space there is, a no-break, a figure or an ideographic one among them, is
//!   read as one, and so is the end of a line. A number that is written in groups has one between
//!   two of them. Two of them, a tab, or a gap wider than the letters are high, part two columns,
//!   and no value goes over that; the name of one may stand in the column beside it.
//! - **Dashes.** A hyphen, a no-break hyphen, a figure or an en dash and a minus sign are one
//!   dash. After it a line may end.
//! - **Full-width characters.** Digits, letters and signs of the full-width forms (U+FF01 to
//!   U+FF5E) are read as those of ASCII, and a ligature as its letters.
//! - **What is not seen**, a soft hyphen or a zero-width space, is passed over.
//!
//! A character is of one value at most. Where two kinds want it the one whose rule is the
//! stronger has it: a bank account before a card, both before a number of a state, and those
//! before an address, a date and a telephone number.
//!
//! What each kind is held to is in `docs/features/editing.md`, with the source of each rule.
//!
//! # What is found
//!
//! The numbers and the addresses in a document, each with where it stands and
//! what it is as other programs write it:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 12.0, 20.0, 170.0, "Write to office@a.example, or call");
//! #     page.text(b"F1", 12.0, 20.0, 150.0, "+41 44 668 18 00 before 9 March 2026.");
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::patterns::{PagePattern, PatternKind, PatternOptions};
//!
//! let found: Vec<PagePattern> = document.patterns(&PatternOptions::default());
//! let kinds: Vec<PatternKind> = found.iter().map(|one| one.kind).collect();
//! assert_eq!(kinds, [PatternKind::Email, PatternKind::PhoneNumber, PatternKind::Date]);
//! assert_eq!(
//!     (found[1].text.as_str(), found[1].value.as_str()),
//!     ("+41 44 668 18 00", "+41446681800")
//! );
//! assert_eq!(found[2].quads.len(), 1);
//! let page = document.page(0).ok_or("a page")?;
//! assert_eq!(page.patterns(&PatternOptions::default()).len(), 3);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! One kind alone, in a text that is of no page:
//!
//! ```
//! use tinker_pdf::patterns::{self, PatternOptions, TextPattern};
//!
//! let mut options = PatternOptions::nothing();
//! options.ibans = true;
//! let text = "From DE89 3704 0044 0532 0130 00 on 9 March 2026";
//! let found: Vec<TextPattern> = patterns::find(text, &options);
//! assert_eq!(found.len(), 1);
//! assert_eq!(found[0].value, "DE89370400440532013000");
//! assert_eq!(&text[found[0].range.clone()], "DE89 3704 0044 0532 0130 00");
//! ```
//!
//! The numbers that one state gives its people, and telephone numbers as they
//! are written within one country:
//!
//! ```
//! use tinker_pdf::patterns::{self, NationalId, PatternKind, PatternOptions, PhoneRegion};
//!
//! let mut options = PatternOptions::nothing();
//! options.national_ids = vec![NationalId::CanadianSin];
//! options.phone_numbers = true;
//! options.phone_regions = vec![PhoneRegion::NorthAmerica];
//! let found = patterns::find("SIN 046 454 286, call (416) 555-0134", &options);
//! let kinds: Vec<PatternKind> = found.iter().map(|one| one.kind).collect();
//! let expected = [PatternKind::NationalId(NationalId::CanadianSin), PatternKind::PhoneNumber];
//! assert_eq!(kinds, expected);
//! // Every state that there is a rule for is looked for unless a caller says which.
//! let all = PatternOptions::default().national_ids;
//! assert_eq!(all, NationalId::ALL);
//! assert!(PhoneRegion::ALL.contains(&PhoneRegion::NorthAmerica));
//! ```

mod dates;
mod forms;
mod internet;
mod national;
mod numbers;
mod phones;
#[cfg(test)]
mod tests;
mod text;

use std::ops::Range;

use tinker_pdf_content::{Quad, TextChar, TextPage};

pub use national::NationalId;
pub use phones::PhoneRegion;

use self::text::Text;
use crate::{Document, Page};

/// What is looked for ([`Document::patterns`]).
///
/// The default is every kind, with the numbers of every state there is a rule for, and of the
/// telephone numbers those that are written with the code of their country.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PatternOptions {
    /// Numbers of payment cards (ISO/IEC 7812-1): of a card scheme's own numbers and lengths, in
    /// one piece or in the groups they are printed in, whose last digit is the check digit.
    pub card_numbers: bool,
    /// International bank account numbers (ISO 13616-1): of the length and the make-up that the
    /// country they name gives them, in one piece or in groups of four, whose check digits are
    /// right.
    pub ibans: bool,
    /// Which numbers that a state gives a person, each by its own rule.
    pub national_ids: Vec<NationalId>,
    /// Telephone numbers written with a country's code (ITU-T E.123), `+44 20 7946 0958`: of a
    /// code that is assigned, and as long as the numbers of that country are.
    pub phone_numbers: bool,
    /// The regions whose numbers are found as they are written in the region itself,
    /// `020 7946 0958`, for the regions a document is of or for. None by default: what is a
    /// telephone number in one is any number in the next.
    pub phone_regions: Vec<PhoneRegion>,
    /// E-mail addresses (RFC 5321), a name and a domain of two labels or more.
    pub emails: bool,
    /// Days, in figures or with the name of their month in one of twelve languages, that the
    /// calendar has.
    pub dates: bool,
    /// Addresses of machines, of version 4 and of version 6 of the internet protocol.
    pub ip_addresses: bool,
}

impl Default for PatternOptions {
    fn default() -> PatternOptions {
        PatternOptions {
            card_numbers: true,
            ibans: true,
            national_ids: NationalId::ALL.to_vec(),
            phone_numbers: true,
            phone_regions: Vec::new(),
            emails: true,
            dates: true,
            ip_addresses: true,
        }
    }
}

impl PatternOptions {
    /// Nothing at all, for whoever turns on what they look for.
    #[must_use]
    pub fn nothing() -> PatternOptions {
        PatternOptions {
            card_numbers: false,
            ibans: false,
            national_ids: Vec::new(),
            phone_numbers: false,
            phone_regions: Vec::new(),
            emails: false,
            dates: false,
            ip_addresses: false,
        }
    }
}

/// What a value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum PatternKind {
    /// The number of a bank account.
    Iban,
    /// The number of a payment card.
    CardNumber,
    /// A number that a state gives a person.
    NationalId(NationalId),
    /// An e-mail address.
    Email,
    /// The address of a machine.
    IpAddress,
    /// A day.
    Date,
    /// A telephone number.
    PhoneNumber,
}

/// A value in a string ([`find`]).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextPattern {
    /// What it is.
    pub kind: PatternKind,
    /// Which bytes of the string it is.
    pub range: Range<usize>,
    /// The value by itself, as [`PagePattern::value`] has it.
    pub value: String,
}

/// A value on a page ([`Page::patterns`]).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PagePattern {
    /// What it is.
    pub kind: PatternKind,
    /// The page, from zero.
    pub page: u32,
    /// Where it stands: a quad for each line that has some of it, in the order it is read in.
    pub quads: Vec<Quad>,
    /// It as the page has it, with a space where a line ends.
    pub text: String,
    /// The value by itself, so that one that is written in two ways is found to be one. A number
    /// has no spaces and no dashes, and a telephone number begins with `+` and its country's code;
    /// a day is `2024-03-12` where it is certain which is the month, and as it is written where
    /// it is not; an address is as it is written.
    pub value: String,
}

/// What stands in a text: a stretch of it, from its first character to past its last.
struct Found {
    kind: PatternKind,
    at: Range<usize>,
    value: String,
}

/// The values of `options` that `text` has, in the order they stand in it: of a field of a form,
/// a note, a title or anything else that is no page.
#[must_use]
pub fn find(text: &str, options: &PatternOptions) -> Vec<TextPattern> {
    let mut read = Text::default();
    let mut characters = text.char_indices().peekable();
    while let Some((at, character)) = characters.next() {
        // The two that end one line in some files.
        let next = characters.peek().map(|(_, next)| *next);
        if (character, next) != ('\r', Some('\n')) {
            read.push(character, at);
        }
    }
    let ends = |at: usize| at + text.get(at..).map_or(0, first_length);
    let found = found_in(&read, options).into_iter();
    found
        .filter_map(|found| {
            let (first, last) = read.ends(&found.at)?;
            Some(TextPattern {
                kind: found.kind,
                range: first..ends(last),
                value: found.value,
            })
        })
        .collect()
}

/// How many bytes the first character of `text` is.
fn first_length(text: &str) -> usize {
    text.chars().next().map_or(0, char::len_utf8)
}

impl Document {
    /// The values of `options` that the pages have, page by page in the order they are read in:
    /// for each what it is, and where it stands.
    ///
    /// Each page is read ([`Page::text`]) and let go before the next.
    ///
    /// ```
    /// # let mut builder = tinker_pdf::DocumentBuilder::new();
    /// # builder.add_base_font(b"F1", b"Helvetica");
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.text(b"F1", 12.0, 20.0, 170.0, "Paid on 9 March 2026.");
    /// # });
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.text(b"F1", 12.0, 20.0, 170.0, "Write to office@a.example.");
    /// # });
    /// # let document = tinker_pdf::Document::open(builder.finish())?;
    /// use tinker_pdf::patterns::PatternOptions;
    ///
    /// let found = document.patterns(&PatternOptions::default());
    /// let found: Vec<(u32, &str)> =
    ///     found.iter().map(|one| (one.page, one.value.as_str())).collect();
    /// assert_eq!(found, [(0, "2026-03-09"), (1, "office@a.example")]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn patterns(&self, options: &PatternOptions) -> Vec<PagePattern> {
        let pages = (0..self.page_count()).filter_map(|index| self.page(index));
        pages.flat_map(|page| page.patterns(options)).collect()
    }
}

impl Page {
    /// The values of `options` that the page has, in the order they are read in.
    ///
    /// ```
    /// # let mut builder = tinker_pdf::DocumentBuilder::new();
    /// # builder.add_base_font(b"F1", b"Helvetica");
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.text(b"F1", 12.0, 20.0, 170.0, "Paid on 9 March 2026.");
    /// # });
    /// # let document = tinker_pdf::Document::open(builder.finish())?;
    /// use tinker_pdf::patterns::PatternOptions;
    ///
    /// let page = document.page(0).ok_or("a page")?;
    /// let mut options = PatternOptions::nothing();
    /// assert!(page.patterns(&options).is_empty());
    /// options.dates = true;
    /// assert_eq!(page.patterns(&options)[0].text, "9 March 2026");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn patterns(&self, options: &PatternOptions) -> Vec<PagePattern> {
        let page = self.text();
        let glyphs = Glyphs::of(&page);
        let found = found_in(&glyphs.read, options).into_iter();
        found
            .filter_map(|found| {
                let (first, last) = glyphs.read.ends(&found.at)?;
                let (quads, text) = glyphs.stretch(&page, first, last);
                Some(PagePattern {
                    kind: found.kind,
                    page: self.index(),
                    quads,
                    text,
                    value: found.value,
                })
            })
            .collect()
    }
}

/// The glyphs of a page's text, as the detectors read them.
struct Glyphs {
    read: Text,
    /// Which line of the page each glyph is on, and which of that line it is.
    places: Vec<(usize, usize)>,
}

impl Glyphs {
    fn of(page: &TextPage) -> Glyphs {
        let mut glyphs = Glyphs {
            read: Text::default(),
            places: Vec::new(),
        };
        let mut number = 0;
        for block in page.blocks() {
            for line in &block.lines {
                let mut last: Option<&TextChar> = None;
                for (at, glyph) in line.chars.iter().enumerate() {
                    let own = glyphs.places.len();
                    glyphs.places.push((number, at));
                    if last.is_some_and(|last| is_gap(last, glyph)) {
                        glyphs.read.gap();
                    }
                    last = Some(glyph);
                    let is_wide = apart(glyph.quad.ll, glyph.quad.lr) > glyph.size * glyph.size;
                    if is_wide && glyph.text.chars().all(char::is_whitespace) {
                        glyphs.read.gap();
                        continue;
                    }
                    for character in glyph.text.chars() {
                        glyphs.read.push(character, own);
                    }
                }
                glyphs.read.end_line();
                number += 1;
            }
            glyphs.read.part();
        }
        glyphs
    }

    /// The quads of the glyphs from `first` to `last`, one a line, and their text.
    fn stretch(&self, page: &TextPage, first: usize, last: usize) -> (Vec<Quad>, String) {
        let places = self.places.get(first..=last).unwrap_or_default();
        let first_line = places.first().map_or(0, |(line, _)| *line);
        let mut lines = page.lines().into_iter().skip(first_line);
        let (mut quads, mut text) = (Vec::new(), String::new());
        for of_line in places.chunk_by(|(one, _), (next, _)| one == next) {
            let Some(line) = lines.next() else {
                break;
            };
            let ends = of_line.first().zip(of_line.last());
            let quad = ends.and_then(|((_, first), (_, last))| line.span_quad(*first, *last));
            quads.extend(quad);
            if !text.is_empty() {
                text.push(' ');
            }
            let glyphs = of_line.iter().filter_map(|(_, at)| line.chars.get(*at));
            text.extend(glyphs.map(|glyph| glyph.text.as_str()));
        }
        (quads, text)
    }
}

/// The square of how far `one` is from `other`.
fn apart(one: (f64, f64), other: (f64, f64)) -> f64 {
    let (across, up) = (other.0 - one.0, other.1 - one.1);
    across * across + up * up
}

/// Whether `next` stands further from `last`, the glyph before it on its line, than the letters are
/// high: whichever way the line goes, to the right, to the left or down.
fn is_gap(last: &TextChar, next: &TextChar) -> bool {
    let (one, other) = (&last.quad, &next.quad);
    let nearest = [
        (one.lr, other.ll),
        (one.ll, other.lr),
        (one.ll, other.ul),
        (one.ul, other.ll),
    ];
    let size = last.size.max(next.size);
    let mut ends = nearest.into_iter().map(|(one, other)| apart(one, other));
    ends.all(|apart| apart > size * size)
}

/// The values of `options` in `text`, in their order. Of two that have a character in common it
/// is the one of the kind that comes first in [`PatternKind`], and of one kind the first.
fn found_in(text: &Text, options: &PatternOptions) -> Vec<Found> {
    let mut all = Vec::new();
    if options.ibans {
        numbers::ibans(text, &mut all);
    }
    if options.card_numbers {
        numbers::cards(text, &mut all);
    }
    national::all(text, &options.national_ids, &mut all);
    if options.emails {
        internet::emails(text, &mut all);
    }
    if options.ip_addresses {
        internet::addresses(text, &mut all);
    }
    if options.dates {
        dates::all(text, &mut all);
    }
    phones::all(text, options, &mut all);

    // The kinds are in the order of how strong their rules are.
    crate::sort::by_key(&mut all, |found| (found.kind, found.at.start));
    let mut taken = vec![false; text.chars.len()];
    let mut out: Vec<Found> = Vec::new();
    for found in all {
        let Some(own) = taken.get_mut(found.at.clone()) else {
            continue;
        };
        if own.iter().any(|taken| *taken) {
            continue;
        }
        own.fill(true);
        out.push(found);
    }
    crate::sort::by_key(&mut out, |found| found.at.start);
    out
}
