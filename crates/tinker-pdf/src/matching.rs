//! Metric-matched substitution (`docs/design/metric-substitution.md`): a
//! face a provider substitutes for a font the document does not embed,
//! transformed glyph by glyph towards what the document states, so that the
//! substitute stands where the font stood without moving the pen.
//!
//! Feature documentation: `docs/features/fonts.md`, "Metric-matched
//! substitution".
//!
//! This module is the arithmetic: which transforms a glyph takes and what
//! they do to its em outline. `resources.rs` decides which glyphs are asked —
//! a substitute's, with the document's switch on, in a font that writes
//! horizontally — and hands each its face's advance and its stated width.

use tinker_pdf_font::{Outline, Segment};

/// The transforms one substituted glyph takes
/// (`docs/design/metric-substitution.md`, "The order, and where in the
/// seam"). A transform a glyph does not take is `None`, and a glyph that
/// takes none is drawn as its face draws it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct GlyphMatch {
    /// The vertical scale `k` its height takes, the descriptor's height over
    /// the face's ([`height_scale`]).
    pub(crate) scale: Option<f64>,
    /// The fit: the face's own advance `a` and the width the document states
    /// `w`, both in em ([`fit`]).
    pub(crate) fit: Option<(f64, f64)>,
    /// The shear `t` the descriptor's italic angle gives an upright face
    /// ([`shear`]).
    pub(crate) shear: Option<f64>,
}

impl GlyphMatch {
    /// Whether the glyph takes any transform at all.
    pub(crate) fn changes(&self) -> bool {
        self.scale.is_some() || self.fit.is_some() || self.shear.is_some()
    }

    /// One point under the glyph's transforms, in the design's order: scaled
    /// vertically, `y' = y × k`; fitted, `x' = (x / a) × w`, the division
    /// first, so the advance's end, `x = a`, lands on `w` exactly — `a / a`
    /// is 1 in IEEE 754 arithmetic and `1 × w` is `w`; and sheared about the
    /// baseline last, `x'' = x' + y' × t`, so the slant is the descriptor's
    /// angle over the drawn heights and the baseline, which the shear does
    /// not move, keeps the fitted advance box `[0, w]`.
    fn point(&self, x: f64, y: f64) -> (f64, f64) {
        let y = self.scale.map_or(y, |k| y * k);
        let x = self.fit.map_or(x, |(a, w)| (x / a) * w);
        let x = self.shear.map_or(x, |t| x + y * t);
        (x, y)
    }

    /// `outline` under the glyph's transforms, every point, on and off the
    /// curve alike, moved by [`GlyphMatch::point`].
    pub(crate) fn apply(&self, outline: &Outline) -> Outline {
        if !self.changes() {
            return outline.clone();
        }
        let p = |x: f64, y: f64| self.point(x, y);
        Outline {
            segments: outline
                .segments
                .iter()
                .map(|segment| match *segment {
                    Segment::MoveTo { x, y } => {
                        let (x, y) = p(x, y);
                        Segment::MoveTo { x, y }
                    }
                    Segment::LineTo { x, y } => {
                        let (x, y) = p(x, y);
                        Segment::LineTo { x, y }
                    }
                    Segment::QuadTo { cx, cy, x, y } => {
                        let ((cx, cy), (x, y)) = (p(cx, cy), p(x, y));
                        Segment::QuadTo { cx, cy, x, y }
                    }
                    Segment::CurveTo {
                        c1x,
                        c1y,
                        c2x,
                        c2y,
                        x,
                        y,
                    } => {
                        let ((c1x, c1y), (c2x, c2y), (x, y)) = (p(c1x, c1y), p(c2x, c2y), p(x, y));
                        Segment::CurveTo {
                            c1x,
                            c1y,
                            c2x,
                            c2y,
                            x,
                            y,
                        }
                    }
                    Segment::Close => Segment::Close,
                })
                .collect(),
        }
    }
}

/// The shear an upright face takes for a font whose descriptor states
/// `angle` (`docs/design/metric-substitution.md`, "The italic angle"):
/// `t = tan(−θ × π / 180)`, through `tinker_pdf_math`'s `to_radians` and
/// `tan`, never the platform's (ruling 4). `None` for a face that states a
/// slant of its own, which is not sheared again, and for an angle of zero,
/// one that is not finite, and one past 45 degrees of the vertical, which
/// describes no text face and is taken as the descriptor's error.
pub(crate) fn shear(angle: f64, upright: bool) -> Option<f64> {
    if !upright || !angle.is_finite() || angle == 0.0 || angle.abs() > 45.0 {
        return None;
    }
    Some(tinker_pdf_math::tan(tinker_pdf_math::to_radians(-angle)))
}

/// The vertical scale a glyph takes to meet a height the descriptor states
/// (`docs/design/metric-substitution.md`, "Heights"): `k = stated / face`,
/// both in em, where both are positive and finite and `1/2 ≤ k ≤ 2` — faces'
/// x-heights and cap heights lie within a few tenths of each other as a
/// fraction of the em, so a ratio past a factor of two is a descriptor in
/// error — and `None` otherwise, or where `k` is 1 and the scale the
/// identity.
pub(crate) fn height_scale(stated: Option<f64>, face: Option<f64>) -> Option<f64> {
    let positive = |v: f64| v.is_finite() && v > 0.0;
    let (stated, face) = (
        stated.filter(|v| positive(*v))?,
        face.filter(|v| positive(*v))?,
    );
    let k = stated / face;
    ((0.5..=2.0).contains(&k) && k != 1.0).then_some(k)
}

/// The fit a glyph takes (`docs/design/metric-substitution.md`, "The fit"):
/// the face's own advance for it, `advance`, in em, and the width the
/// document states for its code, `width` in thousandths of an em as
/// `cos::font::Font::width_of` answers it, with whether it is exact.
///
/// `None` — the glyph drawn as the face draws it — for a width the document
/// does not state (`/MissingWidth`, `/DW`, an approximated standard-14
/// width: `width_of`'s inexact answers), an advance the face does not state,
/// and either not positive or not finite: a mark the face draws with no
/// advance has no ratio to take, and a stated width of zero or less would
/// collapse or mirror the glyph. Nor for a glyph the face already advances by
/// the stated width, whose fit is the identity.
pub(crate) fn fit(advance: Option<f64>, width: f64, exact: bool) -> Option<(f64, f64)> {
    if !exact {
        return None;
    }
    let a = advance?;
    let w = width / 1000.0;
    let positive = |v: f64| v.is_finite() && v > 0.0;
    (positive(a) && positive(w) && a != w).then_some((a, w))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box from `x0` to `x1` and the baseline to 0.7 em, with a curve over
    /// its top whose control points stand past it on both sides.
    fn glyph(x0: f64, x1: f64) -> Outline {
        let mut outline = Outline::default();
        outline.push(Segment::MoveTo { x: x0, y: 0.0 });
        outline.push(Segment::LineTo { x: x1, y: 0.0 });
        outline.push(Segment::CurveTo {
            c1x: x1 + 0.1,
            c1y: 0.3,
            c2x: x0 - 0.1,
            c2y: 0.7,
            x: x0,
            y: 0.7,
        });
        outline.push(Segment::QuadTo {
            cx: x0 + 0.05,
            cy: 0.2,
            x: x0,
            y: 0.0,
        });
        outline.push(Segment::Close);
        outline
    }

    #[test]
    fn the_fit_scales_every_point_about_the_origin_and_lands_the_advance_on_the_width() {
        let (a, w) = (0.5, 0.613);
        let fitted = GlyphMatch {
            fit: Some((a, w)),
            ..GlyphMatch::default()
        }
        .apply(&glyph(0.0, a));
        let expected = |x: f64| (x / a) * w;
        let Segment::LineTo { x, y } = fitted.segments[1] else {
            panic!("a line");
        };
        assert_eq!(x.to_bits(), w.to_bits(), "the advance's end is the width");
        assert_eq!(y, 0.0);
        let Segment::CurveTo {
            c1x, c1y, c2x, x, ..
        } = fitted.segments[2]
        else {
            panic!("a curve");
        };
        assert_eq!(c1x.to_bits(), expected(a + 0.1).to_bits());
        assert_eq!(c2x.to_bits(), expected(-0.1).to_bits());
        assert_eq!(c1y, 0.3, "no point moves vertically");
        assert_eq!(x, 0.0, "the origin stays");
        let Segment::QuadTo { cx, .. } = fitted.segments[3] else {
            panic!("a quadratic");
        };
        assert_eq!(cx.to_bits(), expected(0.05).to_bits());
        assert_eq!(fitted.segments[4], Segment::Close);
    }

    #[test]
    fn a_width_or_advance_the_fit_cannot_take_fits_nothing() {
        assert_eq!(fit(Some(0.5), 600.0, true), Some((0.5, 0.6)));
        assert_eq!(fit(Some(0.5), 600.0, false), None, "a default width");
        assert_eq!(fit(None, 600.0, true), None, "no advance stated");
        assert_eq!(fit(Some(0.0), 600.0, true), None, "a mark of no advance");
        assert_eq!(fit(Some(0.5), 0.0, true), None, "a width of zero");
        assert_eq!(fit(Some(0.5), -600.0, true), None, "a negative width");
        assert_eq!(fit(Some(f64::NAN), 600.0, true), None);
        assert_eq!(fit(Some(0.5), f64::INFINITY, true), None);
        assert_eq!(fit(Some(0.6), 600.0, true), None, "the identity");
        assert!(!GlyphMatch::default().changes());
    }

    #[test]
    fn the_shear_is_the_pinned_tangent_of_the_angle_and_declines_what_describes_no_face() {
        let t = shear(-12.0, true).expect("a shear");
        assert_eq!(
            t.to_bits(),
            tinker_pdf_math::tan(tinker_pdf_math::to_radians(12.0)).to_bits()
        );
        assert!(t > 0.0, "a font sloping right leans the top right");
        assert_eq!(shear(-12.0, false), None, "a face already slanted");
        assert_eq!(shear(0.0, true), None);
        assert_eq!(shear(-45.5, true), None);
        assert_eq!(shear(f64::NAN, true), None);
        assert!(shear(45.0, true).is_some());
    }

    #[test]
    fn a_height_scale_is_held_to_a_factor_of_two() {
        assert_eq!(height_scale(Some(0.45), Some(0.5)), Some(0.45 / 0.5));
        assert_eq!(height_scale(Some(1.0), Some(0.5)), Some(2.0));
        assert_eq!(height_scale(Some(1.01), Some(0.5)), None);
        assert_eq!(height_scale(Some(0.2), Some(0.5)), None);
        assert_eq!(height_scale(Some(0.5), Some(0.5)), None, "the identity");
        assert_eq!(height_scale(None, Some(0.5)), None);
        assert_eq!(height_scale(Some(0.5), Some(0.0)), None);
        assert_eq!(height_scale(Some(-0.5), Some(0.5)), None);
    }

    #[test]
    fn the_transforms_compose_in_the_designs_order() {
        let (k, a, w, t) = (0.9, 0.5, 0.6, 0.2);
        let matched = GlyphMatch {
            scale: Some(k),
            fit: Some((a, w)),
            shear: Some(t),
        };
        let (x, y) = matched.point(0.25, 0.7);
        assert_eq!(y.to_bits(), (0.7 * k).to_bits());
        assert_eq!(x.to_bits(), ((0.25 / a) * w + (0.7 * k) * t).to_bits());
        // The baseline does not move under the shear, so the advance box's
        // end stays where the fit put it.
        assert_eq!(matched.point(a, 0.0), (w, 0.0));
    }
}
