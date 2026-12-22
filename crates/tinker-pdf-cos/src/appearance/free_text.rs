//! A free text annotation (12.5.6.6): its box, its text and its callout.

use crate::object::Dict;
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::border::Border;
use super::cloud::Cloud;
use super::entries::{color_of, drawn_rect, name_of, numbers_of, points_of, Entry, Malformed};
use super::line::{ending, leaving, Ending};
use super::paint::{boxed, op, set_up, Paint, Point};
use super::text::{default_appearance, has_words, size_for, Quadding, Setting};
use super::typeface::{Line, Typeface};
use super::Look;

/// A free text annotation (12.5.6.6): its box — `/Rect` less `/RD` —
/// filled with `/C`, bordered as `/BS` or `/Border` says, in a cloud where
/// `/BE` does, `/Contents`
/// written inside it in the `/DA` font, size and colour, aligned by `/Q`,
/// and, for `/IT /FreeTextCallout`, the `/CL` callout line with its `/LE`
/// ending at the point it calls out.
///
/// ISO 32000-1 names no colour for the border; it and the callout are
/// stroked in the text's colour, `/C` being 12.5.2's "background of the
/// annotation's icon" — which a free text annotation's box is — and an
/// absent `/C` leaves the box unfilled. The text is laid out as a multiline
/// field's is: two units in from the border, inside its band and clear of its
/// rounded corners where it has them, the first baseline 0.85 of a
/// line below the top, lines 1.15 apart, clipped to the box; a `/DA` size of
/// zero takes the largest whole size up to twelve at which every line fits.
///
/// It is in the font its `/DA` names, and what that does not draw is in the next
/// font that does ([`Typeface`]); in a font that writes columns, it is set in
/// columns from the right.
///
/// `None` — no appearance at all — when the `/DA` does not lex or names no font,
/// and when `/Contents` has something no font at hand draws, since a box showing
/// other glyphs, or question marks, is a wrong appearance and this module would
/// rather draw none.
pub(super) fn free_text(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    look: &mut Look,
) -> Option<()> {
    let da = doc.resolve_key(annotation, doc.intern(b"DA"));
    let da = default_appearance(&da.as_string()?.bytes)?;
    let contents = match doc
        .resolve_key(annotation, doc.intern(b"Contents"))
        .as_string()
    {
        Some(string) => crate::decode_text_string(&string.bytes),
        None => String::new(),
    };
    let face = Typeface::of(doc, Some(&da.font), annotation).in_columns(&contents);
    let text = face.text(&contents)?;

    // Every entry is read before anything is drawn, and one that is
    // malformed declines the whole appearance (`Malformed`).
    let around = drawn_rect(doc, annotation, rect).ok()?;
    let quadding = Quadding::of(doc, annotation).ok()?;
    let callout = callout_of(doc, annotation).ok()?;
    let border = Border::of(doc, annotation).ok()?;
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
        if let Some((points, kind)) = &callout {
            let ending_paint = Paint {
                fill: interior,
                ..paint
            };
            draw_callout(points, *kind, &ending_paint, dashed, out);
        }
    }

    let inner = border.inside(around, 2.0);
    let (width, height) = (inner.x1 - inner.x0, inner.y1 - inner.y0);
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
        out.extend_from_slice(b"q\n");
        boxed(out, inner);
        out.extend_from_slice(b"W n\n");
        setting.write(out, inner, |each| lines(setting.size, each));
        out.extend_from_slice(b"Q\n");
    }
    face.finish(look)
}

/// A free text callout (12.5.6.6 Table 174 `/CL`): two or three points from
/// the point called out to the box, and `/LE`'s ending at the first. Table
/// 174 makes `/CL` meaningful only under `/IT /FreeTextCallout`, and it is
/// read only then; `Ok(None)` when the intent is another or `/CL` is absent.
///
/// [`Malformed`]: an `/IT` that is not a name, a `/CL` that is not four or
/// six finite numbers, and an `/LE` that is not a name Table 176 lists.
pub(super) fn callout_of(doc: &dyn Resolve, annotation: &Dict) -> Entry<(Vec<Point>, Ending)> {
    if name_of(doc, annotation, b"IT")?.as_deref() != Some(b"FreeTextCallout".as_slice()) {
        return Ok(None);
    }
    let Some(numbers) = numbers_of(doc, annotation, b"CL")? else {
        return Ok(None);
    };
    if !matches!(numbers.len(), 4 | 6) {
        return Err(Malformed);
    }
    let kind = match name_of(doc, annotation, b"LE")? {
        None => Ending::None,
        Some(name) => Ending::from_name(&name).ok_or(Malformed)?,
    };
    Ok(Some((points_of(&numbers)?, kind)))
}

/// Strokes a callout's points as the border is stroked, and draws its
/// ending, filled with `paint`'s fill, at the first. A callout whose points
/// all coincide has no direction to draw in, and draws nothing.
pub(super) fn draw_callout(
    points: &[Point],
    kind: Ending,
    paint: &Paint,
    dashed: bool,
    out: &mut Vec<u8>,
) {
    let (Some(&first), Some(start)) = (
        points.first(),
        points
            .first()
            .and_then(|p| leaving(*p, points.iter().copied())),
    ) else {
        return;
    };
    op(out, &[first.0, first.1], b"m");
    for (x, y) in points.iter().skip(1) {
        op(out, &[*x, *y], b"l");
    }
    out.extend_from_slice(b"S\n");
    if dashed {
        out.extend_from_slice(b"[] 0 d\n");
    }
    if let Some(fill) = paint.fill.filter(|_| kind.is_closed()) {
        op(out, &fill, b"rg");
    }
    ending(out, kind, first, (-start.0, -start.1), start, paint);
}
