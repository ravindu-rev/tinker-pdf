//! Paths and the shapes made of them, and how one is painted (8.5):
//! [`Path`], [`PathStyle`] and [`PageBuilder::draw`].
//!
//! # Curves that are not Bézier curves
//!
//! The one curve a content stream has is the cubic Bézier curve (8.5.2.2), so
//! a circle is four of them, a quarter turn each, whose control points stand
//! [`QUARTER_ARC`] of the radius along the tangents at its ends. Each meets
//! the circle at its ends and in its middle, and is nowhere further from it
//! than three ten-thousandths of the radius. An ellipse is a circle with a
//! radius for each axis. An arc is cut into equal pieces of a quarter turn at
//! the most, and the control points of a piece of angle θ stand
//! `4 / 3 × tan(θ / 4)` along, which is [`QUARTER_ARC`] for a quarter turn.
//!
//! Angles are in degrees and turn from the x axis towards the y axis:
//! anticlockwise on a page, whose y axis points up. The sines and tangents
//! are `tinker-pdf-math`'s, so a shape is the same operators on every target.

use super::{DeviceSpace, PageBuilder};
use crate::write::{write_own_real, written_real};

/// How far along its tangent the control points of a quarter of a circle
/// stand, for a radius of one: `4 / 3 × (√2 − 1)`.
///
/// The corner of a card, rounded over ten units of each side:
///
/// ```
/// use tinker_pdf_cos::{Path, QUARTER_ARC};
///
/// let ([x, y], radius) = ([100.0, 60.0], 10.0);
/// let near = radius * (1.0 - QUARTER_ARC); // How far the control points are from the corner.
/// let card = Path::new()
///     .move_to([0.0, y])
///     .line_to([x - radius, y])
///     .curve_to([x - near, y], [x, y - near], [x, y - radius])
///     .line_to([x, 0.0]);
/// assert!(!card.is_empty());
///
/// // Halfway round it is as far from the middle of the turn as at its ends, to a thousandth.
/// let halfway = ((x - radius) + 3.0 * (x - near) + 3.0 * x + x) / 8.0;
/// let distance = (halfway - (x - radius)) * f64::sqrt(2.0);
/// assert!((distance - radius).abs() < radius / 1000.0);
/// ```
pub const QUARTER_ARC: f64 = 0.552_284_749_830_793_5;

/// The most waves a [`Path::zigzag`] is drawn with.
const MAX_WAVES: f64 = 65_536.0;

/// A path (8.5.2): straight lines and curves, by themselves or as the shapes
/// they are pieces of, for [`PageBuilder::draw`] to paint.
///
/// Each call adds to the path and hands it back, so that a drawing in one
/// colour is one path however many shapes it has. A point is its x and its y
/// in the space the path is painted in.
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, Path, PathStyle, Stroke};
///
/// let target = Path::new()
///     .circle([100.0, 100.0], 40.0)
///     .line([50.0, 100.0], [150.0, 100.0])
///     .line([100.0, 50.0], [100.0, 150.0]);
/// let hairline = PathStyle::stroked(Stroke::of_width(0.25));
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(200.0, 200.0, |page| assert!(page.draw(&target, &hairline)));
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    segments: Vec<Segment>,
}

/// One path construction operator (Table 59) and its operands.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Segment {
    /// `m`.
    Move([f64; 2]),
    /// `l`.
    Line([f64; 2]),
    /// `c`.
    Curve([f64; 2], [f64; 2], [f64; 2]),
    /// `re`: a corner, and the opposite one from it.
    Rectangle([f64; 2], [f64; 2]),
    /// `h`.
    Close,
}

impl Segment {
    fn operands(&self) -> Vec<f64> {
        match self {
            Segment::Move(to) | Segment::Line(to) => to.to_vec(),
            Segment::Curve(one, two, to) => [*one, *two, *to].concat(),
            Segment::Rectangle(corner, size) => [*corner, *size].concat(),
            Segment::Close => Vec::new(),
        }
    }

    fn operator(&self) -> &'static [u8] {
        match self {
            Segment::Move(_) => b"m",
            Segment::Line(_) => b"l",
            Segment::Curve(..) => b"c",
            Segment::Rectangle(..) => b"re",
            Segment::Close => b"h",
        }
    }
}

impl Path {
    /// A path with nothing in it.
    #[must_use]
    pub fn new() -> Path {
        Path::default()
    }

    /// Whether nothing has been added.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// Starts a subpath at `to`: the `m` operator.
    ///
    /// A leaf: up one side of it, and down the other to where it began.
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, Fill, Path, PathStyle};
    /// let leaf = Path::new()
    ///     .move_to([50.0, 10.0])
    ///     .curve_to([10.0, 40.0], [30.0, 80.0], [50.0, 90.0])
    ///     .curve_to([70.0, 80.0], [90.0, 40.0], [50.0, 10.0])
    ///     .close();
    /// # let mut builder = DocumentBuilder::new();
    /// builder.add_page(100.0, 100.0, |page| {
    ///     assert!(page.draw(&leaf, &PathStyle::filled(Fill::of_color([0.2, 0.5, 0.2]))));
    /// });
    /// # let doc = CosDocument::open(builder.finish())?;
    /// # let page = pages::at(&doc, 0).ok_or("no page")?;
    /// # let content = String::from_utf8(pages::content_bytes(&doc, &page))?;
    /// # assert!(content.contains("10 40 30 80 50 90 c"), "{content}");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn move_to(self, to: [f64; 2]) -> Path {
        self.with(Segment::Move(to))
    }

    /// A straight line from where the path is to `to`: the `l` operator. A
    /// path that is nowhere yet starts at `to`.
    #[must_use]
    pub fn line_to(self, to: [f64; 2]) -> Path {
        let segment = if self.is_empty() {
            Segment::Move(to)
        } else {
            Segment::Line(to)
        };
        self.with(segment)
    }

    /// A cubic Bézier curve from where the path is to `to`, drawn towards
    /// `one` where it starts and from `two` where it ends: the `c` operator. A
    /// path that is nowhere yet starts at `one`.
    #[must_use]
    pub fn curve_to(self, one: [f64; 2], two: [f64; 2], to: [f64; 2]) -> Path {
        let path = if self.is_empty() {
            self.move_to(one)
        } else {
            self
        };
        path.with(Segment::Curve(one, two, to))
    }

    /// A straight line back to where the subpath started, its two ends
    /// joined: the `h` operator. Nothing on a path that is nowhere.
    #[must_use]
    pub fn close(self) -> Path {
        if self.is_empty() {
            self
        } else {
            self.with(Segment::Close)
        }
    }

    /// A straight line.
    ///
    /// The axes of a graph, in one path, and what they are pieces of:
    ///
    /// ```
    /// # use tinker_pdf_cos::Path;
    /// let axes = Path::new().line([20.0, 20.0], [180.0, 20.0]).line([20.0, 20.0], [20.0, 90.0]);
    /// let by_hand = Path::new()
    ///     .move_to([20.0, 20.0])
    ///     .line_to([180.0, 20.0])
    ///     .move_to([20.0, 20.0])
    ///     .line_to([20.0, 90.0]);
    /// assert_eq!(axes, by_hand);
    /// ```
    #[must_use]
    pub fn line(self, from: [f64; 2], to: [f64; 2]) -> Path {
        self.polyline(&[from, to])
    }

    /// Straight lines from each of `points` to the next.
    ///
    /// The line of a graph, and the ground below it, which goes back along the axis:
    ///
    /// ```
    /// # use tinker_pdf_cos::Path;
    /// let points = [[20.0, 30.0], [60.0, 70.0], [100.0, 50.0], [140.0, 80.0]];
    /// let line = Path::new().polyline(&points);
    /// let ground =
    ///     Path::new().polyline(&points).line_to([140.0, 20.0]).line_to([20.0, 20.0]).close();
    /// assert_ne!(line, ground);
    /// assert!(Path::new().polyline(&[]).is_empty(), "nothing was measured");
    /// ```
    #[must_use]
    pub fn polyline(mut self, points: &[[f64; 2]]) -> Path {
        for (at, point) in points.iter().enumerate() {
            self.segments.push(if at == 0 {
                Segment::Move(*point)
            } else {
                Segment::Line(*point)
            });
        }
        self
    }

    /// Straight lines from each of `points` to the next, and from the last
    /// back to the first.
    ///
    /// The head of an arrow at the end of a line that goes to the right:
    ///
    /// ```
    /// # use tinker_pdf_cos::Path;
    /// let [x, y] = [150.0, 50.0];
    /// let head = Path::new().polygon(&[[x, y], [x - 12.0, y + 5.0], [x - 12.0, y - 5.0]]);
    /// let lines = Path::new().polyline(&[[x, y], [x - 12.0, y + 5.0], [x - 12.0, y - 5.0]]);
    /// assert_eq!(head, lines.close());
    /// ```
    #[must_use]
    pub fn polygon(self, points: &[[f64; 2]]) -> Path {
        if points.is_empty() {
            self
        } else {
            self.polyline(points).with(Segment::Close)
        }
    }

    /// A rectangle with its lower left corner at `(x, y)`: the `re` operator.
    ///
    /// A bar chart, in one path since all of it is of one colour:
    ///
    /// ```
    /// # use tinker_pdf_cos::Path;
    /// let bars =
    ///     [30.0, 55.0, 42.0].iter().enumerate().fold(Path::new(), |path, (place, height)| {
    ///         path.rectangle(20.0 + 30.0 * place as f64, 20.0, 20.0, *height)
    ///     });
    /// let first = Path::new().rectangle(20.0, 20.0, 20.0, 30.0);
    /// assert_eq!(bars, first.rectangle(50.0, 20.0, 20.0, 55.0).rectangle(80.0, 20.0, 20.0, 42.0));
    /// ```
    #[must_use]
    pub fn rectangle(self, x: f64, y: f64, width: f64, height: f64) -> Path {
        self.with(Segment::Rectangle([x, y], [width, height]))
    }

    /// A circle.
    #[must_use]
    pub fn circle(self, center: [f64; 2], radius: f64) -> Path {
        self.ellipse(center, [radius, radius])
    }

    /// An ellipse whose axes are the page's, `radii` along each: four curves
    /// from its right, anticlockwise, and closed.
    ///
    /// A planet and the ring round it, as wide as three of it:
    ///
    /// ```
    /// # use tinker_pdf_cos::Path;
    /// let (middle, radius) = ([100.0, 50.0], 20.0);
    /// let planet = Path::new().circle(middle, radius);
    /// assert_eq!(planet, Path::new().ellipse(middle, [radius, radius]));
    ///
    /// let ringed = planet.clone().ellipse(middle, [3.0 * radius, 0.4 * radius]);
    /// assert_ne!(ringed, planet);
    /// ```
    #[must_use]
    pub fn ellipse(self, center: [f64; 2], radii: [f64; 2]) -> Path {
        self.arc(center, radii, 0.0, 360.0).close()
    }

    /// Part of an ellipse, from the angle `start` round by `sweep` degrees,
    /// clockwise where that is negative, and at most once round.
    ///
    /// On an ellipse that is no circle the angles are those of the circle it
    /// is stretched from: 45° is half way round its quarter, and not where a
    /// line at 45° crosses it.
    ///
    /// The scale of a gauge, open at its foot, with a thick line over the part that is reached:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, LineCap, Path, PathStyle, Stroke};
    /// let (middle, radii) = ([50.0, 50.0], [40.0, 40.0]);
    /// let scale = |part: f64| Path::new().arc(middle, radii, 225.0, -270.0 * part);
    /// let reached = Stroke { cap: LineCap::Round, ..Stroke::of_width(6.0) };
    /// # let mut builder = DocumentBuilder::new();
    /// builder.add_page(100.0, 100.0, |page| {
    ///     assert!(page.draw(&scale(1.0), &PathStyle::stroked(Stroke::of_width(0.5))));
    ///     assert!(page.draw(&scale(0.6), &PathStyle::stroked(reached)));
    /// });
    /// ```
    #[must_use]
    pub fn arc(self, center: [f64; 2], radii: [f64; 2], start: f64, sweep: f64) -> Path {
        let from = Turn::of(start);
        self.move_to(from.on(center, radii))
            .round(center, radii, start, sweep)
    }

    /// A sector: from the centre out to the ellipse at the angle `start`,
    /// round it by `sweep` degrees as [`Path::arc`] goes, and back. Once round
    /// or more is the ellipse, with no line to its centre.
    ///
    /// A pie of three parts, each begun where the one before it ends:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, Fill, Path, PathStyle};
    /// let parts = [(0.5, [0.8, 0.2, 0.2]), (0.3, [0.2, 0.6, 0.3]), (0.2, [0.2, 0.3, 0.7])];
    /// # let mut builder = DocumentBuilder::new();
    /// builder.add_page(100.0, 100.0, |page| {
    ///     let mut start = 90.0;
    ///     for (part, color) in parts {
    ///         let piece = Path::new().sector([50.0, 50.0], [40.0, 40.0], start, -360.0 * part);
    ///         assert!(page.draw(&piece, &PathStyle::filled(Fill::of_color(color))));
    ///         start -= 360.0 * part;
    ///     }
    /// });
    /// # let doc = CosDocument::open(builder.finish())?;
    /// # let page = pages::at(&doc, 0).ok_or("no page")?;
    /// # let content = String::from_utf8(pages::content_bytes(&doc, &page))?;
    /// # assert_eq!(content.matches(" m\n").count(), 3, "{content}");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn sector(self, center: [f64; 2], radii: [f64; 2], start: f64, sweep: f64) -> Path {
        if sweep.abs() >= 360.0 {
            return self.arc(center, radii, start, sweep).close();
        }
        let from = Turn::of(start);
        self.move_to(center)
            .line_to(from.on(center, radii))
            .round(center, radii, start, sweep)
            .close()
    }

    /// A cubic Bézier curve from `from` to `to`, with its two control points.
    #[must_use]
    pub fn curve(self, from: [f64; 2], one: [f64; 2], two: [f64; 2], to: [f64; 2]) -> Path {
        self.move_to(from).curve_to(one, two, to)
    }

    /// A quadratic Bézier curve from `from` to `to` with its one control
    /// point, as the cubic curve that is the same curve.
    ///
    /// An outline of a TrueType font's, whose curves have one control point, beside the same curve
    /// with two:
    ///
    /// ```
    /// # use tinker_pdf_cos::Path;
    /// let bow = Path::new().quadratic([0.0, 0.0], [30.0, 60.0], [60.0, 0.0]);
    /// let cubic = Path::new().curve([0.0, 0.0], [20.0, 40.0], [40.0, 40.0], [60.0, 0.0]);
    /// assert_eq!(bow, cubic);
    /// ```
    #[must_use]
    pub fn quadratic(self, from: [f64; 2], control: [f64; 2], to: [f64; 2]) -> Path {
        let towards = |end: [f64; 2]| {
            let along =
                |axis: fn([f64; 2]) -> f64| axis(end) + (axis(control) - axis(end)) * 2.0 / 3.0;
            [along(|[x, _]| x), along(|[_, y]| y)]
        };
        self.curve(from, towards(from), towards(to), to)
    }

    /// A zigzag from `from` to `to` that reaches `height` to its left and as
    /// far to its right: a whole number of waves, each as near four heights
    /// long as makes one, so that its lines are at about 45° to the way it
    /// goes, and 65 536 of them at the most. No height, or no way to go, is a
    /// straight line.
    ///
    /// The line under a word that is not in the dictionary:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, Path, PathStyle, Stroke};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// let waves = Path::new().zigzag([20.0, 37.0], [54.0, 37.0], 1.0);
    /// let red = Stroke { color: Some([0.9, 0.1, 0.1]), ..Stroke::of_width(0.5) };
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.text(b"F", 12.0, 20.0, 40.0, "harbuor");
    ///     assert!(page.draw(&waves, &PathStyle::stroked(red)));
    /// });
    /// assert_ne!(waves, Path::new().line([20.0, 37.0], [54.0, 37.0]));
    /// ```
    #[must_use]
    pub fn zigzag(self, from: [f64; 2], to: [f64; 2], height: f64) -> Path {
        if !height.is_finite() {
            // Kept in the path, for the page to refuse.
            return self.move_to([height; 2]);
        }
        let along = [to[0] - from[0], to[1] - from[1]];
        let length = (along[0] * along[0] + along[1] * along[1]).sqrt();
        if height == 0.0 || length == 0.0 {
            return self.line(from, to);
        }
        let waves = (length / (4.0 * height.abs()))
            .round()
            .clamp(1.0, MAX_WAVES);
        // A left turn from the way it goes, `height` long.
        let left = [-along[1] / length * height, along[0] / length * height];
        let mut path = self.move_to(from);
        // Within the cap, so exact.
        for at in 0..waves as u32 {
            for (part, side) in [(0.25, 1.0), (0.75, -1.0)] {
                let share = (f64::from(at) + part) / waves;
                path = path.with(Segment::Line([
                    from[0] + along[0] * share + left[0] * side,
                    from[1] + along[1] * share + left[1] * side,
                ]));
            }
        }
        path.with(Segment::Line(to))
    }

    /// The curves of [`Path::arc`], from where the path is.
    fn round(mut self, center: [f64; 2], radii: [f64; 2], start: f64, sweep: f64) -> Path {
        if sweep.is_nan() {
            // Kept in the path, for the page to refuse.
            return self.move_to([sweep; 2]);
        }
        let sweep = sweep.clamp(-360.0, 360.0);
        if sweep == 0.0 {
            return self;
        }
        let pieces = (sweep.abs() / 90.0).ceil();
        let piece = sweep / pieces;
        let along = if piece.abs() == 90.0 {
            QUARTER_ARC.copysign(piece)
        } else {
            4.0 / 3.0 * tinker_pdf_math::tan(tinker_pdf_math::to_radians(piece / 4.0))
        };
        let mut from = Turn::of(start);
        // Four at the most.
        for at in 1..=pieces as u32 {
            let to = Turn::of(start + piece * f64::from(at));
            self.segments.push(Segment::Curve(
                from.beyond(along).on(center, radii),
                to.beyond(-along).on(center, radii),
                to.on(center, radii),
            ));
            from = to;
        }
        self
    }

    fn with(mut self, segment: Segment) -> Path {
        self.segments.push(segment);
        self
    }

    /// The path's operators, or `None` where one of its numbers is no number
    /// a file can state (7.3.3).
    fn operators(&self) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        for segment in &self.segments {
            let operands = segment.operands();
            if operands.iter().any(|value| !value.is_finite()) {
                return None;
            }
            for value in operands {
                write_own_real(&mut out, value);
                out.push(b' ');
            }
            out.extend_from_slice(segment.operator());
            out.push(b'\n');
        }
        Some(out)
    }
}

/// A point of the unit circle, or one on the tangent at it.
#[derive(Clone, Copy)]
struct Turn {
    cos: f64,
    sin: f64,
}

impl Turn {
    /// The point at `degrees`, exact at each quarter turn.
    fn of(degrees: f64) -> Turn {
        let turned = degrees.rem_euclid(360.0);
        let quarters = (turned / 90.0).floor();
        let angle = tinker_pdf_math::to_radians(turned - quarters * 90.0);
        let (cos, sin) = if angle == 0.0 {
            (1.0, 0.0)
        } else {
            (tinker_pdf_math::cos(angle), tinker_pdf_math::sin(angle))
        };
        match quarters as u32 {
            1 => Turn {
                cos: -sin,
                sin: cos,
            },
            2 => Turn {
                cos: -cos,
                sin: -sin,
            },
            3 => Turn {
                cos: sin,
                sin: -cos,
            },
            _ => Turn { cos, sin },
        }
    }

    /// `along` further on the tangent.
    fn beyond(self, along: f64) -> Turn {
        Turn {
            cos: self.cos - along * self.sin,
            sin: self.sin + along * self.cos,
        }
    }

    /// The point where the circle is stretched to `radii` about `center`.
    fn on(self, center: [f64; 2], radii: [f64; 2]) -> [f64; 2] {
        [
            center[0] + radii[0] * self.cos,
            center[1] + radii[1] * self.sin,
        ]
    }
}

/// How [`PageBuilder::draw`] paints a path: its inside filled, its line
/// stroked, or the first and then the second.
///
/// Three cards: one with a ground and a line round it, one of the ground alone and one of the
/// line:
///
/// ```
/// # use tinker_pdf_cos::{pages, CosDocument};
/// use tinker_pdf_cos::{DocumentBuilder, Fill, Path, PathStyle, Stroke};
///
/// let (ground, line) = (Fill::of_color([0.95, 0.95, 0.8]), Stroke::of_width(1.0));
/// let both = PathStyle { fill: Some(ground), stroke: Some(line.clone()) };
/// let styles = [both, PathStyle::filled(ground), PathStyle::stroked(line)];
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(200.0, 100.0, |page| {
///     for (style, x) in styles.iter().zip([10.0, 75.0, 140.0]) {
///         assert!(page.draw(&Path::new().rectangle(x, 20.0, 50.0, 60.0), style));
///     }
/// });
/// # let doc = CosDocument::open(builder.finish())?;
/// # let page = pages::at(&doc, 0).ok_or("no page")?;
/// # let content = String::from_utf8(pages::content_bytes(&doc, &page))?;
/// # let painted: Vec<&str> =
/// #     content.lines().filter(|line| ["B", "f", "S"].contains(line)).collect();
/// # assert_eq!(painted, ["B", "f", "S"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PathStyle {
    /// The line along it, or `None` for none.
    pub stroke: Option<Stroke>,
    /// Its inside, or `None` to leave it as it is.
    pub fill: Option<Fill>,
}

impl PathStyle {
    /// A line along the path, its inside left as it is.
    #[must_use]
    pub fn stroked(stroke: Stroke) -> PathStyle {
        PathStyle {
            stroke: Some(stroke),
            fill: None,
        }
    }

    /// Its inside filled, with no line round it.
    #[must_use]
    pub fn filled(fill: Fill) -> PathStyle {
        PathStyle {
            stroke: None,
            fill: Some(fill),
        }
    }
}

/// The line along a path (8.4.3).
///
/// All of it is stated each time a path is drawn, so a line is what this says
/// whatever the page's content set before.
///
/// A line of dots, which are dashes of no length with round ends, and lines that there are none
/// of:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, LineCap, LineJoin, Path, PathStyle, Stroke};
///
/// let dots = Stroke {
///     color: Some([0.1, 0.2, 0.7]),
///     cap: LineCap::Round,
///     join: LineJoin::Round,
///     dashes: vec![0.0, 5.0],
///     ..Stroke::of_width(2.5)
/// };
/// let way = Path::new().polyline(&[[20.0, 20.0], [100.0, 80.0], [180.0, 20.0]]);
/// # let mut builder = DocumentBuilder::new();
/// builder.add_page(200.0, 100.0, |page| {
///     assert!(page.draw(&way, &PathStyle::stroked(dots.clone())));
///     let nothing = Stroke { dashes: vec![0.0], ..dots };
///     assert!(!page.draw(&way, &PathStyle::stroked(nothing)));
///     assert!(!page.draw(&way, &PathStyle::stroked(Stroke::of_width(-1.0))));
/// });
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    /// How wide it is, in the units of the space the path is drawn in. Zero is
    /// the thinnest line a device draws (8.4.3.2).
    pub width: f64,
    /// Its colour, as red, green and blue from zero to one, or `None` for the
    /// stroking colour in force.
    pub color: Option<[f64; 3]>,
    /// How an open end is finished.
    pub cap: LineCap,
    /// How a corner is.
    pub join: LineJoin,
    /// How far a mitred corner may reach, over the line's width: one that
    /// would reach further is cut off (8.4.3.5). At least 1.
    pub miter_limit: f64,
    /// The lengths of the dashes and the gaps by turns (8.4.3.6), or nothing
    /// for a line without gaps.
    pub dashes: Vec<f64>,
    /// How far into the dashes the line starts.
    pub dash_phase: f64,
}

impl Default for Stroke {
    /// The line of a page's initial graphics state (Table 51), a unit wide.
    fn default() -> Stroke {
        Stroke {
            width: 1.0,
            color: None,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter_limit: 10.0,
            dashes: Vec::new(),
            dash_phase: 0.0,
        }
    }
}

impl Stroke {
    /// The default line, `width` wide.
    #[must_use]
    pub fn of_width(width: f64) -> Stroke {
        Stroke {
            width,
            ..Stroke::default()
        }
    }

    /// The operators that set it, or `None` for a line there is none of: a
    /// width below zero, a miter limit below one, or dashes that are all gaps
    /// (8.4.3), each as the file would state it.
    fn operators(&self) -> Option<Vec<u8>> {
        let length = |value: f64| value.is_finite() && value >= 0.0;
        let gaps = |dashes: &[f64]| dashes.iter().all(|dash| written_real(*dash) <= 0.0);
        let drawn = length(self.width)
            && self.miter_limit.is_finite()
            && written_real(self.miter_limit) >= 1.0
            && self.dash_phase.is_finite()
            && self.dashes.iter().all(|dash| length(*dash))
            && (self.dashes.is_empty() || !gaps(&self.dashes));
        if !drawn {
            return None;
        }
        let mut out = Vec::new();
        write_own_real(&mut out, self.width);
        out.extend_from_slice(b" w ");
        out.extend_from_slice(self.cap.operand());
        out.extend_from_slice(b" J ");
        out.extend_from_slice(self.join.operand());
        out.extend_from_slice(b" j ");
        write_own_real(&mut out, self.miter_limit);
        out.extend_from_slice(b" M [");
        for (at, dash) in self.dashes.iter().enumerate() {
            if at > 0 {
                out.push(b' ');
            }
            write_own_real(&mut out, *dash);
        }
        out.extend_from_slice(b"] ");
        write_own_real(&mut out, self.dash_phase);
        out.extend_from_slice(b" d\n");
        Some(out)
    }
}

/// The inside of a path (8.5.3.3).
///
/// A frame: the smaller of two rectangles is a hole in the larger one.
///
/// ```
/// use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, Fill, Path, PathStyle};
///
/// let frame = Path::new().rectangle(10.0, 10.0, 180.0, 80.0).rectangle(20.0, 20.0, 160.0, 60.0);
/// let with_a_hole = Fill { even_odd: true, ..Fill::of_color([0.4, 0.3, 0.2]) };
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(200.0, 100.0, |page| {
///     assert!(page.draw(&frame, &PathStyle::filled(with_a_hole)));
/// });
/// let doc = CosDocument::open(builder.finish())?;
/// let page = pages::at(&doc, 0).ok_or("no page")?;
/// let content = String::from_utf8(pages::content_bytes(&doc, &page))?;
/// assert!(content.contains("f*"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fill {
    /// Its colour, as red, green and blue from zero to one, or `None` for the
    /// non-stroking colour in force.
    pub color: Option<[f64; 3]>,
    /// Whether a point is inside where a line from it crosses the path an odd
    /// number of times (8.5.3.3.3), so that a shape inside another is a hole
    /// in it; otherwise by which way the path winds round it (8.5.3.3.2).
    pub even_odd: bool,
}

impl Fill {
    /// Red, green and blue from zero to one.
    #[must_use]
    pub fn of_color(color: [f64; 3]) -> Fill {
        Fill {
            color: Some(color),
            even_odd: false,
        }
    }
}

/// How a stroke's ends are finished (8.4.3.3, Table 54).
///
/// How far a line reaches past its end, by what a page's content says of it (`2 J`):
///
/// ```
/// use tinker_pdf_cos::LineCap;
///
/// let beyond = |cap: LineCap, width: f64| match cap {
///     LineCap::Butt => 0.0,
///     LineCap::Round | LineCap::Square => width / 2.0,
/// };
/// assert_eq!(beyond(LineCap::from_operand(2.0), 6.0), 3.0);
/// assert_eq!(beyond(LineCap::from_operand(7.0), 6.0), 0.0); // There is no seventh.
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineCap {
    /// 0: cut off square at the endpoint.
    #[default]
    Butt,
    /// 1: a semicircle beyond the endpoint.
    Round,
    /// 2: a square extending half the width beyond.
    Square,
}

impl LineCap {
    /// Reads the operand of `J`. Anything else is the default (8.4.3.3).
    #[must_use]
    pub fn from_operand(value: f64) -> LineCap {
        match value as i64 {
            1 => LineCap::Round,
            2 => LineCap::Square,
            _ => LineCap::Butt,
        }
    }

    fn operand(self) -> &'static [u8] {
        match self {
            LineCap::Butt => b"0",
            LineCap::Round => b"1",
            LineCap::Square => b"2",
        }
    }
}

/// How a stroke's corners are finished (8.4.3.4, Table 55).
///
/// The pen of another program, by what a page's content says of its corners (`1 j`):
///
/// ```
/// use tinker_pdf_cos::LineJoin;
///
/// let svg = |join: LineJoin| match join {
///     LineJoin::Miter => "miter",
///     LineJoin::Round => "round",
///     LineJoin::Bevel => "bevel",
/// };
/// assert_eq!(svg(LineJoin::from_operand(1.0)), "round");
/// assert_eq!(svg(LineJoin::default()), "miter");
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineJoin {
    /// 0: extended to a point, unless the miter limit is exceeded.
    #[default]
    Miter,
    /// 1: rounded.
    Round,
    /// 2: cut off square.
    Bevel,
}

impl LineJoin {
    /// Reads the operand of `j`. Anything else is the default (8.4.3.4).
    #[must_use]
    pub fn from_operand(value: f64) -> LineJoin {
        match value as i64 {
            1 => LineJoin::Round,
            2 => LineJoin::Bevel,
            _ => LineJoin::Miter,
        }
    }

    fn operand(self) -> &'static [u8] {
        match self {
            LineJoin::Miter => b"0",
            LineJoin::Round => b"1",
            LineJoin::Bevel => b"2",
        }
    }
}

impl PageBuilder {
    /// Paints `path` as `style` says, under the transform and the graphics
    /// state in force, which it leaves as they were: a transparency set with
    /// [`PageBuilder::set_ext_gstate`] applies to it, and a colour `style`
    /// leaves out is the one set before.
    ///
    /// Returns false, painting nothing, for a path with nothing in it, a style
    /// with neither a stroke nor a fill, a number that is not finite, a line
    /// there is none of (a width below zero, a miter limit below one, dashes
    /// that are all gaps), or a colour an [`super::ArchivalProfile`] refuses
    /// ([`PageBuilder::set_fill_rgb`]).
    ///
    /// A colour that is set before, for a drawing that says none, and a path that nothing was put
    /// into:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, Fill, Path, PathStyle};
    /// # let mut builder = DocumentBuilder::new();
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.set_fill_rgb(0.8, 0.1, 0.1);
    ///     let dot = Path::new().circle([100.0, 50.0], 4.0);
    ///     assert!(page.draw(&dot, &PathStyle::filled(Fill::default())));
    ///     assert!(!page.draw(&Path::new(), &PathStyle::filled(Fill::default())));
    /// });
    /// ```
    pub fn draw(&mut self, path: &Path, style: &PathStyle) -> bool {
        let paint: &[u8] = match (&style.fill, &style.stroke) {
            (None, None) => return false,
            (None, Some(_)) => b"S",
            (Some(fill), None) if fill.even_odd => b"f*",
            (Some(_), None) => b"f",
            (Some(fill), Some(_)) if fill.even_odd => b"B*",
            (Some(_), Some(_)) => b"B",
        };
        let colors = [
            style.fill.and_then(|fill| fill.color),
            style.stroke.as_ref().and_then(|stroke| stroke.color),
        ];
        if path.is_empty() || colors.iter().flatten().flatten().any(|c| !c.is_finite()) {
            return false;
        }
        let Some(construction) = path.operators() else {
            return false;
        };
        let line = match &style.stroke {
            Some(stroke) => match stroke.operators() {
                Some(line) => line,
                None => return false,
            },
            None => Vec::new(),
        };
        if colors.iter().any(Option::is_some) && self.refuses_device_space(DeviceSpace::Rgb) {
            return false;
        }
        self.content.extend_from_slice(b"q\n");
        for (color, operator) in colors.iter().zip(["rg", "RG"]) {
            if let Some(color) = color {
                for component in color {
                    write_own_real(&mut self.content, component.clamp(0.0, 1.0));
                    self.content.push(b' ');
                }
                self.content.extend_from_slice(operator.as_bytes());
                self.content.push(b'\n');
            }
        }
        self.content.extend_from_slice(&line);
        self.content.extend_from_slice(&construction);
        self.content.extend_from_slice(paint);
        self.content.extend_from_slice(b"\nQ\n");
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both ways of finding a quarter's control points are one.
    #[test]
    fn the_constant_is_a_quarter_turns() {
        for tangent in [
            2f64.sqrt() - 1.0,
            tinker_pdf_math::tan(core::f64::consts::FRAC_PI_8),
        ] {
            assert!((QUARTER_ARC - 4.0 / 3.0 * tangent).abs() < 1e-15);
        }
    }

    /// A quarter turn is exact whichever way round, and any other angle is
    /// where it is however many turns are added to it.
    #[test]
    fn a_turn_is_exact_at_the_quarters() {
        for (degrees, cos, sin) in [
            (0.0, 1.0, 0.0),
            (90.0, 0.0, 1.0),
            (-180.0, -1.0, 0.0),
            (270.0, 0.0, -1.0),
            (720.0, 1.0, 0.0),
        ] {
            let turn = Turn::of(degrees);
            assert_eq!((turn.cos, turn.sin), (cos, sin), "{degrees}");
        }
        let (one, other) = (Turn::of(30.0), Turn::of(-690.0));
        assert!((one.sin - 0.5).abs() < 1e-15);
        assert_eq!((one.cos, one.sin), (other.cos, other.sin));
    }

    /// A path that has not started has no operator that needs a current point
    /// (8.5.2.1).
    #[test]
    fn a_path_starts_with_a_point() {
        let path = |path: Path| {
            let operators = path.operators().expect("finite");
            String::from_utf8(operators).expect("ASCII")
        };
        assert_eq!(path(Path::new().close()), "");
        assert_eq!(path(Path::new().line_to([1.0, 2.0])), "1 2 m\n");
        let curve = Path::new().curve_to([1.0, 2.0], [3.0, 4.0], [5.0, 6.0]);
        assert_eq!(path(curve), "1 2 m\n1 2 3 4 5 6 c\n");
        assert_eq!(path(Path::new().polygon(&[])), "");
        assert!(Path::new().line_to([f64::NAN, 0.0]).operators().is_none());
        // Nobody states a number worked out closer than to a millionth.
        let third = Path::new().line_to([1.0 / 3.0, 100.0 / 3.0]);
        assert_eq!(path(third), "0.333333 33.333333 m\n");
        // An arc of no sweep is the point it starts at.
        let none = Path::new().arc([0.0, 0.0], [1.0, 1.0], 90.0, 0.0);
        assert_eq!(path(none), "0 1 m\n");
        for lost in [
            Path::new().arc([0.0, 0.0], [1.0, 1.0], f64::INFINITY, 10.0),
            Path::new().arc([0.0, 0.0], [1.0, 1.0], 0.0, f64::NAN),
            Path::new().zigzag([0.0, 0.0], [9.0, 0.0], f64::NAN),
            Path::new().zigzag([0.0, 0.0], [f64::INFINITY, 0.0], 1.0),
        ] {
            assert!(lost.operators().is_none(), "{lost:?}");
        }
    }
}
