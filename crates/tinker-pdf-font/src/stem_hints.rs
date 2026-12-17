//! CFF and Type 1 hint application: the fitter the CFF and Type 1 readers
//! feed.
//!
//! Design: `docs/design/hinting.md`, *CFF and Type 1 hint application*. A CFF
//! or Type 1 glyph carries no program: it declares the stems its strokes
//! occupy, its font declares the widths its stems share, and the
//! specifications leave the moving of the outline at a device size to the
//! rasterizer. [`fit`] moves a glyph's points onto the pixel grid by the
//! design's rule table, each rule cited here by its name there: S4 to S12
//! for the stems, R3 and R4 for the regions, I1 and I2 for the points. A rule
//! the table marks *Stated* is the specifications' — *Adobe Type 1 Font
//! Format*, the Type 1 supplement, the CFF specification and the Type 2
//! charstring specification, and nothing else (ruling 21) — and one it marks
//! *Engine* is this engine's, where they leave the choice to the rasterizer.
//!
//! Numbers in, numbers out (ruling 8): the readers resolve each format's
//! operators into [`GlyphHints`] and [`FontHints`], and nothing here reads a
//! byte. Every length is in character-space units and `s` is pixels per
//! unit: the request's pixels per em times the glyph's `FontMatrix` scale.
//!
//! The arithmetic is `f64`'s four operations and `floor`. A whole pixel is
//! `floor(v + 1/2)` wherever a rule rounds to one, and a fitted point becomes
//! 26.6, an `i32` counting [`fixed::ONE`]ths of a pixel, rounded half away
//! from zero as [`fixed`] rounds (I2): the points of the per-size outline
//! FT-04b's hinter answers stand on the same 1/64 pixel. No transcendental
//! (ruling 4).
//!
//! Hint data is untrusted (ruling 1). At most [`MAX_STEMS`] stems are read
//! (S4) and twelve snap widths a direction; a stem holding a value that is
//! not finite, or whose ends are out of order, is dropped; and a glyph the
//! fitter cannot fit — `s` not a finite number above zero, no stem left, a
//! point that is not finite or that names no region, a position past 26.6's
//! range — answers `None`, and draws from its outline unhinted.

use crate::hint::fixed;

/// The most stem hints a glyph declares, horizontal and vertical together:
/// the Type 2 charstring specification's limit (Appendix B), which Type 1 is
/// held to as well (S4). A stem past the 96th is dropped.
pub const MAX_STEMS: usize = 96;

/// The most values of `StemSnapH` or `StemSnapV` read: "an array of up to
/// 12 numbers" (*Adobe Type 1 Font Format* 5.9). The values past the twelfth
/// are ignored.
const MAX_STEM_SNAP: usize = 12;

/// A font's standard stem widths: the Private dictionary's entries the
/// fitter reads (a CFF Private DICT's, Table 23, or a Type 1 font's
/// `/Private`), in character-space units.
///
/// The default states nothing: no standard width, and `ForceBold` false, as
/// both specifications default it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontHints {
    /// `StdHW`: the dominant width of horizontal stems.
    pub std_hw: Option<f64>,
    /// `StdVW`: the dominant width of vertical stems.
    pub std_vw: Option<f64>,
    /// `StemSnapH`: the common widths of horizontal stems; the first twelve
    /// are read.
    pub stem_snap_h: Vec<f64>,
    /// `StemSnapV`: the common widths of vertical stems; the first twelve
    /// are read.
    pub stem_snap_v: Vec<f64>,
    /// `ForceBold`: a stem a pixel wide that is wider than a pixel at the
    /// size is drawn two (S8).
    pub force_bold: bool,
}

/// Which of a stem hint's two numbers are edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StemKind {
    /// A stem: both ends are edges.
    Stem,
    /// A Type 2 edge hint of width −20: one edge, a horizontal hint's top or
    /// a vertical one's right, at [`Stem::high`]; `low` is no edge (S2, S11).
    TopEdge,
    /// A Type 2 edge hint of width −21: one edge, a horizontal hint's bottom
    /// or a vertical one's left, at [`Stem::low`]; `high` is no edge (S2,
    /// S11).
    BottomEdge,
}

/// One stem hint: a range a stroke occupies across one axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stem {
    /// A vertical stem (`vstem`), an `x` range; otherwise a horizontal one
    /// (`hstem`), a `y` range.
    pub vertical: bool,
    /// The range's lower end, its left for a vertical stem, absolute in
    /// character space: the reader resolves a Type 1 hint's side bearing and
    /// a Type 2 hint's relative pairs (S1).
    pub low: f64,
    /// The range's upper end, its right for a vertical stem, at or above
    /// `low`.
    pub high: f64,
    /// Which ends are edges.
    pub kind: StemKind,
}

/// A hint-mask region: the stems in force for the points emitted while it
/// was, as a Type 2 `hintmask` or a Type 1 hint replacement leaves them (R2,
/// R4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Region {
    /// Bit `i`, the value `1 << i`, set where [`GlyphHints::stems`]`[i]` is
    /// active; the bits past [`MAX_STEMS`] name no stem.
    pub stems: u128,
}

/// A glyph's hints, as its reader resolved them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlyphHints {
    /// The stems in declaration order; those past [`MAX_STEMS`] are dropped
    /// (S4).
    pub stems: Vec<Stem>,
    /// The regions, which each point [`fit`] is given names by index. With
    /// none, every stem is active for every point (R3).
    pub regions: Vec<Region>,
}

/// Fits a glyph's points to the pixel grid at `s` pixels per
/// character-space unit.
///
/// `points` is every point of the glyph's outline — on and off the curve, in
/// the order its interpreter emitted them, in character space about the
/// glyph's origin — each with the index of the region in force when it was
/// emitted (R4). Each region is fitted apart with its own active stems: each
/// stem's width snapped to the nearest standard width within half a pixel
/// (S6), made a whole number of pixels and at least one (S7), thickened by
/// `ForceBold` (S8), and placed by its centre (S9); an edge hint's one edge
/// on the nearest whole pixel (S11); a stem overlapping one kept before it
/// dropped from the region (S5); and the fitted edges held in their design
/// order (S12). Every point is then mapped between its region's fitted edges
/// on each axis (I1) and rounded to 1/64 pixel (I2).
///
/// The answer is each point's position in pixels about the glyph's origin,
/// in 26.6, in the order given, or `None` for a glyph the fitter cannot fit.
#[must_use]
pub fn fit(
    points: &[(f64, f64, usize)],
    hints: &GlyphHints,
    font: &FontHints,
    s: f64,
) -> Option<Vec<(i32, i32)>> {
    if !(s.is_finite() && s > 0.0) {
        return None;
    }
    let stems = Stems::new(hints, font, s)?;
    let mut fitted = Vec::with_capacity(points.len());
    // The region fitted last, by the stems it holds: a region holding the
    // stems of the one before fits as that one did, so it is not fitted
    // again.
    let mut current: Option<(u128, Axis, Axis)> = None;
    for &(x, y, region) in points {
        if !(x.is_finite() && y.is_finite()) {
            return None;
        }
        let active = if hints.regions.is_empty() {
            stems.all
        } else {
            hints.regions.get(region)?.stems & stems.all
        };
        let (x_axis, y_axis) = match current {
            Some((held, ref x_axis, ref y_axis)) if held == active => (x_axis, y_axis),
            _ => {
                let region = (
                    active,
                    stems.axis(active, true, s)?,
                    stems.axis(active, false, s)?,
                );
                let (_, x_axis, y_axis) = current.insert(region);
                (&*x_axis, &*y_axis)
            }
        };
        fitted.push((to_fixed(x_axis.map(x, s))?, to_fixed(y_axis.map(y, s))?));
    }
    Some(fitted)
}

/// A stem the fitter reads, with its width fitted at the size.
#[derive(Clone, Copy, Debug)]
struct Read {
    stem: Stem,
    /// Its width in whole pixels (S6 to S8), which an edge hint does not
    /// read.
    pixels: f64,
}

/// The glyph's stems after the bounds: the first [`MAX_STEMS`], each one
/// holding a value that is not finite, or whose ends are out of order,
/// dropped.
struct Stems {
    /// By declaration index; `None` where dropped.
    read: Vec<Option<Read>>,
    /// Bit `i` set where `read[i]` is a stem.
    all: u128,
}

impl Stems {
    /// The stems `hints` declares, or `None` where none is left.
    fn new(hints: &GlyphHints, font: &FontHints, s: f64) -> Option<Stems> {
        let mut all = 0u128;
        let read: Vec<Option<Read>> = hints
            .stems
            .iter()
            .take(MAX_STEMS)
            .enumerate()
            .map(|(i, &stem)| {
                if !(stem.low.is_finite() && stem.high.is_finite() && stem.low <= stem.high) {
                    return None;
                }
                all |= 1 << i;
                Some(Read {
                    stem,
                    pixels: width(&stem, font, s),
                })
            })
            .collect();
        (all != 0).then_some(Stems { read, all })
    }

    /// The edges `active`'s stems across one axis are fitted to: the
    /// vertical stems' along `x`, or the horizontal stems' along `y`. `None`
    /// where an edge lands on no finite position.
    fn axis(&self, active: u128, vertical: bool, s: f64) -> Option<Axis> {
        // S5: the ranges of some width kept so far, in ascending order, no
        // two sharing more than an end. A range of no width shares no more
        // than an end with any, so it is kept and held by none.
        let mut kept: Vec<(f64, f64)> = Vec::new();
        let mut edges: Vec<(f64, f64)> = Vec::new();
        for (i, read) in self.read.iter().enumerate() {
            let Some(Read { stem, pixels }) = *read else {
                continue;
            };
            if active & (1 << i) == 0 || stem.vertical != vertical {
                continue;
            }
            if stem.low < stem.high {
                // The first kept range reaching above this one's low end
                // overlaps it where it starts below its high end; the ranges
                // after that one start higher still.
                let at = kept.partition_point(|&(_, high)| high <= stem.low);
                if kept.get(at).is_some_and(|&(low, _)| low < stem.high) {
                    continue;
                }
                kept.insert(at, (stem.low, stem.high));
            }
            match stem.kind {
                StemKind::Stem => {
                    // S9: the lower edge where the centre stands nearest its
                    // own, the upper edge its fitted width above.
                    let centre = (stem.low + stem.high) / 2.0 * s;
                    let lower = whole(centre - pixels / 2.0);
                    edges.push((stem.low, lower));
                    edges.push((stem.high, lower + pixels));
                }
                // S11: one edge, on the nearest whole pixel.
                StemKind::TopEdge => edges.push((stem.high, whole(stem.high * s))),
                StemKind::BottomEdge => edges.push((stem.low, whole(stem.low * s))),
            }
        }
        if edges.iter().any(|&(_, fitted)| !fitted.is_finite()) {
            return None;
        }
        // S12: in design order, an edge fitted above the next one is held at
        // it. Edges at one design position are taken lowest first, so a point
        // there goes where the lowest went (I1).
        edges.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        for i in (1..edges.len()).rev() {
            let next = edges[i].1;
            if edges[i - 1].1 > next {
                edges[i - 1].1 = next;
            }
        }
        Some(Axis { edges })
    }
}

/// One axis of a fitted region: each edge's design position and the whole
/// pixel it was fitted to, in design order, the pixels never descending.
#[derive(Debug)]
struct Axis {
    edges: Vec<(f64, f64)>,
}

impl Axis {
    /// I1: where a point at design position `v` goes, in pixels.
    ///
    /// At an edge's design position it goes where the edge went; between two
    /// edges it moves linearly by its position between theirs; beyond the
    /// outermost edge it moves as that edge moved; and with no edge it is
    /// scaled and not moved.
    fn map(&self, v: f64, s: f64) -> f64 {
        let at = self.edges.partition_point(|&(design, _)| design < v);
        let below = at.checked_sub(1).and_then(|i| self.edges.get(i));
        match (below, self.edges.get(at)) {
            (_, Some(&(design, fitted))) if design == v => fitted,
            (Some(&(d0, f0)), Some(&(d1, f1))) => f0 + (v - d0) * (f1 - f0) / (d1 - d0),
            (Some(&(design, fitted)), None) | (None, Some(&(design, fitted))) => {
                fitted + (v - design) * s
            }
            (None, None) => v * s,
        }
    }
}

/// A stem's width at the size in whole pixels: snapped (S6), rounded and at
/// least one (S7), and thickened by `ForceBold` (S8). An edge hint has no
/// width, and its answer is read by nothing.
fn width(stem: &Stem, font: &FontHints, s: f64) -> f64 {
    let (standard, snap) = if stem.vertical {
        (font.std_vw, &font.stem_snap_v)
    } else {
        (font.std_hw, &font.stem_snap_h)
    };
    let declared = stem.high - stem.low;
    // S6: the nearest standard width, the smaller of two as near, taken
    // where it is less than half a pixel from the stem's. One that is not a
    // finite number above zero is passed over.
    let nearest = standard
        .into_iter()
        .chain(snap.iter().take(MAX_STEM_SNAP).copied())
        .filter(|&candidate| candidate.is_finite() && candidate > 0.0)
        .fold(None, |best: Option<f64>, candidate| match best {
            Some(best)
                if (best - declared).abs() < (candidate - declared).abs()
                    || ((best - declared).abs() == (candidate - declared).abs()
                        && best <= candidate) =>
            {
                Some(best)
            }
            _ => Some(candidate),
        });
    let w = match nearest {
        Some(standard) if (standard - declared).abs() * s < 0.5 => standard,
        _ => declared,
    };
    // S7: a whole number of pixels, and at least one.
    let pixels = whole(w * s).max(1.0);
    // S8: `ForceBold` draws two where S7 makes one of a stem wider than a
    // pixel at the size.
    if font.force_bold && pixels < 2.0 && w * s > 1.0 {
        2.0
    } else {
        pixels
    }
}

/// The whole pixel nearest `v`, a half up: `floor(v + 1/2)`.
fn whole(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// I2: `pixels` in 26.6, rounded half away from zero as [`fixed`] rounds;
/// `None` past an `i32`.
fn to_fixed(pixels: f64) -> Option<i32> {
    let units = (pixels * f64::from(fixed::ONE)).round();
    // A NaN fails both comparisons.
    (units >= f64::from(i32::MIN) && units <= f64::from(i32::MAX)).then_some(units as i32)
}

#[cfg(test)]
mod tests;
