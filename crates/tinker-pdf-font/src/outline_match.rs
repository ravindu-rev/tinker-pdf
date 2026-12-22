//! Glyph outlines in a normal form, and when two are one glyph
//! (`docs/design/glyph-matching.md`).
//!
//! A [`GlyphForm`] is a glyph's outline in ems, its left edge at 0 and its
//! curves flattened. Two forms are one glyph where every edge of what each
//! draws lies within [`TOLERANCE`] of the other's outline and both fill the
//! same side of it, so a design at two units per em, at two side bearings, or
//! as TrueType and as CFF is one form, and two glyphs a face draws apart by
//! more than converting it moves them are two, however small the part that
//! differs. A form's [`FormSketch`], its box and the cells of a 16 × 16 grid it
//! surely fills and surely leaves empty, says cheaply that two are not.
//! PDF-free (ruling 8): the caller hands in an [`Outline`] as this crate
//! reads it and the face's units per em.
//!
//! Only the four operations, comparisons, rounding and `sqrt` are used, each
//! correctly rounded everywhere, so a form and a distance are the same on
//! every target (ruling 4).

use crate::outline::{Outline, Segment};

/// How far any edge of what one form draws may lie from the other's outline,
/// in ems, and the two still be one glyph.
pub const TOLERANCE: f64 = 1.0 / 300.0;

/// Cells a side of a sketch's grid.
pub const GRID: usize = 16;

/// The straight edges an outline may flatten to and have a form, and twice as
/// many points it may be measured at. An outline past either is of no glyph
/// of a text face, and has none.
const MAX_EDGES: usize = 4096;

/// How far a curve's straight pieces may lie from it, in ems.
const FLATNESS: f64 = TOLERANCE / 16.0;

/// How far apart, at most, the points stand at which an edge is measured, in
/// ems along each axis.
const STEP: f64 = 3.0 * TOLERANCE;

/// How far about a cell's centre a form is filled where the cell is surely
/// filled, and empty where it is surely empty, in ems. The same cell of two
/// forms [`TOLERANCE`] apart has centres as far apart along each axis, and
/// between them an edge moves by less than this, so no cell is surely filled
/// in the one and surely empty in the other.
const MARGIN: f64 = 2.5 * TOLERANCE;

/// Strips of equal height a form's box is cut into, each knowing the edges
/// near it.
const BANDS: usize = 32;

/// A point, in ems.
type Point = (f64, f64);

/// A straight edge of a flattened outline, from one point to the next.
type Edge = (Point, Point);

/// What a form is told apart by before its outline is read: its box, and the
/// cells of a grid over it that it surely fills and surely leaves empty.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FormSketch {
    /// The flattened outline's width, in ems.
    width: f64,
    /// Its lowest `y`, in ems from the baseline.
    bottom: f64,
    /// Its highest `y`.
    top: f64,
    /// Each row's surely filled cells, bottom row first; bit `i` is column
    /// `i`, left first.
    filled: [u16; GRID],
    /// Each row's surely empty cells.
    empty: [u16; GRID],
}

impl FormSketch {
    /// The flattened outline's width, in ems.
    #[must_use]
    pub fn width(&self) -> f64 {
        self.width
    }

    /// Its lowest `y`, in ems from the baseline.
    #[must_use]
    pub fn bottom(&self) -> f64 {
        self.bottom
    }

    /// Its highest `y`, in ems from the baseline.
    #[must_use]
    pub fn top(&self) -> f64 {
        self.top
    }

    /// The cells it surely fills, a row a number, bottom row first and bit
    /// `i` column `i` from the left.
    #[must_use]
    pub fn filled(&self) -> [u16; GRID] {
        self.filled
    }

    /// The cells it surely leaves empty, as [`FormSketch::filled`] gives them.
    #[must_use]
    pub fn empty(&self) -> [u16; GRID] {
        self.empty
    }

    /// Whether the forms of the two sketches could be one glyph: their boxes
    /// agree to [`TOLERANCE`] on every side, and no cell is surely filled in
    /// the one and surely empty in the other. Two forms that are one glyph
    /// always could; most that could not are told so here, and only the
    /// others' outlines need comparing.
    #[must_use]
    pub fn may_be(&self, other: &FormSketch) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() <= TOLERANCE;
        let apart = |a: &[u16; GRID], b: &[u16; GRID]| a.iter().zip(b).any(|(a, b)| a & b != 0);
        near(self.width, other.width)
            && near(self.bottom, other.bottom)
            && near(self.top, other.top)
            && !apart(&self.filled, &other.empty)
            && !apart(&self.empty, &other.filled)
    }
}

/// A glyph's outline in its normal form.
#[derive(Clone, Debug)]
pub struct GlyphForm {
    /// Its box and what it surely fills.
    sketch: FormSketch,
    /// The outline's straight edges, in the order it is drawn, none of them
    /// a point.
    edges: Vec<Edge>,
    /// The edges that come within [`TOLERANCE`] of each band, band after
    /// band, the lowest first.
    near: Vec<Edge>,
    /// Where each band's edges start in `near`, and where the last one's end.
    starts: [usize; BANDS + 1],
}

impl GlyphForm {
    /// The form of `outline`, in a face of `units_per_em`.
    ///
    /// Every coordinate is divided by the units per em, and the outline moved
    /// along `x` so its left edge is 0 and left where it is along `y`. Each
    /// quadratic and cubic is flattened into as many equal steps of its
    /// parameter as keep the straight pieces within a sixteenth of
    /// [`TOLERANCE`] of it, and each contour is closed as a fill closes it.
    /// `None` for an outline that draws nothing — no contour, or no width or
    /// no height — for a units per em that is not a positive number, where a
    /// coordinate is not finite, and for an outline of more edges than any
    /// glyph of a text face has, which a comparison would take too long over.
    #[must_use]
    pub fn of(outline: &Outline, units_per_em: f64) -> Option<GlyphForm> {
        GlyphForm::of_counted(outline, units_per_em).0
    }

    /// [`GlyphForm::of`], and the steps it took: a segment for each the
    /// outline has, an edge for each it flattens to and for each band one is
    /// near, and an edge for each a line of the sketch's cells is crossed
    /// with (`docs/design/resource-exhaustion.md`, "The counters").
    #[must_use]
    pub fn of_counted(outline: &Outline, units_per_em: f64) -> (Option<GlyphForm>, u64) {
        let mut edges = Vec::new();
        let read = normalised(outline, units_per_em, &mut edges);
        let mut steps = (outline.segments.len() + edges.len()) as u64;
        let Some([width, bottom, top]) = read else {
            return (None, steps);
        };
        let (near, starts) = bands(&edges, bottom, top - bottom);
        steps = steps.saturating_add(near.len() as u64);
        let mut form = GlyphForm {
            sketch: FormSketch {
                width,
                bottom,
                top,
                filled: [0; GRID],
                empty: [0; GRID],
            },
            edges,
            near,
            starts,
        };
        steps = steps.saturating_add(form.fill_cells());
        (Some(form), steps)
    }

    /// The form's box and what it surely fills.
    #[must_use]
    pub fn sketch(&self) -> &FormSketch {
        &self.sketch
    }

    /// How far apart the two forms are, in ems: the farthest any edge of what
    /// one draws lies from the other's outline, by the points it is measured
    /// at — every corner, and an edge's own a hundredth of an em apart or
    /// nearer. `None` where that is past [`TOLERANCE`] or the two fill
    /// another side of one outline: two glyphs.
    ///
    /// An edge inside what its form fills — one of two contours that overlap
    /// — is no edge of what it draws, so a drawing and the same drawing with
    /// its overlaps merged are one.
    #[must_use]
    pub fn distance(&self, other: &GlyphForm) -> Option<f64> {
        self.distance_counted(other).0
    }

    /// [`GlyphForm::distance`], and the steps it took: an edge for each edge
    /// a point was measured against, and for each looked at to say which side
    /// of one is filled. None where the sketches tell the two apart.
    #[must_use]
    pub fn distance_counted(&self, other: &GlyphForm) -> (Option<f64>, u64) {
        let mut steps = 0;
        let farthest = self.farthest(other, &mut steps);
        (farthest.map(f64::sqrt), steps)
    }

    /// The square of [`GlyphForm::distance`].
    fn farthest(&self, other: &GlyphForm, steps: &mut u64) -> Option<f64> {
        if !self.sketch.may_be(&other.sketch) {
            return None;
        }
        let there = self.strays(other, steps)?;
        Some(there.max(other.strays(self, steps)?))
    }

    /// Whether the two forms are one glyph: [`GlyphForm::distance`] is within
    /// [`TOLERANCE`].
    #[must_use]
    pub fn is_one_glyph(&self, other: &GlyphForm) -> bool {
        self.distance(other).is_some()
    }

    /// The square of the farthest any edge of what this form draws lies from
    /// `other`'s outline, or `None` past the tolerance.
    fn strays(&self, other: &GlyphForm, steps: &mut u64) -> Option<f64> {
        let mut worst = 0.0f64;
        for &(a, b) in &self.edges {
            let count = points_along(a, b)?;
            for k in 0..count {
                let at = |k: f64| lerp(a, b, k / f64::from(count));
                let point = at(f64::from(k));
                let near = other.squared_distance(point, worst, steps);
                if near <= TOLERANCE * TOLERANCE {
                    worst = worst.max(near);
                } else if self.draws_edge_at(at(f64::from(k) + 0.5), (a, b), steps) {
                    return None;
                }
            }
        }
        Some(worst)
    }

    /// The square of `point`'s distance from the nearest of the outline's
    /// edges, exact where it is within the tolerance and past `enough`: one
    /// no farther than `enough` is answered as soon as it is found.
    fn squared_distance(&self, point: Point, enough: f64, steps: &mut u64) -> f64 {
        let mut best = f64::INFINITY;
        for &(a, b) in self.near(point.1) {
            *steps = steps.saturating_add(1);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let along = (point.0 - a.0) * dx + (point.1 - a.1) * dy;
            let t = (along / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            let (x, y) = (a.0 + dx * t - point.0, a.1 + dy * t - point.1);
            let squared = x * x + y * y;
            if squared < best {
                best = squared;
                if best <= enough {
                    break;
                }
            }
        }
        best
    }

    /// Whether `edge` of this outline is an edge of what the form draws at
    /// `point` of it: filled on one side of it and empty on the other.
    fn draws_edge_at(&self, point: Point, (a, b): Edge, steps: &mut u64) -> bool {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = (dx * dx + dy * dy).sqrt();
        let aside = TOLERANCE / 1024.0;
        let (x, y) = (-dy / length * aside, dx / length * aside);
        let mut filled = |x: f64, y: f64| {
            let at = (point.0 + x, point.1 + y);
            *steps = steps.saturating_add(self.near(at.1).len() as u64);
            self.winding(at) != 0
        };
        filled(x, y) != filled(-x, -y)
    }

    /// The winding number of the outline about `point`.
    fn winding(&self, (x, y): Point) -> i32 {
        self.near(y)
            .iter()
            .filter_map(|&edge| crossing(edge, y))
            .filter(|&(at, _)| at < x)
            .map(|(_, direction)| direction)
            .sum()
    }

    /// The edges near the height `y`: every one within the tolerance of a
    /// point there, and every one that crosses it.
    fn near(&self, y: f64) -> &[Edge] {
        let bottom = self.sketch.bottom;
        let band = band_of(y, bottom, self.sketch.top - bottom);
        match (self.starts.get(band), self.starts.get(band + 1)) {
            (Some(&start), Some(&end)) => self.near.get(start..end).unwrap_or(&[]),
            _ => &[],
        }
    }

    /// Finds the sketch's cells: one is surely filled where its centre and
    /// the eight points [`MARGIN`] about it are inside by the nonzero rule,
    /// and surely empty where all nine are outside. Says how many edges its
    /// lines were crossed with.
    fn fill_cells(&mut self) -> u64 {
        let (width, bottom) = (self.sketch.width, self.sketch.bottom);
        let height = self.sketch.top - bottom;
        let cells = GRID as f64;
        let mut filled = [u16::MAX; GRID];
        let mut empty = [u16::MAX; GRID];
        let mut crossings: Vec<(f64, i32)> = Vec::new();
        let mut crossed = 0u64;
        for (row, (filled, empty)) in filled.iter_mut().zip(&mut empty).enumerate() {
            let centre = bottom + (row as f64 + 0.5) * height / cells;
            for y in [centre - MARGIN, centre, centre + MARGIN] {
                let near = self.near(y);
                crossed = crossed.saturating_add(near.len() as u64);
                crossings.clear();
                crossings.extend(near.iter().filter_map(|&edge| crossing(edge, y)));
                crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
                for aside in [-MARGIN, 0.0, MARGIN] {
                    let mut winding = 0;
                    let mut left = crossings.iter().peekable();
                    for column in 0..GRID {
                        let x = (column as f64 + 0.5) * width / cells + aside;
                        while let Some((_, direction)) = left.next_if(|(at, _)| *at < x) {
                            winding += direction;
                        }
                        if winding == 0 {
                            *filled &= !(1 << column);
                        } else {
                            *empty &= !(1 << column);
                        }
                    }
                }
            }
        }
        self.sketch.filled = filled;
        self.sketch.empty = empty;
        crossed
    }
}

/// What a form is found to be among known ones ([`nearest`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormMatch<T> {
    /// No known form is one glyph with it.
    Unmatched,
    /// The nearest known form within the tolerance, every one within it
    /// standing for this.
    Matched(T),
    /// Known forms standing for two things or more are each within the
    /// tolerance: a wrong answer is worse than none, so none is taken.
    Ambiguous,
}

/// The thing the nearest of a glyph's known forms stands for
/// (`docs/design/glyph-matching.md`, "The distance, and when two forms are
/// one glyph"), `within` the forms that are one glyph with it, each its
/// [`GlyphForm::distance`] and what it stands for: the nearest's, the first
/// of equals, and only where every one of them stands for the same thing;
/// [`FormMatch::Ambiguous`] where two stand for different things, and
/// [`FormMatch::Unmatched`] where there is none.
pub fn nearest<T: PartialEq>(within: impl IntoIterator<Item = (f64, T)>) -> FormMatch<T> {
    let mut best: Option<(f64, T)> = None;
    for (distance, stands_for) in within {
        match &best {
            Some((_, held)) if *held != stands_for => return FormMatch::Ambiguous,
            Some((nearest, _)) if distance >= *nearest => {}
            _ => best = Some((distance, stands_for)),
        }
    }
    match best {
        Some((_, stands_for)) => FormMatch::Matched(stands_for),
        None => FormMatch::Unmatched,
    }
}

/// Where `edge` crosses the line at height `y`, and the way it crosses, as
/// the nonzero rule counts it, or `None` where it does not.
fn crossing(((ax, ay), (bx, by)): Edge, y: f64) -> Option<(f64, i32)> {
    let direction = if ay <= y && by > y {
        1
    } else if by <= y && ay > y {
        -1
    } else {
        return None;
    };
    Some((ax + (y - ay) * (bx - ax) / (by - ay), direction))
}

/// Reads `outline`'s edges into `edges` in the normal form
/// [`GlyphForm::of`] gives them, and says their width, their lowest `y` and
/// their highest; `None` where it has no form, `edges` then what was read
/// before that was known.
fn normalised(outline: &Outline, units_per_em: f64, edges: &mut Vec<Edge>) -> Option<[f64; 3]> {
    if !(units_per_em.is_finite() && units_per_em > 0.0) {
        return None;
    }
    flatten(outline, units_per_em, edges)?;
    let (first, _) = *edges.first()?;
    let (mut left, mut right) = (first.0, first.0);
    let (mut bottom, mut top) = (first.1, first.1);
    for (a, b) in edges.iter() {
        for &(x, y) in [a, b] {
            left = left.min(x);
            right = right.max(x);
            bottom = bottom.min(y);
            top = top.max(y);
        }
    }
    let (width, height) = (right - left, top - bottom);
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
        return None;
    }
    for (a, b) in edges.iter_mut() {
        a.0 -= left;
        b.0 -= left;
    }
    // The points it is measured at, which a face far larger than its em has
    // too many of.
    let points = edges.iter().try_fold(0usize, |sum, &(a, b)| {
        let sum = sum + usize::try_from(points_along(a, b)?).ok()?;
        (sum <= 2 * MAX_EDGES).then_some(sum)
    });
    points.map(|_| [width, bottom, top])
}

/// How many points an edge from `a` to `b` is measured at, its start the
/// first and its end the next edge's: enough to stand at most [`STEP`] apart
/// along each axis. `None` for more than any outline may have.
fn points_along(a: Point, b: Point) -> Option<u32> {
    let reach = (b.0 - a.0).abs().max((b.1 - a.1).abs());
    whole((reach / STEP).ceil(), 2 * MAX_EDGES)
}

/// `count` as a whole number of at least one, or `None` where it is not a
/// number or is past `most`.
fn whole(count: f64, most: usize) -> Option<u32> {
    (count <= most as f64).then_some((count as u32).max(1))
}

/// The band of a box `height` high from `bottom` that the height `y` is in,
/// the lowest or the highest where it is below or above the box.
fn band_of(y: f64, bottom: f64, height: f64) -> usize {
    let band = ((y - bottom) / height * BANDS as f64).floor();
    band.clamp(0.0, (BANDS - 1) as f64) as usize
}

/// The edges near each band of the box `height` high from `bottom`, band
/// after band, each band's in the order they are drawn, and where each band's
/// start and the last one's end: an edge is near every band that comes within
/// [`TOLERANCE`] of it.
fn bands(edges: &[Edge], bottom: f64, height: f64) -> (Vec<Edge>, [usize; BANDS + 1]) {
    let near_to = |&((_, ay), (_, by)): &Edge| {
        band_of(ay.min(by) - TOLERANCE, bottom, height)
            ..=band_of(ay.max(by) + TOLERANCE, bottom, height)
    };
    let mut starts = [0; BANDS + 1];
    for edge in edges {
        for band in near_to(edge) {
            if let Some(count) = starts.get_mut(band + 1) {
                *count += 1;
            }
        }
    }
    let mut end = 0;
    for start in &mut starts {
        end += *start;
        *start = end;
    }
    let mut near = vec![((0.0, 0.0), (0.0, 0.0)); end];
    let mut next = starts;
    for edge in edges {
        for band in near_to(edge) {
            if let Some(at) = next.get_mut(band) {
                if let Some(slot) = near.get_mut(*at) {
                    *slot = *edge;
                }
                *at += 1;
            }
        }
    }
    (near, starts)
}

/// Adds `outline`'s contours to `edges` as straight edges in ems, each
/// contour closed and no edge a point; `None` where a coordinate is not
/// finite or there are more than [`MAX_EDGES`].
fn flatten(outline: &Outline, units_per_em: f64, edges: &mut Vec<Edge>) -> Option<()> {
    let scale = |x: f64, y: f64| (x / units_per_em, y / units_per_em);
    let mut start: Option<Point> = None;
    let mut pen = (0.0, 0.0);
    for segment in &outline.segments {
        match *segment {
            Segment::MoveTo { x, y } => {
                if let Some(start) = start {
                    add(edges, pen, start)?;
                }
                pen = scale(x, y);
                start = Some(pen);
            }
            Segment::LineTo { x, y } => {
                let to = scale(x, y);
                start.get_or_insert(pen);
                add(edges, pen, to)?;
                pen = to;
            }
            Segment::QuadTo { cx, cy, x, y } => {
                let (from, c, to) = (pen, scale(cx, cy), scale(x, y));
                start.get_or_insert(from);
                // One chord strays from a quadratic by at most a quarter of
                // its second difference.
                let count = pieces(bend(from, c, to) / 4.0)?;
                for k in 1..=count {
                    let t = f64::from(k) / f64::from(count);
                    let point = lerp(lerp(from, c, t), lerp(c, to, t), t);
                    add(edges, pen, point)?;
                    pen = point;
                }
            }
            Segment::CurveTo {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => {
                let (from, c1, c2, to) = (pen, scale(c1x, c1y), scale(c2x, c2y), scale(x, y));
                start.get_or_insert(from);
                // And from a cubic by at most three quarters of the larger
                // of its two.
                let count = pieces(bend(from, c1, c2).max(bend(c1, c2, to)) * 0.75)?;
                for k in 1..=count {
                    let t = f64::from(k) / f64::from(count);
                    let (a, b, c) = (lerp(from, c1, t), lerp(c1, c2, t), lerp(c2, to, t));
                    let point = lerp(lerp(a, b, t), lerp(b, c, t), t);
                    add(edges, pen, point)?;
                    pen = point;
                }
            }
            Segment::Close => {
                if let Some(start) = start.take() {
                    add(edges, pen, start)?;
                    pen = start;
                }
            }
        }
    }
    if let Some(start) = start {
        add(edges, pen, start)?;
    }
    Some(())
}

/// Adds the edge from `a` to `b` unless it is a point; `None` where an end is
/// not finite or `edges` holds [`MAX_EDGES`].
fn add(edges: &mut Vec<Edge>, a: Point, b: Point) -> Option<()> {
    let finite = |(x, y): Point| x.is_finite() && y.is_finite();
    if !(finite(a) && finite(b)) {
        return None;
    }
    if a != b {
        if edges.len() >= MAX_EDGES {
            return None;
        }
        edges.push((a, b));
    }
    Some(())
}

/// The length of the second difference of three points in a row.
fn bend(a: Point, b: Point, c: Point) -> f64 {
    let (x, y) = (a.0 - 2.0 * b.0 + c.0, a.1 - 2.0 * b.1 + c.1);
    (x * x + y * y).sqrt()
}

/// How many equal steps of its parameter flatten a curve one chord strays
/// `deviation` from to within [`FLATNESS`]: it falls as the square of their
/// number.
fn pieces(deviation: f64) -> Option<u32> {
    whole((deviation / FLATNESS).sqrt().ceil(), MAX_EDGES)
}

/// The point `t` of the way from `a` to `b`.
fn lerp(a: Point, b: Point, t: f64) -> Point {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{glyf, Sfnt};
    use std::collections::BTreeSet;

    /// The committed Liberation Sans, a TrueType face at 2 048 units an em.
    const SANS: &[u8] = include_bytes!("../data/liberation/LiberationSans-Regular.ttf");

    /// `outline` with every point mapped by `point`.
    fn mapped(outline: &Outline, point: impl Fn(f64, f64) -> (f64, f64)) -> Outline {
        let segments = outline
            .segments
            .iter()
            .map(|segment| match *segment {
                Segment::MoveTo { x, y } => {
                    let (x, y) = point(x, y);
                    Segment::MoveTo { x, y }
                }
                Segment::LineTo { x, y } => {
                    let (x, y) = point(x, y);
                    Segment::LineTo { x, y }
                }
                Segment::QuadTo { cx, cy, x, y } => {
                    let ((cx, cy), (x, y)) = (point(cx, cy), point(x, y));
                    Segment::QuadTo { cx, cy, x, y }
                }
                Segment::CurveTo {
                    c1x,
                    c1y,
                    c2x,
                    c2y,
                    x,
                    y,
                } => {
                    let ((c1x, c1y), (c2x, c2y), (x, y)) =
                        (point(c1x, c1y), point(c2x, c2y), point(x, y));
                    Segment::CurveTo {
                        c1x,
                        c1y,
                        c2x,
                        c2y,
                        x,
                        y,
                    }
                }
                Segment::Close => Segment::Close,
            })
            .collect();
        Outline { segments }
    }

    /// `outline` as a CFF conversion of it writes it: each quadratic raised
    /// to the cubic it is (`c1 = p0 + 2/3 (q - p0)`, `c2 = p1 + 2/3 (q - p1)`),
    /// every point rounded to a whole unit as a charstring holds it.
    fn as_cff(outline: &Outline) -> Outline {
        let mut pen = (0.0, 0.0);
        let mut start = (0.0, 0.0);
        let mut segments = Vec::with_capacity(outline.segments.len());
        for segment in &outline.segments {
            let segment = match *segment {
                Segment::QuadTo { cx, cy, x, y } => {
                    let third = |a: f64, q: f64| (a + 2.0 * (q - a) / 3.0).round();
                    Segment::CurveTo {
                        c1x: third(pen.0, cx),
                        c1y: third(pen.1, cy),
                        c2x: third(x, cx),
                        c2y: third(y, cy),
                        x: x.round(),
                        y: y.round(),
                    }
                }
                other => other,
            };
            match segment {
                Segment::MoveTo { x, y } => {
                    pen = (x, y);
                    start = pen;
                }
                Segment::LineTo { x, y } | Segment::CurveTo { x, y, .. } => pen = (x, y),
                Segment::Close => pen = start,
                Segment::QuadTo { .. } => {}
            }
            segments.push(segment);
        }
        Outline { segments }
    }

    /// The glyphs of `sfnt` that draw something, each with its outline and
    /// its form.
    fn glyphs(sfnt: &Sfnt) -> Vec<(u16, Outline, GlyphForm)> {
        let count = sfnt.glyph_count().expect("the face counts its glyphs");
        (0..count)
            .filter_map(|glyph| {
                let outline = glyf::outline(sfnt, glyph)?;
                let form = GlyphForm::of(&outline, f64::from(sfnt.units_per_em))?;
                Some((glyph, outline, form))
            })
            .collect()
    }

    /// **One design is one glyph at any units per em, side bearing or
    /// format** (FT-35.2): a dozen glyphs of the committed face — curves,
    /// counters, a descender, a diacritic — and every sixteenth it draws,
    /// scaled to 1 000 and to 1 024 units an em and rounded, moved by a side
    /// bearing either way, and written as CFF from its TrueType outline at
    /// either size, is one glyph with itself as read, and every two of those
    /// conversions are one glyph with each other.
    #[test]
    fn one_design_at_any_units_per_em_side_bearing_or_format_is_one_glyph() {
        let sfnt = Sfnt::parse(SANS).expect("the committed face parses");
        let upem = f64::from(sfnt.units_per_em);
        assert_eq!(upem, 2048.0);
        let named = [
            'a', 'g', 'O', 'R', 'S', '8', '&', '@', '\u{E9}', 'Q', '%', 'w',
        ]
        .map(|ch| sfnt.glyph_for_char(ch).expect("the face draws it"));
        let mut tested = 0;
        for (glyph, outline, form) in glyphs(&sfnt) {
            if glyph % 16 != 0 && !named.contains(&glyph) {
                continue;
            }
            tested += 1;
            // `outline` at `units` an em, moved `aside` before it is rounded.
            let at = |outline: &Outline, units: f64, aside: f64| {
                let scale = units / upem;
                let outline = mapped(outline, |x, y| {
                    ((x * scale + aside).round(), (y * scale).round())
                });
                GlyphForm::of(&outline, units).expect("it draws")
            };
            let cff = as_cff(&outline);
            let all = [
                ("as read", form),
                ("at 1 000 units an em", at(&outline, 1000.0, 0.0)),
                ("at 1 024, moved", at(&outline, 1024.0, 31.4)),
                ("moved right", at(&outline, upem, 57.0)),
                ("moved left", at(&outline, upem, -40.0)),
                ("as CFF", at(&cff, upem, 0.0)),
                ("as CFF at 1 000", at(&cff, 1000.0, 0.3)),
            ];
            for (n, (what, one)) in all.iter().enumerate() {
                for (as_well, other) in &all[n..] {
                    assert!(one.is_one_glyph(other), "{glyph}: {what}, {as_well}");
                }
            }
        }
        assert!(tested > 150, "{tested} glyphs");
    }

    /// The characters whose glyphs the committed face draws from other points
    /// and nowhere farther apart than two conversions of one design may lie:
    /// one picture a row, a letter of two or three scripts or a mark and its
    /// other form.
    const ONE_PICTURE: [&[char]; 16] = [
        // The ogonek and the low grave, each beside its combining mark.
        &['\u{2DB}', '\u{328}'],
        &['\u{2CE}', '\u{316}'],
        // The kra, the kappa and the small capital K.
        &['\u{138}', '\u{3BA}', '\u{1D0B}'],
        // Upsilon with a tonos, and with an oxia.
        &['\u{3CD}', '\u{1F7B}'],
        // Latin, Cyrillic and Greek letters under one mark.
        &['\u{102}', '\u{4D0}', '\u{1FB8}'],
        &['\u{115}', '\u{4D7}'],
        &['\u{C4}', '\u{4D2}'],
        &['\u{E4}', '\u{4D3}'],
        &['\u{F6}', '\u{4E7}'],
        &['\u{233}', '\u{4EF}'],
        &['\u{178}', '\u{3AB}'],
        &['\u{12A}', '\u{1FD9}'],
        // The open E and the reversed ze; the turned V and the lambda.
        &['\u{190}', '\u{510}'],
        &['\u{245}', '\u{39B}'],
        // The colon and the sof pasuq; the yetiv and the mahapakh.
        &[':', '\u{5C3}'],
        &['\u{59A}', '\u{5A4}'],
    ];

    /// `outline`'s contours, each as its points in quarter units, the left
    /// edge of them all at 0, in one order.
    fn contours(outline: &Outline) -> Vec<Vec<(i64, i64)>> {
        let mut contours: Vec<Vec<(i64, i64)>> = Vec::new();
        for segment in &outline.segments {
            let points = match *segment {
                Segment::MoveTo { x, y } => {
                    contours.push(Vec::new());
                    vec![(x, y)]
                }
                Segment::LineTo { x, y } => vec![(x, y)],
                Segment::QuadTo { cx, cy, x, y } => vec![(cx, cy), (x, y)],
                Segment::CurveTo { .. } => panic!("a TrueType face draws no cubic"),
                Segment::Close => Vec::new(),
            };
            let quarters = |(x, y): (f64, f64)| ((x * 4.0) as i64, (y * 4.0) as i64);
            contours
                .last_mut()
                .expect("a contour is open")
                .extend(points.into_iter().map(quarters));
        }
        let left = contours.iter().flatten().map(|&(x, _)| x).min();
        for (x, _) in contours.iter_mut().flatten() {
            *x -= left.expect("a point");
        }
        contours.sort();
        contours
    }

    /// **Every pair of a face's glyphs that are not one drawing is two
    /// glyphs** (FT-35.2): of the committed face's glyphs, every two that are
    /// one glyph are drawn from the same points, or are one picture in two
    /// characters as [`ONE_PICTURE`] lists them, and every pair of either is
    /// found. The pairs a box and a grid alone take for one are two: letters
    /// differing in an accent, in a breathing or in a point, a small capital
    /// H and a Cyrillic en, and circles of one outline each half filled.
    #[test]
    fn every_pair_of_a_faces_glyphs_not_one_drawing_is_two_glyphs() {
        let sfnt = Sfnt::parse(SANS).expect("the committed face parses");
        let mut drawn: Vec<_> = glyphs(&sfnt)
            .into_iter()
            .map(|(glyph, outline, form)| (glyph, contours(&outline), form))
            .collect();
        let width = |form: &GlyphForm| form.sketch().width();
        drawn.sort_by(|(_, _, a), (_, _, b)| width(a).total_cmp(&width(b)));
        let mut alike = 0;
        let mut found = BTreeSet::new();
        for (n, (glyph, points, form)) in drawn.iter().enumerate() {
            for (other, other_points, other_form) in &drawn[n + 1..] {
                if width(other_form) - width(form) > TOLERANCE {
                    break;
                }
                let one = form.is_one_glyph(other_form);
                if points == other_points {
                    assert!(one, "glyphs {glyph} and {other} are drawn alike");
                    alike += 1;
                } else if one {
                    found.insert((*glyph.min(other), *glyph.max(other)));
                }
            }
        }
        assert!(alike > 400, "{alike} pairs drawn from the same points");
        let glyph_of = |ch: char| sfnt.glyph_for_char(ch).expect("the face draws it");
        let drawing = |ch: char| {
            let (_, points, form) = drawn
                .iter()
                .find(|(glyph, _, _)| *glyph == glyph_of(ch))
                .expect("the character draws something");
            (points, form)
        };
        let mut listed = BTreeSet::new();
        for picture in ONE_PICTURE {
            for (n, &ch) in picture.iter().enumerate() {
                for &other in &picture[n + 1..] {
                    if drawing(ch).0 != drawing(other).0 {
                        let (a, b) = (glyph_of(ch), glyph_of(other));
                        listed.insert((a.min(b), a.max(b)));
                    }
                }
            }
        }
        assert_eq!(found, listed);
        for (ch, other) in [
            ('\u{C0}', '\u{C1}'),
            ('\u{E8}', '\u{E9}'),
            ('\u{1F00}', '\u{1F01}'),
            ('\u{1F10}', '\u{1F11}'),
            ('\u{FB2A}', '\u{FB2B}'),
            ('\u{29C}', '\u{43D}'),
            ('\u{25D0}', '\u{25D1}'),
        ] {
            assert_eq!(
                drawing(ch).1.distance(drawing(other).1),
                None,
                "{ch} {other}"
            );
        }
    }

    /// `segments` closed through `points`, in the order given.
    fn polygon(points: &[(f64, f64)]) -> Vec<Segment> {
        let mut segments: Vec<Segment> = points
            .iter()
            .enumerate()
            .map(|(n, &(x, y))| match n {
                0 => Segment::MoveTo { x, y },
                _ => Segment::LineTo { x, y },
            })
            .collect();
        segments.push(Segment::Close);
        segments
    }

    /// A rectangle's corners, from its lower left, one way round.
    fn rectangle(x0: f64, y0: f64, x1: f64, y1: f64) -> [(f64, f64); 4] {
        [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
    }

    /// The form of `contours` drawn at 1 000 units an em.
    fn drawn(contours: &[Vec<Segment>]) -> GlyphForm {
        let segments = contours.concat();
        GlyphForm::of(&Outline { segments }, 1000.0).expect("it draws")
    }

    /// Whether the two forms are one drawing, but for the last bits of the
    /// points an edge is measured at.
    fn same(one: &GlyphForm, other: &GlyphForm) -> bool {
        one.distance(other).is_some_and(|apart| apart < 1e-12)
    }

    /// A rectangle from `(x, 0)` `width` wide and `height` high, in units
    /// of 1 000 an em.
    fn stem(x: f64, width: f64, height: f64) -> Outline {
        Outline {
            segments: polygon(&rectangle(x, 0.0, x + width, height)),
        }
    }

    /// What `known`, forms and the character each stands for, say `form` is.
    fn look_up(form: &GlyphForm, known: &[(&GlyphForm, char)]) -> FormMatch<char> {
        nearest(
            known
                .iter()
                .filter_map(|&(known, ch)| Some((form.distance(known)?, ch))),
        )
    }

    /// **A near miss is not a match** (FT-35.2): an `l` and an `I` of one
    /// stem, at an ascender's height and a capital's 0.005 em lower, stay two
    /// glyphs, as they do 0.015 em apart; the `l` drawn again 0.003 em taller
    /// and at another side bearing is matched to the `l`; and a glyph standing
    /// between them, within the tolerance of both, is refused as ambiguous,
    /// as nothing is matched far from both.
    #[test]
    fn a_near_miss_is_not_a_match() {
        let form = |outline: &Outline| GlyphForm::of(outline, 1000.0).expect("it draws");
        let ell = form(&stem(60.0, 90.0, 730.0));
        for height in [725.0, 715.0] {
            let eye = form(&stem(80.0, 90.0, height));
            assert!(!ell.is_one_glyph(&eye), "an l and an I are two");
            let known = [(&ell, 'l'), (&eye, 'I')];
            let twin = form(&stem(25.0, 90.0, 733.0));
            assert_eq!(look_up(&twin, &known), FormMatch::Matched('l'));
        }
        let eye = form(&stem(80.0, 90.0, 725.0));
        let known = [(&ell, 'l'), (&eye, 'I')];
        let between = form(&stem(0.0, 90.0, 727.0));
        assert!(between.is_one_glyph(&ell) && between.is_one_glyph(&eye));
        assert_eq!(look_up(&between, &known), FormMatch::Ambiguous);
        for far in [stem(0.0, 300.0, 500.0), stem(0.0, 90.0, 720.0)] {
            assert_eq!(look_up(&form(&far), &known), FormMatch::Unmatched);
        }
        // Two known forms standing for one thing are no ambiguity.
        assert_eq!(
            look_up(&between, &[(&ell, 'l'), (&eye, 'l')]),
            FormMatch::Matched('l')
        );
    }

    /// **The form is the outline's, however it is drawn** (FT-35.2): a ring
    /// drawn in either direction, starting anywhere and its contours in
    /// either order is one form, its counter empty and its rim filled; and an
    /// outline that draws nothing, or a units per em that is no positive
    /// number, has none.
    #[test]
    fn contour_order_start_and_direction_move_nothing() {
        let square = |x0: f64, y0: f64, x1: f64, y1: f64, clockwise: bool| {
            let mut points = rectangle(x0, y0, x1, y1);
            if clockwise {
                points.reverse();
            }
            polygon(&points)
        };
        let ring = |outer_first: bool, clockwise: bool| {
            let outer = square(0.0, 0.0, 800.0, 800.0, clockwise);
            let inner = square(200.0, 200.0, 600.0, 600.0, !clockwise);
            if outer_first {
                drawn(&[outer, inner])
            } else {
                drawn(&[inner, outer])
            }
        };
        let form = ring(true, false);
        let sketch = form.sketch();
        for (outer_first, clockwise) in [(false, false), (true, true), (false, true)] {
            let other = ring(outer_first, clockwise);
            assert_eq!(other.sketch(), sketch);
            assert!(same(&form, &other));
        }
        assert_eq!(
            (sketch.width(), sketch.bottom(), sketch.top()),
            (0.8, 0.0, 0.8)
        );
        let (filled, empty) = (sketch.filled(), sketch.empty());
        assert_eq!(filled[0], u16::MAX, "the rim's bottom row");
        assert_eq!(filled[8], 0b1111_0000_0000_1111, "the counter's middle");
        assert_eq!((empty[0], empty[8]), (0, 0b0000_1111_1111_0000));
        let none = |outline: &Outline, units: f64| GlyphForm::of(outline, units).is_none();
        assert!(none(&Outline::default(), 1000.0));
        assert!(none(&stem(0.0, 0.0, 700.0), 1000.0));
        assert!(none(&stem(0.0, 90.0, 700.0), 0.0));
        assert!(none(&stem(0.0, 90.0, 700.0), f64::NAN));
        assert!(none(&stem(f64::INFINITY, 90.0, 700.0), 1000.0));
    }

    /// **What is compared is what is drawn** (FT-35.2): a cross of two bars
    /// that overlap is one glyph with the cross drawn as one contour, which
    /// has no edge where the bars cross; and a ring whose counter's contour
    /// runs the same way as its rim, and so is filled, is not one glyph with
    /// the ring, whose outline is the same.
    #[test]
    fn overlapping_contours_are_their_union_and_a_filled_counter_is_not_empty() {
        let bars = drawn(&[
            polygon(&rectangle(0.0, 300.0, 700.0, 400.0)),
            polygon(&rectangle(300.0, 0.0, 400.0, 700.0)),
        ]);
        let cross = drawn(&[polygon(&[
            (0.0, 300.0),
            (300.0, 300.0),
            (300.0, 0.0),
            (400.0, 0.0),
            (400.0, 300.0),
            (700.0, 300.0),
            (700.0, 400.0),
            (400.0, 400.0),
            (400.0, 700.0),
            (300.0, 700.0),
            (300.0, 400.0),
            (0.0, 400.0),
        ])]);
        assert_eq!(bars.sketch(), cross.sketch());
        assert!(same(&bars, &cross));
        let rim = polygon(&rectangle(0.0, 0.0, 700.0, 700.0));
        let mut points = rectangle(100.0, 100.0, 600.0, 600.0);
        let solid = drawn(&[rim.clone(), polygon(&points)]);
        points.reverse();
        let ring = drawn(&[rim.clone(), polygon(&points)]);
        assert_eq!(ring.distance(&solid), None);
        // Filled, the counter's contour draws no edge: a plain square is it.
        assert!(same(&solid, &drawn(&[rim])));
    }

    /// **A curve's pieces lie within a sixteenth of the tolerance of it**
    /// (FT-35.2), quadratic and cubic, of any size a glyph is drawn at: no
    /// point of the curve, taken at a thousand parameters, is farther from
    /// them.
    #[test]
    fn a_curve_is_flattened_to_within_a_sixteenth_of_the_tolerance() {
        for size in [30.0, 400.0, 3000.0] {
            let quadratic = Segment::QuadTo {
                cx: size,
                cy: 0.0,
                x: size,
                y: size,
            };
            let cubic = Segment::CurveTo {
                c1x: size * 1.5,
                c1y: 0.0,
                c2x: -size * 0.5,
                c2y: size,
                x: size,
                y: size,
            };
            for (curve, control) in [
                (quadratic, vec![(0.0, 0.0), (size, 0.0), (size, size)]),
                (
                    cubic,
                    vec![
                        (0.0, 0.0),
                        (size * 1.5, 0.0),
                        (-size * 0.5, size),
                        (size, size),
                    ],
                ),
            ] {
                let segments = vec![Segment::MoveTo { x: 0.0, y: 0.0 }, curve, Segment::Close];
                let mut edges = Vec::new();
                flatten(&Outline { segments }, 1000.0, &mut edges).expect("within the cap");
                assert!(edges.len() > 2, "{} pieces", edges.len());
                for k in 0..=1000 {
                    let t = f64::from(k) / 1000.0;
                    let mut points = control.clone();
                    while points.len() > 1 {
                        points = points.windows(2).map(|p| lerp(p[0], p[1], t)).collect();
                    }
                    let (x, y) = (points[0].0 / 1000.0, points[0].1 / 1000.0);
                    let nearest = edges
                        .iter()
                        .map(|&(a, b)| {
                            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                            let along = (x - a.0) * dx + (y - a.1) * dy;
                            let t = (along / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                            let (x, y) = (a.0 + dx * t - x, a.1 + dy * t - y);
                            x * x + y * y
                        })
                        .fold(f64::INFINITY, f64::min)
                        .sqrt();
                    assert!(nearest <= FLATNESS, "{size} at {t}: {nearest}");
                }
            }
        }
    }

    /// **A form and a comparison say what they took** (FT-35.3), so that a
    /// search over many can be bounded: a form a step for each segment and
    /// each edge and for each edge near a band or a line of its cells, a
    /// comparison a step for each edge a point is measured against and none
    /// where the sketches tell the two apart; and an outline past the bounds,
    /// which has no form, what was read of it.
    #[test]
    fn the_steps_a_form_and_a_comparison_take_are_counted() {
        let (form, steps) = GlyphForm::of_counted(&stem(60.0, 90.0, 730.0), 1000.0);
        let form = form.expect("it draws");
        // Five segments and four edges; the two sides near every band and
        // every line of the cells.
        let least = 5 + 4 + 2 * BANDS + 2 * 3 * GRID;
        assert!(steps >= least as u64 && steps < 2 * least as u64, "{steps}");
        let taller = GlyphForm::of(&stem(25.0, 90.0, 733.0), 1000.0).expect("it draws");
        let (apart, steps) = form.distance_counted(&taller);
        assert_eq!(apart, form.distance(&taller));
        // Each way, a point for each hundredth of an em of the two sides.
        assert!(apart.is_some() && steps > 2 * 2 * 73, "{steps} steps");
        let far = GlyphForm::of(&stem(0.0, 300.0, 500.0), 1000.0).expect("it draws");
        assert_eq!(form.distance_counted(&far), (None, 0));
        let points: Vec<(f64, f64)> = (0..2 * MAX_EDGES)
            .map(|n| (n as f64 / 8.0, if n % 2 == 0 { 0.0 } else { 5.0 }))
            .collect();
        let segments = polygon(&points);
        let read = (segments.len() + MAX_EDGES) as u64;
        let past = GlyphForm::of_counted(&Outline { segments }, 1000.0);
        assert!(matches!(past, (None, steps) if steps == read));
    }

    /// **What a comparison costs is bounded** (FT-35.2): an outline of the
    /// most edges a form may have has one, and an outline of one more, of a
    /// curve that flattens to more, or so large that it would be measured at
    /// more than twice as many points has none.
    #[test]
    fn an_outline_past_the_bounds_has_no_form() {
        let teeth = |count: usize| {
            let points: Vec<(f64, f64)> = (0..count)
                .map(|n| (n as f64 / 8.0, if n % 2 == 0 { 0.0 } else { 5.0 }))
                .collect();
            let segments = polygon(&points);
            GlyphForm::of(&Outline { segments }, 1000.0).is_some()
        };
        assert!(teeth(MAX_EDGES));
        assert!(!teeth(MAX_EDGES + 1));
        let curve = |size: f64| {
            let segments = vec![
                Segment::MoveTo { x: 0.0, y: 0.0 },
                Segment::QuadTo {
                    cx: size,
                    cy: 0.0,
                    x: size,
                    y: size,
                },
                Segment::Close,
            ];
            GlyphForm::of(&Outline { segments }, 1000.0).is_some()
        };
        assert!(curve(3_000.0));
        assert!(!curve(1e12) && !curve(1e300));
        let tall = |height: f64| GlyphForm::of(&stem(0.0, 90.0, height), 1000.0).is_some();
        assert!(tall(10_000.0));
        assert!(!tall(100_000.0));
    }
}
