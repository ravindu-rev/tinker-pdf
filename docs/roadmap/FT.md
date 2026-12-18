# Capability tier — fonts and text

[The roadmap](../ROADMAP.md) says how a step is worked and what comes next.

Parity here means every font technology drawn — hinting, variations,
colour — a fallback for every script, every shaping model in use, and text
extraction, search and layout analysis with every option the rows below
list, each held to first-party evidence.

## FT-01 — A CJK fallback face

**A CJK fallback face**

**Exit criterion.** an OFL face behind `bundled-fonts` (and a CJK profile) — `deny.toml` already admits OFL-1.1 — kept out of the wasm default so the size gate holds (H-04); corpus "rendered with something reported" falls on the CJK files

**Doc:** [design/fallback-faces.md](../design/fallback-faces.md) · **Depends on:** H-04, H-116 (face and footprint)

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-01.7 | measure | Run the three bars locally (`cargo xtask corpus-run`, without faces, with `--fonts synthetic` and with the bundled faces' child) once FT-01.3, FT-01.5 and FT-01.6 have landed, read each run to the end, and record each run's `cjk` files and how many rendered with something reported in `corpus/ratchet.json`, `corpus/ratchet-fonts.json` and `corpus/ratchet-bundled.json` and in `fallback-faces.md`: the figure the row's exit must fall from. *Note:* `fallback-faces.md` is FT-01.1's doc. Taken after FT-01.3, which turns CJK pages a face drew as wrong glyphs into reported ones. A no-faces `cjk` file that reports nothing either never shows its font or is drawn blank in silence; the count bounds how many. | `corpus/ratchet.json`, `corpus/ratchet-fonts.json`, `corpus/ratchet-bundled.json`, `docs/design/fallback-faces.md` (new) | The three local runs are green to the end, recorded here; the committed figures are those their reports state; the next local `corpus-run --check` holds them. | FT-01.3, FT-01.5, FT-01.6, MS-11 |
| FT-01.12 | measure | Run the three bars locally with FT-01.9 landed and read each run to the end: the bundled run's `cjk` files rendered with something reported fall below FT-01.7's committed figure, and that run's figure is recorded in `corpus/ratchet-bundled.json` and `features/fonts.md`'s measured table. *Note:* A count that rises anywhere else in the three runs is a finding fixed before the row closes, never a lowered bar (H-78). | `corpus/ratchet-bundled.json`, `docs/features/fonts.md` | The three local runs are green to the end, recorded here, and the bundled report states fewer `cjk` files rendered with something reported than FT-01.7 recorded; the committed bar is that run's, and the next `corpus-run --check` holds it. | FT-01.7, FT-01.9, MS-11 |

## FT-02 — Fallback faces for every script, emoji, mathematics, music and symbols

**Fallback faces for every script, emoji, mathematics, music and symbols**, behind features, with lookup by script and language

**Exit criterion.** the UCD's `Script` property drives the lookup; a page per script draws no `.notdef` and reports nothing; each face's licence passes `cargo deny`

**Doc:** [design/fallback-faces.md](../design/fallback-faces.md) · **Depends on:** FT-01, H-116

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-02.4 | build | Vendor the faces H-116 admits at the footprint H-04 sets, each upstream its own tree under `crates/tinker-pdf-font/data/` (or FT-01's data crate) with its licence file and `THIRDPARTY.md` row and section, behind the features FT-02.1 names, declared in `tinker-pdf-font` and forwarded by the facade, each made ready once per process. *Note:* `cargo deny` reads the crate graph only; a face's licence is held by `cargo xtask vendor`. The bytes each feature adds are recorded for H-04. | `crates/tinker-pdf-font/data/fallback` (new), `crates/tinker-pdf-font/src/bundled.rs`, `crates/tinker-pdf-font/src/lib.rs`, `crates/tinker-pdf-font/Cargo.toml`, `crates/tinker-pdf/Cargo.toml`, `THIRDPARTY.md` | `bundled.rs` (new, per feature) `every_fallback_face_is_compiled_in_once_and_reads`: each face parses, none repeats another, and each hashes to the SHA-256 its `THIRDPARTY.md` section records; `cargo xtask vendor` admits every tree against `deny.toml`'s allowlist, `cargo deny check licenses bans sources` stays green, and `release.rs`'s package tests pass; `bundled.rs` `each_fallback_face_is_made_ready_once` (new), a `cfg(test)` count over many requests. | FT-02.2, H-116, H-04 |
| FT-02.5 | build | The producing path asks the lookup: in `epub/paint.rs` a character no book face and no Liberation stand-in covers is shaped and drawn in the face the lookup gives for it and its element's language, embedded as a composite font as the stand-in is, instead of an overflow font's `.notdef`, and measured in that same face because layout's `metrics::FontRequest` carries the language; `Fonts::uncovered` counts only what no face covers. *Note:* The element's language is the one FT-15 carries into layout's computed style, read rather than carried twice. A book that read correctly and stops, or a pinned count that falls, goes to the owner (H-78); a moved fingerprint is checked against the lookup's design and recorded again in this step where the face the lookup gives accounts for it, a bug where it does not (ruling 24). | `crates/tinker-pdf/src/epub/paint.rs`, `crates/tinker-pdf/src/shaping.rs`, `crates/tinker-pdf-layout/src/metrics.rs`, `crates/tinker-pdf/tests/fallback_faces.rs` (new), `crates/tinker-pdf/tests/epub_fallback.rs`, `docs/features/epub.md`, `docs/features/fonts.md` | `fallback_faces.rs` (new) `a_page_per_script_draws_no_notdef_and_reports_nothing`: for every script FT-02.1 lists as covered, a generated Markdown page opened with `Document::open_markdown` writes no glyph 0 in any font it embeds, counts no uncovered character and renders with no warning; `han_is_drawn_in_the_face_its_language_selects`; both pass with the features on. | FT-02.3, FT-02.4, FT-15.7 |
| FT-02.6 | build | The reading path asks the lookup: for an unembedded font, a glyph no font-level substitute covers is drawn from the face the lookup gives for its character, in the scripts FT-02.1 admits unshaped; a character of a script it does not admit is reported by name rather than drawn unjoined or out of order. *Note:* Edits the substitute addressing FT-01 changed in `resources.rs`, after it. A refused script's warning, if FT-02.1 adds one, is a `RenderWarning` variant listed in `features/fonts.md`'s refusal table. | `crates/tinker-pdf/src/resources.rs`, `crates/tinker-pdf-render/src/lib.rs`, `crates/tinker-pdf/tests/substitute_fonts.rs`, `docs/features/fonts.md` | `substitute_fonts.rs` (new, with the features) `a_glyph_the_substitute_lacks_is_drawn_from_its_scripts_face`: an unembedded simple font whose `/Differences` names Ethiopic, Cherokee and a mathematical operator draws each from its face and reports nothing; `a_script_the_reading_path_refuses_is_reported_by_name`; an embedded font's missing glyph still draws `.notdef` and reports. | FT-02.3, FT-02.4 |
| FT-02.7 | test | The fallback faces' determinism fingerprints: `determinism.rs` gains a page set in several fallback faces through the producing path and one drawn through the reading path, built with FT-02.1's features, and run with those features locally, natively and under `--target wasm32-wasip1`. *Note:* K-07's rule: the subsystem's fingerprint lands with it. A change that later moves the fingerprint is checked against the specification and its design and records it again when correct, or is fixed as a bug (ruling 24); two targets that disagree are a determinism bug, never a pin to record. | `crates/tinker-pdf/tests/determinism.rs` | `determinism.rs`'s `rendering_is_stable_across_targets` holds the new fingerprints with those features on Linux and Windows and under `--target wasm32-wasip1`, in local runs recorded here, and each page asserts it drew from at least two fallback faces, so the hash is about them. | FT-02.5, FT-02.6, MS-11 |
| FT-02.8 | ci | Each fallback feature is a footprint profile in MS-06's check: `bindings/js` forwards them, a local run builds each profile's wasm as `release.yml` does and `cargo xtask footprint` holds its gzipped size at the committed figure, and the default profile is unmoved. *Note:* Each profile's budget is H-04's; the step records measured figures and invents no target. | `bindings/js/Cargo.toml` | A local MS-06 footprint check is green with a row per FT-02.1 feature at its committed figure and the default profile's figure unchanged, recorded here. | FT-02.4, MS-06, MS-11, H-04 |
| FT-02.9 | measure | The lookup's speed row: an operation in MS-04's layout group that converts and paginates a generated document holding every covered script's sample through the fallback faces, built with FT-02.1's features, with its baseline entry. *Note:* MS-04 splits `benches/` by group; the operation goes in its layout group's file. No target is invented here (H-77). | `crates/tinker-pdf/benches/layout.rs`, `crates/tinker-pdf/benches/baseline.json` | `xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree` holds the bench files and `baseline.json` to one list with the new operation, and `cargo bench -p tinker-pdf` with the features reports its time. | FT-02.5, MS-04 |

## FT-03 — Symbol and ZapfDingbats

**Symbol and ZapfDingbats** when nothing embeds them

**Exit criterion.** a face with both repertoires under an admitted licence draws every code of both built-in encodings; if H-94 rules that no face is admissible, first-party outlines for the 189 Symbol and 188 Dingbats glyphs the two tables encode become a row of their own, with its design doc (`design/symbol-faces.md`)

**Doc:** [design/symbol-faces.md](../design/symbol-faces.md) · **Depends on:** H-94

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-03.5 | build | Only if H-94 admits a face: vendor it with its licence file and `THIRDPARTY.md` row and section, and `BundledFonts` answers Symbol and ZapfDingbats with it while `family_for` keeps declining every other symbolic name; `features/fonts.md`'s refusal row for the two goes, and its bundled-faces section and `THIRDPARTY.md`'s 'What is deliberately not here' say what changed. *Note:* Runs only if H-94 admits a face; FT-03.6 runs otherwise. The face rides in `bundled-fonts`: the bytes it adds are recorded for H-04, and a figure MS-06's ratchet must raise past its tolerance is H-78's to approve before landing, never this step's. FT-01.9 also changes `family_for`; whichever lands second keeps the other's answers. | `crates/tinker-pdf-font/data/symbol` (new), `crates/tinker-pdf-font/src/bundled.rs`, `crates/tinker-pdf/src/fonts.rs`, `crates/tinker-pdf-font/Cargo.toml`, `THIRDPARTY.md`, `crates/tinker-pdf/tests/substitute_fonts.rs`, `docs/features/fonts.md` | `substitute_fonts.rs` (new, `bundled-fonts`) `a_bundled_build_draws_every_code_of_both_built_in_encodings`: every code of both encodings draws the glyph the face's own tables give its name, read in the test, with no `UnreadableFont`; `bundled.rs`'s `the_two_symbolic_standard_faces_are_declined_by_name` becomes the test that they are answered and Wingdings still declined; `cargo xtask vendor` passes. | FT-03.3, FT-03.4, H-94 |
| FT-03.6 | doc | Only if H-94 rules no face admissible: add the row the exit names to the fonts tier, `docs/roadmap/FT.md`, first-party outlines for the 189 Symbol and 188 Dingbats glyphs, with its design doc `design/symbol-faces.md`, carrying FT-03.3's census as its evidence, and have the refusal row in `features/fonts.md` point at it. *Note:* Runs only if FT-03.5 does not. `symbol-faces.md` is FT-03.1's doc. | `docs/roadmap/FT.md`, `docs/ROADMAP.md`, `docs/features/fonts.md`, `docs/design/symbol-faces.md` (new) | The new row stands in the fonts tier with its item, exit criterion, doc and steps; `features/fonts.md`'s refusal row names it; `symbol-faces.md` records that the row starts from the census and FT-03.4's route. | FT-03.3, H-94 |

## FT-04a — Stem darkening

**Stem darkening** at small pixel sizes

**Exit criterion.** stem width at 8–16 px measured in the test against the darkening amount the row's design states, on four targets

**Doc:** [design/hinting.md](../design/hinting.md#stem-darkening), *Stem darkening* · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-04a.5 | measure | Stem darkening's speed row: an operation in MS-04's render group that renders the text page with an embedded face at 150 dpi with `stem_darkening` on, beside the same page with it off, with its baseline entry. *Note:* No target is invented here (H-77). | `crates/tinker-pdf/benches/render.rs`, `crates/tinker-pdf/benches/baseline.json` | `xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree` holds the bench files and `baseline.json` to one list with the new operation, and `cargo bench -p tinker-pdf` reports its time. | FT-04a.3, MS-04 |

## FT-04b — The TrueType bytecode interpreter

**The TrueType bytecode interpreter** (`fpgm`, `prep`, `cvt `, glyph programs) for hinted rendering at small sizes and monochrome output, behind an option

**Exit criterion.** every instruction held to its specified effect computed in the test (the instruction set's own semantics, transcribed); hinted outlines of the committed faces deterministic on four targets; the small-text judgement is H-65

**Doc:** [design/hinting.md](../design/hinting.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-04b.15 | measure | Hinting's speed rows: in MS-04's fonts group, every glyph of a committed Liberation face hinted at 12 px; in its render group, the text page with an embedded TrueType face at 72 dpi with `hinting` on; with their baseline entries. *Note:* MS-04 splits `benches/` by group. No target is invented here (H-77). | `crates/tinker-pdf/benches/fonts.rs`, `crates/tinker-pdf/benches/render.rs`, `crates/tinker-pdf/benches/baseline.json` | `xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree` holds the bench files and `baseline.json` to one list with the two operations, and `cargo bench -p tinker-pdf` reports their times. | FT-04b.11, MS-04 |

## FT-04c — CFF and Type 1 hint application

**CFF and Type 1 hint application** (stems, hint masks, counter control, blue zones)

**Exit criterion.** blue-zone and stem snapping held to the Type 1 and Type 2 charstring specifications' stated behaviour, computed in the test

**Doc:** [design/hinting.md](../design/hinting.md) · **Depends on:** FT-04b

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-04c.9a | measure | The capability's speed row: hint every outline of each committed CFF and Type 1 program at 12 ppem, added to MS-04's fonts group beside its unhinted twin. *Note:* Named exactly as MS-04's set names its operations. A figure, not a target: none is invented here. | `crates/tinker-pdf/benches/fonts.rs`, `crates/tinker-pdf/benches/baseline.json`, `docs/verification.md` | `xtask/src/bench.rs` `the_committed_baseline_agrees_with_the_tree` holds the bench file and `baseline.json` to one list with the operation in it, and its first figure, from a local `cargo bench` run, is recorded in `docs/verification.md`. | FT-04c.7, MS-04 |
| FT-04c.9b | measure | The wall-clock figure FT-04c.9a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where FT-04c.9a's exit names one, and committed as ruling 16 says. *Note:* Split from FT-04c.9 by the owner's timing choice; FT-04c.9a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure FT-04c.9a's exit names is committed and `cargo xtask baseline` holds it. | FT-04c.9a, MS-04.10 |

## FT-04d — An autohinter

**An autohinter** for unhinted faces

**Exit criterion.** measurable properties only — stems on the pixel grid, x-height on a pixel boundary — asserted in the test; the visual judgement is H-65

**Doc:** [design/hinting.md](../design/hinting.md) · **Depends on:** FT-04b

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-04d.8a | measure | The capability's speed row: autohint every outline of each committed TrueType face at 12 ppem, added to MS-04's fonts group beside its unhinted twin. *Note:* Named exactly as MS-04's set names its operations; the face analysis is inside the timed work. A figure, not a target: none is invented here. | `crates/tinker-pdf/benches/fonts.rs`, `crates/tinker-pdf/benches/baseline.json`, `docs/verification.md` | `xtask/src/bench.rs` `the_committed_baseline_agrees_with_the_tree` holds the bench file and `baseline.json` to one list with the operation in it, and its first figure, from a local `cargo bench` run, is recorded in `docs/verification.md`. | FT-04d.6, MS-04 |
| FT-04d.8b | measure | The wall-clock figure FT-04d.8a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where FT-04d.8a's exit names one, and committed as ruling 16 says. *Note:* Split from FT-04d.8 by the owner's timing choice; FT-04d.8a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure FT-04d.8a's exit names is committed and `cargo xtask baseline` holds it. | FT-04d.8a, MS-04.10 |

## FT-05 — Variable fonts

**Variable fonts**: `fvar`, `gvar`, `avar`, `HVAR`, `VVAR`, `MVAR`, `cvar`, CFF2; instances drawn, and instanced to a static face when embedding on write

**Exit criterion.** instance outlines at named and arbitrary coordinates equal deltas applied in the test from the tables' arithmetic; CFF2 blends likewise; an instanced embedding re-reads to the same outlines

**Doc:** [design/variable-fonts.md](../design/variable-fonts.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-05.17b | measure | The wall-clock figure FT-05.17a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where FT-05.17a's exit names one, and committed as ruling 16 says. *Note:* Split from FT-05.17 by the owner's timing choice; FT-05.17a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure FT-05.17a's exit names is committed and `cargo xtask baseline` holds it. | FT-05.17a, MS-04.10 |

## FT-06 — Colour fonts

**Colour fonts**: COLR v0 and v1 with CPAL, `sbix`, CBDT/CBLC, SVG-in-OpenType — drawn, and written into a PDF as Type 3 glyphs or forms

**Exit criterion.** each table held to fixtures whose paint graph is evaluated in the test (COLR v1 gradients and composites by the specification's formulas); emoji in an EPUB and a Markdown page drawn

**Doc:** [design/colour-fonts.md](../design/colour-fonts.md) · **Depends on:** FT-02

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-06.17b | measure | The wall-clock figure FT-06.17a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where FT-06.17a's exit names one, and committed as ruling 16 says. *Note:* Split from FT-06.17 by the owner's timing choice; FT-06.17a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure FT-06.17a's exit names is committed and `cargo xtask baseline` holds it. | FT-06.17a, MS-04.10 |
| FT-06.18 | build | Each paint FT-06.1 lists as inexpressible is written the way H-141 rules (an image of the glyph at the ruled resolution, or the nearest construct with its typed warning kept) in place of FT-06.12's source-over refusal, and each composite in the colour space H-141 (d) rules, and the ruling is recorded in `docs/rulings.md` with FT-06.17's figures. *Note:* If FT-06.1 lists no such paint, part (c) of the H row and this step fall away and FT-06.14 closes the composites. AGENTS.md: the owner's decision is recorded with the measured figures. | `crates/tinker-pdf/src/colour_glyphs.rs` (new), `crates/tinker-pdf/tests/colour_fonts.rs` (new), `docs/rulings.md`, `docs/features/fonts.md` | `colour_fonts.rs` `colr_v1_composites_match_their_formulas`'s remaining rows pass as ruled: by the formula at the image's resolution, or within the bound recorded with the ruling and with the warning. | FT-06.14, FT-06.17a, H-141 |
| FT-06.19 | build | Books and Markdown pages draw their colour faces in colour as H-141 rules: `epub/paint.rs` registers a face carrying colour glyphs through FT-06.11's writer and writes its runs (and `epub/svg.rs` its SVG text) through the colour run writer, measured as today and at the ruled strike, so FT-02's emoji face reaches a Markdown page the same way. *Note:* One path owns a run: measurement and drawing take the same face from `choose`. The book case runs in the default and `bundled-fonts` builds, the Markdown case under the feature FT-02 puts its emoji face behind. The ruling and its figures are recorded in `docs/rulings.md`. | `crates/tinker-pdf/src/epub/paint.rs`, `crates/tinker-pdf/src/epub/svg.rs`, `crates/tinker-pdf/src/colour_glyphs.rs` (new), `crates/tinker-pdf/tests/epub_fonts.rs`, `crates/tinker-pdf/tests/markdown.rs`, `crates/tinker-pdf/tests/epub_support/typeface.rs`, `docs/features/epub.md`, `docs/features/fonts.md`, `docs/rulings.md` | `epub_fonts.rs` `a_books_colour_face_draws_its_emoji_in_colour` (new): a book whose `@font-face` is a COLR v1 face draws an emoji and a flag at sample points as the graph evaluated in the test and extracts their characters; `markdown.rs` `emoji_in_a_markdown_page_draw_in_colour` (new), the same through FT-02's emoji face; a book with no colour face writes the bytes it wrote before. | FT-06.16, FT-06.17a, FT-02.7, FT-02.8, H-141 |

## FT-07a — Variation-aware shaping

**Variation-aware shaping** (feature variations, `GSUB`/`GPOS` with variation indices)

**Exit criterion.** fixtures whose expected output a person wrote (H-64), or a conformance suite's, per feature; ruling 13 forbids another shaper's recording

**Doc:** [design/shaping.md](../design/shaping.md) · **Depends on:** FT-05, H-64

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-07a.7a | measure | The capability's speed row: shaping a paragraph of a synthetic variable face at an arbitrary instance joins MS-04's fonts group beside the group's unvaried paragraphs. *Note:* Sized into MS-04's 20 to 300 ms window by repetition; the face is generated in the bench, as MS-04 requires of every fixture. | `crates/tinker-pdf/benches`, `crates/tinker-pdf/benches/baseline.json` | `xtask/src/bench.rs` `the_committed_baseline_agrees_with_the_tree` holds the bench file and `baseline.json` to one list with `shape a paragraph at a variable instance` in it, with its measured figure. | FT-07a.4, MS-04 |
| FT-07a.7b | measure | The wall-clock figure FT-07a.7a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where FT-07a.7a's exit names one, and committed as ruling 16 says. *Note:* Split from FT-07a.7 by the owner's timing choice; FT-07a.7a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure FT-07a.7a's exit names is committed and `cargo xtask baseline` holds it. | FT-07a.7a, MS-04.10 |
| FT-07a.8 | test | Wire in H-64's person-written expectations per feature (a `FeatureVariations` substitution in `GSUB` and in `GPOS`, varied single and pair adjustments, varied anchors), each a face and its expected glyphs and positions at named instances, vendored with its licence. *Note:* Ruling 13: an expectation a person wrote, never another shaper's recording. `crates/tinker-pdf-shape/data/**` is already `-text linguist-vendored`; a face under a licence the allowlist does not admit waits for H-116. | `crates/tinker-pdf-shape/tests/variations.rs` (new), `crates/tinker-pdf-shape/data/variations` (new), `THIRDPARTY.md`, `docs/features/fonts.md`, `docs/design/shaping.md` | `variations.rs` `person_written_expectations_hold` passes every fixture, asserting the count per feature so that a shrinking set cannot read as a passing one; `docs/features/fonts.md` names each feature's fixtures and who wrote their expectations. | FT-07a.5, H-64 |

## FT-07b — Vertical shaping

**Vertical shaping** (`vert`, `vrt2`, `vkrn`, `vhal`, vertical positioning)

**Exit criterion.** as FT-07a, for vertical CJK and Mongolian

**Doc:** [design/shaping.md](../design/shaping.md) · **Depends on:** H-64

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-07b.7 | build | A vertical run of a variable face at an instance: its advances and origins at the coordinates FT-07a threads through the shaper, from FT-05's `VVAR` reading, in place of the default instance's `vmtx`. *Note:* Neither FT-05 nor FT-07a names a vertical run, and both must exist first, so it is carried here. | `crates/tinker-pdf-shape/src/shape.rs`, `crates/tinker-pdf-shape/tests/vertical.rs` (new), `docs/features/fonts.md` | `vertical.rs` `a_variable_column_takes_its_instances_advances` (new): a synthetic variable face's vertical run at two instances has the advances and origins the test computes from its `VVAR`; at the default instance it shapes exactly as FT-07b.4 and FT-07b.5 left it. | FT-07b.5, FT-05.9, FT-05.15, FT-05.16, FT-07a.6, FT-07a.8 |
| FT-07b.9b | measure | The wall-clock figure FT-07b.9a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where FT-07b.9a's exit names one, and committed as ruling 16 says. *Note:* Split from FT-07b.9 by the owner's timing choice; FT-07b.9a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure FT-07b.9a's exit names is committed and `cargo xtask baseline` holds it. | FT-07b.9a, MS-04.10 |
| FT-07b.10 | test | Wire in H-64's person-written expectations for vertical CJK and Mongolian per feature (`vert`, `vrt2`, `vkrn`, `vhal`, vertical positioning, and a Mongolian run set sideways in a column), each a face and its expected glyphs and positions, vendored with its licence. *Note:* Ruling 13: an expectation a person wrote, never another shaper's recording. `crates/tinker-pdf-shape/data/**` is already `-text linguist-vendored`; a face under a licence the allowlist does not admit waits for H-116. | `crates/tinker-pdf-shape/tests/vertical.rs` (new), `crates/tinker-pdf-shape/data/vertical` (new), `THIRDPARTY.md`, `docs/features/fonts.md`, `docs/design/shaping.md` | `vertical.rs` `person_written_vertical_expectations_hold` passes every fixture, asserting the count per feature and per script so that a shrinking set cannot read as a passing one; `docs/features/fonts.md` names what the fixtures verify and keeps the rest of Mongolian on its shaped-and-unverified list. | FT-07b.6, H-64 |

## FT-07c — AAT shaping

**AAT shaping** (`morx`, `kerx`, `trak`, `feat`)

**Exit criterion.** each state machine held to the specification's worked examples transcribed into tests

**Doc:** [design/shaping.md](../design/shaping.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-07c.16 | build | Every consumer that shapes passes its size, so `trak` reaches the page, and an AAT face is drawn wherever an OpenType one is: the EPUB measure and paint paths (`shape_with`, `shape_in_context`, `shaped_glyphs`), `shaping::write_run` and `fill.rs`'s field values. *Note:* `epub_support/typeface.rs`'s `Face` gains an AAT option beside its `GSUB` and `GPOS` ones. Call sites: `paint.rs:809`, `:854`, `:4815`; `shaping.rs:198`; `fill.rs:424-426`. No committed face carries an AAT table, so no committed page or fingerprint moves. | `crates/tinker-pdf/src/epub/paint.rs`, `crates/tinker-pdf/src/shaping.rs`, `crates/tinker-pdf-cos/src/fill.rs`, `crates/tinker-pdf/tests/epub_support/typeface.rs`, `crates/tinker-pdf/tests/epub_shaped.rs`, `crates/tinker-pdf/tests/shaped_creation.rs`, `crates/tinker-pdf/tests/shaped_forms.rs`, `docs/features/epub.md`, `docs/features/forms.md` | `epub_shaped.rs` `an_aat_face_is_shaped_tracked_and_measured_as_drawn` (a book whose face carries `morx`, `kerx` and `trak` and no `GSUB` draws the ligature, the kerned pair and the tracked advances it measured), `shaped_creation.rs` `a_built_aat_run_is_tracked_at_its_size_and_extracts_as_typed` and `shaped_forms.rs` `an_aat_field_value_is_tracked_at_its_size`, all new, in the default and `bundled-fonts` builds. | FT-07c.14, FT-07c.15, FT-07a.5 |
| FT-07c.19 | measure | AAT shaping's speed row in MS-04's fonts group, beside its Latin, Arabic and Devanagari paragraphs: a paragraph shaped through an AAT face whose chain runs every subtable type, with `kerx` and `trak`, sized into MS-04's 20 to 300 ms window, with its baseline entry. *Note:* MS-04 splits `benches/` by group; the operation goes in the fonts group's file. P-26 gives no target for an AAT face and none is invented: the figure is recorded as measured. | `crates/tinker-pdf/benches/fonts.rs`, `crates/tinker-pdf/benches/baseline.json` | `cargo xtask baseline` holds the operation in the fonts group with the bench file and `baseline.json` agreeing (`xtask/src/bench.rs` `the_committed_baseline_agrees_with_the_tree`), and `cargo bench -p tinker-pdf` reports its time. | FT-07c.16, MS-04 |
| FT-07c.20 | test | Close the exit: every state machine FT-07c.1 names (`morx` types 0, 1, 2 and 5; `kerx` formats 1 and 4) held to the worked examples it lists, counted per machine in one place, and any machine the manual gives none held to the expected output H-142 delivers. *Note:* Where FT-07c.1 finds a worked example for every machine, H-142 has nothing to deliver and this step is the count alone. | `crates/tinker-pdf-shape/tests/aat.rs` (new), `docs/features/fonts.md` | `tests/aat.rs` `every_state_machine_is_held_to_its_worked_examples` asserts per machine that the transcribed examples number exactly FT-07c.1's list (and the person-written fixtures, where the list has none), so a dropped example fails; `docs/features/fonts.md` says which machine is held to what. | FT-07c.6, FT-07c.7, FT-07c.8, FT-07c.9, FT-07c.12, FT-07c.14, H-142 |
| FT-07c.21 | build | `kerx` variation vectors at an instance: a subtable of a version-4 table whose `tupleCount` is above 0 kerned, at the coordinates FT-07a threads through the shaper, by each vector's default plus its deltas times the scalars of `gvar`'s shared tuples — formats 0, 2 and 6 through the offsets to their vectors, format 1's value list of vectors — and a format 4 attachment by its glyphs' points moved by `gvar` there, in place of `Warning::VariationKerningNotRun`. *Note:* The AAT design gave these to FT-07a and FT-07a's steps name none; FT-07a.1 carries them here, beside the other `kerx` steps, as FT-07b.7 carries a column. `glyf::points_at`, beside `glyf::points`, gives a glyph's points at a location. | `crates/tinker-pdf-shape/src/aat/kerx.rs`, `crates/tinker-pdf-shape/src/lib.rs`, `crates/tinker-pdf-font/src/glyf.rs`, `crates/tinker-pdf-shape/tests/aat.rs`, `docs/features/fonts.md` | `aat.rs` `a_kerning_vector_is_its_default_plus_its_scaled_deltas` (new): the chapter's worked example, and a vector of each of formats 0, 1, 2 and 6 at two instances against the scalars the test computes from `gvar`'s shared tuples; `a_kerning_vector_with_no_coordinates_kerns_by_its_default` (new) and `an_attachment_at_an_instance_takes_its_varied_points` (new), in place of `a_variation_tuple_is_refused_by_name`; `glyf.rs` `points_at_an_instance_are_the_points_moved_by_gvar` (new); `text_rendering.rs` and the AAT fingerprint unchanged. | FT-07a.4 |

## FT-07d — Graphite shaping

**Graphite shaping**

**Exit criterion.** the published Graphite specification's examples transcribed, and fixtures whose expected output a person wrote (H-64)

**Doc:** [design/shaping.md](../design/shaping.md) · **Depends on:** H-64

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-07d.13 | build | Graphite justification: when layout justifies a line set in a Graphite face, the face's justification levels, as FT-07d.1 reads `Silf`, take the slack through the justify call and layout seam FT-07e adds, and the EPUB provider answers that call for a Graphite face through them. *Note:* FT-07e is named whole because its steps cannot be: this needs its justify call in `tinker-pdf-shape` and its seam in `tinker-pdf-layout`, and lands under the default the owner rules there. | `crates/tinker-pdf-shape/src/graphite/justify.rs` (new), `crates/tinker-pdf-shape/src/graphite/mod.rs` (new), `crates/tinker-pdf/src/epub/paint.rs`, `crates/tinker-pdf-shape/tests/graphite.rs` (new), `crates/tinker-pdf/tests/epub_shaped.rs` | `tests/graphite.rs` `a_line_is_justified_by_its_faces_levels` (the justification examples FT-07d.1 lists, transcribed and counted) and `epub_shaped.rs` `a_justified_line_in_a_graphite_face_takes_its_levels` (new), in the default and `bundled-fonts` builds. | FT-07d.12, FT-07e.9, FT-07e.10 |
| FT-07d.16 | measure | Graphite shaping's speed row in MS-04's fonts group: a paragraph shaped through one of FT-07d.3's faces, its substitution, positioning and collision passes all running, sized into MS-04's 20 to 300 ms window, with its baseline entry. *Note:* MS-04 splits `benches/` by group; the operation goes in the fonts group's file. No target is invented: the figure is recorded as measured. | `crates/tinker-pdf/benches/fonts.rs`, `crates/tinker-pdf/benches/baseline.json` | `cargo xtask baseline` holds the operation in the fonts group with the bench file and `baseline.json` agreeing (`xtask/src/bench.rs` `the_committed_baseline_agrees_with_the_tree`), and `cargo bench -p tinker-pdf` reports its time. | FT-07d.12, MS-04 |
| FT-07d.17 | test | Close the exit: H-64's person-written expectations for FT-07d.3's faces committed and run, glyphs and positions compared exactly, and every specification example FT-07d.1 lists counted in one place. *Note:* A fixture the shaper does not reproduce is a defect fixed before this lands, never an expectation edited to match (ruling 13). | `crates/tinker-pdf-shape/tests/graphite.rs` (new), `crates/tinker-pdf-shape/tests/graphite` (new), `docs/features/fonts.md` | `tests/graphite.rs` `every_person_written_graphite_fixture_is_reproduced` passes, counted so a dropped fixture fails, and `every_specification_example_is_transcribed` asserts per mechanism the count FT-07d.1 lists; `docs/features/fonts.md` says what Graphite shaping is held to. | FT-07d.13, H-64 |

## FT-07e — Justification

**Justification**: `JSTF` and kashida insertion

**Exit criterion.** fixtures whose expected output a person wrote (H-64) for Arabic kashida and a `JSTF`-carrying face

**Doc:** [design/shaping.md](../design/shaping.md) · **Depends on:** H-64

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-07e.3 | build | Justify a shaped run by its face's `JSTF`: `Shaper` gains a justify call taking a run and the width to gain or lose in font units, applying the priorities in the order FT-07e.1 reads, each re-running the run's plan with that priority's lookups enabled or disabled and its `JstfMax` lookups, until the width is met or the priorities run out. *Note:* `lookups_for_masked` selects by feature (`lib.rs:357-411`), so the plan gains lookup-level overrides; `JstfMax` lookups run through `apply::Runner` over their own lookup list. Integer only: the crate denies `clippy::float_arithmetic`. | `crates/tinker-pdf-shape/src/shape.rs`, `crates/tinker-pdf-shape/src/jstf.rs` (new), `crates/tinker-pdf-shape/src/lib.rs`, `crates/tinker-pdf-shape/tests/justify.rs` (new) | `tests/justify.rs` `a_priority_extends_a_run_by_enabling_its_lookups`, `justification_stops_at_the_first_priority_that_fits`, `a_jstf_max_lookup_bounds_the_extension` and `a_face_without_jstf_returns_the_run_unchanged`, over a face the test assembles; a counted guard under `cfg(test)` asserts at most one re-shape per priority. | FT-07e.2, FT-07a.2 |
| FT-07e.4 | build | Kashida insertion in the justify call: in a joining run, the opportunities FT-07e.1's rules rank between joined letters take tatweel or the face's `JSTF` extender glyphs until the width is met, each inserted glyph carrying the cluster of the letter before it and marked inserted, no joining form broken; with the determinism fingerprint of justified runs. *Note:* Joining forms come from `arabic::forms`, in which tatweel joins on both sides (`arabic.rs:210-218`). A change that later moves the digest is checked against the specification and its design and records it again when correct, or is fixed as a bug (ruling 24); two targets that disagree are a determinism bug, never a pin to record. | `crates/tinker-pdf-shape/src/kashida.rs` (new), `crates/tinker-pdf-shape/src/shape.rs`, `crates/tinker-pdf-shape/src/buffer.rs`, `crates/tinker-pdf-shape/tests/justify.rs` (new), `crates/tinker-pdf-shape/tests/fingerprints.rs`, `docs/features/determinism.md` | `tests/justify.rs` `kashidas_fill_the_width_at_the_ranked_opportunities`, `an_inserted_kashida_carries_its_letters_cluster`, `a_word_with_no_opportunity_is_left_to_the_spaces` and `a_kashida_past_the_glyph_ceiling_is_refused_and_named`; `fingerprints.rs` `justified_shaping_is_stable_across_targets` (new) passes under `cargo test` on Linux and Windows (CI runs it on every pull request) and under `--target wasm32-wasip1` locally, recorded here. | FT-07e.3 |
| FT-07e.7 | build | The EPUB provider answers the justify call through `tinker-pdf-shape` (`JSTF`, then kashida, the slack scaled to font units in the provider), and the painter shapes each justified run with the amount layout recorded, drawing the inserted glyphs with no text of their own: a justified Arabic line is elongated on the page and extracts as typed. *Note:* `BookMetrics` implements `Shaper` at `paint.rs:679` and the painter re-shapes in `shaped_glyphs` (`paint.rs:4815`), so measuring and drawing must reach the same glyphs. `epub_support/typeface.rs`'s `Face` gains a tatweel and a `JSTF` option. | `crates/tinker-pdf/src/epub/paint.rs`, `crates/tinker-pdf/tests/epub_support/typeface.rs`, `crates/tinker-pdf/tests/epub_shaped.rs`, `docs/features/epub.md`, `docs/features/fonts.md` | `epub_shaped.rs` `a_justified_arabic_line_is_elongated_and_extracts_as_typed`, `a_typed_tatweel_beside_an_inserted_kashida_extracts_once` and `a_justified_line_is_measured_as_drawn` (new), under the `text-justify` value FT-07e.1 gives kashida, in the default and `bundled-fonts` builds; `epub_fallback.rs` and `epub_conservation.rs` pass in both builds. | FT-07e.4, FT-07e.6, FT-07c.16 |
| FT-07e.8a | measure | Price kashida and `JSTF` as the default under `text-justify: auto`, for H-143: with the default forced on by the switch FT-07e.1 names, `epub_shaped.rs`, `epub_fallback.rs`, `epub_conservation.rs` and the committed books run in both builds, against the same runs with it off. *Note:* No corpus is fetched. A time is a measurement for the owner, never a gate. | `docs/design/shaping.md` | The figures are committed in `docs/design/shaping.md`'s justification section: the books whose pages move, the test cases that change and which way, and the time and bytes of the justified books in release and debug, in both builds; regenerated by the test run the section names. | FT-07e.7 |
| FT-07e.8b | measure | The wall-clock figure FT-07e.8a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where FT-07e.8a's exit names one, and committed as ruling 16 says. *Note:* Split from FT-07e.8 by the owner's timing choice; FT-07e.8a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure FT-07e.8a's exit names is committed and `cargo xtask baseline` holds it. | FT-07e.8a, MS-04.10 |
| FT-07e.9 | build | Land the owner's ruling on H-143: `text-justify: auto` on a joining-script line is justified by kashida and `JSTF`, or by its spaces alone, as ruled; where the ruling moves pages, only the moves FT-07e.8 priced are taken. *Note:* A ruling that keeps spaces alone moves no page and leaves this step its test and its docs. | `crates/tinker-pdf-layout/src/flow.rs`, `crates/tinker-pdf/src/epub/paint.rs`, `crates/tinker-pdf/tests/epub_shaped.rs`, `docs/features/epub.md`, `docs/design/shaping.md` | `epub_shaped.rs` `a_justified_arabic_paragraph_under_auto_is_set_as_ruled` (new) in the default and `bundled-fonts` builds; `epub_fallback.rs` and `epub_conservation.rs` pass in both builds, moved only where FT-07e.8 priced a move. | FT-07e.8a, H-143 |
| FT-07e.10 | test | Close the exit: H-64's person-written expectations for Arabic kashida and for a `JSTF`-carrying face, committed with the faces FT-07e.1 names, each fixture justified through the justify call at its stated width and compared glyph for glyph and position for position. *Note:* A fixture the shaper does not reproduce is a defect fixed before this lands, never an expectation edited to match (ruling 13). A vendored face is declared in `THIRDPARTY.md`; `.gitattributes:97` already covers the crate's data tree. | `crates/tinker-pdf-shape/tests/justify.rs` (new), `crates/tinker-pdf-shape/tests/justify` (new), `crates/tinker-pdf-shape/data`, `THIRDPARTY.md`, `docs/features/fonts.md` | `tests/justify.rs` `every_person_written_justification_fixture_is_reproduced` passes for the kashida fixtures and the `JSTF` fixtures, each set counted so a dropped fixture fails; `cargo xtask vendor` is green for any face vendored. | FT-07e.3, FT-07e.4, H-64 |
| FT-07e.11 | measure | Justification's speed row in MS-04's fonts group: a paragraph of Arabic laid out justified, each line through the justify call (kashida and `JSTF`), sized into MS-04's 20 to 300 ms window, with its baseline entry. *Note:* MS-04 splits `benches/` by group; the operation goes in the fonts group's file. No target is invented: the figure is recorded as measured. | `crates/tinker-pdf/benches/fonts.rs`, `crates/tinker-pdf/benches/baseline.json` | `cargo xtask baseline` holds the operation in the fonts group with the bench file and `baseline.json` agreeing (`xtask/src/bench.rs` `the_committed_baseline_agrees_with_the_tree`), and `cargo bench -p tinker-pdf` reports its time. | FT-07e.7, MS-04 |

## FT-08 — The Universal Shaping Engine's remainder

**The Universal Shaping Engine's remainder**

**Exit criterion.** sections whole, asserted by count; the priced alternative is a second cluster model

**Doc:** [design/shaping.md](../design/shaping.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-08.18b | measure | The wall-clock figures of MS-04's shaping operations with FT-08's models in — `fonts/shape 1000 characters of Latin`, `fonts/shape 1000 characters of Arabic` and `fonts/shape 1000 characters of Devanagari` — and of `fonts/shape 1000 characters of Kannada` and `fonts/shape 1000 characters of Tai Tham` beside them, taken in the timing phase on the named machine with nothing else running (ruling 15) by MS-04.10's fifteen runs, committed to `baseline.json` as ruling 16 says, which `docs/design/shaping.md` names beside P-26's targets. *Note:* Split from FT-08.18 by the owner's timing choice; FT-08.18a landed the Kannada and Tai Tham operations unmeasured, eight calls an iteration as the Devanagari one makes, the Devanagari and Kannada paragraphs through the OpenType Indic model and the Tai Tham one through the Universal Shaping Engine's. The targets are P-26's, not this step's to change; a figure past one is P-26's finding. The two new operations are not in tier P's table and sit at a floor of 1. | `crates/tinker-pdf/benches/baseline.json`, `docs/design/shaping.md` | The five figures are committed and `cargo xtask baseline` holds them. | FT-08.18a, MS-04.10 |

## FT-09 — Scripts shaped but unverified

**Scripts shaped but unverified** — machine half: one fixture per script wired in as soon as a person-written expectation exists

**Exit criterion.** a fixture per script passing, wired in as H-64 delivers its expectation, or the name stays on the list

**Doc:** — · **Depends on:** H-64 (the expectations)

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-09.3 | test | Wire each script H-64 delivers, one run of this step per delivery: its face vendored under `data/person-written/` with its licence and declared in `THIRDPARTY.md`, its cases committed, `PERSON_WRITTEN` given its count; a script all of whose cases pass leaves the shaped-and-unverified row of `features/fonts.md` and H-64's list, and one that does not stays listed with each failing case in a triage table saying whether the glyph set, their order or a position is wrong. *Note:* H-64 is the person's act and nothing here writes an expectation. A script whose case fails stays on the list (the row's own 'or the name stays on the list'); the failure is a finding for the shaper's own rows, such as FT-08's cluster model, not a reason to relax the case. | `crates/tinker-pdf-shape/data/person-written` (new), `crates/tinker-pdf-shape/tests/person_written.rs` (new), `THIRDPARTY.md`, `docs/features/fonts.md`, `docs/roadmap/FT.md`, `docs/ROADMAP.md` | `person_written.rs`'s `every_person_written_case_reproduces` passes with the delivered script, and `the_unverified_list_names_every_script_without_a_whole_fixture` (new) reads `features/fonts.md`'s row and fails while a script whose cases all pass is still listed or one whose cases do not is missing; `cargo xtask vendor` and `cargo xtask check` pass with the face declared. | FT-09.2, H-64 |
| FT-09.4 | build | Syriac's Alaph: vendor the UCD file carrying `Joining_Group` at the pinned 17.0.0, generate the property in `build.rs`, and give Alaph the `fin2`, `fin3` or `med2` form by the rule FT-09.1 cites, the joining plan requesting the three features in their stage under that mask, so H-64's Syriac cases, wired as FT-09.3 wires a script, pass; the notes in `arabic.rs` and `build.rs` that refuse it go. *Note:* Built only once a person's Syriac expectation exists, which is why it was refused (`build.rs:405-410`, ruling 13). A fingerprint is added, never an old one edited; no new speed row, since Syriac takes the joining plan MS-04's Arabic paragraph already times. | `crates/tinker-pdf-shape/data/ucd`, `crates/tinker-pdf-shape/build.rs`, `crates/tinker-pdf-shape/src/arabic.rs`, `crates/tinker-pdf-shape/src/shape.rs`, `crates/tinker-pdf-shape/tests/ucd_version.rs`, `crates/tinker-pdf-shape/tests/fingerprints.rs`, `THIRDPARTY.md`, `docs/features/fonts.md` | `arabic.rs`'s `alaph_takes_the_form_its_neighbours_give_it` (new) holds each form against the rule worked in the test; H-64's Syriac cases pass in `person_written.rs`; `ucd_version.rs`'s `each_tree_holds_the_files_its_algorithms_need` names the new file at 17.0.0; `text_rendering.rs`'s `PASSING` and `aots.rs` unchanged; `fingerprints.rs` gains a Syriac run. | FT-09.1, FT-09.2, H-64 |
| FT-09.5 | build | Topographical features for a joining script the Universal Shaping Engine shapes: a run that both joins and has USE categories keeps its syllables and takes the four joining masks from `arabic::forms`, and `isol`, `init`, `medi` and `fina` apply in the stage FT-09.1 reads from the USE's own order, each masked per glyph, so H-64's cases for that script, wired as FT-09.3 wires one, pass; `shape.rs`'s note omitting them goes. *Note:* Today any run holding a joining character takes `Plan::Joining`, with no syllables (`shape.rs:555-568`); every run with no joining character and every Arabic-script run must stay byte-identical. MS-04's Devanagari paragraph has no joining character and does not take this path. | `crates/tinker-pdf-shape/src/shape.rs`, `crates/tinker-pdf-shape/src/arabic.rs`, `crates/tinker-pdf-shape/src/universal.rs`, `crates/tinker-pdf-shape/tests/fingerprints.rs`, `docs/features/fonts.md` | `shape.rs`'s `a_joining_brahmic_run_keeps_its_syllables_and_its_forms` (new) holds syllable numbers and form masks on a run worked by hand; H-64's cases for the script pass in `person_written.rs`; `text_rendering.rs`'s `PASSING` and `TRIAGE` and every Arabic-script case unchanged, so no USE section loses a case; `fingerprints.rs` gains the run. | FT-09.1, FT-09.2, H-64 |

## FT-10 — Type 42 and multiple-master Type 1 instances

**Type 42 and multiple-master Type 1 instances**: read a Type 42 program; instance an `/MMType1` font at its design vector rather than reading it as plain Type 1

**Exit criterion.** instance outlines recomputed in the test from the blend design; a Type 42 face draws as its embedded TrueType

**Doc:** [design/type42-and-multiple-master.md](../design/type42-and-multiple-master.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-10.6 | measure | The two capabilities' speed rows in MS-04's fonts group: parse a Type 42 program and outline every glyph, and instance a multiple-master Type 1 program at a design vector and outline every glyph, each on a generated program sized into MS-04's window, with their baseline entries. *Note:* MS-04 splits `benches/` by group; the operations go in the fonts group's file with their figures recorded as MS-04 records a new operation's. No target is set here; one is the owner's (H-77). | `crates/tinker-pdf/benches/fonts.rs`, `crates/tinker-pdf/benches/baseline.json` | `xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree` holds the bench file and `baseline.json` to one list with both operations in it, and `cargo bench -p tinker-pdf` reports their times. | FT-10.3, FT-10.5, MS-04 |

## FT-11 — Subsetting breadth

**Subsetting breadth**: Type 1 programs, CFF whose charstrings need renumbering, subset extension when text is edited (ED-02), Type 1 to CFF conversion

**Exit criterion.** each subset re-read draws the used glyphs identically (fingerprints) and passes the strict validator; byte savings recorded

**Doc:** [design/subsetting.md](../design/subsetting.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-11.10 | measure | Byte savings recorded: `cff_subset_census.rs` also cuts every Type 1 program, every CFF that renumbering refused and flattening now takes, and every Type 1 program converted, counting programs, refusals by reason and bytes before and after; its first corpus figures, from a local run of the census over the fetched corpora read to the end, are pinned in the census and quoted in `features/fonts.md` beside the committed fixtures' savings. | `crates/tinker-pdf/tests/cff_subset_census.rs`, `docs/features/fonts.md` | A local run of the census over the fetched corpora prints the new counts, recorded here, the commit after pins them as floors and quotes them in `features/fonts.md` beside `subset_breadth.rs`'s fixture savings, and the next run holds them; the census holds every glyph it keeps to the original's outline, as it does for CFF today. | FT-11.4, FT-11.6, FT-11.8, MS-11 |

## FT-13 — A native system-font provider for the CLI and bindings

**A native system-font provider for the CLI and bindings**, with a mapping-policy helper: name normalisation (subset prefixes, `,Bold`, `-BoldMT`), PANOSE and `sFamilyClass` matching, charset-based CJK defaults, per-script and emoji chains

**Exit criterion.** the provider lives outside the engine crates; the policy helper is pure and held to a table of names and their resolved faces

**Doc:** [design/system-fonts.md](../design/system-fonts.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-13.7 | measure | The engine-side capability's speed row in MS-04's fonts group: describe every face of a generated many-member collection through FT-13.2's facade call and write one member out, sized into MS-04's window, with its baseline entry; the provider's directory scan is I/O on a host's disk and gets no row. *Note:* The benchmark set lives in the facade's crate, which cannot reach `tools/sysfonts`; the policy table is the helper's determinism check instead, pure and the same answers on every target `cargo test` runs on. No target is set here; one is the owner's (H-77). | `crates/tinker-pdf/benches/fonts.rs`, `crates/tinker-pdf/benches/baseline.json` | `xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree` holds the bench file and `baseline.json` to one list with the operation in it, and `cargo bench -p tinker-pdf` reports its time. | FT-13.2, MS-04 |

## FT-14 — Metric-matched substitution

**Metric-matched substitution**: per-glyph horizontal fit to `/Widths`, weight emulation, descriptor-driven synthesis from weight, italic angle, x-height, cap height and stem

**Exit criterion.** substituted advances equal `/Widths` exactly; the corpus count "rendered with something reported" does not rise

**Doc:** [design/metric-substitution.md](../design/metric-substitution.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-14.4 | build | Weight emulation, behind the switch: a substituted face lighter than the font asks — by its bold flag or name, `/FontWeight`, or a `/StemV` wider than the face's own stem — is emboldened by offsetting its outlines by the amount FT-14.1 derives, inside the fitted advance, so a regular face stands in for a bold font without moving the pen. *Note:* Offsetting uses arithmetic and `sqrt` only, so it is the same bits on every target (ruling 4); a degenerate contour is left as it was rather than inverted (ruling 1). | `crates/tinker-pdf-font/src/outline.rs`, `crates/tinker-pdf/src/resources.rs`, `crates/tinker-pdf/tests/metric_substitution.rs` (new), `docs/features/fonts.md` | `outline.rs`'s `an_emboldened_stem_is_wider_by_the_offset` (new), over contours of both windings, and `metric_substitution.rs`'s `a_regular_face_stands_in_for_a_bold_font_at_its_stem` (new): the drawn stem measured from the outline equals the descriptor's `/StemV` within FT-14.1's bound while the advance still equals `/Widths`; switch off, unchanged; default and `bundled-fonts` builds. | FT-14.3 |
| FT-14.5a | measure | Price the default: with the switch on, list every committed fingerprint, golden and pinned render that moves in the default and `bundled-fonts` builds — `determinism.rs`'s books drawn through `book_face()`, the EPUB, HTML and Markdown pins a `bundled-fonts` build draws through its faces, `substitute_fonts.rs` — and time a substituted text page and a book's pagination and render, on and off, in release and debug, committing list and figures to the design doc. *Note:* Nothing is re-recorded here: the list is the price H-147 is decided with. `render_goldens.rs` draws no substitute, and the list says so if it holds. No corpus is fetched; the corpus figure is FT-14.9's. | `docs/design/metric-substitution.md` (new), `crates/tinker-pdf/tests/metric_substitution.rs` (new) | `metric_substitution.rs`'s `the_listed_pins_are_the_ones_that_move` (new, `#[ignore]`d, with a `RAN` banner) renders every listed page on and off and fails if a page outside the list moves or one on it does not; the timings are recorded with the command that regenerates them. | FT-14.4 |
| FT-14.5b | measure | The wall-clock figure FT-14.5a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where FT-14.5a's exit names one, and committed as ruling 16 says. *Note:* Split from FT-14.5 by the owner's timing choice; FT-14.5a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure FT-14.5a's exit names is committed and `cargo xtask baseline` holds it. | FT-14.5a, MS-04.10 |
| FT-14.6 | build | Land H-147's answer (ruling 23): the switch stays opt-in, and `tpdf` and the corpus runner's two face-bearing runs turn it on; `determinism.rs` gains a page drawn with the fit, a shear and emboldening, and `features/fonts.md` says what a substitute now draws. *Note:* Under that answer no fingerprint, golden or pinned render moves, so one that does is a bug in the change, fixed as ruling 24 says. The corpus's face-bearing bars should measure what users get, so the runner asks for metric matching as `tpdf` does. | `crates/tinker-pdf/tests/determinism.rs`, `tools/tpdf/src/main.rs`, `xtask/src/corpus.rs`, `docs/features/fonts.md` | `xtask`'s `the_face_bearing_runs_ask_for_metric_matching` (new); every test passes in the default and `bundled-fonts` builds; the new page holds in `rendering_is_stable_across_targets`; no other fingerprint, golden or pinned render moves. | FT-14.5a, H-147 |
| FT-14.7 | measure | The speed row in MS-04's render group: render at 150 dpi a generated page of text drawn through a substituted face with the fit, a shear and emboldening, sized into MS-04's window, with its baseline entry. *Note:* MS-04 splits `benches/` by group; today's `render text at 150 dpi` draws no glyph (`benches/support/inputs.rs`'s own comment), which is why this page brings its face. No target is set here; one is the owner's (H-77). | `crates/tinker-pdf/benches/render.rs`, `crates/tinker-pdf/benches/baseline.json` | `xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree` holds the bench file and `baseline.json` to one list with the operation in it, and `cargo bench -p tinker-pdf` reports its time. | FT-14.6, MS-04 |
| FT-14.9 | measure | Close the row on the corpora (ruling 15): a local `cargo xtask corpus-run --check` over the fetched corpora, in its three settings, holds "rendered with something reported" at or under its bars with metric matching as FT-14.6 left it; then FT-14 leaves the roadmap. *Note:* FT-14.8, the watch step that held this exit, left with the corpus workflow. | `corpus/ratchet.json`, `corpus/ratchet-fonts.json`, `docs/roadmap/FT.md` | The local run prints no regression line for "rendered with something reported", recorded here. | FT-14.6, FT-14.7 |

## FT-16 — A font measurement API

**A font measurement API** on the facade: advance, bounding box, `has_glyph`, text length, valid code points, glyph-name tables, flags

**Exit criterion.** each answer held to the committed faces' tables read independently in the test

**Doc:** [design/font-metrics.md](../design/font-metrics.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-16.6 | measure | The measurement API's speed row in MS-04's fonts group: every answer for every glyph and code point of each committed Liberation face, sized into MS-04's window, with its baseline entry. *Note:* MS-04 splits `benches/` by group; the operation goes in the fonts group's file. No target is invented here; one is the owner's (H-77). | `crates/tinker-pdf/benches/fonts.rs`, `crates/tinker-pdf/benches/baseline.json` | `xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree` holds the bench file and `baseline.json` to one list with the new operation in it, and `cargo bench -p tinker-pdf` reports its time. | FT-16.4, MS-04 |

## FT-17 — Extraction options parity

**Extraction options parity**: keep ligatures, keep whitespace, no inserted spaces, ignore `/ActualText`, code or glyph-id fallback for unmapped characters, outline-accurate boxes, ascenders and side bearings, clip to the page or a rectangle, paragraph breaks by first-line indent; image blocks kept in the structured output; spans kept unmerged

**Exit criterion.** a fixture per option with a known answer; defaults unchanged on every committed fixture

**Doc:** — · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-17.13 | measure | The options' determinism fingerprint and speed row: `determinism.rs` hashes the JSON extraction of a built page with every option on, and MS-04's text group gains the extraction of its 100 embedded-TrueType pages with the outline-box option, the one that reads font programs, beside the default. *Note:* K-07's rule: the fingerprint lands with the capability, and a moved hash is a finding. No target is invented for the speed row; one is the owner's (H-77). | `crates/tinker-pdf/tests/determinism.rs`, `crates/tinker-pdf/benches/text.rs`, `crates/tinker-pdf/benches/baseline.json` | `determinism.rs`'s new `extraction_options_are_stable_across_targets` holds its hash under `cargo test` on Linux and Windows (CI runs it on every pull request) and under `--target wasm32-wasip1` locally, recorded here; `xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree` holds the new operation in the bench file and `baseline.json`. | FT-17.11, FT-17.12, MS-04, MS-11 |

## FT-18 — A richer structured-text model

**A richer structured-text model**: block alignment, per-character flags (real or synthetic bold from fill-and-stroke or overprinted copies, underline and strike-out from vector graphics, filled, stroked, clipped, inserted space), language per span, multi-page structured text, walker callbacks; vector blocks in the model, each flagged stroked, rectangle, underline, strike-out or highlight, with lazy merging (a rule that would split a line held back) and fuzzy merging of abutting rules

**Exit criterion.** each flag held to a fixture built to show it; existing JSON/XML/HTML outputs gain the fields without changing existing ones

**Doc:** [design/structured-text.md](../design/structured-text.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-18.12 | measure | The model's determinism fingerprint and speed rows: `determinism.rs` hashes the JSON of a built page showing every flag and vector kind, and MS-04's text group gains the model of its 100 embedded-TrueType pages with vector blocks, beside its existing structured-JSON operation, which is re-timed with the flags `Page::text()` now computes. *Note:* K-07's rule: a moved hash is a finding. A slowdown of an existing operation past its band is the owner's to approve (H-78), never widened in the same change. No target is invented (H-77). | `crates/tinker-pdf/tests/determinism.rs`, `crates/tinker-pdf/benches/text.rs`, `crates/tinker-pdf/benches/baseline.json` | `determinism.rs`'s new `the_text_model_is_stable_across_targets` holds its hash under `cargo test` on Linux and Windows (CI runs it on every pull request) and under `--target wasm32-wasip1` locally, recorded here; `xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree` holds the new operation in the bench file and `baseline.json`. | FT-18.11, MS-04, MS-11 |

## FT-19 — Layout-preserving plain text

**Layout-preserving plain text**: physical columns reproduced with spaces, fixed-pitch option, raw stream order, diagonal text dropped, region crop, line-ending style, page-break characters, output encodings with transliteration for characters an encoding lacks

**Exit criterion.** each mode held to fixtures whose expected text is computed from the fixture's own geometry; each output encoding's bytes and transliterations held to the encoding's published table

**Doc:** [design/layout-text.md](../design/layout-text.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-19.7 | build | The output encodings and transliteration tables FT-19.1 lists that need data H-116 rules on: the Encoding Standard's multi-byte indexes (H-116's 'multi-byte encoding indexes'), vendored in `tinker-pdf-xml` with their licence, declared in `THIRDPARTY.md` and compiled by its `build.rs`, with the standard's encoder for each; FT-19.1 names no transliteration table `deny.toml` does not admit. *Note:* Until the indexes are vendored, these encodings are refused by name, never approximated by a single-byte one. The multi-byte indexes join the existing tree, by their provenance (FT-19.1): one upstream, one grant, whose reading as BSD-3-Clause is H-90's to confirm, so this step waits on H-90 as FI-23.1 does, which vendors the same files for its decoders; whichever lands first vendors them and the other adds a consumer. H-116's Blocks column does not name FT-19 today; this step is why it would. Its own command: `cargo test -p tinker-pdf-xml`. | `crates/tinker-pdf-xml/data/encoding-indexes`, `crates/tinker-pdf-xml/build.rs`, `crates/tinker-pdf-xml/src/encoding.rs`, `THIRDPARTY.md`, `crates/tinker-pdf-xml/tests/encode_indexes.rs` (new) | `encode_indexes.rs`'s new `every_multi_byte_index_encodes_as_published`: for each newly vendored index, read by the test, every code point it maps encodes to the bytes the test derives from its pointer by that encoding's arithmetic in the standard, and each new transliteration is held to its table as FT-19.6's test holds its own; `cargo xtask vendor` passes. | FT-19.6, H-116, H-90 |
| FT-19.8 | measure | Layout text's determinism fingerprint and speed row: `determinism.rs` hashes the layout text of a built multi-page document in each encoding FT-19.5 and FT-19.6 write, and MS-04's text group gains the layout text of its 100 embedded-TrueType pages beside their plain text. *Note:* K-07's rule: a moved hash is a finding. FT-19.7's encodings join the fingerprint when they land. No target is invented (H-77). | `crates/tinker-pdf/tests/determinism.rs`, `crates/tinker-pdf/benches/text.rs`, `crates/tinker-pdf/benches/baseline.json` | `determinism.rs`'s new `layout_text_is_stable_across_targets` holds its hash under `cargo test` on Linux and Windows (CI runs it on every pull request) and under `--target wasm32-wasip1` locally, recorded here; `xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree` holds the new operation in the bench file and `baseline.json`. | FT-19.3, FT-19.6, MS-04, MS-11 |

## FT-20 — Search by regular expression

**Search by regular expression**: a hand-rolled linear-time engine (automaton, no backtracking) with a documented syntax subset, inside the existing search options

**Exit criterion.** the syntax's every construct held to fixtures; a hostile pattern runs in time linear in the text (a counted guard, MS-01); the ECMAScript `RegExp` of FJ-02 is a separate backtracking engine under step budgets

**Doc:** [design/regex-search.md](../design/regex-search.md) · **Depends on:** H-17 (syntax)

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-20.6 | measure | The capability's speed row in MS-04's text group: a regular-expression search, one pattern per construct family, over the prebuilt text MS-04's search rows use, sized by repetition into MS-04's 20 to 300 ms window, with its baseline entry. *Note:* The operation joins its group's file and list, and each machine entry of `baseline.json` names it unmeasured until its figure is recorded as MS-04 records a new operation's. The row gives no target, so none is set here (H-77). | `crates/tinker-pdf/benches/text.rs`, `crates/tinker-pdf/benches/baseline.json` | `cargo xtask baseline` holds the operation in MS-04's text group with the bench file and `baseline.json` agreeing (`xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree`), and `cargo bench -p tinker-pdf` reports its time. | FT-20.4, MS-04 |

## FT-21 — Search breadth

**Search breadth**: incremental search across pages forwards and backwards with matches spanning pages, keep-lines, keep-paragraphs and keep-hyphens options; search inside annotations, form values, outline titles and attachments

**Exit criterion.** fixtures for a match across a page break in both directions; each source searched with a known hit; `tpdf grep` across files runs it on `testdata/` fixtures

**Doc:** [design/document-search.md](../design/document-search.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-21.6 | measure | The capability's speed row in MS-04's text group: a document search from the first of 100 dense pages to a hit on the last, and the same search backwards, sized into MS-04's 20 to 300 ms window, with its baseline entry. *Note:* The operation joins its group's file and list, and each machine entry of `baseline.json` names it unmeasured until its figure is recorded as MS-04 records a new operation's. The row gives no target, so none is set here (H-77). | `crates/tinker-pdf/benches/text.rs`, `crates/tinker-pdf/benches/baseline.json` | `cargo xtask baseline` holds the operation in MS-04's text group with the bench file and `baseline.json` agreeing (`xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree`), and `cargo bench -p tinker-pdf` reports its time. | FT-21.2, MS-04 |

## FT-22 — A multi-document full-text index

**A multi-document full-text index** with boolean, proximity and error-tolerant queries

**Exit criterion.** index built over the committed fixtures answers a query table with known hits; index build counted-linear (MS-01)

**Doc:** [design/text-index.md](../design/text-index.md) · **Depends on:** FT-21

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-22.6 | measure | The capability's speed rows in MS-04's text group: an index built over 100 generated pages, and a mixed query table answered against it, each sized into MS-04's 20 to 300 ms window, with their baseline entries. *Note:* The operation joins its group's file and list, and each machine entry of `baseline.json` names it unmeasured until its figure is recorded as MS-04 records a new operation's. The row gives no target, so none is set here (H-77). | `crates/tinker-pdf/benches/text.rs`, `crates/tinker-pdf/benches/baseline.json` | `cargo xtask baseline` holds the operation in MS-04's text group with the bench file and `baseline.json` agreeing (`xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree`), and `cargo bench -p tinker-pdf` reports its time. | FT-22.5, MS-04 |

## FT-23 — Selection

**Selection**: quads between two points snapped to characters, words or lines (non-axis-aligned text included); copy a selection or a rectangle

**Exit criterion.** fixtures on rotated and right-to-left lines with the expected quads computed from the glyph boxes

**Doc:** [design/selection.md](../design/selection.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-23.4 | measure | The capability's speed row in MS-04's text group: a corner-to-corner selection and its copy on each of 100 dense pages' prebuilt text, sized into MS-04's 20 to 300 ms window, with its baseline entry. *Note:* The operation joins its group's file and list, and each machine entry of `baseline.json` names it unmeasured until its figure is recorded as MS-04 records a new operation's. The row gives no target, so none is set here (H-77). | `crates/tinker-pdf/benches/text.rs`, `crates/tinker-pdf/benches/baseline.json` | `cargo xtask baseline` holds the operation in MS-04's text group with the bench file and `baseline.json` agreeing (`xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree`), and `cargo bench -p tinker-pdf` reports its time. | FT-23.3, MS-04 |

## FT-24 — Word-box schemas for born-digital text

**Word-box schemas for born-digital text**: TSV, bbox HTML, hOCR, ALTO v4, PAGE XML

**Exit criterion.** each schema validated against its published XML schema or column definition in the test; the same writers serve OCR (OC-10)

**Doc:** [design/word-boxes.md](../design/word-boxes.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-24.6 | measure | The capability's speed row in MS-04's text group: the five word-box formats written for 100 dense pages' prebuilt text, sized into MS-04's 20 to 300 ms window, with its baseline entry. *Note:* The operation joins its group's file and list, and each machine entry of `baseline.json` names it unmeasured until its figure is recorded as MS-04 records a new operation's. The row gives no target, so none is set here (H-77). | `crates/tinker-pdf/benches/text.rs`, `crates/tinker-pdf/benches/baseline.json` | `cargo xtask baseline` holds the operation in MS-04's text group with the bench file and `baseline.json` agreeing (`xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree`), and `cargo bench -p tinker-pdf` reports its time. | FT-24.5, MS-04 |

## FT-25 — Markdown and chunked JSON export

**Markdown and chunked JSON export**: headings (from tags or inferred), lists, tables, links, emphasis, image references, page markers, running heads and feet removed; sections chunked to a caller's budget with provenance boxes

**Exit criterion.** Markdown re-read by the engine's own CommonMark reader yields the same headings, lists and tables; chunk boundaries never split a sentence; held over the committed fixtures and books

**Doc:** [design/markdown-export.md](../design/markdown-export.md) · **Depends on:** FT-30, FT-31

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-25.3 | build | The export model from a tagged page: the structure view's `H` and `H1` to `H6` as headings, `P` as paragraphs, `L` and `LI` (with `Lbl` and `LBody` where present) as nested lists, `Page::stated_tables` as tables with their spans, a `Figure` with its `/Alt` as an image reference naming the placements its element claims (each `Page::images()` placement recording the marked-content sequence its `Do` ran in, `PageImage::sequences`), an `L`'s `/ListNumbering` read for whether it is ordered, in structure order, with a marker at each page start; artifacts stay out, as the structure view already leaves them out. *Note:* A table whose spans do not add up exports what the tree says, with the `TableWarning::SpanInconsistent` or `RaggedRows` the stated reading gives, never a repaired guess. | `crates/tinker-pdf/src/export/mod.rs` (new), `crates/tinker-pdf/src/export/tagged.rs` (new), `crates/tinker-pdf/src/images.rs`, `crates/tinker-pdf/src/structure.rs`, `crates/tinker-pdf/src/lib.rs`, `crates/tinker-pdf/tests/markdown_export.rs` (new) | `crates/tinker-pdf/tests/markdown_export.rs` (new) `a_tagged_document_exports_the_blocks_its_source_states`: documents built from Markdown through `Document::open_markdown` and from XHTML through the EPUB path, with headings, nested ordered and unordered lists, a table with row and column spans, and an image with its alternate text, export exactly the blocks their source markup states, the image naming its placement; in the default and `bundled-fonts` builds. | FT-25.1, FT-31 |
| FT-25.4 | build | The export model from an untagged page, assembled: FT-30's inferred order with its `RunningHead`, `RunningFoot` and `PageNumber` blocks dropped and footnotes kept after the body, FT-31's inferred tables in place of their `Table` blocks, and each `Page::images` placement as an image reference where it stands; every other block a paragraph until FT-25.5 classifies it. *Note:* `Page::inferred_order` declines a page mostly table, vertical or rotated; such a page exports its stream-order text and says so, never an empty page (ruling 10). | `crates/tinker-pdf/src/export/mod.rs` (new), `crates/tinker-pdf/src/export/inferred.rs` (new), `crates/tinker-pdf/tests/markdown_export.rs` (new) | `crates/tinker-pdf/tests/markdown_export.rs` `an_untagged_page_exports_its_body_tables_and_images_without_its_furniture`: pages built untagged with `DocumentBuilder`, and FT-25.3's documents read with `InferenceOptions::hide_structure`, export their body in the inferred order, their tables as the tagged reading has them and their images where they stand, with no running head, running foot or page number anywhere; in the default and `bundled-fonts` builds. | FT-25.3, FT-30, FT-31 |
| FT-25.5 | build | Headings and lists inferred on untagged pages by FT-25.1's rules: a block a heading, with its level, from its size and weight against the page's body text, and a run of blocks a list, with its nesting and numbering, from leading bullets or numbers and their indents. *Note:* Both rules classify a block from the typography and leading text of its lines, one mechanism; SD-07's auto-tagging will use the same rules, which FT-25.1 states once. | `crates/tinker-pdf/src/export/mod.rs` (new), `crates/tinker-pdf/src/export/inferred.rs` (new), `crates/tinker-pdf/tests/markdown_export.rs` (new) | `crates/tinker-pdf/tests/markdown_export.rs` `an_untagged_document_infers_the_headings_and_lists_its_tagged_twin_states`: FT-25.3's documents read with `InferenceOptions::hide_structure`, and pages built untagged, export the headings (with levels) and lists (with nesting and order) of their tagged reading, while `a_paragraph_opening_with_a_number_is_not_a_list` guards the neighbouring shapes (`1984. The year`, a lone `1. Introduction`, `3.5 million`); in the default and `bundled-fonts` builds. | FT-25.4, FT-18.5 |
| FT-25.6 | build | Emphasis on both paths: from the structure where the tree marks it (`Em`, `Strong`), and otherwise from the font evidence FT-25.1 names — FT-18's bold flags for strong, a font's italic evidence or a sheared glyph for emphasis — marking exactly the characters drawn in an emphasised face. | `crates/tinker-pdf/src/export/mod.rs` (new), `crates/tinker-pdf/src/export/marks.rs` (new), `crates/tinker-pdf/tests/markdown_export.rs` (new) | `crates/tinker-pdf/tests/markdown_export.rs` `emphasis_marks_exactly_the_characters_drawn_emphasised`: a built page with bold, italic and bold italic runs in faces named and flagged so, a run made bold by a stroke and one slanted by its text matrix, beside a regular run that stays unmarked, tagged and untagged; in the default and `bundled-fonts` builds. | FT-25.5, FT-18.5 |
| FT-25.7 | build | Links on both paths: each `Page::links` annotation's rectangles mapped to the characters whose box centres they hold, the tree's `Link` elements naming the same annotations where the page is tagged, so a run of characters exports with its URI or destination. | `crates/tinker-pdf/src/export/marks.rs` (new), `crates/tinker-pdf/tests/markdown_export.rs` (new) | `crates/tinker-pdf/tests/markdown_export.rs` `links_mark_exactly_their_characters`: a URI link, an internal and a named destination, one crossing a line break by its `/QuadPoints`, tagged and untagged, each marking exactly the characters its rectangles hold, and a link holding no character reported rather than dropped (ruling 10); in the default and `bundled-fonts` builds. | FT-25.6 |
| FT-25.8 | build | The Markdown writer: the model written as CommonMark, with ATX headings, `-` and `1.` lists and their nesting, tables as HTML blocks, emphasis, links and image references in their inline forms, and a page marker at each page start, escaping every character that would otherwise open syntax so that text reads back as text. *Note:* The reader is not changed: an HTML block passes through `to_html` as written, and the test reads the tables out of the HTML. Marks inside a table cell are written as HTML, since the block's content is passed through rather than read as Markdown. | `crates/tinker-pdf/src/export/markdown.rs` (new), `crates/tinker-pdf/src/export/mod.rs` (new), `crates/tinker-pdf/src/lib.rs`, `crates/tinker-pdf/tests/markdown_export.rs` (new), `docs/features/content-and-text.md` | `crates/tinker-pdf/tests/markdown_export.rs` `the_markdown_re_reads_to_the_same_headings_lists_and_tables`: each document's Markdown through `tinker_pdf::markdown::to_html` and `tinker_pdf_xml::html::parse` yields the model's headings (level and text), lists (nesting, order, items) and tables (grid and spans); `text_that_looks_like_markdown_stays_text` (a line opening `# `, `1. `, `- ` or `>`, and runs of `*`, `_`, `[`, `<` and backticks); in both builds. | FT-25.7 |
| FT-25.9 | build | Chunked JSON: the model's sections, each heading and what follows it up to the next heading of its level or above, cut into chunks within a caller's budget, every cut at a UAX #29 sentence boundary and a sentence longer than the budget a flagged chunk of its own, each chunk carrying its heading path, its text in the form FT-25.1 settles and its provenance (page indices and the boxes of the characters it covers), written as RFC 8259 JSON. *Note:* JSON escaping follows the rules `serialize.rs` applies (RFC 8259 section 7, U+2028 and U+2029 escaped). | `crates/tinker-pdf/src/export/chunks.rs` (new), `crates/tinker-pdf/src/export/mod.rs` (new), `crates/tinker-pdf/src/lib.rs`, `crates/tinker-pdf/tests/markdown_export.rs` (new), `docs/features/content-and-text.md` | `crates/tinker-pdf/tests/markdown_export.rs`: `no_chunk_boundary_splits_a_sentence` (every cut is a `sentence_boundaries` boundary of the section's text), `every_chunk_is_within_the_budget_but_a_lone_long_sentence`, `provenance_boxes_cover_exactly_the_chunk_s_characters` and `the_chunks_are_well_formed_json`, re-read by a JSON reader written in the test; in the default and `bundled-fonts` builds. | FT-25.2, FT-25.8 |
| FT-25.10 | test | The row's exit as a suite over the committed fixtures and books: every PDF in `testdata/` (the encrypted ones with their README passwords) and every committed book in `crates/tinker-pdf/tests/epub/` exported, its Markdown re-read to the same headings, lists and tables and its chunks held to the sentence rule; with the export's determinism fingerprint. *Note:* No corpus is fetched; the books are the committed ones `tests/epub_support` already reads. A document that will not round-trip is a finding fixed in the step that owns its mechanism, never an exclusion. The `wasm32-wasip1` run grants no filesystem, so the fingerprint's book is built in the test. | `crates/tinker-pdf/tests/markdown_export.rs` (new), `crates/tinker-pdf/tests/determinism.rs`, `docs/features/determinism.md` | `crates/tinker-pdf/tests/markdown_export.rs` `every_committed_fixture_and_book_round_trips` passes in the default and `bundled-fonts` builds, asserting for each document a non-zero count of exported blocks so an export of nothing fails; `determinism.rs` `markdown_export_is_stable_across_targets` (new), a built book's Markdown and chunks hashed, passes under `cargo test` on Linux and Windows (CI runs it on every pull request) and under `--target wasm32-wasip1` locally, recorded here. | FT-25.8, FT-25.9 |
| FT-25.11 | measure | The capability's speed rows in MS-04's analysis group: the Markdown export and chunking of 100 generated tagged pages and of 100 untagged ones, each sized into MS-04's 20 to 300 ms window, with their baseline entries. *Note:* The operation joins its group's file and list, and each machine entry of `baseline.json` names it unmeasured until its figure is recorded as MS-04 records a new operation's. The row gives no target, so none is set here (H-77). | `crates/tinker-pdf/benches/analysis.rs`, `crates/tinker-pdf/benches/baseline.json` | `cargo xtask baseline` holds the operation in MS-04's analysis group with the bench file and `baseline.json` agreeing (`xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree`), and `cargo bench -p tinker-pdf` reports its time. | FT-25.10, MS-04 |

## FT-26 — Vector graphics as data

**Vector graphics as data**: paths with items, fill and stroke colours, widths, dashes, opacity, even-odd, clip and group context, and clustering into drawings

**Exit criterion.** every item equals the recorded event; clustering held to fixtures with known groups

**Doc:** [design/vector-data.md](../design/vector-data.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-26.4 | measure | The capability's speed row in MS-04's analysis group: the items and drawings of the 5 000-path page MS-04's render group draws, sized into MS-04's 20 to 300 ms window, with its baseline entry. *Note:* The operation joins its group's file and list, and each machine entry of `baseline.json` names it unmeasured until its figure is recorded as MS-04 records a new operation's. The row gives no target, so none is set here (H-77). | `crates/tinker-pdf/benches/analysis.rs`, `crates/tinker-pdf/benches/baseline.json` | `cargo xtask baseline` holds the operation in MS-04's analysis group with the bench file and `baseline.json` agreeing (`xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree`), and `cargo bench -p tinker-pdf` reports its time. | FT-26.3, MS-04 |

## FT-27 — Text of annotation appearances

**Text of annotation appearances** extracted

**Exit criterion.** fixtures for each appearance-bearing subtype with known text

**Doc:** — · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-27.4 | measure | The annotation text's speed row: `extract the text of a page's annotations`, over a generated page carrying one annotation of each subtype FT-27.1 reads, sized into MS-04's window, joins MS-04's text group with its baseline entry; the row leaves the roadmap. *Note:* The bench file is the text group's. | `crates/tinker-pdf/benches/text.rs`, `crates/tinker-pdf/benches/baseline.json`, `docs/roadmap/FT.md`, `docs/ROADMAP.md` | `xtask/src/bench.rs` `the_committed_baseline_agrees_with_the_tree` holds the bench file and `baseline.json` to one list with the operation in its text group, and `cargo bench -p tinker-pdf` reports its time. | FT-27.3, MS-04 |

## FT-29 — Image extraction as files

**Image extraction as files**: the original encoded bytes passed through (JPEG, JPEG 2000, CCITT, JBIG2 as a stand-alone file), samples as PNG with the soft mask as alpha and the ICC profile embedded, and each placement's effective resolution

**Exit criterion.** pass-through bytes equal the stream's bytes; the PNG's samples equal the decoded samples; resolution recomputed from the placement matrix

**Doc:** [design/image-files.md](../design/image-files.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-29.10 | measure | The speed row: `write a page's images as files`, over a generated page holding a JPEG, a G4 fax, a JBIG2 image and a 16-bit soft-masked RGB image written as PNG, sized into MS-04's window, joins MS-04's encode group with its baseline entry; the row leaves the roadmap. *Note:* The bench file is the encode group's. | `crates/tinker-pdf/benches/encode.rs`, `crates/tinker-pdf/benches/baseline.json`, `docs/roadmap/FT.md`, `docs/ROADMAP.md` | `xtask/src/bench.rs` `the_committed_baseline_agrees_with_the_tree` holds the bench file and `baseline.json` to one list with the operation in its encode group, and `cargo bench -p tinker-pdf` reports its time. | FT-29.9, MS-04 |

## FT-30 — Inferred reading order for untagged pages

**Inferred reading order for untagged pages** — columns, running heads, footnotes — labelled as inferred, plus a region segmentation API

**Exit criterion.** an opt-in `ReadingOrder::Inferred` that is never the default, held to the 1 078 tagged corpus files (`corpus/ratchet.json`'s `tagged.files` summed over five corpora) by inferring with the tree hidden and scoring against it, with the archival validator's corpus's 589 tagged conformance fixtures — nearly all one page, a few of two, and the suite's own manual scored to the 16-page cap — as the set where nothing may move, every character counted (H-165), rather than as the population; floors recorded in `INFERRED_FLOORS`

**Doc:** [design/reading-order.md](../design/reading-order.md) · **Depends on:** MS-13

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-30.6 | test | The census reads the population the row names and holds the design's other exits: it opens each file with the password `corpus/passwords.tsv` states for it, as the corpus runner does; holds its tagged count per corpus to `corpus/ratchet.json`'s `tagged.files`, read with `tests/text_support`'s strict JSON reader; holds the inference's pair agreement at or above the stream's on every corpus (milestone 3); and holds running-head and footnote precision to floor tables of their own, new and empty. *Note:* A walk that supplies no passwords falls short of the 1 078 files (`docs/design/reading-order.md`), and the held count makes such a shortfall fail. The floor tables are `FURNITURE_FLOORS` and `NOTE_FLOORS`, beside `INFERRED_FLOORS`. | `crates/tinker-pdf/tests/reading_order_census.rs` | `reading_order_census.rs` `the_census_holds_its_invariants` (extended) breaks on a corpus whose tagged count is not the ratchet's, on an inference agreeing less than the stream, and on a precision under its floor, and passes totals that meet all; `the_ratchet_population_is_read_from_the_committed_bar` (new) reads the five corpora's `tagged.files`. | — |
| FT-30.7 | measure | From a local run of the census over the fetched corpora after FT-30.6, pin the census's floors at the figures it printed: per-corpus pair agreement over the ratchet population in `INFERRED_FLOORS`, re-read against what MS-13 first pinned, and running-head and footnote precision in `FURNITURE_FLOORS` and `NOTE_FLOORS`, with the run's date beside them. *Note:* A figure that differs from MS-13's first pin is a finding to explain, never a floor lowered to meet it. | `crates/tinker-pdf/tests/reading_order_census.rs` | Each committed floor equals the local run's printed figure, that run printed `reading-order-census: RAN` and passed, recorded here, and `the_census_holds_its_invariants` passes in `cargo test`. | FT-30.6, MS-13.3 |
| FT-30.9 | doc | Close the row: the figures FT-30.8's run printed go into `docs/design/reading-order.md`'s as-built and `docs/features/content-and-text.md`, `docs/verification.md` names the census as held, and the row leaves the roadmap. | `docs/design/reading-order.md`, `docs/features/content-and-text.md`, `docs/verification.md`, `docs/roadmap/FT.md`, `docs/ROADMAP.md` | `cargo xtask check` is green with the row gone, and every corpus figure the three docs carry equals FT-30.8's run. | FT-30.4, FT-30.5, FT-30.7 |

## FT-31 — Table reconstruction from geometry

**Table reconstruction from geometry**

**Exit criterion.** opt-in, same discipline, held to the `/Table` elements the corpus carries; `MAX_TABLE_RULES` sized from the census

**Doc:** [design/table-reconstruction.md](../design/table-reconstruction.md) · **Depends on:** MS-13

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-31.2 | measure | Hold the census's figures as floors: per corpus, found over stated, grid agreement scored apart for `Ruled` and `Aligned`, and cells placed over placeable, each compared by cross-multiplication with `compared` beside `held`, as `corpus/ratchet.json`'s relations are; the extra count stays printed, never asserted, on real documents. | `crates/tinker-pdf/tests/table_census.rs`, `docs/features/content-and-text.md`, `docs/design/table-reconstruction.md` | `every_stated_table_in_the_corpora_is_counted_and_read` fails when a corpus's found, grid or cell figure falls below its committed floor and passes at FT-31.1's figures; the zero-extras test over the archival validator's table fixtures still passes; the feature doc and the design's "As built" quote the floors and the run. | MS-13.3 |
| FT-31.3 | measure | Size `MAX_TABLE_RULES` from FT-31.1's largest ruled page by the ledger's own headroom rule, and turn its `bounds_ledger.rs` row from "not yet sized" into the measured figure and the multiple the cap clears it by. *Note:* If the census's maximum is above 16 384, the cap rises. | `crates/tinker-pdf/src/tables.rs`, `crates/tinker-pdf/tests/bounds_ledger.rs`, `crates/tinker-pdf/tests/tables.rs` | `bounds_ledger.rs` holds the cap against the census's maximum with the recorded multiple; a builder page one rule past the cap yields `TableWarning::TooManyRules` and reads no rule, and one at the cap reads them all. | MS-13.3 |

## FT-32 — Table export and reach

**Table export and reach**: CSV, JSON, Markdown and HTML export; tables across pages; nested tables

**Exit criterion.** each format re-read in the test to the same grid; a two-page table and a nested table recovered against their tagged twins

**Doc:** [design/table-reconstruction.md](../design/table-reconstruction.md) · **Depends on:** FT-31

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-32.1 | design | Add export and reach to `docs/design/table-reconstruction.md`: how a span is written in each format (CSV and Markdown carry no span), the JSON shape (cells, spans, evidence, warnings), when a table ending in `TableWarning::MayContinue` joins the next page's first table (matching column edges, a repeated header row), and how a lattice inside a cell becomes that cell's child table in place of `NestedLattice`. | `docs/design/table-reconstruction.md` | The section exists in the design's order, settles each of those four questions, and names FT-32.2 to FT-32.6's exit tests. | FT-31 |
| FT-32.2 | build | CSV (RFC 4180) and Markdown (pipe-table) export of an `InferredTable` and a `StatedTable` grid, spans written as FT-32.1 settles. | `crates/tinker-pdf/src/tables.rs`, `crates/tinker-pdf/tests/table_export.rs` (new), `docs/features/content-and-text.md` | `table_export.rs` (new) `csv_and_markdown_read_back_to_the_grid`: each format, re-read by a parser in the test, gives the grid's rows, columns and cell text, quotes, commas, pipes and newlines in cells included. | FT-32.1 |
| FT-32.3 | build | JSON and HTML export: JSON with every cell's row, column, spans, text, evidence class and warnings; HTML `<table>` with `rowspan` and `colspan`. | `crates/tinker-pdf/src/tables.rs`, `crates/tinker-pdf/tests/table_export.rs` (new) | `json_and_html_read_back_to_the_grid`: the JSON re-read by a parser in the test and the HTML re-read through the layout crate's own HTML tree builder give the same grid, spans included, for a builder-drawn table with a row span and a column span. | FT-32.2 |
| FT-32.4 | build | `tpdf text --tables` takes `--format csv\|json\|md\|html`, writing each table of each page in that format, with the page and table index in a heading line per format's convention. | `tools/tpdf/src/main.rs`, `docs/features/content-and-text.md` | A CLI test runs each format over a two-table fixture and re-reads the output to both grids; an unknown format is a usage error with exit status 2. | FT-32.3 |
| FT-32.5 | build | Tables across pages: a document-level pass joins a table ending in `MayContinue` to the next page's first table when FT-32.1's criteria hold, dropping a repeated header row, and reports the joined table with the pages it spans. | `crates/tinker-pdf/src/tables.rs`, `crates/tinker-pdf/src/lib.rs`, `crates/tinker-pdf/tests/tables.rs` | `a_two_page_table_joins_as_its_tagged_twin`: a builder table split over two pages, with and without a repeated header, is recovered as one grid equal to the stated `Table` its tagged twin carries; two unrelated tables on consecutive pages stay apart. | FT-32.1 |
| FT-32.6 | build | Nested tables: a lattice inside another table's cell is reconstructed as that cell's child table, and `NestedLattice` remains only for a lattice that crosses cell borders. | `crates/tinker-pdf/src/tables.rs`, `crates/tinker-pdf/tests/tables.rs` | `a_nested_table_recovers_as_its_tagged_twin`: a builder table holding a 2 x 2 table in one cell is recovered with the child grid in that cell, equal to the nested `Table` its tagged twin states; the outer grid is unchanged; a lattice crossing a cell border still yields `NestedLattice`. | FT-32.1 |
| FT-32.7a | measure | The new operations' speed row and fingerprint: tables inferred, joined across pages and exported over 100 generated pages in the benchmark set, and the four exports of a fixed table in the determinism fingerprints. | `crates/tinker-pdf/benches/analysis.rs`, `crates/tinker-pdf/tests/determinism.rs` | The operation runs in the benchmark set with its figure recorded; the export fingerprint holds on every target K-07 runs. | FT-32.4, FT-32.5, FT-32.6, MS-04, K-07 |
| FT-32.7b | measure | The wall-clock figure FT-32.7a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where FT-32.7a's exit names one, and committed as ruling 16 says. *Note:* Split from FT-32.7 by the owner's timing choice; FT-32.7a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure FT-32.7a's exit names is committed and `cargo xtask baseline` holds it. | FT-32.7a, MS-04.10 |

## FT-34 — Mathematics from born-digital text

**Mathematics from born-digital text** to MathML and LaTeX (math fonts, script geometry, fraction rules)

**Exit criterion.** formulas generated by the engine's own builder from known MathML read back to that MathML

**Doc:** [design/math-extraction.md](../design/math-extraction.md) · **Depends on:** CD-04

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-34.2 | build | Math zones: runs drawn in math faces or math characters, inline or displayed, found on a page and handed on as glyph boxes with their characters, sizes and baselines. | `crates/tinker-pdf/src/math.rs` (new), `crates/tinker-pdf/src/lib.rs`, `crates/tinker-pdf/tests/math_extraction.rs` (new), `crates/tinker-pdf/tests/bounds_ledger.rs` | `math_extraction.rs` (new) `zones_are_found_on_generated_formulas`: pages CD-04's builder lays out from known MathML, read with the structure hidden, yield exactly their formulas' zones, inline and displayed, and prose pages, footnote markers and `x = 1 + 2` in a text face yield none; a zone past `MAX_MATH_GLYPHS` is refused by name, `bounds_ledger.rs` holding the cap. | FT-34.1, CD-04 |
| FT-34.3 | build | Scripts: superscripts, subscripts and their nesting read from baseline offset and size ratio into `msup`, `msub` and `msubsup`. | `crates/tinker-pdf/src/math.rs` (new), `crates/tinker-pdf/tests/math_extraction.rs` (new) | `scripts_read_back_to_their_mathml`: every generated formula with scripts, nested to three levels, reads back to its MathML. | FT-34.2 |
| FT-34.4 | build | Fractions, radicals and large operators: a rule between stacked runs as `mfrac`, a radical glyph with its bar as `msqrt` or `mroot`, an operator with limits as `munderover`. | `crates/tinker-pdf/src/math.rs` (new), `crates/tinker-pdf/tests/math_extraction.rs` (new) | `fractions_radicals_and_operators_read_back`: each generated formula of those kinds, nested in one another, reads back to its MathML. | FT-34.3 |
| FT-34.5 | build | Matrices and fences: aligned grids of runs as `mtable` and stretched delimiters as stretchy `mo` around their content. | `crates/tinker-pdf/src/math.rs` (new), `crates/tinker-pdf/tests/math_extraction.rs` (new) | `matrices_and_fences_read_back`: generated matrices, cases and fenced expressions read back to their MathML. | FT-34.4 |
| FT-34.6 | build | LaTeX: the same tree written as LaTeX, by a mapping table from each MathML element and operator to its command. | `crates/tinker-pdf/src/math.rs` (new), `crates/tinker-pdf/tests/math_extraction.rs` (new) | `latex_is_written_from_the_tree`: every fixture's LaTeX equals the expectation committed beside its MathML, written by hand from the MathML. | FT-34.5 |
| FT-34.7 | build | The surface: `Page::math` and `tpdf text --math mathml\|latex`, the feature doc, a speed row for math extraction over generated pages and a determinism fingerprint of one page's MathML. | `crates/tinker-pdf/src/lib.rs`, `tools/tpdf/src/main.rs`, `docs/features/content-and-text.md`, `crates/tinker-pdf/tests/determinism.rs` | A CLI test writes both forms for a generated page; the fingerprint holds on every K-07 target; the speed row is in the benchmark set. | FT-34.6, MS-04.8, K-07 |

## FT-35 — Text from fonts with no usable Unicode

**Text from fonts with no usable Unicode**, by glyph-outline matching against faces with known mappings, writing a corrected `/ToUnicode`

**Exit criterion.** fixtures embedding a face with its `cmap` stripped recover the original text

**Doc:** [design/glyph-matching.md](../design/glyph-matching.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-35.2 | build | Outline normal form and distance in the font crate, PDF-free: a glyph's outline from `glyf`, CFF or Type 1 reduced to FT-35.1's normal form, and two normal forms compared. *Note:* `outline_match.rs` holds the form, the distance and `nearest`, with the exit's first and third tests and one of contour order. The second fails at FT-35.1's thresholds: in the committed Liberation Sans, capitals differing only in an accent (`À`, `Á`), Greek letters differing in a breathing, Hebrew letters differing in a point, and lookalikes drawn apart (`ʜ`, `н`) compare within them. Whether the thresholds, the grid or the exit change is the owner's decision. | `crates/tinker-pdf-font/src/outline_match.rs` (new), `crates/tinker-pdf-font/src/lib.rs` | `outline_match` unit tests: one glyph at several units per em and horizontal offsets, and as TrueType and CFF from one design, compares within the thresholds; every pair of a committed face's glyphs that are not one drawing compares outside them; `a_near_miss_is_not_a_match` (two glyphs drawn alike at an ascender's and a capital's height stay apart, and a glyph within the thresholds of both is refused as ambiguous). | FT-35.1 |
| FT-35.3 | build | The index of known glyphs: every glyph of the known faces in normal form keyed to the characters their `cmap` maps to it, built once per process. | `crates/tinker-pdf/src/glyph_match.rs` (new), `crates/tinker-pdf/src/lib.rs` | A unit test: each glyph of a committed face, looked up by its outline, returns the character its `cmap` gives, in the default build and with `bundled-fonts`; a `cfg(test)` count over many lookups shows the index built once. | FT-35.2 |
| FT-35.4 | build | Extraction: under a new `TextOptions::match_outlines`, off by default, a code that would raise `TextWarning::UnmappedCode` is matched by its glyph's outline against the known faces FT-35.1 orders (the document's own mapped fonts, the caller's, the bundled ones), and the text carries the matched character with a typed warning naming the match. | `crates/tinker-pdf/src/glyph_match.rs` (new), `crates/tinker-pdf/src/fontlist.rs`, `crates/tinker-pdf/src/resources.rs`, `crates/tinker-pdf/src/text_order.rs`, `crates/tinker-pdf-content/src/device.rs`, `crates/tinker-pdf-content/src/interpret.rs`, `crates/tinker-pdf-content/src/text.rs`, `crates/tinker-pdf/tests/outline_text.rs` (new), `docs/features/content-and-text.md` | `outline_text.rs` (new) `a_face_with_its_cmap_stripped_reads_its_text`: fixtures embedding a committed face with no `cmap` and no `/ToUnicode` extract the original text with `match_outlines` on, in both builds, and nothing with it off; a face matching nothing still warns `UnmappedCode`; a second subset of one face with a `/ToUnicode` reads the first's text in the default build. | FT-35.3, FT-17.2, FT-17.4 |
| FT-35.5 | build | Writing the correction: an editor call writes a `/ToUnicode` for each matched font through the CMap writer in `build.rs`, so the saved file reads without matching. | `crates/tinker-pdf-cos/src/build.rs`, `crates/tinker-pdf/src/glyph_match.rs` (new), `crates/tinker-pdf/tests/outline_text.rs` (new), `crates/tinker-pdf/tests/determinism.rs` | `the_corrected_tounicode_is_saved`: the saved fixture re-opens and extracts the original text with no match and no `UnmappedCode`, passes the strict validator, and its bytes are fingerprinted on every K-07 target; in the default and `bundled-fonts` builds. | FT-35.4, K-03, K-07 |

## FT-37 — A right-to-left paragraph read across its lines

**A right-to-left paragraph read across its lines**, as UAX #9 resolves a paragraph before it breaks it into lines, so that a weak or neutral character at a line's start takes its level from the paragraph and not from the line alone

**Today.** The reader puts each line in logical order by itself (`crates/tinker-pdf/src/text_order.rs`; ruling 14 names it among what the reader does not undo): a line of an Arabic paragraph that opens with `25٪` reads `25 ٪يوم`, since alone it opens with a European number and UAX #9's W5 gives the sign to it, wherever the page does not state the line's text. The EPUB writer states it (ruling 14), so `epub_fallback.rs`'s `a_line_drawn_under_a_transform_is_read_back_on_the_page_it_is_drawn_on` reads that line whole, turned a half turn and unturned; a page that does not state it reads it so.

**Exit criterion.** consecutive lines a page sets as one paragraph are resolved together before each is read in logical order, so that the line opening `25٪` conserves and reads whole in the default and `bundled-fonts` builds; no line with no right-to-left character moves (`text_logical_order.rs`'s `no_left_to_right_page_moves`), and `bidi_conformance.rs` holds

**Doc:** [design/rtl-read-back.md](../design/rtl-read-back.md) · **Depends on:** H-164

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| FT-37.2 | measure | Prototype the rule in `crates/tinker-pdf/src/text_order.rs` and price it: the cases of `epub_fallback.rs` and `epub_conservation.rs` it reads better and worse in the default and `bundled-fonts` builds, the lines of plain PDFs it reads otherwise, and its time in release and debug. | `docs/design/rtl-read-back.md`, `docs/roadmap/H.md` | The rule's figures in the design doc's section and in H-164's row. | FT-37.1 |
| FT-37.3 | fix | Land the rule as FT-37.2 measured it, as H-164 decides, with `docs/features/content-and-text.md` and ruling 14's record of anything it reads worse; the `25٪` line leaves ROADMAP's Bugs. | `crates/tinker-pdf/src/text_order.rs`, `crates/tinker-pdf-shape/src/bidi.rs`, `crates/tinker-pdf/tests/text_logical_order.rs`, `docs/features/content-and-text.md`, `docs/rulings.md`, `docs/ROADMAP.md` | `text_logical_order.rs`'s `a_paragraphs_second_line_opening_with_a_number_and_its_sign_reads_as_its_paragraph` (two lines of one paragraph, the second opening with `25٪`, read as the paragraph resolves it, on a page with no `/ActualText`), with the guards `two_columns_side_by_side_are_two_paragraphs`, `a_heading_and_the_text_after_it_are_two_paragraphs` and `an_indented_line_starts_a_paragraph`; `bidi.rs`'s `an_empty_context_is_todays_reading`; the `25٪` line of `a_line_drawn_under_a_transform_is_read_back_on_the_page_it_is_drawn_on` conserving and reading whole in both builds. | FT-37.2, H-164 |
