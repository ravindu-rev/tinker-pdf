//! An appearance as an annotation has it (12.5.5): which of its streams is the one that
//! is shown, and how that is fitted to its `/Rect`.
//!
//! Whatever draws an appearance reads it here, so that one that is flattened, turned or
//! asked how it stands is the one a page shows.

use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::pages::Rect;
use crate::resolve::{first_numbers_at, Resolve};

use super::entries::drawable;
use super::paint::Point;

/// Which of an annotation's appearances one is (12.5.5 Table 168): a key of its `/AP`.
/// One that has no `/R`, or no `/D`, is shown by its `/N` there.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::appearance::AppearanceKind;
/// # use tinker_pdf_cos::{annot, CosDocument, DocumentBuilder, DocumentEditor, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let rect = Rect { x0: 20.0, y0: 30.0, x1: 60.0, y1: 70.0 };
/// # let red = annot::Color { r: 0.8, g: 0.0, b: 0.0 };
/// # let square = annot::square(editor.document(), rect, red, 2.0);
/// # editor.add_annotation(0, square).ok_or("no page")?;
/// // Which of them the first annotation of a page has.
/// let looks = editor.object_at("/Root/Pages/Kids/0/Annots/0/AP")?;
/// let looks = looks.as_dict().ok_or("no looks")?;
/// let has = |kind: &AppearanceKind| looks.contains_key(editor.intern(kind.key()));
/// let there: Vec<AppearanceKind> = AppearanceKind::ALL.into_iter().filter(has).collect();
/// assert_eq!(there, [AppearanceKind::Normal]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AppearanceKind {
    /// `/N`: what the annotation is printed as, and is shown as where nobody is at it.
    /// The one an appearance dictionary has to have.
    Normal,
    /// `/R`: what it is shown as while the pointer is over it.
    Rollover,
    /// `/D`: what it is shown as while the pointer's button is held down on it.
    Down,
}

impl AppearanceKind {
    /// Each of them, as Table 168 has them.
    pub const ALL: [AppearanceKind; 3] = [
        AppearanceKind::Normal,
        AppearanceKind::Rollover,
        AppearanceKind::Down,
    ];

    /// The key of an appearance dictionary it is under.
    #[must_use]
    pub const fn key(self) -> &'static [u8] {
        match self {
            AppearanceKind::Normal => b"N",
            AppearanceKind::Rollover => b"R",
            AppearanceKind::Down => b"D",
        }
    }
}

/// A matrix as a file writes one (8.3.3).
pub(crate) type Matrix = [f64; 6];

pub(crate) const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// What `first` does, and then `second`.
pub(crate) fn then(first: Matrix, second: Matrix) -> Matrix {
    let [a, b, c, d, e, f] = first;
    let [g, h, i, j, k, l] = second;
    [
        a * g + b * i,
        a * h + b * j,
        c * g + d * i,
        c * h + d * j,
        e * g + f * i + k,
        e * h + f * j + l,
    ]
}

pub(super) fn apply([a, b, c, d, e, f]: Matrix, (x, y): Point) -> Point {
    (a * x + c * y + e, b * x + d * y + f)
}

/// `values` as an array of reals.
pub(super) fn reals(values: impl IntoIterator<Item = f64>) -> Object {
    Object::Array(values.into_iter().map(Object::Real).collect())
}

/// The corners of `rect` as an array (7.9.5).
pub(crate) fn corners(rect: Rect) -> Object {
    reals([rect.x0, rect.y0, rect.x1, rect.y1])
}

/// 12.5.5's algorithm: the matrix that fits what is drawn in `bbox`, carried by the
/// form's own `matrix`, to `rect`. It follows `matrix`, and a form with no box is drawn
/// where that puts it.
///
/// `None` where nothing is drawn: `rect` or `bbox` encloses nothing, and what the
/// matrix makes of the box has no width or no height to scale.
pub(crate) fn fit(bbox: Option<Rect>, matrix: Matrix, rect: Rect) -> Option<Matrix> {
    if rect.is_empty() {
        return None;
    }
    let Some(bbox) = bbox else {
        return Some(IDENTITY);
    };
    if bbox.is_empty() {
        return None;
    }
    let carried = around(bbox, |corner| apply(matrix, corner))?;
    if carried.width() <= f64::EPSILON || carried.height() <= f64::EPSILON {
        return None;
    }
    let sx = rect.width() / carried.width();
    let sy = rect.height() / carried.height();
    Some([
        sx,
        0.0,
        0.0,
        sy,
        rect.x0 - carried.x0 * sx,
        rect.y0 - carried.y0 * sy,
    ])
}

/// The upright rectangle round what `turn` makes of `rect`; `None` where that is not one
/// of finite numbers.
pub(crate) fn stands_in(rect: Rect, turn: Matrix) -> Option<Rect> {
    around(rect, |corner| apply(turn, corner))
}

/// The upright rectangle round what `carry` makes of the corners of `rect`; `None` where
/// one of them is then not finite.
fn around(rect: Rect, carry: impl Fn(Point) -> Point) -> Option<Rect> {
    let Rect { x0, y0, x1, y1 } = rect;
    let carried = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(carry);
    if !carried.iter().all(|(x, y)| x.is_finite() && y.is_finite()) {
        return None;
    }
    let [(x, y), rest @ ..] = carried;
    let first = Rect {
        x0: x,
        y0: y,
        x1: x,
        y1: y,
    };
    Some(rest.into_iter().fold(first, |round, (x, y)| Rect {
        x0: round.x0.min(x),
        y0: round.y0.min(y),
        x1: round.x1.max(x),
        y1: round.y1.max(y),
    }))
}

/// What `form`, which is drawn as an appearance whether or not it says it, has to say
/// for content to draw the same by `Do`: that it is a form (8.8), a `/BBox` (Table 95)
/// where it has none, which cuts off nothing in `region`, `placed` being what puts it
/// there after its own `/Matrix`, the matrix it is read by where what is there is not six
/// numbers, and that it has no resources where it does not say which it has, since
/// content would have it look its names up in its own (7.8.3). Where it is to be a
/// `group`, a transparency group (11.6.6), and its `/Group` does not say it is, that it
/// is one, neither isolated nor knockout, which is what 12.5.5 takes an appearance
/// without one for.
///
/// `None` for one without a box that is not seen, its matrix putting it on a line.
pub(crate) fn unsaid(
    doc: &dyn Resolve,
    form: ObjRef,
    placed: Matrix,
    region: Rect,
    group: bool,
) -> Option<Vec<(Name, Object)>> {
    let object = doc.get(form).ok()?;
    let dict = object.as_dict()?;
    let mut unsaid = Vec::new();
    let kind = doc.intern(b"Form");
    if doc.resolve_key(dict, Name::SUBTYPE).as_name() != Some(kind) {
        unsaid.push((Name::SUBTYPE, Object::Name(kind)));
    }
    let (bbox, matrix) = box_and_matrix(doc, form);
    if bbox.is_none() {
        let covers = covering(then(matrix, placed), region)?;
        unsaid.push((doc.intern(b"BBox"), corners(covers)));
    }
    let key = doc.intern(b"Matrix");
    let stated = doc.resolve_key(dict, key);
    let finite = |item: &Object| doc.resolve(item).as_number().is_some_and(f64::is_finite);
    let six = |items: &[Object]| items.len() == 6 && items.iter().all(finite);
    if !stated.as_array().map_or(stated.is_null(), six) {
        unsaid.push((key, reals(matrix)));
    }
    if doc.resolve_key(dict, Name::RESOURCES).as_dict().is_none() {
        unsaid.push((Name::RESOURCES, Object::Dict(Dict::new())));
    }
    let (key, kind) = (doc.intern(b"Group"), doc.intern(b"S"));
    let transparency = Object::Name(doc.intern(b"Transparency"));
    let own = doc.resolve_key(dict, key);
    let own = own.as_dict().map(|own| doc.resolve_key(own, kind));
    if group && own.is_none_or(|own| *own != transparency) {
        let attributes = Dict::from_iter([(kind, transparency)]);
        unsaid.push((key, Object::Dict(attributes)));
    }
    Some(unsaid)
}

/// Which copies of a form [`unsaid`] says the same of, for content that paints several
/// appearances by one: the form's, as a `group` or not, and of one without a box, which
/// is given one that holds the region, those that are `placed` alike.
pub(crate) type PaintedBy = (ObjRef, bool, Option<[u64; 6]>);

pub(crate) fn painted_by(
    doc: &dyn Resolve,
    form: ObjRef,
    placed: Matrix,
    group: bool,
) -> PaintedBy {
    let boxed = box_and_matrix(doc, form).0.is_some();
    (form, group, (!boxed).then(|| placed.map(f64::to_bits)))
}

/// A box of whole units that `matrix` carries over all of `rect`. `None` for a matrix
/// that puts everything on a line, or so near one that no box says how much
/// ([`drawable`]).
pub(crate) fn covering(matrix: Matrix, rect: Rect) -> Option<Rect> {
    let [a, b, c, d, e, f] = matrix;
    let scale = a * d - b * c;
    if scale == 0.0 {
        return None;
    }
    let back = |(x, y): Point| {
        let (x, y) = (x - e, y - f);
        ((d * x - c * y) / scale, (a * y - b * x) / scale)
    };
    let Rect { x0, y0, x1, y1 } = around(rect, back)?;
    drawable(Rect {
        x0: x0.floor() - 1.0,
        y0: y0.floor() - 1.0,
        x1: x1.ceil() + 1.0,
        y1: y1.ceil() + 1.0,
    })
}

/// The `/BBox` of the form `form`, where it has one, and its `/Matrix`, as an appearance
/// is drawn by them (12.5.5): the matrix is the identity where that is absent or has no six
/// numbers (8.10.2).
#[must_use]
pub fn form_space(doc: &dyn Resolve, form: &Dict) -> (Option<Rect>, [f64; 6]) {
    (
        Rect::read(doc, form, doc.intern(b"BBox")),
        matrix_of(doc, form).unwrap_or(IDENTITY),
    )
}

/// The `/Matrix` of `dict`, where it has one: the first six numbers of it, as whatever paints
/// a form reads them.
pub(crate) fn matrix_of(doc: &dyn Resolve, dict: &Dict) -> Option<Matrix> {
    first_numbers_at(doc, dict, doc.intern(b"Matrix"))
}

/// [`form_space`] of the object `form`.
pub(crate) fn box_and_matrix(doc: &dyn Resolve, form: ObjRef) -> (Option<Rect>, Matrix) {
    let form = doc.get(form).ok();
    let form = form.as_deref().and_then(Object::as_dict);
    form.map_or((None, IDENTITY), |form| form_space(doc, form))
}

/// The form XObject that is an annotation's normal appearance (12.5.5): the `/N` of
/// its `/AP`, or where that is a dictionary of states the one `/AS` names, and the
/// only one it has where there is no `/AS`.
pub(crate) fn normal_form(doc: &dyn Resolve, annotation: &Dict) -> Option<ObjRef> {
    let appearances = doc.resolve_key(annotation, doc.intern(b"AP"));
    let normal = appearances.as_dict()?.get(doc.intern(b"N"))?;
    if let Some(form) = doc.stream_named(normal) {
        return Some(form);
    }
    let states = doc.resolve(normal);
    let states = states.as_dict()?;
    if let Some(shown) = doc.resolve_key(annotation, doc.intern(b"AS")).as_name() {
        return doc.stream_named(states.get(shown)?);
    }
    let mut each = states
        .iter()
        .filter(|(_, state)| state.as_objref().is_some());
    let (_, only) = each.next()?;
    if each.next().is_some() {
        return None;
    }
    doc.stream_named(only)
}

/// The streams that `value`, an entry of an appearance dictionary (12.5.5), has: the one it
/// is, or that of each state it has one for, beside the state's name.
#[must_use]
pub fn streams_of(doc: &dyn Resolve, value: &Object) -> Vec<(Option<Name>, ObjRef)> {
    if let Some(stream) = doc.stream_named(value) {
        return vec![(None, stream)];
    }
    let states = doc.resolve(value);
    let states = states.as_dict().into_iter().flat_map(Dict::iter);
    states
        .filter_map(|(state, value)| Some((Some(*state), doc.stream_named(value)?)))
        .collect()
}

/// Whether `annotation` is in a state that it has no picture for, as a check box that is
/// not ticked may be: it has one for some state, and its `/AS` names none that has. It is
/// drawn as nothing, where one that has no picture for any state is not said to be.
pub(crate) fn is_blank(doc: &dyn Resolve, annotation: &Dict) -> bool {
    let appearances = doc.resolve_key(annotation, doc.intern(b"AP"));
    let normal = appearances
        .as_dict()
        .and_then(|appearances| appearances.get(doc.intern(b"N")))
        .filter(|normal| doc.stream_named(normal).is_none());
    let states = normal.map(|normal| doc.resolve(normal));
    let Some(states) = states.as_deref().and_then(Object::as_dict) else {
        return false;
    };
    let is_picture = |state: &Object| doc.stream_named(state).is_some();
    let shown = doc.resolve_key(annotation, doc.intern(b"AS")).as_name();
    states.iter().any(|(_, state)| is_picture(state))
        && shown.is_some_and(|shown| !states.get(shown).is_some_and(is_picture))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::appearance::tests::{form_doc, parsed};

    /// A form XObject that has these entries, as an object of a file.
    pub(crate) fn form(entries: &str, content: &str) -> String {
        format!(
            "<< /Type /XObject /Subtype /Form {entries} /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        )
    }

    /// A state is the one `/AS` names, or the only one there is, as it is where one is
    /// drawn.
    #[test]
    fn the_state_that_is_shown_is_the_one_that_is_read() {
        let (on, off) = (form("", "0 g"), form("", "1 g"));
        let doc = form_doc("", &[&on, &off, "/On", "/Off"]);
        let stands = |entries: &str| {
            let stamp = parsed(&doc, &format!("<< /Subtype /Stamp {entries} >>"));
            normal_form(&doc, &stamp) == Some(ObjRef::new(4, 0))
        };
        assert!(stands("/AP << /N << /On 4 0 R /Off 5 0 R >> >> /AS /On"));
        assert!(!stands("/AP << /N << /On 4 0 R /Off 5 0 R >> >> /AS /Off"));
        assert!(!stands(
            "/AP << /N << /On 4 0 R /Off 5 0 R >> >> /AS /Other"
        ));
        assert!(!stands("/AP << /N << /On 4 0 R /Off 5 0 R >> >>"));
        // The name may be an object of its own (7.3.10), and one that is not there names
        // no state.
        assert!(stands("/AP << /N << /On 4 0 R /Off 5 0 R >> >> /AS 6 0 R"));
        assert!(!stands("/AP << /N << /On 4 0 R /Off 5 0 R >> >> /AS 7 0 R"));
        assert!(!stands("/AP << /N << /On 4 0 R /Off 5 0 R >> >> /AS 9 0 R"));
        assert!(stands("/AP << /N << /On 4 0 R >> >> /AS 9 0 R"));
        assert!(stands("/AP << /N << /On 4 0 R >> >>"));
        assert!(stands("/AP << /N 4 0 R >> /AS /Off"));
        assert!(!stands("/AP << /R 4 0 R >>"));
    }

    /// A form's box is read wherever it is and wherever its corners are (7.3.10).
    #[test]
    fn a_form_s_box_is_read_wherever_its_corners_are() {
        let box_of = |entries: &str| {
            let doc = form_doc("", &[&form(entries, "0 g"), "[1 6 0 R 0 0]", "30"]);
            let (bbox, matrix) = box_and_matrix(&doc, ObjRef::new(4, 0));
            assert_eq!(matrix, IDENTITY);
            bbox.map(|bbox| [bbox.x0, bbox.y0, bbox.x1, bbox.y1])
        };
        for entries in ["/BBox [0 0 1 30]", "/BBox [1 6 0 R 0 0]", "/BBox 5 0 R"] {
            assert_eq!(box_of(entries), Some([0.0, 0.0, 1.0, 30.0]), "{entries}");
        }
        for entries in ["", "/BBox [0 0 1]", "/BBox [0 0 1 9 0 R]", "/BBox 9 0 R"] {
            assert_eq!(box_of(entries), None, "{entries}");
        }
    }

    /// A form's matrix is the first six numbers of its array, wherever that is and wherever
    /// they are, as a form is painted by (`Do` reads no further), or it has none.
    #[test]
    fn a_form_s_matrix_is_six_numbers_or_the_identity() {
        let doc = form_doc("", &["[2 0 0 2 1 0]", "2"]);
        let matrix_of = |entries: &str| {
            let (bbox, matrix) = form_space(&doc, &parsed(&doc, &format!("<< {entries} >>")));
            assert_eq!(bbox, None);
            matrix
        };
        let twice = [2.0, 0.0, 0.0, 2.0, 1.0, 0.0];
        assert_eq!(matrix_of("/Matrix [2 0 0 2 1 0]"), twice);
        assert_eq!(matrix_of("/Matrix 4 0 R"), twice);
        assert_eq!(matrix_of("/Matrix [5 0 R 0 0 5 0 R 1 0]"), twice);
        assert_eq!(matrix_of("/Matrix [2 0 0 2 1 0 0 /No]"), twice);
        for entries in [
            "",
            "/Matrix [2 0 0 2 1]",
            "/Matrix [2 0 0 /No 2 1 0]",
            "/Matrix [2 0 0 2 1 9 0 R]",
            "/Matrix 9 0 R",
            "/Matrix 2",
        ] {
            assert_eq!(matrix_of(entries), IDENTITY, "{entries}");
        }
    }

    /// 12.5.5's algorithm: the box is carried by the form's matrix, and the rectangle
    /// round that is moved and scaled to the annotation's.
    #[test]
    fn a_box_is_fitted_to_its_rectangle() {
        let rect = |[x0, y0, x1, y1]: [f64; 4]| Rect { x0, y0, x1, y1 };
        let bbox = rect([0.0, 0.0, 40.0, 20.0]);
        let to = rect([10.0, 10.0, 50.0, 90.0]);
        let quarter = [0.0, 1.0, -1.0, 0.0, 7.0, 7.0];
        assert_eq!(
            fit(Some(bbox), IDENTITY, to),
            Some([1.0, 0.0, 0.0, 4.0, 10.0, 10.0])
        );
        let fitted = fit(Some(bbox), quarter, to).expect("a fit");
        assert_eq!(fitted, [2.0, 0.0, 0.0, 2.0, 36.0, -4.0]);
        assert_eq!(apply(fitted, apply(quarter, (0.0, 0.0))), (50.0, 10.0));
        // One without a box is drawn where it is.
        assert_eq!(fit(None, quarter, to), Some(IDENTITY));
        let flat = rect([0.0, 0.0, 40.0, 0.0]);
        for (bbox, matrix, to) in [
            (Some(flat), IDENTITY, to),
            (Some(bbox), IDENTITY, flat),
            (None, IDENTITY, flat),
            (Some(bbox), [1.0, 0.0, 0.0, 0.0, 0.0, 0.0], to),
            (Some(bbox), [f64::MAX, 0.0, 0.0, 1.0, 0.0, 0.0], to),
        ] {
            assert_eq!(fit(bbox, matrix, to), None, "{bbox:?} {matrix:?} {to:?}");
        }
    }

    /// A box for a form that has none leaves out nothing of where it is seen.
    #[test]
    fn a_box_that_covers_a_page_is_the_page_turned_back() {
        let page = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 100.0,
            y1: 200.0,
        };
        for matrix in [
            IDENTITY,
            [2.0, 0.0, 0.0, 0.5, 30.0, -7.0],
            [0.6, 0.8, -0.8, 0.6, 5.0, 5.0],
            [0.0, -3.0, 3.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 4.0, 1.0, 0.0, 0.0],
        ] {
            let covers = covering(matrix, page).expect("it has a way back");
            let Rect { x0, y0, x1, y1 } = covers;
            // The page is on the inner side of every side of the box as it is carried,
            // which goes round it one way or, mirrored, the other.
            let sides = [(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)];
            let sides = sides.map(|corner| apply(matrix, corner));
            let mirrored = matrix[0] * matrix[3] < matrix[1] * matrix[2];
            for side in sides.windows(2) {
                let [(ax, ay), (bx, by)] = [side[0], side[1]];
                for (x, y) in [(0.0, 0.0), (100.0, 0.0), (100.0, 200.0), (0.0, 200.0)] {
                    let inside = (bx - ax) * (y - ay) - (by - ay) * (x - ax);
                    assert!((inside > 0.0) != mirrored, "{matrix:?}: {covers:?}");
                }
            }
        }
        assert_eq!(covering([1.0, 2.0, 2.0, 4.0, 0.0, 0.0], page), None);
        assert_eq!(covering([1e-300, 0.0, 0.0, 1e-9, 0.0, 0.0], page), None);
    }

    /// A rectangle that is turned stands in the upright one round it.
    #[test]
    fn a_rectangle_that_is_turned_stands_in_one_that_is_not() {
        let rect = |[x0, y0, x1, y1]: [f64; 4]| Rect { x0, y0, x1, y1 };
        let tall = rect([10.0, 20.0, 30.0, 60.0]);
        assert_eq!(stands_in(tall, IDENTITY), Some(tall));
        let quarter = [0.0, 1.0, -1.0, 0.0, 70.0, 50.0];
        assert_eq!(
            stands_in(tall, quarter),
            Some(rect([10.0, 60.0, 50.0, 80.0]))
        );
        // One that is turned by another angle is in a larger one.
        let turned = [0.6, 0.8, -0.8, 0.6, 0.0, 0.0];
        let round = stands_in(tall, turned).expect("it is finite");
        let round = [round.x0, round.y0, round.x1, round.y1].map(f64::round);
        assert_eq!(round, [-42.0, 20.0, 2.0, 60.0]);
        assert_eq!(stands_in(tall, [f64::MAX, 0.0, 0.0, 1.0, 0.0, 0.0]), None);
    }

    /// A state that has no picture is told from an annotation that has none at all.
    #[test]
    fn an_annotation_in_a_state_without_a_picture_is_blank() {
        let doc = form_doc("", &[&form("", "0 g"), "/Off", "<< /On 4 0 R >>"]);
        let blank = |entries: &str| {
            let of = parsed(&doc, &format!("<< /Subtype /Widget {entries} >>"));
            let blank = is_blank(&doc, &of);
            assert!(!blank || normal_form(&doc, &of).is_none(), "{entries}");
            blank
        };
        assert!(blank("/AP << /N << /On 4 0 R >> >> /AS /Off"));
        assert!(blank("/AP << /N << /On 4 0 R >> >> /AS 5 0 R"));
        assert!(blank("/AP << /N 6 0 R >> /AS /Off"));
        assert!(blank("/AP << /N << /On 4 0 R /Off null >> >> /AS /Off"));
        assert!(blank("/AP << /N << /On 4 0 R /Off 9 0 R >> >> /AS /Off"));
        for entries in [
            "/AS /Off",
            "/AP << /N << /On 4 0 R >> >> /AS /On",
            "/AP << /N << /On 4 0 R >> >>",
            "/AP << /N << /On 4 0 R /Off 4 0 R >> >>",
            "/AP << /N 4 0 R >> /AS /Off",
            "/AP << /N << /On 9 0 R >> >> /AS /Off",
            "/AP << /N << >> >> /AS /Off",
            "/AP << /R << /On 4 0 R >> >> /AS /Off",
        ] {
            assert!(!blank(entries), "{entries}");
        }
    }

    /// What a form says of itself is left as it says it, and what it does not is what it
    /// is drawn by without.
    #[test]
    fn what_a_form_does_not_say_is_what_it_is_drawn_by() {
        let region = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 10.0,
            y1: 10.0,
        };
        let turned = [0.0, 1.0, -1.0, 0.0, 0.0, 0.0];
        let own = "/BBox [0 0 9 9] /Resources << >>";
        for (entries, says) in [
            (own.to_string(), ""),
            (own.replace("<< >>", "6 0 R"), ""),
            (own.replace("<< >>", "7 0 R"), "/Resources << >>"),
            ("/BBox [0 0 9 9]".into(), "/Resources << >>"),
            (format!("{own} /Matrix [2 0 0 2 0 0]"), ""),
            (format!("{own} /Matrix null"), ""),
            (
                format!("{own} /Matrix [2 0 0 2 0]"),
                "/Matrix [1 0 0 1 0 0]",
            ),
            (
                format!("{own} /Matrix [2 0 null 0 2 0 0]"),
                "/Matrix [1 0 0 1 0 0]",
            ),
            (
                format!("{own} /Matrix [2 0 0 2 0 0 /No]"),
                "/Matrix [2 0 0 2 0 0]",
            ),
            (format!("{own} /Matrix [8 0 R 0 0 8 0 R 0 0]"), ""),
            (String::new(), "/BBox [-1 -11 11 1] /Resources << >>"),
            (
                "/Matrix [2 0 0 2 0 0] /Resources << >>".into(),
                "/BBox [-1 -6 6 1]",
            ),
        ] {
            let entries = entries.as_str();
            let bare = form(entries, "").replace("/Subtype /Form", "/Subtype /Image");
            let doc = form_doc(
                "",
                &[&form(entries, ""), &bare, "<< /Font << >> >>", "null", "2"],
            );
            let mut says: Vec<_> = parsed(&doc, &format!("<< {says} >>"))
                .iter()
                .cloned()
                .collect();
            for (_, value) in &mut says {
                if let Object::Array(numbers) = value {
                    *value = reals(numbers.iter().filter_map(Object::as_number));
                }
            }
            let unsaid = |num| unsaid(&doc, ObjRef::new(num, 0), turned, region, false);
            assert_eq!(unsaid(4), Some(says.clone()), "{entries}");
            says.insert(0, (Name::SUBTYPE, Object::Name(doc.intern(b"Form"))));
            assert_eq!(unsaid(5), Some(says), "{entries}");
        }
        let doc = form_doc("", &[&form("/Matrix [1 0 0 0 0 0]", "")]);
        assert_eq!(unsaid(&doc, ObjRef::new(4, 0), turned, region, false), None);
    }

    /// 11.6.6: a form is a transparency group where its `/Group` says it is one, and
    /// what it says there of itself stays.
    #[test]
    fn what_is_painted_as_a_group_says_it_is_one() {
        let region = Rect::US_LETTER;
        for (group, says) in [
            ("", true),
            ("/Group << /S /Reference >>", true),
            ("/Group null", true),
            ("/Group << /S /Transparency /K true >>", false),
            ("/Group << /S /Transparency >>", false),
        ] {
            let own = format!("/BBox [0 0 9 9] /Resources << >> {group}");
            let doc = form_doc("", &[&form(&own, "")]);
            let unsaid = |group| unsaid(&doc, ObjRef::new(4, 0), IDENTITY, region, group);
            assert_eq!(unsaid(false), Some(Vec::new()), "{group}");
            let plain = parsed(&doc, "<< /Group << /S /Transparency >> >>");
            let expected = plain.iter().filter(|_| says).cloned().collect();
            assert_eq!(unsaid(true), Some(expected), "{group}");
        }
    }

    /// One copy is for every appearance of a form that has a box, and one that has none
    /// is given a box for each place it is painted from.
    #[test]
    fn a_form_without_a_box_is_painted_by_a_copy_for_each_place() {
        let doc = form_doc("", &[&form("/BBox [0 0 9 9]", ""), &form("", "")]);
        let by = |num, placed, group| painted_by(&doc, ObjRef::new(num, 0), placed, group);
        let moved = [1.0, 0.0, 0.0, 1.0, 5.0, 0.0];
        assert_eq!(by(4, IDENTITY, false), by(4, moved, false));
        assert_ne!(by(4, IDENTITY, false), by(4, IDENTITY, true));
        assert_eq!(by(5, moved, true), by(5, moved, true));
        assert_ne!(by(5, IDENTITY, false), by(5, moved, false));
    }
}
