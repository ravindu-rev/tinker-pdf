# Page objects

`DocumentEditor` appends operators to a page, stamps a form over it and,
through redaction, cuts its text. This design is the model that changes what a
page already draws, so that a caller moves an image, recolours a path or replaces
a word (ROADMAP row ED-01): a page is read into the **objects** its content
draws, each with the operators that draw it and the state it is drawn with, and
an edit to one is written back by replacing those operators and copying every
other byte of the stream as it stands.

The operators and the state come from the interpreter's own walk, reported
through the `Device` seam, so ruling 7 holds: the model parses no content stream
a second time. The rows that wait on this one — text editing (ED-02), cleaning
(ED-04) and the redaction modes (ED-35, ED-36a, ED-36b) — are built on five seams
it settles: the operation report, the state in force at each object, the token
writer, the splice, and the filter made of those, which rewrites a stream operator
by operator.

## Scope

- **Operation reports** (ED-01.4): each operator the interpreter runs, with the
  bytes it was written in, its operands, its stream and the state before it.
- **The token writer** (ED-01.2) and the **splice** (ED-01.6): operators
  written so that they read back as the tokens given, and a stream rebuilt with
  some of its spans replaced and every other byte copied.
- **The filter**: what says of each operator of a stream what stands in its
  place, which redaction and every rewriting of content run on.
- **Objects** (ED-01.5, ED-01.8): paths, text runs, images, inline images,
  shadings and forms with their children, in drawing order, with their state.
- **Edits** (ED-01.9 to ED-01.15): remove; matrix, colour, blend and dash; text
  and font; insert and reorder; and all of them inside a form.
- **Text found on a line** (ED-03): a text the page shows, across the runs that
  show it, and another shown in its place, held to an edge of that or to the middle
  of it, in another face where the run's font lacks a character of it.
- The caps, the counted work, the fingerprint, the fuzz targets and the speed
  row.

## Non-goals

- **Reflow, and shaping with the page's own fonts.** A run given new text keeps its
  place and its font's codes, a character the font cannot draw is refused, and a value
  shown in the place of a text has one line. [ROADMAP](../ROADMAP.md) ED-02, whose
  [design](text-editing.md) builds on this document, and whose means of showing in a
  font what it has no code for a value is given as well.
- **Cleaning** a stream: ED-04, a filter as the design below has them.
- **Another document's objects.** An object is copied between pages of one
  document; one from another needs its resources grafted, through a
  `GraftMap` ([editing](../features/editing.md)).
- **The bindings.** The facade's shape is one that crosses, and the generator of
  the projections writes it for each ([bindings-write](bindings-write.md)).
- **Annotations' appearances, tiling cells, soft masks' groups and Type 3
  procedures as objects.** Each is a stream the page's content does not hold;
  an operation report names the stream it comes from, so ED-04 and ED-35 reach
  them through the same seams.

## Design

### The operation report

`Device::operation(&Operation, &GraphicsState)` is called once for each
operator, before it runs, and does nothing by default. A device that wants it
answers `Device::reads_operations`, asked once as an interpretation starts, as
`composites_colorants` and `glyph_queries` are, so every other device pays
nothing.

| `Operation` | Is |
| --- | --- |
| `span`, `written` | where in its stream it was written, and those bytes: from the end of the operation before it — white space, comments and stray delimiters included — to the end of its operator, or of `EI` for an inline image |
| `operator`, `operands` | the operator's bytes, and the tokens of its span the interpreter reads |
| `complete` | whether it is read as it was written, whole: false for an operator with more operands than are kept (`MAX_OPERANDS`), whose earliest the interpreter lets go, so that another reader may read the operator otherwise, and for an inline image the stream ends inside |
| `stream`, `depth` | which stream it was written in — 0 for the page, and a form's, a mask group's or a glyph procedure's packed reference — and how many streams are running around it |
| `text_matrix`, `line_matrix` | 9.4.2's two matrices before it |

The spans of one stream **partition** it. What follows the last operator is
reported too, as an operation with an empty `operator`: it closes the partition
and says the stream has ended, which is how a device tells a Type 3 procedure's
operators, which no other call brackets, from the text that shows them. A
cancelled interpretation reports no end. The state handed over is the one in
force **before** the operator; the one after it is the next report's at the same
depth. Everything a device hears between two reports of one depth is what the
first operator did, a form's whole content included. `Device::place_glyph` comes
before each glyph it shows, with the matrix from the glyph's space to the stream's own
(9.4.4), which `Glyph::transform` has the transformation matrix in.

The report is not taped: a recording of a form's drawing keeps none of it, and
the interpreter replays no recording to a device that reads operations, as it
replays none to one that asks something of a glyph.

### The token writer

`emit.rs` writes tokens the tokenizer reads back as the tokens given. Names and
strings go through `tinker-pdf-cos`'s `write_name` and `write_string`, made
public for it. A number is the shortest plain decimal that parses back to the
same `f64`, never an exponent (7.3.3); a whole number past 32 bits keeps its
point, since digits alone are an integer and a reader may hold one in 32 bits
(Annex C); a value that is not finite has no spelling and is written `0`, as
the tokenizer reads one. The COS writer's six decimals would not do: a text
matrix put back through them would move every glyph after it. An operation is
its operands, a space between each, its operator and a line feed.

### Objects

A device over the reports and the drawing calls groups each stream's operators:

| Object | Its operators |
| --- | --- |
| Path | the construction operators since the last path ended, `W` or `W*` where it also clips, and the operator that paints it |
| Text run | one `Tj`, `TJ`, `'` or `"` that shows a string, with the `BT` … `ET` it stands in |
| Image | a `Do` that reaches an image, or names nothing the resources hold |
| Inline image | `BI` through `EI` |
| Shading | `sh` |
| Form | a `Do` that reaches a form; what the form draws is its **children**, in its own stream and frame |

- **What is no object.** A path ended by `n` paints nothing: with `W` it is a
  clip, kept with the clips below, and without it nothing at all. So is a
  painting operator over no path, and a showing operator with no string or an
  empty one, which only moves the pen.
- **Operators written inside a path.** 8.2 admits none, and producers write
  `re 1 0 0 rg f`. The object's spans are its own operators', and the others
  stay where they are.
- **A form** is one object however much it draws. Its `/OC`, its `/Matrix` and
  its box are the form's; a form passed over for depth, a cycle or a budget is
  an object with no children that says so.
- **A Type 3 glyph** is its run's: what its procedure draws, and the forms the
  procedure draws, are no objects of the page. The text of a run is what
  extraction reads of it, a procedure's own text included.

Objects stand in **drawing order**, and an object's identity is its place in
its list after the place of each form it is drawn inside: `[3]`, or `[4, 0]`
for the first thing the page's fifth object draws.

### The state

Each object carries the state the renderer applies: the device accepts
transparency groups, as the renderer does, so an object inside one reports its
own alphas and blend mode and the form reports the ones at its `Do` (11.6.6);
and it declines soft masks, whose groups draw no part of the page, so that one
is in force is a flag.

- **The matrix** is the CTM from the frame of the stream the object is written
  in — the page's default user space, or the form's — kept exactly, by
  composing each `cm` as the interpreter composes it. What a form draws carries
  the transform from its own frame to the page's space beside it.
- **A run's text matrix** is the one its first glyph is placed by: after the
  line feed of a `'` or a `"`.
- **A colour** is reported resolved — its light at 8 and 16 bits, its ink, its
  family — and **as written**: its space, its components and its pattern.
- **The clips** are a list, outermost first, each with its path, its rule and
  its operators.
- **The marked-content scopes** are a list, outermost first, each with its tag,
  its property list, its visibility and its layer.

**What set the state.** Beside the state's values each object knows the
operators that made them: for each parameter — the two colours, each line
parameter, each of the text state's, the intent — the last operator in force to
set it, and every `gs` in force, each linked to the one before it with the CTM
it ran under, which a soft mask and a halftone's origin are placed by. A `q`
keeps the list and its `Q` puts it back. What set a parameter is read off the
state rather than off the operator: one the interpreter skipped, for want of an
operand or with one it cannot use, set nothing. This is what lets an edit put a
colour back as it was written, which for a `/Separation` or an ICC space the
resolved colour cannot, and lets an object be drawn elsewhere by the operators
that set it up rather than by numbers read out of the state.

**The gaps.** Between two objects, before the first and after the last, the
stream has a place where a new one can be drawn. The gap kept is the boundary
between operations that is least enclosed — outside a text object, a path and a
marked-content scope before inside one, then at the least `q` depth, then the
first — with the state and what set it, the clips and the scopes there.

### Reading a page, and the one view

`PageResources` resolves names over a document, and an editor's own objects
resolve only in its `view()`, whose cost is every change made so far. A view a
page would make editing every page of a document quadratic. So reading is a
value of its own:

```rust
pub struct Reader { .. }                       // one view of an editor, for any number of pages
impl Reader {
    pub fn new(editor: &DocumentEditor) -> Result<Reader, ReadError>;
    pub fn page(&self, index: u32) -> Result<PageObjects, ReadError>;
}
pub fn read(editor: &DocumentEditor, index: u32) -> Result<PageObjects, ReadError>;  // one page's
pub fn apply(editor: &mut DocumentEditor, page: &PageObjects, edits: &[Edit])
    -> Result<Applied, EditError>;
```

The view is taken once, whatever the pages read, and of an untouched editor it
is the document itself. **An edit takes no view**: `apply` works from the
`PageObjects` it is handed, which holds the bytes it was read from, and refuses
as `Stale` a page whose streams the editor has since changed. So one `Reader`
serves a whole document edited page by page, and what the edits cost is
proportional to the pages. Two facts are the document's rather than a page's —
which content streams and which forms something else draws — and the reader
works out each once, the first time an edit needs it.

Everything is a value: no closure, no borrow of the editor and no open state,
so the shape crosses to the bindings as it is (ruling 11). An `Edit` is an enum,
a list of them applies whole or not at all, and a caller that wants several
pages to stand or fall together has `checkpoint` and `restore`.

### An edit list

Each edit names objects as the page was read, whatever comes before it in the
list. Of two edits that set one thing of one object the later wins; an edit to
an object the list has removed is refused; and an edit that restates what is
already in force is no edit. The list is planned whole before anything is
written, so a refusal leaves the editor as it was.

**Remove.**

| Object | Is replaced by |
| --- | --- |
| Path | nothing; or, where it also clips, its construction and `W` with `n` for its paint |
| Image, inline image, shading, form | nothing |
| Text run | the displacement of its advance, `[n] TJ`, where a later run of its text object reads the pen; after the `T*` of a `'`, and the `Tw`, `Tc` and `T*` of a `"` |

Marked-content brackets are no object's, so a sequence whose content has gone
still exists for the structure tree to name (14.7.4.2). A path is removed as
`n`, too, where a later path reads the current point it leaves, which only a
malformed stream does.

**Matrix, colour, blend and dash**, for everything but text: the object's
operators inside `q` … `Q`, behind the operators that set what changed. The
matrix asked for is the CTM the object is to be drawn under, so the `cm` is it
times the inverse of the one in force, its six numbers searched to the last
place for the ones the interpreter composes back to exactly the matrix asked
for. The clip and the soft mask in force stay where they are. A colour is
operators of Table 74; a blend mode is a `gs` naming an `/ExtGState` that sets
`/BM` alone, registered by `add_resource`, or one the page already has. A path
that also clips is painted inside the `q` without its `W`, and clips after the
`Q` by its own construction and `n`, since 8.5.4 has a clip take effect after
the paint. State operators written inside a path move to just before it; one
with a `cm` or anything else that is no state operator among them is refused.

**Layer.** `/OC /MC0 BDC` before what draws the object and `EMC` after it, inside every
other sequence it stands in (8.11.3.2 advises that), `/MC0` a name for the layer in the
`/Properties` of its stream. All that is asked of the object besides stands in the layer
with it but for the clip of a path, which is made after the `EMC`; that is for the reader of
the content, since a hidden layer sets the clip, the pen and the rest as a shown one does. A
run is put in one inside its text object, which 14.6.1 has the sequence end in; or, where it
is set apart, round the text object of its own. An operator is taken whole, so a path among
whose operators something else draws is refused.

**The same for a text run.** 8.2 admits no `q` inside `BT`, so the new state is
set before the run and the old put back after it: a colour by the operators that
set it, in this stream or in what draws the form it is, a dash and a blend mode
by their values. Where no operator here puts the old colour back — it is the
initial one and the scope remaps DeviceGray, or the list changes what the form
takes it from — and for a **matrix**, the run is **set apart**: the text object
ends before it, the run stands in one of its own inside `q` … `Q`, and another
opens after it.

A text object that opens must stand where the one that ended stood, and 9.4.2
has two matrices to put back. `Tm` sets both, so the text matrix is put back
where the next operator shows, and the line matrix just before the first
operator that reads it — `Td`, `TD`, `T*`, `'` or `"` — each by a `Tm` whose six
numbers read back bit for bit. Nothing is put back that nothing reads. The
interpreter keeps the matrices until the next `BT`, so text a stream shows
outside any text object, or a form it draws does, counts among what reads them;
where one operator reads both and they stand apart, the edit is refused.

A run in marked content opened inside its text object cannot be set apart, since
14.6.1 has the sequence end first, nor one in a text object that clips, whose
outlines join the clip together at `ET` (9.3.6). Such a run given a matrix is
placed by its text matrix instead, `Tm` before it and what reads the matrices
next put right after it. That carries its glyphs as the CTM would and leaves the
width and the dash of a stroke alone, so a stroked run is moved so and never
scaled: `SplitsSequence` and `ClippingText` refuse the rest.

**Text and font.** Each character of the new text is written as the code the
font's own mapping gives it: read backwards from `/ToUnicode` or the encoding,
checked forwards — the code decodes to that character — and its glyph looked up
in the embedded program. A font may have several codes for one character, so the
run's own come first, which say which form of it the run is set in, and then the
lowest; a character with no code alone takes that of a ligature it is in. One
that fails either is refused by name.

The first glyph stands where the old one stood: the numbers a `TJ` begins with
are kept, at the size they were written for. After the new codes a displacement
takes up the change of advance, so the pen ends where it ended. The advance is
not computed beside the interpreter: the new operator is run from the run's own
state, and the number is the one that leaves the interpreter's pen, bit for bit,
where the old operator left it. Another font is a `Tf` before the run and the old
one after it. The adjustments inside an old `TJ` go with the text they spaced.

**Insert.** An object read from any page of the document, or operators the
caller writes, is drawn in a gap as one unit: `q`, the operators that take the
state in the gap to the object's, its own operators, `Q`, a run in a text object
of its own. Where the gap is inside a text object, that one ends before the unit
and another opens after it, its matrices put back as for a run set apart.

The state is rebuilt parameter by parameter, each the gap has otherwise than the
object and the object is drawn by:

| Parameter | Is made again by |
| --- | --- |
| A colour | the operators that set it, the one that chose its space first, their names the ones the place has for the same things |
| A clip | the construction operators of its path, `W` or `W*` and `n`, or a form's box; for one of text, its runs once more in a mode that only clips (9.3.6); each under the matrix it ran under, outermost first |
| A soft mask | its `gs`, under the matrix it ran under and in the state its group is drawn by, among the clips in the order they were made |
| What only a graphics state sets | the `gs` that set it, where one set all that is wanted and nothing the object is drawn by otherwise, or an `/ExtGState` of the entries that did |
| The line, the text state, the font, the intent, the flatness | their values, each of which its operator writes exactly |

**What the object is drawn by** is asked of the interpreter, not worked out
beside it: its operators are run once more from a state whose every value is one
no content writes, over the names of its own scope and into every form, mask and
glyph procedure they reach, and a parameter something is painted by while it
still has that value is one nothing in them set. A value set by chance to the
very one it was begun with is counted too, which costs an operator and is never
wrong. An object that sets its own colour is so never refused for one it takes
nothing from.

A resource keeps its name where the page binds it to the same object or to
nothing, and is registered under another otherwise, the operand written following
it. A form, a Type 3 font or a mask's group with no `/Resources` takes the names
of whatever draws it (8.10.1), so what it names is bound in the page as well, and
one of those names that stands for something else there ties it to its place.

A caller's operators must read as whole objects over the page's resources: one at
least, each operator where 8.2 admits it with the operands of Annex A, with every
`q`, `BT` and marked-content scope they open closed and nothing else closed, no
path or operand left over. They are drawn as if they began the page, in its
initial state.

A copy carries the layers and the tags it was drawn in, an `/ActualText`, an
`/Alt` or an `/E` where the object is all it stands for, and no `/MCID`: 14.7.4.2
has an identifier name one sequence of a stream, and which element claims the
copy is the structure tree's to say.

**Reorder** is that insertion at the new place and the removal at the old, with
what else the list asks of the object done on the way. The object takes its
marked-content scopes with it, the ones the place is not in: one all of whose
objects on the page go together **moves whole**, brackets and all, so the
structure element that claimed it still does; one that says nothing of its own is
written again; and one that has an identifier, or says what all it holds stands
for, refuses to be parted.

**Places and objects refused**, for an insertion and a reorder alike:

| What | Why |
| --- | --- |
| A place under a clip the object is not drawn under, unless the clip is a shape of three or four straight sides holding the page or all that the object paints | no operator enlarges a clip (8.5.4), so the object would be cut |
| A place inside a hidden layer the object is not in | it would be drawn nowhere |
| A place inside a text object that clips | its outlines clip together at `ET` (9.3.6), so ending it early changes what follows |
| A place inside marked content opened in a text object | 14.6.1 has the sequence end before the text object does |
| A place inside a path under construction, before a path that is built on from the point another left, or after an inline image the stream ends inside | nothing can be written there that is read as written, or what follows would be read otherwise |
| A place in another stream than the object is drawn by, for a reorder | the two are written apart: a copy inserted there and the object removed do it |
| An object that shares a sequence of an identifier or of a text of its own with others that stay | the sequence can be neither written twice nor split without the structure tree |
| An object drawn by what no operator gives it there: a default colour space of its page (8.6.5.6), a pattern placed by the space of a form it leaves (8.7.2), a value a page begins with that nothing sets — no font, no smoothness, a black DeviceGray does not name | it would be drawn otherwise |

A place is the gap's, the least enclosed boundary between its two objects, so it
is inside a sequence exactly where both of them are, and what is drawn there is
drawn in the sequence.

### Inside a form

A form's children are read as it is drawn: in its own frame, under the scope the
interpreter gives it (8.10.1) and the state in force at its `Do`. Every edit
above opens to them. The form's stream is then what is rewritten, and one stream
draws every placement of the form, so:

- where the placements edited are the only ones — on this page, by the page's own
  read less what the list removes, and in the document, by the scan redaction
  makes of what draws a form elsewhere (`drawers.rs`) — the stream is rewritten
  in place;
- otherwise the form is **copied**: the copy, recorded by `record_copy`,
  registered under a new name in the scope that draws it, and each placement's
  `Do` renamed to it, which is an edit to the stream around it, handled the same
  way outwards to the page.

Placements edited alike share a copy, and the form's own object keeps the
content anything still draws; where nothing does, the first placement edited
takes it, so no stream is left holding what no page draws. What counts as drawing
the form is more than its `Do`s: the group of a soft mask, a glyph's procedure, a
tiling cell, an appearance, a page's own `/Contents`, what the same list inserts,
and anything the page draws that was not read, which may be any form.

**The order.** What a placement comes to is not known before what is drawn in it
is: a copy inside it renames a `Do` of its stream. So a form is rewritten after
every form it draws, and the page last, each placement of one against its own
reading; two forms that draw each other, both edited, have no such order and are
refused. Nothing reaches the editor before the last of them is worked out, a
copy's object number being the next the editor has to hand out.

**A form that draws itself** is passed over inside itself by every reader
(8.10.1). A copy of it would name the form it copies, which is not itself, and
draw it: it is edited in place or refused.

### Text found on a line

A placeholder is a text as the page reads, and a page shows a text by runs cut
wherever its producer cut them. So what is looked through is not a run but a
**stretch**: the glyphs of one stream drawn one after another along one baseline,
whatever runs show them.

- A glyph is on a baseline where it runs the same way and stands no more than half
  an em off it, the bounds extraction has. `Ts` moves no baseline, so a superscript
  is on the line it is raised from.
- It takes the place in the stretch where it stands along the line, so runs drawn
  out of order read in order. It has to be drawn clear of what stands there, into
  the glyph either side by no more than half of either, as a kern or a tight spacing
  has it: a line drawn twice for its weight is two stretches.
- A mark takes no room, and goes with the letter that extraction gives it to: the one
  drawn before it or after it, whichever it stands over or nearer to.

**A stretch reads as extraction reads a line** (ruling 14): its glyphs as they stand,
each with its marks, in the order UAX #9 reads the drawn line in. Glyphs in a
sequence that states a text (14.9.4), the outermost of those one inside another, read
one by one where they show that text between them. Where they do not, the text is all of
theirs together, and they can be replaced only together. The space between two that
stand side by side is what lies between them past where the pen was left, so letters
spaced by `Tc` have none, and it is white space from the gap on that extraction puts a
space in.

**What is found is cut out of every run that shows some of it.** The glyphs a run
keeps are its own bytes, which are found by decoding its strings as the interpreter
does and moving a pen along them; a run whose pen does not end where the
interpreter's did, to the bit, is not looked through. A displacement then takes the
pen to where the next glyph kept stood, by the numbers `Edit::Remove` finds, so no
glyph that stays moves. The run that showed the first character read shows the value
there, and one left with nothing to show is taken off.

**A value is set by the codes of the run's font, as far as they show it.** Its
characters are put in the order they are drawn by the bidi algorithm, with a mirrored
one where it turns them, and each is shown by its code as `Edit::Text` does. A code
stands for a character, and not for the glyph a character has beside others, so a
letter that joins the next, a jamo of a syllable, a virama and the signs drawn before
their letter are not the font's to show where codes are all there is to go by. Where
the codes in the order drawn do not read as the value, a span says it.

**A value stands in the room of the glyphs it takes the place of**: from the near end
of the first of those that stand together with the first character read to the far end
of the last, whatever the direction they are read in. How long the value is is how far
its glyphs move the pen, as a reader moves it, without the spacing after the last. What
it leaves of the room goes after it, before it or half on each side, and is less than
nothing where the value is the longer. The number that takes the pen there is one of a
`TJ`, written to a thousandth of its unit.

**What states the text is written after it.** A sequence whose glyphs all stand in one
stretch states what that reads as with the values in it. One that holds more, of two
lines or of a form, has the placeholders found in it replaced in the text it states,
in their order. One whose text does not hold them, or that a placeholder is only
partly in, states nothing more, and nor does one inside another.

### A character the run's font lacks

A value may hold what the font of its run has no code for, or no glyph: a name in
another script than the template's, whose font is a subset of the letters the template
shows. It is shown in another face, and what became of it is told. So is a text a run is
given with faces at hand, by `apply_with_faces`; `apply`, which has none and writes no
font, refuses such a character instead.

**What is drawn as one is shown in one font.** A letter and its marks, the consonants
a virama or a joiner joins, the jamos of a syllable, an emoji and its skin tone and the
two letters of a flag are a **cluster** (`clusters.rs`): the run's font shows all of
one or another face does. The run's font may have a glyph for the character a cluster
composes to (UAX #15) and none for it as typed, and shows it by that. A cluster nothing
shows whole is taken apart, as many of its characters from the first on as anything
shows together, and then what is left of it.

**The faces are asked in this order** (`faces.rs`):

1. the run's own font, by its codes;
2. the run's own font, by the glyphs of its program, given the codes it needs for them,
   and the glyphs it lacks where the face it was cut from is one of those the caller
   hands over ([text-editing](text-editing.md), "The font a word is set in");
3. those the caller hands over, in their order, but one as heavy and as upright as the
   run's font before the others;
4. the one the build carries as the stand-in of a font that looks as the run's does;
5. those the build carries for a script, by the lookup of
   [fallback-faces](fallback-faces.md), asked with the language in force where the run
   is drawn (14.9.2) and the character collection of its font;
6. none: the characters go in a **font of names**, a standard font as heavy, as upright
   and of as much serif as the run's, whose `/Differences` name them and whose
   `/ToUnicode` says them. The text is there to be read, searched and copied, and a
   reader draws what it has for it. 9.7.4.3 gives a simple font no way down a column,
   so there the character is refused.

A paragraph that is edited asks the other fonts it is drawn in as well: those as heavy
and as slanted as the run's before the third of these, and the rest before the last
([text-editing](text-editing.md), "The font a word is set in").

**White space asks no face**, since there is nothing to draw. Of a kind the run's font
has no code for it is shown by the font's space, and what comes after it stands as far
on as its name has it wide (The Unicode Standard, 6.2, "Space Characters"): a thin space
a fifth of an em, an ideographic one an em, a figure space as wide as a nought. A font
without a space has it shown by the space of a font of names; and down a column, where
no such font goes, nothing shows it, and what comes next stands that far on, or a
quarter of an em where it is a space, while the character beside it states the two
([text-editing](text-editing.md), "What states the text"). Word spacing goes with a
space, and with none that has a width of its own. Between two characters of one other
face it is shown there.

A face draws a character where it has a glyph for it that marks something; and the mark
of a column that has another glyph there, where it has that. One whose licence keeps it out of a document (OS/2 `fsType`) is passed over, as is one that is no
`sfnt`, which the shaper reads no tables of; one whose licence allows no subset goes in
whole. Text that is not to be seen (9.3.6) needs no outlines, and is named without a
face being asked.

**What a face shows is shaped**, as far as one goes on, so letters join, conjuncts form
and marks stand where the face has them. A glyph stands where the shaper puts it: the
number before it in its `TJ` takes the pen there, each rounded to a thousandth of its
unit and what the rounding leaves carried into the next, and a `Ts` lifts it off the
line. A reader spaces glyphs by `Tc` and `Tw` whatever font they are of (9.3.2, 9.3.3),
so the numbers take that spacing back where nothing is parted — inside a cluster,
before a mark, between letters that join — and give a space the word spacing it has in
the run's own font. Where the codes do not read as the characters they show, a span
says them, as the writer of shaped text has it ([shaping](shaping.md), "A cluster that
reads otherwise").

**It is as large as the run.** Another font is selected at the size the run is shown
at, and the run's own again after it. The procedures of a Type 3 font may draw letters
at any size of the one they are selected at (9.6.5), so beside one whose Latin letters
are less than half as wide as a standard sans serif's, or more than twice, it is
selected at the size that makes its own as wide as those.

**One font is made of a face for a whole list**, and one more where it goes down a
column: a composite font of its glyphs by their numbers, over a program with the glyphs
shown and no other, their widths, what they stand for and, down a column, how each goes
(9.7.4.3). It is worked out whole before anything is written, under the number the
editor gives out next, and is named by the resources of every stream that shows it. A
refused list has made nothing.

**What is told** is each stretch of a value shown in one other face, with that face's
name, and each that no face draws, both with the run that shows it, in the order the
page draws them.

### Writing a page back

The page's `/Contents` parts are decoded and joined with a line feed between, as
every reader here joins them, their boundaries kept. The splice gives the joined
stream; each part then holds the bytes between its own boundaries, a replacement
going to the part its span starts in.

- **Only the parts whose bytes changed are written**, each at its own object, so
  an incremental save carries them and nothing else. An operation whose operands
  end one part and whose operator begins the next rewrites both.
- **A part something else draws** — another page, or a second place in the same
  array — is copied for this page, and the page's `/Contents` names the copy.
- **A page with no content** gets a stream when something is inserted on it.
- **A result equal to what was read writes nothing**, and the editor is not
  dirtied by it.

**What "where possible" still rewrites.** A changed part is written as plain
operators, its filter gone, and compressed again only by a save asked to
compress; inside it every operator no edit touched keeps its bytes, its white
space and its comments. What does not is each edited object's own replacement,
the state operators moved out of a path's construction, and a resource name that
had to change.

### The filter

An edit list names objects; a rewriting asks something of every operator. For
those the seams make one pipeline, `tinker_pdf_content::filter`, in three parts:
operations are read, a `Filter` says of each what stands in its place, and the
splice puts the answers into the stream.

**The reading** is one of two. `run` takes the operations from the interpreter's
reports, with the state before each: what a stream draws besides — a form, a mask
group, a glyph procedure — is another stream, and is declined where the seam lets
it be. `read` takes them from `Operations`, which is the interpreter's reading
with nothing run: the same operators over the same spans with the same operands,
an inline image taken whole, the end last
(`the_reading_is_the_interpreters`, over every seed of the content fuzz
targets). It is for a filter that asks nothing of the state, and costs a
fraction. Ruling 7 admits it because it says how a stream is written and nothing
of what it means: a filter that needs the meaning asks the interpreter for it.
`Operations::whole` hands over every operand, however many, where `new` stops at
the interpreter's 512: redaction may let nothing pass that another reader would
read.

**What is said** goes to `Edits`, of the operation at hand: `remove`, `write`
another through the token writer, `write_bytes`, `keep` the one that stands there
among what is written, `keep_from` one of its bytes, which leaves out what leads it,
or nothing, which leaves its bytes as they are.
`write_first` puts something before the whole stream, for what a filter learns
only later that the content needs. A decision that waits on what follows —
whether a colour was used before the next replaced it, whether a path is painted
at all — is made by saying what stands now, asking for its `Place`, and taking
that back if it comes to that. Places that adjoin are one (`Place::goes_on`), and go with
the operation they lead up to (`Edits::remove_with`), so that a path that goes is one
piece, however many operators make it. One that leans on what stands further on
throughout is made beforehand: a filter is shown the whole stream before its first
operation (`Filter::begins`).

**What comes out** is a list of `Replacement`s, one for each run of adjoining
operations something was said of. White space and comments go with the operation
they stand before, since its span begins at the end of the one before it; a line
feed is put between a piece that is written and whatever would run into it, and
between two operations that are written beside one another, or only where those would
run into one another where a filter asks for that (`Edits::tighten`). A
page's content may be several streams read as one (7.8.2), so `Edits::in_parts` is told where each begins: a piece ends
at a boundary, and an operation written across one goes into the stream its first
token stands in. A list may write `MAX_REPLACED_BYTES` beyond what it takes the
place of, and tell `MAX_PLACES` places of the stream apart, with those a filter holds
itself to take back later (`Edits::hold`). Redaction's alone is not
bounded so (`Edits::unbounded`): it removes, and a redaction refused is one not
made.

`tinker_pdf::content_filter` is the pipeline over a document. A `Pass` holds the
editor for many streams, so that one view, one count of what pages share and one
set of copies serve them all: `page` filters a page's own content and writes it
back as below, a stream shared with a page that comes to something else copied, and
copied once for all the pages that come to the same. A run over every page waits with
such a stream for all of them: it is written where it is if it comes to one thing, or
to one of the things it comes to if no page has it as it was. `stream` filters a form, a
tiling cell, a glyph procedure or an appearance where it is, begun in the state
the stream makes for itself.

**A filter over what is drawn.** What becomes of an operator may turn on what draws
its stream: a form takes the font, the colour and the matrix in force at its `Do`
(8.10.1), and a soft mask's group those at its `gs` (11.6.5.2). `Pass::filter_drawn`
runs a `DrawnFilter` over a page's content with the forms and masks run where they are
drawn, each stream with `Edits` of its own, and hands the filter what every operator
draws with the matrix that places it (`Device::place_glyph`). Tiling cells and
appearances begin in a state of their own and run by themselves, once each, and so does
a form or a group that is named and that nothing drew.

- *Versions.* A stream is what its bytes are and what its names stand for. Each thing
  it comes to is an object: the first is the stream's own, unless something draws it
  that the pass leaves alone, and each other is a copy, which the operator that draws
  it there is made to name. The name is bound in the resources in force: those the
  drawing stream brings, or, where it brings none, those of what draws that.
- *All or nothing.* A page, or a stream that runs by itself, is rewritten with all it
  draws or stays with all of it. A form left as it was inside a page that was not would
  otherwise be drawn as another page has it. It stays where the filter declines it,
  where one stream would grow past `MAX_REPLACED_BYTES`, or be changed in more than
  `MAX_PLACES` places, or all of them would grow past
  `MAX_DRAWN_BYTES`, and where what is written is so much longer that the interpreter
  would stop inside it (`NestedSpending`). It is run again then with nothing said, so
  that it names what it did wherever a form it draws has come to something else.
- *A stream that draws itself* is drawn once, for the interpreter passes over one that
  is running. A copy is another object, so where a page has both it is run again with
  the operators that ask for a running stream taken out. What the filter leaves as it was
  has no such second run and may name the stream too, so a filter is told of it
  (`DrawnFilter::declines`).
- *What is painted, and where.* A filter that asks for it (`DrawnFilter::reads_marks`)
  is told of each thing that an operator paints: whether a path is filled or stroked, a
  glyph, an image or a shading, in which state, and the box of it on the page, as far as
  the clips in force there let it show (8.5.4, 9.3.6). The boxes are those the analysis
  of a page reads, with a pen of a point at least. They hold every pixel that a render
  at 72 dots to the inch or more paints: a glyph reaches a point past its outline. What
  the clips let through is followed as a box too, from save to save, into forms and out,
  and through the glyphs that a text object clips by, together with the boxes that such
  clips left out as are the inner one of two rectangles under the even-odd rule
  (8.5.3.3.3). What ends within a pixel of where a clip does is told as showing all of
  itself.
- *Which page.* A filter that measures against the page is told of it, with its boxes and its
  rotation, before the content of the page is run (`DrawnFilter::page`).
- *What a glyph's procedure runs* while the filter is told of the operator that shows it is
  told too (`DrawnFilter::passes`), and nothing can be said of it there: a path goes on from
  where one ended before it, and a clip that waits in it is in force after what is painted
  next (8.5.4).
- *A form may go* with the operator that draws it, where the filter finds nothing left in it
  as it ends (`DrawnFilter::goes`). Nothing is made of it then, and what it ran counts for
  nothing in what the page runs.
- *Names.* A filter may have a name of the stream at hand stand for something else in its
  resources, or for nothing (`Objects`). What is changed is the scope of the names: that
  of the stream, or of what draws it where it brings none. A cell or a font may bring
  none either, and its names stand in the resources of what names it, so that it is
  another for each meaning that they have in those. For a filter that is to reach
  everything it is run once for each (`Borrowers`), with what it takes of them for its
  own, and what names it there is made to name what comes of that. An appearance that
  brings none has the page's (12.5.5, 7.8.3), and is run so for any filter that changes
  what runs by itself, which trimming does not. A pass over one page runs one that another
  page shows in a copy.
- *Type 3 procedures* are not rewritten, nor is what they draw: a procedure is what its
  font has it be for every text that shows the glyph. A filter that is to reach
  everything (`DrawnFilter::reaches_all`) has them run by themselves, before anything
  that shows them: each once for every font it is of, whose resources its names stand in,
  the first thing it comes to its own object and each other a copy, which the font is made
  to name. A filter may have one drawn by what
  shows the glyph instead (`DrawnFilter::enters`), where no text shows it any more. The
  procedure is then run as a stream that the text draws, its operators handed over in the
  state the glyph is shown in, and what it comes to is handed back as what draws it there
  (`Flat`, with the box of what it paints and in how many paints). That is its operators
  under the `cm` that places the glyph, where they do the same there: they name no
  resource, show no text, leave no save and no path open, set no colour in a device space
  that the two scopes read otherwise (8.6.5.6), and no pattern is in force, whose space
  is that of the stream that paints (8.7.3.1). Any others are a form with the font's
  resources, clipped to a box that holds what is painted and four ems more on every side.
  Its sides are on powers of two, for the glyph to be one form at every size.

### The caps

- **`MAX_OBJECT_BYTES`** (64 MiB, the display list's budget): what one page's
  objects may hold. An object costs a fixed amount and one for each path
  segment, glyph, clip, scope and state operator, the same on every target, so a
  page is cut at the same object everywhere. A form may draw a stream thousands
  of times, so without it a few kilobytes would ask for gigabytes. Past it
  objects are counted and not kept, the page says so, and what was kept can
  still be edited; the end of the page is still a gap.
- **`MAX_REPLACED_BYTES`** (64 MiB): what the replacements of one stream may
  write beyond the bytes they take the place of. A colour put back by its bytes is as long as the producer made it, and
  an edit list may put it back many times. It bounds as well what one list writes
  for the placements of a form that come to different things, past the first of
  them: a page draws a form as long as it likes in a dozen bytes. Past it the
  list is refused.
- **`MAX_DRAWN_BYTES`** (1 GiB): what a run over a document may write in all, a `Pass`
  over its streams or a filter over what is drawn, each stream that changes whole and
  with the resources that change beside it.
  One stream is held to the cap above, and a file may have as many pages draw one
  content stream as it likes, each under resources that make another thing of it, or
  after a stream of its own that does. A
  page past it stays as it was, and is said to. The copies of what it draws that keep it
  so may be as much again; past that it would draw something else, and the run is refused
  and undone. The copies of what brings no resources are
  counted before anything is written, and where they alone are past it nothing is.
- **`MAX_PLACES`** (4 194 304): how many places of one stream a filter tells apart: the
  spans it has something else stand in, the operators it takes back, and those it holds
  itself. What is held of one is many times as long as the shortest operator, and a file
  of kilobytes may hold millions of those. Operators beside one another that all give way
  are one place, so a stream of any length may be written anew. Past it the stream stays
  as it was.
- **The interpreter's own**: a `q` past 64 deep is ignored by it, and a form past
  16 deep passed over, so an edit that would need one is refused as `TooDeep`.

`bounds_ledger.rs` holds a row for each of the first four, with the test that crosses
it.

### Counted work and determinism

`Reader` and `apply` count into the tally `DocumentEditor::count_work` starts —
streams decoded, tokens and operators read — and the save after them reports it
with its own. The numbers an edit computes are IEEE 754's four operations and
steps of one unit in the last place, with no transcendental among them (ruling
4), so an edited document is the same bytes on every target.

### What the rows that wait on this one take from it

| Row | Takes |
| --- | --- |
| ED-02 | text runs with their scopes, `/MCID`s, matrices and glyphs; the run set apart; the stretch, and a text set in a run's style with the faces that show what its font lacks |
| ED-04 | the filter |
| ED-05, ED-06a, ED-07 | the filter over what is drawn |
| ED-35 | the report's `stream` and `depth`, which tell a glyph procedure's operators from the page's and name the stream to rewrite |
| ED-36a, ED-36b | each object's box, segments and clips, and its removal |

## Milestones

1. **ED-01.2, the token writer.** `emit.rs`: `every_token_rereads_as_itself`
   over every byte in a name and a string and the extremes of `f64` and Annex C;
   `an_operation_rereads_as_its_tokens`.
2. **ED-01.3, redaction on it.** `redact.rs`:
   `an_escaped_name_survives_the_rewrite`,
   `a_carriage_return_code_survives_the_rewrite`.
3. **ED-01.4, the operation report.** `interpret.rs`:
   `operator_spans_partition_the_stream`,
   `a_device_without_the_method_sees_what_it_saw`; every render fingerprint
   holds.
4. **ED-01.5, objects.** `objects.rs`:
   `every_kind_is_enumerated_with_its_spans`,
   `an_objects_state_is_the_state_it_was_drawn_with`, and the cap's row and test
   in `bounds_ledger.rs`.
5. **ED-01.6, the splice.** `splice.rs`:
   `no_replacement_returns_the_stream_unchanged`,
   `a_replacement_changes_only_its_span`, `overlapping_replacements_are_refused`.
6. **ED-01.7, the content fuzz target.** `cargo xtask fuzz` with
   `content_objects`, its header and its seeds; the twenty-second run is
   ED-01.7's end-phase piece.
7. **ED-01.8, the facade's read.** `page_objects.rs`:
   `a_built_page_reads_as_what_the_builder_drew`, whole and with its content
   split.
8. **ED-01.9, write-back.** `a_no_op_edit_writes_nothing`,
   `a_replacement_rewrites_only_its_own_part`,
   `the_grammar_harness_rejects_what_8_2_forbids`: the harness holds 8.2's
   object states over every stream a later step writes.
9. **ED-01.10, remove.** `removing_an_object_renders_as_the_page_built_without_it`.
10. **ED-01.11, state.** `a_state_edit_renders_as_the_page_built_with_that_state`.
11. **ED-01.12, a run's state.** `a_text_run_state_edit_renders_as_built`.
12. **ED-01.13, text and font.** `a_run_given_new_text_renders_as_built`,
    `a_run_given_another_font_renders_as_built`,
    `a_character_the_font_cannot_draw_is_refused_by_name`.
13. **ED-01.14, insert and reorder.** `inserting_renders_as_the_page_built_with_it`,
    `reordering_renders_as_the_page_built_in_that_order`, and each refused place
    by its name.
14. **ED-01.15, forms.** `an_edit_inside_a_form_renders_as_the_form_built_so`,
    `a_form_drawn_twice_is_copied_for_the_placement_edited`.
15. **ED-01.16, counted work.** `editing_every_page_is_linear`: 4 000 pages cost
    at most 4.4 times 1 000.
16. **ED-01.17, the facade fuzz target.** `cargo xtask fuzz` with
    `page_objects`, its header and its seeds; the twenty-second run is its
    end-phase piece.
17. **ED-01.18, the fingerprint.** `determinism.rs`:
    `an_edited_document_is_the_same_bytes_on_every_target`, and the edited page
    in `GOLDEN`.
18. **ED-01.19, the speed row.** The write group's operation in
    `benches/write.rs`, held by `the_committed_baseline_agrees_with_the_tree`.

## Risks

| Risk | Mitigation |
| --- | --- |
| The model inherits the interpreter's leniencies: a `q` past 64 deep and a `cm` that is not finite are ignored, a stray `Q` restores nothing, a path outlives a `q` | Every one is read off the interpreter's own reports and calls, never decided again beside it; an edit that would lean on one is refused by name |
| A stream another reader reads otherwise, with more operands to an operator than are kept | The report says its operands are not `complete`; such an operator is never copied elsewhere as the thing that set a state, and a run it shows is not re-encoded |
| A matrix put back is a unit in the last place off, and a glyph crosses a pixel | Text and line matrices are written as numbers that read back bit for bit; a displacement and a `cm` are searched for the numbers the interpreter lands exactly with, and the nearest is taken only where none does |
| An edit changes an object it does not name | Changes stand inside `q` … `Q` or are put back by the operators that made them; every edit's test compares the page with the one built that way, byte for byte, and holds the other operators' bytes |
| Setting a run apart divides a text object that knocks out as one (9.3.8) | Colour, blend and dash are set in place, and only a matrix, or a colour that cannot be put back in place, sets a run apart; where glyphs of its text object overlap under transparency they then composite as separate objects |
| A page edited changes another page | Content parts, forms and resources something else draws are copied, never written; the scan of what draws what is one a reader |
| A page edited twice from one reading undoes the first edit | `apply` compares the streams it would replace with what was read and refuses as `Stale` |

## As built

`crates/tinker-pdf-content/src/` holds what knows content: `emit.rs` the token
writer, `objects.rs` the device over the reports, `splice.rs` the splice,
`filter.rs` the filter,
`names.rs` which operand of an operation names a resource, and `whole.rs` whether
operators a caller writes are whole objects. `crates/tinker-pdf/src/page_objects/`
holds what knows a document:

- `read.rs`, the `Reader` and the objects as the facade hands them out;
- `plan.rs`, an edit list gathered by the stream each thing it names is written in;
- `rewrite.rs`, one stream's replacements as they are gathered, to which
  `remove.rs`, `state.rs`, `text.rs` and `insert.rs` add what each edit asks, with
  `carry.rs` and `parameters.rs` making a state again where an object goes,
  `codes.rs` spelling text in a font's codes, and `scope.rs` resolving and
  registering names;
- `placeholders.rs`, the texts looked for and what each place found comes to, over
  `stretch.rs`, which gathers and reads the glyphs of a line; `cuts.rs`, a run with
  some of its glyphs taken out and a text in their place; `setting.rs`, a text in the
  order it is drawn and the operators that show it, over `clusters.rs`, which
  characters go together, `own.rs`, the glyphs of the program a font embeds, `gains.rs`,
  the glyphs and the codes the fonts of a document are given, and `faces.rs`, the faces
  at hand and the fonts made of them;
- `statements.rs`, what the sequences and the elements of the structure tree around a
  text say of it once it is another, over `sequence.rs`, which writes that where a
  sequence begins, and `elements.rs`, which finds the elements and writes theirs;
- `paragraph.rs`, the text of a page as paragraphs ([text-editing](text-editing.md)),
  their lines gathered by `stretch.rs`, over `claims.rs`, what the structure tree claims
  of each page, `blocks.rs`, what the lines of the rest say, `readings.rs`, which way a
  paragraph goes and what its lines read as in it, `stands_for.rs`, which glyphs show
  what of a text a sequence states, and `edges.rs`, how a paragraph is set; and
  `shaped.rs`, what a paragraph's fonts show another text by, over `compared.rs`, what
  of the paragraph that has still and which way it goes, and `words.rs`, which words of
  the two are the same;
- `edits.rs`, what the texts paragraphs are to have ask of the runs that show them, over
  `reflow.rs`, where each part of such a text stands, `pieces.rs`, what those parts are,
  `lines.rs`, how many of them a line holds, `room.rs`, what of the page the lines may
  take up, `hosts.rs`, which run shows what of them, `clipped.rs`, what the clip of a
  run leaves of that to be seen, over `outlines.rs`, whether a box is inside an outline
  of any shape, and `read_back.rs`, what a reader has of the lines then;
- `forms.rs`, the order the streams are worked out in and the choice between a
  form and a copy of it;
- `write.rs`, what reaches the editor.

`crates/tinker-pdf/src/content_filter.rs` is the filter over a document's streams,
and writes a page back through `write.rs`. `crates/tinker-pdf/src/drawers.rs` is
the scan of what draws each form, which redaction asks as well. The tests are
`crates/tinker-pdf/tests/page_objects.rs`,
`crates/tinker-pdf/tests/placeholders.rs`,
`crates/tinker-pdf/tests/placeholder_faces.rs`,
`crates/tinker-pdf/tests/font_gains.rs`,
`crates/tinker-pdf/tests/text_editing.rs`,
`crates/tinker-pdf/tests/text_directions.rs`,
`crates/tinker-pdf/tests/text_columns.rs`,
`crates/tinker-pdf/tests/text_statements.rs`,
`crates/tinker-pdf/tests/paragraph_edits.rs`,
`crates/tinker-pdf/tests/paragraph_room.rs` and
`crates/tinker-pdf/tests/paragraph_fonts.rs`, the unit tests beside each module, and
`crates/tinker-pdf/tests/fuzz_seeds.rs`.

**One view a reader, and it is counted.** A save takes views of its own, so
`DocumentEditor::view` counts nothing, and a `Reader` takes `view_counted`: the
tally a caller starts holds its own reading and never the save's.

**One scan a reader, kept as the edits leave it.** Which streams the pages'
`/Contents` name and what draws each form are kept for one
`DocumentEditor::revision`. An `apply` brings them past its own edit by reading
again only what it wrote (`Drawers::read_again`), so pages edited one after
another from one `Reader` cost what they hold. A change made to the editor by any
other call between two edits has both read whole again.

**What draws a form is read in every scope that runs it.** A stream that brings no
`/Resources` takes the names of whatever runs it (8.10.1), so it is another stream
for each, and a file of a few megabytes may ask for thousands of readings of one.
What is read again is bounded by `MAX_READ_AGAIN`. Past it a form that nothing
read so far draws may be drawn all the same, and the two callers part: an edit
copies it, which is right whatever else draws it, and redaction, whose copy would
leave the text in the form, cuts every placement in the form itself and names it
`RepeatedForm`.

**A matrix is met to the bit where six numbers meet it.** The `cm` written is the
matrix asked for times the inverse of the one in force, and for each row
`state.rs` tries the numbers up to six units in the last place from that product,
taking a pair the interpreter composes back to the row exactly. Some rows have no
such pair; the nearest is written, and the matrix read back is a unit in the last
place from the one asked for.

**A character needs a code, and not only an outline.** The `/ToUnicode` the builder
writes for a composite font maps the glyphs drawn through it, so `apply` refuses a
character no page draws in the font as `NoCode`, whatever its program holds. What sets
a text asks the program as well, and gives the font the code (`gains.rs`).

**What the structure tree holds is not written.** It is read for what it claims of a
page's text, and an element is written only for what it says of a text that changes
([text-editing](text-editing.md), "What states the text"). An object that is moved takes
the marked content it stands in with it or is refused. A form copied for some of
its placements keeps the marked content of the one it was made of, and an `/MCR`
whose `/Stm` names that form goes on naming it (14.7.4.2), so the copy's content is
claimed by no element (`a_copy_of_a_form_is_claimed_by_no_element`). Claiming it is
a structure edit, SD-08's.

**An edit is tested against the page built so.** Each kind of edit makes a page
that is compared, picture for picture at two resolutions, with one the builder
drew with the edit made, and the bytes of the content no edit replaced are held to
what they were. Every file saved goes through `written_support`'s strict
validation, and every stream through `content_grammar_support`, which holds each
operator to the object states of 8.2.
