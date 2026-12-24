# A richer structured-text model

`Page::text()` answers a page's characters, lines and blocks, and
`TextWriter` writes them as JSON, XML and HTML at `TEXT_FORMAT_VERSION` 1
(`crates/tinker-pdf-content/src/serialize.rs`). This design adds what a
consumer of that model asks next (ROADMAP row FT-18): how each character was
painted and whether it reads as bold, underlined, struck out or clipped; the
language each span is in; how each block is aligned; the vector graphics
beside the text as blocks of their own, with rules merged and classified
against the text they meet; one value for a range of pages; and a walker that
visits it. Each flag is an inference from ink, so each is defined here with
its evidence and its threshold, in ems of the text it reads or in points, with
the reason for the number, and each field has its place in the three formats.
The clauses are ISO 32000-2's: 9.3.6 and Table 106 for render modes, 8.5.4
and 9.3.6 for clipping, 9.8.1 and 9.8.2 for what a font descriptor states,
and 14.9.2 for natural language.

## Scope

- **The per-character flags** (FT-18.3 to FT-18.5, FT-18.9): filled and
  stroked from the render mode, real bold from the font, synthetic bold from a
  fill-and-stroke or an overprinted copy, clipped, underline and strike-out,
  and FT-17's inserted space read as a flag.
- **Language per character and per span** (FT-18.6), by 14.9.2's hierarchy.
- **Block alignment** (FT-18.7).
- **Vector blocks** (FT-18.8, FT-18.9): every path the page fills or strokes,
  rules merged where they abut, each block flagged, a block that falls
  between two pieces of one line held back until the line's block ends.
- **The model value and its walker** (FT-18.10).
- **Each field's place in JSON, XML and HTML**, the version-1 fields kept
  byte for byte, and what `TEXT_FORMAT_VERSION` does (FT-18.2, FT-18.11).
- **Which computation runs inside `Page::text()`** and which only when the
  model is asked for.
- The fingerprint and the speed rows (FT-18.12).

## Non-goals

- **Dropping an overprinted copy or a clipped glyph from the text.** Both stay
  characters as they are today; a flag says what the ink shows. Leaving out
  what lies outside a rectangle is FT-17's clip option
  ([extraction-options](extraction-options.md), option 8), and a page's text
  that drops a copy would change `Page::text()` for every reader of it.
- **Reading font programs for weight.** Real bold is read from the font
  dictionary and its descriptor; the default extraction parses no font
  program ([extraction-options](extraction-options.md), *What the interpreter
  is asked*), and this row keeps it so.
- **Vector graphics as data**, with segments, colours and line state: that is
  row FT-26's. A vector block here is a box and its flags, built from the same
  paths the table inference already reads.
- **Shadings, images and glyph outlines as vector blocks.** An image is FT-17's
  image block; a shading paints no path; a glyph is a character.
- **Any change to the order of lines or blocks** (ruling 14), or to which
  glyphs are one line but where a line ends with its table cell (below).

## Design

### Where each computation runs

| Field | Computed | Cost on `Page::text()` |
| --- | --- | --- |
| filled, stroked, synthetic bold from a stroke | the text device, per glyph, from the graphics state it is handed | a comparison per glyph |
| real bold | the interpreter asks the font source once per text-showing operator, as it asks `font_name` | one dictionary read per font, cached by font object |
| clipped | the text device, from the clip it accumulates | a rectangle test per glyph |
| synthetic bold from a copy | the facade's `text_order`, after the device | a bounded sweep per block (below) |
| language | the device's marked-content scopes; the facade's structure lookup and the catalog | one `/ParentTree` lookup per stream holding a sequence, each element read once |
| the table cell a line ends with | the text device, which asks the facade's structure lookup | the elements of the sequences that would share a line, each read once |
| block alignment | `tinker-pdf-content`'s `text.rs`, when the blocks are made | linear in the lines |
| inserted space | FT-17's option, already | none by default |
| vector blocks, their merging and flags; underline and strike-out on characters | only the model | none |

So everything a `TextChar`, a `TextBlock` or a span carries in the version-1
model is computed wherever a page's text is: `Page::text()`, `text_with`,
`text_counted` and every writer of them. Vector work is never in the default
path: `Page::text()` collects no path, and the paths the model needs are kept
by the tee `observe.rs` already runs.

### The `TextChar` and `TextBlock` fields

`TextChar` gains two fields, and every struct literal in the tree writes them,
as FT-17's fields are written ([extraction-options](extraction-options.md),
*The `TextChar` fields*):

| Field | Type | Default |
| --- | --- | --- |
| `flags` | `CharFlags`, a `Copy` bit set | empty |
| `lang` | `Option<Arc<str>>`, the tag as the file writes it | `None` |

`CharFlags` has one constant a flag — `FILLED`, `STROKED`, `BOLD`,
`SYNTHETIC_BOLD`, `CLIPPED`, `CLIP_UNKNOWN`, `UNDERLINE`, `STRIKE_OUT` — with
`contains`, `insert` and `union`, and derives `Default`, `PartialEq`, `Eq` and
`Hash`. FT-17's inserted space is `TextChar::inserted`, and is read there, not
stored twice. `TextBlock` gains `align: Option<Alignment>`, `Alignment` being
`Left`, `Right`, `Center` or `Justify`. `text_defaults.rs` reads named fields
alone, so none of these moves its digests.

### Filled and stroked (9.3.6)

Table 106 says which modes fill and which stroke, and
`TextRenderMode::fills` and `strokes` say it in code. A glyph shown in mode 0,
2, 4 or 6 is `FILLED`; in mode 1, 2, 5 or 6 `STROKED`. Mode 3, invisible, and
mode 7, clip only, are neither: the glyph is extracted as today and carries
neither flag, which is how a scanned page's recognised text layer is told from
the page's drawn text. A Type 3 glyph is painted by its own procedure's
operators, which set their own paints (9.6.5), so its flags are not read from
the render mode: it is `FILLED`, the flag that says a glyph was painted, and
never `STROKED`.

### Synthetic bold from a stroke

A glyph is `SYNTHETIC_BOLD` when it is filled and stroked (mode 2 or 6), its
stroke colour is its fill colour (`GraphicsState::fill_color` and
`stroke_color`, compared as the bytes the device is handed), and its stroke is
at least **0.015 em** wide: the line width carried into device space by the
CTM's expansion (`line_width.abs() * ctm.expansion()`, the reading
`observe.rs` makes of a rule's width), over the character's size in device
units (`TextChar::size`).

- *Why the colour.* A stroke in the fill's colour thickens every stem by its
  width; a stroke in another colour outlines the glyph, an effect that is not
  a weight. Such a glyph is `FILLED` and `STROKED` and not bold.
- *Why 0.015 em.* A text face's regular stems are about 0.08 to 0.09 em and
  its bold's about 0.14, so a stroke of 0.015 em takes a regular face a quarter
  of the way to its bold, which a reader sees as heavier. A line width of 0 —
  the thinnest line a device draws, which a producer may ask for to sharpen
  small text — and any stroke under the threshold are no emboldening.

### Real bold from the font

A character is `BOLD` when the font that shows it says it is a bold weight. The
evidence is what `FontRequest::read` reads (`crates/tinker-pdf/src/fonts.rs`),
the font dictionary and, for a composite font, its descendant's descriptor:
the `ForceBold` flag (9.8.2), a `/BaseFont` naming the weight (`bold`, which
also matches `semibold`, `demibold` and `extrabold`; `black`; `heavy`), or a
`/StemV` of 120 or more. FT-18.3 adds one more, the descriptor's `/FontWeight`
(9.8.1: one of 100 to 900, 400 normal and 700 bold), as a new field
`FontRequest::weight`, and the flag is set where `FontRequest::bold` is true
or `weight` is 600 or more — the semibold weights and heavier, which a reader
reads as bold. `FontRequest::bold` itself is unchanged, so the face a
substitute picks for a font is unchanged.

The interpreter asks `FontSource::font_bold(font) -> bool` (default `false`)
once per text-showing operator, in the scope the operator runs in, as it asks
`font_name`, and carries the answer on each `Glyph` (`Glyph::bold`), because
a font's identity in the device is its resource name and a form may bind that
name to another font. The facade's `PageResources` answers from a cache keyed
by the font object, so each font's dictionary is read once a page. A Type 3
font has no program and is read the same way: 9.8.1 recommends `/FontWeight`
for one in a tagged document.

### The clipped flag (8.5.4)

The text device keeps the clip in force as the table inference's observer
keeps it today: `Open`, a rectangle while every clip path added is one, or
`Shaped`. The accumulator — `Clip`, its intersection, the saved stack at `q`
and `Q`, and a form's entry and exit that restore the clip and the stack's
depth (`observe.rs`'s `begin_form` and `end_form`) — moves into
`tinker-pdf-content` as rectangles alone, with no PDF vocabulary (ruling 8),
and `observe.rs` reads it from there. A form's `/BBox` arrives as a clip path
(8.10.2), so a form clips its glyphs as it clips its rules. A text object that
showed a glyph in a clipping mode (4 to 7) makes the clip `Shaped` at its `ET`,
where 9.3.6 adds the glyphs to the clip, until the `Q` that restores it: glyphs of its
own, not of a text object in a form or a glyph's procedure that runs while it is open,
and none of a Type 3 font, which no mode has an effect on.

A character is `CLIPPED` when the clip in force as its glyph is shown is a
rectangle and the character is not inside it by the rectangle rule
[extraction-options](extraction-options.md) states once (option 8): the centre
of its em box's enclosing rectangle inside the rectangle, edges included. An
empty clip clips every glyph. Under a `Shaped` clip nothing is decided: the
character is `CLIP_UNKNOWN`, never `CLIPPED`, so a reader can tell a glyph
known to show from one this reading could not place (ruling 10). The em box is
the box every decision reads, so a box option moves no flag.

### Synthetic bold from an overprinted copy

A producer emboldens a face it has no bold of by drawing the text again a
hair to one side. After the device, the facade's `text_order` flags
`SYNTHETIC_BOLD` on every character that has a **copy**: a character of the
same block with the same text, the same font name, the same size to a
thousandth (the writers' `same_number`), a baseline parallel to its own
(their directions' dot product at least 0.999), and an origin more than
**0.001 em** and at most **0.05 em** from its own, the em being the larger
size's. Both copies are flagged; both stay in the text, as today.

- *Why 0.05 em.* A copy moves every stem by its offset, and a bold face's
  stems are about 0.05 em wider than its regular's; a copy further off doubles
  each stem rather than thickening it — a shadow or a misregistration, not a
  weight.
- *Why more than 0.001 em.* A copy drawn in place thickens nothing; it is a
  producer emitting one text twice, and is not taken for a weight.
- *Where the copy is.* A copy drawn in a text object of its own lands in a line
  of its own, which `text_order`'s `continues_on_page` declines to join to its
  original because the two overlap by more than half; a copy drawn by moving
  the pen back inside one object lands in its original's line. The pass reads
  characters, not lines, so both shapes are found.
- *The bound.* Each block's characters are swept in order of their origin
  along the block's first baseline, and each is compared only with the
  characters within 0.05 em of it along that baseline, and with at most
  **8** of them, nearest first: a fake bold draws two to four copies, and a
  page drawing thousands of glyphs in one place compares eight a glyph, not
  all of them. FT-18.5's `cfg(test)` count holds the comparisons a block makes
  to eight times its characters.

### Language (14.9.2)

A character's language is the innermost statement 14.9.2 gives for it:

1. the `/Lang` of the innermost marked-content sequence around the glyph that
   states one, whether or not its `BDC` carries an `/MCID`;
2. else the `/Lang` of the structure element that claims the character's
   sequence by `(stream, /MCID)`, or of the nearest ancestor along `/P` that
   states one — a language stated for an element applies to all it holds;
3. else the catalog's `/Lang`, the document's language;
4. else none: 14.9.2 calls the language unknown.

The text device keeps a stack of the open scopes' `/Lang` beside its `/MCID`
stack (`MarkedProps::lang`, which every property list already carries), and
stamps the innermost on each character. The facade then fills the characters
the device left without one: each sequence's element is found through the
`/StructParents` of its stream and the `/ParentTree`, one entry looked up a
stream and each element read once, by the walk `structure::declarations` makes
for ruling 14's directions, which returns each sequence's language beside its
direction and its table cell (below), so one lookup serves them all; a `/Lang`
an element names indirectly is decoded once however many name it. The
catalog's `/Lang` is read once a page. An empty `/Lang` is a statement — the
language unknown — and is kept as the empty tag, which stops the search: a
character inside `/Lang ()` does not take the catalog's language. A tag is
kept as written; nothing validates it against BCP 47, and the writers escape
it as document text.

**A language does not cut a span.** A span is a run of characters sharing a
font name and a size (`serialize.rs`'s `spans`), and cutting it where the
language changes would move version-1 spans. A span's language is its first
character's, and a character whose language differs from its span's carries
its own in the output (below), so no statement is lost.

### A line ends with its table cell

The text device makes lines of where glyphs stand: a text object that begins
within half an em of where the one before it stopped goes on with its line,
and inside one text object any gap to the right does. Two cells of a table
without padding stand closer than that, and a producer that draws a row in one
text object makes one line of its cells however wide the columns are. In a
tagged document the page says that they are two texts, since each cell is an
element of its own, a `TH` or a `TD` (14.8.4.3.4). So a glyph of another cell
than the last one before it on its line begins a line of its own there
(`tinker-pdf-content`'s `TextDevice::ending_lines_with`, which the facade
tells the cells, `Page::ending_lines_with_cells`).

- **The cell of a glyph** is the nearest `TH` or `TD` that its sequence's
  element is or is in along `/P`, once its namespace's `/RoleMapNS` and the
  tree's `/RoleMap` have said what the element is. A cell of a table inside a
  cell is the inner one. Text in no cell, a caption or what stands beside a
  table, is parted from a cell's as two cells' are from each other.
- **A cell is read by itself.** What begins a line there takes nothing over
  from the one before it: no space is put in between them, and what the line
  before holds has no say in how the pen is carried over a stretched word
  space ([rtl-read-back](rtl-read-back.md)). So a cell reads as it would alone
  on the page, whatever its neighbour says and however near it stands. A cell
  of white space alone gives no line, as any such line does.
- **No other element ends a line.** Spans, links and a list item's label share
  one, and a producer that puts each word in a paragraph of its own would have
  its lines cut to pieces.
- **What is not known says nothing.** A glyph in no sequence, in one that no
  element claims, or in one whose elements do not lead to the root of the
  tree, stays with what is before it.
- **Nothing joins two cells after that.** Ruling 14 puts the pieces of a
  right-to-left line that the content stream split together again, and reads a
  line in the paragraph it is of, within one cell alone.

The tree is asked only where the glyphs of a second sequence would go on with
a line, and nothing of it is read before; for right-to-left lines, which are
put in order afterwards, the walk that finds the languages and ruling 14's
directions finds the cells as well. A page read as an untagged reader sees it,
`TableOptions::hide_structure` or the reading order's
`InferenceOptions::hide_structure`, is told of no cell: the tree would hand
the inference part of the answer it is measured against.

### Block alignment

Alignment is read from geometry, on the em boxes every decision reads, along
the block's own baseline — the first line's direction — so a block turned a
quarter turn is measured along its turned baseline, `left` being the end the
baseline runs from, and logical order (ruling 14) changes nothing.

- **Rows.** The block's lines are grouped into rows: lines whose first origins
  lie within half the larger size of each other across the baseline are one
  row, and a row's extent along the baseline is the union of its lines'. So a
  line the stream split and the facade joins again (`rejoin_split_lines`) is
  one row either way, and the alignment computed when the device makes the
  block holds after the join.
- **Edges.** The block's left edge `L` is its rows' smallest start, its right
  edge `R` their largest end. A row is *flush left* when its start is within a
  quarter of an em of `L`, *flush right* when its end is within a quarter of an
  em of `R`, and *centred* when its midpoint is within a quarter of an em of
  `(L + R) / 2`, the em being that row's size. A quarter of an em is under the
  smallest word space a justified line stretches to and over the side bearings
  and kerning that move a line's first or last glyph.
- **The block reads its rows in order**, and the first test that holds
  decides: `Justify` where there are two rows or more, every row but the last
  is flush at both edges, and the last is flush at its reading start — left
  where the block's rows read left to right, right where most of them read
  right to left (`TextLine::rtl`); `Left` where every row is flush left;
  `Right` where every row is flush right; `Center` where every row is centred;
  otherwise none.
- **A block of vertical lines** has no alignment either: the rule reads the
  two ends of a horizontal baseline, and a column's lines are not one.
- **A block of one row** has no alignment: a row alone is flush with itself at
  both edges and centred on itself, so the geometry shows nothing, and `align`
  is `None`.

Alignment is computed where `TextDevice::finish_held` makes the blocks, after
FT-17's indent option has cut them, by `text::block_alignment(&TextBlock)`,
which the facade calls again on a block it changes otherwise.

### Vector blocks

The model is built in **one interpretation into a tee**: `observe.rs`'s
`Observer` hands the text calls to a `TextDevice` reading as `Page::text_with`
reads — `TextDevice::with_options(&options.extraction())`, then the facade's
own steps, ruling 14's order, the held boxes and the character options — and
keeps every path the page fills or strokes. So the model's text is
`Page::text_with(options)`'s, character for character, which
`reading_order.rs` already holds for the observer's page and FT-18.8 holds for
the model's; `Page::text()` never collects a path.

- **A vector block** is one painted path: its box, the enclosing rectangle of
  its points in default user space (control points included; a stroked path's
  box grown by half its device width on every side), cut to the rectangular
  clip in force — a block the clip leaves empty is not on the page and is not
  kept, and one under a `Shaped` clip is kept whole and flagged
  `clip-unknown`. A fill followed at once by a stroke of the same segments —
  the interpreter's `B`, `B*`, `b` and `b*` (8.5.3.1) — is one block flagged
  both. A path in a hidden layer (8.11.3.2) is not kept, and one an
  `/Artifact` scope draws is kept and flagged `artifact`, as the observer
  keeps a table's rules whatever scope draws them.
- **Its flags**: `filled`, `stroked`, `rectangle` where its one subpath is four
  straight sides meeting at right angles (to a thousandth of a point), at any
  turn; `rule` where it is a straight segment stroked no wider than 2 points,
  or a filled rectangle whose shorter side is 2 points or less —
  `RULE_MAX_WIDTH`, the table inference's rule, whose reason is that a rule's
  weight is set in points — and `underline`, `strike-out` and `highlight` as
  the text they meet decides (below).
- **Abutting rules merge.** Two rules that lie on one line — parallel to
  within 0.5 point over their length (`RULE_SLANT`), their centre lines at
  most half the wider one's width apart across, and at least 0.25 point — and
  whose ends meet within **1 point** along, overlap included, are one block
  whose extent is the union and whose width is the wider: a producer that
  draws an underline a word or a table's rule a cell draws them end to end,
  touching or a hair apart, and 1 point is under the word space of body text,
  so underlines a space apart stay apart. Merging runs to a fixed point over
  rules sorted along their line, so the answer does not depend on the order
  drawn.
- **Held back, so no rule splits a line.** Each block records how many glyphs
  the page had shown when it was painted (the `TextChar::glyph` count). It
  stands in the model after the text block that holds the last glyph shown
  before it, `VectorBlock::after`, or before every text block where none was —
  so a block drawn between two pieces of one line stands after the block that
  holds the line, never inside it, which is the row's lazy merging. Several
  blocks after one text block keep the order drawn.
- **The cap.** At most `MAX_VECTOR_BLOCKS`, 2^14, a page — `MAX_TABLE_RULES`'
  figure, which a page of a 5 000-path drawing clears three times over. A
  page that paints more keeps none, with `ModelWarning::TooManyVectorBlocks {
  drawn }`, for the reason `observe.rs` keeps no rule past its cap: a page
  read up to an arbitrary first part of its stream says something false about
  the rest. `bounds_ledger.rs` holds the cap to its row.

### Underline, strike-out and highlight

Each vector block is classified against each line it meets, in that line's
**baseline frame**: along the line's baseline and across it, from its first
character's origin, in ems of the line's size. A block's box in that frame is
the box of its points mapped there, so a rule under a turned line is measured
as one under an upright line is. Candidates are found by a sweep over the
blocks' and the lines' boxes sorted by their lower edges, so only pairs whose
boxes, each grown by an em of the line, overlap are compared.

- **Underline**: a block at most **0.15 em** thick across and longer along
  than across, whose centre across lies from **−0.35 em to +0.05 em** — at the
  baseline or below it, above the descender's depth plus the rule's own — and
  whose extent along lies within the line's characters it overlaps, past them
  by at most **0.5 em** at either end. The characters whose em-box centres lie
  within its extent along are `UNDERLINE`.
- **Strike-out**: the same, its centre across from **+0.15 em to +0.45 em**,
  the band about the middle of the x-height, where a strike-out is set; the
  characters it covers are `STRIKE_OUT`.
- **Highlight**: a filled `rectangle` whose colour is not white, painted
  before the first character it covers (its glyph count below that
  character's `TextChar::glyph`, so it is behind), its lower edge across from
  −0.6 em to +0.1 em and its upper from +0.6 em to +1.4 em — covering the
  x-height and at most 0.6 em past the em box — and its ends along within
  **1 em** of the characters whose centres it holds. It flags the block, and
  not the characters: a highlight is a block of its own in the model.
- **The guards.** A rule that runs more than half an em past the text on its
  line — a table's rule under a row, a frame's edge — is not that text's
  decoration, and a `rectangle` that is stroked — a box round a word — is
  never an underline, whichever of its edges lies under the word. The 0.15 em
  thickness is above an underline's weight in any text face (about 0.05 to
  0.1 em) and below a highlight's fill.

A block flagged `underline` or `strike-out` keeps its other flags. The
characters' two flags are set in the model's own copy of the page, so
`Page::text()` never carries them.

### The model and its walker

`crates/tinker-pdf/src/text_model.rs` holds the model, built from a `Document`
and a range or from a page:

- `Page::text_model(&ModelOptions) -> ModelPage` and
  `Document::text_model(Range<u32>, &ModelOptions) -> TextModel`, a value of
  the pages in document order; `ModelOptions { text: TextOptions,
  unmerged_spans: bool }`, both `Default`.
- `ModelPage { index, frame: PageFrame, text: TextPage, vectors:
  Vec<VectorBlock>, warnings: Vec<ModelWarning> }`; `VectorBlock { bbox,
  flags: VectorFlags, after: Option<usize> }`; `VectorFlags` a bit set as
  `CharFlags` is — `FILLED`, `STROKED`, `RECTANGLE`, `RULE`, `UNDERLINE`,
  `STRIKE_OUT`, `HIGHLIGHT`, `ARTIFACT`, `CLIP_UNKNOWN`. A range reaching past
  the document's last page is cut to it, as `Document::inferred_orders` cuts
  its range.
- **The walker**: a trait `TextWalker` with a begun and an ended call for each
  node — `page`, `block`, `line`, `span`, `char` and `vector` — and
  `TextModel::walk(&self, &mut impl TextWalker)` visiting the pages in order,
  each page's text blocks with its vector blocks standing where `after` puts
  them, each block's lines, each line's spans as the writers cut them (the
  version-1 cut, or one span a showing operator under `unmerged_spans`), and
  each span's characters. Each begun call returns `Walk`: `Continue`;
  `SkipChildren`, which visits none of the node's children and still calls its
  end; or `Stop`, after which no call is made, the ends of the open nodes
  included. A `cfg(test)` count holds a walk to one begun and one ended call a
  node.
- **The writers are one walker**: `TextWriter` implements `TextWalker` in the
  facade, writing as each node begins and ends, and `TextModel::write(format)`
  is that walk. `TextWriter::page` keeps writing a `TextPage` with no model,
  and for a page with no vector block the two write the same bytes.

### The format

`TEXT_FORMAT_VERSION` **stays 1**. `serialize.rs` moves it when a field
changes meaning or goes away, and this row only adds: every new key is
appended after an object's version-1 keys, a key whose value is empty or none
is not written, and vector blocks are an array of their own beside `blocks`,
which keeps holding text blocks alone — the decision FT-17 takes for image
blocks. The version-1 fields, which FT-18.2 pins and every later step leaves
byte for byte:

| Level | Version-1 fields |
| --- | --- |
| document | `format`, `version` |
| page | `index`, `box`, `rotation`, `blocks`, `warnings` (`unknown-font` with `name`, `unmapped-code` with `code`) |
| block | `bbox`, `lines` |
| line | `bbox`, `wmode`, `rtl`, `size`, `text`, `spans` |
| span | `font`, `size`, `bbox`, `text`, `chars` |
| char | `c`, `quad`, `origin` |

The new fields, written wherever a page is written except the vector blocks,
which are written where the model is:

| Field | JSON | XML | HTML |
| --- | --- | --- | --- |
| a character's flags | `"flags"`, an array of names | `flags`, the names space-separated | `data-flags` on a run (below) |
| a span's language | `"lang"` | `xml:lang` (XML 1.0 §2.12) | `lang` |
| a character's language, where it differs from its span's | `"lang"` on the character | `xml:lang` on the character | `lang` on a run |
| a block's alignment | `"align"` | `align` | `data-align` on the block's `div` |
| vector blocks | `"vectors"`, after `"blocks"` and FT-17's `"images"`, before `"warnings"`: `{"bbox":[…],"flags":[…],"after":n}` | a `<vector bbox="…" flags="…" after="n"/>` each, after the blocks and images, before the warnings | a `<div class="vector" data-flags="…" data-after="n">` each, positioned at its box, after the blocks |
| the cap's warning | `{"kind":"too-many-vector-blocks","drawn":n}` | `<warning kind="too-many-vector-blocks" drawn="n"/>` | — |
| a code read by its outline ([glyph-matching](glyph-matching.md)) | `{"kind":"matched-by-outline","code":n,"text":"…"}` | `<warning kind="matched-by-outline" code="n" text="…"/>` | — |
| a code whose outline could be two glyphs' | `{"kind":"outline-ambiguous","code":n}` | `<warning kind="outline-ambiguous" code="n"/>` | — |
| a code whose outline's search was cut short | `{"kind":"outline-search-capped","code":n}` | `<warning kind="outline-search-capped" code="n"/>` | — |

- **The names**, in this order: a character's `filled`, `stroked`, `bold`,
  `synthetic-bold`, `clipped`, `clip-unknown`, `underline`, `strike-out` and
  `inserted` (FT-17's `TextChar::inserted`); a vector block's `filled`,
  `stroked`, `rectangle`, `rule`, `underline`, `strike-out`, `highlight`,
  `artifact` and `clip-unknown`. The alignment values are CSS Text's
  `text-align` keywords for them, `left`, `right`, `center` and `justify`, so a
  consumer that styles a block from it needs no map.
- **HTML writes characters inside a span's text**, not as elements, so a
  span's characters that do not share one flag set and language are written as
  consecutive runs, each `<span data-flags="…" lang="…">` nested in the span's
  element with only what differs from the span's; a span whose characters
  share them carries `data-flags` itself. The span's text content is unchanged,
  which is what FT-18.2's digest reads of it.
- **Escaping** is each format's existing rule: a language tag is document
  text, escaped as `font` is; a flag name and an alignment are fixed ASCII.

## Milestones

1. **FT-18.2, the version-1 pin.** Exit: `text_format_fields.rs` (new)
   `the_version_one_fields_of_every_committed_fixture_are_pinned` writes every
   page of the set `text_logical_order.rs`'s `no_left_to_right_page_moves`
   reads, `testdata` and the committed books, as JSON, XML and HTML, reads each
   back — JSON with `text_serialize.rs`'s strict parser moved into
   `tests/text_support`, XML and HTML with `tinker-pdf-xml`'s readers, an HTML
   span's text read as its element's whole text content — and digests the
   version-1 fields of the table above alone, per build (each build the
   gates test the facade in) in `text_format_fields.tsv`; it prints a `RAN` line with the
   documents, pages and formats read and fails naming the document, page,
   format and field that moved; `text_serialize.rs` passes on the moved parser.
2. **FT-18.3, the style flags.** Exit: `text_model.rs` (new)
   `render_modes_flag_filled_and_stroked` (a glyph in each of `Tr` 0 to 7, and
   a Type 3 glyph whose procedure fills), `fill_and_stroke_flags_synthetic_bold`
   (`Tr 2` at 0.02 em and at 0.01 em in the fill's colour, and at 0.02 em in
   another colour) and `a_bold_face_flags_real_bold` (a font flagged
   `ForceBold`, one named `-Bold`, one with only a `/StemV` of 140, one with
   only a `/FontWeight` of 700, one of 500, a regular one), in both builds;
   `text_format_fields.rs` passes.
3. **FT-18.4, the clipped flag.** Exit: `text_model.rs`
   `a_glyph_outside_the_clip_is_flagged_clipped`: words drawn inside, across
   and outside a `re W n` clip, under nested `q` and `Q`, inside a form whose
   `/BBox` clips, after a text object in mode 7, and under a turned clip that
   is no rectangle, carry `clipped`, nothing or `clip-unknown` as the rule
   computes from the rectangles in the test; the text is unchanged, and
   `reading_order.rs`'s equality of the tee's page with `Page::text()` holds.
4. **FT-18.5, overprinted copies.** Exit: `text_model.rs`
   `an_overprinted_copy_flags_synthetic_bold`: a word drawn twice a quarter
   point apart at 12 points, in one text object and in two, flags both copies;
   a shadow two points away, a copy drawn in place and two different words that
   overlap flag nothing; the plain text is unchanged; the `cfg(test)` count of
   comparisons is at most eight times the block's characters on a page of a
   thousand glyphs drawn at one place.
5. **FT-18.6, language.** Exit: `text_model.rs`
   `each_span_carries_its_language`: a page whose catalog says `en`, a `BDC`
   with `/Lang (de)` and no `/MCID`, a tagged `/Span` whose element says `fr`,
   one whose parent says `it`, an empty `/Lang ()` and an untagged run each
   read as the four steps assign; a span holding two languages keeps its cut;
   `text_format_fields.rs` passes.
6. **FT-18.7, alignment.** Exit: `text_model.rs`
   `a_blocks_alignment_is_what_its_line_edges_show`: paragraphs set left,
   right, centred and justified, a right-to-left justified one, one turned a
   quarter turn, a ragged block, a one-line block and a line the stream split
   in two each read as the rule computes from the line extents in the test;
   `text_format_fields.rs` passes.
7. **FT-18.8, vector blocks.** Exit: `text_model.rs`
   `paths_are_vector_blocks_with_their_flags` (a stroked line, a filled and a
   stroked rectangle, a `B` path, a filled curve, one in a hidden layer and one
   in an `/Artifact`, boxes and flags computed in the test),
   `abutting_rules_merge_into_one` (three rules end to end within a point, one
   two points on, two a point apart across) and
   `a_rule_drawn_mid_line_does_not_split_it` (a rule drawn between two `Tj` of
   one line stands after that line's block); a page of `MAX_VECTOR_BLOCKS` + 1
   paths keeps none and says `TooManyVectorBlocks`, `bounds_ledger.rs` holding
   the cap; the model's text equals `Page::text_with`'s.
8. **FT-18.9, decoration.** Exit: `text_model.rs`
   `rules_under_and_through_text_flag_underline_and_strike_out` and
   `a_fill_behind_text_is_a_highlight`: an underlined word, a struck word, an
   underline under a turned line, a highlighted phrase, a fill drawn after the
   text it covers, a table rule under a row and a box round a word flag exactly
   what the bands compute in the test; `Page::text()` carries neither flag.
9. **FT-18.10, the value and the walker.** Exit: `text_model.rs`
   `a_walker_visits_every_node_in_order` (on a built three-page document a
   recording walker's calls equal the list the test builds from each page's
   model, `SkipChildren` and `Stop` included) and
   `a_range_of_pages_is_one_value` (pages two and three of three, each equal to
   its own page's model); the `cfg(test)` count holds a walk to one begun and
   one ended call a node.
10. **FT-18.11, the writers.** Exit: `text_serialize.rs`
    `the_new_fields_round_trip_in_all_three_formats`: a built page showing every
    character flag, a language change inside a span, an aligned block and each
    vector kind reads back from JSON, XML and HTML with each new field as the
    model holds it, and `TextModel::write` equals `TextWriter::page` for a page
    with no vector block; `text_format_fields.rs` passes over every committed
    fixture with the version-1 fields unchanged; `TEXT_FORMAT_VERSION` is 1.
11. **FT-18.12, the fingerprint and the speed rows.** Exit: `determinism.rs`
    `the_text_model_is_stable_across_targets` (the JSON of a built page showing
    every flag and vector kind, as it stands and turned), entered in
    `xtask/src/determinism.rs`'s roster, holds its hash on Linux, Windows and
    `wasm32-wasip1`; `xtask/src/bench.rs`'s
    `the_committed_baseline_agrees_with_the_tree` holds MS-04's text group's
    `structured JSON of 5 ruled pages, vector blocks`, the model of the
    embedded-TrueType pages with rules and fills drawn about their text, beside
    `structured JSON of 5 pages`, whose text carries the flags `Page::text()`
    computes; `bench_inputs.rs`'s `the_ruled_pages_are_the_dense_text_decorated`
    holds the pages.

## Risks

| Risk | Mitigation |
| --- | --- |
| A threshold flags bold, an underline or a highlight a reader would not see | Each number is stated with its reason and each step's test puts a case on both sides of it; every flag is an inference a consumer can ignore, and the text it decorates is unchanged |
| A table's rule or a box is read as an underline | The extent guard (half an em past the text) and the rectangle guard are FT-18.9's named cases, each with a fixture |
| `Page::text()` slows: a structure lookup on every tagged page, a clip test and a sweep per block | Each is bounded (one lookup a stream, each element read once; eight comparisons a character); MS-04's text group times `structured JSON of 5 pages` and, beside it, the model's own row (FT-18.12), and a slowdown past an operation's band is the owner's to approve (H-78), never widened in the change |
| A new field moves a version-1 field | FT-18.2 pins the version-1 fields of every committed fixture before any field is added; every new key is appended and absent when empty, and vector blocks are an array of their own |
| A hostile page draws paths without end or a thousand glyphs at one place | `MAX_VECTOR_BLOCKS` keeps none past the cap and says so; the copy sweep compares eight a character; the clip stack keeps `observe.rs`'s bound |
| The model's text drifts from `Page::text_with` | One tee, one `TextDevice`, the facade's own steps after it; FT-18.8's test holds the two equal |
| A producer's `/Lang` is not a BCP 47 tag | Kept as written and escaped as text; validation is the accessibility validator's, which judges it apart |
