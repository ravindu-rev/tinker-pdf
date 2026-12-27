# PDF/A

Two halves of one standard. **Reading**: `Document::validate_pdfa` answers
"which PDF/A does this file claim to be, and which clauses of that flavour does
it break" with typed findings naming the ISO 19005 clause and the object.
**Writing**: `DocumentBuilder::archival` takes a profile and from then on
refuses what that profile forbids, at the call that would have written it; and
`write::save_archival` saves a document that is there already under a profile,
or says by its clauses why it is none.

Neither half has a boolean. A verdict is a list of findings, a `PdfACoverage`
saying which rule groups ran and what of the document they did not get to,
because a validator that cannot say what it did *not* check is a validator whose
empty answer cannot be read. A refusal is a typed `ArchivalRefusal` carrying its
clause, because `false` alone is a caller told no and not told why.

## What it does

**The flavour comes from the metadata.** ISO 19005 puts the claim in an XMP
packet — `pdfaid:part`, `pdfaid:conformance` for parts 1 to 3, `pdfaid:rev`
for part 4 — and nothing else in a PDF says which flavour it is meant to be.
Both RDF spellings are read, the attribute form and the element form, and the
namespace is checked: PDF/UA declares `pdfuaid:part`, an entirely different
standard's version number, and a reader matching on the local name alone
would read every PDF/UA file as a PDF/A claim.

**Five rule groups, keyed by the machinery they need.** Five and not six
because the annotation rules need no machinery at all — a subtype name, a flag
word, the shape of an `/AP` and four numbers in a `/Rect` are all in the COS
document — so they ride the syntax group rather than counting a reach that
never happens.

- **Syntax** needs only the opened `CosDocument`: the header and its binary
  comment, the trailer's `/ID`, encryption, external streams, forbidden
  filters and actions, part 1's prohibition on a `/Filter` on the catalog's
  metadata stream (6.7.2, in the scope veraPDF's published profile gives it;
  its older wiki statement reads every metadata stream, and that wider
  reading is staged by name), embedded files, `/Perms`, optional content, XFA,
  part 4's constraints on `/Info` and the catalog's `/Version`, and **every
  annotation** — the subtypes each part admits, the `/F` flag word, `/CA`, and
  the presence and shape of an appearance dictionary. An annotation is whatever
  says that it is one, wherever it stands, and whatever a page's `/Annots`
  leads to, for `/Type` is optional (ISO 32000-1 Table 164).
- **Metadata** needs the packet read as XMP ([document model](document-model.md)): its well-formedness; its
  header's `bytes` and `encoding` attributes, which every part forbids (6.7.5,
  6.6.2.1, 6.7.2.1), on the catalog's packet and every page's; the
  eight `/Info` entries ISO 19005-1 6.7.3 pairs with an XMP property, for
  part 1, compared as instants where they are dates; and both halves of the
  predefined-schema rule. **Membership** — every top-level property belongs to
  a predefined schema, or the packet describes it in an extension schema of
  its own, in the `pdfaExtension` markup ISO 19005-1 6.7.8 and ISO 19005-2
  6.6.2.3.2 define, with the entries and the five fixed `pdfa*` prefixes ISO
  19005-2 6.6.2.3.3 requires. **Value type** — a simple value, an array, a
  language alternative or a structure, whichever of RDF's ways it is written
  in: a value with qualifiers is judged as the value (ISO 16684-1 6.4), and an
  element that has both a value and properties as its attributes, which no RDF
  has, as the structure that they make it. Both read **the revision the part cites**: part 1
  the January 2004 XMP specification, parts 2 and 3 the September 2005 one.
  Parts 1 to 3 carry the requirement and **part 4 dropped it**, so neither half
  runs there. Under parts 2 and 3 the catalog's packet may describe a property
  a page's packet uses; under part 1 it may not.
- **Structure** needs the file read a second time with the leniency ladder
  off, and the logical structure tree: the cross-reference table's per-section
  spelling, an indirect object's framing and a stream's extent under 6.1.4,
  6.1.8 and 6.1.7, and **everything conformance level A adds** — `/MarkInfo
  /Marked true`, a `/StructTreeRoot`, every structure element's `/S` resolving
  through the `/RoleMap` to one of the 49 standard types, and every `/Lang` in
  the catalog or on an element being a language identifier the part's own
  reference specification defines. The level A rules run **only for a file
  that claimed level A**, because nothing below it requires any of this.
- **Fonts** needs `tinker-pdf-font` and the content walk: every font embedded
  including the standard 14, the program's format against the key that names
  it, the subset tag's shape, symbolic and non-symbolic `/Encoding`,
  `/CIDSystemInfo` and `/CIDToGIDMap`, the determinable half of the Unicode
  rule, **font metrics** — every drawn code's `/Widths` or `/W` against the
  advance of the glyph the engine's own code-to-glyph mapping selects, for a
  TrueType or CFF program, within a thousandth of an em; a Type 1 program
  and a glyph reached only by 9.6.6.4's closing guess are not judged — and
  a composite font's **encoding CMap** — embedded unless the part
  admits its name (part 1 admits only `Identity-H` and `Identity-V`; parts 2
  to 4 admit Table 118's sixty-one, carried as names and needing none of the
  `cmap-predefined` tables), its `/WMode` agreeing with its program, no
  reference to a CMap off that list (parts 2 to 4), and an embedded CMap's
  character collection the CIDFont's, `/Supplement` included from part 2 on.
  The PDF/UA validator runs this group for a PDF/UA claim
  ([features/pdfua.md](pdfua.md)).
- **Colour** needs `tinker-pdf-color`'s ICC reader and the same walk: the
  output intent's shape, the destination profile's header (version below
  3.0 under part 1 and 5.0 after, an output or monitor class, a grey, RGB or
  CMYK space — read at its fixed offsets, so a profile the transform builder
  refuses is still judged), device colour spaces against that profile's own
  colour space, an `ICCBased` stream's `/N` against its profile's channel
  count and its header against the wider list `ICCBased` admits, the four
  rendering intents, 6.2.4.4's `/Separation` consistency (one name, one
  alternate and one tint transform, compared as objects — direct against
  indirect and compression ignored, as the clause says; each pair of objects
  once however many paths reach it, and one that cannot be finished answers
  "the same" rather than guess, which the verdict says) and its `/DeviceN`
  colorants described, part 1's outright prohibition on transparency — a group,
  a graphics state's soft mask, blend mode or alpha, and an `/SMask` on any
  XObject the pages draw (rule 6.4-2) — and the graphics clause's operator list
  (6.2.10 / 6.2.2): an operator outside ISO 32000-1 Table A.1's seventy-three
  — `PS` among them — is a finding inside `BX`/`EX` or not, naming the page,
  form or appearance stream that used it.

**Machinery is built lazily, and it is counted rather than asserted.** Every
reach past the COS document goes through one counter, so a syntax-only sweep
of a document that embeds a font program leaves the font and colour counters
at zero — and the counter is not vacuous, because it records the one XML parse
a syntax sweep genuinely needs, the flavour claim.

**"Used for rendering" is enforced, not assumed.** Nearly every clause in
ISO 19005 6.3 and 6.2.3.3 opens with that qualifier, and it decides answers: a
form's `/DR` names standard-14 fonts nothing draws with, and a font drawn only
at text rendering mode 3 paints nothing. `pdfa/content.rs` walks the page
contents, the form XObjects they invoke and the appearance streams their
annotations carry, tracking the rendering mode and the selected font through
`q` and `Q` — a font a `gs` selects by reference (8.4.5's `/Font`) as a `Tf`
selects one — and into each form that is drawn (8.10.1). A form that selects no
font shows its text in the one that is selected where it is drawn, and that is
the one it is judged by: what the resources of the stream that selected it have
under the name, whatever the form's own have under it
(`a_form_shows_its_text_in_the_font_it_is_drawn_with`). The font and colour
groups are visitors over the walk. An operator
has the operands the interpreter gives it, every string of a long `TJ` array
among them. A font or a graphics state may be an object of its own or stand in
the resource dictionary itself (7.3.10); each dictionary there is is judged once
either way, and a finding about one that is no object names the page, form or
appearance stream whose content first used it.

**A document is judged to its last page, however many it has**
(`a_long_document_is_judged_to_its_last_page`). A file can have any number of
pages draw one long stream, so each walk of a verdict, over what the pages draw,
over their fonts, over the objects, is held by what it reads and not by how many
pages there are: `MAX_JUDGED_MULTIPLE`, 256 bytes for each byte of the file, a
file of less than 4 MiB having as much as one of that length. What is decoded
counts by its bytes, and each page, annotation, font and object that is looked
at as 256. A document whose pages have their own content is nowhere near it at
any length.

**A verdict that did not get to something says so.** `PdfAVerdict::unreached`
names it, one `Unreached` for each kind there is, with the page or the object
that the rest begins at, and `PdfAVerdict::found_nothing` is false for a verdict
that has any: that no rule was broken in what was read says nothing of the rest.
A walk that is over is one reason. The others are where this engine itself stops:
a stream whose filters do not give all of its data, or that is encrypted and has
nobody's password; a form that is drawn deeper within others than content is run;
an object with more entries than the reader keeps of one; a packet of metadata
with more in it than the reader of XML goes through; a colour space deeper than
eight within others, or two spot colours whose comparison was not finished; and
the rest of a structure tree that is larger than its reader's own bounds. The
verdicts of [PDF/UA](pdfua.md) and [PDF/X](pdfx.md) say the same of themselves.

**The writer refuses at the call.** Under an `ArchivalProfile`,
`add_base_font` and `add_named_font` return false because the standard 14 have
no embedded program; a transparent `/ExtGState` or a form's `/Group` is
refused under part 1; a device colour the destination profile cannot reproduce
is refused on the page and on an image; and `set_info` refuses an entry part 4
has no room for, or a date the generated packet could not restate. At `finish`
the document gains an output intent naming an embedded ICC profile, an XMP
packet generated from the same table that wrote `/Info`, and the `/Lang` level
A asks for — and the header version follows the part.

**An image is written as its part has it.** It keeps its coded bytes where the
part reads them. One behind `/LZWDecode`, which every part forbids, has the same
rows behind `/FlateDecode` and the predictor they had, and so has its soft mask. A
JPEG 2000 image is its file under parts 2 to 4, where that is a JP2 file which
states its colour in one specification and one depth for all its components (ISO
19005-2 6.2.8.3); from any other file, and always under part 1, whose PDF 1.4 has
no `/JPXDecode`, it is its samples, deflated. What no other writing would mend is
refused: more than eight bits a sample and a soft mask under part 1; a device
colour that is not the destination profile's, which a JPEG's frame header and a
JPEG 2000 file's colour specification say of them; samples that would have to go
in as a device's where that specification says they are luminance and colour
differences; and a JPEG 2000 file whose colours are stated in no space that a
reader of `/JPXDecode` has to know (ISO 32000-1 7.4.9).

**A document that is there already is saved under a profile, or refused.**
`write::save_archival` takes an editor, the options of any save and an
`ArchivalProfile`, and answers with the file or with `NotArchival`, every
reason it is none. The file is a rewrite that says of itself what the builder's
does: the profile's output intent, its claim, its language. It is then read
again and held to the part by this build's own validator before it is handed
over, so a file that says it is of a flavour is one that `validate_pdfa` went
through to its end and finds nothing against
(`a_document_that_is_there_is_written_as_each_flavour`,
`every_committed_document_is_written_or_refused_by_its_clauses`).

- **What the builder refuses is refused by the same name and clause.** What of
  it the validator has a rule for is asked of the validator, whose walk knows
  what a page draws with: a font of the standard 14 that only a form's `/DR`
  names, or that a scan's hidden text is in, is none of its (`archival.rs`,
  `refusal_of`). What `PDFA_STAGED` says that the validator does not run is
  read beside it: the names and the orders of the layers' configurations, an
  image's depth under part 1, a JPEG 2000 file's colours, a file in the file,
  and at level A the language and a page that shows something and has no part
  in the structure
  (`every_refusal_of_the_builder_has_a_twin_on_a_document_that_is_there`). A
  page that shows nothing, or only what it marks as an artifact, needs none
  (`a_page_that_shows_nothing_of_the_document_needs_no_tag`).
- **What else is found is there too**, as the validator's findings
  (`NotArchival::findings`): a forbidden action, an annotation without a look,
  a property of the metadata that nothing describes. Nothing is left out of a
  document to have it conform; making one conform is another matter
  ([ROADMAP](../ROADMAP.md) row SD-02).
- **What was not judged is no claim.** A file that the validator, or what is read
  beside it, did not get to the end of is refused by what that is
  (`NotArchival::unreached`), though nothing is known against it
  (`a_claim_that_was_not_judged_to_its_end_is_not_handed_over`).
- **What the builder writes another way the save does too**: a stream behind
  LZW or Brotli is behind Flate, every byte of it the same
  (`a_stream_behind_a_filter_that_no_part_has_is_behind_flate`), and a JPEG
  2000 image that the part does not have as its file is its samples
  (`a_jpeg_2000_image_is_its_file_or_its_samples`).
- **A part goes before the options.** The version is the part's, or the later
  one that the document says it is of and the part has; there is no object
  stream under part 1, no coding but Flate, no line of an object that ISO 19005
  has on two, no update, and nothing that the document does not lead to. A save
  that is asked to encrypt is refused.
- **What the document says of itself stays.** Its own packet is read, and every
  property of it but the claim is in the file's, in the words it had, what is no
  XMP with it, each node
  with the namespaces it is in (`pdfa/xmp_joined.rs`); one that `/Info` states
  too stays where the two agree, and is `/Info`'s where they do not. An output
  intent for another purpose than PDF/A's stays where it is for the same
  device, sharing the one destination profile that a file has (6.2.2), and goes
  where it is for another. Under part 4 an information dictionary that has the
  date of the last change alone goes into the packet, where the catalog has no
  `/PieceInfo` for it to stand beside
  (`what_the_metadata_says_beside_the_claim_stays`,
  `an_output_intent_for_another_purpose_stays_where_it_is_for_the_same_device`).

A save that is refused leaves the editor as it was, whatever its passes had
done.

So a PDF/A is made of picture files of any format with `add_image_pages`
([creation](creation.md), *Pages from pictures*). A page with a side of more than
14 400 points is of larger units under parts 2 to 4: parts 2 and 3 limit the sides of
a page's boxes to 3 to 14 400 units (6.1.13), however large its `/UserUnit` has them,
and part 4 has no such limit. Under part 1, whose PDF 1.4 has no `/UserUnit`, the
picture is refused (`ImagePagesProblem::PageSize`). At level A a picture's page has
to say what it shows, which no file does: the caller draws it, with
`PageBuilder::tagged_with` and a `Figure` tag of that alternate text around
`PageBuilder::image`.

## API

```rust
use tinker_pdf::write::{save_archival, SaveOptions};
use tinker_pdf::{
    ArchivalLevel, ArchivalPart, ArchivalProfile, DeviceSpace, Document,
    DocumentBuilder, ImagePages, PdfACoverage, PictureFile,
};

// Reading.
let verdict = Document::open(bytes)?.validate_pdfa();
if verdict.found_nothing() && verdict.coverage.is_complete() {
    // Both halves, always: nothing found by a partial validation means
    // "nothing that ran was broken".
}
for unreached in &verdict.unreached {
    println!("not judged: {unreached}");   // "what page 12 and those after it draw"
}
// The cheap sweep, which parses neither a font program nor an ICC profile.
let syntax = document.validate_pdfa_with(PdfACoverage::SYNTAX);
// The same verdict, and what reaching it did.
let (verdict, stats) = document.validate_pdfa_counted(PdfACoverage::IMPLEMENTED);

// Writing.
let profile = ArchivalProfile {
    part: ArchivalPart::Two,
    level: Some(ArchivalLevel::B),
    // Mandatory, and the caller's statement: here the engine's own sRGB
    // profile, computed from IEC 61966-2-1 (docs/design/icc.md, RC-19).
    destination_profile: tinker_pdf::SRGB_PROFILE.to_vec(),
    destination_space: DeviceSpace::Rgb,
    output_condition: "sRGB IEC 61966-2-1".to_string(),
    language: None,                        // required at level A
};
let mut builder = DocumentBuilder::archival(profile.clone());
assert!(builder.add_embedded_font(b"F1", b"Face", &program));
// A page for each picture of a file, a TIFF of scans for one.
builder.add_image_pages(&PictureFile::read(&scans)?, &ImagePages::default())?;
let bytes = builder.finish_archival()?;

// A document that is there: the file, or every reason with its clause.
match save_archival(&mut document.editor(), &SaveOptions::default(), &profile) {
    Ok(saved) => std::fs::write("archived.pdf", saved.bytes)?,
    Err(not) => eprintln!("{not}"),        // `not.refusals`, `not.findings`, `not.unreached`
}
```

`tpdf check --pdfa` runs the same validator over files on the command line, prints
what of a file it did not get to beside what it found, and exits by verdict: a file
that was not judged to its end is one that failed.

`validate_pdfa_counted` returns `validate_pdfa_with`'s verdict and a `Stats`
([rendering](rendering.md) names the counters). Each rule that reads every page
walks the page tree for itself, and `page_walks` counts each walk: the
annotation rules' and part 1's rule on annotation colours; the packet header
rule's and parts 1 to 3's predefined-schema rule's; the structure tree's
binding, at level A; the width rule's and the embedding rules' walks of every
content stream; and the colour group's operator scan and group spaces, parts 2
to 4's blending spaces, part 1's transparency rule and part 4's page-level
output intent; `page_nodes_visited` counts the nodes each walk reads. The width
rule's scope counts the fonts it reads and the glyph it selects for each
distinct code with a stated width. `streams_decoded` counts each stream a rule
decodes: the XMP packet, read for the claim on every validation and again by the
packet header rule, and every page's own packet, one that several pages have
once; each walk's content streams; the font programs the width rule reads for
its metrics and its scope for its selections, and the embedding rules for their
parse; and the output intents' and the colour spaces' ICC profiles.

## Refused by name

| What | Typed variant | Why (one line) | See |
| --- | --- | --- | --- |
| `add_base_font` / `add_named_font` under a profile | `ArchivalRefusal::UnembeddedFont` | ISO 19005 has no standard-14 exception: a file whose appearance depends on a face the reader happens to own is what the standard exists to prevent | 6.3.4 |
| A transparent `/ExtGState`, a form `/Group` or an image's own soft mask under part 1 | `ArchivalRefusal::Transparency` | part 1 admits no transparency at all, so the alpha, the blend mode, the soft mask of either and the group are each refused | 6.4 |
| A device colour the destination profile cannot reproduce | `ArchivalRefusal::DeviceColour` | `DeviceRGB` under a CMYK output intent is a colour nobody can reproduce; grey is admitted under any, being a value on the neutral axis | 6.2.3.3 |
| An image of more than eight bits a sample, under part 1 | `ArchivalRefusal::SampleDepth` | its `/BitsPerComponent` is 1, 2, 4 or 8, PDF 1.4 having no other, and in fewer bits its samples would be others | 6.2.4 |
| A JPEG 2000 image that is not taken as its file and whose file says that its samples are of no device, sYCC for one; one whose colours are stated in no space that a reader of `/JPXDecode` has to know, CIEJab for one; and one of another number of colours than one, three or four | `ArchivalRefusal::ImageColour` | an image dictionary has no name for such samples, and as a device's they would be drawn in other colours; and what a reader need not know it need not draw | 6.2.4 |
| An `/Info` entry other than `/ModDate`, under part 4 | `ArchivalRefusal::InfoEntry` | ISO 19005-4 leaves the document information dictionary one entry | 6.1.3 |
| An `/Info` date this crate's own parser cannot read | `ArchivalRefusal::InfoEntry` | 6.7.3 requires the dictionary and the packet to agree, and a date nobody can parse has nothing to agree with | 6.7.3 |
| A conformance level the part does not define, or none where the part requires one | `ArchivalRefusal::LevelNotInPart`, `LevelMissing` | part 4 is the only part where declaring no level is correct | 6.7.11 |
| Level A with an untagged page or no natural language | `ArchivalRefusal::UntaggedPage`, `LanguageMissing` | level A *is* a tagged structure tree with a stated language; claiming it without one would be the claim this profile exists to make honest | 6.8.2, 6.8.4 |
| A profile with no destination profile bytes | `ArchivalRefusal::DestinationProfileMissing` | the device a document is for is the caller's statement, with no default and no `Option`; `tinker_pdf::SRGB_PROFILE`, computed from IEC 61966-2-1 ([icc](../design/icc.md), RC-19), is the one to state for sRGB, and the ICC's own files stay out ([THIRDPARTY.md](../../THIRDPARTY.md), NG-03) | 6.2.2 |
| `add_layer` under part 1 | `ArchivalRefusal::OptionalContent` | part 1 forbids `/OCProperties` outright; parts 2 to 4 admit layers, and the builder writes the `/Name` on the default configuration ISO 19005-2 6.9 asks of every configuration | 6.1.13 |
| A configuration of the layers with the name of another (`add_layer_configuration`), under parts 2 to 4 | `ArchivalRefusal::LayerConfigurationName` | every configuration has a `/Name` that no other has; `/D`'s is `Default`. The configuration is not added | 6.9 (parts 2 to 4) |
| An order of the layers that leaves one out (`set_layer_order`, `NewLayerConfiguration::order`), under parts 2 to 4 | `ArchivalRefusal::LayerOrder`, by `finish_archival` | an `/Order` that is there names every group of `/OCGs`, which is known once no more layers come | 6.9 (parts 2 to 4) |
| A placed page ([creation](creation.md)) that draws text in a font with no embedded program, in a device colour the destination profile cannot reproduce, or under part 1 with transparency, in a layer or in an image of more than eight bits a sample | `add_placed_page` returns `None`, nothing is registered, and each reason is the refusal the rows above give it | the page is read through every form, tile, glyph procedure and graphics state it draws with. What else its part asks of it, of its embedded fonts' metrics for one, is its own document's to meet: a page of a document that conforms does | 6.2.3, 6.2.4, 6.3.4, 6.4, 6.1.13 |
| A `/DeviceN` naming a spot colour its `/Colorants` does not describe, under parts 2 to 4 | `ArchivalRefusal::UndescribedColorant` | ISO 19005-2 6.2.4.4 asks an entry of every spot colour — every colorant but `/None` and DeviceCMYK's four process names — so a reader rendering one ink alone knows what it looks like | 6.2.4.4 (parts 2 to 4; part 1 has none) |
| An associated file (`associate_file`, `Tag::associated_file`) under parts 1, 2 or 4 | `ArchivalRefusal::AssociatedFile` | part 1 forbids embedded files; part 2, and part 4 without level F, require the embedded file itself to conform (veraPDF's rules 6.8-5, 6.9-3), which nothing here checks of a caller's bytes; part 4 level F asks for an `/EmbeddedFiles` tree (6.9-5) this writer does not keep. Part 3 admits them, and they are written | 6.1.11 (part 3 admits them) |
| A save under a profile that is asked to encrypt the file | `ArchivalRefusal::Encrypted` | no part has an encrypted file, and a file that is not would not be what was asked for | 6.1.3 |
| A document of PDF 2.0, saved under parts 1 to 3 | `ArchivalRefusal::LaterVersion` | a file of those parts says that it is of 1.0 to 1.7; what 2.0 brought, text strings in UTF-8 for one, is in the document still, and saying an earlier version would not take it out. Part 4 is of 2.0 | 6.1.2 |
| A document whose metadata cannot be read to its end, saved under a profile | `ArchivalRefusal::UnreadableMetadata` | what it says could not be kept beside the claim, and leaving it out is the caller's to decide (`set_xmp_metadata`) | 6.7.2 |
| A second `/Separation` of one colorant with another alternate or tint transform, under parts 2 to 4 | `ArchivalRefusal::InconsistentSeparation` | 6.2.4.4 makes every `/Separation` array of one name agree on both, compared as the objects written; the builder remembers each colorant's first spelling, since a page begun earlier still draws with it | 6.2.4.4 (parts 2 to 4) |

## Coverage against the corpus

The census scores the validator against the veraPDF corpus's own
annotations — each fixture's name carries `-pass-` or `-fail-` and its
directory the clause — over the files that are tests **of PDF/A**: the
`PDF_A-*` suites and the Isartor files, the original PDF/A-1b conformance
suite. The corpus's PDF/UA, TWG and ISO 32000 fixtures make no PDF/A claim,
and scoring them would measure the measurement.

Every disagreement has a row in `crates/tinker-pdf/tests/pdfa_ledger.tsv`
carrying a class — our bug, a staged rule, or a reading — and a **mandatory
reason**; a row without one is refused by the reader that loads the file, and a
row whose subject no longer disagrees fails as stale. `PDFA_STAGED` names
every rule this build knows it does not run, each with its clause and what it
is waiting for, and a `staged` ledger row has to point at one. A rule that
does not run reports nothing, so a `staged` row covers a failing file nothing
caught and never a conforming file this build reported; only a `bug` or a
`reading` row covers that, and a `staged` row with no uncaught failure under
it is stale. Each false positive prints beside its path with every finding's
clause, object and kind, and each stale row prints the failing files under it
with what this build reported on each, the evidence a stale row is judged on.

One `pass` fixture is a recorded **reading**: ISO 19005-1 6.1.2 says the
header consists of `%PDF-1.n`, the fixture carries `%PDF-2.0`, and this build
reads the clause literally.

The predefined schemas' value types are read in two halves: the shape tells
`rdf:Bag`, `rdf:Seq` and `rdf:Alt` apart rather than collapsing them to one
array, and the value reads a property's text against the grammar the XMP
specification prints for its declared type — `Integer`, `Real`, `Boolean` and
`Date`, and no others. Those four are what the corpus exercises. What stays
staged is the types nothing in the corpus exercises — `Rational`, `URI`,
`URL`, `GPSCoordinate`, `XPath`, `Locale`, `MIMEType`, `ProperName`,
`AgentName`, `RenditionClass` and a structure's own fields — because a grammar
written against no test is a guess, and a guess that is too strict reports
conforming files.

One property's value is left unread on purpose. September 2005 p. 41 declares
`xmp:Rating` a `Closed Choice of Integer`, and `6-6-2-3-1-t07-pass-m` writes
`1.0` into it and is annotated **conforming** with no failing twin. Where two
published sources disagree and one of them is a conformance suite calling a
file conforming, this build does not report it — the same rule admits
`xmpMM:InstanceID` under part 1, and it is one property wide.

## Verified

`crates/tinker-pdf/tests/` carries one file per rule group, each built on the
same discipline: a conforming baseline, one change per test, exactly one
finding of exactly one kind asserted by kind, and a **near-miss twin** that
must not fire. `pdfa_syntax.rs`, `pdfa_fonts.rs`, `pdfa_colour.rs`,
`pdfa_metadata.rs`, `pdfa_annotations.rs`, `pdfa_structure.rs`,
`pdfa_logical.rs` and `pdfa_flavour.rs` are the reading half; `pdfa_writer.rs`
is the writing half, of the documents that are built under a profile and of
those that are saved under one, and judges every fixture twice — by the full
validator with complete coverage, and by the strict structural validator in
`tinker-pdf-cos`, which reads bytes rather than the object graph and was
written for the writer rather than for PDF/A.

The predefined-schema rule is the one whose failure mode is reporting a
*conforming* file — it judges every property of every packet rather than
waiting to be reached — so every one of its fixtures has a twin that must stay
silent. The membership half is sharper still, because it reports a property
rather than a spelling: its twins are a packet whose extension schema
describes the property, a packet under the part whose revision defines it, and
the schemas ISO 19005 defines for itself, which every conforming file carries
and no XMP revision names.

The level A rules are the second such group, and two of their twins are not a
spelling at all but a **level**: the same broken bytes claiming `B`, and the
same claiming part 4, are silent, because a rule that ran below level A would
report every untagged PDF/A-1b in existence. The others are the pairs the
corpus itself draws — a custom structure type with the `/RoleMap` entry that
explains it against the same type without one, an identity `/RoleMap` entry on
a standard type against one on a custom type, `/Lang ()` and
`/Lang <FEFF0065006E002D00470042>` against the same hex encoding around
Cyrillic, and `en-12` reported under part 1 and admitted under parts 2 and 3.

`pdfa_ledger.rs` is the census, which walks the fetched corpus and asserts in
both directions that the ledger accounts for every disagreement. It runs
locally over the corpora `cargo xtask corpus-fetch` fetches, with
`TINKER_CORPUS` set.

## What is lost, and it is real

**Nothing outside this repository ever validates a file this engine wrote**
(ruling 13, [rulings](../rulings.md)). The corpus annotations are a published
statement about *other people's* files; there is no equivalent for ours. So
the writer is checked by the same rule table that would also accept its
mistakes, and the near-miss twins narrow that without closing it: a twin fails
against the table its fixture passed, so a clause this build reads wrongly is
read wrongly in both directions and the pair agrees with itself.

The corpus is where that asymmetry breaks, and only for files somebody else
made. It is why the census, and not the writer suite, is the honest measure of
how much of ISO 19005 this build understands, and why a document the writer
produces is reported as *"this validator and the structural one find nothing"*
rather than as *"it conforms"*.

Two limits, named rather than discovered:

- **A defect that exists only in the bytes is invisible to a rule engine that
  reads the object graph**, and the readable half of that family is the
  structure group's. `PdfACoverage::structure` runs the strict structural
  validator and reports its **structure tier** under ISO 19005's own clauses:
  the cross-reference table's per-section spelling under 6.1.4, an indirect
  object's framing under 6.1.8, and `/Length` against where `endstream`
  actually is under 6.1.7. It is a group of its own, and off in
  `PdfACoverage::SYNTAX`, because it parses the file a second time with the
  leniency ladder off — which is machinery a syntax-only sweep must not build.

  What it deliberately does **not** report is as much the point. A repair is a
  statement about this reader rather than about the file. ISO 19005 requires no
  linearization at all. The header and the trailer already have rules in the
  syntax group, and one defect reported twice under one clause is worse than
  once. And five defect kinds are refused a clause, `StreamDoesNotDecode` and
  `FreeHeadMissing` among them, each with its reason in `pdfa/structure.rs`.

  What is staged here is what nothing in the tree reads: hexadecimal
  string syntax, and the EOL markers around `obj` and `stream`. Implementation
  limits are staged for a different reason and keep their own row.
- **Level A is validated in the structure group, except where the clause lives
  in a content stream.** The group reports under 6.8.2.2 / 6.7.2.2,
  6.8.3.3 / 6.7.3.3, 6.8.3.4 / 6.7.3.4 and 6.8.4 / 6.7.4. A `/Lang` written
  only inside a marked-content property list in a page's content stream, as
  `6-8-4-t01-fail-c` and `6-7-4-t01-fail-c` write theirs, is not read: reading
  it needs `pdfa/content.rs`'s walk — the font and colour groups' machinery,
  which this group is deliberately not a third consumer of. `PDFA_STAGED`
  carries the refusal.

  Level A's own font rule, 6.2.11.7.3, is staged for a harder reason: a
  character mapped into a Unicode Private Use Area needs an `/ActualText`
  **for that character**, and fixtures carry one for a *different* character
  in the same run. Deciding that is the code-to-glyph mapping of every code a
  `Tj` drew, correlated with the marked-content sequence it was drawn inside,
  which is the interpreter rather than a tokenizer.

The design and its milestones are in [design/pdfa.md](../design/pdfa.md).
