# Writing

Two shapes of output, and the difference is the point. A **full rewrite**
emits every object afresh — the path that compacts, garbage-collects,
re-compresses, encrypts or linearizes a document. An **incremental update**
appends: the original bytes survive byte-for-byte as a prefix and only the
changed objects follow, with a new cross-reference section chained to the
old one — the only way to modify a signed document without breaking the
signature over it. Everything that produces a PDF goes through this one
serializer: `DocumentEditor::save`, `DocumentBuilder::finish`, and the
container conversions built on the builder.

## What it does

**Serializing.** Every object form of 7.3 is written: names with `#xx`
escapes where a byte demands one (7.3.5), literal strings escaping only
what they must (7.3.4.2), reals without exponents — which PDF output does
not allow — and dictionaries in insertion order. A stream's `/Length` is
computed from the bytes actually written (7.3.8.2), never trusted from the
dictionary. A rewrite opens with the header of the version it is of and the
four-byte binary marker of 7.5.2, and nesting past the depth limit degrades to
`null` rather than overflowing the stack.

**The version** a rewrite declares is `WriteOptions::version`, 1.7 by default,
for a document that says it is of none that is later. One that does, by its header
(7.5.2) or by its catalog's `/Version` (7.7.2), is declared as of that one: what
the version brought is in the file still, and its text strings are encoded for it.
The catalog says no earlier one then either, where it says one; in any other file
what it says is as it came
(`a_rewrite_declares_no_earlier_version_than_the_document`). A coding that extends a
version raises both to it, below, and an update changes neither.

**Numbers.** A real is written to six decimals, or to fifteen significant
digits where those are more: the digits a double keeps of every decimal, so a
number a file states in as many is written as the file states it and reads back
as the same real, whatever its magnitude. A number this engine works out has
digits nobody stated, and is taken to six decimals first, a millionth of a unit
of user space. `DocumentBuilder::finish` does that for everything it writes but
a placed page, whose objects keep the numbers their document states
(`a_placed_page_keeps_its_numbers`). The editor does it as an object is put: a
real the object already held, or the object it is a recorded copy of holds, is
the file's and stays, and any other is rounded; the objects of an imported page,
of one made a form and of one parted from its double, the resources
`add_resource` copies onto a page, and the entries of a tree that is written
afresh to hold one more destination or attachment keep all of theirs. So a font
matrix's `0.00048828125` and a position on the earth come through a rewrite, an
update, an object stream and a linearized layout unchanged, beside an edit's own
`0.333333` (`edit::tests::a_save_keeps_the_numbers_a_file_states`,
`an_edits_own_numbers_take_six_decimals`, and `editor_structures.rs`'s
`a_destination_added_leaves_the_others_as_they_are_stated`).

**Full rewrite.** Every reachable revision of the document is flattened and
re-emitted. Garbage collection (`WriteOptions::garbage_collect`) is opt-in
mark-and-sweep from the trailer, walking every key of every reachable object
with no schema — and it is *off* by default, because a rewrite serializes
everything. A redaction does not inherit from the flag that what it took out is
in no object left behind: it overwrites what it cuts in place, and from then on
every save of its editor, an update as well, leaves out the objects that nothing
in the document leads to ([editing](editing.md)). What is not serialized is what
the source was written in: its object streams (7.5.7) and cross-reference
streams (7.5.8) hold everything that lay in them as it was before any edit, and
a rewrite has none of them as they were
(`edit::tests::a_rewrite_leaves_the_containers_of_its_file_behind`). Every
object is at generation zero, whatever it was at, and a reference to it says so
(7.3.10). The parameter dictionary of a file that was linearized says nothing
true of the new one, and is written empty
(`a_layout_that_is_gone_is_not_packed`).

The cross-reference is a classic table (7.5.4) with contiguous subsections and
exactly-twenty-byte entries; with `object_streams` on, eligible non-stream
objects pack into an `/ObjStm` container (7.5.7) and the file switches to a
cross-reference stream (7.5.8), whose dictionary then carries the trailer
entries itself — such a file has no `trailer` keyword at all (7.5.8.2). One
container takes them all until it holds as many objects as the two bytes number
that an entry states a place in it with, or half the bytes this engine decodes
of one stream; the rest go into further ones, and an object past those bytes by
itself into none (`more_objects_than_one_container_numbers_are_all_found`). An
entry's offset is four bytes, and wider in a file they do not reach across. A
classic table's is ten digits, so a file that runs past them, a rewrite or an
update, has a cross-reference stream whatever was asked for
(`an_update_past_ten_digits_is_placed_by_a_stream`). What a write adds to the
document's own objects, its containers, its cross-reference stream and its
`/Encrypt` dictionary, is numbered past the highest of them. Where an object has
one of the last numbers that thirty-two bits hold, which is what this engine
reads one into, that is in the widest run of numbers that no object has
(`what_a_write_adds_beside_the_last_numbers_has_its_own`). The trailer `/Size`
is one more than the highest object number *in the file*, containers and the
`/Encrypt` dictionary included (7.5.5 Table 15).

**Which objects lie in object streams.** Two options say it between them, on a
rewrite. An update reads neither, and leaves the object streams of its file where
they are; a file laid out for its first page has none.

| `object_streams` | `keep_object_streams` | The file has |
| --- | --- | --- |
| off | off | none, the default, whatever the one it is made from had |
| on | off | every object that can be in one, packed anew |
| off | on | the object streams of the one it is made from; what came in none is by itself |
| on | on | the same streams, and what came in none packed into others |

A stream that is kept has the number it had, and its objects in the order it had
them. It is written anew all the same: compressed where the save compresses, and
saying nothing of a stream that it extends. An object is known by its number. One
that was changed stays in its stream; one that is new came in none. A stream that has
one object left has that one, and one that has none left is not written. An object
that can be in none any more is written by itself: one that an edit made a stream,
and the catalog of a file that is to declare an extension, which a reader has to
find without its filter. What a stream has more than a container takes goes into
another under a new number, and so does the whole of one whose own number an edit
gave to an object
(`crates/tinker-pdf-cos/tests/object_streams.rs`).

**A document with no catalog.** Table 15 makes `/Root` a required reference
to the catalog, and 7.7.2's catalog names the page tree. A damaged file can
leave its document with none: a trailer naming an object the repair scanner
never found (a catalog whose header it could not read), one the document
reads as null, or no root at all. Written as it stands, such a trailer would
name a root no table places, and a reader would rescan the file for one.
The editor's save — a rewrite, and an incremental update of a document the
scanner rebuilt, whose section is the file's only table — writes a catalog
of its own in its place, `<< /Type /Catalog /Pages p >>` over a page tree of
no pages, which is what the document reads: at the number the trailer names
where it names one under generation zero, at new numbers otherwise
(`edit::tests::a_save_of_a_document_with_no_catalog_writes_an_empty_one`). A
root the document reads as anything else is its catalog, whatever it says
about itself, and is copied through.

**Incremental update.** The output starts with the original, byte for byte —
asserted by tests, not assumed — with the appended section opening on its own
newline (7.5.6). Only the changed objects are written, followed by a classic
cross-reference section covering exactly them, so the table stays small. Each is
written at the generation the document has it at, which is what everything that
did not change refers to it by, and its row, the references of the other changed
objects and the key it is sealed with where that is one of its own (7.6.2) have
it at the same (`tests/generations.rs`). An update of nothing is a section that
changes nothing, but for one of a document rolled back to a revision, which is
the revision's bytes ([editing](editing.md)). `/Prev` names the previous
cross-reference *section's* offset (7.5.5 Table 15). What the trailer before it
says of its own section alone is not said again, by an update or a rewrite: an
`/XRefStm` that a hybrid file's last section names (7.5.8.4) would be read after
the update's table and before the one that an earlier update appended, and a
cross-reference stream's `/W`, `/Index` and `/Length` say nothing of a table
(`tests/reopen.rs`). A document the repair scanner rebuilt has no section that
states its objects — its objects are where the scan found them, and the tables
it was opened over, if any, were discarded — so the editor's update of one is
the file's only table (7.5.4): it names no `/Prev`, rather than a `/Prev 0`
sending every reader to byte zero or a `/Prev` to a discarded section, states
every object it leaves alone where the scan found it, under the generation its
header gives, and writes out each member of an object stream, which a classic
table cannot place. Stating only what changed would leave every other object
unreachable to a reader that trusts the table. `DocumentEditor::save`,
`save_update` and the signer write that one section
(`edit::tests::an_update_over_a_rescanned_document_states_every_object`); the
lower-level `write::incremental_update` writes the objects it is handed and
chains to the offset it is given. `/Size` can only go up: the changed set's own
maximum never clobbers the file's. An incremental update to a linearized file
de-linearizes it by nature — the parameter dictionary goes stale — which is
documented, not errored.

*The section alone.* `write::update_section` writes what an incremental
update appends without the original: it is handed the original's length and
whether its last byte is a newline (`write::Prefix`, which
`CosDocument::prefix` reads from the last byte, so a streamed document asks
its source for one byte), and every offset it writes is that length plus its
own place. `incremental_update` is the original followed by that section,
joined once; `DocumentEditor::save_update` hands back the section of the save
`DocumentEditor::save` writes incrementally, so the document's bytes followed
by it are that save, byte for byte. A signature's placeholder is reserved in
the section with its offsets in the whole file, which is joined once because
the digest covers it.

An update to an **encrypted** document is sealed with that document's own key
(7.6.2). It has to be: the appended objects sit under a trailer whose
`/Encrypt` still stands, so they must speak whatever the original file speaks —
RC4, AES-128 or AES-256, with the per-object key derivation of Algorithm 1
where the revision calls for it — and not a scheme this writer would rather
use. The key is the one authentication produced, carried on the document for
this single purpose; a document that was never authenticated has none and
writes in the clear, which is correct because it was never encrypted.
Initialisation vectors are derived from the file key and the object's identity
rather than drawn from a random source, so the same edit writes the same bytes
on every target (ruling 4) and `wasm32-unknown-unknown` needs no RNG. `/ID[0]`
survives the revision, as 14.4 requires.

**Compression.** `WriteOptions::compress` deflates streams through the
project's own encoder and records `/FlateDecode`, or codes them with what
`WriteOptions::coding` names instead. Two hard rules: a stream
that already declares a `/Filter` is handed through untouched, unless the save
is asked to undo filters, below — that is a
contract, not an optimisation, since pass-through image data depends on its
declared filter still describing its bytes — and a result no smaller than
the input is discarded, so an already-compressed image never grows. A stream
compressed here loses any `/DecodeParms` it carried: with no `/Filter` they
described nothing (7.3.8.2), and would be read as the new filter's. A
`/Type /Metadata` stream that has no filter is given none: a packet scanner
reads XMP from the raw bytes without decoding PDF filters, and ISO 19005 forbids
a filter on one, so `compress` does not reach it — the editor's
`set_xmp_metadata` relies on that ([editing](editing.md)). The
object-stream container is compressed whenever compression is on at all;
a cross-reference stream never is, because a reader finds it by offset
before it knows anything about filters.

How far Flate looks for what it has written before is `WriteOptions::effort`, a
`DeflateLevel` ([filters](filters.md)): `Ratio` by default, `Fast` where the
save is waited for, and `Dense` for a file that is kept, or sent more often than
it is written. Every stream a save deflates is deflated with it: the containers,
what an update or a signature appends, and the images a policy has coded in
Flate (`every_stream_a_save_deflates_takes_its_effort`).

**Brotli, where it is asked for.** `WriteOptions::coding` is
`StreamCoding::Flate` by default, and `StreamCoding::Brotli(BrotliLevel)` has a
rewrite code its streams as `/BrotliDecode`, each one RFC 7932 stream from the
project's own encoder ([filters](filters.md)). That filter is the PDF
Association's extension of PDF 2.0 and in no edition of ISO 32000, so
**opening the result takes a reader that has it.** A reader without it finds
the cross-reference, the catalog and what the file says of itself, and nothing
of a stream coded so: a page's content, an embedded font, the objects packed
in a container. The format offers it nothing in their place. PDF/A admits no
such filter either, so a document that claims PDF/A no longer conforms once a
stream of it is coded so, and this engine's validator says so.

A document that uses an extension declares it (7.12), and the writer does it
where a stream is Brotli's, coded by this rewrite or carried through it with
the filter it came with. The catalog's `/Extensions` takes the entry the
extension's specification gives — under `/PDFa`, `/BaseVersion /2.0`,
`/ExtensionLevel 1` and `/ExtensionRevision (2026)` — beside whatever other
developers' entries it holds, once, all of it direct objects. 7.12.3 has the
version an extension extends no later than the document's, so the header, and
a catalog's `/Version`, are raised to 2.0 where they state an earlier one. The
catalog is written after the streams, when it is known whether one was coded,
and never inside the object-stream container, which is coded itself. A rewrite
that finds nothing worth coding declares nothing and is of the version it is of
without. What Brotli saves over Flate on the documents this repository
commits, at each level, is `crates/tinker-pdf/tests/brotli_savings.tsv`,
beside the test that writes it.

**Filters undone, where it is asked for.** `WriteOptions::undo_filters` takes
off the filters that the streams come with (7.4), of every stream the save
writes: all of a rewrite's, and what an update or a signature appends. Alone it
decompresses the file, so that what is in it can be read there: a stream is its
data as it is, with no `/Filter` and no `/DecodeParms`, and the containers and
the cross-reference stream a save adds have none either.

With `compress` on it compresses the file anew, by the coding and the effort
asked for, and each stream takes the shortest of the forms it has: its data
coded; where the filter it came with predicts, the rows that the predictor made
of the data (Table 10), coded under the same predictor; its data as it is; and
what it came as, which stays where none of the others is shorter. What the
dictionary says of the filters is counted, and so are the digits a file that is
text takes. The filter goes where the ones it replaces were: ahead of an image
codec, whose bytes are coded again where they came so and nowhere else. A
`/Metadata` stream that came with a filter may be given one, since a tool that
reads no PDF could not find its packet before; one that came with none gets none
(`a_stream_coded_anew_takes_its_shortest_form`, `recompression_and_effort`).

So a file that Flate coded is coded with Brotli wherever that is shorter, under
the predictors that `/BrotliDecode` takes as `/FlateDecode` does
(`brotli_recompression`). The other way about no stream keeps Brotli, though
most are longer for it: a save that codes with Flate is asked for a file that
every reader has the filters of (`a_stream_coded_anew_is_coded_as_asked`).

A stream is its data where a decode says all of it. One stays as it came, with
its filters, its parameters and its bytes, where a filter is none this build
has, where what a filter leaves is not all of the data or is a guess at some of
it, and where the data is in a file of its own (7.3.8.2)
(`a_save_that_undoes_filters_leaves_the_data`). No stream fails the save for it.
`Saved::filters` names each one that has still a filter which was to go, by its
number in the document that was saved, with a `KeptStreamReason`: damage, and
what of it by the names a page's image gives it; a filter that is not known, one
given what describes no data, or one behind an image codec; more filters than
are read of one stream; data in another file, or sealed with a key the document
was not opened with; more data than one stream or one save may come to; and of
an image that stays in its codec, why (`a_bad_stream_is_kept_and_warned`,
`a_stream_that_keeps_its_filters_says_why`). The containers and the
cross-reference streams of the file a save is made from are in no rewrite, so
nothing is said of one. In a file that is encrypted a `/Crypt` filter stays, for
it says that its stream is in the clear, and stands first as 7.4.10 has it; in
one that is not it says nothing and goes.

An image codec codes samples, and to write those takes a reader of images, which
`tinker-pdf-cos` has not: `DocumentEditor::save` undoes the filters before a
codec and leaves the codec. `write::save` has the reader, and a save that
decompresses writes each image that a codec coded as its samples, the dictionary
saying what the codec said of them, as a recoding does: "Whatever codec stored
it", below, has what that is, and which draws of it ask a codec for more than its
samples. An image stays in its codec where a recoding would leave it whole
because no stream says of its samples what the codec does, and in a save that
compresses, where the codec is the shorter.

Undoing adds no more to a file than `limits::MAX_UNDONE_BYTES`, for a few
kilobytes may be a hundred megabytes of data and a file has as many streams of
that kind as it likes. What there is room for is settled in the order the
objects are written, whatever the threads: a stream that would add more than is
left stays as it came, and one after it that adds less is undone
(`what_undoing_adds_to_a_file_is_bounded`,
`images_are_undone_while_there_is_room_for_their_samples`).

**By what a stream is for.** `WriteOptions::roles` names the streams that
`compress` and `undo_filters` are of: the programs of fonts, images, and every
other, all of them by default. One of another role is written with the filters
it came with, or with none, the containers a save makes of its own among them.
A font's program is what a font descriptor names (Table 126), wherever in the
document that is, so an update of some roles alone reads all of it, where one of
every role reads what it writes. An image says that it is one, but for a page's
thumbnail and what JBIG2 images share, which are images too for what names them
(`compress_by_role`, `an_update_compresses_by_role`).

**A file that is text, where it is asked for.** `WriteOptions::armour` writes
ASCII alone, for a channel that passes on nothing else: a stream that is not
text as the hexadecimal digits of its bytes, sixty-four a line, behind
`/ASCIIHexDecode` (7.4.2) ahead of the filters it has, and a string that is not
text in digits too (7.3.4.3), the containers and the cross-reference stream
among them. What is text already stays as it is, and beside `undo_filters` that
is most of a file. Two things are left: 7.5.2's comment after the header, whose
four bytes are above 127 to have a file moved as binary data, and a metadata
stream that has no filter, which is there for tools that read no PDF (14.3.2)
(`a_save_as_text_is_ascii`, `metadata_in_the_clear_is_not_put_in_digits`). In a
file that is encrypted nothing is put in digits: the cipher's bytes stand
outside every filter (7.6.2) and are no text whatever they are made of.

**How the objects are spelled.** `WriteOptions::syntax` lays out the text of
each object in one of four ways, which read back as the same objects.
`ObjectSyntax::Plain`, the default, has an object on one line, a space before
the value of each key and between the items of an array. `Pretty` is for people
to read: each entry of a dictionary is on a line of its own, indented by two
spaces for each level it is deep, to the sixteenth, and an array fills as many
lines of seventy-eight characters as it takes. `Compact` has white space only
where two tokens would read as one without it (7.2.3), and no zero before the
point of a real below one (7.3.3). `Line` is for tools that take a file line by
line, and for a file that is to be edited: an object is on one line from its
number to its `endobj`, whatever is in it, with a space before each entry of a
dictionary, and the data of a stream stands between the line that ends in
`stream` and that of `endstream endobj`. A string is spelled as it came in all
of them, in hexadecimal digits or between parentheses; between those `Line` has
printable characters alone, and any other byte as an escape
(`each_syntax_lays_an_object_out_its_own_way`,
`every_syntax_reads_back_as_the_object_it_spells`,
`a_pretty_line_is_filled_and_no_more`, `a_line_has_no_byte_that_is_not_printed`).
The dictionaries of streams, trailers, the objects in a container and the
parameters of a linearized file are laid out so too. The lines that frame an
object are not but in `Line`, for ISO 19005 has each on its own, nor is the
dictionary of a signature, which is patched where it lies.

A real is written to fifteen digits, and one that is a whole number without a
point, so that it reads back as an integer. `Line` loses neither: a real has a
point there, and the fewest digits that read back as that very double. Those are
most often the fewest that tell it from every other, and where the reader makes
another of them, which rounds more than once what has more digits than a double
holds or is out of a page's range, they are looked for by reading them
(`a_line_has_every_digit_of_a_real`).

A compact file is never longer than one written by default. Two things would
have it so. Shorter text may come to more once it is coded, so a container that
is coded is made from both spellings and written from the one that comes to
less (`a_compact_container_takes_no_more_once_it_is_coded`). And the hint tables
of a linearized file state the length of each object in as many bits as the
lengths differ by, which is one more for all of them where only the least is
shorter: the writer counts what the tables take more and what the objects spare,
and lays the file out both ways where the one could be the greater
(`a_compact_file_is_not_longer_for_its_hint_tables`). `/ID` is made of the
objects as the default spells them, so it is the same in all four.

**What each object was.** With `WriteOptions::original_numbers` a comment after
each object says the number and the generation that it had in the file the
document was read from, `endobj % was 12 3`. A rewrite has every object at
generation zero, and a linearized one gives each another number. Nothing is said
of an object that an edit added, of the writer's own, or of one in an object
stream, where only the objects themselves have a place (7.5.7).

**The normalised form** is the one in which a file is read, searched, compared and
edited as text. `WriteOptions::normalised()` are its options: every stream
decompressed (`undo_filters`), `ObjectSyntax::Line`, `original_numbers`, no object
stream, and the identifier kept. From the header to the cross-reference table
there is nothing but the lines of the objects and the data of the streams. Read
again, the file has the objects that the document had, each equal to the one it
was down to the last bit of a real, but for what the dictionary of a stream says
of how its data is stored; and written so once more it is the same file. That is
held over every committed document, and over one made of what is easily mistaken
for something else: strings and data that look like comments and like the end of
an object, streams with a filter that nothing undoes, which keep it, objects that
came in object streams, and an encrypted file, which is written in the clear
(`every_committed_document_is_the_same_objects_a_line_each`,
`what_is_easily_mistaken_reads_again_as_it_was`,
`a_line_says_all_that_there_is`). It is a form to work on, and no archival one:
ISO 19005 has the words that frame an object on lines of their own.

**Metadata as it came, where it is asked for.** `WriteOptions::verbatim_metadata`
leaves the document's metadata as it is, for a file whose metadata is evidence
of something, or has a digest elsewhere. Every metadata stream (14.3.2), the one
the catalog names and those of pages, images and fonts, has the filters and the
bytes it came with whatever the save asks of streams, and deduplication merges
one with nothing but its own bytes over again. The information dictionary
(14.3.3) is written in the text that the document spells it with, comments and
white space and all, and so are the dictionaries of those streams, in an object
of their own or in a container. It goes before `armour`: a file that is text has
the bytes of its metadata in it.

The text stands as long as what is written is what it says. A dictionary is
spelled as the rest are where that is not so: one that was edited, one whose
references the file numbers otherwise, one of a stream that states its length
wrongly or by reference, one with a string that is sealed, in the document or in
the file, and one that takes a repair to read. An encrypted file seals its
metadata with everything else (`metadata_untouched_and_id_choices`).

**What the file is known by.** The trailer's `/ID` is two strings, the first the
document's through all its revisions and the second each revision's own (14.4).
`WriteOptions::identifier` says what a save makes of them.
`FileIdentifier::Revised`, the default, keeps the first and makes the second.
One that is made is a hash of what is written, and of no clock and no path, so a
document saved twice by the same options is one file, on every target
([determinism](determinism.md)). `Kept` keeps both, for a file that is to pass for
the one it was made from; and `Regenerated` makes both, as 14.4 has a file first
written, which is a document that owes nothing to the one it came from. An
update leaves the first in every case, since the document's encryption may be
made of it, and a string there is none of is made in every case. An encrypted
rewrite makes both by default, for [the reason encryption gives](encryption.md);
`Kept` keeps them there too.

`Static` is for tests that hold two files to each other but for what they are known
by. Both strings are `FileIdentifier::STATIC` then, the sixteen characters
`tinker-pdf/fixed`, whatever the document says and whatever it was known by: every
file written so has the one identifier, which is there to tell documents apart, so
none is to be handed on
(`each_write_switch_is_the_same_bytes_on_every_target`).

**How a stream ends.** 7.3.8.1 has it that there should be an end of line after the
data of a stream and before `endstream`, which `/Length` does not count, and ISO
19005 that there has to be. Every stream a save writes has one.
`WriteOptions::newline_before_endstream` set to false leaves it out, of the containers,
the cross-reference stream and a hint stream too, for a file a byte shorter by each,
which reads the same (`every_stream_ends_as_it_is_asked_to`).

**Compression on the pool, when asked.** `WriteOptions::parallelism` is
`Parallelism::Serial` by default, and each object is compressed and written in
turn. With `Threads(n)` and `compress` on, the writer compresses the streams
an output carries on the engine's own pool (`tinker-pdf-pool`) a window at a
time — eight streams a worker, each deflated alone into a pre-sized slot of
its own — and then serialises the window's objects in their order as the
serial writer does, so a rewrite holds one window's compressed streams beside
the file and no more. A rewrite, an incremental update and the object-stream
container, built before the loose objects are written and compressed beside
them, take that path; the linearized layout, which holds every serialised
object to measure its offsets, compresses all of its streams before it lays
the file out. Encryption stays after compression and in object order, so
every IV and every ciphertext, like every other byte, is the serial writer's
at any thread count; a write that compresses nothing is the serial one.
`crates/tinker-pdf-cos/tests/parallel_save.rs`'s
`saves_on_2_3_4_and_7_threads_are_the_serial_bytes` holds a rewrite, one
packing objects, a linearized one — each encrypted and not — an incremental
update to a plain file and to one sealed under its own key, and a rewrite that
collects garbage and merges streams to that, and `write.rs`'s
`compression_on_four_threads_runs_on_no_caller_thread` counts every stream of
a four-thread write made ready on a worker.

**Cost is the object count, never the object numbering.** Both tables are
written in subsections — the classic one by its `first count` runs (7.5.4),
the stream by `/Index` (7.5.8.2 Table 17) — so a file holding four objects
writes four entries whatever it numbered them. That is not a size
optimisation: a file of four objects may number the last of them
`2147483647`, and a rewrite that walked the range rather than the objects
would make two thousand million lookups. The rewrite path enumerates the
cross-reference table's own entries for the same reason, and the reader
bounds this shape (`limits::MAX_XREF_SLOTS`).

**Stream deduplication.** `WriteOptions::deduplicate_streams` merges
identical streams into one object on a rewrite, after garbage collection, and
**identical means identical**: equal dictionaries — every key and value in
order, `/Length` aside since the writer computes it — and equal content,
compared byte for byte. A hash only puts streams in buckets worth comparing;
it never decides a merge, because a wrong merge is not a bigger file but one
font drawn with another's program and nothing in the output saying so.
**Equal encodings merge undecoded**: streams are bucketed by their
dictionary's bytes, which carry the filter chain, and by the length and the
XXH64 of their stored bytes, and two whose stored bytes are equal are one
stream without a decode — a face imported with every page of a merge is
merged without running its chain once. **Differing encodings under one
dictionary are compared decoded**, so two encodings of one content merge:
ruling 23's answer to H-137 keeps those merges, at the price of a decode of
each stream whose dictionary another shares under a different encoding,
every page's content stream of a merge among them. Each such stream is
decoded at most once a save, counted on the save's `Stats`, and its decoded
bytes kept until the pass ends; a byte-identical copy merges without a
decode, and no other stream is decoded. A decode that is not exact — a filter
this build cannot run, an image codec the chain stops at, a decode that
warned or hit the output cap — compares the stored bytes under a
different tag instead, so a damaged stream that decodes to the same prefix as
another is never taken for it. Every reference to a duplicate, the trailer's
included, is pointed at the survivor (the lowest-numbered), and the pass
repeats to a fixed point, since merging two images can make the two forms that
drew them equal. Only streams are candidates, so nothing whose object number
is its identity — a page, an annotation, an optional content group, a
structure element, a signature dictionary — can be merged; among streams a
cross-reference or object stream and one an `/OBJR` names (14.7.5.3) are held
apart. Off by default, because it decodes each stream whose dictionary
another shares under a different encoding to compare it, and a file whose
streams all differ pays that for nothing; ignored on an incremental update,
which appends and must not rewrite what a signature's revision covers.
`DocumentEditor::import_page` copies a shared resource per import, where
`graft_page` shares it ([editing](editing.md)), and this
pass merges the copies **only where
every object the copies' dictionaries name is a stream or is direct**. A copy
whose dictionary names an indirect object that is not a stream — an indirect
`/ColorSpace`, `/DecodeParms` or `[/ICCBased …]` array — has that object
copied afresh with it per import, the two dictionaries name two different
objects, and no pass merges a non-stream to make them equal: two imports of
such an image stay two images, where the same image with its `/ColorSpace`
written directly becomes one.

**Encrypt-on-save.** `WriteOptions::encryption` encrypts a rewrite at R6
(AES-256): every string and every stream (7.6.2), each under an
initialisation vector derived from the file key and object number so
identical plaintexts never encrypt identically; ciphertext strings are
written in hex form. The caller supplies 48 bytes of entropy — the 32-byte
file key and two 8-byte salts — because the engine links no random number
generator ([encryption](encryption.md)). The key is expanded once for the
save, and the streams are sealed a window at a time — eight streams written
serially, the pool's window on threads — side by side through the AES core, a
stream a lane; each stream's bytes are what sealing it alone writes, so the
file is the same bytes whichever way it is written. An update to a file
sealed under `/AESV3` seals its streams the same way under that file's key,
and one under RC4 or `/AESV2` an object at a time.
`WriteOptions::legacy_encryption` encrypts at R2, R3 or R4 instead, for a
reader that knows no newer one: nothing else asks for them, and `Saved` says
what is weak about the one that was written. The `/Encrypt` dictionary and the
cross-reference stream stay in the clear (7.6.1). A rewrite of an opened
encrypted document *without* either option decrypts on the way through and
drops `/Encrypt`, because carrying it forward over plaintext would make
every reader decrypt clear bytes into garbage.

**Linearization.** `WriteOptions::linearize` lays the file out per
Annex F: parameter dictionary first, a cross-reference table for page
one's objects ahead of them, the document-level objects, the primary hint
stream, the first page's objects as one consecutive run led by its page
object, the remaining pages, shared objects, and the main table at the
end (F.3.1). A page's objects are what it refers to, to whatever depth, but
for the pages its links lead to and the tree above it (F.3.6;
`a_page_is_laid_out_without_those_it_links_to`). The hint stream carries the
two required tables — page-offset (F.4.1) and shared-object (F.4.2) — packed
by column with per-run byte padding; the optional generic tables are omitted,
which F.4 permits. There is no patching pass: the parameter dictionary's
integers are written to a fixed width, a classic table's length follows from
its entry count, and the hint tables' bit widths derive from counts and
lengths, so every offset is known before a byte is emitted. `/E` is the end
of the first-page section and `/T` the offset of the main table's first
entry. Hints are advisory and most viewers ignore them; the practical win is
HTTP range serving.

The hint tables say of a page what holds of the run of objects that its own
begins (F.4.1), so a file laid out so has a page at one place. A document may
list one page at several (7.7.3), and a save then gives each place after the
first a page of its own, as `DocumentEditor::part_page` does: with the same
content and resources, and with annotations of its own
(`a_page_at_several_places_is_laid_out_at_each`). The editor that is saved keeps
the one it has.

**The numbering is F.3.1's and not this writer's convenience.** Parts 7, 8
and 9 — the remaining pages, the shared objects, everything no page
reaches — are numbered sequentially starting at 1, which is what makes
Table F.4 item 1's *the first object of the second page shall have an
object number of 1* true by construction. Everything the head of the file
must resolve without the tail is numbered after them, as one contiguous
range: part 2, the `/Encrypt` dictionary, part 4, part 6, and last of all
the primary hint stream, which F.3.6 gives *the last object number in the
file* whatever its physical position. Contiguous because the first-page
cross-reference section covers all of it with a single subsection, and
7.5.4 makes a subsection a range — so that section starts at the parameter
dictionary's own number, carries no object-0 entry and marks nothing free.
The file's free head lives in the main section, which is also where Table
F.1 item 6's `/T` points.

It **combines with encryption**: each object is encrypted as it is
serialised and the layout measured from the ciphertext, so the padding
AES-CBC adds is inside every offset the file declares. The `/Encrypt`
dictionary takes the number immediately after the parameter dictionary's,
which keeps it inside the head group — a number outside it would leave the
front trailer's `/Encrypt N 0 R` resolvable only through `/Prev`, and that
is a tail read before a streaming reader can decrypt anything at all. The
parameter dictionary stays clear, sound because it contains no strings,
which a test asserts rather than assumes.

**A file written as it is made.** `write::SinkWriter`, in `tinker-pdf-cos`, writes a
document to a `std::io::Write` an object at a time: each goes out as it is handed over,
under the number it is given and in whatever order they come, and `finish(&trailer)` ends
the file with the table of where they are. What is kept of an object is where it begins,
a byte or two of most, so what is held in memory does not grow with what is written. An
object is spelled, coded and sealed by the functions a rewrite writes it with: for objects
that come in the order of their numbers the bytes are the rewrite's
(`the_sink_writer_matches_the_whole_writer`), and in another order the file has the same
objects and another identifier, which is a digest of them as they pass
(`objects_may_come_in_any_order`). Nothing is looked up, since what an object refers to may
be written already or not be there yet: a stream whose `/Filter` or `/DecodeParms` is an
object of its own is written with it as it is, put in no digits and sealed as one with no
filter of encryption, whoever hands it over having stated that filter in the stream's own
dictionary where it has one (7.4.10). A number is written once, and a second object under it
is an error that leaves the file as it was. A sink that fails is given nothing more, and each
call after that answers with an error of its kind
(`a_sink_that_failed_is_given_nothing_more`). A file longer than the ten digits of a classic
table reach has a cross-reference stream. The builder writes through it
([creation](creation.md), *A document written as it is built*).

**From the command line** `tpdf linearize` writes a file laid out so, and it and
`tpdf clean` have a flag for each of the fields above that say how the streams and
the objects of a file are written (`tools/tpdf/src/writing/saving.rs`):
`--decompress` is `undo_filters`, and `--compress` is `compress`, with `--coding
flate|brotli` and `--effort fast|ratio|dense` beside it, the effort that of
whichever coding is asked for. `--streams` is `roles`, one of `fonts`, `images` and
`others` or several, `--syntax plain|pretty|compact|line` is `syntax`,
`--original-numbers` is `original_numbers`, `--ascii` is
`armour`, `--no-newline-before-endstream` takes `newline_before_endstream` away,
`--keep-metadata` is `verbatim_metadata`, and `--identifier
revised|kept|regenerated|static` is `identifier`. `tpdf clean`, whose file is not laid out
for its first page, has `--object-streams` and `--keep-object-streams` too, by the
names of their fields. Each command writes what a save with
those fields does, to the byte
(`linearize_and_clean_write_the_bytes_the_facade_does_with_each_option`). A flag
that would say nothing, an effort where nothing is compressed, is refused
(`a_flag_that_would_say_nothing_is_refused`), and each stream that keeps the
filters it came with is printed with its reason
(`a_stream_that_keeps_its_filters_is_named`).

**A tagged document as semantic HTML.** `Document::accessible_html(&AccessibleHtmlOptions)`
writes a document from its structure tree (14.7, 14.8), as one HTML file with its pictures
in it (`crates/tinker-pdf/src/accessible_html.rs`). The tree is walked once, whole, and
its order is the order of the HTML: where the pages draw anything plays no part. What an
element holds is read as `Document::export` reads it, so a line's end is a space, or none
between two characters of a script that sets none, a word cut at a hyphen is one word, and
what a sequence or an element states for its text (14.9.4) stands for that
([content and text](content-and-text.md)). A document with no structure tree has nothing
to write, and is `AccessibleHtmlError::NotTagged`.

Each element is what says in HTML what its standard structure type does, after the role
map (`each_standard_structure_type_is_the_element_that_says_it`):

| Structure type | HTML |
| --- | --- |
| `Document`, `DocumentFragment`, `Part`, `Div` | `div` |
| `Art`, `Sect`, `Aside`, `BlockQuote`, `Index` | `article`, `section`, `aside`, `blockquote`, `section role="doc-index"` |
| `P`, `Title` | `p`, and `p class="Title"` |
| `H1` to `H6`, `H` | `h1` to `h6`; an `H` by the `Sect` elements round it |
| `H7` and further | `h6` with its level in `aria-level` |
| `TOC`, `TOCI` | `ul` in a `nav role="doc-toc"`, `li` |
| `L`, `LI`, `Lbl`, `LBody` | `ul`, `ol` or `dl` by its `ListNumbering`; `li`, `span class="Lbl"`, `div class="LBody"`, or `div`, `dt` and `dd` of a list of terms |
| `Table`, `THead`, `TBody`, `TFoot`, `TR`, `TH`, `TD`, `Caption` | `table`, `thead`, `tbody`, `tfoot`, `tr`, `th`, `td`, `caption` |
| `Figure` | `figure` with its picture, or an `img` in a text; its `Caption` is a `figcaption` |
| `Formula` | `math`, in a `span class="Formula"` |
| `Span`, `Quote`, `Code`, `Em`, `Strong` | `span`, `q`, `code`, `em`, `strong` |
| `Link` | `a` |
| `Ruby`, `RB`, `RT`, `RP` | `ruby`, its text, `rt`, `rp` |
| `Note`, `FENote` | `role="note"`, `role="doc-footnote"` |
| `Form` | a field that takes nothing: its role, its name and its state |
| `NonStruct` | none: what it holds is |
| `Private`, `Artifact` | left out |
| any other | a `div`, or a `span` in a text, with the type for its class |

An HTML parser ends a paragraph where a block begins, a heading where another does and a
link where another is, and takes what stands in a table and in no cell of it out of there.
So a paragraph that holds a list is a `div role="paragraph"`, a heading that holds
paragraphs a `div role="heading"` with its level, and so for whatever else holds a block; of
links in links the outer one is a link; and what is in a table or a list and in no cell or
item of it stands beside it (`an_element_that_holds_blocks_is_one_that_may`,
`a_table_has_its_header_cells_and_what_they_head`, `a_list_has_its_items_and_their_labels`).
Rows in no group and cells in no row have the ones that HTML wants. A list directly in a
list is of the item before it. Text that stands in no element of its own is a `div` for each
block of lines that it is drawn in.

A cell has its spans, a header cell what it heads (`Scope`) and its contents in short
(`Short`), and any cell the cells that it says head it, by identifiers of this writer's own.
A list whose items have labels has them as the document does and no marks of a reader's
own; one that has none is numbered as it says. The caption of a list is what the list is
called.

**A figure is the part of its page that it is on**, rendered at
`AccessibleHtmlOptions::figure_dpi`, whatever draws it: images, lines and letters together.
That is the box it states (`BBox`), or else what its sequences, the forms, the images and the
annotations that it holds draw there. It is a PNG, or a JPEG where a PNG makes it no smaller,
as with a photograph, and as large in the HTML as on the page
(`a_figure_is_the_part_of_its_page_that_it_is_on`). Its `alt` is the element's `Alt`, that of
a sequence in it, or its `ActualText`. With one, the letters in the figure are in its picture
and nowhere else; without, they are written after it, and
`AccessibleHtmlWarning::Undescribed` names the page. The texts of a figure that are elements
of their own, its caption first of all, are written in either case, and are in no picture of
it but one that they are all of. A figure that says nothing of itself and holds figures is
a group of them; an image that is in no figure is a picture by itself; a formula with no
letters is a picture as well. All the pictures together are held to
`AccessibleHtmlOptions::max_picture_bytes`, `MAX_ACCESSIBLE_PICTURE_BYTES` (512 MiB) or
less: past it, and where a figure is drawn nowhere, its words are there and no picture
(`the_pictures_of_a_document_have_a_budget`).

**What is said of an element is said in HTML**: its language as `lang`, and that of a part of
a text which says another as a `span` round it; what it is short for as an `abbr` with its
`title`; what it shows as `alt`, `aria-label` or `title`; the summary of a table as its
`title`. What an annotation says in words is the title of what it is on, or the text of a
`Link` or an `Annot` that nothing is drawn of. A field of the form has its alternate name and
its value, or whether it is marked, for its widget draws them and no content of the page does;
what a password field holds is not told; and an element of a form that is printed is told by
its `PrintField` attributes. A text of right-to-left letters among others says `dir="auto"`,
and a document of mostly those is read from the right (`dir="rtl"`), unless a `WritingMode`
says how. A `Code` that stands on lines of its own keeps them.

The place where each page's content begins is marked by an empty `span role="doc-pagebreak"`
with the page's label (12.4.2), which is where a link to that page goes.
`AccessibleHtmlOptions::page_marks` leaves out those that no link goes to.

**The layout attributes are CSS** (`accessible_html/styles.rs`), unless
`AccessibleHtmlOptions::styles` is off: every one of 14.8.5.4 that CSS has a property for,
stated by the element or by a class of the class map, and handed down as 14.8.5.3 has it. An
indent is from the area that the text is laid out in and a margin from the element round it,
so what is written is the difference. How a table says its cells are set is written on each
cell. Properties of CSS that an attribute object owned by `CSS-1.00`, `CSS-2.00` or the like
states by their own names come last, and so count
(`the_layout_attributes_are_the_style`).

**A document's text is never markup.** All of it is escaped, in elements and in attributes. A
style is made of this writer's own words and numbers; of CSS that a document states, only
properties that say how a text or a box looks are taken, with values of a few characters that
can neither end the attribute nor name anything. An address is written where its scheme is
`http`, `https`, `mailto`, `tel` or `ftp`, or where it has none: one that would be run is
`AccessibleHtmlWarning::AddressLeftOut`, and its text goes nowhere. A formula has the names of
MathML alone. And the file states a Content Security Policy by which nothing is fetched or run
for it (`a_documents_text_is_never_markup`, `a_link_goes_where_a_reader_may`).

What the pages draw and no element claims, and is no artifact, is not in the HTML, and
`UntaggedPage` and `Unclaimed` say so by page. Elements more than a hundred deep in one
another are written as their texts, for a reader of HTML goes no deeper than some hundreds
(`a_tree_as_deep_as_one_is_read_is_written`).

**Every format through one writer.** `PageWriter` (`crates/tinker-pdf/src/writers.rs`) writes
pages of a document in the format that it is asked for by name, and each format is driven in
the same way. `page(index)` is given the pages that are wanted, in the order they are wanted
in and as often as they are, and hands over what each adds to the files: bytes, and which
file they go to the end of. `finish` hands over the rest. The bytes are those of the format's
own call, which stays beside it (`each_format_writes_what_its_own_call_does`):

| Name | Its own call | Its files |
| --- | --- | --- |
| `png` | `Page::render`, `Bitmap::to_png` | one a page |
| `pbm` | `Page::render_bilevel`, `Bilevel::to_pbm` | one a page |
| `pgm`, `ppm`, `pam`, `pkm` | `Page::render`, `Bitmap::to_netpbm` | one a page |
| `svg` | `Page::to_svg` | one a page |
| `command-stream` | `Page::command_stream` | one a page |
| `page-xml` | `WordBoxes::page_xml` | one a page |
| `pwg` | `PwgRaster` | one, written as the pages come |
| `trace` | `TraceWriter` | one, as they come |
| `text` | `TextPage::plain_text` | one, as they come |
| `text-json`, `text-xml`, `text-html` | `TextWriter` | one, as they come |
| `layout-text` | `Document::layout_text_ranges` | one, once all have come |
| `markdown`, `chunks` | `Document::export`, with `Export::markdown` or `Chunks::to_json` | one, once all have come |
| `tables-csv`, `tables-json`, `tables-markdown`, `tables-html` | `Document::tables`, `TableWriter` | one, once all have come |
| `tsv`, `bbox-html`, `hocr`, `alto` | the call of that name of `WordBoxes` | one, once all have come |
| `accessible-html` | `Document::accessible_html` | one, once all have come |
| `pdf` | `write::save`, `Piece::save` or `write::save_archival` | one, once all have come |

`OutputFormat::all` lists them, each with the extension and the media type of its files and
whether each page is one, and `OutputFormat::named` finds one by its name, in capitals or not.
A format is a line of one table, `FORMATS`, which says what makes it: one that is written from
the picture of a page is that line, and the row of its own call in the tests.

`OutputOptions` holds the options of each of those calls. What a format says itself is not
read there: a page is drawn in grey for a `pgm` and in ink for a `pkm`, and the pages of
`ExportOptions` are those that are written. What is read of several pages together, the
tables and the text that go on over a page break, is read of each run of pages that follow on
one another in the document as they are written (`a_run_of_pages_is_read_as_one`). The
semantic HTML is of a whole document, and is refused for any other pages than all of them in
their order (`what_is_not_written_is_said_by_name`).

A `pdf` of all the pages in their order is the document as `write::save` writes it, and one of
other pages is a document of those alone, with nothing in it of the rest, as `Piece::save`
writes one ([editing](editing.md)). With `OutputOptions::archival` it is a PDF/A of that
profile, or it is not written (`a_document_is_an_archival_one_where_it_is_asked_for`).

A page of a `pwg` is drawn as `OutputOptions::pwg` has its header say: at its resolution, in
its samples, one bit by its screening as the page is drawn, and the plates of a device where
it has the type of one. Every second page is the back of a sheet, where there are two sides
(`a_page_of_pwg_raster_is_what_its_header_says`).

What a call says of its output comes with it, as `OutputPart::warnings`, and what a save did
as `OutputPart::saved` (`what_is_said_of_an_output_comes_through`). A page that is refused
leaves the file as it was, and the next one may be written
(`a_page_that_is_refused_changes_nothing`).

## API

Everything goes through the facade (ruling 11, [rulings](../rulings.md)):
`Document::editor()` hands back a `DocumentEditor`, and
`DocumentEditor::save(&WriteOptions) -> Vec<u8>` produces bytes — no I/O
traits in the core, because `wasm32-unknown-unknown` has no files.
`WriteOptions` carries `mode` (`WriteMode::Rewrite` or
`WriteMode::Incremental`), `linearize`, `version`, `object_streams`,
`keep_object_streams`,
`compress`, `coding` (`StreamCoding::Flate`), `effort` (`DeflateLevel::Ratio`),
`undo_filters`, `roles` (`StreamRoles::ALL`), `syntax`
(`ObjectSyntax::Plain`), `original_numbers`, `armour`, `newline_before_endstream` (on),
`verbatim_metadata`, `identifier`
(`FileIdentifier::Revised`), `encryption` (`Option<Encryption>`),
`legacy_encryption` (`Option<LegacyEncryption>`), `garbage_collect`,
`deduplicate_streams` and `parallelism` (`Parallelism::Serial`); the default is a plain rewrite on the calling thread
that compresses nothing and undoes nothing.

```rust
let doc = Document::open(bytes.clone())?;
let editor = doc.editor();
// ... edits ...
let saved = editor.save(&WriteOptions {
    mode: WriteMode::Incremental,
    ..WriteOptions::default()
});
assert!(saved.starts_with(&bytes)); // the prefix invariant, always
```

Encrypting or linearizing takes the same call with `encryption:
Some(Encryption { .. })` or `linearize: true` on a `Rewrite`
([encryption](encryption.md) shows the encrypted form).

**Two doors, and the second one subsets.** `DocumentEditor::save` above is
`tinker-pdf-cos`'s, and it writes every embedded font program through exactly
as it arrived. `tinker_pdf::write::save(&mut editor, &SaveOptions) -> Saved` is
the facade's, and it runs `subset::apply` first **unless asked not to** —
cutting every embedded program down to the glyphs the document still draws
([fonts](fonts.md), [editing](editing.md)). `SaveOptions` is `WriteOptions`
verbatim plus `fonts: FontPolicy`, whose default is `FontPolicy::Subset` —
`FontPolicy::Keep` is the other value and there is no third — `type1`,
`unify_fonts`, `standard_14`, `images`, `embed` and `content`, below, `stats`,
which counts the save's work, and `parallelism`, the threads the font pass's walk may
spend, handed to the writer in place of `WriteOptions::parallelism` where it
asks for any.

```rust
use tinker_pdf::write::{save, SaveOptions};

let mut editor = doc.editor();
// ... edits, a redaction, whatever ...
let saved = save(&mut editor, &SaveOptions::default());
if !saved.fonts.removed() {
    // Some program went through whole; the report names each and why.
    for whole in saved.fonts.report().into_iter().flat_map(|r| &r.untouched) {
        eprintln!("{whole}");
    }
}
std::fs::write("out.pdf", &saved.bytes)?;
```

**And one that writes a PDF/A or says why not.** `write::save_archival(&mut
editor, &SaveOptions, &ArchivalProfile) -> Result<Saved, NotArchival>` is the
same save under a profile of ISO 19005: the part goes before the options where
it has a word on them, and the file is held to this build's validator before it
is handed over ([pdfa](pdfa.md), *A document that is there already is saved
under a profile, or refused*).

**Why the switch is not on `WriteOptions`,** which is the obvious place.
`WriteOptions` lives in `tinker-pdf-cos`; the subsetting pass lives in the
facade, because it is driven by the interpreter's own glyph walk — pages, form
XObjects at any depth, Type 3 glyph procedures, every state of every `/AP`.
`tinker-pdf-cos` depends on neither the interpreter nor the facade and
`cargo xtask dag` holds that direction, so a `WriteOptions::subset_fonts: bool`
would be a flag the crate carrying it cannot act on. Every caller who writes
through `DocumentEditor::save` — the door this page documents — would set it,
get no subsetting, and be told nothing; and the caller who reaches for that
flag is by definition the caller redacting something. A silent flag on the
disclosure path is worse than no flag, so there is none: every field of
`WriteOptions` is about bytes on disk, but for the one about the threads the
writer spends making them, each is acted on where it is carried, and its own
documentation says why there is no font switch among them. Moving the
subsetting down into `tinker-pdf-cos`
instead would mean moving the interpreter down or writing a second glyph
resolver there, and a second answer to "what does this code decode to" is a
second engine.

**`Saved` states what happened**, because the caller has no other way to find
out. It is `#[must_use]`, and `Saved::fonts` is a `SubsetOutcome` with three
values rather than a `bool`: `Kept` (nothing was asked for), `Cut(report)` (the
pass ran and this was a rewrite) and `CutButTheOriginalsRemain(report)` — a
subset taken before an **incremental** save, which appends, so every original
program is still in the prefix at its original offset. That combination is not
refused, because a caller may want a viewer to use the smaller program while a
signature over the prefix survives; it is named, and
`SubsetOutcome::removed()` is false for it.

`Saved::encryption_weaknesses` lists what is weak about the encryption of the
file, and is empty unless `legacy_encryption` asked for one
([encryption](encryption.md)).

**`removed()` is a question about the file, not about whether the pass ran.**
It is true only for a `Cut` whose report leaves *nothing* whole, because a
program written through entire carries every outline it had — including the
ones a redaction has just removed the text of. Every `UntouchedReason` is a
good reason to keep a program and none of them is a reason to tell a
caller the disclosure is gone, so a non-empty `untouched` is `false` here
whatever is in it — and so is a non-empty `type3_untouched`, a Type 3 font
whose glyph procedures went through whole: the pass empties the procedures
nothing shown runs ([editing](editing.md)'s "Type 3 fonts"), and one it
leaves whole is in the file. `false` is the ordinary answer rather than a
failure: it is an instruction to read the report, which names each one
(ruling 10).
`DocumentEditor::save_signed` has no facade door of its own for the same
reason: signing is incremental by definition, so subsetting into it could never
remove anything.

**The font pass's walk on the pool, when asked.** `SaveOptions::parallelism`
is `Parallelism::Serial` by default, and the walk reads each page and its
annotation appearances in turn on the calling thread. With `Threads(n)` each
page is walked on a thread of the engine's own pool (`tinker-pdf-pool`) into
a usage of its own — the glyphs each font shows, the fonts each scope names,
what cannot be bounded and why — and the usages are folded in page order,
never in the order the pages finished: the walk keeps the first reason a font
was refused for and names a program a directly written font embeds after the
first such font in page order, so a fold in completion order would change the
report. The pages read their streams through the pass's one set of decoded
streams, which is single-flight (`tinker_pdf_cos::DecodedStreams` over
`tinker_pdf_cos::Flights`): the first page to read a stream decodes it and a
page asking for it meanwhile waits for that decode, from inside a fill of its
own too — each page's scope fills a font's program from the program's stream
— so each stream is still decoded once. The programs cut, the report and every byte saved are the
serial save's at any thread count, and a counted save asked for threads counts
where each page was walked (`Stats::pool_items_on_workers` and
`pool_items_on_caller`, [rendering](rendering.md)); a save asked for none
counts no part. `parallelism.rs`'s
`a_subset_walk_on_2_3_4_and_7_threads_cuts_what_the_serial_walk_cuts` holds a
document of shared fonts, a redacted page, a tiling cell, an appearance and
two fonts written directly into resource dictionaries to that, and
`a_subset_walk_on_four_threads_walks_no_page_on_the_caller` reads where the
pages ran from the save's stats.

**Type 1 programs as CFF, on the same door, off by default.**
`SaveOptions::type1` is a `Type1Programs`, `Keep` by default: a Type 1
program stays one, cut as `SaveOptions::fonts` says. Asked to `Convert`, the
font pass rewrites each Type 1 program it cuts as a CFF
(`docs/design/subsetting.md`, *When a save converts*):
`tinker_pdf_font::type1_to_cff` converts it, drawing every glyph as the
program did ([fonts](fonts.md)); every code the pages show through its fonts
is read again through a CFF program's route — the document's name, the
built-in encoding, the Standard encoding's name — and must reach the glyph
the Type 1 program drew; and the CFF subsetter cuts it to the glyphs drawn.
The stream becomes `/FontFile3 /Subtype /Type1C` with `/Length1` to
`/Length3` dropped, each descriptor names it under `/FontFile3`, its
`/CharSet` is kept — the CFF names every glyph the program named — the subset
tag goes on as for any cut, and `Subsetted::converted` is true. A program the
converter refuses, one a shown code would draw otherwise through the CFF's
route (a code this renderer draws by its text and the built-in encoding names
another glyph for), one a font was shown more codes through than the walk
records, and one whose cut comes out no smaller than the Type 1 program are
cut as Type 1 programs instead, each named in `SubsetReport::unconverted`
with its `UnconvertedReason`; a program the pass leaves whole is not
converted either. `FontPolicy::Keep` runs no font pass, so it converts
nothing, and an incremental save converts as a rewrite does and says the
originals remain. Opt-in because a default that rewrote every Type 1
program's format would change what other readers are handed without being
asked.

**One program a face, on the same door, off by default.**
`SaveOptions::unify_fonts` has the font pass make one program of those that were
cut from one face: documents that were cut each by itself and then merged hold
one for each of them ([the design](../design/optimisation.md), *One face,
several programs*). Programs in one format whose fonts state one name, but for
the subset tag, are tried together (`tinker_pdf_font::Union`,
[fonts](fonts.md)), and are one where every glyph that is drawn is described the
same in each and every code a page shows, asked of the one program by the
functions a render asks, finds the glyph it found. A TrueType glyph whose number
another one has gets one of its own, which a CIDFont is told by a new
`/CIDToGIDMap`. A Type 1 program becomes a CFF for it, whatever `type1` says of
one that stands alone. The first of the streams, in object order, holds the
program; every font of the face names it, under one new tag; a `/CharSet` and a
`/CIDSet` say what it has; and the other streams go, each named in
`SubsetReport::joined`. A program that is one with no other of its name is cut by
itself, and `SubsetReport::apart` says why by an `ApartReason`: the union refused
it (`Refused`) or the converter did (`Unconverted`), a code would find another
glyph (`DrawsAnotherGlyph`), not every code could be asked (`CodesUnchecked`),
or one program would take no less room, as the file stores it, than the cuts do
(`NotSmaller`). A program that the pass leaves whole is joined with none,
`FontPolicy::Keep` joins none, and an incremental save joins as a rewrite does
and says that the originals remain. `optimise.rs`'s
`unification_leaves_one_program_per_face` holds the merge of two documents to it
in each form a face is embedded in, and
`a_program_that_is_one_with_no_other_is_named_with_its_reason` the refusals.

**Streams in other files, on the same door, off by default.** A stream may
leave its bytes in another file, which its `/F` names (7.3.8.2), and this
engine reads no file. `SaveOptions::external` is an `ExternalStreams`, `Keep`
by default: each such stream is written as the document has it, its bytes where
they were. `Internalise(ExternalFiles)` names a host that has the files, a
`ResourceProvider` ([opening](opening.md), "What a document names outside
itself"), and each stream whose file it has is written with the file's bytes as
they came. `/FFilter` and `/FDecodeParms` become its `/Filter` and
`/DecodeParms`; `/F` goes, and with it the bytes between the stream's keywords
and what was said of them, which 7.3.8.2 has a reader pass over. A `/Crypt`
filter that is `/Identity` (7.4.10) goes too: a file's bytes are nobody's
ciphertext, and are encrypted with the rest where the save encrypts. The pass
runs before the others, so a content stream taken in is walked for its fonts
and an image is coded again as any image is; a save that collects garbage, or
appends, takes in only what the trailer reaches.

What the host is asked for is the file a file specification names (7.11): a
path from where the document lies (`ExternalFiles::at`) or from its file
system's root, by its Unicode name where it has one, its parts as they are and
not in a URL's escapes, or a URL where `/FS` says so. It comes to a
`ResourceName` by a reference's own rules, is asked for once however many
streams have it, and is held to a reference's bounds. A specification that
embeds its file (7.11.4) is answered from the document, and nobody is asked.
`Saved::external` is `None` for `Keep` and otherwise an `ExternalReport`:
`internalised`, each stream with its file and that file's length, and `left`,
each stream still in another file with its `ExternalRefusal`;
`is_self_contained` says that there is none. For a caller that has the bytes in
hand, `DocumentEditor::external_streams` lists the streams,
`external_specification` hands back what one names and `internalise_stream`
writes one with its bytes.

**A standard font's program dropped, on the same door, off by default and in no
preset.** Every reader has the fourteen fonts of 9.6.2.2, or faces of their
metrics, and a program embedded under one of their names says what the reader
knows, but for the shapes of its glyphs. `SaveOptions::standard_14` set to
`Standard14Programs::Drop` takes such a program out, before the font pass and
whatever `fonts` says, where nothing but the shapes goes with it
([the design](../design/optimisation.md), *A standard font's program*). Every
font that names it is simple and has one of the names, a subset tag aside; and
every code that a page shows through it draws a glyph that has a name, that the
standard font has, that reads as the font says where it says so, and that is as
wide there, to a thousandth of an em, as the font states and as the program has
it. The font is then a reference to the standard one: `/Subtype /Type1` under
the name without a tag, its `/Widths` as they were, a descriptor without a
program or a `/CharSet`, and an `/Encoding` that gives a code its glyph's name
where only the program did, so that such a code reads as its character too.

`Saved::standard_14` is a `Standard14Outcome`: `Kept` where nothing was asked,
`Dropped` with a `subset::Standard14Report`, and on an incremental save, whose
prefix keeps every program, `DroppedButTheOriginalsRemain`. The report names the
programs that went and, with a `KeptReason`, each under a standard name that
stays: the document claims PDF/A, PDF/UA, PDF/X or PDF/E, which have every font
embedded (`Claimed`); the save embeds faces (`FacesEmbedded`); a composite font
or one of another name names it too (`OtherFont`); the walk cannot say what is
drawn through it (`Unbounded`); it is not read (`Unreadable`); or, by the first
code that keeps it, the glyph has no name (`Unnamed`), is none whose advance in
the standard font is published ([fonts](fonts.md)) (`OtherGlyph`), reads as
another character (`OtherText`) or is of another width (`OtherWidth`).
`optimise.rs`'s `standard_14_programs_drop` draws each page before and after
with one face, and asks where every character stands under another;
`a_program_that_says_more_than_a_standard_font_stays` holds each reason.

**Images, on the same door, off by default.** `SaveOptions::images` is an
`ImagePolicy`, `Keep` by default — the pass is not entered and every image
stream is written through as the file stored it. `Recode(ImageRecoding)`
names a coding per image kind and, optionally, a resolution
(`ImageRecoding::new(continuous, bilevel).with_max_ppi(ppi)`):

- a **continuous** image (more than one bit or one component) as
  `ContinuousCodec::Keep` (as stored, unless resampled — then deflated),
  `Flate`, or `Jpeg(JpegTables)` — T.81 with **the caller's** luminance and
  chrominance tables in natural order, or the pair a preset names
  (`JpegTables::preset(JpegPreset::AnnexKHalved)`), each a stated scaling of
  Annex K's tables and listed in [filters](filters.md); at 4:4:4 unless
  `subsampled`; eight bits and one or three components only.
  `with_jpeg_process(JpegProcess::Progressive)` writes it by the progressive
  process and `with_jpeg_huffman(JpegHuffman::Optimised)` on Huffman tables of
  its own symbols, neither unless asked: both leave every sample as it is, and
  what they change is the order a reader gets the image in and how many bytes
  it takes;
- a **bilevel** image (one bit, one component: an `/ImageMask`, a fax and a
  JBIG2 page included) as `BilevelCodec::Keep`, `Flate`, `CcittG4` (`/K -1`,
  `BlackIs1` false, so a sample's bits go through as they are),
  `Jbig2Generic` or `Jbig2Symbols`. The last two are what `jbig2_page` writes
  ([filters](filters.md)), of the samples inverted, because T.88 codes 1 for
  black. `Jbig2Generic` is a page information segment and one immediate
  lossless generic region, and nothing to end the page or the file, which ISO
  32000-1 7.4.7 keeps out of a PDF. `Jbig2Symbols` codes a shape the image
  repeats once, and is two streams: the shapes, which the image's
  `/DecodeParms` names under `/JBIG2Globals` and the report in
  `Recoded::globals`, and the image's own, where each of them stands and a
  generic region of what is left. Two shapes are one symbol where every pixel
  of them is the same, so nothing is lost. An image this makes no smaller than
  one region is one, and is reported as `Jbig2Generic`;
- `max_ppi`: the finest a continuous image is left at, on either axis,
  wherever it is placed. An axis drawn `L` units of default user space long —
  `√(a² + b²)` for the `x` axis of a placement `[a b c d e f]`, a square root
  of a sum of squares and never `hypot` (ruling 4), measured as `Page::images`
  measures a placement's resolution — on a page whose `/UserUnit` is `u` shows
  its samples over `L · u / 72` inches (7.7.3.3). An image's `/SMask` or
  `/Mask` is placed wherever the image is. `with_resampling(Resampling)` names
  the filter that brings one down;
- `threshold_ppi` (`with_threshold_ppi(ppi)`): a continuous image no finer
  than this on either axis, where it is placed finest, keeps its resolution
  whatever `max_ppi` is; one finer on either is brought down on both. A mask
  and its image are each held to it by their own;
- `measured_at` (`with_measured_at(MeasuredAt)`): the size both numbers are
  read at, for an image drawn at several. `Smallest`, the default, is where
  its samples lie finest: no placement is left finer than `max_ppi`, and one
  three times as large is left with a third of it. `Largest` leaves that one
  with `max_ppi` and the smaller ones with more, so that none is left with less
  of it than it had. Each axis is measured by itself
  (`an_image_drawn_at_two_sizes_is_measured_at_the_one_asked_for`).

**How an image is brought down.** Each new sample is a weighted mean of the old
ones about it, a component at a time, summed in integers and rounded half up
once, at the end (`crates/tinker-pdf/src/resample.rs`).

| `Resampling` | the image it leaves | a new sample |
| --- | --- | --- |
| `Box`, the default | blocks of whole samples, one factor an axis: `ceil(finest ppi / max_ppi)` | the mean of its block, a partial one at the right or bottom edge the mean of what it holds |
| `Average` | the whole samples an axis holds at `max_ppi`, `floor(L · u / 72 · max_ppi)` and at least one | the mean of the area it covers, an old sample at its edge weighing by the part of it inside |
| `Bicubic` | the same | the mean by a kernel on each axis, Keys' cubic convolution at `a = −1/2`: `1.5t³ − 2.5t² + 1` out to 1 and `−0.5t³ + 2.5t² − 4t + 2` from there to 2, `t` being the distance between the two samples' centres in new samples, kept to 2⁻²⁰; past the image's edge there is nothing to weigh, and what a hard edge takes below 0 or above 255 is held there |

A box filter keeps every block the same size, and so can leave an image at
little more than half the resolution asked for; the other two leave it at the
whole sample below.

**A masked image is brought down by what shows of it.** What a mask hides is
often black, or whatever an encoder left there, and averaged like the rest it
would darken the edge of what is seen. So each old sample weighs by its opacity
too: the mean of an `/SMask` (11.6.5.3), of a stencil `/Mask` (8.9.6.3) or of a
JPEG 2000 image's own opacity over the place of the sample. Over any backdrop
the new sample then comes, under the mean of those opacities, to the mean of
what the old ones come to
(`what_a_mask_hides_does_not_show_when_its_image_is_brought_down`); where the
mask hides all of them it is their plain mean. The mask itself is brought down
by its own samples.

**Where an image is placed** is found by interpreting every page and every
state of every annotation's `/AP /N`, that one laid on the page by 12.5.5's
algorithm, and whatever they draw through: a form XObject at any depth, one
that draws itself not re-entered; a soft mask's group, by the transform in
force where the mask is set (11.6.5.2); a Type 3 glyph's procedure, by the
font's `/FontMatrix` and the text it is shown in; and a tiling pattern's cell,
wherever a path, a glyph or a stencil mask is painted with the pattern, by its
`/Matrix` onto the space of the stream that paints (8.7.2), in cells as many
deep as the renderer draws. Each names its images in its own `/Resources`, or
where it has none in those of what draws it. Every optional layer is walked,
whichever is shown.

A cell is laid on the page once for each way something is painted with it, and
is walked again only where it comes out finer in some direction than any walk
of it before. Past sixteen such ways a walk at a power of two finer than what
is asked for in every direction stands for the rest, so a page of a thousand
fills at a thousand sizes costs a few walks of the cell and its images are
measured finer than they are drawn, never coarser; measured at the largest it
is the same with larger for finer. Of the text, only what can
draw an image is read: no font but a Type 3 one, and of a Type 3 font each code
of a string once.

**Whatever codec stored it.** The pass reads an image by
`Document::image_samples`'s reader ([content and text](content-and-text.md)),
which is the functions the renderer decodes by, so a JPEG, a JPEG 2000 image, a
fax and a JBIG2 page are recoded and averaged as a plain stream is: from the
samples in the image's own colour space, once a JPEG's own colour transform is
undone and before anything else is done to them, at the frame's own size and
depth. What the codec said and a stream does not, the dictionary says after:
`/Width`, `/Height` and `/BitsPerComponent` as the frame has them; a
`/ColorSpace`, where the image names none and is in the device space of its own
components; and, for a JPEG 2000 image the page masks by its own opacity
(`/SMaskInData 1`), a new deflated `/SMask` image, averaged as the image is,
named in `Recoded::soft_mask` and weighed with it. What spoke of the codec goes
with it: `/DecodeParms`, and on a JPEG 2000 image `/SMaskInData` and the
`/Decode` a page passes over there. An opacity the page passes over is not
carried. A `/JBIG2Globals` stream nothing names any more is an unreachable
object like any other, which a rewrite drops where
`WriteOptions::garbage_collect` asks it to.

A lossless coding leaves the page as it was drawn, and two draws that ask more
of a codec than its samples are the exception. An image drawn smaller than its
samples may be decoded by its codec at a reduced size — a JPEG's scaled
transform, a JPEG 2000 image's dropped levels — where a stream is filtered down
from all of them. And a soft proof and a page of plates read a codec's own grey
and RGB as light, and a space the recoded image names as that space.

**An image the policy has nothing to do with is not decoded** to find it so:
its dictionary and the header of a codec with a frame of its own say its kind,
its size and its depth, and a report's `NotAsked`, `Bilevel` or `Unplaced` is
read off those.

An image that is another's soft or stencil mask is coded losslessly whatever
the continuous codec, since a quantiser's ringing on an edge of alpha is a
halo. A recoding is kept only if it is **smaller** than the stream stored, and
the second stream of an image coded as symbols counts with what it costs the
file beside its bytes: its object, its cross-reference entry, the key that
names it and a cipher's vector and padding.
`Saved::images` is an `ImageOutcome` with `SubsetOutcome`'s three shapes —
`Kept`, `Recoded(ImageReport)` and `RecodedButTheOriginalsRemain(report)` for an
appended save, whose prefix keeps every stored image — and the report names
every image by object reference: `recoded` (coding, size before and after,
bytes before and after, `resolution_kept` when a resample was asked and not
done, and the soft mask or the symbols written beside it) and `untouched` with
an `UntouchedImageReason`.

**Why the switch is not `WriteOptions::images`:** font subsetting's reason,
and one of its own. A
resolution is a property of where an image is *drawn* — one object placed as
a thumbnail and as a page has two — and only the interpreter's walk can say
where, which `tinker-pdf-cos` is below. And the writer behind `WriteOptions`
reads no image: what it does with filters it does with every stream's alike,
and an image codec it leaves as it is. This pass runs on the editor, before that
writer.

**A `/Decode` array never blocks it.** Every operation here preserves one: a
lossless coding keeps the samples it applies to, and 8.9.5.2's map is affine
per component, so a mean of samples is the mean of what they decode to and a
quantiser's error is scaled by `(Dmax - Dmin) / 255`, never amplified. Inline
images (8.9.7) live in content streams and are not touched.

From the command line, every `tpdf` command that writes takes the policy, but
for `create`, which makes a document and rewrites none:
`--images keep|flate|jpeg` for the continuous kind, `--bilevel
keep|flate|g4|jbig2|jbig2-symbols` for the one-bit kind, and `--max-ppi N`,
none of them meaning `ImagePolicy::Keep`, or under `optimise` the preset's own.
`--max-ppi` takes `--resample
box|average|bicubic` and `--threshold-ppi N` beside it, each refused without
it. `--images jpeg` needs its tables, because this door takes the caller's and
the CLI chooses none (ruling 11): `--jpeg-preset NAME`, a preset by the name
[filters](filters.md) lists it under, or `--jpeg-tables FILE`, the two tables
as 128 bytes in natural order. It takes `--jpeg-subsampled`,
`--jpeg-progressive` and `--jpeg-optimised` beside them; the report is printed
an image a line.

**Missing fonts, on the same door, off by default.** `SaveOptions::embed` is a
`FontEmbedding`, `Leave` by default: the pass is not entered, and a save writes
what it wrote before the pass existed. `Embed(provider)` embeds, for each font
the pages draw whose dictionary — a composite font's descendant's — names no
`/FontFile*` stream, the face that provider answers, chained with the bundled
faces in a `bundled-fonts` build as a document opened with it draws, cut to
the glyphs drawn (`docs/design/font-embedding.md`); with
`SaveOptions::metric_matching`, off by default, as a document opened with
metric matching draws it, each glyph a transform reached written from its
transformed outline ([fonts](fonts.md), *Metric-matched substitution*). It
runs after the image
pass and before the font pass, on the font pass's own walk, which records the
codes shown through each font object; the provider is asked once a font with
`FontRequest::read`'s request; and each drawn code's glyph is the renderer's
own reading of the substituted face (`resources::substitute_choice`). A
TrueType answer is embedded as `/FontFile2` under `/Subtype /TrueType`, a CFF
one — bare, or an `OpenType/CFF` face's `CFF ` table — as `/FontFile3
/Subtype /Type1C` under `/Subtype /Type1` (Table 124). The font gets a new
descriptor — its own entries kept where it had one, `/FontName`, `/Flags`,
each metric key Table 120 requires that it lacks from the face's own tables
(`tinker_pdf_font::face_facts`), and no `/FontFile*`, `/CharSet` or `/CIDSet`
describing another program — the face's PostScript name behind a 9.9.2
subset tag, and its `/Widths` as they were; a font with none, the standard
14, is given the widths it was laid out with over the drawn codes' range.
Every TrueType font is written in the symbolic form each part of ISO 19005
admits: the symbolic flag, no `/Encoding`, and a program whose `cmap` is one
(3,0) subtable mapping `0xF000` plus each drawn code to the glyph it drew
(`tinker_pdf_font::symbol_cmap`, handed to the cut in place of the face's
own), so Symbol and ZapfDingbats, drawn by glyph name, are read by the glyph
they drew. A CFF font keeps its symbolic flag as it had it, Symbol and
ZapfDingbats symbolic, and its `/Encoding` where the names that encoding
gives reach the glyphs drawn; otherwise it gains `/Differences` naming each
code that does not by the name the face's charset gives its glyph. Every
simple font gets a new `/ToUnicode` stating each drawn code's text as the
document read it, in place of its own. A composite font is embedded only
where the answer is a CID-keyed CFF — bare, or an `OpenType/CFF` face's
`CFF ` table — whose `ROS` is the font's `/CIDSystemInfo` collection, not
`Identity`, and every drawn code's glyph is the one that charset states for
the code's CID, since a CID means one glyph in every face of its collection
(9.7.4.2) and any other face is drawn under the font through a character,
an approximation embedding would make permanent. Its descendant is written
anew as a `/CIDFontType0` over `/FontFile3 /Subtype /CIDFontType0C`, with no
`/CIDToGIDMap`, named by the program's CIDFontName behind the tag (Table
115), and the Type 0 font is pointed at it and named by that name, a hyphen
and its CMap's name (Table 119); the encoding CMap, `/W`, `/DW` and
`/ToUnicode` are the document's, and the program's advances are set to `/W`
as a simple font's are to `/Widths`.
Before a font's objects commit, the font is read back through the editor and
each drawn code asked what a reader of the new file asks — its glyph, through
the embedded program's mapping and the renderer's own functions, its width
and its text — and a code that differs from what the document drew and read
puts everything back. Each drawn code's width is measured against its
glyph's advance in the face, both as ISO 19005's metrics rule reads them: a
difference past a thousandth of an em, that rule's tolerance, is an
`EmbedWarning::WidthMismatch` naming the font, the code and both widths, and
the program's advance is set to the width of the lowest drawn code that chose
the glyph — its `hmtx` entry for a TrueType face, its charstring's width
operand for a CFF, through `tinker_pdf_font::subset_with` — so the program
and `/Widths` agree; the pen moves by `/Widths` either way, so the page draws
as it did. After the cut the metrics rule is asked of the program written,
and a code still past its tolerance — two codes that chose one glyph at two
widths, or a width the face's units per em cannot state that closely — leaves
the font, as does a TrueType font with a drawn code the document read as no
text, which only a `/ToUnicode` entry could state: so what the pass writes
draws no finding under any font clause `validate_pdfa` runs, at any part and
level, and a font that would is left rather than embedded half-conforming.
`/CharSet` and `/CIDSet` are not written; their rules are the validator's
staged ones. The new programs are cut by the pass whatever
`SaveOptions::fonts` says, and the font pass passes over them, so its report
is of the document's own programs. `Saved::embedded` is `None` for `Leave`,
and otherwise an `EmbedReport`: `embedded`, each `EmbeddedFont` with its font,
the `/BaseFont` written, its program, its `EmbeddedFormat` and the face's,
the cut's and the glyphs' counts; `warnings`, by font and code; and `left`,
each `LeftFont` with its `LeftReason` — `Declined`, `Unreadable`, `EmbeddingForbidden` and
`SubsettingForbidden` (the face's `OS/2` `fsType`, 9.9.1), `NotAnObject`,
`FieldResource`, `Type3Resource`, `TooManyCodes`, `NoGlyph { code }`,
`DrawsOtherwise { code }`, `NotSubsettable`, `NoText { code }`,
`WidthsDisagree { code }` and `NotOfItsCollection`. A font that
embeds a program, and a Type 3 font, is no candidate and is not reported. An
incremental save appends the new programs with the dictionaries that name
them, and the original file, which embedded none, keeps nothing of the
pass's.

**Content in fewer bytes, on the same door, off by default.**
`SaveOptions::content` is a `ContentPolicy`, `Keep` by default. Asked to
`Minify`, the save writes every stream of content that a page reaches in fewer
bytes, before any other pass, and what is drawn and read of a page is what it
was, to the last bit (`minified_content_draws_the_same`, over every document
the tree commits). It is each stream of a page's `/Contents`, by itself, and
the forms, soft masks' groups, tiling cells, Type 3 procedures and annotation
appearances that a page names at any remove
(`each_stream_of_content_is_minified_where_it_is`), each written once and where
it is. A number is in its shortest spelling, and white space, a comment or an
escape that says nothing goes; text shown with nothing between it is shown by
one operator, and a line of text is moved by one; a rectangle is an `re`, a
curve is given the fewest points it is said by, and a path that is closed is
closed by its painter; what sets the state to what it is goes, and so does what
is set or saved for nothing ([the design](../design/optimisation.md), *Content*,
has the rules, and [content and text](content-and-text.md) the filter).

`ContentPolicy::MinifyWithin` does that and rounds coordinates besides, by a
distance in points on the page: the points of paths, where lines of text begin
and what adjusts the places of glyphs each have as few decimals as leave them
within that distance of where they were, and the corners of the pen that strokes
a path with them. Nothing drifts, and what abuts still does; the text of a page
is the same, and a pixel changes by no more than the edges in it, each moved by
so much, can change it (`minified_content_renders_within_tolerance`, over the
same documents). A matrix, a size, a spacing, a width and a dashed path stay as
they are. A stream that several places draw is held to the largest it is drawn
at. One whose size a run of the pages does not tell, such as a tiling cell, an
appearance and what those may draw, keeps its numbers
(`a_stream_is_rounded_by_the_largest_it_is_drawn_at`), and so does one that
rounding makes no smaller; `MinifiedStream::is_rounded` says which were rounded.
No preset rounds, and what is no positive number rounds nothing.

A stream is written anew only where the file then has fewer bytes of it: what
the save's own coding leaves of the one, against what was stored under a filter,
or against what the save would have left of the other. One that had a filter has
one in a save that compresses nothing. `Saved::content` is a `ContentOutcome`:
`Kept`; `Minified`, with a `ContentReport`; or `MinifiedButTheOriginalsRemain`
in an update, which appends (7.5.6). The report names each stream written anew
with how many bytes the file has of it and would have had (`MinifiedStream`),
and in `kept` each that stays as it was: one that is no shorter, one a filter
does not read whole or may not change as much
([editing](editing.md), "Filtering a page's operators"), one past the 1 GiB that a run
may hold (`what_is_past_what_a_run_may_hold_is_kept`), one of a page's that says it
is an XObject besides, and one
that several pages draw and that comes to something else for each, whose fonts
split its strings otherwise or whose operators begin in another stream. What
follows the operators themselves finds others afterwards: a text run of
[page objects](editing.md), and a span under `unmerged_spans`, is what one
operator shows.

**Counted work, on the same door.** `SaveOptions::stats` (off) asks the save
to count what it does, and `Saved::stats` hands it back: an `Option<Stats>`
that is `None` unless asked ([rendering](rendering.md) names the counters). A
save counts its passes: the streams the content pass reads; the font pass's
walk of the page tree, the fonts each
page's scope reads, each glyph's font-dictionary lookup, each glyph it selects
in the program of a font that is an object and each form's scope; the image
pass's walk, which it makes only to find placements for `max_ppi`; and every
stream they decode — the content each walk reads, and once a pass each stream
its scopes read, a form, a procedure or a cell however many pages draw it and
in the font pass a font's program and CMaps at the first page that reads them,
the cut reading each program from the walk's decode ([editing](editing.md)),
and the samples of each image the image pass codes again, one `images_decoded`
each — and each stream the serializer decodes to compare when a rewrite
deduplicates streams; and a save that
encrypts counts the passes of the AES core its streams were sealed side by
side in (`stream_seal_passes`), a rewrite's and an update's under an
inherited `/AESV3` key. A stream the editor
holds unfiltered, an import's copy, is handed back as it is and runs no chain.
`DocumentEditor::count_work()` makes an editor hold one tally from then until
it is dropped, which both passes count into whether or not the save was asked,
and a save asked on that editor reports all of it — so a merge, which is pages
imported and then saved, reads its stats from the save, and so do pages read
into objects and edited ([editing](editing.md)). An import counts its
walk of its source's page tree, the editor its walks of its own until an edit
first sets its page order, and a rolled-back transaction keeps what was
counted. A counted save writes the same bytes and reports the same passes as
an uncounted one.

**Four presets, which are save options.** `write::Preset` names what a
document is made ready for, and `Preset::options()` is the `SaveOptions` it
stands for, any of which a caller changes before saving
([the design](../design/optimisation.md) has the reasons). Every one is a
rewrite with `compress`, `garbage_collect` and `deduplicate_streams` on and
`content` asked to `Minify`; they differ in this:

| | `Screen` | `Ebook` | `Print` | `Prepress` |
| --- | --- | --- | --- | --- |
| `images`: `max_ppi`, past `threshold_ppi` | 96, past 144 | 150, past 225 | 300, past 450 | `Keep` |
| … continuous, bilevel | `Flate`, `Jbig2Symbols` | the same | `Flate`, `CcittG4` | |
| `fonts`, `type1`, `unify_fonts` | `Subset`, `Convert`, on | the same | the same | `Keep`, `Keep`, off |
| `object_streams` | on | on | off | off |
| what an image shows moves by | 1/32 inch at the most | 1/50 | 1/100 | nothing |

An image is brought down by `Resampling::Average` and measured at its
`Largest`. **No preset loses anything but resolution**: none codes an image
with a loss, one that keeps its samples has the ones it had, and one that is
brought down has at every place a value between the least and the greatest that
the document had within the distance in the table, three samples at the
resolution kept. Outside the images coded again a page draws the same bytes.

How many bytes each writes the documents of the tree in is a table beside the tests,
`crates/tinker-pdf/tests/optimise_savings.tsv`. A small one may grow where its objects
are not packed: it gains what every file this engine writes has, the identifier of
7.5.5 among it, and the entry that names a stream's coding, which is not weighed
against what the coding saves.

From the command line, `tpdf optimise FILE --preset screen|ebook|print|prepress
--out FILE` is a save by those options. `--within P` asks for content rounded by
that many points (`MinifyWithin`) and `--drop-standard-14` for the programs of the
standard fonts to go; `--font-policy` and the image flags, `--images`, `--bilevel`
and `--max-ppi` with what says how, each stand in the place of what the preset has
of the same thing. It prints how large the file was and is, and of each pass what it
did and what it left, with the reason.

**Appended and read back, on a third door.**
`tinker_pdf::write::append(&document, &editor, &AppendOptions) ->
Result<Appended, AppendError>` writes an editor's edits as the update section
an incremental save appends (`DocumentEditor::save_update`) and reopens
`document`'s object layer over it (`CosDocument::reopen`,
[opening](opening.md)), so a caller holds the bytes to append to its file and
the document they make without opening the file again. `Appended` carries the
section (`update`, an `Arc<[u8]>` the reopened document reads where it is:
`document`'s bytes followed by it are `DocumentEditor::save` under
`WriteMode::Incremental`, byte for byte), the reopened `Document`, which keeps
the font provider, the archive report and the security `document` had, and
its cache budget (`Document::cache_limits`) in a cache of its own, since an
entry `document` kept may be of an object the update replaces, the
`FullOpen` reason when the reopen read the whole file again, the numbers of
the objects the update writes (`DocumentEditor::changed_numbers`), and the
reopen's `Stats` when `AppendOptions::stats` asked — on an editor
`count_work` made count, the editor's whole tally, as a save hands it back.
`AppendOptions` holds `compress` and `parallelism`, what of `WriteOptions` an
edit asks for that is shown as it is made, and `stats`;
`DocumentEditor::save_update` writes an update by all of them that one reads. An
editor whose object layer is not
`document`'s own — the same bytes opened again included — is
`AppendError::NotThisDocument`, and a reopen that must read the whole file and
cannot fetch it is `AppendError::Reopen`, naming the range. The door runs
neither pass `save` runs, since an update leaves every original program and
image in the file (7.5.6). A reopen that reads the section alone reads its
rows — one for each changed object and one for object zero's free head — and
parses no object, where a full open reads every row the file has.
`Appended::patch` re-renders a page of the reopened document over the bitmap
of the page before the edit, by the rectangle the edit changed
([rendering](rendering.md)).

`Document::accessible_html(&AccessibleHtmlOptions) -> Result<AccessibleHtml,
AccessibleHtmlError>` writes a tagged document as semantic HTML, as above.
`AccessibleHtmlOptions` carries `styles` and `page_marks` (both on), `figure_dpi` (150,
held between 36 and 600) and `max_picture_bytes`; `AccessibleHtml` is the `markup` and its
`warnings`, each an `AccessibleHtmlWarning`.

`PageWriter` writes pages in any of the formats there are, as above:

```rust
use tinker_pdf::{OutputOptions, PageWriter};

let mut options = OutputOptions::default();
options.render.scale = 2.0;
let mut writer = PageWriter::new(&document, "png", &options)?;
for page in 0..document.page_count() {
    let part = writer.page(page)?;
    // `part.bytes` go to the end of the file `part.file`.
}
let rest = writer.finish()?;
```

`PageWriter::new(&Document, &str, &OutputOptions) -> Result<PageWriter, OutputError>`,
`page(u32)` and `finish()`, each a `Result<OutputPart, OutputError>`, and `format()`, the
`OutputFormat` that it writes. The error of a call that has one of its own is in
`OutputError`: `AccessibleHtml`, `NotArchival` and `Pwg`.

## Refused by name

| What | Typed variant | Why (one line) | See |
| --- | --- | --- | --- |
| Semantic HTML of a document with no structure tree | `AccessibleHtmlError::NotTagged` | nothing says what its text is; `Document::export` infers what it can of one | 14.7 |
| The expansion and the description that a marked-content sequence with no `/MCID` states, in semantic HTML | none — the text of the sequence is written without them; its language and its `/ActualText` are read | the text of a page knows what each character reads as and its language, and not which such sequence it is in | 14.9.3, 14.9.5 |
| Attributes that are owned by HTML, XML, RTF or another format, in semantic HTML, but for `start` and `value` of a list | none — they are not read | what they name is markup of a version the document chose, and the elements and attributes written are this writer's own | 14.8.5.2 |
| The indents of a program's lines, in semantic HTML | none — each line starts at its first character | a page sets a line where it is to be, and draws no white space for that | 14.8.2.5 |
| A name that no format has, to `PageWriter` | `OutputError::UnknownFormat { name }` | a name is not guessed at, nor told from an extension that several formats share | — |
| Semantic HTML of other pages than all of a document's, in their order, from `PageWriter` | `OutputError::NotTheWhole` | an element goes over pages, and is what it is by the elements round it | 14.7.2 |
| A page twice in an hOCR or an ALTO file, from `PageWriter` | `OutputError::PageAgain { page }` | every part of the file has an identifier made of its page's number, and no two may be alike | — |
| A PDF or an ALTO file of no pages, from `PageWriter` | `OutputError::NoPages` | neither has a file of none | 7.7.3.2 |
| PWG Raster of pixels that are not square, from `PageWriter` | `OutputError::Resolutions { cross_feed, feed }` | a page is rendered at one scale; `PwgRaster` takes a bitmap that was made at two | — |
| Linearizing an incremental update | none — `linearize` is quietly dropped, documented on the field | an update appends to whatever layout the original had; claiming `/Linearized` over it would be a lie a reader believes | 7.5.6, Annex F |
| Linearizing a document with no catalog or no pages | none — `linearize` returns no layout and the ordinary rewrite is emitted; `tpdf linearize`, which is asked for nothing else, refuses the document (`a_document_with_no_page_is_not_linearized`) | there is no first page to put first, and a file claiming `/Linearized` falsely is worse than an ordinary one | Annex F |
| Linearizing a document that lists its pages again at more than 1 024 places, or pages with more on them than 16 MiB for all of the copies | none — the ordinary rewrite is emitted, as for a document without pages, and `tpdf linearize` refuses the document (`a_page_listed_too_often_is_written_plainly`) | each place takes a page of its own, and a few bytes of a file list one as often as they like | F.4.1 |
| Linearizing a file longer than 4 294 967 295 bytes | none — the ordinary rewrite is emitted, as for a document without pages, and `tpdf linearize` refuses the document | its hint tables state where an object lies in thirty-two bits | Table F.3 |
| `object_streams` under `linearize` | none — ignored when linearization succeeds | packing page one's objects into a container with everything else is the opposite of the layout's point | 7.5.7 |
| Re-compressing a stream that declares a `/Filter`, in a save that does not undo filters | none — handed through untouched, asserted in both directions | the dictionary is the only signal the bytes are already encoded; wrapping them again yields a stream no reader can undo | [filters](filters.md) |
| Undoing the filters of a stream whose data they do not say whole: one of them is none this build has, a decode of it stops short or guesses, or an image codec stands before another | none — written with the filters, the parameters and the bytes it came with, and named with the reason in `Saved::filters` (`a_bad_stream_is_kept_and_warned`) | what one reader makes of a damaged stream another may not, and a reading written in its place would leave no other | 7.4 |
| Undoing the filters of a stream whose data is in another file | none — written as it came (`KeptStreamReason::External`); `SaveOptions::external` takes the file in first | `/Filter` is not said of that file's bytes, `/FFilter` is | 7.3.8.2 |
| Undoing filters past what `limits::MAX_UNDONE_BYTES` lets a save add to its file | none — the streams there is no room for are written as they came, each `KeptStreamReason::NoRoom` (`what_undoing_adds_to_a_file_is_bounded`) | a file has as many streams as it likes that decode to a thousand times their size | — |
| Putting an encrypted file in digits | none — `armour` is ignored there, documented on the field (`every_layout_is_decompressed_and_armoured`) | the cipher's bytes stand outside every filter, and nothing in the file could say they are digits | 7.6.2 |
| Coding the streams of an incremental update, or of a signature's, with Brotli | none — they are deflated whatever `coding` names, documented on the field (`an_update_never_codes_with_brotli`), and so is one a page brought from another document has of it, unless the document declares the extension already or the stream does not undo whole (`a_page_brought_into_an_update_is_coded_as_its_document_can_say`) | an update cannot raise the header it follows, and the version an extension extends is no later than the header's | 7.12.3 |
| Coding with Brotli a document that has no catalog | none — it is deflated, documented on the field (`a_catalog_in_the_trailer_declares_and_a_missing_one_takes_flate`) | there is nowhere to declare the extension | 7.12.1 |
| Deduplicating on an incremental update | none — `deduplicate_streams` is ignored there, documented on the field (`an_incremental_update_merges_nothing`) | an update appends; merging would rewrite objects an earlier revision, and a signature over it, covers | 7.5.6 |
| Merging two streams whose digests agree and whose bytes or dictionaries do not | never; the digest only chooses what to compare (`a_colliding_digest_never_merges_different_bytes`, `equal_bytes_under_different_decode_parameters_stay_apart`) | a wrong merge silently swaps one font's program for another's | — |
| Comparing a stream by decoded content when the decode warned | its stored bytes are compared instead (`two_damaged_streams_that_decode_alike_stay_apart`) | a partial decode of two different streams can be equal | [filters](filters.md) |
| Merging a cross-reference or object stream, or a stream an `/OBJR` names | held apart (`a_stream_with_identity_is_never_merged`) | the first two describe the file they came from; the third is a structure element's claim on that object, and two claims must stay two | 14.7.5.3 |
| Putting a filter on a `/Type /Metadata` stream that has none | none — written without one whatever `compress` and `armour` say (`a_caller_supplied_packet_is_written_verbatim_and_uncompressed`, `metadata_in_the_clear_is_not_put_in_digits`) | an XMP packet is read from the raw bytes by tools that do not decode PDF, and ISO 19005 forbids a filter on one | 14.3.2 |
| A font-subsetting switch on `WriteOptions` | none, and deliberately — the field does not exist and `WriteOptions`' own doc comment says why | the pass is driven by the interpreter, which `tinker-pdf-cos` is below; a flag the crate carrying it cannot act on would read as done and do nothing, on the one path where that is a disclosure. The switch is `tinker_pdf::write::SaveOptions::fonts` | [fonts](fonts.md) |
| Subsetting that *removes* anything on an incremental save | `SubsetOutcome::CutButTheOriginalsRemain`, and `removed()` is false | 7.5.6: the output starts with the original bytes, the original font programs among them. The pass still runs, because the smaller programs are what a reader resolves — but nothing has left the file | 7.5.6 |
| An image switch on `WriteOptions` | none, and deliberately; the switch is `SaveOptions::images` | a resolution is where an image is drawn, which only the interpreter's walk knows, and `WriteOptions`' writer reads no image | [ROADMAP](../ROADMAP.md) |
| Recoding an image stored through `Crypt`, a filter this build does not know, or an image codec another filter follows; one its codec's decoder refuses; a stencil mask stored as a JPEG or a JPEG 2000 image; one whose samples are still in another file | `UntouchedImageReason::Filter { name }`, `Codec { codec, why }`, `Stencil` (`what_a_stream_cannot_say_of_a_codecs_image_is_left_whole`); `External`, which `SaveOptions::external` is the way past (`an_external_image_recodes`) | there are no samples to code again | 7.3.8.2, 7.4, 8.9.6.2 |
| Recoding an image codec's image whose decoder named damage | `UntouchedImageReason::Damaged { warnings }` | the decoder fills in every sample it could not read, and a recoding would write that down as the picture and drop the bytes a better reader could use | — |
| Recoding an image codec's image that names no `/ColorSpace` in a document defining a default for the device space its samples are in, a JPEG 2000 image in a colour of its file's own, or one whose space has another number of components than its samples | `UntouchedImageReason::UnstatedSpace`, `CodestreamColour`, `SpaceMismatch { space, samples }` | a stream has to name its space, and none it could name is the one the page draws the image in | 8.6.5.6, 7.4.9 |
| Recoding a JPEG 2000 image masked by an opacity its colours are multiplied by, or that also names an `/SMask`, or that is itself a mask | `UntouchedImageReason::Opacity` | no soft mask alone says what the page does with it: it divides the colours, or applies two masks | Table 89 |
| Recoding a JPEG of more than eight bits, a JPEG 2000 image of sixteen in DeviceGray or DeviceRGB, or a JPEG 2000 image under a colour-key `/Mask` | `UntouchedImageReason::Depth { bits }`, `ColourKeyMask` | the page would change: no stream has twelve bits a component, a codec's sixteen are drawn by their high byte and a stream's by the nearest, and a colour key is of the depth a codestream was coded in, which its samples are scaled from | 8.9.5.1, 8.9.6.4 |
| A lossy coding or a resample of an image with a colour-key `/Mask`; a resample of a `/Matte` soft mask or its image, an `/Indexed` image, one not at eight bits, a bilevel one, or one no page and no appearance draws | `UntouchedImageReason::ColourKeyMask`, `Matte`, `Indexed`, `Depth { bits }`, `Bilevel`, `Unplaced` — on `untouched`, or on `Recoded::resolution_kept` when a lossless coding still ran | each would change what the page shows: masked pixels decided by exact equality, a matte relation that needs equal dimensions, palette indices, grey from black and white, or a resolution with nothing to measure it by | 8.9.6.4, 11.6.5.3 |
| JPEG for four components or an image that is not eight bits | `UntouchedImageReason::Components { count }`, `Depth { bits }` | T.81 as `jpeg_encode` writes it: one or three components, eight bits | [filters](filters.md) |
| A recoding no smaller than what the file stored | `UntouchedImageReason::NotSmaller` | the stored stream is both smaller and the producer's own | — |
| Recoding into an incremental save | `ImageOutcome::RecodedButTheOriginalsRemain` | 7.5.6: every stored image stays in the prefix, so the file grows; the pass still runs, because the recoded streams are what a reader draws | 7.5.6 |
| Embedding a missing font whose face's licence forbids embedding it, or a subset of it | `LeftReason::EmbeddingForbidden`, `LeftReason::SubsettingForbidden` | a face's `OS/2` `fsType` is its licence, and the pass embeds a subset (`a_face_whose_licence_forbids_it_is_left`) | 9.9.1 |
| Embedding a missing font whose face reaches a drawn code only as `.notdef`, or only by the code as a glyph number | `LeftReason::NoGlyph { code }` | embedding would make the missing glyph permanent, where a reader with a better face draws it (`a_code_the_face_has_no_glyph_for_leaves_the_font`) | 9.6.6.4 |
| Embedding a missing font that is written directly into a resource dictionary, that a form field's `/DA` may draw with, or that a Type 3 font's own `/Resources` names | `LeftReason::NotAnObject`, `FieldResource`, `Type3Resource` | there is no object to address; a field may draw any character; the codes are credited to another font | 12.7.3.3, 9.6.5 |
| Embedding a missing font whose cut still advances a drawn code otherwise than its width, or a TrueType font with a drawn code that reads as no text | `LeftReason::WidthsDisagree { code }`, `LeftReason::NoText { code }` | embedded, the font would fail ISO 19005's metrics clause, or state no text for a code where only its `/ToUnicode` can (`a_face_that_cannot_meet_a_clause_is_left_and_named`) | ISO 19005-1 6.3.6, 6.3.8 |
| Embedding a missing composite font whose face is not a CID-keyed CFF of the font's own character collection, or whose collection is `Identity` | `LeftReason::NotOfItsCollection` | any other face is drawn under the font through a character, and embedding it would make that approximation of each CID the font's own in every reader (`a_composite_font_whose_face_is_not_of_its_collection_is_left_and_named`) | 9.7.4.2 |
| Taking in a stream whose file its host has not, whose file is past a bound, whose `/F` comes to no name a host can be asked for, or whose file is under one of the document's crypt filters | `ExternalRefusal::Missing { name }`, `Refused { name, refusal }`, `Unnamed`, `Encrypted`, in `ExternalReport::left` (`a_missing_resource_is_a_typed_refusal`, `a_host_is_asked_for_each_file_by_one_name`); the stream stays in its file and the rest are taken in | what a stream holds is that file's, and a file written with something else in its place would say that it was whole | 7.3.8.2, 7.4.10, 7.11 |
| Writing a file as it is made with an option that takes a document that is all there | `SinkRefusal::{ObjectStreams, Linearized, GarbageCollection, Deduplication, Roles, Brotli, UndoneFilters, VerbatimMetadata, LegacyEncryption, Update}`, before a byte is written (`what_takes_a_whole_document_is_refused`) | each needs an object that is written already, or one that is not there yet; the file opened again is saved with any of them | [design/streaming-open.md](../design/streaming-open.md), *What cannot be streamed* |

## Verified

`crates/tinker-pdf/tests/accessible_html.rs` parses the semantic HTML of every tagged
document that the tree commits as a browser parses it, and walks the structure tree with the
text of its pages, and holds the two to the same list of what a reader is told: the texts in
their order, the headings with their levels, the items of each list with their labels, the
cells of each table with what they span and head, the figures with their words, and the
formulas (`every_committed_tagged_document_reads_back_as_its_structure_tree`). Whatever it
writes there and in `hostile_input.rs`, the parser finds no error in.

`crates/tinker-pdf/tests/writers.rs` has the own call of every format by its name, and holds
the one writer to its bytes for documents that the tree commits and one that is made, under
the defaults at few pixels a page and under options that are none of them, for all of their
pages and for some, in order and out of it. A format that is registered and has no own call
there fails it.

In-module tests in `crates/tinker-pdf-cos/src/write/` pin the load-bearing
invariants by name: `an_incremental_update_preserves_the_original_bytes_exactly`,
`an_update_over_an_unchainable_document_writes_no_prev`,
`edit/tests.rs`'s `an_update_section_is_written_without_copying_the_original`
(the section copies none of the original, the whole save copies it once, and
the two are one file whose update reopens at `Trust`),
`the_cross_reference_table_always_has_its_free_head` (every entry exactly
twenty bytes), `a_stream_that_already_declares_a_filter_is_handed_through_untouched`
(both directions, so it cannot pass on a writer that stopped compressing),
and object-stream round-trips through the engine's own reader.

`crates/tinker-pdf/tests/optimise.rs` holds the presets over the documents the
tree commits and over pages of pictures finer than each of them leaves alone,
masked ones among them (`each_preset_validates_and_renders_within_its_tolerance`):
each is strictly valid under each preset, draws the same pixels wherever no
image was brought down, has in every sample of one that was a value between
those it is made of, and on the pages of pictures in every pixel one between
those the document has within the distance above. The table of what they save is
weighed again there where the document is a PDF of `testdata/`
(`the_savings_table_is_the_censuss`), and `determinism.rs` pins the file of one
page under `Screen` ([determinism](determinism.md)).

`crates/tinker-pdf/tests/brotli_write.rs` holds the Brotli coding over the
documents the tree commits, the PDFs and what the books and fixed documents
convert to: each written with it validates strictly, draws the same pixels and
reads the same text, with every stream that Brotli shortens coded and every
other as it came (`every_committed_document_is_written_with_brotli_and_reads_the_same`).
Every layout — object streams, linearized, encrypted, and on four threads —
declares the extension in the clear, a level never changes what a document
reads as, and a document says it uses the extension as long as it does and no
longer. `pubsec_write.rs` holds a sealed one, `pdfa_writer.rs` that a
conforming PDF/A document stops conforming by the filter's name and nothing
else, and `write/coding.rs`'s own tests the declaration's merge with what a
catalog already says and the offsets behind a header that changed length.

`crates/tinker-pdf/tests/write_options.rs` holds what a save does with the
filters of streams over the same documents: with them undone, as text, and both,
each validates strictly, draws the same pixels and reads the same text, no
stream of one that is decompressed has a filter, and one that is text has nothing
but ASCII in it (`decompress_and_armour`). It holds every layout and a file that
came in every layout to the same (`every_layout_is_decompressed_and_armoured`),
an update to what it writes alone (`an_update_is_decompressed_and_armoured_alone`)
and the threads to no difference (`a_save_on_threads_is_decompressed_the_same`).
Compressed anew at each effort, each of the documents, and one of a picture coded
in the ways that none of them has one, is the document it was with no stream of
it longer, and the test prints what each comes to (`recompression_and_effort`);
and so it is in Brotli, of what a save deflated (`brotli_recompression`), at each
level and in each layout, and in Flate again
(`brotli_recompression_in_every_layout`). A save of one role does to the streams
that have it what one of every role does, and leaves the rest the bytes they came
as (`compress_by_role`). In each syntax a file has the objects it has in the
others, laid out in each way, compressed, as text and as an update
(`pretty_and_compact_syntax`).
One level down, `crates/tinker-pdf-cos/tests/stream_filters.rs` compares each
stream's data before and after, over one stream of every kind there is: under
predictors, chains, a `/Crypt` filter, an image codec, a filter no reader has,
and cut short. `image_recode.rs`'s `codec_images_recode` holds an image of every
codec to the samples it is written as.

`crates/tinker-pdf/tests/incremental_reopen.rs` holds `write::append` on the
public surface: `an_annotation_edit_saved_and_reopened_parses_only_what_changed`
counts a one-annotation edit of a generated 1 000-page file — its rows the
changed object's and the free head's, no object parsed, every count the one
the same edit of a 10-page file gives — and renders and extracts every page of
the reopened document as a fresh open of the joined bytes does; the rest hold
the update to the incremental save's section, compressed and on threads, the
font provider, archive report and security carried, the cache budget kept in
a cache of the reopened document's own, an update to an update, an
untouched editor, an editor of another document refused, every `FullOpen`
reason the facade can meet, and a source that cannot supply the file refused
with the range it missed.

`crates/tinker-pdf-cos/tests/streaming_write.rs` writes one document an object at a time,
in calls of one and of several, and holds the bytes to the rewrite's under every option that
is not refused, alone and together, encrypted among them; in another order, to the same
objects, read back from the file; and what each object is written as to what it was handed
over as. `write/sink.rs`'s own tests hold where objects begin to a plain list of it, a file
that runs past ten digits to the stream that places its objects, and what is refused of an
object to leaving the file as it was.

The encrypted incremental update has two tests of its own in
`crates/tinker-pdf-cos/tests/strict_validator.rs`, and they are a pair on
purpose: one asserts the appended string comes back through the reader, the
other asserts it is **not** sitting in the file's bytes in the clear. The
round trip of every method against its own decryption is one level down, in
`crates/tinker-pdf-crypto/src/handler.rs`.

`crates/tinker-pdf-cos/tests/linearized.rs` checks byte offsets against the
bytes — a file can open perfectly with page one scattered through the
middle, which a round-trip cannot see. `tests/linearized_numbering.rs` checks
the *numbers* the same way: it derives every page's first object by Annex F's
own arithmetic — `/O`, then object 1, then each page's declared count added to
the one before — and asks the document whether the number it produced is the
page it claims to be. Over files this project did not write, that sweep is
`validate/hints.rs`'s `annex_f_numbering`, where the hint decoder lives.
`crates/tinker-pdf-cos/tests/strict_validator.rs` then reads the file again
with the leniency ladder **off**: the frame, the
cross-reference sections as the bytes spell them, the trailer's Table 15
entries, stream extents against `endstream`, and Annex F's hint tables
decoded by a reader that shares nothing with the writer and is held to the
file's own object extents. `tests/validated_output.rs` reads the writer's
whole object surface back out of the dictionaries — graphics states, groups,
gradients, patterns, a composite font down to its `/W` and `/ToUnicode`,
links and outlines with their counts and back-links — because every one of
those entries is one the *typed* readers supply a default for.

What that costs is stated where it is spent: this is this project's own
parser reading this project's own writer, so the one thing it cannot
establish is that anybody else accepts these files.

The facade's door has tests of its own in
`crates/tinker-pdf/src/write.rs`. `the_default_save_cuts_the_programs_down`
and `keeping_is_asked_for_by_name_and_reported_as_kept` are the two policies;
`the_two_doors_differ_and_the_difference_is_pinned` holds them apart — the
same editor written through `DocumentEditor::save` carries the whole vendored
face and written through `write::save` does not, so the difference between the
two doors is a tested fact rather than a sentence on this page — and
`an_incremental_save_says_the_originals_are_still_in_the_file` asserts the
prefix invariant and the outcome variant together.

Three are about disclosure, which is what the door is for.
`a_redaction_saved_the_ordinary_way_does_not_carry_the_removed_glyphs` redacts
a line and then saves with `SaveOptions::default()` — no policy named, nothing
asked for — and reads the removed letters' absence out of the output program's
own `loca` and `glyf`;
`keeping_the_programs_leaves_the_redacted_letters_outlines_in_the_file` is the
counterfactual under `FontPolicy::Keep`, so "the default is what changes this"
is measured rather than asserted; and
`a_program_left_whole_means_the_disclosure_is_not_out_of_the_file` pins
`removed()` against a report with one `FieldResource` entry in it, which is
the case where "the pass ran" and "the file is clean" come apart.

Stream deduplication is held at two levels. `crates/tinker-pdf/tests/stream_dedup.rs`
embeds the vendored Liberation Serif twice under two font dictionaries and
shows a deduplicating rewrite carries it once — both descriptors name one
`/FontFile2`, the file shrinks by the face — and **renders the page byte for
byte as before**; the output passes the strict validator. The two fonts alone
could not make that render fail on a wrong merge, since they embed one program
and draw the same glyphs whichever each names, so the same page draws two
images under equal dictionaries whose samples differ: a merge that did not
compare their bytes would draw one image twice, and the test asserts they stay
two objects besides. The render guards that class of swap — a merge that
looked at too little — and a swap behind a colliding hash rests on
`dedup.rs`'s injected-hash test below, since no colliding XXH64 is built
here. Beside it: equal bytes under different
`/DecodeParms` stay two, a zlib stream of stored blocks and the encoder's
output of the same content merge (the comparison is on decoded bytes), two
damaged streams that decode to the same prefix stay two, an incremental
update merges nothing, and an image `import_page` copied twice merges to one
when its dictionary names nothing indirect and stays two when its
`/ColorSpace` is a reference (`an_imported_image_merges_unless_its_dictionary_names_a_copied_non_stream`,
the limit the paragraph on `import_page` above states).
`crates/tinker-pdf-cos/src/dedup.rs`'s own tests cover
what a real hash is not made to do here: an injected hash that collides on
everything, under which only true duplicates merge; four copies of streams
whose dictionaries differ, which merge with nothing decoded
(`byte_identical_encodings_merge_undecoded`); the fixed point through
two forms naming two copies of one image; the trailer redirected; and the
`/OBJR` and cross-reference holds. What a merge's deduplication decodes is
the counted guard A6 in `crates/tinker-pdf/tests/guards.rs`
(`a6_merge_deduplication_decodes_no_copy_and_each_differing_encoding_once`):
four documents of a hundred pages merged and saved decode none of the copies
of the face their imports make, and each encoding that differs under the
dictionary the pages' contents share with the face once, by the save's own
count; the face's copies leave one program, and every page keeps a content
stream of its own.

Streams in other files are `crates/tinker-pdf/tests/external_streams.rs`, whose
document is written twice: once whole, and once with its content, two images, a
form and a font in other files and a decoy in each one's place.
`an_external_stream_saves_self_contained` holds the save of the second to the
first, stream by stream and pixel by pixel, with no key left that names another
file; `an_external_image_recodes` holds the images coded again and resampled to
the same report, streams and page as those that were whole. The rest hold each
spelling of a file's name to the one it is asked for by, a file past a bound to
its refusal, a stream no save writes to being asked of nobody, and a file taken
into an encrypted document to being encrypted there.

The image pass is `crates/tinker-pdf/tests/image_recode.rs`, and every
expected answer there is the generator's input or arithmetic done in the file.
`the_default_save_leaves_every_image_as_stored` holds a default save equal,
byte for byte, to the font pass and the serializer alone, with every image
stream as stored. `lossless_codings_give_back_exactly_the_samples_written`
saves eight-bit grey and RGB, four-bit grey and an indexed image deflated, and
a one-bit grey image and a stencil mask under each of deflate, G4 and JBIG2,
and reads back exactly the samples the test wrote and a page drawn to the same
pixels. `bilevel_images_symbol_code` does the same with a scan of letters, a
stencil of it, a fax and a JBIG2 page, coded as their symbols: a dictionary in
the stream `/JBIG2Globals` names, a text region and a generic one in the
image's own, in fewer bytes than one region takes, where an image that repeats
nothing is one region to the byte. `an_image_coded_as_symbols_never_lengthens_its_file`
hands the pass an image that is those very segments in one stream, with a
comment after them of a length to try, and holds the file to being shorter than
the one that keeps the image wherever the pass recodes it, encrypted and in the
clear. `downsampling_is_an_exact_box_filter_at_the_finest_placement` places
one image twice and another only inside a form whose `/Matrix` halves it, and
holds the factors, the dimensions and every block mean against a box filter
written in the test, and `recode.rs`'s
`the_reduction_is_measured_on_the_paper_of_the_pages_unit` holds a placement
on a page whose `/UserUnit` is 2 to the factor its resolution on the paper
gives. `images_in_patterns_glyphs_and_masks_resample` draws an image only
through a pattern's cell — painted by a fill, a stroke, text and a stencil
mask, nested to the depth the renderer draws and a cell past it, and at more
than one size — a Type 3 glyph or a soft mask's group, in its own resources
and in the page's, and holds each to the factors arithmetic on its transforms
gives; `recode.rs`'s
`a_cell_is_walked_once_for_each_way_it_is_painted_finer` counts the walks of
a cell painted at a thousand sizes and in two hundred turns.
`every_filter_equals_its_computation` holds each filter, over hard edges in
grey, RGB and CMYK and at a resolution no whole factor gives, to every old
sample weighed in every new one by the table above, a soft mask and a JPEG 2000
image's own opacity among them, each mean within a thousandth of a level of
the kernel's own before it is rounded, and a threshold on either side of the
image's resolution to resampling it or leaving it as stored; `resample.rs`'s
tests do the same at sizes that end a band of columns and at more samples to a
new one than its weights are kept for.
`jpeg_decodes_within_the_bound_the_callers_tables_give`
codes a textured grey and RGB image with the caller's tables, finds exactly
those tables in the DQT segments, and holds every sample within a bound
computed from them: T.81 A.3.3's basis applied to half of each quantiser,
widened by what a 1/16384 basis and a flooring integer IDCT can add, and for
RGB carried through T.871's inverse with the encoder's rounding and the
decoder's truncation. `a_jpeg_takes_a_preset_by_name_and_its_layout_changes_no_sample`
finds each preset's tables in the DQT segments, and the same samples and the
same page under either process and on either Huffman tables.
`codec_images_recode` codes JPEGs, JPEG 2000 images, faxes and JBIG2 pages — a
spot colour, a YCCK frame of another size than its dictionary's, four-bit
indices, sixteen-bit inks, an opacity of the codestream's own, stencils —
under every lossless coding their kind takes, and holds each to the samples,
the space and the `/Decode` it was read with and the page to the same pixels;
`a_codecs_image_is_coded_as_a_jpeg_and_averaged_as_any_other` holds them to
the caller's tables' bound as JPEGs and to the box filter's means when
averaged, and `an_image_nothing_is_asked_of_is_not_decoded` counts the decodes.
`what_cannot_be_kept_is_left_whole_by_name` and
`what_a_stream_cannot_say_of_a_codecs_image_is_left_whole` reach every
`UntouchedImageReason` a page can, and
`a_hostile_document_never_panics_the_pass` saves mutated documents, codecs'
images and a scan among them, under five policies.

The embedding pass is `crates/tinker-pdf/tests/embed_missing.rs`, over faces
`tests/embed_support` builds byte by byte, each glyph a box of its own size so
another glyph is other pixels.
`a_rewritten_document_draws_as_its_provider_face_drew_it` renders a
standard-14 page and an unembedded TrueType page through the provider, saves
each asking for the pass, and renders and reads the output with no provider
at all: the same fingerprint, the same text, a TrueType font that embeds a
subset named after the face, and the output held to the strict validator.
`the_embedded_face_is_cut_to_the_drawn_glyphs` reads the cut back glyph by
glyph; `a_cff_answer_is_embedded_as_type1c` takes a bare CFF and an
`OpenType/CFF` face; `each_width_mismatch_is_a_typed_warning` and
`a_cff_faces_widths_are_set_too` hold a face two of whose advances differ
from `/Widths` to exactly two warnings carrying both widths, a
metric-compatible face to none, the page to its fingerprint and the
program's advances to the dictionary's;
`the_rewritten_document_passes_the_pdfa_font_rules` claims each fixture's
output — TrueType and CFF answers, a Symbol and a ZapfDingbats page — as
every part and level `validate_pdfa` reads and finds nothing under a font
clause, where the page as it was fails the embedding clause;
`every_truetype_font_takes_the_symbolic_form` reads the written dictionary,
flags and `cmap` back; `a_symbol_page_draws_as_its_provider_face_drew_it`
holds Symbol and ZapfDingbats to their fingerprints and text;
`a_face_that_cannot_meet_a_clause_is_left_and_named` leaves two codes sharing
a glyph at two widths and a face of sixteen units per em;
`the_new_faces_are_cut_whatever_the_font_policy` holds
`FontPolicy::Keep` and `Subset` to one cut and the font pass's report to the
document's own programs;
`a_composite_font_with_a_face_of_its_collection_draws_as_before` embeds a
composite font under a bare and an `OpenType/CFF` CID-keyed face of its
collection, holds the page to its fingerprint and text, reads the new
descendant, descriptor and program back and finds nothing under a font clause
at any part and level, and
`a_composite_font_whose_face_is_not_of_its_collection_is_left_and_named`
leaves it under every other face; and the rest reach every other
`LeftReason` — a declined request, the three `fsType` refusals beside the
permissions that embed, a code the face has no glyph for, a face with no
`cmap`, a font written into the resources, one a field's `/DA` names and one
a Type 3 font's `/Resources` names — and
`a_save_that_asks_for_nothing_embeds_nothing` holds a save of a document
missing no program to the bytes of one that did not ask.

`crates/tinker-pdf-cos/tests/encrypt_on_save.rs` round-trips encrypted
output ([encryption](encryption.md)); `tests/page_operations.rs` and the
forms suites save through both modes. The document byte-hashes in
`crates/tinker-pdf/tests/determinism.rs` pin writer byte-determinism —
object numbering, dictionary order and stream framing frozen as bytes
(ruling 4, [determinism](determinism.md)).

**And it runs at scale.** Every corpus file this engine reads cleanly is
rewritten in memory and the rewrite is validated, and `corpus/ratchet.json`
holds the rate.
