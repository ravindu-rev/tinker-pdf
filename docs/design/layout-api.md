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
- **The reftest method**, the fingerprint and the speed row (ED-44.8), and a
  table of any number of rows written as it is laid out (ED-44.7).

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

`Table` holds its rows, which a table of ten thousand need not. `TableStream`
(ED-44.7) is the same table given its rows one at a time and written as it is laid
out, onto the builder's streaming mode (ED-38.3):

- its columns are as wide as they are told to be or as its first rows make them
  (`table-layout: fixed`, CSS 2.2 §17.5.2.1), since the automatic widths need every
  row; its header, footer, caption and styles are given before the first row;
- a row is styled and laid out when it comes, as a tree of one row in the table's
  own computed style, and is the band it would be in the whole table;
- bands gather until they and `F` are higher than a page; then the break is chosen
  among them as above, the page is painted and handed to the streaming builder, and
  what was drawn is dropped;
- what is kept for the whole length is what the pages share: the faces with the
  glyphs seen, the pictures, and of the structure tree the table's own element. A
  row's elements are written with its page.

So its memory is a page of rows with the shared parts, whatever its length, which
ED-44.7 holds with a peak-memory band, and its pages are those of the `Table` with
the same rows and `table-layout: fixed`, which a pair holds.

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
6. **ED-44.7**, a table written as it is laid out, over ED-38.3's streaming builder:
   `a_streamed_table_stays_in_its_band`, 10 000 rows in the band of 1 000.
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
| Header and footer leave no room for a row | each is at most a quarter of the page, so half of it is left; a row higher than that is cut, or overflows with the warning it has today |
| A typed method for each property of CSS | the typed ones are those that documents use; `declare` has the rest, checked by the same parser |
