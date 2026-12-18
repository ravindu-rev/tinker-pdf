//! CFF and Type 1 hint application: the fitter the CFF and Type 1 readers
//! feed.
//!
//! Design: `docs/design/hinting.md`, *CFF and Type 1 hint application*. A CFF
//! or Type 1 glyph carries no program: it declares the stems its strokes
//! occupy, its font declares alignment zones and the widths its stems share,
//! and the specifications leave the moving of the outline at a device size to
//! the rasterizer. [`fit`] moves a glyph's points onto the pixel grid by the
//! design's rule table, each rule cited here by its name there: Z1 to Z9 for
//! the zones, S3 to S12 for the stems, R3 and R4 for the regions, C1 to C7
//! for the counters, I1 and I2 for the points. A rule the table marks
//! *Stated* is the specifications' —
//! *Adobe Type 1 Font Format*, the Type 1 supplement, the CFF specification
//! and the Type 2 charstring specification, and nothing else (ruling 21) —
//! and one it marks *Engine* is this engine's, where they leave the choice to
//! the rasterizer.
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
//! (S4), [`MAX_COUNTER_GROUPS`] counter groups, twelve snap widths a
//! direction, and seven pairs of `BlueValues` and `FamilyBlues` and five of
//! the others (Z1); a stem or a zone holding a value that is not finite, or
//! whose ends are out of order, is dropped (Z2); a counter group's span moves
//! by at most a pixel a counter (C7), so no group's fit outgrows its stems;
//! and a glyph the fitter cannot fit — `s` not a finite number above zero, no
//! stem left, a point that is not finite or that names no region, a position
//! past 26.6's range — answers `None`, and draws from its outline unhinted.

use crate::hint::fixed;
use crate::outline::{Outline, Segment};

/// The most stem hints a glyph declares, horizontal and vertical together:
/// the Type 2 charstring specification's limit (Appendix B), which Type 1 is
/// held to as well (S4). A stem past the 96th is dropped.
pub const MAX_STEMS: usize = 96;

/// The most counter groups a glyph's hints are read with (the design's
/// *Failure*): a group past the 96th is dropped.
pub const MAX_COUNTER_GROUPS: usize = 96;

/// The most values of `StemSnapH` or `StemSnapV` read: "an array of up to
/// 12 numbers" (*Adobe Type 1 Font Format* 5.9). The values past the twelfth
/// are ignored.
const MAX_STEM_SNAP: usize = 12;

/// The most pairs of `BlueValues` or `FamilyBlues` read: seven (Z1).
const MAX_BLUE_PAIRS: usize = 7;

/// The most pairs of `OtherBlues` or `FamilyOtherBlues` read: five (Z1).
const MAX_OTHER_BLUE_PAIRS: usize = 5;

/// A font's hint values: the entries of its Private dictionary the fitter
/// reads (a CFF Private DICT's, Table 23, or a Type 1 font's `/Private`), in
/// character-space units.
///
/// The default states no zone and no standard width, and holds the
/// specifications' defaults for the rest — `BlueScale` 0.039625, `BlueShift`
/// 7, `BlueFuzz` 1, `ForceBold` false, `LanguageGroup` 0 and
/// `ExpansionFactor` 0.06 — so a reader starts from it and sets what its font
/// states.
#[derive(Clone, Debug, PartialEq)]
pub struct FontHints {
    /// `BlueValues`, in pairs: the first a bottom zone, its baseline
    /// overshoot position then its baseline, and each later one a top zone,
    /// its flat position then its overshoot position (Z1). The first seven
    /// pairs are read. A CFF reader gives its delta array's running sums.
    pub blue_values: Vec<f64>,
    /// `OtherBlues`: bottom zones, read as `BlueValues`' first pair is; the
    /// first five pairs are read.
    pub other_blues: Vec<f64>,
    /// `FamilyBlues`: the family's `BlueValues`, read alike. Its zone at the
    /// index of one of `BlueValues` replaces that zone at a size where their
    /// flat positions are less than a pixel apart (Z9).
    pub family_blues: Vec<f64>,
    /// `FamilyOtherBlues`: the family's `OtherBlues`, read alike and
    /// replacing them alike.
    pub family_other_blues: Vec<f64>,
    /// `BlueScale`: at sizes below this many pixels per unit, overshoot is
    /// suppressed (Z5, Z6).
    pub blue_scale: f64,
    /// `BlueShift`: in units, the distance beyond a zone's flat position at
    /// which an edge overshoots at any size the overshoot is not suppressed
    /// at (Z7).
    pub blue_shift: f64,
    /// `BlueFuzz`: in units, how far outside a zone it still captures an
    /// edge (Z4). One that is not a finite number at least zero widens
    /// nothing.
    pub blue_fuzz: f64,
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
    /// `LanguageGroup`: 1 for Chinese, Japanese and Korean, under which every
    /// counter group is fitted; 0, and any other value, for the rest, under
    /// which only a stem-three group is (C1, C3). A reader keeps the value
    /// its font states where it is a whole number from 0 to 255, and 0
    /// otherwise.
    pub language_group: u8,
    /// `ExpansionFactor`: how far, as a part of its design span, a counter
    /// group's span may grow or shrink under `LanguageGroup` 1 (C6, C7). One
    /// that is not a finite number at least zero lets no span move.
    pub expansion_factor: f64,
}

impl Default for FontHints {
    fn default() -> FontHints {
        FontHints {
            blue_values: Vec::new(),
            other_blues: Vec::new(),
            family_blues: Vec::new(),
            family_other_blues: Vec::new(),
            // T1 5.6 and Table 23: one unit at 9.51 points and 300 dpi.
            blue_scale: 0.039625,
            blue_shift: 7.0,
            blue_fuzz: 1.0,
            std_hw: None,
            std_vw: None,
            stem_snap_h: Vec::new(),
            stem_snap_v: Vec::new(),
            force_bold: false,
            language_group: 0,
            // T1 5.14 and Table 23: "a ± 6% change".
            expansion_factor: 0.06,
        }
    }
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
    /// A Type 1 `hstem` 20 or 21 units high, the form a ghost stem takes
    /// (S3): a top edge hint where a top zone captures its top, else a bottom
    /// edge hint where a bottom zone captures its bottom, else a stem.
    Ghost,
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

/// Where a counter group was declared (C2), which decides whether
/// `LanguageGroup` 0 fits it (C3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CounterSource {
    /// A Type 1 `hstem3` or `vstem3`: a stem-three group.
    Stem3,
    /// A Type 2 `cntrmask`: a stem-three group where it names exactly three
    /// stems of a direction, which "can be used in place of" `hstem3` and
    /// `vstem3`.
    Mask,
    /// The Type 1 supplement's counter-control othersubrs, 12 and 13.
    Othersubr,
}

/// A counter group (C2): stems whose counters, the white between each and
/// the next, are fitted together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CounterGroup {
    /// Bit `i`, the value `1 << i`, set where [`GlyphHints::stems`]`[i]` is
    /// one of the group's stems; the bits past the stems name none. The
    /// group's stems of each direction are fitted as one group of that
    /// direction, in declaration order.
    pub stems: u128,
    /// Where it was declared.
    pub source: CounterSource,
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
    /// The counter groups in priority order, the first the last to collapse
    /// (C5); those past [`MAX_COUNTER_GROUPS`] are dropped.
    pub counters: Vec<CounterGroup>,
}

/// Fits a glyph's points to the pixel grid at `s` pixels per
/// character-space unit.
///
/// `points` is every point of the glyph's outline — on and off the curve, in
/// the order its interpreter emitted them, in character space about the
/// glyph's origin — each with the index of the region in force when it was
/// emitted (R4).
///
/// The font's alignment zones are read at the size (Z1, Z2), each the font's
/// or its family's where their flat positions are less than a pixel apart
/// (Z9). A horizontal stem's top edge is captured by a top zone and its
/// bottom edge by a bottom zone, within the zone or `BlueFuzz` outside it
/// (Z3, Z4), and placed at the zone's flat position where overshoot is
/// suppressed (Z5, Z6) or beyond it where the edge overshoots (Z7, Z8); a
/// Type 1 ghost stem is the edge a zone captures (S3).
///
/// Each stem's width is snapped to the nearest standard width within half a
/// pixel (S6), made a whole number of pixels and at least one (S7) and
/// thickened by `ForceBold` (S8); the stem is placed by its captured edges
/// (S10) or else by its centre (S9), and an edge hint's one edge by its zone
/// or on the nearest whole pixel (S11).
///
/// The counter groups `LanguageGroup` fits (C1, C3) are fitted once a glyph,
/// in priority order (C5): a group's first stem stands where S9 or S10 put
/// it and each next one follows at its counter, the white its span leaves
/// shared in proportion to the counters' design widths, the span moved where
/// that makes counters of one design width one number of pixels, within
/// `ExpansionFactor` (C4, C6, C7); a stem a higher group placed keeps its
/// place.
///
/// Each region is fitted apart with its own active stems: a stem overlapping
/// one kept before it is dropped from the region (S5), the stems of each
/// group the region holds whole stand where the group placed them (C7), and
/// the fitted edges are held in their design order (S12). Every point is
/// then mapped between its region's fitted edges on each axis (I1) and
/// rounded to 1/64 pixel (I2).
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
    let zones = Zones::new(font, s);
    let stems = Stems::new(hints, font, &zones, s)?;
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
                let region = (active, stems.axis(active, true), stems.axis(active, false));
                let (_, x_axis, y_axis) = current.insert(region);
                (&*x_axis, &*y_axis)
            }
        };
        fitted.push((to_fixed(x_axis.map(x, s))?, to_fixed(y_axis.map(y, s))?));
    }
    Some(fitted)
}

/// An outline a reader drew fitted at `s` pixels per character-space unit:
/// each of its segments' points, on and off the curve, handed to [`fit`] with
/// the region `regions` names for that segment, one entry a segment, and put
/// back in pixels about the glyph's origin, each on 1/64 pixel.
///
/// `None` where [`fit`] answers `None`, and where `regions` does not hold
/// one entry a segment.
pub(crate) fn fit_outline(
    outline: &Outline,
    regions: &[usize],
    hints: &GlyphHints,
    font: &FontHints,
    s: f64,
) -> Option<Outline> {
    if regions.len() != outline.segments.len() {
        return None;
    }
    let mut points = Vec::with_capacity(outline.segments.len() * 3);
    for (segment, &region) in outline.segments.iter().zip(regions) {
        match *segment {
            Segment::MoveTo { x, y } | Segment::LineTo { x, y } => points.push((x, y, region)),
            Segment::QuadTo { cx, cy, x, y } => {
                points.extend([(cx, cy, region), (x, y, region)]);
            }
            Segment::CurveTo {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => points.extend([(c1x, c1y, region), (c2x, c2y, region), (x, y, region)]),
            Segment::Close => {}
        }
    }
    let fitted = fit(&points, hints, font, s)?;
    let one = f64::from(fixed::ONE);
    let mut at = fitted
        .into_iter()
        .map(|(x, y)| (f64::from(x) / one, f64::from(y) / one));
    let mut out = Outline::default();
    for segment in &outline.segments {
        let segment = match segment {
            Segment::MoveTo { .. } => {
                let (x, y) = at.next()?;
                Segment::MoveTo { x, y }
            }
            Segment::LineTo { .. } => {
                let (x, y) = at.next()?;
                Segment::LineTo { x, y }
            }
            Segment::QuadTo { .. } => {
                let ((cx, cy), (x, y)) = (at.next()?, at.next()?);
                Segment::QuadTo { cx, cy, x, y }
            }
            Segment::CurveTo { .. } => {
                let ((c1x, c1y), (c2x, c2y), (x, y)) = (at.next()?, at.next()?, at.next()?);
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
        };
        out.push(segment);
    }
    Some(out)
}

/// An alignment zone in use at a size.
#[derive(Clone, Copy, Debug)]
struct Zone {
    /// Its lower value, in character space.
    low: f64,
    /// Its upper value.
    high: f64,
    /// A top zone, which captures top edges and overshoots upward; else a
    /// bottom zone (Z1, Z3).
    top: bool,
}

impl Zone {
    /// Z2: a top zone's lower value, a bottom zone's upper.
    fn flat(&self) -> f64 {
        if self.top {
            self.low
        } else {
            self.high
        }
    }
}

/// The alignment zones at a size, and how they place what they capture.
struct Zones {
    /// In reading order, `BlueValues`' then `OtherBlues`', each the font's
    /// zone or its family's in its place (Z9).
    zones: Vec<Zone>,
    /// `BlueFuzz`, or zero where it is not a finite number at least zero.
    fuzz: f64,
    /// `BlueShift`.
    shift: f64,
    /// Whether overshoot is suppressed at the size (Z5, Z6).
    suppressed: bool,
}

impl Zones {
    /// The zones `font` states, as they stand at `s`.
    fn new(font: &FontHints, s: f64) -> Zones {
        let mut zones = Vec::with_capacity(MAX_BLUE_PAIRS + MAX_OTHER_BLUE_PAIRS);
        // Z1: `BlueValues`' first pair is a bottom zone and the rest top
        // zones; `OtherBlues`' are bottom zones.
        zones_of(
            &font.blue_values,
            &font.family_blues,
            MAX_BLUE_PAIRS,
            |index| index > 0,
            s,
            &mut zones,
        );
        zones_of(
            &font.other_blues,
            &font.family_other_blues,
            MAX_OTHER_BLUE_PAIRS,
            |_| false,
            s,
            &mut zones,
        );
        let fuzz = if font.blue_fuzz.is_finite() && font.blue_fuzz >= 0.0 {
            font.blue_fuzz
        } else {
            0.0
        };
        // Z5, and Z6: where `BlueScale` times the height of the tallest zone
        // in use is 1 or more, suppression also needs `s` below one over
        // that height.
        let tallest = zones
            .iter()
            .map(|zone| zone.high - zone.low)
            .fold(0.0, f64::max);
        let suppressed =
            s < font.blue_scale && (font.blue_scale * tallest < 1.0 || s < 1.0 / tallest);
        Zones {
            zones,
            fuzz,
            shift: font.blue_shift,
            suppressed,
        }
    }

    /// Z4: the first zone in reading order of the side `top` names that
    /// holds `edge`, or holds it within `BlueFuzz`.
    fn capture(&self, edge: f64, top: bool) -> Option<&Zone> {
        self.zones.iter().find(|zone| {
            zone.top == top && zone.low - self.fuzz <= edge && edge <= zone.high + self.fuzz
        })
    }

    /// Z5 to Z8: the whole pixel an edge at `edge` that `zone` captured is
    /// placed on.
    fn place(&self, zone: &Zone, edge: f64, s: f64) -> f64 {
        let flat = whole(zone.flat() * s);
        if self.suppressed {
            return flat;
        }
        // Z7: how far the edge stands beyond the flat position, outward; an
        // edge on the zone's flat side stands at none.
        let beyond = if zone.top {
            edge - zone.flat()
        } else {
            zone.flat() - edge
        };
        if beyond > 0.0 && (beyond >= self.shift || beyond * s >= 0.5) {
            // Z8: outward by its own pixels, at least one.
            let out = whole(beyond * s).max(1.0);
            if zone.top {
                flat + out
            } else {
                flat - out
            }
        } else {
            flat
        }
    }
}

/// The zones of `own` and of its family's array `family`, read to `most`
/// pairs, into `zones`: each pair `own` states, or `family`'s pair at its
/// index where their flat positions are less than a pixel apart at `s`
/// (Z9). `top` says which indices are top zones.
fn zones_of(
    own: &[f64],
    family: &[f64],
    most: usize,
    top: fn(usize) -> bool,
    s: f64,
    zones: &mut Vec<Zone>,
) {
    let family: Vec<Option<(f64, f64)>> = pairs(family, most).collect();
    for (index, pair) in pairs(own, most).enumerate() {
        let Some((low, high)) = pair else {
            continue;
        };
        let top = top(index);
        let own = Zone { low, high, top };
        let zone = match family.get(index).copied().flatten() {
            Some((low, high)) => {
                let theirs = Zone { low, high, top };
                if ((theirs.flat() - own.flat()) * s).abs() < 1.0 {
                    theirs
                } else {
                    own
                }
            }
            None => own,
        };
        zones.push(zone);
    }
}

/// Z2: the first `most` pairs of `values`, an odd last value ignored; a pair
/// holding a value that is not finite, or whose first value exceeds its
/// second, is `None` and keeps its index.
fn pairs(values: &[f64], most: usize) -> impl Iterator<Item = Option<(f64, f64)>> + '_ {
    values.chunks_exact(2).take(most).map(|pair| match *pair {
        [low, high] if low.is_finite() && high.is_finite() && low <= high => Some((low, high)),
        _ => None,
    })
}

/// A stem the fitter reads, with its edges fitted at the size.
#[derive(Clone, Copy, Debug)]
struct Read {
    stem: Stem,
    /// Each edge's design position and the whole pixel it was fitted to: a
    /// stem's two, an edge hint's one.
    edges: [Option<(f64, f64)>; 2],
}

/// The glyph's stems after the bounds: the first [`MAX_STEMS`], each one
/// holding a value that is not finite, or whose ends are out of order,
/// dropped.
struct Stems {
    /// By declaration index; `None` where dropped.
    read: Vec<Option<Read>>,
    /// Bit `i` set where `read[i]` is a stem.
    all: u128,
    /// The counter groups fitted, each one direction's stems: whether they
    /// are vertical, and the mask of them (C7).
    groups: Vec<(bool, u128)>,
    /// By declaration index, the whole pixels counter control put a stem's
    /// two edges on, where a fitted group holds it.
    placed: Vec<Option<(f64, f64)>>,
}

impl Stems {
    /// The stems `hints` declares with their edges fitted and its counter
    /// groups fitted, or `None` where no stem is left or an edge lands on no
    /// finite position.
    fn new(hints: &GlyphHints, font: &FontHints, zones: &Zones, s: f64) -> Option<Stems> {
        let mut all = 0u128;
        let mut read = Vec::with_capacity(hints.stems.len().min(MAX_STEMS));
        for (i, &stem) in hints.stems.iter().take(MAX_STEMS).enumerate() {
            if !(stem.low.is_finite() && stem.high.is_finite() && stem.low <= stem.high) {
                read.push(None);
                continue;
            }
            let edges = edges(&stem, font, zones, s);
            if edges
                .iter()
                .flatten()
                .any(|&(_, fitted)| !fitted.is_finite())
            {
                return None;
            }
            all |= 1 << i;
            read.push(Some(Read { stem, edges }));
        }
        if all == 0 {
            return None;
        }
        let mut stems = Stems {
            placed: vec![None; read.len()],
            read,
            all,
            groups: Vec::new(),
        };
        stems.fit_counters(hints, font, s);
        let finite = stems
            .placed
            .iter()
            .flatten()
            .all(|&(lower, upper)| lower.is_finite() && upper.is_finite());
        finite.then_some(stems)
    }

    /// C1 to C7: fits `hints`' counter groups in priority order, each
    /// direction's stems of a group as one group, into [`Stems::placed`],
    /// and keeps those fitted in [`Stems::groups`].
    fn fit_counters(&mut self, hints: &GlyphHints, font: &FontHints, s: f64) {
        // C1: 1, and any other value is 0.
        let every_group = font.language_group == 1;
        let expansion = if font.expansion_factor.is_finite() && font.expansion_factor >= 0.0 {
            font.expansion_factor
        } else {
            0.0
        };
        for group in hints.counters.iter().take(MAX_COUNTER_GROUPS) {
            for vertical in [true, false] {
                let Some(members) = self.members(hints, group.stems, vertical) else {
                    continue;
                };
                // C3: under 0 only a stem-three group.
                let stem3 = match group.source {
                    CounterSource::Stem3 => true,
                    CounterSource::Mask => members.len() == 3,
                    CounterSource::Othersubr => false,
                };
                if !(every_group || stem3) {
                    continue;
                }
                let leeway = if every_group {
                    Leeway::Expansion(expansion)
                } else {
                    Leeway::OnePixel
                };
                self.fit_group(&members, leeway, s);
                let mask = members.iter().fold(0u128, |mask, &(i, _)| mask | 1 << i);
                self.groups.push((vertical, mask));
            }
        }
    }

    /// The stems of a group's `mask` across one axis, in declaration order,
    /// each with its two fitted edges; `None` where they hold fewer than two
    /// stems, a stem that was dropped or that has one edge at the size, or
    /// two that overlap, touch or are out of order, so that a counter of
    /// some design width stands between each and the next (C7).
    fn members(
        &self,
        hints: &GlyphHints,
        mask: u128,
        vertical: bool,
    ) -> Option<Vec<(usize, Read)>> {
        let mut members: Vec<(usize, Read)> = Vec::new();
        for (i, declared) in hints.stems.iter().take(MAX_STEMS).enumerate() {
            if mask & (1 << i) == 0 || declared.vertical != vertical {
                continue;
            }
            let read = (*self.read.get(i)?)?;
            read.edges[1]?;
            if members
                .last()
                .is_some_and(|(_, last)| read.stem.low <= last.stem.high)
            {
                return None;
            }
            members.push((i, read));
        }
        (members.len() >= 2).then_some(members)
    }

    /// C7: places one group's stems, `members`, by their counters, a stem a
    /// higher group placed keeping its place and splitting the group there.
    fn fit_group(&mut self, members: &[(usize, Read)], leeway: Leeway, s: f64) {
        // Each stem's fitted edges, and whether a higher group placed them.
        let edges: Vec<((f64, f64), bool)> = members
            .iter()
            .map(|&(i, read)| match self.placed.get(i).copied().flatten() {
                Some(placed) => (placed, true),
                None => {
                    let lower = read.edges[0].map_or(0.0, |(_, at)| at);
                    let upper = read.edges[1].map_or(0.0, |(_, at)| at);
                    ((lower, upper), false)
                }
            })
            .collect();
        // The runs the placed stems split the group into: each from the
        // group's first stem or a placed one to the next placed one or the
        // group's last.
        let mut start = 0;
        while start + 1 < members.len() {
            let end = (start + 1..members.len())
                .find(|&j| edges[j].1 || j + 1 == members.len())
                .unwrap_or(members.len() - 1);
            let run = &members[start..=end];
            let lower = edges[start].0 .0;
            // The stems' fitted widths and the counters' design widths.
            let widths: Vec<f64> = edges[start..=end]
                .iter()
                .map(|&((lower, upper), _)| upper - lower)
                .collect();
            let designs: Vec<f64> = run
                .windows(2)
                .map(|pair| pair[1].1.stem.low - pair[0].1.stem.high)
                .collect();
            let stems: f64 = widths.iter().sum();
            let counters = if edges[end].1 {
                // Both ends stand: the span is theirs.
                let span = edges[end].0 .1 - lower;
                shared(span - stems, &designs)
            } else {
                let design = run[run.len() - 1].1.stem.high - run[0].1.stem.low;
                spaced(design, stems, &designs, leeway, s)
            };
            let mut at = lower;
            for (j, (&(i, _), width)) in run.iter().zip(&widths).enumerate() {
                if j > 0 {
                    at += counters[j - 1];
                }
                if let Some(slot) = self.placed.get_mut(i) {
                    slot.get_or_insert((at, at + width));
                }
                at += width;
            }
            start = end;
        }
    }

    /// The edges `active`'s stems across one axis are fitted to: the
    /// vertical stems' along `x`, or the horizontal stems' along `y`.
    fn axis(&self, active: u128, vertical: bool) -> Axis {
        // S5: the ranges of some width kept so far, in ascending order, no
        // two sharing more than an end. A range of no width shares no more
        // than an end with any, so it is kept and held by none.
        let mut kept: Vec<(f64, f64)> = Vec::new();
        let mut held = 0u128;
        for (i, read) in self.read.iter().enumerate() {
            let Some(Read { stem, .. }) = *read else {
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
            held |= 1 << i;
        }
        // C7: the stems of each group the region holds whole stand where
        // the group placed them.
        let counted = self
            .groups
            .iter()
            .filter(|&&(axis, mask)| axis == vertical && mask & !held == 0)
            .fold(0u128, |counted, &(_, mask)| counted | mask);
        let mut edges: Vec<(f64, f64)> = Vec::new();
        for (i, read) in self.read.iter().enumerate() {
            let Some(Read { stem, edges: own }) = *read else {
                continue;
            };
            if held & (1 << i) == 0 {
                continue;
            }
            match self.placed.get(i).copied().flatten() {
                Some((lower, upper)) if counted & (1 << i) != 0 => {
                    edges.extend([(stem.low, lower), (stem.high, upper)]);
                }
                _ => edges.extend(own.into_iter().flatten()),
            }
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
        Axis { edges }
    }
}

/// A stem's edges at the size, each its design position and its whole pixel.
fn edges(stem: &Stem, font: &FontHints, zones: &Zones, s: f64) -> [Option<(f64, f64)>; 2] {
    // Z3: only a horizontal stem's edges meet a zone, its top a top zone and
    // its bottom a bottom zone.
    let capture = |edge: f64, top: bool| {
        if stem.vertical {
            None
        } else {
            zones.capture(edge, top)
        }
    };
    // S3: a ghost is the edge a zone captures, else a stem.
    let kind = match stem.kind {
        StemKind::Ghost if capture(stem.high, true).is_some() => StemKind::TopEdge,
        StemKind::Ghost if capture(stem.low, false).is_some() => StemKind::BottomEdge,
        kind => kind,
    };
    // S11: an edge hint is one edge, placed by its zone or on the nearest
    // whole pixel.
    let one = |edge: f64, top: bool| {
        let at = match capture(edge, top) {
            Some(zone) => zones.place(zone, edge, s),
            None => whole(edge * s),
        };
        [Some((edge, at)), None]
    };
    match kind {
        StemKind::TopEdge => one(stem.high, true),
        StemKind::BottomEdge => one(stem.low, false),
        StemKind::Stem | StemKind::Ghost => {
            let pixels = width(stem, font, s);
            let (lower, upper) = match (capture(stem.low, false), capture(stem.high, true)) {
                // S9: the lower edge where the centre stands nearest its own,
                // the upper edge its fitted width above.
                (None, None) => {
                    let centre = (stem.low + stem.high) / 2.0 * s;
                    let lower = whole(centre - pixels / 2.0);
                    (lower, lower + pixels)
                }
                // S10: a captured edge placed by its zone, the other at the
                // fitted width from it; both captured, each by its own, and
                // the bottom moved down to hold a pixel.
                (Some(bottom), None) => {
                    let lower = zones.place(bottom, stem.low, s);
                    (lower, lower + pixels)
                }
                (None, Some(top)) => {
                    let upper = zones.place(top, stem.high, s);
                    (upper - pixels, upper)
                }
                (Some(bottom), Some(top)) => {
                    let upper = zones.place(top, stem.high, s);
                    (zones.place(bottom, stem.low, s).min(upper - 1.0), upper)
                }
            };
            [Some((stem.low, lower)), Some((stem.high, upper))]
        }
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
/// least one (S7), and thickened by `ForceBold` (S8).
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

/// How far a counter group's span may move from where it starts (C7).
#[derive(Clone, Copy, Debug)]
enum Leeway {
    /// `LanguageGroup` 0: by one pixel.
    OnePixel,
    /// `LanguageGroup` 1: to within this part of its design span at the size,
    /// its `ExpansionFactor` (C6).
    Expansion(f64),
}

/// C7: the counters, in whole pixels, of a group run whose last stem moves
/// with them: its stems `stems` pixels wide together, its design span
/// `design` units from its first stem's lower edge to its last stem's upper
/// edge, and its counters `designs` units wide.
///
/// The span starts at `round(design · s)`. Where the white it leaves gives
/// counters of one design width different numbers of pixels ([`shared`]), it
/// grows or shrinks by the fewest pixels that make them one, growing first,
/// within `leeway` and by at most a pixel a counter; where no such span
/// exists it stays.
fn spaced(design: f64, stems: f64, designs: &[f64], leeway: Leeway, s: f64) -> Vec<f64> {
    let span = whole(design * s);
    let at = shared(span - stems, designs);
    // Counters of one design width stand side by side in `order`.
    let mut order: Vec<usize> = (0..designs.len()).collect();
    order.sort_by(|&a, &b| designs[a].total_cmp(&designs[b]).then(a.cmp(&b)));
    let even = |counters: &[f64]| {
        order.windows(2).all(|pair| {
            designs[pair[0]] != designs[pair[1]] || counters[pair[0]] == counters[pair[1]]
        })
    };
    if even(&at) {
        return at;
    }
    let most = match leeway {
        Leeway::OnePixel => 1,
        Leeway::Expansion(_) => designs.len(),
    };
    for step in 1..=most {
        let step = step as f64;
        for moved in [span + step, span - step] {
            if let Leeway::Expansion(factor) = leeway {
                if (moved - design * s).abs() > factor * design * s {
                    continue;
                }
            }
            let counters = shared(moved - stems, designs);
            if even(&counters) {
                return counters;
            }
        }
    }
    at
}

/// C7: `white` whole pixels shared among counters `designs` units wide, each
/// above zero, as whole pixels.
///
/// Each counter takes the floor of its share, `white · design / total`, and
/// the pixels over go one at a time to the largest remainders, the leftmost
/// of equal remainders first. Where the white is fewer pixels than the
/// counters, the narrowest close: a pixel each goes to the widest, the
/// leftmost of equal widths first, and the rest take none.
fn shared(white: f64, designs: &[f64]) -> Vec<f64> {
    let mut counters = vec![0.0; designs.len()];
    if white < designs.len() as f64 {
        let mut widest: Vec<usize> = (0..designs.len()).collect();
        widest.sort_by(|&a, &b| designs[b].total_cmp(&designs[a]).then(a.cmp(&b)));
        let open = white.max(0.0) as usize;
        for &i in widest.iter().take(open) {
            counters[i] = 1.0;
        }
        return counters;
    }
    let total: f64 = designs.iter().sum();
    let mut remainders = Vec::with_capacity(designs.len());
    let mut given = 0.0;
    for (i, (counter, &design)) in counters.iter_mut().zip(designs).enumerate() {
        let share = white * design / total;
        *counter = share.floor();
        given += *counter;
        remainders.push((share - *counter, i));
    }
    remainders.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let over = (white - given).max(0.0) as usize;
    for &(_, i) in remainders.iter().take(over) {
        counters[i] += 1.0;
    }
    counters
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
