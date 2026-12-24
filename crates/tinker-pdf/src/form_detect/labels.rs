//! The text that says what a place is for (`docs/design/form-detection.md`, "Labels").
//!
//! What stands next to a place or to a phrase, with nothing between the two, is asked for all
//! of them at once. A box in a grid is named by the texts of the grid that it was found by.
//! Then the squares of each row are named together, each other place by a text close before it,
//! and what is left by what is over it, under it or further off, in the order the design has
//! them in.

use std::collections::VecDeque;

use tinker_pdf_content::words::sentence_boundaries;

use super::boxes::{height, width, OVER_BOX};
use super::ink::middle;
use super::lines::{AFTER, CAPTION, ON_LINE, OVER_LINE, PAST, TOGETHER};
use super::net::Part;
use super::sweep::{nearest, Rect, Way};
use super::text::Phrase;
use super::{Kind, Sheet, Spot, LINES};

/// How far before a place a text may be and name it whatever is over it, in ems.
pub(super) const CLOSE: f64 = 2.0;

/// How far after a square to tick its text may be, in ems.
const AFTER_SQUARE: f64 = 3.0;

/// How far before a place another may be and the two be parts of one answer, in ems, with
/// room for a sign between them.
const PARTS: f64 = 3.0;

/// How much further over the first line of a run than over the others a text may stand and
/// be of the run, in ems.
const IN_STEP: f64 = 0.5;

/// How far out of line two lines of one text may be, in ems.
const IN_LINE: f64 = 0.3;

/// The most white between two lines of one text, in ems.
const LEADING: f64 = 0.4;

/// How much two sizes of one text may differ, as a share of them.
const SIZE: f64 = 0.1;

/// The width of the space between two words, in ems.
const SPACE: f64 = 0.25;

/// The most characters of a label: a longer text is cut at a word, since it may be said of
/// any number of places.
const LONGEST: usize = 256;

/// What stands next to a place or to a phrase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// A phrase that can name a place.
    Phrase(usize),
    /// A box with a line of text that can, and nothing else, in it.
    Cell(usize),
    /// A place.
    Spot(usize),
    /// Anything else that is drawn.
    Other,
}

/// What was found next to something.
#[derive(Clone, Copy, Debug)]
struct Found {
    next: Next,
    /// How far off it is.
    gap: f64,
    rect: Rect,
}

/// What is on a page that names a place or stands between two others.
#[derive(Clone, Debug, Default)]
struct Things {
    rects: Vec<Rect>,
    of: Vec<Next>,
}

impl Things {
    fn push(&mut self, rect: Rect, next: Next) {
        self.rects.push(rect);
        self.of.push(next);
    }

    /// The nearest that way from each of `askers`, no more than `into` within it. Of two that
    /// are as near it is the one that is read later, and a place rather than the box it is.
    fn nearest(&self, way: Way, askers: &[Rect], into: f64) -> Vec<Option<Found>> {
        let found = nearest(way, &self.rects, askers, into).into_iter();
        let found = found.zip(askers).map(|(at, asker)| {
            let (next, rect) = (*self.of.get(at?)?, *self.rects.get(at?)?);
            let gap = way.gap(*asker, rect);
            Some(Found { next, gap, rect })
        });
        found.collect()
    }
}

/// What stands next to each of a list of places or phrases.
#[derive(Clone, Debug, Default)]
struct Beside {
    before: Vec<Option<Found>>,
    after: Vec<Option<Found>>,
    over: Vec<Option<Found>>,
    under: Vec<Option<Found>>,
}

/// A text that names a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Text {
    /// A phrase, with the lines of the page it goes on over.
    Phrase(usize),
    /// What is in a box.
    Cell(usize),
}

/// What names a place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Named {
    #[default]
    Nothing,
    /// These texts, one after the other.
    Texts(Vec<Text>),
    /// What names this other place, which it goes on from.
    As(usize),
}

/// A phrase over a place or under it, and how far off it is.
type Stacked = (usize, f64);

/// What a list has for `at`, where it has anything.
fn of<T: Copy>(list: &[Option<T>], at: usize) -> Option<T> {
    list.get(at).copied().flatten()
}

/// What each chain begins with that `nexts` links, and what follows that in it: `nexts` says
/// what comes after each, and nothing comes after two.
fn chains(nexts: &[Option<usize>]) -> Vec<Vec<usize>> {
    let mut first = vec![true; nexts.len()];
    for to in nexts.iter().flatten() {
        if let Some(first) = first.get_mut(*to) {
            *first = false;
        }
    }
    let starts = (0..nexts.len()).filter(|at| first.get(*at) == Some(&true));
    let chain = |start| std::iter::successors(Some(start), |at| of(nexts, *at)).collect();
    starts.map(chain).collect()
}

/// The places of a page while they are named.
struct Naming<'a> {
    sheet: &'a Sheet,
    spots: &'a [Spot],
    places: Beside,
    phrases: Beside,
    named: Vec<Named>,
    /// Whether each phrase names a place on its own line.
    in_line: Vec<bool>,
}

impl Sheet {
    /// What the page says that each of `spots` is for, or `None` for one that nothing names.
    pub(super) fn labels(&self, spots: &[Spot]) -> Vec<Option<String>> {
        let (places, phrases) = self.neighbours(spots);
        let mut naming = Naming {
            sheet: self,
            spots,
            places,
            phrases,
            named: vec![Named::Nothing; spots.len()],
            in_line: vec![false; self.text.phrases.len()],
        };
        for (at, spot) in spots.iter().enumerate() {
            let cells = spot.named.iter().filter(|at| self.cell_names(**at));
            naming.name(at, cells.map(|at| Text::Cell(*at)).collect());
        }
        naming.name_squares();
        naming.name_by_what_is_close();
        naming.name_the_rest();
        naming.said()
    }

    /// Whether what is printed in a box can name a place.
    fn cell_names(&self, at: usize) -> bool {
        let phrases = self.holds.get(at).map(|holds| holds.phrases.iter());
        let mut phrases = phrases.into_iter().flatten();
        phrases.any(|at| self.text.phrases.get(*at).is_some_and(Phrase::names))
    }

    /// What stands next to each of `spots`, and to each phrase.
    fn neighbours(&self, spots: &[Spot]) -> (Beside, Beside) {
        let em = self.em;
        // What stands between two things whichever way is looked: the boxes, and the upright
        // lines that are no part of one.
        let mut around = Things::default();
        for (at, cell) in self.cells.iter().enumerate() {
            let line = height(cell.rect) < LINES * em;
            let says = line && self.holds_text(at) && self.cell_names(at);
            around.push(cell.rect, if says { Next::Cell(at) } else { Next::Other });
        }
        for (l, part) in self.ink.upright.iter().zip(&self.upright) {
            if *part == Part::Free {
                around.push((l.lo, l.from, l.hi, l.to), Next::Other);
            }
        }
        let mut along = around.clone();
        // The flat lines, but for the sides of boxes, and those that characters draw. On a line
        // of text, one is as high as the places it may be drawn at beside a text.
        let level = |r: Rect| (r.0, r.1 - 0.3 * em, r.2, r.3 + 0.3 * em);
        let flat = self.ink.flat.iter().zip(&self.flat);
        let flat = flat
            .filter(|(_, part)| **part != Part::Side)
            .map(|(l, _)| l);
        let written = self.glyphs.lines.iter().map(|written| &written.line);
        for l in flat.chain(written) {
            let rect = (l.from, l.lo, l.to, l.hi);
            around.push(rect, Next::Other);
            along.push(level(rect), Next::Other);
        }
        // And beside such a line a text is as high as those places are.
        let mut on_line = along.clone();
        for (at, phrase) in self.text.phrases.iter().enumerate() {
            if phrase.names() {
                let r = phrase.rect;
                around.push(r, Next::Phrase(at));
                along.push(r, Next::Phrase(at));
                on_line.push((r.0, r.1 - em / 3.0, r.2, middle(r).1), Next::Phrase(at));
            }
        }
        for (at, spot) in spots.iter().enumerate() {
            around.push(spot.drawn, Next::Spot(at));
            let rect = if spot.line {
                level(spot.drawn)
            } else {
                spot.drawn
            };
            along.push(rect, Next::Spot(at));
            on_line.push(rect, Next::Spot(at));
        }

        let into = 0.2 * em;
        let drawn: Vec<Rect> = spots.iter().map(|spot| spot.drawn).collect();
        let lines = drawn.iter().map(|r| {
            let (_, y) = middle(*r);
            (r.0, y - 0.05 * em, r.2, y + 0.05 * em)
        });
        let lines: Vec<Rect> = lines.collect();
        let either = |boxes: Vec<Option<Found>>, lines: Vec<Option<Found>>| {
            let found = boxes.into_iter().zip(lines).zip(spots);
            let found = found.map(|((of_box, line), spot)| if spot.line { line } else { of_box });
            found.collect()
        };
        let beside = |way: Way| {
            either(
                along.nearest(way, &drawn, into),
                on_line.nearest(way, &lines, 0.3 * em),
            )
        };
        let places = Beside {
            before: beside(Way::Before),
            after: beside(Way::After),
            // Over itself a line would be, were it looked for within it.
            over: either(
                around.nearest(Way::Over, &drawn, into),
                around.nearest(Way::Over, &lines, 0.0),
            ),
            under: Vec::new(),
        };
        let texts: Vec<Rect> = self.text.phrases.iter().map(|phrase| phrase.rect).collect();
        let phrases = Beside {
            before: along.nearest(Way::Before, &texts, into),
            after: along.nearest(Way::After, &texts, into),
            over: around.nearest(Way::Over, &texts, into),
            under: around.nearest(Way::Under, &texts, into),
        };
        (places, phrases)
    }
}

impl Naming<'_> {
    fn phrase(&self, at: usize) -> Option<&Phrase> {
        self.sheet.text.phrases.get(at)
    }

    fn kind(&self, at: usize) -> Option<Kind> {
        self.spots.get(at).map(|spot| spot.kind)
    }

    fn unnamed(&self, at: usize) -> bool {
        self.named.get(at) == Some(&Named::Nothing)
    }

    /// Names the place at `at` by `texts`, where there are any.
    fn name(&mut self, at: usize, texts: Vec<Text>) {
        if let (Some(named), false) = (self.named.get_mut(at), texts.is_empty()) {
            *named = Named::Texts(texts);
        }
    }

    /// The text `found` is, no further off than `most` ems.
    fn text(&self, found: Option<Found>, most: f64) -> Option<Text> {
        let found = found.filter(|found| found.gap <= most * self.sheet.em)?;
        match found.next {
            Next::Phrase(at) => Some(Text::Phrase(at)),
            Next::Cell(at) => Some(Text::Cell(at)),
            _ => None,
        }
    }

    /// Names the squares that no grid names: each by the phrase after it, or, where its row
    /// begins with a phrase and ends with a square, by the one before it, with the head over
    /// it where several follow that; and by the head alone where it has no phrase on its row.
    fn name_squares(&mut self) {
        let count = self.spots.len();
        let squares: Vec<bool> = (0..count)
            .map(|at| self.kind(at) == Some(Kind::Square) && self.unnamed(at))
            .collect();
        let square = |at: usize| squares.get(at) == Some(&true);
        let heads = self.heads(&square);

        // Squares, and after them phrases, are linked where nothing stands between the two and
        // neither is nearer to another. A phrase after a phrase begins another row.
        let node = |next: Next| match next {
            Next::Spot(at) if square(at) => Some(at),
            Next::Phrase(at) => Some(count + at),
            _ => None,
        };
        let beside = |of_places: &[Option<Found>], of_phrases: &[Option<Found>], at: usize| match at
            .checked_sub(count)
        {
            Some(phrase) => of(of_phrases, phrase),
            None => of(of_places, at).filter(|_| square(at)),
        };
        let link = |at: usize| {
            let after = beside(&self.places.after, &self.phrases.after, at)?;
            let to = node(after.next)?;
            let before = beside(&self.places.before, &self.phrases.before, to)?;
            let most = match (at < count, to < count) {
                (true, false) => AFTER_SQUARE,
                (_, true) => ON_LINE,
                (false, false) => return None,
            };
            (node(before.next) == Some(at) && after.gap <= most * self.sheet.em).then_some(to)
        };
        let links: Vec<Option<usize>> = (0..count + self.phrases.after.len()).map(link).collect();

        let mut found: Vec<(usize, Vec<Text>)> = Vec::new();
        for row in chains(&links) {
            let phrase = |at: Option<&usize>| Some(Text::Phrase(at?.checked_sub(count)?));
            let is_square = |at: Option<&usize>| at.is_some_and(|at| *at < count);
            let lead = phrase(row.first());
            let answers = lead.is_none() || phrase(row.last()).is_some();
            for (n, at) in row.iter().enumerate().filter(|(_, at)| square(**at)) {
                let head = of(&heads, *at);
                let texts: Vec<Text> = if answers {
                    match phrase(row.get(n + 1)) {
                        Some(answer) => lead.into_iter().chain([answer]).collect(),
                        None => head.into_iter().collect(),
                    }
                } else {
                    let before = row.get(..n).unwrap_or_default().iter();
                    let before = phrase(before.rev().find(|at| **at >= count));
                    let several = is_square(row.get(n + 1))
                        || n.checked_sub(1).is_some_and(|n| is_square(row.get(n)));
                    before.into_iter().chain(head.filter(|_| several)).collect()
                };
                found.push((*at, texts));
            }
        }
        for (at, texts) in found {
            self.in_line(&texts);
            self.name(at, texts);
        }
    }

    /// Notes that `texts` name a place on their own line.
    fn in_line(&mut self, texts: &[Text]) {
        for text in texts {
            if let Text::Phrase(at) = text {
                if let Some(slot) = self.in_line.get_mut(*at) {
                    *slot = true;
                }
            }
        }
    }

    /// The phrase that heads the column of each square: the one over it, or over the square
    /// that is over it.
    fn heads(&self, square: &impl Fn(usize) -> bool) -> Vec<Option<Text>> {
        let em = self.sheet.em;
        let rect = |at: usize| {
            self.spots
                .get(at)
                .map_or((0.0, 0.0, 0.0, 0.0), |spot| spot.drawn)
        };
        let mut order: Vec<usize> = (0..self.spots.len()).filter(|at| square(*at)).collect();
        crate::sort::by(&mut order, |a, b| rect(*b).3.total_cmp(&rect(*a).3));
        let mut out = vec![None; self.spots.len()];
        for at in order {
            let Some(over) = of(&self.places.over, at) else {
                continue;
            };
            let ((x, _), r) = (middle(rect(at)), over.rect);
            let head = match over.next {
                Next::Phrase(phrase)
                    if over.gap <= OVER_BOX * em && r.0 - em / 2.0 <= x && x <= r.2 + em / 2.0 =>
                {
                    Some(Text::Phrase(phrase))
                }
                Next::Spot(other)
                    if square(other)
                        && over.gap <= OVER_LINE * em
                        && (middle(r).0 - x).abs() <= em / 2.0 =>
                {
                    of(&out, other)
                }
                _ => None,
            };
            if let Some(slot) = out.get_mut(at) {
                *slot = head;
            }
        }
        out
    }

    /// Names each other place by a text close before it.
    fn name_by_what_is_close(&mut self) {
        for at in 0..self.spots.len() {
            if self.kind(at) == Some(Kind::Square) || !self.unnamed(at) {
                continue;
            }
            let text = self.text(of(&self.places.before, at), CLOSE);
            let texts: Vec<Text> = text.into_iter().collect();
            self.in_line(&texts);
            self.name(at, texts);
        }
    }

    /// Names what is left: by the text over a place, or under a line, by one further before
    /// it, by the place it is a part of an answer with, by the unit after it, or by the place
    /// that it goes on from.
    fn name_the_rest(&mut self) {
        let em = self.sheet.em;
        let stacked = self.over_or_under();
        for (at, spot) in self
            .spots
            .iter()
            .enumerate()
            .filter(|(at, _)| self.named.get(*at) == Some(&Named::Nothing))
            .collect::<Vec<_>>()
        {
            let (before, after, over) = (
                of(&self.places.before, at),
                of(&self.places.after, at),
                of(&self.places.over, at),
            );
            let heads = |found: &Found| !spot.line && self.aligned(spot.drawn, found.rect);
            let text = of(&stacked, at).map(Text::Phrase);
            let text = text.or_else(|| self.text(over.filter(heads), OVER_BOX));
            let text = text.or_else(|| self.text(before, ON_LINE));
            if let Some(text) = text {
                self.name(at, vec![text]);
                continue;
            }
            // A square and a place to write in are no parts of one answer.
            if spot.kind == Kind::Square {
                continue;
            }
            let place = |found: Option<Found>, most: f64| {
                let found = found.filter(|found| found.gap <= most * em)?;
                match found.next {
                    Next::Spot(other) if self.kind(other) != Some(Kind::Square) => Some(other),
                    _ => None,
                }
            };
            let begins = |found: &Found| (found.rect.0 - spot.drawn.0).abs() <= PAST * em;
            let apart = if spot.line { TOGETHER.1 } else { OVER_BOX };
            let unit = self.text(after, AFTER);
            let named = match (place(before, PARTS), unit) {
                (Some(other), _) => Named::As(other),
                (None, Some(unit)) => Named::Texts(vec![unit]),
                (None, None) => {
                    let other = place(over.filter(begins), apart).or(place(before, ON_LINE));
                    other.map_or(Named::Nothing, Named::As)
                }
            };
            if let Some(slot) = self.named.get_mut(at) {
                *slot = named;
            }
        }
    }

    /// Whether a text over a place or under it stands where one that names it does: it begins
    /// with it, is no wider, or stands in the middle of it.
    fn aligned(&self, place: Rect, text: Rect) -> bool {
        let em = self.sheet.em;
        let past = PAST * em;
        (text.0 - place.0).abs() <= past
            || (place.0 - past <= text.0 && text.2 <= place.2 + past)
            || (middle(text).0 - middle(place).0).abs() <= em / 2.0
    }

    /// The phrases that have a place right under them, or right over them, as `beside` says of
    /// each: for each place its phrases and how far off they are.
    fn stacked(&self, beside: &[Option<Found>]) -> Vec<Vec<Stacked>> {
        let mut out: Vec<Vec<Stacked>> = vec![Vec::new(); self.spots.len()];
        for (at, found) in beside.iter().enumerate() {
            let names = self.phrase(at).is_some_and(Phrase::names);
            if let (true, Some(found)) = (names, found) {
                if let Next::Spot(spot) = found.next {
                    out.get_mut(spot)
                        .into_iter()
                        .for_each(|out| out.push((at, found.gap)));
                }
            }
        }
        out
    }

    /// Which of `texts` can say what the place at `at` is for, all of them over it or all
    /// under it: the one that begins with it, or, of those that name nothing on their own
    /// line, the only one.
    fn only(&self, at: usize, texts: &[Stacked], most: f64) -> Option<Stacked> {
        let em = self.sheet.em;
        let place = self.spots.get(at)?.drawn;
        let near = texts.iter().filter(|(_, gap)| *gap <= most * em);
        let near = near.filter_map(|text| Some((*text, self.phrase(text.0)?.rect)));
        let near: Vec<(Stacked, Rect)> = near.collect();
        let begins = |(_, r): &&(Stacked, Rect)| (r.0 - place.0).abs() <= PAST * em;
        if let Some((text, _)) = near.iter().find(begins) {
            return Some(*text);
        }
        let in_line = |text: &Stacked| self.in_line.get(text.0) == Some(&true);
        let mut others = near.iter().filter(|(text, _)| !in_line(text));
        let (text, rect) = others.next()?;
        (others.next().is_none() && self.aligned(place, *rect)).then_some(*text)
    }

    /// For each place the phrase over it, or, for a line, the one under it where that says
    /// what it is for.
    ///
    /// Which of the two says it is asked of all the lines together that take turns with texts
    /// down the page: the texts are their captions where each stands close under its line, or
    /// where the last line has one under it and the first none over it as far off as the
    /// others have, and what is asked for over them otherwise.
    fn over_or_under(&self) -> Vec<Option<usize>> {
        let em = self.sheet.em;
        let count = self.spots.len();
        let line = |at: usize| self.spots.get(at).is_some_and(|spot| spot.line);
        let over = self.stacked(&self.phrases.under);
        let over = over.iter().enumerate().map(|(at, texts)| {
            let most = if line(at) { OVER_LINE } else { OVER_BOX };
            self.only(at, texts, most)
        });
        let over: Vec<Option<Stacked>> = over.collect();
        // A text that names what is on its own line is no caption.
        let under = self.stacked(&self.phrases.over);
        let under = under.into_iter().enumerate().map(|(at, mut texts)| {
            texts.retain(|(text, _)| self.in_line.get(*text) == Some(&false));
            self.only(at, &texts, OVER_LINE).filter(|_| line(at))
        });
        let under: Vec<Option<Stacked>> = under.collect();

        let mut below: Vec<Option<usize>> = vec![None; self.phrases.under.len()];
        for (at, text) in over.iter().enumerate() {
            if let Some(slot) = text.and_then(|(text, _)| below.get_mut(text)) {
                *slot = Some(at);
            }
        }
        let from = |at: usize| self.spots.get(at).map_or(f64::NAN, |spot| spot.drawn.0);
        let next = |at: usize| {
            let next = of(&below, of(&under, at)?.0)?;
            ((from(at) - from(next)).abs() <= PAST * em).then_some(next)
        };
        let nexts: Vec<Option<usize>> = (0..count).map(next).collect();
        let mut out = vec![None; count];
        for run in chains(&nexts) {
            let first = run.first().and_then(|at| of(&over, *at));
            let last = run.last().and_then(|at| of(&under, *at));
            let several = run.len() > 1;
            let captions = match (first, last) {
                (_, None) => false,
                (None, Some((_, gap))) => several || gap <= CAPTION * em,
                (Some((text, gap)), Some(_)) => {
                    let asks = |phrase: &Phrase| phrase.colon() || phrase.question();
                    let close =
                        |at: &usize| of(&under, *at).is_some_and(|(_, gap)| gap <= CAPTION * em);
                    let mut others = run.iter().skip(1).filter_map(|at| of(&over, *at));
                    let in_step = others.any(|(_, other)| (gap - other).abs() <= IN_STEP * em);
                    !self.phrase(text).is_some_and(asks)
                        && (run.iter().all(close) || (several && !in_step))
                }
            };
            let texts = if captions { &under } else { &over };
            for at in run {
                if let Some(slot) = out.get_mut(at) {
                    *slot = of(texts, at).map(|(text, _)| text);
                }
            }
        }
        out
    }

    /// The label of each place, now that all are named.
    fn said(&self) -> Vec<Option<String>> {
        // A phrase that names a place by itself is no line of another's text.
        let mut taken = vec![false; self.sheet.text.phrases.len()];
        for named in &self.named {
            let Named::Texts(texts) = named else { continue };
            for text in texts {
                if let Text::Phrase(at) = text {
                    taken
                        .get_mut(*at)
                        .into_iter()
                        .for_each(|taken| *taken = true);
                }
            }
        }
        let mut of_phrases: Vec<Option<String>> = vec![None; taken.len()];
        let mut of_cells: Vec<Option<String>> = vec![None; self.sheet.cells.len()];
        let mut labels = Vec::with_capacity(self.named.len());
        for at in followed(&self.named) {
            let texts = match self.named.get(at) {
                Some(Named::Texts(texts)) => texts.as_slice(),
                _ => &[],
            };
            let mut label = String::new();
            for text in texts {
                let slot = match text {
                    Text::Phrase(at) => of_phrases.get_mut(*at),
                    Text::Cell(at) => of_cells.get_mut(*at),
                };
                let Some(slot) = slot else { continue };
                let says = slot.get_or_insert_with(|| {
                    let says = match text {
                        Text::Phrase(at) => self.whole(*at, &taken),
                        Text::Cell(at) => self.in_cell(*at),
                    };
                    cut(without_colon(&says)).to_owned()
                });
                if !label.is_empty() && !says.is_empty() {
                    label.push(' ');
                }
                label.push_str(says);
            }
            let label = cut(&label);
            labels.push((!label.is_empty()).then(|| label.to_owned()));
        }
        labels
    }

    /// What is printed in a box, its lines read together.
    fn in_cell(&self, at: usize) -> String {
        let phrases = self.sheet.holds.get(at).map(|holds| holds.phrases.iter());
        let phrases = phrases.into_iter().flatten();
        together(phrases.filter_map(|at| self.phrase(*at)))
    }

    /// What the phrase at `at` says with the lines over and under it that it is one text with,
    /// none of them `taken`.
    fn whole(&self, at: usize, taken: &[bool]) -> String {
        let long = |at: usize| {
            self.phrase(at)
                .map_or(0, |phrase| phrase.text.chars().count())
        };
        let next = |of_phrase: &[Option<Found>], at: usize| match of(of_phrase, at)?.next {
            Next::Phrase(next) => Some(next),
            _ => None,
        };
        let mut left = LONGEST.saturating_sub(long(at));
        let mut lines = VecDeque::from([at]);
        for up in [true, false] {
            let mut end = at;
            loop {
                let to = next(
                    if up {
                        &self.phrases.over
                    } else {
                        &self.phrases.under
                    },
                    end,
                );
                let Some(to) = to.filter(|to| taken.get(*to) == Some(&false)) else {
                    break;
                };
                let (over, under) = if up { (to, end) } else { (end, to) };
                let one = matches!((self.phrase(over), self.phrase(under)), (Some(a), Some(b))
                    if goes_on(a, b));
                // Neither of the two is as near to another.
                let mutual = next(&self.phrases.under, over) == Some(under)
                    && next(&self.phrases.over, under) == Some(over);
                let more = long(to);
                if !(one && mutual) || more > left {
                    break;
                }
                left -= more;
                if up {
                    lines.push_front(to);
                } else {
                    lines.push_back(to);
                }
                end = to;
            }
        }
        together(lines.iter().filter_map(|at| self.phrase(*at)))
    }
}

/// Whether the text of the phrase `over` goes on in `under`, the line below it: that is in the
/// same box, close under it, in its size, and in line with it at either end or in the middle;
/// and `over` did not end by itself, with room left for the first word of `under`, with a colon
/// or with its sentence.
fn goes_on(over: &Phrase, under: &Phrase) -> bool {
    let size = over.size.max(under.size);
    let (a, b) = (over.rect, under.rect);
    let near = |a: f64, b: f64| (a - b).abs() <= IN_LINE * size;
    let room = width(b) - width(a);
    let is_one = over.cell == under.cell
        && !over.colon()
        && (near(a.0, b.0) || near(a.2, b.2) || near(middle(a).0, middle(b).0))
        && (over.size - under.size).abs() <= SIZE * size
        && a.1 - b.3 <= LEADING * size
        && under.first + SPACE * size > room;
    is_one && {
        let text = format!("{} {}", over.text, under.text);
        !sentence_boundaries(&text).contains(&(over.text.len() + 1))
    }
}

/// For each place the one whose own texts name it, which it goes on from, through however many
/// others.
fn followed(named: &[Named]) -> Vec<usize> {
    let mut out: Vec<Option<usize>> = vec![None; named.len()];
    let mut passed = vec![false; named.len()];
    for at in 0..named.len() {
        let mut way = Vec::new();
        let mut to = at;
        let end = loop {
            if let Some(end) = of(&out, to) {
                break end;
            }
            // Two that lie over each other's corners could each go on from the other.
            match passed.get_mut(to) {
                Some(passed) if !*passed => *passed = true,
                _ => break to,
            }
            way.push(to);
            match named.get(to) {
                Some(Named::As(next)) => to = *next,
                _ => break to,
            }
        };
        for at in way {
            if let Some(slot) = out.get_mut(at) {
                *slot = Some(end);
            }
        }
    }
    let out = out.into_iter().enumerate();
    out.map(|(at, end)| end.unwrap_or(at)).collect()
}

/// The texts of `phrases` as the lines of one, without the hyphens that a break put in it.
fn together<'a>(phrases: impl Iterator<Item = &'a Phrase>) -> String {
    let lines: Vec<String> = phrases.map(|phrase| phrase.text.clone()).collect();
    let mut text = crate::page_objects::together(&lines);
    text.retain(|c| c != '\u{AD}');
    text
}

/// `text` without the colon that asks for what comes after it.
fn without_colon(text: &str) -> &str {
    let text = text.trim();
    let text = text.strip_suffix([':', '\u{FF1A}']).unwrap_or(text);
    text.trim_end()
}

/// `label` cut at a word where it is longer than one is.
fn cut(label: &str) -> &str {
    let Some((end, next)) = label.char_indices().nth(LONGEST) else {
        return label;
    };
    let head = label.get(..end).unwrap_or(label);
    let word = head
        .rfind(char::is_whitespace)
        .filter(|_| !next.is_whitespace());
    word.and_then(|at| head.get(..at))
        .unwrap_or(head)
        .trim_end()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A place that goes on from another has that one's label, through however many others,
    /// and two that would each go on from the other have none to take.
    #[test]
    fn a_place_is_followed_to_the_one_that_is_named() {
        let named = [
            Named::As(2),
            Named::Texts(vec![Text::Phrase(7)]),
            Named::As(1),
            Named::Nothing,
            Named::As(3),
            Named::As(6),
            Named::As(5),
        ];
        let ends = followed(&named);
        assert_eq!(ends.get(..5), Some(&[1, 1, 1, 3, 3][..]));
        for at in ends.iter().skip(5) {
            assert!(matches!(named.get(*at), Some(Named::As(_))), "{ends:?}");
        }
    }

    #[test]
    fn a_label_is_cut_at_a_word() {
        let word = |n: usize| "\u{E9}".repeat(n);
        for (label, kept) in [
            (word(LONGEST), word(LONGEST)),
            (word(LONGEST + 1), word(LONGEST)),
            (format!("{} b", word(LONGEST)), word(LONGEST)),
            (format!("a b {}", word(LONGEST)), "a b".to_owned()),
        ] {
            assert_eq!(cut(&label), kept);
        }
        assert_eq!(without_colon(" Name : "), "Name");
        assert_eq!(
            without_colon("\u{6C0F}\u{540D}\u{FF1A}"),
            "\u{6C0F}\u{540D}"
        );
        assert_eq!(without_colon("Ratio 1:2"), "Ratio 1:2");
    }

    /// The lines of one label are read as one, and two texts one over the other as two.
    #[test]
    fn a_label_goes_on_where_its_line_was_full() {
        // As wide as half an em a character, from 0 on, `pitch` ems under each other.
        let phrase = |text: &str, x: f64, y: f64| Phrase {
            rect: (x, y, x + 5.0 * text.chars().count() as f64, y + 10.0),
            size: 10.0,
            text: text.to_owned(),
            first: 5.0 * text.split(' ').next().unwrap_or_default().len() as f64,
            cell: None,
        };
        let on = |over: &str, under: &str, x: f64, pitch: f64| {
            goes_on(&phrase(over, 0.0, 0.0), &phrase(under, x, -10.0 * pitch))
        };
        assert!(on("Name of the person", "to be told", 0.0, 1.2));
        assert!(
            on("Name of the person", "to be told", 40.0, 1.2),
            "at their ends"
        );
        assert!(
            on("Name of the person", "to be told", 20.0, 1.2),
            "in the middle"
        );
        assert!(
            !on("Name of the person", "to be told", 10.0, 1.2),
            "out of line"
        );
        assert!(!on("Name of the person", "to be told", 0.0, 1.5), "too far");
        assert!(!on("Name of the person:", "to be told", 0.0, 1.2), "asked");
        assert!(!on("Name of the person?", "to be told", 0.0, 1.2), "ended");
        assert!(
            on("The number of the No.", "of rooms", 0.0, 1.2),
            "an abbreviation"
        );
        assert!(
            !on("Yes", "If so, say since when", 0.0, 1.2),
            "there was room"
        );
    }
}
