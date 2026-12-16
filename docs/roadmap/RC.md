# Capability tier — rendering and colour

[The roadmap](../ROADMAP.md) says how a step is worked and what comes next.

Parity here means every rendering intent, overprint and separations, every
output colour model and depth, every device-dependent graphics-state key
honoured, every render control a host reaches for, and colour management
complete enough to convert documents (ED-06b) and to write PDF/X (SD-11).

## RC-01 — Rendering intents

**Rendering intents**: perceptual, saturation, relative and absolute colorimetric through `ri`, an image's `/Intent` and ExtGState `/RI`, from every ICC table that carries them

**Exit criterion.** per intent, a profile pair whose transform is recomputed in the test from ICC.1's equations (absolute colorimetric's white-point scaling in closed form) agrees with the rendered samples; fixtures and twins per operator path

**Doc:** [design/icc.md](../design/icc.md) (amend) · **Depends on:** K-01

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-01.8b | measure | The wall-clock figure RC-01.8a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where RC-01.8a's exit names one, and committed as ruling 16 says. *Note:* Split from RC-01.8 by the owner's timing choice; RC-01.8a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure RC-01.8a's exit names is committed and `cargo xtask baseline` holds it. | RC-01.8a, MS-04.10 |
| RC-01.9b | measure | Count the corpus profiles RC-01.9 moved: run `icc_census.rs`'s `census_of_the_corpus_icc_profiles` locally over the fetched corpora (ruling 15) and read the count it prints of the profiles carrying a matrix/TRC or grey model beside `A2B*` tables, which ICC.1:2010 8.10.2 converts through their tables first, by the `A2B*` tags they carry and by class, version, spaces and model; commit the count as the census's `CARRYING_A_MODEL_AND_TABLES`, asserted as `STREAMS` is, the lock file's population, and the figures in the commit message (ruling 16). *Note:* Split from RC-01.9 by the owner's timing choice; RC-01.9 lands the count unrun. The pages those profiles paint render through their tables (ruling 23's RC-01.9 row). | `crates/tinker-pdf/tests/icc_census.rs` | The local run prints `icc-census: RAN` and the count, recorded here; the committed constant holds it. | RC-01.9, MS-11 |

## RC-02 — Black-point compensation

**Black-point compensation**: ExtGState `/UseBlackPtComp` and a render option, by the published BPC algorithm (ISO 18619)

**Exit criterion.** the algorithm's black-point estimate and scaling recomputed in the test agree with the transform for three profile shapes (matrix/TRC, LUT, v4 `mAB `)

**Doc:** [design/icc.md](../design/icc.md) · **Depends on:** RC-01, H-102 (the standard)

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-02.1 | design | Add a black-point compensation section to `docs/design/icc.md`: ISO 18619's source black-point estimate per profile class and intent and its scaling, the engine's sRGB output's black, where the scaling sits in each compiled shape (a matrix/TRC or grey transform's fixed-point matrix with an offset, the connection-space value a lookup table gives, through XYZ for a Lab one), `/UseBlackPtComp`'s values against a `RenderOptions` switch, and the transform caches keyed by compensation. *Note:* ISO 18619 is H-102's purchase and `/UseBlackPtComp` is a PDF 2.0 key (SD-18 lists it; H-95 obtains ISO 32000-2), so both are read, never recalled: what later steps expect of either, RC-02.3's inverse table included, is RC-02.1's to confirm or correct. Follows RC-01, whose conversion parameter this extends and whose section of the same doc it builds on. | `docs/design/icc.md` | The section exists, transcribed from ISO 18619 and from ISO 32000-2's `/UseBlackPtComp` entry: per profile class and intent, which tables the estimate reads, naming any inverse (`B2A*`) table, which no code reads today; the scaling's closed form; the key's values and their precedence over the switch, whose default leaves today's output unchanged; and RC-02.2 to RC-02.5's exit tests over a matrix/TRC, an `mft2` and a v4 `mAB ` fixture. | RC-01.4, RC-01.7, H-102, H-95 |
| RC-02.2 | build | In `tinker-pdf-color`, black-point compensation as a compile parameter beside the intent: the source black point estimated as RC-02.1 transcribes for every profile whose estimate reads its forward tables alone, the exit's three shapes among them, and the scaling to the output's black applied to the connection-space value every model gives, folded into the matrix with an offset for matrix/TRC and grey, and after the grid for `mft1`, `mft2` and `mAB ` tables. *Note:* Per-pixel evaluation stays as integer as it is today and `cargo xtask libm` passes (ruling 4). The fuzz target compiles every intent with and without compensation. | `crates/tinker-pdf-color/src/icc.rs`, `crates/tinker-pdf-color/src/lib.rs`, `fuzz/fuzz_targets/icc_profile.rs` | `icc.rs` unit test `black_point_compensation_agrees_with_the_algorithm` (new): for a matrix/TRC profile whose curves start above zero, an `mft2` and a v4 `mAB ` profile of classes RC-02.1 estimates from forward tables, the black point and the compensated sRGB recomputed in the test from ISO 18619's equations equal the transform's; with compensation off each transform is RC-01's; a black already at the output's is left unscaled. | RC-02.1 |
| RC-02.3 | build | The source black point of an output-class (`prtr`) profile, 316 of the corpus's profiles (`docs/design/icc.md`), estimated as RC-02.1 transcribes ISO 18619 for that class and intent, through the inverse (`B2A*`) tables RC-20's output direction reads where the estimate goes through one, and compensated by RC-02.2's scaling. *Note:* RC-20 is here because a `B2A*` table is read only by RC-20's output direction (`icc::Output`, `crates/tinker-pdf-color/src/icc/output.rs`) and RC-02.1 is expected to find the printer-class estimate going through one; if its reading of ISO 18619 says otherwise, this step needs RC-02.2 alone. | `crates/tinker-pdf-color/src/icc.rs`, `fuzz/corpus/icc_profile/prtr-a2b-b2a.icc` (new) | `icc.rs` unit test `an_output_class_black_point_agrees_with_the_algorithm` (new): a CMYK `prtr` profile carrying `A2B*` and `B2A*` tables has the black point and compensated sRGB the test recomputes by the procedure RC-02.1 transcribes; a profile missing a table the estimate needs is compensated as RC-02.1 states, never panicking; `write_the_fuzz_seeds` adds the seed. | RC-02.2, RC-20.2, RC-20.13, RC-20.14 |
| RC-02.4 | build | `/UseBlackPtComp`, stored by K-01, and a `RenderOptions` switch select the compensated transform, by RC-02.1's precedence, at every conversion RC-01 wired: the facade's flat colours and images, with its transform and decoded-image caches keyed by compensation, and the renderer's shadings and meshes, told the switch by the facade. *Note:* With the switch at its default and no key, every page renders as it does after RC-01. The fingerprint page sets the key in the document, so `determinism.rs` hashes it under default options. | `crates/tinker-pdf/src/lib.rs`, `crates/tinker-pdf/src/resources.rs`, `crates/tinker-pdf-render/src/lib.rs`, `crates/tinker-pdf/tests/black_point_compensation.rs` (new), `crates/tinker-pdf/tests/determinism.rs`, `docs/features/rendering.md`, `docs/features/determinism.md` | `black_point_compensation.rs` (new) `the_key_and_the_switch_compensate_as_designed`: a fill, a glyph, an image and a shading in each of the three shapes' spaces render the compensated sRGB the test computes under each `/UseBlackPtComp` value and switch setting, by RC-02.1's precedence; twins: the key set by `gs` and the switch giving the same compensation render byte-identical; both builds; a page carrying the key joins `determinism.rs`'s fingerprints on four targets. | RC-02.2, K-01.2, MS-11 |
| RC-02.5 | measure | Bring black-point compensation's speed row into MS-04's benchmark set: `render an ICC page with black-point compensation at 150 dpi`, RC-01's intent page drawn with the switch on. *Note:* The figure is timed by a local `cargo bench` run on the named machine. | `crates/tinker-pdf/benches/render.rs`, `crates/tinker-pdf/benches/baseline.json` | The operation runs in a local `cargo bench` run, recorded here, and its figure is committed as MS-04's set records one; `cargo xtask baseline` passes naming it. | RC-02.4, MS-04 |

## RC-03 — Overprint simulation

**Overprint simulation**: `/OP`, `/op`, `/OPM` honoured on a CMYK-plus-spot composite and then converted to the output space

**Exit criterion.** closed-form fixtures from 11.7.4's rules (each OPM case over each colour-space kind) with twins; a page render agrees with the composite computed in the test; the visual suite pages are H-81

**Doc:** [design/overprint-separations.md](../design/overprint-separations.md) · **Depends on:** K-01, RC-04

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-03.9b | measure | The wall-clock figure of `render/render an overprinted CMYK-plus-spot page at 150 dpi`, taken in the timing phase on the named machine with nothing else running (ruling 15) by MS-04.10's fifteen runs, and committed as ruling 16 says. *Note:* Split from RC-03.9 by the owner's timing choice; RC-03.9a landed the operation unmeasured, drawing RC-03.8's `overprint` page with the switch on. The tier sets no target for it: a target is the owner's (H-77). | `crates/tinker-pdf/benches/baseline.json` | The figure is committed and `cargo xtask baseline` holds it. | RC-03.9a, MS-04.10 |

## RC-04 — Separations and N-channel rendering

**Separations and N-channel rendering**: CMYK plus up to 64 spot plates per page, per-plate behaviour (composite, spot, disabled), a page's spot-colorant inventory, and plates out as images (FO-03, FO-04)

**Exit criterion.** a page with N spots renders N+4 plates whose sums reproduce the composite computed in the test; the colorant inventory matches the resources walked; ≥ 64 plates supported

**Doc:** [design/overprint-separations.md](../design/overprint-separations.md) · **Depends on:** K-01

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-04.17b | measure | The two separations rows' wall-clock figures, `render/the separations fixture's plates at 150 dpi` and `render/the 64-spot page's 68 plates at 72 dpi`, taken in the timing phase on the named machine with nothing else running (ruling 15) by MS-04.10's fifteen runs, and committed as ruling 16 says. *Note:* Split from RC-04.17 by the owner's timing choice; RC-04.17a landed the operations unmeasured. The tier sets no target for them: a target is the owner's (H-77). | `crates/tinker-pdf/benches/baseline.json` | Both figures are committed and `cargo xtask baseline` holds them. | RC-04.17a, MS-04.10 |

## RC-05 — Soft proofing

**Soft proofing**: render through a caller profile or the document's output intent and back to the display space

**Exit criterion.** proof transform composed and recomputed in the test agrees with the rendered samples

**Doc:** [design/icc.md](../design/icc.md) · **Depends on:** RC-01

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-05.6b | measure | The wall-clock figures of `render/a page of mixed fills and an image at 150 dpi` and `render/the mixed page proofed through a LUT CMYK profile at 150 dpi`, taken in the timing phase on the named machine with nothing else running (ruling 15) by MS-04.10's fifteen runs, committed as ruling 16 says and recorded side by side in `docs/verification.md`, the proofed page's held to MS-04's 20 to 300 ms window. *Note:* Split from RC-05.6 by the owner's timing choice; RC-05.6a landed the operations unmeasured. No target is invented for them: a target is the owner's (H-77). | `crates/tinker-pdf/benches/baseline.json`, `docs/verification.md` | Both figures are committed and recorded, and `cargo xtask baseline` holds them. | RC-05.6a, MS-04.10 |

## RC-06 — More output pixel models

**More output pixel models**: BGR/BGRA, any ICC destination profile, 1-bit monochrome with deterministic halftoning (ordered dither and error diffusion)

**Exit criterion.** each format's bytes equal the conversion of the `Rgba8` render computed in the test; halftone fingerprints on all four targets

**Doc:** [design/output-pixel-models.md](../design/output-pixel-models.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-06.7b | measure | The wall-clock figures of `render/the text-and-image page at 150 dpi`, `render/the text-and-image page as Bgra8 at 150 dpi`, `render/the text-and-image page to a LUT CMYK destination at 150 dpi`, `render/the text-and-image page at 300 dpi`, `render/the text-and-image page to 1 bit by ordered dither at 300 dpi` and `render/the text-and-image page to 1 bit by error diffusion at 300 dpi`, taken in the timing phase on the named machine with nothing else running (ruling 15) by MS-04.10's fifteen runs, committed as ruling 16 says and recorded in `docs/verification.md`, each output model's beside the same page's `Rgba8` render, and each held to MS-04's 20 to 300 ms window. *Note:* Split from RC-06.7 by the owner's timing choice; RC-06.7a landed the operations unmeasured. No target is invented for them: a target is the owner's (H-77). | `crates/tinker-pdf/benches/baseline.json`, `docs/verification.md` | The six figures are committed and recorded, and `cargo xtask baseline` holds them. | RC-06.7a, MS-04.10 |

## RC-07 — 16 bits per channel

**16 bits per channel** through compositing and output (16-bit PNG, TIFF and PSD via FO rows)

**Exit criterion.** a 16-bit pipeline whose top byte equals today's 8-bit render on every fingerprint fixture, and whose low byte is held by arithmetic fixtures; determinism on four targets

**Doc:** [design/sixteen-bit.md](../design/sixteen-bit.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-07.16b | measure | The wall-clock figures of `render/the text page at 150 dpi at 16 bits` and `render/the transparency fixture at 150 dpi at 16 bits`, taken in the timing phase on the named machine with nothing else running (ruling 15) by MS-04.10's fifteen runs, committed as ruling 16 says and recorded in `docs/verification.md`, each beside its 8-bit operation's figure (`render/the text page at 150 dpi`, `render/the transparency fixture at 150 dpi`), with those 8-bit operations' figures before RC-07's 16-bit path landed and after it. *Note:* Split from RC-07.16 by the owner's timing choice; RC-07.16a landed the operations unmeasured, the page and the fixture each drawn in the default format's 16-bit twin. No target is invented: a target is the owner's (H-77). | `crates/tinker-pdf/benches/baseline.json`, `docs/verification.md` | The two figures, and the 8-bit operations' before and after, are committed and recorded, and `cargo xtask baseline` holds them. | RC-07.16a, MS-04.10 |

## RC-08 — Device-dependent graphics state applied

**Device-dependent graphics state applied**: transfer functions `/TR` `/TR2`, halftones `/HT` (types 1, 5, 6, 10, 16) on bilevel and screened outputs, black generation and undercolour removal `/BG` `/BG2` `/UCR` `/UCR2`, flatness `/FL`, smoothness `/SM`, stroke adjustment `/SA`, text knockout `/TK`, alpha-is-shape `/AIS`

**Exit criterion.** per key a fixture with the effect computed in the test (a transfer curve, a threshold array's dot pattern, the 11.7.4.3 knockout case, AIS's shape/opacity split)

**Doc:** [design/device-dependent-state.md](../design/device-dependent-state.md) · **Depends on:** K-01, RC-06

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-08.12a | measure | The new paths' speed rows in MS-04's render group: a page under a type 1 halftone rendered to 1 bit at 150 dpi, and a page whose fills, images and shadings pass through four transfer functions, each beside the same page without the key. *Note:* No target is invented: the figures are recorded, and a target is the owner's (H-77). A page that sets no device-dependent key must cost what it cost before, which the render group's existing rows show. | `crates/tinker-pdf/benches/render.rs`, `crates/tinker-pdf/benches/baseline.json`, `docs/verification.md` | `cargo xtask baseline` holds the bench files and `baseline.json` to one list with the two operations in it (`xtask/src/bench.rs` `the_committed_baseline_agrees_with_the_tree`), and `cargo bench -p tinker-pdf` reports their times, recorded in `docs/verification.md`. | RC-08.2, RC-08.10, MS-04 |
| RC-08.12b | measure | The wall-clock figure RC-08.12a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where RC-08.12a's exit names one, and committed as ruling 16 says. *Note:* Split from RC-08.12 by the owner's timing choice; RC-08.12a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure RC-08.12a's exit names is committed and `cargo xtask baseline` holds it. | RC-08.12a, MS-04.10 |

## RC-09 — Bitmap toolbox

**Bitmap toolbox**: gamma, invert (also by luminance), tint, forced colours with fill-to-stroke for high contrast, grayscale, colour-count, unicolour and monochrome tests, scale, subsample, convert

**Exit criterion.** each operation held to its closed form over a committed render

**Doc:** [design/bitmap-toolbox.md](../design/bitmap-toolbox.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-09.7b | measure | The wall-clock figure RC-09.7a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where RC-09.7a's exit names one, and committed as ruling 16 says. *Note:* Split from RC-09.7 by the owner's timing choice; RC-09.7a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure RC-09.7a's exit names is committed and `cargo xtask baseline` holds it. | RC-09.7a, MS-04.10 |

## RC-10 — LCD sub-pixel text and text contrast

**LCD sub-pixel text and text contrast**: RGB/BGR stripe rendering with a filter, a contrast control, kept integer for determinism

**Exit criterion.** stripe coverage equals three-times-horizontal coverage filtered in the test; fingerprints on four targets

**Doc:** [design/lcd-text.md](../design/lcd-text.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-10.4 | build | LCD text: `RenderOptions` gains a sub-pixel order (off, RGB, BGR), handed through `render_layer_with` to the `Renderer`, and `show_glyph` fills a glyph through stripe coverage and the stripe composite where the design allows — an opaque light page, `Normal`, no pattern — and in grey as today elsewhere; `Page::render`, `render_form`, `render_annotation` and `DisplayList::render` all honour it. *Note:* A stroked, clipping or Type 3 glyph and text in a group or pattern take the design's answer; `to_svg` and text extraction are untouched. If P-06's glyph cache has landed, the stripe order joins its key, so a cached grey mask is never composited as stripes. | `crates/tinker-pdf-render/src/lib.rs`, `crates/tinker-pdf/src/lib.rs`, `crates/tinker-pdf/tests/lcd_text.rs` (new), `crates/tinker-pdf/tests/render_regions.rs`, `docs/features/rendering.md` | `lcd_text.rs` (new) `stripe_coverage_equals_three_times_horizontal_coverage_filtered`: text in `render_support`'s synthetic face at 1x, 1.5x and 3x, RGB and BGR, has each channel's coverage equal to the glyph outlines the test places, filled by `fill` at three times the horizontal resolution and filtered in the test; off, every byte is unchanged; `render_regions.rs` (new) `an_lcd_text_tile_is_the_page_under_it`; both builds. | RC-10.3, RC-07.9, RC-03.3 |
| RC-10.5 | build | Text contrast: `RenderOptions` gains a contrast level whose curve, an integer table built once as the design states (through `tinker-pdf-math` where it needs a power), maps every glyph coverage, grey or stripe, before the clip multiplies in; the default level is the identity. *Note:* Coverage only: a constant alpha, a soft mask and the colour stay the document's, the boundary `RenderOptions::antialias` already draws. The table lives in the render crate, which `cargo xtask libm` binds (ruling 4). | `crates/tinker-pdf-render/src/lib.rs`, `crates/tinker-pdf/src/lib.rs`, `crates/tinker-pdf/tests/lcd_text.rs` (new), `docs/features/rendering.md` | `lcd_text.rs` (new) `contrast_maps_each_glyph_coverage_through_its_curve`: at three levels each glyph pixel's coverage is the curve of its uncontrasted coverage, computed in the test, in grey and in both stripe orders; fills, strokes and images move no byte; the default level moves none; both builds. | RC-10.4 |
| RC-10.6 | test | LCD text's fingerprints on every target: a page of text in the synthetic face rendered in RGB and BGR stripes, at the default contrast and one other, hashed as `determinism.rs` hashes a render and pinned, in a test entered in K-07's roster. *Note:* The face is the fixtures' own, so one hash serves both builds. A hash two targets disagree on is a determinism bug, never a table edit. `xtask/src/determinism.rs` is the roster K-07 creates. | `crates/tinker-pdf/tests/lcd_text.rs` (new), `xtask/src/determinism.rs` (new), `docs/features/determinism.md` | `lcd_text.rs` `lcd_text_is_stable_across_targets` (new) passes in the default and `bundled-fonts` builds under `cargo test` on Linux and Windows (CI runs it on every pull request) and under `--target wasm32-wasip1` locally, recorded here; `cargo xtask check` is green with the roster entry. | RC-10.5, K-07 |
| RC-10.7a | measure | LCD text's speed row: MS-04's text page with an embedded face at 150 dpi rendered with RGB stripes, beside the same page in grey, in the render group. *Note:* A stripe glyph fills three times the sub-pixels of a grey one; the figure is recorded, and a target for it is the owner's (H-77). | `crates/tinker-pdf/benches/render.rs`, `crates/tinker-pdf/benches/baseline.json`, `docs/verification.md` | `cargo xtask baseline` holds the bench files and `baseline.json` to one list with the operation in it (`xtask/src/bench.rs` `the_committed_baseline_agrees_with_the_tree`), and `cargo bench -p tinker-pdf` reports its time, recorded in `docs/verification.md`. | RC-10.4, MS-04 |
| RC-10.7b | measure | The wall-clock figure RC-10.7a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where RC-10.7a's exit names one, and committed as ruling 16 says. *Note:* Split from RC-10.7 by the owner's timing choice; RC-10.7a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure RC-10.7a's exit names is committed and `cargo xtask baseline` holds it. | RC-10.7a, MS-04.10 |

## RC-11 — Anti-aliasing levels

**Anti-aliasing levels**: 0–8 bits separately for graphics and text; centre-of-pixel and any-part-of-pixel rules for non-anti-aliased output; a minimum line width

**Exit criterion.** coverage at each level equals the 8-bit coverage quantised in the test; the two pixel rules held to analytic shapes; dropout-free hairlines at the minimum width

**Doc:** [design/anti-aliasing.md](../design/anti-aliasing.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-11.7b | measure | The wall-clock figure RC-11.7a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where RC-11.7a's exit names one, and committed as ruling 16 says. *Note:* Split from RC-11.7 by the owner's timing choice; RC-11.7a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure RC-11.7a's exit names is committed and `cargo xtask baseline` holds it. | RC-11.7a, MS-04.10 |

## RC-12 — Per-class render controls

**Per-class render controls**: text only, no text, cull paths, images, shadings or clips, force black text or vectors, skip image decoding for a layout-only pass, cull to rectangles; the hints "do not interpolate images" and "do not cache"

**Exit criterion.** each class culled leaves exactly the recorded events of the others (checked against `display_list`); with the no-interpolation hint an `/Interpolate` image draws as one without it, and with the no-cache hint the counted cache hits are zero

**Doc:** [design/render-controls.md](../design/render-controls.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-12.3 | build | `RenderOptions` gains the class controls and the forced-black switches (RC-12.1's names), and every render path draws through RC-12.2's filter: `render_layer_with` wraps the renderer for the page, its annotations, `render_form` and `render_annotation`; `DisplayList::render` wraps it for the replay; `TileRequest` carries the controls so a tiling cell's renderer is wrapped as the page's is. *Note:* Both builds, default and `--features bundled-fonts`, since text is drawn. `TileRequest` already carries `antialias` for the same reason. `the_default_is_unchanged` and the 19 render fingerprints stay as they are. If SU-12's coverage check has landed, the new fields are projected or named in `docs/features/bindings.md`'s refusal table in the same commit. | `crates/tinker-pdf/src/lib.rs`, `crates/tinker-pdf/src/display.rs`, `crates/tinker-pdf/src/annots.rs`, `crates/tinker-pdf/src/resources.rs`, `crates/tinker-pdf-render/src/lib.rs`, `crates/tinker-pdf/tests/render_options.rs`, `docs/features/rendering.md` | `display.rs`'s new unit test `a_culled_render_is_the_display_list_without_that_class`: for each class, preset and forced-black switch, over a page with text in an embedded face and a Type 3 font, an abutting image pair with a culled call between them, a clip, `sh`, a tiling cell holding every class and an annotation, the render equals byte for byte the page's display-list events, filtered as RC-12.2 filters them, replayed through `render_layer_with`; `render_options.rs` pins each control's fingerprint, entered in K-07's roster and held under `cargo test` on Linux and Windows (CI runs it on every pull request) and under `--target wasm32-wasip1` locally. | RC-12.2, K-07, RC-07.9, RC-10.4, RC-03.3 |
| RC-12.4 | build | Two image switches on `Renderer` and `RenderOptions`, carried into tiling cells by `TileRequest`: layout-only, under which `draw_image` asks `GlyphSource` for no decode (named or inline) and paints the image's unit square as RC-12.1 settles; and no-interpolation, under which every image is sampled as if its `/Interpolate` were false. *Note:* A layout-only render reports no `UnsupportedImage` or `DamagedImage` for an image it never decoded, which the facade test asserts over a refused codec and a damaged JPEG. A display-list replay under either switch equals the direct render under it. | `crates/tinker-pdf-render/src/lib.rs`, `crates/tinker-pdf/src/lib.rs`, `crates/tinker-pdf/src/resources.rs`, `crates/tinker-pdf/tests/images.rs`, `crates/tinker-pdf/tests/render_options.rs`, `docs/features/rendering.md` | `images.rs` `with_the_no_interpolation_hint_an_interpolated_image_draws_as_one_without_it` (new): `interpolate_reaches_the_sampler`'s `/Interpolate true` page and its inline twin, under the hint, equal the pages without the key byte for byte, and differ without the hint; the render crate's `a_layout_only_render_asks_for_no_decode` (new) counts zero `image` and `inline_image` calls through a counting `GlyphSource`, each placeholder covering the pixels the decoded draw covers; `render_options.rs` pins a layout-only render through K-07's roster. | RC-12.3, K-07 |
| RC-12.5 | build | Cull to rectangles: `RenderOptions` takes rectangles of the page's pixels, and the renderer skips the painting of every call (fill, stroke, glyph, image, `sh`) whose bounds in the page frame miss them all, after the call's image-run decision, so a skipped call still ends or joins a run as on the page; clips, `q`/`Q`, marked content, forms, groups and soft masks always run. *Note:* Ruling 5: bounds are the page frame's (`Bounds`), never the canvas's, so a tile and the page skip the same calls. A stroke's bounds are widened by its pen, a glyph's are its outline's box, an image's its unit square, `sh`'s the clip's. | `crates/tinker-pdf-render/src/lib.rs`, `crates/tinker-pdf/src/lib.rs`, `crates/tinker-pdf/tests/render_regions.rs`, `docs/features/rendering.md` | `render_regions.rs` `a_page_culled_to_rectangles_is_the_page_inside_them` (new): every region fixture, ruling 5's image-run shape included, culled to a lattice of rectangles at the seven scales equals the whole render byte for byte inside each rectangle, a mark wholly outside every rectangle is absent from it, and a tile culled to its own rectangle equals the tile; a display-list replay under the cull equals the direct render under it; in the default and `bundled-fonts` builds. | RC-12.4 |
| RC-12.6 | build | The no-cache hint on `RenderOptions`: a render that carries it neither reads nor fills the caches RC-12.1 names (decoded images, glyph outlines, ICC transforms, font programs), on a direct render and on a display-list replay, whose list keeps its caches as they were; the form-scope cache, which bounds the work of a page invoking one form many times, stays in force as RC-12.1 settles. *Note:* The hits are MS-01's tally; where it does not yet count one of these caches, this step adds it. A cache P-16 adds later honours the same hint. Both builds, since the page draws glyphs. | `crates/tinker-pdf/src/resources.rs`, `crates/tinker-pdf/src/lib.rs`, `crates/tinker-pdf/src/display.rs`, `crates/tinker-pdf/tests/display_list.rs`, `docs/features/rendering.md` | `display_list.rs` `with_the_no_cache_hint_no_cache_is_hit` (new): a page drawing one image four times, one glyph forty times and one ICC-based space twice, rendered directly and from a display list with the hint, counts zero cache hits in `Bitmap::stats()` where the same renders without it count hits, and both give the pixels and warnings of the render without the hint. | RC-12.5, MS-01.8 |
| RC-12.7a | measure | The controls' speed rows in MS-04's render group: a layout-only render of the JPEG page at 300 dpi, and the 300-dpi text page culled to one 256-pixel rectangle, each paired with the planning baseline's whole render of the same page. *Note:* Head-side operations sized 20-300 ms, as MS-04 requires. The row gives no target and none is invented here: the measured figures are recorded, and a target for them is the owner's (H-77). | `crates/tinker-pdf/benches`, `crates/tinker-pdf/benches/baseline.json`, `docs/verification.md` | `cargo xtask baseline` holds the bench file and `baseline.json` to one list with the two operations in it (`xtask/src/bench.rs` `the_committed_baseline_agrees_with_the_tree`), and their first paired ratios against the planning baseline, taken by a local MS-02 paired run, are recorded in `docs/verification.md`. | RC-12.4, RC-12.5, MS-02, MS-04 |
| RC-12.7b | measure | The wall-clock figure RC-12.7a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where RC-12.7a's exit names one, and committed as ruling 16 says. *Note:* Split from RC-12.7 by the owner's timing choice; RC-12.7a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure RC-12.7a's exit names is committed and `cargo xtask baseline` holds it. | RC-12.7a, MS-04.10 |

## RC-15 — Resumable progressive rendering

**Resumable progressive rendering** with progress reporting: start, pause co-operatively on a budget, continue from where it stopped, present the partial result

**Exit criterion.** a render paused at every k-th event and resumed is byte-identical to an uninterrupted render, for every fingerprint fixture

**Doc:** [design/progressive-render.md](../design/progressive-render.md) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-15.4 | build | Progressive rendering on the facade: a `DisplayList` (and a `Page`, through its list) starts a render that owns its resources and a `Renderer` over them (a constructor taking the page scope as an `Arc`, the `Scope::Owned` the renderer already keeps for pushed scopes), steps it on a budget of events through RC-15.2's cursor, reports progress as events done of the list's total, hands back RC-15.3's partial result, and finishes through the same end of `render_layer_with` a direct render takes. *Note:* `render_layer_with` is split into its beginning and its end so a direct render, a replay and a progressive render share one pipeline (ruling 5). Both builds, since the fixtures draw text. If SU-12's coverage check has landed, the new API is projected or named in `docs/features/bindings.md`'s refusal table. | `crates/tinker-pdf/src/display.rs`, `crates/tinker-pdf/src/lib.rs`, `crates/tinker-pdf-render/src/lib.rs`, `crates/tinker-pdf/tests/determinism.rs`, `docs/features/rendering.md` | `determinism.rs` `a_render_paused_every_k_events_is_the_direct_render` (new): every fingerprint fixture, with budgets of 1, 2, 3, 7 and 64 events and a partial result taken at every pause, finishes byte-identical to the direct render in pixels, size, format and warnings, with and without annotations, each step advancing its progress by exactly the budget until the last reaches the list's length, and a list that is not retained finishes in one step; entered in K-07's roster and held under `cargo test` on Linux and Windows (CI runs it on every pull request) and under `--target wasm32-wasip1` locally. | RC-15.2, RC-15.3, K-07, RC-12.3 |
| RC-15.5a | measure | The progressive render's speed row in MS-04's render group: the 150-dpi text page drawn from its display list in budgets of 256 events with a partial result at every pause, paired with the planning baseline's direct render of the same page. *Note:* Sized 20-300 ms on the head side, as MS-04 requires. The row gives no target for the cost of pausing, so the figure is recorded and a target is the owner's (H-77). | `crates/tinker-pdf/benches`, `crates/tinker-pdf/benches/baseline.json`, `docs/verification.md` | `cargo xtask baseline` holds the bench file and `baseline.json` to one list with the operation in it (`xtask/src/bench.rs` `the_committed_baseline_agrees_with_the_tree`), and its first paired ratio against the planning baseline, taken by a local MS-02 paired run, is recorded in `docs/verification.md`. | RC-15.4, MS-02, MS-04 |
| RC-15.5b | measure | The wall-clock figure RC-15.5a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where RC-15.5a's exit names one, and committed as ruling 16 says. *Note:* Split from RC-15.5 by the owner's timing choice; RC-15.5a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure RC-15.5a's exit names is committed and `cargo xtask baseline` holds it. | RC-15.5a, MS-04.10 |

## RC-16 — Banded rendering into streaming writers

**Banded rendering into streaming writers**, so a page of any size renders in bounded memory

**Exit criterion.** a 300-dpi page rendered in bands to PNG (FO-05) and to PNM (FO-01) equals the whole-page file byte for byte, with peak memory ≤ one band plus writer state (MS-05)

**Doc:** [design/banded-output.md](../design/banded-output.md) · **Depends on:** P-04

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-16.3 | build | `Page` renders in bands into a sink: each band a region of the page (ruling 5), drawn as RC-16.1 settles and handed over as soon as it is drawn, with the conversions `to_png` applies (premultiplied colour straightened, ink and Lab as RGBA) done per band; a PNG sink over RC-16.2's writer writes the file as the bands arrive. *Note:* Both builds, since the text page draws glyphs. A banded render that drew the whole page and then cut it would pass this byte test; RC-16.6's memory band is the guard that the bands are real. If SU-12's coverage check has landed, the new API is projected or named in `docs/features/bindings.md`'s refusal table. | `crates/tinker-pdf/src/lib.rs`, `crates/tinker-pdf/src/display.rs`, `crates/tinker-pdf/tests/region_support/mod.rs`, `crates/tinker-pdf/tests/banded_output.rs` (new), `crates/tinker-pdf/tests/determinism.rs`, `docs/features/rendering.md` | `banded_output.rs` (new) `a_page_rendered_in_bands_to_png_is_the_whole_page_png`: every region fixture (`region_support`'s, which `render_regions.rs` and `guards.rs` already share), at 300 dpi and at `render_regions.rs`'s seven scales, in each page format with transparent and premultiplied output, at band heights 1, 37, 256 and the page's, equals `page.render(&options).to_png()` byte for byte, the sink receiving each band once and in order; `determinism.rs` pins one fixture's banded PNG hash, entered in K-07's roster and held under `cargo test` on Linux and Windows (CI runs it on every pull request) and under `--target wasm32-wasip1` locally. | RC-16.2, K-07.1, RC-07.9 |
| RC-16.4 | build | FO-01's Netpbm writer takes rows in bands as RC-16.2's PNG writer does: its header first, each band's samples after it, and the halftone of PBM and PKM carrying its state from band to band (an error diffusion's carried error, an ordered dither's phase taken in the page frame), so RC-16.3's banded render writes Netpbm through the same sink. *Note:* Whichever module FO-01 puts its writer in is the one this step edits; the banded form changes no byte of the whole-page file. Both builds. | `crates/tinker-pdf/src/lib.rs`, `crates/tinker-pdf/tests/banded_output.rs` (new), `docs/features/rendering.md` | `banded_output.rs` `a_page_rendered_in_bands_to_netpbm_is_the_whole_page_file` (new): every Netpbm kind FO-01 writes, of each region fixture at 300 dpi in band heights 1, 37 and 256, equals the whole-page file byte for byte. | RC-16.3, FO-01 |
| RC-16.5 | build | A banded render is held to its bands and not to `MAX_PAGE_PIXELS`: it renders at the asked scale whatever the page's area, up to PNG's 2^31-1 pixels a side, each band a region of the unclamped page through the one pipeline (a switch `Page::scales` honours for banded output only, as RC-16.1 settles); `Page::render`, regions and `Page::pixel_size` keep the clamp. *Note:* `Page::render` keeps the clamp, so no page that renders today renders differently; only the banded path leaves it, and its time is the caller's to spend, which RC-16.1's risks name. | `crates/tinker-pdf/src/lib.rs`, `crates/tinker-pdf/tests/banded_output.rs` (new), `docs/features/rendering.md` | `banded_output.rs` `a_page_past_the_pixel_cap_renders_in_bands_at_the_asked_scale` (new): a page of pixel-aligned rectangles at a scale whose area passes `MAX_PAGE_PIXELS` writes a PNG header of the asked size and no `PageScaledDown`, every band's rows equal to the values computed in the test from the rectangles, through a sink that checks each band and keeps none; a page under the cap is unchanged. | RC-16.3 |
| RC-16.6a | measure | The banded output's numbers: MS-05's probe gains its 300-dpi page in 256-row bands to PNG and to Netpbm, and the page past the cap in bands to PNG, each held to a committed band at or under one band's bytes plus RC-16.1's writer state, over the probe's open-only baseline; MS-04's render group gains the 300-dpi text page in 256-row bands to PNG, paired with the planning baseline's whole-page render and `to_png`. *Note:* A band set at a measured figure, never an invented one; the bound it must sit under is the row's (one band plus writer state). A peak over the bound is a finding against RC-16.3, not a wider band. | `crates/tinker-pdf/benches`, `crates/tinker-pdf/benches/baseline.json`, `docs/verification.md`, `docs/features/rendering.md` | MS-05's peak-memory test holds each case at its band on linux, with its figure and the bound it sits under recorded in `docs/verification.md`; `xtask/src/bench.rs` `the_committed_baseline_agrees_with_the_tree` holds the new operation, and its first paired ratio against the planning baseline, taken by a local MS-02 paired run, is recorded there. | RC-16.3, RC-16.4, RC-16.5, MS-05, MS-04, MS-02 |
| RC-16.6b | measure | The wall-clock figure RC-16.6a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where RC-16.6a's exit names one, and committed as ruling 16 says. *Note:* Split from RC-16.6 by the owner's timing choice; RC-16.6a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure RC-16.6a's exit names is committed and `cargo xtask baseline` holds it. | RC-16.6a, MS-04.10 |

## RC-17 — Page analysis

**Page analysis**: colour-or-gray detection with thresholds, the bounding box of all marks, "uses transparency" and "uses overprint", per-render statistics

**Exit criterion.** each answer held to fixtures with a known answer, and to the recorded events for the bounding box

**Doc:** [design/page-analysis.md](../design/page-analysis.md) · **Depends on:** MS-01

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-17.6b | measure | The wall-clock figure RC-17.6a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where RC-17.6a's exit names one, and committed as ruling 16 says. *Note:* Split from RC-17.6 by the owner's timing choice; RC-17.6a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure RC-17.6a's exit names is committed and `cargo xtask baseline` holds it. | RC-17.6a, MS-04.10 |

## RC-18 — A serialisable drawing-command stream for hosts

**A serialisable drawing-command stream for hosts**: paths, glyph runs with font references, images, clips, groups and blends in a versioned binary form that bindings replay to their platform's 2D canvas, and custom devices written in a binding

**Exit criterion.** the stream replayed through the engine's own rasteriser is byte-identical to a direct render for every fingerprint fixture; the format round-trips through each binding

**Doc:** [design/command-stream.md](../design/command-stream.md) · **Depends on:** SU-12

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-18.10b | measure | The two command stream rows' first paired ratios against the planning baseline, `render/write the 150-dpi text page's command stream` and `render/the text page at 150 dpi from its parsed command stream`, each against the baseline's `the text page at 150 dpi` in its place, taken in the timing phase by a local MS-02 paired run on the named machine with nothing else running (ruling 15), and committed as ruling 16 says. *Note:* Split from RC-18.10 by the owner's timing choice; RC-18.10a landed the operations unmeasured. The row gives no target, so the figures are recorded and a target is the owner's (H-77). | `crates/tinker-pdf/benches/baseline.json` | Both figures are committed and `cargo xtask baseline` holds them. | RC-18.10a, MS-04.10 |

## RC-20 — ICC engine completion

**ICC engine completion**: v4 in both directions (`B2A*`, `mBA `) for output, named-colour tags, device links, gamut tags, and reading v5 (iccMAX) profiles

**Exit criterion.** each tag type held to a fixture whose transform is recomputed in the test; the corpus compile count ratcheted toward 3 235

**Doc:** [design/icc.md](../design/icc.md) (amend) · **Depends on:** —

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-20.15b | measure | The wall-clock figure RC-20.15a's exit names, taken in the timing phase on the named machine with nothing else running (ruling 15): by MS-04.10's fifteen runs, or by the paired run where RC-20.15a's exit names one, and committed as ruling 16 says. *Note:* Split from RC-20.15 by the owner's timing choice; RC-20.15a lands the operation unmeasured. | `crates/tinker-pdf/benches/baseline.json` | The figure RC-20.15a's exit names is committed and `cargo xtask baseline` holds it. | RC-20.15a, MS-04.10 |
| RC-20.16 | measure | Ratchet the corpus figure: run the censuses locally over the fetched corpora after RC-20.12, read `icc-reality`'s compile count and refused shapes and the census lines RC-20.2 added, raise `COMPILED` and narrow `REFUSED_SHAPES` to them, enter `MAX_DEVICE_CHANNELS`'s `bounds_ledger.rs` row with the most channels a corpus `B2A*` table gives as its document figure and RC-20.5's `a_b2a_table_is_read_as_the_connection_space_in` as its firing test, and quote the figures, with what each remaining refusal is, in `design/icc.md` and `features/rendering.md`. *Note:* A count that fell is a regression to find, never a floor to lower. The figures are copied into the commit. | `crates/tinker-pdf/tests/icc_census.rs`, `crates/tinker-pdf/tests/bounds_ledger.rs`, `docs/design/icc.md`, `docs/features/rendering.md` | The local run passes the censuses with the raised floor, recorded here; `features/rendering.md`'s '3 229 compile' paragraph and its refusal-table row for self-contradicting profiles carry the run's figures and date; `bounds_ledger.rs`'s `MAX_DEVICE_CHANNELS` row passes `every_bound_can_fire` and `every_bound_names_a_test_that_exists`. | RC-20.2, RC-20.12, MS-11 |

## RC-21 — A tile byte-equal to the page when an image run's overlap falls outside it

**A tile byte-equal to the page when an image run's overlap falls outside it**

**Exit criterion.** whether a draw joins a run is decided in the page's frame without a tile paying the page's image work, and that pin becomes a byte-equality assertion

**Doc:** [design/image-edges.md](../design/image-edges.md) · **Depends on:** H-15 (the speed/exactness trade)

| Step | Kind | What | Where | Exit | Depends on |
| --- | --- | --- | --- | --- | --- |
| RC-21.4 | fix | Land the mechanism H-15 takes, as RC-21.3 priced it: whether a draw joins the run is answered in the page's frame (`ImageRun` holding what that mechanism needs of the members outside the canvas, `run_would_overlap` answering for the page), so every shape of RC-21.2's class tiles byte-equal; the shapes join `fixtures()`, the pins become byte-equality assertions, and ruling 5's open exception is closed. *Note:* Blocked by H-15: until the owner takes a mechanism, the pins stand (its default); the whole-page one does not meet this row's exit, which forbids a tile the page's image work. A whole-page render is unchanged by construction, its canvas being its frame, so a moved `determinism.rs` fingerprint is a finding. The probe is re-run on the landed code and its rows replace the shadow's in `crates/tinker-pdf-render/data/run_prices.tsv`, the table `image-edges.md` names (ruling 16). `render_tile`'s exclusion of a page that may draw two images is deleted in the same commit, with the sentences of `docs/design/structured-fuzzing.md` and `fuzz/README.md` that describe it. | `crates/tinker-pdf-render/src/lib.rs`, `crates/tinker-pdf-raster/src/image.rs`, `crates/tinker-pdf/tests/render_regions.rs`, `docs/rulings.md`, `docs/features/rendering.md`, `docs/design/image-edges.md`, `crates/tinker-pdf-render/data/run_prices.tsv`, `fuzz/fuzz_targets/render_tile.rs` | The class, joined to `fixtures()`, passes `every_tile_is_byte_equal_to_the_page_under_it`, the scale and one-pixel lattices and `a_display_list_tiles_as_the_page_does` in the default and `--features bundled-fonts` builds, failing on the code before; `an_image_run_that_overlaps_only_outside_a_tile_tiles_as_the_page_does` (the pin, renamed) asserts equality; `tinker-pdf-render` `a_tile_reads_only_the_bands_its_runs_meet` (new) bounds a tile's counted reads by RC-21.1's bands. | RC-21.3, H-15 |
| RC-21.5 | measure | Hold the price H-15 accepted on every pull request: MS-04's render group gains 'a 300-dpi page of abutting image strips in four bands' beside its 'one 300-dpi page in four bands', so MS-02's paired gate fails a change that makes a tile pay more than RC-21.4 does. *Note:* The row lands in the render group's file under the name above. | `crates/tinker-pdf/benches/render.rs`, `crates/tinker-pdf/benches/baseline.json` | The operation is in the benchmark set, its page generated in the bench and sized 20–300 ms; `cargo xtask baseline` holds the bench file and `baseline.json` to one list; a local MS-02 paired run is green at the change that adds it, recorded here. | RC-21.4, MS-04, MS-02 |
