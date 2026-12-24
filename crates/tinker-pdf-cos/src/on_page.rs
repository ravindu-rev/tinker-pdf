//! An annotation as the page it is on shows it (12.5.3, 12.5.5): where it is
//! seen, which of its appearances is drawn, and where.
//!
//! What flattening draws into a page, and what a page placed on another shows
//! of its annotations. The renderer decides the same of a page it draws.

use crate::appearance::{
    blend_of, box_and_matrix, fit, is_standard_annotation, normal_form, stands_in, subtype_of,
    Matrix, IDENTITY, MARKUP,
};
use crate::build::BlendMode;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::pages::Rect;
use crate::replies::Listed;
use crate::resolve::Resolve;
use crate::write::write_name;

/// Bits of `/F` (12.5.3 Table 165) that say where an annotation is seen, or how it
/// stands there.
const INVISIBLE: i64 = 1;
pub(crate) const HIDDEN: i64 = 1 << 1;
const PRINT: i64 = 1 << 2;
const NO_ROTATE: i64 = 1 << 4;
const NO_VIEW: i64 = 1 << 5;

/// Where an annotation is seen (12.5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seen {
    /// In a print of its page.
    pub(crate) printed: bool,
    /// On a screen.
    pub(crate) shown: bool,
}

/// Where `annotation` is seen, by its `/F` and, where that has `Invisible`, by whether
/// its subtype is one the standard has (Table 165). One made for a view of a 3D
/// annotation is seen nowhere: what a page has of that one is its normal appearance, and
/// not the view ([`marks_a_view`]). Nor is a reply to another annotation of the page
/// ([`Listed::is_reply`]), which is shown in the thread that one begins and not by itself
/// (Table 170).
pub(crate) fn seen(on: &impl Resolve, annotation: &Listed<'_>) -> Seen {
    let flags = flags_of(on, annotation.dict);
    let known = || {
        let subtype = subtype_of(on, annotation.dict);
        subtype.is_some_and(|subtype| is_standard_annotation(&subtype))
    };
    let hidden = flags & HIDDEN != 0
        || flags & INVISIBLE != 0 && !known()
        || marks_a_view(on, annotation.dict)
        || annotation.is_reply(on);
    Seen {
        printed: !hidden && flags & PRINT != 0,
        shown: !hidden && flags & NO_VIEW == 0,
    }
}

/// Whether `annotation` is a markup made for a view of a 3D annotation (13.6.6,
/// Table 313): its page shows it only while it shows that artwork from that very
/// view. One that does not name both, an annotation and a view, is made for none,
/// and is shown as any other is.
pub fn marks_a_view(on: &(impl Resolve + ?Sized), annotation: &Dict) -> bool {
    marked_artwork(on, annotation).is_some()
}

/// What the markup `annotation`, where it is made for a view of a 3D annotation
/// ([`marks_a_view`]), says that is: a reference to it, or its name (`/NM`).
pub(crate) fn marked_artwork(on: &(impl Resolve + ?Sized), annotation: &Dict) -> Option<Object> {
    let is_one_of = |dict: &Dict, types: &[&[u8]]| {
        let subtype = on.resolve_key(dict, on.intern(b"Subtype"));
        let subtype = subtype.as_name().and_then(|name| on.name_bytes(name));
        subtype.is_some_and(|name| types.contains(&&*name))
    };
    if !annotation.contains_key(on.intern(b"ExData")) || !is_one_of(annotation, &MARKUP) {
        return None;
    }
    let made_for = on.resolve_key(annotation, on.intern(b"ExData"));
    let made_for = made_for.as_dict();
    let made_for = made_for.filter(|made_for| is_one_of(made_for, &[b"Markup3D"]))?;
    on.resolve_key(made_for, on.intern(b"3DV")).as_dict()?;
    let stated = made_for.get(on.intern(b"3DA"))?;
    let artwork = on.resolve(stated);
    let is_one = artwork
        .as_dict()
        .map(|artwork| is_one_of(artwork, &[b"3D"]));
    let is_one = is_one.unwrap_or(artwork.as_string().is_some());
    is_one.then(|| stated.clone())
}

/// An annotation's normal appearance, and what takes its space, its own
/// `/Matrix` already applied, to the page's.
pub(crate) struct Appearance {
    /// The form XObject drawn.
    pub(crate) form: ObjRef,
    /// The matrix to concatenate before drawing it.
    pub(crate) matrix: Matrix,
    /// The blend mode it is painted in, the annotation's `/BM`: in any but
    /// `Normal` as the one transparency group it is (ISO 32000-2 12.5.5).
    pub(crate) mode: BlendMode,
    /// The layer it is shown and hidden with, the annotation's `/OC`
    /// (8.11.3.3): what is drawn in its place is content of that layer.
    pub(crate) layer: Option<Object>,
    /// The rectangle nothing of it is outside of; `None` for a form that has no box
    /// to cut it off.
    pub(crate) within: Option<Rect>,
}

/// What `annotation` shows on a page turned clockwise by `turn` degrees when
/// the page is viewed, or `None` where it shows nothing: it is not seen on a
/// screen ([`seen`]), a pop-up, or has no appearance a rectangle has room for.
pub(crate) fn appearance(
    on: &impl Resolve,
    annotation: &Listed<'_>,
    turn: u16,
) -> Option<Appearance> {
    let is_window = subtype_of(on, annotation.dict).as_deref() == Some(b"Popup");
    if is_window || !seen(on, annotation).shown {
        return None;
    }
    shown(on, annotation.dict, turn)
}

fn flags_of(on: &impl Resolve, annotation: &Dict) -> i64 {
    let flags = on.resolve_key(annotation, on.intern(b"F"));
    flags.as_int().unwrap_or(0)
}

/// Whether `annotation` stands upright however its page is turned: its `/F` has
/// `NoRotate` (12.5.3), or it is a text annotation, a sticky note, which behaves as
/// though it always had (12.5.6.4).
pub(crate) fn is_upright(on: &impl Resolve, annotation: &Dict) -> bool {
    flags_of(on, annotation) & NO_ROTATE != 0
        || subtype_of(on, annotation).as_deref() == Some(b"Text")
}

/// [`appearance`] for an annotation that is known to be shown, or `None` where it has
/// none a rectangle has room for.
pub(crate) fn shown(on: &impl Resolve, annotation: &Dict, turn: u16) -> Option<Appearance> {
    let rect = Rect::read(on, annotation, on.intern(b"Rect"))?;
    let form = normal_form(on, annotation)?;
    let (bbox, matrix) = box_and_matrix(on, form);
    let fitted = fit(bbox, matrix, rect)?;
    let turned = if is_upright(on, annotation) { turn } else { 0 };
    // An `/OC` that is no dictionary is no layer, and hides nothing.
    let layer = annotation.get(on.intern(b"OC"));
    let layer = layer.filter(|layer| on.resolve(layer).as_dict().is_some());
    Some(Appearance {
        form,
        matrix: upright(fitted, rect, turned),
        mode: blend_of(on, annotation),
        layer: layer.cloned(),
        within: bbox.and_then(|_| stands_in(rect, upright(IDENTITY, rect, turned))),
    })
}

/// A graphics state that selects `mode` (8.4.5), its names `intern`'s.
pub(crate) fn blend_state(mode: BlendMode, intern: impl Fn(&[u8]) -> Name) -> Object {
    Object::Dict(Dict::from_iter([
        (Name::TYPE, Object::Name(intern(b"ExtGState"))),
        (intern(b"BM"), Object::Name(intern(mode.pdf_name()))),
    ]))
}

/// Writes the operators that draw the form registered as `name` through
/// `matrix`, in the layer registered as `layer` where it is in one, and under the
/// graphics state registered as `state` where there is one, leaving the state as
/// it was.
pub(crate) fn draw(
    out: &mut Vec<u8>,
    matrix: &Matrix,
    name: &[u8],
    state: Option<&[u8]>,
    layer: Option<&[u8]>,
) {
    if let Some(layer) = layer {
        out.extend_from_slice(b"/OC ");
        write_name(out, layer);
        out.extend_from_slice(b" BDC ");
    }
    let [a, b, c, d, e, f] = matrix;
    out.extend_from_slice(format!("q {a} {b} {c} {d} {e} {f} cm ").as_bytes());
    if let Some(state) = state {
        write_name(out, state);
        out.extend_from_slice(b" gs ");
    }
    write_name(out, name);
    out.extend_from_slice(b" Do Q");
    if layer.is_some() {
        out.extend_from_slice(b" EMC");
    }
    out.push(b'\n');
}

/// `matrix`, then turned counter-clockwise by `turn` degrees about the upper
/// left corner of `rect`: what stands an annotation whose `NoRotate` is set
/// upright on a page turned clockwise by as much (12.5.3).
fn upright(matrix: Matrix, rect: Rect, turn: u16) -> Matrix {
    let (cos, sin) = match turn {
        90 => (0.0, 1.0),
        180 => (-1.0, 0.0),
        270 => (0.0, -1.0),
        _ => return matrix,
    };
    let (x, y) = (rect.x0, rect.y1);
    let [a, b, c, d, e, f] = matrix;
    [
        a * cos - b * sin,
        a * sin + b * cos,
        c * cos - d * sin,
        c * sin + d * cos,
        (e - x) * cos - (f - y) * sin + x,
        (e - x) * sin + (f - y) * cos + y,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::CosDocument;
    use crate::replies::Replies;

    /// `annotation` as the first of its page, after which it lists object 3 and one that
    /// answers nothing.
    fn listed<T>(annotation: &Dict, read: impl FnOnce(&Listed<'_>) -> T) -> T {
        let entries = [
            Object::Dict(annotation.clone()),
            Object::Ref(ObjRef::new(3, 0)),
        ];
        read(&Listed {
            dict: annotation,
            place: 0,
            replies: &Replies::among(&entries),
        })
    }

    /// A document whose object 3 is an annotation with `entries`, and those from 4 on
    /// forms: of a unit square, of one that is turned, without a box, and of a box that
    /// encloses nothing.
    fn annotated(entries: &str) -> (CosDocument, Dict) {
        let form =
            |more: &str| format!("<< /Subtype /Form {more} /Length 1 >>\nstream\nf\nendstream");
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [] /Count 0 >>".to_owned(),
            format!("<< /Type /Annot {entries} >>"),
            form("/BBox [0 0 1 1]"),
            form("/BBox [0 0 1 1] /Matrix [0 1 -1 0 0 0]"),
            form(""),
            form("/BBox [0 0 0 1]"),
        ];
        let mut bytes = b"%PDF-1.7\n".to_vec();
        for (number, object) in (1..).zip(&objects) {
            bytes.extend_from_slice(format!("{number} 0 obj\n{object}\nendobj\n").as_bytes());
        }
        bytes.extend_from_slice(b"trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n");
        let doc = CosDocument::open(bytes).expect("it opens");
        let annotation = doc.get(ObjRef::new(3, 0)).expect("the annotation");
        let annotation = annotation.as_dict().expect("a dictionary").clone();
        (doc, annotation)
    }

    /// What an annotation with `entries` shows on a page turned by `turn`:
    /// the form drawn and where its unit square lands.
    fn shown(entries: &str, turn: u16) -> Option<(u32, [f64; 6])> {
        let (doc, annotation) = annotated(entries);
        let shown = listed(&annotation, |annotation| appearance(&doc, annotation, turn))?;
        Some((shown.form.num, shown.matrix))
    }

    /// Table 165: where the flags have an annotation seen, whatever it looks like.
    #[test]
    fn the_flags_say_where_an_annotation_is_seen() {
        for (subtype, flags, printed, shown) in [
            ("Square", 0, false, true),
            ("Square", 4, true, true),
            ("Square", 32, false, false),
            ("Square", 36, true, false),
            ("Square", 2 | 4, false, false),
            // `Invisible` says something of a subtype that the standard does not have.
            ("Square", 1 | 4, true, true),
            ("Sparkle", 1 | 4, false, false),
            ("Sparkle", 4, true, true),
        ] {
            let (doc, of) = annotated(&format!("/Subtype /{subtype} /F {flags}"));
            assert_eq!(
                listed(&of, |of| seen(&doc, of)),
                Seen { printed, shown },
                "{subtype} {flags}"
            );
        }
        // Table 170: a reply is seen in the thread it is in and not by itself, and a
        // subordinate of a group is.
        let view = "/ExData << /Subtype /Markup3D /3DA (the part) /3DV << >> >>";
        for (more, is_seen) in [
            (view, false),
            ("/IRT 3 0 R", false),
            ("/IRT 3 0 R /RT /R", false),
            ("/IRT 3 0 R /RT /Group", true),
            // What it names is not on its page.
            ("/IRT 1 0 R", true),
        ] {
            let (doc, of) = annotated(&format!("/Subtype /Text /F 4 {more}"));
            let expected = Seen {
                printed: is_seen,
                shown: is_seen,
            };
            assert_eq!(listed(&of, |of| seen(&doc, of)), expected, "{more}");
        }
    }

    /// What an annotation shows is inside its rectangle, which turns with it where it
    /// stands upright on a page that is turned; a form without a box may be anywhere. It
    /// is in a layer where its `/OC` is one.
    #[test]
    fn what_an_annotation_shows_is_in_its_rectangle_and_its_layer() {
        let of = |entries: &str, turn: u16| {
            let (doc, of) = annotated(&format!("/Subtype /Square /Rect [10 20 40 30] {entries}"));
            let shown = listed(&of, |of| appearance(&doc, of, turn)).expect("it is seen");
            let within = shown.within;
            let within = within.map(|within| [within.x0, within.y0, within.x1, within.y1]);
            (within, shown.layer.is_some())
        };
        let upright = "/F 16 /AP << /N 4 0 R >>";
        let own = Some([10.0, 20.0, 40.0, 30.0]);
        assert_eq!(of("/AP << /N 4 0 R >>", 90), (own, false));
        for (turn, within) in [
            (0, [10.0, 20.0, 40.0, 30.0]),
            (90, [10.0, 30.0, 20.0, 60.0]),
            (180, [-20.0, 30.0, 10.0, 40.0]),
            (270, [0.0, 0.0, 10.0, 30.0]),
        ] {
            assert_eq!(of(upright, turn), (Some(within), false), "{turn}");
        }
        assert_eq!(of("/AP << /N 6 0 R >>", 0), (None, false));
        for (layer, is_one) in [
            ("<< /Type /OCMD >>", true),
            ("9 0 R", false),
            ("null", false),
        ] {
            let entries = format!("/AP << /N 4 0 R >> /OC {layer}");
            assert_eq!(of(&entries, 0), (own, is_one), "{layer}");
        }
    }

    #[test]
    fn an_annotation_shows_its_normal_appearance_in_its_rectangle() {
        const SQUARE: &str = "/Subtype /Square /Rect [10 20 40 30]";
        let fitted = [30.0, 0.0, 0.0, 10.0, 10.0, 20.0];
        for (entries, expected) in [
            ("/AP << /N 4 0 R >>", Some((4, fitted))),
            // 12.5.5: the box of the turned form is what is fitted, so the
            // matrix that turns it is not said again.
            (
                "/AP << /N 5 0 R >>",
                Some((5, [30.0, 0.0, 0.0, 10.0, 40.0, 20.0])),
            ),
            // One with no box is drawn where its own space puts it.
            (
                "/AP << /N 6 0 R >>",
                Some((6, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0])),
            ),
            ("/AP << /N 7 0 R >>", None),
            // The state it is in, or the only one there is.
            (
                "/AS /On /AP << /N << /Off 5 0 R /On 4 0 R >> >>",
                Some((4, fitted)),
            ),
            ("/AS /No /AP << /N << /Off 5 0 R /On 4 0 R >> >>", None),
            ("/AP << /N << /On 4 0 R >> >>", Some((4, fitted))),
            ("/AP << /N << /Off 5 0 R /On 4 0 R >> >>", None),
            ("", None),
            // Table 165: hidden, not viewed, and invisible, which hides only
            // an annotation of no standard type.
            ("/F 4 /AP << /N 4 0 R >>", Some((4, fitted))),
            ("/F 2 /AP << /N 4 0 R >>", None),
            ("/F 32 /AP << /N 4 0 R >>", None),
            ("/F 1 /AP << /N 4 0 R >>", Some((4, fitted))),
        ] {
            assert_eq!(
                shown(&format!("{SQUARE} {entries}"), 0),
                expected,
                "{entries}"
            );
        }
        let other = "/Rect [10 20 40 30] /AP << /N 4 0 R >>";
        assert!(shown(&format!("/Subtype /Popup {other}"), 0).is_none());
        assert!(shown(&format!("/Subtype /Mine /F 1 {other}"), 0).is_none());
        assert!(shown(&format!("/Subtype /Mine {other}"), 0).is_some());
        assert!(shown("/Subtype /Square /AP << /N 4 0 R >>", 0).is_none());
        let empty = "/Subtype /Square /Rect [10 20 10 30] /AP << /N 4 0 R >>";
        assert!(shown(empty, 0).is_none());
    }

    /// 13.6.6: it is hidden unless the view is the one shown, and what is shown of
    /// a 3D annotation here is its normal appearance.
    #[test]
    fn an_annotation_made_for_a_view_shows_nothing() {
        let shows = |subtype: &str, made_for: &str| {
            let entries = "/Rect [10 20 40 30] /AP << /N 4 0 R >>";
            shown(
                &format!("/Subtype /{subtype} {entries} /ExData {made_for}"),
                0,
            )
            .is_some()
        };
        let artwork = "/3DA << /Subtype /3D >>";
        let whole = format!("<< /Subtype /Markup3D {artwork} /3DV << >> >>");
        assert!(!shows("Square", &whole));
        assert!(!shows("Text", &whole));
        let by_name = "<< /Subtype /Markup3D /3DA (the part) /3DV << >> >>";
        assert!(!shows("Square", by_name));
        // What is no markup annotation has no such entry (Table 170).
        assert!(shows("Link", &whole));
        for made_for in [
            format!("<< /Subtype /MarkupGeo {artwork} /3DV << >> >>"),
            format!("<< {artwork} /3DV << >> >>"),
            format!("<< /Subtype /Markup3D {artwork} >>"),
            "<< /Subtype /Markup3D /3DV << >> >>".to_owned(),
            "<< /Subtype /Markup3D /3DA << /Subtype /Square >> /3DV << >> >>".to_owned(),
            "<< /Subtype /Markup3D /3DA 9 0 R /3DV << >> >>".to_owned(),
            format!("<< /Subtype /Markup3D {artwork} /3DV (a view) >>"),
            "(a view)".to_owned(),
        ] {
            assert!(shows("Square", &made_for), "{made_for}");
        }
    }

    /// 12.5.3: about its upper left corner, against the page's turn.
    #[test]
    fn an_annotation_that_does_not_turn_stands_upright() {
        // A text annotation is one whether or not it says so (12.5.6.4).
        for which in ["/Subtype /Square /F 16", "/Subtype /Text"] {
            let entries = format!("{which} /Rect [10 20 40 30] /AP << /N 4 0 R >>");
            for (turn, matrix) in [
                (0, [30.0, 0.0, 0.0, 10.0, 10.0, 20.0]),
                (90, [0.0, 30.0, -10.0, 0.0, 20.0, 30.0]),
                (180, [-30.0, 0.0, 0.0, -10.0, 10.0, 40.0]),
                (270, [0.0, -30.0, 10.0, 0.0, 0.0, 30.0]),
            ] {
                assert_eq!(shown(&entries, turn), Some((4, matrix)), "{which} {turn}");
            }
        }
    }
}
