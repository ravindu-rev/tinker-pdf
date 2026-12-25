//! OpenType Layout — `GDEF`, `GSUB` and `GPOS` — AAT's `morx`, `kerx`,
//! `trak`, `feat` and `ankr`, and a Graphite description's `Silf`, `Glat`,
//! `Gloc`, `Feat` and `Sill`, executed against a glyph run.
//!
//! The repository's **twenty-fifth** target, and the one
//! `docs/design/shaping.md` names as the mitigation for its own untrusted-
//! input risk — *"malformed `GSUB`/`GPOS` from untrusted faces (cycles,
//! out-of-range offsets)"* — with the design requiring it to land in the same
//! milestone as the parser rather than after it.
//!
//! The surface is unusual in this tree and worth stating plainly. A layout
//! table is not a stream to be decoded once; it is a **graph of 16-bit
//! offsets that the font chooses**, walked repeatedly, with lookups that name
//! other lookups by index and subtables that name other subtables by 32-bit
//! offset. A file can therefore be small, valid-looking and unbounded, and
//! the three ways it can be — recursion, indirection and growth — are what
//! `tinker_pdf_shape::Limits` exists to stop.
//!
//! ## What the input is
//!
//! Two bytes of control, a glyph run, and the rest as a face. The face half
//! is driven **two ways**, because the two reach different code:
//!
//! 1. **As an sfnt**, through `Sfnt::parse` and `Layout::parse`. This is a
//!    real face's path, and a mutator that finds a table directory explores
//!    every table behind it.
//! 2. **As each of the three tables directly**, through
//!    `Layout::from_tables`, and as a `JSTF` through `Layout::with_jstf`.
//!    Without this the table parsers are reachable only behind a valid
//!    twelve-byte directory with a plausible checksum, and a mutator would
//!    spend its whole session on the container.
//!
//! Either way the layout is also placed at each axis's minimum, default and
//! maximum (`docs/design/shaping.md`, *Variation-aware shaping*): the record
//! each position's `FeatureVariations` selects, every feature and `rvrn`'s
//! lookups resolved through it, each ligature caret there, and the run
//! shaped there, its values moved by `GDEF`'s item variation store. A face's axes are
//! its `fvar`'s; the bytes read as tables are placed on three, since no
//! `fvar` is there to name them.
//!
//! The AAT tables are driven the same two ways (`docs/design/shaping.md`,
//! *AAT shaping*): the `morx`, `kerx`, `trak`, `feat` and `ankr` a face's
//! directory names, its `kerx` reading its attachment points from the face —
//! its `glyf` and its `ankr` — and the same bytes read as each of the five
//! tables. Each face's tables run over the glyph run as the shaper runs
//! them: the `morx` chain asked for the face's defaults, for OpenType
//! features named and for features set over them, then the advances, then
//! `kerx`, then the normal track at twelve points; along a line either way
//! and down a column. The run is kerned again at each axis's minimum,
//! default and maximum (`Kerx::at`), so a subtable's vectors are read there
//! by the scalars of the face's `gvar`'s shared tuples and an attachment's
//! control points moved by it — on the face's `fvar`'s axes, or three where
//! it names none, as the bytes read as tables are placed. Every accessor is
//! asked first: each chain, feature entry and subtable, each `kerx`
//! subtable, `trak` at sizes past either end and between, each `feat` record
//! and setting, and each glyph's anchors.
//!
//! The Graphite tables are driven the same two ways (*Graphite shaping*):
//! the description a face's directory names, run through
//! `graphite::shape_run` against the face's own metrics, and the same bytes
//! read as each of the five tables (`Tables::from_tables`), run through
//! `graphite::shape_tables` against a face of no tables. Each glyph stands
//! for the character its index spells, so a code the pseudo-glyph map names
//! is reachable, and the run is shaped at the features' defaults, at the
//! values a language and settings resolve to, and with none, along a line
//! either way; and, at the last of them, justified
//! (`graphite::justify_tables`) to be wider and narrower, by a little and by
//! as much as can be asked, the whole of it and its second half, at the
//! level that takes it and at the last there can be, and a line shared over
//! what the glyphs of its two halves can take
//! (`graphite::stretches_tables`, `graphite::share_line`). Every accessor is
//! asked first: each description's pseudo-glyphs, justification levels,
//! classes and passes, each rule's code, each glyph's attributes and octabox,
//! and each feature and language.
//!
//! The control byte picks the **limits** rather than the input, for the reason
//! `css` and `layout` already record: a target whose ceilings are all at
//! their shipped defaults never explores a refusal, because a 500 000-
//! operation budget cannot be crossed inside one iteration of anything a
//! mutator will build. The AAT, Graphite and variation ceilings ride on the
//! same bits — the machine transitions, the instructions, the collision work
//! and the variation reads on the operations', the chains and subtables a
//! table reads and a stack's depth on
//! the context length's, a chain's feature entries, the rule candidates and
//! the attachment depth on the extension depth's, the passes and attribute
//! runs on the nesting depth's, and a compressed table's size on the glyph
//! ceiling's — since two bytes hold no more.
//!
//! ## What is asserted beyond "it did not panic"
//!
//! - **The buffer never exceeds the glyph ceiling.** Not "was refused
//!   afterwards" — never exceeded, which is the difference between a budget
//!   and a post-mortem.
//! - **Clusters never go backwards, and none is invented.** Every cluster in
//!   the output was a cluster in the input, in order. This is the property
//!   milestone 7's `/ToUnicode` is built on: after a ligature there is
//!   nothing left but the cluster to say which characters went in, and a
//!   shaper that renumbered would produce text extraction that is plausible
//!   and wrong. An AAT rearrangement reorders glyphs, and merges the span it
//!   reordered to its least cluster as `Buffer::reorder` does, so the
//!   property holds of it as stated.
//! - **Shaping is deterministic**, which is ruling 4 asserted on an
//!   algorithm. Not free: the warning list is built by scanning for
//!   duplicates, and the lookup list is sorted.
//! - **A warning is recorded once.** A hostile face can make one refusal fire
//!   a hundred thousand times, and a list that grew with it would be the
//!   denial of service the budgets were added to prevent.
//! - **`lookups_for` is sorted and deduplicated**, whatever order the feature
//!   tags arrive in and however many features name one lookup — because a
//!   lookup run twice ligates the ligature.
//! - **Every accessor answers rather than panicking**, for every glyph, on
//!   every coverage and class-definition table the face carries.

//! # What this target cannot find, and what covers it instead
//!
//! Every assertion above is **structural**: shaping the same input twice
//! gives the same answer, `lookups_for` returns a sorted list without
//! repeats, clusters do not go backwards, and the glyph ceiling is refused
//! rather than exceeded. None of them asks whether the numbers are the ones
//! the input actually describes, so a decode that is well-formed and *wrong*
//! passes this target exactly as a correct one does.
//!
//! Determinism is the weakest of those and the easiest to misread: a shaper
//! that is consistently wrong is perfectly deterministic. Correctness lives
//! in `crates/tinker-pdf-shape/tests/aots.rs`, `text_rendering.rs` and
//! `fingerprints.rs`, which compare the glyphs that come out.
//!
//! This is the shape `brotli` records at length: an answer checked only
//! against other answers of the same tree, which a misreading they share
//! passes.
//!
//! # The first session, the hang it found, and the session after the fix
//!
//! **4 September 2026: 24 115 executions in 78 seconds — 309 a second — and
//! a timeout.** The corpus went from 8 seeds to 893 before it stopped.
//! `rustlang/rust:nightly`, rustc 1.100.0-nightly (a69a63265 2026-09-03),
//! cargo-fuzz 0.13.2, one core, on `x86_64-unknown-linux-gnu` in Docker
//! because libFuzzer does not build for `x86_64-pc-windows-msvc`. The session
//! was asked for 600 seconds and used 78.
//!
//! **Fixed, and the session re-run to completion.** Ruling 1's property is
//! "did not panic, hang, or exhaust memory", and this was the middle one: a
//! single 2 743-byte input ran for more than 28 seconds against a `-timeout`
//! of 25, on a target whose median execution takes about three milliseconds.
//! `cargo fuzz tmin` reduced it to **1 158 bytes**, sha256
//! `bc9832fe15aab8c359f56bcde6c63f5ba59854ee25e719ee9614381f819d3b9a`, and
//! could go no further; every minimisation step has to wait out the timeout,
//! which is why it stopped there rather than at something small enough to
//! paste into this header the way `pki_der`'s 42 bytes are. It is committed
//! instead, as `fuzz/corpus/shape/lookup-list-subtable-storm`.
//!
//! Where the time goes was then measured directly, on the host, in release
//! and without the sanitizer instrumentation the fuzz build carries. **The
//! whole input costs 3.37 seconds there**, and it is not spread out:
//!
//! - `Sfnt::parse` takes 3.1 µs and succeeds, but `Layout::parse` off the
//!   parsed face finds **neither `GSUB` nor `GPOS`**, so pass 1 — the face
//!   path, all three scripts — costs single-digit microseconds in total. It
//!   contributes nothing.
//! - **Pass 2 is all of it.** `Layout::from_tables(face, face, face)` reads
//!   the same 1 150 bytes *as* a lookup list and finds **174 lookups**;
//!   `substitute` over them takes 1.55 s and `position` 1.82 s. And the
//!   target runs `shape` twice there to compare the results, so the input
//!   costs about twice that per execution. The container's instrumented build
//!   is the rest of the distance to 28 seconds.
//!
//! Only **three glyphs** are being shaped, and the two control bytes decode
//! to the loosest ceilings the knobs offer: `max_operations` 500 000 and
//! `max_glyphs` 65 536, with `max_context_length` 64.
//!
//! One structural fact, read from `apply.rs` rather than inferred, and it was
//! the whole of it: the operation budget is per shaping run — `Runner::new`
//! sets `ops: 0` once per `substitute` or `position` — and `apply_at` charged
//! exactly **one** operation and then looped `for sub in 0..lookup.len()`
//! over every subtable of the lookup. So the budget bounded the number of
//! *attempts* and not the work each attempt did, while `subTableCount` is a
//! 16-bit field the input chooses. On this input the ceiling of half a
//! million was never reached at all: the run finished in its own time, having
//! grown three glyphs to 9 201.
//!
//! The fix is that the unit is the **subtable** — what is actually resolved
//! through any extension indirection and searched — with the attempt's own
//! charge paying for the first of them, so a lookup with one subtable costs
//! exactly one as before and no well-formed face's accounting moves. Measured
//! the same way on the machine that made the fix — where the *unfixed* code
//! costs 2.81 s for one pass rather than the 3.37 s above, which is what a
//! differently loaded host measures — the same input now costs **2.63 ms**.
//! It records `OperationBudgetExceeded` for both tables where it previously
//! recorded neither, and is driven by
//! `the_lookup_list_storm_reaches_the_operation_ceiling_and_returns` in
//! `crates/tinker-pdf-shape/tests/synthetic.rs` — with no clock in it, for
//! the reason `crates/tinker-pdf/tests/bounds_ledger.rs` gives.
//!
//! **The re-run, 4 September 2026: 24 586 executions in 601 seconds — 40 a
//! second — and clean.** No artifact, and `slowest_unit_time_sec` 0 against
//! the same `-timeout=25`, so nothing came within a second of the limit that
//! stopped the first session. The corpus went from 9 seeds to 1 017, 1 275
//! units added; peak RSS 506 MB. Same image and toolchain as above, one core.
//!
//! **40 a second is the slowest rate this repository has recorded, and it is
//! the fix showing up in the number rather than a second defect.** The first
//! session managed 309 because it spent 78 seconds and then stopped on one
//! input; this one spent the whole budget on a corpus that grew to a thousand
//! mutated lookup lists, and every one of those now runs *to* its ceiling
//! instead of running until somebody gives up. Half a million subtable
//! searches, over two tables, two runs and three scripts, is real work — tens
//! of milliseconds an execution under the sanitizer. So the ceiling is doing
//! what it is for, and whether half a million is the right number for a
//! shaping run is a separate question this session does not answer: ruling 3
//! says a ceiling moves on evidence, and the evidence here is that no input
//! reached a second, not that the ceiling is tight.
//!
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf_font::Sfnt;
use tinker_pdf_shape::aat::{
    Ankr, Feat, Kerx, Morx, Selection, Trak, ANKR, FEAT, KERX, MORX, TRAK,
};
use tinker_pdf_shape::graphite::{self, FeatureValues, Refusal, Tables};
use tinker_pdf_shape::{
    Buffer, Change, Direction, Jstf, JstfLangSys, Layout, Limits, MarkWidths, Mode, ShapedGlyph,
    Table, Tag, Warning,
};

/// The feature tags asked for, in an order that is not sorted, so that
/// `lookups_for`'s own sorting is exercised rather than inherited.
const FEATURES: [Tag; 6] = [
    Tag::new(b"test"),
    Tag::new(b"liga"),
    Tag::new(b"ccmp"),
    Tag::new(b"kern"),
    Tag::new(b"mark"),
    Tag::new(b"mkmk"),
];

/// The scripts tried, including one no face declares so the `DFLT` fallback
/// is on the path an ordinary input takes.
const SCRIPTS: [Tag; 3] = [Tag::new(b"latn"), Tag::new(b"arab"), Tag::new(b"zzzz")];

/// Runs both tables over one buffer and returns what came out.
fn shape(
    layout: &Layout<'_>,
    glyphs: &[u16],
    limits: Limits,
    script: Tag,
    marks: MarkWidths,
) -> Vec<ShapedGlyph> {
    let mut buffer = Buffer::from_glyphs(glyphs);
    for at in 0..buffer.len() {
        if let Some(glyph) = buffer.glyph_mut(at) {
            glyph.x_advance = 1000;
        }
    }

    if let Some(gsub) = layout.gsub() {
        let lookups = gsub.lookups_for(script, None, &FEATURES);
        assert!(
            lookups.windows(2).all(|pair| pair[0] < pair[1]),
            "lookups_for returned an unsorted or repeating list"
        );
        let warnings = layout.substitute(&mut buffer, &lookups, limits);
        check_warnings(&warnings);
        check_buffer(&buffer, glyphs, limits);
    }
    if let Some(gpos) = layout.gpos() {
        let lookups = gpos.lookups_for(script, None, &FEATURES);
        assert!(
            lookups.windows(2).all(|pair| pair[0] < pair[1]),
            "lookups_for returned an unsorted or repeating list"
        );
        let warnings = layout.position(&mut buffer, &lookups, limits, marks);
        check_warnings(&warnings);
        check_buffer(&buffer, glyphs, limits);
    }
    buffer.glyphs().to_vec()
}

fn check_warnings(warnings: &[tinker_pdf_shape::Warning]) {
    for (index, warning) in warnings.iter().enumerate() {
        assert!(
            !warnings[..index].contains(warning),
            "a warning was recorded twice instead of once"
        );
    }
}

/// The invariants a caller of this crate is entitled to rely on.
fn check_buffer(buffer: &Buffer, input: &[u16], limits: Limits) {
    // The ceiling bounds *growth*, so a run that arrived longer than the
    // ceiling is not a violation of it — nothing may make it longer still.
    assert!(
        buffer.len() <= limits.max_glyphs.max(input.len()),
        "the glyph ceiling was exceeded rather than refused"
    );
    let mut previous = None::<u32>;
    for glyph in buffer.glyphs() {
        if let Some(previous) = previous {
            assert!(
                glyph.cluster >= previous,
                "clusters went backwards: no lookup reorders, and an AAT \
                 rearrangement merges the span it reorders"
            );
        }
        previous = Some(glyph.cluster);
        assert!(
            usize::try_from(glyph.cluster).is_ok_and(|at| at < input.len()),
            "a cluster that was never in the input"
        );
    }
}

/// Asks every table accessor about every glyph the run mentions, so the
/// refusal paths are walked as often as the acceptance paths.
fn interrogate(layout: &Layout<'_>, glyphs: &[u16]) {
    if let Some(gdef) = layout.gdef() {
        for glyph in glyphs {
            let _ = gdef.glyph_class(*glyph);
            let _ = gdef.mark_attach_class(*glyph);
            if let Some(attachments) = gdef.attachments() {
                let _ = attachments.points(*glyph);
                let _ = attachments.coverage().map(|c| c.covers(*glyph));
            }
            if let Some(carets) = gdef.ligature_carets() {
                for caret in carets.carets(*glyph) {
                    if let tinker_pdf_shape::Caret::Coordinate { device, .. } = caret {
                        if let Some(device) = device {
                            let _ = device.delta(0);
                            let _ = device.delta(u16::MAX);
                            let _ = device.variation_index();
                        }
                    }
                }
            }
        }
        for set in 0..gdef.mark_glyph_set_count().min(64) {
            if let Some(coverage) = gdef.mark_glyph_set(set) {
                for glyph in glyphs {
                    let _ = coverage.covers(*glyph);
                }
            }
        }
        let _ = gdef.item_variation_store();
    }

    for table in [layout.gsub(), layout.gpos()].into_iter().flatten() {
        let scripts = table.scripts();
        for index in 0..scripts.len().min(64) {
            let _ = scripts.tag(index);
            let Some(script) = scripts.get(index) else {
                continue;
            };
            for lang in 0..script.len().min(64) {
                let _ = script.tag(lang);
                let Some(lang) = script.get(lang) else {
                    continue;
                };
                let _ = lang.required_feature();
                for feature in 0..lang.len().min(64) {
                    let _ = lang.feature(feature);
                }
            }
        }
        let features = table.features();
        for index in 0..features.len().min(64) {
            let _ = features.tag(index);
            if let Some(feature) = features.get(index) {
                for lookup in 0..feature.len().min(64) {
                    let _ = feature.lookup(lookup);
                }
            }
        }
        let lookups = table.lookups();
        for index in 0..lookups.len().min(64) {
            let Some(lookup) = lookups.get(index) else {
                continue;
            };
            let _ = lookup.kind();
            let _ = lookup.flags();
            let _ = lookup.mark_filtering_set();
            for sub in 0..lookup.len().min(64) {
                let _ = lookup.subtable(sub);
            }
        }
        if let Some(variations) = table.feature_variations() {
            let _ = variations.version();
            for index in 0..variations.len().min(64) {
                if let Some(conditions) = variations.conditions(index) {
                    for condition in 0..conditions.len().min(64) {
                        let _ = conditions.get(condition);
                    }
                }
                if let Some(substitutions) = variations.substitutions(index) {
                    let _ = substitutions.version();
                    for at in 0..substitutions.len().min(64) {
                        let _ = substitutions.get(at);
                    }
                    for feature in 0..64u16 {
                        let _ = substitutions.find(feature);
                    }
                }
            }
        }
    }

    if let Some(jstf) = layout.jstf() {
        interrogate_jstf(jstf);
    }
}

/// Every structure of a `JSTF`: each script's extender glyphs and language
/// systems, each priority's eight modification lists and two `JstfMax`
/// tables, and each `JstfMax` lookup's subtables.
fn interrogate_jstf(jstf: &Jstf<'_>) {
    let _ = jstf.minor_version();
    for index in 0..jstf.len().min(64) {
        let _ = jstf.tag(index);
        let Some(script) = jstf.get(index) else {
            continue;
        };
        if let Some(extenders) = script.extender_glyphs() {
            for at in 0..extenders.len().min(64) {
                let _ = extenders.get(at);
            }
        }
        let mut systems: Vec<JstfLangSys<'_>> = script.default_lang_sys().into_iter().collect();
        for lang in 0..script.len().min(64) {
            let _ = script.tag(lang);
            systems.extend(script.get(lang));
        }
        for tag in SCRIPTS {
            let _ = script.lang_sys(Some(tag));
        }
        for system in systems {
            for at in 0..system.len().min(64) {
                let Some(priority) = system.get(at) else {
                    continue;
                };
                for mode in [Mode::Shrinkage, Mode::Extension] {
                    for table in [Table::Gsub, Table::Gpos] {
                        for change in [Change::Enable, Change::Disable] {
                            if let Some(list) = priority.mod_list(mode, table, change) {
                                for lookup in 0..list.len().min(64) {
                                    let _ = list.lookup(lookup);
                                }
                            }
                        }
                    }
                    if let Some(max) = priority.max(mode) {
                        for lookup in 0..max.len().min(64) {
                            if let Some(lookup) = max.lookup(lookup) {
                                let _ =
                                    (lookup.kind(), lookup.flags(), lookup.mark_filtering_set());
                                for sub in 0..lookup.len().min(64) {
                                    let _ = lookup.subtable(sub);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The axes the bytes read as tables are placed on: no `fvar` is there to
/// say how many, and three let a condition name an axis the face has and one
/// it has not.
const TABLE_AXES: u16 = 3;

/// The layout placed at each axis's minimum, default and maximum
/// (`docs/design/shaping.md`, *Variation-aware shaping*): each position's
/// `FeatureVariations` selection, every feature and `rvrn`'s lookups resolved
/// through the record it selects, each ligature caret at the position, and
/// the buffer run through the lookups the features resolve to there, twice,
/// every value a `VariationIndex` names moved by `GDEF`'s store. A selection
/// and a store name each refusal once, as every warning is.
fn drive_positions(layout: &Layout<'_>, glyphs: &[u16], limits: Limits, marks: MarkWidths) {
    let axes = layout.axes();
    for coordinate in [-0x4000i16, 0, 0x4000] {
        let coordinates = vec![coordinate; axes];
        let (placed, warnings) = layout.at(Some(&coordinates), &limits);
        check_warnings(&warnings);
        // Each ligature caret at the position, through the deltas `GDEF`'s
        // store gives there.
        let mut deltas = placed.deltas(&limits);
        if let Some(carets) = placed.gdef().and_then(|gdef| gdef.ligature_carets()) {
            for glyph in glyphs {
                for caret in carets.carets(*glyph) {
                    let _ = caret.at(&mut deltas);
                }
            }
        }
        check_warnings(deltas.warnings());
        for table in [placed.gsub(), placed.gpos()].into_iter().flatten() {
            let _ = table.variation_record();
            for index in 0..table.features().len().min(64) {
                let _ = table.feature(u16::try_from(index).unwrap_or(u16::MAX));
            }
            for script in SCRIPTS {
                let _ = table.rvrn_lookups(script, None);
            }
        }
        let once = shape(&placed, glyphs, limits, SCRIPTS[0], marks);
        let twice = shape(&placed, glyphs, limits, SCRIPTS[0], marks);
        assert!(once == twice, "shaping at a position is not deterministic");
    }
}

/// The OpenType features an AAT run names, by `docs/design/shaping.md`'s
/// table: two that ask AAT features, `kern`, which asks `morx` nothing, and
/// one no AAT feature answers.
const AAT_FEATURES: [Tag; 4] = [
    Tag::new(b"liga"),
    Tag::new(b"smcp"),
    Tag::new(b"kern"),
    Tag::new(b"zzzz"),
];

/// Settings over a face's defaults: a tag set to 0, which asks a
/// non-exclusive feature's off-setting and nothing of an exclusive one, and
/// two set above 0.
const AAT_SETTINGS: [(Tag, u32); 3] = [
    (Tag::new(b"liga"), 0),
    (Tag::new(b"onum"), 1),
    (Tag::new(b"ss01"), 3),
];

/// The directions an AAT table runs over a run in: along a line either way,
/// and down a column, where a vertical subtable runs and a horizontal one
/// does not.
const AAT_DIRECTIONS: [Direction; 3] = [
    Direction::LeftToRight,
    Direction::RightToLeft,
    Direction::TopToBottom,
];

/// The sizes `trak` is asked at, points as 16.16: either end of the range,
/// a negative size, none, and sizes between and on a half point.
const TRAK_SIZES: [i32; 6] = [
    i32::MIN,
    -(12 << 16),
    0,
    9 << 16,
    (18 << 16) | 0x8000,
    i32::MAX,
];

/// The track values `trak` is asked for, 16.16: the normal track, either
/// side of it, and either end of the range.
const TRAK_TRACKS: [i32; 5] = [i32::MIN, -(1 << 16), 0, 1 << 16, i32::MAX];

/// The size a run's normal track is added at: twelve points.
const RUN_SIZE: i32 = 12 << 16;

/// A face's AAT tables, wherever they were read from, and the axes its
/// `kerx` is kerned on at a position.
#[derive(Clone, Copy)]
struct Aat<'a> {
    morx: Option<Morx<'a>>,
    kerx: Option<Kerx<'a>>,
    trak: Option<Trak<'a>>,
    feat: Option<Feat<'a>>,
    ankr: Option<Ankr<'a>>,
    axes: usize,
}

impl<'a> Aat<'a> {
    /// The same bytes read as each of the five tables, so a malformed chain
    /// is reachable without a valid directory in front of it; its `kerx`
    /// reads no face, so an attachment action names no point and a vector
    /// at a position is its default, and is placed on [`TABLE_AXES`].
    fn from_bytes(bytes: &'a [u8]) -> Self {
        Self {
            morx: Morx::parse(bytes),
            kerx: Kerx::parse(bytes),
            trak: Trak::parse(bytes),
            feat: Feat::parse(bytes),
            ankr: Ankr::parse(bytes),
            axes: usize::from(TABLE_AXES),
        }
    }

    /// The tables the face's directory names, its `kerx` reading its glyphs'
    /// points from the face — its `glyf` and its `ankr` — and, at a
    /// position, its `gvar`, as the shaper's does, on the axes `layout`
    /// reads the face's variation data against, or [`TABLE_AXES`] for a face
    /// that names none.
    fn from_face(sfnt: &'a Sfnt<'a>, layout: &Layout<'_>) -> Self {
        let table = |tag: Tag| sfnt.table(tag.0);
        let axes = match layout.axes() {
            0 => usize::from(TABLE_AXES),
            axes => axes,
        };
        Self {
            morx: table(MORX).and_then(Morx::parse),
            kerx: table(KERX)
                .and_then(Kerx::parse)
                .map(|kerx| kerx.with_face(sfnt)),
            trak: table(TRAK).and_then(Trak::parse),
            feat: table(FEAT).and_then(Feat::parse),
            ankr: table(ANKR).and_then(Ankr::parse),
            axes,
        }
    }
}

/// Asks every AAT accessor about the tables and every glyph the run
/// mentions, so the refusal paths are walked as often as the acceptance
/// paths.
fn interrogate_aat(aat: &Aat<'_>, glyphs: &[u16], limits: &Limits) {
    if let Some(morx) = &aat.morx {
        let _ = (morx.version(), morx.chain_count());
        let (chains, warnings) = morx.chains(limits);
        check_warnings(&warnings);
        for chain in &chains {
            let _ = (
                chain.index(),
                chain.default_flags(),
                chain.flags(&Selection::defaults()),
                chain.features().len(),
            );
            for subtable in chain.subtables() {
                let _ = (
                    subtable.index(),
                    subtable.kind(),
                    subtable.body().len(),
                    subtable.applies(false),
                    subtable.applies(true),
                    subtable.traversal(false),
                    subtable.traversal(true),
                );
            }
        }
    }
    if let Some(kerx) = &aat.kerx {
        let _ = (kerx.version(), kerx.subtable_count());
        let (subtables, warnings) = kerx.subtables(limits);
        check_warnings(&warnings);
        for subtable in &subtables {
            let _ = (subtable.index(), subtable.format(), subtable.bytes().len());
        }
    }
    if let Some(trak) = &aat.trak {
        let _ = (trak.has_horizontal(), trak.has_vertical());
        for size in TRAK_SIZES {
            let _ = trak.normal(size);
            for track in TRAK_TRACKS {
                let _ = trak.value(track, size);
            }
        }
    }
    if let Some(feat) = &aat.feat {
        for n in 0..feat.feature_count().min(64) {
            let Some(feature) = feat.feature_at(n) else {
                continue;
            };
            let _ = (
                feature.exclusive(),
                feature.default_index(),
                feature.default_setting(),
            );
            for setting in 0..feature.setting_count.min(64) {
                let _ = feature.setting(setting);
            }
            let _ = (
                feat.feature(feature.feature),
                feat.exclusive(feature.feature),
            );
        }
        let _ = feat.feature(u16::MAX);
    }
    if let Some(ankr) = &aat.ankr {
        for glyph in glyphs {
            let count = ankr.count(*glyph).unwrap_or(0).min(64);
            for index in 0..count {
                let _ = ankr.point(*glyph, u16::try_from(index).unwrap_or(u16::MAX));
            }
            let _ = ankr.point(*glyph, u16::MAX);
        }
    }
}

/// Runs a face's AAT tables over the glyph run as the shaper runs them, in
/// each direction and under each selection, twice each, and holds the run
/// to the invariants after every table.
fn drive_aat(aat: &Aat<'_>, glyphs: &[u16], limits: Limits) {
    interrogate_aat(aat, glyphs, &limits);
    let feat = aat.feat.as_ref();
    let (named, refused) = Selection::from_opentype(Some(&AAT_FEATURES), &[], feat);
    check_warnings(&refused);
    let (set, refused) = Selection::from_opentype(None, &AAT_SETTINGS, feat);
    check_warnings(&refused);
    for selection in [Selection::defaults(), named, set] {
        for direction in AAT_DIRECTIONS {
            let once = shape_aat(aat, &selection, glyphs, direction, limits, None);
            let twice = shape_aat(aat, &selection, glyphs, direction, limits, None);
            assert!(once == twice, "AAT shaping is not deterministic");
        }
    }
    // At each axis's minimum, default and maximum, where `kerx` reads its
    // vectors and its attachments' control points.
    for coordinate in [-0x4000i16, 0, 0x4000] {
        let coordinates = vec![coordinate; aat.axes];
        for direction in AAT_DIRECTIONS {
            let at = Some(coordinates.as_slice());
            let selection = Selection::defaults();
            let once = shape_aat(aat, &selection, glyphs, direction, limits, at);
            let twice = shape_aat(aat, &selection, glyphs, direction, limits, at);
            assert!(
                once == twice,
                "AAT shaping at a position is not deterministic"
            );
        }
    }
}

/// One run through a face's AAT tables: `morx` asked for `selection`, the
/// advances filled after it, `kerx` at `coordinates` where they are given,
/// and the normal track at [`RUN_SIZE`].
fn shape_aat(
    aat: &Aat<'_>,
    selection: &Selection,
    glyphs: &[u16],
    direction: Direction,
    limits: Limits,
    coordinates: Option<&[i16]>,
) -> (Vec<ShapedGlyph>, Vec<Warning>) {
    let mut buffer = Buffer::from_glyphs(glyphs);
    buffer.set_direction(direction);
    let mut warnings = Vec::new();
    if let Some(morx) = &aat.morx {
        let refused = morx.run(&mut buffer, selection, &limits);
        check_warnings(&refused);
        check_buffer(&buffer, glyphs, limits);
        warnings.extend(refused);
    }
    for at in 0..buffer.len() {
        if let Some(glyph) = buffer.glyph_mut(at) {
            glyph.x_advance = 1000;
        }
    }
    if let Some(kerx) = aat.kerx {
        let refused = kerx.at(coordinates, aat.axes).run(&mut buffer, &limits);
        check_warnings(&refused);
        check_buffer(&buffer, glyphs, limits);
        warnings.extend(refused);
    }
    if let Some(Ok(Some(value))) = aat.trak.map(|trak| trak.normal(RUN_SIZE)) {
        for at in 0..buffer.len() {
            if let Some(glyph) = buffer.glyph_mut(at) {
                glyph.x_advance = glyph.x_advance.saturating_add(value);
            }
        }
    }
    (buffer.glyphs().to_vec(), warnings)
}

/// A face of no tables: the metrics a Graphite description read from bare
/// bytes runs against, every advance 0 and no glyph's box.
const NO_TABLES: [u8; 12] = [0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// The language a Graphite run's feature values are resolved for, and the
/// features it turns on and sets: tags its `Feat` may or may not declare.
const GRAPHITE_LANGUAGE: Tag = Tag::new(b"urd ");
/// See [`GRAPHITE_LANGUAGE`].
const GRAPHITE_ON: [Tag; 2] = [Tag::new(b"liga"), Tag::new(b"ss01")];
/// See [`GRAPHITE_LANGUAGE`].
const GRAPHITE_SETTINGS: [(Tag, u32); 2] = [(Tag::new(b"cv01"), 2), (Tag::new(b"ss01"), 0)];

/// Each refusal once: a description's refusals are a run's warnings.
fn check_refusals(refusals: &[Refusal]) {
    for (index, refusal) in refusals.iter().enumerate() {
        assert!(
            !refusals[..index].contains(refusal),
            "a Graphite refusal was recorded twice instead of once"
        );
    }
}

/// What a caller of a Graphite run is entitled to rely on: the glyph
/// ceiling bounds growth, and clusters never go backwards and are never
/// invented.
fn check_slots(glyphs: &[ShapedGlyph], input: usize, limits: Limits) {
    assert!(
        glyphs.len() <= limits.max_glyphs.max(input),
        "the glyph ceiling was exceeded rather than refused"
    );
    let mut previous = None::<u32>;
    for glyph in glyphs {
        if let Some(previous) = previous {
            assert!(glyph.cluster >= previous, "clusters went backwards");
        }
        previous = Some(glyph.cluster);
        assert!(
            usize::try_from(glyph.cluster).is_ok_and(|at| at < input),
            "a cluster that was never in the input"
        );
    }
}

/// Asks every Graphite accessor about the tables and every glyph the run
/// mentions.
fn interrogate_graphite(tables: &Tables<'_>, glyphs: &[u16], limits: &Limits) {
    let _ = (
        tables.silf().len(),
        tables.glat().map(<[u8]>::len),
        tables.gloc().map(<[u8]>::len),
        tables.refusals().len(),
    );
    if let Some(Ok(attributes)) = tables.attributes(limits) {
        for glyph in glyphs {
            for number in 0..8 {
                let _ = attributes.lookup(*glyph, number);
            }
            let _ = attributes.octabox(*glyph);
        }
    }
    if let Some(Ok(features)) = tables.features() {
        for index in 0..features.len().min(64) {
            let _ = (
                features.feature(index),
                features.settings(index).len(),
                features.default_value(index),
                features.max_value(index),
                features.declares(index, 1),
            );
        }
    }
    if let Some(Ok(languages)) = tables.languages() {
        for index in 0..languages.len().min(64) {
            let _ = (languages.code(index), languages.settings(index).len());
        }
    }
    let Ok(silf) = graphite::Silf::parse(tables.silf()) else {
        return;
    };
    let _ = (silf.version(), silf.compiler_version());
    for index in 0..silf.len().min(8) {
        let Ok(description) = silf.description(index) else {
            continue;
        };
        for at in 0..usize::from(description.pseudo_count()).min(64) {
            let _ = description.pseudo_mapping(at);
        }
        for level in 0..description.levels.len() {
            let _ = description.stretch_high(level);
        }
        let classes = description.classes();
        for class in 0..classes.len().min(64) {
            let _ = (
                classes.kind(class),
                classes.class_len(class),
                classes.glyph(class, 0),
            );
            for glyph in glyphs {
                let _ = classes.index(class, *glyph);
            }
        }
        for at in 0..usize::from(description.passes).min(64) {
            let Ok(pass) = description.pass(at, limits) else {
                continue;
            };
            let _ = (
                pass.number(),
                pass.has_machine(),
                pass.collision_runs(),
                pass.is_reversed(),
                pass.pass_constraint().map(<[u8]>::len),
            );
            for rule in 0..pass.rules.min(64) {
                let _ = (
                    pass.constraint(rule).map(<[u8]>::len),
                    pass.action(rule).map(<[u8]>::len),
                );
            }
        }
    }
}

/// Runs a description's tables over the glyph run, against `face`'s
/// metrics: at no feature values, at the features' defaults and at what a
/// language and settings resolve, along a line either way, twice each; and
/// at the last of them justified, wider and narrower, twice each.
fn drive_graphite(face: &Sfnt<'_>, tables: &Tables<'_>, glyphs: &[u16], limits: Limits) {
    interrogate_graphite(tables, glyphs, &limits);
    let mapped: Vec<(u16, char, u32)> = glyphs
        .iter()
        .enumerate()
        .map(|(at, glyph)| {
            let character = char::from_u32(u32::from(*glyph)).unwrap_or('\u{FFFD}');
            (*glyph, character, u32::try_from(at).unwrap_or(u32::MAX))
        })
        .collect();
    let mut values = vec![FeatureValues::default()];
    if let Some(Ok(features)) = tables.features() {
        values.push(FeatureValues::defaults(&features));
        let languages = tables.languages().and_then(Result::ok);
        let (resolved, refused) = FeatureValues::resolve(
            &features,
            languages.as_ref(),
            Some(GRAPHITE_LANGUAGE),
            &GRAPHITE_ON,
            &GRAPHITE_SETTINGS,
        );
        check_refusals(&refused);
        values.push(resolved);
    }
    let count = glyphs.len();
    let last = values.len().saturating_sub(1);
    for (nth, values) in values.iter().enumerate() {
        for (script, right_to_left) in [(Tag::new(b"latn"), false), (Tag::new(b"arab"), true)] {
            let asked = graphite::Request {
                scripts: &[script],
                mapped: &mapped,
                values,
                right_to_left,
                limits: &limits,
            };
            let once = graphite::shape_tables(face, tables, &asked);
            check_refusals(&once.1);
            check_slots(&once.0, count, limits);
            let twice = graphite::shape_tables(face, tables, &asked);
            assert!(once == twice, "Graphite shaping is not deterministic");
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
                check_refusals(&once.1);
                if let Some(justified) = &once.0 {
                    check_slots(justified, count, limits);
                }
                let twice = justify(None);
                assert!(once == twice, "Graphite justification is not deterministic");
                let last = justify(Some(graphite::JUSTIFY_LEVELS - 1));
                check_refusals(&last.1);
                if let Some(justified) = &last.0 {
                    check_slots(justified, count, limits);
                }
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
                "a glyph takes nothing, or weighs what none does"
            );
            let (rank, shares) = graphite::share_line(&stretches, 700);
            assert!(
                rank < graphite::JUSTIFY_LEVELS
                    && shares.iter().all(|share| *share >= 0)
                    && shares.iter().sum::<i64>() <= 700,
                "a line shares more than it has"
            );
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let (control, rest) = data.split_at(data.len().min(2));
    let knobs = control.first().copied().unwrap_or(0);
    let more = control.get(1).copied().unwrap_or(0);

    // Small enough that every ceiling is crossable inside one iteration, and
    // varied enough that both sides of each are reachable from one corpus.
    let limits = Limits {
        max_nesting_depth: u32::from(knobs & 3),
        max_extension_depth: u32::from((knobs >> 2) & 3),
        max_context_length: match (knobs >> 4) & 3 {
            0 => 1,
            1 => 4,
            2 => 64,
            _ => 4_096,
        },
        max_operations: match (knobs >> 6) & 3 {
            0 => 0,
            1 => 16,
            2 => 4_096,
            _ => 500_000,
        },
        max_glyphs: match more & 3 {
            0 => 1,
            1 => 8,
            2 => 512,
            _ => 65_536,
        },
        max_index_bytes: Limits::DEFAULT.max_index_bytes,
        max_table_bytes: match more & 3 {
            0 => 64,
            1 => 4_096,
            2 => 1 << 20,
            _ => Limits::DEFAULT.max_table_bytes,
        },
        max_attribute_runs: match knobs & 3 {
            0 => 0,
            1 => 1,
            2 => 16,
            _ => Limits::DEFAULT.max_attribute_runs,
        },
        max_passes: match knobs & 3 {
            0 => 0,
            1 => 1,
            2 => 4,
            _ => Limits::DEFAULT.max_passes,
        },
        max_rule_candidates: match (knobs >> 2) & 3 {
            0 => 0,
            1 => 1,
            2 => 16,
            _ => Limits::DEFAULT.max_rule_candidates,
        },
        max_transitions: match (knobs >> 6) & 3 {
            0 => 1,
            1 => 16,
            2 => 256,
            _ => Limits::DEFAULT.max_transitions,
        },
        max_subtables: match (knobs >> 4) & 3 {
            0 => 1,
            1 => 4,
            2 => 64,
            _ => Limits::DEFAULT.max_subtables,
        },
        max_feature_entries: match (knobs >> 2) & 3 {
            0 => 0,
            1 => 1,
            2 => 16,
            _ => Limits::DEFAULT.max_feature_entries,
        },
        max_collision_work: match (knobs >> 6) & 3 {
            0 => 0,
            1 => 16,
            2 => 4_096,
            _ => 500_000,
        },
        max_attachment_depth: match (knobs >> 2) & 3 {
            0 => 0,
            1 => 1,
            2 => 8,
            _ => Limits::DEFAULT.max_attachment_depth,
        },
        max_stack_depth: match (knobs >> 4) & 3 {
            0 => 1,
            1 => 4,
            2 => 64,
            _ => Limits::DEFAULT.max_stack_depth,
        },
        max_instructions: match (knobs >> 6) & 3 {
            0 => 0,
            1 => 16,
            2 => 4_096,
            _ => 500_000,
        },
        max_variation_reads: match (knobs >> 6) & 3 {
            0 => 0,
            1 => 16,
            2 => 4_096,
            _ => Limits::DEFAULT.max_variation_reads,
        },
        max_jstf_priorities: match (knobs >> 6) & 3 {
            0 => 0,
            1 => 1,
            2 => 4,
            _ => Limits::DEFAULT.max_jstf_priorities,
        },
    };
    let marks = if more & 4 == 0 {
        MarkWidths::ZeroByGdef
    } else {
        MarkWidths::AsSupplied
    };

    // The glyph run: as many glyphs as the third control nibble asks for,
    // read from the front of the body. Small on purpose — the interesting
    // failures are in the table walk, not in how many glyphs it walks over.
    let count = usize::from(more >> 3);
    let glyphs: Vec<u16> = rest
        .chunks_exact(2)
        .take(count)
        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
        .collect();
    let face = rest.get(count.saturating_mul(2)..).unwrap_or(&[]);

    // 1. The bytes as a face, which is the path a real font takes: its
    //    OpenType Layout tables, its AAT tables, which read its points, and
    //    its Graphite description, against its metrics.
    if let Some(sfnt) = Sfnt::parse(face) {
        let layout = Layout::parse(&sfnt);
        interrogate(&layout, &glyphs);
        for script in SCRIPTS {
            let once = shape(&layout, &glyphs, limits, script, marks);
            let twice = shape(&layout, &glyphs, limits, script, marks);
            assert!(once == twice, "shaping is not deterministic");
        }
        drive_positions(&layout, &glyphs, limits, marks);
        drive_aat(&Aat::from_face(&sfnt, &layout), &glyphs, limits);
        if let Some(tables) = Tables::parse(&sfnt, &limits) {
            drive_graphite(&sfnt, &tables, &glyphs, limits);
        }
    }

    // 2. The same bytes as each of the three tables, and as `JSTF`, so a
    //    malformed lookup list is reachable without a valid directory in
    //    front of it; and as each of the five AAT tables, and each of the
    //    five Graphite ones, for a malformed chain or description likewise.
    let layout = Layout::from_tables(Some(face), Some(face), Some(face)).with_jstf(Some(face));
    interrogate(&layout, &glyphs);
    let once = shape(&layout, &glyphs, limits, SCRIPTS[0], marks);
    let twice = shape(&layout, &glyphs, limits, SCRIPTS[0], marks);
    assert!(once == twice, "shaping is not deterministic");
    drive_positions(&layout.with_axes(TABLE_AXES), &glyphs, limits, marks);
    drive_aat(&Aat::from_bytes(face), &glyphs, limits);
    let bare = Some(face);
    if let Some(tables) = Tables::from_tables(bare, bare, bare, bare, bare, &limits) {
        if let Some(no_tables) = Sfnt::parse(&NO_TABLES) {
            drive_graphite(&no_tables, &tables, &glyphs, limits);
        }
    }
});
