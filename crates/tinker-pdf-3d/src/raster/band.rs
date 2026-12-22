//! Some rows of a picture as they are drawn.
//!
//! Every sample keeps the opaque face that is nearest it. What can be seen
//! through is kept beside, by pixel, and lines are laid over the faces when all
//! of those are there. The colours are worked out at last, for what is shown.

use std::cmp::{Ordering, Reverse};

use super::cover::{Edges, Triangle, PARTS, SAMPLES};
use super::stroke::Line;
use super::{Item, Piece, Shares, Stage, Staged};
use crate::budget::Budget;
use crate::facet::Place;
use crate::lighting::Setting;
use crate::scene::Refused;
use crate::surface::{Look, Paints, Surface};

/// What a sample shows that shows nothing.
const NOTHING: u32 = u32::MAX;
/// What a sample shows is a point of a line, by its place in the band's points.
/// Otherwise it is a face, by its place in `kept`.
const LINE: u32 = 1 << 31;

/// How many places there are along a line, over a pixel's length, at which it is
/// asked what lies before it.
const POINTS: f64 = 4.0;

/// A triangle that some sample shows, or has shown.
#[derive(Clone, Copy)]
struct Kept {
    triangle: Triangle,
    item: u32,
    face: u32,
    shares: KeptShares,
}

/// [`Shares`], those of a cut face by their place in the band's.
#[derive(Clone, Copy)]
enum KeptShares {
    Whole([u8; 3]),
    Cut(u32),
}

impl KeptShares {
    /// How much of each corner of the face there is in a place, by how much of
    /// each of the triangle's there is.
    fn of(&self, share: &[f64; 3], cuts: &[[[f64; 3]; 3]]) -> [f64; 3] {
        let mut out = [0.0; 3];
        match self {
            KeptShares::Whole(which) => {
                for (corner, share) in which.iter().zip(share) {
                    out[usize::from(*corner % 3)] = *share;
                }
            }
            KeptShares::Cut(at) => {
                let corners = cuts.get(*at as usize).copied().unwrap_or_default();
                for (corner, share) in corners.iter().zip(share) {
                    for (out, own) in out.iter_mut().zip(corner) {
                        *out += own * share;
                    }
                }
            }
        }
        out
    }
}

/// A face that is seen through, in one pixel.
#[derive(Clone, Copy)]
struct Layer {
    pixel: u32,
    /// The face, by its place in `kept`.
    what: u32,
    /// The samples it has there, a bit for each.
    mask: u16,
}

/// A line to be laid down.
struct Stroke {
    item: u32,
    /// Which of the item's marks it is.
    mark: u32,
    line: Line,
    /// How much of the mark's second end there is in each of the line's: nought
    /// and one, but where the mark is cut.
    along: [f64; 2],
    /// How many points there are along it, and which of them the band has: from
    /// this one on, at this place among the band's.
    count: u32,
    first: u32,
    at: u32,
}

/// A place in the middle of a line, which speaks for the part of the line that
/// is nearest it.
struct Point {
    at: [i32; 2],
    near: f64,
    stroke: u32,
    /// Whether something opaque lies before it.
    hidden: bool,
}

/// A face that lies over a point, or that a point is seen through to.
struct Over {
    point: u32,
    before: bool,
    near: f64,
    what: u32,
}

/// The rows, and what is in them.
pub(super) struct Band<'p> {
    stage: &'p Stage,
    items: &'p [Item<'p>],
    setting: &'p Setting,
    paints: &'p Paints,
    ground: [f64; 3],
    width: i64,
    /// How many pixels round the band's own a line in it may have its middle in.
    margin: i64,
    rows: [i64; 2],
    /// How near what each sample shows is.
    near: Vec<f64>,
    /// What that is: [`NOTHING`], a face, or a [`LINE`]'s point.
    what: Vec<u32>,
    held: Held,
}

/// What takes room by how much of it there is.
#[derive(Default)]
struct Held {
    kept: Vec<Kept>,
    cuts: Vec<[[f64; 3]; 3]>,
    layers: Vec<Layer>,
    strokes: Vec<Stroke>,
    points: Vec<Point>,
    over: Vec<Over>,
    /// The points by the pixels they are in, those of the margin too: where in
    /// `order` those of each pixel begin.
    starts: Vec<u32>,
    order: Vec<u32>,
}

impl<'p> Band<'p> {
    /// What draws bands of a picture so many pixels wide.
    pub(super) fn new(of: &'p Staged<'p>, ground: [f64; 3], width: i64) -> Band<'p> {
        let widest = of.items.iter().map(|item| item.half).max().unwrap_or(0);
        Band {
            stage: &of.stage,
            items: &of.items,
            setting: &of.setting,
            paints: &of.paints,
            ground,
            width,
            margin: widest.div_euclid(PARTS) + 2,
            rows: [0; 2],
            near: Vec::new(),
            what: Vec::new(),
            held: Held::default(),
        }
    }

    /// How many bytes the samples of so many pixels take.
    pub(super) fn samples(pixels: u64) -> u64 {
        pixels * (SAMPLES * (size_of::<f64>() + size_of::<u32>())) as u64
    }

    /// Draws rows of the picture into their pixels.
    ///
    /// Rows with more to be seen through, or more lines, than there is room for
    /// are drawn in halves.
    pub(super) fn draw(
        &mut self,
        rows: [i64; 2],
        out: &mut [[u16; 3]],
        budget: &mut Budget,
    ) -> Result<(), Refused> {
        let before = budget.bytes();
        self.rows = rows;
        let drawn = self.filled(budget).and_then(|()| self.show(out, budget));
        budget.settle(before, 0);
        let half = (rows[1] - rows[0]) / 2;
        match drawn {
            Err(Refused::TooLarge) if half > 0 => {
                self.held = Held::default();
                let (above, below) = out.split_at_mut((half * self.width) as usize);
                let middle = rows[0] + half;
                self.draw([rows[0], middle], above, budget)?;
                self.draw([middle, rows[1]], below, budget)
            }
            drawn => drawn,
        }
    }

    /// Lays down whatever is in the band's rows.
    fn filled(&mut self, budget: &mut Budget) -> Result<(), Refused> {
        let samples = ((self.rows[1] - self.rows[0]) * self.width) as usize * SAMPLES;
        budget.sample(samples as u64)?;
        self.near.clear();
        self.near.resize(samples, f64::NEG_INFINITY);
        self.what.clear();
        self.what.resize(samples, NOTHING);
        let Held {
            kept,
            cuts,
            layers,
            strokes,
            points,
            over,
            starts,
            order,
        } = &mut self.held;
        kept.clear();
        cuts.clear();
        layers.clear();
        strokes.clear();
        points.clear();
        over.clear();
        starts.clear();
        order.clear();

        self.place_lines(budget)?;
        let margin = if self.held.strokes.is_empty() {
            0
        } else {
            self.margin
        };
        let (stage, items) = (self.stage, self.items);
        for (which, item) in items.iter().enumerate() {
            if item.faces.is_empty() || !item.meets(self.rows, margin) {
                continue;
            }
            budget.sample(item.mesh.len() as u64 * stage.cost())?;
            item.pieces(stage, |piece| self.lay(which, item, &piece, budget))?;
        }
        self.lay_lines(budget)
    }

    /// The place of a pixel among the band's own.
    fn pixel(&self, column: i64, row: i64) -> usize {
        ((row - self.rows[0]) * self.width + column) as usize
    }

    /// The columns and the rows there may be points in.
    fn round(&self) -> [[i64; 2]; 2] {
        let [top, bottom] = self.rows;
        [
            [-self.margin, self.width + self.margin],
            [top - self.margin, bottom + self.margin],
        ]
    }

    /// Finds the lines that have something in the band, and the points of each.
    fn place_lines(&mut self, budget: &mut Budget) -> Result<(), Refused> {
        let round = self.round();
        let least = round.map(|ends| ends[0] * PARTS);
        let most = round.map(|ends| ends[1] * PARTS);
        for (which, item) in self.items.iter().enumerate() {
            if item.marks.is_empty() || !item.meets(self.rows, self.margin) {
                continue;
            }
            budget.sample(item.marks.len() as u64 * self.stage.cost())?;
            for (mark, own) in item.marks.iter().enumerate() {
                let Some((ends, along)) = item.line(self.stage, own) else {
                    continue;
                };
                let line = Line {
                    ends,
                    half: item.half,
                };
                let [top, bottom] = line.rows();
                if top >= self.rows[1] || bottom < self.rows[0] {
                    continue;
                }
                let Some([one, other]) = line.through([least, most]) else {
                    continue;
                };
                let count = (line.length() / PARTS as f64 * POINTS).ceil().max(1.0);
                // One more at either end, whatever rounding does.
                let first = ((one * count).floor() - 1.0).max(0.0);
                let last = ((other * count).ceil() + 1.0).min(count);
                budget.sample((last - first) as u64)?;
                budget.keep::<Stroke>()?;
                let stroke = self.held.strokes.len() as u32;
                self.held.strokes.push(Stroke {
                    item: which as u32,
                    mark: mark as u32,
                    line,
                    along,
                    count: count as u32,
                    first: first as u32,
                    at: self.held.points.len() as u32,
                });
                for point in first as u32..last as u32 {
                    let spot = line.place((f64::from(point) + 0.5) / count);
                    budget.keep::<Point>()?;
                    self.held.points.push(Point {
                        at: spot.at,
                        near: spot.near,
                        stroke,
                        hidden: false,
                    });
                }
            }
        }
        self.sort_points(budget)
    }

    /// Puts the points of the lines in order by the pixels they are in.
    fn sort_points(&mut self, budget: &mut Budget) -> Result<(), Refused> {
        if self.held.points.is_empty() {
            return Ok(());
        }
        let [columns, rows] = self.round();
        let wide = columns[1] - columns[0];
        let pixels = (wide * (rows[1] - rows[0])) as usize;
        let count = self.held.points.len();
        budget.hold(((pixels + 2 + count) * size_of::<u32>()) as u64)?;
        budget.sample((pixels + count) as u64)?;
        let pixel = |point: &Point| {
            let [column, row] = point.at.map(|part| i64::from(part).div_euclid(PARTS));
            let inside = column >= columns[0] && column < columns[1] && row >= rows[0];
            let inside = inside && row < rows[1];
            inside.then(|| ((row - rows[0]) * wide + column - columns[0]) as usize)
        };
        let Held {
            points,
            starts,
            order,
            ..
        } = &mut self.held;
        // How many there are in each pixel, two places after its own; then where
        // those of each begin, one place after; and then, as each point takes
        // the next free place of its pixel, where those of the next one do.
        starts.resize(pixels + 2, 0);
        let mut inside = 0;
        for at in points.iter().filter_map(pixel) {
            starts[at + 2] += 1;
            inside += 1;
        }
        for at in 1..starts.len() {
            starts[at] += starts[at - 1];
        }
        order.resize(inside, 0);
        for (which, point) in points.iter().enumerate() {
            if let Some(at) = pixel(point) {
                order[starts[at + 1] as usize] = which as u32;
                starts[at + 1] += 1;
            }
        }
        Ok(())
    }

    /// Lays down a triangle of the item that stands at `which`: every sample it
    /// is nearer at shows it from now on, or has it as one more layer where it
    /// is seen through, and every point it lies over is hidden, or has it as one
    /// more layer too.
    fn lay(
        &mut self,
        which: usize,
        item: &Item<'_>,
        piece: &Piece,
        budget: &mut Budget,
    ) -> Result<(), Refused> {
        let part = item.mesh.part(piece.face).unwrap_or(0) as usize;
        let Some(Some(surface)) = item.faces.get(part) else {
            return Ok(());
        };
        let through = surface.seen_through();
        let edges = piece.triangle.edges();
        let [first, last] = piece.triangle.rows();
        budget.sample(1)?;
        let mut own = None;
        for row in first.max(self.rows[0])..(last + 1).min(self.rows[1]) {
            let [from, to] = edges.span(row, [0, self.width]);
            budget.sample(1 + (to - from) as u64 * SAMPLES as u64)?;
            for column in from..to {
                let covered = edges.covered(column, row);
                let pixel = self.pixel(column, row);
                let mut mask = 0u16;
                for sample in 0..SAMPLES {
                    if covered.mask >> sample & 1 == 0 {
                        continue;
                    }
                    let near = edges.near(&covered, sample);
                    let Some(nearest) = self.near.get_mut(pixel * SAMPLES + sample) else {
                        continue;
                    };
                    if near <= *nearest || near.is_nan() {
                        continue;
                    }
                    if through {
                        mask |= 1 << sample;
                        continue;
                    }
                    *nearest = near;
                    let what = self.held.keep(&mut own, which, piece, budget)?;
                    self.what[pixel * SAMPLES + sample] = what;
                }
                if mask != 0 {
                    let what = self.held.keep(&mut own, which, piece, budget)?;
                    budget.keep::<Layer>()?;
                    self.held.layers.push(Layer {
                        pixel: pixel as u32,
                        what,
                        mask,
                    });
                }
            }
        }
        if self.held.points.is_empty() {
            return Ok(());
        }

        let [columns, rows] = self.round();
        let wide = columns[1] - columns[0];
        // What a corner's rounding may do to how near it is somewhere.
        let rounding = edges.slope() / 64.0;
        for row in first.max(rows[0])..(last + 1).min(rows[1]) {
            let [from, to] = edges.reach(row, columns);
            if from >= to {
                continue;
            }
            let at = |column: i64| ((row - rows[0]) * wide + column - columns[0]) as usize;
            let start = |at: usize| self.held.starts.get(at).copied().unwrap_or(0) as usize;
            let run = start(at(from))..start(at(to));
            budget.sample(1 + run.len() as u64)?;
            for place in run {
                let Some(point) = self.held.order.get(place).copied() else {
                    continue;
                };
                let Some(asked) = self.held.points.get_mut(point as usize) else {
                    continue;
                };
                let Some(near) = edges.at(asked.at).filter(|_| !asked.hidden) else {
                    continue;
                };
                let Some(stroke) = self.held.strokes.get(asked.stroke as usize) else {
                    continue;
                };
                let of = &self.items[stroke.item as usize];
                let mark = &of.marks[stroke.mark as usize];
                // The faces an edge is of are no nearer than it by more than
                // this.
                let least = asked.near + self.stage.slack(asked.near) + rounding;
                let before = near > least;
                if before && !through {
                    asked.hidden = true;
                } else if before || of.mark_seen_through(mark) {
                    budget.keep::<Over>()?;
                    let what = self.held.keep(&mut own, which, piece, budget)?;
                    self.held.over.push(Over {
                        point,
                        before,
                        near,
                        what,
                    });
                }
            }
        }
        Ok(())
    }

    /// Lays the lines over the faces, each where no face hides it: a sample
    /// shows the nearest line it is in, and the first of those at one distance.
    fn lay_lines(&mut self, budget: &mut Budget) -> Result<(), Refused> {
        for stroke in &self.held.strokes {
            let [first, last] = stroke.line.rows();
            for row in first.max(self.rows[0])..(last + 1).min(self.rows[1]) {
                let [from, to] = stroke.line.span(row, [0, self.width]);
                budget.sample(1 + (to - from) as u64 * SAMPLES as u64)?;
                for column in from..to {
                    let pixel = self.pixel(column, row);
                    for sample in 0..SAMPLES {
                        let Some(along) = stroke.line.along(column, row, sample) else {
                            continue;
                        };
                        let nearest = (along * f64::from(stroke.count)) as u32;
                        let nearest = nearest.min(stroke.count - 1);
                        let at = nearest.checked_sub(stroke.first);
                        let Some(at) = at.map(|own| stroke.at + own) else {
                            continue;
                        };
                        let Some(point) = self.held.points.get(at as usize) else {
                            continue;
                        };
                        let sample = pixel * SAMPLES + sample;
                        let (near, what) = (&mut self.near[sample], &mut self.what[sample]);
                        let lined = *what != NOTHING && *what & LINE != 0;
                        if point.hidden || (lined && *near >= point.near) {
                            continue;
                        }
                        *near = point.near;
                        *what = LINE | at;
                    }
                }
            }
        }
        Ok(())
    }

    /// Puts what the samples show into the pixels.
    fn show(&mut self, out: &mut [[u16; 3]], budget: &mut Budget) -> Result<(), Refused> {
        let Held { layers, over, .. } = &mut self.held;
        budget.sample((layers.len() + over.len()) as u64)?;
        layers.sort_unstable_by_key(|layer| (layer.pixel, layer.what));
        over.sort_unstable_by(|one, other| {
            let point = one.point.cmp(&other.point);
            let side = point.then(one.before.cmp(&other.before));
            side.then(farther(one.near, one.what, other.near, other.what))
        });

        let mut layers = &self.held.layers[..];
        let mut known: Vec<(u32, [f64; 3])> = Vec::with_capacity(SAMPLES);
        let mut sheets = Vec::new();
        let mut stack = Vec::new();
        for (pixel, (out, what)) in out.iter_mut().zip(self.what.chunks(SAMPLES)).enumerate() {
            let here = layers
                .iter()
                .take_while(|layer| layer.pixel as usize == pixel);
            let (own, rest) = layers.split_at(here.count());
            layers = rest;
            if own.is_empty() && what.iter().all(|what| *what == NOTHING) {
                continue;
            }
            budget.sample((own.len() * SAMPLES) as u64)?;
            let column = pixel as i64 % self.width;
            let row = self.rows[0] + pixel as i64 / self.width;
            known.clear();
            sheets.clear();
            for layer in own {
                let Some(kept) = self.held.kept.get(layer.what as usize) else {
                    continue;
                };
                let edges = kept.triangle.edges();
                let covered = edges.covered(column, row);
                let look = self.look(kept, &edges, edges.middle(&covered), budget)?;
                sheets.extend(look.map(|look| (*layer, edges, covered, look)));
            }
            let mut sum = [0.0; 3];
            for (sample, what) in what.iter().enumerate() {
                let mut colour = match known.iter().find(|(of, _)| of == what) {
                    Some((_, colour)) => *colour,
                    None => {
                        let colour = self.shown(*what, column, row, budget)?;
                        known.push((*what, colour));
                        colour
                    }
                };
                let faces = *what == NOTHING || *what & LINE == 0;
                if faces && !sheets.is_empty() {
                    let nearest = self.near[pixel * SAMPLES + sample];
                    stack.clear();
                    for (at, (layer, edges, covered, _)) in sheets.iter().enumerate() {
                        if layer.mask >> sample & 1 == 0 {
                            continue;
                        }
                        let near = edges.near(covered, sample);
                        // Of two at one distance the first drawn is before the
                        // other.
                        if near > nearest || (near == nearest && layer.what < *what) {
                            stack.push((near, layer.what, at));
                        }
                    }
                    stack.sort_unstable_by(|one, other| farther(one.0, one.1, other.0, other.1));
                    for (_, _, at) in &stack {
                        colour = sheets[*at].3.over(&colour);
                    }
                }
                for (sum, part) in sum.iter_mut().zip(&colour) {
                    *sum += part;
                }
            }
            *out = sum.map(|sum| super::sixteen(sum / SAMPLES as f64));
        }
        Ok(())
    }

    /// The colour of what a sample shows in a pixel, whatever lies over a face
    /// of it left out.
    fn shown(
        &self,
        what: u32,
        column: i64,
        row: i64,
        budget: &mut Budget,
    ) -> Result<[f64; 3], Refused> {
        let colour = if what == NOTHING {
            None
        } else if what & LINE != 0 {
            self.point(what & !LINE, budget)?
        } else if let Some(kept) = self.held.kept.get(what as usize) {
            let edges = kept.triangle.edges();
            let middle = edges.middle(&edges.covered(column, row));
            let look = self.look(kept, &edges, middle, budget)?;
            look.map(|look| look.over(&self.ground))
        } else {
            None
        };
        Ok(colour.unwrap_or(self.ground))
    }

    /// The colour of a point of a line, with all that lies over it and all it is
    /// seen through to.
    fn point(&self, at: u32, budget: &mut Budget) -> Result<Option<[f64; 3]>, Refused> {
        let point = self.held.points.get(at as usize);
        let stroke = point.and_then(|point| self.held.strokes.get(point.stroke as usize));
        let (Some(point), Some(stroke)) = (point, stroke) else {
            return Ok(None);
        };
        let Some(own) = self.stroked(stroke, at, budget)? else {
            return Ok(None);
        };

        let of = |over: &Over| over.point < at;
        let over = &self.held.over[self.held.over.partition_point(of)..];
        let mut over = over.iter().take_while(|over| over.point == at).peekable();
        let mut colour = self.ground;
        let mut lay = |colour: &mut [f64; 3], over: &Over| {
            let Some(kept) = self.held.kept.get(over.what as usize) else {
                return Ok(());
            };
            let edges = kept.triangle.edges();
            let shares = edges.shares(point.at).map(|share| share as f64);
            if let Some(look) = self.look(kept, &edges, shares, budget)? {
                *colour = look.over(colour);
            }
            Ok(())
        };
        while let Some(behind) = over.next_if(|over| !over.before) {
            lay(&mut colour, behind)?;
        }
        colour = own.over(&colour);
        for before in over {
            lay(&mut colour, before)?;
        }
        Ok(Some(colour))
    }

    /// What a line looks like at one of its points.
    fn stroked(
        &self,
        stroke: &Stroke,
        point: u32,
        budget: &mut Budget,
    ) -> Result<Option<Look>, Refused> {
        let Some(item) = self.items.get(stroke.item as usize) else {
            return Ok(None);
        };
        let mark = item.marks.get(stroke.mark as usize);
        let ink = mark.and_then(|mark| Some((mark, item.ink(mark)?)));
        let Some((mark, ink)) = ink else {
            return Ok(None);
        };
        let count = f64::from(stroke.count);
        let share = (f64::from(point - stroke.at + stroke.first) + 0.5) / count;
        // The next pixel is one further along it. A dot goes nowhere.
        let long = stroke.line.length();
        let pixel = if long > 0.0 { PARTS as f64 / long } else { 0.0 };
        let shares = [share, share + pixel].map(|share| {
            let [from, to] = stroke.line.ends.map(|end| end.near);
            // What there is of each end in the world: a nearer one has more.
            let share = if self.stage.perspective {
                let all = (1.0 - share) * from + share * to;
                (all > 0.0).then_some(share * to / all)?
            } else {
                share
            };
            let [from, to] = stroke.along;
            let share = from + (to - from) * share;
            let mut shares = [0.0; 3];
            *shares.get_mut(usize::from(mark.ends[0]))? += 1.0 - share;
            *shares.get_mut(usize::from(mark.ends[1]))? += share;
            Some(shares)
        });
        let [Some(here), beside] = shares else {
            return Ok(None);
        };
        let place = Place {
            here,
            beside: [beside; 2],
        };
        let look = self.looked_at(item, ink, mark.element as usize, &place, budget)?;
        Ok(Some(look))
    }

    /// What a triangle looks like, where there is so much of each of its corners
    /// on the picture, up to a factor.
    fn look(
        &self,
        kept: &Kept,
        edges: &Edges,
        shares: [f64; 3],
        budget: &mut Budget,
    ) -> Result<Option<Look>, Refused> {
        let face = kept.face as usize;
        let item = self.items.get(kept.item as usize);
        let surface = item.and_then(|item| {
            let part = item.mesh.part(face)?;
            Some((item, item.faces.get(part as usize)?.as_ref()?))
        });
        let Some((item, surface)) = surface else {
            return Ok(None);
        };
        // How much there is of the face's corners in the world, where a nearer
        // one has more. Past where its plane runs out of sight there is none.
        let within = |mut shares: [f64; 3]| {
            if self.stage.perspective {
                for (share, spot) in shares.iter_mut().zip(&kept.triangle.spots) {
                    *share *= spot.near;
                }
            }
            let all = shares[0] + shares[1] + shares[2];
            let shares = shares.map(|share| share / all);
            (all > 0.0).then(|| kept.shares.of(&shares, &self.held.cuts))
        };
        let Some(here) = within(shares) else {
            return Ok(None);
        };
        let place = Place {
            here,
            beside: edges.beside(&shares).map(within),
        };
        let look = self.looked_at(item, surface, face, &place, budget)?;
        Ok(Some(look))
    }

    /// What a face, a line or a point of an item looks like at a place on it.
    fn looked_at(
        &self,
        item: &Item<'_>,
        surface: &Surface,
        element: usize,
        place: &Place,
        budget: &mut Budget,
    ) -> Result<Look, Refused> {
        match surface {
            Surface::Flat { look, .. } => Ok(*look),
            Surface::Coated(coated) => {
                budget.sample(coated.cost)?;
                let facet = item.facet(element, &self.setting.eye);
                Ok(self.paints.look(coated, &facet, place, self.setting))
            }
        }
    }
}

impl Held {
    /// Keeps a triangle, if it is not kept yet, and says where.
    fn keep(
        &mut self,
        own: &mut Option<u32>,
        item: usize,
        piece: &Piece,
        budget: &mut Budget,
    ) -> Result<u32, Refused> {
        if let Some(own) = own {
            return Ok(*own);
        }
        let shares = match &piece.shares {
            Shares::Whole(which) => KeptShares::Whole(*which),
            Shares::Cut(corners) => {
                budget.keep::<[[f64; 3]; 3]>()?;
                self.cuts.push(*corners);
                KeptShares::Cut(self.cuts.len() as u32 - 1)
            }
        };
        budget.keep::<Kept>()?;
        self.kept.push(Kept {
            triangle: piece.triangle,
            item: item as u32,
            face: piece.face as u32,
            shares,
        });
        Ok(*own.insert(self.kept.len() as u32 - 1))
    }
}

/// The order in which what is seen through is laid down: the farthest first, and
/// of two at one distance the last drawn, by how near each is and its place among
/// what is drawn.
fn farther(near: f64, what: u32, other_near: f64, other: u32) -> Ordering {
    let order = near.total_cmp(&other_near);
    order.then(Reverse(what).cmp(&Reverse(other)))
}
