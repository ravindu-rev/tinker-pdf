//! Squares and circles (12.5.6.8).

use crate::doc::CosDocument;
use crate::object::Dict;
use crate::pages::Rect;

use super::entries::{border_width, color_of, dash_of, drawn_rect};
use super::paint::{dash, inset, op, Paint, QUARTER};

/// A square or a circle's border and interior, read: what paints it, the box
/// its path runs along — `/Rect` less `/RD`, and half the border's width in,
/// since a stroke is centred on its path — and its dash. `None` when there is
/// nothing to paint or an entry is malformed.
fn painted(
    doc: &CosDocument,
    annotation: &Dict,
    rect: Rect,
    out: &mut Vec<u8>,
) -> Option<(Paint, Rect)> {
    let paint = Paint {
        width: border_width(doc, annotation).ok()?,
        stroke: color_of(doc, annotation, b"C").ok()?,
        fill: color_of(doc, annotation, b"IC").ok()?,
    };
    if paint.stroke.is_none() && paint.fill.is_none() {
        return None;
    }
    let along = inset(drawn_rect(doc, annotation, rect).ok()?, paint.width / 2.0);
    let pattern = dash_of(doc, annotation).ok()?;
    if let Some(fill) = paint.fill {
        op(out, &fill, b"rg");
    }
    if let Some(stroke) = paint.stroke {
        op(out, &stroke, b"RG");
        op(out, &[paint.width], b"w");
        if let Some(pattern) = &pattern {
            dash(out, pattern, 0.0);
        }
    }
    Some((paint, along))
}

/// Paints the path a square or a circle has drawn.
fn paint_shape(paint: &Paint, out: &mut Vec<u8>) {
    out.extend_from_slice(paint.closed().unwrap_or(b"S\n"));
}

/// A square annotation (12.5.6.8): `/Rect` less `/RD`, bordered in `/C` and
/// filled with `/IC`.
pub(super) fn square(
    doc: &CosDocument,
    annotation: &Dict,
    rect: Rect,
    out: &mut Vec<u8>,
) -> Option<()> {
    let (paint, along) = painted(doc, annotation, rect, out)?;
    op(
        out,
        &[along.x0, along.y0, along.x1 - along.x0, along.y1 - along.y0],
        b"re",
    );
    paint_shape(&paint, out);
    Some(())
}

/// A circle annotation (12.5.6.8): the ellipse inscribed in what a square's
/// border runs along.
pub(super) fn ellipse(
    doc: &CosDocument,
    annotation: &Dict,
    rect: Rect,
    out: &mut Vec<u8>,
) -> Option<()> {
    let (paint, along) = painted(doc, annotation, rect, out)?;
    let (cx, cy) = ((along.x0 + along.x1) / 2.0, (along.y0 + along.y1) / 2.0);
    let (rx, ry) = ((along.x1 - along.x0) / 2.0, (along.y1 - along.y0) / 2.0);
    let (ox, oy) = (rx * QUARTER, ry * QUARTER);
    op(out, &[cx - rx, cy], b"m");
    op(
        out,
        &[cx - rx, cy + oy, cx - ox, cy + ry, cx, cy + ry],
        b"c",
    );
    op(
        out,
        &[cx + ox, cy + ry, cx + rx, cy + oy, cx + rx, cy],
        b"c",
    );
    op(
        out,
        &[cx + rx, cy - oy, cx + ox, cy - ry, cx, cy - ry],
        b"c",
    );
    op(
        out,
        &[cx - ox, cy - ry, cx - rx, cy - oy, cx - rx, cy],
        b"c",
    );
    out.extend_from_slice(b"h\n");
    paint_shape(&paint, out);
    Some(())
}
