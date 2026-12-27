# MathML layout

A `<math>` element in a book, an HTML document or a Markdown file, laid out as
the formula it states (ROADMAP row CD-04): MathML Core's box model and
algorithms on the layout engine, measured by the face's own OpenType `MATH`
table, drawn as positioned glyphs and rules, and carried into the PDF's
structure tree as MathML by the row this one shares its association with
(SD-19.4). [Mathematics from born-digital text](math-extraction.md) reads the
same formulas back.

Sources, each cited where it is used: MathML Core, the W3C Candidate
Recommendation Snapshot of 24 June 2025, with the figures of its source
repository where its prose and its figures disagree; the OpenType
specification 1.9.1's `MATH` chapter; ISO 32000-1 14.8 and, for what PDF 2.0
added, the PDF Association's approved errata of 14.7.6 and 14.8.6.3.

## Scope

- **Every MathML Core element** (2.1), each by its own algorithm: the tokens
  `mi`, `mn`, `mo`, `mtext`, `ms` and `mspace`; the rows `mrow`, `mstyle`,
  `merror`, `mphantom`, `maction`, `semantics` and any element Core does not
  define; `mpadded`; `mfrac`, `msqrt` and `mroot`; `msub`, `msup`, `msubsup`,
  `munder`, `mover`, `munderover` and `mmultiscripts`; `mtable`, `mtr` and
  `mtd`.
- **The `MATH` table** read whole: its constants, italics corrections, top
  accent attachments, extended shapes, kerning, and the variants and
  assemblies a glyph grows by. A face that has none is laid out by MathML
  Core's fallback constants (5.1) and its Unicode assemblies (B.4).
- **The operator dictionary** as data (B.1, B.2), vendored and compiled in.
- **The CSS a formula is styled by**: `math-style`, `math-shift`,
  `math-depth`, `font-size: math`, `text-transform: math-auto`,
  `font-family: math` and `display: math`, with the user agent stylesheet of
  MathML Core's Appendix A.
- **Placement**: a formula in a line, on the line's baseline, and as a block,
  centred.
- **The structure**: a formula is a `Formula` element holding its MathML in the
  MathML namespace.
- **What books write that Core left out** and a page would lose without:
  `mfenced`, the `mathvariant` values, MathML 3's named spaces and sizes,
  `ms`'s quotes, and what aligns, spaces and rules a table's entries
  (`columnalign`, `rowalign`, `columnspacing`, `rowspacing`, `columnwidth`,
  `width`, `columnlines`, `rowlines`, `frame`, `framespacing`, `mlabeledtr`), each
  read as the Core markup or the CSS it stands for.

## Non-goals

Each is refused by name in [features/epub.md](../features/epub.md).

- **Breaking a formula across lines.** MathML Core has no algorithm for it: a
  formula is one piece, and one wider than its line runs past it, counted.
- **`menclose`'s notations and elementary mathematics** (`mstack`,
  `mlongdiv`, `msgroup`, `msrow`, `mscarries`, `mscarry`, `msline`), which
  MathML Core leaves out. They are unknown elements there, which are rows:
  every character is drawn, and the notation is counted as not drawn.
- **The rest of MathML 3's table attributes**: rows and columns of one size,
  alignment groups, and a table's place and its labels' side.
- **Content MathML.** An `annotation-xml` is hidden as Core's stylesheet hides
  it; a formula stated only in content markup is an unknown element's row.
- **Kerning scripts by `MathKernInfo`.** MathML Core places scripts by the
  italics correction and has no step that reads the kern table. The table is
  read (CD-04.2) for a caller.
- **Vertical writing modes inside a formula.** Appendix A sets
  `writing-mode: horizontal-tb !important` on every MathML element.
- **Formulas written in TeX.** CommonMark defines no such syntax; a Markdown
  file writes `<math>`.

## Design

### The pieces

```text
MATH table        tinker-pdf-font    math_table.rs      bytes to numbers
operators         tinker-pdf-unicode math/operators.rs  the dictionary, B.1's algorithm
letters           tinker-pdf-unicode math/letters.rs    the italic and the other styles
the formula       tinker-pdf-layout  math/mod.rs        the elements, a MathNode each
its layout        tinker-pdf-layout  math/arrange.rs    MathNode in, positioned pieces out
its notations     tinker-pdf-layout  math/arrange/      operators; fractions and radicals; scripts and limits
its style         tinker-pdf-css     property.rs        the math properties, computed
its tree          tinker-pdf         epub/mathml.rs     <math> to MathNode, and its sheet
its face          tinker-pdf         epub/math_face.rs  the seam's answers
its drawing       tinker-pdf         epub/paint.rs      the runs and the boxes
its structure     tinker-pdf         epub/tagging.rs    Formula and the MathML under it
```

The layout crate reads no font (ruling 8). What a formula asks of a face goes
through `metrics::MathMetrics`, which `Metrics::math` hands out as
`Metrics::shaper` hands out the shaper: the constants, a token's width, its ink,
its italics correction and top accent, the larger glyphs and the assembly a
glyph grows by, and the glyph a character's mirror image is, all in CSS pixels at
the size asked for. A glyph is named by its character, or by its index in the
face that draws a character (`MathGlyph`). The choice of a variant, the count of
an assembly's extenders and every position are the layout crate's, computed from
those answers. A provider that has no `MathMetrics` lays formulas out by its
advances and its ascent and descent.

### The tree

`epub/mathml.rs` turns a `<math>` element into a `MathNode` tree: the element
with the attributes its layout reads, its `ComputedStyle`, its place in the
document, and its children. A child is a node, or a box the flow lays out: an
element whose computed `display` is not a math one — `mtable` first of all,
which Appendix A makes an `inline-table` and MathML Core 3.5 lays out as a CSS
table; an author's `display: inline-block`; the HTML inside an `mtext`. The
layout hands such a box back to the flow as an atomic inline and places what
comes back by its baseline, or by its middle on the math axis where it is an
`mtable` (3.5.1). So a formula's tables are the engine's own tables,
their cells' content rows of the formula again (3.5.3's anonymous `mrow`), and
their borders, spans and widths are CSS's. A percentage on such a box is of
nothing, since the formula it would be of is as wide as what is in it.

Which operator an element is embellished by, and whether it is space-like
(3.2.4.1, 3.2.5.1), are found once as the tree is built, children first, so no
algorithm walks a subtree to ask.

`math` in the MathML namespace is a formula wherever it stands. So is `math` in
the XHTML namespace or in none, which is how a file that never declared the
namespace writes it.

### Style

`math-style`, `math-shift` and `math-depth` are properties of the cascade, with
`math-depth`'s `auto-add` and `add()` computed against the parent as 4.5 has
it. `font-size: math` multiplies the parent's size by 4.5's scale factor, whose
percentages are the ones of the document's math face; they are carried in the
initial style, so the cascade asks no font anything. A chapter is read before
the book's faces are loaded, since its sheets name them: one with a formula is
cascaded for the face the build carries, and again where a face of the book's
own turns out to be the formula's and states other percentages.

Appendix A's rules are answered by the element itself (`Element::user_agent`),
from its name, its parent and its place, and enter the cascade as user agent
declarations in the order of the specificity the stylesheet's selectors have.
Nearly all of them have a subject only its parent names, `mfrac > *` and
`msub > :not(:first-child)` among them, or none at all; as selectors of `ua.css`
they would each be tried on every element of every document, which is a cost a
book with no formula would pay and a dense one could not.

`displaystyle`, `scriptlevel`, `mathcolor`, `mathbackground`, `mathsize`, `dir`
and `mathvariant="normal"` are presentational hints (2.1), as an `<img>`'s
`width` is. The sizes `mspace` and `mpadded` state are read by their layout
instead, and a `width` or a `height` in a style is over them, as it is over a
hint.

`text-transform: math-auto` and the other `mathvariant` values change a letter to
the character of the Mathematical Alphanumeric Symbols that has the style
(Appendix C), by the tables of `math/letters.rs`. What is drawn is then what a
reader extracts, as it is for `text-transform: uppercase`.

### The layout

`math/arrange.rs` lays a tree out bottom up into boxes that keep their children. A
box has its inline size, its line-ascent and line-descent, its ink ones, its
italic correction and its top accent attachment (3.1.1), and is carried to its
margin box by its padding, border and margin (3.1.2). An element's arrangement
is one function of its children's boxes, so stretching an operator re-arranges
the elements between it and the row that stretched it and lays nothing out
again: an element is laid out once however deep its embellishments nest.

A token whose text has no soft wrap opportunity takes its glyphs' ink; one that
has, or that holds elements, is a block (3.2.1.1), laid out by the flow at its
max-content width, since nothing in a formula wraps.

Every distance is a constant of the first available face at the element's own
size. The arithmetic is IEEE 754's correctly rounded operations and no other, so
a formula has the same positions on every target (ruling 4).

Where the specification contradicts itself, the reading taken is the one its own
figures draw or its own notes state:

| Where | What the text says | Read as |
| --- | --- | --- |
| 3.3.1.2, a row's line-descent | the greatest of the children's *ink line-ascents* | their line-descents, as the editors' source corrects it |
| 3.3.3.3, a root's index | its box is raised by the percentage of B from B's lower edge, and B follows it after the kern | the index's lower edge there, the root's ascent and descent the extents of both boxes, B's offset the two kerns and the index's width (figure 15) |
| 3.3.6.1, `mpadded` with no `depth` | the inner *line-ascent* | the inner line-descent |
| 3.3.6.2, `mpadded`'s `lspace` | named and not used | the inner box's inline offset (figure 16) |
| 3.4.2.3, 3.4.2.4, a limit's shift | the distance between baselines, from the base's ink edge, but left out of the box's metrics | the metrics contain the script where it is placed |
| 3.4.2.3, 3.4.2.4, a script that is neither a limit nor on a stretchy base | the shift *is* `UnderbarVerticalGap`, `OverbarVerticalGap` or what `AccentBaseHeight` leaves | that is the gap to the script's nearer edge, as OpenType defines the two gaps, figures 20 and 21 draw them and 3.4.2.4's note measures the third |
| 3.4.2.4, an overscript's inline offset | half its own inline size back from the base's middle | its top accent attachment back, which the width just above is computed with and 3.1.1 says the attachment is for: half its inline size where it has none |
| 3.4.2.3, 3.4.2.4, a script on a base that stretches along the line | `StretchStackGapAboveMin` for the one under it, `StretchStackGapBelowMin` for the one over it, which OpenType describes the other way about | as written |
| 3.3.1.2, a row's italic correction | the last in-flow child's | an operator's own only where the row is that operator, since its scripts are then set by it and its spaces close the row otherwise |
| 3.4.3.1, `mmultiscripts`'s width | postscripts widen it with the corrections' signs exchanged, and without the last space | the signs they are placed with, the space counted, so one pair is an `msubsup` as the note says |
| 3.2.4.3, a stretched operator's share of a formula's intrinsic width | the widest of every size and assembly its glyph has | the width it is drawn at, so that a formula takes as much of a line or a column as it fills |
| 5.3.1, an assembly's connectors | every part's bound the overlap, the first part's start and the last's end included, and each is at least the least overlap or the assembly is not used | the ones that meet at a joint bound it, and one shorter than the least overlap overlaps by what it has: faces state nought for the outer ends of a fence and for an arrow's shaft |
| 5.3.2, a grown glyph's top accent attachment | not said | the drawn glyph's own, or half an assembly's width |

### Operators

`crates/tinker-pdf-unicode/data/mathml-operators/` holds the operator dictionary
the W3C publishes in its entity definitions (`unicode.xml`, under the W3C
Software Notice and License), the source MathML Core's Appendix B is generated
from: an entry a character or string and form, with its spaces in eighteenths of
an em and its properties. `build.rs` compiles it into runs of neighbouring
characters that say the same. A lookup is B.1's algorithm, and where the source
and B.1's own tables differ it answers as B.1 does: U+002F infix has no spaces,
and `||` infix is no entry. The characters that stretch along the line (figure 28) and
B.4's assemblies are transcribed beside it.

An operator's form is its place's (3.2.4.2), decided at the outermost element it
embellishes, and its properties are its attributes', then the dictionary's.

- **Stretched** (3.2.4.3): along the block axis to the ink of its row, evenly
  about the math axis when it is symmetric, or along the line to the width of
  its stack. The glyph drawn is the first of the face's variants that reaches
  the target, else its assembly, each extender repeated until the parts reach
  the target at the least overlap and then overlapped evenly (5.3.1), else the
  largest variant. A radical's sign grows so to what the radical covers.
- **Large** (`largeop` where `math-style` is `normal`): the first variant at
  least `DisplayOperatorMinHeight` tall, else the largest.
- An assembly of more than `MAX_MATH_ASSEMBLY_GLYPHS` glyphs stops there,
  short of its target, and is counted.
- **In a face with no `MathVariants` table**, where 5.3.2's note leaves the
  construction to the engine: the glyph set larger, or B.4's characters end to
  end and set smaller, whichever is nearer the size of the text about it, so
  that the strokes are nearly as thick as the text's, and exactly as large as the
  target. Along the line only B.4's characters are used, since a glyph set wider
  is as much taller.
- **Mirrored** (UAX #9's L4) where the element's direction is right to left:
  the character's mirror image is what is drawn, grown or not, or, for the ones
  Unicode gives none — a radical, a summation, an integral — the glyph the face's
  `rtlm` feature has for it. In a face without one they are drawn as they are
  from left to right.

### Faces

`font-family: math` is the first of the book's own faces that carries a `MATH`
table, then the carried Noto Sans Math (the `fallback-math` feature), then the
serif the build has. A family a book names and does not carry, whose name ends in
`Math`, is `math`, since only a mathematics face is called one. A family the
author states otherwise is honoured, as any `font-family` is.

A face with no `MATH` table is laid out by 5.1's fallback constants, from its
`OS/2` heights and its underline thickness, and its operators grow by themselves
or by B.4's characters.

In a build that carries no mathematics face and a book that embeds none, a
formula is set in the standard 14, whose metrics the font crate carries: an
italic letter of the Mathematical Alphanumeric Symbols by the italic face's plain
letter, a bold one by the bold, and Greek, operators, radical and the pieces of
the tall brackets by Symbol. Each run is cut into the stretches its faces draw
before anything else reads a page's runs, by the function that measured them, so
what is drawn takes the room it was given. Symbol is written with a
`/Differences` that names each glyph, which is how a reader has its text
(9.10.2). What none of them has is drawn in the overflow face and counted, as
for any text.

### In a line, and as a block

An inline formula is an atomic inline (CSS 2.2 9.2.2) whose baseline is the
formula's alphabetic baseline: `vertical-align`, the line's height and the
break opportunities on its two sides are those of any atomic inline, U+FFFC to
the line breaker. A block formula is a block with no line box, so no strut: its
height is its ink's and its spacing, and it is centred in its containing block
(2.1.1). Its first and last baselines are the formula's, which is what a table
cell or an inline block around it aligns by. A block formula is not broken
across pages, as a replaced block is not.

The flow gets boxes, the backgrounds and the borders, and runs
(`TextRun::math`): text, set and drawn as the page's other text is; rules, the
bars of fractions and radicals, which are runs of no text with a height, so they
go wherever the formula's text goes and are its element's own; and glyph runs,
for the glyphs a face reaches by no character. A glyph run says which character
it stands for, and a run of several glyphs for one character is drawn within an
`/ActualText` that says it, so that a page's text has a stretched fence once.
What an element draws itself, a radical's sign and its bar, is drawn before what
its children do, and tokens in document order.

### The structure

A formula is tagged

```text
Formula                      /Alt
└ math                       MathML namespace
  └ mfrac, msup, mi, mo …    MathML namespace, each element of the source
```

which is ISO 32000-2 14.8.6.3's shape: `math` encloses the formula under a
`Formula`, and every MathML element type and attribute has the MathML namespace
explicitly. An element's MathML attributes are one attribute object owned by the
namespace (`/O /NSO`, `/NS`; 14.7.6). A token's element holds the marked content
that draws it; a rule, a radical's sign and the fences and separators `mfenced`
states are the content of the element they belong to; and an element that draws
nothing is written with none.

- `/Alt` is the `alttext`, or the formula in one line of its own characters where
  there is none, so a reader that knows no MathML has something to say, and the
  clause ISO 14289-1 7.7 has for a `Formula` is met.
- Each MathML type used is mapped by the namespace's `/RoleMapNS` to `Span` of
  the PDF 1.7 namespace. PDF 2.0 asks for no mapping of MathML; a checker that
  knows only the standard types resolves one.
- The developer extension ISO/TS 32005 registers is declared
  ([document model](../features/document-model.md)).
- Namespaces are PDF 2.0's. A document with a formula is written as 2.0; one
  without is written as it was, byte for byte. Where a profile holds the version
  below 2.0 the `Formula` and its `/Alt` are written and the MathML is not.

A caller writes the same with `Tag`: `DocumentBuilder::add_namespace` for the
MathML namespace, `Tag::namespace` on each element and `Tag::namespace_attribute`
for its attributes. The extension is declared for it as for the HTML path.

### Markdown

CommonMark passes raw HTML through, and the document path sets it as text,
because a tag that is not XML would stop the reader. A `<math>` element is the
exception (`markdown/formula.rs`): where raw HTML opens one, the source up to its
end tag is taken whole, so that Markdown reads no emphasis in `<mo>*</mo>`. The
source is HTML, as raw HTML is, so the engine's HTML parser reads it, with the
unquoted attributes, the entity names and the missing end tags a browser takes,
and the tree is written into the XHTML as XML. A source that is not one `math`
element to HTML, as where a `<p>` in it ends the formula, is text with the rest.
An element ends no later than its paragraph or its HTML block does, and either
ends at a blank line, as CommonMark has it. A title and a picture's description
take a formula's characters.

### Bounds

A formula's nodes, and each piece it draws, are charged to the budget the
document's boxes are, so a formula costs what the same number of spans does. Its
depth is the box tree's. In Markdown the tags are paired in one pass over a
paragraph or a block; a formula is at most 64 times as long in XML as it is
written, since HTML opens a formatting element again in every paragraph after the
one it was left open in; and what is read and turns out to be no formula is
charged to a budget of four times the document's length, or 400 KiB if that is
more. An assembly is held by `MAX_MATH_ASSEMBLY_GLYPHS`. The
`MATH` table's reader allocates nothing: every table is walked in place, and a
range that leaves the table reads as absent.

### The mathematics face

Noto Sans Math, under OFL-1.1, is already in the repository as
`tinker-pdf-font-fallback-math`'s data, and serves as the tests' face: it has
every constant, italics corrections, top accents, and constructions with variants
and assemblies in both directions. It has no kern table, so the kern reader is
held to a table the test writes. No second face is committed.

## Milestones

Every figure a test expects is computed in the test from the committed face's
`MATH` table and `glyf` boxes, read by the test's own decoder and not by the
engine's (ruling 13).

1. **CD-04.2, the table.** Exit: `crates/tinker-pdf-font/tests/math_table.rs`
   (new) `every_value_equals_the_tables_bytes`: each constant, each italics
   correction, top accent and extended shape, and each construction's variants
   and assembly parts equal the committed face's bytes as the test decodes them;
   `kerning_reads_its_heights_and_values` over a hand-made table; and
   `a_damaged_table_reads_as_absent`.
2. **CD-04.3, the tree, tokens and rows.** Exit:
   `crates/tinker-pdf/tests/mathml.rs` (new)
   `tokens_rows_and_spaces_have_the_metrics_of_the_face`: each of the token
   elements, `mrow`, `mstyle`, `mspace`, `mpadded`, `mphantom` and `merror`;
   `tests/math_operators.rs` in the layout crate (new),
   `the_dictionary_answers_as_appendix_b_does`.
3. **CD-04.4, fractions, radicals and scripts.** Exit: `mathml.rs`
   `fractions_and_radicals_are_placed_by_the_constants` and
   `scripts_and_limits_are_placed_by_the_constants`.
4. **CD-04.5, operators.** Exit: `mathml.rs`
   `a_stretched_operator_is_the_variant_or_assembly_its_target_asks_for`, over a
   target below the base glyph, one at each variant and several past the last,
   along both axes, and `large_operators_take_the_display_size`.
5. **CD-04.6, tables and placement.** Exit: `mathml.rs`
   `tables_centre_on_the_math_axis` and
   `an_inline_formula_sits_on_the_lines_baseline`.
6. **CD-04.7, the formats.** Exit: `mathml.rs`
   `a_book_an_html_file_and_a_markdown_file_draw_their_formulas`: the glyphs and
   rules of the PDF at the positions the test computes, and no
   `UnimplementedFeature` for MathML.
7. **CD-04.8, the structure.** Exit: `mathml.rs`
   `formulas_carry_their_mathml_in_the_structure`: each formula's `Formula` and
   its MathML read back under the namespace with their attributes, and
   the structure rules of `Document::validate_pdfua` and `validate_pdfa` find nothing;
   and SD-19.4's `crates/tinker-pdf/tests/tagged_writer.rs`
   `a_tagged_formula_carries_its_mathml_and_declares_the_extension`.

## Risks

| Risk | Mitigation |
| --- | --- |
| A sentence of the specification read against its intent | Every reading that is not the letter of the text is in the table above, with the figure or note it rests on, and has a test whose arithmetic states it |
| A test that agrees with the engine because both read the face alike | The tests decode the face's tables themselves, offset by offset, and compute each layout from those numbers |
| A book's formulas change its pagination | They do: a formula was a line of characters and is now a formula. Books and pages without one are laid out by the same code as before, which the suites that pin them hold |
| A document whose only 2.0 feature is a formula becomes a 2.0 file | Namespaces have no 1.7 form; a reader of 1.7 opens the file and ignores what it does not know (7.5.2), and `/Alt` says the formula to it |
| Nested stretchy operators cost their depth squared or worse | An arrangement is recomputed from kept boxes along one chain; the depth is capped |
| A face whose `MATH` table is damaged | Each value has 5.1's fallback, and a construction that does not validate is not used |
| Extraction reads a stretched fence as its pieces | The run says the character it stands for, by `/ActualText` |
