//! Affine maps of the plane, as PDF and SVG both write them: `[a, b, c, d, e, f]`, a
//! point's `x` and `y` going to `a·x + c·y + e` and `b·x + d·y + f`.
//!
//! Every crate that turns a shape turns it by these, so that a turn is one number
//! wherever it is worked out (ruling 4), and a caller never transposes a matrix.

/// The identity.
pub const IDENTITY: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `inner` then `outer`, which is the order a nested `transform` composes in:
/// a child's own matrix applies first, in its parent's space.
#[must_use]
pub fn concat(inner: [f64; 6], outer: [f64; 6]) -> [f64; 6] {
    [
        inner[0] * outer[0] + inner[1] * outer[2],
        inner[0] * outer[1] + inner[1] * outer[3],
        inner[2] * outer[0] + inner[3] * outer[2],
        inner[2] * outer[1] + inner[3] * outer[3],
        inner[4] * outer[0] + inner[5] * outer[2] + outer[4],
        inner[4] * outer[1] + inner[5] * outer[3] + outer[5],
    ]
}

/// A point through a matrix.
#[must_use]
pub fn apply(matrix: [f64; 6], point: [f64; 2]) -> [f64; 2] {
    [
        matrix[0] * point[0] + matrix[2] * point[1] + matrix[4],
        matrix[1] * point[0] + matrix[3] * point[1] + matrix[5],
    ]
}

/// The matrix that undoes `matrix`, or `None` for one that flattens the plane.
///
/// A degenerate matrix has no inverse, and an SVG's `scale(0)` (SVG 1.1 §7.6) is
/// legal: the element draws nothing, and a bounding box of it in its own space has
/// no answer. `None` says so rather than dividing by zero.
#[must_use]
pub fn invert(matrix: [f64; 6]) -> Option<[f64; 6]> {
    let [a, b, c, d, e, f] = matrix;
    let determinant = a * d - b * c;
    if !determinant.is_finite() || determinant == 0.0 {
        return None;
    }
    let out = [
        d / determinant,
        -b / determinant,
        -c / determinant,
        a / determinant,
        (c * f - d * e) / determinant,
        (b * e - a * f) / determinant,
    ];
    out.iter().all(|v| v.is_finite()).then_some(out)
}

/// A turn of `degrees` about the origin: from the first axis towards the second,
/// which is clockwise where the second points down, as SVG's does (`rotate(a)`,
/// SVG 1.1 §7.6).
#[must_use]
pub fn rotation(degrees: f64) -> [f64; 6] {
    let radians = crate::to_radians(degrees);
    let (sin, cos) = (crate::sin(radians), crate::cos(radians));
    [cos, sin, -sin, cos, 0.0, 0.0]
}

/// The tangent of an angle of `degrees`: the number that a skew by it puts in its
/// matrix, as SVG's `skewX` and `skewY` do and a colour font's `PaintSkew`.
#[must_use]
pub fn tangent(degrees: f64) -> f64 {
    crate::tan(crate::to_radians(degrees))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A map and what undoes it are the identity, whichever is first, and one that
    /// flattens the plane is undone by nothing.
    #[test]
    fn a_map_is_undone_by_its_inverse() {
        let turned = concat(rotation(30.0), [2.0, 0.0, 0.5, 3.0, 7.0, -4.0]);
        let undone = invert(turned).expect("it flattens nothing");
        for both in [concat(turned, undone), concat(undone, turned)] {
            for (got, expected) in both.iter().zip(IDENTITY) {
                assert!((got - expected).abs() < 1e-12, "{both:?}");
            }
        }
        let [x, y] = apply(undone, apply(turned, [3.0, 5.0]));
        assert!((x - 3.0).abs() < 1e-12 && (y - 5.0).abs() < 1e-12);
        assert_eq!(invert([0.0, 0.0, 0.0, 1.0, 5.0, 5.0]), None);
        assert_eq!(invert([1.0, 2.0, 2.0, 4.0, 0.0, 0.0]), None);
    }

    /// The first map applies first; a quarter turn takes the first axis to the second.
    #[test]
    fn maps_apply_in_the_order_they_are_named() {
        let moved = [1.0, 0.0, 0.0, 1.0, 10.0, 0.0];
        let doubled = [2.0, 0.0, 0.0, 2.0, 0.0, 0.0];
        assert_eq!(apply(concat(moved, doubled), [1.0, 1.0]), [22.0, 2.0]);
        assert_eq!(apply(concat(doubled, moved), [1.0, 1.0]), [12.0, 2.0]);
        let [x, y] = apply(rotation(90.0), [1.0, 0.0]);
        assert!(x.abs() < 1e-15 && (y - 1.0).abs() < 1e-15);
        assert!((tangent(45.0) - 1.0).abs() < 1e-15);
    }
}
