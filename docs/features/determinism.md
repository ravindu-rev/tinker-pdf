# Determinism

Rendering the same bytes with the same options produces bit-identical
output on every supported target. Not "visually identical" — bit-identical.
This is ruling 4, and it is what makes single-golden CI possible: a
fingerprint is stored once and every target must reproduce it exactly, so a
perceptual diff never has to absorb platform noise, and a real regression
cannot hide inside a tolerance.

## What it does

Three sources of cross-target variance are removed structurally rather than
chased:

- **Fixed-point coverage accumulation** in the rasterizer
  ([rasterizer](rasterizer.md)): edge walking and coverage sums use integer
  fixed-point, so there is no float summation-order or FMA-contraction
  variance to leak into pixel values.
- **No platform libm on any pixel path.** `tinker-pdf-math` supplies `sin`,
  `cos`, `tan`, `atan`, `atan2`, `ln`, `exp`, `pow`, `cbrt`, `log2` and
  `log10`, built from nothing but operations IEEE 754 pins exactly, and it
  is `no_std` so `x.sin()` does not compile inside it. `sin` and `cos`
  reduce every finite argument exactly — by Cody and Waite's split π/2 while
  the quadrant count is below 2^22, and past it by Payne and Hanek's integer
  product with 1 216 bits of 2/π — so a turn of any size is a point on the
  circle and never a NaN. The boundary is
  precise: `sqrt`, `floor`, `ceil`, `round`, `trunc` and `abs` **are**
  correctly rounded by the standard and may be used freely; only the
  transcendental family diverges between libms, and last-ulp differences
  become visible pixels after quantization. `cargo xtask libm`, part of
  `cargo xtask check`, fails if a crate calls a platform transcendental whose
  pixels or numbers leave the engine: those that draw, and those that write a
  file, break a line or a page, or answer a caller.
- **No environment-dependent behavior**: no locale-sensitive parsing, no
  hash-map iteration order on any output path, no time or randomness in the
  render path. Where a step count or level count is computed from geometry,
  it branches on 16.16 fixed-point integers, because a count one different
  is a different image.

The contract has a second half for the container formats: a book's page
count is a function of the box the caller passes
([epub](epub.md)), so the same book at two page boxes must each be stable
on every target **and the two must differ** — a build that ignored the
argument would satisfy "stable" twice over and be exactly as wrong as one
that paginated at random.

## API

Nothing to call — determinism is a property of `Page::render` and
`DocumentEditor::save`, not an option. The contract is stated here and
enforced by the suite below. What a file is known by is no exception: the
strings of `/ID` that a save makes are a hash of what it writes, where 14.4
suggests the time and the file's path ([writing](writing.md), "What the file is
known by").

## Verified

`crates/tinker-pdf/tests/determinism.rs` commits a **render fingerprint** for
each page of its table — `text`, `curves`, `shading`, `pattern`, `optional`,
`image`, `jbig2`, `jpx`, `blend`, `transparency`, `tiling`, `mesh`, `cbz`,
`xps`, `epub`, `analytic_axial`, `analytic_radial`, `analytic_blend`,
`analytic_image`, `default_spaces`, `gs_text`, `strokes`, `bilevel`, `icc`,
`jpeg_minified`, `jpx_minified`, `intents`, `substituted_cjk`,
`substituted_symbols`, `multiple_master`, `colour_glyphs`, `overprint`,
`darkened_text`, `hinted_text`, `variable_instances`, `variable_cff2`,
`type42`, `metric_matched`, `edited`, in a build with the `hyphenation`
feature `hyphenation`, and in a build with `fallback-fonts`
`fallback_produced` and `fallback_read` — each a hash of rendered pixels plus
the page dimensions and ink counts it is computed from. `strokes` is the
stroker's whole pen: the three caps and the three joins (8.4.3.3, 8.4.3.4), a
corner a miter limit bevels beside one it lets through (8.4.3.5), two dash
patterns at two phases along two curves (8.4.3.6) and a star filled under the
even-odd rule; `crates/tinker-pdf/tests/render_regions.rs` tiles the same
page, built by the same function. `bilevel` is one raster of one-bit samples
drawn five ways — DeviceGray as the samples stand and as a CCITT G4 fax, under
`/Decode [1 0]`, through a two-colour `/Indexed` palette and as an
`/ImageMask` in a fill colour — each magnified, at 1:1 and minified 2:1 and
3:1 at fractional offsets, and `render_regions.rs` tiles the same page, built
by the same function in `tests/render_support/`. `jpeg_minified` is a baseline
and a progressive 4:2:0 JPEG, both odd-sized, each drawn at exactly a half, a
quarter and an eighth of its size — flipped, quarter-turned and clipped among
them — so each is decoded at the scale it is drawn at
([rendering](rendering.md), "Images drawn smaller than they are"): the reduced
inverse transforms, the reduced grid's placement and its cut at the image's
edge, on every target; `render_regions.rs` tiles it too. `jpx_minified` is six
JPEG 2000 codestreams of both wavelets — two odd-sized, one of components
sampled every second column and row — each drawn at the sizes that drop one
resolution level and two, flipped, quarter-turned, sheared and clipped among
them, and once at a size that would drop a level its codestream does not have:
the low bands, the reduced grid's placement and its cut at the image's edge,
on every target; `render_regions.rs` tiles it too. `gs_text` is the `text`
page with its font selected by graphics states (8.4.5's `/Font`) and its
`/Font` taken away, so it holds the `text` page's own fingerprint: a font a
state selects draws as its `Tf` twin on every target. `default_spaces` is the
one page that names a default colour space (8.6.5.6), each of the three
through its own arithmetic: a CalGray's `pow`, a CalRGB's matrix and an ICC
profile's lookup table. `icc` converts through every model of profile the
engine reads, each built in the test: an 8-bit CMYK image through a
four-channel `mft2` table into Lab, the same samples as `/DeviceCMYK` beside
it, an RGB image and a fill through one matrix/TRC profile, and a grey-profile
image, every sample drawn ten pixels square, so each pixel is one conversion's
colour. `intents` paints, in each of four columns under one of Table 69's
rendering intents by `ri` (8.6.5.8), a fill, a 2 × 2 image and an axial
shading in an `ICCBased` space over a profile carrying a table for each intent
and a media white other than D50, so each intent's table, and absolute
colorimetric's scaling by the media white, are one picture on every target;
`crates/tinker-pdf/tests/rendering_intents.rs` holds the same page, built by
the same function in `tests/render_support/`, to the transforms recomputed
from ICC.1. `substituted_cjk` is unembedded Adobe-Japan1 text drawn by a face
a provider substitutes, a face built in `tests/render_support/` whose glyph at
each CID's number is a decoy: `日本語A` under `UniJIS-UTF16-H` and `、` under
`UniJIS-UTF16-V`, each reached through the collection's inverted `Uni*-UTF32`
CMaps and the face's `cmap`, and the comma through the face's `vert`
([fonts](fonts.md)), so the inversion and the vertical form are one picture on
every target; `substitute_fonts.rs` reads the same page. `substituted_symbols`
is every code of Symbol's and ZapfDingbats' built-in encodings in unembedded
fonts, each alone in its cell, drawn by a face built in
`tests/render_support/` whose `post` table names each of its glyphs, a box of
its own size: each code reaches its glyph through its built-in encoding's name
([fonts](fonts.md)), so the route by name is one picture on every target;
`substitute_fonts.rs` reads the same page box by box. `multiple_master` is an
`/MMType1` font embedding a two-axis, four-master Type 1 program, built in
`tests/type1_support/`, drawn at the instance its `/BaseFont` names: the
design vector read from the name, normalised through the program's maps, the
masters weighted by their corners and blended by the blend othersubrs
([fonts](fonts.md)), so the instance is one picture on every target;
`multiple_master.rs` holds the same page to a plain Type 1 twin drawn from the
instance's outlines. `type42` is three fonts embedding Type 42 programs, built
in `tests/type42_support/` around the `text` page's face: a `/TrueType` font's
in hexadecimal strings under `/FontFile2`, read through the face's `cmap`; a
`/Type1` font's in binary strings under `/FontFile`, read by name through
`/CharStrings`; and a composite font's under `/FontFile3`, read by CID
([fonts](fonts.md)), so the wrapper's reassembly and each route are one
picture on every target; `type42_fonts.rs` holds the same page to its twin
embedding the face itself under `/FontFile2`. `metric_matched` is an
unembedded TrueType font drawn by a face built in `tests/matching_support/`,
opened with the face as its provider and metric matching on, whose `/Widths`,
`/ItalicAngle`, `/XHeight`, `/CapHeight` and `/StemV` each differ from the
face's: every glyph is emboldened, scaled, fitted and sheared through
`tinker_pdf_math`'s tangent ([fonts](fonts.md)), so the transforms are one
picture on every target; `metric_substitution.rs` holds each of its glyphs to
the design's arithmetic. `edited` is a page drawn under a turned and scaled
matrix with one edit of each kind made to it ([editing](editing.md)): an
object removed, one drawn under another matrix, one filled and stroked in
other colours, one dashed, one blended and one drawn earlier, a run given
other text, one another matrix and one another font, operators and a copy
inserted, and the same inside its form. `colour_glyphs` is a colour face's
glyphs written as Type 3 procedures ([fonts](fonts.md)), built in
`tests/colour_support/`: a `COLR` version 1 graph — a reflected linear
gradient multiplied over a padded radial one with a translucent stop, each a
calculator of the colour line in linear light, a soft mask and a blend mode —
an `sbix` PNG with an alpha placed by its strike's metrics, and an `SVG `
element of a path, a gradient and a `<use>` through the book's scene writer,
so the shadings' programs, the transparency they need and the scene's
operators are one picture on every target; `colour_fonts.rs` holds each kind
to its formulas. `overprint` is a page of two `/Separation` spots, built in
`benches/support/plates.rs` so the render bench draws the same bytes, over
whose process and spot inks a fill, a spot fill, a glyph, an image, a shading
and a transparency group are drawn under one graphics state setting `/OP`,
`/op` and `/OPM 1`, and it is one of three pages of the table rendered with
options of its own — each fixture names the `RenderOptions` it is hashed with,
the defaults for every other — and this one simulates overprint
([design/overprint-separations.md](../design/overprint-separations.md)), so
each paint's composite by the overprint model and the composite's conversion
to the output space are one picture on every target, through the bands, the
threads, the caches and a display list's replay alike; `overprint.rs` holds
the model to its closed form. A page with options of its own must hash
otherwise when drawn with the defaults, or its fingerprint would pin nothing
the options switch on. A command stream draws as a render with the switch off,
so its replay of the page is held to that render. `darkened_text` is the
`text` page drawn with `stem_darkening` on, each glyph moved outward before it
is filled ([design/hinting.md](../design/hinting.md), "Stem darkening").
`hinted_text` is three lines of Liberation Sans Regular, embedded whole, at
16, 11 and 8 points, drawn with `hinting` set to the face's own programs and
antialiasing off: each glyph fitted to the grid by its `fpgm`, `prep` and
glyph programs ([design/hinting.md](../design/hinting.md)), every pixel whole
or empty. `the_hinted_text_page_is_drawn_hinted` holds the page to report no
warning and to differ from the same page drawn without hinting, so a face
whose programs stopped reaching the interpreter fails rather than becoming the
pin. `variable_instances` is the builder's static instances of the committed
variable faces ([design/variable-fonts.md](../design/variable-fonts.md)): the
`glyf` face at its Black named instance and at coordinates no instance names,
and the CFF2 face at its heavy and wide named instance, a CID-keyed `CFF `
face, a line each, so the instancer's varied outlines are what is hashed.
`variable_cff2` is the committed CFF2 face itself in a `/FontFile3`
`/OpenType` stream, drawn at its default instance through a simple font and a
composite one, each `blend` at its default. Both faces are included by bytes,
so the `wasm32-wasip1` leg reads no file. Beside it and outside the table,
`postscript_hinting_is_stable_across_targets` pins the page
`postscript_support` builds byte by byte: `HImi-` in a bare CFF, an `OTTO`
face, a CID-keyed CFF and a Type 1 program, a line at each size from 9 to 16
points, drawn at 1x with `hinting` set to the glyphs' own hints, so each
glyph's stems, edge hints, zones, hint-mask and replacement regions, counter
group and flex are fitted by `stem_hints` at its size
([design/hinting.md](../design/hinting.md), "CFF and Type 1 hint
application"). Before its hash is compared the page is held to its ink floor,
to report no warning, and to differ from the same page drawn unhinted, so a
glyph the fitter stopped reaching fails rather than becoming the pin. Beside
it, `autohinted_text_is_stable_across_targets` pins the page
`autohint_support` builds byte by byte: `Hlnoxz` in a face that carries no
hints, as a TrueType face with no `fpgm`, `prep` or glyph program, a bare CFF,
an `OTTO` face, a CID-keyed CFF and a Type 1 program, none of whose glyphs
declares a stem, a line at each size from 8 to 16 points, drawn at 1x with
`hinting` set to `FontOrAuto`, so each face is measured from its own outlines
and each glyph's stems, zones, curves and the points between them are fitted
by the autohinter at its size ([design/hinting.md](../design/hinting.md), "An
autohinter"). Before its hash is compared the page is held to its ink floor,
to report no warning, to measure each of its five faces once, and to differ
from the same page drawn unhinted, so a glyph the autohinter stopped reaching
fails rather than becoming the pin. `hyphenation` is the first page of a book
generated in the test, one chapter in British English whose paragraph of long
words is set in `hyphens: auto`, opened at 288 × 360 points: its lines break
at the vendored `en-GB` dictionary's points
([design/hyphenation.md](../design/hyphenation.md)) and draw a hyphen there,
so the trie's walk, the points joined to the line breaker's opportunities and
the hyphen at a line's end are one picture on every target. Its text holds no
hyphen of its own, and the fixture asserts that at least one of the page's
lines ends in one, at an automatic point, before it is hashed. It needs the
dictionaries, so the page, and its entry in each of the file's tables, exist
only in a build with the feature, and the file is run once without it and once
with it on every target. `fallback_produced` is an HTML document laid out by
`DocumentBuilder::from_html`, a word each of Armenian, Georgian, Ethiopic and
Cherokee and a line of mathematics, each drawn in the face the fallback lookup
gives it and embedded as a composite font ([fonts](fonts.md), "The fallback
lookup"): the lookup, the faces' shaping and their embedding are one picture
on every target, and the page asserts it embeds two fallback faces at least
before it is hashed. `fallback_read` draws the same scripts' characters
through the reading path: an unembedded simple font whose `/Differences` names
them, which no provider draws, each glyph a character of its own in the face
the lookup gives it, and with `bundled-fonts` the summation in the font's
Liberation substitute, which has it; before it is hashed each glyph's ink is
held to the box its face's outline fills there, so the page draws from the
fallback faces. They need the faces, so the two pages, and their entries in
each of the file's tables, exist only in a build with `fallback-fonts`, which
runs the file natively and under `wasm32-wasip1`; a build with `bundled-fonts`
as well holds entries of its own where it draws a page otherwise:
`fallback_read`'s summation, and `fallback_produced`'s spaces drawn through
their substitute, its command stream alone.

The `analytic_` pages are a different kind of fixture from the rest: their
pixels have a **closed-form right answer**, which
`crates/tinker-pdf/tests/render_analytic.rs` evaluates per pixel over the
whole page ([design/render-verification.md](../design/render-verification.md)).
Both files build the page through the same function in `tests/render_support/`,
so the document the equation adjudicates and the document the hash covers
cannot drift apart — and what the hash adds is the one thing the equation
cannot say, that the same arithmetic comes out the same on every target.
Every fixture asserts a minimum ink count and the absence of `UnreadableFont`
before it is hashed, so a fixture that draws nothing fails rather than
becoming a baseline.

**The options that change what a page's bytes are** — ink instead of light,
hard edges, coverage levels, the hard-edge rules and the thinnest line, a page
with nothing under it, premultiplied alpha, forced colours — are pinned beside
these rather than among them, in
`crates/tinker-pdf/tests/render_options.rs`: this file's `Fixture` renders
with the default options and nothing else, and its table is the one place a
determinism bug shows, so a row meaning "this page, but differently" does not
join it. Each is hashed the same way and floored by ink the same way, and the
same file holds that the defaults did not move: the blend grid's default render
there is this table's `analytic_blend`, copied. `levels_rules_and_widths_are_pinned`
holds the hard-edge page at levels apart and together, at 0 bits under each
rule, with anti-aliasing off under the centre and any-part rules and at
explicit thinnest lines, at 1x and 1.7x, to a table of its own
(`LEVELS_RULES_AND_WIDTHS`), every row checked and every moved line printed
before it fails; a value is recorded from the first target's run and held on
every target after it. `forced_colour_output_is_pinned` holds the forced
page — text, translucent and blended paint, a dashed stroke, a turned image, a
knockout ink group and a soft mask — in forced colours with and without
fill-to-stroke, black on white at 1x and in two hues at 1.7x, to
`FORCED_COLOUR_OUTPUT` the same way, each render's black-on-white coverage
floored by ink first; the page embeds its face, so one table serves both
builds. `placed_annotation_output_is_pinned` holds a page turned a quarter
whose annotation is flagged `/NoZoom` and `/NoRotate`, at magnification 2,
where 12.5.3 places the appearance at half its size and upright about its
fixed corner, to `PLACED_ANNOTATION_OUTPUT`. The local `wasm32-wasip1` run
takes that file as well.

**The bitmap toolbox's output** is pinned the same way, over a committed
render rather than a page: `crates/tinker-pdf/tests/bitmap_toolbox.rs`'s
`the_toolbox_is_stable_across_targets` lays the shading golden out in RGBA
with an alpha plane, and in ink and Lab, and hashes each operation's output
as a render is hashed — gamma at four exponents, the two inversions, the
tint, grayscale, the three reductions' answers, scales down and up, a
subsample, and conversions into and out of ink and Lab, and of them at sixteen
bits the ones whose arithmetic is not the bytes' over again — to its own table
(`TOOLBOX_FINGERPRINTS`), each map checked to change its input. Gamma's
table, built through `tinker_pdf_math::pow`, and Lab's arithmetic, through
`tinker-pdf-color`, are where a platform transcendental would show first, and
a hash two targets disagree on is a determinism bug there as everywhere.

**A page's separations** are pinned plate by plate:
`crates/tinker-pdf/tests/separations.rs`'s
`separations_are_stable_across_targets` draws the separations fixture — four
spots in fills and a stroke, in text set in an embedded face, in a knockout
group under a blend mode and an alpha and in a group of DeviceRGB, in an image
of two spots and a stencil, in an axial ramp and in a mesh, the page the render
group times (`benches/support/plates.rs`) — through `Page::separations` at
72 dpi, and hashes each of its eight plates as a render is hashed, the
dimensions with it, to its own table (`SEPARATION_FINGERPRINTS`), each plate
floored by ink first and the render held to draw with no warning. The face is
embedded and every byte of the page is written in the test's support, so one
table serves both builds and nothing is read at run time.

**A proofed page** is pinned through each proof:
`crates/tinker-pdf/tests/soft_proof.rs`'s
`proofed_pages_are_stable_across_targets` draws the soft-proofing page — fills
in DeviceRGB, DeviceGray, DeviceCMYK and an `ICCBased` space, a `/DeviceRGB`
group, an annotation, images and shadings of those colours — through a LUT
CMYK proof handed over, through its own `GTS_PDFX` output intent carrying the
same profile, through that proof showing its paper, and through a matrix/TRC
RGB proof, and hashes each render as a render is hashed, the dimensions with
it, to its own table (`PROOFED`): the device leg's tables, the display leg's
integer arithmetic and the composite on a CMYK device's plates are the same
bits on every target. Both profiles and every byte of the page are written in
the test, so nothing is read at run time.

**A halftone is pinned by each screening**: `render_options.rs`'s
`halftones_are_stable_across_targets` screens the halftone page — a grey ramp,
an axial shading, an image of a gradient and a word in an embedded face — to
one bit by ordered dither and by error diffusion at 1x and 2.5x, and hashes
each `Bilevel`'s width and height, big-endian, and its packed rows to its own
table (`HALFTONES`), each page holding black bits and white ones and drawn with
no warning: the threshold comparison and the integer diffusion are the same
bits on every target. The face and every byte of the page are written in the
test's support, so one table serves both builds and nothing is read at run
time.

**LCD text is pinned in each stripe order**: `lcd_text.rs`'s
`lcd_text_is_stable_across_targets` renders a page of the synthetic face —
two lines set by their own advances, the second at other sub-pixel phases,
and a glyph large enough to be drawn as a path — at 1.5x in RGB and in BGR
stripes ([design](../design/lcd-text.md)), at the default contrast and at
level 4, and hashes each render's width and height, big-endian, and its bytes
to its own table (`LCD_TEXT`), each drawn with no warning and holding pixels
whose channels part: the three-times fill, the integer filter, the
per-channel composite and the contrast table are the same bits on every
target. The face and every byte of the page are written in the test, so one
table serves both builds and nothing is read at run time.

**Each render control is pinned**: `render_options.rs`'s
`render_controls_are_stable_across_targets` renders a page of a stroke, a fill,
a ramp and an image each under a clip, a tiling pattern whose cell shows a
glyph, fills and clips an image, a word in the synthetic face and two glyphs of
a Type 3 font at 1.5x under each class culled, the two presets and each class
forced black ([design](../design/render-controls.md)), and hashes each
render's width and height, big-endian, and its bytes to its own table
(`CONTROLS`), each drawn with no warning, painting, and unlike the page drawn
without the control. The face and every byte of the page are written in the
test and its support, so one table serves both builds and nothing is read at
run time.

**A layout-only render is pinned**: `render_options.rs`'s
`layout_only_output_is_pinned` renders a page of an image drawn whole, turned
and clipped, an image mask, a JPX codestream no decoder takes, a JPEG cut
short, an inline image, a tiling cell drawing an image and a word in the
synthetic face at 1.5x with every image its placeholder
([design](../design/render-controls.md)), and pins its hash, the render
warning of nothing and its display list's replay painting the same bytes.

**A render paused every k events is the page**: `determinism.rs`'s
`a_render_paused_every_k_events_is_the_direct_render` draws every fingerprint
fixture from its display list in steps of 1, 2, 3, 7 and 64 events, with and
without its annotations, a partial result taken at every pause, and holds the
finished bitmap to the direct render's pixels, size, format and warnings, each
step's progress to exactly its budget, and a list that is not retained to one
step ([design](../design/progressive-render.md)); its fixtures are the
fingerprints', so its bytes are theirs on every target.

**A page drawn in bands is the page.**
`banded_rendering_reproduces_every_fingerprint` renders every page of the
table as four horizontal bands through `RenderOptions::region`, stacks them
in order and holds the result to the page's own committed fingerprint, so it
adds no hash. `render_regions.rs` holds ruling 5's tiles to the whole page
they come from; this holds the bands to the committed value itself, on every
target the roster runs on, `wasm32-wasip1` among them.

**A page at sixteen bits tops out at the page.**
`every_fingerprint_s_sixteen_bit_render_tops_out_at_its_eight_bit_render`
renders every page of the table with its own options in the 16-bit format of
the one they name ([rendering](rendering.md), "The facade at sixteen bits"),
and holds each sample's top byte to the byte the 8-bit render holds at the
same place, that 8-bit render to the page's committed fingerprint, and the
16-bit render to the page's ink floor and its font check, so it adds no hash.

**A page at sixteen bits is pinned too.**
`sixteen_bit_rendering_is_stable_across_targets` renders every page of the
table the same way and hashes each 16-bit render as a render is hashed, the
dimensions with it and each sample two bytes high byte first, to its own
table (`FINGERPRINTS16`), each floored by ink and checked for `UnreadableFont`
first: the low bytes the design computes below each byte
([design/sixteen-bit.md](../design/sixteen-bit.md)) are the same bytes on
every target, and the byte order is pinned with them. Like the 8-bit table's,
its `hyphenation` entry exists only in a build with the feature.

**A page drawn on threads is the page.**
`parallel_and_banded_renders_are_the_fingerprints` draws every page of the
table on 2, 3, 4 and 7 threads of the engine's pool — named that many times
in one `Document::render_pages` walk, so that many workers draw it at once,
and drawn in that many bands through `DisplayList::render` and
`Page::render` ([rendering](rendering.md), "A page in bands") — and holds
each to the page's committed fingerprint, so it adds no hash either. On
`wasm32-wasip1` no thread starts, and the walk and the bands are drawn and
stitched on the caller, which must come to the same bytes.

**What a document keeps across its renders is what it computes.**
`warm_and_starved_caches_render_the_fingerprints` renders every page of the
table twice through a document whose cache budget keeps everything its
renders compute ([rendering](rendering.md)'s "The document's cache"), so the
second render is served by the cache, and twice through one whose budget of
zero keeps nothing, so every request computes again; each render is held to
the page's committed fingerprint and to the warnings a render with no budget
reports, so it adds no hash. Every kind the cache keeps is under it, since a
page renders through every kind its document keeps, and so that it cannot
stop exercising the cache unnoticed the warm second renders must find
something kept between them and the starved ones nothing.
`budgets_stated_at_open_render_the_fingerprints` does the same with each
budget stated at open, which charges the document's parsed objects beside its
cache: under a budget of zero no parsed object is kept and every read parses
again, and each render is held to the page's fingerprint and warnings all the
same.

**A patched page is the page.**
`a_patched_render_reproduces_the_edited_pages_fingerprint` appends an
annotation edit fixed in the test — a square's appearance redrawn, a second
annotation moved onto it, a third added — to a page of shapes and an image
under two annotations, patches the page over its render before the edit by the
rectangle the edit changed (`Appended::patch`, [rendering](rendering.md)), and
renders it whole: the patch takes the page rather than rendering it whole, and
both bitmaps hash, as the table's pages hash, to one committed value of their
own, `PATCHED_PAGE`, on every target the roster runs on. It is the edited
page's alone, so it joins no table and moves no other fingerprint.

**The device-dependent state is pinned page by page**:
`crates/tinker-pdf/tests/device_state.rs`'s
`device_dependent_rendering_is_stable_across_targets` draws a page under each
key the renderer applies — four transfer functions over a fill, an image and
a shading; black generation and undercolour removal on ink; a flatness of
20; a smoothness of 0.05 over a Coons patch; stroke adjustment over a thin
line on a fractional offset; an element under a soft mask in a knockout group
with the alpha source on; and translucent overlapping glyphs of one text
object knocked out — and screens the 1-bit output by a type 1 round-dot
screen, by the type 6, type 10 and both type 16 threshold arrays, and by a
type 5 whose grey is a type 1 line screen, and hashes each as a render is
hashed, the dimensions with it, to its own table (`DEVICE_FINGERPRINTS`),
each render held to have painted something and warned of nothing. The
spot-function cells and the screened pages are where a platform
transcendental would show first. Every byte of each page, its faces and its
functions included, is written in the test, so one table serves both builds.

**A print render's hairlines are pinned as two pages.**
`a_print_render_s_hairlines_are_stable_across_targets` (`print_marks.rs`) draws a
page that strokes a line in every way there is, and one that fills its rules as
thin rectangles, each a twentieth of a point wide, for print with a minimum of half
a point ([rendering](rendering.md), "Hairlines in print"), and holds the SHA-256 of
each one's pixels to a committed value. What a rectangle becomes is worked out in
square roots and divisions that no other page asks for.

**The SVG writer's output** is pinned beside the render fingerprints:
`svg_output_is_stable_across_targets` writes every page of the table with the
default `SvgOptions` and holds the SHA-256 of its markup to a committed value.
The markup carries arithmetic a render does not show — each coordinate
rounded to four places and printed at its shortest, each pen measured
through its transform — and what the writer rasterises reaches it through the
renderer and the PNG encoder. Text is written as the outlines of the
fixtures' own faces, so one table serves both builds. Each page is held to
write at least one drawing element, and to report neither an unreadable font
nor a truncation, before it is hashed.

**The page analysis's box** is pinned beside them:
`the_mark_boxes_are_the_same_on_every_target` analyses every page of the
table with the default options and holds the box of its marks, each number
at its shortest and the box in pixels, to a committed value. The box is
arithmetic a render does not show — a curve's extremes through a square root,
a stroke's outline, the page's transform rounded outward — so a target that
computes it differently fails here as one that draws differently fails above.

Beside them, **document byte-hashes** pin the writer as well as the renderer:
a synthesised PDF, a synthesised fixed-layout document and a synthesised book
are each hashed as *bytes*, which is where object numbering, dictionary key
order and stream framing are pinned — none of which a rendered hash can see.
`a_book_is_stable_at_each_page_box_and_the_two_boxes_differ` asserts the
two-box claim above: the book is stable at 432 x 648 and at 600 x 800, and
the two differ in bytes and in page count. The book's two digests are each
build's own, for the faces a build carries draw what a default build's do
not ([fonts](fonts.md), "The fallback lookup"): its Japanese line is drawn
from FT-01's Source Han Sans JP where the build carries `cjk-fonts` (a
`bundled-fonts` build among them), and its NON-BREAKING HYPHEN from Noto Sans
where it carries `fallback-scripts`. The digests with both are of a build that
carries every fallback group, as `fallback-fonts` does: the writer names a face
by its slot among those the build carries, and the region faces' slots are the
last. The `epub` row of each table, a page of the book that draws the hyphen
and no Japanese, is one value without `fallback-scripts` and another with it;
its command stream, which names the face by its slot among the faces the build
carries, is another again with `cjk-fonts` too. A fourth pins the save door's
embedding pass (`docs/design/font-embedding.md`):
`the_rewritten_document_with_embedded_faces_is_the_same_bytes_on_every_target`
saves a standard-14 page and an unembedded TrueType page with
`SaveOptions::embed` asking a synthetic face, built byte by byte in
`tests/embed_support`, and holds the two documents' hashes, joined and hashed,
to a committed value: the cut program, the descriptor computed from the
face's tables, the widths written and the subset tag are bytes a render does
not see all of.

**A page rendered in bands is pinned as a file.**
`a_page_rendered_in_bands_to_png_is_the_same_bytes_on_every_target` draws
the `text` page at 300 dpi in 37-row bands through `Page::render_into` into a
`PngSink`, holds the file to the page's own `to_png` byte for byte and the
warnings to the page's, and holds its SHA-256 to a committed value
(`BANDED_PNG`): each band a region of the page drawn through its glyphs, and
the rows of every band handed to one deflater, on every target the roster
runs on.

**A document search is pinned by its hits.**
`document_search_is_stable_across_targets` searches a built three-page
document for a dozen needles under each keep- option and the page search's
options (`docs/design/document-search.md`), and hashes every hit forwards —
its pages, each quad's corners by their bits, its text and the text around
it — to a committed value (`DOCUMENT_SEARCH`). Before it hashes, it holds each
search's hits backwards to be its hits forwards in reverse, and the searches
together to find hits across a page break and inside one line, so a search
that stops finding fails rather than becoming the pin.

**A pattern search is pinned by its hits.**
`regex_search_is_stable_across_targets` searches each page of the same
document for a pattern of each construct family — literals and code points,
classes and shorthands, anchors and word boundaries, alternation and groups,
greedy and lazy counts (`docs/design/regex-search.md`) — under every
combination of the three switches, and hashes each hit's quad, its corners by
their bits, with its page and its pattern to a committed value
(`REGEX_SEARCH`). The parser, the compiler and the simulation use integers and
fixed orders alone. Before it hashes, it holds the patterns to find hits under
every combination, so a search that stops finding fails rather than becoming
the pin.

**The word-box formats are pinned by their bytes.**
`word_box_formats_are_stable_across_targets` writes TSV, bbox HTML, hOCR,
ALTO and each page's PAGE XML (`docs/design/word-boxes.md`) for three built
pages — a left-to-right page with a line turned thirty degrees, a
right-to-left line drawn in visual order, and the first page under
`/Rotate 90` and a crop box — at 72 and 144 dpi, and for a model filled with
no page, and hashes them together to a committed value (`WORD_BOX_FORMATS`).
The pages draw through a face the test synthesises, so a default build and a
`bundled-fonts` one read the same text and write the same bytes; every box is
arithmetic on the page's quads and every `textangle` the engine's own `atan2`
(ruling 4). Before it hashes, it holds each to have words, a turned line's
angle and polygons and a right-to-left line, so pages that stop reading fail
rather than become the pin.

**Selection and copy are pinned by their answers.**
`selection_is_stable_across_targets` reads the word-box fingerprint's pages
(`docs/design/selection.md`) and hashes the character a grid of points over
each crop box hits; the selection between pairs of characters' centres under
each snap — its ends, each quad's line and its corners by their bits, and its
copied text; the text of the crop box's quarters by the rectangle rule; and
the crop box's corners carried onto a picture at 72 and 150 pixels an inch and
back, by their bits — to a committed value (`SELECTION`). Every comparison is
of numbers the page holds, ties broken by order. Before it hashes, it holds
each page's whole selection to copy `plain_text()` less its last line feed, so
a copy that stops reading fails rather than becoming the pin.

**Links written from detected links are pinned as a file.**
`created_links_are_the_same_bytes_on_every_target` writes the links a built
page's text writes — drawn through a face the test synthesises, so both
builds read the same text — as link annotations through `create_links`, a
turned line's among them, saves the document, holds it to the validate-on-save
helper and its SHA-256 to a committed value (`CREATED_LINKS`): each
annotation's `/Rect`, `/QuadPoints` and `/URI` action. Before it hashes, it
holds six links to be written, the one with a host outside ASCII as the URI
RFC 3987 maps it to.

**An edited page is pinned as a file.**
`an_edited_document_is_the_same_bytes_on_every_target` saves the page the render
fingerprint `edited` draws, holds it to the validate-on-save helper and its
SHA-256 to a committed value (`EDITED_DOCUMENT`), so every number the edits
computed is held to its last place: the `cm` solved for each matrix asked for, the
text matrix put back after a run set apart, the displacement that takes up a change
of advance. Its text is set in the face it embeds, so a default build and a
`bundled-fonts` one write the same bytes. Before it hashes, it reads the saved page
back and holds each edit's object to what the edit asked, so a page that lost an
edit fails rather than becoming the pin.

**A text box is pinned as a document.**
`a_filled_text_box_is_the_same_bytes_on_every_target` fills one box, justified,
with a Latin paragraph divided at a soft hyphen, a Hebrew one and a Japanese
one ([creation](creation.md), *Shaped text*), in an embedded Liberation face
and a font named by its character collection, both given by the test, and
holds the document's SHA-256 to a committed value (`TEXT_BOX`): where each
line breaks, where each glyph stands on it, and the fonts that draw it. Before
it hashes, it holds the page to read as the lines the box says it set, one of
them to end at a soft hyphen, and the overflow to be reported.

**A table of contents is pinned as a document and as pixels.**
`a_table_of_contents_is_the_same_on_every_target` sets a built document's
outline of two levels on pages of its own ([editing](editing.md), *A table of
contents*), in an embedded Liberation face the test gives, saves the document,
renders the pages of contents, and holds the SHA-256 of the file and the
pixels to a committed value (`TABLE_OF_CONTENTS`): where each title breaks,
where its number and its dots stand, and the links. Before it hashes, it holds
the contents to two pages, a link an entry, and the last number to be its
page's place.

**A paginated page is pinned as a document and as pixels.**
`a_paginated_page_is_the_same_on_every_target` puts a header and a footer of
tokens on the pages of a built document ([editing](editing.md), *Headers and
footers*), in colour and in an embedded Liberation face the test gives, saves
the document, renders its last page, which is cropped and shown turned, and
holds the SHA-256 of the file and the pixels to a committed value
(`PAGINATED_PAGE`): what each token stands for there, where each text stands
by its width, and the record of what was put on. Before it hashes, it holds
the page to say those things and the record to be read back.

**A numbered page is pinned as a document and as pixels.**
`a_numbered_page_is_the_same_on_every_target` numbers two built documents one
after the other ([editing](editing.md), *Bates numbers*), the second of
PDF 2.0, in an embedded Liberation face the test gives, saves them, renders the
last page of each, and holds the SHA-256 of the files and the pixels to a
committed value (`NUMBERED_PAGE`): how a number that outgrows its digits is
written, where it stands by its width, and what kind of artifact it is. Before
it hashes, it holds each page to bear the number its document's range says is
the last.

**A watermarked page is pinned as a document and as pixels.**
`a_watermarked_page_is_the_same_on_every_target` puts three watermarks on a
built page that is cropped and shown turned ([editing](editing.md),
*Watermarks and backgrounds*): a picture under all it draws, as large as covers
it at an angle; a text of two lines in an embedded Liberation face the test
gives, turned by no quarter and seen through, for paper alone; and an SVG as an
annotation, for a screen alone. It saves the document, renders the page for
paper and for a screen, and holds the SHA-256 of the file and the pixels to a
committed value (`WATERMARKED_PAGE`): where each stands, by the turn's own sine
and cosine and by what the letters cover. Before it hashes, it holds the two
renders to be other pictures and the records to be read back.

**A stream of PWG Raster is pinned as its bytes.**
`a_page_of_pwg_raster_is_the_same_on_every_target` (`print_streams.rs`) writes a page
of a gradient, inks, a spot and something half open as grey, black, sRGB, ink, bits,
Adobe RGB at eight bits and sixteen, and its five plates, each with its image box
measured and turned as the back of a sheet, and holds the SHA-256 of the stream to a
committed value (`STREAM`): the gamma of Adobe RGB is `tinker_pdf_math`'s, and the
rest is in integers.

**A page with a printer's marks round it is pinned as two documents and their pixels.**
`a_page_with_a_printer_s_marks_is_the_same_on_every_target` (`print_marks.rs`) marks a
turned page of two inks and a spot, by annotations and in its content
([editing](editing.md), *Printer's marks*), with a line of information in a face the
test builds, saves each and draws it for print, and holds the SHA-256 of the files and
the pixels to a committed value (`MARKED_PAGE`): which squares there are is read off
the page's plates, and where they stand off its boxes.

**A document with pages laid on it is pinned as a document and as pixels.**
`an_overlaid_document_is_the_same_on_every_target` lays the two pages of a
document written by hand, one of them cropped, turned, of a `/UserUnit` of its
own and with an annotation, on the four of a built one, in a layer and by a map
that repeats them ([editing](editing.md), *Pages on pages*). It saves the
document, renders every page, and holds the SHA-256 of the file and the pixels to
a committed value (`OVERLAID_DOCUMENT`): where each is laid and how large, and
what of a page is brought along. Before it hashes, it holds the map to be the
pairs of pages it stands for and every page to look otherwise than it did.

**A sheet with pages on it is pinned as a document and as pixels.**
`an_imposed_sheet_is_the_same_on_every_target` puts four pages of several sizes,
one of them turned and one cropped, on one side of A4 paper, a line around each,
with the crop marks and the registration marks of a poster's sheet
([editing](editing.md), *Imposition*). It saves the document, renders the sheet,
and holds the SHA-256 of the file and the pixels to a committed value
(`IMPOSED_SHEET`): where each page is put, which is worked out of the sizes of the
paper and of the pages, and how the marks are drawn. Before it hashes, it holds
the sheet to have its four pages and every kind of mark.

**The frames of a transition are pinned as pixels.**
`the_frames_of_a_transition_are_the_same_on_every_target` renders two pages with an
alpha, at a byte a component and at two, and makes three frames of every style of
12.4.4 between them, with each thing a style goes by
([rendering](rendering.md), "Transitions"). It holds the SHA-256 of all of them to a
committed value (`TRANSITION_FRAMES`): which pixel is which page's at a step, and how two
colours are mixed. Before it hashes, it holds each frame to be neither page, but for the
style that puts the one in the place of the other.

**Merged documents are pinned as files and as pictures.**
`merged_documents_are_the_same_bytes_on_every_target` puts two documents into a
third through `Merge`, one after its pages and one between them, and saves it
under each renaming and each outline mode ([editing](editing.md)). The
three have one of each kind of thing a merge joins, under one name: a destination
that a link and an outline item say, an embedded file, a script, a field, a type and
an identifier of the structure, a layer, page labels. It holds each file to the
validate-on-save helper and its SHA-256 to a committed value (`MERGED_DOCUMENTS`),
and the picture of every page, size and pixels, to another (`MERGED_PAGES`), one for
both, since what a name is called draws nothing. The text is set in the face each
document embeds, so a default build and a `bundled-fonts` one draw the same. Before
it hashes, it holds each name of each document put in to be renamed, nothing to be
warned of, each page to draw what it draws in its own document, each link to lead to
the other page of its own, and the labels, layers, fields, files, scripts and
outline items of all three to be there, so a merge that loses one fails rather than
becoming the pin.

**A PDF with pages of every other format is pinned as a file.**
`pages_of_every_format_put_into_a_pdf_are_the_same_bytes_on_every_target` puts the
documents of `testdata/formats/` — a book, a comic, a drawing, Markdown, an HTML
page, an XPS document, a picture and an FB2 book, each laid out on the page the
facade lays it out on where nobody asks for another — one after another between the
two pages of a PDF, through one `Merge`, and saves it. It holds the file to the
validate-on-save helper and its SHA-256 to a committed value (`INSERTED_FORMATS`).
Before it hashes, it holds each page put in to draw and to say what it does in the
document it was opened as, in a face given to both, and each link between two pages
of one to lead between them, so a conversion that loses one fails rather than
becoming the pin. The hash is of the file alone: its text is set in standard faces
it does not embed, which a `bundled-fonts` build draws and a default one does not.

**A cleaned page is pinned as a file.**
`a_cleaned_page_is_the_same_bytes_on_every_target` cleans a page and the form it
draws ([editing](editing.md), "Cleaning"), holds the saved document to the
validate-on-save helper and its SHA-256 to a committed value (`CLEANED_DOCUMENT`):
numbers in their shortest form from what was read of them, strings and names in every
escape, an inline image as it stands, and what the page leaves saved, set and open
closed. Before it hashes, it holds the page's content to what it comes to.

**A page with its placeholders replaced is pinned as a file.**
`a_replaced_page_is_the_same_bytes_on_every_target` shows a value in the place of
each of a template's placeholders, set in subsets of two Latin faces: a Greek one
in the middle of its room and one down a column of the first, whose fonts gain the
glyphs from the whole face; a Greek one on a line and one down a column of the
second, which are shown in the first; an Arabic one held to the right on a line
turned, spaced, narrowed and raised, in Noto Sans Arabic; and a character no face
has, by its name. It saves the document, holds it to the validate-on-save helper
and its SHA-256 to a committed value (`REPLACED_PAGE`): the numbers that place
each value and each glyph of it; the subset, the widths and the vertical metrics
of each font made; and the programs that gained glyphs, with what their fonts say
of those. The faces are handed over, so a default build and a `bundled-fonts` one
write the same bytes. Before it hashes, it holds what is told of each value and
reads each back, so a page that lost a value fails rather than becoming the pin.

**A page whose paragraphs were given other texts is pinned as a file.**
`an_edited_paragraph_is_the_same_bytes_on_every_target` gives other texts to
four paragraphs of a page ([design](../design/text-editing.md)), each set in a
subset of one of two Latin faces: one that fills its box on lines that are
turned, with a letter its font gains from the whole face; one from right to left
with a word of Latin in it, whose words are shown by other runs than they were;
one down columns; and one of a line whose face lacks a character, which is shown
in the other. Each but the last takes a line more, in the area given for it. It
saves the document, holds it to the validate-on-save helper and its SHA-256 to a
committed value (`REWORDED_PAGE`): where each line is broken, what each space of
a filled one takes of what is left, and the matrix of each word and each glyph
set anew, which are arithmetic on the page's matrices and the fonts' widths, a
length among them the root of a sum of squares, which IEEE 754 rounds alike
everywhere. The face is handed over, so a default build and a `bundled-fonts`
one write the same bytes. Before it hashes, it reads each text back, as a
paragraph and by extraction, so a page that lost one fails rather than becoming
the pin.

**A page of outlines is pinned as a file.**
`an_outlined_page_is_the_same_bytes_on_every_target` draws the text of a page as
outlines ([editing](editing.md), "Text to outlines") and holds the saved document the
same way (`OUTLINED_DOCUMENT`): an embedded face's quadratics raised to cubics, filled,
stroked, clipped by, and as one path where they overlap and let through what is under
them; and a Type 3 font's procedures, written out and as a form. A point is the products
and sums of its matrices, with nothing of the platform's in them.

**A comparison is pinned by its report.**
`a_comparison_is_the_same_bytes_on_every_target` compares the two versions of a
lease in `testdata/versions/` ([content and text](content-and-text.md)) and holds the
SHA-256 of the report, as JSON and then as text, to a committed value
(`COMPARISON`): what each change is, its words, their quads and how they are set. The
text is in Helvetica, whose widths every build compiles in, so a default build and a
`bundled-fonts` one write the same bytes. Before it hashes, it holds the changes to
be the edits the second version was made with, one of each class at least, so a
comparison that misses one fails rather than becoming the pin.

**A recoloured page is pinned as three files.**
`a_recoloured_page_is_the_same_bytes_on_every_target` states the colours of a page in each
of the device spaces ([editing](editing.md), "Recolouring"), holds each saved document to
the validate-on-save helper and the SHA-256 of all three to a committed value
(`RECOLOURED_DOCUMENT`): colours of the device spaces, of a calibrated one, of `/Lab` and of
a profile, stated by operators, samples, a palette, ramps, a mesh and a spot. What a
function comes to is reckoned by the crate's own curves, so the bytes are the same wherever
that is. Before it hashes, it holds the page to how much of it was converted.

**A trimmed page is pinned as a file.**
`a_trimmed_page_is_the_same_bytes_on_every_target` trims a page to its crop box with
margins and crops it to what it draws ([editing](editing.md), "Trimming"), and holds the
saved document the same way (`TRIMMED_DOCUMENT`): text at an angle whose runs are placed
anew where one before them goes, paths, an image and a shading on each side of the edge
and across it, and a form that is another at each of its two places. Where a glyph and a
curve reach is read from their points by products and sums, and a run is placed by the
matrices the page has. Before it hashes, it holds the page to how much of it was taken
out.

**An optimised document is pinned as a file.**
`an_optimised_document_is_the_same_bytes_on_every_target` writes one page by the preset
that leaves the least, `Preset::Screen` ([writing](writing.md)), and holds the saved
document the same way (`OPTIMISED_DOCUMENT`): content that states its numbers at length,
two subsets of one face that become one program and a Type 1 program that becomes a CFF,
a picture brought down with its soft mask, each sample weighed by its opacity, and a
one-bit image coded by its symbols. Before it hashes, it holds the save to what each pass
did.

**What becomes of object streams is pinned as four files.**
`each_object_stream_policy_is_the_same_bytes_on_every_target` saves a file whose objects
lie in two object streams by each of the policies a save has for those
([writing](writing.md), "Which objects lie in object streams"), and holds the SHA-256 of
the four files to a committed value (`OBJECT_STREAM_POLICIES`): with none, with every
object that can be in one packed anew, with each in the stream that it came in, and with
the others packed beside those. Before it hashes, it holds each file to where its policy
has every object.

**What a file says of itself alone is pinned as eight files.**
`each_write_switch_is_the_same_bytes_on_every_target` saves two documents known by what
they say and by the identifier for tests, their streams ending on a line before
`endstream` and on that of it ([writing](writing.md)), and holds the SHA-256 of the eight
files to a committed value (`WRITE_SWITCHES`). Before it hashes, it holds both documents
to `FileIdentifier::STATIC` where that is asked for, and to strings of their own, the same
in every save, where it is not.

**The normalised form is pinned as two files.**
`the_normalised_form_is_the_same_bytes_on_every_target` writes a file of odd values and one
whose objects lie in object streams in it ([writing](writing.md)), and holds the SHA-256 of
the two to a committed value (`NORMALISED_FORMS`). The digits of a real that fifteen do not
say are looked for by reading them, so this pins what the reader makes of a decimal too.

**An annotation's text is pinned by its JSON.**
`annotation_text_is_stable_across_targets` reads every annotation of the
subtype fixture page `annotation_text.rs` reads — one of each subtype but
`/Popup`, a pop-up, a hidden one, a two-state one and a marked sequence —
through `Page::annotation_text`, writes each answer as `TextWriter`'s JSON in
the page's text frame, each character with its flags, or the reason it is
not drawn, and hashes them in
`/Annots` order to a committed value (`ANNOTATION_TEXT`). Each character's
box is arithmetic on the appearance's matrix, 12.5.5's fit and Helvetica's
standard widths, which every build compiles in, so a default build and a
`bundled-fonts` one write the same bytes. Before it hashes, it holds every
drawn annotation to read the text its appearance writes and the pop-up and
the hidden one to be refused, so a page that stops reading fails rather than
becoming the pin.

**The inferred reading order is pinned by what it reads.**
`the_inferred_order_is_stable_across_targets` infers every page of four
built documents with the defaults
([design/reading-order.md](../design/reading-order.md)) — two columns drawn
across the page line by line; a page of body text with two raised reference
marks and two notes under a rule, drawn note, body, note; six pages of two
columns with a verso and a recto running head and a page number; and
paragraphs above and below a ruled table beside a column of text — and
hashes each order's permutation, its column count and each block's role,
band, column and start, and each region of the same inference, its role, its
rectangle's corners by their bits, its band, its column and what it holds,
to a committed value (`INFERRED_ORDER`). The documents are drawn in
Helvetica, whose text reads alike in a default build and a `bundled-fonts`
one, so one value holds both. Before it hashes, it holds the regions' order
to be the page's inferred order, the columns drawn across the page to be read
down them, and the fixtures to read two columns, footnotes, a running head,
a page number and a table, so a fixture that stops exercising the inference
fails rather than becoming the pin.

**A document's tables are pinned as they are written out.**
`table_exports_are_stable_across_targets` writes the tables of three built
pages as CSV, Markdown, JSON and HTML
([design/table-reconstruction.md](../design/table-reconstruction.md),
"Exports") and hashes the four together to a committed value
(`TABLE_EXPORTS`): a ruled table joined over two pages under a header it
repeats, with a cell over two rows, one over two columns, one that holds a
table of its own, one of two lines and every character a format escapes; a
table set in columns with no rule; and one its tags state, counted from the
right, with a summary, a header of each scope and a cell that names its
headers. The text is drawn in Helvetica, whose widths every build compiles
in, so one value holds a default build and a `bundled-fonts` one, and every
box is arithmetic on the page's quads written to three places. Before it
hashes, it holds each format to hold what it writes of each of them, so a page
that stops reading fails rather than becoming the pin.

**A document's Markdown and its chunks are pinned as they are written.**
`markdown_export_is_stable_across_targets` exports a book built in the test
([design/markdown-export.md](../design/markdown-export.md)), once by the tags
its conversion writes and once with them hidden, and hashes each export's
Markdown and the JSON of its chunks, for two budgets, to a committed value
(`MARKDOWN_EXPORT`): headings, a paragraph that a page's end cuts, lists in a
list with numbers of their own, a table whose cells span, emphasis in the middle
of a word, a link of each kind, an image, a formula, accented letters and text
that Markdown would read as its own. The formula is set in a face of mathematics
that the book brings, which draws its variables in letters that are not the ones
they are, and the rest in the faces every build has, so one value holds a
default build, a `bundled-fonts` one and a `fallback-fonts` one. What the pages
draw is told apart by where it stands and how large it is, and a chunk's boxes
are arithmetic on the page's quads written to three places. Before it hashes, it
holds each export to say what the book does, so a book that stops saying it
fails rather than becoming the pin.

**Fonts corrected by their outlines are pinned as they are saved.**
`a_corrected_to_unicode_is_stable_across_targets` reads a built page whose
fonts say nothing of their codes — a composite font under a `/CIDToGIDMap` and
one without, a simple font whose names say nothing and a symbolic one with no
encoding, each a subset of the committed Liberation Sans — by the outlines of
its glyphs, writes what they read as into the fonts
([design/glyph-matching.md](../design/glyph-matching.md), "Writing the
correction"), and hashes the file saved in each write mode to a committed value
(`CORRECTED_TO_UNICODE`). The face the glyphs are looked up in is handed in,
and comes before those a build carries, so one value holds a default build and
a `bundled-fonts` one. Before it hashes, it holds each file to read as the page
was written, with no match made, so a match that is no longer found fails
rather than becoming the pin.

**A page's vector data is pinned with its drawings.**
`vector_data_is_stable_across_targets` reads a built page's fills, strokes
and clips (`Page::vector_data`, `docs/design/vector-data.md`), its annotation
among them — a background and a page-wide frame, a dashed, capped and joined
stroke and a curve's fill under a turned CTM, a stroke under a CTM that scales
its axes apart, a `B` path and a transparency group at `ca 0.5` inside a clip,
an even-odd CMYK fill and a dashed line drawn as pieces, on a page whose crop
box is not its media box — and hashes every item's fields, every number by its
bits, its scopes and the drawings the items cluster into, to a committed value
(`VECTOR_DATA`): segments carried through the CTM, a stroke's page width one
product and one `sqrt` (ruling 4), and the drawings compared as ranks of boxes
padded by one sum. Before it hashes, it holds the page to its known drawings —
the background and the frame a drawing each, the dashed pieces one — and to a
`B` item and a group's scope, so a page that stops reading fails rather than
becoming the pin.

**A template's values are pinned.** `template_values_are_stable_across_targets`
applies one template to a built page in Helvetica — fields placed against
their labels, one whose label the page does not hold, a region split at two
column guides, one passing through an amount, and a region in place — and
holds the SHA-256 of its values, written field by field, to a committed value
(`TEMPLATE_VALUES`): each name, its region's four coordinates by their bits,
its text and its rows, then each warning. A region placed against a label is
arithmetic on the label's box, and a column on its words' boxes. Before it
hashes, it holds the values to be read, the guide's word reported and the
label missed.

**A page's image listing is pinned by its placements.**
`the_image_listing_is_stable_across_targets` lists the images of a built page
that draws one grey image on every path a placement has — the page's content
under a turned CTM, a tiling pattern's cell through the pattern's `/Matrix`, a
soft mask's group through `/G`'s `/Matrix` at the CTM of its `gs`, and a
stamp's appearance turned and fitted onto a `/Rect` of fractional size — and a
JPEG 2000 image whose `cdef` types a premultiplied opacity channel, T.800
J.10's codestream (`annex-j10.j2c`, read where the `wasm32-wasip1` runner
grants the decoder's fixtures) through a four-column palette, and holds the
SHA-256 of what `Page::images()` returns to a committed value
(`IMAGE_LISTING`): each image's reference, name, geometry and depth, every
placement's six numbers by their bits, every path with the pattern, steps,
group or annotation it names, and the opacity channel's samples with its
type and `/SMaskInData`, every count as eight bytes. A placement is a product
of matrices and 12.5.5's fit, so a last-place difference is another hash.
Before it hashes, it holds the grey image's four paths in the order drawn and
the channel to the palette's fourth column over J.10.5's samples, so a page
that stops listing fails rather than becomes the pin.

**An image's file is pinned by its bytes.**
`image_files_are_stable_across_targets` asks `Page::image_files` for every
image of a built page holding one of each kind a file is — a JPEG, J.10's
codestream in a JP2 whose `cdef` types an opacity channel, a G4 fax this
engine's encoder wrote, T.88 Annex H.1's second page as JBIG2, and grey, RGB,
indexed, ICC-based and soft-masked images written as PNG — each placed
through a transform of its own, most of them turned, skewed or mirrored, and
the grey one twice, and holds the SHA-256 of each placement's resolution by its bits and each
file's kind, bytes and `not_carried` to a committed value (`IMAGE_FILES`),
every count as eight bytes. A resolution is a square root and a quotient,
the fax's TIFF writes its first as a rational, a JBIG2 file frames the
stream's segments, and a PNG is this engine's own deflate over its rows, so
a last-place difference or a width assumption is another hash. Before it
hashes, it holds each file to its kind, the JPEG and the JP2 to their
codec's input, the TIFF, the JBIG2 file and each PNG to their signatures and
every placement to a resolution.

**The JPEG 2000 encoder is pinned by its bytes.**
`jpx_encoding_is_stable_across_targets` writes two generated pictures through
`tinker_pdf_filters::jpx_encode` ([design](../design/jpx-encoder.md)) — an
8-bit RGB one by the 5/3 behind the reversible component transform, in
precincts, as a JP2 file, and a 16-bit one of four components by the 9/7
behind the irreversible transform, its fourth component subsampled and each
sub-band in a step of its own — each over four tiles of an image off the
reference grid's origin, in three quality layers and a position progression,
and holds the SHA-256 of each file to a committed value (`JPX_ENCODINGS`).
Everything between a sample and a byte is integer arithmetic, down to which
coding passes a layer's budget takes. Before it hashes, it holds each file to
decode, through the engine's decoder, to its picture: exactly by the 5/3, and
by the 9/7 to near every sample and not to all of them. One table serves both
builds, and nothing is read at run time.

**The Brotli encoder is pinned by its bytes.**
`brotli_encoding_is_stable_across_targets` writes one input through
`tinker_pdf_filters::brotli_compress` ([filters](filters.md)) at each level — a
content stream's operators, sentences of the words the format's dictionary
holds, one byte repeated past the first meta-block's end, noise, records that
differ in a count, and the operators' start again from across all of it — and
holds the SHA-256 of each stream to a committed value (`BROTLI_ENCODINGS`). The
encoder weighs what a command, a literal or a split costs by integer arithmetic
over a table of logarithms that integer arithmetic made. Before it hashes, the
test holds each stream to decode to its input and a slower level to write less.
One table serves both builds, and nothing is read at run time.

**The JPEG encoder is pinned by its bytes.**
`jpeg_encoding_is_stable_across_targets` writes generated pictures through
`tinker_pdf_filters::jpeg_encode` ([filters](filters.md)) — in colour at the
encoder's defaults, in colour at 4:2:0 by the progressive process with a
restart interval, and in grey by the same process, both progressive ones on
Huffman tables of each scan's own and under a preset of their own — and holds
the SHA-256 of each datastream to a committed value (`JPEG_ENCODINGS`). The
colour transform, the forward DCT, the quantiser and the choice of codes are
integer arithmetic. Before it hashes, the test holds a progressive frame to
decode to its baseline twin's samples, in fewer bytes where it has no restart
interval, and the twin to its picture. One table serves both builds, and
nothing is read at run time.

**The JBIG2 encoder is pinned by its bytes.**
`jbig2_encoding_is_stable_across_targets` writes a generated page of print
through `tinker_pdf_filters::jbig2_page` ([filters](filters.md)) as one generic
region and as symbols — sixteen letters along lines, a rule through some of
them, hatching whose lines cost a decoder too much to be symbols, and dust —
and holds the SHA-256 of the globals and the page's own segments to a committed
value (`JBIG2_ENCODINGS`). The weights that make a shape a symbol are integers,
and so is the coder's state. Before it hashes, the test holds each coding to
decode to the page under the least work a reader allows, and the symbols to
take fewer bytes than the one region. One table serves both builds, and nothing
is read at run time.

**The WebP encoder is pinned by its bytes.** Nothing above the filters crate
calls it, so its fingerprint is that crate's own:
`crates/tinker-pdf-filters/tests/fingerprints.rs`'s
`webp_encoding_is_stable_across_targets` writes three generated pictures through
`tinker_pdf_filters::webp_encode_lossless` ([filters](filters.md)) at each
effort — shapes that come back beside slopes, with an alpha over some of them;
one steeper slope under noise; and nine colours in runs — and holds the XXH64 of
each file to a committed value (`WEBP_ENCODINGS`). What a predictor, a copy or a
group of codes is worth is weighed by integer arithmetic over the table of
logarithms that the Brotli encoder's prices come from. Before it hashes, the test
holds each file to decode to its picture. Nothing is read at run time.

**So is the JPEG XR encoder**, by `jxr_encoding_is_stable_across_targets` in the
same file: `tinker_pdf_filters::jxr_encode` writes the first two of those
pictures, one at eight bits and one at sixteen, without loss, without loss again
in lapped tiles and frequency order, and by quantizers of each band's and each
channel's own, and the XXH64 of each file is held to a committed value
(`JXR_ENCODINGS`). The transform is shifts and sums of integers, which the design
doc's lossless identity already has every target agree on. Before it hashes, the
test holds the lossless files to decode to their pictures.

**A save's resampling is pinned by its samples.**
`image_resampling_is_stable_across_targets` saves a page that draws a generated
RGB picture turned, so that its resolution is a square root, at a resolution no
whole factor gives, once by each `Resampling` ([writing](writing.md)), and
holds the SHA-256 of the samples the saved image has to a committed value
(`IMAGE_RESAMPLINGS`). An image's new size is IEEE 754 arithmetic on the page's
transform and a bicubic's weights a polynomial of a quotient, which the
standard pins to the bit, and every sum is an integer. Before it hashes, the
test holds each image to the size its resolution allows and to the picture's
own mean. One table serves both builds, and nothing is read at run time.

**A full-text index is pinned by its answers.**
`text_index_answers_are_stable_across_targets` indexes the five PDFs of
`testdata/`, included by their bytes and the two encrypted ones opened with
their user passwords, and the document search's built three pages, and asks
the index a table of terms, phrases — one across a page break, one through a
word a hyphen join mends across one — each boolean operator, proximity and
error-tolerant terms, composed (`docs/design/text-index.md`). It hashes the
dictionary, each document's word count and every hit — its document and
page, and each word's position, page, text and quads, every corner by its
bits — to a committed value (`TEXT_INDEX_ANSWERS`). The index hashes nothing
and merges sorted lists, and its boxes are text extraction's. Before it
hashes, it holds each row to find something or nothing as its table says, a
word to be boxed on two pages and every document to answer a row, so an
index that stops finding fails rather than becoming the pin.

**The places on a map are pinned.** `places_on_maps_are_stable_across_targets`
lays one map of each projection the engine works out on a box, its corners
stated in degrees on a datum seven parameters from WGS 84
([design](../design/geospatial.md)), asks twenty points of each for the easting
and northing, the latitude and longitude and the place on WGS 84, and each of
those for its point, and holds the SHA-256 of every number by its bits to a
committed value (`MAP_PLACES`). A projection is sines, logarithms and square
roots, all the maths crate's own. Before it hashes, it holds each answer to go
back to its point, so a map that stops answering fails rather than becoming the
pin.

**A page's mathematics is pinned in both readings.**
`page_mathematics_is_stable_across_targets` lays a page of formulas out from
their MathML, words and formulas in the committed mathematics face its style
carries, so every build lays out one page — a fraction over a radical, a sum
between its limits, an integral, a matrix between parentheses drawn of parts,
cases after a brace, a binomial beside a continued fraction, a brace over a row,
a root with an index, a tensor's indices, and a formula in a sentence — and
reads it off what it draws and again from the structure that states it
(`docs/design/math-extraction.md`). It hashes each formula's box by its bits,
its characters' places, its MathML and its LaTeX to a committed value
(`PAGE_MATHEMATICS`). The reading compares boxes the page's transforms carry
with multiples of the size they are set at, sums and products alone (ruling 4).
Before it hashes, it holds both readings of every formula to the MathML it was
laid out from, so a page that stops being read fails rather than becoming the
pin.

**The engine's own sRGB profile** is pinned as bytes too:
`the_first_party_srgb_profile_is_one_byte_string_on_every_target` holds the
SHA-256 of `tinker_pdf::SRGB_PROFILE` to a committed value. The profile is
computed by `crates/tinker-pdf-color/build.rs` when the engine is built
([rendering](rendering.md)), and a build script runs on the build host
whatever the target, so the pin holds the host's arithmetic to one answer as
the render fingerprints hold the target's: four IEEE operations and
`tinker_pdf_math::pow`, the same bytes wherever they are computed. A hash that
differs between build hosts is a determinism bug in `build.rs`, never a table
edit, and a one-byte change to the profile's description fails it.

**The ICC transforms are pinned by what they answer.**
`icc_transforms_are_stable_across_targets` builds profiles of every kind
`tinker-pdf-color`'s ICC reader converts through
([rendering](rendering.md)), byte by byte in
`crates/tinker-pdf/tests/icc_support/transforms.rs` from sums and products
alone: the models inverted out of the connection space — a matrix/TRC
profile's parametric, gamma and sampled curves, and grey under XYZ and Lab —
`mft1`, `mft2` and `mBA ` tables out of it, device links through a `D2B0` and
an `A2B0`, a gamut tag, named colours over Lab and XYZ, multi-process
elements both ways beside a model and in a version 5 profile, a version 5
calculator and a spectral connection space. Each set is hashed over
everything it answers under every intent at a fixed grid of inputs — each
transform into sRGB at sixteen bits over device values stepped in fortieths,
tenths or sixths, each transform out of the connection space's device values
over Lab and XYZ stepped in eighths, each gamut verdict, each named colour's
name, coordinates and sRGB, and each link's device values — to its own
committed value (`ICC_TRANSFORMS`); the hashing is the test's, since the
colour crate has no edge to a hash. The second half raises the first entry of
one `B2A0` grid by one level, and holds the device value at that node to have
moved by one and the set's hash to be another.
`a_v5_profiled_page_renders_the_same_on_every_target` draws three pictures
through version 5 profiles — multi-process elements, a calculator, spectra
reduced against the profile's own observer — each first held to differ from
the same samples drawn as `/DeviceRGB`, which is how a picture whose profile
the parser refused would draw, and holds the page's render to `V5_PAGE`. A
hash two targets disagree on is a determinism bug, never a table edit.

**The font measurement API** is pinned by its answers:
`font_measurements_are_stable_across_targets` hashes every answer
`FontMetrics` gives over `LiberationSerif-Italic.ttf`, included by bytes —
each glyph's advance, box and name both ways, in font units and at
fractional sizes, the font's box, units and flags, every code point and its
glyph, and the lengths of four texts at five fractional sizes, one of them
past the face's characters — each number as its IEEE bits, so a last-place
difference between targets is another hash ([fonts](fonts.md)). A clone,
and a second reading of the face whose last block of glyphs is read first,
answer the same bytes.

**The extraction options** are pinned by what the writer writes under them:
`extraction_options_are_stable_across_targets` reads a page built in the test
with every option on — unmapped codes as their glyphs, outline boxes,
ligatures split, white space normalised, `/ActualText` ignored, spaces
inserted, the text clipped to the crop box, blocks cut at an indent, spans
unmerged and images written — and hashes its JSON in logical and in content
order ([content and text](content-and-text.md)). The page embeds the same
committed face, whose outlines are its characters' boxes, and holds something
each option reads otherwise: with any one of them off the JSON is another,
which the test holds before it hashes.

**The text model** is pinned the same way:
`the_text_model_is_stable_across_targets` writes as JSON the model of a page
showing every character flag and every kind of vector block, spaces inserted,
as it stands and turned thirty degrees at three quarters of its size, where
every rule and fill is measured in a line's own frame, and hashes the two
together ([content and text](content-and-text.md)). The page is
`tests/text_support/`'s, which `text_serialize.rs` reads back in each format;
before it hashes, the test holds each flag to be on it, and on it turned as
often.

**Layout text** is pinned as bytes: `layout_text_is_stable_across_targets`
lays out a document built in the test — columns, a table and a watermark in
standard-14 Helvetica, then characters many encodings lack, a right-to-left
line, wide characters and a line running up the page — as a grid at the
pages' own pitch and leading, as one at a fractional pitch and leading with
the watermark dropped, and in the order the stream drew, each in UTF-8, both
UTF-16 byte orders and each of the Encoding Standard's single-byte and
multi-byte encodings, transliterated and not, and hashes the bytes with their
counts of what each encoding lacked
([content and text](content-and-text.md)).

Three fixtures carry guarantees of different kinds: one is synthesised
rather than parsed, so it pins the writer and parser to each other; one is
a package a third-party serialiser wrote, so it can disagree with this
engine about the *format* rather than only about arithmetic; and one is a
reflowable book, whose pagination is a function of the open options.

### Targets: measured versus claimed

| Target | Measured by |
| --- | --- |
| `x86_64-unknown-linux-gnu` | CI's tests, `ubuntu-latest` |
| `x86_64-pc-windows-msvc` | CI's tests, `windows-latest` |
| `aarch64-apple-darwin` | nothing: claimed, not measured |
| `wasm32-wasip1` | the local run, under wasmtime |

CI's tests measure the two native targets on every pull request. The
`wasm32-wasip1` run is local proof, made by whoever changes what a fingerprint
covers: each fingerprint test built with `--target wasm32-wasip1` and run by
name with wasmtime as the runner, granted the files the test reads under the
paths the build spells them ([CONTRIBUTING.md](../../CONTRIBUTING.md)), and
`determinism.rs` once more with `--features hyphenation`, as the gates'
`determinism` gate runs it natively. CI's tests build no `hyphenation`, so
the `hyphenation` page is held on every target by those local runs. `aarch64-apple-darwin` is run nowhere, so on it the
contract is claimed. Between them the three measured targets vary everything
below the arithmetic — a different `std`, allocator and linker — and
`wasm32-wasip1` varies width as well: 64-bit against 32-bit, where a `usize`
assumption would show.

A green tick is not evidence that a test ran, and an `#[ignore]` added one
afternoon would look identical, so a fingerprint test is held to running by
the roster below rather than by a reading of any log: `cargo xtask
determinism` fails on an entry that is not an un-ignored `#[test]` in its
file. That is
[verification.md](../verification.md)'s "a check that can be absent is red,
not green".

**The determinism roster** (`xtask/src/determinism.rs`) names them:
`determinism.rs`'s render fingerprints, at eight bits and at sixteen, and the
same pages drawn in bands, the
patched page's, its page of CFF and Type 1 glyphs fitted by the hints they
declare, its page of a face that carries no hints fitted by the autohinter,
its SVG output's hashes, its three synthesised documents' byte
hashes and its rewrite with embedded faces, the bytes the default save
writes for a page over a Type 1 font it cuts down and the bytes a save asked
to convert Type 1 programs writes for the same page, its program a cut CFF,
the first-party sRGB
profile's bytes, the ICC transforms' answers and the version 5 page, a page's
JSON under every extraction option, a page's text model, a document's layout
text in every encoding it writes, a
document search's hits,
a full-text index's dictionary and answers,
a search pattern's hits under every switch, a
selection's hits, quads and copied text, the five word-box formats' bytes,
the links written from a page's detected links, a cleaned page's file, a file of
text drawn as outlines, a filled text box's document, a table of contents'
document and its pages' pixels,
a paginated document and one page's pixels, two numbered documents and a
page's pixels of each, a watermarked page's document and its pixels for paper
and for a screen, a page with a printer's marks as annotations and in its
content and its pixels, a stream of PWG Raster, a document with pages laid on its
pages and their pixels,
a sheet with pages and marks on it and its pixels,
the frames of every transition between two pages,
a page whose 3D annotations show their artwork,
every annotation's text, the
inferred reading order with its regions, a document's tables in their four
formats, a document's Markdown and its chunks, a page's vector data with its
drawings and a template's values, a page's image listing and its images' files,
a page whose text box and whose line's caption are drawn from their rich text and
one whose fields are, the words that a dictionary is asked for of a form,
a page's formulas read off its glyphs and from its structure, the output of the
JPEG 2000, JPEG and Brotli encoders, its
display list's replay of every fingerprinted page, the same pages drawn
progressively and paused every k events, and the same pages drawn
through a warm and a starved document cache, and under a warm and a starved
budget stated at open,
and the `icc` and `tiling` pages twice through one document, the second
render of each compiling no transform and rasterising no cell;
`pdfa_writer.rs`'s archival hash; `epub_shaped.rs`'s shaped page;
`hinting_fingerprints.rs`'s hinted outlines of the twelve Liberation faces;
`render_options.rs`'s pinned ink, transparent and premultiplied, hard-edged,
forced-colour and placed-annotation output and levels, rules and widths, its
halftones, its render controls and its layout-only render; `lcd_text.rs`'s text in a panel's stripes;
`bitmap_toolbox.rs`'s
toolbox outputs; `separations.rs`'s plates of the separations fixture;
`soft_proof.rs`'s proofed pages; `device_state.rs`'s device-dependent
pages; `print_marks.rs`'s pages of thin lines drawn for print; the
shaper's nine fingerprints — its shaping, its bidi
levels, its columns of mixed orientation, shaped through faces
`crates/tinker-pdf-shape/tests/column_face` builds byte by byte, its columns
of the variable faces built there, as they stand and at instances across
their design space (`varied_columns_are_stable_across_targets`), its AAT
shaping, the `MORX` sections and a face `fingerprints.rs` builds with a
`kerx` of every format, a `trak`, a `feat` and an `ankr`, shaped at a size
(`aat_shaping_is_stable_across_targets`), its Graphite shaping, the
vendored Graphite faces and the synthetic ones
`crates/tinker-pdf-shape/tests/graphite_face` builds, shaped through their
passes (`graphite_shaping_is_stable_across_targets`), and its shaping at
instances, a variable face `fingerprints.rs` builds through
`crates/tinker-pdf-shape/tests/variation_face` with feature variations in
`GSUB` and `GPOS`, `GDEF` deltas and an `HVAR`, shaped as it stands and at
instances across its design space
(`varied_shaping_is_stable_across_targets`), its justification, runs
justified by a `JSTF` and elongated by kashida through faces
`crates/tinker-pdf-shape/tests/justify_face` builds, each to every width
of its case (`justified_shaping_is_stable_across_targets`), and its
Graphite justification, runs justified by the levels of the face
`crates/tinker-pdf-shape/tests/graphite_compiled` holds and of one
`graphite_face` builds, and by the white space of one that states none
(`graphite_justification_is_stable_across_targets`); and the
guard suite's
roster of guards and the work counts it pins (`guards.rs`), which CI's tests
run in each build they test and the local `wasm32-wasip1` run under wasmtime,
beside `guard_allocations.rs`; the work of editing every page of a document
(`page_objects.rs`); the colours an image's converter asks of its
space's conversion and what it allocates for them (`image_conversion.rs`);
the transforms a document builds over the profiles it embeds
(`icc_cache.rs`) and the cells its fills rasterise (`pattern_cache.rs`);
and the requests page one costs over a streamed open, linearized and not
(`streaming_open.rs`). `cargo xtask
determinism`, part of `cargo xtask check` — which the gates run, and
`release.yml`'s preflight before anything is built — holds each to be a
`#[test]` in its file with no `#[ignore]`. A row that lands a fingerprint adds
its roster entry in the same commit.
