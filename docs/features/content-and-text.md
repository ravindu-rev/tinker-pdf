# Content streams and text extraction

A content stream is postfix — operands, then an operator — and everything a
page shows passes through one interpreter that never knows who is listening.
The listener is a `Device` (ruling 7, [rulings](../rulings.md)): text
extraction and rasterisation are both devices behind the same trait, which is
why `Page::text()` needs no rasteriser, no glyph outlines and no font files —
widths come from the font dictionary, and the text device assembles glyphs
into characters, lines and blocks with a selection quad for every character.

## What it does

**Tokenizing (7.8.2).** `tinker-pdf-content`'s tokenizer splits a stream into
numbers, strings, names, array and dictionary brackets, booleans, `null` and
operators. Literal strings take every escape of 7.3.4.2 (octal above 255 wraps
mod 256, line continuations join), hex strings pad an odd digit count
(7.3.4.3), names decode `#xx` (7.3.5), comments run to end of line (7.2.3).
Numbers parse leniently to their longest sensible prefix — real streams
contain `--5`, `.5.3` and bare `-`, and none of them stops the page. A brace
or a closing parenthesis with nothing to close is passed over, a run of them
in one frame of the stack however long it is.

**Writing tokens back (7.3).** `emit.rs` is the tokenizer's inverse, and what
the engine writes into a stream it did not build goes through it:
`write_token` writes a token the tokenizer reads back as the same one, and
`write_operation` an operation's operands, its operator and a line feed.
Names and strings are the COS writer's (`tinker_pdf_cos::write::write_name`
and `write_literal`: `#xx` for what 7.3.5 cannot hold, the escapes of 7.3.4.2
with a carriage return among them, which left bare reads as a line feed). A
number is the shortest plain decimal that parses back to the same `f64`, bit
for bit, never with an exponent, which 7.3.3 does not have; a whole number past
32 bits keeps its point, so that no reader takes it for an integer it cannot
hold; and one that is not finite is written `0`, as the tokenizer reads it
(`every_token_rereads_as_itself`, `an_operation_rereads_as_its_tokens`, and
`any_operands_reread_as_themselves` over arbitrary operands). An operator
nothing changed never passes through it: it is copied as its own bytes.

**Interpretation (8.2, 9.4).** Operands accumulate on a stack until an
operator consumes them; an operator with the wrong operand count is skipped
and the stack cleared, so one malformed instruction cannot desynchronise the
rest. The full graphics state is modelled (8.4.1): `q`/`Q`/`cm` (8.4.4),
and `gs` (8.4.5), whose dictionary the resource seam reads once into a
`StateParameters` value, one `Option` per parameter, `None` leaving it as it
was. `/LW` `/LC` `/LJ` `/ML` `/D` are applied through the setters `w` `J` `j`
`M` `d` call, so a dictionary and its operator check a degenerate value alike
(`/LW -1` changes nothing, `/LC 7` is a butt cap); `/Font [font size]` sets the
text font and size through the setter `Tf` calls, under a name: the scope's
own name for the object where its `/Font` binds one, so the state and its
`Tf` twin select the same name, and otherwise a reserved name — a NUL byte and
the object's numbers, which no conforming `/Font` binds and no conforming `Tf`
writes — that means the same object in every scope, whose glyphs carry the
reference with the top bit set as their font id and whose warnings call it
`5 0 R`. Every reader of the text font resolves a name the same way, through the
scope's `/Font` first and as the object a reserved name spells
(`fonts::reserved_reference`) after that: rendering, extraction, the display
list, SVG output, subsetting on save, redaction, PDF/A's walk and
`Document::fonts`. `/CA` `/ca` `/BM` and
`/SMask` set the alphas, the blend mode and the soft mask (11.3.5, 11.6.5.1),
the mask last; and `/RI` `/FL` `/SM` `/SA` `/OP` `/op` `/OPM` `/AIS` `/TK`
`/UseBlackPtComp`, the functions `/TR` `/TR2` `/BG` `/BG2` `/UCR` `/UCR2`
(the second spelling winning when a dictionary writes both), and the halftone
`/HT` with its origin `/HTO`, are kept in the
state's `StoredParameters`, with `ri` and
`i` setting the intent and the flatness. The intent converts every flat
colour in an ICC space ([rendering](rendering.md)); the rest are for the rows
that apply them, and none of those moves a pixel yet. An absent `/op` takes
`/OP`'s value (Table 58), and a
value of a type the table does not give is read as absent. The complete text
state — `Tf` `Tc` `Tw` `Tz` `TL` `Ts`
`Tr` (9.3) — positioning `Td` `TD` `Tm` `T*` (9.4.2) and showing `Tj` `TJ`
`'` `"` (9.4.3), with glyph placement built exactly per 9.4.4. Word spacing
applies to a code 32 of a single byte, in either writing mode, and never to a
code of two bytes that is 32 nor to a byte 32 inside one (9.3.3): how long a
code is, the font's CMap says (`FontSource::code_lengths`). Vertical writing
displaces the pen by 9.7.4.3's signed `w1` and
places the glyph by minus the position vector `v`, with `TJ` adjustments
running along the writing direction. All eight text render modes of 9.3.6
are carried, including `Tr 3` — invisible text is still text, extracted and
not painted, which is what a scanned page's OCR layer is. Every stroke
parameter reaches the device: `w` `J` `j` `M` `d` (8.4.3), with a dash array
of zeros or negatives meaning a solid line rather than an invisible one.
Paths accumulate through `m` `l` `c` `v` `y` `h` `re` (8.5.2), paint through
`S` `s` `f` `f*` `B` `B*` `b` `b*` `n` (8.5.3), of which `s`, `b` and `b*`
close it first, and `W`/`W*` clips take
effect at the painting operator that ends the path (8.5.4). `sh` forwards as
a shading event (8.7.4.2). Colour operators (8.6.8) resolve device spaces
immediately and named spaces through the resource seam, including `scn`'s
trailing pattern name and the components a `PaintType 2` pattern paints with
(8.7.3.2). `sc` and `scn` in a space the seam counts take as many operands as
it has components — an uncoloured pattern's underlying space's — the ones
immediately before the operator, below a pattern name (7.8.2): its light, its
ink, its colorants and the components kept for a later intent all read those
alone, any written before them left over, and an `sc` or `scn` short of them
is skipped as every operator short of its operands is, a pattern named with
no components excepted
(`a_colour_reads_the_operands_its_space_takes_everywhere`). In a space the
seam cannot count, every number the operator is handed is the colour.

**A colour carries its colorants, for a device that asks.** Beside a colour's
light and its DeviceCMYK ink (`GraphicsState::fill_ink`), the state keeps
`fill_colorants` and `stroke_colorants`, an `Option<Arc<ColorantTints>>` each:
the kind of space the colour was chosen in — DeviceCMYK directly, a
`/Separation` or plain `/DeviceN`, an `NChannel` one, `/All` or `/None` — each
colorant it names with its tint as a byte and whether the file gave its
component as 0 (`ColorantTint::zero`, which 8.6.7's non-zero overprint mode
reads before quantising: `0.001` is the byte 0 and not zero;
`a_device_cmyk_colour_carries_whether_each_component_is_zero`), and the
process ink it paints
through its alternate, or component by component through each spot's own
space and its process space, where a device has no colorant of a name it
gives (8.6.6.4, 8.6.6.5). `k` and `K`, and four components with no space
named, carry DeviceCMYK's four process colorants at their own components;
`cs`/`CS` reset the colorants to the space's initial tints — a
`/Separation`'s whole colorant, every component of a `/DeviceN` — with the
colour; `sc`/`scn` set them, an uncoloured pattern's components their
underlying space's; `g`, `rg` and every space that names no colorant carry
none; and `Q` restores them with the rest of the state. They come from
`FontSource::colorants`, `resolve_ink` generalised, asked — by the device
space's own name under a default colour space, as the light and the ink are,
in the rendering intent in force and again where the intent changes after
the colour was set, since a light alternate's process ink is its light's —
only where the device composites colorants (`Device::composites_colorants`,
read once when interpretation starts; a `RecordingDevice` answers it as
`recording_colorants` says). Every other device's states carry none and the
resources are asked nothing, so a light render pays nothing for them
(`a_colour_carries_the_colorants_its_space_answers`). On such a device `B`,
`B*`, `b` and `b*` hand the fill and then the stroke a state whose
`fill_and_stroke` is set, the two being one object to 11.7.4.4; on every
device they do where either paints translucently, under a blend mode or
under a soft mask, where the knockout group the two make parts from a stroke
painted over its fill; and every other state has it clear
(`a_fill_and_its_stroke_are_one_object_to_a_device_compositing_colorants`,
`a_translucent_fill_and_stroke_are_one_object_to_every_device`). The state
says whether a soft mask is in force (`GraphicsState::soft_masked`): set by
`/SMask`, cleared by `/None` and inside a transparency group, carried by `q`
and `Q`; the mask itself is the device's. A `/TK` a `gs` sets between `BT`
and `ET` is ignored (9.3.8), so every glyph of a text object carries the text
knockout in force at its `BT`; each nested stream, a form's or a Type 3
glyph's, opens and closes text objects of its own
(`a_text_knockout_set_inside_a_text_object_is_ignored`), and an `ET` it has no
`BT` for is not reported, where it would end one of what draws the stream
(`a_stream_cannot_end_the_text_object_of_what_draws_it`,
`a_stray_end_of_text_ends_no_text_object_of_the_page`).

**A colour carries sixteen bits beside its bytes**
(`docs/design/sixteen-bit.md`, ruling 23). The state keeps `fill_wide` and
`stroke_wide`, an `Rgb16` each: the colour's light at sixteen bits a
channel, its top bytes `fill_color`'s and `stroke_color`'s bytes, bit for
bit, and its low bytes refining them. `g`, `rg`, `k` and components read by
count convert at sixteen bits through the colour crate's device relations
(`ColorSpace::to_rgb16`), held to the bytes they set; a named space, a
device space under a default and an uncoloured pattern's underlying space
resolve through `FontSource::resolve_color_wide`, which answers the bytes
and the light from one evaluation — the facade's `PageResources` through
`ColorSpace::to_rgb16_in` — and whose default widens `resolve_color`'s
bytes, each `v` as `257·v`, so resources that answer only bytes keep
working. An intent changing after the colour was set resolves both again,
`Q` restores both, forced colours force both black, and a form's recording
is kept by its invoking colours at both widths. The bytes are what every
8-bit reader takes; the ink and the colorant tints stay bytes
(`a_resolved_colour_keeps_sixteen_bits_and_its_eight_bit_bytes`).

**Recursion.** `Do` runs a form XObject with its `/Matrix` composed onto the
CTM and its content clipped to `/BBox` (8.10.2); a transparency group is
offered to the device, and only if accepted are the alphas and blend mode
reset inside it (11.6.6) — declining is the default, because a device with
no buffer must not have `ca 0.5` reset underneath it. A soft-mask group is
run at the `gs` that installs it, at the CTM in force there (11.6.5.2), and
as a form is: in its own `/Resources`, or the scope that set the `gs` where
it has none (8.10.1), which `FontSource::mask_scope` answers by `/G`'s
stream as `form_scope` answers a form's by name. A
Type 3 glyph is a content stream, not an outline, so it is run the way a
form is, with `/FontMatrix` inside the placing transform and the advance
scaled by it (9.6.5), in its font's own `/Resources`, whole, or the scope
that shows it where the font has none (Table 121):
`FontSource::type3_scope` answers by the font's identity in the showing
scope (`Type3Glyph::font`) — its reference, or, for a font written directly
into that scope's `/Font`, its name there — and `Device::begin_type3_glyph`
and `end_type3_glyph` bracket a procedure that runs there, so a device that
resolves names itself changes scope with it. Once its procedure has run — or
been passed over for
depth, a cycle or a budget, which are a drawing's limits and not the text's —
the glyph itself is reported to `Device::show_type3_glyph`, with its code, its
text, the transform `show_glyph` would have placed it with and the advance
its `/Widths` entry gives through the font matrix; the text device reads it
as a shown glyph, so a Type 3 run's `/ToUnicode` text, or the character its
`/Differences` name stands for, is extracted and found where its glyphs
stand, and every drawing device leaves it alone. A procedure that handed the
device text of its own is not reported as well, so a glyph its procedure
draws with text reads once. Each of the three runs as a stream of its own: it
starts with no operand of the operator that ran it, so its first operator takes
only its own (7.8.2; `a_nested_stream_reads_no_operand_of_its_callers`), with
a path of its own (`a_glyphs_procedure_has_a_path_of_its_own`), and
with an empty `q` stack, so a `Q` it has no `q` for restores nothing
of its caller's, and every `q` and marked-content scope it leaves open is
closed, at the device too, before control returns — so no nested stream, and
not the page's own content before an annotation's appearance, leaves a device
clipping or masking what is drawn next by its state (8.4.2, 14.6.2).
Recursion of all three kinds stops at a shared depth cap (`MAX_FORM_DEPTH`:
the deepest stream that runs is the sixteenth below the page, and the device
is told once of the first one it passes over, `Device::depth_refused`), and a
depth is not a bound on work once the recursion branches, so three more
bounds hold it.
A stream already running in its own ancestry is not run again there (8.10):
a form, a soft mask's group or a Type 3 glyph procedure that names itself,
directly or through the others — a mask whose `/G` is the page that sets it,
a glyph whose procedure shows itself — draws once, told by its identity
(`Form::stream`, `Type3Glyph::stream`; a stream without one is never taken
for a cycle), and the device is told once (`Device::recursion_refused`).
Transparency groups and soft masks' groups spend from a page budget
(`MAX_GROUP_RUNS`, 2 000 runs a stream, at any depth): a group form spends
whether or not the device holds the group, since its content runs either
way; a mask spends when the device accepts it; past the budget neither is
run, and the device is told once (`Device::group_budget_spent`). And every
nested run — forms, masks' groups and glyph procedures alike — spends from a
budget scaled to the content the interpretation reaches: 4 MiB
(`NESTED_WORK_FLOOR`) and 4 096 bytes (`NESTED_WORK_RATE`) for every byte of
its own stream and of each nested stream the first time it is reached, each
run spending its stream's length and 256 bytes (`NESTED_RUN_COST`). A tree of
distinct forms each drawing the next many times is no cycle and no group,
and this is what bounds it, in proportion to what the file holds rather than
to a number that would let a few hostile kilobytes run for minutes. Reaching
a stream raises the budget by more than its run costs, so every stream with
content and an identity runs once whatever has been spent: what the budget
passes over is further runs of content already drawn, and the device is told
once (`Device::nested_budget_spent`). The renderer and the SVG writer report
the four as `NestedTooDeep`, `RecursiveContent`, `GroupBudgetSpent` and
`NestedBudgetSpent`.
Hostile streams meet bounds throughout — operand stack, save stack, path
length — rather than allocation. The operand stack keeps the latest 65 536
operands at least (`MAX_OPERANDS`), an array's elements counted, so that the
array of a `TJ` that places a line's every glyph reaches it whole.

**Marked content and optional content.** `BMC`/`BDC`/`EMC` scopes reach the
device with their tag, their own visibility and — when hidden — the layer's
name (14.6.2, 8.11.3.2; ruling 10). An `/OC` entry on a form or image
XObject hides the whole XObject through the same scope mechanism (8.11.4.4).
The two devices deliberately act on different tags: the renderer suppresses
hidden `/OC` layers, and the text device drops `/Artifact` content —
14.8.2.2's running heads and rules are drawn and not read, while an
invisible layer is read and not drawn. A stream that ends with scopes open
has them closed for it, so a form cannot leave its caller inside a layer;
`MP`, `DP`, `BX` and `EX` are recognised no-ops (14.6.1, 7.8.2).

**Inline images (8.9.7).** The span from `BI` to `EI` is scanned at the byte
level — `EI` is accepted only where what follows looks like a content stream
again — and handed to the device as dictionary bytes plus data bytes. One the
stream ends inside, with no `EI`, has every byte there is of its data
(`an_inline_image_the_stream_ends_inside_keeps_its_last_samples`). The
facade expands the abbreviations of Tables 93 and 94 *name by name*, because a
text substitution misses `/F/Fl` written without a space (7.2.2 makes `/` its own
delimiter), and each only where what it is short for stands: a key's as a key
(`/F` is `/Filter`), a colour space's where a space does, a filter's in the value of
`/Filter` (`/Fl` is `/FlateDecode`). A space that the page's resources name `/L` or
`/W` is found (`a_space_named_like_an_abbreviation_is_the_resource`), and `/G`,
`/RGB` and `/CMYK` are the device spaces whatever the resources hold (8.9.7,
NOTE 1). The dictionary in full then runs the same
COS filter chain every stream uses: predictors, LZW with `/EarlyChange`,
DCT (progressive included), CCITT — one image path, not two.

**Image extraction.** `Page::images()` runs the page through the same
interpreter with a fourth device, which follows form scopes the way the
renderer's does, and returns one `PageImage` per image XObject the page's
content draws — once for each space it is drawn in, however often, with every
placement — and one per inline image. Each carries its **samples before any
colour conversion**: rows from the top, each padded to a byte, `components`
values a pixel at `bits_per_component` bits, sixteen-bit values big-endian and
whole. They come from the same functions the renderer's decode calls —
`stream_samples`, `jpeg_samples`, `jpx_samples` and `inline_samples` — so the
two read one set of samples through one set of rules. Beside them: the colour
space as the image states it (`ImageSpace`: the three device spaces, `CalGray`,
`CalRGB` and `Lab` with their parameters, `ICCBased` with its `/N`, its
`/Alternate` and the profile's bytes, `Indexed` with its base, `hival` and
palette, `Separation` and `DeviceN` with their colorants' names and alternate),
`/Decode` as written and not applied, `/ImageMask`, `/Mask` as colour-key
ranges or a stencil image — decided by what a reference reaches, so an indirect
`[0 0]` is a colour key as the renderer reads it — `/SMask` as an image of its
own, the current transformation matrix at each drawing, and the object
reference. Beside the stated space, `substituted_space` is the space the
drawing's scope puts in for it (8.6.5.6): the stated space with each device
space in it the scope remaps replaced by its default, read by the renderer's
rules — an `/Indexed` base and a selected separation's alternate, not an
`ICCBased` space's `/Alternate` — and `None` where nothing was replaced, a
stencil, a mask and a soft mask included; `sample_space()` answers whichever
the samples are in. An XObject one scope draws under a default and another
without one is listed once for each space, and a default its scope refused puts
nothing in and is named in the `warnings` of an image drawn in its family. A
JPEG's samples are the frame's own components, YCbCr turned into RGB and YCCK
into CMYK where its marker or `/ColorTransform` says so and a CMYK sample as it
is coded, `/Decode` saying which end of it is ink; a JPEG 2000 image's are the
codestream's, at its precision, its colour channels alone, as decoded, an
`Indexed` one's the indices it coded; a fax or JBIG2 image's
are one bit a pixel in PDF's polarity whatever the dictionary claims. A JPEG
2000 image's own opacity channel, where its `cdef` box types one (T.800
I.5.3.6), is listed apart, an XObject's and an inline image's alike, in
`opacity` (`ImageOpacity`): the samples `jpx_samples` decodes for it, one a
pixel at the image's depth, whether `cdef` typed it premultiplied, and
`/SMaskInData` as the dictionary writes it, `None` where it writes none —
listed whatever `/SMaskInData` says, since what the channel is for is the
dictionary's rule (8.9.5.4), which the renderer applies. The colour samples
stay as decoded where the channel premultiplied them, not divided back out,
as `/Decode` stays unapplied. An inline
image may name a page colour space resource (8.9.7) and that is followed; an
image XObject's `/ColorSpace` may not (8.6.3), and a name other than a device
family is reported as `Unreadable`. An image that will not decode is still
listed, with no samples and `refused` naming why; a stream longer than its
geometry is cut to it and a shorter one is reported short. What a decoder
tolerated for an image — a fax row replicated from the one above, a JBIG2
segment skipped, a JPEG or a JPEG 2000 codestream cut short, a Flate stream
before its samples or its codec cut short — is on that image's `warnings`,
named as the render's `RenderWarning::DamagedImage` names it (ruling 10), so a
damaged image is not listed as a clean one. The samples of a JPEG of more than
eight bits narrowed to eight are no damage and are not named.

**One image's samples, for a writer.** `Document::image_samples` reads one
image XObject by its reference, whether or not a page draws it, and hands back
what a writer that codes it again needs (`ImageSamples`), as a save's image pass
does ([writing](writing.md)): its samples as the
codec coded them, in exactly the rows its geometry asks for, by the functions
the listing and the renderer read by; the geometry, components and depth the
codec's own where it has them; the space each value is in, and whether the
dictionary stated it or it is the device space of the codec's own colour;
`/Decode` where it applies, not applied; whether it is a stencil; a JPEG 2000
image's own opacity; and what the decoder tolerated. A JPEG of more than eight
bits is read at its own precision, in sixteen. What a writer would have to guess
at is refused, by reason (`SampleRefusal`): an object that is no image, a
geometry no samples have, a filter that gives none here, a codec's refusal in
its own words, fewer samples than the geometry asks for, a space whose
components cannot be counted or are not the samples' count, a stencil stored
through a codec read for colour, and a codestream whose own colour no device
space is. `image_recode.rs` holds each codec's reading to what was coded
(`codec_images_read_in_their_own_space`) and each refusal to its reason
(`an_image_with_no_samples_to_give_is_refused_by_reason`).

**Images in a tiling cell.** Where a fill, a stroke, a glyph or a stencil mask
paints with a tiling pattern — `GraphicsState::fill_pattern` for a fill, a
stencil and a glyph its mode fills, `stroke_pattern` for a stroke and a glyph
its mode strokes — the collector walks the pattern's cell
(`PageResources::cell_walk`, the pattern's geometry as the renderer reads it):
once for each pattern stream and scope, however often it is painted, its
content interpreted from the cell at pattern
space's origin — `/Matrix` onto the painting stream's pattern space, where the
renderer anchors the lattice (8.7.2) — in the pattern's own `/Resources`, or in
the painting scope where it brings none (8.7.3.2). Each image the cell draws is
listed as the content's are, its placement the origin cell's in default user
space. `PageImage::paths` says what drew each placement, one each in the same
order: `ImagePath::Content`, `ImagePath::TilingCell { pattern, xstep, ystep }`,
the pattern's stream and steps, `ImagePath::SoftMask { group }`, or
`ImagePath::Annotation { index }`, both below. A
pattern selected and never painted walks nothing, a cell that paints with its
own pattern is not walked again (ruling 1), and walks nest no deeper than a
render's patterns (`MAX_PATTERN_DEPTH`).

**Images in a soft mask's group.** The collector accepts `begin_soft_mask`,
so the interpreter runs each `/SMask` group at the `gs` that installs it
(11.6.5.2), as it runs one for the renderer — in the group's own `/Resources`,
or the scope that set the `gs` where it has none (8.10.1) — and the collector
names what the group draws in the same scope, switching at `begin_soft_mask`
and `end_soft_mask` with `FontSource::mask_scope` as it switches at a form with
`form_scope`. Each image the group draws is listed as the content's are, its
placement the CTM at its `Do` inside the group — its `cm` onto `/G`'s
`/Matrix` onto the CTM at the `gs` — and its path `ImagePath::SoftMask {
group }`, `/G`'s stream; a `gs` that installs the mask twice runs the group
twice and places the image twice, and the innermost of a cell and a group
running draws it. `/SMask /None` runs nothing, and an image XObject's own
`/SMask` image stays its `soft_mask`, listed with it and never placed.

**Images in an annotation's appearance.** After the content, the collector is
walked through each annotation's normal appearance by the code `Page::render`
draws annotations with (`annots::draw`, the collector an
`annots::AppearanceDevice`): each annotation `annots::prepare` draws for a
render with the default options — its flags read with no usage (12.5.3), a
pop-up and a reply passed over, its `/OC` read under the default configuration — its
appearance the stream `/AS` selects, fitted onto `/Rect` by 12.5.5's
algorithm, its `/BBox` clip in front, at magnification 1 and the page's
`/Rotate` for `/NoZoom` and `/NoRotate`, and its names resolved in its own
`/Resources`, which the collector takes at `push_scope` and gives back at
`pop_scope`. Each image an appearance draws is listed as the content's are,
its placement where the appearance draws it in default user space and its
path `ImagePath::Annotation { index }`, the annotation's position in
`/Annots` as `Page::render_annotation` counts it, told by
`AppearanceDevice::annotation` before each annotation is drawn; where a
tiling cell or a soft mask's group the appearance runs draws the image, the
innermost of them names the placement, as on the page. An annotation a render
does not draw — hidden, a pop-up, a reply, one its `/OC` or its appearance's hides, one
with no normal appearance or an `/AS` naming no state — lists nothing, and an
image the content and an appearance both draw in one space is one entry with
both placements, each with its path.

**The marked content a placement is in.** `PageImage::sequences` says, one each
in the order of `placements`, which sequence of marked content the image is
drawn in (14.7.4.2): the innermost open at its `Do` or `BI` that has an `/MCID`,
as the stream that numbers it and that number, in the terms of
`TextChar::stream` and `TextChar::mcid`, so a structure element claims an image
as it claims a character. An image in a tiling cell is in the sequence that is
painted with it; one in a soft mask's group, or in an annotation's appearance,
whose numbers are its own, is in none. `PageImage::artifacts` says of each
placement whether an `/Artifact` scope is open round it (14.8.2.2)
(`page_images.rs`'s `a_drawing_says_the_marked_content_it_is_in`).

**Each placement's resolution.** `PageImage::resolutions` gives each
placement its effective resolution, one each in the order of `placements`:
samples an inch along the image's own `x` and `y` axes,
`Width · 72 / (√(a² + b²) · u)` and `Height · 72 / (√(c² + d²) · u)` for a
placement `[a b c d e f]` (8.9.5.2) on a page whose `/UserUnit` is `u`
(7.7.3.3: the page's own entry, 1 where it states none, or none that is a
finite number above zero). Each length is a square root of a sum of squares,
which IEEE 754 rounds exactly, never `hypot` (ruling 4), and a turned, skewed
or mirrored placement is measured along the image's own axes, which is a
sample's size on the paper. A placement whose axis is degenerate, or whose
numbers are not finite, has `None`; a mask, which is not drawn, has no
resolutions. The lengths are `images::placement_axes`'s, the one measure of a
placement: the save's resolution cap (`ImageRecoding::with_max_ppi`,
[writing](writing.md)) takes its lengths there too, in inches of the page's
`/UserUnit` as well.

**What a JPEG says of itself.** `PageImage::stated` is what the image's own
coded file says of how it is shown, by `picture_shown`
([filters](filters.md)): the orientation and the resolution of a `/DCTDecode`
stream's Exif and JFIF segments. It is reported beside the placements and is
none of them, since a page draws an image's samples as they are stored
(8.9.5.2) and as large as its matrix has them, whatever its file says. It is
empty for every other codec, whose stream keeps nothing that says either.

**Images as files** ([design/image-files.md](../design/image-files.md)).
`Page::image_file(position)` hands the image at that place of `images()`'s
list back as a file a reader opens, an `ImageFile` — its `ImageFileKind`, its
bytes, and `not_carried`, what the image's dictionary says that the file does
not — or an `ImageFileRefusal`; `Page::image_files()` answers every image of
the list from one walk. The image's last filter decides the route (7.4), and
an image a codec coded leaves as that codec's own file, its input read again
for it — an XObject's through `CosDocument::stream_image_input`, after the
filters before the codec and decryption, an inline image's through the chain
its listing ran (`PageResources::inline_input`, the one chain the renderer and
the listing read an inline image through), so `images()` keeps no bytes for
it. A `/DCTDecode` image is its JPEG as it stands, `.jpg`; a `/JPXDecode`
image its JP2 file, `.jp2`, the JPX file `.jpf` where the file-type box after
the signature names the brand `jpx `, or its bare codestream, `.j2c`, each as
it stands; a `/CCITTFaxDecode` image its coded data whole as the one strip of
a TIFF 6.0 file `tiff_fax` writes, `.tif`, its directory the `/DecodeParms`
the decode reads (`PageResources::ccitt_params`, Table 11's defaults read in
one place) — `/BlackIs1` the photometric, turned once more by a `/Decode [1
0]`, and its resolution the first of the image's `resolutions` that is one,
or 72; and a
`/JBIG2Decode` image the T.88 Annex D sequential file `jbig2_file` frames
from its `/JBIG2Globals` and its stream, `.jb2`. Every other image is a PNG,
`.png`, of `PageImage::samples` at their own depth, written by
`png_encode_samples` and nothing colour-converted: greyscale (type 0) at 1, 2,
4, 8 or 16 bits for `/DeviceGray`, `/CalGray` and an `ICCBased` space of one
component, and for an image mask, a one-bit greyscale PNG of its samples;
truecolour (type 2) at 8 or 16 bits for `/DeviceRGB`, `/CalRGB` and an
`ICCBased` space of three, and at 1, 2 or 4 bits each sample widened to 8 as
`v · 255 / (2^b − 1)`, which is exact; indexed (type 3) at the image's depth
for an `/Indexed` space over one of those, its lookup table the `PLTE`, a
grey base's entries as equal triples, and an index past `hival` given that
entry, as 8.6.6.3 draws it, so every index is in the palette. The space read
is the one the samples are drawn in, a scope's default put in for a device
space (`sample_space()`), and an ICC profile, the space's or an RGB
palette base's, is the `iCCP` (11.3.3.3), which makes an indexed PNG's an RGB
one, so a grey base's profile is named instead. An `/SMask` image of the image's width,
height and depth, at 8 or 16 bits, over grey or RGB and with no `/Matte`, is
the alpha of a greyscale or truecolour image with alpha (types 4 and 6), its
samples as the listing holds them; a colour-key `/Mask` is the `tRNS` where it
says one thing and the PNG has no alpha — a palette's alphas, 0 for each
index the range holds and 255 for the rest, or the one grey level or colour
whose every range is a single value, widened with the samples — and a key no
sample reaches masks nothing. `/DeviceCMYK`, `/Lab`, an `ICCBased` space of
other than one or three components, `/Separation`, `/DeviceN` and an
`/Indexed` space over one of them are refused, `ImageFileRefusal::Space` with
the family's name: a PNG holds grey and RGB alone, and converting is a colour
evaluation. An inline image takes the same routes. `not_carried` names, in
this order and each once: a `/Decode` other than its space's Table 90
default — on a JPEG, on a JBIG2 image, on a PNG, whose samples are the
stream's, and on a fax unless it is the `[1 0]` the photometric carries, never
on a JPEG 2000 image, whose `/Decode` the page ignores (8.9.5.4), and on a
JPEG of four components under Adobe's marker any but `[1 0]` for each, since
that file says itself that its samples are the complement of its ink (ISO/IEC
10918-6, 6.5.3); a space the
file does not state — the space the samples are drawn in where it is not the
device space of the file's own grey, RGB or CMYK, any `/ColorSpace` over a
JPEG 2000 file's own (7.4.9), and an `ICCBased` space whose profile would not
decode — or, over the grey or RGB a file states, a `/CalGray` or `/CalRGB`
calibration; a `/Mask` the file does not carry; an `/SMask` it does not
carry, and its `/Matte`; a JPEG's `/ColorTransform`; a JPEG 2000 image's
`/SMaskInData`, where its dictionary writes it or the codestream carries an
opacity channel its default ignores; and an image mask's paint. A refusal
names why: `NoSuchImage` past the list, `Undecoded` with the listing's
`refused` reason, `Fax` for `/DecodeParms` a TIFF's directory cannot state —
two-dimensional coding with byte-aligned rows or an EOL a row, `/Columns`
other than the width — `Jbig2` for a stream and globals no file frames,
`Space` for a space a PNG cannot carry unconverted, and `Png` with the
encoder's reason for samples no PNG describes, fewer than the geometry asks
for among them.

`tpdf images <file> [--out DIR [--files]]` is the same list from the command
line, a wrapper with no logic of its own (ruling 11): a line per image with its
geometry, depth, component count, codec, space, masks, a JPEG 2000 image's own
opacity channel with its `/SMaskInData` (`an opacity channel, /SMaskInData 1`,
`premultiplied` where `cdef` says so, `no /SMaskInData` where the dictionary
writes none) and how many times it is drawn — and, where any placement is
drawn other than by the page's content, every placement's path in order after
it, `on the page`, `in a cell of pattern (6 0 R), /XStep 10 /YStep 12`, `in
the soft mask group (8 0 R)` or `in annotation 0`; an image only the page's
content draws names no path. With `--out` the samples are written
exactly as `PageImage` holds them — `<stem>-pNNNN-NNN.raw`, with `-smask.raw`
and `-mask.raw` beside it for a soft or stencil mask and `-opacity.raw` for
the opacity channel's samples. The space goes out whole, as far as `ImageSpace`
carries it: a `CalGray`, `CalRGB` or `Lab` space's white point, gamma, matrix
and range on the listing line, an `/Indexed` palette as `-palette.raw`, and
every ICC profile wherever in the space it sits — `.icc` for the image's own,
`-base.icc` for the space a palette's entries are in, `-alternate.icc` for a
separation's or another profile's alternate, a step of the suffix for each
level down. The one part not written is a `/Separation` or `/DeviceN` tint
transform, which `ImageSpace` does not carry: it names the colorants and the
alternate, not the function between them. It converts nothing to a picture
format: that would evaluate the colour space, and the listing and the files
beside the samples are what reading the bytes needs instead.

`--out DIR --files` writes each image instead as the file `Page::image_files`
hands back — `<stem>-pNNNN-NNN.<extension>`, the same names, the extension
`ImageFileKind::extension`'s: a JPEG, a JPEG 2000 file, a fax's TIFF, a JBIG2
file or a PNG of the samples, colour-converted nowhere — while `--out` alone
writes the samples and the files beside them as above, and `--files` with no
`--out` is refused rather than ignored. Under each image's line, after the listing's own
`refused:` and `warning:` lines, it gives each placement's resolution from
`PageImage::resolutions`, `placement N: X × Y samples per inch` counted from 0
(`placement N: no resolution` for a degenerate one), then each item of the
file's `not_carried`, `not carried: /Decode` and the like, and the file it
wrote — or, for an image the facade hands back no file for, `no file:` and
the refusal in words: the family a PNG cannot carry, the listing's reason an
image did not decode, the fax parameters a TIFF cannot state, or what no JBIG2
file or PNG frames.

**The text device.** Glyphs become `TextChar`s with a device-space `Quad` each
(9.4.4), grouped into `TextLine`s by baseline continuation and `TextBlock`s by
vertical proximity. An `ET` is *not* a line break — a producer that emits one
text object per styled span writes one paragraph as many `BT … ET` pairs on one
baseline, so a line closed by `ET` is resumed when the next glyph continues
within half an em of where the pen stopped, while a real gap on the same
baseline (two table cells) stays two lines. In a tagged document a line ends
with its table cell as well, however near the next one's text stands and whether
or not one text object draws both, since there the page says where a cell ends
(`docs/design/structured-text.md`, "A line ends with its table cell"). An em is
the glyph's size on the page, the expansion of its text rendering matrix
(9.4.4), so a transform that scales one axis more than the other widens or
narrows a gap against it: the EPUB writer, which reads each line it draws back
through this device, reads it under the matrix the page draws it under
([epub](epub.md)).

**Per-character flags** (`docs/design/structured-text.md`). Each
`TextChar` carries `TextChar::flags`, a `CharFlags` bit set — `contains`,
`insert` and `union`, one constant a flag — of how its glyph was drawn,
computed wherever a page's text is and written by no format yet. `FILLED` and
`STROKED` are the render mode's (9.3.6, Table 106): filled in modes 0, 2, 4
and 6, stroked in 1, 2, 5 and 6, and neither in mode 3, invisible text such as
a scanned page's recognised layer, or mode 7, both still extracted; a Type 3
glyph, which its procedure's own operators paint (9.6.5), is `FILLED` and
never `STROKED`, whatever mode shows it. `SYNTHETIC_BOLD` is a glyph filled
and stroked in one colour, `GraphicsState::fill_color` equal to
`stroke_color`, with a stroke at least `SYNTHETIC_BOLD_STROKE`, 0.015 of an
em, wide — the line width carried into device space by the CTM's expansion,
over the character's size there — so a line width of 0, a thinner stroke or a
stroke in another colour, which outlines the glyph, is none. A character drawn
again a hair to one side is `SYNTHETIC_BOLD` too, with its copy: after the
device, the facade's `text_order::flag_overprinted_copies` flags every
character a glyph drew that has a copy in its block — the same text, the same
font name, the same size to a thousandth as the writers print it
(`serialize::same_number`), a baseline parallel to its own (their directions'
dot product at least 0.999), and an origin more than 0.001 and at most 0.05 of
an em from its own, the em the larger size's — whether the copy landed in its
original's line, drawn by moving the pen back inside one text object, or in a
line of its own, which the rejoining of split lines declines to join to its
original as text drawn over itself; a shadow further off, a copy drawn in
place and two different words drawn over each other are none, and both copies
stay in the text. Each block's characters are swept in order of their origins
along its first baseline, each compared with at most eight after it within
the reach, nearest first, so a page drawing thousands of glyphs at one place
compares eight a glyph. `BOLD` is the
font's: the interpreter asks `FontSource::font_bold` once a text-showing
operator, in the scope it runs in, as it asks `font_name`, and carries the
answer on each glyph (`Glyph::bold`); the facade answers from the font
dictionary, read once a scope, true where `FontRequest::bold` is — the
`ForceBold` flag, a name that says bold, black or heavy, a `/StemV` of 120 or
more — or `FontRequest::weight`, the descriptor's `/FontWeight` (9.8.1), is
600 or more. `CLIPPED` and `CLIP_UNKNOWN` are the clip's: the text device
keeps the clip in force as `ClipStack` accumulates it, in rectangles and
nothing of a document (ruling 8) — each `W` path intersected in while it is
one axis-aligned rectangle (`Clip::Rect`, empty where the intersection is),
the clip saved at `q` and put back at `Q`, a form's entry and exit putting
back the clip and the saved stack's depth as they were, so a form's `/BBox`
clips what the form draws and no more, and a text object that showed a glyph
in a clipping mode, 4 to 7, leaving the clip `Clip::Shaped` at its `ET`, where
9.3.6 adds the glyphs to it, until the `Q` that restores it. A character is
`CLIPPED` where the clip in force as its glyph is shown is a rectangle and the
centre of its em box's enclosing rectangle is outside it, edges included, by
the rectangle rule option 8 reads (`Clip::flag`); under a shaped clip — a
path that is no rectangle, a turned one among them, or glyphs — it is
`CLIP_UNKNOWN` and never `CLIPPED`, since this reading cannot intersect it.
The em box is the box read, so a box option moves no flag, and a clipped
character is still extracted (leaving it out is option 8's). `observe.rs`'s
tee reads the one clip the text device keeps (`TextDevice::clip`), so the
rules a table is drawn with are cut to the clip a character is flagged by. A
character no glyph draws is painted by none: an inserted space carries its
font's `BOLD` and the clip flag of its own box, and an `/ActualText`
character with no glyph of its own its span's first glyph's flags
(`tests/text_model.rs`'s `render_modes_flag_filled_and_stroked`,
`fill_and_stroke_flags_synthetic_bold`, `a_bold_face_flags_real_bold`,
`a_glyph_outside_the_clip_is_flagged_clipped` and
`an_overprinted_copy_flags_synthetic_bold`; `text_order.rs`'s
`the_copy_pass_compares_at_most_eight_a_character`; `reading_order.rs`'s
`the_inference_reads_the_same_page_text_reads`, which holds the tee's
characters to `Page::text`'s, flags and all).

Each `TextChar` carries the natural language it is in, `TextChar::lang`, the
tag as the file writes it, by 14.9.2's order
([design/structured-text.md](../design/structured-text.md), "Language"): the
`/Lang` of the innermost marked-content sequence around its glyph that states
one, whether or not its `BDC` carries an `/MCID`, which the text device keeps
in a stack beside its `/MCID`s; else the `/Lang` of the structure element that
claims its sequence, or of the nearest ancestor along `/P` that states one,
each element found once through its stream's `/StructParents` and the
`/ParentTree` in the walk that reads ruling 14's directions
(`structure::declarations`); else the catalog's `/Lang`, read once a page;
else none. An empty `/Lang ()` is the statement that the language is unknown
and is kept as the empty tag, which stops the search. An inserted space takes
the language of the word it follows, and an `/ActualText` character its span's
first glyph's. A `/Lang` an element names indirectly is decoded once however
many elements name it. A language does not cut a span: the writers' spans are
a font and a size as before (`tests/text_model.rs`'s
`each_span_carries_its_language`).

Each `TextBlock` carries how its lines are set along its baseline,
`TextBlock::align`, an `Alignment` — `Left`, `Right`, `Center` or `Justify`,
CSS Text's `text-align` names — or `None`, read from geometry alone by
`text::block_alignment` when the text device makes the blocks, after the
indent option has cut them ([design/structured-text.md](../design/structured-text.md),
"Block alignment"). It is measured on the em boxes along the first line's
direction, so a turned block is read along its turned baseline. The lines are
grouped into rows — lines whose first origins lie within half the larger size
of each other across the baseline, so a line the stream drew in two pieces
is one row in whatever order it was drawn — and a row is flush at an edge of
the block, or centred on it, within a quarter of its own em (`FLUSH_EMS`). The
first that holds decides: `Justify` where there are two rows or more, every
row but the last is flush at both edges and the last at its reading start
(left, or right where most rows read right to left); `Left`, `Right` or
`Center` where every row is flush left, flush right or centred; otherwise
none. A block of one row, which is flush with itself every way, and a block
of vertical lines have none (`tests/text_model.rs`'s
`a_blocks_alignment_is_what_its_line_edges_show`).

A simple font's code that its `/ToUnicode` maps to nothing reads as its
encoding gives it (9.10.2). A `/Differences` name reads as the text the Adobe
Glyph List gives it, whichever of its 4 281 names it is — `quoteright` U+2019
and `quotesingle` U+0027, `afii10017` U+0410, and `daletpatah` a letter and its
point, two characters — or as the list's specification spells it, `uni0410`; a
suffix from the first period on names a variant, `a.sc`, which reads as its
base; underscores join a ligature's components, `f_f_i`; and a name that
numbers a glyph, `g12`, reads as nothing (`crates/tinker-pdf-cos`'s
`a_differences_name_reads_as_the_glyph_list_gives_it`). The glyphs of the
Symbol font the list gives a private value, in whatever font they are named,
read as the characters Unicode has had for them since the list was written:
`parenlefttp`, the upper hook of a tall parenthesis, as U+239B, and
`registersans` as the mark `registered` is; `radicalex`, a radical's bar, is no
character and reads as nothing
(`a_name_of_the_symbol_set_reads_as_its_character`). Those of the expert set,
most of them private on the list too, read as the characters Annex D.4 shows
them by: the small capital `Asmall` as the `a` it is used in place of,
`oneoldstyle` as 1, and `rupiah` as the two letters Rp
(`a_name_of_the_expert_set_reads_as_its_character`). A code of a font named
Symbol or ZapfDingbats that the document gives no name reads as the glyph the
font's own encoding gives it does (Annex D.5, D.6; Table 114), 0x61 as `α` in
the one and 0x34 as `✔` in the other, and a code its table does not list as
nothing (`a_symbolic_standard_fonts_codes_read_by_its_own_encoding`). Any other
code reads as the character Annex D.2 gives it in the base encoding,
MacRomanEncoding's `currency` at 0xDB and `space` at 0xCA among them, or, in
MacExpertEncoding, Annex D.4
(`a_font_in_mac_expert_encoding_names_and_reads_its_codes_by_it`); and a code
MacRomanEncoding does not encode, one of the fifteen ISO 32000-2 Table 113 adds
to it, reads as Mac OS Roman reads it, the mapping of its own choosing 9.6.5.4
leaves a reader.
A composite font's codes select CIDs (9.7.5), which no encoding names: a code
its `/ToUnicode` leaves out reads as nothing, however low it is, as the later
glyphs of a cluster a writer states once are left out (`crates/tinker-pdf-cos`'s
`a_composite_fonts_code_its_to_unicode_leaves_out_reads_as_nothing`). Where the
font has no `/ToUnicode` that reads as a CMap, a code reads through its
descendant's character collection (9.10.2): as the character that reaches its
CID in the registry's CMaps of Unicode codes, the one that is no radical or
compatibility ideograph where several do
(`a_composite_font_reads_through_its_character_collection`). Where the
collection is none the registry publishes one of, `Identity` among them, or no
character reaches the CID, a code below 256 reads as the byte StandardEncoding
gives it, a reading of last resort.

A glyph whose code no `/ToUnicode` entry and no encoding names stands for no
text, and is dropped, but for the glyphs of an `/ActualText` span none of
which reads, or that states nothing (*Stated text*, below); the device says so
first, as
`TextWarning::UnmappedCode { code }`, once for each such code a page shows,
in the order first met, so a page with text this build could not decode does
not read as a page with less text (ruling 2). The report is the page's
whether the glyph is shown or a Type 3 glyph reported after its procedure;
a glyph inside an `/Artifact` scope the device drops is not the page's text
and is not said. At most 64 codes are kept, bounded apart from the 64
`UnknownFont` warnings, so a page of many unmapped codes still names every
font it could not resolve. The text, the lines and the quads are what they
are without the report.

**The glyph-id fallback** (`TextOptions::unmapped`,
[design](../design/extraction-options.md)'s option 5). By default such a glyph
is dropped (`Unmapped::Drop`). `Unmapped::Code` keeps it as one character
standing for its code — the byte of a simple font, the CMap code of a
composite one — U+F0000 plus the code, in Supplementary Private Use Area-A,
and `Unmapped::Glyph` as one standing for the glyph its font program selects
for the code, U+100000 plus the glyph's index, in Supplementary Private Use
Area-B; a code or an index past 0xFFFD, and a glyph whose font cannot say (no
embedded program, or one no parser here reads, and a Type 3 font), stand as
U+FFFD. Private use, so a fallback is never read as a letter a
producer meant, and the value is the character less its area's first code
point. A kept glyph is a character like any other, in lines, words and
search, with the em box its glyph is drawn in, and the code is reported
whatever the mode. The glyph's index is the one a render draws, read through
the same selection (the `cmap` through the code's character or the code, a
`/CIDToGIDMap` through the CID, a CFF charset through a name, 9.6.6.4's
closing guess, and a Type 1 program's charstring by its place in the program)
and asked only in the glyph mode (`Device::glyph_queries`,
`FontSource::glyph_id`), only for a glyph whose code maps to nothing: the
default extraction parses no font program. A text extraction's resources
report no glyph a font does not carry (`Operation::reporting_no_glyphs`), so
the lookup adds no `UnknownFont` warning a render would add; and a device that
asks anything of its glyphs is never handed a kept recording of a form's
drawing in place of interpreting it.

**A glyph read by its outline** (`TextOptions::match_outlines`,
[design](../design/glyph-matching.md)). A font that embeds its program and says
nothing of its codes draws text an extraction cannot name. With the option, a
glyph whose code the document states no text for — no `/ToUnicode` entry, and
no encoding that names it — is read as what the glyph with the same outline
stands for in a font whose glyphs are known: first the document's own fonts
that state their text, so one subset of a face reads another's, in every build;
then the faces handed to `Document::with_known_faces`, each a `FontMetrics`;
then those the build carries, the Liberation faces with `bundled-fonts` and,
for a composite font of a CJK character collection, its region's face with
`cjk-fonts`. Two outlines are one glyph where no edge of either lies farther
than a three-hundredth of an em from the other's, which is what converting a
design may move it and less than sets two glyphs of a face apart. A glyph that
draws nothing and moves the pen is a space, and `.notdef` is never matched. A
code the text would otherwise give by last resort — a symbolic font's, or a
composite font's of one byte, by the standard encoding, or a program's named
Symbol or ZapfDingbats by Annex D's for the font of that name — is read so too.

The page says each code it read, once, as `TextWarning::MatchedByOutline {
code, text }`, in place of the code's `UnmappedCode`: a match is an inference,
and a drawing two characters share reads as the likelier in text, so a Cyrillic
`А` drawn as a Latin `A` is reads as the Latin letter unless a font of the
document's says otherwise. An outline that known glyphs standing for different
text each draw is read as none of them (`TextWarning::OutlineAmbiguous`), and a
search that met a bound says so (`TextWarning::OutlineSearchCapped`); under
either, and where no known glyph is the page's, the code reads as it does
without the option. A page reads alike whatever was read before it, and the
default reads no outline (`tests/outline_text.rs`).

**A document's fonts corrected by their outlines**
([design](../design/glyph-matching.md), *Writing the correction*).
`Document::outline_matches` reads by its outline each code the whole document
shows and states no text for, among the same known fonts, and hands back what
each font's codes read as (`OutlineMatches`, `MatchedFont`), for a caller to
look over and change. `write_matched_to_unicode(&mut editor, &matches)` then has
the fonts of a `DocumentEditor` say it: each is given a `/ToUnicode` (9.10.3)
that states the text of the codes that had none beside all the text the font
stated before, so whatever reads the file the editor saves has the matched text
with no match to make. It says of each font what was written
(`CorrectionOutcome`), and nothing a page draws and no text the document states
is lost for it: a code whose text would have this engine draw another glyph, and
a font whose codes a published character collection gives their text, are left as
they were and named.

**The box options** (`TextOptions::boxes`, the design's options 6 and 7). A
character's quad is its **em box** by default (`CharBoxes::EmBox`): the advance
wide, 0.8 of an em above the baseline and 0.2 below. `CharBoxes::FontMetrics`
— ascenders and side bearings — spans a horizontal glyph from where its
outline's bounds start to where they end, or its advance where it draws
nothing, and from the font's descent to its ascent; `CharBoxes::Outline` is
the outline's bounds, the metrics' box for a glyph that draws nothing. The
ascent and descent are an embedded sfnt program's `hhea` ascender and
descender over its `unitsPerEm`, else the descriptor's `/Ascent` and
`/Descent`, else its `/FontBBox`'s heights, else the em box's; a vertical
glyph keeps the em box for the metrics, and a Type 3 glyph under every
option. The outline is the one a render draws, `Outline::bounds` of it, in an
em's units (`FontSource::font_extent`, asked once a showing operator, and
`FontSource::glyph_ink`, once a glyph, only where a box option asks). Every
decision from geometry reads the em box whatever the option: the device
groups lines and blocks by it, and holds the boxes asked for apart
(`TextDevice::finish_held`, `HeldBoxes`) by each character's glyph — its place
among the glyphs the page showed, `TextChar::glyph` — until ruling 14 has read
the page, when the facade puts them in (`HeldBoxes::apply`): each character
takes its glyph's box, a character an `/ActualText` placed on its span's box
the union of its span's, and the lines' and blocks' quads are made again from
the characters'. So a box option changes the quads, and the words', search's
and the serialisations' boxes built from them, and nothing else.

**Ligatures and white space** (`TextOptions::split_ligatures` and
`normalize_whitespace`, the design's options 1 and 2), one pass over every
character once the page is read and its boxes are in
(`text::apply_character_options`), so the characters an `/ActualText` states
are read as a glyph's are. By default both are kept as the page states them.
Split, a character whose text is two pieces or more — a ligature its
`/ToUnicode` spells out, `ffi` — or one ligature presentation form — `ﬁ`,
`ﻻ`, read by its tagged decomposition in the vendored `UnicodeData.txt`,
compiled by the crate's `build.rs` — becomes one character a piece: a piece is
a character with the marks and joiners after it (`Word_Break` `Extend`,
`Format`, `ZWJ`), so a letter keeps its accent. Each takes an equal share of
the character's quad along the baseline, the first at the quad's start, or at
its end where the letters read right to left, down the column on a vertical
line, its origin moved to its share's start and every other field the
character's; the line's text is made again, and words, search and the
serialisations read the letters, so a match inside a ligature is boxed inside
it. Normalised, every `White_Space` character of a text but U+0020 — a tab, a
no-break space, an ideographic space, a line separator — is written U+0020,
one for one, each character keeping its box.

**Inserted spaces** (`TextOptions::insert_spaces`, the design's option 3).
By default no extraction path inserts a space: the text is what the page
draws. With the option the text device, as a glyph that is not white space
continues a horizontal line, measures it against the line's word so far —
the nearest and furthest places along the line that the boxes of its glyphs
since its last white space reach (`PendingLine::word_extent`), so a mark drawn
back over its base stays inside its word, and those of a syllable's glyphs that
say nothing but draw something (`TextDevice::pass_over`), so the syllable is no
two words — and where its em box starts past the word's far end, or, for a pen
gone back along the line, ends before its near end, by more than
`INSERTED_SPACE_GAP`, 0.15 of an em of the larger of its size and the last
glyph's, adds a character before it: its text U+0020, its quad the gap along
the line and the last glyph's em box across it, its origin the word's edge the
gap starts at on the last glyph's baseline, the last glyph's size, sequence,
stream, font and artifact mark, no glyph (`TextChar::glyph` `None`), and
`TextChar::inserted` `true`, which is `false` on every character a glyph draws.
It is in the last glyph's `/ActualText` span only where the glyph after it is
in that span too, so a span's text, which replaces what the span encloses,
never takes the space after the span; no character of a span's text stands on
an inserted space, and a box option leaves one the gap it spans. Nothing is
inserted where a line breaks, on a vertical line, next to white space a glyph
drew or a span's text begins or ends with (`text_order.rs`'s `between_words`),
or across an artifact scope's edge, where the line is broken. So
`[(Hello) -300 (World)] TJ` reads `Hello World` and a kern of a tenth of an em
adds nothing; a line turned on the page is measured in its own frame; and on a
right-to-left line the space stands between the same two glyphs, and ruling 14
reads it in its place.

**The clip** (`TextOptions::clip`, the design's option 8). `TextClip::None`,
the default, keeps every character. `TextClip::CropBox` keeps those inside
`Page::crop_box`, and `TextClip::Rectangle(TextRect)` those inside a caller's
rectangle in default user space, the space text is reported in; a
`TextRect` holds its corners, each axis's smaller first, and compares them by
their bits, so `TextOptions` stays `Copy` and `Eq`. The facade resolves the
clip to one rectangle (`ExtractionOptions::clip`) and the text device leaves
out each glyph as it arrives whose character is outside it by the rectangle
rule (`text::inside`): the centre of its reported box — the em box, or the
box option's — inside the rectangle, edges included, and nothing inside a
rectangle with a coordinate that is not a number. A glyph left out joins no
line, moves no pen and gains no inserted space, so the lines' and blocks'
boxes cover what is kept (`text_options.rs`'s
`text_outside_the_page_or_the_rectangle_is_left_out_when_asked`).

**Paragraph breaks** (`TextOptions::indent_breaks`, the design's option 9).
By default the text device groups lines into blocks by their vertical gap
alone: a line joins the block before it where the gap is at most one and a
half line heights. With the option, each block that rule makes whose lines
are all horizontal and upright — measured on the page's own axes, as
`text.rs`'s `Frame::Page` measures them — is cut further
(`ExtractionOptions::indent_breaks`, `text::cut_at_indents`). A line's start
is its left edge, or its right edge where the device counts it right to left
(`TextLine::rtl`), and it is indented where its start stands at least one em
of its own size in from the block's edge on that side: the leftmost left edge
of the block's left-to-right lines, or the rightmost right edge of its
right-to-left ones. Where the lines that are not indented outnumber the ones
that are, the block is cut before every indented line that follows one that
is not — its first character's origin below that line's first character's by
more than half the larger of their sizes, so two pieces of one row are never
a break. A hanging indent, whose indented lines outnumber the rest, centred
lines and a block with as many of each are kept whole, and so is a block
holding a turned or vertical line. Each block so cut has its box made again
from its lines', and no line, character or order changes (`text_options.rs`'s
`an_indented_first_line_starts_a_block_when_asked`).

A horizontal line is measured along its own baseline (`text.rs`'s `Frame`):
along its first glyph's direction, and across it at a quarter turn from it.
Where the pen stands after a glyph is the furthest of its box's corners along
the line, and where the spacing left it the same; whether a glyph after a
text object's end resumes the line within half an em, stands three ems back,
or is carried across a stretch is asked along the line, and whether it
leaves the baseline by half an em across it. So a line under a half turn or
a quarter turn is continued and cut as it would be upright, but for a gap
that lies exactly on a threshold, which a turn's sums can round the other
way. A line whose direction is the page's `x` — every upright line, and every
one under a positive scale — is measured on the page's `x` and `y`
themselves, not by a dot product, so its lines are exactly those the page's
axes give; so is one whose direction has no length. The rest of a line cut at
a word space's stretch, below, is measured along the line it is the rest of.

A vertical line is measured down its column, in the direction its glyphs'
advances go, and across it, so a column on a turned page is one line as an
upright one is (`a_turned_column_is_continued_and_cut_as_it_is_unturned`). The
pen is followed there by the glyphs' origins on their baseline, not by their
boxes, which stand a position vector away from it (9.7.4.3): the next one's is
expected an advance below the last one's, and a glyph after a text object's end
resumes the column where its own is no more than half an em further down.

Within right-to-left text, where the pen stopped after a glyph is past the
glyph's box by the spacing 9.4.4 moved it on by — `Tc` after every glyph,
and `Tw` as well after a word space — so a justified or letter-spaced line
is not cut where its spacing stretched past half an em. The pen is carried
there only into a glyph that reads right to left by its own class — a letter
of `Bidi_Class` `R` or `AL`, or the ARABIC COMMA, the one `CS` of the
right-to-left blocks, which a right-to-left word that ends in one is drawn
from; not a digit, an Arabic-Indic one (`AN`) included, though it stands in
the Arabic block, nor the blocks' other punctuation, whose class is `AN`,
`ET` or `ON`, such as the ORNATE PARENTHESES `﴿` `﴾`, which are brackets like
`(` (`tinker-pdf-content`'s `reads_right_to_left`, from the vendored
`UnicodeData.txt`) — starting where the spacing put it give or take a
twentieth of an em, after a right-to-left word, or after neutrals on a line
that holds a right-to-left letter **of its own** and no left-to-right one. It
is carried nowhere else — not into the `(` that opens a Latin run after a
right-to-left word, not further than the spacing reaches, and not after a
neutral the device cut from the Latin text it belongs to — because each such
carry joins pieces that read right alone into a line that falls into ruling
14's limits. A word is its glyphs since the
white space before it, a mark taking its base letter's direction, and a word
with a left-to-right letter anywhere in it is a left-to-right word; a word a
cut on one baseline interrupted goes on into the next piece where the
spacing put that piece, give or take the same twentieth of an em, and there
counts against a carry and never for one: `[ŋ̊ə̃] חו` letter-spaced by half
an em does not carry the `] ` into the Hebrew, and a table cell's last
Hebrew word, its cell and the next with no space between, does not carry the
next cell's `[` into its Hebrew. A gap no spacing accounts for — a table
cell's or a column's — ends the word as white space does, so a right-to-left
cell's own word carries the pen across its stretched space as any other
does, and the cell is one line to the device whether or not a moved glyph
closes the gap. `Tw` is taken after a glyph the interpreter moved the pen on by
it, a code 32 of a single byte, where that decodes to white space; after one that
decodes to anything else, a letter such as the overflow font's, the interpreter
moves the pen on by `Tw` all the same and the device takes no `Tw` from it.

A cut the device makes after such a word space, for the slack alone and
where the next glyph starts at the pen the stretch left, is mended once the
piece it starts ends: the piece is joined to the line before where one of
the two holds a right-to-left glyph of its own and the leftmost and
rightmost glyphs of the two that read either way both read left to right, so
that ruling 14 reads the joined line left to right by its ends. A line with
no `dir` that sets a bold Greek word before a bare Hebrew gloss and a Latin
tail at `word-spacing: 2em` reads whole so. A glyph a gutter, a cell's
padding, a `Td` or a `Tm` places other than at the stretched pen is never
joined, nor a line whose joined ends would read right to left, and
left-to-right text is collected as before
(`a_cut_at_a_word_spaces_stretch_is_mended_where_the_line_reads_left_to_right`,
`a_cut_at_a_word_spaces_stretch_stays_where_the_line_would_not_read_left_to_right`).

A line that draws white space alone is no line of the page and is left out, but
where it leads from one part of a right-to-left line to the next. A producer that
writes each run of such a line as a text object of its own, in reading order,
goes back past every word it has drawn; after a word wider than three ems
whatever follows, a space by itself too, begins a line to the device. Such a space
ends the line before it where that one, the space and the line after it stand on
one baseline, each beside what comes before it give or take half an em, and
either of the two lines holds a right-to-left letter (`without_blank_lines`); the
words are then joined below with the space between them. In left-to-right text the
pen goes on through the space and nothing is asked
(`a_space_alone_between_two_right_to_left_words_stays_with_the_first`,
`a_space_drawn_by_itself_between_two_words_of_a_right_to_left_line_is_read`).

Writing mode and directionality are separate properties: `TextLine::wmode`
is the font's 9.7.4.3 wmode, `TextLine::rtl` is counted from the characters
themselves, because vertical Japanese and right-to-left Arabic are not the
same thing (through `Page::text`, a line holding a right-to-left character
carries the direction ruling 14 read it in instead).

**Logical order (ruling 14).** `TextDevice` collects a line's characters in
the order the content stream showed them, and `Page::text` then puts every
line holding a right-to-left character into the order it is read in: marks
paired with the base glyph they sit on, the line sorted along its baseline,
and read back through UAX #9 as an order whose text the algorithm draws as
the line stands, every answer checked forwards; the paragraph direction is
P2 read off the drawn line by `Bidi_Class`, the two ends first and the
majority where they disagree (`crates/tinker-pdf/src/text_order.rs`, through
`tinker_pdf_shape::bidi::logical_order` and `drawn_direction`).

**A line is read in its paragraph.** UAX #9 resolves a paragraph and then
breaks it into lines, so what opens or ends a line — a number, a mark, a
bracket — takes its level from the lines round it: `25٪` opening a line after
one that ends in Arabic is drawn with its sign left of its digits, and by
itself would read `٪25`. The lines of a block that lie as one paragraph — one
under another in one column, read in one direction, of one size and step, each
ended because the next one's first word had no room, none indented — are read
together (`text_order/paragraph.rs`): each with the paragraph's text either
side of it (`bidi::Context`), as far as the rules look, and 256 characters where
a bracket stands there. A line the paragraph draws as it stands from the order
it reads in by itself keeps that order; one it would draw otherwise is read
again in it (`bidi::order_in_paragraph`), and that reading is taken where
nothing draws the line by itself, where it sets a percent sign or its like
(UAX #14's `PO`) back after its number, and, in a paragraph of three lines or
more, where it breaks no such sign off. So `10-20`, `$5` and `(5%)` opening a
wrapped Arabic line read as typed, and so does a number after a Hebrew word on
the line above in a left-to-right paragraph; `5%` after a forced break stays
`5%`. A line that holds no letter of the direction it is read in, where its page
does not declare it, is in no paragraph; a line with no right-to-left character
is as it was collected, whatever its paragraph
([design](../design/rtl-read-back.md)). (`text_logical_order.rs`'s
`a_paragraphs_second_line_opening_with_a_number_and_its_sign_reads_as_its_paragraph`,
`a_line_its_paragraph_gives_its_levels_reads_as_typed`,
`a_sign_drawn_after_its_number_is_not_read_before_it`,
`two_columns_side_by_side_are_two_paragraphs`,
`a_heading_and_the_text_after_it_are_two_paragraphs` and
`an_indented_line_starts_a_paragraph`; `tests/paragraph_lines.tsv` holds what
the rule changes of Unicode's cases and the committed documents.)

A line with no left-to-right character drawn with a right-to-left letter
leftmost and punctuation that opens nothing rightmost — `חו,` alone in a
table cell of a left-to-right book, drawn `וח,` — reads as a left-to-right
paragraph, the comma trailing, where a left-to-right paragraph draws it (the
forward check, asked before the direction is chosen): the comma tie-break of
ruling 14, because both paragraphs draw that line and the quoted word is the
commoner. Its known limit: a lone right-to-left line that opens with a mark
of `Bidi_Class` `CS`, `ON`, `ES` or `ET` that is not `Ps` or `Pi` — a dash, a
bullet, `*`, `#`, `%`, an ellipsis, or a straight or closing-form quotation
mark used to open — reads with the mark at its end, `— שלום` as `שלום —`,
where its page declares no direction for it (below). An
opening bracket or quotation mark (`Ps`, `Pi`) is not trailing punctuation,
so `(١) بند` and `“שלום` read as typed where `/ToUnicode` names the typed
character; where it names the mirrored glyph (`»` for `«`, `)` for `(`), the
line ends in a closing mark and reads like a dash. A European number after
the mark spares the line too — `(1) פריט`, `— 2026 שלום` and `• 5 תפוחים`
read as typed, since no left-to-right paragraph draws the number next to the
mark — but Arabic-Indic digits (`AN`) do not, `— ١ بند` reading `١ بند —`,
and neither does a number further on, `— שלום 5 חו`.

A line that draws a bracket pair **facing outward** — its closing bracket
left of its opening one, which is how a pair at a right-to-left level stands
where `/ToUnicode` names the typed character — reads in the paragraph
direction whose reading pairs those brackets, where both directions draw the
line, the other one's reading pairs more brackets in all, and more of its
pairs face outward and hug what they enclose (no whitespace just inside
either bracket): the bracket tie-break of ruling 14, so
`(histone deacetylase). وقد أصبحنا نعرف الآن`, with more Latin letters than
Arabic ones, reads as written rather than as the majority's
`… .)histone deacetylase(`. A pair facing inward turns nothing, since a
left-to-right paragraph draws one so and so does a right-to-left one whose
`/ToUnicode` names the mirrored glyph. And brackets that are no pair as
typed — a list marker before a parenthesis,
`Step 1) open the file (שלום) and 2) close it.`, a smiley, a parenthesis
wrapped onto the next line — stand facing outward in left-to-right text and
pair read from the right, but no more of them than as typed, or with the
spaces that stood outside them inside the pair (`see( מלחמה )b` from
`b) מלחמה (see`): those lines keep their direction. Nor is a pair that may
have taken its level from the line before evidence: N0 resolves a pair
enclosing only the other direction's letters by the strong character before
its opening bracket, on the line above for a pair that opens a line, so an
English paragraph's line opening with `(הארץ)` after a line that ended in
Hebrew draws it facing outward at its left end. Such a pair — a bracket at
the end where a reading in the direction chosen starts, nothing of that
direction inside — counts for neither reading where the line's letters say
the direction chosen (more of them, and that reading pairs a bracket facing
outward itself, or at least twice as many and at least eight more), so a
justified English paragraph quoting Hebrew in brackets keeps its direction.

And where the comma tie-break reads a line left to right for the sentence's
end at its right — read leftward, any closing quotation marks (`"`, `'` and
the `Pf` ones, `»`, `’`, `”` …), then one stop or more of one of UAX #14's
classes: a full stop, a comma, a colon, a semicolon or the ARABIC COMMA
(`IS`), `!` or `?` (`EX`), or an ellipsis (`IN`), so `.`, `...`, `?!`, `…`,
`."` and `.»` alike, each a mark UAX #14 puts first on a line only after a
forced break or a space it names (ruling 14) — the line
opens just left of the stops, and a pair with a bracket there, enclosing no
left-to-right letter, counts for neither reading: `جميل بيت كبير (نور) يوم.`
with no `dir`, broken before the bracket, draws `موي )رون(.` and reads as
written. A closing quotation mark alone ends no sentence, nor does a closing
bracket. The rule's known limit: a right-to-left line that opens with such
an ending before a pair — a run of `!` and `?`, an ellipsis, a closing
quotation mark before stops; `…(نور) يوم` or `?!(نور) يوم` after a `<br/>` or
a soft wrap — draws what the line with no `dir` draws and reads as that one
does, its ending last, `نور) يوم(…` (each line's direction is read off the
line, and no line of the other's direction is in its paragraph). A run that
mixes the classes, `.!` or `!…`, ends no sentence: a right-to-left line that
opens with one before a pair reads as typed, and a line with no `dir` that ends
a pair, a word and the same run read the other way, `(نور) يوم!.`, broken before
the pair, draws that line and reads as it does, its run first.

A visually drawn Hebrew word and the same word drawn in reading order with
the pen moving left extract the same; digits and a percentage inside a
right-to-left line keep their own order; a line with no right-to-left
character is exactly as collected. A line the content stream's order cut in
pieces is read as one first: `TextDevice` resumes a line after an `ET` only
where its last glyph stopped, so a right-to-left word of several text
objects drawn in reading order inside a left-to-right line —
`a ب<span>ح</span>م b` as an EPUB draws it — reaches `Page::text` as three
lines on one baseline. Consecutive lines of a block that sit on one baseline
to half an em and meet end to end to within the device's own half-em slack
are a chain, and a chain any piece of which holds a right-to-left character
is joined before it is ordered: a piece joins the group before it where
either holds a right-to-left character, and a chain whose groups are more
than one is joined whole only where, read whole, ruling 14's bracket
tie-break turns it. A right-to-left line that opens with
`(histone deacetylase)` reaches the device as the `(`, the Latin words and
the Arabic; the first two hold nothing right to left, so the `(` is a group
of its own — read whole, the line draws its pair facing outward and reads as
written. A chain whose groups read right apart is left in them:
`deacetylase). מִלְחָמָה סֵפֶר בַּיִת.`, the second line of a bracketed run a
line break parted, reads right as its groups, `deacetylase` and
`). מִלְחָמָה …`, where joined whole it would fall into the limit such a line
meets. And a line that overlaps the chain by more than half the shorter
one's extent is not part of it: that is text drawn over itself, a fake bold
or a hand-made shadow, and each copy reads back whole rather than
interleaved with the other. `Page::text_with` with
`TextOptions::content_order` is the opt-out.

**Declared direction.** A line every character of which that draws
something belongs to marked-content sequences whose structure elements
declare one horizontal `/WritingMode` (ISO 32000-2 §14.8.5.4.2) — `/LrTb` or
`/LrBt` left to right, `/RlTb` or `/RlBt` right to left — is read in that
direction, in the order UAX #9 draws as the line stands from there
(`logical_order`), no tie-break asked: the page's word, where P2 read off
the line can only take the commoner of two texts drawn alike. An element's
mode is its own Layout attribute, in its `/A` or else in a `/ClassMap` class
its `/C` names (14.7.6.2), or the nearest ancestor's along `/P`, as the
attribute is inherited; a vertical mode declares no direction a line is read
in, and no ancestor's either. Each sequence's element is found through the
`/StructParents` of the page or the form that drew it and the
`/ParentTree` (14.7.4.4), one entry looked up a stream, each element read
once, and only for a page with a block that holds a right-to-left character
(`structure::declarations`). A line with a character drawn outside
any sequence, in one no element claims, or in sequences that declare two
directions or none, is read off the line as before; a line the stream split
is declared whole once joined. The same units read in a declared direction
and off the line are kept apart (`text_order::Readings`).
(`text_logical_order.rs`'s
`a_line_its_element_declares_left_to_right_reads_its_stop_last`,
`a_right_to_left_line_opening_with_a_dash_declared_right_to_left_reads_as_typed`,
`a_writing_mode_inherited_or_stated_by_a_class_holds`,
`a_line_declared_in_part_or_two_ways_or_vertically_reads_as_before`,
`a_line_the_stream_split_reads_in_its_declared_direction` and
`a_sequence_a_form_draws_finds_its_element_through_the_forms_entry`.)

**Stated text.** An `/ActualText` on a marked-content property list (14.9.4),
with an `/MCID` or without, replaces the glyphs it encloses in `Page::text`,
in either order `Page::text_with` gives, and so in search, the structured
view and the text writers (ruling 14). `TextOptions::ignore_actual_text`, the
design's option 4, reads the glyphs instead: the facade places no span's
text and keeps no span's glyphs on its first line alone
(`text_order::into_logical_order_as_drawn`, and no
`state_in_content_order`), so every unit is read as drawn, in either order,
while each character keeps its span (`TextChar::stated`) and the page its
spans' texts (`TextPage::stated`). `TextDevice` holds each glyph to the
outermost span open when it was shown (`TextChar::stated`, an index into
`TextPage::stated`), since a span replaces everything inside it, the spans
inside it too, and records for each glyph shown inside more than one the
spans inside the outermost, up to eight (`TextPage::nested`). A line all of
whose glyphs one span holds reads as the span's
text, its direction the one its line is declared in (above), or else the
text's first strong character's; a span holding
part of a line is one unit of the line's order, read as its text's first
strong character (`Bidi_Class` `L`, `R` or `AL`), so that a span stating a
letter of a right-to-left word stands in the word as its letters do — or as
U+FFFC OBJECT REPLACEMENT CHARACTER, a neutral, where its text holds no
strong character — and stands for its text there; a span
holding part of a line ruling 14 does not reorder stands for its text at its
first glyph; and a span whose glyphs stand on several lines puts its text on
the first of them the page reads, its glyphs on the others reading nothing.
The text stands whether or not a reader could read what it replaces: a span
none of whose glyphs reads, each of a code that maps to no text, keeps them
for its text to stand on, characters of no text (`TextChar::text`) laid on
the page's lines as any glyph is and read in the direction of the span's
text — the device holds them until a glyph of the span reads, which drops
them, or the span ends — and a line that draws white space alone is kept
where a span's text would be lost with it (`text_logical_order.rs`'s
`a_span_none_of_whose_glyphs_reads_reads_as_its_text` and
`a_span_over_white_space_reads_as_its_text`). A span that states nothing, as
the tatweels of an elongated line are drawn in, reads as nothing whatever its
glyphs' codes map to, and its glyphs hold their place on the line, which is
not cut where they stand
(`the_glyphs_of_a_span_that_states_nothing_hold_their_place`). A page read as
drawn drops the glyphs of both that read as nothing
(`ExtractionOptions::as_drawn`).
Each character of the text stands on a glyph of the span that draws it —
the first not yet taken whose text the text continues with, the glyphs of
the line the text is read on first and then each other line's, each line's
in the order a line of them reads in the text's direction (as drawn, on a
vertical line), so that a letter a right-to-left word repeats stands on its
own glyph — with that glyph's quad, `/MCID`, stream and font, so search
finds the text where it is drawn and a structure tree's order holds. A span
open inside it (`TextPage::nested`, the spans inside the outermost each
glyph was shown in) has its own text put on its own glyphs first, by the
same rule, and the outer text's characters stand on those characters: a
writer that states a cluster whose glyph another letter's text claimed, and
then a line round it, has each letter of the line stand on the glyph that
draws it, not the glyph whose text it is (`text_logical_order.rs`'s
`a_letter_a_span_inside_a_stated_line_states_stands_on_its_glyph`). A
character no glyph's text gives back is read in the sequence of the
character before it: a stretch of them whose letters are as many as the
glyphs left untaken between their neighbours' glyphs, or in the whole span,
stands on those glyphs in order, as a face that draws several letters with
one glyph draws them; a mark after such a letter rides on its box; white
space stands on the span's box; and any other character — a letter with no
glyph left to stand on among them — on a box of no width at the edge of the
character before it, or where the one after it starts, and on the span's box
where neither stands on a glyph. A span across several marked-content sequences whose
glyphs give back as many characters as its text holds — white space,
nonspacing marks and default-ignorable characters aside — is cut into each
sequence's share first, in the order the content stream drew them, so each
element keeps its own characters (`text_order::stated_by_sequence`). The structured view and
a stated table's cells take those characters for a property list's
`/ActualText`, so its run is spelled by them, and take its text with none
only where no character carries it: the sequence shows no glyph, or the page
holds more spans than extraction states. An
`/ActualText` on a structure element stays the structured view's: an
element can span lines and pages, where a line has no place for it, and its
run has no characters. It reads on a page that holds what it replaces — the
element's `/Pg` or a sequence its subtree claims there — and on no other. A
stated table cell stands an element's text on the glyphs its replaced
content draws on the page, by the rule a span's stands on its own (ruling
14, as the owner widened it), so a cell's characters spell its text; a cell
whose replaced content draws nothing that reads keeps no characters, and
its quad encloses what its subtree draws either way
(`tables.rs`'s `a_cell_whose_label_an_element_states_is_spelled_by_its_characters`,
`a_cell_whose_label_draws_no_glyph_has_no_characters`).
(`text_logical_order.rs`'s `a_line_a_span_states_whole_reads_as_its_text`,
`a_span_inside_a_left_to_right_line_stands_where_its_glyphs_do`,
`a_span_inside_a_right_to_left_line_is_one_unit_of_its_order`,
`a_span_across_two_lines_states_its_text_on_the_first`,
`a_span_across_two_lines_keeps_each_characters_own_glyph`,
`a_right_to_left_word_a_span_states_keeps_each_letter_on_its_own_glyph` and
`a_span_with_an_mcid_states_its_text_in_its_sequence`; `tagged_pdf.rs`'s
`actual_text_on_a_property_list_replaces_its_own_sequence`.) Search boxes a match from
whichever of its ends starts first along the baseline, so a logical-order
match on a right-to-left line is not boxed inside out. Warnings are
deduplicated — a page whose font is unknown says so once, not once per
glyph — so "this page has no text" and "this page has text this build could
not decode" stay distinguishable (ruling 2).

**Where an operator was written.** A drawing call says what a stream draws and
nothing of where it says so. A device that answers `Device::reads_operations`
with true is handed an `Operation` before each operator runs
(`Device::operation`, [design](../design/page-objects.md)): the bytes of its
stream it was written in, its operator and its operands as tokens, which stream
that is — 0 for the page's, a form's, a soft mask's group's or a Type 3 glyph
procedure's packed reference — and how many are running around it, and the
graphics state and the two text matrices in force before it. A span runs from
the end of the operation before it, so the white space, comments and stray
delimiters that lead an operator are its own, to the end of the operator, or of
`EI` for an inline image; what follows the last operator is reported once with
no operator, so the spans of a stream joined are the stream
(`operator_spans_partition_the_stream`), and a device hears where each stream
it is reported operations of ends. Whatever it is told between two reports of
one depth is what the first of them did. Each glyph is announced by the matrix that
takes it to the space its stream is written in, before the transformation matrix
(`Device::place_glyph`, `a_glyph_is_placed_in_the_streams_own_space`), which is what
the stream could draw it by itself with. An operator with more operands than the
interpreter keeps (`MAX_OPERANDS`) says so (`Operation::complete`), as does an inline
image the stream ends inside, and an interpretation cancelled reports nothing more. The
question is asked once, as an interpretation starts, and `false` is the default,
so a render, an extraction and a recording are told nothing and pay nothing
(`a_device_without_the_method_sees_what_it_saw`); and a device that reads
operations has every form interpreted, since a kept drawing holds none.

**Page objects.** `objects.rs` groups what a stream draws into the things an
editor changes ([design](../design/page-objects.md)). `ObjectDevice` is a device
over the operation reports and the drawing calls together, so it decides
nothing the interpreter has decided: a path is what was filled, stroked or
clipped by, a run what one text-showing operator showed, an image, a shading
and an inline image what was drawn, a form what was entered — and one passed
over, for depth, a cycle or a budget, says it was. `finish` gives a
`StreamObjects` for the page and one inside each form's object, at every
placement, since a form drawn twice draws under two states:

- **Each `Object` has the spans of its own operators and no others**
  (`every_kind_is_enumerated_with_its_spans`): the state set between two
  objects, the clips, the text objects and the comments are nobody's, and an
  operator written inside a path, which 8.2 does not admit, is told apart from
  the path's (`operators_inside_a_path_are_not_the_paths`). A path ended by `n`
  and a string that shows nothing paint nothing and are no objects. What a Type
  3 glyph's procedure draws is its run's.
- **Its state is the one it was drawn with**, the whole graphics state a
  recorder is handed at the same call, inside a transparency group as 11.6.6
  resets it (`an_objects_state_is_the_state_it_was_drawn_with`); its CTM from
  its own stream's frame; a run's text and line matrices before it and after,
  and the one its first glyph is placed by; the clip and the marked-content
  scope it stands in, each linked to the one around it, with their operators;
  and how many `q`s are open round it, of the `MAX_SAVED_STATES` (64) one stream
  may hold open.
- **Its state knows the operators that made it** (`SetBy`): for each parameter
  the last operator in force to set it, put back by a `Q` with the parameter,
  the operator that chose a colour's space beside the one that chose the
  colour, and the `gs`s linked back in order, each with the CTM it ran under and,
  where it left a soft mask in force, the state the mask's group begins with
  (`a_soft_mask_knows_the_state_its_gs_ran_in`). An editor puts a `/Separation`
  colour back by those operators' own bytes, which the resolved colour could not
  say.
- **Between two objects there is a `Gap`**, before the first and after the last
  too: the boundary between operations there that is least enclosed — outside a
  text object, a path under construction and a marked-content scope, then under
  the fewest `q`s — with the state, the clip and the scope at it, where another
  object can be drawn. One where a path is being built, or where a `W` still waits
  for the operator that ends its path (8.5.4), whichever stream wrote it, says so,
  and so does a form drawn there: the next path would be taken for that one
  (`what_waits_for_a_path_is_said_until_it_comes`).
- **A text object says what it reads next** (`TextObject::reads_after`): where
  the first operator after a point shows from the pen as it stands, and where
  the first moves from the line matrix, which is all that an edit ending the
  text object early has to put back. The matrices are in force until the next
  text object begins, so text shown between two, by the stream or by a form it
  draws, is among what reads them (`a_text_objects_matrices_outlast_it`). It says
  whether it clips too (9.3.6), which a Type 3 font's glyphs, having no outlines,
  do not have it do (`a_type_3_run_clips_nothing`).
- **A run says what it shows** (`TextRun::shown`): the numbers a `TJ` begins with,
  which move its first glyph, apart from its strings and the numbers among them.
  Where a run an editor writes would leave the pen is the interpreter's to say
  too: `state_after` runs its operators from a state and a place, and hands back
  the ones they leave (`a_pen_is_left_where_the_stream_leaves_it`).
  `interpret_from` is the same for a device that listens
  (`operators_go_on_from_a_state`).

What the objects of one interpretation hold is bounded by `MAX_OBJECT_BYTES`
(64 MiB, the display list's budget), counted by constants that are the same on
every target, so a page is cut at the same object everywhere. A form may draw
its stream thousands of times, so a few kilobytes could ask for gigabytes; past
the cap an object is counted (`Objects::drawn` beside `Objects::kept`) and not
kept, what came before it is whole, and the last gap is still the end of the
page (`a_stream_past_the_cap_is_counted_and_not_kept`).

**The splice.** `splice.rs` rebuilds a stream with some of its spans replaced:
`splice(stream, replacements)` copies every byte outside them as it is,
whatever it spells, and puts each `Replacement`'s bytes in place of its span,
an empty span being an insertion
(`a_replacement_changes_only_its_span`). It reads no token, so it is exact by
construction; what is written in a replacement is the token writer's, or bytes
copied from another span. No replacement, or none that differs from the bytes
it stands for, gives the stream back borrowed, which is how an editor knows to
write nothing (`no_replacement_returns_the_stream_unchanged`). Replacements that
overlap, stand out of order or reach outside the stream have no one meaning and
are refused, `SpliceError`, naming the first that does
(`overlapping_replacements_are_refused`), as is a list that writes more than
`MAX_REPLACED_BYTES` (64 MiB) beyond the bytes it takes the place of.

**The filter.** `filter.rs` rewrites a stream operator by operator
([the design](../design/page-objects.md), "The filter"). A `Filter` is handed each
`Operation` in turn, the stream's end last, and says with `Edits` what stands in
its place; an operation it says nothing of is copied as its own bytes, and
`Edits::finish` gives the `Replacement`s the splice takes
(`what_is_said_of_an_operation_stands_in_its_place`, and
`a_filtered_stream_reads_as_what_was_said` over arbitrary streams and answers).
`run` has the operations from the interpreter's reports with the state before
each (`a_run_hands_over_the_streams_own_operations_and_their_state`); `read` has
them from `Operations`, the interpreter's reading with nothing run
(`the_reading_is_the_interpreters`). What stands for an operation may be taken
back once what follows it shows it is not wanted (`an_operation_is_taken_back`), the
operation kept among it may be let go of alone
(`an_operation_is_withdrawn_from_where_it_was_to_stand`),
and an operation written across two streams of a page goes into the one it begins
in (`an_operation_is_written_in_the_part_it_begins_in`). No more than `MAX_PLACES`
(4 194 304) places of a stream are told apart, with those a filter says it holds itself
(`Edits::hold`), and one changed in more is refused as `SpliceError::TooMany`
(`a_filter_that_tells_too_many_places_apart_is_refused`). `clean.rs` is a filter that
writes a stream plainly, balances its `q`s, and takes out the colours nothing is painted
in and the state it leaves set ([editing](editing.md), "Cleaning"). Over arbitrary
streams `any_stream_reads_as_it_did` holds the operators written plainly, and
`any_stream_draws_as_it_did` what a device is told of a stream however it is cleaned.
`minify.rs` is one that writes a stream in fewer bytes, of which a device is told what
it was told, call by call and number by number
(`a_device_is_told_what_it_was_told`, over arbitrary streams and pages of several),
but for a save with nothing before its restore and for which operator showed a glyph:
two strings shown with nothing between them are one where the font's codes are whole
in the first, which `Codes` answers (`CMap::are_whole`, 9.7.6.2). What it asks of
`Edits` beside the rest is that two operations stand apart only where they would run
into one another (`Edits::tighten`), that one goes on where another ends
(`write_on`), and whether the one at hand begins a part of the stream or goes on into
the next, where it knows nothing of what came before.
`minify/rounding.rs` has it round coordinates too, where a caller names a distance
(`Minifier::rounding`) and the stream is run with its state: all that a device is told of
is then within that distance on the page of where it was, over arbitrary streams
(`what_is_drawn_stays_within_the_distance`), by how large the stream is drawn, which
`Drawn` says. What it has to know before the first operator, which paths are stroked and
whether any stands where none may, it reads as the stream is shown to it
(`Filter::begins`).
A rewriting that has nested streams come out longer than they are asks
`NestedSpending` whether the interpreter would still run them all, by the budget it
runs them under (`other_lengths_spend_what_they_would_be_found_to`).

**Operators from elsewhere.** What an editor draws between two objects of a
stream was not written there, so two questions are asked of it first. `whole.rs`
asks whether operators read as **whole objects** by themselves
(`whole::read`): every one stands where 8.2's Figure 9 admits it with the operands
Annex A gives it, what they open they close, they close nothing else, and one
thing at least is drawn. Content that breaks this the interpreter draws as well as
it can; operators about to be written are refused instead, `NotWhole` naming the
byte the first that breaks it begins at (`whole_objects_read_as_whole`).
`names.rs` says which resources operators name: `named_resource`, the
sub-dictionary and the operand of one operator, a property list's among them;
`resources_named`, all that a stream bringing none of its own takes from what
runs it, by itself or by the streams it runs that bring none either
(`a_stream_says_what_it_names`); and `inline_color_space`, the space an inline
image takes from the resources, by where it is written, so that it can be called
something else (8.9.7).

**The recording device.** `tinker-pdf-content`'s `record.rs` carries a third
`Device`, beside the text device here and the rasterising one in
`tinker-pdf-render`: `RecordingDevice` keeps **every** call, in order, as a
typed `Event` with a copy of the graphics state that call saw. It observes
and decides nothing — no accumulated clip, no bounding boxes, no decoded
image samples, and a `q`/`Q` pair that changed nothing is still two events —
so two consumers wanting different scenes build them from one transcript
rather than having to agree first.

Three design decisions are recorded in the module itself:

- **The list is flat, with explicit begin and end events, rather than a
  tree.** `q`/`Q` and `BMC`/`EMC` nest independently and may cross, so a tree
  would have to name one of them the parent and be wrong in whichever
  direction it chose; and the interpreter's own repairs — a stray `EMC`, a
  scope refused past the depth cap, a stream that ended inside a scope —
  have no parent to be given one. The price is that "what was open here" is
  a prefix walk, paid only by the consumers that ask.
- **Each scope's own visibility is what is stored**, with the enclosing
  answer derived on demand, because the reverse cannot be undone: a nested
  `/OC` naming a layer that is on, inside one that is off, is hidden, and a
  recorder that stored only "hidden here" could never say which scope hid it.
- **The state is copied at the call**, which is what the retained page's
  byte-equal replay needs and what a recorder holding one shared handle
  silently loses. `Capture` turns whole categories — and the state copy —
  off for consumers that want only glyphs.

It is a **prerequisite rather than a capability**, which is why it has no
[roadmap](../ROADMAP.md) row of its own. Its consumers are the glyph-usage
walk that font subsetting on rewrite drives, the retained page and the SVG
writer.

`crates/tinker-pdf/src/subset.rs` is one `interpret` into a
`RecordingDevice` and one pass over its events — no second interpreter, no
device of its own. It does not run under `Capture::GLYPHS`, the preset that
turns the bracketing events off: `Glyph::font_id` is the interned **resource
name**, and a resource name is scope-relative, so without
`BeginForm`/`EndForm` there is no way to say which `/F1` a glyph meant and
one font's glyphs would be credited to another — which drops the glyphs the
other font needs. The walk runs under `text` **and** `structure` instead.

**Structured text serialisation does not use the recorder.** It serialises
the `TextPage` the text device already builds — a second walk of the content
stream would be a second extractor, the failure the structured view below is
designed against. Because a resource name is scope-relative, the font cannot
be looked up from `Glyph::font_id` afterwards: the interpreter asks
`FontSource::font_name` at each text-showing operator, in the scope that
operator runs in, and the answer rides on `Glyph::font_name` into
`TextChar::font` — which `a_forms_own_font_is_the_one_its_text_reports` in
`crates/tinker-pdf/tests/text_serialize.rs` holds, with a page and a form
that both call their font `/F0`.

**The retained page replays.** `replay.rs` beside `record.rs` hands a
`Device` every call a transcript kept, in order and with its state, with no
interpreter involved; `Page::display_list` records a page once and
`DisplayList::render` replays it into the renderer at any scale
([rendering](rendering.md)). What the transcript alone cannot carry is the
answer to the three questions a device is asked — `begin_form`,
`begin_group`, `begin_soft_mask` — because the interpreter acts on the
answer and the states it records afterwards depend on it. So a recorder's
answers can be set a call at a time (`RecordingDevice::set_answers`), and
the retained page records through `tinker-pdf-render`'s `DisplayRecorder`,
which asks the renderer's own `Admission` before each question. A replay
that meets a different answer from the one recorded counts it
(`Replayed::disagreed`), skips a bracket the device declined and closes at
once one the recording declined; the module header says which of those an
interpreter would also have done and which lose something.
A replay can pause between any two calls: `replay::Cursor` keeps the walk's
place — the next event and the depth of a declined bracket it is skipping —
and `Cursor::step(events, device, budget)` hands the device at most `budget`
events from there and returns that step's `Replayed`, so a page drawn from
its recording stops on a count of events and goes on where it stopped
([progressive rendering](../design/progressive-render.md)). A skipped event
does not count against the budget, a step stops right after its last
delivery, and a device that says it is cancelled ends the walk with the rest
counted skipped; the steps' `Replayed`s add up, with `+=`, to the whole
replay's, and the device receives the same calls in the same order whatever
the budgets were. `replay` is a cursor stepped to its end.
The SVG writer (`Page::to_svg`) also consumes a replay and is not the
renderer: it answers the three questions itself — every form, a group unless
hidden content holds it, never a soft mask — and the replay's disagreement
handling is what makes declining a mask that the recording accepted skip the
mask's content rather than paint it.

**A form's drawing can be kept and replayed.** A `FontSource` that answers
`form_recording_bytes` with more than nothing is asked, at every form the
device enters, for a recording of that form drawn under the same key
(`kept_form`), and told how each form was drawn (`form_drawn`): replayed,
interpreted, or interpreted after it held none, with what was recorded. The
source keeps the recordings; the interpreter holds no cache. The key,
`FormInvocation`, is the form's identity and everything the interpreter
carries into a form and does not reset there, written exactly, every number
by its bits: the whole graphics state, a clip waiting for a path, the depth,
the streams running around the form, whether it draws a glyph that gives only
its shape and which device spaces the scope remaps —
a state holding a stored function or a
halftone has none, and its forms are interpreted. The scope a form without
resources of its own resolves its names in is the source's to add. A
recording is the calls the device was handed between `begin_form` and
`end_form`, made through a tape that copies each call with the device's own
answer as the device is handed it; what the drawing spent of the budgets for
nested content, in order; and where it left the current point, the subpath's
start and a waiting clip, which a form does not restore. A Type 3 glyph's
report is not among the calls kept: what the glyph draws is its procedure's
paints, which are, and a recording is replayed only into a device that draws.
The text matrix, the
line matrix, the current point and the subpath's start are not in the key,
since a page leaves them wherever its last text object and path did: a
recording notes each one its drawing read before it set its own — a `Tj`
with no `BT`, a `v` from the point it was invoked at — and is replayed only
where those are what they were. A recording is replayed only where the device
would give every answer it records (`Device::answers_alike`, `false` by
default, so a device that cannot say is never handed one) and where what it
spent fits the budgets as they stand, and a replay spends it; otherwise the
form is interpreted. A drawing that depends on more than its key is never
offered: one the device cancelled, one inside which a form, a mask or a glyph
was refused for depth, a cycle or a budget, and one past
`form_recording_bytes`, counted by `Event::kept_bytes`, the count the
retained page's cap uses.

**A recording written as bytes.** `commands.rs` is the command stream's codec
([design](../design/command-stream.md)): `EventWriter` writes a recording's
events as records — a header with a major and a minor version, then records
of positional, typed fields, each its kind and its length so a reader can
step over one, the last `End` — and `EventReader` reads them back, every
field to the bit, a NaN's payload and a negative zero included. Every value
has one encoding, so a stream read and written back is the same bytes. The
state each event carries is written once as a `State` record, and what it
shares — its stored parameters with their functions and halftones, its
colours' colorants and sources — once each as definitions it refers to;
consecutive glyphs of one font, size, writing mode and state are one
`GlyphRun`, at most 65 536 of them; and every definition precedes the first
command. `CommandKind` lists every kind of the format by its number and names
each kind's fields, the facade's page and tables among them, which this
crate frames and hands back as foreign. A newer minor's unknown kind is
skipped and a field it appends ignored; an unknown kind in a stream of this
minor or older, a newer major and bytes that are no stream are refused by
name (`CommandError`). The reader is total over hostile bytes: every count is
checked against the bytes left before it is allocated, every copy a reference
makes is checked against `Budgets` before it is made, and a list of commands
must nest as a recording's does (`Nesting`). `encode_events` and
`decode_events` are a stream of events and nothing else.

**The class filter.** `cull.rs` holds a fourth `Device`, `Culled`, which
stands in front of another and forwards every call but those of the classes
its `Cull` drops — text, paths, clips, images and shadings, as
[render controls](../design/render-controls.md) files them — and forces the
text or the path class black when its `Black` says so (`forced_black`: what
`0 0 0 1 k` sets — light's black, the `K` plate alone, DeviceCMYK's family,
no pattern, no named space, no source for a rendering intent to resolve
again, and on a device that composites colorants DeviceCMYK's four process
colorants at the `K` plate alone, as `k` carries them there — and every other
field of the state as it was). Every call that draws
or clips inside a text object is the text's, which is what makes a Type 3
glyph's paints text: they arrive inside the text object that shows the glyph,
with no `show_glyph` of their own, and the glyph's report,
`show_type3_glyph`, is the text's too. No text object outlives the stream or the
`q` it was opened in, so a stream that never ends its text makes nothing after
it text. The questions — `begin_form`, `begin_group`, `begin_soft_mask`,
`is_cancelled`, `answers_alike` and `composites_colorants` — are the inner
device's, so the
interpreter runs through the filter exactly what it runs without it, a kept
drawing of a form replayed where the inner device would answer as it records:
the recording is of the calls the filter was handed, and its replay is
filtered as they were; `Cull::TEXT_ONLY` and `Cull::NO_TEXT` are the two
presets. `Culled::inner_mut` hands a caller the device behind the filter, for
what it asks of it beside the device calls: a render's resource scopes, pushed
and popped around an appearance, which are no class's. Every render door
installs the filter (`RenderOptions::cull` and `RenderOptions::black`,
[rendering](rendering.md)).

## API

Everything is on the facade (ruling 11): `Page::text()` returns a
`TextPage` of blocks → `lines` → `chars`, plus `warnings`, every line in
logical order (ruling 14); `Page::text_with(&TextOptions)` is the same with
`content_order` as the opt-out to the content stream's order, and with the
extraction options ([design](../design/extraction-options.md)), each a field
whose default is `Page::text()`'s reading, so `TextOptions` stays `Copy` and
`Eq` and a caller names a base for the fields it leaves: `unmapped` keeps a
glyph whose code maps to no text as a character standing for its code or its
glyph, `boxes` reports each character in its em box, the font's metrics or
its outline, `split_ligatures` splits a ligature into its letters,
`normalize_whitespace` writes white space as spaces, `insert_spaces` adds
a space where the pen moved on past a word space with none drawn, `clip`
leaves out what is outside the crop box or a rectangle and `indent_breaks`
starts a block at a paragraph's indented first line (above). A
page's blocks
are read through `TextPage::blocks()` and changed only through
`blocks_mut()`, because a search keeps what it folded them into (below):
`blocks_mut` drops every kept form before it hands the blocks out, so a
search after any change reads them as they are. `into_blocks()` takes them,
and `TextPage::new(blocks, mcid_props, stated, warnings)` builds a page by
hand with nothing kept; `mcid_props`, `stated` and `warnings` are fields.
`Document::text_pages(pages, &options, each)` reads each of `pages` as
`Page::text_with` reads it and hands `each` the page's index and its text,
`None` for a page the tree will not hand back, in the order `pages` names
them: on the calling thread with `TextOptions::parallelism` at its default,
`Parallelism::Serial`, and with `Threads(n)` on at most `n` threads of the
engine's own pool, each page read on its thread as it is read alone, so each
page's text, warnings included, is its serial text
([rendering](rendering.md)'s page walks; `Document::walk_pages` is the walk
for a caller that wants each page's `text_counted` stats, which say where the
page was read). `Page::text_with` reads on the calling thread whatever
`parallelism` says.

**An annotation's text.** `Page::annotation_text(index)` reads what
`Page::render_annotation` draws with the default options, as `Page::text`
reads the page: the annotation at `index` of `/Annots`, looked up as the
render looks it up, prepared by the same `annots::prepare` — its flags and
the layers it is in read for a render with no usage, the normal appearance in
its `/AS` state, 12.5.5's fit onto `/Rect`, the `/BBox` clip — and interpreted by
`annots::read_prepared` through that fit, `/NoZoom` and `/NoRotate` placed
for a magnification of 1 and the page's `/Rotate`, its names resolved in the
appearance's own `/Resources`, or in the page's where it brings none
(`an_appearance_that_brings_no_resources_reads_in_the_fonts_of_the_page`), into
the text device. The `TextPage` is in
page user space, its lines in logical order (ruling 14); a font the
appearance names and cannot resolve is a `TextWarning::UnknownFont`. The
appearance is run by `interpret_appearance` with the appearance stream's own
reference, packed `num << 16 | gen` as a form's is, so a sequence it opens
is in that stream (`TextChar::stream`, 14.7.4.2) and a form it runs that is
the appearance again is not run. The errors are the render's:
`RenderPartError::NoSuchAnnotation` past the list, and
`AnnotationNotDrawn` with its `NotDrawn` for an entry that draws nothing — a
pop-up, a reply, a hidden annotation, one with no appearance. `Page::text` reads no
annotation (`annotation_text.rs`'s
`each_subtype_reads_the_text_its_appearance_draws` and
`the_writers_own_appearances_read_back`).

`TextPage`
offers `plain_text()` (one line per line), `lines()` (flattened), and
`search(needle)` — literal, case-insensitive, one `Quad` per match, mapped
back to the glyphs it covers. `Quad` carries four corners and
`bounds()` for the enclosing rectangle. `search_with(needle, options)` and
`plain_text_with(options)` are the opt-in siblings of `search` and
`plain_text()`, below, `TextLine::words()` splits a line into words with a
box each, `hit`, `select` and `select_between` select the text between two
points, and `TextWriter` serialises pages as JSON, XML or HTML.
`Page::images()` returns `Vec<PageImage>`; `ImageSpace`, `ImageMask`,
`ImageOpacity`, `ImagePath` and `SampleCodec` are the types it is built from,
all `#[non_exhaustive]`.

**The interpreter's own count.** `tinker_pdf_content::interpret_counted`
is `interpret` adding what the run read to MS-01's tally:
`Stats::content_tokens_read`, every token taken from the tokenizer, and
`operators_run`, every operator run, `BI` among them, in the stream and in
every form, soft mask's group and Type 3 glyph procedure it runs. They are
the interpreter's own integers, added to the tally once when the run ends, so
the device hears exactly what `interpret` makes it hear. What runs operators on
from a state, `interpret_from`, `state_after` and `whole::read`, counts the same
into a tally it is handed. The facade counts them where page objects are read and
edited on an editor asked to count ([editing](editing.md)); its other doors
interpret uncounted, so neither counter appears in what they hand out.

**Counted work.** `Page::text_counted(&TextOptions)` returns what
`Page::text_with` returns for the same options, to the byte, with a `Stats` of
what extracting it did ([rendering](rendering.md) names the counters): the
fonts the page's scope reads, once for each name its content selects a font
by, the colour spaces and graphics states it reads, once for each name its
content selects one by, and the functions they read from objects of their
own, once each, each form's scope the interpreter asks for, and
the streams decoded — the content, and each stream the page's scopes read,
once the extraction: a form's however often it is drawn, a Type 3 glyph's
procedure however often it is shown, a font's CMaps whichever scope reads the
font first, since every scope of one extraction reads through the decoded
streams the extraction keeps until it returns (as a render's do,
[rendering](rendering.md)) — over a scope with no font provider, so a build's
bundled faces change nothing; under the glyph-id fallback and a box option
the embedded programs and outlines their lookups read are counted as a
render's are, and reading a multiple-master program's outlines reports the
instance it reads, as a render does.
`Page::images_counted()` returns `Page::images()`'s list with the same:
`images_decoded` is one decoder run for each entry listed, an image's masks
part of its decode, and one for each inline image, whose data is the
content's; a form's scope is asked for twice, by the interpreter and by the
extraction at the form's start; each listed image's samples, and its soft
mask's, are decoded once; and an ICC profile or a lookup table two listed
images share is decoded once. Nothing is drawn, so no glyph is shown, no
outline is read and no program is decoded. Each is a
counted sibling rather than a flag because `TextOptions` says how the text is
ordered and what threads a walk of it spends, and nothing about counting, and
`Page::images` takes nothing to ask with; the design is in
[performance](../design/performance.md).

```rust
let doc = tinker_pdf::Document::open(bytes)?;
let page = &doc.pages()[0];
let text = page.text();
println!("{}", text.plain_text());
for quad in text.search("invoice") {
    let (x0, y0, x1, y1) = quad.bounds(); // PDF user space, y upward
}
for warning in &text.warnings {
    eprintln!("tolerated: {warning:?}"); // TextWarning
}
```

### Search options

`search_with(needle, &SearchOptions)` is `search`'s sibling, and with
`SearchOptions::default()` it returns `search`'s quads, one for one. Three
switches, each off by default and each composable with the others:

- **`case_sensitive`** — match case exactly. Off, both sides are lower-cased
  character by character, as `search` does: it is `str::to_lowercase`, not
  Unicode case folding, so `ß` does not find `SS`.
- **`whole_word`** — a match counts only where it begins and ends on a
  **UAX #29 word boundary** of the text searched, the same segmentation
  `TextLine::words()` reports below. `cat` is not found in `concat`, in `scat`,
  or — since UAX #29 keeps an apostrophe between letters inside a word — in
  `cat's`. A rejected candidate does not hide an overlapping one that is whole
  (`x x` in `xx x x` is found once, starting inside the rejected one).
- **`diacritic_insensitive`** — both sides are **canonically decomposed**
  (`UnicodeData.txt`'s untagged mappings, fully expanded) and every
  nonspacing mark that Unicode also classes `Diacritic` is removed.
  `resume` finds `résumé` whether its accents are precomposed or combining;
  Arabic harakat and Hebrew points are ignored; a Devanagari vowel sign, which
  is `Mn` but a vowel rather than an accent, still has to match. The property
  decides and this build does not second-guess it: the Arabic hamza and madda
  above (U+0653..U+0655) are not `Diacritic`, so `أ` and `آ` still differ
  from `ا`. Compatibility mappings (`ﬁ`, `①`) are not applied, Hangul
  syllables stay composed, and canonical reordering is not performed.
  `tinker_pdf_content::fold_diacritics` is the folding on its own.

**A page is folded once a fold.** For each of the four ways a search folds
— none, lower-cased, diacritics removed, both — the page keeps a form: every
line's text folded a glyph at a time and joined, with the byte offset where
each glyph's folded piece starts, which is how a match maps back to its
glyphs. A form is built at the first search that asks for its fold, and
never at extraction, so a caller that never searches pays nothing; every
search after it in that fold folds its needle alone. `whole_word` reads the
form of its case and accents. A clone keeps the forms built, and two threads
searching one page in one fold build its form once
([performance](../design/performance.md), P-24). A form keeps its lines'
UAX #29 word boundaries too, computed at the first whole-word search in its
fold. A search scans each line's kept text once, with a Knuth–Morris–Pratt
automaton over the folded needle's bytes, for every occurrence, and the two
overlap rules above choose the hits: an occurrence that begins inside a hit
is passed over, and a rejected whole-word candidate holds nothing back.
Whether a candidate's ends are boundaries, and which glyphs a hit covers, are
read by cursors that only move forward along the line, so a search costs at
most a constant times its text and its hits.
`search_counted(needle, &SearchOptions)` returns `search_with`'s quads, to the
bit, with a `Stats` of what the search did: `text_forms_built`, the forms it
built — one for a page's first search in a fold, none after —
`word_boundaries_computed`, the forms whose boundaries it computed, and
`search_steps`, its matcher's and its mapping's steps.

A pattern searches inside the same options: `search_pattern(&SearchPattern,
&SearchOptions)`, below, reads the same kept forms and maps its hits back to
glyphs the same way.

```rust
let options = SearchOptions { whole_word: true, diacritic_insensitive: true, ..Default::default() };
for quad in page.text().search_with("resume", &options) { /* … */ }
```

The decomposition and `Diacritic` tables are compiled from the same vendored
UCD tree as the word-break table below.

### Search patterns

`SearchPattern::parse(&str)` reads a pattern in the documented linear-time
subset of regular expressions H-17 settled (ruling 23,
[design/regex-search.md](../design/regex-search.md)) into its syntax tree,
`SearchPattern::syntax`, and compiles it, or refuses it with a
`PatternError` naming the kind and the byte offset of the first malformed
construct. It reads the pattern once, left to right, with its open groups on
an explicit stack, so no pattern recurses the parser, and no input panics it.

| Construct | Written |
| --- | --- |
| A literal | any character but `\ . [ ] ( ) { } * + ? \| ^ $` |
| An escaped character | `\` and any ASCII punctuation character |
| A control escape | `\t` `\n` `\v` `\f` `\r`, U+0009 to U+000D |
| A code point | `\xHH`; `\x{H…}`, one to six hex digits |
| Any character | `.` |
| A class | `[…]`, `[^…]`: characters, ranges `a-z`, shorthands |
| A shorthand | `\d` `\w` `\s`; `\D` `\W` `\S` |
| A line anchor | `^`; `$` |
| A word boundary | `\b`; `\B` |
| Alternation | `x\|y`, the first preferred |
| A group | `(x)`, `(?:x)`, which only group |
| Greedy repetition | `x*` `x+` `x?` `x{n}` `x{n,}` `x{n,m}` |
| Lazy repetition | each of those followed by `?` |

A `)`, `]` or `}` with nothing open, and a `{` that begins no repetition,
are errors; every metacharacter is written as a literal escaped. Inside a
class only `\`, `]`, `[`, `-` and a leading `^` are special: a `]` first is a
member, a `-` first, last or escaped is a member, and a `-` joining a
shorthand or a range is an error. A quantifier follows a literal, `.`, a
class or a group, and anywhere else has nothing to repeat. Backreferences
(`\1` to `\9`, `\k`) and look-around (`(?=`, `(?!`, `(?<=`, `(?<!`) are
refused by name, since no automaton matches either in time linear in the
text; every other `(?` form — inline flags, named groups — and every escape
the table does not name are refused too. The tree is nine kinds of node —
`Syntax::Empty`, `Char`, `Any`, `Class` (its `ClassMember`s and
`Shorthand`s as written), `Assert` (an `Assertion`), `Concat`, `Alternate`,
`Repeat` and `Group` — and `tinker_pdf_content::regex`'s module
documentation tables each construct's node and each error's offset.

Three caps are checked before anything is compiled, each a public constant
and a row of `bounds_ledger.rs`: `MAX_PATTERN_BYTES` (4 096 bytes, checked
before a byte is read, `TooLong`), `MAX_PATTERN_NESTING` (64 groups open at
once, and with them the depth of every walk of the tree, `TooDeep`) and
`MAX_PATTERN_REPETITION` (a brace's count, at most 1 000,
`RepetitionTooLarge`).

**Matching.** `SearchPattern::matches(line)` returns the pattern's hits in
one line of text, read as written — case and accents significant — as byte
ranges, in order and never overlapping. Each is the **leftmost-first** match
from where the last ended: the match that starts leftmost, and of those
starting there the one a backtracking reading reaches first — alternatives
left to right, a greedy quantifier's most repetitions first and a lazy one's
fewest — with one rule a backtracking reading lacks: an iteration of a
repetition past the ones its count requires that consumes nothing fails
rather than repeating, so `(a*)*` and `(a|)*` end, and `(|a)*` over `a`
takes the `a`. A match that covers no character is no hit, and the next
search starts one character past it, so a pattern that matches only the empty
string (an empty pattern, `a*?`, `\b`) finds nothing, and `|a`, whose
preferred match is empty, finds nothing either. `^` and `$` hold at the
line's start and end. `\b` holds at the line's UAX #29 word boundaries — the
ones `word_boundaries` returns and `whole_word` reads, so at both ends of a
non-empty line and between two punctuation marks, and not inside `can't` or
`3.14` — and `\B` everywhere else. `\d` is `General_Category` `Nd`, `\s` is
`White_Space` and `\w` is UTS #18 Annex C's word class (`Alphabetic`, `Mn`,
`Mc`, `Me`, `Nd`, `Pc` and `Join_Control`), each compiled by the crate's
`build.rs` from the vendored Unicode 17.0.0 tree rather than read from the
toolchain's `char` methods, and `\D`, `\W` and `\S` are their complements; a
bracket class matches a character one of its members names, `[^…]` one none
of them names, and `.` any character.

The tree compiles into a Thompson automaton: a state for each literal, class,
`.` and assertion, a split for each alternation and each quantifier's choice,
and one match state, with a counted repetition written out — `x{n,m}` as `n`
copies of `x` and `m − n` nested optional ones, `x{n,}` as `n` copies and a
loop — and an optional iteration of an `x` that can match without consuming
entered by a second way, the states of `x` it passes before it reads written
again, from which a way out of `x` fails. `MAX_PATTERN_STATES` (8 192, a row
of `bounds_ledger.rs`) caps the program, `SearchPattern::states` is its size,
and a pattern past the cap is refused whole with `ProgramTooLarge` at offset
0, the compiler stopping as it reaches the cap. The matcher simulates the
program in lockstep over the line's characters, keeping at each position the
threads waiting to read in priority order and entering each state at most
once there, and finds every hit of the line in that one pass: the search
after a match runs behind the one before it and is discarded if that one's
match is replaced, so `x*y|x` over `n` `x`s is `n` hits after reading the
line once. `SearchPattern::matches_counted(line)` returns the same hits with
a `Stats` counting `pattern_states_entered`, every state the simulation
entered: at most `states()` times one more than the line's length in
characters, whatever the pattern — `(a*)*b`, `(a|aa)*c` and `(x+x+)+y` over a
line that never matches included.

**On a page.** `TextPage::search_pattern(&pattern, &SearchOptions)` finds a
pattern under the search options' three switches, which mean for a pattern
what they mean for a needle. Each line is read in the form the options fold
the page into — the form `search_with` keeps and reads — and the pattern is
folded to meet it: `SearchPattern::parse` compiles four programs, one for each
fold, and `MAX_PATTERN_STATES` holds the largest, so whether a pattern parses
never depends on the options; `SearchPattern::states` is the largest's size
and `matches` runs the one that folds nothing. In a fold, each character the
pattern names becomes its **image**: lower-cased on its own
(`char::to_lowercase`, what `str::to_lowercase` gives a glyph of one
character) unless case is significant, then its diacritics removed as
`fold_diacritics` removes them unless they are — one character, several in a
row (`İ` lower-cased is `i` and U+0307) or none (U+0301 without diacritics). A
literal matches its image. A class matches one character that is a member's
image of one character, or the several characters a member's longer image is,
the longer image first — so `[A-Z]` searched without case matches every
capital's lower case, `[é]` without diacritics is `e`, and `\w` without
diacritics matches `آ`, which folds to an alef and a madda that is no
diacritic, as one character. `[^…]`, `\D`, `\W` and `\S` match one character
that is no member's image of one character: the complement is taken after
folding, so `[^a]` without case does not match `A`, which the folded text
holds as `a`. Images come from the lists of what each fold changes — every
character `char::to_lowercase` changes, which the crate's `build.rs` writes
from the build's own lower-casing, since that is the lower-casing the text
gets, and the diacritic tables — never by walking a range's characters; a
class with longer images reads the rest of one in a state for each further
character of its longest. `whole_word` is `\b(?:P)\b` around the pattern: a
thread starts only at one of the line's UAX #29 word boundaries and a match is
taken only at one, the boundaries `\b` reads and the form keeps, so the two
never disagree and the switch adds no state. A line's hits are its
leftmost-first matches, never overlapping, a match that covers no character
being no hit, each mapped back to the glyphs it covers by `search_with`'s
cursor: one quad a hit, in the order the lines are read. A pattern of
literals — a needle with each metacharacter escaped — finds `search_with`'s
quads for that needle, with one difference: `search_with` lower-cases its
needle whole, and `str::to_lowercase` ends a word's capital sigma in `ς`,
where the page, folded a glyph at a time, holds `σ`; a pattern folds a
character at a time, as the page is folded, and finds the page's word. A
malformed pattern is `SearchPattern::parse`'s `PatternError`, before any page
is read, and never an empty answer (ruling 10).
`search_pattern_counted` returns the same quads with a `Stats` counting what
`search_counted` counts — `text_forms_built`, `word_boundaries_computed`, and
`search_steps`, here the boundary cursor's and the mapping's steps — and
`pattern_states_entered`, at most `states()` times one more than each line's
length, summed over the lines.

```rust
let pattern = SearchPattern::parse(r"\br[eé]sum[eé]s?\b")?;
let options = SearchOptions { diacritic_insensitive: true, ..Default::default() };
for quad in page.text().search_pattern(&pattern, &options) { /* … */ }
```

### Document search

`Document::search(needle, &DocumentSearchOptions)` searches the whole
document's text and hands back a `DocumentSearch`, a cursor through its hits
([design](../design/document-search.md)). The page text is each page's
`Page::text()`, every line in logical order (ruling 14), so a right-to-left
phrase is found as it is read, a line continued on the next page included.
Each glyph reads as its piece of the page's kept form in the fold its
`SearchOptions` name, so case, whole word and diacritics behave as on one
page. Between two lines stands one of three joins: a **boundary** no hit
crosses; a **hyphen join**, where `tinker_pdf_content::plain::hyphen_join` —
the rule `PlainTextOptions::rejoin_hyphens` rejoins by — joins them, the
hyphen removed; or **one space**, which belongs to no glyph. White space at a
line's ends is set aside wherever the options join lines there, so a phrase
broken across lines reads with one space in it. Three switches, each off by
default:

- **`keep_lines`** — every line's end is a boundary, and each line is read as
  drawn; with `keep_hyphens` beside it, the hits on a page are `search_with`'s
  there, quad for quad.
- **`keep_paragraphs`** — every block's end is a boundary, and so every
  page's.
- **`keep_hyphens`** — no line is rejoined at a hyphen, and a soft hyphen is
  a character like any other; without it every U+00AD is removed from what is
  read.

A run's hits are chosen as a line's are on one page — the page search's own
matcher, `tinker_pdf_content::Needle`, stepped across lines and pages, and the
same two overlap rules — and whole word reads UAX #29 boundaries of the joined
text. `next` (the cursor is an `Iterator`) returns the first hit that starts
at or after the cursor's position and moves it to the hit's end; `previous`
returns the last hit that ends at or before it and moves it to the hit's
start; `seek` moves it to a `SearchPosition` — the document's start or end, a
page's start, or a hit's start or end. So `next` after `previous` returns the
hit again, and the hits backwards from the end are the hits forwards in
reverse. A scan starts only at a chunk start no qualifying occurrence crosses,
or a run's start, and a page is extracted only when the scan reaches it: a
forward search reads the pages up to its hit, and the cursor keeps the few
pages it stands on.

A `SearchHit` carries its place — for page text, `HitPlace::Pages`, each page
it covers with a quad for each line, `TextLine::span_quad` over the glyphs it
covers, the page search's own quad — the text it covers as stated, up to
`HIT_CONTEXT` characters before and after it on its first and last lines, and
its start and end positions. A needle that is empty, or that folding
empties, finds nothing. A document no password has opened is not read: the
search finds nothing in it and `unsearched()` names it, with
`UnsearchedReason::PasswordRequired` or `UnsupportedEncryption` (ruling 10).

**The sources beside the page text.** `DocumentSearchOptions::sources`, a
`SearchSources`, says which of a document's sources are read — every one by
default, `SearchSources::PAGES` the page text alone — and they are read in a
fixed order, so the hits have one order and `previous` crosses from one to
the one before: the page text, then each page's annotations in `/Annots`
order, the form fields, the outline depth first, and the attachments in name
order. Each of a source's strings is a run of its own, its lines split at line
ends and its characters folded one at a time as a page's glyphs are, the keep-
options joining its lines as they join a page's:

| Source | Strings | `HitPlace` |
| --- | --- | --- |
| `annotations` | `/Contents`; `/RC`'s character data, each end of an XHTML block or line break a line's end, so no tag is ever found; `/Subj`; and a markup annotation's author, `/T`. A pop-up's text is its parent's and is read there | `Annotation { page, index, rect, text, range }` |
| `form_fields` | a field's text value, or each value a list box holds; a button's state and a signature are no text | `FormField { name, widgets, value, range }` |
| `outline` | every item's title | `Outline { path, titles, range }` |
| `attachments` | an attachment's name, its file name where it is not the name, and its description | `Attachment { name, text, range }` |

`range` is the bytes of the string the hit covers as the string states it —
for `/RC`, in its character data — and `AnnotationText` and `AttachmentText`
name which string. What a document's annotations say is read up to 256 MiB, a
text counted for each annotation that has it: past that, `unsearched()` names the
first page whose annotations are not searched, `UnsearchedReason::Annotations`,
and the rest of the document is.

**Attached documents.** With `SearchSources::attached_documents`, after the
document's own sources, each attachment is read through the stream reference
`Document::attachments` hands back and decoded under the stream decoder's
ceiling; bytes that begin `%PDF-` within their first kilobyte are opened with
`Document::open`, the empty password tried where they are encrypted, and
searched by a search of their own with the same options, in name order and
depth first, one held open at a time. Every hit found there carries the
attachments it was found under in `SearchHit::attachment_path`, outermost
first. Any other bytes are no document, and their contents are not searched.
Three caps bound it: `MAX_ATTACHMENT_DEPTH` levels of attached document,
`MAX_ATTACHMENT_BYTES` of decoded bytes each and `MAX_SEARCHED_ATTACHMENTS` read
in one search at every level; each attachment a cap, a password or an
unreadable stream stops is named in `unsearched()` with its path and its
`UnsearchedReason` — `TooDeep`, `TooLarge`, `TooMany`, `PasswordRequired`,
`UnsupportedEncryption` or `Unreadable` — once however often the cursor passes
it (ruling 10).

```rust
let options = DocumentSearchOptions { keep_paragraphs: true, ..Default::default() };
for hit in doc.search("quarterly results", &options) {
    if let HitPlace::Pages(pages) = &hit.place { /* each page, its quads */ }
}
```

The content crate's doors it reads are each usable alone:
`SearchOptions::fold`, `TextPage::folded_lines` and `folded_pieces`, which is the
same with nothing lent of the page, `Needle`, `TextLine::span_quad` and
`plain::hyphen_join`.

`tpdf grep <needle> <file.pdf>...` runs the search from the command line, a
wrapper over `Document::search` (ruling 11): `--case-sensitive`,
`--whole-word` and `--ignore-diacritics` are the page search's options,
`--keep-lines`, `--keep-paragraphs` and `--keep-hyphens` the joins,
`--sources` a comma-separated list of `pages`, `annotations`, `fields`,
`outline`, `attachments` and `attached` or `all`, the default, and
`--password` opens an encrypted file as the reading verbs do, the empty
password tried otherwise. Each hit is one line,
`<file>:<place>: <before>[<hit>]<after>`; a file that does not open and each
attachment the search did not read are named on standard error; and the
status is 0 for a hit with everything read, 1 for none, and 2 when anything
could not be read. `tools/tpdf/src/grep.rs`'s tests run it over `testdata/`:
`page 3 of 3` once, on `simple-text.pdf`'s third page, `Chapter 1` once, in
`outline-3level.pdf`'s outline, and the two encrypted fixtures named when no
password is given.

### The text index

`TextIndex` is a full-text index over many documents
([design](../design/text-index.md)): `TextIndex::new(&IndexOptions)` makes an
empty one and `add(&Document)` adds a document's words and hands back its
`DocumentId`, the documents counted from 0 in the order added.
`IndexOptions` holds the fields of `DocumentSearchOptions` that decide a
document search's text — its `SearchOptions` fold, `keep_lines`,
`keep_paragraphs` and `keep_hyphens` — and `IndexOptions::search_options`
is the search that reads the same text: the page text alone, read by one
walk of the joined text both share, so an index and a cursor built with the
same options read the same lines, joins and fold. `whole_word` is ignored,
since every term is a whole word.

- **A word** is a segment of that text between two UAX #29 boundaries,
  computed a chunk at a time as a whole-word search computes them, that holds
  a letter or a digit — the segments `TextLine::words` keeps — and the space
  and punctuation between words take no position. A word a hyphen join mends
  across a line or a page is one word.
- **A term** is a word in the search's fold: lower-cased unless case is
  significant, its diacritics removed where they are not.
- **A position** is a word's ordinal in its document from 0, over every page;
  **a run** is a stretch no boundary cuts, a line with `keep_lines`, a block
  with `keep_paragraphs`, otherwise the document, counted from 0.
- **A word's place** is kept in its document's word table:
  `TextIndex::word(document, position)` answers an `IndexedWord` with its
  page (its first glyph's), its run, its text as the page states it — a
  hyphen a join removed left out — and, as `PageQuads`, a quad for each line
  it lies on, the quad a search hit over the same glyphs carries, so a word
  mended across a page break is boxed on both pages.

The dictionary is a trie over the terms' scalar values, its children sorted,
so a term costs its length in nodes however many terms it holds, and its
nodes in order are the sorted dictionary. A document's words are read whole,
then sorted by term once and merged into the dictionary, each term's
positions appended; documents are added in order, so every term's postings
stay in document and position order and nothing is sorted again.
`TextIndex::postings(word)` folds `word` as the index folded its terms and
answers where that term stands, each `Posting` its document, its page and its
position, in that order, and nothing for text that folds to no word or to
more than one; `terms()` lists the dictionary, sorted by scalar value;
`documents()` and `word_count(document)` count what it holds. Nothing in it is
hashed, so an index of the same documents is the same on every target, and
it is `Send` and `Sync`.

A document no password has opened, or encrypted with a handler this build
does not implement, is refused as `IndexError::Unreadable` with the reason a
document search names, and one of more than `MAX_DOCUMENT_WORDS`, 2^22,
words as `IndexError::TooManyWords`; either leaves the index as it was,
since nothing is added until the whole document is read.
`TextIndex::add_counted` counts what an addition did: the page count, each
page's lookup and text, and the words read (`Stats::index_words`), the
postings written (`index_postings`) and the dictionary's nodes entered
(`index_term_steps`) — at most `2W + C` of the last three for `W` words of
`C` scalar values.

`TextIndex::query(&Query)` answers a typed query — no string syntax — as
`IndexHit`s. A `Query` is `Term(word)`, `Phrase(words)`,
`Fuzzy { term, distance }`, `And(queries)`, `Or(queries)`,
`Not { include, exclude }` or `Near { left, right, within }`;
each string is folded as the index folded its terms and must be one word, the
segment `TextLine::words` keeps, so space or punctuation beside it is passed
over. A **match** is a set of word positions of one document, on the page its
first word stands on, and each operator makes its matches by merging its
operands' sorted lists:

- **`Term`**: one match for each posting of its term.
- **`Fuzzy`**: the matches of every term at most `distance` edits from its
  term — Levenshtein's distance over scalar values, insertions, deletions and
  substitutions of one value each, a transposition two — merged. The terms
  are found by the term's Levenshtein automaton, simulated as its rows and
  walked over the trie: each node entered carries the distances from its
  prefix to each prefix of the term, a node whose least distance is past the
  term's is not entered, and a node that ends a term within it contributes
  that term, so the walk enters exactly the prefixes within the distance of a
  prefix of the term and finds exactly the terms within it.
- **`Phrase`**: one match for each place its words stand at consecutive
  positions, in order, all in one run — across a line, a hyphen join or a page
  break where the options join them, as a document search's cursor reads them,
  and never across a boundary a keep- option puts there.
- **`And`**: on each page where every operand has a match, one match holding
  every operand's words on that page; **`Or`**: every operand's matches, a match
  two make kept once; **`Not`**: the matches of `include` on pages where
  `exclude` has none. The boolean operators combine on the page because a hit
  names a page; a caller after documents groups the hits by document.
- **`Near`**: for each match of `left` whose words are in one run, the nearest
  match of `right` in that run sharing none of its words — the distance the
  fewest positions between a word of one and a word of the other, on either
  side, at most `within` — the earlier of two at one distance, merged with it
  into one match. A match of `left` with none is no match.

Hits come in document, page and first-position order, two of one first
position by their words compared as sorted lists — a total order every target
reproduces, with no ranking. `IndexHit { document, page, words }` holds each
word as a `HitWord { position, page, text, quads }` read from the word table,
so a hit's boxes are its words' boxes, a word mended across a page boxed on
both. A `Near` past `MAX_PROXIMITY`, 1 000 positions, and a `Fuzzy` term
past `MAX_EDIT_DISTANCE`, 2 edits, are refused as
`QueryError::OverCap { asked, cap }`, a string that folds to no word or to
more than one as `QueryError::NotOneWord`, naming it, and an `And`, `Or` or
`Phrase` holding nothing as `QueryError::Empty`; a refused query reads
nothing. `TextIndex::query_counted` answers as `query` does and counts each
prefix an error-tolerant term's walk entered (`Stats::fuzzy_prefixes`).

### Comparing two documents

`Document::compare_text(&new)` says what changed in the text from one document
to another; where two documents look different is `Document::compare_visually`'s to
say ([rendering](rendering.md), "Two pages compared by their pictures"). It answers
with a `Comparison`: its `changes`, each a
`ComparisonChange` of a `ChangeClass` — `Insert`, `Delete`, `Replace`, `Move` or
`Format` — with its two sides, `old` and `new`. A `ChangeSide` has the words as
its document reads them, and the `regions` they are drawn in, each a
`ChangeRegion`: a page and a quad in that page's default user space, one for
each stretch of the change along a line. The side that has no words has the
`place` they would stand instead, a quad of no width at the end of the word
before, or at the start of the word after where none is before
(`known_edits_are_found` holds the words of every change of its generated pairs
to the edits made, each region to the characters under it, and each place to
the word it is beside). A document `Document::readable` refuses is not
compared, and `CompareError::Unreadable` names which of the two it is and why
(`a_locked_document_is_refused`).

**What is compared.** The pages are read once each, by
`Document::inferred_pages`, into three flows, and each flow is compared with
the other document's:

- **The text** runs on from the foot of one page to the head of the next, so
  words that are only set on another line or another page are no change. An
  untagged document's is in the order inferred for its pages. A tagged one's
  is in its structure tree's, on whichever pages the tree puts it, and what no
  element claims stands after what is before it on its page
  (`a_tagged_document_is_read_in_its_trees_order`). An `/ActualText`, an
  element's or a span's, is read for what it replaces and stands on those
  glyphs: letter for letter where there are as many of each, and otherwise
  where the two read the same, all that lies between on every glyph there. It
  is read once for an element over several pages, and one that replaces a
  picture is compared with no region
  (`a_stated_text_is_compared_where_its_glyphs_are`,
  `a_stated_text_stands_on_what_it_replaces`).
- **The notes** at the foot of the pages run on from page to page too, apart
  from the text, so a note that goes to another page with its mark is no
  change (`notes_are_compared_with_the_notes`).
- **The lines that stand on the pages** run through neither: running heads and
  feet, page numbers, what an `/Artifact` scope draws, and a block no order was
  found for. A line is compared with those of the pages that have its page's
  text in the other document, so a text that grows by a page has no head more,
  and a line changed on many pages is one change with a region on each
  (`a_running_head_changed_is_one_change_on_every_page`,
  `a_line_missing_from_one_page_is_a_change`). A number in such a line that
  goes up as the pages do, in digits or in roman numerals, is the page's, and
  one after it that says how many pages there are is the document's: each is
  the same as the other document's there whatever it is
  (`a_number_that_goes_up_with_the_pages_is_theirs`). A document of a page or
  two does not say whether a line in a margin runs. What a page's end leaves
  alone there of a paragraph is the text's where a sentence says so, open at
  the foot of the one page and going on at the head of the next
  (`known_edits_to_a_short_document_are_found`,
  `a_sentence_goes_on_at_the_head_of_a_page`,
  `a_sentence_is_open_at_the_foot_of_a_page`).

A block the two documents read in different flows — a title that stands in the
margin of a two-page document and is the text's in one of three — is compared
with the one it is, where the two share more than half of the longer one's
words (`a_block_read_two_ways_is_one_block`). The changes are in the new
document's order, those of the text first, then the notes', then those of the
lines that stand on the pages: a stretch that moved before what was edited in
it, and a deletion before what the word it stood before is part of.

**What a word is.** A flow is cut into words by this rule, and two words are
the same where their spellings are:

- A word is what stands between two word boundaries of UAX #29 and is not
  white space. So a mark of punctuation is a word, `3.50` is one, and a Han
  character, a Hiragana letter or a Thai one is one, while a stretch of
  Katakana is one word (`a_text_without_spaces_is_compared_by_the_character`).
- Two words are apart too where the pen moved on past the first by more than
  the gap `TextOptions::insert_spaces` reads as a space with none drawn, and
  where a line ends; between two characters of a script that sets no spaces,
  only by an em or more, and never where a line ends inside a block.
- A hyphen at a line's end belongs to the line where the rule
  `PlainTextOptions::rejoin_hyphens` rejoins by says so, and the word it cuts
  is one word without it, with a region on each line
  (`a_word_cut_at_a_lines_end_is_whole`). It is the words' own where either
  document has the same two halves with a hyphen between them inside a line
  (`a_hyphen_of_its_own_is_kept_at_a_lines_end`).
- A word is spelled by its characters: a ligature form is its letters,
  canonically equivalent sequences are one, and a character that draws nothing
  and changes nothing drawn — a soft hyphen, a zero-width space, a mark of
  direction — is no part of it. Case, accents, and the kind of a hyphen or of
  a quotation mark count (`a_word_is_its_spelling`,
  `a_text_is_numbered_by_its_spelling`).

**Which changes.** They are the fewest words deleted and inserted that make
the one text of the other: words deleted and inserted at one place are
replaced, and all others are deleted or inserted (`the_edits_are_the_fewest`).
Where several choices are as few — `very` put in before a `very`, or after it —
two changes that can be one are one, and a change stands where its two ends
are the best places to cut a text: at a block's start before a sentence's, and
that before a word's (`changes_that_can_meet_are_one`,
`a_change_stands_where_a_text_is_cut`). A block that only goes on with a
sentence, at the head of a page or of a column, starts nothing
(`a_sentence_goes_on_over_a_page_and_a_column`).

**What moved.** A flow is compared in one order, so a paragraph that changed
places is deleted in the one document and inserted in the other, but for the
words of it that are found by chance in what stands there instead: those in no
two sentences that share more than half of the longer one's words there, and
fewer than what was changed on either side of them. The sentences, and the
blocks no sentence ends in, that have none of the other document's in their
place are looked for among its others that have none
(`paragraphs_in_another_order_are_moved`). Two are one text where they share
more than half of the longer one's words, and so are several that stand beside
each other in both. What a document says again and again goes with the text
beside it, and where it moves alone the first of several goes to where the
first is (`a_text_said_twice_is_moved_as_often`). Such a stretch is one `Move`,
whose two sides are the whole of it. It is compared with itself, so what was
edited in it is a change of its own, and what it was moved past is compared as
if it were not there (`moves_and_format_changes_are_classed`). A stretch moves
where it has four words or more, two or three being said twice by chance
(`a_sentence_moves_and_a_few_words_do_not`), or is a whole block, the same in
both, that took the place of nothing and left its own to nothing
(`a_heading_moves_alone`). Text that went into a note, or out of one, is moved
too, but for the last of its page, which stands where the page's notes do
(`a_paragraph_made_a_note_is_moved_from_where_it_stood`); and so is a line that
stands on a page, or a block of the text that was one, where neither page has
the other's text (`a_line_that_stands_on_another_page_is_moved`). A page moved
with its head and its number is its text moved and nothing else
(`a_page_moves_with_its_head_and_number`).

**What is set another way.** The words both documents have are compared, letter
by letter, by how they are set: the font, by its `/BaseFont` without the tag of
a subset; the size it comes to on the page; and the colour the engine paints it
in, the fill's, or the stroke's for text that is only stroked. Two sizes no
more than 0.07 apart, which rounding to a printer's dots leaves, are one, and
so are two colours no channel of which is more than 2 of 255 apart
(`one_look_stated_two_ways_is_no_change`,
`what_no_reader_tells_apart_is_one_format`). Words one after the other that went
from one format to one other are one `Format` change, whatever was edited
between them (`a_text_set_in_another_face_is_one_change`), and a word only a
part of which did is changed whole
(`a_part_of_a_word_set_another_way_is_the_word`). Each side's `format` is a
`ChangeFormat`: the font's name, the size, and the colour, which is `None` for
text painted with a pattern and for text that is not painted. A running head set
another way is one change with a region on each page
(`a_running_head_set_another_way_is_one_change`).

**What it costs.** The search for the fewest goes through at most
`MAX_EDITS_SEARCHED` words deleted and inserted at once. Two texts further
apart are held equal first where a stretch of eight words stands once in each,
in one order, and what lies between two of those is searched by itself; a part
that is still further apart is cut where the search had come furthest and
searched on from there. So the steps are bounded for each word however little
the two share (`unrelated_texts_cost_no_more_than_the_bound`), the changes are
changes between the two documents all the same, and
`CompareWarning::NotTheFewest` says how often a part was cut
(`unrelated_documents_are_compared_and_the_cuts_said`). A sentence that may
have moved is compared with one other, the one that shares most of the words
and pairs of words that stand once among each document's changed sentences, and
with the ones beside a stretch found, so finding what moved costs a few
comparisons of each word at most. A document's pages are read until it has
`MAX_COMPARED_WORDS` words, and `CompareWarning::TooManyWords` names the first
page not read (`a_page_past_the_limit_is_not_read`).

**Revisions.** A revision of a file is a document like any other, so
`doc.at_revision(n)?.compare_text(&doc)` says what was changed in the text
since revision `n` was saved: the same changes that the two texts have as two
files, and with no other password where the file is encrypted
(`a_revision_is_compared_with_the_document_as_it_is`).

**The report.** `Comparison::serialize` writes a comparison out in a
`ComparisonFormat`:

- **`Json`** says all of it: an object of its `format`,
  `tinker-pdf/comparison`, its `version`, `COMPARISON_FORMAT_VERSION`, its
  `changes`, one a line, and its `warnings`. A change has a `class` and its two
  sides, and a side its `text`, its `regions` and, where it has one, its
  `place` and its `format`, by the names the types give them
  (`a_comparison_is_one_json_object` pins every key). A page is counted from 0,
  and a quad is its eight numbers at three decimals: the upper left corner, the
  upper right, the lower left and the lower right.
- **`Text`** is lines to be read. A change begins with where it is and what it
  is, `page 2, now page 3: replaced`, its pages counted from 1 and those of the
  new document given where they are others; then come the words of the old
  document after `- ` and those of the new after `+ `, or once after two spaces
  where both have the same; and for words set another way, how each document
  sets them. The warnings are the last lines, and a comparison with no change
  is `nothing changed`. A control character is U+FFFD, so the words of a file
  tell a terminal nothing (`a_comparison_is_lines_to_be_read`).

```text
page 1: replaced
- first
+ fifth
page 1: deleted
- of heating
page 1, now page 2: set another way
  Either party may end this lease.
- in Helvetica 12 #000000
+ in Helvetica-Bold 12 #000000
```

`reports_and_annotations` reads both forms back to the edits its generated
pairs were made with, and `COMPARISON_FORMAT_VERSION` changes when a key
changes meaning or goes away.

**The changes marked on the pages.** `Comparison::annotate` adds the changes to
one of the two documents as annotations, through an editor over it, and answers
with a `ChangeMark` for each: the change, the page and the annotation. Words the
document has are under a `Highlight`, one on each page they are on, over all of
their quads there. Where only the other document has words there is a `Caret` at
their place, and so there is for words drawn with no width a highlight would show
(`only_what_is_on_a_page_is_marked`). A caret stands as its line does, on its
side beside a line that runs up the page (`a_caret_stands_as_its_line_does`).
Green is inserted, red deleted, orange replaced, blue moved and violet set
another way, light over words and darker for a caret. A mark's `/Contents` is
what the `Text` report says of its change, each line cut at 400 characters
(`a_note_is_short`), and its `/Subj` the class in words. It has no author and
no date, which are the caller's to add. The marks of a page stand in the changes'
order, so an edit made to a stretch that moved lies over it. They add no text to
the page, and either document with its changes marked is a strictly valid file,
saved as an update or written anew (`reports_and_annotations`). A mark is given
no structure element, so a tagged document that claims PDF/UA does not keep to it
once it is marked.

```rust
let old = Document::open(std::fs::read("contract-1.pdf")?)?;
let new = Document::open(std::fs::read("contract-2.pdf")?)?;
let comparison = old.compare_text(&new)?;
for change in &comparison.changes {
    for region in &change.new.regions { /* a page and a quad */ }
}
print!("{}", comparison.serialize(ComparisonFormat::Text));
let mut editor = new.editor();
comparison.annotate(&mut editor, ComparedDocument::New);
std::fs::write("marked.pdf", editor.save(&WriteOptions::default()))?;
```

`tpdf compare --text <old.pdf> <new.pdf>` compares two files from the command
line, a wrapper over these calls (ruling 11). It prints the `Text` report, or
the `Json` one with `--json`. `--password` opens whichever of the two is
encrypted, and with one file, `--revision N` compares revision `N` of it with the
file as it is (`a_file_is_compared_with_a_revision_of_it`). `--mark old` or
`--mark new`, with `--out FILE`, writes that one of the two with the changes
marked and prints no report, only what was written, what the comparison warns of
and how many changes have no place in that file (`what_is_not_marked_is_said`).
The file is saved as an update, so it begins with the bytes it had: a signature
over them covers what it covered, and an encrypted file stays encrypted
(`either_file_is_written_with_the_changes_marked`). The status is 0 when nothing
differs, 1 when something does, and 2 when the two were not compared or the file
was not written, for a reason given on standard error; `--quiet` leaves only the
status. The report is the facade's over pairs of the committed fixtures, in
either order and either form (`the_report_is_the_facades_over_the_fixtures`), and
over the two versions of a lease in `testdata/versions/` it is the edits the
second was made with, word for word (`two_versions_of_a_lease_are_compared`), as
`tools/tpdf/src/compare.rs`'s tests hold.

### Link detection

`Page::detected_links()` finds the links a page's text writes and reports
each as a `DetectedLink`: its `kind` (`DetectedLinkKind::Url`, `Www` or
`Email`), its `text` as the page writes it, its `target`, and a `Quad` for
each line it lies on, covering its glyphs there as a search hit's quad does,
in user space. It reads `Page::text`, so lines are in logical order, and
finds links in reading order, none inside another.

- **A URL with a scheme** — a scheme of two characters at least, beginning
  with a letter and not preceded by a letter or a digit, then `://` and a
  host beginning with a letter or a digit — targets its text.
- **A URL from `www.`** — not preceded by a letter, a digit, `.`, `-`, `_`,
  `/` or `@`, then a domain of two labels at least — targets `http://` and
  its text.
- **An e-mail address** — a local part of letters, digits, `.`, `_`, `%`, `+`
  and `-`, then `@` and a domain of two labels at least whose last holds a
  letter and two characters — targets `mailto:` and the address; a
  `mailto:` written before it is part of the link.

Letters and digits are Unicode's, so an internationalised domain or path is
found as written and its target keeps the characters outside ASCII. A URL
runs over every character but white space, those RFC 3986 keeps out of a URI
(`<`, `>`, `"`, `` ` ``, `{`, `}`, `|`, `\`, `^`), quotation marks and the
ideographic punctuation that closes a phrase; then what ends a sentence is
left out from its end — `.`, `,`, `:`, `;`, `!`, `?`, `'` and `*` — and a
closing bracket it holds more of than of its opener, so `(see
https://example.com/a)` is `https://example.com/a` and a URL ending
`_(disambiguation)` keeps its own bracket.

A block's lines are one paragraph, so a link runs on across a soft line
break, onto the next line of its block, the break no part of it: a URL whose
line ends in `-`, `_`, `~`, `&`, `=`, `%`, `+` or `#`, or in `/`, `?` or `:`
where the next line's first word holds `/`, `?`, `=`, `&`, `#` or `%` — the
rest of a path or a query; and an address whose line ends at its `@` or at a
`-` in its domain, where the next line's first word makes it whole. Nothing
else runs on: a dot ends a sentence as often as it splits a host, so a link
ending a line before the next sentence stays the link it is, and one broken
at a dot is found only as far as the break.

`create_links(&mut DocumentEditor, page, &links)` writes a page's detected
links as link annotations through the editor (12.5.6.5), and answers a
`LinkOutcome` for each, in their order. A link written is
`LinkOutcome::Created`, with its annotation's reference: live over its quads,
its `/QuadPoints` a quadrilateral a line, the corners counter-clockwise from
the lower left as Table 173 orders a link's, its `/Rect` the smallest
rectangle holding them, no border (`/Border [0 0 0]`), printing, and a
`/URI` action opening its target — `mailto:` and the address for an e-mail
address (12.6.4.7), and the URI RFC 3987 maps it to for one with characters
outside ASCII. A link is `LinkOutcome::Covered` and not written where a
link annotation already on the page covers its text: where the centre of any
of its quads lies in a region a link makes live, its `/QuadPoints`, or its
`/Rect` where it has none a reader uses (`DocumentEditor::link_regions`).
The links a run writes count among them, so a second run, on the same editor
or on the saved file, writes nothing. A target with a character no IRI has —
U+FFFD, a control character — stands for no URI and is
`LinkOutcome::NotAscii`, reported and not written, and a link none of whose
quads is a box of finite numbers `LinkOutcome::NoArea`. The editor's own door
is `DocumentEditor::add_uri_link`, which builds the annotation from the quads
and the URI and adds it through `add_annotation`.

### Words and word boxes (UAX #29)

`TextLine::words()` returns the line's words as `TextWord`s — the word's
`text`, its `quad`, and the range of `TextLine::chars` it covers — on
**UAX #29's default word boundaries**, not on spaces. `can't`, `3.14` and
`a_b` are one word each, `e.g.` is `e.g` and a full stop, a combining accent
stays with its letter, and a regional-indicator pair is one flag. The spaces
and punctuation between words are segments too, and are not returned: a
segment is a word when it holds a letter or a digit (`Word_Break` `ALetter`,
`Hebrew_Letter`, `Numeric` or `Katakana`, or Unicode `Alphabetic` or
`Numeric`, which is how an ideograph is a word of its own).
`tinker_pdf_content::word_boundaries` is the unfiltered segmentation, and
`tinker_pdf_content::is_word` the test a segment is kept by.

The rules are the default ones, untailored, and UAX #29 names their limit:
scripts written without spaces between words need a dictionary, which this
build does not carry, so an unspaced run of Han breaks after every ideograph
and an unspaced run of Thai is one segment.

A word's `quad` is the union of its characters' quads **in the frame of the
line's own baseline**: the enclosing rectangle for upright text, and a turned
rectangle for a turned line, where an axis-aligned one would cover the
neighbouring words too. A boundary that falls inside one character — a
ligature UAX #29 splits — puts that character in both words, since its quad is
the only box either half has.

**Sentences.** `tinker_pdf_content::sentence_boundaries(text)` returns the
byte offsets of UAX #29's default sentence boundaries (§5.1, SB1 to SB998,
untailored), `0` and the text's length among them for any text but the empty
one. A sentence runs on past a full stop before a digit (`3.4`), between
capitals (`U.S.`), before a lower-case letter whatever punctuation and spaces
stand between (`the resp. leaders`), and before a comma, a colon or another
terminator. Otherwise it ends after its terminator — after `!` or `?` before
any letter, after a full stop before a capital or a letter of a script with
no case — and takes its closing punctuation, its spaces and a paragraph
separator with it. The annex names its limit: an abbreviation
before a capital, `Mr. Jones`, ends a sentence, since only a tailoring that
knows the abbreviation could say otherwise. It is linear in the text, a
hostile run of closing brackets and spaces after a terminator included.

The `Word_Break` and `Sentence_Break` tables are compiled from a third
vendored copy of the UCD (`crates/tinker-pdf-content/data/ucd`,
[THIRDPARTY.md](../../THIRDPARTY.md)) by the crate's `build.rs`, the way
`tinker-pdf-layout` compiles UAX #14's.

### Selection

`TextPage::hit(point)` answers the character nearest a point
([design](../design/selection.md)) as a `TextPosition { block, line, char }`
indexing `blocks()`, the block's `lines` and the line's `chars`, valid for
the page that answered it; its order is reading order. Points are in the
space the page's quads are in — default user space for `Page::text`, `y`
upward, `/Rotate` not applied — so a selection comes back in the space of the
points that made it. The distance is to the character's quad as a convex
quadrilateral, zero inside it or on its edge, compared squared; two quads at
one distance, as inside two kerned glyphs' overlap, go to the nearer quad
centre (the centre of `Quad::bounds`) and then to the character read first.
A point beside every line — in a margin, between columns, past a line's end
— hits the nearest character however far, so a drag from a margin starts at
its line's first character; a page with no character and a point with a
coordinate that is not a number hit nothing.

`TextPage::select(from, to, snap)` hit-tests both points and answers
`select_between` of the two positions, which takes positions directly and
answers `None` for one the page does not hold. The selection is every
character from the earlier position to the later, in reading order — blocks
in the page's order, which is the content stream's, lines in their block's
and each line's characters in its logical order (ruling 14) — whatever order
the two come in, a block between the two ends selected whole wherever it
stands on the page. `Snap::Character`, the default, keeps the ends on the
characters hit; `Snap::Word` moves the earlier end back and the later on to
the edges of the UAX #29 segment holding each, mapped to characters as
`TextLine::words` maps them, so `can't` is one unit and a space or a mark of
punctuation another, a character a boundary falls inside counting whole; and
`Snap::Line` moves them to their lines' first and last characters. A snap
never crosses a line. The `Selection` holds `start` and `end`, the ends after
the snap, and `quads`: for each line holding selected characters, its
characters put in order along the line — by where each quad's centre falls on
the direction from its first character's origin to its last's, or along a
lone character's lower edge — and each run of selected characters with no
unselected one of the line between them boxed by the smallest quad whose
sides run along and across its first character's baseline, as a word's box
is. So a turned line gets turned quads, a line wholly selected one quad, and a
selection ending inside a right-to-left word of a left-to-right line a quad
for the Latin text before the word and another for the part of the word read
first, which stand apart. Each `SelectionQuad` names its block and line; the
quads come line by line in reading order and within a line in order along
it. Every comparison is of numbers the page holds, ties broken by order, so
the answers are the same on every target.

**Copy.** `TextPage::selection_text(&selection)` is a selection's characters'
texts line by line in reading order, each line's in its logical order (ruling
14), and every line from the selection's first to its last joined by one line
feed, U+000A, with none after the last — so a selection of a whole page copies
`plain_text()` less its last line feed, the page's text putting no blank line
between blocks either. `TextPage::rectangle_text((x0, y0, x1, y1))` is the
characters inside a rectangle by the rectangle rule (option 8 of the
extraction options, `tinker_pdf_content::text::inside`): the centre of a
character's quad's enclosing rectangle inside it, edges included, and nothing
inside a rectangle with a coordinate that is not a number or whose far edge is
below its near one. They come in reading order and are joined as a selection's
are, a line holding none of them contributing nothing, so the clip, the table
reader and a copied rectangle agree on what a rectangle holds. A copy is the
characters the page draws: nothing is rejoined, folded or added.

**The frame.** A selection's points and a copied rectangle are in default user
space, in its units: the space the page's quads are in.
`Page::view_to_user(x, y, resolution)` carries a point on a picture of the
page — a render at `resolution` pixels an inch, `y` down from its top-left
corner, or word boxes in their frame — back into it, through the inverse of the
transform `Page::render` and `Page::word_boxes` place the page with: `/Rotate`,
the crop box's origin, the page's `/UserUnit` and the render's clamp for an
enormous page included, a resolution that is not a finite positive number being
72.
`Page::user_to_view` is its twin, carrying a point, or a quad's corners one at
a time, onto the picture. A rectangle drawn on a turned page's picture is
carried back corner by corner and its corners' least and greatest coordinates
taken, since a turn swaps which corner is which.

```rust
let text = page.text();
if let Some(selection) = text.select((72.0, 700.0), (300.0, 640.0), Snap::Word) {
    for highlight in &selection.quads { /* highlight.quad, in user space */ }
    println!("{}", text.selection_text(&selection));
}
let (u0, v0) = page.view_to_user(100.0, 200.0, 150.0);
let (u1, v1) = page.view_to_user(400.0, 260.0, 150.0);
println!("{}", text.rectangle_text((u0.min(u1), v0.min(v1), u0.max(u1), v0.max(v1))));
```

### Hyphen rejoining, opt-in

`plain_text()` reports what the page drew and never changes it; the parity
suite pins that. `plain_text_with(&PlainTextOptions)` is the sibling that may,
and with `PlainTextOptions::default()` it returns `plain_text()` to the byte.
With `rejoin_hyphens: true` it applies two rules, different in kind and
therefore counted apart in the returned `PlainText::hyphens`:

- **A soft hyphen, always.** U+00AD is discretionary — invisible except where
  a line breaks at it — so one ending a line is a word the producer broke,
  joined whatever follows (`soft_joins`), and one inside a line is a break the
  producer recorded and did not use. Every one is removed (`soft_removed`).
- **A hard hyphen at a line end, before a lower-case start.** U+002D or
  U+2010, after a letter, when the next line's first character has the
  Unicode `Lowercase` property (`hard_joins`). This one is an **inference**:
  a compound broken at its own hyphen (`well-` / `known`) comes back as
  `wellknown`, and nothing on the page says which it was — which is why it is
  opt-in and counted separately from the certain case. U+2011 NON-BREAKING
  HYPHEN, the dashes, the small and full-width hyphen-minus, a hyphen after a
  space, and a hyphen before a capital, a digit or an uncased letter are left
  alone.

A join joins consecutive lines in the order `plain_text()` emits them, block
boundaries included, because a word broken at the foot of one column
continues at the head of the next. `StructuredText::plain_text_with` applies
the same function to structure runs, with one consequence of what a run is: a
run holds no line ends, so a word hyphenated inside one paragraph already
reads `hyphen-ation` there and only its soft hyphens can be removed.

```rust
let joined = page.text().plain_text_with(&PlainTextOptions { rejoin_hyphens: true });
println!("{}", joined.text);
eprintln!("{} joins, {} of them inferred", joined.hyphens.joins(), joined.hyphens.hard_joins);
```

### Layout-preserving plain text

`plain_text()` writes a page one line per line and says nothing of where a
line stood. `Page::layout_text(&LayoutOptions)` is the other plain text
([design](../design/layout-text.md)): by default the page as a grid of
fixed-width cells, so that its columns and tables line up again in a
monospace face, and with `LayoutMode::Raw` the order the content stream drew
— the page read by `Page::text_with` with `content_order` set, each line's
text on a line of its own in the page's line order, with no grid.
`LayoutOptions` holds the mode, the `TextOptions` the page is read with, a
`pitch` and a `leading` in units of the page's space, each computed from the
page where `None`, whether diagonal lines are dropped, `drop_diagonal`, the
`line_ending` that ends every row, the `page_break` that follows every page of
a document, the `encoding` the text is written in and whether a character it
lacks is transliterated first, `transliterate`; it is `Copy`, and its
`Default` is the grid over `Page::text`'s reading, a line feed after
each row, a form feed after each page, UTF-8 and transliteration. The
returned `LayoutText` holds the `bytes`, the counts of characters the
encoding lacks that were transliterated, `transliterated`, and written as
`?`, `unencodable`, and the `warnings`; a page with no text is no bytes.

**Which text enters the layout.** A region is the extraction options' clip,
`TextOptions::clip` with `TextClip::Rectangle` (or `TextClip::CropBox`), so a
crop has one rule: a character is read where the centre of its box's
enclosing rectangle is inside the rectangle, edges included — in the grid the
em box, the one box the grid reads — and the grid is laid over what is kept,
its origin, pitch and leading the kept characters', while the raw mode writes
what is kept of each line (`layout_text.rs`'s
`a_region_crop_lays_out_only_the_region`, a two-column page cropped to its
right column). With `LayoutOptions::drop_diagonal` a diagonal line — one that
leans five degrees or more from both of the page's axes, by the grid's axis
test (`tinker_pdf_content::layout_text::diagonal`), a watermark set across
the page — is left out of the grid and of the raw mode, and the grid is laid
over the lines kept, as though the page drew no other: its origin, its pitch
and its leading theirs, a block's baseline step taken across the line left
out. A line on the y axis, vertical or turned a quarter turn, is no diagonal
line and is laid out down its column either way, and so is a line turned
less than five degrees, along its row; without the option a diagonal line is
laid out on the axis it leans nearer to (`diagonal_text_is_dropped_when_asked`).

**Lines and pages.** Every row, a blank one included, ends with
`LineEnding::Lf` (U+000A), `CrLf` or `Cr`, in the grid and in the raw mode.
`Document::layout_text(pages, &LayoutOptions)` writes each page of the range
in document order — its `Page::layout_text` — followed by its
`PageBreak::FormFeed`, U+000C, after each page, the last included, so a
document's text splits back into its pages, or by nothing with
`PageBreak::None`; a range past the last page is cut to it, a page with no text
writes no row and its break, and the warnings are each page's in order. One
page's `Page::layout_text` writes no break. `Document::layout_text_ranges`
lays several ranges out one after another as one text, which is what a list
of pages needs once a byte-order mark is written. `tpdf text --layout` writes
`Document::layout_text_ranges`' bytes for the pages listed, in the order
listed, a wrapper with no logic of its own (ruling 11): `--raw` for the raw
mode, `--pitch` and `--leading` in units of the page's space, `--eol lf|crlf|cr`,
`--no-page-break`, `--encoding <label>`, read by the facade's label lookup,
standard error saying how many characters the encoding lacked,
`--no-diagonal` and `--region <x0,y0,x1,y1>`, the rectangle in units of the
page's default user space, its corners in either order. It is refused
beside `--json`, `--xml`, `--html`, `--order`, `--tables`, `--regions` and
`--math`, which are other texts, and its own flags are refused without it.

**Encodings.** `LayoutOptions::encoding` is a `TextEncoding`, each held to the
published table its bytes come from: `Utf8`, with no byte-order mark, which
the Unicode Standard neither requires nor recommends for UTF-8 (§3.9, D92);
`Utf16Le` and `Utf16Be`, UTF-16 in that byte order after the byte-order mark
U+FEFF in it (§3.9, D91, and §3.10's encoding scheme with its mark), so an
unlabelled file says its own order — once, at the start of a document's text;
`SingleByte(…)`, the Encoding Standard's twenty-eight, through §9's
single-byte encoder over the indexes `tinker-pdf-xml` vendors and compiles —
an ASCII code point is its byte and any other the first index pointer that
maps to it plus 0x80, the arithmetic `SingleByte::char` decodes by,
`SingleByte::encode` (`tinker_pdf_xml::encoding`); and `MultiByte(…)` —
gb18030, GBK, Big5, EUC-JP, ISO-2022-JP, Shift_JIS, EUC-KR — through §10 to
§13's encoders over the indexes vendored beside them, `MultiByte::encode`: an
ASCII code point is its byte and any other the two bytes its pointer makes by
the encoding's arithmetic, or gb18030's four from its ranges, half-width
katakana, the yen sign and the overline as each Japanese encoding places them,
and ISO-2022-JP's escape sequences where the text changes character set, the
last back to ASCII. A character an encoding lacks is transliterated where
`LayoutOptions::transliterate` asks, as it does by default, and is otherwise,
or where no replacement is found, written as `?`, which every one of them maps
to itself, and counted in `LayoutText::unencodable`. An empty
text is no bytes in every encoding. `TextEncoding::for_label` is the Encoding
Standard's §4.2 lookup (`tinker_pdf_xml::encoding::lookup`): ASCII white space
trimmed and case ignored, `iso-8859-1`, `latin1`, `ascii` and `us-ascii`
naming windows-1252, as every reader of the same bytes decodes them, `utf-16`
naming UTF-16LE, and `replacement`, `x-user-defined` and a label the standard
does not give naming none. `SingleByte` and `MultiByte` are re-exported.

**Transliteration.** Two published tables give a character an encoding lacks
its replacement, both under the Unicode Licence v3 and compiled by
`tinker-pdf-content`'s `build.rs`, nothing read at run time
(`tinker_pdf_content::transliterate::replacement`): the decomposition
mappings of the `UnicodeData.txt` the content tree vendors, a character's
canonical and compatibility mappings applied until none applies — `ﬁ` to
`fi`, `²` to `2`, `…` to `...`, `é` to `e` and U+0301 — and CLDR's
`Latin-ASCII` transform, vendored in `crates/tinker-pdf-content/data/cldr`
(`THIRDPARTY.md`), whose rules with one code point for a source and no context
give the letters and punctuation the UCD does not decompose — `Ł` to `L`, `Ø`
to `O`, `ß` to `ss`, `“` and `”` to `"`, the dashes to `-`; a rule with a
context is read as its context-free twin where the file states one and not
at all where it does not. A character's full decomposition — the character
itself where it has none — is read a character at a time: one the encoding
holds is kept, a mark (`Mn`, `Me`) dropped, and any other replaced by its
`Latin-ASCII` rule where the encoding holds every character of the rule; the
result is written, and counted in `LayoutText::transliterated`, where no
character was left without one and it is not empty, and the character is
`?` otherwise. The decomposition is the full one, so ANGSTROM SIGN writes `A`
even in windows-1252, which holds `Å`, and OHM SIGN writes the Greek capital
omega where an encoding holds it and `?` where none does. No table
transliterates between scripts: a Cyrillic letter in a Latin encoding is `?`.
`tpdf text --layout` says on standard error how many characters it
transliterated and how many it wrote as `?`.

The grid is `tinker_pdf_content::layout_text::grid`, a function of a
`TextPage` and `GridOptions`:

- **Axes.** A line whose direction — its first character's origin to its
  last's, or the first em box's where those coincide — leans less than five
  degrees from the x axis is on it, `|dy| ≤ tan 5°·|dx|` with the tangent a
  constant (ruling 4), and likewise on the y axis; a diagonal line is laid out
  on the axis it leans nearer to, or left out where `GridOptions::drop_diagonal`
  asks. On the x axis a character's column is read
  from its own origin and its row from its line's first origin; on the y axis
  the two swap, so a column of text stands as a column of cells. A character
  is placed by its origin, never by its box, and the page is read with the em
  box whatever `TextOptions::boxes` says, so a box option moves no column.
- **The origin.** Column 0 is the smallest `x` read for a column and row 0
  the largest `y` read for a row, so a page's margins are not written.
- **Pitch and leading.** The pitch is the median em-box advance of the
  characters that are not white space on lines on the x axis, the lower
  middle value of an even count: on a page in one monospace face, its
  advance, Courier's 600 thousandths of an em making six points at ten. The
  leading is the median distance between consecutive baselines of one block
  on the x axis — two lines whose baselines are within half the larger of
  their sizes are on one baseline, as two cells of a table row are — and 1.2
  times the median size where no block has two. A caller's value that is not
  a finite positive number is computed instead, and either is at least one
  point. Rounding is `f64::round`, which IEEE 754 pins.
- **Width.** A character takes the columns UAX #11 gives its text: two for
  `East_Asian_Width` `W` and `F`, none for `General_Category` `Mn` and `Me`
  and UAX #29's `Format` and `ZWJ`, one for the rest, `A` included. A
  character of no width rides on the character before it in its line, in that
  one's cell, so a combining mark drawn as a glyph of its own stays on its
  letter. The table is compiled by the crate's `build.rs` from
  `EastAsianWidth.txt`, which the content tree vendors byte for byte as the
  unicode tree carries it, and `crates/tinker-pdf-shape/tests/ucd_version.rs`
  holds the two copies equal.
- **Collisions.** A row's characters are placed in the order of the `x`
  their columns are read from, ties in the page's order — so a collision on a
  right-to-left line, whose characters the page holds in logical order, does
  not swap two of its glyphs — each in its column or, where the one before
  covers it, the first column after: nothing is lost and nothing overlays
  another, and a collision pushes only what follows it in its row.
- **Gaps** are spaces between a row's characters and blank lines between its
  rows; nothing follows a row's last character.
- **The caps.** A gap that would carry a row past `MAX_LAYOUT_COLUMNS`, 2^12,
  columns is one space, and one that would carry the page past
  `MAX_LAYOUT_ROWS`, 2^14, rows is one blank line, and the page is named in
  `LayoutWarning::Compressed { page }`: a glyph at `x = 10^9` costs one space.

**A right-to-left line in its columns.** Ruling 14 binds the grid: a row holds
each line in the order `Page::text` reads it. A line's **segment** is the
cells it fills in its row, from its first column to its last, the gaps
included; lines whose cells interleave fill one. A segment is taken along its
line's own baseline — from its right end where the line is turned a half turn
— and where it holds a right-to-left character it is written in the order
`tinker_pdf_shape::bidi::logical_order` gives its cells in the direction ruling
14 read the line in (`TextLine::rtl`), the order whose UAX #9 drawing is the
segment as it stands: a reader that draws the row shows the words in their
columns, and the segment reads as the page's text does. The grid is the
content crate's and the reordering the facade's, so `tinker-pdf-content`
keeps no edge to `tinker-pdf-shape`. A segment of a line laid out down a
column, which UAX #9 does not describe, and every segment of a page read with
`content_order`, the opt-out from ruling 14, is written as its cells stand:
the picture.

### Templates

`Template` reads the same fields from each page of a family of documents that
put their values in the same places — invoices, forms, statements a producer
generates from one layout. A template is fields, each a name and where its
value is read, in the order they are added: `Template::new()`, or
`Template::with_options(TextOptions)` for the options every field is read
with, and `.region(name, TextRect)`, a rectangle in default user space.
`Template::apply(&Page)` reads each field through `Page::text_with` under the
template's options, its clip the field's rectangle (`TextClip::Rectangle`):
the characters the rectangle rule keeps — the centre of each one's box inside
the rectangle, edges included — read as the page reads them, a field an
extraction of its own. It returns `TemplateValues`, a `TemplateValue` for
each field in the template's order — its name, the rectangle it was read
from, its text and its rows — beside what reading them had to report, and
`TemplateValues::get(name)` is the text of the first field so named.

A value's text is its region's **rows**. The text device cuts a line at the gap
a text object's end leaves, so a table's cells drawn as text objects of their
own, or a currency and its amount, are lines apart, as a tagged table's cells
are however they are drawn, and a row is the lines on one baseline: a horizontal
line whose first and last characters' origins are within half its size of each
other across the page's `y` joins the first row before it whose first line is
such a line with its baseline — its first character's origin's `y` — within half
the larger of the two lines' sizes of its own; every other line, a vertical or a
turned one, is a row of its own. A row's lines are put in order along it, by
their left edges, or by their right edges from the right where its first line
reads right to left; each line's text has the white space at its ends left out
and the lines left empty are dropped, the rest joined by a space; and the rows,
in the order the page reads their first lines, are joined by line feeds, a row
of nothing but white space left out. A region holding no character reads as the
empty text (`templates.rs`'s `named_regions_return_the_generated_values`: six
invoices with generated values at fixed places, each value under its name, the
address's two lines joined by a line feed and the total's currency and amount,
two text objects on one baseline, by a space).

**Column guides.** `.columns(name, TextRect, &[x, …])` is a field split at
`x` positions in default user space, so a table-like block drawn without
rules reads into fields; a guide that is not a number is left out and the
rest are taken in order. `TemplateValue::rows` holds each row — the rows of
its text, the blank ones left out — split into one value a column, and a
field with no guides is one column, each row its text. A row's characters go
a word at a time: a word is a run of a line's characters with no white space
among them, each no further along `x` from the one before than
`INSERTED_SPACE_GAP`, 0.15 of an em of the larger of their sizes — the gap
the inserted-space option reads as a space — so the fields a producer draws
in one text object moved along by `Td`, with no space drawn, are words
apart. A word stands in the column holding the centre of its box along `x`,
a guide's own place reading as the column right of it, and a white-space
character in the column holding its own centre; each column's value is each
line's characters there with the white space at their ends left out, the
lines' joined by a space, and empty where the row holds nothing in it. A word
a guide passes through — its box starting left of the guide and ending right
of it — is read whole into its column and not split, and reported:
`TemplateValues::warnings` holds a `TemplateWarning::Straddles` naming the
field, the row, the guide and the word (`templates.rs`'s
`column_guides_split_lines_into_fields`: three generated statements, their
lines drawn as one text object and as three, each line's date, payee and
amount, and an amount drawn across a guide reported and kept whole).

**Labels.** `.anchored(name, label, TextRect)` places a field's region
against a label, so a value is found wherever a member of a family moves its
field: the rectangle is measured from the lower-left corner of the label's
box where the page first reads it. Where a field is placed against a label,
`apply` reads the page whole once under the template's options and finds each
label in its text as `TextPage::search_with` finds it, case for case and as
whole words, and the field's `TemplateValue::region` is where its label put
it. A field whose label the page does not hold reads no value —
`TemplateValues::values` holds none for it and `get` answers `None` — and
`TemplateValues::warnings` holds a `TemplateWarning::LabelNotFound` naming
the field and the label: a typed miss, never an empty value
(`templates.rs`'s `labels_anchor_regions_across_moved_layouts`: five
generated invoices whose label and value pairs change places and wrap onto
the lines below, and whose address stands under its label, each value read,
and the member with no purchase order reporting its miss). One template's
values on one page are pinned on every target ([determinism](determinism.md),
`template_values_are_stable_across_targets`).

### Structured text: JSON, XML and HTML

`TextWriter` writes pages of text as JSON, XML or HTML with their fonts,
sizes and boxes, a page at a time; `TextPage::serialize(format, frame)` is one
page as a whole document, and `Page::text_frame()` supplies the frame — the
page's index, its crop box and its `/Rotate`, which a `TextPage` does not know.
The writers are hand-written (rule 1); `crates/tinker-pdf-content/src/serialize.rs`
carries the model and every escaping decision in its module documentation.

```rust
let mut writer = TextWriter::new(TextFormat::Json);
for page in doc.pages() {
    writer.page(&page.text_frame(), &page.text());
    print!("{}", writer.take()); // a page at a time
}
print!("{}", writer.finish());
```

The model is the same in all three, one level per `TextPage` level plus one,
and the blocks beside the text blocks:

| Level | Version-1 fields | Fields added in version 1 |
| --- | --- | --- |
| document | `format` `"tinker-pdf/text"`, `version` (`TEXT_FORMAT_VERSION`, 1) | — |
| page | `index`, `box` (the crop box), `rotation`, `blocks`, `warnings` (`unknown-font` with `name`, `unmapped-code` with `code`) | `images` (where kept), `vectors` (where the model is written), the `too-many-vector-blocks` warning with `drawn`, `matched-by-outline` with `code` and `text`, `outline-ambiguous` and `outline-search-capped` with `code` |
| block | `bbox`, `lines` | `align` |
| line | `bbox`, `wmode` (`horizontal`, `vertical`), `rtl`, `size`, `text`, `spans` | — |
| span | `font`, `size`, `bbox`, `text`, `chars` | `lang` |
| char | `c`, `quad` (upper-left, upper-right, lower-left, lower-right, eight numbers), `origin` | `flags`, `lang` |
| image | — | `bbox`, `matrix`, `width`, `height` |
| vector | — | `bbox`, `flags`, `after` |

A **span** is a run of consecutive characters on one line sharing a font name
and a size, and is where the font name is carried. The name is `/BaseFont` as
the file writes it — subset tag included, since two subsets of one face are
two fonts to the file — and absent (`null` in JSON) where the font states
none. Coordinates are PDF default user space, y upward, with `rotation` **not**
applied, in the page's units, which are points but on a page with a
`/UserUnit` (`Page::user_unit`; the frame does not carry it, and `box` is in
units too), at three decimal places, trailing zeros and a `-0`'s sign dropped —
the bytes `format!("{value:.3}")` and that trim give, written straight into
the output, so the ten numbers a character carries allocate nothing; a
non-finite number is `null` in JSON and an absent attribute in XML. JSON has `pages` as an array, XML a `document`
element of `page` elements with the model in attributes, and HTML a page of
absolutely positioned lines, a unit a CSS `pt`, with the model in `data-`
attributes — the font name only ever in `data-font`, never in CSS.

**Spans kept unmerged** (the design's option 11). `TextWriter::new(format)`
is `TextWriter::with_options(format, WriterOptions::default())`, the writing
above. Every character records which text-showing operator drew it,
`TextChar::show`: the operator's place among the `Tj`, `TJ`, `'` and `"` the
interpreter ran on the page, a form's and a Type 3 procedure's among them,
counted from 0 in the order it ran them, every string of one `TJ` the one
operator's (`Glyph::show`, which the interpreter fills only for a device that
asks, `GlyphQueries::shows`, as the text device does). A Type 3 glyph reported
after its procedure carries the operator that showed it, and the pieces of a
split ligature share their character's; a character no operator drew — an
inserted space, a stated character on its span's box — has none. With
`WriterOptions::unmerged_spans` a span is also cut where that changes, a
character with none continuing the span before it, so a span is what one
operator drew, in all three formats; the default spans, cut at a font or a
size change alone, are written as they always were (`text_serialize.rs`'s
`spans_are_one_per_showing_operator_when_unmerged`).

**Image blocks kept** (the design's option 10). `Page::image_blocks()` hands
back the page's images as `ImageBlock { bbox, matrix, width, height }`, plain
numbers: one for each placement of each image `Page::images` lists, in that
list's order and each image's placements in content order, `matrix` the
placement's `[a b c d e f]`, `width` and `height` the image's in samples, and
`bbox` the enclosing rectangle of the unit square the matrix carries the image
to (8.9.5.2), computed by `ImageBlock::placed`; it is read from the walk
`Page::images` makes, with no image's samples decoded and no mask read. The
writer stays free of image types: `TextWriter::page_with_images(frame, page,
images)` takes the blocks, and `TextWriter::page` is `page_with_images` with
none. With `WriterOptions::image_blocks` each block is written beside the text
blocks, in the order handed: in JSON the page's `images` array, after `blocks`
and before `warnings`, each `{"bbox":[…],"matrix":[…],"width":…,"height":…}`;
in XML an `<image bbox="…" matrix="…" width="…" height="…"/>` after the page's
blocks and before its warnings; in HTML a `<div class="image" data-width="…"
data-height="…">` positioned at its box after the page's blocks, by a rule the
head carries only for such a writer. A box that is not finite is `null` in
JSON and absent in XML and HTML. Without the option `page_with_images` writes
what `page` writes, to the byte, and `blocks` holds text blocks alone either
way; a new field, so `TEXT_FORMAT_VERSION` stays 1 (`text_serialize.rs`'s
`image_blocks_are_written_when_kept`).

**The model's fields** (`docs/design/structured-text.md`, "The format"). Each
is appended after its object's version-1 keys and written only where it has a
value, so `TEXT_FORMAT_VERSION` stays 1 and a page whose characters carry no
flag and no language, in blocks with no alignment, is written with its
version-1 fields alone. A character's `flags` name `TextChar::flags` and the inserted space
(`TextChar::inserted`), in the order `filled`, `stroked`, `bold`,
`synthetic-bold`, `clipped`, `clip-unknown`, `underline`, `strike-out` and
`inserted`: an array in JSON, space-separated in XML. A span's `lang` is its
first character's `TextChar::lang`, as a language does not cut a span, and a
character whose language differs from its span's writes its own: `lang` in
JSON, `xml:lang` (XML 1.0 §2.12) in XML and `lang` in HTML, a tag escaped as
`font` is. The empty tag, 14.9.2's word that the language is unknown, is
written as no language, which is what §2.12 makes `xml:lang=""` say: a span
whose language is the empty tag writes none, and a character with no language
inside a span that has one writes the empty tag. A block's `align` is
`TextBlock::align` as CSS Text's `text-align` keyword, `left`, `right`,
`center` or `justify`, and `data-align` on the block's `div` in HTML. HTML
writes characters as a span's text, so a span carries its first character's
flags as `data-flags` and its language as `lang`, and each run of characters
whose flags or language differ from those is a `span` nested in it carrying
only what differs, an empty set as `data-flags=""` and no language as
`lang=""`; the span's text content is its characters' either way.

**The model is written by a walk.** `TextModel::write(format)` is a
`TextWriter` walking the model, for `TextWriter` is a `TextWalker`: it writes
each node as the walk begins and ends it, through the calls
`TextWriter::page_with_images` writes a page with
(`tinker_pdf_content::serialize::walk`), so a page with no vector block and no
warning of the model's is written as `TextWriter::page` writes its text, to
the byte. The spans are the walk's, cut under `ModelOptions::unmerged_spans`.
Each vector block is written after the page's text blocks, in the order the
walk visits it: in JSON the page's `vectors`, after `blocks` and `images` and
before `warnings`, each `{"bbox":[…],"flags":[…],"after":n}`, its flags named
`filled`, `stroked`, `rectangle`, `rule`, `underline`, `strike-out`,
`highlight`, `artifact` and `clip-unknown` in that order and `after` absent
where it stands before every text block; in XML a `<vector bbox="…" flags="…"
after="n"/>` each, before the warnings; in HTML a `<div class="vector"
data-flags="…" data-after="n">` positioned at its box in its own `style`, so
the head is the one every writer writes. A page past `MAX_VECTOR_BLOCKS`
writes `{"kind":"too-many-vector-blocks","drawn":n}` after its text warnings
in JSON and `<warning kind="too-many-vector-blocks" drawn="n"/>` in XML
(`text_serialize.rs`'s `the_new_fields_round_trip_in_all_three_formats`).
`determinism.rs`'s `the_text_model_is_stable_across_targets` pins the JSON of
that test's page, as it stands and turned, on every target
([determinism](determinism.md)).

Escaping is per format: JSON per RFC 8259 §7, every control character escaped
(and U+2028/U+2029 for JavaScript's sake), and lossless; XML with markup as
entities and tab, line feed and carriage return as references, and the
characters XML 1.0 cannot carry in any form — C0 controls other than those
three, U+FFFE, U+FFFF — written as U+FFFD, which is a loss this format
cannot avoid; HTML with markup as references and every control character but
tab and line feed, and every noncharacter, as U+FFFD. `tpdf text --json`
(`--xml`, `--html`) writes the same through the same writer and adds nothing.

**The version-1 fields are pinned.** `text_format_fields.rs`
writes every page of the committed fixtures — `testdata` and the committed
books — in all three formats, reads each back, the JSON with
`tests/text_support`'s strict reader and the XML and the HTML with
`tinker-pdf-xml`'s readers, and holds each version-1 field of the table, alone, to its
digest in `text_format_fields.tsv`, kept per build because the books are laid
out with the faces the build bundles. HTML writes a page's box as its `width`
and `height`, a line's box as its `left` and `top` and its size as its
`font-size`, a span's text as its element's whole text content, and none of
the warnings, a block's or a span's box, a line's text or the characters.
What a field added later writes — a key, an attribute, an element beside the
blocks, a run nested in a span — is read past, so the version-1 fields stay
byte for byte, and a change that moves one is decided by ruling 24.

**Reading order is named, and an inferred one is a type of its own.**
`Page::text_in(ReadingOrder)` answers with an `OrderedText` labelled by the
order it is: `Stream` is `Page::text()`, `Stated` is the structure tree's
(`None` for an untagged document), and `Inferred` is
`Page::inferred_order(&InferenceOptions)` — an `InferredOrder` carrying the
permutation back to stream order, never a `TextPage` and never the default
([design/reading-order.md](../design/reading-order.md)). A request for
`Inferred` on a tagged page comes back `Stated`, because a guess is never
preferred to a statement; `InferenceOptions::hide_structure` reads past the
tree only so the inference can be measured against it, and reads what an
`/Artifact` scope drew as content, each character `TextChar::artifact`, in a
`Role::Artifact` block where its stream drew it rather than as furniture or
body. A rotated or vertical line is `Role::Unplaced`, read where its stream
drew it among the body. A ruled table the
table inference finds is one `Role::Table` block of an inferred order, read
in the table's own order (`InferenceWarning::TableSuspected`), and a page
mostly table, vertical or rotated is declined (`DeclineReason`).
`Page::regions(&InferenceOptions)` answers the same inference as places, a
`PageRegions` derived from the page's `InferredOrder` and nothing else,
which it carries: each `Region` has a `RegionRole`, a rectangle in default
user space — the union of its blocks' quads and its regions' rectangles, a
table's its frame — the band and column it stands in, and its content in
reading order, `RegionItem::Block` indices into the order and
`RegionItem::Region` indices into `PageRegions::regions`. The top level
holds the head band's running heads and page numbers, a `Band` a section,
the `Footnotes` — the notes of each column's foot, or of the page's below the
columns — and the foot band's furniture; a band holds the `Spanner` of the
blocks that run across its columns and head it, then its `Column`s in reading
order, right to left on a right-to-left page; a column holds its blocks and
the `Table` regions standing in it; an `Unplaced` or `Artifact` block is a
region of its own, in the band or column the order reads it among, or at the
top level. Built in one pass over the order's blocks, a walk of the regions
meets every block once, in the order's order, and a page the inference
declined is its blocks, each an `Unplaced` region at the top level
(`reading_order.rs`'s `regions_partition_the_inferred_blocks`); the regions
are numbered in the order that walk first meets them.

Each image the page draws is an `Image` region holding nothing, its
rectangle the bounds of the unit square its transform at the `Do` or the
`BI` carries it to — an XObject or an inline image, inside a form or not —
recorded by the one interpretation the inference already makes. One whose
middle lies in a band's height stands in the column whose slot between the
inference's column cuts holds it, by its top among what the column holds —
before the first item whose top is lower — with a `Column` region made for it
among the band's where the band has no text in that column; one that crosses
a cut is a `Band` of its own, section `None`, holding only it and set among
the bands by its top; and one no band's height holds — above the body, below
it, or on a page with no band — stands at the top level by its top. An image
in a hidden layer is not on the page, and one drawn inside a text object is a
Type 3 glyph's ink, which the text reads as text: neither is a region. A page
that draws more than `MAX_TABLE_RULES` images, 16 384, keeps none of them and
says so, `InferenceWarning::TooManyImages { images }`
(`reading_order.rs`'s `an_image_is_a_region_where_it_is_drawn`).
`tpdf text --regions` prints them, a wrapper over `Page::regions` with no
logic of its own: for each page a line naming it, then each region in the
order a walk of them meets it, indented by its depth — its role, its
rectangle at three decimals, and its band and column counted from 1 — and
under it each block it holds, by its number in the inferred order and its
text; on standard error, that the regions are inferred, from how many
columns, and what the inference had to tolerate, a decline among it. It is
refused beside `--order`, `--tables` and `--math`, as those refuse one another,
and beside `--json`, `--xml` and `--html` (`tools/tpdf/src/main.rs`'s
`text_regions_prints_each_region_it_was_handed`).
`Document::inferred_orders(Range<u32>, &InferenceOptions)` infers a range of
pages, each page interpreted once — its text for its own order, its margin
bands for its neighbours' — where a page asked alone reads the up to sixteen
pages around it as well; `Document::inferred_pages` hands the same orders out
a page at a time, an `InferredPages` iterator of `(index, InferredOrder)`
holding at most half a window of pages ahead; and
`Document::inferred_orders_counted` counts the pages it interpreted
(`Stats::pages_interpreted`) and what they read. `tpdf text
--order stream|stated|inferred` prints the order asked for and says on
standard error which order each page got; an inferred order is read a run of
consecutive listed pages at a time through `inferred_pages`, and a document
whose structure tree binds prints the tree's order, page by page.

**Tables a producer stated are read as a grid.** `Page::stated_tables()`
walks the tree's `Table`, `TR`, `TH` and `TD` elements and places each cell
by its `/RowSpan` and `/ColSpan` (Table 349), each with the characters the
structure join claims for it on the page; a span that does not add up is
`TableWarning::SpanInconsistent` and a row of the wrong width
`TableWarning::RaggedRows`, never a repair
([design/table-reconstruction.md](../design/table-reconstruction.md)).
`Page::inferred_tables(&TableOptions)` — opt-in, labelled by its evidence, never
a structure element — builds tables from the rules a page draws
(`Page::table_rules()`), `TableEvidence::Ruled`, an underline or a line through
a word in a cell being none of them, and where no rule stands from columns of
text whose edges three rows share, `TableEvidence::Aligned` with
`TableWarning::NoRules`, never averaged with the ruled ones; each character is
in the cell holding its centre, spans are read where an interior rule is
missing, `HeaderEvidence` says what the ink shows about the first row, and the
permutation back to stream order is beside them. A ruled grid inside one cell of
another is a table of that cell's, `InferredCell::tables`, and the table around
it is what it is without it: the cell's characters hold the inner table's,
standing together where the table does. One that crosses a border of the cell it
starts in is not read, nor is one with `MAX_TABLE_DEPTH`, eight, frames around
it, and `TableWarning::NestedLattice` says so
(`crates/tinker-pdf/tests/tables.rs`'s
`a_line_of_a_cells_text_is_no_rule_of_the_table`,
`a_nested_table_recovers_as_its_tagged_twin`,
`a_nested_tables_text_stands_where_the_table_does` and
`tables_inside_one_another_are_read_to_the_cap`). On a page whose tree states a
table the stated one is the answer, and `Page::tables(TableSource)` says which
it gave. `tpdf text --tables` prints them, a line for each cell and beneath a
cell's the tables inside it.

**A table is written out as CSV, Markdown, JSON or HTML.**
`InferredTable::serialize` and `StatedTable::serialize` take a `TableFormat`.
In every one the text of a cell is its `plain_text()`: its lines, where
`line_starts` says a further line of the page begins, parted by a line feed —
quoted in CSV, `\n` in JSON, `<br>` in Markdown and HTML — or by a space where
two of them share a baseline, a gap having parted them; `text` stays the
characters end to end. `Json` is one object that says all a table holds: whether
it is stated or inferred and from which evidence, its size, its direction and
its box, each cell's place, spans, text and box, what a stated cell heads, a
table inside a cell as an object in it, and the warnings. `Html` is a `<table>`
with `rowspan` and `colspan`, `dir="rtl"` where its columns are counted from the
right, a `<th>` for a `TH` the structure tree states and for no other cell, the
evidence in `data-` attributes, and a table inside a cell where it stands
([design](../design/table-reconstruction.md#exports);
`crates/tinker-pdf/tests/table_export.rs`'s
`json_and_html_read_back_to_the_grid`, which reads JSON with a parser of its own
and HTML with the engine's tree builder,
`a_stated_table_says_what_its_producer_states` and
`a_table_in_a_cell_is_written_where_it_stands`).

`Csv` is RFC 4180's records, each ended by a carriage return and a line feed,
and `Markdown` a pipe table whose first row is its header row, which such a
table must have. Neither has a span, so a cell's text is in the first slot it
covers and its other slots are empty, and every row has the table's columns; a
table inside a cell is lines of the cell. A field is quoted where a reader would
cut or trim it bare, an empty one alone in its record among them, so no record
is an empty line; Markdown's own characters are escaped with a backslash, and
white space at a line's ends is left out, as a pipe table reads it. A cell of a
stated table the file's arithmetic leaves no column is a further field of its
row (`csv_and_markdown_read_back_to_the_grid`, which re-reads each format with a
parser of its own, `a_cells_text_is_its_lines` and
`a_cell_with_no_column_left_is_a_further_field`). What a stated table's spans
claim is the file's, and a row of tall cells is a square of slots: past
`MAX_TABLE_SLOTS`, 2^20, and 64 slots to a cell, the table says
`TableWarning::SparseGrid` and these two write each row as its own cells alone
(`a_table_of_more_slots_than_the_cap_is_written_in_its_cells`). A field that
opens with `=` is written as the page draws it, which a spreadsheet opening the
file reads as a formula: import a stranger's table as text.

**A table a page break cut is one table.** `Document::tables(Range<u32>,
&TableOptions)` reads a run of pages, each once, and is an iterator of
`TablePage`s, a page handed out with the tables that begin on it once each of
them has ended. A `DocumentTable` has one `grid`, stated or inferred, and its
`parts`: the page, rows, rectangle and repeated header rows of each. A stated
table is joined by its element, whatever its pages show. An inferred one that
ends low on its page, with nothing under it, takes the table at the head of the
next where both have the same columns and either the header is repeated — left
out of the grid and kept in the part — or the first page had no room for the
next row and no ink sets that row apart as a header
([design](../design/table-reconstruction.md#tables-across-pages)). Running
heads, page numbers and a header block are looked through, and so is a caption
said again, "Table 3 (continued)"; a heading, another caption, a paragraph or
another title in the last one's place keeps two tables apart
(`crates/tinker-pdf/tests/tables.rs`'s
`a_two_page_table_joins_as_its_tagged_twin`,
`unrelated_tables_on_consecutive_pages_stay_apart` and
`what_stands_between_two_parts_is_looked_through`). A table that a run of pages
cuts is `TableWarning::MayContinue`, as a page's own is where nothing under it
says that it ended.

**A document's tables are written out a page at a time.** A `TableWriter` takes
a `TableFormat` and the `TablePage`s `Document::tables` gives, and `take` hands
back what each has written, so no more is held than the tables still open. JSON
is one object, its `format` `"tinker-pdf/tables"` and its `version`
`TABLE_FORMAT_VERSION`, a page a line of it, with a table's place on its page and
its `parts`: the rows of the whole each page holds, its box there and how many
header rows it repeats. The other formats put a line over each table, numbered
from 1: `# pages 1-3, table 2` in CSV, after an empty line, which no record is;
`## Pages 1-3, table 2` in Markdown; and an `<h2>` in one HTML document
(`crates/tinker-pdf/tests/table_export.rs`'s
`a_documents_tables_read_back_under_their_headings` and
`json_says_what_each_page_holds_of_a_table`). `tpdf text --tables --format
csv|json|md|html` prints that, a table joined over the pages listed one after
another; any other format is a usage error (`tools/tpdf/tests/text_tables.rs`'s
`each_format_reads_back_to_both_grids`, `a_table_is_joined_over_the_pages_listed`
and `a_format_no_table_is_written_in_is_a_usage_error`).

### Mathematics

`Page::math(&MathOptions)` answers a page's formulas
([design](../design/math-extraction.md)), each a `MathZone`: whether it is
`display`ed, standing alone on its lines, or set in one; the `quad` of all it
draws; its `chars`, by their places in `Page::text()`'s page, where each has its
box, its size and its baseline; its `source`; and its `warnings`. A formula the
page's structure tree states, a `Formula` element holding a `math` element of the
MathML namespace, is `MathSource::Stated` and holds the characters that element
claims, but for a label, a caption or a note beside the `math`: an equation's
number is a text of its own. Every other is `MathSource::Inferred`, read from what
the page draws, and `MathOptions::hide_structure` reads them all so.

Its `tree` is the formula as Presentation MathML, a `MathElement` of a name,
attributes and either text or children from its `math` down, and
`MathZone::mathml()` the same as markup. A stated formula's is what its elements
state, a sign that is drawn by lines and no glyph what its marked content's
`/ActualText` says it is; it has no name of an element or an attribute that
Presentation MathML does not, whatever the file states. An inferred one's is built from the glyphs' sizes and
places: its tokens, each letter in the style of its face; the scripts that hang
on them, after a base or before it, one over the other, and scripts of scripts;
what a delimiter and its partner enclose; fractions, and radicals with their
index; the limits over and under a large operator, a function's name or anything
else; the marks, arrows, braces and lines over a letter or a row and under it;
and between two delimiters as tall as their rows, or after one that nothing
closes, a matrix, the cases of a value and a row over another with no bar, as a
binomial has. Each of them nests in any other. A formula with a bar that is part
of nothing, or of several rows that no delimiter stands about, has no `tree`.
`math::canonical` writes MathML in a form that is the same for two formulas
drawn alike, and names what it leaves out to do so.

`MathZone::latex()` writes that form as LaTeX, between `\[` and `\]` where the
formula is displayed and `\(` and `\)` where it is not, so a formula its page
states and the same one read off the page are one string. Every command in it is
one the LaTeX format defines by itself — a matrix is an `array` — and a
character that has none, `ℝ` or a bold italic letter, is written as itself. What
is drawn is what it says: a delimiter as tall as what it encloses is a `\left`
or a `\right`, with an empty partner where it has none, limits are told so by
`\limits`, and scripts beside an operator that would have limits by `\nolimits`.
What an `menclose` draws about its row is not written.

`tpdf text --math mathml|latex` prints a page's formulas in place of its text, a
wrapper over `Page::math` with no logic of its own (ruling 11). Each has a line
that names its page and its place among the page's, and says whether the
structure tree states it or it is inferred from what the page draws, whether it
is displayed or stands in a line, its rectangle at three decimals, that it was
not read where it has no tree, and what reading it had to tolerate; and under
that the formula, as `mathml()` or as `latex()` writes it, on a line of its own.
It is refused beside `--order`, `--tables` and `--regions`, and beside `--json`,
`--xml`, `--html` and `--layout`.

An inferred zone starts at a character only mathematics is written with — a letter
of the Mathematical Alphanumeric Symbols, a character with Unicode's `Math`
property outside Basic Latin and Latin-1, a delimiter built of parts — or at
what a face with an OpenType `MATH` table draws, where the page sets no prose in
that face. It holds what touches that character as a formula's glyphs touch: on
its row, as a script, a limit or an accent, over and under a bar, under a
radical's, and between two tall fences. Words are part of it between those fences
and as a script; elsewhere it stops at one, and at a ruled table's lines. So
`x = 1 + 2` in a text face, a footnote's mark, `−5 °C` and a price are no formula,
and neither is one whose letters are upright and that holds nothing but what prose
uses: the page does not say that it is one. A page's formulas are read whichever
quarter turn they stand at, and in a standard face the file does not embed as in
one it does, whose bars are rules of any weight.

`math_extraction.rs`'s `zones_are_found_on_generated_formulas` lays formulas out
from their MathML, displayed and in a sentence, and reads each back with the
structure hidden as the characters of its own element and no other, and reads
none on a page of prose, of footnote marks, of measures and of `x = 1 + 2`.
`scripts_read_back_to_their_mathml` holds the tree of each, and of every way
scripts nest three deep, to the MathML it was laid out from, with a mathematics
face and in the standard ones, `fractions_radicals_and_operators_read_back` that
of every way two of seventeen stacks nest, and of some three deep, and
`matrices_and_fences_read_back` that of matrices to four by four between every
pair of delimiters, of cases, and of both in the stacks, in one another and with
the stacks in them. `latex_is_written_from_the_tree` holds the LaTeX of each
formula written out there to a string written by hand beside it, and the others
that of what is read to that of what is stated. Beside them, scripts, stacks and
grids at TeX's sizes and heights, a formula turned a quarter, delimiters stacked
of a symbol face's parts, an arrow drawn in parts of two faces, formulas in the
cells of a ruled table, a face with a `MATH` table that draws plain letters, a
tagged page answered from its tree, a formula two pages draw and one with its
number and a caption.
`tools/tpdf/src/main.rs`'s `text_math_writes_each_formula_in_the_form_asked_for`
holds the command to the lines of a page of stated and inferred formulas in both
forms and of a zone too large to be read, and `determinism.rs`'s
`page_mathematics_is_stable_across_targets` pins one page's formulas, read both
ways.

### The structured-text model

`Page::text_model(&ModelOptions)` builds a page's model
([design](../design/structured-text.md)), a `ModelPage`: the page's `index`,
its `frame` (`Page::text_frame`), its `text` — `Page::text_with`'s for
`ModelOptions::text`, to the character and its flags, but for the underline
and strike-out flags its vector blocks add (below) — its `vectors` and the
model's `warnings`. It is computed only when asked for. The page is
interpreted once, into the tee `observe.rs` runs: its text device reads as
`Page::text_with` reads with those options, every path the page fills or
strokes goes to the model's collector, and the facade's own steps after the
device — ruling 14's order, then the held boxes and the character options —
are the ones `Page::text_with` takes, so the two read one page;
`Page::text()` collects no path.

**Vector blocks.** Each path the page fills or strokes is a `VectorBlock`:
its `bbox`, the enclosing rectangle of its points in default user space,
control points included and a stroked path's grown on every side by half its
device width — the line width carried by the CTM's expansion — cut to the
rectangular clip in force; its `flags`, a `VectorFlags` bit set with
`contains`, `insert` and `union`; and `after`. A fill followed at once by a
stroke of the same segments, `B`, `B*`, `b` or `b*` (8.5.3.1), is one block
flagged `FILLED` and `STROKED`: the collector holds a fill until the next call
says whether such a stroke follows. A path the clip leaves nothing of is not
kept, and one under a clip that is no rectangle is kept whole and flagged
`CLIP_UNKNOWN`. A path in a hidden layer (8.11.3.2) is not kept, one an
`/Artifact` scope paints is kept and flagged `ARTIFACT`, and one painted
inside a text object is a Type 3 glyph's ink, which is a character and no
block, as the observer keeps no image drawn there. A block is a `RECTANGLE`
where its one subpath is four straight sides meeting at right angles, to a
thousandth of a point, at any turn — its corners a parallelogram whose
diagonals are equal — and, where it is only stroked, closed, so the stroke
draws all four; it is a `RULE` where it is a straight segment stroked no wider
than 2 points (`RULE_MAX_WIDTH`, the table inference's rule) or a filled
rectangle whose shorter side is 2 points or less. A rule's centre line is a
stroke's segment, lengthened by half its width at each end under a round or a
projecting cap, or a rectangle's long axis; its width the stroke's, or the
rectangle's shorter side, grown by a stroke round it.

**Abutting rules merge.** Two rules abut where they are parallel to within
0.5 point over the longer one's length, their centre lines at most half the
wider one's width apart across, or a quarter of a point where that is less,
and their ends meet within 1 point along, overlap included — each pair
measured in its longer rule's frame. The rules a chain of abutting pairs
links are one block: its box the union of theirs, filled, stroked or of
unknown clip where a piece is, and a rectangle or an artifact where every
piece is. They are found by a sweep over the rules' boxes, so the order they
were drawn in decides nothing; underlines a word space apart stay apart.

**Where a block stands.** `ModelPage::vectors` keeps the order painted, a
merged block where its last piece was painted, and a block's `after` is the
index of the text block holding the last glyph shown before it was painted —
by the place `TextChar::glyph` counts — or `None` where none was, which
stands before every text block: a rule drawn between two pieces of one line
stands after the block holding the line, never inside it. A page painting
more than `MAX_VECTOR_BLOCKS`, 16 384, keeps none and says how many it
painted, `ModelWarning::TooManyVectorBlocks { drawn }`
(`tests/text_model.rs`'s `paths_are_vector_blocks_with_their_flags`,
`abutting_rules_merge_into_one`, `a_rule_drawn_mid_line_does_not_split_it`,
`a_page_past_the_vector_block_cap_keeps_none` and
`the_models_text_is_text_withs`, which holds the model's text to
`Page::text_with`'s on every committed page under three sets of options, but
for the two flags below; `text_model.rs`'s
`rules_merge_whatever_order_they_are_drawn_in`).

**Underline, strike-out and highlight.** Each vector block is classified
against each horizontal line it meets, in the line's baseline frame: along
the baseline its first character's em box runs on and across it, up as the
glyph is, from that character's origin, in ems of the line's size. A block's
extent there is that of its corners mapped there — a rectangle's or a rule's
own four, any other path's box's — so a rule under a turned line is measured
as one under an upright line is; the text is read with the em box, before a
box option's boxes go in, so a box option moves no flag. The pairs are found
by a sweep over the lines' and the blocks' boxes sorted by their lower edges,
so only a block and a line whose boxes, each grown by an em of the line,
meet are compared. A block at most 0.15 em thick across and longer along
than across, its centre across from −0.35 to +0.05 em, is an underline, and
from +0.15 to +0.45 em a strike-out, where its extent along lies within the
characters of the line it overlaps, past them by at most half an em at
either end: the block is flagged `VectorFlags::UNDERLINE` or `STRIKE_OUT`,
and each character whose em box's centre its extent along holds
`CharFlags::UNDERLINE` or `STRIKE_OUT`. A rectangle stroked and not filled — a
box round a word, or a flat one under it — is neither, and a block that
covers no character's centre decorates nothing. A filled rectangle whose
colour is not white is a highlight, `VectorFlags::HIGHLIGHT`, where it was
painted before the first glyph it covers was shown — the glyphs shown before
it no more than that glyph's place, so it is behind the text — its lower edge
lies from −0.6 to +0.1 em across, its upper from +0.6 to +1.4 em, and its
ends along within an em of the characters whose centres it holds; it flags
no character. A block keeps its other flags, and the characters' two flags
are set in the model's own copy of the page: `Page::text()` never carries
them (`tests/text_model.rs`'s
`rules_under_and_through_text_flag_underline_and_strike_out` and
`a_fill_behind_text_is_a_highlight`, each holding every character's and
every block's flags to the bands computed in the test, over an underlined
word, a struck word, an underline under a turned line, an underline under
part of a word, a table's rule under a row, a box round a word, a flat box
and a filled bar under one, a bar too thick, and a highlighted phrase upright
and turned beside fills painted after their text, white, too tall, running
past their text and only stroked; `text_model.rs`'s
`the_sweep_finds_every_pair_whose_boxes_meet`).

**A range of pages, and the walker.** `Document::text_model(Range<u32>,
&ModelOptions)` is one value, a `TextModel`: its `pages`, each page of the
range that exists as `Page::text_model` builds it, in document order, and the
`options` they were read with. A range reaching past the last page is cut to
it, and the pages are read on the threads `TextOptions::parallelism` names,
each on its thread as it is read alone, as `Document::text_pages` reads them,
and handed back in page order. `TextModel::walk(&mut impl TextWalker)` visits
it in order, telling the walker of each node as it begins and as it ends:
each page; its text blocks, with its vector blocks standing where `after`
puts them — before every text block where it is `None`, after the text block
it names, and after the last where it names none of the page's, a model a
caller builds being free to — in the order painted; each block's lines; each
line's spans, a `TextSpan` of its characters with their font and size, cut as
the writers cut them (`tinker_pdf_content::serialize::span_ranges`, which the
writers' own cut is), at a font or a size change, and also where the showing
operator changes under `ModelOptions::unmerged_spans`; and each span's
characters. Each of `TextWalker`'s calls has a default that does nothing and
continues, and each begun call answers with a `Walk`: `Continue`;
`SkipChildren`, which visits none of the node's children and still makes its
ended call; or `Stop`, after which the walk makes no call at all, the ended
calls of the nodes still open included. A walk makes one begun and one ended
call a node it visits (`tests/text_model.rs`'s
`a_walker_visits_every_node_in_order`, a recording walker's calls on a built
three-page document equal to the list the test builds from each page's own
model, with spans merged and unmerged, `SkipChildren` and `Stop`, and a
vector block naming a block its page does not have, and
`a_range_of_pages_is_one_value`, pages two and three of three each equal to
its own page's model; `text_model.rs`'s
`a_walk_makes_one_begun_and_one_ended_call_a_node`, whose `cfg(test)` count of
the calls a walk makes is twice the nodes).

### Word boxes: TSV, bbox HTML, hOCR, ALTO and PAGE XML

`Page::word_boxes(&WordBoxOptions)` returns a `WordPage`: the page's words
with their boxes in the frame of a render at `WordBoxOptions::resolution`
pixels per inch (72 by default, so a pixel is a point; a value that is not a
finite positive number reads as 72) — the page as displayed, crop box,
`/Rotate` and `/UserUnit` applied, origin at the top-left, `y` down, with
`Page::render`'s own clamp for an enormous page, so each box stands on the
pixels a render at that resolution draws its word in. `Document::word_boxes`
returns a `WordBoxes` of every page, with `created` and `modified` from the
information dictionary's `/CreationDate` and `/ModDate` as XML Schema
`dateTime`s, each standing for the other where only one reads as a date. The
model is plain data with public fields — `WordBoxes`, `WordPage` (`index`,
`width` and `height` in the frame's pixels, `resolution`, `image`), `WordBlock`,
`WordParagraph`, `WordLine` (with a `LineDirection`) and `WordBox` (`text`, a
`Quad` in the frame, and a `confidence` from 0 to 100) — so a recogniser
fills one with no page at all ([design/word-boxes.md](../design/word-boxes.md)).

The fill reads `Page::text`, so lines are in logical order and stated text
stands where its glyphs do. A block holds one paragraph, whose box is the
block's: a page states no paragraphs. A word is one of `TextLine::words` with
the punctuation and symbols it touches — `(quick)`, `jumps!` and `Hello,`
are one word each — and a run of them between white space is a word of its
own, so every character but white space is in a word
(`tinker_pdf_content::word_boxes::box_words`); its quad is the union of its
characters' along the line's baseline, carried into the frame corner by
corner, so a turned word keeps a turned box. A line's quad is the same union
of all its characters (`box_line`), so a turned line's box is turned with it
and its lower edge is the text's baseline. A word none of whose box is on the
page is left out, with a line or block it leaves empty. No word has a
confidence.

`WordBoxes::tsv` writes the TSV word-box format: the header `TSV_HEADER`,
then a row a page, block, paragraph, line and word, depth first, levels 1 to
5, each numbered from 1 within its parent and 0 at the levels above it; each
box as `left`, `top`, `width` and `height`, the quad's enclosing rectangle
clipped to the page and rounded outward to whole pixels; `conf` to six
decimals on a word with a confidence, clamped into 0 to 100, and `-1` on
every other row and on a word with none or one that is not a number; `text`
the word, empty on every other row. Every record is one line of twelve
fields, so a word's tab, line feed, vertical tab, form feed, carriage return,
U+0085, U+2028 and U+2029 are written as spaces.

`WordBoxes::bbox_html` and `WordBoxes::hocr` write the two HTML formats, each
an XHTML 1.0 Transitional document — the XML declaration, the document type,
`html` in XHTML's namespace, and a `head` of an empty `title` and a
`Content-Type` naming UTF-8 — escaped as the structured text's HTML is (`&`,
`<`, `>`, `"` and `'` as references, every control character but tab and line
feed and every noncharacter as U+FFFD), so each is both well-formed XML and a
document an HTML parser reads:

- **bbox HTML**: a `page` element a page, with `width` and `height`; in it a
  `block` a block, a `line` a line and a `word` a word, the word's text its
  content. `block`, `line` and `word` carry `xMin`, `yMin`, `xMax` and
  `yMax`, the quad's enclosing rectangle clipped to the page and not rounded,
  and every number has six decimals. The format has no paragraph and no
  confidence, so a block's lines are its paragraphs' in order.
- **hOCR 1.2**: the head adds one `ocr-system`, `tinker-pdf word-boxes/1`, one
  `ocr-capabilities`, `ocr_page ocr_carea ocr_par ocr_line ocrx_word ocrp_dir
  ocrp_wconf`, and `ocr-number-of-pages`. A page is a `div` of class
  `ocr_page`, a block a `div` of `ocr_carea`, a paragraph a `p` of `ocr_par`,
  a line a `span` of `ocr_line` and a word a `span` of `ocrx_word`, each with
  an `id` from the TSV numbering (`page_1` to `word_1_1_1_1_1`) and its
  properties in its `title`: `bbox`, whole pixels as TSV's box; a page's
  `ppageno`, its index, and its `image` where the model names one, every byte
  of the name a delimited string cannot hold, and `%`, percent-encoded; a
  turned line's `textangle`, its baseline's angle counter-clockwise as the
  page is seen, two decimals, by `tinker_pdf_math`'s `atan2` (none for a line
  horizontal to two decimals or vertical); a word's `x_wconf`, its confidence
  to two decimals, where it has one. A right-to-left line carries
  `dir="rtl"`. Words in a line are one space apart and lines a line feed, so
  the document's text reads as the page's.

`WordBoxes::alto` and `WordBoxes::page_xml` write the two XML formats, each in
its schema's namespace and with an `xsi:schemaLocation` naming the version
the design fixes, ALTO 4.4 and PAGE XML 2019-07-15, escaped as the structured
text's XML is (markup as references, tab, line feed and carriage return as
character references, and every character XML 1.0 cannot carry as U+FFFD).
Their ids are the TSV numbering's, as hOCR's are:

- **ALTO v4**: one document, `alto` with `SCHEMAVERSION` 4.4, a `Description`
  whose `MeasurementUnit` is `pixel`, and a `Layout` of a `Page` a page — its
  `ID`, `PHYSICAL_IMG_NR` the index plus one, its `WIDTH` and `HEIGHT` —
  holding a `PrintSpace` of the whole page. A block of one paragraph is that
  paragraph's `TextBlock`, and any other block a `ComposedBlock` of its
  paragraphs' `TextBlock`s: ALTO has no paragraph element. A `TextLine` holds a
  `String` a word, its `CONTENT` the word and `WC` its confidence over 100 to
  four decimals where it has one, and an `SP` between each two;
  `BASEDIRECTION` is `rtl` or `ttb` where the line does not read left to
  right. Every block, line and word carries `HPOS`, `VPOS`, `WIDTH` and
  `HEIGHT`, the box TSV writes, and a turned line and each of its words a
  `Shape` holding a `Polygon` of the quad. The schema asks a `Layout` for a
  page and a `TextLine` for a word, so `alto` answers `None` for a model of
  no pages, and a line of no words is left out, the lines after it keeping
  their numbers.
- **PAGE XML**: one document a page, a `PcGts` of `Metadata` — its `Creator`
  `tinker-pdf word-boxes/1`, and `Created` and `LastChange` the model's two
  dates, each standing for the other where only one is an XML Schema
  `dateTime`, and `1970-01-01T00:00:00Z` where neither is — and one `Page`
  with `imageFilename` (the page's image, or empty), `imageWidth` and
  `imageHeight` (the page's size, at most the largest `int`) and, for a
  finite positive resolution, `imageXResolution`, `imageYResolution` and
  `imageResolutionUnit` `PPI`. A block of one paragraph is that paragraph's
  `TextRegion`, and any other block a `TextRegion` of theirs; each holds its
  `Coords` and a `TextLine` a line, `readingDirection` `right-to-left` or
  `top-to-bottom` where it does not read left to right, holding its `Coords`,
  a `Word` a word — its `Coords` and a `TextEquiv` whose `Unicode` is the
  word, `conf` its confidence over 100 to four decimals where it has one —
  and a `TextEquiv` of the line's words joined by spaces.

A polygon, ALTO's and every PAGE XML `Coords`, is the quad's corners
upper-left, upper-right, lower-right and lower-left, each rounded to the
nearest whole number and clamped into the page, written `x,y` and parted by
single spaces, so a turned word keeps its turned box.

### The structured view (14.7, 14.8)

A tagged document says its own reading order, and that order is often not
the geometric one. `Document::structure()` returns the tree — `None` for
the majority of documents, which carry none, and **nothing is inferred for
them**: a tree guessed from geometry would be this engine's opinion about
reading order presented as the file's own statement of it.

```rust
let Some(tree) = doc.structure() else { return };      // untagged
let page = &doc.pages()[0];
let structured = tree.text_for_page(0, &page.text());  // the SAME TextPage
println!("{}", structured.plain_text());               // in structure order
println!("{} claimed, {} orphaned, {} unmarked",
    structured.matched, structured.orphans, structured.unmarked);
```

Each of these properties is a design decision:

- **It is a join, never a second extractor.** `text_for_page` takes the
  `TextPage` `page.text()` already produced. Two extractors would be two
  answers about one page, and the first bug would be a caller finding text
  in one that the other does not have. `text_for_page_with(index, page,
  &options)` joins the page `page.text_with(&options)` read: with
  `ignore_actual_text`, neither an element's nor a property list's
  `/ActualText` replaces anything, and every run is the glyphs its element
  claims, `TextSource::Glyphs`. The counts are of the page's characters by
  their `/MCID` either way: the same sequences are claimed, so `orphans` and
  `unmarked` are alike, and `matched` counts the characters the reading
  emits, the glyphs where a property list's text stood (`tagged_pdf.rs`'s
  `actual_text_is_ignored_when_asked`).
- **Nodes are runs, not elements.** An element's content and its child
  elements interleave — `/P [ 3 /Span[4] 5 ]` reads 3, then 4, then 5 —
  so one node per element would have to report 3 and 5 together and put 4
  after them. That is a reordering in the middle of a sentence, and it
  reads as a layout opinion rather than as a bug.
- **Orphans are counted, not appended.** A character carrying an `/MCID`
  no element claims is reported as a number, not silently added to the end
  where it would look like reading order.
- **A content item is identified by its stream and its number, never by
  the number alone.** 14.7.4.2 numbers marked-content sequences *within a
  content stream*, so `/MCID 0` in one form XObject and `/MCID 0` in
  another are two sequences; `/MCR /Stm` says which, `/StmOwn` says which
  object owns that stream, and both are read. An `/MCR` naming no `/Stm`
  means the page's own content stream, which is what almost every one of
  them is, and so does one whose `/Stm` names a stream of the page's
  `/Contents`, where Table 324 would have it left out. Without the pair,
  two forms on one page with overlapping ids give every element both
  sequences — a page that says everything twice while `matched`, `orphans`
  and `unmarked` all still look right.
- **An annotation's appearance is claimed where a reference names it.**
  `Page::text` reads no annotation, so `Page::structured_text` joins, beside
  the page's own text, the text `Page::annotation_text` reads of each
  annotation the page draws that some reference on the page names as
  `/StmOwn`: a sequence is keyed `(annotation, stream, /MCID)`, so an `/MCR`
  whose `/StmOwn` names that annotation and whose `/Stm` names its
  appearance stream (or a form the appearance runs) claims it in structure
  order, its characters the appearance's, placed where the page draws it;
  one that names another owner, or a stream no annotation draws, matches
  nothing. What an appearance's references claim counts in `matched`, while
  `orphans` and `unmarked` keep counting the page's own characters, and an
  appearance's sequences take no part in the `/ParentTree` cross-check,
  which is the page stream's; neither do those of a form that has a
  `/StructParents`, whose list they are in (14.7.4.4). `text_for_page` and
  `text_for_page_with` join the `TextPage` they are handed alone
  (`tagged_pdf.rs`'s `an_mcr_owned_by_an_annotation_claims_its_appearance_text`
  and `a_forms_sequences_are_in_the_forms_own_list`).

Element types are kept **twice** — `raw_type` as the file wrote it and
`standard_type` after `/RoleMap` — because a consumer that wants to know a
paragraph is a paragraph and one that wants the file's own vocabulary are
both real, and keeping one name loses the other. An unmapped custom type
resolves to itself (ruling 2).

On the write side, `PageBuilder::tagged(tag, |page| …)` draws inside a
marked-content sequence and records the element that claims it, so the tree
is correct by construction: there is no way to name a marked-content id
that was never written, and none to write one no element claims.
`tagged_keyed(tag, key, order, |page| …)` names the element as well: what is
drawn under one key on several pages is one element, which reads among its
siblings where `order` says. One that is given no key reads where it is drawn:
inside another element, at the place in that one's text where it is opened; as
one of the outermost, after every one drawn before it
(`an_element_without_a_key_reads_where_it_is_drawn`).

`tagged_with(&Tag, |page| …)` is the same with what an element says about
itself: `Tag::new(b"Figure").alt("…")`, `.actual_text`, `.expansion` (`/E`),
`.lang` and `.title` (`/T`) write 14.9's properties as text strings encoded
for the declared version, each only when stated. `open_tag(&Tag)` and
`close_tag()` are the same without a closure, for a caller whose paragraph
starts in one call and ends several calls — or pages — later: an element
still open when its page is pushed is closed there and reopened on the next
page begun, and `finish` writes the two halves as one element whose kids on
the second page are `/MCR`s with their own `/Pg` (14.7.2 Table 323). A
closure's element is the closure's to close — `close_tag` cannot reach it,
and what the closure opened and left open is closed when it returns. A
layer's closure (`optional`) is the same kind of scope, because its `EMC`
closes whichever sequence is innermost: an element opened outside the layer
cannot be closed inside it, and one opened inside it and left open is closed
when it returns — each would otherwise be a stream with a stray `EMC` or
content drawn after the layer still inside it. An
element that draws nothing is **kept when it says something** — an `/Alt`,
a `/Lang`, or `Tag::keep_empty()` for an empty table cell — and dropped
when it says nothing. `DocumentBuilder::set_language` writes the
catalog's `/Lang`, and `is_language_tag` is the shape check (14.9.2's
RFC 3066, BCP 47 in 2.0) a caller holding someone else's text makes first.
`DocumentBuilder::map_role(custom, standard)` writes the structure tree
root's `/RoleMap` (14.7.3), so a producer can keep its own type names and
still say what each one is: the element is written `/S /Chapitre` and read
with `raw_type` `Chapitre` and `standard_type` `Sect`. It refuses what a
reader could not use — remapping a standard type (ISO 14289-1 7.1: *standard
tags shall not be remapped*; the list is `STANDARD_STRUCTURE_TYPES`, shared
with the PDF/A validator's level A rule), an empty or identity entry, a
second target for one name, a loop, and a mapping past `MAX_DICT_ENTRIES`
(4 096) — the most entries of one dictionary this engine's parser keeps, so
a longer `/RoleMap` would be written and partly dropped on read.
`map_role_in` stops at the same number per namespace.
**PDF 2.0's structure namespaces** (ISO 32000-2 14.7.4, 14.8.6) are read and
written. `DocumentBuilder::add_namespace(uri)` registers one — refused below
2.0, since `/NS` and `/Namespaces` are 2.0 keys — and `Tag::namespace(id)`
puts an element's type in it: the element gains `/NS`, an indirect reference
to a Table 356 namespace dictionary, and the root `/Namespaces` lists every
namespace registered. `map_role_in(ns, custom, target, target_ns)` writes
that namespace's `/RoleMapNS` as the `[/type ns]` pair the approved errata's
14.8.6.2 EXAMPLE 1 shows, and refuses what veraPDF's published PDF/UA-2
rules forbid: a mapping inside one namespace (8.2.4-3), a standard
namespace's type mapped out of the standard namespaces (8.2.4-4), a type
the 1.7 namespace does not define, a second target and a loop.
`PDF_1_7_NAMESPACE`, `PDF_2_0_NAMESPACE` and `MATHML_NAMESPACE` are the
three URIs the specification names. The reader keeps
`StructElement::namespace` (the element's `/NS` URI) and
`standard_namespace` (where `standard_type` ended): it follows `/RoleMapNS`
across namespaces, puts an element naming none in the default namespace
after `/RoleMap` (14.8.6.1 as the errata state it), and says `None` rather
than guessing where no source this build could read says — a bare-name
`/RoleMapNS` value, or a namespaced element the global `/RoleMap` moved.
`StructureTree::namespaces` lists the root's array.
**An attribute a namespace defines** (14.7.6) is written by
`Tag::namespace_attribute(name, value)` into one attribute object of the
element's `/A` owned by its own namespace, `/O /NSO` with `/NS` naming it, and
read by `StructElement::namespace_attributes`: one `NamespaceAttributes` for
each such object, with the namespace's URI and each attribute's name and its
value as text — a string, a name, a number or a boolean; anything else is
dropped by name (`StructureWarning::AttributeIgnored`). An element of the
MathML namespace makes the document declare ISO/TS 32005's extension
([document-model](document-model.md), *Developer extensions*).
`Tag::associated_file` writes an element's `/AF` (ISO 32000-2 14.13) and
`StructElement::associated_files` reads it back
([document-model](document-model.md) has the type). The `/A`, `/Headers` and
`/AF` entries the whole walk reads are capped together at
`structure::MAX_STRUCTURE_VALUES` (2^20), since one shared array named by
every element would otherwise be read once per element; past it they are
dropped and `StructureWarning::ValuesCapped` says so once. What the walk
copies out — every string and name an element, its attributes, its files and
the namespaces hand back — is capped at `structure::MAX_STRUCTURE_BYTES`
(64 MiB), since one string may be named from every element; past it a string
reads as absent and `StructureWarning::BytesCapped` says so once, naming the
element. A namespace's `/RoleMapNS` is looked up one type at a time where the
document holds it and never copied, because any number of namespace
dictionaries may share one map.
`continue_at(order)` continues the innermost open element in a fresh
sequence that reads at `order`, for an element with something drawn
elsewhere — a picture painted before its text — that reads between two of
its runs.
A link annotation added with `PageBuilder::link` **while an element is
open** is a content item of that element: its `/K` gains an `/OBJR`
(14.7.4.3) naming the annotation and its page, and the annotation a
`/StructParent` whose `/ParentTree` value is a reference to the element
(14.7.4.4) — so `tagged(b"Link", …)` around the text and the `link` call is
14.8.4.4.2's `/Link` element. `link_for(key, …)` does the same for an
element named by `tagged_keyed`'s key, on any page and whether it is open
or not, for a layout that measures link rectangles after drawing. A link
outside every element is written in no structure; one `finish` does not
write — a dangling named destination — leaves no `/OBJR` and takes no key,
and `Tag::unlinked(kind)` says what an element is written as that has no
annotation in the end, for a `Link` whose target may yet turn out not to be
there.
`DocumentBuilder::end_elements(keys)` says that the elements with these keys
have all they will have, and so has every one under them. A document that goes
to a sink ([creation](creation.md), *A document written as it is built*) writes
them then, each once it is known of its links whether they lead anywhere, and
holds no more of them than their numbers, so that a tagged document of any
length need not be held; and whether or not it goes to one, a page that opens
such a key after that opens another element, and what comes later to the
element around it reads after it
(`tinker-pdf-cos`'s `build/structure.rs` has the tests).
`Tag::id(bytes)` writes `/ID` and the root's `/IDTree` (14.7.2 Table
322); an identifier is one element's, so the first in reading order keeps it,
or one that was ended with it before that came, and
`DocumentBuilder::duplicate_element_ids()` names the rest before
`finish`. `Tag::table(TableAttributes)` writes an attribute object owned by
`/Table` (14.8.5.7): `/Headers` (identifiers of the header cells that head a
cell), `/Scope` (`TableScope::Row`, `Column`, `Both`), `/Summary`, and the
spans. The reader hands back the same type — `StructElement::table` — and
`StructElement::id`, and `StructureTree::element_by_id` resolves a header;
a value Table 349 does not define is read as absent with
`StructureWarning::AttributeIgnored` naming the element, owner and key.
`Tag::list(ListAttributes)` writes what a list says of its numbering:
`/ListNumbering`, owned by `/List` (14.8.5.5), as a `ListNumbering`, and HTML's
`start` of a list and `value` of an item, owned by `/HTML-4.01` (14.8.5.2);
`StructElement::list` hands them back.
Nesting stops one level short of the reader's `MAX_NEST_DEPTH`, because
`finish` puts every page's elements under one `/Document`
(`opens_past_the_depth_cap_are_refused_and_still_paired`).
Appending to an element costs the same however many kids it already holds:
where its kids reach, which every resumption after a child and every link
asks, is kept beside them rather than walked each time, and `finish` finds a
keyed element's sibling, a `link_for` key's element and where that element's
kids reach through indexes rather than walks
(`an_element_of_many_kids_costs_its_kids` and
`a_tree_of_many_keyed_elements_costs_its_elements` count every kid's order
read and every key compared).

Coordinates are PDF default user space, y upward — the space the page's own
boxes are in; a display transform is the caller's. Its unit is a point but on
a page with a `/UserUnit`, which `Page::user_unit` gives
([document model](document-model.md)), and everything read off a page is in
it: quads and boxes, a font's size, an image's placement, a rule's weight, and
the measures the readings here compare with one — a rule no wider than 2, a
figure's padding of 3 — so a page reads the same with the entry and without
it. The `Device` trait, the interpreter, `TextDevice` and `RecordingDevice`
live in `tinker-pdf-content` and are architecture rather than public API — the
facade projects none of them, and ruling 11 is about what a *document* exposes,
not about whether a crate has an API of its own; see
[architecture](../architecture.md).

### A document's text with its structure

`Document::export(&ExportOptions)` ([design](../design/markdown-export.md))
gives a document's text for a reader that uses it again, `Export::blocks`:
headings with their level, paragraphs, lists whose items hold blocks of their
own, tables whose cells do, images and formulas, in reading order, with an
`ExportBlock::PageStart` before the first block that starts on each page.
`ExportOptions::pages` reads a run of them, and `ExportOptions::inference` a
tagged document by what it draws (`InferenceOptions::hide_structure`).

```rust
use tinker_pdf::export::{ExportBlock, ExportOptions};
for block in doc.export(&ExportOptions::default()).blocks {
    if let ExportBlock::Heading { level, content, .. } = block {
        println!("{level} {content:?}");
    }
}
```

**A tagged document is read from its structure tree**, in one walk of the whole
of it, so a paragraph, a list or a table a page break cuts is one block. `H1` to
`H6` have their level and `H` one more than the `Sect` elements round it; a list
is numbered as its `/ListNumbering` says, or else as its first label reads, and
an item whose number is not the one after the item before it states it
(`ExportItem::value`); a table is the grid the tree states, a range of pages
having the rows it holds a part of; a figure is an image that names each of its
drawings among `Page::images()`, with its alternate text, and what it says after
it, an image a layer hides and the ink of a Type 3 glyph being none; a note
comes after the text it stands in. What the page marks as an artifact is left
out, and what no element claims on a page the tree describes is left out and
counted (`ExportWarning::Unclaimed`).

**A document with no tree is read from what its pages draw**, and so is a page
a tree claims nothing of (`ExportWarning::Untagged`): in the inferred reading
order ([design](../design/reading-order.md)), without the running heads, the
running feet, the page numbers and what an artifact scope draws, a column's
footnotes after its text. A ruled table stands where it is drawn, joined across
the pages as `Document::tables` joins it, with its header once, its cells
holding text, images and the tables ruled inside them; an image stands in the
line or the cell it is drawn in, between the paragraphs it is drawn between, or
beside them. An exponent, a note's mark and the parts of a fraction are of the
row they are level with, though `Page::text` has them on lines of their own. A
page whose lines are mostly vertical or turned has them as its content draws
them, and says so (`ExportWarning::OrderDeclined`).

Where a **paragraph** starts the document's own rows say: under one that was
ended with room for more, under more white than most rows have between them, or
at one set in where the document sets first rows in, unless what the two rows
say goes on. One goes on over the foot of its column or its page. A **heading**
is a paragraph of three rows at most set larger than the document's text by the
step of a typographic scale, or one row in bold, that does not end as a
sentence does; its level is the place of its size among those of the document's
headings. A **list** is read from the marks its items open with, whether they
are drawn with the text or in an artifact scope before it: bullets, whatever
face of symbols draws them, dashes, and numbers in figures, letters or roman
numerals, the first by themselves and the others where a second goes on from
one, so a paragraph that opens with a year or a lone number is a paragraph. An
item holds what stands under its text, a list set further in among it. The
[design](../design/markdown-export.md) has each rule, and `inferred` is true on
every block they made.

**A block's text** has one space wherever white space or a gap sets two words
apart. A line goes on in the next with a space between, but with none before an
exponent or a note's mark, which `Page::text` has on a line of its own and which
stands against its word, none between two characters of a script that sets none,
none after a hyphen or a dash that stays, and a word a hyphen cuts in one piece,
as `rejoin_hyphens` reads it, so a word a column broke is one word. An image and
a formula stand in it where they stand in its line. A formula is `Page::math`'s,
with its MathML and its LaTeX, wherever all that it is made of is one block's,
the texts its element states for it and in it as much as its glyphs, and none of
that is said beside it. It is its characters where it is not or could not be read
(`ExportWarning::FormulaUnread`). An equation's number, a caption or a note in its
element is a text of its own.

**What stands out in it is marked** (`Inline::Emphasis`), strong or emphasised
or both: as the tree's `Strong` and `Em` elements say, where it has any, and
else as it is drawn, strong where `CharFlags` has it bold, by its face or by a
stroke that emboldens it, and emphasised where its face is an italic by its
name, its flags or its angle, or where its glyphs are slanted by more than five
degrees. The marks are round exactly the characters drawn so, with no white
space at their ends. A heading in bold is a heading and is marked no further, as
the head of a table's column is.

**A link is round what it can be followed from** (`Inline::Link`), an image
alone too, and says where it goes (`LinkTarget`): a URI as the document states
it, a page, or another file, with the name of the destination where it states
one. What a link is round is what its `Link` element claims, where it has one
that claims anything, and else the characters whose middle lies in its
`/QuadPoints` or its `/Rect`. One that is round nothing the export has, one that
goes nowhere — to a destination the document does not have, or to run a script —
and a page of more links than are read, or of ones to places that take more to
say than there is room for, are each named (`ExportWarning::LinkHoldsNoText`,
`ExportWarning::LinkGoesNowhere`, `ExportWarning::LinksUnread`).

**Each block says where it is drawn.** `Provenance::boxes()` is a page and a quad
for each line its characters are on, the smallest along the line that encloses
them and none of another block's; `Provenance::inferred()` says whether an
inference made the block, and not the tree.

**`Export::markdown()` writes it as Markdown**: CommonMark 0.31.2, which
`markdown::to_html`, as any reader of it, reads back to the same headings,
paragraphs, lists, tables and links.

```rust
let export = doc.export(&ExportOptions::default());
std::fs::write("report.md", export.markdown())?;
```

A list is `-` items or items with their own numbers, nested as the document's
are. A table is an HTML `<table>`, which CommonMark passes on, having no syntax
for one that spans; its cells hold HTML. `<div id="page-5"></div>` stands where
the fifth page starts, and a link to that page leads to it as `#page-5`. An
image is `![its words](p0005-000)`, named by its page from 1 and its place in
`Page::images()` from 0 as `tpdf images` names the file it writes for it, and a
formula its `<math>` element, which `Document::open_markdown` reads. Emphasis is
between asterisks, or in `<em>` and `<strong>` where CommonMark would not read
asterisks as that. Text that would be read as Markdown has a backslash before
what would open something, and nothing else has: `1\. ` at a paragraph's start,
`\*` anywhere, and `3.5 million` as it is.

**`Export::chunks()` cuts it into pieces of a size**, for a reader that takes a
text a piece at a time: each a run of whole sentences (UAX #29) of one section,
as many as have no more than `ChunkOptions::budget` characters as Markdown.

```rust
use tinker_pdf::export::ChunkOptions;
let chunks = export.chunks(&ChunkOptions { budget: 2_000 });
std::fs::write("report.json", chunks.to_json())?;
```

Every heading starts a chunk, and each `Chunk` has the headings it is under
(`headings`), its text (`text`), the pages it is drawn on (`pages`) and where on
them (`boxes`), a quad for each line of each block. One after another the chunks
say what the document does, with no sentence cut and none left out. Each is
Markdown by itself: an emphasis that a cut is in the middle of is closed and
opened again, and a list goes on with the item's own number. A table is cut
between rows that no cell spans, with the rows that head it in each piece,
unless those take more than half of the budget; and a link that a cut is in the
middle of goes on after it, unless where it goes takes that much to say. A
sentence, an image or rows that a cell joins with more characters than the
budget has are a chunk of their own that says so (`oversize`).
`Chunks::to_json()` writes them as RFC 8259 JSON:
`{"format":"tinker-pdf/chunks","version":1,"chunks":[…]}`, a chunk a line, its
`version` `CHUNK_FORMAT_VERSION`; the [design](../design/markdown-export.md) has
the schema.

## Refused by name

| What | Typed name | Why (one line) | See |
| --- | --- | --- | --- |
| A font resource the page names but the build cannot resolve | `TextWarning::UnknownFont { name }` | emitted by `Page::text()`, deduplicated, naming which resource — absence stays distinguishable from emptiness | ruling 2, [rulings](../rulings.md) |
| A code with no `/ToUnicode` entry and no encoding that names it | `TextWarning::UnmappedCode { code }` | emitted by `Page::text()` once for each such code a page shows, at most 64, before its glyph is dropped, or kept with no text in an `/ActualText` span none of whose glyphs reads or that states nothing: a glyph that decodes to no text is reported rather than invented, so a page with text this build could not decode is told from a page with less text; `TextOptions::unmapped` keeps it instead as a private-use character standing for its code or its glyph, reported all the same, and `TextOptions::match_outlines` reads it where a known font draws its glyph | 9.10.2, ruling 2 |
| A glyph read by its outline that two known glyphs, standing for different text, each draw | `TextWarning::OutlineAmbiguous { code }` | under `TextOptions::match_outlines`, once for each code, at most 64: a wrong character is worse than none, so the glyph is read as neither, and its code as it is without the option | [design](../design/glyph-matching.md), ruling 10 |
| A search for a glyph's outline past 2²⁷ steps, one a page's look-ups have spent before it, or one that finds nothing where a font was left out of the known ones | `MAX_MATCH_STEPS`, `TextWarning::OutlineSearchCapped { code }` | under `TextOptions::match_outlines`, once for each code, at most 64: outlines and fonts are a hostile file's to make many, and a glyph not found because the search stopped is told from one no known font draws | [design](../design/glyph-matching.md), ruling 2 |
| A matched text not written into its font: a code whose text would have another glyph drawn, or that no string of the font can show; a composite font of a published character collection, or under a predefined CMap that is not an identity one; a font written into a resource dictionary itself; and one that does not read, or would state more than a `/ToUnicode` is written with | `CorrectionOutcome::Stated`'s `left_out`, `CorrectionOutcome::OfCollection`, `OutlineMatches::direct`, `CorrectionOutcome::NotRead` and `TooLarge` | under `write_matched_to_unicode`: a correction may change nothing a page draws and hide no text the document states, by the collection's own map among it, and a font that is no object has nothing to be written to | [design](../design/glyph-matching.md), 9.10.2, ruling 10 |
| A document's glyphs past the steps sixty-four readings of a page take, or past 2¹⁹ codes kept | `OutlineMatches::whole`, `false` | under `Document::outline_matches`: what is read of a document is bounded as what is read of a page is, and a code left unread for it is told from one no known font draws | [design](../design/glyph-matching.md), ruling 2 |
| Form XObject / Type 3 / soft-mask nesting past 16 levels | `MAX_FORM_DEPTH`, said to the device as `Device::depth_refused` | recursion is refused rather than allowed to overflow the stack, and told, so a page missing what was nested past the cap is told from one that drew nothing there | 8.10 |
| A form, a soft mask's group or a Type 3 glyph procedure run again inside itself, directly or through the others | `Device::recursion_refused` | a cycle has no last run: refused at its first repeat, by the stream's identity, it draws once, where the depth cap ended it only after two or more runs to the sixteenth | 8.10 |
| Nested runs past 4 MiB and 4 096 bytes for every byte of content reached, each run its stream's length and 256 bytes | `NESTED_WORK_FLOOR`, `NESTED_WORK_RATE`, `NESTED_RUN_COST`, said to the device as `Device::nested_budget_spent` | a tree of distinct forms or glyph procedures, each drawing the next many times, is no cycle and no group, and only a budget bounds it; scaled to what the file holds, it lets a page run its content four thousand times over, and a stream's first run always fits, so only further runs of content already drawn are passed over | 8.10, 9.6.5 |
| More than 2 000 transparency groups and soft masks' groups run in one stream | `MAX_GROUP_RUNS`, said to the device as `Device::group_budget_spent` | a budget, not a depth: a group that draws itself twice is two to the sixteenth runs inside the depth cap, and a device that declines groups still runs each one's content | 11.6.6 |
| A command stream that would have its reader hold more than its budgets — 2^24 records, 2^30 bytes, cells nested 8 deep, functions 32 and colour spaces or halftones 8 | `CommandError::OverBudget { budget }`, naming which | a stream is a host's bytes, and every length, count and reference in it is hostile: refused whole rather than read in part, under budgets a caller can set (`Budgets`) | [design](../design/command-stream.md) |
| A command stream of a newer major version, or of this minor or older carrying a kind it does not define | `CommandError::NewerMajor { found, read }`, `CommandError::UnknownRecord { kind }` | a newer minor only adds kinds and appends fields, which a reader steps over; a newer major may change what any record means, and an unknown kind of a minor this build reads is damage | [design](../design/command-stream.md) |
| More than 4 096 open marked-content scopes | `MAX_MARKED_CONTENT_DEPTH` | scopes past the cap go unreported, and unreported means *visible* — a runaway stream must not hide a page | 14.6.2 |
| A document search reading an attached PDF more than 4 levels down, an attachment decoding to more than 32 MiB, or more than 256 attachments in one search | `UnsearchedReason::TooDeep`, `TooLarge` and `TooMany` beside `MAX_ATTACHMENT_DEPTH`, `MAX_ATTACHMENT_BYTES` and `MAX_SEARCHED_ATTACHMENTS` | each attachment past a cap is named in `DocumentSearch::unsearched` with its path, never counted as having no hit (ruling 10) | [design](../design/document-search.md) |
| A document search of what a document's annotations say past 256 MiB | `UnsearchedReason::Annotations { from }` | any number of pages may list one annotation, and any number of annotations have one text; the annotations of page `from` and of the pages after it are not searched, and `unsearched` says so (ruling 10) | [design](../design/document-search.md) |
| A document search reaching a document no password opens: the document searched, or an attached PDF the empty password does not open | `UnsearchedReason::PasswordRequired`, `UnsupportedEncryption` | the search has no password of its own to try but the empty one; the document is named in `unsearched` and nothing in it is read | [design](../design/document-search.md) |
| A detected link whose target has a character no IRI has, written as a link annotation | `LinkOutcome::NotAscii` | it stands for no URI (RFC 3987 2.2), and 12.6.4.7 makes a `/URI` one; the link is reported by `create_links` and not written | 12.6.4.7 |
| A document added to a text index that no password has opened, or encrypted with a handler this build does not implement | `IndexError::Unreadable(UnsearchedReason)` | the index reads no text it cannot read, and a document refused leaves it as it was, so an absent word is never one the index could not see (ruling 10) | [design](../design/text-index.md) |
| A document of more than 2^22 words added to a text index | `IndexError::TooManyWords`, beside `MAX_DOCUMENT_WORDS` | a word costs about a hundred bytes of postings, place and quads; the document is refused whole with the index as it was, rather than indexed in part, which would answer every later word as absent | [design](../design/text-index.md) |
| A text-index `Near` query of more than 1 000 positions | `QueryError::OverCap { asked, cap }`, beside `MAX_PROXIMITY` | each match of the left operand reads the right's matches within the distance, so what a query reads grows with the number a caller states; refused whole, reading nothing | [design](../design/text-index.md) |
| A text-index `Fuzzy` term of more than 2 edits | `QueryError::OverCap { asked, cap }`, beside `MAX_EDIT_DISTANCE` | the prefixes the walk enters grow with the dictionary's breadth to the power of the distance, and past 2 a word of five letters reaches most words of its length; refused whole, walking nothing | [design](../design/text-index.md) |
| A text-index query string that folds to no word or to more than one, and an `And`, `Or` or `Phrase` holding nothing | `QueryError::NotOneWord`, naming the string, and `QueryError::Empty` | a term is one word, so a caller who means several says `Phrase`; an operator over nothing has no answer to give | [design](../design/text-index.md) |
| Text shaping while **reading** — Arabic joining, ligature substitution | — | the producer positioned every glyph and re-shaping them would be wrong; a ligature extracts as whatever its `/ToUnicode` says, and `TextOptions::split_ligatures` divides its box among the letters that names, which shapes nothing. Bidi *reordering* is not refused: ruling 14 puts a right-to-left line into logical order | [design/shaping.md](../design/shaping.md) |
| L4 mirroring undone in extraction, and a paragraph's direction read off its lines | — | ruling 14 reads each line's direction off the line and swaps no character: whether a producer's `/ToUnicode` names a mirrored glyph's character or its shape is not on the page. On a page that declares no direction for it (a structure element's `/WritingMode`, above), a line of a right-to-left paragraph that holds nothing left to right and opens with a mark of `Bidi_Class` `CS`, `ON`, `ES` or `ET` that is not `Ps` or `Pi` — a dash, a bullet, `*`, `#`, `%`, an ellipsis, a straight or closing-form quotation mark used to open; `— שלום` — draws as a quoted word and its trailing mark, and reads `שלום —`: the comma tie-break's known limit, pinned by `a_right_to_left_line_opening_with_a_dash_reads_the_dash_last`. Not with an opening bracket or quotation mark where `/ToUnicode` names the typed character (`(١) بند`, `“שלום`; `a_right_to_left_line_opening_with_a_bracket_or_quotation_mark_reads_as_typed`) — where it names the mirrored glyph, `»` for `«`, the line reads like a dash — nor with a European number after the mark (`(1) פריט`, `— 2026 שלום`, `• 5 תפוחים`, which no left-to-right paragraph draws; `a_right_to_left_line_opening_with_a_mark_and_a_number_reads_as_typed`); still with Arabic-Indic digits, `— ١ بند` reading `١ بند —`, or a number further on, `— שלום 5 חו`. A mark of several characters reads reversed as well, in the order drawn: the line `<p dir="rtl">?! שלום</p>` draws reads `שלום !?` where nothing declares its direction. The EPUB writer's book declares it, and reads `?! שלום` as typed, the mark styled apart or not (`a_run_of_neutrals_opening_a_right_to_left_line_is_drawn_as_typed`) | ruling 14 |
| Telling apart two texts UAX #9 draws alike | — | the algorithm is not one-to-one, so no reader can: `logical_order` returns the first order its search reaches that draws the line, and says which (`שלום now 2026`, not `שלום 2026 now`). Some of `BidiCharacterTest.txt`'s lines, each holding a bracket pair, read back as another text the same picture could be (N0 pairs brackets in logical order, and they are drawn mirrored). The paragraph's direction is such a choice where the line alone cannot make it: with no `dir`, a line with Arabic at both ends and a Latin run in brackets between, `… عوامل عدّة (HDAC). وقد …`, is a left-to-right paragraph's, its pair drawn facing inward — exactly the line a right-to-left paragraph whose `/ToUnicode` names the mirrored glyph draws for `وقد … (HDAC) … عوامل عدّة` — and on a page that declares no direction for it, it reads as that one, `(HDAC).` coming back `.)HDAC(`: both readings draw the line, and ruling 14's bracket tie-break counts only a pair facing outward. A page that declares the line's direction (a structure element's `/WritingMode`, above) reads it as typed, as the EPUB writer's book does. Pinned by `a_dirless_line_with_arabic_at_both_ends_and_latin_in_brackets_reads_as_its_drawn_alike_twin` | ruling 14 |
| Brackets typed closing before opening, each set against the text between them | — | a known limit of ruling 14's bracket tie-break: where both paragraph directions draw a line that draws a closing bracket left of an opening one, and the other direction's reading pairs more brackets in all and more of them facing outward and set against what they enclose, that reading is taken — so `x)שלום(y` in a left-to-right paragraph, drawn `x)םולש(y`, reads `y(שלום)x`, and so does a sentence written in this shape, `x)שלום(y and a)עולם(b`; a text typed so is a fragment rather than prose. Pinned by `brackets_typed_closing_first_against_a_word_read_as_the_other_direction_pairs_them` | ruling 14 |
| A line holding one bracket of a pair a line break parted, or quotation marks, whose two ends disagree | — | ruling 14 reads a line's direction off the line, and BD16 pairs no quotation mark, so the bracket tie-break has no pair to count on such a line: where its ends disagree its majority decides, and where its Latin letters outnumber its right-to-left ones it reads as a left-to-right paragraph's. A right-to-left paragraph's line that holds the second half of a bracketed Latin run, `deacetylase). وقد أصبحنا`, reads `وقد أصبحنا .)deacetylase`; one whose `(see` the line before holds, `[HDAC] here). وقد …`, is read as a text in which `[HDAC]`, drawn facing inward because the paragraph's `see` stood before it, pairs nothing, `HDAC] here[).`; and `“histone deacetylase”` closing a paragraph reads `”histone deacetylase“`. A justified line that opens with `( ` is cut at its stretched space, since the pen is not carried after neutrals alone (the text device above), and its bracket reads apart from its pair; and where the EPUB writer draws a run that opens with a stretched word space, ` (`, with its space first (`paint::opens_with_its_word_space`), the space falls inside the pair, which then hugs nothing, and the bracket tie-break leaves the line left to right. A line read in another direction than the lines round it is in no paragraph with them, so their text does not turn it | ruling 14 |
| A line of a list that lies as a wrapped paragraph's does | — | three lines or more, each item ending where a wrapped line would: an item that opens with a range or a currency sign after one that ends in Arabic reads it as the paragraph would have drawn it, `20-10` for `10-20`, since nothing on the page tells the two apart. A page that states the line's text reads it as stated, as the EPUB writer's book does (`epub_conservation.rs`'s `a_line_after_a_forced_break_reads_as_typed_in_the_paragraph_a_reader_finds`) | ruling 14 |
| Reading order for an **untagged** document | — | `plain_text()` reports lines and blocks in content-stream order — geometry decides only whether two glyphs are one line and two lines one block, and within a line only where it holds a right-to-left character (ruling 14); a structure tree is read when the document carries one, and never invented when it does not. `Page::text_in(ReadingOrder::Inferred)` is the opt-in request, answered by a type of its own — columns found from the whitespace between lines, blocks ordered down each column, a block across the columns read before the ones under it, running heads, feet and page numbers found by their recurring on the pages around and read first and last with their roles, footnotes read after the body in the order of their reference marks, a ruled table read as one block in its own order — and never the default ([design/reading-order.md](../design/reading-order.md)) | 14.8 |
| Characters and images that no structure element claims and no artifact scope marks, on a page the tree claims others of, in an export | `ExportWarning::Unclaimed { page, characters, images }` | the tree says what the page's text is, as it does to the structured view, which counts them as `orphans` and `unmarked`; read in among the rest they would stand nowhere the tree puts them, so they are left out and counted (ruling 10) | [design](../design/markdown-export.md) |
| A page the structure tree claims nothing of, in an export | `ExportWarning::Untagged { page }` | its text is read as an untagged page's is and stands where its number puts it: never an empty page, and never what the tree states | [design](../design/markdown-export.md) |
| Reading order on a page whose lines are mostly vertical or turned, in an export | `ExportWarning::OrderDeclined { page, reason }` | the inferred order is of lines that run across the page ([design](../design/reading-order.md)); the page's lines are exported as its content draws them, in paragraphs, rather than as an empty page or in an order nothing supports | [design](../design/markdown-export.md) |
| A formula that `Page::math` gives no elements of, that the tree gives to two blocks, or a part of which is in a running head, in an export | `ExportWarning::FormulaUnread { page }` | it is exported as its characters, where they stand: a formula whose elements would be a guess, or whose halves the document says are apart, is none | [design](../design/markdown-export.md) |
| A figure that claims no image drawn on its page, in an export | `ExportWarning::FigureUnplaced { page }` | a chart drawn as paths is no image `Page::images()` lists; the figure stands with its alternate text and names none | [design](../design/markdown-export.md) |
| A link that is round nothing an export has; one that goes nowhere, to a destination the document does not have or to run a script; and what a page has past 4 096 links, 2¹⁶ quadrilaterals of them or 2²⁶ questions of whether one of them holds a character, or an export past 64 MiB of where its links go, each time it says that costing the bytes the file states it in but for the first 256 | `ExportWarning::LinkHoldsNoText { page, index }`, `ExportWarning::LinkGoesNowhere { page, index }`, `ExportWarning::LinksUnread { page }` | a link stands in a text round some of it, and one that no reader of the text could follow is not marked: each is named by its place in `Page::links` rather than dropped (ruling 10); annotations, their heaping on one another and a long URI that many of them share are a hostile file's to make many, and the text is all there without them | [design](../design/markdown-export.md), 12.5.6.5, 12.6 |
| An `/MCR` whose `/Stm` does not name a content stream | `StructureWarning::ContentStreamNotAStream { element, stream }` | a stream is always indirect (7.3.8), so the value names nothing that could hold a sequence; read as though `/Stm` were absent rather than keyed on an object with no content, which would make the sequence findable nowhere | 14.7.4.2 |
| An `/MCR` carrying `/StmOwn` without the `/Stm` it qualifies | `StructureWarning::StreamOwnerWithoutStream { element, owner }` | Table 324 permits the owner only beside a stream; an owner alone names the owner of a stream nobody named, so it is dropped | 14.7.4.2 |
| An `/MCR` with no `/Stm` whose `/MCID` is in no page-stream sequence but in exactly one other stream on the page | `StructureWarning::ContentStreamAssumed { page, mcid }` | a producer that tags content inside a form and omits `/Stm` writes something 14.7.4.2 does not define; where one reading exists it is taken and named, and where two streams share the identifier it is refused, because that is the collision `/Stm` exists to resolve | 14.7.4.2 |
| More than 16 384 images on a page whose regions are asked for | `InferenceWarning::TooManyImages { images }`, beside `MAX_TABLE_RULES` | the cap the interpretation holds a page's rules and fills to; past it no image is placed rather than an arbitrary first part, and the page says how many it drew | [design](../design/reading-order.md) |
| More than 16 384 paths on a page whose model is asked for | `ModelWarning::TooManyVectorBlocks { drawn }`, beside `MAX_VECTOR_BLOCKS` | each painted path is a block the model holds and the rules among them are compared for merging; past the cap the page keeps no block rather than a first part of them, says how many it painted, and its text is read as ever | [design](../design/structured-text.md) |
| A formula of more than 4 096 glyphs and bars, and the whole of the mathematics on a page that heaps its glyphs on one another | `MathWarning::ZoneTooLarge { glyphs }`, beside `MAX_MATH_GLYPHS` | reading a formula compares its parts with one another, so what one costs grows with the square of its glyphs; the zone is answered with its box and its characters and is not read | [design](../design/math-extraction.md) |
| What nests deeper than 128 elements in a formula, its `math` the first | `MathWarning::NestedTooDeep`, beside `MAX_MATH_DEPTH` | whoever reads the elements goes down them, so a page would say how much stack that takes; what nests deeper is its tokens side by side | [design](../design/math-extraction.md) |
| A formula on a page some of whose rules were not read: more than `MAX_TABLE_RULES`, or under a clip that is no rectangle | `MathWarning::RulesUnread { rules }`, on each inferred zone of the page | a fraction whose bar is one of them reads as two lines, so the page says how many it lacks (ruling 10) | [design](../design/math-extraction.md) |
| A table attribute with a value Table 349 does not define — a `/Scope` that is not `/Row`, `/Column` or `/Both`, a span below one, a `/Headers` entry that is not a string — or an attribute a namespace owns that is an array, a dictionary or null | `StructureWarning::AttributeIgnored { element, owner, key }` | read as absent rather than guessed at; the element and its other attributes are read as usual, so a table whose headers head nothing stays distinguishable from one that said something this reader could not read | 14.8.5.7 |
| More than 2^21 `/K` entries across one structure tree, elements and content items alike | `StructureWarning::EntriesCapped`, once; the rest of the tree is not read | one array of marked-content identifiers may be shared by reference among all the elements a tree may have, each of which reads it again (`a_shared_array_of_content_stops_on_the_entry_budget`) | ruling 1 |
| More than 2^20 `/A`, `/Headers` and `/AF` entries across one structure tree (`MAX_STRUCTURE_VALUES`) | `StructureWarning::ValuesCapped`, once | a per-array cap does not bound them: one array shared by reference among every element is read once per element, 2^38 entries from a file of kilobytes (`shared_header_and_file_arrays_are_retained_within_one_budget`, `a_shared_attribute_array_is_visited_within_the_walks_values_budget`); every element is still read | ruling 1 |
| More than 64 MiB of strings and names copied out of one structure tree (`MAX_STRUCTURE_BYTES`) | `StructureWarning::BytesCapped { element }`, once; the string reads as absent | one indirect `/NS`, `/ID`, `/Alt` or `/Headers` string may be named from every element and would be copied once per mention — a mebibyte `/NS` shared by 2^18 elements is a quarter of a terabyte (`a_shared_namespace_is_copied_within_the_walks_copy_budget`); every element and its type are still read | ruling 1 |
| An element `/NS` that is not an indirect reference to a namespace dictionary carrying Table 356's required `/NS` URI | `StructureWarning::NamespaceIgnored { element }` | read as naming no namespace — the default one, after `/RoleMap` — rather than keyed on an object that names nothing; like `AttributeIgnored`, not a fault in the tree's shape, and the PDF/UA census does not count it as one | ISO 32000-2 Table 355 |
| Which namespace a type lands in after a **bare-name** `/RoleMapNS` value, or after the global `/RoleMap` moves a type that named a namespace | `StructElement::standard_namespace` is `None` | the Arlington model permits the bare name and the errata quote only the `[type ns]` pair and the global map's use for elements in no namespace; neither says which namespace either result is in, and `None` is that, said rather than guessed. The type itself is still resolved | ISO 32000-2 14.8.6.2 |
| Table and List attributes reached through an element's `/C` and the root's `/ClassMap` | — | `StructElement::table` and `StructElement::list` read the `/Table` and `/List` owners' attribute objects in `/A` only; 14.7.6.2's classes are a second source of the same attributes that no writer here emits for a table or a list, so it is named rather than half-read. A Layout `/WritingMode` is read through both (declared direction, above) | 14.7.6.2 |
| A written link that wraps across lines as **one** annotation with `/QuadPoints` | — | `PageBuilder::link` takes one rectangle, so a wrapped link is one annotation per rectangle, each an `/OBJR` of the one `/Link` element — which ISO 32000-1 14.8.4.4.2 permits ("one or more link annotations") and which the PDF Association's approved erratum 133 to ISO 32000-2 replaces, for a 2.0 document, with a single `/OBJR` to one annotation whose `/QuadPoints` mark each line | 14.8.4.4.2; ISO 32000-2 14.8.4.7.3 |

The rendering side of a hidden layer is reported too —
`RenderWarning::HiddenOptionalContent { layer }` names which layer was not
painted — but that row belongs to [rendering](rendering.md).

## Verified

`crates/tinker-pdf/tests/page_images.rs` builds each fixture with
`DocumentBuilder` from a known sample array and asserts `Page::images()`
returns exactly that array and the stated space — grey, RGB, CMYK, indexed
with its palette, ICC with its profile's bytes, one bit a sample with its row
padding, sixteen bits a sample whole, `/Separation` and `/DeviceN` with their
colorants, a colour-key mask and a soft mask; an image drawn twice and inside
a form listed once with three placements; an image only a form's resources
name found through the form's scope; an image only a tiling pattern's cell
draws listed with its pattern (`an_image_in_a_tiling_cell_is_listed_with_its_pattern`),
and one only a soft mask's group draws — named in the group's own resources,
in the scope that set it through a form, or by a form only the group's
resources name — listed with the group at the `gs`'s CTM and `/G`'s `/Matrix`,
`/SMask /None` listing nothing and an image's own `/SMask` never placed
(`an_image_in_a_soft_mask_group_is_listed`); an image only a stamp's
appearance draws listed with the placement 12.5.5's fit gives and the
stamp's position in `/Annots`, only the `/AS` state's image of a stamp with
states, nothing a hidden stamp or a pop-up draws, and an image the page and
an appearance both draw listed once with both placements, each with its path
(`an_image_in_an_annotation_appearance_is_listed`); an image drawn
axis-aligned, turned, skewed, mirrored, inside a turned form and degenerate,
and an inline image, each placement's resolution held, on a page with no
`/UserUnit` and on one of 2, to the expression recomputed from the placement
listed and, where the lengths are whole, to the number worked by hand, the
degenerate placement's to none and a soft mask with none
(`each_placements_resolution_is_its_matrixs`); inline images, one naming a page colour
space resource; a fax, lossless, one bit a sample even where its dictionary
claims eight, and a damaged fax, as an XObject and inline, whose `warnings`
are the reasons the render of the same page names; an indirect colour-key
mask read as the renderer reads it; a JPEG held to the decoder's own output;
hostile dictionaries and hostile inline images listed without a panic; and a
deterministic mutation sweep. `hostile_input.rs` and the `render_page` fuzz
target call `images()` on every page they reach. `jpx_images.rs`'s
`a_jpx_opacity_channel_is_listed_as_decoded` wraps T.800 J.10's codestream —
`annex-j10.j2c`, which the filters crate holds to the standard's
transcription — in a JP2 whose four-column `pclr` and `cdef` make the fourth
channel opacity, of either type, and lists, as an XObject and inline, under
`/SMaskInData` 0, 1, 2 and none, an `opacity` equal to the decoder's own
channel and to the palette's fourth column over J.10.5's nine samples, its
type and `/SMaskInData` as written, and colour samples the decoder's.
`image_files.rs`'s `a_coded_image_passes_through_byte_for_byte` holds a JPEG
this engine's encoder wrote, a committed JP2 file, the same with a `jpx `
brand, J.10's bare codestream, a hand-coded G3 fax in both polarities, a G4
fax the engine's encoder wrote and T.88 Annex H.1's third page split between
its stream and `/JBIG2Globals` — as XObjects, behind `/ASCIIHexDecode`, and
inline but for JBIG2 — to files of their codec's kind that carry the codec's
input byte for byte and decode through this engine's decoders to
`PageImage::samples`; each fax's TIFF read back by `tiff_image` as the same
strip, `/K`, geometry and polarity at its placement's 144 samples an inch;
and a JPEG under `/Decode [1 0 1 0 1 0]` naming it.
`what_a_file_does_not_carry_and_what_has_no_file_are_named` holds each
`NotCarried` to the key that names it, a fax's `/Decode [1 0]` to the TIFF's
photometric, and each refusal to its case. `image_png.rs`'s
`samples_leave_as_png_at_their_own_depth` reads each PNG back at its own
depth — its chunks through `png_scan`, its rows through 7.4.4.4's PNG
predictor — and holds grey at 1, 2, 4, 8 and 16 bits, RGB at 8 and 16, an
indexed image, an ICC-based one and an RGB and a grey image with a soft mask
to the image's samples, palette, profile and alpha exactly, with nothing
named, and a CMYK and a `DeviceN` image to their refusals;
`what_a_png_cannot_carry_is_named` holds RGB at 4 bits widened, a grey
palette, each colour key's `tRNS` and a range of colours named, a soft mask of
another size and one with a `/Matte`, a calibration, a `/Decode`, an image
mask, `Lab`, `Separation` and an `/Indexed` space over CMYK, and a stream
shorter than its geometry.

`tpdf images` is held the same way in `tools/tpdf/src/images.rs`: a document
built from known arrays — RGB drawn twice, grey, a one-bit indexed image with
a soft mask, a one-component ICC-based image — is listed and written out, and
each file is the array the builder was handed: the indices, and beside them
the palette they index, the soft mask's opacity beside its image, the profile
beside the ICC-based samples, and nothing else in the directory. A
hand-written page holds the rest of the space the same way — a `CalGray`,
`CalRGB` and `Lab` image's parameters on the listing line, and the profile
under an indexed base, a separation's alternate and an ICC space's own
`/Alternate` each in its own file — and a stencil mask's samples, a refused
image and a damaged fax's leniency each reported under its image.
`every_placement_path_and_the_opacity_channel_are_listed` lists one image the
page, a tiling cell, a soft mask's group and an annotation's appearance draw
as one line naming the four paths in order, and a JPEG 2000 image whose
`cdef` types an opacity channel — J.10's codestream through a four-column
palette — with its `/SMaskInData` on a line that names no path, the page's
content alone drawing it, its `-opacity.raw` equal to `PageImage::opacity`'s samples and to the
palette's fourth column. `each_image_is_written_as_a_file_a_reader_opens`
writes the built document with `--files`: each image's file is the bytes
`Page::image_files` hands back, four PNGs and nothing raw beside them, each
line carrying its placements' resolutions — 7.2 samples an inch, drawn twice
for the RGB image — and the indexed image the soft mask it does not carry;
and on a hand-written page a damaged fax comes out as the facade's TIFF,
while a CMYK image and a JPEG that will not decode are each named under
their lines, `no file:` with the refusal, after the listing's own refusal
where it has one.

`crates/tinker-pdf-content/tests/complexity.rs` holds the interpreter to
[resource exhaustion](../design/resource-exhaustion.md)'s size-scaling law
through `interpret_counted`: the tokens and operators of a stream at four
times a size are at most 4.4 times those at that size, for more operators,
a longer run of operands, deeper `q` and `BDC` nesting, more inline images, a
form drawn more often and forms nested deeper, each with the device's calls
counted from the shape and alike through `interpret`.

`crates/tinker-pdf/tests/link_detection.rs` builds a page of Helvetica lines
that write every kind of link — wrapped across a soft line break after a
`/`, a `?` and a hyphen, in brackets, at a sentence's end, beside an address
and after `mailto:` — and a page of prose that writes none, and holds
`Page::detected_links` to exactly those links, in reading order, with their
kinds, texts, targets and a quad a line computed from the characters
`Page::text` reports, in both build configurations; `src/links.rs`'s unit
tests hold each rule on single lines and pairs of lines, and a region holding
a point whichever order its corners come in.
`created_links_validate_and_read_back` writes the link page's links, with a
link of the producer's own over one of them, a page whose URL has a host
outside ASCII beside an address, and the page of prose, through
`create_links`: every link written but the covered one, and one whose target
is no IRI reported `NotAscii`; the saved file held to the strict validator, its
links read back by `Page::links` as `/URI` actions to the detected targets, the
host outside ASCII percent-encoded, and by
`Page::annotations` with the quads written inside each `/Rect`, and a second
run on the same editor and on the saved file writing nothing.
`determinism.rs`'s `created_links_are_the_same_bytes_on_every_target` pins the
saved bytes ([determinism](determinism.md)).

`crates/tinker-pdf/tests/selection.rs` holds selection to its rules over
pages built with a face synthesised to cover them and
`DocumentBuilder::glyph_run`, each run turned by its own matrix, every expected
quad and position worked out from the glyph boxes `Page::text` reports: a
selection on lines turned 30, 90 and 135 degrees is the oriented union of
its glyph boxes; a selection ending inside a right-to-left word of a
left-to-right line is a quad for each run along the line; word and line
snaps extend to their unit and no further than a line; a selection across
lines and blocks follows the content stream's order of blocks, the block
read first drawn at the page's foot; and a point in a margin, between
columns, past a line's end and inside two kerned glyphs' overlap hits the
character the rule names, ties and all; a copy reads a right-to-left word's
letters in logical order, a turned line as it reads, two blocks with no blank
line between them and a whole page as `plain_text()` less its last line feed;
and a rectangle copies the characters whose centres it holds, cutting two
words, and the same on a page turned by `/Rotate 90`, the rectangle drawn on
its picture and carried back through `Page::view_to_user`, the picture
restated in the test — in the default and `bundled-fonts` builds.
`select.rs`'s unit tests hold the distance to a quad, turned and with no
area, what is not there, a column's progression, a copy's lines and a
rectangle's edges. `determinism.rs`'s `selection_is_stable_across_targets`
pins the hits, selections, copies and carried points of turned,
right-to-left and rotated pages.

`crates/tinker-pdf-content/tests/regex_match.rs` holds the matcher to what a
match is: every construct over a line with its hits worked out by hand, the
classes over the vendored UCD's members beyond ASCII and `\b` over UAX #29's
segmentation among them; the leftmost-first choices, the empty-iteration rule
at every depth the repetitions nest and in counted copies, and empty
preferred matches; the counted guard
`a_hostile_pattern_costs_work_linear_in_the_text`, which holds `(a*)*b`,
`(a|aa)*c`, `(x+x+)+y` and `x*y|x` over lines of 5 000 and 10 000
characters within `states()` times one more than the line's length and
`x*y|x` to its hit a character, and is in the determinism roster with the
guard suite's targets; `MAX_PATTERN_STATES` driven to its edge and one past
it; and, over generated patterns and lines, that the one pass finds exactly
the hits searches run one after another find, by a backtracking reading
written in the test from the rules, and that no pattern and no line panics
the matcher or passes the work bound.

`crates/tinker-pdf-content/tests/regex_syntax.rs` holds the search pattern
parser to its syntax: every construct the syntax admits and the tree it is
read into, worked out by hand; every kind of malformed pattern with the byte
offset its error names, backreferences and look-around refused by name; each
cap driven to its edge and one past it, the nesting cap on a thread whose
stack is 64 KiB, where the deepest tree the cap admits is parsed and dropped;
and, over arbitrary text, that nothing panics the parser and that a needle
with its punctuation escaped is read as its characters.

`crates/tinker-pdf/tests/regex_search.rs` holds the page search by pattern,
in the default and `bundled-fonts` builds, over pages drawn through a face the
test synthesises: `each_construct_finds_its_known_hits_on_a_page` searches a
page for a pattern of every construct — code points, the classes and
shorthands over characters beyond ASCII, both anchors and both boundaries,
greedy and lazy counts — and holds each hit to the quad worked out from the
glyph boxes `Page::text` reports; `the_options_compose_with_a_pattern` holds,
in each of the eight combinations of the three switches, a pattern spelling a
needle — escaped, with code points — to `search_with`'s quads for it, over
capitals, a precomposed accent and the same accent as a glyph of its own, a
ligature glyph, a capital I with a dot and a capital sigma, whose one
difference it pins. `search.rs`'s unit tests hold a pattern of literals to its
needle over the generated pages the linear matcher is held to, every option
set to the bit, a class folded as its text is, and whole word as boundaries
around the pattern; `determinism.rs`'s `regex_search_is_stable_across_targets`
pins the hits of a pattern of each construct family under every option set.

Unit tests live beside the code: `crates/tinker-pdf-content/src/tokenizer.rs`
(every escape form, malformed numbers, arbitrary-byte termination),
`text.rs` (artifact scopes nest, `ET` continuation versus baseline gaps,
a justified word space carrying the pen within right-to-left text and
cutting beside a left-to-right word, letter-spacing carrying it
into a right-to-left glyph and into nothing else — not a bracket, an angle
bracket or a dash after a right-to-left word, nor anything after neutrals on
a line that holds a Latin letter — and only as far as a twentieth of an em,
a word taken whole across a cut, a cut at a word space's stretch mended and
kept, the glyphs of each of those under a half and a quarter turn read into
the lines they make upright, and every threshold met exactly on an upright
line, under the identity, a shift and `scaleX(2)`, decided as the page's `x`
and `y` decide, search hit geometry,
wmode/rtl separation, non-finite glyphs dropped, a code nothing maps said
once in the order first met with the text unchanged, its sixty-four kept
apart from the unknown fonts' and not said inside a dropped artifact, and a
Type 3 glyph read where it is placed, once whether its procedure shows text of
its own or is passed over at the depth cap, adding nothing for a code that
maps nothing but its report and recorded by no drawing device),
`crates/tinker-pdf/src/text_order.rs` (ruling 14 on hand-built lines: a
visual Hebrew line, one already in reading order, a mark on either side of
its base, digits in a right-to-left line, an out-of-order left-to-right line
left alone, a word and its comma alone read as the paragraph that drew them,
a line of twenty thousand marks, a line the stream cut in three
joined, a chain whose right-to-left character is in its last piece joined
whole where the bracket tie-break turns it, group by group where it does
not, and one with none left as collected, a zero-width mark drawn apart
joined to its base's line, and lines
apart on one baseline, on two baselines, with no right-to-left character or
drawn over each other left apart), its `paragraph.rs` (the lines of a block
that lie as one paragraph found, and no others, on the page and under a half
turn; the text a line is read with; and Unicode's own cases broken in two,
each line read by itself and in its paragraph, held to the committed table),
and `crates/tinker-pdf/tests/text_logical_order.rs` (the same on built pages:
both producer habits, the opt-out, search's box, the three structured
formats and the line's words, the comma tie-break — `חו,` and `حوت,` alone on
lines of a left-to-right page, `שלום.` still right to left, a line holding a
Latin letter out of its reach, a mark and a number opening a right-to-left
line read as typed, and so an opening bracket or quotation mark, and its
limit, a leading dash read last — the bracket tie-break, a right-to-left
line opening with a bracketed Latin run drawn as three pieces, a list marker
and a wrapped parenthesis in left-to-right text read as typed, and
every committed `testdata` document and EPUB book unchanged against the
opt-out), `crates/tinker-pdf/tests/text_defaults.rs` (today's default
extraction of every committed PDF, book and XPS document that opens without a
key — each page's blocks, lines and characters, text, quad, origin, font and
size, its warnings and `plain_text()`, written as a record of named fields and
digested — held to `text_defaults.tsv` per build, a moved or unrecorded
digest failing with its document and page; the table is written only by the
command in its header, and a digest that moves is decided by ruling 24, the
table written again only when the change that moved it is correct,
[design](../design/extraction-options.md)), `determinism.rs`'s
`extraction_options_are_stable_across_targets` (a page read with every option
on, written as JSON in logical and in content order, to one hash on every
target, each option held to be at work in it),
`words.rs` (the table compiled from the file, segments of contractions,
decimals and abbreviations, combining marks, flag pairs, word boxes from a
real content stream, a raised character widening its word's box, a turned
line's turned box, a ligature inside its word, a 200 000-indicator line in
linear time), `search.rs` (the default equal to `search` quad for quad over
repeats, a two-character lower case, ligatures and lone marks; each option
alone and composed; whole word at UAX #29 boundaries without hiding an
overlapping candidate; precomposed and combining accents folded alike; harakat
and niqqud folded and a Devanagari vowel sign kept), `plain.rs` (hyphen
rejoining: a soft hyphen at a line end and inside one, a
hard hyphen before lower case, upper case, a digit and an uncased letter,
the dashes and U+2011 left alone, joins chaining, the default unchanged),
`interpret.rs` (group offer/decline, state save discipline), `record.rs` (a
small stream's whole event list asserted in order including the nesting; two
paints with different states asserted separately, which is what catches a
recorder that shares one handle and reports every event with the last state;
`q`/`Q` one for one; a declined form has no end; a glyph-only capture keeps
glyphs and copies no state; the per-event size pinned), `cull.rs` (content
holding every class — a Type 3 glyph among ordinary ones, a text clip, an
inline image, an image mask, `sh`, a shading-pattern fill, a form, a group
and a soft mask — recorded through the filter is the unfiltered recording
less the culled class's events, for each class and both presets, with the
counts written out by hand; forced black rewrites the colour of its class's
calls and nothing else; the questions stay the inner device's,
`answers_alike` among them, and a form's kept drawing replays through the
filter, filtered as the form's interpretation is; neither a text object a
form or a glyph procedure leaves open nor a `Q` after the `ET` of a text
object its `q` was inside makes anything after it text) and
`state.rs` (matrix convention, render-mode predicates).

Every test in `interpret.rs` drives `RecordingDevice`; the hidden-image test
asserts that the interpreter hands a hidden image to the device inside a
hidden scope. The kept form recordings' are
`a_kept_form_recording_replays_as_the_form_interprets` — a form under three
transforms, under inherited colours and line widths, nested in another, a
transparency group under a state's alpha and blend mode, a form whose content
sets a soft mask and text in an inherited font and text matrix, each page
interpreted twice over a source that keeps drawings and held call for call and
state for state to an interpretation over one that keeps none, with groups and
masks declined and accepted — and `a_kept_form_is_interpreted_once_per_key`,
which counts recordings and replays and the tokens a replay does not read;
beside them a nested form kept inside its outer one and for itself, the text
matrix and the current point counting only where a drawing reads them, a
cycle, a recording past its bound, a cancelled drawing and a form with no key
never kept, a device that would answer otherwise handed an interpretation, and
the group and nested-content budgets a replay must fit.

`crates/tinker-pdf/tests/layout_text.rs` builds Courier pages at known places
— two columns of prose and a table, a word drawn over the end of another,
lines drawn from the bottom of the page up, a line turned a half turn, a word
a million points along its row and a line a million points down — and runs in
a synthesised face for a Hebrew line beside a Latin one, a Hebrew line with a
number and a Hebrew word inside a Latin line, ideographs an em apart beside
Courier, and a combining acute drawn over its letter. It holds
`Page::layout_text` to the text the design's expected-text function computes
from each character's origin, its baseline, the pitch and the leading — at the
computed pitch and leading and at fixed ones, the right-to-left segments in the
order `Page::text` reads them and the picture in content order, the half-turned
line along its own baseline, wide characters two columns and the mark none, a
box option moving no column — and the raw mode to the stream's order and the
caps to one space and one blank line with their warning, in both build
configurations. `diagonal_text_is_dropped_when_asked` holds a page of body
text, a 45-degree watermark, a line turned a quarter turn and one turned by
half the tolerance, each drawn under a text matrix of its own, to the grid
computed from each matrix with the watermark laid along its row and, with
`drop_diagonal`, left out of the grid and of the raw mode, the grid then
starting at the body; and `a_region_crop_lays_out_only_the_region` a
two-column page cropped to its right column, and to a rectangle through two
rows and their words, to the grid of the characters whose centres the
rectangle holds. `line_endings_and_page_breaks_frame_the_pages` holds
`Document::layout_text` over a built three-page document, one page of it with
no text, in each line-ending style and with each page break — and over ranges
cut, empty and past the end, and in the raw mode — to the bytes the test
assembles from each page's own rows. `tools/tpdf/src/main.rs`'s
`text_layout_prints_the_facades_bytes` holds `tpdf text --layout`, with each of
its flags and over every page, a `--pages` list and a `--page`, to
`Document::layout_text`'s bytes, and
`text_layout_takes_its_flags_and_refuses_the_other_texts` to its option
parsing, `--encoding` reaching the facade's label lookup and `--region`
refusing what is not four finite numbers.
`the_layout_text_is_written_in_each_encoding` holds a page whose row holds an
accented letter, the euro sign, a check mark, a Cyrillic letter and a
character past U+FFFF to the bytes the test builds in UTF-8 and in both UTF-16
forms, the byte-order mark first and once a document, a single-byte encoding
to each character's byte and a counted `?` or its counted transliteration,
each of the seven multi-byte ones to the same row in its code chart's bytes,
and the labels to the standard's.
`characters_an_encoding_lacks_are_transliterated_by_the_table` writes a row of
accented letters, ligatures, compatibility characters, letters and
punctuation `Latin-ASCII` replaces and characters neither table replaces in
each of the twenty-eight single-byte encodings and the seven multi-byte ones
and holds every character to
the design's transliteration computed in the test from the vendored files —
`UnicodeData.txt`, `Latin-ASCII.xml` and the encoding's index, each read
there — with both counts, and to `?` for each character an encoding lacks
where the tables are not asked; windows-1252's row is also held to bytes
written out. `crates/tinker-pdf-content/src/transliterate.rs`'s unit tests
hold the compiled tables to their files and the reading a character at a
time.
`crates/tinker-pdf-xml/tests/encode_indexes.rs`'s
`every_single_byte_index_encodes_as_published` reads each vendored
`index-*.txt` itself and holds every single-byte encoding to it: each code
point the index maps encodes to its first pointer plus 0x80, ASCII to itself,
and every other code point is unencodable; its
`every_multi_byte_index_encodes_as_published` reads the multi-byte indexes the
same way and holds every code point of the two planes they map, in each of the
seven encodings, to the bytes the standard's arithmetic makes of the pointer
its encoder takes, or to being unencodable. `encoding.rs`'s unit tests hold a
word in each to its code chart's bytes and ISO-2022-JP's shifts to the
standard's encoder's. `crates/tinker-pdf-content/src/layout_text.rs`'s unit tests
hold the width tables to their files, the axes, the pitch, the leading, the
segments, the caps, a diagonal line left out and the order a segment is
written in on hand-built pages,
and a `cfg(test)` count holds the grid to one placement a character however a
row collides. `determinism.rs`'s `layout_text_is_stable_across_targets` pins a
document's layout text, as two grids and in the stream's order, in every
encoding it is written in ([determinism](determinism.md)).

`crates/tinker-pdf-content/tests/uax29_conformance.rs` runs every case of
`WordBreakTest.txt` against the segmenter `words()` calls and every case of
`SentenceBreakTest.txt` against `sentence_boundaries`; each case count is
pinned, so a truncated file fails. `words.rs`'s unit tests hold the annex's
own examples of full stops that end a sentence and full stops that do not,
and a full stop followed by a hundred thousand closing brackets and as many
spaces read in linear time.

`serialize.rs`'s unit tests hold each format's escaping to exact strings over
one hostile string — every C0 control, DEL, NEL, U+2028/U+2029, markup
characters, both noncharacters U+FFFE/U+FFFF, U+FDD0, and a character outside
the BMP — and check that a whole document in each format, over a page whose
text and font name are hostile, keeps them inside their quotes; spans split
at a font or size change and nowhere else. `numbers_write_what_format_and_trim_wrote`
holds every number to the `format!` and trim it replaced, over every
thousandth to 5 and the midpoints between, the ties at the fourth decimal,
every power of two, the edge of the integer path, the largest finite value and
seeded values, each with its neighbours and both signs; and
`crates/tinker-pdf/tests/text_allocations.rs` counts a page's allocations in
each format at 1 000 and 4 000 characters, a character costing none
(`a_character_writes_its_numbers_without_allocating`).

`word_boxes.rs`'s unit tests hold the word rule — punctuation joins the word
it touches, marks alone between spaces are a word, ideographs stay a word
each — the whole-pixel box's clipping and outward rounding, the unrounded
box's, the clamping of a confidence, `textangle` in hundredths at every
quarter, at thirty degrees and either side of horizontal, and an image name
as a delimited string. `crates/tinker-pdf/tests/word_boxes.rs` reads the TSV of a
left-to-right page with a turned line, a right-to-left page drawn in visual
order and a page under `/Rotate 90` and a crop box back by the published
definition — the twelve-name header, twelve fields a record, the levels'
nesting and numbering, `-1` and no text on every row but a word's — at 72 and
144 dpi, and holds every record to the one computed in the test from
`Page::text`'s characters, carried by the page's own crop box and `/Rotate`;
a model filled with no page writes an exact TSV (two paragraphs in a block, a
turned word, a clipped word, clamped and absent confidences, an empty page);
and a word holding a tab or any line break stays one field of one record.
It reads bbox HTML and hOCR of the same pages and of that model back with
`tinker_pdf_xml::html::parse`, and through the XML reader, and holds them to
the design's transcriptions: every element, attribute, class, `id` and
property, each title by hOCR's properties grammar, every box the one derived
from the model's quad, hOCR's word boxes and numbering the TSV's, the
fixture's turned lines' angles, and the words the page's; and a word holding
markup, references, quotation marks, control characters and noncharacters,
with a hostile image name, stays inside its markup in both. Both build
configurations run it. It reads ALTO and PAGE XML of the same pages and of that model back
through the XML reader into a tree and holds them to the design's mappings:
every element, attribute and id, each word's ALTO box the TSV's and its PAGE
XML polygon the text model's quad carried into the frame in the test, the
turned lines' polygons, the right-to-left line's direction, confidences over
100, and a line of no words left out of ALTO alone, in both builds
(`alto_and_page_xml_carry_every_word_s_box`). The content crate's own tests
hold both writers to their output byte for byte over a model, the two dates
standing for each other, XML Schema's `dateTime` and the polygon's rounding.

The XML word-box formats are held to their published schemas by a validator
this repository owns (ruling 13): `crates/tinker-pdf/tests/word_box_support/xsd.rs`
implements the XML Schema constructs ALTO 4.4's schema, the XLink schema it
imports and PAGE XML 2019-07-15's schema use, over documents read with
`tinker-pdf-xml`, and refuses every other construct by name when a schema
loads. `crates/tinker-pdf/tests/word_box_schemas.rs` holds each construct by a
hand-written schema with documents it accepts and documents it rejects for
the construct's own reason, and each construct outside the list by a schema
that fails to load naming it; and reads the published schemas, which are
fetched rather than committed (`crates/tinker-pdf/tests/word-box-schemas/`,
`THIRDPARTY.md`), holds each to its SHA-256, and validates a document of
each format and rejects its defects, printing `word-box-schemas: RAN` when it
read them and `SKIPPED` when it could not. `alto_output_validates_against_its_published_schema`
and `page_xml_output_validates_against_its_published_schema` validate what the
writers write — for born-digital pages, a left-to-right page with a turned
line, a right-to-left page and a page under `/Rotate 90` and a crop box at 72
and 144 dpi, and for a model filled with no page that reaches every shape the
mappings write — against the published schemas, with the same banners.
`determinism.rs`'s `word_box_formats_are_stable_across_targets` pins the five
formats' bytes for built pages and a model ([determinism](determinism.md)).

Facade integration tests: `crates/tinker-pdf/tests/text_options.rs` (the
text options through `Page::text()` on a written document, every type named
from the facade), `text_serialize.rs` (`testdata/simple-text.pdf` written as
JSON and read back by a strict hand-written RFC 8259 parser in the test, with
Helvetica at 18 points and the boxes asserted on the parsed structure; the
same font and size in the XML and HTML; hostile text and a hostile font name
round-tripping through JSON exactly; a page and a form that both name their
font `/F0` reporting two different fonts; a page's image, drawn twice,
written as two image blocks in each format where the writer keeps them and
as nothing otherwise), `inline_images.rs` (a
predictor-filtered inline image matches the identical XObject pixel for
pixel; compact `/F/Fl` dictionaries; `/EarlyChange` LZW; progressive inline
JPEG; `/Decode` inversion; a zlib bomb stops at the shared ceiling),
`stroke_parameters.rs`, `text_render_modes.rs`, `type3_fonts.rs`,
`vertical_metrics.rs`, `form_xobjects.rs`, `transparency_groups.rs`, and
`optional_content.rs` — which pins the asymmetry both ways: hidden text is
still extracted and still not drawn, and a hidden form's text still
extracts. `tinker_parity.rs` ports Tinker's own `text_and_search.rs`
assertions verbatim (ruling 12). `document_search.rs` holds the document
search on built documents: a phrase across a page break found forwards and
backwards with each page's quad the page search's own, backwards the forward
hits in reverse under every option over overlapping chains across a line and
a page break, each keep- option against its default, the hits of
`keep_lines` with `keep_hyphens` equal to `search_with`'s page by page, a
right-to-left line continued across a page break found as read, a soft hyphen
ending a page, the page search's options across a break, seeking and
alternating as a list iterator, empty needles and pages, white space set
aside at a join, an encrypted document named in `unsearched`, each source
found once where it is and not when it is left out (a built annotation's
`/Contents`, a value set through `set_field_value`, `outline-3level.pdf`'s
`Chapter 1` on none of its pages, an attachment's name and description), an
annotation's rich text, subject and author with its pop-up passed over, the
sources read in order and backwards in reverse, a hit inside an attached PDF
and inside a PDF attached to that one named with its path, PDFs nested five
deep with the fifth named `TooDeep`, an attachment a byte past the size cap
and one past the count cap named, and the committed AES-256 fixture attached
and named `PasswordRequired` beside one the empty password opens; the
module's own tests count the pages a forward search extracts.
`bounds_ledger.rs` holds the three caps to their rows.

`crates/tinker-pdf/tests/text_index.rs` holds the text index on built
documents: every word `TextLine::words` and the hyphen joins give — a word
mended across a line and one across a page break among them — at its
position in its document, with its page, its run, its stated text and the
quads `TextLine::span_quad` gives its glyphs, and posted under its folded term
at exactly the positions that term has, the dictionary every term sorted
(`every_word_is_posted_at_its_position`); a page of words differing in case
and accent indexed in each of the four folds, its terms exactly its words so
folded (`folding_follows_the_options_the_index_was_built_with`); the work of
indexing four times as many one-page documents, each bringing words of its
own, within A2's bound of the work of indexing the first set, one addition's
own counts `W`, `W` and `C` (`building_the_index_is_counted_linear`, in MS-01's
guard roster); and an encrypted document and one a word past the cap refused
by name with the index equal to what it was. The queries are held to a
brute-force scan written in the test over the same extracted words, each
operator by its definition and sharing no code with the index's merges:
every term, `And`, `Or` and `Not`, nested and in two folds, over three
documents of several pages (`boolean_queries_are_the_set_algebra_of_their_terms`);
phrases across a page break, found, and across a block, found by default and
not with `keep_paragraphs` (`a_phrase_needs_consecutive_positions`); `Near` at
every distance to 8 and at the cap, its operands either way round, with and
without `keep_paragraphs` (`proximity_counts_words_in_either_order`); each
hit word's page, text and quads, exactly `TextLine::words`' box on a line no
join touches (`a_hit_s_boxes_are_its_words_boxes`); every error-tolerant term of a list
at every distance to the cap, in two folds, finding exactly the dictionary
terms a dynamic-programming edit distance written in the test puts within it
(`a_fuzzy_term_finds_exactly_the_terms_within_its_distance`), and composed with
every operator on either side (`fuzzy_terms_compose_with_the_boolean_operators`);
the counted guard, in MS-01's roster, that the walk enters no more prefixes
than a brute force finds within the distance of a prefix of the term
(`the_fuzzy_walk_enters_only_prefixes_it_can_accept`); and a `Near` or a
`Fuzzy` term past its cap, a string of two words or none and an empty operator
refused by name (`a_query_past_a_cap_is_refused`). The module's own tests
hold the trie's order and its postings' and a word table's places, the
queries' distance, merge and one-word fold, and a row of the automaton.
`bounds_ledger.rs` holds `MAX_DOCUMENT_WORDS`, `MAX_PROXIMITY` and
`MAX_EDIT_DISTANCE` to their rows.
`the_committed_fixtures_answer_the_query_table` indexes every committed
fixture — the PDFs in `testdata/`, the encrypted ones opened with the
passwords `testdata/README.md` gives, and the nine committed books, opened
through the EPUB path — and holds the index's answer to each row of a
committed query table, terms, phrases, one across a page break, each boolean
operator, proximity and error-tolerant terms, alone and composed, to the
brute force's over the same extracted words, hit for hit, in the default and
`bundled-fonts` builds; each row is held to an answer where the table says
the fixtures have one and to none where they have none, so an index of
nothing fails. `determinism.rs`'s
`text_index_answers_are_stable_across_targets` holds the dictionary and the
answers of an index of the committed PDFs and a built document to one hash
on every target ([determinism](determinism.md)).

`crates/tinker-pdf/tests/markdown_export.rs` holds the export to documents whose
source says their structure: Markdown and a chapter of XHTML the engine lays
out, and tagged files written out in the test. Each exports exactly the blocks
its source states — headings, nested lists and their numbers, a table with row
and column spans, an image with its text and its placement
(`a_tagged_document_exports_the_blocks_its_source_states`) — its lines joined
(`a_block_s_lines_are_joined_into_its_text`), each block's boxes round its own
characters as `Page::text` has them and no other's
(`a_block_s_boxes_hold_its_characters_and_no_other_s`), an exponent against its
word (`a_raised_character_is_of_its_word`), a stated text on the glyphs it
replaces, a heading's level from its type or its sections, a list's numbers from
its attributes or its labels, a figure's images by their sequences and by
reference, a glyph's ink and a hidden image that are none, content in a form and
in an appearance, a note after its text, a table that does not add up as it is
stated, a run of pages with what they draw, a formula with all that its element
holds (`a_formula_says_all_that_its_element_holds`) or as its characters, and
what no element claims named (`what_no_element_claims_is_named`). Pages built
with no tree, and the same documents with theirs hidden, export their body in
its inferred order, their images where they stand and their tables as the tagged
reading has them, with no running head, running foot or page number
(`an_untagged_page_exports_its_body_tables_and_images_without_its_furniture`); a
table two pages hold is one, its cells holding images and a table inside them, a
paragraph ends at a gap and at no exponent, turned line or image that stands in
it, a formula is where it is drawn, a page of vertical or turned lines has them
as they are drawn and is named, and a page the tree says nothing of is read
beside the others of its kind
(`a_page_the_tree_says_nothing_of_is_read_as_one_with_no_tree`). Converted
documents read with their trees hidden have the headings, at their levels, and
the lists, with their order, their starts and their nesting, that the same
documents have by their trees
(`an_untagged_document_infers_the_headings_and_lists_its_tagged_twin_states`).
Pages of typed rows hold where a paragraph starts, for rows with room at their
ends, more white over one, first rows set in, rows in parts, and a narrow cell's
(`a_paragraph_starts_where_the_document_says_one_does`), and that one goes on
beside an image and over a column's foot and a page's; lists hold their marks —
bullets, by the face that draws them too, dashes and every numbering — with what
their items hold and where they end
(`a_list_is_read_from_the_marks_it_is_drawn_with`); a year, a lone number and a
decimal opening a paragraph are none
(`a_paragraph_opening_with_a_number_is_not_a_list`); and a heading is held to
its size and its weight, with what looks like one and is not
(`a_heading_is_told_by_its_size_or_its_weight`). Runs in faces named bold,
italic and both, in ones that are flagged so, struck by a stroke and slanted by
a matrix are marked to the character on both readings, and what is beside them
is not (`emphasis_marks_exactly_the_characters_drawn_emphasised`); a tree that
marks its text is taken at its word against the faces it is drawn in
(`a_tree_that_marks_its_text_says_what_is_emphasised`). Links to a URI, a page,
a named destination in either table and another file, one over a line's end by
its `/QuadPoints` and one round a part of a word, mark exactly their characters
on both readings, with one that is round nothing and one that goes nowhere named
(`links_mark_exactly_their_characters`); what an element claims is held against
where its annotation is, and one link against another over it, a `/Rect` its
quadrilaterals leave and a picture
(`a_link_is_an_element_s_or_else_what_it_is_over`); and a page of more
quadrilaterals than are read is named
(`a_page_s_links_are_read_over_so_many_quadrilaterals`), as is one whose links go
to a place that takes too much to say for each part of a text, which have it as
often as there is room for
(`where_a_link_goes_is_said_as_often_as_there_is_room_for`).

Every one of these documents is written as Markdown too, and that is read again,
by `to_html` and `tinker_pdf_xml::html::parse`, to the blocks of its export:
each heading's level, each list's first number and items, each table's grid and
spans, and what each block says to the character, with its emphasis, links,
images and formulas; a book of all of them is held to its Markdown as written
(`the_markdown_re_reads_to_the_same_headings_lists_and_tables`). Paragraphs that
look like Markdown read back as themselves, with a backslash only where one is
needed (`text_that_looks_like_markdown_stays_text`), and so does every character
and every run of them that opens anything in CommonMark, in each place a text
has: a paragraph's, a heading's, an item's and a cell's start, end and middle,
in and beside each kind of emphasis, in a link and in an image's words
(`what_opens_markdown_is_text_wherever_it_stands`). Exports built at random, of
nested lists, tables, marks and links, read back as what they say
(`any_export_reads_back_as_what_it_says`).

Chunks are held, for budgets from none to all there is, to the sentences that
`sentence_boundaries` finds in the text under each heading: they say it one
after another to the character, each cut between two of them, read back from
their Markdown (`no_chunk_boundary_splits_a_sentence`); each has as many as
there is room for, and only one alone has more and says so
(`every_chunk_is_within_the_budget_but_a_lone_long_sentence`); a table is cut
between rows, with its head (`a_table_is_cut_between_rows_that_no_cell_spans`);
a link goes on after a cut where there is room to say where it goes, and not in
a budget of one less
(`a_link_goes_on_after_a_cut_where_there_is_room_to_say_it`); the characters of
the document's pages whose middle is in a chunk's boxes are its text, on its
pages, where another's are on the same line
(`provenance_boxes_cover_exactly_the_chunk_s_characters`); a reader of JSON
written in the test has every key and value of them back
(`the_chunks_are_well_formed_json`); exports built at random are cut so for each
of several budgets (`any_export_is_cut_between_its_sentences`); and what is
written stays a few times what is cut, for a long head over many rows and a long
URI under many sentences too
(`chunks_have_no_more_than_the_export_a_few_times_over`). `hostile_input.rs`
holds the first page of each damaged document to both, its Markdown read back
and its chunks whole, by its structure tree and without it. So is every document
committed under `testdata/` and every book of `tests/epub/`, all of it, and none
that says anything is exported as nothing
(`every_committed_fixture_and_book_round_trips`); and a built book's Markdown
and chunks are the same bytes on every target ([determinism](determinism.md),
`markdown_export_is_stable_across_targets`).

Beside the code, `export/marks.rs` holds the nesting of marks and the angle at
which a box leans, `export/classify.rs` and the modules under it hold the marks
and the numbers of lists, the sizes of headings, the measure of a document's
rows and the nesting of items, `export/text.rs` the cutting of a text wherever a
sentence may end and the order of its boxes, and `math.rs`'s
`a_page_is_read_again_where_a_formula_may_start` the formulas an export reads to
`Page::math`'s.

The `text` and `optional` determinism render fingerprints in
`crates/tinker-pdf/tests/determinism.rs` exercise this path directly. The
`content_tokenizer`, `content_objects` and `render_page` fuzz targets have
committed seed corpora, the second's replayed on stable by
`crates/tinker-pdf-content/tests/fuzz_seeds.rs`; `hostile_input.rs` sweeps the same shapes on stable. The `regex`
fuzz target carves a knob byte, a search pattern and a text from its input,
parses, compiles and matches — the matcher over the text and the page search
over a page holding it, in the fold the knobs name — and asserts that every
refusal is a `PatternError` naming a byte of the pattern and that the states
entered stay within `states()` times one more than the length of what is read;
`regex_seeds.rs`'s `every_seed_reaches_the_matcher` replays every committed
seed through the same carving and assertions on stable. Nothing compares this
extractor against another one (ruling 13).
