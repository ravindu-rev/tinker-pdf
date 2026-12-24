//! The lines that stand on two documents' pages and run through none of
//! their text ([`Flow::Aside`](super::read::Flow::Aside)): running heads and
//! feet, page numbers, stamps, and what no order was found for.
//!
//! # Whose they are
//!
//! Such a line is its page's. A text that grows by a page has one running
//! head more, one page number more, and another number on each page after, and
//! none of that is an edit: it is what laying a text out on pages makes
//! (14.8.2.2), and makes anew each time. So a line is looked for on the pages
//! that have its page's text in the other document ([`Spans`]), and is
//! changed where none of them has it.
//!
//! # A page's number
//!
//! A number that goes up with the pages is its page's, and is compared as
//! that whatever it is, as the number of pages after it is
//! ([`state_numbers`]): `Page 3 of 12` and `Page 4 of 13` are one line.
//!
//! # One change for all the pages
//!
//! A running head is one line on many pages. The lines changed are compared
//! once each, word by word, and a change is on every page that has it. So is
//! the change of format of a line that both documents have, set another way.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use super::diff::{gaps, shared, Edge, Run, Side};
use super::formats::Reset;
use super::read::{Lexicon, Reading};
use super::{ChangeClass, ChangeRegion, ChangeSide, ComparisonChange};
use crate::reading_order::numeral;

/// What a page's number is compared by, written in digits; the two after are
/// for a small roman numeral and a capital one. No text's number is as high.
const PAGE_NUMBER: u32 = u32::MAX - 2;

/// What the number of pages is compared by, and the two after it, likewise.
const PAGE_COUNT: u32 = u32::MAX - 5;

/// How many of the pages that have a line's page's text are looked at for the
/// line set as it is.
const PAGES_LOOKED_AT: usize = 8;

/// For each page of one document that shares words with the other, the first
/// and the last of the other's pages they are on.
#[derive(Default)]
pub(super) struct Spans(BTreeMap<u32, (u32, u32)>);

impl Spans {
    /// The new document's pages by the old one's, and the old one's by the
    /// new's, as the words `kept` say, which the two have in one order, and
    /// for a page that has none of those the words `apart`.
    pub(super) fn both<'r>(
        [old, new]: [&Reading; 2],
        kept: impl Iterator<Item = &'r Run>,
        apart: impl Iterator<Item = &'r Run>,
    ) -> [Spans; 2] {
        let pages = |run: &Run| {
            let run = *run;
            let pair = move |by| old.page(run.old + by).zip(new.page(run.new + by));
            (0..run.len).filter_map(pair)
        };
        let of = |pairs: &mut dyn Iterator<Item = (u32, u32)>| {
            let mut out = [Spans::default(), Spans::default()];
            for (a, b) in pairs {
                out[0].add(a, b);
                out[1].add(b, a);
            }
            out
        };
        let mut out = of(&mut kept.flat_map(pages));
        for (spans, apart) in out.iter_mut().zip(of(&mut apart.flat_map(pages))) {
            for (page, span) in apart.0 {
                spans.0.entry(page).or_insert(span);
            }
        }
        out
    }

    /// Has the pages of the two documents that share no other word share those of the lines
    /// that are their page's own ([`OwnLines`]).
    pub(super) fn with_own(mut spans: [Spans; 2], own: &OwnLines) -> [Spans; 2] {
        for (at, spans) in spans.iter_mut().enumerate() {
            let mut of_lines = Spans::default();
            for (page, other) in &own.shared {
                let [page, other] = if at == 0 {
                    [page, other]
                } else {
                    [other, page]
                };
                of_lines.add(*page, *other);
            }
            for (page, span) in of_lines.0 {
                spans.0.entry(page).or_insert(span);
            }
        }
        spans
    }

    fn add(&mut self, page: u32, other: u32) {
        let span = self.0.entry(page).or_insert((other, other));
        *span = (span.0.min(other), span.1.max(other));
    }

    /// Whether `other`, a page of the other document, is one of those that
    /// have the text of `page`.
    pub(super) fn holds(&self, page: u32, other: u32) -> bool {
        let (from, to) = self.of(page);
        (from..=to).contains(&other)
    }

    /// The first and the last of the pages that have the text of `page` in
    /// the other document. A page that shares no word with it stands between
    /// the page before that does and the page after.
    fn of(&self, page: u32) -> (u32, u32) {
        if let Some(span) = self.0.get(&page) {
            return *span;
        }
        let before = self.0.range(..page).next_back();
        let after = self.0.range(page..).next();
        let from = before.map_or(0, |(_, span)| span.1);
        let to = after.map_or(u32::MAX, |(_, span)| span.0);
        (from.min(to), from.max(to))
    }

    /// The one of those pages that `page` is where no other says better: the
    /// first, and for a page that shares no word the one as far from the page
    /// before that does.
    fn paired(&self, page: u32) -> u32 {
        let (from, to) = self.of(page);
        if self.0.contains_key(&page) {
            return from;
        }
        let before = self.0.range(..page).next_back();
        let past = before.map_or(page, |(before, _)| page - before);
        from.saturating_add(past).min(to)
    }
}

/// The words by which a line that stands on a page is that page's own: those of it that no
/// other page of its document has in such a line, a word with a letter in it and no numeral. A
/// title under a drawing has such, and a running head has none.
#[derive(Default)]
pub(super) struct OwnLines {
    /// The words of the old document that are so.
    pub(super) words: BTreeSet<usize>,
    /// The pages of the old document and of the new one that have any.
    pub(super) pages: [BTreeSet<u32>; 2],
    /// For each such word that both documents have, the page of the old one that has it and
    /// that of the new one.
    pub(super) shared: Vec<(u32, u32)>,
}

impl OwnLines {
    pub(super) fn of(lexicon: &Lexicon, old: &Reading, new: &Reading) -> OwnLines {
        // Each such word by what it is compared by, with its page and where it stands.
        let of = |reading: &Reading| {
            let mut on: BTreeMap<u32, Option<(u32, Vec<usize>)>> = BTreeMap::new();
            for line in &reading.standing {
                for at in line.words.clone() {
                    let Some(word) = reading.words.get(at) else {
                        continue;
                    };
                    let text = lexicon.text(word.text);
                    if numeral(text).is_some() || !text.contains(char::is_alphabetic) {
                        continue;
                    }
                    match on.entry(word.key).or_insert(Some((line.page, Vec::new()))) {
                        Some((page, places)) if *page == line.page => places.push(at),
                        slot => *slot = None,
                    }
                }
            }
            on.into_iter().filter_map(|(key, own)| Some((key, own?)))
        };
        let olds = crate::sort::map(of(old));
        let news = crate::sort::map(of(new));
        let pages = |own: &BTreeMap<u32, (u32, Vec<usize>)>| {
            crate::sort::set(own.values().map(|(page, _)| *page))
        };
        let shared = olds
            .iter()
            .filter_map(|(key, (page, _))| news.get(key).map(|(other, _)| (*page, *other)));
        OwnLines {
            shared: shared.collect(),
            pages: [pages(&olds), pages(&news)],
            words: crate::sort::set(olds.values().flat_map(|(_, words)| words.iter().copied())),
        }
    }
}

/// One line on one page.
struct Line {
    page: u32,
    words: Range<usize>,
    /// What its words are compared by.
    keys: Vec<u32>,
    /// The numbers of how they are set.
    formats: Vec<u32>,
}

impl Line {
    /// Whether it is set as `other` is, which has the same words.
    fn is_set_as(&self, other: &Line, lexicon: &Lexicon) -> bool {
        let mut words = self.formats.iter().zip(&other.formats);
        words.all(|(a, b)| lexicon.formats.apart(*a, *b).is_none())
    }
}

/// A numeral in a line.
struct Number {
    /// The line's words with its numerals left open, by number.
    form: usize,
    /// Which of the line's words it is.
    at: usize,
    /// 0 for the old document, 1 for the new.
    side: usize,
    page: u32,
    line: usize,
    value: i64,
    /// 0 for digits, 1 for a small roman numeral, 2 for a capital one.
    kind: u32,
}

impl Number {
    /// What it is past its page's place in the document: one number for every
    /// page of a text whose pages are numbered on from each other.
    fn past(&self) -> i64 {
        self.value - i64::from(self.page)
    }
}

/// A line one document has where the other does not, or that the two have set
/// in two ways.
struct Changed {
    keys: Vec<u32>,
    /// Its words on each page it is changed on, with the page.
    places: Vec<(u32, Range<usize>)>,
}

impl Changed {
    /// The lines `numbers` of `lines`, which have the same words.
    fn of(lines: &[Line], numbers: &BTreeSet<usize>) -> Changed {
        let lines: Vec<&Line> = numbers.iter().filter_map(|at| lines.get(*at)).collect();
        Changed {
            keys: lines
                .first()
                .map_or_else(Vec::new, |line| line.keys.clone()),
            places: lines
                .iter()
                .map(|line| (line.page, line.words.clone()))
                .collect(),
        }
    }

    /// The word `at` words into the line, on the first page that has it.
    fn word(&self, at: usize) -> Option<usize> {
        let (_, words) = self.places.first()?;
        Some(words.start + at).filter(|at| *at < words.end)
    }
}

/// The lines that stand on the pages of two documents, compared.
pub(super) struct Furniture {
    /// The lines changed, the old document's and the new one's.
    changed: [Vec<Changed>; 2],
    /// The lines the two have set in two ways, the old document's and the new
    /// one's.
    reset: Vec<[Changed; 2]>,
    /// The words of the lines of the old document that the new one has, each
    /// with those of the line there that it is.
    kept: Vec<[Range<usize>; 2]>,
    /// Which pages of the other document have the text of each page.
    spans: [Spans; 2],
}

/// What became of the words of the old document's lines: each that the new one
/// has with the one that it is there, and the words that others are in the place
/// of with those.
type LineFates = (Vec<(usize, usize)>, Vec<(Vec<usize>, Vec<usize>)>);

impl Furniture {
    /// Compares the lines of `old` and `new`, whose pages have each other's
    /// text as `spans` say.
    pub(super) fn of(
        lexicon: &Lexicon,
        old: &Reading,
        new: &Reading,
        spans: [Spans; 2],
    ) -> Furniture {
        let mut lines = [lines(old), lines(new)];
        state_numbers(&mut lines, [old, new], lexicon);

        // Each line as the number its words have, which of the like lines of
        // its page it is, and its page.
        let mut numbers: BTreeMap<&[u32], usize> = BTreeMap::new();
        let stands = lines.each_ref().map(|lines| {
            let mut on_page: BTreeMap<(u32, usize), usize> = BTreeMap::new();
            let mut stands: Vec<(usize, usize, u32)> = Vec::with_capacity(lines.len());
            for line in lines {
                let next = numbers.len();
                let number = *numbers.entry(&line.keys).or_insert(next);
                let like = on_page.entry((line.page, number)).or_insert(0);
                stands.push((number, *like, line.page));
                *like += 1;
            }
            stands
        });
        let mut reset = Resets::default();
        let mut like_lines: Vec<[Range<usize>; 2]> = Vec::new();
        let changed = [(0usize, 1usize), (1, 0)].map(|(here, there)| {
            let others = stands[there].iter().enumerate();
            let others = crate::sort::map(others.map(|(at, stands)| (*stands, at)));
            let mut slots: BTreeMap<(usize, usize), usize> = BTreeMap::new();
            let mut changed: Vec<Changed> = Vec::new();
            for ((at, line), (number, like, page)) in
                lines[here].iter().enumerate().zip(&stands[here])
            {
                let (from, to) = spans[here].of(*page);
                let kept = (*number, *like, from)..=(*number, *like, to);
                let mut kept = others.range(kept).map(|(_, at)| *at).peekable();
                if let Some(first) = kept.peek().copied() {
                    let other = |at: usize| lines[there].get(at);
                    if here == 0 {
                        let page = spans[here].paired(*page);
                        let at = others.get(&(*number, *like, page)).copied();
                        let there = other(at.unwrap_or(first));
                        let there = there.map(|there| [line.words.clone(), there.words.clone()]);
                        like_lines.extend(there);
                    }
                    let alike = |at| other(at).is_some_and(|o| o.is_set_as(line, lexicon));
                    if !kept.take(PAGES_LOOKED_AT).any(alike) {
                        let mut pair = [(at, Some(line)), (first, other(first))];
                        pair.rotate_left(here);
                        reset.add((*number, *like), pair);
                    }
                    continue;
                }
                let next = changed.len();
                let slot = *slots.entry((*number, *like)).or_insert(next);
                if slot == next {
                    changed.push(Changed {
                        keys: line.keys.clone(),
                        places: Vec::new(),
                    });
                }
                if let Some(line_changed) = changed.get_mut(slot) {
                    line_changed.places.push((*page, line.words.clone()));
                }
            }
            changed
        });
        Furniture {
            changed,
            reset: reset.lines(&lines),
            kept: like_lines,
            spans,
        }
    }

    /// Whether `other`, a page of the new document, is one of those that have
    /// the text of `page`, one of the old.
    pub(super) fn is_page(&self, page: u32, other: u32) -> bool {
        self.spans[0].holds(page, other)
    }

    /// The blocks of the lines changed on one page alone, the old document's
    /// (`side` 0) or the new one's: such a one may be a block of the other's
    /// text.
    pub(super) fn blocks(
        &self,
        side: usize,
        reading: &Reading,
        lexicon: &Lexicon,
    ) -> Vec<Range<usize>> {
        let block = |at: usize| reading.words.get(at).map(|word| word.block);
        let mut out: Vec<Range<usize>> = Vec::new();
        for line in self.changed.get(side).into_iter().flatten() {
            let [(_, words)] = line.places.as_slice() else {
                continue;
            };
            match out.last_mut() {
                Some(last)
                    if last.end == words.start && block(last.start) == block(words.start) =>
                {
                    last.end = words.end;
                }
                _ => out.push(words.clone()),
            }
        }
        out.retain(|words| reading.letters(words.clone(), lexicon));
        out
    }

    /// Leaves out the changed lines whose words are `taken`, compared
    /// elsewhere: the old document's and the new one's.
    pub(super) fn leave(&mut self, taken: &[Vec<bool>; 2]) {
        for (lines, taken) in self.changed.iter_mut().zip(taken) {
            lines.retain(|line| {
                let word = line.word(0).and_then(|word| taken.get(word));
                word != Some(&true)
            });
        }
    }

    /// The changes between the lines that are left: of their words, and then
    /// of their format.
    pub(super) fn changes(
        &self,
        lexicon: &Lexicon,
        old: &Reading,
        new: &Reading,
        cuts: &mut usize,
    ) -> Vec<ComparisonChange> {
        let [olds, news] = &self.changed;
        let (a, b) = (Words::of(olds, old), Words::of(news, new));
        let runs = shared(a.side(), b.side(), cuts);
        let mut out = Vec::new();
        for (gone, come) in gaps(&runs, &(0..a.at.len()), &(0..b.at.len())) {
            let gone_words = a.at.get(gone.clone()).unwrap_or_default();
            let come_words = b.at.get(come.clone()).unwrap_or_default();
            let mut change = ComparisonChange {
                class: match (gone.is_empty(), come.is_empty()) {
                    (true, _) => ChangeClass::Insert,
                    (_, true) => ChangeClass::Delete,
                    _ => ChangeClass::Replace,
                },
                old: side(olds, old, lexicon, gone_words),
                new: side(news, new, lexicon, come_words),
            };
            // A number that is its page's in the one document alone.
            if change.old.text == change.new.text {
                continue;
            }
            if gone.is_empty() {
                let place = self.place(1, (news, new, come_words), (olds, old), (&a, gone.start));
                change.old.place = place;
            } else if come.is_empty() {
                let place = self.place(0, (olds, old, gone_words), (news, new), (&b, come.start));
                change.new.place = place;
            }
            out.push(change);
        }
        let kept = runs.iter().flat_map(|run| {
            let (a, b) = (run.old, run.new);
            (0..run.len).map(move |by| (a + by, b + by))
        });
        out.extend(formats(lexicon, (olds, old, &a), (news, new, &b), kept));
        for [olds, news] in &self.reset {
            let (olds, news) = (std::slice::from_ref(olds), std::slice::from_ref(news));
            let (a, b) = (Words::of(olds, old), Words::of(news, new));
            let kept = (0..a.at.len().min(b.at.len())).map(|at| (at, at));
            out.extend(formats(lexicon, (olds, old, &a), (news, new, &b), kept));
        }
        out
    }

    /// What became of the words of the old document's lines that are left. A line
    /// changed on several pages has each page's own words where the new one's is,
    /// on the pages that have that page's text.
    pub(super) fn fates(&self, [old, new]: [&Reading; 2], cuts: &mut usize) -> LineFates {
        let kept = self.kept.iter();
        let mut kept: Vec<(usize, usize)> = kept
            .flat_map(|[was, is]| was.clone().zip(is.clone()))
            .collect();
        let mut instead = Vec::new();
        let [olds, news] = &self.changed;
        let (a, b) = (Words::of(olds, old), Words::of(news, new));
        let runs = shared(a.side(), b.side(), cuts);
        for run in &runs {
            for by in 0..run.len {
                let pair = a.at.get(run.old + by).zip(b.at.get(run.new + by));
                let Some(((line, word), (other, there))) = pair else {
                    continue;
                };
                for (was, is) in self.places(*line, *other) {
                    kept.push((was.start + word, is.start + there));
                }
            }
        }
        for (gone, come) in gaps(&runs, &(0..a.at.len()), &(0..b.at.len())) {
            let gone = a.at.get(gone).unwrap_or_default();
            let come = b.at.get(come).unwrap_or_default();
            // Words of one line that words of one line are in the place of.
            let line = |words: &[(usize, usize)]| {
                let (line, _) = words.first()?;
                words.iter().all(|word| word.0 == *line).then_some(*line)
            };
            let Some((line, other)) = line(gone).zip(line(come)) else {
                continue;
            };
            // A whole line is in the place of another where their pages are one for more than
            // that both stand there.
            let is_part = (olds.get(line)).is_some_and(|line| gone.len() < line.keys.len());
            let is_known = |was: &Range<usize>| {
                let page = old.page(was.start);
                page.is_some_and(|page| self.spans[0].0.contains_key(&page))
            };
            for (was, is) in self.places(line, other) {
                if !is_part && !is_known(was) {
                    continue;
                }
                let on = |words: &[(usize, usize)], start: usize| {
                    words.iter().map(|(_, at)| start + at).collect()
                };
                instead.push((on(gone, was.start), on(come, is.start)));
            }
        }
        (kept, instead)
    }

    /// The words of the old document's changed line `line` on each page that it is
    /// on, with those of the new one's line `other` on the first of the pages that
    /// have that page's text.
    fn places(&self, line: usize, other: usize) -> Vec<(&Range<usize>, &Range<usize>)> {
        let [olds, news] = &self.changed;
        let (Some(olds), Some(news)) = (olds.get(line), news.get(other)) else {
            return Vec::new();
        };
        let pairs = olds.places.iter().filter_map(|(page, words)| {
            let (from, to) = self.spans[0].of(*page);
            let next = news.places.partition_point(|(page, _)| *page < from);
            let there = news.places.get(next).filter(|(page, _)| *page <= to);
            there.map(|(_, there)| (words, there))
        });
        pairs.collect()
    }

    /// Where the words `words`, which the document `side` alone has, would
    /// stand in the other: beside the word its line has beside them, and for
    /// a whole line, which stands by no other, where the page itself has it.
    fn place(
        &self,
        side: usize,
        (lines, here, words): (&[Changed], &Reading, &[(usize, usize)]),
        (others, there): (&[Changed], &Reading),
        (all, at): (&Words, usize),
    ) -> Option<ChangeRegion> {
        let (first, last) = (words.first()?, words.last()?);
        let beside = |at: Option<usize>, end: bool| {
            let (line, word) = all.at.get(at?)?;
            there.edge(others.get(*line)?.word(*word)?, end)
        };
        let before = (first.1 > 0).then(|| beside(at.checked_sub(1), true));
        let ends = lines.get(last.0)?.keys.len();
        let after = || (last.1 + 1 < ends).then(|| beside(Some(at), false));
        if let Some(place) = before.flatten().or_else(|| after().flatten()) {
            return Some(place);
        }
        let line = lines.get(first.0)?;
        let start = here.edge(line.word(first.1)?, false)?;
        let (from, to) = self.spans.get(side)?.of(start.page);
        let page = start.page.clamp(from, to).min(there.pages.checked_sub(1)?);
        Some(ChangeRegion { page, ..start })
    }
}

/// The lines two documents have set in two ways, those of the same words and
/// the same two ways together.
#[derive(Default)]
struct Resets(BTreeMap<SetTwoWays, [BTreeSet<usize>; 2]>);

/// The number of a line's words, which of the like lines of its page it is,
/// and the formats of its words in the old document and in the new one.
type SetTwoWays = ((usize, usize), Vec<u32>, Vec<u32>);

impl Resets {
    /// Adds the line of the old document and the one of the new one in `pair`,
    /// each with its number among its document's.
    fn add(&mut self, line: (usize, usize), pair: [(usize, Option<&Line>); 2]) {
        let formats = |line: Option<&Line>| line.map_or_else(Vec::new, |l| l.formats.clone());
        let [old, new] = pair;
        let set = (line, formats(old.1), formats(new.1));
        for (lines, (at, _)) in self.0.entry(set).or_default().iter_mut().zip(pair) {
            lines.insert(at);
        }
    }

    fn lines(self, lines: &[Vec<Line>; 2]) -> Vec<[Changed; 2]> {
        let [olds, news] = lines;
        let sides = self.0.into_values();
        let sides = sides.map(|[old, new]| [Changed::of(olds, &old), Changed::of(news, &new)]);
        sides.collect()
    }
}

/// The changes of format of the words `kept`, which the lines of the two
/// documents share, each by its number in the old lines' words and in the new
/// ones'.
fn formats(
    lexicon: &Lexicon,
    (olds, old, a): (&[Changed], &Reading, &Words),
    (news, new, b): (&[Changed], &Reading, &Words),
    kept: impl Iterator<Item = (usize, usize)>,
) -> Vec<ComparisonChange> {
    let format = |lines: &[Changed], reading: &Reading, words: &Words, at: usize| {
        let (line, at) = words.at.get(at)?;
        let word = lines.get(*line)?.word(*at)?;
        reading.words.get(word).map(|word| word.format)
    };
    let pairs = kept.filter_map(|at| {
        let formats = (format(olds, old, a, at.0)?, format(news, new, b, at.1)?);
        Some((at, formats))
    });
    let resets = lexicon.formats.reset(pairs);
    let words = |words: &Words, numbers: &[usize]| -> Vec<(usize, usize)> {
        numbers
            .iter()
            .filter_map(|at| words.at.get(*at).copied())
            .collect()
    };
    let change = |reset: &Reset| {
        let old = side(olds, old, lexicon, &words(a, &reset.old));
        let new = side(news, new, lexicon, &words(b, &reset.new));
        lexicon.formats.change(reset, old, new)
    };
    resets.iter().map(change).collect()
}

/// The lines' words one after the other.
struct Words {
    keys: Vec<u32>,
    edges: Vec<Edge>,
    /// Which line each is of, and which of its words.
    at: Vec<(usize, usize)>,
}

impl Words {
    fn of(lines: &[Changed], reading: &Reading) -> Words {
        let mut out = Words {
            keys: Vec::new(),
            edges: Vec::new(),
            at: Vec::new(),
        };
        for (number, line) in lines.iter().enumerate() {
            for (at, key) in line.keys.iter().enumerate() {
                let word = line.word(at).and_then(|at| reading.words.get(at));
                let edge = word
                    .filter(|_| at > 0)
                    .map_or(Edge::Block, |word| word.edge);
                out.keys.push(*key);
                out.edges.push(edge);
                out.at.push((number, at));
            }
        }
        out
    }

    fn side(&self) -> Side<'_> {
        Side {
            words: &self.keys,
            edges: &self.edges,
        }
    }
}

/// A change's side: its words as the first page has them, and where every
/// page does.
fn side(
    lines: &[Changed],
    reading: &Reading,
    lexicon: &Lexicon,
    words: &[(usize, usize)],
) -> ChangeSide {
    let first = |(line, at): &(usize, usize)| lines.get(*line)?.word(*at);
    let first: Vec<usize> = words.iter().filter_map(first).collect();
    let mut regions = Vec::new();
    for of_line in words.chunk_by(|a, b| a.0 == b.0) {
        let line = of_line.first().and_then(|(line, _)| lines.get(*line));
        for (_, place) in line.into_iter().flat_map(|line| &line.places) {
            let words: Vec<usize> = of_line.iter().map(|(_, at)| place.start + at).collect();
            regions.extend(reading.regions(&words));
        }
    }
    crate::sort::by_key(&mut regions, |region| region.page);
    ChangeSide {
        text: reading.text(&first, lexicon),
        regions,
        ..ChangeSide::default()
    }
}

fn lines(reading: &Reading) -> Vec<Line> {
    let line = |standing: &super::read::Standing| {
        let words = reading.words.get(standing.words.clone());
        Line {
            page: standing.page,
            words: standing.words.clone(),
            keys: reading.keys(&standing.words),
            formats: words
                .into_iter()
                .flatten()
                .map(|word| word.format)
                .collect(),
        }
    };
    reading.standing.iter().map(line).collect()
}

/// Gives each number that is its page's what a page's number is compared by,
/// and each that says how many pages there are what that is.
///
/// The numerals of the lines that are the same but for their numerals are
/// compared from page to page, each with the one in its place. Where at least
/// half of them, in both documents together, go up by as much as the pages
/// do, that place in the line is where the page's number is; and a numeral
/// there that goes up with another is its page's, or, in a document with one
/// such line, one that is as far past its page as those of the other are. The
/// number of pages is a numeral after it, of the document's pages or of the
/// last page numbered so.
fn state_numbers(lines: &mut [Vec<Line>; 2], readings: [&Reading; 2], lexicon: &Lexicon) {
    let mut forms: BTreeMap<Vec<u32>, usize> = BTreeMap::new();
    let mut numbers: Vec<Number> = Vec::new();
    for (side, (lines, reading)) in lines.iter().zip(readings).enumerate() {
        for (number, line) in lines.iter().enumerate() {
            let words = reading.words.get(line.words.clone()).unwrap_or_default();
            let from = numbers.len();
            let mut form = line.keys.clone();
            for ((at, word), slot) in words.iter().enumerate().zip(&mut form) {
                let text = lexicon.text(word.text);
                let Some(value) = numeral(text) else {
                    continue;
                };
                let kind = match text.chars().find(|c| c.is_alphanumeric()) {
                    Some(c) if c.is_lowercase() => 1,
                    Some(c) if c.is_uppercase() => 2,
                    _ => 0,
                };
                *slot = PAGE_NUMBER + kind;
                numbers.push(Number {
                    form: 0,
                    at,
                    side,
                    page: line.page,
                    line: number,
                    value,
                    kind,
                });
            }
            let found = numbers.get_mut(from..).unwrap_or_default();
            if !found.is_empty() {
                let next = forms.len();
                let form = *forms.entry(form).or_insert(next);
                found.iter_mut().for_each(|number| number.form = form);
            }
        }
    }
    crate::sort::by_key(&mut numbers, |n| (n.form, n.at, n.side, n.page, n.line));

    // Where in each line its page's number is, and the last number of each
    // form.
    let mut own: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut last: BTreeMap<(usize, usize), i64> = BTreeMap::new();
    let mut rest: Vec<&Number> = Vec::new();
    for same in numbers.chunk_by(|a, b| (a.form, a.at) == (b.form, b.at)) {
        let mut past = BTreeSet::new();
        let (mut with, mut against) = (0usize, 0usize);
        for pair in same.windows(2) {
            let [a, b] = pair else {
                continue;
            };
            if a.side != b.side || a.page == b.page {
                continue;
            }
            if a.past() == b.past() {
                with += 1;
                past.insert(a.past());
            } else {
                against += 1;
            }
        }
        for number in same {
            if with < against || !past.contains(&number.past()) {
                rest.push(number);
                continue;
            }
            own.entry((number.side, number.line)).or_insert(number.at);
            let last = last
                .entry((number.side, number.form))
                .or_insert(number.value);
            *last = number.value.max(*last);
            let key = PAGE_NUMBER + number.kind;
            state(lines, number, key);
        }
    }
    for number in rest {
        let after = own
            .get(&(number.side, number.line))
            .is_some_and(|at| *at < number.at);
        let pages = readings
            .get(number.side)
            .map(|reading| i64::from(reading.pages));
        let last = last.get(&(number.side, number.form)).copied();
        if after && (Some(number.value) == pages || Some(number.value) == last) {
            state(lines, number, PAGE_COUNT + number.kind);
        }
    }
}

/// Has `number` compared by `key`.
fn state(lines: &mut [Vec<Line>; 2], number: &Number, key: u32) {
    let line = lines
        .get_mut(number.side)
        .and_then(|lines| lines.get_mut(number.line));
    if let Some(slot) = line.and_then(|line| line.keys.get_mut(number.at)) {
        *slot = key;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;
    use tinker_pdf_cos::build::DocumentBuilder;

    /// A document with a foot on each page, the lines of each its own.
    fn feet(pages: &[&[&str]]) -> Document {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        for lines in pages {
            builder.add_page(612.0, 792.0, |page| {
                for (row, line) in lines.iter().enumerate() {
                    page.raw(b"/Artifact BMC\n");
                    page.text(b"F1", 9.0, 72.0, 60.0 - 20.0 * row as f64, line);
                    page.raw(b"EMC\n");
                }
            });
        }
        let bytes = builder.finish();
        crate::subset::tests_support::written_support::authored("feet to compare", &bytes)
    }

    /// Each foot as it is compared: `#` for a number that is its page's and
    /// `@` for one that is how many there are.
    fn compared_as(old: &Document, new: &Document) -> [Vec<String>; 2] {
        let (lexicon, old, new) = super::super::read::both(old, new);
        let mut all = [lines(&old), lines(&new)];
        state_numbers(&mut all, [&old, &new], &lexicon);
        let readings = [&old, &new];
        let mut out = [Vec::new(), Vec::new()];
        for (side, lines) in all.iter().enumerate() {
            for line in lines {
                let words = line.words.clone().zip(&line.keys);
                let words: Vec<String> = words
                    .map(|(at, key)| match *key {
                        key if key >= PAGE_NUMBER => "#".repeat((key - PAGE_NUMBER + 1) as usize),
                        key if key >= PAGE_COUNT => "@".repeat((key - PAGE_COUNT + 1) as usize),
                        _ => lexicon.text(readings[side].words[at].text).to_owned(),
                    })
                    .collect();
                out[side].push(words.join(" "));
            }
        }
        out
    }

    /// A number that goes up with the pages is its page's, in digits or in
    /// small or capital roman numerals, from whatever number the first page
    /// has, and the number of pages after it is one; a number that stays or
    /// goes its own way is itself.
    #[test]
    fn a_number_that_goes_up_with_the_pages_is_theirs() {
        let numbered = feet(&[
            &["Page 1 of 3", "Volume 3", "iv"],
            &["Page 2 of 3", "Volume 3", "v"],
            &["Page 3 of 3", "Volume 3", "vi"],
        ]);
        let one = ["Page # of @", "Volume 3", "##"];
        assert_eq!(
            compared_as(&numbered, &numbered)[0],
            [one, one, one].concat()
        );

        // One page of its own: numbered as the other document's are, or not.
        let alone = |foot: &[&str]| compared_as(&feet(&[foot]), &numbered)[0].clone();
        assert_eq!(alone(&["Page 1 of 1", "iv"]), ["Page # of @", "##"]);
        assert_eq!(alone(&["Page 7 of 9", "ix"]), ["Page 7 of 9", "ix"]);

        // Sections: some pages in a row have a number one higher than the
        // page before, and no more than some.
        let sections = feet(&[
            &["Section 1"],
            &["Section 1"],
            &["Section 1"],
            &["Section 2"],
            &["Section 2"],
        ]);
        assert_eq!(
            compared_as(&sections, &sections)[0],
            [
                "Section 1",
                "Section 1",
                "Section 1",
                "Section 2",
                "Section 2"
            ]
        );

        // A page whose number is not its own among pages whose are.
        let misnumbered = feet(&[&["4"], &["5"], &["9"], &["7"], &["8"]]);
        assert_eq!(
            compared_as(&misnumbered, &misnumbered)[1],
            ["#", "#", "9", "#", "#"]
        );
    }

    /// A page's text is on the pages its words are on, and a page that shares
    /// none stands between those before it and after it that do.
    #[test]
    fn a_page_that_shares_no_word_stands_between_its_neighbours() {
        let mut spans = Spans::default();
        assert_eq!(spans.of(4), (0, u32::MAX));
        spans.add(2, 3);
        spans.add(2, 5);
        spans.add(2, 4);
        spans.add(6, 6);
        assert_eq!(spans.of(2), (3, 5));
        assert_eq!(spans.of(0), (0, 3));
        assert_eq!(spans.of(4), (5, 6));
        assert_eq!(spans.of(9), (6, u32::MAX));
        // Pages the other document has the other way round.
        spans.add(8, 1);
        assert_eq!(spans.of(7), (1, 6));
    }
}
