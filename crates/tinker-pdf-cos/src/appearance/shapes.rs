//! Squares and circles (12.5.6.8).

use crate::object::Dict;
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::border::Border;
use super::cloud::Cloud;
use super::entries::{color_of, drawn_rect};
use super::paint::{boxed, dash, inset, op, Paint, QUARTER};

/// Which of the two a shape is.
#[derive(Clone, Copy)]
enum Kind {
    Square,
    Circle,
}

/// A square annotation (12.5.6.8): `/Rect` less `/RD`, bordered in `/C` as
/// `/BS` or `/Border` says, in a cloud where `/BE` does, and filled with `/IC`.
pub(super) fn square(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    out: &mut Vec<u8>,
) -> Option<()> {
    shape(doc, annotation, rect, Kind::Square, out)
}

/// A circle annotation (12.5.6.8): the ellipse inscribed in what a square's
/// border runs along.
pub(super) fn ellipse(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    out: &mut Vec<u8>,
) -> Option<()> {
    shape(doc, annotation, rect, Kind::Circle, out)
}

/// `None` when there is nothing to paint — no colour, and a border of no width
/// is none (Table 166) — or an entry is malformed.
fn shape(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    kind: Kind,
    out: &mut Vec<u8>,
) -> Option<()> {
    let border = Border::of(doc, annotation).ok()?;
    let paint = Paint {
        width: border.width,
        stroke: color_of(doc, annotation, b"C").ok()?,
        fill: color_of(doc, annotation, b"IC").ok()?,
    };
    let painter = paint.closed()?;
    let around = drawn_rect(doc, annotation, rect).ok()?;
    let cloud = Cloud::of(doc, annotation, rect, paint.width).ok()?;

    if let Some(fill) = paint.fill {
        op(out, &fill, b"rg");
    }
    if let Some(stroke) = paint.stroke {
        op(out, &stroke, b"RG");
        op(out, &[paint.width], b"w");
        if let Some(pattern) = &border.dash {
            dash(out, pattern, 0.0);
        }
    }

    if let Some(cloud) = cloud {
        match kind {
            Kind::Square => {
                cloud.boxed(out, around);
            }
            Kind::Circle => cloud.ellipse(out, around),
        }
        out.extend_from_slice(painter);
        return Some(());
    }
    if border.is_underline() && paint.strokes() {
        // There is no border round the shape for its fill to stop under.
        if paint.fill.is_some() {
            match kind {
                Kind::Square => boxed(out, around),
                Kind::Circle => inscribed(out, around),
            }
            out.extend_from_slice(b"f\n");
        }
        border.underline(out, around);
        return Some(());
    }
    match kind {
        Kind::Square => border.path(out, around),
        Kind::Circle => inscribed(out, inset(around, paint.width / 2.0)),
    }
    out.extend_from_slice(painter);
    if paint.strokes() {
        match kind {
            Kind::Square => border.emboss(out, around, paint.fill),
            Kind::Circle => border.emboss_ellipse(out, around, paint.fill),
        }
    }
    Some(())
}

/// Writes the path of the ellipse inside `along`, from its left end over its top.
fn inscribed(out: &mut Vec<u8>, along: Rect) {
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
}
