//! Squares and circles (12.5.6.8).

use crate::object::Dict;
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::cloud::Cloud;
use super::entries::{border_width, color_of, dash_of, drawn_rect};
use super::paint::{boxed, dash, inset, op, Paint, QUARTER};

/// A square or a circle, read.
struct Shape {
    paint: Paint,
    /// `/Rect` less `/RD`, which a square is and a circle is inscribed in.
    around: Rect,
    /// What `/BE` makes of its border.
    cloud: Option<Cloud>,
}

impl Shape {
    /// The box a straight border's path runs along: half its width in, since a
    /// stroke is centred on its path.
    fn along(&self) -> Rect {
        inset(self.around, self.paint.width / 2.0)
    }
}

/// Reads a square or a circle and sets up what paints it, its dash with it.
/// `None` when there is nothing to paint or an entry is malformed.
fn painted(doc: &dyn Resolve, annotation: &Dict, rect: Rect, out: &mut Vec<u8>) -> Option<Shape> {
    let paint = Paint {
        width: border_width(doc, annotation).ok()?,
        stroke: color_of(doc, annotation, b"C").ok()?,
        fill: color_of(doc, annotation, b"IC").ok()?,
    };
    if paint.stroke.is_none() && paint.fill.is_none() {
        return None;
    }
    let around = drawn_rect(doc, annotation, rect).ok()?;
    let cloud = Cloud::of(doc, annotation, rect, paint.width).ok()?;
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
    Some(Shape {
        paint,
        around,
        cloud,
    })
}

/// Paints the path a square or a circle has drawn.
fn paint_shape(paint: &Paint, out: &mut Vec<u8>) {
    out.extend_from_slice(paint.closed().unwrap_or(b"S\n"));
}

/// A square annotation (12.5.6.8): `/Rect` less `/RD`, bordered in `/C`, in a
/// cloud where `/BE` says so, and filled with `/IC`.
pub(super) fn square(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    out: &mut Vec<u8>,
) -> Option<()> {
    let shape = painted(doc, annotation, rect, out)?;
    match &shape.cloud {
        Some(cloud) => {
            cloud.boxed(out, shape.around);
        }
        None => boxed(out, shape.along()),
    }
    paint_shape(&shape.paint, out);
    Some(())
}

/// A circle annotation (12.5.6.8): the ellipse inscribed in what a square's
/// border runs along.
pub(super) fn ellipse(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    out: &mut Vec<u8>,
) -> Option<()> {
    let shape = painted(doc, annotation, rect, out)?;
    if let Some(cloud) = &shape.cloud {
        cloud.ellipse(out, shape.around);
        paint_shape(&shape.paint, out);
        return Some(());
    }
    let along = shape.along();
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
    paint_shape(&shape.paint, out);
    Some(())
}
