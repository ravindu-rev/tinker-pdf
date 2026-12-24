//! The text that takes the place of a paragraph's as pieces, each of which a line shows
//! whole or leaves to the next: what stays of the paragraph by the glyphs that show it,
//! and what is new set as the runs it stands for show theirs
//! (`docs/design/text-editing.md`, "The lines").

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::rc::Rc;

use tinker_pdf_shape::bidi::{self, Level};
use tinker_pdf_shape::unicode::default_ignorable;

use super::codes::Lacks;
use super::compared::{Compared, Levels};
use super::edges::{both, Edges, Frame};
use super::paragraph::{ideographic, Found};
use super::setting::{Said, Set, Share, SOFT_HYPHEN, SPACE_EMS};
use super::shaped::Styles;
use super::statements::Parts;
use super::stretch::{Stood, Unit};
use super::text::lacking;
use super::words::{Was, Word};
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

impl Kept {
    /// Whether it stood before `other` on their line.
    pub(super) fn is_before(&self, other: &Kept) -> bool {
        self.ranks.end <= other.ranks.start
    }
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

/// Units of a line, by which line of the paragraph that is and their places on it.
type OnLine = (usize, Range<usize>);

/// White space that no glyph shows, by the glyph that stays and is to be stated with it, the
/// run that shows that and its place there: what stands before it, and after.
pub(super) type Beside = BTreeMap<(usize, usize), [String; 2]>;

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
    /// What of it the paragraph says already, and by which lines.
    pub(super) compared: Compared<'s, 't>,
    /// The levels of what it says now.
    now: Levels,
    silent: Silent,
    /// How far apart two words stand, and what a line of a justified paragraph is filled by.
    space: f64,
    pub(super) fills: Option<Filling<Give>>,
    /// Whether nothing shows the white space between its words.
    gaps: bool,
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
    /// The run that says what no glyph shows of the white space on a line, by the piece that
    /// is, and what the glyphs that stay are stated with of it.
    said_by: BTreeMap<usize, usize>,
    pub(super) beside: Beside,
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
                match unit.stated.filter(|_| unit.is_one) {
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
    /// The new text of what is `compared`, which goes as `goes` has it, in the `styles` of
    /// the paragraph's runs.
    pub(super) fn of(
        compared: Compared<'s, 't>,
        mut styles: Styles<'s>,
        goes: &'t bidi::Paragraph,
    ) -> Pieces<'s, 't> {
        let (paragraph, found, text) = (compared.paragraph, compared.found, compared.text);
        let silent = match text.is_empty() || paragraph.text.is_empty() {
            true => Silent::default(),
            false => Silent::of(found, &compared.stays()),
        };

        let mut anchors: BTreeMap<usize, (usize, Stood)> = BTreeMap::new();
        for (line, (stretch, _)) in found.lines.iter().enumerate() {
            for glyph in &stretch.glyphs {
                anchors.entry(glyph.run).or_insert((line, *glyph));
            }
        }
        let units = found.lines.iter().flat_map(|(_, reading)| &reading.units);
        let mut blanks = units.filter(|unit| unit.is_blank()).peekable();
        let vertical = paragraph.wmode == WritingMode::Vertical;
        let is_none = blanks.peek().is_some() && blanks.all(|unit| unit.glyphs.is_empty());
        let gaps = is_none && !vertical;

        // As far apart as its words are, unless nothing but what they are apart for says
        // so; else as a space of its font has them.
        let first = found.glyphs().next();
        let (em, run) = first.map_or((0.0, 0), |first| (first.em, first.run));
        let space = found.frame.space.filter(|space| *space <= em);
        let space = space.unwrap_or_else(|| {
            let spacing = styles.run(run).map_or(0.0, |(_, state)| {
                let sign = if vertical { -1.0 } else { 1.0 };
                sign * (2.0 * state.char_spacing + state.word_spacing) / state.size
            });
            let wide = styles.setter(run).and_then(|setter| setter.wide(&[' ']));
            let ems = wide.map_or(SPACE_EMS, |wide| wide + spacing);
            em * if ems.is_finite() { ems } else { SPACE_EMS }
        });
        let is_filled = found.frame.alignment == Alignment::Justify;
        Pieces {
            paragraph,
            found,
            styles,
            text,
            said: Said::of(text, goes),
            goes,
            vertical,
            compared,
            now: Levels::of(goes),
            silent,
            space,
            fills: is_filled.then(|| Filling::of(&found.frame, space, em)),
            gaps,
            first: 0,
            made: Vec::new(),
            next: 0,
            anchors,
            hyphens: BTreeMap::new(),
            shares: BTreeMap::new(),
            asked: BTreeMap::new(),
            said_by: BTreeMap::new(),
            beside: Beside::new(),
        }
    }

    /// Whether some of the word at `at`, which is the same, stands at another level than it
    /// did.
    pub(super) fn is_turned(&self, at: usize) -> bool {
        !self.vertical && self.compared.is_turned(at, &self.now)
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
        let first = self.compared.lines.get(line).and_then(|line| line.begins);
        let first = first.and_then(|first| characters.get(first));
        let word = first.and_then(|(byte, _)| self.compared.word_of(*byte));
        match word.filter(|_| line > 0) {
            Some((_, word)) => (line, word),
            None => (0, 0),
        }
    }

    /// Whether what the line `line` of the paragraph shows first begins a word that is the
    /// same.
    fn begins_word(&self, line: usize) -> bool {
        let Some((first, begins)) = self
            .compared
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
        let begins = own.and_then(|(byte, _)| Some((byte, self.compared.word_of(byte)?.0)));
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
                let after = self.compared.lines.first().and_then(|line| {
                    let next = line.shows?.0..=line.shows?.1;
                    let says = |at: &usize| {
                        let unit = self.found.unit((0, *at));
                        unit.is_some_and(|(_, unit)| !unit.text.is_empty() && !unit.is_blank())
                    };
                    let at = next.into_iter().find(says)?;
                    Some(self.compared.room((0, at))?.0)
                });
                last.until = after.filter(|_| self.is_from_start());
            }
            self.made = made;
        }
    }

    /// Whether its lines are held to where they begin.
    pub(super) fn is_from_start(&self) -> bool {
        match self.compared.frame.alignment {
            Alignment::Justify => true,
            Alignment::Left => !self.compared.frame.rtl,
            Alignment::Right => self.compared.frame.rtl,
            Alignment::Center => false,
        }
    }

    /// The piece at `at`, where there are so many.
    pub(super) fn get(&mut self, at: usize) -> Result<Option<&Piece>, EditError> {
        while self.made.len() <= at && self.next < self.compared.words.len() {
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
        if let Some(run) = self.said_by.get(&at) {
            out.add(Some(*run), says);
            return out;
        }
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

    /// Has the white space among the pieces `pieces`, all that is on a line, which no glyph
    /// shows and only a text stated for others would say be stated with what stands before
    /// it there, or after it where nothing does (14.9.4).
    pub(super) fn state(&mut self, pieces: Range<usize>) {
        let (mut first, mut before) = (Vec::new(), None);
        for at in pieces {
            let Some(piece) = self.made.get(at) else {
                continue;
            };
            let units = |kept: &Kept| {
                let line = self.found.lines.get(kept.line);
                let units = line.and_then(|(_, reading)| reading.units.get(kept.units.clone()));
                units.unwrap_or_default()
            };
            let (is_gap, says) = match &piece.body {
                Body::Set(_, set) => (set.is_gap(), !set.is_gap()),
                Body::Kept(kept) => {
                    let is_gap = |unit: &Unit| unit.glyphs.is_empty() && unit.stated.is_some();
                    let says = |unit: &Unit| !unit.glyphs.is_empty() && !unit.text.is_empty();
                    (units(kept).iter().all(is_gap), units(kept).iter().any(says))
                }
                Body::Asked(_) | Body::Gap => (false, false),
            };
            if says {
                for gap in std::mem::take(&mut first).into_iter().rev() {
                    self.state_with(gap, at, false);
                }
                before = Some(at);
            } else if is_gap {
                match before {
                    Some(before) => self.state_with(at, before, true),
                    None => first.push(at),
                }
            }
        }
    }

    /// Has what the piece at `at` shows be stated with the white space `gap` is, after it or
    /// before it.
    fn state_with(&mut self, gap: usize, at: usize, is_after: bool) {
        let says = self.made.get(gap);
        let says = says.and_then(|gap| self.text.get(gap.of.clone()));
        let says = says.unwrap_or_default();
        let run = match self.made.get_mut(at).map(|piece| &mut piece.body) {
            Some(Body::Set(run, set)) => {
                *set = Rc::new(set.saying(says, is_after));
                *run
            }
            Some(Body::Kept(kept)) => {
                let Some((stretch, reading)) = self.found.lines.get(kept.line) else {
                    return;
                };
                let units = reading.units.get(kept.units.clone()).unwrap_or_default();
                let mut ends = units.iter().filter_map(|unit| stretch.saying(unit));
                let beside = match is_after {
                    true => ends.next_back().map(|(_, last)| last),
                    false => ends.next().map(|(first, _)| first),
                };
                let Some(Stood { run, glyph, .. }) = beside else {
                    return;
                };
                let [before, after] = self.beside.entry((*run, *glyph)).or_default();
                match is_after {
                    true => after.push_str(says),
                    false => before.insert_str(0, says),
                }
                *run
            }
            _ => return,
        };
        self.said_by.insert(gap, run);
    }

    /// What there is to see of the piece at `at`, as a reader has it: nothing of white space
    /// that no glyph shows, nor of a hyphen no line `ends` in.
    pub(super) fn shows(&self, at: usize, ends: bool) -> String {
        let piece = self.made.get(at);
        let Some(piece) = piece.filter(|piece| piece.kind != Kind::Hyphen || ends) else {
            return String::new();
        };
        match &piece.body {
            Body::Kept(kept) => {
                let units = self.found.lines.get(kept.line);
                let units = units.and_then(|(_, reading)| reading.units.get(kept.units.clone()));
                let shown = units.unwrap_or_default().iter();
                let shown = shown.filter(|unit| !unit.glyphs.is_empty());
                shown.map(|unit| &*unit.text).collect()
            }
            Body::Set(..) if piece.kind == Kind::Hyphen => "-".to_owned(),
            Body::Set(..) => self.text_of(at, ends).to_owned(),
            Body::Asked(_) | Body::Gap => String::new(),
        }
    }

    /// What the piece at `at` has of the text: a hyphen only where a line `ends` in it, and
    /// never what ends a line.
    pub(super) fn text_of(&self, at: usize, ends: bool) -> &'t str {
        let piece = self.made.get(at).filter(|piece| match piece.kind {
            Kind::Hyphen => ends,
            Kind::End => false,
            Kind::Ink | Kind::Blank => true,
        });
        let of = piece.and_then(|piece| self.text.get(piece.of.clone()));
        of.unwrap_or_default()
    }

    /// Where in what the paragraph says `piece`, of a word it has already, begins.
    fn was(&self, piece: &Piece) -> Option<usize> {
        let word = self.compared.words.get(piece.word)?;
        match word.was {
            Was::Same(was) => Some(was + piece.of.start.checked_sub(word.of.start)?),
            Was::Other(_) => None,
        }
    }

    /// What the paragraph says before the word at `word`, and what it does from the piece at
    /// `at` on, both of which it has already.
    pub(super) fn before(&self, word: usize) -> Parts {
        let was = self.compared.words.get(word).map(|word| &word.was);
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
        self.compared.is_blank(at) || !self.compared.is_blank(at + 1)
    }

    /// Makes pieces of the next word, and of those drawn as one with it.
    fn make(&mut self) -> Result<(), EditError> {
        let begin = self.next;
        let goes_on = |at: usize| match self.compared.words.get(at).map(|word| &word.was) {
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
                            let end = self
                                .compared
                                .words
                                .get(end - 1)
                                .map_or(0, |word| word.of.end);
                            self.show(&mut made, (*line, unit), end..end);
                        }
                    }
                }
                self.made.append(&mut made);
            }
        }
        self.next = end;
        let ended = (begin..end)
            .rev()
            .find_map(|word| self.compared.ended.get(&word));
        let (ended, ends) = (ended.copied(), self.may_end(end - 1));
        if let Some(last) = self.made.last_mut() {
            (last.ends, last.ended) = (ends, ended);
        }
        if end == self.compared.words.len() && !self.silent.last.is_empty() {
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
        let words = self.compared.words.get(words).unwrap_or_default();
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
        let (first, last) = (
            self.compared.words.get(words.start)?,
            self.compared.words.get(words.end - 1)?,
        );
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
            let by = level(self.now.at(bytes.start)) - level(self.compared.was.at(*byte));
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
        let line = self.compared.lines.get(line);
        line.is_some_and(|line| line.hyphen == Some(unit))
    }

    /// Has `out` go on with the unit at `at` of the paragraph, which says the bytes `of`:
    /// by the last piece of it, where the two go together.
    fn show(&self, out: &mut Vec<Piece>, at: (usize, usize), of: Range<usize>) {
        let (line, unit) = at;
        let (Some((stretch, says)), Some(on)) =
            (self.found.unit(at), self.compared.lines.get(line))
        else {
            return;
        };
        if line < self.first {
            return;
        }
        let Some(rank) = on.order.rank(unit) else {
            return;
        };
        let (from, to) = self.compared.room(at).unwrap_or((on.ink, on.ink));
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
                    if to > kept.to || self.compared.frame.rtl {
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
        let line = self.compared.lines.get(kept.line)?;
        if !line.is_even || !self.is_from_start() {
            return None;
        }
        let at = |rank: usize| {
            let at = line.order.unit(rank)?;
            let (_, unit) = self.found.unit((kept.line, at))?;
            if unit.is_blank() {
                return None;
            }
            self.compared.room((kept.line, at))
        };
        let before = at(kept.ranks.start.checked_sub(1)?)?;
        let after = at(kept.ranks.end)?;
        let edges = self.compared.frame.lines.get(kept.line)?;
        // Every space of a line that is filled may be wide.
        let usual = edges.space.filter(|_| self.fills.is_some());
        let usual = usual.map_or(piece.apart, |space| space.max(piece.apart));
        (after.0 - before.1 > usual + edges.baseline.tall).then_some(after.0)
    }

    /// How far from what stood before it `piece` stands, which says nothing.
    fn off(&self, piece: &Piece) -> Option<f64> {
        let kept = piece.kept().filter(|_| piece.of.is_empty())?;
        let line = self.compared.lines.get(kept.line)?;
        let before = line.order.unit(kept.ranks.start.checked_sub(1)?)?;
        let (_, to) = self.compared.room((kept.line, before))?;
        Some(kept.from - to)
    }

    /// Makes pieces of the word at `word` as no glyphs of the paragraph show it.
    fn anew(&mut self, word: usize) -> Result<(), EditError> {
        let Some(Word { of: whole, was }) = self.compared.words.get(word).cloned() else {
            return Ok(());
        };
        let is = self.text.get(whole.clone()).unwrap_or_default();
        if self.compared.is_end(word) {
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
                let mut pieces = match kind {
                    Kind::Hyphen => vec![Piece {
                        wide: self.hyphen(run),
                        ..self.piece(of, kind, Body::Asked(run))
                    }],
                    Kind::Blank => vec![self.blank(run, &whole, of)?],
                    _ => self.ink(run, &whole, &of)?,
                };
                self.made.append(&mut pieces);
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

    /// The bytes `of` of the text, of the word `word`, which there is to see something of, as
    /// the run at `run` shows its own: each in the font of the paragraph that it is to be in.
    fn ink(
        &mut self,
        run: usize,
        word: &Range<usize>,
        of: &Range<usize>,
    ) -> Result<Vec<Piece>, EditError> {
        let turns = self.piece(of.clone(), Kind::Ink, Body::Gap).level.is_rtl();
        let parts = self.styles.shown_by(&self.said, run, word, of, turns);
        let parts = parts.into_iter();
        let parts = parts.map(|(font, of)| self.set(run, font, word, of, Kind::Ink));
        parts.collect()
    }

    /// The white space `of`, of the word `word`, as the run at `run` shows its own: by nothing,
    /// where the paragraph has none that shows and neither has the run's font.
    fn blank(
        &mut self,
        run: usize,
        word: &Range<usize>,
        of: Range<usize>,
    ) -> Result<Piece, EditError> {
        let says = self.text.get(of.clone()).unwrap_or_default();
        let own = self.piece(of.clone(), Kind::Blank, Body::Gap);
        let object = self.object(run);
        let setter = self.styles.setter(run);
        let setter = setter.ok_or(EditError::PartlyRead { object })?;
        let gap = self.gaps && says.chars().all(|c| c == ' ');
        if gap && setter.wide(&[' ']).is_none() {
            let count = says.chars().count();
            let apart = count as f64 * self.space;
            return Ok(Piece {
                wide: apart,
                apart,
                spaces: count,
                ..own
            });
        }
        let turns = own.level.is_rtl();
        let shown = self.styles.shown_by(&self.said, run, word, &of, turns);
        // As the first of it is.
        let font = shown.first().and_then(|(font, _)| *font);
        self.set(run, font, word, of, Kind::Blank)
    }

    /// The bytes `of` of the text, of the word `word`, set as the run at `run` shows its own,
    /// in the font of the paragraph at `font` where there is one.
    fn set(
        &mut self,
        run: usize,
        font: Option<usize>,
        word: &Range<usize>,
        of: Range<usize>,
        kind: Kind,
    ) -> Result<Piece, EditError> {
        let says = self.text.get(of.clone()).unwrap_or_default();
        let count = says.chars().count();
        let plain = says.chars().filter(|c| is_plain(*c)).count();
        let own = self.piece(of.clone(), kind, Body::Gap);
        let object = self.object(run);
        let setter = self.styles.setter_in(run, font);
        let setter = setter.ok_or(EditError::PartlyRead { object })?;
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

    /// From where to where each glyph of `set` is, which the run at `run` shows, from where
    /// it begins.
    pub(super) fn spans(&self, run: usize, set: &Set) -> Vec<(f64, f64)> {
        let em = self.em(run);
        let spans = self.styles.run(run);
        let spans = spans.map_or_else(Vec::new, |(_, state)| set.spans(state, self.vertical));
        spans
            .into_iter()
            .map(|(from, to)| (from * em, to * em))
            .collect()
    }

    /// How long an em of the run at `run` is.
    fn em(&self, run: usize) -> f64 {
        self.anchors.get(&run).map_or(0.0, |(_, stood)| stood.em)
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
        let font = self.styles.hyphen_in(run);
        let setter = self.styles.setter_in(run, font);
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
        let font = self.styles.hyphen_in(run);
        let Some(setter) = self.styles.setter_in(run, font) else {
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
            let own = self.blank(run, &piece.of, piece.of.clone())?;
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
        let spacing = match self.compared.frame.rtl {
            true => last.spacing,
            false => first.spacing,
        };
        let gives = self.gives(a, between, b);
        let tracking = self.compared.frame.tracking.filter(|_| gives.places > 0);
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
        let Some((fills, line)) = fills.zip(self.compared.frame.lines.get(first.line)) else {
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
        let line = self.goes.line(self.now.place(begin)..self.now.before(end));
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
        if self.compared.frame.rtl {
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
