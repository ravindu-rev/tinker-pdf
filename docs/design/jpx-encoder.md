# A JPEG 2000 encoder

`jpx_encode` is the writer half of ITU-T T.800, beside the decoder in
`crates/tinker-pdf-filters/src/jpx/`: a raster in, a codestream or a JP2 file
out, reversible or irreversible, with tiles, precincts, quality layers and
the five progression orders (ROADMAP row ED-26). This design settles what it
writes and why, the arithmetic it writes it in, the bound an irreversible
encode is held to, and the order the work lands in. Clauses, equations and
tables are T.800's (11/2015) unless named otherwise.

## Scope

- **The surface**: `jpx_encode`, a borrowed raster with a stride and plain
  numbers in, bytes or a refusal enum out (ruling 8).
- **What J.10 publishes**: the standard's own hundred-byte codestream, read
  for every choice its encoder made, because the encoder reproduces it.
- **Tier-1's encoder**, with T.800's termination on the MQ coder.
- **The packet writer** of B.9 and B.10, its state kept across layers.
- **The analysis**: the 5/3 in integers and the 9/7 in the decoder's own
  fixed-point format, with the DC level shift (G.1) and the component
  transforms (G.2, G.3) in front.
- **The scalar quantiser** (E.2) with steps the caller names.
- **Tiles, image and tile offsets, subsampled components, precincts, quality
  layers and progression orders.**
- **The JP2 file** of Annex I around the codestream.
- **The per-sample bound** an irreversible encode decodes within, derived.

## Non-goals

- **Regions of interest and progression order changes** (RGN, A.6.3; POC,
  A.6.6). Each is a policy about which part of a picture matters first. The
  row lists neither, and a caller has nothing yet to say it with.
- **SOP, EPH, PPM and PPT** (A.7.4 to A.8.2). They repeat or move what the
  codestream already holds, for transports that lose bytes or index packets;
  a stream inside a PDF or a file does neither.
- **Table A.19's code-block styles.** Each trades compression for resilience
  or for coding speed. The codestream is written with none, as J.10's is.
- **Dividing a tile into tile-parts** (B.11), and an index of them (TLM, PLM,
  PLT). One tile-part a tile says the same thing in fewer bytes.
- **COC and QCC.** Every component is coded in one style with one set of
  steps, since nothing in the source tells one component from another.
- **sYCC, ICC profiles, palettes and channel definitions in JP2.** The file
  names the two enumerated colours a source can declare, sRGB and greyscale,
  and refuses the rest by name.
- **A cap on the whole codestream.** The last layer holds every coding pass
  left, so a reversible encode is always exact and the irreversible bound
  depends on the steps alone. A caller who wants a smaller file names larger
  steps; one who wants to send less stops at a layer.
- **A quality number**, for `jpeg_encode`'s reason: no published document
  says what one means. The caller names the steps.
- **Part 2** (FI-13).
- **Any caller outside the tests and the benches.** Choosing JPEG 2000 for a
  picture is a policy its caller names (ruling 23, H-20), and a facade door
  comes with the row that needs one (FO-06, OC-12; ruling 11).
- **Encoding on threads.** Code-blocks are independent here as they are in
  the decoder, so the seam exists; no row asks for it yet.

## Design

### The surface

```rust
pub fn jpx_encode(source: &JpxSource<'_>, options: &JpxOptions)
    -> Result<Vec<u8>, JpxEncodeError>;

pub struct JpxSource<'a> {
    pub width: u32,         // the image area on the reference grid (B.2)
    pub height: u32,
    pub components: u16,    // interleaved, 1 to 64
    pub precision: u8,      // bits a sample, 1 to 16
    pub signed: bool,       // two's complement
    pub colour: JpxColour,  // what the components mean; JP2 states it
    pub stride: usize,
    pub data: &'a [u8],
}

pub struct JpxOptions {
    pub coding: JpxCoding,              // Reversible, or Irreversible(JpxSteps)
    pub component_transform: bool,      // Annex G's, over components 0 to 2
    pub levels: u8,                     // NL, 0 to 32
    pub code_block: (u8, u8),           // xcb and ycb, Table A.18's exponents
    pub precincts: Vec<(u8, u8)>,       // PPx and PPy a resolution; empty is 2^15
    pub progression: JpxProgression,    // Table A.16's five
    pub layers: Vec<u64>,               // the byte budget of each layer but the last
    pub grid: JpxGrid,                  // image offset, tile size, tile offset
    pub subsampling: Vec<(u8, u8)>,     // XRsiz and YRsiz a component; empty is 1
    pub container: JpxContainer,        // Codestream, or Jp2
}
```

A sample is one byte up to eight bits of precision and two, big-endian, above
it, holding the value itself and not a scaled one: the layout
`JpxImage::samples` has at 8 and 16 bits. Sixteen bits is the decoder's own
ceiling (`MAX_JPX_PRECISION`), and for its reason, the Q12 plane. Every
number that describes no encodable image is a `JpxEncodeError` variant of its
own, a sample outside the precision among them: a caller who mis-describes a
raster is told so rather than handed a picture of the wrong thing. Nothing
warns, because nothing is tolerated (ruling 2 binds readers).

A picture is not refused for this crate's own decoder's sample budget, as
`png_encode` does not charge `MAX_PNG_SAMPLES`: the budget is a reader's
against a hostile header, and a 600-dpi page passes it. A *partition* past
`MAX_JPX_CODE_BLOCKS` — precincts, code-blocks and packets together — is
refused, since it is the caller's parameter and not the picture.

### What J.10 chooses

J.10 prints a codestream, and J.10.3 to J.10.5 its packet headers,
coefficients and samples. The encoder makes the same choices, so nine samples
under J.10.1's parameters give its hundred bytes:

| Choice | J.10's | Read from |
| --- | --- | --- |
| Marker order | SOC, SIZ, **QCD, COD**, SOT, SOD, EOC, and no COM | J.10.1, J.10.2 |
| `Rsiz` | 0, no profile claimed | octal 00006 |
| `TNsot` | 1: the count of tile-parts, never 0 for "not said" | octal 00117 |
| Guard bits | 2 | `Sqcd` 0x40, octal 00061 |
| Reversible exponents | 8, 9, 9, 10: (E-10), the precision and Table E.1's gain | octal 00062 |
| Passes | 16 for six bit-planes and 7 for three: a cleanup pass on the first plane, three on each below it to plane 0, passes that code nothing included | Tables J.20 and J.21 |
| Zero bit-planes | 3 and 7: `Mb` less the planes of the largest magnitude | Tables J.20 and J.21 |
| Lengths | `Lblock` left at 3, six bytes in 7 bits and three in 5: the fewest `Lblock` increments that hold the length | Tables J.20 and J.21 |
| Header padding | zero bits to the byte | Tables J.20 and J.21 |
| MQ termination | D.4.2's procedure, not C.2.9's FLUSH | J.10.4's bytes |

The last row is the one the prose does not give. Coding Table J.22's
decisions and flushing by C.2.9 ends `… C8 75 7F`, and Table J.23's ends
`0F B1 7F`, since SETBITS fills the register with ones; the published bytes
end `5D` and `76`. D.4.2's numbered procedure — push out the
`k = (11 − CT) + 1` bits that the interval's position needs, a byte at a
time, then the byte buffer unless it holds 0xFF — gives the published bytes
of both. D.4.2 requires it only under predictable termination, which J.10
does not signal, and allows it always.

### Tier-1 and its termination

`tier1::encoder` codes a code-block's every pass from `Block`, the
flag-a-coefficient state D.3 is transcribed into, and forms each context
through the functions Tables D.1 to D.4 are asserted against entry by entry.
The decoder has a packed state of its own, so a round trip pits two states
against each other. What the round trip cannot see is a relabelling of the
contexts, which both halves would share; J.10's bytes and the tables' entries
are what hold that.

`MqEncoder` has two endings: `terminate`, D.4.2's procedure, and `flush`,
whose `FF AC` JBIG2 needs. The terminated bytes never end in 0xFF (B.10.7),
which the decoder supplies by itself (D.4.1).

### The packet writer

A precinct's packets are written by one `PacketWriter` that holds, for each
band with coefficients, the inclusion and zero bit-plane tag trees and each
code-block's `Lblock` and whether an earlier layer included it, because
B.10's state runs across layers. For layer `l` it is handed what each block
adds, passes and bytes, and writes:

- the zero-length bit (B.10.3), 0 when no block adds anything, and then
  nothing: the trees do not move, as the reader's do not;
- for a block not yet included, the inclusion tree against the threshold
  `l + 1` (B.10.4), its leaf the layer the block first appears in; for one
  already included, a bit;
- on first inclusion, the zero bit-plane tree raised a threshold at a time
  until the leaf resolves (B.10.5);
- Table B.4's code for the passes, the fewest `Lblock` increments that hold
  the length, and the length (B.10.7.1);
- B.10.1's stuffing throughout, and a zero byte after a header that would end
  in 0xFF.

The packet's body follows, the blocks in the header's order.

### The analysis

The analysis is one ladder over two arithmetics, as the synthesis is: each
level is VER_SD, HOR_SD and 2D_DEINTERLEAVE (F.4.2 to F.4.5), the columns
first, which the 5/3's floors make a matter of correctness. It lifts through
the synthesis's own walk over one parity of a line, with F.4.7's extension
taken at the ends by index.

**The 5/3** (F.4.8.1) is exact in `i32`. The one-dimensional low-pass norm —
the sum of the filter's magnitudes, iterated over any number of levels —
stays below 1.716 and the high-pass one below 2.868, so a coefficient is
under `8.23 × 2^(R + ζ − 1)`, below 2^20 for 16 bits through the RCT.

**The 9/7** (F.4.8.2) runs in the decoder's format: `i32` planes at Q12,
Table F.4's constants at Q24, every product in `i64` at Q36 rounded by
`mul_q24`. Its four lifting steps each take away the product the matching
synthesis step adds, so on equal operands each is undone to the bit. Its
scaling is the synthesis's undone: a low sample by `(2/K) / 2` and a high one
by `K / 2`, from the synthesis's two constants, one bit more of shift.

**The plane carries no sub-band gain.** (F-11) scales the high band by `K`,
and Table E.1's gain of 2 a high-pass direction then sits in `Δb` through
`Rb` (E-4). The decoder puts that factor in its scaling, `2/K` where (F-7)
has `1/K`, and leaves it out of the step, and the encoder's plane is the
decoder's: a coefficient is (F-11)'s over the gain, and so is its step, so
the quantised index is (E-9)'s exactly. A line of one sample follows from
that. F.4.6 doubles it at an odd index and F.3.6 halves it back; the doubling
*is* the gain, so in this plane a lone sample is its own coefficient at
either parity, in both directions.

**Overflow.** The one-dimensional norms are at most 1.3804 for the low band
and 1.3127 for the high one without its gain, both at any level, so no plane
entry passes `1.3804² × 2^(R − 1)` sample units: `1.906 × 2^27` in Q12 at 16
bits, under `PLANE_BOUND`. Inside a pass the four steps grow a magnitude by
at most 4.173, 1.443, 6.719 and 7.402 in turn, so no intermediate passes
`14.11 × 2^27`, below 2^30.82, and the lifting needs no wider line than the
plane's. The largest product is under 2^56, inside `MAX_PRODUCT`. The ICT's
three outputs are each bounded by its inputs' own bound.

**The residual.** With `u = 2^-12`, a rounding is at most `u / 2` and a
constant `c` is off by `|round(c · 2^24) / 2^24 − c|`, so a lifting step that
adds `c(a + b)` to a line bounded by `A` adds an error of at most
`2A` times that, plus `u / 2`, plus `2c` times the error already in `a` and
`b`. Running the four steps and the scaling gives what one pass adds to a low
and to a high sample. What a pass adds at level `k` reaches a band at level
`l` through the filters between them, whose norms are the ones above, and the
sum over the passes is the analysis's residual. The test computes it from the
constants and the norms.

### Quantisation

`JpxSteps` is written as the caller gives it: `Derived` is one exponent and
mantissa, the lowest band's, with (E-5) for the rest, and `Expounded` one of
each a band in F.3.1's order, Table A.28's two styles. The index is

`q = sign(a) · floor(|A| / ((2048 + μb) · 2^(R − εb + 1)))`

for a plane entry `A`, which is (E-9) with both sides at Q12 and without the
gain, a `u64` division with no rounding of its own. A step is refused when
its exponent or mantissa does not fit Table A.30's fields, or when (E-5)
takes a derived exponent below zero.

**Guard bits.** `Mb = G + εb − 1` (E-2) must hold the largest index. For the
9/7 one guard bit is always enough: an index is below
`1.906 × 2^(R − 1) / 2^(R − εb)`, under `2^εb`. For the 5/3 two are enough at
the norms, `1.716² < 4`, but its floors add what a norm does not count, and a
one-bit image reaches past them: nine by nine samples can give a coefficient
of 5 in the lowest band, where two guard bits hold 3. So `G` is J.10's two,
or as many more as the largest coefficient of any band needs, which is why
the main header is written after the tiles are coded.

One QCD serves every component, so under the RCT its exponents carry (E-10)'s
`ζ = 1` for all of them: the two chrominances need it, and the first
component codes one more zero plane.

### Component transforms

The RCT is (G-3) to (G-5) in `i32`, before the 5/3. The ICT runs in the
9/7's format before it. T.800's normative half is the inverse, (G-12) to
(G-14), and the forward equations are informative, printed to five places, so
the encoder inverts the inverse:

`Y0 = I1 + 0.299(I0 − I1) + 0.114(I2 − I1)`, `Y1 = (I2 − Y0) / 1.772`,
`Y2 = (I0 − Y0) / 1.402`,

which are (G-9) to (G-11) without their last-place rounding, and give a grey
pixel two chrominances of exactly zero. Either transform needs three
components, the first three at one separation, and is refused by name without
them.

### Tiles and components

The raster stands on the reference grid at `(XOsiz, YOsiz)`, so its size is
the image area's. The tile grid is the caller's under A.5.1's constraints,
(B-3) and (B-4), at most 65 535 tiles, one covering the image unless a size is
named. Each tile is analysed on its own from (B-12)'s rectangle of each
component and written as its own tile-part, in index order.

A subsampled component takes the raster's sample at its own grid points,
`(x · XRsiz, y · YRsiz)`, which is where B.2 says a component's samples are.
Nothing is averaged. A caller holding already-subsampled planes replicates
them into the raster and gets them back exactly; one who wants a filter runs
it first, as `jpeg_encode`'s caller names 4:2:0.

### Precincts

`Scod`'s bit 0 and a byte a resolution when the caller names precincts, and
the decoder's own geometry (`tier2::build_tile`, B.5 to B.7) lays out every
resolution, band, precinct and code-block, the default included. A shared
geometry is one that cannot disagree with itself, so a round trip proves
nothing about it; partitions worked by hand from (B-14) to (B-18) hold it.

### Quality layers

The last layer holds every pass left, so the whole codestream decodes as one
of a single layer does. Each layer before it has a budget: the
most bytes the codestream may have when it is cut after that layer, its main
header, every tile-part header, EOC and the packets of the layers up to it.
That is the file a reader who stops there needs, so it is the figure a caller
can use.

**The points.** Each coding pass ends at a point: a length and a distortion.

- The *length* after pass `n` is the fewest bytes of the block's finished
  codeword from which passes up to `n` decode (D.4.3). The coder's registers
  at the end of the pass give the interval, `C` to `C + A`; the reader fills
  with ones past the bytes it has; so a prefix is enough when it, filled, is
  inside. Both ends are conditions: the byte after a 0xFF can carry into its
  stuffed bit, which no fill of ones does. The comparison is exact in
  integers and is settled within four bytes of where the coder stood. What
  is all ones at a prefix's end, a 0xFF or a 0xFF and a stuffed 0x7F, is what
  the reader fills with, and is left out.
- The *distortion* a pass takes away is counted from the coefficients it
  codes, in quarters of a squared step: the squared distance from the
  coefficient to where the decoder would put it before the pass, less the
  same after it. The decoder puts a coefficient known down to plane `p` at
  the middle of its interval, and at its own value at plane 0 of the
  reversible path (J.13.4); an irreversible coefficient is taken to lie at
  its own interval's middle.

**The hull** (J.13.3). A block's candidates are the points of the upper
convex hull of distortion taken against length, from nothing, compared by
cross-multiplying in 128 bits, so each candidate's slope is less than the one
before it. A pass that takes nothing away, such as a cleanup pass with
nothing left to clean up, is no candidate and waits for the last layer.

**The slope.** Across bands a step's error is worth its band's synthesis
energy, so a candidate's slope is

`log2(ΔD / ΔL) + 2 log2 Δb + log2 ωb + log2 ωc + log2(XRsiz · YRsiz)`

in 65 536ths of an octave: `ωb` the squared norm of the band's synthesis
filters (J.13.4.1), `ωc` that of the component's column of the inverse
component transform, the last term the grid points a sample is replicated
over. Logarithms keep the products of 32 levels inside an `i64`, and
`log2` of an integer is taken by repeated squaring, so the slope is one
integer on every target (ruling 4).

**The allocation.** One integer slope a layer over every block of every tile:
a layer takes each block's candidates at or above it. The slope is found by
bisection as the lowest whose packets, headers written and counted, keep the
cut codestream within the layer's budget. An empty packet is a byte, so a
layer leaves the bytes the layers after it cannot do without; a budget too
small for that even with every packet empty is refused, naming the layer and
what it needs.

### Progression orders

The order is five loops in the standard and a sort here. LRCP and RLCP
(B.12.1.1, B.12.1.2) sort on indices. RPCL, PCRL and CPRL sort on where a
precinct stands on the reference grid: its own corner times `2^(NL − r)` and
the component's separation, or the tile's first row or column where the tile
cuts the precinct short, which is the point B.12.1.3's condition visits it
at. The decoder walks the grid instead, so the two are compared rather than
shared. RPCL and PCRL are refused for a separation that is no power of two,
as B.12.1.3 and B.12.1.4 require.

### JP2

`JpxContainer::Jp2` writes I.2.2's boxes in order: the signature box, `ftyp`
with brand and compatibility `jp2 ` and version 0, `jp2h` holding `ihdr` and
one `colr` by the enumerated method, then the codestream in `jp2c`, its
length extended to 64 bits where 32 do not hold it. `ihdr` restates SIZ: the
image area, `Csiz` and `Ssiz`. The colour is the source's, 16 for sRGB on
three components and 17 for greyscale on one. Table I.10 allows both for
unsigned samples only. A source that declares another colour, another
component count or signed samples has nothing this file can name, and is
refused.

### The irreversible bound

A decoded sample differs from its source by at most the sum of:

- **The steps.** A coefficient's error is at most `Δb`: within a step of zero
  it is dropped, and otherwise it is within half a step of the middle the
  decoder takes. It reaches a sample through the band's synthesis filters. In
  each direction the most a unit error everywhere can add to one sample is
  the largest sum of the filter's magnitudes over one residue of its
  spacing, taken from Table J.2 iterated over the levels, and a band's weight
  is the product of its two directions'. Symmetric extension copies
  coefficients with their errors, so an edge is bounded by the interior.
- **The analysis's residual**, through the same weights, and the
  dequantiser's rounding to Q12 beside it.
- **The synthesis's own rounding**, found as the analysis's is, each pass's
  through the filters above it.
- **The component transform**: each forward output's rounding, then the three
  bounds above combined by the magnitudes of the inverse's rows, and the
  inverse's rounding.
- **A half**, for the last rounding to an integer.

The clamp to the component's range only brings a sample nearer. Both values
are integers, so the difference is at most the floor of the sum. The test
reads the exponents and mantissas out of the QCD it was given and computes
the rest from Tables F.4 and J.2 and (G-12) to (G-14). At eight bits, five
levels and no component transform, everything but the steps comes to less
than one, so the finest steps decode exactly, which the test holds too.

The bound asks about the decoder as well as the encoder, and T.800 settles
two points where a decode of these codestreams first reaches it: F.3.6's
halving of a lone odd sample, which is the gain this plane does not carry,
and (E-8) for a reversible block whose last layers are absent, whose
magnitudes stand at the plane its passes reached and not at plane 0.

### What holds it, and what does not

- **J.10** holds the whole chain for one configuration, to the byte.
- **J.4** prints a 13 by 17 image and its two-level decomposition by both
  filters, Tables J.3 to J.17. It holds the analysis to numbers no code here
  made: the 5/3's exactly, the 9/7's to the nearest integer they are printed
  to.
- **B.10.2's NOTE, B.10.7.1's NOTE 1 and Table B.5** print a tag tree's code,
  four layers' lengths, and a precinct's two packet headers. Table B.5 spends
  one `Lblock` increment it says it need not; the encoder does not, and the
  test names that entry.
- **The in-tree decoder**, held by the committed reference decodes
  (`tests/jpx_reference.rs`) and the annexes, holds every other
  configuration. Where the two share code — context formation, geometry, the
  lifting walk — agreement is not evidence, and the item above that covers
  the shared part is named beside it.
- **The fingerprint** (ED-26.15) holds the bytes on every target. The crate is
  not on `cargo xtask libm`'s list, so that is its cross-target check.

No other encoder or decoder is asked (ruling 13).

## Milestones

| Step | What lands | Exit test |
| --- | --- | --- |
| ED-26.2 | `tier1::encoder` shipped; `MqEncoder::terminate` | `jpx/tests/encode_tier1.rs` `j10_4s_coefficients_encode_to_j10s_code_block_bytes`; `mq.rs`'s Annex H.2 tests and the tier-1 round trips unchanged |
| ED-26.4 | The forward wavelet and the DC level shift | `jpx/tests/analysis.rs` `j10_5s_samples_analyse_to_j10_4s_coefficients`, `j_4s_tables_are_the_analysis_of_table_j_3`, `the_5_3_analysis_is_inverted_exactly_by_the_ladder`, `the_fixed_point_9_7_analysis_tracks_an_f64_reference` |
| ED-26.3 | The packet writer; the test-only tag-tree writer gone | `jpx/tests/encode_tier2.rs` `j10s_packet_headers_are_tables_j20_and_j21s_bytes`, `b10_7_1s_four_layers_are_the_printed_bits`, `b10_2s_worked_tag_tree_is_the_printed_bit_string`, `table_b_5s_two_layers_are_the_printed_bits` |
| ED-26.5 | `jpx_encode`, reversible, one tile, one layer, LRCP | `tests/jpx_annex_j.rs` `j10_5s_samples_encode_to_j10s_published_codestream`; `tests/jpx_encode.rs` `reversible_encodes_decode_exactly`, `every_refusal_fires_by_its_own_name` |
| ED-26.6 | The quantiser and QCD's two styles | `tests/jpx_encode.rs` `irreversible_encodes_decode_within_the_bound_the_test_computes`, `the_qcd_carries_the_steps_asked_for` |
| ED-26.7 | The RCT and the ICT | `jpx/tests/colour.rs` `the_shipped_rct_is_the_forward_equation_the_test_writes`; `tests/jpx_encode.rs` `rgb_through_the_rct_decodes_exactly`, `rgb_through_the_ict_decodes_within_the_bound` |
| ED-26.8 | Tiles, offsets, subsampled components | `tests/jpx_encode.rs` `tiled_encodes_decode_exactly_and_within_the_bound`, `a_grid_past_a_5_1s_65535_tiles_is_refused_by_name` |
| ED-26.9 | Precincts | `jpx/tests/encode_tier2.rs` `the_written_precincts_are_b_6_and_b_7s_equations`; `tests/jpx_encode.rs` `precinct_partitions_decode_exactly` |
| ED-26.10 | Quality layers | `tests/jpx_encode.rs` `layered_encodes_meet_their_budgets_and_decode_alike`; `jpx/tests/encode_tier1.rs` `the_chosen_truncation_points_are_on_the_hull` |
| ED-26.11 | The five progression orders | `jpx/tests/encode_tier2.rs` `the_written_packet_sequence_is_the_one_packet_order_reads`; `tests/jpx_encode.rs` `every_progression_order_decodes_alike` |
| ED-26.12 | The JP2 file | `tests/jpx_encode.rs` `a_jp2_file_carries_its_boxes_where_annex_i_puts_them` |
| ED-26.13 | The sweep: both transforms, one to four components at several precisions, tiled and not, precincts and not, code-block sizes, levels, layers, the five orders, bare and JP2 | `tests/jpx_encode.rs` `every_configuration_decodes_through_the_in_tree_decoder_within_its_bound` |
| ED-26.14a | A 5/3 and a 9/7 encode in the encode bench group, unmeasured | `xtask/src/bench.rs` `the_committed_baseline_agrees_with_the_tree` |
| ED-26.14b | Their figures, in the timing phase | the figures committed and `cargo xtask baseline` holding them |
| ED-26.15 | The encoder's fingerprint | `crates/tinker-pdf/tests/determinism.rs` `jpx_encoding_is_stable_across_targets`, on every target of the roster |

## Risks

| Risk | Mitigation |
| --- | --- |
| The encoder and the decoder share a mistake and agree | The standard's own numbers hold each shared part: J.10's bytes and Tables D.1 to D.7 the contexts, J.4's tables the lifting, B.10's printed bits the headers, hand-worked partitions the geometry; the packet order is written twice and compared |
| A wrong encode decodes to a plausible photograph | A reversible decode is compared exactly, an irreversible one with a bound that has no room for a wrong gain: an error in a band's scale grows with the coefficient, not with the step, and the finest steps leave less than a level |
| A bound so loose that nothing fails it | It is computed from the codestream's own steps, never chosen, and at the finest steps it is exactness at eight bits |
| An index past `Mb`, which wraps a magnitude in silence | `G` is taken from the coefficients, J.10's two at the least; a one-bit image that needs three is a test |
| A layer cut that the reader cannot finish | A pass's length is the exact comparison with the interval's top; the test decodes every pass of a block from its own length |
| Layer sizes that differ between targets | Lengths, distortions, hulls and slopes are integers; the fingerprint is of a layered encode |
| A budget met on paper and missed in the file | The bisection counts written packets, headers included, and the test measures each layer by finding, through the decoder, the only length at which the cut codestream reads |
| The transcribed tier-1 state is slow | It is what makes the round trip evidence for the decoder's packed state; the speed rows (ED-26.14) put a figure on it before any row asks for a faster one |
