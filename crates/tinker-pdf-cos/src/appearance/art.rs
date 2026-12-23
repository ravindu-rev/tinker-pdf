//! An appearance that is not drawn from its annotation: a picture somebody made of it,
//! which this engine can turn and stretch and cannot draw again.

use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::pages::Rect;
use crate::resolve::Resolve;
use crate::write::{write_name, write_real, StreamData};

use super::placed::{box_and_matrix, corners, fit, reals, then, Matrix, IDENTITY};
use super::turned::Turned;

/// The name a frame's content draws its picture by.
const ART: &[u8] = b"TpdfArt";

/// The picture an appearance is, and where it is.
///
/// Where 12.5.5's algorithm does not put it where it is to stand, it is drawn there by
/// a *frame*: a form of its own whose `/BBox` is the box, whose `/Matrix` turns that,
/// and which does nothing but draw the picture's form, whole, scaled to the box. The
/// picture itself is never changed, and one that has a frame is known by it, so that it
/// is given another and not a frame round its frame.
pub(crate) struct Art {
    /// The form it is.
    form: ObjRef,
    /// The box it is in as it is before it is turned, and what puts it there after the
    /// form's own `/Matrix`.
    rect: Rect,
    placed: Matrix,
}

impl Art {
    /// The picture `form` shows in an annotation's `rect`, where that stands as
    /// `turned` says: the one its frame draws, where it is a frame, and else itself.
    ///
    /// `None` for one that draws nothing there ([`fit`]).
    pub(crate) fn of(
        doc: &dyn Resolve,
        form: ObjRef,
        rect: Rect,
        turned: Option<&Turned>,
    ) -> Option<Art> {
        if let Some(framed) = Art::framed(doc, form) {
            return Some(framed);
        }
        let art = Art::given(doc, form, rect)?;
        Some(match turned {
            Some(turned) => Art {
                rect: turned.rect,
                placed: then(art.placed, turned.undone().matrix()),
                ..art
            },
            None => art,
        })
    }

    /// `form` as the picture itself, whatever it draws, shown in `rect` as 12.5.5 fits
    /// it. `None` for one that draws nothing there ([`fit`]).
    pub(crate) fn given(doc: &dyn Resolve, form: ObjRef, rect: Rect) -> Option<Art> {
        let (bbox, matrix) = box_and_matrix(doc, form);
        fit(bbox, matrix, rect).map(|placed| Art { form, rect, placed })
    }

    /// The picture in the frame `form`, or `None` for a form that is none.
    pub(crate) fn framed(doc: &dyn Resolve, form: ObjRef) -> Option<Art> {
        let object = doc.get(form).ok()?;
        let resources = doc.resolve_key(object.as_dict()?, Name::RESOURCES);
        let pictures = doc.resolve_key(resources.as_dict()?, doc.intern(b"XObject"));
        let picture = pictures.as_dict()?.get_ref(doc.intern(ART))?;
        let content = doc.stream_decoded(form).ok()?;
        let numbers = content
            .strip_prefix(b"q ")?
            .strip_suffix(drawing().as_slice())?;
        let placed: Vec<f64> = std::str::from_utf8(numbers)
            .ok()?
            .split(' ')
            .map(|number| number.parse().ok())
            .collect::<Option<_>>()?;
        Some(Art {
            form: picture,
            rect: box_and_matrix(doc, form).0?,
            placed: Matrix::try_from(placed).ok()?,
        })
    }

    /// The form the picture is.
    pub(crate) fn form(&self) -> ObjRef {
        self.form
    }

    /// The frame that shows the picture in an annotation's `rect`, or in the box of
    /// `turned` and turned with it; `None` where the picture's form shows it there by
    /// itself, as 12.5.5 fits it.
    pub(crate) fn frame(
        &self,
        doc: &dyn Resolve,
        rect: Rect,
        turned: Option<&Turned>,
    ) -> Option<Frame> {
        let to = turned.map_or(rect, |turned| turned.rect);
        let (sx, sy) = (
            to.width() / self.rect.width(),
            to.height() / self.rect.height(),
        );
        let placed = then(
            self.placed,
            [
                sx,
                0.0,
                0.0,
                sy,
                to.x0 - self.rect.x0 * sx,
                to.y0 - self.rect.y0 * sy,
            ],
        );
        if turned.is_none() {
            let (bbox, matrix) = box_and_matrix(doc, self.form);
            let itself = fit(bbox, matrix, rect)?;
            if itself.iter().zip(placed).all(|(a, b)| (a - b).abs() < 1e-6) {
                return None;
            }
        }
        Some(Frame {
            rect: to,
            placed,
            turned: turned.copied(),
        })
    }
}

/// A form that does nothing but draw a picture's, where it is to stand.
pub(crate) struct Frame {
    /// The box it is as large as, before it is turned.
    pub(crate) rect: Rect,
    /// What puts the picture in it, after the picture's own `/Matrix`.
    pub(crate) placed: Matrix,
    turned: Option<Turned>,
}

impl Frame {
    /// The frame, of the form `picture`.
    pub(crate) fn of(&self, doc: &dyn Resolve, picture: ObjRef) -> StreamData {
        let mut data = b"q".to_vec();
        for number in self.placed {
            data.push(b' ');
            write_real(&mut data, number);
        }
        data.extend_from_slice(&drawing());
        let one = |key: Name, value: Object| Object::Dict(Dict::from_iter([(key, value)]));
        let pictures = one(doc.intern(ART), Object::Ref(picture));
        let mut form = StreamData {
            dict: Dict::from_iter([
                (Name::TYPE, Object::Name(doc.intern(b"XObject"))),
                (doc.intern(b"Subtype"), Object::Name(doc.intern(b"Form"))),
                (doc.intern(b"BBox"), corners(self.rect)),
                (doc.intern(b"Matrix"), reals(IDENTITY)),
                (Name::RESOURCES, one(doc.intern(b"XObject"), pictures)),
            ]),
            data,
        };
        if let Some(turned) = &self.turned {
            turned.stand(doc, &mut form);
        }
        form
    }
}

/// What a frame does once it has said where.
fn drawing() -> Vec<u8> {
    let mut drawing = b" cm ".to_vec();
    write_name(&mut drawing, ART);
    drawing.extend_from_slice(b" Do Q\n");
    drawing
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::placed::tests::form;
    use super::super::tests::form_doc;
    use super::*;
    use crate::DocumentEditor;

    const HERE: Rect = Rect {
        x0: 10.0,
        y0: 20.0,
        x1: 110.0,
        y1: 70.0,
    };

    /// Half a square's side over its diagonal's half.
    const EIGHTH: f64 = std::f64::consts::FRAC_1_SQRT_2;

    fn by(cos: f64, sin: f64) -> Turned {
        Turned {
            rect: HERE,
            cos,
            sin,
        }
    }

    /// An editor over a file whose object 4 is a picture a hundred by fifty, and 5 the
    /// same turned an eighth of a turn by its own matrix.
    fn editor() -> DocumentEditor {
        let doc = form_doc(
            "",
            &[
                &form("/BBox [0 0 100 50]", "0 0 100 50 re f"),
                &form(
                    "/BBox [0 0 100 50] /Matrix [0.7071 0.7071 -0.7071 0.7071 0 0]",
                    "0 0 100 50 re f",
                ),
            ],
        );
        DocumentEditor::new(Arc::new(doc))
    }

    const UPRIGHT: ObjRef = ObjRef { num: 4, gen: 0 };
    const SLANTED: ObjRef = ObjRef { num: 5, gen: 0 };

    /// Writes the frame that shows `art` as `turned` says, which it needs, as `shown`.
    fn put(editor: &mut DocumentEditor, shown: ObjRef, art: &Art, turned: Option<&Turned>) {
        let frame = art.frame(editor, HERE, turned).expect("a frame");
        let form = frame.of(editor, art.form());
        editor.put_stream_stated(shown, form);
    }

    /// Where the corner `(x, y)` of a picture is on the page that `shown` puts in
    /// `rect`: a picture's own form, or a frame that is drawn there.
    fn lands(doc: &dyn Resolve, shown: ObjRef, rect: Rect, corner: (f64, f64)) -> [f64; 2] {
        let (inner, before) = match Art::framed(doc, shown) {
            Some(art) => (art.form, art.placed),
            None => (shown, IDENTITY),
        };
        let own = box_and_matrix(doc, inner).1;
        let own = if inner == shown { IDENTITY } else { own };
        let (bbox, matrix) = box_and_matrix(doc, shown);
        let fitted = fit(bbox, matrix, rect).expect("it is drawn");
        let [a, b, c, d, e, f] = then(then(own, before), then(matrix, fitted));
        let (x, y) = corner;
        [a * x + c * y + e, b * x + d * y + f].map(|v| (v * 1e3).round() / 1e3 + 0.0)
    }

    /// A picture that stands upright is turned by a frame, and one that its own matrix
    /// turns is turned from how it stands: both end with the same corner in the same
    /// place, their forms as they were.
    #[test]
    fn a_picture_is_turned_by_a_frame() {
        let mut editor = editor();
        let quarter = by(0.0, 1.0);
        let slant = by(EIGHTH, EIGHTH);
        let own = [UPRIGHT, SLANTED].map(|form| editor.get(form));

        // The lower left of a hundred by fifty about (60, 45), a quarter turned.
        let upright = Art::of(&editor, UPRIGHT, HERE, None).expect("it is drawn");
        put(&mut editor, ObjRef::new(20, 0), &upright, Some(&quarter));
        let slanted = Art::of(&editor, SLANTED, slant.around(), Some(&slant)).expect("drawn");
        put(&mut editor, ObjRef::new(21, 0), &slanted, Some(&quarter));
        for (num, picture) in [(20, UPRIGHT), (21, SLANTED)] {
            let shown = ObjRef::new(num, 0);
            assert_eq!(
                Art::framed(&editor, shown).map(|art| art.form()),
                Some(picture)
            );
            let around = quarter.around();
            assert_eq!(lands(&editor, shown, around, (0.0, 0.0)), [85.0, -5.0]);
            assert_eq!(lands(&editor, shown, around, (100.0, 0.0)), [85.0, 95.0]);
            assert_eq!(lands(&editor, shown, around, (0.0, 50.0)), [35.0, -5.0]);
        }
        assert_eq!([UPRIGHT, SLANTED].map(|form| editor.get(form)), own);
    }

    /// A frame is given up where the picture stands as it does by itself, and is made
    /// anew, and not a frame round a frame, where it is to stand otherwise.
    #[test]
    fn a_frame_is_never_round_a_frame() {
        let mut editor = editor();
        let quarter = by(0.0, 1.0);
        let picture = Art::of(&editor, UPRIGHT, HERE, None).expect("it is drawn");
        assert!(picture.frame(&editor, HERE, None).is_none(), "it stands so");
        let shown = ObjRef::new(20, 0);
        put(&mut editor, shown, &picture, Some(&quarter));

        let around = quarter.around();
        let again = Art::of(&editor, shown, around, Some(&quarter)).expect("it is drawn");
        assert_eq!(again.form(), UPRIGHT);
        let half = by(-1.0, 0.0);
        put(&mut editor, shown, &again, Some(&half));
        assert_eq!(
            Art::framed(&editor, shown).map(|art| art.form()),
            Some(UPRIGHT)
        );
        assert_eq!(lands(&editor, shown, HERE, (0.0, 0.0)), [110.0, 70.0]);

        // Upright again, and where 12.5.5 stretches it.
        let again = Art::of(&editor, shown, HERE, Some(&half)).expect("it is drawn");
        for rect in [HERE, Rect { x1: 300.0, ..HERE }] {
            assert!(again.frame(&editor, rect, None).is_none(), "{rect:?}");
        }
        // One its own matrix turns has to be turned back.
        let slant = by(EIGHTH, EIGHTH);
        let slanted = Art::of(&editor, SLANTED, slant.around(), Some(&slant)).expect("drawn");
        put(&mut editor, shown, &slanted, None);
        assert_eq!(lands(&editor, shown, HERE, (0.0, 0.0)), [10.0, 20.0]);
        assert_eq!(lands(&editor, shown, HERE, (100.0, 50.0)), [110.0, 70.0]);
    }

    /// Only what does nothing but show a picture is a frame, and what draws nothing is
    /// not a picture.
    #[test]
    fn what_is_no_frame_is_a_picture() {
        let named = "/Resources << /XObject << /TpdfArt 4 0 R >> >>";
        let boxed = format!("/BBox [0 0 9 9] {named}");
        let doc = form_doc(
            "",
            &[
                &form("/BBox [0 0 100 50]", ""),
                &form(&boxed, "q 1 0 0 1 0 0 cm /TpdfArt Do Q\n"),
                &form(&boxed, "q 1 0 0 1 0 0 cm /TpdfArt Do Q 0 0 9 9 re f\n"),
                &form(&boxed, "q 1 0 0 1 0 cm /TpdfArt Do Q\n"),
                &form(&boxed, "q 1 0 0 1 0 x cm /TpdfArt Do Q\n"),
                &form("/BBox [0 0 9 9]", "q 1 0 0 1 0 0 cm /TpdfArt Do Q\n"),
                &form(named, "q 1 0 0 1 0 0 cm /TpdfArt Do Q\n"),
                &form("/BBox [0 0 0 9]", ""),
            ],
        );
        let framed = |num| Art::framed(&doc, ObjRef::new(num, 0)).is_some();
        assert!(framed(5));
        for num in [4, 6, 7, 8, 9, 10, 11, 12] {
            assert!(!framed(num), "{num}");
        }
        assert!(Art::of(&doc, ObjRef::new(6, 0), HERE, None).is_some());
        assert!(Art::of(&doc, ObjRef::new(11, 0), HERE, None).is_none());
    }
}
