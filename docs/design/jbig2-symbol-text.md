# JBIG2 symbol dictionary and text region

The symbol-dictionary-plus-text-region lineage of ITU-T T.88 — what OCR
pipelines emit, and therefore most JBIG2 in circulation — decodes through the
same `crates/tinker-pdf-filters/src/jbig2.rs` module that owns the
generic-region lineage, with clause 6.3's refinement beside it. What refuses,
refuses for a named reason (`Jbig2Refusal`), keeping the
placeholder-plus-warning contract of rulings 2 and 10 in
[../rulings.md](../rulings.md). The lineage is also written, losslessly
("The symbol encoder", below).

## Scope

- **Clause 6.5 symbol dictionary decoding**: the height-class loop, new-symbol
  bitmaps via the generic decoding procedure (6.5.8.1) with one shared context
  set per dictionary, import of symbols from referred-to dictionaries, and the
  export-flag runs of 6.5.10. Both the arithmetic and the Huffman variant
  (SDHUFF, including collective bitmaps coded with MMR).
- **Clause 6.4 text region decoding**: strip decoding with STRIPT and the S/T
  coordinate deltas, symbol ID codes, REFCORNER and TRANSPOSED placement,
  SBDSOFFSET, and the per-symbol combination operator, composited onto the page
  through `Bitmap::composite` (7.4.1.5 semantics).
- **Annex A integer arithmetic decoding** (IADH, IADW, IAEX, IAAI, IADT, IAFS,
  IADS, IAIT, IARI, IARDW/RDH/RDX/RDY) and the IAID procedure of A.3, layered on
  `MqDecoder::decode_at` / `MqContexts` in
  `crates/tinker-pdf-filters/src/mq.rs` — the coder is shared with JPX.
- **Annex B Huffman tables**: the fifteen standard tables B.1–B.15, custom
  tables from Tables segments (type 53, clause 7.4.13) resolved through segment
  references, and the runcode-assigned symbol ID code lengths of 7.4.3.1.7.
- **Clause 6.3 generic refinement region decoding** (GRTEMPLATE 0 and 1,
  TPGRON): it serves refinement-aggregate symbol coding (6.5.8.2), SBREFINE in
  text regions, and segment types 40/42/43.
- **Retained bitmap-coding contexts** (7.4.2): a dictionary that consumes a
  context starts from the one the *last* segment it refers to retained.
- **Segment references**: `Segment` keeps its number and its referred-to list
  — bounded, since the referred bytes must already fit inside the header —
  because a text region's symbol list is the concatenation of its referred-to
  dictionaries' exports in reference order (7.4.3), and custom tables are
  reached the same way. Shared dictionaries in `/JBIG2Globals` (ISO 32000-1
  7.4.7) need no plumbing of their own: globals segments are enumerated ahead
  of the image's own in `decode`.
- **The rest of T.88** ([ROADMAP](../ROADMAP.md) row FI-16): the random-access
  file organisation of Annex D.2, the colour palettes and coloured regions of
  Amendment 3 (05/2011) and the extended template of Amendment 2 (06/2003).
  Amendment 1 (06/2003) adds advice to encoders and nothing to read. See "The
  rest of T.88" below.
- **Lossless encoding** ([ROADMAP](../ROADMAP.md) row ED-27): a page's repeated
  shapes as an arithmetic-coded dictionary, a text region that places them and
  a generic region for the rest. See "The symbol encoder" below.
- **Bounds** in the `crates/tinker-pdf/tests/bounds_ledger.rs` style: symbol
  count, total dictionary pixel budget, text-instance count, and one symbol's
  extent against its page, each a named constant checked before allocation (the
  `packed_size` pattern) and each a ledger row. See "Bounds" below.

## Non-goals

- **Halftone regions and pattern dictionaries** (clauses 6.6, 6.7; segment
  types 16, 20, 22, 23) are a third lineage and not this document's design.
  They decode, and `every_halftone_file_reproduces_the_generic_picture` in
  `crates/tinker-pdf/tests/jbig2_lineages.rs` holds them to the corpus picture
  across every grey-scale template, a sheared grid, four cell operators,
  `HENABLESKIP`, ten bitplanes and an intermediate region refined by a type 42
  segment. One clause fact matters there: on C.5's MMR road every plane rides
  one datastream ended by T.6's EOFB, and 6.2.6 byte aligns after it, so
  without the alignment the second plane would start one bit late.
- **Writing what the amendments add, or a random-access file.** The encoder's
  regions are bilevel and at the four templates of T.88 itself, its streams are
  D.3's embedded ones, and `jbig2_file` frames those as D.1's sequential file.
- **Encoding with loss, refinement or Huffman codes.** A symbol the encoder
  writes is exact pixels of the page, coded arithmetically and never refined.
  Symbols that stand for shapes near them, and the refinements that bring them
  back, are [ROADMAP](../ROADMAP.md) row OC-12's.
- **No new crate.** `jbig2_decode` is bytes-in/values-out per ruling 8, and the
  fuzz target's contract — success returns exactly the page the caller sized,
  failure is exactly `FilterError::Unsupported(Capability::Jbig2)` — holds for
  this lineage as for the generic one.

## Design

**Where it lives.** Everything is in `jbig2.rs` behind its seams.
`understood()` covers every segment type the `kind` module names except the
colour palette (type 54), which `carries_content()` names so that it refuses
rather than being skipped. `Page` holds a symbol store — a `BTreeMap<u32, Vec<Bitmap>>` keyed by
segment number, `BTreeMap` for deterministic iteration per ruling 4 — filled
by `kind::SYMBOL_DICTIONARY` and read by the text-region arm of the
dispatcher. A text region whose referred-to dictionary is missing or refused
draws nothing and does not count a region, so the `page.regions == 0`
refusal at the end of `decode` keeps catching whole-file failure; a *partial*
page (one region of several missing) degrades with the warning, the
generic-region truncation bargain.

The entry points are `jbig2_decode`, which reports the coarse `Warning`;
`jbig2_decode_attributed`, which reports each `Jbig2Refusal` instead; and
`jbig2_decode_measured`, which also returns a `Jbig2SymbolExtent`, the symbol
figures a census reads.

**Reuse, named.** Per-symbol bitmaps decode through `decode_arithmetic` with
the dictionary's own `MqContexts` living across symbols (6.5.8.1 requires the
shared adaptive state). The Huffman variant's collective bitmaps reuse
`crate::T6Rows` exactly as `decode_mmr` does — one T.6 implementation in the
crate, and the 1-black polarity agrees. Placement math accumulates CURS/CURT
in `i64` and clips through `Bitmap::composite`'s silent-clip contract, so no
coordinate on the wire can index out of the page.

**Placement.** 6.4.5 advances the running coordinate past the symbol *before*
drawing for two of the four reference corners and *after* it for the other
two, and which two depends on `TRANSPOSED` — the right-hand pair when the
strip runs across the region, the bottom pair when it runs down. Either way
the edge the coordinate named on entry is where that side of the symbol
lands, so the coordinate the strip advances is corner-independent in both
modes and only the *other* one branches. One `composite_signed` serves both.
`every_transposed_text_region_reproduces_the_ordinary_picture`
(`jbig2_lineages.rs`) holds the four transposed variants to the corpus
picture.

**Refusals** (rulings 2, 10). `Jbig2Refusal` holds the precise conditions, in
the shape `jpx::Refusal` and `JxrRefusal` use, and `Jbig2Refusal::warning`
maps each onto the closed `Warning` set:

| Warning | What it covers |
| --- | --- |
| `Jbig2SegmentSkipped` | A segment this build does not decode (a type T.88 does not have, a region at the extended template, a random-access file whose headers have no end, an unknown data length it cannot resolve), a coloured region's colours, data that is not what it claims to be, or a callee's refusal |
| `Jbig2VariantSkipped` | A reference that does not resolve — a missing or wrong-shaped retained context, a custom table the segment does not refer to, a text region whose dictionary is absent or refused — and a reserved table selector or refinement with no refinement tables |
| `Jbig2SymbolLimitHit` | A cap, or symbol data that contradicts itself or its header |
| `Jbig2RegionTooLarge` | A region or page above the caller's output ceiling |
| `Jbig2BudgetSpent` | The whole decode spent `MAX_JBIG2_WORK_MULTIPLE` times what the ceiling holds |

`Jbig2VariantSkipped` stays distinct from `Jbig2SegmentSkipped` so the residual
after a capability is named rather than folded into the refusal it replaced.
`Jbig2Refusal::is_malformed` separates a file that is broken from a capability
this build lacks. Refusals are asserted by name in `jbig2.rs`'s tests, the
`jpx::tests::refusals` pattern.

**Verification** ([../verification.md](../verification.md)).
`fuzz/fuzz_targets/jbig2.rs` asserts exact output size, the exact refusal
error, warning dedup, and swapped globals; its committed seeds in
`fuzz/corpus/jbig2/` are replayed on stable by
`crates/tinker-pdf-filters/tests/jbig2_seeds.rs`. Ruling 13 rules out asking
another decoder what a page should look like, so the anchors are the standard
itself (T.88 Annex H.1) and the corpus's own ground truth, below.
Determinism: integer-only decoding, no `HashMap`, and a JBIG2-bearing render
fingerprint in `crates/tinker-pdf/tests/determinism.rs`.

`crates/tinker-pdf/tests/jbig2_census.rs` is an `#[ignore]`d test that walks
every JBIG2 stream in the fetched corpora and tallies the flags — with a
segment-header reader **written from clause 7.2 and sharing nothing with
`jbig2.rs`**, because a census taken with the decoder's own reader would agree
with that reader by construction, including wherever it is wrong.
`crates/tinker-pdf/tests/jbig2_attribution.rs` answers the other question,
which only the decoder can: why this build refused a file, by
`Jbig2Refusal`. Both run locally over the fetched corpora, with the other
corpus censuses.

### What the evidence can adjudicate

**Annex H.1.** The `ANNEX_H` constant in the filters crate's
`tests/jbig2_support/annex_h.rs` is the whole T.88 Annex H.1 datastream, byte
for byte, and its generic-region picture is transcribed in `jbig2.rs`'s tests.
Its symbols are printed too: segment 0's "p" in Figure H.2, and the "c" and "a"
of segments 2 and 9 in Figure H.4, which segment 2 also carries uncompressed,
twelve bytes for the two side by side. So are its text regions' placements, as
the list segment 3 decodes to and segment 10 decodes to again. What it pins:

- **The dictionary, both ways.** Segment 2 carries two symbols with
  `SDHUFF = 1`, through height classes, a collective bitmap and Tables B.1,
  B.2 and B.4; segment 9 carries the same two with `SDHUFF = 0`, through the
  MQ coder and Annex A's integer decoders. The two share no code below
  `Segment`, and `annex_h_codes_the_same_symbols_two_ways` asserts they decode
  to **byte-identical** glyphs. A prefix length wrong by one bit desynchronises
  the reader and yields noise, not a glyph.
- **The generic region, both ways.** Pages 1 and 2 draw *different text* from
  their symbols, so `annex_h_codes_one_picture_twice_and_both_ways_agree`
  asserts what is true: the generic region is coded both ways and both match
  the published picture.
- **The numbering across references.** Page 2's arithmetic text region
  (segment 10) refers to segments 0 and 9, and segment 0 is page 1's Huffman
  dictionary. 7.4.3 numbers a text region's symbols across the concatenation
  of every dictionary it refers to, in reference order, so the arithmetic page
  depends on the Huffman variant. A region whose referred-to dictionary is
  absent or refused is refused *whole* (`DanglingReference`), because drawing
  it renumbered produces a page that looks like text and says something else.
- **Refinement, through both templates.** Annex H.1 carries no refinement
  region segment (types 40, 42, 43), but page 3 is a refinement fixture in
  the other two shapes: segment 17 is a symbol dictionary with `SDREFAGG=1`
  importing from segment 16, 6.5.8.2's refinement/aggregate symbol coding at
  `GRTEMPLATE=0`; segment 18 is a text region with `SBREFINE=1` at
  `GRTEMPLATE=1`. `annex_h_page_3_decodes_its_refined_text` holds it.

**A round trip proves plumbing, not convention.** An encoder in this
repository and a decoder in this repository agree by construction, so a round
trip says a choice is *load-bearing*, never that it is T.88's.
`a_text_region_places_its_symbols_where_6_4_5_computes` shows the strip
coordinate accumulating, the out-of-band value ending a strip rather than the
region, the gap being measured from the previous symbol's far edge rather than
its origin, and the symbol code being as wide as the count needs; it cannot
show that the placement convention itself is right. H.1's list of placements
does: encoded, it is segment 10 byte for byte
(`h1s_text_region_re_encodes_byte_for_byte`).

**The corpus holds the twin the annex does not.** The pdf.js fixtures are one
399 by 400 bitmap encoded a dozen ways — four generic templates, MMR, TPGDON,
custom AT, a symbol dictionary, and refinement variants — each a lossless
encoding of the same picture. **The files that do not use a tool are
therefore ground truth for the files that do**, and the comparison is between
two of this engine's own decodes, so ruling 13 is untouched.
`crates/tinker-pdf/tests/jbig2_refinement.rs` points that instrument at clause
6.3 and `jbig2_lineages.rs` at the placement variants, custom tables, the
Annex B tables, retained contexts, unknown-length segments and halftones. They
are documents nobody here authored, and the instrument they are for is a whole
picture: an adaptive context is a probability model, so a decoder that gets it
wrong reads the same bits to a different answer and no unit test can see it.

**A fixture that passes under most values of an unknown is not evidence about
that unknown.** `bitmap-refine-customat-tpgron.pdf` reproduces under most
TPGRON slots, because its typical rows never fire. Likewise Annex H page 3's
dictionary refines a single 6 by 6 symbol — thirty-six coded decisions — which
is not enough information to separate candidate refinement templates; the
whole-picture fixtures are.

### Refinement (clause 6.3)

**The bit order in 6.3.5.3's figures is unobservable.** A context index names
an adaptive state slot and nothing else: the decoder reads and writes
`state[cx]`, every slot begins in the same state, and the MQ coder's A and C
registers are global. **Relabel every context through any bijection and the
decision sequence is bit-for-bit unchanged**, so only the *set* of positions
has to be right. `a_relabelled_refinement_template_decodes_identically` is that
argument as a test: the same thirteen positions in two different orders over
the same bytes, asserted to produce the same bitmap.

**The sets match the standard.** T.88's Figures 12 and 13 match the decoder
position for position:

| | figure | this file |
| --- | --- | --- |
| Template 0, destination | `RA₁` at (−1, −1), then (0, −1), (1, −1), (−1, 0) | `NOMINAL_REFINE_AT[0]` + `REFINE_0_HERE` |
| Template 0, reference | `RA₂` at (−1, −1), then the rest of the 3×3 | `NOMINAL_REFINE_AT[1]` + `REFINE_0_THERE` |
| Template 1, destination | (−1, −1), (0, −1), (1, −1), (−1, 0) | `REFINE_1_HERE` |
| Template 1, reference | a plus: (0, −1), (−1, 0), (0, 0), (1, 0), (0, 1), (1, 1) | `REFINE_1_THERE` |

Thirteen pixels and ten, which is what the two figures are captioned. 6.3.5.2's
edge rule — "all pixels lying outside the bounds of the actual bitmap or the
reference bitmap have the value 0" — is `Bitmap::get`'s behaviour, and the
alignment is `(X − GRREFERENCEDX, Y − GRREFERENCEDY)`, which is the *minus*
`decode_refinement_into` uses.

**TPGRON is the one number the relabelling does not cover.** 6.3.5.6's
pseudo-context is a bare number in the standard's own ordering, so in this
file's bit order it is determined from the corpus rather than transcribed: of
the 8 192 values template 0's slot can take, exactly one reproduces
`bitmap-refine-tpgron.pdf`, and of the 1 024 for template 1, exactly one
reproduces `bitmap-refine-template1-tpgron.pdf`. Those are `TPGRON_0` and
`TPGRON_1`.

**Clause facts the decoder depends on:**

- 6.5.8.2.3 makes the symbol code as wide as the whole dictionary needs —
  `SDNUMINSYMS + SDNUMNEWSYMS` — not as wide as the symbols decoded so far.
- 6.5.8.1: a dictionary carries one set of adaptive states from one symbol to
  the next, and that is as true of refinement as of the generic procedure. The
  *coder* restarts at each byte-aligned sub-stream because the stream does,
  but the statistics do not.
- 7.4.6.1: an intermediate region is not drawn. It waits in an auxiliary
  buffer for the segment that refers to it, so an intermediate text region is
  not composited, and an intermediate generic region is decoded and kept for a
  refinement region to refine.
- **The two reference offsets differ.** 6.4.11 *centres* a refined bitmap on
  the instance it replaces and shares the size difference between the two
  edges; 6.5.8.2.2 builds a symbol out of another symbol, with no instance and
  no strip, and its offset is `(RDX, RDY)` as coded. `refinement_offset` is
  6.4.11's alone, on both the arithmetic and the Huffman dictionary roads, and
  both dictionary encoders in the test module place a refined symbol at
  `(RDX, RDY)`. What adjudicates the reading is a real scan:
  `safedocs/0000337.pdf` refines symbols into different shapes, and decodes
  with no warning only under `RDX` alone.
  `a_refined_symbol_that_is_not_its_reference_s_size_pins_6_5_8_2_2` refines
  one 6 by 6 symbol into an 8 by 6 and then a 5 by 7, both at
  `RDX = RDY = 0`, and is the guard that stops 6.4.11's arithmetic leaking
  back; `split_offset` in the test module is written out separately from
  `refinement_offset` so a defect in the decoder is not mirrored by the
  encoder.

**The symptom is not diagnostic.** A desynchronised arithmetic decoder produces
noise whatever pushed it out of step: a mis-sized symbol code, a wrong
template and adaptive states reset per symbol all present as "the refinement
context template must be wrong". That is the argument for keeping a fixture
that renders a whole page wherever a decoder has an internal state a header
cannot check.

### Annex B tables and Huffman refinement

**The tables are transcribed from ITU-T Rec. T.88 (02/2000)**, which is
published free of charge. Three things hold them to it:

- The standard prints an `Encoding` column beside every line: the bit string
  itself. That column is redundant with the prefix lengths if and only if
  B.3's canonical assignment is right, so it is an independent check on the
  assignment *and* a second reading of the same table;
  `the_codes_b3_assigns_are_the_ones_the_standard_prints` asserts the printed
  codes of B.7, B.10, B.12 and B.15.
- `annex_h_codes_the_same_symbols_two_ways`, above.
- `jbig2_lineages.rs`'s `ANNEX_B_TABLES` family, because a table that is
  complete and wrong does not refuse — it draws a different picture, and only
  a whole picture can say so. Completeness (the lengths summing to one) is
  necessary and not sufficient.

**One clause fact follows.** No standard `SBHUFFDT` table can code zero: B.11,
B.12 and B.13 all begin at 1. So 6.4.5 step 1's initial delta is at least one
and a Huffman text region's first strip begins at `-SBSTRIPS` or above.

**Huffman refinement.** 6.4.11's envelope — `RI` as one plain bit, the four
deltas through a selected table, `BMSIZE`, byte alignment, and an arithmetic
sub-stream the bit reader steps over — decodes for text regions, and the
dictionary road (`SDHUFF` with `SDREFAGG`) decodes through both 6.5.8.2.2's
single refinement and 6.5.8.2.1's aggregate. `bitmap-symbol-texthuffrefine.pdf`
selects B.14 and `bitmap-symbol-texthuffrefineB15.pdf` selects B.15.

**The corpus adjudicates the envelope, not the tables**: those files code every
delta as zero, so the only line either table exercises is its one-bit code for
0. Three fixtures in `jbig2.rs` code one picture two ways with non-zero
deltas:

- `a_huffman_text_region_refines_through_b14_with_non_zero_deltas` selects B.14
  with `(RDW, RDH, RDX, RDY) = (2, 1, −1, −2)` — all four of its three-bit
  lines — and compares the page against the same picture placed by an
  *arithmetic* dictionary and region, over two roads that share almost no
  code.
- `a_huffman_text_region_refines_through_b15_with_non_zero_deltas` does the
  same through B.15, whose lines carry an offset inside a range as well as a
  prefix.
- `a_huffman_dictionary_refines_at_every_non_zero_line_of_b15` walks B.15
  outwards — a one-bit range, then two, three and four either side of zero,
  then the two open-ended lines at ±31 — refining once per pair and comparing
  each against the same symbol coded plainly.

Both text-region fixtures place their instance at (2, 3) rather than at the
origin so the bit reader is **not** on a byte boundary when `BMSIZE` has been
read; 6.4.11's alignment before the sub-stream is then a fact they depend on.

What refuses: a reserved selector value, a custom-table selector the segment
refers to no Tables segment for (`CustomTableMissing` — 7.4.2.1.6 and
7.4.3.1.6 hand referred-to tables out by position, so one short renumbers
every selector after the gap), and a delta that sizes an instance to nothing
(`RefinedSizeOutOfRange`). `a_refining_huffman_region_still_refuses_what_it_cannot_read`
asserts the selector and size cases by name.

### The rest of T.88

Three things T.88 and its amendments define are read by their own steps. None
of them can be in a PDF by its own rules — ISO 32000-1 7.4.7 has a stream use
the embedded organisation, and an image of the filter is one bit a pixel — so
each matters for a file pasted into a stream whole, or a producer that did not
read that clause. Random access and colour are read. The extended template is
not met in silence before its step lands: a region at it is refused by name
(`ExtendedTemplate`).

**Random access (FI-16.2).** D.2 is D.4's header with bit 0 of the flags byte
clear, every segment's header in order, and then every segment's data in the
same order. `read_segment` splits where 7.2 does: `read_header` reads the
number, the type, the referred-to numbers, the page and the length, and
`SegmentHeader::take` the data from wherever the reader stands. The sequential
and the embedded organisation take each header's data at once; the
random-access one reads headers to the end-of-file segment's and then takes
each one's data in its turn. What comes out is the same list of `Segment`s, so
nothing past `segments()` knows which organisation it was.

- The end-of-file segment is what says where the headers end: D.2 makes it the
  last because "otherwise, it is impossible for the decoder to determine when
  it has read the last segment header". A file whose headers stop short of one
  is refused by name (`UnendedHeaders`) and is malformed.
- 7.2.7's unknown data length is found as in the other organisations, by the
  region's own terminator, when the data before it has been taken. The scans
  cover disjoint bytes, so the read stays linear in the file.
- Data cut short ends the list at the segment it was cut in, as it does where
  the header stands beside it: the headers after it say what else there was,
  and `Truncated` says it is gone.

A header is eleven bytes at least, so the input bounds the headers kept. The
instrument is the twin: the standard's own file, Annex H.1, put in D.2's order.
Its segments come out the same list, and each of its pages the same page.

**Colour (FI-16.3).** Amendment 3 gives a region a colour. What it defines:

- A *colour palette* segment (type 54, 7.4.16) is a flags byte — bit 0 says
  another follows, bits 1 to 4 the space, RGB, sRGB or Adobe RGB, bits 5 to 7
  nothing — then CPNCOMP and CPCOMPLEN, a byte each, the latter 1, 2 or 4, then
  CPNVALS in four bytes (7.4.16.1.4; Table AMD3-1 says eight bits, and the
  syntax clause is the one a reader follows), then the values, CPNCOMP fields
  of CPCOMPLEN bytes each. It refers to nothing (7.3.1).
- A region's colours are the thirty-two of Table AMD3-3 and after them the
  values of every palette it refers to, in reference order. The table prints
  id 16 as `288, 168, 0` and as `#ffa500`; no component is 288, so the
  hexadecimal column is the one read, for every id.
- Bit 3 of 7.4.1.5's region flags is COLEXTFLAG, for generic and text regions.
  The region's operator is REPLACE and its background transparent, so only what
  it paints replaces anything.
- A coloured generic region is one colour, whose id is the last four bytes of
  its data (6.2.7). A coloured text region has a colour an instance, in a
  section at the end of its data (6.4.12): the ids as a T.45 codestream of one
  component of one byte and SBNUMINSTANCES values, then the section's length in
  four bytes, those four counted.
- Bit 7 of the page's flags says it may hold such regions, and then its
  background is transparent whatever bit 2 says.

The two readings of a coloured page:

- `jbig2_decode` gives one bit a pixel, because that is what its caller's image
  is. A coloured region leaves its shape there: black where it paints, whatever
  the colour, the page as it was where it does not, and `ColourExtension` for
  the colours lost.
- `jbig2_decode_coloured` gives the same page with them: the one-bit rows, a
  two-byte index for each pixel — 0 where no colour is on it, else one more than
  the colour's place in a list — and the list, each colour its space, its bytes
  a component and its components as the palette wrote them. A pixel that a plain
  region changes or paints after has no colour any more; one that its operator
  leaves as it was keeps it (`Tints::cover`). Nothing is converted: what a value
  of a space means is colour management's to say, and this crate has none
  (ruling 8). The indices are made when the first coloured region is, and
  `max_output` covers them with the rows. It has no caller outside the tests
  until a row opens a JBIG2 file for itself.

A palette's values are in its segment, so its data bounds them and CPNVALS is
checked against it before anything is kept; an id past the colours refuses the
region by name (`ColourIndexOutOfRange`), and a colour section that is not
6.4.12's does too (`ColourSectionMismatch`). A palette that cannot be read
(`ColourPaletteMismatch`) refuses every region that refers to it, since an id
past it would be another colour. None of the three refuses anything in
`jbig2_decode`, which has the shape to draw either way. A coloured region that
waits to be refined loses its colours by name, for what refines it is black and
white (7.4.7), and so does one whose data length is unknown, whose id 6.2.7
finds by the length in the header. The runs are read by a reader that takes any
number of components and any length of them, because T.45's Appendix I publishes
one codestream and its ten colours, of three components each, and it is the only
example any of this has.

**The extended template (FI-16.4).** Amendment 2 gives template 0 twelve
adaptive pixels where it had four: EXTTEMPLATE, bit 4 of 7.4.6.2's flags, read
only where MMR is 0 and GBTEMPLATE 0. Four pixels are fixed, (−1, −1), (0, −1),
(1, −1) and (−1, 0); the nominal places of A1 to A12 are (−2, 0), (0, −2),
(−2, −1), (−1, −2), (1, −2), (2, −1), (−3, 0), (−4, 0), (2, −2), (3, −1),
(−2, −2) and (−3, −1).

- 7.4.6.3 calls the field 32 bytes and lists bytes 0 to 23, twelve pairs; the
  list is what is read. `unknown_length_extent` starts its search past all of
  them.
- Those sixteen places are the sixteen template 0 reads with its own four at
  their nominal ones, and which slot of the context holds which is unobservable
  ("Refinement", above), so a region at the extended template's nominal places
  is, coded byte for coded byte, the region at template 0's. That makes Annex
  H.1's segment 11 an example for a feature nobody published one of: its nine
  coded bytes behind twenty-four adaptive ones are the same picture.
- 6.2.5.7's pseudo-context for TPGDON is unchanged, and is a set of the
  template's slots, not of places on the page: the slot an adaptive pixel is
  moved out of keeps its part in it. So a slot is numbered by its nominal
  place, which puts all sixteen where template 0 has them, and
  `tpgdon_context(0)` serves both.
- The adaptive pixels travel as a slice, four or twelve, through
  `RolledContext` and the tests' `context()`. A region whose twelve are all at
  their nominal places takes template 0's rolled road.
- D.4.2's flags gain two bits, 2 for a file with such regions and 3 for one
  with coloured ones. They announce and decide nothing, so neither is checked
  against what a file holds; a file that is written has the second where it
  must (`jbig2_file`).

### Bounds

Four caps, each `pub`, each a row of `crates/tinker-pdf/tests/bounds_ledger.rs`
with a `**This cap**` table in its own doc comment and a clock-free `#[test]`
in `jbig2.rs` that fires it by name:

| | `MAX_JBIG2_SYMBOLS` | `MAX_JBIG2_SYMBOL_PIXELS` | `MAX_JBIG2_TEXT_INSTANCES` | `MAX_JBIG2_SYMBOL_PAGE_MULTIPLE` |
| --- | ---: | ---: | ---: | ---: |
| A 200-page bilevel scan sharing one global dictionary | 20 000 | 25 000 000 | 5 000 per region | 1 |
| A 300-page reflowable book | 0 | 0 | 0 | 0 |
| The cap | 100 000 | 67 108 864 | 4 194 304 | 4 |

The first three yardsticks are **arithmetic about a plausible file, written
down so it can be argued with**: a 300 dpi A4 text page reduces to a few
hundred distinct glyph bitmaps and a few thousand placements, so a 200-page
document sharing one global dictionary reaches the low tens of thousands of
symbols. Their published figures carry `(estimate)`, and
`every_bound_publishes_the_number_it_is` parses the suffix. The comic and
fixed-document columns hold that scan although neither format decodes JBIG2,
because the honest zero would leave the only two "does this cap refuse a real
file" checks saying nothing about these rows; `SCAN_SYMBOLS` carries that
notice.

The second cap is in pixels because that is what the decoder charges; a byte
figure would have to pick a packing. A symbol's *size* is nowhere in a segment
header — 6.5.5 accumulates both dimensions inside the arithmetic coder — so a
census that shares no code with the decoder can count symbols and cannot
measure one. `jbig2_decode_measured` is how it measures them.

**`MAX_JBIG2_SYMBOL_PAGE_MULTIPLE` is a relation rather than a quantity.** It
bounds one symbol against the page it will be composited onto, so its currency
is a multiple of `/Width` and `/Height`. T.88 does not forbid a symbol larger
than its page, so this is a bound this build chooses. Its yardstick is a
measurement rather than arithmetic: `jbig2_census.rs` decodes every symbol of
every JBIG2 image in the fetched corpora and reports the smallest whole
multiple of each page that admits its symbols. It is charged **per dimension**
rather than per area: a symbol one row tall and a page's worth of pixels wide
has the page's area and none of its shape, and clipping it to the page loses
all but one row; an area bound admits that symbol and this one does not. The
seed `fuzz/corpus/jbig2/symbol-dictionary-spends-the-pixel-budget` is that
symbol, 246 988 by 1 against a page of 1 by 1.

### The generic-region encoder

Not this document's lineage, but it shares the coder, and codes a symbol's
pixels as it codes a region's. `mq.rs`'s `MqEncoder` is public, and
`jbig2/encode.rs` (`jbig2_generic_encode`, `jbig2_generic_region_segment`) walks
the decoder's own row loop: the decision sequence is the same one, and the
contexts are the decoder's own `RolledContext`. It takes a packed raster and a
caller's stride rather than a `Bitmap`, copying with the padding bits past the
width cleared, and `Jbig2EncodeError` refuses a caller that describes its own
buffer, its template or its adaptive pixels wrongly: a pixel outside Figure 7's
field is one the decoder has not decided when it reads it. Ruling 2 does not
apply to any of them; there is nothing to degrade to when the pixels asked for
were never handed over.

**What it writes, and what it does not.** All four templates with the adaptive
pixels anywhere in that field, 6.2.5.7's TPGDON with the canonical SLTP choice,
and 7.4.6's region segment *data*. Not: MMR generic regions (`ccitt_g4_encode`
is the T.6 coder 6.2.6 defers to, and a second copy is a second thing to get
wrong), refinement, halftones, pattern dictionaries, USESKIP, or any part of a
JBIG2 file above one segment's data.

**What adjudicates it, and its limit.** Annex H.1 segment 11 — nine published
bytes for a published picture at template 0 with TPGDON and the nominal AT
pixels. Encoding the picture reproduces the bytes, which pins the MQ
registers, `BYTEOUT`, `FLUSH`, the AT layout, 6.2.5.7's SLTP rule and *which*
pixels template 0 reads. It does **not** pin the context numbering: a context
index is only a label into an array whose slots all start identical, so any
bijection of the numbering is invisible to a coder, and a published bitstream
is what a coder produced. A second published datastream would not fix that.
`template_context_bits_match_the_figures` is the test that holds the
numbering to the figures.

### The symbol encoder

`jbig2/encode_symbols.rs` writes a bilevel page as a dictionary of the shapes it
repeats, a text region that places them and a generic region for the rest. It is
lossless by construction: a symbol is pixels of the page and nothing else, and
what no symbol covers is coded as it stands. SDHUFF, SDREFAGG, SBHUFF and
SBREFINE are all 0.

**Symbols (ED-27.2).** A symbol is the shape of an 8-connected component of the
page's black pixels.

- The components are found from each row's runs, by joining the runs that
  touch: under 8-connection a run touches one in the row above that it overlaps
  or meets at a corner. What is held is the page's runs, never a label a pixel.
- A component is its box and its runs measured from the box's corner. Two of
  one size with the same runs are one symbol: every pixel decides, not a hash
  of them.
- A component's box may hold other ink, as a frame's does, so a symbol is its
  component's own pixels alone. Components share no pixel, so drawing each by OR
  where it was found is the page again.
- Symbols are numbered by height, then width, which is the order 6.5.5's
  height classes want, and then by their runs, so the numbering is the same on
  every target.

**The dictionary (ED-27.3).** `jbig2_symbol_dictionary_segment` gives 7.4.2's
segment data for a list of bitmaps, at the SDTEMPLATE and the AT pixels asked
for. The symbols are numbered as the list has them, a run of one height being a
height class; all are new and all are exported, so 6.5.10's runs are 0 and
their count. One coder and one set of generic contexts run through the whole
dictionary (6.5.8.1), beside those of IADH, IADW and IAEX.

**The text region (ED-27.4).** `jbig2_text_region_segment` gives 7.4.3's segment
data for a list of instances, each a symbol's number and where its upper left
corner goes, and the sizes of the symbols the region's dictionaries export.
6.4.5 is read backwards:

- REFCORNER is BOTTOMLEFT, so the letters that stand on one line share a T.
- An instance is in the strip its T falls in, `T div SBSTRIPS`, and a strip's
  instances are coded by S.
- A strip codes its distance from the last one, in strips, and the distance
  between their first S's. An instance after the first codes the gap from where
  the last one left CURS, less SBDSOFFSET; each codes its T in the strip, where
  a strip is more than one row, and its symbol's number in `⌈log2 SBNUMSYMS⌉`
  bits. OOB ends every strip, the last too.
- SBSTRIPS, SBDSOFFSET and how many strips above the region T starts are the
  caller's, because 6.4.5 leaves them to the encoder and H.1 chose its own.

**A page (ED-27.5).** `jbig2_page` gives the two streams ISO 32000-1 7.4.7 has:
the globals, which hold the dictionary as a segment of page 0, and the image's
own, which holds the page information segment, the text region and the generic
region of the residue, and nothing to end the page or the file. What becomes a
symbol is decided by what it saves:

1. The page is coded whole as one generic region at template 0, and every
   context's 0s and 1s are counted on the way. This is also what is written
   when symbols do not pay, with no globals.
2. The candidates are the shapes the page has twice or more. The counts say
   what each decision costs in its context, so they say what a shape costs the
   page at each place it stands — its box, and the pixels around it whose
   contexts it reaches, less what white paper costs there — and what it costs
   the dictionary once. A candidate becomes a symbol where the first, at every
   place, is more than the second and its instances. Costs are whole 256ths of
   a bit, from an integer logarithm (ruling 4).
3. The dictionary is coded at each of the four templates and the text region
   with strips of 1, 2, 4 and 8 rows, SBDSOFFSET being the commonest gap that
   fits its five bits; the shortest of each stands, and the first of equals.
4. The residue is the page less the pixels of every instance, coded as a region
   the size of its ink's box, or not at all where nothing is left.
5. The page of symbols stands where it is shorter than the single region, both
   its streams and every segment header counted, by more than the caller says a
   second stream costs the file it goes into: in a PDF, an object.

**What a page may cost its reader.** The decoder refuses a page that costs more
than `MAX_JBIG2_WORK_MULTIPLE` times its pixels, and one it refuses is lost. So
the encoder counts in the decoder's units — a symbol's pixels and the copies
made of it, a placement's box, the two regions — and holds a page to half of
that, and its symbols, their pixels and its instances to the caps under
"Bounds". Diagonal hatching is the case that needs it: its lines can be one
shape with a box near the page's size, placed as often as there are lines.
Candidates are taken by the runs they save for the work they ask, and one the
budget has no room for is left in the residue. A page of more runs than a text
region may hold instances is a dither and not print, and is coded as one region
without looking for symbols, which bounds what the search holds.

**What adjudicates it.** Every output is decoded by this crate's decoder and
compared with its input: generated print in `encode_symbols.rs`' tests, and
whatever page an input draws in the fuzz target `jbig2_encode`, which runs each
of the segments at the input's own parameters as well. That says nothing is lost
and not that the coding is T.88's, which H.1 says: its arithmetic dictionaries
and its arithmetic text region without refinement, encoded again from what they
decode to, are its bytes.

| Segment | What it decodes to | The parameters it is encoded again under |
| --- | --- | --- |
| 9, symbol dictionary | "c" and "a", 6 by 6 each | SDTEMPLATE 2, A1 at (2, −1) |
| 16, symbol dictionary | "a" | SDTEMPLATE 2, A1 at (2, −1) |
| 10, text region | "c" at (0, 5), "a" at (8, 5), "p" at (16, 7), "a" at (23, 5) and "c" at (31, 5), by their lower left corners, of the three symbols "p", "c", "a" of segments 0 and 9 | 37 by 8 at (4, 1), OR; SBSTRIPS 4, SBDSOFFSET 3, the coordinate starting one strip above the region |

H.1's other segments of the lineage are Huffman-coded (0, 2 and 3) or refine
(17 and 18), which this encoder does not. The bytes pin Annex A's integers at
the values they take and its OOB, A.3's tree, the order of the fields and which
contexts are shared. Table A.1's longer ranges, a second height class and a
second strip are held by the decoder alone.

**In the writer (ED-27.6).** `BilevelCodec::Jbig2Symbols`, `--bilevel
jbig2-symbols` on the command line, recodes a bilevel image through
`jbig2_page`. The globals become a stream of their own that the image's
`/DecodeParms` names under `/JBIG2Globals`, and count with the image, their
object included, where the pass asks whether the new coding is smaller. An image
that came out as one region has none and is reported as
`ImageCoding::Jbig2Generic`. One dictionary serves one image: a dictionary
shared by a document's pages is made of the same parts, and is OC-12's to
design.

## Milestones

1. **Corpus census of the JBIG2 files.** `crates/tinker-pdf/tests/jbig2_census.rs`
   prints per-file SDHUFF/SBHUFF/SDREFAGG/SBREFINE/retention tallies.
2. **Segment references and Annex A integer decoders.** `Segment` carries its
   number and referred-to list; `every_integer_range_and_oob_round_trips`
   covers all six A.2 fields at both ends and OOB;
   `the_symbol_index_procedure_round_trips_at_every_code_length` covers A.3
   including `SBSYMCODELEN` zero; the committed fuzz seeds are replayed on
   stable by `tests/jbig2_seeds.rs`.
3. **Symbol dictionary, arithmetic.** Symbols round-trip pixel-for-pixel
   against an `MqEncoder`-built dictionary over three height classes and all
   four templates; 6.5.10's export runs select across imported and new
   symbols.
4. **Text region, arithmetic.**
   `a_text_region_places_its_symbols_where_6_4_5_computes` places symbols
   across two strips at the coordinates 6.4.5 computes;
   `a_text_region_whose_dictionary_refused_is_refused_by_name` holds a region
   whose referred-to dictionary is absent or refused to refusing **whole**;
   all four reference corners, SBDSOFFSET, multi-strip regions and TRANSPOSED.
5. **Clause 6.3 refinement, 6.5.8.2 aggregate, SBREFINE, segment types
   40/42/43.** Annex H page 3 decodes into its refined text with no warning;
   every corpus refinement variant reproduces the unrefined picture with 0
   pixels different; `a_relabelled_refinement_template_decodes_identically`
   pins the argument the templates rest on.
6. **Annex B Huffman: standard tables, type-53 custom tables, 6.5.9's
   collective bitmaps via `T6Rows`, 7.4.3.1.7's symbol-ID codes.**
   `annex_h_codes_the_same_symbols_two_ways`,
   `the_codes_b3_assigns_are_the_ones_the_standard_prints`, and
   `jbig2_lineages.rs`'s Annex B and custom-table families.
7. **Bounds and fuzz hardening.** The four caps are rows in `bounds_ledger.rs`
   and none refuses a real scan.
8. **Corpus closure and docs.** Every JBIG2-bearing corpus file renders without
   a placeholder warning; a JBIG2 fingerprint in `determinism.rs`; the
   symbol/text refusal rows leave [../features/filters.md](../features/filters.md).

The encoder lands a step at a time:

| Step | What lands | Exit test |
| --- | --- | --- |
| ED-27.2 | Components and the symbols they make | `encode_symbols.rs`: `the_components_are_the_ones_a_flood_fill_finds`, `components_with_the_same_pixels_are_one_symbol`, `the_symbols_where_they_were_found_are_the_bitmap` |
| ED-27.3 | `jbig2_symbol_dictionary_segment` | `crates/tinker-pdf-filters/tests/jbig2_annex_h.rs`: `h1s_symbol_dictionary_re_encodes_byte_for_byte`; `encode_symbols.rs`: `a_generated_dictionary_decodes_to_its_symbols` |
| ED-27.4 | `jbig2_text_region_segment` | `jbig2_annex_h.rs`: `h1s_text_region_re_encodes_byte_for_byte`; `encode_symbols.rs`: `a_generated_text_region_decodes_to_its_placements` |
| ED-27.5 | `jbig2_page` | `encode_symbols.rs`: `a_scan_of_repeated_glyphs_decodes_to_itself`, `a_page_symbols_do_not_shorten_is_one_region`, `a_hatched_page_is_inside_the_decoders_budget` |
| ED-27.6 | `BilevelCodec::Jbig2Symbols` | `crates/tinker-pdf/tests/image_recode.rs`: `bilevel_images_symbol_code` |
| ED-27.7 | The fuzz target `jbig2_encode`, which holds a decode of every output to its input; a speed operation in the encode group; a fingerprint | `crates/tinker-pdf-filters/tests/jbig2_encode_seeds.rs`: `the_jbig2_encode_seeds_come_to_what_they_were_written_for`; `crates/tinker-pdf/tests/determinism.rs`: `jbig2_encoding_is_stable_across_targets` |

The rest of T.88 lands a step at a time, each held by unit tests in `jbig2.rs`:

| Step | What lands | Exit test |
| --- | --- | --- |
| FI-16.2 | Random access: `read_header` and `SegmentHeader::take`, headers to the end-of-file segment's, then the data | `a_random_access_file_decodes_as_its_sequential_twin`, `a_random_access_file_finds_an_unknown_length_in_its_turn`, `a_random_access_file_cut_short_is_its_twin_cut_short`, `a_random_access_file_with_no_end_is_refused_by_name` |
| FI-16.3 | Palettes, coloured regions, `jbig2_decode_coloured` | `a_colour_palette_reads_as_7_4_16_lays_it_out`, `the_default_colours_are_table_amd3_3s`, `t_45_s_published_codestream_reads_to_its_colours`, `a_coloured_generic_region_is_its_shape_in_one_colour`, `a_coloured_text_region_gives_each_instance_its_own`, `a_coloured_region_is_drawn_as_its_shape_and_named` unchanged |
| FI-16.4 | The extended template | `annex_h_s_region_decodes_at_the_extended_template_s_nominal_pixels`, `the_extended_template_round_trips_wherever_its_pixels_are`, and `an_extended_template_is_refused_and_the_next_region_draws` drawing both regions |

## Dependencies

- `crates/tinker-pdf-filters/src/mq.rs` — `MqDecoder`, `MqContexts`, and
  `MqEncoder`; shared with JPX, and pinned by the Annex H.2 test.
- `crates/tinker-pdf-filters/src/jbig2.rs` — `Segment`, `Reader`, `Bitmap`,
  `RegionInfo`, `packed_size`, `Page`, and the `Warning`/`Capability` enums in
  `lib.rs`; `ANNEX_H` in `tests/jbig2_support/annex_h.rs`.
- `crate::T6Rows` (the T.6 decoder `decode_mmr` reuses) for Huffman-variant
  collective bitmaps.
- Corpus infrastructure: `cargo xtask corpus-fetch` / `corpus-run` and
  `corpus/ratchet.json`. Ruling 13 means the corpus run measures refusals and
  the absence of placeholder warnings rather than comparing pixels with
  anything; T.88 Annex H.1 and the corpus's own ground truth carry the
  pixel-exact weight instead.
- `crates/tinker-pdf/tests/bounds_ledger.rs` (ledger rows) and
  `crates/tinker-pdf/tests/determinism.rs` (fingerprint).
- `fuzz/fuzz_targets/jbig2.rs` and its committed seed corpus.

## Risks

| Risk | Mitigation |
|---|---|
| Context-lifetime bugs (dictionary contexts shared across symbols, IAID width derived from symbol count) decode plausibly wrong pages rather than crashing | Annex H.1 pixel-exact assertions in both coding variants — the standard's own bitmap — and the corpus's own ground truth: `jbig2_refinement.rs` and `jbig2_lineages.rs` hold each coding variant to the plain generic-region decode of the same picture. Beyond those, the corpus can say a file decoded, not that it decoded correctly |
| Symbol dictionaries invite allocation blowup: 32-bit symbol counts, per-symbol bitmaps, per-strip instance counts | Every count capped by a named budget checked before allocation (`packed_size` pattern); budgets are ledger rows set against a 200-page scan, so no cap refuses the thing the format is for |
| Dangling references: text region whose dictionary is in a missing globals stream, or refused over budget | Region refused whole and not counted; a page with zero regions refuses by name; the fuzz target swaps globals and own streams every run |
| Signed placement arithmetic (S/T deltas, REFCORNER, TRANSPOSED) indexing off-page | `i64` accumulation, clipping only through `Bitmap::composite`'s bounds-checked path; fuzz asserts exact output size on every success |
| A coding-variant refusal that reads like a lineage nobody started | `Jbig2VariantSkipped` is a distinct warning from `Jbig2SegmentSkipped`, and the refusals beneath both are asserted by name, so the residual is named rather than folded in |
