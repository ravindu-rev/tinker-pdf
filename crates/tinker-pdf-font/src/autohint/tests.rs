//! The autohinter, held to `docs/design/hinting.md`'s "Face analysis"
//! (FT-04d.2), "Glyph analysis" (FT-04d.3), "Fitting across the baseline"
//! (FT-04d.4) and "Fitting along the baseline" (FT-04d.5).
//!
//! Every face here is a TrueType face built byte by byte, and every other
//! outline is drawn segment by segment, each from the metrics its test
//! states, so every zone, segment and stem a test expects is one it drew: a
//! top or a bottom where the test put it, a stem as wide as the test made it.
//! Every fitted position is computed in the test from the face's measured
//! zones and stems by the rule the design names, and never read from the
//! fit.

use super::*;

/// A point of a test glyph: across and up in font units, and on the curve.
type P = (i16, i16, bool);

/// A contour of a test glyph.
type Contour = Vec<P>;

/// A glyph of a test face: the characters its `cmap` maps to it, and its
/// contours.
struct Glyph {
    chars: Vec<char>,
    contours: Vec<Contour>,
}

/// The glyph `chars` reach, drawn as `contours`.
fn glyph(chars: &[char], contours: Vec<Contour>) -> Glyph {
    Glyph {
        chars: chars.to_vec(),
        contours,
    }
}

/// A simple glyph's `glyf` entry: its contours and no instructions, every
/// flag spelled out and every coordinate a word; no entry at all for a glyph
/// with no contour.
fn simple(contours: &[Contour]) -> Vec<u8> {
    if contours.is_empty() {
        return Vec::new();
    }
    let points: Vec<P> = contours.iter().flatten().copied().collect();
    let xs = || points.iter().map(|p| p.0);
    let ys = || points.iter().map(|p| p.1);
    let mut g = Vec::new();
    g.extend((contours.len() as i16).to_be_bytes());
    for v in [
        xs().min().unwrap_or(0),
        ys().min().unwrap_or(0),
        xs().max().unwrap_or(0),
        ys().max().unwrap_or(0),
    ] {
        g.extend(v.to_be_bytes());
    }
    let mut end = 0usize;
    for contour in contours {
        end += contour.len();
        g.extend(((end - 1) as u16).to_be_bytes());
    }
    g.extend(0u16.to_be_bytes());
    for &(_, _, on) in &points {
        g.push(u8::from(on));
    }
    let mut previous = 0i16;
    for x in xs() {
        g.extend((x - previous).to_be_bytes());
        previous = x;
    }
    previous = 0;
    for y in ys() {
        g.extend((y - previous).to_be_bytes());
        previous = y;
    }
    g
}

/// A TrueType face of `units_per_em` units an em: glyph 0 an empty
/// `.notdef` and then `glyphs` in order; `head` with long `loca` offsets,
/// `hhea`, `hmtx`, `maxp`, `loca`, `glyf`, a (3,10) format 12 `cmap` that maps
/// each glyph's characters to it, and the `extra` tables.
fn face(units_per_em: u16, glyphs: &[Glyph], extra: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let count = glyphs.len() as u16 + 1;
    let mut head = vec![0u8; 54];
    head[18..20].copy_from_slice(&units_per_em.to_be_bytes());
    head[50..52].copy_from_slice(&1i16.to_be_bytes());
    let mut hhea = vec![0u8; 36];
    hhea[34..36].copy_from_slice(&count.to_be_bytes());
    let mut hmtx = Vec::new();
    for _ in 0..count {
        hmtx.extend(units_per_em.to_be_bytes());
        hmtx.extend(0i16.to_be_bytes());
    }
    let mut maxp = 0x0000_5000u32.to_be_bytes().to_vec();
    maxp.extend(count.to_be_bytes());
    let mut loca = vec![0u8; 8];
    let mut glyf = Vec::new();
    for g in glyphs {
        glyf.extend(simple(&g.contours));
        loca.extend((glyf.len() as u32).to_be_bytes());
    }
    let mut pairs: Vec<(u32, u32)> = glyphs
        .iter()
        .zip(1u32..)
        .flat_map(|(g, id)| g.chars.iter().map(move |&c| (u32::from(c), id)))
        .collect();
    pairs.sort_unstable();
    let mut sub = Vec::new();
    sub.extend(12u16.to_be_bytes());
    sub.extend(0u16.to_be_bytes());
    sub.extend(((16 + 12 * pairs.len()) as u32).to_be_bytes());
    sub.extend(0u32.to_be_bytes());
    sub.extend((pairs.len() as u32).to_be_bytes());
    for (c, id) in pairs {
        sub.extend(c.to_be_bytes());
        sub.extend(c.to_be_bytes());
        sub.extend(id.to_be_bytes());
    }
    let mut cmap = Vec::new();
    for value in [0u16, 1, 3, 10] {
        cmap.extend(value.to_be_bytes());
    }
    cmap.extend(12u32.to_be_bytes());
    cmap.extend(sub);

    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
    ];
    tables.extend(extra.iter().cloned());
    let mut out = Vec::new();
    out.extend(0x0001_0000u32.to_be_bytes());
    out.extend((tables.len() as u16).to_be_bytes());
    out.extend([0u8; 6]);
    let mut body = Vec::new();
    for (tag, data) in &tables {
        out.extend(tag);
        out.extend(0u32.to_be_bytes());
        out.extend(((12 + 16 * tables.len() + body.len()) as u32).to_be_bytes());
        out.extend((data.len() as u32).to_be_bytes());
        body.extend(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
    }
    out.extend(body);
    out
}

/// `glyphs` measured as a TrueType face of `units_per_em`.
fn measured(units_per_em: u16, glyphs: &[Glyph]) -> FaceAnalysis {
    let bytes = face(units_per_em, glyphs, &[]);
    let sfnt = Sfnt::parse(&bytes).expect("the test face parses");
    FaceAnalysis::of_truetype(&sfnt)
}

/// A contour run the other way round, from the same first point.
fn reversed<T>(mut contour: Vec<T>) -> Vec<T> {
    contour.reverse();
    contour.rotate_right(1);
    contour
}

/// A box from `x0` to `x1` across and from `bottom` to `top` up: one contour,
/// clockwise as TrueType draws an outer one.
fn block(x0: i16, x1: i16, bottom: i16, top: i16) -> Vec<Contour> {
    vec![vec![
        (x0, bottom, true),
        (x0, top, true),
        (x1, top, true),
        (x1, bottom, true),
    ]]
}

/// A ring from `x0` to `x1` and `bottom` to `top`, as an `o` is drawn: its
/// outer contour clockwise and its counter, `stroke` inside it, anticlockwise,
/// each through its four extremes on the curve with its corners off it.
fn ring(x0: i16, x1: i16, bottom: i16, top: i16, stroke: i16) -> Vec<Contour> {
    fn oval(x0: i16, x1: i16, bottom: i16, top: i16) -> Contour {
        let (x, y) = ((x0 + x1) / 2, (bottom + top) / 2);
        vec![
            (x0, y, true),
            (x0, top, false),
            (x, top, true),
            (x1, top, false),
            (x1, y, true),
            (x1, bottom, false),
            (x, bottom, true),
            (x0, bottom, false),
        ]
    }
    vec![
        oval(x0, x1, bottom, top),
        reversed(oval(
            x0 + stroke,
            x1 - stroke,
            bottom + stroke,
            top - stroke,
        )),
    ]
}

/// A Z of one contour from `x0` to `x1` and `bottom` to `top`: a bar `low`
/// thick along its bottom and one `high` thick along its top, joined by a
/// diagonal 130 units wide where it meets each, clockwise.
fn zee(x0: i16, x1: i16, bottom: i16, top: i16, low: i16, high: i16) -> Vec<Contour> {
    let run = 130;
    vec![reversed(vec![
        (x0, bottom, true),
        (x1, bottom, true),
        (x1, bottom + low, true),
        (x0 + run, bottom + low, true),
        (x1, top - high, true),
        (x1, top, true),
        (x0, top, true),
        (x0, top - high, true),
        (x1 - run, top - high, true),
        (x0, bottom + low, true),
    ])]
}

/// An `l` of one contour: a stem from `x0` to `x1` up to `top`, standing on
/// a foot serif from `bottom` to `bottom + foot` that reaches `serif` past the
/// stem on either side, clockwise.
fn ell(x0: i16, x1: i16, bottom: i16, top: i16, foot: i16, serif: i16) -> Vec<Contour> {
    vec![reversed(vec![
        (x0 - serif, bottom, true),
        (x1 + serif, bottom, true),
        (x1 + serif, bottom + foot, true),
        (x1, bottom + foot, true),
        (x1, top, true),
        (x0, top, true),
        (x0, bottom + foot, true),
        (x0 - serif, bottom + foot, true),
    ])]
}

/// A stroke slanting from `x0`–`x1` at `bottom` to `x0 + shift`–`x1 + shift`
/// at `top`, clockwise: no edge of it is vertical.
fn slant(x0: i16, x1: i16, shift: i16, bottom: i16, top: i16) -> Vec<Contour> {
    vec![vec![
        (x0, bottom, true),
        (x0 + shift, top, true),
        (x1 + shift, top, true),
        (x1, bottom, true),
    ]]
}

/// A π of one contour: a bar from `x0` to `x1`, `bar` thick below `top`, on
/// two legs `leg` wide from `bottom`, their outer sides `inset` inside the
/// bar's ends, clockwise.
fn pi(x0: i16, x1: i16, bottom: i16, top: i16, bar: i16, leg: i16, inset: i16) -> Vec<Contour> {
    let (l0, l1) = (x0 + inset, x0 + inset + leg);
    let (r0, r1) = (x1 - inset - leg, x1 - inset);
    let under = top - bar;
    vec![reversed(vec![
        (l0, bottom, true),
        (l1, bottom, true),
        (l1, under, true),
        (r0, under, true),
        (r0, bottom, true),
        (r1, bottom, true),
        (r1, under, true),
        (x1, under, true),
        (x1, top, true),
        (x0, top, true),
        (x0, under, true),
        (l0, under, true),
    ])]
}

/// An н of one contour: two stems `stem` wide, from `x0` and to `x1`, from
/// `bottom` to `top`, joined by a bar from `low` to `high`, clockwise.
fn en(x0: i16, x1: i16, bottom: i16, top: i16, stem: i16, low: i16, high: i16) -> Vec<Contour> {
    let (a, b) = (x0 + stem, x1 - stem);
    vec![reversed(vec![
        (x0, bottom, true),
        (a, bottom, true),
        (a, low, true),
        (b, low, true),
        (b, bottom, true),
        (x1, bottom, true),
        (x1, top, true),
        (b, top, true),
        (b, high, true),
        (a, high, true),
        (a, top, true),
        (x0, top, true),
    ])]
}

/// A т of one contour: a bar from `x0` to `x1`, `bar` thick below `top`, on a
/// stem `stem` wide centred under it from `bottom`, clockwise.
fn te(x0: i16, x1: i16, bottom: i16, top: i16, bar: i16, stem: i16) -> Vec<Contour> {
    let (s0, s1) = ((x0 + x1 - stem) / 2, (x0 + x1 + stem) / 2);
    let under = top - bar;
    vec![reversed(vec![
        (s0, bottom, true),
        (s1, bottom, true),
        (s1, under, true),
        (x1, under, true),
        (x1, top, true),
        (x0, top, true),
        (x0, under, true),
        (s0, under, true),
    ])]
}

/// The zone of `kind` at `flat`, its round characters `overshoot` past it.
fn zone(kind: ZoneKind, flat: i16, overshoot: i16) -> Zone {
    Zone {
        kind,
        flat: f64::from(flat),
        overshoot: f64::from(overshoot),
    }
}

/// Greek and Cyrillic letters, by name, as the design's table lists them.
mod letters {
    pub const KAPPA: char = '\u{03BA}';
    pub const PI: char = '\u{03C0}';
    pub const OMICRON: char = '\u{03BF}';
    pub const RHO: char = '\u{03C1}';
    pub const PHI: char = '\u{03C6}';
    pub const IOTA: char = '\u{03B9}';
    pub const CAPITAL_ETA: char = '\u{0397}';
    pub const CAPITAL_EPSILON: char = '\u{0395}';
    pub const CAPITAL_ZETA: char = '\u{0396}';
    pub const CAPITAL_OMICRON: char = '\u{039F}';
    pub const CAPITAL_IOTA: char = '\u{0399}';
    pub const HA: char = '\u{0445}';
    pub const EN: char = '\u{043D}';
    pub const O: char = '\u{043E}';
    pub const ER: char = '\u{0440}';
    pub const TE: char = '\u{0442}';
    pub const CAPITAL_EN: char = '\u{041D}';
    pub const CAPITAL_IE: char = '\u{0415}';
    pub const CAPITAL_O: char = '\u{041E}';
    pub const CAPITAL_TE: char = '\u{0422}';
}
use letters::*;

#[test]
fn the_x_height_is_measured_from_the_faces_own_x() {
    // `OS/2` version 2 states an x-height of 480 (`sxHeight`), which is not
    // where either face's own `x` stands.
    let mut os2 = vec![0u8; 96];
    os2[0..2].copy_from_slice(&2u16.to_be_bytes());
    os2[86..88].copy_from_slice(&480i16.to_be_bytes());
    for (units_per_em, top, round) in [(1_000u16, 517i16, 529i16), (2_048, 1_059, 1_083)] {
        let bytes = face(
            units_per_em,
            &[
                glyph(&['x'], block(40, 560, 0, top)),
                glyph(&['o'], ring(40, 560, -12, round, 90)),
            ],
            &[(*b"OS/2", os2.clone())],
        );
        let sfnt = Sfnt::parse(&bytes).expect("the test face parses");
        let analysis = FaceAnalysis::of_truetype(&sfnt);
        assert_eq!(analysis.units_per_em(), f64::from(units_per_em));
        let latin = analysis.metrics(WritingSystem::Latin);
        // With no `z`, the x-height is the `x`'s top alone, and the `o`
        // passes it by what the test drew.
        assert_eq!(
            latin.zone(ZoneKind::XHeight),
            Some(&zone(ZoneKind::XHeight, top, round - top)),
            "at {units_per_em} units an em"
        );
        assert_eq!(
            latin.zone(ZoneKind::Baseline),
            Some(&zone(ZoneKind::Baseline, 0, 12))
        );
        // The `x` the face draws decides it: drawn 30 units lower, so is the
        // zone.
        let lower = measured(
            units_per_em,
            &[
                glyph(&['x'], block(40, 560, 0, top - 30)),
                glyph(&['o'], ring(40, 560, -12, round, 90)),
            ],
        );
        assert_eq!(
            lower.metrics(WritingSystem::Latin).zone(ZoneKind::XHeight),
            Some(&zone(ZoneKind::XHeight, top - 30, round - top + 30))
        );
    }
}

#[test]
fn each_zone_comes_from_its_reference_glyphs_with_its_overshoot() {
    let glyphs = |capital_o_top: i16| {
        vec![
            glyph(&['x'], block(40, 460, 0, 500)),
            glyph(&['z'], zee(40, 460, -2, 496, 70, 60)),
            glyph(&['H'], block(60, 640, 0, 700)),
            glyph(&['E'], block(70, 560, 3, 702)),
            glyph(&['Z'], zee(40, 560, 0, 698, 84, 80)),
            glyph(&['o'], ring(40, 460, -12, 510, 80)),
            glyph(&['O'], ring(40, 660, -15, capital_o_top, 90)),
            glyph(&['b'], block(60, 500, 0, 745)),
            glyph(&['d'], block(40, 480, 0, 750)),
            glyph(&['h'], block(60, 480, 0, 752)),
            glyph(&['k'], block(60, 470, 0, 760)),
            glyph(&['l'], block(80, 180, 0, 748)),
            glyph(&['p'], block(60, 480, -210, 500)),
            glyph(&['q'], block(40, 460, -205, 500)),
        ]
    };
    let analysis = measured(1_000, &glyphs(716));
    let latin = analysis.metrics(WritingSystem::Latin);
    assert_eq!(
        latin.zones,
        vec![
            // The bottoms of x, z, H and E are 0, -2, 0 and 3: the lower of
            // the two middle values is 0. Those of o and O are -12 and -15:
            // the lower, -15, is 15 below it.
            zone(ZoneKind::Baseline, 0, 15),
            // The tops of x and z are 500 and 496: the lower, 496; the o's
            // top, 510, is 14 above it.
            zone(ZoneKind::XHeight, 496, 14),
            // H, E and Z: 700, 702 and 698, the middle 700; the O's top 716.
            zone(ZoneKind::CapHeight, 700, 16),
            // b, d, h, k and l: 745, 750, 752, 760 and 748, the middle 750,
            // and no round character.
            zone(ZoneKind::Ascender, 750, 0),
            // p and q: -210 and -205, the lower -210.
            zone(ZoneKind::Descender, -210, 0),
        ]
    );
    // A bottom zone's round characters reach below it, a top zone's above.
    assert_eq!(latin.zone(ZoneKind::Baseline).map(Zone::reach), Some(-15.0));
    assert_eq!(latin.zone(ZoneKind::XHeight).map(Zone::reach), Some(510.0));
    // An O whose top does not pass the cap height's flat position leaves
    // that zone flat, and the baseline's overshoot as it was.
    let flat = measured(1_000, &glyphs(696));
    let latin = flat.metrics(WritingSystem::Latin);
    assert_eq!(
        latin.zone(ZoneKind::CapHeight),
        Some(&zone(ZoneKind::CapHeight, 700, 0))
    );
    assert_eq!(
        latin.zone(ZoneKind::Baseline),
        Some(&zone(ZoneKind::Baseline, 0, 15))
    );
}

#[test]
fn the_standard_stems_are_the_reference_glyphs_stems() {
    // The `l` is a stem 96 wide on a foot serif 72 past it on either side:
    // its serif is a stem 240 wide, and the narrower is the standard. The
    // `z`'s bars are 70 and 60 thick, its `Z`'s 84 and 80; the `I` is 110
    // wide.
    let l = || ell(130, 226, 0, 750, 40, 72);
    let i = || block(60, 170, 0, 700);
    let z = || zee(40, 460, 0, 500, 70, 60);
    let capital_z = || zee(40, 560, 0, 700, 84, 80);
    let stems = |analysis: &FaceAnalysis| {
        let latin = analysis.metrics(WritingSystem::Latin);
        (latin.vertical_stem, latin.horizontal_stem)
    };

    let whole = measured(
        1_000,
        &[
            glyph(&['l'], l()),
            glyph(&['I'], i()),
            glyph(&['z'], z()),
            glyph(&['Z'], capital_z()),
        ],
    );
    assert_eq!(stems(&whole), (Some(96.0), Some(60.0)));

    // Without `l` and `z`, the `I` and the `Z` give them.
    let capitals = measured(1_000, &[glyph(&['I'], i()), glyph(&['Z'], capital_z())]);
    assert_eq!(stems(&capitals), (Some(110.0), Some(80.0)));

    // An `l` that slants has no vertical stem, and a `z` with no outline is
    // one the face lacks: the `I` and the `Z` give them again.
    let wanting = measured(
        1_000,
        &[
            glyph(&['l'], slant(100, 200, 200, 0, 750)),
            glyph(&['I'], i()),
            glyph(&['z'], Vec::new()),
            glyph(&['Z'], capital_z()),
        ],
    );
    assert_eq!(stems(&wanting), (Some(110.0), Some(80.0)));

    // With none of them, neither is measured.
    let none = measured(1_000, &[glyph(&['x'], block(40, 460, 0, 500))]);
    assert_eq!(stems(&none), (None, None));
}

#[test]
fn a_face_missing_a_reference_character_gets_no_zone_from_it() {
    // No b, d, h, k, p, q, H or o; the `x` has no outline.
    let analysis = measured(
        1_000,
        &[
            glyph(&['x'], Vec::new()),
            glyph(&['z'], zee(40, 460, -2, 496, 70, 60)),
            glyph(&['E'], block(70, 560, 3, 702)),
            glyph(&['Z'], zee(40, 560, 0, 698, 84, 80)),
            glyph(&['O'], ring(40, 660, -15, 716, 90)),
            glyph(&['l'], block(80, 180, 0, 748)),
        ],
    );
    let latin = analysis.metrics(WritingSystem::Latin);
    assert_eq!(
        latin.zones,
        vec![
            // From z and E alone, -2 and 3, the lower; and from O alone.
            zone(ZoneKind::Baseline, -2, 13),
            // From z alone, and flat: the face has no `o`.
            zone(ZoneKind::XHeight, 496, 0),
            // From E and Z, 702 and 698, the lower; and from O.
            zone(ZoneKind::CapHeight, 698, 18),
            // From l alone.
            zone(ZoneKind::Ascender, 748, 0),
            // No descender: the face has neither p nor q.
        ]
    );
    assert_eq!(latin.zone(ZoneKind::Descender), None);
    assert_eq!(latin.vertical_stem, Some(100.0));
    assert_eq!(latin.horizontal_stem, Some(60.0));
    // The face has no Greek or Cyrillic character at all.
    assert_eq!(analysis.metrics(WritingSystem::Greek), &Metrics::default());
    assert_eq!(
        analysis.metrics(WritingSystem::Cyrillic),
        &Metrics::default()
    );

    // Neither `x` nor `z`: no x-height, though the `o` is there to pass one.
    let analysis = measured(
        1_000,
        &[
            glyph(&['H'], block(60, 640, 0, 700)),
            glyph(&['E'], block(70, 560, 3, 702)),
            glyph(&['o'], ring(40, 460, -12, 510, 80)),
        ],
    );
    let latin = analysis.metrics(WritingSystem::Latin);
    assert_eq!(latin.zone(ZoneKind::XHeight), None);
    assert_eq!(
        latin.zones,
        vec![
            zone(ZoneKind::Baseline, 0, 12),
            zone(ZoneKind::CapHeight, 700, 0),
        ]
    );
    assert_eq!((latin.vertical_stem, latin.horizontal_stem), (None, None));
}

#[test]
fn latin_zones_and_stems_are_measured() {
    // At 2 048 units an em: a stem is at least 40.96 long and at most 512
    // wide.
    let analysis = measured(
        2_048,
        &[
            glyph(&['x'], block(80, 940, 0, 1_062)),
            glyph(&['z'], zee(80, 940, 0, 1_062, 150, 132)),
            glyph(&['H'], block(120, 1_300, 0, 1_466)),
            glyph(&['E'], block(140, 1_150, 0, 1_466)),
            glyph(&['Z'], zee(80, 1_150, 0, 1_466, 170, 160)),
            glyph(&['o'], ring(80, 940, -26, 1_088, 170)),
            glyph(&['O'], ring(80, 1_350, -30, 1_496, 190)),
            glyph(&['b'], block(120, 1_000, 0, 1_556)),
            glyph(&['d'], block(80, 960, 0, 1_556)),
            glyph(&['h'], block(120, 960, 0, 1_556)),
            glyph(&['k'], block(120, 950, 0, 1_556)),
            glyph(&['l'], ell(260, 450, 0, 1_556, 80, 120)),
            glyph(&['p'], block(120, 960, -426, 1_062)),
            glyph(&['q'], block(80, 920, -426, 1_062)),
            glyph(&['I'], block(140, 360, 0, 1_466)),
        ],
    );
    let latin = analysis.metrics(WritingSystem::Latin);
    assert_eq!(
        latin.zones,
        vec![
            zone(ZoneKind::Baseline, 0, 30),
            zone(ZoneKind::XHeight, 1_062, 26),
            zone(ZoneKind::CapHeight, 1_466, 30),
            zone(ZoneKind::Ascender, 1_556, 0),
            zone(ZoneKind::Descender, -426, 0),
        ]
    );
    // The `l`'s stem, 190 wide, and not its serif, 430; the `z`'s top bar.
    assert_eq!(latin.vertical_stem, Some(190.0));
    assert_eq!(latin.horizontal_stem, Some(132.0));
    let sfnt_bytes = face(
        2_048,
        &[glyph(&['x', '\u{0445}'], block(80, 940, 0, 1_062))],
        &[],
    );
    let sfnt = Sfnt::parse(&sfnt_bytes).expect("the test face parses");
    let shared = FaceAnalysis::of_truetype(&sfnt);
    // A glyph `x` and the Cyrillic х both reach is Latin's, the lower.
    assert_eq!(shared.system_of(1), Some(WritingSystem::Latin));
    assert_eq!(shared.system_of(0), None, "no character reaches .notdef");
}

#[test]
fn greek_zones_and_stems_are_measured() {
    let analysis = measured(
        1_000,
        &[
            glyph(&[KAPPA], block(70, 470, 0, 505)),
            glyph(&[CAPITAL_ETA], block(80, 660, 0, 712)),
            glyph(&[CAPITAL_EPSILON], block(80, 580, -1, 708)),
            glyph(&[CAPITAL_ZETA], zee(40, 580, 0, 710, 80, 76)),
            glyph(&[OMICRON], ring(40, 460, -13, 511, 80)),
            glyph(&[CAPITAL_OMICRON], ring(40, 680, -16, 726, 90)),
            glyph(&[PI], pi(30, 470, 0, 500, 62, 74, 70)),
            glyph(&[RHO], block(60, 470, -215, 500)),
            glyph(&[PHI], block(40, 560, -220, 700)),
            glyph(&[IOTA], block(90, 176, 0, 500)),
            glyph(&[CAPITAL_IOTA], block(70, 186, 0, 712)),
            // A Latin x drawn lower than any Greek letter, which no Greek
            // zone reads.
            glyph(&['x'], block(40, 460, 0, 470)),
        ],
    );
    let greek = analysis.metrics(WritingSystem::Greek);
    assert_eq!(
        greek.zones,
        vec![
            // κ, Η and Ε stand at 0, 0 and -1; ο and Ο reach -13 and -16.
            zone(ZoneKind::Baseline, 0, 16),
            // κ and π: 505 and 500, the lower; ο reaches 511.
            zone(ZoneKind::XHeight, 500, 11),
            // Η, Ε and Ζ: 712, 708 and 710, the middle; Ο reaches 726.
            zone(ZoneKind::CapHeight, 710, 16),
            // ρ and φ: -215 and -220, the lower. Greek has no ascender zone.
            zone(ZoneKind::Descender, -220, 0),
        ]
    );
    // ι is 86 wide; π's bar is 62 thick.
    assert_eq!(greek.vertical_stem, Some(86.0));
    assert_eq!(greek.horizontal_stem, Some(62.0));
    let latin = analysis.metrics(WritingSystem::Latin);
    assert_eq!(
        latin.zone(ZoneKind::XHeight),
        Some(&zone(ZoneKind::XHeight, 470, 0))
    );
}

#[test]
fn cyrillic_zones_and_stems_are_measured() {
    let bytes = face(
        1_000,
        &[
            glyph(&[HA], block(50, 450, 0, 498)),
            glyph(&[EN], en(60, 440, 0, 500, 80, 220, 290)),
            glyph(&[CAPITAL_EN], en(70, 630, 0, 700, 92, 320, 395)),
            glyph(&[CAPITAL_IE], block(80, 560, 2, 702)),
            // The Latin o and the Cyrillic о on one glyph.
            glyph(&['o', O], ring(40, 460, -11, 509, 80)),
            glyph(&[CAPITAL_O], ring(40, 660, -14, 714, 90)),
            glyph(&[ER], block(60, 480, -205, 500)),
            glyph(&[TE], te(40, 460, 0, 500, 66, 80)),
            glyph(&[CAPITAL_TE], te(30, 570, 0, 700, 76, 90)),
            // A Hebrew letter, of no writing system measured.
            glyph(&['\u{05D0}'], block(40, 460, 0, 500)),
        ],
        &[],
    );
    let sfnt = Sfnt::parse(&bytes).expect("the test face parses");
    let analysis = FaceAnalysis::of_truetype(&sfnt);
    let cyrillic = analysis.metrics(WritingSystem::Cyrillic);
    assert_eq!(
        cyrillic.zones,
        vec![
            // х, н, Н and Е stand at 0, 0, 0 and 2; о and О reach -11 and
            // -14.
            zone(ZoneKind::Baseline, 0, 14),
            // х and н: 498 and 500, the lower; о reaches 509.
            zone(ZoneKind::XHeight, 498, 11),
            // Н and Е: 700 and 702, the lower; О reaches 714.
            zone(ZoneKind::CapHeight, 700, 14),
            // р alone. Cyrillic has no ascender zone.
            zone(ZoneKind::Descender, -205, 0),
        ]
    );
    // н's stems are 80 wide; т's bar is 66 thick.
    assert_eq!(cyrillic.vertical_stem, Some(80.0));
    assert_eq!(cyrillic.horizontal_stem, Some(66.0));
    let id = |c: char| sfnt.glyph_for_char(c).expect("the face maps it");
    // The shared glyph is Latin's, its lowest character's.
    assert_eq!(analysis.system_of(id(O)), Some(WritingSystem::Latin));
    assert_eq!(analysis.system_of(id(HA)), Some(WritingSystem::Cyrillic));
    assert_eq!(analysis.system_of(id('\u{05D0}')), None);
}

/// A point of an outline drawn segment by segment: across and up in font
/// units, and on the curve.
type Q = (f64, f64, bool);

/// The outline of `contours`, each from its first point, which is on the
/// curve: a line to each point on the curve that follows one, a quadratic
/// through one point off the curve and a cubic through two, the last back to
/// the first, and a close.
fn drawn(contours: &[Vec<Q>]) -> Outline {
    let mut drawn = Outline::default();
    for contour in contours {
        let (x, y, _) = contour[0];
        drawn.push(outline::Segment::MoveTo { x, y });
        let mut off: Vec<(f64, f64)> = Vec::new();
        for &(x, y, on) in contour[1..].iter().chain(&contour[..1]) {
            if !on {
                off.push((x, y));
                continue;
            }
            drawn.push(match off[..] {
                [] => outline::Segment::LineTo { x, y },
                [(cx, cy)] => outline::Segment::QuadTo { cx, cy, x, y },
                [(c1x, c1y), (c2x, c2y)] => outline::Segment::CurveTo {
                    c1x,
                    c1y,
                    c2x,
                    c2y,
                    x,
                    y,
                },
                _ => panic!("a test contour has at most two points off the curve in a row"),
            });
            off.clear();
        }
        drawn.push(outline::Segment::Close);
    }
    drawn
}

/// A segment as a test states it: its edge, its position, the extent along
/// it from `low` to `high`, and whether it is round.
type Found = (Edge, f64, f64, f64, bool);

/// `analysis`'s segments as tests state them, in a fixed order.
fn found(analysis: &GlyphAnalysis) -> Vec<Found> {
    sorted(
        analysis
            .segments
            .iter()
            .map(|s| (s.edge, s.position, s.low, s.high, s.round))
            .collect(),
    )
}

/// Segments as tests state them, by edge, then position, then extent.
fn sorted(mut segments: Vec<Found>) -> Vec<Found> {
    segments.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.total_cmp(&b.1))
            .then(a.2.total_cmp(&b.2))
    });
    segments
}

/// A stem as a test states it: whether it is horizontal, its low and high
/// edges' positions and its width.
type Paired = (bool, f64, f64, f64);

/// `analysis`'s stems as tests state them, in a fixed order.
fn paired(analysis: &GlyphAnalysis) -> Vec<Paired> {
    let mut stems: Vec<Paired> = analysis
        .stems
        .iter()
        .map(|stem| {
            let position = |at: usize| analysis.segments[at].position;
            (
                stem.horizontal,
                position(stem.low),
                position(stem.high),
                stem.width,
            )
        })
        .collect();
    stems.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(a.1.total_cmp(&b.1))
            .then(a.2.total_cmp(&b.2))
    });
    stems
}

/// The D most glyph tests analyse, its outer contour anticlockwise: a stem
/// from 0 to 100 across, bars from 0 to 100 and 600 to 700 up, and a bowl
/// whose outside reaches 600 and inside 500, through two quadratic curves
/// whose control points are its corners.
fn quadratic_d() -> Vec<Contour> {
    vec![
        vec![
            (0, 0, true),
            (300, 0, true),
            (600, 0, false),
            (600, 350, true),
            (600, 700, false),
            (300, 700, true),
            (0, 700, true),
        ],
        vec![
            (100, 100, true),
            (100, 600, true),
            (300, 600, true),
            (500, 600, false),
            (500, 350, true),
            (500, 100, false),
            (300, 100, true),
        ],
    ]
}

/// The same D's bowl drawn with cubic curves, as a CFF or Type 1 program
/// draws it: each handle level or plumb, 165 long outside and 110 inside, its
/// end 165 or 160 from the extreme it leaves.
fn cubic_d() -> Vec<Vec<Q>> {
    vec![
        vec![
            (0.0, 0.0, true),
            (300.0, 0.0, true),
            (465.0, 0.0, false),
            (600.0, 185.0, false),
            (600.0, 350.0, true),
            (600.0, 515.0, false),
            (465.0, 700.0, false),
            (300.0, 700.0, true),
            (0.0, 700.0, true),
        ],
        vec![
            (100.0, 100.0, true),
            (100.0, 600.0, true),
            (300.0, 600.0, true),
            (410.0, 600.0, false),
            (500.0, 510.0, false),
            (500.0, 350.0, true),
            (500.0, 190.0, false),
            (410.0, 100.0, false),
            (300.0, 100.0, true),
        ],
    ]
}

/// The first glyph of a face of `contours` at 1 000 units an em, read through
/// `glyf` as the format states it.
fn truetype_outline(contours: Vec<Contour>) -> Outline {
    let bytes = face(1_000, &[glyph(&['D'], contours)], &[]);
    let sfnt = Sfnt::parse(&bytes).expect("the test face parses");
    glyf::outline(&sfnt, 1).expect("glyf reads every glyph")
}

#[test]
fn segments_are_found_where_the_test_drew_them() {
    // Through `glyf`: the D's straight edges are not round, and the runs its
    // curves' control points lie on are.
    let quadratic = sorted(vec![
        (Edge::Bottom, 0.0, 0.0, 600.0, true),
        (Edge::Top, 700.0, 0.0, 600.0, true),
        (Edge::Left, 0.0, 0.0, 700.0, false),
        (Edge::Right, 600.0, 0.0, 700.0, true),
        // The counter: the bars' inner sides, the stem's right side and the
        // bowl's inside.
        (Edge::Top, 100.0, 100.0, 500.0, true),
        (Edge::Bottom, 600.0, 100.0, 500.0, true),
        (Edge::Right, 100.0, 100.0, 600.0, false),
        (Edge::Left, 500.0, 100.0, 600.0, true),
    ]);
    let d = quadratic_d();
    for contours in [d.clone(), d.into_iter().map(reversed).collect()] {
        let analysis = GlyphAnalysis::new(&truetype_outline(contours), 1_000.0, &[]);
        assert_eq!(found(&analysis), quadratic);
    }

    // Drawn with cubics: the runs stop where the handles slant away.
    let cubic = sorted(vec![
        (Edge::Bottom, 0.0, 0.0, 465.0, true),
        (Edge::Top, 700.0, 0.0, 465.0, true),
        (Edge::Left, 0.0, 0.0, 700.0, false),
        (Edge::Right, 600.0, 185.0, 515.0, true),
        (Edge::Top, 100.0, 100.0, 410.0, true),
        (Edge::Bottom, 600.0, 100.0, 410.0, true),
        (Edge::Right, 100.0, 100.0, 600.0, false),
        (Edge::Left, 500.0, 190.0, 510.0, true),
    ]);
    let d = cubic_d();
    for contours in [d.clone(), d.into_iter().map(reversed).collect()] {
        let analysis = GlyphAnalysis::new(&drawn(&contours), 1_000.0, &[]);
        assert_eq!(found(&analysis), cubic);
    }

    // An edge one in fourteen off its axis is on it; one in thirteen is not.
    // A segment of one edge stands at its edge's midpoint.
    for (run, level) in [(280.0, true), (260.0, false)] {
        let slab = drawn(&[vec![
            (0.0, 0.0, true),
            (run, 20.0, true),
            (run, 120.0, true),
            (0.0, 100.0, true),
        ]]);
        let analysis = GlyphAnalysis::new(&slab, 1_000.0, &[]);
        let horizontal: Vec<&Segment> = analysis
            .segments
            .iter()
            .filter(|s| s.edge.is_horizontal())
            .collect();
        if level {
            assert_eq!(horizontal.len(), 2);
            for (segment, (edge, middle)) in horizontal
                .iter()
                .zip([(Edge::Bottom, 10.0), (Edge::Top, 110.0)])
            {
                assert_eq!(segment.edge, edge);
                assert!((segment.position - middle).abs() < 1e-9, "{segment:?}");
                assert_eq!((segment.low, segment.high), (0.0, run));
            }
        } else {
            assert!(horizontal.is_empty(), "{horizontal:?}");
        }
        // Its upright sides are segments either way.
        assert_eq!(analysis.segments.len() - horizontal.len(), 2);
    }

    // Lengths are against the em: 20 units is a segment at 1 000 units an
    // em, and not at 2 048, where the least is 40.96.
    let notch = drawn(&[vec![
        (0.0, 0.0, true),
        (600.0, 0.0, true),
        (600.0, 20.0, true),
        (0.0, 20.0, true),
    ]]);
    let at = |units_per_em: f64| {
        GlyphAnalysis::new(&notch, units_per_em, &[])
            .segments
            .iter()
            .filter(|s| !s.edge.is_horizontal())
            .count()
    };
    assert_eq!((at(1_000.0), at(2_048.0)), (2, 0));
}

#[test]
fn overlapping_opposite_segments_pair_into_stems() {
    // The D: its bars, its stem and its bowl, each 100 wide.
    let d = vec![
        (true, 0.0, 100.0, 100.0),
        (true, 600.0, 700.0, 100.0),
        (false, 0.0, 100.0, 100.0),
        (false, 500.0, 600.0, 100.0),
    ];
    let analysis = GlyphAnalysis::new(&truetype_outline(quadratic_d()), 1_000.0, &[]);
    assert_eq!(paired(&analysis), d);
    let analysis = GlyphAnalysis::new(&drawn(&cubic_d()), 1_000.0, &[]);
    assert_eq!(paired(&analysis), d);

    // A bar 80 thick sheared so its top overlaps its bottom by exactly half
    // their length is a stem; sheared one unit further it is not.
    let sheared = |shift: f64| {
        drawn(&[vec![
            (0.0, 0.0, true),
            (200.0, 0.0, true),
            (200.0 + shift, 80.0, true),
            (shift, 80.0, true),
        ]])
    };
    let analysis = GlyphAnalysis::new(&sheared(100.0), 1_000.0, &[]);
    assert_eq!(paired(&analysis), vec![(true, 0.0, 80.0, 80.0)]);
    let analysis = GlyphAnalysis::new(&sheared(101.0), 1_000.0, &[]);
    assert_eq!(paired(&analysis), vec![]);

    // A bar a quarter em thick is a stem, one unit thicker is not.
    let bar = |top: f64| {
        drawn(&[vec![
            (0.0, 0.0, true),
            (600.0, 0.0, true),
            (600.0, top, true),
            (0.0, top, true),
        ]])
    };
    let analysis = GlyphAnalysis::new(&bar(250.0), 1_000.0, &[]);
    assert_eq!(paired(&analysis), vec![(true, 0.0, 250.0, 250.0)]);
    let analysis = GlyphAnalysis::new(&bar(251.0), 1_000.0, &[]);
    assert_eq!(paired(&analysis), vec![]);

    // Two bars stacked edge to edge: the top of one and the bottom of the
    // other are no distance apart and make no stem; each bar is one.
    let rectangle = |x0: f64, x1: f64, y0: f64, y1: f64| {
        vec![
            (x0, y0, true),
            (x1, y0, true),
            (x1, y1, true),
            (x0, y1, true),
        ]
    };
    let stacked = drawn(&[
        rectangle(0.0, 600.0, 0.0, 100.0),
        rectangle(0.0, 600.0, 100.0, 200.0),
    ]);
    let analysis = GlyphAnalysis::new(&stacked, 1_000.0, &[]);
    assert_eq!(
        paired(&analysis),
        vec![(true, 0.0, 100.0, 100.0), (true, 100.0, 200.0, 100.0)]
    );

    // Each must be the other's nearest. A bar from 20 to 120 overlapping one
    // from 0 to 50: the lower bar's bottom is nearest the top at 50, but that
    // top is nearer the bottom at 20, and those two pair; the bottom at 0 and
    // the top at 120 stay single edges.
    let crossed = drawn(&[
        rectangle(0.0, 400.0, 0.0, 50.0),
        rectangle(100.0, 300.0, 20.0, 120.0),
    ]);
    let analysis = GlyphAnalysis::new(&crossed, 1_000.0, &[]);
    let horizontal: Vec<Paired> = paired(&analysis).into_iter().filter(|s| s.0).collect();
    assert_eq!(horizontal, vec![(true, 20.0, 50.0, 30.0)]);

    // Of two as near, the one found first. A π's bar, 62 thick, has the
    // underside of its bar three times over, left of, between and right of
    // its legs, each 62 below its top: the first the contour reaches pairs,
    // and the others stay single edges.
    let analysis = GlyphAnalysis::new(
        &truetype_outline(pi(30, 470, 0, 500, 62, 74, 70)),
        1_000.0,
        &[],
    );
    let undersides: Vec<usize> = (0..analysis.segments.len())
        .filter(|&at| {
            let s = analysis.segments[at];
            s.edge == Edge::Bottom && s.position == 438.0
        })
        .collect();
    assert_eq!(undersides.len(), 3);
    let bar: Vec<&Stem> = analysis.stems.iter().filter(|s| s.horizontal).collect();
    assert_eq!(bar.len(), 1);
    assert_eq!(bar[0].low, undersides[0]);
    assert_eq!(bar[0].width, 62.0);
}

#[test]
fn an_edge_inside_a_zone_is_linked_to_it() {
    // The face's Latin zones: the baseline from -12 to 0, the x-height from
    // 500 to 512, the cap height from 700 to 714, the ascender at 722 and the
    // descender at -200; a hundredth of an em is 10.
    let probe = || {
        let mut contours = Vec::new();
        for (i, (bottom, top)) in [
            (-6, 506),
            (8, 521),
            (-23, 523),
            (-209, 716),
            (-191, 719),
            (5, 718),
            (500, 600),
            (10, 522),
        ]
        .into_iter()
        .enumerate()
        {
            let x0 = 400 * i as i16;
            contours.extend(block(x0, x0 + 300, bottom, top));
        }
        contours
    };
    let bytes = face(
        1_000,
        &[
            glyph(&['x'], block(40, 460, 0, 500)),
            glyph(&['H'], block(60, 640, 0, 700)),
            glyph(&['o'], ring(40, 460, -12, 512, 80)),
            glyph(&['O'], ring(40, 660, -12, 714, 90)),
            glyph(&['l'], block(80, 180, 0, 722)),
            glyph(&['p'], block(60, 480, -200, 500)),
            glyph(&['n'], probe()),
            glyph(&['\u{05D0}'], probe()),
        ],
        &[],
    );
    let sfnt = Sfnt::parse(&bytes).expect("the test face parses");
    let analysis = FaceAnalysis::of_truetype(&sfnt);
    let latin = analysis.metrics(WritingSystem::Latin);
    assert_eq!(
        latin.zones,
        vec![
            zone(ZoneKind::Baseline, 0, 12),
            zone(ZoneKind::XHeight, 500, 12),
            zone(ZoneKind::CapHeight, 700, 14),
            zone(ZoneKind::Ascender, 722, 0),
            zone(ZoneKind::Descender, -200, 0),
        ]
    );
    let id = |c: char| sfnt.glyph_for_char(c).expect("the face maps it");
    let links = |glyph: u16| {
        let outline = glyf::outline(&sfnt, glyph).expect("glyf reads every glyph");
        let glyph = analysis.glyph(glyph, &outline);
        assert!(
            glyph
                .segments
                .iter()
                .all(|s| s.edge.is_horizontal() || s.zone.is_none()),
            "no vertical edge is linked"
        );
        let mut links: Vec<(Edge, f64, Option<ZoneKind>)> = glyph
            .segments
            .iter()
            .filter(|s| s.edge.is_horizontal())
            .map(|s| (s.edge, s.position, s.zone))
            .collect();
        links.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        links
    };
    use ZoneKind::*;
    let expected = |linked: bool| {
        let to = |zone: ZoneKind| linked.then_some(zone);
        vec![
            // A bottom 9 below the descender, one 9 above it.
            (Edge::Bottom, -209.0, to(Descender)),
            (Edge::Bottom, -191.0, to(Descender)),
            // A bottom 11 below the baseline zone is out of it.
            (Edge::Bottom, -23.0, None),
            // A bottom inside the baseline zone, and three within 10 above
            // it, the last exactly 10.
            (Edge::Bottom, -6.0, to(Baseline)),
            (Edge::Bottom, 5.0, to(Baseline)),
            (Edge::Bottom, 8.0, to(Baseline)),
            (Edge::Bottom, 10.0, to(Baseline)),
            // A bottom at the x-height: no bottom zone is near.
            (Edge::Bottom, 500.0, None),
            // A top inside the x-height zone, and 9, 10 and 11 above it.
            (Edge::Top, 506.0, to(XHeight)),
            (Edge::Top, 521.0, to(XHeight)),
            (Edge::Top, 522.0, to(XHeight)),
            (Edge::Top, 523.0, None),
            (Edge::Top, 600.0, None),
            // Within reach of the cap height and the ascender: 716 is 2
            // past the one and 6 short of the other, 719 is 5 and 3, and 718
            // is 4 from each, where the first in order takes it.
            (Edge::Top, 716.0, to(CapHeight)),
            (Edge::Top, 718.0, to(CapHeight)),
            (Edge::Top, 719.0, to(Ascender)),
        ]
    };
    assert_eq!(links(id('n')), expected(true));
    // The same outline in a glyph of no writing system has no edge linked.
    assert_eq!(analysis.system_of(id('\u{05D0}')), None);
    assert_eq!(links(id('\u{05D0}')), expected(false));
}

#[test]
fn a_diagonal_or_a_round_makes_no_stem() {
    // A stroke slanting 200 up over 200 across, its ends a fifth of an em
    // apart: its slanting sides are no segment, and its level ends, which do
    // not overlap, are no stem.
    let diagonal = drawn(&[vec![
        (0.0, 0.0, true),
        (100.0, 0.0, true),
        (300.0, 200.0, true),
        (200.0, 200.0, true),
    ]]);
    let analysis = GlyphAnalysis::new(&diagonal, 1_000.0, &[]);
    assert_eq!(
        found(&analysis),
        sorted(vec![
            (Edge::Bottom, 0.0, 0.0, 100.0, false),
            (Edge::Top, 200.0, 200.0, 300.0, false),
        ])
    );
    assert_eq!(paired(&analysis), vec![]);

    // A ring drawn with its points on the curve at the diagonals and its
    // control points at its extremes: every edge of its polygon slants at
    // 45 degrees, so it has no segment, and no stem.
    let diamond = |c: f64, a: f64| {
        vec![
            (c + a, c + a, true),
            (c, c + 2.0 * a, false),
            (c - a, c + a, true),
            (c - 2.0 * a, c, false),
            (c - a, c - a, true),
            (c, c - 2.0 * a, false),
            (c + a, c - a, true),
            (c + 2.0 * a, c, false),
        ]
    };
    let ring = drawn(&[diamond(500.0, 200.0), reversed(diamond(500.0, 120.0))]);
    let analysis = GlyphAnalysis::new(&ring, 1_000.0, &[]);
    assert_eq!(analysis, GlyphAnalysis::default());

    // A disc 600 across, drawn through its extremes: its four sides are
    // round segments, more than a quarter em apart, so no stem.
    let disc = drawn(&[vec![
        (200.0, 400.0, true),
        (200.0, 100.0, false),
        (500.0, 100.0, true),
        (800.0, 100.0, false),
        (800.0, 400.0, true),
        (800.0, 700.0, false),
        (500.0, 700.0, true),
        (200.0, 700.0, false),
    ]]);
    let analysis = GlyphAnalysis::new(&disc, 1_000.0, &[]);
    assert_eq!(
        found(&analysis),
        sorted(vec![
            (Edge::Bottom, 100.0, 200.0, 800.0, true),
            (Edge::Top, 700.0, 200.0, 800.0, true),
            (Edge::Left, 200.0, 100.0, 700.0, true),
            (Edge::Right, 800.0, 100.0, 700.0, true),
        ])
    );
    assert_eq!(paired(&analysis), vec![]);
}

#[test]
fn a_hostile_contour_is_bounded() {
    // One contour of 2 000 steps, each 30 across and 30 up, back along the
    // diagonal: 4 000 runs long enough to be segments, of which the first
    // 256 are kept, in the order the contour runs.
    let mut stairs = vec![(0.0, 0.0, true)];
    for step in 0..2_000 {
        let (x, y) = (30.0 * f64::from(step), 30.0 * f64::from(step));
        stairs.push((x + 30.0, y, true));
        stairs.push((x + 30.0, y + 30.0, true));
    }
    let analysis = GlyphAnalysis::new(&drawn(&[stairs]), 1_000.0, &[]);
    assert_eq!(analysis.segments.len(), MAX_SEGMENTS);
    for (k, segment) in analysis.segments.iter().enumerate() {
        let step = 30.0 * (k / 2) as f64;
        let expected = if k % 2 == 0 {
            (Edge::Bottom, step, step, step + 30.0, false)
        } else {
            (Edge::Right, step + 30.0, step, step + 30.0, false)
        };
        assert_eq!(
            (
                segment.edge,
                segment.position,
                segment.low,
                segment.high,
                segment.round
            ),
            expected,
            "segment {k}"
        );
    }
    assert!(analysis.stems.is_empty(), "no top or left edge to pair");

    // 2 000 squares 30 wide, 30 apart: the first 64 make the 256 segments
    // kept, and their 128 stems are all that pair.
    let squares: Vec<Vec<Q>> = (0..2_000)
        .map(|i| {
            let x = 60.0 * f64::from(i);
            vec![
                (x, 0.0, true),
                (x + 30.0, 0.0, true),
                (x + 30.0, 30.0, true),
                (x, 30.0, true),
            ]
        })
        .collect();
    let analysis = GlyphAnalysis::new(&drawn(&squares), 1_000.0, &[]);
    assert_eq!(analysis.segments.len(), MAX_SEGMENTS);
    assert_eq!(analysis.stems.len(), 128);
    assert!(analysis.stems.iter().all(|stem| stem.width == 30.0));
    // Every segment kept is one of the first 64 squares': its `x` is short
    // of the 65th.
    assert!(analysis.segments.iter().all(|s| {
        let x = if s.edge.is_horizontal() {
            s.low
        } else {
            s.position
        };
        x < 60.0 * 64.0
    }));

    // An outline of more segments than an outline keeps is not read: one of
    // 65 536 is, one of 65 537 is not.
    let padded = |segments: usize| {
        let mut segments_of = vec![
            outline::Segment::MoveTo { x: 0.0, y: 0.0 },
            outline::Segment::LineTo { x: 600.0, y: 0.0 },
        ];
        // Each a line to the point already reached: an edge of no length.
        segments_of.resize(segments - 3, outline::Segment::LineTo { x: 600.0, y: 0.0 });
        segments_of.extend([
            outline::Segment::LineTo { x: 600.0, y: 100.0 },
            outline::Segment::LineTo { x: 0.0, y: 100.0 },
            outline::Segment::Close,
        ]);
        Outline {
            segments: segments_of,
        }
    };
    let read = GlyphAnalysis::new(&padded(1 << 16), 1_000.0, &[]);
    assert_eq!(read.segments.len(), 4);
    assert_eq!(paired(&read), vec![(true, 0.0, 100.0, 100.0)]);
    let unread = GlyphAnalysis::new(&padded((1 << 16) + 1), 1_000.0, &[]);
    assert_eq!(unread, GlyphAnalysis::default());

    // A contour reaching past 2^24 units, or to a coordinate that is not a
    // number, is passed over; the glyph's other contours are read.
    let square = vec![
        (0.0, 0.0, true),
        (600.0, 0.0, true),
        (600.0, 100.0, true),
        (0.0, 100.0, true),
    ];
    for wild in [16_777_217.0, f64::INFINITY, f64::NAN] {
        let far = vec![
            (0.0, 0.0, true),
            (wild, 0.0, true),
            (wild, 100.0, true),
            (0.0, 100.0, true),
        ];
        let analysis = GlyphAnalysis::new(&drawn(&[far, square.clone()]), 1_000.0, &[]);
        assert_eq!(
            found(&analysis),
            found(&GlyphAnalysis::new(
                &drawn(std::slice::from_ref(&square)),
                1_000.0,
                &[]
            )),
            "past the bound at {wild}"
        );
    }
    // At 2^24 itself the contour is read.
    let edge = vec![
        (0.0, 0.0, true),
        (16_777_216.0, 0.0, true),
        (16_777_216.0, 100.0, true),
        (0.0, 100.0, true),
    ];
    let analysis = GlyphAnalysis::new(&drawn(&[edge]), 1_000.0, &[]);
    assert_eq!(analysis.segments.len(), 4);
}

/// FT-04c's whole pixel, which the autohinter's fitting takes:
/// `floor(v + 1/2)`.
fn whole_pixel(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// I2: a position in pixels on 1/64 pixel, rounded half away from zero.
fn sixty_fourths(pixels: f64) -> f64 {
    (pixels * 64.0).round() / 64.0
}

/// S6 and S7: a stem `w` units wide at `scale` pixels a unit, in whole
/// pixels — its width snapped to `standard` where less than half a pixel from
/// it, rounded, and at least one.
fn stem_width(w: f64, standard: Option<f64>, scale: f64) -> f64 {
    let w = match standard {
        Some(standard) if ((standard - w) * scale).abs() < 0.5 => standard,
        _ => w,
    };
    whole_pixel(w * scale).max(1.0)
}

/// S9: a stem from `low` to `high`, `w` pixels wide at `scale`, with its
/// lower edge at `round(c − w/2)` for its centre `c` in pixels and its upper
/// edge `w` above.
fn centred(low: f64, high: f64, w: f64, scale: f64) -> (f64, f64) {
    let lower = whole_pixel((low + high) / 2.0 * scale - w / 2.0);
    (lower, lower + w)
}

/// I1: a point at `v` between the edges `(d0, f0)` and `(d1, f1)`, design
/// position and fitted pixel, moves linearly between them.
fn between(v: f64, (d0, f0): (f64, f64), (d1, f1): (f64, f64)) -> f64 {
    f0 + (v - d0) * (f1 - f0) / (d1 - d0)
}

/// I1: a point at `v` beyond the outermost edge `(d, f)` moves as that edge
/// moved.
fn beyond(v: f64, (d, f): (f64, f64), scale: f64) -> f64 {
    f + (v - d) * scale
}

/// The sizes fits are tested at, in 26.6: every quarter pixel from 8 to 16
/// pixels an em, and each whole size beyond to 160, where an overshoot of 12
/// units an em of 1 000 is kept as two pixels.
fn sizes() -> Vec<i32> {
    (8 * 64..=16 * 64)
        .step_by(16)
        .chain((17..=160).map(|pixels| pixels * 64))
        .collect()
}

/// `v` units of an em of 1 000 at `upem` units an em, to the nearest unit.
fn scaled(v: i16, upem: u16) -> i16 {
    (f64::from(v) * f64::from(upem) / 1_000.0).round() as i16
}

/// A Latin face's reference glyphs, drawn on an em of 1 000 units and scaled
/// to `upem`: the x-height at 517, which the `o` passes by 12; the baseline
/// at 0, which the `o` and the `O` pass by 12; the cap height at 700, which
/// the `O` passes by 14; the ascender at 750 and the descender at -210; the
/// `z`'s bars 70 and 60 thick, the narrower the standard horizontal stem; and
/// the `l`'s stem 96 wide, standing on a foot serif 40 thick.
fn latin(upem: u16) -> Vec<Glyph> {
    let u = |v: i16| scaled(v, upem);
    vec![
        glyph(&['x'], block(u(40), u(460), 0, u(517))),
        glyph(&['z'], zee(u(40), u(460), 0, u(517), u(70), u(60))),
        glyph(&['o'], ring(u(40), u(460), u(-12), u(529), u(80))),
        glyph(&['H'], en(u(70), u(630), 0, u(700), u(92), u(320), u(395))),
        glyph(&['E'], block(u(70), u(560), 0, u(700))),
        glyph(&['Z'], zee(u(40), u(560), 0, u(700), u(84), u(80))),
        glyph(&['O'], ring(u(40), u(660), u(-12), u(714), u(90))),
        glyph(&['b'], block(u(60), u(500), 0, u(750))),
        glyph(&['d'], block(u(40), u(480), 0, u(750))),
        glyph(&['h'], block(u(60), u(480), 0, u(750))),
        glyph(&['k'], block(u(60), u(470), 0, u(750))),
        glyph(&['l'], ell(u(130), u(226), 0, u(750), u(40), u(72))),
        glyph(&['p'], block(u(60), u(480), u(-210), u(517))),
        glyph(&['q'], block(u(40), u(460), u(-210), u(517))),
        glyph(&['I'], block(u(60), u(170), 0, u(700))),
    ]
}

/// A face built in the test and measured.
struct Measured {
    bytes: Vec<u8>,
    analysis: FaceAnalysis,
}

impl Measured {
    /// `glyphs` as a TrueType face of `upem` units an em, measured.
    fn new(upem: u16, glyphs: &[Glyph]) -> Measured {
        let bytes = face(upem, glyphs, &[]);
        let sfnt = Sfnt::parse(&bytes).expect("the test face parses");
        let analysis = FaceAnalysis::of_truetype(&sfnt);
        Measured { bytes, analysis }
    }

    fn sfnt(&self) -> Sfnt<'_> {
        Sfnt::parse(&self.bytes).expect("the test face parses")
    }

    /// The glyph `c` reaches.
    fn id(&self, c: char) -> u16 {
        self.sfnt().glyph_for_char(c).expect("the face maps it")
    }

    /// The outline of the glyph `c` reaches, through `glyf`.
    fn outline(&self, c: char) -> Outline {
        glyf::outline(&self.sfnt(), self.id(c)).expect("glyf reads every glyph")
    }

    /// The glyph `c` reaches, fitted at `ppem` pixels an em in 26.6.
    fn fit(&self, c: char, ppem: i32) -> Fitted {
        Fitted::new(&self.analysis, self.id(c), &self.outline(c), ppem)
    }
}

/// What a test computes a fit at a size from: one writing system's metrics,
/// as the face analysis measured them; `s`, pixels a font unit; and the
/// vertical scale that puts the system's x-height on a whole pixel,
/// `round(xh · s) / xh`, which is `s` where that rounds to 0 or the system
/// has no x-height.
struct Grid<'a> {
    metrics: &'a Metrics,
    s: f64,
    s_y: f64,
}

impl<'a> Grid<'a> {
    fn new(analysis: &'a FaceAnalysis, system: WritingSystem, ppem: i32) -> Grid<'a> {
        let metrics = analysis.metrics(system);
        let s = f64::from(ppem) / 64.0 / analysis.units_per_em();
        let s_y = metrics.zone(ZoneKind::XHeight).map_or(s, |x_height| {
            let pixels = whole_pixel(x_height.flat * s);
            if pixels == 0.0 {
                s
            } else {
                pixels / x_height.flat
            }
        });
        Grid { metrics, s, s_y }
    }

    fn zone(&self, kind: ZoneKind) -> &'a Zone {
        self.metrics
            .zone(kind)
            .unwrap_or_else(|| panic!("the face measures its {kind:?} zone"))
    }

    /// Where an edge at the zone's flat position goes: the whole pixel
    /// nearest it at the vertical scale.
    fn flat(&self, kind: ZoneKind) -> f64 {
        whole_pixel(self.zone(kind).flat * self.s_y)
    }

    /// Where a round edge at the zone's reach goes: `max(1, round(d · s_y))`
    /// pixels beyond its flat edge for its overshoot `d`, where `d · s_y` is
    /// at least half a pixel, and the flat edge where it is less.
    fn round(&self, kind: ZoneKind) -> f64 {
        let overshoot = self.zone(kind).overshoot * self.s_y;
        if overshoot < 0.5 {
            return self.flat(kind);
        }
        let out = whole_pixel(overshoot).max(1.0);
        if kind.is_top() {
            self.flat(kind) + out
        } else {
            self.flat(kind) - out
        }
    }

    /// A horizontal stem `w` units wide in whole pixels, at the vertical
    /// scale and snapped to the system's standard horizontal stem.
    fn across(&self, w: f64) -> f64 {
        stem_width(w, self.metrics.horizontal_stem, self.s_y)
    }

    /// A vertical stem `w` units wide in whole pixels, at `s` and snapped to
    /// the system's standard vertical stem.
    fn along(&self, w: f64) -> f64 {
        stem_width(w, self.metrics.vertical_stem, self.s)
    }
}

/// Every point of `outline`, in order: each segment's control points, then
/// its end.
fn points_of(outline: &Outline) -> Vec<(f64, f64)> {
    let mut points = Vec::new();
    for segment in &outline.segments {
        match *segment {
            outline::Segment::MoveTo { x, y } | outline::Segment::LineTo { x, y } => {
                points.push((x, y));
            }
            outline::Segment::QuadTo { cx, cy, x, y } => points.extend([(cx, cy), (x, y)]),
            outline::Segment::CurveTo {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => points.extend([(c1x, c1y), (c2x, c2y), (x, y)]),
            outline::Segment::Close => {}
        }
    }
    points
}

/// A glyph's outline in font units and the outline its fit answered, read
/// point by point.
struct Fitted {
    design: Vec<(f64, f64)>,
    fitted: Vec<(f64, f64)>,
}

impl Fitted {
    /// Glyph `glyph`, drawn as `outline`, fitted by `analysis` at `ppem`
    /// pixels an em in 26.6: the outline's own segments, each point moved.
    fn new(analysis: &FaceAnalysis, glyph: u16, outline: &Outline, ppem: i32) -> Fitted {
        let fitted = analysis
            .fit(glyph, outline, ppem)
            .unwrap_or_else(|| panic!("glyph {glyph} fits at {ppem}/64 pixels an em"));
        assert_eq!(fitted.segments.len(), outline.segments.len());
        for (fitted, design) in fitted.segments.iter().zip(&outline.segments) {
            assert_eq!(
                core::mem::discriminant(fitted),
                core::mem::discriminant(design),
                "the fit answers the outline's own segments"
            );
        }
        let (design, fitted) = (points_of(outline), points_of(&fitted));
        Fitted { design, fitted }
    }

    /// Where the points at design height `y` went: one height, since a point
    /// moves across the baseline by its own height alone.
    fn y(&self, y: f64) -> f64 {
        let mut heights = self
            .design
            .iter()
            .zip(&self.fitted)
            .filter(|(design, _)| design.1 == y)
            .map(|(_, fitted)| fitted.1);
        let height = heights
            .next()
            .unwrap_or_else(|| panic!("a point stands at {y}"));
        assert!(
            heights.all(|other| other == height),
            "every point at {y} goes to one height"
        );
        height
    }

    /// Where the points at design position `x` went: one position, since a
    /// point moves along the baseline by its own position alone.
    fn x(&self, x: f64) -> f64 {
        let mut places = self
            .design
            .iter()
            .zip(&self.fitted)
            .filter(|(design, _)| design.0 == x)
            .map(|(_, fitted)| fitted.0);
        let place = places
            .next()
            .unwrap_or_else(|| panic!("a point stands at {x} across"));
        assert!(
            places.all(|other| other == place),
            "every point at {x} across goes to one place"
        );
        place
    }

    /// Each point's design position along the baseline and where it went.
    fn along(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        self.design
            .iter()
            .zip(&self.fitted)
            .map(|(design, fitted)| (design.0, fitted.0))
    }
}

/// S12: edges in design order, each fitted above the next one held at it.
fn in_order(mut pixels: Vec<f64>) -> Vec<f64> {
    for i in (1..pixels.len()).rev() {
        if pixels[i - 1] > pixels[i] {
            pixels[i - 1] = pixels[i];
        }
    }
    pixels
}

#[test]
fn the_x_height_lands_on_a_pixel_boundary_at_every_size() {
    use WritingSystem::{Cyrillic, Greek, Latin};
    use ZoneKind::*;
    for upem in [1_000u16, 2_048] {
        let u = |v: i16| scaled(v, upem);
        let mut glyphs = latin(upem);
        glyphs.extend([
            // A Greek and a Cyrillic x-height of their own, 6 units above the
            // Latin one and 8 below it.
            glyph(&[KAPPA], block(u(70), u(470), 0, u(523))),
            glyph(&[PI], pi(u(30), u(470), 0, u(523), u(62), u(74), u(70))),
            glyph(&[HA], block(u(50), u(450), 0, u(509))),
            glyph(&[EN], en(u(60), u(440), 0, u(509), u(80), u(220), u(290))),
            // A Hebrew letter as tall as the x, of no writing system.
            glyph(&['\u{05D0}'], block(u(40), u(460), 0, u(517))),
        ]);
        let face = Measured::new(upem, &glyphs);
        let hebrew = f64::from(u(517));
        // A quarter, a half and three quarters of a pixel an em, where the
        // x-height rounds to no pixel and the scale is `s`; then 8 to 16 and
        // beyond.
        for ppem in [16, 32, 48].into_iter().chain(sizes()) {
            let at = format!("at {ppem}/64 px over {upem} units");
            let grid = Grid::new(&face.analysis, Latin, ppem);
            let x_height = grid.zone(XHeight);
            // The x-height lands on the whole pixel nearest it: at most half
            // a pixel from where `s` puts it.
            let row = grid.flat(XHeight);
            assert_eq!(row, whole_pixel(x_height.flat * grid.s), "{at}");
            assert!((row - x_height.flat * grid.s).abs() <= 0.5, "{at}");
            // Every flat top on it: the x's, the z's top bar's, the p's and
            // the q's.
            for c in ['x', 'z', 'p', 'q'] {
                assert_eq!(face.fit(c, ppem).y(x_height.flat), row, "{c} {at}");
            }
            // The o's round top passes it where its overshoot is kept.
            assert_eq!(
                face.fit('o', ppem).y(x_height.reach()),
                grid.round(XHeight),
                "{at}"
            );
            // The zones above it at the same scale: the cap height, which
            // the O's round top passes, and the ascender.
            let cap = grid.zone(CapHeight);
            for c in ['H', 'E', 'Z', 'I'] {
                assert_eq!(
                    face.fit(c, ppem).y(cap.flat),
                    grid.flat(CapHeight),
                    "{c} {at}"
                );
            }
            assert_eq!(
                face.fit('O', ppem).y(cap.reach()),
                grid.round(CapHeight),
                "{at}"
            );
            let ascender = grid.zone(Ascender).flat;
            for c in ['b', 'd', 'h', 'k', 'l'] {
                assert_eq!(
                    face.fit(c, ppem).y(ascender),
                    grid.flat(Ascender),
                    "{c} {at}"
                );
            }
            // A Greek and a Cyrillic letter land on their own system's
            // x-height.
            for (system, c) in [(Greek, KAPPA), (Greek, PI), (Cyrillic, HA), (Cyrillic, EN)] {
                let own = Grid::new(&face.analysis, system, ppem).zone(XHeight).flat;
                assert_eq!(
                    face.fit(c, ppem).y(own),
                    whole_pixel(own * grid.s),
                    "{c} {at}"
                );
            }
            // A letter of no writing system meets no zone and is scaled at
            // `s`.
            assert_eq!(
                face.fit('\u{05D0}', ppem).y(hebrew),
                sixty_fourths(hebrew * grid.s),
                "{at}"
            );
        }
    }
}

#[test]
fn horizontal_stems_land_on_the_grid_with_rounded_widths() {
    use ZoneKind::*;
    let mut glyphs = latin(1_000);
    // An equals sign of a hairline 12 units thick and a bar 47 thick, near no
    // zone.
    glyphs.push(glyph(
        &['='],
        [block(60, 460, 200, 212), block(60, 460, 300, 347)].concat(),
    ));
    let face = Measured::new(1_000, &glyphs);
    let standard = face
        .analysis
        .metrics(WritingSystem::Latin)
        .horizontal_stem
        .expect("the z's bars give the standard");
    assert_eq!(standard, 60.0);
    let (mut floored, mut snapped, mut kept) = (0, 0, 0);
    for ppem in sizes() {
        let grid = Grid::new(&face.analysis, WritingSystem::Latin, ppem);
        let (baseline, x_height, cap) = (
            grid.flat(Baseline),
            grid.flat(XHeight),
            grid.flat(CapHeight),
        );
        // Each stem by its glyph and edges, and where its fit puts them: a
        // stem with an edge in a zone by that edge, the other its width from
        // it — the z's bottom bar and the l's foot serif on the baseline, the
        // z's top bar from the x-height and the Z's from the cap height.
        let mut stems = vec![
            ('z', 0.0, 70.0, (baseline, baseline + grid.across(70.0))),
            ('l', 0.0, 40.0, (baseline, baseline + grid.across(40.0))),
            ('z', 457.0, 517.0, (x_height - grid.across(60.0), x_height)),
            ('Z', 620.0, 700.0, (cap - grid.across(80.0), cap)),
        ];
        // A stem in no zone by its centre: the H's crossbar and the equals
        // sign's two bars.
        for (c, low, high) in [
            ('H', 320.0, 395.0),
            ('=', 200.0, 212.0),
            ('=', 300.0, 347.0),
        ] {
            let edges = centred(low, high, grid.across(high - low), grid.s_y);
            stems.push((c, low, high, edges));
        }
        for (c, low, high, edges) in stems {
            let fitted = face.fit(c, ppem);
            let (bottom, top) = (fitted.y(low), fitted.y(high));
            assert_eq!(
                (bottom, top),
                edges,
                "{c}'s stem from {low} to {high} at {ppem}/64 px"
            );
            // Both edges on the grid, a whole number of pixels apart and at
            // least one.
            assert_eq!((bottom.fract(), top.fract()), (0.0, 0.0));
            assert!(top - bottom >= 1.0);
        }
        // The hairline is held to a pixel where it rounds to none, and the
        // crossbar, 75 units, snaps to the standard 60 where they are less
        // than half a pixel apart.
        if whole_pixel(12.0 * grid.s_y) == 0.0 {
            floored += 1;
        }
        if (15.0 * grid.s_y) < 0.5 {
            snapped += 1;
        } else {
            kept += 1;
        }
    }
    assert!(floored > 0 && snapped > 0 && kept > 0);

    // A face whose x-height is a fifth of an em: its x is a stem from the
    // baseline to the x-height, each edge placed by its own zone, and the
    // bottom moved down to hold a pixel where both round to one row.
    let low = Measured::new(1_000, &[glyph(&['x'], block(40, 460, 0, 200))]);
    let mut held = 0;
    for ppem in [64, 128, 160, 192].into_iter().chain(sizes()) {
        let grid = Grid::new(&low.analysis, WritingSystem::Latin, ppem);
        let (baseline, x_height) = (grid.flat(Baseline), grid.flat(XHeight));
        let x = low.fit('x', ppem);
        assert_eq!(
            (x.y(0.0), x.y(200.0)),
            (baseline.min(x_height - 1.0), x_height),
            "at {ppem}/64 px"
        );
        if x_height - 1.0 < baseline {
            held += 1;
        }
    }
    assert!(held > 0);
}

#[test]
fn the_baseline_stays_on_the_grid() {
    use ZoneKind::*;
    for upem in [1_000u16, 2_048] {
        let u = |v: i16| scaled(v, upem);
        let d: Vec<Contour> = quadratic_d()
            .into_iter()
            .map(|contour| {
                contour
                    .into_iter()
                    .map(|(x, y, on)| (u(x), u(y), on))
                    .collect()
            })
            .collect();
        let mut glyphs = latin(upem);
        glyphs.extend([
            // A D whose bars meet its bowl in curves with their control points
            // on the bars' outer lines: its bottom is round by glyph analysis's
            // rule, and stands on the baseline.
            glyph(&['D'], d),
            // Round bottoms 4 and 10 units below the baseline, the c's nearer
            // the baseline than the reach of the o's and the e's nearer that
            // reach, and a u's flat bottom 3 below it.
            glyph(&['c'], ring(u(40), u(440), u(-4), u(525), u(70))),
            glyph(&['e'], ring(u(40), u(440), u(-10), u(525), u(70))),
            glyph(&['u'], block(u(60), u(480), u(-3), u(517))),
        ]);
        let face = Measured::new(upem, &glyphs);
        let (mut kept, mut suppressed) = (0, 0);
        for ppem in sizes() {
            let at = format!("at {ppem}/64 px over {upem} units");
            let grid = Grid::new(&face.analysis, WritingSystem::Latin, ppem);
            let baseline = grid.zone(Baseline);
            // The baseline, at 0, stays at 0, and so does every bottom
            // standing on it: a stem's, a single edge's and the D's.
            assert_eq!((baseline.flat, grid.flat(Baseline)), (0.0, 0.0));
            for c in ['x', 'z', 'H', 'E', 'Z', 'I', 'b', 'd', 'h', 'k', 'l', 'D'] {
                assert_eq!(face.fit(c, ppem).y(0.0), 0.0, "{c} {at}");
            }
            // A flat bottom inside the zone goes to its flat edge, and so does
            // a round one nearer it than the zone's reach.
            assert_eq!(face.fit('u', ppem).y(f64::from(u(-3))), 0.0, "{at}");
            assert_eq!(face.fit('c', ppem).y(f64::from(u(-4))), 0.0, "{at}");
            // A round bottom at the reach, or nearer it, goes to the
            // overshoot where that is kept.
            let round = grid.round(Baseline);
            for (c, bottom) in [
                ('o', baseline.reach()),
                ('O', baseline.reach()),
                ('e', f64::from(u(-10))),
            ] {
                assert_eq!(face.fit(c, ppem).y(bottom), round, "{c} {at}");
            }
            if round < 0.0 {
                kept += 1;
            } else {
                suppressed += 1;
            }
            // The descender below it, at the same scale.
            let descender = grid.zone(Descender).flat;
            for c in ['p', 'q'] {
                assert_eq!(
                    face.fit(c, ppem).y(descender),
                    grid.flat(Descender),
                    "{c} {at}"
                );
            }
        }
        assert!(kept > 0 && suppressed > 0, "over {upem} units");
    }
}

#[test]
fn untouched_points_are_interpolated_between_fitted_edges() {
    use ZoneKind::*;
    let mut glyphs = latin(1_000);
    glyphs.extend([
        // An n of a column to the x-height and a ledge at 300: an edge in no
        // zone and in no stem, so no fitted edge.
        glyph(
            &['n'],
            vec![vec![
                (40, 0, true),
                (40, 517, true),
                (240, 517, true),
                (240, 300, true),
                (460, 300, true),
                (460, 0, true),
            ]],
        ),
        // A v with a spike 123 units above the x-height and one 150 below
        // the baseline, each tip on no edge.
        glyph(
            &['v'],
            vec![vec![
                (40, 0, true),
                (40, 517, true),
                (200, 517, true),
                (250, 640, true),
                (300, 517, true),
                (460, 517, true),
                (460, 0, true),
                (300, 0, true),
                (250, -150, true),
                (200, 0, true),
            ]],
        ),
        glyph(&['D'], quadratic_d()),
    ]);
    let face = Measured::new(1_000, &glyphs);
    // The D drawn with cubics, as a CFF or Type 1 program draws it, fitted as
    // the face's D.
    let cubic = drawn(&cubic_d());
    for ppem in sizes() {
        let at = format!("at {ppem}/64 px");
        let grid = Grid::new(&face.analysis, WritingSystem::Latin, ppem);
        let (baseline, x_height) = (grid.flat(Baseline), grid.flat(XHeight));
        // The o's sides, on the curve at 258, between its strokes' inner
        // edges, each a stroke's width inside a round edge at its zone's
        // overshoot.
        let stroke = grid.across(80.0);
        let lower = (68.0, grid.round(Baseline) + stroke);
        let upper = (449.0, grid.round(XHeight) - stroke);
        assert_eq!(
            face.fit('o', ppem).y(258.0),
            sixty_fourths(between(258.0, lower, upper)),
            "{at}"
        );
        // The n's ledge, between the baseline and the x-height.
        assert_eq!(
            face.fit('n', ppem).y(300.0),
            sixty_fourths(between(300.0, (0.0, baseline), (517.0, x_height))),
            "{at}"
        );
        // The v's tips, beyond the outermost edges, each moving as its edge
        // moved.
        let v = face.fit('v', ppem);
        assert_eq!(
            v.y(640.0),
            sixty_fourths(beyond(640.0, (517.0, x_height), grid.s_y)),
            "{at}"
        );
        assert_eq!(
            v.y(-150.0),
            sixty_fourths(beyond(-150.0, (0.0, baseline), grid.s_y)),
            "{at}"
        );
        // The cubic D's bowl, its handles off the curve and its points on it
        // alike, between the inner edges of its bars, which stand on the
        // baseline and hang from the cap height.
        let bar = grid.across(100.0);
        let lower = (100.0, baseline + bar);
        let upper = (600.0, grid.flat(CapHeight) - bar);
        let d = Fitted::new(&face.analysis, face.id('D'), &cubic, ppem);
        for y in [185.0, 190.0, 350.0, 510.0, 515.0] {
            assert_eq!(d.y(y), sixty_fourths(between(y, lower, upper)), "{y} {at}");
        }
    }
}

#[test]
fn a_fit_that_cannot_be_made_answers_none() {
    let face = Measured::new(1_000, &latin(1_000));
    let (x, outline) = (face.id('x'), face.outline('x'));
    assert!(face.analysis.fit(x, &outline, 12 * 64).is_some());
    // A size that is no number of pixels above zero.
    for ppem in [0, -64, i32::MIN] {
        assert!(face.analysis.fit(x, &outline, ppem).is_none(), "{ppem}");
    }
    // A face of no em to take a size from.
    for upem in [0.0, -1_000.0, f64::NAN, f64::INFINITY] {
        let analysis = FaceAnalysis::measure(upem, &[], |_| None);
        assert!(analysis.fit(0, &outline, 12 * 64).is_none(), "{upem}");
    }
    // A glyph with no segment: one that draws nothing, and a ring each of
    // whose edges slants.
    assert!(face.analysis.fit(x, &Outline::default(), 12 * 64).is_none());
    let diamond = |c: f64, a: f64| {
        vec![
            (c + a, c + a, true),
            (c, c + 2.0 * a, false),
            (c - a, c + a, true),
            (c - 2.0 * a, c, false),
            (c - a, c - a, true),
            (c, c - 2.0 * a, false),
            (c + a, c - a, true),
            (c + 2.0 * a, c, false),
        ]
    };
    let ring = drawn(&[diamond(500.0, 200.0), reversed(diamond(500.0, 120.0))]);
    assert!(face.analysis.fit(x, &ring, 12 * 64).is_none());
    // A point that is not finite, in a contour the analysis passes over
    // beside one it reads.
    let square = |side: f64| {
        vec![
            (0.0, 0.0, true),
            (side, 0.0, true),
            (side, side, true),
            (0.0, side, true),
        ]
    };
    for wild in [f64::NAN, f64::INFINITY] {
        let outline = drawn(&[square(wild), square(100.0)]);
        assert!(face.analysis.fit(x, &outline, 12 * 64).is_none(), "{wild}");
    }
    // A point that lands past 26.6's range: a square 2 000 units across at
    // the largest size a request can carry, which fits at 12 pixels an em.
    let plain = FaceAnalysis::measure(1_000.0, &[], |_| None);
    let large = drawn(&[square(2_000.0)]);
    assert!(plain.fit(0, &large, 12 * 64).is_some());
    assert!(plain.fit(0, &large, i32::MAX).is_none());
}

#[test]
fn vertical_stems_land_on_the_grid_with_rounded_widths() {
    for upem in [1_000u16, 2_048] {
        let u = |v: i16| scaled(v, upem);
        let mut glyphs = latin(upem);
        glyphs.extend([
            // An m of three legs 80 units wide, a bar 12 wide, and a w of two
            // stems 96 wide and 4 apart.
            glyph(
                &['m'],
                [
                    block(u(60), u(140), 0, u(517)),
                    block(u(260), u(340), 0, u(517)),
                    block(u(460), u(540), 0, u(517)),
                ]
                .concat(),
            ),
            glyph(&['|'], block(u(250), u(262), u(-100), u(750))),
            glyph(
                &['w'],
                [
                    block(u(100), u(196), 0, u(517)),
                    block(u(200), u(296), 0, u(517)),
                ]
                .concat(),
            ),
        ]);
        let face = Measured::new(upem, &glyphs);
        // The l's stem, and not its foot serif, is the standard.
        let standard = face
            .analysis
            .metrics(WritingSystem::Latin)
            .vertical_stem
            .expect("the l gives the standard");
        assert_eq!(standard, f64::from(u(226) - u(130)));
        let (mut floored, mut snapped, mut kept, mut held) = (0, 0, 0, 0);
        for ppem in sizes() {
            let at = format!("at {ppem}/64 px over {upem} units");
            let grid = Grid::new(&face.analysis, WritingSystem::Latin, ppem);
            // Each stem by its glyph and edges, as the glyph was drawn, placed
            // by its centre: the l's stem and the foot serif round it, the
            // I's, the H's two, the o's sides, the m's three legs and the bar.
            let (serif, leg, stroke) = (u(72), u(92), u(80));
            for (c, low, high) in [
                ('l', u(130), u(226)),
                ('l', u(130) - serif, u(226) + serif),
                ('I', u(60), u(170)),
                ('H', u(70), u(70) + leg),
                ('H', u(630) - leg, u(630)),
                ('o', u(40), u(40) + stroke),
                ('o', u(460) - stroke, u(460)),
                ('m', u(60), u(140)),
                ('m', u(260), u(340)),
                ('m', u(460), u(540)),
                ('|', u(250), u(262)),
            ] {
                let (low, high) = (f64::from(low), f64::from(high));
                let edges = centred(low, high, grid.along(high - low), grid.s);
                let fitted = face.fit(c, ppem);
                let (left, right) = (fitted.x(low), fitted.x(high));
                assert_eq!((left, right), edges, "{c}'s stem from {low} to {high} {at}");
                // Both edges on the grid, a whole number of pixels apart and
                // at least one.
                assert_eq!((left.fract(), right.fract()), (0.0, 0.0));
                assert!(right - left >= 1.0);
            }
            // The bar is held to a pixel where it rounds to none, and the I,
            // 14 units wider than the standard, snaps to it where they are
            // less than half a pixel apart.
            let s = grid.s;
            if whole_pixel(f64::from(u(262) - u(250)) * s) == 0.0 {
                floored += 1;
            }
            if ((f64::from(u(170) - u(60)) - standard) * s).abs() < 0.5 {
                snapped += 1;
            } else {
                kept += 1;
            }
            // The w's stems are held in order: where the first's right edge
            // would pass the second's left edge, it is held there.
            let stems = [(100, 196), (200, 296)].map(|(low, high)| {
                let (low, high) = (f64::from(u(low)), f64::from(u(high)));
                centred(low, high, grid.along(high - low), s)
            });
            let expected = in_order(vec![stems[0].0, stems[0].1, stems[1].0, stems[1].1]);
            let w = face.fit('w', ppem);
            let fitted: Vec<f64> = [100, 196, 200, 296]
                .into_iter()
                .map(|x| w.x(f64::from(u(x))))
                .collect();
            assert_eq!(fitted, expected, "{at}");
            assert!(fitted.iter().all(|x| x.fract() == 0.0));
            if stems[0].1 > stems[1].0 {
                held += 1;
            }
        }
        assert!(floored > 0 && snapped > 0 && kept > 0 && held > 0);
    }
}

#[test]
fn the_advance_is_treated_as_the_design_states() {
    // A t: a stem 96 units wide from 250 to 346, between two diamonds every
    // edge of which slants, so that each point left of the stem and right of
    // it stands on no edge. No advance is in the outline, and the expected
    // positions are about the glyph's origin, unmoved: its side bearing, 50
    // units, is a whole number of pixels at few sizes.
    let diamond = |x: i16| {
        vec![
            (x, 200, true),
            (x - 50, 300, true),
            (x, 400, true),
            (x + 50, 300, true),
        ]
    };
    let mut glyphs = latin(1_000);
    glyphs.push(glyph(
        &['t'],
        [
            vec![diamond(100)],
            block(250, 346, 0, 700),
            vec![diamond(500)],
        ]
        .concat(),
    ));
    let face = Measured::new(1_000, &glyphs);
    for ppem in sizes() {
        let at = format!("at {ppem}/64 px");
        let grid = Grid::new(&face.analysis, WritingSystem::Latin, ppem);
        let (left, right) = centred(250.0, 346.0, grid.along(96.0), grid.s);
        let fitted = face.fit('t', ppem);
        // The stem's edges on whole pixels about the origin, each moved by
        // under a pixel.
        assert_eq!((fitted.x(250.0), fitted.x(346.0)), (left, right), "{at}");
        assert!((left - 250.0 * grid.s).abs() < 1.0, "{at}");
        assert!((right - 346.0 * grid.s).abs() < 1.0, "{at}");
        // Every point left of the stem moves as its left edge moved, and
        // every point right of it as its right edge moved, and by no more:
        // each side bearing changes by under a pixel.
        let mut beyond_the_stem = 0;
        for (x, moved) in fitted.along() {
            let expected = if x < 250.0 {
                beyond(x, (250.0, left), grid.s)
            } else if x > 346.0 {
                beyond(x, (346.0, right), grid.s)
            } else {
                continue;
            };
            assert_eq!(moved, sixty_fourths(expected), "{x} {at}");
            beyond_the_stem += 1;
        }
        // Each diamond's four points, the first again where its contour
        // closes.
        assert_eq!(beyond_the_stem, 10, "{at}");
    }
}

#[test]
fn a_glyph_with_no_vertical_stem_keeps_its_horizontal_positions() {
    use ZoneKind::*;
    let mut glyphs = latin(1_000);
    glyphs.extend([
        // A v whose every edge but its ends slants; a dash whose ends are
        // vertical edges 400 units apart, too far to pair; and the same dash
        // as a Hebrew letter, of no writing system.
        glyph(
            &['v'],
            vec![vec![
                (40, 517, true),
                (140, 517, true),
                (250, 120, true),
                (360, 517, true),
                (460, 517, true),
                (300, 0, true),
                (200, 0, true),
            ]],
        ),
        glyph(&['-'], block(100, 500, 250, 330)),
        glyph(&['\u{05D0}'], block(100, 500, 250, 330)),
    ]);
    let face = Measured::new(1_000, &glyphs);
    for ppem in sizes() {
        let at = format!("at {ppem}/64 px");
        let grid = Grid::new(&face.analysis, WritingSystem::Latin, ppem);
        // The x's sides, the z's ends and the E's sides are single edges; the
        // v has none upright.
        for c in ['x', 'z', 'E', 'v', '-', '\u{05D0}'] {
            for (x, moved) in face.fit(c, ppem).along() {
                assert_eq!(moved, sixty_fourths(x * grid.s), "{c}'s {x} {at}");
            }
        }
        // Across the baseline they are fitted all the same: the tops on the
        // x-height's row, and the dash a whole number of pixels thick by its
        // centre, at the vertical scale, or at `s` where no writing system
        // gives one.
        for c in ['x', 'z', 'v'] {
            assert_eq!(face.fit(c, ppem).y(517.0), grid.flat(XHeight), "{c} {at}");
        }
        let dash = face.fit('-', ppem);
        assert_eq!(
            (dash.y(250.0), dash.y(330.0)),
            centred(250.0, 330.0, grid.across(80.0), grid.s_y),
            "{at}"
        );
        let hebrew = face.fit('\u{05D0}', ppem);
        assert_eq!(
            (hebrew.y(250.0), hebrew.y(330.0)),
            centred(250.0, 330.0, stem_width(80.0, None, grid.s), grid.s),
            "{at}"
        );
    }
}

/// A TrueType face of 1 000 units an em whose `glyf` entries are `entries`,
/// glyph 0 first, with `head`, `hhea`, `hmtx`, `maxp`, `loca` and `glyf`, and
/// the `extra` tables.
fn face_of_entries(entries: &[Vec<u8>], extra: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let glyphs: Vec<Glyph> = Vec::new();
    let bytes = face(1000, &glyphs, extra);
    let sfnt = Sfnt::parse(&bytes).expect("the empty face parses");
    let table = |tag: &[u8; 4]| {
        sfnt.table(u32::from_be_bytes(*tag))
            .expect("the empty face has it")
            .to_vec()
    };
    let count = entries.len() as u16;
    let mut hhea = table(b"hhea");
    hhea[34..36].copy_from_slice(&count.to_be_bytes());
    let mut maxp = table(b"maxp");
    maxp[4..6].copy_from_slice(&count.to_be_bytes());
    let hmtx: Vec<u8> = (0..count).flat_map(|_| [3u8, 232, 0, 0]).collect();
    let mut glyf = Vec::new();
    let mut loca = 0u32.to_be_bytes().to_vec();
    for entry in entries {
        glyf.extend(entry);
        loca.extend((glyf.len() as u32).to_be_bytes());
    }
    let mut tables = vec![
        (*b"glyf", glyf),
        (*b"head", table(b"head")),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
    ];
    tables.extend(extra.iter().cloned());
    let mut out = Vec::new();
    out.extend(0x0001_0000u32.to_be_bytes());
    out.extend((tables.len() as u16).to_be_bytes());
    out.extend([0u8; 6]);
    let mut body = Vec::new();
    for (tag, data) in &tables {
        out.extend(tag);
        out.extend(0u32.to_be_bytes());
        out.extend(((12 + 16 * tables.len() + body.len()) as u32).to_be_bytes());
        out.extend((data.len() as u32).to_be_bytes());
        body.extend(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
    }
    out.extend(body);
    out
}

/// `entry`, a simple glyph's `glyf` entry of `contours` contours and no
/// instructions, carrying `program` instead.
fn with_program(mut entry: Vec<u8>, contours: usize, program: &[u8]) -> Vec<u8> {
    let at = 10 + 2 * contours;
    entry[at..at + 2].copy_from_slice(&(program.len() as u16).to_be_bytes());
    entry.splice(at + 2..at + 2, program.iter().copied());
    entry
}

/// A composite glyph's `glyf` entry of one record placing `component` at the
/// origin, carrying `program` as its own where one is given.
fn composite(component: u16, program: Option<&[u8]>) -> Vec<u8> {
    let mut entry = (-1i16).to_be_bytes().to_vec();
    entry.extend([0u8; 8]);
    let flags = glyf::Component::ARG_1_AND_2_ARE_WORDS
        | glyf::Component::ARGS_ARE_XY_VALUES
        | if program.is_some() {
            glyf::Component::WE_HAVE_INSTRUCTIONS
        } else {
            0
        };
    entry.extend(flags.to_be_bytes());
    entry.extend(component.to_be_bytes());
    entry.extend([0u8; 4]);
    if let Some(program) = program {
        entry.extend((program.len() as u16).to_be_bytes());
        entry.extend(program);
    }
    entry
}

/// **Which TrueType glyphs are unhinted** (`docs/design/hinting.md`, "Which
/// glyphs are unhinted"): in a face with neither `fpgm` nor `prep`, a simple
/// glyph with no instructions, an empty glyph and a composite whose
/// components carry none are the autohinter's; a simple glyph with a
/// program, a composite with one of its own and a composite whose component
/// has one are not. In a face carrying an `fpgm` or a `prep` no glyph is the
/// autohinter's, and an empty `prep` carries nothing.
#[test]
fn which_truetype_glyphs_are_unhinted() {
    let program = [0xB0u8, 0x01, 0x21];
    let square = simple(&block(100, 300, 0, 200));
    let entries = vec![
        Vec::new(),
        square.clone(),
        with_program(square, 1, &program),
        composite(1, None),
        composite(2, None),
        composite(1, Some(&program)),
    ];
    let unhinted = |extra: &[([u8; 4], Vec<u8>)]| -> Vec<bool> {
        let bytes = face_of_entries(&entries, extra);
        let sfnt = Sfnt::parse(&bytes).expect("the test face parses");
        (0..6).map(|glyph| is_unhinted(&sfnt, glyph)).collect()
    };
    assert_eq!(
        unhinted(&[]),
        [true, true, false, true, false, false],
        "the glyphs that carry no program, in a face with none"
    );
    assert_eq!(unhinted(&[(*b"prep", Vec::new())]), unhinted(&[]));
    for tag in [*b"fpgm", *b"prep"] {
        assert_eq!(
            unhinted(&[(tag, program.to_vec())]),
            [false; 6],
            "{}: a face that carries hints",
            String::from_utf8_lossy(&tag)
        );
    }
}
