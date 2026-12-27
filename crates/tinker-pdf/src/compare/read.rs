//! A document's text as the words a comparison compares.
//!
//! # The order
//!
//! The pages are read once each, by [`Document::inferred_pages`]: the blocks,
//! their lines and what each block is taken to be, with what the pages'
//! `/Artifact` scopes draw. An untagged document's order is that one. A
//! tagged one's is its structure tree's (14.8), which one walk of the whole
//! tree gives ([`Places`]): each line is cut where the sequences its
//! characters were shown in are not one after the other in the tree, and the
//! parts stand in the tree's order, on whichever page they are. A part no
//! element claims stands after the part before it on the page. What an
//! element's `/ActualText` replaces (14.9.4) reads as that text, stood on the
//! glyphs it replaces.
//!
//! # The flows
//!
//! Text that goes on past the foot of a page goes on at the head of the next,
//! past whatever the two pages have there, so a document is read in three
//! flows ([`Flow`]): the text, its notes, and the lines that stand on a page
//! and run through neither, which [`super::furniture`] compares.
//!
//! A block no order was found for, in the margin of a document of a page or
//! two, is the text's where a sentence of the text says that it is
//! ([`super::margins`]).
//!
//! # A word
//!
//! A line's text is cut at UAX #29's word boundaries, and each piece that is
//! not white space is a word: a mark of punctuation is one, and so is each
//! character of a script that sets no spaces. Two words are also apart where
//! the pen moved on by more than [`INSERTED_SPACE_GAP`] of an em with no
//! space drawn, as `TextOptions::insert_spaces` reads a space there. A word a
//! line's end cuts at a hyphen is one word without it
//! ([`hyphen_join`]) — but not where either document has the two halves with
//! the hyphen between them inside a line, which says the hyphen is their own.
//!
//! # Its spelling
//!
//! Two words are equal where their spellings are ([`spelling`]): the
//! characters they are drawn with, a ligature form as its letters and
//! canonically equivalent sequences as one. Characters that draw nothing and
//! change nothing drawn ([`silent`]) are no part of a word. Case, accents and
//! the kind of a hyphen or a quotation mark are.
//!
//! # Its format
//!
//! Beside its spelling a word has the font, the size and the colour of each of
//! its letters ([`Formats`]), as the glyphs that draw them were shown.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use tinker_pdf_content::text::{ligature_letters, INSERTED_SPACE_GAP};
use tinker_pdf_content::words::oriented_union;
use tinker_pdf_content::{
    hyphen_join, word_boundaries, HyphenJoin, Quad, Rgb, TextChar, TextLine, WritingMode,
};
use tinker_pdf_shape::unicode::{decomposed, script, Script};

use super::diff::{align, gaps, Edge, Run};
use super::formats::{self, Formats};
use super::margins::{self, Begins};
use super::ChangeRegion;
use crate::reading_order::{InferenceOptions, InferredOrder, InferredPages, Role};
use crate::structure::{streams_alone, Place, Places, Within};
use crate::Document;

/// All of a word, as a part of it.
pub(super) const WHOLE: [f64; 2] = [0.0, 1.0];

/// Which of the three texts of a document a block is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Flow {
    /// What is read from one end of the document to the other.
    Body,
    /// The notes at the foot of the pages.
    Notes,
    /// The running heads and feet and the page numbers, what an `/Artifact`
    /// scope draws (14.8.2.2), and a block no order could be found for: a
    /// turned or a vertical line among horizontal ones, and a block in a
    /// margin of a document with too few pages to say whether it runs.
    Aside,
}

impl Flow {
    pub(super) const ALL: [Flow; 3] = [Flow::Body, Flow::Notes, Flow::Aside];

    fn of(role: Role, declined: bool) -> Flow {
        match role {
            // A page nothing was inferred for is read as its stream drew it.
            _ if declined => Flow::Body,
            Role::Body | Role::Table => Flow::Body,
            Role::Footnote => Flow::Notes,
            Role::RunningHead
            | Role::RunningFoot
            | Role::PageNumber
            | Role::Unplaced
            | Role::Artifact => Flow::Aside,
        }
    }
}

/// Every distinct text the two documents' words read, by number, with the
/// number of the text that spells it, and every way their words are set.
#[derive(Default)]
pub(super) struct Lexicon {
    numbers: BTreeMap<Arc<str>, u32>,
    texts: Vec<Arc<str>>,
    keys: Vec<u32>,
    pub(super) formats: Formats,
}

impl Lexicon {
    /// The number of `text`.
    fn number(&mut self, text: &str) -> u32 {
        if let Some(number) = self.numbers.get(text) {
            return *number;
        }
        let spelled = spelling(text);
        let key = (spelled != text).then(|| match self.numbers.get(&*spelled) {
            Some(number) => self.key(*number),
            None => self.add(&spelled, None),
        });
        self.add(text, key)
    }

    fn add(&mut self, text: &str, key: Option<u32>) -> u32 {
        // Two documents of at most `MAX_COMPARED_WORDS` and one page's
        // words over have fewer texts than a `u32` counts.
        let number = u32::try_from(self.texts.len()).unwrap_or(u32::MAX);
        let text: Arc<str> = Arc::from(text);
        self.texts.push(Arc::clone(&text));
        self.keys.push(key.unwrap_or(number));
        self.numbers.insert(text, number);
        number
    }

    pub(super) fn text(&self, number: u32) -> &str {
        let at = usize::try_from(number).ok();
        at.and_then(|at| self.texts.get(at)).map_or("", |text| text)
    }

    /// The number of the text that spells the text `number`: the same for
    /// two texts exactly where a comparison holds them equal.
    fn key(&self, number: u32) -> u32 {
        let at = usize::try_from(number).ok();
        at.and_then(|at| self.keys.get(at).copied())
            .unwrap_or(number)
    }
}

/// `text`'s letters: each ligature form as the letters it stands for, and
/// canonically equivalent sequences (the Unicode Standard's D70) as one.
fn spelling(text: &str) -> Cow<'_, str> {
    if text.is_ascii() {
        return Cow::Borrowed(text);
    }
    if !text.chars().any(|c| ligature_letters(c).is_some()) {
        return decomposed(text);
    }
    let mut letters = String::with_capacity(text.len());
    for c in text.chars() {
        match ligature_letters(c) {
            Some(form) => letters.extend(form),
            None => letters.push(c),
        }
    }
    Cow::Owned(decomposed(&letters).into_owned())
}

/// Whether `c` draws nothing and changes nothing drawn, and so is no part of
/// a word: a soft hyphen, a zero-width space, a word joiner, a byte order
/// mark, and the marks and controls that state a direction. A joiner and a
/// non-joiner change the letters beside them, and are kept.
fn silent(c: char) -> bool {
    matches!(
        c,
        '\u{AD}'
            | '\u{61C}'
            | '\u{200B}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// Whether `text` is a hyphen drawn at a line's end alike where it is the
/// word's own and where it is not.
fn is_hyphen(text: &str) -> bool {
    matches!(text, "-" | "\u{2010}")
}

/// Whether `c` is of a script that sets no space between its words, or a mark
/// of such a script's: between two of them a line's end is no space, and
/// nothing less than their own space, an em wide, is one.
fn unspaced(c: char) -> bool {
    matches!(
        script(c),
        Script::Bopomofo
            | Script::Han
            | Script::Hiragana
            | Script::Katakana
            | Script::Khmer
            | Script::Lao
            | Script::Myanmar
            | Script::Thai
    ) || matches!(c, '\u{3001}'..='\u{30FF}' | '\u{FF01}'..='\u{FF9F}')
}

/// Whether `text` is a mark a sentence ends in, and then whether a space
/// follows it.
fn ends_sentence(text: &str) -> Option<bool> {
    match text {
        "." | "!" | "?" | "\u{2026}" | "\u{61F}" | "\u{6D4}" | "\u{964}" => Some(true),
        "\u{3002}" | "\u{FF01}" | "\u{FF1F}" | "\u{FF61}" => Some(false),
        _ => None,
    }
}

/// Whether `text`, which stands against the end of a sentence, closes what the
/// sentence is in, and is of it.
fn closes(text: &str) -> bool {
    matches!(
        text,
        ")" | "]"
            | "\""
            | "'"
            | "\u{2019}"
            | "\u{201D}"
            | "\u{BB}"
            | "\u{300D}"
            | "\u{300F}"
            | "\u{FF09}"
    )
}

/// Whether a text ends a sentence: its words from the last, each with whether
/// it stands apart from the one before it.
fn is_ended<'t>(words: impl Iterator<Item = (&'t str, bool)>) -> bool {
    for (text, apart) in words {
        if ends_sentence(text).is_some() {
            return true;
        }
        if apart || !closes(text) {
            return false;
        }
    }
    false
}

/// Whether the end of `before` and the start of `after` are both
/// [`unspaced`].
pub(crate) fn no_space_between(before: &str, after: &str) -> bool {
    before.chars().next_back().is_some_and(unspaced) && after.chars().next().is_some_and(unspaced)
}

/// One word of a document.
pub(super) struct Word {
    /// The number of the text that spells it: the same for two words of the
    /// two documents exactly where a comparison holds them equal.
    pub(super) key: u32,
    /// Its own text's number.
    pub(super) text: u32,
    /// The number of how it is set, in [`Lexicon::formats`].
    pub(super) format: u32,
    /// Whether the page sets it apart from the word before it.
    apart: bool,
    /// How good a place to cut the text is just before it.
    pub(super) edge: Edge,
    /// The block it begins in, counted through the document.
    pub(super) block: u32,
    /// Its pieces: where in [`Reading::drawn`] their numbers are.
    drawn: Range<usize>,
}

/// A part of a word on one line.
struct Piece {
    quad: Quad,
    /// Its line, in [`Reading::lines`].
    line: usize,
    /// Its place among all the document's pieces, those of one line together
    /// and in order along it: two pieces are beside each other exactly where
    /// their places are.
    place: usize,
    /// Whether it is read from its far end along the line to its near one.
    back: bool,
}

impl Piece {
    /// What of it is from `from` to `to` along it as it is read, all of it being from 0 to 1;
    /// `vertical` where its line is.
    fn between(&self, [from, to]: [f64; 2], vertical: bool) -> Quad {
        let (from, to) = if self.back {
            (1.0 - to, 1.0 - from)
        } else {
            (from, to)
        };
        // The corners at its ends are the ones it has.
        let on = |a: (f64, f64), b: (f64, f64), at: f64| match at {
            0.0 => a,
            1.0 => b,
            _ => (a.0 + (b.0 - a.0) * at, a.1 + (b.1 - a.1) * at),
        };
        let q = self.quad;
        if vertical {
            Quad {
                ul: on(q.ul, q.ll, from),
                ur: on(q.ur, q.lr, from),
                ll: on(q.ul, q.ll, to),
                lr: on(q.ur, q.lr, to),
            }
        } else {
            Quad {
                ul: on(q.ul, q.ur, from),
                ll: on(q.ll, q.lr, from),
                ur: on(q.ul, q.ur, to),
                lr: on(q.ll, q.lr, to),
            }
        }
    }
}

/// A piece of a word where it is drawn, and the line it is on.
#[derive(Clone, Copy)]
pub(super) struct Spot<'r> {
    pub(super) line: &'r Line,
    pub(super) quad: &'r Quad,
    /// Whether it is read from its far end along the line to its near one.
    pub(super) back: bool,
}

impl Spot<'_> {
    /// The corner that it is read from: the lower one, or of a vertical line the left one.
    pub(super) fn start(&self) -> (f64, f64) {
        match (self.line.vertical, self.back) {
            (false, false) | (true, true) => self.quad.ll,
            (false, true) => self.quad.lr,
            (true, false) => self.quad.ul,
        }
    }
}

/// A line of a page.
#[derive(Clone, Copy)]
pub(crate) struct Line {
    pub(super) page: u32,
    /// The direction its baseline runs in, or, for a vertical line, down it.
    pub(super) along: (f64, f64),
    pub(super) vertical: bool,
    rtl: bool,
}

impl Line {
    pub(crate) fn of(page: u32, line: &TextLine) -> Line {
        let vertical = line.wmode == WritingMode::Vertical;
        let along = line
            .chars
            .iter()
            .find_map(|c| {
                let (from, to) = if vertical {
                    (c.quad.ul, c.quad.ll)
                } else {
                    (c.quad.ll, c.quad.lr)
                };
                let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                let length = (dx * dx + dy * dy).sqrt();
                (length.is_finite() && length > 1e-9).then(|| (dx / length, dy / length))
            })
            .unwrap_or((1.0, 0.0));
        Line {
            page,
            along,
            vertical,
            rtl: line.rtl,
        }
    }

    /// How far along the line `point` is.
    fn at(&self, point: (f64, f64)) -> f64 {
        point.0 * self.along.0 + point.1 * self.along.1
    }

    /// How far across it.
    pub(super) fn across(&self, point: (f64, f64)) -> f64 {
        point.1 * self.along.0 - point.0 * self.along.1
    }

    /// The point that is `at` along it and `across` it.
    pub(super) fn point(&self, at: f64, across: f64) -> (f64, f64) {
        let (x, y) = self.along;
        (at * x - across * y, at * y + across * x)
    }

    /// Where along the line the middle of `quad` is.
    pub(crate) fn middle(&self, quad: &Quad) -> f64 {
        let (x0, y0, x1, y1) = quad.bounds();
        self.at(((x0 + x1) / 2.0, (y0 + y1) / 2.0))
    }

    /// From where to where along the line `quad` is.
    pub(super) fn extent(&self, quad: &Quad) -> (f64, f64) {
        reach(quad, |corner| self.at(corner))
    }

    /// From where to where across it `quad` is.
    pub(super) fn extent_across(&self, quad: &Quad) -> (f64, f64) {
        reach(quad, |corner| self.across(corner))
    }

    /// Which line each of `chars`, of this line, is drawn on: 0, this one, but
    /// for the glyphs of a text a span states, which are read on the line the
    /// span begins on wherever they are drawn, and are each given the line
    /// they are, from 1.
    pub(crate) fn on_lines(&self, chars: &[TextChar]) -> Vec<usize> {
        let mut out = Vec::with_capacity(chars.len());
        // The heights of the line itself and of the one the last glyph is on,
        // with that one's number.
        let mut own: Option<f64> = None;
        let mut last: Option<(f64, usize)> = None;
        let mut lines = 0usize;
        for c in chars {
            let height = self.across(c.origin);
            let own = *own.get_or_insert(height);
            let near = |other: f64| (height - other).abs() <= 0.5 * c.size;
            let on = if c.stated.is_none() || near(own) {
                0
            } else {
                match last.filter(|(at, _)| near(*at)) {
                    Some((_, on)) => on,
                    None => {
                        lines += 1;
                        lines
                    }
                }
            };
            last = Some((height, on));
            out.push(on);
        }
        out
    }
}

/// The least and the greatest that `of` makes of the corners of `quad`.
fn reach(quad: &Quad, of: impl Fn((f64, f64)) -> f64) -> (f64, f64) {
    let corners = [quad.ll, quad.lr, quad.ul, quad.ur].into_iter().map(of);
    corners.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), at| {
        (low.min(at), high.max(at))
    })
}

/// One line of the lines that stand on a page and run through no text.
pub(super) struct Standing {
    pub(super) page: u32,
    /// Its words, in [`Reading::words`].
    pub(super) words: Range<usize>,
}

/// A document's words in reading order, flow after flow.
pub(super) struct Reading {
    pub(super) words: Vec<Word>,
    /// Where in `words` each flow's are, in [`Flow::ALL`]'s order.
    flows: [Range<usize>; 3],
    /// The lines of [`Flow::Aside`], in order.
    pub(super) standing: Vec<Standing>,
    /// The numbers of each word's pieces, a word's together.
    drawn: Vec<usize>,
    pieces: Vec<Piece>,
    lines: Vec<Line>,
    /// How many pages the document has.
    pub(super) pages: u32,
    /// The first page not read, past the words that are compared
    /// ([`crate::SearchLimits::max_compared_words`]).
    pub(super) unread: Option<u32>,
}

/// The words of `old` and of `new`, spelled by one table.
pub(super) fn both(old: &Document, new: &Document) -> (Lexicon, Reading, Reading) {
    let most = |document: &Document| document.limits().search.max_compared_words;
    both_within(old, new, [most(old), most(new)])
}

/// [`both`], reading no page once a document has `most` words, each its own.
fn both_within(old: &Document, new: &Document, most: [usize; 2]) -> (Lexicon, Reading, Reading) {
    let mut lexicon = Lexicon::default();
    let old = Draft::of(old, most[0], &mut lexicon);
    let new = Draft::of(new, most[1], &mut lexicon);
    let mut hyphened = Hyphened::new();
    old.hyphened(&lexicon, &mut hyphened);
    new.hyphened(&lexicon, &mut hyphened);
    let old = old.reading(&hyphened, &mut lexicon);
    let new = new.reading(&hyphened, &mut lexicon);
    (lexicon, old, new)
}

impl Reading {
    /// Where in [`Reading::words`] the words of `flow` are.
    pub(super) fn flow(&self, flow: Flow) -> Range<usize> {
        match flow {
            Flow::Body => self.flows[0].clone(),
            Flow::Notes => self.flows[1].clone(),
            Flow::Aside => self.flows[2].clone(),
        }
    }

    /// The numbers the words at `words` are compared by.
    pub(super) fn keys(&self, words: &Range<usize>) -> Vec<u32> {
        let words = self.words.get(words.clone()).unwrap_or_default();
        words.iter().map(|word| word.key).collect()
    }

    /// The numbers the words at `words` are compared by, and how good a place
    /// to cut the text is before each.
    pub(super) fn compared(&self, words: &[usize]) -> (Vec<u32>, Vec<Edge>) {
        let words = words.iter().filter_map(|at| self.words.get(*at));
        words.map(|word| (word.key, word.edge)).unzip()
    }

    /// How many of the words at `words` hold a letter or a digit.
    pub(super) fn said(&self, words: &Range<usize>, lexicon: &Lexicon) -> usize {
        let words = self.words.get(words.clone()).unwrap_or_default();
        let texts = words.iter().map(|word| lexicon.text(word.text));
        texts
            .filter(|text| text.contains(char::is_alphanumeric))
            .count()
    }

    /// Where in the text a block that stands on a page was read, `words` some
    /// of its words: at the first word of the text that was read after it.
    pub(super) fn stands_at(&self, words: &Range<usize>) -> usize {
        let text = self.flow(Flow::Body);
        let block = self.words.get(words.start).map(|word| word.block);
        let all = self.words.get(text.clone()).unwrap_or_default();
        text.start + all.partition_point(|word| Some(word.block) < block)
    }

    /// Whether the words at `words`, all of one flow, are a block whole, or
    /// several.
    pub(super) fn is_whole(&self, words: &Range<usize>) -> bool {
        let starts = |at: usize| {
            self.words
                .get(at)
                .is_some_and(|word| word.edge == Edge::Block)
        };
        let ends = self.flows.iter().any(|flow| flow.end == words.end) || starts(words.end);
        !words.is_empty() && starts(words.start) && ends
    }

    /// The words at `words` as the document reads them, a space between two
    /// it sets apart.
    pub(super) fn text(&self, words: &[usize], lexicon: &Lexicon) -> String {
        let mut out = String::new();
        for word in words.iter().filter_map(|at| self.words.get(*at)) {
            if word.apart && !out.is_empty() {
                out.push(' ');
            }
            out.push_str(lexicon.text(word.text));
        }
        out
    }

    /// Whether some word at `words` holds a letter.
    pub(super) fn letters(&self, words: Range<usize>, lexicon: &Lexicon) -> bool {
        let words = self.words.get(words).unwrap_or_default();
        let mut texts = words.iter().map(|word| lexicon.text(word.text));
        texts.any(|text| text.chars().any(char::is_alphabetic))
    }

    /// The pieces of the word at `at`, in reading order.
    fn pieces(&self, at: usize) -> impl DoubleEndedIterator<Item = &Piece> {
        let drawn = self.words.get(at).map(|word| word.drawn.clone());
        let numbers = drawn.and_then(|drawn| self.drawn.get(drawn));
        let numbers = numbers.unwrap_or_default().iter();
        numbers.filter_map(|number| self.pieces.get(*number))
    }

    /// Where the word at `at` is drawn, in reading order.
    pub(super) fn spots(&self, at: usize) -> impl DoubleEndedIterator<Item = Spot<'_>> {
        self.pieces(at).filter_map(|piece| {
            Some(Spot {
                line: self.lines.get(piece.line)?,
                quad: &piece.quad,
                back: piece.back,
            })
        })
    }

    /// The page the word at `at` begins on, where it is drawn at all.
    pub(super) fn page(&self, at: usize) -> Option<u32> {
        let line = self.pieces(at).next()?.line;
        self.lines.get(line).map(|line| line.page)
    }

    /// Where the words at `words` are drawn: a quad for each stretch of them
    /// along a line with no other word between, line by line as they are read.
    pub(super) fn regions(&self, words: &[usize]) -> Vec<ChangeRegion> {
        self.regions_of(words.iter().map(|at| (*at, WHOLE)))
    }

    /// [`Reading::regions`] of words of which a part may be meant: from where to where along
    /// each as it is read, all of it being [`WHOLE`].
    pub(super) fn regions_of(
        &self,
        words: impl Iterator<Item = (usize, [f64; 2])>,
    ) -> Vec<ChangeRegion> {
        let mut pieces: Vec<(&Piece, Quad)> = Vec::new();
        for (at, part) in words {
            self.parts(at, part, &mut pieces);
        }
        let mut out = Vec::new();
        for line in pieces.chunk_by_mut(|(a, _), (b, _)| a.line == b.line) {
            crate::sort::by_key(line, |(piece, _)| piece.place);
            let number = line.first().map(|(piece, _)| piece.line);
            let Some(page) = number.and_then(|at| self.lines.get(at)).map(|l| l.page) else {
                continue;
            };
            for beside in line.chunk_by(|(a, _), (b, _)| a.place + 1 >= b.place) {
                let quad = oriented_union(beside.iter().map(|(_, quad)| *quad));
                out.extend(quad.map(|quad| ChangeRegion { page, quad }));
            }
        }
        out
    }

    /// Adds what the pieces of the word at `at` have of `part` of it.
    fn parts<'r>(&'r self, at: usize, part: [f64; 2], out: &mut Vec<(&'r Piece, Quad)>) {
        if part == WHOLE {
            out.extend(self.pieces(at).map(|piece| (piece, piece.quad)));
            return;
        }
        let length = |spot: &Spot<'_>| {
            let (from, to) = spot.line.extent(spot.quad);
            to - from
        };
        let all: f64 = self.spots(at).map(|spot| length(&spot)).sum();
        let mut before = 0.0;
        for (piece, spot) in self.pieces(at).zip(self.spots(at)) {
            let own = length(&spot) / all;
            let on_it = part.map(|at| ((at - before) / own).clamp(0.0, 1.0));
            before += own;
            if on_it[0] < on_it[1] {
                out.push((piece, piece.between(on_it, spot.line.vertical)));
            }
        }
    }

    /// The end of the word at `at`, or its start, as a quad of no width.
    pub(super) fn edge(&self, at: usize, end: bool) -> Option<ChangeRegion> {
        let mut pieces = self.pieces(at);
        let piece = if end {
            pieces.next_back()
        } else {
            pieces.next()
        }?;
        let line = self.lines.get(piece.line)?;
        let q = piece.quad;
        // The far side along the line is where a word read forwards ends and
        // one read backwards starts.
        let quad = match (line.vertical, end != piece.back) {
            (false, true) => Quad {
                ul: q.ur,
                ll: q.lr,
                ..q
            },
            (false, false) => Quad {
                ur: q.ul,
                lr: q.ll,
                ..q
            },
            (true, true) => Quad {
                ul: q.ll,
                ur: q.lr,
                ..q
            },
            (true, false) => Quad {
                ll: q.ul,
                lr: q.ur,
                ..q
            },
        };
        let page = line.page;
        Some(ChangeRegion { page, quad })
    }
}

/// The words with a hyphen between them inside a line of either document, by
/// their spellings, each with whether the second stands apart from it in every
/// such place: `well-known`, and `pre- and post-war`.
type Hyphened = BTreeMap<(u32, u32), bool>;

/// One word as its line reads it, before the words a line's end cuts are put
/// back together.
struct Token {
    text: u32,
    format: u32,
    apart: bool,
    /// Its pieces' numbers.
    drawn: Range<usize>,
}

/// A stretch of a line, or an element's stated text, read in one go.
struct Stretch {
    flow: Flow,
    /// Its place in the structure tree's order; the pages' order where that
    /// is the same.
    rank: u32,
    page: u32,
    block: u32,
    /// Whether no order was found for it.
    unplaced: bool,
    /// Where in [`Draft::tokens`] its words are.
    tokens: Range<usize>,
    /// Whether it ends in a soft hyphen.
    soft: bool,
}

/// A part of a line whose characters the structure tree puts at one place.
struct Part<'a> {
    line: &'a TextLine,
    /// The line's number, in [`Draft::lines`].
    number: usize,
    chars: Range<usize>,
    flow: Flow,
    rank: u32,
    block: u32,
    /// Whether no order was found for it.
    unplaced: bool,
    /// The element whose `/ActualText` replaces it.
    stated: Option<u32>,
}

/// What an element's `/ActualText` replaces, as far as the pages were read.
struct Replaced {
    /// Its stretch, in [`Draft::stretches`].
    stretch: usize,
    chars: Vec<Drawn<'static>>,
}

/// A character of a page, as a word is drawn by it.
struct Drawn<'c> {
    c: Cow<'c, TextChar>,
    /// The number of the line it is on, in [`Draft::lines`].
    line: usize,
    /// The number of its format.
    format: u32,
}

/// A document's lines read into words.
#[derive(Default)]
struct Draft {
    tokens: Vec<Token>,
    stretches: Vec<Stretch>,
    pieces: Vec<Piece>,
    lines: Vec<Line>,
    blocks: u32,
    /// The place in the tree's order of the last part it claims.
    last: u32,
    replaced: BTreeMap<u32, Replaced>,
    pages: u32,
    unread: Option<u32>,
}

impl Draft {
    fn of(document: &Document, most: usize, lexicon: &mut Lexicon) -> Draft {
        let tree = document.structure();
        let places = tree.as_ref().map(|tree| tree.places(Within::default()));
        let places = places.unwrap_or_default();
        // With the tree hidden the inference reads what `/Artifact` scopes
        // draw too: text of the page, if none of the tree's.
        let options = InferenceOptions {
            hide_structure: true,
        };
        let mut out = Draft {
            pages: document.page_count(),
            ..Draft::default()
        };
        let mut pages = InferredPages::painted(document, &options);
        while let Some((page, order, colors)) = pages.next_painted() {
            if out.tokens.len() >= most {
                out.unread = Some(page);
                break;
            }
            out.page(page, (&order, &colors), &places, lexicon);
        }
        out.state(&places, lexicon);
        if places.is_empty() && out.stretches.iter().any(|stretch| stretch.unplaced) {
            out.place_margins(lexicon);
        }
        out
    }

    /// Reads a page, its order and its glyphs' colours: its lines cut where
    /// the tree's order leaves them, and the parts that go on from each other
    /// there read as one.
    fn page(
        &mut self,
        page: u32,
        (order, colors): (&InferredOrder, &[Option<Rgb>]),
        places: &Places,
        lexicon: &mut Lexicon,
    ) {
        let declined = order.declined().is_some();
        let alone = if places.is_empty() {
            BTreeMap::new()
        } else {
            let lines = order.blocks.iter().flat_map(|block| &block.lines);
            let chars = lines.flat_map(|line| &line.chars);
            streams_alone(chars.filter_map(|c| Some((c.mcid?, c.stream))))
        };
        let mut parts: Vec<Part<'_>> = Vec::new();
        for block in &order.blocks {
            let number = self.blocks;
            self.blocks = self.blocks.saturating_add(1);
            for line in &block.lines {
                let artifact = line.chars.first().is_some_and(|c| c.artifact);
                let whole = Part {
                    line,
                    number: self.lines.len(),
                    chars: 0..line.chars.len(),
                    flow: if artifact {
                        Flow::Aside
                    } else {
                        Flow::of(block.role, declined)
                    },
                    rank: 0,
                    block: number,
                    unplaced: block.role == Role::Unplaced && !artifact,
                    stated: None,
                };
                self.lines.push(Line::of(page, line));
                let place = |c: &TextChar| places.of(page, c.stream, c.mcid?, &alone);
                self.cut(whole, place, &mut parts);
            }
        }
        crate::sort::by_key(&mut parts, |part| (part.flow, part.rank));
        let mut parts = parts.into_iter().peekable();
        while let Some(mut part) = parts.next() {
            while let Some(next) = parts.next_if(|next| {
                next.number == part.number
                    && next.chars.start == part.chars.end
                    && next.flow == part.flow
                    && next.stated.is_none()
                    && part.stated.is_none()
            }) {
                part.chars.end = next.chars.end;
            }
            self.part(page, &part, colors, lexicon);
        }
    }

    /// Cuts `whole`, a line, where its characters' places in the tree's order
    /// change. A part no element claims takes the place of the one before it;
    /// one that is claimed is of the text where no order was found for the
    /// line, since the tree has one for it.
    fn cut<'a>(
        &mut self,
        whole: Part<'a>,
        place: impl Fn(&TextChar) -> Option<Place>,
        parts: &mut Vec<Part<'a>>,
    ) {
        let places: Vec<Option<Place>> = whole.line.chars.iter().map(place).collect();
        let mut start = 0usize;
        for same in places.chunk_by(|a, b| a == b) {
            let place = same.first().copied().flatten();
            let flow = match place {
                Some(_) if whole.unplaced => Flow::Body,
                _ => whole.flow,
            };
            let rank = match (flow, place) {
                // What stands on a page is in the pages' order.
                (Flow::Aside, _) => 0,
                (_, Some(place)) => {
                    self.last = place.at;
                    place.at
                }
                (_, None) => self.last,
            };
            parts.push(Part {
                chars: start..start + same.len(),
                flow,
                rank,
                stated: place.and_then(|place| place.stated),
                ..whole
            });
            start += same.len();
        }
    }

    /// Reads a part into words, or keeps its characters for the text that
    /// replaces them.
    fn part(&mut self, page: u32, part: &Part<'_>, colors: &[Option<Rgb>], lexicon: &mut Lexicon) {
        let Some(line) = self.lines.get(part.number).copied() else {
            return;
        };
        let chars = part.line.chars.get(part.chars.clone()).unwrap_or_default();
        let format = |c: &TextChar| match c.glyph {
            Some(at) => {
                let at = usize::try_from(at).ok();
                let color = at.and_then(|at| colors.get(at).copied()).flatten();
                lexicon.formats.number(c, color)
            }
            None => formats::UNKNOWN,
        };
        let on = self.on_lines(chars, part.number, &line, format);
        let stretch = Stretch {
            flow: part.flow,
            rank: part.rank,
            page,
            block: part.block,
            unplaced: part.unplaced,
            tokens: 0..0,
            soft: false,
        };
        if let Some(element) = part.stated {
            let next = self.stretches.len();
            let held = self.replaced.entry(element).or_insert_with(|| Replaced {
                stretch: next,
                chars: Vec::new(),
            });
            held.chars.extend(on.into_iter().map(|drawn| Drawn {
                c: Cow::Owned(drawn.c.into_owned()),
                line: drawn.line,
                format: drawn.format,
            }));
            if held.stretch == next {
                self.stretches.push(stretch);
            }
            return;
        }
        let read = Spaced::of(chars, &line);
        let tokens = self.tokens(&read, &on, lexicon);
        self.stretches.push(Stretch {
            tokens,
            soft: read.text.trim_end().ends_with('\u{AD}'),
            ..stretch
        });
    }

    /// `chars`, of the line `line`, each with the number of the line it is
    /// drawn on ([`Line::on_lines`]): `number`, the line's own, or one of its
    /// own, added here. `format` gives each the number of its format.
    fn on_lines<'c>(
        &mut self,
        chars: &'c [TextChar],
        number: usize,
        line: &Line,
        mut format: impl FnMut(&TextChar) -> u32,
    ) -> Vec<Drawn<'c>> {
        let on = line.on_lines(chars);
        // The number before the first line this adds.
        let before = self.lines.len().saturating_sub(1);
        let added = on.iter().copied().max().unwrap_or(0);
        self.lines.extend(std::iter::repeat_n(*line, added));
        let number = |on: usize| if on == 0 { number } else { before + on };
        let drawn = |(c, on): (&'c TextChar, usize)| Drawn {
            c: Cow::Borrowed(c),
            line: number(on),
            format: format(c),
        };
        chars.iter().zip(on).map(drawn).collect()
    }

    /// Reads each element's stated text into words, stood on the glyphs it
    /// replaces; one whose content draws no text is read all the same, drawn
    /// nowhere this can say.
    fn state(&mut self, places: &Places, lexicon: &mut Lexicon) {
        let mut replaced = std::mem::take(&mut self.replaced);
        for (number, element) in (0u32..).zip(&places.stated) {
            let held = replaced.remove(&number);
            let read = |page: &u32| self.unread.is_none_or(|unread| *page < unread);
            let Some(page) = element.page.filter(read) else {
                continue;
            };
            let (stretch, glyphs) = match held {
                Some(held) => (Some(held.stretch), held.chars),
                None => (None, Vec::new()),
            };
            let read = Spaced::over(&element.text, glyphs.iter().map(|glyph| &*glyph.c));
            let tokens = self.tokens(&read, &glyphs, lexicon);
            match stretch.and_then(|at| self.stretches.get_mut(at)) {
                Some(stretch) => stretch.tokens = tokens,
                None => {
                    self.stretches.push(Stretch {
                        flow: Flow::Body,
                        rank: element.at,
                        page,
                        block: self.blocks,
                        unplaced: false,
                        tokens,
                        soft: false,
                    });
                    self.blocks = self.blocks.saturating_add(1);
                }
            }
        }
    }

    /// Has the blocks no order was found for that a sentence says are the
    /// text's be that ([`margins`]).
    fn place_margins(&mut self, lexicon: &Lexicon) {
        let mut read: Vec<&Stretch> = self
            .stretches
            .iter()
            .filter(|stretch| stretch.flow == Flow::Body || stretch.unplaced)
            .collect();
        crate::sort::by_key(&mut read, |stretch| stretch.block);
        // The longest line of the text on each page.
        let mut longest: BTreeMap<u32, f64> = BTreeMap::new();
        for stretch in read.iter().filter(|stretch| stretch.flow == Flow::Body) {
            let longest = longest.entry(stretch.page).or_insert(0.0);
            *longest = longest.max(self.length(stretch));
        }
        let mut blocks: Vec<margins::Block> = Vec::new();
        let mut before: Option<usize> = None;
        for block in read.chunk_by(|a, b| a.block == b.block) {
            let tokens = block
                .iter()
                .filter_map(|stretch| self.tokens.get(stretch.tokens.clone()));
            let tokens: Vec<&Token> = tokens.flatten().collect();
            let text = |token: &Token| lexicon.text(token.text);
            let (Some(line), Some((first, last))) =
                (block.last(), tokens.first().zip(tokens.last()))
            else {
                continue;
            };
            // A page's number says nothing.
            let letters = |token: &&Token| text(token).contains(char::is_alphabetic);
            if !tokens.iter().any(letters) {
                continue;
            }
            let after = first.drawn.start;
            let starts = is_over(
                &self.lines,
                before.and_then(|at| self.pieces.get(at)),
                self.pieces.get(after),
            );
            before = last.drawn.end.checked_sub(1);
            let longest = longest.get(&line.page);
            blocks.push(margins::Block {
                number: line.block,
                is_text: line.flow == Flow::Body,
                starts,
                begins: margins::Begins::of(text(first)),
                ended: is_ended(tokens.iter().rev().map(|token| (text(token), token.apart))),
                full: longest.is_some_and(|all| self.length(line) >= margins::FULL_LINE * all),
            });
        }
        margins::place(&mut blocks);
        let text = blocks.iter().filter(|block| block.is_text);
        let text: Vec<u32> = text.map(|block| block.number).collect();
        for stretch in self.stretches.iter_mut().filter(|s| s.unplaced) {
            if text.binary_search(&stretch.block).is_ok() {
                stretch.flow = Flow::Body;
            }
        }
    }

    /// How long the part of its line is that the words of `stretch` are on.
    fn length(&self, stretch: &Stretch) -> f64 {
        let tokens = self.tokens.get(stretch.tokens.clone()).unwrap_or_default();
        let drawn = tokens
            .iter()
            .filter_map(|token| self.pieces.get(token.drawn.clone()));
        let extent = |piece: &Piece| Some(self.lines.get(piece.line)?.extent(&piece.quad));
        let (low, high) = drawn
            .flatten()
            .filter_map(extent)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), (a, b)| {
                (low.min(a), high.max(b))
            });
        (high - low).max(0.0)
    }

    /// The words of `read`, whose characters are `chars`.
    fn tokens(
        &mut self,
        read: &Spaced,
        chars: &[Drawn<'_>],
        lexicon: &mut Lexicon,
    ) -> Range<usize> {
        let from = self.tokens.len();
        let mut apart = true;
        // The first character that ends past the segment's start, and one
        // past the last that starts before its end.
        let (mut first, mut past) = (0usize, 0usize);
        for ends in word_boundaries(&read.text).windows(2) {
            let &[start, end] = ends else {
                continue;
            };
            let segment = read.text.get(start..end).unwrap_or_default();
            let word: String = segment
                .chars()
                .filter(|c| *c != ' ' && !silent(*c))
                .collect();
            if word.is_empty() {
                apart |= segment.contains(' ');
                continue;
            }
            while read.spans.get(first).is_some_and(|span| span.end <= start) {
                first += 1;
            }
            past = past.max(first);
            while read.spans.get(past).is_some_and(|span| span.start < end) {
                past += 1;
            }
            let chars = chars.get(first..past).unwrap_or_default();
            let letters = read.letters(start..end, first, chars);
            let drawn = self.draw(chars);
            self.tokens.push(Token {
                text: lexicon.number(&word),
                format: lexicon.formats.word(letters),
                apart,
                drawn,
            });
            apart = false;
        }
        from..self.tokens.len()
    }

    /// The pieces of the word `chars` spell: one, but for a text stated over
    /// glyphs of several lines, which has one on each. A character a span
    /// states that no glyph draws has the box of the whole span, and is none
    /// of the word's where another of it has a glyph.
    fn draw(&mut self, chars: &[Drawn<'_>]) -> Range<usize> {
        let from = self.pieces.len();
        for piece in chars.chunk_by(|a, b| a.line == b.line) {
            let glyphs = piece.iter().filter(|drawn| drawn.c.glyph.is_some());
            let quad = oriented_union(glyphs.map(|drawn| drawn.c.quad))
                .or_else(|| oriented_union(piece.iter().map(|drawn| drawn.c.quad)));
            let Some((quad, number)) = quad.zip(piece.first().map(|drawn| drawn.line)) else {
                continue;
            };
            let Some(line) = self.lines.get(number) else {
                continue;
            };
            let middle = |c: Option<&Drawn<'_>>| c.map(|drawn| line.middle(&drawn.c.quad));
            let back = match middle(piece.first()).zip(middle(piece.last())) {
                Some((first, last)) if first != last => last < first,
                _ => line.rtl,
            };
            self.pieces.push(Piece {
                quad,
                line: number,
                place: 0,
                back,
            });
        }
        from..self.pieces.len()
    }

    /// Adds every two words with a hyphen between them inside a line.
    fn hyphened(&self, lexicon: &Lexicon, out: &mut Hyphened) {
        for stretch in &self.stretches {
            let tokens = self.tokens.get(stretch.tokens.clone()).unwrap_or_default();
            for words in tokens.windows(3) {
                let [a, hyphen, b] = words else {
                    continue;
                };
                if !hyphen.apart && is_hyphen(lexicon.text(hyphen.text)) {
                    let halves = (lexicon.key(a.text), lexicon.key(b.text));
                    *out.entry(halves).or_insert(true) &= b.apart;
                }
            }
        }
    }

    /// The words in order, those a line's end cuts put back together.
    fn reading(mut self, hyphened: &Hyphened, lexicon: &mut Lexicon) -> Reading {
        crate::sort::by_key(&mut self.stretches, |stretch| {
            (stretch.flow, stretch.rank, stretch.block)
        });
        let mut out = Reading {
            words: Vec::with_capacity(self.tokens.len()),
            flows: [0..0, 0..0, 0..0],
            standing: Vec::new(),
            drawn: Vec::with_capacity(self.pieces.len()),
            pieces: placed(self.pieces, &self.lines),
            lines: self.lines,
            pages: self.pages,
            unread: self.unread,
        };
        for (flow, slot) in Flow::ALL.into_iter().zip(0usize..) {
            let from = out.words.len();
            let mut soft = false;
            for stretch in self.stretches.iter().filter(|s| s.flow == flow) {
                let tokens = self.tokens.get(stretch.tokens.clone()).unwrap_or_default();
                let Some((first, rest)) = tokens.split_first() else {
                    continue;
                };
                // A line that runs through no text goes on in its own block.
                let last = out.words.len().checked_sub(1).filter(|at| *at >= from);
                let last = last.filter(|at| {
                    let block = out.words.get(*at).map(|word| word.block);
                    flow != Flow::Aside || block == Some(stretch.block)
                });
                let start = out.words.len();
                out.line_start(last, first, stretch, soft, hyphened, lexicon);
                // A word put back together is the line's it begins on.
                let start = start.min(out.words.len());
                for token in rest {
                    out.push(token, token.apart, stretch.block, lexicon);
                }
                if flow == Flow::Aside {
                    if let Some(line) = out.standing.last_mut() {
                        line.words.end = line.words.end.min(start);
                    }
                    if start < out.words.len() {
                        out.standing.push(Standing {
                            page: stretch.page,
                            words: start..out.words.len(),
                        });
                    }
                }
                soft = stretch.soft;
            }
            out.state_edges(from, lexicon);
            if let Some(range) = out.flows.get_mut(slot) {
                *range = from..out.words.len();
            }
        }
        out
    }
}

impl Reading {
    fn push(&mut self, token: &Token, apart: bool, block: u32, lexicon: &Lexicon) {
        let from = self.drawn.len();
        self.drawn.extend(token.drawn.clone());
        self.words.push(Word {
            key: lexicon.key(token.text),
            text: token.text,
            format: token.format,
            apart,
            edge: Edge::Word,
            block,
            drawn: from..self.drawn.len(),
        });
    }

    /// Reads `token`, the first word of `stretch`, after the word at `last`,
    /// the last of the line before, where the text goes on from it: as the
    /// rest of a word a hyphen cuts, or as a word of its own. `soft` says that
    /// line ends in a soft hyphen.
    fn line_start(
        &mut self,
        last: Option<usize>,
        token: &Token,
        stretch: &Stretch,
        soft: bool,
        hyphened: &Hyphened,
        lexicon: &mut Lexicon,
    ) {
        let next = lexicon.text(token.text);
        let begins = next.starts_with(char::is_alphanumeric);
        let word = |at: Option<usize>| at.and_then(|at| self.words.get(at));
        let (Some(at), Some(before)) = (last, word(last)) else {
            self.push(token, true, stretch.block, lexicon);
            return;
        };
        if soft && begins {
            self.join(at, at + 1, token, lexicon);
            return;
        }
        let hyphen = !before.apart && is_hyphen(lexicon.text(before.text));
        let half = at.checked_sub(1).filter(|_| hyphen);
        let apart = match word(half).zip(half) {
            None => {
                let one = before.block == stretch.block;
                !(one && no_space_between(lexicon.text(before.text), next))
            }
            Some((word, half)) => {
                match hyphened.get(&(word.key, lexicon.key(token.text))) {
                    Some(apart) => *apart,
                    None => {
                        let line = [word.text, before.text].map(|text| lexicon.text(text));
                        if hyphen_join(&line.concat(), Some(next)) == Some(HyphenJoin::Hard) {
                            self.join(half, at, token, lexicon);
                            return;
                        }
                        // A hyphen that stands against the word before it
                        // stands against the one after.
                        !begins
                    }
                }
            }
        };
        self.push(token, apart, stretch.block, lexicon);
    }

    /// Puts `token` to the word at `half`, whose hyphen, where it is a word
    /// of its own, is every word from `rest` on.
    fn join(&mut self, half: usize, rest: usize, token: &Token, lexicon: &mut Lexicon) {
        let from = self.drawn.len();
        let after = self.words.get(rest..).unwrap_or_default();
        let words = self.words.get(half).into_iter().chain(after);
        let drawn: Vec<Range<usize>> = words.map(|word| word.drawn.clone()).collect();
        for number in drawn.into_iter().flatten() {
            self.drawn.extend(self.drawn.get(number).copied());
        }
        self.drawn.extend(token.drawn.clone());
        self.words.truncate(rest);
        if let Some(word) = self.words.get_mut(half) {
            let whole = [word.text, token.text].map(|text| lexicon.text(text));
            let whole = whole.concat();
            word.text = lexicon.number(&whole);
            word.key = lexicon.key(word.text);
            word.format = lexicon.formats.joined(word.format, token.format);
            word.drawn = from..self.drawn.len();
        }
    }
}

/// A line's text as its words are cut from it: with one space wherever its
/// characters are set apart, and no other white space.
pub(crate) struct Spaced {
    pub(crate) text: String,
    /// Where in it each character's text is, in order.
    pub(crate) spans: Vec<Range<usize>>,
}

/// `c`, or the one white-space character a [`Spaced`] text has.
fn spaced(c: char) -> char {
    if c.is_whitespace() {
        ' '
    } else {
        c
    }
}

impl Spaced {
    /// `text`, which an element states for what `glyphs` draw (14.9.4), with
    /// what of it each glyph stands for: letter for letter where the two have
    /// as many, and otherwise where they read the same, with all that lies
    /// between two such places standing on every glyph that does. What no
    /// glyph is left for stands on the one before it.
    pub(crate) fn over<'c>(text: &str, glyphs: impl Iterator<Item = &'c TextChar>) -> Spaced {
        let text: String = text.chars().map(spaced).collect();
        let letter = |c: &char| !c.is_whitespace();
        let (letters, at): (Vec<u32>, Vec<Range<usize>>) = text
            .char_indices()
            .filter(|(_, c)| letter(c))
            .map(|(at, c)| (u32::from(c), at..at + c.len_utf8()))
            .unzip();
        let (mut drawn, mut by) = (Vec::new(), Vec::new());
        let mut count = 0usize;
        for glyph in glyphs {
            for c in glyph.text.chars().filter(letter) {
                drawn.push(u32::from(c));
                by.push(count);
            }
            count += 1;
        }
        let runs = if letters.len() == drawn.len() {
            vec![Run {
                old: 0,
                new: 0,
                len: letters.len(),
            }]
        } else {
            align(&letters, &drawn).runs
        };
        // Each glyph with the first and the last of the letters it stands
        // for.
        let mut stands: Vec<Option<(usize, usize)>> = vec![None; count];
        let mut stand = |glyph: Option<&usize>, (first, last): (usize, usize)| {
            if let Some(slot) = glyph.and_then(|at| stands.get_mut(*at)) {
                let (from, to) = slot.unwrap_or((first, last));
                *slot = Some((from.min(first), to.max(last)));
            }
        };
        for run in &runs {
            for by_letter in 0..run.len {
                let letter = run.old + by_letter;
                stand(by.get(run.new + by_letter), (letter, letter));
            }
        }
        for (stated, left) in gaps(&runs, &(0..letters.len()), &(0..drawn.len())) {
            let Some(last) = stated.end.checked_sub(1).filter(|at| *at >= stated.start) else {
                continue;
            };
            if left.is_empty() {
                let before = left.start.checked_sub(1).unwrap_or(left.start);
                stand(by.get(before), (stated.start, last));
            }
            for glyph in by.get(left).unwrap_or_default() {
                stand(Some(glyph), (stated.start, last));
            }
        }
        let mut end = 0usize;
        let spans = stands.into_iter().map(|letters| {
            let span =
                letters.and_then(|(first, last)| Some(at.get(first)?.start..at.get(last)?.end));
            let span = span.unwrap_or(end..end);
            end = span.end;
            span
        });
        let spans = spans.collect();
        Spaced { text, spans }
    }

    fn push(&mut self, text: &str) {
        let start = self.text.len();
        self.text.extend(text.chars().map(spaced));
        self.spans.push(start..self.text.len());
    }

    /// The letters of the word at `word`, as counts of them with the format
    /// they have: `chars` are the characters it is drawn by, the first of them
    /// the one `first` says. Each letter has the format of the first character
    /// that stands for it.
    fn letters(&self, word: Range<usize>, first: usize, chars: &[Drawn<'_>]) -> Vec<(usize, u32)> {
        let count = |part: Range<usize>| {
            let part = self.text.get(part).unwrap_or_default();
            if part.is_ascii() {
                return part.bytes().filter(|c| *c != b' ').count();
            }
            let part: String = part.chars().filter(|c| *c != ' ' && !silent(*c)).collect();
            spelling(&part).chars().count()
        };
        let mut out = Vec::with_capacity(2 * chars.len() + 1);
        let mut at = word.start;
        for (span, drawn) in self
            .spans
            .get(first..)
            .unwrap_or_default()
            .iter()
            .zip(chars)
        {
            let (from, to) = (span.start.max(at), span.end.min(word.end));
            if from < to {
                out.push((count(at..from), formats::UNKNOWN));
                out.push((count(from..to), drawn.format));
                at = to;
            }
        }
        out.push((count(at..word.end), formats::UNKNOWN));
        out
    }

    /// The text of `chars` on `line`, a space put in where the pen moved on
    /// past the word before by more than [`INSERTED_SPACE_GAP`] of an em, in
    /// either direction, as the inserted-space option reads a space — by an em
    /// between two characters of a script that sets none ([`unspaced`]) —
    /// along a horizontal line, and never inside a text a span states, which
    /// states its own spaces.
    pub(crate) fn of(chars: &[TextChar], line: &Line) -> Spaced {
        let mut out = Spaced {
            text: String::new(),
            spans: Vec::with_capacity(chars.len()),
        };
        // How far the word being read reaches along the line, with its last
        // character.
        let mut word: Option<((f64, f64), &TextChar)> = None;
        for c in chars {
            if c.text.chars().all(char::is_whitespace) {
                word = word.filter(|_| c.text.is_empty());
                out.push(&c.text);
                continue;
            }
            let here = line.extent(&c.quad);
            if let Some(((low, high), last)) = word {
                let gap = (here.0 - high).max(low - here.1);
                let least = if no_space_between(&last.text, &c.text) {
                    1.0
                } else {
                    INSERTED_SPACE_GAP
                };
                let one = last.stated.is_some() && last.stated == c.stated;
                if gap > least * last.size.max(c.size) && !line.vertical && !one {
                    out.text.push(' ');
                    word = None;
                }
            }
            let (low, high) =
                word.map_or(here, |((low, high), _)| (low.min(here.0), high.max(here.1)));
            word = Some(((low, high), c));
            out.push(&c.text);
        }
        out
    }
}

/// Whether what `next` draws stands at the head of another page, or of another
/// column, than what `last` does, which is read just before it on a line in
/// the same direction.
fn is_over(lines: &[Line], last: Option<&Piece>, next: Option<&Piece>) -> bool {
    let here = |piece: Option<&Piece>| {
        let piece = piece?;
        let line = lines.get(piece.line)?;
        let (x0, y0, x1, y1) = piece.quad.bounds();
        Some((line, line.across(((x0 + x1) / 2.0, (y0 + y1) / 2.0))))
    };
    let Some(((line, foot), (next, head))) = here(last).zip(here(next)) else {
        return false;
    };
    let along = line.along.0 * next.along.0 + line.along.1 * next.along.1;
    if line.vertical != next.vertical || along < 0.99 {
        return false;
    }
    // A column begins above where the one before it ends.
    line.page != next.page || (!next.vertical && head > foot)
}

/// `pieces` with each one's place among them, by line and then along it.
fn placed(mut pieces: Vec<Piece>, lines: &[Line]) -> Vec<Piece> {
    let along = |piece: &Piece| {
        let line = lines.get(piece.line);
        (
            piece.line,
            line.map_or(0.0, |line| line.middle(&piece.quad)),
        )
    };
    let at: Vec<(usize, f64)> = pieces.iter().map(along).collect();
    let mut order: Vec<usize> = (0..pieces.len()).collect();
    crate::sort::by(&mut order, |a, b| match (at.get(*a), at.get(*b)) {
        (Some(a), Some(b)) => a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)),
        _ => std::cmp::Ordering::Equal,
    });
    for (place, at) in order.into_iter().enumerate() {
        if let Some(piece) = pieces.get_mut(at) {
            piece.place = place;
        }
    }
    pieces
}

impl Reading {
    /// States how good a place to cut the text is before each word from `from`
    /// on, all of one flow: at a block's start, but where a sentence only goes
    /// on in it; after a sentence's last mark and what closes round it; and
    /// where a space is.
    fn state_edges(&mut self, from: usize, lexicon: &Lexicon) {
        let mut edges = Vec::with_capacity(self.words.len().saturating_sub(from));
        let mut before: Option<usize> = None;
        // Whether a sentence has just ended, and whether its mark is one a
        // space follows.
        let mut ended: Option<bool> = None;
        for (at, word) in self.words.iter().enumerate().skip(from) {
            let text = lexicon.text(word.text);
            let last = before.and_then(|at| self.words.get(at));
            let starts = last.is_none_or(|last| last.block != word.block);
            let goes_on = || ended.is_none() && before.is_some_and(|b| self.goes_on(b, at, text));
            edges.push(if starts && !goes_on() {
                Edge::Block
            } else if ended.is_some_and(|spaced| word.apart || !spaced) {
                Edge::Sentence
            } else if word.apart {
                Edge::Word
            } else {
                Edge::Inside
            });
            before = Some(at);
            ended = ends_sentence(text).or(ended.filter(|_| !word.apart && closes(text)));
        }
        let words = self.words.get_mut(from..).unwrap_or_default();
        for (word, edge) in words.iter_mut().zip(edges) {
            word.edge = edge;
        }
    }

    /// Whether the sentence the word at `last` is in, the last of its block,
    /// goes on in the next one with the word at `at`, which reads `text`: with
    /// a letter that is no capital, at the head of another page or of another
    /// column.
    fn goes_on(&self, last: usize, at: usize, text: &str) -> bool {
        let (last, next) = (self.pieces(last).next_back(), self.pieces(at).next());
        Begins::of(text) != Begins::Other && is_over(&self.lines, last, next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_pdf_cos::build::{DocumentBuilder, PageBuilder};

    /// A document with a page for each of `pages`, drawn by its content.
    fn document(pages: &[&str]) -> Document {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        for content in pages {
            builder.add_page(612.0, 792.0, |page: &mut PageBuilder| {
                page.raw(content.as_bytes());
            });
        }
        let bytes = builder.finish();
        crate::subset::tests_support::written_support::authored("words to compare", &bytes)
    }

    /// The document's words in a flow, each with what is before it: `|` for a
    /// block's start, `.` for a sentence's, a space, or nothing.
    fn read(document: &Document, flow: Flow) -> String {
        let (lexicon, reading, _) = both(document, document);
        shown(&lexicon, &reading, flow)
    }

    fn shown(lexicon: &Lexicon, reading: &Reading, flow: Flow) -> String {
        let words = reading.words.get(reading.flow(flow)).unwrap_or_default();
        let mut out = String::new();
        for word in words {
            out.push_str(match word.edge {
                Edge::Block => "|",
                Edge::Sentence if word.apart => ". ",
                Edge::Sentence => ".",
                Edge::Word => " ",
                Edge::Inside => "",
            });
            out.push_str(lexicon.text(word.text));
        }
        out
    }

    fn line(y: f64, text: &str) -> String {
        format!("BT /F1 12 Tf 72 {y} Td ({text}) Tj ET\n")
    }

    /// A paragraph read over its lines, with the hyphen a line ends in and
    /// the ones a word owns; and the edges of its sentences.
    #[test]
    fn a_paragraph_is_read_over_its_lines() {
        let text = [
            line(600.0, "One well-known pre- and post-war exam-"),
            line(586.0, "ple. \"It is.\" So it was \\(once.\\) A well-"),
            line(572.0, "known pre-"),
            line(558.0, "and post-Roman Franco-"),
            line(544.0, "Prussian 1990-"),
            line(530.0, "95 set - "),
            line(516.0, "apart."),
        ];
        assert_eq!(
            read(&document(&[&text.concat()]), Flow::Body),
            "|One well-known pre- and post-war example.. \"It is.\". So it was (once.). \
             A well-known pre- and post-Roman Franco-Prussian 1990-95 set - apart."
        );
    }

    /// A sentence that goes on at the head of the next page or of the next
    /// column is not cut there; what begins with a capital, or after a
    /// sentence's end, or below on the page is a block of its own.
    #[test]
    fn a_sentence_goes_on_over_a_page_and_a_column() {
        let over = |foot: &str, head: &str| {
            let pages = [line(300.0, foot), line(600.0, head)];
            read(&document(&[&pages[0], &pages[1]]), Flow::Body)
        };
        assert_eq!(over("The text goes", "on here."), "|The text goes on here.");
        assert_eq!(
            over("The text ends.", "so here."),
            "|The text ends.|so here."
        );
        assert_eq!(
            over("The text ends", "And here."),
            "|The text ends|And here."
        );
        assert_eq!(
            over("The text ends", "3 are here."),
            "|The text ends|3 are here."
        );

        let below = [line(600.0, "The text ends"), line(540.0, "so here.")];
        let below = read(&document(&[&below.concat()]), Flow::Body);
        assert_eq!(below, "|The text ends|so here.");

        let column = |x: f64, lines: [&str; 4]| -> String {
            let line = |(row, text): (usize, &str)| {
                let y = 600.0 - 14.0 * row as f64;
                format!("BT /F1 12 Tf {x} {y} Td ({text}) Tj ET\n")
            };
            lines.into_iter().enumerate().map(line).collect()
        };
        let left = [
            "Nobody saw the ship leave the",
            "harbour that night, and nobody",
            "in the whole of the town would",
            "say afterwards that they had",
        ];
        let right = [
            "seen it. The lamps on the quay",
            "had long gone out by then, and",
            "the tide had turned an hour or",
            "more before the bells rang out.",
        ];
        let columns = column(72.0, left) + &column(320.0, right);
        let expected = format!("|{} {}", left.join(" "), right.join(" "));
        assert_eq!(
            read(&document(&[&columns]), Flow::Body),
            expected.replace("it. The", "it.. The")
        );
    }

    /// Past the most words, no page is read, and which is the first is kept;
    /// the page the limit is met on is read whole.
    #[test]
    fn a_page_past_the_limit_is_not_read() {
        let page = |word: &str| line(600.0, &[word; 6].join(" "));
        let pages = [page("one"), page("two"), page("three")];
        let pages: Vec<&str> = pages.iter().map(String::as_str).collect();
        let document = document(&pages);
        let read = |most: usize| {
            let (_, reading, _) = both_within(&document, &document, [most; 2]);
            (reading.unread, reading.words.len())
        };
        assert_eq!(read(18), (None, 18));
        assert_eq!(read(12), (Some(2), 12));
        assert_eq!(read(7), (Some(2), 12));
        assert_eq!(read(6), (Some(1), 6));
        assert_eq!(read(0), (Some(0), 0));
    }

    /// The glyphs a stated text stands on, each with what it reads.
    fn drawn(glyphs: &[&str]) -> Vec<TextChar> {
        let document = document(&[&line(600.0, "x")]);
        let page = document.page(0).expect("a page").text();
        let lines = page.lines();
        let one = lines.first().and_then(|line| line.chars.first());
        let one = one.expect("a character");
        let of = |text: &&str| TextChar {
            text: (*text).to_owned(),
            ..one.clone()
        };
        glyphs.iter().map(of).collect()
    }

    /// What an element states stands on its glyphs where they read the same,
    /// all of a part that does not on all of the glyphs left there, and where
    /// there are as many of one as of the other, one on each.
    #[test]
    fn a_stated_text_stands_on_what_it_replaces() {
        let over = |text: &str, glyphs: &[&str]| -> Vec<String> {
            let read = Spaced::over(text, drawn(glyphs).iter());
            assert_eq!(read.text, text);
            assert!(read.spans.windows(2).all(|pair| pair[0].end <= pair[1].end));
            let part = |span: &Range<usize>| text[span.clone()].to_owned();
            read.spans.iter().map(part).collect()
        };
        // A hyphen the text has not, and a ligature.
        assert_eq!(
            over("a find", &["a", "\u{AD}", "fi", "n", "d"]),
            ["a", "", "fi", "n", "d"]
        );
        // As many letters, none read alike.
        assert_eq!(over("ab c", &["1", "2", " ", "3"]), ["a", "b", "", "c"]);
        // More letters than glyphs: what lies between two read alike is on
        // all the glyphs there.
        assert_eq!(
            over("x = 1/2 y", &["x", "=", "\u{BD}", "y"]),
            ["x", "=", "1/2", "y"]
        );
        // And what no glyph is left for is on the one before, or the first.
        assert_eq!(over("ab", &["a"]), ["ab"]);
        assert_eq!(over("ab", &["b"]), ["ab"]);
        assert_eq!(over("ab", &[]), Vec::<String>::new());
    }

    /// The end and the start of a word on a line set down the page.
    #[test]
    fn a_vertical_word_ends_at_its_foot() {
        let line = Line {
            page: 4,
            along: (0.0, -1.0),
            vertical: true,
            rtl: false,
        };
        let quad = Quad {
            ul: (10.0, 90.0),
            ur: (22.0, 90.0),
            ll: (10.0, 60.0),
            lr: (22.0, 60.0),
        };
        let word = |drawn: Range<usize>| Word {
            key: 0,
            text: 0,
            format: 0,
            apart: true,
            edge: Edge::Block,
            block: 0,
            drawn,
        };
        let piece = |back: bool| Piece {
            quad,
            line: 0,
            place: 0,
            back,
        };
        let reading = Reading {
            words: vec![word(0..1), word(1..2), word(2..2)],
            flows: [0..3, 3..3, 3..3],
            standing: Vec::new(),
            drawn: vec![0, 1],
            pieces: vec![piece(false), piece(true)],
            lines: vec![line],
            pages: 5,
            unread: None,
        };
        let height = |at: usize, end: bool| {
            let region = reading.edge(at, end)?;
            assert_eq!(region.page, 4);
            assert_eq!(
                (region.quad.ll, region.quad.lr),
                (region.quad.ul, region.quad.ur)
            );
            assert_eq!((region.quad.ll.0, region.quad.lr.0), (10.0, 22.0));
            Some(region.quad.ll.1)
        };
        assert_eq!(height(0, true), Some(60.0));
        assert_eq!(height(0, false), Some(90.0));
        // One read up the line ends at its head.
        assert_eq!(height(1, true), Some(90.0));
        // And one drawn nowhere has no end.
        assert_eq!(height(2, true), None);
    }

    /// Two texts of one spelling have one number to be compared by, whichever
    /// is met first, and each keeps its own to be shown.
    #[test]
    fn a_text_is_numbered_by_its_spelling() {
        for turned in [false, true] {
            let mut lexicon = Lexicon::default();
            let mut texts = ["\u{FB01}ne", "fine", "caf\u{E9}", "cafe\u{301}", "cafe"];
            if turned {
                texts.reverse();
            }
            let numbers = texts.map(|text| lexicon.number(text));
            let shown = numbers.map(|number| lexicon.text(number).to_owned());
            assert_eq!(shown, texts);
            let key = |text: &str| {
                let at = texts.iter().position(|t| *t == text).unwrap_or_default();
                lexicon.key(numbers[at])
            };
            assert_eq!(key("\u{FB01}ne"), key("fine"));
            assert_eq!(key("caf\u{E9}"), key("cafe\u{301}"));
            assert_ne!(key("caf\u{E9}"), key("cafe"));
            assert_ne!(key("fine"), key("cafe"));
        }
    }
}
