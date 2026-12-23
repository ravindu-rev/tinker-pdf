//! A paragraph's new text laid out in its box: from the first line an edit reaches on,
//! each line as much as the room it has holds, until all that follows stands on lines as
//! it did (`docs/design/text-editing.md`, "The lines").

use std::collections::{BTreeMap, VecDeque};
use std::ops::Range;
use std::rc::Rc;

use tinker_pdf_content::text::FLUSH_EMS;
use tinker_pdf_shape::bidi;

use super::edges::middle;
use super::lines::{Atom, Breaker};
use super::paragraph::Found;
use super::pieces::{stood_beside, Apart, Body, Kept, Kind, Piece, Pieces};
use super::setting::{Set, Share};
use super::shaped::Styles;
use super::stretch::Stood;
use super::words::Was;
use super::{EditError, Paragraph};
use crate::Alignment;

/// How far something is moved that is not to be seen to be, in ems: what working out
/// where it stands leaves.
const STILL_EMS: f64 = 1e-6;

/// Where a paragraph's new text has what shows it stand.
pub(super) struct Laid {
    /// Each glyph of each line of the paragraph, by its place on it; `None` for one that
    /// is shown no more.
    pub(super) glyphs: Vec<Vec<Option<Moved>>>,
    /// What is set anew.
    pub(super) puts: Vec<Put>,
    /// What of it other fonts than the run's own show, by the run, and the size each run
    /// that shows any of it selects those at.
    pub(super) shares: BTreeMap<usize, Vec<Share>>,
    pub(super) sizes: BTreeMap<usize, f64>,
}

/// Where a glyph goes, or a text begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Moved {
    /// How far, in the page's default user space.
    pub(super) by: (f64, f64),
    /// The line it is on then, and where along that it begins.
    pub(super) line: usize,
    pub(super) at: f64,
}

/// A text set anew.
pub(super) struct Put {
    /// The glyph it is placed by, of the run that shows it, and how far from where that
    /// stands it begins.
    pub(super) beside: Stood,
    pub(super) to: Moved,
    pub(super) set: Rc<Set>,
}

/// What of a line of a paragraph stands where all of them do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    /// Where it begins.
    Start,
    End,
    Middle,
}

/// Where a piece begins on its line.
#[derive(Clone, Copy, Debug)]
enum Place {
    /// As far on from where it stood.
    On(f64),
    At(f64),
}

/// What a line may hold, from a piece on, as the layout crate's line breaking has it.
struct Atoms {
    /// The next piece, and where what is before it ends.
    at: usize,
    pen: f64,
    /// The last to be seen, and what stands between that and the next.
    last: Option<usize>,
    between: Vec<usize>,
    /// Each with the piece that is next after it.
    ready: VecDeque<(Atom, usize)>,
    is_done: bool,
}

impl Atoms {
    fn next(&mut self, pieces: &mut Pieces<'_, '_>) -> Result<Option<(Atom, usize)>, EditError> {
        while self.ready.is_empty() && !self.is_done {
            let at = self.at;
            let Some(piece) = pieces.get(at)?.cloned() else {
                self.is_done = true;
                break;
            };
            self.at += 1;
            let mut ended = piece.ended;
            match piece.kind {
                Kind::End => self.is_done = true,
                Kind::Blank | Kind::Hyphen if self.last.is_some() => self.between.push(at),
                Kind::Hyphen => {}
                Kind::Ink | Kind::Blank => {
                    let mut apart = 0.0;
                    if let Some(last) = self.last {
                        let gap = match pieces.apart(last, &self.between, at) {
                            Apart::Still(distance) | Apart::By(distance) => distance,
                            Apart::Until(until, least) => least.max(until - self.pen),
                        };
                        self.pen += gap;
                        let before = std::iter::once(last).chain(self.between.iter().copied());
                        let mut before = before.filter_map(|at| pieces.made(at));
                        // One that ends in a hyphen says so itself.
                        let ends = before.any(|piece| piece.ends && piece.kind != Kind::Hyphen);
                        match ends {
                            true => self.ready.push_back((Atom::Space(gap), at)),
                            false => apart = gap,
                        }
                    }
                    self.between.clear();
                    let wide = apart + piece.wide;
                    let next = pieces.get(at + 1)?;
                    let hyphen = next.filter(|next| next.kind == Kind::Hyphen && next.ends);
                    let atom = match hyphen {
                        Some(hyphen) => {
                            ended = hyphen.ended;
                            self.between.push(at + 1);
                            self.at += 1;
                            Atom::Parted(wide, hyphen.wide)
                        }
                        None => Atom::Word(wide),
                    };
                    self.ready.push_back((atom, self.at));
                    self.pen += piece.wide;
                    self.last = Some(at);
                }
            }
            self.is_done |= ended.is_some();
        }
        Ok(self.ready.pop_front())
    }
}

/// A paragraph being set anew.
struct Reflow<'s, 't> {
    pieces: Pieces<'s, 't>,
    found: &'s Found,
    breaker: Breaker,
    side: Side,
    /// From where to where its box goes along the lines, as they read.
    room: (f64, f64),
    /// Where a line begins, where one ends and where the middle of one is, unless it has a
    /// place of its own.
    start: f64,
    end: f64,
    middle: f64,
    /// The last of its lines that begins in a place of its own, wherever those before it
    /// end.
    apart: Option<usize>,
    /// An em of it.
    em: f64,
    laid: Laid,
}

/// `text`, which goes as `goes` has it, laid out in the place of `paragraph`, which was
/// read from `found` and whose runs `styles` has; `None` where it is what the paragraph
/// says already.
pub(super) fn laid<'s>(
    paragraph: &'s Paragraph,
    found: &'s Found,
    styles: Styles<'s>,
    text: &str,
    goes: &bidi::Paragraph,
) -> Result<Option<Laid>, EditError> {
    let pieces = Pieces::of(paragraph, found, styles, text, goes);
    let was = |at: usize| {
        let word = pieces.words.get(at)?;
        match word.was {
            Was::Same(at) => Some(at..at + word.of.len()),
            Was::Other(_) => None,
        }
    };
    // As far as it is the same from the beginning, and from where on to the end.
    let (mut head, mut said) = (0, 0);
    while let Some(was) = was(head).filter(|was| was.start == said) {
        (head, said) = (head + 1, was.end);
    }
    if head == pieces.words.len() && said == paragraph.text.len() {
        return Ok(None);
    }
    let (mut tail, mut from) = (pieces.words.len(), paragraph.text.len());
    while let Some(last) = tail.checked_sub(1) {
        let Some(was) = was(last).filter(|was| was.end == from) else {
            break;
        };
        (tail, from) = (last, was.start);
    }
    let mut reflow = Reflow::of(pieces, paragraph, found);
    reflow.lay(said, tail)?;
    let Reflow { pieces, laid, .. } = &mut reflow;
    laid.shares = std::mem::take(&mut pieces.shares);
    for put in &laid.puts {
        let run = put.beside.run;
        if let Some(size) = pieces.size(run) {
            laid.sizes.insert(run, size);
        }
    }
    Ok(Some(reflow.laid))
}

impl<'s, 't> Reflow<'s, 't> {
    fn of(pieces: Pieces<'s, 't>, paragraph: &Paragraph, found: &'s Found) -> Reflow<'s, 't> {
        let frame = &found.frame;
        let side = match frame.alignment {
            _ if pieces.is_from_start() => Side::Start,
            Alignment::Center => Side::Middle,
            _ => Side::End,
        };
        let lines = &pieces.lines;
        let shown = || lines.iter().filter(|line| line.shows.is_some());
        let after = lines.windows(2).filter_map(|pair| match pair {
            [above, own] => own.shows.is_some().then_some((above.is_ended, own.ink)),
            _ => None,
        });
        let after: Vec<(bool, f64)> = after.collect();
        // What goes on from the line before it says so better than what may begin apart.
        let goes_on = after.iter().filter(|(ended, _)| !ended);
        let start = middle(goes_on.map(|(_, ink)| *ink).collect())
            .or_else(|| middle(after.iter().map(|(_, ink)| *ink).collect()))
            .or_else(|| lines.first().map(|first| first.from));
        let end = middle(shown().map(|line| line.to).collect());
        let halfway = middle(shown().map(|line| (line.from + line.to) / 2.0).collect());
        let room = match frame.rtl {
            true => (-frame.to, -frame.from),
            false => (frame.from, frame.to),
        };
        let glyphs = found
            .lines
            .iter()
            .map(|(line, _)| vec![None; line.glyphs.len()]);
        let tall = frame.lines.first().map_or(0.0, |line| line.baseline.tall);
        let mut out = Reflow {
            found,
            breaker: Breaker::of(paragraph.text.len()),
            side,
            room,
            start: start.unwrap_or(room.0),
            end: end.unwrap_or(room.1),
            middle: halfway.unwrap_or((room.0 + room.1) / 2.0),
            apart: None,
            em: if tall > 0.0 { tall } else { 1.0 },
            laid: Laid {
                glyphs: glyphs.collect(),
                puts: Vec::new(),
                shares: BTreeMap::new(),
                sizes: BTreeMap::new(),
            },
            pieces,
        };
        let lines = &out.pieces.lines;
        let apart = (0..lines.len()).rev().find(|at| {
            let above = at.checked_sub(1).and_then(|above| lines.get(above));
            let goes_on = above.is_none_or(|above| !above.is_ended);
            goes_on && lines.get(*at).is_some_and(|line| out.is_apart(line.ink))
        });
        out.apart = apart.filter(|_| side == Side::Start);
        out
    }

    /// Lays out all of it, the first `said` bytes of the paragraph being what it said
    /// already, and the words from `tail` on what it ends with.
    fn lay(&mut self, said: usize, tail: usize) -> Result<(), EditError> {
        // The line before may have room now for what a line began with.
        let (first, word) = self.pieces.begins(said);
        for line in 0..first {
            self.move_line(line, line, 0.0);
        }
        self.pieces.begin(first, word);
        let mut at = 0;
        let mut own = self.pieces.lines.get(first).map(|line| line.from);
        for number in first.. {
            let Some(piece) = self.pieces.get(at)?.cloned() else {
                break;
            };
            if let Some(line) = self.stays(&piece, number, tail) {
                for (on, line) in (number..).zip(line..self.pieces.lines.len()) {
                    self.move_line(line, on, 0.0);
                }
                break;
            }
            let start = own.take().unwrap_or_else(|| self.begins(at, number));
            let (end, hyphen) = self.fill(at, start, self.measure(number, start))?;
            self.place(number, at..end, hyphen, start)?;
            let ended = end.checked_sub(1).and_then(|last| self.pieces.made(last));
            let ended = ended.and_then(|last| last.ended);
            let next = ended.and_then(|line| self.pieces.lines.get(line + 1));
            own = next.map(|next| next.from);
            at = end.max(at + 1);
        }
        Ok(())
    }

    /// Which line of the paragraph the line `number` would be, begun with `piece`, and all
    /// after it as they were too, the words from `tail` on being the ones the paragraph ends
    /// with.
    fn stays(&self, piece: &Piece, number: usize, tail: usize) -> Option<usize> {
        let kept = piece.kept().filter(|_| piece.word >= tail)?;
        let (first, _) = self.pieces.lines.get(kept.line)?.shows?;
        // A line with a place of its own has it by its number.
        let moves = self.apart.is_some_and(|last| last >= kept.line.min(number));
        let stays = kept.line == number || !moves;
        (kept.units.start <= first && stays).then_some(kept.line)
    }

    /// Whether `start` is not where a line begins that has no place of its own.
    fn is_apart(&self, start: f64) -> bool {
        (start - self.start).abs() > FLUSH_EMS * self.em
    }

    /// Where the line `number` begins, with the piece at `at`: where a line of the paragraph
    /// did that has that number and begins with it, or goes on from the one before and has a
    /// place of its own.
    fn begins(&self, at: usize, number: usize) -> f64 {
        let lines = &self.pieces.lines;
        let own = lines.get(number).filter(|line| line.shows.is_some());
        let above = number.checked_sub(1).and_then(|above| lines.get(above));
        let kept = self.pieces.made(at).and_then(Piece::kept);
        let own = own.filter(|line| {
            let first = line.shows.map(|(first, _)| (number, first));
            let same = kept.is_some_and(|kept| Some((kept.line, kept.units.start)) == first);
            let goes_on = above.is_some_and(|above| !above.is_ended);
            same || goes_on && self.is_apart(line.ink)
        });
        own.map_or(self.start, |line| line.ink)
    }

    /// How wide the line `number` may be, which begins at `start` where that is what is
    /// known of it.
    fn measure(&self, number: usize, start: f64) -> f64 {
        let (from, to) = self.room;
        let own = self.pieces.lines.get(number);
        match self.side {
            Side::Start => to - start,
            Side::End => own.map_or(self.end, |own| own.to.max(self.end)) - from,
            Side::Middle => {
                let both = 2.0 * (self.middle - from).min(to - self.middle);
                own.map_or(both, |own| both.max(own.to - own.from))
            }
        }
    }

    /// Up to which piece a line goes that begins at `start` with the one at `at` and is
    /// `measure` wide, and whether it ends in a hyphen.
    fn fill(&mut self, at: usize, start: f64, measure: f64) -> Result<(usize, bool), EditError> {
        loop {
            let mut atoms = Atoms {
                at,
                pen: start,
                last: None,
                between: Vec::new(),
                ready: VecDeque::new(),
                is_done: false,
            };
            let mut ends: Vec<usize> = Vec::new();
            let (pieces, em) = (&mut self.pieces, self.em);
            let held = self.breaker.line(measure / em, || {
                let next = atoms.next(pieces)?;
                Ok(next.map(|(atom, end)| {
                    ends.push(end);
                    atom.over(em)
                }))
            })?;
            let end = match held.atoms < ends.len() {
                true => held.atoms.checked_sub(1).and_then(|last| ends.get(last)),
                false => None,
            };
            let end = end.copied().unwrap_or(atoms.at);
            // One that comes out wider than it was thought may not fit.
            if !held.hyphen || self.pieces.hyphenate(end - 1)? {
                return Ok((end, held.hyphen));
            }
        }
    }

    /// Has the pieces `shown` stand on the line `number`, which begins at `start` where that
    /// is what is known of it and ends in the hyphen they end in or shows none.
    fn place(
        &mut self,
        number: usize,
        shown: Range<usize>,
        hyphen: bool,
        start: f64,
    ) -> Result<(), EditError> {
        let end = shown.end;
        let is_kind = |of: &Self, at: usize, kind| {
            let piece = of.pieces.made(at);
            piece.is_some_and(|piece| piece.kind == kind)
        };
        let is_ink = |at: &usize| {
            is_kind(self, *at, Kind::Ink)
                || hyphen && at + 1 == end && is_kind(self, *at, Kind::Hyphen)
        };
        let last = shown.clone().rev().find(is_ink);
        let split = last.map_or(shown.start, |last| last + 1);
        let on_line = (shown.start..split)
            .filter(|at| is_ink(at) || is_kind(self, *at, Kind::Blank))
            .collect::<Vec<usize>>();
        let after = (split..end).filter(|at| is_kind(self, *at, Kind::Blank));
        let after: Vec<usize> = after.collect();
        for at in &on_line {
            self.pieces.space(*at)?;
        }

        // A line that has all one had, and no more, is that line.
        if let Some(line) = self.as_it_was(&on_line) {
            let own = self.pieces.made(shown.start).and_then(Piece::kept);
            let off = own.map_or(0.0, |own| start - own.from);
            let still = self.side != Side::Start || off.abs() <= FLUSH_EMS * self.em;
            let off = if still { 0.0 } else { off };
            self.move_line(line, number, off);
            let last = on_line.last().map(|at| (*at, Place::On(off)));
            let hangs = self.hang(last, start, &after);
            let is_new = |(at, _): &(usize, Place)| {
                let kept = self.pieces.made(*at).and_then(Piece::kept);
                kept.is_none_or(|kept| kept.line != line)
            };
            let hangs = hangs.into_iter().filter(is_new).collect();
            self.set_down(hangs, number);
            return Ok(());
        }
        let until = self.pieces.made(end - 1).map_or(0, |last| last.of.end);
        let order = self.pieces.in_order(&on_line, until);
        let (stands, to) = self.stand(&order, start);
        // Inside the box, where that has the room for it.
        let wide = to - start;
        let inside = |begins: f64| begins.min(self.room.1 - wide).max(self.room.0);
        let begins = match self.side {
            Side::Start => start,
            Side::End if wide > self.room.1 - self.room.0 => self.end - wide,
            Side::End => inside(self.ends(last, number) - wide),
            Side::Middle if wide > self.room.1 - self.room.0 => self.middle - wide / 2.0,
            Side::Middle => inside(self.middle - wide / 2.0),
        };
        let mut stands = match self.side {
            Side::Start => stands,
            _ => self.stand(&order, begins).0,
        };
        let hangs = self.hang(stands.last().copied(), begins, &after);
        stands.extend(hangs);
        self.set_down(stands, number);
        Ok(())
    }

    /// Where the line `number` ends, with the piece at `last`.
    fn ends(&self, last: Option<usize>, number: usize) -> f64 {
        let kept = last.and_then(|last| self.pieces.made(last)?.kept());
        let own = self.pieces.lines.get(number).filter(|line| {
            let last = line.shows.map(|(_, last)| (number, last + 1));
            kept.is_some_and(|kept| Some((kept.line, kept.units.end)) == last)
        });
        own.map_or(self.end, |line| line.to)
    }

    /// The line of the paragraph the pieces `shown` are all of, where they are one.
    fn as_it_was(&self, shown: &[usize]) -> Option<usize> {
        let kept = |at: &usize| self.pieces.made(*at).and_then(Piece::kept);
        let (first, last) = (kept(shown.first()?)?, kept(shown.last()?)?);
        let (begin, end) = self.pieces.lines.get(first.line)?.shows?;
        let goes_on = shown.windows(2).all(|pair| match pair {
            [before, after] => kept(before)
                .zip(kept(after))
                .is_some_and(|(before, after)| {
                    before.line == after.line && before.units.end == after.units.start
                }),
            _ => false,
        });
        let whole = first.units.start <= begin && last.units.end == end + 1;
        (goes_on && whole).then_some(first.line)
    }

    /// Where the pieces `order`, as they stand on a line that begins at `start`, are to
    /// begin, and where the last ends.
    fn stand(&self, order: &[usize], start: f64) -> (Vec<(usize, Place)>, f64) {
        let mut out: Vec<(usize, Place)> = Vec::with_capacity(order.len());
        let mut last: Option<(usize, Place)> = None;
        let mut between: Vec<usize> = Vec::new();
        for at in order {
            let Some(piece) = self.pieces.made(*at) else {
                continue;
            };
            let Some((before, place)) = last else {
                let place = self.at(piece, start);
                last = Some((*at, place));
                out.push((*at, place));
                continue;
            };
            if piece.kind == Kind::Blank {
                between.push(*at);
                continue;
            }
            let (_, end) = self.room_of(before, place);
            let place = match (self.pieces.apart(before, &between, *at), place) {
                (Apart::Still(_), Place::On(by)) => Place::On(by),
                (Apart::Still(apart) | Apart::By(apart), _) => self.at(piece, end + apart),
                (Apart::Until(until, least), _) => self.at(piece, until.max(end + least)),
            };
            out.append(&mut self.hang(last, start, &between));
            between.clear();
            last = Some((*at, place));
            out.push((*at, place));
        }
        let end = last.map_or(start, |(at, place)| self.room_of(at, place).1);
        (out, end)
    }

    /// Where the white space `blanks` stands after the piece `last`, or at `start` where
    /// nothing does.
    fn hang(
        &self,
        mut last: Option<(usize, Place)>,
        start: f64,
        blanks: &[usize],
    ) -> Vec<(usize, Place)> {
        let mut out = Vec::with_capacity(blanks.len());
        for at in blanks {
            let Some(piece) = self.pieces.made(*at) else {
                continue;
            };
            let before = last.and_then(|(at, place)| Some((at, self.pieces.made(at)?, place)));
            let place = match before {
                Some((_, before, Place::On(by))) if stood_beside(before, piece) => Place::On(by),
                Some((at, before, place)) => {
                    let (_, end) = self.room_of(at, place);
                    self.at(piece, end + before.spacing)
                }
                None => self.at(piece, start),
            };
            last = Some((*at, place));
            out.push((*at, place));
        }
        out
    }

    /// The place that has `piece` begin at `begins`.
    fn at(&self, piece: &Piece, begins: f64) -> Place {
        piece.kept().map_or(Place::At(begins), |kept| {
            let by = begins - kept.from;
            let still = by.abs() <= STILL_EMS * self.em;
            Place::On(if still { 0.0 } else { by })
        })
    }

    /// From where to where the piece at `at` stands, placed at `place`.
    fn room_of(&self, at: usize, place: Place) -> (f64, f64) {
        let Some(piece) = self.pieces.made(at) else {
            return (0.0, 0.0);
        };
        match (place, piece.kept()) {
            (Place::On(by), Some(kept)) => (kept.from + by, kept.to + by),
            (Place::On(begins), None) | (Place::At(begins), _) => (begins, begins + piece.wide),
        }
    }

    /// Has what each of `stands` shows stand there, on the line `number`.
    fn set_down(&mut self, stands: Vec<(usize, Place)>, number: usize) {
        for (at, place) in stands {
            let Some(piece) = self.pieces.made(at) else {
                continue;
            };
            let (from, to) = self.room_of(at, place);
            match piece.body.clone() {
                Body::Kept(kept) => {
                    let by = match place {
                        Place::On(by) => by,
                        Place::At(begins) => begins - kept.from,
                    };
                    self.keep(&kept, number, by);
                }
                Body::Set(run, set) => {
                    let begins = if self.found.frame.rtl { -to } else { from };
                    let Some((line, beside)) = self.pieces.anchor(run) else {
                        continue;
                    };
                    let by = self.by(*line, number, begins - beside.from);
                    self.laid.puts.push(Put {
                        beside: *beside,
                        to: Moved {
                            by,
                            line: number,
                            at: begins,
                        },
                        set,
                    });
                }
                Body::Asked(_) | Body::Gap => {}
            }
        }
    }

    /// Moves the glyphs `kept` are to the line `number`, and `by` as far on along it as it
    /// reads.
    fn keep(&mut self, kept: &Kept, number: usize, by: f64) {
        let Some((_, reading)) = self.found.lines.get(kept.line) else {
            return;
        };
        for unit in reading.units.get(kept.units.clone()).unwrap_or_default() {
            for place in unit.glyphs.clone() {
                self.move_glyph(kept.line, place, number, by);
            }
        }
    }

    /// Moves the line `line` of the paragraph, all there is on it, to be the line `number`,
    /// and `by` as far on along it as it reads.
    fn move_line(&mut self, line: usize, number: usize, by: f64) {
        let glyphs = self.laid.glyphs.get(line).map_or(0, Vec::len);
        for place in 0..glyphs {
            self.move_glyph(line, place, number, by);
        }
    }

    fn move_glyph(&mut self, line: usize, place: usize, number: usize, by: f64) {
        let along = if self.found.frame.rtl { -by } else { by };
        let own = self.found.lines.get(line);
        let own = own.and_then(|(line, _)| line.glyphs.get(place));
        let moved = own.map(|own| Moved {
            by: self.by(line, number, along),
            line: number,
            at: own.from + along,
        });
        let glyphs = self.laid.glyphs.get_mut(line);
        if let Some(glyph) = glyphs.and_then(|glyphs| glyphs.get_mut(place)) {
            *glyph = moved;
        }
    }

    /// How far on the page it is from the line `line` to the line `number`, and `along` as
    /// far along that.
    fn by(&self, line: usize, number: usize, along: f64) -> (f64, f64) {
        let lines = &self.found.frame.lines;
        let Some(own) = lines.get(line) else {
            return (0.0, 0.0);
        };
        let across = match number == line {
            true => 0.0,
            false => self.across(number) - own.baseline.across,
        };
        match (along, across) {
            (0.0, 0.0) => (0.0, 0.0),
            by => own.baseline.point(by),
        }
    }

    /// Where the line `number` stands across the lines: where the paragraph's did, and past
    /// its last a leading below the one before.
    fn across(&self, number: usize) -> f64 {
        let frame = &self.found.frame;
        let last = frame.lines.len().saturating_sub(1);
        let on = frame.lines.get(number.min(last));
        let below = number.saturating_sub(last) as f64;
        on.map_or(0.0, |line| line.baseline.across) - below * frame.leading
    }
}
