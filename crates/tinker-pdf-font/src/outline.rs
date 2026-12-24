//! Glyph outlines.
//!
//! The shape a glyph describes, in font units, as moves, lines and curves. A
//! consumer scales by `units_per_em` and draws; nothing here knows about
//! pixels.

/// One instruction of a glyph's contour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    /// Begin a contour.
    MoveTo {
        /// Destination.
        x: f64,
        /// Destination.
        y: f64,
    },
    /// A straight line.
    LineTo {
        /// Destination.
        x: f64,
        /// Destination.
        y: f64,
    },
    /// A quadratic Bézier, as TrueType describes curves.
    QuadTo {
        /// Control point.
        cx: f64,
        /// Control point.
        cy: f64,
        /// Destination.
        x: f64,
        /// Destination.
        y: f64,
    },
    /// A cubic Bézier, as CFF and Type 1 describe curves.
    CurveTo {
        /// First control point.
        c1x: f64,
        /// First control point.
        c1y: f64,
        /// Second control point.
        c2x: f64,
        /// Second control point.
        c2y: f64,
        /// Destination.
        x: f64,
        /// Destination.
        y: f64,
    },
    /// Close the current contour.
    Close,
}

/// Whether every point of `contour` is the one it begins at.
fn is_a_point(contour: &[Segment]) -> bool {
    let Some((&Segment::MoveTo { x, y }, rest)) = contour.split_first() else {
        return false;
    };
    let is_there = |at: [f64; 2]| at == [x, y];
    rest.iter().all(|segment| match *segment {
        Segment::MoveTo { x, y } | Segment::LineTo { x, y } => is_there([x, y]),
        Segment::QuadTo { cx, cy, x, y } => is_there([cx, cy]) && is_there([x, y]),
        Segment::CurveTo {
            c1x,
            c1y,
            c2x,
            c2y,
            x,
            y,
        } => is_there([c1x, c1y]) && is_there([c2x, c2y]) && is_there([x, y]),
        Segment::Close => true,
    })
}

/// A glyph's shape.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outline {
    /// The segments, in order.
    pub segments: Vec<Segment>,
}

impl Outline {
    /// Whether the outline draws nothing — a space, or a missing glyph.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// The segments of the contours that draw something, in order: a contour
    /// whose points are all one place is left out. A TrueType glyph places its
    /// components by such points, and a charstring leaves one where it moves
    /// twice. They are no part of the shape, where a path closed at the point it
    /// begins at is a dot to a pen with round ends.
    pub fn drawn(&self) -> impl Iterator<Item = Segment> + '_ {
        self.segments
            .chunk_by(|_, next| !matches!(next, Segment::MoveTo { .. }))
            .filter(|contour| !is_a_point(contour))
            .flatten()
            .copied()
    }

    /// Appends a segment, bounded so a hostile font cannot exhaust memory.
    pub fn push(&mut self, segment: Segment) {
        if self.segments.len() < MAX_SEGMENTS {
            self.segments.push(segment);
        }
    }

    /// The bounding box in font units, as `(x0, y0, x1, y1)`.
    #[must_use]
    pub fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let mut bounds: Option<(f64, f64, f64, f64)> = None;
        let mut add = |x: f64, y: f64| {
            if !x.is_finite() || !y.is_finite() {
                return;
            }
            bounds = Some(match bounds {
                None => (x, y, x, y),
                Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
            });
        };
        for segment in &self.segments {
            match *segment {
                Segment::MoveTo { x, y } | Segment::LineTo { x, y } => add(x, y),
                Segment::QuadTo { cx, cy, x, y } => {
                    add(cx, cy);
                    add(x, y);
                }
                Segment::CurveTo {
                    c1x,
                    c1y,
                    c2x,
                    c2y,
                    x,
                    y,
                } => {
                    add(c1x, c1y);
                    add(c2x, c2y);
                    add(x, y);
                }
                Segment::Close => {}
            }
        }
        bounds
    }
}

impl Outline {
    /// The outline emboldened by `amount` on each side, horizontally:
    /// metric-matched substitution's weight emulation
    /// (`docs/design/metric-substitution.md`, "The offset").
    ///
    /// The construction of stem darkening's offset (`docs/design/hinting.md`,
    /// *The offset*) with the vertical amount zero. Every point of each
    /// contour, on and off the curve alike, moves by `amount × m.x`, `m` the
    /// miter vector `(n_in + n_out) / (1 + n_in · n_out)` of its two edges'
    /// outward normals in the contour's control polygon, held at
    /// [`EMBOLDEN_MITER_LIMIT`] times the amount at a spike and kept at a
    /// turn straight back; so a straight vertical edge moves by exactly
    /// `amount` and nothing moves vertically. Outward is the side that grows
    /// the outline's total signed area: a contour wound with the total grows
    /// and one wound against it — a counter — shrinks by the same amount,
    /// whichever winding the glyph uses. Each contour is offset on its own,
    /// so contours that overlap are unioned by the non-zero fill as each
    /// grows.
    ///
    /// **A contour that would turn inside out keeps its points**: one whose
    /// signed area after the offset has not the sign it had before, or is
    /// not finite — a counter narrower than twice the amount — is left as it
    /// was rather than inverted, and so is a contour of no area. A point's
    /// edges run to the nearest points of its contour that differ from it,
    /// so a zero-length edge keeps its point with its neighbours'. An amount
    /// that is not finite or is zero, and an outline whose total area is zero
    /// or not finite, give the outline back as it came. A contour the outline
    /// leaves open is offset as the closed contour a fill makes of it.
    ///
    /// Only `sqrt`, which IEEE 754 rounds correctly, and the four operations
    /// are used, so the outline is the same bits on every target (ruling 4).
    #[must_use]
    pub fn embolden(&self, amount: f64) -> Outline {
        if !amount.is_finite() || amount == 0.0 {
            return self.clone();
        }
        let contours = Contour::all(self);
        let total: f64 = contours.iter().map(|c| twice_area(&c.points)).sum();
        if !total.is_finite() || total == 0.0 {
            return self.clone();
        }
        let hand = if total > 0.0 { 1.0 } else { -1.0 };
        let mut out = Outline::default();
        for contour in &contours {
            let before = twice_area(&contour.points);
            let moved = contour.moved(hand, amount);
            let after = twice_area(&moved);
            let keeps = before == 0.0
                || !after.is_finite()
                || after == 0.0
                || (after > 0.0) != (before > 0.0);
            contour.write(&mut out, if keeps { &contour.points } else { &moved });
        }
        out
    }
}

/// The longest a point's move may be, in units of
/// [`Outline::embolden`]'s amount: past it the miter is held at this length
/// along the bisector, so a spike — a turn sharper than about 151° — grows by
/// four times the amount and no more.
pub const EMBOLDEN_MITER_LIMIT: f64 = 4.0;

/// Which segment a run of a contour's points came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drawn {
    Line,
    Quad,
    Cubic,
}

/// One contour of an outline as [`Outline::embolden`] reads it: its start,
/// then each drawing segment's points in order, and whether a `Close` ended
/// it.
#[derive(Debug, Default)]
struct Contour {
    points: Vec<(f64, f64)>,
    drawn: Vec<Drawn>,
    closed: bool,
}

impl Contour {
    /// The outline's contours: each begun at a `MoveTo`, or, after a `Close`
    /// or at the outline's start, at the point the pen stands on.
    fn all(outline: &Outline) -> Vec<Contour> {
        let mut out = Vec::new();
        let mut current: Option<Contour> = None;
        let mut start = (0.0, 0.0);
        let mut cursor = start;
        let open = |current: &mut Option<Contour>, cursor: (f64, f64)| {
            current.get_or_insert_with(|| Contour {
                points: vec![cursor],
                ..Contour::default()
            });
        };
        for segment in &outline.segments {
            match *segment {
                Segment::MoveTo { x, y } => {
                    out.extend(current.take());
                    current = Some(Contour {
                        points: vec![(x, y)],
                        ..Contour::default()
                    });
                    start = (x, y);
                    cursor = start;
                }
                Segment::LineTo { x, y } => {
                    open(&mut current, cursor);
                    if let Some(contour) = current.as_mut() {
                        contour.points.push((x, y));
                        contour.drawn.push(Drawn::Line);
                    }
                    cursor = (x, y);
                }
                Segment::QuadTo { cx, cy, x, y } => {
                    open(&mut current, cursor);
                    if let Some(contour) = current.as_mut() {
                        contour.points.extend([(cx, cy), (x, y)]);
                        contour.drawn.push(Drawn::Quad);
                    }
                    cursor = (x, y);
                }
                Segment::CurveTo {
                    c1x,
                    c1y,
                    c2x,
                    c2y,
                    x,
                    y,
                } => {
                    open(&mut current, cursor);
                    if let Some(contour) = current.as_mut() {
                        contour.points.extend([(c1x, c1y), (c2x, c2y), (x, y)]);
                        contour.drawn.push(Drawn::Cubic);
                    }
                    cursor = (x, y);
                }
                Segment::Close => {
                    if let Some(mut contour) = current.take() {
                        contour.closed = true;
                        out.push(contour);
                    }
                    cursor = start;
                }
            }
        }
        out.extend(current);
        out
    }

    /// Writes the contour into `out` at `points` — its own or its moved
    /// ones, one for each of its own: a `MoveTo` at the first, its segments,
    /// and its `Close` if it had one.
    fn write(&self, out: &mut Outline, points: &[(f64, f64)]) {
        let mut at = points.iter().copied();
        let Some((x, y)) = at.next() else {
            return;
        };
        out.push(Segment::MoveTo { x, y });
        for drawn in &self.drawn {
            match drawn {
                Drawn::Line => {
                    if let Some((x, y)) = at.next() {
                        out.push(Segment::LineTo { x, y });
                    }
                }
                Drawn::Quad => {
                    if let (Some((cx, cy)), Some((x, y))) = (at.next(), at.next()) {
                        out.push(Segment::QuadTo { cx, cy, x, y });
                    }
                }
                Drawn::Cubic => {
                    if let (Some((c1x, c1y)), Some((c2x, c2y)), Some((x, y))) =
                        (at.next(), at.next(), at.next())
                    {
                        out.push(Segment::CurveTo {
                            c1x,
                            c1y,
                            c2x,
                            c2y,
                            x,
                            y,
                        });
                    }
                }
            }
        }
        if self.closed {
            out.push(Segment::Close);
        }
    }

    /// Every point of the contour, moved horizontally by `amount` along its
    /// miter. Consecutive equal points — around the contour, the last beside
    /// the first — are one run and one vertex: each run's neighbours are the
    /// runs either side, read once around, so the work is linear however
    /// many points repeat.
    fn moved(&self, hand: f64, amount: f64) -> Vec<(f64, f64)> {
        let points = &self.points;
        let n = points.len();
        let mut out = points.clone();
        let differs = |i: usize| match (points.get(i), points.get((i + n - 1) % n)) {
            (Some(here), Some(before)) => here != before,
            _ => false,
        };
        // A contour with no such point is a single point, however often it
        // is written, and keeps it.
        let Some(begin) = (0..n).find(|&i| differs(i)) else {
            return out;
        };
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for step in 0..n {
            let i = (begin + step) % n;
            match runs.last_mut() {
                Some((_, len)) if !differs(i) => *len += 1,
                _ => runs.push((i, 1)),
            }
        }
        let count = runs.len();
        let vertex = |r: usize| {
            runs.get(r % count)
                .and_then(|(first, _)| points.get(*first))
                .copied()
        };
        for (r, &(first, len)) in runs.iter().enumerate() {
            let (Some(previous), Some(here), Some(next)) =
                (vertex(r + count - 1), vertex(r), vertex(r + 1))
            else {
                continue;
            };
            let Some(step) = miter(previous, here, next, hand) else {
                continue;
            };
            let to = (here.0 + amount * step, here.1);
            if !to.0.is_finite() {
                continue;
            }
            for k in 0..len {
                if let Some(point) = out.get_mut((first + k) % n) {
                    *point = to;
                }
            }
        }
        out
    }
}

/// Twice the signed area of a closed control polygon, taken about its first
/// point so that a contour far from the origin keeps its precision.
fn twice_area(points: &[(f64, f64)]) -> f64 {
    let Some(&first) = points.first() else {
        return 0.0;
    };
    let ahead = points.iter().cycle().skip(1);
    points
        .iter()
        .zip(ahead)
        .map(|(a, b)| (a.0 - first.0) * (b.1 - first.1) - (b.0 - first.0) * (a.1 - first.1))
        .sum()
}

/// The unit vector along `(x, y)`, or `None` for a zero or non-finite one.
/// Scaled by its larger component before the root, so no square overflows.
fn unit(x: f64, y: f64) -> Option<(f64, f64)> {
    let largest = x.abs().max(y.abs());
    if largest == 0.0 || !largest.is_finite() {
        return None;
    }
    let (sx, sy) = (x / largest, y / largest);
    let length = (sx * sx + sy * sy).sqrt();
    Some((sx / length, sy / length))
}

/// The horizontal move, per unit of offset, of the vertex `here` between the
/// edges from `previous` and to `next`: the `x` of the miter vector of their
/// outward normals, held at [`EMBOLDEN_MITER_LIMIT`] along the bisector.
/// `None` keeps the vertex: an edge with no direction, or a turn straight
/// back.
fn miter(previous: (f64, f64), here: (f64, f64), next: (f64, f64), hand: f64) -> Option<f64> {
    let incoming = unit(here.0 - previous.0, here.1 - previous.1)?;
    let outgoing = unit(next.0 - here.0, next.1 - here.1)?;
    // The normal on the right of each edge's direction, for an outline of
    // positive total area; on the left for one of negative.
    let n_in = (hand * incoming.1, -hand * incoming.0);
    let n_out = (hand * outgoing.1, -hand * outgoing.0);
    let sum = (n_in.0 + n_out.0, n_in.1 + n_out.1);
    let length = (sum.0 * sum.0 + sum.1 * sum.1).sqrt();
    if length <= 1e-9 {
        return None;
    }
    let cosine = 1.0 + (n_in.0 * n_out.0 + n_in.1 * n_out.1);
    // `|m|` is `sqrt(2 / cosine)`, which reaches the limit at `2 / limit²`.
    if cosine < 2.0 / (EMBOLDEN_MITER_LIMIT * EMBOLDEN_MITER_LIMIT) {
        return Some(sum.0 * (EMBOLDEN_MITER_LIMIT / length));
    }
    Some(sum.0 / cosine)
}

/// A glyph may not describe more segments than this.
const MAX_SEGMENTS: usize = 1 << 16;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_include_control_points() {
        let mut outline = Outline::default();
        outline.push(Segment::MoveTo { x: 0.0, y: 0.0 });
        outline.push(Segment::QuadTo {
            cx: 50.0,
            cy: 100.0,
            x: 100.0,
            y: 0.0,
        });
        assert_eq!(outline.bounds(), Some((0.0, 0.0, 100.0, 100.0)));
    }

    /// **What a glyph draws is its contours that are not one point**: a point
    /// as each of the outlines' readers leaves one — a line to itself, a curve
    /// that goes nowhere, a move closed at once and a move alone — is left out,
    /// and the contours beside it are as they were.
    #[test]
    fn what_a_glyph_draws_has_no_contour_of_one_point() {
        let (x, y) = (300.0, -40.0);
        let points = [
            vec![
                Segment::MoveTo { x, y },
                Segment::LineTo { x, y },
                Segment::Close,
            ],
            vec![
                Segment::MoveTo { x, y },
                Segment::QuadTo { cx: x, cy: y, x, y },
                Segment::Close,
            ],
            vec![Segment::MoveTo { x, y }, Segment::Close],
            vec![Segment::MoveTo { x, y }],
        ];
        let mut whole = Outline::default();
        polygon(&mut whole, &[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)]);
        polygon(&mut whole, &[(x, y), (x, y), (x + 1.0, y)]);
        for point in &points {
            let alone = Outline {
                segments: point.clone(),
            };
            assert_eq!(alone.drawn().next(), None, "{point:?}");
            let (first, second) = whole.segments.split_at(4);
            let beside = Outline {
                segments: [point, first, point, second, point].concat(),
            };
            let drawn: Vec<Segment> = beside.drawn().collect();
            assert_eq!(drawn, whole.segments, "{point:?}");
        }
    }

    #[test]
    fn an_empty_outline_has_no_bounds() {
        assert!(Outline::default().is_empty());
        assert_eq!(Outline::default().bounds(), None);
    }

    /// A closed polygon through `points`, in order.
    fn polygon(outline: &mut Outline, points: &[(f64, f64)]) {
        let Some((&(x, y), rest)) = points.split_first() else {
            return;
        };
        outline.push(Segment::MoveTo { x, y });
        for &(x, y) in rest {
            outline.push(Segment::LineTo { x, y });
        }
        outline.push(Segment::Close);
    }

    /// A box from `x0` to `x1` and `y0` to `y1`, counterclockwise or not.
    fn rect(x0: f64, y0: f64, x1: f64, y1: f64, counterclockwise: bool) -> Vec<(f64, f64)> {
        if counterclockwise {
            vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
        } else {
            vec![(x0, y0), (x0, y1), (x1, y1), (x1, y0)]
        }
    }

    /// Every point of an outline, in order.
    fn points(outline: &Outline) -> Vec<(f64, f64)> {
        outline
            .segments
            .iter()
            .flat_map(|segment| match *segment {
                Segment::MoveTo { x, y } | Segment::LineTo { x, y } => vec![(x, y)],
                Segment::QuadTo { cx, cy, x, y } => vec![(cx, cy), (x, y)],
                Segment::CurveTo {
                    c1x,
                    c1y,
                    c2x,
                    c2y,
                    x,
                    y,
                } => vec![(c1x, c1y), (c2x, c2y), (x, y)],
                Segment::Close => Vec::new(),
            })
            .collect()
    }

    /// FT-14.4: a stem is wider by twice the offset, its edges each moved
    /// out by exactly the amount and nothing moved vertically, whichever way
    /// it is wound; a counter in a ring of either winding narrows by the same
    /// amount as the ring's outside widens.
    #[test]
    fn an_emboldened_stem_is_wider_by_the_offset() {
        let h = 0.0125;
        for counterclockwise in [true, false] {
            let mut stem = Outline::default();
            polygon(&mut stem, &rect(0.1, 0.0, 0.18, 0.7, counterclockwise));
            let bold = stem.embolden(h);
            assert_eq!(bold.segments.len(), stem.segments.len());
            let moved = points(&bold);
            for ((x, y), (bx, by)) in points(&stem).iter().zip(&moved) {
                let out = if *x < 0.14 { x - h } else { x + h };
                assert_eq!((*bx, *by), (out, *y), "{counterclockwise}: ({x}, {y})");
            }
            let xs: Vec<f64> = moved.iter().map(|p| p.0).collect();
            let width = xs.iter().copied().fold(f64::MIN, f64::max)
                - xs.iter().copied().fold(f64::MAX, f64::min);
            assert!((width - (0.08 + 2.0 * h)).abs() < 1e-15, "{width}");

            // A ring: the outside one way round, the counter the other.
            let mut ring = Outline::default();
            polygon(&mut ring, &rect(0.0, 0.0, 0.5, 0.7, counterclockwise));
            polygon(&mut ring, &rect(0.1, 0.1, 0.4, 0.6, !counterclockwise));
            let bold = ring.embolden(h);
            let moved = points(&bold);
            let (outside, counter) = moved.split_at(4);
            let span = |points: &[(f64, f64)]| {
                let xs: Vec<f64> = points.iter().map(|p| p.0).collect();
                (
                    xs.iter().copied().fold(f64::MAX, f64::min),
                    xs.iter().copied().fold(f64::MIN, f64::max),
                )
            };
            assert_eq!(
                span(outside),
                (-h, 0.5 + h),
                "{counterclockwise}: the outside grows"
            );
            assert_eq!(
                span(counter),
                (0.1 + h, 0.4 - h),
                "{counterclockwise}: the counter shrinks"
            );
            assert!(moved.iter().zip(points(&ring)).all(|(a, b)| a.1 == b.1));
        }
    }

    /// A counter narrower than twice the amount would turn inside out, and
    /// keeps its points, as a contour of no area does; an amount of zero or
    /// one that is not finite, and an outline of no area, change nothing;
    /// curves' control points move with their contour.
    #[test]
    fn a_contour_that_would_turn_inside_out_keeps_its_points() {
        let h = 0.03;
        let mut ring = Outline::default();
        polygon(&mut ring, &rect(0.0, 0.0, 0.5, 0.7, true));
        polygon(&mut ring, &rect(0.24, 0.1, 0.28, 0.6, false));
        let bold = ring.embolden(h);
        let moved = points(&bold);
        assert_eq!(
            &moved[4..],
            &points(&ring)[4..],
            "the narrow counter keeps its points"
        );
        assert_eq!(moved[0], (-h, 0.0), "while the outside grows");

        let mut flat = Outline::default();
        polygon(&mut flat, &[(0.0, 0.0), (0.5, 0.0), (0.2, 0.0)]);
        assert_eq!(points(&flat.embolden(h)), points(&flat), "no area");
        for amount in [0.0, f64::NAN, f64::INFINITY] {
            assert_eq!(points(&ring.embolden(amount)), points(&ring));
        }

        let mut bowl = Outline::default();
        bowl.push(Segment::MoveTo { x: 0.0, y: 0.0 });
        bowl.push(Segment::LineTo { x: 0.4, y: 0.0 });
        bowl.push(Segment::CurveTo {
            c1x: 0.6,
            c1y: 0.2,
            c2x: 0.6,
            c2y: 0.5,
            x: 0.4,
            y: 0.7,
        });
        bowl.push(Segment::QuadTo {
            cx: 0.0,
            cy: 0.7,
            x: 0.0,
            y: 0.0,
        });
        bowl.push(Segment::Close);
        let bold = bowl.embolden(h);
        let (before, after) = (points(&bowl), points(&bold));
        assert_eq!(before.len(), after.len());
        assert!(
            after.iter().zip(&before).all(|(a, b)| a.1 == b.1),
            "nothing moves vertically"
        );
        assert!(
            after[2].0 > before[2].0,
            "the curve's control point moves out"
        );
        assert!(after[6].0 < before[6].0, "and the quadratic's");
    }

    #[test]
    fn segments_are_bounded() {
        let mut outline = Outline::default();
        for _ in 0..(MAX_SEGMENTS + 1000) {
            outline.push(Segment::LineTo { x: 1.0, y: 1.0 });
        }
        assert_eq!(outline.segments.len(), MAX_SEGMENTS);
    }
}
