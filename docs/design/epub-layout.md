# EPUB layout

`crates/tinker-pdf-layout/` turns a tree of boxes and a page box into pages.
It is a leaf crate: its input is a caller-built `BoxNode` tree carrying an
already-cascaded `ComputedStyle`, and its output is `Page`s of positioned
fragments. It holds no parser, no decoder, no font file and no idea what a
JPEG is. `crates/tinker-pdf/src/epub/` is its caller — it builds the tree
from XHTML and the cascade, and paints the fragments into a PDF — and
`DocumentBuilder::from_html` reaches it through the same passes.

## Scope

- **CSS 2.2's box model**: margins with §8.3.1's three collapsing cases,
  borders, padding, `box-sizing`, `width`/`height` with §10.4's and §10.7's
  min/max constraints, and `position: relative`'s §9.4.3 offset carried to
  paint rather than to flow.
- **§9's formatting contexts**: block and inline, §9.2.2's atomic inline-level
  boxes, and all nine of §9.5's float rules.
- **§3.1's replaced elements**: `Content::Replaced`, sized by §10.3.2 and
  §10.6.2 with §10.4's eleven-row constraint table, emitted as
  `ReplacedFragment`s a caller draws a picture into.
- **§17's table model**: §17.2.1's anonymous-box generation, §17.5.2.2's
  two-pass automatic width, §17.6.2.1's five-rule border conflict resolution,
  `rowspan` clamped.
- **`css-sizing-3`'s intrinsic widths**: a box that is as wide as what it holds is
  laid out twice to find how wide that is, at a measure that nothing reaches and at
  one that nothing fits, and `Builder::measured` has each box in it count, once it
  is closed, for what it holds and its own padding, border and margin, or for the
  width it states. In such a layout nothing is moved from where it starts, and no
  percentage of the width is known (`Consumed::measured`).
- **`css-flexbox-1`'s line algorithm**: grow/shrink freeze-and-redistribute,
  `order`.
- **`css-multicol-1`'s columns**, as one `Abreast` shape beside bands and flex
  lines.
- **§13.3's fragmentation**: rules A to D with the specification's own escape,
  `page-break-*`, `orphans`, `widows`, and `Options::paginate` for the flow
  that is one page however tall it comes to — EPUB RS 3.3 §8.1's one page per
  spine itemref.
- **Line breaking by UAX #14** over vendored Unicode 17.0.0, checked against
  every case of Unicode's own `LineBreakTest.txt`, line by line or, by
  `Options::line_breaking`, for a paragraph at once, and **never inside a
  typographic character unit** (`css-text-3` §5.5): UAX #29's extended
  grapheme clusters, a mark never starting one, checked against every case of
  `GraphemeBreakTest.txt`, hold every opportunity — UAX #14's under each
  `line-break` and `word-break`, `hyphens`' and `overflow-wrap`'s. Both
  algorithms and the UCD they read are `tinker-pdf-unicode`'s, a leaf below
  `tinker-pdf-layout`, which re-exports them.
- **Bounds**: every recursion and every collection has a cap in `Limits` with a
  `Refusal` that names it.

## Non-goals

Each is refused **by name**, with a typed `Warning` and a fixture that reaches
it; [features/epub.md](../features/epub.md) lists them. A layout that quietly
drops one of these looks finished, which is the whole argument for the table.

- **An arbiter.** Ruling 13: no browser, no reference implementation, no
  screenshot comparison. What replaces them is arithmetic — `epub_analytic.rs`
  sets every document in a fixed-pitch face where the line breaker is a
  division and computes every expected number in the test — and
  `epub_reftest.rs`, which compares two spellings of the same document against
  each other rather than against anything outside this repository.
- **`object-fit`, `object-position`.** A replaced box's content fills its
  content box exactly, which is what CSS says happens when the property that
  would say otherwise is absent. An author who states a `width` and a `height`
  that disagree with the picture's proportions gets a stretched picture,
  asserted rather than assumed. [ROADMAP](../ROADMAP.md) row CD-15 would
  change this.
- **A second layout pass.** `::first-line` selects part of an already
  laid-out box; honouring it means laying the box out twice. Parsed, no box,
  named. `::first-letter` needs no second pass: its letter is found while the
  box tree is built. `::first-line`'s second pass is [ROADMAP](../ROADMAP.md)
  row CD-15.
- **A tree whose depth is unbounded.** `Builder::block` recurses once per level
  of the document, so the frame of that one function is what the depth cap is
  measured in stack against — which is why its steps are methods rather than
  inline code, each saying so: the whole horizontal half of §10.3 is out of
  it, and `note_overflow` defers its refusal rather than returning it, for the
  room.

## Design

### The tree is the seam, and it carries no bytes

`BoxNode` is `{ style, content, anchor, span }`, and `Content` is `Text`,
`Children` or `Replaced(Intrinsic)`. `Intrinsic` is three `Option<f64>`s — a
width, a height, a ratio — and **nothing else**. What a picture *is* stays with
the caller and is reached through `BoxNode::anchor`, an opaque `u32` this crate
never reads and copies unchanged onto every fragment.

That is ruling 8 rather than a convenience. A `Content::Replaced(Vec<u8>)`
would have put a decoder, a container format and a media type inside a crate
whose whole claim is that it has none. The cost is real and is paid at the
facade: `epub::read::pictures` resolves and reads every `<img>` in a content
document **before** the box tree is built, because a replaced box's size is the
picture's size and the tree is built before anything is laid out.

### Three fields for an intrinsic size, not two

`css-images-3` §4 and CSS 2.2 §10.3.2 distinguish a source with an intrinsic
height and a ratio from one with an intrinsic height and no ratio, and §10.3.2
case 2 is written for exactly the first. A build deriving the ratio from the
dimensions can never reach that case. This build's only producer is a raster,
where `Intrinsic::raster` fills all three from one pair — but the cascade is
written against the general case, so the general case is what the type can
express, and an SVG with a `viewBox` and percentage dimensions is the shape
that will need it.

`Intrinsic::raster` refuses a degenerate side — zero, infinite, `NaN` — and
yields `Intrinsic::NONE` instead of a ratio of zero or of infinity, because
every one of §10.3.2's ratio cases multiplies by it and a size that is `NaN`
is a page nothing can draw.

### §10.4's table is the common path, not the exotic one

§10.4 has two algorithms. For every other box it is *"apply the rules again
with `max-width` as the width, then again with `min-width`"*. For a replaced
box **with an intrinsic ratio and both `width` and `height` auto** it is
instead a table of eleven constraint violations — and the difference is the
whole point of it: clamping the width alone leaves the height at its intrinsic
value and **stretches the picture**. `img { max-width: 100% }` is on almost
every reflowable book's stylesheet, so the table is what a real book takes.

`replaced_size` is one function and not two because §10.3.2 and §10.6.2 are
mutually recursive and the specification writes them that way. Which of the two
recurses depends on which dimension the author stated, so a `used_width` and a
`used_height` calling each other either loop or silently pick a winner. The
clamp re-derives only a width it actually moved, as §10.6.2 case 1 has it: an
intrinsic height beats a height derived through the ratio.

Fixtures in `crates/tinker-pdf-layout/src/tests.rs` hold the table row by
row — both maxima, both minima, each guard, the *h < min-height* row, and
§10.6.2 case 4's `min(w ÷ 2, 150)` — each stating its expected pair as
§10.4's own arithmetic: a 400 × 100 source under `min-height: 400px` is
1600 × 400, and the plausible wrong answer, raise the height and leave the
width alone, is 400 × 400. So the fixture holds the clause to its own words
rather than to this engine's output. The table is held in the crate that
implements it, against arithmetic: the books `tinker-pdf`'s suite opens meet
§10.4 through `max-width`, and a book's stylesheet could stop declaring the
rule.

**The two mixed rows have no arm, and that is a proof.** §10.4's
*(w < min-width) and (h > max-height)* row and its *(w > max-width) and
(h < min-height)* twin cannot change an answer. Reaching the first means
`under_w && over_h` with `over_w` and `under_h` both false, since every
earlier arm needs one of those two; the *w < min-width* row that then answers
reads `min(min-width × h ÷ w, max-height)` for its height, where
`min-width ÷ w > 1` puts the left term above `h` and `h > max-height` puts it
above the right — so the minimum **is** `max-height`, and the pair is
`(min-width, max-height)`, which is the row. The twin is the same argument with
every inequality turned round. A row that cannot change an answer is not a
guard, so neither is written; the proof sits beside the arms that remain, and
`a_minimum_on_one_axis_and_a_maximum_on_the_other_are_both_honoured` asserts
the pair §10.4 says it is.

### The picture is an inset on a record, and one fragment per picture

`BlockRecord::replaced` holds the picture as an inset from the box's own
border-box corner, not as absolute coordinates. A record is already the one
thing carried through every context a box can end up in — a float, a table
band, a flex item, a column, an atomic inline — and every one of those already
moves a record's `x`. An inset moves with the box for free; an absolute `x`
would be five more places to move it and five ways to forget.

`Page::replaced` is a third list beside `Page::boxes` and `Page::runs` because
a fragment and a picture answer different questions about the same box: a
`BoxFragment` is a border box and exists **once per page the box crosses**,
while a picture is drawn once, whole, on the page that has the room it was given,
which is an item of its own (`ItemKind::Picture`). A box cut
across a page boundary with a picture emitted per fragment is the same
photograph printed twice at two different heights. A box of one flow item is
on one page, where the two agree, so the fixture is a padded box: three items,
cut across three pages.

### A column of a table is a record that nothing is painted for

The background of a column is painted over its cells, each of which is in a band of its own,
and its image is positioned in the whole column (CSS 2.2 §17.5.1), which is as high as the
page has rows of the table. So a column with an image has a record from the first row to the
last, as a row group has one, and it goes through every cut that a record does: a page, a
column of a multi-column container, a table in another. Where its part is on the page is what
the parts of the image are told, by the number that they have of it (`flow::Ground`) and the
item that their band is. A table's header is on the page again as a page of its own, and is
handed what this one knows.

### What is higher than a page is drawn on each page that has some of it

The page cutter moves what has no room on a page to the next one, and what no page has room
for cannot be moved. `fragment::high` goes through it. Where it holds boxes of its own —
a band in a band, an inline block on a line — the page ends between the lines in them, found
by the one function that finds where a page ends in a band (`fragment::slice`), so a line is
never halved because of what it is in.

A picture, a letter and a formula are nothing but themselves, and are sliced. **A slice is
the same fragment again and a cut**, not a part of a fragment: `Page::cuts` says of an element
from where to where down the page it is drawn, and the painter writes that round what it
draws of it. The first page has the fragment on its own lists, and each after it in
`Page::repeated`, beside the header of a table that it goes on with, for the same reason:
none of it is the document's a second time, so it is painted as an artifact and no text,
link, tag or destination is looked for in it. It is charged to the layout's work budget by
what is in it, since a stated size is all that is behind the number of its slices.

### What a box holds past its height is a flow beside the column

The column is one flow whose `y` never goes backwards, and a box that is lower than its
content asks for just that: what is after the box begins above the end of what is in it.
So the column goes on from the box's edge, and the rest of the box's content is taken out
of it (`flow::Beyond`) with its items, its records and its floats. In the column it is one
item of no height, where the first thing of it is, which is what keeps it at that place
through a float, a band, a line and a relative offset, as a record keeps a picture. A box
that clips needs none of this: what is past its padding box is not drawn, so it leaves the
column for good, laid out and not painted, its text still conserved.

**It is cut by the function that cuts the column** (`fragment::span`), from the place on the
page where it begins and at the top of each page after that. It is the column's own kind of
content: its lines are kept together by `orphans` and `widows`, its tables have their header
on each page, and a break may be asked for in it. `fragment::beside` keeps how far each such
flow has come from one page to the next, and there may be one in another. A column of a
multi-column container is cut the same way, when the container is laid out
(`flow::columns`), so nothing is left of it there but what each column has.

**Nothing is taken apart to be taken out.** A child that the edge goes through goes with
the rest as a whole, since it is one box, and the room that it leaves in the box is an item
that a page may cut anywhere: there is nothing in it. A page ends before the first line of
what is past a box only where it could if the box had room for that line; where it could
not, the box goes on to the next page with it.

### The lines of a paragraph may be chosen together

A line that is filled with all it has room for leaves the next one what is left, so the loose
line of a paragraph comes of a full one before it. With `Options::line_breaking` at `Optimal`
(the facade's `Typography::line_breaking`) the lines of a paragraph are the best together, by
the method of D. E. Knuth and M. F. Plass (*Breaking Paragraphs into Lines*, Software: Practice
and Experience 11, 1981): of all the ways to break it at the places where it may be broken —
UAX #14's opportunities and the points of its words, just as a line is filled up to — the one
whose **demerits** are the least in all. For each place the least of what comes to it is kept,
from the first of them to the last (`flow::optimal`).

| Of a line | Is | Because |
| --- | --- | --- |
| Slack | what it is short of its measure | no line is wider than that: a space is never made narrower than its font has it, so a word that has no room is on the next line whichever way the lines are found |
| Stretch | half the width of each of its spaces where it is justified, and a sixteenth of an em at the least; an em where it is ragged, and two where it is centred | a gap that is half as wide again is still one between two words, and a line of one word, which has none, has less than any: it is worse than the same line with another word on it; a ragged edge is even to the eye within about an em, and a centred line has two |
| Badness | a hundred times the cube of the slack over the stretch, and from five times the stretch on 2,500 for each time | by the cube one line that is far too loose is worse than several that are a little loose, which is what makes them share it. A line that is past that is no good one, and still the worse the looser it is; but where nothing can be done about it, as before a long address, it does not drown what the other lines of its paragraph come to |
| Penalty | 50 where it ends in a hyphen that the break puts there | a broken word is worth a line that uses four fifths of its stretch |
| Demerits | the square of one more than the two together | the one has fewer lines win among those that are as even |
| Demerits after a line that ends in such a hyphen, where it does too | 3,000 more | two broken words above each other are a flaw that neither is alone |
| Demerits of the last line | 1 | it ends where the text does, and nothing stretches it |

A break that is forced ends one paragraph for this and begins another, and so does a piece that
no line has room for, which is a line by itself. Lines beside a float have their own measures:
a place is then looked at once for each height down the page that a line may begin at there. A
line that is higher than the strut, and so has another measure than it was taken to have, has
the lines from it on chosen again. How wide a box is that nothing says the width of is found
without any of this, so what it holds is as wide as it was.

**The work is as much as there is text.** From a place no more lines are looked at than its
measure has room for, and each 16 are charged to the layout's budget as one break is. Three
bounds hold that for any text: a line is looked at to 256 places, a place at 32 heights, and
the lines of a paragraph are chosen eight times. Past any of them the paragraph is broken line
by line, from the line that was to be found to its end or to the next break that is forced.

### Marks may be a little past the edges of a column

The edge of a column is where the eye sees its lines begin and end, and it sees that by where
they are dense. A line that ends in a full stop looks shorter than the one above it which ends
in a letter, though both are flush, for the stop is ink in a tenth of the line's height. With
`Options::optical_margins` (`Typography::optical_margins`) the first and the last glyph of a
line are past its edges by a part of their advance, the larger the less there is of the glyph to
make an edge (`flow::protruding`):

| Glyph | At the beginning | At the end | Because |
| --- | --- | --- | --- |
| Full stop and comma, `،` and `۔` | — | 3/4 | a dot at the foot of the line; what is left inside is the blank that a font has before one |
| Quotation marks and the apostrophe, `׳` and `״`; `‚` and `„` where they open | 1/2 | 1/2 | a small mark at one end of the line's height, but of two strokes or a hook: as far out as a stop it would be seen to hang |
| Hyphens, `־` among them | 1/2 | 1/2 | one short stroke at half the height |
| Colon, semicolon, `؛` and the middle dot | — | 1/2 | two dots at two heights |
| En dash, guillemets, ellipsis | 1/4 | 1/4 | a stroke of the hyphen's kind and up to twice as wide, two strokes that slant, and three stops of which the last is a third: each is out by about as much as a hyphen or a stop is |
| Em dash and `―` | 1/8 | 1/8 | the same length again, of twice the en dash |
| Brackets, `!` and `?`, `¡` and `¿`, `؟` | 1/8 where they open | 1/8 where they close | as high as a letter, and thin or hollow |
| Full-width stops, commas and brackets | 1/2 where they open | 1/2 where they close | that half of their em is blank |
| Letters that reach the edge with their head or their foot alone: `A` `T` `V` `W` `Y` `v` `w` `y`, `J` at the beginning, `F` `L` `P` `r` at the end, and the Greek and Cyrillic ones of the same shapes | 1/16 | 1/16 | half of the side is hollow; a font has them against their own edge already, and a sixteenth more is what closes the notch without the letter being seen to stand out |

Every other glyph is flush. The parts are sixteenths, so what a line has past an edge is the same
on every target.

**A line is broken and set as if its measure were wider by that.** So a word is on a line that
has no room for its full stop but where that is out of it, and the demerits of a line are of what
is between its edges. A justified line has both ends flush and so both past the edge; a ragged one
is flush at one side, and at the other it has its mark out where it is full; and a centred one has
the middle of what is between its edges in the middle.

**There is nothing past an edge that something is at.** What may be there is what is blank: up to
the inside of a border, the edge of a background or of a clip, a float, half of the gap to the next
column or the rule in it, the edge of a cell, of a float or of any other box with a flow of its
own, and the edge of the page (`flow::protruding::Fence`). The beginning of an indented line is no
edge, and has nothing past it. Nor has a line with words of the other direction, for which of its
glyphs are at its two ends is not known until UAX #9 has ordered it, and the painter does that. How
wide a box is that nothing says the width of is found with every glyph between the edges.

### `Options::paginate`, and why it is a local rather than a branch

EPUB RS 3.3 §8.1 makes a pre-paginated content document *"exactly one page per
spine itemref"*, and §8.1.2 makes the viewport the initial containing block,
**clipping** what falls outside it. Those are two sentences about the same box,
and a caller that expresses the second by paginating at the viewport and
dropping the pages after the first gets a third thing: content that overflows
by a hair is not clipped, it is *moved* to a page that then does not exist.
An inline picture in a viewport sized to the picture overflows by exactly the
strut's descender, CSS 2.2 §10.8.1.

So `paginate` is `false` for such a flow and `fragment::paginate` reads it as
an infinite fragmentainer, a single local. With an infinite height every
comparison in the cutter answers the way an unpaginated flow needs it to:
nothing overflows, no cut is chosen, no band is sliced, every float finishes on
the page it began on. There is one cutter and not two, so a rule added to it
cannot be added to only one of them. §13.3.1's forced break is the single place
the flag itself is read, because a forced break is a cut nothing overflowed
into and an infinite height cannot express it.

### An `<img>` that does not reach the page

The facade classifies an entry **by its magic bytes and never by its name or
its manifest `media-type`**: a `.jpg` that is a PNG is routine, and an
extension is a claim where the first bytes of a file are a fact. A JPEG called
`pic.png` and a BMP called `pic.png` are fixtures
(`a_picture_is_classified_by_its_bytes_and_never_by_its_name`,
`a_misnamed_unsupported_picture_is_named_by_the_format_it_really_is`).

An EPUB `<img>` reaches the page through EPUB 3.3 §3.2's core raster types:
JPEG and PNG pass through, and GIF and WebP are decoded. SVG is a core media
type this build places only as a *spine item*, and because it is XML with no
magic number it lands in `Unknown` — which is where it belongs, since the
classifier that will not read an extension cannot recognise one. Everything
else is a foreign resource, which a §3.2-conforming book uses only behind a
manifest fallback: what is asked for a reference that is not drawn is
`read::Resources::fallback`, one picture of the chain after another, and an
element keeps the first that reads. An `<object>` is asked for the same way, and
is an ordinary element where nothing reads (HTML §4.8.7).

**A refused `<img>` generates no box at all**, and that is HTML §4.8.4.4
deciding it rather than a shortcut: an element is *"expected to be treated as a
replaced element"* **only when the image is available**. An unavailable one is
an ordinary empty inline. The alternative — §10.3.2's 300 by 150 default — puts
a blank rectangle the size of a postcard into a paragraph for a reference that
was merely misspelled, and carrying `alt` into it would put characters on the
page that the spine's markup does not contain, one per refused image, which is
exactly the quantity `epub_conservation.rs` compares. It is asserted as a
byte-for-byte identity against the same book with an empty `<span>` in the
`<img>`'s place (`a_refused_img_generates_no_box_and_costs_no_space`).

The one case where a box **is** laid out with nothing in it is the writer
refusing bytes that already sized a box: by then every line after it is placed
and the box cannot be unmade, so the honest answer is the geometry the page
would have had, plus `ArchiveWarning::ImageNotDrawn` saying the picture is not
in it. Ruling 2 both ways: degrade, and say so.

### Registration happens before the first page begins

`DocumentBuilder::begin_page` snapshots the document's resource set, so an
`/XObject` added after that call is invisible to the page that names it — the
`Do` is written, the reader cannot resolve the name, and the photograph is
silently gone while every word on the page still sets. `epub::svg::Registry`
makes that ordering a type; `register_pictures` is the same sentence one
element along, a pass of its own before the page loop, handing back names
rather than a builder anything could add to. It registers only pictures a
laid-out page actually drew, so an `<img>` under `display: none` costs the
caller's `max_synthesised` nothing.

**Only a render can tell a missing registration from a correct page.** A
content stream naming an `/XObject` looks identical either way, which is why
every claim about a picture reaching paper in this area is measured in pixels.

## Milestones

1. **The replaced box**: `Content::Replaced`, `Intrinsic`, `ReplacedFragment`,
   §10.3.2/§10.6.2/§10.4, the `<img>` facade, `ArchiveWarning::ImageNotDrawn`.
2. **The `background-*` image family**: `background-image`,
   `background-repeat`, `background-position`, `background-size`, with linear
   and radial gradients as axial and radial shadings in the same tiling path.
3. **`list-style-*`, `counter-reset`, `counter-increment`, `counters()`**:
   a scoped counter tree, `quotes` and the four quote keywords with it.
4. **`transform` and `opacity`.**
5. **`overflow`, `clip-path`, `border-radius`, `box-shadow`, `text-shadow`**,
   each a clip or an ink the painter writes, the geometry asserted
   arithmetically and never against a recorded bitmap.
6. **`writing-mode`, `direction`, `unicode-bidi` below the run**: bidi whose
   unit is the visual line rather than the `TextRun`.
7. **`DocumentBuilder::from_html`**: the cascade, the layout engine and the
   painter reachable without an OCF container, held by the EPUB reftests so
   the two callers cannot drift.

## Risks

| Risk | Mitigation |
|---|---|
| **A wrong layout looks like a page.** Unlike a codec, where a misread bit is visible noise, a dropped constraint or a misresolved percentage sets clean text in the wrong place | Every expected number in the tests is arithmetic written beside the assertion or a number the clause fixes |
| **A blank page satisfies every count.** Text conservation, page counts and warning sets are all satisfied by a book that laid everything out and painted nothing | Colour counts on rendered pages, asserted `> 1` per page, on a real producer's book. The number is the renderer's; the claim is the painter's |
| **No oracle, by ruling 13** | Named, and **not closed**. Arithmetic fixtures, reftest pairs between two spellings of one document, and real producers' books. What they cannot reach is whether the whole page is what the author saw |
| `Builder::block`'s frame is the depth cap's unit, so any edit that inlines work into it can overflow a stack the cap was sized against | The helpers carry that reason in their own doc comments, and `a_tree_of_blocks_past_the_depth_cap_is_refused_by_name` is the fixture that finds it every time |
| A picture's bytes are read at parse time to size its box, so a book of large plates costs its pictures in memory before a page exists | The pass-through path: a JPEG is held as its own bytes and a PNG through the reader that decides between passing its `IDAT` through and decoding it. `epub_memory.rs` bounds a synthesised document against the **picture** rather than against the ZIP, which is the stronger claim |
| Scope is large enough that a partial landing is likely | Each milestone ends at a testable claim. A build that lays a property out and refuses the rest by name is a legitimate stopping point; one that draws what nothing checks is not |
