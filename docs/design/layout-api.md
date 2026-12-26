# A programmatic layout API

A program that has its content as values — a report's rows, a letter's
paragraphs — sets it on pages without writing markup (ROADMAP row ED-44). This
design fixes the elements it is given for that, what each of them is to the
layout engine, and what the engine has to do that no markup asked of it before:
repeat a table's header and footer on the pages it runs over, and keep and break
its rows as their styles say. There is one engine. An element of the API is
written into the tree that HTML is read into, and from there on nothing knows
which of the two it came from, so every test of the API is a pair: the layout
made in code and the HTML that says the same, equal page for page.

## Scope

- **The elements** (ED-44.2, ED-44.3): a paragraph with spans, links, pictures
  and line breaks in it, a heading, a division, a picture, a break; a list and
  its items; a table with its caption, columns, header, row groups, footer, and
  cells that span columns and rows.
- **Their styles**: CSS's own properties, by typed methods for what documents
  use and by name for the rest.
- **Pagination** (ED-44.4): repeated headers and footers, rows and row groups
  that keep together, keep with the next or begin a page, for HTML and for a
  book as for the API.
- **Floats and columns** (ED-44.5), **justification and hyphenation** (ED-44.6).
- **What it is laid out into**: the pages of a new document, and a box on a page
  that is there already.
- **A table of any number of rows**, written as it is laid out (ED-44.7).
- **The reftest method**, the fingerprint and the speed row (ED-44.8).

## Non-goals

- **A second engine, or a second set of rules.** What CSS says of a box is what
  the API says of it. An element that HTML cannot say is not added here.
- **Positions.** `DocumentBuilder::add_page` and `typeset` place things at
  coordinates; this places them after each other.
- **Running headers and page numbers.** A page's margins are `@page`'s (H-13) and
  `pagination`'s, for a document however it was made.
- **Tables that are measured by hand.** Columns are as wide as CSS 2.2 §17.5.2
  makes them, or as wide as they are told to be.

## Design

### The elements, and the boxes they make

The module is `tinker_pdf::layout_api`. An element is a value that is made, given
its content and its style by methods that return it, and put in another:

```rust
let layout = Layout::new()
    .language("en")
    .add(Paragraph::heading(1, "Statement"))
    .add(
        Table::new()
            .header(Row::new(["Date", "Amount"]))
            .rows(entries.iter().map(|entry| Row::new([entry.date(), entry.amount()]))),
    );
let (builder, report) = layout.pages(PageBox::new(595.0, 842.0))?;
```

Each is an element of HTML to the reader's tree, with the user agent's sheet and
the cascade applied to it as to any other, and so one box of the layout crate:

| Element | In the tree | Its box |
| --- | --- | --- |
| `Layout` | `<html lang>` with a `<title>`, and a `<body>` with no margin | the root and the body |
| `Paragraph::new`, `Paragraph::heading(level)` | `<p>`, `<h1>` to `<h6>` | a block container of lines |
| `Span`, `Span::link` | `<span>`, `<a href>` | inline boxes |
| `Inline::line_break` | `<br>` | a forced line break |
| `Division` | `<div>` | a block container |
| `Image` | `<img alt>` | a replaced box: in the line in a paragraph, and a block by itself anywhere else |
| `Break` | an empty `<div>` whose style forces the break | a block of no height, through which margins collapse |
| `List`, `Item` | `<ul>` or `<ol start>`, `<li value>` | a block container, and list items with their markers |
| `Table`, `Column`, `RowGroup`, `Row`, `Cell` | `<table>` with `<caption>`, `<colgroup>`, `<thead>`, `<tbody>`, `<tfoot>`, `<tr>`, and `<th scope>` or `<td>` with `colspan` and `rowspan` | CSS 2.2 §17.2's table boxes |

What an element may hold is in the types. A paragraph, a span and a heading hold
`Inline`s, which text, a `Span` and an `Image` become; everything that holds
blocks — the layout, a division, an item, a cell, a caption — holds `Block`s,
which every element above becomes and text and spans too, set in lines where they
stand beside each other, as HTML has it. A `Row` is made of anything cells are
made of, and a table holds rows and row groups alone. The tree is made with an
explicit stack and to the reader's depth, 256 elements: what is nested deeper
goes in the deepest, and the report says so, as of markup.

Text is itself: a `<` begins nothing and there are no entities. White space in it
collapses as CSS says, unless the style keeps it, so a line break is
`Inline::line_break` or a style that keeps the newline.

A picture is its file's bytes, a face its program's. The tree names each by a name
only this module makes, and the module answers for it when the engine asks; the
same bytes have one name, so a logo on every row is one image of the document.
A body with no margin is a `<body>` whose attributes say so (HTML §15.3.4), which a
rule of the caller's sheet holds over.
A reference that a declaration makes to anything else is for the provider that
`Layout::pages_with` is given, as `FromHtml::from_html_with` has it, and without one
is missing and named, but for a `data:` URL.

### Styles

`Style` is a list of declarations. A typed method writes one — `font_size(12.0)`
is `font-size: 12pt`, `padding(Edges::all(4.0))` the four sides' — and
`declare(name, value)` writes any other property of CSS, so that what the engine
learns the API has. Lengths are points where they are a number, and `Length` has
the others: a share of what is around it, and ems. A style is applied to its
element as a `style` attribute is, over what the user agent's sheet and
`Layout::stylesheet`, an author sheet for elements by name, `id` and class, say of
it; what is inherited is inherited.

A declaration is read as it is written, by the reader the style sheets have. One
whose value its property does not take — a length that is not a number, a
property CSS does not have — is an error of the program that wrote it, and
`Layout::pages` answers `LayoutError::Style` with it instead of leaving it out.
One that CSS has and this engine does not is counted in the report, as in markup.

### One engine

`Layout::pages(PageBox)` writes the elements into the reader's tree and hands it to
the function that `FromHtml::from_html` hands its own tree to: the cascade, the box
tree, the layout, the painter, the tagging, the links and the report are the same
code over the same values. `Layout::in_box(&HtmlBox)` does the same with the one
that lays HTML out in a box, so a table made in code goes on a page that is there,
made smaller to fit where the box allows that.

### Pagination

A page ends where CSS 2.2 §13.3.3 permits, and rows are in it as css-tables-3 §6
has them. An edge of a box is on a page with something of what is in the box: a
break over its first child is one over it, and one under its last child is one
under it (css-break-3 §3.1.1). A break in a table goes in the spacing between two
rows no cell spans. What meets at that spacing decides, as at the margin between
two blocks: the row above and the one below, and where one row group ends and
another begins the two groups.

- `page-break-before` and `page-break-after` of a row or a group force the break,
  or, with `avoid`, prevent it (Rule A). On the first row they are the table's
  own, and on the last too, there being no spacing outside the rows to break in.
- `page-break-inside: avoid` on a group keeps its rows together, as on the table
  it keeps the table's (Rule B); on a row it says what is so already.
- The rules fall in the order §13.3.3 has them fall where nothing else fits.

**Rows that a cell spans are one**, since a break between them would cut the cell; one
that is forced there is not made, and is counted.
Such rows, and a row by itself, are cut only where they are higher than a page has
room for, at a line and at one height across every cell; a cut edge has no border
(css-break-3 §5.4, `slice`).

The API's words for it are `Style::keep_together`, `keep_with_next`,
`keep_with_previous`, `break_before`, `break_after`, `orphans` and `widows`, on any
element.

### Repeated headers and footers

css-tables-3 §6.2 has a table's header rows, and its footer rows, on each page the
table is on, where

- the group has `break-inside: avoid`,
- its rows, with the spacing round them and the table's edge beyond them, are no
  higher than a quarter of the page, and
- the page does not show the rows themselves.

It asks for this of a table that the pages break. One inside something else that is
broken by itself — a cell, a column, a float, a positioned box — is no table of the
page's, and repeats nothing. A header or footer with `break-inside: avoid` that is
too high is not repeated either, and the report says so of a table it leaves
without one.

HTML's user agent sheet does not set the property, so markup repeats a header only
where its author asks for it. The API's `Table::header` and `footer` ask for it,
and `repeat_header(false)` and `repeat_footer(false)` take that back.

**The page is laid out round them.** The layout knows, of each such table, how high
its header is with the table's top edge and the spacing on both sides (`H`), and its
footer with the bottom edge (`F`), and which items of the flow they are. Then:

- a page that begins in the table past its header begins `H` lower: the table's top
  edge and the header are drawn above its first row, and every length is measured
  from there;
- a break inside the table past its header is permitted where `F` fits after it, and
  the footer is drawn right after the last row, the table's bottom edge under it;
- a row that is cut has as much less room;
- there is no break between the header and the first row, or between the last row
  and the footer, so neither is alone on a page while anything else fits;
- a row that holds a line or a picture too high for the room between the two has the
  page without them;
- the table's box, and each one that it is in, reaches over what is added. The
  table's has its border round it on every page, and the others are cut.

A copy is as the rows are where they are written, and so in the collapsed model a footer's
has the borders that it has under the table's last row. A table of the fixed layout is there
to be drawn "once the entire first row has been received" (CSS 2.2 §17.5.2.1): nothing that
a page of it has turns on the rows after that page, and the copies of its footer have the
borders that it has under the first.

**A copy is not content.** The layout has it apart from what is the page's own, as a
page of its own in the same coordinates (`Page::repeated`), and only the painter looks
there: it is drawn as an artifact (ISO 32000-1 14.8.2.2) and is
in no structure element, in no text the layout reports and in no destination: the
document has the header once, where it is written, and an assistive reader reads it
once, as the cells' own `/Headers` and `/Scope` have it. A copy is charged to the
layout's work budget by what is in it, so a header of a thousand cells over ten
thousand pages is refused by the cap that holds every other product of two numbers.

### Floats and columns

`Style::float` and `clear` are CSS's, on any block. `Style::columns`,
`column_width`, `column_gap` and `column_rule` make a division a multi-column
container, and `span_columns` one of its children a box over all of them. Its columns
are balanced, or with `fill_columns` filled one after another where its height is
stated (`column-fill: auto`). What they do not hold at that height, or in what is left
of the page, goes on in as many columns under them or on the next page, and only those
of the last are balanced.

### Justification and hyphenation

`Style::align(Align::Justify)` is `text-align: justify`: the slack of a line goes to
its spaces, or for a joined script its joins, and the last line is as it is; another
`text-justify` is declared by name. `Style::hyphens` is css-text-3 §5.3's property.
`manual`, which is the initial value, breaks at a soft hyphen; `auto` breaks also where the
dictionary of the element's language has a point ([hyphenation](hyphenation.md)),
so it needs `Layout::language` or the element's own, and a build with the
dictionaries. Text it asks for and cannot have is counted in the report.

### The reftest method

`crates/tinker-pdf/tests/layout_api.rs` holds each step to one function,
`pair(label, layout, html, css)`: the layout made in code and the HTML with its
sheet are laid out into the same page box, and

- they have as many pages, and each page's bitmap is the other's byte for byte;
- each page's text is the other's, and the document's structure tree too;
- both documents are read back and validated strictly.

The HTML is written as its author would write it, with rules in a sheet and not
with the declarations the API writes, so a pair fails where the API means something
else by a word than CSS does. Two layouts that are equal say nothing of whether
either is right, so each step has two more kinds of test: one pair that must differ
and does, and values worked out by hand — which rows are on which page, how high a
page's first row is with a header above it, where a line breaks. What only the
engine can say, the layout crate's own tests hold.

### A table of any length

`Table` holds its rows, which a table of ten thousand need not. `TableStream` is the
same table given its rows one at a time (ED-44.7), whose pages go into a
`DocumentBuilder` as they are full: on the builder's streaming mode (ED-38.3) into the
file.

```rust
let mut document = DocumentBuilder::new().stream_to(file, &WriteOptions::default())?;
let page = PageBox::new(595.0, 842.0);
let mut table = layout.stream_table(table, page, &mut document)?;
for entry in entries {
    table.row(Row::new([entry.date(), entry.amount()]))?;
}
let report = table.finish()?;
```

The layout is what is over the table. The table has its caption, columns, header,
footer and style, and the rows it has are the first. `row` and `rows` give it the next,
`group`, `begin_group` and `end_group` row groups of their own, and `below` what is under
it. `finish` makes the last pages and tells what was met, as `Layout::pages` does. The
builder may have pages of the caller's before the table and after it, and other tables.

**Its pages are those of the `Table`** with the same rows and `table-layout: fixed`: the
same bitmaps, byte for byte, the same text and links, and the same structure tree. The
automatic widths need every row (CSS 2.2 §17.5.2.2). The fixed ones are those that the
table is told, and else those of its first row (§17.5.2.1). A table that states no width
is, with its border, as wide as what it is in, as a block is: how wide it would be
shrunk to what is in it is known by the last row alone. So the `Table` it equals says
`width: 100%`, which HTML has a table be with its border and its padding (§15.3.8).

#### In parts, through the one path

The table is laid out in **parts**. A part is an ordinary tree: all that is over the
table, the table with its caption, columns, header and footer, and those of its rows that
are held. It goes through the cascade, the box tree, the layout, the painter and the
tagging as every tree does, and a table that is given whole is the one part that has all
of its rows. So there is no second table to be kept equal to the first, and no answer
that is right in one of them alone.

What a part has not are the rows that are **gone**, whose pages are in the document, and
those **to come**. Each stage is told of the first by what the part before left it, and
refuses by name what would turn on the second:

| Stage | What is left of the rows that are gone |
| --- | --- |
| The cascade (`tinker_pdf_css::part`) | how many there were and of which names, which of the selectors that a sheet can ask of a sibling the last of them matched, and any of them, and what the counters and the quotes were after them |
| The layout (`tinker_pdf_layout::part`) | where the next page begins, and in which row; where the rows that are held are; how wide the columns are; the collapsed borders of the header and the footer, which are against the first row; how much is drawn of what floats or is positioned |
| The document (`crates/tinker-pdf/src/epub/parts.rs`) | how many elements they were, so that each has one number in every part; the page of each with an `id`; the pictures and the faces that the document has |

How far down the column a row is, and how high all the rows over it are, is what the last
part says of it: what is added up from there is the same to the last bit whichever rows are
there above it.

**A page is done** when no row to come can change it. The last row that there is may turn
out to be the last of its group or not, as a sheet asks by `:last-child`; what a cell
spans may go on in the next; and a border that two rows share is not known before the
second. So a page is done when none of this is open of the rows that are on it, nor of the
one after them, by which it was chosen where the page ends. Its rows are let go of, but
for the last with a cell in it, whose borders are the next one's too, and the next part
begins with that. A row that a page cuts is in every part until the last of its pages is
done.

**A part is laid out** when it has as much more in it than the one before as there is to
be laid out again, and some pages of rows at least. So a table costs what laying it out
once does and as much again, however long it is and however many of its rows are held: a
cell over a thousand rows holds them all, and each is laid out a few times and not once
for every row after it.

#### What is round the rows

- **What is before the table** is in every part, since selectors, counters and margins
  meet it, and is drawn once. The table may begin on a page under it, and a page that it
  shares with the first rows is done with them.
- **What is after it** is held until the end, as `below` is given it: where the table ends
  is known by the last row.
- **The table's own box** goes over all of its pages: its ground and its side borders are
  on each, and with a header and a footer that repeat its border is round it on each. It
  is as high as the rows that are there, which a page that is done does not show.
- **The header and the footer** are laid out in every part. What a page has of the footer
  before its own place is known turns on no row to come: as the columns are, it is told by
  the table's first row ([Repeated headers and footers](#repeated-headers-and-footers)).
- **The structure** is one tree. The table, its header and what is round it are open until
  the end; the elements of a row are ended with the last page that it is on
  (`DocumentBuilder::end_elements`) and written with the next. A cell names its header
  cells by their identifiers, which stay.
- **A link** to a row that is there leads to its page. One to a row that is not is written
  when that comes. A link to an `id` that no element of the table has leads to the first
  page of the layout at the end, as a whole one does with it in a layout.
- **A document that claims PDF/A-1** has nothing on a page that is seen through (ISO
  19005-1 6.4). A colour that is is painted as white paper has it, and counted in the
  report, as in a box that is put on a page of such a document. An `opacity` and a shadow
  are the builder's to refuse, each alpha once, however many parts have it.

#### What is refused

What the pages that are done would have to know of the rows to come is
`LayoutError::Table`, with the row where it is of one and the reason, a `NotStreamed`:

| Reason | What has it |
| --- | --- |
| `Table` | a table that floats, is positioned, is in columns or in a flex container, or is displayed as something else: where it stands, or whether it is on a page at all, is decided for the whole of it |
| `Row` | a row that is not displayed as one of the table's body; one that a style sheet makes, `tbody::before` |
| `Columns` | a cell past the last column. The columns are as many as the header, the footer, `Table::columns` and the first row with a cell in it have, and their widths are on the pages that are done |
| `Positioned` | a box out of the flow that is on every page, or on one before that of its row: `position: fixed`, or `absolute` against something outside its cell |
| `Height` | a box that is placed by the height of what the table is in, which no style states; or a height that is stated of that and is less than the rows', where its ground or what is after it shows where it ends |
| `Clipped` | a table in a box with `overflow: hidden`: whether there is anything past its edges turns on every row |
| `StillToCome` | a selector that counts from the last, `:nth-last-child()`, or asks for the last group, `tbody:last-child`; a counter that the rows change and the footer shows |

**What is refused does not turn on where a part ends.** A table is refused for what it and
its sheet say, also where the part at hand could have answered; else a table would be
laid out or not by how many rows were given before a page was full. The answer comes from
the call that lays out the part, which is that of the row, a later one or `finish`.

`:last-child` of a row is not refused, since the row is not let go of before the next is
there. A sum that is known at the end alone is the last row, or a group of its own, and
not the footer, which is on every page.

A declaration that CSS does not have is `LayoutError::Style`, as in a layout, and what the
call was given is not in the table, which goes on. After any other error nothing more is
laid out, and every call tells it again: `LayoutError::Html`, for a cap, and
`LayoutError::Sink`, when what the document is written to takes no more. The pages that
are done stay in the document, which is whole with them. So it is with a stream that is
dropped before its `finish`, which is how a caller gives one up.

#### What is held, and what it costs

| Of | What is held |
| --- | --- |
| the layout | what is over the table, its caption, columns, header, footer and style, and what is under it |
| the rows | those from the one that the next page begins in, and as many after them as are laid out at once |
| the faces and the pictures | each face once with the glyphs that it drew, and what the document has of each picture, whose bytes are let go of when it is in the file |
| a page that is written | its number, where each of its objects begins in the file, a byte or two, and one entry in the structure's parent tree, with one for each link on it |
| a row that is written | the number of its element, four bytes, which its group's element lists; and of that and of each element in it where it begins in the file, a byte or two |
| an element with an `id` | its page, for the links to it |

A row that is written leaves no block of its own in memory. A list that is as long as the
document is in pieces, which are added to and never moved. An element of the structure is
one object, though, which lists all that is directly in it (ISO 32000-1 14.7.2), so it is
put together and spelled at once when its group ends: for that moment, some fifty bytes
more of each row in the group. A table whose rows are in groups never lists more than one
group's at a time.

**The budgets are those of a book, made up as rows come.** The caps on boxes, matches,
break work and layout work bound a tree that is there as a whole; a table that is given
as it is written has no length to be bounded by. So a part is charged for what is new in
it, by its share of what the part spent, and each new element makes up for one part in
1 024 of each total. No part costs more than a book may, a row may cost what it may in a
whole table, and rows that cost what rows do make up for themselves, however many they are.
`MAX_LAYOUT_PAGES` bounds the pages of one part.

## Milestones

1. **ED-44.2**, paragraph, heading, division, picture and break, the styles, and the
   two places a layout goes: `blocks_equal_their_html`.
2. **ED-44.3**, lists and tables with their spans:
   `lists_and_tables_equal_their_html`.
3. **ED-44.4**, repeated headers and footers, keeps and breaks on rows, in the
   layout crate and by the API: `pagination_equals_its_html`.
4. **ED-44.5**, floats and columns: `floats_and_columns_equal_their_html`.
5. **ED-44.6**, justification and hyphenation, in both builds:
   `justified_and_hyphenated_text_equals_its_html`.
6. **ED-44.7a**, a table written as it is laid out, over ED-38.3's streaming builder:
   `a_streamed_table_stays_in_its_band` counts what is held of a table of some hundred
   rows and of one of twice as many; **ED-44.7b** reads the peaks of a thousand rows and
   of ten thousand, the second in the band of the first.
7. **ED-44.8**, a report of 20 pages: the benchmark
   `layout/the 20-page report made in code to PDF`, and the fingerprint of its bytes,
   `a_layout_made_in_code_is_the_same_on_every_target`.

## Risks

| Risk | Mitigation |
| --- | --- |
| The API and HTML come to differ | they meet in the reader's tree: the API writes elements and nothing after that asks where they came from; every step's exit is a pair |
| A pair is equal and wrong on both sides | each step has values worked out by hand beside its pairs, and the layout crate its own tests |
| A header that repeats changes documents that are laid out today | it repeats only under `break-inside: avoid`, which the user agent's sheet does not set |
| A copy of the header is read as content, once a page | copies are apart from the page's own content from the page cutter on, so that what reads a page does not meet them; the pairs compare structure trees and the text |
| A table in parts comes to differ from the whole one | there is one path, and the tests hold tables with every kind of row to the whole ones with parts that end after each row, after some, by themselves and never; others are put together at random |
| A part ends where a page that is done could still have changed | a question about rows to come is refused wherever it is asked, and the tests hold each to the same refusal however the parts are cut |
| Something is kept of every row, and nobody notices | the bytes that are live are counted for a table and for one of twice as many rows, and what each more of them leaves is held to the few that the table above has |
| Header and footer leave no room for a row | each is at most a quarter of the page, so half of it is left; a row higher than that is cut, or overflows with the warning it has today |
| A typed method for each property of CSS | the typed ones are those that documents use; `declare` has the rest, checked by the same parser |
