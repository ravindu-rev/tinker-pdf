//! An appearance that stands turned in its annotation's `/Rect` (12.5.5).
//!
//! No entry of an annotation says that it is turned: the `/Matrix` of its appearance
//! does, and `/Rect` is the upright rectangle round what that turns.

use crate::object::Dict;
use crate::pages::Rect;
use crate::resolve::Resolve;
use crate::write::StreamData;

use super::entries::{drawable, numbers_of, points_of, quads_of, rect_of, sane};
use super::paint::{unit, Point};
use super::placed::{apply, box_and_matrix, corners, fit, normal_form, reals, then, Matrix};
use super::subtype_of;

fn middle(rect: Rect) -> Point {
    ((rect.x0 + rect.x1) / 2.0, (rect.y0 + rect.y1) / 2.0)
}

/// The rectangle `wide` by `high` round `(x, y)`.
fn round((x, y): Point, wide: f64, high: f64) -> Rect {
    Rect {
        x0: x - wide / 2.0,
        y0: y - high / 2.0,
        x1: x + wide / 2.0,
        y1: y + high / 2.0,
    }
}

/// How far from square the sides of a turned box may be, as the cosine of the angle
/// between them: a little over half a degree, by which a small one is out where its
/// `/Rect` is written in whole units.
const OUT_OF_SQUARE: f64 = 0.01;

/// The sine of the least angle that is a turn: a matrix written in single precision is
/// out by less.
const LEAST: f64 = 1e-6;

/// How an annotation's appearance stands turned in its `/Rect`: the box it is drawn
/// in, and the angle that box is turned by about its middle.
///
/// ```
/// # use tinker_pdf_cos::appearance::Turned;
/// # use tinker_pdf_cos::Rect;
/// // A label of 80 by 20 that reads upwards.
/// let label = Turned {
///     rect: Rect { x0: 60.0, y0: 40.0, x1: 140.0, y1: 60.0 },
///     cos: 0.0,
///     sin: 1.0,
/// };
/// let around = label.around();
/// assert_eq!((around.width(), around.height()), (20.0, 80.0));
///
/// // Its text is 5 in from its left and 1 from its other sides, and its left is below now.
/// let inside = [5.0, 1.0, 1.0, 1.0];
/// let stated = label.inside_around(inside);
/// assert_eq!(stated, [1.0, 1.0, 1.0, 5.0]);
/// assert_eq!(label.inside_box(stated), inside);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turned {
    /// The box as it is before it is turned, in default user space.
    pub rect: Rect,
    /// The cosine of the angle, which is counter-clockwise.
    pub cos: f64,
    /// The sine of the angle.
    pub sin: f64,
}

/// How the normal appearance of `annotation` stands turned, whoever drew it: its
/// `/BBox`, carried by its `/Matrix` and fitted to `/Rect` as 12.5.5 has it, is an
/// upright rectangle turned.
///
/// `None` for one that is not turned, for one that is mirrored or drawn out of square,
/// for an annotation without one, and for one that is not placed by its `/Rect`: a
/// line, a polygon, ink, a text markup and a redaction over quadrilaterals are where
/// their own points are, `/MK` turns a widget (Table 189), and a link and a pop-up
/// window have no appearance.
#[must_use]
pub fn turned(doc: &dyn Resolve, annotation: &Dict) -> Option<Turned> {
    if !is_placed_by_rect(doc, annotation) {
        return None;
    }
    let rect = rect_of(doc, annotation)?;
    let (bbox, matrix) = box_and_matrix(doc, normal_form(doc, annotation)?);
    let bbox = bbox.and_then(drawable)?;
    let placed = then(matrix, fit(Some(bbox), matrix, rect)?);
    let [a, b, c, d, ..] = placed;
    let across = (a * bbox.width(), b * bbox.width());
    let up = (c * bbox.height(), d * bbox.height());
    let wide = (across.0 * across.0 + across.1 * across.1).sqrt();
    let high = (up.0 * up.0 + up.1 * up.1).sqrt();
    let square = (across.0 * up.0 + across.1 * up.1).abs() <= OUT_OF_SQUARE * wide * high;
    let as_drawn = across.0 * up.1 - across.1 * up.0 > 0.0;
    if !square || !as_drawn {
        return None;
    }
    // Half way between what the one side says and what the other does.
    let (cos, sin) = unit(across.0 / wide + up.1 / high, across.1 / wide - up.0 / high)?;
    if sin.abs() < LEAST && cos > 0.0 {
        return None;
    }
    let rect = drawable(round(apply(placed, middle(bbox)), wide, high))?;
    Some(Turned { rect, cos, sin })
}

/// Whether where `annotation` is, and how large, is what its `/Rect` says, so that how
/// it is turned is its appearance's to say.
fn is_placed_by_rect(doc: &dyn Resolve, annotation: &Dict) -> bool {
    match subtype_of(doc, annotation).as_deref() {
        Some(
            b"Line" | b"Polygon" | b"PolyLine" | b"Ink" | b"Highlight" | b"Underline"
            | b"StrikeOut" | b"Squiggly" | b"Widget" | b"Popup" | b"Link",
        )
        | None => false,
        Some(b"Redact") => quads_of(doc, annotation).is_ok_and(|quads| quads.is_empty()),
        Some(_) => true,
    }
}

impl Turned {
    /// Whether `annotation` can stand so: its `/Rect` is what places it, the box is one
    /// something can be drawn in, and the cosine and the sine are of one angle.
    ///
    /// Plumbing, hidden as [`crate::DocumentEditor::record_copy`] is and for its reason:
    /// an editor refuses what cannot.
    #[doc(hidden)]
    #[must_use]
    pub fn can_stand(&self, doc: &dyn Resolve, annotation: &Dict) -> bool {
        let one = self.cos * self.cos + self.sin * self.sin;
        is_placed_by_rect(doc, annotation)
            && drawable(self.rect).is_some()
            && drawable(self.around()).is_some()
            && (one - 1.0).abs() < LEAST
    }

    /// The upright rectangle round the box as it stands turned, to a billionth of a
    /// unit: what the annotation's `/Rect` is.
    #[must_use]
    pub fn around(&self) -> Rect {
        let (wide, high) = (self.rect.width(), self.rect.height());
        let (cos, sin) = (self.cos.abs(), self.sin.abs());
        let around = round(
            middle(self.rect),
            wide * cos + high * sin,
            wide * sin + high * cos,
        );
        let written = |side: f64| (side * 1e9).round() / 1e9;
        Rect {
            x0: written(around.x0),
            y0: written(around.y0),
            x1: written(around.x1),
            y1: written(around.y1),
        }
    }

    /// The turn, about the middle of the box.
    pub(super) fn matrix(&self) -> Matrix {
        let (x, y) = middle(self.rect);
        let (cos, sin) = (self.cos, self.sin);
        [
            cos,
            sin,
            -sin,
            cos,
            x - x * cos + y * sin,
            y - x * sin - y * cos,
        ]
    }

    /// The turn back.
    pub(super) fn undone(&self) -> Turned {
        Turned {
            sin: -self.sin,
            ..*self
        }
    }

    /// How many quarter turns it is nearest to, counter-clockwise.
    fn quarters(&self) -> usize {
        if self.sin.abs() > self.cos.abs() + LEAST {
            if self.sin > 0.0 {
                1
            } else {
                3
            }
        } else if self.cos > 0.0 {
            0
        } else {
            2
        }
    }

    /// How far inside [`Turned::around`] is what is `inside` the box, as `/RD` says of
    /// either: exactly where the box is turned by quarters, and else as much of each side
    /// as of the one of the box's that is nearest to it.
    #[must_use]
    pub fn inside_around(&self, inside: Inside) -> Inside {
        turned_inside(inside, self.quarters(), self.rect, self.around())
    }

    /// How far inside the box is what is `inside` [`Turned::around`], the other way about
    /// from [`Turned::inside_around`].
    #[must_use]
    pub fn inside_box(&self, inside: Inside) -> Inside {
        turned_inside(inside, 4 - self.quarters(), self.around(), self.rect)
    }

    /// Whether what is drawn for `other` is what is drawn for this one: it is turned by
    /// the same angle, and 12.5.5 fits its box to this one's by scaling it evenly.
    pub(crate) fn is_drawn_as(&self, other: &Turned) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() <= LEAST * a.abs().max(b.abs());
        let (this, that) = (self.rect, other.rect);
        (self.cos - other.cos).abs() < LEAST
            && (self.sin - other.sin).abs() < LEAST
            && near(this.width() * that.height(), that.width() * this.height())
    }

    /// `annotation`, which stands so, as it is before it is turned: its `/Rect` is the
    /// box, and its callout and its `/RD` are turned back with it.
    pub(crate) fn upright(&self, doc: &dyn Resolve, annotation: &Dict) -> Dict {
        let mut upright = annotation.clone();
        upright.insert(doc.intern(b"Rect"), corners(self.rect));
        let callout = numbers_of(doc, annotation, b"CL", 6).ok().flatten();
        if let Some(points) = callout.and_then(|line| points_of(&line).ok()) {
            let back = self.undone().matrix();
            let points = points.into_iter().map(|point| apply(back, point));
            upright.insert(doc.intern(b"CL"), reals(points.flat_map(|(x, y)| [x, y])));
        }
        state_inside(doc, &mut upright, |inside| self.inside_box(inside));
        upright
    }

    /// Takes the `/Rect` of `upright`, the annotation as it is before it is turned, for
    /// the box, which is turned about the middle of the one it was: `annotation` is
    /// given the `/Rect` round that, and the `/RD` it has there.
    pub(crate) fn follow(&mut self, doc: &dyn Resolve, upright: &Dict, annotation: &mut Dict) {
        let Some(rect) = rect_of(doc, upright) else {
            return;
        };
        self.rect = round(
            apply(self.matrix(), middle(rect)),
            rect.width(),
            rect.height(),
        );
        annotation.insert(doc.intern(b"Rect"), corners(self.around()));
        let key = doc.intern(b"RD");
        if let Some(inside) = upright.get(key) {
            annotation.insert(key, inside.clone());
            state_inside(doc, annotation, |inside| self.inside_around(inside));
        }
    }

    /// Stands `form`, whose `/BBox` is the box as it is before it is turned.
    pub(crate) fn stand(&self, doc: &dyn Resolve, form: &mut StreamData) {
        form.dict
            .insert(doc.intern(b"Matrix"), reals(self.matrix()));
    }
}

/// How far inside a rectangle something is, from its left, its top, its right and its
/// bottom, as `/RD` has it.
pub type Inside = [f64; 4];

/// `inside` of a rectangle as large as `from`, for the one as large as `to` that it is
/// turned into by `quarters` quarter turns: as much of each side as it was.
fn turned_inside(inside: Inside, quarters: usize, from: Rect, to: Rect) -> Inside {
    let [left, top, right, bottom] = inside;
    let (wide, high) = (from.width(), from.height());
    // Counter-clockwise, as a quarter turn takes each side to the next.
    let mut sides = [left / wide, bottom / high, right / wide, top / high];
    sides.rotate_right(quarters % 4);
    let [left, bottom, right, top] = sides;
    let (wide, high) = (to.width(), to.height());
    [left * wide, top * high, right * wide, bottom * high]
}

/// Writes the `/RD` of `dict` as `turn` makes it.
fn state_inside(doc: &dyn Resolve, dict: &mut Dict, turn: impl FnOnce(Inside) -> Inside) {
    let inside = numbers_of(doc, dict, b"RD", 4).ok().flatten();
    if let Some(inside) = inside.and_then(|inside| Inside::try_from(inside).ok()) {
        let inside = turn(inside);
        if inside.into_iter().all(sane) {
            dict.insert(doc.intern(b"RD"), reals(inside));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::placed::tests::form;
    use super::super::placed::IDENTITY;
    use super::*;
    use crate::appearance::tests::{form_doc, parsed};
    use crate::doc::CosDocument;

    /// How a stamp over `rect` stands whose appearance has the entries `entries`.
    fn stood(rect: &str, entries: &str) -> Option<Turned> {
        let doc = form_doc("", &[&form(entries, "")]);
        let stamp = format!("<< /Subtype /Stamp /Rect [{rect}] /AP << /N 4 0 R >> >>");
        turned(&doc, &parsed(&doc, &stamp))
    }

    fn near(a: f64, b: f64, by: f64) -> bool {
        (a - b).abs() <= by
    }

    /// Whether `stood` is the box `rect` turned by `degrees`, to `by` units.
    fn is(stood: Option<Turned>, rect: [f64; 4], degrees: f64, by: f64) -> bool {
        let Some(Turned {
            rect: found,
            cos,
            sin,
        }) = stood
        else {
            return false;
        };
        let found = [found.x0, found.y0, found.x1, found.y1];
        let (s, c) = degrees.to_radians().sin_cos();
        near(cos, c, by / 50.0)
            && near(sin, s, by / 50.0)
            && found.iter().zip(rect).all(|(a, b)| near(*a, b, by))
    }

    /// The matrices files turn an appearance by: a quarter turn that is moved back into
    /// the positive quarter and one that is not, half a turn, one in four decimals with
    /// a `/Rect` in whole units, one in single precision, and one whose box is of
    /// another size than it is shown at.
    #[test]
    fn a_turned_appearance_is_read_whoever_turned_it() {
        for matrix in ["0 1 -1 0 50 0", "0 1 -1 0 0 0", "0 2 -2 0 7 7"] {
            let stood = stood(
                "10 20 60 120",
                &format!("/BBox [0 0 100 50] /Matrix [{matrix}]"),
            );
            assert!(
                is(stood, [-15.0, 45.0, 85.0, 95.0], 90.0, 1e-9),
                "{matrix}: {stood:?}"
            );
        }
        let clockwise = stood("10 20 60 120", "/BBox [0 0 200 100] /Matrix [0 -1 1 0 0 0]");
        assert!(
            is(clockwise, [-15.0, 45.0, 85.0, 95.0], -90.0, 1e-9),
            "{clockwise:?}"
        );
        let over = stood("10 10 110 60", "/BBox [0 0 100 50] /Matrix [-1 0 0 -1 0 0]");
        assert!(is(over, [10.0, 10.0, 110.0, 60.0], 180.0, 1e-9), "{over:?}");
        // The rectangle round a hundred by fifty at an eighth of a turn is 106.066
        // each way.
        let rounded = stood(
            "0 0 106 106",
            "/BBox [0 0 100 50] /Matrix [0.7071 0.7071 -0.7071 0.7071 0 0]",
        );
        assert!(
            is(rounded, [3.0, 28.0, 103.0, 78.0], 45.0, 0.1),
            "{rounded:?}"
        );
        let single = stood(
            "100 100 211.6025403784 193.3012701892",
            "/BBox [10 10 110 60] /Matrix [0.8660254 0.5 -0.5 0.8660254 3 4]",
        );
        assert!(
            is(
                single,
                [105.80127, 121.650635, 205.80127, 171.650635],
                30.0,
                1e-5
            ),
            "{single:?}"
        );
    }

    /// What stands upright, what is mirrored, what is drawn out of square, what is not
    /// drawn, and what nothing draws.
    #[test]
    fn what_is_not_turned_is_not_read_as_turned() {
        for (rect, entries) in [
            ("10 10 110 60", "/BBox [0 0 100 50]"),
            ("10 10 60 35", "/BBox [0 0 100 50] /Matrix [1 0 0 1 9 9]"),
            (
                "10 10 110 60",
                "/BBox [0 0 100 50] /Matrix [1 0.0000001 0 1 0 0]",
            ),
            ("10 10 110 60", "/BBox [0 0 100 50] /Matrix [-1 0 0 1 0 0]"),
            ("10 10 110 60", "/BBox [0 0 100 50] /Matrix [1 0 0 -1 0 0]"),
            ("10 10 60 110", "/BBox [0 0 100 50] /Matrix [0 1 1 0 0 0]"),
            ("10 10 110 60", "/BBox [0 0 100 50] /Matrix [1 0 0.5 1 0 0]"),
            // Turned by an eighth, and stretched out of square by its `/Rect`.
            ("0 0 200 100", "/BBox [0 0 100 50] /Matrix [1 1 -1 1 0 0]"),
            ("10 10 110 60", "/Matrix [0 1 -1 0 0 0]"),
            ("10 10 110 60", "/BBox [0 0 0 50] /Matrix [0 1 -1 0 0 0]"),
            ("10 10 10 60", "/BBox [0 0 100 50] /Matrix [0 1 -1 0 0 0]"),
            // No six numbers first, which is no matrix.
            ("10 10 60 110", "/BBox [0 0 100 50] /Matrix [0 1 -1 0 0]"),
            (
                "10 10 60 110",
                "/BBox [0 0 100 50] /Matrix [0 1 -1 0 0 /No 0]",
            ),
        ] {
            assert_eq!(stood(rect, entries), None, "{rect}: {entries}");
        }
        let doc = form_doc("", &[]);
        let bare = parsed(&doc, "<< /Subtype /Stamp /Rect [0 0 9 9] >>");
        assert_eq!(turned(&doc, &bare), None);
    }

    /// A line is where its points are and a widget is turned by its `/MK`, so what
    /// their appearances do says nothing of how they stand; a redaction with
    /// quadrilaterals is those.
    #[test]
    fn what_its_rectangle_does_not_place_does_not_stand_turned() {
        let doc = form_doc(
            "",
            &[&form("/BBox [0 0 100 50] /Matrix [0 1 -1 0 0 0]", "")],
        );
        let stands = |entries: &str| {
            let dict = parsed(
                &doc,
                &format!("<< {entries} /Rect [0 0 50 100] /AP << /N 4 0 R >> >>"),
            );
            let read = turned(&doc, &dict).is_some();
            let turned = Turned {
                rect: Rect {
                    x0: 0.0,
                    y0: 0.0,
                    x1: 9.0,
                    y1: 9.0,
                },
                cos: 0.0,
                sin: 1.0,
            };
            assert_eq!(turned.can_stand(&doc, &dict), read, "{entries}");
            read
        };
        for subtype in [
            "Line",
            "Polygon",
            "PolyLine",
            "Ink",
            "Highlight",
            "Underline",
            "StrikeOut",
            "Squiggly",
            "Widget",
            "Popup",
            "Link",
        ] {
            assert!(!stands(&format!("/Subtype /{subtype}")), "{subtype}");
        }
        for subtype in [
            "Text", "FreeText", "Square", "Stamp", "Caret", "Redact", "Own",
        ] {
            assert!(stands(&format!("/Subtype /{subtype}")), "{subtype}");
        }
        assert!(!stands("/Subtype /Redact /QuadPoints [0 9 9 9 0 0 9 0]"));
        assert!(!stands(""));
    }

    /// A box by a quarter turn and by 30 degrees: the rectangle round it, the turn that
    /// puts it there as 12.5.5 has it, and what no box and no angle are.
    #[test]
    fn a_box_is_turned_about_its_middle() {
        let doc = form_doc("", &[]);
        let square = parsed(&doc, "<< /Subtype /Square /Rect [0 0 9 9] >>");
        let rect = Rect {
            x0: 100.0,
            y0: 100.0,
            x1: 200.0,
            y1: 140.0,
        };
        let quarter = Turned {
            rect,
            cos: 0.0,
            sin: 1.0,
        };
        assert_eq!(
            quarter.around(),
            Rect {
                x0: 130.0,
                y0: 70.0,
                x1: 170.0,
                y1: 170.0
            }
        );
        assert_eq!(quarter.matrix(), [0.0, 1.0, -1.0, 0.0, 270.0, -30.0]);
        assert_eq!(apply(quarter.matrix(), (100.0, 100.0)), (170.0, 70.0));

        let half = 3f64.sqrt() / 2.0;
        let slant = Turned {
            rect,
            cos: half,
            sin: 0.5,
        };
        let around = slant.around();
        // Its middle stays, and it is as wide as its sides reach.
        assert_eq!(middle(around), (150.0, 120.0));
        assert!(
            near(around.width(), 100.0 * half + 20.0, 1e-8),
            "{around:?}"
        );
        assert!(
            near(around.height(), 50.0 + 40.0 * half, 1e-8),
            "{around:?}"
        );
        for turned in [quarter, slant] {
            let fitted = fit(Some(rect), turned.matrix(), turned.around()).expect("a fit");
            for (value, stays) in fitted.into_iter().zip(IDENTITY) {
                assert!(near(value, stays, 1e-7), "{fitted:?}");
            }
            let back = apply(
                turned.undone().matrix(),
                apply(turned.matrix(), (103.0, 117.0)),
            );
            assert!(
                near(back.0, 103.0, 1e-9) && near(back.1, 117.0, 1e-9),
                "{back:?}"
            );
            assert!(turned.can_stand(&doc, &square));
        }

        for wrong in [
            Turned {
                cos: 1.0,
                ..quarter
            },
            Turned {
                sin: f64::NAN,
                ..quarter
            },
            Turned {
                rect: Rect { x1: 100.0, ..rect },
                ..quarter
            },
            Turned {
                rect: Rect {
                    x1: f64::INFINITY,
                    ..rect
                },
                ..quarter
            },
        ] {
            assert!(!wrong.can_stand(&doc, &square), "{wrong:?}");
        }
    }

    /// One look does for two boxes where 12.5.5 fits it to both without changing its
    /// proportions, at one angle.
    #[test]
    fn a_look_is_the_same_moved_and_scaled_evenly() {
        let one = Turned {
            rect: Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 100.0,
                y1: 40.0,
            },
            cos: 0.6,
            sin: 0.8,
        };
        let sized = |x: f64, y: f64, wide: f64, high: f64| Turned {
            rect: Rect {
                x0: x,
                y0: y,
                x1: x + wide,
                y1: y + high,
            },
            ..one
        };
        assert!(one.is_drawn_as(&sized(50.0, -7.0, 100.0, 40.0)));
        assert!(one.is_drawn_as(&sized(0.0, 0.0, 250.0, 100.0)));
        assert!(!one.is_drawn_as(&sized(0.0, 0.0, 100.0, 41.0)));
        assert!(!one.is_drawn_as(&one.undone()));
        assert!(!one.is_drawn_as(&Turned {
            cos: 0.8,
            sin: 0.6,
            ..one
        }));
    }

    fn numbers(doc: &CosDocument, dict: &Dict, key: &[u8]) -> Vec<f64> {
        let items = dict.get_array(doc.intern(key)).expect("an array");
        let numbers = items.iter().map(|item| item.as_number().expect("a number"));
        numbers.map(|number| (number * 1e6).round() / 1e6).collect()
    }

    /// A text box is turned back to be drawn, with its callout and the sides `/RD` is
    /// measured from. A box that is then another is turned about the middle of the one it
    /// was, so that what is not changed of it stays where it stood.
    #[test]
    fn a_turned_box_is_worked_on_upright() {
        let doc = form_doc("", &[]);
        let rect = Rect {
            x0: 100.0,
            y0: 100.0,
            x1: 200.0,
            y1: 140.0,
        };
        let mut turned = Turned {
            rect,
            cos: 0.0,
            sin: 1.0,
        };
        // Round it is 130 70 170 170; a point above it reading along the text is to its
        // left on the page.
        let mut annotation = parsed(
            &doc,
            "<< /Subtype /FreeText /Rect [130 70 170 170] /RD [4 10 8 20] /CL [110 120 130 120] >>",
        );
        let mut upright = turned.upright(&doc, &annotation);
        assert_eq!(
            numbers(&doc, &upright, b"Rect"),
            [100.0, 100.0, 200.0, 140.0]
        );
        assert_eq!(numbers(&doc, &upright, b"CL"), [150.0, 160.0, 150.0, 140.0]);
        assert_eq!(numbers(&doc, &upright, b"RD"), [20.0, 4.0, 10.0, 8.0]);

        turned.follow(&doc, &upright, &mut annotation);
        assert_eq!(turned.rect, rect);
        assert_eq!(
            numbers(&doc, &annotation, b"Rect"),
            [130.0, 70.0, 170.0, 170.0]
        );
        assert_eq!(numbers(&doc, &annotation, b"RD"), [4.0, 10.0, 8.0, 20.0]);

        // Twenty more units over the text are twenty more to the left.
        upright.insert(doc.intern(b"Rect"), reals([100.0, 100.0, 200.0, 160.0]));
        upright.insert(doc.intern(b"RD"), reals([20.0, 24.0, 10.0, 8.0]));
        turned.follow(&doc, &upright, &mut annotation);
        assert_eq!(
            numbers(&doc, &annotation, b"Rect"),
            [110.0, 70.0, 170.0, 170.0]
        );
        assert_eq!(apply(turned.matrix(), middle(turned.rect)), (140.0, 120.0));
        assert_eq!((turned.rect.width(), turned.rect.height()), (100.0, 60.0));
        assert_eq!(numbers(&doc, &annotation, b"RD"), [24.0, 10.0, 8.0, 20.0]);
        assert_eq!(
            numbers(&doc, &annotation, b"CL"),
            [110.0, 120.0, 130.0, 120.0]
        );
    }

    /// The left of a box is at the foot of the page once it is turned a quarter, at its
    /// right after two and at its head after three, however far that is of each; and a
    /// box at an angle has as much of each side as the box's nearest to it.
    #[test]
    fn what_is_inside_a_box_is_turned_with_it() {
        let rect = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 100.0,
            y1: 40.0,
        };
        let inside = [10.0, 4.0, 20.0, 8.0];
        for (cos, sin, around) in [
            (1.0, 0.0, [10.0, 4.0, 20.0, 8.0]),
            (0.0, 1.0, [4.0, 20.0, 8.0, 10.0]),
            (-1.0, 0.0, [20.0, 8.0, 10.0, 4.0]),
            (0.0, -1.0, [8.0, 10.0, 4.0, 20.0]),
            // A hundred by forty at the angle of a triangle of three, four and five is
            // round 92 by 104 one way, and 104 by 92 the other.
            (0.8, -0.6, [10.4, 9.2, 20.8, 18.4]),
            (0.6, 0.8, [9.2, 20.8, 18.4, 10.4]),
        ] {
            let turned = Turned { rect, cos, sin };
            let near = |a: Inside, b: Inside| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9);
            let found = turned.inside_around(inside);
            assert!(near(found, around), "{cos} {sin}: {found:?}");
            let back = turned.inside_box(found);
            assert!(near(back, inside), "{cos} {sin}: {back:?}");
        }
    }
}
