# Bindings

Seven surfaces over one facade: a C ABI; Python and JavaScript/WebAssembly
directly over the facade; and .NET, Go, Ruby and Java over the C ABI — with
Swift beside them as source that has never been compiled. Ruling 11 ([rulings.md](../rulings.md)) is the whole design — **the
facade is the only public surface**; a binding projects it 1:1 and adds no
logic, caching or defaults of its own. If a binding needs behaviour, the
facade grows it first, and then every binding has it.

## What it does

**The C ABI** (`tinker-pdf-ffi`). Handle-based and thread-safe because the
core is: a `tpdf_document` boxes a `Document`, which is `Send + Sync` and
cheap to clone, so handles may be used from any thread and freed
independently. Ownership is stated once: the engine allocates and the
matching `tpdf_*_free` releases; nothing crosses the boundary as a
caller-freed buffer, and a pointer into a handle's storage borrows it until
the handle is freed. Every call returns a `TpdfStatus` (`Ok`, `BadArgument`,
`NotAPdf`, `NeedsPassword`, `WrongPassword`, `NoSuchPage`, `NotEncrypted`,
`UnsupportedHandler`, `NoSuchSignature`, `NoSuchField`, `ValueRefused`,
`FieldUnreadable`, `SpentHandle`, `EditRefused`, `SourceMiss`,
`ScriptRefused`, `StreamUnreadable`, `FormDataRefused`) and
`tpdf_last_error_message` carries the detail. Those numbers *are* the ABI —
a C caller compares them against literals and the .NET binding against an
`int` — so they count from 0 in the order listed, each keeps its number, and
a new status is appended rather than inserted. Unit tests pin them: one names
every status's number, and one holds the list and its length, so a variant
added without a line is caught by the count rather than by somebody
remembering. Others pin every discriminant of the signature enums, the
write ones and the command stream's, because those are transcribed by hand
into `bindings/dotnet/TinkerPdf.cs`.

**Every enum a caller hands over is an `int`, and is checked.** The enums a
caller supplies — `TpdfPixelFormat`, `TpdfWriteMode`,
`TpdfDestKind`, `TpdfTargetKind`, `TpdfImageKind`, `TpdfInfoKey`,
`TpdfTrapped`, `TpdfLabelStyle`, `TpdfPageBoundary`, `TpdfSanitiseList`,
`TpdfFieldValueKind`, `TpdfBlendMode`, `TpdfSoftMask`, `TpdfMaskKind`,
`TpdfDeviceSpace`, `TpdfTilingType`, `TpdfTagText`, `TpdfCommandKind` and
`TpdfCommandFieldTag` — cross as an `int`
parameter or struct field, with the enum still in the header naming the
numbers, and a number the enum does not declare is `BadArgument` with a
message naming the enum and the number, exactly as a null pointer is. The
reason is Rust's, not C's: a `#[repr(C)] enum` holding a number it does not
declare is undefined behaviour the moment it exists, before any `match`
could refuse it, and Ruby and Go pass whatever integer their caller gives
them. Enums only the engine writes — the status, out pointers, fields of a
struct it fills — keep their enum type, since every value written is declared.
Two details follow from "checked" rather than invented: a field the call
does not read is not judged (a blend mode whose `has_blend_mode` is 0, a
mask kind under a soft mask that is not a group), and
`tpdf_sanitise_report_count`, which returns a count rather than a status,
answers 0 for a list number that names no list while the two report
accessors refuse it. `src/raw_enum_tests.rs` pins every enum's range and
every entry point's refusal.

The threading rule differs on the two halves, and it is not a caveat but a
consequence. A `TpdfDocument` may be used from any thread because every read
borrows an immutable, shared `Document`. A `TpdfEditor`, `TpdfBuilder` or
`TpdfPageBuilder` is **mutable state**: the calls take `&mut`, so two threads
in one handle is the same data race it would be in Rust, and no C ABI can
stop it. One handle per thread, or the caller's own lock; freeing stays safe
from any thread.

**The functions** fall into groups: open and render, streaming,
validating, writing, running form scripts (`tpdf_editor_recalculate` and the
calls of its report, `tpdf_editor_formatted_value`, `_keystroke` and
`_validate`), reading signatures, the read surface, document operations, the
forms surface, the builder's graphics resources, tagged writing and the
command stream.
Validating is the strict validator the write surface leans on
(`tpdf_document_validate`, `tpdf_defects_count`, `tpdf_defect_rule`,
`tpdf_defect_message`, `tpdf_defects_free` — an owned `TpdfDefects` on the
`TpdfSignatures` pattern, so it outlives the document). Open and render:
`tpdf_version`,
`tpdf_last_error_message`, `tpdf_document_open` / `_free` / `_page_count` /
`_is_encrypted` / `_authenticate` (returning a `TpdfAuthLevel` of `None`,
`User` or `Owner`) / `_may_print` / `_set_fonts` / `_use_system_fonts`,
`tpdf_page_size` /
`_text` / `_render`, `tpdf_string_free`, and `tpdf_bitmap_width` /
`_height` / `_stride` / `_data` / `_free`. `tpdf_document_open` copies the
caller's bytes once, into the buffer the document keeps, so the caller may
free theirs at once; Python's `Document(bytes)` and JavaScript's
`new PdfDocument(bytes)` do the same.

**The streaming seam** (Annex F): `tpdf_document_open_streaming`,
which takes a `TpdfSourceVtable` of `len` / `read` / `free` plus an opaque
context, `tpdf_document_is_streamed`, and `tpdf_document_answers_as_buffered`,
the question the rule of a path open asks
([design/streaming-open.md](../design/streaming-open.md), *One rule for every
path open*): 1 when the document answers as an open of its bytes from a buffer
would — always for one opened from bytes, and for a streamed one only when it
did not open on Annex F's head-only path, has warned nothing and its completed
validation is `Trust` — and 0 otherwise, as for a null handle. A host that owns
a file asks it straight after the streamed open, keeps the document on 1 and
opens the file's bytes on 0: a yes or no, since the C ABI has no ladder.
Function pointers rather than a struct carrying data, because a vtable is what
every host language already knows how to build — `ctypes` in Python,
`Marshal.GetFunctionPointerForDelegate` in C#, three functions in C.

Two things about it are worth stating here rather than only in the header.
**The callbacks must be thread-safe**: the engine calls `read` from whatever
thread is rendering and may call it from several at once, which is the
`Send + Sync` on `ByteSource` being inherited across the boundary, and
nothing on either side can check it. And a `read` that refuses gives
`TpdfStatus::SourceMiss` rather than `NotAPdf`, with the range named in
`tpdf_last_error_message` — the two demand opposite responses, since a host
told "not a PDF" stops and a host told this fetches and calls again.
Collapsing them would make the seam unusable for the thing it exists for.

**Reading signatures** (12.8). Reading only: the signing side is not
projected and is not coming here, because a `Signer` is a host callback
and callbacks across this boundary are `design/bindings-write.md`'s to own.
`tpdf_document_signatures` hands back an opaque `TpdfSignatures` on the
`TpdfBitmap` pattern — the engine's own copy, so it outlives the document
— with `tpdf_signatures_count` / `_free` and, per index,
`tpdf_signature_field_name` / `_sub_filter` / `_reason` / `_location` /
`_name` (strings freed with `tpdf_string_free`, and **null on `Ok` means
the dictionary has no such entry**, which is why a wrong index is
`NoSuchSignature` and not a null), `_coverage` (`TpdfCoverage`:
`WholeFile`, `Revision`, `Suspicious`), `_covers_whole_file`,
`_is_usage_rights`, `_certification_level` (1–3, **0 for none**),
`_span_count` and `_span`. Trust anchors arrive one at a time —
`tpdf_trust_anchors_new` / `_add` / `_count` / `_free` — rather than as an
array of pointers and lengths, because `_add` refuses bytes that are not a
certificate *at the moment they are offered* and an array could only report
that as one aggregate failure. `tpdf_document_verify_signatures` takes
those anchors, a `judge_validity` flag and an `i64` instant — two arguments
because the facade's `Option<i64>` has no C spelling — and returns
`TpdfVerdicts` (`_count` / `_free`) with `tpdf_verdict_cms_state`,
`_document_digest`, `_signature_check`, `_chain`, `_signer_subject`,
`_signer_issuer`, `_signer_validity`, `_weakness_count` and `_weakness`.
There is no `is_valid` and there will not be one: the four questions are
four `#[repr(C)]` enums, and `NotChecked` is not `Differs`.

**The read surface beyond pages** is in `src/read.rs`, each function one
facade call. `tpdf_document_info` takes a
`TpdfInfoKey` for the eight `/Info` text entries, `tpdf_document_trapped`
answers a `TpdfTrapped` whose `Absent` is the key missing and whose `Unknown`
is the document saying `/Unknown` — the facade's `Option<Trapped>` carries
both and a three-arm enum would merge them — and `_pdf_version` and
`_xmp_metadata` (a `TpdfBuffer`) follow. **Page labels are a list handle**,
`tpdf_document_page_labels` → `TpdfPageLabels` with
`tpdf_page_labels_count`, `tpdf_page_label_text` and `tpdf_page_labels_free`,
because the facade answers `page_labels()` — every label at once, the number
tree walked and each range numbered for the whole document — so one walk
builds the handle and every indexed read is a lookup. A document with no
labels is an empty handle, and an index past the end is `BadArgument` like
every other list. Go's `PageLabels()`, Ruby's `page_labels`, Java's
`pageLabels()` and .NET's `ReadPageLabels()` (a `PageLabels` with `Count`
and `Label(index)`) each make the one walk; Python's `page_labels()` and
JavaScript's `pageLabels()` call the facade directly. The outline, a
page's links, the attachments and the warnings cross as owned handles on the
`TpdfSignatures` pattern — `TpdfOutline`, `TpdfLinks`, `TpdfAttachments`,
`TpdfWarnings`, each with `_count`, index accessors and `_free` — so each
outlives the document it came from; `TpdfAttachments` holds its own clone of
the document for that reason, since listing reads no bytes and
`tpdf_attachment_data` reads them only when asked. The outline is
**flattened** with each entry's depth (`OutlineItem::flatten`'s own answer),
because a tree of handles is a tree of frees. A destination reads back as a
`TpdfDestinationRead` whose view is the write side's `TpdfDestination`, NaN
for `null` exactly as there, so a link written through
`tpdf_page_builder_link` and read through `tpdf_link_action` is the same
struct; its three arms (`Explicit`, `Named`, `Uri`, and `Absent` for none)
are never collapsed (ruling 6), and a name or URI crosses as a borrowed
pointer and length, because 12.3.2.3 makes a name a byte string. A link's
action is a `TpdfActionKind` — where it goes, a URI, a viewer's command, or a `/Launch`,
reported and never run, with its own bytes beside it, and any other as `Other` with its
type. A warning crosses as
its offset, its object, its stable slug and the facade's sentence.

Two answers are kept apart throughout, as they are on the signature surface:
**null on `Ok` is the document not saying**, and an index past the end is
`BadArgument`. The read surface's own status is `StreamUnreadable` (16): an
attachment whose `/EF` stream is named and does not decode is not the same
answer as one that names no stream, and the engine's reason, with the object,
is in `tpdf_last_error_message`. The bytes come from
`Document::embedded_file_data` on the stream reference `Attachment` hands back,
so a file whose bytes are not those its checksum is of is among the document's
warnings on every surface.

**The document operations** are in `src/docops.rs`, each function one
`DocumentEditor` call. `tpdf_editor_set_page_labels` takes an array of
`TpdfPageLabelRange` (a `TpdfLabelStyle` and a nullable prefix);
`tpdf_editor_attach_file` a `TpdfEmbeddedFile` of pointers and a length, its
dates a `TpdfDate` of eight `int32_t`s — every field that wide so a
hand-written binding has no padding to guess at, and a month of 300 refused
as `BadArgument` rather than truncated into another date, while a month of
13, which fits the byte and is no month, is the facade's refusal,
`EditRefused` — and it hands back the new file
specification's reference; `tpdf_editor_set_outline` consumes outline entries
exactly as the builder's does. The typed `/Info` setters are
`tpdf_editor_set_info` over the six text keys of `TpdfInfoKey` and
`tpdf_editor_set_info_date` over the two date keys (the other kind of key is
`BadArgument`), with `tpdf_editor_set_trapped` and
`tpdf_editor_set_xmp_metadata`; each answers the facade's `MetadataSync` as a
`TpdfMetadataSync`, because an `/Info` entry and an XMP packet that disagree
are a document that says two things and the caller is owed the warning.
`tpdf_editor_set_page_boundary` takes a `TpdfPageBoundary` — `set_bleed_box`,
`set_trim_box` and `set_art_box` are that call with the boundary named — and
`tpdf_page_boundary` reads one back through `Page::boundary`.
`tpdf_editor_sanitise` takes a `TpdfSanitise` of four flags and hands back a
`TpdfSanitiseReport` whose two lists, chosen by a `TpdfSanitiseList`, give
each entry's `TpdfRemoval`, the object it was removed from or deleted (or the
trailer), the `/S` of a removed action and, for a removed entry, every step
of its path — a key's bytes or an array position counted in the array as it
was. Where the facade answers `Result`, its refusal's own sentence crosses
with `EditRefused`; where it answers `bool` or `Option`, the call and its
argument are named, as for every other edit. `set_viewer_preferences` is not
here: `ViewerPreferences` is eighteen optional entries, five enums and a list
of page ranges, a sub-surface of its own, and is owed.

Python's `Editor` has the same as `set_page_labels([(first, style, prefix,
start)])`, `attach_file(...)` returning `(number, generation)`,
`set_outline`, `set_title` to `set_producer`, `set_creation_date` and
`set_modification_date` over `(year, month, day, hour, minute, second,
offset)` tuples, `set_trapped`, `set_xmp_metadata` — each returning
`"alone"` or `"other-half-unchanged"` — `set_page_boundary` and its three
siblings, and `sanitise(javascript=, actions=, embedded_files=, metadata=)`
returning a `SanitiseReport` whose `removed` and `deleted` carry every field;
`Document.page_box(index, boundary)` reads one back. JavaScript has them in
camelCase, a `PdfPageLabelRange` class for the ranges, dates as
`[y, m, d, h, mi, s]` arrays with a seventh element for a stated offset, and
the report's lists as plain objects. .NET has them over the C ABI as
`SetPageLabels`, `AttachFile`, `SetOutline`, `SetInfo`, `SetInfoDate`,
`SetTrapped`, `SetXmpMetadata`, `SetPageBoundary` and its siblings,
`Sanitise(SanitiseOptions)` and `Document.PageBox`.

**The forms surface** is in `src/forms.rs`, each function one
facade call. `DocumentEditor::add_field` takes a `NewField` whose kind has
four arms with four payloads, so it crosses as four functions —
`tpdf_editor_add_text_field` (a nullable value and a `/MaxLen` behind a
presence flag), `_add_checkbox`, `_add_radio_group` (an array of
`TpdfRadioButton`, a pointer, a page and four doubles) and
`_add_choice_field` (an array of option strings, combo and editable flags) —
each also taking `NewField`'s `flags` and `font_size`, whose `0` and `0.0`
are `NewField::new`'s own, and handing back the new field's reference. A
union of every arm's fields would be a struct where most fields mean nothing
for any one call, which is the layout a hand-written binding gets wrong.
Its refusal, `AddFieldError`, crosses as `EditRefused` with the facade's own
sentence. Form data is an owned `TpdfFormData` on the `TpdfSignatures`
pattern: `tpdf_document_form_data` (`FormData::from_fields` over the
document's field tree), `tpdf_form_data_read_fdf` and `_read_xfdf`, or
`tpdf_form_data_new` with `_add_field` and `_set_source` to build one;
`_to_fdf` and `_to_xfdf` write it out as a `TpdfBuffer`; `_count`,
`_field_name`, `_field_value_kind` (a `TpdfFieldValueKind`: `None`, `Text`,
`State`, `Many`), `_field_value_count`, `_field_value`, `_source`,
`_warning_count` and `_warning` (a `TpdfFormDataWarningKind` with the key and
the field) read it; `_free` releases it; and `tpdf_editor_apply_form_data`
applies it through `form_data::apply`, with `tpdf_editor_fill_field`'s three
outcomes — a status means nothing was written, `Ok` hands back a
`TpdfFillReport`. Its status is `FormDataRefused` (17), for a file
the reader will not read in the format asked for, or a value XML 1.0 cannot
carry, distinct from `NotAPdf` because an FDF never claimed to be a PDF.
Python has them as `Editor.add_text_field(name, page, rect, value=,
max_len=, flags=, font_size=)` and its three siblings, each returning
`(number, generation)`, `Editor.apply_form_data`, `Document.form_data()` and
a `FormData` class (`read_fdf`, `read_xfdf`, `fields` as `(name, kind,
values)`, `add_field`, `source`, `warnings` as `(kind, what, field)`,
`to_fdf`, `to_xfdf`); JavaScript the same in camelCase, with a
`PdfRadioButton` class and `flags` a `BigInt` as `rotatePage`'s degrees are;
.NET `AddTextField` and its siblings, `ApplyFormData`, `ReadFormData` and a
`FormData` class; Go, Ruby and Java the same over the C ABI.
`SigningTarget::NewVisibleField` with `SignatureAppearance` is not here: it
is a signing target, and signing is a host callback this surface does not
take (below).

**The builder's graphics resources** are in
`src/graphics.rs`, each function one `DocumentBuilder` or `PageBuilder` call.
`tpdf_builder_new_with_version` declares a version (each part a `u32` no
wider than a byte, so a hand-written binding has no narrow integer to
pass), `tpdf_builder_clear_image_resources` stops later pages inheriting the
images registered so far, and `tpdf_builder_add_named_font` takes glyph
names and widths from a first code, which `tpdf_page_builder_encoded_text`
then draws by code with a character and a word spacing.
`tpdf_builder_add_ext_gstate` takes a `TpdfExtGState` — both alphas as
**NaN for absent**, the blend mode behind a presence flag, and the `/SMask`
as a `TpdfSoftMask` whose `Absent` and `None` are different answers (no
entry inherits the mask in force; `/None` turns it off) with the group
mask's form name and backdrop beside it — that `tpdf_ext_gstate_init` fills
as `ExtGState::default()`, because a zeroed struct is two alphas of 0.
`tpdf_builder_add_form` and `tpdf_builder_add_tiling_pattern` take the box,
an optional `/Matrix` as six doubles or null, a nullable
`TpdfTransparencyGroup` and a `TpdfTilingType` respectively, and the
content stream; `tpdf_page_builder_set_ext_gstate`, `_form`,
`_set_fill_pattern` and `_set_stroke_pattern` invoke them, and
`_set_bleed_box` sets the page's box. Where the facade answers `false` —
an alpha out of range, a mask over a form that is not a group, a degenerate
box, a zero step, a name nothing is registered under — the call is
`EditRefused` naming it, and the document is what it would have been
without it. Python has `DocumentBuilder.with_version`, `add_named_font`,
`add_ext_gstate(resource, fill_alpha=, stroke_alpha=, blend_mode=,
soft_mask=, mask_form=, backdrop=)`, `add_form(resource, bbox, content,
matrix=, group=)`, `add_tiling_pattern` and `clear_image_resources`, and
`PageBuilder.set_bleed_box`, `encoded_text`, `set_ext_gstate`, `form`,
`set_fill_pattern` and `set_stroke_pattern`, every enum by its arm's name;
JavaScript the same in camelCase with a `PdfExtGState` built by setters;
.NET, Go, Ruby and Java the same over the C ABI. Shadings and shading
patterns are not here: a `Shading` carries a `Function`, which is recursive
and has a PostScript calculator arm, and is a sub-surface of its own.

**Tagged writing** is in `src/tagging.rs`, `PageBuilder::tagged`
spelled without its closure. A `TpdfTag` is an owned `Tag` built a property
at a time — `tpdf_tag_new` with the structure type, `tpdf_tag_set_text` over
a `TpdfTagText` (`/T`, `/Lang`, `/Alt`, `/ActualText`, `/E`),
`tpdf_tag_set_id`, `tpdf_tag_set_key` (the key and order that make halves
drawn apart one element) and `tpdf_tag_keep_empty` — and
`tpdf_page_builder_open_tag` borrows it, so one tag may open several
elements; `tpdf_page_builder_close_tag` closes the innermost. An element
open when its page is pushed is reopened on the next page begun, as the
facade's own `open_tag` does. `tpdf_builder_set_language` writes the
catalog's `/Lang` and `tpdf_builder_map_role` the `/RoleMap`. An open past
the deepest nesting the reader walks, a close with nothing open, and a role
mapping the facade refuses are `EditRefused`, and write nothing. Python has a
`Tag(kind, title=, lang=, alt=, actual_text=, expansion=, id=, key=,
keep_empty=)` class with `PageBuilder.open_tag` / `close_tag` and
`DocumentBuilder.set_language` / `map_role`; JavaScript a `PdfTag` built by
setters, its key and order `BigInt`s; .NET, Go, Ruby and Java the same over
the C ABI. A tag's table attributes, namespace and associated files, and
`continue_at`, `map_role_in`, `add_namespace` and `duplicate_element_ids`,
are not here: each takes or returns a shape of its own.

**The command stream** ([design](../design/command-stream.md)) is in
`src/commands.rs`, each function a projection of a facade call.
`tpdf_page_command_stream` hands back `Page::command_stream`'s bytes as a
`TpdfBuffer`, and `tpdf_command_stream_parse` reads bytes into a
`TpdfCommandStream` (`CommandStream::parse`, under the design's budgets).
`tpdf_command_stream_parse_with` reads them under a caller's
(`CommandStream::parse_with`): a `TpdfCommandBudgets`, the facade's
`CommandBudgets` field for field — records, bytes, and how deep streams,
functions and colour spaces nest — which `tpdf_command_budgets_default` fills
with the design's for a caller to change. Bytes the reader refuses, a stream
past a budget among them, are `BadArgument` with its sentence, naming the
refusal and where or the budget. `tpdf_command_stream_major` and `_minor`
answer `COMMAND_STREAM_MAJOR` and `COMMAND_STREAM_MINOR`, the version this
build writes. The handle's cursor, `tpdf_command_stream_next`, fills one
`TpdfCommand` per call — its kind a `TpdfCommandKind`, or -1 for a kind a
newer minor version added, its kind's number on the wire, its place and its
field count — and after the last record fills `End` at the number of records
until `tpdf_command_stream_rewind`; `tpdf_command_stream_record` reads one by
its place and `tpdf_command_stream_count` counts them. `TpdfCommandKind`
numbers the kinds from zero, as every enum on this ABI is numbered, which is
why the wire's number crosses beside it. `tpdf_command_stream_field` fills a
`TpdfCommandField` with one field as plain values: a `TpdfCommandFieldTag`,
and an unsigned, a signed or a real, or a pointer and a count into the
handle's storage for bytes, reals, naturals or strings (each string a
`TpdfCommandBytes`), borrowed until the handle is freed; a reference is an
unsigned like any other. Two accessors read the tables a host draws from
without reading their fields one at a time: `tpdf_command_stream_outline`
fills a `TpdfCommandOutline` with a glyph's scope, font, code and segments,
and `tpdf_command_stream_image` a `TpdfCommandImage` with a decode's answer
(`TpdfImageAnswer`), size, window, samples and colours; asked about a record
of another kind, each refuses naming both kinds. `tpdf_command_stream_to_bytes`,
`_version`, `_usage`, `_page_index`, `_size`, `_pixel_size` and `_render`
project the facade's own — the usage the stream was written for as a
`TpdfUsage` beside a flag, 0 for a stream written for none, as a page's is;
the pixel size at a scale, whatever the format; the render at a scale and a
`TpdfPixelFormat`, as `tpdf_page_render` takes them — and
`tpdf_command_stream_free` releases the handle. The encoder,
`TpdfCommandEncoder` (`tpdf_command_encoder_new`, `_push`, `_finish`,
`_free`), takes commands back: each pushed as its kind and an array of
`TpdfCommandField`s, copied, and the finish writes them as a stream at this
build's version and reads it back as a parse does
(`CommandStream::from_records`), handing over the bytes or the reader's
refusal; it keeps its commands, so it finishes again. A kind or a tag its
enum does not declare, the end pushed, and null data with a count are
refused at the push, naming them. A command is read through a pointer the
caller passes, so Ruby's Fiddle calls every function, and no callback
crosses the boundary. The .NET, Java, Go and Ruby wrappers project these
calls (below).

**The command stream in Python and JavaScript** crosses directly from the
facade, as the rest of their surfaces do, through no C ABI between
(`bindings/python/src/read.rs`, `bindings/js/src/read.rs`), each a
projection with no logic of its own. `Document.command_stream(index)` and
`PdfDocument.commandStream(index)` hand back `Page::command_stream`'s bytes.
`CommandStream` and `PdfCommandStream` read them — `parse`, and
`parse_with`/`parseWith` under a `CommandBudgets`/`PdfCommandBudgets` whose
every budget starts at the design's default — and their refusal is a
`ValueError` or an `Error` carrying the reader's sentence. `records` is every
record in order, each a `CommandRecord`/`PdfCommandRecord`: its kind's number
on the wire, its `CommandKind`/`PdfCommandKind` where the build knows it (its
name, each field's name, whether it is the codec's and whether a command),
and its fields, each a `CommandField`/`PdfCommandField` of its tag — `tag`
the wire's number, `tag_name`/`tagName` its constructor's name — and its
value: `None`/`undefined`, an `int`/`BigInt`, a `float`/`number`, bytes, a
list of floats or a `Float64Array`, a list of `int`s or a `BigUint64Array`,
a list of bytes or an array of `Uint8Array`s, a real by its bits. `field(name)`
reads a field by the name its kind gives its place, and `read()` reads every
field through the facade's typed reader (`CommandRecord::read`), a
`CommandFields`/`PdfCommandFields` whose accessor of each tag — `unsigned`,
`flag`, `real`, `bytes`, `text`, `reals`, `naturals`, `strings`,
`reference`, and the bounded, exact, optional and appended ones beside them
— takes a field by its place and hands back its value, or raises a
`ValueError` or throws an `Error` with the facade's sentence naming the kind
and the field it could not read, which `wrong(what)` hands back for a reader
to raise. A field is made again by its tag's constructor, a record from its
kind's number and its fields, or from its kind's number and no fields and
then field by field (`CommandRecord::with`: `with_` in Python, where `with`
is a keyword, and `with` in JavaScript), each a new record, and
`from_records`/`fromRecords` writes them as a stream at this build's version,
read back as a parse reads it, so a stream decoded into a binding's own types
and written back is the facade's bytes. `COMMAND_STREAM_MAJOR` and
`COMMAND_STREAM_MINOR` are Python module attributes and JavaScript's
`commandStreamMajor()` and `commandStreamMinor()`. `to_bytes`/`toBytes`, `version`,
`usage`, `page_index`/`pageIndex`, `size`, `pixel_size`/`pixelSize` and
`render` project the facade's own, the render at a resolution in Python and a
scale in JavaScript, as each binding's page render takes it. `replay(device)`
is the device protocol: each record, in the stream's order, is handed to the
device's method named for its kind — `glyph_run`, `begin_group`,
`image_decode` in Python, `glyphRun`, `beginGroup`, `imageDecode` in
JavaScript (`CommandKind.method`), a kind the build does not know to
`unknown` — a kind the device has no method for is passed over, and an
exception a method raises ends the replay and is raised. In JavaScript a
record handed to `fromRecords` or a field to `new PdfCommandRecord` moves into
the engine, as wasm-bindgen moves every exported object a `Vec` takes, and
`with` borrows its field and its record. A
replay to a platform canvas is an example over the projection, never its API:
JavaScript's README replays a stream to a `CanvasRenderingContext2D`; Python's
standard library has no canvas that clips, blends or draws a cubic, so its
surface is the protocol alone. `bindings/python/tests/command_stream.py` and
`bindings/js/tests/command_stream.mjs` decode and write back the stream of a
page holding every kind of record, beside a stream of the four a page reaches
only past a budget or the depth cap or through a recording that composites
colorants, to the facade's bytes — each record also built field by field —
hold every field of both, read by each accessor of the typed reader its tag
answers, to its value and every other accessor to the facade's sentence, and
drive a recording device that hears every kind in the order the facade's
decoder gives them; each prints `COMMAND-STREAM: RAN`.

**The command stream in .NET and Java** projects the C ABI's calls one for
one (`bindings/dotnet/TinkerPdf.Read.cs`,
`bindings/java/src/io/github/ravindu_rev/tinkerpdf/CommandStream.java`).
`Document.CommandStream(index)` and `Document.commandStream(index)` hand back
the page's bytes, and `CommandStream.Parse`/`parse` reads them into a handle
whose refusal is the reader's sentence on a `PdfException` or
`TinkerPdfException` of `BadArgument`; `ParseWith`/`parseWith` reads them
under a `CommandBudgets`, a record of the five budgets (records and bytes a
`ulong` or a `long` holding its 64 bits, the depths a `uint` or an `int`)
whose `Default`/`defaults()` is the design's, a stream past one refused
naming it. `CommandStream.Major` and `Minor` in .NET and
`TinkerPdf.commandStreamMajor()` and `commandStreamMinor()` in Java are
`COMMAND_STREAM_MAJOR` and `COMMAND_STREAM_MINOR`. The cursor, `Next`/`next`, reads one
`Command` a call — its `CommandKind`, null for a kind the build does not
know, its number on the wire, its place and its field count — and the end
after the last until `Rewind`/`rewind`; `CommandAt`/`command`,
`FieldAt`/`field` and `RecordAt`/`record` read one by its place. A
`CommandField` is its `CommandFieldTag` and a value
copied out of the stream — an unsigned a `ulong` (in Java a `long` holding its
64 bits), a signed a `long`, a real a `double`, and an array a `byte[]`, a
`double[]`, a `ulong[]` (in Java a `long[]`) or a list of `byte[]` — equal to
another of the same tag and value, a real by its bits, and made again by its
tag's constructor. `Records()`/`records()` is every record in order,
`OutlineAt`/`outline` and `ImageAt`/`image` the two tables a host draws from
as `CommandOutline` and `CommandImage` (an `ImageAnswer`, the size, the
window, the samples and the colours), and `ToBytes`, `Version`, `Usage`
(a `Usage`, null for a stream written for none), `PageIndex`, `Size`,
`PixelSize` and `Render` project the facade's own. `CommandEncoder`
and `CommandStream.Encoder` push records by kind and fields and finish them
into bytes. `Replay`/`replay` hands each record, in the stream's order, to
the method of an `ICommandDevice` or a `CommandStream.Device` named for its
kind, a kind the build does not know to `Unknown`/`unknown`; every method
does nothing until a device implements it, and an exception a method throws
ends the replay. The four enums are transcribed by hand — .NET writes each
arm's number, Java declares the arms in the C order and passes `ordinal()` —
the C crate's
`the_command_stream_enums_have_the_numbers_the_bindings_transcribe` pins
every number, and `tests/binding_enums.rs` holds both bindings' arms to the
header's. A replay to a canvas is a device over the projection: the
.NET README replays a stream to `System.Drawing.Graphics`, which runs on
Windows only, and Java's smoke program replays the every-kind page to a
`Graphics2D` over an image and counts its ink. Each smoke program decodes the
stream of that page through its own types and writes it back to the
facade's bytes, beside the stream of the four kinds pushed by hand; drives
a recording device that hears every kind in the stream's order, a device
naming one method and one that throws; holds each outline and decode
accessor to its record's fields, the cursor's end and rewind, the replay's
render to the page's render and its pixel size to the render's at three
scales, the stream's version to the build's, its usage to the one the page
record pushed with each usage's number names, a parse under the design's
budgets and the largest to a parse, a parse under each budget set below what
the page's stream or a stream of its page record, an array of functions and
a pattern space pushed by hand needs to a refusal naming it, and the
encoder's and the reader's refusals; and exits non-zero on any difference.

**The command stream in Go and Ruby** projects the same calls one for one
(`bindings/go/read.go`, `bindings/ruby/lib/tinker_pdf.rb`).
`Document.CommandStream(index)` and `Document#command_stream(index)` hand back
the page's bytes, and `ParseCommandStream` and `CommandStream.parse` read them
into a handle whose refusal is an `*Error` or a `TinkerPdf::Error` of
`BadArgument` carrying the reader's sentence; `ParseCommandStreamWith` and
`CommandStream.parse_with` read them under a `CommandBudgets`, a struct of the
five budgets whose `DefaultCommandBudgets()` and `CommandBudgets.default` are
the design's, a stream past one refused naming it. `CommandStreamMajor()` and
`CommandStreamMinor()` in Go and `TinkerPdf::COMMAND_STREAM_MAJOR` and
`COMMAND_STREAM_MINOR`, read from the library as it loads, in Ruby are
`COMMAND_STREAM_MAJOR` and `COMMAND_STREAM_MINOR`. The cursor, `Next`/`next`, reads
one `Command` a call — its kind, the C ABI's -1 in Go and `nil` in Ruby for a
kind the build does not know, its number on the wire, its place and its field
count — and the end after the last until `Rewind`/`rewind`;
`CommandAt`/`command_at`, `FieldAt`/`field_at` and `RecordAt`/`record_at` read
one by its place, and `Records`/`records` every record in order. A
`CommandField` is its `CommandFieldTag` and a value copied out of the stream —
Go's a struct of the tag and the one of `Natural`, `Integer`, `Real`, `Bytes`,
`Reals`, `Naturals` and `Strings` the tag names, Ruby's an Integer, a Float, a
binary String or an Array of them — equal to another of the same tag and
value, a real by its bits, and made again by its tag's constructor
(`UnsignedField`, `CommandField.unsigned`, and so on). `OutlineAt`/`outline_at`
and `ImageAt`/`image_at` read the two tables a host draws from as a
`GlyphOutline` and a `DecodedImage` (an `ImageAnswer`, the size, the window,
the samples and the colours), and `ToBytes`, `Version`, `Usage`/`usage` (a
`Usage` and whether there is one in Go, a `Usage` or `nil` in Ruby),
`PageIndex`, `Size`, `PixelSize`/`pixel_size` and `Render` project the
facade's own. `NewCommandEncoder` and
`CommandEncoder.new` push records by kind and fields — Go writing each field
and its arrays into C memory for the length of the call, since Go memory
handed to C may hold no Go pointer — and finish them into bytes.
`Replay`/`replay` hands each record, in the stream's order, to the device's
method named for its kind, a kind the build does not know to
`Unknown`/`unknown`: Go's `CommandDevice` is an interface a device fills by
embedding `IgnoreCommands`, whose every method does nothing, and an error a
method returns ends the replay and is returned; Ruby's device includes
`TinkerPdf::CommandDevice`, whose every method does nothing, or responds to the
kinds it draws alone, the rest passed over, and an exception a method raises
ends the replay. Go names the header's own constants for the four enums
(`CommandGlyphRun CommandKind = C.TPDF_COMMAND_KIND_GLYPH_RUN`), so cgo checks
each number; Ruby writes them out, its end `CommandKind::END_` since `END` is
a Ruby keyword, and the C crate's
`the_command_stream_enums_have_the_numbers_the_bindings_transcribe` pins them.
Neither standard library has a 2D vector canvas — Go's `image/draw`
composites rasters and draws no paths — so each ships the device interface
alone. Each smoke program runs the leg the .NET and Java ones run, over the
same page and the same four kinds pushed by hand, and exits non-zero on any
difference.

**The write surface, and its shape.** What separates it from the read
surface is shape, not capability: `DocumentEditor::transaction(|tx| ..)` and
`DocumentBuilder::add_page(w, h, |page| ..)` take closures, and a closure does
not cross this boundary. Ruling 11 answers that — the facade carries the
closure-free equivalent, and the C ABI is a mechanical wrapping of a Rust API
that already exists: `DocumentEditor::checkpoint` / `restore` and
`DocumentBuilder::begin_page` / `push_page`, with both closure APIs
implemented as callers of them
([design/bindings-write.md](../design/bindings-write.md)).

*A checkpoint is a value, not an open transaction.* That is what makes it safe
to hand across an ABI where a `begin`/`commit`/`rollback` triple would not be:
taking one changes nothing, freeing one commits nothing because nothing was
pending, and `tpdf_editor_restore` is **idempotent** — restoring twice is
restoring once, which is what a host language's `finally` running after its own
`catch` needs. The checkpoint is borrowed rather than consumed, so one can
undo several attempts: the retry loop a closure cannot express.

*Five handles.* `TpdfEditor` (`tpdf_document_editor` / `_free`, and
`tpdf_editor_is_dirty` / `_page_count` / `_delete_page` / `_move_page` /
`_rotate_page` / `_insert_page` / `_set_crop_box` / `_append_content` /
`_field_count` / `_field_name` / `_field_value` / `_fill_field` /
`_set_checkbox` / `_select_radio` / `_checkpoint` / `_restore` / `_save`);
`TpdfCheckpoint` (`_free`); `TpdfBuffer` (`tpdf_buffer_data` / `_len` /
`_free`, borrowing until freed on the `TpdfBitmap` pattern exactly);
`TpdfBuilder` (`tpdf_builder_new` / `_free` / `_add_base_font` /
`_add_embedded_font` / `_set_subset_fonts` / `_add_image` / `_set_info` /
`_begin_page` / `_push_page` / `_set_outline` / `_finish`); and
`TpdfPageBuilder` (`tpdf_page_builder_text` / `_fill_rect` / `_image` /
`_set_fill_rgb` / `_set_stroke_rgb` / `_set_crop_box` / `_raw` / `_link` /
`_free`). An editor is independent of the document it came from —
`Document::editor()` clones the shared `Arc<CosDocument>` — so freeing the
document first is legal and the .NET `SafeHandle`s need no parent-child
keep-alive; a test asserts exactly that rather than leaving it inferred.

*Consuming calls are a double-free factory,* and that is the design problem
this surface has. `DocumentBuilder::finish(self)` and `push_page` and
the outline's `add_child` consume in Rust; a C caller has a pointer, and a
pointer that has been "consumed" is one the caller will still free and may
still use. So a consumable handle boxes an `Option`: the consuming call takes
the value and **records which call took it**, the handle stays live and stays
the caller's to free, and any later call on it is `SpentHandle` with a message
naming the call that spent it. Free therefore stays symmetric with allocation
and stays null-tolerant, exactly as everywhere else on this boundary. A page
begun and never pushed is simply freed, and the document is byte-for-byte what
it would have been — asserted, because that is the property that makes
abandoning a handle safe rather than merely non-fatal.

*`SkippedWidget` is a fourth outcome and does not flatten into failure.* A
fill has three answers, not two: a non-`Ok` status means **nothing was
written** (`NoSuchField`, `ValueRefused`, `FieldUnreadable` — 12.7.4.3, refusal
over truncation, because truncating hides a data error inside a file that then
looks correctly filled); `Ok` with an empty `TpdfFillReport` means the value
was written and every widget drawn; `Ok` with a non-empty one means the value
was written and those widgets were left showing whatever they showed before,
because 12.5.2's required `/Rect` is missing from them. Ruling 2 degrades
rather than failing; ruling 10 makes the degradation name its object, so
`tpdf_fill_report_widget` hands back the `ObjRef` as a number and generation
and `tpdf_fill_report_defect` the `TpdfWidgetDefect` — not only
`tpdf_fill_report_message`'s sentence about them.

*Two flat `#[repr(C)]` option structs.* `TpdfWriteOptions` maps `WriteOptions`,
with the booleans and the version pair widened to integers so a hand-written
P/Invoke has no packing to guess at. It carries `mode`, `linearize`, `version`,
`object_streams`, `compress`, `garbage_collect` and `encryption`. A field added
there is a layout change the header and every binding pin, so a C caller's save
crosses with the others at their defaults, and they are owed
to the [roadmap](../ROADMAP.md)'s bindings row. And
`tpdf_write_options_init` fills it with **the facade's own defaults** — because
a C caller who guesses them writes a different file than a Rust caller with the
same intent, which is the whole failure the parity suite exists to catch.
`TpdfEncryption` hangs off it or is null. **No binding invents entropy**: the
48 bytes are the caller's, and a length that is not 48 is `BadArgument` rather
than a buffer read to 48 out of whatever followed it in the caller's address
space. `TpdfDestination` carries all eight of `DestKind`'s arms rather than a
convenient subset, and spells `Option<f64>` as **NaN meaning null** (12.3.2.2's
"retain the current value") — unambiguous because the writer refuses a
non-finite number as a coordinate anywhere else, and cheaper than a presence
mask that can fall out of step with the values it describes.
`tpdf_destination_init_fit` exists because a *zeroed* `TpdfDestination` is
`/XYZ 0 0 0`, which is a different destination that merely looks like a
default.

*`EditRefused` is one status and not four,* on purpose. `delete_page`,
`move_page`, `rotate_page`, `insert_page`, `set_crop_box`, `set_checkbox`,
`select_radio` and `append_content` answer `bool` or `Option` on the facade and
name no reason: an index that does not exist and a page object that is not a
dictionary are the same `false` there. A C ABI that split them would be
guessing, and a caller would believe the guess — the same argument that keeps
the signature enums' payloads from crossing. What crosses instead is
provenance: the message names the call and the argument it refused
(`delete_page refused: index 99`), and `tpdf_editor_page_count` /
`tpdf_editor_field_count` let a caller tell the bounds case apart *before* the
call rather than after.

`#![forbid(unsafe_code)]` does not apply here — this is the one crate whose
job is the boundary — and `#![warn(missing_docs)]` does.

**Python** (`bindings/python`, PyO3 directly over the facade — not through
the C ABI, which would add a second error translation for nothing).
`tinker_pdf.Document(bytes)` copies the bytes once; `Document.open(path)`
reads the file on demand by the rule `tpdf` follows — through a file source
of positioned reads, kept when `answers_as_buffered` says it answers as its
bytes would, and otherwise read whole, once, in place — and `is_streamed`
says which it kept. A file that will not read raises as an unreadable file
raises; after the open a read that misses reads as absent, as every streamed
host's does. `page_count`, `page_text(i)`, `render(i,
dpi=)` returning a bitmap whose `data` is a buffer (`memoryview` into numpy
or Pillow, zero-copy), `set_fonts(bytes)`, `use_system_fonts(roots)`.
`render` and `page_text` release
the GIL, so a thread pool over pages is actually parallel. The read surface
is `metadata` (a `Metadata` whose absent entries are `None`), `pdf_version`,
`page_labels()`, `outline()` (nested `OutlineItem`s, each with a
`Destination` whose `kind` is "explicit", "named" or "uri"), `links(page)`,
`attachments()` (each with `data()`), `xmp_metadata()` and `warnings()`.
Signatures are `signatures()` and `verify_signatures(TrustAnchors, at=None)`:
every enum the facade answers with is its arm's name, and every arm's payload
— the revision a coverage ends at, the defect that makes it suspicious, why a
check was not made, the subject a chain names, a short key's bits — a sibling
attribute, which the C ABI cannot carry (a C enum has no payload) and a Python
object can. A `Signature` also carries `/Contents`, `/M`, `/ContactInfo`,
`/Filter`, `/FieldMDP` and its lenient-read warnings, which the C ABI does
not. One wheel per
platform, not per interpreter: `abi3-py39`, and the release workflow
asserts the `abi3` tag is in the filename.

**JavaScript / wasm** (`bindings/js`, wasm-bindgen directly over the
facade). `PdfDocument`, `pageCount`, `isEncrypted`, `authenticate`,
`mayPrint`, `pageWidth` / `pageHeight`, `pageText(i)`, `setFonts`,
`renderPage(i, scale)`; the read surface as `metadata`, `pdfVersion`,
`pageLabels()`, `outline()`, `links(page)`, `attachments()`,
`xmpMetadata()` and `warnings()`, with `PdfView` the one class both
directions share (`linkToPageView`, `setPageTargetView`); and signatures as
`signatures()` and `verifySignatures(PdfTrustAnchors, at)`, payloads and all,
as in Python — `at` a number of seconds, truncated as `Math.trunc` does, and
NaN, an infinity or a number past 2^63 thrown back rather than judged as the
epoch or the end of time; an attachment's declared `size` is a `BigInt`, the
facade's `i64` exactly, since the document writes that number and nothing
bounds it at 2^53;
`bitmap.data()` copies, `bitmap.viewUnsafeUntilNextAllocation()` aliases
wasm linear memory and silently becomes zero-length when a later allocation
grows the memory — `node_smoke.mjs` renders,
takes a view, renders larger and asserts the view's length is 0. The
dangerous call has the warning in its name. **ESM only, `--target web`**:
the `nodejs` target's CommonJS loads the `.wasm` with a synchronous read a
browser cannot do, so a dual package would be two builds of the engine that
can diverge, and ruling 11's point is that a binding has nothing to diverge
*with*. Node ≥ 18 runs the same file by handing `init` the bytes. The
package carries two target-feature builds of the one source (H-44): the
engine built with `-C target-feature=+simd128`, `tinker_pdf_js_bg.wasm`, and
built plain, `tinker_pdf_js_plain_bg.wasm`, and its entry, `loader.mjs`,
re-exports the glue and loads the first where the host's WebAssembly
validates a SIMD module and the second elsewhere (`simdSupported()`,
`wasmFile(simd)`); no threaded build ships. `bindings/js/pack.mjs` makes the
package of the two `wasm-pack` builds and refuses two whose glue differs, and
`node_smoke.mjs` holds a page drawn through each to the same bytes. The
package is `tinker-pdf-js`, name and version derived from `Cargo.toml` so
`cargo xtask versions` has no extra manifest to police. `release.yml` builds
both and gates each gzipped `.wasm` at 2.5 MiB, with every predefined CMap
in; `cmap-predefined` off is the switch for a host that renders no CJK. Between releases the
footprint is local proof: the same `.wasm` is built as the release builds it,
`wasm-pack build --release --target web --out-dir pkg bindings/js` under the
release's `RUSTFLAGS`, `-D warnings` and the flags `cargo xtask remap-paths`
prints, so the wasm names no path of the machine that built it, once per
build profile — the default, `bundled-fonts`, `cjk-fonts`, the four CJK
fallback faces without the Liberation set, and each fallback group's,
`fallback-scripts`, `fallback-scripts-limited`, `fallback-scripts-historic`,
`fallback-emoji`, `fallback-math`, `fallback-music` and `fallback-symbols`,
each of which the crate forwards to the facade as it forwards
`cmap-predefined` and the command takes as `-- --features <name>` —
and each is measured with the release's `gzip -9` and handed to
`cargo xtask footprint --profile <p> --gzipped <bytes> --run <revision>@<host>
--date <day>`, which holds it to the profile's figure in
`bindings/js/footprint.json` plus that figure's measured tolerance. A
figure is the size a clean local build of one revision makes, and its
tolerance the widest spread of that revision's size over five clean builds and
one more under the previous stable toolchain, the drift a floating `stable`
brings, with the runs and both compilers named beside it. Growth past the
tolerance fails, because a larger figure is the owner's price (ruling 19);
growth inside it passes unrecorded; a shrink passes and prints the `--record`
line that lowers the figure. The release's 2.5 MiB gate is the owner's to
raise, on the default profile's figure.

**.NET** (`bindings/dotnet`, C# over the C ABI). Every native handle lives
in a `SafeHandle`, so a document or bitmap is released exactly once even if
an exception unwinds past it. `Document.OpenFile(path)` reads the file on
demand by the rule `tpdf` follows. The file is a `FileStream` shared for
reading, writing and deletion, as `std::fs::File` opens the CLI's and Python's
sources, read at offsets through `RandomAccess`, so the engine's threads share
no cursor, its length fixed at open; it sits behind
`tpdf_document_open_streaming`'s vtable, whose three callbacks are delegates
held for the life of the process and whose context is a `GCHandle` the
vtable's `free` releases with the file. The document is kept when
`tpdf_document_answers_as_buffered` says so; otherwise the file is read whole
with `File.ReadAllBytes` and opened as bytes, and `IsStreamed` says which. A
file that will not open or read throws as `File.ReadAllBytes` throws; after
the open a read that misses reads as absent, as every streamed host's does.
`Document.Open(bytes)`, `PageCount`,
`PageText(i)`, `Render(i, scale)` with `bitmap.Pixels` as a
`ReadOnlySpan<byte>` valid while the bitmap lives, `SetFonts(bytes)`,
`UseSystemFonts(roots)`,
`ReadSignatures()` and `VerifySignatures(anchors, at)` — the last taking a
`TrustAnchors` it will not default for you and a `long?` instant whose
`null` is the flag the C ABI spells separately. The P/Invoke declarations
are written out, so the binding builds with nothing but the .NET SDK; one
of them, `tpdf_verdict_signer_validity`, is declared `ref` rather than
`out` because it returns a flag rather than a status and writes nothing
when the flag is 0, and an `out` would leave the caller reading stack
rubbish the compiler believed assigned. A NuGet package carries `runtimes/<rid>/native/`;
`cargo xtask nuget-stage` maps the host to its RID with a unit test, because
a package built with the wrong RID restores, compiles and throws
`DllNotFoundException` on first use, and `dotnet pack` on an empty
`runtimes/` produces a perfectly valid managed-only package.

**Go, Ruby and Java over the C ABI** (`bindings/go`, `bindings/ruby`,
`bindings/java`). Three thin wrappers, each nothing but the header in its
language's spelling: one method per C call, or a loop of calls over a list
the engine hands back, every enum carrying the C numbers, every
handle closed by its owner's `Close`/`close` (safe twice), and every string
and byte array handed back a copy that outlives its handle. None decides a
default: a save takes the options `tpdf_write_options_init` filled in, a
view the engine's own `tpdf_destination_init_fit`, and an encrypted save the
caller's 48 bytes of entropy. Go and Java call every function the header
declares; Ruby every one but `tpdf_document_open_streaming` (below). Each has
the parity program (below) and a smoke program that
renders blank-then-inked and then calls, once each, every declaration the
parity program does not reach — authentication against the two encrypted
fixtures, the editor's page operations, fields, checkpoint and restore, the
form-script calls, an encrypted save reopened with its password, an embedded
and subset face, the page builder's colours, crop box and raw operators —
so a declaration transcribed wrongly fails there rather than in a caller.

**Every arm of every enum is held to the header, not only the arms a script
uses.** The parity scripts send most enums across by one arm — the graphics
script one blend mode, one mask kind, one device space, one tiling type —
so a wrong number for any other arm would pass `bindings-parity` and every
smoke. Go and Swift name the header's own constants (`SoftMaskAbsent SoftMask =
C.TPDF_SOFT_MASK_ABSENT`), so the compiler checks each number; Ruby and
.NET write the numbers out and Java passes `ordinal()`, so its declaration
order is the number. `crates/tinker-pdf-ffi/tests/binding_enums.rs` reads
the committed header and the four bindings' sources as text and holds every
enum each carries to the header's: the same arms, none missing and none
extra, each with the header's number — Java's by position, Go's by the
constant it names, which must be its own arm and never a literal — and
Swift's statuses each to its own constant. The two enums no binding
keeps as a table, `TpdfTargetKind` and `TpdfSanitiseList`, are a literal 0
or 1 at the one place each crosses, and both arms of each cross in a parity
script; the command stream's four, `TpdfCommandKind`,
`TpdfCommandFieldTag`, `TpdfImageAnswer` and `TpdfUsage`, are carried by all
four and held to the header as every other enum is, Ruby's end spelled `END_`
because `END` is a Ruby keyword. Python and JavaScript name arms by string over the facade, so no
number crosses there; the same file holds each of their string-to-arm
lines, both directions, to the rule that the string is the arm's own name
(the page boundaries' `"trim"` for `TrimBox` the one stated exception).

- **Go** is cgo, and the only one of the three that compiles against the
  header rather than transcribing it, so cgo lays out every struct and
  every enum constant is the header's own.
  `bindings/go/tinkerpdf.go` links `target/release` with that directory as
  its run path, which is where the library's install name on Apple's
  platforms, `@rpath/libtinker_pdf_ffi.dylib`, sends the loader: the C ABI's
  build script sets it, so the library names no path of the machine that
  built it, and the hosts that open it by its path never read it. On
  Windows it links `tinker_pdf_ffi.dll` by name, because
  the directory also holds `tinker_pdf_ffi.lib`, the MSVC static library,
  which MinGW's ld takes for `-ltinker_pdf_ffi` before the DLL and cannot
  link; a Windows program has no run path, so `target/release` goes on
  `PATH` to run one, and no `CGO_LDFLAGS` is needed. The programs are
  `go run ./cmd/smoke testdata/simple-text.pdf FACE.ttf` and
  `go run ./cmd/parity testdata/form-fields.pdf` from `bindings/go`, the
  smoke program's command stream leg reading the checkout's Liberation Serif
  and an ICC profile from beside the `testdata` directory it is given. Every
  C call runs with its goroutine's OS thread locked until the error message
  has been read, because `tpdf_last_error_message` is per thread and a
  goroutine may otherwise move between the call and the read. Streaming is
  `OpenStreaming(Source)`: the vtable is built in C (it crosses by value and
  its members are C function pointers), its three callbacks are exported Go
  functions, and the context is a `cgo.Handle`, deleted by the `free`
  callback.
- **Ruby** is Fiddle, from the standard library, so there is no gem and no
  compiler: `ruby -Ilib test/smoke.rb …` and `ruby -Ilib test/write_parity.rb
  …` from `bindings/ruby`, loading `TINKER_PDF_LIB` or the release library in
  this checkout, the smoke script's command stream leg reading the face and
  the profile the Go one reads. Structs cross as packed strings; their layouts are the C
  crate's, pinned by `crates/tinker-pdf-ffi/tests/layout.rs` with
  `offset_of!`, so a field moved there fails there. The one function it does
  not call is `tpdf_document_open_streaming` (below).
- **Java** is the Foreign Function and Memory API (`java.lang.foreign`),
  written to the part of it that is the same in JDK 21 — where it is a
  preview API, compiled with `--enable-preview --release 21` and run with
  `--enable-preview` — and JDK 22, where it is final and **Java 22 and later
  drop the flag**. `cargo xtask bindings-parity` reads `javac -version` and
  picks the flags, so its local run proves the JDK the machine has, and the
  other JDK's claim rests on the API's documented equivalence, not on a run.
  Every downcall
  in `Native.java` is generated from the header, one line each; structs are
  written field by field at the offsets `layout.rs` pins; streaming is three
  upcall stubs in an arena the document owns, released after it.
  `--enable-native-access=ALL-UNNAMED` silences the restricted-method
  warning, and the library is `-Dtinkerpdf.library=` or `TINKER_PDF_LIB`.

**Swift** (`bindings/swift`) is **unverified source**: it has never been
compiled. It is a SwiftPM package whose
`CTinkerPdf` module imports the committed header through a shim (not a
copy, which would be a second transcription to drift), a `TinkerPdf` target
covering the core — open, text, render, validate, authenticate, the form
fill and save, the builder — and a `Smoke`
executable written to the same blank-then-inked pattern. It has no parity
program and is not in `bindings-parity`; the read surface,
document operations, signatures and streaming are owed, and so is a first
build.

**`set_fonts` everywhere.** The engine bundles no faces and reads no font
directories ([fonts](fonts.md)), so a document that embeds none extracts its
text perfectly and draws none of it. The `FontProvider` seam is projected
across every surface, and every smoke test renders *twice* — blank
without a face, inked with one — because "a bitmap of the right size came
back" passes on a build whose renderer does nothing at all.

**System fonts on every native surface.** The host's system-font provider,
`tools/sysfonts`' `SystemFontProvider` (the crate `tinker-pdf-sysfonts`), is
the one crate beside the facade ruling 11 lets a binding project (H-24;
[fonts](fonts.md), [design](../design/system-fonts.md)), and it is projected
the way `set_fonts` projects `SimpleFontProvider`: one call that constructs
it and installs it on a document, and nothing else.
`tpdf_document_use_system_fonts(doc, roots, root_lens, root_count)` takes
the roots — font directories, or font files — as the ABI passes a string by
length, two parallel arrays of each root's UTF-8 bytes, which need no
terminating NUL, and their lengths; a count of 0 is the running system's
font directories, and the arrays are then not read. A null root, a root that
is not UTF-8 and a null array with roots counted are `BadArgument`, naming
the root, and leave the document's provider as it was; a root that names
nothing is the provider's to pass over and name, not the ABI's to refuse.
Nothing is read by the call: the provider searches at the first page that
asks for a face, and the directories, the order of evidence, the bounds and
the cache are all the crate's. The C ABI depends on the crate, published
after the facade and before the C ABI, an edge `cargo xtask dag` declares.
Python's `Document.use_system_fonts(roots)` constructs the provider directly,
as `set_fonts` does, the roots a list of strings, none by default; .NET's
`UseSystemFonts(params string[] roots)`, Go's `UseSystemFonts(roots
...string)`, Ruby's `use_system_fonts(*roots)` and Java's
`useSystemFonts(String... roots)` each make the one C call, every root its
UTF-8 bytes. Each smoke program renders a fresh document blank and then
inked through the provider over one root, the face it was handed — a root
may be a font file — so it reads nothing else of the machine's. The
JavaScript binding has no such call: `wasm32-unknown-unknown` has no file
system and no font directory (NG-08), so a host there hands its faces over
through `setFonts`.

**Write parity is byte identity.** Two scripts with every
input pinned — *fill-and-save* opens `testdata/form-fields.pdf`, fills its
damaged field, its undamaged control field, a checkbox and a radio group and
saves incrementally; *build-a-document* registers a base font and an image,
draws two pages through `begin_page`/`push_page`, sets `/Info` and an outline
and finishes — run on every surface, and every surface must print the same
hash. That is the evidence for ruling 11: surfaces disagreeing would mean one
of them added something. The image both scripts draw is computed from a formula rather
than read from a file, so every language produces the same 64 bytes with no
fixture between them — a parity suite whose surfaces read the same *file*
proves only that they can read a file.

**The document operations are byte identity too.** *document-ops* opens
`testdata/outline-3level.pdf` and, through one editor, sets page labels,
attaches a file with a description, a MIME type and a creation date, sets
`/Title`, `/Author`, `/CreationDate` and `/Trapped`, writes an XMP packet,
sets a trim box and a bleed box and replaces the outline, then saves;
*sanitise* takes everything `Sanitise::ALL` names out of that artefact and
saves again, and writes its report down as *sanitise-report* — removed
entries with their holders and paths, deleted objects — so what went is
compared as well as what is left.

**And read parity is text identity.** A further script, *read-surface*, opens
three documents — `testdata/outline-3level.pdf` with five bytes in front of
its header, which the reader tolerates and reports, a two-page document each
surface builds itself with two links, a nested outline and an `/Info` title
outside ASCII beside an author that is empty rather than absent, and the
document-ops artefact — and writes down everything the read surface says
about each: version, page count, the eight `/Info` entries, `/Trapped`, page
labels, every page's five boundaries, the outline with its destinations,
every link with its action, every attachment with a hash of its bytes, the
XMP packet's hash and, last, every warning. The text is specified
byte for byte in `crates/tinker-pdf/examples/write_parity.rs`: strings and
byte strings as hex, numbers as the sixteen hex digits of their IEEE 754 bits,
because every language formats `1.5` differently and a parity check that
tolerated "close" in a coordinate would be measuring the formatters. Each
surface prints `READ sha256=` of it. *signatures* opens three documents the
signature tests commit — an ECDSA P-256
signature, an `adbe.pkcs7.sha1` one and an RFC 3161 document timestamp —
and a fourth made from the first, and writes down every signature as read
and every verdict twice, anchored to the document's own root (or to nothing,
for the timestamp, which is what reaches `no-anchors`), judged at no instant
and at the epoch. The fourth, `ecdsa-p256-altered`, is `ecdsa-p256.pdf` with
the first `verdict path` in its bytes changed to `verdict PATH` — inside the
signed range and the same length — so it is the one verdict whose document
digest (`differs`) and signature check (`verified`) disagree, and a surface
that read those two answers from each other's accessor disagrees with the
rest. Only what the C ABI carries goes into the text, so every
surface can produce it; the payloads Python and JavaScript carry besides are
asserted in their own scripts against what the fixtures are known to be.

**And the options a save takes.** The scripts above save with the defaults
but the mode, so a surface that dropped linearization, the version, object
streams, compression or garbage collection on the way to the engine would
agree with every surface that did not. Two more scripts cover them:
*save-options* opens the document-ops artefact, deletes page 1 and
appends `0 0 m 100 100 l S` to page 0 (something for garbage collection to
drop and an unencoded stream for compression to compress), then saves a
rewrite declaring PDF 2.0 with object streams, compression and garbage
collection; *save-linearized* is the same save linearized. It is a second
script rather than one save with everything on because the linearizer sets
object streams and compression aside — a linearized save with either turned
off is the same bytes — so a single save would not see two of the options.
Encryption is the one left to the smoke programs, which reopen an encrypted
save with its password, because the artefact would need the password to be
validated here.

**And the forms surface, both halves.** *forms* opens the form fixture and,
through one editor, creates a field of every kind `add_field` makes — a text
field with a value and a `/MaxLen`, a required check box that starts ticked,
a radio group of two buttons with the second selected, a combo box with a
font size and a list box — then reads `form-fields.xfdf` (one of the
hand-written fixtures under `crates/tinker-pdf/tests/form_data/`), applies
it, and saves. *form-data* writes down each created field's reference, the
widget the apply wrote a value for and could not draw (the fixture's
`/Rect`-less one, `7.0`), and then, for eight sets of form data — the forms
artefact's own fields, the four fixtures, `hierarchy.fdf` altered three ways
so the reader leaves the `value-unreadable`, `unnamed` and `tree-cut`
warnings the fixtures never reach, a set built a field at a time and a set
holding a character XML 1.0 cannot carry — its source, every field with its
value's shape and strings, every warning, and the hashes of the data written
back as FDF and as XFDF (`refused` for the last); and last, that bytes which
are neither format are refused by each reader. The altered FDF is there for
the reason the altered signed document is: without it, a surface that
spelled one of those three warnings as another would agree with every surface.

*graphics* builds a two-page document declaring PDF 2.0 with every one of
the builder's graphics resources used: a standard font under a named
encoding drawn by code with both spacings, an isolated grey transparency
group with a matrix and a plain form, a graphics state with both alphas, a
blend mode and a luminosity soft mask over the group with a backdrop and a
second that only turns the mask off, a tiling pattern with a matrix filling
and stroking, a bleed box, and an image the second page does not name, the
list being cleared before it.

*command-stream* reads the graphics artefact back as command streams: for
each of its pages in order, the page's stream is decoded into the surface's
own records and fields, each field is made again through the constructor its
tag names and each record again from its kind and those fields, and the
records are written back — through `CommandStream.from_records` in Python,
`PdfCommandStream.fromRecords` in JavaScript and the encoder over the C ABI
in .NET, Java, Go and Ruby. The surface prints `READ sha256=` of the bytes
written back, page after page. A surface whose decode drops, reorders or
alters a field, or whose encoder writes one otherwise, prints another hash;
the facade's example does the same through `CommandRecord::new` and
`CommandRecord::with`.

*tagged* builds a two-page tagged document through `open_tag` and
`close_tag`: the catalog's `/Lang`, a custom type mapped to `H1` with a
title, a paragraph with a language and an actual text opened on page one and
closed on page two, a figure with alternate text, a span with an expansion
and an identifier, an element kept empty and two keyed halves of one
element drawn out of their reading order (a key that lost its order would
read them the other way round); a close with nothing open is refused on
every surface and changes
nothing.

Beside those, every surface runs the scripts of `bindings/parity`, which the
generator makes a program of on each (*The generated projections*, below). What
a script writes down is recorded whole, in `<name>.txt` beside it, and a
surface that differs is told by the first line it differs in. The C ABI runs
them from a C program over the two headers, `crates/tinker-pdf-ffi/parity`,
built as C99 with every warning an error, and JavaScript from the package
built with the feature `whole-surface`.

`cargo xtask bindings-parity` is the gate, and it is built around two different
failures. A **mismatch** is the one everybody thinks of. An **absent line** —
a surface that ran, exited zero and printed no `WROTE sha256=` at all, or left
no text of a script — is the one that gets shipped, because a script that silently does nothing looks
exactly like a passing one; both exit non-zero. A surface whose artefact is not
installed on the machine is **SKIPPED**, by name and with the reason, and the
run says how many ran and how many did not (ruling 13), so a run that quietly
found no interpreter cannot pass. `--require-all` turns every skip into a
failure, and that is what the local run that proves a change to the bindings
passes, after building and installing every artefact with Go, Ruby and a JDK
on `PATH`. The
three bindings over the C ABI are skipped, by name, when the release library is
not built or their toolchain is not on `PATH`; Java's compile is a step that
must succeed first, so a binding that does not compile fails rather than skips.
The Go surface runs with the library search path set to `target/release`
alone, because under `cargo run` it otherwise holds `target/debug/deps`, where
a test build can leave an older `libtinker_pdf_ffi`, and the loader prefers the
search path to the program's run path. On Windows, where the loader searches
`PATH` and `cargo run` puts `target/debug/deps` at its head, `target/release`
is put in front of it.

**Agreement is not enough, and this is what makes it enough.** Seven
byte-identical outputs tell you nothing if all seven are wrong. So every surface
re-opens its own artefact through this engine's strict structural validator and
refuses to print a hash for a file that is not clean — which is why `validate()`
is projected on every surface (`tpdf_document_validate` and the `TpdfDefects`
handle on the C ABI, `Document.validate()` in Python and JavaScript,
`Document.Validate()` in .NET, and the same call in Go, Ruby and Java). Under ruling 13 that validator is
first-party, and that is precisely why it can be a gate here rather than an
external step somebody might not have installed.

The recorded hashes live in `xtask/src/parity.rs` rather than beside the
synthesised-document hashes in `crates/tinker-pdf/tests/determinism.rs`. Those
are a *rendering* claim's fingerprints, moved only by the renderer or the
synthesiser, and interleaving a bindings hash among them would make a writer
change read as a determinism regression to whoever opened that file next. One
place, and every surface compared to *it* rather than to each other, so a
legitimate writer change is one recorded update instead of seven flaky suites.

**Packaging, and the release on the owner's merge.** `cargo run -p xtask --
release` walks wheel, npm package, NuGet package and crates in an order
computed from the manifests. The dry run is the default and `--execute` is
the flag that publishes, because a half-published release cannot be
retracted from crates.io. **Nothing is published to any registry**, and the
facade does not freeze before 0.1.0. `release.yml` runs on every push to
`main`, which is the owner's merge of `develop`, and has no other trigger:
CI's tests first, then a preflight — `cargo xtask check`, and whether the
workspace version already has a `v<version>` tag. A merge that does not change
the version releases nothing. For an untagged version it packages the crates
and verifies them against each other; builds an abi3 wheel per platform
(Linux, Windows, macOS), the npm package, held to its 2.5 MiB gzipped gate
and installed and rendered in Node, and the NuGet package with its three
native libraries (linux-x64, win-x64, osx-arm64); runs the browser demo's
check; and a final job counts the three abi3 wheels, the npm package's two
`.wasm` builds and the `.nupkg` and fails unless all are there. Each of those builds
remaps the paths a panic message would carry, the checkout's, cargo's home
and the toolchain's sources, with the flags `cargo xtask remap-paths` prints
on the machine that builds it (the wheel's Linux container asks for its own),
and its job holds the binary to carrying no path of the runner with
`cargo xtask remap-paths --check`, which reads a wheel entry by entry. Then
it publishes:
the crates to crates.io in dependency order by `cargo xtask release --execute
--only crates`, the wheels to PyPI with `maturin upload --skip-existing`, the
npm package unless npm already has that version, and the NuGet package with
`--skip-duplicate`; and last it tags the commit `v<version>` and makes a
GitHub release.

`cargo publish --dry-run` resolves dependencies against the live index, and
nothing named `tinker-pdf-*` is published there, so every crate above the
leaves fails a plain dry run with `no matching package named
tinker-pdf-crypto` — which reads exactly like a broken manifest and is not
one — and the plain dry run reports those steps as unprovable.

`cargo run -p xtask -- release --local-registry` proves them. Each crate's
registry dependencies are patched at `target/package/<name>-<version>/` — the
unpacked archive the previous step left behind — so every crate is *verified
against the same bytes its dependents would download*, which is nearer to a
real publish than building against this checkout would be. The patch set is
everything published before that crate: one level deep is not enough, because a
packaged dependency has registry dependencies of its own, and the whole
workspace is too much, because nothing is packaged when the first crate runs;
`each_crate_is_patched_against_the_ones_before_it` in `xtask/src/release.rs`
pins the width. Under it nothing is unprovable, and the one step skipped is
`dotnet nuget push`, which has no harmless form.

**Every artefact is built under one release profile.** Every package is a
member of the root workspace, `bindings/js` and `bindings/python` among them
(ruling 25), and cargo reads a profile from the workspace root alone, so the
C ABI, the `.wasm` and the wheels are all built under the root's
`[profile.release]`: thin LTO and one codegen unit. `cargo xtask profiles`,
part of `cargo xtask check`, refuses a `[profile]` table in any member's
manifest, which cargo would ignore with a warning that fails no build, so a
profile change is made once, in the root, for every artefact. Membership is
also what makes each artefact the same bytes from any checkout path: cargo
names a member's symbols from its path inside the workspace, and would name
a path dependency outside the building workspace from its absolute path. On
Windows the wheel's extension module and the C ABI's DLL are linked with
`/Brepro`, which each one's build script passes, so the MSVC linker derives
the stamps it would take from the clock from the library's contents.

## API

```python
import tinker_pdf
doc = tinker_pdf.Document(open("file.pdf", "rb").read())
doc.set_fonts(open("DejaVuSans.ttf", "rb").read())
bitmap = doc.render(0, dpi=150.0)
memoryview(bitmap.data)

editor = doc.editor()
# Three outcomes, not two: this raises when nothing was written, and returns
# a list — empty or not — when the value was written.
for widget in editor.fill_field("name", "Ada Lovelace"):
    print(f"not drawn: {widget}")          # 7 0 R: no usable /Rect (12.5.2)

with editor.transaction():                 # checkpoint, `with`, restore
    editor.set_checkbox("agree", True)
    editor.select_radio("colour", "red")

data = editor.save(mode="incremental")     # bytes; the original is a prefix
assert tinker_pdf.Document(data).validate() == []

builder = tinker_pdf.DocumentBuilder()
builder.add_base_font(b"F1", b"Helvetica")
page = builder.begin_page(200.0, 200.0)    # the resource snapshot is *here*
page.text(b"F1", 14.0, 20.0, 170.0, "Page one")
builder.push_page(page)                    # consumes the page
builder.set_outline([tinker_pdf.OutlineEntry("Page one", page=0)])
pdf = builder.finish()                     # consumes the builder
```

```js
import init, { PdfDocument, PdfWriteOptions } from 'tinker-pdf-js';
await init();
const doc = new PdfDocument(bytes);
const bitmap = doc.renderPage(0, 1.0);
const pixels = bitmap.data();          // a copy; safe to keep

// There is no editor.transaction(callback): an exported method borrows its
// `this` for the whole call, so JavaScript running inside one that touched the
// same editor would hit wasm-bindgen's "recursive use of an object detected".
// Checkpoint, host control flow, restore — three lines, in the host.
const editor = doc.editor();
const mark = editor.checkpoint();
try {
  editor.fillField('name', 'Ada Lovelace');
} catch (e) {
  editor.restore(mark);
  throw e;
} finally {
  mark.free();
}

const options = new PdfWriteOptions();   // the engine's defaults, not zeros
options.setMode('incremental');
const saved = editor.save(options);      // a copy, never a view into wasm
```

```csharp
using var document = Document.Open(File.ReadAllBytes("file.pdf"));
document.SetFonts(File.ReadAllBytes(@"C:\Windows\Fonts\arial.ttf"));
using var bitmap = document.Render(0, scale: 2.0);
ReadOnlySpan<byte> pixels = bitmap.Pixels;

using var signatures = document.ReadSignatures();
using var anchors = new TrustAnchors();      // empty: the host trusts nothing
anchors.Add(File.ReadAllBytes("root.der"));  // or says what it does
using var verdicts = document.VerifySignatures(anchors);
for (uint i = 0; i < signatures.Count; i++)
{
    // Four answers, never one boolean.
    _ = (signatures.CoverageOf(i), verdicts.DocumentDigestOf(i),
         verdicts.SignatureCheckOf(i), verdicts.ChainOf(i));
}

using var editor = document.CreateEditor();   // outlives `document`
foreach (var widget in editor.FillField("name", "Ada Lovelace"))
{
    Console.WriteLine($"not drawn: {widget}");  // 7 0 R: no usable /Rect (12.5.2)
}

editor.Transaction(() =>                      // checkpoint, try, restore
{
    editor.SetCheckbox("agree", true);
    editor.SelectRadio("colour", "red");
});

var saved = editor.Save(new WriteOptions { Mode = WriteMode.Incremental });

using var builder = new DocumentBuilder();
builder.AddBaseFont("F1"u8.ToArray(), "Helvetica"u8.ToArray());
using (var page = builder.BeginPage(200.0, 200.0))   // snapshot is *here*
{
    page.Text("F1"u8.ToArray(), 14.0, 20.0, 170.0, "Page one");
    builder.PushPage(page);                          // consumes the drawing
}
var pdf = builder.Finish();  // a second Finish is Status.SpentHandle
```

```c
TpdfDocument *doc = NULL;
if (tpdf_document_open(bytes, len, &doc) == 0 /* TpdfStatus::Ok */) {
    TpdfBitmap *bm = NULL;
    tpdf_page_render(doc, 0, 2.0, 2 /* TpdfPixelFormat::Rgb8 */, &bm);
    /* tpdf_bitmap_width(bm), tpdf_bitmap_stride(bm), tpdf_bitmap_data(bm, ...) */
    tpdf_bitmap_free(bm);

    TpdfSignatures *sigs = NULL;
    TpdfTrustAnchors *anchors = tpdf_trust_anchors_new();
    TpdfVerdicts *verdicts = NULL;
    tpdf_document_signatures(doc, &sigs);
    tpdf_document_verify_signatures(doc, anchors, 0 /* judge validity */, 0, &verdicts);
    for (uint32_t i = 0; i < tpdf_signatures_count(sigs); i++) {
        char *reason = NULL;             /* NULL on Ok means /Reason is absent */
        tpdf_signature_reason(sigs, i, &reason);
        tpdf_string_free(reason);
    }
    tpdf_verdicts_free(verdicts);
    tpdf_trust_anchors_free(anchors);
    tpdf_signatures_free(sigs);

    tpdf_document_free(doc);
}
```

```c
/* Fill a form and save incrementally. */
TpdfEditor *ed = NULL;
tpdf_document_editor(doc, &ed);
tpdf_document_free(doc);              /* legal: the editor holds its own */

TpdfFillReport *report = NULL;
if (tpdf_editor_fill_field(ed, "name", "Ada Lovelace", &report) == 0) {
    /* Ok, and the report may still be non-empty: value written, some
       widget not drawable. That is a fourth outcome, not a failure. */
    for (uint32_t i = 0; i < tpdf_fill_report_count(report); i++) {
        uint32_t num = 0; uint16_t gen = 0;
        tpdf_fill_report_widget(report, i, &num, &gen);
    }
    tpdf_fill_report_free(report);
}

TpdfWriteOptions options;
tpdf_write_options_init(&options);    /* the facade's defaults, not zeros */
options.mode = 1;                     /* TpdfWriteMode::Incremental */

TpdfBuffer *out = NULL;
tpdf_editor_save(ed, &options, &out);
/* tpdf_buffer_data(out, &len) borrows until tpdf_buffer_free */
tpdf_buffer_free(out);
tpdf_editor_free(ed);

/* Build a document. begin_page/push_page, because closures do not cross. */
TpdfBuilder *b = NULL;
tpdf_builder_new(&b);
tpdf_builder_add_base_font(b, (const uint8_t *)"F1", 2,
                           (const uint8_t *)"Helvetica", 9);

TpdfPageBuilder *page = NULL;
tpdf_builder_begin_page(b, 200.0, 200.0, &page);
tpdf_page_builder_text(page, (const uint8_t *)"F1", 2, 14.0, 20.0, 170.0,
                       "Page one");
tpdf_builder_push_page(b, page);      /* consumes the drawing */
tpdf_page_builder_free(page);         /* the handle is still yours */

TpdfBuffer *pdf = NULL;
tpdf_builder_finish(b, &pdf);         /* consumes the document */
/* a second finish here is TpdfStatus::SpentHandle (12), never a double free */
tpdf_buffer_free(pdf);
tpdf_builder_free(b);
```

**The header is `crates/tinker-pdf-ffi/include/tinker_pdf.h`**, generated by
cbindgen 0.29 from `crates/tinker-pdf-ffi/cbindgen.toml` and committed,
because a C, Go or Swift caller needs it in the tree and `cargo build` runs
nothing but rustc. The `extern "C"` items under `crates/tinker-pdf-ffi/src/`
remain the contract and the header is their spelling. Two things keep a
committed generated file from drifting: `tests/header.rs` reads both as text
and fails when an export is missing from the header or a declaration names
nothing — it spawns nothing (ruling 13) — and the bindings' local proof
regenerates the header with cbindgen 0.29.4 and fails on any difference from
the committed one, which is what catches a signature that moved under an
unchanged name. The .NET binding's P/Invoke declarations and
the Ruby binding's `extern` lines are worked transcriptions of it, the Java
binding's downcalls are generated from it, Go compiles against it and Swift
imports it as a module. What a transcription cannot see from the header is a
struct's padding, so `tests/layout.rs` pins the size and every field offset of
every struct a binding packs by hand.

Each of the first three bindings' READMEs ([js](../../bindings/js/README.md),
[python](../../bindings/python/README.md),
[dotnet](../../bindings/dotnet/README.md)) carries its build, smoke-test and
packaging commands; the Go, Ruby, Java and Swift bindings carry theirs in
their sources' opening comments and in the section above. None of the four is
packaged.

## The generated projections

Every surface has two halves: what is written by hand, and what `cargo xtask
bindings-project` writes from the facade's sources
([design/bindings-write.md](../design/bindings-write.md), *The projection is
generated*). `bindings/projection.spec` says which items it projects, an area
at a time; `bindings/projection.ledger` keeps the numbers a host was compiled
against; `bindings/parity/<name>.parity` calls every item of an area on every
surface, and `<name>.txt` beside it is what each must write down. `cargo xtask
check` writes it all again in memory and fails on a file that differs.

A type of the facade that is data — an enum, or a struct with every field
public — crosses whole, as the language's own data: a record in .NET and Java,
a struct in Go, a `Struct` in Ruby, a class of read-only attributes in Python,
an object with a TypeScript interface in JavaScript, and on the C ABI a
`TpdfValue` that `tinker_pdf_values.h` reads field by field. Its methods are
calls on it, each a crossing of its own, and one that changes the value hands
back what it became.

```csharp
var page = new Rect(0, 0, 595, 842);
Rect? shared = page.Intersect(new Rect(500, 800, 700, 900));
```

```go
page := tinkerpdf.Rect{X1: 595, Y1: 842}
shared, err := page.Intersect(tinkerpdf.Rect{X0: 500, Y0: 800, X1: 700, Y1: 900})
```

```python
page = tinker_pdf.Rect(0, 0, 595, 842)
shared = page.intersect(tinker_pdf.Rect(500, 800, 700, 900))
```

```c
TpdfRect *page = tpdf_rect_new(0, 0, 595, 842);
double width = 0;
TpdfStatus status = tpdf_rect_width(page, &width);
tpdf_value_free(page);
```

What is projected: `Rect` and `Quad` with their calls, and what a build is,
`build_info`. In JavaScript the generated half stands behind the feature
`whole-surface`, off in the published module, whose size the release gates
(ruling 19).

## Coverage

`cargo xtask bindings-coverage` lists every public facade item against the C
ABI and each binding, and `cargo xtask check` runs it with the other checks,
so a facade item that lands with no projection, no owed row and no refusal
fails the gates (`xtask/src/coverage.rs`). An item is a public type, function,
constant or static, or a public inherent method of a public struct, enum or
union, named by its path from the facade's root (`Document::open`,
`pdfa::Profile`): the check walks `crates/tinker-pdf/src/lib.rs` and its public
modules and follows each `pub use` into the facade's own modules and the
engine crates it re-exports from, to the definition, whose `impl` blocks in
that crate give its methods; an item reached by two paths is one, under the
shorter. Test modules, `#[doc(hidden)]` items and restricted visibility are
not the surface. Hidden is how plumbing that crosses an engine crate's edge
stays off it where restricted visibility cannot reach: the editor's record of
the copies a save writes, `DocumentEditor::record_copy` and
`DocumentEditor::copies`, which the facade's redactor writes and the
validate-on-save helper's tests read, so no caller needs them
([design/validate-on-save.md](../design/validate-on-save.md)). A variant or a field crosses with its type, and a row below may name
one. The surfaces are read from their sources: the C ABI's `tpdf_*` functions
and `Tpdf*` types from the header, each function with the types its
declaration names; the functions each of .NET, Go, Ruby and Java calls —
`Native.tpdf_*`, or `C.tpdf_*` in Go — outside the declarations each
transcribes, and the types its generated files declare; Python's `#[pyclass]`
classes by their Python names, their `#[pymethods]`, the `#[pyfunction]`s, the
module's attributes, each `module.add("NAME", …)` by its name, and what the
generated modules put in it, with a class for each type of the table in
`tinker-pdf-values`; JavaScript's `#[wasm_bindgen]` classes, methods and
functions, and the types its TypeScript exports. The check takes nothing from
the generator, so an item the generator lost is an item a surface lacks.

The join is by name where the names agree and by the **Projections** table
where they do not. On the C ABI a method `T::m` is `tpdf_<t>_m`, `<t>` the
type's name in snake case or the prefix its row gives (`DocumentEditor`
crosses as `TpdfEditor`, its methods as `tpdf_editor_*`), a function `f` is
`tpdf_f`, and a type is its `Tpdf` type or its methods; a wrapper has an item
when it calls every function the C ABI crosses it by — any one, for a type —
or, for a type the C ABI crosses alone, a function whose declaration names it.
Python and JavaScript have a method when the class of its type's name has it
— `Pdf` and the name on JavaScript, or the classes a row gives — and a
function when the module exports it. A constant is a function of its path in
lower case, or, in Python, an attribute of its module; one a surface has under
another name has a row. A row's names are its own item's: two types defined under one name
and re-exported as two items (`CommandField` and the forms' `Field`) keep
apart. A row's cell overrides the join on its
surface: the names it lists must all be there, an empty cell keeps the join,
and `—` says the item is not on that surface.

An item a surface lacks passes when the **Owed** table owes it there to a
step of SU-12 still in [roadmap/SU.md](../roadmap/SU.md), or when a
backticked name in the What column of **Refused by name** matches it; a name
matches exactly, and `T::*` matches `T` and everything under it. Anything else
fails, with the surfaces that lack it, and so does a ledger that has drifted:
a row naming no item, a projection naming what its surface lacks, an owed row
whose step has left the roadmap, and an owed name none of whose items is still
missing where it is owed. A step of SU-12 that projects its area takes its
owed rows off in the commit that lands it. The listing is one line an item,
its standing on each surface — `yes`, `owed SU-12.n`, `refused` or `MISSING` —
then the tally:

```sh
cargo xtask bindings-coverage
```

## Projections

| Facade | C ABI | Python | JavaScript |
| --- | --- | --- | --- |
| `DocumentEditor` | `TpdfEditor` | `Editor` | `PdfEditor` |
| `DocumentBuilder` | `TpdfBuilder` | `DocumentBuilder` | `PdfBuilder` |
| `Document::open` | `tpdf_document_open` | `Document.new` | `PdfDocument.new` |
| `Page::render` | `tpdf_page_render` | `Document.render` | `PdfDocument.render_page` |
| `Page::text` | `tpdf_page_text` | `Document.page_text` | `PdfDocument.page_text` |
| `Page::size` | `tpdf_page_size` | `Document.page_size` | `PdfDocument.page_width`, `PdfDocument.page_height` |
| `Page::command_stream` | | `Document.command_stream` | `PdfDocument.command_stream` |
| `CommandStream::records` | `tpdf_command_stream_count`, `tpdf_command_stream_next`, `tpdf_command_stream_record`, `tpdf_command_stream_field` | | |
| `CommandStream::from_records` | `tpdf_command_encoder_new`, `tpdf_command_encoder_push`, `tpdf_command_encoder_finish` | | |
| `CommandRecord` | `TpdfCommand`, `tpdf_command_stream_record` | `CommandRecord` | `PdfCommandRecord` |
| `CommandRecord::new` | `tpdf_command_encoder_push` | | |
| `CommandRecord::with` | `tpdf_command_encoder_push` | `CommandRecord.with_` | `PdfCommandRecord.with` |
| `CommandRecord::command_kind` | `tpdf_command_stream_record` | | |
| `CommandRecord::read` | `tpdf_command_stream_field`, `tpdf_command_stream_outline`, `tpdf_command_stream_image` | | |
| `CommandField` | `TpdfCommandField` | `CommandField` | `PdfCommandField` |
| `CommandField::tag` | `tpdf_command_stream_field` | | |
| `CommandField::bytes` | `tpdf_command_encoder_push` | | |
| `CommandKind` | `TpdfCommandKind`, `TpdfCommand`, `tpdf_command_encoder_push` | | |
| `CommandBudgets` | `TpdfCommandBudgets` | `CommandBudgets` | `PdfCommandBudgets` |
| `CommandStreamError` | `TpdfStatus`, `tpdf_last_error_message` | `CommandStream.parse`, `CommandStream.parse_with`, `CommandStream.from_records`, `CommandFields` | `PdfCommandStream.parse`, `PdfCommandStream.parseWith`, `PdfCommandStream.fromRecords`, `PdfCommandFields` |
| `COMMAND_STREAM_MAJOR` | `tpdf_command_stream_major` | `COMMAND_STREAM_MAJOR` | `commandStreamMajor` |
| `COMMAND_STREAM_MINOR` | `tpdf_command_stream_minor` | `COMMAND_STREAM_MINOR` | `commandStreamMinor` |
| `DocumentEditor::set_title` | `tpdf_editor_set_info` | | |
| `DocumentEditor::set_author` | `tpdf_editor_set_info` | | |
| `DocumentEditor::set_subject` | `tpdf_editor_set_info` | | |
| `DocumentEditor::set_keywords` | `tpdf_editor_set_info` | | |
| `DocumentEditor::set_creator` | `tpdf_editor_set_info` | | |
| `DocumentEditor::set_producer` | `tpdf_editor_set_info` | | |
| `DocumentEditor::set_creation_date` | `tpdf_editor_set_info_date` | | |
| `DocumentEditor::set_modification_date` | `tpdf_editor_set_info_date` | | |
| `DocumentEditor::set_bleed_box` | `tpdf_editor_set_page_boundary` | | |
| `DocumentEditor::set_trim_box` | `tpdf_editor_set_page_boundary` | | |
| `DocumentEditor::set_art_box` | `tpdf_editor_set_page_boundary` | | |
| `DocumentBuilder::with_version` | `tpdf_builder_new_with_version` | | |
| `VERSION` | `tpdf_version` | `__version__` | `version` |
| `Document::with_fonts` | `tpdf_document_set_fonts` | `Document.set_fonts` | `PdfDocument.set_fonts` |
| `FontProvider` | `tpdf_document_set_fonts` | `Document.set_fonts` | `PdfDocument.set_fonts` |
| `SimpleFontProvider` | `tpdf_document_set_fonts` | `Document.set_fonts` | `PdfDocument.set_fonts` |
| `SimpleFontProvider::new` | `tpdf_document_set_fonts` | `Document.set_fonts` | `PdfDocument.set_fonts` |
| `SimpleFontProvider::with_bold` | `tpdf_document_set_fonts` | `Document.set_fonts` | `PdfDocument.set_fonts` |
| `SimpleFontProvider::with_italic` | `tpdf_document_set_fonts` | `Document.set_fonts` | `PdfDocument.set_fonts` |
| `SimpleFontProvider::with_bold_italic` | `tpdf_document_set_fonts` | `Document.set_fonts` | `PdfDocument.set_fonts` |
| `Document::metadata` | `tpdf_document_info` | | |
| `Metadata` | `tpdf_document_info` | | |
| `OutlineItem` | `tpdf_outline_item` | | |
| `Link` | `tpdf_link_rect` | | |
| `Action` | `tpdf_link_action` | | |
| `Attachment` | `tpdf_attachment_name` | | |
| `EmbeddedFile` | | `Editor.attach_file` | `PdfEditor.attach_file` |
| `Warning` | `tpdf_warning_message` | | |
| `SkippedWidget` | `tpdf_fill_report_widget` | | |
| `Verdict` | `tpdf_verdicts_count` | | |
| `PageBoundary` | `TpdfPageBoundary`, `tpdf_page_boundary` | `Document.page_box` | `PdfDocument.page_box` |
| `Page::boundary` | | `Document.page_box` | `PdfDocument.page_box` |
| `Page::links` | | `Document.links` | `PdfDocument.links` |
| `LabelStyle` | `TpdfLabelStyle`, `tpdf_editor_set_page_labels` | `Editor.set_page_labels` | `PdfPageLabelRange.new` |
| `PageLabelRange` | | `Editor.set_page_labels` | |
| `ExtGState` | | `DocumentBuilder.add_ext_gstate` | |
| `SoftMask` | — | | |
| `BlendMode` | `TpdfBlendMode`, `tpdf_builder_add_ext_gstate` | `DocumentBuilder.add_ext_gstate` | `PdfExtGState.set_blend_mode` |
| `TilingType` | `TpdfTilingType`, `tpdf_builder_add_tiling_pattern` | `DocumentBuilder.add_tiling_pattern` | `PdfBuilder.add_tiling_pattern` |
| `ByteSource` | `TpdfSourceVtable`, `tpdf_document_open_streaming` | | `PdfSource` |
| `EditCheckpoint` | `TpdfCheckpoint`, `tpdf_editor_checkpoint`, `tpdf_editor_restore` | `Checkpoint` | |
| `cbz::ZipWarning` | | — | — |
| `cbz::InflateWarning` | | — | — |
| `cbz::RarWarning` | | — | — |
| `cbz::SevenZipWarning` | | — | — |
| `cbz::TarWarning` | | — | — |
| `epub::ocf::Encryption` | — | | |

## Owed

| Step | Items | Surfaces | Why not yet |
| --- | --- | --- | --- |
| SU-12.3 | `PageBuilder::glyphs`, `PageBuilder::text_pieces`, `PageBuilder::text_pieces_stated`, `DocumentBuilder::add_cid_font`, `DocumentBuilder::glyph_run`, `DocumentBuilder::add_embedded_font_at`, `DocumentBuilder::add_cid_font_at`, `FontInstance::*`, `FontCoordinate::*`, `CharacterCollection`, `ColourGlyph`, `DocumentBuilder::add_colour_font`, `DocumentBuilder::add_colour_glyph`, `DocumentBuilder::colour_glyph_run`, `DocumentBuilder::has_colour_glyph`, `DocumentBuilder::decide_glyph_text`, `DocumentBuilder::glyph_run_stated`, `DocumentBuilder::colour_glyph_run_stated`, `Glyph`, `PieceText`, `PlacedGlyph`, `StatedGlyphs`, `TextPiece`, `colour_glyphs::*`, `shaping::*`, `DocumentBuilder::text_font`, `DocumentBuilder::simple_text_font`, `DocumentBuilder::cjk_font`, `CjkFont::*`, `CjkFontError::*`, `DocumentBuilder::draw_on`, `DocumentBuilder::glyph_readings`, `DocumentBuilder::write_stated`, `GlyphReading`, `typeset::*` | every | `glyphs` and `glyph_run` draw `Glyph`s through a composite font `add_cid_font` registers from a font program, and `text_pieces` takes them beside a simple font's codes in `TextPiece`s; `tpdf_page_builder_raw` reaches them meanwhile; the two `_at` registrations take a `FontInstance`, one arm of which carries a list of `FontCoordinate`s; `decide_glyph_text` and the two `_stated` runs are how a writer of such runs reads a glyph's text back and states a cluster that reads otherwise, the run's `StatedGlyphs` a range and a text, and `text_pieces_stated` states pieces of a line the same way, each a piece's index and its text; `typeset` is the whole call over them, a string set in fonts read from their files or, for CJK text, named by a character collection (`CjkFont`), whose `TextFont`, `Line` and `TextBox` a binding holds as handles, and the builder calls listed before it are what it draws through |
| SU-12.4 | `PageBuilder::shading`, `DocumentBuilder::add_shading`, `DocumentBuilder::add_shading_pattern`, `DocumentBuilder::add_icc_color_space`, `PageBuilder::set_fill_icc`, `PageBuilder::set_stroke_icc`, `CieSpace::*`, `DocumentBuilder::add_cie_color_space`, `PageBuilder::set_fill_cie`, `PageBuilder::set_stroke_cie`, `Function`, `Shading`, `ShadingPattern` | every | `add_shading` takes a `Shading` built on a `Function`, recursive with a calculator arm; `CieSpace`'s three arms each carry their own parameters, which a C enum has no room for; the setters take a component slice the registered space sizes; an image in these spaces crosses with SU-12.35's compressed images |
| SU-12.5 | `DocumentBuilder::associate_file`, `PageBuilder::associate_file`, `DocumentBuilder::add_form_with_files`, `DocumentBuilder::associate_file_with_structure`, `PageBuilder::associate_file_with_link`, `PageBuilder::with_associated_files`, `Document::associated_files_of`, `Document::structure_associated_files`, `Page::annotation_associated_files`, `Page::marked_content_associated_files`, `PageBuilder::output_intent`, `PageBuilder::link_for`, `AssociatedFile`, `Document::associated_files`, `Document::output_intents`, `Document::extensions`, `DeveloperExtension::*`, `DocumentBuilder::declare_extension`, `DocumentEditor::declare_extension`, `FileRelationship::*`, `MAX_ASSOCIATED_FILE_BYTES`, `MAX_OUTPUT_INTENT_BYTES`, `MarkedContentFileList`, `MarkedContentFiles`, `NewAssociatedFile::*`, `NewOutputIntent::*`, `OutputIntent`, `Page::associated_files`, `Page::output_intents` | every | each takes or returns a `NewAssociatedFile`, an `AssociatedFile` list, a `NewOutputIntent` or a `DeveloperExtension`, a shape of its own |
| SU-12.5 | `PageBuilder::link` | JavaScript | the C ABI, its wrappers and Python carry it; JavaScript links to a page, a view or a URI by calls of its own |
| SU-12.6 | `DocumentBuilder::finish_reporting`, `EmbeddedWhole::*`, `DocumentBuilder::stream_to`, `DocumentBuilder::sink_error`, `StreamedBuilder::*`, `SinkRefusal::*`, `DocumentBuilder::dangling_destinations`, `DocumentBuilder::archival`, `DocumentBuilder::profile`, `DocumentBuilder::refusals`, `DocumentBuilder::archival_refusal`, `DocumentBuilder::finish_archival`, `ArchivalLevel::*`, `ArchivalPart::*`, `ArchivalProfile`, `ArchivalRefusal::*`, `SubsetRefusal` | every | the archival builder takes an `ArchivalProfile` and refuses with `ArchivalRefusal`s, the reporting finish hands back a list of `EmbeddedWhole`s, and a streamed document's sink is a call the host is made for each piece of the file |
| SU-12.7 | `DocumentEditor::import_page`, `DocumentEditor::keep_pages`, `DocumentEditor::part_page`, `DocumentEditor::flatten_annotations`, `DocumentEditor::add_annotation`, `DocumentEditor::add_uri_link`, `DocumentEditor::link_regions`, `Page::annotation_list`, `AnnotationList::*`, `AnnotationPayload::*`, `AnnotationFlags::*`, `AnnotationKind::*`, `BorderEffect`, `FileSpec`, `Linked`, `MAX_ANNOTATION_BYTES`, `Page::annotations`, `RichText`, `DocumentEditor::add_image_stamp`, `DocumentEditor::add_popup_window`, `DocumentEditor::add_drawn`, `DocumentEditor::set_stand_ins`, `StandIn`, `StandInAsked`, `StandIns`, `BlendMode::from_name`, `DocumentEditor::add_annotation_stated`, `DocumentEditor::text_version`, `annotate::*`, `Annotation::*`, `Border::*`, `DocumentEditor::update_annotation`, `DocumentEditor::annotation_object`, `Turned`, `DocumentEditor::remove_annotation`, `DocumentEditor::unfit_tie`, `DocumentEditor::unfit_change`, `DocumentEditor::tie`, `DocumentEditor::set_link_target`, `DocumentEditor::has_named_destination`, `DocumentEditor::refresh_annotations`, `DocumentEditor::redraw_annotation`, `DocumentEditor::set_annotation_appearance`, `DocumentEditor::set_annotation_drawing`, `DocumentEditor::remove_annotation_appearance`, `AnnotationAppearance`, `AppearanceKind::*`, `DocumentEditor::remove_annotations`, `Page::annotations_from`, `DocumentEditor::leave_files`, `DocumentEditor::flatten`, `FlattenPolicy::*`, `FlattenUsage`, `Flattened`, `KeptAnnotation`, `WhyKept`, `DocumentEditor::page_of_annotation` | every | a second document, a slice of indices, an annotation `Dict`, faces asked for by a call back, a display list an annotation is shown by, and the payload of every 12.5.6 family |
| SU-12.8 | `DocumentEditor::reset_form`, `DocumentEditor::set_field_values`, `DocumentEditor::set_calculated_values`, `AddFieldError`, `Document::calculation_order`, `Document::form_fields`, `DocumentEditor::add_field`, `DocumentEditor::add_fields`, `AddFieldRejection`, `DocumentEditor::unique_field_name`, `DocumentEditor::fields_within`, `DocumentEditor::recalculate_under`, `DocumentEditor::set_field_value`, `Field::*`, `FieldKind`, `FieldValue::*`, `FillError`, `FillRejection`, `NewField::*`, `NewFieldKind`, `FieldLook::*`, `FieldBorder::*`, `FieldBorderStyle`, `ButtonFace::*`, `CaptionPlace::*`, `ChoiceOption::*`, `field_flags::*`, `DocumentEditor::select_options`, `DocumentEditor::fill_rich_text`, `Document::field_look`, `Document::button_face`, `DocumentEditor::field_look`, `DocumentEditor::button_face`, `form_data::FieldData`, `form_data::FormData::from_fields`, `form_data::FormDataError`, `form_data::FormDataWarning`, `form_data::MAX_FORM_DATA_BYTES`, `form_data::XFDF_NAMESPACE`, `form_data::apply`, `form_data::read_fdf`, `form_data::read_xfdf`, `Keystroke::*`, `EventVerdict::*`, `DisplayString::*`, `CalcError::*`, `FieldScripts::*` | every | each takes or returns a list of values or skipped widgets, and the script values a field and its events carry go with them; a look is a struct of colours, each a list of one, three or four numbers, and a push button's face an enum over a text and an object |
| SU-12.8 | `form_data::FdfFile::*`, `form_data::FdfMatch`, `form_data::FdfField::*`, `form_data::FdfOption::*`, `form_data::ButtonLooks::*`, `form_data::FdfScripts::*`, `form_data::FdfNamedFile::*`, `form_data::FdfData::*`, `form_data::FdfObject::*`, `form_data::AppliedFdf::*`, `form_data::FdfRejection`, `form_data::UnfitEntry::*`, `form_data::FdfEntry`, `form_data::FdfPage::*`, `form_data::FdfTemplate::*`, `form_data::FdfNamedPage::*`, `form_data::AddedPage::*`, `form_data::AddedTemplate::*`, `form_data::UnplacedPage::*`, `form_data::PagePlace`, `form_data::PageError`, `FieldEvent::*`, `FlagChange::*`, `IconFit::*` | every | a whole FDF file is lists of fields, of options, of files and of pages, each with parts that may not be there, an enum over a value and two masks, and objects of the file that a field is given |
| SU-12.8 | `form_detect::*`, `Page::detected_fields` | every | the places of a flat form are a list of structs, each with a kind one arm of which carries a number and a rectangle, and its warnings are an enum |
| SU-12.8 | `DocumentEditor::fields` | C ABI, .NET, Go, Ruby, Java, JavaScript | Python carries it |
| SU-12.8 | `DocumentEditor::formatted_value`, `DocumentEditor::keystroke`, `DocumentEditor::recalculate`, `Recalculation` | .NET, Python, JavaScript | the C ABI, Go, Ruby and Java carry them |
| SU-12.8 | `RadioButton` | Python | the C ABI, its wrappers and JavaScript carry it |
| SU-12.8 | `WidgetDefect` | Python, JavaScript | the C ABI and its wrappers carry it |
| SU-12.9 | `DocumentEditor::check_save`, `DocumentEditor::check_decrypt`, `DocumentEditor::note_encrypted_source`, `DocumentBuilder::holds_encrypted`, `SaveRefusal::*`, `DocumentEditor::set_viewer_preferences`, `WriteOptions::deduplicate_streams`, `WriteOptions::coding`, `WriteOptions::effort`, `WriteOptions::undo_filters`, `WriteOptions::roles`, `WriteOptions::syntax`, `WriteOptions::armour`, `WriteOptions::verbatim_metadata`, `WriteOptions::identifier`, `StreamCoding::*`, `BrotliLevel::*`, `DeflateLevel::*`, `StreamRoles::*`, `ObjectSyntax::*`, `FileIdentifier::*`, `AppendError`, `AppendOptions`, `Appended::*`, `Document::viewer_preferences`, `DocumentEditor::save_update`, `Duplex`, `EmbedReport`, `EmbedWarning`, `EmbeddedFont`, `EmbeddedFormat`, `EnforcedPreference`, `FontEmbedding`, `FontPolicy`, `LeftFont`, `LeftReason`, `NonFullScreenPageMode`, `PrintScaling`, `ReadingDirection`, `SaveOptions`, `Saved`, `Saved::filters`, `SubsetOutcome::*`, `ViewerPreferences::*`, `write::*`, `Patch::*`, `PatchFallback::*`, `SaveOptions::stats`, `Saved::stats` | every | each is a question asked before a write, answered by an enum one arm of which carries SU-12.27's `Permissions`; `Appended::patch` hands back a `Patch` over a render's options, and a save's options and report carry its counted work; a save through the C ABI or a binding writes what it is asked to meanwhile |
| SU-12.9 | `Encryption`, `WriteMode` | .NET, Go, Ruby, Java, Python, JavaScript | the C ABI carries them as `TpdfEncryption` and `TpdfWriteMode`, which no call of the others names |
| SU-12.9 | `WriteOptions` | Python | the C ABI, its wrappers and JavaScript carry it |
| SU-12.10 | `Target::Named`, `DocumentBuilder::add_named_destination`, `DocumentEditor::add_named_destination`, `DocumentBuilder::add_layer`, `PageBuilder::optional`, `DocumentBuilder::add_layer_membership`, `DocumentBuilder::add_layer_configuration`, `DocumentBuilder::set_layer_order`, `DocumentBuilder::set_radio_layers`, `DocumentBuilder::lock_layer`, `DocumentEditor::set_layer_visible`, `DocumentEditor::set_layer_visible_in`, `DocumentEditor::set_layer_locked`, `DocumentEditor::set_layer_order`, `DocumentEditor::set_radio_layers`, `DocumentEditor::add_layer`, `DocumentEditor::remove_layer`, `DocumentEditor::add_layer_membership`, `DocumentEditor::add_layer_configuration`, `DocumentEditor::remove_layer_configuration`, `DocumentEditor::choose_layer_configuration`, `DocumentEditor::set_layer_of`, `DocumentEditor::is_layer`, `LayerUsage`, `PageElement`, `PrintElement`, `LayerMembership::*`, `LayerPolicy`, `LayerExpression`, `NewLayerConfiguration::*`, `LayerBase`, `LayerEntry`, `LayerId::*`, `DestKind::is_writable` | every | a `LayerId` handle a builder issues, and `optional` takes a closure, so it needs a closure-free pair on the page handle as `tagged` has; an expression and an order are trees, which are handed over as one array of their nodes in order, each with its depth |
| SU-12.10 | `DestKind` | .NET, Go, Ruby, Java, Python, JavaScript | the C ABI carries it as `TpdfDestKind`, which no call of the others names |
| SU-12.10 | `Target` | Python, JavaScript | the C ABI and its wrappers carry it |
| SU-12.11 | `DocumentBuilder::add_separation_color_space`, `DocumentBuilder::add_device_n_color_space`, `Function::Calculator`, `DeviceNAttributes::*`, `PageBuilder::set_fill_tint`, `PageBuilder::set_stroke_tint`, `CalculatorOp` | every | a calculator program and `DeviceNAttributes`, and setters taking a slice the registered space sizes |
| SU-12.12 | `DocumentEditor::stamp`, `DocumentEditor::add_resource`, `DocumentEditor::add_form`, `DocumentEditor::import_page_as_form`, `DocumentEditor::import_pages_as_forms`, `DocumentEditor::stamp_marked`, `DocumentEditor::page_forms`, `DocumentEditor::restamp`, `DocumentEditor::unstamp`, `DocumentEditor::delete_unreached`, `PageForm`, `StampPlacement::*`, `Stamps::*`, `Artwork::*`, `DocumentBuilder::add_placed_page`, `Page::images`, `PageImage::*`, `ImagePath`, `FormXObject`, `ImageMask`, `ImageSpace::*`, `SampleCodec`, `Page::images_counted`, `ImageOpacity::*`, `Page::image_file`, `Page::image_files`, `ImageFile::*`, `ImageFileKind::*`, `ImageFileRefusal::*`, `NotCarried::*`, `Document::image_samples`, `ImageSamples::*`, `SampleRefusal::*`, `DocumentEditor::add_image`, `DocumentEditor::import_shown_pages`, `DocumentBuilder::clear_placed_pages` | every | a `StampPlacement` and a form reference, a `PageImage` with its samples, masks and placements, counted or not, and one image's samples in its own space |
| SU-12.13 | `Tag::table`, `Tag::list`, `ListAttributes::*`, `ListNumbering::*`, `Tag::namespace`, `Tag::namespace_attribute`, `NamespaceAttributes::*`, `Tag::associated_file`, `PageBuilder::continue_at`, `DocumentBuilder::map_role_in`, `DocumentBuilder::add_namespace`, `DocumentBuilder::duplicate_element_ids`, `DocumentBuilder::end_elements`, `LayoutWritingMode::*`, `MATHML_NAMESPACE`, `NamespaceId`, `PDF_1_7_NAMESPACE`, `PDF_2_0_NAMESPACE`, `PageBuilder::begin_stated`, `PageBuilder::end_stated`, `PageBuilder::tagged`, `PageBuilder::tagged_keyed`, `PageBuilder::tagged_with`, `TableAttributes::*`, `TableScope::*`, `Tag::actual_text`, `Tag::alt`, `Tag::expansion`, `Tag::id`, `Tag::keyed`, `Tag::kind`, `Tag::lang`, `Tag::title`, `Tag::unlinked`, `Tag::writing_mode`, `is_language_tag`, `is_standard_namespace` | every | `TableAttributes` with its header lists and spans, a `NamespaceId` handle, a `NewAssociatedFile`, a list of identifiers, a range of keys (`PageBuilder::tagged` **is** projected, as the `open_tag` and `close_tag` pair) |
| SU-12.13 | `Tag::keep_empty` | Python | the C ABI, its wrappers and JavaScript carry it |
| SU-12.14 | `Signature::contents`, `Signature::signed_at`, `Signature::contact`, `Signature::filter`, `Signature::warnings` | C ABI, .NET, Go, Ruby, Java | raw bytes, a date and a list of warnings rather than another string or enum; Python and JavaScript carry them |
| SU-12.14 | `Signature::modifications`, `Anchor`, `AuthorityCertificate`, `Certification::*`, `Change`, `CoverageDefect`, `DigestAlgorithm::*`, `Document::certification`, `FieldLock::*`, `Modification`, `Modifications::*`, `Signature::cms`, `Signature::digest`, `SignatureWarning`, `SignerDescription`, `SubFilter::*`, `Touched`, `TrustAnchors::is_empty`, `TrustAnchors::len`, `Unchecked` | every | a list of changed objects |
| SU-12.14 | `Chain`, `CmsState`, `DocumentDigest`, `SignatureCheck` | Ruby, Python, JavaScript | the C ABI carries them, which .NET, Go and Java call |
| SU-12.14 | `Coverage`, `Weakness` | Python, JavaScript | the C ABI and its wrappers carry them |
| SU-12.14 | `Verdict::is_trusted` | C ABI, .NET, Go, Ruby, Java | Python and JavaScript carry it |
| SU-12.15 | `DocumentEditor::save_timestamped`, `Timestamper::*`, `TimestampRequest::*`, `DocumentEditor::add_validation_data`, `ValidationData::*`, `Document::security_store`, `SecurityStore::*`, `SecurityStoreWarning::*`, `TimestampVerdict::*`, `Signature::validation_key`, `Stamped`, `ValidationEntry` | every | `Timestamper` is a host callback, which SG-09.4's machinery carries; the rest are lists of DER blobs, a store of references and a per-token verdict |
| SU-12.16 | `Document::authenticate_with_recipient`, `PublicKeyEncryption::*`, `EntropySource::*`, `DocumentEditor::save_sealed`, `CosDocument::authenticate_with_recipient`, `PubSecError`, `Recipient`, `SealError` | every | the recipient callback SU-12.2 designs, and the entropy callback SG-09.4's machinery carries |
| SU-12.17 | `SigningTarget::NewVisibleField`, `SignatureAppearance::*`, `SignatureImage`, `SigningTarget` | every | over SG-09's signing routes |
| SU-12.18 | `Document::open_with`, `Document::sniff`, `FromHtml::*`, `Document::open_markdown`, `fb2::*`, `FullOpen`, `HtmlBox::*`, `HtmlBoxError`, `HtmlError`, `HtmlReport::*`, `HtmlTree::*`, `HtmlNode`, `HtmlTreeError`, `LaidElement::*`, `LaidHtml::*`, `OpenError`, `OpenOptions::*`, `PageBox::*`, `Standalone`, `markdown::*`, `standalone::*`, `Document::open_streaming_with` | every | each opener takes options or a host of its own |
| SU-12.19 | `Page::to_svg`, `DisplayList::to_svg`, `SvgOptions::*`, `Svg::*`, `SvgWarning::*`, `Rasterised::*`, `Page::display_list`, `Page::display_list_for`, `Page::display_list_with`, `DisplayList::*`, `Page::render_progressively`, `ProgressiveRender::*`, `Progress::*`, `ImageRecoding::*`, `ImageCoding::*`, `BilevelCodec`, `ContinuousCodec`, `ImageOutcome::*`, `ImagePolicy`, `ImageReport::*`, `JpegTables::*`, `JpegPreset::*`, `JpegProcess`, `JpegHuffman`, `Resampling`, `MeasuredAt`, `MAX_SVG_BYTES`, `Recoded`, `UntouchedImage`, `UntouchedImageReason`, `Page::vector_data`, `VectorOptions::*`, `VectorPage::*`, `PathItem::*`, `Paint::*`, `LineState::*`, `ItemKind::*`, `VectorScope::*`, `VectorWarning::*`, `MAX_VECTOR_BYTES`, `Drawing::*`, `DRAWING_PADDING`, `FRAME_SHARE`, `PathSegment::*`, `LineCap::*`, `LineJoin::*`, `ColorFamily::*`, `GroupSpace::*` | every | an SVG with its warnings, a retained page as a handle, the recoding policy's codecs, and a page's vector items with their scopes, each a list of structs and enums |
| SU-12.20 | `Document::validate_pdfa`, `Document::validate_pdfua`, `Document::validate_pdfx`, `PdfAVerdict::*`, `PdfACoverage::*`, `PdfARuleGroup::*`, `PdfUaVerdict::*`, `PdfUaCoverage::*`, `PdfUaAbstention::*`, `PdfUaAbstentionClass::*`, `PdfUaGap::*`, `PdfUaPart::*`, `PdfXVerdict::*`, `PdfXCoverage::*`, `PdfXAbstention::*`, `PdfXAbstentionClass::*`, `PdfXClaim::*`, `PdfXFlavour::*`, `PdfXGap::*`, `ConformanceFinding::*`, `Clause`, `Document::validate_pdfa_with`, `Document::validate_pdfua_with`, `Document::validate_pdfx_with`, `FindingKind`, `Flavour`, `Level::*`, `PDFA_STAGED`, `PDFUA_STAGED`, `PDFUA_UNDECIDABLE`, `PDFX_STAGED`, `PDFX_UNREAD`, `Part::*`, `StagedRule`, `Document::validate_pdfa_counted`, `Document::validate_pdfua_counted`, `Document::validate_pdfx_counted` | every | a verdict with its findings and abstentions, each with enums of its own |
| SU-12.21 | `redact::*`, `TextPage::search`, `TextPage::search_with`, `SearchOptions::*`, `TextPage::folded_lines`, `FoldedLine::*`, `TextLine::span_quad`, `Document::search`, `DocumentSearch::*`, `DocumentSearchOptions::*`, `SearchHit::*`, `HitPlace::*`, `PageQuads::*`, `SearchPosition::*`, `SearchSources::*`, `AnnotationText::*`, `AttachmentText::*`, `Unsearched::*`, `UnsearchedReason::*`, `HIT_CONTEXT`, `MAX_ATTACHMENT_DEPTH`, `MAX_ATTACHMENT_BYTES`, `MAX_SEARCHED_ATTACHMENTS`, `TextPage::search_counted`, `SearchPattern::*`, `PatternError::*`, `PatternErrorKind`, `Syntax`, `ClassMember`, `Shorthand`, `Assertion`, `MAX_PATTERN_BYTES`, `MAX_PATTERN_NESTING`, `MAX_PATTERN_REPETITION`, `Page::detected_links`, `DetectedLink::*`, `DetectedLinkKind`, `MAX_PATTERN_STATES`, `TextIndex::*`, `IndexOptions::*`, `IndexError::*`, `DocumentId::*`, `Posting::*`, `IndexedWord::*`, `MAX_DOCUMENT_WORDS`, `create_links`, `LinkOutcome::*`, `Query::*`, `QueryError::*`, `IndexHit::*`, `HitWord::*`, `MAX_PROXIMITY`, `MAX_EDIT_DISTANCE`, `TextPage::search_pattern`, `TextPage::search_pattern_counted` | every | redaction's areas and report, and search's options and quads; a document search's cursor, which a binding steps as an iterator, its hits' places and positions, and what it could not read; a search pattern, parsed once into a handle, its refusal a status with its offset, its syntax tree, recursive, a value of its own, and its hits in a line a list of byte ranges; a page's detected links, a list of structs each with its quads, and what writing them did, an enum a link; a text index, a handle built a document at a time, its refusal a status, and its postings and words lists of structs; a query, a recursive tree of values, its refusal a status, and its hits a list of structs each with its words |
| SU-12.22 | `StructureTree::*`, `StructElement::*`, `StructuredText::*`, `StructuredNode::*`, `ReadingOrder::*`, `InferredOrder::*`, `InferredPages::*`, `PageTables::*`, `InferredTables::*`, `TextFormat::*`, `TextWriter::*`, `Document::fonts`, `DocumentFont::*`, `Unmapped`, `CharBoxes`, `FontMetrics::*`, `FontFormat::*`, `FontFlags::*`, `FontMetricsError::*`, `DeclineReason`, `Document::inferred_order`, `Document::inferred_orders`, `Document::inferred_pages`, `Document::structure`, `Document::text_pages`, `Document::word_boxes`, `FontKind`, `FontProgram`, `HeaderEvidence`, `HyphenCounts::*`, `InferenceOptions`, `InferenceWarning`, `InferredBlock`, `InferredCell`, `InferredTable`, `LineDirection`, `MarkedProps::*`, `OrderedText::*`, `Page::inferred_order`, `Page::inferred_tables`, `Page::stated_tables`, `Page::structured_text`, `Page::table_rules`, `Page::tables`, `Page::text_frame`, `Page::text_in`, `Page::text_with`, `Page::word_boxes`, `PageFrame`, `PlainText`, `PlainTextOptions`, `ProgramKey`, `Role`, `StatedCell`, `StatedTable`, `StructKid`, `StructureWarning`, `TEXT_FORMAT_VERSION`, `TSV_HEADER`, `TableEvidence`, `TableOptions`, `TableRule`, `TableRules`, `TableSource`, `TableWarning`, `TextBlock`, `Alignment::*`, `TextChar`, `TextLine`, `TextLine::words`, `TextOptions`, `TextClip`, `TextRect::*`, `TextPage`, `TextPage::blocks`, `TextPage::blocks_mut`, `TextPage::into_blocks`, `TextPage::lines`, `TextPage::new`, `TextPage::plain_text`, `TextPage::plain_text_with`, `TextPage::serialize`, `TextSource`, `TextWarning`, `TextWord`, `Unmapped::text`, `WordBlock`, `WordBox`, `WordBoxOptions::*`, `WordBoxes::*`, `WordLine`, `WordPage`, `WordParagraph`, `WritingMode`, `reading_order::*`, `structure::*`, `tables::*`, `Page::text_counted`, `Document::inferred_orders_counted`, `Page::layout_text`, `LayoutOptions`, `LayoutMode`, `LayoutText`, `LayoutWarning`, `MAX_LAYOUT_COLUMNS`, `MAX_LAYOUT_ROWS`, `TextPage::hit`, `TextPage::select`, `TextPage::select_between`, `Selection::*`, `SelectionQuad::*`, `Snap`, `TextPosition::*`, `Page::regions`, `PageRegions::*`, `Region::*`, `RegionItem::*`, `RegionRole::*`, `Document::layout_text`, `LineEnding::*`, `PageBreak::*`, `Document::layout_text_ranges`, `TextEncoding::*`, `SingleByte::*`, `MultiByte::*`, `TextPage::selection_text`, `TextPage::rectangle_text`, `Page::view_to_user`, `Page::user_to_view`, `CharFlags::*` | every | trees, orders, regions and tables of structs, the structured-text writers, the font listing and its measurement, a character's flags a bit set, the extraction options' enums, and layout text's options, which carry the extraction options, and its bytes and warnings; a selection between two points, its positions and its quads values, its snap an enum |
| SU-12.22 | `TableFormat`, `InferredTable::serialize`, `StatedTable::serialize`, `InferredCell::plain_text`, `StatedCell::plain_text` | every | a table written out as a string in a format, an enum, and a cell's text in its lines |
| SU-12.22 | `TableWriter::*`, `TABLE_FORMAT_VERSION` | every | a document's tables written a page at a time: an opaque writer that is made with a format, is handed pages, gives back strings and is used up by its last call, and the version of what it writes, a constant |
| SU-12.22 | `NestedTable` | every | a table inside a cell: a struct with the run of the cell's characters that is its own |
| SU-12.22 | `Document::with_known_faces` | every | the faces are `FontMetrics` and the switch that reads them a field of `TextOptions`, neither of which any surface hands over |
| SU-12.22 | `Document::outline_matches`, `OutlineMatches::*`, `MatchedFont::*`, `write_matched_to_unicode`, `CorrectionOutcome::*`, `DocumentEditor::add_to_unicode`, `ToUnicodeAdded::*`, `ToUnicodeError::*` | every | what a document's glyphs read as by their outlines, a map from a font object to a map from a code to its text, which a caller may change before it is written, and what was written of it, an enum with sets of codes in one arm |
| SU-12.22 | `Document::tables`, `DocumentTables::*`, `TablePage::*`, `DocumentTable::*`, `TablePart::*`, `TableGrid` | every | a document's tables a page at a time, an iterator of structs: a grid that is stated or inferred, an enum with a payload, and what each page holds of it |
| SU-12.22 | `WriterOptions::*` | every | the structured-text writers' options, a struct of switches `TextWriter::with_options` takes beside its format |
| SU-12.22 | `ImageBlock::*`, `Page::image_blocks` | every | a page's images as blocks of its structured text, a list of structs of plain numbers `TextWriter::page_with_images` takes beside the page |
| SU-12.22 | `Template::*`, `TemplateValues::*`, `TemplateValue::*`, `TemplateWarning::*` | every | a template is a list of named regions, some split at column guides or placed against labels, built a call at a time over the extraction options, and what it reads from a page a list of named values with their rectangles and rows, beside its warnings, an enum with a payload |
| SU-12.22 | `Page::text_model`, `ModelOptions`, `ModelPage`, `ModelWarning`, `VectorBlock`, `VectorFlags::*`, `MAX_VECTOR_BLOCKS`, `Document::text_model`, `TextModel::*`, `TextSpan`, `TextWalker`, `Walk` | every | a page's model is its structured text beside a list of vector blocks, each a box of plain numbers, a bit set of flags and the index of the text block it stands after, and its warnings an enum with a payload; its options carry the extraction options; a range of pages is a list of them, and its walk calls a walker back at every node begun and ended, a callback across the boundary with an answer it returns |
| SU-12.22 | `Page::math`, `MathOptions`, `MathZone`, `MathZone::*`, `MathElement`, `MathSource`, `MathWarning`, `MAX_MATH_GLYPHS`, `MAX_MATH_DEPTH`, `math::canonical` | every | a page's formulas are a list of structs, each a flag, a box of plain numbers, the places of its characters as SU-12.22's own positions, an enum for its source and its warnings an enum with a payload; its options are a switch. A formula's MathML and its LaTeX are each a string, and its tree one of elements that crosses flattened with each one's depth, as an outline does; the canonical form is a string of a string |
| SU-12.67 | `DocumentEditor::keep_journal`, `DocumentEditor::end_journal`, `DocumentEditor::limit_journal`, `DocumentEditor::undo`, `DocumentEditor::redo`, `DocumentEditor::operation`, `DocumentEditor::if_arrived`, `DocumentEditor::journal`, `Journal`, `JournalEntry`, `DocumentEditor::save_journal`, `DocumentEditor::resume`, `Document::resume`, `JournalError::*` | every | the journal comes to a host in one step: its calls take an editor and hand back a name, `operation` takes a closure, so it needs a pair that begins an entry and ends it, `if_arrived` takes one too and is a checkpoint that is put back with the range that was missing, what is in a journal is two lists of entries, each a name, lists of numbers and flags, and the journal's file is bytes one way and an editor or a typed refusal the other |
| SU-12.68 | `Document::export`, `export::*`, `Export::*`, `ExportBlock`, `ExportOptions`, `ExportWarning::*` | every | a document's text with its structure is a tree of blocks, a list's items and a table's cells holding blocks of their own, which crosses flattened with each one's depth as an outline does; what a block says is a list of parts, an enum with a payload, one of them SU-12.22's formula; where it is drawn a list of pages and boxes of plain numbers, and its warnings an enum with a payload; its Markdown and its chunks' JSON are text, and a chunk is a list of headings, a text, a flag and lists of pages and boxes |
| SU-12.23 | `Page::render_form`, `Page::render_annotation`, `Page::render_annotation_appearance`, `Page::annotation_text`, `RenderPartError::*`, `NotDrawn::*`, `Document::layers`, `Document::layers_in`, `OptionalGroup::*`, `Document::layer_configurations`, `LayerConfiguration::*`, `Document::layer_tree`, `LayerTree::*`, `LayerNode::*`, `SubsetReport::*`, `Subsetted`, `Type3Subsetted`, `Untouched`, `UntouchedReason`, `subset::*` | every | the part renders' refusals and an annotation's text, which shares them, the layer listings and tree, and the subset report |
| SU-12.27 | `Document::page`, `Document::pages`, `Document::readable`, `Document::permissions`, `Document::auth_level`, `Permissions::*`, `Page::index`, `Page::rotation`, `Page::user_unit`, `Page::media_box`, `Page::crop_box`, `Page::bleed_box`, `Page::trim_box`, `Page::art_box`, `PageBoundary::from_key`, `PageBoundary::key`, `Metadata::created`, `Metadata::modified`, `Date::*`, `Trapped::*`, `MetadataSync::*`, `OutlineItem::flatten`, `AttachError::*`, `AuthError::*`, `AuthLevel::*`, `DocumentError::*`, `PageLabelError::*`, `Defect::*`, `DefectKind::*`, `Tier::*`, `kind_counts`, `tier_counts`, `DocumentEditor::page_box`, `DocumentEditor::set_info`, `DocumentEditor::validate`, `EditCheckpoint`, `DocumentEditor::page_rotation` | every | a page crosses by its index and a document's lists by handles, so some of these cross today under other names, which no Projections row records yet, and the rest are values, values with arms and errors no surface reads; `Permissions` is the document's own, and SU-12.9's `SaveRefusal` carries one |
| SU-12.28 | `WarningKind::*`, `MultipleMasterInstance::*`, `CalculatorToken::*`, `Sanitise::*`, `SanitiseReport::is_empty`, `Removal::*`, `RemovedEntry::*`, `PathStep::*`, `EntryHolder::*`, `DeletedObject::*` | every | a warning crosses as its slug, its object and its sentence, not as its arm and payload, and the sanitise report's values cross on the C ABI and in Go under names of their own |
| SU-12.29 | `Rect::from_array`, `Rect::of`, `Rect::read`, `Document::cos`, `CosDocument`, `CosDocument::auth_level`, `CosDocument::authenticate`, `CosDocument::bytes`, `CosDocument::catalog`, `CosDocument::charge_objects_to`, `CosDocument::difference`, `CosDocument::encrypt_params`, `CosDocument::file_key`, `CosDocument::filter_chain`, `CosDocument::get`, `CosDocument::header_version`, `CosDocument::intern`, `CosDocument::is_encrypted`, `CosDocument::last_startxref`, `CosDocument::max_object_number`, `CosDocument::name_bytes`, `CosDocument::names_table`, `CosDocument::object_stream_decodes`, `CosDocument::objects_charged`, `CosDocument::open`, `CosDocument::open_appended`, `CosDocument::permissions`, `CosDocument::prefix`, `CosDocument::reopen`, `CosDocument::resolve`, `CosDocument::resolve_key`, `CosDocument::revision_count`, `CosDocument::revision_range`, `CosDocument::revision_bytes`, `CosDocument::revision_changes`, `CosDocument::at_revision`, `CosDocument::roll_back`, `CosDocument::revisions`, `CosDocument::set_decryptor`, `CosDocument::set_decryptor_with_key`, `CosDocument::stream_decoded`, `CosDocument::stream_decoded_noting`, `CosDocument::stream_decoded_unrecorded`, `CosDocument::stream_image_input`, `CosDocument::stream_image_input_noting`, `CosDocument::stream_raw`, `CosDocument::stream_raw_encrypted`, `CosDocument::trailer`, `CosDocument::warn`, `CosDocument::warn_object`, `CosDocument::warn_once`, `CosDocument::warnings`, `CosDocument::xref`, `Object::*`, `Dict::*`, `Name::*`, `PdfString::*`, `StreamObj::*`, `ObjRef::*`, `XrefEntry::*`, `XrefTable::*`, `Revision::*`, `CosError::*` | every | the object model is values with arms, lists of them and the document that resolves them, some built by the host, and some `CosDocument` calls name types the facade does not export |
| SU-12.30 | `DocumentEditor::new`, `DocumentEditor::document`, `DocumentEditor::shared_document`, `DocumentEditor::view`, `DocumentEditor::allocate`, `DocumentEditor::get`, `DocumentEditor::put`, `DocumentEditor::put_stream`, `DocumentEditor::delete`, `DocumentEditor::intern`, `DocumentEditor::object_at`, `DocumentEditor::entry_at`, `DocumentEditor::set_entry`, `DocumentEditor::remove_entry`, `ObjectPath::*`, `ObjectPathError::*`, `DocumentEditor::graft`, `DocumentEditor::graft_page`, `DocumentEditor::copy_object`, `DocumentEditor::difference`, `Document::graft_map`, `GraftMap::*`, `Difference::*`, `DifferenceKind::*`, `DocumentEditor::catalog`, `DocumentEditor::update_catalog`, `DocumentEditor::set_trailer_entry`, `DocumentEditor::add_name_tree`, `DocumentEditor::add_number_tree`, `DocumentEditor::page_ref`, `DocumentEditor::page_refs`, `DocumentEditor::stream_bytes`, `DocumentEditor::changed_numbers`, `DocumentEditor::has_changed`, `DocumentEditor::transaction`, `TreeWriteError` | every | the editor's object calls take values the host builds, and `update_catalog` and `transaction` take closures; Python carries `transaction` |
| SU-12.31 | `ByteSource` | Go, Python | Go and Python open bytes alone; a source Ruby implements is refused by its own row |
| SU-12.31 | `Document::open_streaming`, `CountingSource::*`, `ShreddedSource::*`, `SliceSource::*`, `SourceMiss::*`, `CHUNK_SIZE`, `LadderLevel::*`, `Document::is_streamed`, `Document::whole_file_fetched`, `Document::main_table_fetched`, `Document::first_page_end`, `Document::ladder_level`, `CosDocument::open_source`, `CosDocument::is_streamed`, `CosDocument::first_page_end`, `CosDocument::first_page_object`, `CosDocument::main_table_fetched`, `CosDocument::hint_tables_read`, `CosDocument::whole_file_fetched`, `CosDocument::ladder_level`, `CosDocument::complete_validation`, `CosDocument::answers_as_buffered` | every | the facade's own sources are not handles an open takes, and of what a streamed open fetched only `is_streamed` crosses, and not in JavaScript |
| SU-12.32 | `FontRequest::*`, `SimpleFontProvider::substituting_symbolic`, `fonts::*`, `FaceDescription::*`, `describe_faces`, `face_of_member`, `MAX_DESCRIBED_FACES` | every | a request is read from a font dictionary of the object model, the four faces `set_fonts` takes carry no switch and no bundled provider, and a face's description is a value of names, classes and character ranges, a list for a collection, that no surface hands back yet |
| SU-12.32 | `Document::with_metric_matching`, `Document::metric_matching`, `SaveOptions::metric_matching` | every | the metric-matching switch is the document's, beside its provider, and `set_fonts` hands faces over with no switch; a save's embedding of faces drawn metric-matched asks for it beside the provider |
| SU-12.33 | `Script::*`, `ScriptBudget::*`, `ScriptError::*`, `ScriptPolicy::*`, `ScriptScope::*`, `ScriptSummary::*`, `DocumentScript::*`, `Trigger::*`, `Document::catalog_scripts`, `Document::document_scripts`, `Document::script_summary` | every | a document's scripts are lists no surface reads, a policy crosses as the C ABI's `TPDF_SCRIPT_*` bits alone, and a budget and a scope are values whose methods change them |
| SU-12.34 | `StateMask::*`, `MaskKind::*`, `TransparencyGroup::*`, `TilingPattern::*`, `DeviceSpace::*`, `DocumentBuilder::add_page`, `PageBuilder::draw`, `Path::*`, `PathStyle::*`, `Stroke::*`, `Fill::*`, `QUARTER_ARC`, `PageBuilder::set_media_box`, `PageBuilder::set_trim_box`, `PageBuilder::set_rotation`, `DocumentBuilder::add_content_text`, `ContentTextError`, `ContentTextProblem::*` | every | the C ABI carries the first five as `int` fields and structs of the calls that add them, and a page as begun and pushed rather than added by a closure, which no Projections row records yet; a `Path` is built a shape at a time, which a binding holds as a handle, and its `PathStyle` is two structs of numbers; a content text asks its caller for the files it names, and its error is a line and an enum with payloads |
| SU-12.35 | `ImageData::*`, `ImageData::Compressed`, `CompressedImage::*`, `ImageFilter::*`, `CcittParams::*`, `SoftMask::*`, `ImageColorSpace::*`, `ImageColorSpace::Icc`, `ImageColorSpace::Cie`, `ImageColorSpace::Lab`, `ImageColorSpace::Tint`, `ImageOrientation::*`, `picture_shown`, `PictureShown::*`, `ImageResolution::*`, `LengthUnit`, `DocumentBuilder::orient_image`, `DocumentBuilder::image_matrix`, `Jbig2Image::*`, `PictureFile::*`, `Picture::*`, `PictureFormat::*`, `PictureError`, `ImagePages::*`, `ImagePagesError::*`, `ImagePagesProblem::*`, `DocumentBuilder::add_image_pages` | every | `ImageData::Compressed` carries a `CompressedImage` whose colour space holds a palette slice or a registered space and whose filter holds parameters of its own, a sub-surface rather than one struct; `TpdfImageKind` has `Jpeg`, `Rgb8` and `Gray8` meanwhile, and none of them says which way up it is; `PictureFile` borrows the file it reads, and hands out a `Picture` that owns what an image is lent from; `ImagePagesProblem` carries a size, a bound or an error of another type by its arm |
| SU-12.36 | `RenderOptions::*`, `RenderOptions::content`, `RenderOptions::widgets`, `RenderOptions::other_annotations`, `RenderOptions::artwork`, `RenderOptions::magnification`, `RenderOptions::usage`, `RenderOptions::layers`, `Usage::*`, `LayerOptions::*`, `LayerUser::*`, `PixelFormat::*`, `Spots::*`, `TooManySpots::*`, `MAX_SPOT_PLATES`, `PixelRegion::*`, `RenderWarning::*`, `Color::*`, `HardEdge::*`, `SubpixelOrder::*`, `Cull::*`, `Black::*`, `ForcedColours::*`, `Parallelism::*`, `CancelToken::*`, `SoftProof::*`, `IntentProof::*`, `ProofDisplay::*`, `ProofError::*`, `IccError::*`, `ProofUnavailable::*`, `Page::render_bilevel`, `Bilevel::*`, `Screening::*`, `IccDestination::*`, `DestinationError::*`, `BitmapSpace::*`, `Bitmap::space`, `CacheLimits::*`, `Document::cache_limits`, `Document::with_cache_limits`, `Page::pixel_size`, `SRGB_PROFILE`, `Hinting::*` | every | `tpdf_page_render` and every binding's render take a scale and a format rather than the options, so the options need a struct that can grow and a render of their own; meanwhile a render draws the content and every annotation at magnification 1 in `/D`'s states |
| SU-12.37 | `Bitmap::colour_count`, `Bitmap::components`, `Bitmap::converted`, `Bitmap::from_png`, `Bitmap::gamma`, `Bitmap::grayscale`, `Bitmap::greyness`, `Bitmap::invert`, `Bitmap::invert_luminance`, `Bitmap::is_monochrome`, `Bitmap::is_unicolour`, `Bitmap::scaled`, `Bitmap::subsampled`, `Bitmap::tint`, `Bitmap::to_png`, `PngError::*`, `PngReadError::*`, `PageAnalysis::*`, `Page::analysis`, `Page::greyness`, `Greyness::*`, `GreyThresholds::*`, `Marks::*`, `Overprint::*`, `Bitmap::to_netpbm`, `NetpbmKind::*` | every | a bitmap crosses as its pixels alone, and an analysis is a value of its own |
| SU-12.38 | `Plate::*`, `PlateKind::*`, `PlateUse::*`, `SeparationOptions::*`, `Separations::*`, `SpotColorant::*`, `Page::separations`, `Page::spot_colorants`, `MAX_PLATE_BYTES` | every | plates and their options are lists of their own, each plate's samples borrowed |
| SU-12.39 | `Document::walk_pages`, `Document::render_pages` | every | both take closures, and `walk_pages` runs one on the workers |
| SU-12.40 | `Stats::*`, `RenderOptions::stats`, `Bitmap::stats`, `Bitmap::to_png_counted`, `Document::page_counted`, `Document::page_count_counted`, `DocumentEditor::count_work`, `DocumentEditor::work`, `DocumentEditor::save_counted`, `DocumentEditor::stream_bytes_counted`, `DocumentEditor::view_counted`, `CosDocument::open_counted`, `CosDocument::reopen_counted`, `CosDocument::get_counted`, `CosDocument::stream_decoded_counted`, `CosDocument::stream_image_input_counted` | every | `Stats` is `#[non_exhaustive]` and gains a counter with each row that counts one, so it crosses as a struct that can grow, and each counted door is an entry point of its own; `tpdf_page_render`, every binding's render, text, save and validation count nothing meanwhile |
| SU-12.41 | `ocr::*` | every | an imported page is a word tree with its geometry and warnings, and a layer is laid through the editor |
| SU-12.42 | `Document::archive`, `ArchiveReport::*`, `ArchiveWarning::*`, `ArchiveRefusal::*`, `ComicInfo::*`, `ComicInfoDefect::*`, `Container::*`, `PageDefect::*`, `PageOrigin::*`, `Dialect::*`, `XpsElementDefect::*`, `XpsPageDefect::*`, `epub::BookCost`, `epub::BookLayout::*`, `epub::BookOptionDefect`, `epub::SpineDefect`, `cbz::ZipWarning`, `cbz::InflateWarning::*`, `cbz::RarWarning`, `cbz::SevenZipWarning`, `cbz::TarWarning` | every | an EPUB, an XPS document or a comic archive opens through `tpdf_document_open` and every binding's open, which convert it, and the report, a value with lists and arms inside it, crosses nowhere |
| SU-12.43 | `epub::ocf::*`, `epub::package::*`, `epub::nav::*`, `epub::obfuscation::*`, `epub::Limits`, `epub::Routing`, `epub::route`, `epub::synthesise`, `epub::DEFAULT_FONT_SIZE`, `epub::DEFAULT_PAGE`, `epub::MAX_EPUB_FALLBACK_DEPTH`, `epub::MAX_EPUB_MANIFEST_ITEMS`, `epub::MAX_EPUB_SPINE_ITEMS`, `epub::MAX_OCF_PATH_LEN`, `epub::MAX_PAGE_SIDE`, `epub::PAGE_MARGIN` | every | a book's readers hand back records and trees of their own, which SU-12.26 sorts from the pipeline's plumbing |
| SU-12.44 | `epub::xhtml::*`, `epub::read::*`, `epub::svg::*` | every | a book's markup is a tree, and its reading takes the stylesheet's and the layout engine's state, which SU-12.26 sorts |
| SU-12.45 | `epub::typeface::*`, `epub::paint::*` | every | a book's faces and painting are the converter's own pipeline, whose stages SU-12.26 sorts |
| SU-12.46 | `xps::opc::*`, `xps::markup::*`, `xps::geometry::*`, `xps::Limits`, `xps::Routing`, `xps::route`, `xps::dialect_of`, `xps::fixed_representation_dialect`, `xps::FIXED_DOCUMENT_MEDIA_TYPE`, `xps::FIXED_DOCUMENT_SEQUENCE_MEDIA_TYPE`, `xps::FIXED_PAGE_MEDIA_TYPE`, `xps::MAX_XPS_COLOUR_CHANNELS`, `xps::MAX_XPS_ELEMENTS`, `xps::MAX_XPS_GLYPHS`, `xps::MAX_XPS_PAGES`, `xps::MAX_XPS_PARTS`, `xps::MAX_XPS_RESOURCE_DEPTH`, `xps::MAX_XPS_SEGMENTS`, `xps::MAX_XPS_VISUAL_DEPTH`, `xps::OPENXPS_FIXED_REPRESENTATION`, `xps::OPENXPS_NAMESPACE`, `xps::OPENXPS_REQUIRED_RESOURCE`, `xps::UNITS_TO_POINTS`, `xps::XPS_1_0_FIXED_REPRESENTATION`, `xps::XPS_1_0_NAMESPACE`, `xps::XPS_1_0_REQUIRED_RESOURCE` | every | an XPS document's readers hand back parts, trees and figures of their own, which SU-12.26 sorts from the pipeline's plumbing |
| SU-12.47 | `xps::brush::*`, `xps::glyphs::*`, `xps::font::*`, `xps::profiles::*`, `xps::resources::*`, `xps::paint::*` | every | an XPS page's paint is the converter's own pipeline, whose stages SU-12.26 sorts |
| SU-12.48 | `cbz::*` | every | an archive's readers hand back entries, pages and errors of their own, and the synthesiser a document and its report |
| SU-12.50 | `barcode::*` | every | a symbol is a struct of its bars, its clear space and its lines of text, made by an encoder a symbology and drawn on a page being built in a style of plain numbers and an optional font, and what its data breaks is an enum with a payload |
| SU-12.54 | `page_objects::*`, `DocumentEditor::page_contents`, `DocumentEditor::page_resources`, `DocumentEditor::name_resource`, `DocumentEditor::revision`, `DocumentEditor::upcoming`, `BlendMode::pdf_name` | every | a page's objects are a tree of values, each named by its path, with lists of clips and marked-content sequences beside it, and an edit list is one enum, a list of placeholders one of pairs of texts, each with where the second stands, beside a list of faces, and what is told of one is a value naming its run, its text and its face; a paragraph is a list of lines of runs, each naming its object, and what its fonts show another text by a list of glyphs and one of characters; a page's content streams, by reference, its resources and what is named in a copy of them, a blend mode's name and the state an editor is in are what the model edits by |
| SU-12.56 | `toc::*`, `pagination::*`, `bates::*`, `watermark::*`, `DocumentEditor::import_pages`, `DocumentEditor::shift_page_labels` | every | contents are laid by a struct of styles, a heading and margins over a font the caller holds, and answer with the pages they came to |
| SU-12.57 | `Document::revision_count`, `Document::revision_range`, `Document::revision_bytes`, `Document::at_revision`, `Document::roll_back`, `Document::revision_changes`, `RevisionChanges`, `RevisionChanges::is_unchanged`, `ObjectChange`, `ObjectChangeKind::*`, `RevisionError::*`, `Merge::*`, `MergeError::*`, `MergeOptions::*`, `Renaming::*`, `OutlineMode::*`, `Merged::*`, `Renamed::*`, `NameKind::*`, `MergeWarning::*`, `MergeWarningKind::*`, `Document::compare_text`, `Comparison`, `Comparison::serialize`, `Comparison::annotate`, `ComparisonChange`, `ComparisonFormat::*`, `ChangeClass::*`, `ChangeSide`, `ChangeFormat`, `ChangeRegion`, `ChangeMark`, `CompareWarning::*`, `CompareError::*`, `ComparedDocument::*`, `COMPARISON_FORMAT_VERSION`, `MAX_EDITS_SEARCHED`, `MAX_COMPARED_WORDS`, `Page::compare_visually`, `Page::compare_overlaid`, `VisualOptions`, `IgnoredRegion`, `OverlayColours`, `VisualObjects`, `VisualObject`, `VisualObjectKind`, `VisualObjectChange`, `VisualObjectPlace`, `Document::compare_visually`, `VisualComparison`, `VisualComparison::is_same`, `VisualComparison::serialize`, `VisualPair`, `VISUAL_COMPARISON_FORMAT_VERSION`, `VisualPage`, `VisualPage::is_same`, `VisualSide`, `VisualRegion` | every | a revision is a range, borrowed bytes, a document of its own or an editor over it; what changed between two is a list whose rows each hold an enum, one arm of it a list of paths; and what refuses one is an enum one arm of which carries the range a source could not supply; a merge borrows the editor it puts documents into, is told what becomes of outlines by an enum one arm of which holds a name, takes each document with a name and hands back a range for it, is undone where it is dropped, and ends with two lists of rows, one arm of each row's kind holding a name of its own; and what refuses a document carries a count or that range; a comparison takes a second document and ends with a list of changes, each of two sides that hold a text, a list of quads by page and at times a font's name, a size and a colour, and a list of warnings whose arms hold a count or a page; and marking it borrows an editor and hands back a list of rows; and two pages compared by their pictures take a second page and a struct with a render's options and a list of rectangles in it, and hand back two sides, each with its warnings, how far the one was laid from the other, a list of regions, a list of objects with what each is as an enum that carries a string, and a bitmap where it is asked for, and two documents a list of such or of the page that only one of them has, which is written out as a string |
| SU-12.58 | `DocumentEditor::attached_file`, `DocumentEditor::replace_attached_file`, `DocumentEditor::detach_file`, `DocumentEditor::detach_files`, `DocumentEditor::embed_file`, `Detached`, `Document::embedded_file_info`, `Document::embedded_file_data`, `EmbeddedFileInfo::*`, `EmbeddedFileData`, `FileChecksum` | every | an attached file read back is a struct with its bytes, what its stream says of it another with a list of bytes for its checksum, and how the two stand an enum; the bytes themselves cross |
| SU-12.60 | `page_ranges::*`, `geometry::*`, `overlay::*`, `impose::*`, `split::*` | every | a list of pages is parsed from a line of text into a value that answers with lists of places, and what is wrong with one is an enum with payloads; what is done to the pages named takes an editor and such a list and answers with one, and where a box is to be and how large something is on paper are enums with payloads |
| SU-12.62 | `content_filter::*`, `clean::*`, `outline_text::*`, `recolour::*`, `trim::*` | every | a filter is a trait a host implements, handed each operator with its operands, a list of tokens, and the graphics state it runs in; a cleaning is a struct of options answered by one of lists of objects and counts; a conversion of text takes a host's font provider among its options and answers with objects, counts and a list of where text stays, each with a reason; a recolouring answers one device space with the same, and a trimming a rectangle and a font provider |
| SU-12.63 | `OutlineStyle::*`, `bookmarks::*`, `Document::language`, `Document::page_mode`, `Document::page_layout`, `Document::mark_info`, `DocumentEditor::set_language`, `DocumentEditor::set_page_mode`, `DocumentEditor::set_page_layout`, `DocumentEditor::set_mark_info`, `PageMode::*`, `PageArrangement::*`, `MarkInfo::*`, `Document::page_label_ranges`, `thumbnails::*`, `Page::thumbnail`, `DocumentEditor::set_page_thumbnail`, `DocumentEditor::remove_page_thumbnails`, `Document::article_threads`, `DocumentEditor::set_article_threads`, `ArticleThread::*`, `Bead::*`, `ArticleError::*`, `Page::transition`, `Page::display_duration`, `DocumentEditor::set_page_transition`, `DocumentEditor::set_page_duration`, `PageTransition::*`, `TransitionStyle::*`, `TransitionLines::*`, `TransitionMotion::*`, `TransitionDirection::*`, `transitions::*`, `Document::repaired`, `Document::first_repair`, `CosDocument::repaired`, `CosDocument::first_repair`, `OpenOptions::refuse_repair`, `OpenError::NeedsRepair`, `RepairError::*`, `Document::portfolio`, `Document::portfolio_files`, `portfolio::*`, `DocumentEditor::set_portfolio`, `DocumentEditor::set_portfolio_details`, `DocumentEditor::move_portfolio_file`, `PageTemplate::*`, `Document::page_templates`, `DocumentEditor::page_templates`, `DocumentEditor::spawn_page`, `SpawnedPage::*`, `SpawnError::*` | every | how the title of an outline's entry is shown is a colour an entry may not state and two switches, beside the entry's title, its target and its children, which cross as rows with each one's depth; and an outline as text is a string each way, with a list beside it of what its entries do not say and an error that has a line and an enum with payloads, and one made of the headings is that list of rows and another of the headings, each with who says that it is one; the language, how a document opens and what it says of its tags are a string, two enums and three switches that may each be unstated; and the ranges of labels are the list that sets them, read; a thumbnail read is a bitmap or none, those drawn are a list of the pages, their images and the warnings of each, and one of the caller's is an image as the writer takes them; an article is a row of what is said of it and a list of its places; and a transition is an enum whose styles have payloads, which crosses as a struct of a style and all that one may go by, and a frame of one is a bitmap made of two and two counts; and a repair is a document made of a document, a refusal of one a switch of the open and its error a warning; and a portfolio is a record of lists, its folders a tree, and what is listed of a file rows of an enum with payloads |
| SU-12.64 | `form_actions::*`, `Action::subtype`, `Document::actions_of`, `Document::action_chain`, `DocumentEditor::perform`, `DocumentEditor::reset_fields`, `form_batch::*` | every | an action's arm holds what its type says, enums with payloads, lists of fields, annotations and layers, and numbers that may not be there; what one sends is a URL, a method, bytes and a list, made with a callback that reads a file, and what one takes in leaves lists of fields, names, refusals and warnings; a table is rows of values of each kind, a batch an iterator over editors, and an export's format and its refusals enums |
| SU-12.65 | `HostRefusal::*`, `HostResources::*`, `HostTally`, `ResourceName::*`, `ResourceProvider`, `epub::route_with`, `SaveOptions::external`, `Saved::external`, `DocumentEditor::external_streams`, `DocumentEditor::external_specification`, `DocumentEditor::check_internalise`, `DocumentEditor::internalise_stream`, `layout_api::*` | every | a provider is a trait a host implements, handed each name, an enum over a text, and answering with bytes or nothing; the adaptor over it counts what came of them and lists what was refused, each a name with an enum one arm of which has no payload; a save asked for the streams in other files takes the same provider and answers with two lists, each stream with a file or a reason that are enums with payloads; a layout made in code is values put in one another, each with a style of declarations, and answers with a builder or with HTML laid out in a box, and a table of one that is given its rows one at a time borrows the builder it writes to until it ends |
| SU-12.69 | `review::*` | every | a review is a list whose rows each hold an annotation with the payload of its family, a list of the subordinates of its group and one of the changes of its state, each with a user, a state and a date that may be missing; a filter is a structure of lists, some empty, with an order that is a list of its own; and a summary is two styles with their fonts, a filter, an order, sizes and lists of names, answered by a range of pages, two counts and a list of characters, or by an enum with payloads; and what became of the comments brought into another version is a list whose rows each hold a comment and an enum with payloads |
| SU-12.69 | `form_data::AnnotationData::*`, `form_data::AnnotationExport`, `form_data::AnnotationImport`, `form_data::AnnotationRefusal`, `form_data::ExchangedAnnotation`, `form_data::ExportedAnnotations`, `form_data::ImportOutcome`, `form_data::ImportedAnnotation`, `form_data::KnownAnnotations`, `form_data::RefusedAnnotation`, `form_data::export_annotations`, `form_data::import_annotations`, `form_data::read_fdf_annotations`, `form_data::read_fdf_annotations_with_password` | every | the annotations of a file of form data are a handle whose rows each hold a page, an annotation with the payload of its family and the name of what it answers; the places that are exported, and those that a revision has of what is gone, are lists of numbers by pages; the pages that a file's go to are pairs of numbers, or none; and what became of each is a row with an enum one arm of which carries another, a page, a reference and a name that may be missing |
| SU-12.70 | `measure::*`, `geo::*`, `Page::viewports`, `Page::viewport_at`, `Page::scale_at`, `Page::scale_of`, `Document::measured` | every | a viewport holds a measure, an enum one arm of which is six lists of number formats, each a struct of optional text and numbers, and another a map's lists of points beside its coordinate systems, a refusal names the entry it is about, and what is measured is a value and its text or the reason there is neither |
| SU-12.74 | `three_d::*`, `Page::artworks`, `Document::artwork` | every | an artwork is a struct with a list of views, each of enums with payloads and lists of planes and nodes, and its scene is named lists of nodes, resources and motions whose models hand out arrays of positions, normals, colours and corners, and whose pictures are drawn by a `Shot` of enums with payloads, planes and nodes |
| SU-12.75 | `rich_text::*`, `RichTextFault::*`, `spelling::*` | every | a rich text is a tree whose elements each have a name, attributes and a style with a list of families, and its warnings, like the faults of a look that is drawn from one, are enums with payloads; a dictionary is a trait a host implements, asked for each word with its language, and what it does not know is a list of texts, each with a place that is an enum with payloads and a list of ranges |
| SU-12.76 | `media::*`, `Page::media`, `Document::media`, `Document::rendition`, `Document::renditions`, `Document::sound` | every | what an annotation plays is an enum with payloads, and a rendition a tree of choices whose media are structs of enums with payloads, lists of players and lists of texts by their language, each value that is asked for with whether it must be honoured; which medium is to be played is found by a callback; a sound is a struct whose samples are an array, and whose file a host is asked for; and rich media are lists of files, of configurations with lists of instances, and of views |

## Refused by name

| What | How it shows | Why | See |
| --- | --- | --- | --- |
| Signing: `DocumentEditor::save_signed`, `Signer`, and the request a signer is handed and its refusals, `SigningRequest::*`, `SignRefused::*` and `SignError::*` | no `tpdf_*` entry point takes a callback | a signer is a host callback; in-engine keys, deferred two-phase signing and a signing callback are a roadmap row | [ROADMAP](../ROADMAP.md) SG-09 (design/bindings-write.md) |
| The payloads inside a signature enum — which revision, which defect, whose certificate, how many bits | the enum arm crosses, the payload does not | a C enum has no payload, and a struct invented here to carry one would be this crate spelling something the facade already spells (ruling 11) | [signatures](../design/signatures.md) |
| Rendering in bands into a sink: `Page::render_into`, `DisplayList::render_into`, `BandSink`, `BandedPage::*`, `Band::*`, `BandedRender::*`, `PngSink::*`, `NetpbmSink::*`, `DEFAULT_BAND_ROWS` and `MAX_BANDED_SIDE` | none: a render through the C ABI or a binding hands back the whole bitmap | a sink is a Rust trait object the render calls band by band, lending each band's rows for that call alone; a host would implement it as a callback called in the middle of a render, which no render entry point of the C ABI takes | [rendering](rendering.md), [design/banded-output.md](../design/banded-output.md) |
| CommonJS build | none; ESM only | two builds of the engine can diverge; a CommonJS entry that re-exports the one ESM build cannot | [ROADMAP](../ROADMAP.md) SU-14 |
| Holding a wasm `view()` across an engine call | the view becomes zero-length | wasm memory growth detaches the buffer; use `data()` | — |
| The host's system fonts in JavaScript | `PdfDocument` has no `useSystemFonts`; a host hands its faces over through `setFonts` | `wasm32-unknown-unknown` has no file system and no font directory, so the provider would have nothing to read (NG-08) | [fonts](fonts.md), [design/system-fonts.md](../design/system-fonts.md) |
| A security handler the engine lacks | `TpdfStatus::UnsupportedHandler` | public-key encryption is absent | [encryption](encryption.md) |
| Streaming in Ruby over a source Ruby implements (`ByteSource`) | `TinkerPdf::Document` has no streaming open; every other function is there | `tpdf_document_open_streaming` takes its vtable **by value**, and Fiddle passes no struct by value; and the engine calls `read` from whatever thread is working, where a Ruby block would run without the GVL. A by-pointer variant on the C ABI would answer the first and not the second | [opening](opening.md), [ROADMAP](../ROADMAP.md) SU-13.3 |
| Swift beyond its core | the core only, no parity program, not in `bindings-parity` | never compiled; widening unverified source would only widen what nobody has run | [ROADMAP.md](../ROADMAP.md) |
| Published packages | `pip install` / `npm install` / `dotnet add package` do not work, and Go, Ruby, Java and Swift have no package at all | `release.yml` publishes the wheels, the npm package and the NuGet package only on the owner's merge of `develop` into `main` at a workspace version with no `v<version>` tag; the Go, Ruby, Java and Swift bindings have no packaging | [ROADMAP.md](../ROADMAP.md) |

## Verified

- `crates/tinker-pdf-ffi`'s unit tests drive the boundary end to end: a
  document opens and reports its pages, page size and text cross, rendering
  crosses with its pixels, authentication reports which password matched,
  null and nonsense arguments are refused rather than dereferenced, a page
  past the end is reported, the version string is readable, and a supplied
  face reaches the C ABI (with the no-regular-face and null-document
  refusals).
- `crates/tinker-pdf-ffi/tests/system_fonts.rs` holds the system-font call:
  `a_document_can_use_system_fonts` draws a page whose font no face answers
  blank, then inked once the provider is installed over a temporary root of a
  face synthesised in the test, the root crossing by its length from a buffer
  that holds more; and
  `roots_that_cannot_cross_are_refused_and_change_nothing` refuses a null
  document, a null array, a null root and a root that is not UTF-8, each
  naming what it refused, with the page still drawn through the provider
  installed before. Neither reads the machine's fonts.
- **The write surface is pinned by the same equality with the facade** that
  the signature surface is, and for the same reason: it is what makes it a
  projection rather than a second writer. The fill-and-save script and the
  build-a-document script are each written twice, once through the C ABI and
  once against the facade in Rust, and the two must produce **the same
  bytes** — not a valid document, not a similar one. Around them: the
  incremental save's original-bytes prefix (7.5.6) asserted on the C ABI's own
  output and the result re-opened through the strict validator (ruling 13);
  the fill report's widget `ObjRef` and defect, with the undamaged control
  field proving an empty report is reachable; each `FillError` variant
  arriving as its own status; a checkpoint round trip with three redundant
  restores to show idempotence; an editor outliving its document; a refusal
  naming the call and argument; `tpdf_write_options_init` equalling
  `WriteOptions::default()` *and* being what the save uses; encryption
  byte-equal with fixed entropy and refused with 47 bytes; all eight
  destination kinds with NaN as null; a double `finish` and a double
  `push_page` returning `SpentHandle` and naming the call that spent the
  handle; an abandoned page leaving the document byte-identical; and a null on
  every entry point, with every `tpdf_*_free` accepting null.
- The signature surface is pinned by an **equality with the facade**, which
  is what makes it a projection rather than a second implementation: a
  fixture signed twice through `DocumentEditor::save_signed` with a stub
  signer — in the test, so it runs without the fetched corpus — is read
  through the C ABI and through `Document::signatures` /
  `verify_signatures`, and every field name, sub-filter, `/Reason`,
  `/Location`, `/Name`, coverage, span, CMS state, digest, signature check,
  chain, signer subject/issuer, validity window and weakness must agree.
  Signed twice because the second signature is what leaves the first
  covering only a revision, which is the one shape that gives a verdict a
  weakness to carry. Alongside it: a null document, a null handle on every
  accessor, an index past the last signature (`NoSuchSignature`, and a span
  or weakness index past the end as `BadArgument`, because the two are
  different mistakes), an unsigned document answering "none" rather than
  failing, an anchor that is not a certificate refused and not kept, the
  instant ignored unless the flag says otherwise, and signatures outliving
  the document they came from. CI's tests build and run the crate on every
  pull request, and build the two bindings natively beside it, since they
  are workspace members; the bindings' local proof builds each binding's
  package, and `cargo xtask fuzz`, inside `cargo xtask check`, checks the
  fuzz crate, which is outside the workspace.
- Smoke tests run against an *installed* artifact, never the source tree:
  `bindings/python/tests/wheel_smoke.py` against a `pip install`ed wheel,
  `bindings/js/tests/node_smoke.mjs` against an `npm install`ed tarball,
  `bindings/dotnet/tests/Smoke` against a local folder feed, the source list
  cleared and `TinkerPdf` mapped to the folder alone so a missing package
  fails rather than resolving from nuget.org, which is mapped only the SDK's
  own net8.0 targeting and app-host packs, restored from it when the SDK
  asks for a version the machine does not have installed. Each asserts the
  blank-then-inked render. `wheel_smoke.py`
  also opens a generated four-megabyte file by path and from its bytes —
  the same page count and page-one text, and the path open streamed — and
  a damaged file and a linearized one updated since, whose path opens warn
  what their bytes warn and are read whole; the bindings' local proof runs
  it against the wheel it builds, and `release.yml` runs it against each
  platform's wheel and greps `WHEEL-SMOKE: RAN`. The .NET Smoke program
  holds `OpenFile` to `Open(bytes)` over three files made the same way,
  comparing each file's `ReadWarnings()` by kind, place and sentence, and
  runs the command stream's leg, before it prints `DOTNET-SMOKE: RAN`; it
  runs locally against the packed
  package, and `release.yml` runs it against the package it builds.
- The **write** legs run beside them, from the same installed artefacts:
  `write_parity.py`, `write_parity.mjs` and the Smoke program's third
  argument, each printing `WROTE sha256=<hex>` per script, and
  `crates/tinker-pdf/examples/write_parity.rs` doing the same against the
  facade. `release.yml` greps for those lines on every platform its smoke jobs
  cover, so a package that shipped a read-only `cdylib` fails its own
  release pipeline. Each also asserts the leg its language can express and the
  others cannot: the Python context manager and the .NET
  callback-`Transaction` restore on an exception, and the JavaScript three
  liner restores on a throw — every one of them checked by saving before and
  after and comparing hashes, which is the only form of that assertion that
  cannot be faked, and every one of them requiring the exception to *still
  escape*, because a rollback that also hid the reason would be the worst of
  both.
- **The read surface is pinned by the same equality with the facade**
  (`src/read/tests.rs`): a document built in the test with every shape the
  surface reads — an empty `/Author` beside an absent `/Subject`, a nested
  outline with explicit, URI and named targets and a heading with none, links
  of two kinds, page labels, an attachment and an XMP packet — and the shifted
  outline fixture are read through the C ABI and through `Document`, and every
  `/Info` entry, `/Trapped`, version, label, outline entry and destination
  (every view number, NaN against `None`), link rectangle, reference, action
  and its bytes, attachment field and decoded byte, the XMP packet and every
  warning's offset, object, slug and sentence must agree. Around them: an
  index past each list's end is `BadArgument`, a page past the end is
  `NoSuchPage`, the attachments handle reads bytes after its document is
  freed, `the_page_label_handle_holds_its_own_copy_of_every_label` frees the
  document before reading the first of 300 labels and holds every read to the
  facade's, a null handle is refused on every entry point and every
  free accepts null, and the enums' numbers are pinned.
- **The document operations are pinned by byte equality with the facade**
  (`src/docops/tests.rs`): every operation made through the C ABI and the
  same operations against `DocumentEditor` save the same bytes, which the
  facade then reads back as the labels, attachment, title, `/Trapped`,
  packet, trim box and outline asked for; a sanitise through the C ABI of a
  document with a JavaScript open action, an attachment, `/Info` and XMP
  saves the facade's bytes and reports the facade's entries — every removal,
  holder, path step and action — and its object deletions. Around them: a
  boundary read back equal to `Page::boundary` for all five; each refusal
  (no range at page 0, a name already attached, a month out of range, a date
  key to the text setter and the reverse, `Absent` to `set_trapped`, a
  rectangle with no area, a page past the end) writing nothing and naming
  why; a spent outline entry refused on a second `set_outline`; null on every
  entry point; the enums' numbers and `TpdfDate`'s 32 bytes pinned.
- **The forms surface is pinned by byte equality with the facade**
  (`src/forms/tests.rs`): a field of every kind created through the C ABI
  and through `DocumentEditor::add_field` saves the same bytes; a document's
  form data, data built a field at a time and data read from FDF and XFDF
  carry the facade's fields, values and source, and write the facade's FDF
  and XFDF bytes; applying it saves what `form_data::apply` saves, and a
  refused apply writes nothing; every warning crosses as its own kind with
  its strings, from an XFDF and from an FDF that reaches all four arms.
  Around them: each refusal (a taken name, a rectangle with no area, a check
  box on a page past the end with `Off` as its export value, a radio group
  with no buttons) writing nothing and naming why; bytes that are neither
  format, and a value XML
  cannot carry, refused as `FormDataRefused` with the reader's sentence;
  null and out-of-range on every entry point; the enums' numbers pinned; and
  `TpdfRadioButton`'s 48 bytes in `tests/layout.rs`.
- **The builder's graphics resources are pinned by byte equality with the
  facade** (`src/graphics/tests.rs`): a document using every one of the
  calls builds the same bytes through the C ABI and through
  `DocumentBuilder`, declares 2.0 and passes the strict validator; an
  initialised `TpdfExtGState` registers exactly `ExtGState::default()`; each
  refusal (a version part past a byte, names and widths that disagree, a
  first code past 255, an alpha past one, a mask over a form with no group, a
  degenerate box, a zero step, four page calls naming nothing) writes
  nothing, so the finished document equals the facade's built from the
  calls that were taken; null on every entry point and a spent builder are
  refused; the enums' numbers and both structs' layouts are pinned.
- **The command stream is pinned by equality with the facade**
  (`src/commands/tests.rs`): `the_command_stream_round_trips_through_the_c_abi`
  reads the stream of a page holding every kind a page's stream is written
  with through the cursor and the fields as the facade's records — every
  kind, number and field, the reals to the bit — and pushes them back
  through the encoder to the facade's bytes, and a stream of the four kinds no
  page there writes (`Colorants`, `GroupBudgetSpent`, `NestedBudgetSpent`,
  `DepthRefused`), pushed by hand, round-trips the same way. Around it: the
  cursor's end and rewind, a field and a record past the end, each accessor
  against its record's fields and against a record of another kind, the
  encoder's refusals and a finish twice, bytes the reader refuses, a newer
  minor's record read as -1, the stream's version, page, size and bytes, its
  render against the page's, and null on every entry point.
  `a_parse_under_a_callers_budgets_is_the_facades` holds
  `tpdf_command_budgets_default` to `CommandBudgets::DEFAULT` and a parse
  under the defaults and the largest budgets to a plain parse, and each
  budget set below what the page's stream, or a stream of its page record
  with an array of functions and a pattern space pushed by hand, needs to
  the refusal and sentence `CommandStream::parse_with` gives;
  `a_streams_usage_is_the_one_it_was_written_for` reads the usage of the
  page's stream, of the page's display list recorded for each usage and of
  the page record pushed with each usage's number as the facade reads it;
  `a_streams_pixel_size_is_its_renders_and_the_pages` holds the pixel size
  at nine scales, the ones no render takes and one a canvas clamps among
  them, to `CommandStream::pixel_size` and `Page::pixel_size`, and at each
  but the clamped one to the render's bitmap; and
  `tpdf_command_stream_major` and `_minor` answer the facade's constants.
  `src/raw_enum_tests.rs` pins `TpdfCommandKind`'s arms to the facade's
  kinds by name and its refusal of a number it does not declare, and
  `tests/layout.rs` the six structs' layouts.
- **Tagged writing is pinned by byte equality with the facade**
  (`src/tagging/tests.rs`): the *tagged* script's document built through the
  C ABI equals the facade's, passes the strict validator and reads back
  through `Document::structure` with no warning; one tag handle opens both
  keyed halves; a refused role mapping, a close with nothing open and the
  opens past the depth the reader walks write nothing, so the document
  equals the facade's built from the calls that were taken; null on every
  entry point is refused; `TpdfTagText`'s numbers are pinned.
- **Signatures in Python and JavaScript** are held by the *signatures*
  script's hash, equal to the facade's, and by an assertion leg in each
  script for what only those two carry: an anchor that is not a certificate
  refused and not kept, the anchor's and recognised subfilter's names, DER in
  `/Contents`, one `SignerInfo`, the anchor subject the chain names, an
  `outside-validity` weakness naming a subject when judged at the epoch, and
  `no-anchors` with no subject and no trust when nothing is trusted.
- `cargo xtask bindings-parity` compares every surface against the recorded
  answers in `xtask/src/parity.rs` and `bindings/parity`.
- **The generator** is held by `xtask`'s tests, which give it a small facade
  with a type of every shape and hold what it writes for each surface, name an
  item no rule carries, and grow the facade in its middle without moving a
  number; `crates/tinker-pdf-values` round-trips every kind of node and
  refuses each malformed block with its place.
- **The command stream on every surface** is held by the *command-stream*
  script's hash: the graphics artefact's page streams, decoded into each
  surface's own records and fields and written back through its own types,
  equal to the facade's.
- **Go, Ruby and Java** are held by the parity programs — every recorded hash,
  equal to the facade's — and by smoke programs that render
  blank-then-inked and then call every declaration the parity programs do
  not. `crates/tinker-pdf-ffi/tests/layout.rs` pins the
  hand-packed structs. The Swift package
  has never been compiled.
- `bindings/js/demo/verify.mjs` drives the browser demo in headless
  Chromium and checks the ink's bounding box is the shape of a line of
  text rather than a smear or a stray pixel.
- The release workflow asserts the `abi3` wheel tag and greps the `.nupkg`
  for all three RIDs ([verification](../verification.md)).
