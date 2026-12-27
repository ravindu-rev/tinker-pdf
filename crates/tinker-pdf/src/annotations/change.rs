//! What a caller changes of an [`Annotation`] before [`crate::annotate::update`]
//! writes it: its points, where it is, and how it is turned.

use tinker_pdf_content::PathSegment;
use tinker_pdf_cos::{appearance, ObjRef, Rect};
use tinker_pdf_math::{atan2, cos, sin, to_degrees, to_radians};

use super::create::PLACED;
use super::payload::Point;
use super::{Annotation, AnnotationKind, AnnotationPayload};
use crate::annotate::Fault;

/// How an annotation that its `/Rect` places — a stamp, a text box, a square — stands
/// turned in it.
///
/// `/Rect` is an upright rectangle, and no entry of an annotation turns it: what does
/// is the matrix of its appearance (12.5.5), which this is read from and written as.
/// [`Annotation::turn`] turns an annotation of any kind.
///
/// A stamp that is read turned, and set upright:
///
/// ```
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder, Turned};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let mut stamp = Annotation::stamp((72.0, 600.0, 192.0, 640.0), "Approved");
/// # stamp.turn(30.0);
/// # let stamp = annotate::add(&mut editor, 0, &stamp)?;
/// let mut read = annotate::read(&editor, stamp).ok_or("no stamp")?;
/// let Turned { degrees, rect } = read.turned.ok_or("it is upright")?;
/// assert!((degrees - 30.0).abs() < 0.01);
/// // Its rectangle is the one round the box that is turned.
/// assert!(read.rect.1 < rect.1 && read.rect.3 > rect.3);
///
/// read.turn(-degrees);
/// annotate::update(&mut editor, stamp, &read)?;
/// let read = annotate::read(&editor, stamp).ok_or("no stamp")?;
/// assert_eq!(read.turned, None);
/// assert!((read.rect.1 - 600.0).abs() < 0.01);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turned {
    /// The angle, counter-clockwise: more than -180 degrees, up to 180, and not none.
    pub degrees: f64,
    /// The box it is drawn in as it is before it is turned about its middle, as
    /// [`Annotation::rect`] is given.
    pub rect: (f64, f64, f64, f64),
}

/// The least angle that is a turn, in degrees, and more than a matrix written in single
/// precision is out by.
const LEAST: f64 = 1e-4;

/// `degrees` as the one of the same direction that is more than -180 and up to 180, and
/// none where it is as good as that.
fn direction(degrees: f64) -> f64 {
    let turned = degrees.rem_euclid(360.0);
    let turned = if turned > 180.0 {
        turned - 360.0
    } else {
        turned
    };
    if turned.abs() < LEAST {
        0.0
    } else {
        turned
    }
}

/// The cosine and the sine of `degrees`, which of a number of quarter turns are exact.
fn cosine_and_sine(degrees: f64) -> (f64, f64) {
    match direction(degrees) {
        0.0 => (1.0, 0.0),
        90.0 => (0.0, 1.0),
        180.0 => (-1.0, 0.0),
        -90.0 => (0.0, -1.0),
        slant => (cos(to_radians(slant)), sin(to_radians(slant))),
    }
}

impl Turned {
    /// How `stands` says an annotation is turned: to a millionth of a degree and of a
    /// unit, which is more than a file's matrix and `/Rect` say and less than reading them
    /// is out by.
    pub(super) fn read(stands: &appearance::Turned) -> Turned {
        let millionth = |value: f64| (value * 1e6).round() / 1e6 + 0.0;
        let Rect { x0, y0, x1, y1 } = stands.rect;
        let degrees = millionth(to_degrees(atan2(stands.sin, stands.cos)));
        Turned {
            degrees: if degrees <= -180.0 { 180.0 } else { degrees },
            rect: (millionth(x0), millionth(y0), millionth(x1), millionth(y1)),
        }
    }

    /// The same as an appearance is stood by it, or `None` where it is no turn.
    ///
    /// # Errors
    ///
    /// The entry that cannot say it, and why: `/Rect` for a box that encloses nothing or
    /// is not finite, and `/AP` for an angle that is not.
    pub(crate) fn stands(&self) -> Result<Option<appearance::Turned>, (&'static str, Fault)> {
        if !self.degrees.is_finite() {
            return Err(("AP", Fault::NotFinite));
        }
        let (x0, y0, x1, y1) = self.rect;
        if ![x0, y0, x1, y1].iter().all(|side| side.is_finite()) {
            return Err(("Rect", Fault::NotFinite));
        }
        let rect = Rect {
            x0: x0.min(x1),
            y0: y0.min(y1),
            x1: x0.max(x1),
            y1: y0.max(y1),
        };
        if rect.is_empty() {
            return Err(("Rect", Fault::OutOfRange));
        }
        let (cos, sin) = cosine_and_sine(self.degrees);
        let turned = direction(self.degrees) != 0.0;
        Ok(turned.then_some(appearance::Turned { rect, cos, sin }))
    }
}

/// The corners of `rect`.
pub(crate) fn sides(rect: Rect) -> (f64, f64, f64, f64) {
    (rect.x0, rect.y0, rect.x1, rect.y1)
}

/// A point turned about another.
fn turned_about((x, y): Point, (cx, cy): Point, (cos, sin): (f64, f64)) -> Point {
    let (across, up) = (x - cx, y - cy);
    (cx + across * cos - up * sin, cy + across * sin + up * cos)
}

/// Calls `each` with every point of `path`.
fn each_of_path(path: &mut [PathSegment], mut each: impl FnMut(&mut f64, &mut f64)) {
    for segment in path {
        match segment {
            PathSegment::MoveTo { x, y } | PathSegment::LineTo { x, y } => each(x, y),
            PathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => {
                each(x1, y1);
                each(x2, y2);
                each(x3, y3);
            }
            PathSegment::Close => {}
        }
    }
}

impl Annotation {
    /// Whether where the annotation is, is what its own points say: a line, a polygon,
    /// a polyline, ink, a text markup, and a redaction or a link over quadrilaterals. Any
    /// other is where its `/Rect` is.
    pub(crate) fn is_placed_by_points(&self) -> bool {
        match self.kind {
            AnnotationKind::Line
            | AnnotationKind::Polygon
            | AnnotationKind::PolyLine
            | AnnotationKind::Ink
            | AnnotationKind::Highlight
            | AnnotationKind::Underline
            | AnnotationKind::Squiggly
            | AnnotationKind::StrikeOut => true,
            _ => matches!(
                &self.payload,
                AnnotationPayload::Link { quads, .. } | AnnotationPayload::Redact { quads, .. }
                    if !quads.is_empty()
            ),
        }
    }

    /// The first point that its own entries have of where the annotation is, and where they
    /// have none the lower left corner of its rectangle.
    pub(crate) fn first_point(&self) -> Point {
        let of_path = |path: &[PathSegment]| {
            path.iter().find_map(|segment| match segment {
                PathSegment::MoveTo { x, y } | PathSegment::LineTo { x, y } => Some((*x, *y)),
                PathSegment::CurveTo { x1, y1, .. } => Some((*x1, *y1)),
                PathSegment::Close => None,
            })
        };
        let first = match &self.payload {
            AnnotationPayload::Link { quads, .. }
            | AnnotationPayload::TextMarkup { quads }
            | AnnotationPayload::Redact { quads, .. } => quads.first().map(|[x, y, ..]| (*x, *y)),
            AnnotationPayload::FreeText { callout, .. } => callout.first().copied(),
            AnnotationPayload::Line { line, .. } => line.map(|(from, _)| from),
            AnnotationPayload::Polygon { vertices, path, .. } => {
                vertices.first().copied().or_else(|| of_path(path))
            }
            AnnotationPayload::Ink { strokes, path } => strokes
                .iter()
                .flatten()
                .next()
                .copied()
                .or_else(|| of_path(path)),
            _ => None,
        };
        first.unwrap_or((self.rect.0, self.rect.1))
    }

    /// Calls `each` with every point the annotation's own entries have.
    fn each_point(&mut self, mut each: impl FnMut(&mut f64, &mut f64)) {
        match &mut self.payload {
            AnnotationPayload::Link { quads, .. }
            | AnnotationPayload::TextMarkup { quads }
            | AnnotationPayload::Redact { quads, .. } => {
                for corner in quads.iter_mut().flat_map(|quad| quad.chunks_exact_mut(2)) {
                    if let [x, y] = corner {
                        each(x, y);
                    }
                }
            }
            AnnotationPayload::FreeText { callout, .. } => {
                callout.iter_mut().for_each(|(x, y)| each(x, y));
            }
            AnnotationPayload::Line {
                line: Some((from, to)),
                ..
            } => [from, to].into_iter().for_each(|(x, y)| each(x, y)),
            AnnotationPayload::Polygon { vertices, path, .. } => {
                vertices.iter_mut().for_each(|(x, y)| each(x, y));
                each_of_path(path, each);
            }
            AnnotationPayload::Ink { strokes, path } => {
                strokes.iter_mut().flatten().for_each(|(x, y)| each(x, y));
                each_of_path(path, each);
            }
            _ => {}
        }
    }

    /// The middle of the box the annotation is drawn in, or, of one that its own points
    /// place, the mean of those, which is where it was once it has been turned about it.
    fn middle(&mut self) -> Option<Point> {
        if !self.is_placed_by_points() {
            let (x0, y0, x1, y1) = self.turned.map_or(self.rect, |turned| turned.rect);
            return Some(((x0 + x1) / 2.0, (y0 + y1) / 2.0));
        }
        let (mut count, mut across, mut up) = (0.0, 0.0, 0.0);
        self.each_point(|x, y| {
            count += 1.0;
            across += *x;
            up += *y;
        });
        (count > 0.0).then_some((across / count, up / count))
    }

    /// Turns the annotation counter-clockwise about its middle:
    /// [`Annotation::turn_about`] the middle of its box, or the mean of its points.
    ///
    /// ```
    /// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(612.0, 792.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// let mut stamp = Annotation::stamp((72.0, 600.0, 192.0, 640.0), "Draft");
    /// assert!(stamp.turn(20.0));
    /// let stamp = annotate::add(&mut editor, 0, &stamp)?;
    /// let turned = annotate::read(&editor, stamp).and_then(|stamp| stamp.turned);
    /// assert_eq!(turned.map(|turned| turned.degrees.round()), Some(20.0));
    ///
    /// // The window that a note is read in is always upright.
    /// assert!(!Annotation::popup_window(stamp, (300.0, 600.0, 500.0, 700.0)).turn(20.0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn turn(&mut self, degrees: f64) -> bool {
        self.middle()
            .is_some_and(|middle| self.turn_about(degrees, middle))
    }

    /// Turns the annotation counter-clockwise about a point of the page, `degrees` more
    /// than it is.
    ///
    /// Of one that its own points place, those are turned, and its [`Annotation::rect`]
    /// is made zeros, for it to be worked out as it is written. Any other stands
    /// [`Annotation::turned`], a text box with its callout, and its rectangle is the
    /// upright one round that; a redaction or a link that is all of its rectangle is made
    /// one over the quadrilateral the rectangle is turned into, which is what it then
    /// covers.
    ///
    /// False, with nothing changed, for a pop-up window, which is always upright, a
    /// widget, which its field turns (Table 189's `/R`), an entry that is no annotation,
    /// one that says nothing of where it is, and an angle or a point that is not finite.
    ///
    /// An arrow that is swung a quarter round the place it starts from:
    ///
    /// ```
    /// # use tinker_pdf::{Annotation, AnnotationPayload};
    /// let mut arrow = Annotation::line((100.0, 100.0), (200.0, 100.0));
    /// *arrow.endings_mut().ok_or("no ends")? = ("None".to_string(), "OpenArrow".to_string());
    /// assert!(arrow.turn_about(90.0, (100.0, 100.0)));
    ///
    /// let AnnotationPayload::Line { line: Some((from, to)), .. } = arrow.payload else {
    ///     return Err("a line has two ends".into());
    /// };
    /// assert_eq!(from, (100.0, 100.0));
    /// assert_eq!((to.0.round(), to.1.round()), (100.0, 200.0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn turn_about(&mut self, degrees: f64, centre: Point) -> bool {
        let upright = matches!(
            self.kind,
            AnnotationKind::Popup
                | AnnotationKind::Widget
                | AnnotationKind::Unnamed
                | AnnotationKind::Unreadable
        );
        let finite = [degrees, centre.0, centre.1].iter().all(|v| v.is_finite());
        if upright || !finite || self.middle().is_none() {
            return false;
        }
        let by = cosine_and_sine(degrees);
        if self.is_placed_by_points() {
            self.each_point(|x, y| (*x, *y) = turned_about((*x, *y), centre, by));
            self.rect = PLACED;
            return true;
        }

        let was = self.turned.unwrap_or(Turned {
            degrees: 0.0,
            rect: self.rect,
        });
        let Ok(stood) = was.stands() else {
            return false;
        };
        let (x0, y0, x1, y1) = was.rect;
        let (x, y) = turned_about(((x0 + x1) / 2.0, (y0 + y1) / 2.0), centre, by);
        let (wide, high) = ((x1 - x0).abs() / 2.0, (y1 - y0).abs() / 2.0);
        let is = Turned {
            degrees: direction(was.degrees + degrees),
            rect: (x - wide, y - high, x + wide, y + high),
        };
        if let AnnotationPayload::Link { quads, .. } | AnnotationPayload::Redact { quads, .. } =
            &mut self.payload
        {
            let (left, right) = (-wide, wide);
            let corners = if self.kind == AnnotationKind::Link {
                // Round it, from the lower left (Table 173).
                [(left, -high), (right, -high), (right, high), (left, high)]
            } else {
                [(left, high), (right, high), (left, -high), (right, -high)]
            };
            let around = cosine_and_sine(is.degrees);
            let corners = corners.map(|(dx, dy)| turned_about((x + dx, y + dy), (x, y), around));
            let [(ax, ay), (bx, by), (cx, cy), (dx, dy)] = corners;
            *quads = vec![[ax, ay, bx, by, cx, cy, dx, dy]];
            (self.rect, self.turned) = (PLACED, None);
            return true;
        }
        let Ok(stands) = is.stands() else {
            return false;
        };
        self.each_point(|x, y| (*x, *y) = turned_about((*x, *y), centre, by));
        if let Some(inside) = self.differences_mut() {
            let of_box = match &stood {
                Some(stood) => stood.inside_box(*inside),
                None => *inside,
            };
            *inside = stands.map_or(of_box, |stands| stands.inside_around(of_box));
        }
        self.rect = stands.map_or(is.rect, |stands| sides(stands.around()));
        self.turned = stands.map(|_| is);
        true
    }

    /// Moves the annotation, with everything of it that says where it is: its rectangle,
    /// its box where it is turned, its points and its callout.
    ///
    /// One that is moved whole is drawn by the appearance it had, whoever drew that.
    ///
    /// ```
    /// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(612.0, 792.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # annotate::add(&mut editor, 0, &Annotation::text((72.0, 700.0, 92.0, 720.0), "Check."))?;
    /// # annotate::add(&mut editor, 0, &Annotation::line((100.0, 700.0), (200.0, 650.0)))?;
    /// // What somebody wrote on a page goes down with its text, by half an inch.
    /// for mut annotation in annotate::on_page(&editor, 0).ok_or("no page")?.annotations {
    ///     annotation.move_by(0.0, -36.0);
    ///     let reference = annotation.reference.ok_or("held in the page")?;
    ///     annotate::update(&mut editor, reference, &annotation)?;
    /// }
    /// let moved = annotate::on_page(&editor, 0).ok_or("no page")?.annotations;
    /// assert_eq!(moved[0].rect, (72.0, 664.0, 92.0, 684.0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn move_by(&mut self, across: f64, up: f64) {
        let moved =
            |(x0, y0, x1, y1): (f64, f64, f64, f64)| (x0 + across, y0 + up, x1 + across, y1 + up);
        if self.rect != PLACED {
            self.rect = moved(self.rect);
        }
        if let Some(turned) = &mut self.turned {
            turned.rect = moved(turned.rect);
        }
        self.each_point(|x, y| {
            *x += across;
            *y += up;
        });
    }

    /// `/RD`, where the subtype's table has it and the annotation does.
    fn differences_mut(&mut self) -> Option<&mut [f64; 4]> {
        match &mut self.payload {
            AnnotationPayload::FreeText {
                rect_differences, ..
            }
            | AnnotationPayload::Shape {
                rect_differences, ..
            }
            | AnnotationPayload::Caret {
                rect_differences, ..
            } => rect_differences.as_mut(),
            _ => None,
        }
    }

    /// The vertices of a polygon or a polyline (`/Vertices`), to add to, to change and to
    /// clear; `None` for an annotation that has none to have.
    ///
    /// ```
    /// # use tinker_pdf::Annotation;
    /// // The outline of a room gets another corner.
    /// let mut outline = Annotation::polygon(&[(100.0, 100.0), (300.0, 100.0), (300.0, 200.0)]);
    /// outline.vertices_mut().ok_or("no corners")?.push((100.0, 200.0));
    /// assert_eq!(outline.vertices_mut().map(|corners| corners.len()), Some(4));
    /// assert!(Annotation::circle((0.0, 0.0, 9.0, 9.0)).vertices_mut().is_none());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn vertices_mut(&mut self) -> Option<&mut Vec<Point>> {
        match &mut self.payload {
            AnnotationPayload::Polygon { vertices, .. } => Some(vertices),
            _ => None,
        }
    }

    /// The strokes of an ink annotation (`/InkList`), each the points it goes through;
    /// `None` for any other.
    ///
    /// ```
    /// # use tinker_pdf::Annotation;
    /// // A pen goes on from where it is, is lifted, and is set down again.
    /// let mut drawn = Annotation::ink(&[vec![(100.0, 100.0), (110.0, 120.0)]]);
    /// let strokes = drawn.strokes_mut().ok_or("nothing is drawn")?;
    /// strokes[0].push((120.0, 100.0));
    /// strokes.push(vec![(104.0, 108.0), (116.0, 108.0)]);
    /// assert_eq!(strokes.iter().map(Vec::len).collect::<Vec<_>>(), [3, 2]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn strokes_mut(&mut self) -> Option<&mut Vec<Vec<Point>>> {
        match &mut self.payload {
            AnnotationPayload::Ink { strokes, .. } => Some(strokes),
            _ => None,
        }
    }

    /// The path of a polygon, a polyline or an ink annotation that has curves (`/Path`,
    /// ISO 32000-2), which is drawn in the place of its points; `None` for any other.
    ///
    /// An outline with one side that is round:
    ///
    /// ```
    /// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder, PathSegment};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(612.0, 792.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// let mut outline = Annotation::polygon(&[(10.0, 10.0), (90.0, 10.0), (50.0, 60.0)]);
    /// *outline.path_mut().ok_or("no path")? = vec![
    ///     PathSegment::MoveTo { x: 10.0, y: 10.0 },
    ///     PathSegment::LineTo { x: 90.0, y: 10.0 },
    ///     PathSegment::CurveTo { x1: 90.0, y1: 60.0, x2: 10.0, y2: 60.0, x3: 10.0, y3: 10.0 },
    /// ];
    /// let outline = annotate::add(&mut editor, 0, &outline)?;
    /// let mut read = annotate::read(&editor, outline).ok_or("no outline")?;
    /// assert_eq!(read.path_mut().map(|path| path.len()), Some(3));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn path_mut(&mut self) -> Option<&mut Vec<PathSegment>> {
        match &mut self.payload {
            AnnotationPayload::Polygon { path, .. } | AnnotationPayload::Ink { path, .. } => {
                Some(path)
            }
            _ => None,
        }
    }

    /// The quadrilaterals of a text markup, a redaction or a link (`/QuadPoints`), each
    /// given as [`Annotation::highlight`]'s are, and a link's counter-clockwise from its
    /// lower left corner (Table 173); `None` for any other.
    ///
    /// A link over words that go on in the next line, which is only where the words are:
    ///
    /// ```
    /// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder, Target};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(612.0, 792.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// let mut link = Annotation::link((0.0, 0.0, 0.0, 0.0));
    /// let quads = link.quads_mut().ok_or("a link has places")?;
    /// quads.push([400.0, 700.0, 540.0, 700.0, 540.0, 712.0, 400.0, 712.0]);
    /// quads.push([72.0, 686.0, 130.0, 686.0, 130.0, 698.0, 72.0, 698.0]);
    /// let target = Target::Uri("https://example.com/terms".to_string());
    /// let link = annotate::add_link(&mut editor, 0, &link, &target)?;
    ///
    /// let read = annotate::read(&editor, link).ok_or("no link")?;
    /// assert!(read.rect.0 <= 72.0 && read.rect.2 >= 540.0, "its rectangle holds both");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn quads_mut(&mut self) -> Option<&mut Vec<[f64; 8]>> {
        match &mut self.payload {
            AnnotationPayload::TextMarkup { quads }
            | AnnotationPayload::Redact { quads, .. }
            | AnnotationPayload::Link { quads, .. } => Some(quads),
            _ => None,
        }
    }

    /// The callout of a text box (`/CL`), two points or three; `None` for any other
    /// annotation.
    ///
    /// ```
    /// # use tinker_pdf::Annotation;
    /// let from = [(320.0, 500.0), (250.0, 620.0), (192.0, 620.0)];
    /// let look = "/Helv 12 Tf 0 g";
    /// let mut text = Annotation::callout((72.0, 600.0, 192.0, 640.0), "This valve", look, &from);
    /// // It is about another valve: the first point of the line is what it is about.
    /// text.callout_mut().ok_or("no line")?[0] = (320.0, 460.0);
    /// assert_eq!(text.callout_mut().map(|line| line[0]), Some((320.0, 460.0)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn callout_mut(&mut self) -> Option<&mut Vec<Point>> {
        match &mut self.payload {
            AnnotationPayload::FreeText { callout, .. } => Some(callout),
            _ => None,
        }
    }

    /// The endings of a line or a polyline (`/LE`), where it starts and where it ends,
    /// each by its name in Table 176; `None` for any other, a polygon among them, which
    /// does neither.
    pub fn endings_mut(&mut self) -> Option<&mut (String, String)> {
        match &mut self.payload {
            AnnotationPayload::Line { endings, .. } => Some(endings),
            AnnotationPayload::Polygon { endings, .. } if self.kind == AnnotationKind::PolyLine => {
                Some(endings)
            }
            _ => None,
        }
    }

    /// Whether a note or a pop-up window is open when its page is first shown (`/Open`,
    /// Tables 172 and 183), each saying so of itself; `None` for any other annotation,
    /// which is neither open nor closed.
    ///
    /// ```
    /// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(612.0, 792.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// // A note that whoever opens the page is to see at once.
    /// let mut note = Annotation::text((72.0, 700.0, 92.0, 720.0), "Sign on page 3.");
    /// *note.open_mut().ok_or("not one that opens")? = true;
    /// let note = annotate::add(&mut editor, 0, &note)?;
    /// let mut read = annotate::read(&editor, note).ok_or("no note")?;
    /// assert_eq!(read.open_mut(), Some(&mut true));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn open_mut(&mut self) -> Option<&mut bool> {
        match &mut self.payload {
            AnnotationPayload::Text { open, .. } | AnnotationPayload::Popup { open } => Some(open),
            _ => None,
        }
    }

    /// What the annotation replies to, where it does and is not grouped with it.
    pub(crate) fn replies_to(&self) -> Option<ObjRef> {
        let grouped = self.reply_type.as_deref() == Some("Group");
        self.in_reply_to.filter(|_| !grouped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECT: (f64, f64, f64, f64) = (10.0, 20.0, 50.0, 40.0);
    /// The corners of [`RECT`] as a text markup has them, and as a link has.
    const ROWS: [f64; 8] = [10.0, 40.0, 50.0, 40.0, 10.0, 20.0, 50.0, 20.0];

    /// Every point the annotation's own entries have.
    fn points_of(annotation: &Annotation) -> Vec<Point> {
        let mut points = Vec::new();
        let mut annotation = annotation.clone();
        annotation.each_point(|x, y| points.push((*x, *y)));
        points
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn are_near(found: &[Point], stated: &[Point]) -> bool {
        let mut pairs = found.iter().zip(stated);
        found.len() == stated.len() && pairs.all(|(a, b)| near(a.0, b.0) && near(a.1, b.1))
    }

    fn is_near(found: (f64, f64, f64, f64), stated: (f64, f64, f64, f64)) -> bool {
        let corners = |(x0, y0, x1, y1)| [(x0, y0), (x1, y1)];
        are_near(&corners(found), &corners(stated))
    }

    /// Whether `annotation` stands turned by `degrees`, its box `rect`.
    fn stands(annotation: &Annotation, degrees: f64, rect: (f64, f64, f64, f64)) -> bool {
        let turned = annotation.turned.expect("it is turned");
        near(turned.degrees, degrees) && is_near(turned.rect, rect)
    }

    fn curve() -> Vec<PathSegment> {
        vec![
            PathSegment::MoveTo { x: 0.0, y: 0.0 },
            PathSegment::LineTo { x: 4.0, y: 0.0 },
            PathSegment::CurveTo {
                x1: 4.0,
                y1: 2.0,
                x2: 0.0,
                y2: 2.0,
                x3: 0.0,
                y3: 6.0,
            },
            PathSegment::Close,
        ]
    }

    /// An angle is the one of its direction that is more than half a turn back and up to
    /// half a turn on, and a quarter turn has a cosine and a sine of whole numbers
    /// however often it goes round.
    #[test]
    fn an_angle_is_the_one_of_its_direction() {
        for (degrees, is) in [
            (0.0, 0.0),
            (360.0, 0.0),
            (-720.0, 0.0),
            (0.00001, 0.0),
            (-0.00001, 0.0),
            (359.99999, 0.0),
            (30.0, 30.0),
            (180.0, 180.0),
            (-180.0, 180.0),
            (181.0, -179.0),
            (-90.0, -90.0),
            (630.0, -90.0),
        ] {
            assert!(near(direction(degrees), is), "{degrees}: {is}");
        }
        for (degrees, exact) in [
            (720.0, (1.0, 0.0)),
            (90.0, (0.0, 1.0)),
            (-270.0, (0.0, 1.0)),
            (-540.0, (-1.0, 0.0)),
            (3690.0, (0.0, 1.0)),
            (-90.0, (0.0, -1.0)),
        ] {
            assert_eq!(cosine_and_sine(degrees), exact, "{degrees}");
        }
        let (cos, sin) = cosine_and_sine(30.0);
        assert!(near(cos, 3f64.sqrt() / 2.0) && near(sin, 0.5));
    }

    /// What its own points place is turned by turning them, those of its path with them,
    /// about the mean of all, and its rectangle is left to be worked out; turned as far
    /// again, and back, it is where it was.
    #[test]
    fn what_its_points_place_is_turned_by_them() {
        let of_path = |mut annotation: Annotation| {
            *annotation.path_mut().expect("it can have a path") = curve();
            annotation
        };
        let quads = [ROWS];
        let link = {
            let mut link = Annotation::redact(&quads);
            link.kind = AnnotationKind::Link;
            link.payload = AnnotationPayload::Link {
                highlight: "I".into(),
                quads: quads.to_vec(),
            };
            link
        };
        let round = [(30.0, 30.0), (40.0, 30.0), (40.0, 42.0)];
        // One point after another, a quarter turn round their mean: (x, y) from it is
        // (-y, x) then.
        let marked = [(20.0, 10.0), (20.0, 50.0), (40.0, 10.0), (40.0, 50.0)];
        for (made, turned) in [
            (
                Annotation::line((10.0, 10.0), (30.0, 20.0)),
                vec![(25.0, 5.0), (15.0, 25.0)],
            ),
            (
                Annotation::polygon(&round),
                vec![
                    (110.0 / 3.0 + 4.0, 34.0 - 20.0 / 3.0),
                    (110.0 / 3.0 + 4.0, 34.0 + 10.0 / 3.0),
                    (110.0 / 3.0 - 8.0, 34.0 + 10.0 / 3.0),
                ],
            ),
            (
                Annotation::ink(&[vec![(0.0, 0.0), (10.0, 0.0)], vec![(5.0, 9.0)]]),
                vec![(8.0, -2.0), (8.0, 8.0), (-1.0, 3.0)],
            ),
            // About (2, 2): the vertices (0, 0) and (6, 4), and the curve's five points.
            (
                of_path(Annotation::polyline(&[(0.0, 0.0), (6.0, 4.0)])),
                vec![
                    (4.0, 0.0),
                    (0.0, 6.0),
                    (4.0, 0.0),
                    (4.0, 4.0),
                    (2.0, 4.0),
                    (2.0, 0.0),
                    (-2.0, 0.0),
                ],
            ),
            (Annotation::highlight(&quads), marked.to_vec()),
            (Annotation::redact(&quads), marked.to_vec()),
            (link, marked.to_vec()),
        ] {
            let what = made.kind.clone();
            let mut annotation = made.clone();
            annotation.rect = (0.0, 0.0, 100.0, 100.0);
            assert!(annotation.turn(90.0), "{what:?}");
            let points = points_of(&annotation);
            assert!(are_near(&points, &turned), "{what:?}: {points:?}");
            assert_eq!((annotation.rect, annotation.turned), (PLACED, None));
            assert!(annotation.turn(33.0) && annotation.turn(-123.0));
            let back = points_of(&annotation);
            assert!(are_near(&back, &points_of(&made)), "{what:?}: {back:?}");
        }

        let mut line = Annotation::line((10.0, 0.0), (20.0, 5.0));
        assert!(line.turn_about(-90.0, (0.0, 0.0)));
        assert_eq!(points_of(&line), [(0.0, -10.0), (5.0, -20.0)]);
        let mut empty = Annotation::highlight(&[]);
        assert!(!empty.turn(90.0), "nothing says where it is");
        assert_eq!(empty, Annotation::highlight(&[]));
    }

    /// What its rectangle places stands turned in the rectangle round it, by as much more
    /// each time; once round, it is no longer turned.
    #[test]
    fn what_its_rectangle_places_stands_turned() {
        for made in [
            Annotation::stamp(RECT, "Draft"),
            Annotation::square(RECT),
            Annotation::circle(RECT),
            Annotation::text(RECT, "A"),
            Annotation::caret(RECT),
            Annotation::free_text(RECT, "A", "/Helv 9 Tf"),
            Annotation::projection(RECT),
        ] {
            let what = made.kind.clone();
            let mut annotation = made.clone();
            assert!(annotation.turn(90.0), "{what:?}");
            assert_eq!(annotation.rect, (20.0, 10.0, 40.0, 50.0), "{what:?}");
            assert!(stands(&annotation, 90.0, RECT), "{what:?}");
            // Forty by twenty at thirty degrees and at a hundred and twenty.
            assert!(annotation.turn(30.0));
            assert!(stands(&annotation, 120.0, RECT), "{what:?}");
            let (wide, high) = (20.0 + 10.0 * 3f64.sqrt(), 20.0 * 3f64.sqrt() + 10.0);
            let round = (
                30.0 - wide / 2.0,
                30.0 - high / 2.0,
                30.0 + wide / 2.0,
                30.0 + high / 2.0,
            );
            assert!(is_near(annotation.rect, round), "{what:?}: {annotation:?}");
            assert!(annotation.turn(-120.0));
            assert_eq!(annotation, made, "{what:?}: turned back");
        }

        // About a corner of the page its middle goes round with it.
        let mut stamp = Annotation::stamp(RECT, "Draft");
        assert!(stamp.turn_about(180.0, (0.0, 0.0)));
        assert_eq!(stamp.rect, (-50.0, -40.0, -10.0, -20.0));
        assert!(stands(&stamp, 180.0, stamp.rect));
        assert!(stamp.turn_about(90.0, (0.0, 0.0)));
        assert!(stands(&stamp, -90.0, (10.0, -40.0, 50.0, -20.0)));
        assert_eq!(stamp.rect, (20.0, -50.0, 40.0, -10.0));
    }

    /// What `/RD` leaves on each side of a box goes round with the side, a callout's
    /// points with the box, and what is inside a turned box is said of the rectangle
    /// round it.
    #[test]
    fn what_goes_with_a_box_turns_with_it() {
        let inside = [1.0, 2.0, 3.0, 4.0];
        let of = |annotation: &mut Annotation| *annotation.differences_mut().expect("/RD");
        for mut made in [
            Annotation::square(RECT),
            Annotation::caret(RECT),
            Annotation::free_text(RECT, "A", "/Helv 9 Tf"),
        ] {
            match &mut made.payload {
                AnnotationPayload::Shape {
                    rect_differences, ..
                }
                | AnnotationPayload::Caret {
                    rect_differences, ..
                }
                | AnnotationPayload::FreeText {
                    rect_differences, ..
                } => *rect_differences = Some(inside),
                other => panic!("{other:?}"),
            }
            // The top is to the left then, the right on top, the bottom to the right.
            assert!(made.turn(90.0));
            assert_eq!(of(&mut made), [2.0, 3.0, 4.0, 1.0]);
            assert!(made.turn(90.0));
            assert_eq!(of(&mut made), [3.0, 4.0, 1.0, 2.0]);
            assert!(made.turn(-180.0));
            assert_eq!((of(&mut made), made.rect), (inside, RECT));
            assert_eq!(made.turned, None);
            // Of an eighth of a turn, as much of each side as of the box's.
            assert!(made.turn(45.0));
            let round = (40.0 + 20.0) / 2f64.sqrt();
            let found = of(&mut made);
            let share = [1.0 / 40.0, 2.0 / 20.0, 3.0 / 40.0, 4.0 / 20.0];
            assert!(
                found.iter().zip(share).all(|(f, s)| near(*f, s * round)),
                "{found:?}"
            );
            assert!(made.turn(-45.0));
            assert!(of(&mut made).iter().zip(inside).all(|(a, b)| near(*a, b)));
        }

        let line = [(0.0, 10.0), (5.0, 30.0), (10.0, 30.0)];
        let mut callout = Annotation::callout(RECT, "A", "/Helv 9 Tf", &line);
        assert!(callout.turn(90.0));
        let points = callout.callout_mut().expect("a callout").clone();
        // About (30, 30), the middle of the box.
        assert_eq!(points, [(50.0, 0.0), (30.0, 5.0), (30.0, 10.0)]);
    }

    /// A redaction and a link that are all of their rectangle are over the quadrilateral
    /// it is turned into, whose corners each has in its own order.
    #[test]
    fn a_rectangle_that_is_covered_is_covered_turned() {
        let mut redaction = Annotation::redact_rect(RECT);
        assert!(redaction.turn(90.0));
        assert_eq!((redaction.rect, redaction.turned), (PLACED, None));
        // Its top to the left: upper left, upper right, lower left, lower right.
        let turned = [20.0, 10.0, 20.0, 50.0, 40.0, 10.0, 40.0, 50.0];
        assert_eq!(redaction.quads_mut(), Some(&mut vec![turned]));

        let mut link = Annotation::redact_rect(RECT);
        link.kind = AnnotationKind::Link;
        link.payload = AnnotationPayload::Link {
            highlight: "I".into(),
            quads: Vec::new(),
        };
        assert!(link.turn(90.0));
        // Lower left, lower right, upper right, upper left.
        let turned = [40.0, 10.0, 40.0, 50.0, 20.0, 50.0, 20.0, 10.0];
        assert_eq!(link.quads_mut(), Some(&mut vec![turned]));
        assert_eq!(link.rect, PLACED);
    }

    /// What is always upright, what something else turns, and what is no angle, no point
    /// and no box: nothing of the annotation changes.
    #[test]
    fn what_cannot_turn_is_left_as_it_is() {
        let of = |kind: AnnotationKind| {
            let mut annotation = Annotation::projection(RECT);
            annotation.kind = kind;
            annotation.payload = AnnotationPayload::None;
            annotation
        };
        for mut annotation in [
            of(AnnotationKind::Popup),
            of(AnnotationKind::Widget),
            of(AnnotationKind::Unnamed),
            of(AnnotationKind::Unreadable),
            Annotation::square((10.0, 10.0, 10.0, 40.0)),
            Annotation::square((10.0, 10.0, f64::NAN, 40.0)),
            Annotation::ink(&[Vec::new()]),
        ] {
            let was = format!("{annotation:?}");
            assert!(!annotation.turn(90.0), "{was}");
            assert_eq!(format!("{annotation:?}"), was);
        }
        let (square, line) = (
            Annotation::square(RECT),
            Annotation::line((0.0, 0.0), (9.0, 9.0)),
        );
        for made in [square, line] {
            let mut annotation = made.clone();
            assert!(!annotation.turn(f64::NAN) && !annotation.turn(f64::INFINITY));
            assert!(!annotation.turn_about(90.0, (0.0, f64::NEG_INFINITY)));
            assert_eq!(annotation, made);
        }
    }

    /// Everything that says where an annotation is moves with it, and a rectangle that is
    /// to be worked out is still to be.
    #[test]
    fn what_is_moved_is_moved_whole() {
        let mut line = Annotation::line((1.0, 2.0), (3.0, 4.0));
        line.move_by(10.0, -1.0);
        assert_eq!(points_of(&line), [(11.0, 1.0), (13.0, 3.0)]);
        assert_eq!(line.rect, PLACED);
        line.rect = (10.0, 0.0, 14.0, 4.0);
        line.move_by(-10.0, 1.0);
        assert_eq!(points_of(&line), [(1.0, 2.0), (3.0, 4.0)]);
        assert_eq!(line.rect, (0.0, 1.0, 4.0, 5.0));

        let mut ink = Annotation::ink(&[vec![(1.0, 1.0)]]);
        *ink.path_mut().expect("ink has one") = curve();
        ink.move_by(1.0, 2.0);
        assert_eq!(
            points_of(&ink),
            [
                (2.0, 3.0),
                (1.0, 2.0),
                (5.0, 2.0),
                (5.0, 4.0),
                (1.0, 4.0),
                (1.0, 8.0)
            ]
        );

        let mut callout = Annotation::callout(RECT, "A", "/Helv 9 Tf", &[(0.0, 0.0), (9.0, 9.0)]);
        assert!(callout.turn(90.0));
        callout.move_by(5.0, 5.0);
        assert_eq!(callout.rect, (25.0, 15.0, 45.0, 55.0));
        assert!(stands(&callout, 90.0, (15.0, 25.0, 55.0, 45.0)));
        assert!(callout.turn_about(-90.0, (35.0, 35.0)));
        assert_eq!(points_of(&callout), [(5.0, 5.0), (14.0, 14.0)]);
    }

    /// Each entry is handed out by the annotations whose table has it, and by no other.
    #[test]
    fn what_a_table_has_not_is_handed_out_by_none() {
        type Holds = [bool; 7];
        let holds = |annotation: &mut Annotation| -> Holds {
            [
                annotation.vertices_mut().is_some(),
                annotation.strokes_mut().is_some(),
                annotation.path_mut().is_some(),
                annotation.quads_mut().is_some(),
                annotation.callout_mut().is_some(),
                annotation.endings_mut().is_some(),
                annotation.open_mut().is_some(),
            ]
        };
        let points = [(0.0, 0.0), (9.0, 9.0)];
        let sound = ObjRef { num: 9, gen: 0 };
        for (mut annotation, has) in [
            (Annotation::polygon(&points), "vertices path"),
            (Annotation::polyline(&points), "vertices path endings"),
            (Annotation::ink(&[points.to_vec()]), "strokes path"),
            (Annotation::highlight(&[ROWS]), "quads"),
            (Annotation::redact_rect(RECT), "quads"),
            (Annotation::free_text(RECT, "A", "/Helv 9 Tf"), "callout"),
            (Annotation::line(points[0], points[1]), "endings"),
            (Annotation::square(RECT), ""),
            (Annotation::sound(RECT, sound), ""),
            (Annotation::text(RECT, "A"), "open"),
            (Annotation::popup_window(sound, RECT), "open"),
            (Annotation::link(RECT), "quads"),
        ] {
            let entries = [
                "vertices", "strokes", "path", "quads", "callout", "endings", "open",
            ];
            let stated = entries.map(|entry| has.split(' ').any(|one| one == entry));
            assert_eq!(holds(&mut annotation), stated, "{:?}", annotation.kind);
        }
    }
}
