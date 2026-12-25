//! Graphite shaping: `docs/design/shaping.md`, *Graphite shaping*.
//!
//! # What these tests can and cannot say
//!
//! The faces below are assembled here, table by table, and every expectation
//! is computed from the bytes the test wrote or stated beside them — the
//! standing `tests/synthetic.rs` states for itself. A test here catches a
//! disagreement between the readers and the reading the design settles from
//! the Graphite Table Format; it cannot catch a misreading the two share.
//! Where the specification gives a worked example, the example is
//! transcribed as bytes and the source's own answer is the expectation; the
//! vendored faces under `data/graphite` are what hold the readings to bytes
//! their authors' compiler wrote; and the fixtures that can say a shaped run
//! is right are H-64's.

use std::collections::BTreeMap;

use tinker_pdf_font::Sfnt;
use tinker_pdf_shape::bidi::{BaseDirection, Level};
use tinker_pdf_shape::graphite::{self, Attributes, GlatVersion, Octabox, Refusal, Subbox, Tables};
use tinker_pdf_shape::shape::Run;
use tinker_pdf_shape::unicode::Script;
use tinker_pdf_shape::{Limits, Orientation, ShapedGlyph, ShapedRun, Shaper, Tag, Warning};

// The face assembler and the description builders `fingerprints.rs` shares.
mod graphite_face;
use graphite_face::*;

// --- a face assembler ----------------------------------------------------
//
// In `tests/synthetic.rs`'s register: an OpenType Layout table is a header
// of counts and `Offset16`s followed by what they point at, so `assemble`
// appends the parts and patches each slot with where its part landed. The
// face around the tables is `graphite_face`'s `Face`, the smallest sfnt the
// shaper reads: `cmap`, `head`, `hhea`, `hmtx` and `maxp`, and whatever
// further tables a test names.

/// A header, with `slots[i]` patched to the offset of `parts[i]`.
fn assemble(mut head: Vec<u8>, slots: &[usize], parts: &[Vec<u8>]) -> Vec<u8> {
    assert_eq!(slots.len(), parts.len(), "a slot for every part");
    let mut body: Vec<u8> = Vec::new();
    for (slot, part) in slots.iter().zip(parts) {
        let offset = u16::try_from(head.len() + body.len()).expect("a table under 64 KB");
        head[*slot..*slot + 2].copy_from_slice(&offset.to_be_bytes());
        body.extend_from_slice(part);
    }
    head.extend(body);
    head
}

/// Coverage format 1: the glyphs, sorted, as the format requires.
fn coverage(glyphs: &[u16]) -> Vec<u8> {
    let mut sorted = glyphs.to_vec();
    sorted.sort_unstable();
    let mut out = u16s(&[1, u16::try_from(sorted.len()).expect("a small coverage")]);
    out.extend(u16s(&sorted));
    out
}

/// One lookup of `kind`, its subtables in order.
fn lookup(kind: u16, subtables: &[Vec<u8>]) -> Vec<u8> {
    let count = u16::try_from(subtables.len()).expect("a small lookup");
    let mut head = u16s(&[kind, 0, count]);
    head.extend(vec![0u8; subtables.len() * 2]);
    let slots: Vec<usize> = (0..subtables.len()).map(|i| 6 + i * 2).collect();
    assemble(head, &slots, subtables)
}

/// `LigatureSubstFormat1` of one ligature: `first` then `rest` become `into`.
fn ligature_subst(first: u16, rest: &[u16], into: u16) -> Vec<u8> {
    let components = u16::try_from(rest.len() + 1).expect("a small ligature");
    let mut ligature = u16s(&[into, components]);
    ligature.extend(u16s(rest));
    let set = assemble(u16s(&[1, 0]), &[2], &[ligature]);
    assemble(u16s(&[1, 0, 1, 0]), &[2, 6], &[coverage(&[first]), set])
}

/// `PairPosFormat1` of one pair, `first` then `second`, the first glyph's
/// advance changed by `x_advance`.
fn pair_kern(first: u16, second: u16, x_advance: i16) -> Vec<u8> {
    let mut set = u16s(&[1, second]);
    set.extend(x_advance.to_be_bytes());
    // Format 1, the coverage, `XAdvance` for the first glyph and nothing for
    // the second, one pair set.
    assemble(
        u16s(&[1, 0, 0x0004, 0, 1, 0]),
        &[2, 10],
        &[coverage(&[first]), set],
    )
}

/// A `GSUB` or `GPOS`: `DFLT` and `latn`, each default language system
/// naming every feature, and each feature naming the lookups given.
fn layout_table(features: &[([u8; 4], Vec<u16>)], lookups: &[Vec<u8>]) -> Vec<u8> {
    layout_table_for(&[*b"DFLT", *b"latn"], features, lookups)
}

/// [`layout_table`], declaring `scripts` alone.
fn layout_table_for(
    scripts: &[[u8; 4]],
    features: &[([u8; 4], Vec<u16>)],
    lookups: &[Vec<u8>],
) -> Vec<u8> {
    let feature_count = u16::try_from(features.len()).expect("a small feature list");
    let mut lang_sys = u16s(&[0, 0xFFFF, feature_count]);
    lang_sys.extend(u16s(&(0..feature_count).collect::<Vec<u16>>()));
    let script = assemble(u16s(&[0, 0]), &[0], &[lang_sys]);

    let mut script_head = u16s(&[u16::try_from(scripts.len()).expect("a few scripts")]);
    let mut script_slots = Vec::new();
    for tag in scripts {
        script_head.extend_from_slice(tag);
        script_slots.push(script_head.len());
        script_head.extend(u16s(&[0]));
    }
    let script_list = assemble(script_head, &script_slots, &vec![script; scripts.len()]);

    let mut feature_head = u16s(&[feature_count]);
    let mut feature_slots = Vec::new();
    let mut feature_tables = Vec::new();
    for (tag, indices) in features {
        feature_head.extend_from_slice(tag);
        feature_slots.push(feature_head.len());
        feature_head.extend(u16s(&[0]));
        let mut table = u16s(&[0, u16::try_from(indices.len()).expect("a small feature")]);
        table.extend(u16s(indices));
        feature_tables.push(table);
    }
    let feature_list = assemble(feature_head, &feature_slots, &feature_tables);

    let mut list_head = u16s(&[u16::try_from(lookups.len()).expect("a small lookup list")]);
    list_head.extend(vec![0u8; lookups.len() * 2]);
    let slots: Vec<usize> = (0..lookups.len()).map(|i| 2 + i * 2).collect();
    let lookup_list = assemble(list_head, &slots, lookups);

    assemble(
        u16s(&[1, 0, 0, 0, 0]),
        &[4, 6, 8],
        &[script_list, feature_list, lookup_list],
    )
}

/// The runs `text` shapes to along a line, through `shaper`.
fn line_runs(shaper: &Shaper<'_>, text: &str) -> Vec<ShapedRun> {
    shaper.shape_text(text, BaseDirection::Auto).1
}

/// Every glyph of every run, in order.
fn glyphs(runs: &[ShapedRun]) -> Vec<ShapedGlyph> {
    runs.iter()
        .flat_map(|run| run.glyphs().iter().copied())
        .collect()
}

/// `text`'s byte offset of each character, as the clusters a run carries.
fn clusters(text: &str) -> Vec<u32> {
    text.char_indices()
        .map(|(at, _)| u32::try_from(at).expect("a short text"))
        .collect()
}

// --- a Graphite description ----------------------------------------------
//
// FT-07d.2's face, `graphite_face`: a Latin face whose `Silf` holds no
// description, beside a `Glat`, `Gloc`, `Feat` and `Sill` of the smallest
// form each version takes; and the same face given passes, `passes_face`,
// its `Silf` a description the rules of `passes_description` compile into.
// Both are `graphite_face`'s, which `fingerprints.rs` shares.

/// The two glyphs [`passes_face`] shapes `fix` to: the ligature, standing for
/// `f` and `i`, and the shifted `x`.
fn passed_fix(face: &Face) -> Vec<ShapedGlyph> {
    let mut x = face.plain(GX, 2);
    x.x_offset = i32::from(SHIFT.0);
    x.y_offset = i32::from(SHIFT.1);
    vec![face.plain(GFI, 0), x]
}

/// `f` and `i` ligated to glyph 4 under `liga`.
fn fi_ligature() -> Vec<u8> {
    layout_table(
        &[(*b"liga", vec![0])],
        &[lookup(4, &[ligature_subst(GF, &[GI], GFI)])],
    )
}

/// The refusal a run over a face whose `Silf` holds no description carries:
/// the table cannot be shaped through.
fn no_description() -> Warning {
    Warning::Graphite {
        refusal: Refusal::TableMalformed {
            table: graphite::SILF,
        },
    }
}

/// Whether any of `warnings` comes from a Graphite description.
fn named_by_graphite(warnings: &[Warning]) -> bool {
    warnings
        .iter()
        .any(|warning| matches!(warning, Warning::Graphite { .. }))
}

// --- Graphite in `Shaper::shape` (FT-07d.12) --------------------------------

/// FT-07d.2's face given passes is shaped through them: `fix` ligated by
/// its substitution pass, `x` shifted by its positioning pass, each glyph
/// with its own advance and its cluster, and nothing named; an alpha made a
/// beta. The same face with no description is shaped by its `cmap` and
/// `hmtx` alone and says why once, as the face with no Graphite table at all
/// does not.
#[test]
fn a_graphite_only_face_is_shaped_through_its_passes() {
    let face = passes_face();
    let bytes = face.build();
    let sfnt = Sfnt::parse(&bytes).expect("the face parses");
    let shaper = Shaper::new(&sfnt);
    let runs = line_runs(&shaper, "fix");
    assert_eq!(runs.len(), 1, "one Latin run");
    assert_eq!(
        glyphs(&runs),
        passed_fix(&face),
        "substituted and positioned"
    );
    assert!(runs[0].warnings().is_empty(), "{:?}", runs[0].warnings());
    let runs = line_runs(&shaper, "αβ");
    assert_eq!(
        glyphs(&runs),
        vec![face.plain(GBETA, 0), face.plain(GBETA, 2)],
        "the alpha made a beta"
    );
    assert!(runs.iter().all(|run| run.warnings().is_empty()));

    // No description: the `cmap`-only run, named once.
    let text = "fix";
    let empty = graphite_face();
    let bytes = empty.build();
    let sfnt = Sfnt::parse(&bytes).expect("the face parses");
    let runs = line_runs(&Shaper::new(&sfnt), text);
    let plain: Vec<ShapedGlyph> = text
        .chars()
        .zip(clusters(text))
        .map(|(c, cluster)| empty.plain(empty.glyph(c), cluster))
        .collect();
    assert_eq!(glyphs(&runs), plain, "the cmap-only glyphs");
    assert_eq!(runs[0].warnings(), &[no_description()], "named once");
    let mut bare = empty.clone();
    for tag in [b"Silf", b"Glat", b"Gloc", b"Feat", b"Sill"] {
        bare = bare.without(tag);
    }
    let bytes = bare.build();
    let sfnt = Sfnt::parse(&bytes).expect("the bare face parses");
    let runs = line_runs(&Shaper::new(&sfnt), text);
    assert_eq!(glyphs(&runs), plain, "the face without its Silf");
    assert!(runs.iter().all(|run| run.warnings().is_empty()));
}

/// The precedence: a run whose script the face's OpenType Layout tables
/// declare, or whose tables declare `DFLT`, takes the OpenType path as it
/// always has; a run whose script they declare nothing for takes the
/// Graphite passes. A `GPOS` declaring Greek alone leaves a Latin run to the
/// passes and kerns a Greek one, which the passes then do not touch; a
/// `GSUB` declaring `DFLT` takes every run.
#[test]
fn a_face_carrying_both_takes_the_path_the_design_states() {
    let greek_kern = layout_table_for(
        &[*b"grek"],
        &[(*b"kern", vec![0])],
        &[lookup(2, &[pair_kern(GALPHA, GBETA, -40)])],
    );
    let face = passes_face().with(b"GPOS", greek_kern);
    let bytes = face.build();
    let sfnt = Sfnt::parse(&bytes).expect("the face parses");
    let shaper = Shaper::new(&sfnt);
    let runs = line_runs(&shaper, "fix");
    assert_eq!(glyphs(&runs), passed_fix(&face), "Latin takes the passes");
    assert!(runs.iter().all(|run| run.warnings().is_empty()));
    let runs = line_runs(&shaper, "αβ");
    let mut alpha = face.plain(GALPHA, 0);
    alpha.x_advance -= 40;
    assert_eq!(
        glyphs(&runs),
        vec![alpha, face.plain(GBETA, 2)],
        "Greek is kerned by the GPOS, and its alpha stays"
    );
    assert!(runs.iter().all(|run| run.warnings().is_empty()));

    // A `GSUB` of `DFLT` and `latn` beside the passes: the OpenType path
    // for every run, its ligature and no shift.
    let face = passes_face().with(b"GSUB", fi_ligature());
    let bytes = face.build();
    let sfnt = Sfnt::parse(&bytes).expect("the face parses");
    let shaper = Shaper::new(&sfnt);
    let runs = line_runs(&shaper, "fix");
    assert_eq!(
        glyphs(&runs),
        vec![face.plain(GFI, 0), face.plain(GX, 2)],
        "the GSUB's ligature, no shift"
    );
    let runs = line_runs(&shaper, "αβ");
    assert_eq!(
        glyphs(&runs),
        vec![face.plain(GALPHA, 0), face.plain(GBETA, 2)]
    );
    assert!(runs.iter().all(|run| run.warnings().is_empty()));
}

/// Every run of a paragraph over a face whose `Silf` holds no description
/// says so, and each once, however many glyphs it holds; a run of no glyphs
/// too.
#[test]
fn every_run_over_a_face_of_no_description_is_named_once() {
    let face = graphite_face();
    let bytes = face.build();
    let sfnt = Sfnt::parse(&bytes).expect("the face parses");
    let shaper = Shaper::new(&sfnt);
    let text = "fixfixfix αβαβ fi";
    let runs = line_runs(&shaper, text);
    assert!(runs.len() >= 2, "a Latin and a Greek run: {}", runs.len());
    for run in &runs {
        assert_eq!(run.warnings(), &[no_description()], "run {:?}", run.text());
    }
    let empty = Run {
        text: 2..2,
        script: Script::Latin,
        level: Level::LTR,
        orientation: Orientation::Horizontal,
    };
    let shaped = shaper.shape(text, &empty);
    assert!(shaped.glyphs().is_empty());
    assert_eq!(shaped.warnings(), &[no_description()]);
}

/// A `GPOS` beside the `Silf` that declares the run's script is an OpenType
/// Layout table the run takes: kerned, and nothing names the description.
#[test]
fn a_face_carrying_gpos_beside_its_silf_takes_the_opentype_path() {
    let face = passes_face().with(
        b"GPOS",
        layout_table(
            &[(*b"kern", vec![0])],
            &[lookup(2, &[pair_kern(GF, GI, -40)])],
        ),
    );
    let bytes = face.build();
    let sfnt = Sfnt::parse(&bytes).expect("the face parses");
    let runs = line_runs(&Shaper::new(&sfnt), "fi");
    let shaped = glyphs(&runs);
    assert_eq!(shaped.len(), 2, "not ligated by the passes");
    assert_eq!(
        shaped[0].x_advance,
        i32::from(face.advances[usize::from(GF)]) - 40,
        "the pair kerned"
    );
    assert!(runs.iter().all(|run| run.warnings().is_empty()));
}

/// A `GSUB` this crate cannot read is no OpenType path to take: the face's
/// only readable layout tables are still Graphite's, and its passes shape
/// every run.
#[test]
fn an_unreadable_gsub_leaves_the_face_graphite_only() {
    let mut unreadable = fi_ligature();
    unreadable[0..2].copy_from_slice(&2u16.to_be_bytes());
    let face = passes_face().with(b"GSUB", unreadable);
    let bytes = face.build();
    let sfnt = Sfnt::parse(&bytes).expect("the face parses");
    let runs = line_runs(&Shaper::new(&sfnt), "fix");
    assert_eq!(glyphs(&runs), passed_fix(&face), "the passes ran");
    assert!(runs.iter().all(|run| run.warnings().is_empty()));
}

/// A face carrying `morx` beside its `Silf` is AAT's to shape, so its runs
/// take no pass and nothing Graphite's names them; a face with Graphite's
/// attribute tables and no `Silf` has no description; and a `GDEF`, which
/// runs nothing, leaves a face with a `Silf` a Graphite description.
#[test]
fn only_a_silf_with_no_morx_is_shaped_through_its_passes() {
    let with_morx = passes_face().with(b"morx", 0x0002_0000u32.to_be_bytes().to_vec());
    let bytes = with_morx.build();
    let sfnt = Sfnt::parse(&bytes).expect("the face with morx parses");
    let runs = line_runs(&Shaper::new(&sfnt), "fix");
    assert_eq!(glyphs(&runs).len(), 3, "no pass ligated");
    assert!(runs.iter().all(|run| !named_by_graphite(run.warnings())));

    let without_silf = graphite_face().without(b"Silf");
    let bytes = without_silf.build();
    let sfnt = Sfnt::parse(&bytes).expect("the face without Silf parses");
    let runs = line_runs(&Shaper::new(&sfnt), "fi");
    assert!(runs.iter().all(|run| run.warnings().is_empty()));

    let mut gdef = 0x0001_0000u32.to_be_bytes().to_vec();
    gdef.extend(u16s(&[0, 0, 0, 0]));
    let with_gdef = passes_face().with(b"GDEF", gdef);
    let bytes = with_gdef.build();
    let sfnt = Sfnt::parse(&bytes).expect("the face with GDEF parses");
    let runs = line_runs(&Shaper::new(&sfnt), "fix");
    assert_eq!(glyphs(&runs), passed_fix(&with_gdef), "the passes ran");
}

/// A column of the face: its sideways run is shaped through the passes
/// along a line, and its upright run — Graphite has no column — as one of a
/// face with no layout tables, saying only that its metrics were
/// synthesized, the face having no `vmtx`.
#[test]
fn a_column_takes_the_passes_sideways_and_not_upright() {
    let face = passes_face();
    let bytes = face.build();
    let sfnt = Sfnt::parse(&bytes).expect("the face parses");
    // Latin stands sideways in a column and Han upright, so the column is
    // two runs, one of each.
    let runs = Shaper::new(&sfnt)
        .shape_text_vertical("fi\u{6F22}", BaseDirection::Auto)
        .1;
    let orientations: Vec<Orientation> = runs.iter().map(ShapedRun::orientation).collect();
    assert_eq!(
        orientations,
        vec![Orientation::Sideways, Orientation::Upright]
    );
    assert_eq!(
        runs[0].glyphs(),
        &[face.plain(GFI, 0)],
        "the sideways run ligated"
    );
    assert!(runs[0].warnings().is_empty(), "{:?}", runs[0].warnings());
    assert_eq!(runs[1].warnings(), &[Warning::VerticalMetricsSynthesized]);
}

// --- the vendored faces (FT-07d.3) ---------------------------------------
//
// By `include_bytes!`, so no test here depends on a filesystem it could find
// missing and skip, and so a run under `wasm32-wasip1`, which grants none,
// reads the same faces.

/// Dai Banna SIL 4.000: a Graphite description and no OpenType Layout.
const DAI_BANNA: &[u8] = include_bytes!("../data/graphite/DaiBannaSIL-Regular.ttf");
/// Tagmukay 2.000: a Graphite description beside a `GSUB`.
const TAGMUKAY: &[u8] = include_bytes!("../data/graphite/Tagmukay-Regular.ttf");
/// Awami Nastaliq 3.500: compressed tables beside a one-lookup `GPOS`.
const AWAMI: &[u8] = include_bytes!("../data/graphite/AwamiNastaliq-Regular.ttf");

/// The table tag `tag` as `Sfnt::table` takes it.
fn tag(tag: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*tag)
}

/// The `name` table's Windows, Unicode BMP, US English string `id`, read by
/// this test's own few lines: a format 0 or 1 header, its records, and
/// UTF-16BE storage.
fn name(face: &Sfnt<'_>, id: u16) -> Option<String> {
    let table = face.table(tag(b"name"))?;
    let u16_at = |at: usize| -> Option<u16> {
        Some(u16::from_be_bytes([*table.get(at)?, *table.get(at + 1)?]))
    };
    let count = usize::from(u16_at(2)?);
    let storage = usize::from(u16_at(4)?);
    for record in 0..count {
        let at = 6 + record * 12;
        let (platform, encoding, language, name_id) = (
            u16_at(at)?,
            u16_at(at + 2)?,
            u16_at(at + 4)?,
            u16_at(at + 6)?,
        );
        if (platform, encoding, language, name_id) != (3, 1, 0x0409, id) {
            continue;
        }
        let length = usize::from(u16_at(at + 8)?);
        let start = storage + usize::from(u16_at(at + 10)?);
        let bytes = table.get(start..start + length)?;
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16(&units).ok();
    }
    None
}

/// Each vendored face is the release THIRDPARTY.md records: it parses as an
/// sfnt, carries the four Graphite tables and `Sill`, names the family and
/// version its release names, is the length its release's file is, and
/// carries exactly the OpenType Layout tables the design's precedence turns
/// on.
#[test]
fn the_fixture_faces_are_the_ones_vendored() {
    // (bytes, family, version, length, GSUB, GPOS)
    type Vendored = (&'static [u8], &'static str, &'static str, usize, bool, bool);
    let faces: [Vendored; 3] = [
        (
            DAI_BANNA,
            "Dai Banna SIL",
            "Version 4.000",
            68_172,
            false,
            false,
        ),
        (TAGMUKAY, "Tagmukay", "Version 2.000", 124_240, true, false),
        (
            AWAMI,
            "Awami Nastaliq",
            "Version 3.500",
            644_356,
            false,
            true,
        ),
    ];
    for (bytes, family, version, length, gsub, gpos) in faces {
        assert_eq!(bytes.len(), length, "{family}'s length");
        let face = Sfnt::parse(bytes).unwrap_or_else(|| panic!("{family} parses"));
        for table in [b"Silf", b"Glat", b"Gloc", b"Feat", b"Sill"] {
            assert!(
                face.table(tag(table)).is_some_and(|t| !t.is_empty()),
                "{family} carries {}",
                String::from_utf8_lossy(table)
            );
        }
        assert_eq!(name(&face, 1).as_deref(), Some(family), "the family");
        assert_eq!(
            name(&face, 5).as_deref(),
            Some(version),
            "{family}'s version"
        );
        assert_eq!(face.table(tag(b"GSUB")).is_some(), gsub, "{family}'s GSUB");
        assert_eq!(face.table(tag(b"GPOS")).is_some(), gpos, "{family}'s GPOS");
        assert!(
            face.table(tag(b"morx")).is_none(),
            "{family} carries no morx"
        );
    }
}

/// The precedence on the vendored faces. Dai Banna SIL, which carries no
/// OpenType Layout table, takes its passes for every run: its substitution
/// pass composes `e` and the acute its pseudo-glyph map gives U+0301 — which
/// its `cmap` does not map — into `é`, and nothing is named. Tagmukay, whose
/// `GSUB` holds `DFLT`, `latn` and `tfng`, takes the OpenType path and is
/// named for nothing Graphite's. Awami Nastaliq, whose 70-byte `GPOS`
/// declares `deva` alone, takes its passes for an Urdu run — the run the
/// shaper gives is the one its description gives — and its `GPOS` for a
/// Devanagari one, which its passes never see.
#[test]
fn the_vendored_faces_take_the_path_the_precedence_gives() {
    let dai_banna = Sfnt::parse(DAI_BANNA).expect("Dai Banna SIL parses");
    let text = "e\u{301}";
    let runs = line_runs(&Shaper::new(&dai_banna), text);
    // A code a `cmap` does not map answers glyph 0, `.notdef`.
    assert_eq!(
        dai_banna
            .glyph_for_char('\u{301}')
            .filter(|&glyph| glyph != 0),
        None,
        "U+0301 is not in its cmap"
    );
    let composed = dai_banna.glyph_for_char('\u{E9}').expect("it maps é");
    assert_eq!(
        glyphs(&runs),
        vec![ShapedGlyph {
            glyph: composed,
            cluster: 0,
            x_advance: i32::from(dai_banna.advance(composed).expect("an advance")),
            ..ShapedGlyph::default()
        }],
        "e and the acute composed by the passes"
    );
    assert!(runs.iter().all(|run| run.warnings().is_empty()));

    let tagmukay = Sfnt::parse(TAGMUKAY).expect("Tagmukay parses");
    let runs = line_runs(&Shaper::new(&tagmukay), "\u{2D30}\u{2D31}\u{2D33}");
    assert!(!runs.is_empty(), "Tagmukay shapes");
    assert!(runs.iter().all(|run| !named_by_graphite(run.warnings())));

    let awami = Sfnt::parse(AWAMI).expect("Awami Nastaliq parses");
    let urdu = "\u{627}\u{631}\u{62F}\u{648}";
    let runs = line_runs(&Shaper::new(&awami), urdu);
    assert_eq!(runs.len(), 1, "one Urdu run");
    let mapped: Vec<(u16, char, u32)> = urdu
        .chars()
        .zip(clusters(urdu))
        .map(|(c, cluster)| (awami.glyph_for_char(c).unwrap_or(0), c, cluster))
        .collect();
    let (values, _) = Shaper::new(&awami)
        .graphite_features()
        .expect("a Graphite description");
    let limits = Limits::for_glyphs(mapped.len());
    let (passed, refused) = graphite::shape_run(
        &awami,
        &graphite::Request {
            scripts: &[Tag::new(b"arab")],
            mapped: &mapped,
            values: &values,
            right_to_left: true,
            limits: &limits,
        },
    );
    assert_eq!(runs[0].glyphs(), passed.as_slice(), "the passes' run");
    let said: Vec<Warning> = refused
        .into_iter()
        .map(|refusal| Warning::Graphite { refusal })
        .collect();
    assert_eq!(runs[0].warnings(), said.as_slice());
    let unshaped: Vec<(u16, i32)> = mapped
        .iter()
        .map(|(glyph, ..)| (*glyph, i32::from(awami.advance(*glyph).unwrap_or(0))))
        .collect();
    let shaped: Vec<(u16, i32)> = passed.iter().map(|g| (g.glyph, g.x_advance)).collect();
    assert_ne!(shaped, unshaped, "the passes moved the run");
    let runs = line_runs(&Shaper::new(&awami), "\u{915}\u{93F}");
    assert!(!runs.is_empty(), "a Devanagari run shapes");
    for run in &runs {
        assert!(!named_by_graphite(run.warnings()), "{:?}", run.warnings());
        let unshaped: Vec<(u16, i32)> = run
            .glyphs()
            .iter()
            .map(|g| (g.glyph, i32::from(awami.advance(g.glyph).unwrap_or(0))))
            .collect();
        let shaped: Vec<(u16, i32)> = run
            .glyphs()
            .iter()
            .map(|g| (g.glyph, g.x_advance))
            .collect();
        assert_eq!(shaped, unshaped, "the GPOS has nothing for its glyphs");
    }
}

// --- glyph attributes (FT-07d.4) ----------------------------------------
//
// A glyph's attributes are a map from number to value; `glat_and_gloc`
// writes such maps as each `Glat` version stores them — runs of consecutive
// numbers, an octabox first where the version carries them — and a `Gloc`
// in either offset size, so the answers the reader gives are compared with
// the maps the test began from.

/// The glyphs every version's test stores: an empty glyph, a single run, a
/// glyph of three runs with the extremes of an `i16`, a glyph of two runs
/// with a number past the first run's, and, where the version numbers
/// attributes in 16 bits, attributes past 255.
fn attribute_maps(version: GlatVersion) -> Vec<BTreeMap<u16, i16>> {
    let mut maps = vec![
        BTreeMap::new(),
        BTreeMap::from([(0, 5)]),
        BTreeMap::from([(1, -2), (2, 300), (3, 4), (9, i16::MIN), (10, i16::MAX)]),
        BTreeMap::from([(7, 1), (8, -1), (200, 9)]),
    ];
    if version != GlatVersion::One {
        maps.push(BTreeMap::from([
            (255, 3),
            (256, 4),
            (300, 42),
            (65_535, -7),
        ]));
    }
    maps
}

/// An octabox for glyph `glyph`, with a sub-box in each cell its bits name.
fn octabox_for(glyph: u8, cells: u16) -> Octabox {
    Octabox {
        cells,
        diagonals: [glyph, glyph + 1, glyph + 2, glyph + 3],
        subboxes: (0..16u8)
            .filter(|cell| cells & (1 << cell) != 0)
            .map(|cell| Subbox {
                cell,
                left: cell,
                right: cell + 16,
                bottom: cell + 32,
                top: cell + 48,
                diagonals: [cell + 64, cell + 80, cell + 96, cell + 112],
            })
            .collect(),
    }
}

/// Every version answers every glyph's every attribute as stored, 0 where it
/// stores nothing, through either offset size, with or without the name
/// array, octaboxes and all; and the same tables through `Tables`, a `Glat`
/// 3 compressed and decoded on the way.
#[test]
fn every_glat_version_answers_the_attributes_it_stores() {
    let versions = [
        GlatVersion::One,
        GlatVersion::Two,
        GlatVersion::Three { octaboxes: false },
        GlatVersion::Three { octaboxes: true },
    ];
    let indexes = [
        Index {
            long: false,
            names: false,
        },
        Index {
            long: true,
            names: false,
        },
        Index {
            long: false,
            names: true,
        },
        Index {
            long: true,
            names: true,
        },
    ];
    let mut checked = 0usize;
    for version in versions {
        let maps = attribute_maps(version);
        // Glyph 0 is empty and so has no octabox; the others each have one:
        // one with no sub-boxes, one with every cell, one with two, one with
        // the lower left alone.
        let cells = [0u16, 0x0000, 0xFFFF, 0x1008, 0x0001];
        let octaboxes: Vec<Option<Octabox>> = (0..maps.len())
            .map(|glyph| {
                (glyph > 0).then(|| octabox_for(u8::try_from(glyph).expect("small"), cells[glyph]))
            })
            .collect();
        let highest = maps
            .iter()
            .flat_map(|map| map.keys().copied())
            .max()
            .unwrap_or(0);
        for index in indexes {
            let count = 12;
            let (glat, gloc) = glat_and_gloc(version, &maps, &octaboxes, index, count);
            let attributes =
                Attributes::parse(&gloc, &glat, &Limits::DEFAULT).expect("the tables read");
            assert_eq!(attributes.version(), version);
            assert_eq!(attributes.glyph_count(), maps.len());
            assert_eq!(attributes.attribute_count(), count);
            for number in 0..count + 2 {
                let name = attributes.attribute_name(number);
                if index.names && number < count {
                    assert_eq!(name, Some(1000 + number));
                } else {
                    assert_eq!(name, None, "{number}");
                }
            }
            for (glyph, map) in maps.iter().enumerate() {
                let glyph = u16::try_from(glyph).expect("small");
                let mut numbers: Vec<u16> = (0..=highest.min(400)).collect();
                numbers.extend([highest, 65_534, 65_535]);
                for number in numbers {
                    let expected = map.get(&number).copied().unwrap_or(0);
                    assert_eq!(
                        attributes.attribute(glyph, number),
                        Some(expected),
                        "{version:?} {index:?} glyph {glyph} attribute {number}"
                    );
                    checked += 1;
                }
                let octabox = attributes.octabox(glyph).expect("readable");
                if version == (GlatVersion::Three { octaboxes: true }) {
                    assert_eq!(octabox, octaboxes[usize::from(glyph)].clone());
                } else {
                    assert_eq!(octabox, None);
                }
            }
            let beyond = u16::try_from(maps.len()).expect("small");
            assert_eq!(attributes.attribute(beyond, 0), None);
        }

        // The same `Glat`, compressed where its version can be, read through
        // a face's `Tables`.
        let (glat, gloc) = glat_and_gloc(version, &maps, &octaboxes, indexes[0], 12);
        let stored = match version {
            GlatVersion::Three { .. } => lz4_literals(&glat),
            _ => glat.clone(),
        };
        let silf = empty_silf();
        let tables = Tables::from_tables(
            Some(&silf[..]),
            Some(&stored[..]),
            Some(&gloc[..]),
            None,
            None,
            &Limits::DEFAULT,
        )
        .expect("a description");
        assert_eq!(tables.glat(), Some(&glat[..]), "{version:?} decoded");
        let attributes = tables
            .attributes(&Limits::DEFAULT)
            .expect("both tables")
            .expect("readable");
        for (glyph, map) in maps.iter().enumerate() {
            for (number, value) in map {
                let glyph = u16::try_from(glyph).expect("small");
                assert_eq!(attributes.attribute(glyph, *number), Some(*value));
            }
        }
    }
    assert!(checked > 10_000, "{checked} answers compared");
}

/// A glyph whose block cannot be read answers `None` for every attribute and
/// names itself, and its neighbours still answer.
#[test]
fn an_offset_past_the_glat_answers_none() {
    let version = GlatVersion::Two;
    let maps = attribute_maps(version);
    let index = Index {
        long: false,
        names: false,
    };
    let (glat, gloc) = glat_and_gloc(version, &maps, &[], index, 0);
    // `Gloc`'s offsets: eight bytes of version, flags and count, then one
    // `USHORT` a glyph and one more.
    let offset_at = |glyph: usize| 8 + glyph * 2;
    let read = |gloc: &[u8], glyph: usize| be16(gloc, offset_at(glyph));
    let set = |gloc: &mut Vec<u8>, glyph: usize, value: u16| {
        gloc[offset_at(glyph)..offset_at(glyph) + 2].copy_from_slice(&value.to_be_bytes());
    };
    let glat_len = u16::try_from(glat.len()).expect("small");

    // The last glyph's end past `Glat`'s end.
    let mut past = gloc.clone();
    set(&mut past, maps.len(), glat_len + 2);
    // Glyph 2's end set before its start: glyph 2 ends before it starts, and
    // glyph 3, whose start it is, starts before glyph 2's own.
    let mut backwards = gloc.clone();
    set(&mut backwards, 3, read(&gloc, 2) - 2);
    // Glyph 1 starting inside the header: glyph 0's end is glyph 1's start.
    let mut header = gloc.clone();
    set(&mut header, 1, 2);
    // Glyph 3 cut short inside its last run.
    let mut cut = gloc.clone();
    set(&mut cut, 4, read(&gloc, 4) - 1);

    let last = u16::try_from(maps.len() - 1).expect("small");
    // (what, the index, the glyphs it breaks, the glyphs whose data it moves
    // and so whose answers say nothing)
    type Case = (&'static str, Vec<u8>, Vec<u16>, Vec<u16>);
    let cases: [Case; 4] = [
        ("an end past the Glat", past, vec![last], vec![]),
        ("an end before the start", backwards, vec![2], vec![3]),
        ("a start inside the header", header, vec![0, 1], vec![]),
        ("a run past its block", cut, vec![3], vec![4]),
    ];
    for (what, gloc, broken, moved) in cases {
        let attributes = Attributes::parse(&gloc, &glat, &Limits::DEFAULT).expect(what);
        for (glyph, map) in maps.iter().enumerate() {
            let glyph = u16::try_from(glyph).expect("small");
            if broken.contains(&glyph) {
                for number in [0u16, 1, 2, 7, 300] {
                    assert_eq!(attributes.attribute(glyph, number), None, "{what}: {glyph}");
                    assert_eq!(
                        attributes.lookup(glyph, number),
                        Err(Refusal::GlyphUnreadable { glyph }),
                        "{what}: {glyph}"
                    );
                }
                assert_eq!(
                    attributes.runs(glyph),
                    Err(Refusal::GlyphUnreadable { glyph })
                );
            } else if moved.contains(&glyph) {
                // The glyph's block now starts inside another's: readable or
                // not, it is not this glyph's data, so nothing is asserted.
            } else {
                for (number, value) in map {
                    assert_eq!(
                        attributes.attribute(glyph, *number),
                        Some(*value),
                        "{what}: glyph {glyph} still reads"
                    );
                }
            }
        }
    }
    // A glyph past the offsets.
    let attributes = Attributes::parse(&gloc, &glat, &Limits::DEFAULT).expect("readable");
    let beyond = u16::try_from(maps.len()).expect("small");
    assert_eq!(attributes.attribute(beyond, 0), None);
    assert_eq!(
        attributes.lookup(beyond, 0),
        Err(Refusal::GlyphUnreadable { glyph: beyond })
    );
}

/// The LZ4 Block Format's worked examples, each transcribed as the block
/// of a compressed `Glat` 3 and decoded through `graphite::decompress`:
/// three literal lengths and the offset of 1 that repeats a byte.
#[test]
fn the_lz4_block_formats_examples_decode() {
    // A table of `n` bytes: `Glat` 3's header, then `n - 8` bytes counting
    // from 1.
    let table = |n: usize| -> Vec<u8> {
        let mut out = 0x0003_0000u32.to_be_bytes().to_vec();
        out.extend(0u32.to_be_bytes());
        out.extend((1..=n - 8).map(|b| u8::try_from(b % 251).expect("a byte")));
        out
    };
    let mut examples: Vec<(&str, Vec<u8>, Vec<u8>)> = Vec::new();
    // "A literal length of 48 will be represented as: 15 ... 33".
    let plain = table(48);
    let mut block = vec![0xF0, 33];
    block.extend_from_slice(&plain);
    examples.push(("48 as 15 and 33", block, plain));
    // "A literal length of 280 will be represented as: 15, 255, 10".
    let plain = table(280);
    let mut block = vec![0xF0, 255, 10];
    block.extend_from_slice(&plain);
    examples.push(("280 as 15, 255 and 10", block, plain));
    // "A literal length of 15 will be represented as: 15, 0 ... yes, the
    // zero must be output".
    let plain = table(15);
    let mut block = vec![0xF0, 0];
    block.extend_from_slice(&plain);
    examples.push(("15 as 15 and 0", block, plain));
    // "A common case is an offset of 1, meaning the last byte is repeated
    // matchlength times": nine literals ending in 7, eleven more 7s from an
    // offset of 1, and a last sequence of one literal.
    let mut plain = 0x0003_0000u32.to_be_bytes().to_vec();
    plain.extend(0u32.to_be_bytes());
    plain.push(7);
    plain.extend([7u8; 11]);
    plain.push(7);
    let mut block = vec![0x97];
    block.extend_from_slice(&plain[..9]);
    block.extend([0x01, 0x00, 0x10, 7]);
    examples.push(("an offset of 1", block, plain));

    assert_eq!(examples.len(), 4, "the LZ4 examples the design counts");
    for (what, block, plain) in examples {
        let mut stored = plain[0..4].to_vec();
        let size = u32::try_from(plain.len()).expect("small");
        stored.extend(((1u32 << 27) | size).to_be_bytes());
        stored.extend(block);
        let decoded = graphite::decompress(graphite::GLAT, &stored, &Limits::DEFAULT)
            .unwrap_or_else(|refusal| panic!("{what}: {refusal:?}"));
        assert_eq!(&*decoded, &plain[..], "{what}");
    }
}

/// The GTF's sub-box bitmap: bit index (y × 4) + x, "bit 3 indicates the
/// presence of the lower right cell, and bit 12 the upper left cell".
#[test]
fn the_gtfs_subbox_bitmap_names_its_cells() {
    let version = GlatVersion::Three { octaboxes: true };
    let maps = vec![BTreeMap::from([(0u16, 1i16)])];
    let octabox = octabox_for(1, (1 << 3) | (1 << 12));
    let index = Index {
        long: false,
        names: false,
    };
    let (glat, gloc) = glat_and_gloc(version, &maps, &[Some(octabox)], index, 1);
    let attributes = Attributes::parse(&gloc, &glat, &Limits::DEFAULT).expect("readable");
    let read = attributes
        .octabox(0)
        .expect("readable")
        .expect("an octabox");
    let cells: Vec<(u8, u8, u8)> = read
        .subboxes
        .iter()
        .map(|sub| (sub.cell, sub.column(), sub.row()))
        .collect();
    // (bit, column, row): the lower right cell, then the upper left — the
    // one example the design counts for these two tables.
    let named = vec![(3u8, 3u8, 0u8), (12, 0, 3)];
    assert_eq!(cells, named, "bit 3 lower right, bit 12 upper left");
}

/// The table of `name`, carried by `face`, as bytes.
fn raw(face: &Sfnt<'_>, name: &[u8; 4]) -> Vec<u8> {
    face.table(tag(name))
        .unwrap_or_else(|| panic!("{} is carried", String::from_utf8_lossy(name)))
        .to_vec()
}

/// A `USHORT` of `table` at `at`.
fn be16(table: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([table[at], table[at + 1]])
}

/// Every vendored face's glyph attributes read whole: each glyph `Gloc`
/// counts, and each attribute number `Gloc` declares, answers without a
/// refusal; the count is `Gloc`'s own, which in Awami Nastaliq passes the
/// face's `maxp`, its pseudo-glyphs among the glyphs `Gloc` indexes.
#[test]
fn the_vendored_faces_attributes_read_whole() {
    let limits = Limits::DEFAULT;
    // (bytes, family, glyphs Gloc counts, the Glat version)
    let faces: [(&[u8], &str, usize, GlatVersion); 3] = [
        (DAI_BANNA, "Dai Banna SIL", 421, GlatVersion::One),
        (TAGMUKAY, "Tagmukay", 347, GlatVersion::One),
        (
            AWAMI,
            "Awami Nastaliq",
            1_727,
            GlatVersion::Three { octaboxes: true },
        ),
    ];
    for (bytes, family, glyphs, version) in faces {
        let face = Sfnt::parse(bytes).unwrap_or_else(|| panic!("{family} parses"));
        let tables = Tables::parse(&face, &limits).unwrap_or_else(|| panic!("{family}'s Silf"));
        assert_eq!(tables.refusals(), &[], "{family} decodes");
        let attributes = tables
            .attributes(&limits)
            .expect("Gloc and Glat")
            .unwrap_or_else(|refusal| panic!("{family}: {refusal:?}"));
        assert_eq!(attributes.version(), version, "{family}");
        assert_eq!(attributes.glyph_count(), glyphs, "{family}");
        for glyph in 0..glyphs {
            let glyph = u16::try_from(glyph).expect("glyph ids are 16 bits");
            for number in 0..attributes.attribute_count() {
                if let Err(refusal) = attributes.lookup(glyph, number) {
                    panic!("{family} glyph {glyph} attribute {number}: {refusal:?}");
                }
            }
        }
    }

    // Awami Nastaliq's `Gloc` indexes past its `maxp`: the pseudo-glyph its
    // `Silf` maps U+200E to, 1 673, has a block, whose break weight —
    // attribute 3, as its `Silf` names it — is the GDL's default of 30.
    let face = Sfnt::parse(AWAMI).expect("Awami Nastaliq parses");
    let real = usize::from(be16(&raw(&face, b"maxp"), 4));
    assert_eq!(real, 1_672);
    let tables = Tables::parse(&face, &limits).expect("a description");
    let attributes = tables.attributes(&limits).expect("both").expect("readable");
    assert!(attributes.glyph_count() > real);
    assert_eq!(attributes.attribute(1_673, 3), Some(30));
    assert_eq!(attributes.attribute(1_673, 0), Some(0));
}

/// An octabox's four diagonals are, in the order stored, the least and
/// greatest x + y and the least and greatest x − y over the glyph's points,
/// each `255 × distance / (width + height)` rounded down: held to every
/// simple glyph of the vendored Awami Nastaliq that has an octabox, its
/// points read from `glyf` by this test's own lines.
#[test]
fn an_octabox_bounds_its_glyphs_outline() {
    let limits = Limits::DEFAULT;
    let face = Sfnt::parse(AWAMI).expect("Awami Nastaliq parses");
    let tables = Tables::parse(&face, &limits).expect("a description");
    let attributes = tables.attributes(&limits).expect("both").expect("readable");
    let head = raw(&face, b"head");
    let loca = raw(&face, b"loca");
    let glyf = raw(&face, b"glyf");
    let glyphs = usize::from(be16(&raw(&face, b"maxp"), 4));
    let long_loca = be16(&head, 50) == 1;
    let location = |glyph: usize| -> usize {
        if long_loca {
            let at = glyph * 4;
            usize::try_from(u32::from_be_bytes([
                loca[at],
                loca[at + 1],
                loca[at + 2],
                loca[at + 3],
            ]))
            .expect("an offset")
        } else {
            usize::from(be16(&loca, glyph * 2)) * 2
        }
    };
    let mut checked = 0usize;
    for glyph in 0..glyphs {
        let (start, end) = (location(glyph), location(glyph + 1));
        if end <= start {
            continue;
        }
        let data = &glyf[start..end];
        let Some(points) = simple_glyph_points(data) else {
            continue;
        };
        let edge = |at: usize| i64::from(i16::from_be_bytes([data[at], data[at + 1]]));
        let (x_min, y_min, x_max, y_max) = (edge(2), edge(4), edge(6), edge(8));
        let span = (x_max - x_min) + (y_max - y_min);
        let glyph_id = u16::try_from(glyph).expect("16 bits");
        let Some(octabox) = attributes.octabox(glyph_id).expect("readable") else {
            continue;
        };
        if span <= 0 || points.is_empty() {
            continue;
        }
        let sums: Vec<i64> = points.iter().map(|(x, y)| x + y).collect();
        let differences: Vec<i64> = points.iter().map(|(x, y)| x - y).collect();
        let scaled = |value: i64, from: i64| (value - from) * 255 / span;
        let least = |values: &[i64]| values.iter().copied().min().expect("points");
        let greatest = |values: &[i64]| values.iter().copied().max().expect("points");
        let expected = [
            scaled(least(&sums), x_min + y_min),
            scaled(greatest(&sums), x_min + y_min),
            scaled(least(&differences), x_min - y_max),
            scaled(greatest(&differences), x_min - y_max),
        ];
        let stored = [
            i64::from(octabox.sum_min()),
            i64::from(octabox.sum_max()),
            i64::from(octabox.difference_min()),
            i64::from(octabox.difference_max()),
        ];
        assert_eq!(stored, expected, "glyph {glyph}");
        checked += 1;
    }
    assert_eq!(checked, 1_194, "every simple glyph with an octabox");
}

/// A simple `glyf` glyph's points, on and off the curve, in font units;
/// `None` for a composite.
fn simple_glyph_points(data: &[u8]) -> Option<Vec<(i64, i64)>> {
    let contours = usize::try_from(i16::from_be_bytes([data[0], data[1]])).ok()?;
    if contours == 0 {
        return Some(Vec::new());
    }
    let ends_at = 10;
    let count = usize::from(be16(data, ends_at + (contours - 1) * 2)) + 1;
    let instructions = usize::from(be16(data, ends_at + contours * 2));
    let mut at = ends_at + contours * 2 + 2 + instructions;
    let mut flags = Vec::with_capacity(count);
    while flags.len() < count {
        let flag = data[at];
        at += 1;
        flags.push(flag);
        if flag & 8 != 0 {
            let repeats = data[at];
            at += 1;
            for _ in 0..repeats {
                flags.push(flag);
            }
        }
    }
    flags.truncate(count);
    let mut axis = |short: u8, same: u8| -> Vec<i64> {
        let mut out = Vec::with_capacity(count);
        let mut value = 0i64;
        for flag in &flags {
            if flag & short != 0 {
                let delta = i64::from(data[at]);
                at += 1;
                value += if flag & same != 0 { delta } else { -delta };
            } else if flag & same == 0 {
                value += i64::from(i16::from_be_bytes([data[at], data[at + 1]]));
                at += 2;
            }
            out.push(value);
        }
        out
    };
    let xs = axis(2, 16);
    let ys = axis(4, 32);
    Some(xs.into_iter().zip(ys).collect())
}

// --- features and languages (FT-07d.5) ------------------------------------
//
// `feat_table` and `sill_table` write the two tables from what a test states
// — each feature's id, flags and settings in order, each language's code and
// settings — and the values the shaper gives are compared with what the
// statements and the design's order make of them.

/// A `Feat` 2 of `features`, each its id, flags and setting values in order.
fn feat_table(features: &[(u32, u16, &[i16])]) -> Vec<u8> {
    let mut out = 0x0002_0000u32.to_be_bytes().to_vec();
    out.extend(u16s(&[
        u16::try_from(features.len()).expect("a few features"),
        0,
        0,
        0,
    ]));
    let mut offset = 12 + features.len() * 16;
    let mut settings: Vec<u8> = Vec::new();
    for (index, (id, flags, values)) in features.iter().enumerate() {
        out.extend(id.to_be_bytes());
        out.extend(u16s(&[u16::try_from(values.len()).expect("a few"), 0]));
        out.extend(u32::try_from(offset).expect("small").to_be_bytes());
        let label = 256 + u16::try_from(index).expect("small");
        out.extend(u16s(&[*flags, label]));
        for (n, value) in values.iter().enumerate() {
            settings.extend(value.to_be_bytes());
            settings.extend((label * 16 + u16::try_from(n).expect("small")).to_be_bytes());
        }
        offset += values.len() * 4;
    }
    out.extend(settings);
    out
}

/// One setting a `Sill` language asks: a feature's id and its value.
type Setting = (u32, i16);

/// A `Sill` of `languages`, each its code and its settings, and the GTF's
/// one entry more.
fn sill_table(languages: &[([u8; 4], &[Setting])]) -> Vec<u8> {
    let count = u16::try_from(languages.len()).expect("a few");
    let mut out = 0x0001_0000u32.to_be_bytes().to_vec();
    out.extend(u16s(&[count, 0, 0, 0]));
    let mut offset = 12 + (languages.len() + 1) * 8;
    let mut settings: Vec<u8> = Vec::new();
    for (code, values) in languages {
        out.extend_from_slice(code);
        out.extend(u16s(&[
            u16::try_from(values.len()).expect("a few"),
            u16::try_from(offset).expect("small"),
        ]));
        for (id, value) in values.iter() {
            settings.extend(id.to_be_bytes());
            settings.extend(value.to_be_bytes());
            settings.extend([0, 0]);
        }
        offset += values.len() * 8;
    }
    // The bogus entry, whose offset finds the last language's end.
    out.extend(*b"+1\0\0");
    out.extend(u16s(&[0, u16::try_from(offset).expect("small")]));
    out.extend(settings);
    out
}

/// A feature id from its four characters.
fn id(tag: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*tag)
}

/// The Graphite face with `feat` and `sill` in place of its own.
fn face_with(feat: Vec<u8>, sill: Vec<u8>) -> Face {
    graphite_face().with(b"Feat", feat).with(b"Sill", sill)
}

/// The features most tests ask about: a boolean pair, one whose default is
/// listed first and is not 0, one of three values, the language feature of
/// no settings, and one whose flags name its default by index.
fn five_features() -> Vec<u8> {
    feat_table(&[
        (id(b"ss01"), 0x8000, &[0, 1]),
        (id(b"hehk"), 0x8000, &[1, 0]),
        (id(b"punc"), 0x8000, &[0, 1, 2]),
        (1, 0x8000, &[]),
        (id(b"cv78"), 0xC001, &[1, 2]),
    ])
}

/// The languages most tests ask about.
fn two_languages() -> Vec<u8> {
    sill_table(&[
        (*b"ks\0\0", &[(id(b"punc"), 1), (id(b"ss01"), 1)]),
        (*b"urd\0", &[(id(b"hehk"), 0)]),
    ])
}

/// What a test asks a shaper for: its settings, its own features where it
/// names them, and its language.
#[derive(Clone, Copy, Debug, Default)]
struct Ask<'a> {
    settings: &'a [(Tag, u32)],
    features: Option<(&'a [Tag], &'a [Tag])>,
    language: Option<Tag>,
}

impl<'a> Ask<'a> {
    fn settings(settings: &'a [(Tag, u32)]) -> Ask<'a> {
        Ask {
            settings,
            ..Ask::default()
        }
    }

    fn language(tag: &[u8; 4]) -> Ask<'a> {
        Ask {
            language: Some(Tag::new(tag)),
            ..Ask::default()
        }
    }
}

/// The feature values and refusals of the face `bytes` through a shaper
/// asked for `ask`.
fn values_in(bytes: &[u8], ask: &Ask<'_>) -> (Vec<i16>, Vec<Refusal>) {
    let sfnt = Sfnt::parse(bytes).expect("the face parses");
    let mut shaper = Shaper::new(&sfnt).with_settings(ask.settings);
    if let Some((gsub, gpos)) = ask.features {
        shaper = shaper.with_features(gsub, gpos);
    }
    if let Some(language) = ask.language {
        shaper = shaper.with_language(language);
    }
    let (values, refusals) = shaper.graphite_features().expect("a Graphite description");
    (values.as_slice().to_vec(), refusals)
}

/// [`values_in`] for a face this test describes.
fn values_of(face: &Face, ask: &Ask<'_>) -> (Vec<i16>, Vec<Refusal>) {
    values_in(&face.build(), ask)
}

/// A feature keeps its default — its first setting, or the one its flags
/// name — unless a setting or a turned-on feature names it, and a face with
/// no `Silf` has no Graphite features to value at all.
#[test]
fn a_feature_keeps_its_default_unless_a_setting_names_it() {
    let face = face_with(five_features(), two_languages());
    let defaults = vec![0, 1, 0, 0, 2];
    assert_eq!(
        values_of(&face, &Ask::default()),
        (defaults.clone(), vec![])
    );

    let punc = [(Tag::new(b"punc"), 2)];
    assert_eq!(
        values_of(&face, &Ask::settings(&punc)),
        (vec![0, 1, 2, 0, 2], vec![])
    );
    let hehk = [(Tag::new(b"hehk"), 0)];
    assert_eq!(
        values_of(&face, &Ask::settings(&hehk)),
        (vec![0, 0, 0, 0, 2], vec![])
    );
    // The language feature has no settings: the GDL's boolean, 0 or 1.
    let lang = [(Tag(1), 1)];
    assert_eq!(
        values_of(&face, &Ask::settings(&lang)),
        (vec![0, 1, 0, 1, 2], vec![])
    );
    // A turned-on feature is set to 1, and every other keeps its default.
    let on = [Tag::new(b"ss01")];
    assert_eq!(
        values_of(
            &face,
            &Ask {
                features: Some((&on[..], &[][..])),
                ..Ask::default()
            }
        ),
        (vec![1, 1, 0, 0, 2], vec![])
    );
    assert_eq!(
        values_of(
            &face,
            &Ask {
                features: Some((&[][..], &on[..])),
                ..Ask::default()
            }
        ),
        (vec![1, 1, 0, 0, 2], vec![])
    );
    // Settings over a turned-on feature: the setting is the later word.
    let off = [(Tag::new(b"ss01"), 0)];
    assert_eq!(
        values_of(
            &face,
            &Ask {
                settings: &off,
                features: Some((&on[..], &[][..])),
                language: None,
            }
        ),
        (defaults, vec![])
    );

    // A face with no `Silf` is no Graphite description.
    let plain = face.clone().without(b"Silf");
    let bytes = plain.build();
    let sfnt = Sfnt::parse(&bytes).expect("parses");
    assert!(Shaper::new(&sfnt).graphite_features().is_none());
    // One with a `Silf` and no `Feat` has none to value.
    let bare = face.without(b"Feat");
    assert_eq!(values_of(&bare, &Ask::default()), (vec![], vec![]));
}

/// A language `Sill` lists takes its settings, asked for by a tag whose
/// letters are its code; one `Sill` does not list takes the defaults and is
/// not named; and the caller's settings stand over the language's.
#[test]
fn a_language_takes_its_sill_settings() {
    let face = face_with(five_features(), two_languages());
    assert_eq!(
        values_of(&face, &Ask::language(b"URD ")),
        (vec![0, 0, 0, 0, 2], vec![])
    );
    assert_eq!(
        values_of(&face, &Ask::language(b"urd ")),
        (vec![0, 0, 0, 0, 2], vec![])
    );
    assert_eq!(
        values_of(&face, &Ask::language(b"ks  ")),
        (vec![1, 1, 1, 0, 2], vec![])
    );
    // An OpenType language tag whose letters are not a code `Sill` lists
    // selects nothing, and nothing is named: most languages are not listed.
    assert_eq!(
        values_of(&face, &Ask::language(b"TRK ")),
        (vec![0, 1, 0, 0, 2], vec![])
    );
    let hehk = [(Tag::new(b"hehk"), 1)];
    assert_eq!(
        values_of(
            &face,
            &Ask {
                settings: &hehk,
                ..Ask::language(b"urd ")
            }
        ),
        (vec![0, 1, 0, 0, 2], vec![])
    );
    let on = [Tag::new(b"ss01")];
    assert_eq!(
        values_of(
            &face,
            &Ask {
                features: Some((&on[..], &[][..])),
                ..Ask::language(b"urd ")
            }
        ),
        (vec![1, 0, 0, 0, 2], vec![])
    );
    // A `Sill` value is the face's own statement, taken as written even
    // where the feature does not declare it.
    let odd = face_with(
        five_features(),
        sill_table(&[(*b"xyz\0", &[(id(b"punc"), 9)])]),
    );
    assert_eq!(
        values_of(&odd, &Ask::language(b"xyz ")),
        (vec![0, 1, 9, 0, 2], vec![])
    );
}

/// A tag naming no feature the face declares, and a value a feature does not
/// declare, is ignored and named, each once; what is declared still applies.
#[test]
fn a_setting_the_face_does_not_declare_is_ignored_and_named() {
    let face = face_with(five_features(), two_languages());
    let settings = [
        (Tag::new(b"kern"), 0),
        (Tag::new(b"punc"), 7),
        (Tag::new(b"ss01"), 1),
        (Tag::new(b"kern"), 0),
        (Tag::new(b"hehk"), 70_000),
    ];
    assert_eq!(
        values_of(&face, &Ask::settings(&settings)),
        (
            vec![1, 1, 0, 0, 2],
            vec![
                Refusal::UndeclaredFeature {
                    feature: id(b"kern")
                },
                Refusal::UndeclaredSetting {
                    feature: id(b"punc"),
                    value: 7
                },
                Refusal::UndeclaredSetting {
                    feature: id(b"hehk"),
                    value: 70_000
                },
            ]
        )
    );
    // `with_features` names OpenType's features, and a Graphite face has
    // none of them: each is named once, whichever list names it.
    let gsub = [Tag::new(b"liga"), Tag::new(b"ccmp")];
    let gpos = [Tag::new(b"kern"), Tag::new(b"liga")];
    assert_eq!(
        values_of(
            &face,
            &Ask {
                features: Some((&gsub[..], &gpos[..])),
                ..Ask::default()
            }
        ),
        (
            vec![0, 1, 0, 0, 2],
            vec![
                Refusal::UndeclaredFeature {
                    feature: id(b"liga")
                },
                Refusal::UndeclaredFeature {
                    feature: id(b"ccmp")
                },
                Refusal::UndeclaredFeature {
                    feature: id(b"kern")
                },
            ]
        )
    );
    // A feature declaring 2 and not 1 is not turned on by being named.
    let two = face_with(
        feat_table(&[(id(b"alts"), 0x8000, &[0, 2])]),
        two_languages(),
    );
    let on = [Tag::new(b"alts")];
    assert_eq!(
        values_of(
            &two,
            &Ask {
                features: Some((&on[..], &[][..])),
                ..Ask::default()
            }
        ),
        (
            vec![0],
            vec![Refusal::UndeclaredSetting {
                feature: id(b"alts"),
                value: 1
            }]
        )
    );
    // A language's setting naming a feature `Feat` does not declare.
    let stray = face_with(
        five_features(),
        sill_table(&[(*b"xx\0\0", &[(id(b"zzzz"), 1), (id(b"ss01"), 1)])]),
    );
    assert_eq!(
        values_of(&stray, &Ask::language(b"xx  ")),
        (
            vec![1, 1, 0, 0, 2],
            vec![Refusal::UndeclaredFeature {
                feature: id(b"zzzz")
            }]
        )
    );
    // A `Feat` or `Sill` that cannot be read is answered without, and named.
    let mut broken = five_features();
    broken[1] = 9;
    let unreadable = face_with(broken, two_languages());
    assert_eq!(
        values_of(&unreadable, &Ask::default()),
        (
            vec![],
            vec![Refusal::UnknownVersion {
                table: graphite::FEAT,
                version: 0x0009_0000
            }]
        )
    );
    let mut broken = two_languages();
    broken[1] = 7;
    let unreadable = face_with(five_features(), broken);
    assert_eq!(
        values_of(&unreadable, &Ask::language(b"ks  ")),
        (
            vec![0, 1, 0, 0, 2],
            vec![Refusal::UnknownVersion {
                table: graphite::SILL,
                version: 0x0007_0000
            }]
        )
    );
}

/// The `feat` chapter's and the GDL's feature examples, transcribed as
/// `Feat` bytes and counted.
#[test]
fn the_feat_examples_hold() {
    let mut held = 0usize;

    // The `feat` chapter: "number spacing", flags 0xC001 — exclusive, with
    // the default named by its low byte, setting 1: proportional numbers.
    let spacing = face_with(
        feat_table(&[(id(b"nspc"), 0xC001, &[0, 1])]),
        two_languages(),
    );
    assert_eq!(values_of(&spacing, &Ask::default()), (vec![1], vec![]));
    held += 1;

    // The GDL's `ligatures`: settings all 3, std 2, min 1 and no 0, the
    // default std, which a compiled `Feat` lists first.
    let ligatures = face_with(
        feat_table(&[(id(b"ligs"), 0x8000, &[2, 3, 1, 0])]),
        two_languages(),
    );
    assert_eq!(values_of(&ligatures, &Ask::default()), (vec![2], vec![]));
    let none = [(Tag::new(b"ligs"), 0)];
    assert_eq!(
        values_of(&ligatures, &Ask::settings(&none)),
        (vec![0], vec![])
    );
    held += 1;

    // The GDL's `eng`: its public id `cv43` and its hidden `Engs`, two
    // features, the second an alias, each keeping a value of its own.
    let eng = feat_table(&[
        (id(b"cv43"), 0x8000, &[0, 1, 2, 3]),
        (id(b"Engs"), 0x8001, &[0, 1, 2, 3]),
    ]);
    let features = graphite::Features::parse(&eng).expect("readable");
    assert!(!features.feature(0).expect("cv43").is_alias());
    assert!(features.feature(1).expect("Engs").is_alias());
    let face = face_with(eng, two_languages());
    let capital = [(Tag::new(b"Engs"), 2)];
    assert_eq!(
        values_of(&face, &Ask::settings(&capital)),
        (vec![0, 2], vec![])
    );
    held += 1;

    assert_eq!(held, 3, "the Feat examples the design counts");
}

/// The GTF's and the GDL's language examples, transcribed as `Sill` bytes
/// and counted.
#[test]
fn the_sill_examples_hold() {
    let mut held = 0usize;

    // "The code “en” is represented by the four bytes [101, 110, 0, 0]."
    assert_eq!(
        graphite::Languages::code_for(Tag::new(b"en  ")),
        [101, 110, 0, 0]
    );
    let english = face_with(
        five_features(),
        sill_table(&[([101, 110, 0, 0], &[(id(b"ss01"), 1)])]),
    );
    assert_eq!(
        values_of(&english, &Ask::language(b"en  ")),
        (vec![1, 1, 0, 0, 2], vec![])
    );
    held += 1;

    // The GDL's language table for Arabic script: three groups, each a list
    // of codes and the settings they share. Its settings are names; here
    // each feature's values number them: `meem` none 0 and sindhi 1, `edig`
    // none 0, sindhi 1 and urdu 2, `shkr` none 0 and sindhiUrdu 1, `hehA`
    // none 0, kurdish 1 and urdu 2.
    let features = feat_table(&[
        (id(b"meem"), 0x8000, &[0, 1]),
        (id(b"edig"), 0x8000, &[0, 1, 2]),
        (id(b"shkr"), 0x8000, &[0, 1]),
        (id(b"hehA"), 0x8000, &[0, 1, 2]),
    ]);
    let sindhi: &[Setting] = &[(id(b"meem"), 1), (id(b"edig"), 1), (id(b"shkr"), 1)];
    let kurdish: &[Setting] = &[(id(b"hehA"), 1)];
    let urdu: &[Setting] = &[(id(b"hehA"), 2), (id(b"edig"), 2), (id(b"shkr"), 1)];
    // A group's codes, the settings they share, and the four features'
    // values a code asks.
    type Group<'a> = (&'a [&'a [u8; 4]], &'a [Setting], [i16; 4]);
    let groups: [Group<'_>; 3] = [
        (&[b"snd\0", b"sd\0\0"], sindhi, [1, 1, 1, 0]),
        (
            &[b"bdh\0", b"ckb\0", b"kmr\0", b"kur\0", b"sdh\0"],
            kurdish,
            [0, 0, 0, 1],
        ),
        (&[b"urd\0", b"ur\0\0"], urdu, [0, 2, 1, 2]),
    ];
    let mut entries: Vec<([u8; 4], &[Setting])> = Vec::new();
    for (codes, settings, _) in &groups {
        for code in *codes {
            entries.push((**code, *settings));
        }
    }
    entries.sort_by_key(|(code, _)| *code);
    let face = face_with(features, sill_table(&entries));
    for (codes, _, expected) in &groups {
        for code in *codes {
            let mut tag = **code;
            for byte in &mut tag {
                if *byte == 0 {
                    *byte = b' ';
                }
            }
            assert_eq!(
                values_of(&face, &Ask::language(&tag)),
                (expected.to_vec(), vec![]),
                "{}",
                String::from_utf8_lossy(&tag)
            );
        }
    }
    held += 1;

    assert_eq!(held, 2, "the Sill examples the design counts");
}

/// The vendored faces' `Feat` and `Sill` read as their authors compiled
/// them: Dai Banna SIL's `Feat` 1 holds the language feature alone, and
/// Awami Nastaliq's twelve features take their first settings as defaults
/// and its languages their `Sill` settings.
#[test]
fn the_vendored_faces_features_and_languages_read() {
    assert_eq!(values_in(DAI_BANNA, &Ask::default()), (vec![0], vec![]));
    let face = Sfnt::parse(DAI_BANNA).expect("parses");
    let feat = face.table(tag(b"Feat")).expect("a Feat");
    let features = graphite::Features::parse(feat).expect("Feat 1 reads");
    let only = features.feature(0).expect("one feature");
    assert_eq!((only.id, only.settings), (1, 0));

    assert_eq!(
        values_in(TAGMUKAY, &Ask::default()),
        (vec![0, 0, 0], vec![])
    );
    let ss01 = [(Tag::new(b"ss01"), 1)];
    assert_eq!(
        values_in(TAGMUKAY, &Ask::settings(&ss01)),
        (vec![1, 0, 0], vec![])
    );

    // hehk hedo lamv cv85 punc cv78 hamz hihm wdsp shrt agca, and the
    // language feature.
    let defaults = vec![1, 0, 0, 0, 0, 1, 0, 0, 2, 3, 3, 0];
    assert_eq!(
        values_in(AWAMI, &Ask::default()),
        (defaults.clone(), vec![])
    );
    let mut kashmiri = defaults.clone();
    kashmiri[6] = 1;
    assert_eq!(
        values_in(AWAMI, &Ask::language(b"ks  ")),
        (kashmiri.clone(), vec![])
    );
    assert_eq!(
        values_in(AWAMI, &Ask::language(b"kas ")),
        (kashmiri, vec![])
    );
    let mut gujari = defaults.clone();
    gujari[2] = 1;
    assert_eq!(values_in(AWAMI, &Ask::language(b"gju ")), (gujari, vec![]));
    let mut malay = defaults;
    malay[6] = 1;
    malay[7] = 1;
    assert_eq!(values_in(AWAMI, &Ask::language(b"msa ")), (malay, vec![]));
}

// --- `Silf` and its machines (FT-07d.6) ----------------------------------
//
// `PassSpec` states a pass as the GTF lays one out — its ranges, its states
// and transitions, the rules each accepting state lists, and each rule's sort
// key, pre-context and code — and `silf_table` writes a `Silf` of one
// description around such passes at any version the design reads. The GDL's
// rule examples are hand-compiled into these, state by state, beside the
// rules they compile.

/// A description of the one pass `pass` and nothing else.
fn one_pass(pass: PassSpec) -> DescriptionSpec {
    DescriptionSpec {
        class_map: class_map(&[], &[], true),
        passes: vec![pass],
        order: [0, 1, 1, 255],
        ..DescriptionSpec::default()
    }
}

/// Pass 0 of the description in `silf`.
fn first_pass(silf: &[u8]) -> graphite::Pass<'_> {
    let table = graphite::Silf::parse(silf).expect("the Silf reads");
    let description = table.description(0).expect("its description");
    description
        .pass(0, &Limits::DEFAULT)
        .expect("its first pass")
}

/// The rules and their ends the machine finds at each position of `glyphs`
/// where it finds any.
fn found_at(pass: &graphite::Pass<'_>, glyphs: &[u16]) -> BTreeMap<usize, Vec<(u16, usize)>> {
    let mut out = BTreeMap::new();
    for position in 0..=glyphs.len() {
        let matched = pass.candidates(glyphs, position, &Limits::DEFAULT);
        assert!(matched.refusals.is_empty(), "{:?}", matched.refusals);
        if !matched.candidates.is_empty() {
            out.insert(
                position,
                matched.candidates.iter().map(|c| (c.rule, c.end)).collect(),
            );
        }
    }
    out
}

/// The GDL's rule examples, hand-compiled into machines as the GTF lays
/// them out, each pass's machine finding at each position the rules the GDL
/// says it does, in its order: counted.
#[test]
fn a_pass_finds_the_rule_its_machine_selects() {
    let mut held = 0usize;

    // 4.1.1: `X > Y / A _ A` over `A X A X A X A`. A is glyph 1 and column
    // 0, X glyph 2 and column 1; one pre-context slot, so the machine reads
    // from the slot before the position. States: 0 –A→ 1 –X→ 2 –A→ 3, the
    // last accepting rule 0.
    let rescan = PassSpec {
        ranges: vec![(1, 1, 0), (2, 2, 1)],
        columns: 2,
        rows: 4,
        transitional: 3,
        success: 1,
        rule_lists: vec![vec![0]],
        min_pre: 1,
        max_pre: 1,
        start_states: vec![0],
        rules: vec![(3, 1, vec![], vec![0x31])],
        transitions: vec![vec![1, 0], vec![0, 2], vec![3, 0]],
        ..PassSpec::default()
    };
    let silf = silf_table(4, &[one_pass(rescan)]);
    let pass = first_pass(&silf);
    // "In order for the output we might expect (A Y A Y A Y A)": the rule
    // matches at each X.
    assert_eq!(
        found_at(&pass, &[1, 2, 1, 2, 1, 2, 1]),
        BTreeMap::from([(1, vec![(0, 3)]), (3, vec![(0, 5)]), (5, vec![(0, 7)])])
    );
    held += 1;

    // 4.1.7: rule 0 `A B C > X Y Z / _ _ _` and rule 1 `A > D / _ B`. A, B
    // and C are glyphs 1 to 3, columns 0 to 2. States: 0 –A→ 1 –B→ 2 –C→ 3;
    // 2 accepts rule 1 and goes on, 3 accepts rule 0. "Longer matches have
    // priority over shorter matches."
    let ordering = PassSpec {
        ranges: vec![(1, 1, 0), (2, 2, 1), (3, 3, 2)],
        columns: 3,
        rows: 4,
        transitional: 3,
        success: 2,
        rule_lists: vec![vec![1], vec![0]],
        start_states: vec![0],
        rules: vec![(3, 0, vec![], vec![0x31]), (2, 0, vec![], vec![0x31])],
        transitions: vec![vec![1, 0, 0], vec![0, 2, 0], vec![0, 0, 3]],
        ..PassSpec::default()
    };
    let silf = silf_table(4, &[one_pass(ordering)]);
    let pass = first_pass(&silf);
    assert_eq!(
        found_at(&pass, &[1, 2, 3]),
        BTreeMap::from([(0, vec![(0, 3), (1, 2)])])
    );
    held += 1;

    // 4.1.7.1: `B > Y / W A? _ C`, resolved to rule 0 `B > Y / W A _ C` and
    // rule 1 `B > Y / W _ C`, and rule 2 `C > D / B _ E`. W, A, B, C and E
    // are glyphs 1 to 5, columns 0 to 4. The longest pre-context is two, so
    // rules 1 and 2 are read from one slot further back, the compiler's
    // `ANY` in front of them. States: 0 reads the first slot (W → 1, any
    // other → 2); 1 holds all three rules, 2 rules 1 and 2; 3 is rule 1
    // after its W, 4 rule 0 after W A, 5 rule 2 after its B; 6, 7 and 8 one
    // slot on; 9, 10 and 11 accept rules 1, 0 and 2.
    let optional = PassSpec {
        ranges: vec![(1, 1, 0), (2, 2, 1), (3, 3, 2), (4, 4, 3), (5, 5, 4)],
        columns: 5,
        rows: 12,
        transitional: 9,
        success: 3,
        rule_lists: vec![vec![1], vec![0], vec![2]],
        min_pre: 1,
        max_pre: 2,
        // Two slots before the position, from state 0; one, from the state
        // after the `ANY` the missing slot stands for.
        start_states: vec![0, 2],
        rules: vec![
            (4, 2, vec![], vec![0x31]),
            (3, 1, vec![], vec![0x31]),
            (3, 1, vec![], vec![0x31]),
        ],
        transitions: vec![
            vec![1, 2, 2, 2, 2],
            vec![3, 4, 5, 0, 0],
            vec![3, 0, 5, 0, 0],
            vec![0, 0, 6, 0, 0],
            vec![0, 0, 7, 0, 0],
            vec![0, 0, 0, 8, 0],
            vec![0, 0, 0, 9, 0],
            vec![0, 0, 0, 10, 0],
            vec![0, 0, 0, 0, 11],
        ],
        ..PassSpec::default()
    };
    let silf = silf_table(4, &[one_pass(optional)]);
    let pass = first_pass(&silf);
    // "WABC" becomes "WAYC": rule 0 at the B.
    assert_eq!(
        found_at(&pass, &[1, 2, 3, 4]),
        BTreeMap::from([(2, vec![(0, 4)])])
    );
    held += 1;
    // "WBCE" becomes "WYCE": the shorter rule 1, at the B, is reached first;
    // rule 2 would match at the C only on the input as it stands.
    assert_eq!(
        found_at(&pass, &[1, 3, 4, 5]),
        BTreeMap::from([(1, vec![(1, 3)]), (2, vec![(2, 4)])])
    );
    held += 1;

    // 4.1.7.2: rule 0 `A > B / W _` and rule 1 `A > C / _ X Y` over `WAXY`.
    // W, A, X and Y are glyphs 1 to 4, columns 0 to 3; rule 1 is read from
    // one slot back. States: 0 –W→ 1, other → 2; 1 –A→ 5, accepting rule 0
    // and going on; 2 –A→ 3; 3 and 5 –X→ 4; 4 –Y→ 6, accepting rule 1.
    let context = PassSpec {
        ranges: vec![(1, 1, 0), (2, 2, 1), (3, 3, 2), (4, 4, 3)],
        columns: 4,
        rows: 7,
        transitional: 6,
        success: 2,
        rule_lists: vec![vec![0], vec![1]],
        min_pre: 0,
        max_pre: 1,
        start_states: vec![0, 2],
        rules: vec![(2, 1, vec![], vec![0x31]), (3, 0, vec![], vec![0x31])],
        transitions: vec![
            vec![1, 2, 2, 2],
            vec![0, 5, 0, 0],
            vec![0, 3, 0, 0],
            vec![0, 0, 4, 0],
            vec![0, 0, 0, 6],
            vec![0, 0, 4, 0],
        ],
        ..PassSpec::default()
    };
    let silf = silf_table(4, &[one_pass(context)]);
    let pass = first_pass(&silf);
    // "Neither rule is considered to match when the scan position is at the
    // beginning of the input ... Now the scan position is before the A, and
    // both rules match. But the second rule has precedence."
    assert_eq!(
        found_at(&pass, &[1, 2, 3, 4]),
        BTreeMap::from([(1, vec![(1, 4), (0, 2)])])
    );
    held += 1;

    assert_eq!(held, 5, "the rule-finding examples the design counts");
}

/// The compiler documentation's worked classes — linear class 6 of the
/// upper-case vowels and indexed class 10 of the lower-case ones — read
/// through a whole `Silf` at both offset widths: each lower vowel's index in
/// class 10 selects its upper vowel in class 6.
#[test]
fn a_class_map_answers_both_kinds_of_class() {
    let upper: Vec<u16> = vec![0x53, 0x57, 0x5B, 0x61, 0x67];
    let lower: Vec<(u16, u16)> = vec![(0x21, 0), (0x25, 1), (0x29, 2), (0x2F, 3), (0x35, 4)];
    let mut linear: Vec<Vec<u16>> = (0..10).map(|n| vec![200 + n]).collect();
    linear[6] = upper.clone();
    for (major, wide) in [(2u32, false), (3, false), (4, true), (5, true)] {
        let spec = DescriptionSpec {
            class_map: class_map(&linear, std::slice::from_ref(&lower), wide),
            order: [0, 0, 0, 255],
            ..DescriptionSpec::default()
        };
        let silf = silf_table(major, &[spec]);
        let table = graphite::Silf::parse(&silf).expect("the Silf reads");
        let description = table.description(0).expect("its description");
        let classes = description.classes();
        assert_eq!(classes.len(), 11, "{major}");
        assert_eq!(classes.linear_count(), 10);
        assert_eq!(classes.kind(6), Some(graphite::ClassKind::Linear));
        assert_eq!(classes.kind(10), Some(graphite::ClassKind::Lookup));
        assert_eq!(classes.kind(11), None);
        assert_eq!(classes.class_len(6), Some(5));
        assert_eq!(classes.class_len(10), Some(5));
        // `PutSubs 0 10 6`: "a" is index 0 of class 10, which is "A" in
        // class 6, and so on through the vowels.
        for (n, (glyph, _)) in lower.iter().enumerate() {
            let index = classes.index(10, *glyph).expect("a lower vowel");
            assert_eq!(usize::from(index), n);
            assert_eq!(classes.glyph(6, usize::from(index)), Some(upper[n]));
            assert_eq!(classes.glyph(10, n), Some(*glyph));
        }
        // A linear class gives its glyphs' indices by reading them in order.
        assert_eq!(classes.index(6, 0x5B), Some(2));
        // Past a class, past the map, and a glyph in neither.
        assert_eq!(classes.glyph(6, 5), None);
        assert_eq!(classes.glyph(11, 0), None);
        assert_eq!(classes.index(10, 0x22), None);
        assert_eq!(classes.index(6, 0x22), None);
        assert_eq!(classes.index(12, 0x21), None);
    }
}

/// The ranges, the start states and the rule order as the GTF has them,
/// beyond the GDL's examples: a glyph in no range jams; fewer slots before
/// the position than any rule's pre-context matches nothing; ranges out of
/// order are read in order, the first winning.
#[test]
fn a_machine_reads_its_ranges_and_starts_as_the_gtf_says() {
    // One rule, `A B` (glyphs 1 and 2), with glyphs 1 and 3 in column 0 —
    // its ranges out of order, so read in order — and 2 in column 1.
    let spec = PassSpec {
        ranges: vec![(3, 3, 0), (2, 2, 1), (1, 1, 0)],
        columns: 2,
        rows: 3,
        transitional: 2,
        success: 1,
        rule_lists: vec![vec![0]],
        start_states: vec![0],
        rules: vec![(2, 0, vec![], vec![0x31])],
        transitions: vec![vec![1, 0], vec![0, 2]],
        ..PassSpec::default()
    };
    let silf = silf_table(4, &[one_pass(spec)]);
    let pass = first_pass(&silf);
    assert_eq!(pass.column(1), Some(0));
    assert_eq!(pass.column(3), Some(0));
    assert_eq!(pass.column(2), Some(1));
    assert_eq!(pass.column(4), None);
    assert_eq!(
        found_at(&pass, &[1, 2]),
        BTreeMap::from([(0, vec![(0, 2)])])
    );
    assert_eq!(
        found_at(&pass, &[3, 2]),
        BTreeMap::from([(0, vec![(0, 2)])])
    );
    // A glyph in no range jams the machine.
    assert_eq!(found_at(&pass, &[4, 2]), BTreeMap::new());
    assert_eq!(found_at(&pass, &[1, 4]), BTreeMap::new());

    // A pass of no machine finds nothing anywhere.
    let none = PassSpec {
        flags: 0x05,
        start_states: vec![0],
        ..PassSpec::default()
    };
    let silf = silf_table(5, &[one_pass(none)]);
    let pass = first_pass(&silf);
    assert!(!pass.has_machine());
    assert_eq!(pass.collision_runs(), 5);
    assert_eq!(found_at(&pass, &[1, 2, 3]), BTreeMap::new());

    // Where the shortest pre-context is two, the first two positions match
    // nothing; the start states are the GTF's, indexed by the slots missing.
    let late = PassSpec {
        ranges: vec![(1, 1, 0)],
        columns: 1,
        rows: 4,
        transitional: 3,
        success: 1,
        rule_lists: vec![vec![0]],
        min_pre: 2,
        max_pre: 2,
        start_states: vec![0],
        rules: vec![(3, 2, vec![], vec![0x31])],
        transitions: vec![vec![1], vec![2], vec![3]],
        ..PassSpec::default()
    };
    let silf = silf_table(4, &[one_pass(late)]);
    let pass = first_pass(&silf);
    assert_eq!(pass.start(0), None);
    assert_eq!(pass.start(1), None);
    assert_eq!(pass.start(2), Some((0, 0)));
    assert_eq!(pass.start(5), Some((3, 0)));
    assert_eq!(
        found_at(&pass, &[1, 1, 1, 1]),
        BTreeMap::from([(2, vec![(0, 3)]), (3, vec![(0, 4)])])
    );
}

/// A transition to a state past the table, or from a row the table does not
/// hold, ends the walk and is named, the rules found before it standing; so
/// is a rule past the rule count, a walk past the context ceiling, and a
/// position past the candidate ceiling; and a pass whose counts the GTF's
/// order cannot hold, or past the pass ceiling, does not run.
#[test]
fn a_transition_past_its_table_is_refused_and_named() {
    // `A B C`: state 2 accepts rule 1 and goes on; the transition from 2
    // names state 9, past the table's four.
    let mut spec = PassSpec {
        ranges: vec![(1, 1, 0), (2, 2, 1), (3, 3, 2)],
        columns: 3,
        rows: 4,
        transitional: 3,
        success: 2,
        rule_lists: vec![vec![1], vec![0]],
        start_states: vec![0],
        rules: vec![(3, 0, vec![], vec![0x31]), (2, 0, vec![], vec![0x31])],
        transitions: vec![vec![1, 0, 0], vec![0, 2, 0], vec![0, 0, 9]],
        ..PassSpec::default()
    };
    let silf = silf_table(4, &[one_pass(spec.clone())]);
    let pass = first_pass(&silf);
    let matched = pass.candidates(&[1, 2, 3], 0, &Limits::DEFAULT);
    assert_eq!(
        matched.refusals,
        vec![Refusal::TransitionPastTable { pass: 0, state: 2 }]
    );
    assert_eq!(
        matched
            .candidates
            .iter()
            .map(|c| (c.rule, c.end))
            .collect::<Vec<_>>(),
        vec![(1, 2)],
        "the rule found before the transition stands"
    );

    // A start state past the table.
    let mut start = spec.clone();
    start.transitions[2][2] = 3;
    start.start_states = vec![7];
    let silf = silf_table(4, &[one_pass(start)]);
    let pass = first_pass(&silf);
    let matched = pass.candidates(&[1, 2, 3], 0, &Limits::DEFAULT);
    assert_eq!(
        matched.refusals,
        vec![Refusal::TransitionPastTable { pass: 0, state: 7 }]
    );
    assert!(matched.candidates.is_empty());

    // A rule map naming a rule past the count: named, and the rest stand.
    spec.transitions[2][2] = 3;
    spec.rule_lists = vec![vec![1, 5], vec![0]];
    let silf = silf_table(4, &[one_pass(spec.clone())]);
    let pass = first_pass(&silf);
    let matched = pass.candidates(&[1, 2, 3], 0, &Limits::DEFAULT);
    assert_eq!(
        matched.refusals,
        vec![Refusal::RuleOutOfRange { pass: 0, rule: 5 }]
    );
    assert_eq!(
        matched
            .candidates
            .iter()
            .map(|c| c.rule)
            .collect::<Vec<_>>(),
        vec![0, 1]
    );

    // Past the context ceiling: two slots read, the third refused.
    spec.rule_lists = vec![vec![1], vec![0]];
    let silf = silf_table(4, &[one_pass(spec.clone())]);
    let pass = first_pass(&silf);
    let short = Limits {
        max_context_length: 2,
        ..Limits::DEFAULT
    };
    let matched = pass.candidates(&[1, 2, 3], 0, &short);
    assert_eq!(
        matched.refusals,
        vec![Refusal::RuleContextTooLong { pass: 0 }]
    );
    assert_eq!(
        matched
            .candidates
            .iter()
            .map(|c| c.rule)
            .collect::<Vec<_>>(),
        vec![1]
    );

    // Past the candidate ceiling: the first gathered stands.
    let few = Limits {
        max_rule_candidates: 1,
        ..Limits::DEFAULT
    };
    let matched = pass.candidates(&[1, 2, 3], 0, &few);
    assert_eq!(
        matched.refusals,
        vec![Refusal::TooManyCandidates { pass: 0 }]
    );
    assert_eq!(
        matched
            .candidates
            .iter()
            .map(|c| c.rule)
            .collect::<Vec<_>>(),
        vec![1]
    );

    // A truncated transition table: the row the walk needs is not there.
    let mut silf = silf_table(4, &[one_pass(spec.clone())]);
    let cut = silf.len() - 3;
    silf.truncate(cut);
    let table = graphite::Silf::parse(&silf).expect("the header still reads");
    let description = table.description(0).expect("its description");
    assert_eq!(
        description.pass(0, &Limits::DEFAULT).map(|_| ()),
        Err(Refusal::PassMalformed { pass: 0 })
    );

    // Counts the GTF's order cannot hold: more success states than states,
    // and a state that does not accept with no transitions.
    for (rows, transitional, success) in [(4u16, 3u16, 5u16), (4, 1, 2), (2, 3, 1)] {
        let mut bad = spec.clone();
        bad.rows = rows;
        bad.transitional = transitional;
        bad.success = success;
        bad.transitions.truncate(usize::from(transitional));
        bad.rule_lists.resize(usize::from(success), Vec::new());
        let silf = silf_table(4, &[one_pass(bad)]);
        let table = graphite::Silf::parse(&silf).expect("reads");
        let description = table.description(0).expect("its description");
        assert_eq!(
            description.pass(0, &Limits::DEFAULT).map(|_| ()),
            Err(Refusal::PassMalformed { pass: 0 }),
            "{rows} {transitional} {success}"
        );
    }

    // A range naming a column the transitions do not have.
    let mut wide_range = spec.clone();
    wide_range.ranges.push((4, 4, 3));
    let silf = silf_table(4, &[one_pass(wide_range)]);
    let table = graphite::Silf::parse(&silf).expect("reads");
    let description = table.description(0).expect("its description");
    assert_eq!(
        description.pass(0, &Limits::DEFAULT).map(|_| ()),
        Err(Refusal::PassMalformed { pass: 0 })
    );

    // Passes past the ceiling, and past the count.
    let two = DescriptionSpec {
        class_map: class_map(&[], &[], true),
        passes: vec![spec.clone(), spec],
        order: [0, 2, 2, 255],
        ..DescriptionSpec::default()
    };
    let silf = silf_table(4, &[two]);
    let table = graphite::Silf::parse(&silf).expect("reads");
    let description = table.description(0).expect("its description");
    let one = Limits {
        max_passes: 1,
        ..Limits::DEFAULT
    };
    assert!(description.pass(0, &one).is_ok());
    assert_eq!(
        description.pass(1, &one).map(|_| ()),
        Err(Refusal::TooManyPasses { passes: 2 })
    );
    assert!(description.pass(1, &Limits::DEFAULT).is_ok());
    assert_eq!(
        description.pass(2, &Limits::DEFAULT).map(|_| ()),
        Err(Refusal::PassMalformed { pass: 2 })
    );
}

/// A `Silf` reads at every version the design covers — each version's
/// fields where the notes put them, a version-5 table plain and compressed
/// — and is refused at one it does not.
#[test]
fn a_silf_reads_at_every_version_it_covers() {
    let pass = PassSpec {
        flags: 0x20,
        max_rule_loop: 5,
        max_rule_context: 2,
        max_backup: 1,
        ranges: vec![(1, 1, 0)],
        columns: 1,
        rows: 2,
        transitional: 1,
        success: 1,
        rule_lists: vec![vec![0]],
        start_states: vec![0],
        rules: vec![(1, 0, vec![0x32], vec![0x1B, 0x31])],
        transitions: vec![vec![1]],
        pass_constraint: vec![0x01, 0x01, 0x30],
        collision_threshold: 7,
        ..PassSpec::default()
    };
    let spec = DescriptionSpec {
        script_tags: vec![*b"latn", *b"grek"],
        pseudos: vec![(0x2E, 300), (0x301, 301), (0x1F600, 302)],
        class_map: class_map(&[vec![9, 8]], &[], false),
        passes: vec![pass],
        order: [0, 1, 1, 255],
        ..DescriptionSpec::default()
    };
    for major in 1..=5u32 {
        let mut spec = spec.clone();
        spec.class_map = class_map(&[vec![9, 8]], &[], major >= 4);
        let silf = silf_table(major, &[spec]);
        let table = graphite::Silf::parse(&silf).expect("the Silf reads");
        assert_eq!(table.version(), major << 16);
        assert_eq!(table.compiler_version().is_some(), major >= 3);
        assert_eq!(table.len(), 1);
        let description = table.description(0).expect("its description");
        assert_eq!(description.rule_version.is_some(), major >= 3, "{major}");
        assert_eq!(description.max_glyph, 500);
        assert_eq!(description.passes, 1);
        assert_eq!(
            (
                description.substitution,
                description.positioning,
                description.justification,
                description.bidi
            ),
            (0, 1, 1, 255)
        );
        assert_eq!(
            (
                description.attr_pseudo,
                description.attr_break_weight,
                description.attr_directionality
            ),
            (0, 1, 2)
        );
        if major >= 2 {
            assert_eq!(
                (description.attr_mirroring, description.attr_skip_passes),
                (3, 4)
            );
        } else {
            assert_eq!(
                (description.attr_mirroring, description.attr_skip_passes),
                (0, 0)
            );
        }
        assert_eq!(description.direction, 1);
        assert_eq!(
            description.script_tags,
            vec![Tag::new(b"latn"), Tag::new(b"grek")]
        );
        assert_eq!(description.line_break_glyph, 499);
        assert_eq!(description.pseudo_count(), 3);
        assert_eq!(description.pseudo(0x301), Some(301));
        assert_eq!(description.pseudo(0x1F600), Some(302));
        assert_eq!(description.pseudo(0x41), None);
        assert_eq!(description.classes().glyph(0, 1), Some(8));
        let first = description.pass(0, &Limits::DEFAULT).expect("its pass");
        assert!(first.is_reversed());
        assert_eq!(
            (
                first.max_rule_loop,
                first.max_rule_context,
                first.max_backup
            ),
            (5, 2, 1)
        );
        assert_eq!(first.constraint(0), Some(&[0x32][..]));
        assert_eq!(first.action(0), Some(&[0x1B, 0x31][..]));
        assert_eq!(first.constraint(1), None);
        if major >= 2 {
            assert_eq!(first.pass_constraint(), Some(&[0x01, 0x01, 0x30][..]));
            assert_eq!(first.collision_threshold, 7);
        } else {
            assert_eq!(first.pass_constraint(), None);
            assert_eq!(first.collision_threshold, 0);
        }
        let matched = first.candidates(&[1], 0, &Limits::DEFAULT);
        assert_eq!(matched.candidates.len(), 1, "{major}");

        if major == 5 {
            // Compressed, decoded, and read the same.
            let stored = lz4_literals(&silf);
            let decoded = graphite::decompress(graphite::SILF, &stored, &Limits::DEFAULT)
                .expect("it decodes");
            assert_eq!(&*decoded, &silf[..]);
            // Still compressed when it reaches the reader: refused.
            assert_eq!(
                graphite::Silf::parse(&stored).map(|_| ()),
                Err(Refusal::UnknownCompression {
                    table: graphite::SILF,
                    scheme: 1
                })
            );
        }
    }
    for version in [0u32, 6, 0x0100] {
        let silf = silf_table(version, &[]);
        assert_eq!(
            graphite::Silf::parse(&silf).map(|_| ()),
            Err(Refusal::UnknownVersion {
                table: graphite::SILF,
                version: version << 16
            })
        );
    }
    // A run takes the first description whose script tags hold its script,
    // and the first where none does.
    let mut arabic = spec.clone();
    arabic.script_tags = vec![*b"arab"];
    arabic.class_map = class_map(&[vec![1]], &[], true);
    let mut latin = spec;
    latin.class_map = class_map(&[vec![2]], &[], true);
    let silf = silf_table(4, &[arabic, latin]);
    let table = graphite::Silf::parse(&silf).expect("reads");
    let glyph_of = |script: &[u8; 4]| {
        table
            .description_for(Tag::new(script))
            .expect("a description")
            .expect("readable")
            .classes()
            .glyph(0, 0)
    };
    assert_eq!(glyph_of(b"latn"), Some(2));
    assert_eq!(glyph_of(b"arab"), Some(1));
    assert_eq!(glyph_of(b"cyrl"), Some(1));
}

/// A rule with no constraint stores the offset 0, as the compiled faces
/// store it, and a constrained rule before it keeps its code: the code runs
/// to the next rule's offset that is not 0. An end before its start is
/// malformed and answers nothing.
#[test]
fn a_rule_stored_zero_has_no_constraint_and_ends_none_before_it() {
    let pass = PassSpec {
        ranges: vec![(1, 1, 0)],
        columns: 1,
        rows: 2,
        transitional: 1,
        success: 1,
        rule_lists: vec![vec![0, 1, 2]],
        start_states: vec![0],
        rules: vec![
            (3, 0, vec![0x01, 0x30], vec![0x1B, 0x31]),
            (2, 0, vec![], vec![0x1B, 0x31]),
            (1, 0, vec![0x32], vec![0x1B, 0x31]),
        ],
        transitions: vec![vec![1]],
        ..PassSpec::default()
    };
    let spec = DescriptionSpec {
        class_map: class_map(&[vec![1]], &[], true),
        passes: vec![pass],
        order: [0, 1, 1, 255],
        ..DescriptionSpec::default()
    };
    let mut silf = silf_table(5, &[spec]);
    let read = |silf: &[u8]| -> Vec<Option<Vec<u8>>> {
        let table = graphite::Silf::parse(silf).expect("the Silf reads");
        let description = table.description(0).expect("its description");
        let pass = description.pass(0, &Limits::DEFAULT).expect("its pass");
        (0..4)
            .map(|rule| pass.constraint(rule).map(<[u8]>::to_vec))
            .collect()
    };
    assert_eq!(
        read(&silf),
        vec![
            Some(vec![0x01, 0x30]),
            Some(Vec::new()),
            Some(vec![0x32]),
            None
        ],
        "the first rule's code ends at the third's offset, past the 0 between"
    );

    // The offsets as written, `[1, 0, 3, 4]` after the pad byte, and the
    // actions' after them; the first rule's moved past the third's.
    let written = u16s(&[1, 0, 3, 4, 0, 2, 4, 6]);
    let at = silf
        .windows(written.len())
        .position(|window| window == written.as_slice())
        .expect("the offsets are where the builder put them");
    silf[at..at + 2].copy_from_slice(&5u16.to_be_bytes());
    assert_eq!(
        read(&silf),
        vec![None, Some(Vec::new()), Some(vec![0x32]), None],
        "an end before its start"
    );
}

/// The vendored faces' `Silf`s read as their authors compiled them, and the
/// machine finds in them the rules their text calls for: Dai Banna SIL's
/// composition of `e` and U+0301, through its pseudo-glyph map, to the rule
/// whose action puts the glyph its `cmap` gives `é`.
#[test]
fn the_vendored_faces_silf_reads() {
    let limits = Limits::DEFAULT;

    let face = Sfnt::parse(DAI_BANNA).expect("Dai Banna SIL parses");
    let tables = Tables::parse(&face, &limits).expect("a description");
    let silf = graphite::Silf::parse(tables.silf()).expect("its Silf reads");
    assert_eq!(silf.version(), 0x0004_0000);
    assert_eq!(silf.compiler_version(), Some(0x0004_0002));
    assert_eq!(silf.len(), 1);
    let description = silf.description(0).expect("its description");
    assert_eq!(description.rule_version, Some(0x0004_0000));
    assert_eq!(
        (
            description.passes,
            description.substitution,
            description.positioning,
            description.justification,
            description.bidi
        ),
        (2, 1, 2, 2, 255)
    );
    assert_eq!(
        (description.attr_break_weight, description.line_break_glyph),
        (2, 411)
    );
    assert_eq!(description.pseudo_count(), 8);
    let acute = description.pseudo(0x301).expect("U+0301 is a pseudo-glyph");
    assert_eq!(acute, 413);
    assert_eq!(
        face.glyph_for_char('\u{301}').filter(|&glyph| glyph != 0),
        None,
        "U+0301 is not in its cmap: it answers glyph 0, .notdef"
    );
    let classes = description.classes();
    assert_eq!((classes.len(), classes.linear_count()), (116, 116));

    // The line-break pass: a consonant after a prevowel is given a break
    // weight, slot attribute 14, by `PutCopy 0; PushByte -30; AttrSet 14;
    // Next; RetZero`.
    let breaks = description.pass(0, &limits).expect("pass 0");
    let prevowel = face.glyph_for_char('\u{19B6}').expect("U+19B6");
    let consonant = face.glyph_for_char('\u{1982}').expect("U+1982");
    let glyphs = [prevowel, consonant];
    assert!(breaks.candidates(&glyphs, 0, &limits).candidates.is_empty());
    let found = breaks.candidates(&glyphs, 1, &limits);
    assert_eq!(
        found
            .candidates
            .iter()
            .map(|c| (c.rule, c.end))
            .collect::<Vec<_>>(),
        vec![(0, 2)]
    );
    assert_eq!(
        breaks.action(0),
        Some(&[0x1E, 0x00, 0x01, 0xE2, 0x23, 0x0E, 0x19, 0x31][..])
    );

    // The substitution pass: `e` and the acute's pseudo-glyph are a rule
    // whose action opens with `PutGlyph` of a class holding `é`.
    let compose = description.pass(1, &limits).expect("pass 1");
    let e = face.glyph_for_char('e').expect("e");
    let found = compose.candidates(&[e, acute], 0, &limits);
    assert!(found.refusals.is_empty());
    assert_eq!(found.candidates.len(), 1);
    let rule = found.candidates[0].rule;
    assert_eq!(found.candidates[0].end, 2);
    let action = compose.action(rule).expect("its action");
    assert_eq!(action[0], 0x3B, "PutGlyph with a 16-bit class");
    let class = usize::from(u16::from_be_bytes([action[1], action[2]]));
    assert_eq!(classes.glyph(class, 0), face.glyph_for_char('\u{E9}'));

    // Tagmukay's `Silf` 2: no compiler version, `USHORT` class offsets, and
    // the two rules of its second pass that test its first two features —
    // `PushFeat` of features 0 and 1, its `ss01` and `ss02`.
    let face = Sfnt::parse(TAGMUKAY).expect("Tagmukay parses");
    let tables = Tables::parse(&face, &limits).expect("a description");
    let silf = graphite::Silf::parse(tables.silf()).expect("its Silf reads");
    assert_eq!(
        (silf.version(), silf.compiler_version()),
        (0x0002_0000, None)
    );
    let description = silf.description(0).expect("its description");
    assert_eq!(description.rule_version, None);
    assert_eq!(
        (
            description.passes,
            description.substitution,
            description.positioning
        ),
        (2, 0, 2)
    );
    assert_eq!(
        (
            description.attr_mirroring,
            description.ligature_components,
            description.max_components
        ),
        (4, 6, 5)
    );
    let classes = description.classes();
    assert_eq!((classes.len(), classes.linear_count()), (22, 17));
    let second = description.pass(1, &limits).expect("pass 1");
    assert_eq!(second.constraint(2), Some(&[0x2B, 0x00, 0x00, 0x30][..]));
    assert_eq!(second.constraint(3), Some(&[0x2B, 0x01, 0x00, 0x30][..]));

    // Awami Nastaliq's compressed `Silf` 5.1, decoded: twenty-one passes,
    // each readable, a reversed one, collision passes with and without a
    // machine, pass constraints; and a `maxGlyphID` below both its own
    // pseudo-glyph and the glyphs its `Gloc` indexes.
    let face = Sfnt::parse(AWAMI).expect("Awami Nastaliq parses");
    let tables = Tables::parse(&face, &limits).expect("a description");
    assert!(tables.refusals().is_empty());
    let silf = graphite::Silf::parse(tables.silf()).expect("its Silf reads");
    assert_eq!(silf.version(), 0x0005_0001);
    assert_eq!(silf.compiler_version(), Some(0x0005_0000));
    let description = silf.description(0).expect("its description");
    assert_eq!(
        (
            description.passes,
            description.substitution,
            description.positioning,
            description.bidi
        ),
        (21, 0, 7, 255)
    );
    assert_eq!(
        (
            description.direction,
            description.attr_collisions,
            description.user_attributes
        ),
        (2, 4, 6)
    );
    let lrm = description
        .pseudo(0x200E)
        .expect("U+200E is a pseudo-glyph");
    assert_eq!(lrm, 1_673);
    assert_eq!(description.max_glyph, 1_671);
    let attributes = tables.attributes(&limits).expect("both").expect("readable");
    assert!(usize::from(description.max_glyph) < attributes.glyph_count());
    assert!(lrm > description.max_glyph);
    for number in 0..usize::from(description.passes) {
        description
            .pass(number, &limits)
            .unwrap_or_else(|refusal| panic!("pass {number}: {refusal:?}"));
    }
    assert!(description.pass(6, &limits).expect("pass 6").is_reversed());
    let fix = description.pass(10, &limits).expect("pass 10");
    assert!(!fix.has_machine());
    assert_eq!(fix.collision_runs(), 5);
    let kern = description.pass(18, &limits).expect("pass 18");
    assert_eq!((kern.collision_runs(), kern.kerning()), (4, 1));
    assert_eq!(
        description
            .pass(9, &limits)
            .expect("pass 9")
            .pass_constraint(),
        Some(&[0x2B, 0x0A, 0x00, 0x01, 0x00, 0x16, 0x30][..])
    );
    assert_eq!(description.pass(3, &limits).expect("pass 3").max_backup, 50);
}

// --- the stack machine (FT-07d.7) ----------------------------------------
//
// `Stream` is a slot stream as a test states it — each slot's glyph and
// attributes, the features, what is attached to what, and each glyph's
// attributes and box top — so that a program's every read is answered from
// what the test wrote. Each program is the bytes the GTF appendix's table
// lays an instruction out as, and its answer is the one the table's text
// gives.

use std::cell::Cell;

use tinker_pdf_shape::graphite::machine::{self, Block, Bounds, Budget, Fault, Frame, Metric, Op};
use tinker_pdf_shape::graphite::{JustifyMode, ProcessState, Reads, Site, SlotAttribute};

/// A slot stream as a test states it.
#[derive(Debug, Default)]
struct Stream {
    /// Each slot's glyph.
    glyphs: Vec<u16>,
    /// `(slot, attribute, index)` to value; anything absent is 0.
    slot_attributes: BTreeMap<(usize, SlotAttribute, u8), i32>,
    /// `(glyph, attribute)` to value; anything absent is 0.
    glyph_attributes: BTreeMap<(u16, u16), i32>,
    /// Each glyph's box top; a level past 0 adds a thousand a level, so a
    /// test sees the level arrive.
    tops: BTreeMap<u16, i32>,
    /// Each feature's value, every slot alike.
    features: Vec<i32>,
    /// Which slot each attached slot is attached to.
    attached: BTreeMap<usize, usize>,
    /// Glyphs whose attributes the face cannot read.
    unreadable: Vec<u16>,
    /// What the passes are being run for.
    mode: JustifyMode,
    /// How many reads the code made.
    reads: Cell<usize>,
}

impl Stream {
    fn read(&self) {
        self.reads.set(self.reads.get() + 1);
    }
}

impl Reads for Stream {
    fn slot_count(&self) -> usize {
        self.glyphs.len()
    }

    fn slot_attribute(
        &self,
        slot: usize,
        attribute: SlotAttribute,
        index: u8,
    ) -> Result<i32, Refusal> {
        self.read();
        Ok(self
            .slot_attributes
            .get(&(slot, attribute, index))
            .copied()
            .unwrap_or(0))
    }

    fn glyph_attribute(&self, slot: usize, attribute: u16) -> Result<i32, Refusal> {
        self.read();
        let glyph = self.glyphs[slot];
        if self.unreadable.contains(&glyph) {
            return Err(Refusal::GlyphUnreadable { glyph });
        }
        Ok(self
            .glyph_attributes
            .get(&(glyph, attribute))
            .copied()
            .unwrap_or(0))
    }

    fn metric(&self, slot: usize, metric: Metric, level: u8) -> Result<i32, Refusal> {
        self.read();
        let Metric::BoundingBoxTop = metric;
        let top = self.tops.get(&self.glyphs[slot]).copied().unwrap_or(0);
        Ok(top + i32::from(level) * 1000)
    }

    fn feature(&self, _slot: usize, feature: u8) -> i32 {
        self.read();
        self.features
            .get(usize::from(feature))
            .copied()
            .unwrap_or(0)
    }

    fn attached_to(&self, slot: usize) -> Option<usize> {
        self.attached.get(&slot).copied()
    }

    fn process_state(&self, state: ProcessState) -> i32 {
        self.read();
        let ProcessState::JustifyMode = state;
        self.mode.number()
    }
}

/// The bounds the machine's tests check against: four classes, two
/// features and three user attributes.
const BOUNDS: Bounds = Bounds {
    classes: 4,
    features: 2,
    user_attributes: 3,
    positioning: false,
};

/// A rule's constraint, in pass 3.
const CONSTRAINT: Site = Site {
    pass: 3,
    block: Block::Constraint(7),
};

/// A rule's action, in pass 3.
const ACTION: Site = Site {
    pass: 3,
    block: Block::Action(7),
};

/// `code` checked as the block at `site`, under the default ceilings.
fn checked(code: &[u8], site: Site) -> Result<machine::Program, Refusal> {
    machine::check(code, site, &BOUNDS, &Limits::DEFAULT)
}

/// The stream the machine's tests read: glyphs 10, 11 and 12; slot 1, the
/// one under test, attached to slot 0; the attributes, tops and features
/// the cases read; and its line being justified.
fn reading_stream() -> Stream {
    Stream {
        glyphs: vec![10, 11, 12],
        slot_attributes: BTreeMap::from([
            ((0, SlotAttribute::ShiftX, 0), -40),
            ((2, SlotAttribute::ShiftX, 0), 250),
            ((1, SlotAttribute::User, 2), 6),
        ]),
        glyph_attributes: BTreeMap::from([((10, 5), 33), ((11, 5), 77), ((12, 300), -9)]),
        tops: BTreeMap::from([(10, 600), (11, 700)]),
        features: vec![0, 2],
        attached: BTreeMap::from([(1, 0)]),
        mode: JustifyMode::Justify,
        ..Stream::default()
    }
}

/// The answer `code`, checked as a constraint, gives with slot 1 under
/// test at scan position 0 of [`reading_stream`].
fn answered(code: &[u8]) -> Result<i32, Refusal> {
    let program = checked(code, CONSTRAINT)?;
    let mut budget = Budget::new(&Limits::DEFAULT);
    machine::answer(
        &program,
        &reading_stream(),
        Frame {
            position: 0,
            under_test: Some(1),
        },
        &mut budget,
    )
}

/// The refusal `code` meets at `site`, as `(fault, at)`.
fn refused(code: &[u8], site: Site, limits: &Limits) -> (Fault, u16) {
    match machine::check(code, site, &BOUNDS, limits) {
        Err(Refusal::CodeRefused {
            pass,
            block,
            at,
            fault,
        }) => {
            assert_eq!((pass, block), (site.pass, site.block), "{code:02X?}");
            (fault, at)
        }
        other => panic!("{code:02X?} was not refused: {other:?}"),
    }
}

/// A program per computing instruction, its answer the one the GTF
/// appendix's table states; then the constraint examples the design lists,
/// transcribed and counted.
#[test]
fn each_computing_instruction_does_what_the_specification_states() {
    let cases: &[(&str, &[u8], i32)] = &[
        ("Nop", &[0x00, 0x01, 5, 0x30], 5),
        ("PushByte, signed", &[0x01, 0xFD, 0x30], -3),
        ("PushByteU, unsigned", &[0x02, 0xFD, 0x30], 253),
        ("PushShort, signed", &[0x03, 0xFF, 0xFE, 0x30], -2),
        ("PushShortU, unsigned", &[0x04, 0xFF, 0xFE, 0x30], 65_534),
        (
            "PushLong",
            &[0x05, 0x01, 0x02, 0x03, 0x04, 0x30],
            0x0102_0304,
        ),
        ("PushLong, signed", &[0x05, 0x80, 0, 0, 0, 0x30], i32::MIN),
        ("Add", &[0x01, 7, 0x01, 5, 0x06, 0x30], 12),
        (
            "Add wraps",
            &[0x05, 0x7F, 0xFF, 0xFF, 0xFF, 0x01, 1, 0x06, 0x30],
            i32::MIN,
        ),
        (
            "Sub: the top from the next",
            &[0x01, 7, 0x01, 5, 0x07, 0x30],
            2,
        ),
        ("Mul", &[0x01, 7, 0x01, 0xFB, 0x08, 0x30], -35),
        (
            "Div: the next by the top",
            &[0x01, 7, 0x01, 2, 0x09, 0x30],
            3,
        ),
        (
            "Div truncates toward zero",
            &[0x01, 0xF9, 0x01, 2, 0x09, 0x30],
            -3,
        ),
        ("Min", &[0x01, 7, 0x01, 0xFB, 0x0A, 0x30], -5),
        ("Max", &[0x01, 7, 0x01, 0xFB, 0x0B, 0x30], 7),
        ("Neg", &[0x01, 7, 0x0C, 0x30], -7),
        ("Neg wraps", &[0x05, 0x80, 0, 0, 0, 0x0C, 0x30], i32::MIN),
        ("Trunc8", &[0x04, 0x12, 0x34, 0x0D, 0x30], 0x34),
        ("Trunc8 of −1", &[0x01, 0xFF, 0x0D, 0x30], 0xFF),
        ("Trunc16", &[0x05, 0, 1, 0x23, 0x45, 0x0E, 0x30], 0x2345),
        ("Trunc16 of −1", &[0x01, 0xFF, 0x0E, 0x30], 0xFFFF),
        ("Cond, true", &[0x01, 10, 0x01, 20, 0x01, 1, 0x0F, 0x30], 20),
        (
            "Cond, false",
            &[0x01, 10, 0x01, 20, 0x01, 0, 0x0F, 0x30],
            10,
        ),
        ("And", &[0x01, 2, 0x01, 3, 0x10, 0x30], 1),
        ("And, one false", &[0x01, 2, 0x01, 0, 0x10, 0x30], 0),
        ("Or", &[0x01, 0, 0x01, 5, 0x11, 0x30], 1),
        ("Or, both false", &[0x01, 0, 0x01, 0, 0x11, 0x30], 0),
        ("Not", &[0x01, 0, 0x12, 0x30], 1),
        ("Not of a true", &[0x01, 7, 0x12, 0x30], 0),
        ("Equal", &[0x01, 4, 0x01, 4, 0x13, 0x30], 1),
        ("NotEqu", &[0x01, 4, 0x01, 4, 0x14, 0x30], 0),
        (
            "Less: the next than the top",
            &[0x01, 3, 0x01, 4, 0x15, 0x30],
            1,
        ),
        ("Less, the other way", &[0x01, 4, 0x01, 3, 0x15, 0x30], 0),
        ("Gtr", &[0x01, 4, 0x01, 3, 0x16, 0x30], 1),
        ("LessEq", &[0x01, 4, 0x01, 4, 0x17, 0x30], 1),
        ("GtrEq", &[0x01, 3, 0x01, 4, 0x18, 0x30], 0),
        ("BitAnd", &[0x01, 0b1100, 0x01, 0b1010, 0x3E, 0x30], 0b1000),
        ("BitOr", &[0x01, 0b1100, 0x01, 0b1010, 0x3F, 0x30], 0b1110),
        ("BitNot", &[0x01, 0, 0x40, 0x30], -1),
        (
            "SetBits: mask cleared, value set",
            &[0x01, 0b0110, 0x41, 0, 0b0010, 0, 0b1001, 0x30],
            0b1101,
        ),
        (
            "SetBits' operands are signed",
            &[0x01, 0, 0x41, 0, 0, 0x80, 0, 0x30],
            -32_768,
        ),
        ("PushVersion", &[0x37, 0x30], 0x0005_0000),
        ("PushProcState, JustifyMode", &[0x36, 1, 0x30], 2),
        ("RetZero", &[0x01, 5, 0x31], 0),
        ("RetTrue", &[0x01, 0, 0x32], 1),
        ("PopRet ends the code", &[0x01, 4, 0x30, 0x01, 8], 4),
        ("the code's end answers the top", &[0x01, 9], 9),
        ("an empty constraint answers its true", &[], 1),
        ("PushSlotAttr, a slot after", &[0x28, 20, 1, 0x30], 250),
        ("PushSlotAttr, a slot before", &[0x28, 20, 0xFF, 0x30], -40),
        ("PushISlotAttr", &[0x2E, 55, 0, 2, 0x30], 6),
        ("PushGlyphAttr", &[0x29, 5, 0, 0x30], 77),
        ("PushGlyphAttr, 16-bit", &[0x3C, 0x01, 0x2C, 1, 0x30], -9),
        ("PushGlyphAttr, none stored", &[0x29, 6, 0, 0x30], 0),
        ("PushGlyphMetric", &[0x2A, 2, 0, 0, 0x30], 700),
        ("PushGlyphMetric, a level", &[0x2A, 2, 0, 2, 0x30], 2_700),
        ("PushFeat", &[0x2B, 1, 0, 0x30], 2),
        ("PushAttToGlyphAttr", &[0x2C, 5, 0, 0x30], 33),
        ("PushAttToGlyphAttr, 16-bit", &[0x3D, 0, 5, 0, 0x30], 33),
        ("PushAttToGlyphAttr, unattached", &[0x2C, 5, 1, 0x30], 0),
        ("PushAttToGlyphMetric", &[0x2D, 2, 0, 0, 0x30], 600),
        (
            "ContextItem at the slot under test runs",
            &[0x22, 1, 2, 0x01, 0, 0x30],
            0,
        ),
        (
            "ContextItem at another is skipped, a true in its place",
            &[0x22, 0, 2, 0x01, 0, 0x30],
            1,
        ),
    ];
    for (name, code, expected) in cases {
        assert_eq!(answered(code), Ok(*expected), "{name}: {code:02X?}");
    }
    assert_eq!(cases.len(), 63, "a program per case");

    let mut held = 0usize;
    let run = |program: &machine::Program, stream: &Stream, under_test: usize| {
        let mut budget = Budget::new(&Limits::DEFAULT);
        let frame = Frame {
            position: 0,
            under_test: Some(under_test),
        };
        machine::answer(program, stream, frame, &mut budget)
    };

    // The compiler documentation: "the number 11509 is written as '44 –11'
    // (since 11509 = x2CF5, x2C = 44 and xF5 = –11)" — `PushShort`'s two
    // bytes, most significant first.
    assert_eq!(answered(&[0x03, 44, 0xF5, 0x30]), Ok(11_509));
    held += 1;

    // GDL 4.1.2: `gA > gB / _ {ligatures == all}`, `ligatures` feature 0
    // and `all` its value 3 — a slot test, so a `ContextItem` for the rule's
    // one slot.
    let ligatures = checked(&[0x22, 0, 6, 0x2B, 0, 0, 0x01, 3, 0x13, 0x30], CONSTRAINT)
        .expect("the rule checks");
    let mut stream = Stream {
        glyphs: vec![1],
        features: vec![3],
        ..Stream::default()
    };
    assert_eq!(run(&ligatures, &stream, 0), Ok(1), "ligatures == all");
    stream.features = vec![2];
    assert_eq!(run(&ligatures, &stream, 0), Ok(0), "ligatures == std");
    held += 1;

    // GDL 4.1.3: `gA > gB / _ {bb.height > 1000m}`. No vendored face's
    // code numbers `bb.height`, so the rule naming it is refused by name,
    // whatever number it is given; the comparison runs through `bb.top`,
    // the one metric the faces reveal.
    for number in (0..=255u8).filter(|n| *n != 2) {
        let code = [0x22, 0, 8, 0x2A, number, 0, 0, 0x03, 0x03, 0xE8, 0x16, 0x30];
        assert_eq!(
            refused(&code, CONSTRAINT, &Limits::DEFAULT),
            (Fault::UnknownMetric(number), 3)
        );
    }
    let tall = checked(
        &[0x22, 0, 8, 0x2A, 2, 0, 0, 0x03, 0x03, 0xE8, 0x16, 0x30],
        CONSTRAINT,
    )
    .expect("bb.top checks");
    let mut stream = Stream {
        glyphs: vec![4],
        tops: BTreeMap::from([(4, 1_200)]),
        ..Stream::default()
    };
    assert_eq!(run(&tall, &stream, 0), Ok(1));
    stream.tops.insert(4, 800);
    assert_eq!(run(&tall, &stream, 0), Ok(0));
    held += 1;

    // GDL 6.9.2.1: a feature's default is tested on its public and its
    // hidden id together, `eng == descender && eng__Engs == descender`:
    // `cv43` feature 0, `Engs` feature 1, `descender` 0.
    let default = checked(
        &[
            0x2B, 0, 0, 0x01, 0, 0x13, 0x2B, 1, 0, 0x01, 0, 0x13, 0x10, 0x30,
        ],
        CONSTRAINT,
    )
    .expect("the test checks");
    let mut stream = Stream {
        glyphs: vec![1],
        features: vec![0, 0],
        ..Stream::default()
    };
    assert_eq!(run(&default, &stream, 0), Ok(1), "both at the default");
    stream.features = vec![0, 2];
    assert_eq!(run(&default, &stream, 0), Ok(0), "the hidden id set");
    stream.features = vec![1, 0];
    assert_eq!(run(&default, &stream, 0), Ok(0), "the public id set");
    held += 1;

    assert_eq!(held, 4, "the computing examples the design counts");
}

/// Every fault the check names, each at the instruction it names, so that
/// the block never runs; and every byte sequence checked and, where it
/// passes, run without a panic.
#[test]
fn code_that_fails_its_check_never_runs() {
    let limits = Limits::DEFAULT;
    let cases: &[(&[u8], Site, Fault, u16)] = &[
        (&[0x43], CONSTRAINT, Fault::IllegalOpcode(0x43), 0),
        (&[0x01, 1, 0xFF], CONSTRAINT, Fault::IllegalOpcode(0xFF), 2),
        (&[0x1A, 1], ACTION, Fault::Unimplemented(0x1A), 0),
        (
            &[0x2F, 0, 0, 0, 0x30],
            CONSTRAINT,
            Fault::Unimplemented(0x2F),
            0,
        ),
        (&[0x39], ACTION, Fault::Unimplemented(0x39), 0),
        (&[0x3A], ACTION, Fault::Unimplemented(0x3A), 0),
        (&[0x05, 1, 2], CONSTRAINT, Fault::Truncated, 0),
        (&[0x01, 1, 0x03, 1], CONSTRAINT, Fault::Truncated, 2),
        (&[0x01, 1, 0x36], CONSTRAINT, Fault::Truncated, 2),
        (&[0x21, 3, 0, 0], ACTION, Fault::Truncated, 0),
        (&[0x01, 1, 0x41, 0, 1, 0], CONSTRAINT, Fault::Truncated, 2),
        (
            &[0x22, 0, 1, 0x03, 0, 1],
            CONSTRAINT,
            Fault::SkipOffBoundary,
            0,
        ),
        (
            &[0x22, 0, 9, 0x01, 1],
            CONSTRAINT,
            Fault::SkipOffBoundary,
            0,
        ),
        (
            &[0x22, 0, 5, 0x22, 1, 5, 0x01, 1, 0x01, 2, 0x10],
            CONSTRAINT,
            Fault::SkipOffBoundary,
            3,
        ),
        (
            &[0x22, 0, 4, 0x01, 1, 0x01, 2, 0x10],
            CONSTRAINT,
            Fault::NotOneTest,
            7,
        ),
        (
            &[0x22, 0, 0, 0x01, 1, 0x10],
            CONSTRAINT,
            Fault::NotOneTest,
            3,
        ),
        (
            &[0x22, 0, 2, 0x01, 1, 0x30],
            ACTION,
            Fault::ContextItemInAction,
            0,
        ),
        (&[0x19], CONSTRAINT, Fault::ActionInConstraint(0x19), 0),
        (
            &[0x01, 1, 0x23, 20],
            CONSTRAINT,
            Fault::ActionInConstraint(0x23),
            2,
        ),
        (&[0x06, 0x30], CONSTRAINT, Fault::StackUnderflow, 0),
        (&[0x30], ACTION, Fault::StackUnderflow, 0),
        (&[0x23, 20], ACTION, Fault::StackUnderflow, 0),
        (
            &[0x28, 1, 0, 0x30],
            CONSTRAINT,
            Fault::UnknownSlotAttribute(1),
            0,
        ),
        (
            &[0x28, 18, 0, 0x30],
            CONSTRAINT,
            Fault::UnknownSlotAttribute(18),
            0,
        ),
        (
            &[0x01, 1, 0x23, 255],
            ACTION,
            Fault::UnknownSlotAttribute(255),
            2,
        ),
        (
            &[0x28, 24, 0, 0x30],
            CONSTRAINT,
            Fault::UnknownSlotAttribute(24),
            0,
        ),
        (
            &[0x28, 45, 0, 0x30],
            CONSTRAINT,
            Fault::UnknownSlotAttribute(45),
            0,
        ),
        (
            &[0x36, 0, 0x30],
            CONSTRAINT,
            Fault::UnknownProcessState(0),
            0,
        ),
        (
            &[0x36, 2, 0x30],
            CONSTRAINT,
            Fault::UnknownProcessState(2),
            0,
        ),
        (
            &[0x2A, 0, 0, 0, 0x30],
            CONSTRAINT,
            Fault::UnknownMetric(0),
            0,
        ),
        (
            &[0x2D, 3, 0, 0, 0x30],
            CONSTRAINT,
            Fault::UnknownMetric(3),
            0,
        ),
        (
            &[0x2E, 20, 0, 0, 0x30],
            CONSTRAINT,
            Fault::AttributeMisused(20),
            0,
        ),
        (
            &[0x01, 1, 0x27, 55, 0],
            ACTION,
            Fault::AttributeMisused(55),
            2,
        ),
        (
            &[0x01, 1, 0x33, 15, 0],
            ACTION,
            Fault::AttributeMisused(15),
            2,
        ),
        (&[0x01, 1, 0x24, 62], ACTION, Fault::AttributeMisused(62), 2),
        (
            &[0x2A, 2, 0, 0xFF, 0x30],
            CONSTRAINT,
            Fault::OperandOutOfRange,
            0,
        ),
        (
            &[0x2E, 55, 0, 0xFF, 0x30],
            CONSTRAINT,
            Fault::OperandOutOfRange,
            0,
        ),
        (&[0x1C, 4], ACTION, Fault::ClassOutOfRange(4), 0),
        (&[0x3B, 1, 0], ACTION, Fault::ClassOutOfRange(256), 0),
        (&[0x1D, 0, 1, 9], ACTION, Fault::ClassOutOfRange(9), 0),
        (&[0x38, 0, 0, 1, 0, 9], ACTION, Fault::ClassOutOfRange(9), 0),
        (
            &[0x2B, 2, 0, 0x30],
            CONSTRAINT,
            Fault::FeatureOutOfRange(2),
            0,
        ),
        (
            &[0x01, 1, 0x42, 7, 0],
            ACTION,
            Fault::FeatureOutOfRange(7),
            2,
        ),
        (
            &[0x2E, 55, 0, 3, 0x30],
            CONSTRAINT,
            Fault::UserAttributeOutOfRange(3),
            0,
        ),
        (
            &[0x01, 1, 0x33, 55, 3],
            ACTION,
            Fault::UserAttributeOutOfRange(3),
            2,
        ),
    ];
    for (code, site, fault, at) in cases {
        assert_eq!(refused(code, *site, &limits), (*fault, *at), "{code:02X?}");
    }
    // A block whose stack would rise past the ceiling: three pushes over a
    // constraint's true, under a ceiling of three; and a ceiling of none,
    // which a constraint's true alone passes.
    let shallow = Limits {
        max_stack_depth: 3,
        ..Limits::DEFAULT
    };
    assert_eq!(
        refused(&[0x01, 1, 0x01, 2, 0x01, 3], CONSTRAINT, &shallow),
        (Fault::StackOverflow, 4)
    );
    let none = Limits {
        max_stack_depth: 0,
        ..Limits::DEFAULT
    };
    assert_eq!(refused(&[], CONSTRAINT, &none), (Fault::StackOverflow, 0));
    assert!(machine::check(&[0x01, 1, 0x30], ACTION, &BOUNDS, &shallow).is_ok());

    // A block whose first instruction reads and whose second is refused is
    // never run: there is no program to run, and the stream was never
    // read.
    let stream = reading_stream();
    let code = [0x28, 20, 0, 0x2A, 9, 0, 0, 0x30];
    assert!(checked(&code, CONSTRAINT).is_err());
    assert_eq!(stream.reads.get(), 0);

    // Every byte sequence of one and two bytes, and a fixed sweep of longer
    // ones, checked as a constraint and as an action: none panics, and each
    // that passes runs to an answer or a refusal.
    let mut sequences: Vec<Vec<u8>> = (0..=255u8).map(|b| vec![b]).collect();
    for first in 0..=255u8 {
        for second in 0..=255u8 {
            sequences.push(vec![first, second]);
        }
    }
    let mut seed = 0x2545_F491u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for _ in 0..20_000 {
        let length = 3 + (next() % 22) as usize;
        let code: Vec<u8> = (0..length).map(|_| (next() % 0x44) as u8).collect();
        sequences.push(code);
    }
    let mut passed = 0usize;
    for code in &sequences {
        for site in [CONSTRAINT, ACTION] {
            if let Ok(program) = machine::check(code, site, &BOUNDS, &limits) {
                passed += 1;
                if !site.block.is_action() {
                    let mut budget = Budget::new(&limits);
                    let frame = Frame {
                        position: 0,
                        under_test: Some(1),
                    };
                    let _ = machine::answer(&program, &stream, frame, &mut budget);
                }
            }
        }
    }
    assert!(passed > 0, "some sequences pass their check");
}

/// Every instruction executed is charged against the run's one budget, a
/// skipped block's instructions excepted; the instruction past it is
/// refused by name, and so is every block the run runs after it.
#[test]
fn a_program_past_its_budget_is_refused_and_named() {
    let stream = reading_stream();
    let frame = Frame {
        position: 0,
        under_test: Some(1),
    };
    let four = checked(&[0x01, 1, 0x01, 2, 0x06, 0x30], CONSTRAINT).expect("checks");
    assert_eq!(four.instructions().len(), 4);

    let exact = Limits {
        max_instructions: 4,
        ..Limits::DEFAULT
    };
    let mut budget = Budget::new(&exact);
    assert_eq!(machine::answer(&four, &stream, frame, &mut budget), Ok(3));
    assert_eq!(budget.left(), 0);
    assert!(!budget.is_spent());
    // The next block the run runs finds the budget spent.
    assert_eq!(
        machine::answer(&four, &stream, frame, &mut budget),
        Err(Refusal::TooManyInstructions)
    );
    assert!(budget.is_spent());

    let short = Limits {
        max_instructions: 3,
        ..Limits::DEFAULT
    };
    let mut budget = Budget::new(&short);
    assert_eq!(
        machine::answer(&four, &stream, frame, &mut budget),
        Err(Refusal::TooManyInstructions)
    );

    // A skipped block costs its `ContextItem` and nothing inside it.
    let skipped = checked(&[0x22, 0, 5, 0x01, 1, 0x01, 2, 0x06, 0x30], CONSTRAINT).expect("checks");
    let two = Limits {
        max_instructions: 2,
        ..Limits::DEFAULT
    };
    let mut budget = Budget::new(&two);
    assert_eq!(
        machine::answer(&skipped, &stream, frame, &mut budget),
        Ok(1)
    );
    assert_eq!(budget.left(), 0);

    // Two blocks share one budget.
    let seven = Limits {
        max_instructions: 7,
        ..Limits::DEFAULT
    };
    let mut budget = Budget::new(&seven);
    assert_eq!(machine::answer(&four, &stream, frame, &mut budget), Ok(3));
    assert_eq!(
        machine::answer(&four, &stream, frame, &mut budget),
        Err(Refusal::TooManyInstructions)
    );
    // The run's budget is scaled to its length.
    assert_eq!(Budget::new(&Limits::for_glyphs(1_000)).left(), 64_000_000);
}

/// What stops a program that passed its check: a division the machine
/// cannot do, a slot offset outside the stream, a read the stream refuses
/// and an action's program run as a constraint, each named; and a pass
/// constraint, which tests no slot.
#[test]
fn a_program_that_cannot_go_on_is_refused_and_named() {
    let named = |code: &[u8], fault: Fault, at: u16| {
        assert_eq!(
            answered(code),
            Err(Refusal::CodeRefused {
                pass: 3,
                block: Block::Constraint(7),
                at,
                fault,
            }),
            "{code:02X?}"
        );
    };
    named(&[0x01, 7, 0x01, 0, 0x09, 0x30], Fault::DivisionByZero, 4);
    named(
        &[0x05, 0x80, 0, 0, 0, 0x01, 0xFF, 0x09, 0x30],
        Fault::DivisionOverflow,
        7,
    );
    named(&[0x28, 20, 5, 0x30], Fault::SlotOutOfRange, 0);
    named(&[0x28, 20, 0x80, 0x30], Fault::SlotOutOfRange, 0);
    named(&[0x2B, 0, 2, 0x30], Fault::SlotOutOfRange, 0);

    // A glyph the face cannot read is the stream's refusal, passed on.
    let mut stream = reading_stream();
    stream.unreadable = vec![11];
    let program = checked(&[0x29, 5, 0, 0x30], CONSTRAINT).expect("checks");
    let frame = Frame {
        position: 0,
        under_test: Some(1),
    };
    let mut budget = Budget::new(&Limits::DEFAULT);
    assert_eq!(
        machine::answer(&program, &stream, frame, &mut budget),
        Err(Refusal::GlyphUnreadable { glyph: 11 })
    );

    // An action's program handed to a constraint's run is refused at its
    // first instruction that acts.
    let action = checked(&[0x1B, 0x31], ACTION).expect("an action checks");
    assert_eq!(
        machine::answer(&action, &stream, frame, &mut budget),
        Err(Refusal::CodeRefused {
            pass: 3,
            block: Block::Action(7),
            at: 0,
            fault: Fault::ActionInConstraint(0x1B),
        })
    );

    // A pass constraint tests no slot: its offsets count from the stream's
    // first slot, and every `ContextItem` in it is skipped.
    let pass = Site {
        pass: 3,
        block: Block::PassConstraint,
    };
    let none = Frame {
        position: 0,
        under_test: None,
    };
    let skipped = checked(&[0x22, 0, 2, 0x01, 0, 0x30], pass).expect("checks");
    let mut budget = Budget::new(&Limits::DEFAULT);
    assert_eq!(machine::answer(&skipped, &stream, none, &mut budget), Ok(1));
    let first = checked(&[0x28, 20, 0, 0x30], pass).expect("checks");
    assert_eq!(machine::answer(&first, &stream, none, &mut budget), Ok(-40));
    assert!(machine::holds(&skipped, &stream, none, &mut budget).expect("runs"));
}

/// Every block of the three vendored faces passes its check against its
/// own description's bounds; each slot attribute and metric number the
/// design reads off them decodes to its name in the rule it was read from;
/// and Awami Nastaliq's two-slot constraint holds for every slot of its
/// match, as the design's skipped-test reading has it.
#[test]
fn the_vendored_faces_code_checks_and_names_its_attributes() {
    let limits = Limits::DEFAULT;
    let mut blocks = BTreeMap::new();
    let mut programs: BTreeMap<(&'static str, u8, String), machine::Program> = BTreeMap::new();
    for (name, bytes) in [
        ("Dai Banna", DAI_BANNA),
        ("Tagmukay", TAGMUKAY),
        ("Awami", AWAMI),
    ] {
        let face = Sfnt::parse(bytes).expect("the face parses");
        let tables = Tables::parse(&face, &limits).expect("a description");
        let features = tables
            .features()
            .map_or(0, |f| f.expect("its Feat reads").len());
        let silf = graphite::Silf::parse(tables.silf()).expect("its Silf reads");
        let description = silf.description(0).expect("its description");
        let bounds = Bounds::of(&description, features);
        let mut counted = [0usize; 3];
        for number in 0..usize::from(description.passes) {
            let pass = description.pass(number, &limits).expect("the pass reads");
            let pass_number = u8::try_from(number).expect("a few passes");
            let mut each = |block: Block, code: &[u8], slot: usize| {
                let site = Site {
                    pass: pass_number,
                    block,
                };
                let program = machine::check(code, site, &bounds, &limits)
                    .unwrap_or_else(|refusal| panic!("{name} {site:?}: {refusal:?}"));
                counted[slot] += 1;
                programs.insert((name, pass_number, format!("{block:?}")), program);
            };
            if let Some(code) = pass.pass_constraint() {
                each(Block::PassConstraint, code, 2);
            }
            for rule in 0..pass.rules {
                let constraint = pass.constraint(rule).expect("its constraint");
                each(Block::Constraint(rule), constraint, 0);
                let action = pass.action(rule).expect("its action");
                each(Block::Action(rule), action, 1);
            }
        }
        blocks.insert(name, counted);
    }
    assert_eq!(
        blocks,
        BTreeMap::from([
            ("Awami", [2_731, 2_731, 6]),
            ("Dai Banna", [59, 59, 0]),
            ("Tagmukay", [13, 13, 0]),
        ]),
        "rule constraints, actions and pass constraints, every one checked"
    );

    let ops = |name: &'static str, pass: u8, block: Block| -> Vec<Op> {
        programs
            .get(&(name, pass, format!("{block:?}")))
            .expect("a checked block")
            .instructions()
            .iter()
            .map(|instruction| instruction.op)
            .collect()
    };
    let set = |attribute| Op::SetAttribute { attribute };
    let read = |attribute, slot| Op::PushSlotAttribute { attribute, slot };

    // Dai Banna SIL's line-break rule: `breakweight`, 14.
    assert_eq!(
        ops("Dai Banna", 0, Block::Action(0)),
        vec![
            Op::PutCopy { slot: 0 },
            Op::Push(-30),
            set(SlotAttribute::BreakWeight),
            Op::Next,
            Op::ReturnZero
        ]
    );
    // Tagmukay's ligatures reference their components, 15; its features
    // are tested by their index in `Feat`.
    assert!(ops("Tagmukay", 0, Block::Action(0))
        .iter()
        .any(|op| matches!(
            op,
            Op::SetIndexedSlotReference {
                attribute: SlotAttribute::ComponentReference,
                ..
            }
        )));
    assert_eq!(
        ops("Tagmukay", 1, Block::Constraint(3)),
        vec![
            Op::PushFeature {
                feature: 1,
                slot: 0
            },
            Op::PopReturn
        ]
    );
    // Awami Nastaliq's pass 17, rule 17: `shift`, `collision` and
    // `sequence`, in the order the rule writes them.
    let flags = SlotAttribute::CollisionFlags;
    assert_eq!(
        ops("Awami", 17, Block::Action(17)),
        vec![
            Op::PutCopy { slot: 0 },
            Op::Push(300),
            set(SlotAttribute::ShiftX),
            Op::Push(350),
            set(SlotAttribute::ShiftY),
            read(flags, 0),
            Op::SetBits { mask: 2, value: 0 },
            set(flags),
            read(flags, 0),
            Op::SetBits { mask: 1, value: 1 },
            set(flags),
            Op::Push(-200),
            set(SlotAttribute::CollisionMinX),
            Op::Push(250),
            set(SlotAttribute::CollisionMaxX),
            Op::Push(-300),
            set(SlotAttribute::CollisionMinY),
            Op::Push(200),
            set(SlotAttribute::CollisionMaxY),
            Op::Push(4),
            set(SlotAttribute::SequenceClass),
            Op::Push(1),
            set(SlotAttribute::SequenceProxClass),
            Op::Push(8),
            set(SlotAttribute::SequenceOrder),
            Op::Next,
            Op::ReturnZero,
        ]
    );
    // Its pass 17, rule 69: `margin = 300m; marginweight = 500`.
    let margins = ops("Awami", 17, Block::Action(69));
    let wanted = [
        Op::Push(300),
        set(SlotAttribute::CollisionMargin),
        Op::Push(500),
        set(SlotAttribute::CollisionMarginWeight),
    ];
    assert!(margins.windows(4).any(|w| w == wanted));
    // Its pass 9, rule 73: the exclusion glyph and its offset.
    let exclude = ops("Awami", 9, Block::Action(73));
    for (attribute, glyph_attribute) in [
        (SlotAttribute::CollisionExcludeGlyph, 130u16),
        (SlotAttribute::CollisionExcludeOffsetX, 72),
        (SlotAttribute::CollisionExcludeOffsetY, 73),
    ] {
        let pair = [
            Op::PushGlyphAttribute {
                attribute: glyph_attribute,
                slot: 0,
            },
            set(attribute),
        ];
        assert!(exclude.windows(2).any(|w| w == pair), "{attribute:?}");
    }
    // Its pass 7, rule 0: the cursive attachment, its points, `insert` and
    // `seqWidth`, its `user5`.
    let cursive = ops("Awami", 7, Block::Action(0));
    for wanted in [
        Op::SetSlotReference {
            attribute: SlotAttribute::AttachTo,
        },
        set(SlotAttribute::AttachWithX),
        set(SlotAttribute::AttachWithY),
        set(SlotAttribute::AttachAtX),
        set(SlotAttribute::AttachAtY),
        set(SlotAttribute::Insert),
        read(SlotAttribute::AdvanceX, -6),
        Op::PushIndexedSlotAttribute {
            attribute: SlotAttribute::User,
            slot: -6,
            index: 4,
        },
        Op::SetIndexedAttribute {
            attribute: SlotAttribute::User,
            index: 4,
        },
        Op::PushAttachedGlyphAttribute {
            attribute: 86,
            slot: 0,
        },
    ] {
        assert!(cursive.contains(&wanted), "{wanted:?}");
    }
    // Its pass 12, rule 22: `{position.y + bb.top > SHORTFINAL2}`.
    assert_eq!(
        &ops("Awami", 12, Block::Constraint(22))[1..],
        &[
            read(SlotAttribute::PositionY, 0),
            Op::PushGlyphMetric {
                metric: Metric::BoundingBoxTop,
                slot: 0,
                level: 0
            },
            Op::Add,
            Op::Push(2_700),
            Op::Greater,
            Op::PopReturn,
        ]
    );
    // Its pass 19, rule 16: `advance.x += max(0, @N.collision.fix.x) + 300m`.
    assert_eq!(
        ops("Awami", 19, Block::Action(16)),
        vec![
            Op::PutCopy { slot: 0 },
            Op::Push(0),
            read(SlotAttribute::CollisionFixX, 1),
            Op::Max,
            Op::Push(300),
            Op::Add,
            Op::AddAttribute {
                attribute: SlotAttribute::AdvanceX
            },
            Op::Next,
            Op::ReturnZero,
        ]
    );
    // Its pass 11, rule 133: `shift.y -= 100m; collision.margin -= 50m`.
    assert_eq!(
        ops("Awami", 11, Block::Action(133)),
        vec![
            Op::PutCopy { slot: 0 },
            Op::Push(100),
            Op::SubtractAttribute {
                attribute: SlotAttribute::ShiftY
            },
            Op::Push(50),
            Op::SubtractAttribute {
                attribute: SlotAttribute::CollisionMargin
            },
            Op::Next,
            Op::ReturnZero,
        ]
    );
    // Its pass 6, rule 24: a feature test and `_ {directionality == 1}`.
    let direction = ops("Awami", 6, Block::Constraint(24));
    assert!(direction.contains(&read(SlotAttribute::Directionality, 0)));

    // Its pass 14, rule 0: `_=D {att.to==0}  _=H {att.to==0}`, two blocks
    // joined by one `And`. Every slot of the match answers true while D and
    // H are unattached, and the slot under test that is H answers false
    // once H is attached.
    let constraint = programs
        .get(&("Awami", 14u8, format!("{:?}", Block::Constraint(0))))
        .expect("a checked block");
    let blocks_in = constraint
        .instructions()
        .iter()
        .filter(|i| matches!(i.op, Op::ContextItem { .. }))
        .count();
    assert_eq!(blocks_in, 2);
    let mut stream = Stream {
        glyphs: vec![1; 6],
        ..Stream::default()
    };
    let answers = |stream: &Stream, under_test: usize| {
        let mut budget = Budget::new(&limits);
        let frame = Frame {
            position: 0,
            under_test: Some(under_test),
        };
        machine::holds(constraint, stream, frame, &mut budget).expect("runs")
    };
    for under_test in 0..6 {
        assert!(answers(&stream, under_test), "slot {under_test}");
    }
    stream
        .slot_attributes
        .insert((5, SlotAttribute::AttachTo, 0), -1);
    assert!(!answers(&stream, 5));
    assert!(answers(&stream, 4) && answers(&stream, 0));
}

// --- acting on the stream (FT-07d.8) -------------------------------------
//
// `acting_face` is a face built for actions: glyphs whose advances say who
// they are, a description whose classes the actions select from, glyph
// attributes a slot's defaults come from, and two features. Each action is
// the bytes the GTF appendix lays its instructions out as, hand-compiled
// from the GDL rule beside it, and run through `Slots::act` on a stream the
// test states; what it leaves is read back through the stream.

use tinker_pdf_shape::graphite::{Acted, FeatureValues, Slots, Source};

/// Where the action tests' actions stand: pass 3, before the positioning
/// passes `acting_face`'s description begins at 10.
const ACTING: Site = Site {
    pass: 3,
    block: Block::Action(1),
};

/// The classes the action tests select from: linear 0 `[40]`, 1
/// `[50, 51, 52]` and 6 the compiler documentation's upper vowels, the rest
/// one glyph each; lookup 10 its lower vowels and 11 `[30, 31, 32]`.
fn acting_classes() -> Vec<u8> {
    let mut linear: Vec<Vec<u16>> = (0..10).map(|n| vec![200 + n]).collect();
    linear[0] = vec![40];
    linear[1] = vec![50, 51, 52];
    linear[6] = vec![0x53, 0x57, 0x5B, 0x61, 0x67];
    let lower = vec![(0x21, 0), (0x25, 1), (0x29, 2), (0x2F, 3), (0x35, 4)];
    let input = vec![(30, 0), (31, 1), (32, 2)];
    class_map(&linear, &[lower, input], true)
}

/// The face the action tests run over: 220 glyphs, glyph `n` `500 + n`
/// wide; a `Silf` 4 description of [`acting_classes`], three user
/// attributes, positioning from pass 10, and a collision pass whose glyph
/// attributes start at 20; glyph 5's break weight −15 and directionality 3;
/// glyph 7's collision flags 1, `min.x` −100, margin 150 and sequence class
/// 4; and a `Feat` of two features, the first declaring 0 to 2, the second 0
/// and 1.
fn acting_face() -> Vec<u8> {
    let spec = DescriptionSpec {
        class_map: acting_classes(),
        order: [0, 10, 10, 255],
        flags: 0x20,
        user_attributes: 3,
        attr_collisions: 20,
        ..DescriptionSpec::default()
    };
    let silf = silf_table(4, &[spec]);
    let mut maps = vec![BTreeMap::new(); 220];
    maps[5] = BTreeMap::from([(1, -15), (2, 3)]);
    maps[7] = BTreeMap::from([(20, 1), (21, -100), (25, 150), (27, 4)]);
    let index = Index {
        long: false,
        names: false,
    };
    let (glat, gloc) = glat_and_gloc(GlatVersion::Two, &maps, &[], index, 32);
    let feat = feat_table(&[
        (id(b"aaaa"), 0x8000, &[0, 1, 2]),
        (id(b"bbbb"), 0x8000, &[0, 1]),
    ]);
    Face::new(220, &[])
        .with(b"Silf", silf)
        .with(b"Glat", glat)
        .with(b"Gloc", gloc)
        .with(b"Feat", feat)
        .build()
}

/// Runs `test` over a stream of `glyphs` — each `(glyph, first, last)`, the
/// last two byte offsets of the characters it stands for — of the face
/// `bytes`, its features at their defaults.
fn with_stream<R>(
    bytes: &[u8],
    glyphs: &[(u16, u32, u32)],
    test: impl FnOnce(&mut Slots<'_>) -> R,
) -> R {
    let limits = Limits::DEFAULT;
    let sfnt = Sfnt::parse(bytes).expect("the face parses");
    let tables = Tables::parse(&sfnt, &limits).expect("a description");
    let silf = graphite::Silf::parse(tables.silf()).expect("its Silf reads");
    let description = silf.description(0).expect("its description");
    let attributes = tables
        .attributes(&limits)
        .map(|read| read.expect("its attributes read"));
    let features = tables.features().map(|read| read.expect("its Feat reads"));
    let values = features.as_ref().map_or_else(Vec::new, |features| {
        FeatureValues::defaults(features).as_slice().to_vec()
    });
    let source = Source {
        sfnt: &sfnt,
        attributes: attributes.as_ref(),
        description: &description,
        features: features.as_ref(),
    };
    let mut slots = Slots::new(source, glyphs, &values);
    test(&mut slots)
}

/// `code`, checked as an action of pass `pass`, run at `position`.
fn act_in(
    slots: &mut Slots<'_>,
    pass: u8,
    code: &[u8],
    position: usize,
    limits: &Limits,
) -> Result<Acted, Refusal> {
    let features = slots.face().features.map_or(0, |features| features.len());
    let bounds = Bounds::for_pass(slots.face().description, features, usize::from(pass));
    let site = Site {
        pass,
        block: ACTING.block,
    };
    let program = machine::check(code, site, &bounds, limits)?;
    let mut budget = Budget::new(limits);
    slots.act(&program, position, &mut budget, limits)
}

/// `code`, checked as an action of pass 3, run at `position`.
fn act(slots: &mut Slots<'_>, code: &[u8], position: usize) -> Result<Acted, Refusal> {
    act_in(slots, ACTING.pass, code, position, &Limits::DEFAULT)
}

/// The three slots most action tests start from: glyph 30, the input
/// class's first; glyph 5, with a break weight; glyph 7, with collision
/// attributes; each standing for one character.
const THREE: [(u16, u32, u32); 3] = [(30, 0, 0), (5, 1, 1), (7, 2, 2)];

/// Each slot's characters.
fn spans(slots: &Slots<'_>) -> Vec<(u32, u32)> {
    (0..slots.len())
        .map(|at| slots.slot(at).expect("a slot").characters())
        .collect()
}

/// `attribute` of slot `at`, as the stream reads it.
fn attribute(slots: &Slots<'_>, at: usize, attribute: SlotAttribute, index: u8) -> i32 {
    slots
        .slot_attribute(at, attribute, index)
        .expect("the stream answers")
}

/// The pointer and offset an action leaves.
const fn acted(pointer: i64, offset: i32) -> Acted {
    Acted { pointer, offset }
}

/// A program per action instruction, the stream it leaves the one the GTF
/// appendix's table describes; a slot's defaults coming from its glyph; the
/// operands counting slots as the action found them; a positioning pass
/// held to one-to-one; what stops an action, each named, its effects to
/// that point standing; and the vendored Dai Banna SIL's composition, run.
#[test]
fn each_action_instruction_rewrites_the_stream_as_specified() {
    let face = acting_face();
    let run = |glyphs: &[(u16, u32, u32)], code: &[u8], position: usize| {
        with_stream(&face, glyphs, |slots| {
            let result = act(slots, code, position);
            (result, slots.glyphs(), spans(slots))
        })
    };
    let mut programs = 0usize;

    // `Next` and `CopyNext` move the pointer and leave the slots.
    let (result, glyphs, _) = run(&THREE, &[0x19, 0x19, 0x31], 0);
    assert_eq!((result, glyphs), (Ok(acted(2, 0)), vec![30, 5, 7]));
    let (result, glyphs, _) = run(&THREE, &[0x1B, 0x31], 1);
    assert_eq!((result, glyphs), (Ok(acted(2, 0)), vec![30, 5, 7]));
    programs += 2;

    // `PutGlyph`, in both widths: the class's first glyph.
    let (result, glyphs, _) = run(&THREE, &[0x1C, 0, 0x19, 0x31], 1);
    assert_eq!((result, glyphs), (Ok(acted(2, 0)), vec![30, 40, 7]));
    let (_, glyphs, _) = run(&THREE, &[0x3B, 0, 1, 0x31], 0);
    assert_eq!(glyphs, vec![50, 5, 7]);
    programs += 2;

    // `PutSubs`, in both widths: the input glyph's index in the input class
    // selects the output class's glyph; the input slot may be another.
    let (_, glyphs, _) = run(&THREE, &[0x1D, 0, 11, 1, 0x31], 0);
    assert_eq!(glyphs, vec![50, 5, 7]);
    let (_, glyphs, _) = run(
        &[(32, 0, 0), (70, 1, 1)],
        &[0x38, 0xFF, 0, 11, 0, 1, 0x31],
        1,
    );
    assert_eq!(glyphs, vec![32, 52]);
    programs += 2;

    // `PutCopy` copies the input slot's glyph and what was set on it, not
    // its characters; the glyph's own defaults come with the glyph.
    with_stream(&face, &THREE, |slots| {
        assert_eq!(act(slots, &[0x1E, 2, 0x31], 0), Ok(acted(0, 0)));
        assert_eq!(slots.glyphs(), vec![7, 5, 7]);
        assert_eq!(spans(slots)[0], (0, 0));
        assert_eq!(attribute(slots, 0, SlotAttribute::CollisionFlags, 0), 1);
    });
    // "The glyph that was in the input": slot 0 is changed, then copied to
    // slot 1 as the action found it.
    with_stream(&face, &THREE, |slots| {
        let code = [0x01, 9, 0x23, 20, 0x3B, 0, 0, 0x19, 0x1E, 0xFF, 0x31];
        assert_eq!(act(slots, &code, 0), Ok(acted(1, 0)));
        assert_eq!(slots.glyphs(), vec![40, 30, 7]);
        assert_eq!(attribute(slots, 0, SlotAttribute::ShiftX, 0), 9);
        assert_eq!(attribute(slots, 1, SlotAttribute::ShiftX, 0), 0);
    });
    programs += 2;

    // `Insert` puts a slot before the current one and makes it current;
    // `Delete` removes the current one and makes the one before current.
    let (result, glyphs, spans_after) = run(&THREE, &[0x1F, 0x1C, 0, 0x31], 1);
    assert_eq!(result, Ok(acted(1, 0)));
    assert_eq!(glyphs, vec![30, 40, 5, 7]);
    assert_eq!(
        spans_after[1],
        (1, 1),
        "the characters of the slot after it"
    );
    let (result, glyphs, spans_after) = run(&THREE, &[0x20, 0x19, 0x31], 1);
    assert_eq!(result, Ok(acted(1, 0)));
    assert_eq!(glyphs, vec![30, 7]);
    assert_eq!(spans_after, vec![(0, 1), (2, 2)]);
    programs += 2;

    // `Assoc` gives the current slot the span of the input slots it names.
    let (_, _, spans_after) = run(&THREE, &[0x21, 2, 0, 1, 0x19, 0x31], 1);
    assert_eq!(spans_after, vec![(0, 0), (1, 2), (2, 2)]);
    programs += 1;

    // `AttrSet`, `AttrAdd` and `AttrSub`, the last two from the glyph's
    // own value where no rule set one.
    with_stream(&face, &THREE, |slots| {
        act(slots, &[0x01, 9, 0x23, 20, 0x31], 0).expect("acts");
        act(slots, &[0x01, 9, 0x24, 0, 0x31], 1).expect("acts");
        act(slots, &[0x01, 50, 0x25, 64, 0x31], 2).expect("acts");
        assert_eq!(attribute(slots, 0, SlotAttribute::ShiftX, 0), 9);
        assert_eq!(attribute(slots, 1, SlotAttribute::AdvanceX, 0), 505 + 9);
        assert_eq!(attribute(slots, 2, SlotAttribute::CollisionMargin, 0), 100);
        // And the defaults no rule touched: the glyph's break weight and
        // directionality, `insert` true, the rest 0.
        assert_eq!(attribute(slots, 1, SlotAttribute::BreakWeight, 0), -15);
        assert_eq!(attribute(slots, 1, SlotAttribute::Directionality, 0), 3);
        assert_eq!(attribute(slots, 0, SlotAttribute::Insert, 0), 1);
        assert_eq!(attribute(slots, 2, SlotAttribute::CollisionMinX, 0), -100);
        assert_eq!(attribute(slots, 2, SlotAttribute::SequenceClass, 0), 4);
        assert_eq!(attribute(slots, 0, SlotAttribute::CollisionFlags, 0), 0);
        assert_eq!(attribute(slots, 0, SlotAttribute::AdvanceX, 0), 530);
    });
    programs += 3;

    // `AttrSetSlot`: `attach.to` names a slot relative to the current one,
    // and reads back as the offset to it.
    with_stream(&face, &THREE, |slots| {
        act(slots, &[0x01, 0xFF, 0x26, 2, 0x31], 1).expect("acts");
        assert_eq!(slots.attached_to(1), Some(0));
        assert_eq!(attribute(slots, 1, SlotAttribute::AttachTo, 0), -1);
        assert_eq!(attribute(slots, 0, SlotAttribute::AttachTo, 0), 0);
    });
    // `IAttrSetSlot`: a component's reference.
    with_stream(&face, &THREE, |slots| {
        act(slots, &[0x01, 2, 0x27, 15, 3, 0x31], 0).expect("acts");
        assert_eq!(attribute(slots, 0, SlotAttribute::ComponentReference, 3), 2);
        assert_eq!(attribute(slots, 0, SlotAttribute::ComponentReference, 4), 0);
    });
    programs += 2;

    // `IAttrSet`, `IAttrAdd` and `IAttrSub` on a user attribute.
    with_stream(&face, &THREE, |slots| {
        let code = [
            0x01, 4, 0x33, 55, 2, 0x01, 3, 0x34, 55, 2, 0x01, 1, 0x35, 55, 2, 0x31,
        ];
        act(slots, &code, 0).expect("acts");
        assert_eq!(attribute(slots, 0, SlotAttribute::User, 2), 6);
        assert_eq!(attribute(slots, 0, SlotAttribute::User, 1), 0);
    });
    programs += 3;

    // `SetFeat`: the feature of the slot at the offset, clipped to the
    // largest value it declares.
    with_stream(&face, &THREE, |slots| {
        let code = [0x01, 9, 0x42, 0, 1, 0x01, 1, 0x42, 1, 0, 0x31];
        act(slots, &code, 0).expect("acts");
        assert_eq!(slots.feature(1, 0), 2);
        assert_eq!(slots.feature(0, 1), 1);
        assert_eq!(slots.feature(2, 0), 0);
    });
    programs += 1;

    // What an action returns: `PopRet`'s value, `RetZero`, `RetTrue`, and
    // the top of the stack where it ends without one.
    for (code, position, expected) in [
        (&[0x19, 0x01, 0xFE, 0x30][..], 0, acted(1, -2)),
        (&[0x31][..], 1, acted(1, 0)),
        (&[0x32][..], 1, acted(1, 1)),
        (&[0x01, 5][..], 0, acted(0, 5)),
        (&[][..], 2, acted(2, 0)),
    ] {
        assert_eq!(run(&THREE, code, position).0, Ok(expected), "{code:02X?}");
    }
    programs += 5;
    assert_eq!(programs, 25, "a program per case");

    // A positioning pass makes only one-to-one substitutions: an action of
    // one that inserts, deletes or copies another slot fails its check.
    with_stream(&face, &THREE, |slots| {
        for (code, opcode) in [
            (&[0x1F][..], 0x1F),
            (&[0x20][..], 0x20),
            (&[0x1E, 1][..], 0x1E),
        ] {
            assert!(matches!(
                act_in(slots, 12, code, 0, &Limits::DEFAULT),
                Err(Refusal::CodeRefused {
                    pass: 12,
                    fault: Fault::NotOneToOne(op),
                    ..
                }) if op == opcode
            ));
        }
        let one_to_one = [0x1E, 0, 0x1C, 0, 0x1D, 0, 11, 1, 0x31];
        assert!(act_in(slots, 12, &one_to_one, 0, &Limits::DEFAULT).is_ok());
    });

    // What stops an action, each named at its instruction; what it did
    // before stands.
    let stopped = |glyphs: &[(u16, u32, u32)], code: &[u8], at: u16, fault: Fault| {
        let (result, glyphs, _) = run(glyphs, code, 0);
        assert_eq!(
            result,
            Err(Refusal::CodeRefused {
                pass: 3,
                block: Block::Action(1),
                at,
                fault,
            }),
            "{code:02X?}"
        );
        glyphs
    };
    stopped(&THREE, &[0x19, 0x19, 0x19, 0x19], 3, Fault::SlotOutOfRange);
    stopped(
        &THREE,
        &[0x19, 0x19, 0x19, 0x1C, 0],
        3,
        Fault::SlotOutOfRange,
    );
    stopped(
        &[(99, 0, 0)],
        &[0x1D, 0, 11, 1],
        0,
        Fault::NoGlyphInClass(11),
    );
    stopped(
        &[(31, 0, 0)],
        &[0x1D, 0, 11, 0],
        0,
        Fault::NoGlyphInClass(0),
    );
    stopped(&THREE, &[0x21, 1, 5, 0x31], 0, Fault::SlotOutOfRange);
    stopped(&THREE, &[0x01, 9, 0x26, 2], 2, Fault::SlotOutOfRange);
    let kept = stopped(&THREE, &[0x1C, 0, 0x21, 1, 9], 2, Fault::SlotOutOfRange);
    assert_eq!(
        kept,
        vec![40, 5, 7],
        "the glyph put before the refusal stands"
    );
    // A slot's position reads as positioning resolves it: shifted up 40, it
    // reads 40, and the next instruction copies that into its `shift.x`;
    // one unshifted reads the baseline. A box from a face with no `glyf` is
    // a read the stream cannot answer.
    with_stream(&face, &THREE, |slots| {
        let code = [0x01, 40, 0x23, 21, 0x28, 19, 0, 0x23, 20, 0x31];
        assert_eq!(act(slots, &code, 1), Ok(acted(1, 0)));
        assert_eq!(attribute(slots, 1, SlotAttribute::ShiftX, 0), 40);
        assert_eq!(attribute(slots, 0, SlotAttribute::PositionY, 0), 0);
    });
    assert_eq!(
        run(&THREE, &[0x2A, 2, 0, 0, 0x23, 20], 0).0,
        Err(Refusal::GlyphBoundsUnavailable { glyph: 30 })
    );
    // A glyph attribute, and a glyph's box, are those of the glyph that was
    // in the input, whatever the action put in its place: glyph 7's 150, not
    // glyph 40's 0; and so where the glyph is read from the slot after it, or
    // was deleted.
    with_stream(&face, &THREE, |slots| {
        let code = [0x1C, 0, 0x29, 25, 0, 0x23, 20, 0x31];
        assert_eq!(act(slots, &code, 2), Ok(acted(2, 0)));
        assert_eq!(slots.glyphs(), vec![30, 5, 40]);
        assert_eq!(attribute(slots, 2, SlotAttribute::ShiftX, 0), 150);
    });
    let deleted = [0x20, 0x19, 0x29, 25, 0xFF, 0x23, 20, 0x31];
    with_stream(&face, &[(7, 0, 0), (5, 1, 1)], |slots| {
        assert_eq!(act(slots, &deleted, 0), Ok(acted(0, 0)));
        assert_eq!(slots.glyphs(), vec![5]);
        assert_eq!(attribute(slots, 0, SlotAttribute::ShiftX, 0), 150);
    });
    assert_eq!(
        run(&THREE, &[0x1C, 0, 0x2A, 2, 0, 0, 0x23, 20], 0).0,
        Err(Refusal::GlyphBoundsUnavailable { glyph: 30 })
    );

    // The vendored Dai Banna SIL's composition rule, as compiled: `e` and the
    // acute's pseudo-glyph become `é`, standing for both characters.
    let limits = Limits::DEFAULT;
    let sfnt = Sfnt::parse(DAI_BANNA).expect("Dai Banna SIL parses");
    let e = sfnt.glyph_for_char('e').expect("e");
    let composed = sfnt.glyph_for_char('\u{E9}').expect("é");
    with_stream(DAI_BANNA, &[(e, 0, 0), (413, 1, 1)], |slots| {
        let description = slots.face().description;
        let pass = description.pass(1, &limits).expect("pass 1");
        let found = pass.candidates(&slots.glyphs(), 0, &limits);
        let rule = found.candidates[0].rule;
        let features = slots.face().features.map_or(0, |f| f.len());
        let bounds = Bounds::for_pass(description, features, 1);
        let site = Site {
            pass: 1,
            block: Block::Action(rule),
        };
        let code = pass.action(rule).expect("its action");
        let program = machine::check(code, site, &bounds, &limits).expect("it checks");
        let mut budget = Budget::new(&limits);
        let result = slots.act(&program, 0, &mut budget, &limits);
        assert_eq!(result, Ok(acted(1, 0)));
        assert_eq!(slots.glyphs(), vec![composed]);
        assert_eq!(spans(slots), vec![(0, 1)]);
    });
}

/// An inserted slot takes the characters of the slot after it, or of the
/// one before it at the stream's end, until an `Assoc` gives it others; a
/// deleted slot's characters join the slot before it, or after it at the
/// start, unless an `Assoc` of its action names it; and the clusters of
/// the stream that comes out never go backwards.
#[test]
fn an_inserted_slot_takes_the_cluster_the_design_states() {
    let face = acting_face();
    // A character of two bytes in the middle.
    let three = [(30, 0, 0), (5, 1, 2), (7, 3, 3)];
    let after = |code: &[u8], position: usize| {
        with_stream(&face, &three, |slots| {
            act(slots, code, position).expect("acts");
            let clusters = slots.clusters();
            assert!(
                clusters.windows(2).all(|pair| pair[0] <= pair[1]),
                "{clusters:?}"
            );
            (spans(slots), clusters)
        })
    };
    // Inserted at the start, in the middle and at the end.
    assert_eq!(
        after(&[0x1F, 0x1C, 0, 0x31], 0),
        (vec![(0, 0), (0, 0), (1, 2), (3, 3)], vec![0, 0, 1, 3])
    );
    assert_eq!(
        after(&[0x1F, 0x1C, 0, 0x31], 1),
        (vec![(0, 0), (1, 2), (1, 2), (3, 3)], vec![0, 1, 1, 3])
    );
    assert_eq!(
        after(&[0x19, 0x19, 0x19, 0x1F, 0x1C, 0, 0x31], 0),
        (vec![(0, 0), (1, 2), (3, 3), (3, 3)], vec![0, 1, 3, 3])
    );
    // Inserted at the start and associated with the second input slot: it
    // stands before the first, so the two are one cluster.
    assert_eq!(
        after(&[0x1F, 0x1C, 0, 0x21, 1, 2, 0x31], 0),
        (vec![(1, 2), (0, 0), (1, 2), (3, 3)], vec![0, 0, 0, 3])
    );
    // Deleted, unassociated: into the slot before, or after at the start.
    assert_eq!(
        after(&[0x20, 0x19, 0x31], 1),
        (vec![(0, 2), (3, 3)], vec![0, 3])
    );
    assert_eq!(
        after(&[0x20, 0x19, 0x31], 0),
        (vec![(0, 2), (3, 3)], vec![0, 3])
    );
    // Deleted and then named by the next slot's `Assoc`, as the GDL's joiner
    // is: the slot before keeps its own.
    assert_eq!(
        after(&[0x20, 0x19, 0x21, 2, 0xFF, 0, 0x31], 1),
        (vec![(0, 0), (1, 3)], vec![0, 1])
    );
    // Two slots exchanged: the span they make is one cluster.
    assert_eq!(
        after(
            &[0x1E, 1, 0x21, 1, 1, 0x19, 0x1E, 0xFF, 0x21, 1, 0xFF, 0x31],
            0
        ),
        (vec![(1, 2), (0, 0), (3, 3)], vec![0, 0, 3])
    );
}

/// Every insertion is charged against `Limits::max_glyphs`: the one past it
/// is refused by name at its instruction, the action ends there, and what
/// it did before stands.
#[test]
fn an_insertion_past_the_glyph_ceiling_is_refused_and_named() {
    let face = acting_face();
    let ceiling = |max_glyphs: usize| Limits {
        max_glyphs,
        ..Limits::DEFAULT
    };
    with_stream(&face, &THREE, |slots| {
        let result = act_in(slots, 3, &[0x1C, 0, 0x1F, 0x31], 0, &ceiling(3));
        assert_eq!(
            result,
            Err(Refusal::CodeRefused {
                pass: 3,
                block: Block::Action(1),
                at: 2,
                fault: Fault::TooManySlots,
            })
        );
        assert_eq!(slots.glyphs(), vec![40, 5, 7]);
    });
    with_stream(&face, &THREE, |slots| {
        let result = act_in(slots, 3, &[0x1F, 0x1F, 0x31], 0, &ceiling(4));
        assert!(matches!(
            result,
            Err(Refusal::CodeRefused {
                at: 1,
                fault: Fault::TooManySlots,
                ..
            })
        ));
        assert_eq!(slots.len(), 4, "the first insertion stands");
    });
    with_stream(&face, &THREE, |slots| {
        let result = act_in(slots, 3, &[0x1F, 0x1F, 0x31], 0, &ceiling(5));
        assert_eq!(result, Ok(acted(0, 0)));
        assert_eq!(slots.len(), 5);
    });
    // A run's own ceiling leaves room for a run's worth of insertions.
    with_stream(&face, &THREE, |slots| {
        let code: Vec<u8> = std::iter::repeat_n(0x1F, 64).chain([0x31]).collect();
        assert!(act_in(slots, 3, &code, 0, &Limits::for_glyphs(3)).is_ok());
        assert_eq!(slots.len(), 67);
    });
}

/// The design's examples of acting on the stream, each a GDL rule
/// hand-compiled into the action the GTF lays out, run and counted.
#[test]
fn the_action_examples_hold() {
    let face = acting_face();
    let mut held = 0usize;
    let result = |glyphs: &[(u16, u32, u32)], code: &[u8], position: usize| {
        with_stream(&face, glyphs, |slots| {
            act(slots, code, position).expect("acts");
            (slots.glyphs(), spans(slots), slots.clusters())
        })
    };

    // The compiler documentation's `PutSubs 0 10 6`: "a", index 0 of the
    // lower vowels' class 10, becomes "A", index 0 of the upper vowels' 6.
    assert_eq!(
        result(&[(0x21, 0, 0)], &[0x1D, 0, 10, 6, 0x31], 0).0,
        vec![0x53]
    );
    held += 1;

    // GDL 4.4.1: `c(192) > clsLowTones$1 / clsVowel _` — the vowel before
    // selects the tone.
    let low_tone = [0x1D, 0xFF, 11, 1, 0x19, 0x31];
    assert_eq!(
        result(&[(31, 0, 0), (70, 1, 1)], &low_tone, 1).0,
        vec![31, 51]
    );
    held += 1;

    // GDL 4.4.2: `clsCons clsVowel1 clsVowel2 > @2 @1 @3`.
    let reorder = [
        0x1E, 1, 0x21, 1, 1, 0x19, 0x1E, 0xFF, 0x21, 1, 0xFF, 0x19, 0x1E, 0, 0x21, 1, 0, 0x19, 0x31,
    ];
    let (glyphs, spans_after, clusters) = result(&THREE, &reorder, 0);
    assert_eq!(glyphs, vec![5, 30, 7]);
    assert_eq!(spans_after, vec![(1, 1), (0, 0), (2, 2)]);
    assert_eq!(clusters, vec![0, 0, 2]);
    held += 1;

    // GDL 4.4.3: `clsCons gDepI > @2:2 @1:1` — each glyph moved with its
    // own character.
    let swap = [
        0x1E, 1, 0x21, 1, 1, 0x19, 0x1E, 0xFF, 0x21, 1, 0xFF, 0x19, 0x31,
    ];
    let (glyphs, spans_after, clusters) = result(&[(60, 0, 0), (61, 1, 1)], &swap, 0);
    assert_eq!(glyphs, vec![61, 60]);
    assert_eq!(spans_after, vec![(1, 1), (0, 0)]);
    assert_eq!(clusters, vec![0, 0]);
    held += 1;

    // GDL 4.4.4: `_ gDepI > @3 _ / _ clsConsC _` — the dependent I inserted
    // before the consonant and deleted after it, associated with itself.
    let moved = [0x1F, 0x1E, 2, 0x21, 1, 2, 0x19, 0x1B, 0x20, 0x19, 0x31];
    let (glyphs, spans_after, clusters) = result(&[(60, 0, 0), (61, 1, 1)], &moved, 0);
    assert_eq!(glyphs, vec![61, 60]);
    assert_eq!(spans_after, vec![(1, 1), (0, 0)]);
    assert_eq!(clusters, vec![0, 0]);
    held += 1;

    // GDL 4.4.4: `ZWJ clsCons > _ clsConsJoin:(2 3) / clsCons _ _` — the
    // joiner deleted into the consonant after it, the consonant before
    // keeping its own character.
    let joined = [0x20, 0x19, 0x1D, 0, 11, 1, 0x21, 2, 0xFF, 0, 0x19, 0x31];
    let (glyphs, spans_after, clusters) = result(&[(40, 0, 0), (90, 1, 3), (32, 4, 4)], &joined, 1);
    assert_eq!(glyphs, vec![40, 52]);
    assert_eq!(spans_after, vec![(0, 0), (1, 4)]);
    assert_eq!(clusters, vec![0, 1]);
    held += 1;

    // GDL 4.4.4: the Thai split vowel, `_ VSchwa > VE:4 VShort / _ clsCons
    // clsTone? _` — both parts standing for the vowel.
    let split = [
        0x1F, 0x1C, 0, 0x21, 1, 3, 0x19, 0x1B, 0x1B, 0x1C, 2, 0x19, 0x31,
    ];
    let (glyphs, spans_after, clusters) = result(&[(60, 0, 0), (61, 1, 1), (62, 2, 2)], &split, 0);
    assert_eq!(glyphs, vec![40, 60, 61, 202]);
    assert_eq!(spans_after, vec![(2, 2), (0, 0), (1, 1), (2, 2)]);
    assert_eq!(clusters, vec![0, 0, 0, 0]);
    held += 1;

    // GDL 4.4.5: `Co ZWJ Ce > Coe:(1 2 3){component{o.reference = @1;
    // e.ref = @3}} _ _` — one ligature for the three, its first component
    // itself and its last a slot it deleted.
    let ligature = [
        0x1C, 0, 0x21, 3, 0, 1, 2, 0x01, 0, 0x27, 15, 0, 0x01, 2, 0x27, 15, 1, 0x19, 0x20, 0x19,
        0x20, 0x19, 0x31,
    ];
    with_stream(&face, &[(63, 0, 0), (64, 1, 3), (65, 4, 4)], |slots| {
        assert_eq!(act(slots, &ligature, 0), Ok(acted(1, 0)));
        assert_eq!(slots.glyphs(), vec![40]);
        assert_eq!(spans(slots), vec![(0, 4)]);
        assert_eq!(attribute(slots, 0, SlotAttribute::ComponentReference, 0), 0);
        assert_eq!(attribute(slots, 0, SlotAttribute::ComponentReference, 1), 0);
    });
    held += 1;

    // GDL 6.3: `clsToneMark gRaiseMark > @1 { raiseFlag = true } _` in the
    // substitution table, and `clsToneMark { shift.y = 100m } / _ {
    // raiseFlag == true }` in the positioning table: the flag, `user1`, set
    // by one pass and read by a later one.
    with_stream(&face, &[(66, 0, 0), (67, 1, 1)], |slots| {
        let raise = [0x1E, 0, 0x01, 1, 0x33, 55, 0, 0x19, 0x20, 0x19, 0x31];
        act(slots, &raise, 0).expect("the substitution acts");
        assert_eq!(slots.glyphs(), vec![66]);
        let features = slots.face().features.map_or(0, |f| f.len());
        let bounds = Bounds::for_pass(slots.face().description, features, 12);
        let site = Site {
            pass: 12,
            block: Block::Constraint(0),
        };
        let test = [0x22, 0, 7, 0x2E, 55, 0, 0, 0x01, 1, 0x13, 0x30];
        let program = machine::check(&test, site, &bounds, &Limits::DEFAULT).expect("checks");
        let mut budget = Budget::new(&Limits::DEFAULT);
        let frame = Frame {
            position: 0,
            under_test: Some(0),
        };
        assert!(machine::holds(&program, &*slots, frame, &mut budget).expect("runs"));
        let shift = [0x1E, 0, 0x01, 100, 0x23, 21, 0x19, 0x31];
        act_in(slots, 12, &shift, 0, &Limits::DEFAULT).expect("the positioning acts");
        assert_eq!(attribute(slots, 0, SlotAttribute::ShiftY, 0), 100);
    });
    held += 1;

    assert_eq!(held, 9, "the action examples the design counts");
}

/// A slot's collision and sequence defaults are its glyph's attributes from
/// `attCollisions` on, in the order the design reads off Awami Nastaliq: its
/// upper nuqtas' glyph-table `collision { margin = STDMARGIN; marginweight =
/// STDMARGINWT }` and `sequence { class = ORDER_UNUQTAS; order =
/// ORDER_LEFTDOWN; … }` read 150, 400, 1, 0 and 1 in a slot no rule touched.
#[test]
fn a_slot_takes_its_collision_defaults_from_its_glyph() {
    let limits = Limits::DEFAULT;
    let sfnt = Sfnt::parse(AWAMI).expect("Awami Nastaliq parses");
    let tables = Tables::parse(&sfnt, &limits).expect("a description");
    let silf = graphite::Silf::parse(tables.silf()).expect("its Silf reads");
    let description = silf.description(0).expect("its description");
    assert_eq!(description.attr_collisions, 4);
    assert_ne!(description.flags & 0x20, 0, "a collision pass");
    let attributes = tables
        .attributes(&limits)
        .expect("Gloc and Glat")
        .expect("readable");
    let base = 4u16;
    let upper = (0..u16::try_from(attributes.glyph_count()).expect("a face's glyphs"))
        .find(|glyph| {
            let at = |offset: u16| attributes.attribute(*glyph, base + offset);
            at(5) == Some(150) && at(6) == Some(400) && at(7) == Some(1) && at(9) == Some(1)
        })
        .expect("an upper nuqta");
    let features = tables.features().map(|read| read.expect("its Feat reads"));
    let values = features.as_ref().map_or_else(Vec::new, |features| {
        FeatureValues::defaults(features).as_slice().to_vec()
    });
    let source = Source {
        sfnt: &sfnt,
        attributes: Some(&attributes),
        description: &description,
        features: features.as_ref(),
    };
    let slots = Slots::new(source, &[(upper, 0, 1)], &values);
    let read = |attribute| attribute_of(&slots, attribute);
    assert_eq!(read(SlotAttribute::CollisionMargin), 150);
    assert_eq!(read(SlotAttribute::CollisionMarginWeight), 400);
    assert_eq!(read(SlotAttribute::SequenceClass), 1);
    assert_eq!(read(SlotAttribute::SequenceProxClass), 0);
    assert_eq!(read(SlotAttribute::SequenceOrder), 1);
    for limit in [
        SlotAttribute::CollisionMinX,
        SlotAttribute::CollisionMinY,
        SlotAttribute::CollisionMaxX,
        SlotAttribute::CollisionMaxY,
    ] {
        assert_eq!(read(limit), 0, "no glyph table sets {limit:?}");
    }
    let advance = i32::from(sfnt.advance(upper).expect("an advance"));
    assert_eq!(read(SlotAttribute::AdvanceX), advance);
}

/// `attribute` of slot 0.
fn attribute_of(slots: &Slots<'_>, attribute: SlotAttribute) -> i32 {
    slots
        .slot_attribute(0, attribute, 0)
        .expect("the stream answers")
}

// --- passes running (FT-07d.9) -------------------------------------------
//
// `compile` turns rules as a test states them — each slot's glyphs, how
// many slots come before the scan position, and the code — into the pass
// the GTF lays out: a machine found by subset construction over the rules,
// each padded at its front with `ANY` to the longest pre-context, as the
// compiler documentation says the compiler pads them, its states in the
// GTF's order (transitional ones that do not accept, transitional ones that
// do, final ones), each glyph below the face's count its own column, and
// each rule's sort key its length. The GDL examples are stated as such rules
// beside the GDL they compile, and run through `pass::substitute` or
// `pass::run_passes` on the stream the example names.

use tinker_pdf_shape::graphite::pass;

/// Runs `test` over a stream of `glyphs`, glyph `n` of it standing for
/// character `n`, of the face `bytes`, its features `features` or, where
/// none are given, their defaults.
fn passing<R>(
    bytes: &[u8],
    glyphs: &[u16],
    features: Option<&[i16]>,
    test: impl FnOnce(&mut Slots<'_>) -> R,
) -> R {
    let limits = Limits::DEFAULT;
    let sfnt = Sfnt::parse(bytes).expect("the face parses");
    let tables = Tables::parse(&sfnt, &limits).expect("a description");
    let silf = graphite::Silf::parse(tables.silf()).expect("its Silf reads");
    let description = silf.description(0).expect("its description");
    let attributes = tables
        .attributes(&limits)
        .map(|read| read.expect("its attributes read"));
    let feat = tables.features().map(|read| read.expect("its Feat reads"));
    let values = match features {
        Some(values) => values.to_vec(),
        None => feat.as_ref().map_or_else(Vec::new, |feat| {
            FeatureValues::defaults(feat).as_slice().to_vec()
        }),
    };
    let source = Source {
        sfnt: &sfnt,
        attributes: attributes.as_ref(),
        description: &description,
        features: feat.as_ref(),
    };
    let stream: Vec<(u16, u32, u32)> = glyphs
        .iter()
        .enumerate()
        .map(|(at, glyph)| {
            let at = u32::try_from(at).expect("a short run");
            (*glyph, at, at)
        })
        .collect();
    let mut slots = Slots::new(source, &stream, &values);
    test(&mut slots)
}

/// What the substitution stage of the face `bytes` makes of `glyphs`: its
/// glyphs, its clusters and what it refused.
fn substituted(
    bytes: &[u8],
    glyphs: &[u16],
    right_to_left: bool,
    features: Option<&[i16]>,
) -> (Vec<u16>, Vec<u32>, Vec<Refusal>) {
    passing(bytes, glyphs, features, |slots| {
        let limits = Limits::DEFAULT;
        let mut budget = Budget::new(&limits);
        let refusals = pass::substitute(slots, right_to_left, &limits, &mut budget);
        (slots.glyphs(), slots.clusters(), refusals)
    })
}

/// `_ {user1 == value}` at `offset`: a `ContextItem` block reading user
/// attribute 0.
fn alt_is(offset: u8, value: u8) -> Vec<u8> {
    vec![0x22, offset, 7, 0x2E, 55, 0, 0, 0x01, value, 0x13]
}

/// The GDL's substitution examples, each its rules compiled into a pass and
/// run over the stream it names; the outputs are the GDL's own, counted.
#[test]
fn substitution_passes_reproduce_the_specifications_examples() {
    let mut held = 0usize;
    let one_pass = |rules: &[RuleSpec], glyphs: u16, linear: &[Vec<u16>], loops: u8, backup: u8| {
        let pass = compile(rules, glyphs, loops, backup);
        let description = passing_description(vec![pass], linear, &[], 4);
        passing_face(glyphs, 4, description, &[], None)
    };

    // 4.1.1: `X > Y / A _ A` over `A X A X A X A` — "the output we might
    // expect (A Y A Y A Y A)", the final A of each match rescanned. A 1, X
    // 2, Y 3.
    let face = one_pass(&[put_rule(1, &[&[1], &[2], &[1]], 0)], 8, &[vec![3]], 5, 0);
    let (glyphs, ..) = substituted(&face, &[1, 2, 1, 2, 1, 2, 1], false, None);
    assert_eq!(glyphs, vec![1, 3, 1, 3, 1, 3, 1]);
    held += 1;

    // 4.1.7.1: `B > Y / W A? _ C` — two rules, with the A and without — and
    // `C > D / B _ E`: "WABC" gives "WAYC", and "WBCE" gives "WYCE", the
    // shorter B rule as long as the C rule and earlier in the file. W 1, A
    // 2, B 3, C 4, E 5; Y 6, D 7.
    let rules = [
        put_rule(2, &[&[1], &[2], &[3], &[4]], 0),
        put_rule(1, &[&[1], &[3], &[4]], 0),
        put_rule(1, &[&[3], &[4], &[5]], 1),
    ];
    let face = one_pass(&rules, 8, &[vec![6], vec![7]], 5, 0);
    assert_eq!(
        substituted(&face, &[1, 2, 3, 4], false, None).0,
        vec![1, 2, 6, 4]
    );
    held += 1;
    assert_eq!(
        substituted(&face, &[1, 3, 4, 5], false, None).0,
        vec![1, 6, 4, 5]
    );
    held += 1;

    // 4.1.7.2: `A > B / W _` and `A > C / _ X Y` over "WAXY": "the output
    // would be WCXY", the second rule's longer context winning. W 1, A 2, X
    // 3, Y 4; B 5, C 6.
    let rules = [
        put_rule(1, &[&[1], &[2]], 0),
        put_rule(0, &[&[2], &[3], &[4]], 1),
    ];
    let face = one_pass(&rules, 8, &[vec![5], vec![6]], 5, 0);
    assert_eq!(
        substituted(&face, &[1, 2, 3, 4], false, None).0,
        vec![1, 6, 3, 4]
    );
    held += 1;

    // 5.1, the example file's two substitution passes. Dotted i 10-12,
    // dotless 13-15; tones 20-24 and upper modifiers 25-28, together the
    // upper diacritics; level pitches 30-34 and contours 35-40; the digits
    // 1-5 41-45, the hyphen 46, the raising pseudo-glyph 50; their raised
    // forms 61-66. Linear classes: 0 dotless, 1 level numbers, 2 and 3 a
    // contour's first and second numbers ("133551", "515133"), 4 the
    // raise, 5 the hyphen, 6 the raised forms; lookup classes 7 dotted, 8
    // level, 9 contour, 10 what can be raised.
    let tones: Vec<u16> = (20..=24).collect();
    let modifiers: Vec<u16> = (25..=28).collect();
    let diacritics: Vec<u16> = (20..=28).collect();
    let pitch_number = vec![0x2B, 0, 0, 0x01, 1, 0x13, 0x30];
    let first = vec![
        // clsDottedI > clsDotlessI / _ clsUDia;
        RuleSpec {
            slots: vec![vec![10, 11, 12], diacritics.clone()],
            action: vec![0x1D, 0, 7, 0, 0x19, 0x31],
            ..RuleSpec::default()
        },
        // clsTone clsUMod > @2 @1;
        RuleSpec {
            slots: vec![tones, modifiers],
            action: vec![
                0x1E, 1, 0x21, 1, 1, 0x19, 0x1E, 0xFF, 0x21, 1, 0xFF, 0x19, 0x31,
            ],
            ..RuleSpec::default()
        },
        // if (fPitchNum == numbers) cls1Pitch _ > cls1Num gRaise;
        RuleSpec {
            slots: vec![(30..=34).collect()],
            constraint: pitch_number.clone(),
            action: vec![0x1D, 0, 8, 1, 0x19, 0x1F, 0x1C, 4, 0x19, 0x31],
            ..RuleSpec::default()
        },
        // cls2Pitch _ _ _ _ _ > cls2Num1 gRaise C("-") gRaise cls2Num2$1 gRaise;
        RuleSpec {
            slots: vec![(35..=40).collect()],
            constraint: pitch_number,
            action: vec![
                0x1D, 0, 9, 2, 0x19, 0x1F, 0x1C, 4, 0x19, 0x1F, 0x1C, 5, 0x19, 0x1F, 0x1C, 4, 0x19,
                0x1F, 0x1D, 0, 9, 3, 0x19, 0x1F, 0x1C, 4, 0x19, 0x31,
            ],
            ..RuleSpec::default()
        },
    ];
    // clsRaise gRaise > clsRaised _;
    let second = vec![RuleSpec {
        slots: vec![(41..=46).collect(), vec![50]],
        action: vec![0x1D, 0, 10, 6, 0x19, 0x20, 0x19, 0x31],
        ..RuleSpec::default()
    }];
    let linear = [
        vec![13, 14, 15],
        vec![41, 42, 43, 44, 45],
        vec![41, 43, 43, 45, 45, 41],
        vec![45, 41, 45, 41, 43, 43],
        vec![50],
        vec![46],
        vec![61, 62, 63, 64, 65, 66],
    ];
    let lookups = [
        vec![(10, 0), (11, 1), (12, 2)],
        (30..=34).zip(0..).collect::<Vec<(u16, u16)>>(),
        (35..=40).zip(0..).collect::<Vec<(u16, u16)>>(),
        (41..=46).zip(0..).collect::<Vec<(u16, u16)>>(),
    ];
    let description = passing_description(
        vec![compile(&first, 70, 5, 0), compile(&second, 70, 5, 0)],
        &linear,
        &lookups,
        4,
    );
    let feat = feat_table(&[(64_000, 0x8000, &[0, 1])]);
    let face = passing_face(70, 4, description, &[], Some(feat));
    let numbers: &[i16] = &[1];
    let letters: &[i16] = &[0];
    // The dotless i: before an upper diacritic, and not before anything else.
    assert_eq!(substituted(&face, &[10, 20], false, None).0, vec![13, 20]);
    assert_eq!(substituted(&face, &[11, 41], false, None).0, vec![11, 41]);
    held += 1;
    // A tone and a modifier exchanged, one cluster.
    let (glyphs, clusters, _) = substituted(&face, &[21, 26], false, None);
    assert_eq!((glyphs, clusters), (vec![26, 21], vec![0, 0]));
    held += 1;
    // Pitch letters as numbers, under the feature only: the first pass
    // alone, a level pitch one number and a contour three, each marked.
    let first_pass = |glyphs: &[u16], features: &[i16]| {
        passing(&face, glyphs, Some(features), |slots| {
            let limits = Limits::DEFAULT;
            let mut budget = Budget::new(&limits);
            let mut refusals = Vec::new();
            pass::run_passes(slots, 0..1, &limits, &mut budget, &mut refusals);
            assert!(refusals.is_empty(), "{refusals:?}");
            slots.glyphs()
        })
    };
    assert_eq!(first_pass(&[30], numbers), vec![41, 50]);
    assert_eq!(first_pass(&[36], numbers), vec![43, 50, 46, 50, 41, 50]);
    assert_eq!(first_pass(&[36], letters), vec![36]);
    held += 1;
    // Raised glyphs: the second pass makes each marked one its raised form,
    // the mark gone, all of them the pitch letter's one character.
    let (glyphs, clusters, refusals) = substituted(&face, &[36], false, Some(numbers));
    assert_eq!(glyphs, vec![63, 66, 61]);
    assert_eq!(clusters, vec![0, 0, 0]);
    assert!(refusals.is_empty(), "{refusals:?}");
    assert_eq!(substituted(&face, &[30], false, Some(numbers)).0, vec![61]);
    held += 1;

    // 6.4.1: the chain of A alternating A1 and A2, its last A2, found by
    // running to the chain's end and backing up over it, `MaxRuleLoop = 20;
    // MaxBackup = 10`, `Alt` user attribute 0. A 1, A1 2, A2 3; 9 any other.
    let mark =
        |value: u8, back: u8| vec![0x1E, 0, 0x01, value, 0x33, 55, 0, 0x19, 0x01, back, 0x30];
    let both = |first: u8, second: u8| {
        let mut code = alt_is(0, first);
        code.extend(alt_is(1, second));
        code.extend([0x10, 0x30]);
        code
    };
    let single = |offset: u8, value: u8| {
        let mut code = alt_is(offset, value);
        code.push(0x30);
        code
    };
    let chain = [
        // gA > @ / _ gA {Alt == 0};
        RuleSpec {
            slots: vec![vec![1], vec![1]],
            constraint: single(1, 0),
            action: vec![0x1E, 0, 0x19, 0x31],
            ..RuleSpec::default()
        },
        // gA > @ {Alt = 2} / ^ ANY _ {Alt == 0};
        RuleSpec {
            pre: 1,
            slots: vec![vec![], vec![1]],
            constraint: single(0, 0),
            action: mark(2, 0xFE),
        },
        // gA > @ {Alt = 2} / ^ ANY _ {Alt == 0} gA {Alt == 1};
        RuleSpec {
            pre: 1,
            slots: vec![vec![], vec![1], vec![1]],
            constraint: both(0, 1),
            action: mark(2, 0xFE),
        },
        // gA > @ {Alt = 1} / ^ ANY _ {Alt == 0} gA {Alt == 2};
        RuleSpec {
            pre: 1,
            slots: vec![vec![], vec![1], vec![1]],
            constraint: both(0, 2),
            action: mark(1, 0xFE),
        },
        // gA > @ {Alt = 2} / ^ _ {Alt == 0} gA {Alt == 1};
        RuleSpec {
            slots: vec![vec![1], vec![1]],
            constraint: both(0, 1),
            action: mark(2, 0xFF),
            ..RuleSpec::default()
        },
        // gA > @ {Alt = 1} / ^ _ {Alt == 0} gA {Alt == 2};
        RuleSpec {
            slots: vec![vec![1], vec![1]],
            constraint: both(0, 2),
            action: mark(1, 0xFF),
            ..RuleSpec::default()
        },
        // gA > gA1 / _ {Alt == 1};
        RuleSpec {
            slots: vec![vec![1]],
            constraint: single(0, 1),
            action: vec![0x1C, 0, 0x19, 0x31],
            ..RuleSpec::default()
        },
        // gA > gA2 / _ {Alt == 2};
        RuleSpec {
            slots: vec![vec![1]],
            constraint: single(0, 2),
            action: vec![0x1C, 1, 0x19, 0x31],
            ..RuleSpec::default()
        },
    ];
    let face = one_pass(&chain, 10, &[vec![2], vec![3]], 20, 10);
    assert_eq!(
        substituted(&face, &[9, 1, 1, 1, 1], false, None).0,
        vec![9, 2, 3, 2, 3]
    );
    assert_eq!(
        substituted(&face, &[9, 1, 1, 1], false, None).0,
        vec![9, 3, 2, 3]
    );
    assert_eq!(
        substituted(&face, &[1, 1, 1, 1], false, None).0,
        vec![2, 3, 2, 3]
    );
    // Under `MaxBackup = 0` the chain cannot be backed over: the position
    // is left where it stood, and only the last A changes.
    let stuck = one_pass(&chain, 10, &[vec![2], vec![3]], 20, 0);
    assert_eq!(
        substituted(&stuck, &[1, 1, 1, 1], false, None).0,
        vec![1, 1, 1, 3]
    );
    held += 1;

    assert_eq!(held, 9, "the substitution examples the design counts");
}

/// A rule whose action leaves the pointer where it found it fires
/// `maxRuleLoop` times at each position, and then the position is moved on;
/// a `maxRuleLoop` of 0 lets it fire once; and a pass that would fire past
/// the run's budget stops, named once.
#[test]
fn a_rule_that_never_moves_the_pointer_stops_at_the_loop_ceiling() {
    // A user attribute counts the firings: `A {user1 += 1}`, returning 0
    // with no `Next`.
    let rule = RuleSpec {
        slots: vec![vec![1]],
        action: vec![0x01, 1, 0x34, 55, 0, 0x31],
        ..RuleSpec::default()
    };
    let counts = |loops: u8, limits: &Limits| {
        let pass = compile(std::slice::from_ref(&rule), 4, loops, 0);
        let description = passing_description(vec![pass], &[vec![2]], &[], 4);
        let face = passing_face(4, 4, description, &[], None);
        passing(&face, &[1, 1, 1], None, |slots| {
            let mut budget = Budget::new(limits);
            let refusals = pass::substitute(slots, false, limits, &mut budget);
            let fired: Vec<i32> = (0..slots.len())
                .map(|at| {
                    slots
                        .slot_attribute(at, SlotAttribute::User, 0)
                        .expect("answers")
                })
                .collect();
            (fired, refusals)
        })
    };
    assert_eq!(counts(3, &Limits::DEFAULT), (vec![3, 3, 3], vec![]));
    assert_eq!(counts(0, &Limits::DEFAULT), (vec![1, 1, 1], vec![]));
    assert_eq!(counts(255, &Limits::DEFAULT), (vec![255, 255, 255], vec![]));
    // Three instructions a firing: a budget of thirty stops the pass part
    // way through its first slot, and says so once.
    let tight = Limits {
        max_instructions: 30,
        ..Limits::DEFAULT
    };
    let (fired, refusals) = counts(255, &tight);
    assert_eq!(fired, vec![10, 0, 0]);
    assert_eq!(refusals, vec![Refusal::TooManyInstructions]);
}

/// What decides whether a pass and its rules run: a pass constraint that is
/// false skips the pass, and one refused is named and skips it; a rule
/// whose constraint or action fails its check never fires, and the next
/// candidate is tried; an action refused as it runs is named, what it did
/// stands, and the position moves on.
#[test]
fn a_pass_runs_only_what_its_code_allows() {
    let ligature = |action: Vec<u8>, constraint: Vec<u8>| RuleSpec {
        slots: vec![vec![1], vec![2]],
        constraint,
        action,
        ..RuleSpec::default()
    };
    let join = vec![0x1C, 0, 0x21, 2, 0, 1, 0x19, 0x20, 0x19, 0x31];
    let face_of = |rules: &[RuleSpec], pass_constraint: Vec<u8>| {
        let mut pass = compile(rules, 8, 5, 0);
        pass.pass_constraint = pass_constraint;
        let description = passing_description(vec![pass], &[vec![3], vec![4]], &[], 4);
        passing_face(
            8,
            4,
            description,
            &[],
            Some(feat_table(&[(7, 0x8000, &[0, 1])])),
        )
    };
    let run = |face: &[u8], features: &[i16]| substituted(face, &[1, 2], false, Some(features));
    // The pass constraint `feature 0 == 1`: false skips the pass.
    let gated = face_of(
        &[ligature(join.clone(), vec![])],
        vec![0x2B, 0, 0, 0x01, 1, 0x13, 0x30],
    );
    assert_eq!(run(&gated, &[1]).0, vec![3]);
    assert_eq!(run(&gated, &[0]).0, vec![1, 2]);
    // A pass constraint that fails its check skips the pass, named.
    let broken = face_of(&[ligature(join.clone(), vec![])], vec![0x43]);
    let (glyphs, _, refusals) = run(&broken, &[1]);
    assert_eq!(glyphs, vec![1, 2]);
    assert_eq!(
        refusals,
        vec![Refusal::CodeRefused {
            pass: 0,
            block: Block::PassConstraint,
            at: 0,
            fault: Fault::IllegalOpcode(0x43),
        }]
    );
    // The longer rule's constraint fails its check: it never fires, and the
    // shorter rule after it does.
    let mut rules = vec![ligature(join.clone(), vec![0x06, 0x30])];
    rules.push(RuleSpec {
        slots: vec![vec![1]],
        action: vec![0x1C, 1, 0x19, 0x31],
        ..RuleSpec::default()
    });
    let (glyphs, _, refusals) = run(&face_of(&rules, vec![]), &[0]);
    assert_eq!(glyphs, vec![4, 2]);
    assert!(matches!(
        refusals.as_slice(),
        [Refusal::CodeRefused {
            block: Block::Constraint(0),
            fault: Fault::StackUnderflow,
            ..
        }]
    ));
    // An action that fails its check, likewise.
    rules[0] = ligature(vec![0x1A, 1], vec![]);
    let (glyphs, _, refusals) = run(&face_of(&rules, vec![]), &[0]);
    assert_eq!(glyphs, vec![4, 2]);
    assert!(matches!(
        refusals.as_slice(),
        [Refusal::CodeRefused {
            block: Block::Action(0),
            fault: Fault::Unimplemented(0x1A),
            ..
        }]
    ));
    // An action refused as it runs: its `PutGlyph` stands, it is named, and
    // the position moves on.
    rules[0] = ligature(vec![0x1C, 0, 0x21, 1, 9, 0x31], vec![]);
    let (glyphs, _, refusals) = run(&face_of(&rules, vec![]), &[0]);
    assert_eq!(glyphs, vec![3, 2]);
    assert!(matches!(
        refusals.as_slice(),
        [Refusal::CodeRefused {
            block: Block::Action(0),
            fault: Fault::SlotOutOfRange,
            ..
        }]
    ));
}

/// A run at an odd level is passed in logical order, as every run is, so a
/// rule matches the order the text is stored in; a reversed pass sees it
/// turned end to end and turns it back; and a description with a bidi pass
/// and a `Silf` of 4 or later mirrors each glyph of an odd-level run before
/// the pass it names, one without either mirroring nothing. The GDL's
/// examples, counted.
#[test]
fn a_right_to_left_run_is_passed_in_the_order_the_design_states() {
    let mut held = 0usize;
    // `A B > AB:(1 2) _`, a ligature a rule finds only in the order A, B.
    let ligature = |first: u16, second: u16| RuleSpec {
        slots: vec![vec![first], vec![second]],
        action: vec![0x1C, 0, 0x21, 2, 0, 1, 0x19, 0x20, 0x19, 0x31],
        ..RuleSpec::default()
    };
    let face_of = |rules: &[RuleSpec], flags: u8, joined: u16, bidi: u8, major: u32| {
        let mut pass = compile(rules, 32, 5, 0);
        pass.flags = flags;
        let mut description = passing_description(vec![pass], &[vec![joined]], &[], major);
        description.order[3] = bidi;
        // Glyph attribute 3, the description's mirroring attribute: the
        // parentheses 20 and 21 each other's mirror.
        let maps = vec![BTreeMap::new(); 20]
            .into_iter()
            .chain([BTreeMap::from([(3, 21)]), BTreeMap::from([(3, 20)])])
            .collect::<Vec<_>>();
        passing_face(32, major, description, &maps, None)
    };
    // A 1, B 2; AB 3, BA 4.
    let forward = face_of(&[ligature(1, 2)], 0, 3, 255, 4);
    assert_eq!(substituted(&forward, &[1, 2], true, None).0, vec![3]);
    assert_eq!(substituted(&forward, &[1, 2], false, None).0, vec![3]);
    // A reversed pass sees B, A: the rule for A, B does not match, the rule
    // for B, A does, and the stream is turned back after.
    let reversed = face_of(&[ligature(1, 2)], 0x20, 3, 255, 4);
    assert_eq!(substituted(&reversed, &[1, 2], true, None).0, vec![1, 2]);
    let backwards = face_of(&[ligature(2, 1)], 0x20, 4, 255, 4);
    let (glyphs, clusters, _) = substituted(&backwards, &[1, 2, 5], true, None);
    assert_eq!((glyphs, clusters), (vec![4, 5], vec![0, 2]));

    // GDL 4.1.4.2: "ABC 123 DEF" in a right-to-left system is three runs
    // here, at levels 1, 2 and 1, each passed in logical order — so each
    // run's rule over its stored order fires — and the consumer's per-line
    // reorder draws "FED 123 CBA". A, B, C 1-3; 1, 2, 3 6-8; D, E, F 11-13;
    // each run's ligature 30.
    let triple = |a: u16, b: u16, c: u16| RuleSpec {
        slots: vec![vec![a], vec![b], vec![c]],
        action: vec![
            0x1C, 0, 0x21, 3, 0, 1, 2, 0x19, 0x20, 0x19, 0x20, 0x19, 0x31,
        ],
        ..RuleSpec::default()
    };
    let runs = face_of(
        &[triple(1, 2, 3), triple(6, 7, 8), triple(11, 12, 13)],
        0,
        30,
        255,
        4,
    );
    for (glyphs, odd) in [([1, 2, 3], true), ([6, 7, 8], false), ([11, 12, 13], true)] {
        assert_eq!(
            substituted(&runs, &glyphs, odd, None).0,
            vec![30],
            "{glyphs:?}"
        );
    }
    held += 1;

    // GDL 6.6: a parenthesis at an odd level takes its mirror, before the
    // pass after the bidi pass; at an even level, without a bidi pass, and
    // in a `Silf` before 4, it does not.
    let mirrored = face_of(&[ligature(1, 2)], 0, 3, 0, 4);
    assert_eq!(
        substituted(&mirrored, &[20, 1, 2, 21], true, None).0,
        vec![21, 3, 20]
    );
    assert_eq!(
        substituted(&mirrored, &[20, 1, 2, 21], false, None).0,
        vec![20, 3, 21]
    );
    let no_bidi = face_of(&[ligature(1, 2)], 0, 3, 255, 4);
    assert_eq!(
        substituted(&no_bidi, &[20, 1, 2, 21], true, None).0,
        vec![20, 3, 21]
    );
    let early = face_of(&[ligature(1, 2)], 0, 3, 0, 3);
    assert_eq!(
        substituted(&early, &[20, 1, 2, 21], true, None).0,
        vec![20, 3, 21]
    );
    // The bidi pass placed past the substitution passes mirrors at the
    // stage's end.
    let late = face_of(&[ligature(1, 2)], 0, 3, 10, 4);
    assert_eq!(
        substituted(&late, &[20, 1, 2, 21], true, None).0,
        vec![21, 3, 20]
    );
    held += 1;

    assert_eq!(held, 2, "the bidi examples the design counts");
}

/// The vendored Dai Banna SIL's two passes run whole: its line-break pass
/// gives the consonant after a prevowel its break weight, and its
/// substitution pass composes `e` and the acute's pseudo-glyph into `é`.
#[test]
fn the_vendored_faces_passes_run() {
    let sfnt = Sfnt::parse(DAI_BANNA).expect("Dai Banna SIL parses");
    let glyph = |c: char| sfnt.glyph_for_char(c).expect("a glyph");
    let (e, composed) = (glyph('e'), glyph('\u{E9}'));
    let (prevowel, consonant) = (glyph('\u{19B6}'), glyph('\u{1982}'));
    passing(DAI_BANNA, &[e, 413, prevowel, consonant], None, |slots| {
        let limits = Limits::DEFAULT;
        let mut budget = Budget::new(&limits);
        let refusals = pass::substitute(slots, false, &limits, &mut budget);
        assert!(refusals.is_empty(), "{refusals:?}");
        assert_eq!(slots.glyphs(), vec![composed, prevowel, consonant]);
        assert_eq!(slots.clusters(), vec![0, 2, 3]);
        assert_eq!(
            slots.slot_attribute(2, SlotAttribute::BreakWeight, 0),
            Ok(-30)
        );
    });
}

// --- positioning (FT-07d.10) ---------------------------------------------
//
// `placing_face` is a face built for positioning: glyphs of stated advances
// and box tops, the points rules attach them by as glyph attributes, and
// positioning passes compiled from rules as `compile` compiles them. Each
// run is taken through the substitution and positioning stages and
// `position::place`, and what comes out is the run as the crate hands it on:
// one glyph a slot in logical order, its advance and its offset from the
// pen, a right-to-left run drawn by walking its glyphs backwards.

use tinker_pdf_shape::graphite::position;

/// The glyph attributes the positioning tests' points are: the point on the
/// glyph attached to (`at`), the point on the glyph attached (`with`), a
/// second point on the glyph attached to, a diacritic's height and an
/// overhang.
const AT: u8 = 10;
const WITH: u8 = 12;
const SECOND: u8 = 14;
const HEIGHT: u8 = 16;
const OVERHANG: u8 = 17;

/// The same face with a `glyf` and short `loca` giving each glyph the box
/// `(0, 0, 100, top)`, its top the one `tops` gives it or 0.
fn with_boxes(face: Face, tops: &[(u16, i16)]) -> Face {
    let mut glyf: Vec<u8> = Vec::new();
    let mut loca: Vec<u8> = Vec::new();
    for glyph in 0..face.advances.len() {
        loca.extend(u16::try_from(glyf.len() / 2).expect("short").to_be_bytes());
        let top = tops
            .iter()
            .find(|(g, _)| usize::from(*g) == glyph)
            .map_or(0, |(_, top)| *top);
        for value in [0i16, 0, 0, 100, top] {
            glyf.extend(value.to_be_bytes());
        }
    }
    loca.extend(u16::try_from(glyf.len() / 2).expect("short").to_be_bytes());
    face.with(b"glyf", glyf).with(b"loca", loca)
}

/// A face of 64 glyphs: each glyph `500 + n` wide unless `advances` says
/// otherwise, its box top from `tops`, its attributes from `attributes`,
/// and a `Silf` 4 description of `passes`, every one a positioning pass, its
/// classes `linear`, three user attributes.
fn placing_face(
    advances: &[(u16, u16)],
    tops: &[(u16, i16)],
    attributes: &[(u16, &[(u16, i16)])],
    passes: Vec<PassSpec>,
    linear: &[Vec<u16>],
) -> Vec<u8> {
    let mut description = passing_description(passes, linear, &[], 4);
    description.order = [0, 0, 0, 255];
    description.user_attributes = 3;
    let silf = silf_table(4, &[description]);
    let mut maps = vec![BTreeMap::new(); 64];
    for (glyph, values) in attributes {
        maps[usize::from(*glyph)] = values.iter().copied().collect();
    }
    let index = Index {
        long: false,
        names: false,
    };
    let (glat, gloc) = glat_and_gloc(GlatVersion::Two, &maps, &[], index, 8);
    let mut face = Face::new(64, &[]);
    for (glyph, advance) in advances {
        face.advances[usize::from(*glyph)] = *advance;
    }
    let face = face
        .with(b"Silf", silf)
        .with(b"Glat", glat)
        .with(b"Gloc", gloc);
    with_boxes(face, tops).build()
}

/// What the face `bytes` makes of `glyphs`, glyph `n` standing for
/// character `n`: its two stages run and the run placed; what was refused;
/// and each slot's three user attributes after the passes.
fn placed(
    bytes: &[u8],
    glyphs: &[u16],
    right_to_left: bool,
    limits: &Limits,
) -> (Vec<ShapedGlyph>, Vec<Refusal>, Vec<[i32; 3]>) {
    let sfnt = Sfnt::parse(bytes).expect("the face parses");
    let tables = Tables::parse(&sfnt, limits).expect("a description");
    let silf = graphite::Silf::parse(tables.silf()).expect("its Silf reads");
    let description = silf.description(0).expect("its description");
    let attributes = tables
        .attributes(limits)
        .map(|read| read.expect("its attributes read"));
    let source = Source {
        sfnt: &sfnt,
        attributes: attributes.as_ref(),
        description: &description,
        features: None,
    };
    let stream: Vec<(u16, u32, u32)> = glyphs
        .iter()
        .enumerate()
        .map(|(at, glyph)| {
            let at = u32::try_from(at).expect("a short run");
            (*glyph, at, at)
        })
        .collect();
    let mut slots = Slots::new(source, &stream, &[]).with_limits(limits);
    let mut budget = Budget::new(limits);
    let mut refusals = pass::substitute(&mut slots, right_to_left, limits, &mut budget);
    refusals.extend(pass::position(
        &mut slots,
        right_to_left,
        limits,
        &mut budget,
    ));
    let users = (0..slots.len())
        .map(|at| {
            [0u8, 1, 2].map(|index| {
                slots
                    .slot_attribute(at, SlotAttribute::User, index)
                    .expect("answers")
            })
        })
        .collect();
    let (glyphs, cut) = position::place(&slots, right_to_left);
    refusals.extend(cut);
    (glyphs, refusals, users)
}

/// [`placed`] left to right under the default ceilings: the glyphs alone,
/// with nothing refused.
fn placed_glyphs(bytes: &[u8], glyphs: &[u16]) -> Vec<ShapedGlyph> {
    let (out, refusals, _) = placed(bytes, glyphs, false, &Limits::DEFAULT);
    assert!(refusals.is_empty(), "{refusals:?}");
    out
}

/// A glyph as the crate hands it on.
fn drawn(glyph: u16, cluster: u32, advance: i32, x: i32, y: i32) -> ShapedGlyph {
    ShapedGlyph {
        glyph,
        cluster,
        x_advance: advance,
        y_advance: 0,
        x_offset: x,
        y_offset: y,
        inserted: false,
    }
}

/// The action attaching the slot after the current one to it,
/// `_ X {attach {to = @1; at = A; with = W}}`: A's x and y the glyph
/// attributes `at` and `at + 1` of the glyph attached to, W's `with` and
/// `with + 1` of the glyph attached; returning `back` from the slot after
/// both.
fn attach_next(at: u8, with: u8, back: i8) -> Vec<u8> {
    vec![
        0x1E,
        0,
        0x19,
        0x1E,
        0,
        0x01,
        0xFF,
        0x26,
        2,
        0x2C,
        at,
        0,
        0x23,
        3,
        0x2C,
        at + 1,
        0,
        0x23,
        4,
        0x29,
        with,
        0,
        0x23,
        8,
        0x29,
        with + 1,
        0,
        0x23,
        9,
        0x19,
        0x01,
        back.to_ne_bytes()[0],
        0x30,
    ]
}

/// The GDL's positioning examples and the font topics' four guard-space
/// cases, each its rules compiled into positioning passes and its run
/// placed; the positions are the ones the sources state, counted.
#[test]
fn positioning_passes_reproduce_the_specifications_examples() {
    let mut held = 0usize;
    let point = |x: i16, y: i16| [(u16::from(AT), x), (u16::from(AT) + 1, y)];
    let with = |x: i16, y: i16| [(u16::from(WITH), x), (u16::from(WITH) + 1, y)];

    // 4.1.1: `clsBase clsDiacritic {attach {to = @1; at = udap; with = lap}}
    // / _ ^ _;` and `clsDiacritic clsDiacritic {…} / _ ^ _;` — each
    // diacritic stacked on the one before, the `^` rescanning it. Base 1,
    // 300 wide, `udap` (250, 600); diacritic 2, `lap` (100, 0), `udap`
    // (100, 300).
    let diacritic = [with(100, 0), point(100, 300)].concat();
    let face = placing_face(
        &[(1, 300), (2, 0)],
        &[],
        &[(1, &point(250, 600)), (2, &diacritic)],
        vec![compile(
            &[
                rule_of(0, &[&[1], &[2]], vec![], attach_next(AT, WITH, -1)),
                rule_of(0, &[&[2], &[2]], vec![], attach_next(AT, WITH, -1)),
            ],
            64,
            5,
            0,
        )],
        &[vec![0]],
    );
    assert_eq!(
        placed_glyphs(&face, &[1, 2, 2, 2]),
        vec![
            drawn(1, 0, 300, 0, 0),
            drawn(2, 1, 0, -150, 600),
            drawn(2, 2, 0, -150, 900),
            drawn(2, 3, 0, -150, 1200),
        ]
    );
    held += 1;

    // 4.6.1: `clsBase clsDia {shift.x = -@1.advance.x/2; shift.y =
    // diaheight};` — the diacritic moved, the glyph after it not. Base 1,
    // 300 wide; diacritic 3, of no advance, `diaheight` 700; glyph 4 after.
    let shift = vec![
        0x1E, 0, 0x19, 0x1E, 0, 0x28, 0, 0xFF, 0x01, 2, 0x09, 0x0C, 0x23, 20, 0x29, HEIGHT, 0,
        0x23, 21, 0x19, 0x31,
    ];
    let face = placing_face(
        &[(1, 300), (3, 0), (4, 400)],
        &[],
        &[(3, &[(u16::from(HEIGHT), 700)])],
        vec![compile(
            &[rule_of(0, &[&[1], &[3]], vec![], shift)],
            64,
            5,
            0,
        )],
        &[vec![0]],
    );
    assert_eq!(
        placed_glyphs(&face, &[1, 3, 4]),
        vec![
            drawn(1, 0, 300, 0, 0),
            drawn(3, 1, 0, -150, 700),
            drawn(4, 2, 400, 0, 0),
        ]
    );
    held += 1;

    // 4.6.2: `gOverhanger {advance.x += overhang} / _ clsAny;` — the glyph
    // after moved by the overhang. Overhanger 5, 400 wide, overhang 80.
    let overhang = vec![0x1E, 0, 0x29, OVERHANG, 0, 0x24, 0, 0x19, 0x31];
    let face = placing_face(
        &[(5, 400), (6, 500)],
        &[],
        &[(5, &[(u16::from(OVERHANG), 80)])],
        vec![compile(
            &[rule_of(0, &[&[5], &[]], vec![], overhang)],
            64,
            5,
            0,
        )],
        &[vec![0]],
    );
    assert_eq!(
        placed_glyphs(&face, &[5, 6]),
        vec![drawn(5, 0, 480, 0, 0), drawn(6, 1, 500, 0, 0)]
    );
    held += 1;

    // 4.6.2: `gA gW {kern.x = -10m};`, "implemented by specifying both
    // shift and advance": `shift.x = -10m; adv.x = advancewidth - 10m`.
    let kern = vec![
        0x1E, 0, 0x19, 0x1E, 0, 0x01, 0xF6, 0x23, 20, 0x01, 0xF6, 0x24, 0, 0x19, 0x31,
    ];
    let face = placing_face(
        &[(7, 500), (8, 600), (9, 500)],
        &[],
        &[],
        vec![compile(
            &[rule_of(0, &[&[7], &[8]], vec![], kern)],
            64,
            5,
            0,
        )],
        &[vec![0]],
    );
    assert_eq!(
        placed_glyphs(&face, &[7, 8, 9]),
        vec![
            drawn(7, 0, 500, 0, 0),
            drawn(8, 1, 590, -10, 0),
            drawn(9, 2, 500, 0, 0),
        ]
    );
    held += 1;

    // 4.6.3: composite metrics. `gOne gTwo {attach {to = @1; at = dap;
    // with = base}}` in one pass and a later pass reading `@1`'s metric at
    // levels 0, 1 and 2 into the third glyph's user attributes. The
    // example's own metrics, `bb.width` and `advancewidth`, are numbered by
    // no vendored code, so the example is held through `bb.top`, the one
    // that is; and `attach.level`, numbered by none either, leaves every
    // attachment at the GDL's default level 1, so levels 1 and 2 measure the
    // same cluster. One 10, top 500, `dap` (250, 600); two 11, top 200,
    // `base` (100, 0); three 12.
    let levels = vec![
        0x1E, 0, 0x19, 0x1E, 0, 0x19, 0x1E, 0, 0x2A, 2, 0xFE, 0, 0x33, 55, 0, 0x2A, 2, 0xFE, 1,
        0x33, 55, 1, 0x2A, 2, 0xFE, 2, 0x33, 55, 2, 0x19, 0x31,
    ];
    let face = placing_face(
        &[(10, 500), (11, 0), (12, 400)],
        &[(10, 500), (11, 200), (12, 300)],
        &[(10, &point(250, 600)), (11, &with(100, 0))],
        vec![
            compile(
                &[rule_of(
                    0,
                    &[&[10], &[11]],
                    vec![],
                    attach_next(AT, WITH, 0),
                )],
                64,
                5,
                0,
            ),
            compile(
                &[rule_of(0, &[&[10], &[11], &[12]], vec![], levels)],
                64,
                5,
                0,
            ),
        ],
        &[vec![0]],
    );
    let (_, refusals, users) = placed(&face, &[10, 11, 12], false, &Limits::DEFAULT);
    assert!(refusals.is_empty(), "{refusals:?}");
    assert_eq!(users[2], [500, 800, 800]);
    held += 1;

    // 4.6.8.1: the lam-alef ligature's two diacritics, `clsLM1? {attach {to
    // = @1; at = ldia; with = base}} clsAM2? {attach {to = @1; at = adia;
    // with = base}} / gLaf _ _;` — each at its own component's point. Laf
    // 13, 600 wide, `ldia` (100, −200), `adia` (400, −200); the diacritics
    // 14 and 15, `base` (50, 0).
    let both = vec![
        0x1E,
        0,
        0x01,
        0xFF,
        0x26,
        2,
        0x2C,
        AT,
        0,
        0x23,
        3,
        0x2C,
        AT + 1,
        0,
        0x23,
        4,
        0x29,
        WITH,
        0,
        0x23,
        8,
        0x29,
        WITH + 1,
        0,
        0x23,
        9,
        0x19,
        0x1E,
        0,
        0x01,
        0xFE,
        0x26,
        2,
        0x2C,
        SECOND,
        0,
        0x23,
        3,
        0x2C,
        SECOND + 1,
        0,
        0x23,
        4,
        0x29,
        WITH,
        0,
        0x23,
        8,
        0x29,
        WITH + 1,
        0,
        0x23,
        9,
        0x19,
        0x31,
    ];
    let laf = [
        point(100, -200),
        [(u16::from(SECOND), 400), (u16::from(SECOND) + 1, -200)],
    ]
    .concat();
    let face = placing_face(
        &[(13, 600), (14, 0), (15, 0)],
        &[],
        &[(13, &laf), (14, &with(50, 0)), (15, &with(50, 0))],
        vec![compile(
            &[rule_of(1, &[&[13], &[14], &[15]], vec![], both)],
            64,
            5,
            0,
        )],
        &[vec![0]],
    );
    assert_eq!(
        placed_glyphs(&face, &[13, 14, 15]),
        vec![
            drawn(13, 0, 600, 0, 0),
            drawn(14, 1, 0, -550, -200),
            drawn(15, 2, 0, -250, -200),
        ]
    );
    held += 1;

    // 4.6.8.2: the dotless i with its tilde. `clsUDia {attach.to = @1;
    // attach.at = udia; attach.with = base} / clsbase _;` attaches it, of no
    // advance, so nothing is guarded; `clsWideDia {advance.x += bb.width/2}
    // / clsIbase _ clsLeftStem;`, in a pass after it, gives it an advance
    // before a letter with a high stem, and the cluster widens to it. The
    // tilde's half width, which the example reads as `bb.width / 2` and no
    // vendored code numbers, is the constant it comes to, 250. Dotless i 16,
    // 300 wide, `udia` (150, 500); tilde 17, `base` (−250, 0), drawn left of
    // its origin; a left stem 18 and another letter 19.
    let widen = vec![0x1E, 0, 0x03, 0, 250, 0x24, 0, 0x19, 0x31];
    let face = placing_face(
        &[(16, 300), (17, 0), (18, 500), (19, 500)],
        &[],
        &[(16, &point(150, 500)), (17, &with(-250, 0))],
        vec![
            compile(
                &[rule_of(
                    0,
                    &[&[16], &[17]],
                    vec![],
                    attach_next(AT, WITH, 0),
                )],
                64,
                5,
                0,
            ),
            compile(
                &[rule_of(1, &[&[16], &[17], &[18]], vec![], widen)],
                64,
                5,
                0,
            ),
        ],
        &[vec![0]],
    );
    assert_eq!(
        placed_glyphs(&face, &[16, 17, 18]),
        vec![
            drawn(16, 0, 650, 0, 0),
            drawn(17, 1, 0, -250, 500),
            drawn(18, 2, 500, 0, 0),
        ]
    );
    assert_eq!(
        placed_glyphs(&face, &[16, 17, 19]),
        vec![
            drawn(16, 0, 300, 0, 0),
            drawn(17, 1, 0, 100, 500),
            drawn(19, 2, 500, 0, 0),
        ]
    );
    held += 1;

    // The font topics' four guard-space cases: a dotless i, 20, 300 wide,
    // `udia` (150, 500), and a tilde 500 wide attached over it four ways.
    // Both: drawn right of its origin with side bearings, 600 wide — the
    // cluster takes its origin and advance. None: drawn left of its origin,
    // no advance — the cluster is the i. Left only: drawn right of its
    // origin, no advance — the cluster is pushed right. Right only: drawn
    // left of its origin and finishing at it, 500 wide — the cluster's
    // advance is the tilde's.
    let tildes = [
        (21u16, 300i16, 600u16),
        (22, -250, 0),
        (23, 250, 0),
        (24, -250, 500),
    ];
    let attributes: Vec<(u16, Vec<(u16, i16)>)> =
        std::iter::once((20u16, point(150, 500).to_vec()))
            .chain(
                tildes
                    .iter()
                    .map(|(glyph, x, _)| (*glyph, with(*x, 0).to_vec())),
            )
            .collect();
    let attribute_refs: Vec<(u16, &[(u16, i16)])> = attributes
        .iter()
        .map(|(glyph, values)| (*glyph, values.as_slice()))
        .collect();
    let mut advances = vec![(20u16, 300u16)];
    advances.extend(tildes.iter().map(|(glyph, _, advance)| (*glyph, *advance)));
    let face = placing_face(
        &advances,
        &[],
        &attribute_refs,
        vec![compile(
            &[rule_of(
                0,
                &[&[20], &[21, 22, 23, 24]],
                vec![],
                attach_next(AT, WITH, 0),
            )],
            64,
            5,
            0,
        )],
        &[vec![0]],
    );
    for (tilde, base_x, advance, tilde_x) in [
        (21u16, 150, 600, -600),
        (22, 0, 300, 100),
        (23, 100, 400, -400),
        (24, 0, 900, -500),
    ] {
        assert_eq!(
            placed_glyphs(&face, &[20, tilde]),
            vec![
                drawn(20, 0, advance, base_x, 0),
                drawn(tilde, 1, 0, tilde_x, 500)
            ],
            "tilde {tilde}"
        );
        held += 1;
    }

    assert_eq!(held, 11, "the positioning examples the design counts");
}

/// An attached slot puts its `attach.with` point on its parent's
/// `attach.at` point and moves the pen not at all; a shift moves a slot and
/// what is attached to it, and moves further along the run, so left in a
/// right-to-left one; a later pass reads the position positioning resolved;
/// and a right-to-left run comes out for walking backwards.
#[test]
fn an_attached_slot_is_placed_at_its_attachment_point() {
    let point = [(u16::from(AT), 250i16), (u16::from(AT) + 1, 600)];
    let low = [(u16::from(AT), 250i16), (u16::from(AT) + 1, 400)];
    let with = [(u16::from(WITH), 100i16), (u16::from(WITH) + 1, 0)];
    let attach = rule_of(0, &[&[30, 33], &[31]], vec![], attach_next(AT, WITH, 0));
    let shifting = |glyph: u16, by: u8| {
        rule_of(
            0,
            &[&[glyph]],
            vec![],
            vec![0x1E, 0, 0x01, by, 0x23, 20, 0x19, 0x31],
        )
    };
    // `_ {position.y > 500}` on the mark, setting its first user attribute.
    let high = rule_of(
        0,
        &[&[31]],
        vec![0x22, 0, 7, 0x28, 19, 0, 0x03, 0x01, 0xF4, 0x16, 0x30],
        vec![0x1E, 0, 0x01, 1, 0x33, 55, 0, 0x19, 0x31],
    );
    let face_of = |passes: Vec<PassSpec>| {
        placing_face(
            &[(30, 500), (31, 0), (32, 400), (33, 500)],
            &[],
            &[(30, &point), (31, &with), (33, &low)],
            passes,
            &[vec![0]],
        )
    };
    let attached = face_of(vec![compile(std::slice::from_ref(&attach), 64, 5, 0)]);
    assert_eq!(
        placed_glyphs(&attached, &[30, 31, 32]),
        vec![
            drawn(30, 0, 500, 0, 0),
            drawn(31, 1, 0, -350, 600),
            drawn(32, 2, 400, 0, 0),
        ]
    );
    // Right to left: the pen before a glyph is the advances after it.
    let (out, refusals, _) = placed(&attached, &[30, 31, 32], true, &Limits::DEFAULT);
    assert!(refusals.is_empty());
    assert_eq!(
        out,
        vec![
            drawn(30, 0, 500, 0, 0),
            drawn(31, 1, 0, 150, 600),
            drawn(32, 2, 400, 0, 0),
        ]
    );
    // The base shifted 20 along the run: the mark goes with it.
    let base_shift = face_of(vec![
        compile(std::slice::from_ref(&attach), 64, 5, 0),
        compile(&[shifting(30, 20)], 64, 5, 0),
    ]);
    assert_eq!(
        placed_glyphs(&base_shift, &[30, 31, 32]),
        vec![
            drawn(30, 0, 500, 20, 0),
            drawn(31, 1, 0, -330, 600),
            drawn(32, 2, 400, 0, 0),
        ]
    );
    let (out, _, _) = placed(&base_shift, &[30, 31, 32], true, &Limits::DEFAULT);
    assert_eq!(
        (out[0].x_offset, out[1].x_offset),
        (-20, 130),
        "further along a right-to-left run is to the left"
    );
    // The mark shifted: it alone moves.
    let mark_shift = face_of(vec![
        compile(std::slice::from_ref(&attach), 64, 5, 0),
        compile(&[shifting(31, 30)], 64, 5, 0),
    ]);
    assert_eq!(
        placed_glyphs(&mark_shift, &[30, 31, 32]),
        vec![
            drawn(30, 0, 500, 0, 0),
            drawn(31, 1, 0, -320, 600),
            drawn(32, 2, 400, 0, 0),
        ]
    );
    // A later pass reads the mark's resolved height: over 500 on base 30,
    // at 400 on base 33.
    let reading = face_of(vec![
        compile(std::slice::from_ref(&attach), 64, 5, 0),
        compile(&[high], 64, 5, 0),
    ]);
    let (_, refusals, users) = placed(&reading, &[30, 31, 33, 31], false, &Limits::DEFAULT);
    assert!(refusals.is_empty(), "{refusals:?}");
    assert_eq!((users[1][0], users[3][0]), (1, 0));
}

/// An attachment chain that comes back to itself is cut: every slot of the
/// cycle is placed where its pen puts it and the cycle is named once; so is
/// a slot attached to itself; and a chain deeper than
/// `Limits::max_attachment_depth` is cut at the ceiling, its slot past it
/// placed as a root, named.
#[test]
fn an_attachment_cycle_is_refused_and_named() {
    let each_other = vec![
        0x1E, 0, 0x01, 1, 0x26, 2, 0x19, 0x1E, 0, 0x01, 0xFF, 0x26, 2, 0x19, 0x31,
    ];
    let itself = vec![0x1E, 0, 0x01, 0, 0x26, 2, 0x19, 0x31];
    let point = [(u16::from(AT), 0i16), (u16::from(AT) + 1, 100)];
    let face = placing_face(
        &[(40, 300), (41, 300), (42, 300), (43, 300)],
        &[],
        &[(43, &point)],
        vec![compile(
            &[
                rule_of(0, &[&[40], &[41]], vec![], each_other),
                rule_of(0, &[&[42]], vec![], itself),
                rule_of(0, &[&[43], &[43]], vec![], attach_next(AT, WITH, -1)),
            ],
            64,
            5,
            0,
        )],
        &[vec![0]],
    );
    let (out, refusals, _) = placed(&face, &[40, 41, 40, 41], false, &Limits::DEFAULT);
    assert_eq!(
        out,
        vec![
            drawn(40, 0, 300, 0, 0),
            drawn(41, 1, 300, 0, 0),
            drawn(40, 2, 300, 0, 0),
            drawn(41, 3, 300, 0, 0),
        ]
    );
    assert_eq!(refusals, vec![Refusal::AttachmentCycle { glyph: 40 }]);
    let (out, refusals, _) = placed(&face, &[42], false, &Limits::DEFAULT);
    assert_eq!(out, vec![drawn(42, 0, 300, 0, 0)]);
    assert_eq!(refusals, vec![Refusal::AttachmentCycle { glyph: 42 }]);

    // Four glyphs, each attached to the one before: under the default
    // ceiling one cluster, its members stacked 100 apart and each of their
    // advances inside the base's; under a ceiling of 2 the fourth is cut.
    let (out, refusals, _) = placed(&face, &[43, 43, 43, 43], false, &Limits::DEFAULT);
    assert!(refusals.is_empty(), "{refusals:?}");
    assert_eq!(
        out,
        vec![
            drawn(43, 0, 300, 0, 0),
            drawn(43, 1, 0, -300, 100),
            drawn(43, 2, 0, -300, 200),
            drawn(43, 3, 0, -300, 300),
        ]
    );
    let shallow = Limits {
        max_attachment_depth: 2,
        ..Limits::DEFAULT
    };
    let (out, refusals, _) = placed(&face, &[43, 43, 43, 43], false, &shallow);
    assert_eq!(refusals, vec![Refusal::AttachmentTooDeep { glyph: 43 }]);
    assert_eq!(
        out,
        vec![
            drawn(43, 0, 300, 0, 0),
            drawn(43, 1, 0, -300, 100),
            drawn(43, 2, 0, -300, 200),
            drawn(43, 3, 300, 0, 0),
        ]
    );
}

// --- collision avoidance (FT-07d.11) -------------------------------------
//
// `colliding_face` is a face whose description has a collision pass and
// its collision settings from glyph attribute 20 on — flags, `min.x`,
// `min.y`, `max.x`, `max.y`, `margin`, `marginweight`, `sequence.class`,
// `proxClass` and `order` — over glyphs of stated boxes. Passes set flags
// and shifts as the GDL's example does, and what collision avoidance does
// is read back as each slot's fix and advance and each glyph's ink.

/// [`fixed`]'s answer: the run placed, what was refused, and each slot's fix
/// and advance after its passes.
type FixedRun = (Vec<ShapedGlyph>, Vec<Refusal>, Vec<(i32, i32)>, Vec<i32>);

/// What the face makes of `glyphs`: the run placed, what was refused, and
/// each slot's fix and advance after its passes.
fn fixed(bytes: &[u8], glyphs: &[u16], right_to_left: bool, limits: &Limits) -> FixedRun {
    let sfnt = Sfnt::parse(bytes).expect("the face parses");
    let tables = Tables::parse(&sfnt, limits).expect("a description");
    let silf = graphite::Silf::parse(tables.silf()).expect("its Silf reads");
    let description = silf.description(0).expect("its description");
    let attributes = tables
        .attributes(limits)
        .map(|read| read.expect("its attributes read"));
    let source = Source {
        sfnt: &sfnt,
        attributes: attributes.as_ref(),
        description: &description,
        features: None,
    };
    let stream: Vec<(u16, u32, u32)> = glyphs
        .iter()
        .enumerate()
        .map(|(at, glyph)| {
            let at = u32::try_from(at).expect("a short run");
            (*glyph, at, at)
        })
        .collect();
    let mut slots = Slots::new(source, &stream, &[]).with_limits(limits);
    let mut budget = Budget::new(limits);
    let mut refusals = pass::substitute(&mut slots, right_to_left, limits, &mut budget);
    refusals.extend(pass::position(
        &mut slots,
        right_to_left,
        limits,
        &mut budget,
    ));
    let fixes = (0..slots.len()).map(|at| slots.fix(at)).collect();
    let advances = (0..slots.len())
        .map(|at| {
            slots
                .slot_attribute(at, SlotAttribute::AdvanceX, 0)
                .expect("answers")
        })
        .collect();
    let (out, cut) = position::place(&slots, right_to_left);
    refusals.extend(cut);
    (out, refusals, fixes, advances)
}

/// Each glyph's ink, `(left, bottom, right, top)`, where the run draws it,
/// walking a left-to-right run's pen.
fn ink(out: &[ShapedGlyph], boxes: &[(u16, [i16; 4])]) -> Vec<Option<[i32; 4]>> {
    let mut pen = 0i32;
    out.iter()
        .map(|glyph| {
            let edges = boxes
                .iter()
                .find(|(g, _)| *g == glyph.glyph)
                .map(|(_, e)| *e);
            let x = pen + glyph.x_offset;
            let y = glyph.y_offset;
            pen += glyph.x_advance;
            edges.filter(|e| e[0] < e[2]).map(|e| {
                [
                    x + i32::from(e[0]),
                    y + i32::from(e[1]),
                    x + i32::from(e[2]),
                    y + i32::from(e[3]),
                ]
            })
        })
        .collect()
}

/// Whether two boxes share any ink.
fn overlap(a: [i32; 4], b: [i32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// The GDL's Nastaliq example (6.8.3), each pass held to what its text
/// states: in its pass 2 the nuqtas are fixed inside the ranges spaces
/// start and end, the collision removed and each inside its rectangle, a
/// nuqta across a space not compared; in its pass 4 a diacritic is fixed
/// and kept above the nuqtas, and a final kerned along x alone, clear of
/// the next word by its margin and the space between.
#[test]
fn collision_avoidance_reproduces_the_specifications_examples() {
    let mut held = 0usize;
    // Base 1, 500 wide; upper nuqta 3, `min.x=-300m; max.x=300m;
    // min.y=-200m; max.y=500m`, `margin = 150m; marginweight = 200`, class
    // 1; space 4, 300 wide and no ink; upper diacritic 5, `margin = 200m;
    // marginweight = 200; min.x = -300m; max.x = 300m; min.y = -300m; max.y
    // = 800m`, class 3, `order = ORDER_NOBELOW; proxClass = SEQ_UNUQTA`;
    // final 6, `margin = 200m; min.x = -1000m; max.x = 5000m`; initial 7,
    // its ink reaching 600 left of its origin.
    let boxes = [
        (1u16, [0i16, 0, 500, 400]),
        (3, [0, 0, 100, 100]),
        (5, [0, 0, 100, 100]),
        (6, [0, 0, 400, 400]),
        (7, [-600, 0, 400, 400]),
    ];
    let nuqta: &[(u16, i16)] = &[
        (1, -300),
        (2, -200),
        (3, 300),
        (4, 500),
        (5, 150),
        (6, 200),
        (7, 1),
    ];
    let diacritic: &[(u16, i16)] = &[
        (1, -300),
        (2, -300),
        (3, 300),
        (4, 800),
        (5, 200),
        (6, 200),
        (7, 3),
        (8, 1),
        (9, 8),
    ];
    let last: &[(u16, i16)] = &[(1, -1000), (3, 5000), (5, 200)];
    let advances = [(1, 500), (3, 0), (4, 300), (5, 0), (6, 400), (7, 400)];
    let settings = [(3u16, nuqta), (5, diacritic), (6, last)];

    // Pass 2: the nuqtas, raised over their bases by a pass before, two of
    // them overlapping; spaces start and end the ranges.
    let face = colliding_face(
        &advances,
        &boxes,
        &settings,
        vec![
            compile(&[shift_rule(3, 0, 500)], 16, 5, 0),
            collision_pass(&[flag_rule(&[3], 1), flag_rule(&[4], 12)], 3, false, 0),
        ],
    );
    let glyphs = [1, 3, 3, 4, 1, 3];
    let (out, refusals, fixes, _) = fixed(&face, &glyphs, false, &Limits::DEFAULT);
    assert!(refusals.is_empty(), "{refusals:?}");
    let drawn = ink(&out, &boxes);
    let nuqta_ink = |at: usize| drawn[at].expect("a nuqta's ink");
    assert!(!overlap(nuqta_ink(1), nuqta_ink(2)), "{drawn:?}");
    for at in [1, 2, 5] {
        let (x, y) = fixes[at];
        assert!(
            (-300..=300).contains(&x) && (-200..=500).contains(&y),
            "{at}: {x} {y}"
        );
    }
    assert_ne!(fixes[1..3], [(0, 0), (0, 0)], "one of the two was moved");
    assert_eq!(
        fixes[5],
        (0, 0),
        "the nuqta past the space collides with nothing"
    );
    held += 1;

    // Pass 4: the diacritic, raised onto the nuqta, fixed above it; the
    // final kerned clear of the initial across the space.
    let face = colliding_face(
        &advances,
        &boxes,
        &settings,
        vec![
            compile(&[shift_rule(3, 0, 500), shift_rule(5, 0, 520)], 16, 5, 0),
            collision_pass(
                &[
                    flag_rule(&[5], 1),
                    flag_rule(&[6], 1 | 16),
                    flag_rule(&[4], 4 | 8 | 128),
                ],
                3,
                true,
                0,
            ),
        ],
    );
    let glyphs = [3, 5, 6, 4, 7];
    let (out, refusals, fixes, advances_after) = fixed(&face, &glyphs, false, &Limits::DEFAULT);
    assert!(refusals.is_empty(), "{refusals:?}");
    let drawn = ink(&out, &boxes);
    let (nuqta, above) = (drawn[0].expect("ink"), drawn[1].expect("ink"));
    assert!(!overlap(nuqta, above));
    assert!(
        above[1] >= nuqta[3],
        "kept above the nuqta: {above:?} {nuqta:?}"
    );
    let (x, y) = fixes[1];
    assert!((-300..=300).contains(&x) && (-300..=800).contains(&y));
    // Kerned by 800: the gap was −300, and wants the margin and the space.
    assert_eq!(advances_after[2], 1_200);
    let (last_ink, first_ink) = (drawn[2].expect("ink"), drawn[4].expect("ink"));
    assert_eq!(first_ink[0] - last_ink[2], 200 + 300);
    assert_eq!(fixes[2], (0, 0), "kerning moves no glyph along y");
    assert_eq!((out[2].y_offset, out[4].y_offset), (0, 0));
    held += 1;

    assert_eq!(held, 2, "the collision examples the design counts");
}

/// A slot flagged to move takes the cheapest place inside its rectangle
/// that clears what is in its way, the nearest its start among equals; a
/// move under the pass's threshold is not made; the rectangle's x limits
/// are right and left whatever the run's direction.
#[test]
fn two_colliding_slots_are_moved_apart_within_their_limits() {
    // Mark 3 flagged to move, mark 5 in its way 50 to its right; neither
    // has a margin.
    let boxes = [(3u16, [0i16, 0, 100, 100]), (5, [0, 0, 100, 100])];
    let room: &[(u16, i16)] = &[(1, -300), (2, -300), (3, 300), (4, 300)];
    let narrow: &[(u16, i16)] = &[(1, -40), (2, -300), (3, 300), (4, 300)];
    let face_of = |limits: &'static [(u16, i16)], threshold: u8| {
        colliding_face(
            &[(3, 0), (5, 0)],
            &boxes,
            &[(3, limits)],
            vec![
                compile(&[shift_rule(5, 50, 0)], 16, 5, 0),
                collision_pass(&[flag_rule(&[3], 1)], 1, false, threshold),
            ],
        )
    };
    let (_, refusals, fixes, _) = fixed(&face_of(room, 0), &[3, 5], false, &Limits::DEFAULT);
    assert!(refusals.is_empty());
    assert_eq!(
        fixes[0],
        (-50, 0),
        "fifty to the left is the cheapest clear place"
    );
    // Under a threshold of 60 the fifty is not moved.
    let (_, refusals, fixes, _) = fixed(&face_of(room, 60), &[3, 5], false, &Limits::DEFAULT);
    assert!(refusals.is_empty());
    assert_eq!(fixes[0], (0, 0));
    // Kept to `min.x = -40`: the next cheapest, a hundred down.
    let (out, _, fixes, _) = fixed(&face_of(narrow, 0), &[3, 5], false, &Limits::DEFAULT);
    assert_eq!(fixes[0], (0, -100));
    let drawn = ink(&out, &boxes);
    assert!(!overlap(drawn[0].expect("ink"), drawn[1].expect("ink")));
    // Right to left the obstacle stands 50 to its left; the limits still
    // name right and left, so `min.x = -40` cannot reach past it and the
    // mark goes to the right.
    let (_, _, fixes, _) = fixed(&face_of(room, 0), &[3, 5], true, &Limits::DEFAULT);
    assert_eq!(fixes[0], (50, 0));
}

/// A slot whose rectangle leaves no place clear of the ink in its way keeps
/// its place and is named; and once the run's collision ceiling is spent
/// the slots not yet fixed keep theirs, and that is named.
#[test]
fn a_slot_with_no_room_keeps_its_place_and_is_named() {
    let boxes = [(3u16, [0i16, 0, 100, 100]), (5, [0, 0, 100, 100])];
    let stuck: &[(u16, i16)] = &[];
    let room: &[(u16, i16)] = &[(1, -300), (2, -300), (3, 300), (4, 300)];
    let face_of = |limits: &'static [(u16, i16)]| {
        colliding_face(
            &[(3, 0), (5, 0)],
            &boxes,
            &[(3, limits)],
            vec![
                compile(&[shift_rule(5, 50, 0)], 16, 5, 0),
                collision_pass(&[flag_rule(&[3], 1)], 1, false, 0),
            ],
        )
    };
    let (_, refusals, fixes, _) = fixed(&face_of(stuck), &[3, 5], false, &Limits::DEFAULT);
    assert_eq!(fixes[0], (0, 0));
    assert_eq!(refusals, vec![Refusal::CollisionUnresolved { glyph: 3 }]);
    let starved = Limits {
        max_collision_work: 1,
        ..Limits::DEFAULT
    };
    let (_, refusals, fixes, _) = fixed(&face_of(room), &[3, 5], false, &starved);
    assert_eq!(fixes[0], (0, 0));
    assert_eq!(refusals, vec![Refusal::CollisionWorkExceeded]);
}

/// What [`kerned_run`] and its model know of one glyph: its advance, its box,
/// its `collision.flags`, its margin and x limits, and its attachment points
/// along x, the one it is attached to by and the one it attaches with.
struct KernGlyph {
    glyph: u16,
    advance: u16,
    edges: Option<[i16; 4]>,
    flags: u8,
    margin: i16,
    limits: (i16, i16),
    at: i16,
    with: i16,
}

/// The glyphs of the runs below, one of each kind kerning tells apart.
const KERN_GLYPHS: [KernGlyph; 13] = {
    const fn glyph(glyph: u16, advance: u16, edges: Option<[i16; 4]>, flags: u8) -> KernGlyph {
        KernGlyph {
            glyph,
            advance,
            edges,
            flags,
            margin: 0,
            limits: (0, 0),
            at: 250,
            with: 0,
        }
    }
    const fn kerned(glyph: KernGlyph, margin: i16, limits: (i16, i16)) -> KernGlyph {
        KernGlyph {
            margin,
            limits,
            ..glyph
        }
    }
    const fn joined(glyph: KernGlyph, at: i16, with: i16) -> KernGlyph {
        KernGlyph { at, with, ..glyph }
    }
    [
        // A letter, one wholly above it, and one whose ink reaches back.
        glyph(1, 500, Some([0, 0, 500, 400]), 0),
        glyph(2, 400, Some([0, 500, 400, 900]), 0),
        glyph(7, 400, Some([-600, 0, 400, 400]), 0),
        // A space, one with ink, and a glyph the search does not see.
        glyph(4, 300, None, 128),
        glyph(9, 150, Some([20, 0, 90, 60]), 128),
        glyph(5, 200, Some([0, 0, 200, 300]), 2),
        // Finals: one with room, one held close, one kerned but ignored.
        kerned(
            glyph(6, 400, Some([0, 0, 400, 400]), 16),
            200,
            (-1_000, 5_000),
        ),
        kerned(
            glyph(8, 450, Some([-100, 100, 500, 700]), 16),
            60,
            (-50, 120),
        ),
        kerned(glyph(11, 350, Some([0, 0, 350, 350]), 18), 10, (-500, 500)),
        // Marks of the glyph before them: of no width, of some, and one that
        // is kerned itself, attached left of its base's origin.
        joined(glyph(3, 0, Some([0, 0, 100, 100]), 0), 60, 30),
        joined(glyph(10, 120, Some([0, 0, 300, 100]), 0), 0, 400),
        joined(
            kerned(glyph(12, 90, Some([0, 300, 90, 600]), 16), 25, (-300, 700)),
            40,
            320,
        ),
        // A mark of the slot three before it, whatever was kerned between.
        joined(glyph(13, 0, Some([-80, 0, 80, 500]), 0), 10, 0),
    ]
};

/// The settings of `glyph`.
fn kern_glyph(glyph: u16) -> &'static KernGlyph {
    KERN_GLYPHS
        .iter()
        .find(|known| known.glyph == glyph)
        .expect("a glyph of the table")
}

/// The slot the slot at `at` of `glyphs` is attached to.
fn kern_parent(glyphs: &[u16], at: usize) -> Option<usize> {
    match glyphs[at] {
        3 | 10 | 12 => at
            .checked_sub(1)
            .filter(|before| kern_glyph(glyphs[*before]).flags & 128 == 0),
        13 => at.checked_sub(3),
        _ => None,
    }
}

/// A face of [`KERN_GLYPHS`]: a pass attaching each mark to the slot before
/// it, one attaching glyph 13 to the slot three before, and one that kerns.
fn kerning_face() -> Vec<u8> {
    // The glyph attributes the attachment points sit at, past the collision
    // settings.
    let (at, with) = (COLLISIONS as u8 + 20, COLLISIONS as u8 + 22);
    let attach = |back: u8| {
        let mut code = [0x1E, 0, 0x19].repeat(usize::from(back));
        let parent = 0u8.wrapping_sub(back);
        code.extend([0x1E, 0, 0x01, parent, 0x26, 2]);
        code.extend([0x2C, at, 0, 0x23, 3, 0x2C, at + 1, 0, 0x23, 4]);
        code.extend([0x29, with, 0, 0x23, 8, 0x29, with + 1, 0, 0x23, 9]);
        // The scan goes on from the slot after the first.
        code.extend([0x19, 0x01, parent, 0x30]);
        code
    };
    let bases: Vec<u16> = KERN_GLYPHS
        .iter()
        .filter(|glyph| glyph.flags & 128 == 0)
        .map(|glyph| glyph.glyph)
        .collect();
    let settings: Vec<(u16, Vec<(u16, i16)>)> = KERN_GLYPHS
        .iter()
        .map(|glyph| {
            (
                glyph.glyph,
                vec![
                    (1, glyph.limits.0),
                    (3, glyph.limits.1),
                    (5, glyph.margin),
                    (20, glyph.at),
                    (22, glyph.with),
                ],
            )
        })
        .collect();
    let settings: Vec<(u16, &[(u16, i16)])> = settings
        .iter()
        .map(|(glyph, values)| (*glyph, &values[..]))
        .collect();
    let advances: Vec<(u16, u16)> = KERN_GLYPHS
        .iter()
        .map(|glyph| (glyph.glyph, glyph.advance))
        .collect();
    let boxes: Vec<(u16, [i16; 4])> = KERN_GLYPHS
        .iter()
        .filter_map(|glyph| Some((glyph.glyph, glyph.edges?)))
        .collect();
    let flags: Vec<RuleSpec> = KERN_GLYPHS
        .iter()
        .filter(|glyph| glyph.flags != 0)
        .map(|glyph| flag_rule(&[glyph.glyph], glyph.flags))
        .collect();
    colliding_face(
        &advances,
        &boxes,
        &settings,
        vec![
            compile(
                &[rule_of(0, &[&bases, &[3, 10, 12]], vec![], attach(1))],
                16,
                5,
                0,
            ),
            compile(
                &[rule_of(0, &[&[], &[], &[], &[13]], vec![], attach(3))],
                16,
                5,
                0,
            ),
            collision_pass(&flags, 1, true, 0),
        ],
    )
}

/// The advances kerning leaves `glyphs`, worked out from its statement by
/// laying the whole run out again at every slot kerned: the slot's advance
/// changes by the least that leaves the sequence after it — up to the next
/// slot kerned, past any space — clear by its margin and the spaces' widths,
/// where the two overlap in height, inside its limits.
fn kerned_by_the_statement(glyphs: &[u16], right_to_left: bool) -> Vec<i32> {
    let count = glyphs.len();
    let parents: Vec<Option<usize>> = (0..count).map(|at| kern_parent(glyphs, at)).collect();
    let mut roots: Vec<usize> = (0..count).collect();
    // Each slot's origin from its cluster's root's.
    let mut from_root = vec![0i32; count];
    for at in 0..count {
        if let Some(parent) = parents[at] {
            roots[at] = roots[parent];
            from_root[at] = from_root[parent] + i32::from(kern_glyph(glyphs[parent]).at)
                - i32::from(kern_glyph(glyphs[at]).with);
        }
    }
    let mut advances: Vec<i32> = glyphs
        .iter()
        .map(|glyph| i32::from(kern_glyph(*glyph).advance))
        .collect();
    let flags = |at: usize| kern_glyph(glyphs[at]).flags;
    let edges = |at: usize| kern_glyph(glyphs[at]).edges;
    let mut first = 0;
    for at in 0..count {
        if flags(at) & 16 == 0 {
            continue;
        }
        let from = std::mem::replace(&mut first, at + 1);
        if flags(at) & 2 != 0 {
            continue;
        }
        // Each cluster's reach from its root's origin, and each slot's x.
        let reach = |root: usize| {
            (0..count).filter(|slot| roots[*slot] == root).fold(
                (0, advances[root]),
                |(low, high), slot| {
                    let (origin, width) = (from_root[slot], advances[slot]);
                    let pushes = kern_glyph(glyphs[slot]).with > 0 || width != 0;
                    if slot == root {
                        (low, high)
                    } else {
                        (
                            if pushes { low.min(origin) } else { low },
                            if width != 0 {
                                high.max(origin + width)
                            } else {
                                high
                            },
                        )
                    }
                },
            )
        };
        let mut x = vec![0; count];
        let mut pen = 0;
        let mut order: Vec<usize> = (0..count).filter(|slot| roots[*slot] == *slot).collect();
        if right_to_left {
            order.reverse();
        }
        for root in order {
            let (low, high) = reach(root);
            for slot in (0..count).filter(|slot| roots[*slot] == root) {
                x[slot] = pen - low + from_root[slot];
            }
            pen += high - low;
        }
        let mine: Vec<usize> = (0..count)
            .filter(|slot| (from..=at).contains(slot) || (from..=at).contains(&roots[*slot]))
            .collect();
        let mut spaces = 0;
        let mut next = at + 1;
        while next < count
            && (flags(next) & 128 != 0 || edges(next).is_none())
            && !mine.contains(&next)
        {
            spaces += advances[next];
            next += 1;
        }
        let last = (next..count)
            .find(|slot| flags(*slot) & 16 != 0)
            .unwrap_or(count);
        let setting = kern_glyph(glyphs[at]);
        let mut need: Option<i32> = None;
        for other in (next..count).take_while(|slot| *slot <= last) {
            if mine.contains(&other) || flags(other) & 2 != 0 {
                continue;
            }
            for own in &mine {
                let (Some(a), Some(b)) = (edges(*own), edges(other)) else {
                    continue;
                };
                if a[3] < b[1] || b[3] < a[1] {
                    continue;
                }
                let gap = if right_to_left {
                    x[*own] + i32::from(a[0]) - x[other] - i32::from(b[2])
                } else {
                    x[other] + i32::from(b[0]) - x[*own] - i32::from(a[2])
                };
                let wanted = i32::from(setting.margin) + spaces - gap;
                need = Some(need.map_or(wanted, |need| need.max(wanted)));
            }
        }
        let (low, high) = setting.limits;
        advances[at] += need
            .unwrap_or(i32::from(low))
            .clamp(i32::from(low), i32::from(high));
    }
    advances
}

/// Kerning leaves every slot the advance its statement gives, in either
/// direction, whatever stands in the run: letters that overlap in height and
/// not, spaces with ink and without, slots ignored, clusters whose marks reach
/// out of them or are kerned themselves, and marks attached across a slot
/// kerned, which stay where their base is while what is between moves.
#[test]
fn kerning_clears_each_sequence_by_its_statement() {
    let face = kerning_face();
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut kerned = 0usize;
    for round in 0..60 {
        let glyphs: Vec<u16> = (0..20 + round)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let pick = usize::try_from(state >> 33).expect("it fits") % KERN_GLYPHS.len();
                KERN_GLYPHS[pick].glyph
            })
            .collect();
        for right_to_left in [false, true] {
            let (_, refusals, _, advances) = fixed(&face, &glyphs, right_to_left, &Limits::DEFAULT);
            assert!(refusals.is_empty(), "{refusals:?}");
            let expected = kerned_by_the_statement(&glyphs, right_to_left);
            assert_eq!(
                advances, expected,
                "right to left {right_to_left}: {glyphs:?}"
            );
            kerned += glyphs
                .iter()
                .zip(&advances)
                .filter(|(glyph, advance)| **advance != i32::from(kern_glyph(**glyph).advance))
                .count();
        }
    }
    assert!(kerned > 500, "the runs kern: {kerned}");
}

/// A run of thousands of slots is kerned as its parts are, its cost the
/// pairs it compares: every unit of it takes the advances one unit between
/// two others does.
#[test]
fn a_long_run_is_kerned_as_its_parts_are() {
    let face = kerning_face();
    let unit = [1u16, 3, 6, 4, 7, 10, 8, 2, 5];
    let short: Vec<u16> = unit.repeat(3);
    let units = 3_000;
    let long: Vec<u16> = unit.repeat(units);
    for right_to_left in [false, true] {
        let limits = Limits::for_glyphs(long.len());
        let (_, refusals, _, of_short) = fixed(&face, &short, right_to_left, &limits);
        assert!(refusals.is_empty(), "{refusals:?}");
        let (_, refusals, _, of_long) = fixed(&face, &long, right_to_left, &limits);
        assert!(refusals.is_empty(), "{refusals:?}");
        let middle = &of_short[unit.len()..2 * unit.len()];
        let own: Vec<i32> = unit
            .iter()
            .map(|glyph| i32::from(kern_glyph(*glyph).advance))
            .collect();
        assert_ne!(middle, own, "the unit is kerned");
        for (at, advances) in of_long.chunks(unit.len()).enumerate().take(units - 1) {
            assert_eq!(advances, middle, "unit {at}");
        }
    }
}

// --- justification (FT-07d.13) -------------------------------------------
//
// `justifying_face` is a face whose glyphs state what a line can take of
// them — a stretch, a shrink, a step and a weight, at up to four levels —
// and whose passes turn what the routine gave each into advances and glyphs.
// The manual's examples are GDL rules compiled by hand beside the GDL, as
// every stage's are. The numbers their code goes by, of the justification
// attributes and of the mode, are read off `graphite_compiled/justify.ttf`, a
// face of this repository's own that the language's compiler compiled once,
// and the first test below holds the machine to it.
//
// A line is justified through `Shaper::justify`, whose answer is measured
// here from its glyphs: what it says it took is what they gained.

use tinker_pdf_shape::bidi::Paragraph;
use tinker_pdf_shape::graphite::JustifyAttribute;
use tinker_pdf_shape::shape::itemize;
use tinker_pdf_shape::Justified;

/// This repository's own face of boxes, compiled from the `justify.gdl`
/// beside it.
const COMPILED: &[u8] = include_bytes!("graphite_compiled/justify.ttf");

/// `text` shaped through `shaper` as the one run it is, and what the justify
/// call makes of it for `width`; the call's own account of it held to its
/// glyphs.
fn justify_through(shaper: &Shaper<'_>, text: &str, width: i32) -> (ShapedRun, Justified) {
    let paragraph = Paragraph::new(text, BaseDirection::Auto);
    let runs = itemize(text, &paragraph);
    assert_eq!(runs.len(), 1, "{text:?} is one run");
    let shaped = shaper.shape(text, &runs[0]);
    let justified = shaper.justify(text, &runs[0], &shaped, width);
    let (run, taken) = (justified.run(), justified.taken());
    assert_eq!(run.advance() - shaped.advance(), taken, "what it says");
    assert!(
        taken == 0 || (taken.signum() == width.signum() && taken.abs() <= width.abs()),
        "{taken} of {width}"
    );
    assert_eq!(
        run.glyphs().iter().filter(|g| g.inserted).count(),
        justified.inserted(),
        "what it says was inserted"
    );
    assert_eq!(justified.priority(), None, "no priority of a JSTF took it");
    (shaped, justified)
}

/// [`justify_through`] over the face `bytes`.
fn justify_line(bytes: &[u8], text: &str, width: i32) -> (ShapedRun, Justified) {
    let sfnt = Sfnt::parse(bytes).expect("the face parses");
    justify_through(&Shaper::new(&sfnt), text, width)
}

/// Each glyph of a run and its advance.
fn widths(run: &ShapedRun) -> Vec<(u16, i32)> {
    run.glyphs()
        .iter()
        .map(|g| (g.glyph, g.x_advance))
        .collect()
}

/// `text` justified by `width` through the face `bytes`, nothing refused:
/// each glyph and its advance.
fn line_of(bytes: &[u8], text: &str, width: i32) -> Vec<(u16, i32)> {
    let (_, justified) = justify_line(bytes, text, width);
    let warnings = justified.run().warnings();
    assert!(warnings.is_empty(), "{warnings:?}");
    widths(justified.run())
}

/// The compiled face's code and glyphs, against the GDL it was compiled
/// from: the numbers its instructions give the justification attributes at
/// each level and `JustifyMode`, and the glyph attributes its level's record
/// names, a stretch in two of them.
#[test]
fn the_compiled_faces_code_numbers_what_a_line_is_justified_by() {
    let limits = Limits::DEFAULT;
    let sfnt = Sfnt::parse(COMPILED).expect("the compiled face parses");
    let tables = Tables::parse(&sfnt, &limits).expect("a description");
    let silf = graphite::Silf::parse(tables.silf()).expect("its Silf reads");
    let description = silf.description(0).expect("its description");
    assert_eq!(silf.compiler_version(), Some(0x0004_0002));
    assert_eq!(
        (
            description.passes,
            description.justification,
            description.positioning
        ),
        (3, 1, 2),
        "a substitution, a justification and a positioning pass"
    );
    let bounds = Bounds::of(&description, 0);
    let ops = |pass: u8, block: Block| -> Vec<Op> {
        let read = description
            .pass(usize::from(pass), &limits)
            .expect("the pass reads");
        let code = match block {
            Block::Constraint(rule) => read.constraint(rule),
            Block::Action(rule) => read.action(rule),
            Block::PassConstraint => read.pass_constraint(),
        };
        let code = code.expect("a block of the pass");
        machine::check(code, Site { pass, block }, &bounds, &limits)
            .unwrap_or_else(|refusal| panic!("pass {pass}: {refusal:?}"))
            .instructions()
            .iter()
            .map(|instruction| instruction.op)
            .collect()
    };

    // `if (JustifyMode == JMODE_NORMAL)` and `== JMODE_JUSTIFY`.
    let mode = Op::PushProcessState {
        state: ProcessState::JustifyMode,
    };
    assert_eq!(
        ops(0, Block::Constraint(0)),
        vec![
            mode,
            Op::Push(JustifyMode::Normal.number()),
            Op::Equal,
            Op::PopReturn
        ]
    );
    assert_eq!(
        ops(2, Block::Constraint(0)),
        vec![
            mode,
            Op::Push(JustifyMode::Justify.number()),
            Op::Equal,
            Op::PopReturn
        ]
    );

    // `_ {justify.width < justify.stretch}`, the level left out.
    let read = |level, attribute| Op::PushSlotAttribute {
        attribute: SlotAttribute::Justify(level, attribute),
        slot: 0,
    };
    assert_eq!(
        ops(1, Block::Constraint(0))[4..7],
        [
            read(0, JustifyAttribute::Width),
            read(0, JustifyAttribute::Stretch),
            Op::Less
        ]
    );
    // Rules 1 to 4: `_ {justify.X.stretch > 1m && justify.X.shrink > 1m &&
    // justify.X.step > 1m && justify.X.weight > 1 && justify.X.width > 1m}`,
    // for each level X.
    for level in 0..graphite::JUSTIFY_LEVELS {
        let code = ops(1, Block::Constraint(u16::from(level) + 1));
        let named: Vec<Op> = code
            .iter()
            .copied()
            .filter(|op| matches!(op, Op::PushSlotAttribute { .. }))
            .collect();
        let stated: Vec<Op> = JustifyAttribute::ALL
            .iter()
            .map(|attribute| read(level, *attribute))
            .collect();
        assert_eq!(named, stated, "level {level}");
    }
    // `(g_space g_a) { adv.x += justify.width; justify.width = 0 }`.
    let width = SlotAttribute::Justify(0, JustifyAttribute::Width);
    assert_eq!(
        ops(2, Block::Action(1)),
        vec![
            Op::PutCopy { slot: 0 },
            read(0, JustifyAttribute::Width),
            Op::AddAttribute {
                attribute: SlotAttribute::AdvanceX
            },
            Op::Push(0),
            Op::SetAttribute { attribute: width },
            Op::Next,
            Op::ReturnZero
        ]
    );

    // Each attribute's number names it alone, and none of the numbers names
    // another.
    let numbers: Vec<u8> = (0..graphite::JUSTIFY_LEVELS)
        .flat_map(|level| JustifyAttribute::ALL.map(|of| SlotAttribute::Justify(level, of)))
        .map(SlotAttribute::number)
        .collect();
    assert_eq!(numbers, (25..45).collect::<Vec<u8>>());

    // The one level record, and what each glyph states through it: the
    // space's stretch of `aw * 9000`, more than a `SHORT` holds, in two
    // attributes.
    assert_eq!(
        description.levels,
        vec![graphite::JustificationLevel {
            stretch: 4,
            shrink: 12,
            step: 16,
            weight: 20,
            runto: 0
        }]
    );
    assert_eq!(description.stretch_high(0), Some(8));
    let attributes = tables.attributes(&limits).expect("both").expect("readable");
    let glyph = |c: char| sfnt.glyph_for_char(c).expect("a character it maps");
    let stated = |c: char, number: u16| attributes.lookup(glyph(c), number).expect("reads");
    assert_eq!(250 * 9000, (0x0022 << 16) | 0x5510);
    assert_eq!((stated(' ', 4), stated(' ', 8)), (0x5510, 0x0022));
    assert_eq!((stated(' ', 12), stated(' ', 20)), (250 / 4, 10));
    assert_eq!((stated('a', 4), stated('a', 16)), (150, 150));
    // A weight a glyph does not state is written as the default 1.
    assert_eq!(stated('a', 20), 1);
    // Four levels' worth of each attribute, one kind after another, the high
    // words of the stretches after the stretches.
    for ((level, base), c) in [(0u16, 10i16), (1, 20), (2, 30), (3, 40)]
        .into_iter()
        .zip("nopq".chars())
    {
        let kinds = [4, 8, 12, 16, 20].map(|kind| stated(c, kind + level));
        assert_eq!(
            kinds,
            [base + 1, 0, base + 2, base + 3, base + 4],
            "level {level}"
        );
    }
}

/// The compiled face shaped and justified, against its GDL: `ae` a ligature
/// where no line is justified, and where one is, undone for the 150 units it
/// is narrower by and for no other width; a space widened by all the letters'
/// steps leave, and narrowed to three quarters.
#[test]
fn a_line_in_the_compiled_face_is_justified_as_its_source_says() {
    let sfnt = Sfnt::parse(COMPILED).expect("the compiled face parses");
    let glyph = |c: char| sfnt.glyph_for_char(c).expect("a character it maps");
    let (space, a, e, ae) = (glyph(' '), glyph('a'), glyph('e'), glyph('æ'));

    let (shaped, justified) = justify_line(COMPILED, "ae", 150);
    assert_eq!(widths(&shaped), vec![(ae, 900)]);
    assert_eq!(widths(justified.run()), vec![(a, 500), (e, 550)]);
    assert_eq!(justified.taken(), 150);
    let clusters: Vec<u32> = justified.run().glyphs().iter().map(|g| g.cluster).collect();
    assert_eq!(clusters, vec![0, 1], "each letter is its own again");
    assert_eq!(line_of(COMPILED, "ae", 149), vec![(ae, 900)]);
    assert_eq!(line_of(COMPILED, "ae", 1000), vec![(a, 500), (e, 550)]);

    // The letters are due a twelfth of 1000 each, less than their step, so
    // the space has it all; 1800 leaves each letter a step.
    assert_eq!(
        line_of(COMPILED, "a a", 1000),
        vec![(a, 500), (space, 1250), (a, 500)]
    );
    assert_eq!(
        line_of(COMPILED, "a a", 1800),
        vec![(a, 650), (space, 1750), (a, 650)]
    );
    assert_eq!(
        line_of(COMPILED, "a a", -100),
        vec![(a, 500), (space, 188), (a, 500)]
    );
    // Its stretch, past what 16 bits hold.
    assert_eq!(line_of(COMPILED, "e e", 2_000_000)[1], (space, 2_000_250));
}

/// The glyph attribute the manual's examples keep a width of their own in:
/// `kStretch`, and what a wide glyph or a ligature differs by.
const STRETCH_BY: u8 = 20;
/// The second.
const DIFFERS_BY: u8 = 21;

/// The GDL manual's justification examples (6.5), each transcribed as the
/// glyph attributes and rules it states and counted: the line each makes is
/// the one the manual's text describes.
#[test]
fn a_line_is_justified_by_its_faces_levels() {
    let mut held = 0usize;
    // `justify.width` and `justify.stretch` at level 0.
    let (stretch, width) = (25u8, 29u8);
    let by_kerning = |glyphs: &[u16], count: u16| LinePasses {
        positioning: vec![compile(&[kern_by_width(glyphs, 0)], count, 5, 0)],
        ..LinePasses::default()
    };

    // 6.5.4: `gSpace {justify {stretch = aw * 9000; shrink = aw / 4}}`, "a
    // space character can be stretched to 10 times its natural width … and
    // shrunk to 75%". Space 1, 250 wide; letter 2. What it is given is turned
    // into its advance by 6.5.5's `someGlyph {adv.x += justify.width;
    // justify.width = 0}` under `JustifyMode == JMODE_JUSTIFY`.
    let space = LineGlyph::of(' ', 250).states(
        0,
        Stated {
            stretch: 250 * 9000,
            shrink: 250 / 4,
            ..Stated::default()
        },
    );
    let face = justifying_face(
        &[space, LineGlyph::of('n', 500)],
        1,
        by_kerning(&[1], 3),
        &[vec![0]],
    )
    .build();
    assert_eq!(line_of(&face, "n n", 0), vec![(2, 500), (1, 250), (2, 500)]);
    assert_eq!(
        line_of(&face, "n n", 9 * 250),
        vec![(2, 500), (1, 10 * 250), (2, 500)]
    );
    assert_eq!(
        line_of(&face, "n n", 1_000_000),
        vec![(2, 500), (1, 1_000_250), (2, 500)]
    );
    assert_eq!(
        line_of(&face, "n n", -200),
        vec![(2, 500), (1, 250 - 62), (2, 500)]
    );
    held += 1;

    // 6.5.4: `gKashida {incWidth = aw}; clsLetter {justify {stretch =
    // gKashida.incWidth * 5; step = gKashida.incWidth}}`, which "permits the
    // insertion of up to 5 kashidas", "in strict multiples of the width of
    // the kashida". Letters 1 and 2, kashida 3, 100 wide; inserted by
    // 6.5.6.1's rule, below.
    let letter = |c: char| {
        LineGlyph::of(c, 500).states(
            0,
            Stated {
                stretch: 100 * 5,
                step: 100,
                ..Stated::default()
            },
        )
    };
    let face = justifying_face(
        &[letter('a'), letter('b'), LineGlyph::unmapped(100)],
        1,
        LinePasses {
            justification: vec![compile(&[insert_by_width(&[1, 2], 0, 100)], 4, 30, 5)],
            ..LinePasses::default()
        },
        &[vec![3]],
    )
    .build();
    for (asked, inserted) in [(99, 0), (100, 1), (370, 3), (500, 5), (1000, 5)] {
        let (_, justified) = justify_line(&face, "a", asked);
        assert_eq!(justified.inserted(), inserted, "for {asked}");
        assert_eq!(justified.taken(), i32::try_from(inserted).unwrap() * 100);
    }
    // Two letters due 185 each have one apiece, and the first the third.
    assert_eq!(
        line_of(&face, "ab", 370),
        vec![(1, 500), (3, 100), (3, 100), (2, 500), (3, 100)]
    );
    held += 1;

    // 6.5.5: the wide glyph in the place of the standard one, and the rest
    // kerned. `gStandard {wideGlyphDiff = gWide.aw – aw; justify.stretch =
    // wideGlyphDiff + 100m}`; in the justification table `gStandard > gWide
    // {justify.width -= wideGlyphDiff} / _ {justify.width >=
    // wideGlyphDiff}`; in the positioning table `(gStandard gWide) {adv.x +=
    // justify.width; justify.width = 0}`. Standard 1, 500 wide; wide 2, 700.
    let standard = LineGlyph::of('a', 500)
        .states(
            0,
            Stated {
                stretch: 200 + 100,
                ..Stated::default()
            },
        )
        .with(u16::from(DIFFERS_BY), 200);
    let widen = rule_of(
        0,
        &[&[1]],
        vec![0x22, 0, 7, 0x28, width, 0, 0x29, DIFFERS_BY, 0, 0x18, 0x30],
        vec![0x1C, 0, 0x29, DIFFERS_BY, 0, 0x25, width, 0x19, 0x31],
    );
    let kern = RuleSpec {
        constraint: vec![],
        ..kern_by_width(&[1, 2], 0)
    };
    let face = justifying_face(
        &[standard, LineGlyph::unmapped(700)],
        1,
        LinePasses {
            justification: vec![compile(&[widen], 3, 5, 0)],
            positioning: vec![compile(&[kern], 3, 5, 0)],
            ..LinePasses::default()
        },
        &[vec![2]],
    )
    .build();
    assert_eq!(line_of(&face, "a", 0), vec![(1, 500)]);
    assert_eq!(line_of(&face, "a", 250), vec![(2, 750)]);
    // "The assigned width may be less than wideGlyphDiff, in which case all
    // the stretch will be handled by rule 2."
    assert_eq!(line_of(&face, "a", 150), vec![(1, 650)]);
    assert_eq!(line_of(&face, "a", 900), vec![(2, 800)]);
    held += 1;

    // 6.5.6.1: kashidas "until all the assigned width has been accounted
    // for", as many as a feature allows. `clsCanTakeKashida {kStretch =
    // gKashida.xAdv; justify.step = kStretch}`; in the substitution table
    // `if (stretch == maximum) clsCanTakeKashida {justify.stretch = kStretch
    // * 5}`, `* 3` for `medium` and `* 1` for `minimum`; in the
    // justification table, under `MaxRuleLoop = 30`, `clsCanTakeKashida _ >
    // @1 {justify.width -= kStretch} gKashida:1 / ^ _ {justify.width >=
    // kStretch} _`. Letter 1, letter 2 that takes none, kashida 3, 80 wide.
    let letter = LineGlyph::of('a', 500)
        .states(
            0,
            Stated {
                step: 80,
                ..Stated::default()
            },
        )
        .with(u16::from(STRETCH_BY), 80);
    let allow = |setting: u8, times: u8| {
        rule_of(
            0,
            &[&[1]],
            vec![0x2B, 0, 0, 0x01, setting, 0x13, 0x30],
            vec![
                0x1E, 0, 0x29, STRETCH_BY, 0, 0x01, times, 0x08, 0x23, stretch, 0x19, 0x31,
            ],
        )
    };
    let insert = rule_of(
        0,
        &[&[1]],
        vec![0x22, 0, 7, 0x28, width, 0, 0x29, STRETCH_BY, 0, 0x18, 0x30],
        vec![
            0x1E, 0, 0x29, STRETCH_BY, 0, 0x25, width, 0x19, 0x1F, 0x1C, 0, 0x21, 1, 0, 0x19, 0x01,
            0xFE, 0x30,
        ],
    );
    // `stretch`: none, minimum, medium and maximum, 0 to 3, none its default.
    let feat = feat_table(&[(id(b"strh"), 0x8000, &[0, 1, 2, 3])]);
    let face = justifying_face(
        &[letter, LineGlyph::of('b', 500), LineGlyph::unmapped(80)],
        1,
        LinePasses {
            substitution: vec![compile(&[allow(3, 5), allow(2, 3), allow(1, 1)], 4, 5, 0)],
            justification: vec![compile(&[insert], 4, 30, 5)],
            ..LinePasses::default()
        },
        &[vec![3]],
    )
    .with(b"Feat", feat)
    .build();
    let sfnt = Sfnt::parse(&face).expect("the face parses");
    for (setting, asked, inserted) in [
        (3, 1000, 5),
        (3, 250, 3),
        (3, 239, 2),
        (2, 1000, 3),
        (1, 1000, 1),
        (0, 1000, 0),
    ] {
        let settings = [(Tag::new(b"strh"), setting)];
        let shaper = Shaper::new(&sfnt).with_settings(&settings);
        let (_, justified) = justify_through(&shaper, "ab", asked);
        let mut line = vec![(1, 500)];
        line.extend(vec![(3, 80); inserted]);
        line.push((2, 500));
        assert_eq!(widths(justified.run()), line, "{setting} for {asked}");
        assert!(justified.run().warnings().is_empty());
    }
    held += 1;

    // 6.5.6.2: a ligature made where the line is not stretched and left
    // undone where it is. `g_a {ligDiff = advancewidth + g_e.xAdv –
    // g_ae.xAdv; kStretch = 150m}` and the same of `g_o` with 200m; in the
    // substitution table, `clsMakesLigWithE g_e > clsELig:(1 2) _` where
    // `JustifyMode` is `JMODE_NORMAL`, and where it is `JMODE_JUSTIFY`
    // `clsMakesLigWithE {justify {stretch = ligDiff + kStretch; step =
    // ligDiff}} g_e` and `clsMakesLigWithE {justify.stretch = kStretch}`; in
    // the justification table `clsMakesLigWithE g_e > clsELig:(1 2) _ / _
    // {justify.width < justify.stretch} _` and `clsMakesLigWithE
    // {justify.width -= ligDiff} g_e / _ {justify.width >= justify.stretch}
    // _`; in the positioning table `clsMakesLigWithE {kern.x =
    // justify.width}`. a 1, 500 wide, o 2, 520, e 3, 550, æ 4, 900, œ 5, 870.
    let of = |c: char, advance: u16, differs: i16, stretch: i16| {
        LineGlyph::of(c, advance)
            .with(u16::from(DIFFERS_BY), differs)
            .with(u16::from(STRETCH_BY), stretch)
    };
    let glyphs = [
        of('a', 500, 150, 150),
        of('o', 520, 200, 200),
        LineGlyph::of('e', 550),
        of('æ', 900, 150, 190),
        of('œ', 870, 200, 210),
    ];
    let ligate = vec![0x1D, 0, 0, 1, 0x21, 2, 0, 1, 0x19, 0x20, 0x19, 0x31];
    let step = 27u8;
    let could = vec![
        0x1E, 0, 0x29, DIFFERS_BY, 0, 0x29, STRETCH_BY, 0, 0x06, 0x23, stretch, 0x29, DIFFERS_BY,
        0, 0x23, step, 0x19, 0x1E, 0, 0x19, 0x31,
    ];
    let otherwise = vec![0x1E, 0, 0x29, STRETCH_BY, 0, 0x23, stretch, 0x19, 0x31];
    // The tests of `justify.width` against `justify.stretch`, joined to the
    // mode's as the compiler joins them.
    let against = |compare: u8| {
        vec![
            0x36, 1, 0x01, 2, 0x13, 0x22, 0, 7, 0x28, width, 0, 0x28, stretch, 0, compare, 0x10,
            0x30,
        ]
    };
    let undone = vec![
        0x1E, 0, 0x29, DIFFERS_BY, 0, 0x25, width, 0x19, 0x1E, 0, 0x19, 0x31,
    ];
    let kern = vec![
        0x1E, 0, 0x28, width, 0, 0x23, 20, 0x28, width, 0, 0x24, 0, 0x19, 0x31,
    ];
    let first: &[u16] = &[1, 2];
    let face = justifying_face(
        &glyphs,
        1,
        LinePasses {
            substitution: vec![compile(
                &[
                    rule_of(0, &[first, &[3]], mode_is(0), ligate.clone()),
                    rule_of(0, &[first, &[3]], mode_is(2), could),
                    rule_of(0, &[first], mode_is(2), otherwise),
                ],
                6,
                5,
                0,
            )],
            justification: vec![compile(
                &[
                    rule_of(0, &[first, &[3]], against(0x15), ligate),
                    rule_of(0, &[first, &[3]], against(0x18), undone),
                ],
                6,
                5,
                0,
            )],
            positioning: vec![compile(&[rule_of(0, &[first], mode_is(2), kern)], 6, 5, 0)],
        },
        &[vec![1, 2], vec![4, 5]],
    )
    .build();
    assert_eq!(line_of(&face, "ae", 0), vec![(4, 900)]);
    assert_eq!(line_of(&face, "oe", 0), vec![(5, 870)]);
    // Undone, which is 150 of it, and kerned by the rest.
    let (_, justified) = justify_line(&face, "ae", 300);
    assert_eq!(
        justified.run().glyphs(),
        &[drawn(1, 0, 650, 150, 0), drawn(3, 1, 550, 0, 0)]
    );
    assert_eq!(line_of(&face, "oe", 500), vec![(2, 720), (3, 550)]);
    // "If in fact the ligature is created", what it was given is lost, and
    // the line is no wider for it: the call takes nothing.
    let (shaped, justified) = justify_line(&face, "ae", 299);
    assert_eq!(justified.run().glyphs(), shaped.glyphs());
    assert_eq!(justified.taken(), 0);
    // "Otherwise assign the normal kerning stretch value."
    let (_, justified) = justify_line(&face, "a", 90);
    assert_eq!(justified.run().glyphs(), &[drawn(1, 0, 590, 90, 0)]);
    assert_eq!(line_of(&face, "a", 400), vec![(1, 650)]);
    held += 1;

    // 6.5.2: "The Graphite system provides basic white-space justification,
    // involving the capacity to stretch white space up to 100 times its
    // natural width and shrink it to 75%", which a description that states
    // no level has. "This happens automatically" for the white space at the
    // line's end (6.5.4.1), which takes none. Space 1, 250 wide; letter 2.
    let plain = [LineGlyph::of(' ', 250), LineGlyph::of('n', 500)];
    let face = justifying_face(&plain, 0, LinePasses::default(), &[vec![0]]).build();
    assert_eq!(
        line_of(&face, "n n", 1000),
        vec![(2, 500), (1, 1250), (2, 500)]
    );
    assert_eq!(
        line_of(&face, "n n", 100_000),
        vec![(2, 500), (1, 100 * 250), (2, 500)]
    );
    assert_eq!(
        line_of(&face, "n n", -100),
        vec![(2, 500), (1, 250 - 62), (2, 500)]
    );
    assert_eq!(
        line_of(&face, "n n  ", 1000),
        vec![(2, 500), (1, 1250), (2, 500), (1, 250), (1, 250)]
    );
    held += 1;

    assert_eq!(held, 6, "the justification examples the design counts");
}

/// A line's width is shared by weight among what can take it: a glyph past
/// its stretch takes that and the others the rest, and a glyph with a step
/// the whole steps in its share, the glyphs with none taking up the
/// rounding, or, where they have no room for it, a further step; so the line
/// comes out as wide as was asked wherever its glyphs allow, and never wider.
#[test]
fn a_lines_width_is_shared_by_weight_and_in_steps() {
    let states = |c: char, stretch: i32, step: i16, weight: i16| {
        LineGlyph::of(c, 500).states(
            0,
            Stated {
                stretch,
                step,
                weight,
                ..Stated::default()
            },
        )
    };
    let glyphs = [
        states('a', 1000, 0, 0),
        states('b', 1000, 0, 3),
        states('c', 100, 0, 255),
        states('d', 950, 300, 0),
        // The manual's own: `gSpace {justify {stretch = aw * 9000; weight =
        // 10}} clsWordForming {justify.stretch = 100m}`.
        states(' ', 500 * 9000, 0, 10),
        states('w', 100, 0, 0),
        states('m', 9000, 0, 255),
        // Past the maximum, which is 255.
        states('n', 9000, 0, 1000),
        // Nothing to take, and less than nothing.
        states('x', 0, 0, 200),
        states('y', -400, 0, 200),
        states('z', 400, 0, -5),
    ];
    let every: Vec<u16> = (1..=11).collect();
    let face = justifying_face(
        &glyphs,
        1,
        LinePasses {
            positioning: vec![compile(&[kern_by_width(&every, 0)], 12, 5, 0)],
            ..LinePasses::default()
        },
        &[vec![0]],
    )
    .build();
    let gains = |text: &str, width: i32| -> Vec<i32> {
        line_of(&face, text, width)
            .iter()
            .map(|(_, advance)| advance - 500)
            .collect()
    };
    // By weight, a glyph that states none weighing 1.
    assert_eq!(gains("ab", 400), vec![100, 300]);
    assert_eq!(gains("aab", 1000), vec![200, 200, 600]);
    // What no share comes to a unit of goes a unit each, the first first.
    assert_eq!(gains("ab", 401), vec![101, 300]);
    assert_eq!(gains("aaa", 11), vec![4, 4, 3]);
    // One past its stretch takes that; the rest is shared by the others.
    assert_eq!(gains("abc", 1000), vec![225, 675, 100]);
    assert_eq!(gains("ab", 1900), vec![900, 1000]);
    // More than they can all take: each takes all it can.
    assert_eq!(gains("abc", 5000), vec![1000, 1000, 100]);
    // Whole steps of a share, and what they leave to the glyph with none.
    assert_eq!(gains("ad", 1000), vec![700, 300]);
    // Where that has no room for them, a further step, and it takes less.
    assert_eq!(gains("cd", 350), vec![50, 300]);
    assert_eq!(gains("cdd", 990), vec![90, 600, 300]);
    // With no such glyph, a step each while one fits, the furthest below its
    // share first; then the line comes out short, and never wide.
    assert_eq!(gains("dd", 1000), vec![600, 300]);
    assert_eq!(gains("dd", 599), vec![300, 0]);
    assert_eq!(gains("dd", 299), vec![0, 0]);
    // Its stretch is not a whole number of its steps, and it takes three.
    assert_eq!(gains("d", 5000), vec![900]);
    // The manual's space, ten times a letter's share.
    assert_eq!(gains("w w", 120), vec![10, 100, 10]);
    assert_eq!(gains("w w", 5000), vec![100, 4800, 100]);
    assert_eq!(gains("mn", 900), vec![450, 450], "the maximum weight");
    // A glyph that states no stretch, or one below nothing, takes none, and
    // so does one weighing less than nothing.
    assert_eq!(gains("xayz", 900), vec![0, 900, 0, 0]);
    assert_eq!(gains("xyz", 900), vec![0, 0, 0]);

    // Every width up to one that fills the line: all of it wherever the
    // glyphs with no step have room for what the steps leave, and where they
    // have not, as many steps as fit and all the room there is.
    let sfnt = Sfnt::parse(&face).expect("the face parses");
    let shaper = Shaper::new(&sfnt);
    for (text, steps, room) in [
        ("abc", 0, 2100),
        ("adbd", 6, 2000),
        ("dcd", 6, 100),
        ("dd", 6, 0),
        ("w dw", 3, i32::MAX),
    ] {
        for asked in (0..4000).step_by(37) {
            let (_, justified) = justify_through(&shaper, text, asked);
            let widest = (0..=steps)
                .map(|step| step * 300)
                .filter(|stepped| *stepped <= asked)
                .map(|stepped| stepped + (asked - stepped).min(room))
                .max();
            assert_eq!(Some(justified.taken()), widest, "{text:?} by {asked}");
        }
    }
}

/// The levels are tried from 1 to 3 and then 0, and the first at which the
/// line's glyphs take the whole of its width is used; where none does, the
/// one that takes the most, the earlier on a tie. Each level's rule here
/// raises the glyphs it widens, so that the level shows.
#[test]
fn a_line_is_justified_at_the_first_level_that_takes_it() {
    let raise = |level: u8| {
        let width = justify_width(level);
        let mut rule = kern_by_width(&[1, 2, 3], level);
        // `_ {justify.X.width != 0}` beside the mode's test.
        rule.constraint = vec![
            0x36, 1, 0x01, 2, 0x13, 0x22, 0, 6, 0x28, width, 0, 0x01, 0, 0x14, 0x10, 0x30,
        ];
        rule.action = vec![
            0x1E,
            0,
            0x28,
            width,
            0,
            0x24,
            0,
            0x01,
            10 * (level + 1),
            0x23,
            21,
            0x19,
            0x31,
        ];
        rule
    };
    let by = |stretch: i32| Stated {
        stretch,
        ..Stated::default()
    };
    // The levels' stretches of the three: a takes the most at 2, b nowhere
    // but at 0, and c the same at 1 and 3.
    let glyphs = [
        LineGlyph::of('a', 500)
            .states(1, by(100))
            .states(2, by(300))
            .states(3, by(200)),
        LineGlyph::of('b', 500).states(0, by(1000)),
        LineGlyph::of('c', 500)
            .states(1, by(250))
            .states(3, by(250)),
    ];
    let face = justifying_face(
        &glyphs,
        4,
        LinePasses {
            positioning: (0..4)
                .map(|level| compile(&[raise(level)], 4, 5, 0))
                .collect(),
            ..LinePasses::default()
        },
        &[vec![0]],
    )
    .build();
    let line = |text: &str, width: i32| -> Vec<(i32, i32)> {
        let (_, justified) = justify_line(&face, text, width);
        assert!(justified.run().warnings().is_empty());
        justified
            .run()
            .glyphs()
            .iter()
            .map(|g| (g.x_advance - 500, g.y_offset))
            .collect()
    };
    assert_eq!(line("a", 100), vec![(100, 20)], "level 1 takes it all");
    assert_eq!(line("a", 101), vec![(101, 30)], "level 2 does");
    assert_eq!(line("a", 900), vec![(300, 30)], "level 2 takes the most");
    assert_eq!(
        line("c", 900),
        vec![(250, 20)],
        "1 and 3 alike: the earlier"
    );
    assert_eq!(line("ab", 90), vec![(90, 20), (0, 0)]);
    assert_eq!(line("ab", 900), vec![(0, 0), (900, 10)], "the last resort");
    assert_eq!(
        line("ab", 9000),
        vec![(0, 0), (1000, 10)],
        "which takes the most of them all"
    );
}

/// A line is narrowed by its glyphs' shrinks, stated as positive numbers, in
/// steps stated as negative ones: a positive step says nothing of a line
/// that is narrowed, nor a negative one of a line that is widened. The
/// manual's wide glyph, `gWide {justify {shrink = aw – gNarrow.xWid; step =
/// -justify.shrink}}`, is exchanged for the narrow one or left.
#[test]
fn a_line_is_narrowed_by_its_glyphs_shrinks() {
    let states = |c: char, stretch: i32, shrink: i16, step: i16| {
        LineGlyph::of(c, 500).states(
            0,
            Stated {
                stretch,
                shrink,
                step,
                weight: 0,
            },
        )
    };
    let wide = LineGlyph::of('w', 700).states(
        0,
        Stated {
            shrink: 200,
            step: -200,
            ..Stated::default()
        },
    );
    let width = justify_width(0);
    // `gWide > gNarrow {justify.width = 0} / _ {justify.width < 0}`.
    let narrow = rule_of(
        0,
        &[&[4]],
        vec![0x22, 0, 6, 0x28, width, 0, 0x01, 0, 0x15, 0x30],
        vec![0x1C, 0, 0x01, 0, 0x23, width, 0x19, 0x31],
    );
    let face = justifying_face(
        &[
            states('a', 0, 100, 0),
            states('b', 0, 300, -100),
            states('c', 300, 90, 100),
            wide,
            LineGlyph::unmapped(500),
            states('d', 300, 0, -100),
        ],
        1,
        LinePasses {
            justification: vec![compile(&[narrow], 7, 5, 0)],
            positioning: vec![compile(&[kern_by_width(&[1, 2, 3, 6], 0)], 7, 5, 0)],
            ..LinePasses::default()
        },
        &[vec![5]],
    )
    .build();
    assert_eq!(line_of(&face, "a", -40), vec![(1, 460)]);
    assert_eq!(line_of(&face, "a", -400), vec![(1, 400)]);
    // Half each is more than a has, and leaves b a step and a half: b takes
    // two, and a the rest.
    assert_eq!(line_of(&face, "ab", -250), vec![(1, 450), (2, 300)]);
    assert_eq!(line_of(&face, "ab", -300), vec![(1, 400), (2, 300)]);
    // Its step is a step of widening: it is narrowed by any amount and
    // widened by hundreds.
    assert_eq!(line_of(&face, "c", -77), vec![(3, 423)]);
    assert_eq!(line_of(&face, "c", 277), vec![(3, 700)]);
    // And this one's a step of narrowing alone.
    assert_eq!(line_of(&face, "d", 277), vec![(6, 777)]);
    assert_eq!(line_of(&face, "d", -277), vec![(6, 500)]);
    for (asked, line) in [
        (-199, vec![(4, 700)]),
        (-200, vec![(5, 500)]),
        (-900, vec![(5, 500)]),
    ] {
        assert_eq!(line_of(&face, "w", asked), line, "for {asked}");
    }
}

/// Part of a run is justified and the rest left as it was shaped: only the
/// glyphs standing for the range are given any of the width, and only what
/// they gained is what the call took. A width of 0 asks for nothing.
#[test]
fn part_of_a_graphite_run_is_justified_and_the_rest_left() {
    let space = LineGlyph::of(' ', 250).states(
        0,
        Stated {
            stretch: 2500,
            ..Stated::default()
        },
    );
    let stated = justifying_face(
        &[space, LineGlyph::of('n', 500)],
        1,
        LinePasses {
            positioning: vec![compile(&[kern_by_width(&[1], 0)], 3, 5, 0)],
            ..LinePasses::default()
        },
        &[vec![0]],
    )
    .build();
    let unstated = justifying_face(
        &[LineGlyph::of(' ', 250), LineGlyph::of('n', 500)],
        0,
        LinePasses::default(),
        &[vec![0]],
    )
    .build();
    for face in [&stated, &unstated] {
        let sfnt = Sfnt::parse(face).expect("the face parses");
        let shaper = Shaper::new(&sfnt);
        let text = "n n n n";
        let paragraph = Paragraph::new(text, BaseDirection::Auto);
        let runs = itemize(text, &paragraph);
        let shaped = shaper.shape(text, &runs[0]);
        let within = |range: std::ops::Range<usize>, width: i32| {
            let justified = shaper.justify_within(text, &runs[0], &shaped, width, range);
            let spaces: Vec<i32> = justified
                .run()
                .glyphs()
                .iter()
                .filter(|g| g.glyph == 1)
                .map(|g| g.x_advance)
                .collect();
            (justified.taken(), spaces)
        };
        assert_eq!(within(0..7, 300), (300, vec![350, 350, 350]));
        assert_eq!(within(2..5, 300), (300, vec![250, 550, 250]));
        assert_eq!(within(0..5, 300), (300, vec![400, 400, 250]));
        assert_eq!(within(2..3, 300), (0, vec![250, 250, 250]), "a letter");
        assert_eq!(within(7..7, 300), (0, vec![250, 250, 250]), "nothing");
        assert_eq!(within(0..7, 0), (0, vec![250, 250, 250]));
    }
}

/// A glyph a justification pass inserts is there to fill the line and marked
/// so, with the cluster its rule gives it; a glyph any other pass inserts is
/// the face drawing its text, in a justified line as in any other; and a
/// glyph a justification pass moves is no more inserted than it was.
#[test]
fn a_justification_passs_glyphs_are_marked_inserted() {
    // Letter 1 followed by a joint, 4, that the substitution pass inserts:
    // `a _ > @1 joint:1`. The justification pass then inserts kashidas, 3,
    // after the letter, and exchanges 5 and 6: `x y > @2 @1`.
    let letter = LineGlyph::of('a', 500).states(
        0,
        Stated {
            stretch: 300,
            step: 100,
            ..Stated::default()
        },
    );
    let joint = rule_of(
        0,
        &[&[1]],
        vec![],
        vec![0x1E, 0, 0x19, 0x1F, 0x1C, 1, 0x21, 1, 0, 0x19, 0x31],
    );
    let exchange = rule_of(
        0,
        &[&[5], &[6]],
        vec![],
        vec![
            0x1E, 1, 0x21, 1, 1, 0x19, 0x1E, 0xFF, 0x21, 1, 0xFF, 0x19, 0x31,
        ],
    );
    let face = justifying_face(
        &[
            letter,
            LineGlyph::of('b', 500),
            LineGlyph::unmapped(100),
            LineGlyph::unmapped(10),
            LineGlyph::of('x', 500),
            LineGlyph::of('y', 510),
        ],
        1,
        LinePasses {
            substitution: vec![compile(&[joint], 7, 5, 0)],
            justification: vec![compile(
                &[insert_by_width(&[1], 0, 100), exchange],
                7,
                30,
                5,
            )],
            ..LinePasses::default()
        },
        &[vec![3], vec![4]],
    )
    .build();
    let marks = |run: &ShapedRun| -> Vec<(u16, u32, bool)> {
        run.glyphs()
            .iter()
            .map(|g| (g.glyph, g.cluster, g.inserted))
            .collect()
    };
    let (shaped, justified) = justify_line(&face, "baxy", 250);
    assert_eq!(
        marks(&shaped),
        vec![
            (2, 0, false),
            (1, 1, false),
            (4, 1, false),
            (5, 2, false),
            (6, 3, false)
        ]
    );
    assert_eq!(
        marks(justified.run()),
        vec![
            (2, 0, false),
            (1, 1, false),
            (3, 1, true),
            (3, 1, true),
            (4, 1, false),
            (6, 2, false),
            (5, 2, false)
        ]
    );
    assert_eq!((justified.taken(), justified.inserted()), (200, 2));
}

/// The width a line is given is the passes' to account for, and a face whose
/// passes do not is left as it was shaped: one whose passes read none of it,
/// one whose passes add twice of it, and one whose passes take it away. A
/// pass whose code is refused is named among the run's warnings, once, and
/// what the others made of the line stands.
#[test]
fn a_run_whose_passes_miss_its_width_is_left_as_it_was() {
    let glyphs = [LineGlyph::of('a', 500).states(
        0,
        Stated {
            stretch: 400,
            ..Stated::default()
        },
    )];
    let face = |justification: Vec<RuleSpec>, positioning: Vec<RuleSpec>| {
        let passes = |rules: Vec<RuleSpec>| -> Vec<PassSpec> {
            rules
                .iter()
                .map(|rule| compile(std::slice::from_ref(rule), 2, 5, 0))
                .collect()
        };
        justifying_face(
            &glyphs,
            1,
            LinePasses {
                justification: passes(justification),
                positioning: passes(positioning),
                ..LinePasses::default()
            },
            &[vec![1]],
        )
        .build()
    };
    let width = justify_width(0);
    let adding = |times: u8| {
        rule_of(
            0,
            &[&[1]],
            mode_is(2),
            vec![
                0x1E, 0, 0x28, width, 0, 0x01, times, 0x08, 0x24, 0, 0x19, 0x31,
            ],
        )
    };
    let left = |bytes: &[u8]| {
        let (shaped, justified) = justify_line(bytes, "aa", 100);
        assert_eq!(justified.run().glyphs(), shaped.glyphs(), "as it was");
        assert!(justified.run().warnings().is_empty(), "nothing refused");
        assert_eq!(justified.taken(), 0);
    };
    left(&face(vec![], vec![]));
    left(&face(vec![], vec![adding(2)]));
    left(&face(vec![], vec![adding(0xFF)]));
    // Half of it is no more than was asked, and is what the line gains.
    let halved = rule_of(
        0,
        &[&[1]],
        mode_is(2),
        vec![0x1E, 0, 0x28, width, 0, 0x01, 2, 0x09, 0x24, 0, 0x19, 0x31],
    );
    let half = face(vec![], vec![halved]);
    assert_eq!(line_of(&half, "aa", 100), vec![(1, 525), (1, 525)]);

    // `NextN`, which the GTF marks unimplemented, in the justification pass.
    let refused = rule_of(0, &[&[1]], vec![], vec![0x1A, 1]);
    let named = Warning::Graphite {
        refusal: Refusal::CodeRefused {
            pass: 0,
            block: Block::Action(0),
            at: 0,
            fault: Fault::Unimplemented(0x1A),
        },
    };
    let (shaped, justified) =
        justify_line(&face(vec![refused.clone()], vec![adding(1)]), "aa", 100);
    assert!(shaped.warnings().is_empty(), "{:?}", shaped.warnings());
    assert_eq!(widths(justified.run()), vec![(1, 550), (1, 550)]);
    assert_eq!(justified.run().warnings(), std::slice::from_ref(&named));
    // Named where the run is left as it was, too.
    let (shaped, justified) = justify_line(&face(vec![refused], vec![]), "aa", 100);
    assert_eq!(justified.run().glyphs(), shaped.glyphs());
    assert_eq!(justified.run().warnings(), std::slice::from_ref(&named));
}

/// What a glyph states is read from its attributes, and a glyph whose
/// attributes cannot be read takes nothing and is named: the rest of the line
/// takes its width without it.
#[test]
fn a_glyph_whose_attributes_cannot_be_read_takes_no_width() {
    let states = |c: char| {
        LineGlyph::of(c, 500).states(
            0,
            Stated {
                stretch: 400,
                ..Stated::default()
            },
        )
    };
    let mut face = justifying_face(
        &[states('a'), states('b')],
        1,
        LinePasses {
            positioning: vec![compile(&[kern_by_width(&[1, 2], 0)], 3, 5, 0)],
            ..LinePasses::default()
        },
        &[vec![0]],
    );
    // Glyph 2's block runs past the end of the `Glat`.
    let glat = face
        .tables
        .iter_mut()
        .find(|(tag, _)| tag == b"Glat")
        .map(|(_, table)| table)
        .expect("its Glat");
    glat.truncate(glat.len() - 2);
    let (shaped, justified) = justify_line(&face.build(), "ab", 300);
    assert!(shaped.warnings().is_empty(), "{:?}", shaped.warnings());
    assert_eq!(widths(justified.run()), vec![(1, 800), (2, 500)]);
    let refusals = justified.run().warnings();
    assert_eq!(refusals.len(), 1, "{refusals:?}");
    assert!(
        matches!(refusals[0], Warning::Graphite { .. }),
        "{refusals:?}"
    );
}

/// A run at an odd level is justified as it is passed, in logical order: its
/// glyphs take their widths from its first character on, and the kashidas
/// inserted after a letter stand on its left.
#[test]
fn a_right_to_left_run_is_justified_in_logical_order() {
    let letter = LineGlyph::of('ا', 500).states(
        0,
        Stated {
            stretch: 200,
            step: 100,
            ..Stated::default()
        },
    );
    let space = LineGlyph::of(' ', 250).states(
        0,
        Stated {
            stretch: 2000,
            weight: 0,
            ..Stated::default()
        },
    );
    let face = justifying_face(
        &[letter, space, LineGlyph::unmapped(100)],
        1,
        LinePasses {
            justification: vec![compile(&[insert_by_width(&[1], 0, 100)], 4, 30, 5)],
            positioning: vec![compile(&[kern_by_width(&[2], 0)], 4, 5, 0)],
            ..LinePasses::default()
        },
        &[vec![3]],
    )
    .build();
    let (shaped, justified) = justify_line(&face, "ا ا", 510);
    assert_eq!(widths(&shaped), vec![(1, 500), (2, 250), (1, 500)]);
    assert_eq!(
        justified
            .run()
            .glyphs()
            .iter()
            .map(|g| (g.glyph, g.cluster, g.x_advance, g.x_offset))
            .collect::<Vec<_>>(),
        vec![
            (1, 0, 500, 0),
            (3, 0, 100, 0),
            (2, 2, 560, 0),
            (1, 3, 500, 0),
            (3, 3, 100, 0)
        ]
    );
    assert_eq!((justified.taken(), justified.inserted()), (510, 2));
}

/// What counts as white space where a description states no level: every
/// character of white space, a no-break space among them, and a glyph that
/// stands for white space alone, however many characters of it; not one that
/// stands for a letter too; and at the line's end none, whichever way the
/// line goes.
#[test]
fn a_face_of_no_level_is_justified_by_its_white_space() {
    // `gSpace gSpace > gWideSpace:(1 2) _` and `gT gSpace > gTSpace:(1 2) _`.
    let join = |first: u16, class: u8| {
        rule_of(
            0,
            &[&[first], &[1]],
            vec![],
            vec![0x1C, class, 0x21, 2, 0, 1, 0x19, 0x20, 0x19, 0x31],
        )
    };
    let face = justifying_face(
        &[
            LineGlyph::of(' ', 250),
            LineGlyph::of('n', 500),
            LineGlyph::of('t', 300),
            LineGlyph::of('\u{A0}', 250),
            LineGlyph::unmapped(480),
            LineGlyph::unmapped(520),
            LineGlyph::of('א', 500),
        ],
        0,
        LinePasses {
            substitution: vec![compile(&[join(1, 0), join(3, 1)], 8, 5, 0)],
            ..LinePasses::default()
        },
        &[vec![5], vec![6]],
    )
    .build();
    // Two spaces drawn by one glyph are white space; `t` and a space are
    // not.
    assert_eq!(
        line_of(&face, "n\u{A0}n  nt n", 400),
        vec![
            (2, 500),
            (4, 450),
            (2, 500),
            (5, 680),
            (2, 500),
            (6, 520),
            (2, 500)
        ]
    );
    assert_eq!(
        line_of(&face, "nt n", 400),
        vec![(2, 500), (6, 520), (2, 500)],
        "nothing takes any"
    );
    assert_eq!(
        line_of(&face, " n n ", 400),
        vec![(1, 450), (2, 500), (1, 450), (2, 500), (1, 250)],
        "white space before the text is the line's own"
    );
    assert_eq!(
        line_of(&face, "א א ", 400),
        vec![(7, 500), (1, 650), (7, 500), (1, 250)]
    );
    assert_eq!(line_of(&face, "   ", 400), vec![(5, 480), (1, 250)]);
}

/// What a line of several runs asks before it is shared: whether a run's
/// face states how it is justified, and what each glyph of its part of the
/// text can take, at every level that states anything, in the order the
/// levels are tried.
#[test]
fn a_runs_stretches_are_what_its_faces_levels_state() {
    let by = |stretch: i32, step: i16, weight: i16| Stated {
        stretch,
        step,
        weight,
        ..Stated::default()
    };
    let glyphs = [
        LineGlyph::of('a', 500).states(2, by(100, 0, 3)),
        // A stretch of three steps and a half, and a weight past the maximum.
        LineGlyph::of('b', 500)
            .states(2, by(105, 30, 5))
            .states(3, by(70_000, 0, 999)),
        LineGlyph::of('c', 500).states(0, by(40, 0, 0)),
        LineGlyph::of('n', 500),
        LineGlyph::of('d', 500).states(1, by(-8, 0, 1)),
    ];
    let stated = justifying_face(&glyphs, 4, LinePasses::default(), &[vec![0]]).build();
    let take = |bytes: &[u8], text: &str, within: std::ops::Range<usize>| {
        let sfnt = Sfnt::parse(bytes).expect("the face parses");
        let shaper = Shaper::new(&sfnt);
        let paragraph = Paragraph::new(text, BaseDirection::Auto);
        let run = &itemize(text, &paragraph)[0];
        let stretches: Vec<(u8, i64, i64)> = shaper
            .stretches(text, run, &within)
            .iter()
            .map(|stretch| (stretch.rank, stretch.most, stretch.weight))
            .collect();
        (shaper.states_justification(run), stretches)
    };
    // Levels 1, 2, 3 and 0 are tried in that order: ranks 0 to 3.
    assert_eq!(
        take(&stated, "abncd", 0..5),
        (
            true,
            vec![(1, 100, 3), (1, 90, 5), (2, 70_000, 255), (3, 40, 1)]
        )
    );
    assert_eq!(
        take(&stated, "abncd", 1..2),
        (true, vec![(1, 90, 5), (2, 70_000, 255)])
    );
    assert_eq!(take(&stated, "nn", 0..2), (true, vec![]));
    // A face that states no level, one that is not shaped through its
    // passes, and one with no description to read.
    let unstated = justifying_face(&glyphs[3..4], 0, LinePasses::default(), &[vec![0]]);
    assert_eq!(take(&unstated.build(), "nn", 0..2), (false, vec![]));
    let opentype = justifying_face(&glyphs, 4, LinePasses::default(), &[vec![0]])
        .with(b"GSUB", fi_ligature())
        .build();
    assert_eq!(take(&opentype, "ab", 0..2), (false, vec![]));
    assert_eq!(take(&graphite_face().build(), "fi", 0..2), (false, vec![]));
    assert_eq!(
        take(COMPILED, "a e", 0..3),
        (true, vec![(0, 150, 1), (0, 250 * 9000, 10)])
    );
}

/// A line cut into runs is justified as the line whole: its width shared over
/// the runs' stretches, and each run justified by its share at the level the
/// line is, every glyph is as wide as it is in the one run — also where a
/// run's own first level could take its share, and the line's could not.
#[test]
fn a_line_of_several_runs_is_justified_as_one_run() {
    let by = |stretch: i32, weight: i16| Stated {
        stretch,
        weight,
        ..Stated::default()
    };
    let glyphs = [
        LineGlyph::of(' ', 250).states(0, by(250 * 9000, 10)),
        LineGlyph::of('a', 500)
            .states(1, by(300, 0))
            .states(0, by(60, 0)),
        LineGlyph::of('b', 500)
            .states(1, by(900, 2))
            .states(0, by(600, 4)),
        LineGlyph::of('n', 500),
    ];
    let face = justifying_face(
        &glyphs,
        2,
        LinePasses {
            positioning: vec![
                compile(&[kern_by_width(&[2, 3], 1)], 5, 5, 0),
                compile(&[kern_by_width(&[1, 2, 3], 0)], 5, 5, 0),
            ],
            ..LinePasses::default()
        },
        &[vec![0]],
    )
    .build();
    let sfnt = Sfnt::parse(&face).expect("the face parses");
    let shaper = Shaper::new(&sfnt);
    let mut otherwise = 0;
    for (runs, width, rank) in [
        (&["ab", "ba n"][..], 900, 0),
        (&["ab", "ba n"], 2_400, 0),
        (&["ab ", "n", " ba", " a"], 700, 0),
        // More than level 1 can take: level 0 takes it, of "ab" too, whose
        // part of it level 1 could take.
        (&["ab ", "n", " ba", " a"], 60_000, 1),
        (&["ab", "n n n"], 1_300, 1),
        (&["n a n", " n n n "], 9_000, 1),
        (&["n", "nn"], 100, 0),
    ] {
        let whole = runs.concat();
        let line: Vec<i32> = line_of(&face, &whole, width)
            .iter()
            .map(|(_, advance)| *advance)
            .collect();
        let one = |text: &str| {
            let paragraph = Paragraph::new(text, BaseDirection::LeftToRight);
            itemize(text, &paragraph).remove(0)
        };
        let stretches: Vec<Vec<graphite::Stretch>> = runs
            .iter()
            .map(|text| shaper.stretches(text, &one(text), &(0..text.len())))
            .collect();
        let (at, shares) = graphite::share_line(&stretches, i64::from(width));
        assert_eq!(at, rank, "{runs:?} by {width}");
        assert!(shares.iter().sum::<i64>() <= i64::from(width));
        let mut parts = Vec::new();
        for (text, share) in runs.iter().zip(shares) {
            let run = one(text);
            let shaped = shaper.shape(text, &run);
            let share = i32::try_from(share).expect("no more than the line");
            let within = 0..text.len();
            let justified = shaper.justify_at(text, &run, &shaped, share, within, rank);
            let alone = shaper.justify(text, &run, &shaped, share);
            otherwise += usize::from(alone.run().glyphs() != justified.run().glyphs());
            parts.extend(justified.run().glyphs().iter().map(|g| g.x_advance));
        }
        assert_eq!(parts.len(), line.len());
        for (part, glyph) in parts.iter().zip(&line) {
            // To the unit the shares are rounded down to.
            assert!((part - glyph).abs() <= 1, "{runs:?}: {parts:?}, {line:?}");
        }
    }
    assert!(otherwise > 0, "no run would have taken another level alone");

    // At a level the face does not state, and in a run that is not shaped
    // through its passes, nothing is taken.
    let text = "ab n";
    let paragraph = Paragraph::new(text, BaseDirection::LeftToRight);
    let run = &itemize(text, &paragraph)[0];
    let shaped = shaper.shape(text, run);
    let taken = |shaper: &Shaper<'_>, rank| {
        let shaped = shaper.shape(text, run);
        let justified = shaper.justify_at(text, run, &shaped, 900, 0..text.len(), rank);
        if justified.taken() == 0 {
            assert_eq!(justified.run().glyphs(), shaped.glyphs());
        }
        justified.taken()
    };
    assert_eq!(shaped.glyphs().len(), 4);
    assert_eq!(
        [0, 1, 2, 255].map(|rank| taken(&shaper, rank)),
        [900, 900, 0, 0]
    );
    let unstated = justifying_face(&glyphs, 0, LinePasses::default(), &[vec![0]]).build();
    let unstated = Sfnt::parse(&unstated).expect("the face parses");
    assert_eq!(taken(&Shaper::new(&unstated), 0), 0);
}

// --- the fuzz corpus (FT-07d.14) -------------------------------------------
//
// `fuzz/fuzz_targets/shape.rs` reads two control bytes, a glyph run and a
// face, and drives a Graphite description two ways: the tables a face's
// directory names, run against its metrics, and the same bytes read as each
// of `Silf`, `Glat`, `Gloc`, `Feat` and `Sill`, run against a face of no
// tables. Its Graphite seeds are written here: a bare `Silf` for each pass
// kind — line-break, substitution, justification, positioning and a
// reversed pass — for code that fails its check and for an attachment cycle,
// and faces for what a bare `Silf` cannot reach, a bidi pass's mirroring and
// collision avoidance, which read glyph attributes and boxes, and a
// compressed `Silf`. Each is checked for what it was written to reach before
// it is written, and the committed corpus is held to the writer's bytes and
// to reaching it again.

/// The seeds' control bytes: roomy, the target's Graphite ceilings at their
/// defaults or 500 000 instructions and collision pairs, then 65 536 glyphs
/// under the glyph count's five bits.
const GRAPHITE_KNOBS: u8 = 0xFF;

/// A face of no tables, which the target runs a bare description against.
const NO_TABLES: [u8; 12] = [0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// What a Graphite seed is written to reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GraphiteReach {
    /// A line-break pass setting a break weight a substitution pass reads.
    LineBreak,
    /// A substitution pass's ligature.
    Substitution,
    /// A justification pass, read and not run: no line is being justified.
    Justification,
    /// A justification level and the passes that account for it: a glyph
    /// inserted and an advance widened, or narrowed.
    Justified,
    /// A positioning pass's shift.
    Positioning,
    /// A reversed pass, matching the stream turned end to end.
    Reversed,
    /// An action that fails its check, refused by name, the next rule firing.
    CodeRefused,
    /// Two slots attached to each other, the cycle cut and named.
    AttachmentCycle,
    /// A bidi pass's mirroring, at an odd level and not at an even one.
    Bidi,
    /// Collision avoidance moving a slot clear.
    Collision,
    /// A compressed `Silf`, decoded through the face's directory.
    Compressed,
}

/// A seed of `glyphs` and `face`, laid out as the target reads it.
fn graphite_seed(glyphs: &[u16], face: &[u8]) -> Vec<u8> {
    let count = u8::try_from(glyphs.len()).expect("a short run");
    assert!(count < 32, "the glyph count is five bits wide");
    let mut out = vec![GRAPHITE_KNOBS, 3 | (count << 3)];
    out.extend(u16s(glyphs));
    out.extend_from_slice(face);
    out
}

/// A seed's glyph run and face, carved as the target carves them.
fn carve_graphite(seed: &[u8]) -> (Vec<u16>, &[u8]) {
    let count = usize::from(seed.get(1).copied().unwrap_or(0) >> 3);
    let body = seed.get(2..).unwrap_or(&[]);
    let glyphs = body
        .chunks_exact(2)
        .take(count)
        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
        .collect();
    (glyphs, body.get(count * 2..).unwrap_or(&[]))
}

/// A `Silf` 4.0 of one description: `passes`, positioning from `positioning`
/// and justification from `justification`, its linear classes `classes`.
fn bare_silf(
    passes: Vec<PassSpec>,
    classes: &[Vec<u16>],
    justification: u8,
    positioning: u8,
) -> Vec<u8> {
    silf_table(
        4,
        &[DescriptionSpec {
            class_map: class_map(classes, &[], true),
            passes,
            order: [0, positioning, justification, 255],
            ..DescriptionSpec::default()
        }],
    )
}

/// Every Graphite seed: its file name under `fuzz/corpus/shape`, what it
/// reaches and its bytes.
fn graphite_seeds() -> Vec<(&'static str, GraphiteReach, Vec<u8>)> {
    // A line-break pass giving glyph 1 the break weight 30, and a
    // substitution pass making glyph 1 glyph 3 where its break weight is 30.
    let set_weight = rule_of(
        0,
        &[&[1]],
        vec![],
        vec![0x1E, 0, 0x01, 30, 0x23, 14, 0x19, 0x31],
    );
    let weighed = rule_of(
        0,
        &[&[1]],
        vec![0x28, 14, 0, 0x01, 30, 0x13],
        vec![0x1C, 0, 0x19, 0x31],
    );
    let line_break = silf_table(
        4,
        &[DescriptionSpec {
            class_map: class_map(&[vec![3]], &[], true),
            passes: vec![
                compile(&[set_weight], 8, 5, 0),
                compile(&[weighed], 8, 5, 0),
            ],
            order: [1, 2, 2, 255],
            ..DescriptionSpec::default()
        }],
    );
    let ligature = |first: u16, second: u16| RuleSpec {
        slots: vec![vec![first], vec![second]],
        action: vec![0x1C, 0, 0x21, 2, 0, 1, 0x19, 0x20, 0x19, 0x31],
        ..RuleSpec::default()
    };
    let substitution = bare_silf(vec![compile(&[ligature(1, 2)], 8, 5, 0)], &[vec![4]], 1, 1);
    // Pass 0 substitutes, pass 1 is a justification pass: its rule would
    // make glyph 1 glyph 3.
    let justification = bare_silf(
        vec![
            compile(&[put_rule(0, &[&[2]], 0)], 8, 5, 0),
            compile(&[put_rule(0, &[&[1]], 0)], 8, 5, 0),
        ],
        &[vec![3]],
        1,
        2,
    );
    let positioning = bare_silf(
        vec![compile(&[shift_rule(3, 30, 100)], 8, 5, 0)],
        &[vec![0]],
        0,
        0,
    );
    let mut backwards = compile(&[ligature(2, 1)], 8, 5, 0);
    backwards.flags = 0x20;
    let reversed = bare_silf(vec![backwards], &[vec![4]], 1, 1);
    // The longer rule's action is `NextN`, which the GTF marks
    // unimplemented: it never fires, and the shorter rule does.
    let refused = bare_silf(
        vec![compile(
            &[
                RuleSpec {
                    slots: vec![vec![1], vec![2]],
                    action: vec![0x1A, 1],
                    ..RuleSpec::default()
                },
                put_rule(0, &[&[1]], 1),
            ],
            8,
            5,
            0,
        )],
        &[vec![3], vec![4]],
        1,
        1,
    );
    let each_other = vec![
        0x1E, 0, 0x01, 1, 0x26, 2, 0x19, 0x1E, 0, 0x01, 0xFF, 0x26, 2, 0x19, 0x31,
    ];
    let cycle = bare_silf(
        vec![compile(
            &[rule_of(0, &[&[5], &[6]], vec![], each_other)],
            8,
            5,
            0,
        )],
        &[vec![0]],
        0,
        0,
    );
    // The bidi pass before pass 0, and glyph attribute 3, the mirroring
    // attribute, naming 20 and 21 each other's mirror.
    let mut mirroring = passing_description(
        vec![compile(&[ligature(1, 2)], 32, 5, 0)],
        &[vec![3]],
        &[],
        4,
    );
    mirroring.order[3] = 0;
    let maps: Vec<BTreeMap<u16, i16>> = vec![BTreeMap::new(); 20]
        .into_iter()
        .chain([BTreeMap::from([(3, 21)]), BTreeMap::from([(3, 20)])])
        .collect();
    let bidi = passing_face(32, 4, mirroring, &maps, None);
    // Mark 3 flagged to move and mark 5 shifted into it, with room either
    // side: FT-07d.11's pair.
    let room: &[(u16, i16)] = &[(1, -300), (2, -300), (3, 300), (4, 300)];
    let collision = colliding_face(
        &[(3, 0), (5, 0)],
        &[(3, [0, 0, 100, 100]), (5, [0, 0, 100, 100])],
        &[(3, room)],
        vec![
            compile(&[shift_rule(5, 50, 0)], 16, 5, 0),
            collision_pass(&[flag_rule(&[3], 1)], 1, false, 0),
        ],
    );
    let compressed = graphite_face()
        .with(
            b"Silf",
            lz4_literals(&silf_table(5, &[passes_description()])),
        )
        .build();
    // Glyph 1 takes up to three of glyph 3, each 100 wide, inserted after it
    // by a justification pass; glyph 2 is widened by up to 40 000 and
    // narrowed by up to 60 by a positioning pass.
    let justified = justifying_face(
        &[
            LineGlyph::unmapped(500).states(
                0,
                Stated {
                    stretch: 300,
                    step: 100,
                    ..Stated::default()
                },
            ),
            LineGlyph::unmapped(400).states(
                0,
                Stated {
                    stretch: 40_000,
                    shrink: 60,
                    weight: 3,
                    ..Stated::default()
                },
            ),
            LineGlyph::unmapped(100),
        ],
        1,
        LinePasses {
            justification: vec![compile(&[insert_by_width(&[1], 0, 100)], 4, 30, 5)],
            positioning: vec![compile(&[kern_by_width(&[2], 0)], 4, 5, 0)],
            ..LinePasses::default()
        },
        &[vec![3]],
    )
    .build();
    vec![
        (
            "graphite-line-break",
            GraphiteReach::LineBreak,
            graphite_seed(&[1], &line_break),
        ),
        (
            "graphite-substitution",
            GraphiteReach::Substitution,
            graphite_seed(&[1, 2, 3], &substitution),
        ),
        (
            "graphite-justification",
            GraphiteReach::Justification,
            graphite_seed(&[1, 2], &justification),
        ),
        (
            "graphite-justified",
            GraphiteReach::Justified,
            graphite_seed(&[1, 2], &justified),
        ),
        (
            "graphite-positioning",
            GraphiteReach::Positioning,
            graphite_seed(&[3], &positioning),
        ),
        (
            "graphite-reversed",
            GraphiteReach::Reversed,
            graphite_seed(&[1, 2], &reversed),
        ),
        (
            "graphite-code-refused",
            GraphiteReach::CodeRefused,
            graphite_seed(&[1, 2], &refused),
        ),
        (
            "graphite-attachment-cycle",
            GraphiteReach::AttachmentCycle,
            graphite_seed(&[5, 6], &cycle),
        ),
        (
            "graphite-bidi",
            GraphiteReach::Bidi,
            graphite_seed(&[20, 1, 2, 21], &bidi),
        ),
        (
            "graphite-collision",
            GraphiteReach::Collision,
            graphite_seed(&[3, 5], &collision),
        ),
        (
            "graphite-compressed",
            GraphiteReach::Compressed,
            graphite_seed(&[GF, GI, GX], &compressed),
        ),
    ]
}

/// The run the target maps a glyph run to: each glyph standing for the
/// character its index spells, its cluster its place.
fn graphite_mapped(glyphs: &[u16]) -> Vec<(u16, char, u32)> {
    glyphs
        .iter()
        .enumerate()
        .map(|(at, glyph)| {
            let character = char::from_u32(u32::from(*glyph)).unwrap_or('\u{FFFD}');
            (*glyph, character, u32::try_from(at).expect("a short run"))
        })
        .collect()
}

/// The feature values the target shapes a description's run at: none, the
/// defaults, and what a language and settings resolve to.
fn graphite_values(tables: &Tables<'_>) -> Vec<FeatureValues> {
    let mut values = vec![FeatureValues::default()];
    if let Some(Ok(features)) = tables.features() {
        values.push(FeatureValues::defaults(&features));
        let languages = tables.languages().and_then(Result::ok);
        let (resolved, refused) = FeatureValues::resolve(
            &features,
            languages.as_ref(),
            Some(Tag::new(b"urd ")),
            &[Tag::new(b"liga"), Tag::new(b"ss01")],
            &[(Tag::new(b"cv01"), 2), (Tag::new(b"ss01"), 0)],
        );
        for (at, refusal) in refused.iter().enumerate() {
            assert!(!refused[..at].contains(refusal), "{refusal:?} twice");
        }
        values.push(resolved);
    }
    values
}

/// Runs a seed's tables as the target does, against `face`: every value set,
/// both directions, and at the last of them justified wider and narrower,
/// twice each, holding each run to the target's invariants.
fn run_graphite_seed(
    name: &str,
    face: &Sfnt<'_>,
    tables: &Tables<'_>,
    glyphs: &[u16],
    limits: &Limits,
) {
    if let Ok(silf) = graphite::Silf::parse(tables.silf()) {
        for index in 0..silf.len().min(8) {
            if let Ok(description) = silf.description(index) {
                for at in 0..usize::from(description.passes) {
                    let _ = description.pass(at, limits).map(|pass| pass.rules);
                }
            }
        }
    }
    let count = glyphs.len();
    let check = |out: &[ShapedGlyph], refusals: &[Refusal]| {
        for (at, refusal) in refusals.iter().enumerate() {
            assert!(
                !refusals[..at].contains(refusal),
                "{name}: {refusal:?} twice"
            );
        }
        assert!(
            out.len() <= limits.max_glyphs.max(count),
            "{name}: {} glyphs past the ceiling",
            out.len()
        );
        let clusters: Vec<u32> = out.iter().map(|g| g.cluster).collect();
        assert!(
            clusters.windows(2).all(|pair| pair[0] <= pair[1]),
            "{name}: clusters went backwards: {clusters:?}"
        );
        assert!(
            clusters
                .iter()
                .all(|cluster| usize::try_from(*cluster).is_ok_and(|at| at < count)),
            "{name}: a cluster never in the input: {clusters:?}"
        );
    };
    let mapped = graphite_mapped(glyphs);
    let all = graphite_values(tables);
    let last = all.len() - 1;
    for (nth, values) in all.iter().enumerate() {
        for (script, right_to_left) in [(Tag::new(b"latn"), false), (Tag::new(b"arab"), true)] {
            let asked = graphite::Request {
                scripts: &[script],
                mapped: &mapped,
                values,
                right_to_left,
                limits,
            };
            let once = graphite::shape_tables(face, tables, &asked);
            check(&once.0, &once.1);
            assert_eq!(
                once,
                graphite::shape_tables(face, tables, &asked),
                "{name}: Graphite shaping is not deterministic"
            );
            if nth != last {
                continue;
            }
            for (width, within) in [
                (700, 0..count),
                (i32::MAX, 0..count),
                (-90, count / 2..count),
                (i32::MIN, 0..count),
            ] {
                let justify =
                    |rank| graphite::justify_tables(face, tables, &asked, width, &within, rank);
                let once = justify(None);
                check(once.0.as_deref().unwrap_or(&[]), &once.1);
                assert_eq!(
                    once,
                    justify(None),
                    "{name}: Graphite justification is not deterministic"
                );
                let last = justify(Some(graphite::JUSTIFY_LEVELS - 1));
                check(last.0.as_deref().unwrap_or(&[]), &last.1);
            }
            let halves = [0..count / 2, count / 2..count];
            let stretches =
                halves.map(|half| graphite::stretches_tables(face, tables, &asked, &half));
            assert!(
                stretches.iter().flatten().all(|stretch| {
                    stretch.rank < graphite::JUSTIFY_LEVELS
                        && stretch.most > 0
                        && (1..=255).contains(&stretch.weight)
                }),
                "{name}: {stretches:?}"
            );
            let (rank, shares) = graphite::share_line(&stretches, 700);
            assert!(
                rank < graphite::JUSTIFY_LEVELS
                    && shares.iter().all(|share| *share >= 0)
                    && shares.iter().sum::<i64>() <= 700,
                "{name}: {shares:?}"
            );
        }
    }
}

/// Drives a seed as the target does: through its directory, against its
/// metrics, where it parses as a face, and read as each of the five tables
/// against a face of no tables.
fn drive_graphite_seed(name: &str, glyphs: &[u16], face: &[u8], limits: &Limits) {
    if let Some(sfnt) = Sfnt::parse(face) {
        if let Some(tables) = Tables::parse(&sfnt, limits) {
            run_graphite_seed(name, &sfnt, &tables, glyphs, limits);
        }
    }
    let no_tables = Sfnt::parse(&NO_TABLES).expect("a face of no tables parses");
    let bare = Some(face);
    if let Some(tables) = Tables::from_tables(bare, bare, bare, bare, bare, limits) {
        run_graphite_seed(name, &no_tables, &tables, glyphs, limits);
    }
}

/// What a seed's run comes to on the path it was written for, under the
/// default ceilings: through its directory where it is a face, and read as
/// each table where it is a bare `Silf`; at its features' defaults.
fn graphite_seed_run(
    face: &[u8],
    glyphs: &[u16],
    right_to_left: bool,
) -> (Vec<u16>, Vec<ShapedGlyph>, Vec<Refusal>) {
    let limits = Limits::DEFAULT;
    let mapped = graphite_mapped(glyphs);
    let latin = [Tag::new(b"latn")];
    let asked = |values| graphite::Request {
        scripts: &latin,
        mapped: &mapped,
        values,
        right_to_left,
        limits: &limits,
    };
    let (out, refusals) = match Sfnt::parse(face) {
        Some(sfnt) => {
            let tables = Tables::parse(&sfnt, &limits).expect("a description");
            let values = graphite_values(&tables).pop().unwrap_or_default();
            graphite::shape_tables(&sfnt, &tables, &asked(&values))
        }
        None => {
            let no_tables = Sfnt::parse(&NO_TABLES).expect("a face of no tables parses");
            let bare = Some(face);
            let tables =
                Tables::from_tables(bare, bare, bare, bare, bare, &limits).expect("a description");
            graphite::shape_tables(&no_tables, &tables, &asked(&FeatureValues::default()))
        }
    };
    (out.iter().map(|g| g.glyph).collect(), out, refusals)
}

/// [`graphite_seed_run`] of a seed that is a face, justified by `width`:
/// each glyph with its advance and whether it was inserted.
fn graphite_seed_justified(face: &[u8], glyphs: &[u16], width: i32) -> Vec<(u16, i32, bool)> {
    let limits = Limits::DEFAULT;
    let sfnt = Sfnt::parse(face).expect("the face parses");
    let tables = Tables::parse(&sfnt, &limits).expect("a description");
    let asked = graphite::Request {
        scripts: &[Tag::new(b"latn")],
        mapped: &graphite_mapped(glyphs),
        values: &FeatureValues::default(),
        right_to_left: false,
        limits: &limits,
    };
    let (out, refusals) =
        graphite::justify_tables(&sfnt, &tables, &asked, width, &(0..glyphs.len()), None);
    assert!(refusals.is_empty(), "{refusals:?}");
    out.expect("something takes the width")
        .iter()
        .map(|g| (g.glyph, g.x_advance, g.inserted))
        .collect()
}

/// Holds a seed to reaching what it was written for.
fn assert_graphite_reaches(name: &str, reach: GraphiteReach, seed: &[u8]) {
    let (glyphs, face) = carve_graphite(seed);
    let (ids, out, refusals) = graphite_seed_run(face, &glyphs, false);
    match reach {
        GraphiteReach::LineBreak => {
            assert_eq!(ids, vec![3], "{name}: the weight set and read");
        }
        GraphiteReach::Substitution => assert_eq!(ids, vec![4, 3], "{name}: ligated"),
        GraphiteReach::Justification => {
            let silf = graphite::Silf::parse(face).expect("its Silf reads");
            let description = silf.description(0).expect("its description");
            assert_eq!(
                (description.justification, description.positioning),
                (1, 2),
                "{name}: pass 1 is a justification pass"
            );
            assert!(description.pass(1, &Limits::DEFAULT).is_ok(), "{name}");
            assert_eq!(ids, vec![1, 3], "{name}: substituted, and not justified");
        }
        GraphiteReach::Justified => {
            assert_eq!(ids, vec![1, 2], "{name}: as typed");
            // 1000: a quarter is glyph 1's, two of glyph 3 and not a third,
            // and what that leaves glyph 2's.
            assert_eq!(
                graphite_seed_justified(face, &glyphs, 1000),
                vec![
                    (1, 500, false),
                    (3, 100, true),
                    (3, 100, true),
                    (2, 1200, false)
                ],
                "{name}: widened"
            );
            assert_eq!(
                graphite_seed_justified(face, &glyphs, -100),
                vec![(1, 500, false), (2, 340, false)],
                "{name}: narrowed"
            );
        }
        GraphiteReach::Positioning => assert_eq!(
            (out[0].x_offset, out[0].y_offset),
            (30, 100),
            "{name}: shifted"
        ),
        GraphiteReach::Reversed => assert_eq!(ids, vec![4], "{name}: matched turned"),
        GraphiteReach::CodeRefused => {
            assert_eq!(ids, vec![4, 2], "{name}: the next rule fired");
            assert!(
                refusals.iter().any(|refusal| matches!(
                    refusal,
                    Refusal::CodeRefused {
                        block: Block::Action(0),
                        fault: Fault::Unimplemented(0x1A),
                        ..
                    }
                )),
                "{name}: {refusals:?}"
            );
        }
        GraphiteReach::AttachmentCycle => assert!(
            refusals.contains(&Refusal::AttachmentCycle { glyph: 5 }),
            "{name}: {refusals:?}"
        ),
        GraphiteReach::Bidi => {
            assert_eq!(ids, vec![20, 3, 21], "{name}: no mirror at an even level");
            let (mirrored, _, _) = graphite_seed_run(face, &glyphs, true);
            assert_eq!(mirrored, vec![21, 3, 20], "{name}: mirrored at an odd one");
        }
        GraphiteReach::Collision => assert_eq!(out[0].x_offset, -50, "{name}: moved clear"),
        GraphiteReach::Compressed => {
            let sfnt = Sfnt::parse(face).expect("the face parses");
            let tables = Tables::parse(&sfnt, &Limits::DEFAULT).expect("a description");
            assert!(
                tables.refusals().is_empty(),
                "{name}: {:?}",
                tables.refusals()
            );
            assert_ne!(
                sfnt.table(tag(b"Silf")).map(<[u8]>::len),
                Some(tables.silf().len()),
                "{name}: its Silf is compressed"
            );
            assert_eq!(ids, vec![GFI, GX], "{name}: ligated");
            assert_eq!(
                (out[1].x_offset, out[1].y_offset),
                (i32::from(SHIFT.0), i32::from(SHIFT.1)),
                "{name}: shifted"
            );
            assert!(refusals.is_empty(), "{name}: {refusals:?}");
        }
    }
}

/// Where the `shape` target's corpus is committed.
fn graphite_corpus() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/shape")
}

/// Writes the Graphite seeds `fuzz/corpus/shape/` carries, so the seeds and
/// the descriptions the tests above assert against cannot drift apart.
///
/// Run with `--ignored` when a description changes; the corpus is committed,
/// and a run that rewrites it is a diff to look at rather than to apply
/// blindly. Each seed is checked for what it was written to reach before it
/// is written.
#[test]
#[ignore = "writes into fuzz/corpus/shape, which is committed"]
fn write_the_graphite_fuzz_seeds() {
    let base = graphite_corpus();
    std::fs::create_dir_all(&base).expect("the corpus directory is creatable");
    for (name, reach, bytes) in graphite_seeds() {
        assert_graphite_reaches(name, reach, &bytes);
        std::fs::write(base.join(name), &bytes).expect("the seed is writable");
    }
}

/// Drives every committed Graphite seed through both of the target's paths
/// under small ceilings and the default ones, as the target asserts — each
/// refusal once, the glyph ceiling, clusters, determinism — and holds each
/// to its writer's bytes and to reaching what it was written for.
#[test]
fn every_graphite_fuzz_seed_shapes_without_panicking() {
    let base = graphite_corpus();
    let seeds = graphite_seeds();
    let committed = std::fs::read_dir(&base)
        .expect("the seed corpus is committed")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with("graphite-"))
        .count();
    assert_eq!(committed, seeds.len(), "the Graphite seeds committed moved");
    let tight = Limits {
        max_glyphs: 1,
        max_context_length: 1,
        max_table_bytes: 64,
        max_attribute_runs: 1,
        max_passes: 1,
        max_rule_candidates: 1,
        max_stack_depth: 1,
        max_instructions: 16,
        max_attachment_depth: 1,
        max_collision_work: 16,
        ..Limits::DEFAULT
    };
    let none = Limits {
        max_glyphs: 0,
        max_attribute_runs: 0,
        max_passes: 0,
        max_rule_candidates: 0,
        max_instructions: 0,
        max_attachment_depth: 0,
        max_collision_work: 0,
        ..tight
    };
    for (name, reach, written) in &seeds {
        let bytes = std::fs::read(base.join(name))
            .unwrap_or_else(|error| panic!("{name} is committed: {error}"));
        assert_eq!(
            &bytes, written,
            "{name} is not the bytes its writer writes: `write_the_graphite_fuzz_seeds` rewrites it"
        );
        let (glyphs, face) = carve_graphite(&bytes);
        for limits in [tight, none, Limits::DEFAULT] {
            drive_graphite_seed(name, &glyphs, face, &limits);
        }
        assert_graphite_reaches(name, *reach, &bytes);
    }
}
