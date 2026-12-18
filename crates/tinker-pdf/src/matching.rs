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
    /// The amount its outline is emboldened by on each side, in em
    /// ([`embolden_amount`]), first, in the face's own shape, so the normals
    /// are the face's.
    pub(crate) embolden: Option<f64>,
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
        self.embolden.is_some()
            || self.scale.is_some()
            || self.fit.is_some()
            || self.shear.is_some()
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

    /// `outline` under the glyph's transforms: emboldened first
    /// (`Outline::embolden`), then every point, on and off the curve alike,
    /// moved by [`GlyphMatch::point`].
    pub(crate) fn apply(&self, outline: &Outline) -> Outline {
        if !self.changes() {
            return outline.clone();
        }
        let emboldened;
        let outline = match self.embolden {
            Some(amount) => {
                emboldened = outline.embolden(amount);
                &emboldened
            }
            None => outline,
        };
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

/// The stem a font asks its substitute for, in em
/// (`docs/design/metric-substitution.md`, "What the font asks"): the larger
/// of the descriptor's `/StemV`, `stem_v`, and, where the weight the font
/// asks exceeds the face's, `face_stem × weight / face_weight`, a stem in
/// proportion to the weight class — whichever of the two is defined.
pub(crate) fn target_stem(
    stem_v: Option<f64>,
    weight: Option<u16>,
    face_weight: f64,
    face_stem: f64,
) -> Option<f64> {
    let by_weight = weight
        .map(f64::from)
        .filter(|weight| *weight > face_weight)
        .map(|weight| face_stem * weight / face_weight);
    match (stem_v, by_weight) {
        (Some(stem), Some(weighted)) => Some(stem.max(weighted)),
        (stem, weighted) => stem.or(weighted),
    }
}

/// The amount a face whose stem is `stem` is emboldened by on each side, in
/// em, for a font asking `target` (`docs/design/metric-substitution.md`,
/// "The amount"): `h = (min(T, 2S) − S) / 2` where the target exceeds the
/// stem, so the stem becomes `T` and never more than twice its own, and no
/// counter loses more than half a stem a side; `None` where the face is as
/// heavy as asked, or either is not positive and finite.
pub(crate) fn embolden_amount(target: Option<f64>, stem: Option<f64>) -> Option<f64> {
    let (target, stem) = (target?, stem?);
    if !(stem.is_finite() && stem > 0.0 && target.is_finite() && target > stem) {
        return None;
    }
    Some((target.min(2.0 * stem) - stem) / 2.0)
}

/// The width of a glyph's leftmost run of ink across the horizontal line
/// halfway between `bottom` and `top`, its box's, in the outline's units
/// (`docs/design/metric-substitution.md`, "The face's stem and weight"):
/// each curve flattened into sixteen lines through its points at
/// `t = i / 16`, by de Casteljau's construction; each line crossing the cut
/// where `y₀ ≤ y < y₁` or `y₁ ≤ y < y₀`, at
/// `x₀ + (y − y₀) × (x₁ − x₀) / (y₁ − y₀)`, with its direction's sign; the
/// crossings sorted by `x` and summed, ink where the sum is not zero, as
/// glyphs fill by the non-zero rule. `None` for a glyph the line crosses no
/// ink of.
pub(crate) fn stem_width(outline: &Outline, bottom: f64, top: f64) -> Option<f64> {
    let y = (bottom + top) / 2.0;
    let mut crossings: Vec<(f64, i32)> = Vec::new();
    let mut cross = |(x0, y0): (f64, f64), (x1, y1): (f64, f64)| {
        if (y0 <= y && y < y1) || (y1 <= y && y < y0) {
            let x = x0 + (y - y0) * (x1 - x0) / (y1 - y0);
            if x.is_finite() {
                crossings.push((x, if y1 > y0 { 1 } else { -1 }));
            }
        }
    };
    let mut start = (0.0, 0.0);
    let mut pen = start;
    for segment in &outline.segments {
        match *segment {
            Segment::MoveTo { x, y } => {
                cross(pen, start);
                start = (x, y);
                pen = start;
            }
            Segment::LineTo { x, y } => {
                cross(pen, (x, y));
                pen = (x, y);
            }
            Segment::QuadTo { cx, cy, x, y } => {
                let mut from = pen;
                for i in 1..=FLATTENED {
                    let t = f64::from(i) / f64::from(FLATTENED);
                    let lerp = |a: (f64, f64), b: (f64, f64)| {
                        (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
                    };
                    let to = lerp(lerp(pen, (cx, cy)), lerp((cx, cy), (x, y)));
                    cross(from, to);
                    from = to;
                }
                pen = (x, y);
            }
            Segment::CurveTo {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => {
                let mut from = pen;
                for i in 1..=FLATTENED {
                    let t = f64::from(i) / f64::from(FLATTENED);
                    let lerp = |a: (f64, f64), b: (f64, f64)| {
                        (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
                    };
                    let (q0, q1, q2) = (
                        lerp(pen, (c1x, c1y)),
                        lerp((c1x, c1y), (c2x, c2y)),
                        lerp((c2x, c2y), (x, y)),
                    );
                    let to = lerp(lerp(q0, q1), lerp(q1, q2));
                    cross(from, to);
                    from = to;
                }
                pen = (x, y);
            }
            Segment::Close => {
                cross(pen, start);
                pen = start;
            }
        }
    }
    cross(pen, start);
    crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut winding = 0i32;
    let mut entered = None;
    for (x, direction) in crossings {
        let before = winding;
        winding += direction;
        if before == 0 && winding != 0 {
            entered = Some(x);
        } else if before != 0 && winding == 0 {
            return entered
                .map(|from| x - from)
                .filter(|width| width.is_finite() && *width > 0.0);
        }
    }
    None
}

/// The lines each curve is flattened into for [`stem_width`].
const FLATTENED: u16 = 16;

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

    /// A closed polygon through `points`.
    fn polygon(outline: &mut Outline, points: &[(f64, f64)]) {
        let Some((&(x, y), rest)) = points.split_first() else {
            return;
        };
        outline.push(Segment::MoveTo { x, y });
        for &(x, y) in rest {
            outline.push(Segment::LineTo { x, y });
        }
        outline.push(Segment::Close);
    }

    #[test]
    fn a_stem_is_the_leftmost_run_of_ink_halfway_up() {
        let mut l = Outline::default();
        polygon(
            &mut l,
            &[(0.1, 0.0), (0.18, 0.0), (0.18, 0.72), (0.1, 0.72)],
        );
        assert_eq!(stem_width(&l, 0.0, 0.72), Some(0.18 - 0.1));
        // Wound the other way round, the same stem.
        let mut back = Outline::default();
        polygon(
            &mut back,
            &[(0.1, 0.0), (0.1, 0.72), (0.18, 0.72), (0.18, 0.0)],
        );
        assert_eq!(stem_width(&back, 0.0, 0.72), Some(0.18 - 0.1));
        // Two stems: the left one.
        let mut h = Outline::default();
        polygon(
            &mut h,
            &[(0.06, 0.0), (0.14, 0.0), (0.14, 0.7), (0.06, 0.7)],
        );
        polygon(
            &mut h,
            &[(0.46, 0.0), (0.54, 0.0), (0.54, 0.7), (0.46, 0.7)],
        );
        assert_eq!(stem_width(&h, 0.0, 0.7), Some(0.14 - 0.06));
        // Two contours that overlap fill as one run, by the non-zero rule.
        let mut overlapping = Outline::default();
        polygon(
            &mut overlapping,
            &[(0.1, 0.0), (0.2, 0.0), (0.2, 0.7), (0.1, 0.7)],
        );
        polygon(
            &mut overlapping,
            &[(0.15, 0.0), (0.25, 0.0), (0.25, 0.7), (0.15, 0.7)],
        );
        assert_eq!(stem_width(&overlapping, 0.0, 0.7), Some(0.25 - 0.1));
        // A ring cut through its counter: its left wall.
        let mut ring = Outline::default();
        polygon(&mut ring, &[(0.0, 0.0), (0.5, 0.0), (0.5, 0.7), (0.0, 0.7)]);
        polygon(&mut ring, &[(0.1, 0.1), (0.1, 0.6), (0.4, 0.6), (0.4, 0.1)]);
        assert_eq!(stem_width(&ring, 0.0, 0.7), Some(0.1));
        // A stem whose sides are curves, flattened: cut at their middle.
        let mut curved = Outline::default();
        curved.push(Segment::MoveTo { x: 0.1, y: 0.0 });
        curved.push(Segment::LineTo { x: 0.2, y: 0.0 });
        curved.push(Segment::CurveTo {
            c1x: 0.2,
            c1y: 0.3,
            c2x: 0.2,
            c2y: 0.4,
            x: 0.2,
            y: 0.7,
        });
        curved.push(Segment::LineTo { x: 0.1, y: 0.7 });
        curved.push(Segment::QuadTo {
            cx: 0.1,
            cy: 0.35,
            x: 0.1,
            y: 0.0,
        });
        curved.push(Segment::Close);
        let width = stem_width(&curved, 0.0, 0.7).expect("a stem");
        assert!((width - 0.1).abs() < 1e-15, "{width}");
        assert_eq!(stem_width(&Outline::default(), 0.0, 0.0), None);
    }

    #[test]
    fn the_target_is_the_larger_of_the_stem_and_the_weight_and_the_amount_is_held_to_twice() {
        let s = 0.08;
        assert_eq!(target_stem(Some(0.1), None, 400.0, s), Some(0.1));
        assert_eq!(
            target_stem(None, Some(700), 400.0, s),
            Some(s * 700.0 / 400.0)
        );
        assert_eq!(
            target_stem(Some(0.1), Some(700), 400.0, s),
            Some(s * 700.0 / 400.0)
        );
        assert_eq!(target_stem(Some(0.2), Some(700), 400.0, s), Some(0.2));
        assert_eq!(
            target_stem(None, Some(400), 400.0, s),
            None,
            "as heavy as asked"
        );
        assert_eq!(target_stem(None, None, 400.0, s), None);
        assert_eq!(embolden_amount(Some(0.1), Some(s)), Some((0.1 - s) / 2.0));
        assert_eq!(
            embolden_amount(Some(0.24), Some(s)),
            Some((2.0 * s - s) / 2.0)
        );
        assert_eq!(
            embolden_amount(Some(0.07), Some(s)),
            None,
            "lighter than the face"
        );
        assert_eq!(embolden_amount(Some(s), Some(s)), None);
        assert_eq!(embolden_amount(Some(0.1), None), None);
        assert_eq!(embolden_amount(Some(0.1), Some(0.0)), None);
    }

    #[test]
    fn the_transforms_compose_in_the_designs_order() {
        let (k, a, w, t) = (0.9, 0.5, 0.6, 0.2);
        let matched = GlyphMatch {
            embolden: None,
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
