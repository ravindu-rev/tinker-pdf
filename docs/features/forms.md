# Forms

Interactive forms, three layers deep: the AcroForm field tree read into a
typed model (12.7), fills that rewrite the widget's appearance rather than
hoping a viewer will, and the form's own `/AA` scripts run through a bounded
ECMAScript subset the engine wrote for the purpose — calculate and format
by default, keystroke, validate and the document's own helpers under a
`ScriptPolicy` a host sets. One contract holds the layers together: **a
partial application never reaches the document**. A multi-field fill lands whole or not at all, a recalculation
that cannot run one script writes nothing, and the one degradation the
damage model allows — a widget with no `/Rect` to draw into — is named
rather than silent (rulings 2 and 10, [rulings](../rulings.md)).

## What it does

**Reading.** The field tree (12.7.3.1) is walked down its `/Kids`, and never
into a field under itself. Fields that list each other, or that name one array
of kids, are as cheap to author as a tree and have more ways through them than
can be followed, so the kids followed again are bounded as the page tree's are
([document model](document-model.md);
`fields_that_list_each_other_are_followed_up_to_a_bound`,
`a_list_of_kids_that_many_fields_name_is_followed_up_to_a_bound`), and a walk
that stops short of what the file states says so
(`a_field_tree_deeper_than_it_is_read_says_so`). `/FT`, `/Ff`, `/V`, `/DV` and
`/MaxLen` inherit down the tree, and
`/DA` and `/Q` with them, seeded from the form's own defaults; any of them may
stand behind a reference; fully qualified names join each
ancestor's `/T` with dots (12.7.3.2). A kid carrying `/T` or `/FT` is a
child field, anything else is a widget of its parent, and a field merged
with its single widget (12.7.3.3) is modelled as a field that lists itself.
`FieldKind` classifies by `/FT` and the flags of 12.7.4.2 Table 228 —
`Text`, `Checkbox`, `Radio`, `PushButton`, `ComboBox`, `ListBox`,
`Signature` — which this module recognises and neither fills nor signs;
reading one is [signatures](signatures.md) — and `Unknown` for an `/FT` this
build does not know. A button's on state is discovered from its `/AP` `/N`
dictionary, never assumed to be `/Yes`. Values decode per type
(`Text`/`State`/`Many`/`None` — a button with no `/V` is `Off`, which is a
state rather than an absence). A text field's may be a text stream (12.7.4.3),
decoded once for all the fields that name it
(`the_value_of_a_text_field_may_be_a_stream`). A choice field's options come
from `/Opt` in both its string and `[export, display]` forms (12.7.4.4 Table
231): `Field::options` has the text of each, `Field::export_of` says what one is
exported as (its export value, or its text where it has none), `Field::selected`
has the places of those that the value names, by their texts or else by their
export values, and `Field::top_index` is the place of the one a list box shows
first. `/I` tells options of one name apart, and is not heeded where the value is
not of the options it lists
(`the_options_of_a_choice_field_and_which_are_selected`). The flags a field has
are named in `field_flags`.

**Creating.** `DocumentEditor::add_field(&NewField)` makes a text field, a
check box, a radio group, a choice field (a combo box or a list box), a push
button or a signature field, and the field is a field at once: `fields()` in the
same editor finds it and `fill_field` fills it, because both walk the tree through
the editor's own overlay. A field of one widget is merged with it
(12.7.3.3); a radio group is one field whose `/Kids` are a widget per
button, each on whatever page the caller put it. Every widget is added to
its page's `/Annots`, carries `/P` and `/F 4` (Print), and has an appearance
for every state it can be in: a text or choice field is drawn by **the fill
layer's own path** from the field as the tree walk reads it back, so creating
a field with a value and filling it with that value produce the same
appearance; a check box and each radio button get an `/Off` appearance and
one for their on state keyed by the export value, drawn as paths rather than
ZapfDingbats glyphs so no second font has to be in `/DR`, and `/AS` selects
between them (12.7.4.2). A `/DA` names `/Helv`, and a form whose `/DR` has no
`/Helv` is given Helvetica — once, however many fields are made; a form that
has one keeps it. An initial value is written as `/V` and `/DV` both, so a
reset (12.7.5.3) returns to it. A dotted name is a hierarchy (12.7.3.2):
`a.b.c` joins or creates the non-terminal fields `a` and `a.b`. `/Ff` is
written on every created field, zero included, because it is inheritable and
a check box created under a node carrying the Radio bit would otherwise read
back as a radio group. Everything that can refuse is checked before anything
is written, inside a transaction, and each refusal is an `AddFieldError`
naming what was wrong.

**A name for a new field** is found by `DocumentEditor::unique_field_name`: a prefix
with the smallest number, from 1, with which it names no field and no group of fields. A
dotted prefix is numbered among what its own group has, so `a.b` comes to `a.b1`
whatever is in use outside `a` (`names_are_unique`).

**A push button** (12.7.4.2.2) shows a `ButtonFace`: a caption, an icon, or both
with the caption below the icon, above it, to its right, to its left or on it, which
are the seven values of `/MK`'s `/TP` (12.5.6.19 Table 189). An icon is a form
XObject of the editor's or the document's, or an image XObject, which is given a form
that draws it, since Table 189 has every icon be one. It has no value, so no `/V` and
no `/DV`. What a click does is the widget's `/A` to say, which `add_field` does not
write. `Document::button_face`, and the editor's, read a face back off a widget.

**A choice field** (12.7.4.4) is a `ListBox` or a `ComboBox` of `ChoiceOption`s, each a
text that is shown and, where it has one, the value it is exported as; `Choice` is
either, of texts alone. A list box shows its options in a column from the one at `top`
on, those that are selected on bands, and takes any number of them at once with
`field_flags::MULTI_SELECT`. Which start selected is said by their places.

**What a text field takes** is said by the flags it is made with, `NewField::flags`
(12.7.4.3 Table 228), which `field_flags` has the names of:

- `COMB` divides it into as many equal cells as its `max_len` says, across the whole
  width of its box, and each character of its value stands in the middle of one. It is
  refused without a `max_len`, and with `MULTILINE`, `PASSWORD` or `FILE_SELECT`.
- `PASSWORD` has its value drawn as an asterisk for each character. `/V` is what it was
  filled with: Table 228 advises against keeping a password in a file, which is for the
  caller to heed.
- `FILE_SELECT` has it take the name of a file, a text like another. What the file holds
  is for whoever submits the form to send (12.7.5.2).
- `RICH_TEXT` has it say its value as a rich text string too (12.7.3.4), `/RV`, over a
  style of its own, `/DS`, which says of the font, the size and the colour what its `/DA`
  does. Both are written as it is made, and `/RV` again by a fill, a calculation or a
  reset, with a paragraph for each line. `DocumentEditor::fill_rich_text` takes a rich
  text string that the caller has made, beside the characters of it.
  `Field::rich_value` and `Field::default_style` read the two, which `rich_text` has the
  elements and the styles of ([editing](editing.md)). What is drawn is the rich text, as
  the same XHTML is laid out in the box of the widget, over what the `/DS` and the `/DA`
  say (`rich_fields_render_as_their_xhtml`, [the
  design](../design/annotation-looks.md#a-fields-widget)). One that says what the value does
  and no more, as those are that are written for a value, is drawn as that, and so is one
  that cannot be set, which `WarningKind::RichText` says of the field
  (`a_rich_field_that_cannot_be_set_says_its_value`). An editor made of `tinker_pdf_cos`
  alone reads no markup, and draws the value.

**A signature field** (`NewFieldKind::Signature`, 12.7.4.5) is a place to sign. It is made
without a value and drawn with nothing in its box, and `save_signed` signs it where
`SigningTarget::Field` names it. A rectangle of no height and no width makes one whose
signature is not to be seen. The form says that it has such a field in bit 1 of its
`/SigFlags` (12.7.2 Table 219).

**The look of a field** is `NewField::look`: a ground (`/MK /BG`), a border in its own
colour, width and style (`/MK /BC` and `/BS`), the colour of its text or its mark
(`/DA`), and the quarter turns that what is in it stands at (`/MK /R`), for a field of
any type. `Document::field_look`, and the editor's, read it off a widget. A look that
says nothing is not written. A check box or a radio button that is given neither a
ground nor a border has a black frame, and one that is given a border of no width has
none, which is for a box that the page has printed. How the box, what is in it and a
push button's face are drawn is
[the design of the looks](../design/annotation-looks.md#a-fields-widget).

**The `/DA` font is found through the editor.** `text_appearance` reads the
`/DA` font dictionary through the editor's view, so a field created and
filled in one editor is laid out against the `/Helv` the editor added, and
one whose font the editor added with a descriptor, widths and a program
against those (`a_font_the_editor_adds_is_measured_by_its_own_widths`).

**Filling.** Setting `/V` is the easy half and the useless half: a value with
no matching appearance shows only in viewers that regenerate, which is why
filled forms so often print blank. So every fill rebuilds the widget's `/AP` —
a form XObject sized to the widget's `/Rect` at the origin, which is what
12.5.5's mapping expects, with the ground and the border the widget's `/MK`
has and turned as its `/R` does — and clears `/NeedAppearances` (12.7.2)
rather than setting it. The flag also has viewers draw the widgets that have
no look, and none would once it is gone, so each of those gets one first: a
text field's or a choice's for its value, a push button's for its face
(`what_the_rebuild_request_left_to_draw_is_drawn_as_it_goes`). Layout honours
the `/DA` font, size and colour (replayed verbatim, so an operator this build
does not interpret still comes out right), `/Q` quadding, auto-size for `Tf
0`, the lines of a multiline field, broken to its box
([looks](../design/annotation-looks.md#a-fields-widget)), and comb fields
(12.7.4.3): `/MaxLen` equal cells across the whole box, one character centred
in each, a short value in the cells `/Q` has it in, overflow dropped rather
than drawn outside the last box. Of the form's `/DR` the appearance has what
its content names and nothing else (12.7.3.3), so a font the form offers its
fields is held by those that are set in it; a default colour space (8.6.5.6),
which stands in for a device's without being named, stays
(`an_appearance_has_of_the_forms_resources_what_it_names`). The value is a
text string written by the shared encoder (7.9.2.2,
[document-model](document-model.md)): PDFDocEncoding where it carries the
value, otherwise UTF-16BE behind `FE FF`, or UTF-8 behind `EF BB BF` in a
document declaring 2.0 or later.

A look that this editor drew of a widget is written over by the next one it
draws of it, unless something else of the document has come to name it. So a
field that is filled in again and again, or filled in and reset, is in the
file once, as it looks last, and nothing of what it showed between is
(`a_field_is_drawn_over_the_look_it_had`).

**Non-Latin values are shaped** ([design/shaping.md](../design/shaping.md)).
`tinker_pdf_cos::Font::program` walks `/DescendantFonts` →
`/FontDescriptor` → `/FontFile2` (or `/FontFile3`, or `/FontFile`) and
returns the stream's *address* — not its bytes, which would put every
embedded program in a document into memory the moment its resources were
read. Where the `/DA` font is composite, horizontal, and
embeds a program `tinker_pdf_font::Sfnt` reads, the value is shaped
through `tinker-pdf-shape` and written as a `TJ` run of codes: joining
forms, marks positioned by `GPOS`, and UAX #9's rule L2 applied before
anything is written, so a right-to-left value is drawn in the order a
reader of it expects. The advances the run is measured at are the shaper's
own, and the `TJ` numbers absorb the difference between those and the `/W`
a viewer will advance by, glyph by glyph — one measurement path per run,
which is the rule `tinker-pdf-layout`'s `metrics.rs` states. Each line is
shaped at the size it is drawn at, so a face shaped through its AAT tables
is tracked by its `trak` there: the `/DA`'s size, or, for a field
auto-sized to its box, the size the lines fit at — found from the lines
shaped at no size, then fitted again to the lines shaped at that size, at
most three times, so the line drawn and quadded is the line shaped at its
size. Nothing but `trak` reads the size, so a face without one fits as it
always has.

**Which encodings.** Going from a glyph back to a *code* means reading an
encoding CMap backwards, and 9.7.5's are written to be read forwards —
which is not "not invertible": `tinker_pdf_font::CMap::code_for_cid`
gathers every code a CMap's own tables could have meant by a CID, walks
them in ascending order and returns the first that maps **back**, so the
round trip is checked rather than assumed — a `cidchar` that overrode a
`cidrange` cannot be inverted into a code that now means something else,
and a CID nothing means any more is refused rather than guessed. The code
comes back with its byte width, because 9.7.6.2's codespaces are what
decide where one code ends and the next begins and `90ms-RKSJ-H` has both
widths in one CMap. So four cases fill: `/Identity-H`; an **embedded
CMap stream**, whose tables are the document's own; a **predefined
registry CMap** of 9.7.5.2, where this build compiled its table in; and
any of those over a non-identity `/CIDToGIDMap`, which is what every
subset font in the wild has. `Font::cid_for_gid` inverts that last step
through an index built once per font rather than by scanning the table per
glyph.

**Three more fonts shape**, each with a fixture whose operators the test
computes:

- **A vertical CMap** (9.7.4.3) is written as a **column**: the glyphs are
  found as above, and the value is shaped by the shaper's vertical plan
  ([design/shaping.md](../design/shaping.md), *Vertical shaping*) with every
  run set upright — a reader draws every glyph of a vertical font upright
  and turns none — and `vrt2` turned on, in `vert`'s place where the face
  carries it, so the face's own rotated forms stand in for a rotation. The
  pen goes down the box's centre line — a glyph is drawn displaced by its
  position vector, whose horizontal half is half its width, so the column is
  centred — advancing by each CID's own `/W2` displacement, and what `GPOS`
  changed over the metrics the shaper gave each glyph is written on top:
  `vkrn`'s and the other vertical features' advance heights and placements
  down the column as `TJ` numbers, a negative one moving the pen up, and a
  placement across the column as a new text matrix at the pen. A face with
  no `GPOS` writes one `TJ` of codes and no number. `/Q` reads down the
  column (top, centred, bottom); a multiline field's lines are columns from
  the right; auto-sizing fits the longest column, its `GPOS` heights
  included, to the height.
- **A bare CFF** (`/FontFile3 /Subtype /CIDFontType0C` or `/Type1C` under a
  `CIDFontType0`) has no `cmap`, no `hmtx` and no `GSUB`, and the shaper
  takes an sfnt, so the program is **wrapped** per line in the smallest
  sfnt that answers the shaper's questions: a `cmap` from each character to
  the code the font's own `/ToUnicode` gives it read backwards and checked
  forwards (`Font::code_for_char`, the lowest code that reads as the
  character, so a `bfchar` that took over a code inside a `bfrange` is not
  written for the range's character), that code to a CID through
  the encoding, kept only where the program's charset carries the CID, and an
  `hmtx` from `/W`. The value is drawn at the advances a reader will use, in
  UAX #9's visual order; nothing joins, because a CFF carries nothing to
  join with.
- **A simple TrueType font** is shaped against its embedded sfnt, and each
  glyph written as the lowest byte that reaches it — the code whose
  `/Encoding` character (9.6.6) the program's `cmap` maps to that glyph — so
  `GPOS` kerning and placement reach the field as `TJ` numbers and, off the
  baseline, a `Ts` at the value's size. A line that needs a glyph no byte
  reaches — a ligature, a joined form — keeps the single-byte path whole.

Anything else keeps the single-byte path, still draws a `?`, and emits
`WarningKind::FieldCharacterUnrepresentable { character }` against the
field's own object for every character it could not write (rulings 2
and 10): a symbolic simple font, or one that is not TrueType or embeds no
sfnt; a vertical CMap over a CFF; a CFF whose font has no `/ToUnicode`, so
nothing in the document says which code means which character; a vertical
**comb** field, whose cells 12.7.4.3 lays across the box; and a program that
is neither an sfnt nor a CFF.

**The feature gate is declared, not silent.** The registry's code-to-CID
tables are behind the `cmap-predefined` cargo feature
([fonts.md](fonts.md)), so a `--no-default-features` build reads a
`UniJIS-UCS2-H` field's codespaces and widths and has nothing to invert.
That build refuses the shaped path and emits
`WarningKind::PredefinedCMapApproximate` **against the field**, naming the
CMap whose table is missing, before the per-character warnings. The
alternative — filling with `?` and saying only that the characters were
undrawable — would make a capability's absence look like a document's
defect: a verdict that depends on a feature is not a verdict, and neither
is a fill. The two
paths that need no table at all — `/Identity-H` and an embedded CMap
stream — work in either build, and `shaped_forms.rs` asserts both legs.

A value
the field refuses — over `/MaxLen`, not among a non-editable list's
options, or written by a user into a ReadOnly field (12.7.4.1 Table 227) —
is refused whole, because truncating hides a data error inside a file that
then looks correctly filled. A choice field takes the text of an option or its
export value, and `/V` is given the text, as 12.7.4.4 has it; what is typed into
an editable combo box and is no option's text is kept as it is typed.
`select_options` selects options by their places, several in a field that takes
several, or none. `/I` is written with them in a field that takes several and in
no other, so it never tells of a value that is gone, and a list box that does not
show the first of them is scrolled as far as does, `/TI` with it
(`options_are_selected_by_their_places`). Checkboxes and radio groups set `/V` and every
widget's `/AS` together, all widgets or none — through `set_checkbox` and
`select_radio`, or through `fill_field` and `set_field_values` given the
*name* of the state to show (`On`, `blue`, `Off`), which is what an FDF or
XFDF file carries for a button. A state no widget's `/AP /N` offers is
refused rather than written, because a `/V` naming a state nothing can draw
is a box that reads as ticked and displays as empty. That door is the
user's: `set_calculated_values` refuses a check box or radio group, since
no calculation in this build computes a button state and a ReadOnly box is
not one to tick on a script's word. `reset_form` restores `/DV`
into `/V` and removes `/V` where there is no `/DV` (12.7.5.3) — "never
filled" and "filled with nothing" are different states. A field that has no
value is left as it is, its look with it: a push button, a signature field that
is not signed and a field whose `/FT` is none of 12.7.4's
(`a_reset_leaves_a_field_without_a_value_alone`). A signature is a
value like another, and goes with what shows it and what says of the document that
it is there, a certification among that; [signatures](signatures.md) has the call
that takes one out and first asks the others whether it may.
`reset_fields` does so for the fields that a
`FieldSelection` is of, as a reset-form action lists them: these alone, or all but these, each
by its object or by its name, and with one that groups others all that are beneath it
(`only_the_fields_listed_are_reset`).

**Page templates.** A document may have pages under a name, for others to be made of
them (12.7.7; 12.7.6 in ISO 32000-1): its names dictionary has the ones it shows under
`/Pages`, and those it does not under `/Templates`. `Document::page_templates()` lists
both, a `PageTemplate` for each with its name, the object it is, and which page it is, or
none where it is hidden. That is told by the page tree, so one that is filed under
`/Templates` and shown all the same is not hidden, and an entry that is no page is left
out (`templates_are_listed`). `DocumentEditor::page_templates()` lists them as the
document is edited.

`DocumentEditor::spawn_page(name, index)` makes a page of a template and puts it before the
page at `index`, or after the last. It is drawn by the template's content and resources,
and has a copy of each of its annotations and of the fields that their widgets are of. What
goes to the template there, or is done to it, goes to the page and is done to it here
(`a_page_is_what_its_template_is`). It says which template it is of
(`/TemplateInstantiated`), and is none itself.

A field is found by its name, so each of the page's has one that no other has, by the
scheme that a viewer renames the fields of an FDF file's template by (12.7.7.3.3,
`/Rename`): in front of what it is called on the template stands `P5.REPEAT_0.`, for a page
that is the fifth and a template that is called `REPEAT`. The last number is the least that
no field has yet, so **a second page of one template has fields of its own**, called
`P5.REPEAT_1.` where it is made the fifth page too and `P6.REPEAT_0.` where it is made the
sixth. The name is given when the page is made and stays when pages are moved.
`SpawnedPage` has the page and what stands in front.

- A field has the value that the template's has until one of the two is filled in, and what
  is filled into one is in no other (`spawned_fields_are_named_and_fill_independently`).
- An action that resets, sends or hides fields of the template does that to the page's, and
  the lock of a signature field is on the page's. A field that is signed on the template is
  one to sign on the page (`a_signed_field_is_one_to_sign_on_the_page`).
- A field that is calculated is so after those that were before (`/CO`). A script is not
  edited, and one that says what a field of the template is called goes on asking for that:
  `SpawnedPage::scripts` counts them.

**Exchanging form data: FDF and XFDF** (`tinker_pdf::form_data`). Both
directions, through one model: a `FormData` is a list of `FieldData` — a fully
qualified name and the `FieldValue` the field-tree reader already uses — plus
the source document's name and the warnings. `FormData::from_fields` exports
from `Document::form_fields()` or `DocumentEditor::fields()`, the walk that
joins `/T` with periods and inherits `/V`; `apply(editor, &data)` imports
through `fill_field`, so a name resolves against the same walk, a value a field
would refuse from a user is refused, and the first refusal rolls back every
field before it. Of several values for one field the last stays, and each of the
others has to be one that it takes
(`of_several_values_for_a_field_the_last_is_imported`): the form is read once
for all of them, and the field written and drawn once. A check box or radio
group takes the name of its state, as the filling paragraph above says. A choice
field is exported as the export values of the options it has selected (12.7.4.4
Table 231), and takes them, or the options' texts, with `select_options`: all of
several, and none for an empty list. FDF (12.7.7) is read by the same object
reader every PDF is, which goes by the file's own header, `%FDF-`, and not by
that of a document that is within it
(`a_file_is_not_the_document_that_is_within_it`): the `/FDF` dictionary's
`/Fields` tree, `/T` partial names joined as 12.7.3.2 joins them, `/V` as a text
string, a name, an array of either or a file specification, whose path a field
for a file has for its value, and `/F`. A name or a value that is a string is in
the encoding that the file's `/Encoding` names, unless it begins with the mark
of a Unicode one: any that Table 243 lists, `Shift_JIS`, `BigFive`, `GBK`,
`UHC`, `utf_8` and `utf_16`, or that the Encoding Standard has a label for and
`tinker_pdf_xml::encoding` decodes
(`the_strings_of_a_file_are_in_the_encoding_it_names`). `/Kids` is walked with a
visited set holding every field, every `/Kids` array and every link of a
reference chain to either — so a `/Kids` array two fields share, or one whose
entries name it as their own `/Kids`, is walked once and the second parent named
as a `TreeCut` — and the field tree's own depth bound. What both readers hand
back is held to one budget, `MAX_FORM_DATA_BYTES` (64 MiB of names, values and
warnings), charged before each copy is made, because a copy is where a small
file becomes a large allocation: a field's name is copied into every warning met
inside it, and one indirect `/T` or `/V` into every field beneath or beside it.
A file that asks for more is refused whole, `FormDataError::TooLarge`, since
part of a form's data imports as a different form. What stands in `/Fields` or
`/Kids` and is no dictionary is told as a part of that list
(`FormDataWarning::PartUnreadable`), and a list that is no array, or a `/T` that
is no string, by its key (`what_is_no_field_is_told`). An entry whose qualified
name is empty — no `/T` or `name`, or an empty one, and no named ancestor — is
not read but named (`FormDataWarning::Unnamed`), and `apply` refuses the empty
name in data built by hand: the field-tree walk gives `""` to every field with
no `/T` up its tree, so it would land in whichever of those came first. Written,
the qualified names go back into a tree — `/T` is a *partial* name — a state is
a name, and a cross-reference table is included although 12.7.7 makes it
optional. XFDF is the XML form, read by `tinker-pdf-xml` under its default
bounds, which refuse a document type declaration outright. **What XFDF is read
as is the commonly documented core** — `<xfdf>`, `<f href>`, `<fields>`, nested
`<field name>`, repeated `<value>` — because the specification that defines it,
Adobe's *XML Forms Data Format Specification*, standardised as ISO 19444-1, was
not available to this build; a value is text, and the field it lands in decides
whether `On` is a state. Everything either reader meets and does not read — what
an FDF file says beside the values, all of which a whole one has (below); XFDF's
`<annots>`, `<ids>`, `<value-richtext>` — is named in `FormData::warnings`
rather than skipped. A value XML 1.0 cannot carry (a C0 control other than tab,
line feed and carriage return) is refused by `to_xfdf` rather than written some
other way, and a carriage return is written `&#13;` so it does not come back a
line feed. A name with an empty partial name (`.x`, `a..b`) is written whole,
and a name deeper than a quarter of the object parser's nesting bound keeps its
tail in the deepest `/T`, so every name reads back as the name it was.

**A whole FDF file** (`form_data::FdfFile`). An FDF file says more of a form than its
values, and more of the document that the form is in. `FdfFile::read` reads all of that
with the `FormData` in it, `FdfFile::to_fdf` writes it, and what is read and written again
reads as the same; what the file has beside is named by the warnings. `FdfFile::apply`
puts it into a document, `form_batch::fill_file` into a copy of one, and
`form_actions::import_file` puts in as much as the form takes. Each does so too with a host
to ask for other files that the file names: `apply_with`, `fill_file_with`,
`import_file_with`.

- **A field** (`FdfField`, 12.7.7.3.2 Table 246) has its flags and those of its widgets,
  as they are to be (`/Ff`, `/F`) or as those to turn on and those to turn off (`/SetFf`
  and `/ClrFf`, `/SetF` and `/ClrF`); what a choice field has to choose from (`/Opt`);
  the value with its styles (`/RV`); the file that the value is the name of, where the
  FDF file has it within; the looks of a push button, which the file has (`/AP`) or which
  are pages that have a name (`/APRef`), and how its icon is fitted (`/IF`); and what is
  done with it (`/A`, `/AA`). Each takes the place of what the field has or takes from one
  above it, and every field that has the name takes it. What a field has no place for, such
  as the options of a check box, is told (`UnfitEntry`), and the rest of the file is put in
  (`every_entry_of_a_field_is_applied`).
- **The file** (Table 243) has the document that it is for, by a path or a URL or with it
  within (`/F`), and the identifier of that (`/ID`): `FdfFile::is_for` says whether the
  document at hand is that one, that one saved since, or another. `/Status` is there to be
  shown, `/Target` is the frame of a browser that the document is to open in,
  `/Differences` the updates that were made to it, and `/EmbeddedFDFs` are other files,
  each of which `FdfFile::read` reads. A file that is within is read when it is asked for
  (`what_a_file_says_of_the_document_is_read`).
- **The pages** (`FdfPage`, Table 248) that the document gets after its last are each made
  of pages that have a name, with what the file says of the fields on them (below).
- **The annotations** (`/Annots`, 12.7.7.3.4) go onto the pages that the file has them on,
  those of its own among them, as `import_annotations` puts them (below): one that its page
  has already stays as it is there, and the same file again changes none
  (`a_whole_file_has_its_annotations`). One that does not get into the document is told, and
  so is what the file lists that is no annotation for a page; neither keeps the rest of the
  file out (`what_a_whole_file_cannot_have_is_told`).
- **The scripts** (Table 245) under `/Doc` are added to those of the document, each under
  its name or, where another has that, under the next that is free. `/Before`, `/After` and
  `/AfterPermsReady` are the host's: the engine runs none that a file brings.

The pages come first, then the flags of the fields, then what there is to choose from,
then the values, then the looks and the actions, and the annotations last, so that a value
fits the field as the file has it: one that the file makes writable takes the value beside
that, and so does one that it makes read-only. Only one that is read-only before and after
refuses it. Of check boxes and radio buttons with one name, those that have no look for
the state another of them takes are off. All of the values and the pages are put in or,
where a field refuses one or a page cannot be made, nothing of the file
(`a_value_that_is_refused_keeps_all_of_a_file_out`, `a_page_that_cannot_be_made_is_told`),
and it is one operation of the journal. What a field had before is in the file that is
saved until a save collects what nothing names (`WriteOptions::garbage_collect`), as with
any value that is filled in.

**The pages of an FDF file** (12.7.7.3.3) are made of pages that have a name (**Page
templates**, above), of the document or of another file. The first of the templates that the
file has for a page is what that page is, with its size and its turn, as `spawn_page` makes
one; what each of the others draws is drawn over it, one after the other, with its
annotations, in the space of the page as it is
(`a_page_of_the_file_is_made_of_its_templates`).

- The fields of a template are called otherwise on the page, by the scheme of Annex J: in
  front stands `P5.REPEAT_0.`, for the fifth page of the document and the first of the
  templates that are on it, one called `REPEAT`. Table 249 has that be so where the name of
  one conflicts with that of a field there is, which each does, the template's own having
  it. What the file has for the fields of the template goes to those of the page, and one
  of them takes its value also where it is read-only.
- With `/Rename` false they keep their names, and the page has further widgets of the fields
  that there are: what is said of one is said for all of them, wherever they are. A field
  that the form has not is made of the template's. What cannot be so is called after the page
  all the same, and takes what is said of it there: a field to sign, one whose name something
  else has, and buttons whose states do not stand for the same
  (`a_field_that_cannot_keep_its_name_takes_what_is_said_of_it`).
- `AppliedFdf::pages` has each page with the templates that are on it, and
  `AddedTemplate::field_name` says what a field of one is called there.

A page that is one of the looks of a button is drawn in it as it is shown, with its turn and
without its annotations, once for all of the buttons that have it
(`a_button_looks_like_a_page`).

The file calls a page by its name (`/TRef`, Table 250), by the bytes of that or else by the
text that they are. Where a template is not there `FdfFile::apply` puts in nothing, and
`import_file` makes the page of the others; a look that is not there is left out, and the
button is as it was without its normal one. `UnplacedPage` says of each what it is called,
where it was to be, and why it is not.

**A page of another file** is one that the FDF file has in a file (`/F`) which is not the one
that it is for, by the name that it has for both. That file is the one that is within the FDF
file or, where there is none or it cannot be read, the one that the host has: `apply_with`,
`fill_file_with` and `import_file_with` ask a `HostResources` for it
([opening](opening.md), "What a document names outside itself"), once, by its path from where
the FDF file is or by its URL, and `apply`, `fill_file` and `import_file` ask nobody. One that
is encrypted is read where it opens without a password. `PageError` tells a file that nobody
has from one that is no document, one that needs its password, and one that has no page of the
name (`a_page_that_is_not_in_another_file_is_told`).

The page is copied out of its file with its annotations and what it draws with, once for all
that is made of it, and its fields are called, filled in and drawn as those of a template of
the document are (`a_page_of_another_file_is_brought_in`):

- What the form there says for all of its fields, their text's style and how it is set (Table
  218 `/DA`, `/Q`), each says itself here. The faces and the colours that a style names
  (`/DR`) are added to those of the form here, under another name where that has something
  else by theirs. A field that is left to be drawn there (`/NeedAppearances`) is drawn.
- A field that keeps its name where the form here has one of that name is a further widget
  of that one, and is drawn with the value that this has here.
- An action that is done to a field which is not on the page names that by what it is called,
  so that it is the document's own field of the name, if any. A link to a page that has a name
  there goes to one of the pages that the FDF file has made of that, and leads nowhere where
  it has none, as any other link does.
- Nothing else of that document comes along: not its scripts, nor its named destinations. A
  field that calculates by a script of its document does so by the document's here.

**An FDF file is as trusted as whoever wrote it.** Its scripts and the actions of its fields
and annotations are the document's own once it is applied, and any program that opens the
document runs and performs them as it does those of its author. `FdfFile::remove_actions` takes
them out before, as a program does that does not know where a file is from, and
`AnnotationData::remove_actions` those of annotations alone: `/A`, `/AA` and the script that is
run for the artwork of a 3D annotation (`annotations_without_actions_do_nothing`). What the
pages do that come out of other files is in those files, and is left out as they are copied
(`FdfFile::idle_pages`, which `remove_actions` sets): every action of such a page, of its
annotations and of its fields, the scripts of its artworks and its rich media, and a link that
goes nowhere but by its action (`what_a_page_of_another_file_does_is_left_out`). The pages that
are made of the document's own do what its author has them do. `FdfScripts::document`,
`FdfField::action` and `FdfField::events` have what they are for one that would show it, and
`ExchangedAnnotation::acts` says which annotations do something.

What a file says beside its values has a room of its own, as large as the values have, and
its annotations have the one that `read_fdf_annotations` gives them: what finds none is
told (`FormDataWarning::Unreadable`) and does not have the file refused. A text or a list
that any number of entries name takes room for each of them, and an action or a look that
they name is one object in the document (`what_many_fields_share_is_not_multiplied`). The
fields of a template are read for each page that has it, out of what there is for names
and values, so that a file which has more of them than that is refused. What is read and
written of the document for the pages of a file, and for looks that are pages, is held to
256 MiB, beside as much for what the fields are given; each other file that they are in
counts for its bytes and 1 MiB. A template that finds no room is one that is not there,
`PageError::TooMuch`.

**An encrypted FDF file** opens with its password, whichever of the two ways it is encrypted
in (`an_encrypted_fdf_opens_with_its_password`). One that has an `/Encrypt` entry in its
trailer is encrypted as a document is ([encryption](encryption.md)):
`FdfFile::read_with_password` takes the password of its user or of its owner, and
`FdfFile::read` opens it without where nobody has to have one. One that is within another
(`/EmbeddedFDFs`) may be encrypted as a whole instead, from its first byte to its last, which
the dictionary of its stream says (`/EncryptionRevision`, 12.7.7.3.1 Table 244): RC4 under
the first five bytes of the MD5 of the password, padded to 32 bytes as Algorithm 2 pads one
(7.6.3.3). `FdfData::is_encrypted` tells such a one, and `FdfData::read_with_password` takes
its password and hands back the file, for `FdfFile::read` to read. The password is an
argument each time: it is not kept, and it is in no error and in no debug text. `to_fdf`
writes what was opened by an `/Encrypt` in the clear, and what is encrypted within a file as
it is there.

Where the password is wrong the answer is `FormDataError::WrongPassword`. The `/U` and `/O`
of an `/Encrypt` tell, which the right one makes again (7.6.3.4), so that nothing but damage
to those looks the same. The other way has nothing of the sort, and any password makes bytes
of a file: it is right where they begin as an FDF file does, or have the checksum that is
stated of the file (`/Params`, 7.11.4 Table 46). So a file that was damaged somewhere behind
its header opens, and reading it says what is wrong, while one whose first bytes were
damaged is taken for one with another password; there is no such doubt where
`FdfData::checksum` finds the bytes to be those that were written. A stream that nothing
comes out of is no FDF file, whatever the password
(`a_wrong_password_is_told_from_a_damaged_file`).

**Exchanging annotations** (`form_data::{export_annotations, read_fdf_annotations,
import_annotations}`). An FDF file may have the annotations of a document, beside the values
of its fields or without any (12.7.7.3.4), so what a reviewer has written goes to another copy
of the document as a file of its own.

`export_annotations(&editor, &which)` takes annotations out of the document as the editor has
it: all of them, or those at the places of its pages that `which` has, or of either those that
are not as a revision of the document has them. Each has in the file every entry that it has in
the document, and with it all that it reaches, each object once: its looks of every kind and
state, its pop-up window, an attached file, a sound, a picture, a measure, its layer, its actions
(`fdf_round_trips_every_dictionary`). What it says of the rest of its document it says there as a
file has it:

| In the document | In the file |
| --- | --- |
| Its page, `/P` | `/Page`, the page's number, the first being 0 (Table 251) |
| What it answers or is grouped with, `/IRT` | The `/NM` of that (Table 170). What is answered and has no name of its own is given one, `unnamed-` and 32 hexadecimal digits made of what it says, which an import takes off again (`a_file_says_pages_by_number_and_answers_by_name`) |
| Its window, `/Popup`, whose `/Parent` it is | The same. A window goes with what it is of, whether or not the page lists it, and never alone (12.5.6.14) |
| The page that a go-to action leads to | The page's number |
| The fields that an action submits, resets or hides | Their full names |
| The article that an action leads to, and the bead of it | Their places (Table 205) |
| The movie that an action plays, and the 3D annotation that a comment is made for | Its title, and its name |

An FDF file cannot carry the rest:

- Links, movies, widgets, printer's marks, screens and trap networks, which Table 243 has none
  of, and projections and rich media, which it does not list. Those that were asked for stay
  behind, and `ExportedAnnotations::left` has each with its reason
  (`what_does_not_go_along_is_told`).
- What an action or a comment is about that has no name: the screen of a rendition, a page that is
  none of the document's, a field without a name, an element of the structure tree. The action
  goes without it, and `ExportedAnnotations::cut` says which annotations have such a one
  (`what_the_document_has_is_said_another_way`).
- What is the document's: the place of an annotation in the structure tree; the fonts that a
  `/DA` names among the resources of the document's form, so that a text box has its look in the
  file, and is drawn anew in the font which the document that it gets into has of that name; and
  which of its layers are shown.
- That the document is encrypted: what is taken out of it once it is open stands in the file in
  the clear, as what is submitted of one does (`a_locked_document_is_opened_first`).

`read_fdf_annotations(bytes)` reads the annotations of a file, and of one that is encrypted
`read_fdf_annotations_with_password(bytes, password)`; `import_annotations(&mut editor, &data,
&how)` puts them into a document, each on the page that the file says, after those that the
page has. It gets in with all that it reaches and as the file has it: none is given a look that
came without one, which `annotate::redraw` does. A layer that the document has too, under a
name that is one layer's alone in each, is the document's own, and any other comes along
(`a_layer_is_the_document_s_own_where_it_has_it`). What answers another answers the one of that
name on its page of the file, or else the one that the page of the document has; an annotation
that would answer nothing, or itself in the end, answers none, and
`ImportedAnnotation::unanswered` has the name that it gave
(`an_answer_finds_what_it_answers_on_its_page`).

An annotation that its page has already is not put there a second time, so the same file again
changes nothing. Two are the same where they have one name (`/NM`), which is one annotation's
alone on its page (Table 164), are of one kind, and were made by one user at one time, as
`review::migrate` has it. Where they have no name of their own they are the same where they say
the same: every number, name and text of their entries, their place and their colour among
them, and nothing of their looks and of what else they reach. Which of the two the page has then
is the caller's to say, for only the caller knows which is the newer:

- `KnownAnnotations::Keep`, the default, leaves the page's own as it is, with its window.
- `KnownAnnotations::Replace` puts the file's in its place, the same object at the same place of
  the page's list and of the structure tree
  (`an_annotation_that_its_page_has_is_kept_or_replaced`), and the window that the file has for it
  in the place of its window; where the file has none for it, the page's goes
  (`a_window_comes_into_the_place_of_the_one_there_was`). One without a name that was changed
  since is known by nothing, and comes as a new one, unless the file is of what changed.

An annotation whose name something else on the page has, a link, a field or what another user
made, comes without it, and `is_unnamed` says so. What answers it in the file answers it all the
same (`an_annotation_that_has_another_s_name_is_another`).

The pages of the file need not be those of the document: one that was cut, put in another order
or into another document has them under other numbers. `AnnotationImport::pages` has for each page
of the file the page of the document that it is, both counted from zero. A page that it does not
have goes nowhere, and what is on it stays out (`AnnotationRefusal::Nowhere`); several may go to
one. The page that a go-to action leads to is mapped as well, and where that goes nowhere the
action does too, which `is_cut` says. `ImportedAnnotation::onto` is the page that has the
annotation. Without a map each page is the one of its number (`mapping_and_deltas`).

`AnnotationExport::since` takes out what became of the annotations since a revision of the same
document, as `Document::at_revision` numbers them: those that are new, and those of which
anything is another now, however far from them: their looks, their windows, a file, a picture, the
name of their layer. What is not saved yet is new since every revision
(`a_delta_has_what_is_not_saved_yet`). A page, a field and an annotation that one names are the
same where they are the same object, whatever became of them, so what answers a changed one is not
changed by that; and where an annotation is in the list of its page or in the structure tree is no
part of it. A link or a field that was changed is told with those that stay behind.

An FDF file has no way to say that an annotation is gone, so the answer says it:
`ExportedAnnotations::removed` has the places where the revision has those, as
`annotate::remove_from` takes them. The revision without them, given the file with
`KnownAnnotations::Replace`, has the annotations of the document, and is not changed by the file
again (`what_became_of_annotations_is_in_a_delta`). What answers one that is gone leaves with it;
where the document still has it, the file has it, changed or not.

An annotation of the document is the one of the revision that an import would take it for. So one
whose name, kind, user or time of making is another now is gone, and is new. One that has no name
is the same object there, and may say something else since; the file calls it by what it said, as
it calls what is answered and has no name, and that is what an import finds it by. Where others
of its page said the same, or say now what it does, that may not tell which it is; then it is gone
and new too (`what_has_no_name_is_followed_among_its_likes`). An annotation that its page holds in
place is no object, and is known by what it says alone.

A file is somebody else's, and may have anything in it. What is read of one is written anew by
the writer that an export has, so what no file is to have does not get out of it: no field, link
or script of a page, no page, nothing that leads to one but by its number
(`what_no_file_may_have_does_not_get_in`). What is copied is no more than the file is long and
`MAX_FORM_DATA_BYTES`; the lists of annotations that are gone through, the names that are said
again and what is compared of annotations without a name are no more than `MAX_FORM_DATA_BYTES`;
what is compared with a revision is bounded by the size of the document
(`what_changed_is_found_within_a_bound`); and a file or a document that has more is refused
whole, `FormDataError::TooLarge` (`a_file_that_asks_for_too_much_is_refused`). Each annotation of
the file that is not in the document is told with an `AnnotationRefusal`: one of a kind that no
file may have, one that is listed before, a window of nothing, one that says no page, one of a
page that the document does not have, and one of a page that goes nowhere. An import is one change
of the document, undone as one, and changes nothing where it is refused.

One file may have both: `AnnotationData::to_fdf_with(&fields)` writes the annotations beside the
values of a `FormData`. `read_fdf` reads those values, naming `/Annots` as what it does not read,
`read_fdf_annotations` the annotations, and `FdfFile::read` both
(`one_file_has_fields_and_annotations`).

`tpdf annots export` and `tpdf annots import` are the two on the command line
([editing](editing.md), *From the command line*).

**Filling by the batch** (`tinker_pdf::form_batch`). A `FormTable` has a column
for a field, by its fully qualified name, and a row for each copy of the form
there is to be. `from_csv` reads comma-separated values as RFC 4180 has them, the
names first: a value that is empty is none and leaves the field as the template
has it, and one that is empty in quotation marks is a text of no characters.
`from_json` reads a list of objects, or the object of one row: a number is the
text it is written as, so that an account's digits are kept, a list is what is
selected in a list box, and an object has the fields of a group. `push` adds a row
of what a `FormData` has. Each refuses a text that is no table with the line it is
none on, and a row that has more values than there are columns, or fewer, since
there is then no telling which field each is for.

`fill_each(template, table)` fills the template once for each row, one after
another as they are asked for, so that no more of them are held than the host
keeps. Each is a `Filled`, an editor to be saved in either mode or edited
further, or the `FillRejection` of its row, which is filled whole or not at all and
leaves the others as they are; `fill` is the same for one `FormData`. A value is
taken as `form_data::apply` takes it. A text says besides, since a table has nothing
else to say it by: `true` and `false` tick a check box and clear it, the lines of
one select an option each in a list box, and one of no characters selects none
(`a_text_is_taken_as_the_field_has_it`).

`join(copies, options)` makes one document of the copies, by the merge that
[design/merge.md](../design/merge.md) describes. Fields of one name are one field
to a reader (12.7.3.2), so those of every copy but the first are called otherwise,
by the merge's own policy, `name_2` or a word of the host's before the name, and
`JoinedCopy::field_name` says what a field is called in a copy. A script that asks for
a field by its name goes on asking for the first copy's, which `Merged::warnings`
tells of; what a form works out is therefore worked out in each copy, with
`recalculate`, before they are joined.

**Returned copies as one table.** `FormTable::push_copy(document)` adds a row of what
the fields of a copy have, a column for each field that can have a value: so the copies
that were filled from a table come to that table again, one after another, and no more of
them are held than the host keeps (`copies_aggregate_into_the_table`). A copy that has a
field more, one of another edition of the form, adds a column to all of them. `to_csv`
and `to_json` write a table as `from_csv` and `from_json` read it. What is selected in a
list box is a line each in a value of comma-separated values, one that is empty, begins
with a quotation mark or has a control character in it as a string of JSON, and a list in
JSON.

**A form from its description.** `fields_from_json` reads the fields a form is to
have from JSON, and `DocumentEditor::add_fields` creates them, all or none, as
`add_field` does each. The text is an object of `format`, `tinker-pdf/form`, its
`version`, and `fields`; a field has its `name`, its `type`, where it is, what it
has and goes back to on a reset, its flags by the names ISO 32000 gives them, its
options with what each is exported as, and how it looks. What a choice field has is
said as form data says it, by what an option is exported as, or by its text where
none is exported as that:

```json
{"format": "tinker-pdf/form", "version": 1, "fields": [
  {"name": "person.town", "type": "combobox", "page": 0, "rect": [20, 60, 180, 80],
   "options": ["London", {"text": "Paris", "export": "PAR"}], "value": "PAR",
   "flags": ["Required"], "border": {"color": [0], "style": "inset"}},
  {"name": "size", "type": "radio", "value": "M", "buttons": [
    {"export": "S", "page": 0, "rect": [20, 20, 40, 40]},
    {"export": "M", "page": 0, "rect": [60, 20, 80, 40]}]}
]}
```

The function's own documentation lists every key. A key that there is none of, or
none of for a field of that type, is refused with its line, as is one that is
missing or there twice, so that nothing of a description is passed over. An icon
of a push button is an object of the document's, which a text has no name for: it is
given to the `NewField` that is read. `field_flags::named` lists the flags that a
field of a type may have, by those names.

**The fields of a form as a text.** `export(document, format)` writes every field,
and `import(text, format)` reads the names, the types and the values back, as the
`FormData` that another copy is filled with. Each `ExportFormat` says of a field its
name, its type as a description has it, its value as form data has it, what a reset
leaves it with, its flags by name, how many characters it takes, and what there is to
choose, as `choices` has it: the options with what each is exported as, or the states
that the buttons of a check box or a radio group turn on, by what `/Opt` calls them where
the states are only their places (12.7.4.2.3).

- `Csv` is a record for each field (RFC 4180), under the names of the columns. Several
  selections are a line each of their value, and so is each option.
- `Json` is the object that `fields_from_json` reads, so that a form can be made again of
  it: with where each field is, and not how it looks. What no field is made with is under
  keys which that refuses by their name rather than pass over, a value other than the one
  a reset gives and several widgets among them.
- `Xml` is an element for each field, with one in it for each value and each option.

`ExportFormat::of(text)` tells which of the three a text is
(`exports_re_import_to_the_values`, `a_form_is_made_again_of_its_export`).

**On the command line** (`tools/tpdf/src/forms.rs`). `tpdf forms list` prints a line for
each field with its type, its flags, what it has and what a reset leaves it with, and under
it what there is to choose; or, with `--csv`, `--json` or `--xml`, what `export` writes.
`tpdf forms export` prints the table of the copies it is given, in either text, and names
one that cannot be read or has no fields rather than print a table short of it
(`export_prints_the_facades_table`). `tpdf forms fill` fills a form with what each `--field
NAME=VALUE` gives, or with what a file has that `--data` names: an `.fdf` or an `.xfdf` file
is one copy's, and a `.csv` or a `.json` file is a table, whose rows are a file each,
`<stem>-NNNN.pdf` by the number of the row, or with `--join` one document, its names and its
outline as `merge` has them. Of an `.fdf` file all is put in, and a line says what the file
says to whoever sent the form, whether it is for another document, what of it the form has
no place for, how many pages it has made, what became of its annotations, how many fields,
annotations and scripts of the document do something from then on that the file has them do,
and what in it is not for the form (`fill_puts_in_all_that_an_fdf_file_says`,
`fill_adds_the_pages_of_an_fdf_file`). `--data-password` opens one that is encrypted, where
`--password` is the form's (`fill_opens_a_file_with_its_password`), and `--pages-from` names
the directory of the other files that it has pages of
(`fill_brings_in_the_pages_of_other_files`). A row that is
refused is named with the field and the reason, and the others are written, unless they are
to be joined (`a_row_that_is_refused_is_named`). `tpdf forms reset` performs a reset-form
action: of every field, of those that `--field` names, or with `--exclude` of all but those.
With `--calculate` either runs the calculations of the form before it saves, and each widget
that could not be drawn is named. Both save as every writing command does
([editing](editing.md)) and leave out what nothing names any more, so that what a field
showed before is not in the file.

`tpdf forms detect` prints a line for each place that the pages of a flat form leave to be
filled in: the name that a field there would have, what it is, its page, its rectangle and
the text that says what it is for; and one for each page that was not read, or not whole,
with the facade's reason. With `--out` it writes the form with a field made of each, named by
what was free (`forms_detect_prints_what_the_facade_finds`). It looks at every page, or at
those that `--page` or `--pages` names.

**Submitting a form** (`form_actions::submission`). What a submit-form action sends
(12.7.5.2) is made for the program that sends it: the engine opens no connection and reads
no file. `submission(editor, action, sender)` gives the URL, the method, the MIME type and
the body, whole, of the form as the editor has it, and what the action lists that no field
is. What the document does not say, a `Sender` does: where its file is, what the file at a
path holds that a field has, where the click was that set the action off, and what the server
calls the user. `submission_by` takes the four as arguments of its own, for a caller that has
no struct to put a closure in.

Sent are the fields that the action's `FieldSelection` has, by their qualified names,
without those whose flags say `NO_EXPORT` and those that have no name. One without a `/V` is
left out or, where the action's `empty_fields` says so, sent by its name alone; a box that
is not ticked and says so is sent as `Off`. Of a choice field go the export values of what is
selected. A push button is sent where the action lists fields, and its value is the look
of its widget, which FDF alone can have. A signature is no value that the data have: it is
in the document.

| `SubmitFormat` | What is sent, and as what |
| --- | --- |
| `Fdf`, where flags 3, 6 and 9 are clear | An FDF file, `application/vnd.fdf`: the values as `to_fdf` writes them, and of a push button its `/AP`, with a copy of all that this is drawn with but no page. `/F` is the document by the `Sender`'s name for it, all of it as it was opened (flag 14), or not there (flag 12); a path is written as a file specification, `C:\a.pdf` as `/C/a.pdf` (7.11.2.3), and a URL as one. `/ID` is the document's own. |
| `Html`, flag 3 | The names and the values escaped, `application/x-www-form-urlencoded` (HTML 4.01, 17.13): in the body or, with flag 4, by GET in the query of the URL, after what it has there. A field is there once for each value, and a button by what `/Opt` calls its state (12.7.4.2.3). The characters are those of the encoding that `/CharSet` names, or of UTF-8, which stands for UTF-16 too, and one that the encoding has not is written as `&#N;`. |
| `Xfdf`, flag 6 | The data as `to_xfdf` writes them, `application/vnd.adobe.xfdf`. |
| `Pdf`, flag 9 | The document, `application/pdf`, whatever else the action says: its own bytes, and after them the incremental update that has what was changed. |

Flag 4 asks for a GET, of an HTML form or of a document; all else goes by POST. A field for a
file (`FILE_SELECT`, 12.7.4.3) is in FDF the specification of the file, which is embedded
where the `Sender` gives its contents, and has no value in XFDF. In an HTML form it is the
file itself: the whole is then a `multipart/form-data` body, by POST
(`payloads_equal_their_computation`).

Five flags say what else goes along (`every_flag_shapes_the_payload`):

- Flag 5 adds to an HTML form where its widget was clicked, `name.x` and `name.y`, in whole
  units from the left of the widget's rectangle and down from its top. The name is the
  mapping name of the field, `/TM`, where it has one, and none where that is one space.
- Flag 7 puts the incremental update into an FDF file, `/Differences`, that has all of what
  was changed since the document was opened, a signature among it.
- Flag 8 puts the markup annotations of the document (12.5.6.2) into an FDF file, `/Annots`,
  each with its window, as `export_annotations` takes them out of it: comments, drawings,
  stamps, sounds and attached files, and no link, field or watermark. What a file cannot have
  of one is left out, as *Exchanging annotations* says. With flag 11 they are only those that
  the user made who sends them, whose `/T` is what the `Sender` calls that user, letter for
  letter. All of a group is its primary's, whatever the others of it have there. A reply is its
  author's, and names what it answers also where that does not go along.
- Flag 10 writes a date as 7.9.4 does, `D:YYYYMMDDHHmmSS`, as much of it as is given. What a
  field holds is one where the script that formats it or watches over what is typed there
  takes it for one, by a call of `AFDate_Format`, `AFDate_Keystroke`, the `Ex` of either,
  `util.printd` or `util.scand`; and it is read by the pattern given there. What is no date,
  or leaves open which year it is of, is sent as it is.

```rust
for action in document.actions_of(button) {
    if let Performed::Request(Action::SubmitForm(action)) = editor.perform(action) {
        let sent = submission(&editor, &action, &Sender { file: Some(path), ..Sender::default() })?;
        http.request(sent.method, &sent.url, sent.content_type, sent.body);
    }
}
```

**Importing data** (`form_actions::import_data`). An import-data action names an FDF file
(12.7.5.4), which the program that performs it reads and hands over: all that the file says
of the form is put into it, as `FdfFile::apply` does it, and a read-only field is given its
value too, whose flag bars the user and is there for a value that comes from elsewhere
(Table 221). It is no matter of all or nothing: `ImportedData` says which fields were filled
and which were changed otherwise, which names no field has, which fields do not take the
value that is there for them and so keep their own, what has no place in the form, and what
of the file is not read; and it has the file, with what that says to the host. What a server
answers a submission with is imported the same (`reset_and_import`), and what one copy of a
form sends goes into another (`what_is_submitted_goes_into_another_copy`). `import_file`
does it with a file that is read already, such as one whose actions were taken out, or one
that was opened with its password.

**Spell checking** (`tinker_pdf::spelling`). `spelling::of(&document, &dictionary)` finds the
words in the values of a form's fields that a dictionary of the host's does not know, and
`spelling::over(&editor, &dictionary)` finds them in a form that is being filled. A
`Dictionary` says whether it knows a word in a language: a set of words is one, and so is a
closure, and the engine has no words of its own. What is checked is what people type, which
is the value of a text field and that of an editable combo box where it is none of the
options, and not a password, the path of a file, or the value of a field with the
DoNotSpellCheck flag (12.7.4.3 Table 228, 12.7.4.4 Table 230). Each value that has such words
is a `Misspelled`: the field's name with its widgets, the value, and the words by their bytes
in it, in its order (`fields_flag_exactly_the_planted_misspellings`). After those are the
words of the document's comments ([editing](editing.md)).

A word is what the default word boundaries of Unicode make one (UAX #29), where it has a
letter in it. One with a digit is none that a dictionary is asked for, and neither is what is
in the address of a page, of a mailbox or of a file, or text of a script that is written
without a space between its words. A word that the dictionary does not know as it stands is
asked for as a list of words may have it: in small letters where a sentence or a heading may
be why it has capitals, without a soft hyphen and with a typewriter's apostrophe and hyphen,
with a letter and the marks on it as one character, and with the full stop after it. Of one
with a full stop, a colon or a low line inside it, each part is; and the words that hyphens
join, as one. The language that the dictionary is asked in is the one that the value says
inside itself (7.9.2.2), or else the `/Lang` of the field's widget, or else the document's
(14.9.2). `spelling::misspelled(text, language, &dictionary)` checks any text by the same
rules, such as one that is being typed.

**Transactions.** `DocumentEditor::transaction` snapshots the editor's
whole mutable state — overlay, deletions, page order, trailer entries and the
object-number counter — runs a closure, and restores everything on `Err`. A closure
rather than a begin/commit/rollback triple because the failure it prevents
is silent: there is no way to leave the scope without either committing or
rolling back. It nests, the snapshot copies nothing (what has been edited is
shared until it is written again, and the document underneath is immutable
behind an `Arc`), and the counter is
restored so a failed edit does not grow the next saved file — at the stated
cost that an `ObjRef` allocated inside a rolled-back transaction is void.
`set_field_values` is the all-or-nothing multi-field apply built on it: the
first refusal rolls back every field before it and returns a
`FillRejection` naming which field and why.

**Damage.** 12.5.2 Table 164 makes `/Rect` required for every annotation,
so a widget without one is a damaged file. Ruling 2 degrades rather than
fails — the value is written and every drawable widget is drawn — and
ruling 10 forbids the degradation to be silent: each undrawn widget comes
back as a typed `SkippedWidget` naming the object. A caller that wants
all-or-nothing over that too checks `skipped.is_empty()` or uses
`set_field_value`, whose `bool` is true only when the field applied whole.

**Calculations.** `recalculate()` runs the `/AA` `/C` actions in `/CO`
order (12.7.2 Table 218), then any remaining calculating field in document
order, one pass, each action at most once. Scripts run through a
hand-rolled ECMAScript subset (`crates/tinker-pdf-cos/src/script.rs`) that is PDF-free behind
a two-method `Host`: numbers, strings, arithmetic, comparison, logical and
conditional operators, `if`/`else`, `var`, `while` and C-style `for`,
blocks, `return`, arrays, member access, indexing, calls, the `event`
object, `getField`, calls to the document's own helpers (7.7.4, under policy), and
the Acrobat helpers `AFSimple_Calculate`,
`AFNumber_Format`, `AFPercent_Format`, `AFDate_Format` and
`AFSpecial_Format` (12.6.4.16 Table 217; `/JS` is read in both its string
and stream forms, 7.3.8). Every write a script makes lands in a staging map
— visible to later scripts, which is what makes `/CO` order mean something,
invisible to the document — and the pass applies through
`set_calculated_values`, the same all-or-nothing door, where ReadOnly binds
the user and not the document's own action. Any script that cannot run
refuses the whole pass: running nine scripts and skipping the tenth is a
document whose totals disagree with its inputs. A cascade cycle terminates
by construction — one pass, no re-entry — and the one place that rule and a
full fixed-point disagree is reported in `Recalculation::cascades_cut`.

A hostile script terminates under three independent bounds, because none
substitutes for another: **depth** (parse nesting capped at 32, which also
bounds the evaluator's stack), **work** (every statement and expression
node charges a step — 20 000 per script, 200 000 per pass, so a document
cannot multiply per-script caps by carrying more scripts), and **size**
(64 KiB per script, 4 MiB of source per read of the document, 16 384 tokens,
8 192-byte strings, 1 024-entry arrays, 256 variables, 4 096 calculating
fields).

**The 4 MiB is one total, not three.** A document keeps its scripts in three
places — the field tree's `/AA`, `/Names /JavaScript` and the catalog's
`/AA` — and `ScriptBudget` is one total across them, as a value the caller
carries: `fields_within`, `document_scripts_within` and
`catalog_scripts_within` spend one between them, in that order (the order is
fixed because which scripts come back as source and which as
`Script::Oversize` depends on it, and determinism is a contract — ruling 4).
`script_summary` — the one call that reads all three surfaces —
threads one. The bare `fields`, `document_scripts` and `catalog_scripts` are
each **one read of one surface** and each start from the full total; a caller
that reads more than one and wants the document's answer threads a budget.
A budget living inside `CosDocument` would make reading a document mutate it
and the same document read twice answer differently. The catalog alone holds
at most 320 KiB: 12.6.3 Table 200 defines five triggers, at 64 KiB each.

**A form's own helpers resolve** (7.7.4). `/Names /JavaScript` is where
a generated form keeps the functions its `/AA /C` scripts call. Under a
policy that allows
`Trigger::Document`, every document-level source is read into a **name table
of function definitions and nothing else**, and the table is consulted after
every builtin, so a document cannot redefine `getField` by declaring a
function of that name. Anything at document scope that is not a definition is
`ScriptError::NotADefinition`, named and refusing rather than skipped: a
skipped statement builds a table silently missing whatever it would have
defined.

Definition is document scope's production alone. `function` is reserved
everywhere a *field* script is parsed, so a calculate action can **call** a
helper and never declare one — one place declares,
and it is the one the policy gates. A helper's body is read by the same
statement productions a calculate action's is, so nothing the subset excludes
can arrive through one. Recursion is refused by name
(`ScriptError::Recursion`) rather than bounded by a counter, direct or
mutual; a chain is therefore at most as long as the table has distinct
functions, which `MAX_SCRIPT_FUNCTIONS` caps at 256. Work is the pass's own
budget: a helper that does not terminate cheaply stops the pass. Each call
gets a fresh frame holding its parameters, so a helper can neither read nor
overwrite its caller's locals; missing arguments are `undefined` and extra
ones are dropped.

Denying `Trigger::Document` gives an **empty table**, not a refusal, and the
distinction is deliberate: a document-level script is not something the pass
is asked to run but a resource it may consult, and refusing would make every
form carrying a `/Names /JavaScript` block uncomputable under the default.

**Keystroke and validate need an event, so they are entry points rather
than something a pass fires.** A calculate action runs against the document as
it stands; a keystroke action runs against what is being typed, where the
caret is, and whether this is the commit at the end — three facts a host has
and a reader does not — and a validate action runs against a value somebody
committed. `DocumentEditor::keystroke(field, event, policy)` and
`DocumentEditor::validate(field, value, policy)` take an event a host built
and answer an `EventVerdict`: `Accepted(text)` — which for a keystroke is
`event.change` as the script left it, because a keystroke action rewriting
what is being typed is how every digits-only field in the wild works — or
`Refused`. A refusal is the action **working**, never an error: a form that
rejects a date in the wrong century is doing its job, and `CalcError` is
reserved for scripts that could not run at all. A field carrying no action of
that class accepts, under every policy, because there is nothing to consult.
Both run against the read-only host a format action gets, so an event script
that tries to write a field is `ScriptError::FieldRefused`.

**A computed value goes through its own validate action** (12.7.2), at the
last moment in the pass when nothing has been written. A refusal aborts the
**whole** pass — `CalcError::Invalid`, naming the field and the value —
because a form whose validation rejects one total and whose other nine were
written anyway is a document that disagrees with itself. Under a policy that
denies validation the pass still runs and `Recalculation::refused` names every
field it wrote **without** checking: ruling 10 applied to a check rather than
a repair, since a pass that silently skipped a form's own validation reads
exactly like a pass over a form that has none.

**Two strings compare as strings** (11.8.5). Both operands strings compares
by code point; anything else is arithmetic, which is what keeps
`getField('a').value > 500` meaning what it says. Comparing two strings by
number would break the commonest keystroke script there is —
`event.change >= '0' && event.change <= '9'`, under which `'!'` would be
`NaN`, every comparison against it false, and a digits-only field would
accept everything.

**The format string cannot reach `/V`, and a type says so.** 12.7.3.3 keeps
a field's value and its appearance apart, so `formatted_value` returns a
`DisplayString`: a newtype with no `Deref`, no
`Into<String>` and no constructor outside `calc.rs`, and every door into the
document — `set_field_value`, `fill_field`, `set_field_values`,
`set_calculated_values` — takes `&str`, which one of these cannot be spelled
as. `editor.set_field_value(name, formatted)`, which would write a `/V` of
"GBP 1,234.00", does not compile. `DisplayString::text` is the way out and is
deliberately a spelling
rather than a coercion: a caller who wants the characters writes `.text()`,
and one who writes `.text()` into `/V` has made a decision a reviewer can
see. What the type removes is the mistake nobody makes on purpose.

**Which scripts run is a policy, and it is a type**
([design/form-script-policy.md](../design/form-script-policy.md) carries the
reasoning and the alternatives that were rejected). `ScriptPolicy` names
the six trigger classes a document's scripts arrive under — `Calculate`
(`/AA` `/C`), `Format` (`/F`), `Keystroke` (`/K`), `Validate` (`/V`),
`Document` (`/Names /JavaScript`, 7.7.4) and `Catalog` (12.6.3 Table 200's
`WC WS DS WP DP`) — and says which of them this host allows to run. Deny by
default, with two exceptions: `Calculate` and `Format` are allowed, so
`recalculate()` and `formatted_value()` run the calculate and format actions
a form carries; the other four are denied, so a host runs the rest of a
document's program text only by allowing it.

A denied trigger is a **named refusal**, never a silent skip:
`CalcError::Refused` carries the trigger and the field or script that
carried it (ruling 10), because a pass that quietly ran nothing is
indistinguishable from a form with no scripts in it. It is raised only
against a script that is *there* — a form with no calculate action
recalculates to the same empty answer under every policy, since refusing an
absent script would collapse "this host does not run calculations" into
"this document has none". **A build without the feature `scripts`**
([architecture](../architecture.md), *What a build leaves out*) has nothing to run a
script by and answers every policy so, its message naming the feature
(`a_script_that_nothing_runs_is_refused_by_name`); the script itself is read, written
and reported as it is in any other.

`recalculate()` and the free `calc::formatted_value` run under
`ScriptPolicy::default()`; `recalculate_under()` and
`calc::formatted_value_under` take one. Nothing recalculates automatically —
when a calculation runs is host policy, so `recalculate()` is an explicit
call.

**The policy, in full.** What each trigger gates, what it is by default, and
what a host gets by changing it.

| Trigger | Where the script lives | Default | Allowed | Denied |
| --- | --- | --- | --- | --- |
| `Calculate` | a field's `/AA /C` (12.6.3 Table 198) | **allowed** | `recalculate()` runs the `/CO` order and applies the result, all or nothing | `CalcError::Refused`, naming the first calculating field — nothing is written |
| `Format` | a field's `/AA /F` | **allowed** | `formatted_value()` answers a `DisplayString` no write door will take | `CalcError::Refused`, naming the field |
| `Keystroke` | a field's `/AA /K` | denied | `DocumentEditor::keystroke(field, event)` answers an `EventVerdict` for an event the host built | `CalcError::Refused` — there is no implicit path to reach it, so nothing else changes |
| `Validate` | a field's `/AA /V` | denied | `DocumentEditor::validate(field, value)`; and a computed value is checked before it is committed (12.7.2), a refusal aborting the whole pass as `CalcError::Invalid` | the pass still runs, and `Recalculation::refused` names every field it wrote unchecked |
| `Document` | `/Names /JavaScript` (7.7.4) | denied | the sources are read into a `ScriptScope` of **function definitions only**, and a field script calling one resolves | the table is empty, so a call to a helper is `ScriptError::UnknownName` — a refusal here would make every form carrying such a block uncomputable |
| `Catalog` | the catalog's `/AA` (12.6.3 Table 200) | denied | **nothing**. No entry point in this build runs a catalog action | nothing. Declarable and inert — see below |

`Trigger::Catalog` is the one row with no consumer, and it is written down
rather than left to be discovered. `WC`, `WS`, `DS`, `WP` and `DP` are
will-close, will-save, did-save, will-print and did-print; every one needs an
event a document reader has no notion of, and none of them is document-open,
which is the one `/Names /JavaScript` covers. The bit exists because it names
a real trigger class a host has to be able to deny and because the projection
onto the C ABI is 1:1 (ruling 11). `form_document_scripts.rs`'s
`allowing_the_catalog_trigger_changes_no_answer` is the assertion that says
so, so that a guard holding nothing is an asserted fact rather than an
assumption.

**Scripts and actions put into a document.** `DocumentEditor::set_actions(&place,
&actions)` has an `ActionPlace` (`tinker_pdf::form_actions`) set off one action or several,
one after the other (12.6.2), instead of what it did, or with none nothing at all. The places
are those of 12.6.3: the document opened (`/OpenAction`), or closed, saved or printed (the
catalog's `/AA`, by a `DocumentEvent`); a page opened or closed (its `/AA`, by a
`PageEvent`); what is done to a field (its `/AA`, by a `FieldEvent`, and for an event of an
annotation that of each of its widgets); an annotation activated (the `/A` of a link, a
widget or a screen, a link's `/Dest` going with it, and a link always doing something); and
what else is done to a widget or a screen (its `/AA`). An action is any `Action` the engine reads, written as the table of its
type has it, so what is written is read back as it was given. One that says less than its
type asks for is refused by the entry it has not (`UnwritableAction`), and so is an action
that is no script where the tables have a script alone: at the catalog's events, and at the
keystroke, the format, the validation and the calculation of a field. A field that comes to
be calculated is the last in the form's `/CO`, and one that is calculated no more is out of
it. A dictionary of actions that several pages or fields have stays as it is for the others,
and an action that nothing has any more is deleted: a rewrite has none of it, and a save that
appends leaves it in the revisions before (`what_is_replaced_is_out_of_the_document`).

`set_document_script(name, source)` has the document run a script as it is opened (`/Names
/JavaScript`, 7.7.4) in the place of the one it has under the name, if there is one,
`remove_document_script(name)` takes it out, and the editor's `document_scripts()` lists
them as it has them. They are run in the order of their names, and what functions they
define is there for every other script. Nothing is run as it is set, and nothing is said of
a script that the engine's own interpreter has no way to run: that is told when it is run.

**Finding the fields of a flat form** (`tinker_pdf::form_detect`,
[design/form-detection.md](../design/form-detection.md)). A flat form is a page to be
filled in by hand, and the file has no field for what it asks. `Page::detected_fields()`
finds the places it leaves, from what the page draws alone: a box to write in, the room
under or after the caption of a box, a line to write on, a comb with the number of its
cells, and a square to tick. A box is the same box whether it is one stroked rectangle,
four lines, four thin filled rectangles, a light ground on a tinted one, or drawn by a
form XObject, its corners rounded or not; and a line, a comb and a square may be drawn
with underscores, dots and characters. Each place is given in default user space with the
way it is written in, on a page that is turned, whose crop box begins anywhere, or whose
text runs from the right or down the page. They are listed in rows down the page.

Each place has the text that says what it is for, by where that stands and in the order the
page is read: before it, over it, in its box, under a line, after a square to tick, or in a
grid the texts of its row and of its column together, *Apples Quantity*. It is read whole
where it goes on over several lines, and a square's has the question that it answers in it,
*Married? Yes*. From it the place has a name for a field, its letters and digits in whatever
script they are in, `first_name`, that no other place of the page has and no field of the
document.

What looks like such a place and is none is told apart by what the page has beside it: the
cell of a table by the values of its column, a separator and an underlined word by what
stands on the line and round it, and a frame, a panel, a chart's bars and its keys, a
sample of a colour, and what is hidden or cut away by what is drawn there. A place that a
widget stands on already is not found again. Nothing is changed by looking, and everything
here is inferred: a page that leaves a box for its looks alone may have it taken for a
place, and the design states how often it has to be right.

`form_detect::create_fields` makes form fields of the places that a caller has looked
through, all of them or none, as `DocumentEditor::add_fields` does: a text field, of several
lines where a place has room for them, a comb of as many characters as it has cells, or a
check box that draws its mark alone. What is filled in runs the way its place is written in,
a comb's characters each in its own printed cell. A name that something has by then, as a
field of another page that asks for the same may, is followed by the next number that is
free, and the answer says what each field was named.

## API

On `Document`: `form_fields()` returns the typed `Field` model —
`name`, `kind`, `value`, `default`, `flags` (with `is_read_only()` /
`is_required()`), `widgets`, `options`, `selected`, `top_index`, `max_len`,
`rich_value`, `default_style`, `default_appearance`,
and `scripts` (a `FieldScripts` of the four `/AA` sources, each a
`Script::Source` or `Script::Oversize`). `Field::{exported_value,
exported_default}` are what form data have of one, `export_of` is what an option
of it is exported as, and `option_of` and `option_exported_as` find the option of
a text and of an export value. `field_look(widget)` and `button_face(widget)` read
how a widget looks and what a push button shows. `calculation_order()`,
`document_scripts()` and `catalog_scripts()` surface `/CO` and the
document's own scripts; `script_summary()` counts what those walkers see —
the fields' `/AA` scripts, `/CO`, `/Names /JavaScript` and the catalog's
`/AA` — for a caller that has to warn before filling; reading a script runs
nothing. It is a form's count, **not every script a document carries**: it
does not look at `/OpenAction`, a page's `/AA`, an annotation's `/AA` or
`/A`, an outline item's `/A` or an action's `/Next` chain, all of which a
viewer runs. `DocumentEditor::sanitise` sweeps every object for that reason
([editing](editing.md)). Each of the
three has a `_within` sibling taking a `ScriptBudget`, for a caller reading
more than one surface under one total. `page_templates()` lists the document's
`PageTemplate`s, and a `DocumentEditor`'s its own.

Mutation goes through `Document::editor()`, a `DocumentEditor`:
`add_field`, `add_fields`, `unique_field_name`, `spawn_page`, which answers a
`SpawnedPage` or a `SpawnError`, `fill_field`, `fill_rich_text`, `set_field_values`,
`set_field_value`, `set_checkbox`, `select_radio`, `select_options`, `reset_form`,
`reset_fields`, `perform`, `set_actions`, `set_document_script`, `remove_document_script`,
`transaction`, `recalculate`, and `set_calculated_values` for a host that computes values
itself.
`add_field` takes a `NewField` — a fully qualified name, a `NewFieldKind`
(`Text`, `Checkbox`, `Radio` with its `RadioButton`s, `Choice`, `ListBox` and
`ComboBox` with their `ChoiceOption`s, `PushButton` with its `ButtonFace`, `Signature`)
carrying the page, the `Rect` and the initial value, the caller's `/Ff` bits, a `/DA`
font size and a `FieldLook` — and answers the terminal field's `ObjRef` or an
`AddFieldError`; `add_fields` takes any number of them and answers with as many, or with
an `AddFieldRejection` that names the first refused. The facade re-exports them all, and
`Rect` with them.

Form data lives in the facade module `tinker_pdf::form_data`: `read_fdf(bytes)`,
`read_xfdf(bytes)`, `FormData::{from_fields, to_fdf, to_xfdf}`, `apply(editor,
&data)`, the types `FormData`, `FieldData`, `FormDataWarning` and
`FormDataError`, and the readers' budget `MAX_FORM_DATA_BYTES`. A whole FDF file
is `FdfFile::{read, read_with_password, to_fdf, apply, is_for, remove_actions}`,
with an `FdfField` for each field that it says something of beside a value, its
`FdfOption`s, `ButtonLooks`, `FlagChange`s, `IconFit` and `FieldEvent`s,
`FdfScripts`, an `FdfNamedFile` for a file that it names or has within, whose
bytes are `FdfData::{read, is_encrypted, read_with_password, checksum}`, an
`FdfObject` for an action or a look, which `FdfObject::new` takes from any
document, and the `AnnotationData` of its annotations. A page of it is an
`FdfPage` of `FdfTemplate`s, each of an `FdfNamedPage` as is the look of a
button that is a page. Applying one answers with `AppliedFdf`, which has an
`AddedPage` for each page with its `AddedTemplate`s and an `UnplacedPage` for
each that is not there, with its `PagePlace` and a `PageError`, and an
`ImportedAnnotation` for each annotation; or with an `FdfRejection`.
`FdfFile::apply_with` asks a `HostResources` for the other files that its pages
are in. Values and the creation of fields cross the C ABI and every binding
([bindings](bindings.md)): `add_field` as four calls, for the kinds `Text`,
`Checkbox`, `Radio` and `Choice` (`tpdf_editor_add_text_field`, `_add_checkbox`,
`_add_radio_group`, `_add_choice_field`), and form data as an owned
`TpdfFormData` — read from FDF or XFDF, taken from a document, or built a field
at a time; written back as either; applied with `tpdf_editor_apply_form_data` —
with a reader's or writer's refusal as `TpdfStatus::FormDataRefused` (17).

```rust
let data = form_data::FormData::from_fields(&document.form_fields());
let xfdf = data.to_xfdf()?;                      // or data.to_fdf()
let mut editor = other.editor();
form_data::apply(&mut editor, &form_data::read_xfdf(xfdf.as_bytes())?)?;
```

```rust
let mut file = FdfFile::read(&bytes)?;
if file.is_for(&document) == FdfMatch::Other {
    ask_whether_to_go_on();
}
file.remove_actions();                           // of a file from nobody that is known
let done = file.apply(&mut editor)?;
for unfit in &done.unfit { eprintln!("{unfit}"); }
```

The annotations of a file are in the same module: `export_annotations(&editor,
&AnnotationExport)`, which answers with `ExportedAnnotations`, `read_fdf_annotations(bytes)`,
`read_fdf_annotations_with_password(bytes, password)` and
`import_annotations(&mut editor, &data, &AnnotationImport)`, which answers with an
`ImportedAnnotation` for each, its `ImportOutcome` and the reference that it has in the document.
`AnnotationData::{annotations, len, is_empty, refused, remove_actions, to_fdf, to_fdf_with}` read,
change and write what is between them, each an `ExchangedAnnotation` with its page and the name of
what it answers.

```rust
let exported = form_data::export_annotations(&reviewed.editor(), &AnnotationExport::default())?;
let file = exported.data.to_fdf();
let mut editor = original.editor();
let data = form_data::read_fdf_annotations(&file)?;
for one in form_data::import_annotations(&mut editor, &data, &AnnotationImport::default())? {
    if let ImportOutcome::Refused(why) = one.outcome {
        report(one.page, one.kind, why);
    }
}
```

Filling by the batch lives in `tinker_pdf::form_batch`: `FormTable::{from_csv, from_json,
push, push_copy, to_csv, to_json, columns, len, is_empty, row}`, `fill(&template, &data)`,
`fill_file(&template, &file)` of a whole FDF file and `fill_file_with(&template, &file,
&mut files)` with a host to ask for others, `fill_each(&template, &table)`,
`join(copies, options)` with the merge's own `MergeOptions`, `fields_from_json(&text)`,
`export(&document, format)` and `import(&text, format)` with an `ExportFormat`,
`choices(&document, &field)`, the types `Filled`, `Joined` and `JoinedCopy`, and the errors
`ImportError`, with its line and its `ImportDefect`, `ExportError` and `JoinError`.

```rust
let table = FormTable::from_csv(&text)?;
for copy in fill_each(&template, &table) {
    let mut copy = copy?;
    copy.editor.recalculate()?;
    let bytes = copy.editor.save(&WriteOptions::default());
}
```

The places of a flat form are found by `Page::detected_fields()`, which answers with
`form_detect::DetectedFields`: each `DetectedField` has its `DetectedKind` (`Text`, `Comb` or
`CheckBox`), its rectangle, its turn, its label where the page has one, and a name. A
`DetectionWarning` says what was not read. `form_detect::create_fields` makes the fields and
answers with a `CreatedField` for each, or with the `AddFieldRejection` of the first that is
refused.

```rust
let mut editor = document.editor();
for index in 0..document.page_count() {
    let Some(page) = document.page(index) else { continue };
    for made in create_fields(&mut editor, index, &page.detected_fields().fields)? {
        println!("{}", made.name);
    }
}
```

What an action sends is in `tinker_pdf::form_actions`, beside what the actions of a document
say ([document model](document-model.md)): `submission(&editor, &action, &sender)` with a
`Sender`, the `Submission` it makes and a `SubmitError`. So is what one takes in:
`import_data(&mut editor, &bytes)`, which answers with `ImportedData`, or with the
`FormDataError` of a file that is no FDF file, `import_file(&mut editor, file)`, and
`import_file_with(&mut editor, file, &mut files)` with a host to ask for others.

Spell checking lives in `tinker_pdf::spelling`: `of(&document, &dictionary)`,
`over(&editor, &dictionary)`, `of_page(&page, &dictionary)` and `over_page(&editor, page,
&dictionary)` for the comments of a page, `misspelled(text, language, &dictionary)`, the
trait `Dictionary`, and the types `Spelling`, `Misspelled` and `Place`.

```rust
let known: HashSet<String> = my_words();
for text in spelling::of(&document, &known).texts {
    for word in &text.words {
        println!("{:?}: {}", text.place, &text.text[word.clone()]);
    }
}
```

`recalculate_under` takes a `ScriptPolicy`; `formatted_value`, `keystroke`
and `validate` take one too, and are the format event and the two event entry
points. The free functions behind them are
`tinker_pdf_cos::calc::{formatted_value, formatted_value_under, keystroke,
validate}` — the last two are reached module-qualified rather than from the
crate root, because that root already has a `validate` and it is the strict
structural validator. The facade re-exports `FillError`, `FillRejection`,
`SkippedWidget`, `WidgetDefect`, `CalcError`, `Recalculation`, `ScriptError`,
`ScriptPolicy`, `Trigger`, `ScriptScope`, `ScriptBudget`, `Keystroke`,
`EventVerdict` and `DisplayString` (ruling 11).

**Across the C ABI** ([bindings](bindings.md)), 1:1 and with no logic of its
own: `tpdf_editor_recalculate`, `tpdf_editor_formatted_value`,
`tpdf_editor_keystroke` and `tpdf_editor_validate`, with the pass's four
lists behind `tpdf_recalculation_*` and freed by
`tpdf_recalculation_free`. The policy crosses as a bitmask of the
`TPDF_SCRIPT_*` constants — a bitmask rather than a struct of six `int`s,
because a struct is ABI a later trigger class could not be appended to.
Bits this build does not define are ignored rather than refused, so a host
compiled against a later header gets this build's answer. A script that
would not run, and a policy that would not let it, are one status:
`TpdfStatus::ScriptRefused` (15), because from a caller's side both mean
nothing was written; which script and why crosses through
`tpdf_last_error_message`, since a status code cannot carry a field name and
inventing seven codes for seven refusals would be a vocabulary the facade
does not have. **A refusal from a keystroke or validate action is not one of
them**: that is `Ok` with `*out_accepted` zero, because a form saying no is
the form working.

```rust
let doc = Document::open(bytes)?;
let mut editor = doc.editor();

// All of these fields land, or none of them do.
editor.set_field_values(&[("net", "100"), ("rate", "0.2")])?;

// /CO order; Err means nothing was written, and names the field.
let pass = editor.recalculate()?;
for (name, value) in &pass.changed { /* regenerated appearances */ }
for skip in &pass.skipped { /* a widget with no /Rect, by object */ }

let bytes = editor.save(&WriteOptions::default());
```

## Refused by name

| What | Typed variant | Why (one line) | See |
| --- | --- | --- | --- |
| `eval`, `try`, `switch`, `for...in`, `typeof`, `delete`, `with`, `class`, `let`/`const`, `import`/`export`, regular expressions, object literals, prototypes — and `function` anywhere but document scope | `ScriptError::Syntax` — each word reserved and refused outright | a construct silently approximated is one rename away from running it | [ROADMAP](../ROADMAP.md) FJ-01…FJ-03f |
| Anything at document scope that is not a function definition | `ScriptError::NotADefinition`, naming the `/Names /JavaScript` key through `CalcError::DocumentScript` | a skipped statement builds a name table silently missing what it would have defined | — |
| A document-level helper that calls itself, directly or through another | `ScriptError::Recursion` | a depth cap makes the answer depend on a number nobody can predict from the file — the cascade rule's argument | — |
| More than 256 document-level functions | `ScriptError::TooManyFunctions` | a name table is a lookup scanned per unknown name, so a document-controlled count of them is document-controlled work | — |
| `app.*` and `console.*` | inert stubs; assigning a stub's result to a field is `ScriptError::NotStorable` | a stub's result must never become a field value | [ROADMAP](../ROADMAP.md) FJ-12, FJ-13 |
| A name or member outside the subset | `ScriptError::UnknownName` / `ScriptError::UnknownMember` | a calculation that guesses is a form that lies | — |
| A script that does not terminate cheaply, or outgrows the size caps | `ScriptError::OutOfSteps` / `TooDeep` / `TooManyTokens` / `StringTooLong` / `ArrayTooLong` / `TooManyVars` | three independent bounds — depth, work, size — because none substitutes for another | — |
| Script source past 64 KiB, or past what one read of the document has left of its 4 MiB `ScriptBudget` | `Script::Oversize(len)`; running it is `ScriptError::TooLong` | truncated source means something different from what the file says (ruling 10) | — |
| More than 4 096 calculating fields in one pass | `CalcError::TooManyFields` | refused rather than truncated, for the same reason a failing script refuses the pass | — |
| A value the field will not take — over `/MaxLen`, not an option, several for a field that takes one, ReadOnly against a user write, a button state no widget offers | `FillError::ValueRefused` (in a multi-field apply, `FillRejection` names the field) | refusing beats truncating, which hides a data error in a file that looks filled | — |
| The rest of a field tree past `MAX_NEST_DEPTH` levels, `MAX_PAGES` fields or `MAX_FIELD_BYTES` of their names, values, options and default appearances, or whose fields list each other in more ways than `MAX_KIDS_FOLLOWED_AGAIN` lets a walk follow | `WarningKind::FieldTreeTruncated` | bounded truncation beats an unbounded walk over hostile input | [ruling 1](../rulings.md) |
| Creating a field under a name that a field or a group of them has, or beneath a terminal field | `AddFieldError::NameTaken` / `AncestorIsTerminal` | two fields answering to one name are one field a filler cannot address; a terminal field's kids are widgets | — |
| Making a page of a template that the document does not have, or past its end | `SpawnError::NoSuchTemplate`, `PastTheEnd`, nothing written | a template is found by the bytes of its name | 12.7.7 |
| Making a page whose fields would be under one that is there to fill in, such as one called `P5` | `SpawnError::NameTaken`, naming it, nothing written (`a_page_that_cannot_be_made_is_refused`) | a terminal field's kids are widgets | 12.7.3.2 |
| A part for a page that is made of a template in the structure tree and in the articles the template is in | it has none: what it draws is claimed by no element, and no bead is on it | an element and a bead are of one page, and the template's are the template's | 14.7, 12.4.3 |
| Making a page of a template by `spawn_page` with its fields under the names they have there, or laid over a page that is there | not offered: an FDF file has the first made (`FdfTemplate::is_renamed`) | two fields of one name are one field, so that the page has none of its own; and a page is laid over another by `overlay` ([editing](editing.md)) | 12.7.3.2 |
| A named page of an FDF file that is in a file which needs a password | `PageError::NeedsPassword`, naming the file | an FDF file has no entry for one, and a host that knows it can answer with the file decrypted | 12.7.7.3.3 |
| What an FDF file says of a page that it has for the document (`/Info`, Table 248) | `FdfPage::info`, for the host to read; nothing is written of it | the standard says that it is information about the page, and of no entry in it | 12.7.7.3.3 |
| Creating a field whose flags decide a different kind, or a list box marked editable | `AddFieldError::FlagsContradictKind` | Radio, Pushbutton, Combo and Edit are what `NewFieldKind` says, and a second answer to that question is a field that reads back as something else | — |
| Creating a comb without a greatest length, or one that is multiline, a password or a file's name | `AddFieldError::FlagsContradictKind` | 12.7.4.3 Table 228 has the flag on no other field, and a reader is free to draw such a one as no comb | — |
| A rich text string that is given to a field of plain text | `FillError::ValueRefused` | `/RV` says a value only where the field's flags have it be rich text (12.7.3.4), so nothing would show it | — |
| Drawing the rich text of a comb, or of a field whose `/DA` names a font that writes columns | `WarningKind::RichText` with `RichTextFault::Unset` against the field, and its value is drawn | a comb has a cell for each character and a column none for lines, and XHTML is laid out in lines | 12.7.4.3 |
| Creating a list box that starts with an option it does not have, or with several where it takes one | `AddFieldError::SelectionUnusable` | a value that names no option reads back as one that was never chosen | — |
| A button export value that is empty, `Off`, repeated, or not a name | `AddFieldError::ExportUnusable` | 12.7.4.2.3 reserves `Off`, and two buttons answering to one state are one button | — |
| XFDF beyond the commonly documented core — annotations, identifiers, rich text | `FormDataWarning::NotRead`, naming the element and the field | ISO 19444-1 was not available to this build, and a skipped construct would read as one that was not there | — |
| What an FDF file says of a field that has no place for it — the options of a check box, the looks of a text field, the default appearance of one option | `UnfitEntry`, naming the field and the entry; the rest of the file is put in | the entries are each for a field of one kind (Table 246), and written elsewhere would be read as something else | 12.7.7.3.2 |
| A link, a movie, a widget, a printer's mark, a screen, a trap network, a projection or rich media in an FDF file, taken out of a document or read | `AnnotationRefusal::Subtype`, in `ExportedAnnotations::left` or `AnnotationData::refused` | Table 243 has an FDF file hold none of the first six, and does not list the other two | 12.7.7.3.1 |
| An annotation of an FDF file that says no page, or one that the document does not have or that goes nowhere in it | `AnnotationRefusal::NoPage`, `NoSuchPage`, `Nowhere` | what it is about is on no page that is known | 12.7.7.3.4 |
| That an annotation is gone since a revision, in an FDF file of what changed | `ExportedAnnotations::removed`, by its page and its place in the revision | the file has annotations and no word for one that there is none of | 12.7.7.3.1 |
| What changed since a revision that the document does not have | `FormDataError::NoSuchRevision` | everything would be new | — |
| A document's annotations taken out, or a file's put in, while the document is locked | `FormDataError::Locked`, nothing written; of a whole file `FdfRejection::Annotations` with that, or `ImportedData::annotations_refused` | what they say is encrypted | — |
| An FDF file that is encrypted for the holders of certificates or by a handler of its own, or within another by a revision other than 1 | `FormDataError::UnsupportedEncryption` | no password opens the first two, so that asking for a better one leads nowhere; and revision 1 is the only one there is | 7.6.5, 12.7.7.3.1 |
| An FDF or XFDF that asks for more than 64 MiB of names, values and warnings | `FormDataError::TooLarge` (`MAX_FORM_DATA_BYTES`) | each copy repeats something the file says once, so a small file can ask for terabytes; part of a form's data imports as a different form | [ruling 1](../rulings.md) |
| An entry with no name, read or imported — no `/T` or `name` anywhere up its tree | `FormDataWarning::Unnamed` when read; `FillError::NoSuchField` from `apply` | `""` addresses whichever of the document's nameless fields comes first, not the one the data meant | — |
| A value XML 1.0 cannot carry, written as XFDF | `FormDataError::NotRepresentable`, naming the field | written any other way it would come back different; FDF carries it | — |
| A table to fill a form from with a row of more values than there are columns, or fewer, a field that has no name or is there twice, or a list in a list | `form_batch::ImportError`, with the line and an `ImportDefect` | there is no telling which field a value is for, and a copy filled with another's is worse than none | — |
| A table of more than 2^26 values, a row having one for each column, or of more than 64 MiB of its fields' names | `ImportDefect::TooLarge`; `FormTable::push` answers `false` and adds nothing | a row may be two characters and a group's name is in that of each of its fields, so a small text can ask for terabytes | [ruling 1](../rulings.md) |
| A description of a form with a key there is none of for a field of its type, or without one that is needed, or a value that is not of its key | `form_batch::ImportError`, with the line and an `ImportDefect` | what is passed over would be a form other than the one described | — |
| The fields of a form read back from a text that says no name or no type of one, or a type there is none of | `form_batch::ImportError`, with the line and an `ImportDefect` | a value is a text, a state or a list by the type of its field | — |
| A form with a character XML 1.0 cannot carry, exported as XML | `form_batch::ExportError::NotRepresentable`, naming the field | written any other way it would come back different; the other two formats carry it | — |
| A table that is more than 2^28 bytes as JSON | `ExportError::TooLarge` from `FormTable::to_json` | each row has the names of its fields, so a small table can be terabytes; `to_csv` has them once | [ruling 1](../rulings.md) |
| A form whose fields are more than 2^28 bytes of text, exported | `ExportError::TooLarge` | any number of widgets may share one caption or one state, so a small file can ask for terabytes; part of a form is another form | [ruling 1](../rulings.md) |
| A row with a value that its field refuses, or for a field the form has not | `FillRejection`, naming the field, for that row alone | a copy with part of its row is another's, and the other rows are not the worse for it | — |
| A submission for an action that does not say where to, or of an HTML form whose field is for a file that the program does not give | `SubmitError::NoUrl`, `SubmitError::FileUnread` with the field and the path | what is asked for is made whole or not at all: a server takes what it gets for all that there is | — |
| The data of a form submitted while its document is locked | `SubmitError::Data(FormDataError::Locked)`; the document itself, flag 9, is sent as it is | the names and values are encrypted, and a server would take what stands for them for what was typed | — |
| A submission with those markup annotations that the user made, flag 11, where the document has any and the `Sender` does not say who the user is | `SubmitError::Flag(11)` | the server would take what it gets for all that the user made, and nobody has said whose any of them is | 12.7.5.2 |
| The places of a flat form whose page draws more lines, filled rectangles, other shapes or images than `MAX_TABLE_RULES` of each, or more paths than `MAX_VECTOR_BYTES` | `form_detect::DetectionWarning::TooMuchDrawn`; none is found on the page | part of a page's lines close in other boxes than all of them do | [design](../design/form-detection.md) |
| The boxes of a flat form that lines make which divide the page more finely than millimetre paper | `form_detect::DetectionWarning::TooManySlots`; the page's other places are found | the slots of a net are the square of its lines, so a small file can ask for any number | [design](../design/form-detection.md) |
| The characters of a value upright in a field that is made of a place on a form written down the page | they lie on their sides, and the value runs down the place | a field is made in Helvetica, which has no vertical writing, and a comb's cells run across its box (12.7.4.3) | [design](../design/form-detection.md) |
| The places of a scanned form, a box to tick that is round, and what a value should be, such as a date | not found: a scan and a circle leave no place, and a place for a date is a text | a scan is an image; that only one of several boxes may be ticked, or how a date is written, is said in words | [design](../design/form-detection.md) |
| The words that a misspelled one may be meant for, and the words of a script that is written without spaces, such as Chinese, Japanese or Thai | not offered: `Spelling` has the misspelled words, and what is in such a script is not asked for | only a list of words tells, and the engine has none | UAX #29 |
| A widget missing 12.5.2 Table 164's `/Rect` | `SkippedWidget` with `WidgetDefect::RectMissing` | the value is written and drawable widgets drawn; the damage is named, never silent (rulings 2, 10) | [rulings](../rulings.md) |
| Shaping a value against a symbolic or non-TrueType simple `/DA` font, a vertical CMap over a CFF, a CFF with no `/ToUnicode`, or in a vertical comb field | `WarningKind::FieldCharacterUnrepresentable { character }` per character; the single-byte path draws `?` | a symbolic font's codes name glyphs rather than characters; the wrapper reads codes from `/ToUnicode` and a column from an sfnt; 12.7.4.3 lays comb cells across the box | [design/shaping.md](../design/shaping.md) |
| Shaping a value under a **registry CMap** in a build without `cmap-predefined` | `WarningKind::PredefinedCMapApproximate(name)` against the field, then the per-character warnings | the code-to-CID tables that would be inverted were never compiled in — a capability that depends on a feature has to say so | [fonts.md](fonts.md) |
| A CID no code means any more — a `cidchar` took the code its `cidrange` would have given — or, for a bare CFF, a character no code means any more because a `bfchar` took the code its `bfrange` would have given | `WarningKind::FieldCharacterUnrepresentable { character }`; nothing is written for that glyph | the inverse of a CMap is not a function, and an unverified inverse draws a *different* wrong glyph | [rulings](../rulings.md) ruling 10 |
| A trigger class the policy denies — keystroke, validate and document-level by default — and every one in a build without the feature `scripts` | `CalcError::Refused { trigger, subject }` | a pass that quietly ran nothing reads exactly like a form with no scripts (ruling 10) | — |
| A computed value a field's own `/AA /V` refuses | `CalcError::Invalid { field, value }`, and the whole pass writes nothing | one total rejected and nine written anyway is a document that disagrees with itself | — |
| A validate action the policy would not run, over a value the pass wrote anyway | `Recalculation::refused` names the field | a skipped check reads exactly like a form that has none, and the difference is whether the numbers were looked at (ruling 10) | — |
| A catalog action (`WC`, `WS`, `DS`, `WP`, `DP`) | `Trigger::Catalog` exists and **nothing in this build runs one**; allowing it changes no answer | every one of the five names an event a reader has no notion of, and none of them is document-open | [ROADMAP](../ROADMAP.md) FJ-06 |
| A format action's display string reaching `/V` | `DisplayString`, which no write door will take — `error[E0308]`, proved by compiling the mistake | 12.7.3.3 keeps value and appearance apart, and a type is a guarantee where an arrangement of code is a convention | — |
| Automatic recalculation | none offered — `recalculate()` is explicit | when a calculation runs is a host's policy, not the engine's | [ROADMAP](../ROADMAP.md) FJ-07 |
| Filling or signing a **signature field** | `FieldKind::Signature` recognises it and this module does neither | a signature field's value is a CMS blob over a `/ByteRange`, not text a fill layer could lay out; producing one is `DocumentEditor::save_signed` and reading one is `Document::verify_signatures` | [signatures](signatures.md); [ROADMAP](../ROADMAP.md) AN-17 |
| XFA | not read anywhere | removed in ISO 32000-2; reading, layout, scripting and flattening are roadmap rows | [ROADMAP](../ROADMAP.md) AN-27…AN-34 |

## Verified

Unit tests sit beside the code: in `form.rs` (tree walk, inheritance,
what stands behind a reference, merged widgets, qualified names, on-state
discovery, cyclic trees, script surfacing including the stream form and the
oversize refusal), in `fill.rs` (the `/DA` split and its names' escapes,
quadding and where it is inherited from, the lines a value is broken into and the size at
which they have room, auto-size shrink, comb cells, where they are and their overflow,
escaping, UTF-16BE values, what an appearance has of the `/DR`, the box a value is set in,
`/MaxLen` and ReadOnly refusals), in
`appearance/field.rs`, `face.rs` and `list_box.rs` (each style of border, each turn, the
room of a caption and an icon under each `/TP`, what a malformed entry reads as, the rows of
a list), and in `script.rs`
(arithmetic through the AF helpers, each excluded construct refused by name,
the inert `app.*` stubs, the policy defaults, and the document-level name
table — arity, frames, recursion, the function cap and a hostile document
scope that never panics).

`crates/tinker-pdf-cos/tests/form_transactions.rs` holds up the
atomicity claims against hand-written fixtures: a successful fill's saved
bytes pinned, rollback restoring objects, deletions, page order
and the object-number counter, abandoned edits not growing the next saved
file, a refused field rolling back the ones before it, and a widget without
a `/Rect` reported by object number rather than skipped in silence.
`crates/tinker-pdf-cos/tests/form_calculations.rs` runs an
invoice fixture end to end — `/CO` order honoured, a failing script
leaving the editor byte-identical, ReadOnly totals written by the
calculation and refused to the user, cascades cut and reported, and the
format string never landing in `/V`.
`crates/tinker-pdf-cos/tests/editor_overlay_reads.rs` holds that a form an
editor has put together is one before it is saved: its fields, the `/CO` and
the document scripts it calculates by, the `/DV` a field takes from its parent
on a reset, and the fonts of its `/DR` are the editor's.

`crates/tinker-pdf/tests/form_creation.rs` covers creation, on a file with
no form and on `testdata/form-fields.pdf`:
a text field, a check box, a radio group and a choice field created, found by
`fields()` in the same editor,
filled through `fill_field`, saved incrementally and as a rewrite, reopened,
read back with its value and held clean by the strict validator; rendered
blank where it holds nothing and inked where it holds something, the tick
and the selected radio button counted against the frames beside them;
initial values restored by a reset; a dotted name creating its ancestors
once; the `/DR` font joined or added exactly once; the auto-size that proves
the `/DA` font is read through the editor; and every `AddFieldError` leaving
the editor clean. `crates/tinker-pdf/tests/field_types.rs` covers each type a field
can be made as: a push button of every layout, with a form and with an image for its
icon, and a ground and a border on a field of every type, each saved both ways, held
clean, read back as it was given, and drawn with its caption, its icon, its border and
its ground where the layout has them; and list boxes of one selection, of several and of
none, made, filled, given another's data and reset, each row read off the page by the length
of its option and the band it is on; and a comb, its letters measured in their cells, a
password drawn as asterisks are, the name of a file, rich text, and signature fields that
are seen and that are not, filled, signed and reset; and names made of a prefix at every
depth of the hierarchy, each the smallest that is free. `determinism.rs` has a page with a
field of every type, each named from a prefix, and holds its file and its pixels to one hash
on every target.

`crates/tinker-pdf/tests/rich_text.rs` draws fields of rich text, of several lines and of one,
and holds each page to one on which the same XHTML is laid out by itself, in the room that a
value has or as one line in the middle of that: `rich_fields_render_as_their_xhtml`.
`a_rich_field_with_no_size_is_as_large_as_its_box_has_it` works the size out by laying the
text out at each, `a_rich_field_is_in_the_box_that_its_widget_has` has a border, a ground and
a turn round one, and `a_rich_field_that_cannot_be_set_says_its_value` holds what is drawn
then to the look of a field of plain text.

`crates/tinker-pdf/tests/form_data.rs` covers the exchange: export then import
reproduces every terminal field's value, in both formats, on
`testdata/form-fields.pdf` before and after a fill, and on a form `add_field`
builds with names three deep, a list box, a combo box, a check box and a radio
group, and values that need every escape both formats have. Four hand-written
fixtures in `tests/form_data/` — not written by this writer, and their README
says what was and was not available to write them from — are read value by
value, and imported into the form they were written for. The refusals, the
unread keys and a name ten thousand partial names deep are asserted; `form_data`
is a fuzz target that holds what is read and written again to what was read, and
a form that a file is put into to its fields, and `hostile_input.rs`'s
`mutated_form_data_never_panics` sweeps the fixtures and the seeds of the target
by its own run. A valueless field with other fields beneath it, and a name `.x`,
round-trip as written. The copy budget is asserted on each shape that multiplies
a copy (one field's name in thousands of warnings, one indirect `/T` down many
inline and indirect levels, one `/V` in thousands of fields, thousands of kids
under one long name, the XFDF equivalents) and swept from small to past it by
`hostile_input.rs`'s `form_data_hands_back_no_more_than_its_budget`; a
self-naming `/Kids` array returns; a nameless entry is neither read nor
imported; and a unit test beside the writer counts that writing names back into
a tree compares each partial name with one sibling at most.

`crates/tinker-pdf/tests/form_data_rest.rs` holds a whole FDF file, written by hand from
Tables 243 to 251, to a form that is written by hand too and has a field of every kind,
fields of one name, a group that its fields take their flags from and a field with actions:
each entry changes what it is for, read by its keys in the document that is saved, and what
it has no place in is told and changes nothing. What a file says of the document, what it
says wrongly, what a program makes of its own and what one copy of the form submits are
read, and each of those files is written again and read as the same, as it is with every
value of it in an object of its own. Another form has templates that each draw a square of
their own colour, and a file has pages made of them: which is over which is read from what
the page draws, and the names, the values and the widgets of its fields, renamed and not,
from the document that is saved. So is the look of a button that is one of them, one shown
turned among them. The same pages in another file, one that is within the FDF file or that a
host has, are drawn, called and filled in alike once they are brought into that form, or
into one that says nothing for all of its fields. Each way in which a page is not there is
told of a file that is refused for it and of one that is imported without it, and
`every_key_reads_and_applies` has every entry of the tables in two files. Files that another
program encrypted, by an `/Encrypt` and by the revision of Table 244, open with their
passwords and with no other; and each way in which a password and damage show or do not is a
file made for it, the words of the password in either encoding among them.
`hostile_input.rs`'s `a_whole_fdf_file_says_no_more_than_there_is_room_for` has a text and a
list in thousands of fields, a script under thousands of names, a file in thousands of
places and a template on thousands of pages, and sweeps each shape past the room there is.
The units beside the code hold what is read of a page to what is paid for it, and what is
written to the tables.

`crates/tinker-pdf/tests/annotation_exchange.rs` exchanges annotations. A document has one of
every kind that a file may have, with looks of every kind and state, windows, replies, groups, a
state, rich text, an attached file, a sound, a picture, border effects, measures and actions. It is
taken out and put into the document as that was before its review, both as it was exported and as
a file of it is read, and what each page has then is held to the first entry by entry, through
every object that it reaches: a page is to be the page that it was, and a layer the one of its
name. Each type of action that names something of its document is held to what a file says in the
place of that. A file with everything that none may have is held to what gets in of it and what is
told of the rest, and one whose every value is an object of its own to the same as it is without.
The file is put onto the pages of a document that has them in another order, by maps of all of them,
of some and of none, and each page is held to the one that the map has for it. As a part of a whole
file it is put into a form with a value for one of its fields, strictly and as far as it goes, and
without its actions, which is held to the document as it was reviewed without any.

What became of a document since a revision is held in two ways: the file has just those annotations
that say something else, an entry or anything that they reach, and the revision that is rid of what
is gone and is given the file has the annotations of the document. Each object of the document is
made another in its turn; annotations come, go, and become others by name, kind and user; pages go
and change places; and three that have no name say every combination of the same and of something
else before and after, whichever of them answers another. What is not saved is held to what it is
once it is saved. The tests of `tools/tpdf/src/annots.rs` exchange by its two commands what the
constructors of `Annotation` make and what `testdata/annotations.pdf` has.
`hostile_input.rs`'s `mutated_form_data_never_panics` holds every seed of the `form_data` target,
and those of annotations damaged, to what the target asks of a file: written and read again it has
the same bytes, it gets into a document once, and what is taken out of that changes nothing in
it.

`crates/tinker-pdf/tests/form_batch.rs` fills a template that has a field of every type
that takes a value from the same rows as comma-separated values and as JSON, both written in
the test by the rules of the two: as many documents as there are rows, and one of all of
them, each saved, held clean by the strict validator, read again and held to the rows, and
in the one each copy's fields under the names it is said to have and on its own pages. A
row that is refused leaves the others; what a text says of a field of every type, and how
the copies are named, are asserted besides. A form of a field of every type is made of its
description there, with every key one may have, saved, held clean and read back to what the
description says of each: its value, its flags, its options, its widgets' pages, boxes and
looks. The units beside the code read RFC 4180 rule by rule, hold each defect of a table and of
a description to its line, and fill a table to its bounds and past them. The tests of
`tools/tpdf/src/forms.rs` hold each file that `forms fill` and `forms reset` write of
`testdata/form-fields.pdf` to the facade's, byte for byte.

`crates/tinker-pdf/tests/form_export.rs` writes a form of a field of every type in each of the
three formats, with values that hold what each format ends a value, a line or a string with,
and holds what is read back to the values and another copy that is filled with it to the
first, whether the values are what a reset gives or not. A small form's three texts are
written out whole in the test. A form is made again of its JSON and exports as the same text.
What no field is made with is exported from a file built in the test: several widgets, one
that no page has, states that are the places of the buttons, a type that there is none of, no
name, one name twice, and a flag that has no name. The units hold each defect of such a text to its line. Sixteen copies of
that form are filled there from a table that has each field with a value and without one,
saved, held clean and gathered into a table, which is the first, and again from either text
of it; a small table's two texts are written out whole. The tests of
`tools/tpdf/src/forms.rs` hold what `forms list` and `forms export` print of
`testdata/form-fields.pdf` to the facade's.

`crates/tinker-pdf/tests/submit.rs` builds a form with a field of every kind and an action
for every combination of the flags that say which fields are sent, how and with what file,
over lists of fields by reference and by name; and holds the URL, the method, the type and
each byte of what is sent to what the test computes of them by its own writers, with a file
chosen in the form and without one. The flags that add to a payload are held to the same
writers: the update that one has makes the filled form of the file, and the annotations that
another has, of two users and of nobody, with windows, replies and groups, are had by a copy
that they are put into. Encodings and refusals have tests beside these. The units hold the
escapes of an HTML form, the parts of one with a file, file specifications, dates by their
patterns, that what is copied into an FDF file is there once, and whose an annotation is.
Resets of every kind of field by lists of several shapes, and an import after one, leave what
the test works out, in the form that is saved and opened again too, and what is sent of one
copy makes the same of another.

`crates/tinker-pdf/tests/spelling.rs` checks a form of every type of field whose value is
typed, or is not, with words planted in the values that a dictionary of two languages does
not know: in capitals, joined, in a value that says its language, in one that is a stream and
in one that two widgets show. The words that are found are those and no others, in the file,
over an editor that fills it, and in what that saves. The units in `spelling.rs` hold which
spellings of a word are asked for, what no dictionary is asked for, and that a long text is
gone over once; `determinism.rs` holds the words of a form in many scripts, with their
languages, to one hash on every target.

`crates/tinker-pdf/tests/page_templates.rs` lists the templates of a document from both
trees, the hidden ones marked by the page tree, and of one whose pages an editor has moved.
It makes two pages of one template and fills them in: the fields are called what the scheme
has for them, each value is in the one field, and the template and the pages there were are
drawn as before, in both save modes. A page is drawn as the same file is that has the
template for a page, and its links, its pop-up windows, its buttons and what is calculated
are its own. A template that is signed, one whose name has full stops or is written in two
bytes a character, every refusal, and fields and actions that lead back to themselves are
each asserted. The units beside the code in `crates/tinker-pdf-cos/src/edit/templates/` make
pages of several templates, whose fields have names of their own or keep those they have.

`crates/tinker-pdf/tests/form_detection.rs` generates flat forms and knows what it put on
them: sheets of boxes and combs, of lines and squares, of grids, and of what is no place,
each drawn in every way a box can be drawn, turned every way a page can be, and in a
script that runs from the left, from the right and down the page, with crop boxes and
`/UserUnit`s of several sorts. The places it finds are held to the floor of
[the design](../design/form-detection.md), over all the forms, over each group of them,
over each kind of place, on each form by itself and for each sort of thing that is no
place; and so are their labels, each to the text that the generator put there for its
place. Each name is the one its label makes, once on a page, and never one that the
document's form has. The fields that are made of them are held to the same floor as the
saved file has them, each is filled, and what it shows stands in its place and runs along
it, a comb's characters each in its cell; and nothing is found again where a field stands.
The units beside the code hold what lines close in, what lies over a point and what stands
next to a box to a search of every rectangle there is. The tests of `tools/tpdf/src/forms.rs`
hold what `forms detect` prints of every PDF of `testdata/` to the facade's, and of a flat form
that they draw to its places, and the form that it writes of that one to the facade's byte for
byte. `determinism.rs`'s `a_detected_form_is_stable_across_targets` pins the places of three
of the generated forms, to the last bit of each rectangle, and the files that are made of them.

`crates/tinker-pdf/tests/shaped_forms.rs`, run in the default build and in a
`--no-default-features` build (where the registry pair swap places), holds up
the shaped half against a face the file synthesises, so the expected glyph
indices are ones the test names rather than reads back out of the engine.
It asserts joined Arabic in visual order under `/Identity-H`, under an
embedded CMap stream, under a one-byte codespace, under a registry CMap —
where the codes are checked *forwards* through `CMap::cid`, which is what
makes it a round trip rather than a restatement — and over a non-identity
`/CIDToGIDMap`; a vertical CMap written as a column at the box's centre,
with `/Q` read down it, the vertical plan's substitutions and none of a
line's positioning, a `vkrn` pair's `TJ` number, and the column of a face
with no positioning written as one `TJ` of codes; a bare CFF drawn through
its wrapper at `/W`'s
advances, naming a character its `/ToUnicode` never mentions and one whose
CID the program lacks, and refused with no `/ToUnicode`; a simple TrueType
font carrying a `GPOS` placement as `TJ` numbers and a `Ts` of the
placement at the value's size, and keeping the byte path for a line whose
ligature no byte reaches; a face shaped through
its AAT tables — a `morx` ligature, a `kerx` pair and a `trak` — tracked at
the `/DA`'s size, the `TJ` numbers moving with it, and auto-sized to the
tracked line (`an_aat_field_value_is_tracked_at_its_size`); and it asserts each
remaining refusal by name: a program that is no font, the CID whose code a
`cidchar` took, and the registry CMap whose table a `cmap-predefined`-off
build leaves out.

`crates/tinker-pdf-cos/tests/form_script_budget.rs` builds a
document that crowds all three surfaces and asserts the four mebibytes are
spent once between them, that the eight name-tree entries and five catalog
triggers past the line come back named, and that each bare entry point is
one read of its own. Its header records what the catalog cannot hold
and why.

`crates/tinker-pdf-cos/tests/form_document_scripts.rs` asserts in one test
both that a form computes through its own helpers under the trigger **and**
that it fails with `UnknownName` without it. Recursion
direct and mutual, a helper that outruns the step budget, a statement at
document scope, a field script that tries to declare a function, a helper
that tries to take a builtin's name, and the catalog trigger changing no
answer anywhere are each asserted by name.

`crates/tinker-pdf/tests/script_authoring.rs` puts a script into every place that one can be
in, reads each off the file after both saves and runs it, a field's by the calls that run
those; writes an action of every type and reads it back as it was given; and has what
cannot be set refused by name, with nothing changed.

`crates/tinker-pdf-cos/tests/form_events.rs` covers the two
actions that need an event: a keystroke accepted, refused and rewritten; the
selection and commit flag a host states and a script may not move; the
default policy refusing both by name; a field with no action accepting under
every policy; an event script refused a write; a validation that aborts a
whole pass and one that is named as never having run.

`crates/tinker-pdf-cos/tests/display_string_does_not_reach_v.rs`
compiles the mistake rather than describing it: `rustc` builds a caller
against the real rlib this test run produced, once with `.text()` — which
must compile, or nothing below it means anything — and once per write door
with the `DisplayString` handed straight over, each asserted to fail with
`error[E0308]` naming the type. It is one of the rows in `xtask`'s
`SPAWNERS`, marked `PERMANENT`: it asks this repository's own compiler
whether this repository's own type refuses a state, and adjudicates nothing
about a document (ruling 13).

`form_script` is a fuzz target with a committed seed corpus.
It drives every entry point the policy gates from one input, split at the
first NUL byte: the prefix is offered to `ScriptScope::define` as document
scope, and the suffix is run as a field script with whatever that produced
in scope, then twice more as each event — because a keystroke action reads
members no calculate action ever touches and a bound that holds for `run`
and not for a helper's body is not a bound. A seed with no NUL defines
nothing and runs whole. Two
properties are asserted on each: no panic (ruling 1), and that a run never
spends more budget than it was given, which is how a bounded interpreter is
kept bounded rather than believed bounded.
