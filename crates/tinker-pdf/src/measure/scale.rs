//! What is measured on a scale drawing (ISO 32000-1 12.9): a distance, an area, an angle,
//! a slope and a change along an axis, by its [`RectilinearMeasure`], and the text that
//! the measure's number formats make of it.
//!
//! Feature documentation: `docs/features/editing.md`.
//!
//! What is measured is turned into the unit of the measure's `/X` first, along each axis
//! by that axis's own factor (Table 262), so a drawing whose axes differ is measured as
//! what it shows and not as it is drawn.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::f64::consts::PI;

use tinker_pdf_content::PathSegment;
use tinker_pdf_cos::{limits, Dict, Object, Resolve};

use super::{
    numbers, FractionStyle, Holder, Measure, Measured, NumberFormat, RectilinearMeasure, UnitPlace,
    Viewport, MAX_MEASURE_BYTES,
};
use crate::annotations::{self, Annotation, AnnotationKind, AnnotationPayload};
use crate::copies::{followed, value, Copies};
use crate::Page;

type Point = (f64, f64);

/// Which way a measure's axes run on the page: right-handed ones, turned
/// counter-clockwise from the page's own by quarter turns. A viewport's box says it, by
/// the corner it gives first (Table 260).
///
/// ```
/// # use tinker_pdf::measure::{Axes, Viewport};
/// // A drawing that lies on its side, whose lower left corner is at the upper left of the page.
/// let turned = Viewport::new([0.0, 288.0, 288.0, 0.0]);
/// assert_eq!(turned.axes(), Axes::ThreeQuarters);
/// assert_eq!(Viewport::new([0.0, 0.0, 288.0, 288.0]).axes(), Axes::Upright);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Axes {
    /// `x` to the right and `y` up, as the page's own.
    #[default]
    Upright,
    /// `x` up and `y` to the left.
    Quarter,
    /// `x` to the left and `y` down.
    Half,
    /// `x` down and `y` to the right.
    ThreeQuarters,
}

impl Axes {
    /// The change (`dx`, `dy`) of default user space along these.
    fn along(self, (dx, dy): Point) -> Point {
        match self {
            Axes::Upright => (dx, dy),
            Axes::Quarter => (dy, -dx),
            Axes::Half => (-dx, -dy),
            Axes::ThreeQuarters => (-dy, dx),
        }
    }
}

impl Viewport {
    /// Which way the axes that are measured along run in it, by the order of its box's
    /// corners.
    ///
    /// ```
    /// # use tinker_pdf::measure::{NumberFormat, RectilinearMeasure, Scale, Viewport};
    /// # let metres = |factor: f64| vec![NumberFormat::new("m", factor)];
    /// # let square_metres = vec![NumberFormat::new("m²", 1.0)];
    /// # let drawing = metres(100.0 / 72.0 * 0.0254);
    /// # let plan = RectilinearMeasure::new("1:100", drawing, metres(1.0), square_metres);
    /// // Down the page is along `x` on a drawing that lies on its side.
    /// let turned = Viewport::new([0.0, 288.0, 288.0, 0.0]);
    /// let scale = Scale::new(plan, turned.axes());
    /// let down = scale.change_in_x((50.0, 200.0), (50.0, 128.0))?;
    /// assert_eq!(down.text, "2.54 m");
    /// # Ok::<(), tinker_pdf::measure::Unmeasured>(())
    /// ```
    #[must_use]
    pub fn axes(&self) -> Axes {
        let [x0, y0, x1, y1] = self.bbox;
        match (x1 < x0, y1 < y0) {
            (false, false) => Axes::Upright,
            (true, false) => Axes::Quarter,
            (true, true) => Axes::Half,
            (false, true) => Axes::ThreeQuarters,
        }
    }
}

/// One measurement.
///
/// ```
/// # use tinker_pdf::measure::{Axes, Measurement, NumberFormat, RectilinearMeasure, Scale};
/// # let metres = |factor: f64| vec![NumberFormat::new("m", factor)];
/// # let square_metres = vec![NumberFormat::new("m²", 1.0)];
/// # let drawing = metres(100.0 / 72.0 * 0.0254);
/// # let plan = RectilinearMeasure::new("1:100", drawing, metres(1.0), square_metres);
/// # let scale = Scale::new(plan, Axes::Upright);
/// let wall: Measurement = scale.distance(&[(0.0, 0.0), (190.0, 0.0)])?;
/// // The text is for a person, and the value for whatever is worked out from it.
/// assert_eq!(wall.text, "6.7 m");
/// let boards = (wall.value / 0.12).ceil();
/// assert_eq!(boards, 56.0);
/// # Ok::<(), tinker_pdf::measure::Unmeasured>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Measurement {
    /// In the unit of the first of the formats that write it, which is their largest.
    pub value: f64,
    /// As they write it: `1 mi 2,378 ft 7 5/8 in`.
    pub text: String,
}

/// Why there is no measurement.
///
/// ```
/// # use tinker_pdf::measure::{Axes, NumberFormat, RectilinearMeasure, Scale, Unmeasured};
/// # use tinker_pdf::Annotation;
/// # let metres = |factor: f64| vec![NumberFormat::new("m", factor)];
/// # let square_metres = vec![NumberFormat::new("m²", 1.0)];
/// # let drawing = metres(100.0 / 72.0 * 0.0254);
/// # let plan = RectilinearMeasure::new("1:100", drawing, metres(1.0), square_metres);
/// # let scale = Scale::new(plan, Axes::Upright);
/// // The plan does not say how a slope is written, and a note is not long.
/// assert_eq!(scale.slope((0.0, 0.0), (72.0, 72.0)), Err(Unmeasured::NoFormats("S")));
/// let note = Annotation::text((0.0, 0.0, 20.0, 20.0), "Oak");
/// assert_eq!(scale.length_of(&note), Err(Unmeasured::NothingThere));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unmeasured {
    /// Nothing says what a length there stands for: no viewport holds the first point,
    /// or the one that does has no measure.
    ///
    /// Remedy: give the page a viewport with a scale, or measure in points.
    NoMeasure,
    /// The measure is not a scale drawing's but of this `/Subtype`: `GEO` for a map.
    ///
    /// Remedy: ask the map for its places instead (`geo`).
    NotAScaleDrawing(String),
    /// The measure has no number formats at this entry of Table 262, `D` for a
    /// distance, or has something there that converts nothing.
    ///
    /// Remedy: give the measure a number format for that entry.
    NoFormats(&'static str),
    /// The measure's axes have factors of their own and no `/CYX`, so nothing says what
    /// a length along one is in the other's unit: time against temperature, say.
    ///
    /// Remedy: give the measure `/CYX`, or measure along one axis alone.
    AxesDiffer,
    /// There is nothing of the kind to measure: an annotation of another subtype than
    /// `Line`, `PolyLine`, `Polygon`, `Square` and `Circle`, or one of those without its
    /// points; the area of a line; too few points.
    ///
    /// Remedy: ask for what the annotation has: a line has a length, and a
    /// closed figure an area.
    NothingThere,
    /// It is no number: the slope of a line along `y`, or more than a number can say.
    ///
    /// Remedy: none is needed: such a line has no slope that a number says.
    NoNumber,
    /// What would write it is longer than any text of a measurement.
    ///
    /// Remedy: give the measure fewer or shorter units.
    TooLong,
    /// The measure, or what is measured, was read incompletely
    /// ([`Viewport::incomplete`], [`Annotation::incomplete`]).
    ///
    /// Remedy: have the program that made the document write the measure again.
    Incomplete,
}

impl core::fmt::Display for Unmeasured {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Unmeasured::NoMeasure => f.write_str("nothing says what a length there stands for"),
            Unmeasured::NotAScaleDrawing(subtype) => {
                write!(f, "its measure is a {subtype}, not a scale drawing's")
            }
            Unmeasured::NoFormats(key) => write!(f, "its measure has no number formats at /{key}"),
            Unmeasured::AxesDiffer => {
                f.write_str("nothing converts the unit of one of its axes into the other's")
            }
            Unmeasured::NothingThere => f.write_str("there is nothing of the kind to measure"),
            Unmeasured::NoNumber => f.write_str("it is no number"),
            Unmeasured::TooLong => f.write_str("the text of it would be too long to read"),
            Unmeasured::Incomplete => f.write_str("it was read incompletely"),
        }
    }
}

impl std::error::Error for Unmeasured {}

/// What a measurement is made by: a scale drawing's measure, and the way its axes run.
///
/// [`Page::scale_at`] and [`Page::scale_of`] find a page's. Every point is one of
/// default user space.
///
/// A room on a plan of one to a hundred:
///
/// ```
/// # use tinker_pdf::measure::{Axes, NumberFormat, RectilinearMeasure, Scale};
/// # let metres = |factor: f64| vec![NumberFormat::new("m", factor)];
/// # let square_metres = vec![NumberFormat::new("m²", 1.0)];
/// # let drawing = metres(100.0 / 72.0 * 0.0254);
/// # let plan = RectilinearMeasure::new("1:100", drawing, metres(1.0), square_metres);
/// let mut plan = plan;
/// plan.angle = vec![NumberFormat::new("°", 1.0)];
/// plan.slope = vec![NumberFormat::new("%", 100.0)];
/// let scale = Scale::new(plan, Axes::Upright);
/// let room = [(0.0, 0.0), (144.0, 0.0), (144.0, 72.0), (0.0, 72.0)];
/// assert_eq!(scale.distance(&room[..3])?.text, "7.62 m", "along two of its walls");
/// assert_eq!(scale.area(&room)?.text, "12.9 m²");
/// assert_eq!(scale.angle(room[0], room[1], room[2])?.text, "90 °");
/// assert_eq!(scale.slope(room[0], room[2])?.text, "50 %");
/// # Ok::<(), tinker_pdf::measure::Unmeasured>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Scale {
    /// The measure.
    pub measure: RectilinearMeasure,
    /// Which way its axes run.
    pub axes: Axes,
}

impl Scale {
    /// Measures by `measure`, whose axes run as `axes` says.
    #[must_use]
    pub fn new(measure: RectilinearMeasure, axes: Axes) -> Scale {
        Scale { measure, axes }
    }

    /// How long the way through `points` is, from the first to the last.
    ///
    /// # Errors
    ///
    /// As [`Unmeasured`] says.
    pub fn distance(&self, points: &[(f64, f64)]) -> Result<Measurement, Unmeasured> {
        self.length(&Outline::through(points, false)?)
    }

    /// The area that `points` enclose, the last joined to the first. A part that they go
    /// round the other way counts against the rest.
    ///
    /// # Errors
    ///
    /// As [`Unmeasured`] says.
    pub fn area(&self, points: &[(f64, f64)]) -> Result<Measurement, Unmeasured> {
        self.area_within(&Outline::through(points, true)?)
    }

    /// The angle at `at` between the ways to `from` and to `to`, of half a turn at most.
    ///
    /// # Errors
    ///
    /// As [`Unmeasured`] says; there is none where one of the two is `at`.
    pub fn angle(
        &self,
        from: (f64, f64),
        at: (f64, f64),
        to: (f64, f64),
    ) -> Result<Measurement, Unmeasured> {
        let by = self.units()?;
        let (one, other) = (by.way(at, from), by.way(at, to));
        if one == (0.0, 0.0) || other == (0.0, 0.0) {
            return Err(Unmeasured::NothingThere);
        }
        let along = one.0 * other.0 + one.1 * other.1;
        let turn = tinker_pdf_math::atan2(cross(one, other).abs(), along);
        written("T", tinker_pdf_math::to_degrees(turn), &self.measure.angle)
    }

    /// How steep the way from `from` to `to` is: how far it goes along `y`, in the unit
    /// of that axis, for each unit of `x`'s along `x`.
    ///
    /// # Errors
    ///
    /// As [`Unmeasured`] says; it is no number for a way that goes along `y` alone.
    pub fn slope(&self, from: (f64, f64), to: (f64, f64)) -> Result<Measurement, Unmeasured> {
        let (key, y) = self.along_y();
        let by = Units {
            x: factor_of("X", &self.measure.x)?,
            y: factor_of(key, y)?,
            axes: self.axes,
        };
        let (run, rise) = by.way(from, to);
        written("S", rise / run, &self.measure.slope)
    }

    /// How far `to` is from `from` along `x`, less than nothing where that is back.
    ///
    /// A chart whose axes are days and degrees:
    ///
    /// ```
    /// # use tinker_pdf::measure::{Axes, NumberFormat, RectilinearMeasure, Scale, Unmeasured};
    /// let one = |unit: &str, factor: f64| vec![NumberFormat::new(unit, factor)];
    /// let mut chart = RectilinearMeasure::new("", one("days", 0.1), one("days", 1.0), vec![]);
    /// chart.y = one("°C", 0.05);
    /// let scale = Scale::new(chart, Axes::Upright);
    /// let (from, to) = ((40.0, 100.0), (110.0, 60.0));
    /// assert_eq!(scale.change_in_x(from, to)?.text, "7 days");
    /// assert_eq!(scale.change_in_y(from, to)?.text, "-2 °C");
    /// // How far apart two days of two temperatures are is no number.
    /// assert_eq!(scale.distance(&[from, to]), Err(Unmeasured::AxesDiffer));
    /// # Ok::<(), tinker_pdf::measure::Unmeasured>(())
    /// ```
    ///
    /// # Errors
    ///
    /// As [`Unmeasured`] says.
    pub fn change_in_x(&self, from: (f64, f64), to: (f64, f64)) -> Result<Measurement, Unmeasured> {
        let (dx, _) = self.axes.along((to.0 - from.0, to.1 - from.1));
        written("X", dx, &self.measure.x)
    }

    /// The same along `y`.
    ///
    /// # Errors
    ///
    /// As [`Unmeasured`] says.
    pub fn change_in_y(&self, from: (f64, f64), to: (f64, f64)) -> Result<Measurement, Unmeasured> {
        let (_, dy) = self.axes.along((to.0 - from.0, to.1 - from.1));
        let (key, formats) = self.along_y();
        written(key, dy, formats)
    }

    /// How long what `annotation` draws is: a line or a polyline from its first point to
    /// its last, and a polygon, a square or a circle all round. The square or the circle
    /// is the shape itself, which its `/Rect` may be larger than by its `/RD`.
    ///
    /// ```
    /// # use tinker_pdf::measure::{Axes, NumberFormat, RectilinearMeasure, Scale};
    /// # use tinker_pdf::Annotation;
    /// # let metres = |factor: f64| vec![NumberFormat::new("m", factor)];
    /// # let square_metres = vec![NumberFormat::new("m²", 1.0)];
    /// # let drawing = metres(100.0 / 72.0 * 0.0254);
    /// # let plan = RectilinearMeasure::new("1:100", drawing, metres(1.0), square_metres);
    /// # let scale = Scale::new(plan, Axes::Upright);
    /// let room = Annotation::square((0.0, 0.0, 144.0, 72.0));
    /// assert_eq!(scale.length_of(&room)?.text, "15.24 m", "all round it");
    /// assert_eq!(scale.area_of(&room)?.text, "12.9 m²");
    /// let wall = Annotation::line((0.0, 0.0), (144.0, 0.0));
    /// assert_eq!(scale.length_of(&wall)?.text, "5.08 m");
    /// # Ok::<(), tinker_pdf::measure::Unmeasured>(())
    /// ```
    ///
    /// # Errors
    ///
    /// As [`Unmeasured`] says.
    pub fn length_of(&self, annotation: &Annotation) -> Result<Measurement, Unmeasured> {
        self.length(&Outline::of(annotation)?)
    }

    /// The area of the polygon, the square or the circle that `annotation` draws. A part
    /// that a polygon goes round the other way counts against the rest.
    ///
    /// # Errors
    ///
    /// As [`Unmeasured`] says.
    pub fn area_of(&self, annotation: &Annotation) -> Result<Measurement, Unmeasured> {
        self.area_within(&Outline::of(annotation)?)
    }

    fn length(&self, outline: &Outline) -> Result<Measurement, Unmeasured> {
        let (length, _) = outline.extent(&self.units()?);
        written("D", length, &self.measure.distance)
    }

    fn area_within(&self, outline: &Outline) -> Result<Measurement, Unmeasured> {
        let (_, area) = outline.extent(&self.units()?);
        let area = area.ok_or(Unmeasured::NothingThere)?;
        written("A", area, &self.measure.area)
    }

    /// The formats of a change along `y`, and the entry that has them.
    fn along_y(&self) -> (&'static str, &[NumberFormat]) {
        match self.measure.y.is_empty() {
            true => ("X", &self.measure.x),
            false => ("Y", &self.measure.y),
        }
    }

    /// What turns a length along each axis into the unit of `x`.
    fn units(&self) -> Result<Units, Unmeasured> {
        let (key, y) = self.along_y();
        let into_x = match key {
            "Y" => self.measure.y_to_x.ok_or(Unmeasured::AxesDiffer)?,
            _ => 1.0,
        };
        Ok(Units {
            x: factor_of("X", &self.measure.x)?,
            y: factor_of(key, y)? * into_x,
            axes: self.axes,
        })
    }
}

/// The factor of the first of `formats`, which are the measure's at `key`.
fn factor_of(key: &'static str, formats: &[NumberFormat]) -> Result<f64, Unmeasured> {
    let first = formats.first().map(|format| format.factor);
    first
        .filter(|factor| converts(*factor))
        .ok_or(Unmeasured::NoFormats(key))
}

/// Whether multiplying by `factor` makes one unit of another.
fn converts(factor: f64) -> bool {
    factor > 0.0 && factor.is_finite()
}

/// How many units one of default user space is along each of the axes that are measured
/// along.
struct Units {
    x: f64,
    y: f64,
    axes: Axes,
}

impl Units {
    /// The way from `from` to `to`, two points of default user space.
    fn way(&self, from: Point, to: Point) -> Point {
        let (dx, dy) = self.axes.along((to.0 - from.0, to.1 - from.1));
        (dx * self.x, dy * self.y)
    }
}

/// What is measured, in default user space.
enum Outline {
    /// Curves from `start` on, each by the two points it is drawn towards and its end. A
    /// straight line is drawn towards its own ends, and one that is closed ends where it
    /// starts.
    Path {
        start: Point,
        curves: Vec<[Point; 3]>,
        is_closed: bool,
    },
    /// A rectangle by its lower left corner and its size, or the ellipse in it.
    Box {
        corner: Point,
        size: Point,
        is_round: bool,
    },
}

impl Outline {
    /// The way through `points`, back to the first where it is closed.
    fn through(points: &[Point], is_closed: bool) -> Result<Outline, Unmeasured> {
        let straight = points.windows(2).filter_map(|ends| match ends {
            [from, to] => Some([*from, *to, *to]),
            _ => None,
        });
        Outline::by(points.first().copied(), straight.collect(), is_closed)
    }

    /// What a `/Path` draws (ISO 32000-2 Table 181): one line, that begins with where it
    /// starts.
    fn along(path: &[PathSegment], is_closed: bool) -> Result<Outline, Unmeasured> {
        let Some((&PathSegment::MoveTo { x, y }, rest)) = path.split_first() else {
            return Err(Unmeasured::NothingThere);
        };
        let start = (x, y);
        let mut at = start;
        let mut curves = Vec::with_capacity(rest.len().saturating_add(1));
        for segment in rest {
            let curve = match *segment {
                PathSegment::LineTo { x, y } => [at, (x, y), (x, y)],
                PathSegment::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x3,
                    y3,
                } => [(x1, y1), (x2, y2), (x3, y3)],
                PathSegment::MoveTo { .. } | PathSegment::Close => {
                    return Err(Unmeasured::NothingThere)
                }
            };
            at = curve[2];
            curves.push(curve);
        }
        Outline::by(Some(start), curves, is_closed)
    }

    fn by(
        start: Option<Point>,
        mut curves: Vec<[Point; 3]>,
        is_closed: bool,
    ) -> Result<Outline, Unmeasured> {
        let (Some(start), Some([_, _, end])) = (start, curves.last().copied()) else {
            return Err(Unmeasured::NothingThere);
        };
        if is_closed {
            curves.push([end, start, start]);
        }
        Ok(Outline::Path {
            start,
            curves,
            is_closed,
        })
    }

    /// What `annotation` draws, where that is a shape with a length.
    fn of(annotation: &Annotation) -> Result<Outline, Unmeasured> {
        if annotation.incomplete {
            return Err(Unmeasured::Incomplete);
        }
        let is_closed = annotation.kind == AnnotationKind::Polygon;
        match &annotation.payload {
            AnnotationPayload::Line {
                line: Some((from, to)),
                ..
            } => Outline::through(&[*from, *to], false),
            AnnotationPayload::Polygon { vertices, path, .. } => match path.is_empty() {
                true => Outline::through(vertices, is_closed),
                false => Outline::along(path, is_closed),
            },
            AnnotationPayload::Shape {
                rect_differences, ..
            } => {
                let (x0, y0, x1, y1) = annotation.rect;
                let [left, top, right, bottom] = rect_differences.unwrap_or_default();
                let size = (x1 - x0 - left - right, y1 - y0 - top - bottom);
                if !(size.0 > 0.0 && size.1 > 0.0) {
                    return Err(Unmeasured::NothingThere);
                }
                Ok(Outline::Box {
                    corner: (x0 + left, y0 + bottom),
                    size,
                    is_round: annotation.kind == AnnotationKind::Circle,
                })
            }
            _ => Err(Unmeasured::NothingThere),
        }
    }

    /// The first point: the one whose viewport says how all of it is measured (12.9).
    fn start(&self) -> Point {
        match self {
            Outline::Path { start, .. } => *start,
            Outline::Box { corner, .. } => *corner,
        }
    }

    /// How long it is and how much it encloses, where it does, in units that `by` turns
    /// default user space into.
    fn extent(&self, by: &Units) -> (f64, Option<f64>) {
        match self {
            Outline::Path {
                start,
                curves,
                is_closed,
            } => {
                let (mut at, mut length, mut twice) = ((0.0, 0.0), 0.0, 0.0);
                for curve in curves {
                    // From the start, so that where it is on its page costs none of the
                    // digits.
                    let [one, other, to] = curve.map(|to| by.way(*start, to));
                    let curve = [at, one, other, to];
                    length += curve_length(curve, MOST_HALVINGS);
                    twice += curve_cross(curve);
                    at = to;
                }
                (length, is_closed.then_some((twice / 2.0).abs()))
            }
            Outline::Box { size, is_round, .. } => {
                let (across, up) = by.way((0.0, 0.0), *size);
                let (across, up) = (across.abs(), up.abs());
                match is_round {
                    true => (around(across / 2.0, up / 2.0), Some(PI * across * up / 4.0)),
                    false => (2.0 * (across + up), Some(across * up)),
                }
            }
        }
    }
}

fn apart(one: Point, other: Point) -> f64 {
    let (dx, dy) = (other.0 - one.0, other.1 - one.1);
    (dx * dx + dy * dy).sqrt()
}

fn cross(one: Point, other: Point) -> f64 {
    one.0 * other.1 - one.1 * other.0
}

/// How often a curve is halved for its length, at most: what is left of the error goes to
/// a sixteenth each time.
const MOST_HALVINGS: u32 = 8;

/// How long the cubic Bézier curve by `points` is: between the length of the line that
/// joins its ends and that of the lines through its four points, and by the fourth power
/// of its own length nearer to their mean.
fn curve_length(points: [Point; 4], halvings: u32) -> f64 {
    let [from, one, other, to] = points;
    let ends = apart(from, to);
    let through = apart(from, one) + apart(one, other) + apart(other, to);
    let mean = (ends + through) / 2.0;
    let differ = through - ends > 1e-12 * through;
    if halvings == 0 || !differ {
        return mean;
    }
    let middle = |one: Point, other: Point| ((one.0 + other.0) / 2.0, (one.1 + other.1) / 2.0);
    let (first, second, third) = (middle(from, one), middle(one, other), middle(other, to));
    let (before, after) = (middle(first, second), middle(second, third));
    let half = middle(before, after);
    curve_length([from, first, before, half], halvings - 1)
        + curve_length([half, after, third, to], halvings - 1)
}

/// Twice the area between the cubic Bézier curve by `points` and the lines from where the
/// axes meet to its ends: the integral of `x dy - y dx` along it.
fn curve_cross([from, one, other, to]: [Point; 4]) -> f64 {
    let sum = 6.0 * (cross(from, one) + cross(other, to))
        + 3.0 * (cross(from, other) + cross(one, other) + cross(one, to))
        + cross(from, to);
    sum / 10.0
}

/// How long an ellipse whose half axes are `one` and `other` is all round, by the
/// arithmetic-geometric mean of the two, of which each step has twice the digits.
fn around(one: f64, other: f64) -> f64 {
    let longer = one.max(other);
    let (mut a, mut b) = (1.0, one.min(other) / longer);
    if b.is_nan() || b <= 0.0 {
        // It is flat: its long axis there and back, or nothing.
        return 4.0 * longer;
    }
    let (mut less, mut weight) = ((1.0 - b * b) / 2.0, 1.0);
    while a - b > 1e-15 {
        let half = (a - b) / 2.0;
        (a, b) = ((a + b) / 2.0, (a * b).sqrt());
        less += weight * half * half;
        weight *= 2.0;
    }
    longer * 2.0 * PI * (1.0 - less) / a
}

/// How near a whole number, for each unit of the value, what it was worked out from makes
/// it: that much of a unit is no fraction that anybody measured.
const SLACK: f64 = 1e-11;

/// `value` of what the measure's entry `key` measures in, as that entry's `formats`
/// convert it and write it (12.9, "Use of a number format array to create a formatted
/// text string").
fn written(
    key: &'static str,
    value: f64,
    formats: &[NumberFormat],
) -> Result<Measurement, Unmeasured> {
    let value = value * factor_of(key, formats)?;
    if !value.is_finite() {
        return Err(Unmeasured::NoNumber);
    }
    let further = formats.iter().skip(1);
    if !further.clone().all(|format| converts(format.factor)) {
        return Err(Unmeasured::NoFormats(key));
    }
    let (whole, fraction) = shared_out(value.abs(), formats);
    let is_nothing =
        fraction.is_none_or(|(parts, _)| parts == 0) && whole.iter().all(|whole| *whole == 0.0);
    let mut text = Text(String::new());
    for (at, (whole_ones, format)) in whole.iter().zip(formats).enumerate() {
        let is_last = at + 1 == whole.len();
        let sign = match at == 0 && value < 0.0 && !is_nothing {
            true => "-",
            false => "",
        };
        let fraction = fraction.filter(|_| is_last);
        format.write(&mut text, sign, *whole_ones, fraction)?;
    }
    // A space that keeps a label from what follows it has nothing to keep it from there.
    let text = text.0.trim().to_owned();
    Ok(Measurement { value, text })
}

/// `value` units of the first of `formats` shared out among them all: the whole ones of
/// each, the largest first, until nothing is left, and as many parts of how many the last
/// writes of one. A unit that is rounded to as many as one of the unit before it holds is
/// one more of that, and none of its own.
fn shared_out(value: f64, formats: &[NumberFormat]) -> (Vec<f64>, Option<(u64, u64)>) {
    let (mut shares, mut fraction): (Vec<f64>, _) = (Vec::new(), None);
    let (mut left, mut slack) = (value, value * SLACK);
    for (at, format) in formats.iter().enumerate() {
        if at > 0 {
            (left, slack) = (left * format.factor, slack * format.factor);
        }
        if (left - left.round()).abs() <= slack {
            shares.push(left.round());
            break;
        }
        let mut whole = left.floor();
        left -= whole;
        if at + 1 == formats.len() {
            let rounded_up;
            (rounded_up, fraction) = format.parts_of(left);
            whole += rounded_up;
        }
        shares.push(whole);
    }

    let (mut one_more, mut of_it) = (0.0, fraction.map_or(0.0, |(parts, of)| share(parts, of)));
    for (own, format) in shares.iter_mut().zip(formats).skip(1).rev() {
        *own += one_more;
        one_more = 0.0;
        if *own + of_it < format.factor * (1.0 - SLACK) {
            break;
        }
        (*own, one_more, of_it) = (0.0, 1.0, 0.0);
        fraction = fraction.map(|(_, of)| (0, of));
    }
    if let Some(first) = shares.first_mut() {
        *first += one_more;
    }
    (shares, fraction)
}

fn share(parts: u64, of: u64) -> f64 {
    parts as f64 / of as f64
}

/// How many parts a unit is written in at most where they are decimals: as many as a
/// number tells apart of one.
const MOST_PARTS: u64 = 1_000_000_000_000_000;

/// The text of a measurement as it is put together, which ends where nobody would read on:
/// what separates thousands may be as long as a file.
struct Text(String);

/// How many bytes one measurement may be written in.
const MOST_TEXT: usize = 4 << 10;

impl Text {
    fn push(&mut self, more: &str) -> Result<(), Unmeasured> {
        if self.0.len().saturating_add(more.len()) > MOST_TEXT {
            return Err(Unmeasured::TooLong);
        }
        self.0.push_str(more);
        Ok(())
    }
}

impl NumberFormat {
    /// What this, the last of a list, writes of `left` of its unit, which is less than
    /// one of it: whether that is a whole one, rounded, and as many parts of how many.
    fn parts_of(&self, left: f64) -> (f64, Option<(u64, u64)>) {
        // Table 263: a positive number, and what it is where the file states none.
        let stated = self.precision.and_then(|of| u64::try_from(of).ok());
        let stated = stated.filter(|of| *of > 0);
        let of = match self.fraction {
            Some(FractionStyle::Round) => return (left.round(), None),
            Some(FractionStyle::Truncate) => return (0.0, None),
            Some(FractionStyle::Fraction) => stated.unwrap_or(16),
            Some(FractionStyle::Decimal) | None => stated.unwrap_or(100).min(MOST_PARTS),
        };
        let parts = (left * of as f64).round() as u64;
        match parts < of {
            true => (0.0, Some((parts, of))),
            false => (1.0, Some((0, of))),
        }
    }

    /// Adds `whole` of the unit and `fraction` of one, with its label, to `text`.
    fn write(
        &self,
        text: &mut Text,
        sign: &str,
        whole: f64,
        fraction: Option<(u64, u64)>,
    ) -> Result<(), Unmeasured> {
        let label = [
            self.before_unit.as_deref().unwrap_or(" "),
            &self.unit,
            self.after_unit.as_deref().unwrap_or(" "),
        ];
        let is_label_first = self.unit_place == Some(UnitPlace::Before);
        if is_label_first {
            label.iter().try_for_each(|part| text.push(part))?;
        }
        text.push(sign)?;
        self.write_number(text, whole, fraction)?;
        if !is_label_first {
            label.iter().try_for_each(|part| text.push(part))?;
        }
        Ok(())
    }

    fn write_number(
        &self,
        text: &mut Text,
        whole: f64,
        fraction: Option<(u64, u64)>,
    ) -> Result<(), Unmeasured> {
        let is_exact = self.exact == Some(true);
        let over = match fraction {
            Some((parts, of)) if self.fraction == Some(FractionStyle::Fraction) => {
                let shared = if is_exact { 1 } else { shared_by(parts, of) };
                let is_written = is_exact || parts > 0;
                is_written.then(|| format!("{}/{}", parts / shared, of / shared))
            }
            _ => None,
        };
        if let Some(over) = over {
            if whole > 0.0 {
                self.write_whole(text, whole)?;
                text.push(" ")?;
            }
            return text.push(&over);
        }
        self.write_whole(text, whole)?;
        let decimal = match (fraction, self.fraction) {
            (Some((parts, of)), None | Some(FractionStyle::Decimal)) => decimal(parts, of),
            _ => return Ok(()),
        };
        let decimal = match is_exact {
            true => &decimal,
            false => decimal.trim_end_matches('0'),
        };
        if decimal.is_empty() {
            return Ok(());
        }
        let mark = self.decimal_mark.as_deref();
        text.push(mark.filter(|mark| !mark.is_empty()).unwrap_or("."))?;
        text.push(decimal)
    }

    fn write_whole(&self, text: &mut Text, whole: f64) -> Result<(), Unmeasured> {
        let digits = format!("{whole:.0}");
        let between = self.thousands.as_deref().unwrap_or(",");
        let mut buffer = [0; 4];
        for (at, digit) in digits.chars().enumerate() {
            if at > 0 && (digits.len() - at) % 3 == 0 {
                text.push(between)?;
            }
            text.push(digit.encode_utf8(&mut buffer))?;
        }
        Ok(())
    }
}

/// What stands after the decimal mark for `parts` of `of`, in as many digits as the first
/// power of ten that is no less than `of` has noughts.
fn decimal(parts: u64, of: u64) -> String {
    let (mut digits, mut power) = (0, 1u128);
    while power < u128::from(of) {
        digits += 1;
        power *= 10;
    }
    if digits == 0 {
        return String::new();
    }
    let of = u128::from(of);
    let scaled = (u128::from(parts) * power + of / 2) / of;
    format!("{scaled:0digits$}")
}

/// The greatest number that divides both.
fn shared_by(one: u64, other: u64) -> u64 {
    let (mut one, mut other) = (one, other);
    while other != 0 {
        (one, other) = (other, one % other);
    }
    one.max(1)
}

/// What a page measures by: the box of each of its viewports, and the scales of those
/// that were asked for, each of them read once.
pub(super) struct Scales {
    /// Each viewport that has a box, by its place in `/VP`.
    boxes: Vec<(usize, [f64; 4])>,
    known: BTreeMap<usize, Result<Scale, Unmeasured>>,
    copies: Copies,
    /// How many more boxes a point is looked for in.
    left: usize,
}

/// How many boxes the points of a page's annotations are looked for in: enough for every
/// one of as many annotations as a listing has, on a drawing of thousands of viewports.
const MOST_LOOKED_IN: usize = 1 << 26;

impl Scales {
    pub(super) fn of_page<R: Resolve + ?Sized>(doc: &R, page: &Dict) -> Scales {
        let mut held = None;
        let viewports = value(doc, page, b"VP", &mut held).and_then(Object::as_array);
        let viewports = viewports.unwrap_or_default().iter();
        let boxes = viewports.take(limits::MAX_ARRAY_LEN).enumerate();
        let boxes = boxes.filter_map(|(place, entry)| {
            let mut held = None;
            let entry = followed(doc, entry, &mut held).as_dict()?;
            Some((place, numbers(doc, entry, b"BBox")?))
        });
        Scales {
            boxes: boxes.collect(),
            known: BTreeMap::new(),
            copies: Copies::new(MAX_MEASURE_BYTES),
            left: MOST_LOOKED_IN,
        }
    }

    /// The scale that what begins at `start` is measured at, on `page`, whose viewports
    /// these are: by what `own`, the annotation that is measured, states, and by the
    /// viewport there where it states nothing. Its axes run as that viewport's do either
    /// way.
    pub(super) fn at<R: Resolve + ?Sized>(
        &mut self,
        doc: &R,
        page: &Dict,
        own: Option<&Dict>,
        start: Point,
    ) -> Result<Cow<'_, Scale>, Unmeasured> {
        let copies = &mut self.copies;
        let own = own.map_or(Ok(None), |own| stated_by(doc, own, Holder::Mark, copies))?;
        let left = self.left.checked_sub(self.boxes.len());
        self.left = left.ok_or(Unmeasured::Incomplete)?;
        let there = self.boxes.iter().rev().find_map(|(place, bbox)| {
            let viewport = Viewport::new(*bbox);
            let holds = viewport.contains(start.0, start.1);
            holds.then(|| (*place, viewport.axes()))
        });
        if let Some(measure) = own {
            let axes = there.map_or(Axes::Upright, |(_, axes)| axes);
            return Ok(Cow::Owned(Scale { measure, axes }));
        }
        let (place, axes) = there.ok_or(Unmeasured::NoMeasure)?;
        let known = self.known.entry(place).or_insert_with(|| {
            let (mut held, mut held_entry) = (None, None);
            let viewports = value(doc, page, b"VP", &mut held).and_then(Object::as_array);
            let viewport = viewports
                .and_then(|viewports| viewports.get(place))
                .and_then(|entry| followed(doc, entry, &mut held_entry).as_dict());
            let measure = viewport.map_or(Ok(None), |viewport| {
                stated_by(doc, viewport, Holder::Viewport, copies)
            })?;
            let measure = measure.ok_or(Unmeasured::NoMeasure)?;
            Ok(Scale { measure, axes })
        });
        known.as_ref().map(Cow::Borrowed).map_err(Clone::clone)
    }

    /// The scale of `annotation`, which `entry` of the page's `/Annots` is.
    pub(super) fn of<R: Resolve + ?Sized>(
        &mut self,
        doc: &R,
        page: &Dict,
        entry: &Object,
        annotation: &Annotation,
    ) -> Result<Cow<'_, Scale>, Unmeasured> {
        let start = Outline::of(annotation)?.start();
        let mut held = None;
        let own = followed(doc, entry, &mut held).as_dict();
        self.at(doc, page, own, start)
    }
}

/// The measure that `holder`, a `kind`, states, where it has one.
fn stated_by<R: Resolve + ?Sized>(
    doc: &R,
    holder: &Dict,
    kind: Holder,
    copies: &mut Copies,
) -> Result<Option<RectilinearMeasure>, Unmeasured> {
    let measured = Measured::read(doc, holder, kind, copies);
    let measure = match measured.measure {
        _ if measured.incomplete => return Err(Unmeasured::Incomplete),
        None => return Ok(None),
        Some(Measure::Geospatial(_)) => return Err(Unmeasured::NotAScaleDrawing("GEO".to_owned())),
        Some(Measure::Other(subtype)) => return Err(Unmeasured::NotAScaleDrawing(subtype)),
        Some(Measure::Rectilinear(measure)) => *measure,
    };
    // A `/Y` that is no list of formats reads as none, which says that `/X` goes for both
    // axes.
    let (mut held, mut held_y) = (None, None);
    let stated = value(doc, holder, b"Measure", &mut held)
        .and_then(Object::as_dict)
        .and_then(|measure| value(doc, measure, b"Y", &mut held_y));
    if measure.y.is_empty() && stated.is_some_and(|y| !y.is_null()) {
        return Err(Unmeasured::NoFormats("Y"));
    }
    Ok(Some(measure))
}

impl Page {
    /// What a measurement that begins at (`x`, `y`) of default user space is made by: the
    /// measure of the viewport there ([`Page::viewport_at`]).
    ///
    /// How long something is that somebody draws a line along:
    ///
    /// ```
    /// # use tinker_pdf::measure::{self, NumberFormat, RectilinearMeasure, Unmeasured, Viewport};
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// # let metres = |factor: f64| vec![NumberFormat::new("m", factor)];
    /// # let square_metres = vec![NumberFormat::new("m²", 1.0)];
    /// # let drawing = metres(100.0 / 72.0 * 0.0254);
    /// # let plan = RectilinearMeasure::new("1:100", drawing, metres(1.0), square_metres);
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(288.0, 288.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let left = Viewport::new([0.0, 0.0, 144.0, 288.0]).with_measure(plan);
    /// # measure::add_viewport(&mut editor, 0, &left)?;
    /// # let document = Document::open(editor.save(&Default::default()))?;
    /// let page = document.page(0).ok_or("no page")?;
    /// let along = [(20.0, 20.0), (20.0, 164.0)];
    /// assert_eq!(page.scale_at(along[0].0, along[0].1)?.distance(&along)?.text, "5.08 m");
    /// // Beside the drawing there is no scale.
    /// assert_eq!(page.scale_at(200.0, 20.0), Err(Unmeasured::NoMeasure));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// As [`Unmeasured`] says.
    pub fn scale_at(&self, x: f64, y: f64) -> Result<Scale, Unmeasured> {
        let doc = &*self.doc;
        let page = doc.get(self.inner.reference).ok();
        let page = page.as_deref().and_then(Object::as_dict);
        let page = page.ok_or(Unmeasured::NoMeasure)?;
        let mut scales = Scales::of_page(doc, page);
        scales.at(doc, page, None, (x, y)).map(Cow::into_owned)
    }

    /// What the annotation at `index` of [`Page::annotations`] is measured by: its own
    /// `/Measure` where it has one, and that of the viewport its first point is in where
    /// it has none. A square's or a circle's first point is the lower left corner of the
    /// rectangle round it.
    ///
    /// ```
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # use tinker_pdf::measure::{self, NumberFormat, RectilinearMeasure, Viewport};
    /// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
    /// # let metres = |factor: f64| vec![NumberFormat::new("m", factor)];
    /// # let square_metres = vec![NumberFormat::new("m²", 1.0)];
    /// # let drawing = metres(100.0 / 72.0 * 0.0254);
    /// # let plan = RectilinearMeasure::new("1:100", drawing, metres(1.0), square_metres);
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(288.0, 288.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let whole = Viewport::new([0.0, 0.0, 288.0, 288.0]).with_measure(plan);
    /// # measure::add_viewport(&mut editor, 0, &whole)?;
    /// # annotate::add(&mut editor, 0, &Annotation::line((20.0, 20.0), (164.0, 20.0)))?;
    /// # annotate::add(&mut editor, 0, &Annotation::square((20.0, 20.0, 164.0, 92.0)))?;
    /// # let document = Document::open(editor.save(&Default::default()))?;
    /// // What was drawn on a plan: a line along a wall, and a square round a room.
    /// let page = document.page(0).ok_or("no page")?;
    /// let mut told = Vec::new();
    /// for (index, annotation) in page.annotations().iter().enumerate() {
    ///     let Ok(scale) = page.scale_of(index) else { continue };
    ///     if let Ok(length) = scale.length_of(annotation) {
    ///         told.push(format!("{}: {}", annotation.kind.as_name(), length.text));
    ///     }
    ///     if let Ok(area) = scale.area_of(annotation) {
    ///         told.push(format!("  round {}", area.text));
    ///     }
    /// }
    /// assert_eq!(told, ["Line: 5.08 m", "Square: 15.24 m", "  round 12.9 m²"]);
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// As [`Unmeasured`] says.
    pub fn scale_of(&self, index: usize) -> Result<Scale, Unmeasured> {
        let doc = &*self.doc;
        let page = doc.get(self.inner.reference).ok();
        let page = page.as_deref().and_then(Object::as_dict);
        let page = page.ok_or(Unmeasured::NothingThere)?;
        let mut held = None;
        let entry = value(doc, page, b"Annots", &mut held)
            .and_then(Object::as_array)
            .and_then(|entries| entries.get(index))
            .ok_or(Unmeasured::NothingThere)?;
        let annotation = annotations::of_entry(doc, entry);
        let mut scales = Scales::of_page(doc, page);
        let scale = scales.of(doc, page, entry, &annotation);
        scale.map(Cow::into_owned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `value` as `formats` write it, or why not.
    fn text_of(value: f64, formats: &[NumberFormat]) -> Result<String, Unmeasured> {
        written("D", value, formats).map(|measured| measured.text)
    }

    /// One unit, `m`, whose format is `otherwise` too.
    fn metres(value: f64, otherwise: impl FnOnce(&mut NumberFormat)) -> String {
        let mut format = NumberFormat::new("m", 1.0);
        otherwise(&mut format);
        text_of(value, &[format]).expect("it is written")
    }

    fn some(text: &str) -> Option<String> {
        Some(text.to_owned())
    }

    /// Miles, feet and inches to the eighth: what 12.9 works its example with.
    fn miles() -> [NumberFormat; 3] {
        [
            NumberFormat::new("mi", 1.0),
            NumberFormat::new("ft", 5280.0),
            NumberFormat::new("in", 12.0).with_fraction(FractionStyle::Fraction, 8),
        ]
    }

    /// The example of 12.9: whole units from the largest down, and only as far as
    /// something is left; what is rounded up to a whole one goes to the unit before it.
    #[test]
    fn a_value_is_shared_out_among_its_units() {
        // Half an eighth of an inch, in miles.
        let half = 1.0 / 16.0 / 12.0 / 5280.0;
        for (value, text) in [
            (1.4505, "1 mi 2,378 ft 7 5/8 in"),
            (-1.4505, "-1 mi 2,378 ft 7 5/8 in"),
            (2.0, "2 mi"),
            (0.0, "0 mi"),
            (-0.0, "0 mi"),
            (1.5, "1 mi 2,640 ft"),
            (0.25 + 8.0 * half, "0 mi 1,320 ft 1/2 in"),
            // Nearer to two miles than an eighth of an inch says.
            (2.0 - half / 2.0, "2 mi 0 ft 0 in"),
            (2.0 + half / 2.0, "2 mi 0 ft 0 in"),
            // A sum that is three but for how numbers are held.
            ((0.1 + 0.2) * 10.0, "3 mi"),
            // Less than nothing by too little to say so.
            (-half / 2.0, "0 mi 0 ft 0 in"),
        ] {
            assert_eq!(text_of(value, &miles()).as_deref(), Ok(text), "{value}");
        }
    }

    /// Table 263's entries, one by one, in the last unit's fraction and round it.
    #[test]
    fn a_number_is_written_as_its_format_says() {
        let long = 1234.567;
        let precise = |of: i64| move |format: &mut NumberFormat| format.precision = Some(of);
        assert_eq!(metres(long, |_| {}), "1,234.57 m");
        assert_eq!(metres(long, precise(1000)), "1,234.567 m");
        assert_eq!(metres(long, precise(10)), "1,234.6 m");
        // Its low-order zeros are kept where that is asked for.
        assert_eq!(metres(1234.5, |_| {}), "1,234.5 m");
        assert_eq!(metres(1234.5, |f| f.exact = Some(true)), "1,234.50 m");
        assert_eq!(metres(1233.999, |_| {}), "1,234 m");
        assert_eq!(metres(1233.999, |f| f.exact = Some(true)), "1,234.00 m");
        // Its marks, and what stands round its label.
        assert_eq!(metres(long, |f| f.thousands = some("")), "1234.57 m");
        let turned = |f: &mut NumberFormat| {
            (f.thousands, f.decimal_mark) = (some("."), some(","));
        };
        assert_eq!(metres(long, turned), "1.234,57 m");
        assert_eq!(metres(long, |f| f.decimal_mark = some("")), "1,234.57 m");
        assert_eq!(metres(long, |f| f.before_unit = some("")), "1,234.57m");
        assert_eq!(metres(long, |f| f.after_unit = some(".")), "1,234.57 m.");
        let first = |f: &mut NumberFormat| f.unit_place = Some(UnitPlace::Before);
        assert_eq!(metres(long, first), "m 1,234.57");
        let price = |f: &mut NumberFormat| {
            first(f);
            f.unit = "$".to_owned();
            (f.before_unit, f.after_unit) = (some(""), some(""));
        };
        assert_eq!(metres(long, price), "$1,234.57");
        assert_eq!(metres(-long, price), "$-1,234.57");
        // No fraction at all.
        let whole = |style| move |f: &mut NumberFormat| f.fraction = Some(style);
        assert_eq!(metres(1234.5, whole(FractionStyle::Round)), "1,235 m");
        assert_eq!(metres(1234.9, whole(FractionStyle::Truncate)), "1,234 m");
    }

    /// `/F /F` is over `/D`, sixteen where it is not said, and in its lowest terms unless
    /// it is to be exact.
    #[test]
    fn a_fraction_is_over_its_denominator() {
        let over = |value: f64, exact: bool| {
            metres(value, |format| {
                (format.fraction, format.exact) = (Some(FractionStyle::Fraction), Some(exact));
            })
        };
        for (value, reduced, exact) in [
            (2.3125, "2 5/16 m", "2 5/16 m"),
            (2.5, "2 1/2 m", "2 8/16 m"),
            (0.5, "1/2 m", "8/16 m"),
            (0.01, "0 m", "0/16 m"),
            (2.99, "3 m", "3 0/16 m"),
            (3.0, "3 m", "3 m"),
        ] {
            assert_eq!(over(value, false), reduced, "{value}");
            assert_eq!(over(value, true), exact, "{value}");
        }
    }

    /// A precision that Table 263 does not allow is taken for what it says: a part of a
    /// unit where it is one, and the default where it is none.
    #[test]
    fn a_precision_is_whatever_part_of_a_unit_it_says() {
        let with = |value: f64, of: i64| metres(value, |format| format.precision = Some(of));
        assert_eq!(with(3.17, 20), "3.15 m");
        assert_eq!(with(3.17, 1), "3 m");
        assert_eq!(with(3.7, 1), "4 m");
        for none in [0, -100, i64::MIN] {
            assert_eq!(with(3.17, none), "3.17 m", "{none}");
        }
        assert_eq!(with(3.17, i64::MAX), "3.17 m");
    }

    /// However large the number and whatever the labels, there is a text or a reason.
    #[test]
    fn what_cannot_be_written_is_refused() {
        assert_eq!(metres(1e21, |_| {}), "1,000,000,000,000,000,000,000 m");
        let one = |format: NumberFormat| [format];
        let metre = NumberFormat::new("m", 1.0);
        let far = |thousands: usize| {
            let mut format = metre.clone();
            format.thousands = Some("-".repeat(thousands));
            text_of(1e9, &one(format)).map(|text| text.len())
        };
        assert_eq!(far(1000), Ok(3012));
        assert_eq!(far(2000), Err(Unmeasured::TooLong));
        for value in [f64::INFINITY, f64::NAN, f64::NEG_INFINITY] {
            assert_eq!(
                text_of(value, &one(metre.clone())),
                Err(Unmeasured::NoNumber)
            );
        }
        assert_eq!(text_of(1.0, &[]), Err(Unmeasured::NoFormats("D")));
        for factor in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let nothing = NumberFormat::new("x", factor);
            let refused = Err(Unmeasured::NoFormats("D"));
            assert_eq!(text_of(1.5, &one(nothing.clone())), refused, "{factor}");
            assert_eq!(text_of(1.5, &[metre.clone(), nothing]), refused, "{factor}");
        }
    }

    fn near(found: f64, wanted: f64) {
        let apart = (found - wanted).abs();
        assert!(
            apart <= 1e-9 * wanted.abs().max(1.0),
            "{found} is not {wanted}"
        );
    }

    /// The lengths of curves that have one in closed form.
    #[test]
    fn a_curve_is_as_long_as_it_is() {
        let length = |points| curve_length(points, MOST_HALVINGS);
        near(
            length([(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (3.0, 0.0)]),
            3.0,
        );
        near(length([(5.0, 5.0); 4]), 0.0);
        // The parabola y = x² from nothing to one, as a cubic.
        let third = 1.0 / 3.0;
        let parabola = [(0.0, 0.0), (third, 0.0), (2.0 * third, third), (1.0, 1.0)];
        let five = 5f64.sqrt();
        near(length(parabola), five / 2.0 + (2.0 + five).ln() / 4.0);
        // Up and down again through a cusp, half of the way.
        let cusp = [(0.0, 0.0), (1.0, 1.0), (0.0, 1.0), (1.0, 0.0)];
        near(length(cusp), 2.0 * 2f64.sqrt() - 1.0);
    }

    /// Twice the area between a curve and where the axes meet is its integral.
    #[test]
    fn a_curve_encloses_what_it_does() {
        // Under y = x² there is a third, and over it to the chord a sixth.
        let third = 1.0 / 3.0;
        let parabola = [(0.0, 0.0), (third, 0.0), (2.0 * third, third), (1.0, 1.0)];
        near(curve_cross(parabola), third);
        // A straight line there from anywhere is the triangle.
        near(
            curve_cross([(1.0, 2.0), (1.0, 2.0), (4.0, 7.0), (4.0, 7.0)]),
            -1.0,
        );
    }

    /// The way round an ellipse: a circle's, a flat one's, and one worked out elsewhere.
    #[test]
    fn an_ellipse_is_as_long_as_it_is() {
        near(around(5.0, 5.0), 10.0 * PI);
        near(around(1.0, 0.0), 4.0);
        near(around(0.0, 1.0), 4.0);
        near(around(0.0, 0.0), 0.0);
        near(around(2.0, 1.0), 9.688_448_220_547_675);
        near(around(1.0, 2.0), 9.688_448_220_547_675);
        near(around(2e150, 1e150), 9.688_448_220_547_675e150);
    }
}
