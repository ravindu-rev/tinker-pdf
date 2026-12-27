//! §14.3's clipping paths: what a `<clipPath>` holds, and whether one outline
//! says it.
//!
//! # A union of silhouettes
//!
//! §14.3.5 has each child of a `<clipPath>` be a silhouette — its geometry under
//! its own `clip-rule`, cut by its own `clip-path` — and the clipping path be all
//! of them together: *"a point is inside the clipping path if it is inside any of
//! the children"*. A consumer cuts by one outline under one rule
//! ([`crate::Clip`]), which is what most clipping paths are, and is not what
//! every union is: two outlines one over the other are a hole where the rule is
//! even-odd, and where one winds the other way round.
//!
//! So [`join`] puts shapes into one outline only where that is known to be their
//! union, and hands back every other list of them as it is, for the walk to draw
//! as a mask: each shape in white by itself, on the black a mask has elsewhere.

use crate::document::{self, Node, Tree};
use crate::gradient::bounds;
use crate::path::{Outline, Segment};
use crate::shape::{self, Shape};
use crate::transform;
use crate::{Clip, FillRule, Refusal};

/// The most shapes that are compared with one another to be told apart ([`join`]).
const MAX_COMPARED: usize = 512;

/// What a child of a `<clipPath>` says of itself, its style resolved. One that is
/// made invisible, which contributes nothing, has none.
#[derive(Clone, Debug)]
pub struct ClipChild {
    /// The child.
    pub at: usize,
    /// The `clip-rule` of the shape it is, or names.
    pub rule: FillRule,
    /// Its own `clip-path`. None for a `<text>`, which is cut where it is walked.
    pub cut_by: Option<String>,
    /// The `clip-path` of the shape that it names, where it is a `<use>`.
    pub named_cut_by: Option<String>,
}

/// What a `<clipPath>` clips with, for one element that names it.
pub struct ClipSource {
    /// The `<clipPath>` element.
    pub at: usize,
    /// Its shapes, and the shapes its `<use>` children name.
    pub shapes: Vec<ClipShape>,
    /// Its `<text>` children, and the `<text>` its `<use>` children name.
    pub text: Vec<ClipText>,
    /// Whether a child was something §14.3.5 does not let a clipping path
    /// hold — a `<g>`, an `<image>`, or a `<use>` naming anything but a shape
    /// or text — and contributed nothing.
    pub ignored: bool,
}

/// One shape of a clipping path.
pub struct ClipShape {
    /// Its outline, in the scene's space.
    pub outline: Outline,
    /// The rule its inside is told by.
    pub rule: FillRule,
    /// The clipping paths that cut it before it is one of the union.
    pub cut_by: Vec<ClipReference>,
}

/// A `clip-path` on something that clips.
pub struct ClipReference {
    /// The name it is by.
    pub name: String,
    /// The user space of the element that states it.
    pub matrix: [f64; 6],
    /// The element's box in that.
    pub bounds: [f64; 4],
}

/// A text of a clipping path.
///
/// A glyph's outline is a font's, which this crate does not have (ruling 8), so
/// the walk draws the text as a silhouette.
pub struct ClipText {
    /// The `<text>`.
    pub at: usize,
    /// The matrix it is walked under.
    pub matrix: [f64; 6],
    /// The element whose style it inherits: the `<clipPath>`, or the `<use>` that
    /// names it.
    pub parent: usize,
    /// The `clip-path` of that `<use>`, in the space of `matrix`.
    pub cut_by: Option<String>,
}

/// The `<clipPath>` a reference names, if it names one.
#[must_use]
pub fn named(tree: &Tree, name: &str) -> Option<usize> {
    tree.by_id(name)
        .filter(|at| tree.nodes[*at].is_svg() && tree.nodes[*at].name == "clipPath")
}

/// Whether the `<clipPath>` a reference names is in `objectBoundingBox` units,
/// so that resolving it needs the clipped element's box.
#[must_use]
pub fn measures_box(tree: &Tree, name: &str) -> bool {
    named(tree, name)
        .and_then(|at| tree.nodes[at].attr("clipPathUnits"))
        .is_some_and(|units| units.trim() == "objectBoundingBox")
}

/// The SVG element a `<use>` names, if any.
pub fn use_target(tree: &Tree, node: &Node) -> Option<usize> {
    node.href()
        .map(str::trim)
        .and_then(|href| href.strip_prefix('#'))
        .and_then(|id| tree.by_id(id))
        .filter(|target| tree.nodes[*target].is_svg())
}

/// An element's own `transform`, applied inside `outer`.
pub fn own_matrix(node: &Node, outer: [f64; 6]) -> [f64; 6] {
    node.attr("transform")
        .and_then(transform::list)
        .map_or(outer, |own| transform::concat(own, outer))
}

/// §14.3's `<clipPath>` at `at`: the shapes and the text of its `children`, in the
/// scene's space.
///
/// `matrix` and `extent` mean what they mean for a gradient: the referencing
/// element's own matrix, and its bounding box in its own user space for
/// `clipPathUnits="objectBoundingBox"`.
///
/// §14.3.5's content model is shapes, `<text>` and `<use>`, and a `<use>` there
/// *"must directly reference 'path', 'text' or basic shape elements"*. One
/// that does is that element, placed as §5.6 places it — the `<use>`'s
/// `transform`, then its `x` and `y` — and one that does not, or a child of
/// another kind, contributes nothing and is [`ClipSource::ignored`].
///
/// Every segment of an outline is spent from `segments`, the walk's budget:
/// a clip is rebuilt for each element that names it, and a `<use>` makes one
/// element's geometry count as often as the clips that name it are used.
///
/// An **empty** `<clipPath>` holds no shape: §14.3.5 says a clipping path with
/// nothing in it clips everything away, which is not what a reference to nothing
/// does.
///
/// # Errors
///
/// [`Refusal::TooManySegments`] when the outlines would pass `segments`.
pub fn read(
    tree: &Tree,
    at: usize,
    children: &[ClipChild],
    matrix: [f64; 6],
    extent: [f64; 4],
    segments: &mut usize,
) -> Result<ClipSource, Refusal> {
    let node = &tree.nodes[at];
    let mut source = ClipSource {
        at,
        shapes: Vec::new(),
        text: Vec::new(),
        ignored: false,
    };
    let [min_x, min_y, max_x, max_y] = extent;
    let (width, height) = (max_x - min_x, max_y - min_y);
    let base = match node.attr("clipPathUnits").map(str::trim) {
        Some("objectBoundingBox") => {
            if !(width > 0.0 && height > 0.0) {
                return Ok(source);
            }
            transform::concat([width, 0.0, 0.0, height, min_x, min_y], matrix)
        }
        // §14.3.4's initial value.
        _ => matrix,
    };
    let base = own_matrix(node, base);

    for child in children {
        let element = &tree.nodes[child.at];
        // The viewport a percentage inside a clip path resolves against is the
        // bounding box under `objectBoundingBox` and the user space otherwise;
        // both are already in `base`, so the numbers here are plain.
        let (shape_at, placed) = match element.name.as_str() {
            // Descriptive and animation elements are in the content model and
            // draw nothing — not ignored, because nothing was asked for.
            "title" | "desc" | "metadata" | "animate" | "animateColor" | "animateMotion"
            | "animateTransform" | "set" => continue,
            "text" => {
                source.text.push(ClipText {
                    at: child.at,
                    matrix: base,
                    parent: at,
                    cut_by: None,
                });
                continue;
            }
            "use" => {
                let Some(target) = use_target(tree, element) else {
                    source.ignored = true;
                    continue;
                };
                let length = |name: &str, basis: f64| {
                    element
                        .attr(name)
                        .and_then(|text| document::length(text, Some(basis)))
                        .unwrap_or(0.0)
                };
                // §5.6: the `<use>`'s own `transform`, then a translation by
                // its `x` and `y`, then the referenced element's `transform`.
                let placed = transform::concat(
                    [1.0, 0.0, 0.0, 1.0, length("x", width), length("y", height)],
                    own_matrix(element, base),
                );
                if tree.nodes[target].name == "text" {
                    source.text.push(ClipText {
                        at: target,
                        matrix: placed,
                        parent: child.at,
                        cut_by: child.cut_by.clone(),
                    });
                    continue;
                }
                (target, placed)
            }
            _ => (child.at, base),
        };
        let mut degraded = Vec::new();
        let shape_node = &tree.nodes[shape_at];
        match shape::outline(shape_node, (width, height), &mut degraded) {
            Some(Shape::Outline(shape)) => {
                let count = shape.segments.len();
                if count > *segments {
                    return Err(Refusal::TooManySegments);
                }
                *segments -= count;
                let own = own_matrix(shape_node, placed);
                // What the shape itself states, and what a `<use>` does that is a
                // group round it (§5.6), whose box is the shape's as it stands there.
                let (stated, round) = match shape_at == child.at {
                    true => (&child.cut_by, &None),
                    false => (&child.named_cut_by, &child.cut_by),
                };
                let mut cut_by = Vec::new();
                if let Some(name) = stated {
                    cut_by.push(ClipReference {
                        name: name.clone(),
                        matrix: own,
                        bounds: bounds(&shape),
                    });
                }
                if let Some(name) = round {
                    let within = own_matrix(shape_node, transform::IDENTITY);
                    cut_by.push(ClipReference {
                        name: name.clone(),
                        matrix: placed,
                        bounds: bounds(&shape.transformed(within)),
                    });
                }
                source.shapes.push(ClipShape {
                    outline: shape.transformed(own),
                    rule: child.rule,
                    cut_by,
                });
            }
            // A shape with nothing to draw, or an attribute it could not read,
            // is a shape that adds no silhouette: the walk names an unreadable
            // one where it is drawn, and a clip is not where it is drawn.
            Some(Shape::Nothing | Shape::Unreadable(_)) => {}
            None => source.ignored = true,
        }
    }
    Ok(source)
}

/// Which way an outline goes round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    /// It has no area.
    Flat,
    /// It is one convex outline, which either rule fills alike, with its inside on
    /// its left or on its right.
    Convex(bool),
    /// Any other.
    Unknown,
}

/// Shapes that nothing cuts as one outline, where one is their union, and the
/// shapes as they are where none is known to be.
///
/// - One shape is its own outline.
/// - Convex outlines — a rectangle, a circle, any of them turned — are their union
///   where they all go round the same way and the rule is non-zero, however they
///   lie; so one that goes the other way is turned.
/// - Any other outline is one of several only where nothing of theirs lies over it,
///   and only under the rule it states: those that lie apart are their union under
///   either rule.
///
/// # Errors
///
/// The shapes, where it is none of these.
pub fn join(shapes: Vec<ClipShape>) -> Result<Clip, Vec<ClipShape>> {
    if let [only] = &shapes[..] {
        return Ok(Clip {
            outline: only.outline.clone(),
            rule: only.rule,
        });
    }
    let turns: Vec<Turn> = shapes.iter().map(|shape| turn(&shape.outline)).collect();
    let is_odd = |at: &usize| turns.get(*at) == Some(&Turn::Unknown);
    let odd: Vec<usize> = (0..shapes.len()).filter(is_odd).collect();
    let mut rules = odd.iter().filter_map(|at| shapes.get(*at));
    let rule = rules.next().map_or(FillRule::NonZero, |shape| shape.rule);
    if rules.any(|shape| shape.rule != rule) || !odd.is_empty() && shapes.len() > MAX_COMPARED {
        return Err(shapes);
    }
    // Under the even-odd rule any two that meet are a hole; under the other, only
    // one whose winding is not known.
    let compared: Vec<usize> = match rule {
        _ if odd.is_empty() => Vec::new(),
        FillRule::NonZero => odd,
        FillRule::EvenOdd => (0..shapes.len()).collect(),
    };
    let boxes: Vec<[f64; 4]> = shapes.iter().map(|shape| bounds(&shape.outline)).collect();
    let meet =
        |a: &[f64; 4], b: &[f64; 4]| a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3];
    let lies_apart = |at: &usize| {
        let own = boxes.get(*at);
        let others = boxes.iter().enumerate().filter(|(other, _)| other != at);
        own.is_some_and(|own| !others.into_iter().any(|(_, other)| meet(own, other)))
    };
    if !compared.iter().all(lies_apart) {
        return Err(shapes);
    }
    let mut outline = Outline::default();
    for (shape, turn) in shapes.into_iter().zip(turns) {
        match turn {
            Turn::Flat => {}
            Turn::Convex(false) => outline.segments.extend(reversed(&shape.outline)),
            Turn::Convex(true) | Turn::Unknown => {
                outline.segments.extend(shape.outline.segments);
            }
        }
    }
    Ok(Clip { outline, rule })
}

/// Whether `outline` is one convex outline, by the polygon of its points and its
/// curves' controls: a curve turns no other way than that does, and no further.
fn turn(outline: &Outline) -> Turn {
    let mut points: Vec<[f64; 2]> = Vec::with_capacity(outline.segments.len());
    let mut is_closed = false;
    for segment in &outline.segments {
        match *segment {
            // A second subpath.
            Segment::Move(_) if !points.is_empty() => return Turn::Unknown,
            _ if is_closed => return Turn::Unknown,
            Segment::Move(p) | Segment::Line(p) => points.push(p),
            Segment::Cubic(a, b, c) => points.extend([a, b, c]),
            Segment::Close => is_closed = true,
        }
    }
    points.dedup();
    if points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    let between = |a: [f64; 2], b: [f64; 2]| [b[0] - a[0], b[1] - a[1]];
    let next = points.iter().cycle().skip(1);
    let edges = points.iter().zip(next).map(|(a, b)| between(*a, *b));
    let edges: Vec<[f64; 2]> = edges.collect();
    let mut side = None;
    let mut is_back = false;
    // How often the way it goes changes between left and right, and between up and
    // down: twice each in once round.
    let (mut across, mut along) = (Changes::default(), Changes::default());
    for (a, b) in edges.iter().zip(edges.iter().cycle().skip(1)) {
        across.see(a[0]);
        along.see(a[1]);
        let cross = a[0] * b[1] - a[1] * b[0];
        let dot = a[0] * b[0] + a[1] * b[1];
        // What rounding leaves of three points on a line is no corner.
        let least = 1e-9 * (cross.abs() + dot.abs());
        if cross.abs() <= least {
            is_back |= dot < 0.0;
            continue;
        }
        if side.is_some_and(|side| side != (cross > 0.0)) {
            return Turn::Unknown;
        }
        side = Some(cross > 0.0);
    }
    match side {
        // All on one line, there and back.
        None => Turn::Flat,
        Some(_) if is_back => Turn::Unknown,
        Some(side) if across.count() <= 2 && along.count() <= 2 => Turn::Convex(side),
        Some(_) => Turn::Unknown,
    }
}

/// How often a number changes its sign, all the way round.
#[derive(Default)]
struct Changes {
    first: Option<bool>,
    last: Option<bool>,
    met: usize,
}

impl Changes {
    fn see(&mut self, value: f64) {
        if value == 0.0 {
            return;
        }
        let sign = Some(value > 0.0);
        self.first = self.first.or(sign);
        self.met += usize::from(self.last.is_some() && self.last != sign);
        self.last = sign;
    }

    fn count(&self) -> usize {
        self.met + usize::from(self.first != self.last)
    }
}

/// One outline the other way round.
fn reversed(outline: &Outline) -> Vec<Segment> {
    // Each segment by the point it leaves.
    let mut left: Vec<([f64; 2], Segment)> = Vec::with_capacity(outline.segments.len());
    let mut at = [0.0; 2];
    for segment in &outline.segments {
        match *segment {
            Segment::Move(p) => at = p,
            Segment::Line(p) => {
                left.push((at, *segment));
                at = p;
            }
            Segment::Cubic(_, _, p) => {
                left.push((at, *segment));
                at = p;
            }
            Segment::Close => {}
        }
    }
    let mut out = vec![Segment::Move(at)];
    out.extend(left.into_iter().rev().map(|(from, segment)| match segment {
        Segment::Cubic(a, b, _) => Segment::Cubic(b, a, from),
        _ => Segment::Line(from),
    }));
    out.push(Segment::Close);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(data: &str) -> Outline {
        crate::path::parse(data, &mut 1_000).expect("path data")
    }

    /// How often `outline` winds round `point`: its curves as many short lines, by the
    /// crossings of a ray to the right.
    fn winding(outline: &Outline, point: [f64; 2]) -> i32 {
        let mut lines: Vec<([f64; 2], [f64; 2])> = Vec::new();
        let (mut start, mut at) = ([0.0; 2], [0.0; 2]);
        for segment in &outline.segments {
            match *segment {
                Segment::Move(p) => {
                    lines.push((at, start));
                    (start, at) = (p, p);
                }
                Segment::Line(p) => {
                    lines.push((at, p));
                    at = p;
                }
                Segment::Cubic(a, b, c) => {
                    let from = at;
                    for step in 1..=16 {
                        let t = f64::from(step) / 16.0;
                        let u = 1.0 - t;
                        let (k0, k1, k2, k3) =
                            (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                        let on = |i: usize| k0 * from[i] + k1 * a[i] + k2 * b[i] + k3 * c[i];
                        let next = [on(0), on(1)];
                        lines.push((at, next));
                        at = next;
                    }
                }
                Segment::Close => {
                    lines.push((at, start));
                    at = start;
                }
            }
        }
        lines.push((at, start));
        let crossed = lines.iter().map(|(a, b)| {
            let side = (b[0] - a[0]) * (point[1] - a[1]) - (point[0] - a[0]) * (b[1] - a[1]);
            match (a[1] <= point[1], b[1] <= point[1]) {
                (true, false) if side > 0.0 => 1,
                (false, true) if side < 0.0 => -1,
                _ => 0,
            }
        });
        crossed.sum()
    }

    fn is_inside(outline: &Outline, rule: FillRule, point: [f64; 2]) -> bool {
        let winding = winding(outline, point);
        match rule {
            FillRule::NonZero => winding != 0,
            FillRule::EvenOdd => winding % 2 != 0,
        }
    }

    fn shape(markup: &str, matrix: [f64; 6], rule: FillRule) -> ClipShape {
        ClipShape {
            outline: path(markup).transformed(matrix),
            rule,
            cut_by: Vec::new(),
        }
    }

    const SQUARE: &str = "M0 0H20V20H0Z";
    const BACK: &str = "M0 0V20H20V0Z";
    /// A circle of radius ten, as an ellipse is drawn: four curves.
    const CIRCLE: &str = "M20 10C20 15.5 15.5 20 10 20C4.5 20 0 15.5 0 10\
         C0 4.5 4.5 0 10 0C15.5 0 20 4.5 20 10Z";
    const RING: &str = "M0 0H20V20H0ZM5 5H15V15H5Z";
    const STAR: &str = "M10 0L16 19L0 7H20L4 19Z";
    const ELL: &str = "M0 0H20V8H8V20H0Z";
    const LINE: &str = "M0 0L20 20";

    fn moved(x: f64, y: f64) -> [f64; 6] {
        [1.0, 0.0, 0.0, 1.0, x, y]
    }

    /// Whatever [`join`] makes one outline of is the union of what it was given, at
    /// every point that is on no edge; and what it doesn't is handed back whole.
    #[test]
    fn one_outline_is_the_union_wherever_there_is_one() {
        let turned = |x: f64, y: f64| [0.8, 0.6, -0.6, 0.8, x, y];
        let mirrored = |x: f64, y: f64| [-1.0, 0.0, 0.0, 1.0, x, y];
        let (odd, even) = (FillRule::NonZero, FillRule::EvenOdd);
        let kinds = [SQUARE, BACK, CIRCLE, RING, STAR, ELL, LINE];
        let (mut joined, mut apart) = (0, 0);
        for (at, first) in kinds.iter().enumerate() {
            for (other, second) in kinds.iter().enumerate() {
                for (way, matrix) in [
                    moved(9.0, 7.0),
                    turned(9.0, 1.0),
                    mirrored(31.0, 3.0),
                    moved(40.0, 0.0),
                ]
                .into_iter()
                .enumerate()
                {
                    for rules in [[odd, odd], [odd, even], [even, odd], [even, even]] {
                        let make = || {
                            vec![
                                shape(first, moved(0.0, 0.0), rules[0]),
                                shape(second, matrix, rules[1]),
                                shape(SQUARE, moved(100.0, 0.0), rules[1]),
                            ]
                        };
                        let shapes = make();
                        let what = format!("{at} and {other}, laid as {way} by {rules:?}");
                        let clip = match join(make()) {
                            Ok(clip) => clip,
                            Err(back) => {
                                assert_eq!(back.len(), 3, "{what}");
                                apart += 1;
                                continue;
                            }
                        };
                        joined += 1;
                        for step in 0..600 {
                            // Points that lie on no edge of these.
                            let point = [
                                f64::from(step % 60) * 2.03 + 0.317,
                                f64::from(step / 60) * 4.1 - 9.283,
                            ];
                            let union = shapes
                                .iter()
                                .any(|shape| is_inside(&shape.outline, shape.rule, point));
                            let one = is_inside(&clip.outline, clip.rule, point);
                            assert_eq!(one, union, "{what}, at {point:?}");
                        }
                    }
                }
            }
        }
        assert!(joined > 300 && apart > 200, "{joined} joined, {apart} not");
    }

    /// Outlines that are convex are one outline however they lie and go round; any
    /// other is only where it lies apart, and under its own rule.
    #[test]
    fn what_is_one_outline_and_what_is_not() {
        let (odd, even) = (FillRule::NonZero, FillRule::EvenOdd);
        let is_one = |shapes: &[(&str, f64, FillRule)]| {
            let shapes = shapes
                .iter()
                .map(|(own, x, rule)| shape(own, moved(*x, 0.0), *rule));
            join(shapes.collect()).ok().map(|clip| clip.rule)
        };
        // Whichever way round, and whatever rule they state.
        assert_eq!(is_one(&[(SQUARE, 0.0, even), (BACK, 5.0, even)]), Some(odd));
        assert_eq!(
            is_one(&[(SQUARE, 0.0, odd), (CIRCLE, 5.0, even)]),
            Some(odd)
        );
        // A ring under a square is a hole that is no hole of the union.
        assert_eq!(is_one(&[(RING, 0.0, even), (SQUARE, 5.0, odd)]), None);
        assert_eq!(
            is_one(&[(RING, 0.0, even), (SQUARE, 20.0, odd)]),
            Some(even)
        );
        // Two that lie on one another beside it are a hole under its rule.
        let beside = [(RING, 0.0, even), (SQUARE, 30.0, odd), (SQUARE, 40.0, odd)];
        assert_eq!(is_one(&beside), None);
        let beside = [(ELL, 0.0, odd), (SQUARE, 30.0, odd), (BACK, 40.0, odd)];
        assert_eq!(is_one(&beside), Some(odd));
        // Two rules that both mean something.
        assert_eq!(is_one(&[(RING, 0.0, even), (RING, 30.0, odd)]), None);
        // One is itself; and none is nothing, which clips everything away.
        assert_eq!(is_one(&[(STAR, 0.0, even)]), Some(even));
        assert_eq!(is_one(&[]), Some(odd));
        // A line adds nothing, and takes nothing from what it lies on.
        assert_eq!(is_one(&[(LINE, 0.0, odd), (SQUARE, 0.0, even)]), Some(odd));
    }

    #[test]
    fn an_outline_is_convex_whichever_way_it_goes_round() {
        let of = |data: &str| turn(&path(data));
        let Turn::Convex(side) = of(SQUARE) else {
            panic!("a square is convex");
        };
        assert_eq!(of(BACK), Turn::Convex(!side));
        assert_eq!(of(CIRCLE), Turn::Convex(side));
        // Not closed, and closed by a line of its own.
        assert_eq!(of("M0 0H20V20"), Turn::Convex(side));
        assert_eq!(of("M0 0H20V20H0V0Z"), Turn::Convex(side));
        assert_eq!(of("M0 0H10H20V20H0Z"), Turn::Convex(side));
        for flat in ["M3 3", "M0 0H9", "M0 0H9H4Z", "M0 0H9H4V0"] {
            assert_eq!(of(flat), Turn::Flat, "{flat}");
        }
        // The star turns one way throughout, and twice round.
        for other in [
            STAR,
            RING,
            ELL,
            "M0 0H20V20H0ZL9 9",
            "M0 0H20H10V9Z",
            "M0 0L9 9H0L9 0Z",
        ] {
            assert_eq!(of(other), Turn::Unknown, "{other}");
        }
        let back = Outline {
            segments: reversed(&path(CIRCLE)),
        };
        assert_eq!(turn(&back), Turn::Convex(!side));
    }
}
