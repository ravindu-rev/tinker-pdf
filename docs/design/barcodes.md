# Barcodes

*For [ROADMAP](../ROADMAP.md) rows ED-49 and ED-50.* A barcode is data turned
into dark and light modules, and modules drawn on a page. This document fixes
the crate that does the first half, `tinker-pdf-barcode`: what it takes and
what it returns, which symbologies it holds and which specification each one
is held to, the error-correction coding they share, and the clear space and
the human-readable text a symbol carries with it. It fixes the door that draws
a symbol on a page as vector paths. And it names what reads every drawn symbol
back: the decoder of row ED-50, whose own section ED-50.1 adds here.

A symbol is right when it is the symbol its specification prints for the same
data. Every symbology is therefore held to its own specification's worked
examples, transcribed into tests, and nothing here is held to what another
generator draws.

## Scope

- **The crate and its coding** (ED-49.2a, ED-49.2b): `tinker-pdf-barcode`, a
  PDF-free leaf (ruling 8), and the Reed-Solomon coding over the fields the
  symbologies use.
- **Linear symbologies** (ED-49.3, ED-49.4, ED-49.5b): Code 128 with GS1-128,
  Code 39, Code 93, EAN-13, EAN-8, UPC-A and UPC-E with their two- and
  five-digit add-on symbols, ITF-14, Codabar and MSI.
- **Postal codes** (ED-49.5a, ED-49.5b): the United States' Intelligent Mail
  barcode, Australia Post's and Japan Post's customer barcodes, and Royal
  Mail's RM4SCC and Mailmark and PostNL's KIX.
- **Two-dimensional symbologies** (ED-49.6 to ED-49.12): QR in every version
  and error-correction level with structured append, Micro QR, rMQR, Data
  Matrix ECC 200 with its GS1 form, PDF417, MicroPDF417, Aztec, MaxiCode and
  the seven symbols of the GS1 DataBar family.
- **Payment profiles** (ED-49.13): the European Payments Council's credit
  transfer, the Swiss QR-bill and EMVCo's merchant-presented mode, as data
  formats over QR.
- **Drawing** (ED-49.14a, ED-49.14b): a symbol on a builder page, and
  `tpdf barcode`.
- **The proof** (ED-49.15): every generated symbol read back by ED-50's
  decoder, and a fingerprint of a page of symbols. **Its speed row**
  (ED-49.16), in MS-04's set.

## Non-goals

- **A symbology the scope does not name** — GS1 Composite, Data Matrix's
  rectangular extension, Han Xin, DotCode, Codablock, Code 11, the
  Industrial and Matrix forms of 2 of 5, Pharmacode. Each is a row of its own
  when it is asked for, and the crate's shape admits it.
- **Retired and private postal codes.** POSTNET and PLANET, which USPS-B-3200
  calls legacy and says the Intelligent Mail barcode has replaced, and any code
  whose post does not publish its specification.
- **Structured append beyond QR's**, and Aztec's runes.
- **What the data means.** The crate checks what a symbology's own rules check:
  the characters it can hold, the lengths it takes, its check digits, the shape
  of a GS1 element string. That a ZIP Code exists, or that an application
  identifier's date is a date, is the caller's.
- **Press compensation and print grading.** A symbol is drawn at its nominal
  dimensions. Narrowing its bars for a press that spreads ink is the print
  workflow's, and a grade is a measurement of a printed label.
- **Barcode fonts and barcode images.** A symbol is drawn as paths. A raster of
  it is the renderer's, made as any page's is.

## Design

### The crate

`crates/tinker-pdf-barcode` depends on nothing, internal or otherwise: data and
plain options in, modules and text out, with no PDF type and no drawing. It
holds no floating point. Every measure is a whole number of a stated unit, so a
symbol is the same symbol on every target without a claim to prove (ruling 9).

Each symbology is one function that takes its data and a small options value
and returns a `Symbol` or a `BarcodeError`. The error says which rule the data
broke: a character the symbology cannot hold, with its position; a length it
does not take; a check digit the caller gave that is not the one the rest of
the data has; more data than the largest symbol holds, or than the size the
caller asked for. Capacity is checked before a symbol's memory is allocated, so
the memory a call takes is bounded by the largest symbol its specification
defines (ruling 1), and no input panics.

The caller's bytes are what a symbol holds. Where a symbology's reader would
otherwise read them in the specification's default character set, a caller who
wants another names it, and the symbol states it as an Extended Channel
Interpretation designator before the data it governs. Nothing states a
character set the caller did not name. A symbology whose modes compact some
characters — Code 128's three code sets, QR's four modes, Data Matrix's six
encodations, PDF417's three compactions, Aztec's five tables — is given the
switches that make the shortest symbol, found by a search over every reachable
state rather than by a rule of thumb, a tie going to the choice the
specification lists first.

QR's Kanji mode takes the two-byte Shift JIS codes themselves, so the crate
carries no character table. The facade makes them from text through the
engine's own encoder, the one `layout_text` writes that encoding with.

GS1's element strings are one type, read once for every symbol that has a GS1
form (GS1-128, GS1 DataMatrix, QR with FNC1 in first position, the expanded
DataBar symbols): application identifiers and their values, written in the
bracketed form a person reads, with the separator the GS1 General
Specifications ask for after every value whose identifier does not have a
predefined length.

### What a symbol is

A `Symbol` is its modules, its clear space and its human-readable text. Its
modules take one of four shapes, the four the symbologies need:

| Shape | What it holds | Unit | Symbologies |
| --- | --- | --- | --- |
| Rows of bars | rows from top to bottom, each a height and its bars, each bar a start and a width | half a module across, a module down | every linear symbology, PDF417, MicroPDF417, the DataBar family |
| Bit matrix | a width, a height and a bit a module | a module | QR, Micro QR, rMQR, Data Matrix, Aztec |
| Four-state bars | a state a bar — tracker, ascender, descender, full — with the pitch, the bar width, the height of the tracking region and how far an ascender and a descender run past it | a micrometre | the postal codes |
| Hexagons | MaxiCode's grid of offset rows and its finder pattern | a module | MaxiCode |

- **Rows** hold a linear symbol as one row. An EAN or UPC symbol is two, all
  its bars and below them the guard bars that run on past the others; a stacked
  symbol is its rows and the separators between them; ITF-14's bearer bars are
  rows of one bar. Widths count half modules because a symbology of narrow and
  wide elements prints its wide ones between twice and three times its narrow
  ones, and two and a half has to be a whole number.
- **Four-state bars** carry their own dimensions because a post states them as
  lengths, not as multiples of a module: how tall a tracker is and how far
  apart two bars stand are the code's, and a caller scales them by one factor.
  Each is the middle of the range its post allows, or the size the post calls
  standard.
- **A row's height** is the caller's, no less than the least its specification
  allows, which is what it is when the caller names none.

The **clear space** (a *quiet zone* in most of the specifications, a *clear
zone* in the postal ones) is the space each side of the modules that must stay
unprinted. It travels with the symbol, a width for each side in the unit of its
shape, at the least its specification allows. It grows and shrinks with the
modules it is stated in; beside four-state bars it is a length the post states
whatever size the bars are printed at, and does not. It is part of the extent
the drawing door reports, so a caller laying symbols out by their extents
cannot crowd one.

The **human-readable text** is a list of pieces, each its characters, whether
it stands above or below the bars or in the clear space beside them, and the
span of the symbol it is set against. EAN-13's thirteen digits are three
pieces: one digit in the left clear space and six under each half. An
Intelligent Mail barcode's text is one, its fields a space apart, starting at
the first bar, as USPS-B-3200 2.4 has it. A symbology that defines no text
returns none. The crate decides what is written and where; the size and the
face are the drawing door's.

### The specifications

| Symbology | Specification | Step |
| --- | --- | --- |
| Code 128 | ISO/IEC 15417 | ED-49.3 |
| GS1-128, and every GS1 element string | GS1 General Specifications | ED-49.3 |
| Code 39 | ISO/IEC 16388 | ED-49.3 |
| Code 93 | AIM BC5, *Uniform Symbology Specification — Code 93* | ED-49.3 |
| EAN-13, EAN-8, UPC-A, UPC-E, add-ons | ISO/IEC 15420 | ED-49.4 |
| ITF-14 | ISO/IEC 16390, GS1 General Specifications | ED-49.4 |
| Intelligent Mail barcode | USPS-B-3200 | ED-49.5a |
| Australia Post customer barcode | *Customer Barcoding Technical Specifications* | ED-49.5a |
| Japan Post customer barcode | 郵便番号・バーコードマニュアル | ED-49.5a |
| RM4SCC, Mailmark | Royal Mail's specifications of each | ED-49.5b |
| KIX | PostNL's KIX specification | ED-49.5b |
| Codabar | AIM BC3, *Uniform Symbology Specification — Codabar*, or EN 798 | ED-49.5b |
| MSI | none is published; the scanner makers' descriptions of it | ED-49.5b |
| QR, Micro QR | ISO/IEC 18004 | ED-49.6, ED-49.7 |
| rMQR | ISO/IEC 23941 | ED-49.7 |
| Data Matrix ECC 200 | ISO/IEC 16022 | ED-49.8 |
| PDF417 | ISO/IEC 15438 | ED-49.9 |
| MicroPDF417 | ISO/IEC 24728 | ED-49.9 |
| Aztec | ISO/IEC 24778 | ED-49.10 |
| MaxiCode | ISO/IEC 16023 | ED-49.11 |
| DataBar family | ISO/IEC 24724 | ED-49.12 |
| Credit transfer code | EPC069-12 | ED-49.13 |
| Swiss QR-bill | SIX's *Swiss Implementation Guidelines for the QR-bill* | ED-49.13 |
| Merchant-presented payment | EMVCo's *QR Code Specification for Payment Systems* | ED-49.13 |

The ISO/IEC and AIM documents are bought, and H-159 is their purchase. The
postal and payment documents and the GS1 General Specifications are published
free, though not every publisher answers an automated request, and H-159 lists
the ones a person has to fetch. A step waits for its own specification and for
no other.

### Reed-Solomon coding

Every two-dimensional symbology, and Australia Post's code among the postal
ones, protects its words with Reed-Solomon check words, and they differ only in
the field the words are elements of, in where the generator polynomial's roots
start and in how a symbol's words are dealt out into blocks. The first two are
this module's (`reed_solomon.rs`) and the third is each symbology's:

| Field | Elements | Built on | First root | Used by |
| --- | ---: | --- | --- | --- |
| GF(16) | 16 | x⁴ + x + 1 | α | Aztec's mode message |
| GF(64) | 64 | x⁶ + x + 1 | α | Aztec of 6-bit words, MaxiCode, Australia Post |
| GF(256) | 256 | x⁸ + x⁴ + x³ + x² + 1 | 1 | QR, Micro QR, rMQR |
| GF(256) | 256 | x⁸ + x⁵ + x³ + x² + 1 | α | Data Matrix, Aztec of 8-bit words |
| GF(1024) | 1024 | x¹⁰ + x³ + 1 | α | Aztec of 10-bit words |
| GF(4096) | 4096 | x¹² + x⁶ + x⁵ + x³ + 1 | α | Aztec of 12-bit words |
| GF(929) | 929 | the integers modulo 929, α = 3 | α | PDF417, MicroPDF417 |

In the fields of 2ᵐ elements a word's bits are the coefficients of a
polynomial over GF(2), addition is exclusive or, multiplication is the
polynomials' product modulo the one in the table, and α is x, the word 2.

A code of *n* check words has the generator polynomial
g(x) = (x − αᵇ)(x − αᵇ⁺¹)…(x − αᵇ⁺ⁿ⁻¹), where αᵇ is the first root. The data
words are the coefficients of a polynomial, the first word its highest power,
and the check words are the ones that make data and check words together a
multiple of g: the remainder of the data times xⁿ, divided by g, each word
negated. Negation is the identity in the fields of 2ᵐ elements and 929 − *w* in
GF(929). They come out highest power first, which is the order every symbology
here writes them in.

A code is no longer than its field has nonzero elements, data and check words
together. A symbology that has more words than that splits them into blocks,
as its specification has it, and a longer block than the field allows is
refused rather than coded wrongly.

The multiplication tables are computed when a code is made, not carried: they
are a few thousand steps, and a build that draws no barcode pays no bytes for
them.

### The postal codes

The three codes whose posts publish them freely are `postal.rs`, each a
sequence of four-state bars.

- **Intelligent Mail barcode** (`intelligent_mail`). A 20-digit tracking code
  and a routing code of 0, 5, 9 or 11 digits become a 102-bit number, an 11-bit
  check sequence and ten 13-bit characters, whose bits are the ascenders and
  descenders of 65 bars (USPS-B-3200 2.2). The two tables from codewords to
  characters are computed by the method of its Table 18 rather than carried,
  and the bar-to-character map of Table 22 is transcribed. The second digit of
  the barcode identifier is at most 4, as 2.1.3 has it. The text is the
  tracking code's fields and the routing code's, a space apart, the mailer
  identifier six digits or nine by its first digit (2.1.3, 2.4.3).
- **Australia Post** (`australia_post`). A format control code, the eight-digit
  sorting code (the delivery point identifier) and, in the two longer formats,
  customer information; then four Reed-Solomon words over GF(64) and the start
  and stop bars: 37, 52 or 67 bars. The format follows from the customer
  information's length unless the caller names it: none is format control code
  11, up to 16 bars is 59 and up to 31 bars is 62. The specification leaves the
  field's coding to the customer, so the caller names it, and nothing is
  guessed from what the information looks like: digits by the N table,
  characters by the C table, or bars of the customer's own. What the
  information leaves empty is filled with trackers. Text is optional there, and
  is the fields and the check words, a space apart.
- **Japan Post** (`japan_post`). The seven-digit postcode and the address
  number, thirteen characters of digits, hyphens and letters, a letter taking
  two; a check character that makes the characters' values sum to a multiple of
  19; and a start and a stop code: 67 bars. A longer address number is cut
  after its thirteenth character, which may be a letter's control code alone,
  and a shorter one filled with the control character CC4, as the manual has
  it. Reading the address number out of an address is the caller's. No text is
  defined.

RM4SCC, KIX and Mailmark join them in ED-49.5b.

### Payment profiles

A payment profile is a function from a payment's fields to the text a QR symbol
holds, with the symbol options the profile fixes. It validates what its
document states of each field — a length, a character set, a check digit, a
field another one requires — and refuses the rest by the field's name.

- **EPC069-12**: the lines of a SEPA credit transfer.
- **Swiss QR-bill**: the lines SIX's guidelines list, in UTF-8, at most 997
  characters; error-correction level M; the symbol drawn 46 mm square whatever
  its version, with the 7 mm cross over its centre (their chapters 4 and 6).
- **EMVCo merchant-presented mode**: tag, length and value, closed by its
  check sequence. National schemes built on it are its merchant account
  information, which a caller gives as fields.

### Drawing

`crates/tinker-pdf/src/barcode.rs` is the facade's door, `tinker_pdf::barcode`:
it re-exports the crate's encoders and types, and draws a `Symbol` on a
`PageBuilder`. The edge is `tinker-pdf → tinker-pdf-barcode` and no other.
`tinker-pdf-cos` learns nothing of symbols; it is handed the operators of a path
as any drawing is.

- `draw` takes the lower left corner of the symbol's extent, clear space and
  text included, and a `SymbolStyle`, whose scale multiplies a post's own
  dimensions for four-state bars and is a module's width in points for rows, a
  matrix and hexagons. `extent` answers how large that is, so a caller lays a
  symbol out, or makes a page its size, before drawing it.
- Each run of dark modules in a row is one rectangle, and each four-state bar
  is one. All of a symbol's rectangles are one path, filled once. Filled one at
  a time, two rectangles that share an edge each leave part of the pixel that
  edge crosses unpainted, and a light seam runs through the symbol. The
  rectangles are written in the shape's own measures under one matrix that
  carries the scale, so each is the number the symbol states.
- The fill is black whatever the page is filling with, or the page's own fill
  colour where the style asks for it, which is how a symbol is printed in a spot
  colour or an ICC one. Nothing is drawn beneath: a page that is not white wants
  a light ground first, and the extent is its rectangle. The page's graphics
  state is left as it was.
- Human-readable text is set in the font resource and at the size the style
  names, each piece from where its span starts, in a line as tall as its size
  beyond the clear space on its side; it is left out where the style names no
  font. A symbol says what it holds without its text, so nothing about the bars
  depends on it.
- A tagged page's structure is the caller's: the door draws inside whatever
  element is open, and the symbol's data is there for its `/Alt`.

`tpdf barcode` writes a page the size of one symbol's extent, with the
symbology, its data, its options and the scale on the command line.

### Reading back

The generator proves nothing by agreeing with itself. The first proof of a
symbol is its specification's worked example. The second is ED-50's decoder,
which reads a rendered page's pixels, knows nothing of the generator's choices
and has the published examples as its own adjudicators; ED-49.15 holds every
generated symbol to it. ED-50.1 adds the decoder's design here, and its error
correction over the fields above joins `reed_solomon.rs`.

## Milestones

| Step | What lands | Exit test |
| --- | --- | --- |
| ED-49.2a | `tinker-pdf-barcode` and its Reed-Solomon coding | `reed_solomon.rs`: `every_field_is_generated_by_its_primitive_element`; `published_generator_polynomials_are_computed` and `published_check_words_are_computed`, against the freely published values of ITU-T J.83 Annex D and the DVB-T generator (GF(256) as QR uses it), IEEE 802.3's RS(528,514) example (GF(1024)), Australia Post's specification (GF(64)), US patent 5,304,786 (GF(929)) and BBC WHP 031 (GF(16)), those whose codes start from another root than the symbology's through `published_examples_from_another_first_root_are_computed`; `a_codeword_is_a_multiple_of_its_generator` in every field; `a_code_longer_than_its_field_is_refused` |
| ED-49.2b | the bought specifications' own polynomials | `reed_solomon.rs` `the_symbologies_printed_polynomials_are_computed`: every generator polynomial ISO/IEC 18004, 16022, 15438, 24778 and 16023 print, coefficient for coefficient |
| ED-49.3 | Code 128 with GS1-128, Code 39, Code 93 | `linear.rs`: `code_128_worked_examples`, `gs1_128_worked_examples`, `code_39_worked_examples`, `code_93_worked_examples`, each the published bars |
| ED-49.4 | EAN-13 and 8, UPC-A and E with their add-ons, ITF-14 | `linear.rs`: `ean_and_upc_worked_examples` and `itf_14_worked_examples`, check digits, guard bars and text spans included; `a_wrong_check_digit_is_refused` |
| ED-49.5a | Intelligent Mail, Australia Post, Japan Post | `postal.rs`: `intelligent_mail_worked_examples`, `australia_post_worked_examples` and `japan_post_worked_examples`, each the published states |
| ED-49.5b | Codabar, MSI, RM4SCC, KIX, Mailmark | `linear.rs` `codabar_worked_examples` and `msi_worked_examples`; `postal.rs` `rm4scc_and_kix_worked_examples` and `mailmark_worked_examples` |
| ED-49.6 | QR | `qr.rs`: `the_worked_example_is_its_published_matrix`, `every_version_and_level_has_its_published_size_and_capacity`, `structured_append_splits_and_marks_its_symbols` |
| ED-49.7 | Micro QR and rMQR | `qr.rs`: `micro_qr_worked_example`, `rmqr_worked_example` |
| ED-49.8 | Data Matrix ECC 200 and its GS1 form | `datamatrix.rs`: `the_worked_example_is_its_published_matrix`, `every_size_has_its_published_capacity` |
| ED-49.9 | PDF417 and MicroPDF417 | `pdf417.rs`: `the_worked_examples_are_their_published_codewords_and_rows` |
| ED-49.10 | Aztec, compact and full-range | `aztec.rs`: `the_worked_example_is_its_published_matrix` |
| ED-49.11 | MaxiCode | `maxicode.rs`: `the_worked_example_is_its_published_grid` |
| ED-49.12 | the DataBar family | `databar.rs`: `every_variants_worked_example_is_its_published_elements` |
| ED-49.13 | the payment profiles | `payment.rs`: `each_profiles_published_payload_is_written`, field for field, and `a_profiles_payload_encodes_as_qr` |
| ED-49.14a | the drawing door, and `tpdf barcode` for the postal codes of ED-49.5a | `barcodes.rs`: `symbols_draw_their_modules`, each drawn symbol's rectangles its modules at the given scale, clear space included; `tpdf`'s own test writes each symbology as the facade draws it |
| ED-49.14b | every other symbology through the door and `tpdf barcode` | the same two tests, over the shapes and the symbologies the steps between have added |
| ED-49.15 | the read-back and the fingerprint | `barcodes.rs`: `every_generated_symbol_reads_back` through ED-50's decoder; `determinism.rs`'s fingerprint of one page of symbols on every target of the roster |
| ED-49.16 | the speed row | `xtask/src/bench.rs`'s `the_committed_baseline_agrees_with_the_tree` holds MS-04's create group's page-of-symbols operation |

## Risks

| Risk | Mitigation |
| --- | --- |
| A symbol reads in this engine's decoder and in no scanner, the two sharing one mistake | The specification's worked example is the first test of each symbology, and ED-50 is held to published examples as well as to generated ones |
| A specification is not to hand when its symbology's turn comes | Each step waits for its own document and no other, H-159 names what is missing, and what a free publication states is landed without waiting |
| A table is transcribed wrongly | Tables a specification defines by a rule are computed by it; a transcribed one is checked by the examples that pass through it and by what it must be — every bit used once, every pattern of the stated width |
| A shorter encoding than a specification's own example | The search breaks ties in the specification's order, and an example that a shorter symbol beats is tested with its own switches given |
| A caller's data changes what the symbol says: an FNC1, a mode switch or a designator smuggled in as text | Control functions are options and typed segments, never read out of the data; the bytes given are the bytes held |
| Four-state bars scaled out of their post's tolerance | At a scale of 1 every dimension is inside its post's range, which a test holds, and the clear space keeps its stated length at every scale; how far a caller may scale the bars is in the post's document |
| The encoders' size in a WebAssembly build | Tables with a rule are computed at run time, and the linker drops an encoder no caller reaches: the JavaScript binding calls none |
