//! The autohinter (`docs/design/hinting.md`, "An autohinter"): a face that
//! carries no hints measured once from its own outlines — where each writing
//! system's baseline, x-height, capitals, ascenders and descenders stand, and
//! how wide its standard stems are ([`FaceAnalysis`]) — a glyph's polygon split
//! into segments, its opposite segments paired into stems and its horizontal
//! edges linked to the zones of its writing system they fall in
//! ([`GlyphAnalysis`]), and the glyph fitted to the pixel grid at a size from
//! what was found ([`FaceAnalysis::fit`]).
//!
//! No specification states an autohinter, so every rule and threshold here is
//! this engine's, stated in the design document and held to it by
//! `autohint/tests.rs`, never to another program's output (ruling 13). The
//! analysis is in font units, on the outline as the format states it: the
//! [`Outline`] type the hinters answer a size in, a composite's assembled from
//! its components. A direction is decided by multiplication and the winding by
//! cross products, with no angle and no transcendental (ruling 4), and every
//! walk is bounded before it starts — the segments of an outline read, the
//! coordinates a contour may reach, the segments a glyph keeps (ruling 1).
//!
//! The fit takes FT-04c's rules where the design names them — S6, S7, S9,
//! S10 and S12 for a stem, I1 and I2 for the points — with the fitter's
//! arithmetic: `f64`'s four operations and `floor`, a whole pixel
//! `floor(v + 1/2)`, and each fitted point rounded to 1/64 pixel, half away
//! from zero, as [`fixed`] rounds.

use crate::cff::Cff;
use crate::cff2::Cff2;
use crate::encoding::glyph_name_to_char;
use crate::glyf;
use crate::hint::fixed;
use crate::outline::{self, Outline};
use crate::sfnt::Sfnt;
use crate::type1::Type1;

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
                units_per_em,
                read: Vec::new(),
            };
            analysis.latin = reader.system(WritingSystem::Latin);
            analysis.greek = reader.system(WritingSystem::Greek);
            analysis.cyrillic = reader.system(WritingSystem::Cyrillic);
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

    /// A CFF face measured: its characters reached through its glyph names
    /// read as characters ([`glyph_name_to_char`]), so that a CID-keyed
    /// font, which names no glyph, reaches no writing system; its outlines
    /// read from its charstrings in the units [`cff_outline`] states them in,
    /// at the units per em its Top DICT's font matrix states, `1 / a`.
    #[must_use]
    pub fn of_cff(cff: &Cff) -> FaceAnalysis {
        FaceAnalysis::measure(cff_units_per_em(cff), &cff_names(cff), |glyph| {
            cff_outline(cff, glyph)
        })
    }

    /// An `OTTO` face measured: its CFF table `cff` as
    /// [`FaceAnalysis::of_cff`] measures one, its characters reached through
    /// the face's `cmap` ([`Sfnt::char_map`]) as well as through its glyph
    /// names.
    #[must_use]
    pub fn of_opentype(sfnt: &Sfnt, cff: &Cff) -> FaceAnalysis {
        let mut chars = sfnt.char_map();
        chars.extend(cff_names(cff));
        FaceAnalysis::measure(cff_units_per_em(cff), &chars, |glyph| {
            cff_outline(cff, glyph)
        })
    }

    /// A `CFF2`-flavoured face measured at its default instance, the one a
    /// PDF draws it at (`docs/design/variable-fonts.md`, "Glyph
    /// selection"): its characters reached through the face's `cmap`
    /// ([`Sfnt::char_map`]), since a CFF2 table names no glyph; its outlines
    /// read from its charstrings with every `blend` at its default
    /// ([`Cff2::outline`]), in font units, at the units per em its Top
    /// DICT's font matrix states, `1 / a`.
    #[must_use]
    pub fn of_cff2(sfnt: &Sfnt, cff2: &Cff2) -> FaceAnalysis {
        FaceAnalysis::measure(1.0 / cff2.font_matrix()[0], &sfnt.char_map(), |glyph| {
            cff2.outline(glyph).ok()
        })
    }

    /// A Type 1 program measured: its characters reached through its glyph
    /// names read as characters, a glyph the index of its charstring; its
    /// outlines in font units ([`Type1::outline`]), at the units per em its
    /// font matrix states, `1 / a`.
    #[must_use]
    pub fn of_type1(type1: &Type1) -> FaceAnalysis {
        let chars: Vec<(char, u16)> = (0..=u16::MAX)
            .map_while(|glyph| Some((glyph, type1.glyph_name(usize::from(glyph))?)))
            .filter_map(|(glyph, name)| {
                let c = glyph_name_to_char(core::str::from_utf8(name).ok()?)?;
                Some((c, glyph))
            })
            .collect();
        FaceAnalysis::measure(1.0 / type1.font_matrix[0], &chars, |glyph| {
            type1.outline(glyph)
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

    /// Glyph `glyph` of this face fitted to the pixel grid at `ppem` pixels
    /// an em, in 26.6, from its `outline` in font units
    /// (`docs/design/hinting.md`, "Fitting across the baseline" and "Fitting
    /// along the baseline"): at `s`, `ppem / 64 / units_per_em` pixels a
    /// unit, the glyph's analysis ([`FaceAnalysis::glyph`]) gives the edges
    /// each axis is fitted to, and every point of the outline moves between
    /// them.
    ///
    /// Across the baseline, where the glyph's writing system has an x-height
    /// zone, the vertical scale puts the x-height on a whole pixel and the
    /// system's zones are placed at it: an edge linked to a zone goes to the
    /// zone's flat edge, or beyond it to its overshoot where that is kept and
    /// the edge is round and stands nearer the overshoot than the flat
    /// position. The horizontal stems take whole widths of at least one
    /// pixel, placed by an edge in a zone or else by their centre, and held in
    /// order. Along the baseline, where no zone runs, the vertical stems take
    /// whole widths of at least one pixel, placed by their centre and held in
    /// order; no advance is read or moved and the origin stays at 0, so a
    /// side bearing changes by under a pixel, and a glyph with no vertical
    /// stem keeps its horizontal positions, scaled. On each axis a point on
    /// no fitted edge moves linearly between the fitted edges either side of
    /// it, or as the outermost moved.
    ///
    /// The answer is `outline` with every point moved, in pixels about the
    /// glyph's origin, y up as glyph space is, each on 1/64 pixel; `None`
    /// where no fit can be made — `s` not a finite number above zero, a glyph
    /// with no segment, a point that is not finite or lands past 26.6's range
    /// — and the glyph is then drawn unhinted.
    #[must_use]
    pub fn fit(&self, glyph: u16, outline: &Outline, ppem: i32) -> Option<Outline> {
        let s = f64::from(ppem) / f64::from(fixed::ONE) / self.units_per_em;
        if !(s.is_finite() && s > 0.0) {
            return None;
        }
        let analysis = self.glyph(glyph, outline);
        if analysis.segments.is_empty() {
            return None;
        }
        let metrics = self.system_of(glyph).map(|system| self.metrics(system));
        let across = across(&analysis, metrics, s);
        let along = along(&analysis, metrics, s);
        moved(outline, &along, &across)
    }
}

/// Whether a units-per-em is one the thresholds can be taken from.
fn usable(units_per_em: f64) -> bool {
    units_per_em.is_finite() && units_per_em > 0.0
}

/// Whether glyph `glyph` of a TrueType face is one the autohinter fits
/// (`docs/design/hinting.md`, "Which glyphs are unhinted"): the face carries
/// neither `fpgm` nor `prep` — an empty table carries nothing — and the glyph
/// carries no program, a simple glyph none of its own and a composite none of
/// its own and none in a component it assembles. The question is the glyph's
/// and its face's, never a size's: `gasp` decides nothing here.
#[must_use]
pub fn is_unhinted(sfnt: &Sfnt, glyph: u16) -> bool {
    let instructed = [TAG_FPGM, TAG_PREP]
        .into_iter()
        .any(|tag| sfnt.table(tag).is_some_and(|table| !table.is_empty()));
    let mut budget = glyf::MAX_COMPONENTS;
    !instructed && !carries_program(sfnt, glyph, 0, &mut budget)
}

/// `fpgm` and `prep`, the two programs a face carries for every glyph.
const TAG_FPGM: u32 = u32::from_be_bytes(*b"fpgm");
const TAG_PREP: u32 = u32::from_be_bytes(*b"prep");

/// Whether `glyph` carries a program, `depth` composites down with `budget`
/// components left: a simple glyph's instructions, or a composite's own or
/// one of its first 64 records' components'. Past `glyf`'s depth of 8, or
/// with its 256 components spent, a glyph adds no points, as it draws none in
/// `glyf`'s own reading, and carries nothing.
fn carries_program(sfnt: &Sfnt, glyph: u16, depth: u32, budget: &mut u32) -> bool {
    if depth > glyf::MAX_COMPONENT_DEPTH || *budget == 0 {
        return false;
    }
    *budget -= 1;
    let Some(composite) = glyf::composite_glyph(sfnt, glyph) else {
        return glyf::simple_glyph(sfnt, glyph)
            .is_some_and(|simple| !simple.instructions.is_empty());
    };
    !composite.instructions.is_empty()
        || composite
            .components
            .iter()
            .take(glyf::MAX_RECORDS as usize)
            .any(|component| carries_program(sfnt, component.glyph, depth + 1, budget))
}

/// A CFF face's units per em: one over its Top DICT's font matrix's `a`.
fn cff_units_per_em(cff: &Cff) -> f64 {
    1.0 / cff.font_matrix[0]
}

/// Each glyph of a CFF face its name reaches a character by, with that
/// character; none of a CID-keyed font.
fn cff_names(cff: &Cff) -> Vec<(char, u16)> {
    let count = u16::try_from(cff.glyph_count()).unwrap_or(u16::MAX);
    (0..count)
        .filter_map(|glyph| Some((glyph_name_to_char(cff.glyph_name(glyph)?)?, glyph)))
        .collect()
}

/// A CFF glyph's outline in the units [`FaceAnalysis::of_cff`] measures its
/// face in, those of its Top DICT's font matrix: its charstring's outline,
/// scaled by its own matrix's `a` over the Top DICT's where those differ, as
/// a CID-keyed font's Font DICT may state a matrix of its own. So every glyph
/// stands at its own size in one face's units, and a fit at the face's units
/// per em puts it on the pixels its own matrix scales it to. `None` for a
/// glyph the font does not have.
#[must_use]
pub fn cff_outline(cff: &Cff, glyph: u16) -> Option<Outline> {
    let outline = cff.outline(glyph)?;
    let ratio = cff.font_matrix_for(glyph)[0] / cff.font_matrix[0];
    if ratio == 1.0 {
        return Some(outline);
    }
    let s = |v: f64| v * ratio;
    let mut scaled = Outline::default();
    for segment in outline.segments {
        scaled.push(match segment {
            outline::Segment::MoveTo { x, y } => outline::Segment::MoveTo { x: s(x), y: s(y) },
            outline::Segment::LineTo { x, y } => outline::Segment::LineTo { x: s(x), y: s(y) },
            outline::Segment::QuadTo { cx, cy, x, y } => outline::Segment::QuadTo {
                cx: s(cx),
                cy: s(cy),
                x: s(x),
                y: s(y),
            },
            outline::Segment::CurveTo {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => outline::Segment::CurveTo {
                c1x: s(c1x),
                c1y: s(c1y),
                c2x: s(c2x),
                c2y: s(c2y),
                x: s(x),
                y: s(y),
            },
            outline::Segment::Close => outline::Segment::Close,
        });
    }
    Some(scaled)
}

/// What face analysis reads off one reference glyph that draws something:
/// the top and the bottom of its outline, and the narrowest stem of each
/// direction glyph analysis finds in it, linked to no zone.
#[derive(Clone, Copy, Debug)]
struct Reading {
    top: f64,
    bottom: f64,
    vertical_stem: Option<f64>,
    horizontal_stem: Option<f64>,
}

impl Reading {
    /// What `shape`, a glyph of a face of `units_per_em`, reads as; `None`
    /// for one that draws nothing.
    fn of(shape: &Shape, units_per_em: f64) -> Option<Reading> {
        let (top, bottom) = (shape.top()?, shape.bottom()?);
        let analysis = GlyphAnalysis::of_shape(shape, units_per_em, &[]);
        let narrowest = |horizontal: bool| {
            analysis
                .stems
                .iter()
                .filter(|stem| stem.horizontal == horizontal)
                .map(|stem| stem.width)
                .min_by(f64::total_cmp)
        };
        Some(Reading {
            top,
            bottom,
            vertical_stem: narrowest(false),
            horizontal_stem: narrowest(true),
        })
    }
}

/// The reference glyphs of a face being measured, each read once: its
/// outline read as polygons, what the analysis needs of it kept, and the
/// polygons dropped, so that a face is measured holding one glyph's polygons
/// at a time.
struct Reader<'m, F> {
    /// The face's characters up to [`LAST_MEASURED`], with their glyphs,
    /// sorted.
    map: &'m [(char, u16)],
    outline: F,
    units_per_em: f64,
    /// What each glyph read so far reads as.
    read: Vec<(u16, Option<Reading>)>,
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

    /// What the glyph `c` reaches reads as; `None` where the face lacks the
    /// character, or has it with an outline that draws nothing.
    fn reading(&mut self, c: char) -> Option<Reading> {
        let glyph = self.glyph(c)?;
        if let Some(&(_, reading)) = self.read.iter().find(|&&(g, _)| g == glyph) {
            return reading;
        }
        let shape = (self.outline)(glyph).map_or_else(Shape::default, |o| Shape::read(&o));
        let reading = Reading::of(&shape, self.units_per_em);
        self.read.push((glyph, reading));
        reading
    }

    /// Each of `chars`' tops, or bottoms, that the face has.
    fn extremes(&mut self, chars: &[char], top: bool) -> Vec<f64> {
        chars
            .iter()
            .filter_map(|&c| {
                let reading = self.reading(c)?;
                Some(if top { reading.top } else { reading.bottom })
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
    fn stem(&mut self, chars: &[char], horizontal: bool) -> Option<f64> {
        chars.iter().find_map(|&c| {
            let reading = self.reading(c)?;
            if horizontal {
                reading.horizontal_stem
            } else {
                reading.vertical_stem
            }
        })
    }

    /// Everything measured of `system`.
    fn system(&mut self, system: WritingSystem) -> Metrics {
        let references = system.references();
        let zones = references
            .zones
            .iter()
            .filter_map(|zone| self.zone(zone))
            .collect();
        Metrics {
            zones,
            vertical_stem: self.stem(references.vertical_stem, false),
            horizontal_stem: self.stem(references.horizontal_stem, true),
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

/// The glyph's vertical axis fitted at `s` pixels a unit
/// (`docs/design/hinting.md`, "Fitting across the baseline").
///
/// Where `metrics`, the glyph's writing system's, has an x-height zone of
/// flat position `xh`, the vertical scale is `round(xh · s) / xh`, so that
/// the x-height lands on a whole pixel, and `s` where that rounds to 0; a
/// glyph of no writing system, or of one with no x-height zone, is drawn at
/// `s` and meets no zone. Each zone's flat edge goes to the whole pixel
/// nearest its flat position at that scale, and its overshoot is kept, at
/// least a pixel beyond it, where it is at least half a pixel. The fitted
/// edges are each horizontal stem's two and each edge linked to a zone that
/// is in no stem; a single edge in no zone is no fitted edge.
fn across(analysis: &GlyphAnalysis, metrics: Option<&Metrics>, s: f64) -> Axis {
    // A writing system with no x-height zone has none of its zones fitted.
    let zones: &[Zone] = match metrics {
        Some(metrics) if metrics.zone(ZoneKind::XHeight).is_some() => &metrics.zones,
        _ => &[],
    };
    // The x-height on a whole pixel. A flat position that does not round to
    // 0 is at least half a pixel from it, of the sign of its pixels, so the
    // quotient is finite and above zero.
    let scale = zones
        .iter()
        .find(|zone| zone.kind == ZoneKind::XHeight)
        .map_or(s, |x_height| {
            let pixels = whole(x_height.flat * s);
            if pixels == 0.0 {
                s
            } else {
                pixels / x_height.flat
            }
        });
    // The whole pixel an edge linked to a zone goes to: the zone's flat
    // edge, or its overshoot for a round edge that stands nearer the
    // overshoot than the flat position, where the overshoot is kept. A flat
    // bottom whose curved corners have their control points on its line is
    // round, and stands at the flat position: it goes to the flat edge.
    let placed = |segment: &Segment| -> Option<f64> {
        let zone = zones.iter().find(|zone| Some(zone.kind) == segment.zone)?;
        let flat = whole(zone.flat * scale);
        let overshoot = zone.overshoot * scale;
        let overshoots = segment.round
            && overshoot >= 0.5
            && (segment.position - zone.reach()).abs() < (segment.position - zone.flat).abs();
        Some(if overshoots {
            let out = whole(overshoot).max(1.0);
            if zone.kind.is_top() {
                flat + out
            } else {
                flat - out
            }
        } else {
            flat
        })
    };
    let segments = &analysis.segments;
    let standard = metrics.and_then(|metrics| metrics.horizontal_stem);
    let mut edges = Vec::new();
    let mut in_stem = vec![false; segments.len()];
    for stem in analysis.stems.iter().filter(|stem| stem.horizontal) {
        let (Some(low), Some(high)) = (segments.get(stem.low), segments.get(stem.high)) else {
            continue;
        };
        for at in [stem.low, stem.high] {
            if let Some(paired) = in_stem.get_mut(at) {
                *paired = true;
            }
        }
        let pixels = stem_pixels(stem.width, standard, scale);
        let (lower, upper) = match (placed(low), placed(high)) {
            (None, None) => centred(low.position, high.position, pixels, scale),
            // S10: a linked edge placed by its zone and the other at the
            // fitted width from it; both linked, each by its own, and the
            // bottom moved down to hold a pixel.
            (Some(lower), None) => (lower, lower + pixels),
            (None, Some(upper)) => (upper - pixels, upper),
            (Some(lower), Some(upper)) => (lower.min(upper - 1.0), upper),
        };
        edges.extend([(low.position, lower), (high.position, upper)]);
    }
    for (segment, &paired) in segments.iter().zip(&in_stem) {
        if !paired {
            if let Some(at) = placed(segment) {
                edges.push((segment.position, at));
            }
        }
    }
    Axis::new(edges, scale)
}

/// S6 and S7: a stem `width` units wide at `scale` pixels a unit, in whole
/// pixels — its width snapped to `standard`, its writing system's standard
/// stem, where less than half a pixel from it, rounded, and at least one.
fn stem_pixels(width: f64, standard: Option<f64>, scale: f64) -> f64 {
    let width = match standard {
        Some(standard) if ((standard - width) * scale).abs() < 0.5 => standard,
        _ => width,
    };
    whole(width * scale).max(1.0)
}

/// S9: a stem from `low` to `high`, `pixels` wide at `scale` pixels a unit,
/// with its lower edge where its centre stands nearest its own,
/// `round(c − pixels/2)` for its centre `c` in pixels, and its upper edge
/// its width above.
fn centred(low: f64, high: f64, pixels: f64, scale: f64) -> (f64, f64) {
    let lower = whole((low + high) / 2.0 * scale - pixels / 2.0);
    (lower, lower + pixels)
}

/// The glyph's horizontal axis fitted at `s` pixels a unit
/// (`docs/design/hinting.md`, "Fitting along the baseline").
///
/// No zone runs across the baseline, so the fitted edges are the vertical
/// stems' alone: each stem's width snapped to `metrics`', its writing
/// system's, standard vertical stem where less than half a pixel from it,
/// rounded and at least one pixel (S6, S7), and the stem placed by its centre
/// (S9), the edges held in order (S12). The advance is not the autohinter's:
/// a PDF places each glyph by its widths, so none is read or moved and the
/// origin stays at 0. A point left of the first vertical edge or right of the
/// last moves as that edge moved, so a side bearing changes by under a pixel,
/// and a glyph with no vertical stem keeps its horizontal positions, scaled
/// at `s` and not moved.
fn along(analysis: &GlyphAnalysis, metrics: Option<&Metrics>, s: f64) -> Axis {
    let segments = &analysis.segments;
    let standard = metrics.and_then(|metrics| metrics.vertical_stem);
    let mut edges = Vec::new();
    for stem in analysis.stems.iter().filter(|stem| !stem.horizontal) {
        let (Some(left), Some(right)) = (segments.get(stem.low), segments.get(stem.high)) else {
            continue;
        };
        let pixels = stem_pixels(stem.width, standard, s);
        let (lower, upper) = centred(left.position, right.position, pixels, s);
        edges.extend([(left.position, lower), (right.position, upper)]);
    }
    Axis::new(edges, s)
}

/// One axis of a fitted glyph: each fitted edge's design position, in font
/// units, and the whole pixel it was fitted to, in design order with the
/// pixels never descending; and the scale the axis is drawn at, in pixels a
/// unit.
#[derive(Debug)]
struct Axis {
    edges: Vec<(f64, f64)>,
    scale: f64,
}

impl Axis {
    /// The axis of `edges` at `scale`, in design order, each edge fitted
    /// above the next one held at it (S12). Edges at one design position are
    /// taken lowest first, so that a point there goes where the lowest went
    /// (I1).
    fn new(mut edges: Vec<(f64, f64)>, scale: f64) -> Axis {
        edges.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        // `i` and `i - 1` are below the length.
        for i in (1..edges.len()).rev() {
            let next = edges[i].1;
            if edges[i - 1].1 > next {
                edges[i - 1].1 = next;
            }
        }
        Axis { edges, scale }
    }

    /// I1: where a point at design position `v` goes, in pixels. At an
    /// edge's design position it goes where the edge went; between two edges
    /// it moves linearly by its position between theirs; beyond the
    /// outermost edge it moves as that edge moved; and with no edge it is
    /// scaled and not moved.
    fn map(&self, v: f64) -> f64 {
        let at = self.edges.partition_point(|&(design, _)| design < v);
        let below = at.checked_sub(1).and_then(|i| self.edges.get(i));
        match (below, self.edges.get(at)) {
            (_, Some(&(design, fitted))) if design == v => fitted,
            (Some(&(d0, f0)), Some(&(d1, f1))) => f0 + (v - d0) * (f1 - f0) / (d1 - d0),
            (Some(&(design, fitted)), None) | (None, Some(&(design, fitted))) => {
                fitted + (v - design) * self.scale
            }
            (None, None) => v * self.scale,
        }
    }
}

/// `outline` with each point moved along by `along` and across by `across`,
/// rounded to 1/64 pixel (I2); `None` where a point is not finite or lands
/// past 26.6's range.
fn moved(outline: &Outline, along: &Axis, across: &Axis) -> Option<Outline> {
    let point = |x: f64, y: f64| -> Option<(f64, f64)> {
        Some((on_64ths(along.map(x))?, on_64ths(across.map(y))?))
    };
    let mut segments = Vec::with_capacity(outline.segments.len());
    for segment in &outline.segments {
        segments.push(match *segment {
            outline::Segment::MoveTo { x, y } => {
                let (x, y) = point(x, y)?;
                outline::Segment::MoveTo { x, y }
            }
            outline::Segment::LineTo { x, y } => {
                let (x, y) = point(x, y)?;
                outline::Segment::LineTo { x, y }
            }
            outline::Segment::QuadTo { cx, cy, x, y } => {
                let (cx, cy) = point(cx, cy)?;
                let (x, y) = point(x, y)?;
                outline::Segment::QuadTo { cx, cy, x, y }
            }
            outline::Segment::CurveTo {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => {
                let (c1x, c1y) = point(c1x, c1y)?;
                let (c2x, c2y) = point(c2x, c2y)?;
                let (x, y) = point(x, y)?;
                outline::Segment::CurveTo {
                    c1x,
                    c1y,
                    c2x,
                    c2y,
                    x,
                    y,
                }
            }
            outline::Segment::Close => outline::Segment::Close,
        });
    }
    Some(Outline { segments })
}

/// The whole pixel nearest `v`, a half up: `floor(v + 1/2)`.
fn whole(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// I2: `pixels` rounded to 1/64 pixel, half away from zero as [`fixed`]
/// rounds; `None` where that is not a number or lies past an `i32` of
/// sixty-fourths.
fn on_64ths(pixels: f64) -> Option<f64> {
    let one = f64::from(fixed::ONE);
    let units = (pixels * one).round();
    // A NaN fails both comparisons.
    (units >= f64::from(i32::MIN) && units <= f64::from(i32::MAX)).then(|| units / one)
}

#[cfg(test)]
mod tests;
