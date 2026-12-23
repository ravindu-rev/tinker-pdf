//! A paragraph's new text laid out in its box: from the first line an edit reaches on,
//! each line as much as the room it has holds, until all that follows stands on lines as
//! it did (`docs/design/text-editing.md`, "The lines").

use std::collections::{BTreeMap, VecDeque};
use std::ops::Range;
use std::rc::Rc;

use tinker_pdf_content::text::FLUSH_EMS;

use super::compared::Compared;
use super::edges::{middle, KERNED_EMS, TRACKED_EMS};
use super::lines::{Atom, Breaker};
use super::paragraph::Found;
use super::pieces::{stood_beside, Apart, Beside, Body, Filling, Kept, Kind, Piece, Pieces};
use super::room::{Room, GIVE_EMS};
use super::setting::{Set, Share};
use super::shaped::Styles;
use super::statements::Parts;
use super::stretch::Stood;
use super::{EditError, PageObjects, Paragraph};
use crate::{Alignment, Quad};

/// How far something is moved that is not to be seen to be, in ems: what working out
/// where it stands leaves.
const STILL_EMS: f64 = 1e-6;

/// How much more of what it adds a space may be stretched by than drawn in, and be as far
/// from what it is by itself: as one of a third of an em may be stretched by a sixth of one
/// and drawn in by a ninth.
const STRETCHED: f64 = 1.5;

/// Where a paragraph's new text has what shows it stand.
pub(super) struct Laid {
    /// Each glyph of each line of the paragraph, by its place on it; `None` for one that
    /// is shown no more.
    pub(super) glyphs: Vec<Vec<Option<Moved>>>,
    /// What is set anew, and what glyphs that stay are to be stated with.
    pub(super) puts: Vec<Put>,
    pub(super) beside: Beside,
    /// What it reads as then, the lines of it that are set anew, and what those say that
    /// stand outside of the room there is.
    pub(super) says: Parts,
    pub(super) lines: Vec<Line>,
    pub(super) outside: Vec<String>,
    /// Whether it goes from the right.
    pub(super) rtl: bool,
    /// What of it other fonts than the run's own show, by the run, and the size each run
    /// that shows any of it selects those at.
    pub(super) shares: BTreeMap<usize, Vec<Share>>,
    pub(super) sizes: BTreeMap<usize, f64>,
}

/// A line of a paragraph as it is set now.
#[derive(Clone, Debug)]
pub(super) struct Line {
    pub(super) number: usize,
    /// What there is to see of what it says, as a reader has that, and all it says.
    pub(super) shows: String,
    pub(super) says: String,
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
    /// The glyph it is placed by, of the run that shows it, how far from where that stands
    /// it begins, how much of the line it takes up, and which of that each of its glyphs.
    pub(super) beside: Stood,
    pub(super) to: Moved,
    pub(super) wide: f64,
    pub(super) spans: Vec<(f64, f64)>,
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

/// What is added to each space of a line, and to each place it could end at beside an
/// ideograph, for it to end where the others do.
#[derive(Clone, Copy, Debug)]
struct Added {
    each: Filling<f64>,
    /// The place among those of the line of the last piece that stands where it does
    /// whatever is before it.
    after: usize,
}

/// The pieces of a line where they are to begin, in the order they stand.
struct Stands {
    pieces: Vec<(usize, Place)>,
    /// Where the last of them to be seen ends.
    to: f64,
    /// What the line could be filled by after the last piece that stands where it does
    /// whatever is before it, and the place of that among those of the line.
    gives: Filling<usize>,
    after: usize,
}

/// The pieces a line has something to see of up to the last there is, and the white space
/// after it.
struct Shown {
    on: Vec<usize>,
    after: Vec<usize>,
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
    /// Whether the line is set as tight as any of the paragraph.
    is_tight: bool,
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
                        let gives = pieces.gives(last, &self.between, at);
                        let less = pieces.fills.filter(|_| self.is_tight).map_or(0.0, |fills| {
                            fills.sum(gives, |give| give.usual - give.least)
                        });
                        let gap = match pieces.apart(last, &self.between, at) {
                            Apart::Still(distance) | Apart::By(distance) => distance - less,
                            Apart::Until(until, least) => (least - less).max(until - self.pen),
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
                    let hyphen = next.filter(|next| next.is_hyphen());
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
    room: Room,
    /// From where to where a line may go: the last one there was room for.
    reach: (f64, f64),
    /// Where a line begins, where one ends, that is filled or held to its end, and where the
    /// middle of one is, unless it has a place of its own.
    start: f64,
    end: f64,
    middle: f64,
    /// The last of its lines that begins in a place of its own, wherever those before it
    /// end.
    apart: Option<usize>,
    /// An em of it.
    em: f64,
    /// Whether each line is to hold what it does set as tight as any of the paragraph.
    is_tight: bool,
    laid: Laid,
}

/// What a paragraph is to say, and what more room there is for that than the box it has.
#[derive(Clone, Copy, Debug)]
pub(super) struct Asked<'t> {
    pub(super) text: &'t str,
    pub(super) area: Option<&'t Quad>,
    /// Whether its lines are to be as few as there may be.
    pub(super) is_tight: bool,
}

/// What is `asked` laid out in the place of `paragraph` of `page`, which was read from `found`
/// and whose runs `styles` has; `None` where it is what the paragraph says already.
pub(super) fn laid<'s>(
    page: &PageObjects,
    paragraph: &'s Paragraph,
    found: &'s Found,
    styles: Styles<'s>,
    asked: &Asked<'_>,
) -> Result<Option<Laid>, EditError> {
    let text = asked.text;
    let compared = Compared::of(page, paragraph, found, text);
    let words = compared.words.len();
    // As far as it is the same from the beginning, and from where on to the end.
    let (mut head, mut said) = (0, 0);
    while let Some(was) = compared.same(head).filter(|was| was.start == said) {
        (head, said) = (head + 1, was.end);
    }
    if head == words && said == paragraph.text.len() {
        return Ok(None);
    }
    let (mut tail, mut from) = (words, paragraph.text.len());
    while let Some(last) = tail.checked_sub(1) {
        let Some(was) = compared.same(last).filter(|was| was.end == from) else {
            break;
        };
        (tail, from) = (last, was.start);
    }
    // What is the same and goes another way now, for what is beside it, does not stand as it
    // did either.
    let goes = compared.goes();
    let pieces = Pieces::of(compared, styles, &goes);
    if let Some(turned) = (0..head).find(|at| pieces.is_turned(*at)) {
        said = pieces.compared.same(turned).map_or(0, |was| was.start);
    }
    if let Some(turned) = (tail..words).rev().find(|at| pieces.is_turned(*at)) {
        tail = turned + 1;
    }
    let mut reflow = Reflow::of(pieces, found, asked);
    reflow.lay(said, tail)?;
    let Reflow { pieces, laid, .. } = &mut reflow;
    laid.shares = std::mem::take(&mut pieces.shares);
    laid.beside = std::mem::take(&mut pieces.beside);
    for put in &laid.puts {
        let run = put.beside.run;
        if let Some(size) = pieces.size(run) {
            laid.sizes.insert(run, size);
        }
    }
    Ok(Some(reflow.laid))
}

impl<'s, 't> Reflow<'s, 't> {
    fn of(pieces: Pieces<'s, 't>, found: &'s Found, asked: &Asked<'_>) -> Reflow<'s, 't> {
        let frame = &pieces.compared.frame;
        let side = match frame.alignment {
            _ if pieces.is_from_start() => Side::Start,
            Alignment::Center => Side::Middle,
            _ => Side::End,
        };
        let lines = &pieces.compared.lines;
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
        // Of those that are filled, where any is.
        let filled = lines
            .iter()
            .enumerate()
            .filter(|(at, line)| pieces.fills.is_some() && at + 1 < lines.len() && !line.is_ended);
        let filled = filled.filter(|(_, line)| line.shows.is_some());
        let end = middle(filled.map(|(_, line)| line.to).collect())
            .or_else(|| middle(shown().map(|line| line.to).collect()));
        let halfway = middle(shown().map(|line| (line.from + line.to) / 2.0).collect());
        let room = Room::of(found, frame, lines, asked.area);
        let glyphs = found
            .lines
            .iter()
            .map(|(line, _)| vec![None; line.glyphs.len()]);
        let tall = frame.lines.first().map_or(0.0, |line| line.baseline.tall);
        let mut out = Reflow {
            found,
            breaker: Breaker::of(pieces.compared.paragraph.text.len()),
            side,
            start: start.unwrap_or(room.own.0),
            end: end.unwrap_or(room.own.1),
            middle: halfway.unwrap_or((room.own.0 + room.own.1) / 2.0),
            reach: room.own,
            room,
            apart: None,
            em: if tall > 0.0 { tall } else { 1.0 },
            is_tight: asked.is_tight,
            laid: Laid {
                glyphs: glyphs.collect(),
                puts: Vec::new(),
                beside: Beside::new(),
                says: Parts::default(),
                lines: Vec::new(),
                outside: Vec::new(),
                rtl: frame.rtl,
                shares: BTreeMap::new(),
                sizes: BTreeMap::new(),
            },
            pieces,
        };
        let lines = &out.pieces.compared.lines;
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
        self.laid.says = self.pieces.before(word);
        self.pieces.begin(first, word);
        let mut at = 0;
        let mut own = self.pieces.compared.lines.get(first).map(|line| line.from);
        for number in first.. {
            let Some(piece) = self.pieces.get(at)?.cloned() else {
                break;
            };
            if let Some(line) = self.stays(&piece, number, tail) {
                for (on, line) in (number..).zip(line..self.pieces.compared.lines.len()) {
                    self.move_line(line, on, 0.0);
                    let own = self.pieces.compared.lines.get(line);
                    let own = own.filter(|own| own.shows.is_some());
                    if own.is_some_and(|own| self.is_outside(on, (own.from, own.to))) {
                        let says = self.pieces.compared.paragraph.lines.get(line);
                        let says = says.map_or("", |line| line.text.trim_end());
                        self.laid.outside.push(says.to_owned());
                    }
                }
                self.laid.says.append(self.pieces.after(at));
                break;
            }
            self.reach = self.reached(number).unwrap_or(self.reach);
            let start = own.take().unwrap_or_else(|| self.begins(at, number));
            let (end, hyphen) = self.holds(at, number, start, tail)?;
            let stands = self.place(number, at..end, hyphen, start)?;
            let mut line = Line {
                number,
                shows: String::new(),
                says: String::new(),
            };
            // Up to where there is something to see of it.
            let mut seen = 0;
            for on in at..end {
                let ends = hyphen && on + 1 == end;
                let shows = self.pieces.shows(on, ends);
                line.says.push_str(self.pieces.text_of(on, ends));
                if !shows.is_empty() {
                    seen = line.says.len();
                }
                line.shows.push_str(&shows);
                self.laid.says.append(self.pieces.says(on, ends));
            }
            line.says.truncate(seen);
            if stands.is_some_and(|stands| self.is_outside(number, stands)) {
                self.laid.outside.push(line.says.trim_end().to_owned());
            }
            self.laid.lines.push(line);
            let ended = end.checked_sub(1).and_then(|last| self.pieces.made(last));
            let ended = ended.and_then(|last| last.ended);
            let next = ended.and_then(|line| self.pieces.compared.lines.get(line + 1));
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
        let (first, _) = self.pieces.compared.lines.get(kept.line)?.shows?;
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
        let lines = &self.pieces.compared.lines;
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

    /// From where to where across the lines the em box of the line `number` goes.
    fn strip(&self, number: usize) -> (f64, f64) {
        let lines = &self.pieces.compared.frame.lines;
        let on = lines.get(number).or(lines.last());
        on.map_or((0.0, 0.0), |on| {
            let below = self.across(number) - on.baseline.across;
            let (under, over) = on.across();
            (under + below, over + below)
        })
    }

    /// Whether what goes from `from` to `to` on the line `number` has no room there.
    fn is_outside(&self, number: usize, (from, to): (f64, f64)) -> bool {
        let give = GIVE_EMS * self.em;
        let room = self.room.of_line(number, self.strip(number));
        !room.is_some_and(|room| from >= room.0 - give && to <= room.1 + give)
    }

    /// From where to where the line `number` may go: as far as there is room for it, and no
    /// further than the paragraph's own lines could have for the words on them to be those;
    /// `None` where there is none for a line that stands where they do.
    fn reached(&self, number: usize) -> Option<(f64, f64)> {
        let (own, spare) = (self.room.own, &self.room.spare);
        let stands = match self.side {
            Side::Start => self.start,
            Side::End => self.end,
            Side::Middle => self.middle,
        };
        let give = GIVE_EMS * self.em;
        let has = |room: &(f64, f64)| stands >= room.0 - give && stands <= room.1 + give;
        let room = self.room.of_line(number, self.strip(number));
        let (from, to) = room.filter(has)?;
        Some(match self.side {
            Side::Start => (from, to.min(own.1.max(spare.ends))),
            Side::End => (from.max(own.0.min(spare.begins)), to),
            Side::Middle => {
                let half = |(from, to): (f64, f64)| (self.middle - from).min(to - self.middle);
                let half = half((from, to)).min(half(own).max(spare.wide / 2.0));
                (self.middle - half, self.middle + half)
            }
        })
    }

    /// How wide the line `number` may be, which begins at `start` where that is what is
    /// known of it.
    fn measure(&self, number: usize, start: f64) -> f64 {
        let (from, to) = self.reach;
        let own = self.pieces.compared.lines.get(number);
        match self.side {
            // A line of the paragraph may end a little further on, in a mark or a kern.
            Side::Start if self.pieces.fills.is_some() => {
                let most = self.end + FLUSH_EMS * self.em;
                let own = own.map_or(self.end, |own| own.to.min(most));
                own.max(self.end) - start
            }
            Side::Start => to - start,
            Side::End => own.map_or(self.end, |own| own.to.max(self.end)) - from,
            Side::Middle => own.map_or(to - from, |own| (to - from).max(own.to - own.from)),
        }
    }

    /// Up to which piece the line `number` goes, which begins at `start` with the one at
    /// `at`, and whether it ends in a hyphen; the words from `tail` on are the ones the
    /// paragraph ends with.
    ///
    /// A line that is filled ends where one of the paragraph did, wherever that leaves what
    /// follows as it was and fills this one no otherwise than the paragraph's are, or leaves
    /// this one as it was. Else it holds as much as it does by itself, or what more there is
    /// where the paragraph has lines set as tight, whichever has its spaces nearer to what
    /// they are by themselves.
    fn holds(
        &mut self,
        at: usize,
        number: usize,
        start: f64,
        tail: usize,
    ) -> Result<(usize, bool), EditError> {
        let measure = self.measure(number, start);
        let usual = self.fits(at, start, measure, self.is_tight)?;
        if self.pieces.fills.is_none() || self.is_tight {
            return Ok(usual);
        }
        let tight = self.fits(at, start, measure, true)?;
        for end in (at + 1..=tight.0).rev() {
            self.pieces.get(end)?;
            let next = self.pieces.made(end);
            let stays = next.is_some_and(|next| self.stays(next, number + 1, tail).is_some());
            if !stays || !self.pieces.made(end - 1).is_some_and(|last| last.ends) {
                continue;
            }
            let hyphen = self.ends_in_hyphen(end)?;
            let stands = self.stands(at..end, hyphen, start);
            if self.is_usual(&stands) {
                return Ok((end, hyphen));
            }
        }
        for end in usual.0..=tight.0 {
            let hyphen = self.pieces.made(end - 1).is_some_and(Piece::is_hyphen);
            let shown = self.shown(at..end, hyphen).on;
            let is_old = self.as_it_was(&shown, end).is_some();
            if is_old && self.pieces.made(end - 1).is_some_and(|last| last.ends) {
                return Ok((end, hyphen));
            }
        }
        // What is the last of the text or of a part of it takes no line of its own.
        let ends = self.pieces.get(tight.0)?.is_none();
        let last = tight
            .0
            .checked_sub(1)
            .and_then(|last| self.pieces.made(last));
        let ends = ends || last.is_some_and(|last| last.kind == Kind::End || last.ended.is_some());
        if ends || tight.0 <= usual.0 {
            return Ok(if ends { tight } else { usual });
        }
        let added = |(end, hyphen): (usize, bool)| {
            let stands = self.stands(at..end, hyphen, start);
            (self.end - stands.to) / stands.gives.all() as f64
        };
        let (more, less) = (added(usual), -added(tight));
        // Nothing fills a line of one word.
        let nearer = !more.is_finite() || STRETCHED * less <= more;
        Ok(if nearer { tight } else { usual })
    }

    /// Whether the piece before the one at `end` is a hyphen a line may end in, which is
    /// made ready to be shown then.
    fn ends_in_hyphen(&mut self, end: usize) -> Result<bool, EditError> {
        let Some(last) = end.checked_sub(1) else {
            return Ok(false);
        };
        if !self.pieces.made(last).is_some_and(Piece::is_hyphen) {
            return Ok(false);
        }
        while !self.pieces.hyphenate(last)? {}
        Ok(true)
    }

    /// Up to which piece a line goes that begins at `start` with the one at `at` and is
    /// `measure` wide, set as tight as any of the paragraph or as wide as nothing stretches
    /// it, and whether it ends in a hyphen.
    fn fits(
        &mut self,
        at: usize,
        start: f64,
        measure: f64,
        is_tight: bool,
    ) -> Result<(usize, bool), EditError> {
        loop {
            let mut atoms = Atoms {
                at,
                pen: start,
                last: None,
                between: Vec::new(),
                ready: VecDeque::new(),
                is_tight,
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

    /// What the pieces `pieces` show as a line, which ends in the hyphen they end in or
    /// shows none.
    fn shown(&self, pieces: Range<usize>, hyphen: bool) -> Shown {
        let end = pieces.end;
        let is_kind = |at: usize, kind| {
            let piece = self.pieces.made(at);
            piece.is_some_and(|piece| piece.kind == kind)
        };
        let is_ink = |at: &usize| {
            is_kind(*at, Kind::Ink) || hyphen && at + 1 == end && is_kind(*at, Kind::Hyphen)
        };
        let last = pieces.clone().rev().find(is_ink);
        let split = last.map_or(pieces.start, |last| last + 1);
        let on = (pieces.start..split).filter(|at| is_ink(at) || is_kind(*at, Kind::Blank));
        let after = (split..end).filter(|at| is_kind(*at, Kind::Blank));
        Shown {
            on: on.collect(),
            after: after.collect(),
        }
    }

    /// The pieces `on`, of a line that goes up to the one at `end`, in the order they stand
    /// on it.
    fn in_order(&self, on: &[usize], end: usize) -> Vec<usize> {
        let last = end.checked_sub(1).and_then(|last| self.pieces.made(last));
        self.pieces.in_order(on, last.map_or(0, |last| last.of.end))
    }

    /// Where the pieces `pieces` stand on a line of theirs that begins at `start`, which ends
    /// in the hyphen they end in or shows none, and which nothing fills.
    fn stands(&self, pieces: Range<usize>, hyphen: bool, start: f64) -> Stands {
        let end = pieces.end;
        let order = self.in_order(&self.shown(pieces, hyphen).on, end);
        self.stand(&order, start, None)
    }

    /// Whether what fills the line `stands` has, for that to end where the others do, is
    /// what fills some of the paragraph's.
    fn is_usual(&self, stands: &Stands) -> bool {
        let Some(fills) = self.pieces.fills else {
            return false;
        };
        let (left, give) = (self.end - stands.to, FLUSH_EMS * self.em);
        let least = fills.sum(stands.gives, |give| give.least - give.usual);
        let most = fills.sum(stands.gives, |give| give.most - give.usual);
        left >= least - give && left <= most + give
    }

    /// Whether the line `line` of the paragraph is one that is filled: every one that goes
    /// on to the next because it had to, and another where it ends with those, stretched.
    fn was_filled(&self, line: usize) -> bool {
        let lines = &self.pieces.compared.lines;
        let (Some(own), Some(fills)) = (lines.get(line), self.pieces.fills) else {
            return false;
        };
        if line + 1 < lines.len() && !own.is_ended {
            return true;
        }
        let is_wide = self
            .pieces
            .compared
            .frame
            .lines
            .get(line)
            .is_some_and(|edges| {
                let more = |own: Option<f64>, usual: f64| own.map_or(0.0, |own| own - usual);
                more(edges.space, fills.spaces.usual) > KERNED_EMS * self.em
                    || more(edges.tracking, fills.places.usual) > TRACKED_EMS * self.em
            });
        is_wide && (self.end - own.to).abs() <= FLUSH_EMS * self.em
    }

    /// Whether the line that goes up to the piece at `end` is to be filled: one that ends
    /// there because it has to, and one that is the last or ends by itself where the
    /// paragraph's last was, or the one that ended there.
    fn is_filled(&mut self, end: usize) -> Result<bool, EditError> {
        let goes_on = self.pieces.get(end)?.is_some();
        let last = end.checked_sub(1).and_then(|last| self.pieces.made(last));
        let last = last.filter(|last| goes_on && last.kind != Kind::End);
        Ok(match last.map(|last| last.ended) {
            Some(ended) => ended.is_none_or(|line| self.was_filled(line)),
            None => self.was_filled(self.pieces.compared.lines.len().saturating_sub(1)),
        })
    }

    /// What is added to what fills the line `stands` has, for it to end where the others do
    /// where it is to be filled, and not to go on past that where it is not.
    fn added(&self, stands: &Stands, is_filled: bool) -> Option<Added> {
        let fills = self.pieces.fills?;
        let left = self.end - stands.to;
        let gives = stands.gives;
        if gives.all() == 0 || left == 0.0 || !is_filled && left > 0.0 {
            return None;
        }
        let each = if left < 0.0 {
            let part = -left / fills.sum(gives, |give| give.usual - give.least);
            let part = if part.is_finite() { part.min(1.0) } else { 0.0 };
            Filling {
                spaces: part * (fills.spaces.least - fills.spaces.usual),
                places: part * (fills.places.least - fills.places.usual),
            }
        } else {
            // By its spaces, as far as the paragraph has them, and what is left by all.
            let spaces = gives.spaces as f64;
            let own = match gives.places {
                0 => left,
                _ => left.min(spaces * (fills.spaces.most - fills.spaces.usual)),
            };
            let rest = (left - own) / gives.all() as f64;
            Filling {
                spaces: rest + if gives.spaces > 0 { own / spaces } else { 0.0 },
                places: rest,
            }
        };
        Some(Added {
            each,
            after: stands.after,
        })
    }

    /// Has the pieces `shown` stand on the line `number`, which begins at `start` where that
    /// is what is known of it and ends in the hyphen they end in or shows none: from where to
    /// where what there is to see of it goes.
    fn place(
        &mut self,
        number: usize,
        shown: Range<usize>,
        hyphen: bool,
        start: f64,
    ) -> Result<Option<(f64, f64)>, EditError> {
        let end = shown.end;
        let Shown { on, after } = self.shown(shown.clone(), hyphen);
        for at in &on {
            self.pieces.space(*at)?;
        }
        if hyphen {
            self.pieces.ends_in(end - 1);
        }
        self.pieces.state(shown.clone());
        let is_filled = self.is_filled(end)?;

        let order = self.in_order(&on, end);

        // A line that has all one had, and no more, is that line.
        let from = |at: &usize| Some(self.pieces.made(*at)?.kept()?.from);
        let from = on.iter().filter_map(from).reduce(f64::min);
        let off = from.map_or(0.0, |from| start - from);
        let still = self.side != Side::Start || off.abs() <= FLUSH_EMS * self.em;
        let as_filled = |line: &usize| {
            self.pieces.fills.is_none() || still && self.was_filled(*line) == is_filled
        };
        if let Some(line) = self.as_it_was(&on, end).filter(as_filled) {
            let off = if still { 0.0 } else { off };
            self.move_line(line, number, off);
            let own = self.pieces.compared.lines.get(line);
            let stands = own.map(|own| (own.from + off, own.to + off));
            let last = order.last().map(|at| (*at, Place::On(off)));
            let hangs = self.hang(last, start, &after);
            let is_new = |(at, _): &(usize, Place)| {
                let kept = self.pieces.made(*at).and_then(Piece::kept);
                kept.is_none_or(|kept| kept.line != line)
            };
            let hangs = hangs.into_iter().filter(is_new).collect();
            self.set_down(hangs, number);
            return Ok(stands);
        }
        let stands = self.stand(&order, start, None);
        let last = on.last().copied();
        // Inside the box, where that has the room for it.
        let wide = stands.to - start;
        let (from, to) = match self.side {
            Side::Middle => self.room.own,
            Side::Start | Side::End => self.reach,
        };
        let inside = |begins: f64| begins.min(to - wide).max(from);
        let begins = match self.side {
            Side::Start => start,
            Side::End if wide > to - from => self.end - wide,
            Side::End => inside(self.ends(last, number) - wide),
            Side::Middle if wide > to - from => self.middle - wide / 2.0,
            Side::Middle => inside(self.middle - wide / 2.0),
        };
        let stands = match (self.side, self.added(&stands, is_filled)) {
            (Side::Start, None) => stands,
            (Side::Start, added) => self.stand(&order, begins, added),
            _ => self.stand(&order, begins, None),
        };
        let stood = (!on.is_empty()).then_some((begins, stands.to));
        let mut stands = stands.pieces;
        let hangs = self.hang(stands.last().copied(), begins, &after);
        stands.extend(hangs);
        self.set_down(stands, number);
        Ok(stood)
    }

    /// Where the line `number` ends, with the piece at `last`.
    fn ends(&self, last: Option<usize>, number: usize) -> f64 {
        let kept = last.and_then(|last| self.pieces.made(last)?.kept());
        let own = self.pieces.compared.lines.get(number).filter(|line| {
            let last = line.shows.map(|(_, last)| (number, last + 1));
            kept.is_some_and(|kept| Some((kept.line, kept.units.end)) == last)
        });
        own.map_or(self.end, |line| line.to)
    }

    /// The line of the paragraph the pieces `shown`, of a line that goes up to the one at
    /// `until`, are all of and stand on as they did, where they are one.
    fn as_it_was(&self, shown: &[usize], until: usize) -> Option<usize> {
        let kept = |at: &usize| self.pieces.made(*at).and_then(Piece::kept);
        let (first, last) = (kept(shown.first()?)?, kept(shown.last()?)?);
        let (begin, end) = self.pieces.compared.lines.get(first.line)?.shows?;
        let goes_on = shown.windows(2).all(|pair| match pair {
            [before, after] => kept(before)
                .zip(kept(after))
                .is_some_and(|(before, after)| {
                    before.line == after.line && before.units.end == after.units.start
                }),
            _ => false,
        });
        let whole = first.units.start <= begin && last.units.end == end + 1;
        let in_order = || {
            let stands = self.in_order(shown, until);
            stands.windows(2).all(|pair| match pair {
                [before, after] => kept(before)
                    .zip(kept(after))
                    .is_some_and(|(before, after)| before.is_before(after)),
                _ => false,
            })
        };
        (goes_on && whole && in_order()).then_some(first.line)
    }

    /// Where the pieces `order`, as they stand on a line that begins at `start`, are to
    /// begin, `added` to what it is filled by.
    fn stand(&self, order: &[usize], start: f64, added: Option<Added>) -> Stands {
        let mut out: Vec<(usize, Place)> = Vec::with_capacity(order.len());
        let mut last: Option<(usize, Place)> = None;
        let mut between: Vec<usize> = Vec::new();
        let (mut gives, mut after) = (Filling::<usize>::default(), 0);
        for (rank, at) in order.iter().enumerate() {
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
            let own = self.pieces.gives(before, &between, *at);
            let more = added.filter(|added| rank > added.after).map(|added| {
                own.spaces as f64 * added.each.spaces + own.places as f64 * added.each.places
            });
            let mut is_apart = false;
            let place = match (self.pieces.apart(before, &between, *at), place) {
                (Apart::Still(_), Place::On(by)) => Place::On(by),
                (Apart::Still(apart) | Apart::By(apart), _) => {
                    self.at(piece, end + apart + more.unwrap_or_default())
                }
                (Apart::Until(until, least), _) => {
                    is_apart = more.is_none() && until > end + least;
                    match is_apart {
                        true => self.at(piece, until),
                        false => self.at(piece, end + least + more.unwrap_or_default()),
                    }
                }
            };
            (gives, after) = match is_apart {
                true => (Filling::default(), rank),
                false => (
                    Filling {
                        spaces: gives.spaces + own.spaces,
                        places: gives.places + own.places,
                    },
                    after,
                ),
            };
            out.append(&mut self.hang(last, start, &between));
            between.clear();
            last = Some((*at, place));
            out.push((*at, place));
        }
        Stands {
            pieces: out,
            to: last.map_or(start, |(at, place)| self.room_of(at, place).1),
            gives,
            after,
        }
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
                // What stands beside it says it.
                Body::Set(_, set) if set.is_gap() => {}
                Body::Set(run, set) => {
                    let begins = if self.pieces.compared.frame.rtl {
                        -to
                    } else {
                        from
                    };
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
                        wide: to - from,
                        spans: self.pieces.spans(run, &set),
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
        let along = if self.pieces.compared.frame.rtl {
            -by
        } else {
            by
        };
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
        let lines = &self.pieces.compared.frame.lines;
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
        let frame = &self.pieces.compared.frame;
        let last = frame.lines.len().saturating_sub(1);
        let on = frame.lines.get(number.min(last));
        let below = number.saturating_sub(last) as f64;
        on.map_or(0.0, |line| line.baseline.across) - below * frame.leading
    }
}
