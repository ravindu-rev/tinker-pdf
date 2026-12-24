//! A free text annotation (12.5.6.6): its box, its text and its callout.

use crate::object::Dict;
use crate::pages::Rect;
use crate::resolve::Resolve;
use crate::warn::WarningKind;

use super::border::Border;
use super::cloud::Cloud;
use super::entries::{
    border_width, color_of, drawn_rect, name_of, numbers_of, points_of, Entry, Malformed,
};
use super::extent::{painted, Extent};
use super::line::{ending, Ending};
use super::paint::{boxed, op, set_up, Paint};
use super::rich::{RichText, RichTextFault};
use super::text::{default_appearance, has_words, size_for, DefaultAppearance, Quadding, Setting};
use super::track::Track;
use super::typeface::{Line, Typeface};
use super::Look;

/// A free text annotation (12.5.6.6): its box — `/Rect` less `/RD` —
/// filled with `/C`, bordered as `/BS` or `/Border` says, in a cloud where
/// `/BE` does, its text inside it, and, for `/IT /FreeTextCallout`, the `/CL`
/// callout line with its `/LE` ending at the point it calls out.
///
/// The text is `/RC` as its styles and `/DS` have it (12.7.3.4), over what `/DA` and
/// `/Q` say, where the view has somebody to set rich text ([`RichText`]). Where it has
/// not, where there is no `/RC`, and where that is one that cannot be set, it is
/// `/Contents` in the `/DA` font, size and colour, aligned by `/Q`.
///
/// Under `/IT /FreeTextTypeWriter` it is its text and no more: a border only where
/// `/BS` or `/Border` states one, and no callout.
///
/// ISO 32000-1 names no colour for the border; it and the callout are
/// stroked in the text's colour, `/C` being 12.5.2's "background of the
/// annotation's icon" — which a free text annotation's box is — and an
/// absent `/C` leaves the box unfilled. `/Contents` is laid out as a multiline
/// field's is: two units in from the border, inside its band and clear of its
/// rounded corners where it has them, the first baseline 0.85 of a
/// line below the top, lines 1.15 apart, clipped to the box; a `/DA` size of
/// zero takes the largest whole size up to twelve at which every line fits.
///
/// It is in the font its `/DA` names, and what that does not draw is in the next
/// font that does ([`Typeface`]); in a font that writes columns, it is set in
/// columns from the right.
///
/// `None` — no appearance at all — when the `/DA` does not lex or names no font, or is
/// not there for a text that is not rich; and when `/Contents` is to be shown and has
/// something no font at hand draws, since a box showing other glyphs, or question
/// marks, is a wrong appearance and this module would rather draw none.
pub(super) fn free_text(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    look: &mut Look,
) -> Option<()> {
    let contents = match doc
        .resolve_key(annotation, doc.intern(b"Contents"))
        .as_string()
    {
        Some(string) => crate::decode_text_string(&string.bytes),
        None => String::new(),
    };
    let da = doc.resolve_key(annotation, doc.intern(b"DA"));
    // Only a `/DA` says what plain text is set in.
    let has_plain = !da.is_null();
    let rich = RichText::of(doc, annotation, b"RC");
    let rich = rich.filter(|rich| !(has_plain && rich.is_plain(&contents)));
    let da = if has_plain || rich.is_none() {
        default_appearance(&da.as_string()?.bytes)?
    } else {
        DefaultAppearance::unsaid()
    };
    let face = Typeface::of(doc, Some(&da.font), annotation).in_columns(&contents);

    // Every entry is read before anything is drawn, and one that is
    // malformed declines the whole appearance (`Malformed`).
    let around = drawn_rect(doc, annotation, rect).ok()?;
    let quadding = Quadding::of(doc, annotation).ok()?;
    let intent = Intent::of(doc, annotation).ok()?;
    let callout = match intent {
        Intent::Callout => callout_of(doc, annotation).ok()?,
        Intent::Box | Intent::Typewriter => None,
    };
    let border = match intent {
        Intent::Typewriter => Border::stated(doc, annotation),
        Intent::Box | Intent::Callout => Border::of(doc, annotation),
    }
    .ok()?;
    let paint = Paint {
        stroke: Some(da.color),
        fill: color_of(doc, annotation, b"C").ok()?,
        width: border.width,
    };
    let interior = color_of(doc, annotation, b"IC").ok()?;
    let out = &mut look.out;
    let bordered = Paint {
        fill: None,
        ..paint
    };
    // The box the text goes in: a cloud's is where its scallops are centred.
    let (border, around, dashed) = match Cloud::of(doc, annotation, rect, paint.width).ok()? {
        Some(cloud) => {
            let dashed = set_up(doc, annotation, &paint, out)?;
            let mut path = Vec::new();
            let around = cloud.boxed(&mut path, around);
            if let Some(operator) = paint.closed() {
                out.extend_from_slice(&path);
                out.extend_from_slice(operator);
            }
            (border.of_a_cloud(), around, dashed)
        }
        None => {
            if let Some(fill) = paint.fill {
                op(out, &fill, b"rg");
                border.ground(out, around);
                out.extend_from_slice(b"f\n");
            }
            let dashed = set_up(doc, annotation, &bordered, out)?;
            border.draw(out, around, paint.fill);
            (border, around, dashed)
        }
    };
    if paint.strokes() {
        if let Some((track, kind)) = &callout {
            let ending_paint = Paint {
                fill: interior,
                ..paint
            };
            draw_callout(track, *kind, &ending_paint, dashed, out);
        }
    }

    let inner = border.inside(around, 2.0);
    let (width, height) = (inner.x1 - inner.x0, inner.y1 - inner.y0);
    if let Some(rich) = rich.filter(|_| width > 0.0 && height > 0.0) {
        match rich.draw(&face, &da, quadding, inner, look) {
            Ok(()) => return Some(()),
            // As much text as there is beside it.
            Err(RichTextFault::Empty) if !has_words(&contents) => {}
            Err(fault) => {
                let fault = WarningKind::RichText(fault);
                doc.document().warn_once(None, fault);
            }
        }
        if !has_plain {
            return None;
        }
    }
    let text = face.text(&contents)?;
    // With nothing to show, or with no room inside the border, nothing is laid
    // out at all.
    if has_words(&contents) && width > 0.0 && height > 0.0 {
        // A line's room, and how much there is for all of them.
        let (room, across) = if face.columns() {
            (height, width)
        } else {
            (width, height)
        };
        let lines = |size: f64, each: &mut dyn FnMut(&Line<'_>) -> bool| {
            face.wrap(&text, size, room, each);
        };
        let setting = Setting {
            face: &face,
            size: size_for(da.size, across, lines),
            color: da.color,
            quadding,
        };
        let out = &mut look.out;
        out.extend_from_slice(b"q\n");
        boxed(out, inner);
        out.extend_from_slice(b"W n\n");
        setting.write(out, inner, |each| lines(setting.size, each));
        out.extend_from_slice(b"Q\n");
    }
    face.finish(look)
}

/// What a free text annotation is for, its `/IT` (Table 174).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Intent {
    /// `FreeText`, a text box, which is what one with no intent is and one whose
    /// intent the table does not list.
    Box,
    /// `FreeTextCallout`: a text box and a line from it to what it is about.
    Callout,
    /// `FreeTextTypeWriter`: "a click-to-type or typewriter object and no callout
    /// line is drawn". Files spell it `FreeTextTypewriter` too.
    Typewriter,
}

impl Intent {
    /// [`Malformed`]: an `/IT` that is not a name.
    fn of(doc: &dyn Resolve, annotation: &Dict) -> Result<Self, Malformed> {
        Ok(match name_of(doc, annotation, b"IT")?.as_deref() {
            Some(b"FreeTextCallout") => Self::Callout,
            Some(b"FreeTextTypeWriter" | b"FreeTextTypewriter") => Self::Typewriter,
            _ => Self::Box,
        })
    }
}

/// A free text callout (12.5.6.6 Table 174 `/CL`): two or three points from
/// the point called out to the box, and `/LE`'s ending at the first; `Ok(None)`
/// when `/CL` is absent. Table 174 makes the two meaningful only under `/IT
/// /FreeTextCallout`, and they are read only then.
///
/// [`Malformed`]: a `/CL` that is not four or six finite numbers, and an `/LE`
/// that is not a name Table 176 lists.
fn callout_of(doc: &dyn Resolve, annotation: &Dict) -> Entry<(Track, Ending)> {
    let Some(numbers) = numbers_of(doc, annotation, b"CL", 6)? else {
        return Ok(None);
    };
    if !matches!(numbers.len(), 4 | 6) {
        return Err(Malformed);
    }
    let kind = match name_of(doc, annotation, b"LE")? {
        None => Ending::None,
        Some(name) => Ending::from_name(&name).ok_or(Malformed)?,
    };
    Ok(Track::through(&points_of(&numbers)?).map(|track| (track, kind)))
}

/// Strokes a callout as the border is stroked, and draws its ending, filled with
/// `paint`'s fill, at its first point. A callout whose points all coincide has no
/// direction to draw in, and draws nothing.
fn draw_callout(track: &Track, kind: Ending, paint: &Paint, dashed: bool, out: &mut Vec<u8>) {
    let Some(start) = track.leaves() else {
        return;
    };
    track.write(out);
    out.extend_from_slice(b"S\n");
    if dashed {
        out.extend_from_slice(b"[] 0 d\n");
    }
    if let Some(fill) = paint.fill.filter(|_| kind.is_closed()) {
        op(out, &fill, b"rg");
    }
    ending(out, kind, track.start(), (-start.0, -start.1), start, paint);
}

/// How far a free text's callout goes: its line and its ending, without the box.
///
/// `None` for a text box and a typewriter's text, which have none, for one with
/// nothing to stroke it with, and for an entry that is malformed.
pub(super) fn callout_extent(doc: &dyn Resolve, annotation: &Dict) -> Option<Extent> {
    if Intent::of(doc, annotation).ok()? != Intent::Callout {
        return None;
    }
    let (track, kind) = callout_of(doc, annotation).ok()??;
    let paint = Paint {
        stroke: Some([0.0; 3]),
        fill: color_of(doc, annotation, b"IC").ok()?,
        width: border_width(doc, annotation).ok()?,
    };
    if !paint.strokes() {
        return None;
    }
    let mut out = Vec::new();
    op(&mut out, &[paint.width], b"w");
    draw_callout(&track, kind, &paint, false, &mut out);
    Some(painted(&out))
}
