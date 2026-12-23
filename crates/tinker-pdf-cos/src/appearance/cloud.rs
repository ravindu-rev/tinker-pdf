//! A cloudy border (12.5.4 Table 167), by the design
//! `docs/design/annotation-looks.md` states: a disc at each of a row of points
//! along the shape's outline, and for the border the arcs of their circles that
//! are outside the shape and outside every other disc.

use std::collections::{BTreeMap, HashMap};

use crate::object::Dict;
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::entries::{dict_in, name_of, number_of, Entry, Malformed};
use super::extent::Extent;
use super::paint::{arc, halfway, inset, op, Point, QUARTER};
use super::track::Track;

/// A disc's radius for each unit of intensity.
const PER_INTENSITY: f64 = 5.0;

/// The farthest one point of the row may be from the next, in radii. Two discs
/// that far apart meet two thirds of a radius off the outline, so nothing of
/// the outline shows between them.
const APART: f64 = 1.5;

/// The longest outline a cloud is drawn round, in radii: a longer one has larger
/// discs. It bounds what a small intensity round a large shape can ask for.
const LONGEST: f64 = 4096.0;

/// How near another disc's centre, in radii, a disc is left out: an outline that
/// runs back over itself has one row of scallops there and not two. The outline
/// is still under the discs that are left, being no more than three quarters of
/// a radius from a centre of the row and this much from the disc that stands in
/// for it.
const SAME: f64 = 0.125;

/// The least a circle's part between two others can be, in quarter turns: less
/// is one point at which three circles meet.
const SLIVER: f64 = 1e-9;

/// The intensity of a cloudy border (`/BE`, Table 167): `None` where there is no
/// effect, which `/S /S` says, and an intensity of zero, the entry's default. One
/// outside 0 to 2 is taken as the nearer of them, as a colour component outside
/// its range is.
///
/// [`Malformed`]: a `/BE` that is not a dictionary, an `/S` Table 167 does not
/// name, an `/I` that is not a number.
fn intensity_of(doc: &dyn Resolve, annotation: &Dict) -> Entry<f64> {
    let Some(effect) = dict_in(doc, annotation, b"BE")? else {
        return Ok(None);
    };
    match name_of(doc, &effect, b"S")?.as_deref() {
        None | Some(b"S") => return Ok(None),
        Some(b"C") => {}
        Some(_) => return Err(Malformed),
    }
    let intensity = number_of(doc, &effect, b"I")?
        .unwrap_or(0.0)
        .clamp(0.0, 2.0);
    Ok((intensity > 0.0).then_some(intensity))
}

/// The cloud an annotation's border is drawn as.
pub(super) struct Cloud {
    intensity: f64,
    /// The annotation's `/Rect`, which the cloud is kept inside.
    rect: Rect,
    /// The border's width.
    width: f64,
}

impl Cloud {
    /// The cloud `/BE` asks for round a shape in `rect` whose border is `width`
    /// thick, or `None` where the border has no effect.
    pub(super) fn of(doc: &dyn Resolve, annotation: &Dict, rect: Rect, width: f64) -> Entry<Cloud> {
        Ok(intensity_of(doc, annotation)?.map(|intensity| Cloud {
            intensity,
            rect,
            width,
        }))
    }

    /// The radius of the discs round an outline `length` long, and the rectangle
    /// their centres are kept in, a radius and half the border's width inside
    /// `/Rect`.
    fn sized(&self, length: f64) -> (f64, Rect) {
        let Rect { x0, y0, x1, y1 } = self.rect;
        let radius = (PER_INTENSITY * self.intensity)
            .min((x1 - x0).min(y1 - y0) / 4.0)
            .max(length / LONGEST);
        (radius, inset(self.rect, radius + self.width / 2.0))
    }

    /// Writes the path of the cloud round the box `around`, and says where the
    /// outline its scallops are on is: `around`, drawn in as far as the cloud
    /// needs.
    pub(super) fn boxed(&self, out: &mut Vec<u8>, around: Rect) -> Rect {
        let sides = 2.0 * ((around.x1 - around.x0) + (around.y1 - around.y0));
        let (radius, within) = self.sized(sides);
        let around = brought_in(around, within);
        let Rect { x0, y0, x1, y1 } = around;
        let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        write(out, &row(&corners, |_| true, radius), radius);
        around
    }

    /// Writes the path of the cloud round the ellipse inside `around`.
    pub(super) fn ellipse(&self, out: &mut Vec<u8>, around: Rect) {
        let length = lengths(&ellipse(around)).pop().unwrap_or(0.0);
        let (radius, within) = self.sized(length);
        let outline = ellipse(brought_in(around, within));
        // Its left and its right end, half way round each from the other.
        let end = |index| index == outline.len() / 2;
        write(out, &row(&outline, end, radius), radius);
    }

    /// Writes the path of the cloud round the outline `track` closes, with a corner
    /// at each point it is given by.
    pub(super) fn track(&self, out: &mut Vec<u8>, track: &Track) {
        let (points, given) = track.outline();
        let length = lengths(&points).pop().unwrap_or(0.0);
        let (radius, within) = self.sized(length);
        let outline: Vec<Point> = points.iter().map(|at| nearest(within, *at)).collect();
        let corner = |index: usize| given.get(index).copied().unwrap_or(true);
        write(out, &row(&outline, corner, radius), radius);
    }
}

/// How far outside the box `around` a cloud round it can go, its border `width` thick:
/// a radius and half of that, or nothing where the border has no effect.
pub(super) fn reach(
    doc: &dyn Resolve,
    annotation: &Dict,
    around: Rect,
    width: f64,
) -> Result<f64, Malformed> {
    let length = 2.0 * (around.width() + around.height());
    Ok(intensity_of(doc, annotation)?.map_or(0.0, |intensity| {
        (PER_INTENSITY * intensity).max(length / LONGEST) + width / 2.0
    }))
}

/// The rectangle a cloud round the outline `track` closes needs, its border `width`
/// thick: the outline's own, and on each side of it a radius and half the border's
/// width. `Ok(None)` where the border has no effect.
///
/// A cloud's discs are no larger than a quarter of the shorter side of its `/Rect`,
/// and `/Rect` is what is asked for here, so the radius is the largest that is a
/// quarter of the side it makes: half of the outline's shorter side and the
/// border's width together.
pub(super) fn room(
    doc: &dyn Resolve,
    annotation: &Dict,
    track: &Track,
    width: f64,
) -> Entry<Extent> {
    let Some(intensity) = intensity_of(doc, annotation)? else {
        return Ok(None);
    };
    let (points, _) = track.outline();
    let length = lengths(&points).pop().unwrap_or(0.0);
    let extent = Extent::of(points);
    let Some(shorter) = extent.shorter() else {
        return Ok(None);
    };
    let radius = (PER_INTENSITY * intensity)
        .min((shorter + width) / 2.0)
        .max(length / LONGEST);
    Ok(Some(extent.widened(radius + width / 2.0)))
}

/// The point of `within` nearest to `(x, y)`.
fn nearest(within: Rect, (x, y): Point) -> Point {
    (
        x.min(within.x1).max(within.x0),
        y.min(within.y1).max(within.y0),
    )
}

/// `around` with its corners brought inside `within`.
fn brought_in(around: Rect, within: Rect) -> Rect {
    let (x0, y0) = nearest(within, (around.x0, around.y0));
    let (x1, y1) = nearest(within, (around.x1, around.y1));
    Rect { x0, y0, x1, y1 }
}

/// The ellipse inside `around`, counter-clockwise from its left end: sixty-four
/// points along each of the four curves an ellipse is drawn as.
fn ellipse(around: Rect) -> Vec<Point> {
    const STEPS: u32 = 64;
    let (cx, cy) = ((around.x0 + around.x1) / 2.0, (around.y0 + around.y1) / 2.0);
    let (rx, ry) = ((around.x1 - around.x0) / 2.0, (around.y1 - around.y0) / 2.0);
    let mut points = Vec::with_capacity(4 * STEPS as usize);
    // Each quarter from one of these directions to the next.
    let ends = [
        (-1.0, 0.0),
        (0.0, -1.0),
        (1.0, 0.0),
        (0.0, 1.0),
        (-1.0, 0.0),
    ];
    for pair in ends.windows(2) {
        let &[(ax, ay), (bx, by)] = pair else {
            continue;
        };
        for step in 0..STEPS {
            let t = f64::from(step) / f64::from(STEPS);
            let s = 1.0 - t;
            // The cubic from the one to the other, whose control points are each
            // `QUARTER` of the way along the other's direction.
            let (first, last) = (s * s * s + 3.0 * s * s * t, t * t * t + 3.0 * s * t * t);
            let (leave, arrive) = (3.0 * s * s * t * QUARTER, 3.0 * s * t * t * QUARTER);
            let (from, to) = (first + arrive, last + leave);
            points.push((
                cx + rx * (ax * from + bx * to),
                cy + ry * (ay * from + by * to),
            ));
        }
    }
    points
}

/// The distance from one point to another.
fn between(a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    (dx * dx + dy * dy).sqrt()
}

/// `points` in pairs, each with the next and the last with the first.
fn sides(points: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    let next = points.iter().skip(1).chain(points.first());
    points.iter().copied().zip(next.copied())
}

/// How far along the closed outline `points` each of them is, and last how far
/// it is all the way round.
fn lengths(points: &[Point]) -> Vec<f64> {
    let mut along = 0.0;
    let mut lengths = Vec::with_capacity(points.len() + 1);
    lengths.push(along);
    for (from, to) in sides(points) {
        along += between(from, to);
        lengths.push(along);
    }
    lengths
}

/// The points a cloud's discs are centred on, along the closed outline `points`:
/// at its first point and at each that is a `corner`, unless it is less than a
/// radius along from the last one taken or from the first again, and evenly
/// between two of those, as few as leave them no more than [`APART`] radii from
/// one to the next.
fn row(points: &[Point], corner: impl Fn(usize) -> bool, radius: f64) -> Vec<Point> {
    let along = lengths(points);
    let (Some(&first), Some(&whole)) = (points.first(), along.last()) else {
        return Vec::new();
    };
    // An outline of no length is one point; and nothing below divides by a
    // radius that is too small to be told from none.
    let step = APART * radius;
    if whole <= 0.0 || step <= 0.0 {
        return vec![first];
    }
    let mut taken = vec![0.0];
    let mut last = 0.0;
    for (index, &at) in along.iter().enumerate().take(points.len()).skip(1) {
        if corner(index) && at - last >= radius {
            taken.push(at);
            last = at;
        }
    }
    if taken.len() > 1 && whole - last < radius {
        taken.pop();
    }
    taken.push(whole);

    let mut centres = Vec::new();
    let mut parts = sides(points).zip(along.windows(2)).peekable();
    for pair in taken.windows(2) {
        let &[from, to] = pair else { continue };
        // At most `LONGEST` radii of outline, so at most that many steps.
        let steps = ((to - from) / step).ceil().clamp(1.0, LONGEST) as u32;
        for n in 0..steps {
            let at = from + (to - from) * f64::from(n) / f64::from(steps);
            // The side of the outline that point is on.
            while parts
                .next_if(|(_, ends)| ends.get(1).is_some_and(|end| *end <= at))
                .is_some()
            {}
            let Some(((a, b), ends)) = parts.peek() else {
                continue;
            };
            let start = ends.first().copied().unwrap_or(0.0);
            let length = ends.get(1).copied().unwrap_or(0.0) - start;
            let part = if length > 0.0 {
                (at - start) / length
            } else {
                0.0
            };
            centres.push((a.0 + (b.0 - a.0) * part, a.1 + (b.1 - a.1) * part));
        }
    }
    centres
}

/// Discs by where their centres are, in squares of one size.
struct Grid {
    origin: Point,
    side: f64,
    cells: BTreeMap<(i64, i64), Vec<usize>>,
}

impl Grid {
    /// An empty grid over where `points` are.
    fn over(points: &[Point], side: f64) -> Grid {
        let origin = points.iter().fold((f64::MAX, f64::MAX), |least, at| {
            (least.0.min(at.0), least.1.min(at.1))
        });
        Grid {
            origin,
            side,
            cells: BTreeMap::new(),
        }
    }

    fn cell(&self, at: Point) -> (i64, i64) {
        // No outline is wider than half its length, `LONGEST` radii.
        let of = |v: f64, from: f64| ((v - from) / self.side).floor() as i64;
        (of(at.0, self.origin.0), of(at.1, self.origin.1))
    }

    fn put(&mut self, at: Point, index: usize) {
        self.cells.entry(self.cell(at)).or_default().push(index);
    }

    /// The discs in the square `at` is in and the eight round it: every one
    /// whose centre is less than a square's side from it, and some others.
    fn near(&self, at: Point) -> impl Iterator<Item = usize> + '_ {
        let (column, row) = self.cell(at);
        (-1..=1)
            .flat_map(move |dy| (-1..=1).map(move |dx| (dx, dy)))
            .filter_map(move |(dx, dy)| {
                self.cells
                    .get(&(column.saturating_add(dx), row.saturating_add(dy)))
            })
            .flatten()
            .copied()
    }
}

/// `centres` without those [`SAME`] radii or less from one before them.
fn told_apart(centres: &[Point], radius: f64) -> Vec<Point> {
    let least = SAME * radius;
    let mut grid = Grid::over(centres, least);
    let mut discs: Vec<Point> = Vec::new();
    for &centre in centres {
        let same = grid
            .near(centre)
            .filter_map(|index| discs.get(index))
            .any(|disc| between(*disc, centre) < least);
        if !same {
            grid.put(centre, discs.len());
            discs.push(centre);
        }
    }
    discs
}

/// A part of a disc's circle that no other disc covers, counter-clockwise.
struct Arc {
    /// The disc whose circle it is a part of.
    on: usize,
    /// The disc whose edge it starts at, and the one whose edge it ends at: `on`
    /// itself where no disc covers any of the circle, and it is all of it.
    leaves: usize,
    meets: usize,
    /// The directions it starts and ends in from the disc's centre.
    from: Point,
    to: Point,
}

/// The part of a circle one other disc covers, counter-clockwise.
struct Covered {
    by: usize,
    from: Point,
    to: Point,
    /// [`turns`] of `from`, and of `to` counted on from there.
    start: f64,
    end: f64,
}

/// How far round a circle the direction `(x, y)` is, counter-clockwise from the
/// right: from 0 to 4, a quarter of a circle to each unit and not evenly inside
/// one, which is all that telling which of two directions comes first needs, and
/// is worked out without a transcendental function (ruling 4).
fn turns((x, y): Point) -> f64 {
    if x > 0.0 && y >= 0.0 {
        y / (x + y)
    } else if x <= 0.0 && y > 0.0 {
        1.0 - x / (y - x)
    } else if x < 0.0 {
        2.0 + y / (x + y)
    } else {
        3.0 + x / (x - y)
    }
}

/// The parts of the discs' circles that are outside every other disc.
fn exposed(discs: &[Point], radius: f64) -> Vec<Arc> {
    let reach = 2.0 * radius;
    let mut grid = Grid::over(discs, reach);
    for (index, disc) in discs.iter().enumerate() {
        grid.put(*disc, index);
    }
    let mut arcs = Vec::new();
    for (on, &(x, y)) in discs.iter().enumerate() {
        let covering = |by: usize| {
            let (dx, dy) = discs.get(by).map(|at| (at.0 - x, at.1 - y))?;
            let apart = between((0.0, 0.0), (dx, dy));
            if by == on || apart <= 0.0 || apart >= reach {
                return None;
            }
            // Two circles of one size cross either side of the line between
            // their centres, at an angle to it whose cosine is half that line
            // over a radius.
            let (ux, uy) = (dx / apart, dy / apart);
            let cos = apart / reach;
            let sin = (1.0 - cos * cos).max(0.0).sqrt();
            let from = (ux * cos + uy * sin, uy * cos - ux * sin);
            let to = (ux * cos - uy * sin, uy * cos + ux * sin);
            let (start, end) = (turns(from), turns(to));
            Some(Covered {
                by,
                from,
                to,
                start,
                end: if end < start { end + 4.0 } else { end },
            })
        };
        let mut covered: Vec<Covered> = grid.near((x, y)).filter_map(covering).collect();
        covered.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.by.cmp(&b.by)));
        // What covers farthest round is what is left as the count starts again.
        let Some(mut last) = covered.iter().max_by(|a, b| a.end.total_cmp(&b.end)) else {
            arcs.push(Arc {
                on,
                leaves: on,
                meets: on,
                from: (-1.0, 0.0),
                to: (-1.0, 0.0),
            });
            continue;
        };
        let mut reached = last.end - 4.0;
        for next in &covered {
            if next.start - reached > SLIVER {
                arcs.push(Arc {
                    on,
                    leaves: last.by,
                    meets: next.by,
                    from: last.to,
                    to: next.from,
                });
            }
            if next.end > reached {
                reached = next.end;
                last = next;
            }
        }
    }
    arcs
}

/// `arcs` as closed rings, each arc of one starting where the last ended.
///
/// Where an arc on one circle runs into another disc, that disc's circle comes
/// out from under the first disc at the same point, so the next arc is the one on
/// the other circle that leaves the first. Three circles through one point can
/// hide which of two arcs that is, and then it is the one that starts there.
fn rings(arcs: &[Arc], discs: &[Point], radius: f64) -> Vec<Vec<usize>> {
    let at = |on: usize, (x, y): Point| {
        discs
            .get(on)
            .map_or((x, y), |disc| (disc.0 + radius * x, disc.1 + radius * y))
    };
    let after: HashMap<(usize, usize), usize> = arcs
        .iter()
        .enumerate()
        .map(|(index, arc)| ((arc.on, arc.leaves), index))
        .collect();
    let mut left: Vec<bool> = vec![true; arcs.len()];
    let mut rings = Vec::new();
    for first in 0..arcs.len() {
        let mut ring = Vec::new();
        let mut index = first;
        while let (Some(unused), Some(arc)) = (left.get_mut(index), arcs.get(index)) {
            if !*unused {
                break;
            }
            *unused = false;
            ring.push(index);
            index = match after.get(&(arc.meets, arc.on)) {
                Some(next) => *next,
                None => {
                    let end = at(arc.on, arc.to);
                    let starts = arcs.iter().enumerate().filter_map(|(index, arc)| {
                        let free = index == first || left.get(index).is_some_and(|free| *free);
                        free.then(|| (between(end, at(arc.on, arc.from)), index))
                    });
                    match starts.min_by(|a, b| a.0.total_cmp(&b.0)) {
                        Some((apart, next)) if apart <= radius * 1e-6 => next,
                        _ => break,
                    }
                }
            };
        }
        if !ring.is_empty() {
            rings.push(ring);
        }
    }
    rings
}

/// How many times the closed outline `points` goes round `(x, y)`,
/// counter-clockwise less clockwise: 8.5.3.3.2's rule, by which a shape with any
/// but none is inside.
fn winding(points: &[Point], (x, y): Point) -> i64 {
    let mut turns = 0;
    for (a, b) in sides(points) {
        let side = (b.0 - a.0) * (y - a.1) - (x - a.0) * (b.1 - a.1);
        if a.1 <= y && b.1 > y && side > 0.0 {
            turns += 1;
        } else if a.1 > y && b.1 <= y && side < 0.0 {
            turns -= 1;
        }
    }
    turns
}

/// Writes the path of a cloud whose discs, `radius` in radius, are centred on
/// `centres`, a closed row of them round the shape: a ring round it all, and one
/// the other way round anything outside the shape that discs enclose. Its joins
/// are round, since two arcs meet at a point.
fn write(out: &mut Vec<u8>, centres: &[Point], radius: f64) {
    let discs = told_apart(centres, radius);
    let arcs = exposed(&discs, radius);
    out.extend_from_slice(b"1 j\n");
    for ring in rings(&arcs, &discs, radius) {
        let ring = ring.iter().filter_map(|index| {
            let arc = arcs.get(*index)?;
            Some((*discs.get(arc.on)?, arc))
        });
        let mut ring = ring.peekable();
        let Some(&((x, y), first)) = ring.peek() else {
            continue;
        };
        // The outline is under the discs all the way, so a ring of what is not
        // under them is all inside the shape or all outside it.
        let (mx, my) = halfway(first.from, first.to);
        if winding(centres, (x + radius * mx, y + radius * my)) != 0 {
            continue;
        }
        let (fx, fy) = first.from;
        op(out, &[x + radius * fx, y + radius * fy], b"m");
        for (centre, part) in ring {
            arc(out, centre, (radius, radius), part.from, part.to);
        }
        out.extend_from_slice(b"h\n");
    }
}

#[cfg(test)]
mod tests {
    use super::super::paint::unit;
    use super::super::tests::{content_of, form_doc, parsed};
    use super::*;

    const BOX: Rect = Rect {
        x0: 0.0,
        y0: 0.0,
        x1: 60.0,
        y1: 30.0,
    };

    /// The cubics of a path, each its start, its two control points and its end,
    /// by the closed rings they make.
    fn cubics(path: &[u8]) -> Vec<Vec<[Point; 4]>> {
        let text = std::str::from_utf8(path).expect("operators are ASCII");
        let (mut rings, mut ring, mut at) = (Vec::new(), Vec::new(), (0.0, 0.0));
        for line in text.lines() {
            let (numbers, operator) = line.rsplit_once(' ').unwrap_or(("", line));
            let n: Vec<f64> = numbers
                .split(' ')
                .filter_map(|word| word.parse().ok())
                .collect();
            match (operator, n.as_slice()) {
                ("m", &[x, y]) => at = (x, y),
                ("c", &[a, b, c, d, x, y]) => {
                    ring.push([at, (a, b), (c, d), (x, y)]);
                    at = (x, y);
                }
                ("h", _) => rings.push(std::mem::take(&mut ring)),
                _ => assert_eq!(line, "1 j", "nothing else is written"),
            }
        }
        assert!(ring.is_empty(), "every ring is closed");
        rings
    }

    /// A point of a cubic.
    fn point(cubic: &[Point; 4], t: f64) -> Point {
        let s = 1.0 - t;
        let weights = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
        cubic.iter().zip(weights).fold((0.0, 0.0), |sum, (at, w)| {
            (sum.0 + w * at.0, sum.1 + w * at.1)
        })
    }

    /// The path of a cloud whose discs are centred on `centres`.
    fn cloud(centres: &[Point], radius: f64) -> Vec<Vec<[Point; 4]>> {
        let mut out = Vec::new();
        write(&mut out, centres, radius);
        cubics(&out)
    }

    /// What Table 167 lets a border effect say.
    #[test]
    fn a_cloud_is_what_the_border_effect_says() {
        let doc = form_doc("", &[]);
        let intensity =
            |entries: &str| intensity_of(&doc, &parsed(&doc, &format!("<< {entries} >>")));
        for (entries, want) in [
            ("", None),
            ("/BE null", None),
            ("/BE << >>", None),
            ("/BE << /I 2 >>", None),
            ("/BE << /S /S /I 2 >>", None),
            ("/BE << /S /C >>", None),
            ("/BE << /S /C /I 0 >>", None),
            ("/BE << /S /C /I -1 >>", None),
            ("/BE << /S /C /I 1 >>", Some(1.0)),
            ("/BE << /S /C /I 0.25 >>", Some(0.25)),
            ("/BE << /S /C /I 7 >>", Some(2.0)),
        ] {
            assert_eq!(intensity(entries), Ok(want), "{entries}");
        }
        for malformed in [
            "/BE /C",
            "/BE << /S /Cloudy >>",
            "/BE << /S (C) >>",
            "/BE << /S /C /I (1) >>",
        ] {
            assert_eq!(intensity(malformed), Err(Malformed), "{malformed}");
            // And the shape is declined, as for any malformed entry.
            for shape in [
                "/Subtype /Square /C [0]",
                "/Subtype /Circle /C [0]",
                "/Subtype /Polygon /Vertices [1 1 9 1 9 9]",
            ] {
                let text = format!("<< {shape} /Rect [0 0 40 40] {malformed} >>");
                assert_eq!(content_of(&doc, &text), None, "{text}");
            }
        }
        // Table 178: a border effect is a polygon's and not a polyline's.
        let line = "/Subtype /PolyLine /Rect [0 0 40 40] /Vertices [1 1 9 1 9 9]";
        assert_eq!(
            content_of(&doc, &format!("<< {line} /BE << /S /C /I 1 >> >>")),
            content_of(&doc, &format!("<< {line} >>"))
        );
    }

    /// An arc's cubics are on its circle, whatever part of it they are.
    #[test]
    fn an_arc_is_on_its_circle() {
        let unit_circle = Rect {
            x0: -1.0,
            y0: -1.0,
            x1: 1.0,
            y1: 1.0,
        };
        // Thirty-two directions, counter-clockwise from the left.
        let directions: Vec<Point> = ellipse(unit_circle)
            .into_iter()
            .step_by(8)
            .filter_map(|(x, y)| unit(x, y))
            .collect();
        let scaled = |(x, y): Point| (1000.0 * x, 1000.0 * y);
        for from in [0, 5, 13] {
            for turned in 1..=32 {
                let (from, to) = (directions[from], directions[(from + turned) % 32]);
                let mut out = Vec::new();
                op(&mut out, &[1000.0 * from.0, 1000.0 * from.1], b"m");
                arc(&mut out, (0.0, 0.0), (1000.0, 1000.0), from, to);
                out.extend_from_slice(b"h\n");
                let ring = cubics(&out).remove(0);
                let most = turned.div_ceil(8).next_power_of_two();
                assert!(ring.len() <= most, "{} for {turned}", ring.len());
                for cubic in &ring {
                    // It is on the circle, and goes round it one way.
                    let mut last = cubic[0];
                    for step in 0..=16 {
                        let at = point(cubic, f64::from(step) / 16.0);
                        let radius = between((0.0, 0.0), at);
                        assert!((radius - 1000.0).abs() < 1.0, "{turned}: {radius}");
                        assert!(last.0 * at.1 - last.1 * at.0 >= -1.0, "{turned}");
                        last = at;
                    }
                }
                assert!(between(ring[ring.len() - 1][3], scaled(to)) < 1e-3);
            }
        }
    }

    /// At every corner, and evenly between two of them, no more than a radius
    /// and a half apart.
    #[test]
    fn a_row_goes_from_corner_to_corner() {
        let corners = [(0.0, 0.0), (60.0, 0.0), (60.0, 30.0), (0.0, 30.0)];
        let centres = row(&corners, |_| true, 5.0);
        // Eight steps of seven and a half along, and four of them up.
        assert_eq!(centres.len(), 24);
        for (index, want) in [
            (0, (0.0, 0.0)),
            (1, (7.5, 0.0)),
            (8, (60.0, 0.0)),
            (12, (60.0, 30.0)),
            (20, (0.0, 30.0)),
            (23, (0.0, 7.5)),
        ] {
            assert_eq!(centres[index], want);
        }
        // A step that does not go into a side is made smaller.
        assert_eq!(row(&corners, |_| true, 6.0).len(), 2 * (7 + 4));

        // Vertices nearer together than a radius do not each get a disc: a
        // thousand round a circle are spaced as four are.
        let round = ellipse(Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 100.0,
            y1: 100.0,
        });
        let centres = row(&round, |_| true, 10.0);
        assert!(round.len() == 256 && (20..=30).contains(&centres.len()));
        for (a, b) in sides(&centres) {
            let apart = between(a, b);
            assert!((8.0..=15.0).contains(&apart), "{apart}");
        }
        // The last of them, when it is too near the first, is passed over: the
        // side goes on by way of it to the first.
        let nearly = [
            (0.0, 0.0),
            (60.0, 0.0),
            (60.0, 30.0),
            (0.0, 30.0),
            (0.0, 1.0),
        ];
        for (at, want) in row(&nearly, |_| true, 5.0)
            .into_iter()
            .zip(row(&corners, |_| true, 5.0))
        {
            assert!(between(at, want) < 1e-9, "{at:?} and {want:?}");
        }

        // No outline at all, and one that is a point.
        assert!(row(&[], |_| true, 5.0).is_empty());
        assert_eq!(row(&[(3.0, 4.0); 5], |_| true, 5.0), [(3.0, 4.0)]);
    }

    /// Two circles a radius and a half apart meet either side of the line between
    /// them, and one alone is all there.
    #[test]
    fn a_ring_is_the_arcs_outside_the_discs() {
        let alone = cloud(&[(5.0, 5.0)], 2.0);
        assert_eq!((alone.len(), alone[0].len()), (1, 4));
        let pair = cloud(&[(0.0, 0.0), (6.0, 0.0)], 4.0);
        assert_eq!(pair.len(), 1);
        let high = 7.0f64.sqrt();
        let ends = [pair[0][0][0], pair[0][pair[0].len() / 2][0]];
        assert!(between(ends[0], (3.0, high)) < 1e-4, "{ends:?}");
        assert!(between(ends[1], (3.0, -high)) < 1e-4, "{ends:?}");

        // Discs round a square with room left inside: the ring inside is the
        // shape's own and goes; where the square is one side short, what the
        // discs enclose is still inside.
        let square = [
            (0.0, 0.0),
            (6.0, 0.0),
            (12.0, 0.0),
            (12.0, 6.0),
            (12.0, 12.0),
            (6.0, 12.0),
            (0.0, 12.0),
            (0.0, 6.0),
        ];
        assert_eq!(cloud(&square, 4.0).len(), 1);
        // A C whose ends' discs meet encloses what is no part of it, which is a
        // second ring, the other way round.
        let c = [
            (0.0, 0.0),
            (6.0, 0.0),
            (12.0, 0.0),
            (18.0, 0.0),
            (18.0, 6.0),
            (18.0, 12.0),
            (18.0, 18.0),
            (12.0, 18.0),
            (6.0, 18.0),
            (0.0, 18.0),
            (0.0, 24.0),
            (6.0, 24.0),
            (12.0, 24.0),
            (18.0, 24.0),
            (24.0, 24.0),
            (24.0, 18.0),
            (24.0, 12.0),
            (24.0, 6.0),
            (24.0, 0.0),
            (24.0, -6.0),
            (18.0, -6.0),
            (12.0, -6.0),
            (6.0, -6.0),
            (0.0, -6.0),
            (-6.0, -6.0),
            (-6.0, 0.0),
            (-6.0, 6.0),
            (-6.0, 12.0),
            (0.0, 12.0),
            (0.0, 6.0),
        ];
        let rings = cloud(&c, 4.0);
        assert_eq!(rings.len(), 2);
        let area = |ring: &Vec<[Point; 4]>| -> f64 {
            ring.iter()
                .map(|[a, _, _, b]| (a.0 * b.1 - b.0 * a.1) / 2.0)
                .sum()
        };
        let areas = [area(&rings[0]), area(&rings[1])];
        assert!(areas[0] < 0.0 && areas[1] > -areas[0], "{areas:?}");
    }

    /// Where three circles go through one point, whichever way the arithmetic
    /// falls there, the ring goes on.
    #[test]
    fn three_circles_through_a_point_make_one_ring() {
        // The corners of a right triangle are as far from the middle of its
        // longest side as each other.
        for scale in [1.0, 0.1, 1.0 / 3.0, 7.0, 1e5] {
            let at = |x: f64, y: f64| (100.0 * scale + x * scale, 33.0 * scale + y * scale);
            let discs = [at(0.0, 0.0), at(6.0, 0.0), at(6.0, 8.0), at(0.0, 8.0)];
            let rings = cloud(&discs, 5.0 * scale);
            assert_eq!(rings.len(), 1, "at {scale}");
            for (a, b) in rings[0].iter().zip(rings[0].iter().skip(1)) {
                assert_eq!(a[3], b[0]);
            }
        }
    }

    /// The outline is drawn in as far as the discs and the border need, and what
    /// has room round it already is where it was.
    #[test]
    fn a_cloud_is_kept_inside_its_rectangle() {
        let cloud = |intensity: f64, width: f64| Cloud {
            intensity,
            rect: BOX,
            width,
        };
        let mut out = Vec::new();
        let inner = cloud(1.0, 2.0).boxed(&mut out, BOX);
        assert_eq!(
            (inner.x0, inner.y0, inner.x1, inner.y1),
            (6.0, 6.0, 54.0, 24.0)
        );
        let roomy = Rect {
            x0: 10.0,
            y0: 7.0,
            x1: 40.0,
            y1: 20.0,
        };
        let inner = cloud(1.0, 2.0).boxed(&mut out, roomy);
        assert_eq!(
            (inner.x0, inner.y0, inner.x1, inner.y1),
            (10.0, 7.0, 40.0, 20.0)
        );
        // A quarter of the shorter side is the most a radius is.
        assert_eq!(cloud(2.0, 0.0).sized(0.0).0, 7.5);
        // And a radius is no less than one part in 4 096 of the outline.
        assert_eq!(cloud(1e-9, 0.0).sized(4096.0).0, 1.0);

        for (path, width) in [
            {
                let mut out = Vec::new();
                cloud(2.0, 3.0).ellipse(&mut out, BOX);
                (out, 3.0)
            },
            {
                let mut out = Vec::new();
                let triangle = Track::through(&[(0.0, 0.0), (60.0, 0.0), (30.0, 30.0)]);
                cloud(0.7, 1.0).track(&mut out, &triangle.expect("three points"));
                (out, 1.0)
            },
        ] {
            for ring in cubics(&path) {
                for (x, y) in ring.iter().flat_map(|c| [point(c, 0.0), point(c, 0.5)]) {
                    let half = width / 2.0 - 0.01;
                    assert!((half..=60.0 - half).contains(&x), "{x}");
                    assert!((half..=30.0 - half).contains(&y), "{y}");
                }
            }
        }
    }

    /// The rectangle a cloud is given room in is one its discs are as large in as
    /// the intensity asks or the outline allows, and none of the outline is brought
    /// in to fit; and round a wide outline of no height the discs are no larger than
    /// the border is thick.
    #[test]
    fn a_cloud_is_given_the_room_it_needs() {
        let doc = super::super::tests::helvetica_form();
        let outlines: [(&[Point], f64); 4] = [
            (&[(0.0, 0.0), (60.0, 0.0), (30.0, 40.0)], 40.0),
            (
                &[(10.0, 10.0), (16.0, 10.0), (16.0, 18.0), (10.0, 18.0)],
                6.0,
            ),
            (&[(-5.0, 7.0), (400.0, 90.0), (250.0, 300.0)], 293.0),
            (&[(0.0, 5.0), (90.0, 5.0)], 0.0),
        ];
        for (outline, shorter) in outlines {
            let track = Track::through(outline).expect("points");
            for (intensity, width) in [(0.4, 1.0), (1.0, 3.0), (2.0, 0.5)] {
                let effect = format!("<< /BE << /S /C /I {intensity} >> >>");
                let effect = super::super::tests::parsed(&doc, &effect);
                let room = room(&doc, &effect, &track, width)
                    .expect("a well-formed effect")
                    .expect("a cloud");
                let rect = room.rect().expect("a rectangle");
                let cloud = Cloud {
                    intensity,
                    rect,
                    width,
                };
                let (radius, within) = cloud.sized(0.0);
                let wanted = (5.0 * intensity).min((shorter + width) / 2.0);
                assert!((radius - wanted).abs() < 1e-9, "{radius} is not {wanted}");
                for (x, y) in outline {
                    let (nx, ny) = nearest(within, (*x, *y));
                    assert!((nx - x).abs() < 1e-9 && (ny - y).abs() < 1e-9);
                }
            }
        }
        let none = super::super::tests::parsed(&doc, "<< /BE << /S /S /I 2 >> >>");
        let track = Track::through(&[(0.0, 0.0), (9.0, 9.0)]).expect("points");
        assert!(matches!(room(&doc, &none, &track, 1.0), Ok(None)));
    }

    /// Whatever the outline: each ring is closed, an arc starts where the last
    /// ended, every arc is a radius from one of the row's points and no less from
    /// all the others, and outside the shape; and a cloud has a ring round it.
    #[test]
    fn a_clouds_arcs_are_outside_everything() {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        let coordinate = prop_oneof![
            3 => 0.0..60.0f64,
            // On a grid, so that sides run over each other and circles meet at
            // one point.
            2 => (0..=6i32).prop_map(|n| f64::from(n) * 10.0),
        ];
        let outline = proptest::collection::vec((coordinate.clone(), coordinate), 1..12);
        let mut runner = TestRunner::new(Config {
            cases: 256,
            failure_persistence: None,
            ..Config::default()
        });
        let result = runner.run(&(outline, 1.0..10.0f64), |(outline, radius)| {
            let centres = row(&outline, |_| true, radius);
            let rings = cloud(&centres, radius);
            prop_assert!(!rings.is_empty());
            for ring in &rings {
                let next = ring.iter().skip(1).chain(ring.first());
                for (cubic, next) in ring.iter().zip(next) {
                    prop_assert!(between(cubic[3], next[0]) < 1e-3 * radius);
                    for t in [0.25, 0.5, 0.75] {
                        let at = point(cubic, t);
                        let apart = centres
                            .iter()
                            .map(|centre| between(*centre, at))
                            .fold(f64::MAX, f64::min);
                        // A disc left out for one an eighth of a radius away is
                        // no nearer than that allows.
                        prop_assert!(
                            (radius * 0.87..=radius * 1.001).contains(&apart),
                            "{apart} from the row, of {radius}"
                        );
                        prop_assert_eq!(winding(&centres, at), 0);
                    }
                }
            }
            Ok(())
        });
        if let Err(failure) = result {
            panic!("{failure}");
        }
    }
}
