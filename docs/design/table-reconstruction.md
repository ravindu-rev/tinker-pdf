# Table reconstruction from geometry

A caller who opts in gets, for a page, the tables this engine *inferred*
from what the page draws — cells with a row, a column, a span, their text and
their quads — reconstructed from the rules and fills the page draws beside
the glyphs, and from the alignment of lines where no rule was drawn. The
answer is a type of its own, `TableSource::Inferred`, never the default and
never a structure element, so that a grid this engine guessed is not mistaken
for one the producer tagged. The tables a producer stated are read as well,
and the `/Table` elements the corpus carries are the adjudicator
([ROADMAP](../ROADMAP.md) row FT-31). A table is read inside another's cell,
joined across the pages it runs over, and written out as CSV, Markdown, JSON
and HTML (row FT-32).

## Scope

- **`Page::tables(TableSource)`** on the facade. `Stated` walks the
  structure tree's `Table`, `TR`, `TH` and `TD` elements and gives each cell
  the characters `StructureTree::text_for_page` claims for it, with the
  enclosing quad — a reader of what the producer said, and the half of this
  design that needs no inference. `Inferred` returns `InferredTable`s.
- **`InferredTable`**: rows and columns as counts, cells as `{ row, col,
  row_span, col_span, chars, quad, header: HeaderEvidence }`, the direction its
  columns are counted in, the table's bounds, the **evidence** it was built on
  (`Ruled`, `Aligned`), the permutation of its characters from stream order, and
  `TableWarning`s.
- **Ruled tables first**: rules from stroked lines and thin filled
  rectangles, merged into a lattice, cells as the rectangles the lattice
  bounds, spans where an interior rule is missing, text assigned by quad.
- **Aligned tables second**, labelled `Aligned`: columns from left edges
  that repeat across at least three lines, when no rule was drawn.
- **Header evidence**, never a header: `HeaderEvidence::None`, `FillBeneath`,
  `RuleBeneath`, `FirstRow` — what the page shows, not what a `TH` means.
- **The measurement**: `table_census.rs` over every tagged file that carries
  a `Table` element, inferring with the tree hidden and scoring found, grid
  and cell assignment against it.
- **Nested tables**: a lattice inside another table's cell is that cell's
  child table.
- **Tables across pages**: `Document::tables` reads a run of pages and joins a
  table a page break cut.
- **Exports**: `TableFormat`, one table or a document's, as CSV, Markdown,
  JSON or HTML.
- **Surfacing**: `tpdf text --tables`, and `--format` for the exports.

## Non-goals

- **Tables in images.** A scanned table is pixels, and nothing here reads a
  raster. Tables in images are [ROADMAP](../ROADMAP.md) row OC-15a.
- **A table across the columns of one page**, and **a row a page break cut in
  two**: the parts on two pages are joined, and a row whose text runs on
  overleaf is two rows, since nothing on either page says that the second is
  the rest of the first.
- **Writing a `/Table`.** No inferred grid enters a structure tree, a written
  document, or a PDF/UA verdict — the same line
  [design/reading-order.md](reading-order.md) draws for orders. Auto-tagging
  a new document is [ROADMAP](../ROADMAP.md) row SD-07; no inferred grid ever
  reaches a verdict about its input.
- **Semantics.** `Scope`, `/Headers`, a caption's relation to its table, a
  merged cell's meaning: a producer states them or nobody does.
- **A probability.** Evidence is named (`Ruled`, `Aligned`) and warnings are
  typed; no score pretends to a calibration nobody has.
- **A spreadsheet package.** XLSX is [ROADMAP](../ROADMAP.md) row FO-14c's,
  over the tables this design joins.

## What the corpus carries

**The population is SafeDocs**: documents a crawler found on the open web,
tagged by whatever produced them. That is the adjudicator: a third party's
statement of where the rows and cells are, at a scale no fixture set
reaches, with every mistake a real producer makes — layout tables, tables
tagged in the wrong order, a `TD` with no text — included. The veraPDF table
files are one table each, under PDF/UA's table clauses (7.5, the 7.2
table-model fixtures, 8.2.5.26), fully and deliberately tagged; they are the
false-positive set, because a table inferred there that the fixture did not
tag is wrong on a page whose author tagged everything.

**Headers are rare.** Few files carry a `TH` at all, so "did the inference
find the header row" has ground truth on a small part of the population, and
`HeaderEvidence` is named evidence rather than a verdict for that reason.

**Spans are stated in words in eight fixtures.** The PDF/UA files that state
`RowSpan` and `ColSpan` in their own outlines — `7.2-t15-pass-a`,
`7.2-t41-fail-a`, `7.2-t42-fail-a`, `7.2-t43-fail-a`, `8.2.5.26-t01-pass-a`,
`-t03-fail-a`, `-t03-fail-b`, `-t04-fail-a` — are the files whose spans are
stated in words. Two of the eight are annotated `pass` and six `fail`, the
six because their spans are *inconsistent* with the grid, which makes them
the fixtures for the inference refusing to build a lattice from a producer's
arithmetic.

## Design

### The label is a type, and a wrong table is the caller's to undo

Everything [design/reading-order.md](reading-order.md) says about
`ReadingOrder::Inferred` holds here with the noun changed. `TableSource::
Inferred` is a different request from `Stated`; an `InferredTable` names its
evidence and its warnings, carries the permutation from stream order for
every character it placed, and leaves `TextPage` untouched. A table
reconstructed where none was — the failure that matters, because a paragraph
of aligned numbers reads like a grid — is a table the caller asked for, can
see the evidence of, and can discard without losing a character.
`Page::tables(TableSource::Inferred)` on a page whose structure tree states a
table answers with the stated one, and `Page::inferred_tables` there infers
nothing and says so (`TableWarning::TreePresent`) unless
`TableOptions::hide_structure` is set.

### Stated tables

`Page::stated_tables` (`crates/tinker-pdf/src/tables.rs`) finds every
`Table` element, its `TR` rows through `THead`, `TBody`, `TFoot` and any other
grouping element, and each row's `TH` and `TD` cells, never walking into a
`Table` inside a cell; each cell's characters are the ones the structure join
claims for its subtree over the **same** `TextPage`
(`StructureTree::element_runs`: the page's sequences grouped once a page,
every table's cells joined in one call). `StructElement::table` reads `/A`'s
`/Table`-owned `/Headers`, `/Scope`, `/Summary`, `/RowSpan` and `/ColSpan`,
and `StructElement::id` reads `/ID` — the reader [design/pdfua.md](pdfua.md)
uses too. Cells are placed as a table model places them — each in its row's
first column no span above still holds — and what the file's arithmetic does
not allow is named rather than repaired: `TableWarning::SpanInconsistent` for
a cell over a held slot, a row span past the last row, or a column span past
the most columns a table of that many cells can have (the clamp that keeps a
`/ColSpan` of four billion from being an allocation; each span is compared
with what is left of the table, never added to where it starts, which could
overflow on a 32-bit target), and `TableWarning::RaggedRows` for a row whose
width is not the table's. Placement asks a segment tree over the columns
where the next free one is, so a table whose every cell spans every row is a
logarithm per cell and not a walk.

### Rules, through the one interpretation

The tee device the reading-order inference reads text through
(`crates/tinker-pdf/src/observe.rs`) keeps the ink beside the glyphs: every
straight stroked segment axis-aligned to within 0.5 pt over its length and at
most 2 pt wide, every filled rectangle at most 2 pt in one dimension, as a
`TableRule` (`horizontal`, `at`, `from`, `to`, `width`) in default user
space; curves, diagonals, bars and specks are not rules, and a filled
rectangle that is not a rule is a fill, which is what a shaded header row is.
It reads the clip the text device accumulates and flags each character
against (`tinker_pdf_content::ClipStack`, `TextDevice::clip`) — `q`, `Q` and
a form's bracket save and restore it, each `W` intersects it while it stays a
rectangle, and a text object in a clipping mode leaves it no rectangle at its
`ET` — cuts a rule to it, and refuses and counts one drawn under a clip that
is not a rectangle (`TableWarning::ClipNotRectangular`). A rule in a hidden layer is not on the
page and is not kept. `MAX_TABLE_RULES` (16 384, a `bounds_ledger.rs` row)
bounds the page's rules and its fills: past it none is read and
`TableWarning::TooManyRules` (`TooManyFills`) says how many were drawn.
`Page::table_rules` exposes the rules as the evidence an inferred table is
built on. Sizing the cap from the corpus's largest ruled page is
[ROADMAP](../ROADMAP.md) row FT-31.

### The lattice

`Page::inferred_tables` (opt-in, `TableEvidence::Ruled`, never a structure
element) merges rules along one axis within `LATTICE_MERGE_EMS` (half an em)
into one lattice line — the halves of a collapsed CSS border, or the two
borders of cells with the default 2 px spacing between them — and collinear
pieces whose gaps are no wider into one segment; joins lines that reach each
other to within the same distance; and reads each maximal joined set as a
lattice whose lines bound the cells. A rule is at least `RULE_MIN_EMS` (one
em) long, because a one-line row with CSS's ordinary padding is about 1.75 em
tall, and a lattice is at least two cells, since one cell is a framed
paragraph. Each character goes to the cell holding its box's centre, so a
text-device line across two cells is split at the rule, and a glyph that a side
of its cell inside the table runs through the middle of is counted
(`TextCrossesRule`). Rows read top to bottom, cells left to right, a cell's
lines top first; the permutation gives every character's stream position.

**A line of the text is no rule.** An underline and a line through a word
end where their letters do, which in a cell of a pixel's padding is near
enough to the cell's borders to join them, and its row would be two. So a
rule that the text model would call an underline or a strike-out
([structured-text.md](structured-text.md), *Underline, strike-out and
highlight*) of a line's letters, and that runs past them by no more than
rounding does (a twentieth of an em, where a border runs on over the
padding), is left out of the lattice; pieces that abut are asked about as
one. It stays a rule where one across it bounds it at both ends or meets it
on its way, as the side of a cell that is full of text is, and where it is
shorter than `RULE_MIN_EMS`, as a border's dash is. `InferredTables::rules`
tells every rule of the page, these among them
(`a_line_of_a_cells_text_is_no_rule_of_the_table`,
`a_side_of_a_cell_that_its_text_fills_is_a_rule_of_the_table`).

Refused rather than guessed: a lattice of one cell (a box); one with text in
fewer than two cells or fewer than one in `LATTICE_TEXT_SHARE` (four) — a
form, or hatching, checked before any cell is made, so a lattice of forty
thousand cells around one word costs nothing; and two whose frames overlap with
neither inside the other (`LatticesCross`). One inside another is a table of the
cell it lies in ([below](#nested-tables)), so no character is in two of a page's
tables. Each lattice reads only the characters whose centres fall in its frame,
by binary search over two sorted copies. A table whose last rule lies in the
foot band is `MayContinue`.

**Spans and header evidence.** A grid cell whose boundary with a neighbour
no lattice segment rules — a segment at that line covering at least half the
boundary, within the lattice's reach — is one cell with it, and the shape the
missing rules leave is a span when it is a rectangle; when it is not (an L),
it stays grid cells and `TableWarning::SpanNotRectangular` says where, a
typed name of its own because `SpanInconsistent` is about a producer's stated
arithmetic, not about ink. `InferredTable::header` is `HeaderEvidence`:
`FillBeneath` when every first-row cell is shaded and no second-row cell is
(the observer keeps filled rectangles that are not rules, with whether they
inked anything); `RuleBeneath` when the rule under the first row is half
again as heavy as the table's other interior rules, or doubled where they are
single; `FirstRow` otherwise, which is no evidence and says so; `None` for
one row. Columns are counted, and cells read, right to left when most of the
table's characters are on right-to-left lines.

### Aligned tables

Where no ruled table stands, each text-device line is cut into fragments at
every gap of an em or more between glyphs that are not spaces
(`ALIGNED_GAP_EMS`; a word space is a quarter to a third of one, and a run of
space glyphs a producer pads columns with is the gap, not ink across it),
fragments sharing a baseline to within half an em are a row, and a run of at
least three consecutive rows (`ALIGNED_REPEATS`), each of two fragments or
more and no more than two lines apart, is a candidate. Its columns are the
left edges — right edges when most of its text is right to left — that three
rows share to within a quarter em (`ALIGNED_EDGE_EMS`); each fragment belongs
to the last column starting at or before it, which is what lets a header row
centred over its columns land in them.

**A column may start nearer to the one before it than an em**: a table that
is no wider than what it holds, as a browser prints one without borders,
leaves a word space between a column's widest cell and the next. What tells
that gap from one between two words is a space, drawn or not: on a page that
draws more spaces between its glyphs than it leaves gaps of a space's width
(`INSERTED_SPACE_GAP`) with none in them, a gap without one is not between
words. Such gaps are asked once a run has its two columns: where three rows
have a fragment start, or ink begin past such a gap, and no row has ink
across the place, a column starts there, and a fragment with such a gap
where a column starts is cut at it. They never make a run, or a table of
text that is none.

The result is `TableEvidence::Aligned` with `TableWarning::NoRules`. Not a
table: a run whose columns do not recur, text in fewer than one cell in four
(checked before any cell is made), and — the false positive that matters —
**two or more columns as wide as a column of prose**
(`COLUMN_MIN_WIDTH_EMS`, the reading-order inference's constant), which is a
page set in columns rather than a table. Every threshold is in ems of the
page's median line size and lives in one place.

### Nested tables

The frames that hold one another make a forest: a lattice's parent is the
smallest frame around its own. The tables are built from the outermost in, and a
lattice whose frame lies in the rectangle of one cell of its parent's table, a
cell merged from several among them, is that cell's child,
`InferredCell::tables`: a `NestedTable { chars, table }`, the child an
`InferredTable` read as any lattice's is and `chars` the run of the cell's
characters that spells it.

- **The table around it is what it is without it.** Its grid, its spans and its
  header evidence come from its own lines and fills, one inside the child's frame
  being the child's; its direction is its own characters', the child's where it
  has none; and its cell's `text`, `chars` and place in the permutation hold the
  child's characters once each, as a stated `TD`'s subtree
  holds the text of a `Table` in it. They stand together, in the child's own
  order, after the cell's lines whose middle is above the child's top, or level
  with the child and before it in the table's direction, and before the rest.
  So a character is in one table of a page's list, and the reading order, which
  takes a page's ruled table as one block in its permutation's order, reads the
  child row by row.
- **A lattice in no one cell** crosses the borders of the cells it lies over:
  it straddles a boundary a rule draws only in part, or a shape of merged cells
  that is no rectangle and stays its grid cells. It is not read, its characters
  stay in the cells their centres are in, and the table around it says
  `NestedLattice`.
- **A depth.** So it does of a lattice with `MAX_TABLE_DEPTH` (8, a
  `bounds_ledger.rs` row) frames around it, whether or not each of those is a
  table, and the page says it where none of them is: a cell keeps its own copy
  of the characters in it, and a lattice is read for its text before it is known
  for a table, so a page's text is walked and held once for each frame round it.
- **A lattice that is no table hides nothing.** The lattices inside one refused
  for want of text, a form's frame, are read as if it were not there: the page's
  own, or those of the cell it lies in. One inside a lattice that crosses another
  (`LatticesCross`) is not read, as neither of those is.

A lattice whose lines come within `LATTICE_MERGE_EMS` of the cell's own is one
lattice with the table around it, and its inner lines are more of that table's
rows and columns.

### Tables across pages

`Document::tables(pages, &TableOptions)` (`tables/across.rs`) reads a range of
pages in order and hands out a `TablePage` for each: the page's index, the
tables that begin on it and its warnings, once each of those tables is known to
have ended. A `DocumentTable` is a grid, `TableGrid::Stated` or
`TableGrid::Inferred` as `Page::tables` answers for the page it begins on, its
place among that page's tables, and its `parts`: for each page it lies on, the
rows it gives the grid and its rectangle there. A table that goes on past the
end of the range is cut there.

**Which tables may go on.** One that ends in the lowest quarter of its page
(`TABLE_FOOT`), since many a page's body ends above its foot band. A page's own
table says so with `TableWarning::MayContinue`: its last rule, or an aligned
one's last line, lies in the foot band (`MARGIN_BAND`), or it ends above the
band with no line and no image under it, across any of its width, but in that
band. It says *may*: a table that is whole ends there too, and the next page
decides.

**What the next page must show.** A table `A` of one page takes a table `B` of
the next as its next part where every one of these holds:

- **`A` ends its page.** Nothing stands under it but furniture and what lies in
  the foot band; or, where `B` repeats its header, but a line within a line and
  a half of it as well (`CAPTION_EMS`), "Continued on the next page".
- **`B` opens the page.** No table lies above it, and every line and image whose
  middle is above its top is one of three things. It is furniture. Or it is a
  line over `A` again: it begins with the whole of a line that stands above `A`
  on its page, or with that line's label, its words as far as its first number —
  ending there or with a word, digits and all — as "Table 3 (continued)" is
  "Table 3. Goods by weight" again. Or it is a head of the page's own: in the
  head band, more than `CAPTION_EMS` above `B`, with no other line in its place
  on `A`'s page, at the same height with an edge or a centre in common, since a
  title set where the last page's was and reading otherwise heads another
  thing. So a running head, a page number and a header block ruled as a table of
  its own stand between the two and part nothing, and a heading, a caption or a
  paragraph does.
- **The same columns.** Both are ruled, or both aligned; both are counted in the
  same direction; and they have as many columns, each edge as far from the
  table's first to within half an em (`LATTICE_MERGE_EMS`), for an aligned table
  the edges its columns start at. The two may stand further left or right on
  their pages, as a two-sided book's do.
- **No header of its own.** `B` repeats `A`'s first rows, or nothing sets its
  first row apart. A first row that is shaded, or has the heavier rule under it,
  and that does not repeat `A`'s is another table's header — but for the shading
  of a table whose rows are striped, in `A`'s last part or in `B`: one whose
  rows under the first go from shaded to bare, or back, twice or more.
- **A reason to have broken.** `B` repeats `A`'s header, or `A` ended for want
  of room: there is less under it than `B`'s first row is tall, down to what
  stands under it on its own page, a footnote, or else to where the body of a
  page ends, the lowest of `A`'s page and the two beside it.

A `B` that may go on is then an `A` for the page after, so a table runs over as
many pages as it needs. Where several tables of a page may go on, set side by
side, each takes the first table left that fits it.

**Furniture** is the pages' and not the page's: a line that stands on the page
beside as well, at the same height to within half an em, reading the same but
for its digits, a run of them for a run of any length, and a page number alone
in either numbering; an image of the same size at the same height; and a table
whose every line is such, all but one of them to the digit, as a header block's
are and a table of figures' are not. Such a table joins nothing. A line in the
foot band more than `CAPTION_EMS` under all above it is the page's foot, and
where the body ends is above it, whether or not another page has it: a first
page often has none.

**The repeated header.** The rows of `B` that repeat `A`'s are its leading rows
that match `A`'s leading rows cell for cell, in place, spans and text with white
space aside, up to a row no span crosses out of; each holds a letter, or the ink
sets `A`'s first row apart, so a row of zeros is not taken for a header. They are
left out of the joined grid and kept in the part, `TablePart::repeated`, so
nothing is lost to a caller who reads the join as wrong. A `B` that is all
repeated rows is a second copy of the table, and is not joined.

**The joined grid.** `B`'s other rows follow `A`'s, their spans as they are; the
warnings are both tables', a row named in `B`'s counted in the joined grid, and
`MayContinue` stays only where the last part has it. The cells keep their
rectangles and the permutation its positions, each on the page of its part, and
the joined table's `bounds` are the first part's. The header evidence is the
first part's, or where that is one row alone, which has none, the second's.

**A stated table** over several pages is one element of the tree, and
`Page::stated_tables` gives its whole grid on each, with the text it claims
there. `Document::tables` gives it once: the parts of one element on consecutive
pages are one table, each cell's text and characters its parts' in page order, a
further line where a page begins, and its rectangle the first page's. With
`TableOptions::hide_structure` every table is inferred, as
`Page::inferred_tables` has them.

**What it does not join.** A table whose parts differ in their columns, as one
does whose rows on a page are all merged across a column line; one with a page
between its parts that shows none of it; one whose second part stands under a
line of its own that begins with nothing over the first, "Continued from the
last page" alone; and a row span the break cut, whose rest is a cell of its own.
Two tables a producer set as one — the same columns, the first ended for want of
room, the second at the head of its page with nothing said between them and no
header set apart — are joined, and `parts` says where; so are two whose header
is the same and whose titles differ in their digits alone.

**What a turn costs** is the text and the tables of the pages beside it, times a
logarithm: lines are matched by a sorted sweep and down a tree of letters, and
what stands under a table is asked of a segment tree. A table's shading and its
first rows are read once a turn, so trying one table against another compares
numbers alone, a pair of them for every pair of tables at the most, which the
rule cap bounds as it bounds the lattices' own.

### Exports

`TableFormat` is `Csv`, `Markdown`, `Json` or `Html`.
`InferredTable::serialize` and `StatedTable::serialize` write one table alone,
and a `TableWriter` the pages `Document::tables` gives, each table under a
heading.

**The text of a cell** is `plain_text()`, on an `InferredCell` as on a
`StatedCell`: its lines, a line feed between two and a space between two runs
that share a baseline, where neither has a white space there. `text` stays the
characters end to end, which `chars` spells; `line_starts` says at which of them
a further line of the page begins. A child table's rows are lines of the cell
around it, a row's cells parted by a space.

**How a span is written.** JSON and HTML state it. CSV and Markdown have none,
so a cell's text is in the first slot it covers — its top row, its first column
in the table's direction — and its other slots are empty: every row has the
table's columns, and no text is written twice. A stated cell that the file's
arithmetic leaves no column (`SpanInconsistent`) is a further field at the end
of its row.

| | CSV | Markdown | JSON | HTML |
| --- | --- | --- | --- | --- |
| A row | a record, ended by CR LF (RFC 4180) | a pipe row; the first is the header row, which a pipe table must have, whatever the evidence | cells, by `row` and `column` from 0 | a `<tr>`, empty where spans fill it |
| A line of a cell | a line feed, in a quoted field | `<br>` | `\n` | `<br>` |
| Escaping | a field with a quote, a comma, a CR or an LF, or a space at an end, is quoted, its quotes doubled | a backslash before each `\`, `` ` ``, `*`, `_`, `[`, `]`, `<`, `&`, `~` and `\|`; white space at a line's ends is dropped and a tab is a space, as a pipe table reads them | RFC 8259's, as the structured text's | `&`, `<`, `>`, `"` and `'` |
| A character it cannot carry | a control other than tab, LF and CR is U+FFFD | the same | none | the same, and the noncharacters |
| A span | the text in the first slot the cell covers, the others empty | the same | `row_span` and `col_span`, a stated cell's as the file has them | `rowspan` and `colspan`, no further than the table |
| A child table | its rows, as lines | its rows, as lines | the cell's `tables`, each with `at`, the run of `text` it is | a `<table>` where it stands in the cell |
| Which cells are headers | not said | not said | `header`, `scope`, `id` and `headers`, of a stated cell | `<th>`, with `scope`, for a stated `TH` alone |
| What the table is | not said | not said | `source`, `evidence`, `header_evidence`, `summary`, `warnings` | `data-source`, `data-evidence`, `data-header-evidence`, `data-summary` |

An empty field in a table of one column is `""`, so no record is an empty line.
A cell of an inferred table is never a header (`HeaderEvidence` is evidence), so
its HTML is `<td>` whatever the ink shows. A table counted from the right is
`dir="rtl"` in HTML and `"rtl":true` in JSON, and its first field is its
rightmost cell in every format; a stated table does not say which way it is
counted, and is from the right where more of its cells stand to the left of the
one before them in their row, along the line that one's text is set on, than to
the right. HTML's `dir` is said where it is not that of the table around, since
an element has its parent's. A cell of HTML spans 1 000 columns and 65 534 rows
at the most, and one that spans more is followed, in the rest of its place, by
empty ones, so every other cell is read where it is.

**The JSON shape.** A table is an object, its keys in this order:

```text
source           "stated" or "inferred"
evidence         an inferred table's: "ruled" or "aligned"
header_evidence  an inferred table's: "none", "fill-beneath",
                 "rule-beneath" or "first-row"
summary          a stated table's /Summary, where the file states one
rows, columns, rtl
bbox             [x0, y0, x1, y1] in user space, or null
cells            row, column, row_span, col_span, text, bbox; a stated cell's
                 header, and its scope, id and headers where stated; and
                 tables, where the cell holds any, each with at, the run
                 [start, end) of the Unicode characters of text that is its
                 own, before its keys
warnings         kind, a TableWarning's name in lower case with hyphens, and
                 its numbers by name
parts            a document's table's: page, rows as [first, end), bbox, and
                 repeated, how many header rows were left out
```

Numbers are written as the structured text's are, to three places, by its own
writer (`tinker_pdf_content::serialize`), which escapes the strings of both
formats too. `/ID` and `/Headers` are byte strings, written as the characters of
those codes.

**A document's tables.** JSON is one object, `format` `"tinker-pdf/tables"`,
`version` 1 and `pages`, a page an object of `index`, `tables` — each with
`table`, its place on the page from 0 — and `warnings`. The others put a line
above each table naming its pages and its place among the first's, both from 1,
as the format's own headings are: `# page 1, table 2` in CSV, after an empty
line but for the first, which no record is, so the two are told apart;
`## Page 1, table 2` in Markdown; and `<h2>Page 1, table 2</h2>` in an HTML
document whose `<main>` carries the format and the version. A table joined
across pages is `pages 1-3, table 2`.

**What an export costs.** The rows times the columns of an inferred table are at
most `LATTICE_TEXT_SHARE` times its characters. A stated table's are the file's
arithmetic: a row of tall cells over a column of single ones is a square of
empty slots. So a stated table of more slots than `MAX_TABLE_SLOTS` (2^20, a
`bounds_ledger.rs` row), and of more than 64 to a cell, says
`TableWarning::SparseGrid`, and CSV and Markdown write each of its rows as its
own cells alone. JSON and HTML have spans and write a table in the size of its
cells, but for the empty cells of a span past HTML's most, which a sparse table's
does without.

### The surface and the handoff

`tpdf text --tables` prints each page's tables instead of its text — the
ones its structure tree states, or else the inferred ones labelled by their
evidence, with their header evidence and warnings — a line for each table and
one for each cell, a span written as a range, so the output is as long as the
cells and not as the grid. With `--format csv`, `json`, `md` or `html` it writes
the listed pages through `Document::tables` and a `TableWriter`, a run of
consecutive pages at a time, so a table is joined across the pages listed one
after another. A format this tool does not know, one of a page's (`png`) beside
`--tables`, and one of a table's without it are usage errors, status 2.

The reading-order handoff is the sibling design's `TableSuspected`: the
reading-order inference asks for the page's **ruled** tables only
(`ruled_tables`, the lattice half of the inference without the aligned pass) and
reads each as one block in the permutation's order.

## The adjudicator, and the scores

**Stated against inferred, with the tree hidden.** `table_census.rs`, a
census run locally over the fetched corpora, counts the table family per
corpus by `standard_type`, runs over every tagged file with a `Table`, and for
each page with a stated table:

1. **Found.** Whether an inferred table's bounds overlap the stated table's
   claimed-character quad by at least half. Recall over stated tables, per
   corpus.
2. **Grid agreement.** Whether the inferred row and column counts equal the
   stated ones, exact. Printed per corpus by evidence class, so that `Ruled`
   and `Aligned` are never averaged together.
3. **Cell assignment.** Of the characters the tree claims for cells of that
   table, the fraction the inference placed in the same cell — at its stated
   row and column with its stated spans — with the stated spans reproduced
   counted beside it.
4. **Extra tables.** Inferred tables on pages where the tree claims none.
   Printed for SafeDocs and pdfjs, because producers under-tag and an
   untagged real table is not a false positive; **asserted zero over the
   veraPDF table fixtures**, where everything is tagged and an extra table is
   a mistake.
5. **Spans.** Over the eight span fixtures, printed by name: the stated spans
   reproduced on the two `pass` files, and on the six `fail` files a
   `TableWarning::SpanInconsistent` rather than a lattice built to the
   producer's arithmetic.

It also prints the most rules any scored page draws. Holding the scores as
floors — compared by integer cross-multiplication, `compared` recorded
beside `held`, as `corpus/ratchet.json`'s relations are — is
[ROADMAP](../ROADMAP.md) row FT-31.

**The first-party construction that is admissible.** This engine's EPUB
pipeline lays out real producers' XHTML tables through CSS 2.2 §17's model
and writes `Table`, `TR`, `TH` and `TD` elements for them —
`epub_structure.rs` asserts all four against the source markup. The XHTML
grid is the author's statement of the table, made by a third party, and a
book's table laid out here, then reconstructed here from the page's rules,
must recover that grid exactly. It is an arithmetic fixture with a known
answer, and its limit is the one the reading-order design states: the layout
engine that drew the rules and the inference that reads them share an author.

**First-party fixtures** (`crates/tinker-pdf/tests/tables.rs`). An EPUB
table with a header row, a column span and a row span reads back from its
tree exactly as its markup states it, the header cells `TH` with `/Scope /Column`,
every cell's characters spelling its text. A grid of three rows of four
cells stroked as lines yields exactly its nine lines at the coordinates and
weight drawn; the same grid drawn as twelve cells' CSS-style borders yields
forty-eight rules, four a cell, centred on each border rectangle; a
rectangular clip cuts a rule and `Q` lifts it; a triangular clip refuses the
rule and names it; the cap plus one rules reads none. An untagged ruled grid
drawn a column at a time is read row by row, every cell its own text; tagged
row by row, with the tree hidden, it is found over the stated table with the
same grid and every character in its stated cell; an EPUB table with every
cell bordered is recovered exactly, spans included, in both of CSS 2.2
§17.6's border models, against the tree the EPUB writer made from the XHTML;
no table is inferred on any committed page whose tree states none, nor in a
framed paragraph, a form of sixteen boxes and two labels, or a page of
hatching. A missing rule is a column span of two and an L of missing rules
is named; a grey first row is `FillBeneath`, its unfilled twin `FirstRow`, a
striped table `FirstRow`, a rule three times as heavy or doubled
`RuleBeneath`, and an EPUB table whose `th` cells have a background
`FillBeneath`; a Hebrew ruled grid reads from its rightmost cell — a builder
grid whose glyphs are set in visual order, because the EPUB path does not lay
out `direction: rtl` on a table (a refused property). A committed book's
unruled twelve-cell table — a centred header row over three body columns at
recurring left edges — is found `Aligned` over the stated table with the
same grid; an unruled table tagged row by row and drawn column by column,
each row set up to a point off the others, is found; a report whose columns
are padded with spaces inside one string per row is cut into its cells; a
table whose columns stand two fifths of an em apart has each of them, from
either side, where its page draws its spaces and no row crosses the place; a
paragraph of prose, two columns of prose, two aligned rows and a Courier
listing whose every word starts under the one above are not tables. Every
`TableWarning` variant is reached by a fixture.

**What none of this measures.** Whether a producer's `Table` is a table. A
layout grid used for positioning is tagged `Table` by some producers and is
scored here as one; a real table tagged as paragraphs is invisible to the
census and counted as an extra. The extra count is printed for that reason,
and the scores are over what producers said, which is the honest sentence.

## Milestones

1. `TableSource::Stated`: the tree walk, the attribute reader (`/A` with
   `/RowSpan`, `/ColSpan`, `/Headers`, `/Scope`, plus `/ID`), cell quads from
   the claimed-character join; `table_census.rs` counting stated tables.
   Exit: the census prints `RAN` and counts the stated tables per corpus; the
   eight span fixtures read their spans as their outlines state them;
   `hostile_input.rs` covers the attribute walk with zero panics.
2. Rule extraction with rectangular clip accumulation. Exit: a builder-drawn
   3×4 ruled grid yields its rules at the coordinates the test computes; a
   rule under a non-rectangular clip yields `ClipNotRectangular` and no rule;
   a page past `MAX_TABLE_RULES` yields `TooManyRules`.
3. Ruled-table reconstruction: lattice, cells, text assignment, order. Exit:
   recall, grid agreement and cell assignment over SafeDocs' and pdfjs' ruled
   tables at recorded floors; **zero extra tables over the veraPDF table
   fixtures**; the EPUB table reftest recovers the XHTML grid exactly;
   `plain_text()` byte-identical over the fingerprint suite.
4. Spans, header evidence, `rtl` ordering. Exit: the two `pass` span
   fixtures reproduced and the six `fail` ones refused with
   `SpanInconsistent`; a header row with a fill beneath yields `FillBeneath`
   on a builder fixture and `FirstRow` on its unfilled twin; a right-to-left
   table orders its cells right to left.
5. Aligned tables, labelled. Exit: recall rises over the tagged population
   with `Aligned` scored separately from `Ruled`; the extra count printed; a
   paragraph of prose yields no table (the false positive that matters, as a
   fixture).
6. The surface: `tpdf text --tables`, the reading-order handoff
   (`TableSuspected` there, `TreePresent` here). Exit: every `TableWarning`
   variant reached by a fixture.
7. CSV and Markdown. Exit: `table_export.rs`
   `csv_and_markdown_read_back_to_the_grid`: each format, re-read by a parser in
   the test, gives the grid's rows, columns and cell text, quotes, commas, pipes
   and newlines in cells included.
8. Tables across pages. Exit: `tables.rs`
   `a_two_page_table_joins_as_its_tagged_twin`: a table split over two pages,
   with a repeated header and without, is one grid equal to the stated `Table`
   its tagged twin carries; two unrelated tables on consecutive pages stay
   apart.
9. Nested tables. Exit: `tables.rs`
   `a_nested_table_recovers_as_its_tagged_twin`: a table holding a 2 × 2 table
   in one cell is recovered with the child grid in that cell, equal to the
   nested `Table` its tagged twin states, the outer grid unchanged; a lattice
   crossing a cell border still yields `NestedLattice`.
10. JSON and HTML. Exit: `table_export.rs`
    `json_and_html_read_back_to_the_grid`: the JSON re-read by a parser in the
    test, and the HTML through the engine's own tree builder, give the same
    grid, spans included.
11. The command. Exit: `tools/tpdf/tests/text_tables.rs` runs each format over a
    two-table fixture and re-reads both grids; an unknown format is a usage
    error, status 2.
12. The price and the fingerprint. Exit: tables inferred, joined and exported
    over a hundred generated pages is an operation of the benchmark set
    (`benches/analysis.rs`), held before its runs to the tables its pages were
    drawn with; and `determinism.rs`
    `table_exports_are_stable_across_targets` pins the four exports of three
    pages' tables.

## Dependencies

- **The tee in `observe.rs`** — one interpretation per page, shared with the
  reading-order inference.
- **`structure.rs`** — `StructElement::table` and `StructElement::id`, the
  attribute reader this design and [design/pdfua.md](pdfua.md) share.
- **`StructureTree::text_for_page`** — the claimed-character join.
- **`TextDevice`** — the line assembler.
- **The EPUB table pipeline** (`crates/tinker-pdf-layout`'s §17 model,
  `epub_tables.rs`, `epub_structure.rs`).
- **[design/reading-order.md](reading-order.md)** — the two designs share
  the tee, the label discipline and the handoff.

## Risks

| Risk | Mitigation |
| --- | --- |
| **A wrong table looks like a table.** Aligned numbers in a paragraph, a form's boxes, a page's decorative rules | Opt-in and labelled; the veraPDF fixtures assert zero extras; a prose page is a fixture; the extra count over real documents is printed every run and read, not averaged |
| The adjudicator is a producer's tag, and producers tag layout grids as tables and real tables as nothing | Recall and agreement are over what producers said; the extra count is printed rather than asserted on real documents; the EPUB reftest carries an author's grid that is not a tagger's |
| Junction finding is quadratic in rules | `MAX_TABLE_RULES` with a typed refusal, recorded in `bounds_ledger.rs` like every other cap |
| Spans built from a producer's inconsistent arithmetic corrupt the grid | The six `fail` fixtures refuse rather than repair, and `Stated` reports what the file said with a warning rather than what a repair would want |
| Two designs share the attribute reader and drift | One reader, `StructElement::table` in `structure.rs`, serves both |
| Two tables on consecutive pages are joined into one | The second opens its page, shares every column edge, and repeats the first's header or follows it for want of room; a header of its own, or a line between the two, keeps them apart; `parts` names the pages, and holds the rows left out |
| A page of frames inside frames copies its text once a frame | `MAX_TABLE_DEPTH`, past which a lattice is named and not read |
| A stated table's arithmetic makes an export the square of the file | `MAX_TABLE_SLOTS` and `SparseGrid`: such a table is written in the size of its cells |
| A cell that opens with `=`, `+`, `-` or `@` is a formula to a spreadsheet that opens the CSV | The field is written as the page draws it, since RFC 4180 has no formulas and a changed field would not read back: a caller who opens a stranger's tables in a spreadsheet imports the fields as text |
