# Layout-preserving plain text

`TextPage::plain_text` writes a page one line per line, in reading order, and
says nothing about where on the page a line stood. This design adds the other
plain text a caller asks for (ROADMAP row FT-19): the page as a grid of
fixed-width cells, so that its columns and tables line up again when the text
is shown in a monospace face; the content stream's raw order as a named mode
of the same call; diagonal text dropped; a region cropped; the lines ended and
the pages broken as the caller asks; and the bytes written in an encoding the
caller names, with a character the encoding lacks transliterated by a
published table or replaced and counted. The grid's rules — pitch, rounding,
collisions, width — are fixed here, so that each mode's expected text is a
function of a fixture's geometry the test computes.

## Scope

- **The grid** (FT-19.2): rows from baselines, columns from origins, the pitch
  rule and the fixed pitch, the width a character takes, collisions, and the
  cap on a page's rows and columns.
- **Raw stream order** as a named mode of the same call (FT-19.2).
- **Diagonal text and the region crop** (FT-19.3).
- **Line endings and page breaks** (FT-19.4).
- **The output encodings** (FT-19.5, FT-19.7), each held to a named published
  table, and **transliteration** (FT-19.6), with its tables and their licences.
- **The command line**, `tpdf text --layout` and its flags.
- The fingerprint and the speed row (FT-19.8).

## Non-goals

- **Any change to `plain_text()`**, which the parity suite pins, or to
  `plain_text_with`. Layout text is a new call beside them.
- **Reading order.** The grid places characters where the page draws them; it
  orders nothing ruling 14 or `Page::text_in` orders, and a right-to-left line
  keeps ruling 14's logical order inside its own columns (below).
- **Rendering a monospace picture of graphics.** Rules, boxes and images are
  not drawn as characters; the grid holds text alone.
- **Encodings the Encoding Standard does not define**, and the
  standard's `replacement` and `x-user-defined`, which no text is written in.
- **Transliterating between scripts** (Cyrillic to Latin, say). The tables are
  for a character an encoding lacks, never a choice of script.

## Design

### The call

`Page::layout_text(&LayoutOptions) -> LayoutText` and
`Document::layout_text(Range<u32>, &LayoutOptions) -> LayoutText`, a range
past the last page cut to it. `LayoutText { bytes: Vec<u8>, transliterated:
usize, unencodable: usize, warnings: Vec<LayoutWarning> }`. `LayoutOptions`
derives `Clone`, `Copy`, `Debug`, `Default` and `PartialEq`, every field's
default first:

| Field | Type | Meaning |
| --- | --- | --- |
| `mode` | `LayoutMode`: `Grid`, `Raw` | the grid, or the stream's order |
| `text` | `TextOptions` | how the page's text is read, FT-17's clip among them |
| `pitch` | `Option<f64>`, `None` | a column's width in units of the page's space; `None` computes it |
| `leading` | `Option<f64>`, `None` | a row's height in units of the page's space; `None` computes it |
| `drop_diagonal` | `bool`, `false` | leave out lines turned past the tolerance |
| `line_ending` | `LineEnding`: `Lf`, `CrLf`, `Cr` | what ends each line |
| `page_break` | `PageBreak`: `FormFeed`, `None` | what follows each page |
| `encoding` | `TextEncoding`: `Utf8`, `Utf16Le`, `Utf16Be`, `SingleByte(SingleByte)`, `MultiByte(MultiByte)` | the bytes written |
| `transliterate` | `bool`, `true` | try the tables before replacing |

`TextEncoding::for_label(&str)` is `tinker_pdf_xml::encoding::lookup`, the
Encoding Standard's §4.2: the labels it maps to an encoding this design writes
give it, and `replacement` and `x-user-defined` give `None`. The grid is
`tinker-pdf-content`'s `layout_text::grid`, a function of a `TextPage` and
plain options; the facade reads the page, puts a right-to-left segment in
logical order, frames the pages and encodes them.

### The page the grid reads

`Grid` mode reads `Page::text_with(&options.text)`: ruling 14's logical
order, FT-17's options in force. `Raw` mode reads the same page with
`content_order` set — the order the content stream drew it, which
`Page::text_with` already gives — and writes each line's text on a line of
its own, in the page's line order, with no grid: today's raw stream order,
named. Every rule below is `Grid`'s.

A character is placed by its **origin** and **size** (`TextChar::origin`,
`TextChar::size`), never by its quad, so FT-17's box options move no column
([extraction-options](extraction-options.md), *The `TextChar` fields*): the
grid reads the page with the em box whatever `text.boxes` asks, since the em
box's advance is the pitch and no other box enters the layout.

### Lines on the axes, and the diagonal

A line is **on the x axis** where its baseline — from its first character's
origin to its last's, or along the first character's quad where it has one —
leans less than **5 degrees** from the page's x axis, **on the y axis** where
it leans less than 5 degrees from the y axis, and **diagonal** otherwise. The
test is on the direction `(dx, dy)` with no transcendental (ruling 4): on the
x axis where `|dy| ≤ T·|dx|`, on the y axis where `|dx| ≤ T·|dy|`, with
`T = tan 5° = 0.087488663525924`, a constant. Five degrees is past the skew a
scanned page's text layer carries and far short of a watermark set across
the page. With `drop_diagonal` a diagonal line is left out; without it, a
diagonal line is laid out on the axis it leans nearer to, as a turned scan's
skew is.

A vertical line — a vertical writing mode, or a horizontal one turned a
quarter turn — is on the y axis and is laid out, not dropped: each of its
characters takes the row its own origin falls in and the column of the line's
first origin, so a column of CJK text or a spine label stands as a column of
cells.

### The grid

Lengths are in units of the page's default user space, which are points but on a
page with a `/UserUnit`; "point" here is one of them.

- **The origin.** Column 0 is the smallest origin `x` of the characters laid
  out, and row 0 the largest baseline `y`, so a page's margins are not written
  as spaces and the grid starts at its first character either way. A region
  crop (below) reads the same rule over the characters it keeps.
- **The pitch.** A column is `p` points wide: `pitch` where the caller fixes
  it, otherwise the median of the em-box advances (the quad's length along the
  baseline) of the page's characters that are not white space on lines on the
  x axis, the lower of the two middle values for an even count, and at least
  one point. A page in one monospace face has one advance, and the pitch is it:
  Courier's 600 thousandths of an em make 6 points at 10 points, and the
  fixtures' columns are exact.
- **The leading.** A row is `q` points high: `leading` where the caller fixes
  it, otherwise the median distance between consecutive baselines of one block
  on the x axis, and where no block has two lines, 1.2 times the median size;
  at least one point. Two consecutive lines whose baselines are within half
  the larger of their sizes are on one baseline, as two cells of a table row
  are, and give no distance. The median size is read over the characters the
  pitch is read over. A caller's pitch or leading that is not a finite
  positive number is computed instead.
- **A character's cell.** On a line on the x axis, a character's column is
  `round((x − X0) / p)` and its row is its line's, `round((Y0 − y) / q)`, `(x,
  y)` the line's first baseline origin for the row and the character's own
  origin for the column; `round` is `f64::round`, which IEEE 754 pins (ruling
  4). On a line on the y axis the axes swap as above.
- **Width.** A character's text takes as many columns as UAX #11 gives its
  characters: two for East Asian Width `W` and `F`, none for a mark that rides
  on the one before (General_Category `Mn` and `Me`, and the `Format` and `ZWJ`
  classes the device already reads as riding on what precedes them), and one
  for everything else, `A` (ambiguous) included, as UAX #11 recommends outside
  an East Asian context. So consecutive ideographs an em apart, two columns
  apart at a Latin pitch of half an em, stand side by side in a monospace face
  with no space between. A character of no width rides on the character
  before it in its line, in that one's cell, wherever its own origin falls.
  The property comes from `EastAsianWidth.txt`,
  which FT-19.2 vendors into `crates/tinker-pdf-content/data/ucd` byte for
  byte the copy `crates/tinker-pdf-unicode/data/ucd` carries — the content
  tree vendors the UCD files its own algorithms read, as it does for UAX #29 —
  compiled by its `build.rs` and held to the other copy by
  `crates/tinker-pdf-shape/tests/ucd_version.rs`.
- **Collisions.** A row's characters are placed in the order of the `x`
  their columns are read from, which is the order of their columns, ties in
  the page's order; each takes its column or, where an earlier one's width covers
  it, the first column after, so no character is lost and none overlays
  another. A collision pushes only what follows it in that row. Two characters
  of one column go in the order they stand rather than the page's, because the
  page holds a right-to-left line in logical order, and a collision taken in
  that order would swap two of its glyphs.
- **Gaps** are spaces: between two characters of a row, as many as the columns
  between them, and between rows, a blank line for each empty row. Spaces
  after a row's last character are not written.
- **The cap.** At most `MAX_LAYOUT_COLUMNS`, 2^12, columns a row and
  `MAX_LAYOUT_ROWS`, 2^14, rows a page. A gap that would carry a row or a page
  past its cap is written as one space or one blank line, and the page is named
  in `LayoutWarning::Compressed { page }`; a hostile page with a glyph at
  `x = 10^9` costs one space. A `cfg(test)` count holds the grid to one
  placement a character.

### A right-to-left line in its columns

Ruling 14 binds every output that reads `Page::text`, so a grid row holds a
right-to-left line in logical order. The cells a line fills, from its first
column to its last, spaces included, are its **segment**. A segment of a line
that holds no right-to-left character is written as its cells stand. A segment
of one that does is written in the order `tinker_pdf_shape::bidi::logical_order`
gives its cells in the line's paragraph direction (`TextLine::rtl`, the
direction ruling 14 read it in) — the order whose UAX #9 drawing is the
segment as it stands — so a reader that draws the row's text shows the words
in their columns, and the segment's characters read in the order `Page::text`
reads them. A line turned a half turn is read along its own baseline, as
ruling 14 reads it: its segment's cells are taken from right to left. The
grid is the content crate's and the reordering the facade's, so
`tinker-pdf-content` keeps no edge to `tinker-pdf-shape`. A segment of a line
laid out on the y axis, which UAX #9 does not describe, and every segment of a
page read with `text.content_order`, the opt-out from ruling 14, is written as
its cells stand. Lines whose cells interleave in a row fill one segment, read
in the direction of the line of its first cell.

### A region, and the diagonal option together

A region is FT-17's clip, `TextOptions::clip`, with its rule stated once
([extraction-options](extraction-options.md), option 8): a character is kept
when the centre of its quad's enclosing rectangle is inside the rectangle,
edges included, and the grid is laid over what is kept, its origin the kept
characters'. The diagonal option then leaves out the lines it names. With
neither, the output is the whole page's grid.

### Lines and pages

Every row, blank rows included, ends with `line_ending`: `Lf` (U+000A, the
default), `CrLf` or `Cr`. Every page of the range is followed by
`page_break`: `FormFeed`, U+000C, after each page, the last included — the
convention `tpdf text` already writes, so a document's text splits back into
its pages — or nothing. A page with no text writes no row, and its break.

### Encodings

Each encoding is held to the published table its bytes come from:

| Encoding | Bytes | Table |
| --- | --- | --- |
| `Utf8` | UTF-8, no byte-order mark, which the Unicode Standard neither requires nor recommends for UTF-8 | the Unicode Standard §3.9, D92 |
| `Utf16Le`, `Utf16Be` | UTF-16 in that byte order, after the byte-order mark U+FEFF in it | the Unicode Standard §3.9, D91, and §3.10's encoding scheme with its mark, so an unlabelled file says its own order |
| `SingleByte(…)`, the Encoding Standard's 28 | §9's single-byte encoder: an ASCII code point is its byte, any other the index's pointer plus 0x80 | the vendored `crates/tinker-pdf-xml/data/encoding-indexes/index-*.txt`, the arithmetic `SingleByte::char` decodes by |
| `MultiByte(…)`: gb18030, GBK, Big5, EUC-JP, ISO-2022-JP, Shift_JIS, EUC-KR | each one's encoder in the Encoding Standard, §10 to §13: an ASCII code point is its byte, any other the bytes the encoding's arithmetic makes of its pointer | the standard's multi-byte indexes, vendored beside the single-byte ones |

`iso-8859-1`, `latin1`, `ascii` and `us-ascii` are labels of windows-1252 in
the standard, so asking for them writes windows-1252's bytes; the standard's
labels are what every reader of the same bytes decodes them by.

A multi-byte encoding's bytes are the standard's encoder's over the text with
each character it lacks replaced, as below, so ISO-2022-JP, the one encoding
whose encoder holds a state, shifts between its character sets only where the
text it writes does, and a text in it ends in ASCII.

A character an encoding lacks — no byte of a single-byte index, no pointer of
a multi-byte one — is transliterated where
`transliterate` is on (below), and otherwise, or where no table gives a
replacement every character of which encodes, written as U+003F `?`, which
every encoding here maps to itself, and counted in `unencodable`.

### Transliteration

Two published tables, both under the Unicode Licence v3 (`Unicode-3.0`), which
`deny.toml` admits, so neither waits on an owner's ruling (ruling 18):

1. **The UCD's decomposition mappings**, `UnicodeData.txt` field 5, which
   `crates/tinker-pdf-content/data/ucd` already vendors: a character's
   canonical and compatibility mappings applied until none applies, `ﬁ` to
   `fi`, `²` to `2`, `…` to `...`, `é` to `e` and U+0301.
2. **CLDR's `Latin-ASCII` transform**, vendored by FT-19.6 into
   `crates/tinker-pdf-content/data/cldr` with its licence and `THIRDPARTY.md`
   row, pinned by SHA-256 as every tree is: the letters and punctuation the
   UCD gives no decomposition — `Ł` to `L`, `Ø` to `O`, `ß` to `ss`, `“` and
   `”` to `"`, the dashes to `-`. `build.rs` compiles the rules whose source is
   one code point and that carry no context; a rule with a context, which
   chooses a case by its neighbour, is read as its context-free twin where the
   file states one and not at all where it does not.

For a character `c` the encoding lacks: its full decomposition `d` (`c`
itself where it has none) is read a character at a time — a character that
encodes is kept, a mark (`Mn`, `Me`) is dropped, any other is replaced by its
`Latin-ASCII` rule where every character of the rule's result encodes — and
the result is written where no character of `d` was left without one and the
result is not empty, and counted in `transliterated`; otherwise `c` is
unencodable. Both tables are compiled by `tinker-pdf-content`'s `build.rs`;
nothing is read at run time. A table under a licence `deny.toml` does not
admit is none of these, and FT-19.7 vendors none.

### The multi-byte indexes

The multi-byte indexes are published with the single-byte ones, under one
grant, by one upstream, so they **join the existing tree**,
`crates/tinker-pdf-xml/data/encoding-indexes`, at its pin, rather than form a
tree of their own. Ruling 18 (H-116's answer) admits data only under a licence
`deny.toml` admits, and the tree stands on reading the WHATWG grant as
BSD-3-Clause for data compiled into source, which ruling 23 (H-90) confirms
for these indexes too.

`tinker-pdf-xml`'s `build.rs` compiles each index into two arrays of sixteen
bits an entry: the code point of every pointer, and the pointers in the order
of their code points, which is what an encoder searches. The second costs a
text one binary search a character, and an index of code points beside their
pointers would weigh as much and serve no decoder. The choices the standard
makes among several pointers of one code point stay in the code that makes
them, `tinker_pdf_xml::encoding`: the first, but for Shift_JIS, which passes
over the pointers of NEC's selection of IBM's extensions, and Big5, which
passes over the Hong Kong extensions and takes the last pointer of six
characters. gb18030's characters past its index are arithmetic from its 207
ranges, and the eighteen private use characters GB18030-2005 placed are a
table of the encoder's own. Index jis0212 is EUC-JP's decoder's alone: no
encoder writes from it, and nothing is compiled from it.

### The command line

`tpdf text --layout` writes `Document::layout_text`'s bytes for the pages
listed, a wrapper with no logic of its own (ruling 11): `--raw` for the raw
mode, `--pitch <points>`, `--leading <points>`, `--no-diagonal`,
`--region <x0,y0,x1,y1>`, `--eol lf|crlf|cr`, `--no-page-break` and
`--encoding <label>`; it is refused beside `--json`, `--xml`, `--html`,
`--order`, `--tables`, `--regions` and `--math` as those refuse each other, and
says on standard error how many characters it transliterated and replaced. The
flags land with the steps that land their options (FT-19.4 and FT-19.5).

### Expected text, as a fixture's function

For a fixture of lines on the x axis in one face of advance `a` at size `s`
with `pitch` unset, `p = a·s` and `q` the median baseline step; each line at
baseline `y` with characters at origins `x_i` writes, on row
`round((Y0 − y)/q)`, character `i` at column `max(round((x_i − X0)/p), end of
the one before)`, spaces between, the row ended by the line ending, the page
followed by its break. `Raw` writes each line's `text` in content order. The
diagonal option removes the lines whose `(dx, dy)` fails the axis test; a
region removes the characters whose centres fall outside it before `X0` and
`Y0` are read. Every test computes its expected bytes this way from the
positions it drew.

## Milestones

1. **FT-19.2, the grid and the raw mode.** Exit: `layout_text.rs` (new), in
   the default and `bundled-fonts` builds: `columns_are_reproduced_with_spaces`
   (words in standard-14 Courier at known positions, two columns and a table,
   the expected grid computed in the test from each word's `x`, its baseline
   and the pitch), `a_fixed_pitch_places_columns_at_that_pitch`,
   `a_right_to_left_line_keeps_its_columns_in_logical_order`,
   `wide_characters_take_two_columns`, `a_collision_pushes_the_rest_of_its_row`
   and `raw_mode_is_the_order_the_stream_drew` (lines drawn bottom to top come
   back in that order); the `cfg(test)` count of placements; a page past both
   caps is compressed and says so.
2. **FT-19.3, diagonal text and the region.** Exit: `layout_text.rs`
   `diagonal_text_is_dropped_when_asked` (body text, a 45-degree watermark, a
   vertical line and a line turned by half the tolerance) and
   `a_region_crop_lays_out_only_the_region` (a two-column page cropped to its
   right column), each expected text computed from the fixture's geometry; with
   neither option the output is FT-19.2's.
3. **FT-19.4, framing and the command line.** Exit: `layout_text.rs`
   `line_endings_and_page_breaks_frame_the_pages`: a built three-page document
   in each style gives the bytes the test assembles from the pages' own lines,
   a form feed after each page; `tools/tpdf/src/main.rs`'s
   `text_layout_prints_the_facades_bytes`, and its option-parsing test refusing
   `--layout` beside `--json` and `--tables`.
4. **FT-19.5, encodings needing no new data.** Exit: `encode_indexes.rs` (new)
   `every_single_byte_index_encodes_as_published`: for each vendored
   `index-*.txt`, read by the test, every code point it maps encodes to its
   pointer plus 0x80, ASCII to itself, and a code point no pointer maps is
   unencodable; `layout_text.rs`'s `the_layout_text_is_written_in_each_encoding`
   holds UTF-8 and both UTF-16 forms, their marks included, to bytes the test
   builds; `--encoding` reaches the facade's label lookup.
5. **FT-19.6, transliteration.** Exit: `layout_text.rs`
   `characters_an_encoding_lacks_are_transliterated_by_the_table`: for each
   single-byte encoding, every character of a built page that a table maps and
   the encoding lacks comes out as the tables' replacement in that encoding's
   bytes, the tables and the index read by the test from the vendored files, a
   character with no replacement is `?` and counted; `cargo xtask vendor` admits
   the CLDR tree.
6. **FT-19.7, the multi-byte encodings.** Exit: `encode_indexes.rs`
   `every_multi_byte_index_encodes_as_published`: for each newly vendored index,
   read by the test, every code point the standard's encoder reaches encodes to
   the bytes the test derives from the pointer the standard's index pointer
   chooses (Big5's own rule, which skips the Hong Kong extensions and takes the
   last pointer for six code points, included) by that encoding's arithmetic,
   ISO-2022-JP's escapes included; `cargo xtask vendor` passes.
7. **FT-19.8, the fingerprint and the speed row.** Exit: `determinism.rs`
   `layout_text_is_stable_across_targets`, the layout text of a built
   multi-page document in every encoding FT-19.5 and FT-19.7 write,
   transliterated by FT-19.6's tables and not, as a grid and in the stream's
   order, entered in `xtask/src/determinism.rs`'s roster, on Linux, Windows
   and `wasm32-wasip1`. `xtask/src/bench.rs`'s
   `the_committed_baseline_agrees_with_the_tree` holds MS-04's text group's
   `layout text of 5 dense pages`, beside the `text of 5 dense pages` that
   reads the same pages' plain text.

## Risks

| Risk | Mitigation |
| --- | --- |
| A proportional page's pitch misplaces columns | The pitch is the median advance and a collision pushes rather than overlays; a caller who knows the page fixes the pitch |
| A right-to-left segment reads wrong inside a row of other text | It is written in the order `logical_order` checks forwards, as ruling 14's line is; FT-19.2 holds one |
| A hostile page's grid is enormous | The column and row caps compress a gap to one space or line and name the page |
| A transliteration reads as the page's text | `transliterated` and `unencodable` count both kinds of change, and `transliterate` turns the tables off |
| The WHATWG grant's reading changes | The single-byte tree is vendored on it already, and ruling 23 reads both trees alike |
| The CLDR rules change meaning across releases | The tree is pinned by SHA-256 and compiled at build time; a new release is a new pin, tested again |
