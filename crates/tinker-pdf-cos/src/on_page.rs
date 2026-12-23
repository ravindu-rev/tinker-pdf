//! An annotation as the page it is on shows it (12.5.3, 12.5.5): which of its
//! appearances is drawn, and where.
//!
//! What flattening draws into a page, and what a page placed on another shows
//! of its annotations. The renderer decides the same of a page it draws.

use crate::appearance::blend_of;
use crate::build::BlendMode;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::pages::Rect;
use crate::resolve::Resolve;
use crate::write::write_name;

/// Bits of `/F` (12.5.3 Table 165) that keep an annotation off its page or
/// place it there.
const INVISIBLE: i64 = 1;
const HIDDEN: i64 = 1 << 1;
const NO_ROTATE: i64 = 1 << 4;
const NO_VIEW: i64 = 1 << 5;

/// The annotation types ISO 32000 defines (12.5.6 Table 169, and the two
/// ISO 32000-2 adds), whose appearance `Invisible` does not hide.
const STANDARD: [&[u8]; 28] = [
    b"Text",
    b"Link",
    b"FreeText",
    b"Line",
    b"Square",
    b"Circle",
    b"Polygon",
    b"PolyLine",
    b"Highlight",
    b"Underline",
    b"Squiggly",
    b"StrikeOut",
    b"Caret",
    b"Stamp",
    b"Ink",
    b"Popup",
    b"FileAttachment",
    b"Sound",
    b"Movie",
    b"Screen",
    b"Widget",
    b"PrinterMark",
    b"TrapNet",
    b"Watermark",
    b"Redact",
    b"3D",
    b"Projection",
    b"RichMedia",
];

/// The types of those that are markup annotations (12.5.6.2), and so may be made
/// for something outside themselves (Table 170, `/ExData`).
const MARKUP: [&[u8]; 18] = [
    b"Text",
    b"FreeText",
    b"Line",
    b"Square",
    b"Circle",
    b"Polygon",
    b"PolyLine",
    b"Highlight",
    b"Underline",
    b"Squiggly",
    b"StrikeOut",
    b"Caret",
    b"Stamp",
    b"Ink",
    b"FileAttachment",
    b"Sound",
    b"Redact",
    b"Projection",
];

/// Whether `annotation` is a markup made for a view of a 3D annotation (13.6.6,
/// Table 313): its page shows it only while it shows that artwork from that very
/// view. One that does not name both, an annotation and a view, is made for none,
/// and is shown as any other is.
pub fn marks_a_view(on: &(impl Resolve + ?Sized), annotation: &Dict) -> bool {
    let is_one_of = |dict: &Dict, types: &[&[u8]]| {
        let subtype = on.resolve_key(dict, on.intern(b"Subtype"));
        let subtype = subtype.as_name().and_then(|name| on.name_bytes(name));
        subtype.is_some_and(|name| types.contains(&&*name))
    };
    if !annotation.contains_key(on.intern(b"ExData")) || !is_one_of(annotation, &MARKUP) {
        return false;
    }
    let made_for = on.resolve_key(annotation, on.intern(b"ExData"));
    let made_for = made_for.as_dict();
    let Some(made_for) = made_for.filter(|made_for| is_one_of(made_for, &[b"Markup3D"])) else {
        return false;
    };
    let view = on.resolve_key(made_for, on.intern(b"3DV"));
    // The 3D annotation, or its name (`/NM`).
    let shows = on.resolve_key(made_for, on.intern(b"3DA"));
    let is_one = shows.as_dict().map(|shows| is_one_of(shows, &[b"3D"]));
    view.as_dict().is_some() && is_one.unwrap_or(shows.as_string().is_some())
}

/// An annotation's normal appearance, and what takes its space, its own
/// `/Matrix` already applied, to the page's.
pub(crate) struct Appearance {
    /// The form XObject drawn.
    pub(crate) form: ObjRef,
    /// The matrix to concatenate before drawing it.
    pub(crate) matrix: [f64; 6],
    /// The blend mode it is painted in, the annotation's `/BM`: in any but
    /// `Normal` as the one transparency group it is (ISO 32000-2 12.5.5).
    pub(crate) mode: BlendMode,
    /// The layer it is shown and hidden with, the annotation's `/OC`
    /// (8.11.3.3): what is drawn in its place is content of that layer.
    pub(crate) layer: Option<Object>,
}

/// What `annotation` shows on a page turned clockwise by `turn` degrees when
/// the page is viewed, or `None` where it shows nothing: it is hidden or not
/// viewed, a pop-up, or has no appearance a rectangle has room for; or it is made
/// for a view of a 3D annotation, whose normal appearance is what is shown here and
/// not that view.
pub(crate) fn appearance(on: &impl Resolve, annotation: &Dict, turn: u16) -> Option<Appearance> {
    let flags = on.resolve_key(annotation, on.intern(b"F"));
    let flags = flags.as_int().unwrap_or(0);
    let subtype = annotation.get_name(on.intern(b"Subtype"));
    let subtype = subtype.and_then(|name| on.name_bytes(name));
    let subtype = subtype.as_deref().unwrap_or_default();
    if flags & (HIDDEN | NO_VIEW) != 0
        || flags & INVISIBLE != 0 && !STANDARD.contains(&subtype)
        || subtype == b"Popup"
        || marks_a_view(on, annotation)
    {
        return None;
    }
    let rect = on.resolve_key(annotation, on.intern(b"Rect"));
    let rect = rect.as_array().and_then(Rect::from_array)?;
    let form = normal(on, annotation)?;
    let fitted = fitted(on, form, rect)?;
    let turned = if flags & NO_ROTATE == 0 { 0 } else { turn };
    Some(Appearance {
        form,
        matrix: upright(fitted, rect, turned),
        mode: blend_of(on, annotation),
        layer: annotation.get(on.intern(b"OC")).cloned(),
    })
}

/// A graphics state that selects `mode` (8.4.5), its names `intern`'s.
pub(crate) fn blend_state(mode: BlendMode, intern: impl Fn(&[u8]) -> Name) -> Object {
    Object::Dict(Dict::from_iter([
        (Name::TYPE, Object::Name(intern(b"ExtGState"))),
        (intern(b"BM"), Object::Name(intern(mode.pdf_name()))),
    ]))
}

/// What the dictionary of a form has to say beside what it says, `form`, to be the
/// transparency group its appearance is (11.6.6): one that is neither isolated nor
/// knockout, which 12.5.5 takes an appearance without a `/Group` for. `None` where it
/// is a group already.
pub(crate) fn group_unsaid(on: &impl Resolve, form: &Dict) -> Option<(Name, Object)> {
    let (key, subtype) = (on.intern(b"Group"), on.intern(b"S"));
    let transparency = on.intern(b"Transparency");
    let own = on.resolve_key(form, key);
    let own = own.as_dict().map(|own| on.resolve_key(own, subtype));
    if own.is_some_and(|own| own.as_name() == Some(transparency)) {
        return None;
    }
    let group = Dict::from_iter([(subtype, Object::Name(transparency))]);
    Some((key, Object::Dict(group)))
}

/// Writes the operators that draw the form registered as `name` through
/// `matrix`, in the layer registered as `layer` where it is in one, and under the
/// graphics state registered as `state` where there is one, leaving the state as
/// it was.
pub(crate) fn draw(
    out: &mut Vec<u8>,
    matrix: &[f64; 6],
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

/// The stream `/AP /N` is, or the one of its states `/AS` names. A dictionary
/// of states and no `/AS` is the only state it has, where it has one.
fn normal(on: &impl Resolve, annotation: &Dict) -> Option<ObjRef> {
    let appearances = on.resolve_key(annotation, on.intern(b"AP"));
    let normal = appearances.as_dict()?.get(on.intern(b"N"))?;
    let states = on.resolve(normal);
    // By being a stream, and not by a `/BBox`: a form that leaves it out is
    // drawn unclipped, where a dictionary of states with no such state would
    // draw nothing. A stream an editor wrote is read as its dictionary, and
    // that it has bytes says what it is.
    let is_stream = states.as_stream().is_some()
        || normal
            .as_objref()
            .is_some_and(|form| on.stream_decoded(form).is_ok());
    if is_stream {
        return normal.as_objref();
    }
    let states = states.as_dict()?;
    match annotation.get_name(on.intern(b"AS")) {
        Some(state) => states.get_ref(state),
        None => {
            let mut all = states.iter().filter_map(|(_, state)| state.as_objref());
            all.next().filter(|_| all.next().is_none())
        }
    }
}

/// 12.5.5's algorithm, reduced to the scale and the offset it comes to: the
/// box of the form's `/BBox` through its `/Matrix`, fitted onto `rect`. A form
/// with no box is drawn where its own matrix puts it; a box or a rectangle of
/// no area has nothing drawn in it.
fn fitted(on: &impl Resolve, form: ObjRef, rect: Rect) -> Option<[f64; 6]> {
    let object = on.get(form).ok()?;
    let dict = object.as_dict()?;
    if rect.is_empty() {
        return None;
    }
    let bbox = on.resolve_key(dict, on.intern(b"BBox"));
    let Some(bbox) = bbox.as_array().and_then(Rect::from_array) else {
        return Some([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    };
    if bbox.is_empty() {
        return None;
    }
    let matrix = matrix_of(on, dict, on.intern(b"Matrix"));
    let [a, b, c, d, e, f] = matrix.unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for (x, y) in [
        (bbox.x0, bbox.y0),
        (bbox.x1, bbox.y0),
        (bbox.x1, bbox.y1),
        (bbox.x0, bbox.y1),
    ] {
        let (x, y) = (a * x + c * y + e, b * x + d * y + f);
        low = [low[0].min(x), low[1].min(y)];
        high = [high[0].max(x), high[1].max(y)];
    }
    let (wide, tall) = (high[0] - low[0], high[1] - low[1]);
    let usable = |extent: f64| extent > f64::EPSILON && extent.is_finite();
    if !usable(wide) || !usable(tall) {
        return None;
    }
    let across = (rect.x1 - rect.x0) / wide;
    let up = (rect.y1 - rect.y0) / tall;
    Some([
        across,
        0.0,
        0.0,
        up,
        rect.x0 - low[0] * across,
        rect.y0 - low[1] * up,
    ])
}

/// Six numbers under `key` of `dict`, or `None` where there are not six.
pub(crate) fn matrix_of(on: &impl Resolve, dict: &Dict, key: Name) -> Option<[f64; 6]> {
    let numbers = on.resolve_key(dict, key);
    let numbers: Vec<f64> = numbers
        .as_array()?
        .iter()
        .filter_map(Object::as_number)
        .collect();
    let numbers: [f64; 6] = numbers.try_into().ok()?;
    numbers.iter().all(|n| n.is_finite()).then_some(numbers)
}

/// `matrix`, then turned counter-clockwise by `turn` degrees about the upper
/// left corner of `rect`: what stands an annotation whose `NoRotate` is set
/// upright on a page turned clockwise by as much (12.5.3).
fn upright(matrix: [f64; 6], rect: Rect, turn: u16) -> [f64; 6] {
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

    /// What an annotation with `entries` shows on a page turned by `turn`:
    /// the form drawn and where its unit square lands.
    fn shown(entries: &str, turn: u16) -> Option<(u32, [f64; 6])> {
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
        let shown = appearance(&doc, annotation.as_dict()?, turn)?;
        Some((shown.form.num, shown.matrix))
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
        let entries = "/Subtype /Square /Rect [10 20 40 30] /F 16 /AP << /N 4 0 R >>";
        for (turn, matrix) in [
            (0, [30.0, 0.0, 0.0, 10.0, 10.0, 20.0]),
            (90, [0.0, 30.0, -10.0, 0.0, 20.0, 30.0]),
            (180, [-30.0, 0.0, 0.0, -10.0, 10.0, 40.0]),
            (270, [0.0, -30.0, 10.0, 0.0, 0.0, 30.0]),
        ] {
            assert_eq!(shown(entries, turn), Some((4, matrix)), "{turn}");
        }
    }
}
