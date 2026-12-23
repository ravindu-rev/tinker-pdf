# Text from fonts with no usable Unicode

A font that embeds its program and states no `/ToUnicode`, with an encoding
that names nothing a reader can map, draws its text and gives none back:
`Page::text()` reports each such code once as `TextWarning::UnmappedCode` and
drops the glyph, and FT-17's fallback keeps it as a private-use stand-in
([extraction-options](extraction-options.md), option 5). The glyph's outline is
still on the page. This design reads the character back from it (ROADMAP row
FT-35): the outline put in a normal form, compared with the outlines of faces
whose `cmap` or `/ToUnicode` says what each glyph is, a match taken only where
it is unambiguous, carried into extraction with a warning naming it, and
written back into the document as a corrected `/ToUnicode` so the saved file
reads without matching.

## Scope

- **The normal form** of an outline (FT-35.2): scale, origin, curves, contour
  order and direction, composite glyphs flattened.
- **The distance** and the tolerance that calls two outlines one glyph, and the
  refusal of an ambiguous match (FT-35.2).
- **The known faces** and the index over them (FT-35.3).
- **How a match reaches extraction** (FT-35.4) and **a saved `/ToUnicode`**
  (FT-35.5).
- **The false-match risk** and the fixture that holds it.

## Non-goals

- **A glyph no known face draws.** A font of a design no known face carries
  is not read; its codes stay `UnmappedCode`. Recognising an arbitrary design
  is OCR's, the last tier's, and a guess from a near design would be a wrong
  character presented as the page's.
- **Type 3 glyphs**, which have no outline but a procedure, and bitmap glyphs
  (`CBDT`, `sbix`) with no outline at all.
- **Changing the default extraction.** Matching reads font programs the
  default never reads and makes an inference; it is asked for.
- **Ligatures and contextual forms** beyond what a known face's `cmap` maps: a
  glyph only a `GSUB` substitution reaches has no character in a `cmap`, and
  reading one back is shaping in reverse, which is not done here.

## Design

### The normal form (FT-35.2)

`tinker-pdf-font`'s `outline_match` module, PDF-free (ruling 8), takes a
glyph's `Outline` as the font crate reads it — `glyf` with its composite
glyphs already resolved into their components' contours, CFF with its
subroutines run, Type 1 with `seac` composed — and the face's units per em
(the `head` table's, or the reciprocal of a CFF or Type 1 `FontMatrix`'s first
entry), and makes a `GlyphForm`:

- **Scale**: every coordinate divided by the units per em, so the form is in
  ems and a design at 1 000 units and at 2 048 is one form. No other scaling:
  a glyph's size within the em is part of what it is — `o` against `O`, a small
  capital against a capital.
- **Origin**: translated along `x` so the outline's left edge is 0 and left
  where it is along `y`, so a side bearing a subset or a conversion moved
  changes nothing and the glyph's place on the baseline still tells a comma
  from an apostrophe and a hyphen from an underscore.
- **Curves**: each quadratic and cubic segment flattened into as many equal
  steps of its parameter as keep its straight pieces within a sixteenth of the
  tolerance below of the curve, which its second differences bound, so a
  TrueType design and its CFF form, whose curves are cut in other places,
  flatten to polylines a hair apart.
- **Contours, their order and their direction** do not enter: a form is
  compared by where its edges lie and by what the nonzero winding rule, which
  every outline format here fills by, fills between them.

Beside the outline a form keeps a **sketch** of it, which says cheaply that two
forms are not one glyph:

- **The box**: `(w, y0, y1)`, the flattened outline's width and its lowest
  and highest `y`, in ems.
- **The cells**: a 16 × 16 grid over the box, and for each cell whether the
  form surely fills it or surely leaves it empty: whether its centre and eight
  points two and a half tolerances about it are all inside by the nonzero
  rule, or all outside. The same cell of two forms within the tolerance of
  each other is never surely filled in one and surely empty in the other,
  however an edge falls across a row of centres. The cells are found from the
  crossings of three lines a row with the polylines near them, with no
  rasterizer and no transcendental (ruling 4).

An outline that draws nothing has no form, and says what it is without one
(*How a match reaches extraction*). Nor has one that flattens to more straight
edges than any glyph of a text face, or that a comparison would measure at more
points than any needs: the two bounds on what comparing two forms costs, past
which a glyph is no known one.

### The distance, and when two forms are one glyph

**The distance** between two forms is the farthest any edge of what one draws
lies from the other's outline, taken both ways: each edge is measured at its
corners and at points along it no more than a hundredth of an em apart, and
each point's distance is to the nearest edge of the other. An edge inside what
its form fills, as where two contours overlap, is no edge of what it draws and
is not measured, so a drawing and the same drawing with its overlaps merged are
one. Two forms are **one glyph** where the distance is at most **a
three-hundredth of an em** and no cell is surely filled in one and surely empty
in the other, which is what tells two glyphs of one outline apart that fill
another side of it, such as a circle's two halves.

*Why this measure.* Two glyphs of a face can be one shape but for a small part
of it: `À` and `Á` in an accent, two Greek letters in a breathing, two Hebrew
ones in a point. Their boxes agree and most of any grid over them does, so a
count of what differs calls them one, or calls one design two. The farthest
edge says how far the part that differs moved, however small a part it is.

*Why this number.* It is what converting one design can move its edges, and
nothing more. Rounding to a thousand units an em, the coarsest a text face is
commonly written in, moves a point by half a unit up or down and by one unit
along the line, half its own and half the left edge's; two conversions, each
rounding, move it by twice as much, under 0.0023 em. A curve approximated by
quadratics to a thousandth of an em, and then rounded, moves by as much, a font
matrix written to six decimals by up to 0.0006 em more, and the two forms'
flattening by a sixteenth of the tolerance each. Two glyphs that are not one
picture are farther apart than that: two marks by the width of a stroke, a
small letter's stem and a capital's by what the design sets between their
heights or their weights.

**One drawing** is what a face draws twice nearer than that: the same points
under two characters, as `A` and the Greek and the Cyrillic letter are, or the
same picture placed a few of its units apart, as `Ä` and the Cyrillic `Ӓ` may
be. No outline tells the two apart once it has been converted, so they are one
to the matcher, and the rule below says which character they stand for.

**An ambiguous match is no match.** A glyph is matched to the nearest known
form within the tolerance only where no known form standing for another
character is also within it; otherwise it is left unmapped and the ambiguity is
reported (`TextWarning::OutlineAmbiguous { code }`). A wrong character is worse
than none (ruling 10), so where two drawings could each be it, neither is
taken.

### The known faces (FT-35.3)

A **known glyph** is a form and the text its font says it stands for. The
known faces are read in this order, and the first that draws a glyph within
the tolerance decides, whether it says what the glyph is or that it could be
two things:

1. **The document's own fonts that say what their codes are**: every font
   `Document::fonts` lists that is an object of the document's, embeds a
   program and is no Type 3 font, each glyph a code of its reaches with the
   text the document states for the code (`Font::stated_text`, below). A
   document that embeds one face twice — a subset with a `/ToUnicode` and one
   without — reads the second from the first, in every build.
2. **The caller's faces**: the font programs handed to the document as
   `FontMetrics`, in the order given, each glyph a character of the face's
   draws — by its `cmap`, or by a name-keyed CFF's or a Type 1 program's glyph
   names (`docs/design/font-metrics.md`, *Characters*). A face read through a
   symbol subtable gives codes of its own, not characters, and is known for
   none.
3. **The bundled faces**: with `bundled-fonts` the twelve Liberation faces,
   sans serif, serif and monospaced, of each the regular, the bold, the italic
   and the bold italic; and, with `cjk-fonts`, for a composite font whose
   character collection names a CJK region, that region's face
   (`docs/design/fallback-faces.md`).

**What a known glyph stands for.** One drawing can have several texts: a
`cmap` maps several characters to a glyph, a face draws a picture twice, or
two of the document's fonts say two things of one glyph. No outline tells them
apart, so the drawing is read as the likeliest in text:

- a character of Annex D.2's Standard Latin set before any other, so a hyphen
  is `-` and not U+2010, and an en dash is not the figure dash;
- then one of the Greek and the Cyrillic alphabets (U+0386 to U+03CE, U+0400
  to U+045F), so `Σ` is not the Latin letter esh;
- and last one that is notation or a part of characters: the click letters,
  the combining marks, the hyphenation point, the two angle brackets
  normalisation replaces, and the CJK radicals and strokes, so 長 is not its
  radical;
- and of several alike in that, the lowest.

A character that draws nothing — white space, a control, a default-ignorable
one — and one that says nothing — private-use, unassigned, U+FFFD — is never
what a drawing is read as, nor is a text of more than 256 bytes. A letter two alphabets draw alike therefore reads as
the first's: a Cyrillic `А` drawn as a face's Latin `A` is, reads as the Latin
letter, unless the document's own fonts, which come first, know it as the
Cyrillic one alone.

**The index** of a face is built the first time a glyph is looked up in it: the
sketch of each drawing, by its box rounded to hundredths of an em in a
`BTreeMap`, with its text and where its outline is read again. Glyphs drawn
from the same points, wherever along the line, are one drawing, found by a
digest of the points, so a document of many subsets of one face costs its
look-ups no more than one of them would. A look-up reads the places the
tolerance reaches about its own box, reads again the outlines whose sketches
could be of its glyph, and compares them; each within the tolerance stands for
the likeliest text of the drawings that are one glyph with it, and `nearest`
decides among them. The build and every look-up are the same on every target.
A caller's face keeps its index with its program, so its every clone, and every
document it is handed to, share it; a bundled face's is kept for the process.
The index of the document's own fonts is one for them all, built by the first
look-up in the document and kept with it; it holds its drawings' outlines too,
packed, up to a bound on their segments, so that no look-up in it reads a font
again.

**What it costs** is counted by the readings themselves, in steps
(`docs/design/resource-exhaustion.md`, "The counters"): an operator a
charstring's machine reads or a point of a `glyf` outline, a segment and an
edge of a form, an edge a point is measured against, a sketch looked at. One
bound, `MAX_MATCH_STEPS`, 2²⁷, holds each of three things:

- **building one index**, within which a face of 65 535 ideographs, the most an
  sfnt holds, is read whole. The index of the document's own fonts counts
  besides what finding its glyphs takes: a constant a font, and a step for four
  bytes decoded for it or of a text it states; and for each code it is asked a
  constant, and a step for sixteen of the entries that finding its text and its
  glyph may read through, which are a CMap's ranges where they are not in
  order, a program's glyph names and an sfnt's `cmap`;
- **one look-up**;
- **the look-ups of one reading of a page**: once they have taken it between
  them, no more are begun. A look-up's steps are charged to each reading that
  is told its answer, whichever of them made it, so a page reads alike whatever
  was read before it and on whatever thread.

An index that reaches its bound, or the bound on the outlines it keeps, knows
the glyphs it had read and says it is not whole; so does the document's where
`Document::fonts` lists as many fonts as it lists at most. A look-up that spends
its steps, one that is not begun, and one that finds nothing where an index it
read is not whole, answer that the search was cut short, rather than what the
drawings read would have it.

### How a match reaches extraction (FT-35.4)

Matching is opt-in: `TextOptions::match_outlines`, `false` by default, under
which no reading of a page's text reads an outline.
`Document::with_known_faces` hands the caller's faces to a document.

**Which codes.** `Font::stated_text` says what text the document states for a
code: its `/ToUnicode`'s, or, for a simple font, the character of its encoding
— through `/Differences`, through a base encoding the dictionary names, or,
where it names none, through the standard one for a font that is not symbolic
and through its own for a Symbol or ZapfDingbats that embeds no program
(9.6.5.1). A code with such a text is never matched. Any other has no text, or
has one by last resort, which no entry of the document says: the character the
standard encoding gives a symbolic font's code, or a composite font's code of
one byte, or Annex D the code of a program named Symbol or ZapfDingbats. All
are matched. A subset's codes are commonly its glyphs' numbers,
so what the last resort makes of them is a string of other letters; and where
it is right, a match says the same.

**Which glyph.** The text device asks for its glyphs' outlines
(`GlyphQueries::outline_matches`), and the interpreter asks
`FontSource::outline_match(font, code)` of every glyph shown but a Type 3
font's, in the scope it is shown in. The facade's `PageResources` answers
(`resources/glyph_text.rs`) for a code with no text stated, in a font that
embeds a program: the glyph the code selects as a render selects it (9.6.5,
9.7.4.2) and its outline as a render draws it, a multiple-master program's at
the instance its font names. Then:

- `.notdef`, which a code with no glyph draws, says nothing of the code, and is
  not matched;
- a glyph that draws nothing is a space where showing it moves the pen, by the
  font's own widths and no known face, and is not matched where it does not;
- any other is looked up among the known faces.

**What is kept.** `OutlineMatching` (`glyph_match.rs`) is a document's: the
caller's faces, the index of its own fonts, and what each glyph of a font
object was found to be, with the steps that took. Every clone of the document
and every page of it share it, so a code is looked up once a document. A
document handed other faces shares the index and none of the answers. A font
written into a resource dictionary, which is no object, keeps its answers with
its scope. A page of a document that is locked is read through one of its own,
since fonts that do not decrypt say nothing that holds once a password is
given.

**What the page says.** A matched glyph is a character like any other, its text
the matched one, and the page says so once for each code and text,
`TextWarning::MatchedByOutline { code, text }`, in place of the `UnmappedCode`
it would have raised. A glyph that could be two things is
`TextWarning::OutlineAmbiguous { code }`, and one whose search was cut short
`TextWarning::OutlineSearchCapped { code }`. Under either, and where no known
face draws the glyph, the code reads as it does without matching: by last
resort where it does, and otherwise it raises `UnmappedCode`, and
`TextOptions::unmapped` decides what it becomes.

### Writing the correction (FT-35.5)

**What is read.** `Document::outline_matches` walks every page as a save's
subsetting does (`subset.rs`): its content and every appearance of its
annotations, with the forms, the patterns' cells and the soft masks' groups
they draw, whatever is drawn invisible or hidden among it. Each code shown
through a font object is then read once, by *Which codes* and *Which glyph*
above. The answer, `OutlineMatches`, holds each font a glyph of which was
matched, with the text of each code that was and the codes that were not
(`MatchedFont`); the names of the fonts that show a code with no text and are
no object of the document's, being written into a resource dictionary
(`direct`); and whether every glyph was looked up among every known one
(`whole`). It is a value a caller looks over before it is written: a text can
be put right, one given to a code no match read, and a font taken out.

**What is written.** `write_matched_to_unicode(&mut DocumentEditor,
&OutlineMatches)` has each font state its codes' text through
`DocumentEditor::add_to_unicode`, which gives the font a `/ToUnicode` CMap
(9.10.3) of its own, written by `tinker-pdf-cos`'s CMap writer (`build.rs`) in
the codespace of the font's encoding. A reader that finds a `/ToUnicode` need
look no further (9.10.2), so the CMap says all that the font said: the text its
`/ToUnicode` gave each code, kept as it was, and what a simple font's encoding
gives each of its codes, with the matched text of the codes that had none.
Nothing else of the font changes, so the saved file draws what the document
drew, gives the matched text with no matching, and is one the strict validator
finds nothing new in.

**What is left as it was.** A correction takes nothing from what a page draws
and nothing from the text a document states, and `CorrectionOutcome` says, font
by font, what was left for that:

- *A code whose text would have another glyph drawn.* The route to a simple
  font's glyph may ask what character its code stands for (9.6.5.4), which this
  engine reads from the code's text. Each font is read as it would be with its
  correction, and a matched code that would then select a glyph of another
  drawing is left out.
- *A composite font of a published character collection*, or under a predefined
  CMap that is not an identity one. The document states the text of its codes
  by the collection (9.10.2), so only the glyphs of codes no character of it
  reaches are matched. A `/ToUnicode` that stated the matched codes would be
  found before the collection, and would take the text of every other code from
  a reader that asks it.
- *A font that is no object*, which no reference names, and of which only the
  name is given; one that does not read; and one that would state more than a
  `/ToUnicode` is written with.

**What it costs** is what sixty-four readings of a page may: the look-ups of a
whole document share that many times `MAX_MATCH_STEPS` between them, and a
correction as many for finding what its fonts state and for reading them as
they would be. Past it, or past 2¹⁹ codes kept, no further font is read, and
the matches say they are not whole; no further font is corrected, and the
outcome says so.

### The false-match risk, and its fixture

A match presents a character as the page's, so a false one is the failure that
matters. The guards are the tolerance, which holds no more than a conversion
moves, the ambiguity refusal, the order of the known faces — a document's own
faces first, whose glyphs are the page's own design — and that no face is
matched that no known face draws: a page's `I` in a design whose capitals stand
nearly as high as another's ascenders is not that design's `l`. The fixture is
two glyphs drawn alike but for half a hundredth of an em — an `l` and an `I` of
one stem, at an ascender's and a capital's height — and a third drawn as one
of them shifted by less than the tolerance: the first two stay distinct, the
third is matched to its twin, and a glyph within the tolerance of both is
refused as ambiguous.

## Milestones

1. **FT-35.2, the form and the distance.** Exit: `outline_match` unit tests:
   one glyph at several units per em and horizontal offsets, and as TrueType
   and CFF from one design, compares within the tolerance; every pair of a
   committed face's glyphs that are not one drawing compares outside it, the
   pairs it draws from other points and within the tolerance named in the test
   one by one; `a_near_miss_is_not_a_match`, the fixture above.
2. **FT-35.3, the index.** Exit: a unit test: each glyph of a committed face,
   handed in as a caller's face in the default build and read from the bundled
   faces with `bundled-fonts`, looked up by its outline, returns the character
   its `cmap` gives, by the rule above where several do; a `cfg(test)` count
   over many lookups shows each index built once.
3. **FT-35.4, extraction.** Exit: `outline_text.rs`
   `a_face_with_its_cmap_stripped_reads_its_text`: fixtures embedding a
   committed face with no `cmap` and no `/ToUnicode` extract the original text
   with `match_outlines` on, in both builds, and nothing with it off; a face
   matching nothing still warns `UnmappedCode`; a second subset of one face
   with a `/ToUnicode` reads the first's text in the default build.
4. **FT-35.5, the correction.** Exit: `outline_text.rs`
   `the_corrected_tounicode_is_saved`: the saved fixture re-opens and extracts
   the original text with no match and no `UnmappedCode`, passes the strict
   validator, and its bytes are fingerprinted on every target in the roster;
   both builds.

## Risks

| Risk | Mitigation |
| --- | --- |
| A false match puts a wrong character in the text | A tolerance no wider than a conversion needs, an ambiguity refusal, the page's own faces read first, no guess at an unknown design, and a typed warning on every match; matching is opt-in |
| Two drawings of one face are alike, `l` and `I` | They differ in height by more than the tolerance; the fixture holds such a pair apart, and a glyph near both is refused |
| Comparing outlines is slow, or a hostile outline makes it so | The sketch rules out nearly every pair before an outline is compared, a point is compared with the edges near its height alone, and an outline past the bounds on edges and points has no form |
| The index of every CJK glyph is slow to build | A face's index is built only when a glyph is matched against it, once a process, and a CJK face only for a composite font of its region |
| A hostile document's fonts make the document's index slow or huge | The fonts `Document::fonts` lists, the steps the index may take and the segments it may keep are each bounded, each font is read and let go before the next, and an index cut short says so |
| A letter two alphabets draw alike is read as the other's | The document's own fonts, which know the letter they draw, are read first, and the match says what it read; where no font of the document says, the text is the likelier letter's |
| A saved `/ToUnicode` changes what renders | Only the `/ToUnicode` is written, and each font is read as it would be with it: a code that would draw another glyph is left out |
| A saved `/ToUnicode` hides text the document stated | What the font's `/ToUnicode` and its encoding say is written into it too, and a font whose text a published collection's map states is left as it is |
