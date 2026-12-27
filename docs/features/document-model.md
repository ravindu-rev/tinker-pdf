# Document model

Everything a document says about itself before a content stream is opened:
identity (`/Info`, the format version), shape (the page tree and its
geometry), navigation (outline, destinations, page labels, links, actions)
and payload (attachments, XMP). Every structure here is a tree walk over an
untrusted graph, so every walk carries the same equipment — a visited set, a
depth and entry cap, and a typed warning naming what was tolerated
([ruling 10](../rulings.md)).

## What it does

**Metadata.** All nine `/Info` fields (14.3.3), looked up in the trailer
(7.5.5 Table 15) and, for producers that put it there instead, the catalog.
Absent-not-empty is a contract: a key the document never wrote is `None`, a
key holding `()` is `Some("")`, and whitespace survives untrimmed — a viewer
shows "(untitled)" for one and a blank field for the other, and nothing
downstream can recover the difference once collapsed. `/Trapped` (7.7.2,
Table 349) carries the same distinction one level in: it is a name, not a
string, read as `Trapped::True`/`False`/`Unknown`, where `Some(Unknown)` is
the document answering — including with a name outside the three — and
`None` is the document silent. Text strings decode per 7.9.2.2: UTF-16BE
behind `FE FF`, PDF 2.0's UTF-8 behind `EF BB BF`, PDFDocEncoding (Annex D)
otherwise, with damage becoming U+FFFD rather than an error; 0xA0 is the
Euro sign Table D.2 puts there, not Latin-1's no-break space.
`encode_text_string(text, version)` is the inverse and the only writer of
text: PDFDocEncoding when every character has a code Annex D defines,
otherwise UTF-8 behind `EF BB BF` for a document declaring 2.0 or later and
UTF-16BE behind `FE FF` for one declaring less — the UTF-8 form is new in
2.0, and a 1.x reader would show its mark as three characters. Text whose
PDFDocEncoding would itself begin `FE FF` or `EF BB BF` (`þÿ…`, `ï»¿…`)
takes a marked form, since it would otherwise read back as a mark. `/Info`,
outline titles, field values and the editor's annotation text all go
through it, and read back byte-exact (`text_string_roundtrip.rs`). Dates parse
leniently per 7.9.4 through `Metadata::created()`/`modified()`, with the raw
strings kept beside them.

**Version.** The later of the header's (7.5.2) and the catalog's `/Version`
(7.7.2), because that entry exists to let an incremental update *raise* the
version without touching header bytes a signature covers — a stale
`/Version /1.4` cannot demote a 1.7 file. The two are compared as the `M.N`
number pair 7.5.2 spells, never as text, so 1.10 outranks 1.9; a version
that does not parse is absent, not zero. A document stating no readable
version anywhere reports the 1.7 baseline and says so with
`WarningKind::HeaderMissing`, so the guess is on the record. Reporting a
version is not enforcing one: no feature is gated on it.

**Page tree.** One walk (7.7.3) builds the whole index: pages in document
order, each with the four inheritable attributes of 7.7.3.4 — `/Resources`,
`/MediaBox`, `/CropBox`, `/Rotate` — already resolved. What a node states, its
`/Kids` and `/Count` and each corner of a box too, is read in its dictionary or
behind a reference, as any value may be written (7.3.10;
`a_tree_is_read_wherever_what_its_nodes_state_stands`,
`a_pages_boxes_and_its_rotation_may_be_objects_of_their_own`). A node without `/Kids`
is a leaf whatever its `/Type` claims, because plenty of files claim nothing.
What several nodes list is under each of them, so a page listed twice is in the
document twice, and a node listed under itself is not entered again
(`a_kid_listed_twice_is_no_cycle`).
The ways through nodes that list each other are more than can be followed, so a
walk follows each list of kids once and as many kids again as
`limits::MAX_KIDS_FOLLOWED_AGAIN`, and says that it stopped
(`nodes_that_list_each_other_are_followed_up_to_a_bound`). Geometry is
normalised: corners ordered, `/CropBox` clipped to `/MediaBox` and equal to
it when absent (7.7.3.3), and `/Rotate` reduced to {0, 90, 180, 270} with
off-quarter values rounding to the nearest turn. A walk holds each resource
dictionary it reads once, whether the pages that read it inherit it, name it or
are one page listed again, so what the pages take grows with the file and not
with the dictionary by the number of pages
(`pages_share_the_resources_they_read`).
What a page draws is the stream its `/Contents` names, or each of an array of
them in turn, the array written inline or an object of its own.
`/Count` is a claim like any other: a document that lies about it gets
counted by walking instead of believed. Counting the pages keeps that walk as
the document's **page index**, shared by every clone of the `Document`: once
it is built, a lookup copies its page out of it and a read of every page reads
it, without walking again, and the walk's warnings are raised that once. No
lookup builds it, so a viewer paging through a streamed file's hint tables
never fetches the pages it does not show. A password drops it with every
object read before it, and the next count builds it again from plaintext; a
count during which a streamed read missed keeps nothing, so the count after
the host has the bytes walks the tree again.

**One page by index**, before the pages are counted, descends by `/Count`
rather than walking: from the root,
a node's kids are read in order, a leaf counting one and a node its own
`/Count`, and the lookup enters the kid that holds the page, carrying the
inherited attributes down the path as the walk does — so it reads its root and
at most fan-out kids at each level under it, and never a kid after the one it
enters. It hands back the walk's page for every tree whose counts are honest.
A count that is not a non-negative integer, kids whose counts pass their
node's, a leaf reached before the index runs down, a node or a list of kids met
twice on the path or a path past the depth cap sends the lookup to the walk,
with a `PageCountMismatch` naming the node; an index past the root's own
`/Count` goes to the walk without one, and an index at or past `MAX_PAGES`
finds nothing, as the walk does. A linearized file's first-page entry and hint
tables are asked first.

**What a page draws.** `/Contents` is one stream or an array of them, written
in the page's dictionary or behind a reference, as any value may be (7.3.10):
what the entry names decides which it is
(`contents_reached_through_a_reference_are_what_it_names`). The parts that
decode are joined with a line feed after each, since 7.7.3.3 lets one end
where a token does and no white space follow it. A stream that the array names
again is not decoded again, and what is read of one page comes to
`limits::MAX_PAGE_CONTENT` at most: from the first stream on that there is no
room for none is read, and `WarningKind::ContentTruncated` names the page
(`a_page_that_names_a_stream_over_and_over_is_read_as_far_as_there_is_room`).

The three production boundaries of 14.11.2 — `/BleedBox`, `/TrimBox`,
`/ArtBox` — are read beside them and are **not** inherited: Table 30 marks
four attributes inheritable and these are not among them, so a value on a
`/Pages` node describes no page. Each defaults to the page's crop box
(Table 30) and is reduced to its intersection with the media box
(14.11.2.1); one that misses the media box entirely reads as the crop box,
the way a crop box that misses it reads as the media box. `PageBoundary`
names the five, and is also what a viewer preference's area and clip
entries hold.

**A page's unit.** `Page::user_unit` is the page's `/UserUnit` (Table 30): how
many points, each 1/72 inch, a unit of its default user space is — the page's
own entry, which a `/Pages` node cannot hand down, and 1 where the page states
none or none that is a finite number above zero. What a page is on paper has
it in: `Page::size` is the crop box as displayed, turned and in points, and a
render at 72 dpi is a pixel a point whatever the unit
([rendering](rendering.md), page geometry). What stands on a page is in the
page's units, as the file's own numbers are: its five boxes, its text and its
images' placements, its links and annotations, destinations, and every
coordinate an edit takes or an extractor hands back. So two of those compare
as they are, and `Page::user_to_view` and `view_to_user` carry a point of the
page to a picture of it and back. A page with no `/UserUnit` has a unit of a
point, and the two are one space (`user_unit_pages_measure_in_their_unit`,
`the_user_unit_is_the_page_s_own_and_sizes_it_in_points`).

**Viewer preferences.** `/ViewerPreferences` (12.2) is read whole and typed:
all eighteen entries of ISO 32000-2 Table 147, the six flags, the page mode,
the reading direction, the four area and clip boundaries, print scaling,
duplex, tray selection, the page ranges (numbered from 1, as the table numbers
them), the copy count and 2.0's `/Enforce`. Each is an `Option`, because
absent-not-default is the same contract `/Info` keeps: a document stating
`/Direction /L2R` said something a document stating nothing did not. A value of
the wrong type or a name the table does not define reads as absent — the table
has a processor use the default then, which is what absent means — and a
half pair in `/PrintPageRange` is dropped.

**What the catalog says of the whole document.** `language()` is its `/Lang`
(14.9.2), a tag or the empty text that says that the language is not known;
`page_mode()` and `page_layout()` the panel it opens with and how its pages are
arranged then, `/PageMode` and `/PageLayout` (7.7.2); and `mark_info()` the three flags
of `/MarkInfo` (14.7.1). As with the preferences, a value of the wrong type or a name
the standard does not have is one the document does not state
(`a_setting_is_read_wherever_it_is_and_nothing_is_made_of_what_is_none`). `/Marked` is
what the file claims; whether its tags hold up is
[PDF/UA validation](pdfua.md)'s to say.

**Name and number trees.** One module (7.9.6, 7.9.7) reads every tree a
document has: `/Dests`, `/EmbeddedFiles`, `/JavaScript`, `/PageLabels` and a
structure tree's `/ParentTree`. Keys are byte strings matched literally, never
text-decoded first. A tree is read the same wherever its parts stand: its root an
object of its own or written in place, since Tables 28 and 31 ask for no reference,
and a node's arrays and keys direct or behind references
(`a_tree_is_read_wherever_its_parts_stand`, `a_table_written_in_place_is_read`), so
`name_tree_of`, `number_tree_of` and `number_tree_lookup_of` each take the value a
dictionary has the tree by. Full enumeration walks every leaf, and sorts
afterwards, because enough producers break the sorted-keys promise. A node is
read once however many name it (`a_node_that_several_name_is_read_once`), and so
is an array of entries or of kids that is an object of its own
(`an_array_that_several_nodes_name_is_read_once`). A targeted lookup
(`name_tree_lookup`) descends by `/Limits`, skipping
subtrees whose declared range excludes the key — and a node whose `/Limits`
are missing or malformed is descended into anyway, since a damaged index is
no evidence the entry is gone.

The writers sit beside those readers. `write_name_tree` and
`write_number_tree` sort their entries (bytes for names, integers for
numbers), write up to 64 as a single root with `/Names` or `/Nums`, and past
that as leaves of 64 with `/Limits` under intermediate nodes of up to 64
`/Kids`, under a root with no `/Limits` (Table 36). Each node goes to a sink
the caller supplies, which is how both the editor
(`DocumentEditor::add_name_tree`, `add_number_tree`) and a caller assembling
an `ObjectSet` allocate. A key given twice is refused with
`TreeWriteError::DuplicateName` or `DuplicateNumber`, naming it — which of two
values the caller meant is theirs to decide, and a reader handed both finds
whichever its search reaches first — and more than `MAX_TREE_ENTRIES` entries
is refused as `TooManyEntries`, since the reader stops there. A refusal
writes nothing. `tree_writer.rs` reads every shape back through the three
readers above, `/Limits` descent included. An edit that files something in a
tree the document has (`attach_file`, `add_named_destination`) writes the tree
anew with all it had: two entries under one name both stay
(`two_entries_of_one_name_stay_two`), and a tree that goes on past what a reader
walks is left as it is, the edit refused as `TreeWriteError::ReadShort`
(`a_tree_that_is_read_short_is_not_written_over`).

**Destinations.** `Destination` is a three-variant enum — `Explicit` (a
page and a `DestKind` view), `Named` (bytes to look up in the document's own
tables) and `Uri` — and the three are never conflated, in either direction
([ruling 6](../rulings.md)). Reading never collapses a URI into a name;
writing round-trips each variant to its own syntax (12.3.2.2 Table 151 for
arrays, 12.6.4.7 for URI actions), and the reader and writer for each form
live in one file so they cannot drift. All eight view kinds of Table 151
are read, with `null` components kept as `None` — "leave the current value" —
and a zoom of 0 folded onto `None` because 12.3.2.2 gives both spellings
one meaning. Named destinations resolve through the `/Names` → `/Dests`
name tree (12.3.2.3) and the legacy catalog `/Dests` dictionary, accepting
the entry as a bare array or a dictionary carrying it under `/D`. `/Names`
may be a direct dictionary or a reference (7.7.2), and both are followed.

**Named destinations are written too.** `DocumentBuilder::add_named_destination`
registers a name for a page index and a view, and `finish` writes the
catalog's `/Names /Dests` tree through `write_name_tree`; `Target::Named`
puts the name in a link's or an outline entry's `/Dest` as a byte string, and
it reads back as `Destination::Named` — the name, never the array it stands
for. A name that is not registered at `finish`, or whose page never arrived,
is dangling and is refused: the link is not written and the outline entry is
written as a heading, and `dangling_destinations()` names each such name
beforehand. `DocumentEditor::add_named_destination` adds one to an existing
document, rewriting the tree with every old entry plus the new one.

**Outline.** The `/First`/`/Next` walk of 12.3.3, cycle-guarded on both
axes, titles decoded as text strings, the open state from the sign of
`/Count`, and each entry's target taken from `/Dest` or its `/A` action
with `/Dest` winning where both exist. How a title is shown is an entry's
`OutlineStyle`: the colour of its `/C`, each component held to 0 to 1 and none
where `/C` is not three numbers, and the two bits of `/F` for italics and bold
(`a_titles_style_is_read_as_far_as_it_is_one`). An absent `/Outlines` is an empty
outline, which is an ordinary answer and not an error.

**Articles.** An article (12.4.3) is a text that runs on over parts of pages.
`article_threads()` reads the catalog's `/Threads`, each as an `ArticleThread`: what
its information dictionary says of it, a `Metadata` like the document's own, and its
beads, every one a page and a rectangle of it, in the order the text is read in, which
is the way their `/N` entries lead from the first. The beads of an article go round,
its last leading to its first. Where they do not, for one leads nowhere or back into
the middle, they are read as far as they go, with `WarningKind::ArticleBroken`. That
also says that an article was listed a second time, and is read once, and that the
articles say more of themselves than is read, which is 64 MiB of text in all. A bead
that is on no page of the document or has no rectangle is left out of its article, with
`BeadUnplaced`, and one that two articles lead to is in the first of them
(`beads_that_do_not_go_round_are_read_as_far_as_they_go`).

**Presentations.** What a page does where its document is shown as one is two entries
of its own (12.4.4). `Page::transition()` is its `/Trans`, how it comes to the screen in
the place of the page before it: a `TransitionStyle`, one of the twelve of Table 162
with each thing that style goes by, and how many seconds it takes.
`Page::display_duration()` is its `/Dur`, how many seconds it stays before the next one
comes unasked. An entry of a transition that is not there, or not what the table has for
it, is read as the default the table states, and a style it does not have as the new page
put in the place of the old (`a_transition_is_read_as_the_table_has_it`).
`transitions::frame` makes what a host shows of the two pages meanwhile
([rendering](rendering.md), "Transitions").

**Actions and links.** An action (12.6.4, 12.7.5) is read as data, and nothing is
performed by reading it. `Action` has an arm for each of the twenty types there are, with
what its table lists (`every_action_type_reads_into_its_arm`), in the types that
`form_actions` has:

- `GoTo`, `GoToR`, `GoToE`, `GoToDp`, `Thread` and `GoTo3dView` go somewhere, the third to
  a file that is embedded, by a way that is a list of steps from file to file;
- `Uri`, `Launch`, `Named`, `Sound`, `Movie`, `Rendition` and `RichMediaExecute` open or
  play something, and `Trans` says how what the others changed comes to the screen;
- `Hide` and `SetOcgState` show and hide annotations and layers;
- `SubmitForm`, `ResetForm` and `ImportData` are a form's, the flags of the first told as
  the format they ask for, what it sends made by `submission`, and the file that the last
  names put into the form by `import_data` ([forms](forms.md));
- `JavaScript` has a script, read within the bounds of the form's ([forms](forms.md)).

What a rendition action plays is read by `Document::rendition`, and the sound of a
sound action by `Document::sound` ([editing](editing.md), "Multimedia").

An entry that is not there, or is not what its table has it be, is the default the table
states, and `None` where it states none. An action of another type is `Action::Other` with
its `/S`, which `Action::subtype` gives for any. So is one that cannot be performed as it
says, an embedded go-to one step of which leads nowhere or back into the way, the second
with `WarningKind::ActionCycle` (`a_way_to_an_embedded_file_ends`). The file of a `GoToR`
or a `Launch` is the bytes its specification has under `/F`, or under the first of the
other keys a name may be under (`the_file_of_an_action_is_named_by_any_key_there_is`). Any
number of annotations may name one action, so what is read of them for one page comes to
`limits::MAX_ACTION_BYTES` at most: past it an action is told by its type, with
`WarningKind::ActionsTruncated`.

`Document::actions_of(holder)` lists all that activating a link, another annotation or an
entry of the outline sets off, in the order in which it is performed (12.6.2): the action
of its `/A`, and after each those of its `/Next`, one or several, every one with what
follows it before the one beside it. `Document::action_chain(entry)` does so for the value
of any other entry that has an action, the catalog's `/OpenAction` or one of an `/AA`, and
`Document::actions_at(&place)` for a place that sets one off, by what that is: the document
opened, closed, saved or printed, a page opened or closed, and what is done to a field or an
annotation. `DocumentEditor::set_actions` writes them there ([forms](forms.md)). An
action that comes round to itself is not performed again, and `WarningKind::ActionCycle`
says so of it (`chains_walk_and_cycles_stop`). Actions that follow one another in more ways
than `MAX_KIDS_FOLLOWED_AGAIN` has room for are listed as far as that, with
`WarningKind::ActionsTruncated`.

`DocumentEditor::perform(action)` performs an action that is on the document alone, and hands
any other back as `Performed::Request`, for the host to do or to leave: the engine opens no
file, asks no network, starts no program, plays nothing and runs no script
(`engine_actions_apply`). Three types are on the document, and `Performed::Applied` says of
each what it has changed, what it names that the document has not, and which widgets could not
be drawn again:

- `Hide` (12.6.4.10) sets the Hidden flag of annotations or clears it, and leaves their other
  flags. A field stands for all of its widgets, and one that groups others for those of all
  beneath it.
- `SetOcgState` (12.6.4.12) sets the states of layers in the order it has them, a toggle from
  what those before it left, in the default configuration: what the document shows as it is
  opened. Unless `/PreserveRB` is false, a layer that is shown hides the others of each
  collection of `/RBGroups` it is in. `/Locked` does not hold an action back, since it is what
  a user cannot change by the interface (Table 101). An action whose layers are in so many
  collections that they would be looked at more than 2^24 times is done as far as that, with
  `WarningKind::ActionsTruncated`.
- `ResetForm` (12.7.5.3) restores the fields it is of ([forms](forms.md)).

What follows an action is not performed with it: a host performs those that `actions_of` lists
one after the other.

`Page::links()` reads
`/Subtype /Link` annotations only (12.5.6.5), in `/Annots` order, each with
its ordered `/Rect` and resolved target — and a link carrying neither
`/Dest` nor a usable `/A` is kept with `target: None`, because a reader
drawing link borders still has to draw that one. A page lists every link it has, also
those past what is read of where they go (`links_say_where_they_go_within_a_budget`).

**Attachments.** `/Names` → `/EmbeddedFiles` (7.11.4) lists every
attached file with its `/UF`-preferred filename (7.11.3), description,
declared size and the stream reference — the bytes deliberately not read,
so listing costs less than extracting. A specification's name and its `/EF`
stream are taken from the first of `/UF`, `/F`, `/DOS`, `/Mac` and `/Unix` that
has one, here, for an associated file and for the file an annotation attaches.

`Document::embedded_file_info(stream)` reads what the stream of any of them says
of its file (Tables 44 and 45): the media type, the size, the dates and the
checksum. `Document::embedded_file_data(stream)` reads the file, and holds it
against that. `/CheckSum` is the MD5 of the bytes, there to find a file that was
damaged and no proof of who wrote it, and the answer says how the two stand:
`FileChecksum::Matches`, `Differs`, or `Absent` where none is stated. Bytes that are
not those the checksum is of, or not as many as `/Size` says, are the file all the
same, since they are what there is of it; `Document::warnings()` has the stream
with `WarningKind::EmbeddedFileChecksum` or `EmbeddedFileSize`, once however often it
is read.

`tpdf attachments list` prints a line for each file, the document's own by its name and
one that an annotation attaches by that annotation's number on its page: its file name,
its type, its size, its dates and its description. `tpdf attachments extract --out DIR`
writes them out, and says of each whose bytes are not those its checksum is of
(`tools/tpdf/src/attachments.rs`, `files_are_extracted_as_the_facade_reads_them`). With
`--folders` each file of a portfolio is in a directory for every folder that it is in,
by the paths of `portfolio::paths` ([editing](editing.md), "Portfolios"), and a folder
that is there already is not written into (`a_portfolio_is_extracted_into_its_folders`).
`--name` narrows either to the document's file of that name, and `--page` and
`--number` to those that annotations attach. What a document calls a file is any text
at all, so what is written has a name of `extract`'s own making: its last part, with `_`
for what no system's file names can hold, and a number where two are the same. No name
leads out of the directory (`no_name_leads_out_of_the_directory`), and nothing that is in
it is written over.

**Portfolios.** A document whose catalog has a `/Collection` is shown as a list of the
files attached to it (12.3.5). `Document::portfolio()` reads that as a `Portfolio`:

- `fields`: what is listed of each file, in the order that the `/O` of each gives, each a
  `PortfolioField` with its key, what it is called to a person, its kind, and whether it
  is shown and may be changed. A kind is a detail that every file has of its own, a text,
  a date or a number, or what is known of the file itself, such as its name or its size.
- `sort`, the fields that the files are sorted by; `view`, how they are shown at first;
  and `initial`, the one that is opened first.
- `folders`: the folder that everything is in, with the folders in it.

`Document::portfolio_files()` has the attached files as the portfolio has them. In which
folder a file is its name says: one that is filed as `<3>report.csv` is `report.csv` in the
folder of the number 3, and the names that lead to that are its `path`. `details` is what
its item (7.11.6) lists of it, a value under a field each and what is shown before that
(`a_portfolio_reads_its_schema_and_folders`). An entry that is not what the standard has
there is one the document has not. A field of a kind that Table 155 does not have is left
out, a folder whose number another has, or that has none, has no file in it, and folders
that come round on themselves are read as far as they go, all with
`WarningKind::PortfolioBroken` (`a_portfolio_that_is_damaged_reads_as_far_as_it_goes`).

**Unencrypted wrappers** (ISO 32000-2 7.6.7). A document that anybody can open may
carry an encrypted one, as a cover that says what it is and what opens it.
`Document::encrypted_payload()` finds it: the attached file whose specification says
`/AFRelationship /EncryptedPayload`, and of several the one that the collection opens
first. It has the file's names and description, its stream, whose bytes
`embedded_file_data` reads, and what `/EP` says of its encryption, `/Subtype` and
`/Version`, as they are written. Those bytes are a document to open as any other, with a
password or by a host's `SecurityHandler` ([encryption](encryption.md)).
`wrapper::wrap(&mut editor, &NewEncryptedPayload::new(bytes, encryption))` makes a wrapper
of the document an editor has: the file attached and in the catalog's `/AF`, with those
entries, and a collection that opens it first (`/D`) and does not show a list
(`/View /H`). It is filed as `payload.pdf` unless the caller has another name for it,
which is not to be made of the document's own (7.7.4): anybody can read it. What the
cover has attached already stays. It refuses a cover that is encrypted itself, and to
carry what is no encrypted PDF. The entries are 2.0's, so the document is saved as that.
A builder writes the same specification for an associated file by
`NewAssociatedFile::encrypted_by`. What names `/Subtype` and `/Version` are to have is
not decided here: Table 28 says it, and neither of the sources at hand quotes that
([pdf20-deltas](../pdf20-deltas.md)), so the caller gives them; H-95 is the row for
the text.

**XMP.** `Document::xmp()` reads the packet of the catalog's `/Metadata` stream
(14.3.2) as an `XmpPacket`, and `xmp_metadata()` hands over its bytes as they
are. The model is ISO 16684-1's (`crates/tinker-pdf/src/xmp.rs`): a packet is a
set of properties about one resource (`about()`), each an `XmpEntry`, a name and
an `XmpValue`. A name is one in a namespace, and the prefix it is written with
is no part of it. What a value is made of is its `XmpForm`: a text, a URI, a
structure of named fields, or an array of values, unordered, ordered or of
alternatives. Its `language` (`xml:lang`) and its other `qualifiers` stand
beside that and change nothing of it. `in_language("de-CH")` takes the item of
an array of alternatives that is for a language: by its tag, else by one with
fewer subtags or of the same language, else `x-default`, else the first.

*What it is read from.* RDF writes nearly everything in more than one way, and
each of those that clause 7 allows is read as what it says: a property, a field
or a part of a qualified value as an element or as an attribute; a structure as
a node in the element, as `rdf:parseType="Resource"`, or as the attributes of
the element itself; a qualified value in each of those, by its `rdf:value`; and
a typed node, whose type qualifies the value. The packet may be in UTF-8,
UTF-16 or UTF-32, in either order, with a byte-order mark or without, and may
stand in an `<?xpacket?>` wrapper, an `x:xmpmeta` element, both or neither. The
XML is `tinker-pdf-xml`'s, and one place reads it (`xmp/markup.rs`); what stands
where in it is kept, for an edit.

*What is wrong with it.* No packet is refused. `defects()` tells what is not as
XMP has it, in the order it stands in, each an `XmpDefectKind` with what it is
about and how many characters stand before it: markup that breaks off, which is
read as far as it goes; characters that are none of XML's, which are U+FFFD;
what RDF has and XMP does not (7.9.3), read as what it says where that is plain
and left out where it is not; a name that is there twice; and a part that is
about another resource.

*How it is written.* `set` gives a property a value, `remove` takes one out,
`set_about` says what the packet is about, and `to_bytes()` writes it. **A
packet in which nothing was changed is the bytes that were read.** One that was
edited is those with the edits in them: a property that is changed is written
over where it stood, on one line, one that is new stands behind the last of the
node that has its namespace, on a line of its own where they are, and one that
is taken out takes its line with it. Comments, the layout, the prefixes and
what is no XMP stay. A namespace is declared where nothing round the element has
declared it, with the prefix that stands for it there, else with the packet's
own, else with the one the namespace is known by. The white space that a writer
leaves behind the graph for later edits, a hundred characters of it or more, is
made shorter or longer by what the edit adds or takes, so that the packet is as
long as it was; where it has too little for that it stays as it was and the
packet grows. A packet that breaks off is written anew from what was read of
it, in a wrapper, with a node for each namespace; and so is one that is made,
from `XmpPacket::new()`. To have it be the document's is
`DocumentEditor::set_xmp_metadata` ([editing](editing.md)). `set` refuses, by
name (`XmpError`), what would be no property: a name in no namespace or of
RDF's own, two fields of one name, a character that XML does not have, or a
language that is no tag.

**Output intents, the catalog's and a page's.** `Document::output_intents()`
reads the catalog's `/OutputIntents` (14.11.5) and `Page::output_intents()`
a page's own, which PDF 2.0 added and which the PDF Association's example
file describes as able to *override the output intent for the document in
the catalog*. Each is an `OutputIntent`: `/S`, the required
`/OutputConditionIdentifier`, `/OutputCondition`, `/RegistryName`, `/Info`,
and the `/DestOutputProfile` stream by reference with its `/N` — every field
`None` where the dictionary says nothing usable, nothing defaulted. What PDF 2.0
adds to one (Table 401) is read with it: `profile_reference`, a profile that is not in
the document, by its checksum, its inks and where it is to be had; `mixing_hints`, how
solid each ink is, the order they are printed in and how much their dots grow; and
`spectral_data`, a stream for each ink that is measured. A dot gain is a function in the
file and a curve here: its own samples where it is a table of them along a tint, and
otherwise what it gives for each tint of eight bits
(`an_output_intent_another_producer_wrote_is_read_as_written`). Nothing is drawn or
proofed by any of the three ([icc](../design/icc.md)). A page's
list is the page's alone: the Arlington model does not make the entry
inheritable, and the two lists are not merged, because how a page's intents
combine with the catalog's when their subtypes differ is not in a source this
build could read. One listing copies at most `MAX_OUTPUT_INTENT_BYTES`
(64 MiB) of strings and names, because every entry may name one intent whose
`/Info` is as long as the file, and works out its curves within the same; an entry the
budget cut reads `None` where it
was cut and says so with `OutputIntent::incomplete`. The PDF/A validator keeps its own reading (`pdfa/colour.rs`),
which judges intents against the part claimed and is untouched by this one.
On the write side `PageBuilder::output_intent(NewOutputIntent)` gives a page
its own, in a document declaring 2.0 and not under an archival profile — the
profile writes the catalog's intent and checks device colour against that
one — and pages naming one profile share one stream. It takes the 2.0 keys in the types
they are read in.

**Associated files** (ISO 32000-2 14.13). `Document::associated_files()`,
`Page::associated_files()` and `StructElement::associated_files` read the
`/AF` arrays of the catalog, a page and a structure element;
`Document::structure_associated_files()` the structure tree root's,
`Page::annotation_associated_files()` each annotation's (one list per
`/Annots` entry, aligned with `annotation_list`), and
`Document::associated_files_of(reference)` any other holder's — a form or
image XObject, a document part — by its reference. Each file is an
`AssociatedFile` with its `/UF`-preferred filename, `/Desc`, the
`/AFRelationship` as a `FileRelationship` (and as written, for a name the
list does not hold), the embedded stream by reference with its `/Subtype`
MIME type and declared `/Params /Size`. A file outside the document has no
stream; nothing is defaulted. One listing copies at most
`MAX_ASSOCIATED_FILE_BYTES` (64 MiB) of strings and names — 4 096 entries
naming one specification with a 64 KiB `/Desc` ask for 256 MiB from 90 KB —
and an entry the budget cut says so with `AssociatedFile::incomplete`; an
element's files are copied under the structure walk's own
`MAX_STRUCTURE_BYTES`, and the annotation listing charges each file its
record as well as its strings, since 4 096 annotations naming one array of
4 096 entries ask for sixteen million records from under 200 KB.

**Marked content associated with files** (14.13.5, as the approved errata
amend it with Table 409a). `Page::marked_content_associated_files()` lists
every sequence the page draws under the `/AF` tag whose **named** property
list carries `/MCAF`, in drawing order — forms included, the name looked up
in the form's own resources as the interpreter does — each a
`MarkedContentFiles` with the property's name, the form it was drawn in and
the files. The errata's last paragraph decides what connects: *"only if the
tag is AF and the named property list is defined according to Table 409a"*,
so an inline list (which NOTE 4 rules out, since a specification names its
stream by reference), a named list with no `/MCAF`, `/MCAF` under another
tag, and an `/AF` point (`DP`) connect nothing. It runs the interpreter, so
the content crate's `MarkedProps` carries the one thing the facade's resolver
needs back: `associated_files`, the name of a named list holding `/MCAF`.
The listing spends one `MAX_ASSOCIATED_FILE_BYTES` budget, sequences and
files charged for their records, and counts the sequences past it in
`MarkedContentFileList::dropped`. A named property list — this listing's,
and the one every named `BDC` asks for on every reading of a page — is read
where it lies, the document's cached object or the resource dictionary's
own, and never copied per sequence; so is each value read out of it —
`/MCID`, `/ActualText`, `/Alt`, `/Lang`, `/E`, `/MCAF` — so a long array under
one of those keys is not copied at every `BDC`
(`tests/property_list_work.rs` counts the bytes, a page per key). They are
not the `/EmbeddedFiles` tree's
attachments, which `attachments()` lists: an associated file belongs to an
object, and the errata say filing it in the tree is not required. The
builder writes them — `DocumentBuilder::associate_file`,
`associate_file_with_structure`, `add_form_with_files` and `add_image_with_files`,
`PageBuilder::associate_file`, `associate_file_with_link` and
`with_associated_files`, `Tag::associated_file` — in a 2.0 document or
under ISO 19005-3, from a `NewAssociatedFile` whose MIME type has veraPDF's
PDF/A 6.8-1 shape; [creation](creation.md) has the rest. A document that is there is
given one, and loses it, by `DocumentEditor::associate_file` and
`remove_associated_file`, for each of these holders but a marked-content sequence, and
for any annotation besides (`every_annotation_the_editor_makes_and_an_image_carry_files`;
[editing](editing.md)).

**The writing side, on an existing document.** Each of these — page labels,
an attachment, an outline, every `/Info` entry, a caller's XMP packet, viewer
preferences and the production boxes — has a typed setter on
`DocumentEditor` that this section's readers read back as it was given
([editing](editing.md)). `/Info` and the packet are deliberately not kept in
step by the editor, and each setter says whether it left the other half
standing (`MetadataSync`).

**Developer extensions** (7.12). `Document::extensions()` reads the
catalog's `/Extensions`: what the document says it uses beyond its version of
the standard, in the file's order, each a `DeveloperExtension` — the
registered prefix it is filed by, `/BaseVersion`, `/ExtensionLevel`, and PDF
2.0's `/URL` and `/ExtensionRevision` — every field `None` where the
dictionary says nothing usable. A prefix's value is one dictionary or, from
2.0, an array of them, and an array gives an entry for each. 7.12.1 makes all
of it direct objects: a dictionary or array written indirectly is followed,
each once however often it is named, and a reference inside a developer
extensions dictionary is not the entry the clause defines and reads as
absent, so a listing copies no byte of the file twice and needs no budget.
`DocumentBuilder::declare_extension` and `DocumentEditor::declare_extension`
write through one writer (`tinker_pdf_cos::extensions`), which the security
store's `/ESIC` entry goes through too ([signatures](signatures.md)): one
already declared changes nothing, a second under a prefix makes the prefix's
array in a document of 2.0 or later and is refused below it, where a prefix
has one dictionary, and an extension of a version later than the document's
is refused, as 7.12.3 has it. An extension of 2.0 or later is written with
its `/Type`, which ISO's own technical specifications require of theirs. A
document whose structure tree carries an element of the MathML namespace
declares ISO/TS 32005's (`DeveloperExtension::namespace_inclusion`) itself.

**Page labels.** The `/PageLabels` number tree (12.4.2) yields one label
per page: all five styles of Table 159 plus the bare prefix, with the
letter styles repeating — 27 is "AA", not spreadsheet base-26 — and roman
numerals capped so a hostile `/St` cannot emit a page of M's. A page before the
first range has an empty label, and so has one past the end of what the labels
of a document may come to, `limits::MAX_LABEL_BYTES`: a range has one prefix and
each of its pages a copy of it (`a_page_is_labelled_by_the_range_it_is_in`,
`labels_are_read_up_to_a_bound`). `page_label_ranges()` hands back the ranges
themselves, as the writing side takes them, with one of no style and no prefix for the
pages before the document's first (`the_ranges_are_the_ones_the_labels_are_of`).

**What a document has, by category.** `Document::feature_report()` answers what
there is in a document, right or wrong, for whoever decides by it whether a file
is taken in or what is taken out of it (`crates/tinker-pdf/src/feature_report.rs`).
A `FeatureReport` has a field for each `FeatureCategory`:

- `actions`: every action, with what sets it off (`ActionTrigger`), the object
  that has it, its page, and all that follows it. The catalog's `/OpenAction`,
  scripts and `/AA`, the `/A` of the outline's entries, the `/AA` of the pages,
  the `/A` and the `/AA` of their annotations and the `/AA` of the fields. An
  action is told also where a viewer would do something else in its place, such as
  the `/A` of a link that has a `/Dest` too;
- `security`: how the document is encrypted, what may be done with it, and the
  encrypted document that it is the wrapper of;
- `embedded_files`: each file once, by its file specification, with every place
  that has it (`FilePlace`): the document's list, the `/AF` of the catalog, the
  structure and its elements, a page or an annotation, and a file attachment
  annotation;
- `form`: the fields and what the form says of itself, `/XFA` among it;
- `metadata`: the information dictionary with the entries that no table has, the
  packet's properties and defects, the language and what is said of the tags;
- `outline`: its entries in the order they are read in, each with its depth;
- `output_intents`, the document's and its pages';
- `pages`: the object, the label, the boxes, how the page is turned and how it
  comes to the screen; a bleed, a trim or an art box only where the page states one;
- `signatures`, as `Document::signatures()` has them.

Each is read by the reader that the engine has for it, so the report says what the
call for one of them says. An annotation that several pages list is told once, of
the first, and so is a list of them. A document that nothing has opened yet
(`readable()`) is told no further than how it is locked: its texts read as empty
([encryption](encryption.md)). `incomplete` names the categories that have not all
there is: every other one of a document that is locked, and those of which there was
more than a reader reads, or than the report's own walks and copies go to. Those are
bounded as a verdict's are, `MAX_JUDGED_MULTIPLE`, and as the listings' of files and
of output intents. A policy that looks for something and does not find it in such a
category has not found that it is not there.

## API

Everything is on the facade `Document` and `Page`: `metadata()`,
`pdf_version()`, `outline()`, `article_threads()`, `page_labels()`,
`page_label_ranges()`, `actions_of()`, `actions_at()`, `action_chain()`, `attachments()`, `embedded_file_info()`, `embedded_file_data()`,
`portfolio()`, `portfolio_files()`, `xmp_metadata()`, `xmp()`, `viewer_preferences()`,
`language()`, `page_mode()`, `page_layout()`, `mark_info()`, `output_intents()`,
`associated_files()`, `extensions()`, `feature_report()`, `page_count()`, `pages()`, `page(index)`, `layers()`,
`fonts()`, and `Page::media_box()`, `crop_box()`, `bleed_box()`,
`trim_box()`, `art_box()`, `boundary(PageBoundary)`, `rotation()`, `size()`,
`transition()`, `display_duration()`,
`links()`, `annotations()`, `output_intents()`, `associated_files()`, and
`viewports()` with the measures it hands back ([editing](editing.md)). The
types they hand back — `Metadata`, `Trapped`, `OutlineItem`, `OutlineStyle`,
`ArticleThread`, `Bead`, `PageTransition`, `TransitionStyle`, `TransitionLines`,
`TransitionMotion`, `TransitionDirection`, `Destination`, `DestKind`, `Action` and what
its arms hold in `form_actions`, `Link`, `Attachment`, `EmbeddedFileInfo`,
`EmbeddedFileData`, `FileChecksum`, `LabelStyle`,
`ViewerPreferences`, `NonFullScreenPageMode`, `ReadingDirection`,
`PrintScaling`, `Duplex`, `EnforcedPreference`, `PageBoundary`, `PageMode`,
`PageArrangement`, `MarkInfo`, `OptionalGroup`, `Annotation`, `AnnotationKind`,
`AnnotationFlags`,
`OutputIntent`, `AssociatedFile`, `FileRelationship`, `DeveloperExtension` — are re-exported from the same crate, and those of a packet of
XMP are in its `xmp`, those of a report in its `feature_report`. The writing side takes the same vocabulary: `Target` wraps a page
plus `DestKind`, a registered name or a URI for `PageBuilder::link` and
`OutlineEntry`, so a write followed by a read is an equality, not a
translation.

`page_counted(index)` is `page(index)` with a `Stats` of what finding the page
did ([rendering](rendering.md) names the counters): on a linearized file, the
page its first-page entry or its hint tables name and each ancestor read with
it, and no walk; once the pages are counted, one entry copied out of the index
and no node read; before then, one walk of the page tree, the descent's
nodes — its root and the kids it reads on the way down — or, where a count
does not hold up, those and a second walk that reads every node until it has
`index + 1` pages and stops before the next, a lookup past the last page
reading them all and finding nothing. It counts that lookup alone, so two
threads' lookups on one document never mix. A lookup decodes no stream of its
own: the hint tables are decoded once for the document and kept, and no
lookup counts them. `page_count_counted()` is `page_count()` with a `Stats` of
the walk that builds the index — one walk and every node of the tree — or of
nothing, once it is built.

```rust
let doc = tinker_pdf::Document::open(bytes)?;
let meta = doc.metadata();
println!("{} — {}", doc.pdf_version(),
         meta.title.as_deref().unwrap_or("(untitled)"));
for (depth, item) in tinker_pdf::OutlineItem::flatten(&doc.outline()) {
    println!("{:indent$}{}", "", item.title, indent = depth as usize * 2);
}
```

### Layers

`Document::layers()` is the read half of optional content (8.11). It returns
the catalog's `/OCProperties /OCGs` in the catalog's own order — which is the
order a producer's layer panel shows, not object-number order — each entry
carrying the group's reference, its `/Name` decoded as a text string, and
whether the default configuration `/D` shows it. `/BaseState` then `/ON` then
`/OFF`, exactly 8.11.4.3 Table 101's order, and `/D`'s `/Intent` over them: a
group none of whose intents `/D` holds has no effect (8.11.2.3) and is
visible. `locked` says whether `/D` keeps a reader's user from turning the group
(`/Locked`), as it keeps a render's overrides from it.
`Document::layers_in(configuration)` is the same list as another configuration has
it, `Some(i)` the `i`th entry of `/Configs`, which locks what it names itself and
nothing else (`the_layers_are_listed_as_a_configuration_has_them`).

The visibility comes **from the reader the renderer uses**, not from a second
read of the dictionary: both call the one `OptionalContent::bind_with`, so the list
and the painted page cannot disagree about the same file. A group with no
`/Name` is listed with an empty one rather than dropped, because a caller
toggling layers still has to see it. Most documents declare no optional
content and get an empty list, which is an ordinary answer. However many
groups there are, each is listed; what a listing copies of their names is
bounded at 64 MiB over them all, since any number of groups may refer to one
name, and a group past that is listed with an empty one, as it is in
`layer_tree`, which then says it is `cut` (`layers.rs`'s
`a_listing_copies_names_to_one_bound`).

`Document::layer_configurations()` lists the alternate configurations, the
entries of `/OCProperties /Configs` in their array's order (8.11.4.3 Table
99): each a `LayerConfiguration` of its `/Name` and `/Creator`, decoded as
text strings and `None` where absent, or `None` for an entry that is no
dictionary, so the index read off the list is the index
`RenderOptions::layers` takes to draw that configuration's states
([rendering](rendering.md)). It reads the array the renderer reads, 256
entries in, and is empty for a document with no `/Configs`.

`Document::layer_tree(configuration)` is the tree a layer panel shows for a
configuration — `None` for `/D`, `Some(i)` for an entry of `/Configs` — read
from its `/Order` (8.11.4.3 Table 99), or `/D`'s where an entry has none, as
the table defaults it; `/D`'s own is empty by default, presenting nothing. A
`LayerTree` holds the top level's `LayerNode`s in order and whether it was
`cut`. A node is a `Group` — its reference, its `/Name` and its state under
that configuration with no usage and no override, as `layers()` reports
`/D`'s, a group `/OCGs` does not list being on — a `Label`, or a `Nested`
array with neither. As the clause's two examples read it, a nested array whose
first entry is a text string is a collection under that label, its other
entries the label's children; an unlabelled array straight after a group,
entries passed over aside, is that group's sublayers; and one after anything
else is a `Nested` node of its own. A text string anywhere but first in a
nested array is a label with no children, a group listed twice appears twice,
and an entry that is none of these — a number, a name, a membership
dictionary, a group written in place rather than reached by reference — is
passed over. The tree is read sixteen arrays deep, the top level the first,
and to 4 096 nodes, past which `cut` says it stopped; an array reached again
by a reference while it is being read is not read a second time, so an
`/Order` containing itself reads once. An index naming no configuration reads
`/D`'s, as a render naming it draws `/D`'s states. `/ListMode` is not read:
the tree is handed back whole, for a caller showing some pages to filter
(`layers.rs`'s `the_order_tree_is_the_configurations_own`, `facade_read.rs`'s
`a_built_documents_layer_tree_is_the_order_it_was_written_in`).

`tpdf layers list` prints all three: a line for each layer, with its number, its name,
its object and whether it is hidden, locked, or in no list a reader's user is shown;
that list, as it is nested; and the configurations, which `--configuration N` has the
layers and the list printed of (`tools/tpdf/src/layers.rs`,
`list_prints_the_facades_layers`). `layers add`, `layers set` and `layers choose` write
([editing](editing.md)).

**Layers are written too.** `DocumentBuilder::add_layer(name, visible)`
writes an `/OCG` and returns a `LayerId`; `PageBuilder::optional(layer, |page|
...)` draws inside `/OC /OCn BDC … EMC` with the group in the page's
`/Properties`; `finish` writes `/OCProperties` with every group in `/OCGs`, and
a default configuration `/D` whose `/Order` is the order they were added and
whose `/OFF` names the hidden ones. A layer opened inside a structure element
splits the element's marked-content sequence around itself, so every `/MCID`
sequence stays innermost and each `EMC` closes the scope it was written for.
Everything else that is read here is written as well: what several layers decide
about, the other configurations, the order, the collections and the locks. A builder
([creation](creation.md)) and an editor ([editing](editing.md)) take one description of
each — `LayerMembership`, `NewLayerConfiguration`, `LayerEntry` — in which the one names a
layer by its `LayerId` and the other by its group's reference.
`DocumentEditor::set_layer_visible(reference, visible)` changes a group's
state in `/D` — out of both `/ON` and `/OFF`, then into whichever disagrees
with `/BaseState` — replacing an indirect `/D` or `/OCProperties` at its own
number, and `choose_layer_configuration(index)` has the document open in another
configuration. The reference is the one `layers()` reports, so a caller lists, picks
and toggles through one vocabulary — in the file through the editor, or for
one render through `LayerOptions::overrides` ([rendering](rendering.md)). An
opened document's layers are added to and taken from with
`DocumentEditor::{add_layer, remove_layer}` ([editing](editing.md)). Under a part 1 archival profile a layer is
refused with `ArchivalRefusal::OptionalContent` (ISO 19005-1 6.1.13).

### Annotations

`Page::annotations()` returns one `Annotation` per entry of the page's
`/Annots`, in the array's own order (12.5.2). That order is the index
`Page::render_annotation` takes ([rendering](rendering.md)): `reference` is
`None` for a direct dictionary, so a position is the one handle every entry
has. It is **total by construction up
to ruling 1's bound of 4 096 entries per page**: a `/Subtype` no edition of ISO
32000 defines comes back as `AnnotationKind::Other` carrying the name the file
used, a dictionary with no `/Subtype` as `Unnamed`, and an entry that is not a
dictionary at all as `Unreadable`. Nothing below the bound is dropped, which is
how ruling 10's "name what you touched" is satisfied for a list: a caller
auditing a file counts what this build does not model instead of comparing
lengths to find out what went missing.

Past 4 096 the list is shortened, and **the value it returns says by how
much**: `Page::annotation_list()` is the same read as an `AnnotationList`,
whose `dropped` counts the entries past the bound. Not a warning: appending to
`Document::warnings()` from a read would make the warnings depend on whether
anyone had called `annotations()` first — the same argument that keeps
`fonts()` off `cos::font::read`. A count in the answer mutates nothing, and the same
page read twice says the same thing twice. The bound is pinned by
`a_hostile_annots_array_is_capped`, which also holds the count and the
warnings. It is a listing's and not a page's: `Page::annotations_from(first)`
is the listing from the entry at `first` on, so a page of any number is read
whole a listing at a time (`a_long_list_is_read_on`).

**The listing's copies are bounded too**, by `MAX_ANNOTATION_BYTES` (64 MiB a
page). Everything an `Annotation` carries is a copy of an object the parser
already holds, and an indirect object is parsed once and may be named by
every one of the 4 096 entries — so one 9 MB `/Contents` string, or one
`/InkList` of a million numbers, named four thousand times would ask for tens
of gigabytes. An annotation is read where it lies, and nothing of it is copied
but what is handed back. Each copy is charged before it is made; one the budget
cannot pay for reads as absent, the annotation says `incomplete`, and the
list counts them in `incomplete`. It has a `bounds_ledger.rs` row.

`tpdf annots list` prints the listing, whole however long it is, a line an
annotation: its number on its page, its subtype, its object or that its page
holds it in place, its rectangle, the flags it has, what it answers, its
pop-up window, its author, its subject, the file it attaches and its contents,
and for a link where `Page::links()` says it goes (`tools/tpdf/src/annots.rs`,
`list_prints_the_facades_annotations`). `--page`, `--number` and
`--subtype` narrow it.

`AnnotationKind` covers ISO 32000-1 Table 169's twenty-six subtypes and ISO
32000-2's two, and the table is transcribed a second time in the test beside
it and compared. A `/Subtype` is matched by its bytes, which 7.3.5 makes a
name's identity, never case-insensitively: veraPDF fixtures spelling
`FREETEXT` and `line` exist *because* the spelling is wrong, and folding the
case would hide the defect they were written to expose. Each entry carries
Table 164's common entries and Table 170's
markup ones: `/Rect` normalised so `x0 <= x1` (7.9.5), `/Contents`, `/T`, `/M`
both as the file's own text *and* as a parsed 7.9.4 date, `/F` as a raw
`AnnotationFlags` with Table 165's ten bit accessors, `/Popup`, `/Parent`, and
whether `/AP` carries an `/N`; `/AS`, `/NM`, `/C`, `/StructParent`, the border
(`/BS`, or the legacy `/Border` with its corner radii and dash array, 12.5.4), and
the entries ISO 32000-2 gives every annotation, `/CA`, `/ca`, `/BM` and `/Lang`,
with `/OC` and `/AF` named by reference; and on a
markup annotation — Table 169's, and ISO 32000-2's projection — `/RC`
(a text string decoded, a stream named by
reference and not decoded, since decoding would add to the document's
warnings), `/Subj`, `/CreationDate` as text and as a date, `/IRT`, `/RT`, `/IT`
and ISO 32000-2's `/ExData`, by reference. An `/IRT`, a `/Popup` or a `/Parent` that
refers to nothing is as if it were not there (7.3.10), so that what answered an
annotation that is gone is a comment of its own. The threads that `/IRT` and `/RT` make,
and the state each user has a comment in, are read by `review::of`
([editing](editing.md), "Threads and states"). A pop-up's `/Contents`, `/T`, `/M` and
`/C` come from its `/Parent`
(12.5.6.14 Table 183, whose list includes `/C`) — and only that way: a markup
annotation's text is never read through its own `/Popup`, which the clause
does not licence and which would report a note's text as whatever its window
happened to carry.

**The per-family payloads.** `Annotation::payload` is an `AnnotationPayload`,
one variant per 12.5.6 family — a family being a clause, so `/Square` and
`/Circle` share `Shape`, the four text markup subtypes share `TextMarkup`,
`/Polygon` and `/PolyLine` share `Polygon` — and `None`
for an entry the model could not type. Each variant's fields are its table's
entries with its table's defaults: `Text` (Table 172: `/Open`, `/Name`,
`/State`, `/StateModel`), `Link` (173: `/H`, `/QuadPoints`), `FreeText` (174:
`/DA`, `/Q`, `/DS`, `/CL`, `/BE`, `/RD`, `/LE`), `Line` (175: `/L`, `/LE`,
`/IC`, `/LL`, `/LLE`, `/LLO`, `/Cap`, `/CP`, `/CO`), `Shape` (177), `Polygon`
(178: `/Vertices`, a polyline's `/LE`), `TextMarkup` (179: `/QuadPoints` as
the file orders the corners), `Caret` (180), `Stamp` (181), `Ink` (182:
`/InkList`, one path per stroke), each of `Polygon` and `Ink` with the `/Path` ISO
32000-2 lets stand in for its points, a list of `PathSegment`s; `Popup` (183),
`FileAttachment` (184: `/FS`
as a `FileSpec` — `/UF` before `/F`, `/Desc`, the embedded stream), `Sound`
(185), `Movie` (186), `Screen` (187, whose title and actions are
`Page::media()`'s, [editing](editing.md)), `Widget` (188), `PrinterMark`,
`TrapNet`, `Watermark` (190), `Redact` (191), `ThreeD` (13.6.2), and ISO
32000-2's `Projection` and `RichMedia`. What is referenced rather than read —
a sound, a movie and rich media (`Page::media()` reads them, [editing](editing.md)), 3D
artwork (`Page::artworks()` reads it, [editing](editing.md)), a redaction's
overlay — is a `Linked`: the reference, or `Direct` for one written inline. Geometry
that is not what its table says is not half read: a partial quad, an odd vertex, a
non-number in an ink path, a `/L` of three numbers, a `/Path` with a step of three
each come back as nothing.
`carries_required()` says whether the entries the family's table marks
required are present, and is what the census counts.

`Annotation::turned` is no entry's: an annotation that its `/Rect` places stands turned
by the `/Matrix` of its appearance (12.5.5), and the angle and the box that is turned are
read from that, `None` for one that stands upright, is mirrored or is drawn out of
square. `Annotation::appearances` lists the forms `/AP` has (Table 168): the normal, the
rollover and the down one, and of each one for every state it has, by the state's name
and the form's reference. Every state counts against the listing's budget (below),
whatever it refers to, since any number of annotations may share a dictionary of them.

An annotation is made, changed, and read over an editor, as this same type
([editing](editing.md)).

`Page::links()` is the narrower navigation view over the
same array: `/Link` annotations with their destinations **resolved**, which is
a question about targets rather than about annotations (ruling 6).

## Refused by name

| What | Typed variant | Why (one line) | See |
| --- | --- | --- | --- |
| A page-tree node listed under itself | `WarningKind::PageTreeCycle`, naming the node | 7.7.3.2 makes the tree a tree; entering the node again duplicates pages forever | [ruling 10](../rulings.md) |
| The rest of a page tree past the depth or page cap, or whose nodes list each other in more ways than `MAX_KIDS_FOLLOWED_AGAIN` lets a walk follow | `WarningKind::PageTreeTruncated` | bounded truncation beats an unbounded walk over hostile input | [ruling 1](../rulings.md) |
| No usable `/MediaBox` on the whole path | `WarningKind::MediaBoxMissing` | 7.7.3.3 requires one; US Letter is guessed and the guess recorded | [ruling 10](../rulings.md) |
| A `/BleedBox`, `/TrimBox` or `/ArtBox` on a `/Pages` node | none — the page reads its own or its crop box (`the_production_boxes_are_not_inherited`) | 7.7.3.3 Table 30 does not make them inheritable; taking a parent's would report a box the page never stated | 14.11.2 |
| A viewer preference of the wrong type, or a name Table 147 does not define | none — the field reads `None` (`malformed_entries_read_as_absent`) | the table has a processor use the default, which is what absent means; a read that warned would make `Document::warnings` depend on who asked first | 12.2 |
| An `/OutputIntents` array on a `/Pages` node | none — `Page::output_intents` reads the page's own only (`page_level_intents_are_read_from_the_page_alone_beside_the_catalogs`) | the Arlington model's `PageObject` table does not make the entry inheritable | ISO 32000-2 PageObject |
| A page's intents merged over the catalog's into one answer | none — the two lists are handed back as written | the PDF Association's example says a page's intent overrides the catalog's; how the two combine when their subtypes differ is not in a source this build could read | [pdf20-deltas](../pdf20-deltas.md) |
| A page-level output intent below 2.0 or under an archival profile | `PageBuilder::output_intent` → `false` | before 2.0 a page has no such entry; a profile writes the catalog's intent and judges every device colour against that one profile, which a page naming another would bypass | [creation](creation.md) |
| `/AF` written on a document part | none — read by `associated_files_of` | neither the builder nor the editor writes document parts | ISO 32000-2 14.13 |
| An associated file below 2.0 without ISO 19005-3, or under another archival part | `associate_file` → `false`, and the editor's `AssociateError::Version`; under a profile `ArchivalRefusal::AssociatedFile`; a `Tag`'s file is dropped and its element written | `/AF` is a 2.0 key that part 3 carried on 1.7 first; parts 1, 2 and 4 forbid embedded files or require the file itself to conform, which nothing here can check | [creation](creation.md) |
| An associated file whose MIME type is not one `/` between two runs of letters, digits, `_`, `-`, `+` and `.`, or whose relationship is `EncryptedPayload` without a `PayloadEncryption`, or another with one | `NewAssociatedFile::is_writable` → `false` | veraPDF's PDF/A rule 6.8-1 tests that shape, which also keeps out the `;`, `=` and `#` the errata's Table 44 forbids; an encrypted payload needs an `/EP` dictionary, and no other file has one | ISO 32000-2 7.11.4 |
| A cover that is encrypted, or a payload that is no PDF or opens to anybody | `WrapError::CoverEncrypted`, `WrapError::NotEncrypted` | a wrapper is an unencrypted document round an encrypted one | ISO 32000-2 7.6.7 |
| A `/Count` that disagrees with the walk | `WarningKind::PageCountMismatch` | the count is a claim; the walk is the fact | [ruling 10](../rulings.md) |
| What a page's content holds past `limits::MAX_PAGE_CONTENT` (512 MiB), from the first of its streams on that there is no room for | `WarningKind::ContentTruncated`; the page is drawn, read and measured without it. Nothing is written after it, where it would not be seen: `append_content` and a stamp over the page answer that they did nothing, and a flattening leaves the annotations there (`WhyKept::Unread`). A redaction writes the page without it | an array of a few kilobytes may name one stream any number of times | [ruling 1](../rulings.md); 7.7.3.3 |
| An outline `/First`/`/Next` loop, or one past the caps | `WarningKind::OutlineCycle`, `OutlineTruncated` | a looping sibling chain never ends on its own | [ruling 1](../rulings.md) |
| The entries of an outline from the one on with which its titles pass `limits::MAX_OUTLINE_BYTES` (256 MiB), and the attachments from the one on with which their names, file names and descriptions pass `limits::MAX_ATTACHMENT_TEXT` (256 MiB) | not listed; `WarningKind::OutlineTruncated`, `TreeTruncated` | one string may be the title of every entry, or what is said of every file, and each has a copy | [ruling 1](../rulings.md) |
| The rest of an article whose beads do not lead round to its first, and a bead with no place on a page | `WarningKind::ArticleBroken`, `BeadUnplaced` | a chain that leads back into its middle never ends on its own, and a bead is nothing but its place | 12.4.3 |
| What articles say of themselves past 64 MiB of text in all | `WarningKind::ArticleBroken`, the articles whole but for that | one title may be that of every article, and each has a copy | 12.4.3 |
| What a page's transition says that Table 162 does not have, or a `/Dur` that is no number of seconds | none — the table's default, and no duration (`a_transition_is_read_as_the_table_has_it`) | the table states what each entry is where it is not there; a read that warned would make `Document::warnings` depend on who asked first | 12.4.4 |
| The navigator of a portfolio, the colours it is shown in and how its window is split | not read; an editor leaves them where they are | a navigator is a program for one processor to run, and the rest is how the window of one looks | 12.3.5 |
| The label of a page past `MAX_LABEL_BYTES` of the labels before it | an empty one, `WarningKind::PageLabelsTruncated` | one prefix of any length is copied for any number of pages | [ruling 1](../rulings.md) |
| Reading what RDF or XML has in a packet and XMP does not where a property, a field, an item or a qualifier is to stand: a typed node at the top, `rdf:ID`, `rdf:nodeID` and `rdf:datatype`, a text beside elements, an attribute without a prefix | `XmpDefectKind::Unread`, with its name; an edit leaves it where it is | the model has nothing that would hold it, and guessing at one would state what the packet does not | ISO 16684-1 7.2, 7.9.3 |
| Values of a packet that stand in more than sixty others, and what a packet has past the bounds of the reader of XML | `XmpDefectKind::Unread`, `TooMuch`; `XmpError::TooDeep` for one that is to be written | nothing is modelled so deep, and a value of it could not be handed to another language | [ruling 1](../rulings.md) |
| What a packet has after its markup breaks off | `XmpDefectKind::BreaksOff`; a packet that is edited is written without it | nothing says what it is any more; what stands before is read | ISO 16684-1 7.1 |
| A report of what a document has beyond how it is locked, before it has been opened | every other category empty, and in `FeatureReport::incomplete` | a text of it reads as empty, which is not what the document says | 7.6 |
| In that report, a file that nothing but a medium, a form or an image XObject or a marked-content sequence has | none; `Page::media`, `Document::associated_files_of` and `Page::marked_content_associated_files` read them | they are of what a page draws and plays, and not of the document, its structure, its pages or its annotations | 14.13 |
| A name/number tree cycle, cap breach, or odd-length leaf | `WarningKind::TreeCycle`, `TreeTruncated`, `TreeOddEntries` | the last key of an odd `/Names` array has no value | [ruling 10](../rulings.md) |
| An embedded file whose bytes are not those its `/CheckSum` is of, or not as many as its `/Size` | `FileChecksum::Differs` and `WarningKind::EmbeddedFileChecksum`; `WarningKind::EmbeddedFileSize` | the bytes there are are handed over; a file damaged or changed since it was embedded is on the record | [ruling 10](../rulings.md); 7.11.4 |
| No readable version in header or catalog | `WarningKind::HeaderMissing` | the 1.7 baseline is reported and the guess stays on the record | [ruling 10](../rulings.md) |
| Performing an action that needs more than the document: a place turned to, a file, an address, a program, a sound, a script | `Performed::Request`, with the action as it is read | reported, never executed — running a program because a document asked is not a service, and the engine has no view, no network and no files of its own | [architecture](../architecture.md) |
| An embedded go-to action whose target dictionaries come round, or one of which names nothing | `Action::Other`, and `WarningKind::ActionCycle` for the first | 12.6.4.4 has an endless way be an error for which the action is not performed | 12.6.4.4 |
| What the actions and the destinations' names of a page say past `limits::MAX_ACTION_BYTES` | `Action::Other` and no destination, `WarningKind::ActionsTruncated` | any number of annotations may name one action of any length, and each has a copy | [ruling 1](../rulings.md) |
| An action that its own `/Next` comes round to, and those that follow one another in more ways than are walked | not performed again, `WarningKind::ActionCycle`; `WarningKind::ActionsTruncated` | a chain that goes round never ends, and a few actions that all name one another have more orders than there is time for | 12.6.2; [ruling 1](../rulings.md) |
| Writing a view with a NaN coordinate, a negative zoom or an empty `/FitR` | `DestKind::is_writable` → `false` | `NaN` is not a PDF number, and an empty rectangle asks for infinite magnification | [ruling 6](../rulings.md) |
| Writing a URI that is empty, or has a character no IRI has | `uri_of` → `None`; `PageBuilder::link` returns `false` | 12.6.4.7 makes `/URI` 7-bit ASCII and RFC 3987 3.1 maps an IRI to that; a control character, a noncharacter or U+FFFD has no place in either | [ruling 6](../rulings.md) |

## Verified

- `crates/tinker-pdf/src/layers.rs` and `src/annotations.rs` — unit
  tests beside the code: `/BaseState` inverted by `/ON`, a nameless group
  still listed, the listing reading the renderer's own bound configuration;
  Table 169 transcribed a second time and compared against the enum, nothing
  in `/Annots` dropped, 12.5.6.14 in both directions and for `/C`, a pop-up
  parent cycle that terminates, Table 165 bit by bit, a reversed `/Rect`
  ordered, a `/M` that is not a date carried as text, and a 4 099-entry
  `/Annots` array cut to ruling 1's bound with the three it left out counted
  and the warnings untouched. The payloads: every family's read against
  its table on one page, every family's defaults and required entries on
  another, the common and markup entries, malformed geometry refused rather
  than guessed at, and four thousand annotations naming one shared array cut
  by the copy budget and saying so.
- `crates/tinker-pdf/tests/facade_read.rs` — tests over one fixture, run
  from **outside** the crate the way ruling 11 makes the contract: each is
  named for the defect it re-creates rather than for the feature, and one of
  them asserts that listing fonts, layers and annotations leaves
  `Document::warnings()` where it was.
- `crates/tinker-pdf/tests/annotation_census.rs` — two `#[ignore]`d corpus
  censuses, of annotations and of fonts, run with `-- --ignored --nocapture`,
  printing `RAN`/`SKIPPED` so a missing corpus cannot read as
  a pass, with floors at recorded counts, honouring
  `TINKER_CORPUS_REQUIRED`, and run locally over the fetched corpora. The
  annotation census also counts the payloads per family, asserts
  that each covered subtype reads into its own family (a second transcription
  of 12.5.6's grouping) and that neither listing bound touches a corpus page;
  the per-family counts are printed and held to `FAMILY_FLOORS` — each
  family's annotations and those carrying what its table requires at least
  their floors, and no floor on a family the run counted none of — which
  holds no floor until the first corpus run has measured them.
- `crates/tinker-pdf/tests/tinker_parity.rs` — the ported parity tests
  ([ruling 12](../rulings.md)): `pdf_version()` returns exactly `"PDF 1.7"`, the three-level
  outline nests with zero-based page indices, and a document without an
  outline returns an empty one.
- `crates/tinker-pdf/tests/writer_navigation.rs` — [ruling 6](../rulings.md)
  round-trips:
  an internal link reads back `Explicit`, an external one reads back a URI
  action, an unwritable target is refused leaving nothing behind, and an
  outline round-trips its shape, destinations and open flags.
- `crates/tinker-pdf/tests/actions.rs` — an action of every type, with all that its table
  lists and with as little as there may be, reads into its arm; chains of them, one
  after the other and side by side, shared and going round, are listed in their order; and
  each that hides, turns layers or resets leaves the flags, the layers and the values that
  its clause has it leave, read back from the saved file, while every other changes nothing.
- `crates/tinker-pdf/tests/page_geometry.rs` — rendered assertions that
  `/Rotate` moves ink to the right corner at every quarter turn, a shifted
  `/CropBox` origin lands content where it should, and a page with a
  `/UserUnit` is its twin without one at so many times the scale, by every way
  a page is drawn or measured, with its boxes and its text in its units.
- `crates/tinker-pdf/tests/attachments.rs` — each way a specification names its
  stream and its file, a checksum and a size that are and are not the file's, with
  the warnings they raise, and the files of `testdata/annotations.pdf`.
- `crates/tinker-pdf/tests/encrypted_wrapper.rs` — a cover that carries a document of
  a vendor's handler, and one of the standard's, gives it back byte for byte in every
  layout of a save and opens for whoever has its key; what a cover has of its own stays
  beside it, what cannot be wrapped is refused, and a payload is found by what its file
  says in documents that no writer here laid out.
- `crates/tinker-pdf/tests/threads.rs` — articles over several pages, two of them on
  one, are read back as they were written and hold to 12.4.3 object by object: each bead
  leads to the next and the one before, round and round, and each page has its own.
  Beads that lead nowhere, into a circle or to another article's are read as far as they
  go, with the warnings. Each style of a page's transition is read as it was written, and
  a dictionary that says less, or something else, than Table 162 as that table has it.
- `crates/tinker-pdf/tests/portfolio.rs` — a portfolio with a field of every kind and
  folders in folders reads as it is stated, with what is listed of each file and the
  folder it is in; one that is damaged reads as far as it goes, with the warning, and a
  document that is none has its files in no folder.
- `crates/tinker-pdf/tests/feature_report.rs` — the report of every committed
  document, category by category, is what a walk of the file's objects finds that the
  test makes itself; so is that of a document that has some of everything, which is
  held to what it was written with besides; and one that is locked says how and no
  more. `src/feature_report.rs`'s own tests lower each bound and hold what is told
  then, and by which category it is said.
- `crates/tinker-pdf/src/xmp/tests.rs` — each form that RDF has for a value, read
  as the value that it is, and what is told of those XMP does not have; every
  form written and read back; what an edit leaves as it stood, to the byte; the
  room behind a packet taken up and given back in each width of character; and
  what is refused.
- `crates/tinker-pdf/tests/xmp_model.rs` — every packet of the committed
  documents, of the writer's own and of fixtures in ten encodings, whole and
  damaged, is its own bytes where nothing was changed; an edit is there after a
  save of either kind; each form of a property held against each type that a
  PDF/A schema has for one; and, by property, that arbitrary packets never panic
  and any value reads back as it was set. `fuzz/fuzz_targets/xmp.rs` holds the
  same over bytes.
- `crates/tinker-pdf/tests/hostile_input.rs` — mutation rounds that call
  `metadata()`, `pdf_version()`, `outline()`, `article_threads()`, `page_labels()`,
  `viewer_preferences()` and every page boundary on every damaged document
  that still opens.
- `crates/tinker-pdf-cos/tests/semantics.rs` and `semantics_extras.rs` —
  fixture-based assertions on geometry, version, metadata, outlines and
  explicit-not-named destinations, plus attachments, XMP bytes, and
  `/Limits` descent including a node whose limits lie.
- Unit tests beside the code in `pages.rs`, `outline.rs`, `dest.rs`,
  `trees.rs`, `text_string.rs` and `viewer.rs`: version comparison as numbers,
  blank against absent for every `/Info` field, `/Trapped`'s three names,
  corner ordering, rotation normalisation, the production boxes neither
  inherited nor left outside the media box, each way `/Contents` names a page's
  streams, the 27 → "AA" letter repetition,
  every Table 147 entry read and a stated default told from an absent one,
  the URI/named-destination distinction pinned as a type inequality, and in
  `dest/actions.rs` what an action says in objects of its own, the way to an embedded file
  that ends or does not, the flags of a submission against the format they ask for, and how
  much is copied of an action that many name.
- `crates/tinker-pdf/tests/editor_docops.rs` — the writing side: page
  labels, attachments, an outline, every `/Info` entry, an XMP packet, viewer
  preferences and the production boxes, each set on an existing document by
  `DocumentEditor`, saved both ways and read back here
  ([editing](editing.md)).
- The `cos_document` fuzz target walks the page tree and
  reads content bytes after every successful open, so a document that opens
  and then panics on use counts as a crash. The corpus run backs it at
  scale.

The document byte-hashes in [determinism](determinism.md) pin the writing
half: a synthesised document's outline, links and page tree are part of the
bytes those hashes freeze. The verification approach as a whole is
[../verification.md](../verification.md).
