# Image extraction as files

`Page::images()` lists each image a page draws with its decoded samples, its
colour space and its masks, and `tpdf images --out` writes those samples raw.
This design hands an image out as a **file** a reader opens (ROADMAP row
FT-29): an image a codec coded leaves as that codec's own file, the bytes the
stream holds passed through — JPEG, JPEG 2000, a fax wrapped in a TIFF, JBIG2
as a stand-alone file — and every other image leaves as a PNG at its own
depth, its palette, its ICC profile and its soft mask carried, nothing
colour-converted; what a file cannot carry is named, never dropped in silence;
and each placement of an image is given its effective resolution. Each mapping
is read from its clause: ISO 32000-2 for what a stream and an image dictionary
say, TIFF 6.0 for the fax's wrapper, ITU-T T.88 Annex D for JBIG2's file, and
ISO/IEC 15948 for PNG.

## Scope

- **Which images pass through** as their codec's input, and into which file
  (FT-29.3 to FT-29.5): JPEG, JPEG 2000 as a JP2 file or a bare codestream,
  CCITT inside a TIFF, JBIG2 as a T.88 Annex D file.
- **Which become PNG** and how (FT-29.2, FT-29.6): each space and depth,
  palettes and `tRNS`, `iCCP`, the `/SMask` as alpha, `/Decode`, stencil and
  colour-key masks, inline images.
- **What is refused by name**, and what a file cannot carry, named beside it.
- **Each placement's resolution** and `/UserUnit` (FT-29.7).
- **The facade call** and **`tpdf images`'s flag and file names** (FT-29.5,
  FT-29.8).
- The fingerprint and the speed row (FT-29.9, FT-29.10).

## Non-goals

- **Colour conversion.** No colour space is evaluated anywhere here: an image
  in a space a PNG cannot hold unconverted is refused, and a file that cannot
  carry a calibration says so rather than computing one.
- **Re-encoding a coded image.** A JPEG is not decoded and written again; it
  passes through or is refused, never transcoded.
- **The images FT-28 adds to the listing** — in tiling cells, soft-mask groups
  and annotation appearances — beyond what they are once listed: every listed
  image is handled alike.
- **Writing an image into another PDF.** Extraction only.

## Design

### The call

`Page::image_file(position) -> Result<ImageFile, ImageFileRefusal>` and
`Page::image_files() -> Vec<Result<ImageFile, ImageFileRefusal>>`, `position`
an image's place in `Page::images()`'s list and the second answering every
image of the list from one walk. An image is read again for its file — an
XObject through `CosDocument::stream_image_input`, an inline image through the
walk that met it — so `Page::images()` keeps no bytes it does not already
keep.

```rust
pub struct ImageFile {
    pub kind: ImageFileKind,          // Jpeg, Jp2, Jpf, J2c, Tiff, Jbig2, Png
    pub bytes: Vec<u8>,
    pub not_carried: Vec<NotCarried>, // what the image dictionary says that the file does not
}
pub enum ImageFileKind { Jpeg, Jp2, Jpf, J2c, Tiff, Jbig2, Png }
```

`ImageFileKind::extension()` gives `jpg`, `jp2`, `jpf`, `j2c`, `tif`, `jb2`
and `png`. `NotCarried` names, one variant each, a `/Decode` other than the
file's own reading of its samples — the default, and for a JPEG of four
components under Adobe's marker, whose file holds the complement of its ink
(ISO/IEC 10918-6, 6.5.3), `[1 0]` for each —, a `/ColorSpace` the file's own
does not state, an `/SMask`, a `/Mask`,
a calibration (`/CalGray`, `/CalRGB`), a `/Matte`, a `/ColorTransform` in
`/DecodeParms`, and a stencil's paint (an image mask's colour is the page's).
A file with a non-empty `not_carried` is still the right bytes for what it
carries; the list is what a caller re-applies to draw it as the page does
(ruling 10).

### Which route

The image's **last filter** decides (7.4): the codec filter, if it is one, is
the codec whose input passes through, and every filter before it is undone
first, with decryption, which is exactly what `stream_image_input` hands a
codec.

| Last filter | Route | File |
| --- | --- | --- |
| `/DCTDecode` (7.4.8) | pass through | JPEG, `.jpg` |
| `/JPXDecode` (7.4.9) | pass through | a JP2 file `.jp2`, a JPX file `.jpf`, a codestream `.j2c` |
| `/CCITTFaxDecode` (7.4.6) | pass through, wrapped | TIFF, `.tif` |
| `/JBIG2Decode` (7.4.7) | pass through, framed | JBIG2, `.jb2` |
| none, or `/FlateDecode`, `/LZWDecode`, `/BrotliDecode`, `/RunLengthDecode`, `/ASCIIHexDecode`, `/ASCII85Decode` | the decoded samples | PNG, `.png` |

**JPEG** passes through as the bytes 7.4.8's codec reads, a JFIF or Adobe file
as it stands. **JPEG 2000** passes through likewise: a stream that opens with
the JP2 signature box is a file of the JP2 family, `.jp2`, or `.jpf` where its
file-type box's brand is `jpx ` (ISO/IEC 15444-2's extension); one that opens
with the SOC marker is a codestream, `.j2c`. A `/ColorSpace` the image
dictionary states over the JP2's own colour specification (7.4.9 lets it
override) and `/SMaskInData` are named in `not_carried`, as is a JPEG's
`/Decode` other than its file's own.

### A fax as a TIFF (FT-29.3)

A `/CCITTFaxDecode` image's data is wrapped whole, as one strip, in a TIFF 6.0
file, little-endian (`II`), one image file directory with its entries in
ascending tag order. The map is the inverse of `tiff_embed.rs`'s, which reads a
TIFF's CCITT strip into these same parameters:

| `/DecodeParms` (Table 11) | TIFF |
| --- | --- |
| `/K` negative | `Compression` 4 (§11, T.6), `T6Options` 0 |
| `/K` 0, `/EncodedByteAlign` true, `/EndOfLine` false | `Compression` 2 (§10, modified Huffman: each row byte-aligned, no EOL) |
| `/K` 0 otherwise, or positive | `Compression` 3 (§11, T.4), `T4Options` bit 0 set where `/K` is positive (two-dimensional coding), bit 2 where `/EncodedByteAlign` is true and no EOL in the data ends inside a byte |
| `/BlackIs1` | `PhotometricInterpretation` 1 (`BlackIsZero`) where true, 0 (`WhiteIsZero`) where false; a `/Decode [1 0]` on the image flips it once more |
| `/Columns` | `ImageWidth`, which must equal the image's `/Width` |
| `/Rows`, or the image's `/Height` where `/Rows` is 0 | `ImageLength` and `RowsPerStrip` |

`BitsPerSample` 1, `FillOrder` 1, one `StripOffsets` and `StripByteCounts`,
and `XResolution` and `YResolution` the image's first placement's resolution
(below) as a `RATIONAL` over 1000, `ResolutionUnit` 2, inches — 72 where the
image has no placement with one. `/EndOfBlock` and `/DamagedRowsBeforeError`
say how a decoder meets the data, not what it shows, and are not written. A
parameter set a TIFF cannot state is refused by name,
`ImageFileRefusal::Fax(reason)`: a negative `/K` with `/EncodedByteAlign` or
`/EndOfLine` true, which `T6Options` cannot say, and a `/Columns` that is not
the image's `/Width`. `tiff_image` reads the file back as the same
`/CCITTFaxDecode` bytes, `/K`, geometry and polarity, which FT-29.5 holds.

### JBIG2 as a stand-alone file (FT-29.4)

A PDF embeds JBIG2 in T.88's embedded organisation, which carries no file
header, no end-of-page and no end-of-file segment (7.4.7), and may keep a
page's shared segments in `/JBIG2Globals`. The file is Annex D's sequential
organisation:

1. the file header as D.4 lays it out: the eight-byte identification string,
   the flags byte with bit 0 set (sequential) and bit 1 clear (the page count
   is known), and a page count of 1;
2. the globals stream's segments, unchanged, so that every segment the page
   refers to comes before it;
3. the image stream's segments, unchanged;
4. an end-of-page segment (type 49) for the page the stream's page information
   segment is associated with, and an end-of-file segment (type 51), each with
   no data, numbered one and two past the largest segment number the two
   streams hold.

`decode` of the file with no globals equals `decode` of the stream with them,
and the file holds the stream's bytes unchanged after the header and the
globals, which FT-29.4 holds; `jbig2.rs`'s `segments` already reads a file with
the header. A `/Decode [1 0]` is named in `not_carried`: T.88 has no
photometric of its own, and 7.4.7 reads its 1 as black.

### The PNG route (FT-29.2, FT-29.6)

The samples are `PageImage::samples` as the listing holds them — `/Decode`
unapplied — at their own depth, in the colour type ISO/IEC 15948's Table 11.1
permits for them; `png_encode` grows every colour type and depth that table
permits (fifteen pairs) and an `iCCP` chunk (11.3.3.3), and `Bitmap::to_png`'s
eight-bit path writes the bytes it writes today.

| Space | PNG | Note |
| --- | --- | --- |
| `/DeviceGray`, `/CalGray`, `/ICCBased` of 1 component | greyscale (type 0) at 1, 2, 4, 8 or 16 bits | an ICC profile as `iCCP`; a calibration named |
| `/DeviceRGB`, `/CalRGB`, `/ICCBased` of 3 | truecolour (type 2) at 8 or 16 bits; at 1, 2 or 4 bits each sample `v · 255 / (2^b − 1)` at 8, exact on the unit interval | as above |
| `/Indexed` over a base above | indexed (type 3) at 1, 2, 4 or 8 bits, its lookup table as `PLTE` (11.2.3), a grey base's entries as equal triples | the base's profile as `iCCP` |
| `/DeviceCMYK`, `/Lab`, `/ICCBased` of 4, `/Separation`, `/DeviceN`, and `/Indexed` over one of them | refused, `ImageFileRefusal::Space(name)` | a PNG holds grey and RGB alone, and converting is a colour evaluation |

- **The soft mask as alpha.** An `/SMask` image whose width, height and depth
  are the image's, at 8 or 16 bits, is written as the alpha of a greyscale or
  truecolour image with alpha (types 4 and 6), its samples as the listing holds
  them. Any other `/SMask` — another size, another depth, over a palette (whose
  `tRNS` is a value a palette entry, not a pixel), or carrying `/Matte` — is
  named in `not_carried`, and the soft mask is an image of its own a caller can
  write.
- **A colour-key `/Mask`** (8.9.6.4) becomes `tRNS` (11.3.2.1) where it says one
  thing: for a palette, alpha 0 for every index its range holds and 255 for the
  rest; for grey or RGB, the one colour where every component's range is a
  single value. A range of colours is named in `not_carried`, as is a stencil
  `/Mask` image.
- **An image mask** (`/ImageMask true`) is a 1-bit greyscale PNG of its
  samples, its paint — the page's fill colour — named.
- **`/Decode`**: the samples are the stream's, which is what the PNG's must
  equal; a `/Decode` other than each component's default is named.
- **An inline image** (8.9.7) takes the same routes, its codec input the bytes
  between `ID` and `EI` through its leading filters.
- An image the listing refused (`PageImage::refused`) is refused again here,
  `ImageFileRefusal::Undecoded`, with the listing's reason.

### Resolution (FT-29.7)

A placement draws the image's unit square through its matrix `[a b c d e f]`
(8.9.5.2), so its `x` axis is drawn `√(a² + b²)` units long and its `y` axis
`√(c² + d²)`: the square root of a sum of squares, which IEEE 754 pins, and
not `hypot`, which it does not (ruling 4). A unit of default user space is
`/UserUnit` seventy-seconds of an inch (7.7.3.3, the page object's entry, 1 by default), so the
placement's **effective resolution** is `Width · 72 / (√(a² + b²) · u)` samples
an inch along the image's own `x` and `Height · 72 / (√(c² + d²) · u)` along
its `y`, `u` the page's `/UserUnit`. A placement whose axis is degenerate, or
whose numbers are not finite, has none. A turned, skewed or mirrored placement
is measured along the image's own axes, which is what a sample's size on the
page is.

`PageImage::resolutions: Vec<Option<(f64, f64)>>`, one per placement. One
function, `images::placement_axes`, computes the two lengths for both this and
`recode.rs`'s `Shortest`, which today takes `hypot`; `recode.rs` passes the
page's `/UserUnit` too, so its resolution cap is a physical resolution on every
page — a page with a `/UserUnit` of 1, which every fixture of its tests is, is
recoded as before.

### `tpdf images`

`tpdf images --out DIR --files` writes each image as the call hands it, named
`<stem>-pNNNN-NNN.<extension>` — the page from 1 in four digits and the image's
position from 0 in three, the names `--out` already gives its raw files — so
`--out` alone writes exactly what it writes today. A refused image is named
under its line, `    no file: <reason>`, each item of `not_carried` under it,
`    not carried: <what>`, and each line gives its placements' resolutions,
`    placement N: X × Y samples per inch`. A wrapper with no logic of its own
(ruling 11).

## Milestones

1. **FT-29.2, the PNG encoder.** Exit: `png/encode/tests.rs`
   `every_table_11_1_pair_round_trips_at_its_own_depth` and
   `an_iccp_chunk_carries_the_profile`; the existing encoder tests and
   `png_output.rs` pass unchanged.
2. **FT-29.3, the fax's TIFF.** Exit: `tiff/tests.rs`
   `a_fax_wrapped_in_a_tiff_decodes_as_the_fax` (`/K` below, at and above zero,
   byte-aligned and not, both polarities, the strip byte for byte) and
   `a_fax_a_tiff_cannot_state_is_refused`.
3. **FT-29.4, the JBIG2 file.** Exit: `jbig2/file.rs`'s
   `a_stand_alone_file_decodes_as_its_embedded_stream` and
   `a_written_file_header_is_annex_ds`.
4. **FT-29.5, the call's pass-through.** Exit: `image_files.rs` (new)
   `a_coded_image_passes_through_byte_for_byte`: a JPEG, a JP2 and a bare
   codestream, a G3 and a G4 fax and a JBIG2 image split between its stream and
   `/JBIG2Globals`, as XObjects and inline where 8.9.7 allows, each file the
   codec input byte for byte and decoding to `PageImage::samples`, the fax's
   TIFF read back by `tiff_image` as the same parameters; a JPEG under a
   `/Decode [1 0 1 0 1 0 1 0]` names it in `not_carried`.
5. **FT-29.6, the PNG route.** Exit: `image_png.rs` (new)
   `samples_leave_as_png_at_their_own_depth` (grey at 1, 2, 4, 8 and 16 bits,
   RGB at 8 and 16, indexed, ICC-based, soft-masked, colour-keyed), a CMYK and a
   `DeviceN` image refused by name, and a soft mask of another size named.
6. **FT-29.7, resolution.** Exit: `page_images.rs`
   `each_placements_resolution_is_its_matrixs` (axis-aligned, rotated, skewed,
   mirrored, in a form, on a page with `/UserUnit 2`), a degenerate placement
   with none; `recode.rs`'s tests pass unchanged.
7. **FT-29.8, `tpdf images`.** Exit: `tools/tpdf/src/images.rs`
   `each_image_is_written_as_a_file_a_reader_opens`; the five existing tests
   pass unchanged.
8. **FT-29.9, the fingerprint.** Exit: `determinism.rs`
   `image_files_are_stable_across_targets`, in the roster, on Linux, Windows
   and `wasm32-wasip1`.
9. **FT-29.10, the speed row.** `write a page's images as files` in MS-04's
   encode group, over a generated page of a JPEG, a G4 fax, a JBIG2 image and
   soft-masked 16-bit RGB samples. Exit: `xtask/src/bench.rs`'s
   `the_committed_baseline_agrees_with_the_tree` holds it in the bench file
   and `baseline.json`, and `bench_inputs.rs`'s
   `the_page_of_images_leaves_as_a_file_of_each_kind` holds the page.

## Risks

| Risk | Mitigation |
| --- | --- |
| A passed-through file reads otherwise than the page draws it | Every key of the image dictionary the file cannot carry is named in `not_carried`, and the bytes are the codec's own input, which the page decoded too |
| A fax wrapped with the wrong polarity or coding | The map is the inverse of `tiff_embed`'s, and FT-29.3 and FT-29.5 read every case back through the TIFF reader |
| A JBIG2 file a reader cannot open | The file is Annex D's sequential organisation, and FT-29.4 decodes it with no globals against the embedded stream with them |
| A PNG that changes the samples | Samples leave at their own depth as the listing holds them; only RGB under 8 bits is widened, exactly, because Table 11.1 has no such type |
| The resolution moves `recode.rs` | One function for both, the same lengths by `sqrt` where `hypot` was; a page with `/UserUnit` other than 1 is recoded by its physical resolution, as 8.3.2.3 and 7.7.3.3 measure a unit, and every existing test, at 1, is unchanged |
| A space the PNG cannot carry | Refused by name; converting it would be an evaluation this design does not make |
