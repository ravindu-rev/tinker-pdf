//! What stands about other glyphs of a formula: a radical sign with the bar over
//! what it is of, a mark, a brace or an arrow over or under a row, and the bar
//! of a fraction (`docs/design/math-extraction.md`, "The tree").
//!
//! Each is a **frame**, read with what it stands about as one atom, and so are
//! the rows two tall delimiters stand about ([`super::grids`]). The narrowest is
//! read first, so that what a frame holds has been read by the time it is; and of
//! those as wide as one another a radical comes before delimiters, those before a
//! mark, which may be over all of either, and a mark before a bar, which may be
//! under all of that.

use std::collections::BTreeMap;

use tinker_pdf_unicode::math::operators::{entry, Form};

use super::element::MathElement;
use super::tree::{Atom, Built, Hung, Line, Reader};
use super::units::{Bar, Kind, Rect};
use super::zones::{
    accent_side, is_brace, off_sign, Overrun, Place, Side, FROM_BAR, FROM_MARKED, FROM_OPERATOR,
    FROM_OTHER, LAPS_MARKED, SCRIPT, SMALLEST, STEP,
};

/// How much wider one frame may be than another that is as wide, in ems.
const AS_WIDE: f64 = 0.02;

/// How far past the end of a radical's bar the middle of what is under it may
/// be, and past either end of any other bar what it divides or covers goes, as a
/// brace does past its own row, in ems.
const PAST_END: f64 = 0.05;
const PAST_ENDS: f64 = 0.2;

/// How much longer or shorter than what it stands over a line is, in ems.
const AS_LONG: f64 = 0.3;

/// How far past the ends of a mark drawn over several what it is over goes, in
/// ems, and how far off the middle of the one letter it is of a mark stands
/// that follows the lean of that.
const COVERED: f64 = 0.1;
const LEANING: f64 = 0.17;

/// The furthest from what it is of an accent stands that is not drawn at the
/// size of that, for being stretched over it, in ems: any other mark has a gap
/// there. And how near that size one is that is.
const AS_ACCENT: f64 = 0.08;
const OWN_SIZE: f64 = 0.02;

/// How high the row of a radical's index stands at least, as a share of the
/// height of the sign: a face raises it three fifths, but for what hangs on it.
const INDEX_ROW: f64 = 0.45;

/// How far a radical's index laps the sign at least, in ems of the row: the
/// superscript of what stands before it ends where the sign starts.
const IN_HOOK: f64 = 0.1;

/// A frame, by the places of its parts among the atoms and the bars.
#[derive(Clone, Copy, Debug)]
enum Frame {
    /// A radical sign and the bar its top runs into.
    Radical { sign: usize, bar: usize },
    /// Two tall delimiters, or one that opens and nothing closes, about what may
    /// stand in rows.
    Grid { open: usize, close: Option<usize> },
    /// A mark drawn over what it is of, or under it.
    Mark { mark: usize, over: bool },
    /// Any other bar.
    Bar(usize),
}

/// What stands nearest a mark on one side of it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Nearest {
    Atom(usize),
    Bar(usize),
}

impl Reader<'_> {
    /// Reads every frame of the formula with what it stands about.
    pub(super) fn read_frames(&mut self) -> Result<(), Overrun> {
        let mut frames = self.frames()?;
        // The marks come from the nearest to what they are of.
        let mut marks: BTreeMap<usize, usize> = BTreeMap::new();
        for (nth, (_, frame)) in frames.iter().enumerate() {
            match frame {
                Frame::Radical { sign, .. } => self.waits[*sign] = true,
                Frame::Mark { mark, .. } => {
                    self.waits[*mark] = true;
                    marks.insert(*mark, nth);
                }
                Frame::Bar(_) | Frame::Grid { .. } => {}
            }
        }
        crate::sort::by(&mut frames, |a, b| a.0.total_cmp(&b.0));
        let slack = AS_WIDE * self.largest();
        let mut rest = &frames[..];
        while let Some((narrowest, _)) = rest.first() {
            let class = rest.partition_point(|(width, _)| *width <= narrowest + slack);
            let (own, wider) = rest.split_at(class);
            rest = wider;
            for (_, frame) in own {
                if let Frame::Radical { sign, bar } = frame {
                    self.read_radical(*sign, *bar)?;
                }
            }
            for (_, frame) in own {
                if let Frame::Grid { open, close } = frame {
                    self.read_grid(*open, *close)?;
                }
            }
            let mut bars = Vec::new();
            let mut over_them = Vec::new();
            for (_, frame) in own {
                match frame {
                    Frame::Mark { mark, over } => over_them.push((*mark, *over)),
                    Frame::Bar(bar) => bars.push(*bar),
                    Frame::Radical { .. } | Frame::Grid { .. } => {}
                }
            }
            crate::sort::by_key(&mut over_them, |(mark, _)| marks[mark]);
            for (mark, over) in over_them {
                self.read_mark(mark, over)?;
            }
            self.read_bars(&bars)?;
        }
        Ok(())
    }

    /// The formula's frames, each with how wide it is, or, for a mark over
    /// another frame, as wide as that is.
    fn frames(&mut self) -> Result<Vec<(f64, Frame)>, Overrun> {
        let mut frames: Vec<(f64, Frame)> = Vec::new();
        // Where the frame is that each bar and each sign is part of.
        let mut wide: Vec<Option<(f64, f64)>> = vec![None; self.rules.len()];
        let mut signs: Vec<Option<(f64, f64)>> = vec![None; self.atoms.len()];
        for (sign, ends) in signs.iter_mut().enumerate() {
            let Some(unit) = self.unit(sign).filter(|_| self.atoms[sign].place.radical) else {
                continue;
            };
            self.spend(self.rules.len())?;
            let bars = (0..self.rules.len()).filter(|bar| wide[*bar].is_none());
            let bars = bars.filter_map(|bar| Some((off_sign(unit, &self.rules[bar].bar)?, bar)));
            if let Some((_, bar)) = bars.min_by(|a, b| a.0.total_cmp(&b.0)) {
                let (from, to) = (unit.from, self.rules[bar].bar.to);
                (wide[bar], *ends) = (Some((from, to)), Some((from, to)));
                frames.push((to - from, Frame::Radical { sign, bar }));
            }
        }
        let radicals = frames.len();
        for (bar, wide) in wide.iter_mut().enumerate() {
            if wide.is_none() {
                let Bar { from, to, .. } = self.rules[bar].bar;
                // What stands over it comes after all that are as long.
                *wide = Some((from, to + 2.0 * AS_WIDE * self.largest()));
                frames.push((to - from, Frame::Bar(bar)));
            }
        }
        frames.extend(self.marks(&wide, signs)?);
        let grids = self.enclosures()?;
        self.put_after(&mut frames, &grids)?;
        let grids = grids.into_iter();
        frames.extend(grids.map(|(width, open, close)| (width, Frame::Grid { open, close })));
        self.put_off(&mut frames, radicals)?;
        Ok(frames)
    }

    /// Has each of the marks and the bars that `frames` holds over two of the
    /// delimiters `grids`, or under them, come after what those enclose, however
    /// short it is.
    fn put_after(
        &mut self,
        frames: &mut [(f64, Frame)],
        grids: &[(f64, usize, Option<usize>)],
    ) -> Result<(), Overrun> {
        for (width, frame) in frames.iter_mut() {
            let (ink, reach) = match frame {
                Frame::Mark { mark, .. } => (self.atoms[*mark].ink, FROM_MARKED),
                Frame::Bar(bar) => (super::zones::stretch(&self.rules[*bar].bar), FROM_BAR),
                Frame::Radical { .. } | Frame::Grid { .. } => continue,
            };
            self.spend(grids.len())?;
            for (wide, open, close) in grids {
                let Some(close) = close else {
                    continue;
                };
                let [left, right] = [*open, *close].map(|at| &self.atoms[at]);
                if is_off(ink, left.ink.union(right.ink), reach * left.place.sizes.0)
                    && (left.place.from..=right.place.to).contains(&ink.mid_x())
                {
                    *width = width.max(*wide);
                }
            }
        }
        Ok(())
    }

    /// Has each of the radicals that `frames` starts with, so many, come after
    /// all that is in its index, which may be wider, and what is over it after
    /// it.
    fn put_off(&mut self, frames: &mut [(f64, Frame)], radicals: usize) -> Result<(), Overrun> {
        let slack = 2.0 * AS_WIDE * self.largest();
        // What an index holds is smaller than the row of its sign.
        let mut order: Vec<usize> = (0..radicals).collect();
        let size = |at: &usize| match frames[*at].1 {
            Frame::Radical { sign, .. } => self.atoms[sign].place.sizes.0,
            _ => 0.0,
        };
        crate::sort::by(&mut order, |a, b| size(a).total_cmp(&size(b)));
        for at in order {
            let (width, Frame::Radical { sign, .. }) = frames[at] else {
                continue;
            };
            self.spend(2 * frames.len())?;
            let inside = frames
                .iter()
                .filter(|(_, frame)| self.is_in_index(sign, frame));
            let widest = inside.map(|(width, _)| width + slack).fold(width, f64::max);
            for (after, frame) in frames.iter_mut() {
                if *after >= width && !self.is_in_index(sign, frame) {
                    *after += widest - width;
                }
            }
        }
        Ok(())
    }

    /// Whether `frame` is part of the index of the radical sign at `sign`.
    fn is_in_index(&self, sign: usize, frame: &Frame) -> bool {
        let Atom { ink, place, .. } = &self.atoms[sign];
        let (size, other) = match frame {
            Frame::Radical { sign, bar } => {
                let (Atom { ink, place, .. }, bar) = (&self.atoms[*sign], &self.rules[*bar].bar);
                (place.sizes.0, ink.union(super::zones::stretch(bar)))
            }
            Frame::Grid { open, close } => {
                let Atom { ink, place, .. } = &self.atoms[*open];
                let close = close.map_or(*ink, |close| self.atoms[close].ink);
                (place.sizes.0, ink.union(close))
            }
            Frame::Mark { mark, .. } => {
                let Atom { ink, place, .. } = &self.atoms[*mark];
                (place.sizes.0, *ink)
            }
            Frame::Bar(bar) => (0.0, super::zones::stretch(&self.rules[*bar].bar)),
        };
        size <= SCRIPT * place.sizes.0
            && self.hook(sign).contains(&other.y0)
            && other.x0 < ink.x0 + IN_HOOK * place.sizes.0
            && other.x1 > ink.x0
            && other.x1 <= ink.x1 + PAST_ENDS * place.sizes.0
    }

    /// How low what stands over the hook of the radical sign at `sign` goes, the
    /// superscripts there too.
    fn hook(&self, sign: usize) -> std::ops::RangeInclusive<f64> {
        let Atom { ink, place, .. } = &self.atoms[sign];
        ink.y0 + 0.3 * ink.height()..=ink.y1 + place.sizes.0
    }

    /// The size of the largest of the formula's atoms.
    fn largest(&self) -> f64 {
        let sizes = self.atoms.iter().map(|atom| atom.place.sizes.0);
        sizes.fold(0.0, f64::max)
    }

    /// The marks that are drawn over or under something, those nearer to what
    /// they are of before those that stand over them, each with how wide it is
    /// or how wide the frame that it is over is: `bars` says where the one of
    /// each bar is, and `atoms` where that of each radical sign.
    fn marks(
        &mut self,
        bars: &[Option<(f64, f64)>],
        mut atoms: Vec<Option<(f64, f64)>>,
    ) -> Result<Vec<(f64, Frame)>, Overrun> {
        let mut sides: Vec<Option<Side>> = Vec::with_capacity(self.atoms.len());
        for mark in 0..self.atoms.len() {
            let side = self.side_of(mark);
            if side.is_some() {
                self.spend(self.atoms.len())?;
            }
            sides.push(side.filter(|_| !self.is_between(mark)));
        }
        // An arrow is drawn on the side of what is nearest, and one that is not
        // yet known to be over something or under it does not say.
        let mut left = usize::MAX;
        let mut open: Vec<usize> = (0..sides.len())
            .filter(|at| sides[*at] == Some(Side::Either))
            .collect();
        while open.len() < left {
            left = open.len();
            for mark in std::mem::take(&mut open) {
                self.spend(2 * (self.atoms.len() + self.rules.len()))?;
                let [below, above] = [Side::Over, Side::Under].map(|side| {
                    let is_other = |at: usize| sides[at].is_some_and(|other| other != side);
                    let nearest = self.nearest(mark, side == Side::Over, true, is_other);
                    // What stands under a fraction's bar is not under what the
                    // bar is over.
                    let nearest = nearest
                        .filter(|(what, _)| side == Side::Over || matches!(what, Nearest::Atom(_)));
                    nearest.map(|(_, gap)| gap)
                });
                // Halfway between two it is over the lower.
                let slack = AS_WIDE * self.atoms[mark].place.sizes.0;
                let over = match (below, above) {
                    (Some(below), Some(above)) => below <= above + slack,
                    (None, None) => {
                        open.push(mark);
                        continue;
                    }
                    (below, _) => below.is_some(),
                };
                sides[mark] = Some(if over { Side::Over } else { Side::Under });
            }
        }
        let marks = sides.into_iter().enumerate();
        let mut marks: Vec<(usize, bool)> = marks
            .filter_map(|(mark, side)| match side? {
                Side::Over => Some((mark, true)),
                Side::Under => Some((mark, false)),
                Side::Either => None,
            })
            .collect();
        // The lowest first of those over something, and the highest of those
        // under it.
        crate::sort::by(&mut marks, |a, b| {
            let height = |(mark, over): &(usize, bool)| {
                let middle = self.atoms[*mark].ink.mid_y();
                if *over {
                    middle
                } else {
                    -middle
                }
            };
            height(a).total_cmp(&height(b))
        });
        let mut frames = Vec::with_capacity(marks.len());
        for (mark, over) in marks {
            self.spend(self.atoms.len() + self.rules.len())?;
            let Atom { ink, place, .. } = &self.atoms[mark];
            let on = match self.nearest(mark, over, false, |_| false) {
                Some((Nearest::Atom(atom), _)) => atoms[atom],
                Some((Nearest::Bar(bar), _)) => bars[bar],
                None => None,
            };
            // One that is neither as long as a radical nor on the middle of it
            // is over the index alone.
            let (em, ends) = (place.sizes.0, (ink.x0, ink.x1));
            let on = on.filter(|(from, to)| {
                let centred = ((from + to) / 2.0 - ink.mid_x()).abs() <= LEANING * em;
                centred || (ends.0 <= from + STEP * em && ends.1 >= to - STEP * em)
            });
            let on = on.filter(|(from, to)| to - from > ends.1 - ends.0);
            let (from, mut to) = on.unwrap_or(ends);
            // An arrow longer than a fraction or a radical is over all of that.
            let slack = AS_WIDE * self.largest();
            let past = 1.1 * slack;
            let is_arrow = self.side_of(mark) == Some(Side::Either);
            for (rule, wide) in self.rules.iter().zip(bars) {
                let start = wide.map_or(rule.bar.from, |(from, _)| from.min(rule.bar.from));
                let long = rule.bar.to - start + past;
                if is_arrow
                    && place.from <= start + slack
                    && rule.bar.to <= place.to + slack
                    && place.to - place.from > long
                    && (rule.bar.at < ink.y0) == over
                {
                    to = to.max(from + long);
                }
            }
            atoms[mark] = Some((from, to));
            frames.push((to - from, Frame::Mark { mark, over }));
        }
        Ok(frames)
    }

    /// Where the atom at `at` is drawn that is a mark over or under others.
    fn side_of(&self, at: usize) -> Option<Side> {
        let only = self.unit(at).and_then(|unit| unit.only());
        only.and_then(accent_side)
    }

    /// Whether the mark at `mark` is an operator between two operands of its
    /// own row, as an arrow is that says what a map does.
    fn is_between(&self, mark: usize) -> bool {
        let infix = self
            .unit(mark)
            .is_some_and(|unit| entry(&unit.text, Form::Infix).is_some());
        infix
            && [true, false]
                .into_iter()
                .all(|before| self.level_with(mark, before).is_some())
    }

    /// The size of an operand on the row of the atom at `at` right `before` it or
    /// after it, or of the delimiter that ends one there or starts one, which
    /// nothing of it is drawn over.
    fn level_with(&self, at: usize, before: bool) -> Option<f64> {
        let atom = &self.atoms[at];
        let fence = if before { Kind::Close } else { Kind::Open };
        let mut beside = self.atoms.iter().filter(|other| {
            let (left, right) = if before {
                (*other, atom)
            } else {
                (atom, *other)
            };
            let kind = other.place.kind;
            let gap = right.place.from - left.place.to;
            (kind.is_operand() || kind == fence || kind == Kind::Either)
                && left.place.from < right.place.from
                && left.ink.x1 <= right.ink.x0 + COVERED * atom.place.sizes.0
                && left.place.is_on_row(&right.place)
                && left.place.is_beside(&right.place, gap)
        });
        beside.next().map(|other| other.place.sizes.0)
    }

    /// What stands nearest the mark at `mark` across its middle, or anywhere
    /// between its ends where it is asked of the `whole` of it, under it where it
    /// is drawn `over` that, no further off than an accent, and the gap between
    /// the two; none of the atoms that are `left_out`.
    fn nearest(
        &self,
        mark: usize,
        over: bool,
        whole: bool,
        left_out: impl Fn(usize) -> bool,
    ) -> Option<(Nearest, f64)> {
        let Atom { ink, place, .. } = &self.atoms[mark];
        let middle = ink.mid_x();
        let atoms = self.free().into_iter();
        let atoms = atoms.filter(|at| *at != mark && !left_out(*at));
        let atoms = atoms.map(|at| {
            let atom = &self.atoms[at];
            let em = place.sizes.0.max(atom.place.sizes.0);
            (Nearest::Atom(at), atom.ink, em)
        });
        let rules = self.rules.iter().enumerate();
        let bars = rules.filter(|(_, rule)| !rule.read).map(|(at, rule)| {
            let ink = super::zones::stretch(&rule.bar);
            (Nearest::Bar(at), ink, place.sizes.0)
        });
        atoms
            .chain(bars)
            .filter_map(|(what, other, em)| {
                let gap = off(*ink, other, over);
                let narrower = (ink.x1 - ink.x0).min(other.x1 - other.x0);
                let across = (other.x0 - COVERED * em..=other.x1 + COVERED * em).contains(&middle)
                    || (whole && ink.shared_x(other) > 0.4 * narrower);
                let near = (-LAPS_MARKED * em..=FROM_MARKED * em).contains(&gap);
                (across && near && is_beyond(*ink, other, over)).then_some((what, gap))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// The row `ids` settle into that stands nearest the box `ink`, under it
    /// where that is `over` it, and how far off it is; `None` where that is
    /// further than `reach` allows of a row that large.
    fn nearest_line(
        &mut self,
        ids: &[usize],
        ink: Rect,
        over: bool,
        reach: (f64, f64),
    ) -> Result<Option<(Line, f64)>, Overrun> {
        let lines = self.settle(ids)?.into_iter().filter_map(|line| {
            let whole = Rect {
                x0: line.from,
                y0: line.span.0,
                x1: line.to,
                y1: line.span.1,
            };
            let gap = off(ink, whole, over);
            let near = -reach.0 * line.size..=reach.1 * line.size;
            near.contains(&gap).then_some((line, gap))
        });
        Ok(lines.min_by(|a, b| a.1.total_cmp(&b.1)))
    }

    /// Reads the mark at `mark` with the row it is drawn over, or under where
    /// not `over`.
    fn read_mark(&mut self, mark: usize, over: bool) -> Result<(), Overrun> {
        self.waits[mark] = false;
        let Some(unit) = self.unit(mark) else {
            return Ok(());
        };
        let ink = self.atoms[mark].ink;
        let Some((line, gap)) = self.marked(mark, over)? else {
            return Ok(());
        };
        let (stands, between) = self.stand(&line);
        // What a fraction by itself does not say of its row, what stands over it
        // does, but for one as large as the fraction's parts. A table says it.
        let is_own = |size: f64| (unit.size - size).abs() <= OWN_SIZE * size;
        let (size, same) = match between {
            Some((low, high)) => {
                let larger = (1.05 * low..=1.05 * high).contains(&unit.size);
                let own = self.holds_table(&line) && is_own(low);
                (unit.size.clamp(low, high), larger || own)
            }
            None => (line.size, is_own(line.size)),
        };
        // One that is larger than what it is of is stretched over all of that,
        // and is no arrow of a larger row with that for its label.
        let fits =
            (line.from - ink.x0).abs() <= STEP * size && (line.to - ink.x1).abs() <= STEP * size;
        let level = [true, false].map(|before| self.level_with(mark, before));
        let level = level.into_iter().flatten().any(|row| SCRIPT * row > size);
        let labelled = level && entry(&unit.text, Form::Infix).is_some();
        if unit.size < SMALLEST * size || (unit.size > 1.05 * size && (!fits || labelled)) {
            return Ok(());
        }
        let accent = same || gap <= AS_ACCENT * size;
        let brace = unit.only().is_some_and(is_brace);
        let place = Place {
            from: line.from.min(ink.x0),
            to: line.to.max(ink.x1),
            span: (line.span.0.min(ink.y0), line.span.1.max(ink.y1)),
            limits: if brace { FROM_OPERATOR } else { FROM_OTHER },
            ..stands
        };
        let whole = MathElement::holding(if over { "mover" } else { "munder" }, Vec::new());
        let whole = match (accent, over) {
            (false, _) => whole,
            (true, true) => whole.with("accent", "true"),
            (true, false) => whole.with("accentunder", "true"),
        };
        let token = self.built(mark);
        self.enclose(whole, Some(mark), vec![line], Some(token), (place, between));
        Ok(())
    }

    /// Two tall delimiters that the mark `ink` stands over, or under where not
    /// `over`, and that both go on past it, with all they enclose: the widest of
    /// those that it is nearest the middle of.
    fn fenced(&mut self, ink: Rect, over: bool) -> Result<Option<Vec<usize>>, Overrun> {
        self.spend(self.closed.len() + self.atoms.len())?;
        let pairs = self.closed.iter().filter_map(|(open, close)| {
            if self.taken[*open] || self.taken[*close] {
                return None;
            }
            let [left, right] = [*open, *close].map(|at| &self.atoms[at]);
            let (whole, em) = (left.ink.union(right.ink), left.place.sizes.0);
            let holds = whole.x0 < ink.x0 && ink.x1 < whole.x1 && is_beyond(ink, whole, over);
            let aside = ((ink.mid_x() - whole.mid_x()).abs() / em).max(COVERED);
            let caps = left.place.is_tall() && holds && is_off(ink, whole, FROM_MARKED * em);
            caps.then_some((aside, whole))
        });
        let nearest = pairs.min_by(|(a, one), (b, other)| {
            let wider = (other.x1 - other.x0).total_cmp(&(one.x1 - one.x0));
            a.total_cmp(b).then(wider)
        });
        Ok(nearest.map(|(_, whole)| {
            let mut ids = self.free();
            ids.retain(|at| {
                let other = self.atoms[*at].ink;
                (whole.x0..=whole.x1).contains(&other.mid_x())
                    && (whole.y0..=whole.y1).contains(&other.mid_y())
            });
            ids
        }))
    }

    /// The row the mark at `mark` is drawn over, or under where not `over`, and
    /// how far off it is: two tall delimiters with what they enclose, or all that
    /// stands between its ends, or the one letter it is centred on, or the two it
    /// is centred between.
    fn marked(&mut self, mark: usize, over: bool) -> Result<Option<(Line, f64)>, Overrun> {
        self.spend(self.atoms.len() + self.rules.len())?;
        let Atom { ink, place, .. } = self.atoms[mark].clone();
        let middle = ink.mid_x();
        if let Some(ids) = self.fenced(ink, over)? {
            return self.nearest_line(&ids, ink, over, (LAPS_MARKED, FROM_MARKED));
        }
        // What stands past a bar is that one's.
        let bars = self.rules.iter().filter(|rule| !rule.read);
        let bars = bars.map(|rule| super::zones::stretch(&rule.bar));
        let bound = bars
            .filter(|bar| (bar.x0..=bar.x1).contains(&middle) && is_beyond(ink, *bar, over))
            .map(|bar| bar.mid_y())
            .min_by(|a, b| (a - ink.mid_y()).abs().total_cmp(&(b - ink.mid_y()).abs()));
        let free = self.free().into_iter();
        let there: Vec<usize> = free
            .filter(|at| {
                let other = self.atoms[*at].ink;
                let inside = bound.is_none_or(|bound| (other.mid_y() > bound) == over);
                *at != mark && is_beyond(ink, other, over) && inside
            })
            .collect();
        let slack = COVERED * place.sizes.0;
        // An arrow is as long as what it is over by its advance, and its face may
        // draw it shorter than that.
        let (from, to) = if self.side_of(mark) == Some(Side::Either) {
            (ink.x0.min(place.from), ink.x1.max(place.to))
        } else {
            (ink.x0, ink.x1)
        };
        let covered = |at: &usize| {
            let place = &self.atoms[*at].place;
            place.from >= from - slack && place.to <= to + slack
        };
        let covered: Vec<usize> = there.iter().copied().filter(covered).collect();
        let reach = (LAPS_MARKED, FROM_MARKED);
        if covered.len() > 1 {
            let line = self.nearest_line(&covered, ink, over, reach)?;
            let as_long = |line: &Line| {
                (line.from - ink.x0).abs() <= STEP * line.size
                    && (line.to - ink.x1).abs() <= STEP * line.size
            };
            let several = |line: &Line| {
                line.row.len() > 1 || line.row.iter().any(|hung| !hung.scripts.is_empty())
            };
            if let Some((mut line, gap)) = line.filter(|(line, _)| several(line) || as_long(line)) {
                // What is over a limit that is longer than its operator is as
                // long as both of them are with it.
                let size = place.sizes.0;
                while let Some(inner) = self.limit(&line, over)? {
                    let row = match self.stand(&inner).1 {
                        Some((low, high)) => self.next_size(low).min(high),
                        None => inner.size,
                    };
                    let own = size <= SCRIPT * row || gap <= AS_ACCENT * row;
                    if !as_long(&inner) || !own {
                        break;
                    }
                    line = inner;
                }
                return Ok(Some((line, gap)));
            }
        }
        // How far off its middle, and how far from it, each of the ones nearest
        // it is.
        let mut near: Vec<(f64, f64, usize)> = Vec::new();
        for at in there {
            let Atom {
                ink: other, place, ..
            } = &self.atoms[at];
            let em = place.sizes.0;
            let gap = off(ink, *other, over);
            if (-LAPS_MARKED * em..=FROM_MARKED * em).contains(&gap)
                && (place.from - COVERED * em..=place.to + COVERED * em).contains(&middle)
            {
                let own = (other.mid_x() - middle).abs();
                let advance = ((place.from + place.to) / 2.0 - middle).abs();
                near.push((own.min(advance), gap.max(0.0), at));
            }
        }
        crate::sort::by(&mut near, |a, b| (a.0 + a.1).total_cmp(&(b.0 + b.1)));
        let ids: Vec<usize> = match near[..] {
            [] => return Ok(None),
            [(off, _, one), (_, _, other), ..] if off > LEANING * place.sizes.0 => {
                vec![one, other]
            }
            [(_, _, one), ..] => vec![one],
        };
        self.nearest_line(&ids, ink, over, reach)
    }

    /// The limit over the one base that `line` is, or under it where not `over`,
    /// as a line of its own.
    fn limit(&mut self, line: &Line, over: bool) -> Result<Option<Line>, Overrun> {
        let [base] = &line.row[..] else {
            return Ok(None);
        };
        let Some(script) = base.limit(over) else {
            return Ok(None);
        };
        let mut lines = self.settle(&within(&script.row))?;
        Ok(lines.pop().filter(|_| lines.is_empty()))
    }

    /// Reads the radical sign at `sign` with what stands under the bar at `bar`
    /// and its index.
    fn read_radical(&mut self, sign: usize, bar: usize) -> Result<(), Overrun> {
        self.waits[sign] = false;
        self.spend(self.atoms.len())?;
        let line = self.rules[bar].bar;
        let Atom { ink, place, .. } = self.atoms[sign].clone();
        let slack = PAST_END * place.sizes.0;
        let mut ids = self.free();
        ids.retain(|at| {
            let Atom {
                ink: other, place, ..
            } = &self.atoms[*at];
            // The end of an index may reach the bar.
            *at != sign
                && place.to > line.from + slack
                && (line.from - slack..=line.to + slack).contains(&other.mid_x())
                && (ink.y0 - slack..=line.at).contains(&other.mid_y())
        });
        let mut lines = self.settle(&ids)?;
        // What stands on several rows is not read.
        let Some(radicand) = lines.pop().filter(|_| lines.is_empty()) else {
            return Ok(());
        };
        let index = self.index(sign, &ids)?;
        let from = index.as_ref().map_or(place.from, |index| index.from);
        let (stands, between) = self.stand(&radicand);
        let top = index.as_ref().map_or(ink.y1, |index| index.span.1);
        let place = Place {
            from: from.min(place.from),
            to: line.to,
            span: (ink.y0.min(radicand.span.0), top.max(ink.y1)),
            leads: true,
            ..stands
        };
        let name = if index.is_some() { "mroot" } else { "msqrt" };
        let whole = MathElement::holding(name, Vec::new());
        let lines = std::iter::once(radicand).chain(index).collect();
        self.rules[bar].read = true;
        self.enclose(whole, Some(sign), lines, None, (place, between));
        Ok(())
    }

    /// The index of the radical sign at `sign`: the smaller row over its hook,
    /// no part of what it is of, `under`.
    fn index(&mut self, sign: usize, under: &[usize]) -> Result<Option<Line>, Overrun> {
        let Atom { ink, place, .. } = self.atoms[sign].clone();
        let row = place.sizes.0;
        // What stands over a bar is that one's.
        let bars = self.rules.iter().filter(|rule| !rule.read);
        let over = bars
            .map(|rule| rule.bar)
            .filter(|bar| (bar.from..=bar.to).contains(&ink.mid_x()) && bar.at > ink.mid_y());
        let bound = over.map(|bar| bar.at).fold(f64::INFINITY, f64::min);
        let mut ids = self.free();
        ids.retain(|at| {
            let other = &self.atoms[*at];
            *at != sign
                && under.binary_search(at).is_err()
                && other.place.sizes.0 <= SCRIPT * row
                && other.place.to <= ink.x1 + PAST_END * row
                && other.ink.mid_y() < bound
                && self.hook(sign).contains(&other.ink.y0)
        });
        let laps = |to: f64| to >= ink.x0 + IN_HOOK * row;
        if !ids.iter().any(|at| laps(self.atoms[*at].place.to)) {
            return Ok(None);
        }
        // Its row stands higher than what hangs on it, and than the limit of
        // what is before the sign.
        let foot = ink.y0 + INDEX_ROW * ink.height();
        let mut found = None;
        for all in [true, false] {
            if !all {
                ids.retain(|at| self.atoms[*at].ink.y0 >= foot);
            }
            let mut lines = self.settle(&ids)?.into_iter();
            found = lines.find(|line| laps(line.to) && (line.baseline >= foot || !all));
            if found.is_some() {
                break;
            }
        }
        let Some(line) = found else {
            return Ok(None);
        };
        // A superscript before the sign may stand as high, but not as near.
        let parted = |pair: &[Hung]| {
            let [before, after] = pair else {
                return false;
            };
            let [left, right] = [before, after].map(|hung| &self.atoms[hung.atom].place);
            !left.is_beside(right, after.from - before.to)
        };
        let Some(before) = line.row.windows(2).rposition(parted) else {
            return Ok(Some(line));
        };
        let lines = self.settle(&within(&line.row[before + 1..]))?;
        Ok(lines.into_iter().find(|line| laps(line.to)))
    }

    /// Reads `bars`, which are as long as one another, each with what it
    /// divides or what it stands over or under.
    fn read_bars(&mut self, bars: &[usize]) -> Result<(), Overrun> {
        // One with something on one side alone stands over or under that, and
        // whatever another of them divides may hold the two: the lowest first,
        // so that what it is over is no longer under a line of its own.
        let mut one_sided: Vec<usize> = Vec::new();
        let mut divides: Vec<(f64, usize)> = Vec::new();
        let mut empty: Vec<usize> = Vec::new();
        for bar in bars {
            match self.sides(*bar)? {
                (Some(above), Some(below)) => divides.push((above.size.max(below.size), *bar)),
                (None, None) => empty.push(*bar),
                _ => one_sided.push(*bar),
            }
        }
        let height = |reader: &Self, bar: usize| reader.rules[bar].bar.at;
        crate::sort::by(&mut one_sided, |a, b| {
            height(self, *a).total_cmp(&height(self, *b))
        });
        for bar in one_sided {
            match self.sides(bar)? {
                (Some(above), Some(below)) => divides.push((above.size.max(below.size), bar)),
                (above, below) => self.read_bar(bar, above, below),
            }
        }
        // Of those that divide what the others do, the one with the smaller
        // parts is inside.
        crate::sort::by(&mut divides, |a, b| {
            let order = a.0.total_cmp(&b.0);
            order.then_with(|| height(self, b.1).total_cmp(&height(self, a.1)))
        });
        for (_, bar) in divides {
            let (above, below) = self.sides(bar)?;
            self.read_bar(bar, above, below);
        }
        // What was over another bar alone is over what that is now.
        let mut left = usize::MAX;
        while empty.len() < left {
            left = empty.len();
            for bar in std::mem::take(&mut empty) {
                match self.sides(bar)? {
                    (None, None) => empty.push(bar),
                    (above, below) => self.read_bar(bar, above, below),
                }
            }
        }
        Ok(())
    }

    /// The rows nearest the bar at `bar`, the one over it first. Where it is a
    /// fraction's its parts are of one size, so what a limit that it divides is
    /// of is no part of the fraction; and a line over a limit is as long as that
    /// is.
    fn sides(&mut self, bar: usize) -> Result<(Option<Line>, Option<Line>), Overrun> {
        let Bar { from, to, .. } = self.rules[bar].bar;
        let mut sides = [Vec::new(), Vec::new()];
        for (rows, above) in sides.iter_mut().zip([true, false]) {
            let mut next = self.side(bar, above)?;
            while let Some(row) = next {
                next = self.limit(&row, !above)?;
                rows.push(row);
            }
        }
        let size = |row: &Line| self.stand(row).1.unwrap_or((row.size, row.size));
        let as_large = |above: &Line, below: &Line| {
            let ((low, high), (least, most)) = (size(above), size(below));
            low <= 1.05 * most && least <= 1.05 * high
        };
        let as_long = |row: &Line| {
            (row.from - from).abs() <= AS_LONG * row.size
                && (row.to - to).abs() <= AS_LONG * row.size
        };
        let [mut above, mut below] = sides;
        let (over, under) = match (above.len(), below.len()) {
            (0, 0) => return Ok((None, None)),
            (0, _) => (0, below.iter().rposition(as_long).unwrap_or(0)),
            (_, 0) => (above.iter().rposition(as_long).unwrap_or(0), 0),
            (rows, others) => {
                let pairs = (0..rows).flat_map(|over| (0..others).map(move |under| (over, under)));
                let pairs = pairs.filter(|(over, under)| as_large(&above[*over], &below[*under]));
                let outermost = pairs.min_by_key(|(over, under)| over + under);
                outermost.unwrap_or((0, 0))
            }
        };
        let take =
            |rows: &mut Vec<Line>, at: usize| (at < rows.len()).then(|| rows.swap_remove(at));
        Ok((take(&mut above, over), take(&mut below, under)))
    }

    /// The row nearest the bar at `bar` on one side of it, all of it between the
    /// bar's ends.
    fn side(&mut self, bar: usize, above: bool) -> Result<Option<Line>, Overrun> {
        self.spend(self.atoms.len() + self.rules.len())?;
        let line = self.rules[bar].bar;
        let long = line.to - line.from;
        // Another as long ends what is this one's.
        let others = self.rules.iter().enumerate();
        let bound = others
            .filter(|(at, other)| {
                let other = (!other.read && *at != bar).then_some(other.bar);
                other.is_some_and(|other| {
                    (other.at > line.at) == above
                        && other.to - other.from >= 0.95 * long
                        && other.from < line.to
                        && other.to > line.from
                })
            })
            .map(|(_, other)| other.bar.at)
            .min_by(|a, b| (a - line.at).abs().total_cmp(&(b - line.at).abs()));
        let mut ids = self.free();
        ids.retain(|at| {
            let Atom { ink, place, .. } = &self.atoms[*at];
            let slack = PAST_ENDS * place.sizes.0;
            let middle = ink.mid_y();
            place.from >= line.from - slack
                && place.to <= line.to + slack
                && (middle > line.at) == above
                && bound.is_none_or(|bound| (middle < bound) == above)
        });
        let ink = super::zones::stretch(&line);
        let line = self.nearest_line(&ids, ink, !above, (0.1, FROM_BAR))?;
        Ok(line.map(|(line, _)| line))
    }

    /// Reads the bar at `bar` with the rows `above` and `below` it: as a
    /// fraction's, or as a line over or under the one there is.
    fn read_bar(&mut self, bar: usize, above: Option<Line>, below: Option<Line>) {
        let line = self.rules[bar].bar;
        let long = line.to - line.from;
        let (name, rows, token) = match (above, below) {
            (Some(above), Some(below)) => ("mfrac", vec![above, below], None),
            (Some(above), None) => ("munder", vec![above], Some(Built::operator("_"))),
            (None, Some(below)) => ("mover", vec![below], Some(Built::operator("\u{00AF}"))),
            (None, None) => return,
        };
        let mut span = (line.at, line.at);
        for row in &rows {
            if token.is_some() && (row.to - row.from - long).abs() > AS_LONG * row.size {
                return;
            }
            span = (span.0.min(row.span.0), span.1.max(row.span.1));
        }
        let mut whole = MathElement::holding(name, Vec::new());
        let (place, between) = match rows.first() {
            Some(row) if token.is_some() => {
                whole = whole.with(
                    if name == "mover" {
                        "accent"
                    } else {
                        "accentunder"
                    },
                    "true",
                );
                self.stand(row)
            }
            _ => {
                // Its parts are as large as its row, or a size smaller.
                let parts = rows.iter().map(|row| match self.stand(row) {
                    (_, Some(between)) => between,
                    (place, None) => place.sizes,
                });
                let parts = parts.reduce(|a, b| {
                    let both = (a.0.max(b.0), a.1.min(b.1));
                    if both.0 <= both.1 {
                        both
                    } else {
                        (both.0, both.0)
                    }
                });
                let (low, high) = parts.unwrap_or_default();
                let place = Place {
                    kind: Kind::Symbol,
                    from: line.from,
                    to: line.to,
                    sizes: (low, low),
                    baseline: None,
                    axis: line.at,
                    span,
                    grows: false,
                    radical: false,
                    leads: false,
                    limits: FROM_OTHER,
                };
                (place, Some((low, 2.0 * high)))
            }
        };
        let place = Place {
            from: line.from.min(place.from),
            to: line.to.max(place.to),
            span,
            ..place
        };
        self.rules[bar].read = true;
        self.enclose(whole, None, rows, token, (place, between));
    }
}

/// The atoms of the row `row` with all that hangs on it, in order.
pub(super) fn within(row: &[Hung]) -> Vec<usize> {
    let mut atoms = Vec::new();
    let mut left: Vec<&Hung> = row.iter().collect();
    while let Some(hung) = left.pop() {
        atoms.push(hung.atom);
        left.extend(hung.scripts.iter().flat_map(|script| &script.row));
    }
    crate::sort::ascending(&mut atoms);
    atoms
}

/// How far the box `ink` stands from `other` along the page, over it or under
/// it; negative where the two lap.
fn off(ink: Rect, other: Rect, over: bool) -> f64 {
    if over {
        ink.y0 - other.y1
    } else {
        other.y0 - ink.y1
    }
}

/// Whether the middle of `ink` is over the box `other`, or under it, no further
/// off than `reach`: what is within the height of two delimiters is of what
/// they enclose.
fn is_off(ink: Rect, other: Rect, reach: f64) -> bool {
    let off = (ink.mid_y() - other.y1).max(other.y0 - ink.mid_y());
    (0.0..=reach).contains(&off)
}

/// Whether `other` is on the side of `ink` that what `ink` is drawn over, or
/// under where not `over`, stands on.
fn is_beyond(ink: Rect, other: Rect, over: bool) -> bool {
    (other.mid_y() < ink.mid_y()) == over
}

#[cfg(test)]
mod tests {
    use super::super::tree::tests::{together, unit};
    use super::super::units::Unit;
    use super::*;

    fn letter(text: &str, from: f64, baseline: f64, size: f64) -> Unit {
        unit(text, Kind::Letter, from, 0.5 * size, baseline, size)
    }

    fn bar(from: f64, to: f64, at: f64) -> Bar {
        Bar {
            from,
            to,
            at,
            thick: 0.4,
        }
    }

    /// A mark `wide` long whose ink stands from `foot` to two over it.
    fn mark(text: &str, from: f64, wide: f64, foot: f64) -> Unit {
        let mut mark = unit(text, Kind::Operator, from, wide, foot, 10.0);
        mark.ink.y1 = foot + 2.0;
        mark
    }

    /// The units and bars together, as markup; nothing where they are not read.
    fn tree(units: Vec<Unit>, bars: Vec<Bar>) -> String {
        together(units, bars).map_or(String::new(), |(markup, _)| markup)
    }

    /// A bar over a row that is as long as it is a line over it, and one under
    /// it a line under it. A formula with a bar that is neither has no tree.
    #[test]
    fn a_bar_as_long_as_a_row_is_a_line() {
        let row = || vec![letter("a", 0.0, 0.0, 10.0), letter("b", 5.0, 0.0, 10.0)];
        let own = "<mrow><mi>a</mi><mi>b</mi></mrow>";
        assert_eq!(
            tree(row(), vec![bar(0.0, 10.0, 8.0)]),
            format!("<mover accent=\"true\">{own}<mo>\u{AF}</mo></mover>")
        );
        assert_eq!(
            tree(row(), vec![bar(0.0, 10.0, -1.0)]),
            format!("<munder accentunder=\"true\">{own}<mo>_</mo></munder>")
        );
        assert_eq!(tree(row(), vec![]), "<mi>a</mi><mi>b</mi>");
        assert_eq!(tree(row(), vec![bar(-6.0, 16.0, 8.0)]), "");
        assert_eq!(tree(row(), vec![bar(0.0, 10.0, 80.0)]), "");
    }

    /// Of bars as long as one another each is read with what is its own: a line
    /// over a numerator or under a denominator before the fraction, and of two
    /// fractions the one with the smaller parts.
    #[test]
    fn bars_as_long_as_one_another_are_read_inside_out() {
        let bars = |heights: [f64; 2]| heights.map(|at| bar(0.0, 5.0, at)).to_vec();
        let lined = "<mover accent=\"true\"><mi>a</mi><mo>\u{AF}</mo></mover>";
        assert_eq!(
            tree(
                vec![letter("a", 0.0, 3.0, 10.0), letter("b", 0.0, -9.0, 10.0)],
                bars([11.0, 0.0])
            ),
            format!("<mfrac>{lined}<mi>b</mi></mfrac>")
        );
        let lined = "<munder accentunder=\"true\"><mi>b</mi><mo>_</mo></munder>";
        assert_eq!(
            tree(
                vec![letter("a", 0.0, 3.0, 10.0), letter("b", 0.0, -9.0, 10.0)],
                bars([0.0, -10.0])
            ),
            format!("<mfrac><mi>a</mi>{lined}</mfrac>")
        );
        let half = "<mfrac><mi>b</mi><mi>c</mi></mfrac>";
        assert_eq!(
            tree(
                vec![
                    letter("b", 0.75, 12.0, 7.0),
                    letter("c", 0.75, 4.0, 7.0),
                    letter("d", 0.0, -9.0, 10.0),
                ],
                bars([10.5, 0.0])
            ),
            format!("<mfrac>{half}<mi>d</mi></mfrac>")
        );
        assert_eq!(
            tree(
                vec![
                    letter("a", 0.0, 3.0, 10.0),
                    letter("b", 0.75, -7.0, 7.0),
                    letter("c", 0.75, -15.0, 7.0),
                ],
                bars([0.0, -8.5])
            ),
            format!("<mfrac><mi>a</mi>{half}</mfrac>")
        );
    }

    /// The row over a radical sign's hook is its index, a fraction too; the
    /// superscript of what is before the sign ends before the hook does, and
    /// what stands over a bar that the sign is under is no part of it.
    #[test]
    fn an_index_stands_over_the_hook_of_its_sign() {
        let radical = |before: Vec<Unit>, mut bars: Vec<Bar>| {
            let mut sign = unit("\u{221A}", Kind::Operator, 20.0, 8.0, -1.0, 10.0);
            (sign.ink.y0, sign.ink.y1) = (-1.5, 9.8);
            let mut units = vec![sign, letter("y", 28.0, 0.0, 10.0)];
            units.extend(before);
            bars.push(bar(28.0, 33.0, 9.6));
            tree(units, bars)
        };
        assert_eq!(radical(vec![], vec![]), "<msqrt><mi>y</mi></msqrt>");
        let index = || letter("n", 20.5, 5.4, 6.0);
        assert_eq!(
            radical(vec![index()], vec![]),
            "<mroot><mi>y</mi><mi>n</mi></mroot>"
        );
        let half = vec![letter("a", 20.75, 9.4, 5.0), letter("b", 20.75, 4.2, 5.0)];
        assert_eq!(
            radical(half, vec![bar(20.0, 24.0, 8.6)]),
            "<mroot><mi>y</mi><mfrac><mi>a</mi><mi>b</mi></mfrac></mroot>"
        );
        let power = vec![letter("x", 12.0, 0.0, 10.0), letter("n", 17.0, 4.0, 6.0)];
        assert_eq!(
            radical(power, vec![]),
            "<msup><mi>x</mi><mi>n</mi></msup><msqrt><mi>y</mi></msqrt>"
        );
        // Under a fraction's bar, over which a row as small stands.
        let over = letter("n", 23.5, 12.6, 6.0);
        assert_eq!(
            radical(vec![over], vec![bar(20.0, 33.0, 11.2)]),
            "<mfrac><mi>n</mi><msqrt><mi>y</mi></msqrt></mfrac>"
        );
    }

    /// A mark is of what stands between its ends, or of the one letter it is
    /// centred on; and one over another is over what that is of with it.
    #[test]
    fn a_mark_is_of_what_it_covers() {
        let row = || {
            vec![
                letter("a", 0.0, 0.0, 10.0),
                letter("b", 5.0, 0.0, 10.0),
                letter("c", 10.0, 0.0, 10.0),
            ]
        };
        let with = |marks: Vec<Unit>| {
            let mut units = row();
            units.extend(marks);
            tree(units, vec![])
        };
        let over = |base: &str, mark: &str| {
            format!("<mover accent=\"true\">{base}<mo>{mark}</mo></mover>")
        };
        let all = "<mrow><mi>a</mi><mi>b</mi><mi>c</mi></mrow>";
        assert_eq!(
            with(vec![mark("\u{2192}", 0.0, 15.0, 7.4)]),
            over(all, "\u{2192}")
        );
        assert_eq!(
            with(vec![mark("^", 5.5, 4.0, 7.4)]),
            format!("<mi>a</mi>{}<mi>c</mi>", over("<mi>b</mi>", "^"))
        );
        assert_eq!(
            with(vec![
                mark("^", 5.5, 4.0, 7.4),
                mark("\u{2192}", 0.0, 15.0, 10.0)
            ]),
            over(
                &format!(
                    "<mrow><mi>a</mi>{}<mi>c</mi></mrow>",
                    over("<mi>b</mi>", "^")
                ),
                "\u{2192}"
            )
        );
        // Over all that an arrow is as long as, though its face draws it shorter.
        let mut arrow = mark("\u{2192}", -0.5, 16.0, 7.4);
        (arrow.ink.x0, arrow.ink.x1) = (4.0, 11.0);
        assert_eq!(with(vec![arrow]), over(all, "\u{2192}"));
        // An arrow between two operands of its row is no mark, though a script
        // of the one goes on over it.
        let mut arrow = mark("\u{2192}", 7.0, 10.0, 1.5);
        arrow.baseline = 0.0;
        let map = vec![
            letter("a", 0.0, 0.0, 10.0),
            arrow,
            letter("b", 19.0, 0.0, 10.0),
            letter("n", 24.0, -2.0, 7.0),
        ];
        assert_eq!(
            tree(map, vec![]),
            "<mi>a</mi><mo>\u{2192}</mo><msub><mi>b</mi><mi>n</mi></msub>"
        );
    }

    /// What stands over two tall delimiters is over all that they enclose, a mark
    /// far shorter than they are too; and one over an entry between them is over
    /// that.
    #[test]
    fn a_mark_over_two_tall_delimiters_is_over_what_they_enclose() {
        let fence = |text, kind, from| {
            let mut fence = unit(text, kind, from, 4.0, 0.0, 10.0);
            (fence.ink.y0, fence.ink.y1) = (-10.0, 15.0);
            fence
        };
        let with = |marks: Vec<Unit>, bars: Vec<Bar>| {
            let mut units = vec![
                fence("(", Kind::Open, 0.0),
                letter("a", 6.0, 6.0, 10.0),
                letter("b", 20.0, 6.0, 10.0),
                letter("c", 6.0, -6.0, 10.0),
                letter("d", 20.0, -6.0, 10.0),
                fence(")", Kind::Close, 27.0),
            ];
            units.extend(marks);
            tree(units, bars)
        };
        let row = |cells: [&str; 2]| {
            let cells = cells.map(|cell| format!("<mtd>{cell}</mtd>"));
            format!("<mtr>{}</mtr>", cells.concat())
        };
        let matrix = |first: &str| {
            let rows = [
                row([first, "<mi>b</mi>"]),
                row(["<mi>c</mi>", "<mi>d</mi>"]),
            ];
            format!(
                "<mrow><mo stretchy=\"true\">(</mo><mtable>{}</mtable>\
                 <mo stretchy=\"true\">)</mo></mrow>",
                rows.concat()
            )
        };
        let over = |base: &str, mark: &str| {
            format!("<mover accent=\"true\">{base}<mo>{mark}</mo></mover>")
        };
        let [a, plain] = ["<mi>a</mi>".to_owned(), matrix("<mi>a</mi>")];
        assert_eq!(with(vec![], vec![]), plain);
        let hat = |from: f64, foot: f64| mark("^", from, 4.0, foot);
        assert_eq!(with(vec![hat(13.5, 15.4)], vec![]), over(&plain, "^"));
        let arrow = mark("\u{2192}", 0.0, 31.0, 15.4);
        assert_eq!(with(vec![arrow], vec![]), over(&plain, "\u{2192}"));
        let line = bar(0.0, 31.0, 16.0);
        assert_eq!(with(vec![], vec![line]), over(&plain, "\u{AF}"));
        let entry = matrix(&over(&a, "^"));
        assert_eq!(with(vec![hat(6.5, 13.4)], vec![]), entry);
        assert_eq!(
            with(vec![hat(6.5, 13.4), hat(13.5, 16.4)], vec![]),
            over(&entry, "^")
        );
    }

    /// Marks as wide as one another are read from the nearest to what they are
    /// of, though the further is the narrower by what rounding leaves.
    #[test]
    fn marks_as_wide_as_one_another_are_read_from_the_nearest() {
        let units = vec![
            letter("a", 0.0, 0.0, 10.0),
            mark("\u{2192}", -0.4, 5.8, 10.6),
            mark("^", -0.41, 5.82, 7.4),
        ];
        let hat = "<mover accent=\"true\"><mi>a</mi><mo>^</mo></mover>";
        assert_eq!(
            tree(units, vec![]),
            format!("<mover accent=\"true\">{hat}<mo>\u{2192}</mo></mover>")
        );
    }

    /// What two delimiters under a radical's bar enclose is read before the
    /// radical is, which is of one row then.
    #[test]
    fn a_root_over_two_rows_between_delimiters_is_read() {
        let fence = |text, kind, from| {
            let mut fence = unit(text, kind, from, 4.0, 0.0, 10.0);
            (fence.ink.y0, fence.ink.y1) = (-10.0, 15.0);
            fence
        };
        let mut sign = unit("\u{221A}", Kind::Operator, 0.0, 8.0, -1.0, 10.0);
        (sign.ink.y0, sign.ink.y1) = (-11.0, 17.0);
        let units = vec![
            sign,
            fence("(", Kind::Open, 8.0),
            letter("n", 13.0, 6.8, 10.0),
            letter("k", 13.0, -6.8, 10.0),
            fence(")", Kind::Close, 19.0),
        ];
        assert_eq!(
            tree(units, vec![bar(8.0, 23.0, 16.8)]),
            "<msqrt><mrow><mo stretchy=\"true\">(</mo>\
             <mfrac linethickness=\"0\"><mi>n</mi><mi>k</mi></mfrac>\
             <mo stretchy=\"true\">)</mo></mrow></msqrt>"
        );
    }

    /// An arrow is as long as what it is over: longer than a fraction's bar it is
    /// over the fraction, and where the bar is as long as it over what stands
    /// there, however short its face draws it.
    #[test]
    fn an_arrow_longer_than_a_bar_is_over_the_fraction() {
        let read = |long: f64| {
            let mut arrow = mark("\u{2192}", 0.0, 12.0, 10.4);
            (arrow.ink.x0, arrow.ink.x1) = (2.5, 9.5);
            let units = vec![
                letter("a", 3.5, 3.0, 10.0),
                letter("b", 3.5, -9.0, 10.0),
                arrow,
            ];
            tree(units, vec![bar(6.0 - long / 2.0, 6.0 + long / 2.0, 0.0)])
        };
        let half = "<mfrac><mi>a</mi><mi>b</mi></mfrac>";
        assert_eq!(
            read(11.0),
            format!("<mover accent=\"true\">{half}<mo>\u{2192}</mo></mover>")
        );
        let arrow = "<mover accent=\"true\"><mi>a</mi><mo>\u{2192}</mo></mover>";
        assert_eq!(read(12.0), format!("<mfrac>{arrow}<mi>b</mi></mfrac>"));
    }

    /// Fractions in one another, and marks on one another, hundreds deep are
    /// read on a small stack, and those past the cap as their tokens.
    #[test]
    fn frames_deeper_than_the_cap_are_their_tokens() {
        let levels = 600;
        let (mut units, mut bars) = (Vec::new(), Vec::new());
        for level in 0..levels {
            // Each denominator is the next fraction, two shorter at both ends.
            let (from, at) = (2.0 * f64::from(level), -14.0 * f64::from(level));
            let to = 4.0 * f64::from(levels) - from;
            units.push(letter("x", (from + to) / 2.0 - 2.5, at + 3.0, 10.0));
            bars.push(bar(from, to, at));
        }
        let last = -14.0 * f64::from(levels);
        units.push(letter("y", 2.0 * f64::from(levels) - 2.5, last + 3.0, 10.0));
        let mut marked = vec![letter("x", 0.0, 0.0, 10.0)];
        for level in 0..levels {
            marked.push(mark("\u{2192}", 0.0, 5.0, 7.4 + 2.5 * f64::from(level)));
        }
        for (units, bars) in [(units, bars), (marked, vec![])] {
            let count = units.len();
            let read = std::thread::Builder::new()
                .stack_size(512 * 1024)
                .spawn(move || together(units, bars))
                .expect("a thread");
            let (markup, deep) = read.join().expect("it is read").expect("a tree");
            assert!(deep);
            assert_eq!(
                markup.matches("<mi>").count() + markup.matches("<mo>").count(),
                count
            );
            assert!(super::super::element::canonical(&format!("<math>{markup}</math>")).is_some());
        }
    }
}
