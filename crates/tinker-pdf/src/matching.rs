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
    /// The fit: the face's own advance `a` and the width the document states
    /// `w`, both in em ([`fit`]).
    pub(crate) fit: Option<(f64, f64)>,
}

impl GlyphMatch {
    /// Whether the glyph takes any transform at all.
    pub(crate) fn changes(&self) -> bool {
        self.fit.is_some()
    }

    /// `outline` under the glyph's transforms: every point, on and off the
    /// curve alike, fitted horizontally as `x' = (x / a) × w`, the division
    /// first, so the advance's end, `x = a`, lands on `w` exactly — `a / a`
    /// is 1 in IEEE 754 arithmetic and `1 × w` is `w` — and the box `[0, a]`
    /// becomes `[0, w]` about the glyph origin; `y` is unmoved.
    pub(crate) fn apply(&self, outline: &Outline) -> Outline {
        let Some((a, w)) = self.fit else {
            return outline.clone();
        };
        let x = |x: f64| (x / a) * w;
        Outline {
            segments: outline
                .segments
                .iter()
                .map(|segment| match *segment {
                    Segment::MoveTo { x: px, y } => Segment::MoveTo { x: x(px), y },
                    Segment::LineTo { x: px, y } => Segment::LineTo { x: x(px), y },
                    Segment::QuadTo { cx, cy, x: px, y } => Segment::QuadTo {
                        cx: x(cx),
                        cy,
                        x: x(px),
                        y,
                    },
                    Segment::CurveTo {
                        c1x,
                        c1y,
                        c2x,
                        c2y,
                        x: px,
                        y,
                    } => Segment::CurveTo {
                        c1x: x(c1x),
                        c1y,
                        c2x: x(c2x),
                        c2y,
                        x: x(px),
                        y,
                    },
                    Segment::Close => Segment::Close,
                })
                .collect(),
        }
    }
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
        let fitted = GlyphMatch { fit: Some((a, w)) }.apply(&glyph(0.0, a));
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
}
