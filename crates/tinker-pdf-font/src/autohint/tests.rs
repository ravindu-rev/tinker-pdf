//! The autohinter's analysis, held to `docs/design/hinting.md`'s "Face
//! analysis" (FT-04d.2).
//!
//! Every face here is a TrueType face built byte by byte, each reference
//! glyph drawn from the metrics its test states, so every zone and stem a test
//! expects is one it drew: a top or a bottom where the test put it, a stem as
//! wide as the test made it.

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
fn reversed(mut contour: Contour) -> Contour {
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
