//! Building annotation dictionaries (12.5.6): four of the common types from what
//! they say, and for one of any type the `/Rect` its own points need and its
//! `/Contents` as the standard has them.

use crate::appearance::{box_room, corners, extent, Turned};
use crate::doc::CosDocument;
use crate::name::Name;
use crate::object::{Dict, Object, PdfString};
use crate::pages::Rect;
use crate::resolve::Resolve;
use crate::text_string::encode_text_string;
use crate::write::written_real;

/// A colour, as components from zero to one.
#[derive(Clone, Copy, Debug)]
pub struct Color {
    /// Red.
    pub r: f64,
    /// Green.
    pub g: f64,
    /// Blue.
    pub b: f64,
}

fn base(doc: &CosDocument, subtype: &[u8], rect: Rect) -> Dict {
    let mut dict = Dict::new();
    dict.insert(Name::TYPE, Object::Name(doc.intern(b"Annot")));
    dict.insert(doc.intern(b"Subtype"), Object::Name(doc.intern(subtype)));
    dict.insert(doc.intern(b"Rect"), corners(rect));
    // 12.5.2: /F bit 3 is Print, which every annotation meant to appear
    // on paper must set. Viewers show unset ones on screen only, which is
    // a common and confusing omission.
    dict.insert(doc.intern(b"F"), Object::Int(4));
    dict
}

/// `text` as an annotation's `/Contents`, encoded for a document of `version`: its
/// paragraphs "separated by a CARRIAGE RETURN (0Dh)" and not by a line feed
/// (12.5.6.2), however `text` ends its lines.
#[must_use]
pub fn contents(text: &str, version: (u8, u8)) -> PdfString {
    encode_text_string(&paragraphs(text), version)
}

/// `text` with each of its lines ended as 12.5.6.2 has `/Contents` end a
/// paragraph, by a carriage return alone.
#[must_use]
pub fn paragraphs(text: &str) -> String {
    text.replace("\r\n", "\r").replace('\n', "\r")
}

/// How much more room than what is drawn of it an annotation's `/Rect` is given on
/// each side, in units of user space: the edge of a stroke is not then the edge of
/// the box its appearance is clipped to.
const ROOM: f64 = 1.0;

/// Writes the `/Rect` of an annotation that its own points place
/// ([`crate::appearance::extent`]): the smallest that holds what is drawn of it and
/// a unit of room on each side, its corners at whole hundredths of a unit. A link's is
/// the smallest that holds its quadrilaterals, nothing being drawn of one.
///
/// A free text annotation is placed by its `/Rect`, which holds its callout too:
/// where the callout goes outside it, `/Rect` is widened to hold it and `/RD` with
/// it, so that the box of the text stays where it was. Where it stands `turned`, that
/// is made what it is with the wider `/Rect`.
///
/// False, with `annotation` as it was, for one that its `/Rect` alone places, and
/// where the entry that places it is absent or malformed.
pub fn place(doc: &dyn Resolve, annotation: &mut Dict, turned: Option<&mut Turned>) -> bool {
    if annotation.get_name(doc.intern(b"Subtype")) != Some(doc.intern(b"FreeText")) {
        let Some(held) = held(doc, annotation) else {
            return false;
        };
        annotation.insert(doc.intern(b"Rect"), corners(held));
        return true;
    }
    standing(doc, annotation, turned, |note| {
        let (Some(held), Some((rect, inner))) = (held(doc, note), text_box(doc, note)) else {
            return false;
        };
        restate(doc, note, inner, hull(rect, held));
        true
    })
}

/// [`place`] for an annotation that was `was`, and stood as `stood` says, where how far
/// what is drawn of it goes has changed since: `/Rect` is worked out again. The box of a
/// free text's text stays where it is, and of its `/Rect` the sides that were out for
/// its callout come in, as far as the box and the cloud round it let them.
///
/// False, with `annotation` as it was, for one that goes as far as it did, and as
/// [`place`] says.
pub fn place_again(
    doc: &dyn Resolve,
    was: &Dict,
    stood: Option<&Turned>,
    annotation: &mut Dict,
    turned: Option<&mut Turned>,
) -> bool {
    if annotation.get_name(doc.intern(b"Subtype")) != Some(doc.intern(b"FreeText")) {
        return extent(doc, was) != extent(doc, annotation) && place(doc, annotation, turned);
    }
    let was = stood.map_or_else(|| was.clone(), |stood| stood.upright(doc, was));
    standing(doc, annotation, turned, |note| {
        let (before, now) = (extent(doc, &was), extent(doc, note));
        let Some((rect, inner)) = text_box(doc, note).filter(|_| before != now) else {
            return false;
        };
        let cloud = box_room(doc, note, inner);
        let mut rect = rect;
        if let Some(out) = before {
            if out.x0 < inner.x0 {
                rect.x0 = rect.x0.max(inner.x0 - cloud);
            }
            if out.y0 < inner.y0 {
                rect.y0 = rect.y0.max(inner.y0 - cloud);
            }
            if out.x1 > inner.x1 {
                rect.x1 = rect.x1.min(inner.x1 + cloud);
            }
            if out.y1 > inner.y1 {
                rect.y1 = rect.y1.min(inner.y1 + cloud);
            }
        }
        let rect = held(doc, note).map_or(rect, |held| hull(rect, held));
        restate(doc, note, inner, rect);
        true
    })
}

/// Places `annotation` by `place`, which is given it as it is before it is turned.
fn standing(
    doc: &dyn Resolve,
    annotation: &mut Dict,
    turned: Option<&mut Turned>,
    place: impl FnOnce(&mut Dict) -> bool,
) -> bool {
    let Some(turned) = turned else {
        return place(annotation);
    };
    let mut upright = turned.upright(doc, annotation);
    let placed = place(&mut upright);
    if placed {
        turned.follow(doc, &upright, annotation);
    }
    placed
}

/// The `/Rect` that holds what is drawn of `annotation` where its points place it.
fn held(doc: &dyn Resolve, annotation: &Dict) -> Option<Rect> {
    let extent = extent(doc, annotation)?;
    if annotation.get_name(doc.intern(b"Subtype")) == Some(doc.intern(b"Link")) {
        return Some(extent);
    }
    // Out to the next hundredth, but for what the drawing's four decimals round to.
    let down = |v: f64| ((v - ROOM) * 100.0 + 0.01).floor() / 100.0;
    let up = |v: f64| ((v + ROOM) * 100.0 - 0.01).ceil() / 100.0;
    Some(Rect {
        x0: down(extent.x0),
        y0: down(extent.y0),
        x1: up(extent.x1),
        y1: up(extent.y1),
    })
}

/// The smallest rectangle that holds two.
fn hull(one: Rect, other: Rect) -> Rect {
    Rect {
        x0: one.x0.min(other.x0),
        y0: one.y0.min(other.y0),
        x1: one.x1.max(other.x1),
        y1: one.y1.max(other.y1),
    }
}

/// The `/Rect` of a free text annotation, and the box its text is in: that less `/RD`.
fn text_box(doc: &dyn Resolve, annotation: &Dict) -> Option<(Rect, Rect)> {
    let rect = doc.resolve_key(annotation, doc.intern(b"Rect"));
    let rect = Rect::from_array(rect.as_array()?)?;
    let inside = doc.resolve_key(annotation, doc.intern(b"RD"));
    if inside.is_null() {
        return Some((rect, rect));
    }
    let inside: Option<Vec<f64>> = inside
        .as_array()?
        .iter()
        .map(|item| doc.resolve(item).as_number())
        .collect();
    let &[left, top, right, bottom] = inside?.as_slice() else {
        return None;
    };
    let inner = Rect {
        x0: rect.x0 + left,
        y0: rect.y0 + bottom,
        x1: rect.x1 - right,
        y1: rect.y1 - top,
    };
    Some((rect, inner))
}

/// Gives a free text annotation whose text is in the box `inner` the `/Rect` `rect`, and
/// the `/RD` that leaves the box where it is.
fn restate(doc: &dyn Resolve, annotation: &mut Dict, inner: Rect, rect: Rect) {
    let (key, differences) = (doc.intern(b"Rect"), doc.intern(b"RD"));
    let stated = doc.resolve_key(annotation, key);
    if stated.as_array().and_then(Rect::from_array) == Some(rect) {
        return;
    }
    let inside = [
        inner.x0 - rect.x0,
        rect.y1 - inner.y1,
        rect.x1 - inner.x1,
        inner.y0 - rect.y0,
    ]
    .map(written_real);
    annotation.insert(key, corners(rect));
    if inside != [0.0; 4] || annotation.contains_key(differences) {
        let inside = inside.into_iter().map(Object::Real);
        annotation.insert(differences, Object::Array(inside.collect()));
    }
}

/// A text-highlight annotation over the given quads.
///
/// Each quad's corners are in the order files hold them: the upper left, the upper
/// right, the lower left and the lower right of the text. 12.5.6.10 says they go
/// round the quadrilateral counter-clockwise from the lower left instead, and the
/// appearance is drawn right from either; most readers expect the first. The
/// rectangle holds every corner, whichever way the text runs: upside down, its
/// upper left corner is the lowest and the furthest right.
#[must_use]
pub fn highlight(doc: &CosDocument, quads: &[[f64; 8]], color: Color) -> Dict {
    let mut bounds = Rect {
        x0: f64::INFINITY,
        y0: f64::INFINITY,
        x1: f64::NEG_INFINITY,
        y1: f64::NEG_INFINITY,
    };
    for corner in quads.iter().flat_map(|quad| quad.chunks_exact(2)) {
        if let &[x, y] = corner {
            bounds.x0 = bounds.x0.min(x);
            bounds.y0 = bounds.y0.min(y);
            bounds.x1 = bounds.x1.max(x);
            bounds.y1 = bounds.y1.max(y);
        }
    }

    let mut dict = base(doc, b"Highlight", bounds);
    let mut points = Vec::with_capacity(quads.len() * 8);
    for quad in quads {
        for value in quad {
            points.push(Object::Real(*value));
        }
    }
    dict.insert(doc.intern(b"QuadPoints"), Object::Array(points));
    dict.insert(
        doc.intern(b"C"),
        Object::Array(vec![
            Object::Real(color.r),
            Object::Real(color.g),
            Object::Real(color.b),
        ]),
    );
    dict
}

/// A square annotation.
#[must_use]
pub fn square(doc: &CosDocument, rect: Rect, color: Color, width: f64) -> Dict {
    let mut dict = base(doc, b"Square", rect);
    dict.insert(
        doc.intern(b"C"),
        Object::Array(vec![
            Object::Real(color.r),
            Object::Real(color.g),
            Object::Real(color.b),
        ]),
    );
    let mut border = Dict::new();
    border.insert(doc.intern(b"W"), Object::Real(width.max(0.0)));
    dict.insert(doc.intern(b"BS"), Object::Dict(border));
    dict
}

/// A sticky note.
#[must_use]
pub fn text_note(doc: &CosDocument, rect: Rect, contents: &str, open: bool) -> Dict {
    let mut dict = base(doc, b"Text", rect);
    dict.insert(
        doc.intern(b"Contents"),
        Object::String(self::contents(contents, crate::outline::text_version(doc))),
    );
    dict.insert(doc.intern(b"Name"), Object::Name(doc.intern(b"Note")));
    dict.insert(doc.intern(b"Open"), Object::Bool(open));
    dict
}

/// A link to a page in the same document, fitted to the page.
///
/// The destination array and the border come from [`crate::dest`], which
/// is where [`crate::build::DocumentBuilder`] gets them too — one spelling
/// of Table 151 rather than two that can drift. This entry point states
/// `/Fit` because a caller editing an existing document has a page and no
/// layout; a caller *building* one has both, and says which view it wants
/// through [`crate::build::Target`].
#[must_use]
pub fn link(doc: &CosDocument, rect: Rect, page: crate::object::ObjRef) -> Dict {
    let mut dict = base(doc, b"Link", rect);
    // Ruling 6: an explicit destination, never a name that resembles one.
    dict.insert(
        doc.intern(b"Dest"),
        crate::dest::destination_array(doc.names_table(), page, &crate::dest::DestKind::Fit),
    );
    dict.insert(doc.intern(b"Border"), crate::dest::no_border());
    dict
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::tests::{form_doc, parsed};

    /// An annotation's `/Rect`, and its `/RD` where it has one.
    type Placed = (Vec<f64>, Option<Vec<f64>>);

    fn sides(doc: &CosDocument, dict: &Dict) -> Placed {
        let numbers = |key: &[u8]| -> Option<Vec<f64>> {
            let items = dict.get_array(doc.intern(key))?;
            items.iter().map(Object::as_number).collect()
        };
        (numbers(b"Rect").expect("a rectangle"), numbers(b"RD"))
    }

    /// `/Rect` as [`place`] writes it for `annotation`, and its `/RD`.
    fn placed(annotation: &str) -> Option<Placed> {
        let doc = form_doc("", &[]);
        let mut dict = parsed(&doc, annotation);
        if !place(&doc, &mut dict, None) {
            assert_eq!(dict, parsed(&doc, annotation), "nothing is changed");
            return None;
        }
        Some(sides(&doc, &dict))
    }

    /// The same as [`place_again`] writes them, for one that was `was`.
    fn placed_again(was: &str, now: &str) -> Option<Placed> {
        let doc = form_doc("", &[]);
        let mut dict = parsed(&doc, now);
        if !place_again(&doc, &parsed(&doc, was), None, &mut dict, None) {
            assert_eq!(dict, parsed(&doc, now), "nothing is changed");
            return None;
        }
        Some(sides(&doc, &dict))
    }

    fn rect(annotation: &str) -> Vec<f64> {
        placed(annotation).expect("it has points").0
    }

    /// A line is held with a unit to spare: its width, its endings to the tips of
    /// their joins, and its leader lines.
    #[test]
    fn a_line_is_given_a_rectangle_that_holds_it() {
        let line = |entries: &str| rect(&format!("<< /Subtype /Line {entries} >>"));
        assert_eq!(
            line("/L [10 10 50 10] /BS << /W 2 >>"),
            [9.0, 8.0, 51.0, 12.0]
        );
        // A `/Rect` it already has says nothing about where it is.
        assert_eq!(
            line("/L [10 10 50 10] /BS << /W 2 >> /Rect [0 0 5 5]"),
            [9.0, 8.0, 51.0, 12.0]
        );
        // An arrowhead six units long is an equilateral triangle, each of whose
        // corners is a unit past where its sides' middles meet.
        assert_eq!(
            line("/L [10 10 50 10] /LE [/None /ClosedArrow]"),
            [9.0, 4.66, 52.0, 15.34]
        );
        // Three units under the points, twenty more to the line, and five past it.
        assert_eq!(
            line("/L [10 10 50 10] /LL 20 /LLE 5 /LLO 3"),
            [8.5, -19.0, 51.5, 11.0]
        );
        // One that shows nothing is still its two points.
        assert_eq!(line("/L [10 10 50 30] /C []"), [9.0, 9.0, 51.0, 31.0]);
    }

    /// A caption is in the rectangle whole, turned with its line.
    #[test]
    fn a_caption_is_in_the_rectangle() {
        let across = rect("<< /Subtype /Line /L [0 0 200 0] /Cap true /CP /Top /Contents (Up) >>");
        let along = rect("<< /Subtype /Line /L [0 0 0 200] /Cap true /CP /Top /Contents (Up) >>");
        // The line ends where it does; over it are a quarter of the size and all of a
        // line of the caption's own height.
        assert_eq!([across[0], across[1], across[2]], [-1.0, -1.5, 201.0]);
        assert!(across[3] > 0.5 + 0.25 * 9.0 + 0.7 * 9.0 + 1.0, "{across:?}");
        // Reading up the page, over is to its left.
        assert_eq!([along[1], along[2], along[3]], [-1.0, 1.5, 201.0]);
        assert_eq!(along[0], -across[3]);
    }

    #[test]
    fn the_other_annotations_that_are_their_points_are_held_too() {
        assert_eq!(
            rect("<< /Subtype /Polygon /Vertices [10 10 50 10 50 40 10 40] /BS << /W 4 >> >>"),
            [7.0, 7.0, 53.0, 43.0]
        );
        // A cloud's discs are five units round, and the border half a unit on.
        assert_eq!(
            rect(
                "<< /Subtype /Polygon /Vertices [10 10 50 10 50 40 10 40] /BE << /S /C /I 1 >> >>"
            ),
            [3.5, 3.5, 56.5, 46.5]
        );
        assert_eq!(
            rect("<< /Subtype /PolyLine /Vertices [10 10 50 10] /BS << /W 0 >> >>"),
            [9.0, 9.0, 51.0, 11.0]
        );
        assert_eq!(
            rect("<< /Subtype /Polygon /Path [[0 0] [0 12 20 12 20 0]] /BS << /W 0 >> /IC [1 0 0] >>"),
            [-1.0, -1.0, 21.0, 10.0]
        );
        assert_eq!(
            rect("<< /Subtype /Ink /InkList [[10 10 20 10] [40 40]] /BS << /W 4 >> >>"),
            [7.0, 7.0, 43.0, 43.0]
        );
        for subtype in ["Highlight", "Underline", "StrikeOut", "Squiggly", "Redact"] {
            assert_eq!(
                rect(&format!(
                    "<< /Subtype /{subtype} \
                     /QuadPoints [10 30 60 30 10 20 60 20 12.345 18 40 18 12.345 8 40 8] >>"
                )),
                [9.0, 7.0, 61.0, 31.0]
            );
        }
        // The corners are at whole hundredths, outwards.
        assert_eq!(
            rect("<< /Subtype /Highlight /QuadPoints [1.234 9 5.678 9 1.234 3 5.678 3] >>"),
            [0.23, 2.0, 6.68, 10.0]
        );
    }

    /// A free text's callout widens its rectangle and leaves its box where it was.
    #[test]
    fn a_callout_widens_the_rectangle_and_not_the_box() {
        let note = |entries: &str| {
            placed(&format!(
                "<< /Subtype /FreeText /IT /FreeTextCallout {entries} >>"
            ))
        };
        // A line that climbs two for each one across is cut square to itself: its
        // corners at its start are 0.447 further left and 0.224 further down.
        assert_eq!(
            note("/Rect [100 100 200 140] /CL [50 60 80 120 100 120]"),
            Some((
                vec![48.55, 58.77, 200.0, 140.0],
                Some(vec![51.45, 0.0, 0.0, 41.23])
            ))
        );
        // What it already keeps off its sides is kept.
        assert_eq!(
            note("/Rect [100 100 200 140] /RD [1 2 3 4] /CL [220 120 199 120]"),
            Some((
                vec![100.0, 100.0, 221.0, 140.0],
                Some(vec![1.0, 2.0, 24.0, 4.0])
            ))
        );
        // One that holds its callout is as it was.
        let held = "/Rect [0 0 200 200] /RD [100 60 0 100] /CL [50 60 80 120 100 120]";
        assert_eq!(
            note(held),
            Some((
                vec![0.0, 0.0, 200.0, 200.0],
                Some(vec![100.0, 60.0, 0.0, 100.0])
            ))
        );
        // Without a box there is nothing to widen, and a text box has no callout.
        assert_eq!(note("/CL [50 60 80 120]"), None);
        assert_eq!(
            placed("<< /Subtype /FreeText /Rect [0 0 9 9] /CL [50 60 80 120] >>"),
            None
        );
    }

    /// The rectangle of an annotation is worked out again where what is drawn of it goes
    /// somewhere else than it did, and only there: a file's own may have more room, and
    /// is as good for what is as large.
    #[test]
    fn a_rectangle_is_worked_out_again_where_what_it_holds_is_another() {
        let line = |entries: &str| format!("<< /Subtype /Line /Rect [0 0 90 90] {entries} >>");
        let was = line("/L [10 10 50 10] /BS << /W 2 >>");
        for same in [
            "/L [10 10 50 10] /BS << /W 2 >> /C [1 0 0] /T (A)",
            // Malformed, so that nothing says where it is.
            "/L [10 10 50] /BS << /W 2 >>",
        ] {
            assert_eq!(placed_again(&was, &line(same)), None, "{same}");
        }
        assert_eq!(
            placed_again(&was, &line("/L [10 10 50 10] /BS << /W 4 >>")),
            Some((vec![9.0, 7.0, 51.0, 13.0], None))
        );
        // A link is as large as its quadrilaterals, with nothing to spare.
        let link =
            |quads: &str| format!("<< /Subtype /Link /Rect [0 0 9 9] /QuadPoints [{quads}] >>");
        assert_eq!(
            placed_again(&link("0 9 9 9 0 0 9 0"), &link("10 30 60 30 10 20 60 20")),
            Some((vec![10.0, 20.0, 60.0, 30.0], None))
        );
        assert_eq!(
            placed_again(
                "<< /Subtype /Square /Rect [0 0 9 9] >>",
                "<< /Subtype /Square /Rect [0 0 9 9] /BS << /W 4 >> >>"
            ),
            None
        );
    }

    /// The sides that were out for a callout come in when it goes elsewhere, as far as the
    /// box and its cloud let them, and those that were not stay; the box stays.
    #[test]
    fn a_callouts_rectangle_goes_with_it() {
        let note =
            |entries: &str| format!("<< /Subtype /FreeText /IT /FreeTextCallout {entries} >>");
        let held = "/Rect [48.55 58.77 210 140] /RD [51.45 0 10 41.23]";
        let was = note(&format!("{held} /CL [50 60 80 120 100 120]"));
        let then = |entries: &str| placed_again(&was, &note(&format!("{held} {entries}")));
        assert_eq!(then("/CL [50 60 80 120 100 120] /C [1 0 0]"), None);
        assert_eq!(
            then("/CL [250 120 200 120]"),
            Some((
                vec![100.0, 100.0, 251.0, 140.0],
                Some(vec![0.0, 0.0, 51.0, 0.0])
            ))
        );
        // Without one, the room it had goes and the other sides' stays.
        assert_eq!(
            then(""),
            Some((
                vec![100.0, 100.0, 210.0, 140.0],
                Some(vec![0.0, 0.0, 10.0, 0.0])
            ))
        );
        // A cloud's discs are five units round, and its border half a unit on.
        assert_eq!(
            then("/BE << /S /C /I 1 >>"),
            Some((
                vec![94.5, 94.5, 210.0, 140.0],
                Some(vec![5.5, 0.0, 10.0, 5.5])
            ))
        );
    }

    /// What stands turned is placed as it is before it is, and stays where it stood: a
    /// callout that comes in from the left of a page comes in from over a text that
    /// reads up it.
    #[test]
    fn a_turned_callout_is_placed_as_it_stands() {
        let doc = form_doc("", &[]);
        let note = |callout: &str| {
            let entries = "/Subtype /FreeText /IT /FreeTextCallout /Rect [100 70 170 170]";
            parsed(&doc, &format!("<< {entries} /RD [30 0 0 0] {callout} >>"))
        };
        // Its text is in a hundred by forty, thirty under the top of a hundred by seventy.
        let stood = Turned {
            rect: Rect {
                x0: 85.0,
                y0: 85.0,
                x1: 185.0,
                y1: 155.0,
            },
            cos: 0.0,
            sin: 1.0,
        };
        assert_eq!(
            stood.around(),
            Rect {
                x0: 100.0,
                y0: 70.0,
                x1: 170.0,
                y1: 170.0
            }
        );
        let was = note("/CL [101 120 130 120]");
        let mut dict = note("/CL [181 120 170 120]");
        let mut turned = stood;
        assert!(place_again(
            &doc,
            &was,
            Some(&stood),
            &mut dict,
            Some(&mut turned)
        ));
        let (rect, inside) = sides(&doc, &dict);
        let near = |a: &[f64], b: [f64; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
        assert!(near(&rect, [130.0, 70.0, 182.0, 170.0]), "{rect:?}");
        let inside = inside.expect("the room of the callout");
        assert!(near(&inside, [0.0, 0.0, 12.0, 0.0]), "{inside:?}");
        assert_eq!((turned.cos, turned.sin), (0.0, 1.0));
        assert_eq!(turned.around().x1, 182.0);
        assert!((turned.rect.height() - 52.0).abs() < 1e-9);

        let (mut same, mut turned) = (was.clone(), stood);
        assert!(!place_again(
            &doc,
            &was,
            Some(&stood),
            &mut same,
            Some(&mut turned)
        ));
        assert_eq!(same, was);
    }

    /// What its `/Rect` places, and what says nothing of where it is.
    #[test]
    fn an_annotation_without_points_is_not_placed() {
        for annotation in [
            "<< /Subtype /Square /Rect [0 0 9 9] >>",
            "<< /Subtype /Stamp /Rect [0 0 9 9] >>",
            "<< /Subtype /Redact /Rect [0 0 9 9] >>",
            "<< /Subtype /Highlight /Rect [0 0 9 9] >>",
            "<< /Subtype /Line /L [1 2 3] >>",
            "<< /Subtype /Line >>",
            "<< /Subtype /Ink /InkList [] >>",
            "<< /Subtype /Polygon /Vertices [1 2 3] >>",
            "<< /Rect [0 0 9 9] >>",
        ] {
            assert_eq!(placed(annotation), None, "{annotation}");
        }
    }

    /// 12.5.6.2: a carriage return between paragraphs, whichever a caller writes.
    #[test]
    fn paragraphs_end_in_a_carriage_return() {
        assert_eq!(paragraphs("a\nb\r\nc\rd\n\ne"), "a\rb\rc\rd\r\re");
        assert_eq!(contents("a\nb", (1, 7)).bytes, b"a\rb");
    }
}
