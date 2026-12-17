//! Glyph outlines in a normal form, and when two are one glyph
//! (`docs/design/glyph-matching.md`, FT-35.2).
//!
//! A [`GlyphForm`] is a glyph's outline in ems, its left edge at 0 and its
//! curves flattened, read as two things: its box — width, lowest and highest
//! `y` — and a 16 × 16 bit grid of where it is filled under the nonzero
//! rule. Two forms are one glyph where their boxes agree to
//! [`BOX_TOLERANCE`] and their grids differ in at most [`CELL_TOLERANCE`]
//! cells, so a design at two units per em, at two side bearings, or as
//! TrueType and as CFF is one form, and two glyphs of a text face are two.
//! PDF-free (ruling 8): the caller hands in an [`Outline`] as this crate
//! reads it and the face's units per em.
//!
//! Only the four operations and comparisons are used, so a form is the same
//! on every target (ruling 4).

use crate::outline::{Outline, Segment};

/// Straight pieces each curve is flattened into, by de Casteljau's
/// subdivision at fixed parameters.
const PIECES: u32 = 8;

/// Cells a side of a form's grid.
pub const GRID: usize = 16;

/// How far two forms' boxes may differ in each of width, lowest and highest
/// `y`, in ems, and still be one glyph.
pub const BOX_TOLERANCE: f64 = 0.01;

/// How many of the 256 cells two forms' grids may differ in and still be one
/// glyph.
pub const CELL_TOLERANCE: u32 = 6;

/// A glyph's outline in its normal form.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphForm {
    /// The flattened outline's width, in ems.
    width: f64,
    /// Its lowest `y`, in ems from the baseline.
    bottom: f64,
    /// Its highest `y`.
    top: f64,
    /// Each row of the grid, bottom first; bit `i` is column `i`, left first.
    rows: [u16; GRID],
}

impl GlyphForm {
    /// The form of `outline`, in a face of `units_per_em`.
    ///
    /// Every coordinate is divided by the units per em, and the outline moved
    /// along `x` so its left edge is 0 and left where it is along `y`. Each
    /// quadratic and cubic is flattened into [`PIECES`] straight pieces at
    /// fixed parameters, and each contour is closed as a fill closes it. The
    /// grid is over the flattened outline's own box, a cell set where its
    /// centre is inside by the nonzero rule, so contour order, starting point
    /// and direction move nothing. `None` for an outline that draws nothing
    /// — no contour, or no width or no height — for a units per em that is
    /// not a positive number, and where a coordinate is not finite.
    #[must_use]
    pub fn of(outline: &Outline, units_per_em: f64) -> Option<GlyphForm> {
        if !(units_per_em.is_finite() && units_per_em > 0.0) {
            return None;
        }
        let edges = flattened(outline, units_per_em)?;
        let mut corners = edges.iter().flat_map(|(a, b)| [*a, *b]);
        let first = corners.next()?;
        let (mut left, mut bottom, mut right, mut top) = (first.0, first.1, first.0, first.1);
        for (x, y) in corners {
            left = left.min(x);
            right = right.max(x);
            bottom = bottom.min(y);
            top = top.max(y);
        }
        let (width, height) = (right - left, top - bottom);
        if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
            return None;
        }
        let mut rows = [0u16; GRID];
        let cells = GRID as f64;
        let mut crossings: Vec<(f64, i32)> = Vec::new();
        for (row, bits) in rows.iter_mut().enumerate() {
            let y = bottom + (row as f64 + 0.5) * height / cells;
            crossings.clear();
            for &((ax, ay), (bx, by)) in &edges {
                let direction = if ay <= y && by > y {
                    1
                } else if by <= y && ay > y {
                    -1
                } else {
                    continue;
                };
                crossings.push((ax + (y - ay) * (bx - ax) / (by - ay) - left, direction));
            }
            crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0;
            let mut next = 0;
            for column in 0..GRID {
                let x = (column as f64 + 0.5) * width / cells;
                while let Some(&(at, direction)) = crossings.get(next) {
                    if at >= x {
                        break;
                    }
                    winding += direction;
                    next += 1;
                }
                if winding != 0 {
                    *bits |= 1 << column;
                }
            }
        }
        Some(GlyphForm {
            width,
            bottom,
            top,
            rows,
        })
    }

    /// The flattened outline's width, in ems.
    #[must_use]
    pub fn width(&self) -> f64 {
        self.width
    }

    /// Its lowest `y`, in ems from the baseline.
    #[must_use]
    pub fn bottom(&self) -> f64 {
        self.bottom
    }

    /// Its highest `y`, in ems from the baseline.
    #[must_use]
    pub fn top(&self) -> f64 {
        self.top
    }

    /// The grid's rows, bottom first, bit `i` column `i` from the left.
    #[must_use]
    pub fn rows(&self) -> [u16; GRID] {
        self.rows
    }

    /// The largest of the differences between the two boxes' widths, their
    /// lowest and their highest `y`, in ems.
    #[must_use]
    pub fn box_difference(&self, other: &GlyphForm) -> f64 {
        (self.width - other.width)
            .abs()
            .max((self.bottom - other.bottom).abs())
            .max((self.top - other.top).abs())
    }

    /// How many of the 256 cells the two grids differ in.
    #[must_use]
    pub fn cell_difference(&self, other: &GlyphForm) -> u32 {
        self.rows
            .iter()
            .zip(&other.rows)
            .map(|(a, b)| (a ^ b).count_ones())
            .sum()
    }

    /// How far apart the two forms are, in thresholds: the larger of the box
    /// difference over [`BOX_TOLERANCE`] and the cell difference over
    /// [`CELL_TOLERANCE`]. One glyph at 1 or less.
    #[must_use]
    pub fn distance(&self, other: &GlyphForm) -> f64 {
        (self.box_difference(other) / BOX_TOLERANCE)
            .max(f64::from(self.cell_difference(other)) / f64::from(CELL_TOLERANCE))
    }

    /// Whether the two forms are one glyph: boxes within [`BOX_TOLERANCE`]
    /// on every side and grids within [`CELL_TOLERANCE`] cells.
    #[must_use]
    pub fn is_one_glyph(&self, other: &GlyphForm) -> bool {
        self.box_difference(other) <= BOX_TOLERANCE && self.cell_difference(other) <= CELL_TOLERANCE
    }
}

/// A straight edge of a flattened outline, from one point to the next, in
/// ems.
type Edge = ((f64, f64), (f64, f64));

/// What a form is found to be among known ones ([`nearest`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormMatch<T> {
    /// No known form is one glyph with it.
    Unmatched,
    /// The nearest known form within the thresholds, every one within them
    /// standing for this.
    Matched(T),
    /// Known forms standing for two things or more are each within the
    /// thresholds: a wrong answer is worse than none, so none is taken.
    Ambiguous,
}

/// The thing the nearest of `known` that is one glyph with `form` stands for
/// (`docs/design/glyph-matching.md`, "The distance, and when two forms are
/// one glyph"): nearest by [`GlyphForm::distance`], the first of equals, and
/// only where every known form within the thresholds stands for the same
/// thing; [`FormMatch::Ambiguous`] where two within them stand for different
/// things, and [`FormMatch::Unmatched`] where none is within them.
pub fn nearest<'a, T: PartialEq + 'a>(
    form: &GlyphForm,
    known: impl IntoIterator<Item = (&'a GlyphForm, T)>,
) -> FormMatch<T> {
    let mut best: Option<(f64, T)> = None;
    let mut ambiguous = false;
    for (candidate, stands_for) in known {
        if !form.is_one_glyph(candidate) {
            continue;
        }
        let distance = form.distance(candidate);
        match &best {
            None => best = Some((distance, stands_for)),
            Some((nearest, held)) => {
                if *held != stands_for {
                    ambiguous = true;
                }
                if distance < *nearest {
                    best = Some((distance, stands_for));
                }
            }
        }
    }
    match best {
        _ if ambiguous => FormMatch::Ambiguous,
        Some((_, stands_for)) => FormMatch::Matched(stands_for),
        None => FormMatch::Unmatched,
    }
}

/// `outline`'s contours as straight edges in ems, each closed, or `None`
/// where a coordinate is not finite.
fn flattened(outline: &Outline, units_per_em: f64) -> Option<Vec<Edge>> {
    let scale = |x: f64, y: f64| (x / units_per_em, y / units_per_em);
    let mut edges = Vec::new();
    let mut start: Option<(f64, f64)> = None;
    let mut pen = (0.0, 0.0);
    let close = |edges: &mut Vec<Edge>, pen: (f64, f64), start| {
        if let Some(start) = start {
            if pen != start {
                edges.push((pen, start));
            }
        }
    };
    for segment in &outline.segments {
        match *segment {
            Segment::MoveTo { x, y } => {
                close(&mut edges, pen, start);
                pen = scale(x, y);
                start = Some(pen);
            }
            Segment::LineTo { x, y } => {
                let to = scale(x, y);
                start.get_or_insert(pen);
                edges.push((pen, to));
                pen = to;
            }
            Segment::QuadTo { cx, cy, x, y } => {
                let (c, to) = (scale(cx, cy), scale(x, y));
                start.get_or_insert(pen);
                let from = pen;
                for k in 1..=PIECES {
                    let t = f64::from(k) / f64::from(PIECES);
                    let point = lerp(lerp(from, c, t), lerp(c, to, t), t);
                    edges.push((pen, point));
                    pen = point;
                }
            }
            Segment::CurveTo {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => {
                let (c1, c2, to) = (scale(c1x, c1y), scale(c2x, c2y), scale(x, y));
                start.get_or_insert(pen);
                let from = pen;
                for k in 1..=PIECES {
                    let t = f64::from(k) / f64::from(PIECES);
                    let (a, b, c) = (lerp(from, c1, t), lerp(c1, c2, t), lerp(c2, to, t));
                    let point = lerp(lerp(a, b, t), lerp(b, c, t), t);
                    edges.push((pen, point));
                    pen = point;
                }
            }
            Segment::Close => {
                close(&mut edges, pen, start);
                if let Some(start) = start.take() {
                    pen = start;
                }
            }
        }
    }
    close(&mut edges, pen, start);
    let finite = |(x, y): (f64, f64)| x.is_finite() && y.is_finite();
    edges
        .iter()
        .all(|(a, b)| finite(*a) && finite(*b))
        .then_some(edges)
}

/// The point `t` of the way from `a` to `b`.
fn lerp(a: (f64, f64), b: (f64, f64), t: f64) -> (f64, f64) {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{glyf, Sfnt};

    /// The committed Liberation Sans, a TrueType face at 2 048 units an em.
    const SANS: &[u8] = include_bytes!("../data/liberation/LiberationSans-Regular.ttf");

    /// `outline` with every point mapped by `point`.
    fn mapped(outline: &Outline, point: impl Fn(f64, f64) -> (f64, f64)) -> Outline {
        let segments = outline
            .segments
            .iter()
            .map(|segment| match *segment {
                Segment::MoveTo { x, y } => {
                    let (x, y) = point(x, y);
                    Segment::MoveTo { x, y }
                }
                Segment::LineTo { x, y } => {
                    let (x, y) = point(x, y);
                    Segment::LineTo { x, y }
                }
                Segment::QuadTo { cx, cy, x, y } => {
                    let ((cx, cy), (x, y)) = (point(cx, cy), point(x, y));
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
                    let ((c1x, c1y), (c2x, c2y), (x, y)) =
                        (point(c1x, c1y), point(c2x, c2y), point(x, y));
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
            .collect();
        Outline { segments }
    }

    /// `outline` as a CFF conversion of it writes it: each quadratic raised
    /// to the cubic it is (`c1 = p0 + 2/3 (q - p0)`, `c2 = p1 + 2/3 (q - p1)`),
    /// every point rounded to a whole unit as a charstring holds it.
    fn as_cff(outline: &Outline) -> Outline {
        let mut pen = (0.0, 0.0);
        let mut start = (0.0, 0.0);
        let mut segments = Vec::with_capacity(outline.segments.len());
        for segment in &outline.segments {
            let segment = match *segment {
                Segment::QuadTo { cx, cy, x, y } => {
                    let third = |a: f64, q: f64| (a + 2.0 * (q - a) / 3.0).round();
                    Segment::CurveTo {
                        c1x: third(pen.0, cx),
                        c1y: third(pen.1, cy),
                        c2x: third(x, cx),
                        c2y: third(y, cy),
                        x: x.round(),
                        y: y.round(),
                    }
                }
                other => other,
            };
            match segment {
                Segment::MoveTo { x, y } => {
                    pen = (x, y);
                    start = pen;
                }
                Segment::LineTo { x, y } | Segment::CurveTo { x, y, .. } => pen = (x, y),
                Segment::Close => pen = start,
                Segment::QuadTo { .. } => {}
            }
            segments.push(segment);
        }
        Outline { segments }
    }

    /// **One design is one glyph at any units per em, side bearing or
    /// format** (FT-35.2): each of a dozen glyphs of the committed face —
    /// curves, counters, a descender, a diacritic — scaled to 1 000 units an
    /// em and rounded, moved by a side bearing either way, and written as
    /// CFF from its TrueType outline, is one glyph with itself as read.
    #[test]
    fn one_design_at_any_units_per_em_side_bearing_or_format_is_one_glyph() {
        let sfnt = Sfnt::parse(SANS).expect("the committed face parses");
        let upem = f64::from(sfnt.units_per_em);
        assert_eq!(upem, 2048.0);
        for ch in [
            'a', 'g', 'O', 'R', 'S', '8', '&', '@', '\u{E9}', 'Q', '%', 'w',
        ] {
            let glyph = sfnt.glyph_for_char(ch).expect("the face draws it");
            let outline = glyf::outline(&sfnt, glyph).expect("an outline");
            let form = GlyphForm::of(&outline, upem).expect("it draws");
            let variants = [
                (
                    "at 1 000 units an em",
                    mapped(&outline, |x, y| {
                        ((x * 1000.0 / upem).round(), (y * 1000.0 / upem).round())
                    }),
                    1000.0,
                ),
                ("moved right", mapped(&outline, |x, y| (x + 57.0, y)), upem),
                ("moved left", mapped(&outline, |x, y| (x - 40.0, y)), upem),
                ("as CFF", as_cff(&outline), upem),
            ];
            for (what, variant, units) in variants {
                let other = GlyphForm::of(&variant, units).expect("it draws");
                assert!(
                    form.is_one_glyph(&other),
                    "{ch:?} {what}: {} ems and {} cells apart",
                    form.box_difference(&other),
                    form.cell_difference(&other)
                );
            }
        }
    }

    /// A rectangle from `(x, 0)` `width` wide and `height` high, in units
    /// of 1 000 an em.
    fn stem(x: f64, width: f64, height: f64) -> Outline {
        Outline {
            segments: vec![
                Segment::MoveTo { x, y: 0.0 },
                Segment::LineTo {
                    x: x + width,
                    y: 0.0,
                },
                Segment::LineTo {
                    x: x + width,
                    y: height,
                },
                Segment::LineTo { x, y: height },
                Segment::Close,
            ],
        }
    }

    /// **A near miss is not a match** (FT-35.2): an `l` and an `I` of one
    /// stem, at an ascender's height and a capital's 0.015 em lower, stay
    /// two glyphs; the `l` drawn again 0.003 em taller and at another side
    /// bearing is matched to the `l`; and a glyph standing between them,
    /// within the thresholds of both, is refused as ambiguous, as nothing is
    /// matched far from both.
    #[test]
    fn a_near_miss_is_not_a_match() {
        let form = |outline: &Outline| GlyphForm::of(outline, 1000.0).expect("it draws");
        let ell = form(&stem(60.0, 90.0, 730.0));
        let eye = form(&stem(80.0, 90.0, 715.0));
        assert!(!ell.is_one_glyph(&eye), "an l and an I are two");
        let known = [(&ell, 'l'), (&eye, 'I')];
        let twin = form(&stem(25.0, 90.0, 733.0));
        assert_eq!(nearest(&twin, known), FormMatch::Matched('l'));
        let between = form(&stem(0.0, 90.0, 722.0));
        assert!(between.is_one_glyph(&ell) && between.is_one_glyph(&eye));
        assert_eq!(nearest(&between, known), FormMatch::Ambiguous);
        let far = form(&stem(0.0, 300.0, 500.0));
        assert_eq!(nearest(&far, known), FormMatch::Unmatched);
        // Two known forms standing for one thing are no ambiguity.
        assert_eq!(
            nearest(&between, [(&ell, 'l'), (&eye, 'l')]),
            FormMatch::Matched('l')
        );
    }

    /// **The form is the outline's, however it is drawn** (FT-35.2): a ring
    /// drawn in either direction, starting anywhere and its contours in
    /// either order is one form, its counter empty and its rim filled; and an
    /// outline that draws nothing, or a units per em that is no positive
    /// number, has none.
    #[test]
    fn contour_order_start_and_direction_move_nothing() {
        let square = |x0: f64, y0: f64, x1: f64, y1: f64, clockwise: bool| {
            let mut points = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
            if clockwise {
                points.reverse();
            }
            let mut segments = vec![Segment::MoveTo {
                x: points[0].0,
                y: points[0].1,
            }];
            segments.extend(points[1..].iter().map(|&(x, y)| Segment::LineTo { x, y }));
            segments.push(Segment::Close);
            segments
        };
        let ring = |outer_first: bool, clockwise: bool| {
            let outer = square(0.0, 0.0, 800.0, 800.0, clockwise);
            let inner = square(200.0, 200.0, 600.0, 600.0, !clockwise);
            let segments = if outer_first {
                [outer, inner].concat()
            } else {
                [inner, outer].concat()
            };
            GlyphForm::of(&Outline { segments }, 1000.0).expect("it draws")
        };
        let form = ring(true, false);
        for (outer_first, clockwise) in [(false, false), (true, true), (false, true)] {
            assert_eq!(ring(outer_first, clockwise), form);
        }
        assert_eq!((form.width(), form.bottom(), form.top()), (0.8, 0.0, 0.8));
        let rows = form.rows();
        assert_eq!(rows[0], u16::MAX, "the rim's bottom row");
        assert_eq!(rows[8], 0b1111_0000_0000_1111, "the counter's middle");
        assert_eq!(GlyphForm::of(&Outline::default(), 1000.0), None);
        assert_eq!(GlyphForm::of(&stem(0.0, 0.0, 700.0), 1000.0), None);
        assert_eq!(GlyphForm::of(&stem(0.0, 90.0, 700.0), 0.0), None);
        assert_eq!(GlyphForm::of(&stem(0.0, 90.0, 700.0), f64::NAN), None);
    }
}
