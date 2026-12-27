//! How finely the text of a document is set, where its caller asks for that
//! ([`tinker_pdf::Typography`]).
//!
//! **What a paragraph is broken into is computed here**, from the measures that
//! `docs/design/epub-layout.md` states and the widths of the face below, by trying every way
//! that there is to break it: the engine's lines have to come to as few demerits as the best
//! of them. Nothing of the engine's is asked for how wide anything is.
//!
//! The face has a glyph for each letter and one for `fi`, all of them half an em wide. Text is
//! set at twelve points, so a letter is six wide and `fi` is as wide as one.

#![cfg(feature = "html")]
#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod epub_support;
mod written_support;

use epub_support::book::{faces_book, faces_book_with, prose};
use epub_support::typeface::{Face, Ligature};
use epub_support::{ocf_zip, OcfEntry};
use tinker_pdf::layout_api::{Font, Layout, Paragraph as Block, Style};
use tinker_pdf::{Document, DocumentBuilder, FromHtml, LineBreaking, OpenOptions, PageBox};
use tinker_pdf::{TextLine, Typography};
use written_support::{authored, synthesised};

const FAMILY: &str = "Fixture Lines";
/// A soft hyphen, and the three Hebrew letters that the face has.
const SHY: char = '\u{ad}';
const HEBREW: &str = "\u{5d0}\u{5d1}\u{5d2}";
/// The marks that the face has beside a hyphen.
const MARKS: &str = ".,:;!?'\"()\u{2018}\u{2019}\u{201c}\u{201d}\u{2013}\u{2014}\u{2026}";
/// The size of the text and the width of a glyph, in points.
const EM: f64 = 12.0;
const LETTER: f64 = 6.0;
/// The margin that a book's page has.
const MARGIN: f64 = 36.0;

fn face() -> Vec<u8> {
    let covers = format!(" -abcdefghijklmnopqrstuvwxyzATJ0123456789{HEBREW}{MARKS}");
    let joined = Ligature {
        first: 'f',
        second: 'i',
        script: *b"latn",
        feature: *b"liga",
    };
    Face::new(FAMILY, &covers).with_ligature(joined).build()
}

fn typography(line_breaking: LineBreaking, optical_margins: bool) -> Typography {
    let mut typography = Typography::default();
    typography.line_breaking = line_breaking;
    typography.optical_margins = optical_margins;
    typography
}

fn optimal() -> Typography {
    typography(LineBreaking::Optimal, false)
}

/// What of a glyph `docs/design/epub-layout.md` has past the edge at the beginning of a line
/// and at its end, in sixteenths of its advance.
fn shares(ch: char) -> (f64, f64) {
    match ch {
        '.' | ',' => (0.0, 12.0),
        '\'' | '"' | '\u{2018}' | '\u{2019}' | '\u{201c}' | '\u{201d}' | '-' => (8.0, 8.0),
        ':' | ';' => (0.0, 8.0),
        '\u{2013}' | '\u{2026}' => (4.0, 4.0),
        '\u{2014}' => (2.0, 2.0),
        '(' => (2.0, 0.0),
        ')' | '!' | '?' => (0.0, 2.0),
        'A' | 'T' | 'v' | 'w' | 'y' => (1.0, 1.0),
        'J' => (1.0, 0.0),
        'r' => (0.0, 1.0),
        _ => (0.0, 0.0),
    }
}

/// A line of a page: what it says, and where it begins and ends.
#[derive(Clone, Debug)]
struct Line {
    text: String,
    left: f64,
    right: f64,
}

/// The lines of a document's one page from the top down. What is far apart on a line, or goes
/// two ways, is read in parts.
fn lines_of(document: &Document) -> Vec<Line> {
    assert_eq!(document.page_count(), 1);
    let text = document.page(0).expect("a page").text();
    let baseline = |line: &TextLine| line.chars.first().map_or(0.0, |first| first.origin.1);
    let mut parts: Vec<(f64, Line)> = Vec::new();
    for part in text.lines() {
        let ends = part.chars.iter().map(|own| own.quad.bounds());
        let ends = ends.fold((f64::INFINITY, f64::NEG_INFINITY), |(from, to), own| {
            (own.0.min(from), own.2.max(to))
        });
        let (text, (left, right)) = (part.text.trim_end().to_owned(), ends);
        parts.push((baseline(part), Line { text, left, right }));
    }
    parts.sort_by(|(at, one), (below, other)| {
        below.total_cmp(at).then(one.left.total_cmp(&other.left))
    });
    let mut lines: Vec<(f64, Line)> = Vec::new();
    for (at, part) in parts {
        let same = lines.last_mut();
        match same.filter(|(over, _)| (over - at).abs() < 0.01) {
            Some((_, line)) => {
                line.text = format!("{} {}", line.text, part.text);
                line.right = line.right.max(part.right);
            }
            None => lines.push((at, part)),
        }
    }
    lines.into_iter().map(|(_, line)| line).collect()
}

/// The lines of what is laid out as it is opened.
fn opened(bytes: &[u8], options: &OpenOptions) -> Vec<Line> {
    let document = Document::open_with(bytes.to_vec(), options).expect("it opens");
    lines_of(&synthesised("line_breaking", document))
}

fn letters(text: &str) -> usize {
    text.chars().filter(|own| own.is_alphanumeric()).count()
}

/// How wide some text is that is set in one run.
fn wide(text: &str) -> f64 {
    let letters = text.chars().filter(|own| *own != SHY).count();
    LETTER * (letters - text.matches("fi").count()) as f64
}

/// A paragraph, whose text has a break after each of its `pieces` and nowhere else.
#[derive(Clone, Debug)]
struct Paragraph {
    pieces: Vec<String>,
    align: &'static str,
    direction: &'static str,
    width: f64,
    indent: f64,
    /// How wide and how high a float is on the left that its first lines are beside.
    float: Option<(f64, f64)>,
    typography: Typography,
}

impl Paragraph {
    /// Its attributes and what is in it. A CSS pixel is three quarters of a point.
    fn markup(&self) -> (String, String) {
        let px = |points: f64| points / 0.75;
        let attributes = format!(
            r#" dir="{}" style="clear: both; width: {}px; text-indent: {}px; text-align: {}; line-height: 16px""#,
            self.direction,
            px(self.width),
            px(self.indent),
            self.align
        );
        let float = self.float.map(|(width, height)| {
            let (width, height) = (px(width), px(height));
            format!(r#"<span style="float: left; width: {width}px; height: {height}px"></span>"#)
        });
        let text = self.pieces.concat();
        (attributes, format!("{}{text}", float.unwrap_or_default()))
    }

    /// The text of a line of the pieces from one to another, as it is seen, and whether it
    /// ends in a hyphen that is not in the text.
    fn line(&self, from: usize, to: usize) -> (String, bool) {
        let text = self.pieces[from..to].concat();
        let is_hyphenated = text.ends_with(SHY) && to < self.pieces.len();
        let mut line = text.trim_end().to_owned();
        if is_hyphenated {
            line.push('-');
        }
        (line, is_hyphenated)
    }

    /// What is past the left edge and past the right one of a line that begins `y` down with
    /// the piece `from`: nothing at the side of the float, where the paragraph is indented,
    /// or where the line has words of both directions.
    fn past(&self, line: &str, from: usize, y: f64) -> (f64, f64) {
        let is_hebrew = |ch: char| HEBREW.contains(ch);
        let is_rtl = self.direction == "rtl";
        let is_against = |ch: char| match is_rtl {
            true => ch.is_ascii_alphabetic(),
            false => is_hebrew(ch),
        };
        if !self.typography.optical_margins || line.contains(is_against) {
            return (0.0, 0.0);
        }
        let first = line.chars().next().map_or(0.0, |ch| shares(ch).0);
        let last = match line.chars().filter(|ch| *ch != SHY).count() {
            0 | 1 => 0.0,
            _ => line.chars().next_back().map_or(0.0, |ch| shares(ch).1),
        };
        let first = if from == 0 && self.indent > 0.0 {
            0.0
        } else {
            first
        };
        let (left, right) = if is_rtl { (last, first) } else { (first, last) };
        let is_beside = self.float.is_some_and(|(_, height)| y < height);
        let left = if is_beside { 0.0 } else { left };
        (LETTER * left / 16.0, LETTER * right / 16.0)
    }

    /// How wide a line is between its edges.
    fn wide(&self, line: &str, from: usize, y: f64) -> f64 {
        let (left, right) = self.past(line, from, y);
        wide(line) - left - right
    }

    /// The measure of a line that would begin `y` down with something so wide, and where it
    /// begins: under the float where that leaves no room for it.
    fn room(&self, y: f64, first: f64, from: usize) -> (f64, f64) {
        let whole = self.width - if from == 0 { self.indent } else { 0.0 };
        match self.float.filter(|(_, height)| y < *height) {
            Some((width, height)) if first > whole - width && first <= whole => (whole, height),
            Some((width, _)) => (whole - width, y),
            None => (whole, y),
        }
    }

    /// The demerits of a line that is so far short of its measure, as the design states them.
    fn demerits(&self, line: &str, is_hyphenated: bool, slack: f64, is_last: bool) -> f64 {
        if is_last {
            return 1.0;
        }
        let stretch = match self.align {
            "justify" => (line.matches(' ').count() as f64 * LETTER / 2.0).max(EM / 16.0),
            "center" => 2.0 * EM,
            _ => EM,
        };
        let badness = match slack / stretch {
            _ if slack < 1e-6 => 0.0,
            ratio if ratio > 5.0 => 2_500.0 * ratio,
            ratio => 100.0 * ratio.powi(3),
        };
        let penalty = if is_hyphenated { 50.0 } else { 0.0 };
        (1.0 + badness + penalty).powi(2)
    }

    /// What the lines that end after so many of the pieces come to, and how many of them are
    /// wider than their measure.
    fn total(&self, ends: &[usize]) -> f64 {
        let (mut from, mut y, mut hyphen, mut total) = (0, 0.0, false, 0.0);
        for to in ends {
            let (line, is_hyphenated) = self.line(from, *to);
            let (measure, top) = self.room(y, wide(self.line(from, from + 1).0.trim()), from);
            let slack = measure - self.wide(&line, from, top);
            assert!(slack >= -1e-6, "{line:?} on {measure}: {self:?}");
            total += self.demerits(&line, is_hyphenated, slack, *to == self.pieces.len());
            if hyphen && is_hyphenated {
                total += 3_000.0;
            }
            (from, y, hyphen) = (*to, top + EM, is_hyphenated);
        }
        total
    }

    /// The least that any lines come to from one of the pieces on, every one that has room for
    /// what is on it tried.
    fn least(&self, from: usize, y: f64, hyphen: bool) -> f64 {
        if from == self.pieces.len() {
            return 0.0;
        }
        let (measure, y) = self.room(y, wide(self.line(from, from + 1).0.trim()), from);
        let mut least = f64::INFINITY;
        for to in from + 1..=self.pieces.len() {
            let (line, is_hyphenated) = self.line(from, to);
            let slack = measure - self.wide(&line, from, y);
            if slack < -1e-6 {
                continue;
            }
            let own = self.demerits(&line, is_hyphenated, slack, to == self.pieces.len());
            let both = if hyphen && is_hyphenated {
                3_000.0
            } else {
                0.0
            };
            least = least.min(own + both + self.least(to, y + EM, is_hyphenated));
        }
        least
    }

    /// Where the lines end that have as much as there is room for on each.
    fn filled(&self) -> Vec<usize> {
        let (mut ends, mut from, mut y) = (Vec::new(), 0, 0.0);
        while from < self.pieces.len() {
            let (measure, top) = self.room(y, wide(self.line(from, from + 1).0.trim()), from);
            let fits = |to: &usize| {
                let (line, _) = self.line(from, *to);
                self.wide(&line, from, top) <= measure + 1e-6
            };
            let to = (from + 1..=self.pieces.len()).rev().find(fits);
            from = to.unwrap_or(from + 1);
            y = top + EM;
            ends.push(from);
        }
        ends
    }

    /// Where the engine's lines end, which are the first of `lines`, taken from them.
    fn ends(&self, lines: &mut impl Iterator<Item = Line>) -> Vec<usize> {
        let (mut ends, mut at) = (Vec::new(), 0);
        while at < self.pieces.len() {
            let line = lines.next().expect("there are lines for all of the text");
            let mut left = letters(&line.text);
            while left > 0 {
                left = left
                    .checked_sub(letters(&self.pieces[at]))
                    .unwrap_or_else(|| {
                        panic!(
                            "a line ends at none of the places: {:?} of {self:?}",
                            line.text
                        )
                    });
                at += 1;
            }
            ends.push(at);
        }
        ends
    }
}

/// All of `paragraphs` one after another on a page, set as finely as the first is.
fn on_a_page(paragraphs: &[Paragraph]) -> Vec<Line> {
    let markup: Vec<(String, String)> = paragraphs.iter().map(Paragraph::markup).collect();
    let mut body = String::new();
    for (at, (attributes, text)) in markup.iter().enumerate() {
        if at > 0 {
            body += &format!("</p><p{attributes}>");
        }
        body += text;
    }
    let book = faces_book_with(&[(FAMILY, &face())], 16, &markup[0].0, &body);
    let options = OpenOptions::at_page(500.0, 14_000.0);
    opened(&book, &options.with_typography(paragraphs[0].typography))
}

/// Numbers that are the same in every run.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, many: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % many as u64) as usize
    }

    fn one_of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())]
    }

    /// A word and the space after it: with a `fi` in it or none, whole or in two that a soft
    /// hyphen or one that is seen is between, and with a mark before it or after it.
    fn word(&mut self, is_hebrew: bool) -> Vec<String> {
        let letters: Vec<char> = match is_hebrew {
            true => HEBREW.chars().collect(),
            false => "abcdeghjklmnop".chars().collect(),
        };
        let part = |next: &mut Numbers, most: usize| -> String {
            let count = 1 + next.below(most);
            let mut part: String = (0..count).map(|_| next.one_of(&letters)).collect();
            if !is_hebrew && next.below(3) == 0 {
                part += "fi";
            }
            part
        };
        let ends = match self.below(6) {
            0 | 1 => Some(SHY),
            2 if !is_hebrew => Some('-'),
            _ => None,
        };
        let first = part(self, 6);
        let mut word = match ends {
            Some(end) => vec![format!("ab{first}{end}"), part(self, 5)],
            None => vec![first],
        };
        let opens = self.one_of(&["", "", "", "\u{201c}", "(", "'"]);
        word[0].insert_str(0, opens);
        let closes = self.one_of(&["", "", ".", ",", "?", ".\u{201d}"]);
        let last = word.last_mut().expect("a part");
        *last = format!("{last}{closes} ");
        word
    }

    fn paragraph(&mut self, typography: Typography) -> Paragraph {
        let direction = self.one_of(&["ltr", "ltr", "rtl"]);
        let mut pieces = Vec::new();
        for _ in 0..4 + self.below(7) {
            let is_hebrew = direction == "rtl" && self.below(3) > 0;
            pieces.extend(self.word(is_hebrew));
        }
        let last = pieces.pop().expect("a word");
        pieces.push(last.trim_end().to_owned());
        Paragraph {
            pieces,
            align: self.one_of(&["justify", "justify", "left", "right", "center"]),
            direction,
            width: 84.0 + 6.0 * self.below(16) as f64,
            indent: self.one_of(&[0.0, 0.0, 9.0]),
            float: match self.below(3) {
                0 => Some((
                    self.one_of(&[15.0, 30.0]),
                    EM * self.one_of(&[1.0, 2.0, 3.0]),
                )),
                _ => None,
            },
            typography,
        }
    }

    fn paragraphs(&mut self, count: usize, typography: Typography) -> Vec<Paragraph> {
        (0..count).map(|_| self.paragraph(typography)).collect()
    }
}

/// **A paragraph is broken into the lines of the least demerits in all**: what they come to is
/// what the best comes to of all the ways that there are, for text that is justified, ragged
/// and centred, in both directions and with words of the other, with hyphens that are in it
/// and that are not, with a ligature, with an indent, beside a float, and with its marks past
/// the edges or between them.
#[cfg(feature = "epub")]
#[test]
fn no_way_to_break_a_paragraph_is_better() {
    for optical_margins in [false, true] {
        let mut next = Numbers(0x9E37_79B9_7F4A_7C15);
        let mut better = 0;
        for _ in 0..2 {
            let optimal = typography(LineBreaking::Optimal, optical_margins);
            let paragraphs = next.paragraphs(120, optimal);
            let mut set = on_a_page(&paragraphs).into_iter();
            for paragraph in &paragraphs {
                let ends = paragraph.ends(&mut set);
                let (total, least) = (paragraph.total(&ends), paragraph.least(0, 0.0, false));
                assert!(
                    (total - least).abs() <= 1e-6 * least,
                    "{total} and not {least}, with lines to {ends:?}: {paragraph:?}"
                );
                better += usize::from(least < 0.99 * paragraph.total(&paragraph.filled()));
            }
            assert!(set.next().is_none());
        }
        assert!(better > 30, "{better} are the better for it");
    }
}

/// **It is off until it is asked for**: each line has as much as it has room for, and so it
/// has where its marks are past its edges and take none of that.
#[cfg(feature = "epub")]
#[test]
fn a_line_has_what_it_has_room_for_until_it_is_asked_otherwise() {
    assert_eq!(
        Typography::default(),
        typography(LineBreaking::Greedy, false)
    );
    for optical_margins in [false, true] {
        let mut next = Numbers(0x2545_F491_4F6C_DD1D);
        let paragraphs = next.paragraphs(80, typography(LineBreaking::Greedy, optical_margins));
        let mut set = on_a_page(&paragraphs).into_iter();
        for paragraph in &paragraphs {
            let ends = paragraph.ends(&mut set);
            assert_eq!(ends, paragraph.filled(), "{paragraph:?}");
        }
    }
}

/// **Each mark is past the edge by its share of its own width**, and nothing else is: in a
/// line that is justified, at both of its ends, in either direction, and in a ragged one at
/// the end where it is flush.
#[cfg(feature = "epub")]
#[test]
fn each_mark_is_past_the_edge_by_what_the_table_has() {
    for optical_margins in [false, true] {
        let mut next = Numbers(0x1234_5678_9ABC_DEF1);
        let paragraphs = next.paragraphs(120, typography(LineBreaking::Greedy, optical_margins));
        let mut set = on_a_page(&paragraphs).into_iter();
        let mut past = 0;
        for paragraph in &paragraphs {
            let (mut from, mut y) = (0, 0.0);
            for to in paragraph.ends(&mut set.clone()) {
                let line = set.next().expect("a line");
                let (text, _) = paragraph.line(from, to);
                let first = paragraph.line(from, from + 1).0;
                let (measure, top) = paragraph.room(y, wide(first.trim()), from);
                let is_rtl = paragraph.direction == "rtl";
                let beside = paragraph.float.filter(|(_, height)| top < *height);
                let indent = if from == 0 && !is_rtl {
                    paragraph.indent
                } else {
                    0.0
                };
                let left = MARGIN + indent + beside.map_or(0.0, |(width, _)| width);
                let (on_left, on_right) = paragraph.past(&text, from, top);
                let is_full = to < paragraph.pieces.len() && text.contains(' ');
                let (at_left, at_right) = match paragraph.align {
                    "justify" if is_full => (true, true),
                    "justify" => (!is_rtl, is_rtl),
                    align => (align == "left", align == "right"),
                };
                let is_near = |one: f64, other: f64| (one - other).abs() < 0.01;
                let own = format!("{line:?} with {on_left} and {on_right}: {paragraph:?}");
                assert!(!at_left || is_near(line.left, left - on_left), "{own}");
                assert!(
                    !at_right || is_near(line.right, left + measure + on_right),
                    "{own}"
                );
                past += usize::from(at_left && on_left > 0.0 || at_right && on_right > 0.0);
                (from, y) = (to, top + EM);
            }
        }
        assert_eq!(past > 100, optical_margins, "{past} lines have some");
    }
}

/// None is past the edge of the page, nor over what is beside the text: the border of the box
/// that it is in, its background, or what is beside a box with lines of its own.
#[test]
fn no_mark_is_past_the_edge_of_its_page_or_of_its_box() {
    let text = "'aaa bb. ccccccccccc";
    let own = |style: &str, margin: f64| {
        let markup = format!(
            "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body>\
             <div style=\"width: 54pt; {style}\"><p>{text}</p></div></body></html>"
        );
        let sheet = "body { margin: 0 } \
                     p { margin: 0; font-family: monospace; font-size: 10pt; text-align: justify }";
        let page = PageBox::new(200.0, 300.0)
            .with_margin(margin)
            .with_typography(typography(LineBreaking::Greedy, true));
        let made = DocumentBuilder::from_html(&markup, sheet, page);
        let document = authored("line_breaking", made.expect("it is made").0.finish());
        let line = lines_of(&document).swap_remove(0);
        (line.left - margin, line.right - margin)
    };
    for (style, margin, expected) in [
        ("", 36.0, (-3.0, 54.0 + 4.5)),
        ("", 0.0, (0.0, 54.0 + 4.5)),
        ("border: 1pt solid", 36.0, (1.0, 55.0)),
        ("padding: 2pt; background: #ffff00", 36.0, (0.0, 58.0)),
        ("display: inline-block", 36.0, (0.0, 54.0)),
    ] {
        let line = own(style, margin);
        let is_near = (line.0 - expected.0).abs() < 0.01 && (line.1 - expected.1).abs() < 0.01;
        assert!(
            is_near,
            "{style:?} with {margin}: {line:?} and not {expected:?}"
        );
    }
}

/// The lines are set as those that are filled one by one: a justified one is as wide as its
/// measure where it has a space to stretch, but for the last, and a centred one has as much on
/// either side.
#[cfg(feature = "epub")]
#[test]
fn the_lines_are_justified_and_centred_on_their_measures() {
    let text = "aaa bb cc ddddd ee ffff g hh iiii jj";
    let paragraph = |align| Paragraph {
        pieces: text.split_inclusive(' ').map(str::to_owned).collect(),
        align,
        direction: "ltr",
        width: 66.0,
        indent: 0.0,
        float: None,
        typography: optimal(),
    };
    let both = [paragraph("justify"), paragraph("center")];
    let mut set = on_a_page(&both).into_iter();
    for own in &both {
        let count = own.ends(&mut set.clone()).len();
        for (at, line) in set.by_ref().take(count).enumerate() {
            let (left, right) = (line.left - MARGIN, MARGIN + own.width - line.right);
            let slack = own.width - wide(&line.text);
            let is_filled = at + 1 < count && line.text.contains(' ');
            let expected = match own.align {
                "justify" if is_filled => (0.0, 0.0),
                "justify" => (0.0, slack),
                _ => (slack / 2.0, slack / 2.0),
            };
            let is_near = (left - expected.0).abs() < 0.01 && (right - expected.1).abs() < 0.01;
            assert!(is_near, "{line:?} and not {expected:?}");
        }
    }
}

/// A text whose first line gives up a word for the second, and its lines by what is asked
/// for, on a measure of six letters.
const TEXT: &str = "aaa bb cc ddddd";
const FILLED: [&str; 3] = ["aaa bb", "cc", "ddddd"];
const EVEN: [&str; 3] = ["aaa", "bb cc", "ddddd"];
/// The same in Courier, which is three fifths of an em wide: six points at ten.
const SHEET: &str =
    "body { margin: 0 } p { margin: 0; font-family: monospace; font-size: 10pt; line-height: 12pt; width: 36pt }";

fn texts(lines: Vec<Line>) -> Vec<String> {
    lines.into_iter().map(|line| line.text).collect()
}

fn html(head: &str, body: &str) -> String {
    format!(
        "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>T</title>{head}\
         <style>{SHEET}</style></head><body>{body}</body></html>"
    )
}

/// **Whatever lays text out takes it**: a book, HTML, Markdown, FB2, a plain text and a mail
/// that are opened, and documents that are made of HTML, of Markdown and of blocks.
#[cfg(all(
    feature = "epub",
    feature = "fb2",
    feature = "mail",
    feature = "markdown"
))]
#[test]
fn every_way_to_lay_text_out_takes_it() {
    let program = face();
    let book = faces_book(&[(FAMILY, &program)], 16, TEXT);
    let page_of = html("", &format!("<p>{TEXT}</p>"));
    for (typography, expected) in [(Typography::default(), FILLED), (optimal(), EVEN)] {
        let on = |bytes: &[u8], width: f64| {
            let options = OpenOptions::at_page(width, 300.0).with_typography(typography);
            texts(opened(bytes, &options))
        };
        assert_eq!(on(&book, 36.0 + 2.0 * MARGIN), expected);
        assert_eq!(on(page_of.as_bytes(), 200.0), expected);

        let page = PageBox::new(200.0, 300.0).with_typography(typography);
        let style = Style::new()
            .font_family(FAMILY)
            .font_size(12.0)
            .line_height(1.0)
            .width(36.0);
        let blocks = Layout::new()
            .font(Font::new(FAMILY, program.clone()))
            .add(Block::new(TEXT).style(style));
        let made = [
            DocumentBuilder::from_html(&page_of, "", page).expect("it is made"),
            DocumentBuilder::from_markdown(TEXT, SHEET, page).expect("it is made"),
            blocks.pages(page).expect("it is made"),
        ];
        for (builder, _) in made {
            let document = authored("line_breaking", builder.finish());
            assert_eq!(texts(lines_of(&document)), expected);
        }
    }

    // Those that have a style of their own have other lines for it.
    let text = prose(7, 900);
    let fb2 = format!(
        "<?xml version=\"1.0\"?><FictionBook \
         xmlns=\"http://www.gribuser.ru/xml/fictionbook/2.0\"><description/><body><section>\
         <p>{text}</p></section></body></FictionBook>"
    );
    let lines = |typography| {
        let options = OpenOptions::default().with_typography(typography);
        let markdown = Document::open_markdown(text.clone().into_bytes(), &options);
        let markdown = synthesised("line_breaking", markdown.expect("it opens"));
        let plain = Document::open_text(text.clone().into_bytes(), &options);
        let plain = synthesised("line_breaking", plain.expect("it opens"));
        let mail = Document::open_mail(
            format!("Subject: T\r\n\r\n{text}\r\n").into_bytes(),
            &options,
        );
        let mail = synthesised("line_breaking", mail.expect("it opens"));
        [
            texts(lines_of(&markdown)),
            texts(opened(fb2.as_bytes(), &options)),
            texts(lines_of(&plain)),
            texts(lines_of(&mail)),
        ]
    };
    let (filled, even) = (lines(Typography::default()), lines(optimal()));
    for (filled, even) in filled.iter().zip(&even) {
        assert!(filled != even);
        assert_eq!(filled.join(" "), even.join(" "));
    }
}

/// A page of a book that states its own layout is as its publisher set it.
#[cfg(feature = "epub")]
#[test]
fn a_page_that_states_its_layout_is_left_as_it_is() {
    let package = "<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" \
         unique-identifier=\"id\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
         <dc:identifier id=\"id\">urn:uuid:1f0c2c1e-0000-4000-8000-00000000000d</dc:identifier>\
         <dc:title>T</dc:title><dc:language>en</dc:language>\
         <meta property=\"rendition:layout\">pre-paginated</meta></metadata><manifest>\
         <item id=\"p\" href=\"p.xhtml\" media-type=\"application/xhtml+xml\"/></manifest>\
         <spine><itemref idref=\"p\"/></spine></package>";
    let container = "<container version=\"1.0\" \
         xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles>\
         <rootfile full-path=\"p.opf\" media-type=\"application/oebps-package+xml\"/>\
         </rootfiles></container>";
    let viewport = "<meta name=\"viewport\" content=\"width=300, height=400\"/>";
    let page = html(viewport, &format!("<p>{TEXT}</p>"));
    let entries = [
        OcfEntry::stored("mimetype", b"application/epub+zip"),
        OcfEntry::deflated("META-INF/container.xml", container.as_bytes()),
        OcfEntry::deflated("p.opf", package.as_bytes()),
        OcfEntry::deflated("p.xhtml", page.as_bytes()),
    ];
    let book = ocf_zip(&entries, &[0, 1, 2, 3]);
    let options = OpenOptions::default().with_typography(optimal());
    assert_eq!(texts(opened(&book, &options)), FILLED);
}
