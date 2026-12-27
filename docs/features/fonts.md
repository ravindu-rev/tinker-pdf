# Fonts

Every font format a PDF can carry is parsed in `crates/tinker-pdf-font` —
bytes in, metrics and outlines out, no PDF types on its API (ruling 8,
[rulings](../rulings.md)) — and the facade binds those programs to font
dictionaries, encodings and CMaps. The engine reads no font directories, by
policy: that is an operating-system dependency `wasm32-unknown-unknown` does
not have. It bundles no font programs **by default** either — a face is a
licensing decision, and the host that has one supplies it — but the
`bundled-fonts` feature carries twelve Liberation faces for the host that has
none, `cjk-fonts`, which it turns on, four CJK fallback faces for the
registry's CJK collections, and the seven fallback groups' features, which
`fallback-fonts` turns on together, the fallback faces of every script,
emoji, mathematics, music and symbols. A document that embeds its fonts needs
nothing else; one that does not
draws no text without a host-supplied [`FontProvider`](#api), and the gap is
reported, never silent.

## What it does

**TrueType** (9.6.6, 9.9). `Sfnt` parses the table directory and `glyf.rs`
reads outlines from `glyf`/`loca`, including the implied on-curve midpoints
between consecutive off-curve points. Composite glyphs are followed, bounded
two ways: a nesting depth of 8 and a total budget of 256 components, because a
depth cap alone leaves a 64-component self-referencing glyph asking for 64^8
outlines (ruling 1). `glyf::points` numbers a glyph's points as stored, in
integer font units, for the shaper's AAT `kerx` control points: a simple
glyph's contour points, on and off the curve, with no implied midpoint and no
phantom point, and a composite's its components' in record order, each moved
by its own 2×2 in F2Dot14, rounded half away from zero, and then by its offset
as the outline places it, a component placed by matching points at none.
Where the outline draws what it can of a glyph past those bounds or of 64
records, or one cut short, `points` answers `None`, as it does past 65 536
points: a list missing a component would number every point after it
wrongly. `glyf::points_at` numbers them at a location of a variable face's
design space: a simple glyph's points moved by `gvar`'s deltas there, an
untouched one's inferred, and a component placed by an offset at the offset
plus its delta, as `glyf::outline_at` moves them, each coordinate rounded
once, a half toward +∞, before a composite places it — the points the
static instance there stores, which a test holds glyph by glyph at the
committed variable face's instances. Character lookup goes through the
font's `cmap`,
including the 9.6.6.4 route for symbolic fonts whose (3,0) subtable maps codes
into the private-use block. A non-symbolic font asks first by the glyph name
the document gives the code, in `/Differences` or by a base encoding it names:
the character the Adobe Glyph List gives the name, through the `cmap`, and
where that reaches nothing the glyph the face's `post` table gives the name —
the `post` table first for a name with a suffix, a variant's, which only the
face's own name tells from its base. A code whose name reaches nothing is asked
by the character it reads as, and then as it stands. What a code reads as is
no statement of what it draws: a ligature's code named `fi` reads as two
letters and draws one glyph (`tests/composite_fonts.rs`'s
`a_truetype_code_draws_the_glyph_its_encoding_names`). A symbolic font asks its
`cmap` for the code first and for the character its `/ToUnicode` names after,
its names never: a symbolic font's table is keyed by its codes, and an
office suite's subset numbers its glyphs in the order the document used them,
so its space can be code 3 while U+0020, read as a code of the same table,
reaches a letter. The validators read a glyph's advance through the same
selection, so such a font's widths are judged against the glyphs it draws.
A face's TrueType instructions are interpreted by `hint`
([design](../design/hinting.md)): `hint::Face::new` reads a face's `maxp`
limits, `cvt `, `fpgm`, `prep`, `gasp` and `head` and runs its `fpgm` once,
`Face::at_size` scales its control values to a size and runs its `prep` once,
and `AtSize::glyph` runs a glyph's program — a composite's components' and
its own — over its points scaled to the size in 26.6, answering the fitted
outline, its phantom points and the dropout control its programs left, or why
it is unhinted, bounded so no program can loop or allocate past its budget
(ruling 1); `hinting_fingerprints.rs` holds every glyph of the twelve
Liberation faces to its committed digest on every target the determinism
roster runs on, and `determinism.rs`'s `hinted_text` page pins a render they
hint ([determinism](determinism.md)). A render fits TrueType glyphs by
them under `RenderOptions::hinting`, off by default
([rendering](rendering.md)); otherwise, and for every glyph the option does
not fit, outlines render unhinted with anti-aliasing.
`cargo run -p tinker-pdf --example small_text` writes the pictures small text
is judged by (H-65): Liberation Sans, Serif and Mono at each size from 8 to 16
pixels, with hinting off and on, antialiased and monochrome, one PNG each.
The autohinter's analysis is `autohint` ([design](../design/hinting.md),
"An autohinter"). `FaceAnalysis::measure` measures a face once from its own
outlines: for Latin, Greek and Cyrillic, the reference characters the face's
map reaches give the baseline, x-height, cap height, ascender and descender
zones, each its flat position the median of its flat characters' extremes and
its overshoot the median of its round characters' past it, and the standard
vertical and horizontal stems, the narrowest stem glyph analysis finds in the
first of each system's stem characters that has one; a glyph belongs to the
writing system of the lowest character that reaches it. A reference glyph is
read once and kept as what the analysis needs of it — its top, its bottom and
its narrowest stem of each direction — its polygons dropped, so a face is
measured holding one glyph's polygons at a time.
`FaceAnalysis::of_truetype` reads a TrueType face's `cmap` and `glyf`;
`FaceAnalysis::of_cff` a CFF face's glyph names read as characters
(`glyph_name_to_char`), none for a CID-keyed font, and its charstrings at one
over its Top DICT's font matrix's `a` units an em, each outline in those units
(`autohint::cff_outline`, a glyph scaled by its own Font DICT's matrix where
that states another scale); `FaceAnalysis::of_opentype` an `OTTO` face's CFF
so, its characters reached through its `cmap` as well as its names; and
`FaceAnalysis::of_type1` a Type 1 program's glyph names and charstrings at one
over its font matrix's `a`; and `FaceAnalysis::of_cff2` a `CFF2` face at its
default instance, its characters reached through its `cmap`, since a CFF2
table names no glyph, and its charstrings with every `blend` at its default
(`Cff2::outline`) at one over its Top DICT's font matrix's `a`. Which glyphs are the autohinter's is the design's
definition: `autohint::is_unhinted` answers for a TrueType glyph — its face
carries neither `fpgm` nor `prep`, an empty table carrying nothing, and the
glyph no program, a composite none of its own and none in a component it
assembles — and `Cff::declares_hints`, `Cff2::declares_hints` and
`Type1::declares_hints` say whether a glyph declares a stem or an edge hint,
in its charstring or a subroutine it calls, whatever its font matrix, at no
size and, for a CFF2 glyph, at its default instance, since a blend moves a
stem's edges and never whether it is declared; a `seac` glyph declares what
its two components declare.
`GlyphAnalysis` reads a glyph's contours as the polygons through their points,
splits them into horizontal and vertical segments by direction and length,
takes the ink's side from the winding, pairs opposite segments into stems and
links each horizontal edge to the zone of its glyph's writing system it lies
within or a hundredth of an em of, reading no outline of more than 65 536
segments and keeping at most 256 segments a glyph (ruling 1);
`FaceAnalysis::glyph` analyses a glyph with its own system's zones.
`FaceAnalysis::fit` fits a glyph at a size in 26.6 pixels an em. Where its
writing system has an x-height, the vertical scale puts the x-height on the
whole pixel nearest it and the system's zones are placed at that scale, the
baseline staying at 0 and an overshoot kept, a pixel or more beyond its flat
edge, where it is half a pixel or more; an edge in a zone goes to the zone's
flat edge, or to its overshoot where the edge is round and stands nearer the
overshoot, so a D's flat bottom, round only for its curved corners, stays on
the baseline. Horizontal stems take whole widths of at least one pixel,
snapped to the standard stem within half a pixel and placed by an edge in a
zone or else by their centre, held in order. Along the baseline, vertical
stems take whole widths of at least one pixel, snapped to the standard
vertical stem within half a pixel and placed by their centre, held in
order; no advance is read or moved and the origin stays at 0, so a side
bearing changes by under a pixel, and a glyph with no vertical stem keeps
its horizontal positions, scaled. On each axis every other point moves
linearly between the fitted edges either side of it, or as the outermost
moved, onto 1/64 pixel. A size that is not a finite number above zero, a
glyph with no segment, or a point that is not finite or lands past 26.6's
range answers `None`. A render fits a glyph of a face that carries no hints by
the autohinter under `Hinting::FontOrAuto` ([rendering](rendering.md)), the
face measured once a resource scope; `autohinting.rs` holds its stems to whole
pixel columns, its x-height to a pixel row, a face that carries hints to its
own hinter and the option off to the renders it pins.

A CFF or Type 1 glyph's declared hints are fitted by `stem_hints::fit`
([design](../design/hinting.md), *CFF and Type 1 hint application*), by the
design's rule table: the glyph's stems and edge hints (`Stem`, `StemKind`,
a Type 1 ghost stem among them), its hint-mask regions (`Region`, a mask of
the stems in force) and its font's alignment zones and standard widths
(`FontHints`) go in with `s`, pixels per character-space unit, beside every
point of its outline, each naming the region it was emitted in. The zones
are `BlueValues`' and `OtherBlues`', each replaced by its family's zone at
the same index where their flat positions are less than a pixel apart at the
size. A horizontal stem's top edge is captured by a top zone and its bottom
edge by a bottom zone, within the zone or `BlueFuzz` units outside it, the
first in reading order where two would, and is placed on the zone's flat
position below the `BlueScale` size — and, where `BlueScale` breaks its
restriction, below one over the tallest zone's height — and above it beyond
that position by its own pixels, at least one, where it stands `BlueShift`
units or half a pixel beyond it; a ghost stem is the edge a zone captures.
Each region is fitted apart with its own stems: a stem's width snaps to the
nearest of `StdHW`/`StdVW` and the first twelve `StemSnapH`/`StemSnapV`
values less than half a pixel from it, becomes a whole number of pixels and
at least one — two under `ForceBold` where that one is of a stem wider than
a pixel — and the stem stands on its captured edges, or else where its
centre stands nearest its own; an edge hint's one edge goes to its zone or
to the nearest whole pixel; a stem overlapping one kept before it is dropped
from the region; and fitted edges keep their design order. Counter groups
(`CounterGroup`, declared by an `hstem3` or `vstem3`, a `cntrmask` or the
Type 1 supplement's othersubrs, `CounterSource`) are fitted once a glyph, in
priority order, under `LanguageGroup` 1 every group and under 0, or any
other value, only a stem-three group — `hstem3`, `vstem3`, or a `cntrmask`
naming three stems of a direction: a group's first stem stands where its
edges put it and each next one follows at its counter, the white its span
leaves shared in proportion to the counters' design widths, the floor of
each share and the pixels over to the largest remainders; the span, from
`round(D · s)`, moves by the fewest pixels that make counters of one design
width one number of pixels, by one under `LanguageGroup` 0 and within
`ExpansionFactor` under 1; where the white is fewer pixels than the counters
the narrowest close; a stem a higher group placed keeps its place, and a
region holding all of a group's stems draws them where it placed them. Every
point then moves linearly between its region's fitted edges on each axis, or
as the outermost moved, and is rounded to 1/64 pixel as `hint::fixed`
rounds. At most 96 stems and 96 counter groups are read, and seven pairs of
`BlueValues` and `FamilyBlues` and five of the others; a stem or a zone
holding a value that is not finite, or out of order, is dropped; and a glyph
the fitter cannot fit — a size that is not a finite number above zero, no
stem left, a point that is not finite or names no region, a position past
26.6 — answers `None`. `Cff::hinted_outline` feeds it a CFF glyph and
`Type1::hinted_outline` a Type 1 glyph (below), and a render draws a CFF
glyph — bare, in an `OTTO` face or CID-keyed through its Font DICT — and a
Type 1 glyph from what they answer under `RenderOptions::hinting`
([rendering](rendering.md)); `cff_type1_hinting.rs` holds a hinted stem to
whole pixel columns and the option off to the renders it pins.

**CFF / Type 2** (9.6.6). `Cff` parses the INDEX and DICT structures and runs
Type 2 charstrings — implicit width on the first stack-clearing operator,
`endchar` among them, where `seac`'s four operands are not a width and a
fifth before them is (Type 2 charstring specification, appendix C),
`hintmask` operand counting (hints are parsed exactly far enough to skip),
local and global subroutines with the count-dependent bias, which is resolved
once per INDEX when the face is parsed. A caller reading many glyphs keeps one
`cff::Machine` and one `Outline` and runs each glyph through them
(`Cff::outline_into`): the operand stack and the segment buffer are allocated
once, while the stack is cleared and the operation budget, the subroutine
depth cap, the transient array and `random`'s sequence start afresh at every
glyph, so a glyph draws the same segments whichever glyphs came before it;
`Cff::outline` is that call with a fresh pair. `Cff::advance` runs a
charstring only as far as the operator that settles its width and builds no
outline. A CFF charstring runs the Type 2 specification's arithmetic, storage
and conditional operators (§4.4 to §4.6) — `abs` to `ifelse`, and `put` and
`get` over a transient array of 32 elements — so an operand it computes, a
subroutine number among them, is the one it draws with. Each result is the
IEEE 754 operation, settled to 0 where it is not finite or not normal; a zero
divisor and a negative square root give 0; and `random` draws a fixed
xorshift sequence that restarts at every glyph
([design](../design/subsetting.md) settles every case 5177 leaves undefined),
so an outline is the same bits on every target and in any glyph order. CFF2
has none of these operators and clears the stack at them. Glyph selection is
the charset's job, never the character code's: all three written charset
formats (0, 1, 2) plus the three predefined ones (ISOAdobe, Expert,
ExpertSubset), names resolved through the 391 standard strings and the font's
own string INDEX, and the font's built-in encoding with its supplements. A
CID-keyed font (`ROS` in the Top DICT) selects glyphs by CID through the
charset, with `FDSelect` routing each glyph to its own Font DICT's Private
DICT, local subroutines and — where one is stated — font matrix
(`Cff::font_matrix_for` is per glyph for exactly this reason). Each Private
DICT, the top level's and each Font DICT's, keeps Table 23's hint operators,
each absent one its default and the delta arrays as their running sums.
`Cff::hinted_outline` runs a glyph at a size as `Cff::outline` runs it,
recording its stems and edge hints as absolute edges — a width of −20 or −21
an edge hint's one edge, another negative width kept with its ends out of
order so that the fitter drops it and its index stays — the region each
`hintmask` starts and the counter group each `cntrmask` makes, and drawing a
flex whose depth at the size is less than its `fd` hundredths of a pixel, 50
for `hflex`, `hflex1` and `flex1`, as a line; its points go to
`stem_hints::fit` under the glyph's Private DICT at its pixels per em times
its font matrix's scale. A glyph whose font matrix is not one uniform scale,
or that declares no stem and no edge hint, answers `None`; `Cff::outline`
draws every glyph as it does without hints.

**OpenType/CFF** (the `OTTO` tag). `Sfnt::parse` accepts an `OTTO` face, and
a face with no `glyf` routes its `CFF ` table into the CFF path. Without that
routing such a font would parse, find no `glyf`, and draw every glyph as an
empty outline that reads as a legitimate space. A face with neither, whose
outlines are in `CFF2`, routes that table to the CFF2 reader and is drawn at
its default instance, every `blend` at its default, since a PDF names no
other instance ([design](../design/variable-fonts.md), "Glyph selection"). A
CFF2 program names no glyph and maps no code, so a simple font selects
through the face's `cmap`, as 9.6.6.4 has a TrueType font do, the code itself
guessed where the `cmap` reaches nothing; and a composite font reads its CID
as the glyph index, as 9.7.4.2 reads a CFF that is not CID-keyed, a CID past
the program's glyphs drawing `.notdef` and reporting. Each glyph is
`Cff2::outline` scaled by the Top DICT's font matrix. `to_svg` and the
subsetter's glyph-usage walk choose the glyph the renderer draws; the
subsetter, which rewrites CFF only, keeps a CFF2 program whole and names it
(`UntouchedReason::ProgramNotRebuildable`). `variable_fonts.rs` holds the
committed CFF2 face's glyphs to their default outlines' boxes in both kinds of
font, the composite font's page to its static default instance's byte for
byte, and the face kept whole on a rewrite.

**Vertical metrics** (the `vhea`, `vmtx` and `VORG` clauses).
`Sfnt::vertical_advance` and `Sfnt::top_side_bearing` read `vmtx` the way
`hmtx` is read: `vhea`'s `numOfLongVerMetrics` long entries, kept from the
parse as `hhea`'s count is, the last advance repeating past them, and a side
bearing each for the glyphs after them from the array that follows, up to
`maxp`'s glyph count. `Sfnt::vorg_origin` reads `VORG`'s record for a glyph
or its default, its count bounded by what the table holds and its records
bisected where they are in order and scanned as written where they are not.
`Sfnt::vertical_origin` is the `vmtx` clause's: the top side bearing plus the
top of the glyph's box — the `yMax` of its `glyf` header (`glyf::bounds`) for
TrueType outlines, beside which a `VORG` is ignored as its own clause
requires; for CFF outlines `VORG`'s origin, or without one the top of the
outline the charstring draws, control points included. A caller asking for
many glyphs makes one `Sfnt::vertical_origins` view, which decides the source
once and parses the `CFF ` table once where it is needed; `Sfnt` itself keeps
nothing that borrows its bytes, so a face stays covariant in its lifetime. A
glyph with no outline is bounded at its origin, so its origin is its side
bearing; a `CFF2` face, which the CFF path does not read, has `VORG`'s origin
or none. A face without the tables, a count of zero, or a
read past a table's end answers `None`, and what a shaper sets then is
[design/shaping.md](../design/shaping.md)'s *Vertical shaping*.

**What the measurement API reads** ([design](../design/font-metrics.md)).
`Sfnt::char_map` answers every scalar value the text subtable maps, with its
glyph, reading the subtable exactly as `Sfnt::glyph_for_char` looks it up: a
(3,0) subtable's `F0xx` codes at their low byte as well, a Macintosh
subtable nothing past U+007F, a format 4 subtable's segments once in order, a
format 12 or 13 subtable's groups once against the codes earlier groups
decided, so the walk is linear in the subtable and the codes it maps;
`Sfnt::code_points` is its scalars and `Sfnt::text_subtable` names the
subtable. `Sfnt::glyph_name` reads `post` forwards — version 1.0's standard
order as far as `maxp`'s count, 2.0's indices and its own strings, read once,
2.5's offsets, 3.0 nothing — beside `glyph_for_name`. `Sfnt::glyph_box` is a
glyph's `glyf` header through `loca`, `Sfnt::font_box` `head`'s box, and
`Sfnt::loca_glyph_count` what `loca` indexes. `Sfnt::style` answers the facts
of `post` (italic angle, underline, fixed pitch), `OS/2` (weight and width
class, family class, PANOSE, `fsSelection`, and version 2's x-height and cap
height) and `head` (`macStyle`), each `None` where its table does not hold
it. `Sfnt::parse_face` reads a collection's face by index and `Sfnt::faces`
counts them, no more than its header has room for; face 0 is the one
`Sfnt::parse` reads.
`Cff::style` answers the Top DICT's `FontBBox`, `isFixedPitch`,
`ItalicAngle`, `UnderlinePosition`, `UnderlineThickness` and `Weight`, through
the string INDEX, and the Private DICT's `ForceBold` and `StdVW` — a CID-keyed
font's first Font DICT's — each absent or unreadable entry the default TN
#5176's Tables 9 and 23 give it. `Type1::style` answers the cleartext's
`/FontBBox`, in an array or a procedure, the same `/FontInfo` entries, and the
Private dictionary's `/ForceBold` and `/StdVW`, read before its `/Subrs` and
`/CharStrings`; a key is read where a definition places its value, so
`/WeightVector` and `/BlendAxisTypes [/Weight …]` define no `/Weight`, and an
absent entry takes the same defaults, the Type 1 book stating none.

**The mathematics table** (OpenType 1.9.1's MATH chapter,
[design](../design/mathml.md)). `MathTable::of` reads a face's `MATH`:
`constant` each of the fifty-six `MathConstant`s, in font units or as the
percentage the chapter makes it; `italics_correction`,
`top_accent_attachment` and `is_extended_shape` a glyph's own; `kern` what a
glyph's corner kerns by at a height, each range of heights closed below;
`construction` how a glyph grows along a `GrowthAxis` — its larger variants,
each with its measure, and its `GlyphAssembly`'s parts from left to right or
bottom to top, with their connectors and which of them extend — and
`min_connector_overlap` the least two parts overlap by. Every value is read
where it stands, coverage tables of both formats bisected in place, and an
offset, count or record past the table's end reads as absent, which is what a
face that says nothing says. Device and variation corrections to a value are
not applied. `glyf`'s boxes give a glyph's ink, which the table does not.

**Colour tables** (OpenType 1.9.1's CPAL and COLR chapters,
[design](../design/colour-fonts.md)). `Cpal` reads both versions of the
palette table: every palette's entries as `Rgba` — sRGB, not premultiplied,
the table's blue-green-red-alpha order named by field — and version 1's
palette types (both flags, a reserved bit kept), palette labels and entry
labels as `name` IDs, 0xFFFF reading as none. `Cpal::choose` takes a
`PaletteChoice` — palette 0, an index, or the first palette flagged for a
light or a dark background — and always answers one of the table's
palettes, or 0. `Colr` reads version 0's `BaseGlyph` and layer records, in a
version 0 or version 1 header: `Colr::layers` answers a glyph's layers bottom
first, each outline glyph with its palette entry's colour or, for 0xFFFF,
`LayerColour::Foreground`, the text's own colour; `Colr::layer_records` the
same before the palette is consulted. The records are bisected where they are
in increasing glyph order and scanned, the first record answering, where they
are not, with `ColrWarning::BaseGlyphsOutOfOrder`. Every offset and count is
held to the table: a palette or entry past its count, a record past
`numColorRecords` or the table's end, a layer slice past `numLayerRecords`,
and a layer naming an entry the palette lacks each answer `None` — the glyph
is then drawn as its outline — and a header that does not fit, or a version
other than 0 or 1, is no table. Nothing here draws a colour glyph; a PDF's
embedded program is drawn from its outlines (ISO 32000-2 9.9.1).

Version 1's paint graph: `Colr::paint_graph` reads a glyph's
`BaseGlyphPaintRecord` into a `PaintGraph`, an arena with one `Paint` node a
paint table, however many parents reach it. All thirty-two formats read, each
field as written — `F2DOT14`s and `Fixed`s as their integers, with `f2dot14`
and `fixed` to divide them exactly, and a variable format's `varIndexBase` as
`Some` — and each `ColorLine` or `VarColorLine` with its extend and stops;
`Colr::clip_box` reads the `ClipList`'s format 1 and 2 boxes by glyph range.
What the chapter calls not well formed reads as a `Paint::Refused` node with a
typed `ColrRefusal`, the rest of the graph read: a table reached again on its
own path (`Cycle`, through a `PaintColrLayers` slice, a `PaintColrGlyph` or an
offset of zero), a path past `MAX_PAINT_DEPTH` (64) paints (`TooDeep`), a graph
past `MAX_PAINT_NODES` (16 384) nodes (`TooLarge`), a format the chapter does
not define, a table that runs past `COLR` or names no child, and a
`PaintColrGlyph` naming a glyph with no record. A refused root answers `None`.
An extend value or a composite mode the enumerations do not define reads as
`EXTEND_PAD` or `COMPOSITE_CLEAR`, as the chapter says, each warned with its
value; records out of order are scanned and warned, as version 0's are.

A variable `COLR` at an instance (*COLR table and OpenType Font Variations*).
`Colr::parse` reads version 1's `ItemVariationStore` and `DeltaSetIndexMap`
where the header names them; one that does not read is warned
(`ColrWarning::VariationsRefused`) and the table is read with no variation
data. `Colr::deltas_at(&Location)` reads them at an instance's normalized
coordinates, every region's scalar computed once: `ColrDeltas::delta(base,
field)` is what field `field` of a table whose `varIndexBase` is `base` adds
there, in the field's own units — font units for a coordinate or a radius,
the integer of an `F2DOT14` or a `Fixed`. The field's variation index, `base
+ field`, goes through the map where there is one, an index past its entries
taking the last, and is read as a delta-set index's outer and inner sixteen
bits where there is none; the delta set's deltas, weighed by their regions'
scalars, are summed in 16.16 by FT-05's evaluator. A static format, a base of
0xFFFFFFFF (`NO_VARIATION_INDEX`), a table with no store and an index nothing
resolves add nothing. `Paint::fields_at`, `ColourStop::fields_at` and
`ClipBox::fields_at` give each variable field in the order its format numbers
them from its base, as written plus its delta there, and as written where no
deltas are given or the format is the static one of its pair.

Bitmap strikes (the sbix chapter). `Sbix::parse` takes the table and the
face's glyph count — `Sfnt::glyph_count`, `maxp`'s — and reads every strike's
`ppem`, `ppi` and `numGlyphs + 1` offsets, refusing the table where any of
them runs past it. `Sbix::glyph` answers a glyph's bitmap in a strike: its
origin offsets, its graphic type (`png `, `jpg ` or `tiff`) and its bytes,
undecoded; no data where its offsets are equal; a `dupe` resolved once, in
the same strike, to the named glyph's record, which `SbixGlyph::from` names.
What it refuses it names (`SbixRefusal`): a graphic type the chapter does not
define — `mask` and `pdf ` among them — a `dupe` of a `dupe`, a `dupe` naming
a glyph past the count or with no data, and data that runs backwards, past
the table or short of its header. `Sbix::draws_outlines` reads bit 1 of the
flags. `Sbix::choose_strike` picks the strike a `StrikeChoice` names among
those holding the glyph: `Largest`, `AtLeast(ppem)` (the smallest at least
that large, else the largest), `Multiple(ppem)` (the smallest whole multiple,
else `AtLeast`'s) and `Nearest(ppem)` (the larger on a tie), strikes of one
size taken in table order.

Colour bitmap strikes in `CBLC` and `CBDT` (their chapters, over EBLC's
layout). `ColourBitmaps::parse` takes both tables, each at major version 3,
and reads every `BitmapSize` record: `ppemX`, `ppemY`, the bit depth, the
flags and the glyph range. `ColourBitmaps::glyph` finds the index subtable
whose range holds a glyph and reads it in whichever of the five index formats
it is — four- and two-byte offsets per glyph (1, 3), one size and one set of
metrics for a range (2), sparse offsets (4), and sparse glyphs of one size
(5) — then the glyph's data, with its strike's pixels per em and its
`BitmapMetrics` in pixels — small metrics for the direction the strike's flags
name, big metrics for both, formats 5's and 19's from the index subtable — as
a `CbdtImage`: in `CBDT`'s format 17, 18 or 19 the PNG, undecoded; in a
format `CBDT` inherits from `EBDT` at `bitDepth` 32 (*Uncompressed color
bitmaps*), 1, 2, 5, 6 or 7, `height` rows of `width` premultiplied BGRA pixels
from the top, the bytes as the table holds them, the byte- and bit-aligned
layouts one at four bytes a pixel; and in the component formats 8 and 9 the
components, each a `CbdtComponent` — its glyph, read in the same strike, its
picture and its size, and where its top-left pixel stands in the composite's
box — a nested composite opened into its own components at its offset, under
`cbdt::MAX_COMPONENT_DEPTH` levels (8) and `cbdt::MAX_COMPONENTS` components
in all (256), past either of which the glyph is `ComponentLimit`, a
composite naming itself among them. Every index entry is held to its list's
`indexSubtableListSize` and to `CBLC`, and every glyph's data to its slot and
to `CBDT`; what does not fit, offsets that run backwards, format 5 or 19
under an index format with no metrics, a bitmap shorter than its size and a
component the strike holds no data for are `CbdtRefusal::Malformed`, an
index format the chapter does not define is `IndexFormat`, and formats 3 and
4, which `EBDT` says OpenType does not support, and the formats no chapter
defines are `DataFormat`, as an inherited format in a strike of another bit
depth, `EBDT`'s monochrome and greyscale bitmaps, is `BitDepth`, each refused
by name (the table below). `ColourBitmaps::choose_strike` takes the same
`StrikeChoice` as `sbix`, comparing `ppemY`.

SVG documents (the SVG chapter). `SvgTable::parse` reads version 0's header
and its document list, refusing the table where the list's offset is zero or
the header or the records run past it, and checks the records' order once:
sorted by `startGlyphID`, each range starting past the one before, a lookup
bisects; otherwise `SvgWarning::DocumentsOutOfOrder` is warned and the
records are scanned, the first whose range holds a glyph answering for it, as
overlapping ranges are read. `SvgTable::record` answers a glyph's record and
`SvgTable::document` its document: the table's own bytes for a plain one, and
for one whose first bytes are gzip's 1F 8B 08 (*Document encoding and
format*) what `tinker_pdf_filters::gzip_decode` inflates them to under
`MAX_SVG_DOCUMENT`, 16 MiB — with the id of the element that describes the
glyph, `glyph` and its id in decimal. Two records naming one offset and length
name one document, which a caller reads once. What it refuses it names
(`SvgRefusal`): a record whose offset or length is zero or whose document runs
past the table (`Malformed`), a member RFC 1952's reader refuses (`Gzip`, with
its reason), and one that inflates past the cap (`TooLarge`), refused rather
than cut.

**Type 1** (9.9, `/FontFile`). `Type1::parse` reads PFB, PFA and the bare
bytes a PDF embeds: eexec decryption, its `/Subrs` and `/CharStrings` read up
to the `closefile` that ends the encrypted portion (Type 1 Font Format, 2.4),
so the clear-text zeros and `cleartomark` after it, decrypted with the rest,
are read as no entry; the second decryption layer around each charstring
with the font's own `/lenIV`; and Type 1 charstrings — `hsbw`'s
side bearing, `seac` accent composition, and `flex` through the
`callothersubr`/`pop` callback protocol. A `seac` component is drawn as its
own charstring and never composed again, so a `seac` that names itself
draws rather than recursing. Glyphs are addressed by name
([design](../design/subsetting.md), *Which glyphs a Type 1 code selects*),
one choice for drawing, `to_svg` and the subset walk (`type1_selection` in
`resources.rs`): the name the document's `/Encoding` gives the code — its
`/Differences` name, else Annex D.2's name for the code in the base encoding
the dictionary names (`base_glyph_name`: StandardEncoding's,
MacRomanEncoding's or WinAnsiEncoding's column, the last two `quotesingle`
and `grave` at 0x27 and 0x60, with the second codes D.2's notes give `space`
and `hyphen`, or Annex D.4's for MacExpertEncoding, whose names are an expert
font's small capitals, old-style figures, fractions and superior letters) —
where the program has that charstring; then the code's text, by its first
character's Adobe Glyph List name; then the program's built-in encoding — its `dup`
entries, or the Standard Encoding where the program says `/Encoding
StandardEncoding` (chapter 10.3). So a `/Differences` name with no Unicode
meaning, and a `/ToUnicode` naming another letter, draw the glyph the
encoding names. `PageResources::selection` answers a Type 1 program with the
charstring chosen and whether the font stated it — the document's name, or
the built-in encoding's where the document names nothing or names a glyph
the program lacks — and, where the text reaches one glyph and the built-in
encoding another for a code the document names nothing for, the built-in
encoding's as a second glyph to keep. The parsed program is kept beside the
scope's font, so a page decrypts it once. The Private dictionary's hint keys
(chapter 5) are read before its `/Subrs` and `/CharStrings`, each absent or
unreadable one its default. `Type1::hinted_outline` runs a glyph at a size
as `Type1::outline` runs it, recording its stems relative to the side
bearing point `hsbw` or `sbw` sets — a negative width declaring the range
between its two numbers, an `hstem` 20 or 21 units high a ghost stem, and a
stem declared again with the same edges the one declared first — the three
stems `hstem3` and `vstem3` declare, sorted by their positions, and their
counter group; region 0 holding the stems declared so far, a hint
replacement starting a region of the stems its subroutine declares, which it
calls where `Type1::outline` answers the no-op subroutine 3; the groups the
Type 1 supplement's counter-control othersubrs 12 and 13 pass, read last
call first in its data format and each stem resolved to the hint declared
with its edges, a group naming one no hint declares no group; and a flex
whose depth at the size is under its height control in hundredths of a
pixel drawn as a line. Its points go to `stem_hints::fit` under the Private
dictionary's values at its pixels per em times the font matrix's scale; a
`seac` glyph fits each component with its own hints — one that declares
none scaled — and moves the accent by its offset rounded to whole pixels. A
multiple-master program, a font matrix that is not one uniform scale and a
glyph that declares no stem answer `None`. The cipher is
public, both ways (`type1::encrypt`, `type1::decrypt`, with `EEXEC_KEY` and
`CHARSTRING_KEY`), and every test that builds a program builds it with it.

**Cutting a Type 1 program** ([design](../design/subsetting.md)).
`tinker_pdf_font::subset_type1(program, glyphs)` keeps the glyphs asked for
— indices in the order `Type1::parse` reads the charstrings — with `.notdef`
and every `seac` component, and every subroutine they reach: those their
charstrings run, followed through every call, subroutines 0 to 3, and each
`subr#` a hint replacement hands OtherSubrs entry 3 with what it calls. It
reads the program through the reader's own scanner, which keeps where each
`/Subrs` and `/CharStrings` entry sits, and writes the clear text byte for
byte; the private section with every other charstring deleted and every
subroutine nobody reaches rewritten in place as a one-byte `return` at its own
number, in the program's own `RD` spelling, so no `callsubr` operand moves;
the kept entries as the ciphertext they were; and the input's own trailer. Both
cipher layers are applied with zero lead bytes, so the same program and glyphs
give the same bytes everywhere, and the encrypted portion is binary. It
answers the program, ISO 32000-2 Table 125's three lengths — clear text,
encrypted portion, trailer — and the kept glyphs' names, after outlining and
advancing every kept glyph in both programs; or a `Type1Refusal` naming what
it would not guess: a PFB container, a hexadecimal encrypted portion, a
`/lenIV` outside 0 to 16, a synthetic or hybrid program, no `closefile`,
overlapping entries, a name or a subroutine index given twice, more than the
20 000 charstrings the reader reads, a kept glyph that calls a subroutine the
program does not define or meets one of the reader's bounds (ten levels of
calls, 100 000 operators, 48 operands), and a subset that draws a kept glyph
otherwise.

**Converting a Type 1 program to CFF** ([design](../design/subsetting.md),
*Type 1 to Type 2*). `tinker_pdf_font::type1_to_cff(program)` rewrites a Type
1 program as a bare CFF: one font of Type 2 charstrings, no subroutines. Each
charstring runs on a machine that is the reader above step for step and is
written as Type 2 — the side bearing folded into the first move, `closepath`
left to the next move and to `endchar`, every subroutine inlined (an
`endchar` inside one ends only it, as the reader runs it), a flex as Type 2's
`flex`, a `seac` as the base's path and the accent's in one charstring, and
every stem the glyph and its hint replacements declare, moved by the side
bearing, at the start: `hstem`/`vstem`, or `hstemhm`/`vstemhm` with a
`hintmask` wherever the set changes. Each operand lands where the reader's
did: the program's own where the two pens stand together, `div` kept as Type
2's `div`; the exact difference where one Type 2 operand holds it; or, from a
pen at 0, the side bearing and the operand added by Type 2's `add`. The
charset names every glyph, `.notdef` first — an empty one where the program
has none — then the glyphs the built-in encoding reaches in the order of
their lowest codes; the encoding is the predefined Standard one where it is
that, otherwise 5176's smaller table with a supplement for each further code;
the Top DICT carries the program's `FontMatrix`, `FontBBox` and `FontInfo`,
the Private DICT its zones, stems and hinting values. It answers the CFF, its
names in glyph order and the CFF glyph of each Type 1 glyph, after outlining
and advancing every glyph in both programs and reading back every name and
every built-in code; or a `Type1CffRefusal` naming what it would not guess: an
unreadable or multiple-master program, more glyphs than a CFF holds, a name
given twice or not UTF-8, a `/FontName` a CFF cannot carry, a call to a
subroutine the program does not define or a run past one of the reader's
bounds, an `sbw` with vertical metrics, an OtherSubrs entry past 3, a `pop` or
`setcurrentpoint` outside its protocol, a flex outside chapter 8.3's form, a
hint replacement that declares no stems, more than 96 stems, a path drawn
without a move, a `seac` whose component is missing, a number no Type 2
operand holds exactly, a charstring past 65 535 bytes or charstrings past
sixteen times the program's length, and a conversion that draws, names or
encodes a glyph otherwise.

**Extending a subset** ([design](../design/subsetting.md), *Extension*).
`tinker_pdf_font::extend_subset(subset, face, glyphs)` answers a subset with
glyphs of its source face added: the face cut again, by the subsetter above
for its format, to the glyphs the subset keeps and the ones asked for — with
the components a composite among them names, and `.notdef` — at their own
identifiers, so every glyph the subset kept draws as it did and nothing else
is added. A source test comes first, which a subset that renumbered its
glyphs fails: for TrueType, the same glyph count, `cmap`, `hmtx`, `hhea`,
`OS/2`, `cvt `, `fpgm` and `prep` byte for byte the face's, and every glyph
the subset's `glyf` holds the face's at its index but for up to three bytes
of padding; for CFF, bare or in an `OpenType` face (its copied tables and
`head` held to the face's too), the same glyph count, names or CIDs,
collection, built-in encoding and font matrices, every glyph that draws in
the subset outlining and advancing as the face's, and one that draws nothing
kept where it advances as the face's; for Type 1, the same clear text, and
every charstring of the subset the face's of that name, outlining and
advancing alike. A Type 1 answer carries its three lengths and its names. What
it refuses it names (`ExtendRefusal`): two formats, a face that is not the
source, a glyph past the face's last, a cut that does not rebuild, and a
comparison past its work budget. `tinker_pdf::subset::extend(editor, font,
face, glyphs)` writes the answer over the program a font dictionary embeds,
its stream's lengths stated, a new 9.6.4 subset tag on every font naming the
program, its descendant and its descriptor, and a descriptor's `/CharSet` or
`/CIDSet` rewritten to what the program holds then, in the fonts the editor has
added as in the file's; which codes reach the new glyphs — `/Encoding`,
`/Widths`, `/W`, `/ToUnicode` — stays the caller's
(`page_objects::replace_placeholders` gives a font both,
[editing](editing.md)), and a later save cuts glyphs nothing draws, so the text
that draws them comes first.

**One program of several** ([design](../design/subsetting.md), *One program of
several*). `tinker_pdf_font::Union` makes one program of those that were cut
from one face, each a `Part`: a program, the glyphs drawn through it, and
whether a font finds glyphs by the program's own codes. `join` answers where
each glyph of a part is — at its own number in a TrueType face unless another
glyph has that, and where its name or its CID is in a CFF — and `finish` writes
the program and outlines every glyph once more. It refuses by name
(`UnionRefusal`) a program whose glyphs lean on other units, line metrics,
hinting programs, matrices or private values, and one of whose numbers, names,
CIDs or codes finds another glyph than it did. A Type 1 program is joined as the
CFF it converts to. A save makes one program of a face so where
`SaveOptions::unify_fonts` asks ([writing](writing.md)).

**A program of a document's as a face.** `tinker_pdf_font::face_of(program,
characters, reach)` writes an OpenType font of what a font dictionary embeds, whose
`cmap` finds each of `characters` at the glyph it is given with: text is laid out by
its characters, and which code draws one is in the dictionary and not in the program.
An sfnt keeps its tables. A CFF by itself becomes the `CFF ` table of a font of its
own, beside the units that its matrix goes by, the advances of its charstrings, how
many glyphs it has, and how far a line of its letters reaches, which is `reach`; a Type
1 program is handed over as the CFF it converts to. There is no answer for what is
neither, for a `glyf` face without the tables that ISO 32000-2 Table 124 has it keep,
and where no character has a glyph in the program.

**A multiple-master program** (the Type 1 Font Format Supplement's section 3;
[design](../design/type42-and-multiple-master.md)) is read with its
`/WeightVector` — two to sixteen numbers, its default instance — and its blend
design, `/BlendAxisTypes`, `/BlendDesignPositions` and `/BlendDesignMap`, each
within the supplement's limits of four axes, sixteen masters and twelve points
a map. Its blend othersubrs, 14 to 18, blend the masters' operands as the
font's `$Blend` would, `a1 + ((Δ2 × W_1 + Δ3 × W_2) + … + Δk × W_(k−1))`, so
`outline` and `advance` draw the instance the program is set to.
`Type1::instance` sets another from a design vector: each coordinate through
its axis's map piecewise-linearly, one past the map's ends taken at it and said
so, and each master weighted by its corner, `Π (corner ? b : 1 − b)` — for the
standard form, one to four axes and `2^n` masters at the corners of the blend
space; any other design keeps the instance the program drew, refused as an
`InstanceRefusal` naming why. Only IEEE 754's exact operations, in a fixed
order, so an instance is the same bits on every target. A program with no weight
vector — every ordinary Type 1 program — draws as it always did, an othersubr
it does not know handing `pop` its arguments, the first master's values.

**A page draws an embedded multiple-master program at the instance its font
names.** An `/MMType1` font's `/BaseFont` carries the design coordinates by the
convention 9.6.2.3 cites from Adobe's Technical Note #5088 — past a subset tag,
every run of digits after the first underscore, `MinionMM_366_465_11_` — and
the program is instanced at them where there is one an axis. A name with none,
or with another number; a blend design the font crate does not instance; and a
`/Type1` dictionary over a multiple-master program each draw the program's
default instance. Each such font is reported once on the document's warnings,
`WarningKind::MultipleMasterInstance` naming the instance drawn, against the
font's dictionary. A snapshot — the conforming case, an ordinary Type 1 program
under `/MMType1` — draws as any Type 1 program does and is not reported. The
instance moves outlines and advances, never which glyph a code chooses, so
rendering and `to_svg`, which draw through one outline path, draw it, and the
glyph-usage walk is the same at every instance.

**Type 42** (Adobe Technical Note #5012;
[design](../design/type42-and-multiple-master.md)). `Type42::parse` reads the
PostScript dictionary around a TrueType face structurally, running nothing:
`/FontType 42`; `/FontMatrix`; the built-in `/Encoding` — `StandardEncoding`,
an array set by `dup … put`, or a literal array of names; `/CharStrings`,
glyph name to glyph index, written `dict … begin … end` or `<< … >>`, the first
index a name is given kept and an entry that is a procedure passed over and
counted; and the `/sfnts` strings, hexadecimal or binary (`RD`, `-|`), each
string of odd length losing the padding byte the note's section 4.2 appends,
concatenated into the face `Sfnt::parse` reads. Each structure must close, and
what does not — a string, an array, a dictionary, a procedure nested past 64
levels, a `/CharStrings` of more than 65 536 entries — is declined as a
`Type42Refusal` naming it; a CID-keyed wrapper and a face whose glyphs are in a
`/GlyphDirectory` are refused by name. `Type42::is_type42` recognises a program
by its first line, `%!PS-TrueTypeFont`, or its `/FontType 42`.

**A page draws an embedded Type 42 program as the TrueType face it wraps.**
9.9's Table 124 gives Type 42 no key, so the facade recognises a program by its
content under any of `/FontFile`, `/FontFile2` and `/FontFile3`, before any
other reader is asked, and draws each glyph from the wrapped face's `glyf` over
its units per em, as a `/FontFile2` face's are drawn, hinted as one is. The
font dictionary chooses the glyph: a `/Type1` or `/MMType1` font by the code's
name — the document's `/Encoding`, else the program's own — through
`/CharStrings`, a name it lacks drawing `.notdef`'s entry and reporting; a
`/TrueType` font through the face's `cmap` as a `/FontFile2` face is read, and
by the code's name through `/CharStrings` where the face has no subtable to
read; a `/CIDFontType2` through its `/CIDToGIDMap`. No other dictionary reaches
a glyph, and draws nothing. Rendering, `to_svg` and the glyph-usage walk choose
alike, each font so drawn is reported once on the document's warnings,
`WarningKind::Type42Program` naming the key, against the font's dictionary,
and a program `Type42::parse` declines draws nothing and reports
`UnreadableFont`. On save the program is written whole, under the key and the
name it came with, `UntouchedReason::ProgramNotRebuildable`.

**Type 3** (9.6.5). A Type 3 glyph is a content stream, not an outline: it
can fill, stroke, draw images. The content interpreter fetches the procedure
named by `/Encoding /Differences` out of `/CharProcs` and runs it recursively
under the font's `/FontMatrix` — which is required, because a Type 3 font
chooses its own glyph-space units rather than the 1/1000 convention. A
procedure that begins with `d0` paints in the colours it sets. One that begins
with `d1` gives a shape alone and is painted in the colour of its text: what
says a colour in it, or in a form it draws, is ignored (8.6.8), but not what
the group of a soft mask says of its own
(`a_glyph_that_gives_only_its_shape_has_the_colour_of_its_text`). A code that
names no procedure draws nothing, clips nothing away in any rendering mode
(9.3.6, `an_unmapped_code_clips_nothing`), and is as wide as `/Widths` says in
the font's own units (`an_unmapped_code_is_as_wide_as_its_font_says`). A
resource scope reads the font's `/Differences` once, on its first glyph, into
a table of each code's glyph name — the first name an array gives a code is
the one it keeps, every item resolved, an integer or a real setting the code
as the interpreter always read it — and keeps it beside `/CharProcs` and the
matrix, so a glyph is one probe of the table and one lookup of its
procedure. What the glyph stands for — its `/ToUnicode` text, or the
character its `/Differences` name gives — is extracted and searched where the
glyph stands, as a shown glyph's is: the interpreter reports the glyph to the
text device once its procedure has run, and a procedure that showed text of
its own is read by that text alone ([content and
text](content-and-text.md)).

**Composite fonts** (9.7.4). The CID the encoding CMap produces — not the
code — selects both the glyph and the advance. The advance is `/W`'s, read in
both of 9.7.4.3's forms, `c [w1 … wn]` and `c_first c_last w`, mixed freely
and each entry from its own start, and `/DW`'s (1000 when absent) for a CID no
entry names; the last entry that names a CID says what it has, a malformed entry
ends the array, and every entry before it stands. What they say is kept by the
runs of CIDs they say it of, so a font is as large as its lists are long and not
as the CIDs they speak of are many
(`a_run_of_many_cids_costs_what_it_is_written_in`). For a CIDFontType2,
`/CIDToGIDMap` in both its forms (`/Identity`, or a stream of two-byte GIDs,
9.7.4.2) turns CID into glyph index; the font program's own `cmap` is not
consulted on this path, because a composite font's code is not a character.
For a CIDFontType0 the CFF charset answers. A CID the font does not carry
draws `.notdef` **and** reports — glyph 0 is usually blank, and without the
report the failure looks like nothing happened.

**CMaps** (9.7.5, 9.10.3). One scanner reads both encoding CMaps and
`/ToUnicode`. Codespace ranges are matched **per byte** as 9.7.6.2 requires —
`90ms-RKSJ-H`'s `<8140> <9FFC>` is one interval per byte position, not one
integer interval — and an undefined code takes its byte length from its lead
byte (9.7.6.3), so a damaged string stays in step. Differential CMaps are
followed through both spellings, the `usecmap` operator and the stream
dictionary's `/UseCMap` (Table 120): the child's mappings stay in front of
the parent's wherever they overlap, the chain is capped at
`MAX_USECMAP_DEPTH` (4) links, and a CMap that uses itself — directly or
around a chain — is refused by source comparison, not by name. All 202 CMaps
of Adobe's registry (9.7.5.2) are vendored
([THIRDPARTY](../../THIRDPARTY.md)) and compiled by `tinker-pdf-font`'s
`build.rs` into delta-encoded, compressed tables behind the `cmap-predefined`
feature, default on. The registry states one mapping many times over, and the
tables keep it once, in two ways. A CMap whose ranges are near another's — the
UCS-2 and the UTF-32 one of a collection, the UTF-32 ones of the editions of a
standard, an EUC one and its row-and-cell one, whose codes are `<8080>` less —
is held as what it changes in the other's: which ranges it has not and which it
has instead, wherever that takes less than its own table
(`src/predefined/table.rs`), and is read through four others at most. And a
family's `-UTF16-` and `-UTF8-` CMaps state its `-UTF32-` CMap's mapping again in
another encoding form, so each one that is, range for range, the UTF-16 or UTF-8
form of its UTF-32 sibling's ranges is held as the sibling and the form, and its
ranges are encoded from the sibling's when it is read (`src/predefined/form.rs`).
`build.rs` includes both files and compares what each table reads back as with
the CMap's own text before it writes it, so the comparison and the reading are
one code. With the feature off, the codespaces still ship so
strings split correctly, and `CMap::is_approximate` says the CIDs are
guesses. A name
outside the registry answers `None` and is warned about, never approximated
silently.

**Vertical writing** (9.7.4.3). `/W2` in both of Table 117's forms and
`/DW2` with its `[880 -1000]` default supply the displacement and the
position vector, keyed by the same CID that selects the glyph; the position
vector places the glyph within its em box and the advance moves the pen down
by 9.4.4's `ty` (with `Tz` correctly not applied to a vertical advance).
`/WMode` and the `-V` CMap suffix both set the mode, and 9.7.5.3's rule that
the child's `/WMode` wins over an inherited one is kept.

**Standard-14 metrics** (9.6.2.2, Annex D.5). A simple font naming one of the
standard faces may omit `/Widths`, so `Standard14` carries Adobe's AFM
advance of every character their files list a glyph for, the accented letters,
punctuation and signs past ASCII as well as ASCII itself, with the aliases every
viewer honours (Arial for Helvetica, TimesNewRoman for Times). An accented
letter the files do not list is approximated by its base letter and any other
character by the space, and an approximation is reported by the flag
`Standard14::advance` returns beside the width, never silently.
Symbol and ZapfDingbats are measured by glyph name: `cos::Font::width_of`
lays a code of a font named either out with the advance `Symbol.afm` or
`ZapfDingbats.afm` gives the code's name (`Standard14::advance_of_name`) —
the name `/Differences` gives it, else a base encoding the dictionary names,
else the built-in encoding's (`Font::symbolic_glyph_name`) — and a name the
metrics do not list takes 600, reported as inexact. A name is ZapfDingbats
there only where it names dingbats (`Standard14::built_in_encoding_of`), so
Zapf Chancery, a text face, keeps its 600. Which face a font names is told once,
when the font is read, so a glyph's width is a lookup and allocates nothing
(`a_standard_faces_width_allocates_nothing`, in `guard_allocations.rs`).
`Standard14::glyph` answers a character's advance and how far its ink reaches
above the baseline and below, as the same files measure them: for every
character `WinAnsiEncoding` has in a text face, and for each of Symbol's glyphs
by the character it is (`BuiltInEncoding::name_for`). A caller that places by
ink, as a formula does, has it in a build that carries no program for the face.

`Standard14::published_advance` gives a glyph of any of the faces by its name,
one of Annex D.2's characters or of the face's own encoding, and nothing for a
name that the face lacks or whose advance these tables only approximate.

**The symbolic fonts' built-in encodings** (Annex D.5, D.6). Symbol and
ZapfDingbats each have an encoding of their own, and `BuiltInEncoding` holds
both as Annex D tabulates them: Table D.5's 189 Symbol codes and Table D.6's
188 ZapfDingbats codes, each with the glyph name its table gives it and the
Unicode value the Adobe Glyph List — or, for ZapfDingbats' `a` names, the ITC
Zapf Dingbats Glyph List — gives the name, and the fourteen names that list
holds and Table D.6 does not encode
([design](../design/symbol-faces.md); the sources are in
[THIRDPARTY.md](../../THIRDPARTY.md)). `BuiltInEncoding::text_of` is what a
name reads as (9.10.2): that value, but the character Unicode has since had for
the pieces of Symbol's tall brackets, which the list gives private ones. `substitute_glyph` is the route from
one of their codes to a substitute face's glyph: the face's own glyph names
first — `Sfnt::glyph_for_name`, which reads every version of `post` over the
258 standard Macintosh names in the order Apple's TrueType Reference Manual
gives, or a CFF charset — then the name's Unicode value through the face's
Unicode subtable (`Sfnt::glyph_for_unicode`), then the code through a (3,0)
subtable at `0xF000` (`Sfnt::glyph_for_symbol_code`), glyph 0 being no answer
at any step. The facade draws a substituted face for a simple font named
Symbol or ZapfDingbats through it, each code by the name
`Font::symbolic_glyph_name` gives it, and a code no step reaches draws
`.notdef` and reports `UnreadableFont`; a face with no glyph names — a CFF
charset or a `post` of version 1.0, 2.0 or 2.5 — and no `cmap` keeps the
index reading, as it does for a composite font. An embedded program keeps its
own encoding and is never asked by name.
`crates/tinker-pdf-font/tests/symbol_census.rs` counts, for H-94, what each
candidate face the design names reaches by it.

**The host seam.** `FontRequest::read` distils a font dictionary and its
descriptor (9.8.2 Table 123 flags, the 9.6.4 subset tag stripped, weight and
slope read from the name too because plenty of producers set no flags) into a
request a `FontProvider` answers with a TrueType or bare CFF program — or
declines. `SimpleFontProvider` covers the common case: up to four faces
chosen by weight and slope, falling back to whatever is set, and declining
symbolic fonts unless `substituting_symbolic()` was called, because a text
face standing in for a symbol font draws confidently wrong glyphs. A
composite font's request also carries its **character collection**,
`FontRequest::character_collection` — the descendant's `/CIDSystemInfo`
(9.7.3) as `tinker-pdf-cos`'s `Font::character_collection` reads it,
leniently as rendering reads a font rather than as PDF/A judges one: a
registry and an ordering each a string or a name, and a supplement where it
is an integer from zero up — so a provider can choose a face by the
characters the font's CIDs stand for (`docs/design/fallback-faces.md`). A
simple font's request, and one whose descendant names no collection
readably, carries `None`; `SimpleFontProvider` ignores the field.
`CharacterCollection` is re-exported from the facade. A request also carries
what the descriptor's `/Style` states (9.8.3.2), from the descriptor the flags
are read from: `FontRequest::family_class`, the first two bytes of its
twelve-byte `/Panose` — the `OS/2` table's `sFamilyClass`, class in the high
byte — and `FontRequest::panose`, the ten PANOSE bytes after them. Both or
neither: a `/Style` that is not a dictionary, or a `/Panose` that is not a
string of exactly twelve bytes, gives `None` for each rather than part of a
classification. Matching on them is a provider's; `SimpleFontProvider` keeps
choosing by weight and slope. `FontRequest::composite` says the font is a
Type 0 font, so one whose descendant names no collection readably is told
from a simple one. And a request carries the text the font's codes map to,
read once with the request: the text a substituted face is read by, which is
a composite font's `/ToUnicode` — its lowest 65 536 codes at most, however
far a `bfrange` runs (ruling 1), through `CMap::unicode_codes`, which lists a
`/ToUnicode`'s codes each once, lowest first, and `Font::to_unicode_codes` —
and a simple font's codes it states a width for (`/Widths`, or a standard
face's metrics), each through its `/ToUnicode` or else its encoding; a
symbolic simple font, and Symbol and ZapfDingbats, whose codes name glyphs and
are read by code or by glyph name, map none. `FontRequest::scripts` are the
Unicode scripts that text covers, by ISO 15924 code as
`tinker_pdf_shape::unicode::script` classes each character, the script most of
its characters are in first and a tie to the one its lowest code reaches
first, `Common`, `Inherited` and `Unknown` named by none;
`FontRequest::emoji` says whether it holds an emoji — `Emoji_Presentation`
not followed by U+FE0E, or `Extended_Pictographic` followed by U+FE0F, as the
fallback lookup reads one; and `FontRequest::characters` are the characters it
names that draw something — not white space, a control, a default-ignorable
character or one no script holds, a private-use or unassigned code point —
each once, ascending (`substitute_fonts.rs`'s
`the_provider_is_told_the_collection_and_the_scripts`). `SimpleFontProvider`
and the bundled faces read none of the four. `FontRequest::weight` is the
descriptor's `/FontWeight` (9.8.1), from 100 to 900 and rounded, `None` where
it states none or one outside the range; `FontRequest::bold` does not read
it, so the face a substitute is chosen by is what it was, and the text device
reads a font as bold where either says so ([content and
text](content-and-text.md), *Per-character flags*).

**A substituted face is read by character** (`docs/design/fallback-faces.md`).
A face a provider substitutes numbers its glyphs in an order of its own, so
the facade keeps whether a font's program was embedded or substituted, and a
substituted one is never read by the document's glyph numbers. A composite
font's code reaches a glyph only through the CID its encoding CMap maps it
to — a code the CMap maps to none, or a build without the predefined tables,
reaches nothing — by the first of four routes that reaches one: the face's
own charset, where the face is a CID-keyed CFF whose `ROS` is the font's
collection (`Cff::registry_ordering`); the collection's `Uni*-UTF32` CMaps
inverted once a process per collection and writing mode
(`tinker_pdf_font::cmap::collection_character`), to a character and the
face's `cmap`, a radical or a compatibility ideograph tried after the other
characters reaching the same CID, and in the face's `vrt2` or `vert` form
where the font writes vertically or the CID is a vertical variant;
`/ToUnicode`, where it names one character (`Font::to_unicode_text`); and
otherwise `.notdef` with `UnreadableFont`. So an `Adobe-Identity` font with
no `/ToUnicode` draws `.notdef` and reports even where the host's face is the
document's own (ruling 23). A simple font's code takes the face's `cmap` by
its character and by the code, symbolic fonts code first, and a code neither
reaches draws `.notdef` and reports; a CFF-flavoured face is read by the names
the encoding gives, as an embedded CFF is. A face with no `cmap` and no `ROS`
— the synthetic face the corpus measures with, the test faces — has no
characters to be read by and keeps the reading an embedded program gets.
Subsetting asks about embedded programs only.
`crates/tinker-pdf-font/tests/cjk_coverage.rs` counts, for H-116 and H-04,
the CIDs of each collection and supplement that each candidate face the
design names reaches by the first two routes, in either writing mode, and
what each candidate costs to store and to make ready; its counts and sizes
are `crates/tinker-pdf-font/tests/cjk_coverage.tsv`.

**Metric-matched substitution** ([design](../design/metric-substitution.md)).
`OpenOptions::with_metric_matching` and `Document::with_metric_matching` turn
it on, `Document::metric_matching` says whether it is, and it is **off by
default** (ruling 23, H-147). The switch is the document's, as its provider
is, and travels with the provider into every page and resource scope, so
renders, tiles and bands, display lists, command streams, the page analysis
and `to_svg` draw a substitute one way; a document with a cache budget whose
switch changes is handed back with a cache of its own. On, each glyph a
substituted face draws for a font that writes horizontally is **fitted**: its
outline, whichever reader drew it — `glyf`, `CFF `, `CFF2` or Type 1 — has
each point, on and off the curve, moved to `x' = (x / a) × w` about the glyph
origin, `a` the face's own advance in em — `hmtx`'s over the units per em for
an sfnt, the charstring's width times the font matrix's `a` for a bare CFF or
a Type 1 program, each by the factor its outline is scaled by — and `w` the
width the document states, `/Widths`, `/W` or a standard face's published
width, over 1000. The division comes first, so a point at the advance's end
lands on the width exactly, and the pen, which moves by the stated width,
finds the glyph's advance box ending where it moves to. A default width —
`/MissingWidth`, `/DW`, an approximated standard-14 width — fits nothing, nor
does an advance or a width that is not positive and finite, nor a glyph the
face already advances by the stated width; such a glyph is drawn as the face
draws it.

The face is **sheared** by the descriptor's `/ItalicAngle` `θ` where it is
upright — its own angle zero (`post`'s `italicAngle` for an sfnt, the Top
DICT's `ItalicAngle` for a bare CFF, `/FontInfo`'s `/ItalicAngle` for a Type 1
program) and, for an sfnt, neither `fsSelection`'s `ITALIC` nor `OBLIQUE`
nor `macStyle`'s italic set — and `θ` is non-zero, finite and within 45
degrees of the vertical: about the baseline, `x' = x + y × t`, `t =
tan(−θ × π / 180)` through `tinker_pdf_math`'s `to_radians` and `tan`, never
the platform's (ruling 4). A face that states a slant is not sheared again.
Its letters are **scaled vertically** to the descriptor's heights: a code whose
text is one character of `General_Category` `Ll` — the vendored
`UnicodeData.txt`'s field 2, `tinker_pdf_shape::unicode::letter_case` — by
`/XHeight` over the face's x-height, one of `Lu` or `Lt` by `/CapHeight` over
its cap height, `y' = y × k` about the baseline; every other glyph, digits,
punctuation and marks among them, is not. The face's heights are `OS/2`'s
`sxHeight` and `sCapHeight` over its units per em, where its version is 2 or
later and they are positive, and otherwise the top of its own glyph for `x`
or `H`, reached through its `cmap` or by name, as its outline is drawn — a
`glyf` header's `yMax`, the top of a CFF, `CFF2` or Type 1 glyph's shape box
(`docs/design/font-metrics.md`, *Glyph boxes*). A height unstated or zero, and
a ratio outside a half to two, scale nothing.

A face lighter than the font asks is **emboldened**. The font asks a stem
`T`, in em: the larger of its `/StemV` over 1000, where positive, finite and
at most 500, and, where the weight it asks — `/FontWeight` from 100 to 900,
else 700 where `FontRequest::bold` reads it bold — exceeds the face's
(`OS/2`'s `usWeightClass` from 100 to 1 000, else 400), `S × weight / face
weight`. The face's stem `S` is a CFF's or a Type 1 program's Private
`StdVW` times its font matrix's `a`, where positive, and otherwise the
leftmost run of ink of its own `l`, else `I`, across the line halfway up its
box, each curve flattened into sixteen lines by de Casteljau's construction
and the crossings summed by the non-zero rule; a face with neither glyph is
not emboldened. Where `T` exceeds `S`, every glyph's outline is offset by
`h = (min(T, 2S) − S) / 2` a side by `tinker_pdf_font::Outline::embolden`:
stem darkening's offset with the vertical amount zero, each point moved by
`h` times the `x` of its edges' outward miter, held at four times the amount
at a spike, so a straight vertical edge moves by exactly `h`, nothing moves
vertically, a counter shrinks as a stem grows, and a contour that would turn
inside out — a counter narrower than `2h` — keeps its points. The ink moves
into the side bearings and the advance box stays, so the pen moves by the
stated width as before. The descriptor's and the face's facts are read once a
font, on its first glyph, and kept with it. The transforms compose in one
order: emboldened in the face's own shape, then the height scale, the fit and
the shear, `x' = (x / a) × w + (y × k) × t`, `y' = y × k` of each emboldened
point, so the slant is the descriptor's over the drawn heights and the
baseline keeps the fitted advance box.

An embedded program is never transformed, a Type 3 font is never
substituted, and a vertical font's glyphs are drawn as the face draws them.
A glyph the switch changes is drawn from its transformed em outline,
unhinted, whatever `RenderOptions::hinting` says; one it leaves is hinted as
before. The transforms are per glyph in glyph space, so a tile draws the
page's glyph (ruling 5). Off, every page draws as before.

**Who turns it on.** The library leaves it off (ruling 23, H-147): a host
asks for it. `tpdf` asks for it, so every command that draws a page draws a
substitute metric-matched — with a provider from `--fonts` and, in a
`bundled-fonts` build, through the faces the build carries with none — and
`--metric-matching off` draws each substitute as its face draws it; a page
`tpdf probe` reopens after rotating or cropping it keeps the setting its
document was opened with. The corpus runner's two face-bearing runs, the
synthetic face and the bundled faces, ask `tpdf probe` for it by name
(`--metric-matching on`), and its run without faces asks nothing.
A save that embeds a provider's faces (`SaveOptions::embed`,
[writing](writing.md)) from a document drawn metric-matched asks for
`SaveOptions::metric_matching`: each drawn glyph a transform reached is
written into the program as the transforms left it — a `glyf` point at the
nearest font unit, a CFF operand at 16.16 — its advance the width the
document states, and a glyph no transform reached as the face has it, so the
rewritten document draws within half a font unit a point of what the
document drew, with the switch off or on. A glyph two codes drew otherwise,
and a cut that would keep as the face has it a composite or `seac` glyph built
of one it rewrites, leave the font, named.

**Writing** (9.9). `DocumentBuilder::add_embedded_font` and `add_cid_font`
embed a TrueType, an `OpenType/CFF` face or a bare CFF program, with widths
taken from the program's own `hmtx` — or, for a bare CFF, from its charstrings
through its `FontMatrix`, which need not be the usual 1/1000. Each gets the
descriptor entry 9.9 Table 126 gives it: `/FontFile2`, `/FontFile3
/Subtype /OpenType`, or `/FontFile3 /Subtype /Type1C` (`/CIDFontType0C` under a
composite font).

A simple font is chosen by the outlines too, as the table's notes have it: a
`/TrueType` font over a `glyf` table, and a `/Type1` font over a CFF, bare or
the `CFF ` table of an `OpenType/CFF` face. A Type 1 font's reader finds a glyph
by the name the charset gives it (9.6.5.2), so a code whose glyph goes by
another name than `WinAnsiEncoding` has for it takes that name in
`/Differences`, and the font then says in `/ToUnicode` what its codes read as
(`a_font_the_writer_embedded_names_its_glyphs_as_its_charset_does`). Under
ISO 19005-1 its descriptor lists the charset's names in `/CharSet` (6.3.5,
`an_archival_font_over_a_cff_lists_its_glyphs_where_the_part_asks`).

Under a composite font the **descendant** is chosen by the outlines, not by
the wrapper: a TrueType program is a CIDFontType2 with `/CIDToGIDMap
/Identity`, and a CFF — bare, or the `CFF ` table of an `OpenType/CFF` face —
is a CIDFontType0, with no `/CIDToGIDMap`, because 9.7.4.1 makes a
CIDFontType0 the CFF-based one and Table 126's note on `/Subtype /OpenType`
admits that wrapper under a CIDFontType2 only when it carries `glyf`
(`a_composite_font_over_a_cff_face_is_subsetted`).

A **CID-keyed** CFF — bare, or in an OpenType wrapper — goes down the
composite path too. 9.7.4.2 reads a CIDFontType0's CID through the program's
charset when the program is CID-keyed, and `/Identity-H` makes the code the
CID, so the code a glyph is written as is **the CID its charset gives it**:
`add_cid_font` reads the charset once (`Cff::cid_for_gid`), and
`PageBuilder::glyphs` and `DocumentBuilder::glyph_run` write each glyph's CID
rather than its index. `/W` and `/ToUnicode` are keyed by that code and
measured at the glyph it selects, and a run's pen advances by the same width,
so the `TJ` adjustments and `/W` still cannot disagree. A glyph past the end of
the font goes out as CID 0, `.notdef`, rather than as its own number, which
the charset may give to a glyph that exists. A charset that is **not
one-to-one** — two glyphs claiming one CID, a glyph after `.notdef` claiming
CID 0, a charset short of the glyph count — is refused whole, because a glyph
whose CID another glyph also claims is one no code reaches
(`a_cid_keyed_cff_in_an_opentype_wrapper_writes_each_glyph_s_cid`,
`a_cid_keyed_program_the_writer_embedded_draws_the_glyph_it_was_given`).

`set_subset_fonts` (on by default) cuts each program down to the glyphs the
pages drew, and **glyph identifiers are never renumbered** — which is what
lets `/Widths`, `/W`, `cmap`, `/CIDToGIDMap` and `/ToUnicode` stay as written.
For TrueType that means `glyf`/`loca` rebuilt with composite closures followed
and a dropped glyph left as a zero-length `loca` entry. For CFF it means the
CharStrings INDEX, both subroutine INDEXes, the Private DICTs and the Top DICT
rebuilt together, with a dropped glyph left as a single `endchar`; the charset,
the encoding, the String INDEX and `FDSelect` are copied through byte for byte,
because nothing moved and re-encoding them would only be a chance to map a
glyph to the wrong name. A `callsubr` operand is recomputed from the new index
and the **new bias** rather than adjusted, since subsetting can move an INDEX
across the 1 240 and 33 900 thresholds. A global subroutine reached from two
Font DICTs is written twice, because the local subroutines it calls are the
caller's. Two shapes have no such rewrite — a `callsubr` whose operand is not
the number written just before it (computed, or left by a caller), and a
subroutine entered in two hint states so that it reads two ways — and for
those the subset is **flattened**: each kept glyph's charstring is what the
reader runs, every call inlined (a call and the number written just before
it as nothing, any other call as `drop`, `return` as nothing), with no
subroutine left. Its stack depths, stem counts, widths and `random`'s draws
are the original's at every token, so a flattened charstring carries the
hints its glyph executed, and the advances are checked beside the outlines.
The subsetter checks its own output: `verify` outlines every
retained glyph in both programs and compares the segments, and a subset that
disagrees is not used.

**What the pages drew** is what the builder's own text calls placed, and what
the operators a caller writes itself show: a page's `PageBuilder::raw`
content, read as the page is pushed; a form's and a tiling pattern's content,
read as each is added; and the procedure of each colour glyph a run drew. They
are read as a reader reads a content stream — `Tf` selects a font resource,
`q` and `Q` save and restore it with the graphics state, `Tj`, `'`, `"` and
`TJ` show their strings' codes in it, and an inline image's data is passed
over to its `EI` — and each code is taken in the encoding the builder writes
its font with: a simple font's code is the character `WinAnsiEncoding` gives
it, or a bullet where that uses it for none (Annex D.2), which `/Widths`
measures too; a composite font's is an `/Identity-H` CID, the glyph its program
gives that CID, which `/W` measures; and the codes of a CJK font the document
names without embedding are the text's characters in UTF-16, whose widths `/W`
states. Content that shows text before it selects a font of its own shows it in
whatever font is current where it is drawn, so then every embedded font keeps
every glyph its codes reach, and every such CJK font measures that text's
characters. All of it is kept by the font and not by its resource name: a name
given to another font stands for that one on the pages begun after, and each
of the two is cut to, and read as, what its own pages draw.

The 9.6.4 six-letter tag is prefixed to `/BaseFont`. A face that is not cut
down is embedded whole — larger and correct (ruling 2) — and
`DocumentBuilder::finish_reporting` returns an `EmbeddedWhole` naming the
resource and one of three `SubsetRefusal` reasons: the font claimed none of the
text drawn with it, the program could not be rebuilt, or the rebuild came out
no smaller than the face. That last one is common: a producer-made subset has
nothing left to remove.

**Rewriting** (9.6.4, 9.9). The paragraph above is the *builder*, which knows
every glyph it placed because it placed them. A rewrite of somebody else's
document knows nothing of the kind, so `tinker_pdf::subset::apply` runs the
same `tinker_pdf_font::subset` over a glyph set the interpreter collects —
pages, form XObjects at any depth, Type 3 glyph procedures and every state of
every annotation `/AP` — and leaves whole, by name, any program it cannot
bound. The encoding needs no repair because glyph identifiers are never
renumbered; only `/BaseFont`, the descendant's `/BaseFont` and the
descriptor's `/FontName` move, each gaining the same 9.6.4 tag, from the same
`subset_tag` this page's builder uses. A Type 1 program, whose glyphs are
named rather than numbered, is cut by `subset_type1` over the glyphs the
Type 1 selection above reaches, its stream stating the subset's three
lengths and a descriptor's `/CharSet` rewritten to the subset's names
([editing](editing.md)) — or, where `SaveOptions::type1` asks, converted by
`type1_to_cff` and cut as a CFF under `/FontFile3 /Subtype /Type1C`, where
every code the pages show reaches the glyph it drew through a CFF program's
route ([writing](writing.md)). A Type 3 font, which has no program, has
the procedures nothing shown runs emptied in place instead, its dictionary
untouched. It is an editing operation and lives with the rest of them: see
[editing](editing.md).

**And it is arranged rather than asked for.** `tinker_pdf::write::save`, the
facade's save door, runs the pass by default — `SaveOptions::fonts` is a
`FontPolicy` whose default is `Subset` — so the common case does not depend on
a caller remembering. `DocumentEditor::save` is `tinker-pdf-cos`'s: it writes
every program through as it arrived, and it carries no font switch **and must
not**: the pass is driven by the interpreter, which sits above that crate, so a
flag there would be one the crate carrying it cannot act on.
[writing](writing.md) argues the boundary; the part that belongs on this page
is what it buys — a redacted document's embedded face does not keep the
removed letters' outlines unless somebody asked it to.

**Missing fonts embedded, when asked** (`docs/design/font-embedding.md`). The
same door embeds, under `SaveOptions::embed`, the face a provider drew a font
with that embeds no program, so the rewritten document draws as that face drew
it with no provider at all: a simple font — Type 1, the standard 14 included,
or TrueType — whose descriptor names no `/FontFile*` stream, the face cut to
the glyphs the pages drew through the renderer's own reading of it, a TrueType
face as `/FontFile2` under `/TrueType` and a CFF one as `/FontFile3 /Type1C`
under `/Type1`, named after the face behind a subset tag, and checked by
reading the font back before it is written. A TrueType face is written in the
symbolic form every part of ISO 19005 admits — no `/Encoding`, and a `cmap`
of one (3,0) subtable mapping `0xF000` plus each drawn code to the glyph it
drew, which `tinker_pdf_font::symbol_cmap` builds and `subset_with` writes in
place of the face's own — so a font drawn by glyph name, Symbol and
ZapfDingbats, is read by the glyph it drew; a CFF face keeps the font's
encoding where its names reach the glyphs drawn, `/Differences` naming any
code they do not; and each gets a `/ToUnicode` stating the text the document
read, and keeps its `/Widths`. A composite font whose descendant names no
program is embedded only under a CID-keyed CFF of its own `/CIDSystemInfo`
collection, other than `Identity`, that states each drawn CID's glyph
through its charset — the first reading a substituted face is drawn by — as
`/FontFile3 /CIDFontType0C` under a new descendant `/CIDFontType0`, its
CMap, `/W` and `/ToUnicode` the document's. A face whose advances differ
from `/Widths` or `/W` is warned of code by code, and the embedded program's
advances set to the dictionary's —
`tinker_pdf_font::subset_with` cuts a face and sets its advances in one call,
`hmtx` for a `glyf` face, widened where a glyph past `numberOfHMetrics` or
the last full entry changes, and a charstring's width operand for a CFF,
replaced where it states one and written where it takes `defaultWidthX`; a
width stated behind a subroutine call declines the cut. A
code the face has no glyph for, a face whose `OS/2` `fsType` forbids embedding
or a subset, a cut whose advances still miss a drawn code's width by more
than ISO 19005's thousandth of an em, a TrueType font with a drawn code that
reads as no text, and a composite font under any other face leave the font
as it was, named;
[writing](writing.md) has the report. `tinker_pdf_font::face_facts` reads what
a face states of itself for the descriptor — its PostScript name (`name` ID 6,
or a CFF's Name INDEX), `fsType`, `sFamilyClass`, box, ascent, descent, cap
and x heights (`OS/2`'s, else the tops of the glyphs `H` and `x`), italic
angle, pitch and a CFF's `StdVW` — in thousandths of an em, and nothing it
does not state.

**A collection is rebuilt as the face it was read as.** `Sfnt::parse` takes a
`ttcf` by its first member, since a PDF embedding a collection has no way to
say which member it means, and `subset` declares `Sfnt::version`, the
directory the tables actually came from, rather than the file's leading tag: a
single flat table directory declaring `ttcf` is one this crate and every other
refuses to read. Nothing in this repository writes a collection, so the corpus
census (`crates/tinker-pdf/tests/cff_subset_census.rs`) is what reaches one.

**WOFF 1.0 and WOFF 2.0** ([W3C REC 2012], [W3C REC 2024]). `woff.rs` unpacks
both to the sfnt inside them; nothing else in the crate knows they exist, and
`Sfnt::parse` is what reads what comes out. The two are not variations on each
other and the code does not pretend they are.

WOFF 1.0 is a **repackaging**: each table zlib-compressed on its own, the
directory recording the original length and the original checksum. Undoing it
is inflate — `tinker-pdf-filters`' own, not a second one — plus a directory
rebuilt in ascending tag order, which §5 requires in as many words. The tables
themselves go back in the **physical order the container recorded**, which is
the only surviving record of the order the original font had them in, and is
the difference between reproducing the producer's file and producing an
equivalent one. `origChecksum` is verified for every table even though §5 puts
that on the producer: it is the one end-to-end integrity check either container
carries, it costs one pass over bytes already in cache, and a face that fails
it is one this engine would rather decline by name. `head` is checksummed with
`checkSumAdjustment` taken as zero, which is the sfnt rule neither WOFF
restates and which every producer follows because it copies the value out of a
real directory.

WOFF 2.0 is a **re-encoding**. One Brotli stream carries every table
concatenated; `glyf` is taken apart into seven substreams and its contours
re-encoded as triplets; `loca` is not stored at all and falls out of the `glyf`
reconstruction; `hmtx` may have had its left side bearings deleted on the
grounds that they equal the glyph bounding boxes. All of that is reversed here,
along with §3.1's two variable-width integer codings — `255UInt16`, whose
encoding is deliberately not unique, and `UIntBase128`, whose two forbidden
spellings are both refused — §4.1's table of 63 known tags, and §4.2's font
collections. §5 says the result "may produce binary results that are different
from the original data", so byte identity is not the property claimed for it.

**Every transform the Recommendation defines is reversed**, against the text
of the Recommendation of 8 August 2024 ([W3C REC 2024]). Clause 5 defines three
transforms: `glyf` version 0 (§5.1, the `overlapSimpleBitmap` included),
`loca` version 0 (§5.3) and `hmtx` version 1 (§5.4). §4.1 makes version 3 the
null transform for `glyf` and `loca` and version 0 the null transform for
everything else. That is the whole of `transform_kind`. Any other pair —
`glyf` 1 or 2, `hmtx` 2 or 3, any version but 0 for any other table — is one
§4.1 answers itself: "If a decoder encounters a table entry that specifies an
unknown transformation version number the entire font MUST be rejected". So
`WoffError::UnknownTransform` is that rejection and not a transform this
build lacks. §5.3's "both glyf and loca tables must either be present in their
transformed format or with null transform applied to both tables" is kept as
well: a transformed `glyf` beside a null-transformed `loca`, whose offsets
index the `glyf` the encoder was handed and not the one §5.1 rebuilds, or
beside no `loca` at all, is refused by name
(`a_transformed_glyf_needs_its_loca_transformed_with_it`).

Both are bounded by a caller-supplied ceiling that is **not advisory**: a WOFF2
directory states its lengths in `UIntBase128`, which reaches 2^32 − 1 in five
bytes, so a forty-byte file can ask for four gigabytes. Metadata and private
data blocks are located and skipped, never parsed — the metadata block is XML,
and reading it would give this crate an opinion about markup that ruling 8 says
it may not have.

[W3C REC 2012]: https://www.w3.org/TR/WOFF/
[W3C REC 2024]: https://www.w3.org/TR/WOFF2/

**Variable fonts** (OpenType 1.9.1; [design](../design/variable-fonts.md)).
`tinker_pdf_font::variation` reads a face's design space.
`DesignSpace::read` takes `fvar`'s axes — tag, minimum, default, maximum,
flags and name — and its named instances, each record read `axisSize` or
`instanceSize` from the last so that a longer record is a compatible
extension, and `avar`'s segment maps, a record out of order ignored and an
axis whose maps lack −1→−1, 0→0 and 1→1 left unmodified, as the `avar`
chapter has it. `DesignSpace::location` turns an `Instance` — a named
instance's index, or user coordinates by axis tag, the last value of a tag
winning and an unknown tag ignored — into a `Location`: one normalised 2.14
coordinate an axis, computed as the overview's 'Coordinate Scales and
Normalization' requires. The user value is clamped to its axis, the default
normalisation and `avar` run in 16.16 with every quotient and product rounded
to the nearest 1/65 536 and a half rounding up, and the result becomes 2.14 by
adding 2 and shifting right by 2. The module is integer throughout
(`#![deny(clippy::float_arithmetic)]`), so the shaper can call it; an `f64`
user value reaches 16.16 through `Fixed::from_f64`, the overview's own
conversion. A face with no `fvar`, or one whose axis count is zero, has no
axes, and every coordinate asked of it is the default. A hostile table is
refused by name (`VariationError`): more than 64 axes, an axis record under
twenty bytes, axes, named instances or a segment map past the table's end, an
instance record too small for its coordinates, an axis whose default lies
outside its range, an `avar` whose axis count is not `fvar`'s, and a version
neither chapter defines.

`variation::tuple` reads the tuple variation store `gvar` and `cvar` share:
each table's peak, embedded or one of `gvar`'s shared tuples, its
intermediate start and end, its private or the store's shared point numbers —
a first byte of zero meaning every item — and its packed deltas, one stream
of zeros, bytes and words. A table's scalar is the product of its axes'
scalars in `fvar`'s order, each a 16.16 value the overview's pseudo-code
gives — one for an axis whose peak is zero or whose region is not valid for
it, zero outside its start and end — and each product rounded as the
normalisation rounds. `variation::cvar::cvt_at` gives a face's `cvt ` values
at a `Location` in 16.16: each FWORD plus every table's scalar times its delta
for that index, an index past the `cvt ` moving nothing; a face with no
`cvar`, or one that does not vary, keeps its values. Every table's deltas are
decoded wherever its scalar is zero too, so a store is refused or read the
same at every location. Refused by name: a header or a table's data past the
store, a shared tuple index past the shared tuples — every index in `cvar`,
which must embed its peaks — a table with no point numbers of its own in a
store with none shared, and point numbers or deltas that end early, run past
their count or add up past 65 535. The varied `cvt ` reaches no page by
itself.

`variation::gvar::Gvar` reads `gvar`: its header, the shared tuples and one
`GlyphVariationData` a glyph by 16-bit halved or 32-bit offsets, a glyph past
the table's count or of size zero being the same outline everywhere.
`glyf::simple_glyph` is the raw-point form a glyph's points are read in —
its contour ends, its flags with `REPEAT` expanded, its absolute coordinates
in font units and its four phantom points after them, which
`glyf::phantom_points` places as the hinting design does: the horizontal
origin at `xMin` less `hmtx`'s left side bearing and the advance width past
it, both at `y = 0`, and the vertical origin at `yMax` plus `vmtx`'s top side
bearing and the advance height below it, both at `x = 0`, or `hhea`'s
ascender and descender where the face has no vertical metrics.
`glyf::components` gives a composite's records in order, the order `gvar`
numbers them in. `Gvar::simple_deltas` sums, for each point and phantom
point, every table's scalar times its delta in 16.16 — a number listed twice
taking both deltas, one past the items moving nothing — and infers the
deltas of the points a table does not list, contour by contour, from the
points' default positions as the `gvar` chapter's 'Inferred deltas for
un-referenced point numbers' does: the same delta where the two nearest
listed points stand at one coordinate and agree, none where they disagree,
the nearer one's outside them, and between them the linear interpolation,
its exact value rounded to 16.16 once and its product with the scalar
rounded; a contour none of whose points is listed, and every phantom point,
moves only where listed. `Gvar::composite_deltas` gives a composite's
components and phantom points their listed deltas, the horizontal phantom
points their X deltas and the vertical ones their Y. `glyf::outline_at` adds
them at a `Location` before the implied midpoints are resolved, through the
same contour reading as `glyf::outline`, so a glyph where nothing moves — the
default location, or no `gvar` — draws exactly what `glyf::outline` draws; a
component placed by an offset is placed at the offset plus its delta, and
one placed by matching points ignores its delta. `glyf::phantom_points_at`
gives the four phantom points there, the advances and side bearings of a
face without `HVAR`: the advance width the horizontal pair's distance and the
advance height the vertical pair's, a composite with a `USE_MY_METRICS`
component taking that component's — the last such one's — and not its own.
`glyf::points_at` gives a glyph's numbered points there, each coordinate
rounded to the whole unit the static instance stores, for the shaper's
`kerx` attachments at an instance (*TrueType*, above).
Every table is decoded at every location and charged, a table times its
points, to an outline's budget of `MAX_GLYPH_DELTA_WORK` (2²²) across every
glyph it draws, so a glyph is refused at every location or at none. Refused
by name: a header or the offset array past the table, a version other than
1, an axis count other than `fvar`'s, shared tuples past the table, a glyph's
offsets decreasing or its data past the table, the tuple store's refusals,
and an outline past its budget; a caller draws a refused glyph at its
default.

`variation::item_store` reads the item variation store — the region list and
its item variation data subtables, rows of 8- and 16-bit deltas or, under
`LONG_WORDS`, 16- and 32-bit ones, a NULL offset and the index 0xFFFF/0xFFFF
meaning no variation — and the delta-set index maps of formats 0 and 1, an
item past the count taking the last entry. `region_scalars` evaluates every
region once at a location, and `delta` sums one row exactly in 16.16, so the
shaper's `GDEF` variations and `CFF2`'s blends read the same store under the
same integers. `variation::metrics` holds its three clients, each at a
`Location`: `Hvar` — the advance through its map or, with none, the glyph id
as the inner index of the first subtable, and the side bearings through
theirs; `Vvar` — the advance height, the side bearings and the vertical
origin `VORG` records; and `Mvar` — a value record by tag, its delta added to
the field `METRIC_FIELDS` names in `OS/2`, `hhea`, `vhea`, `post` or `gasp`,
a tag no record names constant. `Sfnt::left_side_bearing` gives the default
the left side-bearing delta applies to, beside `Sfnt::advance`, and the
vertical deltas apply to `Sfnt::vertical_advance` and `Sfnt::vorg_origin`. Refused by name: a store of another format, a header,
region list, subtable or map past its bytes, 32 768 regions or more, a region
or delta-set index past what it indexes, more long deltas than columns, a map
with no entries or an outer index past sixteen bits, a map of format 1 in
`HVAR` or `VVAR`, which use format 0 only, a table with no store, an `MVAR`
record under eight bytes, and a region list whose axis count is not `fvar`'s.

**CFF2** (OpenType 1.9.1's CFF2 chapter). `Cff2::parse` reads the five-byte
header, the Top DICT that is not in an INDEX, the Global Subr INDEX after it,
the CharStrings and Font DICT INDEXes — INDEXes counting in 32 bits — each
Font DICT's Private DICT, measured from the table, and its local subroutines,
measured from the Private DICT, FDSelect in formats 0, 3 and 4, a table with
none putting every glyph in Font DICT 0, and the variation store behind its
16-bit length. CFF2 DICTs are read by the same tokeniser as CFF's with the
operators running to 24, so that `vsindex`, `blend` and
`VariationStoreOffset` are operators, and a stack of 513. The charstrings run
through `cff.rs`'s one Type 2 machine, parameterised by flavour: no width, no
`endchar` and no `return` — a charstring and a subroutine end where their
data does — no `put`, `get` or arithmetic, and `vsindex` and `blend`; stems
and hint masks count as CFF's do, so `cff_subset.rs`'s count still agrees,
and a CFF charstring runs exactly as before. `Cff2::outline` is the default
instance: every `blend` — `n` defaults, `n·k` deltas and `n`, `k` the region
count of the item variation data the `vsindex` in force selects, the
glyph's own or its Private DICT's — keeps its defaults, and so does
`Cff2::private_dict`'s reading of a Private DICT. A CFF2 program has no
charset, encoding or glyph names. Each distinct Private DICT is read once,
and the distinct ones with the local subroutines each reaches may not read
more bytes than the table holds. Refused by name (`Cff2Error`), where CFF's
reader stops silently: a version other than 2, a header, Top DICT, INDEX or
Private DICT past the table, an INDEX of more than 65 536 entries before its
offsets are read, Private DICTs past that budget, an FDSelect of another
format, cut short, out of order or short of the glyphs, a glyph naming a
Font DICT that is not there, a stack past 513, a `blend` short of its
operands or with a fractional `n`, subroutines nested past ten, the 64 000
operation budget, `vsindex` after a `blend`, twice, without an operand or
past the store's subtables, and `blend` or `vsindex` in a table with no
store.

At an instance, `Cff2::blends_at` gathers the store's region scalars at a
`Location` — the design's 16.16 values — for each item variation data
subtable in its column order, once, and `Cff2::outline_at`, or
`Cff2::outline_with` over blends a caller keeps, draws a glyph through them:
each `blend` adds to its defaults their deltas times the scalars of the
subtable the `vsindex` in force selects, in region order, rounded to 16.16,
so a blended operand is again one a Type 2 charstring can carry; for integer
deltas that is the numeric model's exact sum. `Cff2::private_dict_at` reads
a Private DICT's blends the same way. `Cff2::blends_in` holds the store's
axis count to a design space's, refusing a mismatch by name. At the default
location every scalar is zero, so a face whose regions all peak away from
zero draws there exactly what `Cff2::outline` draws.

**Static instances** (`instance::instantiate`; [design](../design/variable-fonts.md),
'The static instancer'). A variable face at one `Instance` is written as a
face with no variation tables. Each glyph's points are moved by `gvar` there
and rounded to font units, a half rounding up, a composite's offsets
likewise, and every box is recomputed from the points the glyph now holds —
a matched component placed by its points, as the `glyf` chapter places it —
with `loca` short where the new `glyf` fits it and long where it does not;
instructions, contour order, on-curve flags, `OVERLAP_SIMPLE` and a
composite's transforms and program are kept. The advances come from `HVAR`
and `VVAR`, or from the phantom points without them, rounded; each left side
bearing is the glyph's new `xMin` and each top side bearing its third
phantom point less its new `yMax`, and `hhea` and `vhea` take the
long-metric counts and extents these give. Every value `MVAR` varies in
`OS/2`, `hhea`, `vhea`, `post` and `gasp` is rounded and held to its field,
the last `gasp` range keeping 0xFFFF; `usWeightClass` is the `wght` value
rounded into 1 to 1 000, `usWidthClass` the `wdth` value interpolated through
the `OS/2` chapter's table and rounded into 1 to 9, as the `wdth`
registration says, `italicAngle` the `slnt` value, and `xAvgCharWidth`, from
version 3 on, the instance's mean non-zero advance. The `cvar` values are
rounded into `cvt `, and where the face carries hinting — `fpgm`, `prep` or a
glyph's program — an IDEF for `GETVARIATION` at the end of `prep` pushes the
instance's normalised coordinates, `maxp`'s `maxInstructionDefs` and
`maxStackElements` raised to cover it. `head` takes the glyphs' union and the
new `loca`'s format, `VORG` the origins `VVAR` moves, and the directory every
checksum. `fvar`, `avar`, `gvar`, `cvar`, `HVAR`, `VVAR`, `MVAR`, `STAT`,
`DSIG`, `hdmx` and `VDMX` are dropped (`instance::DROPPED`); every other
table — `cmap`, `name`, `fpgm`, `GSUB`, `GPOS` and `GDEF` with their
variation data unapplied, and tables this reader does not know — is copied as
it is. A face that does not vary is returned as it is, unless its outlines are
in `CFF2`, which is written with a `CFF ` table all the same.

A face whose outlines are in `CFF2` becomes a face with a `CFF ` table. Each
glyph's charstring is re-encoded as Type 2 at the instance
(`Cff2::type2_charstring`): run through the one machine with every operator
recorded, its blends resolved and its subroutines inlined — a CFF2
subroutine blends under its caller's `vsindex` — each operator written with
the operands the machine consumed, split where they pass the 48 a Type 2
stack holds at a point where they repeat (a stem operator's continuation
restating its first edge from zero, an implicit `hintmask` stem's overflow
written as `vstemhm` before it, an alternating curve or line operator's
continuation taking the other operator where its axis turns), the width
first against a `nominalWidthX` of zero where it is not zero, and `endchar`
added; stems, hint masks and counter masks are kept with their blended
values for FT-04c. The CFF is name-keyed where the face has one Font DICT
and `post` names every glyph apart, its charset those names, and CID-keyed
otherwise, ROS `Adobe-Identity-0` with each glyph's CID its index and a
format 3 FDSelect; each Private DICT carries its blended values — the zones,
standard stems, snaps, blue scale, shift and fuzz, language group and
expansion factor — and no `Subrs`; `cff_subset.rs`'s INDEX and DICT writers
write it, and it is read back through `Cff` before it is returned, every
glyph held to the outline `Cff2` draws at the instance, its width and its
matrix. Each advance is `HVAR`'s, each left side bearing the glyph's tight
`xMin`, each top side bearing measured from its `VORG` origin as `VVAR` moves
it, or from the origin the default instance gives it where the face has no
`VORG`. `Cff::charstring` gives a glyph's Type 2 bytes, and
`Sfnt::post_names` every glyph's `post` name.

Refused by name (`InstanceError`): bytes that are no sfnt, a named instance
the face does not have, a variation table or one glyph's variation data a
reader refuses, a missing `head` or `maxp`, a point, a difference between two
points, an offset or a box the instance would move past sixteen bits; and for
a CFF2 face a `CFF2` table or a glyph's charstring `Cff2` refuses, an
operand no Type 2 charstring carries, more than 256 Font DICTs or 65 535
glyphs, and a CFF that does not read back to the instance.

**The committed variable faces.** `crates/tinker-pdf-font/tests/variable/`
holds two faces this repository wrote and no outside program made, so that a
test in any crate can embed, draw or set text in a variable face through
`include_bytes!`. `variable-glyf.ttf` has TrueType outlines over `wght`,
`wdth`, `slnt` and `opsz` and seven named instances: an `avar` bending the
weight, `gvar` over simple, composite and empty glyphs — shared and embedded
peaks, an intermediate region, shared and private point numbers, points left
to the inference, a scaled component and a `USE_MY_METRICS` one — `cvar`
over a `cvt `, `HVAR` through an advance map, `VVAR` by glyph id and `MVAR`
over seventeen metrics, with `fpgm`, `prep` and `gasp` beside them.
`variable-cff2.otf` has CFF2 outlines over `wght` and `wdth` and five named
instances: two Font DICTs chosen by an FDSelect, two blend data sets that
glyphs and Private DICTs switch between with `vsindex`, blends in
charstrings, in local and global subroutines and in Private DICTs — one
global subroutine blending under whichever `vsindex` its caller has — stems,
a hint mask and a counter mask, an `rlineto` of fifty operands, more than a
Type 2 charstring holds, `HVAR` by glyph id and `MVAR`. Both cover the space,
the full stop, the colon and `H`, `I` and `O`, and carry `cmap`, `name`,
`OS/2`, `post` and `STAT`. `tests/variable_support/mod.rs` states each table
by table (`glyf_fixture`, `cff2_fixture`); the `glyf` face's `HVAR` and `VVAR`
rows are derived from its phantom points' deltas, so both sources of an
advance give one number. `tests/variable_fixtures.rs`'s ignored writer
writes the faces and `PROVENANCE.tsv`, and the directory is `binary` in
`.gitattributes`, since a rewritten line ending would move every table
offset after it.

## API

Everything reaches callers through the facade (ruling 11). Reading:
`Document::open`, then `Document::with_fonts` (or `OpenOptions::with_fonts`
via `Document::open_with`, which for reflowable formats arrives early enough
to affect pagination) installs a provider; `Page::render` reports
`RenderWarning::UnreadableFont` on `Bitmap::warnings` when glyphs went
undrawn, and `Page::text` — which needs no outlines and consults no provider
— reports `TextWarning::UnknownFont` and `TextWarning::UnmappedCode` on
`TextPage::warnings`. `Document::with_known_faces` hands over faces of another
use: ones whose glyphs say what a page's are, by their outlines, where
`TextOptions::match_outlines` asks
([content-and-text](content-and-text.md)); none is drawn with. A glyph counts as undrawn unless its text is white
space, which no face draws anything of: a code that maps to no text — a
composite font's with no `/ToUnicode` — counts, and `Page::to_svg` counts
the same glyphs. Parse-time CMap leniencies land on
`Document::warnings()` as typed `WarningKind` values when a font is read — by
a page's render or text the first time its content selects the font, so a
font a page names and never uses raises none of them there. Writing:
`DocumentBuilder::add_base_font`, `add_named_font`, `add_embedded_font`,
`add_cid_font`, `set_subset_fonts`, and `PageBuilder::text` or
`PageBuilder::glyphs` (glyphs addressed by index, for a composite font).
`add_embedded_font_at` and `add_cid_font_at` embed a variable face's static
instance at a `FontInstance` — a named instance's index, or
`FontCoordinate`s by axis tag — written by `instance::instantiate`, which is
then the program subset and measured ([creation](creation.md), *Variable
faces*). The registrations without an instance embed a `glyf` face as it is
and a face whose outlines are only in `CFF2` as its default instance, a
`CFF ` face, since no `/FontFile` stream carries a `CFF2` table. A book's or
an HTML document's variable `@font-face` is measured, drawn and embedded at
the instance each run asks for, by `css-fonts-4` §7.2's precedence
([epub](epub.md)).

`tinker-pdf-font`'s parsers each have a counted sibling that returns its
uncounted sibling's answer and the steps it took
([resource exhaustion](../design/resource-exhaustion.md), "The counters"), a
count in the crate's own vocabulary that a caller can add to an operation's
tally: `Sfnt::parse_counted` (a table record read, a record compared) and
`Sfnt::glyph_for_char_counted` (an encoding record weighed and the subtable's
order checked, at a face's first lookup; an entry examined, at each);
`glyf::outline_counted` (a glyph appended, a component read, each contour end,
flag, coordinate and emitted point) and `glyf::outline_at_counted` (those,
each record a composite's numbering reads, and each point delta a glyph's
`gvar` tables decode, a table times its points); `Cff::parse_counted` (each INDEX offset,
charset, encoding and FDSelect entry and Font DICT) and `Cff::outline_counted`
(each operand and operator the Type 2 machine read, its subroutines' included);
`Type1::parse_counted` (each byte of the `eexec` section and of each
charstring decrypted, each byte of the private section walked) and
`Type1::outline_counted` (each operand and operator run, both glyphs of a
`seac` included); `woff::decode_counted` (each directory entry, each byte the
tables decompress to and each byte of the font assembled); and for a CMap,
`cmap::parse_counted` and `parse_embedded_counted` (each token, every CMap of
the chain's), `CMap::decode_codes_counted` (each codespace range a code is
tried against), `CMap::to_unicode_counted` and `CMap::cid_counted` (each
range a lookup examined). `CMap::lookup_steps`, `Cff::name_count` and
`Type1::name_count` say before a lookup is made the most entries it may read
through, for a caller about to make one for every code of a font.

```rust
use std::sync::Arc;
use tinker_pdf::{Document, SimpleFontProvider};

let face = std::fs::read("DejaVuSans.ttf")?;
let doc = Document::open(bytes)?
    .with_fonts(Arc::new(SimpleFontProvider::new(face)));
// A document that embeds nothing now draws text; without the provider it
// would extract perfectly and render none of it, reporting UnreadableFont.
```

## Listing what a document carries

`Document::fonts()` answers "which faces is this file made of" without
rendering anything. Each `DocumentFont` carries the `/Subtype` family
(`FontKind`), `/BaseFont` exactly as the file spelled it, that name with
9.6.4's subset tag stripped, the tag itself, whether a program is embedded and
under which `/FontFile*` key (`ProgramKey`), and the resource names the font
answered to. A font a scope's graphics state names by reference (8.4.5's
`/Font [font size]`) is listed too, since an interpreter binds it as `Tf`
binds a name; its resource names are the ones `/Font` gives it, none for a
font only a state names. `tpdf fonts <file>` prints that list; `tpdf fonts <file> --out
DIR` additionally writes each embedded program out, naming each file from the
program's own first bytes rather than from the descriptor key, since
`/FontFile3` holds a bare CFF or an OpenType wrapper and the listing does not
read the stream's `/Subtype` to tell them apart.

**The bytes are lazy and the listing is not a parse.** `DocumentFont` holds
the *address* of the program; `program_bytes()` decodes the stream, and
nothing else does. The listing reads `/Subtype`, `/BaseFont` and the
descriptor and never a CMap — which is what keeps it cheap, and also what
keeps it a *read*: `cos::font::read` absorbs its leniencies into the
document's warnings, so a listing built on it would make `warnings()` depend
on whether anyone had asked for the fonts first. A test asserts the warning
count is unchanged across a call.

Each face appears once however many pages and resource names reach it, and a
composite font is one entry rather than two: 9.7.4 makes the descendant
CIDFont part of the Type 0 font, so listing both would report every CJK face
twice. Reachability is the pages' `/Resources` plus every scope their content
can enter — form XObjects (8.10.1), tiling patterns (8.7.3), Type 3 glyph
procedures (9.6.5), every state of every annotation appearance (12.5.5) — and
the form's `/DR` (12.7.3.3).

**`/DR` is part of reachability.** A variable-text field's `/DA` names its font
in `/DR`, which no page has to mention: in
`verapdf/Isartor test files/PDFA-1b/6.9 Interactive Forms/isartor-6-9-t01-fail-a.pdf`
the page's whole `/Resources` is a `/ProcSet`, and the one embedded face in
the file is reachable only that way.

### The corpus census

`crates/tinker-pdf/tests/annotation_census.rs`'s font half, `#[ignore]`d and
run with `-- --ignored --nocapture`, lists the fonts of every fetched corpus
file. A file that names `/FontFile` somewhere in its raw bytes and yields no
embedded program is printed by name rather than asserted about, because the
bytes can be in an unreferenced object, on a page outside the tree, or in a
descriptor key whose value is not a stream — the byte scan is a hint, not a
claim.

A `/FontFile3` that resolves to nothing — `null` written as the descriptor's
value outright, or an object that is itself `null` — is not an embedded
program. veraPDF's font-embedding fixtures state the expectation in their
outlines, and it is ours: `6-2-11-4-1-t01-fail-a.pdf` says *"Type1 font that
is used for rendering is not embedded"*, `6-2-10-4-1-t01-pass-a.pdf` says the
same with *"the text rendering mode is 3"* after it, and `is_embedded()`
answers `false` for the face in both.

## Measuring a font

`FontMetrics` measures a font program ([design](../design/font-metrics.md)).
`FontMetrics::from_bytes` takes an sfnt (a collection's first face), a WOFF or
WOFF 2.0 container's face, a Type 42 program's face, a bare CFF or a Type 1
program, recognised in that order; `FontMetrics::from_collection` takes a
collection's face by its index; `DocumentFont::metrics` measures the program a
document embeds. Each refusal is a `FontMetricsError`: `NotAFont` for bytes no
reader takes, `Container` for a container that does not decode within the
16 MiB the EPUB reader holds a book's faces to, `NoSuchFace` with the count of
faces there are, `NotEmbedded` for a font the document embeds no program for
and `Undecodable` for a program stream that does not decode.

Each glyph answers in the face's own units (`units_per_em`): `advance`,
`hmtx`'s or the charstring's width, and `glyph_box`, a `glyf` header as
written with its corners ordered, or for a CFF, `CFF2` or Type 1 glyph the
smallest rectangle enclosing the shape its charstring draws (9.2.4) — a
curve's extremes in it and its control points not — and a glyph that draws
nothing bounded at its origin. The font answers `format`, `glyph_count`,
`font_box` (`head`'s, the Top DICT's `FontBBox`, the Type 1 `/FontBBox`) and
`flags`, 9.8.2's flags each from the table that states it: FixedPitch,
Serif, Symbolic, Script, Nonsymbolic, Italic and ForceBold from `post`,
`OS/2`, `head`, the Private DICT and the font dictionary, and AllCap and
SmallCap, which no table states, clear. Each `_at` answer is the same in text
space at a size: font units times the glyph's scale — one over the units per
em, or a CFF's or Type 1 program's font matrix `a`, a CID-keyed CFF's glyph
taking its Font DICT's — times the size.

`glyph_for_char`, `has_glyph` and `code_points` read an sfnt's text `cmap`
subtable as the text lookup reads it, and a name-keyed program's glyph names:
a name of Table D.2's Standard Latin set, D.5's Symbol set or D.6's
ZapfDingbats set, or the Glyph List's `uniXXXX` and `uXXXX` to `uXXXXXX`
forms, a suffix from the first period dropped and a ligature's name standing
for no character; a CID-keyed CFF maps none. D.2's 229 names are transcribed
into the module with their characters, since the base encodings name codes,
not characters, and `minus` is in none a font names. `glyph_name` and
`glyph_for_name` answer
names both ways — `post`'s, the charset's or the `/CharStrings` keys, a name
answering the lowest glyph it is given to — and `text_length` a text's
unshaped length: each character's glyph, the face's `.notdef` where it has
none, its advance times its scale summed left to right, times the size, with
no ligature, kerning or reordering.

**Measuring reports nothing.** A `FontMetrics` holds no document, and
`DocumentFont::metrics` decodes the stream through
`CosDocument::stream_decoded_unrecorded`, so `Document::warnings()` answers
the same whether a font was measured or not, and a render after the
measurement reports what it would have reported without it.

**What is read when.** The names, the character map, the font's box and its
flags are read with the bytes, in work linear in the program; advances and
boxes are read 256 glyphs at a time, at the first question about one of them,
and kept, and a clone shares what has been read. Every offset and count a
program states is bounded where `tinker-pdf-font` reads it.

## Describing a face

A host that chooses among faces of its own — a provider of the system's fonts
(`docs/design/system-fonts.md`) — describes each through the facade, bytes in
and values out, never a path. `describe_faces` gives a `FaceDescription` for
each face the bytes hold: the one face of an sfnt, each member of a TrueType
or OpenType collection in header order, at most `MAX_DESCRIBED_FACES` (256)
of them, and a WOFF or WOFF 2.0 container's after it is unpacked within the
16 MiB the font measurement API holds one to. Each carries its member's
index; its family and subfamily, the typographic ones (`name` IDs 16 and 17)
where the face has them and IDs 1 and 2 otherwise; its full and PostScript
names (IDs 4 and 6); `OS/2`'s `usWeightClass`, PANOSE, `sFamilyClass`,
code-page ranges (version 1 and up) and Unicode ranges; whether it is italic,
by `OS/2`'s `fsSelection` bit 0, or by `head`'s `macStyle` bit 1 where the
face has no `OS/2` at all; whether it is fixed pitch, by `post`'s
`isFixedPitch` or a PANOSE of the Latin Text family whose proportion is
Monospaced; and the characters it draws, as ranges (`FaceDescription::draws`
asks one): those its `cmap` maps to a glyph other than `.notdef` whose outline
in `glyf`, `CFF ` or `CFF2` is not empty, each glyph's outline read once, so a
blank glyph's character, and one drawn only by `sbix` or `CBDT`, is not among
them. A name is `Sfnt::name`'s: of the records naming the ID, a Windows
Unicode record in US English first, then one in another language, then a
Unicode-platform record, then an ASCII Macintosh Roman record in English, the
first whose string decodes and is not empty. A table that is absent, or cut
before a field, gives `None` for what it holds — `macStyle` is not read in
the place of an `OS/2` cut short — and a member whose table directory does
not read is not described; bytes that are no font describe nothing.
`face_of_member` writes member `n` out as a face of its own, as
`Sfnt::write_face` writes one: a directory declaring the member's own
`sfntVersion`, and each table the member names, once, in tag order, byte for
byte but for `head`'s `checkSumAdjustment`, computed again for the lone face,
the `head` chapter having a collection's member's ignored — so a reader that
takes a collection's first member, as `Sfnt::parse` does for a document's
embedded collection, reads the member chosen. A member past the file's, or
one of whose tables runs past the bytes, is written as nothing.

## System fonts

`tools/sysfonts`, the crate `tinker-pdf-sysfonts`, is a host's: outside the
engine crates and on the facade alone (ruling 11, H-24; `xtask`'s `TOOLS`
holds it there), published beside the engine's crates and after the facade
([design](../design/system-fonts.md)). It holds a pure policy and the
provider that answers through it; the engine itself still reads no font
directory.

*The policy.* `policy` is pure — no file, clock or environment is read — and
answers which of a host's described faces a font a document does not embed is
drawn with, or none: `policy::resolve` takes a `Query` — a request's name, its
bold, italic, serif, fixed-pitch and symbolic flags, a composite font's
character collection, its PANOSE and family class, whether it is composite,
and the scripts its text covers by ISO 15924 code, whether that text holds
emoji and the characters it names, `Query::of` reading every one from a
`FontRequest` — and the faces as `describe_faces` describes them, and answers
an index into them.

*The name.* `policy::normalise` drops a subset prefix, six capitals and `+`;
reads a style after a comma (`,Bold`, `,Italic`, `,BoldItalic`, `,Regular`);
drops a vendor suffix, `PSMT`, `MT` or `PS`, where it ends the name or the
part before a hyphen; and reads a style after the last hyphen — a weight from
`Thin` to `Black`, `Regular` or `Roman`, `Italic` or `Oblique`, or a weight
then a slope — a part that is no style staying in the name. What remains is
compared with each face's family, full name and PostScript name with spaces,
hyphens and underscores removed and ASCII case folded; the flags set the
weight and the slope where the name states none.

*The order of evidence.* The first step that yields a face answers, and a step
yields only faces that draw every character the query names, where it names
any, and never a face that draws no character at all — a colour emoji face
whose glyphs have no outlines, or one whose tables do not read — which would
draw nothing whatever it was asked for. Step 1 takes the family the name
names, and in it the face whose weight and slope are the query's, else the
nearest weight of its slope, else the family's regular face. Step 2 takes a
composite font in one of the registry's five collections — `Adobe-Japan1`,
`-GB1`, `-CNS1`, `-Korea1` and `-KR` — to its region's default families for
the serif flag, in the design's table's order, and then to the face its
code-page bits name the region of (17 Japan, 18 Simplified Chinese, 20
Traditional Chinese, 19 and 21 Korea) that is likest. Step 3 walks each
script's chain, `Noto Sans` and `Noto Serif` of the script and then each
system's own families, then the emoji chain — `Noto Emoji`, `Segoe UI Emoji`,
`Segoe UI Symbol`, `DejaVu Sans` — and then takes the likest face that draws
every character named, one that is not ornamental, script or symbol before
one that is. The chains of the Latin, Greek and Cyrillic alphabets are walked
only for a query that states no style — no serif or fixed-pitch flag and no
PANOSE that classifies: every text face is made for those alphabets, so their
chains are a default order rather than a face made for the script, and a
stated style chooses among the faces that draw the text by likeness, so that a
serif or monospaced font that is not installed is drawn with a serif or
monospaced face (ruling 23's answer to FT-13.6). Step 4 ranks every face but
ornamental, script and symbol ones (`sFamilyClass` 9, 10 and 12) by PANOSE
distance where the query has one — each digit that differs counting one, the
family kind, serif style, weight and proportion two, and a digit of 0 or 1
differing from none — and otherwise by `sFamilyClass` against the serif flag,
classes 1 to 5 and 7 serif and 8 sans serif; then by fixed pitch, weight and
slope. A PANOSE whose family kind is 0 or 1 (*any*, *no fit*) classifies
nothing, since the other nine digits mean what the kind says they mean, as the
zeros of a face that classifies nothing do: a query's is ranked by
`sFamilyClass`, and a face's, or a face with no PANOSE, is past every face whose
PANOSE classifies it. A tie goes to the face whose family sorts first, then to
the face first in the slice. A symbolic simple font is answered by step 1 alone;
a composite font in a registry collection only with a face of its region, by
steps 1 and 2; one in any other collection, or one that names none, only where
the query names its characters, by steps 1, 3 and 4, since its `/ToUnicode` is
then the engine's one route and a CID is never read as a glyph index (ruling 23,
FT-01.3); and a query no step answers is declined, which leaves the page
reporting `UnreadableFont` as it would with no provider
(`tools/sysfonts/tests/policy_table.rs`'s `every_name_resolves_to_its_face`,
over faces written as `describe_faces` hands them back).

*The provider.* `SystemFontProvider::new(roots)` searches the roots a caller
names, or, given none, the running system's font directories
(`provider::system_directories`): on Windows `%SystemRoot%\Fonts`
(`C:\Windows\Fonts` where the variable is unset) and
`%LOCALAPPDATA%\Microsoft\Windows\Fonts`; on macOS `/System/Library/Fonts`,
`/Library/Fonts` and `~/Library/Fonts`; on Linux and the other freedesktop
systems `$XDG_DATA_HOME/fonts` (`~/.local/share/fonts` where unset),
`~/.fonts` and `fonts` under each of `$XDG_DATA_DIRS` (`/usr/local/share` and
`/usr/share` where unset), a variable set to nothing taken as unset and an XDG
directory that is not absolute passed over; on Android `/system/fonts`; and
on any other system, `wasm32-wasip1` among them, none. It implements
`FontProvider`, so it is installed as any host's provider is, and a
`bundled-fonts` build asks its own faces after it. Nothing is read at
construction: the first request searches every directory and describes every
face of every file whose extension is `.ttf`, `.otf`, `.ttc`, `.otc`, `.woff`
or `.woff2`, in any case, once, behind a lock; a chosen face's bytes are read
when it is first chosen and kept — a collection's member, or the face a WOFF
container holds, written out as a face of its own through `face_of_member` —
and each distinct query's answer is kept beside them, so a request made on
every page reads one file once. A face installed after the first request is
not seen until a new provider is made. The search follows a symbolic link,
reads a directory or file it reaches twice by its canonical path once, takes
each directory's entries in the order of their names, and is bounded
(ruling 1): directories `MAX_DEPTH`, eight, below a root; `MAX_FILES`,
65 536, font files, the search ending at the first past them; `MAX_FILE_BYTES`,
256 MiB, a file. The faces are handed to the policy ordered by family as
names are compared, then by path, then by member, so a tie breaks alike on
every run. `skipped()` names each file or directory passed over and why
(`SkipReason`): one that will not read, a file past a bound, a directory past
the depth, a file that describes no face, and one whose faces draw no
character; a root the caller named that does not exist is named, one of the
system's directories that does not exist is not. A face whose file no
longer holds it when it is first chosen is dropped, its file named, and the
request answered again without it. `answer(query)` takes a whole `Query`;
`substitute` answers what a `FontRequest` says, through `Query::of`, so a
document's own font reaches the policy with its collection, its scripts,
emoji and characters and its PANOSE
(`tools/sysfonts/tests/provider.rs`'s
`a_root_of_faces_answers_as_the_policy_table_does`, over a root holding the
table's faces as files — lone faces in nested directories, a collection, a
WOFF container — beside damaged files it names,
`a_face_gone_from_its_file_is_passed_over_and_named`, and
`a_document_font_resolves_through_its_collection_script_and_panose`, pages
whose fonts embed nothing drawn with the faces their collection, script,
PANOSE or flags find, and an `Identity` font with no `/ToUnicode` declined).

*The CLI.* `tpdf --fonts system` installs the provider over the system's
directories, beside `--fonts PATH`, a face or a directory of faces matched
by name, and `--fonts bundled`; the word is no path (`tpdf`'s
`fonts_system_is_a_provider_not_a_path`), and nothing is read until a
document asks for a face.

*The bindings.* The C ABI's `tpdf_document_use_system_fonts` installs the
provider on a document over the roots its caller names, each crossing as its
UTF-8 bytes and a length, or over the system's directories given none; Python,
.NET, Go, Ruby and Java project it beside `set_fonts`, and the JavaScript
binding, whose target has no font directory (NG-08), does not
([bindings](bindings.md); `crates/tinker-pdf-ffi/tests/system_fonts.rs`'s
`a_document_can_use_system_fonts`, over a temporary root).

## What the missing faces cost

This engine bundles no font programs by default, so a document that names
Helvetica and embeds nothing extracts its text perfectly and draws none of it.
The corpus run keeps that policy's cost apart from the engine's own defects
with three bars, in three files, and `corpus-run` refuses to compare any of
them against another: `corpus/ratchet.json` with no faces;
`corpus/ratchet-fonts.json` with the face `cargo xtask synth-face` writes,
whose every glyph from 32 up is a filled box, so it answers *was a face
available* and nothing else; and `corpus/ratchet-bundled.json` with the
bundled faces. The synthetic face exists so the measurement can be reproduced
anywhere: no licence, no download, the same bytes on every machine, and no
dependence on the fonts a machine happens to have installed.

The bundled bar counts a symbolic font the engine could not read — an
embedded face with `/Flags` bit 3 set — as undrawn, where the synthetic face
answers it with squares. That is the bundled set being right: it declines a
symbolic font rather than drawing letters in its place. Neither bar says the
text was *set* correctly; both say whether a glyph was drawn at all.

The metamorphic relations that rewrite a document reopen the rewritten copy
with the same provider: a comparison between two renders is only a comparison
if both are made under the same conditions.

9.6.2.2 requires the base 14 to be available, so without a face a conforming
file that names one and embeds nothing cannot be drawn — a conformance gap
rather than only a policy. The `bundled-fonts` feature below is the answer.

## The bundled faces

`bundled-fonts`, **off by default**, embeds the twelve Liberation faces —
Sans, Serif and Mono, four styles each. They are metric-compatible with Arial,
Times New Roman and Courier New, which are in turn what every reader
substitutes for Helvetica, Times and Courier, so the advance widths match what
the document's own `/Widths` array already says. That is twelve of the standard
14; Symbol and ZapfDingbats are the other two and are declined rather than
approximated.

They stay declined because **no face carries their glyphs and metrics under a
licence `deny.toml` admits**. The gate allows OFL-1.1 and the permissive
licences, and the faces built to stand in for these two — URW's Standard
Symbols PS and D050000L, from the base-35 set Ghostscript ships — are
AGPL-3.0 with a font exception. Liberation, the OFL
family that answers the other twelve, has neither repertoire. A text face is
not a fallback either: it puts letters where the document meant arrows and
check marks. A host holding a face it may use supplies it through
`FontProvider`, which answers before the bundled set does.

```toml
tinker-pdf = { version = "0.0.1", features = ["bundled-fonts"] }
```

Three things about the shape of it:

- **The bundled set is asked last.** A host provider is consulted first and the
  bundled faces answer only what it declines — per *request*, not per document,
  so a host with a face for the body text and none for the monospaced code
  sample gets both right. Turning the feature on can therefore only add
  answers; it cannot take one away.
- **Symbolic fonts are declined by name as well as by flag.** A base-14 font
  dictionary carries no `/FontDescriptor`, so `/Flags` is zero and the symbolic
  bit is absent for exactly the two faces that need it. Without the name check
  a `/BaseFont /Symbol` page would render its text as Latin letters — legible,
  plausible and wrong.
- **The family comes from the name before the flags**, for the same reason:
  producers set the serif bit wrongly all the time, and a document that embeds
  nothing names `Helvetica`, `Times-Roman` or `Courier` exactly. The names nest
  — `sans-serif` contains `serif`, `DejaVu Sans Mono` contains `sans` — so the
  narrowest claim is tested first, and each of those sentences is a test.

Off by default because a desktop application, a server with a font package or a
web page with a face already loaded all have better faces than these and a way
to hand them over, and none of them should carry ours. `FontProvider` remains
the seam either way. Provenance and the OFL text are in
[THIRDPARTY.md](../../THIRDPARTY.md).

**The CJK faces.** `cjk-fonts`, off by default too and turned on by
`bundled-fonts`, carries four more: Source Han Sans Regular, one face a
region ([design/fallback-faces.md](../design/fallback-faces.md)) — JP for
Adobe-Japan1, CN for Adobe-GB1, TW for Adobe-CNS1, and KR for Adobe-Korea1
and Adobe-KR (`tinker_pdf_font::bundled::Region::of`). Each is stored as
WOFF2, the reference encoder's, as the only data of a crate of its own,
`tinker-pdf-font-cjk-jp`, `-cn`, `-tw` and `-kr`, because together they pass
crates.io's package ceiling, and each is made ready once a process: decoded
through `woff.rs` on its region's first request and shared after
(`tinker_pdf_font::bundled::cjk_face`). Every table a file unpacks to is the
published face's but the three WOFF2 §5 changes, and the faces keep the name
their licence reserves.

**The fallback faces.** Seven features, off by default and turned on by
none but `fallback-fonts`, which turns on all seven — `bundled-fonts` turns
on none of them — each carry one group of the Noto faces the fallback lookup
below draws a character with ([design/fallback-faces.md](../design/fallback-faces.md),
"The candidates" and "The class groups"):

| Feature | The faces it carries |
| --- | --- |
| `fallback-scripts` | a face for each of UAX #31's Recommended Scripts but `Common`, `Inherited` and the CJK scripts |
| `fallback-scripts-limited` | a face for each of its Limited Use Scripts but Bopomofo |
| `fallback-scripts-historic` | a face for each of its Excluded Scripts that an admitted face covers |
| `fallback-emoji` | Noto Emoji, a monochrome outline face |
| `fallback-math` | Noto Sans Math, the mathematics candidate FT-02.2's census chose |
| `fallback-music` | Noto Music and Noto Znamenny Musical Notation |
| `fallback-symbols` | Noto Sans Symbols, Symbols 2, Mayan Numerals, Indic Siyaq Numbers and Ottoman Siyaq |

Each group's faces are the census's, each group's bytes are its `group` row
(`fallback_coverage.tsv`), and each group is the only data of a crate of its
own, `tinker-pdf-font-fallback-scripts` and its six siblings, so a build
carries a group whole or not at all, each an opt-in profile's data (ruling
19). Each face is stored as WOFF2, the reference encoder's, and made ready once a
process: decoded through `woff.rs` on the face's first request and shared
after (`tinker_pdf_font::bundled::fallback_face`, asked by the family the
lookup names; `fallback_faces` lists the faces a build carries). Every table
a file unpacks to is the published face's — `glyf` and `loca` by every glyph
they give, since WOFF2 §5.1 rebuilds them — but `head`'s flags and
`checkSumAdjustment`, the two WOFF2 §5 changes the files show, and no face
names a reserved font name. The facade forwards all eight features.
`fallback.rs`'s `carried` is the one table of the faces a build carries that
both paths ask: every face of the groups its features turn on, in
`fallback_faces`' order, then FT-01's four region faces where `cjk-fonts` is
on, each made ready and its `cmap` read into ranges of the scalar values it
maps to a glyph other than glyph 0 once a process, on the first question
about it, so a question after is a search of those ranges; a face the build
does not carry covers nothing. The paths ask it in a build that carries a
fallback group or FT-01's region faces: a `bundled-fonts` build, which
carries the region faces and no group, draws the CJK scripts from them
(ruling 23).

**The producing path** (`epub/paint.rs`, for a book, a Markdown document and
an HTML document alike) asks the lookup for a character no face of the
book's own and no Liberation stand-in covers, with the run it is shaped in
and the run's content language — the `lang` or `xml:lang` layout carries
into its computed style and from there into `metrics::FontRequest::language`
and the run, so that the face it is measured in is the face it is drawn in.
The face is one of the book's face set past its own faces and their
instances (`FaceSet::fallback_face`): made a face of the set the first time
a run is drawn in it, shaped and measured in it as a face of the book's own
is, embedded as a composite font under `/Identity-H` beside them, and
written under a resource named for its slot in the table, `Bz` and the
slot. `Fonts::uncovered` counts what no face the build carries covers, and
a stretch drawn in a standard face is asked again of the standard faces
alone, since the lookup gave its run nothing. A base and the marks after
it are matched as one, by `css-fonts-4` §5.4's cluster matching
([design/fallback-faces.md](../design/fallback-faces.md), "A base and its
marks"): the base's face keeps the cluster where it draws all of it, or the
one character canonically equivalent to it, which a standard face draws and
states as the cluster typed in an `/ActualText` span; else the first face of
the lookup's order that draws all of it takes it; else the longest stretch
from the base a face draws stays together and each mark after it is matched
alone. A default-ignorable character no family draws rides on the face of
the character before it. A shaped run reads as the page draws it, each
cluster's glyphs giving back the text typed
([design/shaping.md](../design/shaping.md)), and a line holding
one that no drawing reads right states each run's text, or the whole line's
([epub](epub.md), "Each line is read back"). `fallback_faces.rs` holds it: a
Markdown page per script and per class group draws no `.notdef` and reports
nothing, and Han is drawn in the face its language selects.

**The reading path** (`resources.rs`, `PageResources::fallback_outline`) asks
the lookup for a glyph of an unembedded font that no font-level substitute
draws — where the host's provider and the bundled faces give the font none, or
give one the glyph's code reaches nothing in (`substitute_choice` reports it).
A non-symbolic simple font's code reaches nothing in a face that lacks the
character it stands for where a face the build carries draws that character or
its script is reported: read as the code itself, the face would draw another
character's glyph, Liberation's `A` for an Arabic letter a `/Differences`
names at code 65 (`substitute_glyph_by_cmap`). The lookup is asked with the
character the code stands for — `/ToUnicode`'s, the encoding's, or the one a
composite font's collection gives its CID (9.10.2) — and the font's character
collection. It draws a glyph at a time at the producer's position, so the
character is its own run: a `Common` or `Inherited` character asks the Latin
face and then the symbol faces. Where a face the build carries covers the
character, a script the reading path draws unshaped is drawn from that face,
its outline over the em; a script it reports
([design/fallback-faces.md](../design/fallback-faces.md), "The reading path,
drawn and reported") is not drawn from it, the glyph is the font's `.notdef`
as an unreached glyph's is, and the page reports
`RenderWarning::ScriptNotDrawn` with the font's resource name and the script's
ISO 15924 code, once a render for each font and script, in the order of the
font and the script. An embedded font's missing glyph is its own: the lookup
is not asked. `substitute_fonts.rs` holds it.

**A text shown in the place of another** on a page that is edited
([editing](editing.md), "Placeholders") asks the lookup for what neither its run's
font nor a face its caller handed over shows, with the page's language there and
that font's character collection; the face is embedded as the glyphs shown.
`placeholder_faces.rs` holds it.

**The fallback lookup** (`fallback.rs`,
[design/fallback-faces.md](../design/fallback-faces.md), "The lookup") takes a
character of a run and the language tag or character collection its caller
has, and answers the face to draw it with from the faces a build carries
(`FaceTable`), or none:
1. an emoji presentation character, a pictograph only with U+FE0F and never
   with U+FE0E, the emoji face;
2. Han, the kana, Hangul and Bopomofo, FT-01's region faces, narrowed by the
   language tag (`ja`, `ko`, and `zh` by its `Hant` or `Hans` script subtag,
   else its `TW`, `HK` or `MO` region), else by the collection as
   `Region::of` reads it, else in Han's order of coverage; the kana, Hangul
   and Bopomofo their own region first;
3. its script's face, from the design's three tables of 157 scripts, a
   `Common` or `Inherited` character taking its run's script;
4. `Math` the mathematics face;
5. `Sm`, `So` and `Common`'s `No`, the symbol faces in their fixed order;
6. a `Common` or `Inherited` character no face before covers, the Latin face
   and then the symbol faces in their order — punctuation, spaces and
   combining marks whose shapes no script's face owns, the musical
   notations' combining marks, `Common` and `Inherited` and no symbol, among
   them.

The classes are `tinker-pdf-unicode`'s tables, compiled from its vendored
`emoji-data.txt`, `DerivedCoreProperties.txt` and
`DerivedGeneralCategory.txt` (`every_fallback_class_is_its_files`), and a
character's script is the shape crate's `Scripts.txt` table.

`BundledFonts` answers an unembedded composite font of those collections
with its region's face, after the host's provider and before the Latin
families, whatever the font's name or its descriptor's symbolic flag says: a
CJK font's descriptor says it is symbolic, and its name is often a Latin
family's. A Latin face is never the answer to such a request — its CIDs stand
for characters no Liberation face has — and the face is read by character,
through the collection's inverted CMaps, as a host's face is, so a CID its
characters do not reach still draws `.notdef` and reports. A build with
`cjk-fonts` and without `bundled-fonts`, the wasm CJK profile, answers the CJK
requests alone. A composite font of `Adobe-Identity`, or of any other
collection, is not a CJK request, and the Latin families read it by its name
and flags as before.

**A face of the box characters is made, not carried.** What U+2500 to U+259F draw holds
together only where it meets: a line that leaves one character's cell goes on in the
next one's, along the line of text and down to the one below. So a glyph of theirs is as
wide as the text's characters are and as high as its lines are apart, which a face drawn
beforehand cannot be. `tinker_pdf_font::box_drawing::face(Cell { width, ascent, descent
})` draws all 160 to such a cell, each from the light, heavy and double lines, the arcs,
the diagonals, the parts of a block and the shades that its name in Unicode says, and
hands back a TrueType program of nothing else. A plain text asks for it
([opening](opening.md)), in every build.

## Shaping, and what it is allowed to claim

`crates/tinker-pdf-shape` is a leaf crate: face bytes and text in, positioned
glyph runs out, in integer font design units, with no PDF or CSS vocabulary on
its API. Nothing in `tinker-pdf-render` calls it and nothing ever will — see
the first row of "Refused by name" below. Its design is
[design/shaping.md](../design/shaping.md).

What it does:

- **OpenType Layout.** `GDEF`, `GSUB` types 1–8 and `GPOS` types 1–9,
  coverage and class definitions, extension and chaining-context lookups.
- **`JSTF`, read** (`jstf::Jstf`, carried as `Layout::jstf`): its scripts,
  each script's extender glyphs and its default and per-language systems,
  each system's priorities in order, each priority's eight modification
  lists — the `GSUB` and `GPOS` lookups to enable and to disable, for
  shrinkage and for extension — and its two `JstfMax` tables of `GPOS`-form
  lookups, read by the `GPOS` lookup reader over their own bytes. Every
  structure is a view: a NULL offset is an absent table, and an offset or a
  count past the table, or a major version other than 1, answers `None`.
- **The justify call** (`Shaper::justify`, answering `Justified`): a shaped
  run and a width in font units, positive to extend it and negative to
  shrink it, in; the run its face's `JSTF` justifies, how much it took —
  never past the width — and which priority took it, out. The run's
  language system is its script's — the tag its `GSUB` resolves to, its
  `GPOS`'s where it has no `GSUB` — and its language's or the default. Each
  priority stands alone and re-shapes the run from its text once, its
  modification lists made to the plan lookup by lookup: its disabled
  lookups out of every stage, its enabled ones the plan runs nowhere added
  to the last substitution stage and to positioning, in lookup-list order.
  Its `JstfMax` lookups then run over the re-shaped run before its
  attachments are resolved, so a mark stays on a base they widen, each
  value at its full value and its delta at the run's instance, and where
  that is more than the width left each glyph's adjustment is scaled to it
  in integers, the units the rounding loses given one at a time to the
  adjusted glyphs in logical order. A priority whose lookup changes alone
  pass the width is not taken; the first that meets it ends the search;
  with none, the one that took the most, the earlier on a tie. At most
  `Limits::max_jstf_priorities` (64) priorities are tried a call. **Kashida**
  then takes what the priorities left of a positive width, in a run that
  joins (`Justified::inserted` counts it): extender glyphs — the run's
  script's `JSTF` `ExtenderGlyph`s, the longest that fits first, or the
  face's tatweel — inserted at each word's best join by the design's
  ranking, from W3C's *Text Layout Requirements for the Arabic Script* and
  Elyaakoubi and Lazrek's statement of the calligraphic rules: never in a word of two letters or after a
  letter of Beh's skeleton (`Joining_Group` `BEH`, `NOON`, `YEH`) before one
  of `AIN`, `SEEN`, `SAD`, `FEH`, `QAF` or `KAF`, Beh's skeleton before `TAH`
  first, a word of four letters before one of three, the join after a word's
  second letter first, and the word nearest the run's end. One elongation a
  word, each up to an em, the next word only once the one before is full;
  no join inside a ligature's glyph or one `curs` made; the glyphs after
  every glyph of the first letter's cluster, its marks included, each with
  its advance and no offset, marked inserted and carrying the cluster of the
  glyph before it, under `Limits::max_glyphs`. A face with no `JSTF`, or none
  for the run's script, and no extender, a run that does not join, a width
  of zero and a run upright in a column come back unchanged, and a run shaped
  through Graphite passes is justified by its face's own levels (*Graphite
  justification*, below). `Joining_Group` is compiled from the vendored
  `ArabicShaping.txt` for the fifteen groups the ranking reads.
  `Shaper::justify_within` is the call for the part of a run that stands
  for a range of its text — a run shaped beside a context another run
  draws: only the glyphs of that range are counted and changed, a
  priority's gain their advance, a `JstfMax` lookup moving no other glyph,
  and kashida joining only two of the range's letters. The EPUB provider
  answers layout's justify call through it, and its painter draws what it
  gives ([epub](epub.md), *`text-justify`*).
- **Feature variations** ([design/shaping.md](../design/shaping.md),
  *Variation-aware shaping*). A variable face's `GSUB` and `GPOS` of version
  1.1 select their feature tables by `FeatureVariations`. `Layout::at` places
  a layout at a position in its face's design space — FT-05's 2.14
  coordinates, one an axis, or none for the default instance, where
  `Shaper::shape` places a run given no coordinates — and each table takes
  the first record
  whose condition set holds there and whose substitution table it reads: a
  NULL or empty set holds everywhere, and a format 1 condition, the one
  format OpenType 1.9.1 defines, holds from its minimum to its maximum, a
  coordinate on either bound included. Every feature the crate resolves —
  each `GSUB` stage, positioning, the vertical alternates' and `valt`'s
  probes and the OpenType Indic model's — goes through the record's
  alternate feature tables (`LayoutTable::feature`), the record is part of a
  `Plans` entry's key, and a record holding at the default applies wherever a
  variable face is shaped, form fields included. `rvrn`, the registry's
  required variation alternates, runs in a stage of its own before every
  other `GSUB` stage and before the OpenType Indic model puts its syllables
  in place, its single substitutions alone, in every plan whatever the
  settings: the run's language system's `rvrn` features, or the first feature
  record tagged `rvrn` where it names none. A face's axes are its `fvar`'s,
  read by `DesignSpace::read`; a face whose `fvar` has none, or one the
  reader refuses, does not vary, nor does a face with no `fvar` placed with no
  coordinates.
- **Variation deltas.** Where a layout is placed at coordinates, every value
  a `VariationIndex` table names moves by its delta set's net adjustment in
  `GDEF`'s item variation store there (`variation::Deltas`): a value record's
  `XPlacement`, `YPlacement`, `XAdvance` and `YAdvance` — a device bit set
  without its value's adding to a value of zero — a format 3 anchor's
  coordinates, so every attachment meets the varied anchors, and a format 3
  ligature caret's, which the consumer reads with `Caret::at` and
  `Layout::deltas`. The arithmetic is FT-05's: the store's region scalars
  once a run and each row's net adjustment through `ItemVariationData::
  delta`, the one evaluation `ItemVariationStore::delta` calls; each value is
  rounded once, a half rounding toward +∞, as a static instance writes
  values, and each data subtable is read once a run. A hinting `Device`
  table moves nothing, nor does anything in a layout placed with no
  coordinates or in a face that does not vary.
- **A run at an instance.** `Shaper::with_coordinates` takes the
  coordinates FT-05's `DesignSpace::location` gives — 2.14, one an axis in
  `fvar`'s order, after `avar` — and places every run's layout there, so its
  records, its `rvrn` alternates and its deltas are the instance's; and each
  glyph's advance along a line is the instance's: `hmtx`'s plus `HVAR`'s
  advance delta, through its advance map or the glyph id, or where the face
  has no `HVAR` its phantom points as `gvar` moves them, the second's x less
  the first's; and `hmtx`'s where it has neither. Each is rounded once and
  held to 0 to 65 535, a glyph past `maxp`'s count taking the last glyph's,
  so a run at an instance takes the advances of the static instance FT-05
  writes there, and a phantom-point advance is computed once a glyph a run
  under `Limits::max_variation_reads`. A face with no `fvar` given
  coordinates is read as such a static instance, its layout tables'
  variation data applied at them and its `hmtx` taken as it stands. A
  shaper given none shapes the face as it stands: `hmtx`'s advances and the
  values as written. An upright run stands on the instance's metrics as well
  (*A column, shaped*, below); a Graphite run's are the face's own at any
  coordinates. A producer shapes what it draws at the coordinates it drew it
  at: a book's instance of a variable face is measured and drawn through a
  shaper at its coordinates ([epub](epub.md)), and
  `tinker_pdf::shaping::at_instance` gives a document's caller the static
  instance `DocumentBuilder::add_cid_font_at` embeds, with the coordinates a
  `shaping::Run`'s shaper over it is made at. A form field shapes the program
  the PDF embeds, with none.
- **The default shaper.** `cmap` through `tinker_pdf_font::Sfnt`, plus `cmap`
  format 14 read here because a variation selector is consumed by a shaper and
  never reaches a renderer; script itemization; `locl`/`ccmp`/`rlig`/`liga`/
  `clig`/`calt`, then `kern`/`dist`/`curs`/`mark`/`mkmk`; a cluster on every
  glyph that is a byte offset into the caller's own text.
- **A Hangul syllable a face cannot draw.** A precomposed syllable, U+AC00 to
  U+D7A3, that the face has no glyph for, and whose conjoining jamo it has
  every glyph for, is drawn as those jamo, decomposed by the Unicode
  Standard's arithmetic (§3.12, `unicode::hangul_decomposition`), in every
  run whatever its plan. Each jamo keeps the syllable's cluster, so the first
  stands for the syllable and the text extracts as typed
  (`crates/tinker-pdf/tests/shaped_creation.rs`'s
  `a_syllable_the_face_cannot_draw_is_drawn_as_its_jamo`, in the default and
  `bundled-fonts` builds); a face that covers the syllable draws it whole,
  and one missing a jamo draws the syllable as its `cmap` gives it.
- **UAX #9.** Level resolution per paragraph, bracket pairs, mirroring, and
  L1/L2 per *line*, as a function the caller applies after breaking — because
  only the caller knows where a line ends.
- **Cursive joining.** `Joining_Type` from the UCD, the four forms from the
  Unicode Standard's own rule, and a feature mask per glyph so `init` reaches
  the first letter of a word and no other. Seven `GSUB` stages instead of one,
  because a face's `medi` lookup is written expecting `init` not to have run.
  A part of a run drawn by itself, where a face lacks a letter of the word or
  a line ends inside it, is shaped by `Shaper::shape_part`: its letters take
  the forms they have in the whole run, and no ligature, kern or lookup
  reaches past its ends.
- **The Universal Shaping Engine, in part.** USE's own character classes and
  subclasses, from `Indic_Syllabic_Category`, `Indic_Positional_Category`,
  `General_Category`, `Joining_Type` and `Script` with the specification's
  override tables ([design/shaping.md](../design/shaping.md), *Character
  categories*), a syllable per Brahmic cluster — cut by USE's published
  grammar, its cluster types recognised and a cluster that starts with a mark
  broken, for a script the specification lists, and by milestone 5's cluster
  for Tai Tham, whose corpus the grammar contradicts, and for the scripts it
  does not list — USE's feature stages, each feature of the groups the
  specification applies one cluster at a time applied inside one syllable and
  never across two and its presentation features across them
  (`tests/synthetic.rs`'s `a_confined_feature_does_not_reach_across_a_cluster`
  holds both), a reph moved to the end of its syllable after the
  orthographic unit group, as *Glyph reordering* has it, the canonical
  decomposition of a Brahmic character that has one and the canonical
  ordering of the marks after it, and
  one reordering pause that moves a pre-base glyph to the front of its
  syllable — over the glyphs, through a category each one carries from the
  character it came from, so a conjunct formed before the pause is still
  reordered. A default-ignorable character — `DerivedCoreProperties.txt`'s
  `Default_Ignorable_Code_Point`, vendored at 17.0.0 into the crate's UCD
  tree and compiled by its `build.rs`: `ZWJ` and `ZWNJ`, the soft hyphen, the
  word joiner, the bidirectional marks and formatting characters, the
  grapheme joiner, the Mongolian free variation selectors, the tag characters
  and the rest — survives the whole of `GSUB`, blocking a ligature being the
  whole of what a joiner is for and any of them a face's lookups may read,
  and is deleted at the end of it, before any advance is filled, because a
  face may give one an outline and a width; a variation selector is consumed
  by `cmap` format 14 instead, as above. `SHLANA-10/28`, a grapheme joiner
  typed inside a syllable, shapes as `SHLANA-10/29`, the same text without
  it, as both fixtures draw. `rphf` is offered only where the syllable has a base for the repha to
  sit on, so a word-final `RA` and halant is a dead consonant and not a reph.
  A cluster the published grammar calls broken stands on the face's dotted
  circle: its U+25CC glyph, put in front of the cluster's mark before `GSUB`
  as the cluster's base, so the face's lookups and the reordering pause treat
  it as they treat a typed one. The circle carries the mark's cluster offset
  and is marked `ShapedGlyph::inserted`, a glyph that stands for no text; a
  face that does not map U+25CC gets none, Tai Tham and the scripts the
  specification does not list get none, and each circle is spent from
  `Limits::max_glyphs`, so past the ceiling a broken cluster goes without and
  the run's `GlyphBudgetExceeded` says so.
  The table below says how much of it is adjudicated.
- **The OpenType Indic model.** A run of one of the nine scripts
  Microsoft's Indic specifications define — Bengali, Devanagari, Gujarati,
  Gurmukhi, Kannada, Malayalam, Odia, Tamil and Telugu — whose face declares
  the script in its `GSUB` or `GPOS` under the version-2 tag or the original
  one (`knd2` or `knda`) is cut into the syllables those specifications'
  *Find next syllable in the input* defines
  (`crates/tinker-pdf-shape/src/indic.rs`,
  [design/shaping.md](../design/shaping.md), *The second cluster model*):
  consonant syllables, vowel-based syllables, and stand-alone clusters on a
  no-break space at a word's start or on a typed dotted circle, over the
  classes `Indic_Syllabic_Category` gives, with a nukta allowed on each
  matra. A sequence no pattern takes that starts with what only follows a
  base is a broken syllable and stands on the face's dotted circle, as a
  broken cluster of the published grammar does, spent from
  `Limits::max_glyphs` alike. A joiner in such a run does not make it a
  joining one; a face that declares neither tag shapes the run under `DFLT`
  through the Universal Shaping Engine's plan.

  Each syllable is put in place before any lookup runs, by *Reorder
  characters*, steps 1 to 3. RA and a halant opening it are a reph where a
  consonant, vowel or placeholder follows, no joiner after the halant, and the
  face gives RA a reph form; a typed dot reph is one already. The base is the
  vowel or placeholder a vowel-based or stand-alone syllable stands on, a
  broken one's dotted circle, or, walking back from the syllable's end, the
  first consonant that has no below-base form, no post-base form where it
  stands after every below-base one (post-base forms follow below-base ones)
  and no pre-base reordering form, or else the first consonant, the reph's
  RA no candidate. Whether
  a consonant has a form is the face's answer: `Layout::would_substitute`
  asks whether the form's feature and `locl` ligate the halant and the
  consonant — RA and its halant for a reph — standing alone, each answer once
  a run, on a buffer of its own, a contextual rule answered through the
  lookups it names and a rule whose context is not in the sequence answering
  no, bounded by the run's `Limits`. A consonant has a form only where a
  halant stands right before it. The consonants before the base are half
  forms and those after it below-base or post-base by their forms, each with
  its halant; each matra and sign goes where its script's *Character
  reordering classes* put it — before the half forms, after the main
  consonant, after the subjoined consonants, after the post-base ones — and
  the syllable is sorted by those positions, a nukta then put before a halant
  it follows. A face that declares only the original tag, `knda` and not
  `knd2`, is asked each form of the consonant and then its halant, and its
  pairs after the base are put in that order.

  `rphf`, `half`, `blwf`, `pstf` and `pref` then reach one position of a
  syllable and not all of it: each is a mask bit on the glyphs it is offered
  — the reph pair; the consonants before the base and their halants, unless a
  `ZWNJ` follows the halant; the halant and consonant pairs after it, `pref`
  only the pre-base reordering one — and Bengali's `init` reaches a pre-base
  matra in a syllable that opens a word. The features run in the
  specifications' stages, each confined to its syllable: `locl` and `ccmp`;
  then `nukt`, `akhn`, `rphf`, `rkrf`, `pref`, `blwf`, `half`, `pstf`, `vatu`
  and `cjct`, each its own stage; final reordering; then `init`, `pres`,
  `abvs`, `blws`, `psts`, `haln` and `calt` together; and `rlig`, `liga` and
  `clig` last. A spacing matra keeps the advance its face gives it, as the
  Universal Shaping Engine's do.

  Final reordering, after the basic shaping forms, reads what they made. The
  main consonant is the last glyph standing at the base or before it that a
  consonant, vowel or placeholder starts, so a conjunct of half forms and the
  base is it; a standalone halant is one no basic form took into a ligature,
  so its consonant took no half form. A pre-base matra moves after the last
  standalone halant before the main consonant, and after a joiner after
  that halant, or stays in front of the half forms. The reph moves to its
  script's class for RA — after the main consonant in Malayalam and Odia,
  before the subscripts in Gurmukhi, after them in Bengali, before the
  post-base forms in Devanagari and Gujarati, after them in Kannada, Tamil
  and Telugu: after the first standalone halant between the first consonant
  after it and the main one where the class is not after the post-base
  forms; else before the first consonant its class puts it before; else
  before the first matra, modifier or Vedic sign after the main consonant of
  a later class than its own, a matra of its own class passed over; else to
  the end of the syllable. A glyph `pref` made, and only such a glyph, moves
  after the last standalone halant before the main consonant, or right
  before it. `SHKNDA-2/12`'s reph, Kannada's `After Postscript` with nothing
  after its main consonant but the halant, goes to the syllable's end, where
  its fixture draws it; the reph positions of the other eight scripts have
  no fixture, and `indic.rs`'s `each_reph_position_is_the_specifications`
  holds each to the specification's statements.
- **Plans and coverage indexes kept per face.** A caller that keeps a
  `tinker_pdf_shape::Plans` beside a face and makes its shapers with it
  (`Shaper::with_plans`) has each stage's lookups resolved once per
  `(table, script, language, features)` and, for each planned lookup, a bitmap
  of the glyphs each subtable's first coverage holds, built the first time a
  plan names the lookup. The runner still runs every lookup over the whole
  run in list order; at a position no subtable of a lookup holds, it charges
  the operation budget what a probe would have cost and moves on without
  resolving or probing a subtable, so the glyphs, positions and warnings are
  the ones shaping without a `Plans` gives. A lookup whose probe warns
  whatever the glyph has no index, and an index is set aside for a run whose
  `Limits` would make a probe warn (`max_extension_depth`,
  `max_context_length`). What a `Plans` holds and reads is bounded by
  `Limits::max_index_bytes`, past which it falls back to probing; it starts
  again when handed another face's tables; and it counts what it built
  (`plans_built`, `indexes_built`). A shaper with no `Plans` resolves and
  probes as it always has. The engine's own callers keep one per face for as
  long as they keep its bytes: `tinker_pdf::shaping::Run` carries the shaper
  its caller made, so a document build writes every run in a face through
  that face's `Plans`; each of a book's embedded faces keeps its own
  (`EmbeddedFace::plans`), which measuring, painting and SVG text share, and
  `BookCost::shaping_plans` and `shaping_indexes` count what a book's faces
  built; and a form field's shaped appearance keeps one beside the program it
  decoded, for every line of the value.
- **A column's runs.** `shape::itemize_vertical` cuts a vertical paragraph
  into runs of one script, one level and one `Orientation`, by UAX #50's
  `Vertical_Orientation` (UCD 17.0.0's `VerticalOrientation.txt`, compiled
  with its `@missing` default): `U`, `Tu` and `Tr` stand `Upright` and `R`
  `Sideways`, CSS Writing Modes 3 §5.1.2's rule, each grapheme cluster as its
  first character does, or upright where it holds an enclosing mark (UAX #50
  §3.2.1). A line's `itemize` is unchanged and every run of it is
  `Orientation::Horizontal`.
- **A column, shaped.** `Shaper::shape` sets an `Upright` run top to bottom
  (`Direction::TopToBottom`): the plan its text takes along a line, except
  that it never joins — a cursive script set upright takes its isolated forms
  (CSS Writing Modes 3 §5.1.1) — with `vert` added to its last stage, and
  `vrt2` in `vert`'s place where a setting turns it on and the face carries
  it. Each glyph's pen moves down by its `vmtx` advance (`y_advance` is its
  negative, `x_advance` zero) and its offsets put its vertical origin at the
  pen: half its advance width in, and the `vmtx` clause's origin down. A face
  without vertical metrics is set on a synthesized em box — one em down, the
  origin 880/1000 of an em above the baseline — and the run records
  `Warning::VerticalMetricsSynthesized` once. At an instance of a variable
  face the advance is `vmtx`'s plus `VVAR`'s delta, or where the face has no
  `VVAR` its third phantom point's y less its fourth's as `gvar` moves them;
  the origin is a `glyf` face's third phantom point there, or `VORG`'s plus
  the delta `VVAR`'s origin map names; and half the width is half the
  instance's: each what the static instance FT-05 writes there states, and at
  the default instance the face's own. What the face states no height or
  origin for stays synthesized at every instance, a CFF2 face's origins
  without a `VORG` among it. Its `GPOS` features are
  `shape::VERTICAL_GPOS_FEATURES` — `vkrn` in place of `kern`, `valt` beside
  `abvm`, `blwm`, `dist`, `curs`, `mark` and `mkmk` — with `vhal`, `vpal`,
  `vapk` and `vchw` turned on through settings and the registry's
  interactions applied: one of `vhal`, `vpal`, `vchw` turned on withdraws
  `valt`, and `valt` where the face carries it, `vhal` or `vchw` withdraws
  `vkrn` and `vapk` unless a setting puts them back. Down a column a
  `YAdvance` lengthens the advance height and an `XAdvance` is not applied;
  a placement adds to the offset as along a line; a mark meets its base by
  the line's forward arithmetic on both axes and its advance is zeroed; and
  a cursive join closes the gap along the column and makes the anchors meet
  across it. A `Sideways` run is shaped
  along a line, Mongolian's joining included, with `vrtr` added and `vert`
  and `vrt2` kept out whatever the settings, and `ShapedRun::orientation`
  marks it for its consumer to turn 90° clockwise. `ShapedRun::advance` is a
  run's length along its own axis, `Shaper::shape_text_vertical` shapes a
  paragraph as a column at once, and `Shaper::vertical_metrics` reports what
  a glyph stands on.
- **Graphite shaping.** `tinker_pdf_shape::graphite` reads a Graphite
  description's tables and runs its passes (*Graphite shaping* in the
  design).
  `graphite::Tables` is a face's view of them, made where it carries a
  `Silf`, with a compressed `Silf` or `Glat` — the GTF's scheme 1, one LZ4
  block — decoded once, its stated size held to `Limits::max_table_bytes`
  before a byte is decoded and the decoded table held to being the table
  again. `graphite::Attributes` answers each glyph's attributes from `Gloc`
  and `Glat` 1, 2 and 3, per glyph and attribute number in integers: the
  first run holding a number answers, an attribute no run holds is 0, the
  glyph count is `Gloc`'s own, and a block that cannot be read, or of more
  runs than `Limits::max_attribute_runs`, is refused by name for every
  attribute alike. A `Glat` 3 block's octabox is read too, its four diagonal
  bytes the least and greatest x + y and x − y over the outline, as the
  vendored Awami Nastaliq's outlines bear out. `graphite::Features` and
  `graphite::Languages` read `Feat` 1 (the TrueType `feat` layout) and 2 and
  `Sill` 1, and `Shaper::graphite_features` gives the value each feature
  takes for a run, each over the last: its default — its first setting, or
  the one its flags name by index — the `Sill` settings of the language
  `with_language`'s tag names (its letters lowercased, trailing spaces as
  NULs, so `urd ` asks for `urd`), every feature whose id a tag of
  `with_features` spells set to 1, and `with_settings`, the last setting of a
  tag winning. A tag naming no declared feature, and a value a feature does
  not declare, is ignored and named (`graphite::Refusal::UndeclaredFeature`,
  `UndeclaredSetting`). `graphite::Silf` reads `Silf` 1 to 5, each version's
  fields where the GTF's version notes put them: a description's header,
  its pseudo-glyph map (bisected, a map out of order read in order), its
  class map — linear classes read in order, lookup classes bisected — and
  its passes, each refused by name where it cannot be read whole or its
  counts break the GTF's order of states, and past `Limits::max_passes`. A
  pass's machine (`Pass::candidates`) finds the rules matching at a scan
  position as the GTF describes: a glyph's column by its ranges, the start
  state by how many slots come before the position, a transition to 0
  jamming, the rules of every accepting state passed, a rule whose
  pre-context reaches before the stream dropped, the rest by sort key and
  then rule number; a transition past the table, a rule past the count, a
  walk past `Limits::max_context_length` and a position past
  `Limits::max_rule_candidates` are each refused by name. The stack machine
  (`graphite::machine`) checks every block of a pass's code before it runs —
  each opcode one the GTF's table lists and implements, its operands inside
  the block and in range, each `ContextItem` skip landing on an instruction
  and its block one test, a constraint holding no action, and the stack never
  below empty nor past `Limits::max_stack_depth` — and refuses one that fails
  by name (`graphite::Refusal::CodeRefused`), so that it never runs. A slot
  attribute, metric or process state is named by the number compiled code
  gives it — the vendored faces', and for what a line is justified by the
  repository's own compiled face
  (`crates/tinker-pdf-shape/tests/graphite_compiled`) — and a number none of
  it reveals is refused. A constraint's computing instructions run against a
  slot stream (`graphite::Reads`), in wrapping `i32` arithmetic, each skipped
  `ContextItem` block a test that holds, every instruction charged against
  `Limits::max_instructions`; a division the machine cannot do, a slot
  outside the stream and a spent budget are each refused by name. A rule's
  action rewrites the slot stream (`graphite::Slots`): putting a glyph or a
  class-indexed substitute, inserting, deleting, copying and associating
  slots, and setting slot attributes, its operands counting slots of the
  stream as the action found it, each insertion held to `Limits::max_glyphs`;
  a slot keeps the characters it stands for, and the stream's clusters come
  out never going backwards. `graphite::pass` runs a description's
  line-break and substitution passes over a stream in the description's order,
  a reversed pass over the stream turned end to end, a pass constraint that is
  false skipping its pass: at each scan position the first rule whose
  constraint holds for every slot of its match fires, the position moving
  where its action leaves it, under the pass's own `maxRuleLoop` and
  `maxBackup`; the bidi pass mirrors a run at an odd level where the
  description has one. Its positioning passes run the same way, each making
  only one-to-one substitutions, and `graphite::position::place` resolves what
  they set into one glyph a slot in logical order with an integer advance and
  offset: an attached slot's `attach.with` point on its parent's `attach.at`,
  a shift moving a slot and what is attached to it, an advance moving the
  slots after it, the cluster widened by the font topics' guard space, and an
  attachment cycle or a chain past `Limits::max_attachment_depth` cut and
  named. A pass whose flags ask for collision avoidance then shifts each slot
  flagged to move to the least-cost place inside its rectangle, its shape its
  box cut by its octabox's diagonals, weighing distance, ink, the margin it
  intrudes on and its sequence order and alignment, and kerns each slot
  flagged to kern clear of the sequence after it by its margin and any space
  between, every slot pair charged against `Limits::max_collision_work`; a
  slot with no room, and a spent ceiling, are named. `Shaper::shape` takes a
  run through all of it (`graphite::shape_run`) where the face carries a
  `Silf` and no `morx` and neither its readable `GSUB` nor its `GPOS`
  declares the run's script or `DFLT`, and every run where it carries
  neither (the design's precedence): the run's text mapped as typed, a
  character the description's pseudo-glyph map names starting as that glyph
  whatever `cmap` gives, the first description whose script tags hold the
  run's OpenType script tag or else the first, the feature values
  `Shaper::graphite_features` gives carried on every slot, the substitution
  and positioning passes run in the run's direction, and the stream laid out
  into one glyph a slot in logical order with its cluster. Each refusal is
  named once a run (`Warning::Graphite`), and a `Silf` that cannot be read,
  or holds no description, leaves the run as `cmap` and `hmtx` give it,
  named. A run whose script either OpenType table declares takes that path
  as before — every run of Tagmukay, whose `GSUB` holds `DFLT`, and Awami
  Nastaliq's Devanagari — while Awami Nastaliq's Urdu and every run of Dai
  Banna SIL take their passes; a face carrying a `morx` takes the AAT path,
  and a Graphite description's other AAT tables are not run. An upright run
  is shaped as one of a face with no layout tables, Graphite having no
  column, and a sideways one through the passes along a line. The
  justification passes run for a line that is justified and for no other
  (*Graphite justification*, next). The `shape` fuzz target drives `Silf`,
  `Glat`, `Gloc`, `Feat` and `Sill` two ways — the description a face's
  directory names, against its metrics (`graphite::shape_run`), and the same
  bytes read as each of the five tables, against a face of no tables
  (`graphite::shape_tables`) — at no feature values, the defaults and what a
  language and settings resolve to, along a line either way, holding each run
  to the glyph ceiling, clusters that never go backwards, determinism and each
  refusal once; justifies it, wider and narrower, whole and in part; and
  shares a line over what its halves can take. `tests/graphite.rs` writes its
  Graphite seeds, `graphite-*` under `fuzz/corpus/shape`: a bare `Silf` for
  each pass kind — line-break, substitution, justification, positioning, a
  reversed pass — for code that fails its check and for an attachment cycle,
  and faces for a bidi pass's mirroring, collision avoidance, a compressed
  `Silf` and a line justified by its levels; and
  `every_graphite_fuzz_seed_shapes_without_panicking` drives each committed
  seed through both paths under small ceilings and the default ones, and
  holds it to its writer's bytes and to reaching what it was written for.
- **Graphite justification.** `Shaper::justify` and `justify_within` take a
  run shaped through Graphite passes by what its face's justification levels
  state of each glyph (*Graphite's levels* in the design): the most it can be
  widened or narrowed by, the step a change of its width is a multiple of, and
  its weight against its neighbours', 1 where none is stated.
  `graphite::justify_run` runs the substitution passes again with
  `JustifyMode` at `JMODE_JUSTIFY`; gives the width out at the first level
  that can take all of it — 1, 2, 3, then the emergency level 0 — or else at
  the one that takes the most, by weight and in whole font units, no slot more
  than it can take, one with a step in whole steps, and together never more
  than was asked; and runs the justification passes and then the positioning
  passes, which turn each slot's `justify.width` into a wider glyph, kashidas,
  a ligature left unmade or kerning. A description that states no level has
  its white space widened up to 100 times over or narrowed to three quarters,
  all but the space at the range's end. What the call took is what the run's
  advance gained, and a run its passes make wider than was asked, or change
  the other way, comes back as it was shaped. A glyph a justification pass
  inserts is marked inserted, as an extender is. A line of several runs is
  justified as one run would be: `Shaper::states_justification` says which
  runs' faces state a level, `Shaper::stretches` what each of their glyphs can
  take at each, `graphite::share_line` gives a line's width out over them all
  at one level, and `Shaper::justify_at` justifies each run by its part at
  that level, which is how the EPUB provider answers layout ([epub](epub.md),
  *`text-justify`*). `tests/graphite.rs` holds the numbers to the compiled
  face's code (`the_compiled_faces_code_numbers_what_a_line_is_justified_by`),
  the GDL manual's six justification examples transcribed and counted
  (`a_line_is_justified_by_its_faces_levels`), and the routine's weights,
  steps and choice of level; `src/graphite/justify.rs` holds its sharing to
  the same sums worked out the long way; and `fingerprints.rs`'s
  `graphite_justification_is_stable_across_targets` holds justified runs to
  the same bits on every target.
- **AAT shaping.** `tinker_pdf_shape::aat` holds the structures Apple's
  *TrueType Reference Manual* builds its AAT tables of, and the tables
  themselves (*AAT shaping* in the design). `aat::Lookup` reads a lookup table in each
  of the six formats its *AAT special tables* chapter defines — the simple
  array (as long as its bytes), the segment single and segment array, the
  single table, and the trimmed and extended trimmed arrays, values of 1, 2,
  4 or 8 bytes — the binary-searched ones bisected, their guard answering
  nothing, and a glyph it does not cover answering nothing; a format it does
  not define is named (`aat::LookupError::Format`). `aat::StateTable` reads
  an extended state table: its class lookup, the four predefined classes (a
  glyph the class table does not cover out of bounds, glyph `0xFFFF`
  deleted), its state array a line of `nClasses` entry indices a state, and
  its entries a field at a time. `StateTable::run` is the one driver every
  machine runs on: from state 0 over the run in layout order, forward or
  backward, a subtable's `aat::Actions` acting at each transition, the
  position held where an entry sets `dontAdvance`, and the end of text taken
  once with the last glyph met as the current one. A machine stops where it
  stands, its run as it stood, and is named:
  `Warning::TransitionBudgetExceeded` past `Limits::max_transitions`, which
  is `max(4 096, 32 × (glyphs + 1))` for a run, and
  `Warning::MalformedAatSubtable` where it needs a state, an entry or a class
  column its tables do not hold, each naming the table, chain and subtable
  (`aat::Site`). `aat::Morx` reads a `morx` of version 2 or 3: its chains,
  each one's default flags and feature entries, and its subtables' coverage
  and sub-feature flags (version 3's glyph coverage arrays are not read).
  `Morx::run` runs the chains over a run as the *Feature Table* section
  says — the flags from a chain's defaults, each requested entry in table
  order setting `(flags & disable) | enable` — each subtable whose flags the
  chain's share and whose coverage takes the run's orientation (vertical in
  an upright run, horizontal along a line and sideways), over the run in
  layout order, a right-to-left run reversed for the chain and back, each
  walking it the way bits 30 and 28 choose; glyphs made `0xFFFF` leave the
  run when the chains end. The noncontextual subtable runs, and so does the
  rearrangement subtable: `markFirst` and `markLast` mark a span's ends in
  layout order — its start the first glyph the machine met where none was
  marked first, no span where none was marked last, the last glyph met being
  the current one at the end of text — and each of the sixteen verbs moves
  the glyphs it names, a span too short for its verb left as it is, the
  marks kept after a verb, and a rearranged span's clusters merged. The
  contextual substitution subtable runs too: its entries put the marked
  glyph, then the current one, through the per-glyph lookup tables their
  indices name, `setMark` marks the current glyph after the substitutions,
  the mark is the first glyph met where none was set and keeps its glyph
  wherever the machine moves, and an index past the subtable's tables is
  named (`Warning::SubstitutionTableMissing`). The ligature subtable runs
  too: `setComponent` pushes the current glyph on a component stack sixteen
  deep (`aat::COMPONENT_STACK`), which keeps the glyphs pushed last, so a run
  forms every ligature it holds, and `performAction` runs an action list,
  each action popping a component, adding its glyph to the action's 30-bit
  sign-extended offset to index the component table, and summing the values
  it finds into an index into the ligature list — a component whose action
  is neither `last` nor `store` deleted, one whose action is either replaced
  by the ligature at the sum, the sum starting again after each ligature, and
  each ligature pushed again to be a component of another. A ligature takes
  the first cluster of its components, the clusters between it and the
  component that held that cluster merged where it is stored elsewhere. An
  action that pops an empty stack ends its list, named
  (`Warning::ComponentStackEmpty`, or `Warning::ComponentStackFull` where the
  glyph it reached for had been dropped for sixteen later ones), as does one
  whose action, component or ligature the subtable does not hold
  (`Warning::MalformedAatSubtable`). And
  the glyph insertion subtable runs: an entry's lists from the insertion
  glyph table go in beside the marked glyph, then the current one, on the
  left where its `markedInsertBefore` or `currentInsertBefore` is set and on
  the right otherwise, each glyph taking the cluster of the glyph it is
  inserted at and carrying how it was inserted (`Insertion::KashidaLike` or
  `SplitVowelLike`, `Buffer::insertion`), a split-vowel-like list's clusters
  merged with the other glyph of its action. The mark is a position, which
  glyphs inserted before it leave; `setMark` on an inserting transition marks
  where the current glyph stood; the machine goes on past the current glyph
  and what was inserted after it, or, held by `dontAdvance`, stays at its
  position. An insertion past `Limits::max_glyphs` is refused and named
  (`Warning::InsertionBudgetExceeded`), and a list the table does not hold
  named as malformed. A state machine runs only over a run holding a glyph
  its class table names. A reserved or unknown type is skipped and named
  (`Warning::SubtableTypeNotRun`). `aat::Selection::from_opentype` turns a
  caller's `with_features` and `with_settings` into the settings asked for,
  by the design's table (`aat::aat_setting`): named features start from no
  flag, a tag set to 0 asks a non-exclusive feature's off-setting and an
  exclusive one nothing, an exclusive feature keeps the last setting asked —
  exclusive where `aat::Feat`, the face's `feat`, says so, or where it does
  not list the feature, where the registry does — `kern` asks nothing of
  `morx`, and a tag with no row is named (`Warning::FeatureNotInAat`). A
  chain that cannot be read ends the walk (`Warning::MalformedChain`), and
  `Limits::max_subtables` and `Limits::max_feature_entries` bound the chains,
  subtables and feature entries a run reads, each refused by name.
  `Shaper::shape` shapes a face carrying a `morx` it can read and no
  readable `GSUB` or `GPOS` through its chain, the design's precedence: the
  run's text mapped as typed — no decomposition, joining forms or syllables,
  which prepare the OpenType plans — the chain run in the run's direction,
  asked for what `with_features` and `with_settings` say, a joiner in the run
  while it runs and gone after it, and the deleted glyphs removed and the
  advances filled from `hmtx` after the chain. A face carrying either
  OpenType Layout table shapes through it as before, whatever AAT tables it
  carries beside it. text-rendering-tests' forty-one `MORX` sections run
  through it and pass whole (`tests/text_rendering.rs`); the refused-by-name
  table below says what a run over a face whose AAT table is not run does.
  A face shaped through its AAT tables — a `morx` or a `kerx` this crate can
  read, and no readable `GSUB` or `GPOS` — is kerned by its `kerx` where
  `GPOS` would run: `aat::Kerx` reads a table of version 2, 3 or 4 and runs
  its subtables in order over the run in layout order, the pair formats 0
  (ordered pairs, bisected), 2 (class offsets added to the kerning array's
  address, an uncovered glyph's zero landing on row or column 0) and 6 (row
  and column indices into the array, two-byte values or four) adding a pair's
  value to its left glyph's advance, or, across the line, to its right
  glyph's `y_offset`; and format 1, contextual kerning, a state machine on
  the shared driver, walking the run backward where `processDirection` is
  set, whose entries clear the kerning stack, push the current glyph on it
  and start a list in the value table, in that order, each value popping one
  glyph — the last pushed first — and adding to its advance, or across the
  line to its `y_offset`, until the list's `0xFFFF`; and format 4,
  attachment, a state machine whose entries mark the current glyph and whose
  actions put the current glyph's point on the marked glyph's, acting before
  they mark, so marks stack each on the last: by the face's TrueType control
  points (`glyf::points`), by `ankr` anchor points (`aat::Ankr`, the
  control points where the face carries no `ankr`), or by the coordinates the
  action states, the offset the marked glyph's point less the current
  glyph's, resolved once every subtable has run by the arithmetic that
  places a `GPOS` mark on its base (`Buffer::propagate_attachments`), the
  marked glyph on either side of the attached one and the run either way;
  its `tupleCount` read as nothing, as the chapter says. A subtable of
  another format whose `tupleCount` is 1 or more, in a version-4 table,
  holds vectors where it would hold values, read at the run's instance
  (`Shaper::with_coordinates`, `aat::Kerx::at`): formats 0 and 2 an offset
  from the subtable's start to each, a zero naming none; format 6 one from
  its `kerningVectorOffset`, two bytes or four as `valuesAreLong` says; and
  format 1 a value list of vectors, each popping one glyph, ended by a
  single `0xFFFF`. A vector kerns by its default plus each delta times the
  scalar, there, of the face's `gvar` shared tuple of its place, read as a
  peak by FT-05's model, summed in 16.16 and rounded once, a half toward
  +∞; with no coordinates, on a face with no `gvar` — a static instance
  FT-05 writes among them, which drops it — or one whose `gvar` the reader
  refuses, it kerns by its default, and a delta past the shared tuples
  adds nothing. At an instance an attachment's control points are
  `glyf::points_at`'s, its glyphs' points as `gvar` moves them there, so it
  lands where the static instance's does; `ankr`'s anchors and an action's
  coordinates do not vary. All of it unless `kern` is set to 0,
  `font-kerning: none`, or a caller naming its own features names no
  `kern`. The stack holds the chapter's eight glyphs
  (`aat::KERNING_STACK`): a push onto a full one is refused and named
  (`Warning::KerningStackFull`), and a value with no glyph to pop ends its
  list, named (`Warning::KerningStackEmpty`). A control-point action on a
  face with no `glyf`, a CFF face, is refused by name
  (`Warning::NoControlPoints`), a point a glyph does not hold attaches
  nothing, named (`Warning::AttachmentPointMissing`), and an `ankr` that
  cannot be read is named where an action asks it for a point
  (`Warning::TableNotRun`). A `gvar` the variation reader refuses, or a
  glyph's points it refuses, is named (`Warning::VariationDataRefused`) and
  the vectors kern by their defaults or the glyph takes its stored points;
  the vectors and the moved points each read under their own
  `Limits::max_variation_reads`, past which a vector kerns by its default
  and a glyph takes its stored points, the allowance named once
  (`Warning::VariationBudgetExceeded`, `kerx` and `gvar`). A vertical
  subtable in an upright run (`Warning::VerticalKerningNotRun`) and a
  format the chapter does not define (`Warning::SubtableTypeNotRun`) are
  refused by name, a cell, value list, vector, action or state a subtable
  points past is named as malformed, a machine stops at
  `Limits::max_transitions`, and `Limits::max_subtables` bounds the
  subtables read. A face carrying `GSUB` or `GPOS` is not kerned by its
  `kerx`. Such a face is then tracked by its
  `trak` where the shaper has a size, `Shaper::with_size`, points as a 16.16
  integer: `aat::Trak` reads the table's horizontal data, and the normal
  track's value at the size — the value a listed size lists, the line
  through the two listed sizes around it, or past either end through the
  nearest two, one size listed holding at every size, computed exactly in
  `i64` and rounded once, half away from zero — is added to every glyph's
  advance after `kerx`, whatever `kern` says. A run shaped with no size is
  not tracked, and keeps the advances the face gives; a face with no normal
  track or no horizontal data is not tracked. A `trak` of vertical data met
  in an upright run is refused by name (`Warning::VerticalTrackingNotRun`),
  and a `trak` this crate cannot read is named in a run shaped at a size
  (`Warning::TableNotRun`). Every consumer that shapes passes the size it
  draws at — a book's runs, measured and painted, and an SVG image's text in
  a book face, `shaping::write_run`, and a form field's value — through
  `shaping::at_size` in the facade, so an AAT face is tracked wherever it is
  drawn; no committed face carries an AAT table, so no committed page moves.
  The `shape` fuzz target drives `morx`, `kerx`, `trak`, `feat` and
  `ankr` two ways — the tables a face's directory names, its `kerx` reading
  points from the face, and the same bytes read as each of the five — over
  its glyph run along a line either way and down a column, and kerns it
  again at each axis's minimum, default and maximum, holding each run to the
  glyph ceiling, clusters that never go backwards, determinism and each
  warning once. `tests/aat.rs` writes its AAT seeds, `aat-*` under
  `fuzz/corpus/shape`: one for each `morx` subtable type, the noncontextual
  one through all six lookup formats, one for each `kerx` format, one each
  for `trak`, `feat` and `ankr`, a face carrying all five, and a variable
  face whose `kerx` holds vectors of formats 0, 1, 2 and 6 beside an
  attachment its `gvar` moves; and
  `every_aat_fuzz_seed_shapes_without_panicking` drives each committed seed
  through both paths, at those positions too, under small ceilings and the
  default ones, and holds it to its writer's bytes and to reaching what it
  was written for.

- **A layout seam, and one path owning a run.** `Shaper` sits beside `Metrics`
  in `crates/tinker-pdf-layout/src/metrics.rs` as plain structs and `f64`, so
  the layout crate gains no dependency; `Metrics::shaper()` is asked once per
  provider, in one place in `flow.rs`, and a run measured through the shaper is
  never also measured through `Metrics::measure`.
  `crates/tinker-pdf-layout/tests/shaper.rs` drives a provider whose `advance`
  **panics**, so a second measurement path is a failure and not a discrepancy.
  `BookMetrics` implements it over a book's own `@font-face` faces.
- **Shaped runs into a document.** `tinker_pdf::shaping` turns a run's clusters
  back into the text each glyph stands for and writes it through
  `DocumentBuilder::glyph_run`. `write_run` draws its text as one line in
  visual order — rule L2 over the bidi runs, a right-to-left run from its last
  cluster to its first. An Arabic string built that way extracts back to
  itself, in reading order, through the `/ToUnicode` the writer wrote, across
  a ligature, and the document is clean under the strict structural validator.
  A glyph the shaper inserted stands for nothing: the first glyph of its
  cluster it did not insert takes the cluster's text, and the inserted one is
  drawn inside `/Span <</ActualText ()>> BDC … EMC`, a span whose replacement
  text is empty, because `/ToUnicode` cannot map a code to nothing — a code
  it leaves out is one a reader may read as a character of its choosing, and
  one a typed U+25CC in the same face maps reads as that. So a broken
  Balinese cluster drawn on its dotted circle extracts as typed, with no
  U+25CC, beside a typed one or not, and a line with no inserted glyph is
  written byte for byte as before. **A character whose glyphs read
  otherwise** is stated (FT-02.10, [design/shaping.md](../design/shaping.md),
  *A cluster that reads otherwise*): a glyph's `/ToUnicode` text is decided by
  its first drawing (`DocumentBuilder::decide_glyph_text`), nothing where it
  is first drawn as one glyph of another's character, and never stands for a
  default-ignorable character; a typographic character — a cluster and the
  clusters after it that begin with a nonspacing mark — reads its base
  glyphs' texts and then its marks', in the order drawn; and one that reads
  otherwise than typed — a letter drawn with a glyph another letter's text
  claimed, as Noto Sans Arabic draws several from one dotless form, a
  letter carrying a U+200D the shaper drew no glyph for, two marks a
  right-to-left run draws the other way round — is written inside
  `/Span <</ActualText (…)>> BDC … EMC` carrying its text, in the line's
  one text object (`DocumentBuilder::glyph_run_stated`), so a span opening
  on a mark drawn past half an em from its letter's pen does not part the
  line; every other character byte for byte as before. A reader reads such a span as one unit
  of its line with its text's direction ([content and
  text](content-and-text.md)), so the letter reads in its word
  (`shaped_creation.rs`'s
  `a_cluster_whose_glyph_another_claims_extracts_as_typed`,
  `a_zero_width_joiner_extracts_as_typed` and
  `marks_drawn_out_of_typed_order_extract_as_typed`; `epub_shaped.rs`'s
  `a_joining_book_whose_face_shares_its_forms_extracts_as_typed`). The EPUB
  painter draws through the same writer, and so does `tinker_pdf::typeset`,
  which sets a string a caller hands it in the fonts the caller names, in a
  simple font where the glyphs have names, and holds each line to its text
  besides ([creation](creation.md), *Shaped text*). A code of a simple font
  reads as something whatever `/ToUnicode` leaves out, by its glyph's name
  (9.10.2), so there the glyphs of a character drawn with several each read as
  what they are and the span states the character. `shaping::at_instance` writes a variable face's static instance at
  a `FontInstance` — the program `add_cid_font_at` embeds there — with its
  normalised coordinates, and a run in it shaped at them is kerned and
  advanced as the instance is drawn, whether the caller registers that
  program or the variable one with `add_cid_font_at`
  (`crates/tinker-pdf/tests/shaped_creation.rs`'s
  `a_run_at_an_instance_is_drawn_where_it_was_shaped`: a pair whose kerning
  varies drawn where the test computes for the instance and the line as
  wide as it was measured, in the default and `bundled-fonts` builds).
- **Colour glyphs into a document.** `tinker_pdf::colour_glyphs::ColourFace`
  reads a face's `COLR` and `CPAL` once, under the `PaletteChoice` its caller
  names — a `COLR` with no `CPAL` is no colour table — and `register` makes it
  a colour face of a `DocumentBuilder` (`add_colour_font`, its Type 3 fonts in
  [creation](creation.md)). A `shaping::Run` naming it in `colour` is written
  as its Type 3 glyphs: `write_run` shapes the run as any other, has the face
  add the procedure of each glyph the builder has none for, and writes it
  through `colour_glyph_run`. `colour_glyphs::write_texts` is all of it for a
  face as the bytes of its file (`ColourProgram`, which has the palette and the
  strike): it registers the face, writes each `ColourText` with its size and its
  place, and has the warnings of the face
  (`texts_by_a_faces_bytes_are_what_its_runs_write`). A glyph's procedure is the first of
  [the design](../design/colour-fonts.md)'s tables that describes it, in font
  units. `ColourFace::at(&FontInstance)` draws the face's colour glyphs at an
  instance of its design space, the coordinates FT-05 normalizes for
  `DocumentBuilder::add_embedded_font_at`, so a face's colour and outline
  glyphs are drawn at one instance: each variable paint's, colour stop's and
  clip box's fields with their deltas there (`ColrDeltas`), each a 16.16 sum
  read as an `f64`; each outline a paint, a layer or a plain glyph draws the
  instance's, `gvar`'s or `CFF2`'s; and each glyph's advance the instance's,
  `HVAR`'s or, in a `glyf` face with none, the phantom points', rounded to
  whole units as a static instance's are. At the default every procedure is
  the bytes the face drawn at no instance writes; a face that does not vary is
  its own instance; and a design space or a variation table that is refused,
  or a named instance the face lacks, answers `None`. COLR version 1's graph comes first, each paint as the design's
  construct: a layer list drawn bottom first; a solid filling the box of the
  clip region it paints inside, in its palette colour, its alpha the entry's
  times the paint's through an `/ExtGState`; a glyph's outline — from `glyf`,
  or `CFF ` or `CFF2` in a face without one — as `W n` around its child; a
  `PaintColrGlyph` as the named glyph's graph in place, its clip box not
  applying; the transform family as `cm` — `Affine2x3` in its own order, a
  rotation `[cos θ, sin θ, −sin θ, cos θ]` and a skew `[1, tan ψ, −tan φ, 1]`
  through `tinker_pdf_svg::transform`'s `rotation` and `tangent`, each
  around-centre form carried to its centre and back — and the glyph's clip
  box as `W n` around the whole and its form's box. A gradient is `sh` over
  the clip region: a linear one an axial shading from `p0` along the normal
  of `p0p2`, a radial one a radial shading of the two circles' family, a
  sweep a function-based shading over the region's box whose calculator
  takes the angle with `atan`, each reaching across the whole region so that
  the colour line, not `/Extend`, decides every point. The function is the
  colour line itself, a calculator: the stops resolved against the palette
  and sorted, stops of one offset in the font's order; `EXTEND_PAD` the
  first stop's colour below the first offset and the last's at and past the
  last, `EXTEND_REPEAT` and `EXTEND_REFLECT` folded into the line's interval
  by `epub/svg.rs`'s `fold`; the stops searched by its `bisect`; and each
  segment interpolating linear-light components with their alphas
  premultiplied, un-premultiplied and re-encoded through IEC 61966-2-1's
  transfer function (`tinker_pdf_color::srgb_decode` and `srgb_transfer`),
  as the CPAL chapter's *Interpolation of colors* has it. A line with a
  translucent stop paints under a luminosity soft mask whose `DeviceGray`
  group paints the same geometry with the line's alphas, against `/BC [0]`.
  A line of one stop is that stop's fill and a line of none paints nothing;
  a gradient the chapter calls ill-formed — `p0p1` or `p0p2` of no length or
  the two parallel, two equal circles or two of no radius, a repeating or
  reflecting line or sweep over no interval — paints nothing and is named
  (`GradientIllFormed`), the rest of the graph drawn; and a padded sweep
  over no angle is the first stop short of the angle and the last from it
  on. A node several parents
  name that paints only inside its own outlines is one form each parent draws,
  so a fan-out writes its tables and not its paths, while the forms nest
  within the fourteen levels this engine draws below a glyph's own form when
  a page's run shows it; past them the node is drawn where it stands. COLR
  version 0's layers come next, bottom first, each layer's outline filled
  under `q`/`Q` in its
  palette colour and alpha, a foreground layer setting no colour so it paints
  in the text's own. Then the `SVG ` description: the element `glyph<id>` of
  the glyph's document — gzip-encoded or not — read by
  `tinker_pdf_svg::read_element` in the em square as a `<use>` of it draws it,
  and written through `epub/svg.rs`'s scene writer
  (`epub::svg::scene_operators`, the book's writer and not a copy) under
  `[1 0 0 −1 0 0]`, the document's y axis down onto the em's up, its
  resources named from the face and the glyph; the read drops the elements
  the SVG chapter forbids — `<text>`, `<font>`, `<foreignObject>`,
  `<switch>`, `<script>`, `<a>`, `<view>` and theirs — and names each, takes
  the chosen palette as `var(--colorN)`'s values, each entry's alpha
  multiplied into what it colours, and leaves `currentColor` where no
  `color` is set as the text's own colour; the form's box is the scene's ink;
  and an `<image>` resolves from a `data:` URL alone. Then the bitmaps, `sbix` before `CBLC`/`CBDT`, at the
  strike `ColourFace::with_strike`'s `StrikeChoice` picks among those that
  hold the glyph — `Largest` until a caller names another: the graphic an
  image XObject through `tinker_pdf_cos::png_image`, `tiff_image` or as a
  `DCTDecode` JPEG, its alpha an `/SMask`, registered once a face for each
  distinct graphic however many glyphs, `dupe`s or runs draw it, and placed
  by `cm` with every strike pixel `unitsPerEm / ppem` of the em — an `sbix`
  graphic its origin offsets from the drawing position for a glyph with no
  contour and from its box's lower left for one with contours, with the
  outline over it in the text's colour where the header's bit 1 asks; a
  `CBDT` one its bearings from the pen, its metrics its size, its
  uncompressed pixels an image of their colour divided by their alpha under
  an `/SMask` of that alpha, the mask left out where every pixel is opaque,
  and a composite's components each such an image where the composite puts
  it, in record order, clipped to the composite's box. A glyph no
  table describes is its outline in the text's colour. Every number is rounded once to a ten-thousandth of a unit,
  so the procedures are the same bytes on every target. What a glyph cannot
  be drawn as is named on `ColourFace::warnings` and drawn as its next table:
  a graph with no clip box that a fill leaves unbounded
  (`ColourWarning::Unbounded`), one whose walk passes `MAX_DRAWN_PAINTS`
  paints, whose groups alone nest past those fourteen levels or that holds a
  colour line past what one calculator holds (`GraphTooLarge`), one naming a
  palette entry the palette lacks (`PaletteEntryMissing`), one whose
  gradient stop names the text's own
  colour, which a procedure every run shares cannot state
  (`ForegroundStop`), a bitmap a strike's data the reader refused, whose
  graphic its decoder refuses or that nothing places — a strike of no size,
  a `CBDT` glyph with no horizontal bearings (`BitmapRefused`, with a
  `BitmapRefusal` saying which) — an `SVG ` document the table or the scene
  refused, a glyph whose element it does not hold, or any such document in a build
  without the feature `svg` (`SvgRefused`, with an
  `SvgGlyphRefusal`) — and, under a profile that forbids
  transparency, one needing an alpha, a soft mask, a group or a blend mode,
  a bitmap's `/SMask` and an `SVG ` scene's translucent or masked shapes and
  images among them (`TransparencyForbidden`, the builder refusing nothing).
  What an `SVG ` element's read passed over is named as the scene names it
  (`SvgWarning`), and nodes the scene writer could not write
  (`SvgNodesUnwritten`), the rest drawn. A composite is
  its mode's construct, over the region it paints inside: `CLEAR` nothing,
  `SRC` and `DEST` the one paint, `SRC_OVER` and `DEST_OVER` the two one
  over the other; the `IN` and `OUT` modes the paint they keep, in an
  isolated group of its own, under an `/S /Alpha` soft mask of the other's
  group, through a `/TR` of `1 − x` for `OUT`; and the fifteen blend modes
  an isolated group holding the backdrop and then the source's own group
  under the `/BM` of the same name, registered once a face. Each composites
  in the page's encoded components. The four sums ISO 32000-2's
  transparency has no construct for — `SRC_ATOP`, `DEST_ATOP`, `XOR` and
  `PLUS` — are drawn source-over, the backdrop then the source, and named
  with their mode (`CompositeDrawnSourceOver`); a transform
  that is no number or flattens the plane draws nothing of what it holds
  (`TransformUnusable`); and what the graph's reader tolerated or refused is
  passed on (`Read`), a refused table drawing nothing and the rest drawn.

- **Shaped values into a form field.** `tinker_pdf_cos::Font::program` walks
  `/DescendantFonts` → `/FontDescriptor` → `/FontFile2` (or `/FontFile3`, or
  `/FontFile`) and returns the stream's *address*, so `fill.rs`, which reaches
  its font through the AcroForm `/DR`, has an outline to shape against and not
  only a width. Where the `/DA` font is composite, horizontal, and embeds an
  sfnt, a field's value is shaped and written as a `TJ` run in visual order —
  under `/Identity-H`, under an embedded CMap stream, and under a predefined
  registry CMap where this build compiled its table in, because
  `CMap::code_for_cid` inverts the encoding and verifies each candidate
  forwards before answering. Three more fonts shape: a **vertical** CMap,
  shaped as a column by the shaper's vertical plan with every run upright
  and `vrt2` turned on, and written at each CID's own `/W2` displacement with
  what `GPOS` changed — `vkrn` among it — written over that as `TJ` numbers
  down the column and a text matrix across it; a **bare CFF** under a
  `CIDFontType0`, wrapped per line in a
  synthesised sfnt whose `cmap` is the font's `/ToUnicode` read backwards and
  checked forwards (`CMap::code_for_unicode`) and whose `hmtx` is `/W`; and a
  **simple TrueType** font, each glyph written as the lowest byte its encoding
  reaches it by, so `GPOS` reaches the field. Everywhere else the single-byte
  path stands and every character it could not write is named by
  `WarningKind::FieldCharacterUnrepresentable`, against the field's own
  object; a registry CMap in a `cmap-predefined`-off build is refused with
  `WarningKind::PredefinedCMapApproximate` against the field first, so the
  missing table is not mistaken for a missing glyph — see
  [forms.md](forms.md).

- **A paginated Arabic book.** Drawing walks the same segments measurement
  does (`paint::face_runs`, `css-fonts-4` §5.3 resolved **before** shaping,
  because a glyph index means nothing outside its own face), and an embedded
  face's segment is shaped whole, so a paragraph is measured through the
  shaper and drawn through it too — two measurement paths disagreeing is what
  `metrics.rs` warns about. `crates/tinker-pdf/tests/epub_shaped.rs` pins it:
  joined forms, the line drawn from its last letter, a render fingerprint, and
  a page-level assertion that the line was measured the way it is drawn.
  `epub_reftest.rs` carries the EPUB tier's right-to-left pair.

- **Rule L2 is applied at two levels, not one**: inside a face segment, and
  across the segments of a right-to-left run, which are drawn in reverse with
  each keeping the glyph order its own shaping gave it, so a right-to-left
  line whose characters need two faces is not drawn as two left-to-right
  pieces. `epub_shaped.rs` carries a two-face fixture for it and a
  left-to-right control beside it, because a build that reversed every
  multi-face run would pass the first and set every English sentence with a
  fallback character in it backwards. A **standard-14** segment has no sfnt to
  shape against and is written a code at a time: `paint::coded_order` puts a
  segment holding a right-to-left character in L2's order first
  (`epub_fallback.rs`); one holding none is written as typed at any level, a
  right-to-left `inside` marker's `1. ` among them. That leaves the `.,`
  between two right-to-left words drawn as typed and read back reversed, a
  known limit. A letter and the nonspacing marks after it are one unit, the
  marks drawn after the letter in either direction. With no `GPOS` to
  position a mark, the painter states where it stands: a mark has no advance
  (the overflow font measures one at zero, `paint::standard_width`, in layout
  and in its `/Widths`; the Liberation stand-in's have none), takes no
  `letter-spacing` of its own (a letter and its marks are one typographic
  character unit, `css-text-3` §10.2, in layout and every painter alike), and
  is drawn inside its letter's box, its own box ending a millionth of an em
  past where layout measured the letter to end — a stand-in's letter carrying
  a mark is drawn where layout put it, a piece of its own — in one text object
  with the rest of its slice (`PageBuilder::text_pieces`), where ruling 14
  reads it with its letter at every size and spacing [epub.md](epub.md) lists,
  four to a letter as well. The overflow font is written at no word spacing, a
  text object of its own at `0 Tw` and a piece of one as
  `PieceText::UnspacedCodes`: its code 32 is a character of the book's, and
  9.3.3 moves every glyph after a single-byte code 32 by `Tw`, so written at
  the run's word spacing it would draw them a word spacing off where layout
  put them, over the next glyph under `word-spacing` or justification, with
  marks or none ([epub.md](epub.md)). A run that ends on a mark
  is cut past half an em and a millionth of spacing; after a simple font's
  letter alone, past half an em or at it by a last place, and after a
  stand-in's, within half a thousandth of an em of it by its `/W`'s rounding.

  Two classes of limit are named with their arithmetic, measured on synthetic
  books and pinned in [epub.md](epub.md). **A**, at a spacing within a
  thousandth of an em of half an em: there a run boundary is cut or not by the
  last place of a reader's sum and a painter's, marks or none
  (`<p dir="rtl">كَتَبَ كتب …</p>` at `0.5em` reads as its mark-free twin
  does). **B**: a pointed paragraph breaks its lines where the unpointed
  paragraph does, and a line so broken can fall into one of ruling 14's named
  limits, as the unpointed paragraph's does.

  **And a third level: the visual line.** `flow.rs` breaks lines over logical
  text and resolves no levels, so a right-to-left line made of two styled
  spans arrives as two runs laid left to right in the order written.
  `paint::visual_lines` resolves UAX #9 over each visual line's whole text
  after layout and lays its runs out again in L2's order, each at its own
  measured width, so the line's extent and alignment do not move; drawing,
  links and tags all read the one placement. A line is consecutive runs whose
  ends meet on one baseline, which is how `flow.rs` places a line; a line with
  no right-to-left character is not touched. Inside a run, the pieces
  `word-spacing` cuts it into (every justified line but the last) are laid in
  L2's order too, each paying its space where the space is drawn.

- **Shaping across a span.** A styled span is a run of its own, and a run
  shaped alone sees nothing either side of it: a word with a coloured letter
  would be drawn as isolated letters, and a glyph its neighbour positions — a
  mark, the second glyph of a pair — would lose the offset. The painter shapes
  each run against up to eight characters of its logical neighbours where
  they **touch it on its line** and resolve to the same embedded face
  (`Fonts::set_contexts`), and draws only its own glyphs, placed relative to
  the first of them. A context in the other direction, which could put its
  glyphs between the run's own and overprint the neighbour, is not taken:
  such a run is shaped alone.

  **And layout measures each run in that context**, so a context that changes
  an advance — a joined form wider than the isolated one, a pair that kerns —
  is seen by the line breaker rather than left between the run and the next.
  The `Shaper` seam in `tinker-pdf-layout` takes a context
  (`Shaper::shape_in`, with a default that ignores it for every provider
  that has none): each run's painted neighbours on its line, text and face
  request, the line's ends and atomic boxes and generated content stopping
  it, and the slices the line breaker measures between break opportunities
  take the rest of their own span as theirs. `BookMetrics` applies a
  neighbour only where both sides of the boundary resolve to one embedded
  face and shapes the run with up to eight of its characters either side —
  `one_embedded_face` and `CONTEXT_CHARS` are the painter's own — keeping its
  own glyphs. `epub_shaped.rs` holds a kerned pair across a span (`V` 5.4 pt
  after `A`, a 500-unit advance less 200 at 18 pt), a joined form wider than
  the isolated one (12.6 pt each, not 9), the line breaker setting four
  kerned words on a measure the unkerned ones overflow, and a mixed-direction
  line cut and measured in one context; `tinker-pdf-layout/tests/shaper.rs`
  holds the seam with a provider whose answer depends on its neighbour.

  **A run that mixes directions is cut at its line's level boundaries**
  (`paint::split_at_levels`). A run is one element's text on one line, and
  `a ب<span>ح</span>م b` is three runs of which two mix directions. The line's
  whole text is resolved, every run is cut wherever the level changes inside
  it, and each piece takes its share of the run's measured width — the run
  shaped once, as layout shaped it, each glyph's advance to the piece its
  cluster starts in, the last piece taking what the others leave — so the
  line's extent does not move. A character X9 removes takes the level of the
  one before it, so a joiner does not cut its word. A slice shaped with a
  context is shaped in its **own** paragraph direction, so ` b` after an
  Arabic word its line draws before it is not shaped as part of a
  right-to-left paragraph. `epub_shaped.rs` holds the positions against the
  face's `hmtx` and UAX #9's levels worked out by hand.

  **The levels are the paragraph's, not the line's.** A visual line resolved
  as a paragraph of its own would resolve a weak or neutral character at its
  start or end against `sos` or `eos` rather than the strong character on the
  line before or after, and where a line wrapped would change its order:
  `abc (de` in a right-to-left paragraph would draw `de(` on its second line
  where unwrapped it draws `(de`. Layout numbers the bidi paragraph every run
  is set in (`TextRun::paragraph`: a block's inline content up to a forced
  break of `Bidi_Class` `B` — a preserved newline, CR, NEL or U+2029, and not
  a U+2028 line separator, which ends the line and not the paragraph,
  `css-writing-modes-3` §2.4), and the painter resolves each paragraph once
  over every line of it, across pages, and takes each line's levels from
  `Paragraph::line` — X1 to I2 the paragraph's, L1 and L2 the line's
  (`a_wrapped_line_is_ordered_by_its_paragraphs_levels`). The white space a
  line's end hangs is in no run and so not in the resolved text; it is a
  neutral that L1 resets anyway. A line whose runs are not all of one
  paragraph — an inline block's own text touching the line it sits in — is
  resolved by itself.

  **The paragraph's level is the block's `direction`, and an inline box's
  `unicode-bidi` opens one** (`css-writing-modes-3` §2), so a left-to-right
  paragraph whose line begins with an Arabic word is not laid out right to
  left. A run carries its paragraph's direction and the embeddings its inline
  ancestors open (`TextRun::paragraph_rtl`, `TextRun::embeddings`), and the
  line is resolved with those as `LRE`/`RLE`/`LRI`/`RLI`/`FSI` …
  `PDF`/`PDI` written into the text UAX #9 reads and nowhere else, two
  sibling boxes' isolates told apart by the box that opened each. A cut piece
  remembers its level (`TextRun::bidi_level`) and is drawn and shaped in
  that level's direction: a run of neutrals has no strong character to say
  which way it reads, and read by its own text the space and `!` ending a
  right-to-left paragraph would be drawn ` !`. A `plaintext` block's
  paragraphs ask the metrics provider for their first strong character
  (`Metrics::first_strong`), which `BookMetrics` answers from the vendored
  `Bidi_Class`.

- **A book's feature settings reach the shaper.**
  `tinker_pdf_shape::Shaper::with_settings` switches features on or off
  **over** the plan a run gets, where `with_features` replaces it: a feature
  set to `0` leaves every stage it is in and the positioning list, and one set
  on that the plan lacks joins the last substitution stage and the
  positioning list — both, a tag saying nothing about which table holds its
  lookups — so a joining run asked for `smcp` keeps its staged forms. The last
  setting of a tag wins. The EPUB path hands it `font-kerning: none` as `kern`
  off and `font-feature-settings` after it, `css-fonts-4` §7.2's order,
  through the run's `FontRequest`, so layout measures with the settings the
  painter draws with. A setting above one is an alternate index this crate's
  alternate substitution does not take, and is refused before it arrives.

- **`GPOS` offsets reach the page.** `PageBuilder::glyphs` writes one hex
  string at one origin, which would put a mark where its advance put it
  rather than where its anchor does, so the EPUB painter draws through
  `DocumentBuilder::glyph_run` — 9.4.3's `TJ` adjustment per glyph and `Ts`
  for a vertical offset, against the same `/W`-rounded advances the reader
  will use — and `letter-spacing` is folded into those positions rather than
  left to `Tc`. `Tc` is applied per glyph and `flow.rs` measures per
  character, so a ligature or a joined word would otherwise be drawn narrower
  than it was measured.

  A page with no mark draws the same bytes whether offsets are carried or
  dropped, so `epub_shaped.rs` carries a `GPOS` `SinglePos` face whose one
  displaced glyph makes the transport visible to its fingerprint; the anchor
  arithmetic itself is adjudicated by aots and by the `GPOS-3` and `GPOS-4`
  sections.

  In extraction a glyph carries its **baseline** origin — the same transform
  with 9.4.3's rise taken out, computed only when there is a rise — and
  `TextDevice`'s line tests ask that rather than where its ink is, so a rise
  does not start a new line and a base–mark–base sequence stays on one. The
  reported quads and origins are the inked ones.

**What no shaping engine here adjudicates.** Ruling 13 rules out running
another shaper and diffing, so the claim for a script is exactly as strong as
the fixture behind it, and the scripts divide in five, beside a sixth bar that
holds none yet:

| Script | What is behind it |
|---|---|
| Latin, Ethiopic | text-rendering-tests sections `CMAP-1`, `CMAP-2`, `GSUB-1`, `GSUB-2`, `GPOS-1`–`GPOS-4`: 48 cases, 38 of them discriminating against an implementation with no shaper at all |
| Hebrew, Arabic and every other bidirectional script, for **direction only** | `BidiTest.txt` and `BidiCharacterTest.txt` in full — 861 948 resolutions — both again through `bidi::order_units` (the drawing direction for a line given as units), and every visual order `BidiCharacterTest.txt` states read back through `bidi::logical_order`, the entry point text extraction calls (ruling 14). This says the levels and the visual order are right; it says nothing about the glyphs |
| Arabic *shaping* | `SHARAN-1`: six words of Urdu in Nasta‘līq, reproduced glyph for glyph and position for position. It is the corpus's only Arabic-script section, so joining, `rlig` and cursive attachment are adjudicated **for one face of one style of one language**. Naskh, and the vowelled Arabic of a Qur'an, have no fixture here |
| Balinese, Kannada, Tai Tham | `SHBALI`, `SHKNDA`, `SHLANA`: 333 cases in sixteen sections, every one counted. Eleven sections reproduce every case; `SHLANA-1`, `SHLANA-2`, `SHLANA-7`, `SHLANA-8` and `SHLANA-10` are short by exactly the twenty-one cases the vendored face cannot produce, which stay counted (H-146, below). `crates/tinker-pdf-shape/tests/text_rendering.rs`'s `PASSING` holds the number reproduced per section and is a ratchet — it may rise and may not fall — its `WHOLE` names the sections reproduced whole, and its `TRIAGE` says of each case not reproduced whether the glyph *set*, their *order* or only a *position* is wrong |
| Every other Brahmic and Southeast Asian script — Devanagari, Bengali, Gujarati, Gurmukhi, Malayalam, Odia, Sinhala, Tamil, Telugu, Myanmar, Khmer, Lao, Thai, Javanese, Sundanese, Tibetan, Tagalog and the rest — and Syriac, N'Ko, Mongolian, Adlam, Thaana, Mandaic, Hanifi Rohingya, Phags-pa | **shaped, and unverified.** The cluster models run over them: the OpenType Indic model's syllables over Devanagari, Bengali, Gujarati, Gurmukhi, Malayalam, Odia, Tamil and Telugu where the face declares the script, and the Universal Shaping Engine's elsewhere, driven by the Unicode properties — and so do the canonical decomposition, which reaches every two-part vowel in Devanagari, Bengali, Oriya, Tamil, Telugu, Malayalam and Sinhala, and the canonical ordering after it. No fixture in either vendored corpus contains a face for any of them, and none in their upstreams or in HarfBuzz's suite is one ruling 13 admits (below). What that produces is deterministic and plausible; nothing in this repository says it is right |
| None yet | **Person-written expectations** (H-64): `crates/tinker-pdf-shape/tests/person_written.rs` reads every case a reader of a script wrote under `data/person-written`, in the format [design/shaping.md](../design/shaping.md)'s *Person-written expectations* fixes, refuses one without its provenance, shapes it through `Shaper::shape_text` and holds it glyph by glyph — each glyph, its cluster and where it is drawn, exactly. `PERSON_WRITTEN` is its per-script ratchet and is empty: no case is delivered, so no script has left the row above |

How the cluster model orders a syllable, each rule held by the sections
above:

- **The halant does not move the reordering insertion point.** A pre-base
  vowel goes in front of the whole conjunct, not in front of the consonant it
  attaches to: `SHBALI-2/1` — `KA ADEG-ADEG PA TALING` — expects the taling
  first.
- **The reordering permutation is computed over the glyphs**, through a USE
  category carried on each one from the character it came from, so it holds
  in the clusters where a substitution has changed their number — exactly the
  clusters where reordering matters.
- **Canonical decomposition**, of Brahmic characters that have one, from
  `UnicodeData.txt` field 5 fully expanded at build time.
- **Canonical ordering**, after the decomposition: each run of characters
  whose `Canonical_Combining_Class` (field 3) is not 0 is sorted by class,
  stably, the Unicode Standard's §3.11 Canonical Ordering Algorithm, so a
  Brahmic run reaches the cluster model in NFD wherever the face draws every
  part, and two texts canonically equivalent shape alike. A run the ordering
  changes takes its smallest cluster, as a reordered syllable does. The
  owner's ruling lets it stand only where it loses no case `PASSING` counts
  (H-145, [rulings.md](../rulings.md) ruling 23); the corpus's cases typed out
  of canonical order, Tai Tham class-230 marks before `SAKOT`, are named in
  `crates/tinker-pdf-shape/tests/text_rendering.rs`'s
  `OUT_OF_CANONICAL_ORDER`, and
  `the_cases_typed_out_of_canonical_order_keep_their_rows` holds each to its
  fixture.
- **`rphf` asks whether the syllable has a base for the repha**: a
  word-final `RA` + halant is a dead consonant and not a reph (`SHKNDA-2/7`),
  in a syllable the Universal Shaping Engine's plan shapes as in one the
  OpenType Indic model does.
- **Two pre-base characters in one syllable come out in the reverse of the
  order they were typed.** Tai Tham `SHLANA-6/2` and `SHLANA-6/4` each have
  `U+1A55 CONSONANT SIGN MEDIAL RA` beside a pre-base vowel, and keeping their
  order costs cases across two sections, so the reversal stands on evidence
  rather than on a default.

What it does **not** do, each named so it is a backlog and not a mystery:

- **Tai Tham's residue is one glyph and six positions, and the face cannot
  draw either.** `TestShapeLana`'s gid311 (`uni1A78`) is expected where this
  crate produces gid314, the glyph `cmap` gives U+1A7B, in fifteen cases, and
  the fixtures draw gid311's outline there. No sequence of the face's lookups
  — under any script, language system or feature, every alternate taken and
  every context set aside — puts gid311 in a buffer that starts as those
  texts' glyphs. Six more cases — `SHLANA-1/35`, `SHLANA-2/7`, `SHLANA-2/35`,
  `SHLANA-10/28`, `SHLANA-10/29` and `SHLANA-10/4` — have the fixture's
  glyphs in the fixture's order, and draw a mark the fixture draws
  unattached, at the pen with no offset, where the face's lookup 1 under
  `mark`, the only lookup that attaches it, attaches it to its base; that
  lookup applies as ISO/IEC 14496-22 states, no mark lookup of the face
  attaches the mark where the fixture draws it, and cases of the same shape
  attach in their own fixtures, so no positioning change draws the six. The owner's ruling on a case the vendored face cannot
  produce is that nothing is declined (H-146, [rulings.md](../rulings.md)
  ruling 23): the twenty-one stay in `TRIAGE` in
  `crates/tinker-pdf-shape/tests/text_rendering.rs`, each with the trace's
  reason beside it, and in `PASSING`'s shortfall, so `SHLANA-1`, `SHLANA-2`,
  `SHLANA-7`, `SHLANA-8` and `SHLANA-10` are not whole, and none of the six
  is spent from `WITHIN_TOLERANCE`'s one unit.
  [design/shaping.md](../design/shaping.md)'s *FT-08.1's causes, and what
  closes each* holds the trace.
- **UAX #29 in a column.** The grapheme cluster UAX #50 orients is read as a
  base and the characters after it that are marks (`General_Category` `Mn`,
  `Mc`, `Me`) or of the `Inherited` script — the joiners and the variation
  selectors among them. The rest of UAX #29 is not computed: of what that
  leaves out, an emoji tag sequence is cut, its tag characters (`R`) standing
  sideways after their upright base, while a Hangul syllable sequence and a
  regional-indicator pair are upright on both sides and are not.
- **`Tr`'s rotated fallback.** A `Tr` character whose face has no vertical
  form stands upright with its horizontal glyph. CSS Writing Modes 3 §5.1.1
  does not expect a layout engine to synthesize the fallback, and the itemizer
  sees text and no face.
- **Kerning's two exceptions for proportional metrics.** The registry asks
  that `vkrn` stand off, by default, from the glyphs a face's `vpal` covers
  where `vpal` is off and the face has no `vapk`, and `kern` likewise from the
  glyphs `palt` covers. Neither is applied: `vkrn` runs over a whole column
  and `kern` over a whole line, and a caller switches either off.
- **Vertical shaping is unverified.** No face in either vendored corpus
  carries a vertical feature or vertical metrics, so every vertical test is a
  synthetic face whose expected glyphs and positions the test computes from
  the tables it wrote: it shows the reading in `design/shaping.md`'s
  *Vertical shaping* is the one applied, not that the reading is right. H-64's
  person-written fixtures are what would say so.

**A `cmap` subtable in its format's order is bisected, and one out of order
is read as written.** `glyph_for_char` chooses its subtable at a face's first
lookup and keeps the choice, with whether the subtable's entries are in the
order the format requires: format 4's end codes ascending, format 12's and 13's
groups ascending, disjoint and each well formed, and every entry readable. In
that order the entry a scan from the start stops at is the one a bisection
finds, so a lookup bisects and gives the same glyph for every code; a subtable
a broken producer wrote out of order is scanned, so its first matching entry
still wins. An embedded CMap's `bfrange` and `cidrange` ranges are read the
same way, checked after the CMap is parsed and again after it inherits a
parent's: in ascending, disjoint order a lookup bisects, and otherwise the
first range written that holds the code wins, as the precedence of a single
over a range and of the child's ranges over the parent's requires. So mapping
every character of a long text through a subtable of many segments costs work
in proportion to the text and the logarithm of the subtable, where a scan of
every segment for every character was their product.

**A `cmap` of format 13 is read**, the many-to-one range format: the same
groups as format 12 and the same glyph for every code in the range rather than
an offset into a run. `CMAP-4` is what adjudicates it: it is a capability built
against a published conformance fixture rather than against measured demand,
on a decision the [roadmap](../ROADMAP.md) records, and
`crates/tinker-pdf/tests/cmap_census.rs` counts what the corpora carry.

**A Macintosh subtable is not indexed by Unicode, and is not read as though it
were.** Platform 1 is the classic Mac OS and its subtables are byte maps in a
legacy encoding named by the subtable's `language` field. Below U+0080 every
one of those encodings agrees with ASCII; above it they do not, so
`glyph_for_char` returns `None` there rather than the wrong glyph. That is a
refusal a caller can fall back from, where a silent mis-mapping would not be.

What would lift the refusal is the conversion table for the encoding the
language field names, and this repository does not carry one: Apple's published
mapping files disclaim warranty and grant no redistribution rights, so they
have no SPDX identifier `deny.toml` allows and `cargo xtask vendor` would
refuse them. That is the limit the ICC's own profile files meet too (NG-03,
where the engine's sRGB profile is computed from IEC 61966-2-1 instead), and
it is recorded in the [roadmap](../ROADMAP.md)'s named non-goals rather than
left as owed work.

**A `cmap` of format 2 is read**, the high-byte mapping the legacy CJK
encodings use: a 256-entry key array says, for each first byte, which subheader
reads the byte after it, with key 0 meaning the byte stands alone. That is how
a mixed one- and two-byte encoding is written as one table.

What a format 2 subtable means depends on its platform. On a legacy one —
(3, 3) Windows PRC, (1, 25) Macintosh Chinese simplified, (1, 0) Macintosh
Roman — it is a byte map, and reaching it from a `char` needs the same
conversion table the Macintosh row above does not have. On a Unicode one —
(3, 1) Windows Unicode BMP and (0, 3) Unicode BMP — it is indexed by the
scalar value directly: the high byte selects the subheader and the low byte
indexes within it, which works for the BMP as well as for GBK, and
`glyph_for_char` scores (3, 1) and (0, 3) above everything but (3, 10).

Two more are refused inside `tinker-pdf-shape`, for ruling 13's reason rather
than for want of code: **Syriac's Alaph**, which selects `fin2`, `fin3` and
`med2` in place of `fina` by its `Joining_Group`, and the **topographical
features of a joining Brahmic script**, which would need the four joining masks
on a run that computes syllables instead. Neither has a fixture in either
vendored corpus, so implementing either would be adding behavior nothing here
could show was right.

**Nothing outside the vendored corpora is admissible.** Unicode's
text-rendering-tests at `26cfb96` — the commit vendored here — has no shaping
section beyond those already vendored (`SHARAN`, `SHBALI`, `SHKNDA`,
`SHLANA`, and AAT's `MORX`, which `tests/text_rendering.rs` runs, and
`MORT`, which it declines by name, its table a stated non-goal); every
other section tests a font format (`AVAR`, `CFF`, `GVAR` and the like). HarfBuzz's suite at `3c4d303` has in-house cases in
eighteen of the scripts this page lists as unverified — one of them Syriac,
none Sundanese, N'Ko, Thaana, Mandaic, Hanifi Rohingya or Tagalog — and none
of them can be a fixture here, for two reasons that each suffice. Their
expected glyphs and positions are **recorded by running `hb-shape`**
(`test/shape/record-test.sh`), so adopting them would make another shaper's
output the expected answer, which ruling 13 forbids by name;
text-rendering-tests and aots are admissible because a person wrote their
expectations. And the faces carry no licence to vendor under: of the ones
those cases use, two state an open licence in their `name` table, and several
are macOS system faces the HarfBuzz repository does not contain either.
HarfBuzz's own `aots` and `text-rendering-tests` directories are the two
corpora already vendored here. So every name stays on the list.

## Refused by name

| What | Typed variant | Why (one line) | See |
|---|---|---|---|
| Shaping **while reading a PDF**: `TJ` arrays are honored as written | none — the producer positioned every glyph and re-shaping them would be wrong | Permanent; shaping to *produce* a document is `tinker-pdf-shape`, above | [shaping](../design/shaping.md) |
| What a **Graphite** description asks that this crate refuses — a table it cannot read, a `Silf` of no description, a pass, code that fails its check, an attachment cycle, a ceiling reached | `tinker_pdf_shape::Warning::Graphite { refusal }`, once a run, naming what `graphite::Refusal` names; the rest of the run is shaped, and a run whose description cannot be taken is shaped by the face's `cmap` and `hmtx` alone | Rulings 1 and 10: every count a description states is bounded and every refusal named | [shaping](../design/shaping.md), *Graphite shaping*; [ROADMAP](../ROADMAP.md) FT-07d |
| An AAT table this crate does not run, on a face with no readable `GSUB` or `GPOS`: a `mort` with no `morx` or `Silf`, a `morx` it cannot read — a version other than 2 or 3, or a header cut short — or a `kerx` it cannot read — a version other than 2, 3 or 4, or a header cut short; and, in a run shaped at a size, a `trak` it cannot read — a version other than 1.0, a format other than 0, or data past the table | `tinker_pdf_shape::Warning::TableNotRun { table: mort }`, `{ table: morx }`, `{ table: kerx }` or `{ table: trak }`, each once a run; the run is not substituted, not kerned or not tracked by that table — shaped by the face's `cmap` and `hmtx` alone where it was the face's only one | `mort`, the table `morx` extends, is a stated non-goal and stays refused, and a face carrying both is shaped through its `morx`, the manual having it ignore the `mort`; a `morx`, `kerx` or `trak` that cannot be read names nothing to run; a face carrying `GSUB` or `GPOS` as well shapes through them as before | [shaping](../design/shaping.md), *AAT shaping*; [ROADMAP](../ROADMAP.md) FT-07c |
| A `FeatureVariations` this crate does not read — a major version other than 1, or past its table — and a record it cannot read at a position: a condition of a format other than 1, a condition on an axis past the face's, a set or a condition past the table, or a matching record's substitution table of another major version, out of ascending order of feature index or naming an alternate table past it; and a selection that reads `Limits::max_variation_reads` entries | `tinker_pdf_shape::Warning::FeatureVariationsNotRead`, `VariationRecordRefused { record }` — the first record of a run — and `VariationBudgetExceeded`, each once a run; the table's features resolve through the next record that holds, or its feature list as written | The chapter has a condition of an unrecognised format fail its set, a record with an invalid axis index ignored and one whose substitution table's version is unsupported rejected; a walk a hostile table makes long is bounded (ruling 1) | [shaping](../design/shaping.md), *Variation-aware shaping* |
| `GDEF`'s item variation store refused by the variation reader, or of another axis count than the face's, a delta set a value names past it — an outer index past its subtables, an inner one past a subtable's rows — and a run that reads the store past `Limits::max_variation_reads` | `tinker_pdf_shape::Warning::VariationDataRefused { table: GDEF, error }` — the first of a run — and `VariationBudgetExceeded { table: GDEF }`, once a run; each such value keeps the table's own | The reader's refusal is the one FT-05 gives every client of the store, named with its reason; a store whose regions and rows a hostile face makes long is bounded (ruling 1) | [shaping](../design/shaping.md), *Deltas, in integers* |
| A run's advances at an instance from an `HVAR` the variation reader refuses — its header, its store, its advance map or a delta set past them — or a `gvar` it refuses, or a glyph's phantom points it refuses; and a run whose phantom points or `HVAR` store read past `Limits::max_variation_reads` | `tinker_pdf_shape::Warning::VariationDataRefused { table: HVAR or gvar, error }` — the first of a run — and `VariationBudgetExceeded`, once a run; each such glyph takes `hmtx`'s advance | The reader's refusal is FT-05's, named with its reason; the work a hostile `gvar` asks of a run is bounded (ruling 1) | [shaping](../design/shaping.md), *A run's advances* |
| A `kerx` at an instance whose face's `gvar` the variation reader refuses, or a glyph's points it refuses for an attachment; and a run whose `kerx` vectors or moved control points read past `Limits::max_variation_reads` | `tinker_pdf_shape::Warning::VariationDataRefused { table: gvar, error }` — the first of a run — and `VariationBudgetExceeded { table: kerx or gvar }`, once a run; a vector kerns by its default, a glyph's control points are its stored ones | The reader's refusal is FT-05's, named with its reason; the work a hostile `kerx` or `gvar` asks of a run is bounded (ruling 1) | [shaping](../design/shaping.md), *Variation vectors* |
| An `fvar` or `avar` the variation reader refuses, on a face whose `GSUB` or `GPOS` carries a `FeatureVariations` or whose `GDEF` carries an item variation store, or one shaped at coordinates | `tinker_pdf_shape::Warning::VariationDataRefused { table: fvar, error }`, once a run; the face is shaped as one that does not vary | FT-05 draws such a face at its default, and its variation data has no axes to be read against | [shaping](../design/shaping.md), *Variation-aware shaping* |
| A `JstfMax` lookup of contextual positioning — type 7 or 8, once an extension is followed — or of no `GPOS` type, or whose offset is NULL or its header past the table; a `JSTF` language system of more priorities than `Limits::max_jstf_priorities` (64); and a kashida extender past `Limits::max_glyphs` | `tinker_pdf_shape::Warning::JstfMaxLookupNotRun { priority, lookup }`, the priority's other lookups run; `Warning::JstfPriorityBudgetExceeded`, once a call, the priorities past the ceiling untried; `Warning::KashidaBudgetExceeded { glyph, cluster }`, once a call, it and every extender after it not inserted | The `JSTF` chapter excludes contextual positioning from a `JstfMax`, whose lookups index no list a nested lookup could name; each priority tried re-shapes the run once, so the count is how often a hostile face could make one line be shaped (ruling 1) | [shaping](../design/shaping.md), *Justification* |
| A `kerx` attachment action naming a glyph's control points — or its anchor points where the face carries no `ankr` — on a CFF face | `tinker_pdf_shape::Warning::NoControlPoints`, once a run; the glyph is not attached | A CFF face's outlines are not numbered points, so there is no point to put on another; coordinates and `ankr` anchors attach on it | [shaping](../design/shaping.md), *AAT shaping* |
| A CFF that calls a subroutine it does not carry, whose subroutine calls itself, or that declares `CharstringType 1`; or one whose flattening a kept glyph refuses — a run that meets the reader's stack, transient-array, depth or operation bound, that does not end in `endchar` or reads past it or past the end of a body, a flattened charstring past 65 535 bytes, or flattened charstrings past the program's own length | `SubsetRefusal::ProgramNotRebuildable`; the whole face is embedded | Each needs the subsetter to invent what the font meant, and a broken subset renders *almost* right | this page |
| A CFF subset that comes out no smaller than the face | `SubsetRefusal::SubsetNotSmaller`; the whole face is embedded | A producer's own subset has nothing left to remove, and the face is also the one it tested | this page |
| A **CID-keyed** CFF under `add_cid_font` whose charset is not one-to-one | `add_cid_font` returns false | 9.7.4.2 reads a CID through the charset, which answers with the first glyph claiming it, so a glyph whose CID another also claims is one no code reaches. A one-to-one charset is accepted and each glyph written as its CID | this page |
| EPUB text past 224 characters outside `WinAnsiEncoding` in one standard face, in a build **without** `bundled-fonts` | `ArchiveWarning::UnrepresentedCharacters` | a simple font has 256 codes and that build carries no face to key a composite font to; with the feature, the Liberation stand-in is embedded as an `/Identity-H` composite font for every character it covers | [epub](epub.md) |
| Symbol and ZapfDingbats when nothing embeds them | `RenderWarning::UnreadableFont`, in a `bundled-fonts` build too; a build with the fallback faces draws each code's character from the face the lookup gives it, by the character its built-in encoding names (above) | No face with their repertoire and metrics is under a licence `deny.toml` admits — URW's base-35 stand-ins are AGPL-3.0 with a font exception — and a text face drawn for a symbolic font puts letters where the document meant arrows. A host's `FontProvider` may supply one | this page |
| A CID the descendant font does not carry | `.notdef` drawn + `RenderWarning::UnreadableFont`; extraction: `TextWarning::UnknownFont` | Drawing whichever glyph the code happens to number is the invisible failure | this page |
| A glyph of an unembedded font, which no font-level substitute draws, of a script the reading path reports — one that joins, forms conjuncts or draws a character before the one it follows, and Duployan, SignWriting and Egyptian Hieroglyphs — where a fallback face covers it | `.notdef` drawn + `RenderWarning::ScriptNotDrawn { font, script }`, `script` its ISO 15924 code | The reading path draws a glyph a character at a time at the producer's position, unshaped, which would draw such a script unjoined or out of order | [design](../design/fallback-faces.md) |
| A predefined CMap name outside Adobe's registry | `WarningKind::PredefinedCMapUnknown` | A guessed codespace mis-splits the string, so glyphs *and* advances go wrong silently | [rulings](../rulings.md) ruling 10 |
| Registry CID tables in a `cmap-predefined`-off build | `WarningKind::PredefinedCMapApproximate`, `CMap::is_approximate` | Codespaces still ship so strings split right; the CIDs are admitted guesses | this page |
| A `usecmap` parent that cannot be resolved | `WarningKind::CMap(cmap::Warning::ParentUnresolved)` | The child keeps what it declared itself rather than inheriting from nothing | 9.7.5.3 |
| A `usecmap` chain past 4 links, or one that revisits a source | `cmap::Warning::ParentChainCapped`, `cmap::Warning::ParentCycle` | The names come out of the document; being finite is the property that matters (ruling 1) | [rulings](../rulings.md) |
| A truncated CMap mapping section | `cmap::Warning::SectionUnterminated(Section)` | What parsed is kept and the section is named, so partial coverage is visible | [rulings](../rulings.md) ruling 10 |
| What the `/W` or the `/W2` of a composite font says past `limits::MAX_ARRAY_LEN` numbers, those of a list counted for each entry that names it | not read, `WarningKind::FontWidthsTruncated`; the CIDs it speaks of have what was said of them before, or the default | One list may stand behind any number of entries, and a CID has one width | 9.7.4.3 |
| An `sbix` graphic of type `mask` or `pdf `, or of any type but `png `, `jpg ` and `tiff` | `SbixRefusal::GraphicType` | The sbix chapter's *Glyph data* names `mask` and `pdf ` as not supported in OpenType, and defines no other | [design](../design/colour-fonts.md) |
| A `CBDT` glyph in EBDT's format 3 or 4, which the EBDT chapter says OpenType does not support, or in a format no chapter defines; an inherited format in a strike whose bit depth is not 32; a composite nested past eight levels or of more than 256 components | `CbdtRefusal::DataFormat(n)`, `BitDepth(n)`, `ComponentLimit` | The obsolete and Apple-compressed formats have no definition to read; a monochrome or greyscale strike is no colour bitmap; a nesting a face can make endless is bounded (ruling 1); the glyph is drawn as its next table | [design](../design/colour-fonts.md) |
| A gzip-encoded `SVG ` document that inflates past `MAX_SVG_DOCUMENT` (16 MiB), or that RFC 1952's reader refuses | `SvgRefusal::TooLarge`, `SvgRefusal::Gzip` | A few kilobytes of deflate inflate to gigabytes (ruling 1), and a document cut short or read past a failed check is a different picture, so the glyph is left to the next table that describes it | [design](../design/colour-fonts.md) |
| A COLR version 1 gradient whose colour line names the text's own colour, written into a document | `ColourWarning::ForegroundStop` | A glyph's procedure is shared by every run that shows it, so it cannot state the colour a run is shown in, and the CPAL chapter's interpolation of that colour in linear light has no construct that leaves it unstated; the glyph is drawn as its next table, a glyph with a fill missing being a different picture | [design](../design/colour-fonts.md) |
| A COLR version 1 composite in `SRC_ATOP`, `DEST_ATOP`, `XOR` or `PLUS`, written into a document | `ColourWarning::CompositeDrawnSourceOver` | Each sums two terms, and ISO 32000-2's transparency composites one over the other; drawn source-over, the backdrop then the source, until the owner rules how (H-141 (c)) and its own step writes it | [ROADMAP](../ROADMAP.md) FT-06.18 |
| A COLR version 1 graph with no clip box that a fill leaves unbounded, whose walk passes `MAX_DRAWN_PAINTS`, or whose groups nest past the fourteen levels of forms this engine draws below a glyph's own form | `ColourWarning::Unbounded`, `GraphTooLarge` | The chapter forbids drawing an unbounded glyph; a graph of 2^64 paths is a few hundred bytes (ruling 1); content nested past what the interpreter runs would draw nothing and say nothing; the glyph is drawn as its next table | [design](../design/colour-fonts.md) |
| A bitmap glyph, written into a document, whose graphic no decoder reads or that decodes past `MAX_BITMAP_BYTES`, whose strike's data the reader refused, or that nothing places — a strike of no size, a `CBDT` glyph with only vertical metrics in a horizontal run | `ColourWarning::BitmapRefused` with its `BitmapRefusal` | A picture half read is a different picture, and one with no position has no place to be drawn; the glyph is drawn as its next table | [design](../design/colour-fonts.md) |
| The autohinter's zones for a glyph of a script other than Latin, Greek and Cyrillic, and for a glyph no character reaches | none — under `Hinting::FontOrAuto` such a glyph of a face that carries no hints has its stems fitted to whole pixels and meets no zone, its vertical scale unchanged, not degraded | The autohinter measures zones from the reference characters of the three writing systems it knows, and a glyph of another script, or of a face whose `cmap` or names reach no reference character, has none to meet; a later writing system is a row of its own, the small-text judgement a person's | [design](../design/hinting.md), "An autohinter"; [ROADMAP](../ROADMAP.md) FT-04d |

## Verified

- `crates/tinker-pdf-font/src/face.rs` — a CFF of a thousand units to the em and one of
  2048, and an OpenType font of outlines alone, each written as a font and read again: its
  characters, one past the first plane among them, its units, its advances and its reach;
  and an sfnt that keeps every table but its `cmap` and its signature.
- `crates/tinker-pdf-font/src/box_drawing.rs` — the face of the box characters read back
  as the program it is, for a cell of any size: every one of them a glyph as wide as its
  cell and no other character one, each held at sampled points to what its name says, and
  twelve drawings of them held to go on from cell to cell, all along the edges that two
  of their characters share.
- `crates/tinker-pdf-font/tests/complexity.rs` — the parsers held to
  [resource exhaustion](../design/resource-exhaustion.md)'s size-scaling law
  through their counted siblings, in both feature builds: the work of a font
  at four times a size is at most 4.4 times the work at that size — for a
  directory of more tables, a simple glyph of more points, the same glyph
  moved by `gvar` tables that list every point and every third, and a
  composite of more components, a CFF of more glyphs, a longer charstring and more
  subroutine calls, a longer `eexec` section and a Type 1 font of more
  charstrings, WOFF and WOFF 2.0 files of more tables, and an embedded CMap of
  more `bfchar` mappings — and, where a lookup bisects, at most 4.4 times the
  logarithm's growth more, for format 4 and format 12 subtables of more
  segments and an embedded CMap of more `cidrange` ranges, every code of each
  mapped. Each read gives back what was written, alike through the uncounted
  doors, and a subtable and a CMap written out of order still match the entry
  written first.
- `crates/tinker-pdf-font/src/sfnt.rs`, `glyf.rs` and `cff.rs` — vertical
  metrics against synthetic tables: every advance height, side bearing and
  `VORG` origin reads back as written, the last advance repeating past the
  long metrics; a face without `vhea` or `vmtx`, with a count of zero, a
  `vhea` too short for its count or a `VORG` of another major version answers
  `None`; a `vmtx` shorter than `vhea` claims answers `None` past its end; a
  `VORG` beside `glyf` is ignored for the header's `yMax`; a CFF face takes
  `VORG`'s origin, and without one its charstring's top; `VORG` records out of
  order or overcounted are read as written; and `glyf::bounds` reads the
  header as written, bounds an empty glyph at its origin and a missing one
  not at all. The `sfnt` fuzz target asks for each of them.
- `crates/tinker-pdf-font/src/sfnt.rs` — what the measurement API reads, over
  hand-built tables: every scalar a format 0, 2, 4 (in order and out of
  order), 6, 12 (in order and overlapping), 13, (3,0) or Macintosh subtable
  maps, agreeing with `glyph_for_char` on every scalar to U+2FFFF and at the
  top of the range; a subtable that claims more than it holds read as far as
  it holds; `post` names in versions 1.0, 2.0, 2.5 and 3.0, cut short and not
  UTF-8; glyph boxes through both `loca` forms; `head`'s box; the style facts
  of `OS/2` versions 0 to 2, `post` and `head`, the Unicode and code-page
  ranges among them; a collection's faces by index, and every member of a
  two-member collection that shares a table parsing as its own face and
  written out as a lone one, its tables the member's and the whole file
  summing to `0xB1B0AFBA`; `name` records chosen by platform, encoding and
  language, one that does not decode passed over; and a proptest that none of
  them panics on arbitrary bytes or on a directory of arbitrary tables. The
  `sfnt` fuzz target calls each.
- `crates/tinker-pdf-font/src/autohint/tests.rs` — the autohinter's face
  analysis over TrueType faces built byte by byte with stated metrics: the
  x-height from the face's own `x`, which `OS/2`'s `sxHeight` does not move;
  each zone's flat position and overshoot the medians of its reference glyphs'
  extremes, the lower middle of an even count, and a round character that does
  not pass the flat position leaving its zone flat; the standard stems the
  narrowest stem of the first stem character with one, an `l`'s foot serif
  passed over for its stem; a missing or empty reference character giving no
  zone; and Latin, Greek and Cyrillic each measured apart, a glyph two
  systems' characters reach taking the lower's. And its glyph analysis, over
  outlines drawn segment by segment: segments where quadratic and cubic
  contours drew them, in either winding, each straight or round, an edge one
  in fourteen off its axis on it and one in thirteen not, a fiftieth of an em
  the least length; stems where opposite segments overlap by half the
  shorter, are a quarter em apart at most and more than nothing, and are each
  other's nearest, the first of two as near; an edge linked to the zone it
  lies within or a hundredth of an em of, the nearer of two and the first of
  two as near; a diagonal stroke, a ring whose points sit off its extremes and
  a disc wider than a quarter em making no stem; and a hostile glyph held to
  256 segments, an outline of more than 65 536 segments unread and a contour
  past 2^24 units or not finite passed over. And its fitting, every position
  computed in the test from the face's measured zones and stems, at every
  quarter pixel from 8 to 16 pixels an em and each whole size to 160: across
  the baseline, each writing system's x-height on the whole pixel
  nearest it over faces of 1 000 and 2 048 units an em, the zones above it at
  that scale and a round top at its overshoot where that is kept, and a glyph
  of no writing system scaled; horizontal stems whole pixels wide and at
  least one, standing on a zone's edge or centred, a hairline held to a pixel
  and a width within half a pixel of the standard snapped to it, and a stem
  both of whose edges are in zones held a pixel apart; the baseline at 0
  under every flat bottom on it, a D's round-cornered one among them, a round
  bottom at the overshoot where it stands nearer it, and the descender at the
  same scale; points between fitted edges moved linearly and beyond the
  outermost as it moved, a ledge in no zone among them. Along it, over faces
  of 1 000 and 2 048 units an em: vertical stems whole pixels wide and at
  least one, centred, a bar held to a pixel and a width within half a pixel
  of the standard snapped to it, and two stems whose rounding would cross
  held in order; every point beyond the outermost vertical edges moving as
  that edge moved, by under a pixel, with no advance in the outline and every
  position about the unmoved origin; and a glyph with no vertical stem, of a
  writing system or of none, keeping its horizontal positions, scaled, while
  fitted across the baseline. And a fit that cannot be made answering
  `None`; and which TrueType glyphs are the autohinter's: a glyph and a
  composite carrying no program in a face with neither `fpgm` nor `prep`, an
  empty `prep` carrying nothing, and none where the glyph, a component or the
  face carries one. `cff.rs`'s and `type1.rs`'s tests hold a glyph's declared
  stems to be its own under a matrix the fitter refuses, a `seac` glyph's to
  its components', and a CFF and a Type 1 face to be measured through their
  glyph names, a CID-keyed CFF through its `OTTO` face's `cmap` alone, and a
  Font DICT's own scale in its glyphs' outlines.
- `crates/tinker-pdf/src/fonts.rs` — a face described from its own tables:
  the typographic names preferred, weight, PANOSE, family class, ranges,
  italic and fixed pitch from each table that says them, the characters a
  glyph with an outline draws, a WOFF 1.0 container described as the face
  inside it, a table cut short giving nothing for what it held, and a
  two-member collection's members each described and written out as the face
  it was, a member whose directory does not read described as nothing.
- `crates/tinker-pdf-font/src/cff.rs` and `type1.rs` — the style entries: a
  Top DICT and Private DICT written in the test, a real `ItalicAngle` among
  them, read back; every absent one its default; a box of three numbers, a
  `Weight` that is no whole SID or names no string, and a `Weight` from the
  string INDEX; a CID-keyed font's first Font DICT; a cleartext and Private
  dictionary written in the test, `/FontBBox` as a procedure and as an array,
  values that are not what their keys take, a `/Weight` string with escapes
  and a balanced pair, and names that only begin as a key's; and the
  committed `three_glyphs.cff` and `square.pfb`, each the program its test
  builds, and `multiple-master.t1`, none of which states the entries. The
  `cff` and `type1` fuzz targets call both.
- `crates/tinker-pdf/tests/font_metrics.rs` — every answer of the font
  measurement API, for every committed face (the Liberation faces, the
  text-rendering-tests and AOTS faces, and the CFF and Type 1 programs under
  `fuzz/corpus`), held to a reader written in the test that shares no code
  with `tinker-pdf-font`: its own table directory and `head`, `hhea`, `hmtx`,
  `maxp`, `loca`, `glyf`, `cmap`, `post` and `OS/2` readers, CFF INDEX, DICT
  and charset readers with a Type 2 charstring interpreter, and the `eexec`
  cipher with a Type 1 interpreter and TN #5015's blends; a `RAN` line counts
  the faces. The WOFF and WOFF 2.0 containers of a committed face answer as
  the face, `hmtx` transform 1 among them; the Type 42 seeds as the face their
  strings reassemble, a glyph two keys name answering to both, and one cut
  inside its strings refused; a collection built from two Liberation faces
  answers by index and refuses a third; a `DocumentFont` embedding a
  Liberation face answers as its bytes, its `/Length` right and recovered,
  with the warnings unchanged across the measurement and a later read
  reporting what it reports in an unmeasured twin, and a font with no
  program and one whose stream does not decode refused by name. Proptests
  feed the constructors arbitrary bytes and committed faces of every format
  cut short and changed, and ask every answer.
- `crates/tinker-pdf/src/font_metrics.rs` — a drawn shape's box, a curve's
  extreme in it and its control points not; the names a character is read
  from; D.2's set against the font crate's StandardEncoding,
  WinAnsiEncoding and MacRomanEncoding names and characters, transcribed
  apart; the flags' bits; and the constructors' refusals.
- `crates/tinker-pdf-cos/src/streams.rs` — an unrecorded decode records
  nothing, takes nothing from the reads after it, and gives the bytes a
  recorded one gives.
- `crates/tinker-pdf/tests/determinism.rs` —
  `font_measurements_are_stable_across_targets` holds every answer over
  `LiberationSerif-Italic.ttf`, text lengths at fractional sizes among them,
  to one hash on every target ([determinism](determinism.md)).
- `crates/tinker-pdf-font/src/type1.rs` — a two-axis, four-master program
  built in the test, its masters at the corners out of their order and a
  procedure naming `/WeightVector` before the definition, reads its blend
  design as written; instanced at five design vectors, its outline points and
  advance are the masters blended with weights the test computes from the
  design itself, a corner drawing its own master and a coordinate past its map
  clamped and said so; its `/WeightVector` is the default instance, restored by
  `default_instance`, and a refused instance changes nothing; five designs off
  the standard form, and masters other than the weight vector counts, keep the
  default, and a design missing or past the limits is no design; a program with
  no weight vector, or one past sixteen numbers, draws its first master as
  before, as does a blend call of the wrong count; the four- and six-quantity
  othersubrs return their quantities in order; Appendix C's optical-size map
  normalises segment by segment; and the cleartext arrays are bounded. Its
  scanners read no entry past the `closefile` token, though what follows it
  decrypts to one, and a literal `/closefile` or a longer name ends nothing.
- `crates/tinker-pdf/tests/multiple_master.rs` — an `/MMType1` page embedding
  a two-axis, four-master program renders byte for byte, writes the SVG and
  reads the text of a `/Type1` twin whose one master is the instance's
  outlines, blended in `tests/type1_support/` from the blend design: at the
  coordinates its name gives under four spellings, a subset tag among them;
  at the default for a name without coordinates, for one with another number
  and for a `/Type1` dictionary; and at the maps' ends for coordinates past
  them. Each is reported once on the document's warnings with the instance it
  drew, however many renders ask, and a snapshot under `/MMType1` draws as its
  `/Type1` twin and reports nothing. `resources.rs`'s unit tests read the
  design coordinates a name carries by TN #5088's convention, and
  `determinism.rs` fingerprints the page.
- `crates/tinker-pdf-font/src/type42.rs` — a face wrapped as hexadecimal and
  as binary strings, whole, split at a table boundary and inside a table,
  padded and not, mixed, reads back byte for byte; each name reaches its glyph
  through `/CharStrings`, and each code through the built-in `/Encoding` in its
  three forms; every truncation of a program is declined; each refusal is its
  own variant, the caps on nesting and on `/CharStrings` among them; and every
  single-byte change of a program is read without a panic.
  `tests/fuzz_seeds.rs` replays `fuzz/corpus/type42`, which the tests' own
  wrapper writes.
- `crates/tinker-pdf/tests/type42_fonts.rs` — a page whose three fonts embed
  Type 42 programs around a face built in `tests/type42_support/`, a
  `/TrueType`, a `/Type1` and a composite font under the three keys, in
  hexadecimal and binary strings, renders byte for byte as its twin embedding
  the face under `/FontFile2`, unhinted and autohinted, and writes the twin's
  SVG and text; a `/Type1` font reads the program's built-in encoding, and a
  `/TrueType` font over a face with no `cmap` its names; a program cut short
  or reassembling no face draws nothing and reports `UnreadableFont`; each
  font is reported once with its key; a `/CIDFontType0` draws nothing; and a
  save leaves each program whole and named. `determinism.rs` fingerprints the
  page.
- `crates/tinker-pdf/tests/metric_substitution.rs` — metric matching over
  faces built in `tests/matching_support/`, each glyph's outline read to the
  bit from the page's command stream: with the switch on, every code drawn
  through a face whose advances differ from `/Widths` has each point at
  `(x / a) × w` and its advance's end on the stated width exactly, a default
  width fitting nothing, and the page renders and writes SVG as a twin
  embedding the fitted glyphs; off, as a twin embedding the face; an embedded
  program is not fitted; a fitted glyph draws unhinted under the
  autohinter; and the fitted page tiles byte for byte at three scales. An
  upright face takes the descriptor's italic angle, `tinker_pdf_math`'s
  tangent computed in the test, and a face italic by any of its four
  statements is not sheared again, nor any for an angle of zero or past 45
  degrees; lowercase letters and capitals meet `/XHeight` and `/CapHeight`
  from `OS/2`'s heights and from the face's own glyphs' tops, a digit and a
  comma unscaled, a ratio past two and an unstated height scaling nothing;
  and the fit, the heights and the shear compose in the design's order. A
  regular face stands in for a bold font at its stem, the drawn stem the
  descriptor's `/StemV` within 10⁻⁹ em while the pen moves by `/Widths` as
  before; a bold name, a heavy `/FontWeight` held at twice the face's stem, a
  face as heavy as asked and a `/StemV` past half an em are held too.
  `src/matching.rs`'s unit tests hold the arithmetic of each and what each
  declines, the stem measured across overlapping contours, counters and
  curves among it, and `tinker-pdf-shape`'s `unicode.rs` holds `letter_case`
  to every row of `UnicodeData.txt`. `tinker-pdf-font`'s `outline.rs` holds
  `Outline::embolden`: a stem wider by twice the offset and a counter
  narrower by it, over contours of both windings, a counter that would turn
  inside out keeping its points, and curves' control points moving with their
  contour. Its ignored `the_listed_pins_are_the_ones_that_move` draws every
  pinned page the other suites draw through a substitute, from their own
  builders (`tests/surface_support/`, `tests/embed_support/`,
  `tests/render_support/`), off and on, and holds each to the design's list
  of the pins the switch would move by default.
  `the_determinism_page_is_emboldened_scaled_fitted_and_sheared` holds each
  glyph of `determinism.rs`'s `metric_matched` page to the design's
  arithmetic; `determinism.rs` fingerprints that page on every target.
  `an_embedding_of_a_fitted_face_draws_as_the_document_drew` saves that page
  and one drawn through a bare CFF with their faces embedded and
  `SaveOptions::metric_matching`, and holds each glyph of the reopened
  document, the switch off and on, within half a font unit a point of what
  the document drew and each embedded advance to the stated width;
  `tinker-pdf-font`'s `subset.rs` and `cff_subset` hold a glyph handed an
  outline to be written from it, at the nearest unit and at 16.16, and a
  composite or `seac` glyph built of one to decline the cut.
  `tpdf`'s `tpdf_asks_for_metric_matching` holds the CLI's default, its
  `--metric-matching on|off` and the setting every opened document carries,
  and `xtask`'s `the_face_bearing_runs_ask_for_metric_matching` the corpus
  runner's face-bearing runs asking for it.
- `crates/tinker-pdf-shape/tests/vertical.rs` — vertical shaping. The
  compiled `Vertical_Orientation` against the vendored file at every code
  point; a column of CJK, Latin and Mongolian cut by orientation, clusters
  with enclosing and combining marks, joiners and selectors among them; and,
  against synthetic faces whose expected glyphs and positions the test
  computes from the tables it wrote, an upright run's `vert` and `vmtx`
  metrics, a synthesized em box and its warning, `vrt2` in `vert`'s place,
  a sideways run's line plan and `vrtr`, Mongolian joined sideways and
  isolated upright, `vkrn` down a column, `vhal`, `vpal` and `valt` with
  their interactions, a mark on its base and a cursive join down a column,
  each anchor pair drawn at one point. A variable face's column is held at
  two instances to the heights, origins and half widths the test computes
  from its deltas, through a face for each place a metric comes from —
  `HVAR`, `VVAR`, the phantom points and a `VORG`, with each other and
  without — and at the default instance to the column of the same face with
  no variation tables; every glyph of FT-05's committed `glyf` face, through
  its `VVAR`, through its phantom points and through a `gvar` that moves an
  origin and a top apart, and of its CFF2 face given a `VVAR` over a `VORG`,
  to the static instance's; and a `VVAR` or a `gvar` refused or past the
  budget to one warning and the face's own metrics. The `shape_text` fuzz
  target shapes every paragraph as a column too, as its face stands and at
  its extremes. Its face assembler, `tests/column_face`, is shared with
  `fingerprints.rs`, whose
  `vertical_shaping_is_stable_across_targets` hashes columns of mixed
  orientation through faces built there — ideographs and kana upright with
  their `vert` and `vrt2` forms, a cursive join, `vkrn` and a mark; Latin,
  digits, a Hebrew word and Mongolian sideways; the comma's heights under
  each setting that moves them; a `VORG` face and a synthesized one — on
  every target, after checking the glyphs and the upright and sideways runs
  it shaped, and whose `varied_columns_are_stable_across_targets` hashes the
  variable faces' column as they stand and at instances across their design
  space, after checking the glyphs it shaped and the glyphs its instances
  moved.
- `crates/tinker-pdf-shape/tests/justify.rs` — `JSTF` read back from a table
  the test assembles from the chapter's field lists, the chapter's own
  examples among it: every script, extender glyph, language system — by
  record, by tag and by fallback to the default — priority, modification
  list and `JstfMax` lookup as written; NULL offsets absent; every offset,
  count and version that passes the table answering `None`, with every
  truncation and single-byte change read without a panic; and the `shape`
  fuzz target's `JSTF` seed, `fuzz/corpus/shape/jstf-every-structure`,
  replayed through both of its paths and held to the writer's bytes. And the
  justify call over a face the test assembles with `tests/variation_face` —
  a ligature, a kerning pair, a mark on its base, a wide form and a widened
  or narrowed space no feature reaches — whose expected runs the test
  computes from the advances it wrote: a priority's enabled lookups
  extending the run, an enabled lookup the plan runs already changing
  nothing (`a_priority_extends_a_run_by_enabling_its_lookups`); the first
  priority that meets the width taken, one whose gain passes it passed over,
  the most taken where none meets it and the earlier on a tie, shrinkage by
  the shrinkage lists, and the priority ceiling reached and named
  (`justification_stops_at_the_first_priority_that_fits`); a `JstfMax`
  taken whole where the width is more, scaled where it is less with the unit
  the rounding lost given back, the mark staying on its widened base, and a
  contextual `JstfMax` lookup skipped and named
  (`a_jstf_max_lookup_bounds_the_extension`); and a face with no `JSTF`,
  none for the run's script, a priority suggesting nothing and a width of
  zero returning the run unchanged
  (`a_face_without_jstf_returns_the_run_unchanged`). The crate's own
  `jstf::tests` count the re-shapes, at most one a priority
  (`a_priority_is_reshaped_at_most_once`), and hold the scaling's arithmetic.
  And kashida, over an Arabic face `tests/justify_face` writes with no
  joining forms, since kashida reads a run's forms from its text, whose
  expected runs the test computes from the ranking — which shows the ranking
  applied, not that it is right, until H-64's fixtures adjudicate it: words
  elongated at their best joins in their order and each up to an em before
  the next, a `JSTF`'s listed extenders the longest first
  (`kashidas_fill_the_width_at_the_ranked_opportunities`); each inserted
  glyph's cluster, advance, offsets and flag, after a mark as after a letter,
  the mark kept on its letter (`an_inserted_kashida_carries_its_letters_cluster`);
  a word of two letters, letters that join nothing forward, a prohibited
  join, a ligature and `curs` taking none
  (`a_word_with_no_opportunity_is_left_to_the_spaces`); the glyph
  ceiling refusing the first extender past it, named once
  (`a_kashida_past_the_glyph_ceiling_is_refused_and_named`); and a run
  justified within part of its text — kashida in a word of the range and
  not the word nearest the run's end outside it, a `JstfMax` widening the
  range's glyphs and no other, and a range that covers the run the call
  without one
  (`a_run_justified_within_part_of_its_text_leaves_the_rest_as_shaped`).
  `fingerprints.rs`'s `justified_shaping_is_stable_across_targets` hashes
  those faces' runs justified to every width of their cases on every
  target.
- `crates/tinker-pdf-shape/tests/synthetic.rs`'s feature variations, over
  tables the test writes with `tests/variation_face`: in `GSUB` and `GPOS`,
  the record a position selects — inside a range, on either bound, outside
  it, records tried in order, a universal record and one substituting
  nothing ending the walk, a coordinate past those given at its default —
  and a table of no variations and a face of no axes unchanged at any
  coordinates; each refusal named — a condition of another format, an axis
  past the face's, a substitution table of another version or out of order,
  a table of another version or past its table, a record count past it, the
  reading allowance spent — and a refused `fvar`; and `rvrn` first and its
  single substitutions alone, in a plan the caller names, whatever the
  settings, and through the first record tagged `rvrn` where the language
  system names none. And the deltas, over a store of two axes and three
  regions the test writes: a single and a pair adjustment, a mark's and a
  base's format 3 anchors and a format 3 caret, each moved at three
  instances by the delta the test computes from the regions and rows in its
  own integers, and none at the default, with no coordinates or on a face of
  no axes; a hinting `Device` table and the delta set `0xFFFF`/`0xFFFF`
  moving nothing; a delta set past the store adding nothing, the first of a
  run named; a store of another axis count refused; and the reading
  allowance spent. The `shape` fuzz target places every layout at each
  axis's minimum, default and maximum, its seeds
  `fuzz/corpus/shape/feature-variations` and `variation-deltas`.
- `crates/tinker-pdf-shape/tests/variations.rs`: a synthetic face of two
  axes shaped at its three named instances and three between them takes
  the glyphs its three records select — every combination of `rvrn`'s and
  the ligature stage's — and the advances, kerning and mark position the
  test computes from its `HVAR` and `GDEF` store, through one kept `Plans`
  as without, and with no coordinates or at the default the face as it
  stands; FT-05's committed glyf face, given layout tables over its four
  axes, at three instances through its `HVAR` and through its phantom
  points with the `HVAR` taken out: every glyph's advance is the `hmtx`
  advance of the static instance FT-05 writes there, and that static
  instance shaped at the same coordinates gives the same run; and a face
  with no variation data, and one whose `fvar` names no axes, shaped as
  they stand at any coordinates. The `shape_text` fuzz target shapes every
  paragraph at its face's extremes as well, through the kept `Plans` too.
  `fingerprints.rs`'s `varied_shaping_is_stable_across_targets` hashes the
  runs of a variable face built there through `tests/variation_face` —
  feature variations in `GSUB` and `GPOS`, `GDEF` deltas on values and
  anchors and an `HVAR`, a left-to-right and a right-to-left run — as it
  stands and at instances across its design space, through one kept `Plans`
  as without, on every target, after checking the glyphs it shaped and the
  glyphs its instances moved.
- `crates/tinker-pdf-shape/tests/person_written.rs` — the person-written
  bar, with no case delivered: its `RAN` line says so and `PERSON_WRITTEN`
  is empty. Its comparison is held by `SHARAN-1/1` written into the format
  from text-rendering-tests' fixture, which passes and fails with one glyph,
  one offset, one rise, two glyphs exchanged, a glyph more or fewer, and its
  em left out; each provenance field missing refuses the case by name, as
  every other malformed statement, a glyph the face does not name, an index
  past its glyphs, a missing face and a file that is no face do; and on
  lines built in the test, a cluster and the line's end are read where a case
  states them, and another split of pen and offset that draws the same place
  passes.
- `crates/tinker-pdf/src/fontlist.rs` — unit tests beside the listing:
  9.6.4's subset-tag shape in both directions (seven strings that are not a
  tag, each for its own reason), a descriptor deciding embedding, a
  `/FontFile2` naming no stream reported **not** embedded, a composite font
  as one entry carrying its descendant's program, one face reached three ways
  listed once with both its resource names, a form XObject's and an
  annotation appearance's fonts reached, a resource cycle that terminates,
  the form's `/DR` reached, the listing agreeing with `cos::font::read` about
  family and embedding (self-consistency, named as such), and listing adding
  no warnings.
- `crates/tinker-pdf/tests/annotation_census.rs`'s font half — the census
  above, `#[ignore]`d, printing `RAN`/`SKIPPED`. It asserts every subset tag it
  meets against 9.6.4's shape, that a font with a program is `is_embedded()`
  and one without is not, and that all four families are present.
- `crates/tinker-pdf-font/tests/woff_fixtures.rs` — **the WOFF decoders against
  the committed files** in `crates/tinker-pdf-font/tests/woff/`, written by
  `make-fixtures.py` from `cargo xtask synth-face` — a face this project owns,
  which is why they can exist at all: OFL-1.1 reserves the name of every face
  the corpus vendors, and no producer in the corpus tooling emits a web font.
  Five packings by **three encoders with no code in common** — fontTools
  4.63.0, `ttf2woff` 3.0.0, and `wawoff2` 2.0.1, which is Google's reference
  C++ encoder built to WebAssembly. fontTools **generated** these files and
  adjudicates nothing (ruling 13): no program runs at test time, and every
  assertion compares this build against the source face committed beside the
  containers. `tests/woff/PROVENANCE.tsv` records all of that per file —
  producer, version, the face it was made from, the day, and ruling 13's two
  halves — and a test holds it to the directory in both directions, because a
  record nothing checks stops being true the first time a fixture is
  regenerated. The claim is **identical glyph outlines through `Sfnt`** over
  all 263 glyphs — 230 that draw and 33 that do not, asserted by number — plus
  identical `cmap` answers, identical advances, and a `head` whose
  `checkSumAdjustment` this build recomputed correctly. For WOFF 1.0 from the
  producer that preserved the table order it is **byte identity** with the
  source face.
- `crates/tinker-pdf-font/src/woff/tests.rs` — the parts no committed file
  reaches: §3.1's three legal spellings of 506, `UIntBase128`'s two forbidden
  ones, the known-tag table, an unknown tag carried through, the three tables
  whose legal transform versions differ, a transformed `glyf` refused without
  its transformed `loca` (fontTools' file taken apart and rebuilt three ways),
  and the ceiling refused before a byte is decompressed — and one deliberate
  **non**-refusal: WOFF 2.0 §3.2 says a decoder "MUST NOT reject" a file for a
  non-zero reserved field or a `totalSfntSize` that disagrees, where WOFF 1.0
  §3 and §4 say it MUST reject both.
- `crates/tinker-pdf-font/tests/woff_seeds.rs` and
  `fuzz/fuzz_targets/woff.rs` — the committed seeds, replayed on stable
  because a seed corpus nothing reads stops describing the parser. Which must
  decode and which must be refused are both asserted, and prefixes and
  single-byte flips of them reach an answer rather than a panic (ruling 1).
- `crates/tinker-pdf-font/tests/variations.rs` — variable faces built byte by
  byte by `tests/variable_support/mod.rs`, every expected value computed in
  the test by `variable_support::spec`, the overview's formulas written a
  second time in exact rationals and never by the code under test: axes and
  named instances, extended record sizes, user coordinates normalised against
  minimum, default and maximum and clamped outside them, `avar` at and between
  its points, a named instance resolved, tags given twice or naming nothing,
  and every refusal by name, with every truncation and single-byte change of
  the two tables read or refused without a panic. `TestGPOSFour.ttf`, from the
  vendored text-rendering tests, is read against a second reader in the test
  that decodes its directory, `fvar` and `avar` from the chapters' field lists:
  two axes and thirty-six named instances, each instance's location as the
  specification computes it. `src/variation.rs`'s unit tests hold the
  conversion, each rounding and every branch of the region scalar's
  pseudo-code, and the overview's own normalisation and `avar` examples. The
  tuple store's tests: each table's scalar against the specification's over a
  grid of locations (peak, intermediate, out-of-region and zero-peak axes),
  point numbers and deltas in every run form a packer in the test writes and
  the chapter's own examples, the all-points form, private and shared points,
  `gvar`'s shared tuples by index, the `cvt ` at every named instance and at
  coordinates no instance names equal to the defaults plus the deltas the
  test scales, and every refusal by name. The item store's: region scalars
  over a grid of locations, rows in every delta width read back as written,
  each delta set's adjustment equal to the specification's sum, maps in every
  entry size and both formats with an item past the count, `HVAR`'s advances
  with a map and with the implicit one, its side bearings, `VVAR`'s advance
  heights, side bearings and `VORG` origins, and every `MVAR` tag's value at
  every named instance and at coordinates no instance names — each the
  default the test wrote plus the adjustment the test computed — with every
  refusal by name and every truncation and single-byte change of the three
  tables read or refused without a panic. CFF2's: faces the builder writes
  byte by byte, each glyph's outline equal to the segments its charstring
  states — local and global subroutines, a global subroutine's local call
  taking the caller's Font DICT, an FDSelect of each format and none, a hint
  mask over nine stems one of them implicit, the curve and flex operators —
  through a fresh machine and a reused one; the default instance keeping
  every blend's defaults in charstrings, subroutines and Private DICTs under
  both a glyph's and a Private DICT's `vsindex`; every refusal by name; and
  every truncation and single-byte change of two faces read or refused
  without a panic. Which glyphs declare stems, of the plain face and of the
  committed one, and the committed face measured for the autohinter through
  its `cmap` at its default instance. Every `cff.rs` and `cff_subset/tests.rs` test holds
  unchanged. At an instance, at every named instance and at coordinates no
  instance names: each subtable's scalars, each glyph's outline — two values
  blended at once, `vsindex` switching the subtable in a charstring and in a
  Private DICT, blends inside local and global subroutines — and each Private
  DICT's blended values equal to the default plus the deltas times the
  scalars the specification computes in the test; the default location
  drawing the unblended outline; and a design space of another axis count
  refused. `gvar`'s: a face of a space, simple glyphs, a glyph whose listed
  points leave others to every case of the inference, a composite placed by
  an offset, a scaled offset and matched points, and a composite of a
  composite, written with both offset widths and with and without vertical
  metrics — every point's delta and every outline at every named instance and
  at coordinates no instance names equal to the points plus the deltas the
  specification's inference and scaling give in the test, the contour reading
  written a second time there; the raw-point form and the phantom points as
  the metrics place them; the default location and a missing `gvar` drawing
  `glyf::outline`'s outline and counting its steps; the phantom points, and
  the advances they give without `HVAR`, a `USE_MY_METRICS` composite's its
  component's; every refusal by name, an outline's budget held at its bound
  and one table past it and across a composite's components; and every
  truncation and single-byte change of the table read or refused without a
  panic. `TestGPOSFour.ttf`'s thirteen glyphs at its thirty-six named
  instances — inferred points, intermediate regions, shared tuples and
  `USE_MY_METRICS` composites among them — equal a second reader's outlines
  and phantom points, that reader decoding `glyf`, `loca`, `hmtx`, `hhea` and
  `gvar` from the chapters' field lists.
- `crates/tinker-pdf-font/tests/variable_fixtures.rs` — the committed
  variable faces equal, byte for byte, to what `variable_support` builds from
  their statements; `PROVENANCE.tsv` naming every file in `tests/variable/`
  once, each row's size, CRC-32, outline table, tables, axes, named instance
  count and glyph count recomputed from its file; and each face carrying
  exactly the tables it claims — every directory checksum its table's, the
  whole face summing to 0xB1B0AFBA, its `cmap` and `post` names, every
  variation table read, and every glyph outlined and every `cvt `, `MVAR` and
  Private DICT value read at each named instance and at the default — with the
  `glyf` face's `HVAR` and `VVAR` advances equal to its phantom points' there.
- `crates/tinker-pdf-font/tests/variations.rs`'s static instances: the
  committed `glyf` face and `TestGPOSFour.ttf` at every named instance, at the
  default and at coordinates no instance names — one past an axis's maximum,
  one naming an axis neither face has — re-read through `Sfnt` and
  `glyf::outline` to the variable face's points and offsets rounded in the
  test, and to its advances, its `cvt ` and every `MVAR` metric there rounded
  likewise; no variation table left, every other table kept and the untouched
  ones byte for byte; the default instance drawing the default outlines;
  `usWeightClass`, `usWidthClass` and `italicAngle` as the axis registrations
  derive them, computed in the test; the `GETVARIATION` IDEF and the `maxp`
  counts it raises, and none for a face without hinting; each box, side
  bearing, extent, the average width and every checksum; `gasp`'s last range;
  a face that does not vary returned as it is; the long `loca` when the
  instance's `glyf` needs it; a glyph's program, `OVERLAP_SIMPLE`, a 2×2
  transform, matched points and a composite's program kept, and an offset
  moved past a byte written in words; unknown tables copied and the dropped
  ones gone; every refusal by name; and every prefix and changed byte of the
  committed face instanced or refused without a panic.
- `crates/tinker-pdf-font/tests/variations.rs`'s CFF2 instances: the committed
  CFF2 face at every named instance, at the default and at coordinates no
  instance names re-read as CFF to the outlines `Cff2::outline_at` draws
  there, its widths, `hmtx` advances, tight side bearings, font box and every
  `MVAR` metric as the variable face gives them rounded; CFF2 become `CFF `
  and no variation table left; CID-keyed with ROS `Adobe-Identity-0`, each
  CID its glyph, and each Font DICT's Private DICT its blended values, read
  by a DICT reader written in the test; the stems, hint mask and counter mask
  each glyph states, with the values blended in the test, and no call, blend
  or `vsindex` left; a face of one Font DICT naming its glyphs written
  name-keyed and one whose `post` names none or names two alike CID-keyed;
  no operator past 48 operands, over the committed face and a glyph of every
  operator that can pass them, each still drawing what the CFF2 draws; the
  default instance drawing the default outlines; a CFF2 face with no `fvar`
  written as CFF all the same, drawing and measuring what it did;
  `subset_cff` and `subset` cutting the instance like any CFF; every refusal
  by name; and every prefix and changed byte of the face instanced or
  refused without a panic.
- `crates/tinker-pdf-cos/tests/variable_embedding.rs` — the committed faces
  embedded by `add_embedded_font_at` and `add_cid_font_at` and read back out
  of the document to the instance's outlines and widths
  ([creation](creation.md), *Verified*).
- `crates/tinker-pdf-font/tests/math_table.rs` — the mathematics table over
  Noto Sans Math, every constant, correction, attachment, extended shape,
  variant and part of every glyph held to the table's bytes as the test
  decodes them; over a face the test writes with a value in each subtable,
  kerning included, which is the `sfnt` fuzz target's `math.ttf` seed; and
  every cut and changed byte of either answering without a panic.
- `crates/tinker-pdf-font/tests/colour_tables.rs` — the colour tables over
  bytes the test writes from the OpenType chapters' layouts: COLR version 0's
  layers bottom first with each palette's colours, a slice two glyphs share,
  records out of order scanned and named, the foreground index never a
  palette entry; CPAL version 1's types, labels and entry labels, each
  `PaletteChoice`; every index past its count and every array past the
  table's end answering `None`; COLR version 1's thirty-two paint formats
  each to its node, field for field, every composite mode and an unknown one,
  an unknown extend, clip boxes by range in order and out of it, a
  `PaintColrGlyph` cycle and a self-naming slice refused by name, a shared
  table one node, the depth and size limits met exactly, an overrunning
  colour line, an unknown format, a missing glyph and a slice past the list;
  `sbix`'s strikes and every graphic type, a `dupe` resolved and its chains
  and bad targets refused, no data, refused types and short, backward and
  overrunning data, and each `StrikeChoice` over strikes of repeated sizes;
  `CBLC`/`CBDT` through all five index formats and the three PNG formats,
  small metrics in each direction the flags name, every inherited format's
  pixels and metrics as written, composites nested and side by side, the
  component limits met exactly and passed, a composite of itself, another bit
  depth and the unsupported and unknown formats refused, and ranges, lists,
  subtables and data that overrun or run backwards; the `SVG ` index's documents by glyph range, in order, out of
  it and overlapping, one document under two ranges, a GNU-gzipped document
  inflated, one inflating to the 16 MiB cap read and one past it refused, a
  damaged member refused with its reason, and every overrunning header, list
  and record; a variable gradient's stops and points and a variable affine
  at two instances, each field as written plus the delta the test computes
  from the store's regions and rows, through a delta-set index map and
  without one, a store that does not read warned and moving nothing; and
  every prefix and flipped byte of the tables answering without a panic.
  The `sfnt` fuzz target's `colr-v0.ttf`, `colr-v1.ttf`,
  `sbix.ttf`, `cbdt.ttf` and `svg.ttf` seeds are written by the same
  builders, and read back through their directories.
- `crates/tinker-pdf/tests/colour_fonts.rs` — colour glyphs written through
  `shaping::write_run` and rendered by this engine: at sample points in each
  layer of a synthetic face's COLR version 0 glyph, the colour the test
  composites from either palette over the layers below, the foreground layer
  in the text's colour, the text extracting; one form for a glyph drawn
  twice; a translucent layer under a part 1 profile drawn as the outline and
  named. For COLR version 1, one glyph a paint format — solids, the variable
  solid at its default, layers, a glyph as clip, a `PaintColrGlyph`, every
  transform with and without a centre, a clip box and the foreground — at
  points inside and outside its transformed clip, each place computed from
  the graph's own affine arithmetic; every gradient in every extend mode,
  each variable format at its default, a cone, a clockwise sweep, a hard
  stop written out of order and translucent stops, over a grid of the em
  along and past the colour line, against the colour the test computes from
  the chapter's formula for the gradient and the CPAL chapter's linear-light
  interpolation; the ill-formed gradients painting nothing and named, and
  lines of one stop, of none and of one offset; a translucent gradient under
  a part 1 profile drawn as the outline; every composite mode over two
  overlapping translucent squares, at a point of each, of both and of
  neither, against W3C Compositing Level 1's Porter-Duff and blend formulas
  the test evaluates, the four no construct expresses drawn source-over and
  named with their mode, and the modes needing transparency drawn as the
  outline under a part 1 profile; `sbix` and `CBDT` glyphs at every strike
  option, each quadrant of their pictures sampled where the strike's
  metrics put it — origin offsets in the strike's pixels from the drawing
  position or the box's corner, bearings from the pen, CBDT's data formats
  17, 18 and 19 — a `dupe`, a JPEG and a TIFF graphic, and a bitmap drawn by
  two glyphs and twice written once; CBDT's uncompressed formats 1, 6 and 7
  and a composite of two of them in format 9, sampled likewise, the
  composite's components the images the glyphs drew and only the
  translucent ones masked; the outline over the bitmap where the
  flags ask, a graphic no decoder reads, a `pdf ` graphic and a `dupe` chain
  named, and an alpha bitmap under a part 1 profile drawn as the outline;
  two glyphs of one `SVG ` document, plain and gzip-encoded, each its path,
  gradient and `<use>` at points the test reads off the markup, the palette
  and the text's colour, the forbidden elements, a missing element, a
  document past its table and a gzip member that does not check named, and a
  translucent glyph under a part 1 profile drawn as the outline; a
  gradient stop in the text's colour, an unbounded
  graph and a missing palette entry falling to the outline, named; a cycle
  named and the rest drawn; a
  million-path fan-out of one shared table written in kilobytes and drawn
  whole, its forms within the depth this engine draws, and one no outline
  of its own bounds named past the walk budget; composites nested to that
  depth drawn and one past it named; the committed variable `glyf` face, given
  a `COLR` whose glyph's alpha varies with weight, drawn at its Black
  instance in the palette's colour at full alpha over the box of the outline
  its `gvar` moves there, and at the default to the byte as at no instance.
  Every document the file writes is held to the validate-on-save helper as
  authored.
- `crates/tinker-pdf/tests/cff_fonts.rs` — CFF glyph selection: charset over
  code, string INDEX, built-in encodings, CID-keyed `ROS`/FDArray/FDSelect,
  and a CID-keyed program this engine's writer embedded drawing the glyph it
  was given, bare and in an `OTTO` wrapper.
- `crates/tinker-pdf-font/src/cff.rs` — the Type 2 specification's
  arithmetic, storage and conditional operators, each against results worked
  in the test: the cases 5177 leaves undefined as
  [design](../design/subsetting.md) settles them, an operator short of its
  operands leaving the stack as it is, and every other escaped code left to
  the caller; `put` and `get` over the transient array, past it and below
  it; a computed `callsubr` and `callgsubr` drawing the subroutine they
  compute; `random`'s first two values, the same in every glyph through a
  fresh machine and a reused one; the first bound a run meets, recorded by
  name for each of the five; and a CFF2 charstring clearing the stack at
  `add`.
- `crates/tinker-pdf-font/src/cff_subset/tests.rs` — fonts built byte by
  byte: local and global subroutine renumbering, a global subroutine reached
  from two Font DICTs, `hintmask` counting stems a subroutine declared and
  stems the arithmetic computed, a `put` short of its operands read on as the
  reader reads, `seac` components kept; flattening a computed subroutine
  number and a subroutine entered in two hint states, each flattened
  charstring pinned byte for byte and a flattened `seac` keeping its
  components; and every refusal by name — a missing subroutine, a
  self-calling one, `CharstringType 1`, and each of flattening's. Two of them cross a **bias
  threshold**: 1 300 local subroutines cut to one (1 131 → 107), and 34 000 cut
  to 1 300 (32 768 → 1 131), the second keeping a non-prefix, non-contiguous
  range so the renumbering is the identity nowhere and every operand form
  appears on the new side and none on the old. That test pins the whole
  rewritten charstring against a byte string derived from the renumbering rule
  rather than read back from the subsetter. A test that only uses small fonts
  never crosses a threshold, so these two, and the corpus census, are what
  hold the bias.
- `crates/tinker-pdf-cos/tests/cff_subsetting.rs` — the writer end: the 9.6.4
  tag, the Table 126 descriptor entry for each of the three shapes, the
  CIDFontType0 descendant over a `CFF ` table, `/W` from the original
  program, each `SubsetRefusal` reported by name, and a CID-keyed program's
  glyphs written as their CIDs — in the string, `/W` (sorted by CID over a
  charset that runs backwards) and `/ToUnicode` — with a charset two glyphs
  share refused.
- `crates/tinker-pdf/tests/cff_subset_census.rs` — every CFF face in the
  fetched corpora's PDFs, a document laid out from another format left out,
  cut to nine glyphs, and every retained glyph's outline,
  advance and font matrix, every glyph's name, every CID's glyph and every one
  of the 256 codes compared with the original's.
- `crates/tinker-pdf/tests/composite_fonts.rs` — the CID selects glyph and
  advance together; `/CIDToGIDMap` in both forms; `.notdef` plus report for a
  CID the font does not carry.
- `crates/tinker-pdf/tests/variable_fonts.rs` — the committed variable faces
  embedded in a PDF and drawn at their default instance: the CFF2 face's `H`
  inking its default outline's box and not its heaviest instance's; its
  letters and colon chosen through the `cmap` in a simple font and by CID in a
  composite one, the composite page byte for byte its static default
  instance's, and a CID past its glyphs `.notdef`, reported; the `glyf` face
  drawing its `glyf` outline, its `gvar` unread, as its static default
  instance does; under `FontOrAuto` the CFF2 `.notdef`, which declares no
  stem, autohinted with the face measured once, and its `H` drawn unhinted,
  under `Font` neither; and the CFF2 program kept whole on a rewrite in both
  kinds of font, the saved page drawing what it drew.
- `crates/tinker-pdf/tests/cmap_inheritance.rs` — `usecmap` and `/UseCMap`
  merge order, the depth cap, and cycle refusal, at the rendered-page level.
- `crates/tinker-pdf/tests/predefined_cmap_rendering.rs` and
  `predefined_cmap_warnings.rs` — registry CMaps choose the glyphs, and a
  name outside the set is warned about in both spellings.
- `crates/tinker-pdf-font/tests/predefined_cmaps.rs` — 805 632 range bounds
  and 474 codespace bounds (all 237 declared codespaces) checked against
  Adobe's own text through a second, deliberately different reader, because a
  round trip through the engine's encoder proves only self-agreement, and
  every code of each UTF-16 and UTF-8 CMap held as a form of its UTF-32
  sibling the same way
  (`every_code_a_utf16_or_utf8_cmap_declares_maps_as_its_text_says`);
  `predefined.rs`'s
  `the_utf16_and_utf8_cmaps_are_held_as_forms_of_their_utf32_sibling` holds
  which are, and `form.rs` holds the forms' runs to every scalar value's code;
  `predefined_cmaps_absent.rs` pins the `cmap-predefined`-off behaviour.
- `crates/tinker-pdf/tests/type3_fonts.rs` — glyph procedures run as content
  under `/FontMatrix`, and their text extracted and found where the glyphs
  stand, once where a procedure shows text of its own, in invisible text and
  inside a form, with nothing drawn changed by it; `vertical_metrics.rs` —
  `/W2` both forms, the `/DW2` default, and the position vector;
  `substitute_fonts.rs` — the `FontProvider` seam, including declining
  symbolic fonts; a Type 1 code drawn by the name its encoding gives
  (`a_type1_glyph_is_chosen_by_its_encoding_name`: a `/Differences` name with
  no Unicode meaning and a `/ToUnicode` naming another letter, each pixel for
  pixel the twin that reaches the glyph by a route nothing disputes); and a
  composite
  font's request carrying its character collection
  (`the_provider_is_told_the_character_collection`), which
  `crates/tinker-pdf-cos/tests/fonts.rs`'s
  `a_composite_fonts_character_collection_is_read` reads leniently, and a
  request carrying the family class and PANOSE a simple font's descriptor or
  a composite font's descendant's states, and neither from eleven bytes
  (`the_provider_is_told_the_panose`; `fonts.rs`'s
  `the_descriptor_panose_is_read` and
  `a_malformed_panose_is_absent_not_guessed`); and a
  substituted face read by character over a face whose glyph at each CID's
  number is a decoy — `a_substituted_face_draws_a_composite_font_by_character_not_by_cid`,
  `an_unreached_cid_draws_notdef_and_reports`,
  `a_vertical_font_draws_the_faces_vertical_form`,
  `a_face_with_no_cmap_keeps_the_index_reading`,
  `a_simple_font_takes_only_the_readings_a_cmap_admits` and, without the
  tables, `without_the_tables_unembedded_cjk_text_is_reported`; the inverted
  tables in `tinker-pdf-font`'s `predefined.rs`, read from the vendored CMap
  text, inverted once (`the_collection_is_inverted_once`), and reached by
  nothing without `cmap-predefined`.
- Symbol and ZapfDingbats drawn and measured by glyph name:
  `substitute_fonts.rs`'s
  `every_code_of_both_built_in_encodings_draws_its_named_glyph` — every code
  of both built-in encodings, alone in its cell, inks the box of the glyph its
  name names in a host face whose `post` names 376 glyphs, each a box of its
  own size — `a_differences_name_wins_over_the_built_in_encoding`,
  `an_embedded_symbol_program_keeps_its_own_encoding`,
  `a_face_with_neither_names_nor_a_cmap_keeps_the_index_reading`,
  `a_face_read_by_its_symbol_subtable_alone_still_draws`,
  `zapf_chancery_keeps_the_readings_a_text_face_gets` and
  `a_code_with_no_widths_takes_its_names_advance`; `base14.rs`'s
  `the_symbolic_faces_advances_are_read_by_name` and
  `only_symbol_and_dingbats_names_take_a_built_in_encoding`;
  `crates/tinker-pdf-cos/tests/fonts.rs`'s
  `a_symbolic_standard_fonts_codes_take_their_names_advances`; and the
  `substituted_symbols` page `determinism.rs` fingerprints.
- `crates/tinker-pdf-font/tests/cjk_coverage.rs` — the CJK census above,
  `#[ignore]`d, printing `RAN`/`SKIPPED`. Its instruments run in every
  `cargo test`: each collection's supplements against the `/CIDCount`s the
  vendored CMap files state, the routes and their tallies over faces built in
  the test, a collection file's faces read one by one, the storage forms over
  the committed WOFF fixtures, the `name` reading, the candidate list
  against the design's table, and the committed record, `cjk_coverage.tsv`,
  whole and adding up (`the_committed_census_is_whole`).
- The CJK faces, with `cjk-fonts`: `bundled.rs`'s
  `the_cjk_face_is_compiled_in_and_reads` — each region's file is WOFF2,
  unpacks to an sfnt of CFF outlines and covers its collections' CIDs exactly
  as the census counted the published face's — and
  `the_cjk_face_is_made_ready_once`, a count over many requests from several
  threads, beside `each_collection_is_drawn_by_its_regions_face`,
  `a_collection_of_no_region_is_drawn_by_no_face` and
  `a_file_that_is_no_face_is_not_made_ready`;
  `crates/tinker-pdf/tests/cjk_faces.rs`'s
  `each_cjk_face_hashes_to_the_sha256_thirdparty_records` and
  `each_cjk_face_holds_every_table_of_the_published_face`, every table held
  to the published face's through the record `cjk_faces.tsv`, held whole by
  `the_record_is_whole` and to the published faces by
  `the_record_is_the_published_faces`, `RAN`/`SKIPPED`; and `xtask`'s
  `each_cjk_face_crate_publishes_its_face_under_the_ceiling`. The faces
  answering: `substitute_fonts.rs`'s
  `a_bundled_build_draws_unembedded_cjk_text_in_every_collection` — a page of
  each of the five collections, its descriptor symbolic and no provider
  installed, inks every character's em and reports nothing —
  `a_cjk_request_is_never_answered_with_a_latin_face`, over a font named
  `Helvetica`, and `a_host_provider_is_asked_first_and_the_bundled_faces_only_after`
  for a CJK request; without the faces,
  `without_the_cjk_profile_unembedded_cjk_text_is_reported`, and without the
  tables, `without_the_tables_the_cjk_faces_draw_no_cid_by_guess`; and
  `fonts.rs`'s `a_cjk_collection_is_answered_by_its_regions_face`,
  `a_cjk_request_is_answered_by_no_latin_face`,
  `a_collection_of_no_region_falls_to_the_latin_families` and
  `without_the_latin_faces_only_a_cjk_request_is_answered`.
- The fallback faces, with each group's feature or `fallback-fonts`:
  `bundled.rs`'s `every_fallback_face_is_compiled_in_once_and_reads` — the
  groups the features turn on, in order, each face WOFF2, no family, file or
  file's bytes repeated, each unpacking to a TrueType sfnt with every table
  it draws by and a character its `cmap` maps to an outline —,
  `each_fallback_face_is_made_ready_once`, a count over many requests from
  several threads, and `a_family_the_build_does_not_carry_is_no_face`;
  `crates/tinker-pdf/tests/fallback_tables.rs`'s
  `each_group_carries_the_census_faces`, each group's faces and bytes the
  census's, `each_fallback_face_hashes_to_the_sha256_thirdparty_records` and
  `each_fallback_face_holds_every_table_of_the_published_face`, every table
  but `glyf` and `loca` held to the published face's and those two by every
  glyph, through the record `fallback_tables.tsv`, held whole by
  `the_record_is_whole` and to the published faces by
  `the_record_is_the_published_faces`, `RAN`/`SKIPPED`; and `xtask`'s
  `each_fallback_face_crate_publishes_its_faces_under_the_ceiling`.
- The producing path's fallback faces, with `fallback-fonts`:
  `crates/tinker-pdf/tests/fallback_faces.rs`'s
  `a_page_per_script_draws_no_notdef_and_reports_nothing` — a Markdown page
  for each script the design's three tables give a face, for FT-01's scripts
  where `cjk-fonts` is on too, and for each class group, of the first 64 of
  the script's letters, or of the class's characters, that its faces cover
  past `WinAnsiEncoding`, each page embedding its face, showing glyph 0 in no
  font it embeds as its text-showing operators read through the font's
  encoding, counting no character uncovered and rendering with no warning —,
  `the_measure_finds_glyph_0_where_a_page_shows_it`, and, in any build with
  `cjk-fonts` (`bundled-fonts` among them),
  `han_is_drawn_in_the_face_its_language_selects`, an HTML document's
  inherited or own `lang` choosing the one region face it embeds; and
  `fallback.rs`'s
  `a_mark_no_face_before_covers_takes_the_latin_face_then_the_symbol_faces`
  and `the_reading_path_reports_the_scripts_the_design_reports` beside the
  lookup's other tests.
- The reading path's fallback faces, with the features:
  `crates/tinker-pdf/tests/substitute_fonts.rs`'s
  `a_glyph_the_substitute_lacks_is_drawn_from_its_scripts_face` — an
  unembedded simple font whose `/Differences` names Ethiopic, Cherokee and
  N-ARY SUMMATION, each drawn inside the box its face's outline fills and
  reporting nothing, the summation the Liberation substitute's where
  `bundled-fonts` gives the font one —,
  `a_character_the_substitute_lacks_is_drawn_from_the_lookups_face`, with
  `bundled-fonts`, a Han character a `/Differences` names at code 65 drawn
  from Source Han Sans and not as the substitute's `A`,
  `a_script_the_reading_path_refuses_is_reported_by_name`,
  `an_embedded_fonts_missing_glyph_is_its_own_notdef` and
  `without_a_provider_the_fallback_faces_draw_the_text`.
- The facade's whole test set in the builds the faces change: the
  `fallback-fonts` gate runs it with `fallback-fonts` and with
  `bundled-fonts,fallback-fonts`, beside the `bundled-fonts` gate's run. A
  build carrying both draws what a Liberation stand-in covers in the stand-in
  and the rest from the fallback faces, so it reads and renders otherwise than
  either alone, and each outcome that moves with the faces is recorded for the
  build it holds in: `epub_support::reading::Case::expect` reads
  `fallback_readings.tsv` by its build column; `tests/epub/FONTS.tsv`,
  `text_defaults.tsv` and `text_format_fields.tsv` hold rows for each build;
  and `determinism.rs` holds an entry for each build that draws a page
  otherwise.
- `crates/tinker-pdf/tests/fallback_coverage.rs` — the census FT-02's faces
  are priced with ([design/fallback-faces.md](../design/fallback-faces.md)),
  `#[ignore]`d, printing `RAN`/`SKIPPED`: each candidate's characters of each
  `Script` value and class, its bytes as published and as WOFF2, and the
  bytes of the faces each group carries. Its instruments run in every
  `cargo test`: the classes read from the vendored UCD, a face counted by its
  `cmap`, the mathematics rule and the candidates against the design's
  tables; so do its records' tests: `fallback_coverage.tsv` whole and adding
  up (`the_committed_census_is_whole`), the design's mathematics face and Han
  order its counts' (`the_designs_outcomes_are_the_records`), and each
  group's gzipped wasm in `fallback_sizes.tsv`, past the default profile's by
  at least what `gzip -9` makes of the group's WOFF2 forms
  (`the_committed_wasm_sizes_are_whole`), a build short of any one face
  falling under that floor but for the faces the test names as lighter than
  their group's build adds beyond its forms
  (`a_build_missing_one_face_falls_under_its_floor`).
- `crates/tinker-pdf-font/src/type1_subset/tests.rs` — programs built byte by
  byte through the crate's own cipher, whose `type1.rs` tests hold it to
  chapter 7.3's worked example: every kept glyph outlining and advancing as
  before under its own name, a `seac` glyph's components, subroutines kept at
  their numbers and the unreached ones `return`, a hint replacement's
  subroutine and what it calls, the clear text, encrypted portion and trailer
  (a `{restore}if` after `cleartomark` among it, and none at all), both cipher
  layers' zero lead bytes at `lenIV` 0, 2 and 4, the program's own `RD`
  spellings, the same bytes twice whatever lead bytes the input chose, every
  refusal by name, and every truncation and corruption declined without a
  panic.
- Fuzzing: the `cff`, `cff2`, `cff_subset`, `cmap`, `sfnt`, `truetype`,
  `type1`, `type1_subset`, `type42` and `woff` targets exercise this feature
  (ruling 1). `truetype` reads a variable face's outlines, phantom points,
  `HVAR`, `VVAR`, `MVAR` and `cvt ` at its default, its first eight named
  instances and its design space's corners, and `cff2` runs every glyph and
  Private DICT of a CFF2 table at the same locations, a reused machine held
  to a fresh one; each corpus holds a committed variable face, which
  `fuzz_seeds.rs` holds to the file in `tests/variable/` and counts as
  reaching its target.
- Determinism: the `text` render fingerprint in
  `crates/tinker-pdf/tests/determinism.rs` embeds a synthetic six-glyph face
  built in the test itself and pins glyph rasterisation bit-for-bit across
  targets, asserting a least-ink floor so a face that stops drawing cannot
  read as a pass ([determinism](determinism.md)); the `epub` fixture renders
  through `SimpleFontProvider`, covering the provider path.
- The corpus run (`cargo xtask corpus-run`) exercises real embedded fonts of
  every kind here. See [verification](../verification.md).
