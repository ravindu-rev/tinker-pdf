//! The autohinter's analysis (`docs/design/hinting.md`, "An autohinter"): a
//! face that carries no hints measured once from its own outlines — where each
//! writing system's baseline, x-height, capitals, ascenders and descenders
//! stand, and how wide its standard stems are ([`FaceAnalysis`]) — and a
//! glyph's polygon split into segments, its opposite segments paired into
//! stems and its horizontal edges linked to the zones of its writing system
//! they fall in ([`GlyphAnalysis`]).
//!
//! No specification states an autohinter, so every rule and threshold here is
//! this engine's, stated in the design document and held to it by
//! `autohint/tests.rs`, never to another program's output (ruling 13). All of
//! it is in font units, on the outline as the format states it: the
//! [`Outline`] type the hinters answer a size in, a composite's assembled from
//! its components. A direction is decided by multiplication and the winding by
//! cross products, with no angle and no transcendental (ruling 4), and every
//! walk is bounded before it starts — the segments of an outline read, the
//! coordinates a contour may reach, the segments a glyph keeps (ruling 1).

use crate::glyf;
use crate::outline::{self, Outline};
use crate::sfnt::Sfnt;

/// The most segments of an outline a glyph's analysis reads, as many as
/// [`Outline::push`] keeps: an outline holding more is not analysed, and has
/// no segment.
const MAX_OUTLINE_SEGMENTS: usize = 1 << 16;

/// The largest magnitude a coordinate may have, in font units: 2^24. A
/// contour with a coordinate past it, or one that is not a finite number, is
/// passed over, so that every difference, product and sum below is a finite
/// number.
const MAX_COORDINATE: f64 = 16_777_216.0;

/// The most segments a glyph keeps; those found after them are passed over
/// (ruling 1).
pub const MAX_SEGMENTS: usize = 256;

/// An edge of a polygon is horizontal where `SLOPE · |dy| ≤ |dx|`, and
/// vertical where `SLOPE · |dx| ≤ |dy|`: within about four degrees of its
/// axis.
const SLOPE: f64 = 14.0;

/// The last character of the measured writing systems' blocks. No character
/// past it is a reference character, or can be the lowest character of a
/// glyph that one of the systems reaches.
const LAST_MEASURED: char = '\u{1FFF}';

/// A writing system the autohinter measures, by the Unicode blocks its
/// characters are in (`docs/design/hinting.md`, "Face analysis").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum WritingSystem {
    /// U+0000 to U+024F, and U+1E00 to U+1EFF.
    Latin,
    /// U+0370 to U+03FF, and U+1F00 to U+1FFF.
    Greek,
    /// U+0400 to U+052F.
    Cyrillic,
}

impl WritingSystem {
    /// Every writing system measured.
    pub const ALL: [WritingSystem; 3] = [
        WritingSystem::Latin,
        WritingSystem::Greek,
        WritingSystem::Cyrillic,
    ];

    /// The writing system whose blocks hold `c`; `None` for a character of
    /// another script.
    #[must_use]
    pub fn of(c: char) -> Option<WritingSystem> {
        match u32::from(c) {
            0x0000..=0x024F | 0x1E00..=0x1EFF => Some(WritingSystem::Latin),
            0x0370..=0x03FF | 0x1F00..=0x1FFF => Some(WritingSystem::Greek),
            0x0400..=0x052F => Some(WritingSystem::Cyrillic),
            _ => None,
        }
    }

    /// Its reference characters.
    fn references(self) -> &'static References {
        match self {
            WritingSystem::Latin => &LATIN,
            WritingSystem::Greek => &GREEK,
            WritingSystem::Cyrillic => &CYRILLIC,
        }
    }
}

/// Which alignment zone: three that hold tops, two that hold bottoms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ZoneKind {
    /// Where the letters stand: a bottom zone.
    Baseline,
    /// The top of the small letters: a top zone.
    XHeight,
    /// The top of the capitals: a top zone.
    CapHeight,
    /// The top of the ascenders: a top zone.
    Ascender,
    /// The bottom of the descenders: a bottom zone.
    Descender,
}

impl ZoneKind {
    /// Whether the zone holds tops — the x-height, the cap height and the
    /// ascender — rather than bottoms.
    #[must_use]
    pub fn is_top(self) -> bool {
        matches!(
            self,
            ZoneKind::XHeight | ZoneKind::CapHeight | ZoneKind::Ascender
        )
    }
}

/// An alignment zone, in font units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    /// Which zone it is.
    pub kind: ZoneKind,
    /// Its flat position: the median of its flat characters' extremes.
    pub flat: f64,
    /// How far its round characters pass the flat position — above it for a
    /// top zone, below it for a bottom one — and zero for a flat zone.
    pub overshoot: f64,
}

impl Zone {
    /// Where its round characters reach: the flat position moved outward by
    /// the overshoot.
    #[must_use]
    pub fn reach(&self) -> f64 {
        if self.kind.is_top() {
            self.flat + self.overshoot
        } else {
            self.flat - self.overshoot
        }
    }

    /// How far `y` lies outside the zone — the span from its flat position
    /// to where its round characters reach — in font units: zero within it.
    #[must_use]
    pub fn distance(&self, y: f64) -> f64 {
        let (low, high) = if self.kind.is_top() {
            (self.flat, self.reach())
        } else {
            (self.reach(), self.flat)
        };
        if y < low {
            low - y
        } else if y > high {
            y - high
        } else {
            0.0
        }
    }
}

/// The characters a zone is measured from.
struct ZoneReferences {
    kind: ZoneKind,
    /// Those whose extremes give its flat position.
    flat: &'static [char],
    /// Those whose extremes give its overshoot.
    round: &'static [char],
}

/// A writing system's reference characters, as the design's table lists
/// them.
struct References {
    /// Its zones, in [`ZoneKind`]'s order.
    zones: &'static [ZoneReferences],
    /// The characters its standard vertical stem is measured in, in order.
    vertical_stem: &'static [char],
    /// The characters its standard horizontal stem is measured in, in order.
    horizontal_stem: &'static [char],
}

const LATIN: References = References {
    zones: &[
        ZoneReferences {
            kind: ZoneKind::Baseline,
            flat: &['x', 'z', 'H', 'E'],
            round: &['o', 'O'],
        },
        ZoneReferences {
            kind: ZoneKind::XHeight,
            flat: &['x', 'z'],
            round: &['o'],
        },
        ZoneReferences {
            kind: ZoneKind::CapHeight,
            flat: &['H', 'E', 'Z'],
            round: &['O'],
        },
        ZoneReferences {
            kind: ZoneKind::Ascender,
            flat: &['b', 'd', 'h', 'k', 'l'],
            round: &[],
        },
        ZoneReferences {
            kind: ZoneKind::Descender,
            flat: &['p', 'q'],
            round: &[],
        },
    ],
    vertical_stem: &['l', 'I'],
    horizontal_stem: &['z', 'Z'],
};

/// κ, Η, Ε, ο, Ο, π, Ζ, ρ, φ, ι, Ι: escaped, as several are drawn alike with
/// Latin capitals.
const GREEK: References = References {
    zones: &[
        ZoneReferences {
            kind: ZoneKind::Baseline,
            flat: &['\u{03BA}', '\u{0397}', '\u{0395}'],
            round: &['\u{03BF}', '\u{039F}'],
        },
        ZoneReferences {
            kind: ZoneKind::XHeight,
            flat: &['\u{03BA}', '\u{03C0}'],
            round: &['\u{03BF}'],
        },
        ZoneReferences {
            kind: ZoneKind::CapHeight,
            flat: &['\u{0397}', '\u{0395}', '\u{0396}'],
            round: &['\u{039F}'],
        },
        ZoneReferences {
            kind: ZoneKind::Descender,
            flat: &['\u{03C1}', '\u{03C6}'],
            round: &[],
        },
    ],
    vertical_stem: &['\u{03B9}', '\u{0399}'],
    horizontal_stem: &['\u{03C0}', '\u{0395}'],
};

/// х, н, Н, Е, о, О, р, т, Т: escaped, as several are drawn alike with Latin
/// letters.
const CYRILLIC: References = References {
    zones: &[
        ZoneReferences {
            kind: ZoneKind::Baseline,
            flat: &['\u{0445}', '\u{043D}', '\u{041D}', '\u{0415}'],
            round: &['\u{043E}', '\u{041E}'],
        },
        ZoneReferences {
            kind: ZoneKind::XHeight,
            flat: &['\u{0445}', '\u{043D}'],
            round: &['\u{043E}'],
        },
        ZoneReferences {
            kind: ZoneKind::CapHeight,
            flat: &['\u{041D}', '\u{0415}'],
            round: &['\u{041E}'],
        },
        ZoneReferences {
            kind: ZoneKind::Descender,
            flat: &['\u{0440}'],
            round: &[],
        },
    ],
    vertical_stem: &['\u{043D}', '\u{041D}'],
    horizontal_stem: &['\u{0442}', '\u{0422}'],
};

/// What face analysis measures of one writing system.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Metrics {
    /// The zones measured, in [`ZoneKind`]'s order: a zone none of whose flat
    /// characters the face has with an outline is not among them.
    pub zones: Vec<Zone>,
    /// The standard vertical stem's width, in font units: the narrowest
    /// vertical stem glyph analysis finds in the first of the system's
    /// vertical stem characters in which it finds one.
    pub vertical_stem: Option<f64>,
    /// The standard horizontal stem's width, found alike in its horizontal
    /// stem characters.
    pub horizontal_stem: Option<f64>,
}

impl Metrics {
    /// The zone of that kind, where it was measured.
    #[must_use]
    pub fn zone(&self, kind: ZoneKind) -> Option<&Zone> {
        self.zones.iter().find(|zone| zone.kind == kind)
    }
}

/// A face measured for the autohinter (`docs/design/hinting.md`, "Face
/// analysis"): each writing system's zones and standard stems, from the
/// outlines of the reference characters the face's own map reaches, and the
/// writing system of each glyph a character reaches.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceAnalysis {
    units_per_em: f64,
    latin: Metrics,
    greek: Metrics,
    cyrillic: Metrics,
    /// Each glyph whose lowest character is in a measured writing system,
    /// with that system, in glyph order.
    systems: Vec<(u16, WritingSystem)>,
}

impl FaceAnalysis {
    /// Measures a face of `units_per_em` font units an em, whose characters
    /// reach its glyphs as `chars` lists them, reading a glyph's outline in
    /// font units with `outline`.
    ///
    /// `chars` is the face's map, in any order; a character listed with
    /// several glyphs reaches the lowest of them. A glyph belongs to the
    /// writing system of the lowest character that reaches it. Each reference
    /// character's glyph is read once, and a glyph whose outline is `None` or
    /// draws nothing is one the face lacks. A `units_per_em` that is not a
    /// finite number above zero measures no zone and no stem.
    #[must_use]
    pub fn measure<F>(units_per_em: f64, chars: &[(char, u16)], outline: F) -> FaceAnalysis
    where
        F: FnMut(u16) -> Option<Outline>,
    {
        // Only characters up to the last block measured can be a reference
        // character or a glyph's lowest character in a measured system.
        let mut map: Vec<(char, u16)> = chars
            .iter()
            .copied()
            .filter(|&(c, _)| c <= LAST_MEASURED)
            .collect();
        map.sort_unstable();
        map.dedup();

        let mut lowest: Vec<(u16, char)> = map.iter().map(|&(c, glyph)| (glyph, c)).collect();
        lowest.sort_unstable();
        // Sorted by glyph and then character, the first of each glyph's run
        // is its lowest character.
        lowest.dedup_by_key(|&mut (glyph, _)| glyph);
        let systems = lowest
            .into_iter()
            .filter_map(|(glyph, c)| Some((glyph, WritingSystem::of(c)?)))
            .collect();

        let mut analysis = FaceAnalysis {
            units_per_em,
            latin: Metrics::default(),
            greek: Metrics::default(),
            cyrillic: Metrics::default(),
            systems,
        };
        if usable(units_per_em) {
            let mut reader = Reader {
                map: &map,
                outline,
                shapes: Vec::new(),
            };
            analysis.latin = reader.system(WritingSystem::Latin, units_per_em);
            analysis.greek = reader.system(WritingSystem::Greek, units_per_em);
            analysis.cyrillic = reader.system(WritingSystem::Cyrillic, units_per_em);
        }
        analysis
    }

    /// A TrueType face measured: its characters reached through its own
    /// `cmap` ([`Sfnt::char_map`]), its outlines read from `glyf`, a
    /// composite's assembled from its components, at its `head`'s units per
    /// em.
    #[must_use]
    pub fn of_truetype(sfnt: &Sfnt) -> FaceAnalysis {
        FaceAnalysis::measure(f64::from(sfnt.units_per_em), &sfnt.char_map(), |glyph| {
            glyf::outline(sfnt, glyph)
        })
    }

    /// The face's units per em, as measured with.
    #[must_use]
    pub fn units_per_em(&self) -> f64 {
        self.units_per_em
    }

    /// What was measured of `system`.
    #[must_use]
    pub fn metrics(&self, system: WritingSystem) -> &Metrics {
        match system {
            WritingSystem::Latin => &self.latin,
            WritingSystem::Greek => &self.greek,
            WritingSystem::Cyrillic => &self.cyrillic,
        }
    }

    /// The writing system `glyph` belongs to: its lowest character's, where
    /// that is a measured system's.
    #[must_use]
    pub fn system_of(&self, glyph: u16) -> Option<WritingSystem> {
        let at = self.systems.partition_point(|&(g, _)| g < glyph);
        self.systems
            .get(at)
            .filter(|&&(g, _)| g == glyph)
            .map(|&(_, system)| system)
    }

    /// Glyph `glyph` of this face analysed, from its `outline` in font units
    /// (`docs/design/hinting.md`, "Glyph analysis"): its segments and stems,
    /// and its horizontal edges linked to the zones of its writing system. A
    /// glyph of no writing system measured has no edge linked.
    #[must_use]
    pub fn glyph(&self, glyph: u16, outline: &Outline) -> GlyphAnalysis {
        let zones = self
            .system_of(glyph)
            .map_or(&[][..], |system| &self.metrics(system).zones);
        GlyphAnalysis::new(outline, self.units_per_em, zones)
    }
}

/// Whether a units-per-em is one the thresholds can be taken from.
fn usable(units_per_em: f64) -> bool {
    units_per_em.is_finite() && units_per_em > 0.0
}

/// The reference glyphs of a face being measured, each read once.
struct Reader<'m, F> {
    /// The face's characters up to [`LAST_MEASURED`], with their glyphs,
    /// sorted.
    map: &'m [(char, u16)],
    outline: F,
    /// Each glyph read so far.
    shapes: Vec<(u16, Shape)>,
}

impl<F: FnMut(u16) -> Option<Outline>> Reader<'_, F> {
    /// The glyph `c` reaches: of several, the lowest.
    fn glyph(&self, c: char) -> Option<u16> {
        let at = self.map.partition_point(|&(m, _)| m < c);
        self.map
            .get(at)
            .filter(|&&(m, _)| m == c)
            .map(|&(_, glyph)| glyph)
    }

    /// The outline of the glyph `c` reaches, read as polygons; `None` where
    /// the face lacks the character, or has it with an outline that draws
    /// nothing.
    fn shape(&mut self, c: char) -> Option<&Shape> {
        let glyph = self.glyph(c)?;
        let at = match self.shapes.iter().position(|&(g, _)| g == glyph) {
            Some(at) => at,
            None => {
                let shape = (self.outline)(glyph).map_or_else(Shape::default, |o| Shape::read(&o));
                self.shapes.push((glyph, shape));
                self.shapes.len() - 1
            }
        };
        self.shapes
            .get(at)
            .map(|(_, shape)| shape)
            .filter(|shape| !shape.contours.is_empty())
    }

    /// Each of `chars`' tops, or bottoms, that the face has.
    fn extremes(&mut self, chars: &[char], top: bool) -> Vec<f64> {
        chars
            .iter()
            .filter_map(|&c| {
                let shape = self.shape(c)?;
                if top {
                    shape.top()
                } else {
                    shape.bottom()
                }
            })
            .collect()
    }

    /// A zone: its flat position the median of its flat characters'
    /// extremes, its overshoot the median of its round characters' where
    /// that lies outside the flat position.
    fn zone(&mut self, references: &ZoneReferences) -> Option<Zone> {
        let top = references.kind.is_top();
        let flat = median(self.extremes(references.flat, top))?;
        let overshoot = match median(self.extremes(references.round, top)) {
            Some(round) if top && round > flat => round - flat,
            Some(round) if !top && round < flat => flat - round,
            _ => 0.0,
        };
        Some(Zone {
            kind: references.kind,
            flat,
            overshoot,
        })
    }

    /// The narrowest stem of one direction in the first of `chars` in which
    /// glyph analysis finds one.
    fn stem(&mut self, chars: &[char], horizontal: bool, units_per_em: f64) -> Option<f64> {
        for &c in chars {
            let Some(shape) = self.shape(c) else {
                continue;
            };
            let analysis = GlyphAnalysis::of_shape(shape, units_per_em, &[]);
            let narrowest = analysis
                .stems
                .iter()
                .filter(|stem| stem.horizontal == horizontal)
                .map(|stem| stem.width)
                .min_by(f64::total_cmp);
            if narrowest.is_some() {
                return narrowest;
            }
        }
        None
    }

    /// Everything measured of `system`.
    fn system(&mut self, system: WritingSystem, units_per_em: f64) -> Metrics {
        let references = system.references();
        let zones = references
            .zones
            .iter()
            .filter_map(|zone| self.zone(zone))
            .collect();
        Metrics {
            zones,
            vertical_stem: self.stem(references.vertical_stem, false, units_per_em),
            horizontal_stem: self.stem(references.horizontal_stem, true, units_per_em),
        }
    }
}

/// The median of `values`: the lower of the two middle ones where they are
/// even in number, `None` where there are none.
fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_unstable_by(f64::total_cmp);
    let middle = values.len().checked_sub(1)? / 2;
    values.get(middle).copied()
}

/// Which edge of the ink a segment is: its axis, and the side of it its ink
/// lies on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Edge {
    /// A horizontal segment with ink above it.
    Bottom,
    /// A horizontal segment with ink below it.
    Top,
    /// A vertical segment with ink to its right.
    Left,
    /// A vertical segment with ink to its left.
    Right,
}

impl Edge {
    /// Whether the segment is horizontal: a bottom or a top edge.
    #[must_use]
    pub fn is_horizontal(self) -> bool {
        matches!(self, Edge::Bottom | Edge::Top)
    }
}

/// A segment of a glyph's polygon: a maximal run of its consecutive
/// horizontal edges travelling one way, or of its vertical edges travelling
/// one way, at least a fiftieth of an em long (`docs/design/hinting.md`,
/// "Glyph analysis").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    /// Which edge of the ink it is.
    pub edge: Edge,
    /// Its position across its direction, in font units — `y` for a
    /// horizontal segment, `x` for a vertical one: the mean of its edges'
    /// midpoints, each weighted by its edge's length.
    pub position: f64,
    /// Where it starts along its direction: its least `x` for a horizontal
    /// segment, its least `y` for a vertical one.
    pub low: f64,
    /// Where it ends: its greatest.
    pub high: f64,
    /// Whether it holds an edge to or from an off-curve point.
    pub round: bool,
    /// The zone it is linked to: for a top edge a top zone and for a bottom
    /// edge a bottom zone of its glyph's writing system, that it lies within
    /// or within a hundredth of an em of — of two, the nearer, and of two as
    /// near, the first in [`ZoneKind`]'s order. A vertical edge is linked to
    /// none.
    pub zone: Option<ZoneKind>,
}

impl Segment {
    /// Its extent along its direction.
    #[must_use]
    pub fn length(&self) -> f64 {
        self.high - self.low
    }
}

/// A stem: a bottom edge and the top edge above it, or a left edge and the
/// right edge right of it, paired.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stem {
    /// The bottom or left edge: its index in [`GlyphAnalysis::segments`].
    pub low: usize,
    /// The top or right edge: its index in [`GlyphAnalysis::segments`].
    pub high: usize,
    /// Whether it is horizontal: a bottom and a top edge.
    pub horizontal: bool,
    /// Its width: from its low edge's position to its high edge's, in font
    /// units.
    pub width: f64,
}

/// A glyph analysed (`docs/design/hinting.md`, "Glyph analysis").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlyphAnalysis {
    /// Its segments, contour by contour in the outline's order, each
    /// contour's from its first edge where the direction changes; at most
    /// [`MAX_SEGMENTS`].
    pub segments: Vec<Segment>,
    /// Its stems: the horizontal ones and then the vertical ones, each in the
    /// order of its bottom or left edges.
    pub stems: Vec<Stem>,
}

impl GlyphAnalysis {
    /// Analyses `outline`, in font units of a face of `units_per_em`, linking
    /// its horizontal edges to `zones`, its writing system's in
    /// [`ZoneKind`]'s order as [`Metrics::zones`] holds them: a
    /// `units_per_em` that is not a finite number above zero finds nothing.
    #[must_use]
    pub fn new(outline: &Outline, units_per_em: f64, zones: &[Zone]) -> GlyphAnalysis {
        GlyphAnalysis::of_shape(&Shape::read(outline), units_per_em, zones)
    }

    fn of_shape(shape: &Shape, units_per_em: f64, zones: &[Zone]) -> GlyphAnalysis {
        if !usable(units_per_em) {
            return GlyphAnalysis::default();
        }
        let mut segments = segments(shape, units_per_em);
        let fuzz = units_per_em / 100.0;
        for segment in &mut segments {
            segment.zone = zone_of(segment, zones, fuzz);
        }
        let stems = stems(&segments, units_per_em);
        GlyphAnalysis { segments, stems }
    }
}

/// The zone a horizontal edge is linked to: of `zones` that hold its kind of
/// extreme — tops for a top edge, bottoms for a bottom edge — the nearest
/// that it lies within or within `fuzz` of, the first of two as near.
fn zone_of(segment: &Segment, zones: &[Zone], fuzz: f64) -> Option<ZoneKind> {
    let top = match segment.edge {
        Edge::Top => true,
        Edge::Bottom => false,
        Edge::Left | Edge::Right => return None,
    };
    let mut nearest: Option<(f64, ZoneKind)> = None;
    for zone in zones.iter().filter(|zone| zone.kind.is_top() == top) {
        let distance = zone.distance(segment.position);
        if distance <= fuzz && nearest.is_none_or(|(near, _)| distance < near) {
            nearest = Some((distance, zone.kind));
        }
    }
    nearest.map(|(_, kind)| kind)
}

/// A point of a polygon, in font units, and whether it is on the curve.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Vertex {
    x: f64,
    y: f64,
    on: bool,
}

/// An outline read as polygons: each contour the polygon through its points
/// in order, on and off the curve.
#[derive(Clone, Debug, Default)]
struct Shape {
    /// Each contour read, of two points or more.
    contours: Vec<Vec<Vertex>>,
}

impl Shape {
    /// `outline`'s polygons: none for an outline of more than
    /// [`MAX_OUTLINE_SEGMENTS`] segments, and none for a contour with a
    /// coordinate past [`MAX_COORDINATE`] or not a finite number.
    fn read(outline: &Outline) -> Shape {
        let mut shape = Shape::default();
        if outline.segments.len() > MAX_OUTLINE_SEGMENTS {
            return shape;
        }
        let on = |x, y| Vertex { x, y, on: true };
        let off = |x, y| Vertex { x, y, on: false };
        let mut contour = Vec::new();
        for segment in &outline.segments {
            match *segment {
                outline::Segment::MoveTo { x, y } => {
                    shape.end(&mut contour);
                    contour.push(on(x, y));
                }
                outline::Segment::LineTo { x, y } => contour.push(on(x, y)),
                outline::Segment::QuadTo { cx, cy, x, y } => {
                    contour.extend([off(cx, cy), on(x, y)]);
                }
                outline::Segment::CurveTo {
                    c1x,
                    c1y,
                    c2x,
                    c2y,
                    x,
                    y,
                } => contour.extend([off(c1x, c1y), off(c2x, c2y), on(x, y)]),
                outline::Segment::Close => shape.end(&mut contour),
            }
        }
        shape.end(&mut contour);
        shape
    }

    /// Ends the contour being read, keeping it where it has an edge and every
    /// coordinate is within the bound.
    fn end(&mut self, contour: &mut Vec<Vertex>) {
        let points = std::mem::take(contour);
        // False for a NaN and for an infinity.
        let within = |v: f64| v.abs() <= MAX_COORDINATE;
        if points.len() >= 2 && points.iter().all(|p| within(p.x) && within(p.y)) {
            self.contours.push(points);
        }
    }

    /// The greatest `y` of any point.
    fn top(&self) -> Option<f64> {
        self.contours
            .iter()
            .flatten()
            .map(|p| p.y)
            .max_by(f64::total_cmp)
    }

    /// The least `y` of any point.
    fn bottom(&self) -> Option<f64> {
        self.contours
            .iter()
            .flatten()
            .map(|p| p.y)
            .min_by(f64::total_cmp)
    }

    /// Twice the signed area the polygons enclose, positive where they run
    /// anticlockwise: each contour's sum of the cross products of its
    /// successive points, taken about its first point.
    fn twice_area(&self) -> f64 {
        let mut sum = 0.0;
        for contour in &self.contours {
            let Some(origin) = contour.first() else {
                continue;
            };
            for (a, b) in contour.iter().zip(contour.iter().cycle().skip(1)) {
                let (ax, ay) = (a.x - origin.x, a.y - origin.y);
                let (bx, by) = (b.x - origin.x, b.y - origin.y);
                sum += ax * by - bx * ay;
            }
        }
        sum
    }
}

/// The way an edge of a polygon travels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// Horizontal, toward `+x`.
    East,
    /// Horizontal, toward `−x`.
    West,
    /// Vertical, toward `+y`.
    North,
    /// Vertical, toward `−y`.
    South,
    /// Neither horizontal nor vertical.
    Neither,
}

/// An edge of a polygon: from one point to the next.
#[derive(Clone, Copy, Debug)]
struct Step {
    from: Vertex,
    to: Vertex,
    way: Way,
}

/// The way from `from` to `to`, by multiplication and no angle (ruling 4);
/// `None` where they are one point.
fn way(from: Vertex, to: Vertex) -> Option<Way> {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    if dx == 0.0 && dy == 0.0 {
        return None;
    }
    Some(if SLOPE * dy.abs() <= dx.abs() {
        if dx > 0.0 {
            Way::East
        } else {
            Way::West
        }
    } else if SLOPE * dx.abs() <= dy.abs() {
        if dy > 0.0 {
            Way::North
        } else {
            Way::South
        }
    } else {
        Way::Neither
    })
}

/// A glyph's segments: each maximal run of one contour's edges that travel
/// one way, horizontally or vertically, at least `upem / 50` long, in the
/// order the contours run, the first [`MAX_SEGMENTS`] of them. A glyph whose
/// polygons enclose no area has no side for its ink, and no segment.
fn segments(shape: &Shape, units_per_em: f64) -> Vec<Segment> {
    let area = shape.twice_area();
    if area == 0.0 {
        return Vec::new();
    }
    // Positive, ink lies left of travel; negative, right of it.
    let ink_left = area > 0.0;
    let least = units_per_em / 50.0;
    let mut found = Vec::new();
    let mut steps: Vec<Step> = Vec::new();
    for contour in &shape.contours {
        steps.clear();
        // Each point to the next, the last back to the first; an edge of no
        // length travels no way and parts no run.
        for (&from, &to) in contour.iter().zip(contour.iter().cycle().skip(1)) {
            if let Some(way) = way(from, to) {
                steps.push(Step { from, to, way });
            }
        }
        // A run may wrap round the contour's first point, so the walk starts
        // at the first edge whose way differs from the one before it. Where
        // none does, the contour is one run.
        let count = steps.len();
        let before = steps.iter().cycle().skip(count.saturating_sub(1));
        let start = steps
            .iter()
            .zip(before)
            .position(|(step, previous)| step.way != previous.way)
            .unwrap_or(0);
        steps.rotate_left(start);
        for run in steps.chunk_by(|a, b| a.way == b.way) {
            if let Some(segment) = segment(run, ink_left, least) {
                if found.len() == MAX_SEGMENTS {
                    return found;
                }
                found.push(segment);
            }
        }
    }
    found
}

/// The segment a run of edges that travel one way makes, where it is
/// horizontal or vertical and at least `least` long.
fn segment(run: &[Step], ink_left: bool, least: f64) -> Option<Segment> {
    let edge = match (run.first()?.way, ink_left) {
        (Way::East, true) | (Way::West, false) => Edge::Bottom,
        (Way::West, true) | (Way::East, false) => Edge::Top,
        (Way::North, true) | (Way::South, false) => Edge::Right,
        (Way::South, true) | (Way::North, false) => Edge::Left,
        (Way::Neither, _) => return None,
    };
    let horizontal = edge.is_horizontal();
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut length, mut moment) = (0.0, 0.0);
    let mut round = false;
    for step in run {
        let (from, to) = (step.from, step.to);
        let (along, across) = if horizontal {
            ([from.x, to.x], [from.y, to.y])
        } else {
            ([from.y, to.y], [from.x, to.x])
        };
        low = low.min(along[0]).min(along[1]);
        high = high.max(along[0]).max(along[1]);
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        // IEEE 754 rounds a square root correctly, so it is one number on
        // every target (ruling 4).
        let size = (dx * dx + dy * dy).sqrt();
        length += size;
        moment += size * (across[0] + across[1]) / 2.0;
        round |= !from.on || !to.on;
    }
    // Every edge of a run has a length, so `length` is above zero.
    (high - low >= least).then(|| Segment {
        edge,
        position: moment / length,
        low,
        high,
        round,
        zone: None,
    })
}

/// A glyph's stems: a bottom edge and a top edge above it, or a left edge
/// and a right edge right of it, pair where their extents overlap by at least
/// half the shorter's, they are more than nothing and at most `upem / 4`
/// apart, and each is the other's nearest such partner — of two as near, the
/// one found first.
fn stems(segments: &[Segment], units_per_em: f64) -> Vec<Stem> {
    let widest = units_per_em / 4.0;
    // How far apart two segments are, where they may pair.
    let apart = |low: &Segment, high: &Segment| -> Option<f64> {
        let distance = high.position - low.position;
        let overlap = low.high.min(high.high) - low.low.max(high.low);
        let shorter = low.length().min(high.length());
        (distance > 0.0 && distance <= widest && overlap >= shorter / 2.0).then_some(distance)
    };
    // The nearest of `candidates`, by `distance`; of two as near, the first.
    let nearest = |candidates: &[(usize, &Segment)],
                   distance: &dyn Fn(&Segment) -> Option<f64>|
     -> Option<usize> {
        let mut best: Option<(f64, usize)> = None;
        for &(index, candidate) in candidates {
            if let Some(d) = distance(candidate) {
                if best.is_none_or(|(b, _)| d < b) {
                    best = Some((d, index));
                }
            }
        }
        best.map(|(_, index)| index)
    };
    let mut stems = Vec::new();
    for (lower, upper) in [(Edge::Bottom, Edge::Top), (Edge::Left, Edge::Right)] {
        let of = |edge: Edge| -> Vec<(usize, &Segment)> {
            segments
                .iter()
                .enumerate()
                .filter(|(_, segment)| segment.edge == edge)
                .collect()
        };
        let (lows, highs) = (of(lower), of(upper));
        for &(low, low_segment) in &lows {
            let Some(high) = nearest(&highs, &|candidate| apart(low_segment, candidate)) else {
                continue;
            };
            let Some(high_segment) = segments.get(high) else {
                continue;
            };
            if nearest(&lows, &|candidate| apart(candidate, high_segment)) == Some(low) {
                stems.push(Stem {
                    low,
                    high,
                    horizontal: lower == Edge::Bottom,
                    width: high_segment.position - low_segment.position,
                });
            }
        }
    }
    stems
}

#[cfg(test)]
mod tests;
