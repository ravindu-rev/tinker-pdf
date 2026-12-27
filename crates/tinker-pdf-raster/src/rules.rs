//! Filled rectangles brought to a least width.
//!
//! A line is drawn in one of two ways: stroked, with a pen whose width a floor
//! can be put under ([`crate::stroke`]), or filled, as a rectangle as thick as
//! the line is to be. Of the second nothing but the shape says that it is a
//! line. [`widened_rectangles`] gives such a path the width that the first
//! would have had: each side shorter than a least width is brought to it,
//! about the rectangle's own centre.
//!
//! **What is a rectangle.** Four corners whose opposite sides run alike,
//! however the figure is turned — a leaning one is what a rectangle becomes
//! under a map that shears — or the two ends of a line, which a fill closes on
//! itself. One of no height is one too: its boundary is all there is of it. A
//! path that holds anything else is artwork, and is left as it is.
//!
//! **What is painted stays painted.** Two rectangles that touch overlap once
//! they are wider, and under the even-odd rule, or wound against each other,
//! what they share would be a hole that was not there. So the path handed back
//! is to be filled under the non-zero rule, each rectangle wound alike, which
//! paints all that any of them holds. Where that is not what the path itself
//! painted, one rectangle cutting a line or more out of another, it is left as
//! it is; what two thin ones cut out of each other where they cross is under
//! the least width every way, and is painted.
//!
//! Only `sqrt` and the four operations are used, so the path is the same on
//! every target (ruling 4), and it is a function of the path alone, so that a
//! part of a canvas is filled as the whole is (ruling 5).

use crate::geom::{flatten, FillRule, Path, Point, Verb};

/// How far, in least widths, the corners of a rectangle may be from where the
/// others put them, and how far two rectangles may reach into each other and
/// be read as touching: what is lost where a producer writes its numbers in
/// two or three decimals, and less than shows beside a line of that width.
const SLIP: f64 = 1.0 / 8.0;

/// How much longer than the rectangle is high a leaning side may be and still
/// be drawn out along itself; past it, the rectangle is given square ends. A
/// miter is held in the same way ([`crate::geom::OFFSET_MITER_LIMIT`]).
const LEAN: f64 = 4.0;

/// The share of the least width that is no more than a rounding: a rectangle
/// that much too thin is as wide as it was asked to be, and one no higher than
/// that says nothing of the way that its sides lean.
const ROUNDING: f64 = 1.0 / 1_048_576.0;

/// How many pairs of rectangles of one path are looked at for a hole: what a
/// drawing's grid of a thousand lines each way takes four times over. Past it
/// the path is left as it is.
const MAX_PAIRS: u32 = 1 << 22;

/// The rectangles of `path`, each side of one that is shorter than `least`
/// brought to it about the rectangle's centre, and every other rectangle as it
/// is — to be filled under [`FillRule::NonZero`], whatever `rule` the path
/// itself is filled under.
///
/// `None` where there is nothing to do: no side is as short as that, the path
/// holds something other than rectangles, or one of them is a hole in another
/// under `rule`; and where `least` is no finite number above zero.
#[must_use]
pub fn widened_rectangles(path: &Path, rule: FillRule, least: f64) -> Option<Path> {
    let is_straight = |verb: &Verb| !matches!(verb, Verb::QuadTo(..) | Verb::CurveTo(..));
    if !least.is_finite() || least <= 0.0 || !path.verbs().iter().all(is_straight) {
        return None;
    }
    // Straight as it is, the path is flattened to its own corners at any
    // tolerance.
    let mut slabs = Vec::new();
    for corners in flatten(path, 1.0) {
        // A move alone draws nothing under any rule.
        if corners.len() > 1 {
            slabs.push(Slab::of(&corners, SLIP * least)?);
        }
    }
    let narrow = least * (1.0 - ROUNDING);
    if !slabs.iter().any(|slab| slab.is_thin(narrow)) || has_holes(&slabs, rule, least) {
        return None;
    }
    let mut out = Path::new();
    for slab in &slabs {
        let wide = if slab.is_thin(narrow) {
            slab.widened(least)
        } else {
            *slab
        };
        wide.write(&mut out);
    }
    Some(out)
}

/// A rectangle, or the leaning figure that a shearing map makes of one.
#[derive(Clone, Copy, Debug)]
struct Slab {
    /// Its corners, one after another; a line's two ends are each there twice.
    corners: [Point; 4],
    /// The side from the first corner to the second, and the one from the
    /// second to the third, each the mean of itself and the one across from it.
    along: Point,
    across: Point,
}

impl Slab {
    /// The rectangle whose corners these are, one after another, the first
    /// once more at the end or not; or `None` where they are no rectangle's,
    /// by more than `slip`.
    fn of(corners: &[Point], slip: f64) -> Option<Slab> {
        let mut corners = corners;
        loop {
            match *corners {
                // A line, which a fill closes on itself.
                [from, to] => return Some(Slab::between([from, to, to, from])),
                [a, b, c, d] if length(minus(minus(b, a), minus(c, d))) <= slip => {
                    return Some(Slab::between([a, b, c, d]));
                }
                [first, .., last] if corners.len() > 2 && length(minus(last, first)) <= slip => {
                    corners = corners.get(..corners.len() - 1)?;
                }
                _ => return None,
            }
        }
    }

    fn between(corners: [Point; 4]) -> Slab {
        let [a, b, c, d] = corners;
        Slab {
            corners,
            along: middle(minus(b, a), minus(c, d)),
            across: middle(minus(c, b), minus(d, a)),
        }
    }

    /// Its area, with the sign of the way that it is wound.
    fn area(&self) -> f64 {
        self.along.x * self.across.y - self.along.y * self.across.x
    }

    /// Its longer side, and its shorter.
    fn sides(&self) -> (Point, Point) {
        if length(self.along) >= length(self.across) {
            (self.along, self.across)
        } else {
            (self.across, self.along)
        }
    }

    /// Whether two of its sides are nearer each other than `least`, which its
    /// longer ones are before the others. A point is no rectangle and never is.
    fn is_thin(&self, least: f64) -> bool {
        let long = length(self.sides().0);
        long > 0.0 && self.area().abs() / long < least
    }

    /// It with no two sides nearer each other than `least`.
    fn widened(&self, least: f64) -> Slab {
        let (long, short) = self.sides();
        // How near its longer sides are to each other, and its shorter ones.
        let near = self.area().abs() / length(long);
        let far = self.area().abs() / length(short);
        let (along, across) = if near > ROUNDING * least && length(short) <= LEAN * near {
            // Each side drawn out along itself, so that its ends lean as they
            // did.
            (
                scaled(long, (least / far).max(1.0)),
                scaled(short, (least / near).max(1.0)),
            )
        } else {
            // Its ends say nothing of the way they lean, or lean so far that
            // they would be drawn out past it: as long as it is half way up,
            // and square.
            let Some(way) = unit(long) else {
                return *self;
            };
            (
                scaled(way, length(long).max(least)),
                scaled(normal(way), least),
            )
        };
        let [a, b, c, d] = self.corners;
        let centre = middle(middle(a, c), middle(b, d));
        let (along, across) = (scaled(along, 0.5), scaled(across, 0.5));
        Slab::between([
            minus(minus(centre, along), across),
            minus(plus(centre, along), across),
            plus(plus(centre, along), across),
            plus(minus(centre, along), across),
        ])
    }

    /// Adds it to `out`, wound the way that is positive.
    fn write(&self, out: &mut Path) {
        let mut corners = self.corners;
        if self.area() < 0.0 {
            corners.reverse();
        }
        for (at, corner) in corners.iter().enumerate() {
            if at == 0 {
                out.move_to(corner.x, corner.y);
            } else {
                out.line_to(corner.x, corner.y);
            }
        }
        out.close();
    }

    /// The span of it along `axis`, which is one long.
    fn span(&self, axis: Point) -> Span {
        let at = self.corners.map(|corner| dot(corner, axis));
        Span {
            from: at.iter().copied().fold(f64::INFINITY, f64::min),
            to: at.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        }
    }
}

/// Whether under `rule` one of `slabs` cuts something out of another that is
/// `least` or more one way, so that filling them all alike would paint what the
/// path leaves open — or may do so, [`MAX_PAIRS`] having been looked at.
///
/// They are read in the frame of the longest side there is, in which those of
/// one drawing that is turned are all level. One that lies at another angle is
/// read by its box there, so that it is said to cut where it only might.
fn has_holes(slabs: &[Slab], rule: FillRule, least: f64) -> bool {
    let wound = |way: f64| slabs.iter().all(|slab| slab.area() * way >= 0.0);
    if slabs.len() < 2 || rule == FillRule::NonZero && (wound(1.0) || wound(-1.0)) {
        return false;
    }
    let mut longest = Point::new(0.0, 0.0);
    for side in slabs.iter().flat_map(|slab| [slab.along, slab.across]) {
        if length(side) > length(longest) {
            longest = side;
        }
    }
    let Some(way) = unit(longest) else {
        return false;
    };
    let up = normal(way);
    let mut boxes: Vec<(Span, Span, bool)> = slabs
        .iter()
        .map(|slab| (slab.span(way), slab.span(up), slab.area() < 0.0))
        .collect();
    // Two that share something overlap both ways. They are taken in their order
    // along the way they are short in, where the fewest overlap.
    let sum = |of: fn(&(Span, Span, bool)) -> Span| -> f64 {
        boxes.iter().map(|boxed| of(boxed).length()).sum()
    };
    if sum(|boxed| boxed.1) < sum(|boxed| boxed.0) {
        for boxed in &mut boxes {
            std::mem::swap(&mut boxed.0, &mut boxed.1);
        }
    }
    boxes.sort_by(|a, b| a.0.from.total_cmp(&b.0.from));
    let mut pairs = 0u32;
    for (at, one) in boxes.iter().enumerate() {
        let behind = boxes.iter().skip(at + 1);
        for other in behind.take_while(|other| other.0.from < one.0.to) {
            pairs += 1;
            if pairs > MAX_PAIRS {
                return true;
            }
            if rule == FillRule::NonZero && one.2 == other.2 {
                continue;
            }
            let shared = (one.0.shared(&other.0, least), one.1.shared(&other.1, least));
            if let (Some(wide), Some(high)) = shared {
                if wide.max(high) >= least {
                    return true;
                }
            }
        }
    }
    false
}

/// What something reaches along an axis.
#[derive(Clone, Copy, Debug)]
struct Span {
    from: f64,
    to: f64,
}

impl Span {
    fn length(&self) -> f64 {
        self.to - self.from
    }

    /// How long a part of the axis the two share, or `None` where they do no
    /// more than touch: by [`SLIP`], and by less than half of the shorter.
    fn shared(&self, other: &Span, least: f64) -> Option<f64> {
        let shared = self.to.min(other.to) - self.from.max(other.from);
        let slip = (self.length().min(other.length()) / 2.0).min(SLIP * least);
        (shared > slip).then_some(shared)
    }
}

fn plus(a: Point, b: Point) -> Point {
    Point::new(a.x + b.x, a.y + b.y)
}

fn minus(a: Point, b: Point) -> Point {
    Point::new(a.x - b.x, a.y - b.y)
}

fn scaled(p: Point, by: f64) -> Point {
    Point::new(p.x * by, p.y * by)
}

fn middle(a: Point, b: Point) -> Point {
    scaled(plus(a, b), 0.5)
}

fn dot(a: Point, b: Point) -> f64 {
    a.x * b.x + a.y * b.y
}

fn length(p: Point) -> f64 {
    (p.x * p.x + p.y * p.y).sqrt()
}

/// `p` a quarter turn on.
fn normal(p: Point) -> Point {
    Point::new(-p.y, p.x)
}

/// The way a point lies in, one long; `None` for one that lies nowhere.
fn unit(p: Point) -> Option<Point> {
    let length = length(p);
    (length > 0.0 && length.is_finite()).then(|| scaled(p, 1.0 / length))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fill::fill;

    fn of(rects: &[(f64, f64, f64, f64)]) -> Path {
        let mut path = Path::new();
        for &(x, y, w, h) in rects {
            path.rect(x, y, w, h);
        }
        path
    }

    /// The boxes of a path's subpaths, in their order.
    fn boxes(path: &Path) -> Vec<(f64, f64, f64, f64)> {
        flatten(path, 1.0)
            .iter()
            .map(|corners| {
                let xs = || corners.iter().map(|p| p.x);
                let ys = || corners.iter().map(|p| p.y);
                (
                    xs().fold(f64::INFINITY, f64::min),
                    ys().fold(f64::INFINITY, f64::min),
                    xs().fold(f64::NEG_INFINITY, f64::max),
                    ys().fold(f64::NEG_INFINITY, f64::max),
                )
            })
            .collect()
    }

    fn near(got: &[(f64, f64, f64, f64)], want: &[(f64, f64, f64, f64)]) {
        assert_eq!(got.len(), want.len(), "{got:?} for {want:?}");
        for (g, w) in got.iter().zip(want) {
            for (g, w) in [(g.0, w.0), (g.1, w.1), (g.2, w.2), (g.3, w.3)] {
                assert!((g - w).abs() < 1e-9, "{got:?} for {want:?}");
            }
        }
    }

    /// A side shorter than the least width is brought to it about the centre,
    /// whichever side it is and however the rectangle is written: drawn from
    /// any corner either way round, closed, left open, or its first corner
    /// written again.
    #[test]
    fn a_thin_side_is_brought_to_the_least_width_about_the_centre() {
        let want = [(10.0, 19.0, 60.0, 21.0)];
        for (x, y, w, h) in [
            (10.0, 19.9, 50.0, 0.2),
            (10.0, 20.1, 50.0, -0.2),
            (60.0, 19.9, -50.0, 0.2),
            (60.0, 20.1, -50.0, -0.2),
            (10.0, 20.0, 50.0, 0.0),
            (60.0, 20.0, -50.0, 0.0),
        ] {
            let path = of(&[(x, y, w, h)]);
            for rule in [FillRule::NonZero, FillRule::EvenOdd] {
                let wide = widened_rectangles(&path, rule, 2.0).expect("a thin one");
                near(&boxes(&wide), &want);
            }
        }
        let corners = [(10.0, 19.9), (60.0, 19.9), (60.0, 20.1), (10.0, 20.1)];
        for (again, closed) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut path = Path::new();
            for (at, (x, y)) in corners.into_iter().enumerate() {
                if at == 0 {
                    path.move_to(x, y);
                } else {
                    path.line_to(x, y);
                }
            }
            if again {
                path.line_to(10.0, 19.9);
            }
            if closed {
                path.close();
            }
            let wide = widened_rectangles(&path, FillRule::NonZero, 2.0).expect("a thin one");
            near(&boxes(&wide), &want);
        }
        // Upright, and thin both ways.
        let tall = widened_rectangles(&of(&[(5.0, 5.0, 0.5, 9.0)]), FillRule::NonZero, 1.0);
        near(
            &boxes(&tall.expect("a thin one")),
            &[(4.75, 5.0, 5.75, 14.0)],
        );
        let flat = widened_rectangles(&of(&[(5.0, 5.0, 0.0, 9.0)]), FillRule::NonZero, 1.0);
        near(&boxes(&flat.expect("a line")), &[(4.5, 5.0, 5.5, 14.0)]);
        let dot = widened_rectangles(&of(&[(5.0, 5.0, 0.5, 0.25)]), FillRule::NonZero, 1.0);
        near(
            &boxes(&dot.expect("a thin one")),
            &[(4.75, 4.625, 5.75, 5.625)],
        );
    }

    /// A line that is filled and not stroked — its two ends, or there and back
    /// — is a rectangle of no height.
    #[test]
    fn a_line_filled_is_a_rectangle_of_no_height() {
        for (back, closed) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut path = Path::new();
            path.move_to(3.0, 8.0);
            path.line_to(13.0, 8.0);
            if back {
                path.line_to(3.0, 8.0);
            }
            if closed {
                path.close();
            }
            let wide = widened_rectangles(&path, FillRule::NonZero, 2.0).expect("a line");
            near(&boxes(&wide), &[(3.0, 7.0, 13.0, 9.0)]);
        }
        // A point is none, and a move alone draws nothing beside what does.
        let mut point = Path::new();
        point.move_to(3.0, 8.0);
        point.close();
        assert!(widened_rectangles(&point, FillRule::NonZero, 2.0).is_none());
        let mut path = of(&[(3.0, 7.9, 10.0, 0.2)]);
        path.move_to(50.0, 50.0);
        let wide = widened_rectangles(&path, FillRule::NonZero, 2.0).expect("a thin one");
        near(&boxes(&wide), &[(3.0, 7.0, 13.0, 9.0)]);
    }

    /// One that is turned is widened across its own length, and its ends stay
    /// square; a leaning one is drawn out along the sides that end it, and one
    /// that leans past the limit is given square ones.
    #[test]
    fn a_turned_and_a_leaning_one_are_widened_across_their_length() {
        // A 3-4-5 turn: 50 long, a tenth high, to be 2.
        let (along, up) = (Point::new(40.0, 30.0), Point::new(-0.06, 0.08));
        let start = Point::new(10.0, 10.0);
        let mut path = Path::new();
        path.move_to(start.x, start.y);
        for corner in [plus(start, along), plus(plus(start, along), up)] {
            path.line_to(corner.x, corner.y);
        }
        let last = plus(start, up);
        path.line_to(last.x, last.y);
        path.close();
        let wide = widened_rectangles(&path, FillRule::NonZero, 2.0).expect("a thin one");
        let corners = flatten(&wide, 1.0).remove(0);
        // The centre line, and a unit either side of it.
        let centre = plus(start, scaled(up, 0.5));
        let half = Point::new(-0.6, 0.8);
        let want = [
            minus(centre, half),
            minus(plus(centre, along), half),
            plus(plus(centre, along), half),
            plus(centre, half),
        ];
        for (got, want) in corners.iter().zip(want) {
            assert!(length(minus(*got, want)) < 1e-9, "{corners:?}");
        }

        // Its ends lean one along for one up: 0.1 high, so 0.1 along.
        let lean = |across: Point| {
            let mut path = Path::new();
            path.move_to(0.0, 0.0);
            path.line_to(50.0, 0.0);
            path.line_to(50.0 + across.x, across.y);
            path.line_to(across.x, across.y);
            path.close();
            let wide = widened_rectangles(&path, FillRule::NonZero, 2.0).expect("a thin one");
            flatten(&wide, 1.0).remove(0)
        };
        let corners = lean(Point::new(0.1, 0.1));
        for (got, want) in corners.iter().zip([
            Point::new(0.05 - 1.0, 0.05 - 1.0),
            Point::new(50.05 - 1.0, 0.05 - 1.0),
            Point::new(50.05 + 1.0, 0.05 + 1.0),
            Point::new(0.05 + 1.0, 0.05 + 1.0),
        ]) {
            assert!(length(minus(*got, want)) < 1e-9, "{corners:?}");
        }
        let corners = lean(Point::new(10.0, 0.1));
        for (got, want) in corners.iter().zip([
            Point::new(5.0, 0.05 - 1.0),
            Point::new(55.0, 0.05 - 1.0),
            Point::new(55.0, 0.05 + 1.0),
            Point::new(5.0, 0.05 + 1.0),
        ]) {
            assert!(length(minus(*got, want)) < 1e-9, "{corners:?}");
        }
    }

    /// Nothing is done to a path whose rectangles are all as wide as asked, one
    /// that holds something else, or one asked for no width there is.
    #[test]
    fn what_is_wide_enough_or_no_rectangle_is_left_as_it_is() {
        let thin = of(&[(0.0, 0.0, 50.0, 0.1)]);
        assert!(widened_rectangles(&thin, FillRule::NonZero, 0.05).is_none());
        // As wide as asked, but for the last place of a number.
        let exact = of(&[(0.0, 0.3, 50.0, 0.1 + 0.2)]);
        assert!(widened_rectangles(&exact, FillRule::NonZero, 0.300_000_000_01).is_none());
        for least in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(widened_rectangles(&thin, FillRule::NonZero, least).is_none());
        }
        let mut triangle = thin.clone();
        triangle.move_to(0.0, 5.0);
        triangle.line_to(50.0, 5.0);
        triangle.line_to(50.0, 7.0);
        triangle.close();
        assert!(widened_rectangles(&triangle, FillRule::NonZero, 2.0).is_none());
        let mut curve = thin;
        curve.move_to(0.0, 5.0);
        curve.curve_to(1.0, 5.0, 2.0, 5.1, 3.0, 5.0);
        assert!(widened_rectangles(&curve, FillRule::NonZero, 2.0).is_none());
    }

    /// Rectangles that touch overlap once they are wide, and what they share is
    /// painted: under the even-odd rule and wound against each other as well.
    /// The mask is that of the one shape they make.
    #[test]
    fn thin_ones_that_touch_paint_what_they_come_to_share() {
        // The left end and the top of a box, met at the corner: the second
        // ends where the first begins, or a hundredth past that.
        for gap in [0.0, 0.01] {
            for turned in [false, true] {
                let across = if turned {
                    (10.0, 8.2, 30.0, -0.2)
                } else {
                    (10.0, 8.0, 30.0, 0.2)
                };
                let path = of(&[across, (10.0, 8.2 - gap, 0.2, 20.0 + gap)]);
                for rule in [FillRule::NonZero, FillRule::EvenOdd] {
                    let wide = widened_rectangles(&path, rule, 2.0).expect("thin ones");
                    let got = fill(&wide, FillRule::NonZero, 0, 0, 50, 50, 0.1, None);
                    let whole = of(&[(10.0, 7.1, 30.0, 2.0), (9.1, 8.2 - gap, 2.0, 20.0 + gap)]);
                    let want = fill(&whole, FillRule::NonZero, 0, 0, 50, 50, 0.1, None);
                    assert_eq!(got.data, want.data, "{rule:?} {turned} {gap}");
                    assert_eq!(got.at(10, 8), 255, "the corner is painted");
                }
            }
        }
    }

    /// Lines that cross in one path are widened, and where they cross, which is
    /// a hole in the path of a tenth a side, is painted; a line that is cut out
    /// of something wide is a hole that is kept, and the path as it is; and so
    /// is a path that paints nothing, a rectangle drawn twice.
    #[test]
    fn a_crossing_is_painted_and_a_line_cut_out_is_kept() {
        let cross = of(&[(5.0, 19.9, 40.0, 0.2), (24.9, 5.0, 0.2, 30.0)]);
        let wide = widened_rectangles(&cross, FillRule::EvenOdd, 2.0).expect("thin ones");
        let mask = fill(&wide, FillRule::NonZero, 0, 0, 50, 50, 0.1, None);
        for (x, y) in [(24, 19), (25, 20), (24, 7), (40, 20)] {
            assert_eq!(mask.at(x, y), 255, "({x}, {y})");
        }
        let block = (5.0, 5.0, 40.0, 30.0);
        for cut in [(5.0, 19.9, 40.0, 0.2), (0.0, 19.99, 60.0, 0.02), block] {
            let path = of(&[block, cut]);
            assert!(
                widened_rectangles(&path, FillRule::EvenOdd, 2.0).is_none(),
                "{cut:?}"
            );
        }
        let twice = of(&[(5.0, 19.9, 40.0, 0.2), (5.0, 19.9, 40.0, 0.2)]);
        assert!(widened_rectangles(&twice, FillRule::EvenOdd, 2.0).is_none());
        // Wound alike under the non-zero rule, the same cuts nothing.
        let path = of(&[block, (5.0, 19.9, 40.0, 0.2)]);
        assert!(widened_rectangles(&path, FillRule::NonZero, 2.0).is_some());
        // Against it, it does; at any turn.
        for (c, s) in [(1.0, 0.0), (0.8, 0.6)] {
            let turn = crate::image::Transform {
                a: c,
                b: s,
                c: -s,
                d: c,
                e: 0.0,
                f: 0.0,
            };
            let against = of(&[block, (5.0, 20.1, 40.0, -0.2)]).mapped(&turn);
            assert!(widened_rectangles(&against, FillRule::NonZero, 2.0).is_none());
        }
    }

    /// A rectangle that is wide enough keeps every pixel beside one that is
    /// not, whichever way it is wound and under either rule.
    #[test]
    fn a_wide_one_keeps_its_pixels_beside_a_thin_one() {
        for (at, wide) in [
            (3.3, 7.1, 11.7, 9.9),
            (15.0, 17.0, -11.7, -9.9),
            (3.3, 17.0, 11.7, -9.9),
        ]
        .into_iter()
        .enumerate()
        {
            let alone = of(&[wide]);
            let both = of(&[wide, (20.0, 3.9, 0.2, 40.0)]);
            for rule in [FillRule::NonZero, FillRule::EvenOdd] {
                let widened = widened_rectangles(&both, rule, 2.0).expect("a thin one");
                let got = fill(&widened, FillRule::NonZero, 0, 0, 18, 50, 0.1, None);
                let want = fill(&alone, rule, 0, 0, 18, 50, 0.1, None);
                assert_eq!(got.data, want.data, "{at} {rule:?}");
            }
        }
    }

    /// A grid of a thousand lines each way, wound against each other, is looked
    /// through; and one of more pairs than are looked at is left as it is.
    #[test]
    fn a_grid_of_many_lines_is_looked_through() {
        let grid = |count: u32| {
            let mut path = Path::new();
            let side = f64::from(count);
            for at in 0..count {
                let at = f64::from(at) + 0.5;
                path.rect(0.0, at, side, 0.01);
                path.rect(at, side, 0.01, -side);
            }
            path
        };
        let wide = widened_rectangles(&grid(1000), FillRule::NonZero, 0.25).expect("thin ones");
        assert_eq!(flatten(&wide, 1.0).len(), 2000);
        assert!(widened_rectangles(&grid(2100), FillRule::NonZero, 0.25).is_none());
        // All one way, there is nothing to look for.
        let mut comb = Path::new();
        for at in 0..5000 {
            comb.rect(0.0, f64::from(at), 9000.0, 0.01);
        }
        assert!(widened_rectangles(&comb, FillRule::NonZero, 0.25).is_some());
        assert!(widened_rectangles(&comb, FillRule::EvenOdd, 0.25).is_some());
    }
}
