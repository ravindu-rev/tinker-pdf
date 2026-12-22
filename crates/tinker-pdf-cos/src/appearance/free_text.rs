//! A free text annotation (12.5.6.6): its box, its text and its callout.

use crate::object::{Dict, Object};
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::entries::{
    border_width, color_of, drawn_rect, name_of, numbers_of, points_of, Entry, Malformed,
};
use super::line::{ending, leaving, Ending};
use super::paint::{inset, op, set_up, Paint, Point};
use super::text::{codes_of, default_appearance, form_font, is_line_break, shown_string, wrap};

/// A free text annotation (12.5.6.6): its box — `/Rect` less `/RD` —
/// filled with `/C`, bordered at the `/BS` width and dash, `/Contents`
/// written inside it in the `/DA` font, size and colour, aligned by `/Q`,
/// and, for `/IT /FreeTextCallout`, the `/CL` callout line with its `/LE`
/// ending at the point it calls out.
///
/// ISO 32000-1 names no colour for the border; it and the callout are
/// stroked in the text's colour, `/C` being 12.5.2's "background of the
/// annotation's icon" — which a free text annotation's box is — and an
/// absent `/C` leaves the box unfilled. The text is laid out as a multiline
/// field's is: two units in from the border, the first baseline 0.85 of a
/// line below the top, lines 1.15 apart, clipped to the box; a `/DA` size of
/// zero takes the largest whole size up to twelve at which every line fits.
///
/// Each character is written as the byte the font's own encoding draws it
/// with (9.6.6), and measured by that byte's width.
///
/// Returns the font resource the text needs, under its `/DA` name. `None`
/// — no appearance at all — when the `/DA` names no font the form's `/DR`
/// holds as a simple font, or `/Contents` has a character that font's
/// encoding gives no byte — a symbolic font gives none — since a box showing
/// other glyphs, or question marks, is a wrong appearance and this module
/// would rather draw none.
pub(super) fn free_text(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    out: &mut Vec<u8>,
) -> Option<(Vec<u8>, Object)> {
    let da = doc.resolve_key(annotation, doc.intern(b"DA"));
    let da = default_appearance(&da.as_string()?.bytes)?;
    let (resource, font) = form_font(doc, &da.font)?;
    let contents = match doc
        .resolve_key(annotation, doc.intern(b"Contents"))
        .as_string()
    {
        Some(string) => crate::decode_text_string(&string.bytes),
        None => String::new(),
    };
    let codes = codes_of(&font);
    if contents
        .chars()
        .any(|c| !is_line_break(c) && !codes.contains_key(&c))
    {
        return None;
    }

    // Every entry is read before anything is drawn, and one that is
    // malformed declines the whole appearance (`Malformed`).
    let boxed = drawn_rect(doc, annotation, rect).ok()?;
    let quadding = match doc.resolve_key(annotation, doc.intern(b"Q")).as_ref() {
        Object::Null => 0,
        // 12.7.3.3: left, centred, right.
        Object::Int(q @ 0..=2) => *q,
        _ => return None,
    };
    let callout = callout_of(doc, annotation).ok()?;
    let paint = Paint {
        stroke: Some(da.color),
        fill: color_of(doc, annotation, b"C").ok()?,
        width: border_width(doc, annotation).ok()?,
    };
    let interior = color_of(doc, annotation, b"IC").ok()?;
    if let Some(fill) = paint.fill {
        op(out, &fill, b"rg");
        op(
            out,
            &[boxed.x0, boxed.y0, boxed.x1 - boxed.x0, boxed.y1 - boxed.y0],
            b"re",
        );
        out.extend_from_slice(b"f\n");
    }
    let dashed = set_up(
        doc,
        annotation,
        &Paint {
            fill: None,
            ..paint
        },
        out,
    )?;
    if paint.strokes() {
        let border = inset(boxed, paint.width / 2.0);
        op(
            out,
            &[
                border.x0,
                border.y0,
                border.x1 - border.x0,
                border.y1 - border.y0,
            ],
            b"re",
        );
        out.extend_from_slice(b"S\n");
        if let Some((points, kind)) = &callout {
            let ending_paint = Paint {
                fill: interior,
                ..paint
            };
            draw_callout(points, *kind, &ending_paint, dashed, out);
        }
    }

    let inner = inset(boxed, paint.width + 2.0);
    let (inner_w, inner_h) = (inner.x1 - inner.x0, inner.y1 - inner.y0);
    // A line is not empty exactly when it holds a character that is neither
    // a space nor a line break. With none, or with no room inside the
    // border, nothing is laid out at all.
    let has_text = contents.chars().any(|c| c != ' ' && !is_line_break(c));
    if !has_text || inner_w <= 0.0 || inner_h <= 0.0 {
        return Some((da.font, resource));
    }
    let width_at = |size: f64| {
        let (codes, font) = (&codes, &font);
        move |c: char| {
            codes.get(&c).map_or(0.0, |code| {
                font.width_of(u32::from(*code)).0 * size / 1000.0
            })
        }
    };
    // Lines fit when the last one's descender — a quarter of the size below
    // its baseline — is inside the box; the count stops at the first line
    // that is not.
    let fits = |size: f64| {
        let (mut count, mut fits) = (0usize, true);
        wrap(&contents, width_at(size), inner_w, |_| {
            count += 1;
            fits = size * (0.85 + 1.15 * (count as f64 - 1.0) + 0.25) <= inner_h;
            fits
        });
        fits
    };
    let size = if da.size > 0.0 {
        da.size
    } else {
        (4..=12u8)
            .rev()
            .map(f64::from)
            .find(|s| fits(*s))
            .unwrap_or(4.0)
    };

    out.extend_from_slice(b"q\n");
    op(out, &[inner.x0, inner.y0, inner_w, inner_h], b"re");
    out.extend_from_slice(b"W n\nBT\n");
    // Escaped as the resource key is (7.3.5), so the two still name one
    // font when the name holds a delimiter.
    crate::write::write_name(out, &da.font);
    out.push(b' ');
    op(out, &[size], b"Tf");
    op(out, &da.color, b"rg");
    // The leading is said once, and each line after the first moves by
    // it (`T*`) and by how far its start is from the last one's — so a
    // line costs its text and at most one more number, rather than the
    // whole matrix again.
    let leading = size * 1.15;
    op(out, &[leading], b"TL");
    let advance = width_at(size);
    let mut index = 0usize;
    let mut previous: Option<f64> = None;
    wrap(&contents, advance, inner_w, |line| {
        let y = inner.y1 - size * 0.85 - index as f64 * leading;
        // A line wholly below the box is clipped away, and so is every
        // one after it, so none of them is laid out; and an appearance
        // longer than any stream this crate decodes is not one its own
        // reader could draw (`MAX_DECODED_STREAM`).
        if y + size < inner.y0 || out.len() > crate::limits::MAX_DECODED_STREAM {
            return false;
        }
        let line_width: f64 = line.chars().map(&advance).sum();
        let x = match quadding {
            1 => inner.x0 + (inner_w - line_width) / 2.0,
            2 => inner.x1 - line_width,
            _ => inner.x0,
        };
        match previous {
            None => op(out, &[1.0, 0.0, 0.0, 1.0, x, y], b"Tm"),
            Some(last) if (x - last).abs() < 1e-9 => out.extend_from_slice(b"T*\n"),
            Some(last) => {
                op(out, &[x - last, 0.0], b"Td");
                out.extend_from_slice(b"T*\n");
            }
        }
        previous = Some(x);
        index += 1;
        shown_string(out, line, &codes);
        true
    });
    out.extend_from_slice(b"ET\nQ\n");
    Some((da.font, resource))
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
