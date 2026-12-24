//! The looks a field's widget is given (12.7): a button's mark and a visible
//! signature's seal. A text field's is `crate::fill`'s.

use crate::doc::CosDocument;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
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

/// A visible signature's normal appearance (12.7.4.5, 12.5.5), in a `width`
/// by `height` box at the origin.
///
/// `lines` of text in Helvetica, sized so the widest fits across and all of
/// them fit down, at most twelve points; and an image in the left two-fifths
/// of the box when there is one — the whole box when there is no text —
/// scaled to fit with its aspect ratio kept and centred in its part.
/// `image` is the image XObject's reference and its pixel size.
///
/// The font is Helvetica in `WinAnsiEncoding`, carried directly in the
/// appearance's own `/Resources` rather than in a form's `/DR`, because a
/// signature field's appearance is not regenerated from a `/DA` by anybody.
/// A character above the single-byte range is drawn as `?` and pushed onto
/// `unwritable`, for the caller to name against the widget (ruling 10) —
/// the same rule and the same writer a filled field's value goes through.
pub(crate) fn signature(
    doc: &CosDocument,
    width: f64,
    height: f64,
    lines: &[String],
    image: Option<(ObjRef, u32, u32)>,
    unwritable: &mut Vec<char>,
) -> StreamData {
    let (w, h) = (width.max(0.0), height.max(0.0));
    let pad = (w.min(h) * 0.05).clamp(1.0, 4.0);
    let mut content = Vec::new();

    // The image's part of the box, and where the text starts.
    let image_part = match (image, lines.is_empty()) {
        (Some(_), true) => w,
        (Some(_), false) => w * 0.4,
        (None, _) => 0.0,
    };
    if let Some((_, iw, ih)) = image {
        let (box_w, box_h) = ((image_part - 2.0 * pad).max(0.0), (h - 2.0 * pad).max(0.0));
        let (iw, ih) = (f64::from(iw.max(1)), f64::from(ih.max(1)));
        let scale = (box_w / iw).min(box_h / ih);
        let (dw, dh) = (iw * scale, ih * scale);
        let (x, y) = (pad + (box_w - dw) / 2.0, pad + (box_h - dh) / 2.0);
        content.extend_from_slice(b"q\n");
        op(&mut content, &[dw, 0.0, 0.0, dh, x, y], b"cm");
        content.extend_from_slice(b"/Img0 Do\nQ\n");
    }

    let mut font = Dict::new();
    font.insert(Name::TYPE, Object::Name(doc.intern(b"Font")));
    font.insert(doc.intern(b"Subtype"), Object::Name(doc.intern(b"Type1")));
    font.insert(
        doc.intern(b"BaseFont"),
        Object::Name(doc.intern(b"Helvetica")),
    );
    font.insert(
        doc.intern(b"Encoding"),
        Object::Name(doc.intern(b"WinAnsiEncoding")),
    );

    if !lines.is_empty() {
        let metrics = crate::font::read(doc, &font);
        // Thousandths of an em, as the writer will encode each line: a code
        // above the single-byte range is drawn as `?`.
        let advance = |line: &str| -> f64 {
            line.chars()
                .map(|c| {
                    let code = if u32::from(c) < 256 {
                        u32::from(c)
                    } else {
                        u32::from(b'?')
                    };
                    metrics.width_of(code).0
                })
                .sum()
        };
        let text_x = image_part + pad;
        let text_w = (w - text_x - pad).max(0.0);
        let text_h = (h - 2.0 * pad).max(0.0);
        let widest = lines.iter().map(|l| advance(l)).fold(0.0f64, f64::max) / 1000.0;
        let by_height = text_h / (lines.len() as f64 * 1.2);
        let by_width = if widest > 0.0 {
            text_w / widest
        } else {
            by_height
        };
        let size = by_height.min(by_width).clamp(1.0, 12.0);
        let leading = size * 1.2;
        // Clipped to the text's part, so a box too small for a line cuts it
        // off rather than drawing it over the image.
        content.extend_from_slice(b"q\n");
        op(&mut content, &[text_x, pad, text_w, text_h], b"re");
        content.extend_from_slice(b"W n\nBT\n/Helv ");
        op(&mut content, &[size], b"Tf");
        content.extend_from_slice(b"0 g\n");
        for (index, line) in lines.iter().enumerate() {
            let y = h - pad - size * 0.9 - index as f64 * leading;
            op(&mut content, &[1.0, 0.0, 0.0, 1.0, text_x, y], b"Tm");
            content.push(b'(');
            crate::fill::escape(&mut content, line, unwritable);
            content.extend_from_slice(b") Tj\n");
        }
        content.extend_from_slice(b"ET\nQ\n");
    }

    let mut resources = Dict::new();
    let mut fonts = Dict::new();
    fonts.insert(doc.intern(b"Helv"), Object::Dict(font));
    resources.insert(doc.intern(b"Font"), Object::Dict(fonts));
    if let Some((image, _, _)) = image {
        let mut xobjects = Dict::new();
        xobjects.insert(doc.intern(b"Img0"), Object::Ref(image));
        resources.insert(doc.intern(b"XObject"), Object::Dict(xobjects));
    }

    let mut dict = Dict::new();
    dict.insert(Name::TYPE, Object::Name(doc.intern(b"XObject")));
    dict.insert(doc.intern(b"Subtype"), Object::Name(doc.intern(b"Form")));
    dict.insert(
        doc.intern(b"BBox"),
        Object::Array(vec![
            Object::Int(0),
            Object::Int(0),
            Object::Real(w),
            Object::Real(h),
        ]),
    );
    dict.insert(Name::RESOURCES, Object::Dict(resources));
    StreamData {
        dict,
        data: content,
    }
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
