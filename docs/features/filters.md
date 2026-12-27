# Filters and image codecs

Every stream filter and image codec the engine decodes is hand-rolled in
`crates/tinker-pdf-filters` — no C library, no codec dependency. The crate is
bytes in, bytes out, with no PDF types crossing its boundary (ruling 8,
[rulings](../rulings.md)), and it holds one output contract throughout:
**corrupt input truncates and warns; it never errors.** `Decoded::complete`
is false whenever input ended early, was damaged, or hit `Limits::max_output`,
and every tolerated condition leaves a typed `Warning` (ruling 10). Errors are
reserved for decisions, not data: `FilterError::BadParams` for parameters that
cannot describe any stream, `FilterError::Unsupported` for a capability this
build refuses by name.

## What it does

**Byte filters.** FlateDecode (7.4.4) is an own inflate — stored,
fixed-Huffman and dynamic-Huffman blocks (RFC 1951), the zlib wrapper
(RFC 1950) with Adler-32 verified and a raw-deflate fallback when the header
is absent. A block's code tables hold each code's meaning in its entry — the
literal, end-of-block, or a length's or a distance's base and extra bits
(3.2.5) — so a code resolves in the one read of the nine-bit table that finds
it, and a longer code in one more read, of its subtable. While at least eight
input bytes and 258 bytes of output room remain, literals, lengths, distances
and copies decode in one loop that refills the bit accumulator eight bytes at
a time and passes through no state between symbols; the resumable state
machine keeps a stream's tail, a stream that needs more input and the output
ceiling, and either way the decode stops on the same bit. A match is held to
the output ceiling once and copied eight bytes at a time where its distance
is eight or more, into room reserved for it once; a closer one copies its
period and then the span already copied, doubling it each copy, so no match
is copied a byte at a time. The encoder exists
too: `deflate.rs` is a hash-chain LZ77 match finder whose chains live in two
tables of one window's entries, a bucket's
newest position and a ring of each position's predecessor, so what it holds
is the same 256 KiB whatever the input's length. `Deflater` is the encoder,
streaming, and `deflate` and `zlib_compress`, which compress every stream the
writer emits, object streams included, are it at the ratio level over a whole
input. Input is fed in pieces into a window buffer of two windows, 64 KiB,
and each block, of
16 384 symbols or what the input's end leaves, is appended to the caller's
output as it completes, stored, fixed-coded or in a dynamic code of its own,
whichever is fewest bits, a tie going to the simpler, and stored only while
its input is still in the buffer. A dynamic block's code (RFC 1951 3.2.7) is
built from the block's own counts by package-merge: the lengths that cost
the fewest bits within 15, ties settled by symbol order, and complete, the
lowest spare symbols standing in where fewer than two are counted. Its header
sends both alphabets' lengths as one sequence run-length coded with 16, 17
and 18, under a code-length code limited to 7 bits, each count trimmed of
trailing zeros. `crates/tinker-pdf/tests/deflate_size.rs` holds the ratio
level to at most 1.02 times the bytes level 6 gives the benchmark set's
page-like and photo-like inputs, counts committed beside their generators
(ruling 17). Its bytes are a function
of the input alone, never of how the input was cut into writes (ruling 4):
block boundaries follow symbol counts, a position is searched only with 262
bytes ahead of it or at the input's end, and the buffer slides only when it
is full and more input waits, keeping the window behind the scan. It runs at
one of three `DeflateLevel`s, which differ in how far a position searches:
`Fast` is greedy over four candidates, a search ending at a match of 8;
`Ratio` tries 128, a quarter once the match in hand reaches 8, ends a search
at 128, holds a match shorter than 16 while the next position searches and
takes a longer match one byte on, the byte before it a literal, and drops a
three-byte match further back than 4 096 bytes; `Dense` does as `Ratio` over
4 096 candidates, a quarter once the match in hand reaches 32, and settles for
no match short of 258, the longest there is, without looking one byte on. The
bound on the candidates is what bounds the work of an input made to have many.
`ZlibDeflater` wraps it in
RFC 1950's header and a running Adler-32, and `deflate_at` and
`zlib_compress_at` feed either one a whole input. LZWDecode (7.4.4) covers 9-to-12-bit variable codes, Clear/EOD and
both `/EarlyChange` values. Its table keeps each code's prefix code, last
byte and string length, so a code's string is written from its last byte to
its first straight into room made for it at the output's end, each output
byte written once, and codes come out of a 64-bit buffer refilled eight
bytes at a time. `lzw_to_zlib` makes the zlib stream of the same bytes and holds a
piece of 64 KiB of them at a time. ASCIIHexDecode (7.4.2), ASCII85Decode (7.4.3) and
RunLengthDecode (7.4.5) round out the set, the first with an encoder beside it,
`ascii_hex_encode`, whose output is as long as its input's length says
whatever is in it, and the Table 10 predictors
(7.4.4.4) implement `/Predictor 2` (TIFF horizontal) and the five PNG row
filters. `apply_chain` runs a `/Filter` chain in order; an image codec
terminates the chain, handing back its still-encoded payload tagged with
`ImageCodec`, and any filter named after one is dropped with
`Warning::ChainTailIgnored`. Every decoder runs under a mandatory output
ceiling (`Limits`), because a 1 KB flate stream can legally expand to
gigabytes (ruling 1).

**What a stream's dictionary says of its filters** is read in `tinker-pdf-cos`
(`streams.rs`), by the same rule where a stream is read, where it is unsealed
and where a save writes it again. A filter is given what stands in its own place
of `/DecodeParms`, whatever is in the places before it. One dictionary beside
several filters, which 7.3.8.2 does not have, is the first's, or a `/Crypt`'s
wherever that stands, since what it says is a name no other filter reads. An
image's codec is the last filter there is, and where the list is too short to
reach it, it has the last entry (`a_filter_is_given_what_stands_in_its_place`,
`a_stream_a_reader_takes_as_it_stands_is_written_so`).

**Brotli.** `/BrotliDecode` is a filter ISO 32000-2:2020 does not define: the
PDF Association's extension to PDF 2.0 adds it, as one RFC 7932 stream with no
header or trailer of its own, under Table 10's predictors, and it reads here
wherever Flate does — page content, images, object streams and
cross-reference streams. `brotli.rs` is an own decoder of the whole format:
simple and complex prefix codes, context maps, block types and their
switches, the ring of last distances, stored and metadata meta-blocks, and
the static dictionary under its 121 transforms. A symbol is one look in a
table of its code's bits, nine at most, and a walk of the canonical code past
that. It has two doors.
`apply_chain`'s keeps this crate's contract: a stream cut short, a broken
rule or the output ceiling keeps every byte decoded before it, as
`TruncatedInput`, `CorruptBrotliStream` or `OutputCapHit`. It also reads the
form RFC 9841 (§6) adds to a bare stream, the large window: a header RFC 7932
reserves, a window of up to 62 bits, and distance codes of up to 62 extra
bits, none able to reach past 2^63 − 4. `brotli_decode` is the strict door
WOFF2 uses, RFC 7932 alone: it returns the whole stream or a `BrotliError`,
because part of a font program is not a font.

**And a Brotli encoder.** `brotli_compress` writes a whole input as one RFC
7932 stream, and `brotli_encode.rs` is where; a save codes a document's
streams with it when `WriteOptions::coding` names it
([writing](writing.md)). The stream's window is the
smallest that holds the input, up to 4 MiB. A meta-block takes 256 KiB of it at
most, and is stored where its codes would save nothing. Cutting one into
commands, literals and then a copy, is what a `BrotliLevel` decides. `Fast`
takes the copy that saves most where it stands, of the last two distances and
four candidates of the same four bytes, and codes the block with one prefix
code of each kind. `Ratio` looks among ten of §4's short codes, forty-eight
candidates and every word of the static dictionary under every transform but
those that drop a word's first letters, and gives a copy up for a better one up
to four bytes on. `Dense` starts from `Ratio`'s commands, prices every symbol
at what the codes they would take charge for it, finds the commands that cost
least over every position by a shortest path, and does that again at the new
prices, keeping whichever parse was smallest. Above `Fast` a block's symbols
are cut into block types where what they are changes, contexts share a prefix
code where one of their own would save less than it costs to send (each
literal block type under the cheapest of §7.1's four modes), and the distance
alphabet takes the cheapest of twenty pairs of its two parameters. Every one
of those choices is made on a cost in sixty-five-thousandths of a bit, by
integer arithmetic, so a stream's bytes are a function of its input and level
alone.

**What follows a filter's end of data** — after the zlib checksum, `>`,
`~>`, RunLength's 128, or the byte LZW's code 257 or a Brotli stream's last
meta-block ends in — is `Warning::TrailingGarbage` only where a byte of it is
not white space (7.2.3). 7.3.8.1 keeps the end-of-line before `endstream` out
of `/Length`, and a producer that counts it in hands the filter that marker as
the last bytes of its input: at the first stage of a chain, or at a later one
where a stream's bytes were re-encoded whole. That marker holds no data, so
reading past it is no repair. A lone `~` is not a whole marker, and any byte
after it is garbage; the four bytes after a deflate stream are its checksum
whatever they are, and fewer than four are its absence, which costs no data.
RFC 7932 §9.2 fills the last byte of a Brotli stream with zero bits, and a fill
that is not zero is garbage too. A PNG's image data and a TIFF strip end where
their data does, so every byte after theirs is garbage.

**JPEG** (DCTDecode, 7.4.8; T.81): baseline (SOF0), extended sequential
(SOF1) and progressive (SOF2) — spectral selection, successive approximation
and EOB runs (T.81 G.1.1.1.1) all decode — and the **arithmetic** frames
beside them: **SOF9 and SOF10**, which are those same two
DCT processes with Annex D's entropy coder in place of Annex C's. **B.2.2's
twelve-bit precision decodes too**, outside the baseline frame where the clause allows it:
A.3.1's level shift is `2^(P-1)` rather than 128. `jpeg_decode` and the strip
decodes narrow the samples to eight on the way out, `>> (P − 8)`, with
`JpegPrecisionNarrowed` recorded, and `JpegImage::precision` says what the
frame declared. **`jpeg_decode_wide` keeps them**: the frame at full size and
at its own precision, `u16` samples in `0..2^P` with nothing narrowed or
reported narrowed — each component's transform level, or the sample a lossless
frame codes, replicated over the
columns and rows it covers, YCbCr and YCCK converted by the eight-bit
expressions about the frame's own level shift and ceiling `2^P − 1`, Adobe's
inverted CMYK turned against that ceiling — so a grey frame's sample narrowed
as the strips narrow is the byte they hand out. A render on a page of sixteen
bits a component asks for it (`docs/features/rendering.md`). Pixels are made a
strip at a time: one MCU row of each component dequantised, transformed by an
integer separable IDCT, replicated across the image's width and colour-converted
into the strip, so no whole-image plane is held beside the output
(`docs/design/jpeg-speed.md`). A progressive frame, and a sequential one in
several scans, fills a coefficient buffer covering the whole image and is
painted at the end; one that ends between two of its scans, with no EOI and a
component's coefficients or their last bits still to come, is painted from what
it has and reports `TruncatedInput`. **A sequential frame whose components all
arrive in its one scan streams** — entropy-decoded one MCU row at a time into
one MCU row of coefficients, each row painted as it completes — when its
sampling ratios divide and nothing after the scan (a frame header, a scan, a
`DQT`, an Adobe marker) changes what the end of the decode reads; the test build
decodes every sequential stream both ways and holds them equal. Huffman codes
are read through two-level lookup tables over a 64-bit word of bits, and the
transform makes each of its cosine table's products once, in `i32` lanes for
every block whose coefficients are within its bound and in `i64` past it; both
give the bytes the direct forms give, which the test build keeps to hold them
to.

**The lossless process** (Annex H), Huffman-coded, is **SOF3**, at every
precision from 2 to 16 bits (`jpeg/lossless.rs`). There are no blocks and no
transform: each sample is predicted by one of Table H.1's seven predictors, which
the scan names, and the difference, modulo 2^16, is coded in Table H.2's
categories. The first line of a scan and of each restart interval is predicted
from the left and starts at `2^(P − Pt − 1)`, every other starts from the sample
above it, and the samples are multiplied back by the `2^Pt` that the scan's point
transform divided them by (H.1.2.1, A.4). Its components come interleaved, by
their sampling factors, or each in a scan of its own, and the samples that filled
up an MCU are dropped (A.2.4). Samples of more than eight bits are handed out by
the twelve-bit frames' rule, their top eight with `JpegPrecisionNarrowed`
recorded, or all of them by `jpeg_decode_wide`; samples of fewer than eight are
widened to the nearest of 256 levels, which loses nothing. A colour is converted
as any frame's is, by the marker or the carrier — of eight bits or more after the
narrowing, and of fewer at the frame's own precision, where the middle level is
the one without colour. A frame of one scan streams, a strip of `8·Vmax` rows at
a time; a file cut inside its scan keeps what was decoded, the rest the middle
level, and says so; and a sample that comes out past its precision, which no
encoder's does, is held at the largest there is and the file reported as damaged,
`TruncatedInput` both.

**The strip decode takes a scale** (`JpegScale`): full size, or 1/2, 1/4 and
1/8 in the DCT domain, for every frame type, both coders and both precisions.
At `N/8` each block's top-left `N × N` coefficients are transformed into
`N × N` samples by the reduced transform `docs/design/jpeg-speed.md` defines —
`round(2^16 · C(u)/2 · cos((2x+1)uπ/2N))` cosines, each kept coefficient
clamped to `±2^20`, both passes summed exactly in `i64` and one rounding at the
end — and a subsampled component is reduced by the same factor before it is
replicated, so a `W × H` frame gives a `⌈W·N/8⌉ × ⌈H·N/8⌉` image whose strips
are `N · Vmax` rows. A block whose kept coefficients have no AC term, and every
block at 1/8, takes the full transform's DC level, so a flat block is the same
level at every scale exactly; any other reduced sample is within one level of
the definition evaluated in `f64`, which the tests hold. A lossless frame's
reduced sample is the mean of the ones it covers. `max_output` bounds
the frame's own samples at every scale, since the coefficients a decode holds
are the frame's, and a frame of more than eight bits is narrowed, and says so, at
every scale. `jpeg_decode_strips_sized` is the same decode at the scale a chooser
picks from the frame's own width and height, asked once, when the marker walk
reaches the frame's first scan — the decode a renderer makes that sizes the
image by the bytes rather than by what its dictionary says
(`a_sized_decode_asks_its_scale_of_the_frames_own_size`). `jpeg_decode` is the
full-size decode.
`JpegColor` names what came out: greyscale, RGB, or CMYK, with the frame's
luminance transform undone — YCbCr into RGB, and YCCK into CMYK as T.872 clause
7 defines it, the transform's red, green and blue the complements of the first
three inks and its black as it is coded. Whether there is a transform is the
stream's Adobe `APP14` marker's to say, by the twelfth byte of its segment
(T.872 6.5.3), and where the stream has none, the carrier's: `JpegTransform`,
which `jpeg_decode_as` and the strip and wide decodes take, is PDF's
`/ColorTransform` (Table 13), and `Unstated` leaves it to the component count,
three converted and four not (T.872 6.1)
(`components_are_converted_as_the_marker_or_the_carrier_says`,
`adobes_flag_is_the_twelfth_byte_of_its_segment`). A frame of four components
is never turned over. A stand-alone file under Adobe's marker holds the
complement of its ink, which is a fact about the file rather than about its
samples, so it is reported as a variant of its own, `CmykInverted`, for a
caller that opens the file as a picture.

**The arithmetic coder is `qm.rs`, and it is not `mq.rs`.** T.81 Annex D and
T.88 Annex E are cousins rather than the same coder: Table D.3 has 113 rows
against Table E.1's 47 and the two share exactly one `Qe` value, `X'0001'`,
where both bottom out; the MPS sub-interval sits at the base rather than the
LPS, so the comparison is `Cx < A` after `A = A - Qe` and the subtraction
happens on the other path; `Initdec` loads two whole bytes and starts `A` at
`X'10000'` rather than `X'8000'`; an `X'FF'` is followed by a stuffed **zero
byte** rather than a stuffed bit; and at a marker the decoder is fed **0-bits**
where T.88 feeds 1-bits. Each of those changes the decoded bits, so the two
modules are two implementations on purpose, and the one-value overlap is a test
rather than a sentence.

**What adjudicates it, and what does not — the two halves have different
answers.** The *coder* is adjudicated outright by published data: **T.81 K.4.1**
prints a 256-bit test sequence, the 32 bytes it encodes to, and Tables K.7 and
K.8's symbol-by-symbol traces of both directions. `qm.rs` decodes the published
bytes to the published decisions and encodes the published decisions to the
published bytes, which is the standing T.88 Annex H.2's fixture has here. The *statistical model* — F.1.4.4's Tables F.4 and F.5, and Table G.2 for
a refinement scan — has no such data behind it, because **T.81 publishes no
arithmetic-coded image**: K.4.1 is the only data in Annex K, T.83's own clause
4.4 says its test data ships on diskettes rather than inside the document, and
T.84 clause 4.2.1 says compliance data is obtained from ISO and the ITU. So the
model is transcribed from its clauses and pinned by **hand-derived decision
sequences**: each test states the decisions T.81's figures say an
encoder emits for a given block, and asserts both the coefficients that come
back *and the statistics bin every decision was taken against* — because a
model that uses the wrong bin still decodes correctly while every bin is in its
initial state, and asserting coefficients alone would let it through.

**CCITT** (CCITTFaxDecode, 7.4.6; T.4, T.6): G3 one-dimensional (`/K 0`), G3
mixed two-dimensional (`/K > 0`, each line announcing its mode with the tag
bit of T.4 4.2.1.3.1) and G4 (`/K < 0`). All the decode-relevant Table 11
parameters are honoured — `/K`, `/Columns`, `/Rows`, `/BlackIs1`,
`/EncodedByteAlign`, `/EndOfLine`, `/EndOfBlock` — with EOL, RTC and EOFB
recognised wherever they appear (T.4 4.1.2), and an EOL past fill of any
length, whether it starts on the byte boundary that `/EncodedByteAlign` names
or ends on it, as in a TIFF whose `T4Options` bit 2 is set. A row that will not
decode is one row, not the rest of the page: the row above is replicated with a
warning, which is the standard fax recovery. Codes are read by table lookup on a word
read at the cursor: a run's next thirteen bits index its colour's run table,
built at compile time from T.4's Tables 2, 3a and 3b, in one probe for a code
of up to nine bits and two through a second-level table for a longer one, and
a mode's next seven bits index a table of T.6's Table 1. Along a row, b1 and
b2 (T.4 Figure 1) are found by a cursor that carries on along the reference
line from where it last stopped, rather than by a search from the line's
start for every code, so a row costs steps in proportion to its changes
rather than to their square. It steps back only where a damaged code moves
`a0` left, and a reference line that decoded from damage into changes that
decrease is searched from its start, so every answer is the one a search
from the start gives; the G4 encoder finds b1 and b2 through the same
cursor. Runs are painted a byte at a time, and a decode keeps two change
lists for all its rows. Output is packed one bit per pixel, MSB-first, rows
byte-padded — exactly the shape `/BitsPerComponent 1`
describes, so `/ImageMask`, `/Decode` and `/ColorSpace` compose with a fax
the way they do with any other image.

**JBIG2** (JBIG2Decode, 7.4.7; T.88): the generic-region and symbol lineages.
The MQ arithmetic coder (T.88 Annex E) lives in its own module, `mq.rs`, shared
with the JPEG 2000 tier-1 coder — T.88 Annex E and T.800 Annex C are the same
coder — with `MqContexts::set_state` covering the one place the two callers
differ (T.88 E.3.6 against T.800 Table D.7). A JBIG2 row and a JPEG 2000
coding pass take the coder's registers into locals for their length and
write them back once, and its renormalisation shifts by a leading-zero
count, a step for each byte it reads, deciding exactly as E.3's flowcharts,
which its tests keep as the reference. Around it: clause 7 segment
headers with their referred-to lists, the embedded organisation of D.3 with
`/JBIG2Globals` read first, a whole file pasted into a stream in either of
Annex D's orders — each segment's data after its own header (D.1), or every
header to the end-of-file segment's and then every segment's data (D.2) —
generic regions under templates 0–3 with AT pixels
and typical prediction (TPGDON, 6.2.5.7), and MMR (6.2.6) through the same T.6
decoder a fax uses. 7.2.7's **unknown segment data length** is read too: a
header may decline to say how long an immediate generic region is, and the end
is then found by scanning for the row terminator the region's own coding uses —
`FF AC` for the arithmetic coder, `00 00` for MMR — with the real row count in
the four bytes after it. The scan starts past the adaptive pixels, because a
nominal AT pair is the bytes `FF FE` and a template-0 region carries four of
them.

**A generic region is decoded along its rows.** 6.2.5.7's context is carried
from pixel to pixel rather than gathered afresh, and its rows above are read a
byte at a time, one load per eight pixels per row. Where the adaptive pixels
sit at the figures' own places, which is what an encoder writes unless it has
a reason, the decided pixels are gathered and written a byte at a time too,
each row's last byte as the row ends; an adaptive pixel anywhere else is read
where the segment puts it, the row being decoded included, so that layout
writes each pixel as it is decided.

**Symbol dictionaries (6.5) and text regions (6.4) decode**, through the
shared coder and through Annex B's Huffman tables (below): Annex A's integer
procedures and A.3's symbol-index procedure over the shared
coder; 6.5's height classes with one coder and one adaptive context set carried
across every symbol in a dictionary, as 6.5.8.1 requires; 6.5.10's export runs
selecting across imported and new symbols; and 6.4.5's strip decoding — the
strip coordinate accumulating, the out-of-band value ending a strip, gaps
measured from the previous symbol's far edge, `SBDSOFFSET`, multi-strip regions
and all four reference corners. What a dictionary exports is keyed by segment
number, and a region's symbols are the concatenation of its referred-to
dictionaries' exports *in reference order* (7.4.3).

**Halftone regions and pattern dictionaries decode** (6.6, 6.7, Annex C), the
third lineage. A halftone region does not code pixels: it codes a grid of grey
values and stamps a pattern from its dictionary at each cell, which is how a
dithered photograph is coded compactly. The dictionary is one collective bitmap
with every pattern side by side, and the grid is Gray-coded across bitplanes
that share one coder and one context set — 6.5.8.1's rule met again in another
clause. `HRX` and `HRY` are an 8.8 fixed-point vector, so the lattice may be
sheared, and 6.6.5.1's `HENABLESKIP` leaves the cells that fall outside the
region uncoded. All four grey-scale templates, both codings and the skip path
decode; the MMR variant carries every plane in one datastream, each ended by
T.6's EOFB and **byte aligned** after it (6.2.6).

**Refinement (6.3) decodes too**, in all three of the shapes T.88 gives it:
6.5.8.2.2's single refinement and 6.5.8.2.1's aggregate inside a symbol
dictionary — where an aggregate symbol is itself a text region — 6.4.11's
per-instance refinement inside a text region, and the generic refinement region
segments of 7.4.7 (types 40, 42 and 43). Both of 6.3.5.3's context templates
are implemented, with 7.4.7.3's adaptive pair and 6.3.5.6's typical prediction.
A typical row is tested 32 pixels at a time: the reference's three rows about
the word are read as one word each and ANDed and ORed with their one-pixel
shifts, which marks every pixel whose nine reference pixels agree; a run of
those is written from the reference in one store, and only the pixels between
runs are coded, in raster order.
With them come 7.4.6.1's intermediate regions, which are decoded and kept
rather than drawn: a refinement region's reference is either one of those or,
failing that, whatever the page already holds under the region's own box
(6.3.2).

The refinement templates match T.88's Figures 12 and 13, and are held to the
corpus as well, which is sound for a reason worth stating where a reader will
meet it. A context index only labels an adaptive state slot — the decoder reads and writes
`state[cx]`, every slot starts identical, and the arithmetic coder's registers
are global — so relabelling every context through a bijection cannot change a
single decision, and the bit order in 6.3.5.3's figures is unobservable. Only
the *set* of positions is a fact about the format, and that set is held to the
pdf.js corpus, which codes one 399 by 400 picture a dozen ways: the encodings
that do not refine are ground truth for the ones that do, and every one
reproduces it with **0 pixels different**
([`jbig2_refinement.rs`](../../crates/tinker-pdf/tests/jbig2_refinement.rs)).
6.3.5.6's TPGRON slot does not survive the relabelling, so it is determined the
same way — one value in 8 192 reproduces its fixture, and one in 1 024 for the
narrower template.

That last rule is why a region whose referred-to dictionary is **absent or
refused is refused whole** rather than drawn from what did arrive: the
numbering is shared, so a missing dictionary does not cost its own symbols, it
renumbers all of them and every instance draws a different symbol at the right
place — a page that looks like text and says something else. T.88 Annex H.1's
own page 2 is that case, its arithmetic text region referring to page 1's
Huffman dictionary.

**Neither of a symbol's dimensions is in any segment header.** 6.5.5
accumulates both from `IADH` and `IADW` deltas inside the arithmetic coder, and
on the Huffman road from Annex B deltas inside the bit stream, so
[`jbig2_census.rs`](../../crates/tinker-pdf/tests/jbig2_census.rs) — which
shares no code with this decoder on purpose — can count symbols from the
headers and cannot measure one. It measures them by decoding, through
`jbig2_decode_measured`, and what it reports is what `MAX_JBIG2_SYMBOL_PIXELS`
and `MAX_JBIG2_SYMBOL_PAGE_MULTIPLE` are checked against.

[`jbig2_attribution.rs`](../../crates/tinker-pdf/tests/jbig2_attribution.rs)
names why each JBIG2-bearing corpus file that refuses is refused, by
`Jbig2Refusal`, and `Jbig2Refusal::is_malformed` says whether that is damage or
a capability.

Annex B's fifteen tables are **transcribed from ITU-T Rec. T.88 (02/2000)**,
which is published free of charge. B.3 assigns canonical codes from prefix
lengths alone, so a table decodes every input only if `sum(2^-len)` is one —
but a table can sum to exactly one and still be wrong, so completeness is
necessary and not sufficient.

What holds them: the transcription, the standard's own printed Encoding
column beside each line (`the_codes_b3_assigns_are_the_ones_the_standard_prints`),
Annex H coding the same two symbols twice — once with `SDHUFF`, once through
the MQ coder — which decode byte-identically, and
[`jbig2_lineages.rs`](../../crates/tinker-pdf/tests/jbig2_lineages.rs), which
requires every corpus file selecting one of them to draw the same picture as
the files that do not
([design/jbig2-symbol-text.md](../design/jbig2-symbol-text.md)).

B.3's assignment runs in 64 bits and stops at 32. The prefix lengths it is
handed are often the file's: a clause 7.4.13 table's (up to eight bits of
`HTPS` each), or a text region's symbol code lengths (7.4.3.1.7). A complete
code whose longest prefix is 32 bits takes the running sum to exactly 2^32, and
an over-subscribed one gets there sooner, so 32 bits would overflow (ruling 1).
A line longer than the 32 bits the decoder reads is kept in its table and is
never chosen. A range line's offset can be 32 bits wide, and it is added in 64:
a value outside `i32` ends the read rather than wrapping into a plausible wrong
number.

**A region in the colour of a palette** (T.88's Amendment 3, a generic region
or a text region) is drawn by `jbig2_decode` as its shape. ISO 32000-1 7.4.7 has
the image of the filter be one bit a pixel, so in a PDF what such a region
paints is black whatever its colour, what it does not paint leaves the page as
it was, and `Jbig2Refusal::ColourExtension` says that its colours are gone.
`jbig2_decode_coloured` gives the same page with them, to a caller whose page is
not a PDF's: the one-bit rows, for each pixel its place in a list of colours,
and the list, each colour the space its palette names and the bytes it wrote
there. A region has the amendment's thirty-two colours and after them those of
every palette segment it refers to. A generic region is in one of them, and a
text region in one for each symbol instance, run-length coded by T.45; a region
of black and white takes the colour off every pixel that it changes. `max_output`
covers the rows and the two bytes a pixel together. A palette that is shorter
than it says or whose header 7.4.16.1 does not have (`ColourPaletteMismatch`), a
colour section that is not 6.4.12's (`ColourSectionMismatch`) and an id past the
colours there are (`ColourIndexOutOfRange`) refuse the region there, and leave
it its shape in `jbig2_decode`, which reads none of them.

Polarity is returned in JBIG2's own sense (1 = black, 6.2.2); the inversion
belongs at the PDF boundary beside `/ImageMask` and `/Decode`. A file whose
page composited no region at all is refused rather than returned as a blank
white page that reads as a successful decode of a blank scan.

**JPEG 2000** (JPXDecode, 7.4.9; T.800): the JP2/JPX box container of Annex I
and bare J2K codestreams, Annex A marker segments with COC and QCC overriding
per component, Annex B tier-2 — tag trees, packet headers, precincts, all
five progression orders (B.12) over B.12.2's **progression order volumes**,
and A.7.4's and A.7.5's packed packet headers
in both places they can live — Annex D tier-1 on the shared MQ coder,
Annex E dequantisation, both Annex F inverse wavelets (the reversible 5/3 and
the irreversible 9/7 in fixed point), **Annex H's region of interest** and the
Annex G and I colour pipeline, palettes and `cdef` included. **All six of
Table A.19's code-block styles decode**: segmentation symbols (D.5's integrity
check), `RESET`'s return to Table D.7's states at every pass boundary,
`VERTICALLY_CAUSAL`'s stripe that depends on nothing beneath it, `PREDICTABLE`,
which constrains an encoder and leaves a decoder's reading unchanged, D.6's
selective arithmetic coding bypass and D.4's termination on each coding pass. An opacity channel is carried out separately in
`JpxOpacity` because what it is *for* is `/SMaskInData`'s rule (8.9.5.4) and
that decision stays outside the crate. The decoder's stance is that a wrong
JPEG 2000 decode looks like a photograph — the inverse wavelet smooths wrong
coefficients into a plausible image — so everything not implemented is refused
by name, and two integrity checks (packet lengths, the D.5 segmentation
symbol) catch a mis-parse before any pixel exists.

A tile finds its tile-parts through an index of them, and a component its COC,
QCC and RGN among a tile-part's by their order, so a codestream of the 65 535
tiles A.5.1 allows, or one whose every tile overrides every one of thousands of
components, costs its tiles and never their square. A coefficient of a region
of interest is realigned by H.1 and, on the reversible path, taken whole: a
lossless picture stays lossless under any region.

**Tier-1 forms a context from one word.** A code-block's state is a `u64`
word to each column of each four-row stripe: σ over a window three columns
wide and six rows tall around the column's four coefficients, the signs D.3
reads, and the four coefficients' π and refined flags. So each context of
Tables D.1, D.3 and D.4 is a mask and a lookup, in tables the crate builds
at first use from its transcriptions of those tables, and a coefficient
that becomes significant sets its bits in the words around it; magnitudes
and the plane each coefficient is known to stay one a coefficient. The
encoder keeps the transcribed state, a flag a coefficient, and the packed one
is held to it at every coefficient after every pass and at every
neighbourhood a word can hold ([design](../design/jpx-speed.md)). A
code-block whose passes stop short of the band's lowest plane, as a stream of
fewer layers than were coded has, is reconstructed at the middle of what each
coefficient is known to, on both paths: (E-6) for the 9/7 and (E-8) for the
5/3, whose coefficients are exact only where every plane arrived (E-7). Both
inverse wavelets lift the plane where it lies, along each row and then a
whole row at a time down the columns, with the symmetric extension taken at
a line's ends by index: the 5/3 in its `i32` samples, wrapping, and the 9/7
in its own `i32` samples wherever the samples a pass reads are small enough
that no intermediate leaves them (within `2^25` at Q12, 8 192 sample units),
in `i64` rows otherwise, every product and rounding in the standard's order
either way. A line of one sample is scaled rather than lifted (F.3.6): the
5/3 halves one at an odd index, and the 9/7 leaves it as it is, because its
planes hold a coefficient without its sub-band's gain (Table E.1), and at an
odd index the halving is what takes that gain out.

**A decode can drop resolution levels.** `jpx_decode_request` takes a
`JpxRequest` whose `discard` drops the top levels of every tile-component:
tier-1 decodes no code-block of a dropped resolution, the inverse wavelet
stops at resolution `N_L - discard`, and the image comes back on the
reference grid reduced by `2^discard` as T.800 B.5 gives it — every
coordinate `ceil(x / 2^discard)`, the image area's and each tile's, a
subsampled component replicated on the reduced grid as on the full one. A
discard past the levels the codestream can drop is clamped to them, and
`JpxImage::discard` says what was applied, `JpxImage::levels` how many
could have been: the fewest any tile-component has, and none where a `pclr`
palette maps a component (I.5.3.4) — its samples are indices, which a lower
resolution would average into indices neither sample chose, so such a
codestream is the same picture only whole and is decoded whole at every
discard, though a window of it is still a window. Beside the image comes a
`JpxCounts`, the levels synthesised and the code-blocks decoded, which a
caller adds to its own tally (guard A7's leaf half). `jpx_decode` is the
request at its default, the full image, and every committed codestream's
decode there is pinned in `tests/jpx_decodes.rs` by its CRC-32
([design](../design/jpx-speed.md)).

**And a window.** The request's `window`, a `JpxWindow` of the image a
decode at that discard returns, in its own pixels, asks for that rectangle
alone: the decode returns its samples, clamped to the image, and they are
the same rectangle of the whole decode sample for sample; a window holding
no pixel of the image is an empty image. What the window reads is worked
out from the top down, per tile-component: each level's synthesis of the
samples it must produce reads them widened by the filter's reach, two
samples for the 5/3 and four for the 9/7 (F.3.8), its even positions are
the level below's and its odd ones the high bands' (F.3.3), so tier-1
decodes only the code-blocks holding a coefficient read, the synthesis
lifts only the rows and columns read, and G.2's transform, G.1's level
shift and the copy into the image run over the window alone. A tile the
window misses is neither decoded nor synthesised; tier-2 still reads every
packet header, since a packet's place is known only from the headers before
it. Without a window every sample is decoded as before. **A window refuses
whatever the whole decode refuses**, for the same reason: a code-block it
leaves out is accounted for as decoded — its pass count checked and its whole
cost charged, in its place — a tile-component that signals segmentation
symbols decodes every block whatever the window, since D.5's check is made
only by decoding, every tile's structure is checked as reconstructing it
would check it, and the output is charged at the image a decode at the
discard returns whole. So a window of a damaged codestream draws exactly
where the whole decode draws, the crop of it, and refuses where it refuses;
E.1's clamp is reported by a decode that reads the coefficient it clamps.

**`BYPASS` and `TERMALL` are two capabilities over one mechanism.** What
they share is B.10.7.2's *multiple codeword segments*: with either set, a
code-block's contribution to a packet is signalled as `K` lengths rather than
one, where `K` counts the coding passes Tables D.8 and D.9 terminate plus the
last pass the packet includes. Tier-2 therefore hands tier-1 a **list** of
segments rather than one byte range, and tier-1 opens a fresh reader on each —
an MQ decoder re-initialised per D.4.2, or D.6's raw one. That is not the same
thing as `RESET`: the decoder's registers are re-initialised and Table D.7's
context states are not. What they do *not* share is D.6's raw
reader. `TERMALL` adds no new way of reading a decision; `BYPASS` makes the
significance propagation and magnitude refinement passes from the fifth
bit-plane down carry raw bits, with their sign taken straight from the stream
by equation (D-2) rather than through D.2.2's context and XOR.

**The progression order change is a bound on the loops, not a second
sequencer.** A POC marker segment (A.6.6) is a list of progressions, and
B.12.2 says what each one is: B.12.1's "for loops" limited by (B-21)'s start
and end points — `CSpod <= i < CEpod`, `RSpod <= r < REpod`, `0 <= l < LEpod`
— with its own Table A.16 order. So tier-2 walks a list of *volumes*, and a
codestream with no POC is one volume covering everything, which is B.12.2's
own first sentence rather than a special case. Two rules of the clause are
easy to miss and both are implemented: every volume's layer loop starts at
zero and a packet already emitted is not emitted again (A.6.6 on `LYEpoc`),
which is what makes "the layer always starts with the next one"; and a tile's
own volumes may be spread across its tile-part headers (B.12.3's Figure
B.15b), joined in `TPsot` order, provided the first tile-part header carries
one. The three positional orders visit a precinct where its origin falls on
the reference grid, and, where a tile cuts its first precinct short, at the
tile's first row or column: B.12.1.3's test that `trx0 · 2^(NL − r)` is not a
multiple of `2^(PPx + NL − r)`, at every resolution. A last tile-part whose
`Psot` is zero holds the data up to the EOC (A.4.2).

*What a skipped POC costs is pinned.* T.800 J.10's own
two published packets, swapped and described by a two-volume POC, decode to
J.10.5's nine published samples; the identical bytes with the POC removed
decode **cleanly, with no warning**, to `128, 128, 129, 148, 129, 121, 159,
66, 179` instead of `101, 103, 104, 105, 96, 97, 96, 102, 109`
([`jpx_poc.rs`](../../crates/tinker-pdf-filters/tests/jpx_poc.rs)). That is
the "a wrong JPEG 2000 decode looks like a photograph" claim above, on the
standard's own bytes.

*One limit, named.* B.12.3 allows a POC to "describe more progression order
volumes than exist in the codestream" and lets "the last progression order
volume in each tile" be incomplete. A volume naming resolution levels or
components the tile does not have is clamped and contributes no packets, so
the common form of that is decoded. A codestream whose volumes describe more
*packets* than its tile data holds is refused on the exact-consumption check
— the same refusal a truncated codestream with no POC already earns here, so
this is one rule rather than two.

**Packed packet headers are one reader, not two.** PPM (A.7.4) moves every
tile's packet headers into the main header and PPT (A.7.5) moves one tile's
into its tile-part headers; B.10 names all three places a header can be. A
packed header is byte for byte the header that would have been in the bit
stream — A.7.4: "The contents are exactly the packet header which would
have been distributed in the bit stream as described in B.10" — so tier-2
parameterises *where the header bits come from* and leaves B.10's syntax in
one place. The bodies never move, so a packet's body still comes from the
bit stream; SOP stays with the body and EPH moves with the header, which is
A.8.1 and A.8.2 respectively. Both streams are then held to the same
exact-consumption check, and the seams the clauses name — each `Nppm` run's
end, each marker segment's end — must fall between two headers rather than
inside one.

[`jpx_attribution.rs`](../../crates/tinker-pdf/tests/jpx_attribution.rs)
names the *internal* refusal for every corpus file that carries a JPX stream,
rather than the coarse warning.

**Container codecs, not `/Filter` names.** No PDF stream is a PNG file, but
the archive formats need one, so the crate also exports a PNG decoder
(ISO/IEC 15948): all fifteen legal colour-type/bit-depth pairs, Adam7
interlace, `tRNS` in all three forms, and palettes applied with a bounds
check — an out-of-range index becomes a black pixel with a warning rather
than a refusal of every pixel that was fine (ruling 2). `png_scan` serves the
pass-through path: it walks chunks, checks every CRC and hands back the
concatenated IDAT without inflating it, and `PngScan::idat_matches_header` is
the check the path makes before it places those bytes: one streamed inflate,
keeping only the inflater's window, that holds the data to every row the
header describes, each led by a filter type 9.2 defines, in a zlib stream that
reads as `/FlateDecode` reads it with no repair. An `iCCP` chunk (11.3.3.3)
comes back as `PngScan::profile`, a `PngIccp` of the profile's name and its
compressed bytes, which `PngIccp::inflate` turns into the profile under the
caller's `Limits` — one zlib stream read clean, or nothing; a second `iCCP`,
one after PLTE or IDAT, and one whose name, null or compression method
11.3.3.3 does not allow are dropped with `PngChunkDropped`. Beside it sit `inflate_raw` (RFC 1951
with no wrapper, for ZIP entries) and `crc32` — the reflected-polynomial
CRC-32 that ZIP (APPNOTE 4.4.7) and PNG (5.3) both carry, with a resumable
`Crc32` for checksums over non-adjacent slices; and `xxh64`, XXH64 with a
seed of zero, the checksum a Zstandard frame carries (RFC 8878 §3.1.1) and
the hash stream deduplication buckets by, kept here because the archive
crate and `tinker-pdf-cos` both reach this crate and neither reaches the
other.

**And gzip, over those two.** `gzip_member` reads one RFC 1952 member: the
ten-byte header, whose ID1, ID2 and CM it checks and whose reserved flag bits
it refuses, as 2.3.1.2 asks; the optional fields its flags declare, in 2.3's
order — the extra field skipped by its XLEN and handed back as written, the
file name and the comment read to their terminating zeros, the CRC16 checked
against the CRC-32 of the header before it; the deflate data inflated through
`inflate_raw` under the caller's `Limits`; and the trailer's CRC32 and ISIZE
checked against what inflated. `GzipMember::end` says where the member
stopped, and `gzip_decode` reads a file's members one after another (2.2),
their data concatenated under one ceiling, refusing bytes after a member that
begin no member. Every failure is a `GzipError` naming it, and nothing is
repaired or cut: its callers are the `SVG ` table's compressed documents
([colour fonts](../design/colour-fonts.md)) and a document that came in a gzip
file ([opening](opening.md)), which are read whole or not at all. `is_gzip` is
the question before it: ID1, ID2 and CM 8.

**And a PNG *encoder*.**
`png_encode` takes an interleaved 8-bit raster and returns a whole file:
signature, IHDR, IDAT, IEND, each chunk's CRC over its type and its data;
`png_encode_samples` takes an image's own samples in any pair Table 11.1
permits, with a palette, a `tRNS` and an ICC profile beside them (below). It
is here rather than in the tool that wanted it because a PNG file *is* the
three things that already lived here and nowhere else — a zlib stream (10.3 is
RFC 1950, which `ZlibDeflater` writes), 9.2's row filters (`predictors.rs`,
which PDF's `/Predictor 15` adopted wholesale) and a chunk CRC-32 — so any
other home would have had to reach for all three or copy them.

The file is written as it is made. Each row is costed under the five filters
in one integer pass, filtered once with the cheapest, and its type byte and
bytes go to a zlib stream at `DeflateLevel::Fast` — the fast level for
rendered output is H-42's answer (ruling 23) — which appends each block to
the open IDAT chunk as it completes; a chunk is closed, its length written
and its CRC taken over its type and its data, once it reaches 64 KiB and at
the end, and one zlib stream spans them all (10.3). So the writer holds three
rows, the deflater's fixed state and the file, and no whole filtered image,
whole compressed stream or stored copy. `png_encode_counted` returns the file
with a `PngHeld`: `image_scratch`, the most bytes held at once in buffers
sized from the image rather than from a row or a constant, none, and `peak`,
the most held at once with the file — plain numbers handed back, since this
crate keeps no tally (ruling 8).

**The rows can come in bands** ([design/banded-output.md](../design/banded-output.md)).
`PngWriter::new` takes a `PngLayout` — the width, the height and the colour
type — and appends the signature and IHDR to the caller's output;
`PngWriter::rows` takes the next `PngRows`, any number of rows `stride` bytes
apart, filtering the first against the last row of the band before, and
appends every IDAT chunk they close; `PngWriter::finish` appends the last
chunk and IEND and hands back the `PngHeld` of the writer itself. Each call
appends whole chunks, so a caller drains its output whenever it likes and
holds the file nowhere. `png_encode` is this writer handed every row at once,
and a raster handed over in bands of any height writes the same bytes: the
deflater is handed each row's type byte and then the row in pieces of at most
64 KiB whatever band the row arrives in, its output depends on its input alone,
and a chunk closes after the write that brings its data to 64 KiB or more and
at the end — so the chunks close at the same writes. A chunk's length precedes
its data, so the chunk being filled is the writer's until it closes, reserved
once at its bound: its data under 64 KiB before a write and what one write can
append, 203 059 bytes, or the whole stream's bound for a picture whose stream
is shorter. The writer refuses, appending nothing, a band of more rows than the
picture has left and a finish short of its height (`PngEncodeError::RowCount`),
and a band whose stride overlaps its rows or whose buffer is short, as
`png_encode` refuses a raster.

All five of 9.2's filter types are emitted, chosen per row by **the minimum
sum of absolute differences** the specification itself recommends in 12.8,
with the filtered bytes read as *signed* (a byte of `0xFF` is a difference of
minus one, and the unsigned reading rejects exactly the rows a filter helped
most). The five sums are taken in one pass over the row, each byte's five
filtered values formed from its neighbours and each added to its own sum, so
they are the five costs the filters would give one at a time. Integer
arithmetic throughout, ties to the lowest-numbered filter, so the chosen
filter and therefore every compressed byte is identical on every target
(ruling 4). Across PngSuite each of the five is asserted to be chosen
for some row, because an encoder emitting type 0 everywhere would round-trip
perfectly and exercise 9.2's other four formulas on neither side.

**Two doors, one writer.** `png_encode`'s `PngSource` and `PngWriter::new`'s
`PngLayout` are a rendered page's door: four colour types — 0, 2, 4 and 6 — at
**eight bits a component**, because `tinker_pdf::Bitmap` stores a byte a
channel, so **a 16-bit PNG decoded and re-encoded through it comes back at
8-bit precision**, which is stated at the assertion that compares them.
`png_encode_samples` and `PngWriter::with_format` take a `PngFormat`, an
image's own door (`docs/design/image-files.md`): any of Table 11.1's fifteen
pairs — greyscale at 1, 2, 4, 8 and 16 bits, truecolour and both alpha types
at 8 and 16, indexed at 1, 2, 4 and 8 — its rows the samples as an image holds
them, packed most significant first below eight bits and big-endian at
sixteen, written at their own depth and filtered with 9.2's unit for the pair,
a pixel's bytes or one; with `PLTE` (11.2.3) — required for an indexed image,
no longer than its depth indexes, allowed for truecolour with or without alpha,
refused for greyscale — `tRNS` (11.3.2.1) in its colour type's form, a key
within the depth's range and no more alphas than entries, and `iCCP`
(11.3.3.3), a `PngProfile`'s name and its profile as a zlib stream, in 5.6's
order: `iCCP`, `PLTE`, `tRNS`, then the data. A format a PNG cannot carry is
refused by name before a byte is written (`PngEncodeError::BadColourTypeDepth`,
`PaletteLength`, `MissingPalette`, `PaletteNotAllowed`, `PaletteTooLarge`,
`BadTransparency`, `BadProfile` for a name 11.3.3.3 does not allow or a profile
too long for a chunk). The eight-bit door is the other's four layouts at depth
8 with nothing beside them, so the two write one file for one eight-bit
picture; `png_encode_bilevel` is greyscale at one bit through it, and
`png_with_profile`, which puts the same `iCCP` after an eight-bit file's IHDR,
writes the bytes the samples door writes for that picture and profile. The
writer never *chooses* a palette for a truecolour raster, because that is a
compression decision that costs a second pass over the raster to sometimes save
bytes and the row filters already take the flat regions it would, and it writes
no interlace, because Adam7 exists so that a partial download shows a blurry
whole image and nothing here writes to a socket. Both are read by
`png_decode`, which is the direction that matters: a file somebody else wrote
may be interlaced; a file this engine writes is one raster.

One asymmetry is deliberate and worth knowing about: `png_encode` does **not**
charge `MAX_PNG_SAMPLES`. That cap is a reader's budget against a thirteen-byte
IHDR asking for 2^63 samples, and charging it on the way out would refuse a
legal picture — a page at `MAX_PAGE_PIXELS` (67.1 Mpx) is 268 million samples
as RGBA, four times the ceiling. So the largest page this engine renders writes
a PNG this crate's own decoder will not read back.

**Two bilevel encoders sit beside it**, both shaped like `png_encode`:
a borrowed raster with an explicit stride, plain numbers beside it, a free
function returning `Result<Vec<u8>, _>`, and a refusal enum whose every variant
is a caller mis-describing its own buffer rather than damage in something read.

`ccitt_g4_encode` takes a `CcittSource` and writes **ITU-T T.6 two-dimensional
coding** — PDF's `/CCITTFaxDecode` at `/K` negative, and JBIG2's MMR (T.88
6.2.6) with `end_of_block` off. Pass, vertical and horizontal modes off T.6
§2.2.4's flow diagram; the full T.4 run tables, both make-up tables, Table 3b's
shared extension and the rule for a run past 2 623 pels; `/BlackIs1` either
way; EOFB on request. It writes G4 and nothing else — no `/K` zero, no `/K`
positive with its per-line tag, no TIFF compression 2 with byte-aligned rows,
no uncompressed mode — because each of those is a different framing around the
same row coder, G4 is smaller than all of them on every image, and a caller
that wants one should have to ask.

`jbig2_generic_encode` takes a `Jbig2GenericSource` and writes **T.88 6.2.5's
arithmetically coded generic region**: all four templates of Figures 8 to 11
with their adaptive pixels anywhere in Figure 7's field, 6.2.5.7's typical
prediction, over the public `MqEncoder`.
`jbig2_generic_region_segment` wraps that in 7.4.1's region information field
and 7.4.6.2's flags, which is one segment's *data* and not a JBIG2 file: no
page information segment, no file header, no D.3 embedded-stream assembly.
Refinement, halftones, pattern dictionaries and USESKIP are not written, nor
any part of the symbol lineage in Huffman codes. MMR generic regions are not
written *here* either, because `ccitt_g4_encode` is the coder 6.2.6 defers to
and a second copy would be a second thing to get wrong.

**The symbol lineage is written without loss**
([design/jbig2-symbol-text.md](../design/jbig2-symbol-text.md), "The symbol
encoder"). `jbig2_symbol_dictionary_segment` takes a
`Jbig2SymbolDictionarySource` — a template, its adaptive pixels and a list of
`Jbig2Raster`s — and gives 7.4.2's segment data for a dictionary of those
symbols, numbered as they are listed, in arithmetic coding by height class.
`jbig2_text_region_segment` takes a `Jbig2TextRegionSource` — the region's size,
the size of every symbol the dictionaries it refers to export, and a list of
`Jbig2Instance`s, each a symbol's number and where its upper left corner goes —
and gives 7.4.3's segment data for a region that draws them by OR. How many rows
its strips have, what SBDSOFFSET takes off every gap and how far above the
region its strips are counted from are the caller's.

`jbig2_page` codes a page whole, in D.3's embedded organisation. A `Jbig2Page`
is two streams: the `globals` a reader is given beside the page, and the page's
own, its page information and its regions, with nothing to end the page or the
file. `Jbig2PageCoding::Generic` is one generic region and no globals.
`Jbig2PageCoding::Symbols` is a dictionary of the connected shapes the page has
more than once, a text region that draws them where they stand and a generic
region of the rest, wherever that is shorter by more than the `overhead` the
caller says a second stream costs, and the one region where it is not. A shape
becomes a symbol where its pixels cost the one region more than the dictionary
and its instances do, and the symbols are held to half the work
`MAX_JBIG2_WORK_MULTIPLE` allows a decoder, so no page of symbols is one its
reader refuses.

**And a stand-alone JBIG2 file from an embedded stream.** `jbig2_file` takes a
stream in T.88's embedded organisation (D.3) and the bytes of the globals it
shares, and frames them as Annex D's sequential organisation without touching
a segment (`docs/design/image-files.md`, FT-29): D.4's header — the
identification string, the flags with bit 0 set (sequential) and bit 1 clear
(the page count known), a page count of 1 — the globals' segments, the
stream's segments, then an end-of-page segment for the page the stream's page
information segment is associated with and an end-of-file segment, each with
no data and numbered one and two past the largest segment number the two
hold. `jbig2_decode` of the file with no globals is the stream's with them. A
stream that already ends its page or the file is ended once, and white space
after an input's last segment is not a segment. What it cannot frame is
refused by name, `Jbig2FileError`: an input opening with D.4's header
(`NotEmbedded`), segments that do not read whole (`Truncated`), a stream with
no page information segment (`NoPage`), a segment of another page, an end
segment among the globals or an end-of-file segment before the stream's last
(`Misplaced`), and numbers that leave none for the end segments
(`Numbering`).

**And back: the embedded streams of a stand-alone file.** `jbig2_pages` takes a
JBIG2 file, in the sequential organisation or in the random-access one (D.1,
D.2), apart into what ISO 32000-1 7.4.7 has a document hold: `Jbig2Embedded`, the
segments of page 0, which its pages share, and for each page its own
(`Jbig2FilePage`), numbered page 1, with its size and the resolution its page
information states. No byte that is coded is changed, and the file's header and
the segments that end a page and the file are in neither. What does not come
apart is refused by name (`Jbig2PagesError`).

**And a JPEG 2000 file from a codestream.** `jp2_file` puts a bare codestream of
one component, or of three, into the four boxes a file has to have (T.800 I.2.2),
as grey or as sRGB; one that no such file can say the colour of is `None`.
`JpxHeader::plain` says of a file that it has one picture to show, where a JPX
file (T.801 Annex M) may have more than a decode makes of it, and
`JpxHeader::said_once` that it says its colours in one `colr` box and the depth of
its samples in its image header alone, which PDF/A asks of one.

**What adjudicates them is third-party data in both directions.** A round trip
through this crate's own decoder proves the two halves of one misunderstanding
agree, so it is never the claim:

- **ITU-T T.4 Tables 2, 3a, 3b and 4** — read twice (once out of the text
  layer, once off the rendered pages at 170 dpi), and all 195 run-length
  entries asserted against that transcription. No fixture in the
  tree has a run longer than 63, so this is the only guard on a make-up code.
- **ITU-T T.88 Annex H.1** publishes a 54 × 44 bitmap *and* the bytes its own
  encoder produced for it twice over: segment 4 is 26 bytes of MMR and segment
  11 is nine bytes of arithmetic generic region at template 0 with TPGDON.
  Encoding the published picture and comparing with the published bytes leaves
  an encoder nowhere to hide. Annex H.2's thirty bytes pin the MQ coder
  underneath independently. H.1 prints its symbols too, and where its text
  regions put them: its two arithmetic dictionaries, segments 9 and 16, are the
  bytes those symbols encode to, and its arithmetic text region, segment 10,
  the bytes those placements do
  ([`jbig2_annex_h.rs`](../../crates/tinker-pdf-filters/tests/jbig2_annex_h.rs)).

One limit is recorded rather than glossed: **no published bitstream can pin the
context numbering.** A context index is a label into an array whose slots all
start identical, so any bijection of the numbering is invisible to a coder.
T.88's Figures 8 to 11, transcribed pixel by pixel, are what pin it
(`template_context_bits_match_the_figures`), and they pin all four templates
rather than the one the annex uses.

**One caller outside the tests, and only when asked**: the facade's save
door recodes image XObjects through G4 and `jbig2_page` (and `jpeg_encode`)
when `SaveOptions::images` names them, and writes a page's globals as a stream
of their own ([writing](writing.md)). The cos writer's contract — it never
re-encodes image bytes — is unchanged ([creation](creation.md),
[ROADMAP](../ROADMAP.md)).

**And a JPEG encoder.** `jpeg_encode` takes a `JpegSource` — the same borrowed
raster, explicit stride and plain numbers as the other three — and writes
**ITU-T T.81's baseline process**: sequential DCT, Huffman coding, 8-bit
precision, one SOF0 frame, one scan, `Ss = 0`, `Se = 63`, `Ah = Al = 0`, SOI to
EOI with no abbreviated form. `JpegProcess::Progressive` asks for **Annex G's
progressive process** instead, an SOF2 frame within the same bounds.
Everything else T.81 defines is excluded rather than half-built, each named in
the module header with its reason: extended sequential, arithmetic (Annex D's
QM coder — which the decoder beside it reads, and writing one would need an
encoder-side model this does not have), lossless, hierarchical and
differential, 12-bit precision, and four-component CMYK and YCCK — whose
meaning comes from Adobe's APP14 and not from T.81 or T.871, so writing one
would be inventing a convention.

Five things are settled, each against a published clause rather than against
what other encoders do:

- **Colour.** T.81 A.1 specifies no colour space at all; it codes numbered
  components. The published outside is **ITU-T T.871 clause 7**, the same
  YCbCr the decoder inverts, so exactly two source colours are written — one
  component with no transform, or three through clause 7's **exact** forward
  equations with the JFIF APP0 clause 10.1 requires, so a reader is *told*
  which YCbCr it is rather than guessing from the component count.
- **Sampling factors are named by the caller and never inferred.** 4:4:4 or
  4:2:0, defaulting to 4:4:4. T.81 recommends no factors; choosing them from
  the pixels would make the output depend on image content in a way the caller
  cannot predict; and subsampling is a lossy colour decision, so a caller who
  did not ask for it should not silently get chroma back through a box filter
  and a replicate.
- **Quantisation, and the caller who wants a quality number.** T.81 publishes
  one pair of tables, K.1 and K.2, and one thing to do to it: K.1's own "if
  these quantization values are divided by 2, the resulting reconstructed image
  is usually nearly indistinguishable from the source image". `JpegPreset`
  names those two settings and one on either side of them, each a scaling of
  the printed tables (below), and `JpegQuantisation::Tables` takes the caller's
  own. There is deliberately **no `quality: u8` from 1 to 100**: every such
  scale in circulation is some program's private convention, none of them is in
  T.81, T.83 or T.871, and shipping one would put a number in this crate's
  public API that no published document adjudicates. What the format carries is
  the table, so a caller who wants a quality no preset is supplies the table
  and gets exactly it.
- **Huffman tables.** `JpegOptions::huffman` is Annex K's typical tables by
  default, which code every image and keep nothing. `JpegHuffman::Optimised`
  gives the frame tables of its own symbols, built by **K.2's procedure**: the
  coefficients are kept, two bytes each, and the scan runs over them twice,
  once to count its symbols and once to write them. A frame carries its
  tables, so every decoder reads either, and the coefficients and every
  decoded sample are the same; the stream is smaller. In a progressive frame
  every scan has tables of its own, end-of-band runs among their symbols.
- **Progressive scans.** A progressive frame holds the baseline frame's
  coefficients and decodes to its samples, and sends them for the whole image
  in every scan, coarse before fine. G.1.1.1 bounds a script and publishes
  none, so there is one, the same for every image: the DC coefficients of all
  components but their last bit; each component's band 1 to 5, and then its
  band 6 to 63, but their last two bits; its next bit; the last bit of the DC
  coefficients; and the last bit of the rest. No coefficient is finished
  before the last scan, so writer and reader both keep all of them, which is
  why the process is the caller's to name. Blocks with nothing more to code in
  a band are ended together, up to Table G.1's 32 767 of them, on the scan's
  own tables; Annex K's have a code for one. An MCU is one block where a scan
  has one component (A.2.2), and `restart_interval` counts those.

**The presets, table by table.** A preset is named for what is done to T.81's
printed tables, and says nothing about how the result looks. Each entry is the
printed one times the preset's scaling, rounded half up, and a coefficient
comes back at most half its entry from where it was, so each preset bounds
about twice the error of the one before it. Here each is given in natural order,
eight entries a row as T.81 prints them: the luminance table, from K.1, on the
left, and the chrominance table, from K.2, on the right.

```text
annex-k-quartered: the printed entries times 1/4
  4   3   3   4   6  10  13  15      4   5   6  12  25  25  25  25
  3   3   4   5   7  15  15  14      5   5   7  17  25  25  25  25
  4   3   4   6  10  14  17  14      6   7  14  25  25  25  25  25
  4   4   6   7  13  22  20  16     12  17  25  25  25  25  25  25
  5   6   9  14  17  27  26  19     25  25  25  25  25  25  25  25
  6   9  14  16  20  26  28  23     25  25  25  25  25  25  25  25
 12  16  20  22  26  30  30  25     25  25  25  25  25  25  25  25
 18  23  24  25  28  25  26  25     25  25  25  25  25  25  25  25

annex-k-halved: the printed entries times 1/2
  8   6   5   8  12  20  26  31      9   9  12  24  50  50  50  50
  6   6   7  10  13  29  30  28      9  11  13  33  50  50  50  50
  7   7   8  12  20  29  35  28     12  13  28  50  50  50  50  50
  7   9  11  15  26  44  40  31     24  33  50  50  50  50  50  50
  9  11  19  28  34  55  52  39     50  50  50  50  50  50  50  50
 12  18  28  32  41  52  57  46     50  50  50  50  50  50  50  50
 25  32  39  44  52  61  60  51     50  50  50  50  50  50  50  50
 36  46  48  49  56  50  52  50     50  50  50  50  50  50  50  50

annex-k: the printed entries
 16  11  10  16  24  40  51  61     17  18  24  47  99  99  99  99
 12  12  14  19  26  58  60  55     18  21  26  66  99  99  99  99
 14  13  16  24  40  57  69  56     24  26  56  99  99  99  99  99
 14  17  22  29  51  87  80  62     47  66  99  99  99  99  99  99
 18  22  37  56  68 109 103  77     99  99  99  99  99  99  99  99
 24  35  55  64  81 104 113  92     99  99  99  99  99  99  99  99
 49  64  78  87 103 121 120 101     99  99  99  99  99  99  99  99
 72  92  95  98 112 100 103  99     99  99  99  99  99  99  99  99

annex-k-doubled: the printed entries times 2
 32  22  20  32  48  80 102 122     34  36  48  94 198 198 198 198
 24  24  28  38  52 116 120 110     36  42  52 132 198 198 198 198
 28  26  32  48  80 114 138 112     48  52 112 198 198 198 198 198
 28  34  44  58 102 174 160 124     94 132 198 198 198 198 198 198
 36  44  74 112 136 218 206 154    198 198 198 198 198 198 198 198
 48  70 110 128 162 208 226 184    198 198 198 198 198 198 198 198
 98 128 156 174 206 242 240 202    198 198 198 198 198 198 198 198
144 184 190 196 224 200 206 198    198 198 198 198 198 198 198 198
```

**An image whose dimensions are not a multiple of the MCU size** is completed
by **A.2.4 and its NOTE**: the right-most column and the bottom line are
replicated into the partial MCU, and A.2.4's last sentence — "any sample added
by an encoding process to complete partial MCUs shall be removed by the
decoding process" — is why nothing else is needed. Zero-fill would put a step
of up to 128 levels inside the edge block, costing bits in every AC coefficient
and ringing back across the boundary into pixels the caller can see; mirroring
costs the same as replication and is a different picture from the one the
standard recommends, for no gain.

**What adjudicates it, and — said plainly — what does not.** `T-REC-T.81` (the
W3C's copy of CCITT Rec. T.81 (1992), ISO/IEC 10918-1 : 1993) is read
**twice**, once out of the text layer and once off `tpdf render`'s pages at
200 dpi, because T.81's tables are typeset with column rules that the text layer
emits as a literal `1`: Table K.1's first row arrives as `16111016124140151161`
and is only resolvable into `16 11 10 16 24 40 51 61` against the picture. The
two readings agree on all 604 entries behind Figure A.6's zig-zag, Tables K.1
and K.2, and K.3.3's four byte lists. Two of those readings then appear in the
**output**: every DHT segment on Annex K's tables is K.3.3's published byte
list verbatim, because B.2.4.2's payload after `Tc`/`Th` is exactly BITS then
HUFFVAL; and two whole entropy-coded segments are derived from Tables K.3's and
K.5's *printed code words* with no implementation in the middle — a flat
mid-grey block is `DIFF = 0` then EOB, which K.3 category 0 (`00`) and K.5 0/0
(`1010`) fix at `001010`, padded per B.1.1.5 NOTE 1 to `X'2B'`. An optimised
frame's tables are held to the published procedure instead: the test reads the
symbols back out of the scan and works K.2 through over them on its own.

**But no published DCT vector set adjudicates the coefficients.** ITU-T T.83
(ISO/IEC 10918-2) is the compliance data published for exactly this, and its own
clause 4.4 says the data ships *on three diskettes* accompanying the document
rather than inside it, and the Recommendation is only available through
payment. So the forward transform is held to **A.3.3's equation recomputed in `f64` in the
test** — the standard's formula, not the standard's numbers — and that is what
the test's own doc comment says. Nor does "held to this crate's decoder" help:
that decoder is adjudicated by nothing third-party either — every fixture in
`jpeg.rs` is built by that module's own bit writer, and `jpeg_census.rs` counts
frame types without comparing a pixel — so the round-trip tests here say "round
trip" and claim nothing else.

**And a JPEG 2000 encoder.** `jpx_encode` takes a `JpxSource` — the same
borrowed raster, explicit stride and plain numbers, of up to 64 interleaved
components of 1 to 16 bits, signed or not — and `JpxOptions`, and writes a
codestream of ITU-T T.800 ([design](../design/jpx-encoder.md)). A sample is
one byte up to eight bits and two, big-endian, above, and holds its value
unscaled; one the precision does not hold is refused, as is every other
description that is not an encodable image, each by a `JpxEncodeError` of its
own. `JpxCoding` names the path:

- **Reversible**: the 5/3 wavelet at the levels asked for, and every bit-plane
  of every coefficient, so a decode is the source sample for sample at every
  precision.
- **Irreversible**: the 9/7 in the decoder's own fixed-point format, each
  sub-band quantised by E.2 in a step the caller names, in either of the two
  forms a QCD carries — one from which (E-5) derives the rest, or one a
  sub-band. There is no quality number, for `jpeg_encode`'s reason. How far a
  decode can stand from its source follows from the steps, and the design
  derives the figure: at eight bits and up to five levels the finest steps
  decode exactly.

`component_transform` puts Annex G's transform over the first three
components in front of either: the RCT, and with it an exact decode still, or
the ICT, written as the inverse of the decoder's so that a grey pixel has no
chrominance at all. `grid` places the image and its tiles on the reference
grid, up to A.5.1's 65 535 of them, each coded on its own as one tile-part in
index order, and `subsampling` gives each component its separation: such a
component is coded from the raster's samples at its own grid points (B.2),
with no filter, and the factors are the caller's to name, as `jpeg_encode`'s
are. `precincts` divides each resolution into precincts, one packet each, in
the decoder's own B.5 to B.7 geometry, and `progression` names which of Table
A.16's five orders the packets go in. `container` wraps the codestream in
Annex I's JP2 file, whose `colr` states the source's colour: sRGB in three
components or greyscale in one, of unsigned samples, and any other is refused
rather than left for a reader to guess. The design lists what is never
written, with the reasons.

**Quality layers have byte budgets.** `layers` names, for each layer but the
last, the most the codestream may come to when it is cut after that layer,
headers and all. Each code-block's coding passes are points of bytes against
error — the fewest bytes the pass decodes from, worked out from the coder's
own interval, and the squared error its bits take away, counted from the
coefficients — and a layer takes the points of their convex hulls down to one
slope over every tile, weighed by what each sub-band's and each component's
error is worth to the image. The last layer holds what is left, so the whole
codestream decodes as one layer does, and all of it is integer arithmetic, so
a layer is the same bytes on every target.

**J.10 is what adjudicates it.** T.800's worked example publishes nine samples
and the hundred bytes its encoder made of them, and `jpx_encode` makes the
same hundred bytes, so the marker order, the guard bits, the packet headers,
the contexts and the arithmetic coder's ending are the standard's own rather
than this crate's opinion of them. The parts a round trip through this crate's
decoder could not see are each held by another published number: J.4's worked
decomposition the wavelet, B.10's printed bits the packet headers, Tables
J.22 and J.23's decisions the contexts.

**TIFF** (TIFF 6.0) is the second container decoder, and the argument for it
being here rather than in a reader is arithmetic: of the seven codings a TIFF
strip can be in, **six were already written for a `/Filter` name**. Compression
2, 3 and 4 are `ccitt.rs` (the same T.4/T.6 decoder `/CCITTFaxDecode` uses),
5 is `lzw.rs`, 7 is `jpeg.rs`, 8 and 32946 are `inflate.rs`, and `Predictor` 2
is `predictors.rs`'s `/Predictor 2` — Table 10 calls it "TIFF horizontal
differencing" because that is where PDF took it from. Only compression 32773,
PackBits (§9), is TIFF's own (`packbits.rs`). What the module adds beyond the
codecs is the part that is actually TIFF: both byte orders, the image file
directory with a cycle guard on the `NextIFD` chain, strips and tiles
(including edge tiles stored full size and padded), `PlanarConfiguration` 2,
`PhotometricInterpretation` 0 through 3, 5, 6 and 8, with the inversion 0 asks for, and a
`ColorMap` transposed out of p.23's three consecutive arrays into the RGB
triples every other palette in this engine is. A JPEG strip is read at its
frame's own precision, which Technical Note 2 has `BitsPerSample` say, 2 to 16
bits: of more than eight its samples leave at sixteen, scaled to nearest. Its
rows and columns are the frame's, so a last strip coded to `RowsPerStrip` or a
frame of whole blocks has what is past the picture passed over. And its colour
is the directory's to say, as the Note has it: three components are converted
from YCbCr under `PhotometricInterpretation` 6 and are RGB as they stand under 2,
unless the stream carries a marker that speaks for itself, Adobe's by its
transform flag or JFIF's for YCbCr. One case is not read as the Note asks: a
lossy strip or tile of eight bits under 2 that no marker speaks for is converted
from YCbCr too, as a JPEG by itself is. A codec converts the RGB it is given
unless it is told not to, so this draws a file right whose directory still says
RGB of what its codec made, and draws one wrong that did as the Note has it
(`TiffScan::jpeg_transform`). **`Compression` 6**, TIFF 6.0's own JPEG
(§22), is read where `JPEGInterchangeFormat` points at a whole stream, one with a
frame header and a scan behind its SOI: the image is that stream to its EOI, as
one strip, whatever the file says of strips, tables, its length or its bits a
sample, all of which the stream says itself. A stream that has no EOI ends where
`JPEGInterchangeFormatLength` has it end, or with the file, and one which that
length makes headers alone is none.

**Beyond that baseline**, each addition is its own decision in `tiff.rs`'s
module note. `PhotometricInterpretation` 5 with
`InkSet` 1 is read as `TiffColour::Cmyk` — ink amounts with zero as none, which
is what `/DeviceCMYK` means by a component, so nothing is converted, a
four-component JPEG strip's samples among them, under Adobe's marker or none.
With `InkSet` 2 the samples are `TiffColour::Inks`, the amounts of as many inks
as `NumberOfInks` or `InkNames` has, and `TiffScan::inks` their names. A
`DotRange` other than the whole range is undone in both, so that zero is no dot
and the largest sample a whole one, with what lies past either end held to it; a
range that fits a byte under wider samples is taken for one of eight bits. The
embed door tells other inks by their names, which are all a TIFF says of what
they look like: cyan, magenta, yellow and black go into `/DeviceCMYK` in
whatever order they come, with none of one that is not there; with §16's red,
green and blue inks among them the image is `/DeviceRGB`, each ink taking its
amount of the light the others leave, as `(1 − c)(1 − k)` is for the four; an ink
of any other name is left out and the image not complete; and a file with no
other is refused.
**RGB with a `ReferenceBlackWhite`** (§20) is handed back from the codes that the
field has for black to those it has for white, at any depth, under any coding and
in strips, tiles or planes. A code in the footroom under the one or in the
headroom over the other is held to it, and an opacity beside the colours has all
of its codes. As a `DotRange` is, a field whose codes all fit a byte under wider
samples is taken for one of eight bits. A field of every code there is changes
nothing. Nor does one whose codes cannot be RGB's: one without black's code under
white's, both within the depth, for each of the three colours, and one that has the
black of green and of blue in the middle of the codes, as §20 has a chrominance's.
That is the field of a YCbCr file, left in the directory by whatever made an RGB
one of it, whose samples are of those codes no more.
**`PhotometricInterpretation` 6, YCbCr** (§21), is handed back as RGB under every
coding that holds more than bits, at up to sixteen of them. The chrominance is in
data units with its group of 1, 2 or 4 columns and rows of luminance, or in
planes of so many fewer samples, and each of its samples is the whole group's.
`YCbCrCoefficients` are CCIR 601-1's by default, `YCbCrSubSampling` 2 and 2, and
`ReferenceBlackWhite`, which §20 defaults to what §21 calls inappropriate, is
read as JFIF's where there is none or where it has no chrominance at code zero;
its coding range of a chrominance, 127, is `2^(bits − 1) − 1` at another depth.
`YCbCrPositioning` is not read: a chrominance is laid under its group and not
interpolated, as a JPEG's is. A JPEG strip under JFIF's numbers is converted by
its own decoder and may be placed; one under others, one in planes and everything
else is converted here, in double arithmetic, and decoded.
**BigTIFF** is read by the
same walk as the classic layout, with eight-byte counts and offsets and
twenty-byte entries chosen once at the header. **`Compression` 34712** is a JPEG
2000 codestream per strip or tile, decoded by `jpx` — and placed as
`/JPXDecode` by `tiff_image`, in the JP2 file that filter reads, when it is one
strip whose header agrees with the directory. **`tiff_scan_directory`** scans any
of the first sixty-four directories on the chain and carries its
`NewSubfileType`, so a caller that pages can tell a page from a thumbnail or a
mask, and `tiff_directories_left` counts those past them. **`SampleFormat` 2 and 3 and `Predictor` 3** needed a
mapping from a number to an intensity, and it is stated rather than inferred:
§19 (p.80) makes the default `SMinSampleValue`/`SMaxSampleValue` "the full
range of the data type", so a signed integer is mapped linearly from its type's
range — an offset by half of it — and a float is read as the intensity itself
on [0, 1], the range ISO 32000-2 8.6.4 gives a device colour component, and
clamped; explicit `SMinSampleValue`/`SMaxSampleValue` override either.
**`PhotometricInterpretation` 8, CIE `L*a*b*`** (§23) is read
as `TiffColour::Lab` (and `LabAlpha`): `L*` as the file holds
it and `a*`, `b*` — two's complement in the file — with the top bit flipped,
which is offset binary and exact. §23 has eight bits; at another depth `L*` is
0 to 100 over all of its codes and `a*` and `b*` 256 units from end to end, so an
`L*` is scaled and an `a*` or `b*` shifted, into eight bits or into sixteen. The
number lines are §23's whatever integer `SampleFormat` the file states, for all
three or apart, and a floating-point sample is `L*`, `a*` or `b*` itself, held to
the ends. One sample a pixel is `L*` alone, with no chroma. A JPEG or a JPEG 2000
codestream holds the codes as an uncompressed strip would, and is converted from
no colour model of its own. The embed door always decodes it and writes
`ImageColorSpace::Lab`, a `/Lab` array whose `/Range` is `[-128, 128 −
256/2^bits]`, so that Table 90 reads every sample as its own value: exactly at
8 bits, and at 16 to the writer's six decimals (4 × 10⁻⁷ of a unit of `a*`).
That is a byte transform and no conversion of colour, which is what the row
asked for; the colour crate's floating-point `lab_to_srgb` is not involved.
The white point written is
D50; a TIFF `WhitePoint` tag is not read. `image_fixtures.rs` holds the decode
to tifffile's files from authored pixels and `cbz_images.rs` holds the page to
8.6.5.4's arithmetic.
Samples wider than eight bits leave at sixteen, Table 89's widest. `Predictor`
3 is Photoshop TIFF Technical Note 3's byte-plane predictor and is undone into
big-endian samples whatever the file's own order; `Predictor` 2 reaches 32
bits as well. Output is
[`PngImage`]'s shape deliberately — grey, grey+alpha, RGB or RGBA at 8 or 16
bits — so a consumer that splits an alpha channel into an `/SMask` learns one
layout rather than two. `tiff_scan` is `png_scan`'s counterpart: it walks the
directory, locates every strip and hands them back **without decompressing
one**, which is what the embed door's pass-through needs.

That door is `tinker_pdf_cos::tiff_image`, `png_image`'s sibling, and it is
where four of TIFF's codings stop being TIFF at all: compressions 2, 3 and 4
become `/CCITTFaxDecode` with Table 11 filled in from the directory's own
`T4Options`, 5 becomes `/LZWDecode`, 7 becomes `/DCTDecode` with `JPEGTables`
spliced in front — and 6's whole stream with Adobe's marker there, where the
components are RGB and nothing in it says so to a filter that takes three for
YCbCr — and 8 and 32946 become `/FlateDecode`, with `/Predictor 2` where the file
used one. A single-strip file of any of those reaches the page
as its own bytes and no raster is built, but for ink or RGB on a scale of its own,
by a `DotRange` or a `ReferenceBlackWhite`, which is decoded: a filter undoes a
coding and no more. A fax of several strips is their bytes
end to end where every row is coded by itself, and otherwise its rows coded
again as one T.6 stream, no bit of them lost. `TiffRoute` says which of the
routes a file took, because "the picture is right" and "the pass-through
happened" are different claims and a build that quietly decoded everything
would satisfy the first.

**And a fax's TIFF, the other way.** `tiff_fax` takes a `TiffFax` — a CCITT
stream, its `CcittParams`, the image's width and height and a resolution —
and wraps the stream whole as the one strip of a TIFF 6.0 file
(`docs/design/image-files.md`, FT-29): little-endian, one directory at offset
8 with its entries in ascending tag order, every offset even. The directory
is the reader's own map run backwards, so `tiff_scan` reads it into the same
parameters: `k` negative is compression 4 with `T6Options` 0; `k` 0 with
byte-aligned rows and no EOLs is compression 2, modified Huffman; any other
`k` 0 or a positive `k` is compression 3, `T4Options` bit 0 for
two-dimensional coding and bit 2 for byte-aligned rows none of whose EOLs ends
inside a byte, which is what the bit says of them; `black_is_1` true is
`PhotometricInterpretation` 1 and false 0, which show the coded black runs as
the parameters do; `ImageWidth` is the columns, `ImageLength` and
`RowsPerStrip` the rows, or the image's height where they are 0; and
`BitsPerSample` 1, `FillOrder` 1, `ResolutionUnit` 2 and the resolution as a
`RATIONAL` over 1000, 72 where there is none or none over 1000 states it.
`end_of_block` says how a decoder meets the data's end and is not written. A
parameter set a TIFF cannot state is refused by name, `TiffFaxError`:
two-dimensional coding with byte-aligned rows or EOLs (`G4Framing`, which
`T6Options` cannot say), columns that are not the image's width
(`ColumnsNotWidth`), no columns or rows (`BadDimensions`), and a strip past
32-bit offsets (`TooLong`).

Two things real TIFFs do that TIFF 6.0 does not describe are handled by name.
**Old-style LZW** — codes packed least significant bit first and widened one
code late, which is what encoders wrote before 1993 — is detected from the two
bytes that can tell it apart (a stream opening with Clear reads `0x80` one way
and `0x00` with the next bit set the other) and *transcoded* into the ordinary
packing, so `lzw.rs` decodes both and the dictionary exists once. And a
`ColorMap` whose every value is at or below 255 was written at 8 bits by a
encoder that forgot p.23's scaling; it is read as one, with
`Warning::TiffColorMapIsEightBit`, because the alternative is a palette image
that is uniformly almost black and reads as a decoder bug rather than as the
file's.

A strip that holds fewer rows than the directory says leaves the rows it lacks
blank and `TiffImage::complete` false, a fax's too, which the decoder fills with
white runs: the picture is as high as the directory says it is, and says that it
is not whole. So does one whose JPEG or whose JPEG 2000 codestream stops before
its end.

**BMP** is the third container decoder, and the first with no coding a
`/Filter` shares: Microsoft's `BITMAPFILEHEADER` and its five info-header
layouts (`BITMAPCOREHEADER`, `BITMAPINFOHEADER`, the V2 and V3 extensions
that move the masks into the header, `BITMAPV4HEADER`, `BITMAPV5HEADER`) plus
OS/2 2.x's, at 1, 2, 4, 8, 16, 24 and 32 bits, bottom-up or top-down, with
`BI_RGB`, `BI_RLE8`, `BI_RLE4`, `BI_BITFIELDS`, `BI_ALPHABITFIELDS`, the three
`BI_CMYK` values, `BI_JPEG`, `BI_PNG` and OS/2 2.x's Huffman 1D and RLE24. What
comes out is `ImagePixels` — the one shape `bmp_decode` and the two decoders
that follow it share: **indexed or direct, eight bits**, because a bitmap is
overwhelmingly paletted and expanding it would triple the allocation the
comic path argues about. The decisions the format forces are taken in the
module note and not left to be inferred: the fourth byte of a 32-bit
`BI_RGB` pixel is **not** alpha (the header documentation says it is unused,
and alpha is read only from a stated alpha mask); a bit-field sample is scaled
to eight bits by rounding `v x 255 / max`, the definition, rather than by bit
replication; an index past the colour table is black, with
`Warning::BmpPaletteIndexOutOfRange`; and a pixel an RLE delta or early
end-of-line skipped is index 0, or black, with `Warning::BmpRleUndefinedPixels`,
since the documentation says nothing about what it is. `is_bmp` says whether bytes
begin as one, for a caller nobody has told that they are a picture: the signature is
two letters a text may begin with, so the info header's size, width, height and depth
have to be ones there are too.

A JPEG or a PNG in the pixels' place is read by its own decoder, within its own
bounds and the bitmap's, and the picture is of its size, top row first; a grey
one is an indexed picture over a table of greys. **Ink stays ink**: a `BI_CMYK`
bitmap's four bytes a pixel, or a table's entry, are handed out as cyan, magenta,
yellow and black (`ImagePixels::Cmyk`, `IndexedCmyk`) and embedded in
`/DeviceCMYK` or an `/Indexed` over it, with nothing converted; their order in
the file, black first, is that of `BM_CMYKQUADS` in Microsoft's table of bitmap
formats. OS/2 2.x has Huffman 1D and RLE24 under the numbers 3 and 4, which are
Windows' bit fields and JPEG: a header of a length only OS/2 writes has its own,
and one of a length that both write is told by its depth, 1 bit and 24, which
Windows' two never have, and by a JPEG's first two bytes. Huffman 1D is T.4's
one-dimensional coding read by `ccitt.rs`, its white index 0; RLE24 is the run
lengths of `BI_RLE8` with three bytes to a pixel.

**GIF** is the fourth, 87a and 89a, and it is the one whose LZW could *not*
be `lzw.rs`: GIF89a Appendix F sizes the root set from a byte in front of the
data (anything from 2 to 256 roots), packs codes least significant bit first
into 255-byte sub-blocks, and grows the width a code later than `/LZWDecode`
does. `tiff.rs`'s old-style transcoder repacks LSB-first codes but assumes 256
roots, so it would mis-size every code of a GIF whose table is not full; the
dictionary in `gif.rs` exists once. `gif_decode` returns
the **first image** — a page is one picture, and the first is what every
viewer shows before a timer runs — with `Warning::GifFramesIgnored` when there
are more; §20.c's four interlace passes are put back in row order; the canvas
is §18's logical screen, and a first image smaller than it leaves §18's
background colour around it. A GIF stays `ImagePixels::Indexed` with the
graphic control extension's transparent index carried as an index, which PDF's
colour-key `/Mask` expresses exactly — except in one shape: a first image
that brings its own local table and does not cover its screen puts two index
spaces on one canvas, and that picture is expanded to RGBA.

`gif_frames` has **every image**, one at a time, as the screen is with it (§23).
The one before it is disposed of first — left as it is, its area filled with the
background, or what was there before it put back — and its own pixels go over
what that left, but for those at its transparent index, which leave what is
there. The first is the picture that `gif_decode` hands back, and the background
is one thing in both: an area "restored to background color" becomes what the
still picture has beside an image that is smaller than its screen, which is
§18's background colour, or nothing where there is no global table or that index
is the one that the first image does not draw. An image that cannot be decoded
is its own error, and the ones after it are drawn without it, each incomplete
for as long as any of what is missing would still be seen. They come back RGB,
or RGBA where any of the screen is nothing's. `gif_frame_count` counts them and
decodes none.

**WebP** is the fifth: RFC 9649's RIFF container in all three layouts — simple lossy, simple lossless, and extended (`VP8X`) with its
`ALPH`, `ANIM` and `ANMF` chunks — and §3's **lossless** bitstream (VP8L):
the four transforms (predictor, colour, subtract-green, colour-indexing with
its pixel bundling), canonical prefix codes under both code-length codes,
meta prefix codes that change the codes block by block, LZ77 back-references
through the 120-entry distance map, and the colour cache. Three corners the
RFC leaves open are taken in `webp/vp8l.rs`'s note and marked there:
`max_symbol` counts reads of the code-length code, which is how libwebp
writes it; predictor modes 14 and 15, which the RFC does not define, predict
as mode 0; and a back-reference before the first pixel or past the last, or a
colour-cache index past the cache, ends the image there with
`Warning::WebpCorruptData` — the rest transparent black — where damage to
anything that says *how* to read the pixels (a header, a transform, a prefix
code) is a `WebpError`, since nothing after it can be read. `webp_decode`
returns the **first frame** of an animation, at its offset on the `VP8X`
canvas with the rest of the canvas transparent — §2.7.1.1 calls the `ANIM`
background colour "a hint" viewers "are not required to use" — and
`Warning::WebpFramesIgnored` when there are more. The picture comes back RGB
when every alpha is 255 and RGBA otherwise: VP8L always carries alpha, and
its `alpha_is_used` bit "SHOULD NOT impact decoding" (§3.4), so opacity is
read from the samples and an opaque picture needs no soft mask.

`webp_frames` has **every frame** in the same way, as the canvas is with it: over
what is there, by the formula §2.7.1.1 prints, or in the place of it, as the
frame's blending method says, and its rectangle cleared before the next where
its disposal method says that, to nothing, as the canvas is around the first.
Colours are mixed "in linear color space", which the section says they should be,
and as sRGB, which it assumes where there is no profile and this decoder reads
none; the transfer function is worked out in arithmetic that every target rounds
alike (ruling 4). A still picture has no frames, by `webp_frame_count` either.

**The lossy bitstream** is RFC 6386's VP8 key frame, in `webp/vp8.rs`: the
boolean entropy decoder (§7), the frame header with its segmentation, loop
filter, quantizer and probability updates (§9), the key frame's mode trees
with their above and left contexts (§11), the DCT tokens over up to eight
partitions (§13), per-segment dequantization (§14.1), the inverse WHT and DCT
(§14.3, §14.4), the four whole-block and ten subblock predictors with the
out-of-frame 127s and 129s (§12), and the normal and simple loop filters
(§15). Where the prose and the reference decoder of §20 ("dixie") say a thing
differently, `vp8.rs` follows dixie — it is what the test vectors were checked
against — and marks where: a segment's filter level is clamped before the
deltas are added, and a segment's quantizer index is not clamped until each
of its deltas has been. An inter frame, a key frame marked not to be shown
(libwebp refuses one too), a version past 3 and a missing start code are
refused by name; a zero dimension is `WebpError::BadDimensions`, the one
header that can say zero; a partition that ends before the macroblocks it
codes leaves those macroblocks black, with `Warning::TruncatedInput`. **How
Y, U and V become a picture is a decision, and the one taken is libwebp's**:
its "fancy" upsampling, which weights the four nearest chroma samples 9:3:3:1,
and its 14-bit fixed-point BT.601 conversion — integer arithmetic both, so the
picture is the same on every machine, and the picture every browser shows.
The decision is libwebp's and the evidence for it is not: the conversion is
held to BT.601's matrix and the upsampler to its weights, worked out in exact
arithmetic, never to libwebp's output (ruling 13). An
`ALPH` chunk beside a lossy frame is decoded raw or as a headerless VP8L
stream (its alpha the green channel) and §2.7.1.2's horizontal, vertical or
gradient filter undone; one that will not decode leaves the picture opaque
with `Warning::WebpAlphaDropped`, where libwebp refuses the whole file — the
colour is still the picture, which is ruling 2's trade.

**And a lossless WebP encoder.** `webp_encode_lossless` takes a `WebpSource`, a
borrowed 8-bit raster of grey or RGB with or without alpha
(`WebpSamples`), and writes RFC 9649 §2.6's simple file around one VP8L stream;
`webp_encode.rs` is where. **A decode gives back every sample**, the colour of a
pixel whose alpha is nought among them: `WebpHidden::Cleared` is the caller's
word that those colours are of no use, and then they alone are written as
nothing, which takes less where they vary. An image goes behind one of a few
plans of §3.5's transforms: a palette, its pixels bundled where they have
sixteen colours or fewer; a predictor for each block; and green taken from red
and blue, whole or by shares of each colour that a block has its own of. Each
plan is tried by a quick parse, over pieces from all over an image that is
large, and those that came cheapest are written whole and the smallest kept.
The blocks are of whichever size costs least, all the sizes weighed by one look
at the pixels. What is left is cut into literals, places in the colour cache and
copies by a shortest path from the last pixel to the first, at what each costs
in the codes that the path before left; a copy comes from the pixels close by
that §3.6.2.2.1 has short codes for or from a place where a run of a colour is
as long and ends the same. The tiles whose symbols are alike then share a group
of prefix codes (§3.7.2.2), as many groups as save more than they cost to send,
and a code whose neighbouring words are evened out to one length is written
where that is shorter, header and all.

How far each of these looks is what a `WebpEffort` is — `Fast`, `Ratio` or
`Dense` — and at each it is bounded for every pixel, so an encode takes time in
proportion to its image whatever that shows. A slower effort weighs what every
faster one found besides its own, so its file is never larger. Every price is a
logarithm of a count in an integer table, so a file's bytes are a function of
the source and the options on every target. A side of no pixels or of more than
16 384, which is all a header has room for, a stride short of a row and a buffer
short of its rows are refused by name (`WebpEncodeError`), and no budget of
samples is charged, for `png_encode`'s reason. What the encoder makes of
committed pictures, at each effort and beside `png_encode`'s file, is in
[`webp_sizes.tsv`](../../crates/tinker-pdf-filters/tests/webp_sizes.tsv).

**And a JPEG XR encoder**, for the format whose decoder an XPS image part has
([design](../design/jpeg-xr.md), "The encoder"). `jxr_encode` takes a
`JxrSource` — grey or RGB, with alpha or without, at eight bits or sixteen, in
the layout a decode gives — and a `JxrOptions`, and writes ITU-T T.832's Annex A
file, an alpha channel as the coded image of its own that A.3.2 has it be.
`JxrCoding::Lossless` gives back every sample. `JxrCoding::Lossy` takes a
`JxrQuantizers`, 9.7's parameters for each of the three frequency bands of each
channel: up to 16 a parameter is a step in quarters of one sample value, and each
16 more double it, on one scale for all of them. There is no quality number, for
`jpeg_encode`'s reason. The transform laps over the edges of its blocks as
`JxrOverlap` says, at neither level, over the samples, or over their means too;
the coefficients come a macroblock after another or a band after another
(`JxrOrder`), the means of the whole image first; and `JxrTiles` cuts it into
tiles, each coded on its own, whose edges are lapped over or kept
(`JxrTiles::hard`). An orientation and a resolution go in the container. What is
no picture, or no field of T.832 has room for, is refused by name
(`JxrEncodeError`), and no budget of samples is charged, for `png_encode`'s
reason.

**Netpbm** is the sixth container decoder: PBM, PGM and PPM in their plain
(`P1` to `P3`) and raw (`P4` to `P6`) forms, PAM (`P7`) and PFM (`PF`, `Pf`),
read from the family's format descriptions, whose revisions `THIRDPARTY.md`
records. `netpbm_decode` returns a `NetpbmImage` in `PngImage`'s and
`TiffImage`'s shape rather than `ImagePixels`, because the family carries
sixteen-bit, CMYK and floating-point samples `ImagePixels` cannot hold: grey,
RGB or CMYK, each with or without alpha, at eight or sixteen bits, with the
file's maxval and PFM's scale factor beside the samples. A sample is scaled
from its maxval by rounding, to eight bits under a maxval below 256 and to
sixteen above it (`raster.rs`'s definition, exact in integers), and PBM's `1`
and PAM's `BLACKANDWHITE` `0` both come back as black. A PAM is read by its
tuple type: the six visual ones its description defines, and `CMYK` and
`CMYK_ALPHA` — ink amounts, zero no ink, as `/DeviceCMYK` means them — which
its rule for a user's own tuple type admits. A tuple type the reader does not
know, the null one included, is refused by name, and a depth past what the
tuple type uses has its higher planes ignored, as the description advises.
PFM's floats are mapped as TIFF's are, `[0, 1]` onto sixteen bits and clamped
outside it, a NaN black; its rows run bottom to top in the file and come back
top first, and its scale factor is handed back unapplied. A raw raster starts
after exactly one white-space byte, which is the descriptions' rule, so
`255\n\n` opens its raster with a sample of ten. **The portable inkmap**, PKM,
has no description of its own: its two producers document two files, a PPM of
the RGB a CMYK rendering became and a PAM of one-bit CMYK, and the reader
decodes each as the file it is (the module note and `THIRDPARTY.md` give both
sources). Damage costs pixels: a raster cut short keeps what it held, the rest
the sample value zero, with `Warning::TruncatedInput`; a sample past its maxval
is the maxval, with `Warning::NetpbmSampleAboveMaxval`; a byte in a plain
raster that is neither white space nor a sample stops it, and a comment there
is skipped, both with `Warning::NetpbmRasterJunk`; images after the first are
not decoded, with `Warning::NetpbmImagesIgnored`; a PAM depth past its tuple
type's is `Warning::NetpbmPlanesIgnored`; and a PAM header line the reader does
not read is passed over with `Warning::NetpbmHeaderLineIgnored`.

**And a Netpbm *writer*** beside the reader, from the same descriptions.
`netpbm_encode` takes a `NetpbmSource` — the width, the height, the
`NetpbmSamples` its rows hold, a stride and the bytes — and writes the raw
form at a byte a sample: `Pbm` as `P4`, rows of `ceil(width / 8)` bytes, most
significant bit first, a set bit black and the bits past the width written
clear; `Pgm` and `Ppm` as `P5` and `P6` at a maxval of 255; `Pam(colour)` as
`P7` with the colour's depth at a maxval of 255 under `GRAYSCALE`, `RGB`,
`CMYK`, each with or without `_ALPHA`, the tuple types the reader reads; and
`Pkm`, the inkmap, as the PAM of one-bit CMYK, depth 4 under `CMYK` at a
maxval of 1, each nonzero byte written as the sample 1. A header is the
description's minimal subset — the magic number, a newline, the width and
the height separated by a space, a newline, and the maxval and a newline
where the member has one — and a PAM's lines are `WIDTH`, `HEIGHT`, `DEPTH`,
`MAXVAL`, `TUPLTYPE` and `ENDHDR` in that order, so the raster starts after
one newline. A padded stride's padding is not written. A zero width or height,
a stride short of a row and a buffer short of its rows are refused by name
(`NetpbmEncodeError`), the last row charged at its own length; everything the
writer writes the reader reads back to the samples written, which the
module's tests hold for every member. The rows can come in bands, as the PNG
writer's do: `NetpbmWriter::new` takes a `NetpbmLayout` — the width, the
height and the samples — and appends the header, `NetpbmWriter::rows` takes
the next `NetpbmRows` and appends them as the file stores them, and
`NetpbmWriter::finish` holds the rows handed over to the header's height
(`NetpbmEncodeError::RowCount`, as a band past the height is). A row is
written from its own bytes alone and the family has no trailer, so
`netpbm_encode` is this writer handed every row at once and a raster handed
over in bands of any height writes the same bytes.

**Which way up a picture is, and how large.** `picture_shown(bytes)`
(`exif.rs`) reads what a picture file says of itself beside its samples: where
the first row and the first column go when it is shown, as an
`ImageOrientation`, one of the eight of TIFF 6.0's `Orientation` (p.36), and
its resolution, as an `ImageResolution` of a numerator and a denominator each
way over an inch, a centimetre or a metre. Exif (CIPA DC-008) says both in the
first directory of a TIFF file, so the one directory reader is asked for a
JPEG's `APP1` segment, a PNG's `eXIf` chunk, a WebP's `EXIF` chunk and a TIFF
itself. A Windows bitmap's header has a resolution, `biXPelsPerMeter` and
`biYPelsPerMeter`, a JPEG 2000 file's `res ` box one or two, and a JPEG XR's
container both that and which way up it is. A value that is none of the eight, a
resolution of nothing and one
whose unit is no length — the shape of a sample — read as not stated.

Where a file states a thing twice, this is which is believed:

| File | Orientation | Resolution |
| --- | --- | --- |
| JPEG | Exif, which alone states one | Exif, then the JFIF segment: the order ECMA-388 9.1.5.1 gives |
| PNG | `eXIf`, which alone states one | `pHYs`, then `eXIf`: the PNG specification has a decoder take an Exif profile's words for history unless it knows better |
| WebP | Exif | Exif |
| TIFF | the directory's own tag; a JPEG strip's Exif is not read | the directory's own tags |
| BMP | none | its header's |
| JPEG 2000 file | none | `resd`, the one it is to be shown at, then `resc`, the one it was taken at (T.800 I.5.3.7); a codestream in no file states none |
| JPEG XR | the container's `SPATIAL_XFRM_PRIMARY`, upright where it has none; the codestream's `SPATIAL_XFRM_SUBORDINATE` is believed only of a codestream in no container (T.832 A.7.19) | the container's |

**No decoder turns a raster.** A decoded image is in the order its file stores
it in, and `JxrImage::orientation` and `TiffScan::orientation` say what the file
says; `ImageOrientation::matrix` is where the unit square of a PDF image
(8.9.5.2) goes for it. A picture whose coded bytes are placed is turned by that
matrix as the page draws it ([opening an archive](cbz.md),
`DocumentBuilder::orient_image`), so that its bytes stay the file's. A JPEG XR
has no filter that carries it, so `tinker_pdf_cos::jxr_image` writes its samples
in the order they are shown in, opacity and resolution with them.

## API

The filters never appear on the facade — ruling 11 makes `tinker_pdf` the
only public surface, and every filter here runs behind `Document::open`,
`Page::render` and stream reading without being named. Inside the workspace
the crate boundary is the API:

```rust
use tinker_pdf_filters::{apply_chain, ChainOutput, Filter, FilterSpec, Limits};

let chain = [FilterSpec::new(Filter::AsciiHex), FilterSpec::new(Filter::Flate)];
match apply_chain(&bytes, &chain, &Limits::new(64 << 20))? {
    ChainOutput::Bytes(decoded) => { /* decoded.data, .complete, .warnings */ }
    ChainOutput::EncodedImage { kind, data, .. } => { /* hand to jpeg_decode etc. */ }
}
```

Single-filter entry points mirror the `/Filter` names: `flate_decode`,
`lzw_decode`, `ascii_hex_decode`, `ascii85_decode`, `run_length_decode`,
`predictor_decode`. Each has a counted sibling — `flate_decode_counted` and
so on, with `brotli_decode_counted`, `ccitt_decode_counted`,
`png_decode_counted` (and `PngScan::decode_counted`), `tiff_decode_counted`
(and `TiffScan::decode_counted`), `gif_decode_counted`, `bmp_decode_counted`
and `netpbm_decode_counted` beside them — that returns its uncounted sibling's answer
and the steps the decode took ([resource
exhaustion](../design/resource-exhaustion.md), "The counters"): each
symbol, code, field or length byte read, each byte a row unfiltered, each row,
strip, run or reference change, and each byte returned. The steps ride the
decode path's own context, the warnings accumulator every decoder is handed,
or the decoder's own bit reader where it has no other; `jbig2_decode_measured`
is JBIG2's, its `Jbig2SymbolExtent::work`. The transform codecs have theirs:
`jpeg_decode_counted` counts each byte or segment the marker walk and its
searches examined, each Huffman table entry built, each Huffman symbol, field
and bit and each arithmetic decision read, each block every scan visited,
each sample the inverse transforms output and each byte returned, so a frame
of many scans pays for every block each one visits; `jpx_decode_counted`
counts what tier-2's budget was charged (each precinct and code-block laid
out, each packet ordered), each packet read and each code-block its header
examined, what tier-1's work budget was charged (each coefficient once a
coding pass), each sample of every reconstructed tile-component and each byte
returned; `webp_decode_counted` counts, for a lossless frame, each prefix
code's alphabet built, each literal, copy or cache hit and each pixel a copy
or a transform wrote, and for a lossy one each boolean every partition
decoded, each sample each macroblock rebuilt and the loop filter passed over;
and `jxr_decode_counted` counts each macroblock each band's walk decoded,
every component of it, each sample each stage of the reconstruction passed
over and each byte returned — none of which moves with what a picture shows.
The image codecs are `jpeg_decode` (returns `JpegImage`)
and `jpeg_decode_strips`, which takes a `JpegScale` (`jpeg_decode_strips_sized`
a chooser of one), hands a `JpegSink` the
image's `JpegLayout` — its size, colour and precision, the scale, and the
frame's own width and height — and then its strips, whole rows top to bottom,
one MCU row each, and returns a `JpegFrame` — the layout, the warnings,
`JpegHeld`, the bytes of coefficients, planes and strip it held, and
`transformed`, the samples its inverse transforms output — so a caller can
write the image where it wants it without a second copy; every check is made
before the first strip, so a decode that hands one out succeeds;
`ccitt_decode` (takes `CcittParams`), `jbig2_decode` (takes `Jbig2Params`,
which carries the `/JBIG2Globals` bytes) — `jbig2_decode_coloured` the same page
with the colours of its regions, a `Jbig2Coloured` — and `jpx_decode` (returns
`JpxImage`, its samples scaled to eight bits or sixteen and `depth` saying what
they were coded in) — `jpx_decode_request` the same decode asked for a
`JpxRequest`, returning the image and a `JpxCounts`, and `jpx_decode_on` the
same handing its independent parts to an executor (`tinker_pdf_pool::Executor`,
the engine's pool or a caller's own threads): its code-blocks, each decoded
into a slot of its own with MQ contexts of its own, the work budget charged
for every block in index order before any is decoded; its tiles, each
reconstructed and written into its own part of the image; the components no
multiple-component transform joins; and each wavelet level's rows and blocks
of columns. Every part's result is read back in index order and no part is
begun past one that refused, so the image, the counts, the warnings and a
refusal are the serial decode's at every thread count — with `jpx_header`
beside it: every stage of that decode before
tier-2 and none after, returning a `JpxHeader` — the geometry, output channel
count, precision, stated colour and opacity a decode would produce, the depth
and the sign its samples were coded in, and the
image area's origin on the reference grid, from which a caller placing a
reduced decode over the full image reads where its first cell starts — and with
`jpx_colours`, the colour specifications of a file, the best first (T.800
I.5.3.3, T.801 M.11.7.2): the highest precedence, of those the best
approximation, and of those the first. None of them refuses a picture, since PDF
passes over one it cannot use, and over all where the image's dictionary names a
space (7.4.9; `colr_names_what_it_can_and_refuses_no_picture`). The comic
path places a `.jp2` page's own bytes as `/JPXDecode` on the strength of it,
and `jpx_reference.rs`, the seed replay and the `jpx` fuzz target each hold it
to agree with the decode it stands in for. The encoder half is `deflate`,
`zlib_compress`, the streaming `Deflater` and `ZlibDeflater` and their
whole-input `deflate_at` and `zlib_compress_at`, each at a `DeflateLevel`,
`brotli_compress` (takes the input and a `BrotliLevel`),
`ascii_hex_encode` (takes the input, returns its digits in lines of
sixty-four; `ascii_hex_len` says how many bytes those are), `png_encode` and `png_encode_counted` (the file and a `PngHeld`)
(takes a `PngSource`, returns the file or a `PngEncodeError`),
`png_encode_samples` (takes a `PngFormat`, a stride and the rows, returns the
file or a `PngEncodeError`), `PngWriter` (takes a `PngLayout`, or a
`PngFormat` through `with_format`, then `PngRows` a band at a time),
`png_encode_bilevel`, `png_with_profile`, `ccitt_g4_encode`
(takes a `CcittSource`, returns the coded bits or a `CcittEncodeError`),
`tiff_fax` (takes a `TiffFax`, returns the file or a `TiffFaxError`),
`jbig2_file` (takes an embedded stream and its globals, returns the file or a
`Jbig2FileError`), `jbig2_generic_encode` / `jbig2_generic_region_segment` (take a
`Jbig2GenericSource`, return the MQ bytes or the whole segment data, or a
`Jbig2EncodeError`), `jbig2_symbol_dictionary_segment` and
`jbig2_text_region_segment` (take a `Jbig2SymbolDictionarySource` and a
`Jbig2TextRegionSource`, return the segment data or a `Jbig2EncodeError`),
`jbig2_page` (takes a `Jbig2Raster` and a `Jbig2PageCoding`, returns a
`Jbig2Page` or a `Jbig2EncodeError`), with `MqEncoder` public beneath those five,
`jpeg_encode` (takes a `JpegSource` and a `JpegOptions`, returns the whole
interchange datastream or a `JpegEncodeError`), `jpx_encode` (takes a
`JpxSource` and a `JpxOptions`, returns the codestream, bare or in a JP2 file,
or a `JpxEncodeError`), `webp_encode_lossless` (takes a `WebpSource` and a
`WebpLosslessOptions`, returns the file or a `WebpEncodeError`),
`jxr_encode` (takes a `JxrSource` and a `JxrOptions`, returns the file or a
`JxrEncodeError`), `netpbm_encode` (takes a
`NetpbmSource`, returns the file or a `NetpbmEncodeError`) and `NetpbmWriter`
(takes a `NetpbmLayout`, then `NetpbmRows` a band at a time); the container
half is `png_decode`, `png_scan`, `tiff_decode`, `tiff_scan`, `packbits_decode`,
`inflate_raw`, `crc32`, `gzip_member` and `gzip_decode` (return a
`GzipMember` or the file's data, or a `GzipError`) with `is_gzip`, `xxh64`, `picture_shown`
(returns a `PictureShown`), `jxr_decode`
(returns `JxrImage`), `bmp_decode`
(returns `BmpImage`, whose pixels are an `ImagePixels`) with `is_bmp`, `gif_frames`
and `webp_frames` (iterators over an animation's), `gif_decode`
(returns `GifImage`, the same pixels), `webp_decode` (returns `WebpImage`,
the same pixels, never indexed) and `netpbm_decode` (returns `NetpbmImage`, an
interleaved raster at eight or sixteen bits).

Every one of those six takes plain numbers and a borrowed byte slice and
returns bytes, which is all ruling 8 asks of a leaf. The parameter names
`columns`, `rows`, `black_is_1` and `end_of_block` are PDF's, and deliberately:
`CcittParams` carries those names, and one name per concept in a crate beats
two.

`png_encode` and `png_decode` are the two filter entry points with a visible
counterpart on the facade, and the shape is a projection rather than a
re-export: ruling 11 keeps
`tinker_pdf` the public surface for a *document*, and what a caller has is a
rendered page, so `tinker_pdf::Bitmap::to_png` maps a `PixelFormat` onto one of
PNG's colour types and calls this. Two of the eight formats have no colour
type to map onto and are converted there rather than here — `CmykA8` through
8.6.4.4's device relation and `LabA8` back out of `L*a*b*` — because this crate
holds no PDF colour and ruling 8 keeps it that way; the two blue-first ones,
`Bgr8` and `Bgra8`, are reordered there to PNG's red first. `tinker_pdf::Bitmap::from_png`
is the inverse projection: each of the four decoded layouts is one
`PixelFormat`, sixteen bits round to eight there rather than here, and a raster
this decoder returns incomplete — a degradation, correctly, for a comic page —
is refused there, because the caller it exists for compares pictures and would
score missing rows as a difference. `netpbm_encode` is projected the same way:
`tinker_pdf::Bitmap::to_netpbm` re-expresses a bitmap's pixels in the member's
layout and halftones PBM and the inkmap there, and hands this the rows.

`ccitt_g4_encode`, `jbig2_generic_encode`, `jpeg_encode`, `jpx_encode`,
`webp_encode_lossless` and `jxr_encode` have **no** facade counterpart, and that
is the same ruling read the same way rather than an omission. Ruling 11
makes `tinker_pdf` the surface for a *document*; a bilevel raster is not one,
and nothing the facade hands a caller is one. `Bitmap::to_png` exists because a
caller of the facade holds a rendered page; there is no equivalent thing to
project here, and inventing an entry point to satisfy a ruling that does not ask
for one would be the actual mistake. A caller who wants G4, JBIG2, JPEG, JPEG
2000, WebP or JPEG XR bytes depends on the leaf crate, which is what leaf crates
are for. If a facade caller ever wants a JPEG *of a rendered page*, that is a
projection beside
`Bitmap::to_png` and not a re-export of this one.

`jxr_decode` is deliberately **not** a `Filter` or an `ImageCodec` variant.
Those two enums are PDF `/Filter` dispatch — what a `/Filter` *name* resolves
to — and no `/Filter` in ISO 32000-2 Table 6 reaches ITU-T T.832;
`/JPXDecode` is JPEG 2000, a different format. JPEG XR arrives only as an XPS
image part, so it is a free function beside `png_decode` and carries its own
`JxrWarning` set rather than widening `Warning`, which is the closed list of
leniencies a *PDF stream filter* performs. `docs/design/jpeg-xr.md` argues
this at length; the short version is that an entry nothing can name would
make both enums wrong.

**Counted decoding.** A stream's chain runs where `tinker-pdf-cos` applies it,
in `CosDocument::stream_decoded` and `stream_image_input`, and each has a
counted sibling, `stream_decoded_counted` and `stream_image_input_counted`,
that counts the run into an operation's tally when the operation is counting:
the run, whatever the chain returned — a refusal with no bytes, while a
reference that names no stream runs no chain and counts nothing — the stream it
ran on, and the bytes it returned. Each counted read has a noting twin,
`stream_decoded_noting` and `stream_image_input_noting`, that hands back
beside the bytes every filter warning the chain recorded, which the document
records all the same: the facade reads an image's stream through them and
names what the chain tolerated as the image's damage, as it names an inline
image's (ruling 10). A `Counting` view over any `Resolve` counts
the same for code written against the trait, which is how a font's CMaps and
its `/CIDToGIDMap` are counted while a scope reads the font. An editor asked to count
counts its own decodes (`DocumentEditor::stream_bytes`, and the serializer's
when a rewrite deduplicates streams), and `stream_bytes_counted` and
`save_counted` count into a tally the caller carries instead; a stream the
editor holds unfiltered, an import's copy, is handed back as it is and runs no
chain. The facade's doors hand the counts back as `Stats::streams_decoded`,
`most_decodes_of_one_stream` and `bytes_decoded` ([rendering](rendering.md)).
What a document decodes for itself — its object streams, cross-reference
streams and hint tables, read once and kept — belongs to no operation and is
not counted. This crate counts nothing: the counting is where the chain is
applied, so it keeps the empty dependency row it has.

## Refused by name

| What | Typed variant | Why (one line) | See |
| --- | --- | --- | --- |
| JBIG2's extended template (T.88's Amendment 2): a generic region whose twelve adaptive pixels the four here would read as coded data | `Warning::Jbig2SegmentSkipped` (`Jbig2Refusal::ExtendedTemplate`) | A region read at the wrong template is noise that looks like a halftone | [ROADMAP](../ROADMAP.md) row FI-16 |
| The colours of a JBIG2 region in a PDF (T.88's Amendment 3), which is drawn as its shape: black where it paints and nothing where the amendment calls it transparent | `Warning::Jbig2SegmentSkipped` (`Jbig2Refusal::ColourExtension`) | The filter's image is one bit a pixel, which has no colour to give. `jbig2_decode_coloured` gives them to a caller whose page is not a PDF's | ISO 32000-1 7.4.7 |
| A JBIG2 segment of a type that T.88 and its amendments do not have (7.3), which is passed over | `Warning::Jbig2SegmentSkipped` (`Jbig2Refusal::UnhandledSegmentType`) | There is no telling what it holds | T.88 7.3 |
| JBIG2 reference that does not resolve: a retained bitmap-coding context (7.4.2) no referred-to segment left behind, a retained context of the wrong shape for the template consuming it, or a selector naming a custom table the segment did not refer to | `Warning::Jbig2VariantSkipped` | Each is a file contradicting itself rather than a lineage nobody has started. **The whole symbol lineage decodes** — arithmetic and Huffman, with and without refinement, in either combination, either placement orientation, standard tables or the file's own, adaptive state carried across dictionaries or started fresh, and a non-zero refinement delta through **B.14 and B.15** on both the text region's road and the dictionary's | T.88 7.4.2, 7.4.3.1.6 |
| JBIG2 text region whose referred-to dictionary is absent or refused | `Warning::Jbig2VariantSkipped` | 7.4.3 numbers symbols across every referred-to dictionary, so drawing it renumbered says something else — refused whole instead | T.88 7.4.3 |
| JBIG2 dictionary past its symbol or instance budget | `Warning::Jbig2SymbolLimitHit` | `SDNUMNEWSYMS`, `SDNUMEXSYMS` and `SBNUMINSTANCES` are attacker-controlled 32-bit counts; capped before allocation (ruling 1) | [rulings](../rulings.md) |
| JBIG2 symbol more than four times the page it is composited onto, in width or in height | `Warning::Jbig2SymbolLimitHit` | The three caps above bound counts and totals, and none of them bounds **one** symbol. A symbol larger than its page is drawable only by clipping, and `MAX_JBIG2_SYMBOL_PAGE_MULTIPLE` refuses one at the symbol rather than after the budget. Charged per dimension, because a symbol one row tall and a page's worth of pixels wide has the page's area and none of its shape. T.88 permits the combination, so the figure is set against what `jbig2_census.rs` measures rather than taken from the standard | [verification](../verification.md), [rulings](../rulings.md) |
| JBIG2 region or page above the output ceiling | `Warning::Jbig2RegionTooLarge` | Width and height are attacker-controlled 32-bit values; refused before allocation (ruling 1) | [rulings](../rulings.md) |
| JBIG2 decode past sixteen times the pixels its ceiling holds — the output ceiling, or the smaller `Jbig2Params::work_ceiling` its caller names | `Warning::Jbig2BudgetSpent` (`Jbig2Refusal::WorkCap`), its own because nothing it refuses is large | **Every cap above bounds one item, and items multiply**: forty dictionaries each inside `MAX_JBIG2_SYMBOL_PIXELS`, forty regions each inside the ceiling, a symbol placed four million times, a halftone grid stamping a pattern in every cell, or the 1-bits an arithmetic coder feeds itself past a marker. `MAX_JBIG2_WORK_MULTIPLE` is the one bound on the decode: arithmetic decisions, regions made, placements composited and bitmaps copied, counted rather than estimated, against the caller's own ceiling. Every element the decoder keeps a bitmap of its own for — a pattern sliced out of its dictionary, a symbol imported, exported or gathered by a text region — costs `JBIG2_ELEMENT_COST` on top of its pixels, so half a million one-pixel patterns are bounded by their count rather than charged one unit each. The decode stops at the segment that runs it out and returns the page it had. **The render path measures it against the image, not against the output ceiling**, which is one figure for every stream: it names a work ceiling of the image's own `/Width` x `/Height` plus 8 388 608 pixels, twice what one shared `/JBIG2Globals` dictionary at `MAX_JBIG2_SYMBOL_PIXELS` costs in units, so a dictionary that cap admits decodes on any image that names it | [verification](../verification.md), [rulings](../rulings.md) |
| JPX markers SOP and EPH in a header (T.800 A.8) | `Warning::JpxMarkerUnsupported` | **No Table A.2 marker is refused as a capability, and these two are refused for where they are rather than for what they are.** A.8 puts both inside the bit stream and tier-2 reads them there; a header is the one place neither has a meaning. CRG is parsed, carried and not applied, because A.9.1 says it "has no effect on decoding the codestream" | T.800 A.8.1, A.8.2 |
| JPX POC field values: a `Ppoc` Table A.16 does not define, a bound outside Table A.32, an `Lpoc` that is not equation (A-6)'s, two POC segments in one header, a tile-part POC with none in the tile's first tile-part header | `Warning::JpxFeatureUnsupported`, `Warning::JpxStructureInvalid` | A *value inside* the segment rather than the segment, the same shape as the ROI style row below. A volume whose bounds run backwards is not a volume, and clamping one into shape would decode a packet sequence the codestream never described — the same failure as skipping the marker, reached from the other side | T.800 A.6.6, Table A.32, B.12.3 |
| JPX ROI style: an `Srgn` T.800 Table A.25 reserves | `Warning::JpxFeatureUnsupported` | Table A.25 defines one ROI style — 0, "Implicit ROI (maximum shift)" — and reserves the rest. A reserved style is some other realignment of the coefficients, so running H.1's Maxshift arithmetic over it would put the background at the wrong magnitude and draw a plausible picture. Refused by name rather than stepped over | T.800 A.6.3, Table A.25 |
| JPX markers Table A.2 does not define (all of ISO/IEC 15444-2) | `Warning::JpxMarkerUnknown` | Part 2 is roadmap row FI-13; an unknown marker cannot be measured past | [ROADMAP](../ROADMAP.md) |
| JPX coding features: a code-block style **bit** T.800 Table A.19 does not define, unequal channel depths | `Warning::JpxFeatureUnsupported` | A wrong JPEG 2000 decode is a plausible photograph; refusal beats a blur nobody can distinguish from a bad scan. All six of Table A.19's code-block styles decode, so what fires for A.19 is bit 6 or bit 7, which the table reserves — a *value* the standard does not define rather than a capability this build lacks, the same shape as the `Srgn` row above | [ROADMAP](../ROADMAP.md) |
| JPX component precision above 16 bits | `Warning::JpxPrecisionUnsupported` | **A limit, not a gap.** T.800 Table A.11 allows 38; E.1's irreversible path clamps a coefficient to `2^(R_b + 2)` sample units and a coefficient plane is a Q12 `i32`, so 17 bits is where the plane format runs out — and ISO 32000-1 Table 89 has no `/BitsPerComponent` above 16 to hand a widened sample to. Argued in ROADMAP's Named non-goals | [ROADMAP](../ROADMAP.md) Named non-goals |
| JPX tile-parts out of order, or a codestream with no complete tile | `Warning::JpxStructureInvalid` | Out of order is a codestream contradicting itself, and reassembling in stream order would produce a picture wrong in a way that looks like compression. A tile *short* of its declared parts is a different failure — a file that stopped — so it is left blank and reported as `JpxTruncated` wherever any tile survives, which is `JxrWarning::TileDroppedAsZero`'s bargain; only a codestream with no whole tile at all is refused | [ROADMAP](../ROADMAP.md) |
| JPX work/sample/code-block budgets spent | `Warning::JpxBudgetSpent` | The budgets are totals, never refunded — a per-item cap is not a work cap once the structure branches (ruling 1) | [rulings](../rulings.md) |
| JPEG lossless frames other than SOF3's: SOF11, SOF7, SOF15 | `JpegError::Lossless` | SOF11 codes Annex H's differences by the two-dimensional model of H.1.2.3, whose contexts nothing here has; SOF7 and SOF15 code the difference from an earlier frame | [ROADMAP](../ROADMAP.md) |
| JPEG SOF3 frame with a scan that names none of Table H.1's predictors or whose point transform leaves no bit of a sample, or that stands beside another frame | `JpegError::Lossless` | The predictor 0 is a differential frame's (H.1.2.1), and an image has one frame (B.2.1): there are no samples to work out | — |
| JPEG differential frames: SOF5, SOF6, SOF13, SOF14 | `JpegError::Differential` | Annex J's hierarchical progression, where a frame codes the difference from an upsampled earlier one. Same shape as the row above: the entropy coder is not the gap | [ROADMAP](../ROADMAP.md) |
| JPEG precision its process does not have | `JpegError::UnsupportedPrecision` | B.2.2 allows 8 bits in a baseline frame, 8 or 12 in the other DCT-based ones and 2 to 16 in a lossless one; anything else is a header this build will not guess at | — |
| TIFF `PhotometricInterpretation` 4 (transparency mask) — **permanent** | `TiffError::UnsupportedPhotometric` | p.37: the image "is used to define an irregularly shaped region of another image in the same TIFF file". It is not a picture; drawn alone it is a black-and-white stencil of one. The comic path skips such a directory rather than paging it | — |
| TIFF `PhotometricInterpretation` 32803 (colour filter array) — **permanent** | `TiffError::UnsupportedPhotometric` | TIFF/EP's raw sensor mosaic. Turning it into a picture is demosaicing, which is an algorithm chosen, not a format read, and no data adjudicates one choice over another | — |
| TIFF YCbCr with a `YCbCrSubSampling` factor other than 1, 2 and 4, or with an extra sample or a `Predictor` 2 over data units of more than one luminance | `TiffError::UnsupportedSubsampling`, `UnsupportedPredictor` | §21 has those three factors, and says neither where an extra sample goes in a data unit nor which of its samples is differenced from which; in planes, or with a chrominance to each pixel, both are read | — |
| TIFF YCbCr past sixteen bits or in signed or floating-point samples, and YCbCr or CIELab in a fax coding | `TiffError::UnsupportedBitDepth`, `UnsupportedSampleFormat`, `UnsupportedCompression` | `ReferenceBlackWhite` is of codes, which a number is not, and a fax holds bits and no colours | — |
| TIFF `InkSet` other than §16's 1 and 2, and an image of other inks not one of whose names says what it looks like | `TiffError::UnsupportedInkSet` | §16 has two sets. Of the second it has names and nothing of how they look, and a PDF image of inks has to say that of each; the decoder hands the samples and the names back, and the embed door refuses the file | — |
| TIFF `Compression` 6 whose file has no whole JPEG for `JPEGInterchangeFormat` to point at — **permanent** — and every code not above | `TiffError::UnsupportedCompression` | §22 then has a reader put a JPEG together from seven fields of tables and parameters and from strips that are none, and does not say whether a strip has restart markers at its ends, how they are numbered, or whether its length is a multiple of the interval (Technical Note 2, "Ambiguities", which replaced it with compression 7 for that). The rest are named by code, so a refusal says which | — |
| TIFF `SampleFormat` outside 1–4, two formats in one image that is not CIELab, or signed/float on a palette or a JPEG, JPEG 2000 or fax coding | `TiffError::UnsupportedSampleFormat` | Nothing in the sample path carries two number lines at once, and a coder's output is unsigned whatever the tag says | — |
| TIFF `Predictor` 3 on non-float samples or 2 on float ones, `PlanarConfiguration` past 2, a `BitsPerSample` its `SampleFormat` cannot carry or, under a JPEG coding, no frame has, two depths in one image | `TiffError::UnsupportedPredictor`, `UnsupportedPlanarConfiguration`, `UnsupportedBitDepth`, `UnequalBitDepths` | Technical Note 3's predictor is defined for floating point only; nothing in the sample path carries two depths at once | — |
| A magic-43 header whose offset size is not 8 | `TiffError::BigTiff` | BigTIFF is read; a header claiming it with any other offset width is not one | — |
| TIFF past `MAX_TIFF_SAMPLES`, `MAX_TIFF_SEGMENTS` or the caller's ceiling | `TiffError::TooManySamples`, `TooManySegments`, `ExceedsOutputLimit` | Width, height and `StripOffsets`'s count are attacker-controlled 32-bit values; refused before allocation (ruling 1) | [rulings](../rulings.md) |
| BMP under a `biCompression` that is none of Windows' or OS/2's | `BmpError::UnsupportedCompression` | No documentation has a coding for the number | — |
| BMP whose `BI_JPEG` or `BI_PNG` file is refused | `BmpError::Jpeg`, `BmpError::Png` | The refusal of that decoder, by its own name | — |
| BMP at 64 bits a pixel, or a depth its compression cannot carry | `BmpError::UnsupportedBitDepth` | 64 is scRGB fixed point, a number nothing here maps to a display value; `BI_RLE8` at anything but 8 is not RLE8, and no more are ink at 24, RLE24 at 8 or Huffman 1D at 4 | — |
| BMP colour masks that are split, or all zero | `BmpError::BadBitfields` | Shifting a mask with a hole in it produces numbers, and the numbers are not colours | — |
| BMP past `MAX_BMP_SAMPLES` or the caller's ceiling | `BmpError::TooManySamples`, `ExceedsOutputLimit` | `biWidth` and `biHeight` are signed 32-bit fields; refused before allocation (ruling 1) | [rulings](../rulings.md) |
| A GIF image with neither a local nor a global colour table | `GifError::NoColourTable` | §18 lets a decoder supply a system default; a guessed palette is a guessed picture | — |
| A GIF LZW minimum code size outside 1 to 8 | `GifError::BadCodeSize` | The roots are the indices, and an index is a byte | — |
| A GIF with no image before its trailer | `GifError::NoImage` | There is no picture, as distinct from a damaged one | — |
| GIF past `MAX_GIF_SAMPLES` or the caller's ceiling | `GifError::TooManySamples`, `ExceedsOutputLimit` | Two buffers, each charged before it exists (ruling 1). The canvas, at one component indexed or four expanded: thirteen bytes declare a 65 535-square logical screen, and a screen left at zero is the image's own extent, up to 131 070 a side. And the first image's indices, one byte each: its descriptor's 16-bit size is not bounded by the screen, so thirty-five bytes ask for a 65 535 x 4 096 image on a one-pixel screen | [rulings](../rulings.md) |
| The frames of an animated GIF or WebP past `MAX_ANIMATION_SAMPLES` together | `GifError::TooManySamples`, `WebpError::TooManySamples`, with that bound; the frames end there | A frame costs a file a few tens of bytes and its canvas costs what the file says it does, so the cap on one picture is none on a thousand. Four samples for each pixel of the canvas and one for each of the frame's own, charged before it is decoded | [rulings](../rulings.md) |
| A VP8 frame that is not a shown key frame — an inter frame, a hidden key frame — a version past 3, or no start code | `WebpError::Lossy(&str)`, named | A still WebP is one key frame; an inter frame predicts from a picture the file does not have | — |
| A VP8 header with a zero dimension | `WebpError::BadDimensions` | The only WebP header that stores a dimension as itself rather than less one, so the only one that can say zero | — |
| A VP8L stream that breaks a rule of RFC 9649 §3: no `0x2f` signature, a version other than 0, a transform used twice, a colour cache outside 1 to 11 bits, a prefix code that is empty, over-subscribed or incomplete, a `max_symbol` or a repeated length past the alphabet | `WebpError::Lossless(&str)`, the rule named | §3.7.2.1: "The described tree must be a complete binary tree"; a stream that says how to read its pixels wrongly has no pixels to read | — |
| A WebP with no `VP8 `, `VP8L` or `ANMF` chunk, or a `VP8X` or `VP8L` header cut off | `WebpError::NoImage`, `Truncated` | There is no picture, as distinct from a damaged one | — |
| WebP past `MAX_WEBP_SAMPLES` or the caller's ceiling | `WebpError::TooManySamples`, `ExceedsOutputLimit` | Five bytes of VP8L header or seven of VP8 ask for 16 384 x 16 384, and a `VP8X` canvas for 2^24 on a side; charged at four samples, before allocation (ruling 1) | [rulings](../rulings.md) |
| A Netpbm file whose header says nothing usable: no `P1` to `P7`, `PF` or `Pf` magic number, a header cut off, a field that is no decimal number, a PAM line missing or given twice, a `P7` not followed by a newline | `NetpbmError::NotNetpbm`, `TruncatedHeader`, `BadHeader` | There is no picture, as distinct from a damaged one | — |
| A Netpbm width or height of zero or past 32 bits, a maxval of zero or past 65 535, a PAM depth below its tuple type's, a PFM scale factor of zero | `NetpbmError::BadDimensions`, `BadMaxval`, `BadDepth`, `BadScale` | The descriptions bound each, and a sample read past one is another number | — |
| A PAM tuple type other than `BLACKANDWHITE`, `GRAYSCALE` and `RGB`, each with or without `_ALPHA`, and `CMYK` and `CMYK_ALPHA` — the null one, of a header with no `TUPLTYPE`, among them | `NetpbmError::UnknownTupleType`, the type as written | The PAM description: a process "must further define the format to specify the meanings of the data", and a depth is not a meaning | — |
| Netpbm past `MAX_NETPBM_SAMPLES` or the caller's ceiling | `NetpbmError::TooManySamples`, `ExceedsOutputLimit` | A width and a height are decimal fields of any length; refused before allocation (ruling 1) | [rulings](../rulings.md) |
| A gzip member whose ID1 and ID2 are not 31 and 139, whose CM is not 8, or whose FLG sets a reserved bit | `GzipError::NotGzip`, `Method`, `ReservedFlags` | RFC 1952 2.3.1.2: a decompressor checks ID1, ID2 and CM, and a reserved bit may announce a field it would otherwise read as data | — |
| A gzip member whose CRC16, CRC32 or ISIZE disagrees with what it holds, whose deflate data is corrupt, or which is cut off in its header, its data or its trailer | `GzipError::HeaderCrc`, `Crc`, `Size`, `CorruptData`, `TruncatedHeader`, `TruncatedData`, `TruncatedTrailer` | A member its own checks disagree with is a damaged member, and the document it carries is drawn whole or not at all | — |
| A gzip member that inflates past the caller's ceiling, or bytes after a member that begin no member | `GzipError::ExceedsOutputLimit`, `TrailingBytes` | Refused, not cut (ruling 1): a document cut short is a different document, and RFC 1952 2.2 puts nothing between or after a file's members | [rulings](../rulings.md) |
| JPEG XR fixed-point, half-float and 32-bit float pixel formats (Table A.6's SINT and Float rows) | `JxrRefusal::FloatOrFixedPointFormat` | 9.10.7's postscaling makes those numbers mean something `JxrImage`'s 8- and 16-bit unsigned samples cannot say; reinterpreting them returns a picture whose values are a different quantity | [design](../design/jpeg-xr.md) |
| JPEG XR CMYK, CMYKDIRECT, NCOMPONENT and RGBE output formats | `JxrRefusal::UnsupportedColourFormat` | A colour pipeline with no consumer in this engine; a CMYK image read as RGB is a different picture, not a degraded one | [design](../design/jpeg-xr.md) |
| A Table A.6 GUID this build has no row for | `JxrRefusal::UnknownPixelFormat` | The GUID is what names the channel order, so an unknown one cannot be guessed at | [design](../design/jpeg-xr.md) |
| JPEG XR packed output depths BD1WHITE1, BD1BLACK1, BD5, BD565, BD10 | `JxrRefusal::PackedOutputBitdepth` | 9.10.8.3 to 9.10.8.6's sub-byte and cross-byte packings | [design](../design/jpeg-xr.md) |
| JPEG XR interleaved alpha image plane (8.3.18) | `JxrRefusal::InterleavedAlphaPlane` | A.3.2's *separate* plane is what the platform encoder emits and what decodes here; the interleaved form has no fixture, and building it against nothing is how a plausible wrong decode gets shipped | [design](../design/jpeg-xr.md) |
| JPEG XR YUV420, YUV422 and YUVK internal colour formats | `JxrRefusal::SubsampledInternalFormat` | 9.10.3's chroma upsampling and a macroblock geometry that is not the 4:4:4 one this build implements — three whole branches of clauses 8.7, 9.5, 9.6 and 9.8, absent rather than written and untested | [design](../design/jpeg-xr.md) |
| JPEG XR windowing with a non-zero top or left margin (8.3.13) | `JxrRefusal::WindowedOrigin` | It shifts the whole sample grid off the macroblock origin; the bottom and right margins are ordinary padding and are always handled | [design](../design/jpeg-xr.md) |
| JPEG XR past `MAX_JXR_SAMPLES`, `MAX_JXR_TILES`, `MAX_JXR_COMPONENTS`, `MAX_JXR_MACROBLOCKS` or the caller's ceiling | `JxrError::TooManySamples`, `TooManyTiles`, `TooManyComponents`, `TooManyMacroblocks`, `ExceedsOutputLimit` | 8.3.23 permits 4096 tile columns, 8.4.12 permits 4111 components and 8.3.21's dimensions are 32-bit, and the standard bounds each factor without bounding the product; the budgets are **totals**, checked before any buffer exists (ruling 1) | [rulings](../rulings.md) |

Every `JxrRefusal` variant is reached by a test in `src/jxr/tests/`, for the
reason `refusals.rs`'s header gives: a
published refusal list nothing reaches is a claim rather than a check, and a
refusal whose condition becomes unreachable should fail a test rather than
quietly become decoration.

**JPEG XR damage is a warning, not a refusal.** A tile that will not parse is
dropped to zero and reported as `JxrWarning::TileDroppedAsZero`, which is
8.7.10.1's own NOTE 1 and ruling 2's degrade path; an alpha plane that will
not decode, that the file ends before, or whose place it does not state leaves
an opaque image and `JxrWarning::AlphaPlaneDropped`. Both set `complete` to
false. A plane whose length alone is not stated is read as far as the file goes
and reported as `JxrWarning::AlphaPlaneUncounted`. The distinction
is deliberate: damage that costs *pixels* leaves a partial image, and damage
that costs *meaning* is refused.

### JPEG XR: decoded but unadjudicated

The refusals above are decisions. This is the other list — what decodes with
**nothing checking that the result is right** — and it exists because JPEG XR
is the only codec here with no second implementation available to this
repository. Ruling 13 forbids asking one: a third party may generate an input
and may never adjudicate an output. The list, the four first-party evidence
legs that stand in place of an oracle, and what each of them cannot reach are
in [design/jpeg-xr.md](../design/jpeg-xr.md) and
[features/xps.md](xps.md); the largest single gap is a **lossy image of a kind no
fixture is**, whose quantizers nothing holds to a raster's own coefficients.

The list is a **limit rather than owed work** — [ROADMAP](../ROADMAP.md)
carries it under Named non-goals for that reason. Only T.832's own
conformance bitstreams would close it, and they are not freely licensed.

Every JPX refusal also returns `FilterError::Unsupported(Capability::Jpx)`;
the warning names the reason, because the refusal is an `Err` and ruling 10
wants the reason to survive it.

## Verified

- `crates/tinker-pdf-filters/tests/complexity.rs` — one test a codec, holding
  each to [resource exhaustion](../design/resource-exhaustion.md)'s
  size-scaling law through its counted door: the work at four times a size is
  at most 4.4 times the work at that size, for inflate's compressed text and
  stored blocks, LZW's codes, ASCIIHex's digits, ASCII85's groups,
  RunLength's runs, the PNG and TIFF predictors' rows, brotli's meta-blocks,
  CCITT's G4 rows, a G4 row of more changes and G3 rows, a JBIG2 generic
  region's rows, and the rows of a PNG, a TIFF, a GIF and a BMP; the MCUs of a
  baseline 4:2:0 JPEG from `jpeg_encode` and of a progressive one in four
  scans written from T.81 G.1, and the restart intervals of an arithmetic one
  repeating the interval `tests/complexity/arithmetic.rs` commits, which
  `jpeg.rs`'s unit test holds to the QM encoder that wrote it, and the rows of a
  lossless one; the tiles of a
  JPEG 2000 codestream written from T.800 Annexes A and B around a code-block
  the MQ encoder codes, and one of as many tiles as the format allows; the
  pixels of a lossless WebP and the macroblocks of a
  lossy one, written from RFC 9649 and RFC 6386; and three pairs of the
  committed lossless JPEG XR pictures whose areas are four times one another.
  Each decode gives back what was written, alike through the uncounted door,
  and each transform codec's counted door answers as its uncounted one over
  every cut of its shapes.
- `crates/tinker-pdf-filters/tests/vectors.rs` — byte-vector fixtures for
  the byte filters and predictors, each with recorded provenance: genuine zlib output,
  a libtiff-produced LZW strip, the `-----A---B` example of 7.4.4.2 verbatim.
- `crates/tinker-pdf-filters/tests/brotli_vectors.rs` — the Brotli decoder
  against committed streams a real encoder made of plaintexts the test states,
  and against the shapes no encoder emits, written bit by bit from RFC 7932
  §9.2. `src/brotli/tests.rs` holds the transcribed tables to the CRC-32s the
  RFC publishes for them, and the filter's door to a stream cut at every byte,
  stopped at every ceiling, damaged, and followed by bytes; its large-window
  streams are built from RFC 9841 §6, one of them copying from more than
  16 MiB back.
- `src/jpeg/encode/tests.rs` — the JPEG encoder's frames read back by T.81's
  text rather than by the decoder: the segments of a datastream, every symbol
  its scans code and the coefficients they stand for, over rasters flat,
  smooth, sharp-edged and noise in both colours and samplings, with restart
  intervals and without. An optimised frame's tables are K.2's procedure,
  worked through in the test over the symbols the scan codes, its coefficients
  are the frame's on Annex K's tables, and the decoder makes the same samples
  of both; and K.2 at its limits, over frequencies that ask for codes past
  sixteen bits and past the thirty-two its figures allow for. A progressive
  frame's scans are held to G.1.1.1's control — the order of its bands, one
  bit a scan, one component to an AC scan — and come to the baseline frame's
  coefficients and samples, and each scan of an optimised one has K.2's tables
  for its own symbols. Each preset's tables are the ones listed above, and the
  ones its frame defines.
- `src/jpeg/lossless/tests.rs` — the lossless process held to Annex H by a writer
  of its own, which codes samples by the annex's text and shares nothing with the
  decoder: every predictor at every precision with every point transform gives
  back the samples; components interleaved, apart and split, alike or subsampled,
  in ratios that do not divide too, with restart intervals and without; the
  colour at eight bits, above and below; every reduced sample the mean worked out
  in the test; and one frame worked out by hand, code by code. A frame that
  streams gives what the whole image does and holds a strip's lines; a cut scan
  keeps what it had; and each refusal is reached by its name.
- `src/brotli_encode/tests.rs` — the Brotli encoder at every level: text,
  operators, records, noise, single bytes and repeats at distances and lengths
  the test draws, read back by the decoder; each part read back alone — prefix
  codes, context maps, type counts, distances under every alphabet, commands
  against §5's table; the dictionary's words found under every transform the
  finder knows and written shorter for it; a copy from the window's far edge
  and none from past it; and a slower level's stream smaller than a faster
  one's. `tests/props.rs` reads back what proptest draws, and
  `determinism.rs`'s `brotli_encoding_is_stable_across_targets` pins the bytes
  of each level.
- `src/webp_encode/tests.rs` — the lossless WebP encoder's files read back by
  the decoder at every effort: noise, slopes, repeats, pages, palettes of every
  bundling width and one colour past the largest, at sides of one pixel to
  16 384; every plan of transforms by itself; and each part of a stream by the
  decoder's reader of it — prefix codes, runs of code lengths, distances in an
  image of any width, copies from the farthest a distance says and no farther,
  every size of colour cache with one group of codes and several. A picture made
  by one of §3.5.1's predictors leaves nothing when it is fitted, shares of one
  colour in another are found again, a parse costs what a path worked out over
  every distance and length does, but for a little, and a slower effort never
  writes more. The decoder and the encoder share one reading of the format: what
  holds it is the files of other encoders, below.
  `tests/webp_sizes.rs` holds the table of sizes to what both encoders write,
  `tests/props.rs` reads back what proptest draws, and
  `tests/fingerprints.rs`'s `webp_encoding_is_stable_across_targets` pins the
  bytes of each effort.
- `src/jxr/tests/encode.rs` — the JPEG XR encoder's tile packets held to
  another's: each lossless fixture, decoded and coded again as it was coded,
  comes to the platform encoder's own bytes in every packet, in every pixel
  format and overlap, in one tile and in four, and in both orders. Beside that,
  every sample back through the decoder at sides of one pixel and up, in soft
  tiles and hard at every overlap; the error of a lossy file within what its
  quantizers allow, each of which moves its own band and channel alone; a hard
  tile's packets the same whatever becomes of another; and the headers, the
  level and every refusal. `src/jxr/tests/encode_coefficients.rs` reads each code
  back by the decoder's reader of it, past what a picture reaches,
  `tests/props.rs` reads back what proptest draws, and `tests/fingerprints.rs`'s
  `jxr_encoding_is_stable_across_targets` pins the bytes.
- `crates/tinker-pdf/tests/brotli_filter.rs` — the same committed streams
  through a PDF's `/Filter /BrotliDecode`; the filter in a chain and under
  Table 10's predictors; what it tolerates, warned about on its stream; a page
  whose content and image are coded so, which draws as its uncoded twin; the
  image recoded on save; and a document whose object stream and
  cross-reference stream are Brotli, opened without repair.
- `crates/tinker-pdf-filters/tests/props.rs` — proptest: no panic on
  arbitrary bytes, and no decoder ever exceeds `Limits::max_output`.
- `crates/tinker-pdf-filters/tests/containers.rs` — `inflate_raw` and CRC-32
  as their container consumers use them.
- `crates/tinker-pdf/tests/stream_end_of_line.rs` — generated pages whose
  content stream and ICC profile are coded through each byte filter, their
  `/Length` counting the end-of-line before `endstream` in each of its forms
  and after blanks: each opens, draws and reads its profile with no warning;
  a chain that re-encoded the marker with its data reads the same; and a byte
  after the marker that is not white space is still `Filter(TrailingGarbage)`
  on its stream.
- `crates/tinker-pdf-filters/tests/jpx_annex_j.rs` — T.800 Annex J.10's
  published 100-byte codestream, decoded to the nine samples J.10.5 states,
  held byte for byte to `tests/jpx/annex-j10.j2c`, the same codestream
  committed as a file the facade's tests read
  (`the_committed_codestream_is_the_transcription`), and **the same
  codestream with its packet headers relocated into a PPM and into a PPT**. That second pair is evidence rather than self-agreement
  because J.10.3 and J.10.4 publish where each packet's header ends: Table
  J.20 lists the first header's three bytes, J.10.4 gives its body's offset
  as octal 0125, Table J.21 lists the second header's four bytes and J.10.4
  gives its body's offset as octal 0137. The relocation moves published bytes
  across a published boundary and is judged by published samples; only the
  marker segments around them are this repository's, and they are asserted
  against Tables A.38 and A.39 field by field before any decode runs. The
  file also records a J.10 **erratum**: J.10.3's prose says the second packet
  header begins at octal 0134, while Table J.21 immediately below it lists
  `0xC0`, which is the byte at 0133 — and J.10.4's 0137 for the second body
  agrees with 0133. The nine samples encode to the hundred bytes in the same
  file (`j10_5s_samples_encode_to_j10s_published_codestream`).
- `crates/tinker-pdf-filters/tests/jpx_encode.rs` — `jpx_encode` read back
  by the decoder: reversible encodes of one to four components at every
  precision from 1 to 16 bits, signed and unsigned, decode to their source
  exactly; irreversible ones at every level count, in both forms of QCD,
  decode within the bound `tests/jpx_support/bound.rs` works out from the
  codestream's own steps, T.800's filters and every rounding; RGB through the
  RCT decodes exactly and through the ICT within the bound; tiled, offset and
  subsampled encodes do both, tiles one sample wide at either parity among
  them; precincts from one coefficient to the default decode exactly, their
  geometry held to partitions worked by hand in
  `src/jpx/tests/encode_tier2.rs`, since the two halves share it; each of one
  to eight layers is within its budget and most of the way to it, measured by
  the one length the cut codestream decodes at, and the whole decodes as one
  layer does; and every refusal fires by its own name with its own figures.
  `src/jpx/tests/encode_tier1.rs` recomputes each code-block's hull from the
  codestream and holds every layer's cut to a point of it and to one slope.
  One image decodes to the same samples in all five progression orders, whose
  sequence the encoder sorts and the decoder walks, the two compared packet
  for packet; and a JP2 file is its boxes byte for byte around the bare
  codestream. Then the options are crossed: a sweep encodes a small image in
  the whole product of both wavelets, one to four components with a component
  transform and without, precisions, tiles, levels, precincts, code-blocks,
  one layer and three, the five orders and both containers, decodes each
  exactly or within its bound, and prints how many it ran. A configuration the
  encoder refuses there is a failure and not a skip. Two files it writes, one
  by each wavelet, are pinned byte for byte on every target beside the
  engine's other fingerprints ([determinism](determinism.md)).
- `crates/tinker-pdf-filters/tests/jpx_reference.rs` — the JPX decoder
  against committed reference decodes: codestreams made with `opj_compress`
  from this repository's own images, lossy references decoded once by
  `opj_decompress` (OpenJPEG 2.5.0), byte-identity pinning container,
  tier-2, tier-1 context numbering, dequantisation, the 5/3 and the DC level
  shift in one comparison. **It invokes nothing**: ruling 13 keeps the
  committed decodes as a measurement and rules out ever regenerating them as
  a check.
- `crates/tinker-pdf-filters/tests/jpx_annex_j.rs` and
  `jpx_annex_h.rs` — **the two JPX checks the standard itself
  adjudicates.** T.800 Annex J.10 publishes a complete 100-byte codestream,
  annotated field by field, with its intermediate coefficients in J.10.4 and
  its nine decoded samples in J.10.5; `jpx_annex_j.rs` transcribes the
  codestream from the annotated field listings rather than from the hex dump
  and asserts each named field sits at J.10's own octal offset *before* any
  decode runs. `jpx_annex_h.rs` builds Annex H's region of interest on top of
  it: T.800 publishes no ROI test data anywhere, but H.1 rewrites exactly the
  coefficients J.10.4 prints, so the fixtures are J.10's codestream with
  `SPqcd` exponents lowered and an RGN inserted, and H.1's own arithmetic
  says what comes out. The link from coefficients to samples is checked by a
  second transcription of (F-3) to (F-6) and G.1 living in that file, which
  the standard adjudicates — it must reproduce J.10.5 from J.10.4 — before it
  is used to predict anything.
- `crates/tinker-pdf-filters/tests/png_suite.rs` — the PNG decoder **and the
  encoder** against PngSuite, 176 files in the 2017jul19 release: all fifteen
  legal colour-type/depth pairs, and fourteen broken-by-design files that must each
  be refused. Runs when `TINKER_PNGSUITE` points at the set, and prints
  `RAN`/`SKIPPED` so a missing corpus never reads as a pass.

  The encoder's two legs are there because one of them is not enough.
  **Leg one** decodes each of the 162 readable files, encodes the raster,
  decodes that and requires the same pixels — which means the raster going in
  was produced by an encoder nobody here wrote, at every legal pairing,
  interlaced and not. **Leg two** transcribes 9.2's five *reconstruction*
  formulas into the test and rebuilds the raster from the encoder's own IDAT
  without calling `png_decode` at all. Leg two exists because `png/encode.rs`
  filters with the same `predictors.rs` Paeth predictor `png.rs` unfilters
  with, so a defect in it moves both directions together and leg one stays
  green: what catches one is leg two, and the decoder tests that compare two
  third-party files against each other rather than against our own output
  (the Adam7 twins and the published equivalence classes). The container is
  asserted against clause 5 rather than against the
  reader: the signature, IHDR first with 11.2.2's thirteen bytes, IEND last and
  empty, every chunk's CRC recomputed over its type and its data, and the IDAT
  payload, cut into chunks as the deflater emits, equal to the fast level's
  zlib stream of the filtered stream. The writer in bands is held to the
  writer whole in `png/encode/tests.rs`
  (`a_png_written_in_bands_is_the_png_written_whole`: the four colour types,
  tight and padded, several chunks long, in bands of one row, of every prime
  height up to 61 and of all rows, and rows longer than a feed; each call's
  bytes whole chunks), with its refusals
  (`a_writer_refuses_rows_its_picture_does_not_have`), its chunk's bound
  (`the_open_chunk_is_reserved_at_its_bound`) and what it holds
  (`a_writer_holds_three_rows_its_deflater_and_one_chunk`). The samples door is
  held there too, and PngSuite's two legs run the eight-bit door, so its
  evidence is the clauses: `every_table_11_1_pair_round_trips_at_its_own_depth`
  writes a raster of each of the fifteen pairs, rows ending inside a byte and
  padded by the stride, with a palette and each `tRNS` form, and reads it back
  through `png_scan`, inflate and 9.2's reconstruction transcribed in the
  test rather than called from the crate — the same samples, palette and
  transparency, IHDR carrying the pair and the chunks in 5.6's order;
  `an_iccp_chunk_carries_the_profile` holds the chunk to 11.3.3.3's fields and
  10.3's zlib header, `png_scan` returning the profile under a ceiling and not
  past it, the two doors writing one file, and every name 11.3.3.3 refuses
  refused; and `a_format_a_png_cannot_carry_is_refused_by_name` reaches every
  refusal before a byte is written. `png/tests.rs`'s
  `an_iccp_chunk_out_of_place_or_out_of_shape_is_dropped` holds the reader to
  5.6's place and 11.3.3.3's layout.
- `crates/tinker-pdf/tests/png_input.rs` — `Bitmap::from_png`, the other
  direction of the same mapping: the round trip through `to_png` exact for
  every page format, and every expectation named from the bytes the test wrote
  rather than decoded a second way.
- `crates/tinker-pdf/tests/png_output.rs` — `Bitmap::to_png` over all six
  `PixelFormat`s, which is the half PngSuite cannot see because PngSuite has no
  `Bitmap`. It owns the format mapping: the colour type in IHDR for each, alpha
  surviving `Rgba8` and `GrayA8`, a padded stride not being written as pixels,
  and the two converted formats named by colour rather than by comparison —
  pure cyan is `(0, 255, 255)` because 8.6.4.4 says so, and sRGB's green
  primary at its published CIELAB coordinates comes back green rather than the
  mauve its encoded bytes are when read as RGB.
- `tests/image_fixtures.rs` holds the TIFF additions to **tifffile 2026.3.3**'s
  files from authored pixels: CMYK uncompressed and deflated, signed 8/16/32
  (the last with 32-bit horizontal differencing), float 16/32/64 (the 32 under
  `Predictor` 3) over values that are whole 128ths so every width holds them
  exactly, BigTIFF in both byte orders, JPEG 2000 as one strip and as a
  padded 16 x 16 tile grid (OpenJPEG 2.5.4, lossless), and a four-directory
  file with a reduced-resolution copy in it. Each test reads the tag proving
  its fixture has the feature before it compares a pixel, and every expected
  number is the recipe through the stated mapping.
- In-crate: `tiff.rs` is held to files this repository writes byte by byte
  from TIFF 6.0's own field layouts, and to coded strips written from the
  coding specification that owns each — a real T.4/T.6 coder for compressions
  2, 3, 3-with-2D and 4, both LZW bit orders from one code stream, and a
  baseline T.81 datastream split the way Technical Note 2 splits one. Both
  byte orders, strip and tile layout, all four photometric interpretations and
  every compression above decode to a raster asserted against literal expected
  bytes. `packbits.rs` decodes §9's own worked example, both halves
  transcribed from the specification text. `mutated_fixtures_never_panic` puts
  the same fixtures through seeded xorshift damage aimed at the directory's
  entry array, so ruling 1 is enforced on stable and not only under
  `cargo-fuzz`. Every TIFF warning is reached by a test that asserts it, for
  the reason `jpx`'s refusal suite exists: a variant nothing
  can reach is a claim rather than a check. The fax writer is held by the
  same coder: `a_fax_wrapped_in_a_tiff_decodes_as_the_fax` codes one picture
  two-dimensionally, as modified Huffman, one-dimensionally with EOLs —
  byte-aligned and not — and with none, and mixed, byte-aligned and not, in
  both polarities, and `tiff_decode` of each file `tiff_fax` writes is what
  `ccitt::decode` makes of the data under its parameters, its strip the data
  byte for byte and its directory, walked by p.15, the map;
  `a_fax_a_tiff_cannot_state_is_refused` reaches each refusal.
- `src/exif/tests.rs` holds each orientation's matrix and its order of samples to
  the sides p.36 names for the first row and column, Table 21's values to the
  orientations T.832 gives them, and each carrier of an Exif profile, whole,
  cut short and out of place, to what it states.
  `crates/tinker-pdf/tests/image_orientation.rs` holds the page: a JPEG, a PNG, a
  WebP and a TIFF of each orientation, alone and in an archive, a picture in an
  HTML file and in an SVG, and a JPEG XR in an XPS document, each drawn as the
  tag's own words put its samples.
- `crates/tinker-pdf-filters/tests/image_fixtures.rs` — the BMP decoder held
  to **pictures a third-party encoder was handed**: `tests/images/make-images.py`
  authors each as a formula, Pillow 12.3.0 and imagecodecs 2026.3.6 write it,
  and the test recomputes the formula — ruling 13's lossless rule, where the
  expected answer is the generator's input. 1, 8 grey, 8 palette, 24, 32
  `BI_RGB` and 32 `BI_BITFIELDS` with alpha are exact. What no encoder here
  writes — RLE4, RLE8, 2 bits, 16-bit bit fields, top-down, OS/2 — is held to
  bmpsuite 2.8's files **as relations**: files that describe one picture must
  decode to one, so `pal8rle` is `pal8` and `pal8` is pinned by Pillow's
  authored palette. `src/bmp/tests.rs` reaches every `BmpError` and every BMP
  warning with a file written from the Win32 structure layouts. **GIF** is held
  the same way to two encoders: Pillow, whose writer always codes with 256
  roots, for the palette, grey, interlaced, local-table, transparent and
  animated files; and omggif 1.0.10, which sizes the root set from the
  palette, for two- and four-bit roots and for a first image smaller than its
  screen, on the global table and on a local one. Each test reads the
  descriptor byte that proves its fixture exercises what it claims — the
  interlace flag, the local-table flag, the code size. Of the animated files each
  frame is held to the picture that the encoder was given for it, the second of
  the GIF's being the pixels that change with a transparent index for the rest,
  and the first frame of every file to `gif_decode`'s and `webp_decode`'s.
  `src/gif/tests.rs` builds Appendix F's KwKwK code, every root size from 1 to
  8, and one file per `GifError`. **Lossless WebP** is held to libwebp through
  two bindings: Pillow for RGB, RGBA with `exact=True` (which keeps the colour
  under a transparent pixel), method 6 at quality 100 (libwebp's exhaustive
  search, for transforms), two, four and sixteen colours (the colour-indexing
  transform at each of its bundling widths), a 160 x 96 picture of repeated
  tiles beside noise (back-references, the colour cache, literals and meta
  prefix codes in one file), a picture whose every pixel is its top-right
  neighbour (the top-right predictor in the last column, where §3.5.1's
  neighbour is the first pixel of the same row) and a two-frame animation;
  imagecodecs for RGBA. Every pixel is the
  recipe, and the tests that claim a transform read the fixture's header bits
  to show it is there. **Lossy WebP** has no exact generator input to be held to, and
  its answer is still never another decoder's. **VP8 itself is held to the
  WebM project's published test vectors**: `src/webp/vp8/tests.rs` decodes
  every key frame of `webmproject/vp8-test-vectors` at commit `8afcf057` and
  compares the MD5 of its I420 planes with the one published beside it. The
  vectors carry no licence, so they are not committed: `tests/vp8-vectors/fetch.sh`
  fetches that commit into `target/` and checks every file against
  `tests/vp8-vectors/SHA256SUMS`, and the test runs locally over what it
  fetched, with `TINKER_VP8_VECTORS_REQUIRED=1` set (a missing set is then a
  failure, and so is any set that is not the pinned 61 files and 182 key
  frames); a run that proves the decoder prints `vp8-test-vectors: RAN`.
  RFC 6386 ends at the planes, so the conversion to
  RGB is held beside them to what it claims: BT.601's limited-range matrix,
  worked out in exact integer arithmetic over all 2^24 inputs, which
  `yuv_to_rgb` meets to within one level; the upsampler's 9:3:3:1 weights, to within one; and
  which chroma row and column each pixel takes as nearer, by hand on a 4 x 4
  picture. The Pillow and imagecodecs files — quality 10 at method 6, 55 (a
  filter level of exactly 15), 80 and 100, sizes that crop inside a
  macroblock and a chroma sample, alpha unfiltered and horizontally filtered,
  a two-frame animation — are held to **the recipe they were encoded from, at
  a stated distance**: a mean squared error bound per file. That bound is
  coarse on purpose and the test says what it catches — a token read in the
  wrong context, a prediction from the wrong edge, Cb and Cr swapped, chroma
  from the wrong row — and what it does not: a decoder that skips the loop
  filter passes it, and the test vectors are what catch that. The alpha,
  lossless at `alpha_quality=100`, is the recipe's exactly.
  `src/webp/tests.rs`
  builds VP8L streams bit by bit — literals, a back-reference, one before the
  first pixel, subtract-green, an `ANMF` frame at an offset on its canvas, a
  padded chunk — every `ALPH` filter and both codings, six `ALPH`s that will
  not decode, and one file per `WebpError`. Beside the vectors, frames
  built with §7.3's own boolean encoder: prediction alone, a token partition
  that ends early, and every lossy refusal.
- In-crate: `jbig2.rs` decodes T.88 Annex H.1's published datastream example
  byte for byte, and `jbig2/file.rs` cuts each of its three pages as a PDF
  embeds one — inline and split between a stream and its globals — and holds
  the file it writes to decode as the stream does, its header to D.4 and,
  for page 1, its bytes to the annex's own through that page's end
  (`a_stand_alone_file_decodes_as_its_embedded_stream`,
  `a_written_file_header_is_annex_ds`); `jbig2/encode_symbols.rs` holds generated
  dictionaries, text regions and pages to decode to what they were coded from,
  a page within half the work its reader allows; `mq.rs` holds Annex H.2's test
  sequence as a permanent fixture, because the coder serves two codecs;
  **`qm.rs` holds T.81 K.4.1's, in both directions** — the published bytes
  decode to the published decisions and the published decisions encode to the
  published bytes — and that fixture
  walks **26 of Table D.3's 113 rows**, counted rather than claimed, so what it
  does *not* reach is visible too; `src/jpx/tests/refusals.rs` reaches every
  entry of the JPX refusal list, so "the refusals are the feature" is checked,
  not claimed.
- Fuzzing: the `ascii_filters`, `lzw`, `inflate`, `ccitt`, `jpeg`, `jbig2`,
  `jpx`, `jxr`, `brotli`, `png`, `bmp`, `gif`, `webp` and `tiff` targets
  drive this crate's decoders, and `rar` and `sevenz` borrow its CRC-32.
  `tiff` reaches other decoders through one parser, because a two-byte
  `Compression` field is what chooses between them; some of its committed
  seeds are written by an `#[ignore]`d test in this crate so those seeds and
  the fixtures cannot drift. `jbig2_encode` drives the JBIG2 encoder over pages
  its input draws and holds every output to decode to its page;
  [`jbig2_encode_seeds.rs`](../../crates/tinker-pdf-filters/tests/jbig2_encode_seeds.rs)
  writes its seeds and replays them on stable. `brotli` has its encoder write
  what it was given, and `webp` and `jxr` the picture they decoded, and each
  holds that to come back.
- Downstream: the `image`, `jbig2` and `jpx` render fingerprints in
  `crates/tinker-pdf/tests/determinism.rs` pin decoded pixels bit-for-bit
  across targets, and those of the Brotli, JPEG, JPEG 2000 and JBIG2 encoders,
  with the WebP and JPEG XR encoders' in this crate's `tests/fingerprints.rs`,
  the bytes they write ([determinism](determinism.md)). See
  [verification](../verification.md) for the full harness.
