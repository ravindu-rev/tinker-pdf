//! Which lines of a page are to be written on (`docs/design/form-detection.md`, "Lines
//! to write on").

use super::boxes::{height, width, ALIKE, COMB_CELL};
use super::ink::{middle, Line};
use super::labels::CLOSE;
use super::net::{Part, IN_LINE};
use super::sweep::{last_holding, nearest, Rect, Way};
use super::{Kind, Sheet, Spot};

/// The least and the most room over a line that is written on, in ems.
const ROOM: (f64, f64) = (0.8, 1.4);

/// The shortest line that is written on, in ems: beside a text, and by itself.
const SHORTEST: (f64, f64) = (1.0, 1.5);

/// How far off a text on the line of a place may be and name it, in ems.
pub(super) const ON_LINE: f64 = 20.0;

/// How far after a line a text may be and say what it is for, in ems.
pub(super) const AFTER: f64 = 1.0;

/// How far under a line its caption may be, in ems, and how much of what the page prints
/// the line of a caption may be as long as.
pub(super) const CAPTION: f64 = 0.6;
const CAPTIONED: f64 = 0.75;

/// How far over a line its question may be, in ems.
pub(super) const OVER_LINE: f64 = 2.5;

/// The least and the most between two lines that are written on together, in ems.
pub(super) const TOGETHER: (f64, f64) = (1.0, 3.0);

/// How much more room than under it there is over a line that a text and the next line
/// follow, turn by turn.
const TURNS: f64 = 1.5;

/// How far past a line's ends a text over or under it may reach, in ems.
pub(super) const PAST: f64 = 1.0;

/// How far the foot of a text that stands on a line may be from it, in ems.
const STANDS: f64 = 0.4;

/// How high an upright line may stand on a line that is written on, in ems: a higher one
/// is the other axis of a chart.
const AXIS: f64 = 3.0;

/// The fewest drawn lines, and the fewest low lines, that are a comb by themselves.
const COMB_LINES: (usize, usize) = (3, 2);

/// A line, or the part of one after a text that stands on it, that may be written on.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    line: Line,
    /// Whether it is one low line by itself.
    single: bool,
    /// Whether it is made of dots.
    leader: bool,
    /// The phrase on its beginning.
    on: Option<usize>,
}

impl Candidate {
    fn rect(&self) -> Rect {
        rect_of(&self.line)
    }
}

fn rect_of(line: &Line) -> Rect {
    (line.from, line.lo, line.to, line.hi)
}

/// What stands next to a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// A phrase.
    Phrase(usize),
    /// Another line of the candidates.
    Line(usize),
    /// Something else.
    Other,
}

/// What stands beside the lines of a page, over them and under them.
struct Around {
    lines: Vec<Rect>,
    /// Every phrase, and whatever else is drawn.
    phrases: Vec<Rect>,
    others: Vec<Rect>,
}

impl Around {
    /// The nearest that way from each of `askers`, no more than `into` within it, and how
    /// far off it is.
    fn nearest(&self, way: Way, askers: &[Rect], into: f64) -> Vec<Option<(Next, f64)>> {
        let mut things = self.lines.clone();
        things.extend(&self.phrases);
        things.extend(&self.others);
        let (lines, phrases) = (self.lines.len(), self.phrases.len());
        let found = nearest(way, &things, askers, into);
        let found = found.into_iter().zip(askers).map(|(at, asker)| {
            let at = at?;
            let gap = way.gap(*asker, *things.get(at)?);
            let next = if at < lines {
                Next::Line(at)
            } else if at < lines + phrases {
                Next::Phrase(at - lines)
            } else {
                Next::Other
            };
            Some((next, gap))
        });
        found.collect()
    }
}

impl Sheet {
    /// The places the page's lines are, but for those that bound its boxes.
    pub(super) fn line_spots(&self) -> Vec<Spot> {
        let mut out = self.tray_combs();
        let candidates = self.candidates();
        if candidates.is_empty() {
            return out;
        }
        let around = self.around(&candidates);
        let rooms = self.rooms(&candidates, &around);
        let mut used = vec![false; candidates.len()];
        for run in self.line_runs(&candidates, &around, &rooms) {
            out.extend(self.line_comb(&run, &candidates, &rooms));
            for at in run {
                if let Some(used) = used.get_mut(at) {
                    *used = true;
                }
            }
        }
        let written = self.written_on(&candidates, &around, &rooms, &used);
        for ((candidate, room), written) in candidates.iter().zip(&rooms).zip(written) {
            if let (Some(room), true) = (room, written) {
                let line = candidate.line;
                out.push(Spot {
                    kind: Kind::Text,
                    rect: (line.from, line.hi, line.to, line.hi + room),
                    drawn: candidate.rect(),
                    line: true,
                    named: Vec::new(),
                    panel: false,
                });
            }
        }
        out
    }

    /// The lines that may be written on: every flat one that is no side of a box, no comb
    /// by itself and no axis, and those that characters draw, each cut where a text that
    /// asks for what comes after it stands on it.
    fn candidates(&self) -> Vec<Candidate> {
        let free = |part: Part| !matches!(part, Part::Side | Part::Tray);
        let drawn = self.ink.flat.iter().zip(&self.flat).zip(&self.meets);
        let drawn = drawn
            .filter(|((_, part), meets)| free(**part) && **meets <= AXIS * self.em)
            .map(|((line, _), _)| Candidate {
                line: *line,
                single: false,
                leader: false,
                on: None,
            });
        let written = self.glyphs.lines.iter().map(|written| Candidate {
            line: written.line,
            single: written.single,
            leader: written.leader,
            on: None,
        });
        let all: Vec<Candidate> = drawn.chain(written).collect();

        // The texts on each, in their order along it.
        let rects: Vec<Rect> = all.iter().map(Candidate::rect).collect();
        let feet: Vec<Rect> = self
            .text
            .phrases
            .iter()
            .map(|p| (p.rect.0, p.rect.1, p.rect.2, p.rect.1 + 0.5 * p.size))
            .collect();
        let into = STANDS * self.em;
        let mut on: Vec<Vec<usize>> = vec![Vec::new(); all.len()];
        for (at, found) in nearest(Way::Under, &rects, &feet, into)
            .into_iter()
            .enumerate()
        {
            let (Some(line), Some(foot)) = (found, feet.get(at)) else {
                continue;
            };
            let near = rects
                .get(line)
                .is_some_and(|rect| Way::Under.gap(*foot, *rect) <= into);
            if let (true, Some(on)) = (near, on.get_mut(line)) {
                on.push(at);
            }
        }
        let mut out = Vec::with_capacity(all.len());
        for (candidate, mut on) in all.into_iter().zip(on) {
            let phrase = |at: &usize| self.text.phrases.get(*at);
            let x0 = |at: &usize| phrase(at).map_or(0.0, |p| p.rect.0);
            crate::sort::by(&mut on, |a, b| x0(a).total_cmp(&x0(b)));
            let line = candidate.line;
            let begins = on
                .first()
                .is_some_and(|first| x0(first) <= line.from + PAST * self.em);
            let ask = on.iter().filter_map(phrase).all(|p| p.colon());
            if !(begins && ask) {
                out.push(candidate);
                continue;
            }
            for (n, at) in on.iter().enumerate() {
                let Some(phrase) = phrase(at) else { continue };
                let to = on.get(n + 1).map_or(line.to, |next| x0(next).min(line.to));
                let from = phrase.rect.2.max(line.from);
                if from < to {
                    out.push(Candidate {
                        line: Line { from, to, ..line },
                        on: Some(*at),
                        ..candidate
                    });
                }
            }
        }
        out
    }

    /// What is on the page beside `candidates`, but for the ticks of its combs.
    fn around(&self, candidates: &[Candidate]) -> Around {
        let boxes = self.cells.iter().map(|cell| cell.outer);
        let drawn = self.images.iter().chain(&self.ink.marks).chain(&self.bars);
        let drawn = drawn.chain(&self.text.others).copied();
        let upright = self.ink.upright.iter().zip(&self.upright);
        let upright = upright.filter(|(_, part)| **part != Part::Tray);
        Around {
            lines: candidates.iter().map(Candidate::rect).collect(),
            phrases: self.text.phrases.iter().map(|p| p.rect).collect(),
            others: boxes
                .chain(drawn)
                .chain(upright.map(|(l, _)| (l.lo, l.from, l.hi, l.to)))
                .collect(),
        }
    }

    /// How much room there is over each candidate to be written in, or `None` for too little:
    /// up to what is printed over it, or to the head of the box it is in.
    fn rooms(&self, candidates: &[Candidate], around: &Around) -> Vec<Option<f64>> {
        let em = self.em;
        // The ends of a text beside a line may reach over its ends by a little.
        let inner: Vec<Rect> = candidates
            .iter()
            .map(|candidate| {
                let line = candidate.line;
                let inset = (0.25 * em).min(line.length() * 0.2);
                let top = line.hi.max(line.lo + 0.01 * self.pt);
                (line.from + inset, line.lo, line.to - inset, top)
            })
            .collect();
        let over = around.nearest(Way::Over, &inner, 0.0);
        // A text that stands on it has its foot under it, and a mark or an image may be drawn
        // across it.
        let foot = |r: &Rect, size: f64| (r.0, r.1 + 0.3 * size, r.2, r.3);
        let phrases = self.text.phrases.iter().map(|p| foot(&p.rect, p.size));
        let feet: Vec<Rect> = phrases.collect();
        let texts = nearest(Way::Over, &feet, &inner, 0.2 * em);
        let solid: Vec<Rect> = self
            .images
            .iter()
            .chain(&self.ink.marks)
            .chain(&self.bars)
            .chain(&self.text.others)
            .chain(&feet)
            .copied()
            .collect();
        let points: Vec<(f64, f64, usize)> = inner
            .iter()
            .flat_map(|r| {
                [0.0, 0.25, 0.5, 0.75, 1.0].map(|share| {
                    let x = r.0 + (r.2 - r.0) * share;
                    (x, r.3 + 0.4 * em, solid.len())
                })
            })
            .collect();
        let across = last_holding(&solid, &points);
        let boxed = self.cell_at(&inner.iter().map(|r| middle(*r)).collect::<Vec<_>>());
        let mut out = Vec::with_capacity(candidates.len());
        for (at, rect) in inner.iter().enumerate() {
            let mut room = ROOM.1 * em;
            if let Some((_, gap)) = over.get(at).copied().flatten() {
                room = room.min(gap);
            }
            if let Some(text) = texts.get(at).copied().flatten() {
                let foot = self.text.phrases.get(text).map(|p| p.rect.1);
                room = room.min(foot.map_or(room, |foot| foot - rect.3));
            }
            if let Some(cell) = boxed.get(at).copied().flatten() {
                let top = self.cells.get(cell).map(|cell| cell.rect.3);
                room = room.min(top.map_or(room, |top| top - rect.3));
            }
            let held = across.iter().skip(at * 5).take(5).any(Option::is_some);
            out.push((!held && room >= ROOM.0 * em).then_some(room));
        }
        out
    }

    /// The runs of equal short lines on one height that a text is written over letter by
    /// letter.
    fn line_runs(
        &self,
        candidates: &[Candidate],
        around: &Around,
        rooms: &[Option<f64>],
    ) -> Vec<Vec<usize>> {
        let asking = self.on_line(candidates);
        let after = around.nearest(Way::After, &asking, 0.0);
        let before = around.nearest(Way::Before, &asking, 0.0);
        let next = |at: usize| {
            let (Next::Line(next), gap) = after.get(at).copied().flatten()? else {
                return None;
            };
            let (back, _) = before.get(next).copied().flatten()?;
            let (a, b) = (candidates.get(at)?, candidates.get(next)?);
            let (long, other) = (a.line.length(), b.line.length());
            let pitch = b.line.from - a.line.from;
            (back == Next::Line(at)
                && rooms.get(next)?.is_some()
                && a.single == b.single
                && gap <= long * (1.0 + ALIKE)
                && (long - other).abs() <= ALIKE * long.max(other)
                && (a.line.at() - b.line.at()).abs() <= 0.1 * self.em
                && COMB_CELL.0 * self.pt <= pitch
                && pitch <= COMB_CELL.1 * self.pt)
                .then_some((next, gap))
        };
        let nexts: Vec<Option<(usize, f64)>> = (0..candidates.len())
            .map(|at| {
                let room = rooms.get(at).is_some_and(Option::is_some);
                room.then(|| next(at)).flatten()
            })
            .collect();
        let mut first = vec![true; candidates.len()];
        for (at, _) in nexts.iter().flatten() {
            if let Some(slot) = first.get_mut(*at) {
                *slot = false;
            }
        }
        let mut out: Vec<Vec<usize>> = Vec::new();
        for start in (0..candidates.len()).filter(|at| first.get(*at) == Some(&true)) {
            let mut run = vec![start];
            let mut at = start;
            let mut least: Option<f64> = None;
            while let Some((next, gap)) = nexts.get(at).copied().flatten() {
                // Equal gaps, as of the cells of a box.
                if least.is_some_and(|least| (gap - least).abs() > self.pt) {
                    out.push(std::mem::take(&mut run));
                    least = None;
                } else {
                    least = least.or(Some(gap));
                }
                run.push(next);
                at = next;
            }
            out.push(run);
        }
        let single = |run: &[usize]| {
            let first = run.first().and_then(|at| candidates.get(*at));
            first.is_some_and(|candidate| candidate.single)
        };
        out.retain(|run| {
            let fewest = if single(run) {
                COMB_LINES.1
            } else {
                COMB_LINES.0
            };
            run.len() >= fewest
        });
        out
    }

    /// The comb that `run` is, each cell as wide as it is from one line to the next.
    fn line_comb(
        &self,
        run: &[usize],
        candidates: &[Candidate],
        rooms: &[Option<f64>],
    ) -> Option<Spot> {
        let first = candidates.get(*run.first()?)?.line;
        let last = candidates.get(*run.last()?)?.line;
        let pitch = (last.from - first.from) / (run.len() - 1) as f64;
        let half = (pitch - first.length()) / 2.0;
        let room = run
            .iter()
            .filter_map(|at| rooms.get(*at).copied().flatten())
            .fold(ROOM.1 * self.em, f64::min);
        Some(Spot {
            kind: Kind::Comb(u32::try_from(run.len()).ok()?),
            rect: (first.from - half, first.hi, last.to + half, first.hi + room),
            drawn: (first.from, first.lo, last.to, first.hi),
            line: true,
            named: Vec::new(),
            panel: false,
        })
    }

    /// The combs that lines with equal ticks standing on them are.
    fn tray_combs(&self) -> Vec<Spot> {
        let lines = self.trays.iter().map(|tray| Candidate {
            line: tray.line,
            single: false,
            leader: false,
            on: None,
        });
        let lines: Vec<Candidate> = lines.collect();
        if lines.is_empty() {
            return Vec::new();
        }
        let rooms = self.rooms(&lines, &self.around(&lines));
        let combs = self.trays.iter().zip(rooms).filter_map(|(tray, room)| {
            let foot = tray.line.hi;
            let top = foot + room?.max(tray.top - foot);
            Some(Spot {
                kind: Kind::Comb(tray.cells),
                rect: (tray.from, foot, tray.to, top),
                drawn: (tray.line.from, tray.line.lo, tray.line.to, top),
                line: false,
                named: Vec::new(),
                panel: false,
            })
        });
        combs.collect()
    }

    /// Each candidate as what stands on its line sees it: as high as a line of text.
    fn on_line(&self, candidates: &[Candidate]) -> Vec<Rect> {
        candidates
            .iter()
            .map(|candidate| {
                let line = candidate.line;
                let half = 0.05 * self.em;
                (line.from, line.at() - half, line.to, line.at() + half)
            })
            .collect()
    }

    /// Which of `candidates` are written on, by what the page has beside them.
    fn written_on(
        &self,
        candidates: &[Candidate],
        around: &Around,
        rooms: &[Option<f64>],
        used: &[bool],
    ) -> Vec<bool> {
        let em = self.em;
        // On a line, a text is as high as the places its line may be written at: from its
        // middle down to a third of an em under its foot.
        let beside = Around {
            lines: candidates
                .iter()
                .map(|candidate| {
                    let r = candidate.rect();
                    (r.0, r.1 - 0.3 * em, r.2, r.3 + 0.3 * em)
                })
                .collect(),
            phrases: self
                .text
                .phrases
                .iter()
                .map(|p| (p.rect.0, p.rect.1 - em / 3.0, p.rect.2, middle(p.rect).1))
                .collect(),
            others: around.others.clone(),
        };
        let asking = self.on_line(candidates);
        let before = beside.nearest(Way::Before, &asking, 0.3 * em);
        let after = beside.nearest(Way::After, &asking, 0.3 * em);
        let of_phrases = beside.nearest(Way::Before, &beside.phrases, 0.0);

        // For each phrase the line it is right over or right under, and for each line the
        // phrases that are.
        let under_of = around.nearest(Way::Under, &around.phrases, 0.2 * em);
        let over_of = around.nearest(Way::Over, &around.phrases, 0.2 * em);
        let lines_of = |of: &[Option<(Next, f64)>]| {
            let mut out: Vec<Vec<(usize, f64)>> = vec![Vec::new(); candidates.len()];
            for (phrase, next) in of.iter().enumerate() {
                if let Some((Next::Line(line), gap)) = next {
                    if let Some(out) = out.get_mut(*line) {
                        out.push((phrase, *gap));
                    }
                }
            }
            out
        };
        let (over, under) = (lines_of(&under_of), lines_of(&over_of));
        let printed = self.printed_width(candidates);
        let phrase = |at: usize| self.text.phrases.get(at);
        // Whether a text stands within a line's length, or as good as.
        let within = |at: usize, line: &Line| {
            phrase(at).is_some_and(|p| {
                p.rect.0 >= line.from - PAST * em && p.rect.2 <= line.to + PAST * em
            })
        };
        let together = self.together(candidates, rooms, &before);
        let turns = self.turns(candidates, rooms, &over, &under);

        let mut order: Vec<usize> = (0..candidates.len()).collect();
        let from = |at: usize| candidates.get(at).map_or(0.0, |c| c.line.from);
        crate::sort::by(&mut order, |a, b| from(*a).total_cmp(&from(*b)));
        let mut out = vec![false; candidates.len()];
        for at in order {
            let Some(candidate) = candidates.get(at) else {
                continue;
            };
            if used.get(at).copied().unwrap_or(true) || rooms.get(at).copied().flatten().is_none() {
                continue;
            }
            let line = candidate.line;
            let next = |of: &[Option<(Next, f64)>]| of.get(at).copied().flatten();
            // What a contents list has after its dots.
            if let (true, Some((Next::Phrase(text), _))) = (candidate.leader, next(&after)) {
                if phrase(text).is_some_and(|p| p.number()) {
                    continue;
                }
            }
            // A text before it, or a line that is written on, with nothing or no more than a
            // sign between them.
            let named = |next: Option<(Next, f64)>, most: f64| {
                matches!(next, Some((Next::Phrase(text), gap))
                    if gap <= most * em && phrase(text).is_some_and(|p| p.names()))
            };
            let goes_on = || {
                let (mut next, mut gap) = next(&before)?;
                if let Next::Phrase(text) = next {
                    phrase(text).filter(|p| !p.names())?;
                    let (further, more) = of_phrases.get(text).copied().flatten()?;
                    (next, gap) = (further, gap.max(more));
                }
                let Next::Line(line) = next else { return None };
                (gap <= em && out.get(line) == Some(&true)).then_some(())
            };
            let beside = candidate.on.is_some()
                || named(next(&before), ON_LINE)
                || named(next(&after), AFTER)
                || goes_on().is_some();
            let mut written = beside && line.length() >= SHORTEST.0 * em;
            if !written && line.length() >= SHORTEST.1 * em {
                let texts = |of: &[Vec<(usize, f64)>], most: f64| -> Vec<usize> {
                    let of = of.get(at).into_iter().flatten();
                    let near = of.filter(|(_, gap)| *gap <= most * em);
                    near.map(|(text, _)| *text).collect()
                };
                let (heads, captions) = (texts(&over, OVER_LINE), texts(&under, CAPTION));
                let together = together.get(at) == Some(&true);
                let caption = matches!(captions.as_slice(), [only]
                    if within(*only, &line) && line.length() <= CAPTIONED * printed);
                let question = matches!(heads.as_slice(), [only]
                    if within(*only, &line)
                        && phrase(*only)
                            .is_some_and(|p| p.colon() || p.question() || together));
                // Several texts in a row under it are what a table's columns hold.
                let row = captions.len() > 1;
                written = !row && (caption || question || together || turns.get(at) == Some(&true));
            }
            if let Some(slot) = out.get_mut(at) {
                *slot = written;
            }
        }
        out
    }

    /// How wide what the page prints is.
    fn printed_width(&self, candidates: &[Candidate]) -> f64 {
        let phrases = self.text.phrases.iter().map(|p| p.rect);
        let cells = self.cells.iter().map(|cell| cell.outer);
        let all = phrases
            .chain(cells)
            .chain(candidates.iter().map(Candidate::rect));
        super::text::union(all).map_or(0.0, width)
    }

    /// Which of `candidates` have another over or under them that begins and ends where they
    /// do, a line of writing away, with nothing between the two. One with a text close `before`
    /// it begins where that does as well: the next line of an answer may begin under it.
    fn together(
        &self,
        candidates: &[Candidate],
        rooms: &[Option<f64>],
        before: &[Option<(Next, f64)>],
    ) -> Vec<bool> {
        let phrases = &self.text.phrases;
        let mut lead: Vec<Option<usize>> = vec![None; candidates.len()];
        let mut follow: Vec<Option<usize>> = vec![None; phrases.len()];
        for (at, candidate) in candidates.iter().enumerate() {
            let close = match before.get(at).copied().flatten() {
                Some((Next::Phrase(text), gap)) if gap <= CLOSE * self.em => Some(text),
                _ => None,
            };
            let text = candidate.on.or(close);
            if let (Some(lead), Some(text)) = (lead.get_mut(at), text) {
                *lead = Some(text);
                if let Some(follow) = follow.get_mut(text) {
                    *follow = Some(at);
                }
            }
        }
        let rects: Vec<Rect> = candidates.iter().map(Candidate::rect).collect();
        let around = self.around(candidates);
        let over = around.nearest(Way::Over, &rects, 0.0);
        let mut out = vec![false; candidates.len()];
        for (at, over) in over.into_iter().enumerate() {
            let other = match over {
                Some((Next::Line(other), _)) => Some(other),
                Some((Next::Phrase(text), _)) => follow.get(text).copied().flatten(),
                _ => None,
            };
            let Some(other) = other else { continue };
            let (Some(a), Some(b)) = (candidates.get(at), candidates.get(other)) else {
                continue;
            };
            let near = IN_LINE * self.pt;
            let text = lead.get(other).copied().flatten();
            let text = text.and_then(|text| phrases.get(text));
            let begins = |from: f64| (a.line.from - from).abs() <= near;
            let gap = b.line.lo - a.line.hi;
            let same = (begins(b.line.from) || text.is_some_and(|text| begins(text.rect.0)))
                && (a.line.to - b.line.to).abs() <= near
                && TOGETHER.0 * self.em <= gap
                && gap <= TOGETHER.1 * self.em;
            let room = |at: usize| rooms.get(at).is_some_and(Option::is_some);
            if same && room(at) && room(other) {
                for at in [at, other] {
                    if let Some(slot) = out.get_mut(at) {
                        *slot = true;
                    }
                }
            }
        }
        out
    }

    /// Which of `candidates` take turns down the page with single texts, two lines or more
    /// with one text between them, and have more room over them than under.
    fn turns(
        &self,
        candidates: &[Candidate],
        rooms: &[Option<f64>],
        over: &[Vec<(usize, f64)>],
        under: &[Vec<(usize, f64)>],
    ) -> Vec<bool> {
        let mut out = vec![false; candidates.len()];
        // The line under the text under each.
        let mut below: Vec<Option<usize>> = vec![None; self.text.phrases.len()];
        for (line, texts) in over.iter().enumerate() {
            if let [(text, _)] = texts.as_slice() {
                if let Some(slot) = below.get_mut(*text) {
                    *slot = Some(line);
                }
            }
        }
        let most = OVER_LINE * self.em;
        for (at, texts) in under.iter().enumerate() {
            let [(text, gap)] = texts.as_slice() else {
                continue;
            };
            let Some(next) = below.get(*text).copied().flatten() else {
                continue;
            };
            let (Some(a), Some(b)) = (candidates.get(at), candidates.get(next)) else {
                continue;
            };
            let room = |at: usize| rooms.get(at).is_some_and(Option::is_some);
            let near = PAST * self.em;
            let below = over
                .get(next)
                .and_then(|texts| texts.first())
                .map_or(f64::INFINITY, |(_, gap)| *gap);
            let text = self.text.phrases.get(*text).map(|p| p.rect);
            let fits = text.is_some_and(|r| {
                r.0 >= a.line.from - near && r.2 <= a.line.to + near && height(r) > 0.0
            });
            // The text is nearer to the line over it, whose own room is over it, than the
            // line under it is to the text.
            if fits
                && room(at)
                && room(next)
                && (a.line.from - b.line.from).abs() <= near
                && *gap <= most
                && below <= most
                && below > TURNS * gap
            {
                for at in [at, next] {
                    if let Some(slot) = out.get_mut(at) {
                        *slot = true;
                    }
                }
            }
        }
        out
    }
}
