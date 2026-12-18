//! Runs of a variable face shaped at an instance (`docs/design/shaping.md`,
//! *Variation-aware shaping*, milestone 4): `Shaper::with_coordinates` takes
//! the normalised coordinates FT-05's `DesignSpace::location` gives, a run's
//! `GSUB` and `GPOS` resolve their features through the records their
//! `FeatureVariations` select there, its values and anchors move by their
//! `VariationIndex` deltas, and its advances are the instance's.
//!
//! Each expectation is computed here from the numbers the test wrote: the
//! records' conditions from the coordinates, each delta from its store's
//! regions and rows by the overview's interpolation (`variation_face::
//! moved_by`), and each advance as the static instance FT-05's instancer
//! writes at the instance carries it in `hmtx`.

mod variation_face;

use tinker_pdf_font::variation::{DesignSpace, Instance, UserCoordinate};
use tinker_pdf_font::{instantiate, Sfnt};
use tinker_pdf_shape::bidi::BaseDirection;
use tinker_pdf_shape::{Plans, ShapedGlyph, Shaper, Tag, Warning};
use variation_face::{
    anchor3, axis_range, feature_variations, fvar, gdef, hvar, item_variation_store, layout_table,
    ligature_subst, lookup, mark_base_pos, moved_by, pair_pos, single_subst, Data, Face, Record,
    Region, Value,
};

/// The variable glyf face FT-05 commits: four axes behind an `avar`, seven
/// named instances, eight glyphs — simple, composite and empty — whose
/// `gvar` moves their phantom points, and an `HVAR` beside it.
const VARIABLE_GLYF: &[u8] =
    include_bytes!("../../tinker-pdf-font/tests/variable/variable-glyf.ttf");

/// An `fvar` axis: its tag, and its minimum, default and maximum in whole
/// user units.
type Axis = ([u8; 4], i32, i32, i32);

/// A whole axis's range, in 2.14.
const ONE: i16 = 0x4000;
/// Half an axis's range.
const HALF: i16 = 0x2000;
/// An axis's entry in a region that does not span it.
const NONE: (i16, i16, i16) = (0, 0, 0);

/// Each glyph of a run as drawn: its id, where it is drawn — the pen's x and
/// the glyph's offset, and its y offset — and how far it moves the pen.
fn drawn(glyphs: &[ShapedGlyph]) -> Vec<(u16, i32, i32, i32)> {
    let mut pen = 0;
    glyphs
        .iter()
        .map(|glyph| {
            let at = (
                glyph.glyph,
                pen + glyph.x_offset,
                glyph.y_offset,
                glyph.x_advance,
            );
            pen += glyph.x_advance;
            at
        })
        .collect()
}

/// A paragraph shaped left to right, its runs' glyphs and warnings run
/// together.
fn shaped(shaper: &Shaper<'_>, text: &str) -> (Vec<ShapedGlyph>, Vec<Warning>) {
    let (_, runs) = shaper.shape_text(text, BaseDirection::LeftToRight);
    let glyphs = runs.iter().flat_map(|run| run.glyphs().to_vec()).collect();
    let warnings = runs
        .iter()
        .flat_map(|run| run.warnings().to_vec())
        .collect();
    (glyphs, warnings)
}

/// The normalised coordinates of `instance` in `face`'s design space, as
/// FT-05 draws the face there.
fn coordinates_of(face: &[u8], instance: &Instance) -> Vec<i16> {
    let sfnt = Sfnt::parse(face).expect("the face is an sfnt");
    let space = DesignSpace::read(&sfnt).expect("a design space FT-05 reads");
    let location = space.location(instance).expect("an instance of the face");
    location.coordinates().to_vec()
}

/// A user instance of the axes given, each a tag and a value in the axis's
/// user scale.
fn user(coordinates: &[([u8; 4], f64)]) -> Instance {
    Instance::User(
        coordinates
            .iter()
            .map(|(tag, value)| UserCoordinate::new(*tag, *value))
            .collect(),
    )
}

// --- the synthetic face --------------------------------------------------------

/// The glyphs of [`varied_face`]: `.notdef`, `a`, `b`, `c`, `d`, `a`'s
/// required variation alternate, `b`'s varied ligature-stage alternate, and
/// a combining acute.
const A: u16 = 1;
const B: u16 = 2;
const C: u16 = 3;
const D: u16 = 4;
const A_ALT: u16 = 5;
const B_ALT: u16 = 6;
const ACUTE: u16 = 7;

/// Each glyph's `hmtx` advance in [`varied_face`].
const ADVANCES: [u16; 8] = [500, 520, 540, 480, 560, 600, 450, 0];

/// The text every run of [`varied_face`] shapes.
const TEXT: &str = "abcd\u{301}";

/// Where [`varied_face`]'s acute is anchored, before its deltas.
const ACUTE_ANCHOR: (i16, i16) = (0, 600);
/// Where its `d` takes the acute.
const D_ANCHOR: (i16, i16) = (250, 650);

/// `HVAR`'s store: the heaviest weight, the narrowest width, the widest, and
/// a bump halfway to the heaviest; a row a glyph, by its id.
fn hvar_store() -> (Vec<Region>, Data) {
    let regions = vec![
        vec![(0, ONE, ONE), NONE],
        vec![NONE, (-ONE, -ONE, 0)],
        vec![NONE, (0, ONE, ONE)],
        vec![(0, HALF, ONE), NONE],
    ];
    let data = Data {
        regions: vec![0, 1, 2, 3],
        rows: vec![
            vec![0, 0, 0, 0],
            vec![60, -40, 30, 9],
            vec![80, -50, 45, -7],
            vec![40, -20, 25, 3],
            vec![70, -35, 35, 11],
            vec![90, -30, 20, 0],
            vec![20, -60, 10, 5],
            vec![0, 0, 0, 0],
        ],
    };
    (regions, data)
}

/// `GDEF`'s store: the heaviest weight, the narrowest width and the bump;
/// rows for the kerning of `c` before `d`, the acute's anchor's x and y, and
/// `d`'s anchor's x and y.
fn gdef_store() -> (Vec<Region>, Data) {
    let regions = vec![
        vec![(0, ONE, ONE), NONE],
        vec![NONE, (-ONE, -ONE, 0)],
        vec![(0, HALF, ONE), NONE],
    ];
    let data = Data {
        regions: vec![0, 1, 2],
        rows: vec![
            vec![-30, 20, -10],
            vec![5, 0, 3],
            vec![0, 12, 0],
            vec![40, -15, 9],
            vec![25, 0, -7],
        ],
    };
    (regions, data)
}

/// The weights at which `rvrn` takes `a`'s alternate, in 2.14.
const HEAVY: core::ops::RangeInclusive<i16> = HALF..=ONE;
/// The widths at which the ligature stage takes `b`'s alternate.
const NARROW: core::ops::RangeInclusive<i16> = -ONE..=-HALF;

/// A variable face of two axes, `wght` 100 to 900 and `wdth` 50 to 200, with
/// three named instances — 700 and 100, 400 and 50, 900 and 200 — that
/// carries everything a run at an instance reads, where `varied`:
///
/// - `GSUB` feature variations, three records over the two axes in order:
///   both conditions, [`HEAVY`] and [`NARROW`], replacing `rvrn` with `a` to
///   its alternate and `liga` with `b` to its own; `HEAVY` alone, `rvrn`;
///   and `NARROW` alone, `liga`. With none holding, `rvrn` and `liga` name
///   no lookup.
/// - `GPOS`: `c` before `d` kerned by −80, and the acute on `d`, the acute's
///   anchor at (0, 600) and `d`'s at (250, 650), each value moved by its row
///   of [`gdef_store`] through a `VariationIndex`.
/// - `HVAR` over [`hvar_store`].
///
/// Where not `varied` it carries the same lookups with none of that: no
/// `fvar`, `HVAR`, store, devices or feature variations. `axes` replaces the
/// `fvar`'s axes, an empty list an `fvar` of no axes.
fn varied_face(varied: bool, axes: Option<&[Axis]>) -> Vec<u8> {
    use variation_face::variation_index;
    let index = |row: u16| varied.then(|| variation_index(0, row));
    let kern = if varied {
        Value::advance(-80, 0, 0)
    } else {
        Value {
            values: [0, 0, -80, 0],
            format: 0x0004,
            ..Value::default()
        }
    };
    let gpos = layout_table(
        &[*b"DFLT"],
        &[(*b"kern", vec![0]), (*b"mark", vec![1])],
        &[
            lookup(2, &[pair_pos(C, D, &kern)]),
            lookup(
                4,
                &[mark_base_pos(
                    ACUTE,
                    anchor3(ACUTE_ANCHOR.0, ACUTE_ANCHOR.1, index(1), index(2)),
                    D,
                    anchor3(D_ANCHOR.0, D_ANCHOR.1, index(3), index(4)),
                )],
            ),
        ],
        None,
    );
    let variations = varied.then(|| {
        feature_variations(&[
            Record::new(
                &[
                    axis_range(0, *HEAVY.start(), *HEAVY.end()),
                    axis_range(1, *NARROW.start(), *NARROW.end()),
                ],
                &[(0, vec![0]), (1, vec![1])],
            ),
            Record::new(
                &[axis_range(0, *HEAVY.start(), *HEAVY.end())],
                &[(0, vec![0])],
            ),
            Record::new(
                &[axis_range(1, *NARROW.start(), *NARROW.end())],
                &[(1, vec![1])],
            ),
        ])
    });
    let gsub = layout_table(
        &[*b"DFLT"],
        &[(*b"rvrn", vec![]), (*b"liga", vec![])],
        &[
            lookup(1, &[single_subst(&[(A, A_ALT)])]),
            lookup(1, &[single_subst(&[(B, B_ALT)])]),
        ],
        variations,
    );
    let (hvar_regions, hvar_data) = hvar_store();
    let (gdef_regions, gdef_data) = gdef_store();
    let stated: &[Axis] = &[(*b"wght", 100, 400, 900), (*b"wdth", 50, 100, 200)];
    let named: Vec<Vec<i32>> = match axes {
        Some(_) => Vec::new(),
        None => vec![vec![700, 100], vec![400, 50], vec![900, 200]],
    };
    Face {
        advances: ADVANCES.to_vec(),
        fvar: varied.then(|| fvar(axes.unwrap_or(stated), &named)),
        hvar: varied.then(|| hvar(item_variation_store(2, &hvar_regions, &[Some(hvar_data)]))),
        gdef: Some(gdef(
            &[(D, 1), (ACUTE, 3)],
            None,
            varied.then(|| item_variation_store(2, &gdef_regions, &[Some(gdef_data)])),
        )),
        gsub: Some(gsub),
        gpos: Some(gpos),
        ..Face::new(
            8,
            &[('a', A), ('b', B), ('c', C), ('d', D), ('\u{301}', ACUTE)],
        )
    }
    .build()
}

/// What [`varied_face`] gives [`TEXT`] at `coordinates`, computed from its
/// numbers: the glyphs its records select — at the default's zeros where no
/// coordinates are given — each advance `hmtx`'s and `HVAR`'s delta, `c`
/// kerned, and the acute drawn where `d`'s anchor and its own meet; every
/// delta none with no coordinates, as the face stands.
fn expected(coordinates: Option<&[i16]>) -> Vec<(u16, i32, i32, i32)> {
    let (hvar_regions, hvar_data) = hvar_store();
    let (gdef_regions, gdef_data) = gdef_store();
    let advance = |glyph: u16| {
        i32::from(ADVANCES[usize::from(glyph)])
            + coordinates.map_or(0, |at| {
                moved_by(&hvar_regions, &hvar_data, usize::from(glyph), at)
            })
    };
    let by = |row: usize| coordinates.map_or(0, |at| moved_by(&gdef_regions, &gdef_data, row, at));
    let at = coordinates.unwrap_or(&[0, 0]);
    let axis = |index: usize| at.get(index).copied().unwrap_or(0);
    let first = if HEAVY.contains(&axis(0)) { A_ALT } else { A };
    let second = if NARROW.contains(&axis(1)) { B_ALT } else { B };
    let widths = [
        advance(first),
        advance(second),
        advance(C) + (-80 + by(0)),
        advance(D),
    ];
    let pens: Vec<i32> = widths
        .iter()
        .scan(0, |pen, width| {
            let at = *pen;
            *pen += width;
            Some(at)
        })
        .collect();
    let acute_x = pens[3] + (i32::from(D_ANCHOR.0) + by(3)) - (i32::from(ACUTE_ANCHOR.0) + by(1));
    let acute_y = (i32::from(D_ANCHOR.1) + by(4)) - (i32::from(ACUTE_ANCHOR.1) + by(2));
    vec![
        (first, pens[0], 0, widths[0]),
        (second, pens[1], 0, widths[1]),
        (C, pens[2], 0, widths[2]),
        (D, pens[3], 0, widths[3]),
        (ACUTE, acute_x, acute_y, advance(ACUTE)),
    ]
}

/// FT-07a.4: a variable face shaped at named instances and at instances
/// between them takes the glyphs its feature variations select there — the
/// first record whose conditions hold, `rvrn`'s among them — the positions
/// its `GDEF` deltas move, and the advances its `HVAR` gives, each as the
/// test computes it from the face's numbers; through one kept `Plans` as
/// without. With no coordinates it is shaped as the face stands — values as
/// written, `hmtx`'s advances — and at the default instance the same.
#[test]
fn a_run_at_an_instance_takes_its_advances_and_its_varied_lookups() {
    let face = varied_face(true, None);
    let sfnt = Sfnt::parse(&face).expect("the face is an sfnt");
    let plans = Plans::new();

    let (glyphs, warnings) = shaped(&Shaper::new(&sfnt), TEXT);
    assert_eq!(drawn(&glyphs), expected(None), "the face as it stands");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(
        expected(None),
        vec![
            (A, 0, 0, 520),
            (B, 520, 0, 540),
            (C, 1060, 0, 400),
            (D, 1460, 0, 560),
            (ACUTE, 1460 + 250, 50, 0),
        ],
        "hmtx's advances, the kerning and the anchors as written"
    );
    let default = [0i16, 0];
    let (at_default, warnings) = shaped(&Shaper::new(&sfnt).with_coordinates(&default), TEXT);
    assert_eq!(
        at_default, glyphs,
        "the default instance is the face as it stands"
    );
    assert!(warnings.is_empty(), "{warnings:?}");

    let instances = [
        Instance::Named(0),
        Instance::Named(1),
        Instance::Named(2),
        user(&[(*b"wght", 650.0), (*b"wdth", 60.0)]),
        user(&[(*b"wght", 550.0), (*b"wdth", 75.0)]),
        user(&[(*b"wght", 250.0), (*b"wdth", 180.0)]),
    ];
    let mut selected = Vec::new();
    for instance in &instances {
        let coordinates = coordinates_of(&face, instance);
        let want = expected(Some(&coordinates));
        let (glyphs, warnings) = shaped(&Shaper::new(&sfnt).with_coordinates(&coordinates), TEXT);
        assert_eq!(drawn(&glyphs), want, "at {instance:?}, {coordinates:?}");
        assert!(warnings.is_empty(), "at {instance:?}: {warnings:?}");
        let kept = Shaper::new(&sfnt)
            .with_plans(&plans)
            .with_coordinates(&coordinates);
        assert_eq!(
            shaped(&kept, TEXT),
            (glyphs, warnings),
            "through a kept Plans"
        );
        assert_ne!(want, expected(None), "{instance:?} moves the run");
        selected.push((want[0].0, want[1].0));
    }
    // Every combination of the two substitutions, so each record is the one
    // selected somewhere.
    for pair in [(A_ALT, B), (A, B_ALT), (A_ALT, B_ALT), (A, B)] {
        assert!(selected.contains(&pair), "{pair:?} selected at no instance");
    }
    // The face as it stands again, through the same `Plans`.
    assert_eq!(
        drawn(&shaped(&Shaper::new(&sfnt).with_plans(&plans), TEXT).0),
        expected(None)
    );
}

// --- the committed glyf face -----------------------------------------------

/// `face` with the tables `dropped` taken out and `added` put in.
fn rebuilt(face: &[u8], dropped: &[[u8; 4]], added: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    let sfnt = Sfnt::parse(face).expect("the committed face is an sfnt");
    let mut tables: Vec<([u8; 4], Vec<u8>)> = sfnt
        .tags()
        .into_iter()
        .filter(|tag| !dropped.contains(tag))
        .map(|tag| {
            let table = sfnt
                .table(u32::from_be_bytes(tag))
                .expect("a table the directory lists");
            (tag, table.to_vec())
        })
        .collect();
    tables.extend(added);
    variation_face::sfnt(tables)
}

/// The layout tables [`VARIABLE_GLYF`] is given here, over its four axes —
/// `wght`, `wdth`, `slnt` and `opsz`: `liga` joining `OO`, and two periods
/// besides where the weight is at least half its way to the heaviest; `kern`
/// moving `I` after `H` and `.` after `O` by `GDEF` deltas over the heaviest
/// weight, the narrowest width and the full slant.
fn glyf_layout() -> Vec<([u8; 4], Vec<u8>)> {
    let (h, i, o, period, colon, bar) = (4, 5, 6, 2, 3, 7);
    let gsub = layout_table(
        &[*b"DFLT"],
        &[(*b"liga", vec![0])],
        &[
            lookup(4, &[ligature_subst(o, &[o], bar)]),
            lookup(4, &[ligature_subst(period, &[period], colon)]),
        ],
        Some(feature_variations(&[Record::new(
            &[axis_range(0, HALF, ONE)],
            &[(0, vec![0, 1])],
        )])),
    );
    let gpos = layout_table(
        &[*b"DFLT"],
        &[(*b"kern", vec![0])],
        &[lookup(
            2,
            &[
                pair_pos(h, i, &Value::advance(-40, 0, 0)),
                pair_pos(o, period, &Value::advance(-20, 0, 1)),
            ],
        )],
        None,
    );
    let regions = vec![
        vec![(0, ONE, ONE), NONE, NONE, NONE],
        vec![NONE, (-ONE, -ONE, 0), NONE, NONE],
        vec![NONE, NONE, (-ONE, -ONE, 0), NONE],
    ];
    let data = Data {
        regions: vec![0, 1, 2],
        rows: vec![vec![-25, 30, 8], vec![15, -10, -6]],
    };
    let gdef = gdef(
        &[],
        None,
        Some(item_variation_store(4, &regions, &[Some(data)])),
    );
    vec![(*b"GSUB", gsub), (*b"GPOS", gpos), (*b"GDEF", gdef)]
}

/// Text that shapes to every glyph of [`VARIABLE_GLYF`] wherever its `liga`
/// is applied: `x`, which it does not map, is `.notdef`; `OO` the bar.
const EVERY_GLYPH: &str = "x .:HIOOO..";

/// FT-07a.4: at three instances, every glyph's advance in a run is the
/// `hmtx` advance of the static instance FT-05's instancer writes there —
/// through the committed glyf face's `HVAR`, and through its phantom points
/// as `gvar` moves them where the face is given no `HVAR` — and the static
/// instance, whose `GSUB`, `GPOS` and `GDEF` are its source's, shaped at the
/// same coordinates gives the same run as the variable face, glyph for
/// glyph and position for position.
#[test]
fn a_run_at_an_instance_takes_its_static_instances_advances() {
    let liga = [Tag::new(b"liga")];
    let instances = [
        Instance::Named(2),
        Instance::Named(4),
        user(&[
            (*b"wght", 250.0),
            (*b"wdth", 110.0),
            (*b"slnt", -5.0),
            (*b"opsz", 30.0),
        ]),
    ];
    let through_hvar = rebuilt(VARIABLE_GLYF, &[], glyf_layout());
    let through_phantoms = rebuilt(VARIABLE_GLYF, &[*b"HVAR"], glyf_layout());
    for (name, face) in [
        ("HVAR", &through_hvar),
        ("phantom points", &through_phantoms),
    ] {
        let sfnt = Sfnt::parse(face).expect("the face is an sfnt");
        let count = sfnt.glyph_count().expect("a maxp");
        for instance in &instances {
            let coordinates = coordinates_of(face, instance);
            let written = instantiate(face, instance).expect("FT-05 writes the instance");
            let fixed = Sfnt::parse(&written).expect("the static instance is an sfnt");

            let shaper = Shaper::new(&sfnt)
                .with_features(&liga, &[])
                .with_coordinates(&coordinates);
            let (glyphs, warnings) = shaped(&shaper, EVERY_GLYPH);
            assert!(warnings.is_empty(), "{name} at {instance:?}: {warnings:?}");
            let mut seen: Vec<u16> = glyphs.iter().map(|glyph| glyph.glyph).collect();
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(
                seen,
                (0..count).collect::<Vec<_>>(),
                "every glyph is in the run"
            );
            let mut moved = false;
            for glyph in &glyphs {
                let instance_advance = fixed.advance(glyph.glyph).expect("an advance");
                assert_eq!(
                    glyph.x_advance,
                    i32::from(instance_advance),
                    "{name}: glyph {} at {instance:?}",
                    glyph.glyph
                );
                moved |= sfnt.advance(glyph.glyph) != Some(instance_advance);
            }
            assert!(
                moved,
                "{name}: the instance at {instance:?} moves an advance"
            );

            let varied = shaped(
                &Shaper::new(&sfnt).with_coordinates(&coordinates),
                EVERY_GLYPH,
            );
            let instanced = shaped(
                &Shaper::new(&fixed).with_coordinates(&coordinates),
                EVERY_GLYPH,
            );
            assert!(
                varied.1.is_empty(),
                "{name} at {instance:?}: {:?}",
                varied.1
            );
            assert_eq!(
                instanced, varied,
                "{name}: the static instance at {instance:?} shapes as its source there"
            );
        }
    }
}

/// FT-07a.4: a face that carries no variation data — no `fvar`, `HVAR` or
/// `gvar`, no store, no `VariationIndex` and no feature variations — is
/// shaped as it stands at any coordinates, however many, glyph for glyph and
/// with nothing named; and so is one whose `fvar` names no axes whatever
/// variation data it carries beside it, which the `fvar` chapter has
/// "treated as a non-variable font".
#[test]
fn a_face_with_no_variation_data_is_shaped_as_it_stands_at_any_coordinates() {
    let many = [0x1234i16; 70];
    let positions: [Option<&[i16]>; 5] = [
        None,
        Some(&[]),
        Some(&[ONE]),
        Some(&[-ONE, HALF, 0x1000]),
        Some(&many),
    ];
    for (name, face) in [
        ("no variation data", varied_face(false, None)),
        ("an fvar of no axes", varied_face(true, Some(&[]))),
    ] {
        let sfnt = Sfnt::parse(&face).expect("the face is an sfnt");
        for coordinates in positions {
            let shaper = match coordinates {
                Some(at) => Shaper::new(&sfnt).with_coordinates(at),
                None => Shaper::new(&sfnt),
            };
            let (glyphs, warnings) = shaped(&shaper, TEXT);
            assert_eq!(drawn(&glyphs), expected(None), "{name} at {coordinates:?}");
            assert!(
                warnings.is_empty(),
                "{name} at {coordinates:?}: {warnings:?}"
            );
        }
    }
}
