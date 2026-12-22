//! Writing an appearance's content: numbers, operators, paths and paint.

use crate::object::Dict;
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::entries::dash_of;

/// A point in default user space.
pub(super) type Point = (f64, f64);

/// Writes a number the way a content stream wants it: short, and never in
/// exponential notation, which no PDF tokenizer accepts.
///
/// A whole number past Annex C's 32-bit integer is written as a real, with
/// its `.0`: as an integer token a reader that holds integers in 32 bits
/// clamps it, and this crate's lexer clamps one past 64 bits
/// (`IntOverflowClamped`), where a real token is read whole.
pub(super) fn number(out: &mut Vec<u8>, value: f64) {
    let value = if value.is_finite() { value } else { 0.0 };
    let text = format!("{value:.4}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    // What rounds to nothing has no sign.
    let trimmed = if matches!(trimmed, "" | "-0") {
        "0"
    } else {
        trimmed
    };
    out.extend_from_slice(trimmed.as_bytes());
    if !trimmed.contains('.') && value.abs() > f64::from(i32::MAX) {
        out.extend_from_slice(b".0");
    }
}

pub(super) fn op(out: &mut Vec<u8>, values: &[f64], operator: &[u8]) {
    for value in values {
        number(out, *value);
        out.push(b' ');
    }
    out.extend_from_slice(operator);
    out.push(b'\n');
}

/// Writes `[a b ...] phase d`.
pub(super) fn dash(out: &mut Vec<u8>, pattern: &[f64], phase: f64) {
    out.push(b'[');
    for (index, value) in pattern.iter().enumerate() {
        if index > 0 {
            out.push(b' ');
        }
        number(out, *value);
    }
    out.extend_from_slice(b"] ");
    op(out, &[phase], b"d");
}

/// The number of user-space units by which a border straddles its path.
///
/// A stroke is centred on the path, so half of it falls outside the rectangle
/// and would be clipped away by the `/BBox`. Insetting by half the width keeps
/// the whole border visible.
pub(super) fn inset(rect: Rect, by: f64) -> Rect {
    inset_by(rect, (by, by))
}

/// `rect` with its sides moved in, the upright ones by `by`'s first number and
/// the level ones by its second.
pub(super) fn inset_by(rect: Rect, by: (f64, f64)) -> Rect {
    // Never inset past the point where the rectangle turns inside out.
    let x = by.0.min((rect.x1 - rect.x0) / 2.0).max(0.0);
    let y = by.1.min((rect.y1 - rect.y0) / 2.0).max(0.0);
    Rect {
        x0: rect.x0 + x,
        y0: rect.y0 + y,
        x1: rect.x1 - x,
        y1: rect.y1 - y,
    }
}

/// A unit vector along `(dx, dy)`, or `None` for one too short to have a
/// direction.
pub(super) fn unit(dx: f64, dy: f64) -> Option<Point> {
    let length = (dx * dx + dy * dy).sqrt();
    (length.is_finite() && length > 1e-9).then(|| (dx / length, dy / length))
}

/// The constant that makes a cubic approximate a quarter of an ellipse to
/// within about one part in a thousand: how far along each tangent, in radii,
/// its control points stand. Written out, so that a curve calls no
/// transcendental function (ruling 4).
pub(super) const QUARTER: f64 = 0.552_284_749_83;

/// The square root of a half: how far across and up a circle is at forty-five
/// degrees, in radii.
pub(super) const ROOT_HALF: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// A circle as four cubics.
pub(super) fn circle(out: &mut Vec<u8>, cx: f64, cy: f64, r: f64) {
    let o = r * QUARTER;
    op(out, &[cx - r, cy], b"m");
    op(out, &[cx - r, cy + o, cx - o, cy + r, cx, cy + r], b"c");
    op(out, &[cx + o, cy + r, cx + r, cy + o, cx + r, cy], b"c");
    op(out, &[cx + r, cy - o, cx + o, cy - r, cx, cy - r], b"c");
    op(out, &[cx - o, cy - r, cx - r, cy - o, cx - r, cy], b"c");
    out.extend_from_slice(b"h\n");
}

/// The direction half way from `from` to `to`, counter-clockwise and both unit
/// vectors: half way round where they are the same.
pub(super) fn halfway(from: Point, to: Point) -> Point {
    let less_than_half = from.0 * to.1 - from.1 * to.0 > 0.0;
    match unit(from.0 + to.0, from.1 + to.1) {
        Some(middle) if less_than_half => middle,
        Some((x, y)) => (-x, -y),
        // Half a turn apart, the two have no middle to point at.
        None => (-from.1, from.0),
    }
}

/// Writes the arc of a circle from the direction `from` of its centre to the
/// direction `to`, counter-clockwise and both unit vectors — all the way round
/// where they are the same — for a path that stands at its start: cubics that
/// each turn no more than a little over a quarter of the way, and are within a
/// thousandth of the radius of the circle. `radii` are how far the circle is
/// stretched across and up, the same for a circle that is one.
pub(super) fn arc(out: &mut Vec<u8>, centre: Point, radii: (f64, f64), from: Point, to: Point) {
    let (cos, sin) = (from.0 * to.0 + from.1 * to.1, from.0 * to.1 - from.1 * to.0);
    if sin <= 0.0 || cos < -0.2 {
        let middle = halfway(from, to);
        arc(out, centre, radii, from, middle);
        arc(out, centre, radii, middle, to);
        return;
    }
    // How far along each tangent, in radii, the control points stand: four
    // thirds of the tangent of a quarter of the turn, from the turn's cosine by
    // the formulas for half an angle.
    let (half_cos, half_sin) = (
        ((1.0 + cos) / 2.0).sqrt(),
        ((1.0 - cos) / 2.0).max(0.0).sqrt(),
    );
    let k = 4.0 / 3.0 * half_sin / (1.0 + half_cos);
    let at = |(x, y): Point, along: f64| {
        (
            centre.0 + radii.0 * (x - along * y),
            centre.1 + radii.1 * (y + along * x),
        )
    };
    let (leave, arrive, end) = (at(from, k), at(to, -k), at(to, 0.0));
    op(
        out,
        &[leave.0, leave.1, arrive.0, arrive.1, end.0, end.1],
        b"c",
    );
}

/// One step of a path that is written down rather than worked out: a letter's
/// strokes, an icon's outline.
#[derive(Clone, Copy)]
pub(super) enum Step {
    /// A path starts here.
    M(f64, f64),
    /// A straight line here.
    L(f64, f64),
    /// A quarter of an ellipse here, leaving across the page and arriving
    /// along its height.
    H(f64, f64),
    /// A quarter of an ellipse here, leaving along the page's height and
    /// arriving across it.
    V(f64, f64),
    /// A cubic here, by way of two control points.
    C([f64; 6]),
    /// The path is closed.
    Z,
}

/// Writes `steps` as path operators, their origin at `origin`.
pub(super) fn trace(out: &mut Vec<u8>, steps: &[Step], origin: Point) {
    let at = |x: f64, y: f64| (origin.0 + x, origin.1 + y);
    let mut from = origin;
    for step in steps {
        from = match *step {
            Step::M(x, y) => {
                let to = at(x, y);
                op(out, &[to.0, to.1], b"m");
                to
            }
            Step::L(x, y) => {
                let to = at(x, y);
                op(out, &[to.0, to.1], b"l");
                to
            }
            Step::H(x, y) => {
                let to = at(x, y);
                let leave = from.0 + (to.0 - from.0) * QUARTER;
                let arrive = to.1 - (to.1 - from.1) * QUARTER;
                op(out, &[leave, from.1, to.0, arrive, to.0, to.1], b"c");
                to
            }
            Step::V(x, y) => {
                let to = at(x, y);
                let leave = from.1 + (to.1 - from.1) * QUARTER;
                let arrive = to.0 - (to.0 - from.0) * QUARTER;
                op(out, &[from.0, leave, arrive, to.1, to.0, to.1], b"c");
                to
            }
            Step::C([ax, ay, bx, by, x, y]) => {
                let (a, b, to) = (at(ax, ay), at(bx, by), at(x, y));
                op(out, &[a.0, a.1, b.0, b.1, to.0, to.1], b"c");
                to
            }
            Step::Z => {
                out.extend_from_slice(b"h\n");
                from
            }
        };
    }
}

/// A rectangle's path.
pub(super) fn boxed(out: &mut Vec<u8>, rect: Rect) {
    op(
        out,
        &[rect.x0, rect.y0, rect.x1 - rect.x0, rect.y1 - rect.y0],
        b"re",
    );
}

/// A rectangle's path with its corners rounded by quarters of an ellipse
/// `radii` across and high, each no more than half the side it is on: a plain
/// rectangle's when either is zero.
pub(super) fn rounded(out: &mut Vec<u8>, rect: Rect, radii: (f64, f64)) {
    let Rect { x0, y0, x1, y1 } = rect;
    let rx = radii.0.min((x1 - x0) / 2.0);
    let ry = radii.1.min((y1 - y0) / 2.0);
    if rx <= 0.0 || ry <= 0.0 {
        return boxed(out, rect);
    }
    // How far short of the corner itself a corner's control points stand.
    let (kx, ky) = (rx * (1.0 - QUARTER), ry * (1.0 - QUARTER));
    op(out, &[x0 + rx, y0], b"m");
    op(out, &[x1 - rx, y0], b"l");
    op(out, &[x1 - kx, y0, x1, y0 + ky, x1, y0 + ry], b"c");
    op(out, &[x1, y1 - ry], b"l");
    op(out, &[x1, y1 - ky, x1 - kx, y1, x1 - rx, y1], b"c");
    op(out, &[x0 + rx, y1], b"l");
    op(out, &[x0 + kx, y1, x0, y1 - ky, x0, y1 - ry], b"c");
    op(out, &[x0, y0 + ry], b"l");
    op(out, &[x0, y0 + ky, x0 + kx, y0, x0 + rx, y0], b"c");
    out.extend_from_slice(b"h\n");
}

/// The colour a mark shows in on `ground`: black on a light one and on none,
/// white on a dark one, light being a luma of a half or more.
pub(super) fn contrast(ground: Option<[f64; 3]>) -> [f64; 3] {
    match ground {
        Some([r, g, b]) if 0.299 * r + 0.587 * g + 0.114 * b < 0.5 => [1.0; 3],
        _ => [0.0; 3],
    }
}

/// How a line-like annotation is painted: its stroke, its interior and its
/// width, already resolved.
#[derive(Clone, Copy)]
pub(super) struct Paint {
    pub(super) stroke: Option<[f64; 3]>,
    pub(super) fill: Option<[f64; 3]>,
    pub(super) width: f64,
}

impl Paint {
    pub(super) fn strokes(&self) -> bool {
        self.stroke.is_some() && self.width > 0.0
    }

    /// The operator that paints a closed path: filled and stroked, filled,
    /// or stroked. `None` when it would paint nothing.
    pub(super) fn closed(&self) -> Option<&'static [u8]> {
        match (self.fill.is_some(), self.strokes()) {
            (true, true) => Some(b"B\n"),
            (true, false) => Some(b"f\n"),
            (false, true) => Some(b"S\n"),
            (false, false) => None,
        }
    }
}

/// Sets up a line-like annotation's paint: the stroke colour, the fill
/// colour, and, when it strokes at all, the width and the dash. Returns
/// whether a dash was set, so that what is drawn after the path — an
/// ending — can be drawn solid; `None` when the dash is [`Malformed`].
pub(super) fn set_up(
    doc: &dyn Resolve,
    annotation: &Dict,
    paint: &Paint,
    out: &mut Vec<u8>,
) -> Option<bool> {
    let pattern = dash_of(doc, annotation).ok()?;
    if let Some(stroke) = paint.stroke {
        op(out, &stroke, b"RG");
    }
    if let Some(fill) = paint.fill {
        op(out, &fill, b"rg");
    }
    if !paint.strokes() {
        return Some(false);
    }
    op(out, &[paint.width], b"w");
    match pattern {
        Some(pattern) => {
            dash(out, &pattern, 0.0);
            Some(true)
        }
        None => Some(false),
    }
}
