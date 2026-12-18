//! The shaper's own entry points: arbitrary text, resolved and shaped against
//! an arbitrary face.
//!
//! The repository's **twenty-sixth** target, and the second on
//! `tinker-pdf-shape`. `shape.rs` covers milestone 1 of
//! `docs/design/shaping.md` — `Layout`, `Buffer`, and a lookup list executed
//! against glyph indices a caller supplied. It does not reach milestones 2 to
//! 4, which is the larger untrusted surface of the two and the one a consumer
//! actually calls: `Paragraph::new` runs UAX #9 over text this engine did not
//! write, `itemize` cuts it into runs, and `Shaper::shape_text` drives `GSUB`
//! and `GPOS` from a face this engine did not write either.
//!
//! It is a second target rather than more of the first because the *input*
//! wants a different shape. `shape.rs` wants glyph indices and table bytes and
//! nothing else, and a mutator that found a good table directory should keep
//! exploring behind it; this one wants a string, and a corpus that mixed the
//! two would spend half its budget feeding text to a target that has no text
//! in it.
//!
//! ## What the input is
//!
//! One control byte, a text length, that many bytes of text, and the rest as a
//! face. The text is taken lossily as UTF-8 rather than rejected, so no input
//! is wasted: an invalid sequence becomes `U+FFFD`, which is a character a
//! reader can type and a perfectly good thing to shape.
//!
//! ## What is asserted beyond "it did not panic"
//!
//! - **Determinism**, which is ruling 4 asserted on an algorithm rather than
//!   on a bitmap. The same text and the same face resolve to the same levels
//!   and shape to the same glyphs, twice, every time. `shape.rs` asserts this
//!   for the `Layout` path; this asserts it for the path that has bidi,
//!   itemization, joining forms and feature masks in front of it.
//! - **Reordering is a permutation.** `reorder` returning anything that is not
//!   each of `0..n` exactly once is a defect that silently drops or duplicates
//!   a glyph on the page, and it is two lines to rule out. The same is
//!   asserted of a line's visual order, which is the L rules rather than L2
//!   alone and can legitimately be *shorter* — X9 removes characters — but
//!   still may not repeat one or invent one.
//! - **Levels are in range.** UAX #9's `max_depth` is 125 and rule X1 says an
//!   embedding past it overflows rather than nesting, so a level above 126 is
//!   a resolver that stopped counting.
//! - **Itemization tiles the text exactly**: the runs are in order, they do
//!   not overlap, they leave no gap, they start and end on character
//!   boundaries, and together they are the whole paragraph. A run boundary
//!   inside a code point would panic a consumer that sliced on it, and a gap
//!   would be text that never reached a glyph.
//! - **A column is cut and set as it says.** Every paragraph is itemized and
//!   shaped a second time as a column (`itemize_vertical`): a line's runs are
//!   all horizontal and a column's all upright or sideways, its cuts tile the
//!   text as a line's do, only an upright run is set top to bottom, a shaped
//!   run stands as its run did, and no upright glyph advances across its
//!   column. The upright runs are where a mutator's `vhea`, `vmtx`, `VORG`
//!   and glyph bounds are read.
//! - **Every cluster points into its own run**, and clusters never go
//!   backwards. This is what milestone 7's `/ToUnicode` is built on: after a
//!   ligature there is nothing left but the cluster to say which characters
//!   went into it.
//! - **A kept `Plans` changes nothing.** The paragraph is shaped again
//!   through one `Plans` — once building it and once reading it back — and
//!   through one whose index ceiling is too small to hold anything, and every
//!   run's glyphs and warnings must be the ones the shaper with no `Plans`
//!   gives: the lookup plans and coverage indexes may change how fast a face
//!   shapes and never what it shapes to, on whatever face a mutator writes.
//! - **An instance is shaped as the face as it stands is.** Every paragraph
//!   is shaped again with every axis at its minimum and with every axis at
//!   its maximum (`Shaper::with_coordinates`), where a mutator's `fvar`,
//!   feature variations, `GDEF` store, `HVAR` and `gvar` phantom points are
//!   read — three axes for a face with no `fvar`, which is then read as a
//!   static instance. Each is held to every structural property above,
//!   twice over for determinism, and through the kept `Plans` too, whose
//!   plans a selected record must key apart from the default's.
//! - **A justify call takes no more than it is asked for.** Every run is
//!   justified by its face's `JSTF` (`Shaper::justify`) to a quarter of its
//!   advance and one unit more, and shrunk by as much, and extended by as
//!   much within the first half of its text (`Shaper::justify_within`), as a
//!   run shaped beside a context is, where a mutator's priorities,
//!   modification lists and `JstfMax` lookups are read: what it takes is of
//!   the width's sign and never past it, the run it gives back is held to
//!   every property a shaped run is, and its glyphs are part of what the
//!   determinism and `Plans` comparisons compare.
//! - **Substitution does not run away.** A shaped run is never longer than
//!   the greater of [`Limits::max_glyphs`] and the run's own byte length —
//!   the ceiling is a budget for what `GSUB` *adds*, and the buffer it is
//!   spent against is filled one glyph per character before any lookup runs.
//!   Asserting the ceiling alone is asserting something this API does not
//!   promise, which is what this target did until 21 September 2026.

//! # What this target cannot find, and what covers it instead
//!
//! Every assertion above is **structural**: a paragraph resolves as many
//! characters as it was given, no embedding level passes X1's maximum,
//! reordering is a permutation, and a visual order names only characters the
//! paragraph has. None of them asks whether the numbers are the ones the
//! input actually describes, so a decode that is well-formed and *wrong*
//! passes this target exactly as a correct one does.
//!
//! Those are strong invariants and still not correctness: a bidi
//! implementation that resolved every level to the wrong *value* satisfies
//! all four. Correctness lives in `crates/tinker-pdf-
//! shape/tests/bidi_conformance.rs`, which runs the Unicode conformance data.
//!
//! This is the shape `brotli` records at length, and the difference is worth
//! keeping in view: there, nothing in the tree can supply the missing check
//! at all — rule 1 leaves no encoder to round-trip against and ruling 13 bars
//! a second decoder. Here the check exists, and it is somewhere else.
//!
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf_font::variation::DesignSpace;
use tinker_pdf_font::Sfnt;
use tinker_pdf_shape::bidi::{self, BaseDirection, Paragraph};
use tinker_pdf_shape::shape::{itemize, itemize_vertical, Shaper};
use tinker_pdf_shape::{Direction, Limits, Orientation, Plans, ShapedGlyph, ShapedRun, Warning};

/// The three base directions, so P2/P3's own resolution and the two
/// overrides are all on the path an ordinary input takes.
const DIRECTIONS: [BaseDirection; 3] = [
    BaseDirection::Auto,
    BaseDirection::LeftToRight,
    BaseDirection::RightToLeft,
];

/// Rule X1's `max_depth` is 125, and a level of 126 is reachable because an
/// isolate initiator is counted at the level *outside* the one it opens.
const DEEPEST: u8 = 126;

/// Whether `order` uses each of `0..len` exactly once.
fn is_permutation(order: &[usize], len: usize) -> bool {
    if order.len() != len {
        return false;
    }
    let mut seen = vec![false; len];
    for at in order {
        match seen.get_mut(*at) {
            Some(slot) if !*slot => *slot = true,
            _ => return false,
        }
    }
    true
}

/// The properties a caller of `bidi` is entitled to rely on.
fn check_paragraph(text: &str, paragraph: &Paragraph) {
    let count = text.chars().count();
    assert_eq!(
        paragraph.levels().len(),
        count,
        "a paragraph resolved a different number of characters than it was given"
    );
    for level in paragraph.levels() {
        assert!(
            level.number() <= DEEPEST,
            "an embedding level past X1's max_depth: {}",
            level.number()
        );
    }

    let order = bidi::reorder(paragraph.levels());
    assert!(
        is_permutation(&order, count),
        "reorder did not return a permutation: a glyph would be dropped or drawn twice"
    );

    let line = paragraph.line(0..paragraph.len());
    assert_eq!(
        line.levels().len(),
        count,
        "a whole-paragraph line lost characters"
    );
    // The visual order of a *line* may be shorter than the line, because X9
    // removes the embedding initiators and `PDF` — but every index in it is
    // still a distinct character of the paragraph.
    let mut seen = vec![false; count];
    for at in line.visual_order() {
        let slot = seen
            .get_mut(*at)
            .expect("a visual order named a character the paragraph does not have");
        assert!(!*slot, "a visual order named one character twice");
        *slot = true;
    }
}

/// The properties a caller of `itemize` or `itemize_vertical` is entitled to
/// rely on: the runs tile the text, and a line's are all horizontal while a
/// column's all stand one way or the other in it.
fn check_runs(text: &str, runs: &[tinker_pdf_shape::shape::Run], vertical: bool) {
    for run in runs {
        assert_eq!(
            run.orientation == Orientation::Horizontal,
            !vertical,
            "a {} run in a {}",
            if run.orientation == Orientation::Horizontal {
                "horizontal"
            } else {
                "column's"
            },
            if vertical { "column" } else { "line" }
        );
        assert_eq!(
            run.direction() == Direction::TopToBottom,
            run.orientation == Orientation::Upright,
            "only an upright run is set top to bottom"
        );
    }
    if text.is_empty() {
        assert!(runs.is_empty(), "empty text produced runs");
        return;
    }
    assert!(!runs.is_empty(), "text produced no runs at all");
    let mut expected = 0usize;
    for run in runs {
        assert_eq!(
            run.text.start, expected,
            "itemization left a gap or overlapped: {:?}",
            run.text
        );
        assert!(run.text.start < run.text.end, "an empty run");
        assert!(
            text.is_char_boundary(run.text.start) && text.is_char_boundary(run.text.end),
            "a run boundary inside a code point: {:?}",
            run.text
        );
        expected = run.text.end;
    }
    assert_eq!(expected, text.len(), "itemization did not reach the end");
}

/// The properties a caller of `Shaper` is entitled to rely on.
fn check_glyphs(run: &tinker_pdf_shape::shape::Run, glyphs: &[ShapedGlyph], limits: Limits) {
    // **`max_glyphs` bounds what `GSUB` may add, not what the run arrives
    // with**, and the difference is what the first CI fuzz run since
    // 24 August reported as a crash here.
    //
    // `Shaper::shape` maps one glyph per character before any lookup runs,
    // and `Limits::for_glyphs` — the crate's own factory, used whenever a
    // caller does not supply limits — returns `max(count * 32, 65 536)`,
    // which sits above the run's own length by construction. `may_grow` is
    // the only place the ceiling is spent, and it is named for what it does.
    // So a run longer than an explicitly-set ceiling starts above it and
    // every substitution is then refused; the glyphs are the text, not a
    // budget overrun.
    //
    // This read `glyphs.len() <= limits.max_glyphs.max(1)`, which is a claim
    // the API never made: against the `max_glyphs: 8` this target sets from
    // one knob bit, every run of more than eight characters failed it. The
    // growth is still worth asserting, and the bound that holds is the run's
    // byte length — `characters` decomposes a code point into its canonical
    // parts, and every character that has one is at least as many UTF-8 bytes
    // as it has parts, so the initial buffer is never longer than the run is
    // wide in bytes.
    let started = run.text.len();
    let ceiling = limits.max_glyphs.max(started);
    assert!(
        glyphs.len() <= ceiling,
        "a run of {started} bytes shaped to {} glyphs, past a ceiling of {ceiling}",
        glyphs.len()
    );
    let mut previous = None::<u32>;
    for glyph in glyphs {
        if let Some(previous) = previous {
            assert!(
                glyph.cluster >= previous,
                "clusters went backwards; nothing in this crate reorders a run"
            );
        }
        previous = Some(glyph.cluster);
        let at = usize::try_from(glyph.cluster).expect("a cluster is a byte offset");
        assert!(
            run.text.contains(&at),
            "a cluster outside the run it came from: {at} not in {:?}",
            run.text
        );
    }
}

/// One shaped run's level, glyphs and warnings.
type Shaped = (u8, Vec<ShapedGlyph>, Vec<Warning>);

/// What a column's shaped run promises beyond a line's: it stands as its run
/// did, an upright one is set top to bottom, and an upright one's pen moves
/// only down — no glyph of it advances across the column.
fn check_column(run: &tinker_pdf_shape::shape::Run, shaped: &ShapedRun) {
    assert_eq!(
        shaped.orientation(),
        run.orientation,
        "a run changed how it stands"
    );
    assert_eq!(shaped.direction(), run.direction());
    if run.orientation == Orientation::Upright {
        assert!(
            shaped.glyphs().iter().all(|glyph| glyph.x_advance == 0),
            "an upright glyph advanced across its column"
        );
    }
}

/// The axes a face with no `fvar` is given coordinates on, so that it is
/// read as a static instance and its layout tables' variation data is read.
const STATIC_AXES: usize = 3;

/// The two instances every paragraph is shaped at beside the face as it
/// stands: every axis of the face's `fvar` at its minimum, and every one at
/// its maximum, in 2.14; [`STATIC_AXES`] of them where it has none.
fn extremes(face: &Sfnt<'_>) -> [Vec<i16>; 2] {
    let axes = DesignSpace::read(face).map_or(0, |space| space.axis_count());
    let axes = if axes == 0 { STATIC_AXES } else { axes };
    [vec![-0x4000; axes], vec![0x4000; axes]]
}

/// Shapes one paragraph, as a line or as a column, through `plans` where it
/// is given and at `coordinates` where they are, and returns everything that
/// came out, so the whole of it can be compared against a second run.
fn shape_all(
    face: &Sfnt<'_>,
    text: &str,
    direction: BaseDirection,
    vertical: bool,
    limits: Limits,
    plans: Option<&Plans>,
    coordinates: Option<&[i16]>,
) -> Vec<Shaped> {
    let shaper = Shaper::new(face).with_limits(limits);
    let shaper = match plans {
        Some(plans) => shaper.with_plans(plans),
        None => shaper,
    };
    let shaper = match coordinates {
        Some(coordinates) => shaper.with_coordinates(coordinates),
        None => shaper,
    };
    let paragraph = Paragraph::new(text, direction);
    check_paragraph(text, &paragraph);

    let runs = if vertical {
        itemize_vertical(text, &paragraph)
    } else {
        itemize(text, &paragraph)
    };
    check_runs(text, &runs, vertical);

    let mut out = Vec::new();
    for run in &runs {
        let shaped = shaper.shape(text, run);
        check_glyphs(run, shaped.glyphs(), limits);
        check_column(run, &shaped);
        assert_eq!(
            shaped.text(),
            run.text,
            "a shaped run reported a different range than it was asked for"
        );
        out.push((
            run.level.number(),
            shaped.glyphs().to_vec(),
            shaped.warnings().to_vec(),
        ));
        // Justified both ways by a quarter of its advance and a unit more,
        // and extended by as much within the first half of its text.
        let quarter = shaped.advance().saturating_abs() / 4 + 1;
        let slice = text.get(run.text.clone()).unwrap_or("");
        let half = slice
            .char_indices()
            .nth(slice.chars().count() / 2)
            .map_or(slice.len(), |(at, _)| at);
        let within = run.text.start..run.text.start + half;
        for (width, within) in [(quarter, None), (-quarter, None), (quarter, Some(within))] {
            let justified = match within {
                Some(within) => shaper.justify_within(text, run, &shaped, width, within),
                None => shaper.justify(text, run, &shaped, width),
            };
            let taken = justified.taken();
            assert!(
                taken == 0 || (taken.signum() == width.signum() && taken.abs() <= width.abs()),
                "a justify call asked for {width} took {taken}"
            );
            check_glyphs(run, justified.run().glyphs(), limits);
            check_column(run, justified.run());
            assert_eq!(justified.run().text(), run.text);
            out.push((
                run.level.number(),
                justified.run().glyphs().to_vec(),
                justified.run().warnings().to_vec(),
            ));
        }
    }
    out
}

fuzz_target!(|data: &[u8]| {
    let (control, rest) = data.split_at(data.len().min(2));
    let knobs = control.first().copied().unwrap_or(0);
    let length = usize::from(control.get(1).copied().unwrap_or(0));

    let (text, face) = rest.split_at(length.min(rest.len()));
    let text = String::from_utf8_lossy(text);

    // Small ceilings, for the reason `shape.rs` records at length: a target
    // whose budgets are all at their shipped defaults never explores a
    // refusal, because nothing a mutator builds crosses a 500 000-operation
    // budget inside one iteration.
    let limits = Limits {
        max_nesting_depth: u32::from(knobs & 3),
        max_extension_depth: u32::from((knobs >> 2) & 3),
        max_context_length: match (knobs >> 4) & 3 {
            0 => 1,
            1 => 4,
            2 => 64,
            _ => 4_096,
        },
        max_operations: match (knobs >> 6) & 1 {
            0 => 64,
            _ => 500_000,
        },
        max_glyphs: match (knobs >> 7) & 1 {
            0 => 8,
            _ => 65_536,
        },
        max_index_bytes: Limits::DEFAULT.max_index_bytes,
        max_table_bytes: Limits::DEFAULT.max_table_bytes,
        max_attribute_runs: Limits::DEFAULT.max_attribute_runs,
        max_passes: Limits::DEFAULT.max_passes,
        max_rule_candidates: Limits::DEFAULT.max_rule_candidates,
        max_transitions: Limits::DEFAULT.max_transitions,
        max_subtables: Limits::DEFAULT.max_subtables,
        max_feature_entries: Limits::DEFAULT.max_feature_entries,
        max_collision_work: Limits::DEFAULT.max_collision_work,
        max_attachment_depth: Limits::DEFAULT.max_attachment_depth,
        max_stack_depth: Limits::DEFAULT.max_stack_depth,
        max_instructions: Limits::DEFAULT.max_instructions,
        max_variation_reads: match (knobs >> 6) & 1 {
            0 => 64,
            _ => Limits::DEFAULT.max_variation_reads,
        },
        max_jstf_priorities: match (knobs >> 7) & 1 {
            0 => 2,
            _ => Limits::DEFAULT.max_jstf_priorities,
        },
    };
    // The same ceilings with an index ceiling too small to keep anything, so
    // every stage falls back to resolving per run.
    let starved = Limits {
        max_index_bytes: 96,
        ..limits
    };

    // Bidi and itemization do not need a face at all, and most inputs will
    // not carry a readable one, so they are driven whether or not one parses.
    for direction in DIRECTIONS {
        let paragraph = Paragraph::new(&text, direction);
        check_paragraph(&text, &paragraph);
        check_runs(&text, &itemize(&text, &paragraph), false);
        // A column cuts the same paragraph a third way, by orientation, and
        // the cuts must tile it as a line's do.
        check_runs(&text, &itemize_vertical(&text, &paragraph), true);
        let again = Paragraph::new(&text, direction);
        assert!(
            paragraph.levels() == again.levels(),
            "level resolution is not deterministic"
        );
    }

    let Some(sfnt) = Sfnt::parse(face) else {
        return;
    };
    let kept = Plans::new();
    let small = Plans::new();
    let extremes = extremes(&sfnt);
    // Each paragraph twice over: along a line, and as a column, whose
    // upright runs read `vhea`, `vmtx`, `VORG` and the glyph bounds a
    // mutator writes, and whose sideways runs keep the line's plan.
    for vertical in [false, true] {
        for direction in DIRECTIONS {
            let shape = |limits, plans, coordinates| {
                shape_all(
                    &sfnt,
                    &text,
                    direction,
                    vertical,
                    limits,
                    plans,
                    coordinates,
                )
            };
            let once = shape(limits, None, None);
            let twice = shape(limits, None, None);
            assert!(once == twice, "shaping is not deterministic");
            // Building the plans and indexes, and then reading them back.
            let built = shape(limits, Some(&kept), None);
            let read = shape(limits, Some(&kept), None);
            assert!(once == built, "a Plans being built changed the shaping");
            assert!(once == read, "a kept Plans changed the shaping");
            let starving = shape(starved, Some(&small), None);
            let plain = shape(starved, None, None);
            assert!(
                plain == starving,
                "a Plans past its ceiling changed the shaping"
            );
            // At the face's extremes, through the plans the default built.
            for coordinates in &extremes {
                let at = Some(coordinates.as_slice());
                let once = shape(limits, None, at);
                let twice = shape(limits, None, at);
                assert!(once == twice, "shaping at an instance is not deterministic");
                let read = shape(limits, Some(&kept), at);
                assert!(
                    once == read,
                    "a kept Plans changed the shaping at an instance"
                );
            }
        }
    }
});
