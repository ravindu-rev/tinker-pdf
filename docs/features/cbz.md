# CBZ

A `.cbz` — a ZIP of page images — opens as an ordinary `Document`. There is no
comic-shaped branch below the facade: at open the archive is synthesised into a
real PDF, serialised by this repository's own writer and parsed straight back
by the same parser every real PDF goes through, so `Document::cos()` still
returns a borrow and every existing capability — cancellation, typed warnings,
`RenderOptions::at_dpi`, bounded painting — arrives for nothing rather than
being wired a second time. The archive itself is read by `tinker-pdf-zip`, a
leaf crate that knows APPNOTE 6.3.10 and nothing else (ruling 8,
[rulings](../rulings.md)).

## What it does

**The sniff.** `PK\x03\x04` is tested at offset zero and nowhere else, so a
PDF that happens to carry those four bytes inside a stream — an attachment, a
compressed object, a font program — stays an ordinary PDF. RAR
(`Rar!\x1A\x07`), 7z and tar (`ustar` at offset 257, where POSIX 1003.1 puts
it) are recognised at fixed positions too, and **all four open**. What is
refused is narrower than a container and is named at the entry: a RAR 5 entry
compressed with methods 1-5, and a RAR 4 archive by its own signature. By name
matters: "this is a RAR of a version I do not read" is a different sentence
from "this is not a PDF". A ZIP is one signature over several formats, so the
archive is opened **once** and asked what it is: ECMA-388 E.3's three-step test
routes an XPS package first ([xps](xps.md)), OCF's `META-INF/container.xml`
routes an EPUB second ([epub](epub.md)), and the comic path is the
fallthrough — which is what E.3's own text asks for. See [opening](opening.md)
for the routing as a whole, and for a ZIP that comes from a source, whose pages are read
by ranges, each from its own entry.

**The archive reader.** `tinker-pdf-zip` reads the central directory, and when
there is no end-of-central-directory record — or its offsets do not land on
`PK\x01\x02` — it recovers the entry list by scanning for local file headers,
the posture the COS layer already takes for a damaged cross-reference table.
`Archive::route` says which rung was used. On disagreement the central
directory wins: an entry written with general-purpose bit 3 set has zeros in
its local header *by design* (APPNOTE 4.3.9), so following the local header
would refuse every streamed entry in the world. Deflated entries are raw
DEFLATE by definition (APPNOTE 4.4.5, RFC 1951). **LZMA entries (method 14)
are read too, on the comic path**: `tinker-pdf-zip` reads APPNOTE 5.8.8's
nine-byte header — two version bytes, a properties size that must be five, the
`lc`/`lp`/`pb` byte and the dictionary size — bounds and charges the entry
exactly as it does a deflated one, and hands the stream to the LZMA decoder
7z uses through `Archive::read_coded`, so the zip crate takes no dependency
for it. **bzip2 entries (method 12)** take the same door: APPNOTE puts no
framing round them, so the entry's data is a whole bzip2 stream, handed to the
decoder 7z's `040202` also runs. What comes back is held to the declared
length and the recorded CRC-32 inside the zip crate, so the archive's checksum
adjudicates the decoder here exactly as a `.cb7`'s does — and bzip2 checks
itself first, with a CRC per block and one over the stream. **Zstandard entries
(method 93)** take it too: again no framing, the entry's data is one or more
RFC 8878 frames, decoded by `tinker-pdf-archive`'s own Zstandard decoder —
FSE and Huffman tables, sequences and their repeat offsets, a window it never
allocates because the output is the window — which checks each frame's
declared content size and XXH64 content checksum before ZIP's CRC-32 checks
the entry. A frame that names a dictionary is refused by name —
`ZipEntryError::UnsupportedFeature(ZipMethodFeature::ZstandardDictionary)`,
not `Corrupt`: a ZIP has nowhere to carry one, and the frame may be well
formed — and so is a randomised bzip2 block (`Bzip2Randomised`). An XPS or an
EPUB item is refused by method number: OPC and OCF allow stored and deflated
and nothing else. Names decode as UTF-8 under bit 11 and as CP437 otherwise
(APPNOTE D.1). **Every entry is CRC-32 checked before its bytes are returned,
and an entry that cannot be checked is refused** — the design copies image
bytes into the PDF untouched, so the archive's checksum is the only integrity
evidence those bytes will ever have. **An entry is checksummed once.** The
archive remembers each stored or deflated entry whose bytes matched their
CRC-32, and a later read of it — the single-entry archive probed for a
FictionBook and then read as a comic — hands the bytes back after the length
check alone: they are a subslice of the archive or this crate's own inflate
of one, so they are the bytes that matched. An entry that failed its checksum
is remembered as nothing and fails again on every read, and an entry read
through a caller's decoder is checksummed on every read, since a decoder is
the caller's and may answer otherwise the next time. Everything is bounded: entries per
archive, bytes per entry, an inflation total per archive that is charged on
what an entry was *permitted* to produce and never refunded, and name length.
Everything tolerated is recorded as a typed `ZipWarning`, at most once per
archive (ruling 10).

**The archive writer.** `tinker_pdf_zip::write::Writer` writes a ZIP to any
`std::io::Write`, one entry after another, and goes back over nothing it has
written: what it holds meanwhile is the directory that the archive ends with. An
entry whose data is there whole has its sizes and its checksum in front of it. One
whose data comes in pieces has them behind it, in the data descriptor of APPNOTE
4.3.9, so a page can go out as it is made. Entries are stored or deflated, at any of
the deflater's three levels, or coded by somebody else and put in as they are. ZIP64's
records are written for what the plain ones have no room for, a size or a place of
4 GiB or 65 535 entries, and for an entry that comes in pieces unless its caller says
at most how long it will be; or for everything, where that is asked for. A name is
UTF-8, which bit 11 says of one that is not ASCII. Nothing is asked of a clock: when a
file was changed and what attributes it has are what the caller says, and else the
first of January 1980 and none, so the same calls write the same bytes, however the
data was cut (`the_pieces_data_comes_in_do_not_show`). What it writes is read back by
the reader above byte for byte and with nothing to warn of
(`what_is_written_is_read_back_byte_for_byte`), and past 4 GiB its records are held to
what a counting sink was given (`sizes_and_places_past_4_gib_are_in_zip64s_records`).

**A `.cbt` is a tar of page images**, read by `tinker-pdf-archive` — a second
leaf beside `tinker-pdf-zip` rather than three modules inside it, because that
crate's `Archive::read` hands a stored entry back *borrowed* and a 7z solid
block cannot ([architecture](../architecture.md),
[design/comic-archives.md](../design/comic-archives.md)). Everything above this
paragraph and below it is the same for a `.cbt` as for a `.cbz`: the same
natural order, the same magic-byte classification, the same pass-through, the
same placeholder pages, the same `ComicInfo.xml`. The tar reader takes
POSIX 1003.1 `ustar`, GNU's `L` long-name pseudo-entry and PAX's `x`/`g`
extended headers; the original v7 format is refused because it carries no magic
and a reader with no signature to check accepts anything. Sparse files and
multi-volume continuations are listed, so the page count stays honest, and
refused at read. **Every tar entry is a contiguous byte range of the input**,
so its `read` always lends one out of bytes it was lent — the strongest form of
the no-copy property the whole design rests on.

**A `.cb7` is a 7z of page images**, read by `tinker-pdf-archive`'s `sevenz`
module over a hand-rolled LZMA and LZMA2 decoder — no `lzma-rs`, no
`sevenz-rust`, and `deny.toml` names both so that reaching for one is a build
failure rather than a judgement call (CONTRIBUTING rule 1).

Two things about 7z are not like the other containers and both shape the API.
A **folder** is the unit of decompression — a chain of coders turning packed
bytes into one output stream — and a "solid" archive is one folder holding
every file, so *there is no range of the input that is any one file*.
`sevenz::Archive::read` therefore returns owned bytes and takes `&mut self`,
and caches the block it last decompressed so a whole comic out of one solid
block decompresses once rather than once per page. And **the header is itself
compressed**: `kEncodedHeader` is a packed stream whose contents are the real
header, so listing an archive requires decompressing first. 7-Zip writes that
header with plain LZMA and the file data with LZMA2, which is why both front
ends exist.

**The archive's own CRC-32 is what adjudicates the decompressor.** 7z records
one per file in its header, checked in `read` before any bytes are handed over,
so a wrong window or an ignored LZMA2 dictionary reset fails the *format's*
check and becomes a placeholder page rather than a picture with the wrong
pixels in it. That is what lets a hand-rolled LZMA decoder stand with no
oracle to check it against (ruling 13); `docs/design/comic-archives.md`
carries the argument. Coders read: Copy, LZMA, LZMA2, Deflate, bzip2, PPMd,
BCJ and BCJ2 — 7z method `030401` is Dmitry Shkarin's PPMd var.H under
7-Zip's range coder, transcribed from 7-Zip's public-domain `Ppmd7.c`, whose
model arena is bounded by the same cap as the folder's output; `040202` is a
whole bzip2 stream, exactly as ZIP method 12 is, `040108` is RFC 1951 with no
wrapper, exactly as ZIP method 8 is, and `03030103` is the x86 branch filter
`-mf=BCJ` puts in front of LZMA2, which turns the absolute addresses the
encoder wrote back into relative call and jump operands; `0303011B` is BCJ2,
which takes the converted targets out of the code altogether and needs four
streams back to rebuild it — the code, the call targets, the jump targets, and
a range-coded stream of its decisions. **A folder is a tree of coders**,
walked from its output down its bind pairs and never by the order its coders
are listed in: a BCJ2 folder is four coders and four pack streams meeting in
one output, and the writers here disagree about the order to list them in
(7-Zip 26 lists BCJ2 last). **What a coder's feeders decode is held to what it
can read**, on the header's sizes and before any of them runs: a Copy's or a
BCJ's to its declared output, BCJ2's main, call and jump streams to that
output and three bytes between them and its decisions to that output and
five — so a few bytes of header declaring a one-byte file cannot make the
reader decompress three folder caps of streams nothing reads. A BCJ2 folder
declaring more is `SevenZipEntryError::Bcj2Failed`, a Copy or BCJ one
`Truncated`. Every other method is refused **by its own method id**, and a
folder whose graph has no answer — a cycle, a stream fed twice or by nothing,
a coder with two outputs — is refused as that.

**A `.cbr` is a RAR 5, read as far as this repository's own rules allow.** The
container is read in full: the signature, the `vint`, the header chain, file
records and their extra areas. RAR checks itself twice — a CRC-32 over every
header and a CRC-32 over every file's data — so the walk cannot go wrong
silently and neither can the extraction; both are checked before anything they
cover is believed. A stored entry is a contiguous range of the input and comes
back **borrowed**.

What is **not** read is RAR 5's compression, methods 1 to 5, and the committed
fixture shows it. `winrar-rar5.cbr` holds four stored PNGs, **one JPEG
compressed with method 3**, and a `QO` quick-open service record. So that
`.cbr` is four fifths of a comic: four pages that are the ZIP's own pictures,
and one placeholder that names its method — ruling 2 working as intended, and
not the same claim as the container being finished. `.cbr` is deliberately
**not** in `cbz_real.rs`'s `READ_CONTAINERS` for exactly that reason.

**The compression is a named non-goal rather than a debt**, and the reason is
not the fixture — `page3.jpg` is 169 bytes with its own recorded CRC-32 and the
same picture sits in the ZIPs beside it, so it would adjudicate a decoder
twice over. The reason is that there is nothing to write one *from*. Every
decoder in this workspace names the document it was hand-rolled from
(CONTRIBUTING rule 1); RARLAB's published RAR 5.0 note specifies the archive
format and stops at the data area, and the compression has never been specified
publicly. The only description is `unrar`'s source, whose licence `deny.toml`
records this repository will not derive from. So it is refused by name,
permanently, with the method number attached so a user can re-pack with `-m0`.

**RAR 4 is refused by its own signature**, separately from "not a RAR":
WinRAR 7.20 has no `-ma` switch and cannot write one, so a decoder would have
nothing first-party to be held to (ruling 13). See
[design/comic-archives.md](../design/comic-archives.md) for both arguments.

**Pass-through is the design.** A non-interlaced PNG of colour type 0, 2 or 3
passes through verbatim: its IDAT *is* a `/FlateDecode` stream with
`/DecodeParms << /Predictor 15 … >>`, byte for byte, because PDF's predictor
is PNG 9.2's row-filter specification adopted wholesale — so the common case
copies bytes, reads a thirteen-byte header and never builds a raster. Before
the IDAT is placed it is inflated once as a stream, keeping only the
inflater's window and never the raster, and held to the header: every row the
header describes, each a filter type 9.2 defines, and not a byte more, in a
zlib stream that reads clean. A PNG whose data does not match its header takes
the decoder instead, which repairs it or refuses it with its typed warning, so
the PDF holds no image stream that reads only with a repair; the inflate is
the open-time price the owner took for that (ruling 23, K-03.9). A `tRNS`
naming one fully transparent colour, or one contiguous run of palette
indices, becomes 8.9.6.4's colour-key `/Mask` and still passes through, and so
does the image of any other palette `tRNS`, beside an `/SMask` of the alpha each
pixel's entry has. A JPEG is placed exactly as the archive holds it. Adam7
interlace (PNG 7.2) and grey+alpha and RGBA (colour types 4 and 6) cannot be
expressed that way, so they take the decoder and are split into samples and an
`/SMask`, each written behind a PNG's row filters again. The consequence is the
cost model: a 200-page archive costs a multiple of its own size to open, not
*w × h × 3* per page — about 3.6 GB for 200 pages at 2000 × 3000, had every page
been decoded.

**A JPEG 2000 file is the argument at its simplest.** 7.4.9 has a `/JPXDecode`
stream be a whole file, so the entry's bytes *are* the image stream and are
placed untouched. A bare codestream's go into the boxes of a JP2 file, not one
of them changed, which say that one component is grey and three are sRGB; one
of another number, which such a file could not say the colours of, goes in as
it is. Only the header is read at open — `tinker_pdf_filters::jpx_header`,
which is every stage of the decoder before tier-2 — for the page's size and to
refuse, as a named placeholder, a file whose declared structure the decoder
would refuse anyway; damage inside the packets is found when the page is
drawn, as it is for any PDF's JPX stream. The image dictionary carries **no
`/ColorSpace` and no `/BitsPerComponent`**: Table 89 lets a JPX image omit
both, and a `/ColorSpace` would override the JP2's own `colr` box. A channel a
`cdef` box types as opacity is dropped with `ArchiveWarning::DegradedImage`,
since a page is painted over nothing.

**And a TIFF is four more of the same argument.** Four of TIFF 6.0's codings
already have a `/Filter` name, so a single-strip file of any of them is placed
rather than decoded: compressions 2, 3 and 4 become `/CCITTFaxDecode` with
Table 11 filled in from the directory's own `T4Options` and geometry, 5 becomes
`/LZWDecode` (§13's LZW is 7.4.4's, `/EarlyChange 1` included), 7 becomes
`/DCTDecode` with `JPEGTables` spliced in front, a whole stream of 6
`/DCTDecode` too, behind Adobe's marker where it is RGB and has none that says
so, and 8 and 32946 become
`/FlateDecode`, with `/Predictor 2` where the file used one — which is the same
Table 10 predictor PDF calls "TIFF horizontal differencing" because that is
where it came from. A scanned comic is a G4 fax, and a G4 fax reaches the page
as its own bytes.

**A fax in several strips stays one.** Where every row is coded by itself
(compression 2, and 3 without the two-dimensional rows that would name one of
another strip) the strips' bytes end to end are one fax, which is read to be
sure of it. A strip of compression 4 begins against an imaginary white row, so
its rows and the others' are coded again as one T.6 stream; so are the rows of a
fax that Table 11 has no word for: in `FillOrder` 2, with end-of-lines that end
on a byte boundary (`T4Options` bit 2, where `/EncodedByteAlign` has a reader go
to the boundary before it looks for one), or with the uncompressed mode allowed
that bit 1 of `T4Options` or `T6Options` allows. A bit a sample is all there is
to them, and none is lost.

What sends a TIFF to the decoder is a shorter list than it looks:
`PhotometricInterpretation` 0 outside the fax codings (it needs `/Decode [1 0]`,
which the writer's compressed-image path does not carry), `PlanarConfiguration`
2, `FillOrder` 2, `ExtraSamples` (PDF wants a separate `/SMask`), tiles (an
edge tile is stored padded out to the tile size), 16-bit samples in an `II`
file (8.9.5.2's are big-endian), PackBits (7.4.5 reads the byte 128 as
end-of-data where TIFF 6.0 §9 reads it as a no-op, so a PackBits strip is not a
`/RunLengthDecode` stream), LZW in the pre-1993 bit order, ink or RGB on a scale
of its own (a `DotRange` or a `ReferenceBlackWhite` that is not all of the codes:
a component of a device space has none), a JPEG strip that is arithmetic-coded or
whose frame is not of the directory's size, and **more than one strip** that is no
fax. That last one is decided per filter rather than waved at, and the three say no
for three different reasons: a second LZW strip is past an EndOfInformation code, a
second zlib header would be read as compressed data, and two JPEG datastreams end to
end are not a JPEG. It costs less than it sounds, because `RowsPerStrip` defaults to
2^32-1 (TIFF 6.0 p.39) and a writer that does not set it has written exactly one
strip.

**Five more shapes of TIFF.** A CMYK file takes the same routes into
`/DeviceCMYK` — a deflated or LZW strip placed, anything else decoded — since
§16's samples are ink amounts and that is what a CMYK component is; one of other
inks (`InkSet` 2) is decoded into `/DeviceCMYK` or `/DeviceRGB` by their names,
and says `DegradedImage` where one of them has no name it knows. A YCbCr file is
decoded into `/DeviceRGB`, but for a JPEG strip that `/DCTDecode` converts by the
same numbers. A
single-strip JPEG 2000 file (compression 34712) is placed as `/JPXDecode`, the
strip's own codestream in the JP2 file that 7.4.9 has the filter read, once its
header agrees with the directory, and a tiled one is decoded. BigTIFF is recognised by its own magic and read. Signed
and floating-point samples are decoded through `tiff.rs`'s stated mapping. A
CIE L\*a\*b\* file (`PhotometricInterpretation` 8) is decoded and becomes a
`/Lab` image whose `/Range` reads each sample as its own value —
`cielab_tiff_pages_are_lab_images_drawn_to_the_clauses_arithmetic` holds the
page to 8.6.5.4. And **a TIFF of several directories is several pages**: every
directory on the `NextIFD` chain that is a page — not a reduced-resolution copy
(`NewSubfileType` bit 0), not a transparency mask (bit 2, or
`PhotometricInterpretation` 4) — becomes a page of its own, in chain order,
each carrying the entry's own name, and each counted against `MAX_CBZ_PAGES`
and `MAX_SYNTHESISED_PDF` exactly like an entry of its own — **charged as it is
built, before the next directory is decoded**, which is what makes that
sentence true of the work and the memory and not only of the answer.
`tiff.rs`'s 64-directory bound and cycle guard stand in front of the walk. A file
with more is read as far as that, and `ArchiveWarning::DirectoriesLeftOut` has how
many directories are on no page and of which entry
(`the_directories_of_a_tiff_that_are_on_no_page_are_told_of`).

**A page is of its picture as it is shown.** Where a photograph's Exif, or a
TIFF directory's `Orientation`, says that the first row of the samples is not
the top of the picture ([filters](filters.md) says what is read, and which of
two is believed), the page is as wide and as high as the picture is once it is
turned, and the matrix the page draws it by does the turning: the picture's
bytes are the archive's all the same. Every directory of a TIFF is turned by its
own tag. A picture that says it is upright, or says nothing, or says what is no
orientation is placed by a matrix that only scales. `PageOrigin::orientation` is
what the file said.

**Its resolution is reported and not applied.** `PageOrigin::resolution` is how
many samples the picture's file says there are to an inch, a centimetre or a
metre, as its tags state it and each directory of a TIFF for itself, and the
page goes on being a point to a pixel: a comic's pages are as large as each
other because their pictures are, whatever their scanners wrote in them.

One thing the TIFF pass-through gives up is written down rather than absorbed.
A PNG carries a CRC-32 on every chunk, so the pass-through can check the bytes
it copies; **a TIFF carries no checksum at all**, so `complete()` on the placed
route is a claim about the file's structure and not about its bytes. The
archive's own CRC-32 over the whole entry is what stands behind them, which is
the same guarantee a placed JPEG has.

**A BMP, a GIF and a WebP have no pass-through, and say so.** No `/Filter`
reads a bottom-up pixel array padded to four bytes a row, nor either of BMP's
RLE codings, nor GIF's LZW — whose root set, bit order and width rule all
differ from `/LZWDecode`'s — nor either of WebP's bitstreams, prefix codes over
transformed pixels or a VP8 key frame, so those pages are decoded
(`bmp_decode`, `gif_decode`, `webp_decode`) and arranged by
`tinker_pdf_cos::bmp_image`, `gif_image` and `webp_image`: an indexed picture
stays `/Indexed` over its own palette — one byte a pixel held rather than
three — a direct one is `/DeviceRGB`, or `/DeviceCMYK` where a bitmap's samples
are ink, an alpha channel becomes an `/SMask`,
and a GIF's transparent index becomes a colour-key `/Mask`. In an archive a GIF
page is its **first image**, and an animated WebP's its first frame: an entry is
a page of the comic, and the frames of one are not. By itself, opened as a
document, an animated picture is **a page a frame**, each as the animation shows
it (`gif_frames`, `webp_frames`), and its first page is the one that it has in
an archive. A frame that cannot be decoded keeps its page as a placeholder, and
one that lacks something of an earlier one's says so as any degraded image does.
The frames past a bound — `MAX_CBZ_PAGES`, `MAX_SYNTHESISED_PDF`,
`MAX_ANIMATION_SAMPLES`, which is on the frames of one animation together, or
the cap on one picture, where the canvas they are put on is past it — are on no
page, and `ArchiveWarning::FramesLeftOut` has how many. A lossy WebP's colour is
converted from VP8's planes the way libwebp converts it, and its `ALPH` chunk is
an `/SMask`. This is the one image route here whose cost is the picture's pixels
rather than the entry's bytes, and the ceiling it decodes under is the PNG and
TIFF decoded routes' — the largest entry this build will read out of an archive.

**Order and geometry.** Pages come in natural order over the full stored path
— `page2` before `page10` — in byte arithmetic with no locale anywhere, so the
order is the same on every target (ruling 4). Lexicographic order fails
invisibly: `1.jpg` through `12.jpg` reads 1, 10, 11, 12, 2 … with every page
present and the comic unreadable. Each page is the image's own pixel size, and
the image fills it exactly — one image pixel is one PDF point, because
8.9.5.2's unit square is scaled by the page's own dimensions.

**A picture past Annex C.2's 14 400 units is a page of larger ones.** The least
power of two that brings both of its sides within them is the page's `/UserUnit`
(14.11.2), as it is of a page that `add_image_pages` makes
([creation](creation.md)), and a side divided by that is a short decimal: 65 535
pixels, the most that a JPEG can have, are 8 191.875 units of eight points. On
paper the page is as large as any other is, a point to a pixel, and `Page::size`
and a render have the unit in them already; what is in units is what is placed
on the page, its boxes and an edit's coordinates. What it costs to draw has the
bound that any page has: a render of more than `MAX_PAGE_PIXELS` is scaled to fit
and says so, and a JPEG or a JPEG 2000 that is drawn smaller than it is is
decoded smaller.

**A broken entry keeps its page number.** An entry that is recognisably an
image and cannot become a real page — an unsupported format, a refused entry,
an undecodable file — becomes a placeholder page of its neighbours' size,
filled with the same neutral grey the renderer paints over an image it cannot
decode, with `ArchiveWarning::PlaceholderPage` naming why. Dropping it would
renumber every page after it and the story would jump with nothing anywhere
saying so. Classification is by magic bytes, never by extension — a `.jpg`
that is a PNG is routine — with one narrow exception: an entry whose bytes
cannot be read at all (encrypted, checksum failed) is judged by its name,
because a spurious placeholder is visible where a missing page is not. Entries
that are not images at all — `Thumbs.db`, `__MACOSX/`, directory records (a
stored path ending in `/`, APPNOTE 4.4.17.1) — are neither pages nor warnings.

**`ComicInfo.xml` is a third thing an entry can be.** Not a page, not ignored:
it is read with `tinker-pdf-xml` and becomes the synthesised document's `/Info`
dictionary. Six of ComicRack's fifty-odd elements are mapped, because six is
what §14.3.3 has anywhere sensible to put them — `Title` to `/Title`, `Series`
and `Number` to `/Keywords` and, **when there is no `Title`**, to `/Title` as
`Series #Number` (most issues carry no title of their own, and the series and
the number are what the book is called); `Writer` and `Penciller` to `/Author`,
joined, one name when they are one person; `Summary` to `/Subject`. `Publisher`
is deliberately not `/Creator` or `/Producer`: those two name the application
that wrote the file, and this engine is that application. It is matched by its
whole stored path, case-insensitively — a nested copy describes something that
is not this document. `MAX_COMIC_INFO_BYTES` (64 KiB) decides whether it is
parsed at all, because a `/Info` dictionary is not a page and nothing else in
this path would have bounded it. Everything that can go wrong degrades: the
document is every page the archive holds either way, with
`ArchiveWarning::ComicInfo` naming why the metadata did not arrive.
`ArchiveReport::comic_info()` is what was read — `Some` and empty for a
`<ComicInfo/>` that names nothing, `None` for an archive that carries no such
file, which is the distinction a warning would otherwise have had to make.

**Bounds on the synthesis itself.** At most `MAX_CBZ_PAGES` (4 096) pages, and
at most `MAX_SYNTHESISED_PDF` (512 MiB) of document, charged *before* each
page is built on what that page has undertaken to contribute — because the
archive's own caps bound the image data and nothing else bounds the object
graph.

**Archives real archivers wrote.** `crates/tinker-pdf/tests/cbz/` holds `.cbz`s
from independent ZIP implementations — 7-Zip 26.02 at two compression levels,
WinRAR 7.20, .NET's `System.IO.Compression` and CPython 3.12's `zipfile` —
over pages this repository wrote from the PNG and JPEG specifications. The
hand-built fixtures answer a different question from these, and the census in
that directory's README says which. **The real archives trip no warning** and
take the central-directory route, so the leniency ladder's value rests on the
fixtures built to exercise it — including the streamed-entry path of
APPNOTE 4.3.9, which **no real producer here emits**, a remaining gap.

**A real archive mixes methods per entry** — 7-Zip and WinRAR store some pages
and deflate others, deciding per entry. And **.NET and CPython deflate
unconditionally, producing entries larger than their originals**, so
`compressed_size > uncompressed_size` is ordinary rather than a corruption
signal; a reader that treated it as one would refuse most comics Windows
software makes.

## API

`Document::open` (or `open_with`) does everything: it sniffs, routes,
synthesises and parses, and a container that cannot become a document returns
`OpenError::UnsupportedArchive(ArchiveRefusal)`. A synthesised document then
reports its provenance through `Document::archive()`, which is `None` for an
ordinary PDF — that is how a caller tells the two apart.

```rust
use tinker_pdf::{Document, RenderOptions};

let doc = Document::open(std::fs::read("issue-01.cbz")?)?;
let report = doc.archive().expect("a synthesised document carries a report");
for origin in report.pages() {
    // origin.name is the archive entry's stored path;
    // origin.defect is None when the page is the entry's own picture;
    // origin.orientation is which way up that picture's file says it is,
    // and origin.resolution how many samples it says there are to an inch.
}
let bitmap = doc.page(0).expect("a page").render(&RenderOptions::default());
```

- `ArchiveReport` — `pages()` (one `PageOrigin` per page, in page order),
  `warnings()` (every `ArchiveWarning`, in the order it happened, ruling 10),
  `synthesised_bytes()`, published so the byte bound is measurable rather
  than asserted about in prose, and `comic_info()`.
- `cbz::container(bytes)` — the fixed-position sniff, returning `Container`.
- `cbz::image_format(bytes)` — magic-byte classification, returning
  `ImageFormat`.
- `cbz::comic_info::parse(bytes, &xml_limits)` — `ComicInfo.xml` to a
  `ComicInfo`, whose `info_entries()` is the `/Info` mapping itself rather than
  a description of it, and `cbz::comic_info::is_comic_info(name)`, which is the
  only place a comic entry's *name* decides that it is metadata.
- `cbz::synthesise(container, bytes, &cbz::Limits)` — archive bytes to
  `(Vec<u8>, ArchiveReport)`, public so a host can convert a comic to a PDF
  for its own sake and so tests can reach the bounds without building half a
  gigabyte. `cbz::open_archive` and `cbz::pages_from_archive` are the two
  halves `Document::open` actually uses, split so the sniff and the read share
  one `Archive`.
- `tinker_pdf_zip::Archive` — `open`, `entries()`, `read(index)` (checked;
  stored entries are handed back borrowed, copied nowhere), `read_coded(index,
  decoder)` (the same, with the caller's decoder for methods 14, 12 and 93,
  handed a `Coded` — an `LzmaStream` with 5.8.8's header already read, a
  bzip2 stream, or Zstandard frames), `read_with(index, decoder)` (method 14
  alone), `route()`, `warnings()` and `inflated()`. `open_ranges(source, &limits)` opens
  an archive whose bytes are read from a `Ranges` as they are asked for: the directory
  first, from the end, and each entry when it is read. It is the archive that the same
  bytes in memory are, or `None` where the directory cannot be read, so that only all of
  them say what is in it. `peek(index, most)` gives what an entry begins with, by the
  front of it alone, and `charge(index, methods)` spends on one what a read of it does,
  without reading it.
- `tinker_pdf_zip::write::Writer` — `new(sink)`, `add(name, data, &options)`,
  `begin(name, at_most, &options)` with `write(data)` and `end()` for data that comes
  in pieces, `add_precoded` and `begin_precoded` for data that is coded already,
  `add_directory(name, &options)`, `with_zip64(Zip64::Always)`, `written()` and
  `finish()`, which gives the sink back. `EntryOptions` are the `Packing`, the
  `Modified` time and the `Attributes` of an entry. A name that no entry can have, or
  that one has already, is refused (`WriteError::Name`) and the archive goes on
  without it; an error of the sink, or an entry longer than was said, ends it.
- **An archive of its own bytes.** The four `open_*` calls and each `open` take
  bytes that are lent or handed over (`impl Into<Cow<'a, [u8]>>`). An archive
  handed a `Vec` keeps it, so it is an `Archive<'static>`, and reads a stored
  entry out as a copy. `cbz` exports the four archives, their entries, kinds
  and errors under names of their own: `ZipArchive`, `RarEntry`, `TarKind`.
- `cbz::read_entry(&mut archive, index)` — `read_coded` with this engine's
  LZMA, bzip2 and Zstandard decoders, which is what the comic path reads every
  ZIP entry through. A feature a decoder refuses by name comes back as
  `ZipEntryError::UnsupportedFeature(ZipMethodFeature)` — `cbz` re-exports
  `tinker_pdf_zip::MethodFeature` under that name — rather than as `Corrupt`.
- `tinker_pdf_archive::bzip2::decode(bytes, &Limits)` — one or more bzip2
  streams to bytes, bounded by `Limits::max_unpacked`, every block CRC and the
  stream CRC checked.
- `tinker_pdf_archive::zstd::decode(bytes, &Limits)` — Zstandard frames to
  bytes, skippable frames skipped, bounded by `Limits::max_unpacked`, every
  declared content size and content checksum checked.
- `cbz::open_tar` and `cbz::pages_from_tar`, the same two halves for a `.cbt`,
  over `tinker_pdf_archive::tar::Archive` — `open`, `entries()`,
  `read(index)` (always lent out of lent bytes), `warnings()`.
- `cbz::open_sevenz` and `cbz::pages_from_sevenz`, the same two halves for a
  `.cb7`, over `tinker_pdf_archive::sevenz::Archive` — `open`, `entries()`,
  `read(&mut self, index)` (**owned bytes**, with the recorded CRC-32 already
  checked), `warnings()`.
- `cbz::open_rar` and `cbz::pages_from_rar`, the same two halves for a `.cbr`,
  over `tinker_pdf_archive::rar::Archive` — `open`, `entries()`,
  `read(index)` (a `Cow`, borrowed for a stored entry, with the recorded
  CRC-32 already checked), `warnings()`.
- **Counted siblings** ([resource exhaustion](../design/resource-exhaustion.md),
  "The counters"), each returning its uncounted sibling's answer and the steps
  it took, counted whether or not it succeeded:
  `tinker_pdf_zip::Archive::open_counted` (each central-directory record and
  local header read, each
  position a signature search examined, each byte of a name decoded and each
  byte a streamed entry inflated to find its end); `tar::Archive::open_counted`
  (each header, its 512 bytes looked at and summed, each byte of a name and of
  a PAX record); `rar::Archive::open_counted` (each header and each byte its
  CRC-32 covered, each byte of a name, each record of an extra area);
  `sevenz::Archive::open_counted` (each byte the two header CRCs covered and the
  grammar walked, each file, property bit, name unit and substream, and a
  compressed header's coders) and `read_counted` (the folder's coders when it is
  not the one decompressed already — a byte Copy or BCJ moved and BCJ looked
  at, each byte, decision and target of BCJ2, each byte deflate inflated — and
  each byte of the entry checked and handed over); `lzma::decode_counted` and
  `decode_lzma2_counted` (each bit the range decoder decoded and each byte a
  match copied, and each chunk's control byte and stored byte);
  `bzip2::decode_counted` (each bit a code read, each selector, code length and
  table entry, each move-to-front shift and repeated symbol, each pass of the
  inverse transform and each byte written); `ppmd::decode_counted` (each symbol,
  each state and context the decode, the update and a rescale walked, each unit
  a restart and the gluing walked); and `zstd::decode_counted` (each byte a raw
  or RLE block wrote, each literal regenerated, each sequence and each byte it
  copied, each byte a checksum hashed).

## Refused by name

| What | Typed variant | Why (one line) | See |
| --- | --- | --- | --- |
| A RAR 4 | `ArchiveRefusal::NotAZip` (leaf: `rar::Error::Rar4`) | recognised by its own signature and refused as *that version*; no producer here can write one, so a decoder would be unadjudicated (ruling 13) | [design/comic-archives.md](../design/comic-archives.md) |
| A RAR entry compressed with methods 1–5 | `PageDefect::RarEntryRefused` | placeholder page naming the method. A **non-goal, not a debt**: RAR's compression has no published specification and the only implementation's licence bars deriving from it, so there is nothing rule 1 permits writing it from | [design/comic-archives.md](../design/comic-archives.md) |
| A solid RAR entry | `PageDefect::RarEntryRefused` | its dictionary is the entry before it, and this build decompresses neither | — |
| An encrypted RAR, or one volume of a set | `ArchiveRefusal::Encrypted` / `MultiDisk` | a password seam and whole multi-volume sets are a roadmap row; the fragment that happens to be here is not the archive | [ROADMAP](../ROADMAP.md) SE-14 |
| A 7z coder this build does not read | `ArchiveRefusal::NotAZip` | named by its own method id — `03` is the delta filter and `0A` ARM64's branch filter — so a host can say what to re-pack without | — |
| A 7z folder whose coders do not form a tree | `ArchiveRefusal::NotAZip` (leaf: `sevenz::Error::NotAChain`) | a cycle, a stream fed twice or by nothing, a coder with two outputs, or a known coder with stream counts not its own: a graph with no answer, refused at open | — |
| An encrypted 7z | `ArchiveRefusal::Encrypted` | AES-256 behind a password seam is a roadmap row, as it is for ZIP | [ROADMAP](../ROADMAP.md) SE-14 |
| A 7z entry whose recorded CRC-32 does not match | `PageDefect::SevenZipEntryRefused` | placeholder page; **this is the check that adjudicates the LZMA decoder**, so it is never tolerated | — |
| A sparse or multi-volume tar entry | `PageDefect::TarEntryRefused(TarEntryError)` | placeholder page; a reader that ignored the flag hands back bytes in the wrong places, which is worse than a page that failed | — |
| A tar with no `ustar` magic | `ArchiveRefusal::NotAZip` | the magic is the only signature tar has, so a reader that did not require it accepts anything | — |
| Archive damaged past recovery | `ArchiveRefusal::Damaged` | structure present, nothing recoverable from either route | — |
| Every page entry encrypted | `ArchiveRefusal::Encrypted` | ZipCrypto and the AES extensions are a roadmap row; without them nothing is left to page | [ROADMAP](../ROADMAP.md) SE-14 |
| Spanned / multi-disk archive | `ArchiveRefusal::MultiDisk` | the fragment that happens to be here is not the archive | — |
| Zip64 value past the file | `ArchiveRefusal::Zip64OutOfBounds` | a declared size or offset the archive cannot contain | — |
| Valid archive, no image entries | `ArchiveRefusal::NoImages` | a zero-page open is a failure dressed as a success | — |
| Past a bound | `ArchiveRefusal::TooLarge` | `MAX_CBZ_PAGES`, `MAX_SYNTHESISED_PDF`, or one of the archive reader's own | — |
| Past a total that only its pages say, where it is read by ranges | `ArchiveWarning::PagesApart(ArchiveTotal)` | each page by itself, and no document of them all | [opening](opening.md), *Where a streamed open and a buffered one differ* |
| One encrypted or checksum-failed entry | `PageDefect::EntryRefused(ZipEntryError)` | placeholder page; the page count and every number after it are unchanged | — |
| Compression method other than stored, deflated, LZMA, bzip2 or Zstandard | `ZipEntryError::UnsupportedMethod(u16)` | shrink, implode, XZ, PPMd, and Zstandard under its deprecated number 20 — named by code so a refusal says which | — |
| A Zstandard frame that names a dictionary | `ZipEntryError::UnsupportedFeature(ZipMethodFeature::ZstandardDictionary)` (leaf: `zstd::Error::NeedsDictionary`) | placeholder page; a ZIP has nowhere to carry a dictionary, so no reader of the archive alone can decode the entry | — |
| A randomised bzip2 block | `ZipEntryError::UnsupportedFeature(ZipMethodFeature::Bzip2Randomised)` (leaf: `bzip2::Error::Randomised`); in a 7z, `SevenZipEntryError::Bzip2Failed(bzip2::Error::Randomised)` | written by bzip2 0.9.0 alone, and by no release from 0.9.5 on; decoding one needs a 512-entry table this repository has no first-party source for, and no writer on hand can make a fixture | — |
| A method-14 entry whose APPNOTE 5.8.8 header is damaged | `ZipEntryError::LzmaHeader` | placeholder page; fewer than nine bytes, a properties size other than five, or a property byte outside what LZMA encodes — a wrong offset or a different coder shows here first | — |
| AVIF entries | `PageDefect::UnsupportedFormat(ImageFormat)` | recognised and named; a placeholder page rather than a dropped one | — |
| A JPEG, PNG, TIFF, JPEG 2000, BMP, GIF or WebP file that will not decode | `PageDefect::Undecodable` | an unreadable header, a colour type outside the table, a `Compression` or `PhotometricInterpretation` refused by name, a JPEG 2000 header the decoder refuses or a channel count other than 1, 3 or 4, a `biCompression` or `biBitCount` refused by name, a raster past the ceiling | [filters](filters.md) |
| The frames of an animated GIF or WebP, opened by itself, past a bound on a document's pages, on its size, or on the samples of an animation or of its canvas | `ArchiveWarning::FramesLeftOut { frames }` | the pages before the bound are all there, so the document is one that stops short, where a comic past the same bounds is refused: its first page is what it would be without the rest | — |
| The directories of a TIFF past the first 64 | `ArchiveWarning::DirectoriesLeftOut { item, directories }` | the pages before them are all there, and so are those of the entries after the file | — |
| A `ComicInfo.xml` that will not read | `ArchiveWarning::ComicInfo(ComicInfoDefect)` | past 64 KiB, an entry the archive refused, markup that is not well formed, or a root that is not `ComicInfo`; the pages are unaffected | — |

## Verified

- `crates/tinker-pdf/tests/cbz.rs` — what the synthesis alone owns: the
  fixed-position sniff (a PDF carrying `PK\x03\x04` in a stream stays a PDF),
  natural order, pass-through, placeholders, and the bounds —
  `a_page_count_past_the_cap_is_refused_by_name` builds a real 4 097-entry
  archive rather than lowering the constant, and
  `the_synthesised_document_fits_inside_what_was_charged_for_it` measures the
  page-overhead charge against documents of 1 to 200 pages. Pictures are
  asserted against literal expected pixels, not only against another render.
  Of the TIFF route's tests the one worth naming is
  `a_placed_tiff_renders_the_same_as_a_recoded_one`: the same picture as one
  G4 strip and as two, which is one `/CCITTFaxDecode` stream carrying the
  file's own bytes against one of the rows of both, coded again, and **no pixel
  different**. Both sides are held to the literal pattern as well, because two
  identical blank pages compare equal.
- `crates/tinker-pdf/tests/cbz_images.rs` — pages in the formats with no
  pass-through, held to the pictures `tinker-pdf-filters/tests/images/`'s
  generator authored: an indexed BMP is `/Indexed` over the indices Pillow was
  handed, the rendered pages are the recipe pixel for pixel, and a
  `BITMAPV4HEADER` alpha mask reaches the page as an `/SMask` holding exactly
  the recipe's alpha. A BMP the decoder refuses keeps its page number. The
  GIF pages — palette, interlaced, an animation's first frame — render to the
  recipe pixel for pixel; a transparent index arrives as a one-index
  colour-key `/Mask` with no `/SMask`, and the page shows through exactly the
  pixels the recipe marked; a local table on part of the screen arrives as
  RGB over an `/SMask`. The TIFF pages: a four-directory file is three pages
  (the thumbnail skipped) that render to the recipe and all carry the entry's
  name, and under a page cap of two it is the cap's own refusal; CMYK pages
  are `/DeviceCMYK` holding the recipe's inks whether decoded or placed; a
  one-strip JPEG 2000 TIFF is `/JPXDecode` and a tiled one `/FlateDecode`,
  both rendering to the recipe; signed, float and BigTIFF pages are their
  pictures. Lossless WebP pages render to the recipe, an alpha one arrives
  as the recipe's colour over an `/SMask` of exactly its alpha, an animated
  one is its first frame, and a lossy one with alpha carries `webp_decode`'s
  picture of the same bytes unaltered over an `/SMask` of exactly the
  recipe's alpha — the decoder itself being held to the VP8 test vectors and
  to BT.601 in `tinker-pdf-filters`, and never to libwebp's output.
- `crates/tinker-pdf/tests/multi_image.rs` — animated GIFs and WebPs opened by
  themselves. The files are written in the test, and what each page shows is
  composited there from the same clauses of GIF89a and RFC 9649 by code of its
  own: every disposal and both blending methods, transparent and translucent
  pixels, local tables, images off the edge of the screen, and each kind of
  background. A page's samples, its alpha and its render are held to that.
- `crates/tinker-pdf/tests/cbz_validated.rs` — the synthesised document and
  the same document saved back are both held to the strict validator, and the
  pages are read out of the catalog's own `/Kids` rather than through the
  tolerant page walk: the `/MediaBox` from each page object and the dimensions
  from each image XObject's own `/Width`, which are two independent claims.
  What it cannot show is that a reader nobody here wrote accepts the file
  ([verification](../verification.md)).
- `crates/tinker-pdf/tests/cbz_real.rs` — the archives real archivers wrote,
  described in `tests/cbz/README.md`. Every row of `INVENTORY.tsv` is
  recomputed through `tinker-pdf-zip` on every `cargo test`, so .NET's reader
  and this one must agree about every entry — and they reach the answer
  differently, since .NET exposes no method code and infers it from the two
  lengths where this reader has the central directory's own field. The
  assertion worth having is `five_zip_writers_produce_the_same_five_pictures`:
  implementations sharing no code, disagreeing about what to store and what to
  deflate, must give this reader the same five pictures at the same sizes. It
  is a relation between two reads rather than an oracle — nothing outside this
  repository renders any of it ([verification](../verification.md)).
  The non-ZIPs beside them hold the *same five pages*: the `.cb7`s and the
  `.cbt` join that identity with `python-lzma.cbz`, `python-bzip2.cbz` and
  `python-zstd.cbz`, so every one of them must give the same pictures, and the
  `.cbr` does not — it is four fifths of a comic and is held to
  `PageDefect::RarEntryRefused` naming its method instead. 7-Zip's three
  `.cb7`s are one producer asked for three **shapes** — one solid folder, five
  folders (`-ms=off`), and three LZMA2 chunks with a dictionary reset each
  (`-m0=LZMA2:d8k:c8k`) — because the default shape makes the folder walk and
  the chunk loop each run exactly once. `python-lzma.cbz` is CPython's
  `zipfile` with `ZIP_LZMA`, every entry method 14, and
  `a_real_archiver_s_lzma_entries_are_the_files_that_went_in` holds each
  decoded entry to the committed file it was made from, byte for byte, before
  the archive joins the cross-producer identity. It is not in `INVENTORY.tsv`,
  whose second reader is .NET's and would infer `deflate` from the lengths;
  `a_damaged_lzma_header_is_a_placeholder_page_naming_it` changes one header
  byte and asserts the placeholder names `LzmaHeader`, and
  `a_feature_refused_by_name_is_a_placeholder_naming_it` sets one bit in
  `python-zstd.cbz` (a dictionary id) and one in `python-bzip2.cbz` (the
  randomised bit) and asserts each placeholder names its feature.
  `python-jpx.cbz` is T.800 Annex J.10's 100-byte codestream as a bare `.j2k`
  page and inside Annex I's JP2 boxes as a `.jp2` one
  (`tests/cbz/make-jpx.py`);
  `a_jpeg_2000_page_is_placed_as_jpxdecode_and_draws_the_samples_t800_publishes`
  asserts each page's image is `/JPXDecode` over the entry's bytes, the bare
  codestream's in a JP2 file, with no `/ColorSpace` or `/BitsPerComponent`, and
  that each renders to J.10.5's nine published samples — an expected picture no
  decoder here produced.
  `7zz-bcj2.cb7`, 7-Zip 26.02's own BCJ2 folder from its Linux build, joins
  it; BCJ2 is held to `x86.bin` in `tinker-pdf-archive`'s `tests/coders.rs`.
  `py7zr-bzip2.cb7` and `py7zr-ppmd.cb7` join it too, and the PPMd model is
  held to two arenas in `tinker-pdf-archive`'s `tests/coders.rs` — py7zr's
  16 MiB default, and 64 KiB at order 32, which fills and restarts the model
  throughout 148 KB. `py7zr-bcj.cb7` is a **second 7z writer**: py7zr 1.1.3,
  a separate implementation of the container, asked for BCJ in front of LZMA2
  (`tests/cbz/make-py7zr.py`), with liblzma 5.4.5 running both as one filter
  chain — so the BCJ encoder is xz's and not 7-Zip's — and its five pages join
  the cross-producer identity. The filter itself is held to a file shaped for
  it, `x86.bin`, in `tinker-pdf-archive`'s `tests/coders.rs`.
  `python-zstd.cbz` is every page as ZIP method 93, libzstd's frames in a ZIP
  `tests/cbz/make-zstd.py` writes from APPNOTE 4.3 because no ZIP writer on
  hand makes the method; `libzstd_s_method_93_entries_are_the_files_that_went_in`
  holds each entry, and each of `tinker-pdf-archive`'s `zstd-method-93.zip`'s,
  to the file that went in. The decoder itself is held in
  `tinker-pdf-archive` to RFC 8878's Appendix A state by state, to the zstd
  project's own golden files (`data/zstd-golden/`, those it must read and those
  it must refuse, each for its own fault), and to libzstd's frames over the
  coder inputs, which a census test holds to reaching every coding a block can
  have — every block and literals type, both Huffman weight forms, all four
  modes of all three sequence tables, all four repeat offsets.
- `crates/tinker-pdf-zip/tests/complexity.rs` — the ZIP listing held to
  [resource exhaustion](../design/resource-exhaustion.md)'s size-scaling law
  through `Archive::open_counted`: the work of an archive of four times as
  many entries is at most 4.4 times the work, by the central directory, by the
  local-header scan, and by the scan over streamed entries it inflates to find
  their ends. Every entry is listed by the route its shape is for and reads
  back as it was written.
- `crates/tinker-pdf-archive/tests/complexity.rs` — the containers and the
  coders held to the same law through their counted siblings: a tar and a RAR
  of more headers, a 7z of more entries in one folder, more bytes through
  LZMA as literals and as short repeats, more LZMA2 chunks compressed and
  stored by turns, more bytes through BCJ fed by Copy and through BCJ2 over
  four pack streams, a longer prefix of a real writer's PPMd stream, more
  copies of a real writer's bzip2 stream read one after another, and more
  zstd raw and RLE blocks and frames of raw literals; and beside them the
  compound files the crate also reads, which are no comics. The LZMA streams come
  from a range encoder written in the test from the format's description of
  its decoder; each read gives back what was written.
- `crates/tinker-pdf-zip/src/tests.rs` — both routes of the archive reader;
  `crates/tinker-pdf/src/cbz/tests.rs` — ordering, classification and the
  `ComicInfo.xml` mapping, which is asserted as the table it is rather than as
  whatever the code emitted.
  `the_metadata_entry_is_read_and_is_still_not_a_page` makes the three claims
  separately, because the middle one is the one that would have gone quietly:
  the *name* answers the metadata question, the *extension* still answers false
  to the image question, and the bytes are not an image either.
- [Determinism](determinism.md) — the `cbz` render fingerprint opens a
  four-page mixed archive whose stored, lexicographic and natural orders all
  disagree about which entry is page 0, so a regression to either wrong order
  changes the picture *and* its dimensions; and a document byte-hash covers
  the synthesised bytes whole, including the writer's deflate encoder and the
  pages no fingerprint renders.
- Fuzzing — `fuzz_targets/zip_archive.rs` drives both parsers over the same
  bytes, reading through `cbz::read_entry` so ZIP method 14's header and the
  LZMA decoder behind it are driven too (seed `lzma-method-14`), and asserts,
  beyond "no panic", that a successful read produced exactly the declared
  length, spent no more than the archive's total, and that every entry is
  either checksummed or refused; `fuzz_targets/png.rs` covers the decoder the
  non-pass-through routes take, and `fuzz_targets/tiff.rs` the one a scanned
  comic reaches. `fuzz_targets/ppmd.rs` drives the PPMd model with the order,
  the arena and the length as its first three bytes, down to 7-Zip's smallest
  arena, where it restarts every few dozen symbols. `fuzz_targets/bzip2.rs`
  covers the bzip2 decoder ZIP method 12 and 7z's `040202` share, holding a
  decode to its ceiling and to the same answer under a roomier one, and the
  `zip_archive` and `sevenz` targets reach it through their containers (seeds
  `bzip2-method-12` and `bzip2`). `fuzz_targets/zstd.rs` covers the Zstandard
  decoder ZIP method 93 hands entries to, with the same two assertions over
  libzstd's frames, and `zip_archive` reaches it through the container (seed
  `zstd-method-93`).
