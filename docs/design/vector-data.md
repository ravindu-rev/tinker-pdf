# Vector graphics as data

A page's paths are drawn and never handed out: the renderer fills them, the
SVG writer writes them, and the table inference keeps the few that are rules.
This design hands them out as data (ROADMAP row FT-26): one **path item** for
each fill, stroke and clip the page records, with its segments and every paint
and line parameter recorded with it, the clips in force and the forms, groups,
soft masks and marked-content scopes around it; and a rule that clusters
items into **drawings**. Every field is read from the display list's
transcript (`tinker-pdf-content`'s `record.rs`), so an item equals, field by
field, the event or events it was made from.

## Scope

- **The item** (FT-26.2): its kind, segments, paints, line state, alphas,
  blend mode and fill rule, and its clip and group context.
- **The space** items are reported in, and how a width or a dash recorded in
  user space travels with its CTM.
- **A fill and a stroke of one path**, as one item or two.
- **A page the display list does not retain**, and the cap on what one page's
  items may hold.
- **Annotations** and **Type 3 glyphs**.
- **The clustering rule** (FT-26.3), its padding, its exceptions and its
  pairing.
- The fingerprint and the speed row (FT-26.3, FT-26.4).

## Non-goals

- **Shadings, images and glyph outlines as paths.** A shading painted by `sh`
  draws no path, an image is FT-28's and FT-29's, and a glyph of a font with
  an outline is text; none is an item. A Type 3 glyph's procedure paints paths,
  which are items, marked as a glyph's (below).
- **Vector blocks in the structured-text model**, which are FT-18's
  ([structured-text](structured-text.md)) and are made from the same paths:
  they can be rebuilt on these items.
- **Colour converted for the item.** An item reports the colour as the
  transcript holds it, as light and as ink; converting it is the renderer's.
- **Geometry evaluated.** Segments are reported as recorded: no flattening, no
  stroke outline, no clip intersection of the path itself.

## Design

### Where the items come from

`Page::vector_data(&VectorOptions) -> VectorPage` and
`DisplayList::vector_data(&VectorOptions)`. A **device** fed by replaying the
list's recorded calls (`tinker_pdf_content::replay`) makes the items; it
answers the interpreter's questions as the list's recorder answered them,
`tinker_pdf_render::DisplayRecorder`'s admission, so it is handed exactly the
recorded calls. A list that is not retained (`DisplayList::is_retained`, a
page past `MAX_DISPLAY_LIST_BYTES`) is interpreted directly into the same
device with the same answers, as `DisplayList::to_svg` interprets one, so the
two give the same items, which FT-26.2 holds.

Because the recorder accepts transparency groups as the renderer does, the
interpreter resets the alphas and the blend mode inside an accepted group
(11.6.6; `Answers::groups`): an item reports its **own** alphas and blend
mode, the ones in force for it inside its group, and the group reports the
ones at its `Do` (below). The two are never multiplied into one.

### The space

Segments are in **default user space**, `y` up, `/Rotate` not applied — the
space the interpreter runs the display list in (it records at the identity)
and the space `Page::text`'s quads and the writers report. The interpreter has
already carried each segment through the CTM, so a segment is where the page
draws it.

A **width or a dash** is recorded in the user space of the paint (8.4.3.2,
8.4.3.6), so the item reports `line_width`, `dashes`, `dash_phase` and
`miter_limit` as recorded, with the **CTM at the paint**, `ctm: [f64; 6]`, so a
consumer carries them to the page exactly. `PathItem::page_width()` is that
carriage for the common case, `|line_width| · √|det CTM|` — exact where the
CTM scales both axes alike, the mean of the two scales where it does not,
which is the reading `observe.rs` makes of a rule's width — and says so.

### The item

```rust
pub struct PathItem {
    pub kind: ItemKind,                 // Fill, Stroke, FillStroke, Clip
    pub segments: Vec<PathSegment>,     // default user space, as recorded
    pub even_odd: bool,                 // 8.5.3.3, for a fill or a clip
    pub fill: Option<Paint>,            // a fill's paint
    pub stroke: Option<Paint>,          // a stroke's paint
    pub line: Option<LineState>,        // a stroke's: width, cap, join, miter limit, dashes, phase
    pub ctm: [f64; 6],
    pub blend: BlendMode,
    pub soft_masked: bool,
    pub soft_mask: Option<usize>,       // the scope of the mask in force, where one is
    pub clips: Vec<usize>,              // the clip items in force, first applied first
    pub scopes: Vec<usize>,             // the enclosing scopes, outermost first
    pub glyph: bool,                    // painted by a Type 3 glyph's procedure
    pub bbox: Option<(f64, f64, f64, f64)>,    // the points' box, a stroke grown by half its page width
    pub visible: Option<(f64, f64, f64, f64)>, // `bbox` cut to the clips' boxes; None where nothing shows
}
pub struct Paint {
    pub light: [u8; 3],                 // GraphicsState::fill_color or stroke_color
    pub wide: [u16; 3],                 // fill_wide or stroke_wide
    pub ink: Option<[u8; 4]>,           // fill_ink or stroke_ink: the colour's own DeviceCMYK components
    pub family: ColorFamily,
    pub space: Option<Vec<u8>>,         // the colour space's resource name, where named
    pub pattern: Option<Vec<u8>>,       // the pattern's resource name, where one is selected
    pub alpha: f64,                     // ca for a fill, CA for a stroke
}
```

Every field is a copy of one the event's `GraphicsState` holds, read under its
own name, so FT-26.2's test compares them one by one with the events (`Event`
and `GraphicsState` derive no `PartialEq`).

- **A fill and a stroke of one path are one item.** A `FillPath` event followed
  at once by a `StrokePath` whose segments are the same, number for number, is
  one item of kind `FillStroke` with both paints: it is what `B`, `B*`, `b` and
  `b*` paint (8.5.3.1), and a fill and a stroke of one path written in a row
  draw the same picture. Every other fill and stroke is an item of its own.
- **A clip is an item** of kind `Clip`, with its segments and its rule and no
  paint, one for each `W` or `W*` and for each form's `/BBox`, which arrives as
  a clip path (8.10.2).

### Clip context

The device keeps the clip items in force as the clip stack a render keeps:
each `ClipPath` event appends its item, `SaveState` saves the list's length,
`RestoreState` cuts it back, and a form's or a glyph procedure's bracket saves
and restores it as the interpreter's own `q` stack does; an annotation's
appearance starts in none, whatever the page's content leaves. An item's `clips` is
that list when it is painted — the clips that bound it, in the order applied —
so a consumer intersects them in that order. `visible` cuts `bbox` to each
clip's box (its points' box), which is the item's box on the page wherever
the clip is a rectangle and an outer bound where it is not; an item whose
`visible` is empty is not on the page, and is kept with `visible: None`.

### Group context

`VectorPage::scopes` is a table of the scopes the page opened, in the order
opened; an item's `scopes` are the indices of those open when it was painted,
outermost first:

| Scope | From | Carries |
| --- | --- | --- |
| `Form { id, name }` | `BeginForm` … `EndForm`, entered | the form's identity and resource name |
| `Group { isolated, knockout, space, fill_alpha, stroke_alpha, blend, soft_masked }` | `BeginGroup` … `EndGroup`, accepted | the group's attributes, and the alphas and blend mode at its `Do`, which apply to its result |
| `SoftMask { kind, backdrop }` | `BeginSoftMask` … `EndSoftMask` | an item inside it draws the mask, not the page |
| `Marked { tag, mcid, stream, visible, layer }` | `BeginMarkedContent` … `EndMarkedContent` | the scope's tag, its `/MCID` and stream, and its own visibility and hidden layer (8.11.3.2) |
| `Type3 { font }` | `BeginType3Glyph` … `EndType3Glyph` | the font a glyph's procedure belongs to |
| `Annotation { index }` | the annotation part of the list | its `/Annots` position (below) |

The **soft mask in force** at a paint is the `SoftMask` scope a `gs` installed
and no `/SMask /None` (`ClearSoftMask`) or `Q` has since removed, kept on the
same stack as the clips; `soft_mask` names it and `soft_masked` is the state's
flag. An item in a hidden layer is kept and its `Marked` scope says it is
hidden; it takes no part in clustering.

### Type 3 glyphs and annotations

A fill or stroke painted between `BeginText` and `EndText` is a Type 3 glyph's
procedure's, since a page's own content paints no path inside a text object
(8.2 allows no path operator there); the item is kept, flagged `glyph`, under a `Type3` scope where the
procedure ran in its font's resources, and takes no part in clustering — a
glyph is text, whatever draws it.

Annotations are left out by default, `VectorOptions::annotations: false`: an
annotation is the annotation model's (`Page::annotation_list`), and its
appearance is a drawing of its own. Asked for, the annotations a render naming
no usage draws (`RenderOptions::annotations`, 12.5.3) are read after the
content, each item under an `Annotation { index }` scope, as a render draws
them.

### The cap

What one page's items may hold is capped as `SvgOptions::max_bytes` caps SVG:
`VectorOptions::max_bytes`, `MAX_VECTOR_BYTES` (64 MiB, the display list's own
budget) by default and never more. An item costs a fixed 256 bytes, 56 a
segment, eight a dash and a clip and a scope it names, and the bytes of its
paints' names; a scope a fixed 64 and its names' bytes — the same on every
target, so a page is cut at the same item everywhere, and the lists an item
names and the scopes a page opens, which grow with what the page does, are
inside the cap. A page
whose items pass the cap keeps the items up to the last that fits, in the
order painted, and says so, `VectorWarning::Truncated { kept, painted }`: a
page not retained is interpreted with no recording budget, so nothing else
bounds what it hands out. Drawings are clustered over what was kept.
`bounds_ledger.rs` holds the cap to its row.

### Clustering into drawings

Items are clustered into **drawings**: the paths a reader sees as one figure.

- **Who takes part**: every item but clips, glyphs' items, items in a hidden
  layer and items with no `visible` box.
- **The padding** is **3 points** on every side of an item's `visible` box. A
  figure's parts — a dash, an arrowhead off its shaft, a leader and its
  callout — stand a few points apart, and two figures stand apart by at least a
  margin, a line of text and more; 3 points joins boxes up to 6 points apart and
  keeps a figure a line of body text away from its neighbour apart.
- **Two items join** where their padded boxes meet, edges included. A
  **page frame** — an item whose padded box contains the crop box's centre and
  covers at least 80 % of the crop box's width and of its height, a border or
  a background — joins nothing and is a drawing of its own, so a frame round
  the page does not make the page one figure.
- **The answer** is union-find over item indices, each union keeping the lower
  index as the root, so no hashing and no order of pairing decides it. A
  drawing's items are in item order, its box the union of their `visible`
  boxes, and drawings are listed by their first item.
- **The pairing** is a sweep over the padded boxes sorted by their left edge,
  ties by index, holding the boxes it has come to in a segment tree on their
  vertical extent. It names no pairs: on a page whose items all lie on one
  another every pair meets, which on MS-04's 5 000-path page would be twelve
  and a half million, and on the longest page the cap lets through more than a
  host has memory for. The boxes that one node of the tree holds lie on one
  another wherever the sweep stands, so the one that goes on farthest speaks for
  them, and a node knows when all that is held under it is one figure already
  and is asked for one of them alone: `O(n log n)` whatever meets, in the room
  of a few numbers a box.

`VectorPage::drawings` holds them, `Drawing { items: Vec<usize>, bbox }`.

### Determinism

Items copy recorded numbers; clip and visible boxes are minima and maxima;
the page width is one product and one `sqrt`, which IEEE 754 pins (ruling 4);
clustering compares boxes and unions by index. FT-26.3 fingerprints a built
page's items and drawings on every target.

## Milestones

1. **FT-26.2, the items.** Exit: `vector.rs`'s unit test
   `every_item_equals_its_recorded_event`: over pages built to show each field,
   every item's segments, colours as light, wide and ink, colour-space and
   pattern names, width, cap, join, miter limit, dashes, phase, alphas, blend,
   even-odd and CTM equal, field by field and in recording order, the path and
   state of the event or events it was made from, a `B` path one item;
   `vector_data.rs` (new) `clip_and_group_context_name_what_encloses_each_item`
   (nested `q` clips, a form's `/BBox`, a transparency group at `ca 0.5`
   whose item reports 1 and whose scope reports 0.5, a soft mask in force, a
   marked-content scope in a hidden layer, a Type 3 glyph's paint),
   `a_page_not_retained_reads_the_same_items` and
   `a_page_past_the_item_cap_is_cut_and_says_so`, `bounds_ledger.rs` holding
   `MAX_VECTOR_BYTES`.
2. **FT-26.3, the drawings.** Exit: `vector_data.rs`
   `clustering_finds_the_known_groups`: built pages with two diagrams apart,
   two touching only within the padding, a dashed line drawn as separate
   pieces, a hairline at a diagram's edge and a page-wide frame, each giving its
   known drawings; `determinism.rs` `vector_data_is_stable_across_targets`,
   entered in `xtask/src/determinism.rs`'s roster, on Linux, Windows and
   `wasm32-wasip1`.
3. **FT-26.4, the speed row.** `vector items and drawings of a 5000-path page`
   in MS-04's analysis group: the items and drawings of the render group's path
   page at 5 000 paths. Exit: `xtask/src/bench.rs`'s
   `the_committed_baseline_agrees_with_the_tree` holds it in the bench file and
   `baseline.json`.

## Risks

| Risk | Mitigation |
| --- | --- |
| An item's opacity read as the group's, or the two multiplied | Each is reported where it is in force, the item's own and the group's at its `Do`, as 11.6.6 resets them; FT-26.2 holds a group at `ca 0.5` |
| A fill and a stroke drawn apart merged, or a `B` split | One item only where the stroke follows the fill at once with the same segments, which is the `B` picture whichever operators drew it |
| A page not retained hands out without bound | `MAX_VECTOR_BYTES` cuts the items, in painted order, and says so |
| Clustering joins a whole page through a frame or a background | A page frame is a drawing of its own; FT-26.3 holds one |
| Clustering is quadratic | The sweep joins what meets without naming the pairs, and a test holds it to fifty thousand boxes on one another; MS-04's analysis group times a page of 5 000 paths (FT-26.4) |
| A width read in the wrong space | The recorded user-space values travel with their CTM; `page_width` is a convenience that states its approximation |
