//! The faces the justification tests share: `justify.rs`, which justifies
//! runs through them, and `fingerprints.rs`, which hashes such runs on every
//! target (`docs/design/shaping.md`, *Justification*).
//!
//! The `JSTF` writer lays the table out from the chapter's field lists
//! (OpenType 1.9.1's `JSTF` chapter, the text ISO/IEC 14496-22 holds), and
//! every face is written byte by byte through `variation_face`, so the
//! `wasm32-wasip1` run, which has no filesystem, builds the same faces as
//! every other target.

#![allow(
    dead_code,
    reason = "shared by two test binaries; each uses a different subset"
)]

pub fn push16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_be_bytes());
}

pub fn push_i16(out: &mut Vec<u8>, value: i16) {
    out.extend_from_slice(&value.to_be_bytes());
}

pub fn offset(at: usize) -> u16 {
    u16::try_from(at).expect("a test table fits Offset16")
}

/// A `SinglePos` lookup (`GPOS` lookup type 1) of one format 1 subtable that
/// adds `x_advance` to `glyph`: the form a `JstfMax` lookup takes, as the
/// chapter's Example 4 writes one.
pub fn single_pos_lookup(glyph: u16, x_advance: i16) -> Vec<u8> {
    let mut out = Vec::new();
    push16(&mut out, 1); // lookupType: SinglePos
    push16(&mut out, 0); // lookupFlag
    push16(&mut out, 1); // subTableCount
    push16(&mut out, 8); // subtableOffsets[0]
                         // SinglePosFormat1, at 8.
    push16(&mut out, 1); // format
    push16(&mut out, 8); // coverageOffset, from the subtable
    push16(&mut out, 0x0004); // valueFormat: XAdvance
    push_i16(&mut out, x_advance);
    // CoverageFormat1, at 16.
    push16(&mut out, 1);
    push16(&mut out, 1);
    push16(&mut out, glyph);
    out
}

/// A lookup of another type with no subtables, so that a `JstfMax` holding a
/// kind the chapter excludes reads back as that kind.
pub fn empty_lookup(kind: u16) -> Vec<u8> {
    let mut out = Vec::new();
    push16(&mut out, kind);
    push16(&mut out, 0);
    push16(&mut out, 0);
    out
}

/// One priority as a test states it: the eight modification lists, in the
/// chapter's order — `GSUB` shrinkage enable and disable, `GPOS` shrinkage
/// enable and disable, then the same four for extension — and the two
/// `JstfMax` tables' lookups. `None` writes a NULL offset.
#[derive(Clone, Debug, Default)]
pub struct PrioritySpec {
    pub shrinkage: [Option<Vec<u16>>; 4],
    pub shrinkage_max: Option<Vec<Vec<u8>>>,
    pub extension: [Option<Vec<u16>>; 4],
    pub extension_max: Option<Vec<Vec<u8>>>,
}

/// A `JstfModList`: a count and the lookup indices.
pub fn mod_list(lookups: &[u16]) -> Vec<u8> {
    let mut out = Vec::new();
    push16(&mut out, u16::try_from(lookups.len()).expect("few"));
    for lookup in lookups {
        push16(&mut out, *lookup);
    }
    out
}

/// A `JstfMax`: a count, the offsets, then the lookups, each offset measured
/// from the `JstfMax` table.
pub fn jstf_max(lookups: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    push16(&mut out, u16::try_from(lookups.len()).expect("few"));
    let mut at = 2 + 2 * lookups.len();
    for lookup in lookups {
        push16(&mut out, offset(at));
        at += lookup.len();
    }
    for lookup in lookups {
        out.extend_from_slice(lookup);
    }
    out
}

/// A `JstfPriority`: its ten offsets, then the tables they name, each
/// measured from the priority.
pub fn priority(spec: &PrioritySpec) -> Vec<u8> {
    let mut children: Vec<Option<Vec<u8>>> = Vec::new();
    for list in &spec.shrinkage {
        children.push(list.as_ref().map(|l| mod_list(l)));
    }
    children.push(spec.shrinkage_max.as_ref().map(|m| jstf_max(m)));
    for list in &spec.extension {
        children.push(list.as_ref().map(|l| mod_list(l)));
    }
    children.push(spec.extension_max.as_ref().map(|m| jstf_max(m)));
    let mut out = Vec::new();
    let mut body = Vec::new();
    for child in &children {
        match child {
            Some(bytes) => {
                push16(&mut out, offset(20 + body.len()));
                body.extend_from_slice(bytes);
            }
            None => push16(&mut out, 0),
        }
    }
    out.extend(body);
    out
}

/// A `JstfLangSys`: the priority count, the offsets, then the priorities,
/// each measured from the language system.
pub fn lang_sys(priorities: &[PrioritySpec]) -> Vec<u8> {
    let bodies: Vec<Vec<u8>> = priorities.iter().map(priority).collect();
    let mut out = Vec::new();
    push16(&mut out, u16::try_from(bodies.len()).expect("few"));
    let mut at = 2 + 2 * bodies.len();
    for body in &bodies {
        push16(&mut out, offset(at));
        at += body.len();
    }
    for body in bodies {
        out.extend(body);
    }
    out
}

/// One script as a test states it.
#[derive(Clone, Debug, Default)]
pub struct ScriptSpec {
    pub tag: [u8; 4],
    pub extenders: Option<Vec<u16>>,
    pub default: Option<Vec<PrioritySpec>>,
    pub languages: Vec<([u8; 4], Vec<PrioritySpec>)>,
}

/// A `JstfScript`: the extender offset, the default language system's, the
/// record count and the records, then the extender table, the default and
/// each language system, every offset measured from the script.
pub fn script(spec: &ScriptSpec) -> Vec<u8> {
    let header = 6 + 6 * spec.languages.len();
    let mut body = Vec::new();
    let extender_at = spec.extenders.as_ref().map(|glyphs| {
        let at = header + body.len();
        push16(&mut body, u16::try_from(glyphs.len()).expect("few"));
        for glyph in glyphs {
            push16(&mut body, *glyph);
        }
        at
    });
    let default_at = spec.default.as_ref().map(|priorities| {
        let at = header + body.len();
        body.extend(lang_sys(priorities));
        at
    });
    let mut records = Vec::new();
    for (tag, priorities) in &spec.languages {
        records.push((*tag, header + body.len()));
        body.extend(lang_sys(priorities));
    }
    let mut out = Vec::new();
    push16(&mut out, extender_at.map_or(0, offset));
    push16(&mut out, default_at.map_or(0, offset));
    push16(&mut out, u16::try_from(records.len()).expect("few"));
    for (tag, at) in records {
        out.extend_from_slice(&tag);
        push16(&mut out, offset(at));
    }
    out.extend(body);
    out
}

/// A `JSTF` table: version 1.0, the script count and records, then each
/// script, every offset measured from the header.
pub fn jstf(scripts: &[ScriptSpec]) -> Vec<u8> {
    let header = 6 + 6 * scripts.len();
    let bodies: Vec<Vec<u8>> = scripts.iter().map(script).collect();
    let mut out = Vec::new();
    push16(&mut out, 1);
    push16(&mut out, 0);
    push16(&mut out, u16::try_from(scripts.len()).expect("few"));
    let mut at = header;
    for (spec, body) in scripts.iter().zip(&bodies) {
        out.extend_from_slice(&spec.tag);
        push16(&mut out, offset(at));
        at += body.len();
    }
    for body in bodies {
        out.extend(body);
    }
    out
}

/// The justified face's glyphs: `.notdef`, `o`, `f`, `i`, `c`, `e`, a space,
/// the `ffi` ligature, a wide `o` only a `JSTF` priority reaches, and a
/// combining acute `GDEF` calls a mark.
pub const O: u16 = 1;
/// See [`O`].
pub const F: u16 = 2;
/// See [`O`].
pub const I: u16 = 3;
/// See [`O`].
pub const C: u16 = 4;
/// See [`O`].
pub const E: u16 = 5;
/// See [`O`].
pub const SPACE: u16 = 6;
/// See [`O`].
pub const FFI: u16 = 7;
/// See [`O`].
pub const O_WIDE: u16 = 8;
/// See [`O`].
pub const ACUTE: u16 = 9;

/// Each glyph's `hmtx` advance, at 1000 units to the em; the acute's is
/// zeroed as a mark's.
pub const ADVANCES: [u16; 10] = [500, 500, 300, 250, 450, 450, 250, 700, 600, 200];

/// What `c` before `e` is kerned by.
pub const KERN: i32 = -40;

/// A value record of an `XAdvance` alone.
pub fn x_advance(advance: i16) -> crate::variation_face::Value {
    crate::variation_face::Value {
        values: [0, 0, advance, 0],
        format: 0x0004,
        ..crate::variation_face::Value::default()
    }
}

/// The face the justify call is asked about, with `jstf` as its `JSTF`:
/// `GSUB`'s lookup 0 the `ffi` ligature under `liga`, and lookup 1 `o` to
/// its wide form under no feature; `GPOS`'s lookup 0 `c` kerned before `e`
/// under `kern`, lookup 1 a space widened by 100 and lookup 3 a space
/// narrowed by 100, both under no feature, and lookup 2 the acute on `o`
/// under `mark`; and a `GDEF` calling the acute a mark.
pub fn justified_face(jstf: Option<Vec<u8>>) -> Vec<u8> {
    use crate::variation_face::{
        anchor3, gdef, layout_table, ligature_subst, lookup, mark_base_pos, pair_pos, single_pos,
        single_subst, Face,
    };
    let kern = i16::try_from(KERN).expect("a small kern");
    let gsub = layout_table(
        &[*b"latn"],
        &[(*b"liga", vec![0])],
        &[
            lookup(4, &[ligature_subst(F, &[F, I], FFI)]),
            lookup(1, &[single_subst(&[(O, O_WIDE)])]),
        ],
        None,
    );
    let gpos = layout_table(
        &[*b"latn"],
        &[(*b"kern", vec![0]), (*b"mark", vec![2])],
        &[
            lookup(2, &[pair_pos(C, E, &x_advance(kern))]),
            lookup(1, &[single_pos(&[SPACE], &x_advance(100))]),
            lookup(
                4,
                &[mark_base_pos(
                    ACUTE,
                    anchor3(0, 600, None, None),
                    O,
                    anchor3(250, 600, None, None),
                )],
            ),
            lookup(1, &[single_pos(&[SPACE], &x_advance(-100))]),
        ],
        None,
    );
    Face {
        advances: ADVANCES.to_vec(),
        gsub: Some(gsub),
        gpos: Some(gpos),
        gdef: Some(gdef(&[(ACUTE, 3)], None, None)),
        jstf,
        ..Face::new(
            10,
            &[
                ('o', O),
                ('f', F),
                ('i', I),
                ('c', C),
                ('e', E),
                (' ', SPACE),
                ('\u{301}', ACUTE),
            ],
        )
    }
    .build()
}

/// A `JSTF` whose `latn` script's default language system holds
/// `priorities`, with no extender glyphs.
pub fn latin_jstf(priorities: Vec<PrioritySpec>) -> Vec<u8> {
    jstf(&[ScriptSpec {
        tag: *b"latn",
        extenders: None,
        default: Some(priorities),
        languages: Vec::new(),
    }])
}

// --- the Arabic face kashida elongates ---------------------------------------

/// The Arabic face's glyphs: one a letter, then tatweel, a fatha, a space,
/// the lam-alef ligature and two extender glyphs a `JSTF` may list.
pub const ALEF: u16 = 1;
/// See [`ALEF`].
pub const BEH: u16 = 2;
/// See [`ALEF`].
pub const TEH: u16 = 3;
/// See [`ALEF`].
pub const DAL: u16 = 4;
/// See [`ALEF`].
pub const REH: u16 = 5;
/// See [`ALEF`].
pub const SEEN: u16 = 6;
/// See [`ALEF`].
pub const TAH: u16 = 7;
/// See [`ALEF`].
pub const FEH: u16 = 8;
/// See [`ALEF`].
pub const QAF: u16 = 9;
/// See [`ALEF`].
pub const KAF: u16 = 10;
/// See [`ALEF`].
pub const LAM: u16 = 11;
/// See [`ALEF`].
pub const MEEM: u16 = 12;
/// See [`ALEF`].
pub const NOON: u16 = 13;
/// See [`ALEF`].
pub const YEH: u16 = 14;
/// See [`ALEF`].
pub const TATWEEL: u16 = 15;
/// See [`ALEF`].
pub const FATHA: u16 = 16;
/// See [`ALEF`].
pub const ARABIC_SPACE: u16 = 17;
/// See [`ALEF`].
pub const LAM_ALEF: u16 = 18;
/// See [`ALEF`].
pub const LONG_EXTENDER: u16 = 19;
/// See [`ALEF`].
pub const SHORT_EXTENDER: u16 = 20;

/// Every letter's advance, at 1000 units to the em.
pub const LETTER: i32 = 400;
/// Tatweel's advance.
pub const TATWEEL_ADVANCE: i32 = 200;
/// The two extender glyphs' advances.
pub const LONG_ADVANCE: i32 = 300;
/// See [`LONG_ADVANCE`].
pub const SHORT_ADVANCE: i32 = 100;

/// The Arabic face's `hmtx`, glyph 0 being `.notdef`: the letters, tatweel,
/// a fatha `GDEF` calls a mark, so that its own 150 is zeroed, the space,
/// the ligature and the two extenders.
pub fn arabic_advances() -> Vec<u16> {
    let letter = u16::try_from(LETTER).expect("small");
    let mut advances = vec![500];
    advances.extend([letter; 14]);
    advances.extend([200, 150, 250, 500, 300, 100]);
    advances
}

/// `CursivePosFormat1` over `glyphs`, each with an entry anchor at its
/// origin and an exit anchor 400 along: every pair of them joined.
pub fn cursive_pos(glyphs: &[u16]) -> Vec<u8> {
    use crate::variation_face::{coverage, i16s, u16s};
    let mut sorted = glyphs.to_vec();
    sorted.sort_unstable();
    let count = sorted.len();
    let records_end = 6 + 4 * count;
    let anchors_end = records_end + 12 * count;
    let mut out = u16s(&[
        1,
        u16::try_from(anchors_end).expect("small"),
        u16::try_from(count).expect("small"),
    ]);
    for at in 0..count {
        let entry = records_end + 12 * at;
        out.extend(u16s(&[
            u16::try_from(entry).expect("small"),
            u16::try_from(entry + 6).expect("small"),
        ]));
    }
    for _ in 0..count {
        out.extend(u16s(&[1]));
        out.extend(i16s(&[0, 0]));
        out.extend(u16s(&[1]));
        out.extend(i16s(&[400, 0]));
    }
    out.extend(coverage(&sorted));
    out
}

/// What the Arabic face carries beside its letters.
#[derive(Clone, Debug, Default)]
pub struct ArabicFace {
    /// A `GSUB` ligating lam and alef under `rlig`.
    pub ligature: bool,
    /// A `GPOS` `curs` lookup joining every letter cursively.
    pub cursive: bool,
    /// The `JSTF`, where the face carries one.
    pub jstf: Option<Vec<u8>>,
}

/// The Arabic face: a letter of each group the kashida ranking reads, and
/// meem of none, each 400 wide; tatweel 200; a fatha `GDEF` calls a mark,
/// set on lam by `GPOS`'s `mark` and on no other letter; and, as `carries`
/// says, the lam-alef ligature, a cursive join of every letter and a `JSTF`.
/// It has no joining forms: kashida reads a run's forms from its text.
pub fn arabic_face(carries: &ArabicFace) -> Vec<u8> {
    use crate::variation_face::{
        anchor3, gdef, layout_table, ligature_subst, lookup, mark_base_pos, Face,
    };
    let letters = [
        ALEF, BEH, TEH, DAL, REH, SEEN, TAH, FEH, QAF, KAF, LAM, MEEM, NOON, YEH,
    ];
    let mut features: Vec<([u8; 4], Vec<u16>)> = vec![(*b"mark", vec![0])];
    let mut lookups = vec![lookup(
        4,
        &[mark_base_pos(
            FATHA,
            anchor3(0, 700, None, None),
            LAM,
            anchor3(200, 700, None, None),
        )],
    )];
    if carries.cursive {
        features.push((*b"curs", vec![1]));
        lookups.push(lookup(3, &[cursive_pos(&letters)]));
    }
    let gpos = layout_table(&[*b"arab"], &features, &lookups, None);
    let gsub = carries.ligature.then(|| {
        layout_table(
            &[*b"arab"],
            &[(*b"rlig", vec![0])],
            &[lookup(4, &[ligature_subst(LAM, &[ALEF], LAM_ALEF)])],
            None,
        )
    });
    Face {
        advances: arabic_advances(),
        gsub,
        gpos: Some(gpos),
        gdef: Some(gdef(&[(FATHA, 3)], None, None)),
        jstf: carries.jstf.clone(),
        ..Face::new(
            21,
            &[
                ('\u{0627}', ALEF),
                ('\u{0628}', BEH),
                ('\u{062A}', TEH),
                ('\u{062F}', DAL),
                ('\u{0631}', REH),
                ('\u{0633}', SEEN),
                ('\u{0637}', TAH),
                ('\u{0641}', FEH),
                ('\u{0642}', QAF),
                ('\u{0643}', KAF),
                ('\u{0644}', LAM),
                ('\u{0645}', MEEM),
                ('\u{0646}', NOON),
                ('\u{064A}', YEH),
                ('\u{0640}', TATWEEL),
                ('\u{064E}', FATHA),
                (' ', ARABIC_SPACE),
            ],
        )
    }
    .build()
}

/// A `JSTF` whose `arab` script lists `extenders` and has no language
/// system: the extender glyphs kashida inserts, and no priority.
pub fn arabic_extenders(extenders: Vec<u16>) -> Vec<u8> {
    jstf(&[ScriptSpec {
        tag: *b"arab",
        extenders: Some(extenders),
        default: None,
        languages: Vec::new(),
    }])
}
