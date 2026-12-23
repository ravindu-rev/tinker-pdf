//! Boxes along the axes of a space, and what takes one space back to another.

use tinker_pdf_content::Matrix;

/// A box: its left, bottom, right and top.
pub(crate) type Bounds = [f64; 4];

/// The box that every point is in.
pub(crate) const EVERYWHERE: Bounds = [
    f64::NEG_INFINITY,
    f64::NEG_INFINITY,
    f64::INFINITY,
    f64::INFINITY,
];

/// The box of `points`; none of none.
pub(crate) fn bounds_of(points: impl IntoIterator<Item = (f64, f64)>) -> Option<Bounds> {
    points.into_iter().fold(None, |bounds, (x, y)| {
        let [x0, y0, x1, y1] = bounds.unwrap_or([x, y, x, y]);
        Some([x0.min(x), y0.min(y), x1.max(x), y1.max(y)])
    })
}

/// The corners of a box, in turn.
pub(crate) fn corners([x0, y0, x1, y1]: Bounds) -> [(f64, f64); 4] {
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

/// Whether a box ends on every side.
pub(crate) fn is_bounded(bounds: &Bounds) -> bool {
    bounds.iter().all(|side| side.is_finite())
}

/// What takes the space `m` takes to another back to it; `None` where nothing does.
pub(crate) fn inverse(m: &Matrix) -> Option<Matrix> {
    let det = m.a * m.d - m.b * m.c;
    let inverse = Matrix {
        a: m.d / det,
        b: -m.b / det,
        c: -m.c / det,
        d: m.a / det,
        e: (m.c * m.f - m.d * m.e) / det,
        f: (m.b * m.e - m.a * m.f) / det,
    };
    (det != 0.0 && inverse.is_finite()).then_some(inverse)
}
