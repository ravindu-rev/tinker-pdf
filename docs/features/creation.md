# Creation

`DocumentBuilder` is a thin authoring layer over the [writer](writing.md):
pages, content, fonts, images, graphics state, patterns, shadings, links,
metadata and an outline. Its own methods do no layout: they place what a
caller already positioned, or the operators of a page written as text (*Pages
from text*, below). The facade composes over it: a line of text in any script
and a box of them (*Shaped text*), and a whole document from HTML. The
container formats use it: a CBZ, XPS or EPUB becomes a PDF through exactly
this API, which is why it carries what those formats needed (CID fonts,
ExtGStates, patterns, links, outlines) and nothing speculative.

## What it does

**From HTML and CSS.** The builder itself places only what a caller
positioned; `tinker_pdf::FromHtml`, implemented for
it in the facade, is the one constructor that composes. With the trait in
scope, `DocumentBuilder::from_html(markup, stylesheet, PageBox)` reads the
markup into the EPUB reader's tree — as XML, and when it is not XML by HTML's
own parser (WHATWG §13.2, `tinker_pdf_xml::html`), so tag soup makes the
document its tree is and the report says `MarkupDefect::NotXml`
(`tag_soup_makes_the_document_its_tree_is`) — applies `stylesheet` as an author
sheet **ahead of** every sheet the markup links (so the markup's own `<style>`
wins a tie, as after a `<link>` at the top of `<head>`), lays it out into
pages of the `PageBox` — a size, a margin inside it (default half an inch),
a base font size and how finely the text is set (`Typography`,
[epub](epub.md)) — and hands back a builder holding the pages, every face
the layout used registered and the `<title>` as `/Title`, so a caller can add
information or pages and `finish` as usual. It is the EPUB path with the book
taken away: `epub::lay_out_one`, the same cascade, layout and painter, which
is why `tests/html_creation.rs` holds a document made this way **pixel for
pixel** to the same markup as the one chapter of an EPUB at the same box. The
`HtmlReport` beside the builder speaks a book's `ArchiveWarning` vocabulary —
unimplemented properties counted by element, pictures not drawn, sheets that
did not resolve, characters no face covers, and an `UnusableOption` for a box,
margin or size the caller passed that could not be used and was replaced. A
document the cascade or the layout refuses at one of its caps — the caller's
own stylesheet included — is `HtmlError::{StyleRefused, LayoutRefused}`
rather than a placeholder page, because a creation call has no page count to
keep. The controls of a form are drawn as they stand ([epub](epub.md)) and are no
fields of the document. References: a `data:` URL
carries its own bytes; anything else is missing and named under `from_html`,
and asked of the caller's `epub::read::Resources` under `from_html_with`, of
which `HostResources` is the one over a host's `ResourceProvider`: it names each
reference, asks for it once and bounds what it takes ([opening](opening.md),
"What a document names outside itself"). A `<base href>` in the markup is told
to `Resources::rebase` first, for every document, so that resources held across
two are resolved from each one's own.
`from_markdown(text, stylesheet, PageBox)` is the same call for Markdown, and
`from_markdown_with` with its resources:
`tinker_pdf::markdown` translates CommonMark 0.31.2 into an XHTML document
and `from_html` lays it out, with what the translation did — raw HTML other than
a `<math>` set as text, a container past the nesting cap — first in the report as
`ArchiveWarning::Translation` ([opening](opening.md)).

**HTML in a box.** A note in a margin, an address on a letter and a table in the
space that a form leaves for one are markup too, and the page they go on is there
already. `HtmlBox::new([left, bottom, right, top])` is a box on a page, in points from
the lower left corner of the page as it is shown, whatever its `/Rotate`, its crop box
and its `/UserUnit`. `lay_out(markup, stylesheet)`, or `lay_out_with` and a caller's
`epub::read::Resources`, lays markup out in it by the passes `from_html` takes
(`epub::compose` and `Composed::write`, which are `epub::lay_out_one`), on a page as large
as the box that has no margin, and `LaidHtml::place(&mut editor, &[0, 4])` puts it on those
pages of an opened document. The box is one page, so a forced break in it does nothing,
and what is longer than it is cut at its edges.

- **What does not fit is made smaller** where `least_scale` is under 1, and no smaller
  than it says. Markup made smaller is laid out again in a box as much larger, so its
  lines are broken for the length they are; the scale is the largest of 1024 between the
  least and a whole one at which no box, line or picture reaches further past an edge than
  it does at the least (`LaidHtml::scale`). The markup's references are asked for once.
- **What does not fit is told of**: `LaidHtml::overflow` is how far what is in the box
  reaches past each of its edges, in points, and nothing exactly where nothing is cut. What
  counts is the scrollable overflow of `css-overflow-3` §2.2: each box, line and picture, as
  the clips above it cut it and the transforms move it, and no margin, shadow or outline.
- **Each element is told of with where it is**: `LaidHtml::elements` calls its caller with
  every element that is on the box's page, in the order of the markup: its name, its `id` and
  its attributes, and its border box, one for each column that it is cut into, or, for one
  that is no box itself, a rectangle for each line that it is on. They are in points from the
  lower left corner of the box, `LaidHtml::placed` is all of them as a list
  (`PlacedElement`), and `LaidHtml::on_page` says where on the page that is, so
  that a form field, say, is put where the markup left room for it.
- `rotation` turns the box about its middle, and `turned(quarters)` turns what is in it
  and leaves the box where it was, for a line that runs up a margin.
- `placement` has it over what the page draws or under it; `opacity` has it seen through
  as one thing, a transparency group of its own; and in a `layer`, which
  `DocumentEditor::add_layer` makes, it comes and goes with that, its links too.

What it writes is a form XObject, once on however many pages it is put, with the fonts and
pictures it is drawn with, and one other form that puts that in its place for all the pages
that are shown alike, as a watermark's does ([editing](editing.md), "Watermarks and
backgrounds"). A link in it is live on each page: one to a place in the markup goes to the
page it is on. Where the document's content is marked (14.7.1) the box is an artifact,
since its structure says nothing of it; elsewhere it is read as its markup on pages is,
without the markers of its lists and the shadows of its text. A box whose numbers nothing can be laid out or
drawn with is refused by the one that is wrong; and what the document's own claim does
not allow on its pages is refused by name and leaves them as they were: under PDF/A what
`ArchivalProfile` refuses of a page placed in a new document, and blending and a layer
under part 1; and under PDF/UA-1 a link, which has no place in the document's
structure. A colour of the markup that is seen through is no reason to refuse it: where
the page may hold no transparency the box is put as white paper shows it, each such
colour mixed with white by its alpha.

**HTML as a tree.** `HtmlTree::read(markup)` reads markup by the readers `from_html`
has, `HtmlTree::new()` is an empty document, and either can be changed before it is laid
out: a template that is filled in, say, with a row copied for each line of an invoice. An
element or a text is an `HtmlNode`, which is itself wherever it is put.

- `find` takes a CSS selector, one of those a style sheet has here, or a list of them, and
  gives the elements it selects in the order of the document; `find_in` those inside one,
  `by_id` the first with an `id`, and `parent` and `children` what is round a node and in it.
- `create_element` and `create_text` make a node that is in no place yet; `append`,
  `insert_before` and `insert_after` put one in its place, or move it there from another;
  `clone_node` copies one with all that is in it, and `remove` takes one out.
- `set_attribute`, `remove_attribute` and `set_text` change what a node says. They take
  characters and no markup, so a name with an `&` in it is that name.

`from_html_tree` and `HtmlBox::lay_out_tree` lay a tree out, and theirs are the pages of the
markup with the edits written in it, to the byte: what follows from where an element is, the
styles its place selects, its number in a list, the namespace of a formula's part and the way
an `auto` paragraph goes, is worked out of the tree as it then is, and texts that come to be
side by side are one text. What no markup can spell is refused by a typed `HtmlTreeError`
and changes nothing: an element inside itself or inside a text, a name with a space in it,
and a node of another tree.

**A layout made in code.** `tinker_pdf::layout_api` takes what a program has as values and
not as markup, a letter's paragraphs and a report's pictures
([design](../design/layout-api.md)). An element is made, given what is in it and how it
looks by methods that return it, and added to another, and a `Layout` is all of them.

- A `Paragraph`, or a heading of one of six levels, holds text, `Span`s, `Image`s and
  line breaks. A `Span` is a part of the text with a style of its own, or a link to a URI
  or to an element of the layout. A `Division` holds blocks, which all of these are, text
  by itself among them, and `Break::Page` ends the page. Text is characters: a `<` begins
  nothing.
- A `List` is bulleted or numbered, from any number on, with one of nine `Marker`s, and an
  `Item` of it may have a number of its own. A `Table` has rows of cells, which may be in
  `RowGroup`s, `header` rows above them and `footer` rows below, a caption, a summary and
  `Column`s of a stated width; a `Cell` is over as many columns and rows as `span` says. A
  header's cells say what their columns are and `Cell::heading` what its row is, which is
  how the structure tree has them. Items and cells hold blocks, tables and lists too.
- Pages end where CSS has them end. A table goes on to the next between two of its rows,
  with its header over them there again and its footer under them, each up to a quarter of
  the page and read once; `repeat_header(false)` and `repeat_footer(false)` have them once.
  `Style::keep_together`, `keep_with_next`, `keep_with_previous`, `break_before`,
  `break_after`, `orphans` and `widows` say more, of a row and a row group as of a block.
- `Style::float` has a box at the left or the right with what comes after it beside it, and
  `clear` a box under those. `columns` and `column_width` have what is in a box in columns,
  as high as each other or filled in turn, with a rule between them, and `span_columns` a box
  in it over all of them.
- `Align::Justify` has the lines of a text end at both edges, and `Style::hyphens` says where
  its words are broken: at soft hyphens, or with `Hyphens::Auto` where their language has it
  in a build with the `hyphenation` feature. The report counts the elements for whose
  language there is no table.
- A `Style` is declarations of CSS: a method for each that documents use, with lengths in
  points or as a `Length` of another kind, and `declare(property, value)` for any other. One
  that CSS does not have is `LayoutError::Style`, whichever element has it; one that this
  engine does not have is passed over and counted in the report. An element's `id` and
  classes are for `Layout::stylesheet`, whose rules its own style holds over.
- An `Image` is a picture file's bytes and a `Font` a font program's, and each is in the
  document once, whatever number of elements it is on. The report names a picture that
  cannot be read.
- `Layout::pages(PageBox)` lays it out into a builder, from the page's margin on with no
  other round it, and `Layout::in_box(&HtmlBox)` into a box on a page that is there.
  `pages_with` and `in_box_with` take a provider for the URLs that styles name.
- `Layout::stream_table(table, PageBox, &mut builder)` lays it out at the end of a builder
  that is there, with a table under it that is given its rows one at a time, for a table of
  any number of them. The `TableStream` borrows the builder; `HeldTableStream::new(builder)`
  has it, begun by its own `begin`, for a caller that keeps the two from one call of its own
  to the next, and gives it back when it ends (`a_stream_that_has_its_builder_writes_the_same`).
  A `TableStream` takes a `row`, `rows`, a whole `group`, or one that
  is begun and ended (`begin_group`, `end_group`), and what is `below` the table; each page
  is in the document as soon as it is full, and its rows are let go of; and `finish` makes
  the last pages and has the report. On a builder that writes as it goes (`stream_to`,
  below) what is in memory is then a few pages of rows, however many there are, and of each
  that is written a few bytes: the number of its element in the structure tree, and where
  in the file that is and each one in it.
- Such a table's pages are those of the `Table` with the same rows whose style has
  `table-layout: fixed`: its columns are as wide as `Table::columns` or its first row says,
  and where its style states no width it is, with its border, as wide as what it is in. Its
  text, links and structure are the same too, and so are the caller's own pages and other
  tables before it and after it. What a page that is done would have to know of rows to come
  is refused by name, `LayoutError::Table` with the row and a `NotStreamed`: a cell past the
  last column, a selector that counts from the last row, a table that floats. After that, a
  cap or a sink that fails (`LayoutError::Sink`), the pages that are done stay; and so they
  do where the stream is dropped.
- The builder may be one that claims PDF/A (`DocumentBuilder::archival`). Under part 1
  nothing on a page may be seen through (ISO 19005-1 6.4), so a colour that is is painted as
  white paper has it, and the report counts the elements by the property that has it.

Each element is written into the tree that markup is read into, and what is laid out is that
tree, so a layout is the document that the markup which says the same is, to the byte: its
pages, its structure tree and its report. What is nested deeper than markup is read is in
the deepest element there is, as it is of markup, and the report says so.

**Pages.** `add_page(width, height, |page| ...)` hands a `PageBuilder` to a
closure; the page's `/MediaBox` is the given size, and `set_crop_box`,
`set_bleed_box` and `set_trim_box` add the 14.11.2 boxes of what is shown, of what
is printed and of what is left once it is cut.
`set_media_box` states a media box whose corner is not at the origin,
`set_rotation` the quarter turns a page is shown at (7.7.3.3), and
`set_user_unit` how many points a unit of its space is (14.11.2), by which a page
is larger than the 14 400 units a side that Annex C.2 has as the most.
Content is emitted as operators into the page's stream in the order the
closure calls are made.

**Text.** `text(font, size, x, y, str)` sets a string in a simple font
resource, writing the string's UTF-8 bytes — right for a font whose
encoding agrees with ASCII and wrong the moment a character does not (`é`
in a `WinAnsiEncoding` font is one byte; `text` would write two), which is
what `encoded_text` is for: it takes the codes the caller chose and,
separately, the characters they stand for, so subsetting still sees what
the page drew; `glyphs(font, size, x, y,
&[Glyph])` places glyphs by index with explicit advances through a CID font,
which is how a format that addresses glyphs by index (XPS) or a layout engine
that already measured every run (EPUB) sets text; `text_pieces(size, y,
spacing, &[TextPiece])` writes several such strings, each in its own font at
its own position along one baseline, as **one** text object, moving between
them with `Td` — what a mark drawn back over its letter, and the glyph after
it, need to stay one line to a reader that ends a line where a text object
ends. A piece is `PieceText::Codes`, `PieceText::Glyphs` (written at a word
spacing of zero) or `PieceText::UnspacedCodes`: codes in
a simple font whose code 32 is a character and not a word space, such as a
`/Differences` font from 32, written at a word spacing of zero too, since
9.3.3 applies `Tw` to every single-byte code 32 whatever it draws (the EPUB
writer's overflow font). `PieceText` is not `#[non_exhaustive]`. `glyph_run`
on the builder records which glyphs a document draws, so that `set_subset_fonts`
can embed only those.

**Fonts.** `add_base_font` names one of the standard 14, its codes
`/WinAnsiEncoding`'s, or for Symbol and ZapfDingbats the font's own (Annex D.5,
D.6); `add_named_font`
declares a non-embedded face by name and encoding; `add_embedded_font`
embeds a font program as a simple font, a TrueType one over `glyf` outlines and
a Type 1 one over a CFF's; `add_cid_font` embeds a TrueType one as a
Type 0 / CIDFontType2 with `/Identity-H`, so any glyph index is addressable
(9.7.4). A CFF program — bare, or the `CFF ` table of an `OpenType/CFF`
face — goes under a CIDFontType0 instead, as 9.9 Table 126 requires, and a
CID-keyed one is written glyph by glyph as the CID its charset gives each
index, in the string, `/W` and `/ToUnicode` alike
([fonts](fonts.md)). With `set_subset_fonts(true)` an embedded TrueType face is cut to
the glyphs the document draws — `glyf`/`loca` rebuilt, composite components
followed, the 9.6.4 subset name tag written — so a line of Latin text set in
a CJK face costs kilobytes rather than the whole face. What it draws includes
what the operators a caller writes itself show — `raw`'s, a form's, a tiling
pattern's, a drawn colour glyph's procedure — read in the font their `Tf`, `q`
and `Q` leave selected ([fonts](fonts.md)).

**Shaped text.** `tinker_pdf::typeset` sets a string in any script, in one
call. A `TextFont` is a font read from its file: an OpenType face with `glyf`,
`CFF ` or `CFF2` outlines, by itself or in a WOFF, WOFF 2.0 or Type 42
container, one of a collection's faces by its index, a variable face at a
`FontInstance` (`TextFont::at`); anything else is a `TextFontError` that says
why. It is also a CJK font the document only names (`TextFont::cjk`, below).
A `TextStyle` is the fonts text is set in, the first choice first, its
size and its direction, the first strong character's unless one is given.
`SetText::set_text(&mut page, &style, x, y, text)`, implemented for the
builder, sets one line with its baseline from `(x, y)` in the page's fill
colour, and answers the `Line` it set. `TextStyle::line` makes the same line
to be measured first: its `width`, its `ascent` and `descent`, and the
characters none of the fonts has (`Line::missing`), each drawn as the first
font's `.notdef`; `Line::draw` then draws it under any text matrix, and
`Line::write` into a content stream the caller assembles.

A line is cut into runs of one script (UAX #24), one embedding level (UAX #9)
and one font — each grapheme cluster (UAX #29) in the first font that has it,
so a letter and its marks are never drawn in two — and the runs are drawn in
rule L2's order, a tab or a line separator set as a space. Where the font
changes inside a word, its letters keep the joining forms they have in the
word whole ([fonts](fonts.md), *Cursive joining*). Each font is registered the
first time a line draws in it and found again after, by its bytes, and what a
line draws in it is drawn in one of two fonts over the one program, whatever
the pages:

- **a simple font** (`DocumentBuilder::simple_text_font`), one byte a glyph,
  where every glyph of the stretch has a name a reader finds it by (9.6.5):
  over TrueType outlines, that of a character the face's `(3,1)` `cmap`
  subtable maps to it and the Adobe Glyph List names, which Latin, Greek and
  Cyrillic text, its punctuation and its ligatures are; over a `CFF ` table,
  the name its charset gives. Text `WinAnsiEncoding` has keeps its codes there
  and needs nothing more said. Any other letter takes a code of its own under
  its name in `/Differences`, the letters of an alphabet in a row, and then
  `/ToUnicode` says what every code reads as. A font holds 255 of them, a
  glyph drawn for two texts one for each;
- **a composite font** under `/Identity-H` (`DocumentBuilder::text_font`) for
  every other stretch: a script with no glyph names, a character the list does
  not have (`₽`, `ẞ`, `Ț`), a glyph no character maps to, `.notdef`, a
  CID-keyed face, and what the simple font has no code left for.

The two embed one program, cut down to the glyphs both draw
([fonts](fonts.md)), and state the face's own box, heights, angle and flags
and each advance to a thousandth of a thousandth of an em, so that a line its
face does not kern is one string. A page begun before a font was registered is
given it with the content that names it (`DocumentBuilder::draw_on`). Under an
`ArchivalProfile` of PDF/A-1, which lets a TrueType font have no
`/Differences` (ISO 19005-1 6.3.7), the simple font holds what
`WinAnsiEncoding` has.

A CJK font can be named and left to the reader, which costs a document a few
hundred bytes whatever it says. `CjkFont::new(name, &CharacterCollection)` is
one: its name, and the registry, ordering and supplement of the character
collection its glyphs are numbered in (9.7.3), which is one of the four a
reader has predefined CMaps of UTF-16 codes over (9.7.5.2) — Adobe's GB1,
CNS1, Japan1 and Korea1 — at a supplement the collection has; any other is a
`CjkFontError`. `TextFont::cjk` sets text in it, by itself or among other
fonts. There is no program to shape a run by, so each character is the glyph
the CMap gives it (`CjkFont::glyph`, none for a character of a later
supplement): a letter and its mark the letter they make where the collection
has it, a bracket in right-to-left text the other of its pair, nothing kerned
or joined. A line is as wide as the collection says (`CjkFont::advance`): an
em an ideograph, a half, a third or a quarter of one a glyph the collection
draws in that, and a Latin letter, whose width a collection leaves to the
font, what Helvetica draws it with, or Times-Roman under
`CjkFont::with_serifs`. `DocumentBuilder::cjk_font` writes the font: Type 0
under the CMap's name, over a CIDFontType0 with no program, those widths in
its `/W`, so that whatever font a reader draws with is spaced as the line was
measured, what a caller's own operators show in it included. Its codes are the
text itself, in UTF-16, and a reader finds what they read as
through the collection (9.10.2): the font says so itself, in `/ToUnicode`,
only where it draws a character the collection reads otherwise, as a no-break
space is read as a space and a radical as its ideograph, or has no glyph for.
An archival document embeds every font, so its builder refuses one
(`ArchivalRefusal::UnembeddedFont`).

The page reads as typed. A glyph's `/ToUnicode` text, and the span that states
a character whose glyphs read otherwise, are `tinker_pdf::shaping`'s
([fonts](fonts.md), *Shaped runs into a document*). A letter its face draws in
pieces, `ç` as a c and a cedilla, is drawn in a simple font as the pieces, each
reading as what it is, inside a span stating the letter. The line is then read
back as it is written, its own operators run through this engine's reader with
each code's text and width as the finished document gives them
(`DocumentBuilder::glyph_readings`), and a line that does not read as typed is
drawn inside a `/Span` whose `/ActualText` is its text (14.9.4,
`DocumentBuilder::write_stated`): `Page 5.` in a right-to-left paragraph is
drawn `.Page 5`, and nothing else on the page would say so. Lines are
horizontal, and a colour face draws its outlines; `shaping::write_run` draws a
run's colour glyphs.

**A box of text.** `SetText::set_text_box(&mut page, &style, corners,
alignment, text)` lays a text in the lines of a box, from its top, and answers
the `TextBox` it set. `TextStyle::fill` makes the same box to be measured
first — its lines, each with the bytes of the text it sets, its place, its
baseline and its width, and the `width` and `height` they come to — and
`TextBox::draw` and `TextBox::write` draw it as `Line`'s do a line.

- **Lines.** A paragraph ends at UAX #9's paragraph separators, and is broken
  into the longest lines the box holds, at UAX #14's opportunities as the
  algorithm stands; a line separator, a vertical tab and a form feed end a
  line as well, and a word wider than the box is broken between its grapheme
  clusters. The white space a line ends with hangs outside the box and is not
  measured. A line's height is what the fonts drawn on it ask for, unless
  `TextStyle::with_leading` sets the baselines a distance apart.
- **Hyphens.** A line that ends at a soft hyphen shows a hyphen there, which
  reads as the soft hyphen it stands for (14.8.2.2.3), so a reader joins the
  word again.
- **Alignment.** `Alignment` sets each line at the left, at the right, in the
  middle, or across the box: a justified line opens up by one amount at each
  of its word separators and either side of an ideograph, a kana, or a letter
  of a script written with no space between its words (`css-text-3` §6.4.5). A
  line that ends its paragraph, or where the text says, is not opened up, and
  stands at the side its paragraph starts at.
- **Overflow.** A line whose descent the box does not reach is not in it.
  `TextBox::overflow` is the byte at which the first such line starts, and
  `TextStyle::fill_from` fills another box from there, in the direction the
  paragraph has.

**Colour glyphs.** `add_colour_font(resource, name, units_per_em)` registers
a colour face, written as Type 3 fonts (9.6.4;
[design](../design/colour-fonts.md), *The PDF object*), and
`add_colour_glyph(font, &ColourGlyph)` one glyph's procedure: its advance,
its box and its drawing operators, all in the face's font units and naming
resources already registered. Each procedure is `wx 0 d0` and the glyph's
form — an isolated, non-knockout transparency group with no `/CS`, under the
document's resources as they were when the glyph was added, less the other
glyphs' forms, so the text's
alpha, blend mode and soft mask apply to the glyph as one object; a plain
form under a profile that forbids transparency; and nothing past the width
for a glyph that draws nothing. Every font is `/FontMatrix [0.001 0 0 0.001 0
0]`, which a file states exactly, and each form's `/Matrix` takes the face's
units into it, so an em of 2048 is not drawn at the six-decimal `0.000488`.
`colour_glyph_run(out, font, size, matrix, &[PlacedGlyph])` writes a run into
a stream the caller assembles, as `glyph_run` writes a composite font's: each
glyph at the caller's position by a `TJ` adjustment worked from the width
`/Widths` states, a rise as `Ts`, and each glyph's text recorded, the first
non-empty one standing. A glyph's code is given the first time a run draws it
— 0 to 31 and 33 to 255, never 32, which 9.3.3 word-spaces — and a run that
needs a code when its face's fonts are full spills into a new font,
registered then under the face's name, a full stop and the font's place
(`C0.1`), selected with `Tf` where the run reaches it. The glyph's form is
named then too, for the document — the face's name, `.g` and the glyph's id
(`C0.g12`) — in its font's `/Resources` alone, where Table 121 (9.6.5) has a
reader, this engine among them, look for a procedure's names
([design](../design/colour-fonts.md), *Where the form is named*). At `finish`
each font
gets `/CharProcs` and `/Encoding` for its codes, `/Widths` (0 at 32), a
`/FontBBox` around every glyph's box, a symbolic descriptor and a one-byte
`/ToUnicode`, so the run extracts and is found as a composite run is
(FT-06.2's Type 3 text). A run naming a glyph with no procedure, a face never
registered, no glyphs, or a size, matrix or placement that is not a number is
refused having written nothing. The procedures of a face's colour tables are
`tinker_pdf::colour_glyphs::ColourFace`'s ([fonts](fonts.md)), and
`shaping::write_run` writes a run whose `Run::colour` names one through
`colour_glyph_run`, each glyph's procedure added first.

**Variable faces.** `add_embedded_font_at` and `add_cid_font_at` take a
variable face and a `FontInstance` — a named instance by its index in
`fvar`, or `FontCoordinate`s, an axis tag and a user-scale value each — and
embed the face's static instance, which `tinker_pdf_font::instantiate`
writes ([fonts](fonts.md), *Static instances*): no variation table, the
outlines, advances and `OS/2`, `hhea` and `post` values the instance's, and
`CFF2` outlines written as a `CFF ` table. That instance is the program the
document embeds and subsets and the one `/Widths`, `/W` and `glyph_run`'s
adjustments measure, so a reader draws the instance whether or not it reads
variations. Two instances of one face are two fonts with two programs. A
face that does not vary is its own instance, and so is a bare CFF at any
user coordinates; a named instance the face does not have, and a face the
instancer refuses, register nothing and return false. The registrations
that name no instance embed a `glyf` face as it is, variations and all,
which every reader draws at its default; a face whose outlines are only in
`CFF2`, which 9.9 Table 126 gives no `/FontFile` stream for, is embedded as
its default instance, a CFF under `/FontFile3 /Subtype /OpenType`.

**Images.** `add_image(resource, &ImageData)` with five shapes: `Jpeg`
(bytes placed verbatim, never re-encoded — recompression is generational
loss the caller cannot undo), `Rgb8` and `Gray8` (raw samples, deflated by
the writer), `Compressed(CompressedImage)` — bytes already in the encoding their
dictionary declares — and `Jbig2(Jbig2Image)`, a page's segments of a JBIG2 file
and the segments it shares with others, which images that have the same ones
name as one `/JBIG2Globals` stream. `Compressed` is what makes a 200-page comic
cost a multiple of its own size rather than *w × h × 3* a page: a
non-interlaced PNG's IDAT *is* a `/FlateDecode` stream with `/Predictor 15`,
byte for byte (PDF's predictor is PNG 9.2's row filter adopted wholesale),
and the writer never re-encodes a stream that already declares a `/Filter`.
`tinker_pdf_cos::build::jpeg_shape(bytes)` reads a JPEG's dimensions and
component count from its SOF marker so the caller need not.
An image XObject has no entry that says which way up its samples are, so a
photograph held on its side is stored as it is and drawn upright:
`orient_image(resource, orientation)` says which `ImageOrientation` a registered
image is of, `PageBuilder::image` then fills its rectangle with the picture as it
is shown, and `image_matrix` hands the same `cm` operands to content written by
hand. Indexed images take a `DeviceSpace` base
only — 8.6.6.3 forbids an `/Indexed` over `/Indexed`, and this writer offers
no other space as a base. It **does** write an `/ICCBased`
space: `add_icc_color_space` registers one as an indirect object with `/N`
checked against Table 66, `set_fill_icc` and `set_stroke_icc` name it on the
page, and `ImageColorSpace::Icc` puts it on an image — so one embedded
profile serves a page's operators and its pictures alike; an image whose
`components` is not the `/N` the space was registered with is refused, since
its rows would be the wrong width. The image's
`/ColorSpace` is a reference to the space's own array, not the resource name:
Table 89 makes it a colour space, and only a content stream's `cs` looks a
name up in `/Resources` (8.6.3).

**Picture files.** `PictureFile::read(bytes)` opens one, known by its first
bytes: a JPEG, a JPEG 2000 file or bare codestream, a JBIG2 file, a PNG, a TIFF,
a JPEG XR, a GIF, a WebP or a BMP (`PictureFormat`). It has `pictures()`, one for
each directory of a TIFF that is a page and for each page of a JBIG2 file, and
one of every other; a TIFF's are among its first sixty-four directories, and
`left_out()` says how many it has past them. `picture(n)` is a `Picture`, whose `image()` is what
`add_image` takes, of the builder and of an editor, whose `size()` is its samples
across and down, and whose `shown()` says what the file does of the way up and
the resolution. Nothing of a picture is decoded before it is asked for, and it is
decoded to `MAX_DECODED_STREAM` bytes at the most, or to what `within(most)` says.

| A file | What a document holds |
| --- | --- |
| JPEG, Huffman-coded, sequential or progressive, of 8 bits a component | the file (7.4.8) |
| JPEG, arithmetic-coded, lossless (SOF3) or of 12 bits, which `/DCTDecode` does not read | its samples, of fewer than 8 bits scaled to 8 and of more to 16, each to the nearest there is |
| JPEG 2000 file (T.800 Annex I) | the file (7.4.9) |
| JPEG 2000 codestream of one unsigned component, or three | the codestream in the smallest file there is, as grey or sRGB: 7.4.9 has the filter read a file |
| JPEG 2000, any other codestream, and a JPX file with more in it than one picture | its samples |
| JBIG2 file | each page's segments, as its page 1, and beside them what the pages share (7.4.7) |
| PNG | its `IDAT` data, at every depth and of a palette too; where it is interlaced or has an alpha channel, its samples, behind the row filters of a PNG |
| TIFF of one strip | the strip, for each of the codings a filter has ([cbz](cbz.md) says which and why) |
| TIFF fax of several strips | the strips end to end, where their rows are each coded by itself; else its rows coded as one T.6 stream |
| TIFF otherwise, JPEG XR, GIF, WebP, BMP | its samples |

What is not the file's own coded bytes is written deflated, or as a fax, and
loses nothing; `passed_through()` says which of the two a picture is. The
opacity of a picture is a soft mask beside it — a PNG's alpha channel, and the
alphas a palette's `tRNS` gives its entries but where they are no more than one
range of them that nothing shows, which is a colour key (8.9.6.4) — and a JPEG
2000 file's too, since whoever draws the image passes over the one inside it
(Table 89, `/SMaskInData`). A picture that is damaged is refused, a document
that held it would say nothing of what is missing, and so is one no document
holds: a hierarchical JPEG or a lossless one other than SOF3's, one of two
components, JPEG 2000 whose
colours are multiplied by its opacity or are stated in no space that a reader of
`/JPXDecode` has to know (7.4.9), or which is written as its samples while its
file says they are of no device, sYCC for one, and a JBIG2 page with something
in it that this engine does not draw (`PictureError`). An ICC profile that a
file embeds is not carried: the image is in the device space of its components.
A JPEG 2000 file keeps the colours it states.

**Pages from pictures.** `add_image_pages(&file, &ImagePages)` adds a page for each
picture of a `PictureFile`, in the file's order: a page as large as the picture is
at its resolution, and the picture over all of it, the way up it is shown. A
picture's resolution is what its file states — each directory of a TIFF for
itself, and of a JPEG, a PNG, a JPEG 2000 file and every other format what
[filters](filters.md) says is read — and where it states none `ImagePages::dpi`,
72 unless it is said, at which a sample is a unit of the page; with
`ImagePages::stated` off every picture is of `dpi`, whatever its file says. A
picture whose rows are to be columns has a page as wide as they are many, and the
matrix that draws it turns it, its data being the file's all the same.

A page's sides are of 3 to 14 400 units (ISO 32000-1 C.2). A page with a side of
more points than that is of larger units (`set_user_unit`), of the least power of two
points that brings both sides within the limit, and is as large on paper as its
picture's resolution has it. `/UserUnit` came with PDF 1.6, so a document of an
earlier version has no such page, and one of PDF/A-1 is of an earlier version.

The page has the document's resources as a page begun then has them, but for images
and forms, of which it has the one it draws; and no page after it has that one. A
picture whose page would have a side under or over those limits is refused, as is
one a document does not hold, one that no way of writing an image makes the
document's [archival profile](pdfa.md) admit, and one with which the images come to
more than `ImagePages::most` bytes, 512 MiB unless it is said. An `ImagePagesError`
says which picture and which `ImagePagesProblem`, and nothing of the file is then in
the document. A page of another size, a picture placed on part of one, or one tagged
with what it shows, is `begin_page`, `add_image`, `orient_image` and
`PageBuilder::image`.

**CIE-based spaces.** `add_cie_color_space(resource, &CieSpace)` registers a
`/CalGray`, `/CalRGB` or `/Lab` array (ISO 32000-1 8.6.5.2–8.6.5.4) as an
indirect object: the family name and a dictionary carrying `/WhitePoint`
always and every other parameter — `/BlackPoint`, `/Gamma`, `/Matrix`,
`/Range` — only where it differs from Tables 63–65's default, as the ICC
writer leaves `/Alternate` to its default. `CieSpace::is_valid` holds the
tables: a white point with `X` and `Z` positive and `Y` exactly 1, a black
point of non-negative numbers, positive gammas, a finite matrix written column
by column as Table 64 writes it, and a `/Range` whose minimums are below its
maximums — each held as the file will state it, since a real is written to
six places, so a white `X` or a gamma under half a millionth (written `0`) or
a `/Range` pair closer than that (written as one number) is refused; anything
else registers nothing. `set_fill_cie` and
`set_stroke_cie` write `/Name cs c1 … cn sc` with the space's own operand
count, each component clamped to the space's own range — 0..1 for `/CalGray`
and `/CalRGB`, and for `/Lab` `L*` to 0..100 and `a*`, `b*` to its `/Range`,
which is what a `/Lab` colour is and why it cannot share the 0..1 clamp — and
`ImageColorSpace::Cie { resource, components }` puts the space on an image,
refused when `components` is not its count; and `ImageColorSpace::Lab`, which
needs no registration, writes an inline `/Lab` over a D50 white whose `/Range`
is `[-128, 128 − 256/2^bits]`, so an offset-binary `a*` or `b*` sample is its
own value under Table 90's default decode — the encoding the TIFF door hands
a CIE L\*a\*b\* file over in. No `ArchivalProfile` refuses one:
a CIE-based space is device-independent, and 6.2.3.3 is about device colour.
`writer_cie.rs` reads each back through this reader — the image's
`ImageSpace` is the space written — and holds what the renderer draws to the
clauses' arithmetic, computed in the test: neutral colours to IEC 61966-2-1's
transfer of `Y`, and a chromatic `/Lab` colour through the published
Bradford-adapted sRGB matrix for a D50 white.

**Spot colours.** `add_separation_color_space(resource, colorant, alternate,
&tint)` registers `[/Separation /colorant /Alternate tint]` (8.6.6.4) and
`add_device_n_color_space(resource, &colorants, alternate, &tint,
attributes)` registers `[/DeviceN [...] /Alternate tint]` (8.6.6.5), each an
indirect array with the tint transform its own object. A `/Separation` takes
any one-input function — a type 2 ramp from no ink to full strength is the
ordinary one — and a `/DeviceN` takes a `Function::Calculator`, a type 4
PostScript calculator whose program is a `Vec<CalculatorOp>` value rather than
text: the builder checks that every operator is Table 42's, that none is
reached short of operands, that an `if` leaves the stack where it found it
and an `ifelse`'s arms agree, and that the program ends with one value per
alternate component, since a reader takes the last *n* and a program leaving
another count writes outputs nobody meant. A type 0 sampled function,
`Function::Sampled` — sixteen-bit samples and 7.10.2's multilinear
interpolation — is offered too, of any number of inputs: it is how XPS writes
a gradient blended in linear light and an `nCLR` profile's `/DeviceN` tint
transform. `DeviceNAttributes`
writes Table 71's `/Colorants` from separations registered earlier.
Colorant names are unique but for `/None`, at most 32 (Annex C), and never
`/All`, which 8.6.6.5 reserves for a `/Separation`.
`set_fill_tint` and `set_stroke_tint` write `/Name cs t1 … tn scn`, and
`ImageColorSpace::Tint { resource, components }` puts such a space on an
image — refused when `components` is not the space's colorant count. Under an
`ArchivalProfile` the alternate is the device colour a reader without the ink
paints, and is refused where the destination profile would refuse it. Under
parts 2 to 4, ISO 19005-2 6.2.4.4 binds two more: a `/DeviceN` naming a spot
colour — any colorant but `/None` and `/Cyan`, `/Magenta`, `/Yellow`, `/Black`
— that its `/Colorants` does not describe is refused
(`ArchivalRefusal::UndescribedColorant`), and so is a `/Separation` for a
colorant an earlier one named with another alternate or tint transform
(`InconsistentSeparation`), compared as the written objects and remembered
across a reused resource name, because a page begun before still draws with
the first.

**The operand count comes from the space rather than from the caller.** 8.6.5.5's
`/N` says how many operands `scn` takes, so four values against a three-channel
profile lose the fourth and one value gains two zeros; a tint space takes one
tint a colorant, and a missing tint is written as zero, which is no ink. A
content stream whose arity disagrees with its own space is one every reader has
to guess about, and the guesses differ.

**Graphics.** `add_ext_gstate` (`ExtGState`: blend mode, alphas, soft mask
with `MaskKind` and `StateMask`, a group's mask carrying its backdrop and its
`/TR` transfer function), `add_form` (`FormXObject`, optionally a
`TransparencyGroup`), `add_shading` (`Shading`: axial and radial with a
`Function` of one input, and function-based, type 1, over a `/Domain` with
a calculator or sampled `Function` of two), `add_tiling_pattern` (`TilingPattern`, all three `TilingType`
values of Table 75), `add_shading_pattern` (`ShadingPattern`, `/PatternType 2`);
the page side applies them with `set_ext_gstate`, `form`,
`shading`, `set_fill_pattern` / `set_stroke_pattern`, plus `fill_rect`,
`set_fill_rgb` / `set_stroke_rgb`, `image`, and `raw(operators)` for
anything else. Each page-side call returns `false` when the named resource
was never added — a typo is a `false`, never a dangling `/Resources` entry.

**Drawing.** `PageBuilder::draw(&Path, &PathStyle)` paints lines and shapes in
a `q … Q` of their own. A `Path` (8.5.2) is made by calls that each add to it
and hand it back, so one path is as many shapes as are drawn alike; a point is
its x and its y in the space the page's content is in.

- **Lines.** `move_to`, `line_to`, `curve_to` and `close` are the operators
  `m`, `l`, `c` and `h`; `line`, `polyline`, `polygon` and `rectangle` (`re`)
  are whole subpaths, and `curve` and `quadratic` a Bézier curve, the second
  as the cubic that is the same curve.
- **Round shapes.** `circle` and `ellipse` are four curves from the right,
  anticlockwise, whose control points stand `QUARTER_ARC`, 4/3 × (√2 − 1), of
  the radius along the tangents at their ends. `arc` goes from one angle round
  by another, in degrees, clockwise where that is negative, and `sector` joins
  its two ends to the centre: equal pieces of a quarter turn at the most, each
  piece of angle θ with its control points 4/3 × tan(θ/4) along. On an ellipse
  that is no circle the angles are those of the circle it is stretched from.
- **Zigzags.** `zigzag(from, to, height)` is a whole number of waves, each as
  near four heights long as makes one, `height` to either side of its line.

A `PathStyle` is a `Stroke`, a `Fill` or both, painted by the one operator
that is both. A stroke states its width, cap, join, miter limit and dashes
each time, so a line is what it says whatever the content before it set. A
colour is red, green and blue, or `None` for the one in force, which is how a
path is painted in an ICC, tint or pattern colour; and a `Fill::even_odd`
leaves a shape inside another a hole. An opacity is `set_ext_gstate`'s. A path
with nothing in it, a style with no paint, a number that is not finite, a line
there is none of (8.4.3) and a colour an `ArchivalProfile` refuses draw
nothing and return `false`.

**Placed pages.** An `Artwork` is vector content to place: an SVG,
`Artwork::svg(bytes)`, or a page of any opened document,
`Artwork::page(&document, index)`. `add_to(&mut builder, b"Logo")` registers
it under a resource name, and `PageBuilder::image` draws it there into any
rectangle, as it draws an image of pixels. It is a form XObject (8.10), so what
it draws stays paths and text at every size. The fonts, images and everything
else it is drawn with are copied into the document, once for all the pages of
one source that share them, and a page placed under two names is one form
(`DocumentBuilder::add_placed_page`, which `add_to` calls). A page of a document
opened from a source is placed whole or not at all: where something it draws has
not come, nothing of it is written, `add_to` returns `false`, and the same call
places it once that is there (`a_placed_page_is_whole_or_is_not_there`).

- **What is placed** is the page as it is shown: within its crop box, turned as
  it is, with the appearances a viewer shows of its annotations, each where
  12.5.5 puts it, in the blend mode its `/BM` names and in the layer it is in.
  Links and fields do nothing there.
  `size()` is how large the source shows it, in points, whatever the page's
  `/UserUnit`; an SVG's is what its root element says, by its `width` and
  `height`, by one of them and the shape of its `viewBox`, or by the `viewBox`
  alone, a unit of it a CSS pixel. `report()` names what of an SVG was not drawn,
  and bytes that are no SVG, or one that cannot be read, are no `Artwork`.
- **How it looks** is not changed by where it is drawn: it starts in the
  graphics state a page starts in (8.4.1), whatever colour, line and text
  parameters are in force there. A clip, an opacity and a blend mode are, as
  for an image.
- **What it is** is for the page it is on to say. Marks that name an element of
  the source's structure (`/MCID`, 14.7.4.2) or an artifact of its page
  (14.8.2.2) are left behind, of the page and of every form it draws, so a
  figure is tagged as an image is, by drawing it inside `PageBuilder::tagged`.
  A layer it draws in is listed among the document's own, shown or hidden as
  the source's default configuration has it.
- **Which pages name it** is every page begun after it is registered, as it is of
  an image. After `DocumentBuilder::clear_placed_pages` those begun then name
  none of the ones registered before, for a document that places other pages on
  each of its own.
- **Under an archival profile** the page is read first, and one that draws
  text in a font that is not embedded, a device colour the output intent gives
  no meaning, or under part 1 transparency or optional content, is refused as
  the builder refuses those itself ([pdfa](pdfa.md)).

**A resource name may be any bytes.** Every operator that names one — `Tf`,
`Do`, `gs`, `sh`, `cs`/`CS` and the pattern `scn`/`SCN` — writes it through
the same 7.3.5 escaper the dictionary keys go through, so a delimiter, white
space, `#` or a byte outside `!`..`~` is a `#xx` escape on both sides. A font
registered under a name another font has takes it over for the pages begun
after; what each page draws stays with the font its name stood for there.

**Barcodes.** `tinker_pdf::barcode` encodes a caller's data and draws the
symbol as vector paths ([design/barcodes.md](../design/barcodes.md)).
`intelligent_mail(tracking, routing)`, `australia_post(sorting_code,
information, format)` and `japan_post(postcode, address)` return a `Symbol` —
its bars, the clear space its post asks for and the text printed with them — or
a `BarcodeError` naming the field that breaks the post's rule.
`draw(page, &symbol, x, y, &SymbolStyle)` writes one on a page as a single path
filled once, inside a `q … Q` of its own, and `extent(&symbol, &style)` answers
how much room that takes. The style is the bars' scale, the font resource and
the size of the text, which is left out where no font is named, and whether the
fill is black or the colour the page is filling with. `tpdf barcode` writes a
symbol on a page of its own size.

**Layers.** `add_layer(name, visible)` writes an optional content group
(8.11.2.1) and returns a `LayerId`; `optional(layer, |page| ...)` draws
inside `/OC /OCn BDC … EMC` (8.11.3.2) with the group in the page's
`/Properties`; `finish` writes `/OCProperties` — `/OCGs`, and a default
configuration whose `/Order` is the order the layers were added and whose
`/OFF` names the hidden ones. A layer inside a `tagged` element splits the
element's sequence around itself, so each `EMC` closes the scope it was
written for: without that, a child element's close would end the layer and
the child would draw in plain view with every byte balanced. For the same
reason the layer's closure is a scope for `open_tag`/`close_tag`, as
`tagged_with`'s is: `close_tag` inside it cannot close an element opened
outside it, and an element opened inside it and left open is closed when it
returns. A caller whose drawing is not shaped like a closure begins one with
`begin_optional(layer)` and ends it with `end_optional()`: what is drawn between
is written as a closure's is, byte for byte, and one still open when its page is
pushed is ended on it (`a_begun_layer_is_written_as_a_closures_is`,
`a_scope_ends_what_is_in_it_and_nothing_else`). A layer a page
cannot name — registered after the page was begun, or on another builder —
or one nested past `MAX_NEST_DEPTH`, is refused and its closure not run:
content drawn outside the layer it was meant for shows when the layer is
hidden. A `LayerId` carries which builder made it as well as its position,
because every builder's first layer is its zeroth and a position alone would
let another builder's first layer draw into this one's. The builder's number
is never written, so the bytes do not depend on it. Part 1 of ISO 19005 forbids optional content, and the
archival profile refuses a layer by that clause.

What several layers decide about is drawn in a membership (8.11.2.2).
`add_layer_membership(&LayerMembership)` writes one and returns a `LayerId` that
`optional` draws into as it does into a layer, inside `/OC /OMn BDC … EMC`; it is no
layer, and nothing that asks for one takes it. `LayerMembership::new(policy, layers)`
has a `LayerPolicy` over some of them, `/P`: all on, any on, any off or all off.
`LayerMembership::when(expression)` has whatever a `LayerExpression` says with
`Layer`, `Not`, `And` and `Or`, `/VE`. Where a policy says the same it is written
alone, since every reader of layers understands that. Where none does the expression
is written, and beside it the most that a policy can say without hiding from a reader
that knows no expression what the others see, which may be nothing.

`set_layer_order(&[LayerEntry])` is the list that a reader shows the layers in where it
opens the document, `/Order`: a layer with what stands under it, or a text that is none
over what stands under that. `set_radio_layers(&[Vec<LayerId>])` is the collections of
which one layer at most is on at a time, `/RBGroups`, and `lock_layer(layer)` keeps a
reader's user from turning one, `/Locked`. `add_layer_configuration` adds another way to
show the layers to `/Configs` and returns the index that `RenderOptions::layers` takes
([rendering](rendering.md)). A `NewLayerConfiguration` is its name and its creator, the
`LayerBase` that every layer is in which neither `on` nor `off` names, an order and
collections of its own or those of the way the document opens in, and what it locks.

What would not be read back as it is said is refused, and nothing is written of it: a
layer of another builder, an expression or an order nested deeper than sixteen arrays, an
operator with no operands or with more than 256, an order of more than 4080 entries, a
257th configuration, one with no name or with a layer both on and off, and two layers on
of one collection. ISO 19005-2 6.9 has every configuration have a name that no other has
and every order name every layer: under an archival profile a name that is taken is
`ArchivalRefusal::LayerConfigurationName`, and an order that leaves a layer out
`ArchivalRefusal::LayerOrder`.

**Navigation.** `link(x0, y0, x1, y1, &Target)` adds a link annotation
(12.5.6.5); `set_outline(Vec<OutlineEntry>)` writes the document outline
(12.3.3). `Target` is `Page { index, view: DestKind }`, `Named(bytes)` or
`Uri(String)`, and exactly one of `/Dest` or `/A` is written, decided by the
variant — the malformed both-at-once shape is not expressible (ruling 6,
[rulings.md](../rulings.md)). A `Target::Page` past the last page writes
*no* destination rather than a link to whichever page was last. An IRI in a
`Target::Uri` is written as the URI RFC 3987 3.1 maps it to, by
`dest::uri_of`: a character outside ASCII, and an ASCII one no URI has, as the
percent-encoded octets of its UTF-8, in a host as in a path or a query; so
`https://bücher.example/` is `https://b%C3%BCcher.example/`, and a URI is
itself.
`add_named_destination(name, index, view)` registers a name, and `finish`
writes the catalog's `/Names /Dests` tree (12.3.2.3) through the same tree
writer the editor uses; a `Target::Named` keeps the name in `/Dest` as a byte
string and reads back as `Destination::Named`, never flattened to the array
it stands for. A name unregistered at `finish`, or registered for a page
that never arrived, is dangling and refused — the link is not written, the
outline entry becomes a heading — and `dangling_destinations()` names each
one before the document is finished. An
`OutlineEntry` with `target: None` is a real shape — a part title above
three chapters — and `open` is written as the sign of `/Count` exactly as
12.3.3 spells it, only for entries that have children. Its `style` is how a
reader shows the title: a colour, written as `/C`, and italics and bold, the two
bits of `/F` (Tables 153 and 154), of which the default writes neither. An outline
that has a colour with a component outside 0 to 1 is refused whole, as one deeper
than a reader follows is.

**Metadata.** `set_info(key, value)` writes the `/Info` dictionary (14.3.3).
Its values and the outline's titles are text strings, written by
`encode_text_string` for the version the document declares
([document-model](document-model.md)): PDFDocEncoding where it carries the
text, UTF-16BE where it does not, and UTF-8 instead of UTF-16BE in a
document made with `DocumentBuilder::with_version(2, 0)` or later.

**Pages from text.** `add_content_text(text, files)` adds pages that are
written as text: the operators of a page's content (7.8.2) as they are typed,
and in comments what a page has beside them. A comment that begins with `%@` is
a directive; any other is part of the page's content, as the operators are.

```text
%@media 0 0 595 842
%@font /Body (Serif.ttf)

%@page
BT /Body 12 Tf 72 720 Td (The first page.) Tj ET

%@page
%@rotate 90
%@image /Photo (photo.jpg)
q 300 0 0 200 72 500 cm /Photo Do Q
```

| Directive | What it says |
| --- | --- |
| `%@page` | A page begins here |
| `%@media 0 0 595 842` | The media box, by two opposite corners (7.9.5) |
| `%@rotate 90` | The degrees the page is turned by when it is shown, a multiple of 90 |
| `%@font /F1 /Helvetica` | `F1` is one of the standard 14 fonts (9.6.2.2), which the document names and does not hold |
| `%@font /F2 (Serif.ttf)` | `F2` is the face in the file, embedded and shown by characters: a byte of a string is one in `WinAnsiEncoding` |
| `%@font /F3 (Serif.ttf) /Identity-H` | The face shown by its glyphs' numbers, two bytes each (9.7.5.2) |
| `%@cjk /F4 /Ryumin-Light /Japan1 6 /Serif` | A Chinese, Japanese or Korean font the document names, as `CjkFont` does: its name; its collection, `/GB1`, `/CNS1`, `/Japan1` or `/Korea1`; the collection's supplement; and `/Serif` where it has serifs. A string is the text in UTF-16, the high byte first |
| `%@image /Im1 (photo.jpg)` | `Im1` is the picture in the file |

- **Where a directive stands.** Wherever a comment can (7.2.4): on a line of its
  own, after an operator, or between two operands, and not in a string or an
  inline image's data. Its arguments are objects as content has them, on the
  rest of its line or up to another `%`. A file's name is a string of UTF-8.
  After a font's file may stand the number of a face in it, from 0, for a
  collection, and `/WinAnsiEncoding`, which is what is taken where no encoding
  is said.
- **How long it holds.** For the whole of the page it stands on, before it as
  well as after, and for every page that follows until another says it anew;
  what is said before the first `%@page` holds for all of them. One page is told
  each thing once. A text that draws something before any `%@page` begins its
  first page there, and that page has everything from the text's start. No media
  box is assumed.
- **The files.** `files` gives the bytes of a file by the name the text has for
  it, or says why it cannot, so which files a text may name is the caller's to
  decide. A font is in any container `TextFont` reads, or a Type 1 program,
  which is embedded as the CFF it makes ([fonts](fonts.md)); one that varies is
  at its default, and the glyphs of a CID-keyed one go by their CIDs. A picture
  is the first of a file that `PictureFile` reads, whatever its name.
  The document has each font and picture once, however many names a text gives
  it, and none that no page shows.
- **The names.** A text's names are its own: each stands for what the text says
  on the text's pages, over anything the document has under that name, and for
  nothing on a page added after. A name the text does not give is the
  document's: a form, a pattern, a graphics state or a layer registered before
  can be drawn with as in any other page.
- **What a page is.** What the same content gives through `PageBuilder::raw`: an
  embedded font keeps what the strings show and states their widths. The number
  of a glyph says nothing of the characters it stands for, and a page says them
  as `/Span <</ActualText (fi)>> BDC <00C5> Tj EMC` (14.9.4).
- **A slip is an error**, a `ContentTextError` that names its line and what is
  wrong there (`ContentTextProblem`): a directive there is none of, or with
  other arguments than it takes; an operator there is none of outside
  `BX … EX` (7.8.2), or with other operands; a string or an array that does not
  end; a `q`, `BT`, `BMC`, `BDC` or `BX` that is not ended on its page, and an
  end that nothing began; an inline image that is not one; a resource nobody
  gives, and more of a kind on one page than the 4096 a dictionary is read to;
  and a file that cannot be read, is no font or picture, or is a damaged one. A
  reader passes over each of these or mends it, which would be a page with
  something missing and no word of it. A font or a picture the builder refuses
  under an archival profile is refused here with the same `ArchivalRefusal`,
  which `refusals()` has too. All of it is found before anything of the text is
  in the document, which a refused text leaves as it was. The order the
  operators may come in (8.2, Figure 9) is not among what is checked.
- **From the command line**, `tpdf create a.txt b.txt --out pages.pdf` writes
  the document the builder makes of the texts, one's pages after another's. A
  file is looked for beside the text that names it, `--font-policy keep` is
  `set_subset_fonts(false)`, and a slip is printed with its text and its line,
  nothing being written then.

**Version.** `DocumentBuilder::new()` declares 1.7; `with_version(major,
minor)` declares another, fixed at construction because text is encoded for
it as it arrives; an archival profile declares its part's version instead.
Declaring 2.0 is not conforming to it: what 2.0 deprecates (`/Info` beyond
the two dates, an unembedded standard font) is still written when asked for.

**Finish.** `finish()` serialises through the writer and returns the bytes
— the same writer every edited document goes through, so a built document
gets object streams, compression and every other writer property for free.

**A document written as it is built.** `stream_to(sink, &options)` makes a
`StreamedBuilder`, whose sink is any `std::io::Write`: the pages there are go to it at
once, and each after that as it is added, with what was registered since the last. It is
used as the builder it was made of is — it derefs to one, so whatever adds pages to a
builder adds them to it — and `finish()` writes the rest and gives back the sink. What is
in memory is then what the pages share, however many there are
([design/streaming-open.md](../design/streaming-open.md), *Streaming write*).

A caller with no sink to give takes the file as it comes: after `stream_by_parts(&options)`
the builder goes on being the one there is, `take_written()` is what was written since it was
last asked, and `finish()` has the rest. The parts put together are the file a sink would
have (`streamed_documents_match`), and a refusal leaves the document as it was.

*The file is the one that `finish()` returns*, but for the numbers of its objects, the
order they are in, the page tree, which has more levels past thirty-two pages, and a page
none of whose links leads anywhere, whose `/Annots` is empty where the other has none: it
draws, reads and validates alike (`streamed_documents_match`).

*What is held to the end* is what is not finished before it: the fonts, which are cut down
to what was drawn with them; the elements of a tagged document, but for those that are
ended before it (`end_elements`, [content-and-text](content-and-text.md)); and a link to a
page that is not there yet, to a name that is not registered or of an element that comes
later, which is written once that has come (`a_link_waits_for_what_it_leads_to`). An image,
a form or a pattern is written with the page after it. Images of each page's own are taken
off the resources of the ones after it by `clear_image_resources`, as in any document.

*The options are the writer's own* — compression, its effort, the syntax, text alone,
encryption, threads — but for the version, which is the one the document is built for. One
that takes a document that is all there is refused by a `SinkRefusal` before anything is
written ([writing](writing.md), *A file written as it is made*); the file is opened and
saved with it. What a placed page brings states its filters in its own streams, where its
document has them as objects of their own.

*A sink that fails* is given nothing more: pages are taken and let go, `finish()` has the
first error, and `error()` says it before that
(`a_sink_that_fails_says_so_at_the_end`), as does the builder's own `sink_error()` to what
it is lent to: a table that is given its rows one at a time ends there. Whether an archival
document keeps its profile is asked of `archival_refusal()` once its pages are there, which
is what `finish_archival()` asks before it writes.

## API

```rust
use tinker_pdf::{DocumentBuilder, Fill, ImageData, Path, PathStyle, Stroke};

let mut b = DocumentBuilder::new();
b.add_base_font(b"F1", b"Helvetica");
b.add_embedded_font(b"F2", b"MyFace", &ttf_bytes);
b.set_subset_fonts(true);
b.add_image(b"Im0", &ImageData::Jpeg(&jpeg_bytes));

b.add_page(612.0, 792.0, |page| {
    page.text(b"F1", 12.0, 72.0, 720.0, "Hello");
    page.image(b"Im0", 72.0, 400.0, 200.0, 150.0);
    page.fill_rect(72.0, 72.0, 100.0, 20.0, 0.5);
    let share = Path::new().sector([500.0, 700.0], [40.0, 40.0], 90.0, -120.0);
    let red = Fill::of_color([0.8, 0.1, 0.1]);
    page.draw(&share, &PathStyle { fill: Some(red), stroke: Some(Stroke::of_width(0.5)) });
});

b.set_info(b"Title", "Built");
let pdf: Vec<u8> = b.finish();
```

`DocumentBuilder`, `PageBuilder`, `ImageData`, `DeviceSpace`, `CieSpace`, `ExtGState`,
`TransparencyGroup`, `FormXObject`, `Function`, `CalculatorOp`,
`DeviceNAttributes`, `LayerId`, `Shading`, `ShadingPattern`,
`TilingPattern`, `TilingType`, `Glyph`, `PlacedGlyph`, `ColourGlyph`, `BlendMode`, `MaskKind`,
`StateMask`, `Path`, `PathStyle`, `Stroke`, `Fill`, `LineCap`, `LineJoin`,
`Target`, `OutlineEntry` and `WriteOptions` are re-exported from the facade,
which has `Artwork` (`svg`, `page`, `size`, `report`, `add_to`) beside them,
and so are `FontInstance` and `FontCoordinate`, the font crate's `Instance`
and `UserCoordinate` under the names a document's caller reads them by.
The HTML half is `FromHtml` (`from_html`, `from_html_with`, `from_markdown`,
`from_markdown_with`), `PageBox`
(`new`, `with_margin`, `with_font_size`, `with_typography`;
`#[non_exhaustive]`), `Typography`, `LineBreaking`, `HtmlReport`
(`warnings`, `pages`, `layout`, `margin`, `cost`) and `HtmlError`, all on the
facade:

```rust
use tinker_pdf::{DocumentBuilder, FromHtml, PageBox};

let (mut b, report) = DocumentBuilder::from_html(
    "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><h1>Invoice</h1></body></html>",
    "h1 { font-size: 20pt }",
    PageBox::new(612.0, 792.0).with_margin(54.0),
)?;
b.set_info(b"Author", "Accounts");
let pdf = b.finish();
```

A layout made in code is `layout_api::Layout` (`new`, `title`, `language`, `style`,
`stylesheet`, `font`, `add`, `add_all`, `pages`, `pages_with`, `in_box`, `in_box_with`,
`stream_table`, `stream_table_with`), of `Paragraph`, `Division`, `List`, `Table`, `Image`
and `Break`, each a `Block`, and of `Span`, text and `Inline::line_break`, each an
`Inline`:

```rust
use tinker_pdf::layout_api::{Image, Layout, Paragraph, Row, Rule, Span, Style, Table};
use tinker_pdf::PageBox;

let total = Span::new("120.00").style(Style::new().bold());
let letter = Layout::new()
    .title("Invoice 1047")
    .language("en")
    .add(Image::new(logo).alt("House of Paper").style(Style::new().width(90.0)))
    .add(Paragraph::heading(1, "Invoice 1047"))
    .add(
        Table::new()
            .columns([240.0, 60.0])
            .header(Row::new(["What", "Price"]))
            .rows(lines.iter().map(|line| Row::new([line.what(), line.price()]))),
    )
    .add(
        Paragraph::new("To be paid: ")
            .add(total)
            .style(Style::new().padding(6.0).border(Rule::solid(0.5))),
    );
let (builder, report) = letter.pages(PageBox::new(595.0, 842.0))?;
let pdf = builder.finish();
```

A table that is given its rows one at a time is a `TableStream` (`row`, `rows`, `group`,
`begin_group`, `end_group`, `below`, `finish`), and why one cannot be a `NotStreamed`:

```rust
use tinker_pdf::layout_api::{Layout, Paragraph, Row, Table};
use tinker_pdf::{DocumentBuilder, PageBox, WriteOptions};

let file = std::fs::File::create("entries.pdf")?;
let mut document = DocumentBuilder::new().stream_to(file, &WriteOptions::default())?;
let mut table = Layout::new()
    .title("Every entry")
    .add(Paragraph::heading(1, "Every entry"))
    .stream_table(
        Table::new().header(Row::new(["When", "What", "How much"])),
        PageBox::new(595.0, 842.0),
        &mut document,
    )?;
for entry in entries {
    table.row(Row::new([entry.when(), entry.what(), entry.sum()]))?;
}
let report = table.finish()?;
document.finish()?;
```

HTML in a box is `HtmlBox` (`new`, `turned`, `lay_out`, `lay_out_with`, `lay_out_tree`,
`lay_out_tree_with`; its settings are its fields), `LaidHtml` (`scale`, `overflow`, `elements`, `placed`, `on_page`, `report`, `place`),
`LaidElement` (`name`, `id`, `attribute`, `rects`) and `HtmlBoxError`:

```rust
use tinker_pdf::{Document, HtmlBox, WriteOptions};

let document = Document::open(std::fs::read("letter.pdf")?)?;
let mut editor = document.editor();
let mut note = HtmlBox::new([36.0, 36.0, 236.0, 96.0]);
note.least_scale = 0.5;
note.lay_out("<p>Paid on <b>9 March</b>.</p>", "body { margin: 0 }")?
    .place(&mut editor, &[0])?;
std::fs::write("paid.pdf", editor.save(&WriteOptions::default()))?;
```

Markup as a tree is `HtmlTree` (`new`, `read`, `root`, `body`, `by_id`, `find`, `find_in`,
`name`, `text`, `attribute`, `parent`, `children`, `create_element`, `create_text`,
`clone_node`, `append`, `insert_before`, `insert_after`, `remove`, `set_attribute`,
`remove_attribute`, `set_text`), `HtmlNode` and `HtmlTreeError`, and `FromHtml` lays one out
on pages (`from_html_tree`, `from_html_tree_with`):

```rust
use tinker_pdf::{DocumentBuilder, FromHtml, HtmlTree, PageBox};

let mut letter = HtmlTree::read(std::fs::read("letter.html")?);
for name in letter.find(".customer")? {
    letter.set_text(name, "Marsh & Co")?;
}
let (made, _) = DocumentBuilder::from_html_tree(&letter, "", PageBox::new(595.0, 842.0))?;
std::fs::write("letter.pdf", made.finish())?;
```

Text in a font of the caller's is `tinker_pdf::typeset`: `TextFont` (`new`,
`at`, `name`, `ascent`, `descent`, `line_gap`, `covers`) and `TextFontError`,
`TextStyle` (`new`, `or`, `with_direction`, `with_leading`, `line`, `fill`,
`fill_from`), `Line` (`text`, `width`, `ascent`, `descent`, `missing`, `draw`,
`write`), `TextBox` (`lines`, `overflow`, `width`, `height`, `missing`,
`draw`, `write`), `BoxLine` (`line`, `range`, `x`, `baseline`, `width`),
`BaseDirection` and the trait `SetText` (`set_text`, `set_text_box`):

```rust
use tinker_pdf::typeset::{SetText, TextFont, TextStyle};
use tinker_pdf::{Alignment, DocumentBuilder};

let latin = TextFont::new(std::fs::read("NotoSerif-Regular.ttf")?)?;
let arabic = TextFont::new(std::fs::read("NotoNaskhArabic-Regular.ttf")?)?;
let style = TextStyle::new(&latin, 14.0).or(&arabic);

let mut b = DocumentBuilder::new();
let mut page = b.begin_page(595.0, 842.0);
b.set_text(&mut page, &style, 72.0, 760.0, "Peace, سلام");
let title = style.line("Set against the right margin");
title.draw(&mut b, &mut page, [1.0, 0.0, 0.0, 1.0, 523.0 - title.width(), 730.0]);
b.push_page(page);

// A text in as many pages' boxes as it takes.
let style = TextStyle::new(&latin, 11.0).with_leading(15.0);
let mut from = Some(0);
while let Some(at) = from {
    let filled = style.fill_from(&text, at, 451.0, 698.0, Alignment::Justify);
    if filled.lines().is_empty() {
        break;
    }
    let mut page = b.begin_page(595.0, 842.0);
    filled.draw(&mut b, &mut page, [1.0, 0.0, 0.0, 1.0, 72.0, 770.0]);
    b.push_page(page);
    from = filled.overflow();
}
let pdf = b.finish();
```

Pages written as text, with the files they name beside them:

```rust
use tinker_pdf::DocumentBuilder;

let mut b = DocumentBuilder::new();
let text = std::fs::read("letters/first.txt")?;
let pages = b.add_content_text(&text, |file| std::fs::read(Path::new("letters").join(file)))?;
let pdf = b.finish();
```

A long document, written to a file as it is built:

```rust
use tinker_pdf::{DocumentBuilder, WriteOptions};

let mut b = DocumentBuilder::new();
b.add_embedded_font(b"F", b"MyFace", &ttf_bytes);
let options = WriteOptions { compress: true, ..WriteOptions::default() };
let file = std::io::BufWriter::new(std::fs::File::create("ledger.pdf")?);
let mut b = b.stream_to(file, &options)?;
for row in ledger {
    b.add_page(612.0, 792.0, |page| page.text(b"F", 12.0, 72.0, 720.0, &row));
}
b.finish()?;
```

A logo and a page of another document, placed:

```rust
use tinker_pdf::{Artwork, Document, DocumentBuilder};

let logo = Artwork::svg(&std::fs::read("logo.svg")?).ok_or("no SVG")?;
let report = Document::open(std::fs::read("report.pdf")?)?;
let first = Artwork::page(&report, 0).ok_or("no such page")?;

let mut b = DocumentBuilder::new();
logo.add_to(&mut b, b"Logo");
first.add_to(&mut b, b"First");
b.add_page(595.0, 842.0, |page| {
    let (width, height) = logo.size();
    page.image(b"Logo", 72.0, 760.0, width, height);
    page.image(b"First", 72.0, 100.0, 451.0, 600.0);
});
let pdf = b.finish();
```

`ImageData` and `Target` are `#[non_exhaustive]`: the next shape is an
addition, not a break.

**`ImageData::Compressed` is constructible from outside the workspace**:
`CompressedImage`, `ImageColorSpace`, `ImageFilter`, `SoftMask` and
`CcittParams` are re-exported. The fifth is the one a grep over the writer's
own names does not find: `ImageFilter::CcittFax` carries 7.4.6's parameters
as the *filters* crate's struct rather than a second spelling of `/K`, so
without it that variant could be neither built nor matched on. The doctest
on the re-export names all five through the facade and nothing else, so
deleting any one of them fails `cargo test --doc`.

**`ImageFilter::Jpx` places a JPEG 2000 file as `/JPXDecode`** — a whole file
is what 7.4.9 has the filter read, so a caller with a bare codestream takes it
through `PictureFile`, which puts it into one — and it is the one filter whose
image dictionary carries **no `/BitsPerComponent` and no `/ColorSpace`**: Table 89
makes both optional for it alone, the file states both, and a
`/ColorSpace` would override a JP2's own `colr` box. The two
`CompressedImage` fields are still filled in and checked — as a description
of what a decode produces — and are not written; a colour-key mask with it is
refused, having no stated depth to be ranges over. `ImageFilter` is not
`#[non_exhaustive]`.

**The archival profile.** `DocumentBuilder::archival` takes an ISO 19005
profile and turns this whole surface into one that says no: the standard 14,
transparency under part 1, a device colour the output intent cannot reproduce
and an `/Info` entry part 4 has no room for are all refused where the caller
asks for them, and the finished document carries an output intent, a
byte-deterministic XMP packet and the header version its part requires.
[features/pdfa.md](pdfa.md) is the whole of it.

**PDF 2.0's page-level output intents.** In a document made with
`DocumentBuilder::with_version(2, 0)`, `PageBuilder::output_intent(NewOutputIntent)`
gives a page its own `/OutputIntents` entry — `/S`, the required
`/OutputConditionIdentifier`, `/OutputCondition`, `/RegistryName`, `/Info` and
an ICC `/DestOutputProfile` whose `/N` comes from the `DeviceSpace` declared
beside it — and pages naming one profile share one stream. Three calls say what
PDF 2.0 adds: `by_reference(ProfileReference)` that the profile is not in the document
and which it is, `mixing(MixingHints)` how solid the inks are, in which order they are
printed and how their dots grow, each `DotGain` a curve that is written as a sampled
function, and `spectrum(ink, data)` the file that measures an ink, written once however
many pages have it (`what_an_output_intent_says_of_inks_and_of_a_profile_elsewhere_reads_back`).
It returns `false`
below 2.0, under an archival profile (which writes the catalog's intent and
judges every device colour against that one), for an empty `/S`,
identifier or profile, and for hints or a reference that cannot be written: solidities
without the printing order that Table 73 of ISO 32000-1 asks for, a number outside 0 to 1,
an ink without a name or named twice (`an_output_intent_is_refused_for_what_it_says_of_inks`).
`Page::output_intents` reads it back
([document-model](document-model.md)).

**Associated files** (ISO 32000-2 14.13). `DocumentBuilder::associate_file`,
`PageBuilder::associate_file` and `Tag::associated_file` take a
`NewAssociatedFile` — filename, MIME type, `FileRelationship`, optional
description, bytes — and write it into the holder's `/AF`: an embedded file
stream with `/Subtype` and `/Params` (`/Size`, MD5 `/CheckSum`), under an
indirect file specification carrying `/F`, `/UF`, `/Desc`, `/EF` and
`/AFRelationship`. They are written in a document declaring 2.0, or under
ISO 19005-3, which carried them on 1.7 first — a part 3 document carrying one
validates with no finding (`a_part_3_document_carries_an_associated_file_and_validates`).
Other parts record `ArchivalRefusal::AssociatedFile`. A structure element
holding nothing but an associated file is kept, as one holding any other
property is.

Five more holders, each from the Arlington model's list.
`PageBuilder::associate_file_with_link(index, file)` gives the page's
`index`th accepted link its `/AF`; `DocumentBuilder::add_form_with_files`
is `add_form` with an `/AF` on the form, refusing the whole registration
when a file cannot be written, since a form without the files asked for is
not the form asked for; `DocumentBuilder::add_image_with_files` is `add_image`
with one on the image, and refuses in the same way
(`an_image_is_refused_with_a_file_it_cannot_have`);
`DocumentBuilder::associate_file_with_structure`
puts one on the structure tree root, which is written only with the tree — a
document that tags nothing has no root, and writing one would claim a
structure (`/MarkInfo /Marked true` comes with it) the document does not
have. `PageBuilder::with_associated_files(files, draw)` draws a
marked-content sequence associated with files: `/AF /AFn BDC … EMC` with a
direct `<< /MCAF [...] >>` under `/Properties /AFn`, the shape of the
errata's 14.13.5 EXAMPLE (Table 409a), nesting with structure elements and
layers as `optional` does — the two share one writer, byte for byte —
and writing nothing for a closure that drew nothing;
`begin_associated_files(files)` and `end_associated_files()` are the same without
a closure. Where the document may
not carry associated files, or a file is refused, the closure still draws,
outside any `/AF` sequence, and the call answers `false`
(`the_new_holders_are_refused_where_an_associated_file_cannot_be_written`).

## Refused by name

| What | How it shows | Why | See |
| --- | --- | --- | --- |
| A raster coded as anything but deflate | `Rgb8` and `Gray8` are deflated, and so are the samples of a picture file that no filter reads; a fax's rows alone are coded as a fax | the builder is given samples and no word of whether they may lose any, or are black and white and would be smaller as JBIG2: `write::save`'s image policy is where a caller says so, over the document this one makes ([writing](writing.md)) | [filters](filters.md) |
| A `Target::Uri` with nothing in it, or with a character no IRI has: a control character, a noncharacter, U+FFFD | `link` and `set_outline` return `false` | it stands for no URI (RFC 3987 2.2), and an unwritable target writes nothing rather than a plausible-and-wrong action | [document-model](document-model.md) |
| Layout on the builder's own methods | none — positions are the caller's | [epub](epub.md)'s layout engine is a *consumer* of this API, and `FromHtml` and `layout_api` are where a caller reaches it: in the facade, because ruling 8 keeps the layout engine out of `tinker-pdf-cos` | — |
| A table given its rows one at a time, for what a page that is done would have to know of those to come | `LayoutError::Table` with the row it is of and a `NotStreamed`, from the call that lays that row out or from `finish` | a row is let go of with its page; a `Table`, which holds its rows, has all of it, and what is refused is by what the table and its styles say and not by how many rows a page has | [design/layout-api.md](../design/layout-api.md) |
| A cascade or layout cap spent | `HtmlError::{StyleRefused, LayoutRefused}` | a book keeps the page as a placeholder; a creation call has no page count to keep, so it is refused by which half refused it | [epub](epub.md) |
| A barcode symbology other than Intelligent Mail, Australia Post's and Japan Post's | there is no encoder of its name, and `tpdf barcode` names the ones there are | each is held to its specification's own worked examples, and waits for that specification | [design/barcodes.md](../design/barcodes.md), [ROADMAP](../ROADMAP.md) ED-49 |
| Everything an `ArchivalProfile` forbids | the call returns `false` and pushes a typed `ArchivalRefusal` naming its clause; `finish_archival` returns `Err` for what only a finished document can be judged on | a builder that emitted what the validator rejects would make the validator the last line of defence rather than the second | [pdfa](pdfa.md) |
| A streamed document in object streams, linearized, or with anything else that takes all of it | `SinkRefusal`, from `stream_to`, before anything is written | see [writing](writing.md) | [design/streaming-open.md](../design/streaming-open.md) |

## Verified

- `crates/tinker-pdf/tests/streaming_write.rs` builds documents of every kind a page can
  be of whole, into a sink from their start, and into one from their middle, compressed,
  sealed and on threads: fonts of each kind, images that share segments, links back,
  forward and nowhere, layers, files and output intents, a tagged document whose elements
  go on from page to page and one whose elements are ended, an archival one, placed pages
  and a page tree of several levels (`streamed_documents_match`).
  `crates/tinker-pdf-cos/src/build/stream.rs`'s own tests
  count the objects the builder holds as each of some thousands of pages ends
  (`a_page_leaves_the_builder_as_it_is_added`), and
  `crates/tinker-pdf/tests/streaming_write_memory.rs` the bytes that are live while five
  thousand are written against a thousand (`a_page_that_is_written_leaves_a_few_bytes`);
  `crates/tinker-pdf/tests/peak_memory.rs` holds the peak of a process that writes ten
  thousand pages so to that of one that writes a thousand
  ([verification](../verification.md), *Peak memory, a process a case*).
- `crates/tinker-pdf-cos/src/build.rs` carries its unit tests beside the
  code; `crates/tinker-pdf/tests/writer_graphics.rs` and
  `writer_navigation.rs` exercise ExtGStates, patterns, shadings, forms,
  links and outlines through the facade and read the result back through
  the [document model](document-model.md).
- `crates/tinker-pdf/tests/builder_text.rs` sets text through
  `tinker_pdf::typeset` and reads the pages back: every text the shaping
  crate's committed fixtures are shaped with — the text-rendering tests' each
  at the instance it names, and the Devanagari, New Tai Lue, Tifinagh and Urdu
  of its other faces — extracts as typed in logical order
  (`shaped_text_extracts_in_logical_order`), in the default and
  `bundled-fonts` builds; a line of two directions reads as typed in a
  paragraph of either, where its glyphs alone would not; a line is drawn as
  wide as it is measured; a cluster is set in the first font that has it, and
  the characters none has are named; a word whose letters are in two fonts is
  joined across them (`a_word_set_in_two_fonts_is_joined_across_them`); a
  paragraph and a line of odd letters in
  each of the Latin, Greek and Cyrillic alphabets, and all three together, are
  one simple font each, read as typed, draw pixel for pixel what a composite
  font over the same face draws and make the smaller document
  (`simple_fonts_for_small_alphabets`), where a character with no name, more
  letters than a font has codes and a CID-keyed face are set in a composite
  one over the same embedded program; lines in one font on several pages embed
  it once, cut down; text belongs to the element open on a tagged page; a
  font is read from each of its containers and refused by name; and what
  cannot be drawn draws nothing. A box's lines, their places under each
  alignment and its overflow at every width and height are held to the test's
  own count of a face whose every character is one width
  (`text_boxes_align_and_report_overflow`); right-to-left, Japanese, Thai and
  Korean lines, a word divided at its soft hyphens, every character that ends
  a line and a text that flows from box to box each have a test of their own;
  and one box's document is fingerprinted on every target
  (`determinism.rs`'s `a_filled_text_box_is_the_same_bytes_on_every_target`).
  Japanese, Chinese and Korean set in a font
  the document only names read as typed with no `/ToUnicode` in it
  (`cjk_with_a_predefined_cmap`), as do a no-break space, a radical, a
  character the font has no glyph for and an ideograph past U+FFFF, and such a
  line measures as its collection says and is mixed with an embedded face's.
  An archival document's Greek is in a composite font under PDF/A-1 and a
  simple one under PDF/A-2
  (`archival_text_is_set_in_the_font_its_part_allows`). `build.rs`'s unit tests
  hold `text_font`, `draw_on`, `glyph_readings`, `write_stated` and the
  descriptor's figures, and `build/text.rs`'s the simple font: which code and
  which name each character takes, what is refused whole, the ranges its
  `/ToUnicode` is written in, and where a run moves its pen; `build/cjk.rs`'s
  hold the named font to its collection: the supplements it can have, which
  characters each holds, the widths its glyphs are drawn in, and when it says
  what its codes read as.
- `crates/tinker-pdf/tests/build_text.rs` makes the documents of
  `testdata/content-text/`, and the same pages through the builder's own calls,
  and holds each to its twin pixel for pixel and word for word
  (`annotated_text_renders_as_its_builder_twin`): lines, shapes and clips, a
  page that is turned and one whose corner is not at the origin, embedded faces
  by characters and by glyph numbers, a standard font, a font of each CJK
  collection, and a picture of each format.
  `crates/tinker-pdf-cos/tests/build_text.rs` holds a text to the bytes its twin
  makes, each directive to the pages it holds for, a font or a picture with
  several names to one object, a text's names to its own pages, every slip to
  its line and its words, and a refused text to leaving nothing behind.
- `crates/tinker-pdf-cos/tests/drawing_helpers.rs` reads the operators of the
  page each helper is drawn on and holds them to the shape's points worked out
  in closed form (`each_helper_draws_its_geometry`), holds every arc's curves
  to the circle point by point and to the way round it was asked for, and
  holds the paint and the line's operators to the style, and what cannot be
  drawn to nothing at all.
- `crates/tinker-pdf/tests/placed_vectors.rs` places an SVG with a gradient, a
  clip, a group and text, and pages with transparency, content left open,
  structure, a hidden layer and annotations, each upright and at every turn, on
  new pages and on the pages of an opened document, and holds each pixel for
  pixel to the source's own page at that size
  (`a_placed_svg_renders_as_the_opened_svg`,
  `placed_pages_render_as_their_source`); and holds what an SVG's root says of
  its size, that what pages share is written once, that the graphics state in
  force is no part of how one looks, and what an archival profile refuses.
  `build/placed.rs`'s unit tests hold that every way a page has of drawing in a
  device colour, with transparency or in a layer is found, and `on_page.rs`'s
  which annotations are shown and where.
- `crates/tinker-pdf-cos/tests/iri_links.rs` writes targets with characters
  outside ASCII in their hosts, paths and queries through every writer of a
  `/URI` action — the builder's links and outline and the editor's — and reads
  each back as the URI worked out by hand
  (`non_ascii_targets_write_the_rfc_3987_mapping`), and holds what is no IRI to
  be written by none.
- `crates/tinker-pdf/tests/writer_layers.rs` reads every written layer back
  through `Document::layers()` with its name and default, renders a hidden
  layer unpainted until the editor shows it, renders an element in a hidden
  layer inside a visible element hidden while its parent's pieces are not,
  reads nested tagged and optional content in structure order with nothing
  orphaned, and holds a layered level A document to the PDF/A validator;
  `build.rs`'s `layer_tests` pin the split sequences byte for byte.
- `crates/tinker-pdf/tests/layer_authoring.rs` says one thing of four layers to a builder
  and to an editor — memberships by every policy and by expressions, an order, a
  collection, a lock and three other configurations — and holds the files of both, written
  anew and as an update, to one text of what is in them, to the facade's readers and to the
  strict validator (`layer_structures_re_read_as_written`). It draws what is in each
  membership under every state of the layers and compares that with the clause worked out by
  the test, reads back an order and expressions that are as long and as deep as may be, and
  opens a document in the configuration chosen for it. `layers.rs`'s tests in
  `tinker-pdf-cos` hold the policy beside an expression to never hiding what the expression
  shows, over random ones.
- `crates/tinker-pdf/tests/writer_tints.rs` renders `/Separation` and
  `/DeviceN` fills, strokes and images and holds every sampled pixel to the
  tint transform's own arithmetic — `c0 + t (c1 − c0)` for a ramp, the
  program's formula for a calculator — through `round(v × 255)`, exactly,
  with the strict validator clean, and holds the archival refusals — the
  alternate the output intent cannot reproduce, and ISO 19005-2 6.2.4.4's
  undescribed spot colour and disagreeing `/Separation`, each admitted once
  the document says what it should; `build.rs`'s `tint_tests` hold the
  arrays, the type 4 stream, each calculator refusal, `/All` in a `/DeviceN`
  and an ICC image whose count is not the space's `/N`.
- `crates/tinker-pdf/tests/writer_names.rs` holds each name-taking operator
  to one awkward name — a space, a `#`, a `/` and a byte past 0x7F: the
  stream carries the escaped token, the resource dictionary the name's own
  bytes, and the page draws what the same document draws under a plain name.
- `crates/tinker-pdf/tests/html_creation.rs` holds `from_html` **by the EPUB
  reftests**, two ways: a document made from markup and a stylesheet renders
  pixel for pixel to the EPUB whose chapter is the same markup with the sheet
  linked first, at two page boxes and over two pages; and pairs from
  `epub_reftest.rs` — the `margin`, `padding` and `border` shorthands
  against their longhands, `1.5em` against `24px`, `50%` against `120px`, an
  implied row group, `display: block`, a collapsed margin pair and padding
  against border — are laid out through `from_html` and read back out of the
  finished PDF line by line, each with the mismatch reference that must not
  agree. Beside them: the caller's sheet ahead of the document's and
  `!important` beating it, the page box and margin, an unusable box and margin
  named, a cascade cap refused as `StyleRefused` — the markup's element count,
  and the caller's own sheet past its rule or byte cap — and a provider
  answering a `<link>`. `hostile_input.rs` runs `from_html` over its damaged
  markup.
- `crates/tinker-pdf/tests/html_in_a_box.rs` puts markup on a page and holds
  the page to the same markup laid out by itself, at the box's size, drawn there
  through a matrix worked out in the test
  (`placed_html_renders_as_its_own_layout`): pixel for pixel upright, and turned, by
  quarters, made smaller, seen through, under the page's own drawing and in a layer
  turned on and off; on a page turned each way with a crop box and a unit of its
  own; the scale of lines counted out to fit, and what is as small as it may be; what
  is past the edge; a link's rectangle, corners and target on each page; what is
  written once; each setting refused; and PDF/A and PDF/UA claims kept or refused. How
  far each of a dozen styles is past an edge is worked out by hand
  (`overflow_is_reported_exactly`), and so is where each element of a page is, a line, a
  link round a picture, a row, a column and a transform among them
  (`each_element_is_told_of_where_it_is`); and in a box made smaller and turned each
  element's colour is found on the page in the rectangle that is told of it.
- **HTML as a tree** — each kind of edit, to markup that XML's reader reads and to the
  same that only HTML's does, gives the bytes of the markup with the edit written in it,
  in a box and on pages (`dom_edits_lay_out_as_the_edited_html`), and a tree that is not
  changed those of its markup. An element made in every kind of place is what HTML's own
  parser makes there, a picture's and a formula's parts among them (`html_tree.rs`'s unit
  tests); selectors find what they select, inside an element too; and each edit that no
  markup could spell is refused and changes nothing.
- `crates/tinker-pdf/tests/layout_api.rs` holds a **layout made in code** to markup written
  as its author would write it, with its rules in a sheet: the two finished documents are
  the same bytes, on pages and in a box, with the same report
  (`blocks_equal_their_html`, `lists_and_tables_equal_their_html`,
  `pagination_equals_its_html`, `floats_and_columns_equal_their_html`,
  `justified_and_hyphenated_text_equals_its_html`,
  `what_a_layout_is_set_in_equals_its_html`), and one that says something else is not.
  Beside them: where each element of a layout is, each cell of a table, what is beside
  a box at a side and in columns, and the words of a justified line and of one that is
  broken, worked out by hand in points; a table's header and footer on each of three
  pages, to the pixel what they are on the first and the last, in what they are drawn in,
  and in the text and the structure tree once; each declaration that CSS does not have
  refused wherever it is, and one that this engine does not have counted; one picture on
  five elements in the document once; and divisions nested three thousand deep with none of
  their text lost. A report of twenty pages with all of these in it is its markup's
  document too, its bytes and the pixels of a chapter of it are fingerprinted on every
  target (`determinism.rs`'s `a_layout_made_in_code_is_the_same_on_every_target`), and the
  benchmark set lays it out.
- The same suite holds a **table given its rows one at a time** to the `Table` that has them
  all: the pixels of each page, its text, its links and the structure tree
  (`a_table_given_its_rows_one_at_a_time_is_the_whole_one`). The tests beside the code
  (`layout_api/stream/tests.rs`) do so with its parts ended after each row, after some and
  never, over headers, footers, captions, spans, keeps, breaks, borders of both kinds, text
  from the right, pictures, links, selectors and counters, rows higher than a page, PDF/A,
  and tables put together at random; and each reason to refuse one is given for the same row
  however the parts end. What is live of a table is counted against one of twice as many
  rows (`a_streamed_table_stays_in_its_band`), and the peak of a process that writes ten
  thousand is held to that of one that writes a thousand ([verification](../verification.md),
  *Peak memory, a process a case*).
- `crates/tinker-pdf/tests/barcodes.rs` draws each symbology's symbol at
  several scales, with its text above, below and left out, and reads the page
  back: one path filled once in black, its rectangles the symbol's bars at that
  scale, the extent their box with the clear space and the line of text round
  them, and the text the symbol's own, on its baseline from the first bar on.
  Beside it: the page's own colour taken only where it is asked for and left as
  it was, and nothing drawn for a place or a size no drawing has. The encoders
  are held to their posts' published examples in `tinker-pdf-barcode`.
- `crates/tinker-pdf/tests/png_passthrough.rs` asserts a PNG's IDAT reaches
  the page untouched and decodes identically.
- `crates/tinker-pdf/tests/colour_fonts.rs` writes colour glyphs and reads
  them back: three rectangles' procedures as one run extract their text —
  a ligature's two letters among it — at the placed positions and paint
  their colours there; the font is clean to the strict validator and is the
  object the design settles, field by field, a plain form under a part 1
  profile; three hundred glyphs in one run spill into a second font and
  round-trip in order; a glyph that draws nothing is its width alone, the
  first text a glyph is drawn with stands, a rise is drawn and read off the
  baseline, and every refusal writes nothing. Through `shaping::write_run`, a
  synthetic face's COLR version 0 glyph paints each layer in the colour the
  test composites from either palette over the layers below, its foreground
  layer in whatever colour the text is shown in, the plain glyph beside it in
  the text's colour, its text extracting; a glyph drawn twice is one form and
  one alpha state; and under a part 1 profile a translucent layer is drawn as
  the outline and named.
- `crates/tinker-pdf-cos/tests/page_operations.rs` covers embedded and
  subset fonts: subsetting is asserted by glyph count
  (`the_glyphs_that_were_drawn_survive_subsetting`), by the 9.6.4 tag
  (`a_subset_font_name_carries_its_tag`), by `/Length1` describing the
  subset rather than the original, and by the same document subsetting to
  the same bytes.
- `crates/tinker-pdf-cos/tests/variable_embedding.rs` registers the font
  crate's two committed variable faces at every named instance, the default
  and user coordinates no instance names, as simple and composite fonts,
  subset and whole, and reads each document back: the embedded program is
  `/FontFile2` or `/FontFile3 /OpenType` as its outlines say, the instance
  itself where nothing is cut, with no variation table and no `CFF2`; every
  glyph drawn has the instance's outline, `/Widths` and `/W` its advances
  and a composite font's codes the glyph indices, and a glyph run placed by
  those advances writes no adjustment. Beside them: the CFF2 face embedded
  at its default by the registrations that name no instance, the `glyf`
  face embedded as it is by them, its own `prep` in a subset; two instances
  of one face as two programs; a static face and a bare CFF their own
  instances, byte for byte the documents that name none; a named instance
  past a face's, a face cut short and bytes that are no font registering
  nothing; and one document written twice to the same bytes.
- Determinism byte-hashes pin builder output: a synthesised PDF, a
  synthesised fixed document and a synthesised book hash as *bytes*
  ([determinism](determinism.md)), so object numbering, key order and
  stream framing cannot drift silently.
- Every built document is held to the strict validator through the
  container-format suites (`cbz_validated.rs`, `xps_validated.rs`,
  `epub_validated.rs`), since those
  formats produce their PDFs through this API.
