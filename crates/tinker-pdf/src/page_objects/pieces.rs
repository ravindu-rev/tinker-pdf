//! The text that takes the place of a paragraph's as pieces, each of which a line shows
//! whole or leaves to the next: what stays of the paragraph by the glyphs that show it,
//! and what is new set as the runs it stands for show theirs
//! (`docs/design/text-editing.md`, "The lines").

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::rc::Rc;

use tinker_pdf_shape::bidi::{self, Level};
use tinker_pdf_shape::unicode::default_ignorable;

use super::blocks::ended_early;
use super::codes::Lacks;
use super::edges::{both, Edges, Frame};
use super::paragraph::{ideographic, Found};
use super::setting::{Said, Set, Share, SOFT_HYPHEN, SPACE_EMS};
use super::shaped::{levels, Styles};
use super::statements::Parts;
use super::stretch::{Stood, Unit};
use super::text::lacking;
use super::words::{compared, is_end, is_space, Was, Word};
use super::{EditError, ObjectId, Paragraph};
use crate::{Alignment, WritingMode};

/// What a line shows whole, or leaves to the next.
#[derive(Clone, Debug)]
pub(super) struct Piece {
    /// Its bytes in the text; none of what says nothing.
    pub(super) of: Range<usize>,
    pub(super) kind: Kind,
    pub(super) body: Body,
    level: Level,
    /// How long it is, the spacing after it not counted.
    pub(super) wide: f64,
    /// The spacing after each of its glyphs.
    pub(super) spacing: f64,
    /// White space: how far apart two words are that it alone stands between, and how many
    /// of the spaces it is that a line is filled by.
    apart: f64,
    spaces: usize,
    /// Where what comes next stands, however far on that is.
    until: Option<f64>,
    /// Whether a line may end after it.
    pub(super) ends: bool,
    /// The line of the paragraph that ended here though it had room for more.
    pub(super) ended: Option<usize>,
    /// The word it is of, or the first of those that are drawn as one.
    pub(super) word: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// Something to be seen.
    Ink,
    /// White space.
    Blank,
    /// A soft hyphen, seen where a line ends in it and nowhere else.
    Hyphen,
    /// What ends a line whatever room that has.
    End,
}

#[derive(Clone, Debug)]
pub(super) enum Body {
    /// What the paragraph shows already.
    Kept(Kept),
    /// A text the run at this place shows as its own.
    Set(usize, Rc<Set>),
    /// The space, or the hyphen, that run shows where one is to be shown: where a line
    /// ended before, and where one ends now.
    Asked(usize),
    /// Nothing: what stands either side of it stands apart.
    Gap,
}

/// Units of a line of the paragraph, one after another as they read.
#[derive(Clone, Debug)]
pub(super) struct Kept {
    pub(super) line: usize,
    pub(super) units: Range<usize>,
    /// Their places among those of the line as they stand.
    ranks: Range<usize>,
    /// From where to where along it they stand, as it reads.
    pub(super) from: f64,
    pub(super) to: f64,
}

impl Piece {
    /// Whether it is a hyphen a line may end in.
    pub(super) fn is_hyphen(&self) -> bool {
        self.kind == Kind::Hyphen && self.ends
    }

    pub(super) fn kept(&self) -> Option<&Kept> {
        match &self.body {
            Body::Kept(kept) => Some(kept),
            _ => None,
        }
    }
}

/// How far a piece stands from the one before it on its line.
#[derive(Clone, Copy, Debug)]
pub(super) enum Apart {
    /// As far as it did.
    Still(f64),
    /// So far on that it begins here, or this far apart at the least.
    Until(f64, f64),
    By(f64),
}

/// How far apart two things stand on the lines of a justified paragraph.
#[derive(Clone, Copy, Debug)]
pub(super) struct Give {
    /// On the one that is set the tightest, and on the one that is stretched the most.
    pub(super) least: f64,
    pub(super) most: f64,
    /// On one that nothing stretches.
    pub(super) usual: f64,
}

/// What the lines of a justified paragraph are filled by: how many of the spaces between two
/// words there are, or how wide each is, and the same of the places a line may end at beside
/// an ideograph.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Filling<T> {
    pub(super) spaces: T,
    pub(super) places: T,
}

impl Filling<Give> {
    /// Those of the paragraph set in `frame`, two words of which stand `space` apart.
    fn of(frame: &Frame, space: f64, em: f64) -> Filling<Give> {
        let give = |usual: f64, least: f64, between: fn(&Edges) -> Option<f64>| {
            let all = frame.lines.iter().filter_map(between);
            let (low, high) = all.fold((usual, usual), |(low, high), own| {
                (low.min(own), high.max(own))
            });
            Give {
                least: low.max(least).min(usual),
                most: high,
                usual,
            }
        };
        // A line set tighter than any is to be was so for another reason.
        let tracking = frame.tracking.unwrap_or_default();
        Filling {
            spaces: give(space, space / 2.0, |line| line.space),
            places: give(tracking, tracking - em / 8.0, |line| line.tracking),
        }
    }

    /// How long `count` of them are together, each as long as `each` has it.
    pub(super) fn sum(&self, count: Filling<usize>, each: fn(&Give) -> f64) -> f64 {
        count.spaces as f64 * each(&self.spaces) + count.places as f64 * each(&self.places)
    }
}

impl Filling<usize> {
    /// How many there are of both.
    pub(super) fn all(&self) -> usize {
        self.spaces + self.places
    }
}

/// A line of the paragraph as it is, measured as it reads: back from the right, where it
/// reads from there.
#[derive(Clone, Debug)]
pub(super) struct Line {
    /// Where it begins, and where it ends, the white space at the end not counted.
    pub(super) from: f64,
    pub(super) to: f64,
    /// Where the first of it to be seen stands.
    pub(super) ink: f64,
    /// The first and the last of its units there is something to see of.
    pub(super) shows: Option<(usize, usize)>,
    order: Order,
    /// The unit that is the hyphen a word is parted by at its end.
    hyphen: Option<usize>,
    /// Which of the paragraph's characters the first of it is.
    begins: Option<usize>,
    /// Whether it ended though it had room for the first word of the next.
    pub(super) is_ended: bool,
    /// Whether all of it stands at one level.
    is_even: bool,
}

/// How the units of a line stand along it.
#[derive(Clone, Debug)]
struct Order {
    /// The place of each among them, and the one at each place.
    ranks: Vec<usize>,
    units: Vec<usize>,
}

impl Order {
    /// That of `units`, on a line that reads from right to left or not.
    fn of(units: &[Unit], rtl: bool) -> Order {
        let mut order: Vec<usize> = (0..units.len()).collect();
        crate::sort::by_key(&mut order, |at| {
            let unit = units.get(*at);
            unit.map(|unit| (unit.glyphs.start, unit.glyphs.end))
        });
        if rtl {
            order.reverse();
        }
        let mut ranks = vec![0; units.len()];
        for (rank, at) in order.iter().enumerate() {
            if let Some(own) = ranks.get_mut(*at) {
                *own = rank;
            }
        }
        Order {
            ranks,
            units: order,
        }
    }

    fn rank(&self, unit: usize) -> Option<usize> {
        self.ranks.get(unit).copied()
    }

    fn unit(&self, rank: usize) -> Option<usize> {
        self.units.get(rank).copied()
    }
}

/// The level each character of a text stands at, by where it begins.
struct Levels {
    begins: Vec<usize>,
    levels: Vec<Level>,
}

impl Levels {
    fn of(paragraph: &bidi::Paragraph) -> Levels {
        let own = paragraph.levels().iter().enumerate();
        let own = own.map(|(at, level)| (!paragraph.is_removed(at)).then_some(*level));
        let own: Vec<Option<Level>> = own.collect();
        // What UAX #9 gives none goes with what comes before it, and before anything has
        // one with what does first.
        let mut last = own.iter().find_map(|level| *level);
        let levels = own.into_iter().map(|level| {
            last = level.or(last);
            last.unwrap_or(paragraph.base_level())
        });
        let begins = paragraph.offsets().iter();
        let begins = begins.map(|at| usize::try_from(*at).unwrap_or(usize::MAX));
        Levels {
            levels: levels.collect(),
            begins: begins.collect(),
        }
    }

    /// Which character the byte `at` is of.
    fn place(&self, at: usize) -> usize {
        let after = self.begins.partition_point(|begin| *begin <= at);
        after.saturating_sub(1)
    }

    fn at(&self, at: usize) -> Level {
        let level = self.levels.get(self.place(at)).copied();
        level.unwrap_or(Level::LTR)
    }
}

/// Units of a line, by which line of the paragraph that is and their places on it.
type OnLine = (usize, Range<usize>);

/// What of a paragraph stands apart from what it reads as: glyphs that say nothing, and
/// those of a sequence that has said it all on a line before.
#[derive(Default)]
struct Silent {
    /// By the unit of its line it goes with: what stands before that, and after it.
    before: BTreeMap<(usize, usize), Range<usize>>,
    after: BTreeMap<(usize, usize), Vec<OnLine>>,
    /// Before all that says anything, and after all of it.
    first: Vec<OnLine>,
    last: Vec<OnLine>,
    /// The sequences drawn on more lines than one.
    spread: BTreeSet<usize>,
}

/// The text that takes the place of a paragraph's, made into pieces as far as it is asked
/// for.
pub(super) struct Pieces<'s, 't> {
    paragraph: &'s Paragraph,
    found: &'s Found,
    styles: Styles<'s>,
    text: &'t str,
    said: Said<'t>,
    goes: &'t bidi::Paragraph,
    vertical: bool,
    pub(super) words: Vec<Word>,
    /// Those that are the same, each by where it was.
    same: Vec<(Range<usize>, usize)>,
    pub(super) lines: Vec<Line>,
    /// The levels of what it says now, and of what it said.
    now: Levels,
    was: Levels,
    silent: Silent,
    /// How far apart two words stand, and what a line of a justified paragraph is filled by.
    space: f64,
    pub(super) fills: Option<Filling<Give>>,
    /// Whether nothing shows the white space between its words.
    gaps: bool,
    /// The words a line ended after though it had room for more, and which line that was.
    ended: BTreeMap<usize, usize>,
    /// The first of the paragraph's lines that is set anew.
    first: usize,
    made: Vec<Piece>,
    /// The word the next piece is of.
    next: usize,
    /// The line and the glyph that say where a run's text stands.
    anchors: BTreeMap<usize, (usize, Stood)>,
    /// How wide a hyphen of a run is.
    hyphens: BTreeMap<usize, f64>,
    /// What other fonts than a run's own show of the text it is given, and of a hyphen that
    /// was made, by its piece, as long as no line ends in it.
    pub(super) shares: BTreeMap<usize, Vec<Share>>,
    asked: BTreeMap<usize, Vec<Share>>,
}

/// From where to where `ends` are as a line reads, which goes from right to left or not.
fn read((from, to): (f64, f64), rtl: bool) -> (f64, f64) {
    match rtl {
        true => (-to, -from),
        false => (from, to),
    }
}

/// Where the unit at `at` of a line of `found` stands as it reads: a space with no glyph
/// between the two beside it.
fn room(found: &Found, order: &Order, (line, at): (usize, usize)) -> Option<(f64, f64)> {
    let (stretch, unit) = found.unit((line, at))?;
    let rtl = found.frame.rtl;
    let glyphs = stretch.glyphs.get(unit.glyphs.clone())?;
    if glyphs.is_empty() {
        let beside = |rank: usize| {
            let (stretch, unit) = found.unit((line, order.unit(rank)?))?;
            (!unit.glyphs.is_empty()).then(|| read(stretch.room(unit), rtl))
        };
        let rank = order.rank(at)?;
        let (before, after) = (beside(rank.checked_sub(1)?)?, beside(rank + 1)?);
        return Some((before.1, after.0));
    }
    let own = stretch.room(unit);
    let own = match own.0 <= own.1 {
        true => own,
        // Nothing but what is drawn over a letter.
        false => glyphs
            .iter()
            .map(|glyph| (glyph.from.min(glyph.to), glyph.from.max(glyph.to)))
            .reduce(both)?,
    };
    Some(read(own, rtl))
}

/// The lines of `found`, which reads as `text` at the levels `was`.
fn lines(found: &Found, text: &str, was: &Levels) -> Vec<Line> {
    let frame = &found.frame;
    let (least, greatest) = read((frame.from, frame.to), frame.rtl);
    let characters = &found.characters;
    let at = |place: usize| {
        let (byte, of) = characters.get(place)?;
        Some((text.get(*byte..)?.chars().next()?, (*of)?))
    };
    // Where the first character of each line is.
    let mut begins: BTreeMap<usize, usize> = BTreeMap::new();
    for (place, (_, of)) in characters.iter().enumerate() {
        if let Some((line, _)) = of {
            begins.entry(*line).or_insert(place);
        }
    }
    let shown = found.lines.iter().zip(&frame.lines).enumerate();
    let lines = shown.map(|(line, ((_, reading), edges))| {
        let units = &reading.units;
        let order = Order::of(units, frame.rtl);
        let first = units.iter().position(|unit| !unit.is_blank());
        let shows = first.zip(units.iter().rposition(|unit| !unit.is_blank()));
        let (from, to) = edges.read(frame.rtl);
        let inked = units
            .iter()
            .enumerate()
            .filter(|(_, unit)| !unit.is_blank());
        let inked = inked.filter_map(|(at, _)| room(found, &order, (line, at)));
        let ink = inked.reduce(both).map_or(from, |(from, _)| from);

        // What it ended in, and whether it had to end.
        let begin = begins.get(&(line + 1)).copied();
        let last = begin.and_then(|begin| at(begin.checked_sub(1)?));
        let last = last.filter(|(_, (on, _))| *on == line);
        let hyphen = last.and_then(|(c, (_, unit))| (c == SOFT_HYPHEN).then_some(unit));
        let room = match (frame.alignment, frame.rtl) {
            (Alignment::Justify, _) | (Alignment::Left, false) | (Alignment::Right, true) => {
                greatest - to
            }
            (Alignment::Center, _) => (greatest - to) + (from - least),
            _ => from - least,
        };
        let next = found.lines.get(line + 1);
        let had_room =
            next.is_some_and(|(stretch, reading)| ended_early(edges, room, stretch, reading));
        let is_ended = hyphen.is_none() && (had_room || last.is_some_and(|(c, _)| is_end(c)));
        let on = begins.get(&line).map(|begin| {
            let own = characters.iter().skip(*begin);
            let own = own.take_while(|(_, of)| of.is_some_and(|(on, _)| on == line));
            own.map(|(byte, _)| was.at(*byte))
        });
        let mut on = on.into_iter().flatten();
        let level = on.next();
        Line {
            from,
            to,
            ink,
            shows,
            order,
            hyphen,
            begins: begins.get(&line).copied(),
            is_ended: is_ended && next.is_some(),
            is_even: on.all(|other| Some(other) == level),
        }
    });
    lines.collect()
}

impl Silent {
    /// What of `found` says nothing, where `stays` says of a unit that does whether that
    /// is shown again.
    fn of(found: &Found, stays: &BTreeSet<(usize, usize)>) -> Silent {
        let mut out = Silent::default();
        let mut said: BTreeSet<usize> = BTreeSet::new();
        let mut rests: BTreeSet<(usize, usize)> = BTreeSet::new();
        for (line, (_, reading)) in found.lines.iter().enumerate() {
            for (at, unit) in reading.units.iter().enumerate() {
                match unit.stated {
                    Some(scope) if !unit.text.is_empty() => {
                        said.insert(scope);
                    }
                    Some(scope) if said.contains(&scope) => {
                        out.spread.insert(scope);
                        rests.insert((line, at));
                    }
                    _ => {}
                }
            }
        }
        let says = |(line, unit): (usize, usize)| {
            let unit = found.unit((line, unit));
            unit.is_some_and(|(_, unit)| !unit.text.is_empty())
        };
        let lines = || found.lines.iter().map(|(_, reading)| &reading.units);
        let all = lines().enumerate().flat_map(|(line, units)| {
            let units = 0..units.len();
            units.map(move |unit| (line, unit))
        });
        let speaking: Vec<(usize, usize)> = all.filter(|at| says(*at)).collect();
        for (line, units) in lines().enumerate() {
            let mut at = 0;
            while at < units.len() {
                let is_silent = |at: &usize| !says((line, *at)) && !rests.contains(&(line, *at));
                let end = (at..units.len()).find(|at| !is_silent(at));
                let end = end.unwrap_or(units.len());
                if at == end {
                    at += 1;
                    continue;
                }
                let begins = speaking.partition_point(|of| *of < (line, at));
                let before = begins.checked_sub(1).and_then(|last| speaking.get(last));
                let after = speaking.get(begins);
                let beside = before.filter(|(on, unit)| *on == line && unit + 1 == at);
                let next = after.filter(|(on, unit)| *on == line && *unit == end);
                let alone = before.filter(|_| at == 0 && end == units.len());
                let shown = |of: &&(usize, usize)| stays.contains(*of);
                if let Some(of) = beside.or(alone).filter(shown) {
                    out.after.entry(*of).or_default().push((line, at..end));
                } else if let Some(of) = next.filter(shown) {
                    out.before.insert(*of, at..end);
                } else if before.is_none() {
                    out.first.push((line, at..end));
                } else if after.is_none() {
                    out.last.push((line, at..end));
                }
                at = end;
            }
        }
        out
    }
}

impl<'s, 't> Pieces<'s, 't> {
    /// `text`, which goes as `goes` has it, in the place of `paragraph`, which was read
    /// from `found`.
    pub(super) fn of(
        paragraph: &'s Paragraph,
        found: &'s Found,
        mut styles: Styles<'s>,
        text: &'t str,
        goes: &'t bidi::Paragraph,
    ) -> Pieces<'s, 't> {
        let words = compared(&paragraph.text, text, |at| found.goes_on(at));
        let was = Levels::of(&levels(paragraph, &paragraph.text));
        let lines = lines(found, &paragraph.text, &was);
        let same = words.iter().enumerate();
        let same = same.filter_map(|(at, word)| match word.was {
            Was::Same(was) => Some((was..was + word.of.len(), at)),
            Was::Other(_) => None,
        });
        let same: Vec<(Range<usize>, usize)> = same.collect();
        let stays = same.iter().map(|(was, _)| found.within(was.clone()));
        let stays = stays.flat_map(|places| found.characters.get(places).unwrap_or_default());
        let stays = crate::sort::set(stays.filter_map(|(_, of)| *of));
        let silent = match text.is_empty() || paragraph.text.is_empty() {
            true => Silent::default(),
            false => Silent::of(found, &stays),
        };

        let mut anchors: BTreeMap<usize, (usize, Stood)> = BTreeMap::new();
        for (line, (stretch, _)) in found.lines.iter().enumerate() {
            for glyph in &stretch.glyphs {
                anchors.entry(glyph.run).or_insert((line, *glyph));
            }
        }
        let units = found.lines.iter().flat_map(|(_, reading)| &reading.units);
        let mut blanks = units.filter(|unit| unit.is_blank()).peekable();
        let gaps = blanks.peek().is_some() && blanks.all(|unit| unit.glyphs.is_empty());

        // As far apart as its words are, unless nothing but what they are apart for says
        // so; else as a space of its font has them.
        let first = found.glyphs().next();
        let (em, run) = first.map_or((0.0, 0), |first| (first.em, first.run));
        let space = found.frame.space.filter(|space| *space <= em);
        let space = space.unwrap_or_else(|| {
            let vertical = paragraph.wmode == WritingMode::Vertical;
            let spacing = styles.run(run).map_or(0.0, |(_, state)| {
                let sign = if vertical { -1.0 } else { 1.0 };
                sign * (2.0 * state.char_spacing + state.word_spacing) / state.size
            });
            let wide = styles.setter(run).and_then(|setter| setter.wide(&[' ']));
            let ems = wide.map_or(SPACE_EMS, |wide| wide + spacing);
            em * if ems.is_finite() { ems } else { SPACE_EMS }
        });
        let is_filled = found.frame.alignment == Alignment::Justify;
        let mut out = Pieces {
            paragraph,
            found,
            styles,
            text,
            said: Said::of(text, goes),
            goes,
            vertical: paragraph.wmode == WritingMode::Vertical,
            words,
            same,
            lines,
            now: Levels::of(goes),
            was,
            silent,
            space,
            fills: is_filled.then(|| Filling::of(&found.frame, space, em)),
            gaps,
            ended: BTreeMap::new(),
            first: 0,
            made: Vec::new(),
            next: 0,
            anchors,
            hyphens: BTreeMap::new(),
            shares: BTreeMap::new(),
            asked: BTreeMap::new(),
        };
        out.ended = out.ends();
        out
    }

    /// Whether the word at `at` is white space.
    fn is_blank(&self, at: usize) -> bool {
        let says = self
            .words
            .get(at)
            .and_then(|word| self.text.get(word.of.clone()));
        says.is_some_and(|says| says.chars().all(is_space))
    }

    /// Whether the word at `at` is one that ends a line, and new.
    fn is_end(&self, at: usize) -> bool {
        let word = self.words.get(at);
        let new = word.filter(|word| matches!(word.was, Was::Other(_)));
        let says = new.and_then(|word| self.text.get(word.of.clone()));
        says.is_some_and(|says| says.chars().all(is_end))
    }

    /// The words that lines of the paragraph which had room for more ended after, where
    /// something says still which those are: what stands where the next line begins, the
    /// last word of the line, or the first of the next.
    fn ends(&self) -> BTreeMap<usize, usize> {
        let word_of = |byte: usize| Some(self.word_of(byte)?.1);
        // Of each line where the character before its first is, and the first and the last
        // of it to be seen.
        let mut before: BTreeMap<usize, Option<usize>> = BTreeMap::new();
        let mut inked: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
        let mut last = None;
        for (byte, of) in &self.found.characters {
            if let Some((line, _)) = of {
                before.entry(*line).or_insert(last);
                let says = self.paragraph.text.get(*byte..);
                let says = says.and_then(|says| says.chars().next());
                if says.is_some_and(|c| !c.is_whitespace()) {
                    inked.entry(*line).or_insert((*byte, *byte)).1 = *byte;
                }
            }
            last = Some(*byte);
        }
        let mut out = BTreeMap::new();
        for (line, _) in self.lines.iter().enumerate().filter(|(_, l)| l.is_ended) {
            let before = before.get(&(line + 1)).copied().flatten();
            let last = inked.get(&line).map(|(_, last)| *last);
            let first = inked.get(&(line + 1)).map(|(first, _)| *first);
            let after = before.and_then(word_of);
            let after = after.or_else(|| last.and_then(word_of));
            let after = after.or_else(|| first.and_then(word_of)?.checked_sub(1));
            let Some(after) = after else {
                continue;
            };
            let next = (after + 1..).find(|at| !self.is_blank(*at) || self.is_end(*at));
            let next = next.unwrap_or(self.words.len());
            let ends_there = self.is_end(next) || (after..next).any(|at| self.is_end(at));
            if next < self.words.len() && !ends_there {
                out.insert(next - 1, line);
            }
        }
        out
    }

    /// The word that is the same the byte `byte` of what the paragraph said is of, and where
    /// that began.
    fn word_of(&self, byte: usize) -> Option<(usize, usize)> {
        let after = self.same.partition_point(|(was, _)| was.start <= byte);
        let (was, word) = self.same.get(after.checked_sub(1)?)?;
        was.contains(&byte).then_some((was.start, *word))
    }

    /// The first line there is to set anew where the paragraph says the same up to its byte
    /// `said`, and the word that is the first of it: the line of the last word before, as
    /// that has room now for more or for less; and where it goes on with a word begun on the
    /// line before, that one.
    pub(super) fn begins(&self, said: usize) -> (usize, usize) {
        let characters = &self.found.characters;
        let before = characters
            .get(self.found.within(0..said))
            .unwrap_or_default();
        let inked = |of: &(usize, usize)| {
            let unit = self.found.unit(*of);
            unit.is_some_and(|(_, unit)| !unit.is_blank())
        };
        let last = before.iter().rev().find_map(|(_, of)| of.filter(inked));
        let mut line = last.map_or(0, |(line, _)| line);
        while line > 0 && !self.begins_word(line) {
            line -= 1;
        }
        let first = self.lines.get(line).and_then(|line| line.begins);
        let first = first.and_then(|first| characters.get(first));
        let word = first.and_then(|(byte, _)| self.word_of(*byte));
        match word.filter(|_| line > 0) {
            Some((_, word)) => (line, word),
            None => (0, 0),
        }
    }

    /// Whether what the line `line` of the paragraph shows first begins a word that is the
    /// same.
    fn begins_word(&self, line: usize) -> bool {
        let Some((first, begins)) = self
            .lines
            .get(line)
            .and_then(|line| Some((line.shows?.0, line.begins?)))
        else {
            return false;
        };
        let (_, shown) = match self.found.unit((line, first)) {
            Some(shown) => shown,
            None => return false,
        };
        let spread = |scope| self.silent.spread.contains(&scope);
        if shown.text.is_empty() && shown.stated.is_some_and(spread) {
            return false;
        }
        let own = self.found.characters.get(begins..).unwrap_or_default();
        let own = own.iter().map_while(|(byte, of)| Some((*byte, (*of)?)));
        let mut own = own.take_while(|(_, (on, _))| *on == line);
        let own = own.find(|(_, (_, unit))| {
            let unit = self.found.unit((line, *unit));
            unit.is_some_and(|(_, unit)| !unit.is_blank())
        });
        let begins = own.and_then(|(byte, _)| Some((byte, self.word_of(byte)?.0)));
        begins.is_some_and(|(byte, begun)| byte == begun && !self.found.goes_on(byte))
    }

    /// Has the pieces begin with what the line `line` of the paragraph shows, which the
    /// word at `word` is the first of.
    pub(super) fn begin(&mut self, line: usize, word: usize) {
        (self.first, self.next) = (line, word);
        if line == 0 {
            let first = std::mem::take(&mut self.silent.first);
            let mut made = Vec::new();
            for (line, units) in first {
                for unit in units {
                    self.show(&mut made, (line, unit), 0..0);
                }
            }
            // What comes after it stands where it did.
            if let Some(last) = made.last_mut() {
                let after = self.lines.first().and_then(|line| {
                    let next = line.shows?.0..=line.shows?.1;
                    let says = |at: &usize| {
                        let unit = self.found.unit((0, *at));
                        unit.is_some_and(|(_, unit)| !unit.text.is_empty() && !unit.is_blank())
                    };
                    let at = next.into_iter().find(says)?;
                    Some(room(self.found, &line.order, (0, at))?.0)
                });
                last.until = after.filter(|_| self.is_from_start());
            }
            self.made = made;
        }
    }

    /// Whether its lines are held to where they begin.
    pub(super) fn is_from_start(&self) -> bool {
        match self.found.frame.alignment {
            Alignment::Justify => true,
            Alignment::Left => !self.found.frame.rtl,
            Alignment::Right => self.found.frame.rtl,
            Alignment::Center => false,
        }
    }

    /// The piece at `at`, where there are so many.
    pub(super) fn get(&mut self, at: usize) -> Result<Option<&Piece>, EditError> {
        while self.made.len() <= at && self.next < self.words.len() {
            self.make()?;
        }
        Ok(self.made.get(at))
    }

    /// The piece at `at`, of those made.
    pub(super) fn made(&self, at: usize) -> Option<&Piece> {
        self.made.get(at)
    }

    /// What the piece at `at` says, by the runs that show it; nothing of a hyphen no line
    /// `ends` in.
    pub(super) fn says(&self, at: usize, ends: bool) -> Parts {
        let mut out = Parts::default();
        let piece = self.made.get(at);
        let Some(piece) = piece.filter(|piece| piece.kind != Kind::Hyphen || ends) else {
            return out;
        };
        let says = self.text.get(piece.of.clone()).unwrap_or_default();
        match &piece.body {
            Body::Kept(_) => {
                let was = self.was(piece).map(|was| was..was + piece.of.len());
                return was.map_or(out, |was| self.found.says(&self.paragraph.text, was));
            }
            Body::Set(run, _) if piece.kind == Kind::Hyphen => out.add(Some(*run), "-\u{AD}"),
            Body::Set(run, _) => out.add(Some(*run), says),
            Body::Asked(_) | Body::Gap => out.add(None, says),
        }
        out
    }

    /// Where in what the paragraph says `piece`, of a word it has already, begins.
    fn was(&self, piece: &Piece) -> Option<usize> {
        let word = self.words.get(piece.word)?;
        match word.was {
            Was::Same(was) => Some(was + piece.of.start.checked_sub(word.of.start)?),
            Was::Other(_) => None,
        }
    }

    /// What the paragraph says before the word at `word`, and what it does from the piece at
    /// `at` on, both of which it has already.
    pub(super) fn before(&self, word: usize) -> Parts {
        let was = self.words.get(word).map(|word| &word.was);
        match was {
            Some(Was::Same(was)) => self.found.says(&self.paragraph.text, 0..*was),
            _ => Parts::default(),
        }
    }

    pub(super) fn after(&self, at: usize) -> Parts {
        let says = &self.paragraph.text;
        let was = self.made.get(at).and_then(|piece| self.was(piece));
        was.map_or_else(Parts::default, |was| self.found.says(says, was..says.len()))
    }

    /// Whether a line may end after the word at `at`: before white space none does.
    fn may_end(&self, at: usize) -> bool {
        self.is_blank(at) || !self.is_blank(at + 1)
    }

    /// Makes pieces of the next word, and of those drawn as one with it.
    fn make(&mut self) -> Result<(), EditError> {
        let begin = self.next;
        let goes_on = |at: usize| match self.words.get(at).map(|word| &word.was) {
            Some(Was::Same(byte)) => self.found.goes_on(*byte),
            _ => false,
        };
        let end = (begin + 1..).find(|at| !goes_on(*at));
        let end = end.unwrap_or(begin + 1);
        match self.kept(begin..end) {
            Some(mut pieces) => self.made.append(&mut pieces),
            None => {
                for word in begin..end {
                    self.anew(word)?;
                }
                // What says nothing goes on beside it.
                let units = self.units(begin..end);
                let mut made = Vec::new();
                for at in units {
                    for (line, silent) in self.silent.after.get(&at).into_iter().flatten() {
                        for unit in silent.clone() {
                            let end = self.words.get(end - 1).map_or(0, |word| word.of.end);
                            self.show(&mut made, (*line, unit), end..end);
                        }
                    }
                }
                self.made.append(&mut made);
            }
        }
        self.next = end;
        let ended = (begin..end).rev().find_map(|word| self.ended.get(&word));
        let (ended, ends) = (ended.copied(), self.may_end(end - 1));
        if let Some(last) = self.made.last_mut() {
            (last.ends, last.ended) = (ends, ended);
        }
        if end == self.words.len() && !self.silent.last.is_empty() {
            let mut made = Vec::new();
            for (line, units) in std::mem::take(&mut self.silent.last) {
                for unit in units {
                    self.show(&mut made, (line, unit), self.text.len()..self.text.len());
                }
            }
            if let Some(last) = self.made.last_mut() {
                last.ends = false;
            }
            self.made.append(&mut made);
        }
        Ok(())
    }

    /// The units that show the words `words` in the paragraph, in the order they read.
    fn units(&self, words: Range<usize>) -> Vec<(usize, usize)> {
        let words = self.words.get(words).unwrap_or_default();
        let places = words.iter().filter_map(|word| match word.was {
            Was::Same(at) => Some(self.found.within(at..at + word.of.len())),
            Was::Other(_) => None,
        });
        let of = places.flat_map(|places| self.found.characters.get(places).unwrap_or_default());
        let mut units: Vec<(usize, usize)> = of.filter_map(|(_, of)| *of).collect();
        units.dedup();
        units
    }

    /// The words `words`, which the paragraph shows, as it shows them; `None` where they
    /// are others or a line cannot show them as they are: a text stated for glyphs on
    /// several lines, one that reads the other way now, and a hyphen no line may end in any
    /// more that is one glyph with a letter.
    fn kept(&self, words: Range<usize>) -> Option<Vec<Piece>> {
        let (first, last) = (self.words.get(words.start)?, self.words.get(words.end - 1)?);
        let Was::Same(was) = first.was else {
            return None;
        };
        let of = first.of.start..last.of.end;
        let characters = self.found.within(was..was + of.len());
        let characters = self.found.characters.get(characters)?;
        type Shown = (Option<(usize, usize)>, Range<usize>);
        let mut units: Vec<Shown> = Vec::new();
        let mut turned = 0;
        for (place, (byte, unit)) in characters.iter().enumerate() {
            let next = characters.get(place + 1);
            let next = next.map_or(was + of.len(), |(next, _)| *next);
            let bytes = of.start + byte.checked_sub(was)?..of.start + next.checked_sub(was)?;
            let level = |level: Level| i16::from(level.number());
            let by = level(self.now.at(bytes.start)) - level(self.was.at(*byte));
            match units.last_mut() {
                Some((on, of)) if unit.is_some() && on == unit => {
                    if by != turned {
                        return None;
                    }
                    of.end = bytes.end;
                }
                _ => units.push((*unit, bytes)),
            }
            if by % 2 != 0 && !self.vertical {
                return None;
            }
            turned = by;
        }
        let mut out = Vec::new();
        for (unit, of) in units {
            let Some(at) = unit else {
                // The space the break between two lines stood for.
                let run = self.found.styled_by(was).map_or(0, |stood| stood.run);
                out.push(Piece {
                    apart: self.space,
                    spaces: 1,
                    ..self.piece(of, Kind::Blank, Body::Asked(run))
                });
                continue;
            };
            let (_, shown) = self.found.unit(at)?;
            let is_spread = |scope| self.silent.spread.contains(&scope);
            let parted = self.is_hyphen(at) && of.len() > SOFT_HYPHEN.len_utf8();
            if shown.stated.is_some_and(is_spread) || parted {
                return None;
            }
            let silent = self.silent.before.get(&at).cloned();
            for unit in silent.into_iter().flatten() {
                self.show(&mut out, (at.0, unit), of.start..of.start);
            }
            let end = of.end;
            self.show(&mut out, at, of);
            for (line, silent) in self.silent.after.get(&at).into_iter().flatten() {
                for unit in silent.clone() {
                    self.show(&mut out, (*line, unit), end..end);
                }
            }
        }
        // What stands far on from what is before it stands there still.
        for piece in &mut out {
            piece.until = self.until(piece);
        }
        Some(out)
    }

    fn piece(&self, of: Range<usize>, kind: Kind, body: Body) -> Piece {
        Piece {
            level: self.now.at(of.start),
            of,
            kind,
            body,
            wide: 0.0,
            spacing: 0.0,
            apart: 0.0,
            spaces: 0,
            until: None,
            ends: false,
            ended: None,
            word: self.next,
        }
    }

    /// Whether the unit at `at` is the hyphen a word is parted by at the end of its line.
    fn is_hyphen(&self, (line, unit): (usize, usize)) -> bool {
        let line = self.lines.get(line);
        line.is_some_and(|line| line.hyphen == Some(unit))
    }

    /// Has `out` go on with the unit at `at` of the paragraph, which says the bytes `of`:
    /// by the last piece of it, where the two go together.
    fn show(&self, out: &mut Vec<Piece>, at: (usize, usize), of: Range<usize>) {
        let (line, unit) = at;
        let (Some((stretch, says)), Some(on)) = (self.found.unit(at), self.lines.get(line)) else {
            return;
        };
        if line < self.first {
            return;
        }
        let Some(rank) = on.order.rank(unit) else {
            return;
        };
        let (from, to) = room(self.found, &on.order, at).unwrap_or((on.ink, on.ink));
        let kind = match (self.is_hyphen(at), says.is_blank()) {
            (true, _) => Kind::Hyphen,
            (false, true) => Kind::Blank,
            (false, false) => Kind::Ink,
        };
        let glyphs = stretch.glyphs.get(says.glyphs.clone()).unwrap_or_default();
        let furthest = glyphs.iter().reduce(|a, b| if b.to > a.to { b } else { a });
        let spacing = furthest.map_or(0.0, Stood::spacing);
        let spaces = match says.is_blank() && says.text.chars().all(is_plain) {
            true => says.text.chars().count(),
            false => 0,
        };
        let apart = match spaces {
            0 => to - from + 2.0 * spacing,
            spaces => spaces as f64 * self.space,
        };
        let own = self.piece(
            of,
            kind,
            Body::Kept(Kept {
                line,
                units: unit..unit + 1,
                ranks: rank..rank + 1,
                from,
                to,
            }),
        );
        let level = match out.last() {
            Some(last) if own.of.is_empty() => last.level,
            _ => own.level,
        };
        if let Some(last) = out.last_mut() {
            let goes_with = (last.kind, last.level) == (kind, level) && kind != Kind::Hyphen;
            if let Body::Kept(kept) = &mut last.body {
                if goes_with && kept.line == line && kept.units.end == unit {
                    kept.units.end = unit + 1;
                    kept.ranks = kept.ranks.start.min(rank)..kept.ranks.end.max(rank + 1);
                    if to > kept.to || self.found.frame.rtl {
                        last.spacing = spacing;
                    }
                    (kept.from, kept.to) = both((kept.from, kept.to), (from, to));
                    last.of.end = own.of.end.max(last.of.end);
                    last.wide = kept.to - kept.from;
                    last.apart += apart;
                    last.spaces += spaces;
                    return;
                }
                // A line ended inside the word.
                last.ends |= kept.line != line && (last.kind, kind) == (Kind::Ink, Kind::Ink);
            }
        }
        out.push(Piece {
            level,
            wide: to - from,
            spacing,
            apart,
            spaces,
            ..own
        });
    }

    /// Where what comes after `piece` stands, which is white space of the paragraph as wide
    /// as none that only parts two words.
    fn until(&self, piece: &Piece) -> Option<f64> {
        let kept = piece.kept().filter(|_| piece.kind == Kind::Blank)?;
        let line = self.lines.get(kept.line)?;
        if !line.is_even || !self.is_from_start() {
            return None;
        }
        let at = |rank: usize| {
            let at = line.order.unit(rank)?;
            let (_, unit) = self.found.unit((kept.line, at))?;
            if unit.is_blank() {
                return None;
            }
            room(self.found, &line.order, (kept.line, at))
        };
        let before = at(kept.ranks.start.checked_sub(1)?)?;
        let after = at(kept.ranks.end)?;
        let edges = self.found.frame.lines.get(kept.line)?;
        // Every space of a line that is filled may be wide.
        let usual = edges.space.filter(|_| self.fills.is_some());
        let usual = usual.map_or(piece.apart, |space| space.max(piece.apart));
        (after.0 - before.1 > usual + edges.baseline.tall).then_some(after.0)
    }

    /// How far from what stood before it `piece` stands, which says nothing.
    fn off(&self, piece: &Piece) -> Option<f64> {
        let kept = piece.kept().filter(|_| piece.of.is_empty())?;
        let line = self.lines.get(kept.line)?;
        let before = line.order.unit(kept.ranks.start.checked_sub(1)?)?;
        let (_, to) = room(self.found, &line.order, (kept.line, before))?;
        Some(kept.from - to)
    }

    /// Makes pieces of the word at `word` as no glyphs of the paragraph show it.
    fn anew(&mut self, word: usize) -> Result<(), EditError> {
        let Some(Word { of: whole, was }) = self.words.get(word).cloned() else {
            return Ok(());
        };
        let is = self.text.get(whole.clone()).unwrap_or_default();
        if self.is_end(word) {
            let end = self.piece(whole, Kind::End, Body::Gap);
            self.made.push(end);
            return Ok(());
        }
        let styled = match was {
            Was::Other(styled) => styled,
            Was::Same(at) => is.char_indices().map(|(place, _)| at + place).collect(),
        };
        for (run, part) in self.styles.parts(self.text, &whole, &styled) {
            for (kind, of) in self.cut(&part) {
                let piece = match kind {
                    Kind::Hyphen => Piece {
                        wide: self.hyphen(run),
                        ..self.piece(of, kind, Body::Asked(run))
                    },
                    _ => self.set(run, &whole, of, kind)?,
                };
                self.made.push(piece);
            }
        }
        Ok(())
    }

    /// The bytes `of` of the text, which are set as one run, by what each part of them is
    /// and the level it stands at.
    fn cut(&self, of: &Range<usize>) -> Vec<(Kind, Range<usize>)> {
        let mut out: Vec<(Kind, Level, Range<usize>)> = Vec::new();
        let says = self.text.get(of.clone()).unwrap_or_default();
        for (at, c) in says.char_indices() {
            let bytes = of.start + at..of.start + at + c.len_utf8();
            let level = match self.vertical {
                true => Level::LTR,
                false => self.now.at(bytes.start),
            };
            let kind = match c {
                SOFT_HYPHEN => Some(Kind::Hyphen),
                c if c.is_whitespace() => Some(Kind::Blank),
                // What draws nothing goes with what comes before it.
                c if default_ignorable(c) => None,
                _ => Some(Kind::Ink),
            };
            match out.last_mut() {
                Some((own, on, of))
                    if *own != Kind::Hyphen
                        && kind.is_none_or(|kind| (kind, level) == (*own, *on)) =>
                {
                    of.end = bytes.end;
                }
                _ => out.push((kind.unwrap_or(Kind::Ink), level, bytes)),
            }
        }
        out.into_iter().map(|(kind, _, of)| (kind, of)).collect()
    }

    /// The bytes `of` of the text, of the word `word`, set as the run at `run` shows its
    /// own: white space by nothing, where the paragraph has none that shows and neither has
    /// the run's font.
    fn set(
        &mut self,
        run: usize,
        word: &Range<usize>,
        of: Range<usize>,
        kind: Kind,
    ) -> Result<Piece, EditError> {
        let says = self.text.get(of.clone()).unwrap_or_default();
        let count = says.chars().count();
        let plain = says.chars().filter(|c| is_plain(*c)).count();
        let own = self.piece(of.clone(), kind, Body::Gap);
        let setter = self.styles.setter(run);
        let Some(setter) = setter else {
            let object = self.object(run);
            return Err(EditError::PartlyRead { object });
        };
        let gap = kind == Kind::Blank && self.gaps && says.chars().all(|c| c == ' ');
        if gap && setter.wide(&[' ']).is_none() {
            let apart = count as f64 * self.space;
            return Ok(Piece {
                wide: apart,
                apart,
                spaces: count,
                ..own
            });
        }
        let set = setter.piece(&self.said, word, &of, own.level.is_rtl());
        let (set, wide, mut shares) = self.taken(run, set)?;
        self.shares.entry(run).or_default().append(&mut shares);
        let spacing = self.spacing(run);
        let apart = match plain == count {
            true => count as f64 * self.space,
            false => wide + 2.0 * spacing,
        };
        Ok(Piece {
            body: Body::Set(run, set),
            wide,
            spacing,
            apart,
            spaces: if plain == count { count } else { 0 },
            ..own
        })
    }

    fn object(&self, run: usize) -> ObjectId {
        ObjectId::within(&self.found.path, run)
    }

    /// `set`, which the run at `run` is to show, and how long it is.
    fn taken(
        &self,
        run: usize,
        set: Result<(Set, Vec<Share>), Lacks>,
    ) -> Result<(Rc<Set>, f64, Vec<Share>), EditError> {
        let object = || self.object(run);
        let (set, shares) =
            set.map_err(
                |lacks| match self.styles.names().zip(self.styles.font(run)) {
                    Some((names, name)) => lacking(object(), lacks, names, name),
                    None => EditError::PartlyRead { object: object() },
                },
            )?;
        let (_, state) = self
            .styles
            .run(run)
            .ok_or_else(|| EditError::PartlyRead { object: object() })?;
        let wide = set.length(state, self.vertical) * self.em(run);
        match wide.is_finite() {
            true => Ok((Rc::new(set), wide, shares)),
            false => Err(EditError::Singular { object: object() }),
        }
    }

    /// How long an em of the run at `run` is.
    fn em(&self, run: usize) -> f64 {
        self.anchors.get(&run).map_or(0.0, |(_, stood)| stood.em)
    }

    /// The size the run at `run` selects another font than its own at.
    pub(super) fn size(&mut self, run: usize) -> Option<f64> {
        self.styles.setter(run).map(|setter| setter.size())
    }

    /// Where a glyph of the run at `run` stands: on which line, and which that is.
    pub(super) fn anchor(&self, run: usize) -> Option<&(usize, Stood)> {
        self.anchors.get(&run)
    }

    /// The spacing the run at `run` has after each glyph.
    fn spacing(&self, run: usize) -> f64 {
        let ems = self.styles.run(run).map_or(0.0, |(_, state)| {
            let sign = if self.vertical { -1.0 } else { 1.0 };
            sign * state.char_spacing / state.size
        });
        if ems.is_finite() {
            ems * self.em(run)
        } else {
            0.0
        }
    }

    /// How wide a hyphen of the run at `run` is, or will have been.
    fn hyphen(&mut self, run: usize) -> f64 {
        /// What a hyphen is in most fonts.
        const HYPHEN_EMS: f64 = 1.0 / 3.0;
        if let Some(wide) = self.hyphens.get(&run) {
            return *wide;
        }
        let setter = self.styles.setter(run);
        let wide = setter.and_then(|setter| setter.wide(&[SOFT_HYPHEN, '-']));
        let wide = wide.unwrap_or(HYPHEN_EMS) * self.em(run);
        self.hyphens.insert(run, wide);
        wide
    }

    /// Has the hyphen at `at` be one that can be shown, a line ending in it; false where it is
    /// wider than it was taken for, which is known then.
    pub(super) fn hyphenate(&mut self, at: usize) -> Result<bool, EditError> {
        let Some((Body::Asked(run), begin)) = self
            .made
            .get(at)
            .map(|piece| (piece.body.clone(), piece.of.start))
        else {
            return Ok(true);
        };
        let taken_for = self.hyphen(run);
        let Some(setter) = self.styles.setter(run) else {
            return Ok(true);
        };
        let set = setter.hyphen(begin);
        let (set, wide, shares) = self.taken(run, set)?;
        self.hyphens.insert(run, wide);
        if wide > taken_for {
            for piece in &mut self.made {
                if matches!((piece.kind, &piece.body), (Kind::Hyphen, Body::Asked(of)) if *of == run)
                {
                    piece.wide = wide;
                }
            }
            return Ok(false);
        }
        self.asked.insert(at, shares);
        let spacing = self.spacing(run);
        if let Some(piece) = self.made.get_mut(at) {
            (piece.body, piece.wide, piece.spacing) = (Body::Set(run, set), wide, spacing);
        }
        Ok(true)
    }

    /// Has a line end in the hyphen at `at`.
    pub(super) fn ends_in(&mut self, at: usize) {
        let run = self.made.get(at).and_then(|piece| match piece.body {
            Body::Set(run, _) => Some(run),
            _ => None,
        });
        if let Some((run, mut shares)) = run.zip(self.asked.remove(&at)) {
            self.shares.entry(run).or_default().append(&mut shares);
        }
    }

    /// Has the space at `at` be shown, which stood for the break between two lines and
    /// stands on one now.
    pub(super) fn space(&mut self, at: usize) -> Result<(), EditError> {
        let asked = self.made.get(at).and_then(|piece| match piece.body {
            Body::Asked(run) if piece.kind == Kind::Blank => Some((run, piece.clone())),
            _ => None,
        });
        if let Some((run, piece)) = asked {
            let own = self.set(run, &piece.of, piece.of.clone(), Kind::Blank)?;
            if let Some(shown) = self.made.get_mut(at) {
                (shown.body, shown.wide, shown.spacing) = (own.body, own.wide, own.spacing);
            }
        }
        Ok(())
    }

    /// What a line that is filled is filled by between the pieces at `a` and at `b`, `between`
    /// alone standing between the two: nothing where none is.
    pub(super) fn gives(&self, a: usize, between: &[usize], b: usize) -> Filling<usize> {
        if self.fills.is_none() {
            return Filling::default();
        }
        let blanks = between.iter().filter_map(|at| self.made.get(*at));
        let blanks = blanks.filter(|piece| piece.kind == Kind::Blank);
        let blanks: Vec<usize> = blanks.map(|blank| blank.spaces).collect();
        if !blanks.is_empty() {
            return Filling {
                spaces: blanks.iter().sum(),
                places: 0,
            };
        }
        let text = |piece: &Piece| Some(self.text.get(piece.of.clone())?.chars());
        let last = self.made.get(a).filter(|last| last.ends);
        let last = last.and_then(|last| text(last)?.next_back());
        let first = self.made.get(b).and_then(|first| text(first)?.next());
        let beside = last.zip(first);
        let is_place = beside.is_some_and(|(last, first)| ideographic(last) || ideographic(first));
        Filling {
            spaces: 0,
            places: usize::from(is_place),
        }
    }

    /// How far what the piece at `b` shows stands from what the one at `a` does, `between`
    /// alone standing between the two; on a line nothing fills.
    pub(super) fn apart(&self, a: usize, between: &[usize], b: usize) -> Apart {
        let (Some(first), Some(last)) = (self.made.get(a), self.made.get(b)) else {
            return Apart::By(0.0);
        };
        let blanks = between.iter().filter_map(|at| self.made.get(*at));
        let blanks: Vec<&Piece> = blanks.collect();
        let blank = |piece: &&&Piece| piece.kind == Kind::Blank;
        let spaces: Vec<f64> = blanks.iter().filter(blank).map(|b| b.apart).collect();
        // The spacing after a glyph is on its right.
        let spacing = match self.found.frame.rtl {
            true => last.spacing,
            false => first.spacing,
        };
        let gives = self.gives(a, between, b);
        let tracking = self.found.frame.tracking.filter(|_| gives.places > 0);
        let own = match spaces.is_empty() {
            true => self.off(last).or(tracking).unwrap_or(spacing),
            false => spaces.iter().sum(),
        };
        if let Some(until) = blanks.last().map_or(first.until, |blank| blank.until) {
            return Apart::Until(until, own);
        }
        let line = blanks.iter().copied().chain([last]);
        let line: Vec<&Piece> = std::iter::once(first).chain(line).collect();
        let beside = |pair: &[&Piece]| match pair {
            [before, after] => stood_beside(before, after),
            _ => false,
        };
        // What reads the other way inside the line may come to stand beside other words.
        let base = self.goes.base_level();
        let is_along = |piece: &&Piece| self.vertical || piece.level == base;
        let keeps = spaces.is_empty() || line.iter().all(is_along);
        let is_still = line.windows(2).all(beside) && keeps;
        let kept = first.kept().zip(last.kept()).filter(|_| is_still);
        let Some((first, last)) = kept else {
            return Apart::By(own);
        };
        let apart = last.from - first.to;
        let fills = self.fills.filter(|_| gives.all() > 0);
        let Some((fills, line)) = fills.zip(self.found.frame.lines.get(first.line)) else {
            return Apart::Still(apart);
        };
        // Less what filled the line it is on.
        let added = |own: Option<f64>, give: Give| own.map_or(0.0, |own| own - give.usual);
        let added = gives.spaces as f64 * added(line.space, fills.spaces)
            + gives.places as f64 * added(line.tracking, fills.places);
        let least = fills.sum(gives, |give| give.least);
        Apart::By((apart - added).max(apart.min(least)))
    }

    /// The pieces `shown`, all of one line whose text goes up to the byte `end`, in the
    /// order they stand on it.
    pub(super) fn in_order(&self, shown: &[usize], end: usize) -> Vec<usize> {
        let begin = shown.first().and_then(|at| self.made.get(*at));
        let begin = begin.map_or(end, |piece| piece.of.start);
        let until = self.now.begins.partition_point(|begin| *begin < end);
        let line = self.goes.line(self.now.place(begin)..until);
        let levels = shown.iter().filter_map(|at| {
            let piece = self.made.get(*at)?;
            let place = self.now.place(piece.of.start);
            let own = place.checked_sub(line.start());
            let own = own.filter(|_| !piece.of.is_empty() && !self.goes.is_removed(place));
            let on_line = own.and_then(|own| line.levels().get(own));
            Some(match self.vertical {
                true => Level::LTR,
                false => on_line.copied().unwrap_or(piece.level),
            })
        });
        let levels: Vec<Level> = levels.collect();
        let mut order = bidi::reorder(&levels);
        if self.found.frame.rtl {
            order.reverse();
        }
        let order = order.into_iter();
        order.filter_map(|at| shown.get(at).copied()).collect()
    }
}

/// Whether what `after` shows stood next to what `before` does, on one line.
pub(super) fn stood_beside(before: &Piece, after: &Piece) -> bool {
    let both = before.kept().zip(after.kept());
    both.is_some_and(|(before, after)| {
        before.line == after.line && before.ranks.end == after.ranks.start
    })
}

/// Whether `c` is a space as wide as those between two words.
fn is_plain(c: char) -> bool {
    matches!(c, ' ' | '\u{A0}' | '\t')
}
