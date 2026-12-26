# Bindings write surface

The binding surfaces — the C ABI, Python, JS/wasm and .NET, with Go, Ruby and
Java over the C ABI — project `DocumentEditor` and `DocumentBuilder` the way
they project `Document`: open a form, fill it, save it incrementally; build a
document from pages, fonts and images; and prove every surface did the same
thing by hashing the bytes ([features/bindings.md](../features/bindings.md)).
The facade exports `DocumentBuilder`, `DocumentEditor`, `PageBuilder`,
`WriteOptions`, `WriteMode` and `Encryption` (`crates/tinker-pdf/src/lib.rs`),
and `Document::editor()` hands an editor over the shared `Arc<CosDocument>`.
What a binding has to cross is not capability but shape:
`DocumentEditor::transaction(|tx| ..)` and
`DocumentBuilder::add_page(w, h, |page| ..)` take closures, and closures do not
cross an FFI boundary. Ruling 11 ([rulings.md](../rulings.md)) says what to do
about that: the facade grows the closure-free equivalents first, and every
binding stays a 1:1 projection with no logic of its own. *The read half*,
below, states how the facade's read-only items cross — lists, borrowed data,
values with arms, warnings — and the recipient callback public-key opening
needs; *The rest of the surface* states the rules for everything else, and the
generator that applies them all, for every step of SU-12 to use.

## Scope

- Facade primitives in `crates/tinker-pdf` (and `tinker-pdf-cos` beneath it):
  closure-free primitives that the closure APIs are sugar over —
  an editor checkpoint/restore pair, and an owned-`PageBuilder`
  begin/push pair — with the transactional semantics of
  `DocumentEditor::transaction` preserved and stated.
- The C ABI in `crates/tinker-pdf-ffi`: editor, builder, page-builder,
  checkpoint and byte-buffer handles under the crate's ownership rule
  ("the engine allocates and the matching `tpdf_*_free` releases"), append-only
  `TpdfStatus` growth, and typed refusals crossing the boundary intact
  (rulings 2 and 10).
- Idiomatic wrappers in `bindings/python` (PyO3, facade-direct),
  `bindings/js` (wasm-bindgen, facade-direct) and `bindings/dotnet`
  (`SafeHandle` over the C ABI), each 1:1 per ruling 11.
- Write-side parity: one fill-and-save script and one build-a-document script
  driven from every surface, asserting byte-identical output by SHA-256,
  run from the installed artefacts (`write_parity.py`, `write_parity.mjs`,
  `bindings/dotnet/tests/Smoke/Program.cs`) and checked by `cargo xtask`.
- Documentation: `docs/features/bindings.md` describes the write surface
  beside the committed C header, and the three package READMEs follow.

## Non-goals

- No new facade capability. Everything projected here exists on
  `DocumentEditor` and `DocumentBuilder`; APIs the facade lacks are out of
  scope. Editing what a page draws is the facade's `page_objects`
  ([page-objects](page-objects.md)), whose projection is
  [ROADMAP](../ROADMAP.md) SU-12.54; editing its text as paragraphs is ED-02,
  and reaches the facade first.
- No callbacks into host code on the write surface. `FontProvider` stays the
  byte-blob `SimpleFontProvider` projection `tpdf_document_set_fonts` is; no
  host closure runs inside the engine on this surface, so no unwind crosses
  the boundary. A key the engine does not hold crosses as one callback, as
  ruling 20 rules (H-28's answer): signing, [ROADMAP](../ROADMAP.md) row
  SG-09, and unsealing, *The read half*'s recipient callback, on SG-09.4's
  machinery, with script host requests (FJ-17) and warning and progress
  callbacks (SU-21) beside it.
- No streaming or file-handle I/O. Bytes in, bytes out
  (ruling 8 discipline at the boundary).
- No new packages or registries. The wheel/npm/NuGet pipeline
  (`cargo xtask release`, `nuget-stage`, `release.yml`) carries the write
  surface, and its smoke jobs run the write legs.
- No entropy defaults. `Encryption::entropy` is 48 caller-supplied bytes by
  design (`tinker-pdf-cos/src/write.rs`); no binding substitutes its own
  randomness, because a binding that invents a default violates ruling 11 and
  hides the one input that makes encrypted output non-reproducible.

## Design

**The facade grows first: two closure-free primitives.** The closure APIs are
kept — they are the right Rust — and implemented as sugar over primitives
that cross FFI:

- *Editor checkpoints.* `DocumentEditor::checkpoint() -> EditCheckpoint` and
  `DocumentEditor::restore(&mut self, &EditCheckpoint)`
  (`tinker-pdf-cos/src/edit/mod.rs`) make the editor's own state — its
  overlay, deletions, object counter and page order among it — a public
  opaque value; `transaction()` is checkpoint → body → restore-on-`Err`. The
  doc comment on `transaction` rejects a
  begin/commit/rollback triple because a triple leaves an editor in a state a
  later reader cannot classify; checkpoints preserve exactly that property
  across FFI. There is no "open" state: a checkpoint is a value, restoring is
  idempotent, dropping one commits nothing because nothing was pending. The
  transactional contract — `Err` restores objects written, objects deleted,
  page order and the object-number counter — is inherited, not re-proven,
  because both forms run the same two functions.
- *Owned pages.* `DocumentBuilder::begin_page(w, h) -> PageBuilder` and
  `DocumentBuilder::push_page(&mut self, PageBuilder)`
  (`tinker-pdf-cos/src/build.rs`) split `add_page(w, h, draw)`, which is
  begin → draw → push. `begin_page` takes the snapshot of the builder's
  resource set the page draws with, so a font registered after `begin_page`
  is invisible to that page — the same timing the closure form imposes.
  `PageBuilder` has no public constructor; a page is born from a builder or
  not at all.

**The C ABI in `tinker-pdf-ffi`.** Five opaque handle types beside
`TpdfDocument` and `TpdfBitmap`: `TpdfEditor`, `TpdfBuilder`,
`TpdfPageBuilder`, `TpdfCheckpoint`, `TpdfBuffer`, each with its `tpdf_*_free`
accepting null, per the crate's ownership rule stated once at the top of
`src/lib.rs`.

- *Lifetimes.* `tpdf_document_editor(doc, out)` projects
  `Document::editor()`; because the editor holds its own `Arc<CosDocument>`,
  the editor handle is independent of the document handle — freeing the
  document first is legal, and the .NET `SafeHandle`s need no parent-child
  keep-alive.
- *Consuming calls.* `DocumentBuilder::finish(self)` and `push_page`
  consume in Rust, and a consuming FFI call is a double-free factory. The
  handle boxes an `Option<T>`: `tpdf_builder_finish` and
  `tpdf_builder_push_page` `take()` the value, later calls on a spent handle
  return `TpdfStatus::SpentHandle` with `tpdf_last_error_message` saying
  which call spent it, and `tpdf_*_free` stays required and safe. Free remains
  symmetric with allocation everywhere.
- *Bytes out.* `tpdf_editor_save(editor, options, out)` and
  `tpdf_builder_finish(builder, out)` yield a `TpdfBuffer` —
  `tpdf_buffer_data`/`tpdf_buffer_len` borrow until `tpdf_buffer_free`,
  exactly the `TpdfBitmap` pattern. Save options cross as a flat
  `#[repr(C)]` struct, `TpdfWriteOptions`: mode (rewrite/incremental, 7.5.6),
  linearize (Annex F), the version, object streams, compression, garbage
  collection, and an optional encryption block (user/owner passwords,
  permission bits, the 48 entropy bytes), mapping `WriteOptions` field for
  field but `coding`, `deduplicate_streams` and `parallelism`, which cross at
  their defaults: Flate, off and serial.
- *Errors.* `TpdfStatus` grows append-only: a status keeps its number.
  `FillError`'s variants (`NoSuchField`, `ValueRefused`,
  `FieldUnreadable` — 12.7.4.3, refusal over truncation) map to distinct
  statuses; editor methods that return `bool`/`Option` (`delete_page`,
  `rotate_page`, `insert_page`) map false/None to `EditRefused`, with a
  message naming the call and the argument it refused.
  `SkippedWidget` is the fourth outcome — written but not wholly drawable —
  and is not flattened into failure: `tpdf_editor_fill_field` returns
  `Ok` plus a `TpdfFillReport` handle the caller iterates
  (`tpdf_fill_report_count`, `tpdf_fill_report_message(i)`,
  `tpdf_fill_report_widget(i)`, `tpdf_fill_report_defect(i)`), preserving
  ruling 10's provenance — each entry names its widget `ObjRef` and
  `WidgetDefect`; the field is the call's own argument.

**Wrappers stay 1:1.** Python and JS link the facade directly (PyO3,
wasm-bindgen), so they project `checkpoint`/`restore`, `begin_page`/
`push_page`, `fill_field`, `save`, `finish` as methods on `PyEditor`/
`PyBuilder` and `PdfEditor`/`PdfBuilder` types. Each may offer its language's
natural sugar — a Python context manager, a .NET callback-taking
`Transaction` — **implemented as nothing but checkpoint, host-language control
flow, restore**: the semantics stays the facade's, per ruling 11. JavaScript
offers none: an exported wasm-bindgen method borrows its `this` for the whole
call, so a callback that touched the same editor would fail, and the three
lines are the caller's ([bindings/js/README.md](../../bindings/js/README.md)).
An exception thrown by host code inside that sugar takes the restore path,
mirroring `Err`; no host code runs inside the engine, so no unwind crosses a
language boundary. .NET consumes the C ABI with `EditorHandle`,
`BuilderHandle`, `PageBuilderHandle`, `CheckpointHandle` and `BufferHandle`
following the `DocumentHandle`/`BitmapHandle` `SafeHandle` pattern in
`bindings/dotnet/TinkerPdf.cs`, and maps non-`Ok` statuses to `PdfException`
carrying the status and `tpdf_last_error_message`.

**Parity is byte identity.** Two scripts, fixed inputs: *fill-and-save* opens
a form fixture, fills named fields, saves incrementally (7.5.6 — the original
bytes must survive as a prefix, the property signatures depend on per 12.8.1).
The fixture is `testdata/form-fields.pdf`: the hand-written `/AcroForm` shapes
`edit/tests.rs`'s own inline test fixtures use, with one widget
deliberately lacking `/Rect` so the skipped-widget report leg is exercised,
not just possible. `testdata/form-fields.py` writes it, every object spelled
out by hand (`python testdata/form-fields.py testdata/form-fields.pdf`), and
`crates/tinker-pdf-cos/tests/form_fixture.rs` holds the committed bytes
([testdata/README.md](../../testdata/README.md)). *Build-a-document*
registers a base font and an image, draws two pages, sets info and outline,
finishes.
Both run with pinned `WriteOptions`, and an encrypted save is given fixed
entropy — the one input that would otherwise vary — so ruling 4's determinism
contract makes byte-identical output the *expected* result, not a lucky one.
The recorded hashes live in `xtask/src/parity.rs`; each surface's write leg
prints `WROTE sha256=<hex>`, and `cargo xtask bindings-parity` compares every
surface's lines against the recorded hash and exits nonzero on any mismatch or
any missing line. The saved bytes are additionally re-opened
through this engine's strict structural validator, which is what keeps
byte-identical outputs from being identically wrong — under ruling 13 that
check is first-party, so it cannot be absent and cannot be skipped.

**Packaging.** No new artifacts: the wheel, npm tarball and NuGet package
carry the write symbols. `cargo xtask release` (dry run by default),
`nuget-stage` and `release.yml`'s smoke gates include the write legs, so a
package that ships a read-only `cdylib` fails its own release pipeline.

## Milestones

1. Facade primitives: `EditCheckpoint`/`restore` and `begin_page`/`push_page`,
   the closure APIs as sugar over them, and the `testdata/form-fields.pdf`
   fixture.
2. The C ABI editor surface: `TpdfEditor`, `TpdfCheckpoint`, `TpdfBuffer`,
   `TpdfFillReport`, page operations, fill and save, with `TpdfStatus`
   appended.
3. The C ABI builder surface: `TpdfBuilder` and `TpdfPageBuilder`, push and
   finish over `Option<T>` boxing.
4. The Python and JS wrappers: `PyEditor`/`PyBuilder` and
   `PdfEditor`/`PdfBuilder`, with Python's transaction sugar over the two
   primitives.
5. The .NET wrapper: the five `SafeHandle`s, `Editor`/`Builder` classes and
   the status-to-`PdfException` mapping.
6. Parity and validation: the recorded write hashes,
   `cargo xtask bindings-parity`, run locally with `--require-all` once every
   surface is built, the strict-validator leg and the release smoke gates.

## Dependencies

- The packaging pipeline (`xtask release`, `nuget-stage`,
  `release.yml`) and the smoke tests it drives.
- Ruling 4's determinism contract
  ([features/determinism.md](../features/determinism.md)), which makes
  byte-identical output the expected result.
- The strict structural validator ([verification.md](../verification.md))
  for the validation leg.
- [docs/features/bindings.md](../features/bindings.md) (referenced by
  `tinker-pdf-ffi/src/lib.rs`) documents the surface; the projections owed are
  listed in [ROADMAP.md](../ROADMAP.md).

## Risks

| Risk | Mitigation |
| --- | --- |
| Consuming Rust APIs (`finish`, `push_page`) become FFI double-frees | Handles box `Option<T>`; consuming calls `take()`, spent handles refuse with `SpentHandle`, free stays symmetric and null-tolerant — asserted in the C ABI's tests |
| Checkpoint pair reintroduces the silent-misuse `transaction()` was designed against | No open state exists by construction: checkpoints are values, restore is idempotent, drop is inert; the Python and .NET wrappers ship the closure sugar so callers rarely touch the pair raw |
| `TpdfStatus` growth breaks the C ABI | Append-only discriminants; a `tinker-pdf-ffi` test asserts every variant's number |
| Byte-identical parity is brittle against legitimate writer changes | Hashes live in one place (`xtask/src/parity.rs`) and every surface is compared to *it*, so a writer change is one recorded update, not a flaky suite per surface; the strict validator is what keeps "identical" from meaning "identically wrong" |
| Encrypted output non-reproducible across surfaces | Entropy is caller-supplied by design; tests pass fixed bytes, and no binding is permitted a randomness default (ruling 11) |
| Skipped widgets flattened into success or failure across FFI | `TpdfFillReport` carries each `SkippedWidget` with its widget `ObjRef` and `WidgetDefect` (ruling 10); smoke tests assert the report crosses non-empty on the `/Rect`-less widget `testdata/form-fields.pdf` carries for exactly this |
| wasm memory growth invalidates borrowed views mid-edit | Write APIs return copies (`TpdfBuffer` on the C ABI, owned `Vec<u8>`/`bytes` in wasm and Python); the only aliasing view remains the read side's `viewUnsafeUntilNextAllocation`, whose detachment `node_smoke.mjs` demonstrates |

## The read half

*For [ROADMAP](../ROADMAP.md) row SU-12.* The sections above cross the write
surface; most of what SU-12 owes is the facade's **read-only items** — the
values a document, a page or a verdict hands back — and they cross by a
handful of rules, stated once here so that each step of SU-12 applies them
rather than inventing a shape. `cargo xtask bindings-coverage`
([features/bindings.md](../features/bindings.md), *Coverage*) holds every
surface to every item; these rules are how an item it owes gets projected.
Ruling 11 binds every one of them: a surface carries what the facade hands
back, in the facade's order, with nothing added, cached or defaulted of its
own.

### Scope

- **Lists and trees**: a facade value that is a sequence — a `Vec`, an
  iterator, a tree of nodes.
- **Borrowed data**: bytes and text the facade lends rather than hands over.
- **Values with arms**: enums whose variants carry payloads, verdicts with
  findings and abstentions inside them.
- **Warnings**: the warnings a value carries (ruling 10), with their
  provenance.
- **Read-side options**, and **errors** from a read.
- **Retained objects**: a value the facade keeps for repeated use.
- **The recipient callback** public-key opening needs
  (`Document::authenticate_with_recipient`), beside SG-09's signing,
  timestamper and entropy callbacks.

### Non-goals

- **Laziness across the boundary.** An iterator crosses collected; nothing on
  a surface holds a document's internals open between calls.
- **Counted work** (`Stats`), and the other shapes these rules do not cover:
  values a host builds, handles whose methods change them, closures, sources
  and items naming types the facade does not export. *The rest of the surface*
  states their rules, and which of the converters' parts take them.
- **Warnings and progress during an operation**: SU-21's callbacks (ruling
  20). A value's own warnings cross with it, as below.
- **Typed exceptions per status**: SU-14.1's, over the statuses these rules
  add.

### Lists and trees

- **On the C ABI a list is a value** (*Values*, below): the engine's own copy,
  so it outlives the document it was read from, with its length, its entries by
  their index and one `tpdf_value_free` for the whole. An index past the end is
  null. The lists with handles of their own — signatures and verdicts, the
  outline, a page's links, attachments, page labels, warnings, defects — are
  read by an accessor a field (`tpdf_<item>_<field>(list, i, out)`), where an
  index past the end is the family's own status (`NoSuchSignature`) or
  `BadArgument`, never a null on `Ok`.
- **An iterator crosses collected**, in the facade's order and under the
  facade's bound where it has one (`MAX_*`): the list is what the facade's
  iterator yields, taken once at the call.
- **A tree crosses as the facade holds it.** One nested in its own type is a
  record with the list of its children; one held in a table of nodes (the
  structure tree, a tree of HTML) is a live object with the facade's own calls,
  and its nodes cross in pre-order where the facade hands out a list of them.
- **Python and JavaScript hand back the language's own list** of read-only
  objects, each built at the call with every field the facade's value has.

### Borrowed data

- **On the C ABI a borrow lives as long as its handle or its value**, the
  `tpdf_bitmap_data` rule: a pointer into its storage with its length, valid
  until it is freed, never caller-freed. Text that is a call's whole answer is
  handed back as a fresh UTF-8 string freed with `tpdf_string_free`, a null
  on `Ok` meaning the field is absent, and bytes as a `TpdfBuffer`; bytes,
  which may hold a zero, always cross with their length.
- **Python copies into `bytes`**, or hands a `memoryview` over an object it
  owns; **JavaScript always copies** into a `Uint8Array` — wasm memory growth
  detaches a view across any engine call, the refusal table's wasm
  `view()` row.

### Values with arms: enums, verdicts and findings

- **A C-like enum crosses as its number**, append-only and pinned by a test,
  as `TpdfStatus` is; a caller-supplied one is an `int` checked on entry, as
  every enum a caller hands over is.
- **An enum whose arms carry payloads crosses as a record**: its arm's number
  and that arm's fields, read by `tpdf_<value>_kind` and
  `tpdf_<value>_<arm>_<field>`, a field of another arm answering as an absent
  one does. This is how SU-12's verdict and finding steps carry the payloads
  the refusal table's "payloads inside a signature enum" row keeps off the C
  ABI; that row leaves with the steps that apply this rule.
- **A verdict is a value with lists inside it**: its own fields and its lists —
  findings, abstentions, timestamps, gaps — each entry's arms by the rule
  above. A finding keeps its rule, its clause, its kind and the object it
  names.
- **Python and JavaScript** give such a value a `kind` — the facade's variant
  name in snake case — and the payload's fields as attributes, `None` or
  `undefined` where the arm has none; a verdict's lists are lists of those.

### Warnings

- **A value's warnings cross with it**, inside it where the facade has them
  there and beside it in one value where a call hands back both, so the two are
  never read from different calls: for each, its kind with its payload by the
  arm rule, the object it names (ruling 10's provenance), and its message.
- **Python and JavaScript** give the value a `warnings` attribute, a list of
  warning objects with `kind`, the object and the message.

### Read-side options and errors

- **An options struct is a value the host builds** (*Values a host builds*,
  below): made with the facade's defaults, its fields set after, and a field
  the facade appends to its `#[non_exhaustive]` options left at its default by
  a caller that does not know it. Python takes keyword arguments and
  JavaScript an object whose missing fields are the defaults.
  `TpdfWriteOptions` and `TpdfCommandBudgets` are structs of their own.
- **An error crosses as a status and `tpdf_last_error_message`**: a family of
  typed errors appends its arms to `TpdfStatus` once, each keeping its number,
  and the error's own sentence is the message; Python raises and JavaScript
  throws with it. *Errors*, below, adds the error itself as a value.

### Retained objects

A value the facade keeps for repeated use — a `DisplayList` — crosses as a
handle of its own, `Send + Sync` as `TpdfDocument` is, usable from any thread
and freed independently of its document, since it holds its own share of it.

### The recipient callback

`Document::authenticate_with_recipient(&dyn Recipient)` opens a public-key
document (7.6.5) by handing the caller each sealed file key with the
identifier of whose it is, for the one private-key operation the engine does
not hold the key for.

- **It crosses on SG-09.4's callback machinery, as ruling 20 has the signing
  callback cross** — H-28's answer — so the read half waits on no decision.
  Ruling 20 gives a key the engine does not hold one callback, so unsealing is
  that callback's second operation rather than a second callback: the key
  vtable SG-09.1 designs and SG-09.4 lands carries an `unseal` entry beside
  `sign`, from its first version, and a host holding a key for one operation
  leaves the other null, which the engine answers with the operation's status.
- **The entry**: `int32_t (*unseal)(void *context, const uint8_t *key, size_t
  key_len, const uint8_t *issuer_and_serial, size_t issuer_and_serial_len,
  const uint8_t *subject_key_identifier, size_t subject_key_identifier_len,
  uint8_t *out, size_t out_capacity, size_t *out_len)`, exactly one of the two
  identifiers non-null, as `Recipient::unseal` has them. It answers 0 with the
  unsealed bytes written into `out` — the engine's buffer, 256 bytes, which
  holds `/Adobe.PubSec`'s 24-byte seed and permissions and any payload a
  transport recipient unseals — and 1 for "not mine". `unseal` has no third
  answer, and ruling 11 keeps the C ABI from inventing one, so any other
  return, or a length past the capacity, is read as "not mine"; a host that
  failed keeps its own error and the engine reports `NoMatchingRecipient` when
  no envelope is answered.
- **The rules every callback of the machinery keeps**: called synchronously,
  on the thread that made the call, never after it returns and never from
  another thread; the context is the host's and borrowed for the call, as the
  facade's `&dyn Recipient` is; no unwind crosses — each binding catches its
  language's exceptions on its side; the callback may not call into the engine
  with the same document, which is borrowed for the call; and the unsealed key
  is a secret operand, copied into the engine and zeroised once the file key
  is derived (ruling 20).
- **The door**: `tpdf_document_authenticate_with_recipient(doc, key, out)`
  writes a `TpdfAuthLevel`, and `PubSecError`'s arms are statuses of their own,
  appended.
- **Python** takes a callable `(key, issuer_and_serial, subject_key_identifier)
  → bytes | None`, called with the GIL held since the call is synchronous; an
  exception it raises is answered as "not mine" and raised again once the
  facade's call returns. **JavaScript** takes a function of the same shape,
  `Uint8Array`s in, a `Uint8Array` or `undefined` out, called synchronously.
  **.NET** marshals a delegate (`Marshal.GetFunctionPointerForDelegate`, kept
  alive for the call), **Go** a `cgo.Handle` in the context behind an exported
  trampoline, **Ruby** a `Fiddle::Closure`, and **Java** an upcall stub in an
  arena closed after the call.

### Risks

| Risk | Mitigation |
| --- | --- |
| A list copies a large value — a page's images with their samples | The copy is the value the facade hands back, so no surface holds more than the facade's caller would; it is freed whole, and Python and JavaScript hold it once |
| A payload's reader asked for another arm reads garbage | It answers as an absent field does; the arm numbers are pinned as the statuses are |
| An options struct grows and breaks a caller built against the older header | A record with fewer fields leaves the rest at the facade's defaults |
| A host's recipient fails and the failure reads as "not mine" | That is the facade's own contract for `unseal`; the host keeps its error, and the engine's `NoMatchingRecipient` says no envelope was answered |
| A host calls back into the engine from inside `unseal`, or from another thread | The machinery's rules forbid both, as the streaming vtable's thread-safety rule is stated; each binding's callback runs on the calling thread and is released when the call returns |
| The unsealed key outlives its use | It is a secret operand: copied in, used to derive the file key, and zeroised (ruling 20) |

## The rest of the surface

*For [ROADMAP](../ROADMAP.md) row SU-12.* The facade has some thousands of
public items, and each crosses to seven surfaces: the C ABI, the four
wrappers over it, Python and JavaScript. Nearly all of them have a shape a
rule can carry — numbers, texts, bytes, lists, records, enums, errors, and
objects with calls on them. This section states those rules and the generator
that applies them, so that a shape is written once, as a rule, and not once an
item and a surface. What no rule carries is written by hand and named here.

### Scope

- **Values**: data, which crosses whole in both directions.
- **Live objects**: what has state of its own, or calls that change it.
- **Counted work**, **closures**, **byte sources**, **constants**, and what
  the C ABI carries under another name.
- **Items whose signature names a type the facade does not export.**
- **The generator** (`cargo xtask bindings-project`), its spec, its ledger
  and its checks.
- **Parity scripts** written once for every surface.

### Non-goals

- **A second engine surface.** Nothing here gives a surface an item, a
  default or an order the facade does not have (ruling 11).
- **A foreign generator.** The generator is this repository's own, in
  `xtask`, and what it writes is committed, as the C header is: `cargo build`
  runs nothing outside rustc, and a Go or a C caller needs the files in the
  tree.
- **Replacing what crosses by hand.** The calls written by hand keep their
  names and shapes, and the generator writes beside them.

### The projection is generated

`cargo xtask bindings-project` reads the facade's public items as
`cargo xtask bindings-coverage` does, from their sources, and with each its
signature, its fields or arms, its derives and its doc comment. It gives every
type one of the shapes below, writes each surface's part, and writes nothing a
rule does not decide.

**The spec**, `bindings/projection.spec`, is what a person writes, a word and
what it says to a line:

| Line | What it says |
| --- | --- |
| `area <name>` | an area begins; its files are named so |
| `step <step>` | the step of SU-12 that projects it |
| `cross <item>…` | the items it has: a path, or `T::*` for `T` and all under it |
| `leave <item> <step>` | an item of those that another step projects |
| `script <name>…` | the scripts that call them |
| `name <type> <name>` | the name every surface has a type under, where two of the facade share one or a language has its own of that name |
| `number <type> <read> <make>` | a type that is one number behind calls: the call that reads it and the one that makes one |
| `wraps <type> <read> <make>` | the same of a type that is any other value behind calls: a `Dict`, which is its entries |
| `made <type> <call> <field>…` | the call that makes a struct no other crate can write out, and the field each of its arguments is, where its names are not the fields' own |
| `arms <type> of <type> <arm>=<arm>…` | an enum whose arms no other crate can write out, since each may grow: it is made by its `of` from an arm of the other type, the one of its own name or the one said, and its fields are set in what that hands over |
| `object <type>` | a type that crosses as a live object though all its fields are public, since a copy of one costs what a page's pixels do |
| `shared <type>…` | the live objects a handle has a share of, since another part of the facade has one too |
| `trait <trait> <type>…` | a trait an object of which crosses as a live object, whatever its type, and the types one is made of; `fn` among them is a function of the host's, which the object keeps (*Closures*) |
| `function <trait>` | a trait whose one call a function of the host's answers while the call that takes it runs: an argument of it is that function, and the trait is no item of its own |
| `methods <trait> <type>` | a trait whose calls are the type's own on every surface: `FromHtml` is what a `DocumentBuilder` is made by |
| `from <type> <type>…` | what is made into a type wherever the facade takes either: each has a call that hands it out as one (`as_block`), and `text` among them is a call of the type that takes a text (`Block::of`) |
| `generic <item> <parameter>=<type>… [<name>]` | a generic type or call with a type for each parameter, and the name of an instance that is not the first: `ImageOrientation::shown` of whole numbers and, as `shown_size`, of others |
| `interns <type>…` | the live objects that have a table of names of their own |
| `table <call> <argument>=<argument>` | an argument whose names are those of another of the call's objects than the one its answer is written with |
| `carried <type> <surface>=<name>…` | a live object a surface has by hand, by what it calls it there; `all` stands for every surface, and a name left out is the type's own |

A `name` is asked for where a type is called what C# or Java has within reach
of every file — the namespaces a new .NET project has a `using` of, and
`java.lang` — since a host that names its own would no longer compile:
`Object` is `PdfObject` on every surface, `Path` is `PdfPath` and `TextWriter`
`PdfTextWriter`. The class of a module's functions, which no spec names, is
`Module` after the module there, and where a type or a function in it has its
name (`MathModule`, `ImposeModule`, since no class of C# has a member of its own
name).

It states nothing the sources say. An item the spec leaves to a rule that
cannot carry it stops the generator with the item's name and the part of its
signature no rule has.

**What is written by hand stays.** The generator reads each surface's own
files too and keeps out of their way. An enum that carries nothing and stands
in the header with the facade's arms (`AuthLevel`, `PageBoundary`) is that one
enum on every surface that has it, under the header's numbers. Any other type
whose name a surface has already is `Value` after its own there (`DateValue`
in Go, `TpdfDateValue` in C), and a call whose name is taken is `_value` after
its own (`tpdf_editor_set_info_value`), so nothing a host calls today changes
its meaning. In .NET one that is asked of a value and takes nothing is `Get`
before its own instead (`ButtonFace.GetCaption()`), where a property or an arm
has the name, and in Go a function is where a type has it
(`GetAnnotationText`). A name every type of a language has by itself is taken as
well: `Trigger::name` is `nameValue()` in Java, whose enums have a `name()`. The
enumeration of a type's arms in C is `Kind` after the type, and `Arm` where the
header has that one by hand (`TpdfFieldValueArm`).

**A macro of the engine's is read as what it writes.** The generator and the
coverage check replace each use of a crate's own `macro_rules!` that has
something `pub` in it with the text it stands for, in memory, and read that: a
method made for several types at once is an item of each. A type is told from
another of its name by where the path of its `impl` block leads, through the
crate's own `use`s and globs.

**The ledger**, `bindings/projection.ledger`, is what must not move: the
number of every type, of every arm and of every status, and the place of every
field in its record. The generator appends to it and never renumbers, so a facade enum that
gains an arm in its middle, or a struct that sorts its fields anew, changes no
number a caller was compiled against. An arm or a field that leaves the facade
leaves its number unused.

**What it writes** is committed, begins by saying that it is generated, and
stands in files of its own beside those written by hand:

| Surface | Files |
| --- | --- |
| values | `crates/tinker-pdf-values/src/projected/`, a module an area: each type taken apart and put together |
| C ABI | `crates/tinker-pdf-ffi/src/projected/`, from which cbindgen writes `tinker_pdf.h`, and `include/tinker_pdf_values.h`, the typed readers |
| .NET | `bindings/dotnet/Projected/` |
| Go | `bindings/go/projected_<area>.go` |
| Java | `bindings/java/src/…/tinkerpdf/`, a file a public type |
| Ruby | `bindings/ruby/lib/tinker_pdf/` |
| Python | `bindings/python/src/projected/` |
| JavaScript | `bindings/js/src/projected/` |

**Its checks.** `cargo xtask check` generates everything again in memory and
fails on a file that differs, and `bindings-coverage` reads what is committed,
as it reads what is written by hand: it takes nothing from the generator, so
an item the generator lost is an item a surface lacks.

### Values

A facade type is a **value** when it is data and nothing else: an enum, or a
struct whose fields are all public. A value crosses whole, as a copy, once: no
call is made for a field, nothing is borrowed from a document, and a list of a
thousand records is one crossing. A type that is one value behind calls — a
number, as `Permissions` and the flag sets are, or what it is made of, as a
`Dict` is its entries — is a record of that value, which the spec says how to
read and to make.

**A value is a tree of nodes**: nothing, a boolean, a signed or an unsigned
64-bit integer, a double, text, bytes, a list, an arm of an enum, a record, or
a live object. The last three say which type they are, by its number in the
ledger. The rules are the facade's own types, one by one:

| In the facade | Crosses as |
| --- | --- |
| `bool`, an integer, a float | a boolean, an integer of its sign, a double |
| `char` | its code point, unsigned |
| `String`, `&str`; `Vec<u8>`, `&[u8]`, an array of bytes | text; bytes |
| `Name` (7.3.5) | its bytes: a name's number is its own document's, whose table the call takes from the first live object of its own that has one, and makes for itself where none does; an argument of another document's names is made by that one's table |
| `Option<T>` | nothing, or `T` |
| `Vec<T>`, a slice, an array, an iterator, a set | a list, in the facade's order |
| a tuple, a `Range` | a list of its parts |
| a map | a list of pairs, in the facade's order |
| `Duration` | nanoseconds, unsigned |
| an enum none of whose arms carries anything | an arm: its type's number and its own |
| an enum with payloads | a record: its type's number, its arm's and that arm's fields |
| a struct | a record: its type's number, arm 0 and its fields, in the ledger's order |
| a type that is one value behind calls | a record whose one field, `value`, is that value |
| a generic type | each instance the spec says, a type of its own |
| `Box`, `Arc`, `Cow`, a reference | what it holds |
| a live object | the object, which the host takes out of the value and then owns |

**A record grows at its end.** One with fewer fields than the engine knows
leaves the rest at the facade's defaults, and one with more is refused, so a
field the facade gains breaks no caller built before it.

**On the C ABI** a value is a `TpdfValue`: `tpdf_value_kind`,
`tpdf_value_type`, `tpdf_value_arm`, `tpdf_value_count`, `tpdf_value_at` and
one call a kind of node read it, `tpdf_value_new_*`, `tpdf_value_push` and
`tpdf_value_set` build one, and `tpdf_value_free` releases it whole. What is read out of it — an entry, a text
with its length, bytes with theirs — is borrowed until then. Each type has a C
type of its own that is a value under its name (`TpdfRect`), so a declaration
says what it takes and gives, and `tinker_pdf_values.h` reads and builds each
by inline functions: `tpdf_rect_x0(rect)`, `tpdf_clause_kind(clause)`, a field
of another arm answering as an absent one does. They are not exports, so a
field costs the library nothing. One whose name an export has, or another of
them, is `_value` after its own: what reads a field gives way to what makes and
sets a value (`tpdf_renamed_new_value` reads a `new`), and a type to those of
lower numbers.

**A text by itself** ends in a null byte, so a C program reads it as any other,
and one may stand inside it all the same: what a call hands over has its length
written beside it (`out_len`, which may be null), and the wrappers read it by
that. A text a call takes has no length, so a wrapper refuses one that holds a
null character, by the name of its argument, where the call would read less than
was handed to it.

**In one block.** `tpdf_value_encode` hands a value over as one buffer, and
`tpdf_value_decode` makes one of such a buffer, which is how the four wrappers
move values: one crossing each way, whatever is in them. A block is one node,
its tag a byte and every number after it little-endian:

| Tag | Node | After the tag |
| ---: | --- | --- |
| 0 | nothing | |
| 1, 2 | false, true | |
| 3, 4 | a signed, an unsigned integer | 8 bytes |
| 5 | a double | 8 bytes, IEEE 754 |
| 6, 7 | text in UTF-8, bytes | its length, 8 bytes; what it says |
| 8 | a list | its length, 8 bytes; its nodes |
| 9 | an arm | its type and its own number, 2 bytes each |
| 10 | a record | its type, its arm and how many fields, 2 bytes each; the fields |
| 11 | a live object | its place among the value's objects, 4 bytes |

A block is decoded as untrusted bytes are (ruling 1): a length past its end, a
tag not in the table, text that is not UTF-8, or nodes nested deeper than
`MAX_VALUE_DEPTH` are `BadArgument` with where.

**In letters.** Python, JavaScript and Ruby have no declaration that says what
stands in a field, so each asks a table: `crates/tinker-pdf-values` has every
type with its fields, and each field's kind in letters, which the generated
code of all three hands its calls as well:

| Letters | Kind |
| --- | --- |
| `n`, `b` | nothing, a boolean |
| `i8` to `i64`, `u8` to `u64` | an integer of that width |
| `z` | a size: unsigned, a plain number where a language tells it from a wide one |
| `r`, `c`, `t`, `y` | a double, a character, text, bytes |
| `?` before a kind | that, or nothing |
| `[` before a kind | a list of it |
| kinds in `(` and `)` | a tuple |
| `=` before two kinds | a result: the one that went right and the one that did not |
| `#`, a number, `;` | the type of that number |

**On each surface** a value is the language's own data, made at the call:

| Surface | A struct | An enum with payloads | An enum without |
| --- | --- | --- | --- |
| .NET | a `sealed record` | an `abstract record`, a sealed one an arm inside it | an `enum` |
| Go | a struct | an interface, a struct an arm | an integer type and its constants |
| Java | a `record` | a `sealed interface`, a record an arm inside it | an `enum` |
| Ruby | a `Struct` with keywords | a module, a `Struct` an arm inside it | a module of constants |
| Python | a class of read-only attributes, compared and shown by them | the same, with `kind` | the arm's name, in snake case, which a class of the enum's name has as a constant |
| JavaScript | an object, with a TypeScript interface | the same, with `kind` | the arm's name, in snake case |

Where an arm has a field called `kind` itself, that field is `kind_value` in
Python and `kindValue` in JavaScript, and a field called as what Ruby asks of
every object (`class`) is `_value` after its own there.

**A value that lends what is lent itself** — `PieceText`, whose glyphs are a
slice of glyphs whose texts are slices — has nothing in the block to lend the
inner list out of. `crates/tinker-pdf-values` makes such a value as an owner of
its parts (`tinker_pdf_values::lend::PieceText`), which the generator writes
beside it, and the call lends the value out of that. No host sees the two apart.

**A method of a value** is a call on it: the wrapper hands the value over with
the call and takes the answer back, and nothing is kept between. A method that
changes one (`Annotation::move_by`) hands back the value it became, beside its
answer.

### Values a host builds

A value built by the host — a `Rect`, a `Dict`, a `SearchOptions` — is made of
the language's own data and **copied by the call that takes it**, so the host
frees or drops its own whenever it likes.

- **A struct with every field public** is made of all of them; one the facade
  has a default for starts there: `tpdf_<type>_default` on the C ABI,
  `SearchOptions.Default` in .NET, `DefaultSearchOptions()` in Go,
  `SearchOptions.defaults()` in Java, `SearchOptions.default` in Ruby, keyword
  arguments left out in Python, and fields left out of the object in
  JavaScript. The defaults are the facade's, asked for at the call; no surface
  has a copy of them.
- **A struct the facade marks `#[non_exhaustive]` without a default** is made
  of all its fields as any other: the facade's own constructor is called with
  those it takes, by their names or as the spec says, and the rest are set
  after. One its constructor refuses is refused where it stands. A host begins
  with what a call of the facade's hands it (`Annotation::square`) and changes
  that: by `with` in .NET, by its fields in Go and Ruby, `withContents(…)` in
  Java, `_replace(contents=…)` in Python, `{ ...square, contents }` in
  JavaScript, and `tpdf_annotation_set_contents` on the C ABI.
- **An enum** is made of an arm and that arm's fields; one the facade has a
  default of is that where nothing is said (`tinker_pdf.FontInstance()`,
  `{}` in JavaScript, `FontInstance.defaults()` in Java).
- **Text the facade has for ever** — a `&'static str` field, the name of a
  rule — is kept when a host hands one back, once however often it comes and
  up to a cap far above every name the facade has.
- **A mistake is refused before the facade is called**: a value of another
  shape than the type is `BadArgument`, naming the argument, the field and
  what stands there.
- **A list of lists the facade borrows** (`DeviceNAttributes`) is no value a
  host's copy can be lent as, so the call that takes one has a sibling that
  takes the list itself (`add_device_n_color_space_with`), which the facade
  grows first.

### Live objects

What is not data is a **live object**: a struct with private fields, whose
calls read or change what it holds (`TextIndex`, `Merge`, `GraftMap`,
`ScriptScope`, `CosDocument`). It crosses as a handle, as the document, the
editor and the builder do.

- **The host owns it and frees it**, by `tpdf_<type>_free` on the C ABI, which
  accepts null; by `Dispose`, `Close` or `close` in a wrapper, whose garbage
  collector frees one that was forgotten; by dropping it in Python; by `free()`
  in JavaScript. It may be freed on any thread: a type that could not be is
  one the C crate does not compile with.
- **A call that changes it** takes the handle as one that is written, and no
  two threads may make such a call at once, nor one beside any other call on
  the same handle: the host keeps them apart, as it keeps two writers of one
  of its own objects apart. A call that reads may be made from any thread.
- **A call that consumes it** (`Merge::finish`) leaves the handle spent: a
  later call on it is `SpentHandle`, naming the call that spent it, and it is
  freed as any other. Where the facade can clone the type, a consuming call
  takes a clone, so a chain of `with_…` calls leaves each handle as it was.
- **Its public fields**, where it has any, are calls that hand back values.
- **What it hands back is a copy or an object of its own**, never a pointer
  into it, so no order of freeing is wrong.
- **A reader that borrows the bytes it reads** crosses by the call that hands
  them to it for good (`PictureFile::read_owned`), so a host lets go of its own
  at once.
- **What is data and costs a page's pixels to copy** (`Bitmap`) crosses as one
  all the same, and its fields as calls.

- **One the facade has a default of** and no call without arguments that makes
  it is made by `tpdf_<type>_default`, and by `Default`, `defaults()` or
  `default` in a wrapper.
- **A value may hold one.** On the C ABI `tpdf_<type>_take` takes the object at
  a place out of a value, once, and `tpdf_<type>_value` makes a value of one,
  which copies it where the facade can and otherwise uses the handle up: a
  `Filled` that is handed back to `form_batch::join` has its editor for good, and
  the editor's own handle, class or object says from then on that it was
  consumed, whichever half of the surface is asked. `tpdf_value_copy` is another
  value of the same data with a copy of each object, or null where one has none.
  A block has only their places, so `tpdf_value_decode` is handed the objects
  beside it and takes each. A wrapper owns every object of what it reads.

**An iterator is a live object with a call `next`**, which hands out the next
thing, or nothing when it is over. A wrapper whose language has a loop for one
gives it that loop: `IEnumerable` in .NET, `Iterable` in Java, `each` and
`Enumerable` in Ruby, `__iter__` and `__next__` in Python.

**A page is a live object as any other.** `Page` holds a share of its document
in Rust, so `tpdf_document_page` hands a `TpdfPage` over that outlives the
document's handle, null past the end, and `tpdf_document_pages` a list of
them.

**What several have, a handle has a share of.** `Document::shared_cos` hands a
`CosDocument` over that outlives the document's handle, and
`CosDocument::open`, `open_appended`, `reopen`, `at_revision`,
`DocumentEditor::shared_document`, `view` and `GraftMap::shared_source` hand
back the same type: a share where the facade answers with one, and one of its
own where it answers with the object. A door that lends one (`Document::cos`,
`DocumentEditor::document`, `GraftMap::source`) crosses as the one that shares
it. No call changes what is shared through a handle, and a value that holds a
share is one the engine hands over and no host makes.

**An object of a trait is a live object by itself.** A `ByteSource` or a
`FontProvider` is a handle to any object with that trait: each type the spec
names has a call that hands it over as one (`tpdf_counting_source_as_byte_source`),
sharing what it shares and cloning what it does not, and a host's own is made
by the call its surface has for it (*Byte sources*).

**Python lets go of the interpreter's lock** for every call but one on a value
alone. The engine may ask a source Python implements on any thread, and one
thread that kept the lock while it waited for another's read of the same
object would wait for ever.

**`CancelToken`** is the one handle another thread may use while a call holds
it: a render keeps a share of it, `tpdf_cancel_token_cancel` may be called
from anywhere at any time, and it may be freed while the render still runs.

### Errors

An error the facade returns crosses three ways at once:

- **as a status**: each arm of each error type has a `TpdfStatus` of its own,
  appended by the ledger, so a caller can branch on it. The generator writes
  them into the enum itself, between two marks in the file that has it, on the
  C ABI and in each wrapper;
- **as its sentence**, by `tpdf_last_error_message`;
- **as a value**, by `tpdf_last_error_value`: the facade's error whole, with
  what its arm carries.

A wrapper throws its one exception with all three, the value typed; Go
returns its `Error`; Python raises and JavaScript throws with the value as the
exception's `error`. An `Err` that is a value of its own, inside a list, stays
in the list as a record: arm 0 what went right, arm 1 what did not.

### Counted work

`Stats` is a value, so it grows as every record does: a caller reads the
counters it knows. A counted sibling (`Document::page_counted`) is a call of
its own beside the door it counts, handing back what the door does and the
`Stats`. The doors that share one tally between them take a `Work`, a live
object the host makes, hands to each, and reads as `Stats` at the end.

### Closures

A closure a call takes is a **function of the host's**, which the call calls
before it returns and never after. A trait with one call is a function too, where
the spec says so: a `Dictionary` that a check of spelling asks for each word.

- **On the C ABI** it is two parameters, a function and a context the engine
  hands back to it: `TpdfValue *(*each)(void *ctx, const TpdfValue *args)`.
  `args` is a list of what the facade calls it with, lent for that call; what
  it hands back is a value it made, which the engine frees, or null for
  nothing. **In a wrapper** it is the language's own function — a delegate, a
  func, an interface of one method, a callable, in Ruby a proc or, for the last
  a call takes, its block — and what it is called with is as any answer is.
- **It is called where the facade calls it**: in the facade's order on the
  calling thread, and one the facade shares between its workers (`walk_pages`'
  `work`) on the threads `Parallelism` names, several at once, under
  `TpdfSourceVtable`'s thread rule. In Python it holds the interpreter's lock,
  so it gains nothing from a second worker; JavaScript has one thread; and the
  engine may call Ruby on the calling thread alone, so there such a call is
  made with `Parallelism::Serial`.
- **Nothing it throws crosses the engine.** The first is kept, the function is
  not called again, and the call throws it when it is over. An answer of
  another kind than the facade takes is `BadArgument`, naming the function.
- **Where the facade takes an answer of any type** it is the one the spec's
  `generic` gives: 64 bits of `walk_pages`' work, a host's own key of what it
  made.
- **It may make any call that reads**, on what it is handed and on the object
  the call is on, and none that changes them.

**A function the engine keeps** answers after the call returns: for the files a
document names, `ResourceProvider::of`, and for a face where none of a
document's draws a character, `StandIns::of`. Each makes a live object of the
trait, that any call which takes one takes.

- **On the C ABI** it is three parameters: the function, its context and a `free`
  for that, which may be null. `free` is called once with the context, when
  nothing that was handed the object is left, on whatever thread lets go last;
  a call that is refused lets go of it as well, so a host never has to. In a
  wrapper there is nothing to do: the language's own function stays reachable
  until then.
- **It may be called from any thread until it is let go of**, under
  `TpdfSourceVtable`'s thread rule. Python's is asked under the interpreter's
  lock, and Ruby's on the thread that called the engine, since every call that
  asks for a resource or a face asks on its own; a document that Ruby opened with
  one is read on the threads Ruby calls it from.
- **What it throws reaches no caller**: no call is there to throw it. It has
  answered nothing, as one that has no such file has, and the language shows it
  where it shows what nobody catches: `sys.unraisablehook` in Python,
  `console.error` in JavaScript.

A closure that is not called for what it answers has a pair or a sibling
instead, which the facade grows first where it has none:

- **`DocumentBuilder::add_page`** is `begin_page` and `push_page`.
- **`DocumentEditor::transaction`** is `checkpoint` and `restore`, with each
  language's sugar over them.
- **`DocumentEditor::update_catalog`** is `catalog` and `set_catalog`, the
  catalog read and written back.
- **`DocumentEditor::operation`** is `begin_operation`, whose answer is ended by
  its `end` or as it is let go of, and **`if_arrived`** is `begin_attempt` and
  `end_attempt`, which answers with the range that was missing.
- **`PageBuilder::optional`** is `begin_optional` and `end_optional`,
  **`with_associated_files`** `begin_associated_files` and
  `end_associated_files`, and **`tagged`**, `tagged_keyed` and `tagged_with` are
  `open_tag` and `close_tag`.
- **A `Merge`**, which borrows its editor from its first document to its last, is
  `merge_documents` over a list of them.
- **A `ContentFilter`** hands its operations over by reference, and its edits are
  calls on what it is lent: `filter_parts` calls a function with each operation as
  a value and takes its edits back as a list, for every page and stream it is given.
- **A `TableStream`** borrows its builder for as long as its rows come:
  `HeldTableStream` has it, and gives it back.
- **`LaidHtml::elements`** is `placed`, the elements as a list; and a **`Sender`**,
  whose reader is a closure in a struct, is `submission_by`, which takes what it
  has as arguments.
- **`DocumentBuilder::add_content_text`** is `add_content_text_with`, which
  takes the files a text names beside it, a list of names and bytes, in place
  of a closure that fetches them.

### Byte sources

A `ByteSource` is a handle an open takes in place of a vtable. The facade's
own sources hand one over — a `SliceSource` of bytes, a `CountingSource` and a
`ShreddedSource` of another source — and so does a host's, so each wraps any
other. A `CountingSource` is read while its document lives: the handle and the
document share it.

A host's own is `tpdf_byte_source_new` of a `TpdfSourceVtable`, whose `free` is
called once, with the last document and the last source over it, or by the call
that refuses it. .NET, Go and Java make one of an interface the host
implements, under the vtable's thread rule, and Python of an object with a
length and a `read`, asked under the interpreter's lock and so one at a time;
JavaScript, which has one thread and cannot wait on it, makes one of the ranges
a host has fed. One Ruby implements is refused by its row.

### Constants

A constant is a C function without arguments that hands it back: a number as
its result, a text or bytes as a pointer that is never freed and a length. It
is a constant in .NET, Go, Java and Ruby, read from that function, and an
attribute of the module in Python and JavaScript.

A type's own constant — a flag of `CharFlags`, a preset of `Coverage` — is a
call of the type without arguments, on every surface.

### Carried under another name

What the C ABI carries by hand under a name of its own keeps it, and the
**Projections** table of [bindings](../features/bindings.md) names it: an enum
that is an `int` field of a struct (`StateMask`, `MaskKind`, `DeviceSpace`),
the `TPDF_SCRIPT_*` bits (`ScriptPolicy`), whose number is `ScriptPolicy::bits`.
The projected half has each as the value it is, under a name of its own.

### Types the facade does not export

An item whose signature names a type the facade does not export makes the
facade export the type first (ruling 11), unless the item is **plumbing**:
public only so that one engine crate can serve another, or taking state that
no caller of the facade can build. Plumbing is `#[doc(hidden)]`, as
`DocumentEditor::record_copy` is, and is no item.

| Area | Exported for a caller | Hidden as plumbing |
| --- | --- | --- |
| the object model | `Reopened`, which `CosDocument::reopen` hands back; `CosOpenError`, which an open of one answers with; `EncryptParams` and its `CryptFilterParams`, which `CosDocument::encrypt_params` does; `FilterError` and its `Capability`, which a `CosError` carries; `StreamData`, which `DocumentEditor::put_stream` takes | `CosDocument::set_decryptor`, `set_decryptor_with_key` and `file_key`, whose key is a secret operand (ruling 20); `filter_chain`, `names_table` and `prefix`, the decoder's and the writer's; `charge_objects_to` and `objects_charged`, the cache's; `warn`, `warn_object` and `warn_once`, which write into the warnings a document hands back; `stream_decoded_noting`, `stream_image_input_noting` and `stream_decoded_unrecorded`, which leave out of them what another reader has noted |
| annotations and forms | `TurnedBox`, how an annotation's look stands turned, which `DocumentEditor::add_annotation_stated` takes | `DocumentEditor::add_drawn` and `set_annotation_drawing`, which take a picture as the engine's own readers have it, and `annotate::set_appearance` is them of a page; `FieldLook::of`, `ButtonFace::of` and `TurnedBox::can_stand`, which read of any of the engine's readers, and an editor's and a document's own calls are they |
| colour glyphs and shaping | `ColourProgram`, `ColourText` and `WrittenTexts` of `write_texts`, and the refusals and warnings a colour face carries | `ColourFace`, `shaping::Run`, `write_run`, `place` and their like, which take a face as the font crate reads it and glyphs as the shaper leaves them; `write_texts` is they of a face's bytes and a text |
| counted work | `Work`, the tally of `CosDocument::open_counted`, `reopen_counted`, `get_counted`, `stream_decoded_counted` and `stream_image_input_counted`, and of `DocumentEditor::work`, `save_counted`, `stream_bytes_counted` and `view_counted`; it is read as `Stats` by `Work::stats` | the calls by which the engine counts into one: `Work::add`, `decoded`, `png_held` and their like |

Three kinds of item are public in Rust and have nothing to be anywhere else.
They are **refused by name** in [bindings](../features/bindings.md), not
hidden, since a Rust caller uses them:

- **a name's number**: `CosDocument::intern` and `name_bytes`,
  `DocumentEditor::intern`, `Name::id` and `Name::is_preinterned`, since a
  name crosses as its bytes;
- **a place to change a value in**: `Dict::values_mut`,
  `Annotation::quads_mut` and its like, `TextPage::blocks_mut`, since
  a host sets a field and hands the value back;
- **a size asked for in advance**: `Dict::with_capacity`.

### The converters' parts

`epub`, `xps` and `cbz` read a package and make a document of it. **What a
caller can ask of a file crosses, and so does what a conversion reports; the
stages between them are plumbing**: they take the stylesheets, the layout
engine's boxes or a builder in the middle of a page, and are public only so
that the engine's own tests can hold them. A module of such stages is hidden
whole.

**A reader that borrows its file is a live object that holds it.** An archive,
an `Ocf` and a `Package` read their entries out of the bytes they were opened
on. Each reader takes bytes that are lent to it or that are handed over to be
its own (`Cow`), and a host's are always the second, so a host lets go of its
own at once. A reader over bytes of its own hands a copy of an entry back where
one over lent bytes lends it. One taken by another — an `Ocf` made of an
archive — is a clone of it, as whatever a call uses up is.

**What a limit is of has its own name.** `epub::Limits`, `xps::Limits` and
`cbz::Limits` hold those of the readers under them, which the facade exports as
`XmlLimits`, `CssLimits`, `BoxLayoutLimits`, `SvgLimits` and the four archives'.

| Module | Crosses | Hidden as plumbing |
| --- | --- | --- |
| the report | live objects: `ArchiveReport`, which `Document::archive` hands out, and `ComicInfo`, each with its calls. Values: `ArchiveWarning` with its payloads — `ComicInfoDefect`, `XpsPageDefect`, `XpsElementDefect`, `epub::SpineDefect`, `epub::BookOptionDefect`, `cbz::ZipWarning`, `InflateWarning`, `RarWarning`, `SevenZipWarning`, `TarWarning` — `PageOrigin` with its `PageDefect`, `Container`, `Dialect` with its calls, `epub::BookCost`, `epub::BookLayout` with `sanitised`. Errors: `ArchiveRefusal`. Exported for it: `SvgReadWarning`, `SvgReadRefusal`, `BoxLayoutWarning` and `XmlWarning`, which the warnings carry | |
| `epub` | the call `route` with its `Routing`, and `synthesise`; `Limits`, a value the host builds; its constants | |
| `epub::ocf` | a live object: `Ocf`, with its calls. Values: `Item`, `Rootfile`, `RootfileRef`, `Encryption` with its entries, `Obfuscated`, `Obfuscation`, `Reserved`, `MimetypeDefect`, `PathDefect`, `OcfWarning`. The calls `is_container`, `parse_container`, `parse_encryption` and `resolve_reference`; its constants | `classify`, which takes the archive's own entry |
| `epub::package` | a live object: `Package`, which `parse` makes, with its calls. Values: `Item`, `SpineItem`, `Property`, `RenditionLayout`, `CoreMediaType`, `PackageVersion`, each with its calls, `PackageDefect`, `FallbackDefect`; its constants | |
| `epub::nav` | values: `NavEntry`, nested as it is. The calls `from_navigation_document` and `from_ncx`; its constants | |
| `epub::obfuscation` | the calls `adobe_key`, `idpf_key` and `deobfuscate`; errors: `KeyDefect`; its constants | |
| `epub::xhtml` | values: `Dom`, its nodes in document order and each child by its place, with its calls, `Node` and `Child`, `Viewport`, `MarkupDefect`. The calls `read` and `read_markup_or_html`; its constant | `from_html`, which takes the HTML parser's own document |
| `epub::read`, `epub::svg` | | whole: styling a document, making its boxes, fetching what it names, and drawing the SVG in it |
| `epub::typeface` | values: `FaceDefect` with `describe`, `WoffError`, `InstanceError`, which a report's warnings carry, the last with a `VariationError` or a `Cff2Error` | the rest: `load`, `FaceSet`, `EmbeddedFace` |
| `epub::paint` | | whole: choosing a face a character, splitting runs and painting a page |
| `xps` | the calls `route` with its `Routing`, `dialect_of` and `fixed_representation_dialect`; `Limits`, a value the host builds; its constants | |
| `xps::opc` | live objects: `Package`, `ContentTypes` and `PartName`, which its own calls make, with their calls. Values: `Item`, `Relationship`, `PackageDefect`, `PackageProblem`. The calls `parse_relationships` and `resolve_reference`; its constants | |
| `xps::markup`, `xps::geometry` | | whole: reading a page's markup and its paths under the page's budget |
| `xps::font` | the calls `font_uri`, `obfuscation_key` and `deobfuscate`; its constant | `Font` and `Fonts` |
| `xps::brush`, `xps::glyphs`, `xps::profiles`, `xps::resources`, `xps::paint` | | whole: a page's paints, its runs, its colour profiles, its dictionaries and the painter |
| `cbz` | live objects: `ZipArchive`, `RarArchive`, `SevenZipArchive` and `TarArchive`, which `open_archive`, `open_rar`, `open_sevenz` and `open_tar` make. Values: their entries, `ImageFormat`, `ImageDefect`, `ZipMethodFeature` with `method`; `Limits`, `ZipLimits`, `RarLimits`, `SevenZipLimits` and `TarLimits`, which the host builds. Errors: `ZipEntryError`, `RarError`, `RarEntryError`, `SevenZipError`, `SevenZipEntryError`, `TarError`, `TarEntryError`. The calls `container`, `image_format`, `read_entry`, `pages_from_archive`, `pages_from_rar`, `pages_from_sevenz`, `pages_from_tar`, `synthesise`; its constants and those of `zip_limits`, `rar_limits`, `sevenz_limits` and `tar_limits` | |
| `cbz::comic_info` | the calls `is_comic_info` and `parse` | |

### JavaScript's profile

The projected items of the JavaScript binding stand behind the feature
`whole-surface`, off by default, a build profile of its own with a footprint
of its own (ruling 19). wasm-bindgen exports what is compiled in, so every
item in the default module would bring the code behind it along, the
validators, the converters and the 3D reader among them, and the default
profile is the one whose size the release gates. A host that wants the rest of
the facade builds or loads that profile. Python and the C ABI have no such
gate and carry everything.

### Parity scripts

A parity script is written once, in `bindings/parity/<name>.parity`, and the
generator makes a program of it on every surface, the facade's own example
among them. A script opens committed fixtures, makes calls and writes down
what they answer, in the facade's own names, a statement to a line:

```text
let page = Rect { x0: 0, y0: 0, x1: 595.25, y1: 842 }
show page.width()
with both = page.intersect(Rect { x0: 500, y0: 800, x1: 700, y1: 900 }) {
    show both
}
let doc = open(@testdata/form-fields.pdf)
each found in doc.pages() {
    show found.media_box()
}
let locked = open(@testdata/encrypted-aes256.pdf)
fails locked.readable()
tour locked
every Defect Tier
```

`let` names a value, `show` writes one down, `do` makes a call for what it
does, `fails` writes down the sentence and the error of a call that is
refused and `try` that or the answer, `each` runs its block for every entry of
a list and `with` where an optional is there. `every T` makes one `T` an arm,
or two where it is a struct, no two of whose fields hold the same, and shows
each with what every call on it answers; `every(T)` is that list. `tour x`
makes every call on a live object that leaves it there, but those named after
`but`. Both make the calls of the script's own area, with arguments made the
same way and the script's own live objects. `rest` is a tour of each live object
the script has, an `every` of each type of the area and a call of each function
of it that nothing above it calls, so that a script says by itself only what
its area is for. `shown`, where a call takes a function, is one that writes
down what it is called with, a line a value, and `shown(x)` one that answers
with `x`, whether the call or the engine keeps it. `x!` is what an optional `x` holds, `x[1]` a part of a tuple or an
entry of a list, `@` a file of the repository as its bytes, `none`
what is absent, and `..` in a struct the facade's default of the fields left
out, or `..x` those of `x`, a copy of which each program changes in its own
language's way. A number takes the kind of the place it stands in. Nothing is called what
something still seen is called, since C# and Java have no two of one name.

- **One text form.** What `show` writes is the same in every language, every
  byte of it said here: nothing is `none`, a boolean `true` or `false`, an
  integer its decimal digits, a double an `r` and the sixteen hexadecimal
  digits of its bits, or `nan`, whose bits no two languages keep alike; text
  is in quotes, each byte outside `0x20` to `0x7E`, a quote and a backslash as
  `\x` and two digits; bytes are `<length:hash>`, the hash the 64 bits of
  FNV-1a; a list is `[a, b]`, an arm of an enum its type's and its own number,
  `7.2`, a record those and its fields, `7.2{a, b}`, and a live object
  `object` and its type's number.
- **The facade's leg is the answer.** What it writes down is recorded in
  `<name>.txt` beside the script (`cargo xtask bindings-parity --record`), a
  long line by its beginning, its length and its hash, and `cargo xtask
  bindings-parity` holds each surface to that text and names the first line in
  which one differs, and where in it. A text says what a hash cannot: which
  answer moved.
- **The C ABI's leg** is a C program over the two headers, compiled as C99
  with every warning an error, so the header a host compiles against is what
  is held.
- **Every item is called.** The generator fails on an item of an area that no
  script of that area calls or shows, so a step's scripts are the tests its
  row asks for of each surface.
- **What every surface has by hand is given**: each program's harness opens a
  document (`open`, `unlock`), edits it (`edit`, `saved`) and builds one
  (`build`, `begin`, `push`, `finish`) in its own surface's words.

### Risks

| Risk | Mitigation |
| --- | --- |
| A generated mistake is made seven times over | One script a step runs on every surface against the facade's own answer, and an item that no script calls stops the generator |
| A renumbered enum or a moved field breaks a caller built before | The ledger appends and never renumbers, and the check generates again and compares |
| The generated files are edited by hand | Each says that it is generated, and `cargo xtask check` fails on one that differs from what the generator writes |
| A block handed in by a host is malformed | It is decoded as untrusted bytes are: every length held to what is there, the depth capped, a mistake named with its place |
| The engine lets go of a host's function on a thread its language does not know | What lets go of one is the C ABI's `free`, which a language that may not be called there gives as `tpdf_host_let_go`: a number it looks at later, on a thread of its own |
| A garbage collector frees a handle on another thread | A type that cannot move to another thread does not compile as a live object |
| A value of a large document is copied | It is the copy the facade's caller would hold, made once: a list of records is one block, not a call a field |
| The default JavaScript module outgrows its gate | Projected items are in a profile of their own |
| The generator hides a shape no rule fits | It stops at such an item and names it; the item is given to the spec, by hand, or refused by name |

## Which steps follow

Each applies the rules above to its area, and its owed rows leave
`features/bindings.md` when it lands. A step's scripts are its tests: each
prints its recorded hash on every surface in `cargo xtask bindings-parity`.

| Step | What it projects | The rules it applies | Its scripts |
| --- | --- | --- | --- |
| SU-12.5 | associated files and their readers, page output intents, links | values; values a host builds | by its row |
| SU-12.6 | the reporting finish and the archival builder | values; errors (`ArchivalRefusal`); closures (the streamed document's sink) | by its row |
| SU-12.12 | stamping, form XObjects, `Page::images` | values (the samples as bytes); live objects (`Stamps`, `Artwork`) | by its row |
| SU-12.13 | tagged writing's tables, namespaces and identifiers | values a host builds | by its row |
| SU-12.14 | a signature's `/Contents`, `/M`, `/ContactInfo`, `/Filter`, warnings and `modifications` | borrowed data; warnings; values | by its row |
| SU-12.15 | timestamps and validation data | values (`TimestampVerdict`); warnings; a callback on SG-09.4's machinery | by its row |
| SU-12.16 | public-key opening and sealing | the recipient callback | by its row |
| SU-12.19 | `to_svg`, `display_list`, recoding | retained objects; warnings; values a host builds | by its row |
| SU-12.20 | PDF/A, PDF/UA and PDF/X verdicts | values with arms | by its row |
| SU-12.21 | redaction and search | values; live objects (`TextIndex`, `DocumentSearch`) | by its row |
| SU-12.23 | `render_form`, `render_annotation`, the layer listing, the subset report | errors; values | by its row |
