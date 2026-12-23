//! The clips a paragraph's text is drawn under, and what of it each leaves to be seen where
//! that goes: no operator draws outside of one (8.5.4) (`docs/design/text-editing.md`,
//! "Writing it back").

use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;

use tinker_pdf_content::objects::{ClipSource, DrawnState, StreamObjects};
use tinker_pdf_content::PathSegment;

use super::carry::{Drawn, Stream};
use super::insert::corners;
use super::outlines::{Held, Looks, Point, Strip};
use super::paragraph::Found;
use super::room::GIVE_EMS;
use super::stretch::{length, Baseline, Stood};

/// How often a piece of a clip's outline is held against the text of a paragraph, before
/// nothing more of that is taken to be inside of any.
const LOOKS: usize = 1 << 22;

/// The outline `segments` make, to be told from others.
fn outline(segments: &[PathSegment]) -> Vec<u64> {
    let mut out = Vec::with_capacity(3 * segments.len());
    for segment in segments {
        let (kind, points): (u64, &[f64]) = match segment {
            PathSegment::MoveTo { x, y } => (0, &[*x, *y]),
            PathSegment::LineTo { x, y } => (1, &[*x, *y]),
            PathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => (2, &[*x1, *y1, *x2, *y2, *x3, *y3]),
            PathSegment::Close => (3, &[]),
        };
        out.push(kind);
        out.extend(points.iter().map(|point| point.to_bits()));
    }
    out
}

/// For each clip of the stream `read` the first of them that clips as it does.
pub(super) fn alike(read: &StreamObjects) -> Rc<[usize]> {
    // A clip is made inside the one around it, which is before it.
    let mut clips: Vec<usize> = Vec::with_capacity(read.clips.len());
    let mut known = BTreeMap::new();
    for (at, clip) in read.clips.iter().enumerate() {
        let around = clip.around.and_then(|around| clips.get(around).copied());
        let same = match &clip.made_by {
            ClipSource::Path {
                segments, even_odd, ..
            } => {
                let own = (around, *even_odd, outline(segments));
                *known.entry(own).or_insert(at)
            }
            ClipSource::Text(_) | ClipSource::Unkept => at,
        };
        clips.push(same);
    }
    clips.into()
}

/// Which side of the way from `from` to `to` a place is on: the left for more than nothing,
/// by as much as it is off that way times how long that is.
fn turn(from: Point, to: Point, at: Point) -> f64 {
    (to.0 - from.0) * (at.1 - from.1) - (to.1 - from.1) * (at.0 - from.0)
}

/// Runs of a paragraph that follow one another in the stream, all under one clip.
struct Runs {
    first: usize,
    last: usize,
    /// Which of [`Clips::all`] that is.
    clip: usize,
}

/// A clip some of the text of a paragraph is drawn under.
struct Clip<'p> {
    /// The state of a run that is.
    state: &'p DrawnState,
    /// Where text of the paragraph stood under it, by the number of its line.
    was: BTreeMap<usize, Strip>,
}

/// The clips of one paragraph.
pub(super) struct Clips<'h, 'p> {
    streams: &'h [Stream<'p>],
    /// What the text stands along, and how far out of a clip something may stand and not be
    /// seen to be cut.
    on: Baseline,
    give: f64,
    all: Vec<Clip<'p>>,
    /// Its runs, in the order of the stream, and which of these have shown what stood on each
    /// line.
    runs: Vec<Runs>,
    stood: BTreeMap<usize, Vec<usize>>,
    looks: Looks,
}

impl<'h, 'p> Clips<'h, 'p> {
    /// Those of `found`, which the last of `streams` draws; `alike` has which of the clips of
    /// that are the same, and `stands` the corners each glyph stands between.
    pub(super) fn of(
        found: &Found,
        streams: &'h [Stream<'p>],
        alike: impl FnOnce() -> Rc<[usize]>,
        stands: impl Fn(&Stood) -> Option<[Point; 4]>,
    ) -> Option<Clips<'h, 'p>> {
        let read = streams.last()?.read;
        let on = found.frame.lines.first()?.baseline;
        let runs = crate::sort::set(found.glyphs().map(|glyph| glyph.run));
        let states = runs.into_iter().filter_map(|run| {
            let object = read.objects.get(run)?;
            Some((run, &*object.state))
        });
        let states: Vec<(usize, &DrawnState)> = states.collect();
        let clips = crate::sort::set(states.iter().map(|(_, state)| state.clip));
        let alike = if clips.len() > 1 {
            alike()
        } else {
            Rc::default()
        };
        let mut out = Clips {
            streams,
            on,
            give: GIVE_EMS * on.tall,
            all: Vec::new(),
            runs: Vec::new(),
            stood: BTreeMap::new(),
            looks: Looks::new(LOOKS),
        };
        let mut known: BTreeMap<Option<usize>, usize> = BTreeMap::new();
        for (run, state) in states {
            let same = |clip: usize| alike.get(clip).copied().unwrap_or(clip);
            let clip = *known.entry(state.clip.map(same)).or_insert_with(|| {
                let was = BTreeMap::new();
                out.all.push(Clip { state, was });
                out.all.len() - 1
            });
            match out.runs.last_mut().filter(|last| last.clip == clip) {
                Some(last) => last.last = run,
                None => out.runs.push(Runs {
                    first: run,
                    last: run,
                    clip,
                }),
            }
        }
        for (line, (stretch, _)) in found.lines.iter().enumerate() {
            for glyph in &stretch.glyphs {
                let was = stands(glyph).map(|corners| out.strip(corners));
                let Some((was, at)) = was.zip(out.at(glyph.run)) else {
                    continue;
                };
                let stood = out.stood.entry(line).or_default();
                if stood.last() != Some(&at) {
                    stood.push(at);
                }
                let clip = out.runs.get(at).map(|runs| runs.clip);
                if let Some(clip) = clip.and_then(|clip| out.all.get_mut(clip)) {
                    let stood = clip.was.entry(line).or_insert(was);
                    *stood = stood.with(was);
                }
            }
        }
        Some(out)
    }

    /// Whether all of the text is under one clip.
    pub(super) fn is_one(&self) -> bool {
        self.all.len() < 2
    }

    fn strip(&self, corners: [Point; 4]) -> Strip {
        Strip::around(corners.into_iter().map(|corner| self.place(corner)))
    }

    /// Where `point` is along the lines and across them.
    fn place(&self, point: Point) -> Point {
        (self.on.at(point), self.on.off(point))
    }

    /// Which of its runs the one at `run` in the stream is among.
    fn at(&self, run: usize) -> Option<usize> {
        let at = self.runs.partition_point(|own| own.last < run);
        self.runs.get(at).filter(|own| own.first <= run).map(|_| at)
    }

    /// From where to where in the stream a run that shows what stands between `corners`, on
    /// the line `line`, is under no clip that cuts it: about the one at `home`, or else about
    /// one that showed something of that line, or of the last there was. Where there is none
    /// it is `home` alone.
    pub(super) fn free(&self, home: usize, line: usize, corners: [Point; 4]) -> Range<usize> {
        // Under one clip no run is any better than another.
        let Some(own) = self.at(home).filter(|_| !self.is_one()) else {
            return 0..usize::MAX;
        };
        let strip = self.strip(corners);
        let clip = |at: usize| self.runs.get(at).map(|runs| runs.clip);
        let holds = |at: usize| clip(at).is_some_and(|clip| self.holds(clip, Some(line), &strip));
        let stood = self.stood.get(&line);
        let stood = stood.or_else(|| self.stood.values().next_back());
        let there = stood.into_iter().flatten().copied();
        let found = std::iter::once(own).chain(there).find(|at| holds(*at));
        let Some(found) = found else {
            return home..home + 1;
        };
        let before = (0..found).rev().find(|at| !holds(*at));
        let before = before.and_then(|at| self.runs.get(at));
        let after = (found + 1..self.runs.len()).find(|at| !holds(*at));
        let after = after.and_then(|at| self.runs.get(at));
        before.map_or(0, |runs| runs.last + 1)..after.map_or(usize::MAX, |runs| runs.first)
    }

    /// Whether the run at `run` is under a clip that cuts something of what it shows: `stands`
    /// has the line each is on and the corners it goes between, one line after another.
    pub(super) fn cuts(
        &self,
        run: usize,
        stands: impl Iterator<Item = (usize, [Point; 4])>,
    ) -> bool {
        let own = self.at(run).and_then(|at| self.runs.get(at));
        let strips = stands.map(|(line, corners)| (line, self.strip(corners)));
        let strips: Vec<(usize, Strip)> = strips.collect();
        own.is_some_and(|own| !self.holds_all(own.clip, &strips))
    }

    /// Whether the clip `clip` cuts none of `strips`: all of them together, or else the one
    /// half of them and the other.
    fn holds_all(&self, clip: usize, strips: &[(usize, Strip)]) -> bool {
        let [(first, strip), rest @ ..] = strips else {
            return true;
        };
        let all = rest.iter().fold(*strip, |all, (_, strip)| all.with(*strip));
        let line = rest.iter().all(|(line, _)| line == first).then_some(*first);
        if self.holds(clip, line, &all) {
            return true;
        }
        let (one, other) = strips.split_at(strips.len() / 2);
        !one.is_empty() && self.holds_all(clip, one) && self.holds_all(clip, other)
    }

    /// Whether the clip `clip`, and each around that, cuts no more of `strip`, on the line
    /// `line` where it is on one, than it did of what stood there: it goes past one of three
    /// or four straight sides by no more than anything did, or no further along the line than
    /// the text of that.
    fn holds(&self, clip: usize, line: Option<usize>, strip: &Strip) -> bool {
        let Some(clip) = self.all.get(clip).filter(|_| self.looks.take()) else {
            return false;
        };
        let was = line.and_then(|line| clip.was.get(&line));
        if was.is_some_and(|was| strip.less(self.give).is_in(was)) {
            return true;
        }
        let drawn = Drawn {
            streams: self.streams,
            state: clip.state,
        };
        let held = Held {
            place: &|point| self.place(point),
            looks: &self.looks,
            give: self.give,
        };
        drawn.is_under(|outline| {
            // Nothing says how far one of text goes, or one that was not kept.
            let Some((segments, even_odd)) = outline else {
                return false;
            };
            match corners(segments).and_then(|corners| self.sides(&corners)) {
                Some(sides) => sides.into_iter().all(|side| {
                    let is = self.out(side, strip).map(|is| is - self.give);
                    let was = || clip.was.values().filter_map(|was| self.out(side, was));
                    is.is_some_and(|is| is <= 0.0 || was().any(|was| is <= was))
                }),
                None => held.is_inside(segments, even_odd, strip),
            }
        })
    }

    /// How far `strip` goes past the side from `from` to `to`, on the left of which the clip
    /// is: less than nothing where it is all inside of that. `None` where no look is left.
    fn out(&self, (from, to): (Point, Point), strip: &Strip) -> Option<f64> {
        let long = length((to.0 - from.0, to.1 - from.1));
        let out = strip.corners().map(|corner| -turn(from, to, corner) / long);
        let out = out.into_iter().fold(f64::NEG_INFINITY, f64::max);
        self.looks.take().then_some(out)
    }

    /// The sides of the shape with `corners`, each with that on its left; `None` where a
    /// corner is pushed in, or it covers nothing.
    fn sides(&self, corners: &[Point]) -> Option<Vec<(Point, Point)>> {
        let corners: Vec<Point> = corners.iter().map(|corner| self.place(*corner)).collect();
        let next = corners.iter().cycle().skip(1);
        let sides = corners.iter().copied().zip(next.copied());
        let sides: Vec<(Point, Point)> = sides.filter(|(from, to)| from != to).collect();
        let has_all = |sign: f64| {
            sides.iter().all(|(from, to)| {
                let mut turns = corners.iter().map(|corner| turn(*from, *to, *corner));
                turns.all(|turn| sign * turn >= 0.0)
            })
        };
        match (has_all(1.0), has_all(-1.0)) {
            (true, false) => Some(sides),
            (false, true) => Some(sides.into_iter().map(|(from, to)| (to, from)).collect()),
            _ => None,
        }
    }
}
