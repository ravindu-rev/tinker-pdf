# XPS

An `.xps` or `.oxps` package opens as a `Document` whose pages are its fixed
pages, at the size their markup states. The package is turned into a real
PDF at `open` through [`DocumentBuilder`](creation.md), so nothing below the
facade is XPS-shaped and every capability the engine has — rendering, text
extraction, editing, saving — arrives with it. From a source
(`Document::open_streaming`) it is read by ranges, and each page is made of its own
parts when it is asked for ([opening](opening.md), *A book, a fixed document or a comic
from a source*). Both dialects are read: XPS
1.0 (`schemas.microsoft.com/xps/2005/06`) and OpenXPS (ECMA-388,
`schemas.openxps.org/oxps/v1.0`), through one reader.

## What it does

**Telling an XPS from every other ZIP.** `PK\x03\x04` at offset zero covers
CBZ, XPS, EPUB, ODF, OOXML and every JAR ever built. ECMA-388 E.3's
three-step test decides: the bytes are a ZIP; `[Content_Types].xml` *and*
`_rels/.rels` both exist; `_rels/.rels` parses and carries a
fixed-representation relationship of either dialect whose target resolves
to a part whose media type is the FixedDocumentSequence one. A comic archive
that happens to carry a content-types part is still a comic archive — step
2 wants both items. One refinement is deliberate: a package with no fixed
representation at all (a `.docx`, an `.odt`) is "not an XPS" and falls
through to the [CBZ](cbz.md) path as E.3 says; a fixed representation that
is *there and will not resolve* is `ArchiveRefusal::UnreadablePackage`,
because paging a broken XPS's images as a comic would be the original
defect in a smaller hat. The content type does not discriminate the dialect
— Windows' OpenXPS output carries Table D-4's `xps-` strings byte for byte —
so the namespace is the only discriminator, on elements and on relationship
types, and a package mixing the two is accepted.

**The package layer** (`opc`): OPC part naming with 7.2.3.5's
case-insensitive comparison (`.ODTTF` against `odttf` is real), every part
found through an index of the folded names built once when the package opens,
the first item of a name answering, so a package of many pages pays for each
part it resolves once and not for every entry each time; content
types by default and override, relationships parsed per source part,
relative references resolved against the referring part's name — on markup
attributes (`ImageSource`, `FontUri`) as well as relationship targets,
because XPS 1.0 writes them absolute and OpenXPS writes them relative. The
spine is `FixedDocumentSequence → FixedDocument → FixedPage`, pages in
markup order (12.3.1 defines no other), each payload resolved by media type
rather than by extension. **Interleaved packages are read** (OPC 7.2.4): a part
written as `…/[0].piece` through `…/[n].last.piece` — `[Content_Types].xml`
included — is joined in piece-number order into one part, held as a whole to the
archive's per-entry cap before a piece is read, with every piece checksummed and
charged as an entry is. Pieces that do not determine a part — a gap, a repeat, no
`.last` or one that is not the highest, a leading zero, a part stored both whole
and in pieces — refuse the package by name.

**The XML parser** is a leaf crate, `tinker-pdf-xml`: a pull parser that
refuses `<!DOCTYPE` with an internal subset *by name* before reading one
byte past it — entity expansion is a refusal, not a budget — with a
two-valued doctype mode that [EPUB](epub.md) uses for `<!DOCTYPE html>`.
Every parse is bounded by `Limits` (depth, attribute count, text length).
An XPS part is read in the strict mode, `Doctype::Refuse` (ECMA-388 9.3.2
[M2.71] forbids DTD content outright), so the XHTML named-reference table the
relaxed mode consults for an EPUB never applies to one: `&nbsp;` in a fixed
page is `Error::UnknownEntity`. An element's attribute names are checked for
repeats against a set of the names before them, once by their spelling (XML
1.0 §3.1) and once by their expanded name (Namespaces §5.3), in source order,
so the first repeat is refused where it stands; and the namespace bindings in
scope are kept by prefix, each prefix with a stack of its bindings, so a name
is resolved in one lookup however many bindings surround it, and closing an
element unbinds what it bound. `Reader::steps` counts the reader's work
([resource exhaustion](../design/resource-exhaustion.md), "The counters"):
every event, every byte the cursor passed, every byte of text, an attribute
value, a comment, a CDATA section or a processing instruction read again for
its references and line ends, every attribute name checked, and every binding
declared, looked up or unbound.

**Markup to content stream** (`markup`, `geometry`, `brush`, `paint`). One
XPS unit is 1/96 inch (18.1) against PDF's 1/72, so a page opens with one
`cm` carrying the unit and the top-left origin, and the numbers in the
stream are the numbers in the markup. 11.2.3's abbreviated geometry syntax
in both spellings real producers emit (`M0,0L200,0` and `M 0,0 L 200,0`);
`Path`, `Canvas`, `RenderTransform`, `Clip`, `Opacity`, resource
dictionaries with `{StaticResource}` lookup bounded against cycles and
depth — in the page and in 14.2.4's **separate part**, whose `Source`
chain is bounded the same two ways and read in a pass before the drawing
walk; 15.2.5's `ContextColor`, whose ICC profile is embedded **verbatim**
as an `/ICCBased` colour space and whose components reach the content
stream unchanged, so the reader does the colour management and this build
converts nothing — and, for an `nCLR` profile `/ICCBased` cannot carry
(`2CLR`, and `5CLR` to `8CLR`; `3CLR` and `4CLR` have counts Table 66 admits
and are `/ICCBased` like any other three- or four-channel profile), a
`/DeviceN` of the same components whose tint transform is the profile
evaluated over a grid; section 15's brushes — `SolidColorBrush`, `LinearGradientBrush`,
`RadialGradientBrush`, `ImageBrush` and `VisualBrush` with `TileMode`
(through a PDF tiling pattern, whose cell is a picture for the one and a
**drawing** for the other, and shows the part of it that `Viewbox` names,
which may be smaller than the source, larger or off it, in space that runs
down from the source's top left corner: 13.4.1) — with colours in both the
eight- and six-digit spellings. A
gradient strokes and sets text through a `/PatternType 2` shading pattern,
because 8.7.4.1's `sh` floods a clip and neither a stroke nor a glyph
outline is one. 14.3's `OpacityMask` is a brush used as an **alpha
channel**, and the three brushes it can be are three constructions: a
uniform alpha is 11.6.4.4's `/ca`, a gradient whose stops' alphas differ is
painted as a grey for a `/Luminosity` soft mask, and a picture's own alpha
is read by an `/Alpha` one. A gradient **fill or stroke** whose stops' alphas
differ is the same grey under the colours, in a group of its own (18.3.2
interpolates colour and alpha separately, which is what a mask over a ramp
composes to). `ColorInterpolationMode`'s `ScRgbLinearInterpolation` blends
each interval in linear light, written as a sampled function of the sRGB it
comes to; the default, `SRgbLinearInterpolation`, is the shading's own. `ContentBox` and `BleedBox` (10.3) survive as
`/CropBox` and `/BleedBox`.

**Glyphs** (`glyphs`, `font`). A `<Glyphs>` run carries `Indices` (12.1.3)
— glyph index, advance and offsets per cluster, including the empty-index
form `",53"` — and a `FontUri`. Fonts are ODTTF-obfuscated (9.1.7.3): the
key is the part's GUID, sixteen bytes reversed, XORed over the first 32
bytes; the de-obfuscated program is asserted byte-for-byte against a real
file's known sfnt header. Because XPS addresses every glyph by index, a run
is written through Type 0 / CIDFontType2 with `/Identity-H`.
12.1's `IsSideways` turns the run a quarter turn and runs its baseline
**down** the page, which is 18.1's own text matrix with its two axes
exchanged — the glyphs, their advances and their order are unchanged, and
the box the run occupies turns with it. An odd `BidiLevel` is a
right-to-left run: the text goes through `tinker-pdf-shape`'s UAX #9 with
the level's parity as the base direction, and the **clusters** are laid in
the visual order that comes back, with the origin at the run's right edge.
The algorithm rather than a reversal, because European digits inside a
Hebrew or Arabic run rise to an even level of their own and are drawn left
to right inside a run drawn right to left — a reversal renders every price
backwards. 12.1.5's `StyleSimulations` is **drawn**, from the clause:
emboldening strokes every outline at 2% of the em in the fill's own paint
(Table 106's mode 2, round joins), widens every advance the font supplies —
and no advance the markup states — by 2% of the em, and moves the glyphs up
and right by 1% (S5.6); italicising shears the text matrix 20° along the
advance, which serves a sideways run too once its axes are exchanged. A
translucent emboldened run is drawn into a transparency group so the band
where stroke and fill overlap is composited once.

**Images** pass through. A PNG or JPEG resource part reaches the page as
the bytes it is ([creation](creation.md), `ImageData::Compressed`). 9.1.5's
TIFF mostly passes through as well: four of TIFF 6.0's codings already have a
`/Filter` name, so a single-strip file of any of them is placed rather than
decoded ([filters](filters.md)). A picture is as large as the resolution its
file states makes it, read by `picture_shown`: a JPEG's Exif and then its JFIF
segment (9.1.5.1), a PNG's `pHYs` chunk, and a TIFF's `XResolution`,
`YResolution` and `ResolutionUnit`, of which a unit of 1 is taken for inches
(9.1.5.3). 13.4.1's 96 dots to the inch stand in where a file states none, or a
resolution of nothing. A JPEG XR's samples are
written in the order its container shows them in (T.832 A.7.19); a TIFF's
`Orientation` is one of the tags 9.1.5.3 has a consumer pass over, and a JPEG's,
which 9.1.5.1 does not mention, is passed over with it.

**Everything owed is owed at the element.** A page that cannot be read is a
placeholder page that keeps its number, carrying an `XpsPageDefect`; an
element the reader cannot honour is drawn around and named in an
`XpsElementDefect` — never a page that quietly drew most of itself.

## API

```rust
let doc = tinker_pdf::Document::open(xps_bytes)?;   // routed by ECMA-388 E.3
let report = doc.archive().expect("a container format");
for warning in report.warnings() { /* ArchiveWarning::XpsPage / XpsElement */ }
let page = doc.page(0).unwrap();
let bitmap = page.render(&tinker_pdf::RenderOptions::at_dpi(96.0));
let text = page.text().plain_text();                 // from the Glyphs runs
let pdf = doc.editor().save(&Default::default());    // the synthesised PDF
```

`Document::open` / `open_with` route automatically; `Document::archive()`
returns the `ArchiveReport` with per-page origins and every warning.
`tinker_pdf::xps` exposes `Dialect`, `Limits`, `XpsPageDefect`,
`XpsElementDefect` and the `opc`, `markup`, `geometry`, `brush`, `glyphs`,
`paint` and `font` modules for callers that want the package layer without
the page synthesis.

## Refused by name

| What | Typed variant | Why | See |
| --- | --- | --- | --- |
| A `ContextColor` whose `nCLR` profile has more than eight channels, or no table this build evaluates | `XpsElementDefect::ColourProfileChannels` | ECMA-388 15.2.5 names `2CLR` through `8CLR`, and a `/DeviceN`'s tint transform is the profile evaluated, which needs a table to evaluate. **Painted grey**, rather than in a colour picked by dropping components. An `nCLR` profile `/ICCBased` cannot state — `2CLR`, and `5CLR` to `8CLR` — is an 8.6.6.5 `/DeviceN` of one colorant a channel, named for the profile (`6CLR.1` …), its tint transform `tinker-pdf-color`'s transform run over a grid as fine as 16 384 points allow and written as a sampled function into `/DeviceRGB`, the components reaching `scn` unchanged; `3CLR` and `4CLR` are `/ICCBased` under `/N 3` and `/N 4` (`a_three_or_four_channel_n_clr_profile_stays_icc_based`). `tests/xps_rows/wpf-n-channel.xps` is in the conservation sweep | [ICC](../design/icc.md) |
| A `ContextColor` whose profile part is missing, is not a profile, or names a data space ICC.1 does not | `XpsElementDefect::ColourProfileUnresolved` | **Still painted**, in 8.6.5.5's default-`/Alternate` reading of the components — one channel grey, three RGB, four CMYK. Not an invention: that is what a reader does with an `/ICCBased` stream it cannot use, and the numbers are the file's | [ICC](../design/icc.md) |
| A `ContextColor` **gradient stop** whose profile this build cannot evaluate | `XpsElementDefect::BrushApproximated` | 8.7.4.5's shading names one colour space for the whole function, so a stop cannot carry one of its own; it takes 8.6.5.5's alternate reading and the brush says it reached the page and not exactly. A stop whose profile evaluates is converted to sRGB through `tinker-pdf-color`'s transform — 18.3.1.2's *"convert the color values to sRGB first"*, and this build's choice where no stop is sRGB, since no print ticket is read — and blended in the brush's mode; `tests/xps_rows/wpf-context-stops.xps` is in the conservation sweep | — |
| An image part no rule identifies | `XpsElementDefect::ImageFormatUnsupported` | a part neither the content type nor the magic bytes name is not one to guess at. All four of 9.1.5's formats, JPEG XR among them, reach the page | [filters](filters.md) |
| A content type and magic bytes that disagree about two formats this build draws | `XpsElementDefect::ImageMediaTypeMismatch` | **the picture is drawn**, from the format its bytes name, because a decoder reads bytes — so this is a leniency and not a refusal, and what is lost is the producer's statement about the part. It rides the *success* side, on `Image::lenience`, because `Images::get` returns a `Result` whose `Err` is a refusal and a refusal here would lose a picture the package plainly holds; `State::tile` pushes it into `paint.rs`'s `defects`, where `warn` deduplicates it — set once per part, read once per use. Silence from one rule is not disagreement with it, so a part with no content type or no recognised signature owes nothing. Neither does one whose bytes then fail to decode: that is `ImageUnreadable`. Pinned by `a_content_type_that_disagrees_with_the_bytes_is_drawn_from_the_bytes_and_named` and, for the deduplication, `one_mis_declared_part_used_twice_is_named_once` | [rulings](../rulings.md) ruling 10 |
| A wrapper around an `ImageSource` that is **not** `{ColorConvertedBitmap picture profile}` | `XpsElementDefect::ImageProfileUnsupported` | the references inside a wrapper cannot be told apart: one with three of them is not this wrapper, and reading its first two would draw a picture in a profile the file never paired it with. `{ColorConvertedBitmap …}` itself is **read** — the picture drawn, the profile embedded as the `/ICCBased` space its samples are values in | [ICC](../design/icc.md) |
| A `StyleSimulations` value 12.1.5 does not name | `XpsElementDefect::GlyphsStyleSimulated` | reported; the run is drawn as designed. The four values 12.1.5 names are each drawn as the clause states it, and `tests/xps_rows/wpf-style-simulations.xps` is in the conservation sweep | [ROADMAP](../ROADMAP.md) |
| A `ColorInterpolationMode` value 18.3.1.2 does not name | `XpsElementDefect::BrushApproximated` | blended as the default, in sRGB, and named. `ScRgbLinearInterpolation` blends each interval's stops in linear light and re-encodes them, written as a 256-sample type 0 function of the sRGB it comes to (within 0.0018 of the curve, under half an eight-bit step), with the alpha left linear (`tests/xps_rows/wpf-colour-interpolation.xps`). Gradient stops with differing alphas are a second `/DeviceGray` shading over the colours' own geometry, read back as a `/Luminosity` soft mask inside a transparency group of its own — so an element's `OpacityMask` composes with it rather than being replaced (`tests/xps_rows/wpf-stop-alphas.xps`); both are in the conservation sweep | — |
| Unknown element | `XpsElementDefect::ElementUnknown` | drawn around, never silently skipped | — |
| Broken fixed representation, interleaved pieces that do not assemble into a part, invalid or ambiguous part names, no fixed pages | `ArchiveRefusal::{UnreadablePackage, Interleaved, InvalidPartName, AmbiguousPartNames, NoFixedPages}` | a package that *is* an XPS and is broken is refused, not paged as a comic | [cbz](cbz.md) |
| Page-level defects | `XpsPageDefect::{SourceUnresolved, DocumentUnresolved, Unreadable, ContentUnreadable, SizeUnusable, MediaTypeMismatch, PageBoxUnusable}` | the page becomes a placeholder that keeps its number | — |
| Signatures, print tickets, 3D, story fragments | not read | parts the spine does not reach are ignored | [ROADMAP](../ROADMAP.md) CD-13 |

### Decoded but unadjudicated

A refusal is a decision and every row above is reached by a test. This is the
other list: configurations that **decode** and that nothing here checks the
*correctness* of. Named rather than counted as covered, the treatment
[fonts.md](fonts.md) gives shaped-but-unverified scripts.

All of them are JPEG XR, because it is the only one of 9.1.5's four formats
with no second implementation available to this repository. Ruling 13 is why
that matters: a third party may generate an input and may never adjudicate an
output, so "decode it with something else and compare" is not a check this
project can make. The full reasoning, and the evidence that *is* available, is
in [design/jpeg-xr.md](../design/jpeg-xr.md).

So it is a **limit and not owed work**, and it is listed as one under
[ROADMAP](../ROADMAP.md)'s Named non-goals rather than as a row. One thing
would close it and this repository cannot supply it: T.832's own conformance
bitstreams, which are not freely licensed.

| What decodes unchecked | Why nothing checks it |
| --- | --- |
| **A lossy image of a kind no fixture is** | The coefficients of the six lossy fixtures are held to those of the rasters they were made from, which pins ITU-T T.832 9.8's `QuantMap( )` at the parameters they have, in scaled images of eight bits. Another parameter, sixteen bits, and a lossy image that is not scaled have no fixture |
| A scaled sample's **last rounding** (9.10.6) | It comes after the coefficients. The seam property is a *relative* comparison within one image, so an error that is everywhere the same passes it, and monotonicity only orders three error totals |
| The first-level overlap filter across a **soft tile boundary** | Needs a multi-tile image at `OVERLAP_MODE` 2; both tiled fixtures were encoded at mode 1. It is also the one path where 9.9.3.2's text disagrees with its own geometry, and where this build follows the geometry. This engine's own encoder takes it, by Annex D's text; no other's file does |
| `HARD_TILING_FLAG` | The Windows encoder does not expose it, so only the soft-tile path has a fixture. This engine's own encoder writes both, and they read back |
| `SHIFT_BITS`, `TRIM_FLEXBITS`, more than one QP per tile | Every fixture carries the value at which each of these does nothing, so the code paths run only in their degenerate form |
| A damaged codestream's **values** | `fuzz_jxr` proves a damaged file does not panic and that a dropped tile is reported; it does not check that what survives is what a conformant decoder would produce |

**What *is* checked, so that the list above is read in proportion**: committed
fixtures across pixel formats, all three overlap modes, both tiled layouts,
both frequency-mode layouts and both alpha formats decode **bit-for-bit** to
rasters this repository authored, through a Windows encoder that supplied
bytes and never judged them.

**What the corpus is**: committed packages from **three serialisers and two
vendors** — WPF `.xps`, XPSOM `.oxps`, and Ghostscript 10.07.1's `xpswrite`
device over PDFs this repository's own `DocumentBuilder` wrote. The third
producer shares no code, no vendor and no lineage with the first two, and
what it does contradicts things the Microsoft files alone would make look like
rules: `[Content_Types].xml` is not always last, colours come in three
spellings and not two, and abbreviated geometry does too. `gs-images.xps`'s
image parts are `image/tiff` reached through `{ColorConvertedBitmap …}`
naming an ICC profile part.

## Verified

- **Genuine packages** in `crates/tinker-pdf/tests/xps/` — WPF `.xps`
  (`System.Windows.Xps.Packaging`, .NET Framework 4.8), XPSOM `.oxps`
  (`XpsServices.dll` 10.0.26100) and Ghostscript 10.07.1's `xpswrite` device
  over source PDFs `DocumentBuilder` wrote — files this reader did not write.
  `INVENTORY.tsv` is recomputed through `tinker-pdf-zip` on every
  `cargo test`, so .NET's ZIP reader and this one must agree about every row.
  The things real files do that ECMA-388 does not say are recorded in that
  directory's README.
- **The Ghostscript half regenerates byte for byte**: `xpswrite` stamps a
  fixed ZIP timestamp, stores every entry, and derives its one relationship
  `Id` from the content, so a deterministic writer on the way in gives an
  auditable corpus on the way out. `tests/xps_corpus_source.rs` holds the
  input half of that with a test that runs on every `cargo test`.
- `tests/xps.rs`, `xps_spine.rs` (a package whose storage, name and markup
  orders differ), `xps_opc.rs`, `xps_markup.rs`, `xps_glyphs.rs`
  (de-obfuscation asserted byte-for-byte), `xps_images.rs`,
  `xps_memory.rs` (synthesis cost), `xml_real_packages.rs`.
- `xps_validated.rs`: every synthesised PDF is held to the strict validator,
  in every write mode, and its gradients, transparency groups, boxes and
  composite fonts are read back out of the dictionaries — the entries this
  engine's own typed readers supply a default for. What it cannot show is that
  a reader nobody here wrote accepts the file.
- `xps_conservation.rs`: what the markup states is what the document has, in
  order, at the place 18.1 puts it — page sizes, fills and their colours,
  gradient geometry and stops, image pixel counts and rectangles, tiling
  copies, and glyph runs with their origins, sizes, text and the advances
  `Indices` overrides. The markup side is walked by the test's own scanners,
  which reach for `tinker-pdf-zip` and nothing above it: not the XML parser
  this reader parses with, not the image decoders that give a picture its pixel
  count, not `geometry`'s reader of 11.2.3, and not 18.1's scale and flip,
  written out from the clause. Every package conserves every fact, and the
  census is recorded in `tests/xps/CONSERVATION.tsv`, with a row for
  `tests/xps_interleaved/wpf-image-and-text-pieces.xps` — one of the packages
  cut into OPC pieces, whose census and rendered page must equal its source's;
  the harness joins its pieces by its own reading of 7.2.4. **No assertion here
  shows that two independent programs read one package and agree**: reader and
  harness share one reading of ECMA-388, so a consistent misreading of it
  survives ([verification](../verification.md), [ROADMAP](../ROADMAP.md)).
- The `xps` determinism fingerprint and the fixed-document byte-hash
  ([determinism](determinism.md)) — a fixture whose input this repository did
  not author.
- `surface_goldens.rs`'s `xps-page`, a reviewed-golden surface: one fixed
  page of a solid path with its stroke, a gradient path, a picture path and a
  glyph run in the package's own font part, held byte for byte in both builds
  and listed unreviewed until a person reads it against ECMA-388 11.1, 12.1,
  13.1, 13.2 and 13.5.
- Fuzz targets `xml` and `zip_archive`; the `bounds_ledger.rs` rows for
  every XPS cap, measured against the real packages.
- `crates/tinker-pdf-xml/tests/complexity.rs` — the XML reader held to
  [resource exhaustion](../design/resource-exhaustion.md)'s size-scaling law
  through `Reader::steps`: the work of markup at four times a size is at most
  4.4 times the work at that size, for elements nested deeper, an element of
  more attributes, an element declaring more prefixes with an attribute in
  each, elements nested deeper each declaring a prefix under a root whose two
  bindings every name resolves through, and text of more character
  references. Each read gives back what was written.
