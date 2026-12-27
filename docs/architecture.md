# Architecture

tinker-pdf is a from-scratch, pure-Rust document engine: a workspace of
crates in which every byte of logic is this repository's own — the inflate,
the image codecs, the crypto, the font parsers, the rasterizer, the XML
parser, the CSS engine, the layout engine, and the transcendental math they
all share. No engine crate's library contains `unsafe` code, and
`cargo-deny` denies by name the crates that would implement any of it.

## Locked decisions

These are given; this document states each boundary, not the argument.

- **License:** MIT OR Apache-2.0, dual.
- **Everything hand-rolled.** All document logic and all primitives are
  ours. The only exemption is dev/build/binding tooling that never ships in
  a user's artifact and never touches document bytes at runtime: `proptest`,
  `criterion`, `cargo-fuzz`, `PyO3`, `wasm-bindgen`, `maturin`, `csbindgen`,
  and cachegrind, the host instruction counter the benchmark set's count
  mode runs under, admitted on the bench machine by ruling 23's answer to
  H-16: it executes the bench and judges no document.
  Anything else — including "just a small helper" like a hash or a
  bit-reader — is out, and `cargo deny check` fails on such crates by name
  (`deny.toml`). The policy lives in that check, run locally as a change's
  licence proof, not in review vigilance.
- **`wasm32-unknown-unknown` is a first-class target.** No C toolchain
  exists anywhere, so the wasm build is a plain `cargo build`. The facade
  takes bytes, never paths, for the same reason.
- **Spec baseline:** PDF 1.7 (ISO 32000-1). PDF 2.0 deltas that matter
  early are tracked in [pdf20-deltas.md](pdf20-deltas.md); full 2.0
  conformance is [ROADMAP](ROADMAP.md) row SD-18.
- **Formats: PDF, and documents that open as one.** CBZ and the other comic
  archives, XPS, EPUB, and one-file SVG, HTML, FB2 and image documents open
  as a `Document` by synthesizing a real PDF at `open`, and Markdown, plain text
  and mail through `Document::open_markdown`, `Document::open_text` and
  `Document::open_mail`, so every downstream capability applies to all of them ([cbz](features/cbz.md), [xps](features/xps.md),
  [epub](features/epub.md), [opening](features/opening.md)). Every further
  input format is a row of the [ROADMAP](ROADMAP.md)'s formats-in tier (FI).
- **API stability:** everything is 0.x; the facade freezes at 0.1.0.
  Internal crates never gain stability promises at all.

## Crate DAG

Each crate with the internal crates it depends on:

```text
tinker-pdf-math
tinker-pdf-pool
tinker-pdf-font-cjk-jp, tinker-pdf-font-cjk-cn, tinker-pdf-font-cjk-tw, tinker-pdf-font-cjk-kr
tinker-pdf-font-fallback-scripts, -scripts-limited, -scripts-historic, -emoji, -math, -music, -symbols
tinker-pdf-filters  → pool
tinker-pdf-crypto
tinker-pdf-xml
tinker-pdf-css
tinker-pdf-unicode
tinker-pdf-barcode
tinker-pdf-3d       → math
tinker-pdf-ocr      → math
tinker-pdf-color    → math
tinker-pdf-raster   → math, color
tinker-pdf-font     → filters, font-cjk-jp, font-cjk-cn, font-cjk-tw, font-cjk-kr,
                      font-fallback-scripts, -scripts-limited, -scripts-historic,
                      -emoji, -math, -music, -symbols
tinker-pdf-zip      → filters
tinker-pdf-archive  → filters
tinker-pdf-pki      → crypto
tinker-pdf-shape    → font
tinker-pdf-layout   → css, unicode
tinker-pdf-svg      → xml, css, math

tinker-pdf-cos      → filters, crypto, font, pki, shape, pool, unicode, math
tinker-pdf-content  → cos, font, color, math
tinker-pdf-render   → content, raster, font, color
tinker-pdf          → every crate above but ocr and the face crates
tinker-pdf-values   → tinker-pdf
tinker-pdf-ffi      → tinker-pdf, sysfonts, values

tools: pdfcmp, tpdf, sysfonts (each on the facade and nothing below it; tpdf on sysfonts too)
```

**The leaf crates** — `filters`, `crypto`, `font`, `color`, `raster`,
`math`, `zip`, `xml`, `css`, `layout`, `pki`, `shape`, `svg`, `archive`,
`pool`, `font-cjk-jp`, `font-cjk-cn`, `font-cjk-tw`, `font-cjk-kr`,
`unicode`, `font-fallback-scripts`, `font-fallback-scripts-limited`,
`font-fallback-scripts-historic`, `font-fallback-emoji`,
`font-fallback-math`, `font-fallback-music`, `font-fallback-symbols`,
`barcode`, `3d`, `ocr` — are bytes-in/values-out with zero PDF types (ruling 8
defines a leaf; the definition binds, not the list). `archive` is late rather
than next to `zip` because the ordinals in `xtask`'s `ALLOWED` table are
positions in this list.
The four `font-cjk-*` crates are data, not code: each holds one region's CJK
fallback face, Source Han Sans in WOFF2, as a `static`, and `font` alone
reads them, behind `cjk-fonts`. They are four crates rather than files under
`font`'s `data/` because together they pass crates.io's package ceiling
(ruling 23, [design/fallback-faces.md](design/fallback-faces.md)). The seven
`font-fallback-*` crates are data the same way: each holds one fallback
group's Noto faces in WOFF2, as a `static`, and `font` alone reads them,
behind the group's feature. Each group is a crate because each is a feature
of its own, an opt-in profile's data (ruling 19), so a build carries a group
whole or not at all. This is the property that makes each one independently fuzzable:
a fuzz target hands `tinker-pdf-font` a byte slice and expects a value or a
structured error, with no COS machinery in the corpus or the crash triage.
It also means a leaf is tested against its own spec (DEFLATE against
RFC 1951, CFF against Adobe TN 5176) without a PDF in sight. `pool` takes
closures and plain values rather than bytes — the independent parts of one
operation, run on threads the call starts in a `std::thread::scope` and
joins, their results joined in index order
([design/parallelism.md](design/parallelism.md)) — and has no internal edge.
`barcode` has none either: a caller's data in, the modules, clear space and
text of a symbol out, all in whole numbers of a stated unit, so the pinned
maths is not under it ([design/barcodes.md](design/barcodes.md)). It is under
`3d`, and nothing else is: a stream of 3D artwork in, a scene of nodes, models,
lights, views and what they look like out, by name as the file has them, with
the normals of its meshes worked out along great circles
([design/3d.md](design/3d.md)). `ocr` is on the same one edge: the samples of a
picture in and plain values out, with nothing of what a page is, and the maths
under it since a word that is read has to be the same word on every target
([design/ocr.md](design/ocr.md)). What it has is the raster that a stage takes,
and no crate is on it.
`filters → pool` is the one edge into it from a leaf: a JPEG 2000 decode
hands its code-blocks to an executor beside its request, the engine's pool or
a caller's own threads, and the pool learns nothing of what it schedules.

The leaf-to-leaf edges each point from a higher layer down:
`font → filters` (the CMap asset pipeline), `font → font-cjk-*` and
`font → font-fallback-*` (the CJK and the fallback faces' bytes, optional
edges into crates with nothing under them),
`zip → filters` (raw DEFLATE
and CRC-32 — and **not** `zip → archive` for ZIP methods 14, 12 and 93:
`Archive::read_coded` takes the decoder as a callback and the facade, which
already depends on both, hands `tinker_pdf_archive::lzma`,
`tinker_pdf_archive::bzip2` and `tinker_pdf_archive::zstd` in, so the methods
that need a second leaf's decoder cost an argument rather than an edge),
`archive → filters` (the same two, for the same two reasons — 7z method
040108 *is* RFC 1951, and 7z and RAR both record a per-file CRC-32),
`layout → css` (computed styles in, boxes out), `layout → unicode` (UAX #14's
line breaking, UAX #29's grapheme clusters and the UCD tables they and
`text-transform` read, which live in a leaf of their own because `cos` breaks
a free text annotation's lines by them too and may not depend on `layout`;
`layout` re-exports them, and the operator dictionary and the letters of
mathematics that it sets formulas by, which the facade reads them off a page by),
`pki → crypto` (RFC 5280's
key identifier is a SHA-1, and DER stays out of the cipher crate because the
two fail differently — a wrong number caught by published vectors, against a
panic or an overread on untrusted structure), `shape → font` (`Sfnt` parses
the table directory, and the OpenType Layout tables are read in `shape`
because `font`'s charter is the tables *metrics* need — a lookup is not a
metric), `svg → xml` and `svg → css` (an SVG *is* XML, and its presentation
attributes, `style=""` and `<style>` are all CSS values), and
`raster → color` (a `/Lab` transparency group composites in Lab, 11.4.7, so
`Canvas` puts an sRGB colour into that space and reads one back with the
colour crate's matrices rather than a copy of them).

**An edge into `math` is not counted as leaf-to-leaf**: `color → math`,
`raster → math` and `svg → math` exist, as do `3d → math` for a mesh's
normals, `content → math` for hOCR's `textangle`, `cos → math` for the
builder's arcs and the facade's for metric matching's shear, and
`tinker-pdf-math` is the bottom of the graph rather than a peer —
`xtask`'s `ALLOWED` table calls the row above it *“nothing internal beyond
the maths”* — so depending on it is the baseline every leaf starts from
and not a coupling anyone has to argue for.

**Three** of `cos`'s edges into a leaf need an argument — its full set is
`filters`, `crypto`, `font`, `shape`, `pki`, `pool`, `unicode`, `math` — and
the first two make the same argument:

- `cos → font` — reading a font *dictionary* (`/Encoding`, `/ToUnicode`,
  standard-14 metrics) is object-model work that needs the leaf's CMap parser
  and encoding tables, and a crate whose only job is to hold two tables would
  be worse.
- `cos → pki` — reading a `/Recipients` envelope (7.6.5) is object-model work
  that needs a DER parser, and installing a decryptor is `CosDocument`'s own
  operation.

The third is a different argument and the only one of the three that a
reader might expect *not* to be here:

- `cos → shape` — filling a form field. `fill.rs` is the one producing path
  in the tree whose entry point takes a string and no glyphs:
  `DocumentBuilder::glyph_run` takes glyphs the caller positioned, so the
  seam is already in its signature and shaping sits *above* cos for it,
  but `DocumentEditor::set_field_value(name, value)` has nowhere to put
  one. Without the edge, `fill.rs` would write `?` for every character above
  the single-byte range.

  A `dyn Shaper` on `DocumentEditor` filled from the facade fails twice on
  its own terms. The facade **re-exports `DocumentEditor` verbatim** rather
  than wrapping it, so a seam only the facade filled would leave
  `tinker_pdf_cos::DocumentEditor` — a published crate's public API — still
  writing `?` for Arabic while the identical re-export did not: two answers
  to one question. And a seam the *caller* fills leaves the default broken,
  which is the defect the edge closes.

  What it does not cost: it points down into a leaf, the direction ruling 8
  allows without argument, and cos hands it face bytes and a `&str`, so
  `tinker-pdf-shape` learns no PDF vocabulary. `tinker-pdf-content` and
  `tinker-pdf-render` have no edge to it, and cos interprets no content
  streams at all. The only text it shapes is an appearance it built itself.

`cos → pool` needs none: the writer compresses the streams it writes side
by side on the engine's own pool when `WriteOptions::parallelism` asks, and
the pool is a leaf with nothing under it that learns nothing of what it
schedules. Nor does `cos → unicode`: a free text annotation's appearance
wraps its `/Contents` where UAX #14 allows and breaks a word wider than its
box between UAX #29's units, and the leaf takes text and returns offsets.

`cos` is not a leaf, so none of the three is leaf-to-leaf however useful
it is.

The graph cannot cycle, because `filters` depends on nothing but `pool`,
which depends on nothing.

`tinker-pdf-cos` owns file syntax, xref, repair, the writer, and the strict
validator that reads a file back with the repairs turned off (ruling 13,
[verification](verification.md)).
`tinker-pdf-content` is the content-stream interpreter plus `trait Device`,
and ships three devices: the text device; the recording device that keeps
every call in order for the consumers a display list, an SVG writer, a
structured-text serialiser, a table reconstructor, a reading-order inference
and a glyph-usage walk each need; and the object device, which groups a
stream's operators into the things it draws, for a page's content to be edited.
The rasterizing device lives in
`tinker-pdf-render`. Because the drawing device is in a different crate, the
text-extraction path never links a rasterizer — the seam is load-bearing,
not decorative (ruling 7). `tinker-pdf` is the facade and the only
user-facing crate (ruling 11).

Dependency direction is enforced: `cargo xtask dag`, part of `cargo xtask
check`, which the gates and `release.yml`'s preflight run, diffs `cargo
metadata` against the declared graph and fails on any new edge. It exists
because nothing else can catch this — an undeclared edge compiles.
Convenient shortcuts between crates are how seams die.

## Per-crate map

| Crate | Role | Feature doc | Fuzz targets |
| --- | --- | --- | --- |
| `tinker-pdf` | facade; the only public surface | all of [features/](README.md) | `render_page`, `page_objects`, `standalone`, `fb2`, `markdown`, `form_data`, `signatures` |
| `tinker-pdf-cos` | file syntax, object store, writer, strict validator | [opening](features/opening.md), [document-model](features/document-model.md), [writing](features/writing.md), [forms](features/forms.md), [creation](features/creation.md) | `cos_document`, `cos_object`, `content_text`, `form_script`, `annotation_appearance` |
| `tinker-pdf-filters` | stream filters + image codecs | [filters](features/filters.md) | `ascii_filters`, `bmp`, `brotli`, `ccitt`, `gif`, `inflate`, `jbig2`, `jpeg`, `jpx`, `jxr`, `lzw`, `png`, `tiff`, `webp` |
| `tinker-pdf-crypto` | ciphers, hashes, security handlers, RSA/ECDSA verify | [encryption](features/encryption.md) | `crypt`, `crypt_ciphers` |
| `tinker-pdf-pki` | DER (X.690), X.509 (RFC 5280), CMS (RFC 5652) | [signatures](features/signatures.md) | `pki_der`, `pki_cms` |
| `tinker-pdf-shape` | text shaping: OpenType Layout (GDEF, GSUB, GPOS) and AAT (`morx`, `kerx`) | [design/shaping.md](design/shaping.md) | `shape`, `shape_text` |
| `tinker-pdf-font` | font and CMap parsing, subsetting | [fonts](features/fonts.md) | `cff`, `cff_subset`, `cmap`, `sfnt`, `truetype`, `type1`, `woff` |
| `tinker-pdf-font-cjk-jp`, `-cn`, `-tw`, `-kr` | one CJK fallback face each, Source Han Sans in WOFF2, and the licence it travels with | [fonts](features/fonts.md), [design/fallback-faces.md](design/fallback-faces.md) | — (no code; `woff` reads the bytes) |
| `tinker-pdf-font-fallback-scripts`, `-scripts-limited`, `-scripts-historic`, `-emoji`, `-math`, `-music`, `-symbols` | one fallback group's Noto faces each, in WOFF2, and the licence they travel with | [fonts](features/fonts.md), [design/fallback-faces.md](design/fallback-faces.md) | — (no code; `woff` reads the bytes) |
| `tinker-pdf-content` | interpreter + `Device` seam, text device, recording device, page objects and the token writer | [content-and-text](features/content-and-text.md) | `content_tokenizer`, `content_objects`, `regex` |
| `tinker-pdf-raster` | deterministic AA rasterizer | [rasterizer](features/rasterizer.md) | — (driven via `render_page`) |
| `tinker-pdf-render` | the rasterizing `Device` | [rendering](features/rendering.md) | — (driven via `render_page`) |
| `tinker-pdf-color` | colour spaces and functions | [rendering](features/rendering.md) | `icc_profile` |
| `tinker-pdf-math` | pinned transcendentals, and the earth's datums and map projections worked out with them, `no_std` | [determinism](features/determinism.md), [design/geospatial.md](design/geospatial.md) | `coordinate_system` |
| `tinker-pdf-pool` | the engine's thread pool: `Parallelism`, `Executor`, index-ordered `map` and `waves`, serial on the caller where no thread starts | [design/parallelism.md](design/parallelism.md) | — (no untrusted input) |
| `tinker-pdf-barcode` | barcode symbologies: the postal codes whose posts publish them freely, and the Reed-Solomon coding the symbologies share | [design/barcodes.md](design/barcodes.md) | — (no untrusted input) |
| `tinker-pdf-3d` | 3D artwork: a Universal 3D file read into one scene, where each node stands in the world, its meshes, points and lines decoded to any resolution, its motions, and views of it drawn | [design/3d.md](design/3d.md) | `u3d` |
| `tinker-pdf-ocr` | optical character recognition: the raster that each stage takes, grey or in three colours, held to its sides | [design/ocr.md](design/ocr.md) | — (a raster is held to its sides, and no more is read of it) |
| `tinker-pdf-zip` | ZIP reader, of bytes or of ranges of them, and a writer to any sink | [cbz](features/cbz.md) | `zip_archive` |
| `tinker-pdf-archive` | the containers that are not ZIP: tar, 7z and RAR, and the compound files of [MS-CFB], whose streams it hands out by name | [cbz](features/cbz.md), [design/comic-archives.md](design/comic-archives.md) | `tar`, `sevenz`, `rar`, `bzip2`, `ppmd`, `zstd`, `cfb` |
| `tinker-pdf-xml` | XML pull parser; WHATWG HTML tokenizer and tree builder; the Encoding Standard's single-byte decoders, its multi-byte ones but for EUC-JP's and ISO-2022-JP's, and its legacy encoders | [xps](features/xps.md), [opening](features/opening.md) | `xml`, `html` |
| `tinker-pdf-css` | CSS engine | [epub](features/epub.md) | `css` |
| `tinker-pdf-svg` | SVG 1.1: markup in, a display list out | [epub](features/epub.md) | `svg` |
| `tinker-pdf-layout` | box model, fragmentation, line breaking | [epub](features/epub.md) | `layout` |
| `tinker-pdf-unicode` | UAX #14 line breaking, UAX #29 extended grapheme clusters, the UCD tables they and `text-transform` read, and the operator dictionary and the letters of mathematics | [epub](features/epub.md), [editing](features/editing.md) | — (driven via `layout` and `annotation_appearance`) |
| `tinker-pdf-values` | the facade's values as trees of nodes, taken apart and put together for the C ABI, Python and JavaScript, one block of bytes, and the table of what each type is made of | [design/bindings-write.md](design/bindings-write.md) | — (a host's block is held to its lengths) |
| `tinker-pdf-ffi` | C ABI | [bindings](features/bindings.md) | — |

Tools: `tpdf` (the CLI over the facade, whose `render` writes a `.png` a
page through `Bitmap::to_png`, whose writing commands save through
`write::save`, and whose `--fonts system` installs `sysfonts`' provider) and
`pdfcmp` (perceptual comparator), both
described in [verification.md](verification.md), and `sysfonts`, the crate
`tinker-pdf-sysfonts`, the host's system-font provider and its pure mapping
policy ([fonts](features/fonts.md), H-24), the one tool published to
crates.io — `xtask`'s `version::PUBLISHED_OUTSIDE_CRATES` puts it in the
release beside the engine's crates. All three are on the facade and nothing
below it — `xtask`'s `TOOLS` table enforces that, so a tool exercises
what a user gets rather than reaching past the API into a leaf. `xtask`
holds the workspace police (`dag`, `libm`, `oracles`, `vendor`, `versions`,
`check`) and the release, corpus and packaging machinery.

The two bindings that build from Rust, `bindings/js` (wasm-bindgen) and
`bindings/python` (PyO3), are members of the workspace and on the facade
and nothing below it, by the same table — both on `tinker-pdf-values` beside
it, whose nodes their values are made of, and Python on `sysfonts` as well, the
provider its `use_system_fonts` installs, as the C ABI is (ruling 11, H-24) —
so every package an artefact holds is hashed by
its path inside the workspace and the wasm and the wheels are the same
bytes from any checkout path (ruling 25). They are left out of
`default-members`: a plain `cargo build` at the root compiles neither PyO3
nor wasm-bindgen, and a `--workspace` build, `-p`, maturin and wasm-pack
compile them. The .NET, Go, Ruby and Java bindings are not Rust and sit
over the C ABI.

### `tinker-pdf-archive`: why a second archive crate, and why no trait

The comic path reads four containers, and the three that are not ZIP live
in their own leaf rather than in `tinker-pdf-zip`, beside the reader of
compound files. The argument is a
measurement, not a taste, and it is worth stating here because the obvious
shape — one archive crate with a `trait Container` over all four — is the one
this rejects.

`tinker_pdf_zip::Archive::read` returns a `Cow` and hands a **stored entry back
borrowed**, copied nowhere, and that crate's own suite pins it. The comic path
places image bytes into a PDF stream verbatim, so a copy per entry is a copy
of the whole archive, and a 200-page scan is the size at which that stops
being a detail. tar keeps the property and strengthens it: every entry is a
contiguous range of the input, so its `read` returns a plain `&[u8]`.

**7z cannot have it.** A solid block decodes many files from one LZMA stream,
so no range of the input is any one file and the read must return owned bytes.
A trait over all four would have to return the weakest of the four signatures,
which deletes the exact property that ZIP test exists to hold — in the crate
that has it, to give four unrelated readers one name. `tinker-pdf-zip`'s
charter is APPNOTE 6.3.10 and nothing else ([cbz](features/cbz.md), and
ruling 8's own example), and a crate whose charter names one specification is
not where three more go.

So: **one crate, a module to a container, each with an error enum and an
entry type of its own, and no trait over them.** What tar, 7z and RAR share is
a negative — the archive containers that are not ZIP — which is weaker than
`filters`' "decoders" and is honestly weaker. It is still real, and it buys one
node and one edge instead of three of each. Where the four converge is the
facade, which is where they have to: deciding what a *page* is needs document
types, and a leaf may not have them.

**A compound file is the fourth module by the same negative, and is no
comic.** It is the file system in a file that Office's binary formats and
Outlook's messages are kept in ([MS-CFB]), so its entries are a tree and not a
list, and what a caller asks it for is a stream by its name. It compresses
nothing: a stream that lies in one piece is lent out of the input as a tar's
entry is, and one whose sectors are scattered is put together. Its own bound is
the one the others need a budget for: no sector is in two chains, which the
reader holds a file to in one pass over its tables, so all the streams of a file
are together no longer than it is.

The crate takes no edge to `tinker-pdf-crypto` for the AES-256 that 7z and
RAR 5 both offer: encrypted archives are refused by name in both, and a
comparison of two bytes already gives that refusal. Nor to
`tinker-pdf-math`, which nothing here needs — an LZMA range decoder and a
Huffman table are integer arithmetic end to end, which is also what makes
ruling 4 free in this crate rather than something it has to be careful about.

## Error model

Three rules, in priority order.

**Never panic on untrusted input** (ruling 1). Every parser and decoder
returns `Result`; indexing is checked; arithmetic on file-derived values is
checked or saturating; recursion has explicit depth limits and decoders
have dimension and allocation budgets. These are hardening limits, not
conformance limits, and they are fuzz-enforced: fuzz builds run with
overflow checks on, and any panic — including a slice index or an allocator
abort — is a bug with a reduced fixture committed to the corpus.

**Errors are per-crate enums converging in the facade.** Each crate speaks
its own vocabulary with no upward dependencies; the facade defines one
public `Error` with a stable kind for callers that branch on codes like
"password required".

**A page that produces a value is a success, and its problems ride on the
value.** Real documents are broken in ways users cannot fix, so leniency
policy is repair-over-reject: hard errors are reserved for "no value can be
produced" (not a document, wrong password, cancelled, index out of range).
Everything else — a repaired xref, an unparseable annotation, a degraded
image — becomes a typed warning carried on the result (`Bitmap.warnings`,
`TextPage::warnings`), naming the object it touched (ruling 10). Warnings
are data, not log lines: tests assert on them, and hosts can surface them.
What each of them means, and each error, and what to do about it is in
[warnings.md](warnings.md), which is made of their doc comments.

## Capability degradation

Some capabilities are absent, and the architecture makes absence safe
rather than pretending completeness: hitting one during rendering draws a
neutral placeholder in the object's rect and pushes a warning naming the
capability and the object (ruling 2). It never fails the page and never
panics. A missing codec is a quality problem, not a correctness problem.
Each absent capability is a roadmap row, ordered by corpus hit-rate evidence
(ruling 3) — the current list, with each refusal's reachability, lives in the
[roadmap](ROADMAP.md) and in each feature doc's "Refused by name" table.

## What a build leaves out

The facade is PDF and the parts that a build turns on, each a Cargo feature of
`crates/tinker-pdf`. The feature `full` turns on all of them and is a default, so a
dependent that asks for nothing has the whole engine. `--no-default-features` is PDF
alone: it reads, draws, edits, checks and writes a PDF as the whole engine does, with what
that takes and nothing else.

| Feature | The part | Turns on | Crates it brings |
| --- | --- | --- | --- |
| `comics` | comic archives: the ZIP, tar, 7z and RAR readers' pages, and `ComicInfo.xml` | `images` | `tinker-pdf-archive` |
| `epub` | books | `svg` | |
| `fb2` | FictionBook files, loose or in a ZIP of their own | `html` | |
| `html` | HTML and CSS: documents opened and made of them, the layout API, HTML in a box on a page that is there, and rich text shown in its own style | | `tinker-pdf-css`, `tinker-pdf-layout` |
| `images` | a picture file opened as a document of its pages | | |
| `mail` | mails | `text` | |
| `markdown` | Markdown | `html` | |
| `mobi` | the readers of Palm databases and of Mobipocket books | | |
| `ocr` | what a text recogniser found, read and laid over the pages it is of | | |
| `ofd` | the reader of OFD packages | | |
| `scripts` | what runs the scripts of a form | | |
| `signing` | making signatures, timestamps and the store that they are checked by; reading and checking them is in every build | | |
| `svg` | SVG: drawings opened as documents, placed on a page and drawn as the glyphs of a colour font | `html` | `tinker-pdf-svg` |
| `text` | plain texts | `html` | |
| `xps` | XPS and OpenXPS packages | | |

- **What is a part's own goes with it**, its module, its types, its tables and the crates
  that nothing else needs, which are optional dependencies: a build is without its bytes
  as well as its calls. A call of something that is left out does not compile, and the
  compiler names the feature that has it.
- **What a PDF has to do with stays, the same in every build.** `Document`,
  `ArchiveReport`, `OpenOptions`, `HostResources` and the enums of what is refused and
  warned of have one signature whatever is turned on. An arm of an enum goes with a part
  only where what it holds is a type of that part. `DocumentLimits` is the same by that
  rule: each limit has its name and its default in every build, those of a reader that is
  left out too, and the groups whose types are a part's go with it, `css` and `layout`
  with `html` and `svg` with `svg`.
- **A file that only a part which is left out would open is refused by its name**,
  `OpenError::NotInThisBuild(BuildFeature)` ([opening](features/opening.md)): what tells one
  format from another is in every build, in `crates/tinker-pdf/src/gates.rs`, and nothing
  that a build lacks is ever read as something else or met by a panic. `BuildFeature` has
  an arm for each part, and `BuildFeature::is_on` says whether this build has it.
- **What a PDF asks of a part that is left out is drawn as far as it goes, and said.** A
  rich text that nothing sets shows the plain text beside it, `RichTextFault::Unset`; a
  glyph that a font draws by an SVG document is its outline, `SvgGlyphRefusal::NotInThisBuild`;
  and a form's script that nothing runs is refused as by a policy that runs none,
  `CalcError::Refused`, whose message names the feature.
- **`tinker-pdf-zip` is in every build**: a redaction reads the files that a PDF carries,
  a ZIP among them, and has to say the same of them whatever else a build opens.

`scripts` and `signing` are features of `tinker-pdf-cos`, both on by default there too, and
the facade's of those names turn them on.

The features that carry data are apart from these: `cmap-predefined`, on by default, and
the faces and dictionaries, which are not. `--no-default-features` is without the CMaps
too, so the one build that proves what a PDF without them reads proves it with nothing
beside a PDF in it.

The set is held by `cargo xtask parts`, of `cargo xtask check`: the parts are those that
`full` turns on, the PDF build has none of the crates in the table above, and a build with
one part has those of its row and of what that turns on, and no other. `tools/gates.py`
runs the tests of the PDF build and compiles each part by itself with its tests, those of
`tinker-pdf-cos` too.

## Concurrency

`Document` is `Arc`-shaped, `Send + Sync`, cheap to clone. The source bytes
are an immutable `Arc<[u8]>`; parsed objects are immutable `Arc` values in
a sharded cache. On a cache miss two threads may race to parse the same
object; both produce identical values because parsing is deterministic over
immutable bytes, so last-write-wins is correct and the only cost is a
wasted parse. `authenticate(&self)` takes a shared reference and stores the
outcome — including the user-versus-owner distinction — through interior
mutability, so "look at a page, then supply the password" works on a shared
document. **Concurrent reads and renders of one `Document` from many
threads are simply safe.**

Mutation is an exclusive copy-on-write `DocumentEditor`
([editing](features/editing.md)): the editor builds a new revision out of
new and borrowed `Arc`s while every open reader keeps its consistent
snapshot alive. Readers never observe a half-applied edit and never dangle.

On wasm32 the same types compile single-threaded.

**The engine's own pool, serial unless asked.** Every operation that can use
threads takes a `Parallelism` in its options — the page walks,
`Document::render_pages` and `Document::text_pages` and the
`Document::walk_pages` both are, a save's walk of its pages for the font pass
(`SaveOptions::parallelism`) and the writer's compression of the streams it
writes (`WriteOptions::parallelism`) — and it is `Serial` by default, so no
caller's behaviour changes unless it asks. `Threads(n)` runs the operation's
independent parts on at most `n` threads that the call starts in a scope and
joins before it returns: no persistent runtime, no global pool, no thread
outliving its call. The pool is `tinker-pdf-pool`, a PDF-free leaf on
`std::thread::scope` under `#![forbid(unsafe_code)]` (ruling 23, H-16).
Results go to pre-sized slots and are joined in index order, so no output
depends on the thread count or on which thread finished first, and guard A9
holds every page walk byte-identical to its serial run at 2, 3, 4 and 7
threads, warnings included, as `parallelism.rs` and `parallel_save.rs` hold a
save's report and bytes. On wasm32 no thread starts and the same work runs
on the caller, with the same result. The library owns no global mutable state
beyond once-cells; a worker marks itself in a thread-local, so that a pooled
operation inside another runs on the worker it is on. An embedder with an
executor of its own keeps `Serial` and schedules pages itself: `Document` is
`Send + Sync`, `Document::page` returns an *owned* `Page` (it clones an `Arc`
rather than borrowing, so a worker holding a page borrows nothing and a pool
over page indices needs no lifetime work), and `FontProvider` is
`Send + Sync`. The design is [design/parallelism.md](design/parallelism.md).

Three things exercise the claim:

- `crates/tinker-pdf/tests/tinker_parity.rs`'s
  `one_document_is_read_and_rendered_by_several_threads_at_once` shares
  **one** `&Document` across four scoped threads of the caller's own —
  `Sync`, not the `Send` that a clone per thread would have shown — and each
  walks every page, reading its text and rendering it, against the serial
  answer page by page.
- `crates/tinker-pdf/examples/parallel.rs` renders every page through
  `Document::render_pages` with `Threads(n)` and checks each against the
  same page drawn serially, byte for byte and warning for warning. The gates
  run it.
- `tpdf render --jobs N` is the facade's page walk, `Document::walk_pages`
  with `Threads(N)`: each page is rendered and written to its PNG on a worker
  of the engine's pool, its report lines handed back in page order and
  printed after the walk, so `--jobs 8` and `--jobs 1` write the same bytes.
  The flag changes the clock and nothing else, and defaults to 1.

## Outward rounding

Raster dimensions are `ceil` per axis of the scaled page box: A4
(595.276 × 841.89 pt) at 150 dpi renders to exactly **1240 × 1755**, never
1240 × 1754. A page must not lose its last row of pixels to rounding. This
is a documented API guarantee with a unit test pinning that exact case.
