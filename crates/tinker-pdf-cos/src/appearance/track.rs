//! The path a polygon, a polyline or an ink annotation follows: its points joined
//! by straight lines, or the straight lines and curves of ISO 32000-2's `/Path`,
//! which stands in for them where there is one (12.5.6.9, 12.5.6.13).

use crate::object::Dict;
use crate::resolve::Resolve;

use super::entries::{items_in, numbers_in, Entry, Malformed};
use super::paint::{op, unit, Point};

/// How many straight lines stand in for a curve where something is spaced along
/// the path rather than drawn as it.
const STEPS: u32 = 32;

/// One step of a path, from where the step before it ended.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Line(Point),
    /// A cubic, by way of two control points.
    Curve([Point; 3]),
}

/// A path.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Track {
    start: Point,
    steps: Vec<Step>,
}

impl Track {
    /// `points` joined by straight lines, or `None` for no points.
    pub(super) fn through(points: &[Point]) -> Option<Self> {
        let (&start, rest) = points.split_first()?;
        Some(Self {
            start,
            steps: rest.iter().copied().map(Step::Line).collect(),
        })
    }

    /// `/Path`: an array of arrays, "each supplying the operands for a path
    /// building operator (`m`, `l` or `c`)" — the point the path starts at, and
    /// then two numbers for a straight line and six for a curve.
    ///
    /// [`Malformed`]: an entry that is not such an array, holds nothing, or has
    /// an element of another length or of anything but finite numbers.
    pub(super) fn of_path(doc: &dyn Resolve, annotation: &Dict) -> Entry<Self> {
        let Some(items) = items_in(doc, annotation, b"Path")? else {
            return Ok(None);
        };
        let mut start = None;
        let mut steps = Vec::with_capacity(items.len().saturating_sub(1));
        for item in &items {
            let operands = numbers_in(doc, &doc.resolve(item))?;
            match (start, operands.as_slice()) {
                (None, &[x, y]) => start = Some((x, y)),
                (Some(_), &[x, y]) => steps.push(Step::Line((x, y))),
                (Some(_), &[ax, ay, bx, by, x, y]) => {
                    steps.push(Step::Curve([(ax, ay), (bx, by), (x, y)]));
                }
                _ => return Err(Malformed),
            }
        }
        let start = start.ok_or(Malformed)?;
        Ok(Some(Self { start, steps }))
    }

    /// Where the path starts.
    pub(super) fn start(&self) -> Point {
        self.start
    }

    /// Where the path ends.
    pub(super) fn end(&self) -> Point {
        match self.steps.last() {
            Some(Step::Line(to) | Step::Curve([_, _, to])) => *to,
            None => self.start,
        }
    }

    /// Whether the path has nothing after its start.
    pub(super) fn is_a_point(&self) -> bool {
        self.steps.is_empty()
    }

    /// Every point it is given by, its curves' control points among them, from
    /// the first to the last.
    fn points(&self) -> impl DoubleEndedIterator<Item = Point> + '_ {
        let steps = self.steps.iter().flat_map(|step| match *step {
            Step::Line(to) => [None, None, Some(to)],
            Step::Curve([a, b, to]) => [Some(a), Some(b), Some(to)],
        });
        std::iter::once(self.start).chain(steps.flatten())
    }

    /// The direction it leaves its start by, or `None` where it goes nowhere: a
    /// curve leaves towards its first control point that is not where it starts,
    /// as a line does towards its next point that is not.
    pub(super) fn leaves(&self) -> Option<Point> {
        leaving(self.start, self.points())
    }

    /// The direction it arrives at its end by, or `None` where it goes nowhere.
    pub(super) fn arrives(&self) -> Option<Point> {
        let (x, y) = leaving(self.end(), self.points().rev())?;
        Some((-x, -y))
    }

    /// Writes the path's operators.
    pub(super) fn write(&self, out: &mut Vec<u8>) {
        op(out, &[self.start.0, self.start.1], b"m");
        for step in &self.steps {
            match *step {
                Step::Line((x, y)) => op(out, &[x, y], b"l"),
                Step::Curve([a, b, to]) => op(out, &[a.0, a.1, b.0, b.1, to.0, to.1], b"c"),
            }
        }
    }

    /// The path as points along it, and for each whether it is one the path is
    /// given by rather than one along a curve.
    pub(super) fn outline(&self) -> (Vec<Point>, Vec<bool>) {
        let (mut points, mut given) = (vec![self.start], vec![true]);
        let mut from = self.start;
        for step in &self.steps {
            let to = match *step {
                Step::Line(to) => to,
                Step::Curve([a, b, to]) => {
                    for n in 1..STEPS {
                        let t = f64::from(n) / f64::from(STEPS);
                        points.push(cubic([from, a, b, to], t));
                        given.push(false);
                    }
                    to
                }
            };
            points.push(to);
            given.push(true);
            from = to;
        }
        (points, given)
    }
}

/// The point `t` of the way along a cubic, from its start at zero to its end at
/// one.
pub(super) fn cubic([p0, p1, p2, p3]: [Point; 4], t: f64) -> Point {
    let s = 1.0 - t;
    let (a, b, c, d) = (s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t);
    (
        a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0,
        a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1,
    )
}

/// The direction a path leaves `from` by: towards the first of `rest` that
/// is not `from` itself, so a vertex written twice does not turn an ending
/// to face nowhere. `None` when every point is `from`.
pub(super) fn leaving(from: Point, rest: impl Iterator<Item = Point>) -> Option<Point> {
    rest.filter_map(|(x, y)| unit(x - from.0, y - from.1))
        .next()
}

#[cfg(test)]
mod tests {
    use super::super::tests::{content_of, helvetica_form};

    fn drawn(annotation: &str) -> Option<String> {
        content_of(&helvetica_form(), annotation)
    }

    fn polygon(entries: &str) -> Option<String> {
        drawn(&format!(
            "<< /Subtype /Polygon /Rect [0 0 100 100] {entries} >>"
        ))
    }

    /// `/Path` is drawn as its operators, and in the place of `/Vertices`, which
    /// may then be anything.
    #[test]
    fn a_path_takes_the_place_of_the_points() {
        let path = "/Path [[10 10] [50 10] [50 30 30 50 10 50]]";
        let operators = "0 0 0 RG\n1 w\n10 10 m\n50 10 l\n50 30 30 50 10 50 c\n";
        for vertices in ["", "/Vertices [1 2 3 4 5 6]", "/Vertices (none)"] {
            assert_eq!(
                polygon(&format!("{path} {vertices}")),
                Some(format!("{operators}h\nS\n"))
            );
        }
        for list in ["", "/InkList [[1 2 3 4]]", "/InkList 7"] {
            assert_eq!(
                drawn(&format!(
                    "<< /Subtype /Ink /Rect [0 0 100 100] {path} {list} >>"
                )),
                Some(format!(
                    "0 0 0 RG\n1 w\n1 J\n1 j\n{}S\n",
                    &operators["0 0 0 RG\n1 w\n".len()..]
                ))
            );
        }
        // With no path, the vertices are what is drawn.
        assert_eq!(
            polygon("/Vertices [10 10 50 10 10 50]"),
            Some("0 0 0 RG\n1 w\n10 10 m\n50 10 l\n10 50 l\nh\nS\n".to_owned())
        );
    }

    /// A path of straight lines alone is its points joined, a cloud round it too.
    #[test]
    fn a_path_of_lines_is_its_points() {
        for entries in ["", "/IC [1 0 0]", "/BE << /S /C /I 1 >>"] {
            let path = polygon(&format!("{entries} /Path [[20 20] [80 20] [80 70]]"));
            assert!(path.is_some());
            assert_eq!(
                path,
                polygon(&format!("{entries} /Vertices [20 20 80 20 80 70]"))
            );
        }
        // Round a curve, the scallops follow it: the middle of the top is on the
        // cloud's edge, which would be fifteen units lower round its ends alone.
        let hump = polygon("/BE << /S /C /I 1 >> /Path [[20 20] [20 60 80 60 80 20]]");
        let highest = hump
            .expect("a cloud")
            .lines()
            .filter(|line| line.ends_with(" c"))
            .filter_map(|line| line.split(' ').nth(5)?.parse::<f64>().ok())
            .fold(f64::MIN, f64::max);
        assert!((53.0..=55.1).contains(&highest), "{highest}");
    }

    /// The endings of a polyline face the way its path leaves and arrives.
    #[test]
    fn an_ending_faces_along_the_curve_it_ends() {
        let polyline = |entries: &str| {
            drawn(&format!(
                "<< /Subtype /PolyLine /Rect [0 0 100 100] /LE [/Butt /OpenArrow] {entries} >>"
            ))
            .expect("a polyline")
        };
        let endings = |content: &str| -> String {
            content
                .split_once("S\n")
                .expect("the line is stroked")
                .1
                .to_owned()
        };
        // Up from its start and down to its end, as two straight runs are.
        let curved = polyline("/Path [[20 20] [20 60 80 60 80 20]]");
        let straight = polyline("/Vertices [20 20 20 60 80 60 80 20]");
        assert_eq!(endings(&curved), endings(&straight));
        assert!(curved.contains("20 20 m\n20 60 80 60 80 20 c\n"));
        // A control point where the curve starts is no direction.
        let still = polyline("/Path [[20 20] [20 20 20 60 80 20]]");
        let up = polyline("/Vertices [20 20 20 60 80 20]");
        assert_eq!(endings(&still), endings(&up));
    }

    /// What is no path declines the shape: nothing in it, a first element that is
    /// no point, one that is neither a point nor a curve, or not numbers.
    #[test]
    fn a_malformed_path_declines_the_shape() {
        for path in [
            "[]",
            "[[1 2 3 4 5 6]]",
            "[[1 2] [3]]",
            "[[1 2] [3 4 5 6]]",
            "[[1 2] [3 /x]]",
            "[[1 2] 3 4]",
            "[1 2 3 4]",
            "(path)",
        ] {
            let entries = format!("/Path {path} /Vertices [10 10 50 10 10 50]");
            assert_eq!(polygon(&entries), None, "{path}");
            assert_eq!(
                drawn(&format!(
                    "<< /Subtype /Ink /Rect [0 0 100 100] /InkList [[1 2 3 4]] /Path {path} >>"
                )),
                None,
                "{path}"
            );
        }
        // A path that goes nowhere is no outline.
        assert_eq!(polygon("/Path [[10 10] [10 10]]"), None);
    }
}
