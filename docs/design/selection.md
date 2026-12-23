# Selection

A viewer selects text by a drag: two points, the text between them in the
order it is read, highlighted as one box a line, and copied. This design fixes
that over `Page::text`'s model (ROADMAP row FT-23): a point hit-tested to the
nearest character, the characters between two hits in reading order, the ends
snapped out to a character, a UAX #29 word or a line, one quad per run of a
line contiguous along its baseline — so a turned line gets turned quads and a
right-to-left run inside a left-to-right line a quad of its own — and the
selection or a rectangle copied as text. Every rule reads the `TextPage` it is
handed, so a selection agrees with the search and the extraction that read the
same page.

## Scope

- **The frame** points and rectangles are given in, and the carriage from a
  picture of the page into it.
- **The hit test**: the distance, its ties, a point beside every line, and a
  page with no text.
- **The range** between two hits, its order across lines and blocks, and the
  three snaps (FT-23.2).
- **The quads**, one per run contiguous along a line's baseline, vertical
  lines included (FT-23.2).
- **Copy**, of a selection and of a rectangle, and how lines and blocks are
  joined (FT-23.3).
- **The API** on `TextPage` and the facade, the fingerprint and the speed row
  (FT-23.3, FT-23.4).

## Non-goals

- **Another reading order.** A selection runs in the order of the `TextPage`
  it is handed: `Page::text`'s, which is the content stream's order of blocks
  with ruling 14's order inside each line. An inferred order is FT-30's
  `InferredOrder`, not a `TextPage`, and a stated one is the structure view's.
- **A caret, and the half of a character a point falls in.** A selection's
  ends are whole characters; placing a caret between two characters is a
  viewer's editing concern, not text extraction's.
- **Selecting across pages.** A selection is one page's; a viewer selecting
  over a page break selects on each page.
- **Images, annotations and form fields.** A selection holds text.
- **Rejoining hyphens or folding text in a copy.** A copy is the characters
  the page draws; `plain_text_with` and the search's folds are the calls that
  change text.

## Design

### The frame

Points and rectangles are in **default user space**, in its units, `y` upward,
with `/Rotate` not applied: the space every `Quad` of a `TextPage` is in
(`serialize.rs`'s model) and the space the writers report, so a selection's
quads come back in the space of the points that made them and need no second
carriage. A caller holding a point on a picture of the page — a render at
`resolution` pixels an inch, or word boxes in their frame — carries it back with
`Page::view_to_user(x, y, resolution)` (new): the inverse of
`tinker_pdf_render::page_view_transform(crop_box, rotation, scale)`, the
transform `Page::render` and `Page::word_boxes` place a page with, at the scale
`resolution / 72` times the page's `/UserUnit` and with `Page::render`'s clamp
for an enormous page. Its twin `Page::user_to_view` carries a quad's corners
out. So a rectangle drawn on a turned page's picture is carried back through the
turn before it is asked of the text, which is FT-23.3's case.

### The hit test

`TextPage::hit(point) -> Option<TextPosition>` answers the character whose quad
is nearest the point:

- **The distance** from a point to a character is the Euclidean distance to its
  quad as a convex quadrilateral: zero inside it or on its edge, otherwise the
  least distance to its four edges. Squared distances are compared, so no
  square root is taken; the quad is the one the page reports, the em box by
  default and FT-17's box where a box option asked for one.
- **Ties** — two quads at one distance, as a point inside two kerned glyphs'
  overlap is — go to the character whose quad's centre (`Quad::bounds`' centre)
  is nearer, and then to the one earlier in reading order. So the answer is
  one character on every target.
- **A point beside every line** — in a margin, between columns, past the end
  of the text — hits the nearest character however far it is: a drag that
  starts in the margin left of a line selects from that line's first
  character, which is what a reader dragging there means. A point so far
  that every squared distance overflows is a tie among them all, and hits the
  first character in reading order.
- **A page with no character** answers `None`, and so does a point with a
  coordinate that is not a number.
- `TextPosition { block, line, char }` indexes `blocks()`, the block's
  `lines` and the line's `chars`, so a position is valid exactly for the page
  that answered it.

### The range, and its order

The characters between two positions are every character from the earlier to
the later, both included, in **reading order**: blocks in the page's order,
lines in their block's order, and each line's characters in the line's order —
logical order for a page read through `Page::text` (ruling 14). The earlier of
two positions is the one whose `(block, line, char)` is smaller, so the order
in which the two points were given changes nothing. A selection from one block
into a later one holds every block between them whole, wherever on the page
those blocks stand: the order is the text's, so a copy reads as that text
reads.

### The snaps

`Snap::Character`, the default, leaves the ends where the hits fell.
`Snap::Word` moves the earlier end back and the later end on to the edges of
the UAX #29 segment holding each — a segment of `word_boundaries` over the
line's text, mapped to characters as `TextLine::words` maps them, so a word,
a run of spaces or a mark of punctuation is each one unit — a character whose
text a segment edge falls inside counting whole. `Snap::Line` moves them to
their lines' first and last characters. A snap never crosses a line.

### The quads

For each line holding selected characters, the selected characters are put in
order **along the line**: by where each character's quad's centre falls on the
line's progression, the direction from its first character's origin to its
last's, or, for a line of one character, its quad's lower edge from `ll` to
`lr`. Characters consecutive in that order with no unselected character of the
line between them are a **run**, and each run's quad is `oriented_union` of its
characters' quads (`words.rs`), the smallest quad whose sides run along and
across the first quad's baseline — which boxes a word on a turned line today.
So:

- a line turned at 30, 90 or 135 degrees gets quads turned with it;
- a line wholly selected is one run and one quad, whatever its directions;
- a selection that ends inside a right-to-left run of a left-to-right line
  covers, along the line, the part of the left-to-right text before the run
  and the part of the run read first, which stand apart, and gets a quad for
  each — the visual runs the reader sees highlighted;
- a vertical line's progression runs down its column, and its runs are boxed in
  the frame of its first quad, which for an upright column is the page's own.

The quads are listed line by line in reading order, and within a line in order
along it.

### Copy

- **A selection's text** is each of its lines' selected characters' texts in
  the line's order — logical order (ruling 14) — and the lines joined with one
  line feed, U+000A, between each and the next, with none after the last. That
  is how `plain_text` joins lines, each followed by a line feed, so a selection
  of a whole page copies `plain_text()` less its last line feed: no blank line
  is added between blocks, because the page's text has none either.
- **A rectangle's text** is the characters inside the rectangle by the
  rectangle rule [extraction-options](extraction-options.md) states once
  (option 8) — the centre of a character's quad's enclosing rectangle inside it,
  edges included, and nothing inside a rectangle with a coordinate that is not a
  number — which is the rule `tables.rs` puts a character in a cell by and
  FT-19.3's region crop reads, so every reader of a rectangle agrees. They are
  taken in reading order and joined as a selection's are, a line holding none
  of them contributing nothing.

### The API

In `tinker-pdf-content`'s `select.rs`, on `TextPage`:

```rust
pub enum Snap { Character, Word, Line }          // Default: Character
pub struct TextPosition { pub block: usize, pub line: usize, pub char: usize }
pub struct Selection {
    pub start: TextPosition,                      // the earlier end, after the snap
    pub end: TextPosition,                        // the later end, after the snap
    pub quads: Vec<SelectionQuad>,                // in reading order
}
pub struct SelectionQuad { pub block: usize, pub line: usize, pub quad: Quad }

impl TextPage {
    pub fn hit(&self, point: (f64, f64)) -> Option<TextPosition>;
    pub fn select(&self, from: (f64, f64), to: (f64, f64), snap: Snap) -> Option<Selection>;
    pub fn select_between(&self, from: TextPosition, to: TextPosition, snap: Snap) -> Option<Selection>;
    pub fn selection_text(&self, selection: &Selection) -> String;
    pub fn rectangle_text(&self, rect: (f64, f64, f64, f64)) -> String;
}
```

`select_between` answers `None` for a position the page does not hold. Every
type is public and the facade re-exports them beside `TextPage`, with
`Page::view_to_user` and `Page::user_to_view`. The content crate reads only the
page, so it stays free of render types; the frame's carriage is the facade's.

### Cost and determinism

A hit test reads every character once, a selection every selected character a
constant number of times and each line's selected characters once more to sort
them along it, so a corner-to-corner selection of a page is linear in its
characters but for that sort. Every comparison is of numbers the page holds,
with ties broken by order, so the answers are the same on every target, which
FT-23.3's fingerprint holds.

## Milestones

1. **FT-23.2, selection between two points.** Exit: `selection.rs` (new)
   `a_selection_on_a_rotated_line_is_the_union_of_its_glyph_boxes` (lines at 30,
   90 and 135 degrees), `a_selection_across_a_right_to_left_run_gives_one_quad_per_visual_run`,
   `word_and_line_snapping_extend_to_their_unit`,
   `a_selection_across_lines_and_blocks_follows_reading_order` and
   `a_point_beside_every_line_hits_the_nearest_character` (a margin point, a
   point between columns, ties inside two overlapping quads), each expected
   quad computed in the test from the glyph boxes `Page::text` reports; in the
   default and `bundled-fonts` builds.
2. **FT-23.3, copy and the frame.** Exit: `selection.rs`
   `copy_returns_the_selected_text_in_logical_order` (a right-to-left line, a
   rotated line, a selection over two blocks, a whole page against
   `plain_text()`) and `a_rectangle_copies_the_characters_whose_centres_it_holds`
   (a rectangle cutting a word, and one drawn on the picture of a page with
   `/Rotate 90` and carried back through `Page::view_to_user`), in both builds;
   `determinism.rs` `selection_is_stable_across_targets`, entered in
   `xtask/src/determinism.rs`'s roster, on Linux, Windows and `wasm32-wasip1`.
3. **FT-23.4, the speed row.** `select and copy 100 pages' prebuilt text` in
   MS-04's text group: on each of 100 dense pages' prebuilt text, a selection
   from one corner of the text to the other, and its copy. Exit:
   `xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree` holds
   it in the bench file and `baseline.json`.

## Risks

| Risk | Mitigation |
| --- | --- |
| A selection from a column into the next runs through a sidebar the content stream drew between them | The order is the page's text's, stated, and copy reads what extraction reads; an inferred order is FT-30's, opt-in |
| A point far from any text selects something | It selects the nearest character, which is what a drag from a margin means; a caller that wants a hit only near text compares the distance itself |
| Quads of a mixed-direction line break where the reader does not expect | A run is what is contiguous along the baseline, the visual run a reader sees; FT-23.2 holds a selection ending inside a right-to-left run |
| A rectangle on a turned page selects the wrong text | Points and rectangles are in user space, and `Page::view_to_user` is the render's own transform inverted; FT-23.3 holds a `/Rotate 90` page |
| Two readers of a rectangle disagree | One rule, stated in [extraction-options](extraction-options.md) and cited here, by the clip, the region crop and the table reader |
