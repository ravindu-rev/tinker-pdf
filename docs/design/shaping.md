# Text shaping

Every place this engine *produces* text — a `DocumentBuilder` page, a
form-fill appearance stream, an EPUB paginated into a book — sets Arabic,
Indic and ligature-dependent scripts the way a reader of those scripts
expects, through a leaf crate that takes face bytes and a paragraph of text
and returns positioned glyph runs, bit-identically on every target. Shaping
covers the producing half of the engine only.

## Scope

- **Where shaping applies.** PDF content streams position pre-shaped
  glyphs, and `crates/tinker-pdf-layout/src/metrics.rs` states "No kerning
  and no shaping" on the `Metrics` trait by design. That reasoning holds for
  rendering existing PDFs — the producer positioned every glyph, and
  re-shaping them would be wrong — and fails wherever *this engine is the
  producer*: `DocumentBuilder` text, the appearance streams
  `text_appearance` builds in `crates/tinker-pdf-cos/src/fill.rs`, and EPUB
  layout, where `Metrics::advance` is per character and a sum over a run.
  The Universal Shaping Engine's remainder is [ROADMAP](../ROADMAP.md) row
  FT-08.
- **A leaf crate, `tinker-pdf-shape`**, under ruling 8
  ([rulings.md](../rulings.md)): face bytes and plain text in, positioned
  glyph runs out; no COS types, no PDF or CSS vocabulary in its API.
- **OpenType Layout** (ISO/IEC 14496-22): `GDEF`, `GSUB` lookup types 1–8,
  `GPOS` lookup types 1–9, coverage and class-definition tables, extension
  and chaining-context lookups, feature and script lists.
- **UAX #9** bidirectional algorithm: paragraph-level embedding-level
  resolution in the crate; per-line reordering (the L rules) exposed as a
  pure function layout calls after line breaking, since only layout knows
  where lines end.
- **Script itemization** (UAX #24 `Scripts.txt`) and the mandatory feature
  set per script: `ccmp`/`liga`/`kern`/`mark`/`mkmk` for the default
  shaper; joining forms (`isol`/`init`/`medi`/`fina`), `rlig` and cursive
  attachment for Arabic-script text; the Universal Shaping Engine's
  cluster model for Indic and Southeast Asian scripts.
- **Consumers**: `tinker-pdf-layout` (a `Shaper` seam beside the `Metrics`
  trait), `DocumentBuilder::glyph_run` (`crates/tinker-pdf-cos/src/build.rs`,
  which takes caller-positioned glyphs and a `Glyph` that pairs a glyph
  index with the text it stands for — the ligature-to-`/ToUnicode` case is
  documented on that type), and `fill.rs` form appearances.
- **Determinism as a contract** (ruling 4): all shaping arithmetic in
  integer font design units — `FWORD`s in, `i32` positions out — so output
  is bit-identical across linux, windows, macos and wasm with no float in
  the crate at all.
- **Plans and coverage indexes, kept per face** (tier P's P-26): the lookups
  each stage resolves, and for each lookup the glyphs its subtables'
  coverage holds, built once per face and feature set and kept beside the
  face's bytes, so a paragraph pays for its table walks once rather than
  once per run and per glyph — *Lookup plans and coverage indexes* below.
- **Variation-aware shaping** (FT-07a): a variable face shaped at an
  instance — the normalised coordinates FT-05 draws it at — its
  `FeatureVariations` selecting feature tables in `GSUB` and `GPOS`, `rvrn`
  run first, `GDEF`'s item variation store moving value records, anchors and
  ligature carets, and its runs' advances and columns' metrics the
  instance's — *Variation-aware shaping* below.
- **Vertical shaping** (FT-07b): a top-to-bottom direction; each character's
  orientation by UAX #50's `Vertical_Orientation` in the itemizer; the
  vertical feature plan for an upright run; vertical metrics from `vhea`,
  `vmtx` and `VORG`; a sideways run — Mongolian among them — shaped along a
  line and marked for rotation; `GPOS` down a column; and a form field's
  column moved onto that plan — *Vertical shaping* below.
- **Graphite shaping** (FT-07d): a face whose only layout tables are a
  Graphite description, shaped by its own passes — its glyph attributes,
  features and languages, the rules its finite-state machines find, the stack
  machine, positioning, collision avoidance and justification — *Graphite
  shaping* below.
- **Justification** (FT-07e): `JSTF`'s priorities, kashida and a Graphite
  face's justification levels applied to a run by a justify call in integer
  font units, chosen by CSS Text 3's `text-justify`, offered a line's slack by
  layout and drawn as measured — *Justification* below.
- **Person-written expectations** (FT-09): the case format a reader of a
  script writes by hand, the provenance it carries, the bar it is wired into,
  how a script leaves the shaped-and-unverified list, and the rules of the
  two mechanisms refused until a case exists — *Person-written expectations*
  below.

## Non-goals

- **Shaping while rendering existing PDFs.** `TJ` arrays are honored as
  written. Nothing in `tinker-pdf-render` calls this crate. Reordering is not
  shaping: ruling 14 puts an extracted right-to-left line into logical order
  with this crate's UAX #9 (`bidi::logical_order`), called from the facade,
  so `tinker-pdf-content` has no edge here and no glyph is re-shaped.
- **AAT (`morx`) tables.** OpenType Layout only; a face carrying only
  `morx` shapes as if unshaped. [ROADMAP](../ROADMAP.md) row FT-07c, whose
  design is the *AAT shaping* section below.
- **Laying a line out vertically.** `writing-mode` and vertical lines in
  books are [ROADMAP](../ROADMAP.md) row CD-01's, and nothing here lays a
  line out vertically: breaking a column, the progression of columns across a
  page, where a sideways run's baseline stands across its column (a face's
  `BASE` or `vhea`), and `text-combine-upright` are layout's. The shaper
  shapes the runs of a column and says which way each stands.
- **Font selection and fallback.** Which face a run gets stays
  `css-fonts-4` §5 matching above the layout crate; the shaper takes one
  face and never picks another.
- **Justification beyond what *Justification* below designs.** Shrinkage in
  line breaking, spacing between the letters of scripts that do not join,
  and calligraphic elongation are that section's non-goals.

## Design

**The crate boundary, and the reuse decision.** `tinker_pdf_font::Sfnt`
(`crates/tinker-pdf-font/src/sfnt.rs`) parses the table directory, `cmap`
subtables (formats 0, 4, 6, 12) and `hmtx`. `tinker-pdf-shape` depends on
`tinker-pdf-font` for exactly that — a leaf-to-leaf edge, which ruling 8
says does not weaken the ruling, and one sfnt parser in the tree rather than
two. The OpenType Layout tables themselves (`GDEF`, `GSUB`, `GPOS`) are
parsed inside `tinker-pdf-shape`, not added to `tinker-pdf-font`, because
the font crate's charter is "the tables metrics need" and lookups are not
metrics; it also puts the lookup fuzz target in the crate whose code it
exercises.

**The pipeline, and where each stage lives.** Per paragraph, in this
order: (1) UAX #9 level resolution over the logical text; (2) itemization
into runs of one script, one level, one face; (3) shaping each run in
logical order — `cmap` mapping, script-specific preprocessing (Arabic
joining types from `DerivedJoiningType.txt`, USE cluster formation), GSUB
substitution, GPOS positioning — emitting glyphs carrying a `cluster` byte
offset back into the text; (4) the caller breaks lines over the *logical*
text (layout's `uax14::opportunities`); (5) per line, UAX #9's L rules
reorder the runs, via a pure `reorder(levels, range)` the crate exports.
Each glyph is flagged `safe_to_break`; a line broken at an unsafe offset
re-shapes only the two runs at the boundary, never the paragraph.

**The output type.** `ShapedRun { glyphs: Vec<ShapedGlyph>, direction }`,
where `ShapedGlyph { glyph: u16, cluster: u32, x_advance: i32, y_advance:
i32, x_offset: i32, y_offset: i32, inserted: bool }` in font design units,
with `units_per_em` beside it; `inserted` marks a glyph no character asked
for, the dotted circle of *Dotted circles*, which stands for no text.
Scaling to points happens in the consumer as `units × size / upem` —
multiplication and division are correctly rounded by IEEE 754, which ruling
4 states is the deterministic side of the line.
Malformed lookups produce a typed warning and an unshaped fallback run
(rulings 1, 2, 10): never a panic, never a silent empty.

**The layout seam.** `tinker-pdf-layout` has a `Shaper` trait next to
`Metrics` in `metrics.rs` — text and `FontRequest` in, shaped run and
total advance out — and an item measured through a `Shaper` is *never*
also measured through `Metrics::measure`, because metrics.rs itself
documents the two-paths-disagree failure and one path must own a run.
`FixedPitch` serves the structured fuzz generator; the facade's
`BookMetrics` (`crates/tinker-pdf/src/epub/paint.rs`) implements `Shaper`
over the book's `FaceSet`. Layout stays a leaf: the trait is plain structs,
and `tinker-pdf-layout` has no dependency edge for it. The seam takes a
run's **context** — `Shaper::shape_in`, the text and face request of its
painted neighbours on its line — because a span is a run of its own and a
shaper's decisions cross it: measured alone, a joined form or a kerned pair
across a span would leave its difference between two runs. The default
ignores the context, so a provider with no shaping across runs measures
every run alone.

**Creation and forms.** A shaped run maps 1:1 onto
`DocumentBuilder::glyph_run`'s `Glyph` (index plus the characters it
stands for, so `/ToUnicode` and text extraction survive ligatures — ISO
32000-1 9.4.3 positioning, as build.rs documents). Form fill takes the
shaped path rather than `fill.rs`'s single-byte `width_of`/`Tj` path for a
value outside the single-byte range, writing a CID-keyed run into the
synthesized appearance (12.7's variable text), with the quadding and comb
logic (12.7.4.3) operating on shaped advances.

**A cluster that reads otherwise** (FT-02.10). `/ToUnicode` is one function
from a code to text, so a glyph stands for one text in a document, and a
shaped cluster's glyphs do not always give its text back: a face that draws
several letters from one dotless form, as Noto Sans Arabic does, draws a
later letter with a glyph an earlier letter's text claimed; a
default-ignorable character the shaper draws no glyph for, U+200D among
them, stands on no glyph of its own; and a reader keeps a base glyph's marks
with it in the order they are drawn, which a right-to-left run draws from
its last glyph to its first, the reverse of the order typed. So the writer
the facade and the EPUB painter share (`tinker_pdf::shaping`'s `draw`) reads
each line back as a reader will before it writes it:

- **A glyph's text is decided by its first drawing**: the first non-empty
  text a run draws it with, as before, or nothing where a run first draws it
  as one glyph of another's character, a decomposition's or a dotless form's
  dots — `DocumentBuilder::decide_glyph_text`, which keeps that decision
  whatever a later run draws the glyph with, so every glyph's reading is
  known when it is drawn. A glyph the shaper inserted decides nothing.
- **A glyph stands for no default-ignorable character**: its text in
  `/ToUnicode` is its cluster's less those, and the first cluster of a run
  also takes the ones before it.
- **A typographic character** is a cluster and the clusters after it that
  begin with a nonspacing mark (`Bidi_Class` `NSM`), as a reader keeps a mark
  with its base; it reads its base glyphs' texts and then its marks', each in
  the order drawn.

A character that reads otherwise than typed is written inside
`/Span <</ActualText (…)>> BDC … EMC` carrying its text (14.9.4), its
inserted glyphs inside with it, and characters whose glyphs the drawing
interleaves in one span; every other character is written byte for byte as
before. A line that states a character is one text object, its spans inside
it (`DocumentBuilder::glyph_run_stated`), a stretch of inserted glyphs
outside them in a span stating nothing: a reader asks a glyph after a text
object's end to continue within half an em of where the last one stopped,
and a span that opens on a mark drawn over the far side of its letter, as
a right-to-left run draws a letter's marks before it, would begin a line of
its own. The reader reads a span holding part of a line as one unit of the
line's order with its text's direction — its text's first strong character
([features/content-and-text.md](../features/content-and-text.md)) — so a
letter of a right-to-left word stated alone stands in its word, and the span
is read where its glyphs are drawn.

**Vendored data.** Beyond the UCD in `crates/tinker-pdf-unicode/data/ucd`
(`LineBreak.txt`, `EastAsianWidth.txt`, `DerivedGeneralCategory.txt`,
`emoji-data.txt`), `tinker-pdf-shape/data/ucd` vendors, at the *same pinned
Unicode version*: `Scripts.txt`, `DerivedBidiClass.txt`, `BidiBrackets.txt`,
`BidiMirroring.txt`, `DerivedJoiningType.txt`, `IndicSyllabicCategory.txt`,
`IndicPositionalCategory.txt`, `VerticalOrientation.txt` (*Vertical
shaping*, below), and the conformance files `BidiTest.txt` and
`BidiCharacterTest.txt` — run the way `LineBreakTest.txt` is in
`tests/uax14_conformance.rs`. A version-skew test compares the vendored
trees' file headers.

**Conformance bar.** Two published sources, both *data* and therefore
admissible under ruling 13: the **aots** corpus (adobe-type-tools' annotated
OpenType spec tests — tiny fonts with expected glyph sequences per GSUB/GPOS
lookup type) and Unicode's **text-rendering-tests** corpus (real fonts with
expected glyph names and positions per script), committed as fixtures with
their licences recorded in `THIRDPARTY.md`. Both carry their expected output
inside the fixture, which is what makes them gates rather than comparisons.
The third bar is an expectation a reader of the script writes by hand, in the
format *Person-written expectations* below fixes.

**What no shaping engine here adjudicates.** Ruling 13 rules out running
another shaper and diffing. Those two corpora between them cover a large
part of Latin, Arabic and the Indic lookups, and nothing covers the rest:
for a script with no conformance fixture, this design can show that shaping
ran and that it is deterministic, not that it is right. That remainder is
named per script in [features/fonts.md](../features/fonts.md), rather than
implied by a percentage.

### Lookup plans and coverage indexes

**What is asked per glyph.** `Shaper::shape` resolves each stage's lookups
through `LayoutTable::lookups_for_masked` — a walk of the script,
language-system and feature lists — once per run and stage, and the runner
then visits every planned lookup at every position its skipper admits:
`Runner::apply_at` charges the operation budget, follows each subtable's
extension indirection (`resolve`) and asks the subtable's first coverage
table, by binary search, whether the glyph is one it covers. Over a
1 000-character paragraph that question is asked per glyph per lookup, and
in a Latin, Arabic or Kannada face the answer is no at most positions.

**A plan** is one `(table, script, language, stage)` resolution: the
stage's requested `(feature, mask)` list, the script tag and language
`Shaper::shape` asks with, the `FeatureVariations` record the table resolves
its features through at the run's position (*Variation-aware shaping*), and
the `(lookup, mask)` pairs `lookups_for_masked` returns for them. It is a
pure function of the table's bytes and that key, so a plan built once
answers every later run that asks with the same key — and the stage list a
shaper's settings make (`with_settings`, `with_features`) is part of the
key, so one face's plans serve every feature set its callers ask for, and
every instance whose position selects the same record.

**An index** is kept for each planned lookup, from its subtables: per
subtable, the glyphs of the coverage table that subtable reads first at a
position, as its kind reads it (the table below); and their union for the
lookup. Each set is a superset of what that coverage's binary search can
find — every glyph a format 1 array lists, every range a format 2 table
states, read as far as the table's bytes go and sorted and merged where the
table is not, never trusted to be. Its form is a bitmap over the 64-glyph
blocks from its lowest glyph to its highest: a subtraction, a load and a
shift to ask, and at most 1 024 words for the whole 16-bit glyph space. A
lookup of one subtable keeps the union alone.

| Subtable, extensions followed | The coverage it reads first |
| --- | --- |
| `GSUB` 1; `GPOS` 1 and 2 | the `Offset16` at 2 |
| `GSUB` 2, 3, 4 and 8; `GPOS` 3, 4, 5 and 6 | the `Offset16` at 2, in format 1; another format never applies |
| Context (`GSUB` 5, `GPOS` 7) and chained context (`GSUB` 6, `GPOS` 8), formats 1 and 2 | the `Offset16` at 2 |
| The same, format 3 | the first input coverage, with the input count kept |
| An unreadable subtable, or a format no reader takes | none: it never applies |

**What the runner does with it.** Application order does not change: each
lookup still runs over the whole buffer, in list order, and every position
its skipper admits is still visited; the index says only where a subtable
cannot apply. At a position whose glyph no subtable of the lookup holds, the
runner charges the operation budget what `apply_at` would have charged there
— one per subtable, at least one — and moves on, resolving and probing
nothing. At a position the union holds it tries the subtables in order, as
`apply_at` does, with the same charge before each, and resolves and probes
only those whose own set holds the glyph. Every output is the one probing
gives: the glyphs, the positions and the warnings, the operation budget
reached at the same place.

**Where the index cannot answer.** A probe that warns whatever the glyph is
never passed over. A lookup with a subtable of a type this crate does not
implement (`UnknownLookupType`), or whose extension warns at every probe
(`ExtensionChained`, `MalformedSubtable`), has no index and is probed at
every position. Two warnings depend on the run's `Limits`, so an index keeps
what decides them and is set aside for a run whose limits would fire them:
the extension indirections its subtables take (`ExtensionTooDeep`, past
`max_extension_depth`) and its longest format 3 input (`ContextTooLong`, past
`max_context_length`). A lookup a contextual rule runs at one position
(`Runner::recurse`) is probed as before.

**Where they live.** `Shaper` stays `Copy` and is still made afresh at every
call site. What is kept is a `Plans`, owned beside the face's bytes by
whoever owns them, which every shaper made over the face borrows
(`Shaper::with_plans`). A `Plans` holds no borrow — lookup indices, masks and
bitmaps — so it can sit in the same struct as the bytes it describes, where a
kept `Shaper`, which borrows its face, could not. Entries are built when
first asked: a plan when a run first asks for its key, and with it the index
of each of its lookups not yet indexed — once per face, shared by every plan
that names the lookup. The store sits behind a `Mutex`, so `Plans` and
`Shaper` stay `Send` and `Sync`, and each entry is an `Arc` handed out under
the lock and read outside it. A `Plans` answers for the face it was first
used with: it keeps the address and length of that face's `GSUB` and `GPOS`
and starts again if a shaper hands it other tables, so one used with the
wrong face costs time and never output. A shaper with no `Plans` resolves
each stage per run and probes every position, as it always has; `Plans`
counts what it built (`plans_built`, `indexes_built`), the counted value the
exits read.

**The bound** (ruling 1). Everything a `Plans` holds, and every coverage
byte it reads to build an index, is charged against `Limits::max_index_bytes`
(8 MiB by default): a plan its pairs and its key, an index each subtable's
set, the union and a fixed cost per subtable, a coverage its entries as read
— two bytes a format 1 glyph, six a format 2 range. Past the bound a plan is
resolved per run and a lookup probed at every position, exactly as with no
`Plans`, so a hostile face that names one 65 535-range coverage from every
subtable of every lookup costs at most the bound's worth of reading, once per
face. The bound charged is the building shaper's `Limits`, so a face's
`Plans` holds no more than the largest bound any shaper over it carried.

**Why this reverses `common.rs`.** `common.rs` builds no map at parse,
because a map costs an allocation per face for a question most callers ask
twice. A plan and an index answer a question asked per run and per glyph: a
paragraph asks the same few hundred bytes of tables thousands of times, and
the bitmap answers in the time the binary search takes to read its first
entry. They are still not built at parse: a face nobody shapes through, and
a lookup no plan names, cost nothing.

**The callers.** Each keeps one `Plans` per face for as long as it keeps the
face's bytes, and makes its shapers with it.

- `crates/tinker-pdf/src/shaping.rs`: `Run` carries the shaper its caller
  made, in place of the face, so a document build that writes many runs in
  one face makes each with that face's `Plans`; the EPUB SVG painter passes
  its embedded face's.
- `crates/tinker-pdf/src/epub/paint.rs`: each `EmbeddedFace` keeps its
  `Plans`, so measuring a book (`BookMetrics`), painting it and its SVG text
  share one per face; `BookCost` counts the plans and indexes the book's
  faces built (`shaping_plans`, `shaping_indexes`).
- `crates/tinker-pdf-cos/src/fill.rs`: `Shapeable` keeps one beside the
  program it decoded for the appearance, so every line of a value reuses it.

### Vertical shaping

**Two ways to stand in a column.** A vertical paragraph is set top to
bottom, and each of its characters stands in the column one of two ways:
**upright**, in the orientation the code charts show, or **sideways**,
rotated 90° clockwise. UAX #50's `Vertical_Orientation` gives each
character's default, from `VerticalOrientation.txt` at the pinned Unicode
version beside the shaper's other UCD files. Its four values are UAX #50's
table 1: `U` upright, `R` sideways, and `Tu` and `Tr` characters a face is
expected to give a vertical form, with an upright fallback and a rotated one.
`U`, `Tu` and `Tr` are set upright and `R` sideways, which is CSS Writing
Modes 3 §5.1.2's rule for mixed orientation. A `Tr` character whose face has
no vertical form is still set upright: §5.1.1 says a layout engine "is not
expected to" synthesize the rotated fallback, and the itemizer, which sees
text and no face, could not.

**A grapheme cluster's orientation.** UAX #50 §3.2.1 orients a grapheme
cluster as a whole: its first character's value, or `U` where the cluster
holds an enclosing mark. The cluster is drawn from what the crate vendors: a
character continues the one before it when its `General_Category` is a mark
(`Mn`, `Mc`, `Me`, from `UnicodeData.txt`'s field 2) or its `Script` is
`Inherited`, which takes in `ZWJ`, `ZWNJ` and the variation selectors. That
is a base and the marks after it, the legacy grapheme cluster's core; the
rest of UAX #29 is not computed (*Risks*).

**Itemization.** `shape::itemize_vertical` cuts a vertical paragraph into
runs of one script, one embedding level and one orientation, resolving
`Common` and `Inherited` scripts as `itemize` does; `itemize`, a line's, is
unchanged. A `Run` carries its `Orientation` — `Horizontal` along a line,
`Upright` or `Sideways` in a column — and an upright run's direction is
`Direction::TopToBottom` whatever its level, while a sideways run's is its
level's, because it is shaped along a line. A run's fields are public, so a
caller that draws every glyph upright sets every run upright itself (*A form
field's column*, below).

**The upright plan.** An upright run takes the plan its text takes along a
line, changed where the OpenType feature registry and CSS say so:

- **`GSUB`.** `vert` joins the last stage: the registry has it "active by
  default in vertical writing mode". The default set stays on — `locl`,
  `ccmp`, `rlig`, `liga`, `clig` and `calt`, none of which the registry
  restricts to horizontal text. A run whose text joins takes the default
  plan rather than the joining one, because §5.1.1 shapes a cursive script
  set upright in its isolated forms; a Brahmic run keeps the Universal
  Shaping Engine's stages, `vert` in the last.
- **`vert` and `vrt2`.** The registry gives the two to two kinds of layout
  engine: `vert` (with `vrtr` for sideways runs) to one that rotates sideways
  runs itself, as this one does, and `vrt2` "in lieu of" both to one that
  depends on the face to supply pre-rotated glyphs. `vert` is "a subset" of
  `vrt2`, which "overrides" it, and the two are never applied together. So
  `vrt2` is off; turned on through `with_settings`, it takes `vert`'s place
  where the face carries `vrt2` for the run's script and language, and where
  the face does not, `vert` stays, because nothing overrides it. CSS §5.1.2
  does not use `vrt2` at all.
- **`GPOS`.** `vkrn` in place of `kern` — the registry's `kern` "is not
  intended for use in vertical text layout", and `vkrn` "should be active by
  default" in most of it — and `valt`, which the registry has "active by
  default in vertical-setting contexts"; `abvm`, `blwm`, `dist`, `curs`,
  `mark` and `mkmk` as along a line. `vhal`, `vpal`, `vapk`, `vchw` and
  `vkna` are off, as the registry has them, and are turned on through
  `with_settings`. `vchw` is the one the registry makes the caller's — on
  wherever the layout engine does no CJK text layout of its own — which a
  leaf crate cannot know of its caller; it is off for the reason `chws` is
  off along a line.

The registry's interactions among them are applied. The glyph-height
features `valt`, `vhal`, `vpal` and `vchw` exclude one another, so a caller
who turns on one of the last three withdraws `valt`. Where `valt` applies —
the face carries it for the run's script and language — or `vhal` or `vchw`
does, `vkrn` and `vapk` are withdrawn for the run unless the caller turned
them on; `vpal` keeps them. One interaction is not applied: `vkrn` standing
off, by default, from the glyphs a face's `vpal` covers where `vpal` is off
and the face has no `vapk`. That is the exception `kern` has with `palt`,
which a line does not apply either, and
[features/fonts.md](../features/fonts.md) names both. A caller who names its
own features (`with_features`) is taken at its word in a column as along a
line, and no vertical feature is added; `with_settings` applies over the
upright plan as over any other.

**The sideways plan.** A sideways run is shaped along a line — §5.1.1's
"horizontal metrics and composition", where "vertical typesetting features
are not used" — by the plan its text takes there, Mongolian's joining included,
with `vrtr` added to the last stage (the registry: "always active by default
for sideways runs in vertical writing mode"). `vert` and `vrt2` are never
applied to it, whatever the settings: its glyphs are turned by its consumer,
and a vertical form would be turned twice. Its advances are `hmtx`'s, its
direction is its level's, and it is marked `Orientation::Sideways`: its
consumer turns it 90° clockwise to stand in the column, so its pen runs down
the column and its glyphs' tops face the column's right. Where its baseline
stands across the column is layout's.

**Vertical metrics.** `tinker_pdf_font::Sfnt` reads them, since the font
crate's charter is the tables metrics need: `vhea`'s `numOfLongVerMetrics`,
`vmtx`'s advance heights and top side bearings — the last advance repeating
past the count, as `hmtx`'s does — and `VORG`'s default and per-glyph
origins. The vertical origin's y is the `vmtx` clause's: the glyph's top
side bearing plus the top of its bounding box.

- **TrueType outlines** (a `glyf` table): the box is the glyph header's
  `yMax`, read by `glyf::bounds`; a glyph with no outline has the origin
  point for its box, so its vertical origin is its top side bearing. A `VORG`
  beside `glyf` is ignored, as the `VORG` clause requires.
- **CFF outlines** (a `CFF` table): `VORG`'s record for the glyph, or its default,
  which is the clause's own shortcut; without a `VORG`, the top of the
  glyph's outline as its charstring draws it, control points included and
  rounded to a unit — the bounding box wherever the outline has a point at
  its topmost extreme, which is where a face's designer puts one.

A face without them answers `None`: no `vhea` or no `vmtx`, a count of zero,
or a read past the table's end. The shaper then synthesizes the glyph's
metrics, which §5.1.1 requires of a layout engine and leaves the heuristic
of: one em down, the vertical origin `880/1000` of an em above the baseline
and half the advance width in — the ideographic em box, and the default a
PDF CIDFont's `/DW2` states (ISO 32000-2 9.7.4.3) — and the run records
`Warning::VerticalMetricsSynthesized` once. A variable face shaped at an
instance stands on the instance's metrics (*Variation-aware shaping*, *A
column's metrics*).

**The convention.** Every number is still a font design unit with y up, and
a glyph is still drawn at the pen plus its offset.

- **Advances.** Down a column the pen moves by `y_advance`, the negative of
  the advance height, and `x_advance` is zero. `ShapedRun::advance` is the
  run's length along its own axis: the sum of `x_advance` along a line, the
  sum of `y_advance` negated down a column.
- **Offsets.** A glyph's offset is where its *horizontal* origin — the origin
  its outline, its anchors and every `GPOS` placement are written in — stands
  from the pen: `(−origin_x, −origin_y)`, so that the vertical origin is at
  the pen. `origin_x` is half the glyph's advance width, rounded down: the
  `vmtx` clause leaves the vertical origin's x unspecified, and 9.7.4.3 puts
  a PDF glyph's at half its width. A consumer that draws each glyph at the
  pen plus its offset draws a column without knowing what a vertical origin
  is, and `Shaper::vertical_metrics` reports the advance and origin a glyph
  was given, for a consumer that places glyphs by metrics of its own.
- **Value records.** A placement adds to the offset in every direction: the
  `GPOS` clause writes placements in the glyph's own coordinates "regardless
  of the writing direction". `YAdvance` lengthens the advance — "for a
  top-to-bottom feature, to increase the advance height of a glyph by 100,
  the YAdvance = 100" — so a column subtracts it from `y_advance`; `XAdvance`,
  "only used for horizontal layout", is not applied in a column. Along a line
  nothing changes: aots's `gpos1_1_simple_t4` states a `YAdvance` in a
  horizontal run as a y displacement its deltas accumulate, which is what a
  line does with one.
- **Attachment.** A mark meets its base by the arithmetic
  `Buffer::propagate_attachments` does for a run drawn in buffer order —
  `offset(child) = offset(parent) + pen(parent) − pen(child) +
  anchor(parent) − anchor(child)`, on both axes — and because each offset
  carries its own glyph's origin, the mark's anchor lands on its base's. A
  cursive join is a line's with the axes exchanged, the column being its
  third case: along the column the first glyph's advance closes the gap,
  across it one glyph's placement does, `RIGHT_TO_LEFT` choosing which, and
  a chain inherits its parent's placement across. A mark's advances are
  zeroed in a column as along a line.

**A form field's column.** A PDF vertical font draws every glyph upright at
its own `/W2` position (9.7.4.3) and turns nothing, so a glyph that should
stand sideways has to come from the face pre-rotated: the registry's case for
`vrt2`. So `fill.rs` sets every run of a column upright itself, rather than
splitting it by UAX #50, turns `vrt2` on, and places each glyph by its `/W2`
as before, writing only what `GPOS` changed on top: the advance and the
placement down the column as `TJ` numbers, a positive one moving the pen down
(9.4.3), and a placement across the column by moving the text matrix. A
column whose face has no `GPOS` writes no number.

## Milestones

1. The `tinker-pdf-shape` crate: `GDEF`/`GSUB`/`GPOS` parsing,
   coverage/classdef, extension and chaining-context lookups. Exit: the aots
   fixture suite per lookup type in `tests/aots.rs`; the `shape` fuzz target
   (arbitrary face bytes and text), run under `cargo fuzz` on Linux as a
   change's local proof; `#![deny(clippy::float_arithmetic)]` compiles.
2. The default shaper: `cmap` via `tinker_pdf_font::Sfnt`, `ccmp`/`liga`,
   GPOS `kern`/`mark`/`mkmk`, cluster mapping. Exit: the text-rendering-tests
   CMAP/GSUB/GPOS sections as committed fixtures; shaping fingerprints
   reproduced on every measured target
   ([features/determinism.md](../features/determinism.md)): Linux and Windows
   in CI's tests, `wasm32-wasip1` under wasmtime locally.
3. UAX #9: level resolution, bracket pairs, per-line `reorder`, mirroring.
   Exit: `BidiTest.txt` and `BidiCharacterTest.txt` conformance tests through
   the same entry point consumers call, in the `uax14_conformance.rs`
   pattern.
4. The Arabic-script shaper: joining forms, `rlig`, cursive attachment.
   Exit: every text-rendering-tests Arabic section, with the count of
   sections asserted so a shrinking suite cannot read as a passing one.
5. The USE shaper for Indic and Southeast Asian scripts. Exit: every
   text-rendering-tests USE section, counted; scripts with no fixture listed
   by name in the feature doc as shaped-but-unverified rather than counted as
   done. Met as the owner's ruling has it (H-146), with *The Universal
   Shaping Engine's remainder*, below: each of the sixteen Brahmic sections
   runs and is counted, eleven of them whole and `SHLANA-1`, `SHLANA-2`,
   `SHLANA-7`, `SHLANA-8` and `SHLANA-10` short by exactly the twenty-one
   cases the vendored face cannot produce, which stay in `TRIAGE` and
   `PASSING`'s shortfall, as `text_rendering.rs`'s
   `every_section_this_crate_claims_is_whole` counts them. A Brahmic run's
   marks are put in canonical order after its decomposition (FT-08.16),
   which H-145 lets stand only where it loses no case: `text_rendering.rs`'s
   `the_cases_typed_out_of_canonical_order_keep_their_rows` reads every
   runnable case's text in `Canonical_Combining_Class` order — field 3 of the
   vendored `UnicodeData.txt`, every adjacent pair whose first class is
   greater than the second and the second not 0 exchanged — and holds the
   eight cases that order moves, each typing a class-230 mark just before
   `SAKOT` (U+1A60, class 9), to their fixtures by name.
6. The layout consumer: `Shaper` trait, itemize→shape→break→reorder wiring,
   `BookMetrics` implements it. Exit: an Arabic EPUB fixture paginates with
   joined forms and RTL line order, pinned by a render fingerprint; the
   reftest pairs of [render-verification](render-verification.md)'s EPUB
   tier include an RTL pair; the one-path-owns-a-run rule asserted by test.
7. The creation consumer: shaped runs through `DocumentBuilder::glyph_run`.
   Exit: an Arabic string built into a PDF extracts as the original string;
   the strict structural validator clean on the output; a render
   fingerprint.
8. The forms consumer: `fill.rs` `text_appearance` shapes non-Latin values.
   Exit: an Arabic value filled into a text field renders joined
   (fingerprint), `/V` round-trips through extraction, the strict validator
   clean.
9. Plans and coverage indexes (P-26.3): `Plans`, `Shaper::with_plans`,
   `Limits::max_index_bytes`, and the runner passing the positions an index
   does not hold. Exit, in `apply.rs`:
   `a_glyph_no_subtable_covers_is_never_probed` — a 1 000-character paragraph
   shaped through Liberation Serif, `TestShapeAran.ttf` and
   `NotoSansKannada-Regular.ttf`, each with one `Plans`: every planned lookup
   has an index, the subtables resolved and probed at each position
   (test-only counters) are at most the index entries holding its glyph and
   none where none holds it, and the output is the one shaping with no
   `Plans` gives; `a_plan_is_built_once_per_face_and_feature_set` — 100 runs
   through one `Plans` build each plan and index once, and a second feature
   set builds its own plans and no lookup's index twice; the index holds
   every glyph a probe applies or warns at, for each subtable kind, and is
   set aside under the limits that would fire its warnings; `fingerprints.rs`'s
   `shaping_twice_gives_the_same_answer` runs through one kept `Plans` per
   face. `aots.rs`, `synthetic.rs`, `text_rendering.rs` and `fingerprints.rs`
   are unchanged (`cargo test -p tinker-pdf-shape`).
10. The callers keep one per face (P-26.4): `shaping.rs`'s `Run` carries a
    shaper, `EmbeddedFace` and `fill.rs`'s `Shapeable` keep a `Plans`, and
    `BookCost` counts what a book's faces built. Exit: `epub_shaped.rs`'s
    `a_face_is_indexed_once_per_book` — paginating a generated three-chapter
    Arabic book in one embedded face builds plans and indexes, and the same
    number as the book's first chapter alone, so none is built again per
    chapter, page or line; `epub_shaped.rs`, `shaped_creation.rs`,
    `shaped_forms.rs` and the `epub` fingerprint unchanged, in the default
    build and with `--features bundled-fonts`.
11. Vertical metrics in `Sfnt` (FT-07b.2): `vhea`, `vmtx`, `VORG` and the
    `glyf` bounds an origin is computed from. Exit, `sfnt.rs`'s unit tests:
    `vertical_metrics_read_from_vhea_vmtx_and_vorg` — every advance, side
    bearing and origin equals what the synthetic tables were written with,
    and a read out of range answers `None`;
    `a_glyph_past_the_long_metrics_repeats_the_last_advance_height`;
    `a_face_without_vertical_metrics_answers_none`; and beside them a `VORG`
    beside `glyf` ignored, a CFF face's origin taken from its `VORG` and,
    without one, from its outline, and a `vmtx` shorter than `vhea` claims
    answering `None` past its end. The `sfnt` fuzz target asks for each new
    metric.
12. Orientation (FT-07b.3): `VerticalOrientation.txt` vendored and compiled
    into `unicode::vertical_orientation`, and `shape::itemize_vertical`.
    Exit: `ucd_version.rs` holds the file to the pin and to its tree's file
    list; `vertical.rs`'s `vertical_orientation_matches_the_vendored_file`
    checks every code point against the file, and
    `itemize_splits_a_vertical_paragraph_by_orientation` pins the runs of a
    paragraph mixing CJK, Latin and Mongolian, an enclosing mark and a
    combining one among them; a horizontal paragraph itemizes as before.
13. The column (FT-07b.4): `Direction::TopToBottom`, `Orientation`, the
    upright plan and its metrics, the sideways plan. Exit, `vertical.rs`
    against synthetic faces whose expected glyphs and positions the test
    computes from their tables: `an_upright_run_takes_vert_and_its_vmtx_advances`,
    `vrt2_is_applied_as_the_registry_says`,
    `a_sideways_run_keeps_the_horizontal_plan` and
    `a_mongolian_run_in_a_vertical_paragraph_joins`; `aots.rs`,
    `text_rendering.rs` and `fingerprints.rs` unchanged. The `shape_text` fuzz
    target shapes each paragraph vertically too.
14. `GPOS` down a column (FT-07b.5): value records, the interactions,
    attachment. Exit, `vertical.rs`: `vkrn_adjusts_a_pair_down_the_column`,
    `vhal_and_vpal_take_their_adjustments_when_switched_on` and
    `a_mark_attaches_to_its_base_in_a_column`, with a cursive join down a
    column and `valt`'s withdrawal of `vkrn` beside them; every horizontal
    suite unchanged.
15. The form field's column (FT-07b.6). Exit, `shaped_forms.rs`:
    `a_column_takes_its_faces_vertical_kerning` writes a `vkrn` pair with the
    `TJ` number the test computes;
    `a_column_runs_the_vertical_features_and_not_the_horizontal_ones` holds
    the column to the upright plan; a column whose face carries no feature
    beyond `locl`, `ccmp`, `vert` and `vrt2` writes the bytes it wrote before
    the column moved onto the plan.
16. A variable face's column (FT-07b.7): its advances and origins at the
    coordinates FT-07a threads through the shaper (*A column's metrics*).
    Exit, `vertical.rs`: `a_variable_column_takes_its_instances_advances` —
    a column at two instances, through a synthetic face for each place a
    metric comes from, has the heights, origins and half widths the test
    computes from the deltas it wrote, and at the default instance and with
    no coordinates shapes as milestones 13 and 14 left it;
    `a_variable_columns_metrics_are_its_static_instances`, every glyph of the
    committed `glyf` face and of a CFF2 one held to the static instance; and
    `a_columns_refused_or_spent_variation_data_is_named_once`. Its
    fingerprint, `fingerprints.rs`'s
    `varied_columns_are_stable_across_targets`, folds those faces' columns
    at instances across their design space into `VARIED_COLUMNS`; the
    `shape_text` fuzz target sets each paragraph as a column at its face's
    extremes too.
17. The fingerprint (FT-07b.8): vertical paragraphs of mixed orientation
    through synthetic faces built by `tests/column_face`, which `vertical.rs`
    shares, `fingerprints.rs`'s `vertical_shaping_is_stable_across_targets`,
    on Linux, Windows and `wasm32-wasip1`, after checking how much it shaped,
    its `VERTICAL` a run's value; `SHAPING` and `BIDI` unchanged, and
    `xtask/src/determinism.rs`'s roster names the test.
18. The speed row (FT-07b.9a, FT-07b.9b): `shape a vertical paragraph` in
    MS-04's fonts group, held to one list with `baseline.json` by
    `xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree`, its
    figure taken in the timing phase.
19. Person-written expectations (FT-07b.10, with H-64): `vertical.rs`'s
    `person_written_vertical_expectations_hold` passes every fixture for
    `vert`, `vrt2`, `vkrn`, `vhal`, vertical positioning and a Mongolian run
    set sideways in a column, the count per feature and per script asserted.

## Dependencies

- `tinker_pdf_font::Sfnt` table directory and `cmap` (the leaf-to-leaf edge
  is the one addition).
- `DocumentBuilder::glyph_run` and `Glyph` in
  `crates/tinker-pdf-cos/src/build.rs` (milestone 7 is wiring, not new
  machinery).
- The determinism fingerprint suite and the targets it is measured on
  ([features/determinism.md](../features/determinism.md)), which milestone 2
  extends.
- The conformance-fixture discipline of
  [verification.md](../verification.md): a fixture carries its own expected
  output, and a suite whose case count can shrink silently is not a suite —
  so the counts are asserted.
- For vertical shaping: UAX #50 and its `VerticalOrientation.txt` at the
  pinned Unicode version; CSS Writing Modes 3 §5.1 for how its values are
  applied; the OpenType feature registry's vertical entries, and the `vhea`,
  `vmtx`, `VORG` and `GPOS` clauses, for the plan, the metrics and the
  convention. Until H-64's person-written fixtures arrive (milestone 19),
  every vertical test is a synthetic face whose expected output the test
  computes from its own tables, which shows the reading is applied and not
  that it is the reading.

## Risks

| Risk | Mitigation |
|---|---|
| Indic/USE correctness is effectively unbounded — the reason this is the roadmap's largest single item | USE's data-driven cluster model rather than per-script shapers; the Unicode and aots conformance files gate what they cover; scripts scheduled by corpus evidence under ruling 3, not completeness. The mitigation runs out where Kannada's `SHKNDA-2/1` and Tai Tham's `SHLANA-2/6` are the same cluster shape and want opposite glyph orders: no property this crate reads separates them, and a rule that satisfies one fails cases of the other — the per-section numbers are in `crates/tinker-pdf-shape/src/universal.rs` |
| **Ruling 13 leaves scripts without a conformance fixture unadjudicated.** Shaping can be deterministic, plausible and wrong, and nothing fires | Those scripts are listed by name in the feature doc as shaped-but-unverified; the number that matters is how many sections pass, asserted with its count, not a percentage against another engine |
| Two measurement paths disagree — the exact failure `metrics.rs` warns about, with three paths (`Metrics`, `Shaper`, the renderer) | One path owns a run, asserted by test (milestone 6); creation writes the shaper's own advances through `glyph_run`, so what was measured is what is drawn |
| Re-shaping at unsafe line breaks goes quadratic or breaks Arabic joining across lines | `safe_to_break` flags per glyph; re-shape only the boundary runs; a pinned test breaks inside a joined word under `word-break: break-all` and asserts forms and cost |
| Float creep silently breaks the cross-target contract | Integer font units end to end; `clippy::float_arithmetic` denied in the crate; fingerprints on every measured target from milestone 2 — Linux and Windows in CI's tests, `wasm32-wasip1` locally — and a divergence fails them |
| Unicode version skew between the crates' vendored UCD | One pinned version, asserted by a header-comparison test; upgrades touch every `data/ucd` tree in one commit |
| Malformed `GSUB`/`GPOS` from untrusted faces (cycles, out-of-range offsets) | Ruling 1 via the fuzz target from milestone 1; lookup recursion depth and total-substitution budgets in the crate's `limits`, typed warnings on refusal per rulings 2 and 10 |
| An index says a subtable cannot apply where a probe would have applied it or warned, and shaping changes with nothing to say so | Each set is a superset of what its subtable's first read finds, by the table in the design; a probe that warns whatever the glyph is never passed over, and the two warnings the limits decide set the index aside; a passed position is charged what its probe would have cost. Unit tests hold the index to the probe for every subtable kind, the `shape_text` fuzz target holds a kept `Plans` to none on arbitrary faces, and the shaping fingerprints do not move |
| Building the index is the denial of service a hostile face aims at | `Limits::max_index_bytes` bounds what a `Plans` holds and reads, and past it a lookup is probed as it always was; nothing is built at parse, and nothing for a lookup no plan names |
| A `Plans` kept with one face is handed another, and answers with the first face's lookups | It keeps the address and length of its face's `GSUB` and `GPOS` and starts again on any other, so a misplaced `Plans` costs time and never output |
| A `vmtx` shorter than `vhea` claims | Every read is bounds-checked and one past the table's end answers `None`, so a glyph whose entry is missing takes synthesized metrics and the run records `VerticalMetricsSynthesized`; a unit test reads a truncated `vmtx` |
| A `VORG` beside `glyf` | The `VORG` clause's own rule: ignored where the face has TrueType outlines, the origin read from `glyf`'s `yMax` and `vmtx`; a unit test gives such a face a `VORG` that disagrees |
| A face with vertical features but no vertical metrics | Its `vert` and `vkrn` still run — a feature is the face's statement — and its metrics are synthesized from the em box, with `VerticalMetricsSynthesized` recorded, so the column is set and says it was set on a synthesis |
| A hostile `VORG`: a count past its table, records out of order | The count is bounded by what the table holds; the order is checked once per face, a sorted array bisected and one out of order scanned as written, the first record winning, as `cmap`'s are |
| A CFF face without `VORG` interprets a charstring for every origin | The `CFF` table is parsed once per `Sfnt::vertical_origins` view, which the shaper makes once per run, and the charstring interpreter's own budget bounds each glyph; a face with `VORG`, which a CFF face built for vertical text carries, never reaches it |
| The grapheme cluster is approximated | A base and the marks and inherited characters after it; UAX #29's other extensions are not computed. Of what that leaves out only an emoji tag sequence — its tag characters `R` beside an upright base — splits; Hangul syllable sequences and regional-indicator pairs are upright on both sides. Named in [features/fonts.md](../features/fonts.md) |
| `Tr`'s rotated fallback is never taken | CSS §5.1.1 does not expect it of a layout engine and the itemizer sees no face; a `Tr` character with no vertical form stands upright, named in [features/fonts.md](../features/fonts.md) |

## The Universal Shaping Engine's remainder

*For ROADMAP row FT-08: milestone 5's remainder.* Milestone 5 built a cluster
model of five categories, a syllable rule with a one-character halant
lookback, USE's feature stages, one reordering pause and a per-syllable `GSUB`
confinement, and called each a simplification. This section reads what is left
from the specifications that define it — the Universal Shaping Engine's own
and, for the scripts that engine does not take, the OpenType Indic script
specifications — and from no implementation of either (ruling 21). The
vendored corpora are the bar each reading is held to (ruling 13), and where
the two disagree the disagreement is stated and decided here.

### Scope

- **USE's character categories** (FT-08.4): the classes and subclasses of
  *Character classification*, derived from `Indic_Syllabic_Category`,
  `Indic_Positional_Category`, `General_Category`, `Joining_Type` and
  `Script`, with the specification's two override tables transcribed.
- **USE's cluster grammar** (FT-08.5): the cluster types of *Cluster
  validation*, recognised by a state machine, each glyph carrying its cluster
  and the cluster's type, `CGJ`, `ZWJ` and `ZWNJ` placed where the grammar
  puts them.
- **The confinement USE states** (FT-08.6): per-cluster `GSUB` for exactly the
  feature groups the specification applies one cluster at a time.
- **Dotted circles** (FT-08.7) in a cluster the grammar calls broken.
- **Default-ignorables** (FT-08.8): `Default_Ignorable_Code_Point` in place of
  the two joiners.
- **The rows FT-08.1 traced** (FT-08.9, FT-08.10).
- **The second cluster model** (FT-08.11 to FT-08.14): the OpenType Indic
  model for the nine scripts its specifications define, with the
  would-substitute query its base finding asks (FT-08.12).
- **Hangul** (FT-08.15), **canonical ordering** (FT-08.16), the fingerprint
  (FT-08.17), the speed rows (FT-08.18a, FT-08.18b) and the row's close
  (FT-08.19).

### Non-goals

- **USE's list of invalid vowel sequences.** *Independent Vowel (IV) plus
  Dependent Vowel constraints* refers to a data file of pairs the grammar
  admits and USE refuses. No case in either corpus types one, so the list is
  not transcribed, and [features/fonts.md](../features/fonts.md) names it.
- **A pre-base medial reordered only through `pref`.** *Glyph reordering*
  moves a `CONS_MED_PRE` only where the face's `pref` substitutes it. This
  crate moves every pre-base dependent, medials included, because
  `SHLANA-6/2` and `SHLANA-6/4` expect the medial moved; the reordering
  pause is unchanged by FT-08.
- **The topographical features under USE**, which are FT-09.5's.
- **Normalisation.** Canonical decomposition (milestone 5) and canonical
  ordering (FT-08.16, below) are done over a Brahmic run; composition is not.
- **Hieroglyph shaping beyond the cluster.** The grammar recognises a
  hieroglyph cluster, since the specification names it; the quadrat layout a
  hieroglyph face performs is the face's own lookups', and nothing here adds
  to them.

### Design

#### The specifications this section reads

| Specification | Clauses read | For |
| --- | --- | --- |
| *Creating and supporting OpenType fonts for the Universal Shaping Engine* (Microsoft Typography, its Unicode 18.0 revision) | *Character classification* and *Overrides to Unicode categories* with the two override files it names (`IndicSyllabicCategory-Additional.txt`, `IndicPositionalCategory-Additional.txt`); *Split vowel handling*; *Cluster validation* — the seven cluster types, *Combining Grapheme Joiner*, *Zero-width non-joiner*, *Zero-width joiner*, *Standalone characters*, *Defective clusters*, *Cluster length*; *OpenType feature application I* and *II*; *Glyph reordering*; *Handling invalid combining marks*; *Registered tags for the Universal Shaping Engine* | FT-08.4 to FT-08.7 |
| *Developing OpenType Fonts for Kannada Script* (Microsoft Typography), and the same document for Bengali, Devanagari, Gujarati, Gurmukhi, Malayalam, Odia, Tamil and Telugu | *Analyze the text* — *Retrieving dynamic character properties*, *Find next syllable in the input*, *Identify key positions inside syllable*, the constraints; *Reorder characters*, steps 1 to 4, with each script's *Character reordering classes*; *Shape glyph sequences*; *Position glyph sequences*; *Invalid combining marks*; *Effect of ZWJ, ZWNJ and NBSP* | FT-08.11 to FT-08.14 |
| The Unicode Standard 17.0 | §3.11 *Normalization Forms*: D108, the reorderable pair, and the Canonical Ordering Algorithm; §3.12 *Conjoining Jamo Behavior*: Hangul syllable decomposition and its worked example | FT-08.16, FT-08.15 |
| UAX #44 at the pinned 17.0.0 | `Indic_Syllabic_Category`, `Indic_Positional_Category`, `General_Category`, `Canonical_Combining_Class`, and `Default_Ignorable_Code_Point` in `DerivedCoreProperties.txt` | FT-08.4, FT-08.8, FT-08.16 |
| ISO/IEC 14496-22 | lookup application, as everywhere in this crate | FT-08.6, FT-08.12 |

#### Character categories (FT-08.4)

*Character classification* derives each USE class from Unicode's properties,
and `universal::Category` becomes those classes in place of milestone 5's
five. The derivation, transcribed (AJT is `Joining_Type`, UISC
`Indic_Syllabic_Category`, UIPC `Indic_Positional_Category`, UGC
`General_Category`):

| Class | Derivation |
| --- | --- |
| `B` base | AJT = C, D, L or R; UISC = Number, Consonant, Consonant_Head_Letter, Tone_Letter, Vowel_Independent; UISC = Avagraha, Bindu, Consonant_Final, Consonant_Medial, Consonant_Subjoined, Vowel or Vowel_Dependent where UGC = Lo |
| `CGJ` | U+034F |
| `CM` consonant modifier | UISC = Nukta, Gemination_Mark, Consonant_Killer, Symbol_Modifier |
| `CS` consonant with stacker | UISC = Consonant_With_Stacker |
| `F` final consonant | UISC = Consonant_Final where UGC ≠ Lo; Consonant_Succeeding_Repha |
| `FM` final modifier | UISC = Syllable_Modifier |
| `G`, `HM`, `HR`, `J`, `SB`, `SE` | the hieroglyph classes, from the override file's `Extended_Syllabic_Category` |
| `GB` generic base | UISC = Consonant_Placeholder; U+2015, U+2022, U+25FB–U+25FE |
| `H` halant | UISC = Virama, Invisible_Stacker |
| `HN` number joiner | UISC = Number_Joiner |
| `IND` independent | UISC = Consonant_Dead, Modifying_Letter, Other; UGC = Po, except U+104E and U+2022 |
| `M` medial consonant | UISC = Consonant_Medial where UGC ≠ Lo |
| `N` number base | UISC = Brahmi_Joining_Number |
| `O` other | any other `Common` character; UGC = Zs |
| `R` repha | UISC = Consonant_Preceding_Repha, Consonant_Prefixed |
| `RK` reordering killer | UISC = Reordering_Killer |
| `Rsv` | a code point not assigned |
| `S` symbol | UGC = So, except U+25CC; UGC = Sc |
| `SUB` subjoined consonant | UISC = Consonant_Subjoined where UGC ≠ Lo |
| `V` vowel | UISC = Vowel or Vowel_Dependent where UGC ≠ Lo; Pure_Killer |
| `VM` vowel modifier | UISC = Bindu where UGC ≠ Lo; Tone_Mark, Cantillation_Mark, Register_Shifter, Visarga |
| `VS` | U+FE00–U+FE0F |
| `WJ` | U+2060 |
| `ZWJ`, `ZWNJ` | UISC = Joiner, Non_Joiner |

`CM`, `F`, `M`, `V` and `VM` take a subclass from UIPC: `Abv` for Top, `Blw`
for Bottom, `Pre` for Left and `Pst` for Right; for `V`, the split positions
the subclass table lists go to their first part in the order pre, above,
below, post (Top_And_Bottom and Top_And_Right above, Bottom_And_Right below,
the three with Left pre), and Overstruck is below for `V` and `VM`.

**What the table does not settle, and this crate's reading of it.** The table
lists its rows without an order, and a character can meet two: Thai's `SARA
AA` is Vowel_Dependent and Lo and also not Common, and the ASCII digits are
Number and also Common, so `B`. They are read in this
order: the fixed code points (`CGJ`, `VS`, `WJ`, the four `GB` code points);
then UISC with its UGC split; then, for a character UISC calls Other,
`Joining_Type` (`B`), UGC (`IND` for Po, `S` for So and Sc, `O` for Zs),
`Script` (`O` for Common and Inherited, `Rsv` for a code point no script
holds) and `IND` for the rest. Four cases the table leaves open are read
here: `Consonant_Initial_Postfixed` (U+1A5A), a value the table predates, is
`B`, as milestone 5 had it and as `SHLANA-3/6` draws it, on its own advance;
`Consonant_Final_Modifier`, the override file's own value for U+1C36, is
`FM`; U+1171E's Top_And_Bottom_And_Left makes it `MPre`, by the split rule
above; and Overstruck is `CMBlw` for the two Duployan nuktas, as it is below
for `V` and `VM`.

**The overrides, transcribed.** *Overrides to Unicode categories* replaces a
character's UISC or UIPC where Unicode's value does not fit the model, and
supplies one where Unicode gives none. Every range below is assigned at the
pinned 17.0.0, so the transcription and the vendored UCD agree.

| Property | Value | Code points |
| --- | --- | --- |
| UISC | Bindu | 193A, AA29, 10A0D, 113CE |
| UISC | Consonant | 0800–0815, 0840–0858, 0F00–0F01, 0F04–0F06, 1800, 1807, 180A, 1820–1878, 19C1–19C7, 25CC, 2D30–2D67, 2D6F, 10570–1057A, 1057C–1058A, 1058C–10592, 10594–10595, 10597–105A1, 105A3–105B1, 105B3–105B9, 105BB–105BC, 10AC0–10AC7, 10AC9–10AE4, 10D00–10D23, 10D4A–10D65, 10D6F, 10D70–10D85, 10E80–10EA9, 10EB0–10EB1, 10F30–10F45, 10F70–10F81, 111DA, 16B00–16B2F, 16F00–16F4A, 16FE4, 18B00–18CD5, 18CFF, 1BC00–1BC6A, 1BC70–1BC7C, 1BC80–1BC88, 1BC90–1BC99, 1E100–1E12C, 1E137–1E13D, 1E14E–1E14F, 1E290–1E2AD, 1E2C0–1E2EB, 1E4D0–1E4EB, 1E5D0–1E5ED, 1E5F0, 1E900–1E943, 1E94B |
| UISC | Consonant_Dead | 0F7F |
| UISC | Consonant_Final_Modifier | 1C36 |
| UISC | Consonant_Placeholder | 1880–1884 |
| UISC | Consonant_Subjoined | 11A3B–11A3E |
| UISC | Gemination_Mark | 10D27, 11134 |
| UISC | Modifying_Letter | FE00–FE0F, 16F50 |
| UISC | Nukta | 0859–085B, 0F39, 0F71, 1885–1886, 18A9, 10AE5–10AE6, 10F82–10F85, 113CF, 16F4F, 1BC9D–1BC9E, 1E944–1E94A |
| UISC | Number | 10D30–10D39, 10F51–10F54, 16AC0–16AC9, 1E140–1E149, 1E2F0–1E2F9, 1E4F0–1E4F9, 1E5F1–1E5FA, 1E950–1E959 |
| UISC | Symbol_Modifier | 1B6B–1B73 |
| UISC | Tone_Mark | 07EB–07F3, 07FD, 0F86–0F87, 17CF, 1A7B–1A7C, 1A7F, 10D24–10D26, 10F46–10F50, 16B30–16B36, 16F8F–16F92, 1E130–1E136, 1E2AE, 1E2EC–1E2EF |
| UISC | Cantillation_Mark | 1CF8–1CF9 |
| UISC | Virama | 2D7F |
| UISC | Vowel_Dependent | 0B55, 10D69–10D6D, 10EAB–10EAC, 16F51–16F87, 1E4EC–1E4EF, 1E5EE–1E5EF |
| UISC | Vowel_Independent | AAB1, AABA, AABD |
| ESC | Hieroglyph | 13000–1342F, 1343C–1343F, 13441–13446, 13460–143FA |
| ESC | Hieroglyph_Joiner | 13430–13436, 13439–1343B |
| ESC | `Hieroglyph_Mark_Begin` | 005B, 007B, 27E6, 27E8, 2E22, 2E24 |
| ESC | `Hieroglyph_Segment_Begin` | 13437 |
| ESC | `Hieroglyph_Mark_End` | 005D, 007D, 27E7, 27E9, 2E23, 2E25 |
| ESC | `Hieroglyph_Segment_End` | 13438 |
| ESC | `Hieroglyph_Mirror` | 13440 |
| ESC | `Hieroglyph_Modifier` | 13447–13455 |
| UIPC | Bottom | 0859–085B, 0F72, 0F7A–0F7D, 0F80, 18A9, 1BF2–1BF3, A9BF, AAB0, AAB2–AAB3, AAB7–AAB8, AABE, 10A38, 10AE5–10AE6, 10F46–10F50, 10F82–10F85, 11127–11129, 1112D, 11130, 113CF, 16F4F, 16F51–16F87, 16F8F–16F92, 1E5EE–1E5EF |
| UIPC | Left | 103C, 1C29 |
| UIPC | Right | A9BE, 10A0C, 11942 |
| UIPC | Top | 07EB–07F3, 07FD, 0F74, 1885–1886, 1A18, 1B6C, 1CF8–1CF9, AA35, AAB4, 10D24–10D27, 10D69–10D6D, 10EAB–10EAC, 1112A–1112B, 11131–11132, 16B30–16B36, 1E130–1E136, 1E2AE, 1E2EC–1E2EF, 1E4EC–1E4EF, 1E944–1E94A |
| UIPC | Top_And_Right | 0E33, 0EB3 |
| UIPC | Overstruck | 1BC9D–1BC9E |
| UIPC | Not_Applicable | 180B–180D, 180F, 2D7F |

`General_Category` is read for the five values the table names — Lo, Po, So,
Sc and Zs — and for Mn and Mc, which *Defective clusters* and the `ZWNJ` rule
read; `build.rs` compiles those seven from field 2 of `UnicodeData.txt` and
nothing else of it.

**Milestone 5's decisions, re-expressed.** The syllable rule, the reordering
pause and `rphf`'s offer read a *role* of each class, so FT-08.4 moves no case:
`B`, `GB`, `CS`, `N`, `R` and `G` are bases; `H` is the halant; `CGJ`, `IND`,
`O`, `Rsv`, `S`, `SB`, `SE`, `VS` and `WJ` are outside every cluster, as
milestone 5's `Other` was; every other class is a dependent, and a dependent
whose subclass is `Pre` is the one the pause moves. On the corpus that is
milestone 5's answer for every character; off it, the characters whose role
moves are the ones the specification classes differently — Thai's and Lao's
spacing vowels, which are `B`; a dead consonant and a modifying letter, which
are `IND`; a `Vowel` that is a mark, which is `V` — each a script no fixture
adjudicates.

#### The cluster grammar (FT-08.5)

*Cluster validation*'s seven cluster types, transcribed with the
specification's sigla (`*` none or more, `[ ]` optional, `< | >` one of):

| Type | Pattern |
| --- | --- |
| Independent | `< IND │ O │ Rsv │ WJ > [VS]` |
| Standard | `[< R │ CS >] < B │ GB > [VS] (CMAbv)* (CMBlw)* (< H B [VS] │ SUB > (CMAbv)* (CMBlw)*)* [MPre] [MAbv] [MBlw] [MPst] (VPre)* (VAbv)* (VBlw)* (VPst)* (VMPre)* (VMAbv)* (VMBlw)* (VMPst)* (FAbv)* (FBlw)* (FPst)* [FM]` |
| Virama-terminated | `[< R │ CS >] < B │ GB > [VS] (CMAbv)* (CMBlw)* (< H B [VS] │ SUB > (CMAbv)* (CMBlw)*)* < H │ RK >` |
| Number-joiner-terminated | `N [VS] (HN N [VS])* HN` |
| Numeral | `N [VS] (HN N [VS])*` |
| Symbol | `< S │ GB > [VS] (CMAbv)* (CMBlw)*` |
| Hieroglyph | `SB* G [VS] [HR] [HM] SE* (J SB* G [VS] [HR] [HM] SE*)*` |

Around them: `CGJ` may stand anywhere inside a cluster and changes nothing;
`ZWNJ` continues the cluster before it and ends it after itself unless a mark
(UGC Mn or Mc) follows; `ZWJ` continues the cluster before it and joins it to
what follows, unless that is another `ZWJ`; a `VS` outside a cluster stands
alone, as `IND` and `WJ` do; a cluster that starts with an Mn or Mc character
is **broken**, one cluster per mark (*Defective clusters*); and a cluster is cut
after 31 characters (*Cluster length*), which also bounds the recogniser's
work on any one cluster.

**The recogniser** is a hand-written state machine over the classes, one state
per position of the standard pattern and its siblings, walked once over the
run: at each start it takes the longest cluster any type matches, and a start
no type matches is one character of its own, broken when it is a mark. No
regular-expression engine, no backtracking past the cluster's start, linear in
the run (ruling 1). Each glyph carries its cluster's number and its type, the
type being what FT-08.7 reads.

**The corpus disagrees with the grammar in one script.** Read against
*Cluster validation*, every `SHBALI` case parses as its fixture draws it, and
the two broken clusters are exactly the two cases whose fixtures draw a
dotted circle. Tai Tham does not: about half of `SHLANA`'s cases are typed in
orders the standard pattern refuses — a tone mark before the vowel it
follows in the pattern (`SHLANA-2/2`), `SAKOT` and a consonant after the
vowels (`SHLANA-1/39`), an above vowel after a below one (`SHLANA-1/24`) —
and every one of their fixtures draws them as one cluster with no dotted
circle, as do the pre-base vowel after a tone mark of `SHLANA-2/16` and the
vowel after a punctuation sign of `SHLANA-2/5`, which no reading of the
grammar admits. The specification marks Tai Tham as supported only in part
(its table of registered tags). So:

- **A Brahmic run whose script the specification's table of registered tags
  lists takes the published grammar**, Tai Tham excepted — a run the
  Universal plan takes because it holds a character of a script of its own
  that Unicode gives an `Indic_Syllabic_Category`. The property also has a
  value for characters every script writes, the ASCII digits, the hyphen and
  the dashes, the no-break space and the joiners among them, and one of those
  leaves its run the plan its letters give it: a Latin line with a number in
  it takes the default plan. The table is transcribed
  into `universal.rs` as `unicode::Script` values; the three it lists that
  the pinned 17.0.0 does not encode (Jurchen, Proto-Cuneiform, Seal) are left
  out, since no character can be in them.
- **Tai Tham, and every Brahmic run of a script the table does not list**,
  keeps milestone 5's cluster: a base and every dependent after it in any
  order, a new cluster at each base a halant does not join. Two changes the
  corpus states are made to it: a halant joins the next base with dependents
  between them (`SHLANA-3/3`, `SHLANA-7/5`, the only two cases in either
  corpus with a mark between a halant and its base), and `CGJ` continues the
  cluster it stands in (`SHLANA-10/28`, `SHLANA-10/41`), as the grammar has
  it. Its clusters are standard, or broken where a dependent has no base;
  FT-08.7 draws no dotted circle in them. The nine Indic scripts leave it for
  their own model at FT-08.11.

#### What a cluster confines (FT-08.6)

*OpenType feature application I* applies the default glyph pre-processing
group (`locl`, `ccmp`, `nukt`, `akhn`) and the orthographic unit shaping group
(`rkrf`, `abvf`, `blwf`, `half`, `pstf`, `vatu`, `cjct`) "one cluster at a
time", `rphf` "scoped to the first three glyphs in a cluster" and `pref` to
"the entire cluster"; *II* applies the topographical group per cluster and the
standard typographic presentation group (`abvs`, `blws`, `calt`, `clig`,
`haln`, `liga`, `pres`, `psts`, `rclt`, `rlig`) "all together to the entire
run", as it does every `GPOS` feature. So each of `USE_GSUB_STAGES`' stages
carries a flag, passed from `Shaper::shape`'s stage loop through `Layout` to
the runner's `per_syllable`:

| Stage | Features | Confined |
| --- | --- | --- |
| 0 | `locl ccmp nukt akhn` | yes |
| 1 | `rphf` | yes, and offered only at a base and halant with a base after them (`repha_positions`) |
| 2 | `pref` | yes |
| 3 | `rkrf abvf blwf half pstf vatu cjct` | yes; the reordering pause follows it |
| 4 | `abvs blws haln pres psts` | no |
| 5 | `locl ccmp` | yes |
| 6 | `rlig liga clig calt` | no |

Stages 5 and 6 were one stage of the default features; they are split so that
each stage is wholly one group or the other, `locl` and `ccmp` keeping the
confinement their group has and the other four losing it. A lookup run in a
confined stage matches its input inside the cluster it starts in and its
context outside it, as before, and a lookup a contextual rule names applies at
the positions the rule matched. The Joining and default plans set no clusters,
so nothing confines them, as before.

#### Dotted circles (FT-08.7)

*Defective clusters* and *Handling invalid combining marks*: a broken cluster
"is displayed with the stand-alone mark positioned on a dotted circle". In a
run of the published grammar, each broken cluster gets the face's U+25CC
glyph inserted **before** its mark, as the cluster's base, before `GSUB` —
the face's lookups then see a base and its mark, as they would for a typed
U+25CC — and the reordering pause puts a pre-base vowel in front of it, as
`SHBALI-1/14` draws `TALING` before the circle. The inserted glyph carries the
cluster of the mark it stands under, so the text a consumer rebuilds for the
cluster is the text typed, and it is marked inserted (`ShapedGlyph::inserted`)
so a consumer gives it no text of its own: `tinker_pdf::shaping`'s
`cluster_texts` gives a cluster's text to its first glyph that is not
inserted, a ligature is inserted only where every glyph it joined was, and
the writer the facade and the EPUB painter share draws each inserted glyph
inside a `/Span` whose `/ActualText` is empty (14.9.4), because no
`/ToUnicode` entry reads as nothing — a code it leaves out is one a reader
may read as a character of its choosing (9.10.2), and one a typed U+25CC
maps reads as that. A face that does not map U+25CC gets none, and the mark
is drawn as it stands.
Each circle is spent from `Limits::max_glyphs`, the ceiling `GSUB`'s own
growth is spent from, so a text of nothing but marks cannot double a run past
it: once the buffer reaches the ceiling a broken cluster takes none, and
`Warning::GlyphBudgetExceeded` says so under `GSUB`. This reverses a decision
milestone 5 recorded (below).

#### Default-ignorables (FT-08.8)

`DerivedCoreProperties.txt`'s `Default_Ignorable_Code_Point`, vendored at the
pinned 17.0.0 and compiled by `build.rs`, replaces the two joiners: every
default-ignorable character is mapped and carried through `GSUB`, and removed
after it with the joiners by `Buffer::delete_ignorable`; the variation
selectors are still consumed by `Shaper::map`. `CGJ` is one, so
`SHLANA-10/28` shapes as `SHLANA-10/29` once FT-08.5 keeps it inside its
cluster.

#### FT-08.1's causes, and what closes each

The causes in the table below are read from FT-08.1's trace, and the last
column names the change that closes each, or, where the vendored face cannot
draw what the fixture draws, the owner's ruling that keeps the row: under
H-146 nothing is declined, and such a row stays in `TRIAGE`, with the trace's
reason beside it, and in `PASSING`'s shortfall.

`crates/tinker-pdf-shape/src/trace.rs` is a test-only record of what
`Shaper::shape` does to a run: the buffer after `cmap`, after each `GSUB`
stage, after the reordering pause and after `GPOS`, and the buffer either side
of every lookup the runner runs. Its `#[ignore]`d
`every_unexplained_triage_row_is_traced` shapes the twenty-one rows of
`tests/text_rendering.rs`'s `TRIAGE` whose cause the tree did not record and
prints, per row, each stage's glyphs, syllables and categories; for each glyph
the fixture wants and the run lacks, every lookup of the face that can emit it,
directly or through a lookup its rules name, replayed over the buffer it saw
with the first place each rule stops matching, as the runner's own matcher
reports it; the same text shaped with the per-syllable confinement lifted, and
the lookups only that run applies; and, for a glyph drawn where the fixture
does not draw it, every mark lookup of the face that could attach it, with the
position each would give it beside the position it takes unattached. It
regenerates with `cargo test -p tinker-pdf-shape --lib -- --ignored
trace::tests::every_unexplained_triage_row_is_traced --exact --nocapture`.
`SHKNDA-2`'s six are not traced: `universal.rs` records their cause and its
price.

Each row `TRIAGE` holds is attributed to one mechanism:

| Rows | Mechanism | What the trace shows | Closed by |
| --- | --- | --- | --- |
| `SHLANA-2/2`, `/3`, `/4`; `SHLANA-7/17`; `SHLANA-8/5`, `/6`; `SHLANA-10/8`, `/30`, `/38`, `/39`, `/40`, `/42`, `/45`, `/46`, `/47` | A glyph the vendored face cannot produce from the text | Each case types U+1A7B and wants gid311 (`uni1A78`) at its place, and the fixture's outline for that glyph is gid311's, a cross, not gid314's, the glyph `cmap` gives U+1A7B. **No sequence of the face's `lana` lookups yields gid311 from U+1A7B**, and none of all its lookups does either: taken over every script, language system and feature, every alternate of an alternate set, and with every context set aside, no substitution of the face puts gid311 in a buffer that starts as any of the fifteen texts' glyphs. The face's only substitutions that make gid311 out of another glyph take gid23, gid23 and gid46, or gid293, and none of those is derivable from these texts. Where the order differs as well (`SHLANA-2/3`), it is the face's `abvs` lookup 68 moving gid314 after the vowel that follows it, a rule gid311 would not match | H-146: nothing is declined; the fifteen stay in `TRIAGE` and `PASSING`'s shortfall (FT-08.9) |
| `SHLANA-1/35`, `SHLANA-2/7`, `SHLANA-2/35`, `SHLANA-10/28`, `SHLANA-10/29` (`Advance`); `SHLANA-10/4` (`Offset`) | A mark attachment the fixture does not draw | The glyphs and their order are the fixture's. Each mark the fixture places elsewhere is where it is drawn **unattached** — at the pen, with no offset — and each mark stacked on it moves with it. The face's lookup 1 under `mark` is the only lookup that attaches it to its base, it applies as ISO/IEC 14496-22 states (the mark covered, the base the nearest glyph before it that is not a mark and covered, no lookup flag), and no mark lookup of the face attaches the mark where the fixture draws it. Each such syllable has a pre-base character typed after another of its marks, but cases of the same shape attach in their fixtures (`SHLANA-1/26`, `SHLANA-2/36`), so no rule the syllable's shape states separates them. `SHLANA-10/28` is `SHLANA-10/29`'s text with a `CGJ` typed in it, which stays inside its cluster and is removed after `GSUB` (FT-08.5, FT-08.8), so the two are drawn alike | No positioning change: the face's `GPOS`, applied as the standard states, cannot draw the fixture's positions. H-146: nothing is declined; the six stay in `TRIAGE` and `PASSING`'s shortfall, and `WITHIN_TOLERANCE` holds none of them (FT-08.10) |

Five rows reproduce and are not traced, each by the change that closed its
mechanism:

| Rows | Mechanism | What reproduces them | Closed by |
| --- | --- | --- | --- |
| `SHBALI-1/14`, `/15` | A broken cluster with no dotted circle | `KA ULU TALING` and `KA SUKU TALING`: each fixture ends with gid128, U+25CC in the face's `cmap`, which no lookup of the face emits. Under USE's grammar a pre-base vowel typed after an above or below vowel is a broken cluster of its own; the shaper inserts the dotted circle for it, and the reordering pause draws the vowel before the circle, as both fixtures draw it | FT-08.5's grammar, FT-08.7's dotted circle |
| `SHLANA-3/3`, `SHLANA-7/5` | A cluster boundary between a halant and the base it stacks | `U+1A43 U+1A60 U+1A7A U+1A3C` and `U+1A37 U+1A60 U+1A76 U+1A3E`: a mark is typed between `SAKOT` and its consonant. In the cluster Tai Tham keeps, the halant joins the next base across the dependents between them, so `blwf`'s lookup 13 forms the subjoined consonant and the `blws` lookups that follow from it apply. They are the only two cases in either corpus with a mark between a halant and its base | FT-08.5 |
| `SHLANA-4/2` | The presentation features confined to a cluster | `abvs` lookups 48 and 51 and `blws` lookup 71 move `U+1A58` past the next consonant, across a syllable boundary, because the presentation group applies to the whole run, as the specification has it | FT-08.6 |

#### The second cluster model: the OpenType Indic scripts (FT-08.11 to FT-08.14)

`SHKNDA-2`'s six are the case milestone 5 priced: a Kannada matra has to be
next to its base before the presentation features run, Tai Tham wants the
opposite order for the same shape (`SHLANA-2/6`), and no property separates
them. What separates them is which engine the script belongs to, and the
OpenType Indic specifications define that engine for nine scripts. The USE
specification's table of registered tags lists none of them.

- **The scripts it takes.** Bengali, Devanagari, Gujarati, Gurmukhi, Kannada,
  Malayalam, Odia, Tamil and Telugu: `Plan::Indic` is chosen for a run of one
  of them whose face declares its script under either registry tag, the
  version-2 (`knd2`) or the original (`knda`). A face declaring neither shapes
  under `DFLT` as before.
- **Its categories and syllables** (`indic.rs`, FT-08.11): *Find next syllable
  in the input* — the consonant syllable, the vowel-based syllable and the
  stand-alone cluster at a word's start, over consonant, vowel, nukta, halant,
  joiner, matra, syllable modifier and Vedic classes read from
  `Indic_Syllabic_Category` and `Indic_Positional_Category`. A sequence no
  pattern takes is a broken syllable and takes FT-08.7's dotted circle, as
  *Invalid combining marks* allows.
- **Base finding** (FT-08.13), *Reorder characters* step 1: from the end of
  the syllable backwards to the first consonant that has no below-base or
  post-base form and is not a pre-base reordering Ra, or to the first
  consonant; a syllable-initial Ra and halant is not a candidate when the
  syllable holds another consonant. Whether a consonant has a form is the
  face's: *Retrieving dynamic character properties* applies the feature with
  `locl` to the consonant and halant (`rphf`, `half`) or the halant and
  consonant (`pref`, `blwf`, `pstf`), and a ligature of the two with nothing
  else in context says it does. That is FT-08.12's would-substitute query on
  `Layout`, which answers without changing a buffer.
- **Per-position masks.** `rphf` at the syllable-initial Ra and halant only;
  `half` at the consonants before the base; `blwf`, `pstf` and `pref` at the
  halant and consonant pairs after it — each a mask bit, as `rphf`'s is today,
  so a feature reaches one position of a syllable and not all of it.
- **Initial reordering**, step 2: the matras are decomposed and moved by each
  script's *Character reordering classes* (Kannada's: `BeforeSubscript` for
  U+0CBE, U+0CBF, U+0CC1, U+0CC2, U+0CC6, U+0CCC, U+0CE2, U+0CE3;
  `AfterSubscript` for U+0CC3, U+0CC4, U+0CD5, U+0CD6), a pre-base matra
  before the first half form; step 3 puts a nukta before an adjacent halant.
- **The stage order** (*Shape glyph sequences*): `locl`; then `nukt`, `akhn`,
  `rphf`, `pref`, `blwf`, `half`, `pstf`, `cjct`, each its own stage over the
  syllable; final reordering; then `pres`, `abvs`, `blws`, `psts`, `haln` and
  `calt` together over the cluster; positioning (`kern`, `dist`, `abvm`,
  `blwm`) over the run.
- **Final reordering** (FT-08.14), step 4: a pre-base matra moved after the
  last standalone halant and before the main consonant; the reph to the
  position its script's class gives it — for Kannada U+0CB0's `After
  Postscript`, so through sub-steps 5 and 6 before the first post-base matra
  or modifier with a later class, or to the end of the syllable — in place of
  `move_repha`'s end of the syllable for every face, which stays only in the
  USE plan; and a glyph `pref` produced, before the main consonant.
- **Mark widths.** A spacing matra keeps the advance its face gives it, as
  `Plan::Universal`'s marks do today and `SHKNDA-3` requires.

#### Hangul (FT-08.15)

§3.12's arithmetic, in `unicode.rs`: a precomposed syllable `S` in
U+AC00–U+D7A3 is `LBase + (S − SBase) / NCount`, `VBase + ((S − SBase) %
NCount) / TCount` and, where `(S − SBase) % TCount` is not 0, `TBase` plus it,
with `SBase` U+AC00, `LBase` U+1100, `VBase` U+1161, `TBase` U+11A7, `TCount`
28 and `NCount` 588; the standard's worked example takes U+D4DB to U+1111
U+1171 U+11B6. `characters()` applies it, whatever the run's plan, to a
syllable the face has no glyph for when it has a glyph for every jamo, each
jamo keeping the syllable's cluster.

#### Canonical ordering (FT-08.16, H-145)

D108's reorderable pair — adjacent characters `A`, `B` with
`Canonical_Combining_Class(A) > Canonical_Combining_Class(B) > 0` — exchanged
until none is left is the Canonical Ordering Algorithm, and exchanging until
none is left is a stable sort of each run of characters whose class is not 0
by class: a starter is never crossed, and marks of one class keep their
order. `build.rs` compiles the classes from field 3 of `UnicodeData.txt`
(`unicode::combining_class`), and `characters()` sorts each such run after
decomposition in every run it decomposes, the runs the cluster models shape
(`unicode::canonical_order`), so a Brahmic run reaches the cluster model in
NFD wherever its face draws every part. A run already in order is read once
and left as it is; any other is sorted by the crate's one stable sort, on the
order of `n log n` comparisons where exchanging pairs one at a time takes
`n²`, and takes its smallest cluster, as a syllable `Buffer::reorder`
reorders does, so the run's clusters stay monotonic.

H-145 lets the ordering stand only where it loses no case `PASSING` counts.
The corpus's cases typed out of canonical order are eight Tai Tham ones, each
a class-230 mark typed before `SAKOT` (class 9). The cluster Tai Tham keeps
joins a halant to the next base across the dependents between them
(FT-08.5), so each shapes, glyph for glyph and position for position, as its
text in canonical order does, and each reproduces its fixture: none is lost
and none gained. `text_rendering.rs`'s
`the_cases_typed_out_of_canonical_order_keep_their_rows` holds the eight by
name.

#### Two decisions this reverses

- **"The choice is made from the text, never from a transcribed list of
  scripts"** (`Plan`, `shape.rs`). Both models are now chosen with a list:
  the published grammar for the scripts USE's table of registered tags names,
  and `Plan::Indic` for the nine scripts the Indic specifications define. Each
  list is the specification's own, transcribed with its source beside it; the
  text still chooses the plan's family (joining, Brahmic, default).
- **"This crate never inserts a glyph the text did not ask for"**
  ([features/fonts.md](../features/fonts.md)). FT-08.7 inserts U+25CC into a
  broken cluster, carrying the cluster's offset and no text of its own, so
  that extraction gives back what was typed.

### Milestones

1. **FT-08.1, the trace** (landed): `trace.rs`'s
   `every_unexplained_triage_row_is_traced`, read above.
2. **FT-08.3, this section.**
3. **FT-08.4, the categories.** `universal.rs`'s
   `every_use_category_is_the_published_tables` asserts a character of each
   class and subclass as the derivation and the overrides above give it, the
   four readings among them; `text_rendering.rs`'s `PASSING` and `TRIAGE` and
   `fingerprints.rs`'s `SHAPING` do not move.
4. **FT-08.5, the grammar.** `universal.rs` holds one test per cluster type,
   each on a sequence this section's patterns admit, and the corpus's own:
   `SHBALI-1/14`'s pre-base vowel a broken cluster, `SHBALI-3/1` a symbol
   cluster, `SHLANA-7/5`'s halant joining its base across a tone mark in the
   cluster Tai Tham keeps, `CGJ` inside a cluster, a forced cut after 31
   characters; `SHLANA-3/3` and `SHLANA-7/5` leave `TRIAGE` and their sections
   rise by them; no `PASSING` row falls.
5. **FT-08.6, the confinement.** `synthetic.rs`'s
   `a_confined_feature_does_not_reach_across_a_cluster`: a hand-built `blwf`
   ligature does not match across two clusters, and does with the confinement
   off, and an `abvs` one does; `SHLANA-3/3`, `SHLANA-4/2` and `SHLANA-7/5` are
   out of `TRIAGE` with the confinement kept; no `PASSING` row falls.
6. **FT-08.7, dotted circles.** `SHBALI-1/14` and `/15` leave `TRIAGE` and
   `SHBALI-1` reaches 22 of 22; `shaped_creation.rs`'s
   `a_broken_cluster_round_trips_without_its_dotted_circle` draws the circle
   and extracts the typed text without U+25CC, in the default and
   `bundled-fonts` builds; a face without U+25CC gets no circle; the
   `shape_text` fuzz corpus gains a Balinese broken cluster.
7. **FT-08.8, default-ignorables.** `shape.rs`'s
   `the_ignorable_characters_are_the_derived_property`;
   `text_rendering.rs`'s `a_grapheme_joiner_changes_nothing_but_itself`
   (`SHLANA-10/28` shapes as `SHLANA-10/29`); `ucd_version.rs` holds the new
   file to the pin.
8. **FT-08.9, the fifteen** (landed), under H-146: kept in `TRIAGE`, each
   marked `H-146` with the trace's reason beside it, `PASSING`'s shortfall
   unchanged.
9. **FT-08.10, the positions** (landed), under H-146 likewise: kept in
   `TRIAGE`, each marked `H-146` with the trace's reason beside it, and
   `WITHIN_TOLERANCE` gains no row.
10. **FT-08.11, the Indic frame** (landed). `indic.rs`'s tests, one per syllable type;
    `shape.rs`'s `an_indic_face_gets_the_indic_plan`; `PASSING`, `TRIAGE` and
    `SHAPING` do not move.
11. **FT-08.12, the query** (landed). `synthetic.rs`'s
    `would_substitute_answers_without_substituting`.
12. **FT-08.13, base finding and initial reordering** (landed). `SHKNDA-2` reaches 16
    of 16 with `SHKNDA-1` at 34 and `SHKNDA-3` at 31, every `SHBALI` and
    `SHLANA` row held; `indic.rs`'s base-finding tests over `NotoSansKannada`
    syllables; a Kannada `shape_text` fuzz seed.
13. **FT-08.14, final reordering** (landed). `indic.rs`'s
    `each_reph_position_is_the_specifications`; `SHKNDA-2/12` still passes.
14. **FT-08.15, Hangul** (landed). `unicode.rs`'s
    `a_hangul_syllable_decomposes_by_arithmetic`; `shaped_creation.rs`'s
    `a_syllable_the_face_cannot_draw_is_drawn_as_its_jamo`, in both builds.
15. **FT-08.16, canonical ordering** (landed). `unicode.rs`'s
    `marks_are_put_in_canonical_order`; `shape.rs`'s
    `a_brahmic_runs_marks_reach_the_cluster_model_in_canonical_order`;
    `text_rendering.rs`'s
    `the_cases_typed_out_of_canonical_order_keep_their_rows`; no `PASSING`
    row falls.
16. **FT-08.17, the fingerprint** (landed). `fingerprints.rs`'s
    `shaping_is_stable_across_targets` with `SHLANA-2`, `SHLANA-7`,
    `SHLANA-10` and Hangul syllables on a face built from their jamo added,
    and `LEAST_GLYPHS` the count the corpus shapes to, on Linux, Windows and
    `wasm32-wasip1`.
17. **FT-08.18a (landed) and FT-08.18b, the speed rows.** `benches/fonts.rs`
    shapes through both models: MS-04's Devanagari paragraph and
    `shape 1000 characters of Kannada` through the OpenType Indic model, and
    `shape 1000 characters of Tai Tham` through the Universal Shaping
    Engine's, each held before it is timed to a face that declares its
    script; the two new operations are listed unmeasured in `baseline.json`,
    and FT-08.18b takes the figures of all five in the timing phase.
18. **FT-08.19, the close** (landed). `every_section_this_crate_claims_is_whole`
    counts the sixteen Brahmic sections, eleven in `WHOLE` and five short by
    their `TRIAGE` rows alone, and
    `every_failing_case_says_which_of_three_things_is_wrong` holds the cases
    not reproduced to those rows; switching the OpenType Indic model off
    fails both. The FT-08 row leaves the roadmap with FT-08.18b's figures.

### Risks

| Risk | Mitigation |
| --- | --- |
| The published grammar and the Tai Tham corpus disagree, and a grammar fitted to Tai Tham would be a guess about every other USE script | The published grammar where the corpus agrees with it and for every script with no fixture; Tai Tham keeps the cluster the corpus adjudicates, by name, with the two changes the corpus states; the disagreement is a table above, so a later Tai Tham fixture or a revised specification reopens one row rather than a model |
| The Indic scripts with no fixture change model and are no more verified than before | They stay on [features/fonts.md](../features/fonts.md)'s shaped-and-unverified list until H-64's person-written cases arrive (FT-09) |
| A change of model moves the shaping fingerprint | Every `SHAPING` move is checked against the cases the step names as moving it and recorded again in that step where they account for it; a move they do not account for is a bug in the step (ruling 24) |
| A case the face cannot produce reads as a defect still to fix | H-146: nothing is declined; such a case stays in `TRIAGE` and `PASSING`'s shortfall, with the trace's reason |
| A second model costs time on every Brahmic run | FT-08.18 measures both models against P-26's targets in the timing phase |
| An inserted dotted circle reaches extracted text | It carries its cluster's offset and no text of its own, and is drawn inside a span whose `/ActualText` is empty; `shaped_creation.rs` extracts the typed text in both builds, beside a typed U+25CC too |
| The 31-character cut splits a cluster a reader would not | It is the specification's practical maximum; no case in either corpus comes near it |

## Variation-aware shaping

*For ROADMAP row FT-07a.* A variable face carries one design and the data that
moves it ([variable-fonts](variable-fonts.md)), and two parts of that data are
its layout tables': a `FeatureVariations` table in `GSUB` or `GPOS` replaces
a feature's lookups in a region of the design space, and `GDEF`'s item
variation store moves the `GPOS` values, anchors and ligature carets that name
a delta set. A run of such a face is shaped at an instance — the coordinates
FT-05 draws the face at — by applying both, and its advances, or in a column
the metrics it stands on, are the instance's. The rules are read from
OpenType 1.9.1: *OpenType Layout Common Table Formats* ('FeatureVariations
table', 'Device and VariationIndex tables'), the `GPOS` and `GDEF` chapters'
sections on font variations, the `fvar` chapter, the feature registry's
`rvrn` and the *OpenType Font Variations Overview*; from no implementation
(ruling 21). The arithmetic is FT-05's numeric model, called as it stands.

### Scope

- **Coordinates in** (FT-07a.4): `Shaper::with_coordinates`, the normalised
  2.14 coordinates FT-05's `Location` holds, after `avar`, one an axis in
  `fvar`'s order.
- **`FeatureVariations`** (FT-07a.2) in `GSUB` and `GPOS`: which record a
  position selects, every condition format the edition defines, and the
  feature tables its substitution table replaces, wherever the crate resolves
  a feature; and **`rvrn`**, the registry's required variation alternates.
- **`VariationIndex` deltas** (FT-07a.3) in value records, anchors and
  ligature carets, from `GDEF`'s item variation store, in integers.
- **A run's advances at the instance** (FT-07a.4): `HVAR`'s, or a `glyf`
  face's phantom points', as a static instance's `hmtx` carries them.
- **A column's metrics at the instance** (FT-07b.7): advance heights from
  `VVAR` or the phantom points, vertical origins from the phantom points or
  `VVAR` over a `VORG`, as a static instance's `vmtx` and `VORG` carry them,
  and half the instance's widths.
- **The producers** (FT-07a.5): every path that draws a variable face at an
  instance shapes what it draws at the same coordinates.
- **The proof**: the fuzz targets at the edges of the design space, the
  fingerprint (FT-07a.6), the speed row (FT-07a.7a, FT-07a.7b) and H-64's
  person-written expectations (FT-07a.8).

### Non-goals

- **Hinting `Device` tables.** A `Device` table, `deltaFormat` 1, 2 or 3,
  corrects a value at one pixel size, and this crate's output is in font units
  with no size to evaluate one at; it moves nothing, as in a face that does
  not vary. The chapter puts `Device` tables in non-variable fonts and
  `VariationIndex` tables in variable ones ("variable fonts cannot use device
  tables"), so a variable face's values are all reached.
- **Anchor and caret format 2**, a contour point: the crate reads no outline,
  and the `GPOS` chapter asks a variable font to state every varied position
  "directly as X and Y values", which formats 1 and 3 are.
- **AAT's `kerx` variation vectors**, a subtable's `tupleCount` above 0, and
  its attachments' control points at an instance: *AAT shaping*'s
  (*Variation vectors*), read at the coordinates this section threads
  through the shaper. A `morx` and a `trak` carry no variation data.
- **A Graphite run's metrics at an instance.** A Graphite description states
  no variation data, and a run the shaper takes through a face's passes reads
  the face's own `hmtx` and `glyf`. A producer shapes the static instance it
  draws (*The producers*), whose `hmtx` and `glyf` are the instance's, so a
  book's Graphite run at an instance is set at the instance's advances and
  boxes.
- **`MVAR` and `BASE`**: neither holds a quantity a run is shaped by. `JSTF`
  names lookups by index, which no feature variation reaches, and its
  `JstfMax` lookups' values take their deltas through the runner below when
  FT-07e.3 runs them.

### Design

#### The coordinates, and the axes they are read on

`Shaper::with_coordinates(&[i16])` takes the coordinates FT-05's
`DesignSpace::location` gives (`Location::coordinates`): one 2.14 value an
axis, in `fvar`'s order, already through `avar` — "this exact value must be
used when comparing with axis range values specified in a condition table"
(overview, 'Coordinate Scales and Normalization'). A coordinate past the end
of the slice is the axis's default, zero, as a `Location` reads one. The
shaper reads nothing about user coordinates: normalising is FT-05's, once.

A face's axes are its `fvar`'s, read by `DesignSpace::read` — the variation
crate's one reader of the table. Three faces are not variable, and their
variation data is not read: one whose `fvar` has no axes, which the `fvar`
chapter says "must be treated as a non-variable font; any variation-specific
tables or data is ignored"; one whose `fvar` or `avar` the reader refuses,
which FT-05 draws at its default; and one with no `fvar` shaped with no
coordinates. The `GPOS` chapter says the same of a value: "A VariationIndex
table will be ignored ... if the font is not a variable font". A refused
`fvar` is named where it matters — where the face's `GSUB` or `GPOS` carries a
`FeatureVariations` or its `GDEF` a store, or coordinates were given
(`Warning::VariationDataRefused`, `table` `fvar`).

**A face with no `fvar` given coordinates** is read as an instance of a
design space of as many axes as coordinates. That is a static instance FT-05's
instancer wrote: it drops `fvar`, `gvar` and `HVAR` and copies `GSUB`,
`GPOS` and `GDEF` as they are, their variation data unapplied
([variable-fonts](variable-fonts.md), 'The static instancer'), so its layout
tables are its source's, its axes its source's, and its `hmtx` and outlines
already the instance's. Shaped at the coordinates it was written at, its
lookups are selected and its values moved exactly as the source's are; that
is how the producers shape (*The producers*).

#### No coordinates

**Shaping with no coordinates is shaping the face as it stands: its values as
written, no delta applied, `hmtx`'s advances — and its feature variations at
the default instance**, the zeros a `Location` reads for every axis. The
second half is the specification's: the default instance is a position in
the design space like any other, and the first record whose conditions hold
there is selected. So **a record whose conditions hold at the default starts
applying wherever a variable face is shaped, form fields included** —
`fill.rs` shapes a field's value in the program the PDF embeds, which names
no instance, and that program's records holding at the default select
their feature tables there. No committed face carries such a record. The
first half is how FT-05 draws a face it is given no instance of: an embedded
variable face, and a book's run at its face's default, draw the face's
tables as they are, and a region whose peak is zero on every axis — which
FT-05's model applies at the default location — moves a value only where
coordinates are given, as it moves an outline only in a static instance.

#### Which record a position selects

A `GSUB` or `GPOS` of version 1.1 carries a `FeatureVariations` at its
`Offset32` (chapter 2, 'FeatureVariations table'). Each table selects its
own record, at the run's coordinates or the default's, once a run:

1. **The table.** `majorVersion` 1; any other is not read, its features
   resolved through the feature list as written
   (`Warning::FeatureVariationsNotRead`). A minor version is a compatible
   extension and is read.
2. **The order.** "Condition sets are evaluated in order ... When the first
   match is found, the corresponding feature table substitution table is
   used"; records are read in their array's order and the walk stops at the
   first that is used.
3. **A condition set.** A `conditionSetOffset` of 0 "is treated as the
   universal condition: all contexts are matched", and a set of no conditions
   "matches all contexts". The conditions of a set "are conjunctively related
   (boolean AND)", read in order, the set failing at the first that fails.
4. **The condition formats.** The edition defines one: "Currently, one
   format is defined: ConditionTableFormat1". Format 1 names an axis by
   index and holds when "the currently-selected variation instance has a
   value for the given axis that is greater than or equal to the
   filterRangeMinValue, and that is less than or equal to the
   filterRangeMaxValue": `min ≤ c ≤ max` on the 2.14 integers, **a
   coordinate on either bound holding**. An `axisIndex` at or past the
   face's axis count makes the record "ignored". Any other format: "it
   should fail to match the condition set, but continue to test other
   condition sets". Each of these two, and a condition table whose bytes run
   past the table, is a condition the crate cannot read: its set fails, the
   walk goes on, and the first such record of the run is named
   (`Warning::VariationRecordRefused`).
5. **The substitution table.** A record whose set matches is a candidate. A
   `featureTableSubstitutionOffset` of 0 means "no substitutions are made":
   the record is used, and replaces nothing. Otherwise its table's
   `majorVersion` must be 1 — "If the version of the FeatureTableSubtitution
   table is not supported, then this feature variation record is rejected and
   processing will move to the next feature variation record" — and its
   records must be in "increasing order of the FeatureIndex values, and no
   two records may have the same FeatureIndex value", each alternate feature
   table inside the table; a candidate that breaks either is rejected and
   named the same way, the walk going on.
6. **None selected.** Where no record is used, the feature list's tables
   apply, which the chapter says of "conditions [that] do not match any of
   the conditions for variation".

#### What a record replaces

A selected record's substitution table revises "the set of feature tables
obtained by default via the LangSys table": for each feature index a
language system names, its records are read in order, the first whose
`featureIndex` is the index replacing that feature's table with "the
alternate feature table at the offset given in the record", a record of a
higher index ending the search with no substitution. The tag, and a
language system's required feature, stay as they are: "An alternate feature
table maintains the same feature tag association as the default feature
table". Since the records are ascending, the search is a bisection.

`LayoutTable::feature(index)` answers a feature index through the table's
selected record, and every place the crate resolves a feature reads it:
`lookups_for_masked` — every substitution stage, positioning, `rvrn`, the
vertical alternates' and `valt`'s probes — and the OpenType Indic model's
probe of a face's forms (`Layout::would_substitute`). A `Plans` entry is a
function of the record as of the rest of its key, so the record selected is
part of a plan's key; a lookup's coverage index is not, the lookup list
being the same at every position.

`Layout::at(coordinates, limits)` is where a layout is placed: it selects
each table's record and keeps the coordinates for positioning. A `Layout`
read by `Layout::parse` and never placed resolves its features through the
feature list as written; `Shaper::shape` places its layout at the run's
coordinates, or the default's, before anything is resolved.

#### `rvrn`

The registry's 'Required Variation Alternates': "Application of the 'rvrn'
feature is mandatory in implementations that support OpenType Font Variations
whenever a variable font is in use", it "should be processed early in GSUB
processing, before application of the localized forms feature or features
related to shaping of complex scripts or discretionary typographic effects",
and "only single substitution (GSUB type 1) lookups are processed; any other
lookup types are ignored". So, for a variable face:

- **`rvrn` is a stage of its own, before every other `GSUB` stage**: after
  the mapping — `cmap`, the variation selectors, and the dotted circle under
  a broken cluster's mark — and before the OpenType Indic model puts its
  syllables in place, whose probes then see the alternates. Every plan takes
  it, the plan a caller names with `Shaper::with_features` included, and no
  setting removes it: the registry has it "not directly exposed to user
  control".
- **Its lookups** are the features tagged `rvrn` that the run's language
  system names, resolved through the selected record as every feature is,
  and not its required feature, which the stages after it run. Where that
  language system names none, the first feature record tagged `rvrn` in the
  feature list: the registry's record for "language-independent results",
  which it asks a face to put first. A lookup whose type, once its
  extension is followed, is not 1 is passed over in silence, as the registry
  says.
- **A face that does not vary** runs no `rvrn`, and `GPOS` never runs one.

#### Deltas, in integers

A delta is FT-05's: the store `ItemVariationStore::parse` reads from `GDEF`'s
`itemVarStoreOffset` (version 1.3), its region scalars at the coordinates
`ItemVariationStore::region_scalars` computes once a run (the model's step
6), and a delta set's net adjustment, its row of deltas each times its
region's scalar summed exactly in 16.16 (steps 7 and 8), which
`ItemVariationData::delta` computes — the one evaluator, which
`ItemVariationStore::delta` itself calls, so the shaper has no twin of it. A
value is its `FWORD` plus its net adjustment, **rounded once to whole font
units, a half rounding toward +∞** — `floor(v + ½)`, the model's step 9, the
rounding a static instance writes with — so the crate keeps
`#![deny(clippy::float_arithmetic)]` and adds no number a float made. The
overview's "rounding should be done only when the final result is used" is
read item by item: each value a `VariationIndex` names is an item, and its
final result is the integer the value record, anchor or caret applies.

- **What adds nothing**: a `VariationIndex` naming the delta set
  `0xFFFF`/`0xFFFF`, "no variation"; one whose outer index names a NULL data
  subtable; a `Device` table of a hinting format, or of a format the chapter
  reserves; and every value of a face that does not vary, or of one shaped
  with no coordinates.
- **What is refused**: a store the reader refuses — a format other than 1,
  a region list or subtable past the store, 32 768 regions or more — or
  whose region list's axis count is not the face's; and a delta set past
  the store — an outer index past its subtables, an inner one past a
  subtable's rows. Each adds nothing, and the first of a run is named with
  the reader's own reason (`Warning::VariationDataRefused`, `table` `GDEF`).

`Deltas` is the evaluator, public because a caret is read by a consumer:
`Layout::deltas` makes one at a placed layout's coordinates,
`Deltas::adjustment` answers what a `Device` or `VariationIndex` table adds
to the value it is attached to, and `Deltas::warnings` says what it
refused. It keeps each data subtable as first read, so a subtable's region
indices are read once a run.

#### Where a delta applies

- **Value records** (`GPOS`, 'ValueRecord'): each of `XPlacement`,
  `YPlacement`, `XAdvance` and `YAdvance` whose format bit `0x0010`,
  `0x0020`, `0x0040` or `0x0080` names a table takes that table's delta,
  the offset measured "from beginning of the immediate parent table
  (SinglePos or PairPosFormat2 lookup subtable, PairSet table within a
  PairPosFormat1 lookup subtable)". A device bit set where its value's bit is
  not adds the delta to a value of zero — the record states the adjustment
  and nothing else. The record then adds as any value record adds, along a
  line and down a column alike: single and pair adjustments, and every
  contextual rule that reaches them.
- **Anchors** of format 3 (`GPOS`, 'Anchor format 3'): `xCoordinate` and
  `yCoordinate` each take the delta of the table its offset names, "from
  beginning of Anchor table": every attachment — cursive entry and exit,
  mark to base, mark to ligature and mark to mark — meets the varied
  anchors.
- **Ligature carets** of format 3 (`GDEF`, 'CaretValueFormat3'): its
  `coordinate` takes the delta of the table its `deviceOffset` names, "from
  beginning of CaretValue table". `Caret::at(&mut Deltas)` gives a caret's
  position at the instance; nothing in the crate places a caret, so the
  consumer asks.
- **`JstfMax`** lookups run through the same runner, so their values take
  the same deltas (*Justification*).

#### A run's advances

The advances are filled after substitution, from **the instance's
metrics**: `hmtx`'s advance plus `HVAR`'s advance delta, through its
advance map or the glyph id as its implicit inner index (FT-05's
`Hvar::advance_index`), evaluated as a `GDEF` delta is; where the face has no
`HVAR`, a `glyf` face's phantom points moved by `gvar` there
(`glyf::phantom_points_at`), the second's x less the first's — which is
FT-05's rule, "The phantom points give the advance and side bearings where
`HVAR` is absent"; and where it has neither, `hmtx`'s. The 16.16 sum is
rounded once, a half rounding toward +∞, and held to 0 to 65 535 as an
`hmtx` entry is: so **a run at an instance takes the advances the static
instance FT-05 writes there carries**, which a test holds glyph by glyph. A
glyph past `maxp`'s count takes the last glyph's, as it takes the static
instance's last long metric, and a face whose `hmtx` gives no advance keeps
its own, as its static instance copies it. A phantom-point advance is
computed once a glyph a run. `HVAR` refused, a
`gvar` refused, or a glyph's phantom points refused gives `hmtx`'s advance and
is named once a run (`Warning::VariationDataRefused`, `table` `HVAR` or
`gvar`). The advance fill is shared by a run shaped through OpenType Layout
and one shaped through a face's AAT chain or its `kerx`. With no coordinates
the advances are `hmtx`'s.

#### A column's metrics

An upright run stands on **the instance's metrics**, each by the rule FT-05
writes the static instance's `vmtx` and `VORG` with:

| Metric | Where it comes from |
| --- | --- |
| Advance height | `vmtx`'s plus `VVAR`'s advance delta, through its advance map or the glyph id; with no `VVAR`, the third phantom point's y less the fourth's, as `gvar` moves them; with neither, `vmtx`'s |
| Vertical origin's y, a face of `glyf` outlines | the third phantom point's y as `gvar` moves it, with a `VVAR` or without: the point stands at the default where the glyph's top and its top side bearing put it, and a top that moves without it leaves it there; with no `gvar`, the face's own |
| Vertical origin's y, a `VORG` and no `glyf` | `VORG`'s plus the delta `VVAR`'s origin map names; with no such map, which alone gives an origin a delta, `VORG`'s |
| Vertical origin's x | half the instance's advance width (*A run's advances*), rounded down |

Each 16.16 sum is rounded once, a half rounding toward +∞, and held to the
range of the entry it is written in, so **a column at an instance stands on
what the static instance FT-05 writes there states**, which a test holds
glyph by glyph. A glyph whose height or origin the face does not state is
synthesized at every instance as at the default, and only its width moves; a
CFF2 face with no `VORG` states none of its origins, its outlines being read
for no metric. A glyph past `maxp`'s count takes the last glyph's height and
width, and an origin nothing moves.

**At the default instance a column is the face as it stands**, its metrics as
written and no variation table read: with no coordinates, and with every
coordinate zero.

A run reads each glyph's phantom points once, whichever of its width, height
and origin asks for them, and keeps a glyph's metrics once computed. A
`VVAR` or a `gvar` refused, a map or a delta set past the store, and a
glyph's points refused leave the metrics they would have moved where the face
has them, the other tables moving theirs, and are named once a run
(`Warning::VariationDataRefused`, `table` `VVAR` or `gvar`).
`Shaper::vertical_metrics` and `Shaper::column_metrics` answer at the
shaper's coordinates, for a consumer that takes these metrics off what a run
says.

#### The producers

**A producer shapes what it draws, at the coordinates it drew it at.**

- **Books** (FT-05.15): a run whose face varies is drawn in the static
  instance `FaceSet::instance_for` wrote, and that instance keeps the
  coordinates it was written at (`EmbeddedFace::coordinates`, empty for a
  face the book declared). Measuring a run (`BookMetrics`), drawing it
  (`epub/paint.rs`) and drawing an SVG image's text in a book face
  (`epub/svg.rs`) each make their shaper over the face they draw with those
  coordinates. So the run's lookups are the variable face's at the instance,
  its advances the instance's `hmtx`, and a Graphite or AAT run the
  instance's metrics; and what was measured is what is drawn, one shaper
  answering both.
- **Documents** (FT-05.12): `shaping::at_instance(program, &FontInstance)`
  writes the static instance `DocumentBuilder::add_cid_font_at` embeds — the
  same bytes, the instancer being deterministic — and gives it with its
  coordinates. A caller registers that program and shapes it at those
  coordinates through `shaping::write_run`; or registers the variable
  program with `add_cid_font_at` and shapes it at the same coordinates, which
  for a run of OpenType Layout gives the same glyphs and positions, since the
  static instance's `hmtx` is the advances the variable face takes there.
- **Form fields** shape the program a PDF embeds, which has no instance,
  with no coordinates; their variation records at the default apply as *No
  coordinates* says.

#### Bounds

Ruling 1 bounds the work a hostile face can ask for, in `Limits`:

- **`Limits::max_variation_reads`**: how many entries of a face's variation
  data one reader may read in a run. The readers are each table's selection
  — a record, a condition and a substitution record counting one each —
  `GDEF`'s store, `HVAR`'s and, in a column, `VVAR`'s — each region's axis,
  each region index of a data subtable and each delta of a row counting one —
  and the phantom points, each a glyph's decoded point deltas, as FT-05
  counts them; and, for a face shaped through its AAT tables, `kerx`'s
  vectors and the control points `gvar` moves for its attachments (*AAT
  shaping*, *Variation vectors*). Each reader reads under its own allowance,
  so a run reads at most eight times it: two selections, three stores, the
  phantom points, the vectors and the control points. **One million, or four
  thousand a glyph where that is more**, scaled by `Limits::for_glyphs` — by
  a run's glyphs, and by the face's for the view `Shaper::column_metrics`
  gives, which reads each once: a shipped face's selection reads a few dozen
  entries, its store a few thousand a run, and a phantom point a few
  thousand a glyph. Past it the reader stops where it stands — a selection
  selects no record and the feature list's tables apply, a store and the
  phantom points add nothing more — and names the table once
  (`Warning::VariationBudgetExceeded`).
- **FT-05's own bounds** hold underneath: fewer than 32 768 regions, 64
  axes, every subtable and row inside its store, each glyph's point deltas
  under `MAX_GLYPH_DELTA_WORK`.
- **The warnings** are one a table a run for each kind, the first: a face
  that refuses a hundred thousand delta sets is named once, so the warning
  list, which the crate keeps free of repeats, cannot become the denial of
  service.

A substitution table's records, which a lookup bisects, are checked ascending
once a run under the same allowance, so a table of 65 535 records costs a
run its walk once and each feature a bisection.

#### Warnings

| Warning | Fires where |
| --- | --- |
| `FeatureVariationsNotRead { table }` | the table's `FeatureVariations` is of another major version, or its header runs past the table |
| `VariationRecordRefused { table, record }` | the first record of a run's selection whose condition cannot be read or whose substitution table is rejected |
| `VariationDataRefused { table, error }` | the first refusal of a run by the variation reader of `fvar`, `GDEF`'s store, `HVAR`, `VVAR` or `gvar`, with its `VariationError` |
| `VariationBudgetExceeded { table }` | the reader of that table's variation data reached `Limits::max_variation_reads` |

#### What H-64's person writes for (FT-07a.8)

A case of *Person-written expectations*' format, with this section's two
keywords, by the format's extension rule:

| Case keyword | Value | Required |
| --- | --- | --- |
| `instance` | the instance the case is shaped at, as user coordinates, `wght=700 wdth=75`, each a tag of four characters and a decimal number; FT-05 normalises them through the face's `fvar` and `avar` (`DesignSpace::location`), a named instance written as its coordinates | yes |
| `verifies` | what the case verifies, one of `gsub-variations`, `gpos-variations`, `single`, `pair` and `anchor` | yes |

The bar is `tests/variations.rs`'s `person_written_expectations_hold`, which
reads `data/variations`' cases, shapes each at its instance as a consumer
does and compares it as the format says, and asserts how many cases verify
each of the five, so a set that shrinks cannot read as one that passes.

### Milestones

1. **FT-07a.1, this section.** Its exit is the section.
2. **FT-07a.2, feature variations.** `synthetic.rs`:
   `feature_variations_substitute_where_their_conditions_hold`, in place of
   `feature_variations_are_surfaced_and_not_applied` — in `GSUB` and in
   `GPOS`, inside a record's ranges its alternate feature runs, on each bound
   of a range it runs, outside them the default feature, a universal record
   and a record that substitutes nothing end the walk, and a face with no
   variations is unchanged at any coordinates;
   `a_condition_this_crate_cannot_read_fails_its_set_and_is_named` (another
   format, an axis past the face's, a substitution table of another version
   or out of order, the budget reached); and
   `rvrn_runs_first_and_only_its_single_substitutions`. The `shape` fuzz
   target resolves features at each axis's minimum, default and maximum, and
   its seed `fuzz/corpus/shape/feature-variations` is written by
   `write_the_fuzz_seeds`.
3. **FT-07a.3, the deltas.** `synthetic.rs`:
   `variation_deltas_move_values_anchors_and_carets` — a single and a pair
   adjustment, a mark's and a base's anchors and a caret, each moved by the
   delta the test computes from the store's regions at three instances, and
   not at all at the default or with no coordinates;
   `a_hinting_device_table_moves_nothing`; and
   `a_delta_set_past_the_store_adds_nothing_and_is_named`. `aots.rs` and
   `text_rendering.rs` unchanged; the `shape` fuzz target positions at its
   three positions, its seed `fuzz/corpus/shape/variation-deltas`.
4. **FT-07a.4, the shaper at an instance.** `tests/variations.rs`:
   `a_run_at_an_instance_takes_its_advances_and_its_varied_lookups` — a
   synthetic variable face shaped at named and arbitrary instances gives the
   glyphs FT-07a.2 selects and the positions the test computes from its
   `HVAR` and the deltas, and with no coordinates shapes as the face stands;
   `a_run_at_an_instance_takes_its_static_instances_advances` — every
   glyph's advance at three instances is the `hmtx` advance of the static
   instance `tinker_pdf_font::instantiate` writes there, through `HVAR` and
   through phantom points, and the static instance shaped at the same
   coordinates gives the same run; and
   `a_face_with_no_variation_data_is_shaped_as_it_stands_at_any_coordinates`.
   The `shape_text` fuzz target shapes each paragraph at its face's
   extremes too.
5. **FT-07a.5, the producers.** `shaped_creation.rs`'s
   `a_run_at_an_instance_is_drawn_where_it_was_shaped` and `epub_shaped.rs`'s
   `a_variable_face_is_measured_and_drawn_at_its_instance`: a pair whose
   kerning varies sits where the test computes for the instance in the
   written PDF, and the line's measured width equals its drawn one; in the
   default and `bundled-fonts` builds; `epub_shaped.rs`'s
   `the_shaped_page_renders_to_the_bytes_it_always_did` unchanged, and
   `fill.rs` unchanged.
6. **FT-07a.6, the fingerprint.** `fingerprints.rs`'s
   `varied_shaping_is_stable_across_targets`: a synthetic variable face with
   feature variations, varied `GPOS` and `HVAR` shaped at several instances,
   checked for how much it shaped and moved before hashing, folded into
   `VARIED`, on Linux, Windows and `wasm32-wasip1`; `SHAPING` and `BIDI`
   unchanged; `xtask/src/determinism.rs`'s roster names the test.
7. **FT-07a.7a and FT-07a.7b, the speed row.** `shape a paragraph at a
   variable instance` in MS-04's fonts group, through a face the benches
   generate whose feature variations, kerning, mark anchors and advances all
   vary, at an instance it does not name; held to one list with
   `baseline.json` by `xtask/src/bench.rs`'s
   `the_committed_baseline_agrees_with_the_tree`, its figure taken in the
   timing phase.
8. **FT-07a.8, the person's expectations** (with H-64).
   `tests/variations.rs`'s `person_written_expectations_hold` passes every
   case under `crates/tinker-pdf-shape/data/variations`, the count of each
   `verifies` value asserted; `docs/features/fonts.md` names each feature's
   cases and who wrote them.

### Risks

| Risk | Mitigation |
| --- | --- |
| A coordinate on a range's bound is read the other way round | The chapter's comparison, `≥` its minimum and `≤` its maximum, on the exact 2.14 value FT-05 stores, never a fraction; FT-07a.2's test puts a coordinate on each bound |
| Two evaluators of the store disagree in the last bit — the shaper's and FT-05's, or a run's advances and its static instance's `hmtx` | One evaluator, `ItemVariationData::delta`, which FT-05's own `ItemVariationStore::delta` calls; one rounding; FT-07a.4 holds every advance at three instances to the static instance's `hmtx`, and FT-07b.7 every glyph's metrics in a column to the static instance's |
| A hostile store's region and delta-set counts, or a `FeatureVariations` of a million records, make the walk the denial of service | `Limits::max_variation_reads`, beside the crate's other ceilings, under FT-05's own bounds; a substitution table checked ascending once and bisected after; the `shape` and `shape_text` fuzz targets at the design space's edges |
| Feature variations at the default change a variable face's shaping with no coordinates | Only where a record holds at the default, which the specification asks for; no committed face carries one, and `aots.rs`, `text_rendering.rs` and `SHAPING` do not move |
| A producer measures one program and draws another | Every producer shapes the program it draws at the coordinates it drew it at; `shaped_creation.rs` and `epub_shaped.rs` compare the measured line with the drawn one |
| A static instance's variation data applied where its source is unknown | Only where a caller gives coordinates; with none, a face without `fvar` is not variable, as the chapter has it |
| Variation data applied to a face that does not vary | Read only where the face's `fvar` names axes or coordinates name them for a face with no `fvar`; a refused `fvar` is named and its data left alone |
| The person-written bar is wired before a case exists, and reads as passing | Its count per feature is asserted, so an empty or shrinking set fails it (FT-07a.8, with H-64) |

## AAT shaping

*For ROADMAP row FT-07c.* A face built for Apple's layout carries its
substitutions in `morx`, its kerning in `kerx` and its tracking in `trak`,
and may carry no `GSUB` or `GPOS` at all; such a face is shaped through its
`morx` chain. This section reads the four tables, clause by clause, from Apple's
*TrueType Reference Manual* (chapter 6, `morx`, `kerx`, `trak`, `feat` and
`ankr`, with its *AAT special tables* chapter for lookup and state tables, and
appendix F, the *Font Feature Registry*), and from nothing else (ruling 21);
settles where they run beside OpenType Layout, how a caller's features reach
them, how `trak` gets a size, and what clusters, warnings and ceilings they
keep; lists the manual's worked examples for each state machine; and names
the text-rendering-tests sections the suite will run.

### Scope

- **`morx`** (FT-07c.4 to FT-07c.10): the chain, its feature entries and
  sub-feature flags, subtable coverage, and the five subtable types —
  rearrangement (0), contextual (1), ligature (2), noncontextual (4) and
  insertion (5) — over the shared lookup tables and extended state tables.
- **`kerx`** (FT-07c.11 to FT-07c.14): its pair formats 0, 2 and 6, its
  state-machine formats 1 (contextual kerning) and 4 (attachment), with
  `ankr` and a glyph's TrueType points for format 4; and, at an instance,
  its variation vectors and its attachments' points as `gvar` moves them
  (FT-07c.21).
- **`trak`** (FT-07c.15, FT-07c.16): the normal track at the size the
  consumer passes.
- **`feat`**: which feature settings are exclusive, read for the chain.
- **The test sections** (FT-07c.3) and the proof: fuzzing, the fingerprint,
  the speed row and the count of worked examples (FT-07c.17 to FT-07c.20).

### Non-goals

- **`mort`**, the predecessor table, which no row names: a face carrying
  `mort` and no `morx` is shaped as if unshaped and the run says so by name,
  as the manual has a face with both ignore `mort` ("If a font has both a
  'mort' table and a 'morx' (extended metamorphosis) table, the 'mort' table
  is ignored").
- **Vertical** `kerx` subtables and `trak`'s vertical data are FT-07b's;
  until that row lands each is refused by name where a run meets it.
- **The `kern` table**, TrueType's original kerning table, whose format 1 is a
  state machine of its own encoding; no row here reads it.
- **`ltag` and the Language Tag feature** (type 39): no run states a language
  to the chain, so its selector stays 0, "no change".
- **`just`, `opbd`, `lcar`, `prop`, `bsln` and the other AAT tables**: none
  shapes a glyph run; justification is FT-07e's.
- **A precedence that changes a face carrying OpenType Layout**: a price for
  the owner, never chosen here (*Precedence*).

### Design

#### Precedence

**A face carrying `GSUB` or `GPOS` is shaped through OpenType Layout exactly
as today, whatever AAT tables it carries beside them; a face carrying neither
is shaped through its AAT tables** — `morx` for substitution, `kerx` for
positioning and `trak` for tracking, each where it has it. So `GSUB` runs where
a face has it and `morx` only where it has none, and `GPOS` likewise before
`kerx`; and a face with `GSUB` and `kerx` but no `GPOS` is not kerned by
`kerx`, which would change a face that carries OpenType Layout. No committed
face carries an AAT table, so no committed digest moves (FT-07c.10).

#### Lookup tables and state tables

**Lookup tables** (*AAT special tables*, "Lookup Tables") come in formats 0
(simple array), 2 (segment single), 4 (segment array, its value a 16-bit
offset "from the start of the table"), 6 (single table), 8 (trimmed array) and
10 (extended trimmed array, `unitSize` 1, 2, 4 or 8). A binary-search header's
`searchRange`, `entrySelector` and `rangeShift` "are no longer used", and a
unit whose glyph is `0xFFFF` is the search's guard, no entry; a format-0 array
is as long as its table allows. A glyph a class lookup does not cover is class
1, *out of bounds*. In `morx`, "a value of 0 returned from a table lookup [is]
to mean 'do nothing' or 'make no substitution'".

**Extended state tables** ("Extended State Tables"): an `STXHeader` of
`nClasses` and the offsets of the class table — a lookup table of 16-bit
classes — the state array, `nClasses` 16-bit entry indices a state, and the
entry table, whose entries' size is the subtable type's. Classes 0 to 3 are
predefined: 0 *end of text*, 1 *out of bounds*, 2 *deleted glyph* (glyph
`0xFFFF`) and 3 *end of line*. One driver runs every machine: from state 0,
*start of text*, it reads the class of the glyph at the current position,
takes that state's entry, acts, moves to the entry's state, and advances unless
the entry's `dontAdvance` flag is set; past the last glyph it takes the
current state's *end of text* entry once, its `dontAdvance` meaning nothing
there. State 1, *start of line*, is never the initial state: a run is not a
line.

#### `morx`

**The chain** ("Table Format"): a `morx` of version 2 or 3 holds chains, each
a `defaultFlags`, its feature entries and its subtables; version 3's subtable
glyph coverage arrays are an optimisation the manual makes optional ("the
subtable may be skipped") and are not read, so a wrong one costs no glyph.
The sub-feature flags start at `defaultFlags`; each feature entry whose
feature and setting are requested sets `flags = (flags & disableFlags) |
enableFlags`, entries in table order, "Entries that are located later in the
feature table take precedence over earlier entries"; and a subtable runs where
its `subFeatureFlags` and the flags share a bit.

**Requests from a caller** (FT-07c.5). On the AAT path `Shaper::with_settings`
requests, for each tag set above 0, its feature's on-setting, and for each tag
set to 0 the off-setting of a non-exclusive feature — the on-setting plus one,
the registry's pairing — and nothing for an exclusive one, whose chain
defaults then stand. A feature `feat` marks exclusive (`featureFlags` bit 15)
takes the last setting requested of it, its siblings not requested.
`Shaper::with_features` replaces the plan: the flags start at 0, not at
`defaultFlags`, and each named tag requests its on-setting, so
`with_features(&[], &[])` runs no subtable. The crate's default OpenType
features are not requested on the AAT path: the chain's `defaultFlags` are the
face's own statement of its defaults. A tag with no row below is requested of
nothing and recorded once a run.

**The mapping** is this engine's, read by meaning from two published
registries: Apple's *Font Feature Registry* (appendix F), whose *Stylistic
Alternatives* entry states itself "the AAT equivalent of the OpenType 'ss01'
through 'ss20' features" and whose *Character Shape* entry names `hojo`, and
the OpenType Layout tag registry's description of each tag. A setting is
`type/selector`, the registry's on-setting; the off-setting of a non-exclusive
one is its selector plus one.

| OpenType tags | AAT feature (type), exclusive? | Selector |
| --- | --- | --- |
| `rlig`, `liga`, `dlig`, `clig`, `hlig` | Ligatures (1), no | 0, 2, 4, 18, 20 |
| `calt`, `swsh`, `cswh` | Contextual Alternates (36), no | 0, 2, 4 |
| `smcp`, `pcap` | Lower Case (37), yes | 1, 2 |
| `c2sc`, `c2pc` | Upper Case (38), yes | 1, 2 |
| `onum`, `lnum` | Number Case (21), yes | 0, 1 |
| `tnum`, `pnum` | Number Spacing (6), yes | 0, 1 |
| `afrc`, `frac` | Fractions (11), yes | 1, 2 |
| `sups`, `subs`, `ordn`, `sinf` | Vertical Position (10), yes | 1, 2, 3, 4 |
| `zero` | Typographic Extras (14), no | 4 (`kSlashedZeroOnSelector`, whose row the registry titles "Unslashed Zero") |
| `mgrk` | Mathematical Extras (15), no | 10 |
| `case`, `cpsp` | Case Sensitive Layout (33), no | 0, 2 |
| `ss01` to `ss20` | Stylistic Alternatives (35), no | 2 to 40, the `n`th set at `2n` |
| `salt` | Character Alternatives (17), yes | 1 |
| `titl` | Style Options (19), yes | 4 |
| `pwid`, `fwid`, `hwid`, `twid`, `qwid` | Text Spacing (22), yes | 0, 1, 2, 3, 4 |
| `trad`, `smpl`, `jp78`, `jp83`, `jp90`, `expt`, `jp04`, `hojo`, `nlck`, `tnam` | Character Shape (20), yes | 0, 1, 2, 3, 4, 10, 11, 12, 13, 14 |
| `ruby` | Ruby Kana (28), no | 2 |
| `ital` | Italic CJK Roman (32), no | 2 |
| `hkna`, `vkna` | Alternate Kana (34), no | 0, 2 |
| `vert`, `vrt2` | Vertical Substitution (4), no | 0 |
| `kern` | not a `morx` feature: set to 0, it turns `kerx` off (`css-fonts-4` §6.4) | — |

**Coverage** ("Metamorphosis Subtables"): bit `0x80000000` set, the subtable
is for vertical text, clear for horizontal; `0x20000000` set, for both. A
subtable whose orientation is not the run's — an upright run's is vertical,
a line's and a sideways run's horizontal — is skipped. The glyphs a subtable
processes are the run's **in layout order** — "Normally, when a 'morx' table
is processed, the Unicode bidi algorithm has already been run and the glyph
stream is in layout order" — so the chain runs over a right-to-left run
reversed and hands it back reversed again; bits 30 and 28 then choose the
traversal: layout order (both clear), reverse layout order (30), logical order
(28: layout order for a left-to-right run, its reverse for a right-to-left
one) and reverse logical order (both). Marks, the rearrangement verbs' `A` to
`D` and "to the left of" are positions in layout order whichever way the
machine traverses.

**Subtable types.** Type 3 is reserved and a type above 5 unknown: each is
skipped and recorded.

- **Rearrangement (0).** `markFirst` and `markLast` make the current glyph the
  first or the last of the span; the verb then rearranges the span's glyphs as
  the verb table states (`Ax ⇒ xA` to `ABxCD ⇒ DCxBA`), `A` and `B` its first
  glyphs and `C` and `D` its last in layout order, the span running from the
  leftmost of its two marks to the rightmost. A span with fewer glyphs than
  its verb names is left as it is. Clusters across a rearranged span are
  merged as `Buffer::reorder` merges them, so they stay monotonic; a verb that
  leaves every glyph where it was merges nothing.
- **Contextual (1).** The entry's `markIndex` and `currentIndex` name
  per-glyph lookup tables — through a list of 32-bit offsets at the
  subtable's `substitutionTable` — for the marked glyph and the current one,
  `0xFFFF` naming none; `setMark` makes the current glyph the marked one
  "after the substitutions are made". The marked glyph is substituted wherever
  the machine has moved since marking it, the marked glyph before the current
  one, so both indices on one glyph chain (`MORX-22`). The chapter gives the
  offsets no count; the array ends where the first table it names begins at
  the latest, so an index whose offset would lie at or past that point — or
  that cannot be read — substitutes nothing and is recorded
  (`Warning::SubstitutionTableMissing`).
- **Ligature (2).** `setComponent` pushes the current glyph on the component
  stack and `performAction` runs the actions from `ligActionIndex`: each pops a
  component and adds its glyph index to the action's 30-bit offset, sign
  extended, to index the component table, whose values sum to an index into
  the ligature list. As the `mort` chapter reads the machine morx inherits, a
  popped component whose action has neither `last` nor `store` set becomes a
  deleted glyph, and one whose action has either set is replaced by the
  ligature at the sum so far, the sum starting again after each ligature a
  list stores — the chapters say only that "multiple ligatures may be formed
  by setting the store flag on intermediate entries", and this engine indexes
  each by its own components; after the actions each ligature's position is
  pushed again, the one stored deepest first so the stack keeps the walk's
  order, "so that the ligatures can be used as components of other
  ligatures". The stack is the `mort` chapter's "16 deep" and keeps the
  sixteen glyphs pushed last, a push past them dropping the deepest: nothing
  need ever pop a ligature pushed again, so a line of ordinary text fills the
  stack, and a push refused there would leave the seventeenth ligature without
  its components. An action popping an empty stack ends its list there, what
  it formed standing, and is recorded, a glyph dropped for later ones apart
  from one never pushed; so does an action, a component or a ligature the
  subtable does not hold, the glyph it would have replaced standing.
- **Noncontextual (4).** One lookup table: each glyph it covers with a value
  other than 0 becomes that value.
- **Insertion (5).** `currentInsertIndex` and `markedInsertIndex` start a
  list of `currentInsertCount` and `markedInsertCount` glyphs (each at most
  31) in the insertion action table, inserted before the current or marked
  glyph where `currentInsertBefore` or `markedInsertBefore` is set and after it
  otherwise, the marked glyph's list first; `setMark` marks the current
  glyph. The machine's positions are the glyph index the chapter states it
  over, and the test sections pin what one means once glyphs go in around
  it. The mark is a position: glyphs inserted before the marked glyph leave
  it naming what now stands there (`MORX-30`). `setMark` on an inserting
  transition marks the position the current glyph held when the transition
  began (`MORX-31`). The current glyph moves with what is inserted before it,
  and without `dontAdvance` the machine moves past it and past the glyphs
  inserted after it, so an insertion is not read again (`MORX-31`,
  `MORX-33`); a walk backwards passes, likewise, the glyphs the current
  glyph's list put on its left. With `dontAdvance` — "don't update the glyph
  index" — the machine stays at its position, which a list inserted before it
  at the mark moves and the current glyph's own list does not: it meets the
  current glyph again where its list went after it (`MORX-35`), and "the
  first one inserted" where it went before it. Growth past
  `Limits::max_glyphs` is refused, as `GSUB`'s is, and recorded.

**Readings the manual leaves open, pinned by the test sections.** Where no
glyph has been marked, the mark is the first glyph the machine met — a
rearrangement's span starts there (`MORX-7`), a contextual mark substitutes it
(`MORX-19`) and an insertion goes beside it (`MORX-32`) — and a rearrangement
with no glyph marked last has no span, its verbs moving nothing (`MORX-3`). The
end-of-text entry is taken once (`MORX-10`, `MORX-11`, `MORX-17`, `MORX-20`),
its current glyph the last one the machine met: `markLast` there extends a
span to it (`MORX-11`) and a contextual `currentIndex` substitutes it
(`MORX-20`). A rearrangement's marks stay where they were after its verb, so a
later verb acts on the same positions (`MORX-6`). A machine runs only over a
run holding a glyph its class table gives a class other than out of bounds:
the chapter lets a subtable none of whose glyphs a run uses be skipped
("Subtable Glyph Coverage Tables"), a version-2 table's class table is the only
statement of which glyphs a machine uses, and a machine skipped takes no
end-of-text transition either (`MORX-20`'s `EE` and `E` keep their glyphs
though its end-of-text entry substitutes). A machine that never advances stops
at its ceiling (`MORX-24`, `MORX-36`), and one that inserts without bound at
the glyph ceiling (`MORX-34`).

**After the chain** the deleted glyphs are removed — within it they are class
2 to every later subtable — and the glyphs' advances are read from `hmtx`, as
after `GSUB`.

**Clusters.** A ligature takes the first cluster of its components, the one
`shaping::cluster_texts` rebuilds `/ToUnicode` from; stored away from the
component that holds it — a later component of a backward walk, or of a
right-to-left run in layout order — the clusters from the one to the other
are merged, as a rearranged span's are, so they stay monotonic. An inserted
glyph takes the cluster of the glyph it is inserted at; the manual makes a
split-vowel-like insertion (its `currentIsKashidaLike` or
`markedIsKashidaLike` flag clear) "associated with the same character
offset" as the other glyph of its action, so for one the clusters from the
inserted glyph to that glyph are merged, as a rearranged span's are. Whether
each inserted glyph was inserted kashida-like is kept on the buffer for
FT-07e, and changes no output here.

#### `kerx`

**The header** ("The 'kerx' Table"): version 2, 3 or 4, its subtables each a
length, a coverage and a `tupleCount`. Coverage `0x80000000` is vertical,
`0x40000000` cross-stream, `0x20000000` variation, `0x10000000` the
processing direction of formats 1 and 4, and the low byte the format. A
subtable with a `tupleCount` above 0 in a version-4 table holds variation
vectors, read at the run's instance (*Variation vectors*, below), whatever
its variation bit says, except one of format 4: "The value of the
tupleCount field does not affect the interpretation of a type 4 'kerx'
subtable"; a vertical subtable runs in no line and is refused by name in an
upright run (FT-07b); a format the chapter does not define is skipped and
recorded. Subtables are additive and run in order, over the run in layout
order as `morx`'s do.

**Values.** A kerning value is in font units, "If this value is greater than
zero, the glyphs are moved apart"; it is added to the advance of the left
glyph of its pair, or of the glyph a format-1 value pops. In a cross-stream
subtable it is added to the `y_offset` of the right glyph of its pair, or of
the glyph popped — "If adjustment values are positive, the text will be
moved up" — that glyph alone, which is this engine's reading where the chapter
does not say whether a shift carries to the glyphs after it.

- **Format 0**, ordered pairs, binary-searched by the 32-bit key the two
  glyphs make, a final `0xFFFF 0xFFFF 0` entry a sentinel.
- **Format 2**, a class array: the left glyph's value from the left lookup
  table and the right glyph's from the right one, both of which "default to
  zero for glyphs not covered"; the value is read at the kerning array's
  address plus the two — "adding the class values to the address of the
  kerning array" — the left values holding their row pre-multiplied by the
  row's width, so that row and column 0, where an uncovered glyph's zero
  lands, hold no kerning. The `kern` chapter's format 2 adds its class values
  to the subtable's address instead, its left values "offset by the offset of
  the array", and gives an uncovered left glyph the array's offset where
  `kerx` gives it zero: a sum from the subtable's start would read an
  uncovered glyph's kerning out of the subtable's own header (*Risks*).
- **Format 6**, an index array: row and column indices from two lookup
  tables, the row's pre-multiplied by `columnCount`, summed into the kerning
  array, two-byte values or four where `valuesAreLong` (bit 0) is set.
- **Format 1**, contextual kerning: an extended state table whose header is
  followed by a `uint32` `valueTable`, "Offset in bytes from the beginning of
  the state table to the beginning of the kerning value array", and whose
  entries are three words. An entry's `push` (`0x8000`) pushes the current
  glyph on the kerning stack of "up to eight glyphs", `dontAdvance`
  (`0x4000`) holds the position, `reset` (`0x2000`) clears the stack, and its
  value index, "an index into the kerning value array", `0xFFFF` for none,
  starts a list of values there, each popping one glyph and kerning it,
  ended by `0xFFFF`. The chapter gives one entry's three actions no order:
  this engine clears, then pushes, then pops, so an entry that starts a
  context both resets and pushes its own glyph, and one that pushes and
  kerns kerns its own glyph first (*Risks*). At the end of text the current
  glyph is the last one the walk met, as for every machine on the driver.
  The machine walks the run backward where `processDirection` is set, and
  runs only over a run holding a glyph its class table names, as a `morx`
  machine does. A push onto a full stack is refused and recorded
  (`Warning::KerningStackFull`), the glyph not pushed, and a value with no
  glyph to pop ends its list (`Warning::KerningStackEmpty`).
- **Format 4**, attachment: an extended state table and a `uint32` of flags,
  the action type in its top two bits and in its low twenty-four the control
  point table's offset "from the beginning of the state table"; entries of
  three words. `mark` (`0x8000`) remembers the current glyph and an action
  index, `0xFFFF` for none, names an action of the type the subtable's flags
  give: control points (type 0), `ankr` anchor points (1) or coordinates (2),
  a type 3 being no subtable this engine can read. "The current glyph is
  positioned so that the two control/anchor points overlap": its offset is
  the marked glyph's point, where the marked glyph stands in the run, less
  the current glyph's point, on both axes, written over whatever offset it
  had. Control points are a TrueType glyph's points as stored, which
  `tinker_pdf_font::glyf::points` answers in integer font units: a simple
  glyph's contour points in point-number order, no phantom point among them,
  and a composite's its components' in component order, each moved by its
  2×2 in integer arithmetic, rounded half away from zero, and then by its
  offset as `glyf::outline` places it — none for a component placed by
  matching points — the numbering a composite's instructions see. A glyph
  past the outline's bounds, cut short or of more than 65 536 points has no
  numbering to answer. A CFF face has no such points, and a control-point
  action on one is refused by name (`Warning::NoControlPoints`), as on any
  face with no `glyf`.
  Anchor points are `ankr`'s: a lookup of 16-bit offsets into its glyph data
  table, each glyph's entry a count and that many `x`, `y` pairs; on a face
  with no `ankr` they are its control points, the chapter's *Dependencies*:
  "If the font has an 'ankr' (anchor point) table, it is used to define the
  anchor points. Otherwise, the "anchor points" are the points defined by
  the 'glyf' (glyph data) table." A point a glyph does not hold attaches
  nothing and is named (`Warning::AttachmentPointMissing`). The chapter gives
  an entry's action and mark no order: this engine acts, then marks, as a
  contextual `morx` subtable sets its mark "after the substitutions are
  made", so an entry doing both attaches the current glyph to the glyph
  marked before it and then marks it, and marks stack each on the last; an
  action with no glyph marked, or whose marked glyph is the current one,
  attaches nothing. An attachment is resolved by
  `Buffer::propagate_attachments`, as a `GPOS` mark's is, once every subtable
  has run, the marked glyph standing on either side of the attached one in
  the run.

**Variation vectors** (FT-07c.21; the chapter's *Variation Font Support*). In
a version-4 table a subtable whose `tupleCount` is 1 or more "does not
include single kern values, but `tupleCount`-dimensional vectors of kerning
values associated with the global tuples in the font's 'gvar' table": "The
first value in the vector is the default kerning value for the glyph pair.
The remaining values are deltas associated with one of the global
coordinates", and "Any delta not explicitly present is set equal to 0".
Formats 0 and 2 hold an offset from the subtable's start to the vector where
they hold a value; format 6 an offset from its `kerningVectorOffset`, two
bytes or four as `valuesAreLong` says; format 1's value list is a list of
vectors, each popping one glyph, ended by a single `0xFFFF`, the entry's
index still a 16-bit value's in the array. An offset of zero in formats 0
and 2 would name the subtable's own header, and names no vector, as a zero
`Offset16` is absent in OpenType Layout: this engine's reading, where the
chapter does not say. Format 4 is read as it is, and "the 'gvar' contain
appropriate information to reposition the control points used in kerning":
at an instance its control points are its glyphs' points moved by `gvar`
there (`glyf::points_at`, beside `glyf::points`), each coordinate rounded
once, a half rounding toward +∞, so they are the points the static instance
there stores and an attachment lands where the static instance's does;
`ankr`'s anchors and an action's coordinates do not vary. A run shaped at
coordinates (*Variation-aware shaping*; `aat::Kerx::at`, which takes the
placed layout's coordinates and axes) takes each vector's default plus each
delta times the scalar of `gvar`'s shared tuple of its place — a peak,
whose region is the one FT-05's model implies from a peak
(`RegionAxis::from_peak`), its scalar the model's step 6 — summed in 16.16
and rounded once, a half rounding toward +∞, as every varied value in this
crate is; a run with no coordinates takes the default alone, a vector's
delta past `gvar`'s shared tuples adds nothing, and a face with no `gvar` —
a static instance FT-05 writes among them, which drops it — kerns by the
defaults. A vector is read for its default and the deltas the shared tuples
have a place for; one of those the subtable does not hold is named as
malformed and kerns nothing. A `gvar` the variation reader refuses kerns by
the defaults, and a glyph whose points it refuses takes its stored ones,
each named (`Warning::VariationDataRefused`, the first of a run); the
vectors — each shared tuple's axis once a run and each delta read — and the
moved points — each glyph's decoded point deltas — read under their own
allowances of `Limits::max_variation_reads`, past which a vector kerns by
its default and a glyph takes its stored points, each named once
(`Warning::VariationBudgetExceeded`, `kerx` and `gvar`).

The chapter's worked example — two axes, Skia's eight global coordinates
"(1, 0), (-1, 0), (0, 1), (0, -1), (-1, -1), (1, -1), (1, 1), and (-1, 1)",
and `wght` 0.4 and `wdth` −0.25 — prints the vector `[100, 5, -10, -15, 20,
0, 0, -25, 30]` and walks it to 98.25: it applies the first delta, skips
the second and the third, adds "(-0.25 / -1.0) × -15" at the fourth
coordinate and applies the sixth's zero. The walk reads −15 as the fourth
delta, where the printed vector holds it third and 20 fourth, a misprint;
the test holds the walk with the vector it reads, the two transposed back,
`[100, 5, -10, 20, -15, 0, 0, -25, 30]`, which the model's 2.14
coordinates, 6 554 and −4 096, and its 16.16 scalars take to 98.2501…,
rounding to 98; and the vector as printed, which gives 107.0001…, rounding
to 107.

#### `trak`

The normal track — the entry whose `track` value is 0 — gives the tracking:
"If the point size and track number required are stored, these values are
used. If the point size and track number required are not found in the
tracking table, interpolation or extrapolation is performed." At a size equal
to a listed size its value is used; between two, it is interpolated linearly;
past the first or the last, extrapolated linearly from the nearest two; with
one size listed, that value holds at every size. The arithmetic is 16.16
integers in `i64`, the result rounded half away from zero to a whole font unit
and added to every glyph's advance — "The same adjustment is applied to all
glyphs in the font" — after `kerx`, before a face with `GDEF` has its marks
zeroed as positioning's last act. A face with no track 0, or no horizontal
data, is not tracked; a `trak` of vertical data met in an upright run is
refused by name (FT-07b), and one this engine cannot read — a version other
than 1.0, a format other than 0, or data past the table — is named in a run
shaped at a size.

**The size** is the consumer's: `Shaper::with_size` takes the run's size in
points as a 16.16 integer, so no float enters the crate, and every consumer
that shapes passes it (FT-07c.16): a book's runs where they are measured and
where they are painted, each at its `font-size` in points, an SVG image's
text in a book face and every `shaping::write_run`, at the run's size, and a
form field's value at its `/DA`'s — through the facade's
`shaping::at_size`, which sets none for a size that is not a positive finite
number a 16.16 integer holds. A field auto-sized to its box is shaped at the
size its lines fit at: found from the lines shaped at no size, then fitted
again to the lines shaped there, at most three times. A run shaped with no
size is not tracked, and keeps the advances the face gives.

#### `feat`

The feature name table's array of features, sorted by type, each with its
settings and `featureFlags`: bit 15 marks the feature's settings exclusive,
and bit 14 with bits 0 to 7 its default setting's index, the first setting
otherwise. The chain reads exclusivity from it (*Requests from a caller*), and
nothing else of it; a face without `feat` has every feature read as
non-exclusive except those the registry marks exclusive in the mapping above.

#### Warnings and ceilings

Every refusal is a typed `Warning` recorded once a run (rulings 2 and 10),
each naming where in its table it was asked, the table, chain and subtable
(`aat::Site`): a `mort` table, or a `morx` this crate cannot read, not run
(`Warning::TableNotRun`); a subtable type reserved or unknown
(`Warning::SubtableTypeNotRun`); a chain whose header
or feature entries cannot be read or whose length runs past its table, which
ends the walk, a chain's length being the only way to the next
(`Warning::MalformedChain`); a lookup format unknown
(`Warning::UnknownLookupFormat`); a subtable that cannot be read, or a machine
stopped at a state, an entry or a class column its tables do not hold
(`Warning::MalformedAatSubtable`), or at its ceiling
(`Warning::TransitionBudgetExceeded`); a contextual index past its table; a
component or kerning stack full or empty; a glyph insertion past
`Limits::max_glyphs`; a `kerx` vertical subtable refused; a `gvar` a `kerx`
at an instance reads, or a glyph's points in it, refused
(`Warning::VariationDataRefused`); a control-point action on a CFF face; an
attachment point its glyph does not hold; an OpenType tag no AAT feature
answers (`Warning::FeatureNotInAat`). `Limits::max_transitions` is the
ceiling on one machine's transitions in one subtable — `max(4 096, 32 ×
(glyphs + 1))`, scaled as `Limits::for_glyphs` scales the others — past
which the subtable stops, leaving the run as it stood. Every count a table
states that a run spends is bounded the same way: `Limits::max_subtables`
(4 096) on the chains and subtables of one table read and run, each
counting one (`Warning::SubtableBudgetExceeded`), and
`Limits::max_feature_entries` (4 096) on the feature entries of one chain
read to compute its flags (`Warning::FeatureEntryBudgetExceeded`), both a
face's ceilings that `for_glyphs` leaves alone; and
`Limits::max_variation_reads`, the vectors' allowance and the moved points'
(*Variation vectors*). The stacks are the chapters' sizes, 16 components
and 8 kerning glyphs; every read is `read::Bytes`', so a truncated table or
an offset past its end answers `None` (ruling 1).

#### The manual's worked examples

By chapter and figure, for each of the six state machines:

| Machine | Worked examples the manual gives | Transcribed by |
| --- | --- | --- |
| `morx` type 0, rearrangement | **None.** The verb table defines each verb's effect and is held by `every_rearrangement_verb_moves_what_it_names`; it shows no machine | H-142 |
| `morx` type 1, contextual | (1) `morx` chapter, *Examples*, "1. A contextual substitution table": glyphs 50, 51, 201 and 202 after glyph 80 become 600, 601, 602 and 900, every byte from offset 0 given but three, each corrected: its `nClasses`, printed 5, is read as the 6 its state array's lines hold, printed twelve bytes apart at 56, 68 and 80; its substitution tables' offset at 16, printed `xxx`, as 116, where the example starts them; and its per-glyph lookup's units, printed at offsets 132, 136, 144 and 148 with the guard at 152, as the contiguous units they must be, 132 to 147 with the guard at 148. (2) *AAT special tables*, "State Tables": the capitalising machine of figure FF30, its four entries in figure FF31 and its state array in figure FF32 — a word's first letter upper case and the rest lower, an out-of-bounds glyph starting a word again — encoded as a contextual subtable with `UPPER` and `LOWER` as current-glyph substitution tables. Figures FF27 and FF29 draw earlier forms of the machine and give no table | FT-07c.7 |
| `morx` type 2, ligature | `morx` chapter, *Examples*, "2. A ligature table": the 24 ligatures of `a`, `b` or `c`, `d` or `e`, and `f` to `i` (glyphs 20 to 28) to glyphs 1000 to 1015 and 1500 to 1511, every byte at offsets 0 to 221 given — its class lookup's third segment, printed with the second's values `24, 23, 5`, is read as glyphs 25 to 28 in class 6, as its comment states. The `mort` chapter's figure FF38 works the same component sums in `mort`'s byte offsets and is not transcribed | FT-07c.8 |
| `morx` type 5, insertion | **None** | H-142 |
| `kerx` format 1, contextual kerning | **None** in the `kerx` chapter. The `kern` chapter's *Kerning Table Example* (figures FF48, FF78 and FF45) is a `kern` format-1 machine whose value lists end in an odd value and reset the cross-stream baseline with `0x8000`, conventions `kerx`'s value list does not share, and is not transcribed | H-142 |
| `kerx` format 4, attachment | **None** | H-142 |

Beside them, the worked examples that are no state machine are transcribed:
the `mort` chapter's *Example: Non-contextual Glyph Substitution*, whose
lookup (offsets 64 to 87: glyphs 11 and 12 to 135 and 136) is a `morx`
noncontextual subtable's whole body, carried into a `morx` chain with the
example's three feature entries and its coverage bit, vertical — the comment
calling it horizontal contradicts the bit and the example's purpose
(FT-07c.5); the `mort` chapter's *Hierarchical Ligature Tables* and
*Stand-Alone Ligature Tables* feature entries, worked examples of the flag
arithmetic (FT-07c.5); the `trak` chapter's *Tracking Table Example*, three
tracks at 12 and 24 points, its third track entry printed at offset 38 read at
36 (FT-07c.15); and the `feat` chapter's *Feature Name Table Example*, its
number-spacing feature read with the two settings it lists rather than the one
its count says (FT-07c.5); and the `kerx` chapter's *Variation Font Support*
example, its walk held with the vector it reads, its printed vector's third
and fourth deltas transposed back, and its printed vector beside it
(FT-07c.21, *Variation vectors*). Each transcription names its corrections
in its test.

#### The test sections

text-rendering-tests at the vendored `26cfb96` holds 41 `morx` sections —
`MORX-1` to `MORX-42`, there being no `MORX-15` — and `MORT-1`; no `kerx` or
`trak` section. All 42 are vendored with their faces; `tests/text_rendering.rs`
runs the 41 `MORX` sections through `Shaper::shape`, and declines `MORT-1` by
name for good:

| Sections | What they need |
| --- | --- |
| `MORX-1` | the noncontextual subtable |
| `MORX-2` to `MORX-14`, `MORX-16`, `MORX-17` | rearrangement: marking, verbs, underflow, end of text, `dontAdvance`, a loop |
| `MORX-18` to `MORX-26` | contextual substitution: marking, end of text, `setMark`, both indices, `dontAdvance`, a machine that never advances |
| `MORX-27`, `MORX-28`, `MORX-41` | ligatures: components, unmarked glyphs, stack underflow and overflow |
| `MORX-29` to `MORX-36` | insertion: before and after, the mark kept, `setMark` on the inserting transition, `dontAdvance`, unbounded growth |
| `MORX-37` to `MORX-40` | the four processing orders, over Latin and Hebrew |
| `MORX-42` | every subtable type in one chain |
| `MORT-1` | `mort`: declined, refused by name |

`KERN-1` and `KERN-2` test the `kern` table, which is not AAT's and which no
row here reads.

### Milestones

1. **FT-07c.2, the refusal.** Exit: `tests/aat.rs`'s
   `a_face_carrying_only_morx_is_named_and_shaped_unshaped`.
2. **FT-07c.3, the sections.** Exit: `text_rendering.rs`'s
   `the_corpus_is_the_one_that_was_vendored`,
   `the_suite_covers_the_sections_it_claims_to` and
   `the_sections_this_milestone_declines` over the 42 sections above;
   `every_section_this_crate_claims_is_whole` unchanged; `cargo xtask vendor`.
3. **FT-07c.4, the machinery.** Exit: `every_lookup_format_answers_the_glyphs_it_covers_and_no_other`,
   `a_state_table_reads_its_classes_states_and_entries`,
   `a_machine_that_never_advances_stops_at_its_ceiling`.
4. **FT-07c.5, the chain.** Exit: `a_chain_runs_the_subtables_its_flags_select`
   (with the two ligature-hierarchy examples' flags),
   `an_exclusive_feature_setting_turns_its_siblings_off` (with the `feat`
   example), `a_subtable_for_the_other_orientation_is_skipped`,
   `a_noncontextual_subtable_maps_every_glyph_it_covers` (with the
   noncontextual example).
5. **FT-07c.6, rearrangement.** Exit:
   `rearrangement_reproduces_the_manuals_worked_examples` (none, the count
   asserted), `every_rearrangement_verb_moves_what_it_names`.
6. **FT-07c.7, contextual.** Exit:
   `contextual_substitution_reproduces_the_manuals_worked_examples` (two),
   `a_marked_glyph_is_substituted_after_the_machine_has_moved_past_it`.
7. **FT-07c.8, ligatures.** Exit:
   `ligature_reproduces_the_manuals_worked_examples` (one),
   `a_ligature_keeps_its_first_components_cluster`,
   `a_run_forms_every_ligature_it_holds`,
   `a_component_stack_keeps_the_sixteen_glyphs_pushed_last`.
8. **FT-07c.9, insertion.** Exit:
   `insertion_reproduces_the_manuals_worked_examples` (none),
   `an_inserted_glyph_takes_the_cluster_it_is_inserted_at`,
   `an_insertion_past_the_glyph_ceiling_is_refused_and_named`.
9. **FT-07c.10, `morx` in `Shaper::shape`.** Exit:
   `a_face_carrying_only_morx_is_shaped_through_its_chain`,
   `a_face_carrying_both_takes_the_path_the_design_states`,
   `a_mort_only_face_is_named`; the 41 `MORX` sections leave `DECLINED` and
   pass whole, counted in `EXPECTED`, `PASSING` and `WHOLE`.
10. **FT-07c.11, `kerx` pairs.** Exit: `each_kerx_pair_format_kerns_its_pairs`,
    `a_cross_stream_subtable_moves_glyphs_off_the_baseline`,
    `kern_set_to_zero_turns_kerx_off`.
11. **FT-07c.12, contextual kerning.** Exit:
    `contextual_kerning_reproduces_the_manuals_worked_examples` (none),
    `a_kerning_stack_past_its_ceiling_is_refused_and_named`.
12. **FT-07c.13, a glyph's points.** Exit, `glyf.rs`:
    `points_are_a_simple_glyphs_stored_coordinates`,
    `a_composites_points_follow_its_components`.
13. **FT-07c.14, attachment.** Exit:
    `attachment_reproduces_the_manuals_worked_examples` (none),
    `each_point_source_attaches_where_its_points_say`,
    `a_control_point_action_on_a_cff_face_is_refused_by_name`.
14. **FT-07c.15, `trak`.** Exit: `tracking_is_the_tables_value_at_a_listed_size`
    and `tracking_between_two_sizes_is_interpolated` (with the `trak`
    example), `a_run_shaped_without_a_size_is_tracked_as_the_design_states`.
15. **FT-07c.16, the consumers.** Exit: `epub_shaped.rs`'s
    `an_aat_face_is_shaped_tracked_and_measured_as_drawn`,
    `shaped_creation.rs`'s `a_built_aat_run_is_tracked_at_its_size_and_extracts_as_typed`,
    `shaped_forms.rs`'s `an_aat_field_value_is_tracked_at_its_size`.
16. **FT-07c.17, the fuzzer.** Exit:
    `every_aat_fuzz_seed_shapes_without_panicking`.
17. **FT-07c.18, the fingerprint.** Exit: `fingerprints.rs`'s
    `aat_shaping_is_stable_across_targets`, on Linux, Windows and
    `wasm32-wasip1`.
18. **FT-07c.19, the speed row.** `shape a paragraph through an AAT face` in
    MS-04's fonts group, through a face the benches generate whose chain runs
    a subtable of every type, whose `kerx` holds one of every format and whose
    `trak` tracks it at its size. Exit: `xtask/src/bench.rs`'s
    `the_committed_baseline_agrees_with_the_tree` with the operation listed.
19. **FT-07c.20, the count.** Exit:
    `every_state_machine_is_held_to_its_worked_examples` — two for
    contextual substitution, one for ligatures, and H-142's fixtures for
    rearrangement, insertion and `kerx` formats 1 and 4.
20. **FT-07c.21, variation vectors.** Exit, `aat.rs`:
    `a_kerning_vector_is_its_default_plus_its_scaled_deltas` — the chapter's
    worked example, and a vector of each of formats 0, 1, 2 and 6 at two
    instances against the scalars the test computes from `gvar`'s shared
    tuples — `a_kerning_vector_with_no_coordinates_kerns_by_its_default` and
    `an_attachment_at_an_instance_takes_its_varied_points`; `glyf.rs`'s
    `points_at_an_instance_are_the_points_moved_by_gvar`; `text_rendering.rs`
    and the AAT fingerprint unchanged.

### Risks

| Risk | Mitigation |
| --- | --- |
| The manual's worked examples carry misprints, and a transcription that copies one tests the misprint | Each correction is named here and in its test: the contextual example's class count, substitution-table offset and unit offsets, the ligature example's third segment, the `trak` example's offset, the `feat` example's count, the noncontextual example's comment, the `kerx` variation example's vector, whose third and fourth deltas its walk reads the other way round |
| A behaviour the manual leaves open is read one way where a face expects another | The default mark, the end-of-text entry and an insertion's advance are pinned by named test sections; the rest are stated here as this engine's readings |
| A rearrangement under a reverse traversal reads its span the other way | Spans are layout positions whatever the traversal; no test section rearranges in reverse, so `MORX-37` to `MORX-40` hold the traversal and FT-07c.6's verb test the spans |
| `kerx` format 2's sentences on where a value lies disagree, its first saying the left values are "offset by the offset of the array" | The chapter's last sentence and its zero for an uncovered glyph decide: the array's address plus the two class values, the `kern` chapter's subtable-relative layout being the one an uncovered zero breaks; a face built the other way kerns by the wrong cell, never out of bounds |
| `kerx` format 1 gives one entry's push, reset and value list no order | Read as reset, then push, then the values, so a context's last glyph is kerned by the entry that meets it, and pinned by `an_entry_clears_the_stack_then_pushes_then_pops`; a face written to another order kerns a glyph one place off, never out of bounds |
| A cross-stream shift is cumulative in some faces' intent | Read per glyph, the reading the `kerx` chapter's text supports; the `kern` example that steps the baseline is that table's convention |
| The OpenType-to-AAT mapping is by meaning, not stated | Only `ss01` to `ss20` and `hojo` are stated by the registry; the rest follow its descriptions, and a tag with no row is recorded, never guessed |
| A face carrying both kinds of table is shaped otherwise than today | It is not: OpenType Layout wins wherever it is present, and a different precedence is the owner's to take |
| A hostile chain loops or grows without bound | The transition ceiling, the glyph ceiling, the stacks' sizes and `read::Bytes`; the `shape` fuzz target drives every table (FT-07c.17) |
| Four machines have no worked example, so nothing the manual states holds them | H-142's person-written expectations, counted beside the manual's by FT-07c.20 |

## Graphite shaping

A face whose layout is a Graphite description — the tables of SIL's Graphite
Table Format: `Silf`, `Glat`, `Gloc`, `Feat` and `Sill` — is shaped by its own
rules: the passes its finite-state machines find rules in, the stack-machine
code each rule runs, and its positioning, collision avoidance and
justification. [ROADMAP](../ROADMAP.md) row FT-07d.

### Graphite scope

- **The tables, at the versions read.** `Silf` at major versions 1 to 5, any
  minor, plain or compressed; `Glat` 1, 2 and 3, with or without octaboxes,
  plain or compressed; `Gloc` with short or long offsets, with or without
  attribute ids; `Feat` 1 and 2; `Sill` 1. Any other version, and any
  compression scheme but 0 and 1, is refused by name with the table and the
  number it states.
- **The sources** (ruling 21; `THIRDPARTY.md` names each with its revision):
  the Graphite Table Format (the *GTF*) in its two published editions — the
  one in the Graphite project's documentation, which carries the version-5
  notes, and the 2019 edition describing table format 5 — and the stack
  machine's command list in both of its editions, the GTF's appendix and the
  earlier standalone document; the *Graphite Description Language* manual,
  version 4.000 (the *GDL*), for what a pass, a rule, a scan position and each
  attribute mean; the project documentation's font and feature topics, for
  guard space and a language's default feature values; the Graphite
  compiler's documentation of its debug files, for its worked class map and
  the jammed state; the TrueType Reference Manual's `feat` chapter, which the
  GTF names as `Feat`'s basis; and the LZ4 Block Format Description, which the
  GTF's compression scheme 1 names. No engine's code is read.
- **The mechanisms.** The slot stream and its attributes; glyph attributes
  and octaboxes; features and languages; pseudo-glyphs and class maps; the
  finite-state machine and its rule order; the stack machine; line-break,
  substitution, bidi, justification and positioning passes; attachment,
  shifting, advances and kerning; collision avoidance and its kerning;
  justification levels.
- **Where it applies.** `Shaper::shape`, so a book on the EPUB path, a
  `DocumentBuilder` run and a form field all reach it through the shaper they
  already make.

### Graphite non-goals

- **`Sile` and `Sild`.** The GTF says `Sile`, a description kept apart from
  its face, "is not currently being used", and that `Sild` "has not been
  implemented". A face carrying either is read as though it did not.
- **Line-break weights reaching layout.** Layout breaks a line by UAX #14,
  and nothing in the `Shaper` seam carries a weight. A face's line-break
  passes still run, and a later pass reads what they set.
- **The line-break pseudo-glyph.** A run is shaped before the line it ends up
  on is known, so no line-break glyph is put in the stream, and a rule with
  `#` in its context never matches. Neither is cross-line contextualization
  (`maxPreContext`, `maxPostContext`) applied.
- **Header fields with no reader here.**
  `extraAscent` and `extraDescent` are a line height's, which is layout's;
  critical features are given no meaning by the GTF; `attrSkipPasses` marks
  the glyphs without which a pass cannot match, so skipping such a pass is
  speed and never output, and nothing here takes it up.
- **Ligature components' boxes.** The GDL marks them unimplemented; a
  component's slot reference is kept and read, and no caret inside a ligature
  is answered.
- **A Graphite column.** The GDL: "Vertical scripts are currently not
  supported". An upright run of a Graphite face is shaped as an upright run of
  a face with no layout tables is today (*Vertical shaping*), and a sideways
  run through its passes, along a line.

### Graphite design

**Precedence.** A face's Graphite tables run for a run whose script its
OpenType Layout tables declare no lookup for: neither its `GSUB` nor its
`GPOS` has a script record for the run's script tag, nor a `DFLT` one, so no
feature could name a lookup there. Wherever either table's script list holds
the run's script or `DFLT`, the run shapes through OpenType exactly as it
does today; a face carrying `morx` takes the path *AAT shaping* above sets
for it; and a face with no readable `GSUB` or `GPOS` takes its Graphite
tables for every run. A run whose script the face's OpenType tables cover
therefore takes exactly today's path, and what moves is only a run that is
drawn unshaped today: a script a face carrying both covers in Graphite alone.

The case that decided it is the vendored Awami Nastaliq. It is
Graphite-first and carries a 70-byte `GPOS`: one `kern` feature for script
`deva` alone, one single-adjustment lookup moving glyph 1 by one unit. Read
as "any `GSUB` or `GPOS` sends the face down the OpenType path", that table
would draw every Urdu run in the face unshaped — no `arab` record and no
`DFLT`, so no lookup — even after its passes run. Under the precedence
above an Urdu run takes the face's Graphite passes and a Devanagari run its
`GPOS`; Tagmukay, whose `GSUB` holds `DFLT`, `latn` and `tfng`, keeps the
OpenType path for every run; and Dai Banna SIL, which carries neither, takes
its passes for every run. `Shaper::shape` holds the precedence (FT-07d.12).

**What is decompressed.** From `Silf` 5 and `Glat` 3 a table may be
compressed: its version, then a word whose top five bits are the scheme and
whose low twenty-seven are the uncompressed size, then the scheme's data.
Scheme 0 is the table as it stands. Scheme 1 is one LZ4 block — no frame and
no checksum — decoding to the whole table again, its version included and its
scheme 0. It is decoded once a face, into bytes the face's Graphite view
owns, under `Limits::max_table_bytes` (16 MiB); a stated size past it, a
block that decodes to more or fewer bytes than it states, a match offset of
zero or reaching before the start, and a block that ends inside a sequence
are each refused by name.

**Glyph attributes.** `Gloc` is a version, flags — bit 0 long offsets, bit 1
an attribute-id array at the end — the attribute count, and one offset into
`Glat` per glyph and one more. The number of glyphs is read from `Gloc`'s
own length: the offsets fill the table up to the id array, or to its end.
`Silf`'s `maxGlyphID` does not bound it: the vendored Awami Nastaliq's
`Silf` states a smaller maximum than its `Gloc` indexes and than its own
pseudo-glyph map names, and a test holds the reader to that face. `Glat` 1
writes each run as a byte attribute number and a byte count, `Glat` 2 and 3
as two `USHORT`s, each followed by that many `SHORT` values; a glyph's block
is its runs, and an attribute no run holds is 0, the compiler documentation's
"any unlisted attribute can be assumed to have the value 0". `Glat` 3's
header word carries the scheme in its top five bits and the octabox flag in
its lowest: the GTF's table gives the word fields of 5, 28 and 1 bits, which
cannot all fit, and the vendored face sets bit 0. Where the flag is set each
block opens with an octabox — a `USHORT` bitmap of the 4 × 4 cells that have
sub-boxes, bit (y × 4) + x, four diagonal bytes, and eight bytes a cell — and
its runs follow. The four bytes are, in order, the least and greatest x + y
and the least and greatest x − y over the glyph's outline, each scaled to
0–255 across the bounding box's width plus its height: the order the project
documentation's edition names them in (`diag_neg_min`, `diag_neg_max`,
`diag_pos_min`, `diag_pos_max`), where the 2019 edition lists the pairs the
other way round, and the vendored face's outlines decide it, in a test. A
sub-box's eight bytes are its left, right, bottom and top and its four
diagonals in the same order, read as stored; what they are scaled to is
settled where collision avoidance first reads them, against the face's
outlines as the four header bytes are. Answers are integers: a glyph and an
attribute number give an `i16`, the first run that holds the attribute
winning; a glyph past the offsets, a block that ends before it starts or past
`Glat`'s end, or a run reaching past its block answers `None`, and so does a
block of more than `Limits::max_attribute_runs` (256) runs, refused by name.

**Features.** `Feat` 1 is the TrueType `feat` table's layout, a 16-bit
feature type and twelve bytes a feature, which is what the vendored Dai Banna
SIL carries; 2 widens the id to 32 bits and inserts a reserved `USHORT`,
sixteen bytes a feature. A setting is a `SHORT` value and a name index. An id
is four characters, or a number where its top byte is 0; this crate asks with
an OpenType `Tag`, read as the id its four bytes spell. A feature's default
is the TrueType chapter's: its setting at index 0, or, where the flags set
both 0x8000 and 0x4000, the setting their low byte names. A feature with no
settings is the GDL's boolean, default 0, values 0 and 1. Flag bit 0 marks
an alias, the GDL's hidden id: it keeps a value of its own, because the GDL
tests the public and the hidden feature separately.

**Languages.** `Sill` is its header, one entry a language and one more — a
four-byte code padded with NULs, a count and an offset from the table's start
— and the settings they point at: a 32-bit feature id, a `SHORT` value and two
bytes of padding. The first entry whose code matches is the language's; the
last entry is the GTF's bogus one and is never matched.

**Feature values, from the shaper's settings.** In this order, each over the
last: every feature's default; the language's `Sill` settings, where
`Shaper::with_language`'s tag names one of its codes — the tag's letters
lowercased and its trailing spaces read as NULs, so `urd ` and `URD ` both
select `urd`, while an OpenType language tag whose letters are not the ISO
639 code (`TRK ` for `tur`) selects nothing; every feature whose id a tag of
`Shaper::with_features` spells, set to 1, every other keeping its value,
because a Graphite feature's 0 is one of the face's settings rather than an
off and its passes run whatever the features; and `Shaper::with_settings`,
each tag the id it spells, the last setting of one tag winning. A tag or a
`Sill` setting naming no feature the face declares, and a value the feature
does not declare, is ignored and named. The values are one `i16` a feature,
in `Feat`'s order, and they travel on every slot; `SetFeat` changes one
slot's, clipped to the largest value the feature declares. `PushFeat`'s
operand is the feature's index in `Feat`'s order: the vendored Tagmukay's
second pass tests its features 0 and 1, which are its `ss01` and `ss02`.

**`Silf`.** A version; from 3 a word holding the compiler version (from 5,
under the scheme's five bits); the description count, two reserved bytes and
an offset a description. A description (*subtable*) is laid out as the GTF's
table gives it, the version notes deciding which fields exist: from 3 the
rule version, `passOffset` and `pseudosOffset`; from 2 the mirroring and
skip-pass attributes, the justification levels, a third reserved byte, the
critical features and the reserved byte after them; and before 4 a class
offset is a `USHORT` where from 4 it is a `ULONG`. `passOffset` and
`pseudosOffset` are read and not relied on: the reader walks the fields to
where the layout puts them, and every vendored face's offsets agree with the
walk — `pseudosOffset` naming `numPseudo`, the field before the mappings,
where the GTF says the mappings themselves. A run takes the first description
whose script tags hold its OpenType script tag, and the first description
where none does.

**Pseudo-glyphs and classes.** The pseudo-glyph map pairs a code point with a
glyph, in code-point order; it is consulted before `cmap`, so a character
`cmap` lacks still reaches its rules — the vendored Dai Banna SIL maps its
combining accents only there — and a pseudo-glyph left in the stream becomes,
at the end, the real glyph its `attrPseudo` attribute names. The class map is
the class count, the count of linear classes and one offset a class and one
more, from the class map's start. A linear class is its glyphs in order, so
an index gives a glyph, and a glyph is found by reading them in order — the
GTF's "very slow, but stored very simply". A lookup class is four header
words and `(glyph, index)` pairs sorted by glyph, so a glyph gives its index
by bisection, and an index is found by reading the pairs. A class past the
count, an index past the class, and a glyph in neither answer `None`. A map
or a pair array out of order is read as written, the first match winning.

**Passes.** Indices from 0 to `iSubst` are line-break passes, from `iSubst`
to `iJust` substitution, from `iJust` to `iPos` justification and from
`iPos` on positioning; the bidi pass runs before pass `iBidi`, and 255 is
none. A pass is its flags — bits 0 to 2 the collision runs, 3 and 4 the
kerning, 5 a reversed pass — its rule-loop, context and backup limits, its
rule count, the offsets of its pass constraint, rule constraints and actions
from the description's start, and its machine: the state, transitional,
success and column counts, the ranges that give each glyph a column, the
rule lists of the success states, the shortest and longest pre-context and
the start state for each, a sort key and a pre-context a rule, the collision
threshold, the pass constraint's length, each rule's constraint and action
offsets, and the transitions. A rule with no constraint stores the offset 0,
which the GTF leaves unsaid and the compiled faces settle: each opens
`ruleConstraints` with a byte no rule's code starts at, so a rule's
constraint runs from its offset to the next rule's that is not 0, the last
of the offsets ending the block, and a rule stored 0 has an empty one. Every
rule has an action, and an action runs from its offset to the next rule's.
A pass of no columns has no machine and runs
only its collision fixing. Before 2 a pass has no `fsmOffset`, pass
constraint offset, collision threshold, constraint length or the reserved
byte, as the notes say. A pass whose counts disagree — more success or
transitional states than states, or states that the order the GTF gives
cannot hold — is refused by name and does not run; so is every pass past
`Limits::max_passes` (64).

**The machine that finds a rule.** A glyph's column is the range that holds
it, the ranges bisected where they are sorted and disjoint and read in order,
the first winning, where they are not; a glyph in no range jams the machine.
At a scan position `p`, with `maxPre` and `minPre` the pass's longest and
shortest pre-contexts: where `p ≥ maxPre` the machine reads from slot
`p − maxPre` in `startStates[0]`; where `p < maxPre` it reads from slot 0 in
`startStates[maxPre − p]`, the GTF's skipped transitions; where `p < minPre`
no rule matches. Each slot read takes the transition its column gives. A
transition to 0 jams, as the compiler documentation's "a value of zero means
that no match occurred" puts it; one to a state past the table is refused by
name and ends the walk; a state at or past `numRows − numSuccess` accepts,
and its rules join the candidates; a state at or past the transitional count
is final and ends the walk. No more than `Limits::max_context_length` (64)
slots are read; the walk that would read more is refused by name. A rule
whose own pre-context is longer than the slots before `p` is dropped: the
skipped transitions stand for slots that do not exist, and only the rule's
count can say it needed them. The candidates are tried by sort key, highest
first, and by rule number among equal keys — the GTF's "primarily on the
length of the rule and secondarily on its original position", and the
compiled faces' keys are their rules' lengths — at most
`Limits::max_rule_candidates` (1 024) at one position, refused by name past
it; a rule number past the pass's count is refused by name. Each candidate's
constraint decides whether it fires (*The stack machine*).

**The slot stream.** One slot a glyph: its glyph and the real glyph a
pseudo-glyph stands for; the first and last characters it is associated with;
its attributes, initialised from its glyph — advance from the face's metrics,
`breakweight` and `directionality` from the attributes the description names,
collision and sequence attributes from the run starting at `attCollisions`,
justification from the ones each level's record names — and set by rules:
shift, advance and attachment (to, at, with, level), insert, component
references, the user attributes the description counts, justification width,
the bidi level; and the feature values. A level no record states gives a slot
no stretch, shrink or step and the GDL's default weight of 1, which a weight
stored as 0 — one its glyph table does not state — reads as too; and
`justify.width` is 0 until the justification routine gives a slot its part. A
slot stores only what a rule set; every other attribute reads as its glyph's,
so a glyph a rule puts in a slot brings its own advance and an attribute a
rule set stays set. The collision and sequence defaults are the run of glyph
attributes from `attCollisions`, where the description's flags mark a
collision pass: in order `collision.flags`, `min.x`, `min.y`, `max.x`,
`max.y`, `margin` and `marginweight`, then `sequence.class`, `proxClass` and
`order`, then the sequence weights. The vendored Awami Nastaliq bears the
order out — its glyph table's `collision { margin = STDMARGIN; marginweight =
STDMARGINWT }` is 150 and 400 at `attCollisions` + 5 and + 6, its nuqtas'
`sequence { class = ORDER_UNUQTAS; order = ORDER_LEFTDOWN; … valign { height =
275m; weight = 500 } }` 1, 0, 1, …, 275 and 500 from + 7 — and no vendored
glyph table sets the four limits, whose order follows the slot attributes'
numbers. A slot reference — `attach.to`, a component's — names a slot by an id
no other slot of the run has had, so that it survives insertions and
deletions, and reads as the offset from the reading slot to the slot it names,
0 where it names none or one no longer there. A slot's cluster is the byte
offset of the first character it is associated with. An `Assoc` gives the slot
the span of the input slots it names; an inserted slot takes the characters of
the slot after it, or of the slot before it at the stream's end, the GDL's
cursor rule for an unassociated insertion; a deleted slot's characters join
the slot before it, or the one after it at the start — when its action ends,
and only where no `Assoc` of the action named it, because the GDL's default is
for a deletion "which has not been associated" and the compiled code of its
own example `ZWJ clsCons > _ clsConsJoin:(2 3)` deletes the joiner before it
associates it. At the end a span of slots whose characters overlap or go
backwards is merged to its least, as `Buffer::reorder` merges a reordered
span, so clusters stay monotonic. Every insertion is charged against
`Limits::max_glyphs`, and one past it is refused by name.

**Acting on the stream.** An action edits the stream in place, and its slot
operands count slots of the stream as the action found it, the GTF's "the
glyph that was in the input in the given slot": from the input slot the
current slot is, and for a slot the action inserted from the input slot
before the one it was inserted ahead of. The compiled faces settle that last
point. Awami Nastaliq's `_ cMark1l > @M:M _ / ^ _ cMark2l_1234u
cMark2l_1234u? _=M` inserts at the match's start and copies and associates
the mark three input slots on, `Insert PutCopy 3 Assoc 3`; its
`gAlefMaddaAbove cDiacriticUpper _ > gAlef:1 @2:2 gMaddaAbove:1` inserts at
the match's end and associates the inserted madda with the first slot,
`Assoc −1`, one input slot back from the diacritic it follows. So each
action keeps a journal of what it inserted and deleted and a copy of each
input slot as it was before the action first changed it: `PutCopy`, `PutSubs`
and `Assoc` read those copies. The computing instructions read a slot's
attributes as they stand, a deleted one's as it was found, and a glyph
attribute or metric from the glyph that was in the input: the GDL's
`gStandard > gWide {justify.width -= wideGlyphDiff}` (6.5.5) takes off what
the standard glyph states, which the wide one put in its place does not.
`PutCopy` copies the input slot's glyph and what rules set on it, keeping the
current slot's characters for an `Assoc` to set; `Insert` puts in a copy of
the slot it goes before, attached to nothing and given none of a justified
line's width, which was that slot's; `CopyNext` leaves the current slot as it
stands, which in place is the input's, and moves on; `Delete` makes the slot
before current, so the slot pointer may stand before the stream's first;
`SetFeat` sets the feature of the slot at its offset, clipped to the largest
value the feature declares. An action that names a slot outside the stream or
its input, a class that gives no glyph, or an insertion past the glyph ceiling
is refused by name at its instruction and ends there; what it did until then
stands. A slot's position and a metric over an attachment cluster are
positioning's to answer (*Positioning*).

**The stack machine.** Code is checked before it ever runs:
every opcode the GTF's table lists and none it marks unimplemented (`NextN`,
`PushIGlyphAttr`, `PutSubs2`, `PutSubs3`) but `PushProcState`, which it marks
so too and by which compiled code reads `JustifyMode`, every operand inside
the block, every `ContextItem` skip landing on an instruction boundary inside
it and inside any `ContextItem` block around it, each `ContextItem`'s block
one test — it leaves exactly one value — and the stack's depth, computed from
each opcode's pops and pushes, never below empty and never above
`Limits::max_stack_depth`. A constraint holds no instruction that acts on the
stream and an action no `ContextItem`, which has no slot under test there.
Operands are held to the description and the face: a class to the class map's
count, a feature to `Feat`'s, a user attribute to the description's count, an
attachment level and an index to zero and up, and a slot attribute, metric or
process state to the numbers compiled code reveals (*The numbering an
instruction names*), each used only by the instructions that can take it — an
indexed attribute by the indexed instructions, a slot reference by
`AttrSetSlot` and `IAttrSetSlot`, a read-only one never set. Code that fails
is refused by name and never runs: a rule whose constraint or action fails
its check never fires. Operands are the GTF appendix's, which gives
`PushFeat` and `SetFeat` their slot offset and adds the 16-bit class and
attribute forms and the bit operations that the earlier standalone document
lacks; the opcode range the appendix's text states (0x00 to 0x3E) ends four
opcodes before its table does (0x42), and the table is read. Where the table
leaves a reading open it is taken as its notation states: `PushShortU` pushes
its operand unsigned, as its name and braces say, where the appendix's text
calls it signed; `SetBits`' mask and value are signed sixteen-bit, sign
extended; `Trunc8` and `Trunc16` keep the low eight and sixteen bits; `Cond`'s
first popped value, the top, chooses the second popped where it is true and
the third where it is false; `Div` truncates toward zero; and `PushVersion`
pushes 0x00050000, `Silf` 5's stack-machine language version, the latest the
GTF defines. Values are `i32`; arithmetic wraps, as two's complement does on
every target, and a division by zero, or of `i32::MIN` by −1, is refused by
name and ends the code. No instruction jumps backwards, so a block cannot
loop; every instruction executed is charged against
`Limits::max_instructions`, past which the run's remaining code is refused by
name.

**A rule's constraint** is run once for each slot of its match, from its
first pre-context slot to the slot that brought the machine to the state that
accepted it, with that slot the one `ContextItem` compares its offset to —
the GTF's "the slot currently being tested" — and each run starts with true on
the stack. Every other slot offset in a constraint counts from the slot under
test: Awami Nastaliq's pass 14 reads the attached slot's `att.to` inside its
`ContextItem` block at offset 0. A `ContextItem` block skipped for the slot
under test is a test that holds — the GTF's "a test that is irrelevant for
this slot" — so the skip leaves a true in place of the one value the block
would have left. The compiled faces show why both are needed: a constraint
on several slots is their tests joined by one `And` fewer than there are
tests, as in Awami Nastaliq's pass 14, rule 0, whose
`_=D {att.to==0}  _=H {att.to==0}` is two blocks and one `And`. Without a
true for each skipped block a slot under test that is neither would pop past
the stack's bottom; and the true beneath answers for a block with nothing
after it, and for a constraint that is empty. All 431 `ContextItem` blocks in
the vendored faces leave one value, none nests in another, and none is in an
action. A run's answer is the value `PopRet` returns, or the top of the stack
where the code ends without one; the rule fires where every run answers true.
A pass constraint is run once, with nothing under test: its offsets count
from the stream's first slot, and every `ContextItem` in it is skipped. An
action starts with an empty stack and answers the scan offset (*Passes
running*).

**The numbering an instruction names.** The GTF and the GDL name the slot
attributes, glyph metrics and process states an instruction reads and sets but
number none. Their numbers are read off compiled code: the vendored faces'
`Silf`, against the GDL sources the faces' authors publish beside them, and,
for what a line is justified by, which none of those faces names, a face of
this repository's own that the GDL's compiler was run over once, against the
program beside it
([README](../../crates/tinker-pdf-shape/tests/graphite_compiled/README.md)).
Each number is recorded with the rule it was read from, and held by a test
against the face's code. The slot attributes, each with the compiled rule it
is read from: 0 `advance.x` (Awami Nastaliq's pass 7, rule 0, `seqWidth =
@P.advance.x + @P.seqWidth`); 2 `attach.to`, a slot reference (the same rule's
`AttrSetSlot`, and pass 14, rule 0's `{att.to==0}`); 3 and 4 `attach.at.x` and
`.y`, set from the point on the glyph attached to, and 8 and 9 `attach.with.x`
and `.y`, from the point on the slot's own (pass 7, rule 0); 14 `breakweight`
(Dai Banna SIL's line-break pass); 15 `component.X.reference`, indexed
(Tagmukay's pass 0); 16 `directionality` (Awami Nastaliq's pass 6, rule 24, `_
{directionality == 1}`); 17 `insert` (pass 7, rule 0: cleared on the slot it
attaches, `{insert=1}` on the one after); 19 `position.y`, read only (pass 12,
rule 22, `{position.y + bb.top > SHORTFINAL2}`); 20 and 21 `shift.x` and `.y`
(pass 17, rule 17, `shift { x = 300m; y = 350m; }`); 25 to 44,
`justify.X.stretch`, `shrink`, `step`, `weight` and `width`, five a level, the
levels 0 to 3 in order (the compiled face's justification pass, which reads
each at each level); 55 `userX`, indexed by X − 1 (pass 7, rule 0 sets
`seqWidth`, its `user5`, as index 4); 57 `collision.flags`, 58 `min.x`, 59
`min.y`, 60 `max.x` and 61 `max.y`, 69 `sequence.class`, 70 `proxClass` and 71
`order` (pass 17, rule 17); 62 `collision.fix.x`, read only (pass 19, rule 16,
`advance.x += max(0, @N.collision.fix.x) + 300m`); 64 `collision.margin` and
65 `marginweight` (pass 17, rule 69, `margin = 300m; marginweight = 500`); and
66 `collision.exclude.glyph`, 67 `exclude.offset.x` and 68 `exclude.offset.y`
(pass 9, rule 73). The one glyph metric any of their code reads is 2,
`bb.top`, in that pass 12 rule. The one process state is 1, `JustifyMode`,
which the compiled face's passes test against 0, `JMODE_NORMAL`, and 2,
`JMODE_JUSTIFY`; `JustifyLevel` "should not be used", the GDL says. An
attribute, metric or state no compiled code reveals is refused by name, which
is how the GDL's own constraint example `_ {bb.height > 1000m}` (4.1.3) is
held: no vendored face numbers `bb.height`, so a block naming any metric but
`bb.top` fails its check, and the comparison the example makes is run through
`bb.top`.

**Passes running.** Passes run in the description's order over the whole
run, each over the stream the last left; a reversed pass runs over the stream
turned end to end, which is turned back after it. The substitution stage is
the line-break and substitution passes, from the first to the first
justification pass; the justification passes run for a line that is being
justified and for no other (*Justification*), and the positioning passes
after. A run is shaped with `JustifyMode` at `JMODE_NORMAL`. A pass constraint
that is false skips the pass, and so does one refused, by its check or as it
runs. A rule's blocks are checked the first time its pass asks for them in a
run, and kept for the rest of the pass. At each scan position the first
candidate whose constraint holds for every slot of its match fires; a
candidate whose constraint or action fails its check never fires, and the next
is tried. The fired action leaves a slot pointer where its `Next`s put it, and
the scan position becomes that pointer plus the returned offset, held between
the stream's start and end; an action refused as it runs is named, what it did
stands, and the position advances by one. Where no rule fires the position
advances by one. The GDL's safety net: once `maxRuleLoop` rules have fired
without the position passing the furthest it has reached, it is advanced past
it before another rule is tried; and a position may move back no further than
`maxBackup` slots behind that furthest, past which it is left where it stood
when the rule fired, the GDL's "the stream position will not be set before the
consonant, but will be left before the vowel". A positioning pass may
substitute one glyph for one (`PutGlyph`, `PutSubs`) and copy a slot onto
itself (`CopyNext`, `PutCopy` of the current slot); an action of one that
would insert, delete or reorder a slot is refused by name, the GDL's "only do
a one-to-one substitution".

**Bidi.** This crate resolves UAX #9 over the paragraph before itemizing it,
so every slot of a run is at the run's level and the bidi pass reorders
nothing — the GDL's "ABC 123 DEF" is three runs here, each passed in logical
order, and the consumer's per-line reorder draws "FED 123 CBA". Where a
description has a bidi pass and a `Silf` of 4 or later, a slot of a run at an
odd level takes its glyph's mirrored glyph from the mirroring attribute,
whatever `mirror.isEncoded` says, because this crate's shaper mirrors no
character itself; a description with no bidi pass mirrors nothing, the GDL's
"when Bidi is off, the mirroring attributes are considered undefined". The
mirroring is placed where the bidi pass is: before pass `iBidi` where that is
a line-break or substitution pass, and at the substitution stage's end where
it is a justification or positioning pass — `iBidi` is at most `iPos`, and
the GDL puts the bidi pass "at end of the substitution table".

**Positioning.** In the run's direction, as the GDL states it: an advance
moves the slots after it; a shift moves a slot and what is attached to it
and nothing else; `kern` is a shift and an advance at once; an attached slot
puts its `attach.with` point on its parent's `attach.at` point, its shift
added after, and moves the pen not at all; a cluster grows by the guard space
the project documentation's font topics describe, so a diacritic with an
advance, or with its origin before its base's, widens its base's cluster; and
a positive shift or advance moves "further along" the run, so in a
right-to-left run it moves left. The guard space is the font topics': a
member pushes its cluster's advance out to where its own advance ends, where
that advance is not 0; and it pushes the cluster's origin out to its own,
the base moving right, where its origin is left of the base's and, as the
topics put it, "the origin of the diacritic is to the left of where it is
attached or the advance is non-zero" — so of the topics' four tildes over a
dotless i, the one drawn like a base pushes both sides, the one drawn left of
its origin with no advance neither, the one drawn right of its origin with no
advance the left alone, and the one finishing at its origin with an advance
the right alone. Shifts move no pen and widen no cluster. Attachment chains
are resolved from the root, at most `Limits::max_attachment_depth` deep, and
a cycle is refused by name with the slots left where their pens put them;
the slot past the depth ceiling is placed the same way. While the
positioning passes run, `position.y` reads a slot's height so far — its
chain's `attach.at.y − attach.with.y` and every shift along it, its own
included — and a glyph metric at a level of 1 or more reads the cluster of
the slot and every slot attached to it: `attach.level`, which no vendored
code numbers, is refused by name, so every attachment is at the GDL's default
level 1 and the levels past 0 coincide. A run comes out as the crate's
convention has it: one `ShapedGlyph` a slot in logical order, an advance and
an offset from the pen, x to the right, a cluster's root carrying the
cluster's advance and its members none; a right-to-left run is drawn by
walking its glyphs backwards, as every run of this crate is, so the pen before
a glyph is the advances of the glyphs after it.

**Collision avoidance.** The GDL states what the search weighs and not how
it searches: the distance moved, a weight of 1; intrusion into a
neighbour's margin, weighted by `marginweight`; the sequence regions; each
fixable slot kept inside its movement rectangle, whose x limits are right and
left whatever the run's direction; a cluster bounded by the start and end
flags; kerning that adds space after a kerned slot so the next cluster clears
its margin, counting the width of an intervening space and ignoring the y
limits. This design's search is its own and integer. A glyph's shape is its
box from `glyf` cut by its octabox's four diagonals, read as FT-07d.4 holds
them, and the shape of the exclusion glyph a slot names at its offset. The
sub-boxes are not used: their bytes match the vendored Awami Nastaliq's
outlines neither as 255ths of the glyph's box nor as 255ths of their cell, so
their scale is not settled and a guessed one would move glyphs silently. A
range is the slots from one flagged to start a range to one flagged to end
it, a run with neither one range; a slot flagged to ignore is neither moved
nor in the way, and a glyph with no outline has no shape. For each slot
flagged to move, in stream order, the candidates are its place before any
fix, the fix it has, and the places inside its rectangle at which an edge of
its shape meets an edge of a neighbour's in its range, widened by the
neighbour's margin, along x and along y. Each is weighed by the distance
moved, a weight of 1; the ink it would overlap, at a weight past any move a
rectangle allows; the neighbour's margin it would intrude on, weighted by its
own `marginweight`; `NOABOVE` and `NOBELOW` against its proximate class's
glyphs, kept as ink is; and its alignment with a glyph of its own class, the
dearer by `sequence.valign.weight` the nearer their centres are than
`valign.height`. The diagonal sequence regions of `LEFTDOWN` are not weighed:
the GDL draws them in a figure whose geometry its text does not fix. The
least-cost candidate wins, the nearest to its start breaking a tie; a slot no
candidate clears of ink keeps its place and is named; a move smaller than
the pass's collision threshold is not made; and the ranges are run over as
many times as the pass's flags give. A kerned slot's advance then changes by
the least that leaves the sequence after it — up to the next slot kerned,
past any space — clear by its margin and the width of the spaces between,
along x alone and wherever the two overlap in height, inside its x limits; a
sequence nothing overlaps in height is kerned in as far as `min.x` allows. A
slot's fix is read back as `collision.fix.x` and moves where positioning
places it. The run is laid out once for kerning and each kern followed from
there: it changes its own cluster's extent, by which every cluster past it
along the line moves. Every slot pair compared — a slot against each neighbour
its candidates come from and against each at every candidate, a sequence
against the one after it, a kerned slot against its cluster — is charged
against `Limits::max_collision_work`, past which the slots not yet fixed or
kerned keep their places, and that is named; the rest of the work is linear in
the run.

**Justification.** A description's level records name, for each level, the
glyph attributes of its stretch, shrink, step and weight. A stretch is 32
bits, "stretched to 10 times its natural width" being more units than a
`SHORT` holds: the attribute the record names is its low word, and its high
word stands half-way from there to the level's shrink, the compiler writing
the stretches of the levels a program names, then their high words in the same
order, then the shrinks — read off the compiled face, as no document says it;
where the two attributes leave no room for one the stretch is the one word.
The justify call hands a run the slack its line wants, the justification
routine gives it out over the slots as each one's `justify.width`, and the
justification passes then run, and the positioning passes after them:
*Graphite's levels*, under *Justification* below.

**The output.** Each slot's glyph, a pseudo-glyph's real one, its cluster,
advance and offset; the run's warnings, each once (ruling 10).

**Ceilings.** Every count a hostile description can spend is bounded, and the
work past each bound is refused by name.

| Bound | Default | What it bounds |
| --- | --- | --- |
| `Limits::max_table_bytes` | 16 MiB | a compressed table's stated size |
| `Limits::max_attribute_runs` | 256 | the runs one glyph's `Glat` block is read through |
| `Limits::max_passes` | 64 | the passes a description runs |
| `Limits::max_context_length` | 64 | the slots one rule's machine reads (the OpenType bound, shared) |
| `Limits::max_rule_candidates` | 1 024 | the rules one position tries |
| `Limits::max_stack_depth` | 256 | one block of code's stack |
| `Limits::max_instructions` | 4 000 000, or 64 000 a glyph where that is more | the instructions a run executes |
| `Limits::max_glyphs` | as today | the slots insertions may grow the stream to |
| `Limits::max_attachment_depth` | 64 | an attachment chain |
| `Limits::max_collision_work` | 4 000 000, or 64 000 a glyph where that is more | the slot pairs collision fixing compares |

Rules, states and transitions are bounded by their tables' own sizes, which
the walk reads no further than its context bound; a pass's own `maxRuleLoop`
and `maxBackup` are the face's bounds on itself.

**Warnings.** The readers' refusals are a `graphite::Refusal` each, naming
its table, glyph, pass, rule, state or feature as the case has it, and they
reach a run's warnings as `Warning::Graphite`, each once. A `Silf` that
cannot be read, or holds no description, leaves the run as its `cmap` and
`hmtx` give it, named.

**The examples each mechanism is held to.** Every example is transcribed as
table bytes the test assembles — the GDL rules hand-compiled into the
tables, machines and code the GTF lays out — so that each rests on the
published tables and on nothing a tool decided; the one face a compiler wrote
is read for the numbers its code goes by, and shaped for what its program says
of it. Where the source's example is a rule, the test states the rule beside
the bytes.

| Mechanism | Examples | Count | Step |
| --- | --- | ---: | --- |
| Compression | The LZ4 Block Format's three literal lengths (48 as 15, 33; 280 as 15, 255, 10; 15 as 15, 0) and its offset of 1 repeating the last byte | 4 | FT-07d.4 |
| `Glat` and `Gloc` | The GTF's sub-box bitmap: bit 3 the lower right cell, bit 12 the upper left | 1 | FT-07d.4 |
| `Feat` | The `feat` chapter's flags 0xC001, the default setting index 1; the GDL's `ligatures` feature of four settings, default `std`; the GDL's `eng` with its hidden `Engs` | 3 | FT-07d.5 |
| `Sill` | The GTF's `en` as the bytes 101, 110, 0, 0; the GDL's language table of `sindhi`, `kurdish` and `urdu` | 2 | FT-07d.5 |
| Class maps | The compiler documentation's linear class 6 and indexed class 10 | 1 | FT-07d.6 |
| Finding a rule | The GDL's `X > Y / A _ A` over `A X A X A X A` (4.1.1); `A B C > X Y Z` before `A > D / _ B` (4.1.7); `B > Y / W A? _ C` and `C > D / B _ E` over `WABC` and over `WBCE` (4.1.7.1); `A > B / W _` and `A > C / _ X Y` over `WAXY` (4.1.7.2) | 5 | FT-07d.6 |
| Computing | The compiler documentation's 11509 pushed as 44 and −11; the GDL's `_ {ligatures == all}` (4.1.2), `_ {bb.height > 1000m}` (4.1.3) and the default test of a public and a hidden feature (6.9.2.1) | 4 | FT-07d.7 |
| Acting on the stream | The compiler documentation's `PutSubs 0 10 6`; the GDL's selection from a class (4.4.1), reordering (4.4.2), association (4.4.3), the dependent I moved by insertion and deletion, the joiner deleted into its consonant and the Thai split vowel (4.4.4), the ligature of three (4.4.5) and a user attribute set in one table and read in another (6.3) | 9 | FT-07d.8 |
| Substitution passes | The outputs of 4.1.1 (`A Y A Y A Y A`), 4.1.7.1 (`WAYC`, `WYCE`) and 4.1.7.2 (`WCXY`); the example file's dotless i, tone and modifier reordered, pitch letters as numbers, and raised glyphs (5.1); the alternating `A1 A2` chain backed up over (6.4.1) | 9 | FT-07d.9 |
| Bidi | The GDL's `ABC 123 DEF` (4.1.4.2); a parenthesis mirrored at an odd level (6.6) | 2 | FT-07d.9 |
| Positioning | Diacritics stacked through `^` (4.1.1); a shift (4.6.1); an advance (4.6.2); `kern.x` as a shift and an advance (4.6.2); composite metrics at levels 0, 1 and 2 (4.6.3); the lam-alef ligature's diacritics (4.6.8.1); the dotless i with its tilde (4.6.8.2); the four guard-space cases of the font topics | 11 | FT-07d.10 |
| Collision | The GDL's Nastaliq example: nuqtas fixed inside spaces' starts and ends (its pass 2), diacritics fixed and finals kerned (its pass 4), each held to what its text states — the collision removed, every glyph inside its rectangle, kerning along x alone | 2 | FT-07d.11 |
| Justification | The GDL's stretched and shrunk space (6.5.4); the five kashidas' stretch and step (6.5.4); the wide glyph substituted and the rest kerned (6.5.5); kashidas inserted while width remains (6.5.6.1); the ligature undone to stretch (6.5.6.2); level 0's white space (6.5.2) | 6 | FT-07d.13 |

Fifty-nine in all. The specification gives no worked example for `Silf`'s
header or a pass's layout; those are held to the vendored faces, whose
readings the tests state.

**The fixture faces.** Three faces under
`crates/tinker-pdf-shape/data/graphite`, each whole and unmodified — the OFL
reserves their names to the original versions, and cutting a table out would
make a modified one — each with its upstream licence:

| Face | What it carries | What H-64's person writes for |
| --- | --- | --- |
| Dai Banna SIL 4.000, Regular | `Silf` 4.0 with one line-break pass and one substitution pass, `Glat` 1, short `Gloc`, `Feat` 1 and an empty `Sill`; no OpenType Layout table, so it is the face the refusal and the Graphite path run on | the Latin letters its substitution pass composes with a combining accent from the pseudo-glyph map (`e` U+0301, `C` U+0327, `n` U+0303, `o` U+0308, `a` U+030A, `s` U+030C) and an accent after a letter it does not compose (`b` U+0301); New Tai Lue syllables with a prevowel, `ᦶᦂ` among them |
| Tagmukay 2.000, Regular | `Silf` 2.0 with two substitution passes of ligatures and component references, `Glat` 1, `Feat` 2 with `ss01` and `ss02`, and a `GSUB`, so the whole face takes the OpenType path | Tifinagh with its consonant ligatures, with each of `ss01` and `ss02` on and off |
| Awami Nastaliq 3.500, Regular | `Silf` 5.1 and `Glat` 3 compressed, octaboxes, long `Gloc` with 214 attributes, `Feat` 2, a `Sill` of five languages, twenty-one passes with pass constraints, a backed-up pass, a reversed pass, collision passes and kerning; and the one-lookup `GPOS` the precedence turns on | Urdu words through every pass, with the `ks` and `kas` languages' settings and the `hehk` and `lamv` features on and off |

H-64's person writes the expected glyphs and positions in the case format
FT-09.1 sets for every person-written expectation, the first of the formats
the person-written rows land, and FT-07d.17 reads them through it.

A fourth, `tests/graphite_compiled/justify.ttf`, is a test's and not vendored:
nine boxes of this repository's own and a program that names every
justification attribute and tests the mode, compiled once. Its README says
what is read off it and `THIRDPARTY.md` what wrote it.

### Graphite milestones

1. **The refusal** (FT-07d.2): `Warning::TableNotRun`. Exit,
   `tests/graphite.rs`:
   `a_face_carrying_only_graphite_tables_is_named_and_shaped_unshaped`.
2. **The faces** (FT-07d.3). Exit: `cargo xtask vendor` green;
   `the_fixture_faces_are_the_ones_vendored`.
3. **Glyph attributes** (FT-07d.4): `graphite/mod.rs`, `graphite/lz4.rs`,
   `graphite/glat.rs`. Exit:
   `every_glat_version_answers_the_attributes_it_stores`,
   `an_offset_past_the_glat_answers_none`, the compression and `Glat`
   examples counted.
4. **Features and languages** (FT-07d.5): `graphite/feat.rs`. Exit:
   `a_feature_keeps_its_default_unless_a_setting_names_it`,
   `a_language_takes_its_sill_settings`,
   `a_setting_the_face_does_not_declare_is_ignored_and_named`, the `Feat`
   and `Sill` examples counted.
5. **`Silf` and its machines** (FT-07d.6): `graphite/silf.rs`. Exit:
   `a_pass_finds_the_rule_its_machine_selects`,
   `a_class_map_answers_both_kinds_of_class`,
   `a_transition_past_its_table_is_refused_and_named`.
6. **Computing** (FT-07d.7): `graphite/machine.rs`. Exit:
   `each_computing_instruction_does_what_the_specification_states`,
   `code_that_fails_its_check_never_runs`,
   `a_program_past_its_budget_is_refused_and_named`.
7. **Acting** (FT-07d.8): `graphite/slot.rs`. Exit:
   `each_action_instruction_rewrites_the_stream_as_specified`,
   `an_inserted_slot_takes_the_cluster_the_design_states`,
   `an_insertion_past_the_glyph_ceiling_is_refused_and_named`.
8. **Substitution passes** (FT-07d.9): `graphite/pass.rs`. Exit:
   `substitution_passes_reproduce_the_specifications_examples`,
   `a_rule_that_never_moves_the_pointer_stops_at_the_loop_ceiling`,
   `a_right_to_left_run_is_passed_in_the_order_the_design_states`.
9. **Positioning** (FT-07d.10): `graphite/position.rs`. Exit:
   `positioning_passes_reproduce_the_specifications_examples`,
   `an_attached_slot_is_placed_at_its_attachment_point`,
   `an_attachment_cycle_is_refused_and_named`.
10. **Collision** (FT-07d.11): `graphite/collision.rs`. Exit:
    `collision_avoidance_reproduces_the_specifications_examples`,
    `two_colliding_slots_are_moved_apart_within_their_limits`,
    `a_slot_with_no_room_keeps_its_place_and_is_named`,
    `kerning_clears_each_sequence_by_its_statement`,
    `a_long_run_is_kerned_as_its_parts_are`.
11. **Shaping** (FT-07d.12): `Shaper::shape` runs the passes and the refusal
    retires. Exit: `a_graphite_only_face_is_shaped_through_its_passes`,
    `a_face_carrying_both_takes_the_path_the_design_states`;
    `epub_shaped.rs`'s
    `a_book_in_a_graphite_face_is_shaped_and_measured_as_drawn`, in the
    default and `bundled-fonts` builds.
12. **Justification** (FT-07d.13): `graphite/justify.rs`. Exit:
    `a_line_is_justified_by_its_faces_levels`,
    `the_compiled_faces_code_numbers_what_a_line_is_justified_by`,
    `a_line_of_several_runs_is_justified_as_one_run`; the layout crate's
    `tests/shaper.rs`'s `a_lines_elastic_runs_share_it`; `epub_shaped.rs`'s
    `a_justified_line_in_a_graphite_face_takes_its_levels` and
    `a_graphite_run_takes_the_place_of_its_own_spaces_alone`, in the default
    and `bundled-fonts` builds; `fingerprints.rs`'s
    `graphite_justification_is_stable_across_targets`.
13. **The fuzzer** (FT-07d.14). Exit:
    `every_graphite_fuzz_seed_shapes_without_panicking`; `cargo xtask check`.
14. **The fingerprint** (FT-07d.15). Exit: `fingerprints.rs`'s
    `graphite_shaping_is_stable_across_targets`, on Linux, Windows and
    `wasm32-wasip1`.
15. **The speed row** (FT-07d.16): `shape a Graphite paragraph` in MS-04's
    fonts group, 200 characters of Urdu through Awami Nastaliq's Graphite
    tables, its substitution, positioning and collision passes all running.
    Exit: `the_committed_baseline_agrees_with_the_tree` with the operation
    listed.
16. **Person-written expectations** (FT-07d.17, with H-64). Exit:
    `every_person_written_graphite_fixture_is_reproduced`,
    `every_specification_example_is_transcribed`.

### Graphite risks

| Risk | Mitigation |
|---|---|
| The specification numbers no slot attribute, glyph metric or process state, and a number read wrong moves the wrong thing silently | Each number is read off compiled code against the source it was compiled from — a vendored face's, or this repository's own face's for justification — and held by a test against that code; an attribute no compiled code reveals is refused by name rather than guessed; H-64's fixtures run the faces whole |
| The two GTF editions disagree (the octabox diagonals' order, a lookup class's search range, `PushFeat`'s operands, the stack machine's opcode range) and `pseudosOffset` names a field the text does not | Each disagreement is settled in *Graphite design* by the vendored faces' bytes, and a test holds the reading to them |
| The GDL leaves the justification routine to the application, so a face tuned to another gives a line's width to other glyphs | The routine is stated whole in *Graphite's levels*, stays inside every limit the face states, and comes to the width asked for wherever the face's glyphs allow |
| A face's passes make another width of a line than its slots were given | What a justified run gained is measured from its glyphs; one that gained more than was asked, or lost it, is left as it was shaped |
| Collision avoidance's search is described by its costs, not by its steps, so a face tuned to another search can come out units apart | The search is integer and deterministic, inside every limit the GDL states; H-64's fixtures for Awami Nastaliq are what hold its positions |
| A Graphite-first face carries a stub `GPOS` for another script, as Awami Nastaliq does | The precedence asks whether the run's script has a lookup to take, not whether a table is present, so its Urdu takes its passes; a run whose script the OpenType tables cover keeps today's path |
| A hostile description: offsets anywhere, counts that lie, a machine that never jams, code that loops or divides by zero, attachment cycles | Every read through `read::Bytes`; every count bounded (*Ceilings*); code checked before it runs; the `shape` fuzz target drives each table directly and through the sfnt directory (FT-07d.14) |
| A compressed table names a size it does not decode to, or a size meant to exhaust memory | The stated size is bounded before a byte is decoded, and the decoded length must equal it |
| An inserted or reordered slot breaks cluster monotonicity | Clusters are merged as `Buffer::reorder` merges them, and the fuzz target's assertion that clusters never go backwards carries over |
| The faces' licences | OFL-1.1, which `deny.toml` admits (ruling 18); each face vendored whole with its licence beside it |

## Justification

A justified line takes its slack in its spaces
(`crates/tinker-pdf-layout/src/flow.rs`, the alignment pass of a line). Three
more ways to fill a line are written down, and this section designs them: a
face's own justification suggestions, which ISO/IEC 14496-22 stores in its
`JSTF` table — lookups to enable or disable, and lookups whose values are a
maximum adjustment; **kashida**, the elongation of the join between two
letters of a cursive script, written here as extender glyphs inserted at the
join; and the justification levels of a **Graphite** face, which say of each
glyph how much of a line it can take. CSS Text 3's `text-justify` says which
of them a line may use.

The `JSTF` rules below are transcribed from the table's definition as
OpenType 1.9.1 publishes it (Microsoft's `JSTF` chapter), the text
ISO/IEC 14496-22 holds for the table; `text-justify` from CSS Text Module
Level 3, §6.4 and its subsections; and the kashida ranking from two published
sources on Arabic justification — W3C's *Text Layout Requirements for the
Arabic Script*, §7.2.5, and Elyaakoubi and Lazrek, "Justify Just or Just
Justify", *Journal of Electronic Publishing* 13(1), 2010, which states the
calligraphic rules of Benatia, Elyaakoubi and Lazrek, "Arabic text
justification", *TUGboat* 27(2), 2006. Graphite's levels are the Graphite
Description Language's, §6.5 of its manual (the *GDL*, under *Graphite
shaping*).

### Scope

- **`text-justify`** (`css-text-3` §6.4): `auto`, `none`, `inter-word`,
  `inter-character` and the legacy `distribute`, which computes to
  `inter-character`, parsed, cascaded and inherited into layout's style, each
  value given the method this build has for it.
- **`JSTF` read** (FT-07e.2): its script records, each script's extender
  glyphs, default and per-language `JstfLangSys` tables, each language
  system's priorities, each priority's eight `JstfModList`s — the `GSUB` and
  `GPOS` lookups to enable and to disable, for shrinkage and for extension —
  and its two `JstfMax` tables of `GPOS`-type lookups; carried on `Layout`
  beside `GDEF`, `GSUB` and `GPOS`.
- **The shaper's justify call** (FT-07e.3, FT-07e.4): a shaped run and a
  width to gain, in integer font units, in; the run with the width taken by
  `JSTF`'s priorities and then by kashida, and how much was taken, out.
- **Graphite's levels** (FT-07d.13): the same call for a run shaped through
  Graphite passes, the width given out over its glyphs as its face's levels
  say and turned into glyphs and advances by its passes.
- **The layout seam** (FT-07e.6): a justified line offers its runs their
  share of its slack through `metrics::Shaper`, records what each run's
  shaper took on its `TextRun`, and spreads the rest over the spaces as
  before.
- **The painter** (FT-07e.7): each justified run drawn with the glyphs the
  call gave layout, inserted glyphs included, and extracted as the text the
  book holds.
- **The price of the default** (FT-07e.8): a switch that sets `auto` on a
  joining run as `inter-character` is set, for H-143's figures.

### Non-goals

- **Shrinkage in line breaking.** A line is broken at its natural widths,
  first fit, as today, and justification only ever *adds* to a line: layout
  never asks for less than the natural width, so `JSTF`'s shrinkage lists and
  shrinkage `JstfMax`, and what a Graphite face says its glyphs can shrink by,
  are read and applied by the justify call when it is asked for a negative
  width, and no line asks for one. A breaker that let a line hold more text by
  shrinking it would measure every candidate line twice, and §6.4.1 makes
  negative space the user agent's option, not a requirement.
- **Spacing between the letters of scripts that do not join.**
  `inter-character`'s own method for Latin, CJK or Thai text — the slack
  spread between every pair of typographic character units — is not built
  here; such a run under `inter-character` is justified over its spaces and
  counted (*What `text-justify` asks*, below), unless its face states Graphite
  justification levels, which say of any glyph what it can take.
- **Graphite's measuring mode.** The GDL's `JMODE_MEASURE` lets an application
  measure text before it breaks its lines; a line here is broken at the widths
  its runs are shaped to, and no pass is run in that mode.
- **Calligraphic elongation.** Curvilinear kashida, stretched letter
  variants (`jalt`), swashes and compressed ligatures are not chosen; an
  elongation is extender glyphs on the baseline. A run whose joins `curs`
  attached takes no kashida, since a flat extender between glyphs joined off
  the baseline breaks the join.
- **Paragraph-wide optimisation.** No optimum-fit line breaking, no penalty
  for elongations stacked in consecutive lines; each line is justified alone.
- **Columns.** Justification of vertical text (FT-07b's columns) is not
  designed here.

### Design

#### What `text-justify` asks, and what this build gives each value

`text-justify` (§6.4) is `auto | none | inter-word | inter-character`,
initial `auto`, inherited, applying to text; `distribute` computes to
`inter-character` for legacy reasons. A word separator's justification
opportunity is its parent's value's, and an opportunity between two
typographic character units is their nearest common ancestor's (§6.4.1), so
layout reads the value **run by run**: a space belongs to the run that holds
it, and kashida is offered only between two letters of one run, whose nearest
common ancestor is that run's element. A join across a span boundary takes
no kashida.

| Value | Method in this build |
| --- | --- |
| `auto` | the slack over the line's spaces, in every script, a joining one's too — H-143's ruling (ruling 23) |
| `inter-word` | the same: word separators only, §6.4's own description |
| `none` | no justification opportunity: the run's spaces take nothing, and a line none of whose runs offers one is set at its start, as §6.4.3 sets a line that cannot be stretched under `text-align-last: auto` |
| `inter-character`, `distribute` | in a run that joins, the run's share of the slack is offered to its shaper's justify call — `JSTF`'s priorities, then kashida, §6.4.4's "cursive elongation" — and what the call does not take goes to the spaces; in a run whose face states Graphite justification levels, the run's part of the slack goes to its glyphs, its spaces among them, as those levels say; in any other run, the spaces |

**The value that selects kashida and `JSTF` is `inter-character`.** §6.4.4
forbids gaps between the joined letters of a cursive script and lets a user
agent "translate space distributed to justification opportunities within a
run of such typographic letter units into some form of cursive elongation";
`inter-character` is the value whose opportunities fall within such a run,
and `inter-word` puts none there. H-143 keeps `auto` on the spaces, so a book
asks for elongation by naming `inter-character`. A run "joins" as the
Arabic shaper decides it does (`arabic::joins`): it holds a letter whose
joining type joins. It selects a Graphite face's levels as well, whatever the
script: they state how much each glyph can be widened, a letter as well as a
space, which is a justification opportunity at every typographic character
unit its face gives one.

**What is counted.** The parser reads all five keywords into a
`TextJustify` of four values, `distribute` as `inter-character`, and a word
the grammar does not have is refused by value as every keyword property's
is. A run under `inter-character` that joins is elongated, and one set in a
face that states levels takes its slack by them (*The painter*, below); any
other is justified over its spaces, and the facade counts `text-justify`
against each element that draws such text in a justified block — text that
holds something other than white space, and nothing that joins or stands in a
face that states levels — at paint time where a run's text is known, as it
counts `font-kerning` against the standard 14: that is the half of
`inter-character` this build does not build.

#### `JSTF`, read (FT-07e.2)

`jstf::Jstf` is a view over the table's bytes, every read through
`read::Bytes` (ruling 1), every offset measured from the table that holds
it, a NULL offset absent:

- **The header**: `majorVersion` 1 — another is not read — and
  `jstfScriptCount` `JstfScriptRecord`s, each a tag and an offset. A script
  is found by its tag, the records scanned in their order; the tag is the one
  the run's `GSUB` script resolved to.
- **`JstfScript`**: the `ExtenderGlyph` table — a count and that many glyph
  ids, in the table's order — the default `JstfLangSys` and
  `jstfLangSysCount` records of a tag and an offset. The run's language
  selects a record; with none, or none for its tag, the default.
- **`JstfLangSys`**: `jstfPriorityCount` offsets to `JstfPriority` tables, in
  priority order, the first the least obtrusive suggestion.
- **`JstfPriority`**: ten offsets, in the chapter's order —
  `gsubShrinkageEnable`, `gsubShrinkageDisable`, `gposShrinkageEnable`,
  `gposShrinkageDisable`, `shrinkageJstfMax`, `gsubExtensionEnable`,
  `gsubExtensionDisable`, `gposExtensionEnable`, `gposExtensionDisable`,
  `extensionJstfMax`.
- **`JstfModList`**: a count and that many lookup indices into the `GSUB` or
  `GPOS` `LookupList`.
- **`JstfMax`**: a count and that many offsets to lookups of the `GPOS` form,
  in design order, read by the `GPOS` lookup reader over the `JstfMax`
  table's own bytes; a contextual positioning lookup there, which the
  chapter excludes, is skipped with a warning.

An offset past the table, a count past its bytes, or a version other than 1
answers `None` for what it leads to, never a panic. `Layout` carries the
table as `Layout::jstf`: `Layout::parse` reads it from the face, and
`Layout::with_jstf` adds it to a `Layout::from_tables`, whose signature
stays as it is. The `shape` fuzz target reads every structure of it.

#### The justify call (FT-07e.3)

`Shaper::justify(text, run, shaped, width)` takes the run as `Shaper::shape`
shaped it and the width to gain, in the face's integer units, positive to
extend; it returns the justified run and the units it took, never more than
`width`, and which priority and how many inserted glyphs took them.

1. **The language system** is the run's script's `JstfScript` and its
   language's `JstfLangSys`. A face with no `JSTF`, or none for the run,
   skips to kashida. The script's tag is the one its `GSUB` resolves to, its
   `GPOS`'s where the face has no `GSUB`, and where it has neither, the first
   of the script's tags the `JSTF` holds; the language is the one
   `Shaper::with_language` names. A run shaped through Graphite passes is
   justified by its face's levels instead of any of what follows (*Graphite's
   levels*, below), and one upright in a column comes back as it was asked
   about.
2. **Each priority stands alone**, the chapter says, "its suggestions are
   not added to the previous levels", and a suggestion that modifies a lookup
   already applied is applied "to an unmodified version of the glyph string".
   So priority `k` re-shapes the run from its text with its plan changed at
   the lookup level: the extension-enable lookups added and the
   extension-disable lookups removed, `GSUB`'s and `GPOS`'s each, the list
   reassembled in `LookupList` order. Its gain is the re-shaped run's advance
   less the original's. A disabled lookup leaves every stage of the plan; an
   enabled one that no stage runs joins the last substitution stage — the
   stage a feature switched on over the plan joins (`Shaper::with_settings`)
   — or the positioning list, reaching every glyph; one the plan runs
   already changes nothing, and one both lists name is disabled. `rvrn`'s
   stage, which no setting reaches, is not changed. A priority with no list
   and no `JstfMax` is not re-shaped.
3. **`JstfMax`.** The priority's extension `JstfMax` lookups run over the
   re-shaped run, each value record at its full value, through
   `apply::Runner` over their own lookup list — at an instance of a variable
   face, each value with its delta, as every `GPOS` value's is
   (*Variation-aware shaping*). They run after the plan's positioning lookups
   and before its attachments are resolved and its marks' advances zeroed,
   so a mark stays on a base they widen, and the most they add is what they
   add to the advances that survive that finish. That is the most the
   priority may add; "a text-processing client may choose to adjust a glyph's
   positioning by any amount from zero to the specified maximum", so when the
   width left is less, each glyph's adjustment is scaled to it in integers —
   `adjustment × left ÷ maximum`, rounded toward zero, the units the rounding
   lost given one at a time to the adjusted glyphs in logical order. A
   contextual lookup, a lookup of no `GPOS` type and a NULL or unreadable
   offset are skipped and named (`Warning::JstfMaxLookupNotRun`, by the
   priority and the lookup's index in its `JstfMax`).
4. **The choice.** A priority whose lookup changes alone gain more than the
   width overshoots and is not taken. Of the rest, the first whose gain and
   `JstfMax` together meet the width ends the search; with none, the one that
   took the most, the earlier on a tie. The search stops at the first that
   meets it, so a priority is re-shaped at most once.
5. **Kashida**, below, takes what is left, where the run joins.

Shrinkage is the same with the four shrinkage lists and the shrinkage
`JstfMax`, for a negative width, taking no more than it is asked for.

**Part of a run.** `Shaper::justify_within(text, run, shaped, width,
within)` justifies the part of a run that stands for `within`, a range of
`text`: a run shaped with a context either side that another run draws.
Only the glyphs whose clusters fall within it are counted and changed — a
priority's gain is their advance less theirs in `shaped`, a `JstfMax`
lookup moves no other glyph and counts none, and kashida reads its words and
letters from the range's text alone — so what the call takes is what that
part gains. A range that covers the run is `Shaper::justify`.

#### Kashida: opportunities and their ranking (FT-07e.4)

**An opportunity** is a join between two letters of one word of the run:
the first letter in a form that joins forward (initial or medial,
`arabic::forms`), the next one joining backward (medial or final), the two in
different glyphs — a ligature's components share one and have no join
between them to elongate — and no cursive attachment between them. The
inserted glyphs go after every glyph of the first letter's cluster, its marks
included, so a mark stays on its letter. A word is a stretch of the run
between characters that do not join (`Joining_Type` `U`), and its letters are
its characters of `Joining_Type` `D`, `R` and `L`: a mark (`T`) is no letter,
and a typed tatweel or `ZWJ` (`C`) neither a letter nor the end of a word, so
the join it carries is still the two letters' it stands between, elongated
before it.

**What is never elongated**: a word of two letters ("strictly prohibited",
JEP 2010), and the joins the same source prohibits for the letter Beh —
Beh followed by Ain, Seen, Feh, Qaf or Kaf — read for every letter of Beh's
skeleton by Unicode's `Joining_Group`: a letter of group `BEH`, `NOON` or
`YEH` followed by one of `AIN`, `SEEN`, `SAD`, `FEH`, `QAF` or `KAF`.
`ArabicShaping.txt` is vendored for its `Joining_Group` field at the pinned
Unicode version beside `DerivedJoiningType.txt`.

**The ranking**, each opportunity a key compared field by field, the
smallest first:

1. *Approval*, from the same rules: 0 for a join JEP 2010 approves — Beh's
   skeleton followed by `TAH`; 2 for one it authorises without approving —
   Beh's skeleton followed by `ALEF`, `HAH`, `DAL`, `REH` or `LAM`; 1 for
   every other.
2. *The word's length*: 0 for four letters or more, 1 for three — "usually
   kashida is not used in a word composed of three letters", so only where
   no longer word offers one.
3. *The place in the word*: the distance from the join after the second
   letter, "it is preferable to use kashida in the second letter".
4. *The place in the run*, the word nearest the run's logical end first:
   calligraphers elongate near the end of the line, and the run's end stands
   for the line's, which is where layout offers first.
5. *The cluster*, the earlier first, so the order is total.

**The fill.** One elongation a word — W3C's §7.2.5, "avoiding multiple
kashidas in a single word" — at the word's best opportunity, the words taken
in their best opportunities' order. An elongation takes extender glyphs
while the next one keeps its own length within the face's em and the run's
gain within the width, and the next word is elongated only when the one
before is full: so a line is elongated once where one elongation fills it,
JEP 2010's convention of one elongation to a line, and more only where the
slack is longer than an em. The extender glyphs are the `ExtenderGlyph`
table's for the run's script where the face has one — the longest that fits
first, the lower glyph id on a tie — and otherwise the face's glyph for
U+0640 TATWEEL, which joins on both sides (`arabic.rs`'s
`tatweel_joins_on_both_sides`), so no joining form changes; a face with
neither inserts nothing. Each inserted glyph takes its `hmtx` advance — the
instance's, at an instance, as every glyph of the run does — and no
offset, carries the **cluster of the letter before it**, and is marked
inserted on the `ShapedGlyph`, which is how the painter writes it with no
text. Where the letter is written with marks, each a cluster of its own, the
glyphs go after the marks and carry the last mark's cluster — the cluster of
the glyph before them, whatever it is — so the run's clusters stay in logical
order and that glyph, not they, takes the text the stretch stands for. The
glyph ceiling (`Limits::max_glyphs`) bounds the insertions; the first glyph
past it is not inserted, nor any after it, and the run records a warning
naming it and the cluster it would have carried
(`Warning::KashidaBudgetExceeded`). A join `curs` made is read off the run
as shaped, which keeps the pairs of glyphs a cursive attachment joined.

#### Graphite's levels (FT-07d.13)

A Graphite face says of each glyph how much of a justified line it can take
(GDL 6.5.4): its `justify.stretch` and `justify.shrink`, the most it can be
widened and narrowed by; its `justify.step`, what a change of its width is a
multiple of, positive where it is widened and negative where it is narrowed;
and its `justify.weight`, its part against its neighbours', 1 to 255. It says
so at up to four levels, and a rule of its substitution passes may set any of
the four on a slot, as the GDL's own takes the stretch from the white space at
a line's end.

**The run is passed again** (`graphite::justify_run`). Its stream is made anew
and its substitution passes run with `JustifyMode` at `JMODE_JUSTIFY`, which
is how a face makes a ligature only on a line that is not justified. The
routine below gives slots their parts of the width as `justify.width`; the
justification passes turn parts into other glyphs or more of them, and the
positioning passes into advances. The run they leave is the answer where it is
wider, or narrower, as was asked and by no more than the width, and what it
took is measured from its glyphs. A rule that drops some of what its slot was
given leaves the line that much short, which the GDL leaves to the face; a run
that gained more than was asked, or the other way, comes back as it was
shaped. A slot a justification pass inserts is marked inserted, as an extender
is, and carries the characters its rule associates it with.

**Which level.** Levels 1, 2 and 3 are tried in that order, "where in general
the higher level represents the more extreme or invasive approach", and then
0, the "emergency level", those the description has a record for. The first
whose slots can take the whole width is the one used; with none, the one whose
slots take the most, the earlier on a tie.

**How a level gives the width out.** The GDL leaves the routine to the
application, so that it "may differ somewhat in its exact effects from one
application to another"; this is the one here, in whole font units. A slot
that stands for text of the range asked about, with a stretch and a weight
above 0, is due its part, by weight, of what is left once every slot that can
take less than its part is full. A slot with a step takes the whole steps in
its part, and the slots with none share what is left, to the unit. What those
have no room for the slots with a step take in further steps, the one furthest
below its part first, one step each and then as many as are wanted, and each
only where it fits. So a level gives no more than the width, and all of it
wherever a slot without a step can take up the rounding. Slots alike in all of
this are taken in logical order. A negative width is given out in the same way
over the shrinks and the negative steps.

**A description with no level** has the white-space justification the GDL
gives every face at level 0: each slot that stands for white space alone can
be widened to 100 times its advance or narrowed to three quarters of it, all
weighing alike, those at the range's end left out as "not part of the line's
visible width"; and what the passes leave of a slot's part is added to its
advance.

**A line of several runs is justified as one would be**: each run left to
itself would choose its own level and give its own part out over its own
glyphs, and a line set in two styles would be uneven. `Shaper::stretches`
answers what each glyph of a run can take at each of its face's levels;
`graphite::share_line` shares a width over the glyphs of several runs by the
routine above, at one level for them all, and answers that level's rank — its
place in the order its face's own levels are tried, so that a face that states
level 0 alone shares a line at it with the first level of a face that states
three — and each run's part; and `Shaper::justify_at` justifies a run at the
level of that rank and at no other. A run rounds to its own steps.
`Shaper::states_justification` says which runs have levels.

The routine orders a run's slots and goes over them, a fixed number of times
at each level, and every run of the passes is held to the budgets shaping is
(*Ceilings*).

#### The layout seam (FT-07e.6)

`metrics::Shaper` asks three things of a provider for a justified line, each
with a default that declines, so that the lines of a provider that does not
justify are justified over their spaces:

- `justify(text, font, rtl, context, offer)` answers the points the provider's
  shaper took by changing a run's glyphs, at most `offer.slack` and never
  negative. An `Offer` is the slack the line has left and the run's `Share` of
  it: what the run's elastic glyphs are due, and the level the line is
  justified at.
- `elastic(run)` answers the parts of a run's text whose glyphs are
  **elastic**: they state how much of a line each can take, a space and a
  letter alike, as a Graphite face's levels do.
- `share(runs, width)` answers what each of several runs with elastic glyphs
  is due of a width, as a `Share`.

A justified line (`text-align: justify`, not its last line, not a line ended
by a preserved newline) with slack (`Builder::offer_slack`):

1. offers its runs whose `text-justify` is `inter-character`, and which the
   shaper measured, the slack still left, **from the line's logical end
   toward its start**, each in the context it was measured in: what lengthens
   a run where it joins may take all of it;
2. gives the elastic glyphs of those runs what the spaces among them would
   have taken of what is left, and all of it where the line has no other
   space, each run its share. A Graphite run's glyphs so take the place of its
   own spaces and of no others', and a line it shares with runs in other faces
   is as even as one justified by its spaces;
3. adds what a run took to its width and records the offer and the take on the
   run (`TextRun::justified`), so that the painter asks the same question and
   gets the same answer;
4. spreads the rest over the spaces of the runs whose `text-justify` is not
   `none`, what the elastic glyphs left of their part over the spaces they
   took the place of; with no space, sets the line at its start.

`flow.rs` asks for the shaper in its one place and keeps to it, so a run is
measured, justified and drawn by one path (`tests/shaper.rs`'s
`a_justified_run_is_measured_by_one_path`: a provider whose `advance`
panics still justifies). The layout crate gains no dependency edge.

#### The painter, and extracted text (FT-07e.7)

`BookMetrics` answers the call through `tinker-pdf-shape`
(`paint::elongations`): each of the run's segments in a face of the book's
own is shaped as `BookMetrics::shape_in` shapes it — alone, or with the run's
near context where it has one — and each of its bidi runs that joins, from the
run's logical end, is offered what the runs after it left. The width in points
is the face's units `width × units_per_em ÷ size`, rounded toward zero, so
that what the call takes never comes back as more than the line offered — a
width a millionth of a unit short of a whole number is that number, so a width
made of units comes back as them — the call justifies the segment's own glyphs
(`Shaper::justify_within`), and what it took comes back as `units × size ÷
units_per_em`, each one multiply and one divide, as every advance of the
segment is scaled. A segment in one of the standard 14 takes nothing.

The bidi runs whose faces state levels are the run's elastic parts, and are
offered its share, at the share's level (`Shaper::justify_at`): one alone all
of it, and several each its part by `graphite::share_line`, then, from the
last, the units their rounding to their own faces left. `BookMetrics::share`
shares a line over its runs by the same call. Runs in several faces and sizes
are shared in one unit, what each glyph can take scaled from its face's units
to 2³² parts of a point.

The painter shapes a justified run and calls the same justify with the offer
layout recorded, in the same context, so the glyphs it draws are the glyphs
layout measured; a slice cut at its spaces for its `word-spacing` places each
piece from that one shaping, the pieces beside it its context. A run cut at
its line's levels (`paint::split_at_levels`) is measured justified, each piece
taking the width of the glyphs its clusters hold — the extenders inserted in
it and what `JSTF` or its face's levels added to them — and a piece that
gained is justified by its gain where it is drawn, at the level the run was,
in the context of the pieces beside it.

**An inserted glyph stays out of the text.** `PageBuilder::glyphs` and
`PageBuilder::glyph_run` record a glyph's `/ToUnicode` text by the first
non-empty text it is drawn with, one text a code. An inserted extender is
written with **empty text**, so it never sets its glyph's entry; but the
extender is the face's tatweel glyph, and a book that also *types* a tatweel
gives that glyph the text "ـ", which every inserted copy would then extract
as. So each stretch of inserted glyphs is drawn inside a span whose
`/ActualText` is empty — `/Span <</ActualText ()>> BDC … EMC` (14.9.4),
through the writer that draws a dotted circle the shaper inserts
(`shaping::draw`) — and a reader reads nothing where an extender is drawn,
whatever its `/ToUnicode` says. What a Graphite face's justification passes
insert is written so too. The span is the inserted glyphs' and not the run's:
a reader reads a span as one unit of its line, where its first glyph is drawn,
so a run that stated its whole text would move that text within a line of
several runs. The cluster an inserted glyph carries is its letter's, so the
run's glyph-to-text correspondence is unchanged.

#### The price of the default (FT-07e.8, H-143)

H-143 rules that `auto` is justified over its spaces. FT-07e.8a measures what
the other answer would cost with **the `auto-elongation` cargo feature** of
`tinker-pdf-layout`, forwarded by the facade and off by default: with it on,
`auto` is set as `inter-character` is on a run that joins or whose face states
levels — the line offers the run its slack (`flow.rs`'s `offers_its_glyphs`),
and the provider elongates it where it joins (`tests/shaper.rs`'s
`auto_is_offered_to_its_shaper_only_under_auto_elongation`). The feature
changes nothing else, and no build the repository ships turns it on.

**The census.** `epub_conservation.rs`'s `elongation_price` is ignored,
prints each of its rows and `RAN`, and writes its build's rows of
`crates/tinker-pdf/tests/elongation_price.tsv`, keeping the other builds',
where they are committed (ruling 16) with the run, its revision and its day
in the commit's message; `the_committed_price_table_is_the_censuss_shape`
holds the table to the census's rows. A row is a build — the default or
`bundled-fonts`, each with `auto-elongation` off or on, read from the
binary's features — a book, and the book's pages, the bytes it is written to
and their FNV-1a digest. The books are the justified Arabic book under
`auto` and under `inter-character` (`tests/epub_support/book.rs`'s
`justified_arabic_book`: paragraphs of fifty words of beh, hah and meem in a
face with a tatweel and a `JSTF` whose one priority widens the space), a
Latin paragraph justified in the standard 14, and every committed book. Each
build's rows come from one run of it:

```text
cargo test -p tinker-pdf --test epub_conservation -- --ignored elongation_price --exact
cargo test -p tinker-pdf --features auto-elongation --test epub_conservation -- --ignored elongation_price --exact
cargo test -p tinker-pdf --features bundled-fonts --test epub_conservation -- --ignored elongation_price --exact
cargo test -p tinker-pdf --features bundled-fonts,auto-elongation --test epub_conservation -- --ignored elongation_price --exact
```

**What the table finds.**

- *The books whose pages move*: one, the Arabic book under `auto`, in the
  two builds with the switch: its lines are elongated, and it is written
  byte for byte as the same book under `inter-character` is. No committed
  book moves, nor the Latin book or the Arabic book under
  `inter-character`: each has one digest in all four builds, and
  `bundled-fonts` moves none of the books.
- *The test cases that change*: none of `epub_shaped.rs`, `epub_fallback.rs`
  and `epub_conservation.rs` fails in any of the four builds,
  `epub_shaped.rs`'s `a_justified_arabic_paragraph_under_auto_is_set_as_ruled`
  holding the ruled answer without the switch and the elongated one with
  it. Three of the layout crate's seam tests (`tests/shaper.rs`) answer
  otherwise under the switch, which offers their lines' `auto` runs to the
  shaper too, and each holds both answers:
  `a_justified_line_offers_its_slack_to_the_shaper_first` makes a second
  offer, to the `auto` run before the `inter-character` one, of what that
  run left, and the run takes none of it, so the line is set alike;
  `a_shaper_that_declines_leaves_the_line_justified_by_its_spaces` asks its
  declining shaper twice, and its `auto` line, whose shaper takes, is
  elongated, so the line spread over its spaces alone is the one whose
  shaper declines; and `an_answer_outside_the_offer_is_held_to_it` holds
  its refused answers to that line.
- *The bytes*: the elongated book is written larger than the same book
  spread over its spaces, in both builds alike; the table holds both.

**The time** to paginate and render the book is the benchmark set's
(MS-04): `layout/paginate and render the justified Arabic book, auto` and
`layout/paginate and render the justified Arabic book, inter-character`,
the second `paired_with` the first. The switch sets `auto` as
`inter-character` is, so the pair prices it in a build without it.
`baseline.json`'s machine entry names both unmeasured until FT-07e.8b takes
their figures, in release and in debug, in the default and `bundled-fonts`
builds, in the timing phase.

#### What H-64's person writes for (FT-07e.10)

- **Kashida**, over **Noto Naskh Arabic Regular** vendored into
  `crates/tinker-pdf-shape/data/arabic/` under `OFL-1.1`, which `deny.toml`
  admits, declared in `THIRDPARTY.md`. Six lines — بسم الله الرحمن الرحيم,
  محمد رسول الله, كتب الطالب الدرس, سلام عليكم, في البيت (a word of two
  letters beside a longer one) and تطبيق (Beh before Tah) — each justified
  through the call at its natural width plus a quarter, a half and one em,
  and at two em, which one elongation cannot fill. The person writes each
  line's glyphs and positions with the extenders where a reader of the
  script places them.
- **`JSTF`**, over a face `tests/justify.rs` assembles, since no vendored
  face carries the table: Latin glyphs with an `ffi` ligature lookup, a kerning
  lookup, and a `JSTF` of three priorities for `latn` — the ligature disabled
  for extension, the kerning disabled, and a `JstfMax` that widens the space
  by up to 360 units — and the strings "office affinity" and "waffle iron",
  each at widths that the first, the second and the third priority meets and
  one that none meets.

#### Bounds

Ruling 1 and the resource-exhaustion design hold the call to the shaper's
budgets: at most one re-shape a priority, and at most
`Limits::max_jstf_priorities` (64) priorities a call, the rest not tried and
a warning recorded once (`Warning::JstfPriorityBudgetExceeded`); `JstfMax`
lookups run under the run's `Limits` like any lookup; insertions under
`Limits::max_glyphs`. A `JstfModList` naming a lookup past its `LookupList`
changes nothing. The `shape_text` fuzz target justifies every run it shapes,
extending and shrinking it and extending it within the first half of its
text, and holds what the call takes to the width's sign and size and the run
it gives back to every property of a shaped run; the `shape` target justifies
the runs it takes through a Graphite description, and shares a line over what
their halves can take.

### Milestones

1. **FT-07e.2, `JSTF` read.** `crates/tinker-pdf-shape/tests/justify.rs`:
   `a_jstf_table_reads_back_as_assembled` (every structure of a table the
   test assembles), `an_offset_past_the_jstf_answers_none`,
   `every_jstf_fuzz_seed_shapes_without_panicking`; `cargo xtask check`.
2. **FT-07e.3, the priorities.** `tests/justify.rs`:
   `a_priority_extends_a_run_by_enabling_its_lookups`,
   `justification_stops_at_the_first_priority_that_fits`,
   `a_jstf_max_lookup_bounds_the_extension`,
   `a_face_without_jstf_returns_the_run_unchanged`, with the `cfg(test)`
   count of one re-shape a priority.
3. **FT-07e.4, kashida.** `tests/justify.rs`:
   `kashidas_fill_the_width_at_the_ranked_opportunities`,
   `an_inserted_kashida_carries_its_letters_cluster`,
   `a_word_with_no_opportunity_is_left_to_the_spaces`,
   `a_kashida_past_the_glyph_ceiling_is_refused_and_named`; `fingerprints.rs`
   `justified_shaping_is_stable_across_targets`.
4. **FT-07e.5, the property.** `tinker-pdf-css`'s `src/tests/parser.rs`
   `text_justify_parses_the_values_the_design_reads` and `src/tests/cascade.rs`
   `text_justify_cascades_as_the_design_reads`, every value read and
   cascaded, `distribute` as `inter-character`.
5. **FT-07e.6, the seam.** `crates/tinker-pdf-layout/tests/shaper.rs`:
   `a_justified_line_offers_its_slack_to_the_shaper_first`,
   `a_shaper_that_declines_leaves_the_line_justified_by_its_spaces`,
   `a_justified_run_is_measured_by_one_path`; every older layout test passes.
6. **FT-07e.7, books.** `crates/tinker-pdf/tests/epub_shaped.rs`:
   `a_justified_arabic_line_is_elongated_and_extracts_as_typed`,
   `a_typed_tatweel_beside_an_inserted_kashida_extracts_once`,
   `a_justified_line_is_measured_as_drawn` and
   `a_justified_run_cut_at_its_levels_is_drawn_as_measured`, under
   `inter-character`; `inter_character_asked_of_text_that_does_not_join_is_counted`;
   `tests/justify.rs`'s
   `a_run_justified_within_part_of_its_text_leaves_the_rest_as_shaped`;
   default and `bundled-fonts` builds.
7. **FT-07e.8a, the price.** `epub_conservation.rs`'s ignored
   `elongation_price`, its table `tests/elongation_price.tsv` held by
   `the_committed_price_table_is_the_censuss_shape`, and
   `every_justified_book_conserves_its_text_elongated_or_not`;
   `tests/shaper.rs`'s
   `auto_is_offered_to_its_shaper_only_under_auto_elongation`, and its
   three seam tests holding the switch's answers; the layout group's two
   justified operations, unmeasured, FT-07e.8b's figures in the timing
   phase.
8. **FT-07e.9, H-143 landed.** `epub_shaped.rs`
   `a_justified_arabic_paragraph_under_auto_is_set_as_ruled`: over its
   spaces in every build the repository ships, and as `inter-character`
   sets it with `auto-elongation`.
9. **FT-07e.10, the person's fixtures.** `tests/justify.rs`
   `every_person_written_justification_fixture_is_reproduced`, the kashida
   and the `JSTF` sets each counted.
10. **FT-07e.11, the speed row.** `justify a paragraph of Arabic` in MS-04's
    fonts group: a paragraph shaped, cut into lines and each line but the last
    justified through the call, by `JSTF` and by kashida. Exit:
    `xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree` with
    the operation listed.

### Risks

| Risk | Mitigation |
| --- | --- |
| Kashida placement is a reader's judgement, and ruling 13 lets no other engine settle it | The ranking is stated with its sources and adjudicated by H-64's person-written fixtures (FT-07e.10); until they land, every test is a face whose expected glyphs the test computes from the ranking, which shows the ranking applied and not that it is right |
| A line measured with one set of glyphs and drawn with another | One call, asked the same offer in the same context by layout and painter; `a_justified_line_is_measured_as_drawn` |
| An inserted extender extracts as text, or a typed one is lost | Inserted glyphs carry empty text, each stretch inside a span whose `/ActualText` is empty; `a_typed_tatweel_beside_an_inserted_kashida_extracts_once` |
| A hostile `JSTF` makes justification the denial of service | One re-shape a priority, 64 priorities a call, every lookup under the run's `Limits`, insertions under the glyph ceiling |
| A committed book's pages move | `auto` keeps its spaces (H-143), and no committed book declares `text-justify`; `epub_fallback.rs` and `epub_conservation.rs` hold the books |
| Flat extenders break joins off the baseline | A join `curs` attached takes no kashida |
| `inter-character` half built | The half not built is named here and counted by element in the books |

## Person-written expectations

*For ROADMAP row FT-09.* For a script neither published corpus covers, the
only expected answer ruling 13 admits is one a person wrote: text-rendering-tests
and aots are admissible because people wrote their expectations, and another
shaper's recorded output never is. H-64 is the person's act — a reader of the
script writing, from the face's own tables, the glyphs and positions the
script needs. This section fixes the format that person writes in, the
provenance every case carries, where the cases and faces live, the bar they are
wired into, how a script leaves [features/fonts.md](../features/fonts.md)'s
shaped-and-unverified row, and the rules of the two mechanisms refused until a
case exists: Syriac's Alaph and the topographical features of a joining script
the Universal Shaping Engine shapes.

The Alaph rules are read from the Unicode Standard, version 17.0.0, §9.3.2
*Syriac Shaping*, and from Microsoft's *Developing OpenType Fonts for Syriac
Script*, *Shaping features* and *Features*; the topographical stage from
Microsoft's *Creating and supporting OpenType fonts for the Universal Shaping
Engine*, *How the Universal Shaping Engine works* and *OpenType feature
application II*.

### Scope

- **The case format** (FT-09.1): a text file a person writes by hand —
  the text as code points, the face, its feature settings, language and
  direction, and per glyph its name or index, its cluster, its advance and its
  offsets — readable without reading this crate. It is the format every
  person-written row reads: FT-07a.8, FT-07b.10, FT-07d.17 and FT-07e.10 each
  add the fields their harness needs in their own section, by the extension
  rule below.
- **Provenance**: the author, the date, the author's standing as a reader of
  the script, and the face's source and SPDX identifier, whose absence refuses
  a case.
- **The bar** (FT-09.2): `crates/tinker-pdf-shape/tests/person_written.rs`,
  shaping each case as a consumer does and comparing it glyph by glyph, with a
  per-script ratchet and a `RAN` line.
- **Leaving the list** (FT-09.3), one delivery at a time.
- **Two mechanisms' rules**: Alaph's three forms (FT-09.4) and the
  topographical features under the Universal Shaping Engine (FT-09.5).

### Non-goals

- **Writing an expectation.** Nothing here, and no step, writes a case on a
  person's behalf. The bar's own check transcribes a published case,
  `SHARAN-1/1`, which people wrote; every delivered case is H-64's.
- **Another shaper's output, or a tolerance.** No expected value comes from a
  run of any program, and every number is compared exactly in the case's own
  units.
- **Pixels.** A case states glyphs and positions, not a picture: the outlines
  are the face's, and a picture would put the rasterizer between the reader's
  statement and the shaper's answer.
- **A face the allowlist does not admit.** It is not vendored (ruling 18); its
  script stays listed until its licence is the owner's to admit.
- **Partial credit.** A script leaves the list when every one of its cases
  passes, never on a share of them.
- **The other rows' harnesses.** Variations, columns, Graphite and
  justification read this format through their own tests and add their own
  fields; the bar here runs scripts along a line.

### Design

#### The case file

A case file is UTF-8 text with LF line ends and the extension `.cases`. Each
line is one statement, a keyword and its value separated by the first run of
spaces; a line whose first character is `#` is a comment, and a blank line is
nothing. A **header** comes first, each of its keywords once; then one or more
**cases**, each opened by a `case` line and holding the statements after it up
to the next `case` line.

| Header keyword | Value | Required |
| --- | --- | --- |
| `format` | `1` | yes |
| `script` | the ISO 15924 code of the script the file's cases are in, as Unicode's `PropertyValueAliases.txt` gives it for `Scripts.txt`'s values: `Syrc`, `Nkoo`, `Mong` | yes |
| `face` | the face's file name, in the case file's own directory | yes |
| `author` | who wrote the file's expectations | provenance |
| `standing` | the author's standing as a reader of the script | provenance |
| `date` | the day they were written, `YYYY-MM-DD` | provenance |
| `face-source` | where the face comes from: its publisher, its release or version, and where it was fetched | provenance |
| `face-licence` | the face's SPDX identifier | provenance |
| `units-per-em` | the em the file's numbers are written in, 16 to 16 384; absent, the face's own `unitsPerEm` | no |

| Case keyword | Value | Required |
| --- | --- | --- |
| `case` | the case's name, unique among its script's cases | yes |
| `text` | the text as code points, separated by spaces: `U+0712 U+0710` | yes |
| `direction` | the paragraph's direction: `ltr`, `rtl`, or `auto` for UAX #9's P2 and P3 | yes |
| `features` | feature settings over the default plan, as css-fonts-4 §6.12's `font-feature-settings` sets them: `liga=0 ss01=1`, each tag four letters or digits and each value a decimal number, `0` off; absent, the default plan | no |
| `language` | the OpenType language system tag, padded with spaces to four characters: `SYR`; absent, the script's default language system | no |
| `glyph` | one glyph, as below; one line a glyph, in drawn order | one at least |

A **glyph** line is `glyph <id> <cluster> <x-advance> <y-advance> <x-offset>
<y-offset>`:

- `<id>` is `gid` and a decimal glyph index, or the glyph's name as the face's
  own `post` table or `CFF ` charset gives it. A name the face does not give
  refuses the case, because a name resolved any other way is a guess about
  which glyph the person meant.
- `<cluster>` is the index, counted from 0 in the case's `text`, of the first
  code point of the characters the glyph stands for; an inserted glyph takes
  the cluster of the character that produced it. A case that states no
  clusters writes `-` in every glyph line, and one that states them writes
  them in every line.
- The advances and offsets are integers in the file's units: the pen moves by
  the advance after the glyph is drawn, and the glyph is drawn at the pen plus
  its offset, `y` upward. The last glyph's two advances may each be `-` in a
  case that does not state where its line ends.

The glyphs are listed in **drawn order**: left to right, as a reader reads
them off a proof, so a right-to-left word lists its last letter's glyphs
first. That is the order text-rendering-tests writes its glyphs in, and the
one a person can check against a printed line.

**The extension rule.** A keyword this format does not define refuses the case
in every harness that does not read it, so nothing a person writes is quietly
ignored. A row whose harness needs more — FT-07a's instance coordinates,
FT-07b's column, FT-07d's Graphite language, FT-07e's width to justify —
defines its keyword in its own section, and its harness reads the rest of the
file as here.

#### What is compared

Each case is shaped as a consumer shapes a line: `Shaper::shape_text` over its
text and direction, with its feature settings through `Shaper::with_settings`
and its language through `Shaper::with_language`; the runs are put in drawn
order by UAX #9's rule L2 over their levels (`bidi::reorder`), and a
right-to-left run's glyphs are walked from its end. The pen starts at the
origin, and for each glyph in drawn order:

1. **the glyph** is the one the line states;
2. **its cluster**, where the case states clusters, is the code point index of
   the glyph's byte cluster;
3. **where it is drawn** — the pen plus its offset, on each axis — is where the
   line's own advances and offsets draw it.

And where the case states it, **the pen's end** — the line's advance on each
axis — is where the line's advances leave it. A position is compared rather
than the advance and offset it was written as, because two ways of reaching one
point draw one line: a reader sees where a mark stands, and whether the pen's
share of it is the mark's advance or the base's is a convention of a shaper,
which no reader can see and none should have to know.

In the face's own units every number is the shaper's integer, compared
exactly. A file written at another `units-per-em` has each of the shaper's
positions scaled once, `units × N ÷ unitsPerEm` rounded half away from zero —
the arithmetic `tests/text_rendering.rs` scales by — and compared exactly with
the sum the file's own numbers give.

A case that does not reproduce fails with its first difference and a verdict:
the glyph **set** differs, their **order** differs, a **cluster** differs, or
only a **position** does — `text_rendering.rs`'s three, and the cluster.

#### Provenance, and what refuses a case

Every case carries its file's provenance. A file without one of `author`,
`standing`, `date`, `face-source` or `face-licence` refuses every case in it,
naming the field. A case is refused, each by name, as well for: a keyword the
format does not define; a header keyword after the first case or given twice;
a `format` other than `1`; a `date` that is no calendar day; a `face-licence`
with a character SPDX's identifier syntax does not allow; a `script` that is no
four-letter code; a character of the text in another script, `Common` and
`Inherited` aside, or a text with none in its own; a code point that is no
Unicode scalar value; a case without a `text`, a `direction` or a glyph; a
glyph name the face does not give, or an index past its glyphs; clusters stated
for some glyphs and not others; a `-` as any advance but the last glyph's; a
`units-per-em` outside its range; a malformed feature setting or language tag;
a case name its script has twice; and a face that is not in the directory or
that `Sfnt::parse` declines. A refusal fails the bar: it is a delivery to
mend, never a case to pass over.

#### Where cases and faces live

`crates/tinker-pdf-shape/data/person-written/` is one vendored tree: each
delivered face, whole and unmodified, its licence beside it as
`LICENSE-<face>`, and the `.cases` files that name it. `THIRDPARTY.md`
declares the tree with its faces' SPDX identifier, as it declares
`data/graphite`'s three faces, so `cargo xtask vendor` holds the licence to
`deny.toml`'s allowlist; the cases are this repository's own, contributed under
its licence as a test is. A face under an admitted licence other than the
tree's goes in a tree of its own beside it, `data/person-written-<name>`,
declared the same way, which the bar reads too. `.gitattributes` already gives
`crates/tinker-pdf-shape/data/**` `-text linguist-vendored`, so a delivered
face needs no attribute line.

The tree comes into being with H-64's first delivery: git keeps no empty
directory, and `cargo xtask vendor` requires every tree under a crate's `data/`
to be declared with its licence, which a tree with no face cannot be. The bar
reads a missing tree as nothing delivered, and its ratchet — which counts each
script's cases — is what notices a tree that went missing.

#### The bar (FT-09.2)

`tests/person_written.rs` reads every `.cases` file in the trees, refuses as
above, shapes and compares each case, and holds `PERSON_WRITTEN` — per script,
its cases and how many reproduce — as `text_rendering.rs` holds `PASSING`: a
ratchet whose rows the run must equal, so a case delivered, lost or newly
failing changes the table in the commit that does it, and a count that falls
is a visible edit. It prints one `RAN` line naming each script and its count,
and says so when no script has a case. It runs as `cargo test -p
tinker-pdf-shape --test person_written`; the crate declares no
`bundled-fonts`, so there is one build.

#### Leaving the list (FT-09.3)

A script leaves `fonts.md`'s shaped-and-unverified row, and H-64's list, when
every one of its cases reproduces, each states its clusters and every advance
— a person's case is whole — and its face is vendored as above. The row names
each script with its ISO 15924 code, which is what FT-09.3's test reads. A
script with a failing case stays listed, and each failing case goes in a triage
table with its verdict; the failure is a finding for the shaper's own rows
(FT-08's cluster models among them), never a reason to edit the case.

#### Syriac's Alaph (FT-09.4)

§9.3.2 makes U+0710 SYRIAC LETTER ALAPH right-joining with `Joining_Group`
`Alaph`, and gives its word-final forms three rules of their own, read with the
Standard's visual terms — *to its right* is the character before it in logical
order, *to its left* the one after — and characters of `Joining_Type`
`Transparent` skipped on both sides, so the Syriac counterpart of the Arabic
rule R1 takes precedence:

- **S1**: a left-joining character to its right, and a non-joining character
  or the end of the text to its left: **Afj**.
- **S2**: a character to its right that does not join to its left, other than
  one of `Joining_Group` `Dalath_Rish`, and a non-joining character or the end
  of the text to its left: **Afn**.
- **S3**: a character of `Joining_Group` `Dalath_Rish` to its right, and a
  non-joining character or the end of the text to its left: **Afx**.

Table 9-15 names the three final glyph types; Table 9-19 draws Alaph's five
forms, the two of a letter that is not final among them, **Xn** and **Xr**;
Table 9-18 lists the right-joining letters with their groups, `Dalath_Rish`
among them. Microsoft's Syriac specification names the features: `fin2` for
Alaph at the end of a word "when the preceding base character cannot be joined
to" and is no Dalath, Rish or dotless Dalath-Rish, `fin3` after one of those,
and `med2` for Alaph "in the middle of Syriac words when the preceding base
character can be joined to"; its *Features* section keeps Alaph out of `medi`.
So, with the start of the text read as a character that does not join, as a
space before Alaph is:

| Alaph | Form | Feature |
| --- | --- | --- |
| last letter of its word, joined to the letter before it (S1) | Afj | `fina` |
| last letter, after a letter that does not join to it and is no `Dalath_Rish` (S2) | Afn | `fin2` |
| last letter, after a letter of `Joining_Group` `Dalath_Rish` (S3) | Afx | `fin3` |
| followed by a letter of its word, joined to the letter before it | Xr | `med2` |
| followed by a letter of its word, not joined | Xn | `isol` |

Alaph's last-letter test is S1 to S3's *non-joining character or end of the
text to its left*: the next character in logical order that is not
`Transparent` is of `Joining_Type` `Non_Joining`, or there is none. Its join to
the letter before is `crate::arabic::forms`'s answer, unchanged; the table
above only renames the form an Alaph takes. The stages are Microsoft's
*Shaping features* order — `isol`, `fina`, `fin2`, `fin3`, `medi`, `med2`,
`init` — so FT-09.4 puts `fin2` and `fin3` after `fina` and `med2` after `medi`
in `JOINING_GSUB_STAGES`, each its own stage, and gives Alaph's glyph the mask
of its one form. `Joining_Group` is field 3 of `ArabicShaping.txt`, the file
FT-07e.4 reads for kashida's groups; FT-09.4 vendors it at the pinned 17.0.0
wherever it is not yet in the tree and compiles the property in `build.rs`. A
run with no Alaph shapes exactly as before.

#### The topographical features under the Universal Shaping Engine (FT-09.5)

The engine's stages are character classification, split vowels, cluster
validation, *OpenType feature application I* (basic cluster formation), glyph
reordering, and *OpenType feature application II*, whose first group is the
**topographical features**, `isol`, `init`, `medi` and `fina`, applied "as
required features on a per cluster basis in order to invoke a particular form
based on non-joining or white space boundaries", the boundaries being where a
character's `Joining_Type` does not join on the side a join would take, and
`ZWJ` and `ZWNJ` making or breaking one. The standard typographic features
(`abvs`, `blws`, `haln`, `pres`, `psts` and the rest) follow, and positioning
after them.

So a run that both joins (`arabic::joins`) and holds a character the engine
categorises keeps its syllables, as `Plan::Universal` cuts them, and takes one
form a character from `arabic::forms` over the whole run, because a join
crosses clusters. The four features are one stage each, in the order they are
listed, after `USE_REORDER_AFTER`'s pause and before the presentation group,
each lookup masked per glyph by its form and matched within its cluster as the
engine's other per-cluster features are. A run with no joining character, and
every run of a script the engine does not shape — Arabic, Syriac — keeps the
plan it has today.

### Milestones

1. **FT-09.1, this section.** Its exit is the section.
2. **FT-09.2, the bar.** `tests/person_written.rs`:
   `every_person_written_case_reproduces` runs and prints its `RAN` line with
   nothing delivered; `a_case_without_its_provenance_is_refused`;
   `the_harness_compares_what_it_claims` writes `SHARAN-1/1` into the format
   inside the test, passes it, and fails it with one glyph or one offset
   changed. `features/fonts.md`'s table of what adjudicates each script gains
   the bar, empty.
3. **FT-09.3, a delivery**, one run of the step per script H-64 delivers:
   `every_person_written_case_reproduces` passes with the script;
   `the_unverified_list_names_every_script_without_a_whole_fixture` reads
   `features/fonts.md`'s row and fails while a script whose cases all pass is
   listed, or one whose cases do not is missing; `cargo xtask vendor` and
   `cargo xtask check` pass with the face declared.
4. **FT-09.4, Alaph.** `arabic.rs`'s
   `alaph_takes_the_form_its_neighbours_give_it` holds each row of the table
   above against the rule worked in the test; H-64's Syriac cases pass in
   `person_written.rs`; `ucd_version.rs`'s
   `each_tree_holds_the_files_its_algorithms_need` names `ArabicShaping.txt`
   at 17.0.0; `text_rendering.rs`'s `PASSING` and `aots.rs` unchanged;
   `fingerprints.rs` gains a Syriac run.
5. **FT-09.5, the topographical stage.** `shape.rs`'s
   `a_joining_brahmic_run_keeps_its_syllables_and_its_forms` holds syllable
   numbers and form masks on a run worked by hand; H-64's cases for the script
   pass in `person_written.rs`; `text_rendering.rs`'s `PASSING` and `TRIAGE`
   and every Arabic-script case unchanged; `fingerprints.rs` gains the run.

### Risks

| Risk | Mitigation |
| --- | --- |
| A person's numbers are wrong, and a shaper that matches them is wrong with them | The standing and the face's source travel with every case, so a case is answerable to a person; a failing case is triaged before anyone decides which side is wrong, and the shaper is changed only on the specification's text, never to match a number |
| A case is written against one release of a face and run against another | The face is vendored whole and unmodified, its release named in `face-source` and in `THIRDPARTY.md`; another release is another delivery, whose cases run against it in the commit that brings it |
| A position written as advance and offset in a split this crate does not make fails a case that draws right | What is drawn is compared, not the split, so any split that draws the line passes |
| A field the harness does not read is ignored, and a case passes that says more than was checked | A keyword the harness does not read refuses the case |
| A delivered tree is deleted and the bar reads it as nothing delivered | `PERSON_WRITTEN` counts each script's cases, so a lost tree fails the ratchet |
| The bar compares less than it says | `the_harness_compares_what_it_claims` passes a published case and fails it with one glyph and with one offset changed |
| The Standard's and Microsoft's descriptions of Alaph read apart — Microsoft's `med2` example puts Alaph after a Waw, which does not join to it | The forms are read from §9.3.2's rules and Table 9-19, the features from Microsoft's definitions; H-64's Syriac cases decide, and FT-09.4 lands only with them |
| A face's licence is not on the allowlist | It is not vendored and its script stays listed (ruling 18) |
