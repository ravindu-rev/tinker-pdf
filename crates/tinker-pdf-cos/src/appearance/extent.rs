//! How far a look goes: the `/Rect` of an annotation that is its points is the
//! rectangle that holds what is drawn of it, so it is measured from the drawing.

use crate::lexer::{Lexer, TokenKind};
use crate::pages::Rect;
use crate::warn::WarningSink;

use super::entries::sane;
use super::paint::{unit, Point};
use super::track::cubic;

/// The longest a mitred join may be, in widths of its line, before it is cut
/// square: 8.4.3.5's initial limit, which no look changes.
const MITRE_LIMIT: f64 = 10.0;

/// The least upright rectangle that holds a number of points, while it is
/// gathered.
#[derive(Clone, Copy, Default)]
pub(super) struct Extent(Option<Rect>);

impl Extent {
    /// The extent of `points`.
    pub(super) fn of(points: impl IntoIterator<Item = Point>) -> Self {
        let mut extent = Self::default();
        for point in points {
            extent.add(point);
        }
        extent
    }

    pub(super) fn add(&mut self, (x, y): Point) {
        let held = self.0.unwrap_or(Rect {
            x0: x,
            y0: y,
            x1: x,
            y1: y,
        });
        self.0 = Some(Rect {
            x0: held.x0.min(x),
            y0: held.y0.min(y),
            x1: held.x1.max(x),
            y1: held.y1.max(y),
        });
    }

    /// Everything no more than `across` to either side of `(x, y)` and no more
    /// than `up` over or under it.
    fn round(&mut self, (x, y): Point, across: f64, up: f64) {
        self.add((x - across, y - up));
        self.add((x + across, y + up));
    }

    /// Adds what `other` holds.
    pub(super) fn join(&mut self, other: Self) {
        if let Some(Rect { x0, y0, x1, y1 }) = other.0 {
            self.add((x0, y0));
            self.add((x1, y1));
        }
    }

    /// The same, with `by` more on each side.
    pub(super) fn widened(self, by: f64) -> Self {
        Self(self.0.map(|Rect { x0, y0, x1, y1 }| Rect {
            x0: x0 - by,
            y0: y0 - by,
            x1: x1 + by,
            y1: y1 + by,
        }))
    }

    /// The length of the rectangle's shorter side, or `None` where nothing was
    /// added.
    pub(super) fn shorter(self) -> Option<f64> {
        let Rect { x0, y0, x1, y1 } = self.0?;
        Some((x1 - x0).min(y1 - y0))
    }

    /// The rectangle, which may be no more than a point or a line. `None` where
    /// nothing was added, and for a corner that is not a number a file holds.
    pub(super) fn rect(self) -> Option<Rect> {
        let rect = self.0?;
        [rect.x0, rect.y0, rect.x1, rect.y1]
            .into_iter()
            .all(sane)
            .then_some(rect)
    }
}

/// A piece of a subpath: a straight line, or a curve by way of two control
/// points.
#[derive(Clone, Copy)]
struct Piece {
    from: Point,
    by: Option<(Point, Point)>,
    to: Point,
}

impl Piece {
    /// The direction from `at` to the first of `rest` that is not `at`.
    fn towards(at: Point, rest: [Option<Point>; 3]) -> Option<Point> {
        rest.into_iter()
            .flatten()
            .find_map(|(x, y)| unit(x - at.0, y - at.1))
    }

    /// The directions it leaves its start and arrives at its end by, or `None`
    /// where it is one point.
    fn directions(&self) -> Option<(Point, Point)> {
        let (a, b) = self.by.unzip();
        let leaves = Self::towards(self.from, [a, b, Some(self.to)])?;
        let (x, y) = Self::towards(self.to, [b, a, Some(self.from)])?;
        Some((leaves, (-x, -y)))
    }

    /// Adds to `extent` the points between its ends where it turns back across the
    /// page or up it, and everything `half` away from them that way.
    fn bends(&self, half: f64, extent: &mut Extent) {
        let Some((a, b)) = self.by else { return };
        let curve = [self.from, a, b, self.to];
        for t in turns(curve.map(|point| point.0)) {
            extent.round(cubic(curve, t), half, 0.0);
        }
        for t in turns(curve.map(|point| point.1)) {
            extent.round(cubic(curve, t), 0.0, half);
        }
    }
}

/// Where between its ends one coordinate of a cubic is greatest or least: where
/// its derivative, a quadratic, is zero.
fn turns([p0, p1, p2, p3]: [f64; 4]) -> impl Iterator<Item = f64> {
    let (a, b, c) = (
        p3 - 3.0 * p2 + 3.0 * p1 - p0,
        2.0 * (p2 - 2.0 * p1 + p0),
        p1 - p0,
    );
    let root = (b * b - 4.0 * a * c).sqrt();
    // The two roots by the sum that does not cancel; a derivative that is a line
    // has the second alone.
    let q = -0.5 * (b + if b < 0.0 { -root } else { root });
    [q / a, c / q].into_iter().filter(|t| *t > 0.0 && *t < 1.0)
}

/// A path under construction (8.5.2): its subpaths, and whether each is closed.
#[derive(Default)]
struct Path {
    subpaths: Vec<(Vec<Piece>, bool)>,
    /// Where the current subpath starts, and where the path stands.
    start: Point,
    at: Point,
}

impl Path {
    fn move_to(&mut self, to: Point) {
        self.subpaths.push((Vec::new(), false));
        (self.start, self.at) = (to, to);
    }

    fn piece(&mut self, by: Option<(Point, Point)>, to: Point) {
        let from = self.at;
        if let Some((pieces, _)) = self.subpaths.last_mut() {
            pieces.push(Piece { from, by, to });
        }
        self.at = to;
    }

    fn close(&mut self) {
        if self.at != self.start {
            self.piece(None, self.start);
        }
        if let Some((_, closed)) = self.subpaths.last_mut() {
            *closed = true;
        }
    }

    /// Adds what filling the path covers.
    fn fill(&self, extent: &mut Extent) {
        for piece in self.subpaths.iter().flat_map(|(pieces, _)| pieces) {
            extent.add(piece.from);
            extent.add(piece.to);
            piece.bends(0.0, extent);
        }
    }

    /// Adds what stroking the path with `pen` covers.
    fn stroke(&self, pen: Pen, extent: &mut Extent) {
        for (pieces, closed) in &self.subpaths {
            // The pieces that go somewhere, each with how it leaves and arrives.
            let runs: Vec<(Piece, Point, Point)> = pieces
                .iter()
                .filter_map(|piece| {
                    let (leaves, arrives) = piece.directions()?;
                    Some((*piece, leaves, arrives))
                })
                .collect();
            let (Some(first), Some(last)) = (runs.first(), runs.last()) else {
                // 8.5.3.2: a subpath that goes nowhere is a dot under round caps.
                if let Some(piece) = pieces.first().filter(|_| pen.cap == 1) {
                    extent.round(piece.from, pen.half, pen.half);
                }
                continue;
            };
            for (piece, leaves, arrives) in &runs {
                pen.edge(piece.from, *leaves, extent);
                pen.edge(piece.to, *arrives, extent);
                piece.bends(pen.half, extent);
            }
            for pair in runs.windows(2) {
                if let [(before, _, arrives), (_, leaves, _)] = pair {
                    pen.join(before.to, *arrives, *leaves, extent);
                }
            }
            if *closed {
                pen.join(last.0.to, last.2, first.1, extent);
            } else {
                let (x, y) = first.1;
                pen.end(first.0.from, (-x, -y), extent);
                pen.end(last.0.to, last.2, extent);
            }
        }
    }
}

/// The line a path is stroked with: half its width, its cap (8.4.3.3) and its
/// join (8.4.3.4).
#[derive(Clone, Copy)]
struct Pen {
    half: f64,
    cap: i64,
    join: i64,
}

impl Pen {
    /// The two sides of the line where it passes `at` in the direction `along`.
    fn edge(self, (x, y): Point, along: Point, extent: &mut Extent) {
        let (nx, ny) = (-along.1 * self.half, along.0 * self.half);
        extent.add((x + nx, y + ny));
        extent.add((x - nx, y - ny));
    }

    /// The cap of a subpath that ends at `at`, `out` being the direction out of
    /// it. A butt cap is the line's own edge.
    fn end(self, at: Point, out: Point, extent: &mut Extent) {
        match self.cap {
            1 => extent.round(at, self.half, self.half),
            2 => {
                let past = (at.0 + out.0 * self.half, at.1 + out.1 * self.half);
                self.edge(past, out, extent);
            }
            _ => {}
        }
    }

    /// The join at `at` of a piece that arrives there one way with one that leaves
    /// it another. A beveled one is the two lines' own edges, and so is a mitred
    /// one that would be longer than its limit.
    fn join(self, at: Point, arrives: Point, leaves: Point, extent: &mut Extent) {
        match self.join {
            0 => {
                // Twice the square of the cosine of half the turn.
                let even = 1.0 + arrives.0 * leaves.0 + arrives.1 * leaves.1;
                if 2.0 > MITRE_LIMIT * MITRE_LIMIT * even {
                    return;
                }
                // The tip is on the outside of the turn, along the sum of the two
                // lines' normals.
                let turn = arrives.0 * leaves.1 - arrives.1 * leaves.0;
                let far = if turn > 0.0 { -self.half } else { self.half } / even;
                extent.add((
                    at.0 - far * (arrives.1 + leaves.1),
                    at.1 + far * (arrives.0 + leaves.0),
                ));
            }
            1 => extent.round(at, self.half, self.half),
            _ => {}
        }
    }
}

/// Everything the paths of `content` cover, as they are filled and stroked: its
/// text, a clip and a change of coordinates are passed over, so it is for content
/// whose paths have neither.
pub(super) fn painted(content: &[u8]) -> Extent {
    let mut sink = WarningSink::new();
    let mut lexer = Lexer::new(content);
    let mut numbers: Vec<f64> = Vec::new();
    let mut extent = Extent::default();
    let mut path = Path::default();
    let mut pen = Pen {
        half: 0.5,
        cap: 0,
        join: 0,
    };
    loop {
        let token = lexer.next_token(&mut sink);
        let operator = match token.kind {
            TokenKind::Eof => return extent,
            TokenKind::Int(value) => {
                numbers.push(value as f64);
                continue;
            }
            TokenKind::Real(value) => {
                numbers.push(value);
                continue;
            }
            TokenKind::Unknown => {
                let end = |at: u64| usize::try_from(at).unwrap_or(usize::MAX);
                content
                    .get(end(token.start)..end(token.end))
                    .unwrap_or_default()
            }
            _ => continue,
        };
        let (fills, strokes) = match (operator, numbers.as_slice()) {
            (b"m", &[x, y]) => {
                path.move_to((x, y));
                (false, false)
            }
            (b"l", &[x, y]) => {
                path.piece(None, (x, y));
                (false, false)
            }
            (b"c", &[ax, ay, bx, by, x, y]) => {
                path.piece(Some(((ax, ay), (bx, by))), (x, y));
                (false, false)
            }
            (b"re", &[x, y, width, height]) => {
                path.move_to((x, y));
                path.piece(None, (x + width, y));
                path.piece(None, (x + width, y + height));
                path.piece(None, (x, y + height));
                path.close();
                (false, false)
            }
            (b"h", _) => {
                path.close();
                (false, false)
            }
            (b"w", &[width]) => {
                pen.half = width / 2.0;
                (false, false)
            }
            (b"J", &[cap]) => {
                pen.cap = cap as i64;
                (false, false)
            }
            (b"j", &[join]) => {
                pen.join = join as i64;
                (false, false)
            }
            (b"S", _) => (false, true),
            (b"f" | b"f*", _) => (true, false),
            (b"B" | b"B*", _) => (true, true),
            _ => (false, false),
        };
        numbers.clear();
        if fills {
            path.fill(&mut extent);
        }
        if strokes {
            path.stroke(pen, &mut extent);
        }
        if fills || strokes || operator == b"n" {
            path = Path::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn covered(content: &str) -> Option<[f64; 4]> {
        painted(content.as_bytes())
            .rect()
            .map(|rect| [rect.x0, rect.y0, rect.x1, rect.y1])
    }

    fn near(found: Option<[f64; 4]>, wanted: [f64; 4]) {
        let found = found.expect("it paints something");
        for (found, wanted) in found.iter().zip(wanted) {
            assert!((found - wanted).abs() < 1e-3, "{found} is not {wanted}");
        }
    }

    /// A line's edges are square to it, and its cap is what `J` says.
    #[test]
    fn a_line_covers_its_width_and_its_caps() {
        near(covered("4 w 10 10 m 30 10 l S"), [10.0, 8.0, 30.0, 12.0]);
        near(covered("4 w 1 J 10 10 m 30 10 l S"), [8.0, 8.0, 32.0, 12.0]);
        near(covered("4 w 2 J 10 10 m 30 10 l S"), [8.0, 8.0, 32.0, 12.0]);
        // Three across and four up: a unit of width to each side of it is four
        // fifths across and three fifths up.
        near(covered("2 w 0 0 m 30 40 l S"), [-0.8, -0.6, 30.8, 40.6]);
        // A width of one is the initial one.
        near(covered("0 0 m 0 9 l S"), [-0.5, 0.0, 0.5, 9.0]);
    }

    /// A mitred join goes as far as its two edges meet, on the outside of the
    /// turn, a beveled one no further than the edges, and one longer than the limit
    /// is beveled.
    #[test]
    fn a_join_goes_as_far_as_it_is_drawn() {
        // A right angle upwards and to the left: the outside of the corner is
        // below it and to its right.
        near(
            covered("2 w 0 0 m 10 0 l 10 10 l S"),
            [0.0, -1.0, 11.0, 10.0],
        );
        // An arrowhead whose sides are 30 degrees from its axis: its tip is a
        // width past its point.
        let half = 10.0 * 0.577_350_269_189_625_8;
        near(
            covered(&format!("2 w 0 {half} m 10 0 l 0 -{half} l S")),
            [
                -0.5,
                -half - 0.866_025_403_784,
                12.0,
                half + 0.866_025_403_784,
            ],
        );
        near(
            covered(&format!("2 w 1 j 0 {half} m 10 0 l 0 -{half} l S")),
            [
                -0.5,
                -half - 0.866_025_403_784,
                11.0,
                half + 0.866_025_403_784,
            ],
        );
        near(
            covered(&format!("2 w 2 j 0 {half} m 10 0 l 0 -{half} l S")),
            [
                -0.5,
                -half - 0.866_025_403_784,
                10.5,
                half + 0.866_025_403_784,
            ],
        );
        // A turn right back on itself has no tip.
        near(
            covered("2 w 0 0 m 10 0 l 0 0.1 l S"),
            [-0.01, -1.0, 10.01, 1.1],
        );
    }

    /// A closed path is joined where it closes, and an open one that ends where it
    /// starts is not.
    #[test]
    fn a_closed_path_is_joined_where_it_closes() {
        let square = "0 0 m 10 0 l 10 10 l 0 10 l";
        near(
            covered(&format!("2 w {square} h S")),
            [-1.0, -1.0, 11.0, 11.0],
        );
        near(covered("2 w 0 0 10 10 re S"), [-1.0, -1.0, 11.0, 11.0]);
        near(
            covered(&format!("2 w {square} 0 0 l S")),
            [-1.0, -1.0, 11.0, 11.0],
        );
        near(covered("2 w 0 0 m 10 0 l 10 10 l h S"), {
            // The corner at the origin is half a right angle.
            let tip = 1.0 + std::f64::consts::SQRT_2;
            [-tip, -1.0, 11.0, 10.0 + tip]
        });
    }

    /// A curve goes to where it bends and not to its control points.
    #[test]
    fn a_curve_covers_its_bends() {
        // One hump: at half way it is three quarters of its control points' height.
        near(covered("0 0 m 0 12 20 12 20 0 c f"), [0.0, 0.0, 20.0, 9.0]);
        near(
            covered("2 w 0 0 m 0 12 20 12 20 0 c S"),
            [-1.0, 0.0, 21.0, 10.0],
        );
        // A quarter circle has no bend between its ends.
        near(
            covered("10 0 m 10 5.523 5.523 10 0 10 c f"),
            [0.0, 0.0, 10.0, 10.0],
        );
        // A derivative that is a line: one bend, half way.
        near(covered("0 0 m 5 4 10 4 15 0 c f"), [0.0, 0.0, 15.0, 3.0]);
    }

    /// A dot is one under round caps alone; and a path that is ended covers
    /// nothing.
    #[test]
    fn a_path_that_goes_nowhere_is_a_dot_under_round_caps() {
        near(covered("4 w 1 J 5 5 m 5 5 l S"), [3.0, 3.0, 7.0, 7.0]);
        assert_eq!(covered("4 w 5 5 m 5 5 l S"), None);
        assert_eq!(covered("0 0 10 10 re n"), None);
        assert_eq!(covered(""), None);
    }

    /// What is not a path is passed over: a string that spells operators, a dash,
    /// a colour, the text's own.
    #[test]
    fn text_and_state_are_passed_over() {
        near(
            covered(
                "1 0 0 RG [3 2] 0 d 2 w 0 0 m 10 0 l S BT /F 9 Tf 1 0 0 1 90 90 Tm \
                 (100 100 m 200 200 l S) Tj ET",
            ),
            [0.0, -1.0, 10.0, 1.0],
        );
    }
}
