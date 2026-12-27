# Opening documents

`Document::open` takes bytes and gives back a document, or a typed reason why
not — and "why not" is deliberately rare. A damaged file opens anyway wherever
anything can be recovered; what the recovery cost is recorded on the document
itself, as a ladder level and a list of typed, object-addressed warnings, so
"it opened" and "it opened cleanly" stay distinguishable facts (ruling 10,
[rulings](../rulings.md)). Below the facade sits the COS layer: one immutable
buffer, a merged cross-reference table in every flavour the spec defines, and
a lazy `Send + Sync` object store over it.

## What it does

**Format routing.** Bytes that begin with a container signature are not read
as a PDF. A ZIP (`PK\x03\x04` at offset zero) is one signature over several
formats, so it is opened once and asked what it is: an XPS package is
recognised by ECMA-388 E.3's three steps, an EPUB by OCF's
`META-INF/container.xml`, and anything else falls through to the comic-archive
path — each synthesised into a real document with a real catalog and page
tree. **A tar, a 7z and a RAR 5 open too**, through
`tinker-pdf-archive`; a RAR 4 is refused by its own signature, and a RAR 5
entry this build cannot decompress is a placeholder page rather than a refused
archive. The signatures are tested at a
fixed position only, so a PDF carrying `PK\x03\x04` inside a stream is
unaffected. See [cbz](cbz.md), [xps](xps.md) and [epub](epub.md); a
reflowable book additionally takes `OpenOptions`, because its page count is a
function of the page box the caller passes, not a property of the file.

**A build may leave formats out**, each a part of the engine behind a Cargo feature of
its own ([architecture](../architecture.md), *What a build leaves out*). A PDF opens
alike in every build. A file that only a part which is left out would open is refused
by the name of the feature that would open it, `OpenError::NotInThisBuild(BuildFeature)`,
from a buffer and from a source alike; a host's own handler is asked for it first, as for
any file that nothing here opens. What a ZIP is is told before any reader is asked, by the
names in its directory and by its package's relationships, since each reader hands on what
is none of its own: a build without the reader of books never reads a book as the comic of
its pictures (`crates/tinker-pdf/src/gates.rs`,
`a_file_of_a_part_that_is_left_out_is_refused_by_the_name_of_its_feature`).

**A gzip file is what it wraps.** Bytes that begin with RFC 1952's signature and its
one method are read by `tinker_pdf_filters::gzip_decode`, member after member, each
held to its checksum and its size, and what they hold is opened as any other bytes
are, an `.svgz`, a `report.pdf.gz` and a gzip file in a gzip file alike: the document
is the one the inner bytes open as, and `Document::gzip_layers` says how many files it
was taken out of, for a caller that goes on writing to the one it opened. What one open
unwraps is bounded in all, over its members and its wrappings: 512 MiB
(`MAX_GUNZIPPED_BYTES`), and four files one inside the other (`MAX_GZIP_NESTING`). A
damaged wrapping is refused by what is wrong with it, `OpenError::Gzip`, and never
read in part. **Only what lies in it in the clear is read all the same**: a deflater
stores what it cannot make shorter, so a PDF of pictures may be there whole between the
wrapping's own bytes, and the parser reads it as it reads any PDF behind junk, wherever
the wrapping, or what it wraps, does not open
(`a_pdf_stored_in_a_damaged_wrapping_opens_as_the_parser_reads_it`,
`what_lies_in_the_clear_is_read_where_it_is_a_document`). `Document::open_markdown`
reads a gzip file as the Markdown it wraps, and a streamed open reads one whole, since
it says nothing of what it holds before that.

**One-file documents that are not PDFs** open too,
through `tinker_pdf::standalone`: a **standalone SVG**, a **bare image** and a
**loose XHTML file**. The sniff comes after the containers and
before the PDF parser, and a PDF always wins it — anything with `%PDF-` in its
first 4 096 bytes, which is where the COS parser itself looks for a header
(`tinker_pdf_cos::limits::MAX_HEADER_SCAN`), is a PDF, so a polyglot and a PDF
with junk in front stay PDFs wherever the parser would have opened them as one.
(7.5.2 names no window; Acrobat's implementation note says 1 024 bytes, and a
sniff using that window would turn a PDF behind 1 500 bytes of junk that begins
like a JPEG or an SVG into a synthesised placeholder.) Past that, an image is told
by its magic at offset zero (JPEG, PNG, TIFF, JPEG 2000, GIF, WebP, AVIF — the
comic path's own classifier) and a markup
document by its root element once the prolog is walked: byte-order mark, white
space, the XML declaration, processing instructions, comments and a doctype
with its internal subset, all inside the first 4 096 bytes (`SNIFF_WINDOW`),
in UTF-8 or in UTF-16 of either byte order, marked or in XML Appendix F's
unmarked shape, which is what `tinker-pdf-xml` decodes. A root named `svg` is an SVG; one named
`html`, `head`, `body`, `p`, `div`, `table` or another of the fifteen WHATWG
MIME Sniffing §7.1 takes to mean HTML, in any case, or a doctype naming
`html`, is an HTML document. **What says little is asked last**, of bytes in which
the PDF parser has found no object, so that a file which opens as a PDF by the
objects in it, its header damaged or gone, is that PDF whatever it begins with
(`a_pdf_the_parser_opens_without_its_header_stays_that_pdf`): a **bare BMP**,
whose signature is the two letters a text about a car begins with too, and which
is one where an info header follows it — a size of one of the layouts there are, a
width, a height and a depth (`tinker_pdf_filters::is_bmp`); and a markup document
whose **root stands past those 4 096 bytes**, behind a licence, a list of entities or
a page of blank lines. Its prolog is walked on for 1 MiB (`MAX_PROLOG_BYTES`), and it
is the document it is with a short one
(`a_root_past_the_window_opens_as_it_does_inside_it`). A root is never searched for:
anything that is no prolog ends the walk, because a sniff that scans is one that
finds `<svg` inside a PDF's stream. **Each is built by the code that builds
the larger document it would be one part of**: an SVG is a book of one
pre-paginated chapter — one page, the size its root states, the caller's
`OpenOptions::page` as the viewport a root with no size fills, and read a
second time, as a book's is, where a bounding-box effect on its text needs the
box its faces give the runs (`a_bounding_box_gradient_on_svg_text_spans_the_text_it_paints`); an XHTML file is
a book of one reflowable chapter at the caller's box with the book's 36-point
margin, its `<title>` the document's `/Title` — read as XML first, so that a
well-formed XHTML file is exactly an EPUB's chapter, and **when it is not XML,
read again by HTML's own parser** (below); a bare image is the comic of
its one picture, paged by the comic path's own body with no archive around it,
one pixel to one point and the way up its Exif or its tags say
([cbz](cbz.md)) — a GIF, a WebP and a BMP drawn, a multi-page TIFF one page per
directory. `tests/standalone.rs` holds that as equalities — the same XHTML
bytes render to the same pixels alone and as an EPUB's one chapter, and a bare
PNG, JPEG, TIFF, GIF, WebP and three-page TIFF to the same pages, pixels and
warnings as a one-entry CBZ. An animated GIF or WebP is more than that: it has a
page for each of its frames, of which the comic's page is the first.
Nothing on these paths refuses a document the sniff recognised: an SVG the
reader will not take and an undecodable picture are each a page saying so in
the report (ruling 2).

**Tag soup is a document.** HTML that is not XML — a `<p>` or `<li>` left
open, an unquoted attribute, a `&nbsp` without its semicolon, formatting
misnested across a block, a cell with no row — is read by
`tinker_pdf_xml::html`, a hand-written WHATWG HTML parser: §13.2.5's
tokenizer, every state, and §13.2.6's tree builder, every insertion mode the
standard still has, the adoption agency, foster parenting, foreign content
and `<template>`, with HTML's 2 231 named character references. It reads
every input to its end, as a browser does, and the tree it builds is the
one the EPUB reader lays out (`epub::xhtml::read_markup_or_html`), with
`ArchiveWarning::Markup(MarkupDefect::NotXml)` in the report. Bytes HTML's
parser decodes are decoded as §13.2.3 says — a byte order mark; then the
prescan of the first kilobyte: UTF-16's `<?x` with no mark, a `<meta charset>`
naming an encoding, and, when the prescan runs out of bytes without one, the
encoding an `<?xml … ?>` at the start declares; then UTF-8 if the bytes are
UTF-8, then windows-1252 — and a `<meta>` the tree builder meets in `<head>`
naming another encoding while that one is tentative changes it, and the bytes
are read again (§13.2.3.4), which is how a `<meta>` past the first kilobyte
is read. The encodings decoded are UTF-8, UTF-16 and the Encoding Standard's
twenty-eight single-byte encodings; a multi-byte one named in a `<meta>` or a
declaration is `MarkupDefect::EncodingNotDecoded`, over the guess. html5lib's
encoding tests, vendored beside its trees, hold it. **An XHTML
file whose XML declaration names a single-byte encoding is read in it** — as
XML when it is well-formed, as an FB2 is — and one that gives another of the
standard's labels for UTF-8 or UTF-16, such as `unicode-1-1-utf-8` or XML's
own `ISO-10646-UCS-2`, is XML as `utf-8` is. **And a file is read in one
encoding whether or not it is well-formed**: one the XML reader decoded — by
its byte order mark, its UTF-16 shape (marked or not), the encoding its
declaration names, or as UTF-8 — and then refused goes to HTML's parser as
those characters, with `MarkupDefect::Undecodable` for a byte a
single-byte table leaves unmapped, and `MarkupDefect::EncodingNotDecoded` when
the declaration it refused names an encoding this build does not decode —
Shift_JIS over bytes that are ASCII or UTF-8, or behind a byte order mark;
only bytes the XML reader could not decode at all (malformed bytes, a
multi-byte encoding's among them, a character XML does not admit, such as a
form feed) are decoded by §13.2.3 as above, whose prescan reads the same
declaration. A well-formed file declaring Shift_JIS is therefore the guess
with `EncodingNotDecoded` whatever its bytes are, as a
`<meta charset=shift_jis>` is
(`a_loose_file_xml_cannot_read_is_read_in_the_encoding_it_names`).
Scripting is disabled, always — nothing
here runs a script — so a `<noscript>`'s content is markup and is drawn. **What a
parser does to a page by itself is done**: a `<selectedcontent>` in a customizable
`<select>` holds the copy of the selected option that it has once the page is parsed
(HTML §4.10.7, §4.10.10, §4.10.17) — the last that says it is selected, or, in a
select of one row, the first that is not disabled, wherever the parser puts them, and
all of the options where the select takes more than one. What is drawn of a select is
the option it selects, whatever button it has
(`a_select_with_a_button_shows_the_option_it_selects`). It is
held to html5lib's own suite, vendored: every tree-construction test that runs
with scripting disabled builds exactly the suite's tree but those named with
their reasons, and every tokenizer run a Rust string can express emits exactly
the suite's tokens. An element the adoption agency nests past the XML reader's
depth cap keeps its text in the deepest element the cap allows
(`MarkupDefect::TooDeep`), because every reader after this one was written
against that cap. `html::parse_counted`, `parse_fragment_counted` and
`parse_bytes_counted` return the tree the uncounted doors build and the steps
the tree builder took ([resource exhaustion](../design/resource-exhaustion.md),
"The counters"), an always-on count in its own state: each child looked at in
search of a reference node; each attribute Noah's Ark compares, a lookup
examines or a merge checks; each element of the stack of open elements a scope
check, the reset of the insertion mode, an end tag's search or the adoption
agency's search for its furthest block examines; each entry of the list of
active formatting elements Noah's Ark examines, the reconstruction rewinds
over or reopens, a marker's clearing pops or the adoption agency searches; and
each iteration of the adoption agency's inner loop — both readings' steps when
§13.2.3.4 parses the bytes again. What a file names outside itself is asked of
its host ("What a document names outside itself", below); with none, a
stylesheet, a picture or a face it names is **missing and named**
(`StylesheetUnresolved`, which counts the `@import`s of its sheets too,
`ImageNotDrawn`, `SvgImageUnresolved`, `BackgroundImageNotDrawn`, `FontFace`, and
an SVG `<style>` element's `@import` as `Svg { warning: ImportUnresolved }`);
RFC 2397's `data:` URL carries its own bytes and resolves. A streamed open of one is whole-file, and
its wider sniff is read only when the first kilobyte holds no PDF header, so
a streamed PDF whose header is in that kilobyte costs no extra read; one with
more junk in front costs one read of the 4 096-byte head the
parser searches anyway. A file whose first 4 096 bytes hold no header and begin as
a BMP does, or are a prolog that has not ended, is fetched whole as well, and
opened as the same bytes in a buffer are.

**An FB2 opens like a loose XHTML file** — a root named `FictionBook`,
and the `.fb2.zip` it is usually shipped as, a ZIP of one file whose bytes
sniff as FB2. `tinker_pdf::fb2` translates FictionBook 2.1 into an XHTML
document: sections, titles, epigraphs, poems, cites, subtitles and tables
become `<div>`s and `<p>`s carrying the FB2 name as a class, which
`fb2::STYLESHEET` — a reading system's sheet for a format with no presentation
of its own — sets ahead of the book's own `<stylesheet>`; the inline elements
become HTML's; a note reference is a link that lands on the note's page;
`<book-title>` and the first `<author>` are `/Title` and `/Author`, the cover
is the first page's picture, and the rest of the `<description>` is metadata
and not text. Pictures are `<img src="#id">`, answered from the book's own
`<binary>` elements through the `epub::read::Resources` seam, and one named any
other way is asked of the host. **An FB2 in an
8-bit encoding is read in it**: a declaration naming one of the WHATWG
Encoding Standard's twenty-eight single-byte encodings — `windows-1251` and
`koi8-r`, which a great many real books are, and their siblings, by any of
the standard's labels that is an XML 1.0 `EncName` (` koi8-r`, with white
space in it, and `866` are not, and are refused as a malformed declaration)
— is decoded by that encoding's index, vendored from `whatwg/encoding` and
compiled into `tinker-pdf-xml`
(`Source::with_declared_encoding`, `tinker_pdf_xml::encoding`). A byte the
index leaves unmapped is U+FFFD and counted
(`TranslationDefect::UnmappedByte`). By the standard's own table
`iso-8859-1`, `latin1` and `us-ascii` name windows-1252, which is what such a
book means by its curly quotes.

**Markdown opens by name, not by sniff.** `Document::open_markdown(bytes,
&OpenOptions)` reads the bytes as UTF-8 (each malformed sequence U+FFFD,
counted), translates them with `tinker_pdf::markdown` — a hand-written
CommonMark 0.31.2 reader held to the specification's own examples — into an
XHTML document, and lays that out as a loose
XHTML file is, its first heading as `/Title`. It is a separate entry point
because Markdown has no signature: a sniff that called text Markdown would turn
every file that is not a PDF into a document of its own bytes, where `open`
answers `NotAPdf` and `tinker_parity.rs` holds it to that. Raw HTML is set as
the text it is (`TranslationDefect::RawHtmlAsText`), because a tag that is not
well-formed XML would stop the reader and lose the rest of the document. **A
`<math>` element is a formula**: it is taken whole, from its start tag to its end
tag, read by the HTML parser and laid out as the same element in a book is
([design/mathml.md](../design/mathml.md), *Markdown*).

**Plain text opens by name too.** `Document::open_text(bytes, &OpenOptions)` sets a
file of letters as a line printer does, by a tree of blocks that the path of a loose
XHTML file lays out (`tinker_pdf::plain_text`). **Its encoding is what it says, or what
its bytes are**: that of its byte-order mark, UTF-8, UTF-16 or UTF-32; UTF-8 where the
bytes are that, or where more of their longer sequences are whole than broken, each
broken one U+FFFD (`TranslationDefect::MalformedText`); and else windows-1252, which
has a character for every byte and is a guess (`EncodingGuessed`). **A line is a line
and a form feed ends its page.** A line ends with a line feed, a carriage return or
both, with a vertical tab, U+0085, U+2028 or U+2029, and the last one with the file; a
file of nothing but form feeds is as many blank pages, and blank lines at the foot of a
page take no room, so that a file padded to its printer's paper has no blank page after
each. A tab goes on to the next eighth column. What follows a backspace is struck over
what is there, which is how a printer underlines and emboldens, and the letter stays
once. A NUL, every other control character, a terminal's control sequence and a code
point that is no character are left out and counted (`ControlDropped`).

**Each character stands in a cell**, three fifths of an em wide and 1.2 em high: Courier,
and one that Courier lacks in the first face that has it, as wide as it is there. What
boxes and blocks are drawn with, U+2500 to U+259F, is drawn by a face made to the cell
([fonts](fonts.md), "A face of the box characters"), so that a frame is one line from
corner to corner in a build that carries faces and in one that carries none. The text is
of the size asked for, or as much smaller, to half of it, as has more of its lines keep
to one line and more of its pages to one page, where it was written to those of a
printer: up to eighty columns, up to 66 lines. **A line longer than the page goes on
below it**, broken at a space, and inside a word that is longer than a line; nothing is
cut, and nothing stands past the margin (`a_long_line_goes_on_below`). `open` itself
answers `NotAPdf` for a text. The host is asked for nothing.

**A mail opens by name, and its files are the document's.** `Document::open_mail(bytes,
&OpenOptions)` reads an Internet Message (RFC 5322, an `.eml` file) with the parts that
MIME gives it (RFC 2045, RFC 2046) and prints it as a mail program does
(`tinker_pdf::mail`). **A message begins a page**, with who wrote it, to whom, when and
of what, and the names of its files, their encoded words decoded (RFC 2047); and so does
a message that is in it. Below stands its body: a text as `open_text` sets one, or in
paragraphs that go over the page where it says that its lines are the reader's (RFC
3676), with a bar beside what is quoted; markup as a loose HTML file is laid out; a
picture that is there to be seen. Of alternatives the last that can be shown is, and one
that cannot, an entry for a calendar, is a file. **Each document of markup keeps its own
sheet and pages**: what stands around it in the message is put into its `<body>`, set by
rules that its sheet does not reach (`a_sheet_sets_only_its_own_markup`), and a second
one begins a page. All of them are the chapters of one book, laid out out of one budget.

**Nothing of a mail is fetched.** A `cid:` in its markup is given the part of the message
that it names (RFC 2392), and every other address is missing and named so, as it is for a
document with no host. The host is not asked either: a picture on a server is how whoever
sent a message is told that it was read (`nothing_is_fetched`).

**Every part that is a file is an attachment of the document** (ISO 32000-2 7.11.4), what
`Document::attachments` lists: its bytes as they were before they were written in base64
or quoted-printable, its media type, what it is described as, and when it was made and
changed. A picture that the markup shows is none, unless the message says that it is
attached. **A file's name is a name and no path**: the last of the names that its message
calls it by, in one piece or in many and in whichever encoding (RFC 2231), without
characters that steer a machine or have what follows them read backwards; two files of a
name are filed as `a.txt` and `a (2).txt`, each with its own name to be saved by
(`an_attachment_has_a_name_and_no_path`). `/Title` is the subject and `/Author` whoever
the message is from. **What is out of order is read as far as it can be**: a boundary that
is not said is told from the lines, a header without a body or a body without its header's
end is one, a text in no named encoding is read as a plain text is, and one in a
multi-byte encoding by the decoder that there is for it. Only bytes that begin with no
field are refused, as no mail.

**What an OFD package holds.** An OFD document, GB/T 33190's, is XML files in a ZIP, and
`tinker_pdf::ofd` reads what is in one; none opens as a `Document`. `OfdPackage::read`
reads the entry file, `OFD.xml`: the version and the subset that the package says it is
of, and of each document in it what it is, its title, its author, its keywords, and where
its root is. `document` reads such a root, with the areas of its pages, its templates, its
pages and the files of its resources; `page` a page or a template, which are of one
structure, with its layers and on each the objects, by what each is, where it is and which
font, picture or unit it asks for; `resources` a file of those, of colour spaces, drawing
parameters, fonts, pictures, sounds, films and composite units; and `file` any other as
its bytes. A file is read where it is asked for, so that one that is damaged is refused by
itself (`what_cannot_be_read_says_why`). `area` is how large a page is, by what it states
itself, or its template, or its document. **A location is followed from the file that it
is written in**, and every path that is handed over is one of the package's own, none of
which leads out of it (`a_location_leads_from_where_its_file_is`). What is inside an
object, its text, its path and its colours, is in the element that comes with it.

**It is read by a draft, and what that does not define is said.** The reader is written
from the draft for approval of GB/T 33190, of January 2012, whose annex B is its schemas
(`crates/tinker-pdf/src/ofd/shapes.rs`), and not from the text that was issued in 2016.
Elements are known by their local names, in the draft's namespace,
`http://www.ofdspec.org`, or in one below it. An element that the schemas have none of
where it stands is kept whole in `unknown`, with its place, by the names of the elements
from the root on, and nothing is made of it. It is an `OfdWarning` with that place, and so
is an attribute that they have none of, a value that they do not list or that is not of
its type, what they require and is missing, a second element where they have one, and an
identifier that another resource of the file has
(`what_the_draft_does_not_define_is_kept_and_said`, `what_is_missing_or_malformed_is_said`).

**A format of the host's opens too.** `OpenOptions::handlers` (`with_handler`) is a
list of `DocumentHandler`s, each the reader of a format that this engine has none for:
it is asked whether a file may be its own by the first 4 096 bytes, and then, with all
of them, for the document it is, as a PDF that a `DocumentBuilder` or a converter of the
host's made, or for nothing. **It is asked last**, for a file that would be refused —
bytes no signature tells and no object is found in, and a container the engine knows and
cannot open, a RAR 4 or a ZIP with no picture in it, as an office document is — so a
handler takes nothing away from a reader that is there, and every PDF stays one, however
damaged (`a_handler_is_asked_last_and_for_nothing_that_opens`). The first that makes a
document has made this one, and `Document::handled_by` says which it was; where none
does, the refusal is what it was without them. What a gzip file wraps is offered before
the file that wraps it. What a handler makes is opened as a PDF is, by the same options,
so everything that reads, draws, edits and saves a document takes it, and as nothing
else: an answer that is no PDF is refused (`an_answer_that_is_no_pdf_is_refused`). A
streamed open fetches a file whole for a handler that knows its beginning, and for no
other. What a handler spends on an untrusted file is its own to bound.

**What a document names outside itself is asked of its host.** The engine
performs no I/O. A `ResourceProvider` in `OpenOptions::resources`
(`with_resources`) is asked for the style sheets, `@import`s, pictures and
faces a loose HTML, SVG, Markdown or FB2 file names, and for an EPUB's remote
ones ([epub](epub.md)), and answers each with its bytes or with nothing. What a
resource names itself is asked for from where that resource is. A file the
host answers for whole draws as the same file with everything written into it,
pixel for pixel; with no host nothing is asked, each reference is missing and
named, and a host that answers nothing changes no byte of that document
(`resource_provider.rs`). `HostResources` is the same provider for a creation
call ([creation](creation.md)), and for a form that an FDF file is put into, whose
pages may lie in other files ([forms](forms.md), "A page of another file"). A PDF's
own streams that lie in other files are asked for when the document is saved, by
the same names ([writing](writing.md), "Streams in other files").

*What it is asked for.* A reference is text an untrusted document wrote, and the
host never sees it as it was written. It comes to a `ResourceName`, and every
spelling of one resource to the same one:

- **`Beside`, a path below the root the host serves.** The query and the
  fragment are dropped, a `\` is the `/` a browser reads it as, a doubled `/`
  is one, dot segments are removed (RFC 3986 5.2.4) and each name is
  percent-decoded as UTF-8. What is left holds no `..`, begins with no `/` and
  has no character OCF 4.2.3 keeps out of a file's name, a `:` among them, so a
  host may join it to a folder. A reference that climbs above the root is never
  asked for, and nor is one from the root (`/style.css`) where nothing says
  where the document lies below it.
- **`Url`, an absolute URL in its normal form** (RFC 3986 5.2 and 6.2): the
  scheme and the host in lower case, no port that is the scheme's own, no dot
  segments, an escape of an unreserved character undone and every other in
  upper case, what no URL may hold written as escapes (RFC 3987 3.1), no
  fragment. One that carries a user name is never asked for, since it reads as
  one host's and is another's. `data:` carries its own bytes, and `javascript:`
  is a script and no resource.

Names are not folded and not normalised as Unicode text: which file a name
matches is the host's file system's to say, and whether one may be read for
this document is the host's to decide. `OpenOptions::address` (`with_address`)
says where the document lies, as a path below the host's root or as an absolute
URL; one that is neither is `UnusableOption(Address)`, and the document is read
as lying at the root. A loose HTML file's first `<base href>` moves what its own
references resolve against (HTML 4.2.3), a sheet's being the sheet's, and moves
no link.

*What it costs.* **No name is asked for twice in one open**, answered or not:
an SVG read a second time to measure its text asks for nothing, and nor does a
book from a source of which a page was made before all of it. The bounds are
the numbers a container's entries are held to:

| Bound | Of |
| --- | --- |
| `MAX_ZIP_ENTRIES`, 16 384 | names one document asks for |
| `MAX_ZIP_ENTRY_BYTES`, 128 MiB | the bytes taken of one resource |
| `MAX_ZIP_INFLATED`, 1 GiB | the bytes taken of them all |
| `MAX_OCF_PATH_LEN`, 65 535 | the length of a reference, and of its name |
| `MAX_ZIP_NAME_LEN`, 1 024 | the length of what a reference is resolved from, up to its last `/`, so that a short document cannot make many long names |

What is past one of the first three is not taken and is named,
`HostResourceRefused { name, refusal }`; a reference past one of the last two
names nothing. `ArchiveReport::host_tally` counts the names answered, not
answered and refused.

**COS parsing.** A hand-written lexer covers the full token grammar of 7.2
and every object form of 7.3: literal strings with all escapes and octal
(7.3.4.2), hex strings (7.3.4.3), names with `#xx` escapes (7.3.5), numbers
with the wild's malformations tolerated and warned (7.3.3 — clamped
overflows, doubled signs, exponent notation; a decimal is an overflow only
where rounding takes it to infinity, so one within rounding of `f64::MAX`,
its own 309 digits among them, reads as it), arrays and dictionaries (7.3.6,
7.3.7), streams (7.3.8) and indirect references (7.3.10). The lexer never
fails; every leniency emits a `WarningKind` variant instead of a log line, so
a file that parses with an empty sink is a file that obeyed 7.2 and 7.3.

**A value is read wherever it stands.** Any value may be an object of its own,
named by a reference (7.3.10), down to one item of an array, and a reader takes
it as if it were written in its place: `Resolve::resolve_key` gives what a
dictionary has under a key and `Resolve::resolve` what an item of an array is,
each at the end of its chain of references. An edit writes such a value where
its chain ends (`Resolve::object_behind`), so that whatever else names it has it
too. Only what the standard has written where it is used is read there and
nowhere else: the trailer and the entries of a cross-reference stream (7.5.5,
7.5.8.2), which are read before any reference can be, the extensions a catalog
declares (7.12.1) and the operands of a content stream.

**Cross-references, every flavour.** Classic tables (7.5.4) with 19- and
21-byte entries resynchronised on the entry grammar; cross-reference streams
(7.5.8) with `/W`, `/Index` defaulting to `[0 /Size]`, and unknown entry
types read as references to null (7.5.8.3); hybrid files via `/XRefStm`
(7.5.8.4); `/Prev` chains with a visited-offset set and a depth cap; and
incremental updates (7.5.6) recorded per revision — each `Revision` carries
the byte range a signature covers and the offset its own `startxref` names
(7.5.5 Table 15). The merged table is built newest-revision-first with
first-writer-wins, dense to a documented cap and spilling to a map above it,
because `/Size` is a claim, not a fact. Objects inside object streams (7.5.7)
are decompressed once and cached; 7.5.7's two rules — generation 0, never
itself a stream — are enforced rather than assumed. What an object stream is read
by, its filters among it, is read in the load that asks for the stream: where the
stream holds that itself, the reference is a cycle and reads as null.

**Revisions.** A file saved incrementally keeps all it was: each save appends
the objects it changed, a section placing them and an `%%EOF` (7.5.6).
`CosDocument::revision_count` says how many revisions a file holds, 1 being the
file as it was first written and the count the file as it is;
`CosDocument::revisions` lists the same ones from the newest. An update begins
where what it updates ends, so sections that do not stand so are one revision:
a linearized file's two, the front one of which ends nothing though it may have
an `%%EOF` of its own (F.3.4), and a hybrid table's stream is its table's
(`sections_written_together_are_one_revision`,
`a_signature_over_the_front_of_a_two_section_file_covers_no_revision`).
`CosDocument::revision_range(n)` is the bytes revision n added, exactly those
its save wrote (`revisions_are_counted_with_their_ranges`): from where the
revision before it ends to the end of the line its `%%EOF` is on, where a
`Revision`'s own range ends at the marker, which is as far as a signature may
reach. What follows the last revision's line is no revision's, and the line
feed an update gives a file that ends without one counts to the line it ends
(`a_revision_ends_with_its_last_line`). A chain that breaks ends the count
there, with the warning for what broke it, and a file no section of which reads
is one revision to its last byte (`a_chain_that_breaks_ends_the_count`).

*A revision as a file, and as a document.* `revision_bytes(n)` is the file as
revision n left it, the file's own bytes up to that revision's end, and
`at_revision(n)` the document those bytes open as
(`revision_n_is_its_prefix`). `Document` has these calls too, and its
`at_revision` keeps the document's provider, metric matching, cache budget and
conversion report (`a_document_at_a_revision_reads_as_that_save_did`). A
revision that states the encryption and the first identifier the document does
is unlocked as far as the document is, and any other waits for its password
(`a_revision_is_as_unlocked_as_the_document`). A streamed document's revision is
streamed, from no byte past its end
(`a_revision_of_a_streamed_document_is_streamed`), while its bytes, being the
document's own, fetch the document whole; a document reopened over updates
shares the segments a revision is made of
(`opening_over_two_segments_copies_neither`); and one opened from a buffer opens
a revision over a copy of its bytes. `roll_back(n)` is an editor over the same
document, whose save undoes every later revision ([editing](editing.md)).

*What changed between two.* `revision_changes(from, to)` lists the objects one
revision has and the other has not, and those whose values are not the same in
both, with each place they part
(`the_value_diff_lists_exactly_the_changed_objects`). Values are compared by
what they mean, as [editing](editing.md)'s comparison does: an object a save
wrote again as it was, in another order, spelling or filter or under another
initialisation vector, is not listed. An object is its number, so what becomes
of one is its own change and not one of everything that refers to it; a
reference that moved to another number is followed, and changes nothing where
what it names now says the same (`a_diff_of_any_graph_is_what_the_rule_says`). A
stream is what is read of it, so one no save touched changes with the object
that says how long it is or how it is stored
(`a_stream_changes_with_what_its_dictionary_refers_to`). The cross-reference
and object streams a save keeps its objects in are listed apart
(`the_streams_a_save_stores_objects_in_are_told_apart`), and the trailers are
compared but for what each save states there of itself, its size and
identifiers among it
(`the_trailers_are_compared_without_what_a_save_says_of_itself`).

An object that parts in more than 64 places is told of 64
(`an_object_that_parts_everywhere_is_told_of_so_many_places`). Every object of
both revisions is read once, and the data of a stream that lies where it lay
not at all; following references that moved, which a hostile file can make as
many as one revision's objects times the other's, and telling of differences
stop together at `limits::MAX_MOVED_COMPARED` beside four times the file, after
which a reference that moved counts as a change, an object is told to have
changed and not where, and `RevisionChanges::exact` is false
(`what_moved_references_cost_is_bounded`). A locked document is refused, since
its strings and streams cannot be compared
(`a_locked_document_is_not_compared`), and a streamed one is fetched whole
first, a miss being a refusal and never a change
(`a_streamed_document_is_compared_whole_or_not_at_all`).

**The leniency ladder.** No offset is trusted: every table entry is validated
against its `N G obj` header when the document opens, eagerly, so the ladder
is decided by the bytes alone rather than by a caller's access order. The
header may stand any distance behind where its entry leads, with white space
and comments before it (7.2.3), and any number of entries may lead into the
same: what one look goes over is remembered for the others
(`crates/tinker-pdf-cos/src/headers.rs`), so all of them together are linear in
the file, whatever it leads its entries into
(`entries_that_lead_into_one_run_cost_work_linear_in_the_file`).
Level 1 (`LadderLevel::Trust`) uses the tables as written. Level 2
(`Patch`) repairs a lying entry from the repair scanner — one forward pass
matching `digits ws digits ws obj` at token boundaries, skipping stream
bodies so `N G obj` sequences inside stream data never poison the index, and
going on behind a stream that has lost its `endstream` where its object ends —
and keeps the rest of the table. The pass is linear in the file: each
keyword it looks for (`obj`, `trailer`) remembers its next hit
and is searched for again only once the pass has moved past it, so a file
with no `trailer` after its objects, as one whose cross-reference sections
are streams has none, is looked through once rather than once an object.
Level 3 (`Rescan`) discards the tables
entirely: no usable `startxref`, an unlocatable `/Root`, or four-plus
validation failures that are also a majority. The scan index becomes truth, the
definition of an object that is last in the file being the one that counts, in an
object stream or out of one, as it is the newest in a file that was saved again
(7.5.6; `a_rescan_reads_the_newest_definition_of_an_object`),
and a trailer is synthesised if the file's own is gone: the catalog is the one the scan
found, and the information dictionary what looks like one and is no entry of an outline
(`a_rescan_takes_no_entry_of_an_outline_for_what_the_document_says_of_itself`). The
ladder is
deterministic — same bytes, same path, same warnings ([determinism](determinism.md)).
`Document::repaired()` takes the last rung whatever the tables say, and
`OpenOptions::refuse_repair` refuses a file that needs any ([editing](editing.md),
*Repaired before it is edited*).

**Three stream tiers.** `stream_raw_encrypted` is forensic — the exact bytes
the file holds, for signature checking and byte-identical revision copies.
`stream_raw` is extraction — decrypted, undecoded, so a JPEG extracted is the
JPEG embedded. `stream_decoded` is what an interpreter eats, and it is the
only tier with a decode ceiling. `/Length` policy (7.3.8.2): trust the number
when `endstream` sits where it points; otherwise the data end at the stream's
own `endstream`, whatever they look like, and the warning carries both lengths.

The first `endstream` behind the data is the stream's own, unless another
stream begins before it: a dictionary and the word `stream`, with an `endobj`
or the header of an object between the data and those. Then it is that one's,
and this stream has lost its own. It ends where its object does, at the
`endobj` or where the next object begins, whichever is first, with
`StreamEndstreamMissing`; and at the length it states, where nothing but white
space stands between that and the end of its object, for that says whether the
last end of line is data. A file that a stream holds as it is, a PDF or a
form's data (`%PDF-`, `%FDF-`), has streams of its own, and the first
`endstream` that none of those has is the stream's. Other data end before the
first object in them if a stream's object stands in them: nothing in the bytes
tells them from those of a stream that has lost its `endstream`.

All of this is told by the bytes of the file, so a stream ends in the same
place in a buffer, in segments, from a source, in a document that was
reopened, after a repair and for the strict validator
(`crates/tinker-pdf-cos/tests/stream_ends.rs`). From a source as many bytes
are read as it takes to tell. Any number of streams may have lost their
`endstream`, and the next word that tells may be as far off as the end of the
file. So what is looked through for the end of one is remembered for the
others (`crates/tinker-pdf-cos/src/ends.rs`), and all the streams of a file
have it looked through once, in whatever order they are read
(`streams_that_lost_their_end_cost_work_linear_in_the_file`).

**The lazy store.** Objects load on first read and are shared as `Arc<Object>`
— one parse, any number of concurrent readers, no copy on read. Publication is
a compare-and-swap, not a lock around the parse, so mutually referencing
objects loaded from two threads cannot deadlock because nobody waits. Cycles —
a `/Length` pointing into its own stream — read as null with a warning rather
than hanging. A string whose end never comes is what is left of the file, with
`WarningKind::UnterminatedString`, for whoever reads the object that has it,
and for no other: what stands behind an object is looked at only as far as it
takes to see that it is neither `endobj` nor `stream`
(`what_stands_behind_an_object_is_left_as_it_is`). Since any number of objects
may have one, the store keeps objects read from no more than eight times the
bytes there are to read, letting go of the longest first, and a later read
parses such a one again. No file whose objects lie apart comes to that. The
same code runs single-threaded on `wasm32-unknown-unknown`, which is why the
input is bytes rather than a path: that target has no filesystem
([architecture](../architecture.md)).

**Opening from a source rather than a buffer.** `Document::open_streaming`
takes a `ByteSource` — length plus ranged reads, synchronous, with a typed
miss — and reads what it needs. The engine performs no transport: `SliceSource`
wraps bytes already in hand, and a host that fetches over HTTP range requests
or a memory map implements the trait itself, exactly as it supplies fonts.
Discovery is windowed: a head window for 7.5.2's header scan, the two
`startxref` probes, then each cross-reference section as its own window. The
same engine and the same answers — `streaming_determinism.rs` renders every
fixture from a buffer, from a slice source and from one that answers a single
byte at a time, and compares the pixels and the warnings.

A range the source has not got yet is a miss (`SourceMiss`). An open that cannot
do without it is refused with its name (`OpenError::SourceUnavailable`); after
the open, the call that needed it reads what is there as absent, and **nothing
of that is remembered**: no value, table or cache entry made without the range is
kept and no warning is given for want of it, so the next call asks the source
again and answers as over the whole file. What a call has handed back holds what
it read: a page that was looked up while some of it was missing is looked up
again. What is copied out of such a document, and what is edited in it, is under
[editing](editing.md), *A document that has not all come*.

**A book, a fixed document or a comic from a source.** Of an EPUB, an XPS or a CBZ
that `Document::open_streaming` opens, the ZIP's directory is read, from the end of the
file, and what is in it as it is asked for. `Document::page` draws a page of what that is
made of: a fixed page of an XPS with its pictures and faces, an entry of a comic, or a
page of the first chapter of a book with its style sheets, pictures and faces. Whatever is
asked of the document as a whole, its later chapters' pages, its outline, its text, a save,
makes the PDF of all of its pages, the one that the same bytes in a buffer become, and
fetches what they show and nothing else: a book's narration never.
`Document::page_count` says how many pages a comic or a fixed document has without that,
and of a book with it. A page is there once all that it is made of has come, and until
then `Document::page` finds none and asks the source again the next time. A tar, a 7z, a
RAR and a ZIP without its directory are fetched whole, and `Document::whole_file_fetched`
says so. See [design/streaming-open.md](../design/streaming-open.md), *A container by
ranges* (`container_streaming.rs`).

**Where a streamed open and a buffered one differ.** A document from a source is the one
that its bytes in a buffer open as, but for this:

- **A linearized PDF** opens from its head, and its pages are read by their own
  dictionaries and the hint tables, where a buffered open walks the page tree. What it had
  to repair, `ladder_level()`, is what the bytes read so far say, until
  `complete_validation()` asks the rest; `CosDocument::answers_as_buffered()` says of any
  PDF whether the two are alike.
- **A container whose pages are too much together** is refused by a buffered open as
  `ArchiveRefusal::TooLarge`. From a source it is refused alike for what its directory
  and what is read at the open state: more entries or parts than a package may have, more
  pages than a document, pictures that go into the document as they are and are longer
  together than it may be (`a_directory_that_passes_a_total_is_refused_at_the_open`). What
  only the pages themselves say, the pages of a picture file, the length of what is coded
  anew, the glyphs and paths of a fixed document, is known when they have been read. Such a
  container opens, each page that can be had by itself is there, of a book those of its
  first chapter, and the report has `ArchiveWarning::PagesApart` with the total that they
  pass (`a_comic_that_passes_a_total_has_its_pages_one_at_a_time`), and nothing of what one
  of them lacks. There is no document of them all: `Document::cos` is one that never comes.
- **A page by itself has its container's bounds to itself**, until all of its pages are in
  one document. What the pages before it leave no room for, a page of a fixed document has;
  in a comic it is what it is after those before it, by the lengths that the directory
  states (`an_entry_by_itself_is_what_it_is_after_those_before_it`). A font is embedded
  for the glyphs of that page, so that the tag of its subset is another.
- **A face that only a later chapter of a book declares**, in a `data:` URL or over a font
  file that the first chapter names as well, sets nothing on the first chapter's pages
  until all of the book has been read. Where the manifest has a font that the first
  chapter does not name and may be set in, all of the book is read before its first page
  is drawn (`a_first_page_waits_for_the_faces_of_the_book`).

**Opening over an original and its update.** `CosDocument::open_appended`
opens a document whose bytes are an original and the incremental section
appended to it — `DocumentEditor::save_update` writes one — without joining
them: the document `CosDocument::open` gives the joined bytes, fact for fact.
Both are in hand, so it opens as a buffer opens: the chain walked, every entry
probed against its header and the ladder decided at open, nothing fetched and
nothing declared. A read inside either is that one's bytes, borrowed whole as
a buffer is; only a read across the seam is copied, and only its own range;
and the operations that need every byte as one slice — `bytes()`, a
signature's byte range, `stream_raw_encrypted`, the repair scanner — join the
two once and keep the join.

**Reopening over the update.** `CosDocument::reopen(base, update)` opens a
document already open, `base`, with an update section written after it, and
reads only the section: its `startxref`, its one cross-reference section and
trailer, and the header of each object the section places. Every number the
section leaves alone is the base's — its entry, its parsed object, its
decoded object stream and its security — read through the base, which parses
it once into its own store. A number the section defines is parsed afresh
from the section, and so is an object whose parse in the base read a number
the section redefines: a stream's indirect `/Length`, along its chain of
references, or an object stream's container and the container's `/Length`,
`/N` and `/First`. The document reads as `CosDocument::open` reads the joined
bytes holding the base's security: its warnings are the base's, as they
stand, and then its own; its ladder level is the base's; its page index is
its own, since an update can change the page tree. Once either document's
security is installed again, the reopened one parses every number itself. A
base the reopen cannot keep — opened on Annex F's head-only path, streamed
from a source, repaired, shifted, or itself `limits::MAX_REOPEN_DEPTH` (32)
reopens deep — and an update that does not chain to its base are opened
whole over segments, as `open_appended` opens them, with the base's
security, and `Reopened::full_open` says why (`FullOpen`): nothing else sends
a reopen there. See [design/performance.md](../design/performance.md), P-17.

**Annex F, from the head.** A linearized file whose `/L` is the length of the
file opens from its head alone: the first-page cross-reference section is
parsed where it sits, `/O` names page one's page object so the page tree — whose
root a linearized file may leave in the tail, and qpdf's linearizer does — is
not walked, and **the page offset hint table places every page after it**.
Page one, and each page the tables place, inherits `/Rotate` and `/CropBox`
(7.7.3.4) from every ancestor along `/Parent` that the head places, as the tree
walk inherits them; an ancestor the head does not place stops the climb rather
than costing the tail. Table F.4 item 2 locates a page by accumulating the lengths of the pages before
it; what the tables supply is that byte range and nothing else, because the
objects inside it are read from the file's own `N G obj` headers and each one
still passes `parse_at`'s header check. Hints accelerate, they never decide: a
table that disagrees with the first-page section, or names a range whose
leading object is not a page leaf carrying its own `/MediaBox` and
`/Resources`, or whose runs do not begin one after another, gets
`WarningKind::LinearizedHintsUnusable` or `LinearizedPageHintRejected` and the
page tree walk instead. On the linearized fixture neither page one nor page 31
reads the main cross-reference table at `/T`, each within a byte budget
`streaming_open.rs` commits. `Document::prefetch_ranges(index)` hands a host that
fetches ahead the byte ranges the tables give a page, its own objects' and each shared
group's that it names, and reads nothing by them; there are none for a document that was
not opened from the head of a linearized file, or whose tables do not read. What still
costs the tail: the page *count* and `xref()` fetch the
main table, and a repair rescan, a save and a signature's byte range fetch the
whole file; `main_table_fetched` and `whole_file_fetched` are the observables
that say so, and a repair warns `WholeFileFetched`, as `CosDocument::bytes()`
does the one time it fetches the file. See
[design/streaming-open.md](../design/streaming-open.md).

**Encryption at open.** An encrypted document opens perfectly well; the
`/Encrypt` scalars are extracted and everything else waits: its texts read as empty
until it is opened. Where one is opened on the
ladder's last rung, that is what its object streams hold too: a scan finds the streams,
and what is in them is found when a password has opened them
(`a_password_finds_what_is_in_the_object_streams_of_a_damaged_document`). `readable()` is
what separates "not a PDF" from "wants a password", and
`authenticate` reports which password matched. 7.6.2's exemptions —
cross-reference streams, the metadata stream under `/EncryptMetadata false`,
`/Crypt /Identity`, strings inside object streams — are each honoured. See
[encryption](encryption.md).

## API

The facade entry points, all on `tinker_pdf::Document`: `open(bytes)`,
`open_with(bytes, &OpenOptions)` (the seam where a reflowable book's page box
and a `FontProvider` arrive early enough to decide pagination), `sniff(bytes)`
(a cheap header probe — `%PDF-` in the first 1024 bytes, no parsing),
`readable()`, `authenticate(password)`, `ladder_level()`, `warnings()`, and
`cos()` — the escape hatch to `CosDocument`, whose types (`Object`, `Dict`,
`Name`, `PdfString`, `ObjRef`, `StreamObj`, `XrefTable`, `XrefEntry`,
`Revision`) are re-exported on the facade so the hatch can be named without a
second dependency.

**What a document is held to is stated at the open.**
`OpenOptions::limits` (`with_limits(DocumentLimits)`) sets, for one document,
any of the caps that its bytes are held to: how much a stream decodes to, how
deep something nests, how many pages there are, how many steps a script takes.
Each is a field named after its constant, in groups:

- `objects`, the syntax of the file, and `model`, its pages, its trees and what
  it says of itself;
- `scripts`, those of its form;
- `images`, its pictures as they are decoded, and `colours`, its ICC profiles and
  the functions that its colours go through;
- `content`, what a page's operators may have, and `drawing`, the pixels of a
  page and what painting it may take;
- `formats`, a document that is no PDF as it is made one, `zip` and `archives`,
  the archive that it is, and `xml`, `css`, `layout` and `svg`, its markup, its
  style, its lines and its drawings;
- `reading`, what is read of it beside its looks: its annotations, its structure,
  its files, its tables, its formulas and the verdicts on it; `search`, its words
  as they are searched, indexed and compared; and `artwork`, its scenes in three
  dimensions.

`DocumentLimits::default()` has the engine's own caps, at which nothing is
different, and `DocumentLimits::ceilings()` the most that each may be: a limit
past that is `OpenError::Limit`, which names it with what was asked and what may
be, before a byte is read
(`a_limit_past_its_ceiling_is_refused_before_a_byte_is_read`). `0` lets nothing
through of what the limit counts. What passes a limit is told of as what passes
a cap is, by the same error or warning. The limits stay with the document:
`Document::limits()` says what they are, and a document reopened with an update,
an earlier revision of it and a document attached to it that is searched are
held to the same. Its editors read it by no less than the engine's own caps
(`an_editor_is_shown_what_a_limit_hides`), since what an editor is not shown it
would leave under a redaction; the scripts that they run stay at what was set.
[Resource exhaustion](../design/resource-exhaustion.md), "Limits a caller sets",
says which caps are limits and why the others are not.

**A cache budget is a document-wide choice, stated where the others are.**
`OpenOptions::cache_limits` (`with_cache_limits(CacheLimits)`) and
`Document::with_cache_limits(CacheLimits)` on an open document give it a cache
of its own, shared by every clone of it and every page and display list it
hands out, that keeps what its renders compute under `CacheLimits { bytes }`;
`Document::cache_limits()` says which budget, or none. With none — the default,
and `Document::open` — a document keeps nothing past the render that made it,
so nothing it holds grows unasked; a budget of zero is stated and keeps
nothing at all. `Document::with_fonts` on a document with a budget hands it
back with a fresh cache under the same budget, since what the old one kept was
drawn with the old faces. What is kept, and how, is
[rendering](rendering.md)'s "The document's cache".

**A budget stated at open holds the parsed objects too.** The object store is
the open's, shared by every document handed back from it, so
`OpenOptions::cache_limits` charges it to the cache's budget
(`CosDocument::charge_objects_to`, `tinker_pdf_cos::Accountant`), and a
budget stated on an open document holds its cache alone. Under one, each
object a read parses is charged the extent of its tokens in the bytes it was
parsed from — a stream its dictionary up to its data — and 64 bytes beside
it, every read that reaches a kept object takes a number from the counter the
cache's lookups take theirs from, and a charge past the budget evicts what
was requested longest ago of either: the cache's entries, and an object only
where no caller holds its `Arc`. A dropped object read again is parsed again,
from the same immutable bytes, to an equal value; a streamed document fetches
its bytes again where its source must. The cross-reference table, the decoded
object streams and their indexes, the repair scanner's index, the page index
and the hint tables are never charged and never dropped, and with no budget
nothing is of a file whose objects lie apart (`store.rs`'s
`a_store_over_its_budget_drops_objects_and_parses_them_again_equal`,
`caches.rs`'s `a_budget_stated_at_open_holds_the_parsed_objects_too`). A
document `write::append` reopens over an update keeps the budget in a cache
of its own, and where the budget was stated at open charges its own parsed
objects to it, as the open did; an object it reads through the document it
was appended to stays charged where it is held.

On `CosDocument`: `get`, `resolve`, `trailer`,
`revisions`, `revision_count`, `revision_range`, `revision_bytes`, `revision_changes`,
`at_revision`, `roll_back`, `xref`, and the tiers `stream_raw_encrypted` / `stream_raw` /
`stream_decoded` (plus `stream_image_input`, decoded up to but not through an
image codec, and `stream_decoded_unrecorded`, `stream_decoded`'s bytes with
what its filters and the recovery of its extent tolerate dropped rather
than recorded, and an extent it recovers not kept, so a read after it
reports what it would have, and `stream_decoded_noting` and
`stream_image_input_noting`, the counted reads handing back beside the bytes
what the chain tolerated, recorded as ever); `open_appended(original, update)`, the open over an original
and its update section; `reopen(base, update)` and `reopen_counted(base,
update, &Work)`, the reopen over an update section, which hand back
`Reopened` — the document, and the `FullOpen` reason when it opened whole;
and `prefix()`, the length and last line ending an update written after the
document needs.

`CosDocument::open_counted(bytes, &Work)` and `CosDocument::get_counted(r,
&Work)` are `open` and `get` counting what the parser read into MS-01's tally
(`tinker_pdf_cos::Work`): `Stats::tokens_lexed`, every token the lexer
produced, a window grown and read again or a run given back and re-read counted
again; `xref_entries_read`, every row of a table's subsections and of a
cross-reference stream, on every section of the `/Prev` chain;
`objects_parsed`, every indirect object parsed, from the file, a window of it,
the repair scan or an object stream; and `bytes_scanned`, every byte the repair
scan's keyword searches looked through, a search that remembers its answer
looking through nothing again, every byte gone over between where an entry
leads and a header that is not among the next few, and every byte gone through
for the end of a stream whose length does not say it, which the counted reads
of a stream's data count too, and every number in an object stream that was
looked through, once, for the objects that are not where their entries have
them. The counts ride the parse path's own context, the `WarningSink` each
parse is handed, a probe's or an abandoned window's steps included, and a door
adds them to its tally once, at its end: the document and the object are the
uncounted door's, and a read the store answers parses nothing and counts
nothing. Beside the steps a counted read of an object has `cache_bytes_held`,
the bytes that the objects kept then were read from.

`tinker_pdf::host_resources` is what a document names outside itself:
`ResourceProvider`, the trait a host implements, with its one method
`resource(&ResourceName) -> Option<Vec<u8>>`, which a function of that signature is
too (`a_function_is_a_host`); `ResourceName::{Beside, Url}`;
`HostResources`, the provider as an `epub::read::Resources`, made by `new` or,
with an address, `at`, whose `tally` and `refusals` are what a report's
`host_tally` and `HostResourceRefused` warnings are made of; `HostTally`; and
`HostRefusal::{TooLarge, BudgetSpent, TooMany}`. All are re-exported on the
facade.

`tinker_pdf::standalone` exposes the sniff as its own question —
`sniff(bytes) -> Option<Standalone>` with `Standalone::{Svg, Html,
Image(ImageFormat)}` (`#[non_exhaustive]`, re-exported on the facade),
`SNIFF_WINDOW`, the bytes that are asked before the PDF parser is, and
`MAX_PROLOG_BYTES`, those that are walked for a root — and the two decoders a loose file's references go through,
`data_url` (RFC 2397) and `base64_decode` (RFC 4648 §4, white space skipped,
padding optional), with `DataUrls`, the `epub::read::Resources` provider that
answers `data:` URLs and hands every other reference to the one behind it.
`Document::open_markdown(bytes, &OpenOptions)` is Markdown's door;
`tinker_pdf::markdown` exposes the reader as `to_html` (CommonMark's HTML, raw
HTML passed through) and `to_xhtml` (the document the page is laid out from,
with what the translation did), and its two caps,
`MAX_MARKDOWN_NESTING` (100 containers) and `MAX_MARKDOWN_REFERENCE_BYTES`
(100 KiB, or the document's length if larger, of what reference links copy
out of their definitions). What a translation had to do is
`ArchiveWarning::Translation { item, defect: TranslationDefect, count }`.
`tinker_pdf::fb2` exposes `to_xhtml` (the translation, without its
pictures), `STYLESHEET` and `FB2_NAMESPACE`; `Standalone::Fb2` is the sniff's
answer. `Document::open_text(bytes, &OpenOptions)` is plain text's door, and
`MAX_TEXT_CHARACTERS` how many characters of one are set.
`Document::open_mail(bytes, &OpenOptions)` is a mail's, and `MAX_MAIL_PARTS` and
`MAX_MAIL_NESTING` how many of its parts are read and how deep.

`tinker_pdf::ofd` has `OfdPackage`, with `read`, `document`, `page`, `resources`, `area`,
`file` and `paths`, and what they hand back: `OfdDocumentEntry` with its `OfdInfo`;
`OfdDocument` with its `OfdTemplate`s and `OfdPageEntry`s; `OfdPage` with its `OfdLayer`s
and their `OfdObject`s; `OfdResources` with its `OfdColorSpace`s, `OfdDrawParam`s,
`OfdFont`s, `OfdMedium`s and `OfdUnit`s; `OfdPageArea` and `OfdBox`, in millimetres;
`OfdElement`, what is handed over as the file has it; `OfdUnknown`, `OfdWarning` and
`OfdError`.

`tinker_pdf::DocumentHandler` is the trait a host implements for a format of its own,
`document(&[u8]) -> Option<Vec<u8>>`, a PDF, and, where it can tell its files by how
they begin, `recognises(&[u8]) -> bool`, which is true of every file unless it says
otherwise; a function of the first's signature is one too (`a_function_is_a_handler`).

The streaming seam adds `open_streaming(source)` and
`open_streaming_with(source, &OpenOptions)`, the `ByteSource` trait with
`SliceSource`, `CountingSource` and `ShreddedSource`, the `CHUNK_SIZE` the
chunk cache reads in, and four observables a caller measures a streamed open
by: `is_streamed()`, `first_page_end()` (Annex F's `/E`, `None` unless the
head-only path engaged), `main_table_fetched()` and `whole_file_fetched()`.
A read that needs chunks the cache does not hold asks the source for each run
of them in a row with one read and keeps only the chunks that arrived whole,
so a read over *k* missing chunks is one request rather than *k*, for the same
bytes. Page one of the 60-page linearized fixture costs three requests — the
container sniff, the head and its content — and never the main table, and the
same pages saved without linearization cost five, within the bytes of their
tail, their cross-reference section and page one's objects plus a chunk a
request; `streaming_open.rs` holds both counts exactly, beside the ceilings of
six and twelve, on linux and windows in CI's tests and on `wasm32-wasip1`
locally. `CountingSource::link_time(latency,
bits_per_second)` turns its counts into the time a link would take — a
latency a request and the bytes over the bandwidth, computed and never slept
— and the open group's bench row times page one as its work plus that link
time at 50 ms and 10 Mbit/s.
A streamed document that has fetched the whole file holds it once: the fetch
asks the source for every byte as one range, keeps an answer of the whole
length as the document's buffer and fills a short one into a buffer of the
document's length, drops the chunks it read before, and cuts every later read
from that buffer.
`complete_validation()` runs the eager offset probe a streamed open defers and
returns the ladder level a buffered open would have reported, reading each
header through a window it keeps none of rather than fetching the file, and
`CosDocument::answers_as_buffered()` says whether a streamed document answers
as that open would: not opened on Annex F's head-only path, nothing warned, and
that level `Trust`.

**`tpdf` reads a file on demand by that rule** (`tools/tpdf/src/source.rs`).
`info`, `check` without a verdict flag, `show`, `text`, `render`, `fields`, `fonts`,
`images` and `outline` open through a file source — positioned reads, the
length fixed at open, a read that fails or ends inside that length a
`SourceMiss` naming its range, the first one kept — ask `answers_as_buffered`
straight after the open, keep the streamed document when it says yes and read
the file whole when it says no, so each prints a buffered open's lines. A
recorded failed read fails the file, `reading {path}: {error} at bytes
{start}..{end}`, before anything read through the source is printed or
written: `info`'s, `check`'s and `show`'s lines for the file, each page of the
commands that go page by page. `objects`, `probe`, `check` with `--strict`, `--pdfa`,
`--pdfua` or `--pdfx`, and the writing commands read the file whole, once, in
place, into one buffer of its length that the facade keeps without a copy.

```rust
let bytes = std::fs::read("report.pdf")?;
let doc = tinker_pdf::Document::open(bytes)?;
doc.readable()?; // Err(PasswordRequired) — opened fine, wants a password
if doc.ladder_level() != tinker_pdf::LadderLevel::Trust {
    for w in doc.warnings() {
        eprintln!("tolerated: {w}");
    }
}
```

## Refused by name

Hard refusals are `OpenError` and `DocumentError`; everything else is a cap
that degrades with a named warning rather than failing the open. The caps are
hardening limits, not conformance limits — Annex C is advisory and real files
exceed it routinely — declared in one place,
[`limits.rs`](../../crates/tinker-pdf-cos/src/limits.rs).

| What | Typed variant | Why (one line) | See |
| --- | --- | --- | --- |
| Zero bytes | `OpenError::Empty` | Almost always a caller's bug — a path that did not exist — and telling that apart from a bad file matters | `crates/tinker-pdf/src/lib.rs` |
| A file of a format that the build was made without | `OpenError::NotInThisBuild(BuildFeature)`, which names the feature | The reader is not in the build, nor its tables and crates; `BuildFeature::is_on` says which parts a build has | [architecture](../architecture.md) |
| Nothing PDF-shaped | `OpenError::NotAPdf` | Not one indirect object found, even after a full rescan | `CosDocument::open` → `OpenError::NoObjects` |
| A limit past the most that it may be, in `OpenOptions::limits` | `OpenError::Limit`, with the limit, what was asked and what may be | A cap keeps a hostile file from taking the machine it is read on, so a caller may set one only as far as the engine can answer for ([resource exhaustion](../design/resource-exhaustion.md)) | — |
| A PDF that has to be repaired to be read, where `OpenOptions::refuse_repair` is set | `OpenError::NeedsRepair`, with the first warning that says so | A caller that is about to edit a file may ask to have it repaired first, or by whoever has it whole; off by default | [editing](editing.md) |
| A RAR 4 | `OpenError::UnsupportedArchive(ArchiveRefusal::NotAZip)` | Recognised by its own signature and refused as *that version*; no producer here can write one to hold a decoder to | [cbz](cbz.md), [design/comic-archives.md](../design/comic-archives.md) |
| An HTML tag, attribute or DOCTYPE name past 1 024 bytes, more than 256 attributes on one element (a tag's, or an `<html>` or `<body>` that later tags' attributes are merged into), nesting past 256, more than a million tokens, nodes and copied attributes, more than 1 024 entries in the list of active formatting elements, or more than 64 MiB of attributes copied onto reopened formatting elements and of options copied into `<selectedcontent>`s | the parse stops there, `MarkupDefect::Truncated`, the tree so far kept | `tinker-pdf-xml`'s four caps, which the HTML parser shares with the XML reader, and two of HTML's own (`MAX_HTML_ACTIVE_FORMATTING`, `MAX_HTML_CLONE_BYTES`). The token cap counts every node the tree builder creates and every attribute a clone copies, because reopening formatting elements makes a few bytes ask for hundreds; the clone cap bounds how long those copies are, since one long attribute value can be reopened by every paragraph after it. html5lib's `tests1.dat` #77, an attribute name of 1 100 characters, is the one suite test a cap stops | `crates/tinker-pdf-xml/src/limits.rs` |
| A `<meta charset>` naming a multi-byte legacy encoding — Shift_JIS, GBK, Big5, EUC-KR — in loose HTML | `MarkupDefect::EncodingNotDecoded`; read as UTF-8 if the bytes are UTF-8 and windows-1252 if not | a document is read in the single-byte family and in no multi-byte one, for which `tinker_pdf_xml::encoding` has the decoders of these four and no reader asks it; what is left of the FB2 row is the same work | [ROADMAP](../ROADMAP.md) |
| Scripts in HTML, and html5lib's `#script-on` tests | never run; `<noscript>` is drawn | nothing runs an HTML document's scripts, so the tree a parser with scripting enabled builds is not this build's | [ROADMAP](../ROADMAP.md) CD-12 |
| Raw HTML in Markdown, but for a `<math>` element | `ArchiveWarning::Translation { defect: TranslationDefect::RawHtmlAsText, .. }` | set as the text it is: CommonMark passes it through, and a tag that is not well-formed XML would stop the XML reader and lose the rest of the document. Every character still reaches the page. A `<math>` with no end tag before the next blank line, or one HTML ends early, is among it | `crates/tinker-pdf/src/markdown.rs` |
| A named character reference outside XHTML 1.0's 253, in Markdown | the reference stays literal | CommonMark resolves HTML's 2 231 names; this repository vendors XHTML 1.0's sets (W3C) and not HTML's list, so `&HilbertSpace;` is text. CommonMark's example 25 is the example this costs | [THIRDPARTY.md](../../THIRDPARTY.md) |
| Markdown containers past 100 deep, inlines nested past the 202 elements that bounds a document to, references past their copy budget | `TranslationDefect::{NestingTooDeep, ReferenceBudgetSpent}` | read as the text they then are — a too-deep emphasis or link keeps its text and loses its element, and a formula is set as its source, so the XML reader's depth cap is never what stops a document and nothing after a deep nest is lost; the two caps are `bounds_ledger.rs` rows. A reference is the one construct whose output is not bounded by its input, so its copies are held to 100 KiB or the document's own length, cmark's rule | `crates/tinker-pdf/src/markdown.rs` |
| A plain text of more than 16 000 000 characters, a tab as many as it is wide, or of more than 65 536 pages | `OpenError::UnsupportedArchive(ArchiveRefusal::TooLarge)` | every page of it would be laid out, and a file is as long as what wrote it was left running; refused, never cut | `crates/tinker-pdf/src/plain_text.rs` |
| A plain text in an encoding that nothing in it tells: an 8-bit one other than windows-1252, or a multi-byte one | `TranslationDefect::EncodingGuessed`, with how many bytes are guessed at | read as windows-1252; which encoding a text's bytes are most like is a guess about its language, which `open_text` does not make | `crates/tinker-pdf/src/plain_text.rs` |
| Bytes opened as a mail that do not begin with a field of a header | `OpenError::UnsupportedArchive(ArchiveRefusal::NotAMail)` | a name and a colon are all that tells a message from another file, and whatever else is wrong with one has it be read | `crates/tinker-pdf/src/mail/message.rs` |
| A mail's parts past 1 000, or in more than 32 others | `TranslationDefect::PartsLeftOut`, with how many; `TranslationDefect::NestingTooDeep`, the part attached as the file it is | each is a block of a page or a file of the document, and each depth a call | `crates/tinker-pdf/src/mail/message.rs` |
| What a mail's text or markup is in that is not read here: UTF-7, ISO-2022-JP, EUC-JP or no encoding at all | `TranslationDefect::CharsetNotDecoded` | read as UTF-8 where it is that, and else as windows-1252 | `crates/tinker-pdf/src/mail/coding.rs` |
| A mail's part in a transfer encoding that RFC 2045 does not have, or in base64 or quoted-printable that is neither | `TranslationDefect::{TransferCodingUnknown, TransferCodingDamaged}` | the bytes it came in, or as much of it as decodes | `crates/tinker-pdf/src/mail/coding.rs` |
| A mail that is encrypted, or is one signed whole | its CMS or OpenPGP message is attached, and nothing of it shown | the keys are the reader's own program's | `crates/tinker-pdf/src/mail/message.rs` |
| A mail to `Document::open` | `OpenError::NotAPdf` | nothing sniffs one: a text whose first word has a colon behind it begins as one does | `crates/tinker-pdf/src/mail.rs` |
| An OFD package, to `Document::open` | `OpenError::UnsupportedArchive(ArchiveRefusal::NoImages)`, or a comic of its pictures where it has any | it is opened as the ZIP that it is; what is in it is read (`tinker_pdf::ofd`), and none of its pages is drawn | [ROADMAP](../ROADMAP.md) FI-20a |
| An element, an attribute or a value of an OFD package that the draft of its standard has none of | `OfdWarning::{UnknownElement, UnknownAttribute, UnknownValue}`, the element kept in `unknown` | what it means the text that was issued may say, and a guess would be drawn as if it did | `crates/tinker-pdf/src/ofd/shapes.rs` |
| An FB2 in a multi-byte legacy encoding — GBK, gb18030, Big5, EUC-JP, ISO-2022-JP, Shift_JIS, EUC-KR | one empty page and `ArchiveWarning::Markup(Truncated)` | `tinker-pdf-xml` decodes UTF-8, UTF-16 and the Encoding Standard's single-byte encodings and refuses the rest by name, and a book set in the wrong letters would be worse than one not set. What is left of the FB2 row is to read one by the decoder that `tinker_pdf_xml::encoding` has for its encoding, and to write the two that are not there, EUC-JP's and ISO-2022-JP's | [ROADMAP](../ROADMAP.md) |
| A byte an FB2's declared single-byte encoding leaves unmapped | `ArchiveWarning::Translation { defect: TranslationDefect::UnmappedByte, count }` | U+FFFD, the Encoding Standard's own *replacement* error mode; windows-1253's 0xAA is one | `crates/tinker-pdf/src/fb2.rs` |
| An FB2 element the schema does not define; a `<binary>` that is not base64 | `TranslationDefect::{UnknownElement, BinaryUnreadable}`, and `ImageNotDrawn` for the picture | the unknown element's text is kept and its structure is not; the picture has nothing to draw | `crates/tinker-pdf/src/fb2.rs` |
| A gzip file that does not read: a header or data that is damaged or cut off, a checksum or a size that is not its data's, a field RFC 1952 reserves, bytes after its last member | `OpenError::Gzip(GzipRefusal::Unreadable(GzipError))` | The document in it is read whole or not at all, by a wrapping whose own checks hold; a PDF in it in the clear is read as before | `crates/tinker-pdf/src/gunzip.rs`, [filters](filters.md) |
| A document in more than four gzip files one inside the other, or whose files inflate to more than 512 MiB in all | `OpenError::Gzip(GzipRefusal::{TooDeep, TooLarge})` | Deflate makes a thousand bytes of one, and a wrapping is as easy to make many times as once; refused, never cut | `crates/tinker-pdf/src/gunzip.rs` |
| An SVG, HTML or FB2 whose root element is past its first mebibyte | `OpenError::NotAPdf` | the prolog is walked for `MAX_PROLOG_BYTES`, so that a file which begins as a comment does, and is no document, costs no more | `crates/tinker-pdf/src/standalone.rs` |
| A bare AVIF | `ArchiveWarning::PlaceholderPage { defect: PageDefect::UnsupportedFormat(Avif), .. }` | recognised by magic and not decoded here; one placeholder page naming the format, which is what a one-entry comic archive holding it produces, because a bare picture is paged by the comic path itself | [cbz](cbz.md) |
| A resource a document's host answers with, past 128 MiB or past the 1 GiB taken of them all, and a name past the 16 384 one document asks for | `ArchiveWarning::HostResourceRefused { name, refusal: HostRefusal::{TooLarge, BudgetSpent, TooMany} }` | a container's entries are held to the same numbers; the page is set without the resource, and what named it is warned of as for any that is missing | `crates/tinker-pdf/src/host_resources.rs` |
| Encrypted, nothing authenticated | `DocumentError::PasswordRequired` | The document opened; reading it is the thing that waits | [encryption](encryption.md) |
| Encryption handler not implemented | `DocumentError::UnsupportedEncryption` | A handler outside R2–R6 cannot be pretended at | [encryption](encryption.md) |
| Decompression bomb | `WarningKind::Filter(Warning::OutputCapHit)` | `stream_decoded` output capped at `MAX_DECODED_STREAM` (128 MiB), so a 1 KB stream cannot buy unbounded memory | `limits.rs` |
| Unknown `/Filter` name | `WarningKind::FilterUnknown` | The chain stops there; bytes decoded so far come back still encoded | [filters](filters.md) |
| A `/Filter` that lists more than 32 filters | `WarningKind::FilterUnknown` | None is undone, and the stream comes back as it is stored: the list may be an object of its own that every stream names, and each of them would pay for all of it (`more_filters_than_a_stream_has_are_not_read`) | `limits.rs` (`MAX_FILTERS`) |
| Container nesting past 256 | `WarningKind::DepthCapHit` | The container is skipped and reads as null; parser recursion stays bounded | `limits.rs` |
| A `/Prev` chain past 4 096 sections, or whose sections together are longer than the file or decode to more than 8 GiB | `WarningKind::XrefChainCapHit`, the rest of the chain ignored | Cycles are caught by the visited set; this bounds the acyclic-but-absurd chain. Sections of saves lie apart, so together they are never as long as the file: only ones laid across each other are, which would cost their square (`sections_that_lie_across_each_other_cost_work_linear_in_the_file`) | `limits.rs` (`MAX_XREF_CHAIN`, `MAX_XREF_DECODED`) |
| A reopen over a document already 32 reopens deep | `FullOpen::Deep`, the document opened whole | Every read of a number a chain of updates leaves alone goes through each base to the one that holds it; the full open starts a chain of its own | `limits.rs` (`MAX_REOPEN_DEPTH`) |
| A revision the file does not have; one whose bytes hold no object; one a source cannot supply; a comparison of one still locked | `RevisionError::{NoSuchRevision, NoObjects, SourceUnavailable, Locked}` | Revisions are numbered from 1 to `revision_count`; a first save may have written a table and no object, which `open` refuses too; and a miss names the range to fetch before asking again (`a_revision_whose_bytes_are_missing_says_which`) | `crates/tinker-pdf-cos/src/revisions.rs` |
| `Ref → Ref` chains past 32 hops | `WarningKind::ResolveDepthCapHit` | Legal but never deep; the chain reads as null | `limits.rs` |
| Self-referential loads | `WarningKind::ObjectCycle` | A `/Length` into its own stream reads as null rather than hanging | `crates/tinker-pdf-cos/src/store.rs` |
| Warning floods past 10 000 | `WarningKind::WarningCapReached` | A pathological file cannot flood memory with its own diagnostics; the cap warns exactly once | `limits.rs` |

## Verified

The tests that cover opening ([verification](../verification.md)):

- **`crates/tinker-pdf-cos/tests/corrupt.rs`** — the ladder on damage built
  byte by byte: truncated tails, junk before `%PDF-`, lying offsets, dead
  `startxref`, each asserting the exact rung and the exact warning.
- **`crates/tinker-pdf-cos/src/repair.rs`** — the repair pass's work
  counted, in the bytes its keyword searches look through, over a damaged
  file of 1 000 objects and one of 20 000: no `trailer` among the first
  seven-eighths, a run of trailers after them, and the last eighth streams
  cut short of their `endstream`. Every object is found where it starts,
  the work stays within three looks through the file, and twenty times the
  objects costs at most about twenty times the work
  (`the_index_costs_work_linear_in_the_objects`); a remembered search
  answers what a fresh one does, cursor forward or back. The bytes are the
  index's own count, the one `Stats::bytes_scanned` hands out.
- **`crates/tinker-pdf-cos/tests/complexity.rs`** — the parser held to
  [resource exhaustion](../design/resource-exhaustion.md)'s size-scaling law
  through the counted doors: the work of reading a document whole at four
  times a size is at most 4.4 times the work at that size, for objects under
  one classic table, an array nested deeper, a longer `/Prev` chain, an object
  stream of more objects, the repair scan over a larger damaged file, more
  entries that lead into one run of white space, comments, digits or strings,
  more streams and cross-reference streams that have lost their `endstream`,
  or hold files that are cut short, and more objects that are strings without
  an end, each read back as written and alike through the uncounted doors
  (`a_read_the_store_answers_parses_nothing` pins the store's answer).
- **`crates/tinker-pdf-cos/src/ends.rs`** — where a stream ends held to the rule
  by itself, over generated bytes in a buffer, in segments and in windows of a
  source, whatever was looked through before it
  (`an_end_is_where_the_rule_has_it_however_the_bytes_are_had`), and every
  stream of files that have lost theirs read in three orders
  (`streams_that_lost_their_end_are_looked_through_once`).
- **`crates/tinker-pdf-cos/tests/stream_ends.rs`** — one file of streams that
  end in every way there is, among them its cross-reference stream and an
  object stream, read from a buffer, from segments that part anywhere, from a
  source, reopened, repaired and by the strict validator: every stream has the
  same data and every object is found.
- **`crates/tinker-pdf-cos/src/headers.rs`** — the header behind an offset held
  to the lexer's tokens at every offset of generated bytes, whatever is
  remembered of them (`a_header_is_what_the_lexer_reads_at_every_offset`).
- **`crates/tinker-pdf-cos/tests/strict_validator.rs`** — the ladder read
  from the other side. `validate` opens a file with every leniency counted as
  a defect and walks the cross-reference sections out of the bytes, so it
  sees two repairs that open at `Trust` with no warning: an entry whose offset
  points a few bytes *before* its object, and one whose generation the table
  invented — the reader lexes forward for the first and normalises the second.
- **`crates/tinker-pdf-cos/tests/revisions.rs`** — files saved one to five
  times over classic tables, cross-reference streams and a linearized layout,
  each held to a revision a save, of the bytes the test saw that save append,
  and each revision opened to everything a fresh open of that save holds; a
  table in two sections and a hybrid one; every way an `%%EOF`'s line can end;
  chains that break; an encrypted file locked and unlocked; a source that
  counts what is read of it, or stops answering; and what changed between two,
  over known edits saved by hand, by the editor, over object streams and under a
  password, and over random graphs held to a fixed-point reading of the rule.
- **`crates/tinker-pdf-cos/tests/document.rs`, `object_grammar.rs`,
  `proptest_lexer.rs`, `proptest_document.rs`** — the grammar, the store and
  property-tested round-trips for string and name escaping.
- **`crates/tinker-pdf/tests/values_apart.rs`** — each committed document, the books
  and drawings of `testdata/formats` as they are converted, a page for each way a page
  paints, and one that states something of everything a reader asks for, against a twin
  whose every value is an object of its own, named by way of a second one that is the
  reference to it: what the engine reads, extracts, exports, validates and draws of the
  two is one, and so is what each edit says and leaves, what a save makes of their fonts
  and images, and their pages imposed on sheets. A document whose values are wrong is
  found wrong in the same ways.
- **`crates/tinker-pdf-cos/tests/reopen.rs`** — a document over an original
  and its update section held to the document over the two joined, fact for
  fact — every entry, object, stream, page, revision and warning — over a
  classic table, object streams, an encrypted base, a hybrid-reference file,
  a base with no line ending at its end, a patched and a rescanned base, and a
  second update over the first (`two_segments_read_as_their_concatenation`);
  `source.rs` holds every window, transient read and header of segments cut
  every way to the joined bytes, and counts what opening and reading over two
  segments copies: nothing joined before a whole-file read, and only the reads
  across the seam gathered (`opening_over_two_segments_copies_neither`). A
  reopen over random edit sequences — objects added, replaced and deleted,
  pages turned, annotated and given new content, a trailer entry, lengths
  and object-stream containers changed — on a classic table, object streams,
  an encrypted base, a hybrid-reference file and indirect lengths, each
  update reopened over the last, reads the update alone and is held to a
  fresh open of the joined bytes, its warnings those of the fresh open and of
  its base (`a_reopen_reads_as_a_fresh_open_does`); every `FullOpen` reason,
  met by the base or the update that has it, is the reason a reopen gives,
  its full open held to a fresh one (`every_base_a_reopen_cannot_keep_says_why`);
  and `doc.rs` counts what a reopen touches: for a one-annotation update to a
  1 000-page file, the section's rows and headers and no object's body, where
  a full open touches every number, and a read of the page tree after it
  parses only what the update changed (`a_reopen_parses_only_what_changed`).
- **`crates/tinker-pdf/tests/hostile_input.rs`** — real fixtures put through
  seeded deterministic damage on every `cargo test`, asserting only that
  nothing panics and nothing hangs (ruling 1, on stable, so it cannot be
  skipped by accident).
- **`crates/tinker-pdf/tests/tinker_parity.rs`** — compares `OpenError`
  values by ruling 12, which is why the enum stays `Copy + PartialEq + Eq`.
- **Fuzzing** — `cos_document` (the whole file parser, every ladder rung
  reachable from arbitrary bytes, plus a bounded page-tree walk) and
  `cos_object` are fuzz targets, run on Linux as a change's local proof over
  committed seed corpora: a seed replay and a twenty-second mutating session
  each, longer sessions by hand.
- **Corpus** — the ratcheted corpus run
  ([verification](../verification.md)) opens and renders the fetched corpora;
  the canonical fixtures in
  `crates/tinker-pdf-cos/tests/document.rs` are mutool-written and must open
  at `Trust` with an empty warning list.
- **`crates/tinker-pdf/tests/streaming_open.rs`** — what a streamed open
  costs, in bytes, against committed budgets: the generic path, page one of a
  linearized file, and page 31 of it. Annex F's hint tables are put to three
  lies made one byte at a time out of a file that was correct before — a table
  disagreeing with the first-page section, a page run whose leading object is
  not a page, a hint stream the section places elsewhere — and each asserts the
  same page comes out, off the page tree, with the leniency named — and a
  fourth, a page length of zero, which is the one hint that could hand back the
  page before it. An encrypted linearized file whose user password is empty
  draws the page one from its head that it draws from a buffer, sealed and
  unsealed, without reading its tail
  (`a_sealed_linearized_file_draws_page_one_from_its_head_as_a_buffer_does`;
  its pages are paths, so the two states differ in every build). Over the
  fetched qpdf corpus, a file that opens from its head draws the page one the
  page tree draws, but for the files `PAGE_ONE_ONLY_FROM_THE_HEAD` names, which
  the walk cannot answer for at all; and **every one with a page two draws the
  page the main table draws**. An encrypted corpus file is compared unsealed
  by the empty user password, given to both opens before either draws.
- **`crates/tinker-pdf/tests/gzip_documents.rs`** — every committed PDF, comic, book,
  fixed document, drawing and picture, and every file that lies among them and is none,
  in a gzip file: deflated, stored, and in members with every field a header may have,
  from a buffer and from a source, each the PDF and the report of the original byte for
  byte, or refused as it is; a Markdown file by its own door. Each way a wrapping is
  damaged is its own typed error; a PDF stored in a damaged one is what the COS parser
  makes of the same bytes; and wrappings are followed to their depth. The total an open
  inflates is a unit test in `src/gunzip.rs`, at a lowered number, and
  `hostile_input.rs` damages the documents and the wrappings.
- **`crates/tinker-pdf/tests/document_handlers.rs`** — a format that the test makes up,
  opened through its handler as exactly the document its builder makes: from a buffer,
  from a source that answers a byte at a time, and out of a gzip file. Over every
  committed file, whole and cut short, a handler that claims them all is asked once for
  each that is refused, with all of it, and for none that opens, whose bytes are those
  it opens to without one; a RAR 4 and a ZIP with no picture in it are handed over;
  several are asked in their order; and a file that is still arriving names the part it
  lacks.
- **`crates/tinker-pdf/tests/sniffing.rs`** — what says little of itself: every
  committed BMP opened bare, with the pages, pixels and warnings it has as the one
  entry of a CBZ; an SVG, an XHTML file, tag soup and an FB2 behind each construct
  of a prolog, past the first window, written as the same document they are behind a
  short one, in UTF-8 and UTF-16, and a root at the cap and one byte past it. Each
  committed PDF behind the beginning of a bitmap and of each kind of prolog, its
  header where the parser looks and out of its reach, is what the COS parser makes of
  the same bytes, entry for entry; texts and bytes made at random are refused; and a
  file that is still arriving names the part it lacks. Each is opened from a buffer
  and from a source that answers a byte at a time.
- **`crates/tinker-pdf/tests/standalone.rs`** — a standalone SVG, a bare image
  and a loose XHTML file through `Document::open`: an SVG's page at the size
  its root states with its pixels and its text, a loose XHTML file **pixel for
  pixel** the one chapter of an EPUB holding the same bytes, a bare PNG pixel
  for pixel the one page of a CBZ, a JPEG, a G4 TIFF, a GIF, two WebPs and a
  three-page TIFF each the same pages, pixels and warnings as a one-entry CBZ,
  the placeholders for an AVIF, an undecodable PNG and a GIF with no image, the `data:` URL resolved and the missing
  references named, tag soup — three files the XML reader stops at in their
  first lines — **pixel for pixel** the XHTML of the tree HTML's parser
  builds (`tag_soup_opens_as_the_tree_html_builds_pixel_for_pixel`), an
  undeclared windows-1252 page read in it, an XHTML file declaring
  windows-1251 read in it whether or not it is well-formed
  (`a_loose_xhtml_file_is_read_in_the_single_byte_encoding_it_declares`), and a
  streamed open the same document. It also holds the streaming sniff to a
  source that answers in pieces: the container window is read until whole, so
  a comic archive streamed from one opens as a comic. The sniff's own walk and
  the two decoders
  are unit tests in `src/standalone.rs`, held to RFC 4648 §10's vectors and
  RFC 2397 §4's examples; `hostile_input.rs` sweeps every kind damaged,
  buffered and streamed; `fuzz/fuzz_targets/standalone.rs` is the deep
  version.
- **`crates/tinker-pdf/tests/resource_provider.rs`** — what a document names
  outside itself, answered by a test's host: a loose HTML and XHTML file with
  its sheet, that sheet's `@import`, tile and face, and its picture; an SVG, a
  Markdown file, an FB2 loose and zipped, an EPUB's remote resources and the
  two creation calls, each **pixel for pixel** the file that carries its
  resources itself, each name asked for once. With no host, and with one that
  answers nothing, the warnings and the document are the ones they are
  without. The names of traversing, rooted, deceiving and doubled references;
  a document's address and its `<base href>`; a resource past its bound; and a
  streamed open. The names themselves are unit tests in
  `src/host_resources/tests.rs`, held to RFC 3986 5.4's own examples, with each
  bound at a lowered number.
- **`crates/tinker-pdf/tests/plain_text_documents.rs`** — texts the test writes in each
  encoding that can be told, each the same document as its UTF-8 twin: their lines, the
  pages of their form feeds, and every character in its cell, by its origin on the page;
  each end of a line, tabs, overstrikes and what is left out, counted; a line longer than
  the page; texts of every width up to eighty columns kept to their lines on three pages
  at three sizes; a frame's lines followed pixel by pixel through the characters it is
  made of, and the pixels of all the box characters, the same in both builds; and the cap.
  `hostile_input.rs` opens damaged ones, and `fuzz/fuzz_targets/plain_text.rs` is the
  deep version.
- **`crates/tinker-pdf/tests/mail.rs`** — messages the test writes: every part of one
  on its pages or attached, each file byte for byte with its name, type, dates and
  description, and the picture its markup asks for drawn as large as it says; one body in
  each transfer encoding the same document, and in each character set the same words; a
  host that is asked for nothing; names that are paths; two documents of markup, each by
  its own sheet, and one whose sheet would hide and shrink all there is around it; and a
  message cut off at each of its bytes. `crates/tinker-pdf/src/mail/tests.rs` holds the
  reader to the examples of RFC 2045, 2046, 2047, 2049, 2231, 3676 and 5322.
  `hostile_input.rs` opens damaged ones, and `fuzz/fuzz_targets/mail.rs` is the deep
  version.
- **`crates/tinker-pdf/tests/ofd.rs`** — OFD packages the test writes from the schemas of
  the draft of GB/T 33190, with every element that they have for the entry file, a
  document, a page, a template and a file of resources: each read to its values, in the
  draft's namespace, in one below it, and by a prefix or by none; where a location leads,
  and which lead nowhere; what the schemas do not define, kept and said; what is missing,
  is there twice or is not of its type; a template read once for the areas of all its
  pages; what cannot be read refused by its own name; and a package with any one byte of
  its files changed. `fuzz/fuzz_targets/ofd.rs` is the deep version.
- **`crates/tinker-pdf/tests/fb2.rs`** — an FB2 written from FictionBook
  2.1's schema: its words on its pages and its description off them, its
  title and author as document information, set by the format's sheet (a
  title centred, an epigraph to the right), **pixel for pixel** the XHTML it
  translates to, its cover and picture drawn from its own `<binary>`, a note
  link landing on its note, its own `<stylesheet>` winning over the format's,
  an unknown element and a broken binary named, a Russian book in
  `windows-1251` and in `koi8-r` — its bytes encoded in the test from each
  code chart by hand — the same words, information, warnings and pixels as its
  UTF-8 twin (`an_fb2_in_an_eight_bit_encoding_is_the_book_its_utf8_twin_is`),
  an unmapped byte counted and a Shift_JIS book an empty page that says so, a
  cut book read as far as it goes, and an `.fb2.zip` the
  same book while a ZIP of one picture stays a comic. `hostile_input.rs` sweeps a damaged FB2 and holds its translation to
  being XML; `fuzz/fuzz_targets/fb2.rs` is the deep version.
- **`crates/tinker-pdf/tests/surface_goldens.rs`** — one page of each format
  these paths synthesise, held byte for byte as a reviewed-golden surface in
  both builds and listed unreviewed until a person reads it against its
  clause: `html-page`, a heading, a paragraph with bold and italic words and a
  row of bordered cells (HTML 15.3); `markdown-page`, a heading, a paragraph
  with emphasis and an ordered list (CommonMark 0.31.2); `fb2-page`, a
  section's title, an epigraph and a paragraph (FictionBook 2.1's schema);
  and `svg-page`, a gradient-filled rounded rectangle, a stroked circle, a
  dashed curve and a line of text (SVG 1.1). Each is laid out at a box and
  base size of the test's own and draws its text from the test's own face
  through `OpenOptions::fonts`, which every build asks first, so one golden
  serves both builds.
- **`crates/tinker-pdf-xml/tests/selectedcontent.rs`** — a customizable `<select>`
  beside html5lib's four trees of one: which option is selected, by its own
  attributes, its group's and its select's, where a table or a misnested tag moved it
  as well; which `<selectedcontent>` is a copy of which select, what of an option is
  not copied, and the copies held to the caps of a clone.
- **`crates/tinker-pdf-xml/tests/html5lib.rs`** and
  **`crates/tinker-pdf-xml/src/html/suite.rs`** — the HTML parser held to
  html5lib's tree-construction and tokenizer tests, vendored at the last
  commit that holds both (THIRDPARTY.md), compared exactly: every tree but
  those `NOT_PASSING` names as a list with their reasons, every tokenizer run
  (runs holding a lone surrogate, which a Rust string cannot, are not
  attempted, and nor are `xmlViolation.test`'s, counted by name, which expect
  a parser coercing its output to an XML infoset, §13.2.9), and every encoding
  test, through `parse_bytes`'s prescan and change of encoding. `tests/html.rs`
  beside them
  crosses each cap at its shipped value — the token cap by
  reopened formatting elements, fifty kilobytes asking for a million nodes,
  and by the attributes they copy; the attribute cap by merged `<html>` and
  `<body>` tags; the clone cap by one hundred-kilobyte value reopened seven
  hundred times — holds the tree builder's moves linear in a parent's
  children, fostered text included, and Noah's Ark linear in a tag's
  attributes (and `src/html/tree.rs`'s unit tests count the steps of each,
  with a merge into `<html>` or `<body>` costing its own tag's attributes,
  so that a quadratic loop fails rather than slows), and holds the §13.2.3
  decoding order — the XML declaration and
  UTF-16's `<?x` past a prescan with no `<meta>`, a `<meta>` the bytes end
  inside naming nothing, a `<meta>` past the prescan read while parsing;
  `hostile_input.rs`'s
  `mutated_tag_soup_never_panics_the_html_parser` and
  `fuzz/fuzz_targets/html.rs` hold the tree to being a tree.
- **`crates/tinker-pdf-xml/tests/legacy_decoders.rs`** and
  **`crates/tinker-pdf-xml/tests/encode_indexes.rs`** — the multi-byte decoders that
  are there, of Shift_JIS, EUC-KR, Big5, gb18030 and GBK, which no reader of a file
  asks: held to the tests that go with the Encoding Standard, vendored with their
  licence (THIRDPARTY.md) — every character of its pages of them, by itself and where
  it stands, every sequence of its pages of errors, and every sequence and range of
  its two GB tests — and each to the whole of its index.
- **`crates/tinker-pdf-xml/tests/complexity.rs`** — the tree builder held to
  [resource exhaustion](../design/resource-exhaustion.md)'s size-scaling law
  through `html::parse_counted`, the count `src/html/tree.rs`'s unit tests
  hold to the input's length: the work of markup at four times a size is at
  most 4.4 times the work at that size, for more paragraphs each reopening the
  formatting elements a paragraph left open, more elements and more runs of
  text fostered out of a table, and tables nested deeper. Each tree is the one
  the standard builds, and the one the uncounted door builds.
- **`crates/tinker-pdf/tests/commonmark_spec.rs`** — the Markdown reader held
  to CommonMark 0.31.2's examples, compared exactly, over a `spec.txt`
  fetched at its pinned tag and SHA-256 by `tests/commonmark/fetch-spec.sh`
  (CC-BY-SA 4.0, so never committed); it also asserts it reads the same
  examples the tag's `spec_tests.py --dump-tests` writes as `spec.json`, by a
  recorded fingerprint. It holds a counted floor of exact passes (`PASSING`)
  and every section but the entity one whole (`WHOLE_SECTIONS`); a local run
  that proves a change to the reader prints its `RAN`
  banner. `tests/markdown.rs` runs on every `cargo test`: reader answers worked
  out from the rules, a Markdown document pixel for pixel the XHTML it
  translates to, raw HTML and malformed UTF-8 counted, a `<math>` kept out of
  the raw HTML in every place one may stand, and both caps fired.
  `hostile_input.rs` sweeps the shapes that make a CommonMark reader
  quadratic at a size where one would hang, and holds the translation's XHTML
  to being XML; `fuzz/fuzz_targets/markdown.rs` is the deep version.
- **`crates/tinker-pdf/tests/streaming_determinism.rs`** — ruling 4 over a byte
  source. Every fixture, linearized ones included, renders identically from a
  buffer, from a slice source and from one answering a byte at a time.
- **Determinism** — the render fingerprints and document byte-hashes of
  `determinism.rs` all pass through `Document::open` first, so a change to
  opening moves them ([determinism](determinism.md)).
