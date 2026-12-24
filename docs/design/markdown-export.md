# Markdown and chunked JSON export

A document's text, read for reuse, wants its structure with it: which lines
are headings and at what level, which are list items and how they nest, which
are tables, where the links, the emphasis and the images are, and where each
page starts; and, for a reader that takes text a piece at a time, the text cut
into pieces of a caller's size that never split a sentence, each saying where
on which page it came from. This design fixes that export (ROADMAP row FT-25):
one public model of blocks and inline marks, filled from the structure tree
where a page is tagged and from FT-30's inferred order and FT-31's tables where
it is not; written as CommonMark; and cut into JSON chunks. The rules that
infer headings and lists on an untagged page are stated here once, for this
export and for SD-07's auto-tagging, which classifies the same blocks.

## Scope

- **The model** (FT-25.3 to FT-25.7): its blocks and inline marks, and each
  block's provenance.
- **The tagged reading** (FT-25.3) and **the untagged reading** (FT-25.4).
- **Heading and list inference** (FT-25.5) and **emphasis from font
  evidence** (FT-25.6), each rule stated once.
- **Links** (FT-25.7).
- **The CommonMark writing** (FT-25.8): each block's form, tables as HTML
  blocks, the escaping that keeps text from becoming syntax, page markers and
  image references.
- **The chunks** (FT-25.2, FT-25.9): UAX #29 sentences, the budget's unit, a
  sentence longer than the budget, and the chunk schema.
- **The suite, the fingerprint and the speed rows** (FT-25.10, FT-25.11).

## Non-goals

- **A PDF reflowed from the export**, which is FI-29's, and **table export
  formats** — CSV, JSON, Markdown pipe tables — which are FT-32's. A table here
  is a block of the model, written as HTML.
- **Teaching the CommonMark reader a table syntax.** `Document::open_markdown`
  reads CommonMark 0.31.2, which has none, and a table extension would change
  how existing Markdown documents lay out.
- **Running heads, running feet and page numbers** in the output: they are
  page furniture, and the export drops them where the page says or the
  inference finds them.
- **A score or a judgement of the export.** It writes what the tree states or
  what the stated rules infer; the inferred parts are labelled as such in the
  model.
- **Image files.** An image is a reference; writing its bytes is FT-29's.

## Design

### The model

`crates/tinker-pdf/src/export/`. `Document::export(&ExportOptions) ->
Export`, over a range of pages (`ExportOptions::pages`, every page by
default), with `ExportOptions::inference: InferenceOptions` to read a tagged
document by what it draws. `Export { blocks: Vec<ExportBlock>, warnings:
Vec<ExportWarning> }`, every type public, each block one of:

| Block | Holds |
| --- | --- |
| `PageStart { page }` | the page's index, before the first block that starts on it |
| `Heading { level, content }` | a level 1 to 6 and inline content |
| `Paragraph { content }` | inline content |
| `List { ordered, start, items }` | each item its label as drawn (`Option<String>`), its number where that is not the one after the item before it, and its blocks, nested lists among them |
| `Table { cells, rows, columns }` | each cell's row, column, row span, column span, whether it is a header, and its blocks |
| `Image { image }` | an `ExportImage`: the alternate text, and each drawing it names, by a page, a position in its `Page::images()` and a placement there |
| `Formula { formula }` | an `ExportFormula`: a page and the `MathZone` `Page::math` gives of it |

Inline content is a sequence of `Inline::Text(String)`,
`Inline::Image(ExportImage)`, `Inline::Formula(ExportFormula)`,
`Inline::Emphasis { strong, emphasis, content }` and `Inline::Link { target,
content }`, `target` a `LinkTarget`: `Uri(String)`, or `Page { page, named:
Option<String> }` for a destination in the document, its name kept where the
page states one, so a named destination is never collapsed to its page in the
model (ruling 6 keeps the three apart); a destination in another file is
`Remote { file, page, named }`.

An item and a cell hold blocks and no less, since a cell holds a list or two
paragraphs as an item does, and an image or a formula stands in a line of text
as often as alone: one that is all a paragraph would hold is a block of its own.

A page's start stands as far out as the first block that starts on it is that
block's first: before a list whose first item is the first thing on the page,
and inside an item or a cell of one the page break is in the middle of. A
paragraph that crosses the break is one block, and starts on its first page.

Each block but `PageStart` says whether an inference made it: `inferred` is
true for every block of the untagged reading and false where the tree stated it.
A block of text, an image and a
formula carry their **provenance** with that, `Provenance::boxes()`: a page and
a quad for each line that has characters of theirs, the smallest along the line
round them (`oriented_union`), and two where characters of another block stand
between, which on a line of two directions the characters of one run do. It is
kept for each sentence, so a chunk that ends at a sentence has the boxes of its
own characters and of no other's.

### A block's text

What a block says is its characters in logical order, with one space wherever
white space is drawn between two or a gap sets them apart, as the comparison of
two documents reads them, and none at its ends. One line goes on from another so:

- an exponent or a note's mark, which the page has on a line of its own because
  it stands off the baseline, is against the character it is set beside: where
  the two share half the height of the lower one and less than a word space is
  between them, nothing is;
- a soft hyphen is removed, and a word broken at a hyphen before a lower-case
  letter is one word (`hyphen_join`, the document search's rule);
- a line that ends in any other hyphen or a dash goes on with nothing between,
  as a line is broken after one;
- two characters of scripts that set no spaces between words stand side by side;
- a letter by itself at least one and a half times as tall as the row beside
  its top, standing half that row or more below it, is the first letter of that
  row's word, as a paragraph opens with one dropped into its rows, and nothing
  is between the two unless white space is drawn there: a letter that is a word
  by itself reads as one with the next where none is;
- any other line's end is one space.

So a word a column broke is one word in the export and in its chunks, whatever
blocks of lines the page has the two halves in. What an element's or a sequence's
`/ActualText` states (14.9.4) is read in the place of what it replaces, drawn
where the glyphs it stands for are.

**A formula is one object of its block's text**, `Page::math`'s zone, stated or
inferred, wherever that zone has a tree and all that it is made of is one
block's, written where the line of text it stands in has it. What it is made of
is read in no other place: flattened among the letters round it, a fraction or a
matrix reads as something else. To the sentences, an image and a formula are
each U+FFFC.

A formula the tree states is made of all that its element holds: the characters
that draw it, white space of a width of its own among them, and the texts stated
for it and in it, as one is for a letter whose glyph is an italic of mathematics
or for an operator that draws nothing. Only a label, a caption or a note beside
its `math` is a text of its own, which stands where the tree has it, as an
equation's number does. An inferred formula is made of its glyphs and the white
space between them. A text stated for what holds a formula replaces the formula
with the rest (14.9.4). A formula that cannot be read, or that the tree gives to
two blocks, is its characters, as they are stated where a text is stated for
them, and `ExportWarning::FormulaUnread` names its page.

### The tagged reading

A document that carries a structure tree is read from it, in one walk of the
whole tree, so what a page break cuts is one block:

- `H1` to `H6` are headings of their level; `H` is a heading of one more than
  the number of `Sect` elements enclosing it, capped at 6: in a strongly
  structured tree (14.8.4) an `H` heads the division that holds it, so its
  depth is its level.
- `P`, `Title` and any other block-level element that holds text is a
  paragraph. `Document`, `Part`, `Sect`, `Div`, `BlockQuote`, `TOC` and what
  else groups blocks is none; text that stands directly in one is a paragraph for
  each block of lines the page has it in. A type the tree maps to no standard one
  is a block among blocks and a part of the text inside one.
- `L` is a list, `LI` an item, its `Lbl` the item's label and its `LBody` its
  blocks; a list inside an `LBody` nests, and one that stands in the `L` beside
  its items is the item's before it. A list is ordered where the `L`'s
  `/ListNumbering` attribute (14.8.5.5) names a numbering — `Decimal`, the
  roman and alphabetic ones, or 2.0's `Ordered` — and unordered where it names
  a bullet, `None`, or 2.0's `Unordered`; where it states none, the list is
  ordered when its first label reads as a number by the inference's rule
  (below). `StructElement::list` reads the attribute, and HTML's `start` and
  `value` beside it (14.8.5.2), which say an item's number where its label does
  not. An item that draws nothing on the pages read is counted and left out.
- `Table` is the grid `Page::stated_tables()` reads, of the whole document, with
  its spans and its `TH` cells as headers; a table whose spans do not add up
  exports what the tree says, with the `TableWarning::SpanInconsistent` or
  `RaggedRows` the stated reading gives, carried into `ExportWarning::Table`,
  never a repaired guess. A range of pages has the rows it holds a part of.
- `Figure` is an image whose `alt` is its `/Alt`, else its `/ActualText`, else
  none, with the text it holds, its caption among it, after it. It names the
  placements its element claims, found as a glyph's sequence is: beside each
  placement of `Page::images()` stands the innermost marked-content sequence
  `(stream, /MCID)` its `Do` ran in (`PageImage::sequences`), and an element
  that holds the image XObject whole, by an `/OBJR`, has its drawings on that
  page. A `Figure` that claims no placement is written with no destination and
  named, `ExportWarning::FigureUnplaced`. An image a layer hides (8.11.3) is none
  here, and nor is one a Type 3 glyph's procedure draws (9.6.5): it is the ink of
  a character, which the text has.
- `Formula` is a formula (above) where it holds text, and what a `Figure` is
  where it is drawn some other way.
- `Note` and `FENote` are paragraphs after the block they stand in.
- `Em` and `Strong` (ISO 32000-2's inline types) mark their content; in a tree
  that uses neither, emphasis is read from font evidence (below).
- Artifacts stay out, as the structure view leaves them out, and so do the
  elements `Artifact` and `Private`.

What a page draws that no element claims and no artifact scope marks is left
out as the structure view leaves it out, and counted:
`ExportWarning::Unclaimed { page, characters, images }`. A page the tree claims
nothing of is read as one with no tree, `ExportWarning::Untagged { page }`, and
its blocks stand where its number puts it.

### The untagged reading

A page with no tree is read from what it draws, in the order of FT-30 with its
regions, and its ruled tables with FT-31's; a run of pages is interpreted once
for both.

- **Furniture is left out**: the running heads, the running feet and the page
  numbers the order names, and what an artifact scope draws, which is furniture
  by its own word, but for the mark of a list's item (below). An image or a
  formula that stands in a line left out goes with it.
- **The body** is in the order's flow, `Unplaced` text in the page's margin
  where it stands in it, and a column's footnotes after its text.
- **A ruled table** is a table block where the order has it, each cell holding
  blocks as the page does, the tables ruled inside it among them. The parts a
  page break cuts one in are one table, as `Document::tables` joins them. Its
  header is the rows a later page repeats, or else the rows shaded over one that
  is not, no more of them than half, or else the first where a heavier rule is
  under it (`HeaderEvidence::RuleBeneath`). One whose cells hold nothing is left
  out. Text set in columns with no rules round it is text: the order reads it
  whole, and nothing but its alignment says that it is a table. A page that is
  mostly a table is read with the rest, though the order alone declines it.
- **An image** stands in the line that has the middle of it between its foot and
  its top, within an em of its characters, where it is no more than one and a
  half times as tall; in the cell of a table that most of it lies in; and else
  where the order puts its region.

**Its lines are not yet its rows.** The page's text starts a line at a character
off the baseline, so an exponent cuts the line it stands on in three, and a
fraction is a line over its bar and one under it. Lines that share half the
height of the lower one are one row, read along it, and a formula whose own
lines hold nothing else stands on the row it is level with, as an image does; by
itself where it is displayed or on none.

**Its rows are not yet its paragraphs** (`export::classify::paragraphs`). A
page draws rows, and nothing on it says where a paragraph ends; the rest of the
document does, so each row is measured before any is read:

- **Room.** A column reaches as far as its rows end: the furthest end that two
  of them share to within the size of a row, or three times as many as go past
  it, rows of a size other than the most of them aside. A column with fewer
  than three such rows reaches as far as the least of the others it lies in,
  the cell of a table as far as the cell says, and the rows beside an image or
  a table at their end as far as those beside it do. A row with room left for
  the first word of the next, half an em before it, was ended there and not
  filled, and the next starts a paragraph.
- **White.** What lies under most of the rows that had no room, where the next
  opens with no capital and no digit, is the white between the rows of a
  paragraph, by the size they are set at. A row further down than that by a
  quarter of its size starts a paragraph.
- **A first row set in**, by an em or more from the ones under it, or set out
  from them where paragraphs hang. The rows of the paragraph after ones that
  had room say which; else those of the document do; and else a paragraph that
  has two rows at one place has every row there but its first. Rows set in at
  both sides, as a quotation is, are measured to their own end.
- **What the rows say** is heard with that. One that opens with a small letter
  after one that ends no sentence goes on with it where one of the three says
  otherwise, but not where there was room and another does as well, nor where
  the white is half the size more than it is elsewhere.
- **Rows in parts**, two of their words two ems or more apart or a leader of
  dots between them, are each a paragraph: a line of a list of contents, or of
  a table with no rules.

A gap of more than one and a half lines, a step in size to less than nine
tenths, a turn, or a displayed formula parts two rows whatever they say
(`BLOCK_GAP_LINES`, `BLOCK_SIZE_RATIO`). Two the order has in two blocks for
the size of an exponent, or for a turned line drawn between them, are read
together where the page's text has them in one. An image between two rows parts
them, and one beside them comes after their paragraph. The first row of a
column goes on with the last paragraph of the column or the page before where
that one's last row was filled, and either the two rows say so or the row
stands where the paragraph's rows do and is no first row set in; and what is
read after an image or a table with the paragraph before it, only where the
rows say so.

**A page the order declines**, one that is mostly vertical or turned, is its
lines as its content draws them, in paragraphs by the same rule along the way
they run, its images among them and its tables' text with the rest:
`ExportWarning::OrderDeclined { page, reason }`, never an empty page (ruling
10).

`InferenceOptions::hide_structure` reads a tagged document this way, which is
how the two readings of one document are compared.

### Headings and lists inferred

The rules read the characters' sizes, FT-18's flags and the faces they are
drawn in, and where rows start and end. They classify the rows and paragraphs
of the text and nothing else. SD-07 reads the same functions,
`export::classify`, so the export and auto-tagging never disagree about a
block. Every place is counted along the way a column is read, so in one read
from the right further in is further left.

- **The body size** `B` is the size, to a tenth of a point, in which the most
  characters of the document's text are set, its notes, the cells of its tables
  and its furniture aside, the smaller on a tie. It is the document's, not the
  page's, so a heading keeps its level on a page that is mostly headings.
- **A heading** is a paragraph of the text, of three rows at most, that holds a
  letter, does not end in `.` `,` `;` `:` or their full-width forms, and whose
  letters are all set at `1.15·B` or more, the smallest step a typographic
  scale makes above its text size. Or its letters are all bold (FT-18's `BOLD`
  or `SYNTHETIC_BOLD`) in a document most of whose letters are not, at no less
  than a tenth of a point under `B`: then it is no row in parts, which a
  table's or a contents list's is, ends in no `!` or `?` either, as an outcry
  in bold does, and is one row where it is no larger than `B`. Nothing in a
  table's cell is a heading. Nor is what opens with a bullet, or with a number
  where the heading before or after it opens with the one before or after that:
  those are items, set large.
- **Its level**: the sizes of the document's headings, to a tenth of a point,
  are grouped where each is within 5 % of the next, and sorted largest first; a
  heading's level is its group's place, from 1. A level past 6 is 6.
- **A mark** is a row's first word, with text after it: up to white space, or a
  gap of more than 0.15 em, FT-17's inserted-space threshold. It is
  - a **bullet**, which text has nowhere else: U+2022, U+2023 or U+2043; a
    geometric shape, U+25A0 to U+25FF, a ballot box or a dingbat that is no
    number and no quotation mark; a code of a face of symbols, U+F020 to
    U+F0FF; or by its face, where the text after it is in another, one
    character in Symbol, Wingdings, Webdings or ZapfDingbats, whatever its code
    reads as, and an `o` in Courier, as word processors draw the marks of lists
    in lists;
  - a **dash**, which text has too: `-`, `*`, `+`, U+00B7, U+2013 or U+2014;
  - a **number**: one to nine decimal digits, one letter, or two alike, or a
    roman numeral of up to seven letters, followed by `.` or `)`, or wrapped in
    `(` and `)`;
  - one of these **drawn aside**: what an artifact scope draws within three ems
    before a row and level with it, where that is a mark and no more, for a
    converter draws the marks of its lists so.
- **An item** opens with a mark: a bullet or one drawn aside wherever it is; a
  number wherever the next of its list or the one before it stands where it
  does, in letters of its size and weight; and any other, a dash or a number,
  only on a row that starts a paragraph, or where an item of its list does. An
  item whose second row starts under its text ends where a row starts back
  under its mark.
- **A list** (`export::classify::lists`) is its items in the order they are
  read. A paragraph with a mark goes on with the innermost list whose last mark
  stands where its own does, to within half an em — the same bullet, or the
  next of the numbers, or a later one where the list has two — over the end of
  a column or a page too. Otherwise it opens a list: in the last item of the
  innermost list whose mark it starts at least an em further in than, twelve
  deep at most, or in no other. One that opens a list of another kind just
  where an item of an open list does is in that item where the open list goes
  on after it, as lists in lists are set with no indent, and after the open
  list where it does not.
- **What an item holds** beside its first paragraph is every one after it that
  starts no further out than its text, and an image or a table after it where
  its list goes on after that. A paragraph further out than the text of any
  open item ends the list, and so does a heading, and one that starts where the
  text round the list does, where marks hang in the margin.
- **What is no list**: a number alone, as in a paragraph that opens with
  `1984.` or a lone `1. Introduction`; a dash alone, unless the rows under it
  hang under its text; and a dash that starts where the first rows of the
  document's paragraphs are set in, as what a speaker says does. Each is a
  paragraph, its mark a part of its text.
- **Order and start**: a numbered list is ordered, its start its first label's
  number, which reads as roman, alphabetic or decimal as the second label
  follows it, and alone as the letter it is but for `i`. An item whose number
  is not the one after the item before it says so. A bulleted list is not
  ordered.

### Emphasis

Where the tree marks any of the document's text (`Em` and `Strong`, ISO
32000-2's inline types), its marks are the document's and they are all of them:
what such a document draws in bold and holds in no `Strong` is not marked, and a
note has the marks inside it and none of the text it stands in. Everywhere else,
how a character is drawn says it. It is:

- **strong** where FT-18 flags it `BOLD` or `SYNTHETIC_BOLD`;
- **emphasis** where its font is italic — `FontRequest::italic`, the Italic
  flag of 9.8.2 or a name saying `Italic` or `Oblique`, or a non-zero
  `/ItalicAngle` in its descriptor (9.8.1) — read once a document for each
  font, and found by the `/BaseFont` each character carries
  (`TextChar::font`) among the fonts of its page, so the text model gains no
  field for it: a name two fonts of a page share is an italic's where both are;
  or where its glyph is drawn sheared: the angle between its em box's baseline
  edge and its side edge (`Quad` `ll` to `lr`, and `ll` to `ul`) is more than 5
  degrees from a right angle, a producer slanting an upright face, tested on
  the cosine with no transcendental (ruling 4). A character whose box has no
  width, as a combining mark's, leans as the one before it on its line does.

The marks cover exactly the characters drawn so, in runs, with white space at
a run's ends left outside it. What stands between two parts of a text, white
space or an image or a formula, is marked with what both of them are, so a run
goes on over it. Of two runs, the one that goes on for longer has the other
inside it, and one that ends in the middle of another is cut there. The letter
a paragraph opens with, dropped into its rows, is marked as the word it opens.

A heading all of whose text is strong is not marked so, for the boldness is
what made the block a heading, or is how one is drawn; nor is a paragraph in a
header cell of a table. A mark the tree states is kept in both.

### Links

Each link annotation `Page::links` lists that can be followed — one that is
hidden, kept off the screen or of a hidden layer cannot — is live over its
`/QuadPoints` quadrilaterals where it states any a reader can use (12.5.6.5) and
its `/Rect` otherwise. A character is the link's where the centre of its quad's
enclosing rectangle lies inside one of them, edges included: the rectangle rule
of [extraction-options](extraction-options.md) (option 8), a quadrilateral read
as the convex area it is. Of two links that hold it, it is the one later in
`/Annots`, which lies on the other and is the one a click follows. An image is a
link's where an area of it covers more than half of the image's rectangle, for a
link on one place in a picture is not the picture's.

On a tagged page a `Link` element that holds an annotation by an `/OBJR` beside
some content is round that link: what the element claims is the link's, wherever
the annotation is, and nothing else is. One that holds an annotation and no
content says no more than that there is a link, which is then round what it is
drawn over.

- **Where it goes.** A URI action is `LinkTarget::Uri`, as the document states
  it, a byte that is of no UTF-8 character written as `%` and its digits; a
  `/Dest`, a `/GoTo` or a named destination is `LinkTarget::Page { page, named
  }`, and a `/GoToR` `LinkTarget::Remote { file, page, named }`, each keeping a
  name beside what it stands for (ruling 6). Any other action, an empty URI and
  a destination the document does not have mark nothing.
- **What is reported** (ruling 10). A link that goes nowhere the export can say
  is `ExportWarning::LinkGoesNowhere { page, index }`, and one that is round
  nothing the export has `ExportWarning::LinkHoldsNoText { page, index }`, each
  by its place among `Page::links`.
- **What is one link.** Parts of a text that go to one place with no more than
  white space between them are one link: a converter writes an annotation for
  each line that one is on. A link is in one piece: an emphasis that ends in the
  middle of it is cut at its start, and one round just what the link is round is
  inside it.
- **What it costs.** The areas of a page are sorted by their feet, so a
  character asks only those beside it. A page's links are read to 4,096, as its
  annotations are, and to 65,536 quadrilaterals, and the areas are asked of
  within a budget that only links heaped on one another reach. A file states a
  place once, for all the links that go there and all the parts of a text that
  each is round, and an export has a copy for each of those: past their first 256
  bytes, which are more than most have, the copies of an export are within
  64 MiB. What is past any of these marks nothing, the text it is round staying
  as it is, and its page is named, `ExportWarning::LinksUnread`.

### Writing CommonMark

`Export::markdown() -> String` writes CommonMark 0.31.2, which
`tinker_pdf::markdown::to_html` reads back. One blank line stands between two
blocks, but in a tight list.

- **A page marker** is `<div id="page-N"></div>` on a line of its own, `N`
  the page's index plus one: an HTML block (§4.6, whose condition 6 opens one
  at a `div`) that draws nothing and gives a link in the document something to
  point at. A page's marker is written once, before its first block in the
  export's order, in an item of a list or a cell of a table where that block is;
  a page with no block has its marker before the next page's.
- **A heading** is an ATX heading: `N` `#` and a space, then its content.
- **A paragraph** is its content on one line, and so is an image or a formula
  that stands alone.
- **A list** is `-` items, or `N.` items, each with its own number as far as a
  marker has one, from 0 to 999,999,999 (§5.2), and each item's continuation and
  nested blocks are indented to its content's column, so CommonMark nests them
  as the model does. A list is tight where each item holds one paragraph, or
  nothing, and after it only lists that are read as such on the line under a
  paragraph, whose first item is not empty and has the number 1 where it has
  one; otherwise it is loose. Of two lists of one kind, one straight after the
  other, the second has the kind's other marker, `*` or `N)`, or the two would
  be read as one, and so has a list that opens an item of a `-` list, since
  three hyphens on a line are a thematic break (§4.1). A label that is no number
  is the model's alone.
- **A table** is an HTML block: `<table>`, a `<tr>` a row and a line, `<th>` or
  `<td>` a cell with `rowspan` and `colspan` where they are not 1, with no blank
  line inside, since a blank line ends an HTML block (§4.6, condition 6). What a
  cell holds is the HTML for it, since an HTML block's content is passed through
  rather than read as Markdown: `<em>`, `<strong>`, `<a href="…">` and
  `<img src="…" alt="…" />`, `<p>` and `<h1>` to `<h6>`, `<ul>` and `<ol>`, and
  a table in it, with text escaped as HTML (`&`, `<`, `>` and `"`). A cell of
  one paragraph, or of one with lists after it, has no `<p>`.
- **An image reference** is `![alt](pNNNN-NNN)`: the page from 1 in four digits
  and the placement's position in `Page::images()` from 0 in three, the name
  `tpdf images` gives a page's image after the document's stem, so a caller
  that writes the images maps each reference to its file; an empty destination
  for a figure that names none. A figure of several images is one reference for
  each, its words with the first.
- **A formula** is its `<math>` element, which is inline HTML (§6.6) that any
  reader passes through and `Document::open_markdown` reads as a formula. The
  text between its tags is Markdown to a reader, so a character of it that would
  open something is written as a numeric character reference (§2.5).
- **Emphasis** is `*…*`, strong `**…**` and both `***…***` where CommonMark's
  flanking rules (§6.2) make the runs open and close exactly the marked
  characters, and `<em>` and `<strong>` where they would not: a mark beside
  punctuation that a letter touches outside it, one that starts where another
  ends, since the two runs would be one, and one whose opening run would be read
  as the end of a mark round it. The writer asks the reader's own rule for each
  run (`markdown::flanking`), with what stands beside it as it is written.
- **A link** is `[content](destination)`: a URI in the `<…>` form, with `<`,
  `>`, `\` and an `&` that a character reference would open escaped and a
  control character percent-encoded; a page in the document as `#page-N`, the
  page marker's anchor, whether the page is one exported or not; a remote file
  as its name, percent-encoded, or as the URL that a file specification may be
  (ISO 32000 7.11.5), with RFC 8118's `#page=N` or `#nameddest=`.
- **Escaping.** Text is escaped so that it reads back as text (§2.4: any ASCII
  punctuation may be escaped with a backslash), and only where it would not:
  everywhere, `\`, `` ` ``, `*`, `_`, `[`, `]` and `<`; an `&` where a character
  reference would start (§2.5) and a `!` before a link; at a block's start, the
  character that would open another block there — a `>`, a heading's `#`s, a
  fence, a thematic break, which two hyphens behind an item's `-` are too, or a
  bullet or a number that is an item's marker (`markdown::opens_block`, the
  reader's own rules); and a `#` that ends a heading behind a space. White space
  is one space, with none at a line's ends, and a character HTML has no place
  for, a control character or a noncharacter, is U+FFFD. So a line that opens
  `# `, `1. `, `- ` or `>`, and a run of `*`, `_`, `[`, `<` or backticks, reads
  back as the characters it is, and `3.5 million`, `-5` and `AT&T` are written
  as they stand.

### Sentences, and the chunks

FT-25.2 vendors UAX #29's `SentenceBreakProperty.txt` and `SentenceBreakTest.txt`
of UCD 17.0.0 into the content crate's tree and adds `sentence_boundaries`,
the default sentence boundaries, beside `word_boundaries`. A **sentence** is
the text between two of them; the end of a block is always a boundary, since
the blocks are joined by a paragraph separator (SB4).

`Export::chunks(&ChunkOptions) -> Chunks`, `ChunkOptions { budget: usize }`:

- **The budget's unit** is Unicode scalar values of a chunk's `text`, as
  written: a count every reader computes alike and no model's tokenizer
  defines; a caller with a token budget divides by its own ratio. What Markdown
  has round a text, a list's marker or a table's tags, counts with it.
- **Sections**: the document is cut before every heading, one in an item of a
  list too, but not one in a cell of a table, which no cut goes through. A chunk
  holds text of one section and carries its **heading path**: the texts of the
  headings it is under from the outermost, each of a level above the next, the
  one that opens its section last. An image in a heading is its words there and
  a formula its LaTeX, and a text past its first 256 characters is cut with a
  `…`: a title is shorter, and what is tagged as one and is not would be in
  every chunk under it.
- **Cutting**: a section's sentences are taken in order into a chunk while the
  next fits within the budget, and the chunk is cut at the sentence boundary
  before the one that does not. Every cut is a sentence boundary, and the white
  space at it is in neither chunk. An image or a formula that stands alone goes
  as a sentence does, and so does an item with nothing in it. A table is cut
  only between rows no span crosses, the rows that head it never apart from the
  first ones after them.
- **A table's header rows**, those before the first with a cell that is no
  header, are repeated in each piece where they take no more than half of the
  budget: with a longer head the pieces would say that over and over and little
  of what it heads, and what is written would grow with the head times the rows.
  So it is with a link that a cut is in the middle of: it is round what goes on
  after the cut too, but where its destination takes more than half of the budget
  it is round what it has before the first cut alone.
- **What is longer than the budget by itself**, a sentence, an image or a
  formula with its words, or rows that a span joins, is a chunk of its own,
  whole, flagged `oversize`; nothing is split inside a sentence.
- **A chunk's text** is the Markdown of its blocks as `markdown()` writes them,
  a mark open at a cut closed before it and opened again after it, and a list
  the cut is in the middle of going on with the item's own number, so every
  chunk's text is CommonMark on its own. It has no page markers: a chunk says
  which pages it is on, and nothing in it leads to them.
- **How many fit** is told by writing them: a chunk is tried with one sentence,
  then two, four and so on while there is room, and the last step is halved
  until it is found, so what is written to find a chunk is a few times what it
  holds and what follows it, and never the rest of the section.
- **The schema** is RFC 8259 JSON, escaped as `serialize.rs` escapes (§7,
  U+2028 and U+2029 included):

```json
{"format":"tinker-pdf/chunks","version":1,"chunks":[
{"index":0,"headings":["Introduction"],"text":"# Introduction\n\nThe …","oversize":false,"pages":[0],"boxes":[{"page":0,"quad":[x,y,x,y,x,y,x,y]}]}
]}
```

`pages` the pages its characters are on, in order, and `boxes` one quad for
each line of each block that it has characters on, the smallest along the line
that encloses those and none of another sentence's (`Provenance`), its corners
the upper left, the upper right, the lower left and the lower right, in default
user space at three decimal places as the text writers write numbers. `headings`
is empty before the first heading. Its `version` changes when a key changes
meaning or goes away.

### Determinism and cost

Everything is read from `Page::text`, the structure view, FT-30's order and
FT-31's tables, each the same on every target, with no hashing. The rows of the
document are measured once, for its body size and how its paragraphs and lists are
set, and read once by that, each in the time a sort of them takes. A built
book's Markdown and chunks, by its tags and by what its pages draw, are a
fingerprint (`determinism.rs` `markdown_export_is_stable_across_targets`).

## Milestones

1. **FT-25.2, sentence boundaries.** Exit: `uax29_conformance.rs`
   `sentence_boundaries_match_the_conformance_file`, its case count pinned;
   `ucd_version.rs`'s `each_tree_holds_the_files_its_algorithms_need` and
   version pins hold the two files; `cargo xtask vendor` passes.
2. **FT-25.3, the tagged reading.** Exit: `markdown_export.rs` (new)
   `a_tagged_document_exports_the_blocks_its_source_states`: documents built
   from Markdown through `Document::open_markdown` and from XHTML through the
   EPUB path, with headings, nested ordered and unordered lists, a table with
   row and column spans, and an image with its alternate text, export exactly
   the blocks their source states, the image naming its placement; both builds.
3. **FT-25.4, the untagged reading.** Exit: `markdown_export.rs`
   `an_untagged_page_exports_its_body_tables_and_images_without_its_furniture`;
   a declined page exports its stream-order text and says so; both builds.
4. **FT-25.5, headings and lists.** Exit: `markdown_export.rs`
   `an_untagged_document_infers_the_headings_and_lists_its_tagged_twin_states`
   and `a_paragraph_opening_with_a_number_is_not_a_list` (`1984. The year…`, a
   lone `1. Introduction`, `3.5 million`); both builds.
5. **FT-25.6, emphasis.** Exit: `markdown_export.rs`
   `emphasis_marks_exactly_the_characters_drawn_emphasised`: bold, italic and
   bold italic runs in faces named and flagged so, a run made bold by a stroke,
   one slanted by its text matrix, and a regular run left unmarked, tagged and
   untagged; both builds.
6. **FT-25.7, links.** Exit: `markdown_export.rs`
   `links_mark_exactly_their_characters`: a URI link, an internal and a named
   destination, one crossing a line break by its `/QuadPoints`, tagged and
   untagged, and a link holding no character reported; both builds.
7. **FT-25.8, the Markdown.** Exit: `markdown_export.rs`
   `the_markdown_re_reads_to_the_same_headings_lists_and_tables` (through
   `to_html` and `tinker_pdf_xml::html::parse`) and
   `text_that_looks_like_markdown_stays_text`; both builds.
8. **FT-25.9, the chunks.** Exit: `markdown_export.rs`
   `no_chunk_boundary_splits_a_sentence`,
   `every_chunk_is_within_the_budget_but_a_lone_long_sentence`,
   `provenance_boxes_cover_exactly_the_chunk_s_characters` and
   `the_chunks_are_well_formed_json`; both builds.
9. **FT-25.10, the suite and the fingerprint.** Exit: `markdown_export.rs`
   `every_committed_fixture_and_book_round_trips`, a non-zero block count for
   each document; `determinism.rs` `markdown_export_is_stable_across_targets`,
   a built book's Markdown and chunks hashed, in the roster, on Linux, Windows
   and `wasm32-wasip1`.
10. **The speed rows.** Exit: `xtask/src/bench.rs`'s
    `the_committed_baseline_agrees_with_the_tree` holds MS-04's analysis
    group's two operations, the export and chunking of 100 generated tagged
    pages and of the same pages untagged, each held before its runs to the
    blocks the pages were drawn with (`benches/analysis.rs`).

## Risks

| Risk | Mitigation |
| --- | --- |
| A large first line of body text is read as a heading, or a heading set at body size in a regular face is missed | The rules are stated with their thresholds and their guards, each with fixtures on both sides; inferred blocks are labelled `inferred` in the model |
| A numbered paragraph is read as a list | A numbered list needs two items in sequence, and the marker needs white space after it; FT-25.5 holds the neighbouring shapes |
| A hard hyphen rejoined where the word was a compound | The rule is `hyphen_join`'s, shared with the document search's default and with `plain_text_with`, and named in `content-and-text.md`; a soft hyphen is certain |
| Text in the output reads as Markdown syntax | Every character that opens syntax is escaped where it would; FT-25.8 holds a line of each shape |
| A chunk's text is not valid CommonMark where a cut falls inside a mark | A mark open at a cut is closed and reopened, and a table piece repeats its header |
| A figure names the wrong image | It names the placements its element claims by marked content, as characters are claimed; one that claims none is written without a destination and named |
