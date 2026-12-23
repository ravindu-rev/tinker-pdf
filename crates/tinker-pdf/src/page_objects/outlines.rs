//! Whether a box stands inside of an outline, whichever shape that has: it may be of several
//! parts, go round the box more than once and cross itself (8.5.3.3).

use std::cell::Cell;

use tinker_pdf_content::PathSegment;

use super::stretch::length;

/// How often a curve is halved for it to be as good as straight, and a part of a box for no
/// two lines to cross in it: what is of any size is as small then as nobody sees.
const HALVED: usize = 40;

/// A place: how far along, and how far across.
pub(super) type Point = (f64, f64);

/// A box: from where to where along, and across.
#[derive(Clone, Copy, Debug)]
pub(super) struct Strip {
    pub(super) along: (f64, f64),
    pub(super) across: (f64, f64),
}

impl Strip {
    /// The least one that has all of `points`.
    pub(super) fn around(points: impl Iterator<Item = Point>) -> Strip {
        let none = (f64::INFINITY, f64::NEG_INFINITY);
        let with = |(from, to): (f64, f64), at: f64| (from.min(at), to.max(at));
        let none = Strip {
            along: none,
            across: none,
        };
        points.fold(none, |all, point| Strip {
            along: with(all.along, point.0),
            across: with(all.across, point.1),
        })
    }

    /// The least that has both.
    pub(super) fn with(self, other: Strip) -> Strip {
        Strip::around(self.corners().into_iter().chain(other.corners()))
    }

    /// The same without the outermost `give` of it on each side, or as much as there is.
    pub(super) fn less(self, give: f64) -> Strip {
        let less = |(from, to): (f64, f64)| {
            let give = give.min((to - from) / 2.0);
            (from + give, to - give)
        };
        Strip {
            along: less(self.along),
            across: less(self.across),
        }
    }

    pub(super) fn corners(&self) -> [Point; 4] {
        let ((x0, x1), (y0, y1)) = (self.along, self.across);
        [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
    }

    /// Whether it is all inside `other`.
    pub(super) fn is_in(&self, other: &Strip) -> bool {
        let is_in = |own: (f64, f64), other: (f64, f64)| own.0 >= other.0 && own.1 <= other.1;
        is_in(self.along, other.along) && is_in(self.across, other.across)
    }

    /// Whether it has nothing in common with `other` but an edge.
    fn is_apart(&self, other: &Strip) -> bool {
        let is_apart = |own: (f64, f64), other: (f64, f64)| other.1 <= own.0 || other.0 >= own.1;
        is_apart(self.along, other.along) || is_apart(self.across, other.across)
    }
}

/// How often something may be looked at still.
#[derive(Debug)]
pub(super) struct Looks(Cell<usize>);

impl Looks {
    pub(super) fn new(left: usize) -> Looks {
        Looks(Cell::new(left))
    }

    /// Takes one; false where none is left.
    pub(super) fn take(&self) -> bool {
        let left = self.0.get().checked_sub(1);
        self.0.set(left.unwrap_or_default());
        left.is_some()
    }
}

/// How an outline is held against a box.
pub(super) struct Held<'l> {
    /// Where a point of the outline is along the box and across it.
    pub(super) place: &'l dyn Fn(Point) -> Point,
    pub(super) looks: &'l Looks,
    /// How wide, and how high, something may be and not be seen.
    pub(super) give: f64,
}

impl Held<'_> {
    /// Whether all of `strip` that is to be seen is inside what `segments` outline by the
    /// rule they have; not where that takes more looks than there are.
    pub(super) fn is_inside(
        &self,
        segments: &[PathSegment],
        even_odd: bool,
        strip: &Strip,
    ) -> bool {
        let strip = strip.less(self.give);
        let Some(lines) = self.lines(segments, &strip) else {
            return false;
        };
        // Between one of these and the next each line goes all the way, or not at all.
        let (under, over) = strip.across;
        let ends = lines.iter().flat_map(|(from, to)| [from.1, to.1]);
        let mut heights: Vec<f64> = ends.filter(|at| *at > under && *at < over).collect();
        heights.extend([under, over]);
        crate::sort::by(&mut heights, f64::total_cmp);
        heights.dedup();
        let is_in = |round: i64| match even_odd {
            true => round % 2 != 0,
            false => round != 0,
        };
        let mut bare = 0.0;
        heights.windows(2).all(|part| {
            if let [under, over] = part {
                bare += self.bare(&lines, &is_in, strip.along, (*under, *over), HALVED);
            }
            bare <= self.give
        })
    }

    /// The straight lines that go round what is in `strip` as `segments` do, but those that
    /// are all above it, all below it, or all on the right. `None` where no look is left.
    fn lines(&self, segments: &[PathSegment], strip: &Strip) -> Option<Vec<(Point, Point)>> {
        let mut out = Vec::new();
        let (mut begun, mut at): (Point, Point) = Default::default();
        for segment in segments.iter().map(Some).chain([None]) {
            at = match segment {
                Some(PathSegment::LineTo { x, y }) => {
                    let to = (self.place)((*x, *y));
                    self.line((at, to), strip, &mut out)?;
                    to
                }
                Some(PathSegment::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x3,
                    y3,
                }) => {
                    let points = [(*x1, *y1), (*x2, *y2), (*x3, *y3)];
                    let [a, b, to] = points.map(self.place);
                    self.curve([at, a, b, to], strip, HALVED, &mut out)?;
                    to
                }
                // Where another part begins the one before it ends where it began.
                Some(PathSegment::MoveTo { x, y }) => {
                    self.line((at, begun), strip, &mut out)?;
                    begun = (self.place)((*x, *y));
                    begun
                }
                Some(PathSegment::Close) | None => {
                    self.line((at, begun), strip, &mut out)?;
                    begun
                }
            };
        }
        Some(out)
    }

    fn line(
        &self,
        (from, to): (Point, Point),
        strip: &Strip,
        out: &mut Vec<(Point, Point)>,
    ) -> Option<()> {
        let is_right = from.0.min(to.0) >= strip.along.1;
        let is_above = from.1.min(to.1) >= strip.across.1;
        let is_below = from.1.max(to.1) <= strip.across.0;
        if !is_right && !is_above && !is_below {
            out.push((from, to));
        }
        self.looks.take().then_some(())
    }

    /// The lines of the curve with `points`, which is halved up to `halved` times.
    fn curve(
        &self,
        points: [Point; 4],
        strip: &Strip,
        halved: usize,
        out: &mut Vec<(Point, Point)>,
    ) -> Option<()> {
        let [from, a, b, to] = points;
        // The straight line goes round the strip as it does where all it stands between is
        // beside that, and is nowhere further from it than three quarters of its bend.
        let bend = |a: Point, b: Point, c: Point| {
            length((a.0 - 2.0 * b.0 + c.0, a.1 - 2.0 * b.1 + c.1)) * 0.75
        };
        let bend = bend(from, a, b).max(bend(a, b, to));
        if bend <= self.give || strip.is_apart(&Strip::around(points.into_iter())) {
            return self.line((from, to), strip, out);
        }
        let halved = halved.checked_sub(1).filter(|_| self.looks.take())?;
        let half = |a: Point, b: Point| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let (first, middle, last) = (half(from, a), half(a, b), half(b, to));
        let (before, after) = (half(first, middle), half(middle, last));
        let at = half(before, after);
        self.curve([from, first, before, at], strip, halved, out)?;
        self.curve([at, after, last, to], strip, halved, out)
    }

    /// In how much of the height from `under` to `over` something between `along` is outside
    /// of what `lines` go round, each of which goes all the way through that height or is not
    /// in it: `is_in` has whether what they go round so often is inside.
    fn bare(
        &self,
        lines: &[(Point, Point)],
        is_in: &dyn Fn(i64) -> bool,
        along: (f64, f64),
        (under, over): (f64, f64),
        halved: usize,
    ) -> f64 {
        // Where each is at the foot and at the head of it, and which way it goes.
        let mut through: Vec<(f64, f64, i64)> = Vec::new();
        for (from, to) in lines {
            if !self.looks.take() {
                return f64::INFINITY;
            }
            if from.1.min(to.1) <= under && from.1.max(to.1) >= over {
                let on = (to.0 - from.0) / (to.1 - from.1);
                let at = |height: f64| from.0 + on * (height - from.1);
                let goes = if from.1 < to.1 { 1 } else { -1 };
                through.push((at(under), at(over), goes));
            }
        }
        crate::sort::by(&mut through, |a, b| (a.0 + a.1).total_cmp(&(b.0 + b.1)));
        let crosses = |pair: &[(f64, f64, i64)]| match pair {
            [one, next] => (one.0 - next.0).max(one.1 - next.1) > self.give,
            _ => false,
        };
        if through.windows(2).any(crosses) {
            // What two that cross leave bare there goes on above it or below.
            if over - under <= self.give {
                return 0.0;
            }
            let Some(halved) = halved.checked_sub(1) else {
                return f64::INFINITY;
            };
            let middle = (under + over) / 2.0;
            let below = self.bare(lines, is_in, along, (under, middle), halved);
            return below + self.bare(lines, is_in, along, (middle, over), halved);
        }
        let within = |at: f64| at.max(along.0).min(along.1);
        let mut round = 0;
        let mut at = (along.0, along.0);
        let end = (along.1, along.1, 0);
        let is_bare = through.into_iter().chain([end]).any(|(foot, head, goes)| {
            let next = (within(foot), within(head));
            let wide = (next.0 - at.0).max(next.1 - at.1);
            let is_bare = wide > self.give && !is_in(round);
            round += goes;
            at = next;
            is_bare
        });
        if is_bare {
            over - under
        } else {
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The part of an outline that goes through `points`.
    fn part(points: &[Point]) -> Vec<PathSegment> {
        let segments = points.iter().zip(0..).map(|((x, y), at)| match at {
            0 => PathSegment::MoveTo { x: *x, y: *y },
            _ => PathSegment::LineTo { x: *x, y: *y },
        });
        segments.chain([PathSegment::Close]).collect()
    }

    /// The box from `x0`, `y0` to `x1`, `y1`, against the clock where these are in that
    /// order.
    fn boxed(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<PathSegment> {
        part(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
    }

    /// Whether what `segments` outline by each of the two rules, that of a number other than
    /// nothing and that of an odd one, has all of the box from 10 to 90 along and from 40 to
    /// 60 across.
    fn holds(segments: &[PathSegment], give: f64) -> [bool; 2] {
        let strip = Strip {
            along: (10.0, 90.0),
            across: (40.0, 60.0),
        };
        [false, true].map(|even_odd| {
            let held = Held {
                place: &|point| point,
                looks: &Looks::new(1 << 16),
                give,
            };
            held.is_inside(segments, even_odd, &strip)
        })
    }

    /// Two parts side by side are as good as one, and what is between them that nobody sees
    /// is no gap; where two go round the same place it is inside by the one rule and, by the
    /// other, outside.
    #[test]
    fn a_box_may_be_in_several_parts_together() {
        let parts = |parts: &[Vec<PathSegment>]| holds(&parts.concat(), 0.1);
        let left = |to: f64| boxed(0.0, 0.0, to, 100.0);
        let below = |to: f64| boxed(0.0, 0.0, 100.0, to);
        let (right, above) = (
            boxed(50.0, 0.0, 100.0, 100.0),
            boxed(0.0, 50.0, 100.0, 100.0),
        );
        for (one, other) in [(left(50.0), &right), (below(50.0), &above)] {
            assert_eq!(parts(&[one.clone(), other.clone()]), [true, true]);
            assert_eq!(parts(&[one]), [false, false]);
            assert_eq!(parts(std::slice::from_ref(other)), [false, false]);
        }
        for (one, other) in [(left(49.95), &right), (below(49.95), &above)] {
            assert_eq!(parts(&[one, other.clone()]), [true, true]);
        }
        for (one, other) in [(left(49.0), &right), (below(49.0), &above)] {
            assert_eq!(parts(&[one, other.clone()]), [false, false]);
        }
        for (one, other) in [(left(60.0), &right), (below(55.0), &above)] {
            assert_eq!(parts(&[one, other.clone()]), [true, false]);
        }
        let whole = boxed(0.0, 0.0, 100.0, 100.0);
        let inner = boxed(30.0, 45.0, 60.0, 55.0);
        let other_way = boxed(60.0, 45.0, 30.0, 55.0);
        assert_eq!(parts(&[whole.clone(), inner]), [true, false]);
        assert_eq!(parts(&[whole.clone(), other_way]), [false, false]);
        assert_eq!(parts(&[whole, boxed(0.0, 70.0, 100.0, 80.0)]), [true, true]);
        assert_eq!(parts(&[]), [false, false]);
    }

    /// The outline of a curve goes where that does.
    #[test]
    fn a_curve_goes_past_a_box() {
        // Round 50, 50, with the magic number of a quarter of a circle; a corner of the box is
        // 41.23 from there.
        let round = |r: f64| {
            let (x, y, k) = (50.0, 50.0, 0.552_284_75 * r);
            let quarters = [
                [(x + r, y + k), (x + k, y + r), (x, y + r)],
                [(x - k, y + r), (x - r, y + k), (x - r, y)],
                [(x - r, y - k), (x - k, y - r), (x, y - r)],
                [(x + k, y - r), (x + r, y - k), (x + r, y)],
            ];
            let curves = quarters.map(|[a, b, to]| PathSegment::CurveTo {
                x1: a.0,
                y1: a.1,
                x2: b.0,
                y2: b.1,
                x3: to.0,
                y3: to.1,
            });
            let mut out = vec![PathSegment::MoveTo { x: x + r, y }];
            out.extend(curves);
            out
        };
        assert_eq!(holds(&round(41.5), 0.1), [true, true]);
        assert_eq!(holds(&round(40.9), 0.1), [false, false]);
        assert_eq!(holds(&round(1e7), 0.1), [true, true]);
    }

    /// What has no numbers, or too large ones, comes to an end, and so does what is looked at
    /// too often.
    #[test]
    fn an_outline_of_any_numbers_comes_to_an_end() {
        let odd = [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::MAX,
            -1e300,
            0.0,
            50.0,
        ];
        for x in odd {
            for y in odd {
                let line = part(&[(x, y), (100.0, 0.0), (y, 100.0), (50.0, x)]);
                holds(&line, 0.1);
                let curve = PathSegment::CurveTo {
                    x1: x,
                    y1: y,
                    x2: y,
                    y2: 50.0,
                    x3: 70.0,
                    y3: x,
                };
                holds(&[line, vec![curve]].concat(), 0.1);
            }
        }
        let teeth = (0..3000).map(|at| (f64::from(at % 2) * 100.0, 40.0 + f64::from(at) / 150.0));
        assert_eq!(
            holds(&part(&teeth.collect::<Vec<Point>>()), 0.1),
            [false; 2]
        );
    }

    /// Any outline of straight lines has just what is on the side of them that the rule says,
    /// by the exact measure: between any two heights at which one of them ends, or crosses
    /// another or a side of the box, and any two lines at the middle of that, all is inside or
    /// nothing is.
    #[test]
    fn any_outline_has_what_is_inside_of_it() {
        let mut chance = 7u64;
        let mut below = |end: u64| {
            chance = chance
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (chance >> 33) % end
        };
        let mut seen = [0usize; 2];
        for case in 0..3000 {
            // One to three parts of three to six corners, each of which has the box in it often.
            let mut segments = Vec::new();
            let mut lines: Vec<(Point, Point)> = Vec::new();
            for _ in 0..=below(3) {
                let count = 3 + below(4);
                let corners = (0..count).map(|_| {
                    let far = |at: u64| at as f64 * 10.0 - 200.0;
                    (far(below(50)), far(below(50)))
                });
                let corners: Vec<Point> = corners.collect();
                let next = corners.iter().cycle().skip(1);
                lines.extend(corners.iter().copied().zip(next.copied()));
                segments.extend(part(&corners));
            }
            let cross = |(a, b): (Point, Point), (c, d): (Point, Point)| -> Option<f64> {
                let (u, v) = ((b.0 - a.0, b.1 - a.1), (d.0 - c.0, d.1 - c.1));
                let by = u.0 * v.1 - u.1 * v.0;
                let at = ((c.0 - a.0) * v.1 - (c.1 - a.1) * v.0) / by;
                (by != 0.0 && (0.0..=1.0).contains(&at)).then_some(a.1 + at * u.1)
            };
            let mut heights: Vec<f64> = vec![40.0, 60.0];
            let sides = [10.0, 90.0].map(|x| ((x, 0.0), (x, 100.0)));
            for (at, one) in lines.iter().enumerate() {
                heights.push(one.0 .1);
                let others = lines[..at].iter().chain(&sides);
                heights.extend(others.filter_map(|other| cross(*one, *other)));
            }
            heights.retain(|at| (40.0..=60.0).contains(at));
            heights.sort_by(f64::total_cmp);
            let round = |(x, y): Point| -> i64 {
                let past = lines.iter().filter_map(|(from, to)| {
                    let is_there = (from.1 <= y) != (to.1 <= y);
                    let at = from.0 + (to.0 - from.0) * (y - from.1) / (to.1 - from.1);
                    let goes = if from.1 < to.1 { 1 } else { -1 };
                    (is_there && at < x).then_some(goes)
                });
                past.sum()
            };
            let mut expected = [true, true];
            for pair in heights.windows(2).filter(|pair| pair[1] - pair[0] > 1e-9) {
                let y = (pair[0] + pair[1]) / 2.0;
                let at = lines
                    .iter()
                    .filter(|(from, to)| (from.1 <= y) != (to.1 <= y));
                let at =
                    at.map(|(from, to)| from.0 + (to.0 - from.0) * (y - from.1) / (to.1 - from.1));
                let mut at: Vec<f64> = at.chain([10.0, 90.0]).collect();
                at.retain(|at| (10.0..=90.0).contains(at));
                at.sort_by(f64::total_cmp);
                for pair in at.windows(2).filter(|pair| pair[1] - pair[0] > 1e-9) {
                    let round = round(((pair[0] + pair[1]) / 2.0, y));
                    expected[0] &= round != 0;
                    expected[1] &= round % 2 != 0;
                }
            }
            assert_eq!(holds(&segments, 1e-6), expected, "{case}: {lines:?}");
            seen[0] += usize::from(expected[0]);
            seen[1] += usize::from(!expected[0]);
        }
        assert!(seen[0] > 100 && seen[1] > 100, "{seen:?}");
    }
}
