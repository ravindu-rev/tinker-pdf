//! The look a button's widget is given (12.7.4.2): its mark. A text field's is `crate::fill`'s,
//! and a visible signature's `super::seal`'s.

use crate::doc::CosDocument;
use crate::name::Name;
use crate::object::{Dict, Object};
use crate::pages::Rect;
use crate::write::StreamData;

use super::field::{operator, FieldBox, FILLING, STROKING};
use super::paint::{boxed, circle, inset, op};
use super::placed::IDENTITY;

/// Which mark a button's on appearance draws (12.7.4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ButtonStyle {
    /// A square box, ticked when on — a check box (12.7.4.2.3).
    Check,
    /// A round box, dotted when on — one button of a radio group
    /// (12.7.4.2.4).
    Radio,
}

/// The normal appearance of one state of a check box or radio button, in
/// `place`, its mark in `colour`.
///
/// A widget's appearance is mapped onto its `/Rect` by 12.5.5, so the box is
/// the widget's own size at the origin — the convention
/// [`crate::fill::text_appearance`] uses for a text field, and the one every
/// producer writes for a widget. Both states draw the box, so an unticked one
/// still shows where it is; only the on state draws the mark. A box whose
/// widget says neither a ground nor a border is drawn in a black frame.
///
/// Drawn with paths rather than a ZapfDingbats glyph, which is the other
/// convention: a glyph needs a font in the form's `/DR` and a reader that can
/// draw it, and a path needs neither.
pub(crate) fn button(
    doc: &CosDocument,
    place: &FieldBox,
    style: ButtonStyle,
    colour: &[f64],
    on: bool,
) -> StreamData {
    let is_round = style == ButtonStyle::Radio;
    let mut content = Vec::new();
    let room = if place.is_unsaid() {
        frame(&mut content, place.whole(), is_round)
    } else {
        place.draw(&mut content, is_round);
        place.inside()
    };
    if on {
        let (w, h) = (room.x1 - room.x0, room.y1 - room.y0);
        let side = w.min(h);
        // The frame is stroked in black before it.
        let is_set = place.is_unsaid() && *colour == [0.0];
        match style {
            ButtonStyle::Check => {
                // A tick: down to a foot a third of the way along, then up to
                // the top right.
                if !is_set {
                    op(&mut content, colour, operator(colour, STROKING));
                }
                op(&mut content, &[(side * 0.12).max(0.5)], b"w");
                content.extend_from_slice(b"1 J\n1 j\n");
                let at = |x: f64, y: f64| [room.x0 + w * x, room.y0 + h * y];
                op(&mut content, &at(0.22, 0.52), b"m");
                op(&mut content, &at(0.42, 0.26), b"l");
                op(&mut content, &at(0.78, 0.76), b"l");
                content.extend_from_slice(b"S\n");
            }
            ButtonStyle::Radio => {
                op(&mut content, colour, operator(colour, FILLING));
                let (cx, cy) = ((room.x0 + room.x1) / 2.0, (room.y0 + room.y1) / 2.0);
                circle(&mut content, cx, cy, side / 4.0);
                content.extend_from_slice(b"f\n");
            }
        }
    }

    let (w, h) = place.size();
    let mut dict = Dict::new();
    dict.insert(Name::TYPE, Object::Name(doc.intern(b"XObject")));
    dict.insert(doc.intern(b"Subtype"), Object::Name(doc.intern(b"Form")));
    dict.insert(
        doc.intern(b"BBox"),
        Object::Array([0.0, 0.0, w, h].map(Object::Real).to_vec()),
    );
    if place.matrix() != IDENTITY {
        let matrix = place.matrix().map(Object::Real);
        dict.insert(doc.intern(b"Matrix"), Object::Array(matrix.to_vec()));
    }
    dict.insert(Name::RESOURCES, Object::Dict(Dict::new()));
    StreamData {
        dict,
        data: content,
    }
}

/// Draws the frame of a button's box that has no look of its own, and returns the room a
/// mark has: the box, or the square round a round one's line.
fn frame(content: &mut Vec<u8>, whole: Rect, is_round: bool) -> Rect {
    let (w, h) = (whole.x1 - whole.x0, whole.y1 - whole.y0);
    let side = w.min(h);
    let border = (side * 0.06).clamp(0.5, 1.5);
    op(content, &[0.0], b"G");
    op(content, &[border], b"w");
    if is_round {
        let (cx, cy) = (w / 2.0, h / 2.0);
        let r = (side / 2.0 - border / 2.0).max(0.0);
        circle(content, cx, cy, r);
        content.extend_from_slice(b"S\n");
        return Rect {
            x0: cx - r,
            y0: cy - r,
            x1: cx + r,
            y1: cy + r,
        };
    }
    boxed(content, inset(whole, border / 2.0));
    content.extend_from_slice(b"S\n");
    whole
}

#[cfg(test)]
mod tests {
    use super::super::tests::{helvetica_form, parsed};
    use super::*;

    /// A button whose widget says nothing of its box has a frame, so that it is seen while it
    /// is off; one whose border is said to have no width has none, and its mark all of the box.
    #[test]
    fn a_button_is_framed_where_its_widget_does_not_say_how_it_is_bordered() {
        let doc = helvetica_form();
        let drawn = |entries: &str, style: ButtonStyle, on: bool| {
            let widget = parsed(&doc, &format!("<< {entries} >>"));
            let rect = Rect {
                x0: 10.0,
                y0: 10.0,
                x1: 30.0,
                y1: 30.0,
            };
            let place = FieldBox::of(&doc, &widget, rect);
            let drawn = button(&doc, &place, style, &[0.0], on);
            String::from_utf8(drawn.data).expect("operators")
        };
        let bare = "/MK << /BC [0] >> /BS << /W 0 >>";
        for style in [ButtonStyle::Check, ButtonStyle::Radio] {
            assert!(drawn("/MK << /R 90 >>", style, false).starts_with("0 G\n1.2 w\n"));
            assert_eq!(drawn(bare, style, false), "");
            assert!(!drawn(bare, style, true).is_empty());
        }
        assert_eq!(
            drawn(bare, ButtonStyle::Check, true),
            "0 G\n2.4 w\n1 J\n1 j\n4.4 10.4 m\n8.4 5.2 l\n15.6 15.2 l\nS\n"
        );
    }
}
