//! The fonts group: paragraphs shaped and justified, faces described and
//! measured, glyph outlines read and hinted, and variable faces drawn and
//! written at a named instance.
//!
//! The harness, the sampling and the rules every name here keeps are
//! `support/mod.rs`'s; `baseline.json`'s `fonts` list names these operations
//! in this order. Each input is asserted before its operation is timed:
//!
//! - every paragraph shapes to glyphs and no `.notdef`, each Brahmic one
//!   through a face that declares its script, the column to runs standing
//!   upright and sideways, the varied one otherwise at its instance than the
//!   face as it stands, the AAT one through every table of its face, the
//!   Graphite one through its description whole, and the justified one to a
//!   measure its lines fill;
//! - every member of the collection draws its every character, and every
//!   Liberation face is measured at its every glyph and character;
//! - every face has its glyph count and every glyph of every program yields
//!   an outline; the hinted face runs nine in ten of its glyphs' programs, the
//!   hinted CFF and Type 1 programs fit every glyph that draws, and the
//!   autohinter fits the count of the committed faces' glyphs recorded beside
//!   it; the Type 42 program draws what the face it wraps does, and the
//!   multiple-master one its every glyph;
//! - each variable face's instance stands away from its default and draws
//!   every glyph but the space, and each static instance is a face with no
//!   variation table.

mod support;

use std::cell::LazyCell;
use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use support::{inputs, Group, Per};
#[cfg(not(tinker_planning_baseline))]
use tinker_pdf::{describe_faces, face_of_member, FaceDescription, FontMetrics};
#[cfg(not(tinker_planning_baseline))]
use tinker_pdf_font::autohint::FaceAnalysis;
#[cfg(not(tinker_planning_baseline))]
use tinker_pdf_font::cff::Machine;
#[cfg(not(tinker_planning_baseline))]
use tinker_pdf_font::variation::{gvar::Gvar, DesignSpace, Instance, UserCoordinate};
use tinker_pdf_font::{glyf, Cff, Sfnt, Type1};
#[cfg(not(tinker_planning_baseline))]
use tinker_pdf_font::{hint, instance, Cff2, Outline, Type42};
use tinker_pdf_shape::bidi::BaseDirection;
#[cfg(not(tinker_planning_baseline))]
use tinker_pdf_shape::{
    graphite::Refusal, shape::itemize, unicode::Script, Layout, Plans, Warning,
};
use tinker_pdf_shape::{ShapedRun, Shaper};

/// The planning baseline keeps no plans: each shaping call there builds its
/// run's plan, as every caller of that revision does, so its arm's plans are
/// nothing and the operations hand them on unchanged.
#[cfg(tinker_planning_baseline)]
struct Plans;

#[cfg(tinker_planning_baseline)]
impl Plans {
    /// A face's plans, of which the planning baseline keeps none.
    fn new() -> Plans {
        Plans
    }
}

/// One call of a shaping operation: a [`Shaper`] over the face made with the
/// face's kept [`Plans`], as every caller makes one, and the paragraph shaped
/// through it. The plans and indexes are built when the paragraph is first
/// asserted, before anything is timed, as a caller's are by its first run.
#[cfg(not(tinker_planning_baseline))]
fn shape(face: &Sfnt<'_>, plans: &Plans, text: &str) -> Vec<ShapedRun> {
    Shaper::new(face)
        .with_plans(plans)
        .shape_text(text, BaseDirection::Auto)
        .1
}

/// The planning baseline's arm: the paragraph shaped through a [`Shaper`]
/// over the face, which builds each run's plan as it shapes it.
#[cfg(tinker_planning_baseline)]
fn shape(face: &Sfnt<'_>, _plans: &Plans, text: &str) -> Vec<ShapedRun> {
    Shaper::new(face).shape_text(text, BaseDirection::Auto).1
}

/// One call of the variable operation: the paragraph shaped at the instance
/// standing at `coordinates`, normalised, through the face's kept [`Plans`],
/// as a producer shapes a run it draws there: `GSUB`'s and `GPOS`'s feature
/// variations selected, each value and anchor moved by its delta set and each
/// advance by `HVAR`'s.
#[cfg(not(tinker_planning_baseline))]
fn shape_at(face: &Sfnt<'_>, plans: &Plans, coordinates: &[i16], text: &str) -> Vec<ShapedRun> {
    Shaper::new(face)
        .with_plans(plans)
        .with_coordinates(coordinates)
        .shape_text(text, BaseDirection::Auto)
        .1
}

/// The planning baseline shapes at no instance: its arm shapes the paragraph
/// through the same face as it stands, at its default.
#[cfg(tinker_planning_baseline)]
fn shape_at(face: &Sfnt<'_>, plans: &Plans, _coordinates: &[i16], text: &str) -> Vec<ShapedRun> {
    shape(face, plans, text)
}

/// The normalised coordinates [`inputs::VARIED_AT`] stands at in `face`'s
/// design space.
#[cfg(not(tinker_planning_baseline))]
fn varied_at(face: &Sfnt<'_>) -> Vec<i16> {
    let user = inputs::VARIED_AT
        .iter()
        .map(|&(tag, value)| UserCoordinate::new(tag, value))
        .collect();
    DesignSpace::read(face)
        .expect("the face's design space is read")
        .location(&Instance::User(user))
        .expect("the face has the axes")
        .coordinates()
        .to_vec()
}

/// The planning baseline reads no design space: its arm shapes the face as it
/// stands, at no coordinates.
#[cfg(tinker_planning_baseline)]
fn varied_at(_face: &Sfnt<'_>) -> Vec<i16> {
    Vec::new()
}

/// Every glyph of `runs`: its index, its advance and where it stands.
#[cfg(not(tinker_planning_baseline))]
fn placed(runs: &[ShapedRun]) -> Vec<(u16, i32, i32, i32)> {
    runs.iter()
        .flat_map(|run| run.glyphs())
        .map(|glyph| (glyph.glyph, glyph.x_advance, glyph.x_offset, glyph.y_offset))
        .collect()
}

/// One call of the AAT operation: the paragraph shaped at 12 points through
/// the face's kept [`Plans`], its `morx` chain run over each run, its `kerx`
/// kerning it and its `trak` read at that size.
#[cfg(not(tinker_planning_baseline))]
fn shape_aat(face: &Sfnt<'_>, plans: &Plans, text: &str) -> Vec<ShapedRun> {
    Shaper::new(face)
        .with_plans(plans)
        .with_size(12 << 16)
        .shape_text(text, BaseDirection::Auto)
        .1
}

/// The planning baseline runs no AAT table: its arm shapes the paragraph
/// through the same face by its `cmap` and `hmtx` alone.
#[cfg(tinker_planning_baseline)]
fn shape_aat(face: &Sfnt<'_>, plans: &Plans, text: &str) -> Vec<ShapedRun> {
    shape(face, plans, text)
}

/// The measure the justified paragraph is set to, in font units: thirty ems
/// of its face and a quarter, since every character of it is half an em wide,
/// so that no line fills the measure by itself.
const MEASURE: i32 = 30_250;

/// `text` cut into lines, each as many of its words as [`MEASURE`] holds by
/// the advances the paragraph takes shaped whole, as a layout breaks a
/// paragraph it has measured.
fn lines_of<'t>(face: &Sfnt<'_>, plans: &Plans, text: &'t str) -> Vec<&'t str> {
    // How far each byte of the text is from the start: the advances of the
    // glyphs whose clusters stand before it.
    let mut reach = vec![0i32; text.len() + 1];
    for glyph in shape(face, plans, text).iter().flat_map(|run| run.glyphs()) {
        reach[glyph.cluster as usize + 1] += glyph.x_advance;
    }
    for at in 1..reach.len() {
        reach[at] += reach[at - 1];
    }
    let (mut lines, mut start, mut end) = (Vec::new(), 0, 0);
    let ends = text.match_indices(' ').map(|(at, _)| at);
    for word_end in ends.chain([text.len()]) {
        if reach[word_end] - reach[start] > MEASURE && end > start {
            lines.push(&text[start..end]);
            start = end + 1;
        }
        end = word_end;
    }
    lines.push(&text[start..]);
    lines
}

/// What setting the justified paragraph took: its lines, and, over all but
/// the last, how many a `JSTF` priority took width in, how many extenders
/// kashida inserted, and the most width a line was left for its spaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Justification {
    lines: usize,
    prioritised: usize,
    inserted: usize,
    most_left: i32,
}

/// One call of the justification operation: the paragraph shaped whole and
/// cut into lines ([`lines_of`]), then each line shaped, and each but the last
/// justified to [`MEASURE`] by `Shaper::justify`: its face's `JSTF`
/// priorities re-shaping it and widening its spaces, then kashida elongating
/// its joins.
#[cfg(not(tinker_planning_baseline))]
fn justify_paragraph(face: &Sfnt<'_>, plans: &Plans, text: &str) -> Justification {
    let shaper = Shaper::new(face).with_plans(plans);
    let lines = lines_of(face, plans, text);
    let mut set = Justification {
        lines: lines.len(),
        ..Justification::default()
    };
    for (at, line) in lines.iter().enumerate() {
        let (paragraph, shaped) = shaper.shape_text(line, BaseDirection::Auto);
        if at + 1 == lines.len() {
            black_box(shaped);
            break;
        }
        let mut left = MEASURE - shaped.iter().map(ShapedRun::advance).sum::<i32>();
        for (run, shaped) in itemize(line, &paragraph).iter().zip(&shaped) {
            let justified = black_box(shaper.justify(line, run, shaped, left));
            left -= justified.taken();
            set.prioritised += usize::from(justified.priority().is_some());
            set.inserted += justified.inserted();
        }
        set.most_left = set.most_left.max(left);
    }
    set
}

/// The planning baseline justifies no run: its arm shapes the paragraph and
/// its lines as the head's does and leaves each line's slack to its spaces.
#[cfg(tinker_planning_baseline)]
fn justify_paragraph(face: &Sfnt<'_>, plans: &Plans, text: &str) -> Justification {
    let lines = lines_of(face, plans, text);
    for line in &lines {
        black_box(shape(face, plans, line));
    }
    Justification {
        lines: lines.len(),
        ..Justification::default()
    }
}

/// `text` shaped in `face` holds glyphs, and none of them is `.notdef`.
fn assert_shapes(face: &Sfnt<'_>, plans: &Plans, text: &str, script: &str) {
    assert_eq!(text.chars().count(), 1000, "the {script} paragraph");
    let runs = shape(face, plans, text);
    let glyphs: Vec<u16> = runs
        .iter()
        .flat_map(|run| run.glyphs().iter().map(|glyph| glyph.glyph))
        .collect();
    assert!(
        !glyphs.is_empty(),
        "the {script} paragraph shapes to glyphs"
    );
    assert!(
        !glyphs.contains(&0),
        "the {script} paragraph shapes to no .notdef"
    );
}

/// `face` declares `script` in its `GSUB` under one of the script's OpenType
/// tags, which is what chooses the cluster model a run of it takes
/// (`docs/design/shaping.md`, *The second cluster model*): Devanagari and
/// Kannada are two of the nine scripts the OpenType Indic specifications
/// define, and a face declaring one, under `dev2` or `deva`, `knd2` or
/// `knda`, shapes it through the OpenType Indic model; Tai Tham, which none
/// of them defines, takes the Universal Shaping Engine's under `lana`.
#[cfg(not(tinker_planning_baseline))]
fn assert_declares(face: &Sfnt<'_>, script: Script) {
    let layout = Layout::parse(face);
    let declared = layout.gsub().is_some_and(|gsub| {
        let scripts = gsub.scripts();
        script
            .opentype_tags()
            .into_iter()
            .any(|tag| scripts.find(tag).is_some())
    });
    assert!(declared, "the {script:?} face declares its script");
}

/// One call of the column operation: `text` shaped as a column through the
/// face's kept [`Plans`], as a caller setting a paragraph vertically shapes
/// it — its runs cut by orientation, each upright one top to bottom with the
/// vertical plan and metrics, each sideways one along a line.
#[cfg(not(tinker_planning_baseline))]
fn shape_column(face: &Sfnt<'_>, plans: &Plans, text: &str) -> Vec<ShapedRun> {
    Shaper::new(face)
        .with_plans(plans)
        .shape_text_vertical(text, BaseDirection::Auto)
        .1
}

/// The planning baseline has no column: its arm shapes the paragraph along a
/// line through the same face in its place.
#[cfg(tinker_planning_baseline)]
fn shape_column(face: &Sfnt<'_>, plans: &Plans, text: &str) -> Vec<ShapedRun> {
    shape(face, plans, text)
}

/// The vertical paragraph shaped as a column holds glyphs, none of them
/// `.notdef`, and runs that stand upright and runs that stand sideways.
fn assert_column(face: &Sfnt<'_>, plans: &Plans, text: &str) {
    assert_eq!(text.chars().count(), 1000, "the vertical paragraph");
    let runs = shape_column(face, plans, text);
    let glyphs: Vec<u16> = runs
        .iter()
        .flat_map(|run| run.glyphs().iter().map(|glyph| glyph.glyph))
        .collect();
    assert!(
        !glyphs.is_empty(),
        "the vertical paragraph shapes to glyphs"
    );
    assert!(
        !glyphs.contains(&0),
        "the vertical paragraph shapes to no .notdef"
    );
    #[cfg(not(tinker_planning_baseline))]
    for stands in [
        tinker_pdf_shape::Orientation::Upright,
        tinker_pdf_shape::Orientation::Sideways,
    ] {
        assert!(
            runs.iter().any(|run| run.orientation() == stands),
            "the vertical paragraph has a run standing {stands:?}"
        );
    }
}

/// A TrueType face's glyph count, `maxp`'s `numGlyphs`.
fn glyph_count(face: &Sfnt<'_>) -> u16 {
    let maxp = face
        .table(u32::from_be_bytes(*b"maxp"))
        .expect("a maxp table");
    u16::from_be_bytes([maxp[4], maxp[5]])
}

/// One call of a TrueType outline operation: the face parsed, then every
/// glyph's outline read. How many of them have contours.
fn outline_face(bytes: &[u8]) -> usize {
    let face = Sfnt::parse(bytes).expect("the face parses");
    (0..glyph_count(&face))
        .filter(|&glyph| !black_box(glyf::outline(&face, glyph).expect("an outline")).is_empty())
        .count()
}

/// The face outlined in the setup: its `glyphs` and how many have contours.
fn assert_outlines(bytes: &[u8], glyphs: u16, name: &str) {
    let face = Sfnt::parse(bytes).expect("the face parses");
    assert_eq!(glyph_count(&face), glyphs, "{name}'s glyphs");
    let drawn = outline_face(bytes);
    assert!(
        drawn > usize::from(glyphs) * 9 / 10,
        "{name}'s outlines: {drawn} of {glyphs} have contours"
    );
}

/// One call of the CFF outline operation: each program parsed, then every
/// glyph's outline read into one outline through one machine per program, as
/// a caller reading a whole face keeps them (`Cff::outline_into`). How many
/// outlines that is: a program the parser refuses has none.
#[cfg(not(tinker_planning_baseline))]
fn outline_programs(programs: &[&[u8]]) -> usize {
    let mut outlines = 0;
    for program in programs {
        let Some(cff) = Cff::parse(program) else {
            continue;
        };
        let mut machine = Machine::new();
        let mut outline = Outline::default();
        for glyph in 0..cff.glyph_count() {
            let glyph = u16::try_from(glyph).expect("a CFF glyph index fits 16 bits");
            if black_box(cff.outline_into(glyph, &mut outline, &mut machine)) {
                outlines += 1;
            }
            black_box(&outline);
        }
    }
    outlines
}

/// The planning baseline's arm: each program parsed, then every glyph's
/// outline read through `Cff::outline`, a machine and an outline a glyph,
/// since that revision keeps neither between glyphs. How many outlines that
/// is.
#[cfg(tinker_planning_baseline)]
fn outline_programs(programs: &[&[u8]]) -> usize {
    let mut outlines = 0;
    for program in programs {
        let Some(cff) = Cff::parse(program) else {
            continue;
        };
        for glyph in 0..cff.glyph_count() {
            let glyph = u16::try_from(glyph).expect("a CFF glyph index fits 16 bits");
            if black_box(cff.outline(glyph)).is_some() {
                outlines += 1;
            }
        }
    }
    outlines
}

/// The size the hinted operations fit at, in whole pixels an em.
const HINTED_PPEM: u16 = 12;

/// Calls an iteration of the hinted TrueType operation makes.
const HINTED_CALLS: u64 = 8;

/// One call of the hinted TrueType operation: the face parsed and read for
/// hinting, its `fpgm` run once and its `prep` once at [`HINTED_PPEM`] pixels
/// an em, drawn in grey levels, then every glyph's program run and the
/// outline it fits read. How many of them a program ran over.
#[cfg(not(tinker_planning_baseline))]
fn hint_face(bytes: &[u8]) -> usize {
    let face = Sfnt::parse(bytes).expect("the face parses");
    // 26.6, in pixels and in points alike: an em of 12 points at 72 dpi.
    let size = i32::from(HINTED_PPEM) * 64;
    let at_size = hint::Face::new(&face, None)
        .and_then(|hinted| hinted.at_size(size, size, false, None))
        .expect("the face is hinted at the size");
    (0..glyph_count(&face))
        .filter(|&glyph| {
            black_box(at_size.glyph(&face, glyph, None).expect("a hinted outline")).ran_program
        })
        .count()
}

/// The planning baseline runs no instruction: its arm reads the face's
/// outlines as its font states them, the operation the gate pairs this one
/// with.
#[cfg(tinker_planning_baseline)]
fn hint_face(bytes: &[u8]) -> usize {
    outline_face(bytes)
}

/// Of how many of Source Han Sans JP's 17 944 glyphs its two operations read
/// one: most are ideographs, and the whole face hinted would be past the
/// window.
const CFF_STEP: usize = 8;

/// How many glyphs that is, and how many of them their hints fit: all but two
/// that draw nothing.
const CFF_GLYPHS: [usize; 2] = [2243, 2241];

/// Calls an iteration of the unhinted and of the hinted CFF operation makes.
const CFF_CALLS: [u64; 2] = [15, 4];

/// The generated Type 1 program's glyphs, and how many of them their hints
/// fit: all but `.notdef` and the space.
const TYPE1_GLYPHS: [usize; 2] = [96, 94];

/// Calls an iteration of the unhinted and of the hinted Type 1 operation
/// makes.
const TYPE1_CALLS: [u64; 2] = [500, 250];

/// One call of a CFF hinting operation: the program parsed, then every
/// [`CFF_STEP`]th glyph's outline read as its font states it. How many
/// outlines that is.
fn outline_cff(program: &[u8]) -> usize {
    let cff = Cff::parse(program).expect("the program parses");
    (0..cff.glyph_count())
        .step_by(CFF_STEP)
        .filter(|&glyph| {
            let glyph = u16::try_from(glyph).expect("a CFF glyph index fits 16 bits");
            black_box(cff.outline(glyph)).is_some()
        })
        .count()
}

/// The same glyphs, each fitted at [`HINTED_PPEM`] pixels an em by the stems,
/// hint masks and counter groups it declares and its Font DICT's zones
/// (`Cff::hinted_outline`), and read unhinted where it declares none, as the
/// renderer draws it. How many of them were fitted.
#[cfg(not(tinker_planning_baseline))]
fn hint_cff(program: &[u8]) -> usize {
    let cff = Cff::parse(program).expect("the program parses");
    (0..cff.glyph_count())
        .step_by(CFF_STEP)
        .filter(|&glyph| {
            let glyph = u16::try_from(glyph).expect("a CFF glyph index fits 16 bits");
            let fitted = black_box(cff.hinted_outline(glyph, f64::from(HINTED_PPEM)));
            if fitted.is_none() {
                black_box(cff.outline(glyph));
            }
            fitted.is_some()
        })
        .count()
}

/// The planning baseline fits no stem: its arm reads the same glyphs'
/// outlines as their font states them, the operation the gate pairs this one
/// with.
#[cfg(tinker_planning_baseline)]
fn hint_cff(program: &[u8]) -> usize {
    outline_cff(program)
}

/// One call of a Type 1 hinting operation: the program parsed, its two cipher
/// layers taken off, then every glyph's outline read as its font states it.
/// How many outlines that is.
fn outline_type1(program: &[u8]) -> usize {
    let type1 = Type1::parse(program).expect("the program parses");
    (0..type1.glyph_count())
        .filter(|&glyph| {
            let glyph = u16::try_from(glyph).expect("a Type 1 glyph index fits 16 bits");
            black_box(type1.outline(glyph)).is_some()
        })
        .count()
}

/// The same glyphs, each fitted at [`HINTED_PPEM`] pixels an em by the stems
/// and hint replacements it declares and its program's zones
/// (`Type1::hinted_outline`), and read unhinted where it declares none. How
/// many of them were fitted.
#[cfg(not(tinker_planning_baseline))]
fn hint_type1(program: &[u8]) -> usize {
    let type1 = Type1::parse(program).expect("the program parses");
    (0..type1.glyph_count())
        .filter(|&glyph| {
            let glyph = u16::try_from(glyph).expect("a Type 1 glyph index fits 16 bits");
            let fitted = black_box(type1.hinted_outline(glyph, f64::from(HINTED_PPEM)));
            if fitted.is_none() {
                black_box(type1.outline(glyph));
            }
            fitted.is_some()
        })
        .count()
}

/// The planning baseline fits no stem: its arm reads the same glyphs'
/// outlines as their font states them, the operation the gate pairs this one
/// with.
#[cfg(tinker_planning_baseline)]
fn hint_type1(program: &[u8]) -> usize {
    outline_type1(program)
}

/// The committed TrueType faces, their glyphs, how many of those draw
/// contours, and how many the autohinter fits: every one that draws but the
/// 266 it finds no segment in.
const TRUETYPE: [usize; 4] = [66, 36_974, 36_534, 36_268];

/// Calls an iteration of the unhinted operation over the committed TrueType
/// faces makes; the autohinted one makes one.
const TRUETYPE_CALLS: u64 = 3;

/// One call of the unhinted operation over the committed TrueType faces: each
/// parsed and every glyph's outline read ([`outline_face`]). How many of them
/// have contours.
fn outline_faces(faces: &[inputs::Fixture]) -> usize {
    faces.iter().map(|face| outline_face(&face.bytes)).sum()
}

/// One call of the autohinting operation: each face parsed and measured, its
/// writing systems' zones and standard stems read from its own outlines
/// (`FaceAnalysis::of_truetype`), then every glyph's outline read, its
/// segments and stems found and its points fitted at [`HINTED_PPEM`] pixels
/// an em. How many glyphs were fitted. The faces' own programs are not run,
/// so a face that carries hints is fitted as one that carries none would be.
#[cfg(not(tinker_planning_baseline))]
fn autohint_faces(faces: &[inputs::Fixture]) -> usize {
    // 26.6, whole pixels an em.
    let ppem = i32::from(HINTED_PPEM) * 64;
    faces
        .iter()
        .map(|face| {
            let face = Sfnt::parse(&face.bytes).expect("the face parses");
            let analysis = FaceAnalysis::of_truetype(&face);
            (0..glyph_count(&face))
                .filter(|&glyph| {
                    let outline = glyf::outline(&face, glyph).expect("an outline");
                    black_box(analysis.fit(glyph, &outline, ppem)).is_some()
                })
                .count()
        })
        .sum()
}

/// The planning baseline has no autohinter: its arm reads every face's
/// outlines as its font states them, the operation the gate pairs this one
/// with.
#[cfg(tinker_planning_baseline)]
fn autohint_faces(faces: &[inputs::Fixture]) -> usize {
    outline_faces(faces)
}

/// One call of the collection operation: every face the file holds described,
/// and one of them written out as a face of its own, as a provider of a
/// system's faces reads a collection and hands the engine a member. The
/// descriptions, and the member's bytes.
#[cfg(not(tinker_planning_baseline))]
fn read_collection(bytes: &[u8]) -> (Vec<FaceDescription>, Vec<u8>) {
    (
        describe_faces(bytes),
        face_of_member(bytes, inputs::COLLECTION_MEMBER).expect("the member is written out"),
    )
}

/// The planning baseline describes no face, and reads a collection as its
/// first member: its arm outlines that member's every glyph as many times as
/// the file has members, and writes none out.
#[cfg(tinker_planning_baseline)]
fn read_collection(bytes: &[u8]) -> (Vec<usize>, Vec<u8>) {
    let outlined = (0..inputs::COLLECTION_MEMBERS)
        .map(|_| outline_face(bytes))
        .collect();
    (outlined, bytes.to_vec())
}

/// The size the measurement operation asks its scaled answers at, a
/// fractional one, as a caller fitting text to a box asks.
#[cfg(not(tinker_planning_baseline))]
const MEASURED_AT: f64 = 10.5;

/// A face the measurement operation measures: its bytes, and the characters
/// it maps, found before anything is timed by asking the face for each of the
/// basic plane's.
struct Measured {
    bytes: Vec<u8>,
    characters: Vec<char>,
}

impl Measured {
    fn of(bytes: &[u8]) -> Measured {
        let face = Sfnt::parse(bytes).expect("the face parses");
        let characters = ('\0'..='\u{FFFF}')
            .filter(|&c| face.glyph_for_char(c).is_some_and(|glyph| glyph != 0))
            .collect();
        Measured {
            bytes: bytes.to_vec(),
            characters,
        }
    }
}

/// One call of the measurement operation: each face measured from its bytes,
/// and every question `FontMetrics` answers asked of it — the font's own, then
/// each glyph's advance, box and name both ways, in font units and at a size,
/// each code point and its glyph, and the length of a text of them all. How
/// many glyphs and code points that asks about.
#[cfg(not(tinker_planning_baseline))]
fn measure_faces(faces: &[Measured]) -> (usize, usize) {
    let (mut glyphs, mut points) = (0, 0);
    for Measured { bytes, .. } in faces {
        let metrics = FontMetrics::from_bytes(bytes.clone()).expect("the face measures");
        black_box((metrics.format(), metrics.units_per_em(), metrics.flags()));
        black_box((metrics.font_box(), metrics.font_box_at(MEASURED_AT)));
        for glyph in 0..metrics.glyph_count() {
            black_box((
                metrics.advance(glyph),
                metrics.advance_at(glyph, MEASURED_AT),
            ));
            black_box((
                metrics.glyph_box(glyph),
                metrics.glyph_box_at(glyph, MEASURED_AT),
            ));
            let name = metrics.glyph_name(glyph);
            black_box(name.and_then(|name| metrics.glyph_for_name(name)));
        }
        let mapped = metrics.code_points();
        for &c in &mapped {
            black_box((metrics.has_glyph(c), metrics.glyph_for_char(c)));
        }
        let text: String = mapped.iter().collect();
        black_box(metrics.text_length(&text, MEASURED_AT));
        glyphs += usize::from(metrics.glyph_count());
        points += mapped.len();
    }
    (glyphs, points)
}

/// The planning baseline measures no face: its arm reads the answers off the
/// tables that revision reads, each glyph's advance and the box of its
/// outline's points, and each character's glyph.
#[cfg(tinker_planning_baseline)]
fn measure_faces(faces: &[Measured]) -> (usize, usize) {
    let (mut glyphs, mut points) = (0, 0);
    for Measured { bytes, characters } in faces {
        let face = Sfnt::parse(bytes).expect("the face parses");
        for glyph in 0..glyph_count(&face) {
            black_box((face.advance(glyph), glyf::outline(&face, glyph)));
        }
        for &c in characters {
            black_box(face.glyph_for_char(c));
        }
        glyphs += usize::from(glyph_count(&face));
        points += characters.len();
    }
    (glyphs, points)
}

/// Calls an iteration of the Type 42 operation makes.
const TYPE42_CALLS: u64 = 15;

/// One call of the Type 42 operation: the program read, the face its
/// `/sfnts` strings reassemble parsed, and every glyph `/CharStrings` names
/// outlined. How many have contours.
#[cfg(not(tinker_planning_baseline))]
fn outline_type42(program: &[u8], _wrapped: &[u8]) -> usize {
    let type42 = Type42::parse(program).expect("the program parses");
    let face = type42.sfnt().expect("the face it wraps parses");
    type42
        .glyph_names()
        .filter(|&(_, glyph)| {
            !black_box(glyf::outline(&face, glyph).expect("an outline")).is_empty()
        })
        .count()
}

/// The planning baseline reads no Type 42 program: its arm outlines the face
/// the program wraps, the operation the gate pairs this one with.
#[cfg(tinker_planning_baseline)]
fn outline_type42(_program: &[u8], wrapped: &[u8]) -> usize {
    outline_face(wrapped)
}

/// Calls an iteration of the multiple-master operation makes.
const MULTIPLE_MASTER_CALLS: u64 = 60;

/// One call of the multiple-master operation: the program parsed, instanced
/// at [`inputs::MULTIPLE_MASTER_AT`], and every glyph outlined there, each
/// operand its four masters' blended. How many have contours.
#[cfg(not(tinker_planning_baseline))]
fn outline_instance(program: &[u8]) -> usize {
    let mut type1 = Type1::parse(program).expect("the program parses");
    type1
        .instance(&inputs::MULTIPLE_MASTER_AT)
        .expect("the program is instanced");
    drawn_type1(&type1)
}

/// The planning baseline instances no multiple-master program: its arm
/// outlines every glyph of the same program as that revision draws it.
#[cfg(tinker_planning_baseline)]
fn outline_instance(program: &[u8]) -> usize {
    drawn_type1(&Type1::parse(program).expect("the program parses"))
}

/// Every glyph of `type1` outlined. How many have contours.
fn drawn_type1(type1: &Type1<'_>) -> usize {
    (0..type1.glyph_count())
        .filter(|&glyph| {
            let glyph = u16::try_from(glyph).expect("a Type 1 glyph index fits 16 bits");
            !black_box(type1.outline(glyph).expect("an outline")).is_empty()
        })
        .count()
}

/// The named instance the variable operations draw and write, by its index
/// among each face's `fvar` instances: the fifth of both, `Condensed Bold`
/// (`wght` 700, `wdth` 75) in the `glyf` face and `Wide Black` (`wght` 900,
/// `wdth` 125) in the CFF2 face, each away from its face's default on two
/// axes.
const NAMED_INSTANCE: u16 = 4;

/// Calls an iteration of each variable outline operation makes.
const VARIABLE_OUTLINE_CALLS: u64 = 5000;

/// Calls an iteration of each static-instance operation makes.
const INSTANCE_CALLS: u64 = 700;

/// One call of the variable `glyf` outline operation: the face parsed, its
/// design space and `gvar` read and the named instance's location found
/// there, then every glyph's outline read at it. How many of them have
/// contours.
#[cfg(not(tinker_planning_baseline))]
fn outline_glyf_instance(bytes: &[u8], named: u16) -> usize {
    let face = Sfnt::parse(bytes).expect("the face parses");
    let space = DesignSpace::read(&face).expect("the face's design space is read");
    let gvar = Gvar::read(&face, &space).expect("the face's gvar is read");
    let location = space
        .location(&Instance::Named(named))
        .expect("the face names the instance");
    (0..glyph_count(&face))
        .filter(|&glyph| {
            !black_box(
                glyf::outline_at(&face, glyph, gvar.as_ref(), &location).expect("an outline"),
            )
            .is_empty()
        })
        .count()
}

/// The planning baseline reads no variation table: its arm outlines every
/// glyph of the same face at its default, the outlines `glyf` holds.
#[cfg(tinker_planning_baseline)]
fn outline_glyf_instance(bytes: &[u8], _named: u16) -> usize {
    outline_face(bytes)
}

/// One call of the variable CFF2 outline operation: the face parsed, its
/// design space read and the named instance's location found there, its
/// `CFF2` table parsed and the scalars every `blend` reads there computed
/// once, then every glyph's outline read into one outline through one
/// machine (`Cff2::outline_with`), as a caller reading a whole instance
/// keeps them. How many of them have contours.
#[cfg(not(tinker_planning_baseline))]
fn outline_cff2_instance(bytes: &[u8], named: u16) -> usize {
    let face = Sfnt::parse(bytes).expect("the face parses");
    let space = DesignSpace::read(&face).expect("the face's design space is read");
    let location = space
        .location(&Instance::Named(named))
        .expect("the face names the instance");
    let table = face
        .table(u32::from_be_bytes(*b"CFF2"))
        .expect("a CFF2 table");
    let cff2 = Cff2::parse(table).expect("the CFF2 table parses");
    let blends = cff2
        .blends_in(&space, &location)
        .expect("the variation store's axes are fvar's");
    let mut machine = Machine::new();
    let mut outline = Outline::default();
    let mut drawn = 0;
    for glyph in 0..cff2.glyph_count() {
        let glyph = u16::try_from(glyph).expect("a CFF2 glyph index fits 16 bits");
        cff2.outline_with(glyph, &blends, &mut outline, &mut machine)
            .expect("an outline");
        if !black_box(&outline).is_empty() {
            drawn += 1;
        }
    }
    drawn
}

/// The planning baseline reads no `CFF2` table: its arm is the `glyf`
/// operation's, handed the `glyf` face, the operation the gate pairs this
/// one with.
#[cfg(tinker_planning_baseline)]
fn outline_cff2_instance(bytes: &[u8], named: u16) -> usize {
    outline_glyf_instance(bytes, named)
}

/// One call of a static-instance operation: the face written whole at its
/// named instance as a face with no variation table
/// (`instance::instantiate`), its `CFF2` outlines as `CFF ` where it has
/// them.
#[cfg(not(tinker_planning_baseline))]
fn write_instance(bytes: &[u8], named: u16) -> Vec<u8> {
    instance::instantiate(bytes, &Instance::Named(named))
        .expect("the instancer writes the instance")
}

/// The planning baseline has no instancer: its arm writes the same face
/// whole through the one face writer that revision has, its subsetter,
/// keeping every glyph.
#[cfg(tinker_planning_baseline)]
fn write_instance(bytes: &[u8], _named: u16) -> Vec<u8> {
    let face = Sfnt::parse(bytes).expect("the face parses");
    let every: std::collections::BTreeSet<u16> = (0..glyph_count(&face)).collect();
    tinker_pdf_font::subset(bytes, &every).expect("the subsetter writes the face whole")
}

/// A variable face outlined in the setup: its `glyphs`, its named instance
/// away from its default, and every glyph but the space drawing contours
/// there through `outline`, the operation's own call.
#[cfg(not(tinker_planning_baseline))]
fn assert_variable_outlines(
    bytes: &[u8],
    glyphs: u16,
    name: &str,
    outline: fn(&[u8], u16) -> usize,
) {
    let face = Sfnt::parse(bytes).expect("the face parses");
    assert_eq!(glyph_count(&face), glyphs, "{name}'s glyphs");
    let space = DesignSpace::read(&face).expect("the face's design space is read");
    assert!(
        space.is_variable(),
        "{name} varies, so its instance is not the face itself"
    );
    let location = space
        .location(&Instance::Named(NAMED_INSTANCE))
        .unwrap_or_else(|error| panic!("{name} names its instance {NAMED_INSTANCE}: {error}"));
    assert!(
        !location.is_default(),
        "{name}'s instance {NAMED_INSTANCE} stands away from its default"
    );
    assert_eq!(
        outline(bytes, NAMED_INSTANCE),
        usize::from(glyphs) - 1,
        "{name}'s outlines at its instance: every glyph but the space has contours"
    );
}

/// A static instance written in the setup: a face that parses, has the
/// variable face's glyphs, carries its outlines in `outlines` and no table a
/// static instance drops, and is not the variable face's bytes.
#[cfg(not(tinker_planning_baseline))]
fn assert_instance(bytes: &[u8], outlines: [u8; 4], name: &str) {
    let written = write_instance(bytes, NAMED_INSTANCE);
    assert_ne!(written, bytes, "{name}'s instance is written, not copied");
    let face = Sfnt::parse(bytes).expect("the face parses");
    let static_face = Sfnt::parse(&written).unwrap_or_else(|| panic!("{name}'s instance parses"));
    assert_eq!(
        glyph_count(&static_face),
        glyph_count(&face),
        "{name}'s instance keeps every glyph"
    );
    assert!(
        static_face.table(u32::from_be_bytes(outlines)).is_some(),
        "{name}'s instance carries its outlines in {}",
        String::from_utf8_lossy(&outlines)
    );
    for tag in instance::DROPPED.iter().chain([b"CFF2"]) {
        assert!(
            static_face.table(u32::from_be_bytes(*tag)).is_none(),
            "{name}'s instance carries no {}",
            String::from_utf8_lossy(tag)
        );
    }
}

/// One of the faces the group reads, by its file name, from where `read`
/// finds it in the tree.
fn face(name: &str, read: impl FnOnce() -> Vec<u8>) -> Vec<u8> {
    inputs::store().bytes(name, read)
}

fn fonts(c: &mut Criterion) {
    // The faces a routine parses once and shapes through, and the programs it
    // outlines, outlive the routine, so each is kept here.
    let serif = LazyCell::new(|| {
        face("LiberationSerif-Regular.ttf", || {
            inputs::liberation("LiberationSerif-Regular.ttf")
        })
    });
    let sans = LazyCell::new(|| {
        face("LiberationSans-Regular.ttf", || {
            inputs::liberation("LiberationSans-Regular.ttf")
        })
    });
    let arabic = LazyCell::new(|| {
        face("TestShapeAran.ttf", || {
            inputs::shape_face("text-rendering-tests/fonts/TestShapeAran.ttf")
        })
    });
    let devanagari = LazyCell::new(|| {
        face("NotoSansDevanagari-Regular.ttf", || {
            inputs::shape_face("devanagari/NotoSansDevanagari-Regular.ttf")
        })
    });
    let kannada = LazyCell::new(|| {
        face("NotoSansKannada-Regular.ttf", || {
            inputs::shape_face("text-rendering-tests/fonts/NotoSansKannada-Regular.ttf")
        })
    });
    let tai_tham = LazyCell::new(|| {
        face("TestShapeLana.ttf", || {
            inputs::shape_face("text-rendering-tests/fonts/TestShapeLana.ttf")
        })
    });
    let column = LazyCell::new(|| face("column-face.ttf", inputs::column_face));
    let varied = LazyCell::new(|| face("varied-face.ttf", inputs::varied_face));
    let aat = LazyCell::new(|| face("aat-face.ttf", inputs::aat_face));
    let kashida = LazyCell::new(|| face("kashida-face.ttf", inputs::kashida_face));
    let awami = LazyCell::new(|| {
        face("AwamiNastaliq-Regular.ttf", || {
            inputs::shape_face("graphite/AwamiNastaliq-Regular.ttf")
        })
    });
    let cff = LazyCell::new(|| inputs::store().set("cff-programs.bundle", inputs::cff_programs));
    let truetype =
        LazyCell::new(|| inputs::store().set("truetype-faces.bundle", inputs::truetype_faces));
    let source_han = LazyCell::new(|| {
        inputs::store().bytes("source-han-sans-jp.cff", inputs::source_han_sans_jp)
    });
    let type1 =
        LazyCell::new(|| inputs::store().bytes("bench-type1.pfa", || inputs::type1_program().0));
    let variable_glyf = LazyCell::new(|| {
        face("variable-glyf.ttf", || {
            inputs::variable_face("variable-glyf.ttf")
        })
    });
    // The planning baseline reads no `CFF2` table, so its build never reads
    // this face (its operations' arms read the `glyf` face).
    #[cfg_attr(tinker_planning_baseline, allow(unused_variables))]
    let variable_cff2 = LazyCell::new(|| {
        face("variable-cff2.otf", || {
            inputs::variable_face("variable-cff2.otf")
        })
    });

    let mut group = Group::new(c, "fonts");

    // First, because they have no unit: a throughput set on a group stays on
    // it for every operation after, and a shaped paragraph is none of the
    // units.
    group.calibrated("shape 1000 characters of Latin", |op| {
        let face = Sfnt::parse(&serif).expect("Liberation Serif parses");
        let latin_text = inputs::store().text("latin-1000.txt", inputs::latin_paragraph);
        let plans = Plans::new();
        assert_shapes(&face, &plans, &latin_text, "Latin");
        op.iter(move || {
            for _ in 0..125 {
                black_box(shape(&face, &plans, &latin_text));
            }
        });
    });
    group.calibrated("shape 1000 characters of Arabic", |op| {
        let face = Sfnt::parse(&arabic).expect("TestShapeAran parses");
        let arabic_text = inputs::store().text("arabic-1000.txt", inputs::arabic_paragraph);
        let plans = Plans::new();
        assert_shapes(&face, &plans, &arabic_text, "Arabic");
        op.iter(move || {
            for _ in 0..50 {
                black_box(shape(&face, &plans, &arabic_text));
            }
        });
    });
    group.calibrated("shape 1000 characters of Devanagari", |op| {
        let face = Sfnt::parse(&devanagari).expect("Noto Sans Devanagari parses");
        let devanagari_text =
            inputs::store().text("devanagari-1000.txt", inputs::devanagari_paragraph);
        let plans = Plans::new();
        #[cfg(not(tinker_planning_baseline))]
        assert_declares(&face, Script::Devanagari);
        assert_shapes(&face, &plans, &devanagari_text, "Devanagari");
        op.iter(move || {
            for _ in 0..8 {
                black_box(shape(&face, &plans, &devanagari_text));
            }
        });
    });
    // FT-08.18a: beside MS-04's three, a Kannada paragraph through the
    // OpenType Indic model, as Devanagari's is, and a Tai Tham one through
    // the Universal Shaping Engine's, each through the face whose
    // text-rendering-tests cases its script is held to, as many calls an
    // iteration as the Devanagari paragraph's.
    group.operation("shape 1000 characters of Kannada", |op| {
        let face = Sfnt::parse(&kannada).expect("Noto Sans Kannada parses");
        let kannada_text = inputs::store().text("kannada-1000.txt", inputs::kannada_paragraph);
        let plans = Plans::new();
        #[cfg(not(tinker_planning_baseline))]
        assert_declares(&face, Script::Kannada);
        assert_shapes(&face, &plans, &kannada_text, "Kannada");
        op.iter(move || {
            for _ in 0..8 {
                black_box(shape(&face, &plans, &kannada_text));
            }
        });
    });
    group.operation("shape 1000 characters of Tai Tham", |op| {
        let face = Sfnt::parse(&tai_tham).expect("TestShapeLana parses");
        let tai_tham_text = inputs::store().text("tai-tham-1000.txt", inputs::tai_tham_paragraph);
        let plans = Plans::new();
        #[cfg(not(tinker_planning_baseline))]
        assert_declares(&face, Script::TaiTham);
        assert_shapes(&face, &plans, &tai_tham_text, "Tai Tham");
        op.iter(move || {
            for _ in 0..8 {
                black_box(shape(&face, &plans, &tai_tham_text));
            }
        });
    });
    // A column of mixed orientation (FT-07b.9a), beside the paragraphs along
    // a line: upright ideographs and kana with the comma's and the stop's
    // vertical forms and a `vkrn` pair, Latin words and a number sideways,
    // through a face generated with its vertical metrics.
    group.operation("shape a vertical paragraph", |op| {
        let face = Sfnt::parse(&column).expect("the column face parses");
        let column_text = inputs::store().text("vertical-1000.txt", inputs::vertical_paragraph);
        let plans = Plans::new();
        assert_column(&face, &plans, &column_text);
        op.iter(move || {
            for _ in 0..50 {
                black_box(shape_column(&face, &plans, &column_text));
            }
        });
    });

    // FT-07a.7a: beside the unvaried paragraphs, one shaped at an instance no
    // face names, through a generated face whose features, kerning, marks and
    // advances all vary.
    group.operation("shape a paragraph at a variable instance", |op| {
        let face = Sfnt::parse(&varied).expect("the variable face parses");
        let varied_text = inputs::store().text("varied-1000.txt", inputs::varied_paragraph);
        let plans = Plans::new();
        let at = varied_at(&face);
        assert_shapes(&face, &plans, &varied_text, "varied");
        #[cfg(not(tinker_planning_baseline))]
        {
            let runs = shape_at(&face, &plans, &at, &varied_text);
            assert!(
                runs.iter().all(|run| run.warnings().is_empty()),
                "the face's variation data is read whole"
            );
            assert!(
                placed(&runs) != placed(&shape(&face, &plans, &varied_text)),
                "the instance shapes the paragraph otherwise than the face as it stands"
            );
        }
        op.iter(move || {
            for _ in 0..100 {
                black_box(shape_at(&face, &plans, &at, &varied_text));
            }
        });
    });

    // FT-07c.19: a paragraph through a generated face whose layout is Apple's,
    // its chain running a subtable of every type, its `kerx` one of every
    // format, and its `trak`.
    group.operation("shape a paragraph through an AAT face", |op| {
        let face = Sfnt::parse(&aat).expect("the AAT face parses");
        let aat_text = inputs::store().text("aat-1000.txt", inputs::aat_paragraph);
        let plans = Plans::new();
        assert_shapes(&face, &plans, &aat_text, "AAT");
        #[cfg(not(tinker_planning_baseline))]
        {
            let runs = shape_aat(&face, &plans, &aat_text);
            assert!(
                runs.iter().all(|run| run.warnings().is_empty()),
                "the face's AAT tables are run whole"
            );
            assert!(
                placed(&runs) != placed(&shape(&face, &plans, &aat_text)),
                "the paragraph is tracked at its size"
            );
        }
        op.iter(move || {
            for _ in 0..250 {
                black_box(shape_aat(&face, &plans, &aat_text));
            }
        });
    });

    // FT-07d.16: the first of the Arabic paragraph's words through Awami
    // Nastaliq, whose Graphite description takes them through its every
    // substitution, positioning and collision pass. A collision the search
    // finds no room to clear is named, the glyph kept where it stood, and
    // nothing else is refused.
    group.operation("shape a Graphite paragraph", |op| {
        let face = Sfnt::parse(&awami).expect("Awami Nastaliq parses");
        let text = inputs::store().text("graphite-200.txt", inputs::graphite_paragraph);
        let plans = Plans::new();
        let runs = shape(&face, &plans, &text);
        let glyphs: Vec<_> = runs.iter().flat_map(|run| run.glyphs()).collect();
        assert!(
            !glyphs.is_empty() && glyphs.iter().all(|glyph| glyph.glyph != 0),
            "the Graphite paragraph shapes to glyphs and no .notdef"
        );
        // Run whole, the description gives the paragraph more glyphs than it
        // has characters.
        #[cfg(not(tinker_planning_baseline))]
        assert!(
            glyphs.len() > text.chars().count()
                && runs
                    .iter()
                    .flat_map(|run| run.warnings())
                    .all(|warning| matches!(
                        warning,
                        Warning::Graphite {
                            refusal: Refusal::CollisionUnresolved { .. }
                        }
                    )),
            "the face's description is run whole"
        );
        op.iter(move || black_box(shape(&face, &plans, &text)));
    });

    // FT-07e.11: the Arabic paragraph set justified at thirty ems, in a face
    // with a tatweel and a `JSTF`, each line through the justify call.
    group.operation("justify a paragraph of Arabic", |op| {
        let face = Sfnt::parse(&kashida).expect("the kashida face parses");
        let arabic_text = inputs::store().text("arabic-1000.txt", inputs::arabic_paragraph);
        let plans = Plans::new();
        assert_shapes(&face, &plans, &arabic_text, "justified Arabic");
        let set = justify_paragraph(&face, &plans, &arabic_text);
        assert!(
            set.lines > 10,
            "the paragraph is laid out in lines: {set:?}"
        );
        // Every line but the last filled to within a tatweel, 250 units, by
        // the face's priority and by kashida.
        #[cfg(not(tinker_planning_baseline))]
        assert!(
            set.prioritised == set.lines - 1 && set.inserted > set.lines && set.most_left < 250,
            "the justify call fills every line but the last: {set:?}"
        );
        op.iter(move || {
            for _ in 0..75 {
                black_box(justify_paragraph(&face, &plans, &arabic_text));
            }
        });
    });

    // FT-13.7: a collection of 64 members read as a provider of a system's
    // faces reads one.
    group.operation("describe a collection and write one member out", |op| {
        let bytes = inputs::store().bytes("bench-collection.ttc", inputs::collection);
        let (faces, member) = read_collection(&bytes);
        assert_eq!(faces.len(), inputs::COLLECTION_MEMBERS, "every member");
        assert!(Sfnt::parse(&member).is_some(), "the member is a face");
        #[cfg(not(tinker_planning_baseline))]
        assert!(
            faces
                .iter()
                .all(|face| face.drawn == inputs::COLLECTION_DRAWN),
            "every member draws its every character"
        );
        op.iter(move || {
            for _ in 0..2 {
                black_box(read_collection(&bytes));
            }
        });
    });

    // FT-16.6: every answer the font measurement API gives, of every glyph
    // and code point of the twelve Liberation faces.
    group.operation("measure every glyph of the Liberation faces", |op| {
        let faces: Vec<Measured> = inputs::store()
            .set("liberation-faces.bundle", inputs::liberation_faces)
            .iter()
            .map(|fixture| Measured::of(&fixture.bytes))
            .collect();
        let mapped: usize = faces.iter().map(|face| face.characters.len()).sum();
        assert_eq!(
            (faces.len(), mapped, measure_faces(&faces)),
            (12, 27_821, (30_599, 27_821)),
            "the faces, the characters each maps, and what is asked of them"
        );
        op.iter(move || {
            for _ in 0..3 {
                black_box(measure_faces(&faces));
            }
        });
    });

    group.operation("outlines of Liberation Serif Regular", |op| {
        assert_outlines(&serif, 2602, "Liberation Serif Regular");
        op.per(Per::Outlines(48 * 2602));
        op.iter(|| {
            for _ in 0..48 {
                black_box(outline_face(&serif));
            }
        });
    });
    group.operation("outlines of Liberation Sans Regular", |op| {
        assert_outlines(&sans, 2620, "Liberation Sans Regular");
        op.per(Per::Outlines(49 * 2620));
        op.iter(|| {
            for _ in 0..49 {
                black_box(outline_face(&sans));
            }
        });
    });
    group.operation("outlines of Liberation Mono Regular", |op| {
        let mono = face("LiberationMono-Regular.ttf", || {
            inputs::liberation("LiberationMono-Regular.ttf")
        });
        assert_outlines(&mono, 2423, "Liberation Mono Regular");
        op.per(Per::Outlines(51 * 2423));
        op.iter(move || {
            for _ in 0..51 {
                black_box(outline_face(&mono));
            }
        });
    });
    group.calibrated("outlines of every committed CFF program", |op| {
        let named: &[inputs::Fixture] = &cff;
        assert_eq!(named.len(), 193, "the committed CFF programs");
        let refused: Vec<&str> = named
            .iter()
            .filter(|program| Cff::parse(&program.bytes).is_none())
            .map(|program| program.name.as_str())
            .collect();
        let programs: Vec<&[u8]> = named.iter().map(|program| &program.bytes[..]).collect();
        let glyphs: usize = programs
            .iter()
            .filter_map(|program| Cff::parse(program))
            .map(|cff| cff.glyph_count())
            .sum();
        let outlines = outline_programs(&programs);
        // The `sfnt` target's seed is a fuzz input, not a face: its table is no
        // CFF program the parser accepts, so it costs its refusal and adds no
        // outline. Every glyph of the other 192 outlines.
        assert_eq!(
            refused,
            ["opentype-cff.otf"],
            "the programs the parser refuses"
        );
        assert_eq!(glyphs, 18_529, "the 192 programs' glyphs");
        assert_eq!(outlines, glyphs, "every glyph of them yields an outline");
        op.per(Per::Outlines(2 * outlines as u64));
        op.iter(move || {
            for _ in 0..2 {
                black_box(outline_programs(&programs));
            }
        });
    });

    // The faces' own hints at 12 pixels an em, each operation beside the
    // unhinted outlines of what it reads (`docs/design/hinting.md`).
    //
    // FT-04b.15: every glyph of Liberation Sans Regular, the face the render
    // group's hinted page is set in, through its instructions.
    group.operation(
        "every glyph of Liberation Sans Regular hinted at 12 ppem",
        |op| {
            assert_outlines(&sans, 2620, "Liberation Sans Regular");
            #[cfg(not(tinker_planning_baseline))]
            {
                let ran = hint_face(&sans);
                assert!(
                    ran > 2620 * 9 / 10,
                    "Liberation Sans Regular's programs: {ran} of 2620 glyphs run one"
                );
            }
            op.per(Per::Outlines(HINTED_CALLS * 2620));
            op.iter(|| {
                for _ in 0..HINTED_CALLS {
                    black_box(hint_face(&sans));
                }
            });
        },
    );

    // FT-04c.9a: a CFF and a Type 1 program whose glyphs declare hints, each
    // read unhinted and then fitted by them. The 193 programs of the
    // operation above declare a stem in next to none of their glyphs, and the
    // committed Type 1 programs are a few glyphs each, so hinting those would
    // time the question and no fit. The CFF program here is Source Han
    // Sans JP's, whose ideographs carry hint masks and counter groups, and
    // the Type 1 one is the write group's, whose every drawn glyph declares a
    // stem each way and every seventh replaces its hints.
    group.operation("outlines of every 8th glyph of Source Han Sans JP", |op| {
        assert_eq!(outline_cff(&source_han), CFF_GLYPHS[0], "the glyphs read");
        op.per(Per::Outlines(CFF_CALLS[0] * CFF_GLYPHS[0] as u64));
        op.iter(|| {
            for _ in 0..CFF_CALLS[0] {
                black_box(outline_cff(&source_han));
            }
        });
    });
    group.operation(
        "every 8th glyph of Source Han Sans JP hinted at 12 ppem",
        |op| {
            #[cfg(not(tinker_planning_baseline))]
            assert_eq!(hint_cff(&source_han), CFF_GLYPHS[1], "the glyphs fitted");
            op.per(Per::Outlines(CFF_CALLS[1] * CFF_GLYPHS[0] as u64));
            op.iter(|| {
                for _ in 0..CFF_CALLS[1] {
                    black_box(hint_cff(&source_han));
                }
            });
        },
    );
    group.operation("outlines of a generated Type 1 program", |op| {
        assert_eq!(outline_type1(&type1), TYPE1_GLYPHS[0], "the glyphs read");
        op.per(Per::Outlines(TYPE1_CALLS[0] * TYPE1_GLYPHS[0] as u64));
        op.iter(|| {
            for _ in 0..TYPE1_CALLS[0] {
                black_box(outline_type1(&type1));
            }
        });
    });
    group.operation("a generated Type 1 program hinted at 12 ppem", |op| {
        #[cfg(not(tinker_planning_baseline))]
        assert_eq!(hint_type1(&type1), TYPE1_GLYPHS[1], "the glyphs fitted");
        op.per(Per::Outlines(TYPE1_CALLS[1] * TYPE1_GLYPHS[0] as u64));
        op.iter(|| {
            for _ in 0..TYPE1_CALLS[1] {
                black_box(hint_type1(&type1));
            }
        });
    });

    // FT-04d.8a: every committed TrueType face, read unhinted and then
    // through the autohinter, each face measured inside the timed work.
    group.operation("outlines of every committed TrueType face", |op| {
        let glyphs: usize = truetype
            .iter()
            .map(|face| usize::from(glyph_count(&Sfnt::parse(&face.bytes).expect("a face"))))
            .sum();
        assert_eq!(
            [truetype.len(), glyphs, outline_faces(&truetype)],
            TRUETYPE[..3],
            "the committed TrueType faces, their glyphs and those that draw"
        );
        op.per(Per::Outlines(TRUETYPE_CALLS * TRUETYPE[1] as u64));
        op.iter(|| {
            for _ in 0..TRUETYPE_CALLS {
                black_box(outline_faces(&truetype));
            }
        });
    });
    group.operation(
        "every committed TrueType face autohinted at 12 ppem",
        |op| {
            #[cfg(not(tinker_planning_baseline))]
            assert_eq!(
                [truetype.len(), autohint_faces(&truetype)],
                [TRUETYPE[0], TRUETYPE[3]],
                "the committed TrueType faces and the glyphs fitted"
            );
            op.per(Per::Outlines(TRUETYPE[1] as u64));
            op.iter(|| black_box(autohint_faces(&truetype)));
        },
    );

    // FT-10.6: Liberation Serif Regular wrapped as a Type 42 program, read
    // and outlined as the face on its own is; and a multiple-master Type 1
    // program instanced between its masters.
    group.operation("parse a Type 42 program and outline every glyph", |op| {
        let program =
            inputs::store().bytes("bench-type42.t42", || inputs::type42_program(&serif, 2602));
        let drawn = outline_type42(&program, &serif);
        assert_eq!(
            drawn,
            outline_face(&serif),
            "the program draws what the face it wraps does"
        );
        op.per(Per::Outlines(TYPE42_CALLS * 2602));
        let serif: &[u8] = &serif;
        op.iter(move || {
            for _ in 0..TYPE42_CALLS {
                black_box(outline_type42(&program, serif));
            }
        });
    });
    group.operation(
        "instance a multiple-master program and outline every glyph",
        |op| {
            let program =
                inputs::store().bytes("bench-multiple-master.pfa", inputs::multiple_master_program);
            assert_eq!(
                outline_instance(&program),
                inputs::MULTIPLE_MASTER_GLYPHS - 1,
                "every glyph but .notdef draws"
            );
            op.per(Per::Outlines(
                MULTIPLE_MASTER_CALLS * inputs::MULTIPLE_MASTER_GLYPHS as u64,
            ));
            op.iter(move || {
                for _ in 0..MULTIPLE_MASTER_CALLS {
                    black_box(outline_instance(&program));
                }
            });
        },
    );

    // The variable faces at a named instance (FT-05.17a): the two faces
    // `tinker-pdf-font` commits for its variation tests, read by path, every
    // glyph outlined at the instance through the readers a page or a book
    // draws it by, and the instance written static as the builder embeds it.
    group.operation("outlines of variable-glyf.ttf at Condensed Bold", |op| {
        let face: &[u8] = &variable_glyf;
        #[cfg(not(tinker_planning_baseline))]
        assert_variable_outlines(face, 8, "variable-glyf.ttf", outline_glyf_instance);
        op.per(Per::Outlines(VARIABLE_OUTLINE_CALLS * 8));
        op.iter(move || {
            for _ in 0..VARIABLE_OUTLINE_CALLS {
                black_box(outline_glyf_instance(face, NAMED_INSTANCE));
            }
        });
    });
    group.operation("outlines of variable-cff2.otf at Wide Black", |op| {
        #[cfg(not(tinker_planning_baseline))]
        let face: &[u8] = &variable_cff2;
        #[cfg(not(tinker_planning_baseline))]
        assert_variable_outlines(face, 7, "variable-cff2.otf", outline_cff2_instance);
        // The planning baseline reads no `CFF2` table: its arm outlines the
        // `glyf` face at its default in this one's place, as the operation
        // its gate pairs this one with does there.
        #[cfg(tinker_planning_baseline)]
        let face: &[u8] = &variable_glyf;
        op.per(Per::Outlines(VARIABLE_OUTLINE_CALLS * 7));
        op.iter(move || {
            for _ in 0..VARIABLE_OUTLINE_CALLS {
                black_box(outline_cff2_instance(face, NAMED_INSTANCE));
            }
        });
    });
    group.operation(
        "a static Condensed Bold instance of variable-glyf.ttf",
        |op| {
            let face: &[u8] = &variable_glyf;
            #[cfg(not(tinker_planning_baseline))]
            assert_instance(face, *b"glyf", "variable-glyf.ttf");
            op.per(Per::Bytes(INSTANCE_CALLS * face.len() as u64));
            op.iter(move || {
                for _ in 0..INSTANCE_CALLS {
                    black_box(write_instance(face, NAMED_INSTANCE));
                }
            });
        },
    );
    group.operation("a static Wide Black instance of variable-cff2.otf", |op| {
        #[cfg(not(tinker_planning_baseline))]
        let face: &[u8] = &variable_cff2;
        #[cfg(not(tinker_planning_baseline))]
        assert_instance(face, *b"CFF ", "variable-cff2.otf");
        // The planning baseline reads no `CFF2` table: its arm writes the
        // `glyf` face whole in this one's place, as the operation its gate
        // pairs this one with does there.
        #[cfg(tinker_planning_baseline)]
        let face: &[u8] = &variable_glyf;
        op.per(Per::Bytes(INSTANCE_CALLS * face.len() as u64));
        op.iter(move || {
            for _ in 0..INSTANCE_CALLS {
                black_box(write_instance(face, NAMED_INSTANCE));
            }
        });
    });

    group.finish();
}

criterion_group! {
    name = benches;
    config = support::fine_config();
    targets = fonts
}
criterion_main!(benches);
