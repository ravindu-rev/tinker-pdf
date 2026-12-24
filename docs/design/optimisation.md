# Optimisation presets

*For [ROADMAP](../ROADMAP.md) row ED-24.* A save makes a document smaller by
passes a caller turns on one at a time: images coded again and brought down,
font programs cut, equal streams merged, objects packed
([writing](../features/writing.md)). This document fixes four bundles of
those, one for each use a document is made ready for, what each may change of
what a page draws, and three passes besides: two subsets of one face made one
program, a program of a standard font dropped, and content written shorter. One
rule holds all of it: **a preset loses nothing
but resolution, and says how much** (ruling 23). The sources are ISO 32000-2,
its clauses cited by number, and the published metrics of the standard 14
fonts.

## Scope

- **The four presets** (ED-24.2): what each sets, how far what it draws may
  be from what the document drew, and how an image and what masks it are
  brought down together.
- **Unification** (ED-24.3): which programs are taken to be subsets of one
  face, how one program is made of them, and what keeps two apart.
- **The standard 14** (ED-24.4): when the program of a font with one of their
  names may go.
- **Content** (ED-24.5): what a minification may change, and what it may round.
- **What is measured** (ED-24.6).

## Non-goals

- **A lossy coding.** No preset quantises an image; `ContinuousCodec::Jpeg`
  takes the caller's tables and stays the caller's to name.
- **Coding again what a pass leaves alone.** A stream that no pass changes is
  written as it is stored, whatever its filter. A caller that wants it deflated
  once more sets `WriteOptions::undo_filters` beside `compress`, and says how
  hard with `WriteOptions::effort`.
- **Taking out what a page does not need to be drawn**: metadata, structure,
  forms, layers, attachments and unused resource names. `sanitise` removes
  what discloses, and a preset removes nothing a reader can ask for.
- **A layout for the network.** Linearization is a layout and no saving; a
  caller sets `WriteOptions::linearize` beside a preset.
- **Joining the program of an embedded face with a face of the host's.** One
  program is made of programs the document embeds, and of nothing else.

## Design

### A preset is a `SaveOptions`

`write::Preset` is `Screen`, `Ebook`, `Print` or `Prepress`, and
`Preset::options()` the `SaveOptions` it stands for. A caller changes a field
of those as of any others, so that a preset has no path of its own through a
save and nothing it does is out of reach without it.

Every preset is a rewrite that compresses, drops what nothing reaches
(`garbage_collect`), merges identical streams (`deduplicate_streams`) and
writes content shorter where that changes nothing ("Content", below). What
they differ in:

| | `Screen` | `Ebook` | `Print` | `Prepress` |
| --- | --- | --- | --- | --- |
| Continuous images | deflated, `Resampling::Average` | the same | the same | as stored |
| … left at no more than | 96 per inch | 150 per inch | 300 per inch | as they are |
| … once they have more than | 144 per inch | 225 per inch | 450 per inch | — |
| Bilevel images | `Jbig2Symbols` | `Jbig2Symbols` | `CcittG4` | as stored |
| Font programs | cut to what is drawn, subsets of one face made one | the same | the same | as they are |
| Type 1 programs | written as CFF | the same | the same | as they are |
| Object streams | yes | yes | no | no |
| Tolerance | 1/32 inch | 1/50 inch | 1/100 inch | none |

- **The resolutions** are those at which a pixel of the medium still has a
  sample of its own: a display's at the size it is meant to be read at, a
  page held in the hand, and a halftone screen of 150 lines an inch at two
  samples a line. An image that has less than half as much again keeps every
  sample: bringing it down would blur it, and save little more than half of it
  at the most.
- **A continuous image is deflated**, whatever coded it, and kept as it is
  where that is not smaller; so a photograph stored as a JPEG mostly stays
  what it was. That is what no loss costs, and what a caller who names a
  quantiser buys back.
- **An image drawn at several sizes** is measured where it is largest
  (`MeasuredAt::Largest`), on each axis: measured where it is finest, one drawn
  as a thumbnail and as a page would be left with what the thumbnail needs.
- **`Average`** is the one filter of the three whose result lies between its
  samples and has the size that is asked for, and the tolerance below is a
  consequence of it.
- **Print and prepress write what older consumers read**: no object streams,
  which came with PDF 1.5 (7.5.7), and a fax coding rather than JBIG2. A CFF
  is no such thing: `/Type1C` is as old as PDF 1.2 (9.9.1).
  `Prepress` also leaves each image and each program in the bytes it is in,
  since both may be what a press was proofed with; it is what a document
  loses by being written once more, and no more.
- **No preset encrypts, and none embeds.** A caller adds
  `WriteOptions::encryption` or `SaveOptions::embed` to one.

### How far a page may be from what it was

Resolution goes and nothing else does, so the tolerance is stated as a
distance, and not in levels: the edge a sample straddles moves by part of a
sample, and the pixel it moves over changes by the whole contrast of that
edge, however fine the resolution kept.

1. **Outside the images a save codes again, a page draws the same bytes.** Fonts
   that are cut, unified or converted draw the outlines they drew, and merged
   streams and shorter content are the same calls to the device.
2. **Inside an image that keeps its samples** they are the same, in the same
   space. A render that has a codec decode at a reduced size reads all the
   samples of the new one instead ([writing](../features/writing.md)), which
   is nearer to them.
3. **Inside an image that was brought down**, each component of the image's own
   colour space has at every place a value between the least and the greatest
   that the original has within the tolerance of there, of any point of the
   pixel where it is a pixel that is looked at. The tolerance is three samples
   at the resolution kept: 3/96, 3/150 and 3/300 of an inch.

The third holds because every step is a mean: a new sample is one of the
samples in its cell, and what a render puts in a pixel is one of the new
samples about it. An axis `n` samples of the cap long keeps `floor(n)` and at
least one, so a cell is at most two samples of the cap wide where one is left
of an axis, which it then is all of, and less than one and a half where two
are; the furthest sample with a part in a pixel is a cell and a half away,
2.25 samples of the cap at most, and three is that with the pixel's own reach.

In grey and RGB, whose components reach the pixels each by itself, the same
holds of the pixels of a render against a render of the original fine enough
to show its samples. In a space whose conversion mixes its components (CMYK,
ICC, `Lab`, `Separation`), it holds of the components: the colour of a mean of
inks is no mean of their colours.

### An image and its mask

An image's samples say nothing where its mask hides them, and are often black
there or whatever an encoder left. Averaged like the others they would show:
a sample at the edge of what is visible would be darkened by those beside it
that nobody was to see. So **a sample weighs by the opacity its mask gives
it**: the new sample is the mean of opacity times colour over the mean of
opacity, which under that mean opacity comes, over any backdrop, to the mean of
what the old samples come to; and it is their plain mean where all of a cell is
hidden. The opacity of a sample is the
mean of the mask's own samples over the place it covers, after the mask's
`/Decode`: of an `/SMask` (11.6.5.3), of a stencil `/Mask` (8.9.6.3) and of
the opacity a JPEG 2000 image carries (`/SMaskInData 1`). An image whose soft
mask states a `/Matte` was blended with it, and is not brought down at all;
nor is one masked by the values of its own samples (8.9.6.4), of which no mean
would be masked as they were.

The mask is brought down by itself, by its own samples. What is behind the two
then shows through as the mean of their opacities lets it, so the third rule
is one about the colours of the image and about the opacity of its mask. It is
one about a pixel where what is behind is even over the tolerance, and where
the mask either hides or shows or has a sample to each of the image's: an
opacity that varies within one sample of the colour it is laid over is not the
one that colour was weighed by.

### One face, several programs

Documents that were each cut from one face and then merged hold a program for
each of them, and no two of the streams are alike. `SaveOptions::unify_fonts`,
which every preset sets that cuts programs, has the font pass make one of them;
a save that keeps programs as they are (`FontPolicy::Keep`) unifies none.

**Two programs are tried together** where they are in one format and the fonts
that name them state one `/BaseFont` but for the subset tag (9.9.2). A name is
only what makes a try worth its while. What makes two programs one is that
nothing drawn through either changes, which is asked of what is made and not
guessed from where it came from:

- **Glyphs.** The one program holds every glyph that is drawn through any of
  the fonts, what those are made of, `.notdef` and nothing else, so that the
  cut has nothing left to take from it. Where two programs draw one name or one
  CID differently they stay apart. Where they draw one number differently,
  which is what a subsetter that renumbers makes, the glyphs of one of them
  get other numbers.
- **How a font finds them.** A font names its glyphs by number, by name or by
  CID, or by a table of its program's own. Each code a page shows is asked of
  the one program through the very functions a render asks
  (`simple_glyph_by_cmap`, `cff_glyph`, `type1_selection`, `/CIDToGIDMap`),
  and has to select the glyph it did.
- **What a glyph leans on beside its outline**: the units per em, `head`'s
  flags, the line metrics of `hhea` and `OS/2` and the hinting programs of a
  TrueType face, the font matrix, the collection and the private values of a
  CFF are the same in all, or the programs stay apart.

| Format | A glyph is the same by | What is made |
| --- | --- | --- |
| TrueType, `/FontFile2` | its number, or the one it is given: a composite font is told that by a `/CIDToGIDMap` (9.7.4.3), a simple one by the `cmap` | the tables of the first, with `glyf`, `loca`, `hmtx` and `cmap` of all |
| CFF, `/FontFile3` | its name, or its CID | the first's Top DICT with the glyphs of all, their subroutines inlined ([subsetting](subsetting.md), *Flattening*) |
| Type 1, `/FontFile` | its name | a CFF, each program converted as a save converts one ([subsetting](subsetting.md), *Type 1 to Type 2*) |

A program that is one with others is a CFF whatever `SaveOptions::type1` says
of those that stand alone: a Type 1 program numbers its subroutines, and those
of two subsets under one number are not the same.

The fonts, which stay as many as they were, then all name that program under
one tag, and the streams it takes the place of go. It is made only where that is
smaller, as the file stores it, than the programs cut each by itself: two that
have little in common, with a map for the glyphs that move, may be no smaller.
A program that the font pass would not cut, because no walk can say what it
draws (a field's font, a stream that does not decode), is not unified either.
Programs that stay apart, and the reason for it, are in the report.

### A standard font's program

Every reader has the fonts of 9.6.2.2 or faces of their metrics, and a
document that embeds one of them carries what the reader would use in any
case. `SaveOptions::standard_14` drops such a program where the caller asks,
and no preset does: what a page looks like is then the reader's to say. A
program goes when all of these hold:

- each font that names it is simple, and its `/BaseFont` without a subset tag
  is one of the fourteen names;
- every code a page shows names a glyph through the font's encoding, or the
  program's own, and that glyph is one that the standard font has;
- a text that the font states for one of those codes (`/ToUnicode`) is the
  character of that glyph: a font that has it read as another says that the
  name is not what is drawn;
- for each of those codes the width the font states and the advance the
  program gives are the standard advance, to a thousandth of an em;
- the document claims no part of PDF/A, PDF/UA, PDF/X or PDF/E, each of which
  has every font embedded (ISO 19005, 14289, 15930 and 24517), and the save
  embeds no faces (`SaveOptions::embed`), which asks for the opposite.

The font is then what 9.6.2.2 has a writer make: `/Type1` under the standard
name without a tag, with its `/Widths` and a descriptor without a program,
and an `/Encoding` that names each glyph where only the program did. The
tolerance is that every glyph stands where it stood and is as wide as it was;
its shape is that of the face the reader has.

### Content

`SaveOptions::content` has each content stream that a page reaches written
shorter, through the one filter over operators
([page objects](page-objects.md), *The filter*). It is in two parts.

**What changes nothing** is what `ContentPolicy::Minify` asks for, and every
preset: the device is told the same, call by call and number by number, so a page
renders byte for byte as it did and reads as it read. Two things it is told are
others, and neither is of what is drawn: a save with nothing before its restore,
which is not there any more, and which of the operators that show text a glyph is
of, since neighbours among those are one.

- White space that separates nothing, comments, and operands no operator takes
  go; numbers are in their shortest spelling, strings literal.
- `[(ab)] TJ` is `(ab) Tj`; an adjustment of zero goes; and two that show text
  with nothing between them are one, where the font's codes are whole in each.
  `T*` before `Tj` is `'`.
- Moves of the text line with no text between them are one, and a `Tm` is the
  `Td` that comes to the same matrix.
- A path that closes a rectangle is `re`; `c` is `v` or `y` where a control
  point is on an end; and `h` with the painter after it is the painter that
  closes.
- What sets a parameter to what the same stream set it to is gone, as is what
  sets a colour nothing is painted in, a `cm` of the identity and a `q` with
  nothing before its `Q`.

Two `cm` with nothing between them stay two: one product of three matrices is
not the other to the last bit. So does an inline image, from its `BI` to its
`EI`. What one part of a page's `/Contents` holds is made shorter by itself, an
operator that is written across two of them left as it is: another page may draw it
after something else. A stream several pages draw is written where it is if it comes
to one thing for all of them, and stays where the fonts they show its text in have it
come to another.

**Rounding is the caller's to ask for, as a distance on the page**
(`ContentPolicy::MinifyWithin`, in points). Then the coordinates of a path, where a
line of text begins and what adjusts the places of its glyphs are written with as few
decimals as leave every point within that distance of where it was, by the matrix in
force and the page's `/UserUnit`. The tolerance is that distance, so that an edge
crosses at most the part of a pixel that it is wide and one more of the sixteen
heights a pixel is sampled at.

- **A coordinate is written one way.** Each has half of the distance to itself, whatever
  the other of its point does, so that it comes to one number wherever a path has it in
  one space, and what abuts still does. Two points in a row that were apart stay so, and
  a rectangle that has a side keeps one.
- **No error adds to another.** What is stated relative to something, a side of a
  rectangle, a move of the text line or an adjustment, is written relative to where that
  is written. An adjustment that is less than what is left of the distance goes, and the
  strings it stood between are one. A `Tm` that moves the line and does nothing else is a
  `Td`, where that is shorter.
- **A pen is not turned by more.** A side of a path that is stroked is turned by no more
  than leaves the corners of the pen at its ends within the distance too, so that one
  much shorter than the pen is wide keeps more decimals. What reaches further than those
  goes further, the more the sharper it is: the tip of a mitre, and the outline of a
  curve about a cusp.
- **What no distance bounds stays.** A matrix, a colour, a size, a spacing or a width
  scales what follows. How long the sides of a path are says where its dashes are, and
  there errors do add up. A path that something else interrupts, or text outside a text
  object (8.2), may be drawn in another space than it is stated in; a path that is
  stroked and written across two parts of a page's content is known whole in neither; and
  an adjustment in a font that cannot be read goes one of two ways.
- **A stream is held to the largest it is drawn at**, which a run of the content of every
  page says before anything is written: a form, the group of a soft mask or the procedure
  of a glyph, at any remove, with the pen, the dashes and the stretch of text it begins
  in. Where that is not known the numbers stay: in the cell of a tiling pattern, in an
  appearance and in what either may draw; in a stream that sets a state by a name that
  what draws it brings; and in all but the pages' own content, where a bound of the
  interpreter ends the run early or a cell brings no resources and may so draw anything.

A stream is written anew only where that is smaller as the file stores it, so
that no preset makes one longer for a producer's better compressor, and rounded only
where that is smaller still.

### The order of the passes

Content first, for the passes after it read content; then the images, the
missing fonts, the standard programs, unification and the cut, each of which
is handed what the ones before it made; and the writer last, which merges what
came out alike. An update that appends keeps every original in its prefix
(7.5.6), so each outcome says so there as `SubsetOutcome` does, and a preset is
a rewrite.

### What is measured

What each preset saves on each committed document is a table beside the test
that writes it, `crates/tinker-pdf/tests/optimise_savings.tsv`, and a test
holds the table to what a save makes (ruling 16).

## Milestones

1. **ED-24.2, the presets.** `write::Preset` and the weighing by a mask. Exit:
   `crates/tinker-pdf/tests/optimise.rs`'s
   `each_preset_validates_and_renders_within_its_tolerance`: every committed
   document and a page of images finer than each cap, masked ones among them,
   under each preset, strictly valid and drawn within the three rules above.
2. **ED-24.3, unification.** Exit: `optimise.rs`'s
   `unification_leaves_one_program_per_face`: a merge of documents that cut
   one face differently, in each format of the table, holds one program a face
   and draws every page as before; two faces under one name stay apart. In the
   default and the `bundled-fonts` build.
3. **ED-24.4, the standard 14.** Exit: `optimise.rs`'s
   `standard_14_programs_drop`: a document that embeds a face of a standard
   name and its metrics loses the program and draws every glyph where it was;
   one whose metrics differ, one that shows a glyph the standard font lacks and
   one that claims a standard that has each font embedded keep theirs.
4. **ED-24.5, content.** `crates/tinker-pdf-content/src/minify.rs`, in two steps.
   *a, what changes nothing.* Exit: `optimise.rs`'s
   `minified_content_draws_the_same`: each committed document with its content
   minified draws the same bytes, smaller by the bytes the test counts; and over
   arbitrary content the device is told the same.
   *b, rounding by a distance* (`minify/rounding.rs`). Exit:
   `minified_content_renders_within_tolerance`: rounded, each draws every point within
   the distance asked for and every pixel within what that has an edge do, with fewer
   bytes in all and more in no stream.
5. **ED-24.6, `tpdf optimise --preset`.** Exit: the command writes, over the
   `testdata/` fixtures and under every preset, the bytes the facade does;
   `optimise_savings.tsv` holds what each saves; and `determinism.rs` gains the
   hash of a document under one preset.

## Risks

| Risk | Mitigation |
| --- | --- |
| A preset makes a document larger | Each pass keeps what is no smaller, a stream at a time; the savings table shows a document that grows |
| Two faces of one name are taken for one, and text is drawn in the wrong one | A name only picks what to try: every glyph drawn is compared and every code shown is asked of the program made |
| Averaging lets hidden samples of an image into what shows | A sample weighs by its opacity, and one that a colour key or a `/Matte` leans on is not averaged |
| A program that is dropped was the only thing that said which glyph a code is | The encoding is written out, and a code no name is found for keeps the program |
| Shorter content is read otherwise by another reader | Only spellings and operators ISO 32000 defines alike are exchanged, none that leans on an initial value or on what draws the stream |
| Rounded content drifts along a line of text | The error is carried to the next number that is stated relative to it, and the distance is held for every point |
| Rounded shapes no longer meet, or a wide line turns with a short side | A coordinate comes to one number wherever a path has it, and the corners of the pen are held as the points are |
