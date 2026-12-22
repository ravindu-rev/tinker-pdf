//! Building annotation dictionaries (12.5.6): four of the common types from what
//! they say, and for one of any type the `/Rect` its own points need and its
//! `/Contents` as the standard has them.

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
/// a unit of room on each side, its corners at whole hundredths of a unit.
///
/// A free text annotation is placed by its `/Rect`, which holds its callout too:
/// where the callout goes outside it, `/Rect` is widened to hold it and `/RD` with
/// it, so that the box of the text stays where it was.
///
/// False, with `annotation` as it was, for one that its `/Rect` alone places, and
/// where the entry that places it is absent or malformed.
pub fn place(doc: &dyn Resolve, annotation: &mut Dict) -> bool {
    let Some(extent) = crate::appearance::extent(doc, annotation) else {
        return false;
    };
    // Out to the next hundredth, but for what the drawing's four decimals round to.
    let down = |v: f64| ((v - ROOM) * 100.0 + 0.01).floor() / 100.0;
    let up = |v: f64| ((v + ROOM) * 100.0 - 0.01).ceil() / 100.0;
    let held = Rect {
        x0: down(extent.x0),
        y0: down(extent.y0),
        x1: up(extent.x1),
        y1: up(extent.y1),
    };
    let (key, differences) = (doc.intern(b"Rect"), doc.intern(b"RD"));
    if annotation.get_name(doc.intern(b"Subtype")) != Some(doc.intern(b"FreeText")) {
        annotation.insert(key, corners(held));
        return true;
    }

    let numbers = |dict: &Dict, key: Name| -> Option<Vec<f64>> {
        let value = doc.resolve_key(dict, key);
        let items = value.as_array()?.iter();
        items.map(|item| doc.resolve(item).as_number()).collect()
    };
    let Some(rect) = doc
        .resolve_key(annotation, key)
        .as_array()
        .and_then(Rect::from_array)
    else {
        return false;
    };
    let inside = if doc.resolve_key(annotation, differences).is_null() {
        vec![0.0; 4]
    } else {
        numbers(annotation, differences).unwrap_or_default()
    };
    let &[left, top, right, bottom] = inside.as_slice() else {
        return false;
    };
    let wide = Rect {
        x0: rect.x0.min(held.x0),
        y0: rect.y0.min(held.y0),
        x1: rect.x1.max(held.x1),
        y1: rect.y1.max(held.y1),
    };
    if [wide.x0, wide.y0, wide.x1, wide.y1] != [rect.x0, rect.y0, rect.x1, rect.y1] {
        let moved = [
            left + (rect.x0 - wide.x0),
            top + (wide.y1 - rect.y1),
            right + (wide.x1 - rect.x1),
            bottom + (rect.y0 - wide.y0),
        ];
        annotation.insert(key, corners(wide));
        annotation.insert(
            differences,
            Object::Array(
                moved
                    .into_iter()
                    .map(|v| Object::Real(written_real(v)))
                    .collect(),
            ),
        );
    }
    true
}

/// `rect` as an array of its corners (7.9.5).
fn corners(rect: Rect) -> Object {
    Object::Array(
        [rect.x0, rect.y0, rect.x1, rect.y1]
            .into_iter()
            .map(Object::Real)
            .collect(),
    )
}

/// A text-highlight annotation over the given quads.
///
/// Each quad's corners are in the order files hold them: the upper left, the upper
/// right, the lower left and the lower right of the text. 12.5.6.10 says they go
/// round the quadrilateral counter-clockwise from the lower left instead, and the
/// appearance is drawn right from either; most readers expect the first.
#[must_use]
pub fn highlight(doc: &CosDocument, quads: &[[f64; 8]], color: Color) -> Dict {
    let bounds = quads.iter().fold(
        Rect {
            x0: f64::INFINITY,
            y0: f64::INFINITY,
            x1: f64::NEG_INFINITY,
            y1: f64::NEG_INFINITY,
        },
        |acc, q| Rect {
            x0: acc.x0.min(q[0]).min(q[4]),
            y0: acc.y0.min(q[5]).min(q[7]),
            x1: acc.x1.max(q[2]).max(q[6]),
            y1: acc.y1.max(q[1]).max(q[3]),
        },
    );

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

    /// `/Rect` as [`place`] writes it for `annotation`, and its `/RD`.
    fn placed(annotation: &str) -> Option<(Vec<f64>, Option<Vec<f64>>)> {
        let doc = form_doc("", &[]);
        let mut dict = parsed(&doc, annotation);
        if !place(&doc, &mut dict) {
            assert_eq!(dict, parsed(&doc, annotation), "nothing is changed");
            return None;
        }
        let numbers = |key: &[u8]| -> Option<Vec<f64>> {
            let items = dict.get_array(doc.intern(key))?;
            items.iter().map(Object::as_number).collect()
        };
        Some((numbers(b"Rect").expect("a rectangle"), numbers(b"RD")))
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
