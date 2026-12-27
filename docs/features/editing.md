# Editing

`DocumentEditor` is an exclusive copy-on-write overlay over an open
document: edits accumulate in the overlay while every reader of the original
keeps its consistent snapshot, and `save` serialises the result through the
[writer](writing.md). Page surgery, annotations, flattening and redaction all
go through it — there is one mutation path, and it is this one.

## What it does

**Copy-on-write over `Arc<CosDocument>`.** The editor holds the original
document by shared pointer and records changes as an overlay of new or
replaced objects, a set of deletions, a page order and an object-number
counter. Nothing writes to the source bytes, ever; a `Page` or `Document`
handed out before the editor existed stays valid and unchanged. Readers
never observe a half-applied edit and never dangle.

**Object-level access.** `allocate` mints a fresh object number, the one
`upcoming` says it will, past every number that the document has or that
something was `put` under
(`a_number_something_was_put_under_is_not_handed_out`); `get` reads through the
overlay so a later edit sees an earlier one (a field filled and then read back
returns the filled value, not the saved one); `put`, `put_stream` and `delete`
write; `intern` turns bytes into a `Name` through the document's name table.
`stream_bytes` reads a stream as the editor has it, decoded — including a stream
copied in by `import_page`, which keeps the file's `/Filter`. `has_changed(r)`
says whether the editor has written or deleted `r`, so that what it is now is
the editor's: a pass that keeps what it decoded until it ends — the font pass,
below — reads a stream it answers `true` for from the editor and any other from
what it kept, through the operation's `DecodedStreams`, which decodes each
stream once and is read through a `Resolve` of its own, the `Cached` view, by
code written against the trait.

**Objects by path.** `object_at("/Root/AcroForm/NeedAppearances")` reads what
stands there, `entry_at` the entry as written — a reference, where one stands —
`set_entry` sets it and `remove_entry` takes it out, each of the last two
handing back what stood there. A path is `ObjectPath`'s text: a `/` before each
step from the trailer, a dictionary's key spelled as a name is (7.3.5, so a
space is `#20`) or an array's position; `12 0 R/Kids/0` starts at an object and
`trailer` is the trailer itself (`a_path_is_its_text`). A reference on the way
is followed, so a path does not say how many objects the file spread it over,
and what a set changes is the one entry the last step names, in whichever
object holds it: a stream's dictionary is written with its data as it stands,
and every number in the object as it is stated
(`path_operations_hold_to_fixtures`,
`a_path_edit_keeps_the_numbers_as_they_are_stated`). A dictionary's key is
added where it has none and an array grows by the position past its last;
nothing on the way is made. What fails is an `ObjectPathError` naming the step
that did, the editor as it was
(`a_path_reads_what_stands_there_or_names_the_step_that_failed`,
`a_refused_path_edit_changes_nothing`). A path reads the document a save would
write, so while a page operation's order waits for one, the page tree over that
order; and setting what decides which pages the tree reaches — a node's `/Kids`,
there or in an array of its own, the way to the tree, an object whole — is a
page operation: the pages the tree then reaches are the page order
(`a_path_sees_the_page_order_a_save_would_write`,
`a_path_edit_of_the_page_tree_is_a_page_order`).

**Objects copied with what they reach.** `graft(&mut map, &value)` copies a
value of another document here, with every object it reaches, and hands it back
as it reads here; `graft_page(&mut map, page, index)` imports a page so. A
`GraftMap` — `Document::graft_map` makes one for the document copied from —
holds what each object became, so what the source's objects share their copies
share, across every copy made through one map: two pages that draw with one font
copy it once, and a link on one lands on the other, whichever is imported first
(`grafting_two_pages_copies_their_font_once`). `GraftMap::set` says that an
object of the source is one already here, which a copy then names
(`an_object_set_in_a_map_is_named_and_not_copied`). The walk visits each object
once and keeps its place in a list rather than on the stack, so a cycle ends, a
chain of any length is copied to its end and the cost is that of what is copied
(`a_long_chain_and_a_ring_are_copied_whole`). A rollback that takes back a copy,
a copy deleted and a second editor are all noticed, and the object is copied
afresh (`a_map_is_held_to_what_the_editor_still_has`).

A page is copied by importing it and never by naming it. A reference to one — a
link's destination, an annotation's `/P`, a structure element's `/Pg` — is a
reference to its import, which is null until the page arrives and stays null if
it never does; `import_page` is `graft_page` through a map of its own, so a
link from the page it copies to another leads nowhere, and no other page comes
along (`a_page_imported_alone_brings_no_other_page`), while the pages of one
`import_pages` know each other (`pages_imported_together_link_to_each_other`).
Nor does a copy claim a place in this document's structure tree: the number a
page, an annotation or a form files itself under in its own document's parent
tree (14.7.4.4) would name another element's entry here, and is left out, as is
the document part a page says it is of (ISO 32000-2, 14.12), whose tree stays
behind (`a_copy_from_another_document_claims_no_place_in_the_structure`). The
layers it is drawn in (8.11) come along and are listed in this document's
`/OCProperties`, shown or hidden as the source's default configuration has them
(`a_layer_comes_with_the_pages_drawn_in_it`). In the editor's own document the
other pages and the layers are there: a duplicate's links lead to those
(`a_page_duplicated_links_to_the_pages_that_are_there`), and it is drawn in
these (`a_page_copied_is_drawn_in_the_layers_there_are`). A page imported twice
through one map is two pages with one content, one set of resources, and
annotations of their own, since an annotation belongs to one page
(`a_page_grafted_twice_shares_all_but_its_annotations`).

`copy_object(&value)` copies within the document, as the editor has it, so that
the copy and what it copies can change apart
(`a_copy_in_the_editor_changes_apart_from_its_original`).

**Two values compared.** `difference(&ours, &other, &theirs)`, on the editor and
on `CosDocument`, says where a value here and one of another document first part,
or that they are the same: the steps to the place, the object it is in on each
side, and whether one side alone has something there, the two are not the same,
or two streams have different data. It compares what they mean and not how each
file writes it (7.3): a dictionary's keys in any order and one whose value is
null left out, 1 and 1.0 the same number, a string by its bytes, a value in
place the same as one behind a reference, and a stream by what its filters undo
to, whatever they are (`a_graph_is_alike_however_it_is_written`). Data that
cannot be undone exactly — an image's codec, damage — is compared as it is
stored. The difference reported is the nearest, by the references between
(`the_nearest_difference_between_two_graphs_is_named`). Two graphs that come
round to themselves are the same when no way through both ends at a difference,
and comparing them costs the size of both
(`comparing_two_rings_costs_their_links_and_not_their_product`).

**Every read of the editor's own state goes through the overlay.** The
editor implements `Resolve` — the trait `CosDocument` implements too, with
`CosDocument`'s own method names — and the walks that serve its edits take
that view: the field tree (`fields()`), the widget, form and quadding reads
behind an appearance, and `trees::name_tree_in` / `number_tree_in` /
`name_tree_lookup_in`. So a field the editor has put and listed in
`/Fields` is a field before anything is saved, and `fill_field` fills and
draws it. `catalog()` is the catalog as the editor has it and
`update_catalog(|catalog| ...)` is the one door every catalog edit goes
through, so two compose. `add_name_tree` and
`add_number_tree` write a 7.9.6 / 7.9.7 tree as new objects and return its
root ([document model](document-model.md)). `add_named_destination(name,
page, view)` rewrites the catalog's `/Names /Dests`
tree with every entry the old one held plus the new one — a `/Names` that is
an indirect object is replaced at its own number, a direct one through
`update_catalog` — and refuses a name the tree already holds.

**Layers.** `set_layer_visible(group, visible)` changes an optional content
group's state in the default configuration `/OCProperties /D` (8.11.4.3):
the group leaves both `/ON` and `/OFF` and joins whichever disagrees with
`/BaseState`, an emptied list is removed, and an indirect `/D` or
`/OCProperties` is replaced at its own number. Of a collection of which one
layer at most is on at a time (`/RBGroups`) turning one on turns the others off,
as a reader does. A group `/OCGs` does not list
is refused. `group` is the reference `Document::layers()` reports.
`add_layer(name, visible, &LayerUsage)` writes a group, lists it after the
document's own in `/OCGs` and in `/Order`, and returns its reference, which the
`/OC` of a form, an image or an annotation names (8.11.3.3). A `LayerUsage` is
the group's usage dictionary (8.11.4.4, Table 102): whether it is shown on a
screen, printed and exported, and what of a page (`PageElement`) and of a print
(`PrintElement`) it is. Each occasion it speaks of is entered in the
configuration's `/AS`, without which a reader leaves the layer as it is.
`remove_layer(group)` takes a layer out of the document's lists and out of
every configuration, each changed where it lives, and `/OCProperties` out of
the catalog with the last: what is drawn in it is shown from then on.

`add_layer_membership(&LayerMembership)` writes what several layers decide about
(8.11.2.2), as a builder does ([creation](creation.md)), and returns the reference
that an `/OC` names. `add_layer_configuration(&NewLayerConfiguration)` adds another
way to show the layers after those of `/Configs` and returns the index that a render
chooses it by; `remove_layer_configuration(index)` takes one out, with the objects that
nothing else names. A layer that `/D` locks and lists in no order is one that a reader's
user is not to turn or to know of, as those are that flattening writes: a new
configuration that does not name it has it as `/D` does, on or off, locked, and turned
for a print where it is there. `set_layer_order`, `set_radio_layers`, `set_layer_locked`
and `set_layer_visible_in` change one configuration where it lives, `None` being `/D` and
`Some(index)` an entry of `/Configs`; an order or collections that are taken back leave
such an entry those of `/D` (Table 101).

`choose_layer_configuration(index)` has the document open in another configuration. It
becomes `/D`, which says by `/OFF` alone what is hidden, since its `/BaseState` has to be
`/ON`, and what was `/D` takes its place in `/Configs`. Each still shows, lists and
collects what it did, whatever it had left to the other to say
(`the_configuration_chosen_takes_the_place_of_the_first`). One that is for another
intent than viewing is not chosen, as `/D` cannot be. What would not be read back as it
is said is refused, as a builder refuses it; what changes nothing is written nowhere.

`set_layer_of(object, Some(layer))` puts an annotation, an image or a form in a layer by
an `/OC` of its own (8.11.3.3), and `None` takes it out: an image or a form is in it
wherever it is drawn. `is_layer(object)` says whether an object may be named so, which a
group is that `/OCGs` lists and a membership dictionary; anything else is refused, here, as
an `Annotation::optional_content` and as an `HtmlBox::layer`
(`an_annotation_is_in_no_layer_that_is_not_listed`), and so is an object that has no layer
of its own. A path, some text and one drawing of an image or a form are put in a layer in
the content that draws them, by `Edit::Layer` (**Page objects**, below).
`layers_on_annotations_images_and_content` puts things of every kind in layers and in
memberships, and has the page draw under each configuration, and whichever layers are on,
as a page that never had what is hidden.

**Trailer entries.** `set_trailer_entry(key, value)` lays an entry over the
document's trailer (7.5.5), and every save writes the merged trailer —
incremental, rewrite and signed — so it is editor state like the overlay: a
checkpoint takes it and a rollback restores it. The writer's own keys are
refused (`/Size`, `/Prev`, `/XRefStm`, `/ID`, `/Encrypt` and the
cross-reference stream's), since a value for them would be overwritten or
believed. A null value removes the entry (7.3.9): a rewrite leaves the key
out, and an incremental update writes it as null, because a reader that
merges each revision's trailer with the ones before it — this crate's does —
would otherwise find the earlier revision's value and bring it back.
`set_info(key, value)` is the use it exists for: an existing
`/Info` is updated where it is, and a document with none gets one. The
value is a text string, encoded as the builder's `set_info` encodes it.

**A view as a document.** `view()` returns an `Arc<CosDocument>` in which
everything the editor has done resolves — objects put or allocated, streams
written, deletions as null, the page order, the trailer entries — for a
caller that has to hand something built over a `CosDocument` (a page's
`PageResources`, an interpreter) a reference the editor has only just
allocated. It is the update section `save_update` writes, built in memory
and reopened over the document (`CosDocument::reopen`), so object numbers
are the editor's own and every read goes through the ordinary reader,
filters included. An encrypted document is viewed decrypted: the update is
sealed with the file's key as a save seals it, and the view inherits the
security handler the document was authenticated with; a document never
authenticated gives a view that was not either. A view is a snapshot costing
the section and a read of it: the document's bytes are neither copied nor
walked again, and every object the edits leave alone is the document's own,
parsed once between them, its names the document's. A document the reopen
cannot keep — streamed, linearized, repaired, shifted — is read whole with
the section, under a name table of its own. An untouched editor answers with
its own document and copies nothing. `editor_view.rs` resolves an allocated form XObject through the page
that names it, at the same number, plain and encrypted, and the facade's
`resources_over_an_editors_view_resolve_what_it_allocated` does the same
through `PageResources`.

**An edit appended and read on.** `tinker_pdf::write::append(&document,
&editor, &options)` is `view` for a host that keeps what it saves: it writes
the section `save_update` writes, reopens the document over it the same way,
and hands back the section to append to the file, the reopened `Document` —
with the font provider and archive report the document had — and the numbers
of the objects the edits wrote, `changed_numbers()` (every object put,
written or deleted and each page-tree node a page operation rewrites,
ascending). The editor must be the document's own, `Document::editor()` or one
over the handle it shares; it is left as it was, and an editor over the
reopened document makes the next update ([writing](writing.md)).

**Repaired before it is edited.** A damaged file is repaired as it is read
([opening](opening.md), *The leniency ladder*): at the open, where its tables are looked
at, and as late as the last read, where an object turns out not to be where they have it
or a stream not to end where it says. An edit made in between is made over what was not
known whole. `Document::repaired()` has all of it done first: the document's bytes
opened again on the ladder's last rung, whatever their tables say, and every object
read, so that `warnings()` has everything that was repaired and no later read repairs
anything. An editor over it writes a file whose tables have every object, so what was
edited is in it, saved in either way and opened again
(`a_forced_repair_keeps_every_edit`).

- It is a document of its own, with the fonts, the limits and the security of the one it
  is of. An encrypted one is authenticated before it is repaired, since what its object
  streams have is found only by reading them
  (`an_encrypted_document_is_repaired_once_it_is_open`).
- A sound document repaired has the objects that it had
  (`a_sound_document_is_left_what_it_is`), and besides those that the table of a revision
  frees, where the file still has their bytes: only that says that they are gone
  (`an_object_that_was_taken_out_is_there_again`). What this engine deletes it writes as
  null, and that stays so.
- `Document::first_repair()` reads every object and names the first thing that has to be
  repaired, or nothing, and `OpenOptions::refuse_repair` refuses a document at the open
  where there is one, `OpenError::NeedsRepair` with that warning. It is what the file is
  written like that counts (`WarningKind::is_a_repair`): its syntax, its tables and its
  trailer, where its objects are and how far its streams go. What the data of a stream
  decodes to and what the objects mean are for the validators to say.

**A structure tree checked and repaired.** `structure::check(&document)` holds the shape
of a document's structure tree to what 14.7 and 14.8 ask of one, and
`structure::repair(&mut editor)` mends what it finds. Each `StructureFault` names the
element that it is of, by its object and its type, and what is wrong with it, a
`StructureFaultKind`:

| What is wrong | What it is made |
| --- | --- |
| `Parent`: its `/P` is not the element that has it among its kids | it says that one |
| `Cycle`: it has among its kids one that it is in itself, or itself | it has it no longer |
| `Repeated`: it has among its kids one that has another place in the tree | the kid stays with the element that its `/P` names, where that has it, and otherwise where it is first |
| `Missing`: it has among its kids an object that is not there | it has it no longer |
| `RowSpan`, `ColumnSpan`: a cell goes past the last row of its table, past its last column, or over a cell that comes down from a row above | it ends before that |
| `ShortRow`: the cells of a row leave columns of its table empty | it gets a `TD` with nothing in it for each |
| `Attribute`: what it, or a class of the class map, says for a `/RowSpan`, `/ColSpan`, `/Headers`, `/Scope`, `/Summary` or `/Short` of a table is no value of it | the one it can only mean, `/Row` for `/row` and 2 for 2.0, or none |
| `Header`: it names a header cell that the document does not have | it names it no longer |

A table is as many columns wide as most of its rows are, the greater number where two
are as many, and wider where one of its rows has more cells than that. A cell is in the
first column that none before it in its row has and none that comes down from above, and
the rows of the parts of a table, its head, its body and its foot, are those of one
table. A table that has something else in it than these and captions is not judged by
its rows and columns, since nothing says what that is to them.

An attribute is mended where it is stated: in the element's `/A`, an attribute object
that others share being copied into it, or in the class map. Nothing but what changes is
written, so a tree with nothing wrong is saved byte for byte as it would have been
(`structure_repairs_hold_to_known_defects`), and one that was mended has nothing wrong
with it, and every element it had once
(`a_mended_tree_has_nothing_wrong_with_it`). Where a tree has more elements or is deeper
than `Document::structure` reads, `StructureCheck::is_whole` is false, and its tables and
the headers of its cells are left.

**A structure tree edited.** `structure_edit` changes the tree of a tagged document
(14.7), an element at a time. An element is named by its object,
`StructElement::reference`, and a place by an `ElementPlace`: the element it is in, or the
tree itself, and which of the kids there it is before.

- `add(&mut editor, &place, &role)` puts an element with nothing in it there and returns it.
- `move_to(&mut editor, element, &place)` moves one with all that is in it.
- `set_role(&mut editor, element, &role)` gives one another type, an `ElementRole`: a
  standard one or one that the document maps to one, in a namespace that the document has
  where it names one.
- `remove(&mut editor, element, kids)` takes one out. With `RemovedKids::Kept` what is in it
  takes its place; with `Removed` it goes too, which is refused where it has content.

Each edit writes every place in which the tree says what it changes
(`each_edit_re_reads_through_the_structure_view`). The parent tree has the content of an
element that is taken out for the one that has it now, marked content of a page and of a form
and an annotation alike (`the_parent_tree_has_the_content_of_one_taken_out_for_its_parent`).
An identifier leaves the tree of identifiers with its element, and the cells whose header
that was name it no longer, nor does a `/Ref` of PDF 2.0
(`what_names_an_element_names_it_no_longer_once_it_is_out`). An element that had its page or
its language from one above it says them itself where it goes under one that says something
else: a paragraph in French is one wherever it is moved. What it inherits of layout it has from
its new place. The pages are not changed, and neither is the order in which they are drawn.

An edit is refused, a `StructureEditError`, and changes nothing
(`what_may_not_be_is_refused_and_changes_nothing`):

| What | Why |
| --- | --- |
| `Cycle`, `TooDeep`, `TooMany` | an element would be in itself, or the tree have more than `Document::structure` reads of one |
| `NotAdmitted` | an element would be where its type does not belong, or without what it belongs with, by the rules that `Document::validate_pdfua` holds a tree to (14.8.4; ISO 14289-1 7.2, 7.4.4 and 7.18): a cell outside a row, a paragraph in a row, a table with a head and no body, a second caption, a link's annotation outside a `Link`. It names what that would find |
| `ContentNotAdmitted` | content would be in the root, or by itself in a table, a row, a list or another that has elements alone |
| `HasContent` | content would be left on its page and in no element |
| `NoRole`, `NoNamespace` | nothing says what an element of the type is |

It is what an edit adds that is judged, so a tree that breaks a rule already can be edited,
and mended by it (`an_edit_answers_for_what_it_adds_alone`), and an edit that is made leaves
no rule broken that held before it
(`every_edit_of_a_committed_document_leaves_it_as_right_as_it_was`). What an element says is
not judged: which level a heading has after the one before, or whether a figure has a
description, is for the validator to say, and that a row is short of the cell that was taken
out of it for `structure::check`.

**Rolled back to a revision.** `Document::roll_back(n)` is an editor over the
document as revision n left it ([opening](opening.md) says what a revision is),
with every later save undone. What those saves appended is left out, which is
the change it begins with: it is dirty from the start where they left anything,
and an incremental save with nothing edited writes the revision's own bytes and
not one more, where an editor over any other document appends a section that
changes nothing. An edit is appended to those bytes, as though no later save had
been made (`a_rolled_back_save_equals_its_revisions_prefix`), and sealed as
the file is (`a_rolled_back_document_is_edited_under_its_own_encryption`). So a
signature over the whole of that revision covers the whole of the file again
(`a_signature_survived_by_an_incremental_update_covers_a_revision`). The bytes
are the file's even where it had to be repaired to read, until something is
edited (`a_repaired_document_rolls_back_to_the_bytes_it_has`), and a streamed
document's are fetched when it is rolled back and not when it is saved
(`a_revision_whose_bytes_are_missing_says_which`).

**Page surgery** (7.7.3). `delete_page`, `move_page`, `rotate_page` (any
multiple of 90, stored as `/Rotate` and added to the turn the page has, its
own or the page tree's; any other turn is refused and changes nothing —
`a_turn_that_is_not_a_quarter_is_refused_and_changes_nothing`),
`set_crop_box` (14.11.2, written as the caller states it and never clipped
here — 14.11.2 lets a crop box and a media box disagree and the *reader*
reconciles them; a rectangle of no area is refused), `insert_page` (a blank
page of the given size), `import_page` (a page and everything it reaches but
other pages copied from another `CosDocument`, or from the edited document
itself, which duplicates the page and records every object it copies as a copy
of its source — `record_copy`, below), `import_pages` (several, in the order
asked for, what two of them reach copied once and a link from one to another
leading there), `keep_pages` (the complement of delete, in one call; a page
kept twice is two pages), `part_page` (below), `append_content` (operators
drawn after a page's content: `/Contents` becomes one new stream holding what
its streams held between `q` and `Q`, then the operators between a `q` and `Q`
of their own, and the page's old streams are left where they were) and
`page_box` (the media box of the page the editor has at an index, its own or
the page tree's). `page_contents` lists the streams a page's `/Contents` names,
in order, as the editor has the page, whether the entry is one stream or an
array and whether either stands behind a reference
(`appended_content_keeps_what_an_indirect_array_draws`). Page operations
apply to whichever object set the save mode builds — rewrite or incremental — so
a reordered `/Kids` reaches the file either way. A document whose catalog names
no page tree gets one with its first page, and a catalog where it has none
(`a_page_put_into_a_document_without_a_page_tree_is_in_the_file`); one whose
catalog names a page, which is then the whole document, gets a root over it
(`a_page_that_is_the_whole_page_tree_takes_others_beside_it`).

What a save writes leads to no page that `delete_page` or `keep_pages` took out
(`no_removed_page_is_reachable`). What the document says of such a page is left
out of the file, each kind of it as the table under *Splitting a document* has it:
the items under an item of the outline that went there take its place, a link
with nowhere to go is not on its page, a structure element with no content left
is neither in the tree nor in the trees that find elements, and a document that
opened at the page opens as one that says nothing of it. So a rewrite with
`WriteOptions::garbage_collect` has nothing of the page in it, and an update, or a
rewrite without, has it as an object nothing names. The editor keeps all of it until
then, and its `view` with it, so a page put back before the save, by a rollback or
among the page tree's `/Kids`, is the page it was with what led to it
(`a_page_that_is_put_back_is_as_it_was`).
Three things a save leaves as they are: a page that has been made a template since,
which is out of the page tree on purpose (12.7.6, `a_page_made_a_template_stays`);
one that `remove_entry` took from `/Kids`, which stays for what else names it, as
any object does; and the page labels, which are of places and not of pages.

A page has one place in the page tree (7.7.3.2), but a document may name one at
several, and what is changed on it is then changed at each. `part_page(index)`
makes the page at one of them a page of its own: a copy with the same content
and resources, which states what the page tree handed the page, while the first
of the places keeps the page there was, where a destination leads. One page
alone may have an annotation (12.5.2), so the copy has its own of each: of a
widget another widget of the same field, a field that was its own widget
(12.7.3.1) being parted into the two. Every structure element that has an item
on the page has one on the copy as well (14.7.4).

A save that states the page order hangs every page from the root of the page
tree, and a page reads there as it read where it was. What the nodes between
the two gave it (7.7.3.4) is stated on the page, as the nearest of them states
it, so it keeps its resources, its size, its crop and its turn; resources a
node held directly are written once, for the pages under it to share. A page
new to the tree is given its own default for what the root states and it never
had: its whole media box shown, no turn, no resources
(`a_page_keeps_what_the_nodes_above_it_gave_it`,
`a_page_new_to_the_tree_takes_nothing_from_its_root`). A tree with no node
between its root and its pages costs a save no walk
(`a_page_under_the_root_alone_is_written_as_it_was`).

`page_count` and `page_ref(index)` read the editor's own page
order once an edit has made one, and the document's page index until then —
which counting the pages builds once
([document model](document-model.md)) — so a loop over every page turns,
stamps or redacts each without walking the tree again; every page operation
looks its page up the same way, and `import_page` and `import_page_as_form`
look the source's page up as `Document::page` does. `page_refs()` hands back
every reference, a copy of the order or of the index. `set_trim_box`, `set_art_box` and `set_bleed_box` — and
`set_page_boundary(index, PageBoundary, ..)` for any of the five — follow
`set_crop_box`'s rules and write on the page itself, because 7.7.3.3 Table 30
does not make the three production boxes inheritable and a value on a
`/Pages` node describes no page.

**Naming pages.** Which pages of a document are meant is written in one line,
the same wherever it is asked for, and `page_ranges::PageRanges::parse` reads it:

```text
list  = item *( "," item )
item  = [ "not" ] ( pages / side [ pages ] )
side  = "odd" / "even"
pages = page [ "-" page ]
page  = number / [ number ] "last"
```

| Written | The pages |
| --- | --- |
| `4` | the fourth |
| `2-5` | the second to the fifth |
| `last` | the last |
| `2last` | the second last: a number before `last` counts from the end |
| `3-last` | the third and all after it |
| `3last-last` | the last three |
| `odd`, `even` | every other page, from the first or from the second |
| `odd 4-9` | those of a range: the fifth, the seventh and the ninth |
| `not 4` | every page but the fourth |
| `1-9,not even,not last` | the odd ones of the first nine, but not the last page |

The pages come in the order of the list, and one it names twice comes twice.
What stands after a `not` is taken out of all the list names, wherever in it the
`not` is, and out of every page where the list names none. Pages are numbered
from 1 by their places, whatever labels they bear. The words are read in capitals
too, a number may have a plus sign and zeros before it, and white space between
any two parts is passed over, so `not4` and `1 - 3` are `not 4` and `1-3`.
Whatever else is written is refused with the item it is in and what is wrong with
it, a `PageRangeError`: no page or range at all, a page 0, a range that runs
backwards, and one from a page counted from the end to one counted from the
start, which is what `last-1` says, so that nobody gets it for `2last`.

A list is read before there is a document to hold it to, and then says which
pages one of any length has of it. `pages(count)` passes over what the document
does not have and cuts a range at its ends before counting it out; `items(count)`
has the pages of each item by themselves; and `check(count)` refuses a list that
numbers a page the document does not have, a range whose ends cross in it
(`5-3last` in one of six pages) and an item that comes to no page, for whoever
would otherwise do less than was asked and say nothing. `run(count)` is the
`PageSet` of a list of one item, for what is laid on one run of pages.

A stack of two-sided sheets that went through a scanner one side at a time is
every front and after them every back. `DuplexScan` is the order that puts them
together, by the places they have in one document: `DuplexScan::of(count)` for a
document that has both sides, or with the number of each. The backs are taken from
the last sheet to the first, as they come of a stack that is turned over as it
lies, unless `BackOrder::Forward` says that they were scanned from the first.
There may be one back fewer than there are fronts, the last sheet's; any other
difference is `UnevenSides`, since a side is missing or there twice and nothing
says which.

**Merging** ([design](../design/merge.md)). `Merge` puts whole documents into
the one an editor edits: `append(&document, name)` after the last page,
`insert(&document, name, index)` before the page at `index`, each handing back
the indices its pages have, and `finish()`, which hands back what became of them
(`Merged`). Every page of every document says of
pages what it said in its own, so a link leads to the page of its document it
led to, and so do an action, a chain of them, an outline item and the entry the
document opens by. That holds for a destination that says its page by reference,
as 12.3.2.2 has it, and for one that says it by number, as producers write it:
in a source, and in the document where pages go in before its last, such a one is
written as the reference it stood for, and in either one whose number no page has
as leading nowhere, which is where it led. The page a file is attached on, which
an action that goes to the file can say by number alone (12.6.4.4), is given the
number it has once every document is in (`links_land_on_the_right_pages`). A
document put into itself is there twice, and the copies' links are among the
copies (`a_document_merged_into_itself_links_among_its_copies`). What the pages
of one source share is copied once, and documents whose pages share nothing are
written as `import_page` writes them, to the byte
(`pages_merge_to_what_importing_them_gives`).

A document of another format goes in the same way. An EPUB, an XPS document, a
comic archive, an SVG, an HTML page, a Markdown document, an FB2 book and a
picture are each laid out into a PDF as they are opened
([opening](opening.md)), and `Merge` takes that PDF: a page draws and says in the
joined document what it does in the opened one, and its links and the headings of
its outline lead to the pages beside it that they led to
(`inserted_pages_render_as_the_opened_document`,
`documents_of_every_format_go_into_one`). A book, an HTML page or a Markdown
document has no page size of its own and takes the one it is opened at, so one
opened with `OpenOptions::at_page` at the size of the pages it is to stand between
has pages like them. Text set in one of the standard faces embeds none, before
the merge and after it, and is drawn with what the reader has; a save asked for
the face with `SaveOptions::embed` writes it, where its widths are those the text
was set by (`inserted_pages_draw_with_the_face_a_save_embeds`).

What a source's catalog names comes with its pages (7.7.4): its destinations,
those of the name tree and those of the catalog's own `/Dests`, the files
embedded in it, the scripts it opens with, its renditions, alternate
presentations, templates, and the pages and appearances it files by name, the
content sets it took from the web, and any tree the standard does not list. One
policy serves every name found taken, `MergeOptions::renaming`. A name keeps its
bytes unless the document, or one put in before, has it for something else. The
same thing under the same name is one thing, as `difference` has it, but where
it leads to a page, which is its own document's however alike two are. A taken
name is renamed in the source, and in the document for one reason alone, a
structure type that can be called nothing else: `Renaming::Numbered`,
the default, writes `chapter_2`, or the next number that neither uses, and
`Renaming::Named` the name its document was put in under, `annex_chapter`; what
is added is written as the name is, UTF-16 in a string that is UTF-16. Whatever
says a renamed name says the new one: a link, an outline item or an action its
destination, by a string or by a name object; an action that goes to an embedded
file the file's, wherever on its way it comes back to the document; a page the
template it was made from; a rendition its own
(`name_trees_merge_and_rename`, `links_land_on_the_right_pages`). A name that
names nothing in its own document names nothing in the joined one, whichever
document has something under it (`a_name_that_names_nothing_is_not_anothers`).
A document's scripts run in the order of their names, a renamed one in its new
name's place.

A source's form is joined to the document's (12.7), or is the form where the
document has none. Its fields follow the document's, and the order they are
worked out in follows the document's order, so that `fill_field` and
`recalculate` do for both what they do for each
(`two_forms_merge_and_fill`). A field is renamed by the first part of its name,
`total.net` to `total_2.net`, because two fields of one name are one field to a
reader, and what says it follows: a hide, a submit and a reset action, and what a
signature locks (`what_says_a_field_says_its_own_documents`). The default
resources of both are there, and a default appearance, a field's or a free text
annotation's, says the font, the colour space, the pattern and the graphics state
it draws with as they are called there
(`default_resources_join_and_default_appearances_name_their_own`). What a
source's form says for every field that says none, its `/DA` and its `/Q`, those
fields say where the joined form says something else
(`what_a_form_says_for_its_fields_they_say`). A signature field arrives without
its signature, which is of its own file's bytes, `SignatureDropped`; an XFA form,
which knows its own document's fields alone, does not come, and the document's
own knows none of those added, `XfaNotJoined`; and an entry of the form that the
document has another of is `NotCarried`
(`what_a_form_leaves_behind_is_told_of`).

A source's structure tree is joined to the document's (14.7), or is the tree
where the document has none, so that what was tagged in its own document is
tagged in the joined one. What `validate_pdfua` finds nothing wrong with in two
documents it finds nothing wrong with in the one, nor `validate_pdfa` with what
PDF/A asks of a tagged one, and each line of text is in the elements it was in,
in the language it was in, under the headers and the attributes it had
(`a_merged_tagged_document_passes_what_each_source_passed`). The elements go
where their pages do: before what is all of later pages, into a `Document` that
is of pages on both sides of them, and on past a section whose headings would
come more than a level under the last of theirs
(`a_source_s_elements_go_where_its_pages_do`). Two trees of PDF 2.0, each of one
`Document`, are one of a `Document` that holds both
(`a_tree_of_pdf_2_holds_one_document`). What a source files in its parent tree is
filed under numbers that nothing of the document is filed under or says
(`what_is_filed_is_under_a_number_of_its_own`), and what names an element, a
table's cell its headers or an action a place in the structure, names the copy
(`what_says_an_element_says_it_still`).

Structure types, attribute classes and the identifiers of elements are names
under the same policy
(`types_classes_and_identifiers_are_renamed_where_they_are_taken`). A standard
type is known by its name, and one that an element in a namespace says is that
namespace's, so neither can be called something else: where the document's own
role map has another meaning for one that a source says, it is the document's
elements of that type that are renamed, and its role map with them, `Renamed`
with the document's number, 0
(`a_type_that_can_be_called_nothing_else_is_freed_for_what_says_it`,
`a_type_of_a_namespace_stays_what_it_is`). A document has headings of one sort
(14.8.4.3.5), so those of one that says no level of its own, `H`, are numbered
where another of the documents numbers its: `HeadingsNumbered`.

Whether it is tagged and which language it is in the document says of its own
pages, and goes on saying. A source in another language says so on its elements,
or is `NotCarried` where it has none, and one that is tagged where the document
is not, or the reverse, is told of, `Tagging`; a document with no pages of its own
says what the first with some says
(`a_document_says_of_its_tags_what_its_own_pages_are`). The files and the lexicons
the root of a tree has are both documents', and any other entry of it is the
document's where that has one (`what_else_the_root_of_a_tree_has_is_joined`). An
element written in place, a list that is an object, a tree that leads back into
itself and one as deep as it has elements are each read once and whole
(`a_tree_is_read_however_it_is_written`, `a_tree_is_read_however_deep_it_is`).

The outlines are one (12.3.3), as `MergeOptions::outline` has it.
`OutlineMode::Joined`, the default, puts a source's items among the document's in
the order of the pages, before the first that leads to a page after its own.
`OutlineMode::PerDocument` gives every document an item, closed, that leads to its
first page and holds its outline: called what the document was put in as, or by
the document's own title where that is nothing, and for the one they are put into
what the mode says (`outlines_and_labels_merge`,
`a_document_is_called_what_it_was_put_in_as`). An item keeps its title, its colour
and style, whether it is open and where it leads. The joined outline is what a
reader meets of each document's from its first item on: a list that comes back to
itself ends there, a page that an outline comes to is given an item of its own, and
every item's parent, neighbours, ends and count are written as they then are
(`an_outline_is_read_however_it_is_written`,
`an_outline_is_joined_however_deep_it_is`). Any other entry of an outline's root is
the document's where that has one
(`what_else_the_root_of_an_outline_has_is_joined`).

A page is labelled as its own document labels it (12.4.2), wherever it is now, and
a range that pages were put into the middle of goes on after them at the number it
had come to. Where some of the documents label their pages, the pages of one that
does not are labelled by their numbers in it, but for those put in after the last
page, which go on from its label as any page added there does; where none does,
nothing is written (`outlines_and_labels_merge`,
`labels_are_joined_however_they_are_written`). A document's range for pages it has
not is left out, since others would come to stand there.

A layer is shown where it was shown (8.11): as the document opens, for a use such
as printing, turned on or off by hand, and in each of its document's own
configurations, where the layers of the others are as they open
(`a_layer_shows_what_it_showed_in_its_own_document`,
`layers_intents_and_preferences_merge`). The groups, their order, the radio buttons
and what is locked are one document's after the other's; a document without layers
has those of the first put into it that has some, whole
(`layers_come_whole_to_a_document_that_has_none`). A group that had no effect in
its own document, having an intent that nothing there asked for (8.11.2.3), and
would have one under the other's, is shown as it was and locked. Two configurations
of one name are called apart under `MergeOptions::renaming`
(`configurations_are_called_apart`), and where the document says that it is PDF/A,
an order of its layers is of them all
(`an_order_is_of_every_layer_where_the_document_says_it_is`). Configurations and
layers past what a reader reads, or past what the configurations may list
together, are `EntriesDropped` (`what_layers_there_is_no_room_for_is_told_of`).

An output intent (14.11.5) that both have alike is there once, with the one profile
(`an_output_intent_the_documents_share_is_there_once`), and one for a use the
document has none for is added. Of two for one use the document's stands and
`OutputIntentDiffers` names the other, which a document of PDF 2.0 has on the pages
it was for (`pages_say_what_they_are_for_where_the_document_cannot`). A document
that says it is PDF/A has one profile between all of them
(`a_document_of_pdf_a_goes_by_one_profile`). What a document says it conforms to,
PDF/A, PDF/UA or PDF/X, it goes on saying, and `ClaimNotShared` tells of a source
that does not say as much (`a_claim_that_a_source_does_not_make_is_told_of`).

Article threads follow the document's, and an action goes to the one it went to,
by its number or its title too
(`an_action_goes_to_the_thread_of_its_own_document`). What a document does as it is
closed, saved or printed (Table 200) is done for each, and a script that is the
same once (`what_is_done_at_an_event_is_done_for_each_document`). The files a
document is associated with follow one another, and what it needs of a reader is
said once, handled by the script that handled it
(`what_documents_need_and_go_with_follows`). The version is the later, and the
extensions are those of both (`every_extension_is_declared_by_a_version_that_has_it`).
How the document is viewed, what it does as it opens, and every entry that only one
can say of the whole are the document's, the pages its preferences print being those
they were, and a source's that is not the same is `NotCarried`
(`what_one_document_says_for_all_is_told_of`,
`layers_intents_and_preferences_merge`,
`what_a_catalog_has_no_room_for_is_told_of`).

**Scripts are not edited.** One that finds a field, a destination or a file by
its name goes on asking for the old name, which may be the document's, and
`ScriptNames` tells which renamed names a source's scripts say and how many do:
those that have one among their string literals, a field's also in a list with
commas or with a child's after it
(`scripts_that_say_a_renamed_name_are_told_of`). A total that a script works out
from fields it names is the total of the wrong ones once they are renamed, and
the warning is what says so.

`Merged` lists every name that is another, `Renamed`, with what it is a name of
and whose, and what the joined document has not, `MergeWarning`. A tree has as
many entries as one is read to have (`limits::MAX_TREE_ENTRIES`), and a source's
past them are `EntriesDropped`; the document's own tree, where it was read to
that end, is left as it is (`names_past_what_is_read_are_dropped_and_told_of`), and
so it is for the parent tree, the role map and the class map of its structure
(`what_the_structure_has_no_room_for_is_told_of`), and for the page labels
(`ranges_past_what_is_read_are_dropped_and_told_of`).
The catalog's `/Dests` has as many as a dictionary is read to have, and a
source's past them go to the name tree, said by strings
(`a_full_dictionary_of_destinations_overflows_into_the_tree`). An entry of the
name dictionary that is no tree and not the same in both is the document's, and
the source's is `NotCarried`. What says something else here is written where it
is said, in every object that shares one saying of it, since what one object
says as a destination another may say as a title; how much of that is read and
written is bounded (`limits::MAX_MERGED_REWRITTEN`, and more for a larger
document), and what is past it says what it said, `NotAllRewritten`
(`what_objects_share_is_written_out_up_to_a_bound`,
`what_fields_share_is_read_up_to_a_bound`).

A merge dropped before `finish` leaves the editor as it was
(`a_merge_not_finished_is_undone`), and what keeps a document from being put in
is found before anything is changed, a `MergeError`: an index past the last
page, a document on either side that no password has opened, one to be put into
that has no page tree, more pages together than a document is read to have, and
a streamed document some of whose bytes cannot be had, since an object a read
misses would be copied as null (`a_document_is_refused_before_anything_changes`).

Every command of `tpdf` that takes `--pages` reads it as such a list. A command
that reads passes over what the document does not have, since it is given a
directory of files as often as one. A command that writes refuses what `check`
refuses, and a page the list names twice where it can be acted on only once.

**Page geometry.** `tinker_pdf::geometry` changes how pages lie in their space.
Each function takes the places of the pages, which is what `PageRanges::pages`
gives, changes all of them or none, a page the document has at several places only
at the ones named (`part_page`), and returns the places of those it changed;
`GeometryError` says why nothing was.

- `set_boxes(editor, pages, boundary, extent)` gives pages one of their five boxes:
  `BoxExtent::At` a rectangle of default user space, or `BoxExtent::Inside`
  another box of the page by `Insets`, which are measured in points from the sides
  of the page as it is shown, whatever its `/Rotate` and `/UserUnit`, and reach
  outside where they are less than nothing. The box is stated as it comes out, in
  the units of the page's space and uncut, as `set_crop_box`
  states one, and one without room on a page is refused.
- `scale(editor, pages, times)` makes pages so many times as large, with everything
  on them and every length that is said of it.
- `resize(editor, pages, &Resize)` puts what pages show on other paper:
  `Resize::to(paper)` as large as fits and in the middle, on paper that lies or
  stands as each page does; `Resize::zoom(times)` so many times as large on a page
  that stays as large as it is; and by its public fields at any `Scale` (`Times`,
  `Within` a part of the paper, `Cover`) and anywhere on paper of any `PaperSize`,
  whose `named` knows the sizes of ISO 216 and ISO 217 and the common ones in
  inches.
- `add_margins(editor, pages, insets)` adds blank paper to the sides of pages as
  they are shown, or takes some off where an inset is less than nothing.
- `add_bleed(editor, pages, insets, bleed)` gives pages a bleed (14.11.2.1) around
  their trim boxes: with `Bleed::Drawn` it is what they draw beyond those, seen or
  not, and with `Bleed::Enlarged` what they draw within them is as much larger as
  covers it, and nothing is drawn beyond it any more. They state the bleed box and
  the trim box, and their media box and crop box are as much larger as they have no
  room for it.
- `flatten_rotation(editor, pages)` has pages draw what they draw the way their
  `/Rotate` has a reader turn them, and ask for no turn any more: they are shown as
  they were, with `/Rotate` 0, and what is drawn on them afterwards stands upright
  in their space.
- `normalise_origins(editor, pages)` has pages measured from the lower left corner
  of their media boxes, which is at 0, 0 afterwards.
- `flatten_inherited(editor, pages)` writes on pages what the nodes of the page
  tree hand them (7.7.3.4), the media box, the crop box, the turn and the
  resources, each as the nearest node states it, so that each is the page it was
  wherever else it is put. The nodes keep what they state, for the other pages
  under them, and resources a node holds directly are written once for all of them.

What `resize` and `add_margins` put on the paper is what a page shows. The paper is
its media box and its crop box from then on, from the corner the media box had;
another box that took in all the page showed is the paper too, and one that was a
part of that is the same part of it. What the page draws beyond its crop box is not
seen on the paper beside it either: where there is any, a clip in the stream before
the page's own cuts what they draw, but not its annotations, which are no part of
that. Sizes are in points of the page as it is shown, whatever its `/UserUnit`,
which stays what it is. A page that is so already is left alone.

**A page moved in its space takes along all that is said of it.** A `cm` in a
stream before the page's own streams takes along what the content draws, one
stream for all the pages it is the same for, and the page's streams stay the
objects they are. The rest is said in numbers of the page's default user space, in
the page and all over the document, and is said anew:

- the page's boxes, its own and those it inherits;
- the patterns its content paints with, whose `/Matrix` maps to the space the
  content began in and not to what a `cm` makes of it (8.7.2). The page gets
  resources of its own with them, one object for all the pages that had the same
  and are changed alike; a form, a Type 3 font, a pattern's cell or a soft mask's
  group that has no resources and so draws with the page's (7.8.3) gets the ones
  the page had, whose patterns lie where they did in the space it is drawn in;
- the annotations: their rectangles, quadrilaterals, lines, vertices, paths and
  callouts, and pop-ups with what they belong to. One that has a look without a
  `/BBox`, which is drawn where its own matrix puts it, gets that look moved;
- the viewports, and where a measure starts (12.9), so that what is measured on
  the page measures what it did;
- the box a marked-content sequence says it has (14.8.2.2.2), in the content and in
  the page's `/Properties`; a stream that says one is written anew;
- wherever they are, the destinations that lead to the page (12.3.2.2), by its
  object, by its place or by a structure element on it, but for those of an action
  into another document; the beads of the articles that run over it (12.4.3); and
  the `/BBox` in the layout attributes of its structure elements (14.8.5.4), written
  on the element itself where it has it by a class that others are of too.

What the document says of no place stays: a destination's magnification, the size
of the type in an annotation's rich text (`/RC`, `/DS`), an XFA form's layout, what
scripts work out, what a 3D view shows, the guides of `/BoxColorInfo`, and whatever
a producer keeps in `/PieceInfo` (14.5). A stamp on a page that was moved since is
found, changed and taken off like any other: `restamp` puts the form it is given
where it would stand in the page's space as it is by then, by a copy whose
`/Matrix` takes back what the content did before it. One that is cut where the
content draws it, on a page that was put on larger paper since, `restamp` leaves as
it is, because it could only draw another as cut: what replaces a drawing, a
watermark or a header then takes it off and stamps the page anew. A thumbnail of
the page (12.3.4) goes where the page is turned or put on other paper.

**Thumbnails.** A page may have a picture of itself in small, its `/Thumb`
(12.3.4), for a viewer to list pages by.

- `Page::thumbnail()` reads it: a `Bitmap` of its own size, `Gray8` where its samples
  are in `/DeviceGray` and `Rgb8` where they are in any other space, each converted as
  a render converts it. What an image says beside its samples, their space and its
  `/Decode`, that it is a stencil or has a mask, means nothing in one, and one need not
  say that it is an image (`a_thumbnail_is_read_by_what_counts_in_one`). One that has
  not all its samples, or more pixels than a page is rendered in, is a `SampleRefusal`.
- `thumbnails::embed(&document, &mut editor, &pages, &options)` gives each of the pages
  the one that is its render, in the place of any it has: as the editor has the page by
  then, with the longer side as many pixels as `ThumbnailOptions::longest` says, 128
  where it says nothing, in colour or in grey. The render is one like any other,
  `ThumbnailOptions::render_options` being what it is asked for with, and its samples
  are the thumbnail's (`a_generated_thumbnail_is_the_page_at_its_scale`). `Embedded`
  names the image and has the warnings of the render. A page that is changed after it
  keeps the one it has until `embed` is asked again
  (`a_thumbnail_is_of_the_page_as_it_is_edited`), but for one that is turned or put on
  other paper, whose thumbnail goes.
- `set_page_thumbnail(index, &image)` puts in a picture of the caller's, in grey, in RGB
  or in indices into colours of either, and `remove_page_thumbnails(&pages)` takes them
  out, each image with the last page that has it.

A linearized file has the thumbnails behind its pages, in their order, and none with the
first page, as F.3.7 and F.3.10 place them
(`a_linearized_file_has_its_thumbnails_behind_its_pages`).

**Presentations.** `set_page_transition(index, Option<&PageTransition>)` and
`set_page_duration(index, Option<f64>)` write how a page comes to the screen and how long
it stays there, its `/Trans` and `/Dur` (12.4.4), or take them out. A transition is
written with every entry its style goes by and none that it does not, and reads back as
it was given, its numbers to the fifteen digits that a save writes
(`transitions_read_back_as_written`). One that Table 162 does not have, by a direction
the table keeps for other styles, a scale of nothing or a time below it, is refused
(`a_transition_that_is_none_is_refused`).

**Document operations.** Typed setters over the catalog and the trailer, each
read back by the reader this crate already had, so a write followed by a read
is an equality rather than a translation. Every one of them checks
everything before it puts anything, so a refusal leaves the editor exactly as
it was.

- `set_page_labels(&[PageLabelRange])` writes `/PageLabels` as a 12.4.2 number
  tree through `add_number_tree`, one `/Type /PageLabel` dictionary per range
  with Table 159's `/S`, `/P` and `/St`; `page_labels()` reads what each page is
  called by it, and `page_label_ranges()` the ranges. A list
  with no range at page 0 (12.4.2 requires one), a range past the last page,
  one numbering from 0 and two at one page are each a `PageLabelError`. An
  empty list removes the labels. `shift_page_labels(index, count)` is for
  pages about to come in: the labels of page `index` and those after it move on
  by `count`, a range `index` is in the middle of going on from where it was,
  and the pages that come in have no label.
- `attach_file(&EmbeddedFile)` embeds a file (7.11.4): a `/Type
  /EmbeddedFile` stream whose `/Subtype` is the MIME type and whose `/Params`
  carry `/Size`, the MD5 `/CheckSum` Table 45 asks for and the dates given,
  under a `/Filespec` with `/F`, `/UF`, `/Desc` and an `/EF` naming the stream,
  filed in `/Names /EmbeddedFiles` beside whatever is filed there already —
  a tree written directly into `/Names` included, whose entries are carried
  into the new tree rather than dropped — and `attachments()` lists it. A
  name already filed is `AttachError::NameTaken`
  rather than a second entry under one key, which a reader resolves by
  whichever it reaches first.
- `attached_file(name)` reads a file the document has back as an
  `EmbeddedFile`, and `replace_attached_file(&EmbeddedFile)` puts what it is
  handed in the place of the one of that name. The file specification is
  changed where it is, so the catalog's `/AF` and an annotation that name it
  have the new file with it, and what it says beyond an `EmbeddedFile` stays: its
  `/AFRelationship`, its item of a collection, a media type or a date in the
  words the document has it in. `/ID` and `/Thumb` go with the bytes they are of
  (`a_replaced_file_keeps_what_its_specification_says`). The bytes are a new
  stream with a `/Size` and a `/CheckSum` that are theirs; what has the old one
  by a specification of its own keeps it, and it is deleted where nothing
  does. A replacement that changes nothing writes nothing.
- `detach_file(name)` takes a file out of the document's: its entry in the
  tree, its specification in the catalog's `/AF`, and every object only that
  had. `Detached::Deleted` says that the file is gone; `Detached::HeldElsewhere`
  that an annotation, or another object's `/AF`, still has it
  (`a_detached_file_that_something_else_has_stays`). `detach_files(names)` does so
  for several at once, reading the tree and the document once
  (`several_files_are_detached_together`). A `/GoToE` action or a
  collection's `/D` that names the file is left naming it: a reader finds
  nothing there, and for a collection shows the document it is in.
- `attach_encrypted_payload(&EmbeddedFile, &PayloadEncryption)` attaches an
  encrypted document as one, with what decrypts it said in its specification, and
  puts it in the catalog's `/AF`; `wrapper::wrap` makes a whole wrapper with it
  ([document-model](document-model.md), *Unencrypted wrappers*).
- `embed_file(&EmbeddedFile)` writes a file's stream and files it nowhere, for a
  file specification that is not the document's own; `annotate::embed` is that
  for an annotation (below).
- `associate_file(&FileHolder, &NewAssociatedFile)` associates a file with something
  the document has (ISO 32000-2 14.13), as a `FileHolder` names it: the document as a
  whole, its structure tree, a page, an annotation, a structure element, or a form or an
  image XObject. It is embedded as the builder embeds one, under a specification that
  says what the file is to its holder, and is the last in the holder's `/AF`, where
  `Document::associated_files_of` and the readers beside it find it
  (`an_existing_document_is_given_files_and_loses_them`).
  `remove_associated_file(&FileHolder, at)` takes out the one at a place of that list and
  answers as `detach_file` does: what only that specification had is deleted with it. Two
  holders that share a list, or a file, are two from then on, and what is done to one is
  not done to the other (`what_two_holders_share_is_left_to_the_other`). A document has
  such files from version 2.0 on, and before it where its metadata says that it is
  PDF/A-3; in any other, for what is nothing that has files and for a file that cannot be
  written, the answer is an `AssociateError`. Whether an archive may have the file is
  for the save under its profile to say, `write::save_archival`, which refuses it where
  the part does ([pdfa](pdfa.md)).
- `set_outline(&[OutlineEntry])` adds an outline or replaces one, in the
  builder's own vocabulary: a `Target::Page` is an **explicit** destination
  naming the page by reference (ruling 6), so it is never collapsed into a name
  and a page moved afterwards takes its destination with it. Each entry's
  `OutlineStyle` is its title's `/C` and `/F` (`colour_and_style_round_trip`). The
  builder's writability rule is the editor's — a tree the reader would truncate, or
  a colour that is none, is refused whole (`a_colour_outside_the_range_is_refused`).
- `set_article_threads(&[ArticleThread])` gives the document its articles (12.4.3) in
  the place of those it has: `/Threads`, the beads of each in a ring with the page and
  the rectangle of every one, and in each page's `/B` the beads on it, article by
  article. `article_threads()` reads them back as they were given
  (`threads_read_back_as_written`). A bead names its page by reference, so it goes where
  the page goes. An empty list takes the articles out, and what was there goes with
  them unless something else leads to it, as an action that opens an article does
  (12.6.4.6). An article without a bead, and a bead on a page there is not or of no
  area, is an `ArticleError` (`an_article_that_leads_nowhere_is_refused`).
- Replacing labels, attachments or an outline **deletes the old structure's
  nodes, and only those**. The old structure's links are the producer's, so
  they are not trusted to stay inside it: below the root, a node is a
  dictionary with no `/Type` (neither 7.9.6 Table 36's tree nodes nor 12.3.3
  Table 153's items have one), and it is deleted only when nothing reaches it
  once the replacement is in place — read as a save reads it, the pending
  page order included. A last outline item whose `/Next` names an object the
  file does not have names, once the editor allocates that number, the new
  outline's own root, a page inserted earlier or an object a caller has put
  and not yet linked; a `/Kids` into the page tree names pages. None of them
  is deleted. A root written directly into the catalog has its nodes deleted
  like an indirect one's.
- `set_title`, `set_author`, `set_subject`, `set_keywords`, `set_creator`,
  `set_producer`, `set_creation_date(Date)`, `set_modification_date(Date)` and
  `set_trapped(Trapped)` are `/Info` (14.3.3) typed, over `set_info`. A date is
  spelled as 7.9.4 spells one — the closing apostrophe for a 1.x document,
  without it for 2.0 — and one with a field the syntax has no digits for is
  refused (`None`), a UTC offset of a day or more among them, whatever the
  caller's `i32` holds (`i32::MIN` included, which has no `i32` absolute
  value).
- `set_xmp_metadata(packet)` makes a caller's packet the catalog's
  `/Metadata`, `/Type /Metadata /Subtype /XML`, verbatim. **Never
  compressed**: the writer leaves every `/Type /Metadata` stream unfiltered
  whatever `compress` says ([writing](writing.md)), because ISO 19005 forbids a
  filter there and a packet scanner reads the raw bytes.
- `set_viewer_preferences(&ViewerPreferences)` writes 12.2 Table 147 typed:
  every entry the type models is written as stated, a `None` removed, and a key
  it does not model kept where it was.
- `set_language(Option<&str>)`, `set_page_mode(Option<PageMode>)`,
  `set_page_layout(Option<PageArrangement>)` and `set_mark_info(&MarkInfo)` write
  what the catalog says of the whole document: `/Lang` (14.9.2), the panel it opens
  with and how its pages are arranged then, `/PageMode` and `/PageLayout` (7.7.2),
  and `/MarkInfo` (14.7.1). A `None` takes the entry out, or the one of its three, and
  each reads back as it was written (`settings_round_trip`). `/MarkInfo` is written as
  `/ViewerPreferences` is, in its own object where it has one and with a key that is
  not modelled kept. What it says of the document's tags is the caller's to know:
  nothing here makes a document tagged by having it say that it is.

**A packet's own properties are edited in the facade.** `Document::xmp()` reads
it as an `XmpPacket` ([document model](document-model.md)), whose `set` and
`remove` change what it says, and `set_xmp_metadata(&packet.to_bytes())` makes
that the document's. What was not touched stands as it did, and the packet is
as long as it was where its writer left room for that.

**`/Info` and XMP are not kept in step.** Keeping them in step means parsing
a packet and rewriting part
of it, and `tinker-pdf-cos` neither parses nor rewrites XML — it has no edge to
`tinker-pdf-xml`, for the reason `xmp_metadata`'s own documentation gives.
So neither half is derived from the other, and every setter says what
it left: a `#[must_use]` `MetadataSync`, `Alone` when the other half does not
exist and `OtherHalfUnchanged` when it does and may now say something else. A
caller who gets the second is the one who can make the two agree, by an edit of
the packet or of `/Info` — which is what the builder's archival
profile does for the documents it creates.

**Replacing deletes what it replaces.** A second `set_outline`,
`set_page_labels` or `attach_file` deletes the nodes of the structure it
supersedes — outline items, tree nodes, walked cycle-guarded and capped at the
readers' `MAX_TREE_ENTRIES` — rather than leaving them unreferenced, because a
rewrite writes an unreferenced object unless it is garbage-collected and an old
outline's titles are content. What a node *points at* (a file specification, a
label dictionary) is left, since the replacement may point at it too.

**Portfolios.** `set_portfolio(Some(&portfolio))` makes the document a portfolio
(12.3.5), or changes the one it is into that; with `None` it is none any longer, and its
files stay attached. A change is made to what `Document::portfolio()` reads
([document-model](document-model.md)) and handed back:

- A folder is known by its number, so one that is given another name or put into another
  folder keeps its files. One without a number is new, and gets the least that no folder
  has and no file's name says. One that is left out is deleted, and no file may be in it
  by then.
- A field that is left out takes with it what the files list under it. One that files
  have something under stays of its kind.
- What a portfolio says beyond what is read of it stays where it is, such as the colours
  it is shown in and the picture of a folder (`a_portfolio_is_changed_where_it_is`).

Its files are the attached files. One comes in by `attach_file`, under the name that
`PortfolioFolder::file_name(id, name)` gives a file of that folder, and goes by
`detach_file`. `move_portfolio_file(file, folder)` files one in another folder, `None`
being the one that everything is in, and returns the name it has then; the file that is
opened first stays that. `set_portfolio_details(file, &details)` is what its item
(7.11.6) lists of it, each a value of its field's kind. What is written reads back as it
was handed over, and every file byte for byte
(`a_built_portfolio_re_reads_byte_for_byte`).

`portfolio::paths(&files)` says where the files go in a directory that they are written
into: for each a path from there, the names of its folders and its own. What a document
calls these is any text at all, so every part of a path is made a name that a file can
have on every system, as the names of a split document's pieces are: `..`, the letter of a
drive, a separator, a device's name and a full stop at the front lead nowhere. A file has
its extension, and no two have one path, nor one that of a folder: the later has a number
(`files_extract_under_their_folders`, `a_path_leads_to_one_file_and_nowhere_else`).

**Sanitising.** `sanitise(&Sanitise) -> SanitiseReport` takes out what the
four switches name: `javascript` (every JavaScript action — `/S
/JavaScript`, a `javascript:` URI, a `/Rendition` carrying `/JS` — plus
`/Names /JavaScript`, `/AcroForm`'s `/CO` and `/XFA`, and the scripts that a
viewer runs without an action: that of a 3D artwork, `/OnInstantiate`, and
those that rich media are activated with, `/Scripts`), `actions` (the
ones that leave the document, send its data or play media: `/Launch`,
`/URI`, `/SubmitForm`, `/ImportData`, `/GoToR`, `/GoToE`, `/Sound`,
`/Movie`, `/Rendition`, `/RichMediaExecute`; navigation inside it stays),
`embedded_files` (`/Names /EmbeddedFiles`, every file specification's
`/EF` and `/RF`, and the `/Collection` that says how the files are listed) and
`metadata` (`/Info` and every `/Metadata` stream).
`Sanitise::ALL` is the four.

It is **a sweep over every object the editor has**, not the form's script
walkers: `script_summary` and its walkers read the field tree's `/AA`, the
catalog's and `/Names /JavaScript`, and never a page's `/AA`, an
annotation's `/AA` or `/A`, an outline item's `/A` or an action's `/Next` —
each of which a viewer runs. The walkers are how the tests prove the sweep
left nothing *they* can see; the fixture carries the places they cannot see
as well and asserts those by hand.

**An action is what sits where a viewer runs one.** A viewer looks at the
place a dictionary sits and at its `/S`, resolving a reference, and at
nothing more, so in an *action slot* — `/A`, `/PA`, `/NA`, `/OpenAction`,
every entry of an `/AA`, and an action's `/Next`, one action or an array of
them — a dictionary whose `/S` names a Table 198 type is an action whatever
else it carries: an extra `/K` or `/P`, a `/Type /Whatever` or an `/S 9 0
R` does not hide it. An object written on its own sits in every slot a
reference to it does, found by following the slots out from every object
before anything is cleaned, so an indirect `/AA` dictionary or `/Next`
array is swept as what it is, and a reference to an object that is itself a
reference is followed to the end
(`what_a_reference_to_a_reference_leads_to_is_taken_out`). Anywhere else a
stricter test finds actions in places that list does not name — the `/S`, a
`/Type` of `/Action` or none, and neither `/P` nor `/K`, the keys every
structure element has — so a structure element role-mapped to `URI` in the
structure tree, where nothing runs, is not mistaken for one. A value that
is an action by the test its place calls for, in place or by reference, is
removed wherever it sits. Arrays lose elements in two kinds of place only,
an array in an action slot and a page's `/Annots`: a name tree's `/Names`
is positional, and taking an element out elsewhere could shift every key
onto the wrong value. A `/Link` whose `/A` goes and which has no `/Dest`
goes with it, out of `/Annots` — a link to nowhere is a hot spot the strict
validator refuses (12.5.6.5) — while a widget whose `/A` goes stays,
because it is a field first.

**What is deleted is decided on the document as it will be.** An entry
removed is a reference removed; an object only removed entries reached is
deleted, and one anything else still reaches is not — reached through the
pending page order too, since a page `import_page` or `insert_page` added is
written into `/Kids` only by a save. So a script and its
`/JS` stream go, the page a removed action's `/Next` pointed at stays, and no
reference is left dangling. An orphan the file carries — a script object
nothing names, an embedded file stream, a metadata stream — is found by what
it is and goes too. The report accounts for every change:
`SanitiseReport::removed` names each entry taken out of an object that stays
(its `EntryHolder` — an object or the trailer — and the `PathStep`s to it)
and `deleted` each object deleted, both with a `Removal` saying why, and an
object in neither is exactly as it was. As with redaction, **save with
`WriteMode::Rewrite` for the removal to be real**: an incremental update
appends and the original objects are still in the prefix.

**Stamps and watermarks.** `add_resource(page, category, prefix, object)`
registers an object in a page's `/Resources /<category>` under `prefix` and
the smallest number the page's sub-dictionary does not already use, and
returns the name. The page's resource dictionary may be inherited from the
page tree (7.7.3.4) or shared by reference with other pages, so the
*effective* dictionary is copied — with the category's sub-dictionary — and
the copy written onto this page; the shared or inherited original is never
changed. A caller that names several things before it writes any does it in a
copy of its own: `page_resources(page)` is the effective dictionary, and
`name_resource(&mut resources, category, prefix, object)` names in it what
`add_resource` would on the page (`a_resource_is_named_in_the_callers_copy`).
`stamp(page, form, StampPlacement::Over | Under)` registers a form
XObject that way and adds a stream invoking it to the page's `/Contents`
array — before the page's streams for `Under`, after them for `Over` — and
the page's own streams are not rewritten or copied, so an incremental save
carries the page dictionary and the new streams and nothing else. An `Over`
stamp runs in whatever graphics state the page's content left behind, and
inside whatever it left open, so the content is tokenized first (an inline
image's data skipped to its `EI` by the interpreter's rule). If every `q` has
its `Q`, every `BT` its `ET`, every `BMC`/`BDC` its `EMC`, every path the
operator that paints or ends it, and nothing outside a `q` changes the state,
the stamp is simply appended. Otherwise the stamp's stream first ends a path
that nothing painted, which the stamp would paint with its own, and closes what
the content left open, innermost first — so an `/OC … BDC` a producer forgot to
close does not hide the stamp with its layer — and when the content changed the
state outside any `q` of its own, a `q` stream goes before the page's streams and
one more `Q` after them, so a `cm` before an unclosed `q` is undone too. "Changes
the state" includes `TD` and `"`, which look like positioning and set the leading
and the spacings (Table 108). Content that cannot be followed — a stream that
will not decode, a `Q` with nothing to restore — gets one `q` before and one `Q`
after, which isolates the stamp only when that content's own operators balance.
An `Under`
stamp needs no bracket: it runs in the initial state and `Do` restores
whatever the form changes (8.10.1). A form stands where its `/Matrix` puts it in
the page's default user space, a unit of which is as many points as the page's
`/UserUnit` says ([document model](document-model.md)): what is to be as large as
it was drawn, in points, takes the unit back in its matrix. `stamp_marked` is
`stamp` with the form drawn in a marked-content sequence of its own (14.6), a tag
and a property list written out where it stands: `Artifact`, for what is no part
of the document's content (14.8.2.2).

**Taking a stamp off.** `page_forms(page)` lists the forms a page can draw,
each by the name its resources have for it, which for a stamp is what `stamp`
returned. `unstamp(page, name)` takes one off: every drawing of it in the
page's content, the marked-content sequence a drawing is alone in, and the
resource. Where nothing but this editor's stamps has changed the content
since, what is left is what the page had, its own streams: the `q` and the
closers a stamp over it needed go with the last stamp that needs them, and a
resource dictionary that says what the page would inherit is the page's own no
longer. A producer may have joined the page's streams since, or parted them
between any two tokens (7.8.2); the drawing is found all the same, and a stream
it shares with something else is written anew without it. `restamp(page, name,
form, marked)` has the same name draw another form at the same place in the
content, over and under what the stamp was over and under, standing in the page's
default user space as `stamp` has it stand; it returns `None`, and changes nothing,
where the content cuts what is drawn there. Both return the
objects the page names no longer, and `delete_unreached(&objects)` deletes
those nothing in the document reaches any more, with what only they reached. It
walks the whole document to know, so it is called once for all an edit cut
loose; until it is, or a save collects garbage, what was taken off is still in
the file.

`add_form(&FormXObject, resources)` writes a form in the editor, and
`import_page_as_form(source, page, matrix)` turns another document's page into
one: its content joined, its crop box the `/BBox`, and its resources copied with
everything they reach, in the numbers its file states. A page with a `/Group` is
that group as a form (11.4.7): what it blends blends with the page under the
stamp, unless the group is isolated.
`import_pages_as_forms(source, &[PageForm])` does so for many, copying what
two of them draw with once and making one form of two that come out alike; a
`PageForm` states a page, the matrix that places it and what else the form's
dictionary has. A form has no `/UserUnit`, so the matrix is of the page in points:
the form of a page that states a unit has that in its `/Matrix` first, and is as
large as the page is on paper. A page drawn inside other content is no piece of
the structure it was written for, so marks that name an element of it (`/MCID`,
14.7.4.2) or say what is an artifact of its page are left out, of its content and
of every form it draws, and what its content leaves open is closed. The layers it
draws in come along, are listed in this document's `/OCProperties` and are shown
or hidden as the source's default configuration has them; a page of the
document's own draws in the layers it always did.

**Drawing on a page.** `tinker_pdf::Stamps` draws on the pages of an opened
document with everything a new page is drawn with: shaped text, paths, images,
placed pages ([creation](creation.md)). `Stamps::new(&editor)` holds a
`DocumentBuilder` (`builder()`, where a font, an image or a form is
registered), and `draw(index, StampPlacement, |builder, page| …)` hands over a
page as large as page `index` is shown, `page_size(index)`, in points, its origin
the corner shown at the lower left and its `y` going up the page as it is read,
whatever the page's crop box, `/Rotate` and `/UserUnit` are. `apply(&mut editor)`
then brings what was drawn into the document, each page's drawing a form that
`stamp` draws over the page or under it, so the page's own content is not
touched, and its fonts and images are written once for all of them. Two
drawings that are alike are one form. A drawing stays with its page: moved, it
is drawn where the page has gone, and `apply` returns `false` where a page is
there no longer. A page the document names at several places is drawn on at the
one that was asked for, and made a page of its own there (`part_page`, above).
A caller that has pages in hand and no function to draw them by takes the builder
from `Stamps::builder_for(&editor)`, draws its pages as in any document, and says
which page of the document each is for: `Stamps::of_builder(&editor, builder,
&[(index, placement)])` lays them as `draw` does
(`pages_in_hand_are_drawn_as_a_function_draws_them`).

What the document says of itself stays true. Where its catalog says its
content is marked (14.7.1), what is drawn is an artifact, as everything outside
the structure is (14.8.2.2). Where it claims to be PDF/A, the builder is one
under that part, with the destination profile of its output intent, and refuses
what the part forbids as it does in a document of its own
([pdfa](pdfa.md)); `builder().refusals()` says what.

**Page objects** ([design](../design/page-objects.md)). `page_objects::read(&editor,
page)` reads a page into the things its content draws, a `PageObject` each, in
the order drawn: a path, what one text-showing operator shows, an image, an
inline image, a shading, or a form with what it draws inside it. They are the
interpreter's own grouping of the content
([content and text](content-and-text.md), "Page objects"), read over the
resources a render resolves names in, so a page reads as it draws, whether its
content is one stream or an array cut between an operator and its operands
(`a_built_page_reads_as_what_the_builder_drew`). Each says:

- its **matrix**, from the space of the content it is written in — the page's,
  or its form's — and its **placement**, the same to the page;
- its **colours**, as the content writes them (`ObjectColor`: an operator's own
  numbers, or a space's name with its components and its pattern) beside what
  they resolve to, and its line, blend mode and whether a soft mask is in force;
- for a run, its text, its glyphs with their codes and their boxes, its font's
  name, object, `/BaseFont` and kind, its size, its text-state parameters and
  the text matrix that places its first glyph;
- its **box**, and what of it can **show**: cut to every clip it is drawn under
  and to the crop box. The clips and the marked-content sequences are lists on
  the page, each entry naming the one around it, and a form's `/BBox` is a clip
  among them;
- the layer that hides it, where one does.

An object's name is its path, an `ObjectId`: its place on the page, or a form's
place and its own inside the form, `4/0`. A page that asks for more than 64 MiB
of objects keeps the first of them and says how many it draws
(`PageObjects::drawn` beside `kept`). `Page::images` lists the same placements
(`image_objects_are_the_placements_the_listing_gives`).

Reading takes one view of the editor, whose cost is every edit made so far, so
a caller reading several pages takes a `Reader`, whose one view serves them all.
Nothing read borrows the editor, and an edit made after the view is not in what
is read from it (`a_page_reads_as_its_editor_has_it`).

**Editing a page's objects.** `page_objects::apply(&mut editor, &page, &edits)`
makes a list of `Edit`s to a page that was read, the whole list or none of it:
the edits are planned over what was read before anything is written, so one
refused, an `EditError` by name, leaves the editor as it was, the number its
next object would have among the rest (`a_refusal_leaves_no_copy_behind`). The
content is spliced, each edited object's operators replaced and every other byte
copied as it is, and written back stream by stream:

- **only a stream whose bytes changed is written**, in its own object, so an
  incremental save carries it and nothing else; an operator whose operands end
  one stream of `/Contents` and which begins the next rewrites both
  (`a_replacement_rewrites_only_its_own_part`). It is written as plain operators,
  its filter gone, and compressed again only by a save asked to compress;
- **a stream another page draws**, or this one draws twice, is copied, and the
  page's `/Contents` names the copy (`a_stream_something_else_draws_is_copied`);
- **a page with no content** is given a stream;
- **edits that change nothing write nothing**: no object, and the editor stays
  as clean as it was (`a_no_op_edit_writes_nothing`, over every page of every
  document committed here).

`Edit::Remove` takes an object off the page, and what is left draws as on the
page built without it (`removing_an_object_renders_as_the_page_built_without_it`,
over every kind). Its operators go and nothing else: the state set for it, the
clip it was drawn under and the brackets of its marked content stay, so a
structure element's sequence still exists. A path that also clips keeps its
construction and its `W` and is ended by `n` in place of its paint. A run is
replaced by the displacement of its advance, `[n] TJ`, its number the one that
leaves the interpreter's pen where the run left it to the bit, wherever a later
operator shows from there, after what a `'` and a `"` do besides showing
(`a_run_removed_leaves_the_others_where_they_were`); where nothing does, by
nothing. An object that content written as 8.2 does not admit ties to what is
around it — a form whose last point a later path begins at — is refused as
`Entangled`, and a run whose outlines clip what is drawn after it (9.3.6) as
`ClippingText` (`an_object_clipped_by_text_is_clipped_where_it_goes`).

`Edit::Matrix`, `Edit::Fill`, `Edit::Stroke`, `Edit::Blend` and `Edit::Dash`
change the state one object is drawn in, and the page draws as one built with
it so (`a_state_edit_renders_as_the_page_built_with_that_state`, over every kind
but text). The object's operators stand between a `q` and its `Q`, behind the
operators that set what changed, so nothing drawn after it sees the change:

- **a matrix** is the one the object is to be drawn under, whatever is in force
  there. The `cm` written is it times the inverse of the one in force, its six
  numbers searched to the last place for the ones the interpreter composes back
  to exactly the matrix asked for, or the nearest where none do, a unit in the
  last place from it. The object's clip and its soft mask stay where they are;
- **a colour** is an `ObjectColor`: a device operator's numbers, or a space the
  resources of its stream name, with its components and its pattern;
- **a blend mode** is a `gs` naming a graphics state that sets `/BM` and nothing
  else: one the page has, or one added to a `/Resources` of the page's own
  (`a_blend_mode_is_registered_on_the_page_alone`);
- **a dash** is `d`'s array and its phase, in the user space the object is drawn
  in.

A path that also clips is painted between the `q` and the `Q` and clips after
them, by its own construction ended by `n`, where it did. Operators that only
set a parameter, which producers write inside a path though 8.2 admits none
there, go before it (`operators_inside_a_path_are_taken_out_of_it`); any other
there refuses the edit as `Entangled`. An inline image the content ends inside is
given the `EI` it lacks, since the `Q` would else be read among its samples
(`an_inline_image_without_an_end_is_ended`). Of two edits that set one thing of
one object the later wins, and an edit that asks for what the object already has
is no edit (`an_edit_that_restates_the_state_writes_nothing`).

`Edit::Layer` puts an object of any kind in a **layer**: what draws it, with all that the
list changes of it, stands between `/OC /MC0 BDC` and `EMC`, the layer named in the
resources of its stream, and inside whatever marked content is there, as 8.11.3.2 advises.
The object is drawn where the layer is shown and nowhere else, and what is drawn after it
as it was either way, its clip and its pen with it, since a hidden layer sets the state it
would set (`an_object_put_in_a_layer_is_drawn_where_that_is_shown`, over every kind, with
everything else a list may ask of it). One that stands in the layer already is not put in
it again. What the document does not list as a layer is refused as `NoSuchLayer`.

A **run** takes the same edits inside its text object, where 8.2 admits no `q`,
and what is shown before it and after it there draws as it did
(`a_text_run_state_edit_renders_as_built`). A colour, a blend mode and a dash
are set before the run and put back after it, the colour by the bytes of the
operators that set it, so that one of a `/Separation` or an ICC space is what it
was to the last component (`a_colour_is_put_back_as_it_was_written`), and what
else a `'` and a `"` do is still done (`a_run_of_a_quote_keeps_what_else_it_does`).
For a matrix the run is **set apart**: its text object ends before it, it stands
in one of its own between a `q` and its `Q`, and another opens after it, whose
text matrix is put back where the next operator shows from it and whose line
matrix where the next moves from it, each by a `Tm` that reads back bit for bit.
So it is for a colour no operator there can put back: the black a page begins
with, where its resources take DeviceGray for another space (8.6.5.6). Text shown
outside any text object, which 8.2 does not admit, stays where it was as well
(`what_is_shown_outside_a_text_object_stays_where_it_was`).

Two things keep a run in its text object: marked content opened inside the
object, which 14.6.1 has end before the object does, and a render mode that
clips by all the object's outlines together (9.3.6). A run there is placed by its
text matrix instead, which carries its glyphs as the matrix asked for would; the
width and the dash of a stroke it does not carry, so a stroked run there is
moved and not scaled (`a_run_that_cannot_be_set_apart_is_placed_or_refused`).

`Edit::Text` shows other text in a run's place, and `Edit::Font` shows a run in
another font its stream's resources name, at another size, or both; the page draws,
and its text reads, as one built with the run so
(`a_run_given_new_text_renders_as_built`,
`a_run_given_another_font_renders_as_built`):

- **each character is written by a code of the font that says it**, read
  backwards from `/ToUnicode` or a simple font's encoding and checked forwards,
  with a glyph of the font's own program, or a procedure, to draw it: the code
  the run already shows it by, where it has one, else the lowest, or a
  ligature's where it has none alone (`a_run_is_encoded_as_its_font_says`,
  `every_kind_of_font_is_given_text`). A run that is not drawn, an OCR layer's,
  needs no glyph, and a font that embeds no program is drawn by whatever face
  its reader has;
- **the first glyph stands where the old one did**, and what follows the run
  stays where it was: a displacement takes up the change of advance, found by
  running the new operator through the interpreter from the run's own state;
- **another font** is selected before the run and the old one after it, by the
  bytes of the `Tf` that selected it, or by its name where a graphics state did
  (`a_font_a_graphics_state_selected_is_put_back_by_name`);
- **the adjustments between the old glyphs** go with the text they spaced, and
  stay, at the new size, where only the size is another.

A run given no text at all is taken off the page. A character the font has no
code or no glyph for is refused by name, and the font with it
(`a_character_the_font_cannot_draw_is_refused_by_name`). The marked content a run
stands in stays, and what it says of the text goes with that, below.

`page_objects::apply_with_faces(editor, page, edits, faces)` applies the same edits and
refuses no character along a line. The text a run is given, and what a run says in
another font, is there a text as it reads: letters join and what reads from the right is
drawn from there, against the end the run had (`a_run_is_given_a_text_as_it_reads`).
What the font has no code for is shown as a placeholder's value is, below: the font
gains it, or one of `faces` shows it, or the fallback face the build carries, or its
name; and `Edited::warnings` says what is not in the run's own font
(`missing_glyphs_fall_back`).

`Edit::Insert` draws something new between two objects, and `Edit::Move` draws an
object of the page earlier or later among the others. The place is named by the
object after it, or by the one past the last. What is drawn there is one unit,
`q` to `Q`, in the gap the interpreter found between the two
([content and text](content-and-text.md), "Page objects"): it takes nothing from
the state in force there and leaves nothing behind it, and a text object open
there ends before it and goes on after it, its matrices put back. It is one of
three things:

- **an object of the page**, moved: drawn as it is where it stands, under its own
  clips and soft mask and in its own marked content, whatever set the state it is
  drawn in (`reordering_renders_as_the_page_built_in_that_order`,
  `an_object_takes_its_state_wherever_it_goes`: every kind, in every gap of a
  page whose objects each take over state from the ones before). What else the
  list asks of it is done where it goes
  (`an_object_moved_is_changed_where_it_goes`), and one moved to where it is
  already writes nothing (`a_move_to_its_own_place_writes_nothing`);
- **a copy** of an object read from any page of the document,
  `PageObjects::copy(&id)`, one a form draws among them, drawn where it was or
  under `ObjectCopy::under`'s matrix
  (`inserting_renders_as_the_page_built_with_it`,
  `a_copy_out_of_a_form_draws_what_the_form_did`,
  `a_copy_out_of_nested_forms_takes_what_each_gave_it`). A resource goes by the
  name it had where that stands for it on this page or for nothing, and by
  another where it stands for something else
  (`a_copy_takes_its_state_and_its_resources_along`). What a form or a Type 3
  font that brings no resources of its own names is given to the page too
  (`what_brings_no_resources_is_given_what_it_names`);
- **operators** a caller writes, drawn as if they began the page: in the state a
  page begins with and its default user space, their names the page's
  (`operators_written_begin_in_the_state_of_a_page`). They have to read as whole
  objects by themselves, every operator where 8.2 admits it with the operands
  Annex A gives it, everything they open closed, nothing else closed and one
  thing at least drawn, or they are refused as `NotWhole` with the byte that is
  not (`operators_that_are_not_whole_are_refused`).

**The state is made again parameter by parameter**, each that the place has
otherwise and that the object is drawn by: a colour by the operators that set it,
a clip by the path or the outlines of the text it was made by, and a soft mask by
its `gs`, each under the matrix it ran under; what is a number or a name of its
own by its value; and what only a graphics state sets by the `gs` that set it, or
by a graphics state of the entries that did. What an object is drawn by is the
interpreter's to say, which runs its operators once more from a state no content
sets.

**Marked content goes with an object.** A sequence all of whose objects are moved
to one place is moved, brackets and all, and one that says nothing of its own is
opened again round the object. One that says which it is, by an `/MCID`, or what
all it holds stands for, by an `/ActualText`, an `/Alt` or an `/E`, can be neither
written twice nor parted, so an object that shares one is refused as
`SharedSequence` unless the others go with it
(`a_move_takes_marked_content_along`). A copy is drawn in the layers it was, and
under no `/MCID`: 14.7.4.2 has an identifier name one sequence of a page, and
which element claims the copy is the structure tree's to say
(`a_copy_is_drawn_in_the_marked_content_it_can_be`). A place between two objects
of one sequence is inside that sequence, so what is drawn there is part of what a
structure element claims; a place where one sequence ends and another begins is
in neither.

**What a form draws is edited as what the page does**, by its name inside the
form, `4/0`: every edit above changes it in the form's own stream, in the form's
space and by the names of its resources, or for a form that brings none by those
of whatever draws it (8.10.1), where what an edit registers goes too
(`an_edit_inside_a_form_renders_as_the_form_built_so`,
`a_form_without_resources_is_edited_by_the_names_of_what_draws_it`). A form is one
stream however many things draw it, so:

- **where the placements the list changes are all that draws it, the form itself
  is written**, and what draws it is not: the page's own content, and a form
  around it, keep every byte;
- **where anything else draws it, it is copied for them.** The copy is named in
  the resources of what draws them, `/Fm0` as `/Fm1`, and their `Do`s draw it by
  that name; the page's other placements, and other pages, draw what they did
  (`a_form_drawn_twice_is_copied_for_the_placement_edited`). Placements changed
  alike share one copy, those changed otherwise have one each, and where the list
  changes every one of them the form itself is the first
  (`placements_edited_alike_are_one_stream`);
- **a form inside a form** is written outwards by the same rule: its copy is
  named in the form around it, which is written itself or copied in its turn
  (`an_edit_in_a_nested_form_is_written_outwards`).

What draws a form is what `drawers.rs` reads of the document, the reading
redaction makes too: other pages, soft masks' groups, glyph procedures, tiling
cells and annotations' appearances, at any remove
(`a_form_anything_else_draws_is_copied`). On the page itself its own objects say
it, less the placements the list takes away; a page that draws more than was
read of it may draw any form, so on one each form edited is copied
(`nothing_is_drawn_deeper_than_forms_are_followed`). A form that draws itself,
which 8.10.1 forbids and no reader follows, is written itself or not at all: a
copy would draw it (`a_form_that_draws_itself_is_edited_in_place_or_not_at_all`).

An edit inside a form goes on from the state the form is drawn in, and what it
puts back is what is there once the list is applied: a run recoloured in a form
that takes its colour from the page is followed by the page's, and by the new one
where the same list gives the form another
(`an_edit_inside_a_form_goes_on_from_what_draws_it`). A place inside a form takes
what one on the page does; what is drawn there is under the form's box, and what
that would cut is refused, as is a move out of a form or into one
(`things_are_drawn_at_places_inside_a_form`): a copy drawn there, and the object
removed, do that.

What cannot be drawn in a place is refused by name
(`a_place_that_cannot_take_it_is_refused`,
`what_ties_an_object_to_its_place_is_named`,
`a_copy_that_cannot_be_drawn_is_refused`):

| `EditError` | Where |
| --- | --- |
| `Clipped` | the place is under a clip the object is not, a form's box among them, which no operator enlarges (8.5.4), unless it is a shape of three or four straight sides holding the page or all that the object paints |
| `Hidden` | the place is in a hidden layer the object is not in |
| `ClippingText` | the place is in a text object that clips by all its outlines together, or the object is a run of one that clips something |
| `SplitsSequence` | the place is in marked content opened inside a text object |
| `Entangled` | the place is inside a path, or before one built on from what a path before it left, or after an inline image the content ends inside; or the object is such a path, or a form that takes something from what is around it; or the form edited inside is drawn inside a path, or draws itself |
| `AnotherStream` | the object is drawn by another stream than the place it is to move to |
| `TooDeep` | 64 graphics states are saved there, or would be, or forms would be drawn there deeper than the 16 a reading follows |
| `NoSuchResource` | the operators name something their stream does not have, or a copy something its own page did not |
| `TiedToPlace` | the object is drawn by what no operator gives it there: another default colour space (8.6.5.6), a pattern placed by another form's space (8.7.2), the names of whatever draws a form with no resources, or a value a page begins with that no operator sets |

`Applied::written` lists the objects written: each form or its copy, after the
forms it draws, then the page's streams, and the page itself where it names
something new. What replaces what in one stream may write 64 MiB, and so may the
copies one list makes of a form drawn often, past the first; more is refused as
`TooLarge` (`copies_of_a_form_past_what_a_list_may_write_are_refused`). A page is
read again to be edited again: `page` is what it was, and applying to one whose
content has changed since, or that of a form it or what is inserted draws, is
refused as `Stale` (`a_form_changed_since_it_was_read_is_stale`), one the editor
no longer has as `PageGone`, and one read from another document as
`OtherDocument` (`an_old_reading_is_refused`). Which streams the pages share, and
what draws each form, is read once for every page edited from one `Reader`, kept
as each edit leaves it (`a_form_shared_by_pages_is_the_last_ones_own`), and read
again only where the editor was changed by something else
(`DocumentEditor::revision`, a number no two states of any editor share).

**Editing a document is linear in its pages**, with one `Reader` for all of them:
a view is as much work as the edits made before it, so one taken for every page is
quadratic. An editor asked to count (`DocumentEditor::count_work`) counts the view,
each page read from it and each edit made to that — the streams decoded, the tokens
and operators read, the walks of the page tree — in one tally with the save after
them, which hands it back (`SaveOptions::stats`, [writing](writing.md)), and writes
the bytes it would have (`a_counted_edit_writes_what_an_uncounted_one_does`).
`editing_every_page_is_linear` holds that tally at 4 000 pages to 4.4 times what it
is at 1 000, the bound of the guard suite's A2
([performance](../design/performance.md)), with an object of each page removed and
another recoloured, on the pages themselves and in a form of each page's own and one
they all draw.

**Placeholders.** `page_objects::replace_placeholders(&mut editor, &page,
&placeholders, &faces)` shows a value in the place of a text, wherever a page that
was read shows that text. A `Placeholder` is the text to find and the value for it,
and `faces` are ones to show what the page's own font lacks in; `Replaced` says what
was written and where each was found, and its `count(index)` how often, so that one a
template does not have is seen to be missing
(`placeholders_are_replaced_and_read_back`).

- **A placeholder is found as the page reads, along one line**
  ([design](../design/page-objects.md), "Text found on a line"): across the runs, the
  fonts and the parts of a `TJ` that show it, whatever order they are drawn in, in
  the forms the page draws, and in text that is hidden or invisible as in text that
  is seen. White space in it stands for white space of any kind and any width, drawn
  or only left between two glyphs, and a space left where it has none ends it. Of
  those that begin at one place the longest is found, the first of the list among
  equals, and no two overlap (`a_placeholder_is_found_as_the_page_reads`).
- **Its value is shown by the run that showed its first character**, in that run's
  font, size, colour and state, the value's own characters in the direction they give
  it (`a_value_is_shown_in_its_own_direction`). A value is one line, so a line break
  or a tab in it is a space. One of nothing leaves the place empty, and a run that
  showed nothing else is taken off the page.
- **What that font has no code for it is given one for**
  ([design](../design/text-editing.md), "The font a word is set in"), where the program
  it embeds has the glyph, or where one of `faces` is the full face that program was cut
  from, which is proven glyph by glyph. The program then gains exactly the glyphs the
  values need (`the_subset_gains_exactly_the_new_glyphs`), in the shapes letters have
  where they join (`letters_that_join_are_gained_in_the_shapes_they_have`), and the font
  says of each new code its name, its width, how it goes down a column and what it reads
  as (`a_font_of_one_byte_a_code_gains_glyphs_and_codes`,
  `a_composite_font_gains_glyphs_by_their_cids`,
  `a_column_gains_glyphs_that_go_down_it`). A font of one byte a code has codes as long
  as any shows nothing (`a_font_is_given_codes_as_long_as_it_has_any`), and one whose
  codes are its program's is given glyphs alone
  (`a_font_whose_codes_are_its_programs_gains_glyphs_alone`). Whatever else the fonts of
  the document show they show as they did. A font that can be given no more, or whose
  face's licence allows no subset or keeps it out of a document, stays as it is
  (`a_font_that_gains_nothing_leaves_the_text_to_another`).
- **White space asks no face for a glyph.** Of a kind the font has no code for it is the
  font's space, as far on as the character is wide. In a font without a space it is a
  standard font's, which draws nothing (`white_space_asks_no_face_for_a_glyph`); down a
  column, where no such font goes, it is a step on to what comes next, and the character
  beside it states it, so that it is read
  (`white_space_of_a_column_is_read_where_nothing_shows_it`).
- **What that font cannot be given is shown in another face**
  ([design](../design/page-objects.md), "A character the run's font lacks"): the
  first of `faces` that draws it, one as heavy and as upright as the font before the
  others, and then one the build carries. A letter and its marks, or whatever else is
  drawn as one, is shown in one face, shaped there, so that Arabic joins and a
  conjunct forms (`every_script_reads_back`); it is as large as the run, spaced,
  raised and turned as it is, and goes down a column where the run does
  (`a_value_in_another_face_is_spaced_as_its_run_is`,
  `a_value_goes_down_a_column_in_another_face`,
  `a_value_is_as_large_as_letters_drawn_by_procedures`). A comma, a bracket or a small
  kana is drawn there as it is down a column, by such a glyph of the font or of the first
  face that has one (`a_mark_is_drawn_as_it_is_down_a_column`). The face is embedded with
  the glyphs shown and no other, once however many values it shows
  (`a_face_makes_one_font`), or whole where its licence allows no subset; one whose
  licence keeps it out of a document is not used
  (`a_face_goes_in_as_its_licence_has_it`). Where no face draws a character it goes
  in a standard font under its name, there to be read, searched and copied, and a
  reader draws what it has for it (`a_font_of_names_says_what_no_face_draws`).
  `Replaced::warnings` says which it was of each such stretch: a
  `FaceWarning::Fallback` with the face, or a `NotDrawn`
  (`replacements_fall_back_for_missing_glyphs`).
- **It stands where `Placeholder::aligned` has it** in the room the placeholder took
  up, from the first glyph of it to the last: against the left of that, against the
  right, as a sum under a column of figures does, or in the middle, by the widths its
  font states and the spacing the run has (`replacements_align_as_asked`). Unasked it
  begins where the placeholder began to be read, which is at the left, or at the right
  where the line reads from the right. Down a column the left is the top and the right
  the foot.
- **Nothing else moves.** The glyphs before the placeholder and after it are shown by
  the bytes they were, where they were, a displacement taking up what the value is
  wider or narrower by (`what_stands_beside_a_placeholder_stays_there`, under every
  operator that shows text and every state that moves a pen;
  `every_kind_of_font_takes_a_value`). A value wider than its placeholder is drawn
  over what stands beside it, on the side it is not held to.
- **Text in a sequence that states one is looked for in what that states** (14.9.4), each
  glyph being what it shows of it (`a_stated_text_is_of_the_glyphs_that_show_it`); glyphs
  that say something else themselves are replaced all together. What it states then has
  the value in it (`a_sequence_states_what_is_shown_in_it`), as below.

The whole list applies or none of it does, and what is written is what `apply` would
write: the streams that changed, with a copy of a form that something else draws too,
and before them the fonts made for the values and what the document's own gained. A
character of a value down a column that neither the run's font nor a face at hand shows
is refused as `apply` refuses one, by name and with the run it was for
(`a_value_nothing_shows_changes_nothing`), and so is a page that is not what was read
(`a_page_is_read_again_to_replace_again`). A placeholder that is nowhere on the page is
not refused, and where none is found nothing is written.

**Filtering a page's operators.** Where the objects say what a page draws, a filter
rewrites how it is written. `content_filter::page(&mut editor, page, &mut filter)`
hands a `ContentFilter` each operator of the page's content with its operands, in
order, an inline image as one, and the stream's end last; with `ContentEdits` the
filter removes it, keeps it, or writes others in its place, before it or after it,
and an operator it says nothing of stays as the bytes it was written in. Each comes
with the state it is about to run in (`ContentOperation::state`: the matrix, the
paints, the line and the text state), unless the filter says it does not ask for it
(`ContentFilter::reads_state`), and is then only read
(`a_filter_hears_each_operator_and_the_state_before_it`). What was written for an
operator can be taken back when what follows shows it is not wanted
(`ContentEdits::place`, `take_back`). `content_filter::filter_parts` is the same by a
function, over a list of pages and streams: it is called with each operation as a value
of its own (`ContentStep`, with its number and, where that is asked for, its
`StepState`) and answers with a list of `ContentEdit`s, one a call of `ContentEdits`,
`TakeBack` naming the operation it marked by its number; each part answers for itself
(`a_function_filters_as_a_filter_does`).

What is written back is what changed, stream by stream, as an edit's is: a filter
that changes nothing writes nothing (`a_filter_that_changes_nothing_writes_nothing`,
over every page of every document committed here, and
`a_filter_that_changes_nothing_leaves_every_fixture_s_content`, over every
determinism fixture), and a stream other pages draw is copied for the page
(`only_what_changes_is_written_and_what_is_shared_is_copied`). A `Pass` runs filters
over many pages with one view of the document, and has the pages that share a stream
share what it becomes, where that is the same for each. `Pass::stream` filters a
stream that is no page's own — a form, a soft mask's group, a tiling cell, a glyph
procedure, an appearance — where it is, for everything that draws it, its other
entries as the file states them (`a_form_is_filtered_where_it_is`); the state it
hands over is the one that stream makes for itself. A filter that writes more than
64 MiB beyond what it takes the place of is refused as `FilterError::TooLarge`, one that
changes a stream in more than 4 194 304 places as `FilterError::TooMany`, and
nothing of it is written (`what_cannot_be_filtered_is_refused`). A `Pass` writes 1 GiB
in all (`MAX_DRAWN_BYTES`), of which what several pages come to alike is counted once,
and refuses a page or a stream past that as `TooLarge` too
(`a_pass_writes_no_more_than_may_be`, `a_run_over_every_page_writes_no_more_than_may_be`).
The design is
[page-objects](../design/page-objects.md), "The filter"; redaction runs on the same
pipeline.

**An outline as text.** `tinker_pdf::bookmarks::of(&document)` reads a document's
outline (12.3.3) as the entries that `set_outline` takes, `export(&entries, format)`
writes entries as text, and `import(&text, format)` reads them from it. What is
imported is what was exported, with every title, destination, colour and style
(`outlines_export_and_import`). `OutlineFormat::Json` is an object whose `format` is
`tinker-pdf/outline` and whose `version` is `OUTLINE_FORMAT_VERSION`, with an entry a
line in its `items`; `OutlineFormat::Text` is for a person to write, an entry a line,
further in than the one it is under, and a tab before each thing it says beside its
title:

```text
Preface	page 3
Part one	bold	open
  Beginnings	page 7 XYZ 72 640 null
  Elsewhere	uri https://example.org/	color 0 0 1
Index	name index
```

A page is counted from one in the lines and from zero in the JSON, and its view has
the name and the numbers that 12.3.2.2 has for it. `OutlineFormat` documents every key
and word, and `OutlineFormat::of` tells which of the two a text is. A text that is no
outline is refused whole, as an `ImportError` with the line and what is wrong there
(`what_is_no_outline_is_told_with_its_line`).

An item may say more than an entry does: that it does something else than go to a
place in the document or to a URI, what is done after it goes there, a page there is
none of, or the structure element it is for (Table 153's `/SE`). `Bookmarks::left_out`
tells each beside the entries, with the item's place in the outline and its title
(`what_an_outline_says_beside_its_entries_is_told`).

**An outline from the headings.** `bookmarks::generate(&document, &options)` makes the
entries of an outline of a document's headings: each under the last one before it whose
level is above its own, going to where the heading begins on its page. `Generated`
holds them beside the headings, and `Heading::source` says of each who says that it is
one:

- `Stated`: the structure tree, for a page it says anything of. An `H1` to an `H6`, or a
  type the document maps to one, has its level, and an `H` is a level below the sections
  it is in (14.8.4.3). The generated outline of a tagged document is its tagged headings
  (`a_generated_outline_matches_the_tagged_headings`).
- `Inferred`: this engine, on a page the tree says nothing of, as every page of an
  untagged document is, or on every page with `GenerateOptions::hide_structure`. A
  heading there is a block of the body, of one to three lines, set at 1.15 times the
  size of the text or more, or one line in bold at that size, by itself or over a line
  that is not bold. It has a letter in it, and does not end in a full stop, a comma, a
  colon or a semicolon. The size of the text is the one that most characters of these
  pages are set in; the sizes of the headings are their levels, largest first, where two
  within a twentieth of one another are one level, and bold at the size of the text is
  the last (`a_heading_is_stated_or_inferred_page_by_page`,
  `headings_are_inferred_where_there_are_no_tags`).

Nothing is set before `set_outline` is handed the entries, which can be changed first,
and `GenerateOptions::levels` leaves out the levels below the one it names.

**A table of contents.** `tinker_pdf::toc::TableOfContents` sets the
document's outline (12.3.3) on pages of its own, and `insert(&mut editor,
index)` puts them before page `index`, or after the last page. An entry is a
line: its title, set in as far as its level (`indent`, and never past the
middle), a row of dots, and the number of the page it goes to, against the far
margin. `styles` has a `TextStyle` a level ([creation](creation.md)), a level
past the last set in the last, and `heading`, `size`, `margins`, `levels` and
`spacing` say what stands above the first entry, how large the pages are (as
large as the page they are put before is shown, unless it is said), what is
left free, how deep the entries go and how far apart they are.

- **The number** is the page's label where the document has labels (12.4.2),
  and its place in the document otherwise, the pages of the contents counted.
  How wide the numbers are says how many pages the contents take, and that
  what the numbers are: the entries are laid until the two agree. Labels stay
  with their pages (`shift_page_labels`, below), and the pages of the contents
  have none.
- **The link.** The whole of an entry, from its title to its number, is a
  `/Link` annotation carrying the outline entry's own `/Dest` or `/A`, so it
  goes wherever the outline's goes: a page, a named destination, a URI. An
  entry that goes to no page of the document has no number, and one that goes
  nowhere no link.
- **A long title** goes on under where it started, clear of the numbers. An
  entry the page has no more room for starts the next, and one longer than a
  page is broken between its lines, each part a link, as the heading above the
  entries is where that is longer than a page. A title is one line of
  the outline: line ends and controls in it are spaces. An entry with no title
  is left out, and those under it take its place.
- **The dots** are a dashed line with round ends (8.4.3.6), in columns down the
  page, and no text. The number is drawn on after a space that stands where the
  title ends, so an entry reads as one line, its title and its number, where
  two pieces of text as far apart would read as two columns.
- **Read from the right**, the titles start at the right and the numbers stand
  at the left: where the style's direction is right to left, or is left to the
  text in a document whose `/ViewerPreferences` say `/R2L` (12.2).
- **In a tagged document** the contents are a `TOC` (14.8.4.4.1) in the
  document's structure, read where the pages stand: a `Caption`, and a `TOCI`
  an entry with its text and its link in it and a `TOC` of the entries under
  it; the dots are artifacts, and `/Tabs` is `/S`. In a document that claims to
  be PDF/A the pages are drawn under its claim, as `Stamps` draws.

`InsertedContents` says which pages the contents are, how many entries they
have, and which characters no font had a glyph for. A document with no outline,
an index past the last page, margins that leave no room for a line, and a font
the document's archival part refuses are each a `TocError`, and nothing is
changed.

**Text that differs from page to page.** What stands at the top or the foot of
every page is one text, in which what differs from page to page is a token:
`Page {page} of {pages}`. `tinker_pdf::pagination::Tokens` says what each
stands for: `pages`, a `PageSet`, is the places of the first page the text is
on and of the last, and whether it is on all of them or, by `Parity`, on the
odd or the even ones; `start` is the number of the first page of that run, its
place in the document unless it is set; `date` is the caller's, since nothing
here asks a clock; `file` is the name of the file; and `bates` is a
`BatesCounter`, a prefix, a suffix, the least digits a number has and the first
number. `expand(text, index, count, labels)` is what a text says on one page.

| Token | What it stands for |
| --- | --- |
| `{page}` | the number of the page, which every page of the run has, the text on it or not |
| `{last}` | the number of the last page of the run |
| `{pages}` | how many pages the document has |
| `{label}` | the page's label (12.4.2), or its place, counted from one, in a document that has none |
| `{date}` | the date, `2026-03-09` |
| `{file}`, `{file:stem}` | the name of the file, and the same without its extension |
| `{bates}` | the page's Bates number, which counts the pages the text is on and no other |
| `{{`, `}}` | a brace |

A number may have a format after a colon: `i`, `I`, `a` or `A` for small or
capital Roman numerals or letters, as 12.4.2 counts them, or zeros for how many
digits it has at the least, `{page:000}`. So may a date: `YYYY` or `YY`, `MM`
or `M`, `DD` or `D`, `hh` or `h`, `mm` or `m` and `ss` or `s`, two of a letter
for two digits, and anything but the letters from A to Z for itself,
`{date:D.M.YYYY}`. A brace that opens or closes nothing, a token there is none
of, a format it does not take, and a `{file}` or `{bates}` with nothing to
stand for are each a `TokenError`, with where in the text it is.

**Headers and footers.** `pagination::HeaderFooter` has a `Band` of three texts
for the top of the pages and one for their foot, `left`, `center` and `right`,
and the tokens, the margins and a colour. `add(&mut editor, &style)` sets them
on the pages the tokens say, shaped ([creation](creation.md)), each page's
header a form and its footer a form, laid over the page as `Stamps` lays what
it draws: as the page is shown, whatever its `/Rotate`, crop box and
`/UserUnit`.

- **Where they stand.** A header hangs from the top margin and a footer stands
  on the bottom one, between the left margin and the right. The three texts of
  a band share a line, the first of a header and the last of a footer. Two too
  long to stand side by side, an em apart, are broken into lines, each in as
  much of the width as it needs or in half of what the two share; the middle
  one stays in the middle, and the two beside it have as much as each other.
- **A page without room** for both between its margins gets neither, and
  `Paginated::without_room` names it; `missing` has the characters no font of
  the style draws.
- **They are no content of the page's.** Each is a pagination artifact
  (14.8.2.2.2), in a tagged document and in one that is not: `/Subtype`
  `/Header` or `/Footer`, `/Attached` the edge it is at, as the page is read,
  and `/BBox` the box around its lines. `Page::text` leaves an artifact out;
  `InferenceOptions::hide_structure` reads it.
- **Found again.** Each form carries a record of what it is: a page-piece
  dictionary (14.5) under this engine's own key, which says which part it is of
  a set, and the set, one dictionary for all its pages, says the rest — the
  texts, the tokens, the margins and the colour, and the style but for its
  fonts' programs. `HeaderFooter::recorded(&editor)` reads the sets back, a
  `RecordedHeaderFooter` for each time they were put on a document's pages,
  with the pages that have them now, wherever those have gone. A page's own
  `/PieceInfo`, and what another producer keeps on a form, is that producer's
  and is not touched; and a producer that writes a page's content anew keeps
  the record for as long as the page draws the form.
- **Changed or taken off.** `replace(&mut editor, &settings, &style)` draws
  them anew, on a page that has them at the same place in its content, over and
  under what they were over and under, and takes them off the pages the new
  settings are not for. The programs of a style's fonts are not in the record,
  since the document has only what it drew of them: `RecordedStyle::with_fonts`
  makes the style of what the record has and the programs the caller gives.
  `remove(&mut editor)` takes them off, and leaves each page the content it had
  (*Taking a stamp off*, above) and the file nothing of what they were.

A token that stands for nothing, a size nothing can be set at, and what the
archival part of a document that claims to be PDF/A refuses are each a
`PaginationError`, and nothing is changed.

**Bates numbers.** Documents that are handed over together have a number on
every page that no other page of any of them has. `bates::BatesNumbering` has a
`BatesCounter` — what stands before the digits and after them, how many digits
there are at the least, and the number the next page gets — and the
`HeaderFooter` the number stands in, at its token `{bates}`: at the right side
of the foot of every page unless that is changed, and beside whatever other
texts are to stand there. `number(&mut editor, &style)` numbers one document
and leaves the counter at the number after its last, so documents numbered one
after another have numbers that run on. Its `BatesRange` is what there is to
say of the document: the numbers, the first and the last of them as they stand
on their pages, and the `Paginated` of the texts.

- **A page without room** for its number keeps it: no other page gets it, and
  `without_room` names the page that does not bear it.
- **What cannot be numbered** is left as it was, and so is the counter. Texts
  none of which has a `{bates}` are `PaginationError::NoNumber`.
- **They are told apart from headers and footers**, as which they are drawn,
  recorded, changed and taken off: `BatesNumbering::recorded(&editor)` finds
  the numbers and `HeaderFooter::recorded` does not, nor the other way about,
  so either goes without the other. In a document of PDF 2.0 the header or the
  footer that has the number is an artifact of `/Subtype` `/Bates`
  (ISO 32000-2, 14.8.2.2.2).
- **A document numbered twice** has both numbers, one over the other: the
  older ones are to be taken off first.

**Watermarks and backgrounds.** `watermark::Watermark` draws one thing on the
pages of a document: a text, shaped ([creation](creation.md)), an image, or a
page of another document or an SVG as vector content (`Artwork`).
`Watermark::new(date)` is one over all that a page draws, upright in its middle
and as large as it is by itself, and `Watermark::background(date)` one under
it, as large as covers the page. `add(&mut editor, source)` puts it on the
pages its `PageSet` has, and answers with those and with the characters of a
text no font of its style draws. A page that paints a ground of its own, as a
scanned one does, hides what is under it. A text in a font that is only named
(`TextFont::cjk`) is laid the same in a build that has no face for it, which draws
nothing of it: a reader that has the face does.

- **Where it stands** is said of the page as it is shown, whatever its
  `/Rotate`, crop box and `/UserUnit`: how large it is (`Scale::Times`, so many
  times as large as by itself, `Within`, as large as fits in a part of the page,
  or `Cover`), how far it is turned about its middle, `at` which part of the
  page's width and height, and how far from there in points. Its `opacity` is
  that of the whole of it: where it draws over itself it is no darker, since it
  is a transparency group (11.4).
- **What draws it.** `Carrier::Content` is the page's own content, in which it
  is an artifact (14.8.2.2.2): a pagination artifact of `/Subtype`
  `/Watermark`, or, where it covers the page under all that is drawn there, a
  background one. `Carrier::Annotation` is a watermark annotation
  (12.5.6.22), whose `/FixedPrint` has a printer put it on paper of another
  size at the same part of it, as far from there and as large.
- **When it is seen.** `Occasion::Viewed` is for a screen alone and
  `Occasion::Printed` for paper alone. In a page's content that is a layer
  whose usage says so, and an annotation's flags say it (Table 165), so
  `RenderOptions::usage` draws what the occasion shows
  ([rendering](rendering.md)). `Carrier::Content` may name the layer it is in,
  one for all the pages, which a reader can then hide, whatever the occasion.
- **It is written once.** What it shows is one form for all the pages, and
  pages that are shown alike share the form that puts it in its place, which
  has the record.
- **Found, changed and taken off** as headers and footers are:
  `Watermark::recorded(&editor)` has a `RecordedWatermark` for each time one
  was put on the document's pages, with its settings, what it shows and the
  pages that have it. `replace(&mut editor, &settings, source)` draws it anew,
  where it was in what its page draws unless it goes from over it to under it,
  or to an annotation; with `None` for the source it shows what it showed,
  which the document has, so that neither a font nor an image is given again.
  `remove(&mut editor)` takes it off, and its layer out of the document if
  nothing else is in it.
- **What the document claims of itself stays true.** In PDF/A-1 there is no
  transparency and no layer, and in no PDF/A without an output intent is there
  anything to see through (`WatermarkError::Refused`).
  `WatermarkError::Claim` names the standard and the clause that has no place
  for the watermark: an annotation in PDF/A-1 (ISO 19005-1, 6.5.2), one for a
  single occasion in its parts 2 to 4 (6.3.2), a layer for a single occasion in
  parts 2 and 3 (6.9), and an annotation in PDF/UA-1 (ISO 14289-1, 7.18.1).

A setting that is no number to draw with and a source that shows nothing are
each a `WatermarkError` too, and nothing is changed.

**Printer's marks.** A page for a press is printed on paper that is larger than it
and cut (14.11.2.1): its trim box is what is left, its bleed box how far what it
draws goes past that. `print_marks::PrintMarks` puts round the pages of a document
what the paper is cut and the plates are laid on each other by (14.11.3), each kind
on a switch of its own. `PrintMarks::new(tokens)` has all of them but the text;
`add(&mut editor)` puts them on the pages the tokens say.

- **Where they stand** is worked out from the page's boxes, on the page as it is
  shown and in points, whatever its `/Rotate` and `/UserUnit`. Every mark begins
  `offset` outside the bleed box, and so clear of what is printed there. A *crop
  mark* is a line in line with a side of the trim box, `length` long, two at each
  corner. A *bleed mark* is one of the bleed box, half as long, on a side that has
  a bleed. A *registration target*, a circle and a cross, stands in the middle of
  each side. The *colour bars* are squares `length` wide over the page, from its
  left side on, on both sides of the target there and then in rows above it. The
  *information*, a text with the tokens headers and footers have, hangs under the
  page from its left side, broken where it is longer than the page is wide. On a
  small page the targets and the squares are as much smaller as leaves them clear of
  the crop marks.
- **What a page does not state** it has as 14.11.2.1 says: the crop box for a trim
  box or a bleed box that is not there. It states both from then on. In a document
  that claims to be PDF/X a page with an art box and no trim box is marked round
  that, and none is added, since it may not have both.
- **The paper grows by what they need**: the media box and the crop box take every
  mark in, so that a page whose crop box shows no more than what is left of it shows
  its marks too. A page that has room keeps its boxes. Nothing it draws is moved, and
  what it draws outside the crop box it had is cut off, but for its bleed: it was not
  shown before, and the paper it stands on now is part of the print.
- **In which inks.** Lines, targets and the information are in `/All` (8.6.6.4), so
  that they are on every plate. The colour bars are in the inks that a print of the
  page has something in within its bleed, read off its plates
  ([rendering](rendering.md), "Separations"): a square of each, of what every two of
  cyan, magenta and yellow make and of what all three do, and of three quarters, a
  half and a quarter of each ink. A spot is in the space the page itself has it in. An
  ink that is only named, or is only outside the bleed, has none; text whose font this
  build has no face for has the ink it is set in.
- **What of the page they are.** `MarkCarrier::Annotations`, the default, has each
  mark a printer's mark annotation of its own (12.5.6.20), printed and read-only and
  nothing else, named by its kind in `/MN` and for a person in its form's
  `/MarkStyle`, a colour bar with its `/Colorants`. No rectangle of them reaches into
  the page. `MarkCarrier::Content` draws all of a page's in its content, as a page
  artifact (14.8.2.2.2), for whatever draws no annotations.
- **Once a page.** Pages that are alike share the forms of their marks. A page that is
  marked again has the new ones in the place of the old, and `print_marks::remove`
  takes them off the pages it is given; both find them by the record that headers have.
  The paper stays as large as it was made.
- **What the document claims of itself stays true.** In a document that claims to be
  PDF/A and has given ink no meaning, `/All` looks grey and colour bars are refused
  (`PrintMarksError::Refused`), as is a text its part has no place for.

A setting that is no number to draw with, a size nothing can be set at and a token
that stands for nothing are each a `PrintMarksError` too, and nothing is changed.
`Marked` says of each page where its boxes are now and where every mark is.

**Pages on pages.** `overlay::Overlay` lays pages of one document over all that
the pages of another draw, or under it: the paper a letter is printed on, a
stamp that came as a page, a grid to read a drawing against.
`lay(&mut editor, &source)` answers with the pages that have something laid on
them.

- **Which goes on which** is a `PageMap` of three lists of pages (*Naming
  pages*): the pages `from` one document go on the pages `to` which they are
  laid in the other, one on each, as the two lists have them, until either
  ends. With `repeat`, its pages are laid on what is left of `to`, one after
  another and from the first of them again. `PageMap::every(page)` has one page
  on all of them and `PageMap::cycling(pages)` a list again and again;
  `pairs(from, to)` says what a map comes to for documents of so many pages.
- **Where it stands** is said as it is of a watermark: a `Scale`, `at` which
  part of the page's width and height, and how far from there in points, all of
  the pages as they are shown, whatever their `/Rotate`, crop box and
  `/UserUnit`. `Overlay::over(map)` and `Overlay::under(map)` have it as large
  as fits, in the middle of the page.
- **In a layer**, where `layer` names one: one for all that is laid, shown until
  a reader hides it, which leaves each page as it was before. The layer says it is
  the pages' background, or their foreground (Table 102).
- **It is written once** on however many pages it is laid, and pages that are
  shown alike share the form that puts it in its place too. In a document that
  marks its content it is an artifact, which is no part of what the document
  says.
- **A document that claims to be PDF/A** refuses what one may not have
  (`OverlayError::Refused`, with each reason): a page with a font that is not
  embedded, say, and a layer in PDF/A-1. A list that names a page its document
  does not have and a setting that is no number to lay a page with are errors too,
  and nothing is changed.

**A page laid as a form is a picture of itself.** `Overlay`, and
`DocumentBuilder::add_placed_page`, draw a page of another document as it is
shown: cut at its crop box, turned by its `/Rotate`, as large as its
`/UserUnit` makes it, and with its annotations over it as they look, each in the
blend mode its `/BM` names and in the layer it is in. A link in it goes nowhere and a field in it takes no value,
since an annotation is an object of the page it stands on, and what was the
page's structure, labels, outline and destinations stays behind.
`import_page_as_form` and `import_pages_as_forms` draw what the page's content
draws alone, in the page's own space, for a caller that places it itself
(`DocumentEditor::import_shown_pages` is what the others are made with).

**Imposition.** `tinker_pdf::impose` puts the pages of a document on the sides of
sheets of paper: several to a side, in the order a folded booklet has them, or
cut into pieces that make up the page again. A layout works out what stands
where. Its `sheets(&document, &pages)` answers with a `Sheet` for each side: how
large the paper is, the pages on it, each a `PlacedPage` of its place in the
document and the matrix that takes it to its place, from the page as it is shown
and in points, with the part of the sheet it is seen in where that is not all of
it, and what is drawn over them, each a `Mark`.

- **`Grid`** has so many places side by side and one above the other.
  `Grid::n_up(count, paper)` puts that many pages on each side of the paper as
  large as fits: as many side by side as one above the other, or as nearly as many
  as `count` divides into, whichever way round that and the paper leave them the
  most room, so that two pages that stand are side by side on paper that lies and
  two that lie are one above the other on paper that stands. `Grid::of(columns,
  rows)` has them as large as they are, on paper as large as they make it. The
  fields say the rest: an `Order` by rows or by columns, from the left or from the
  right, the margins, the gaps, the `Scale` of a page in its place, where in it it
  stands, and how wide the line around each page is. What of a page is beyond its
  place is cut off there.
- **`Booklet`** has two pages on each side of sheets that are printed on both,
  laid one on the other and folded once down the middle (`Booklet::on(paper)`).
  Its pages are the document's in their order, with blank ones after the last
  until there are four for each sheet. The sheets follow one another from the
  outermost to the innermost, the front of each before its back, and are turned at
  their short edge to print the back. `sides(count)` says which two pages of so
  many each side has, and `right_to_left` makes it a booklet that opens the other
  way.
- **`Tiles`** cuts each page into pieces that are all as wide and as high as one
  another (`Tiles::of(columns, rows)`), which is what a `Grid` puts together taken
  apart again.
- **`Poster`** has pages larger than the paper they are printed on
  (`Poster::of(size, paper)`): so many times as large as they are, as large as fits
  on paper of a size, or as large as fits on so many sheets (`PosterSize`). Each
  sheet shows a strip of what its neighbour shows too, `overlap`, by which they are
  put together, and the paper is turned where a page takes fewer sheets so. In the
  margins there are `marks`: crop marks at the corners of what a sheet shows, and
  registration marks in the middle of each strip two sheets have in common, at both
  of its ends. They are drawn in `/All` (8.6.6.4), which is on every plate, and
  what a sheet shows is its trim box (14.11.2.1).

`impose(&document, &sheets)` draws sheets, a layout's or a caller's own, as the
pages of a new document, and answers with the editor of it. A page stands on one
as a picture of itself, as one does that is laid on another page, and what it
draws is written once, on however many sheets it stands. A line around a page is
drawn over it. The new document has the title, the author, the subject and the
keywords of the old one, its language and its output intents, which say what its
colours are; the outline, the labels, the structure and the form of the old one
were of pages it does not have. The pages of an encrypted document are the new
one's in the clear, and a save asks for that as it does of any document that was
encrypted (`SaveRefusal::WouldDecrypt`).

**Splitting a document.** `tinker_pdf::split` parts a document into pieces. Each
way of doing it answers with a `Split`: the pieces, each a `Piece` of the places
of its pages and a name for its file, and a `SplitWarning` for what came out
otherwise than was asked. Nothing is changed or written by that:
`Piece::editor(&document)` is the document a piece makes, and
`Piece::save(&document, &options)` writes it.

- **By a count of pages**, `by_count`: so many pages to a piece, the last of what
  is left, each named by the numbers of its first page and its last, `0001-0010`.
- **By the outline**, `by_outline`: a piece for each item at the top of it, from
  the page the item goes to up to the page before the next item's, and one of the
  pages before the first item's. A page belongs to the item that begins on it, and
  to each of them where several do; a heading that goes nowhere itself begins with
  the first item under it that does; and an item that goes to no page begins no
  piece (`SplitWarning::ItemWithoutPage`). A piece is named by the title of its
  item, made safe as the name of a file on Windows, macOS and Linux: what one of
  them gives a meaning is `_`, what is not seen is left out, a name kept for a
  device has a `_` before it, and it is cut between letters after 120 bytes. A
  name that comes again has a number behind it, `Notes (2)`, and so has one that a
  file system would take for another, which may pass over capitals and accents. An
  item without a title is named by its number.
- **By size**, `by_size`: every piece of as many pages as keep what is written
  within a number of bytes, named as by a count. How large a piece is, is how
  large `Piece::save` writes it with the same options, so each is written to be
  measured, about twice where the pages are much alike. A page that is larger by
  itself is a piece by itself (`SplitWarning::PageOverLimit`).
- **At blank pages**, `by_blank_pages`, such as are laid between the papers of a
  stack that is scanned: a piece is the pages between two of them, and they are in
  none. Blank is a page on which nothing is drawn (`Page::analysis`,
  [rendering](rendering.md)), on a layer that is not shown either, that has no
  text to read, seen or not, and no annotation. A page painted white is not
  blank, and nor is a picture of blank paper, nor a page of letters that no face
  is found for, whether or not anything says what they are.

**A piece has what belongs to its pages and names no other.** What the document
says of pages the piece does not have is taken out of it, as every save after a
page operation leaves it out, each kind so that what is left is whole:

| What | What stays of it |
| --- | --- |
| Items of the outline | those that go to a page of the piece, or to none; what is under an item that goes takes its place, and a heading goes with the last item under it |
| Named destinations | those on a page of the piece, in either table |
| Links, and the actions of a document, a page, an annotation and an item | a link that would have nowhere to go is not there; an action that would is not either, and what follows it in its chain takes its place |
| Form fields | the widgets on a page of the piece; a field with none is gone, and the form with its last field. An XFA form, which says every field over again, goes as soon as one does |
| Articles | the beads on a page of the piece, one after another; an article goes with its last |
| Structure elements | those with content on a page of the piece, with that content, and those that never had any; the rest are out of the tree and of the parent and ID trees, and no cell of a table names one as its header |
| Document parts | those with a page of the piece, from its first to its last of them |
| Page labels | each page's own, in a piece; a save after `keep_pages` leaves them with the places they are for |

The title and the metadata, the files, the layers and the viewer preferences are
the document's, and in every piece. So no page of the document but a piece's own
is reached in it, and `Piece::save`, which always writes the whole document anew
without what is not reached, whatever `WriteOptions` say of either, writes none.
A piece can be made of any pages, in any order, by a `Piece` of a caller's own.

What a page left says of itself stands as it was, a heading's level among it. Where
the heading over it went with its page, the headings left begin at the second level,
or leave one out, and `validate_pdfua` says so of a document that claims PDF/UA-1
(`HeadingLevelSkipped`, ISO 14289-1, 7.4.2). Every other rule it checks, a tagged
document that kept it keeps, as a piece and with its pages taken out
(`a_tagged_split_passes_what_it_passed`). A table cut below its row of headers has
cells without one.

**Cleaning.** `clean::apply(&mut editor, &CleanOptions::default())` cleans the content
of a document, and `clean::page` that of one page. Nothing is drawn or read otherwise
after it: every determinism fixture renders the same bytes and gives the same text
(`a_cleaned_page_renders_identically`), and a document cleaned once is clean, so
cleaning it again writes nothing. `CleanOptions` says what is done, all of it by
default and nothing under `CleanOptions::NONE`:

- **`normalise`** writes every operator on a line of its own after its operands, a
  number in its shortest form, a name and a string escaped where they have to be
  ([content and text](content-and-text.md), "Writing tokens back"). Comments go, and
  operands no operator takes at a stream's end. Two things keep the bytes they are
  written in: an inline image, from its `BI` through its `EI`, which is found by those
  two and its `ID` among its bytes and not by its tokens, and an operator with more
  operands than the interpreter keeps (`MAX_OPERANDS`), since another reader may read
  the others.
- **`balance`** gives every `q` its `Q` (8.4.2). A `Q` that restores nothing goes,
  which the interpreter passes over; what is still saved where the content ends is
  restored there. On a page's own content the `n` and the `ET` that end an open path
  and an open text object go before the `Q`s, and the `EI` an inline image lacks. A
  stream the content draws gets its `Q`s alone: what else it leaves open it leaves so
  to whatever draws it (`q_and_q_balance_by_count`). Content that ends inside an
  inline image's dictionary ends as it did, since nothing after it would be read.
- **`colours`** takes out what sets a colour that nothing is painted in (8.6.8): the
  setting another follows first, or the `Q` that restores the colour, or the content's
  end, and a setting that is in force already. What a setting means is never looked
  up: two are the same where the same operators make them, with nothing between that
  could change what those mean (a `gs`, an `ri`, an operator that is not read), and
  `sc` never ends the setting before it, since one that does not resolve leaves that
  in force. The first setting of a page stays, though it be the black a page begins
  in, which a default colour space can paint otherwise (8.6.5.6); and so does the
  first of a form, which begins in the colour it is drawn under.
- **`isolate`** has a page's own content leave nothing to what is put after it. Where
  an operator outside every `q` leaves something set, by the list a stamp goes by, the
  whole of the content goes in a `q` and a `Q`; and what it leaves open is closed, the
  marked-content sequences among it. A stamp over a page cleaned so needs no bracket
  of its own, and content appended to it starts from the state a page begins in. The
  sequences there are stay, each with its tag and its properties, so the structure
  tree reads as it did (`leaks_and_redundant_colours_go_and_marked_content_stays`).
  It balances the content too. Content that saves as deep as the interpreter follows
  is not wrapped, since one `q` more would have it let go of the deepest.

**Which streams are cleaned**: the content of every page, and every content stream the
pages' resources name at any remove, drawn or not — forms, soft masks' groups, tiling
patterns' cells, Type 3 fonts' procedures — and every appearance of their annotations
(`every_stream_a_page_names_is_cleaned`). Each of those is cleaned once and written
where it is, since it draws the same for whatever draws it; an image is no content,
whatever names it. A stream that several pages draw is written where it is too, and
copied only where it comes to something else for one of them, as where an operator is
written across it and the stream after it
(`a_stream_pages_share_is_written_once_where_it_comes_to_the_same`). What `CleanReport`
says is `written`, the objects that changed; how many operators were added and taken
out, each page's content counted as the page draws it; and `left`, the pages and
streams that stay as they were because they would be more than 64 MiB longer
(`a_stream_too_long_to_write_plainly_is_left`) or changed in more places than they may
be, or come after as much as is written in all
(`what_is_past_what_a_run_may_write_is_left`). A save that writes content in fewer
bytes reaches the same streams ([writing](writing.md), "Content in fewer bytes").

**Text to outlines.** `outline_text::apply(&mut editor, &OutlineOptions::default())`
draws the text of a document as the outlines of its glyphs, and `outline_text::page`
that of one page. Each glyph is painted as the path of its outline where the text has
it (9.4.4), filled, stroked or both as its rendering mode says (9.3.6) in the state in
force there, and invisible text goes. The glyphs of the clipping modes are one path
besides, which clips what comes after their text object where its `ET` stood
(`clipping_text_becomes_a_clip_path`). What is left holds no text and names no font
(`converted_pages_render_alike_and_hold_no_text`): the resource dictionaries of what
was converted name none any more, nor does a graphics state in one, so a save under
`garbage_collect` writes none. The form fields' own `/DR` keeps its fonts, for a viewer
that makes an appearance anew writes text (`a_form_keeps_the_fonts_of_its_fields`).

- **What is reached** is everything a page draws, in the state it is drawn in. A form
  and the group of a soft mask take the font, the size and the rendering mode of what
  draws them (8.10.1): one that is drawn in several states is converted in each, its
  object holding the first thing it comes to and a copy each other
  (`a_form_is_converted_in_each_state_it_is_drawn_in`,
  `a_form_that_draws_itself_is_drawn_once`). A tiling pattern's cell and every state and
  look of an annotation's appearance are drawn the same everywhere and converted once,
  and so is a form that is named and drawn nowhere; a hidden layer is converted as a
  shown one (`everything_a_page_draws_is_converted`). An appearance that brings no
  resources has the page's (12.5.5, 7.8.3), and is converted once for each meaning that
  its names have in those (`an_appearance_is_converted_in_the_fonts_of_its_page`). `page`
  copies what other pages draw too, of its content and of the forms and masks in it, and
  such an appearance, so that they stay as they were (`a_page_is_converted_by_itself`); a
  cell, or an appearance that brings its resources, it rewrites where it is.
- **The outline** is that of the font's program, and where the document embeds none
  that of the face that stands in for it: one the options' `fonts` give, as they would
  a document opened with them (`text_is_drawn_in_the_face_that_stands_in_for_its_font`),
  or a bundled one in a build that has them. Quadratic curves are written as the
  cubics they are. What is filled is written in the units of its em, whole numbers
  under a `cm` of its own; what is stroked in the space the text is shown in, which
  its pen is as wide as.
- **A glyph of a Type 3 font** is what its procedure draws (9.6.5), where it stands:
  the procedure's operators between a `q` and a `Q`, under a `cm` of the matrices of its
  font and its text, in every rendering mode, for none has an effect on it (9.3.6,
  `type_3_glyphs_flatten`). They are written out where they are no more than 4 096 bytes
  that paint, clip, place an image written among them and set device colours, as the
  glyph of a bitmap font does; any others are a form, one for all that show the glyph,
  with the resources of its font in an object that all its forms share
  (`a_procedure_is_written_out_or_a_form`). `d0` and `d1` go, and what says a colour
  after a `d1` goes with it: the shape has the colour of its text there, and no other
  (8.6.8). What the procedure shows as text is converted with it, and what it draws is
  converted for it, as for a form, and left as it was for a glyph that stays text
  (`what_stays_of_a_type_3_font_draws_what_it_drew`).
- **What claims the text stays**: marked-content sequences with their `/MCID`s,
  `/ActualText` and `/Alt`, and the structure tree. They stand for the paths now.
  `Page::text` reads nothing, and the structured reading the text they state
  (`invisible_text_is_dropped`).
- **Text that cannot be drawn so stays text**, and `OutlineReport::left` says where and
  why. A run with a glyph that has no outline (`NoOutline`), because no face is found
  for its font, the face draws the glyph as a bitmap or its Type 3 font has a procedure
  for it that does not decode or no matrix to place that by, stays by itself where it
  was, the rest of its text object
  converted (`text_without_an_outline_stays_where_it_was`); where the run clips, its
  whole text object stays, for its glyphs clip together. So does one whose clipping
  glyphs are shown at another flatness (10.7.2) than its `ET` finds in force (`Clips`,
  `a_text_object_clips_from_its_end_on`), and one that is painted as one and cannot be
  as paths (`Overlaps`): translucent, blended or masked glyphs do not show one another
  through (9.3.8), so those that overlap are written as one path, which covers what
  they cover where they go round alike, and where they do not, or a stroke or something
  else than text is painted among them, the object stays
  (`a_text_object_is_painted_as_one`), as it does where a glyph of a Type 3 font
  overlaps another or is painted in more than one paint
  (`a_text_object_of_procedures_is_painted_as_one`). Text shown inside a path under construction,
  or while a clip waits for one to be painted, which the procedure of a glyph that stays may
  leave so (8.5.4, `what_a_procedure_leaves_goes_on_after_it`),
  stays (`InPath`), and a page of which something that stays goes on from where text
  ended, a path begun at the current point or text shown outside every text object,
  stays whole (`Follows`, `text_that_something_goes_on_from_stays`). So does one that
  draws something that draws itself, which is drawn once (8.10), and keeps text: where
  another stream is drawn for it, the procedure of a glyph that stays would draw the
  first once more (`DrawsItself`, `what_draws_itself_through_a_glyph_is_drawn_once`).
  A page or a stream that would come out longer than it may be stays as it was with what
  it draws (`TooLarge`), 64 MiB longer for one stream and
  `content_filter::MAX_DRAWN_BYTES` for all that are written together
  (`a_stream_that_changes_in_part_counts_whole`). So does one of more than a million
  text operators (`a_stream_of_more_text_operators_than_are_held_stays`), and a text
  object that would need a path of more segments than
  the interpreter reads of one or shows more than a million glyphs together; and what
  does not decode is said not to have been read (`Unread`). What stays draws a copy as it
  was of what has come to something else for others
  (`a_page_past_what_may_be_written_draws_its_forms_as_they_were`); where those would be
  more than all the rest may be, the conversion is refused and nothing is changed
  (`a_page_that_cannot_stay_is_an_error`).

**A conversion renders the same** as far as text and a path do. What is stroked, or
filled with a pattern, what clips and what a Type 3 font's procedures draw is drawn as
a path either way. A glyph filled in
one colour is drawn from a mask that stands on sixteenths of a pixel, of an em square
on steps of a 256th ([rendering](rendering.md)), where a path stands where it is: the
two are the same bytes where the text falls on those steps, and less than a twentieth
of a pixel apart elsewhere. The thinnest stroke drawn is 0.6 pixels wide on text and
0.8 on a path; and hinting, stem darkening, stripes and the render options that treat
text apart reach text alone.

**Recolouring.** `recolour::apply(&mut editor, &RecolourOptions::to(DeviceSpace::Gray))`
states the colours of a document in one device space (8.6.4): `Gray`, `Rgb` or `Cmyk`. A
colour becomes the one that is drawn as it is, and in grey the one that is as light, three
tenths of the red it is drawn in, 59 hundredths of the green and eleven of the blue
(10.4.2.2), to the level nearest to that. So a page of opaque paint comes to its own
render, converted pixel by pixel (`operators_convert_by_the_device_formulas`,
`any_page_is_converted`). Each colour is written by the operator of the space, in the
fewest decimals that are drawn alike, and as ink with the most black there is in it
(10.4.2.4, `a_colour_is_stated_in_few_decimals`). One that a stream sets again before
anything can be drawn in it goes, and one that is in force already is not set again
(`a_colour_in_force_is_stated_once`): a second recolouring converts nothing. A pattern
that is named by itself, to paint in the colour in force, stays as it is written, and an
operator short of its operands, which sets none, goes (`what_states_no_colour_leaves_it`).

- **Which colours are converted**: those of another device space, by their components, and
  those of any other space, calibrated, indexed, of a profile or of `/Lab`, by the light
  they are drawn in. One that has the components of the space asked for stays as it is
  stated, in its space: a calibrated grey in a document that goes to grey, and light by a
  profile in one that goes to light (`a_calibrated_colour_is_what_it_is_drawn_in`). So does
  how much there is of a colorant, and an index among such. The colour that an uncoloured
  pattern paints in is converted with the space it is of (8.7.3.3).
- **Of a colorant**, of a `/Separation` space or a `/DeviceN` one, it is what stands for it
  where there is no plate of its own: the alternate space is the one asked for, and the tint
  transform gives what its colours come to there (8.6.6.4, 8.6.6.5), by the means that the
  function of a shading does. Its name is what it was, and so is its plate
  (`a_colorant_stays_on_its_plate`). That is so wherever a space leads to one: of what is
  painted, of an image, of a shading, beneath the colours of an `/Indexed` space or a
  pattern (`what_stands_for_a_colorant_is_converted_wherever_it_is_named`), and where a
  `/DeviceN` says what each of its colorants is by itself
  (`what_a_colorant_is_by_itself_is_converted`); and once for each rendering intent that has
  it look otherwise (`what_stands_for_a_colorant_is_converted_for_each_intent`).
- **Of an image** it is the light its samples are drawn in, by the same rules, so a page
  that draws each sample on a pixel comes to its own render converted
  (`images_convert_by_the_device_formulas`). One of a single component and no more than
  eight bits, a grey or an index (8.6.6.3), keeps its samples as they are coded, and they
  choose among colours of the space asked for. Any other has its samples written anew,
  compressed by Flate, of eight bits each or, where they have more, of sixteen
  (`deep_images_are_converted_at_sixteen_bits`), which takes more room than a photograph's
  JPEG did. Drawn smaller than it is, it mixes samples that are converted, and not the
  light it mixed before.
- **Of a shading** it is the light its colours are drawn in, by the same rules, and that of
  its `/Background` with it, whatever paints it: `sh`, or a pattern that fills or strokes
  (`a_shading_is_converted_wherever_it_is_painted`, `a_shading_is_whole_in_its_space`). The
  function that gives those colours becomes one that gives what they come to, and is exact
  wherever a function can say that (`shadings_convert`,
  `shadings_of_every_function_convert`): a ramp, or ramps one after another, go by their
  converted ends where the way between those is straight (7.10.3, 7.10.4), and everything
  else in a device space, a calibrated one or one of L\*a\*b\* by a calculator that does what
  the function does and then converts (7.10.5). What is of a profile, and what a table
  gives, no function says: a ramp goes by its ends still where that is within half a level
  of 255, and the rest by samples of sixteen bits, as many as it takes for what lies between
  two of them to be so near, among which a table keeps its own.
- **Of a mesh** the colours at its vertices are converted, at sixteen bits, and its geometry
  is kept to the bit. Where what goes evenly between two of them is off by more than half a
  level in the space asked for, the triangle or the patch is divided until it is not, and
  the mesh is written as one of type 4 or of type 7 (`meshes_convert`); a patch is drawn as
  flat pieces, which are others in one that was divided, by a level or two. A mesh whose
  vertices choose among the colours of a function or a palette keeps its data to the byte,
  and that is converted (`a_mesh_keeps_its_data_where_another_says_its_colours`).
- **Of a JPEG 2000 file** whose image names no space the colours are those that the file
  states (7.4.9), and one that states a luminance and two differences is written anew even
  in the space they give (`a_jpeg_2000_file_is_converted_from_its_own_colours`).
- **What masks an image** masks what it comes to
  (`what_masks_an_image_masks_what_it_comes_to`): a colour key over samples that are written
  anew, a codec's among them, becomes a stencil, what a JPEG 2000 codestream says of its
  opacity a soft mask, and a
  soft mask with a `/Matte` a copy without it, since no sample is blended with that any more
  (11.6.5.3).
- **What is reached** is everything a page draws. A form and the group of a soft mask take
  the colours of what draws them, and a form is copied where it comes to two things; a
  cell, an appearance, and a form that is drawn nowhere are converted once. The procedures
  of a Type 3 font (9.6.5) are converted once too, in place, and copied for a font whose
  resources have the same names stand for other spaces; what states a colour after a `d1`
  goes, for it does nothing there (8.6.8,
  `the_procedures_of_fonts_are_converted_for_each`). An image is converted in place, and
  copied where it is drawn in two default spaces or two rendering intents, or is the mask
  of another beside, which stays (`an_image_is_converted_for_each_way_it_is_drawn`); one
  written into the content is converted there (8.9.7,
  `inline_images_are_converted_where_they_are`); and so are those that nothing draws, and
  the thumbnail of a page unless the document goes to ink, which that cannot be of (12.3.4,
  `what_is_drawn_nowhere_is_converted`). A shading is converted in place too, with each
  pattern that paints it, and copied where it is painted in two default spaces or two
  intents: that in force at the paint, and not where the pattern was set
  (`a_shading_is_converted_for_each_way_it_is_painted`). A cell or a font that brings no
  resources is converted in those of what names it, and an appearance in those of its page,
  once for each meaning that its names have in them
  (`what_brings_no_resources_is_converted_for_each_meaning_of_its_names`,
  `an_appearance_that_brings_no_resources_is_converted_in_those_of_its_page`), and
  is given what it names of them where it is to name something new
  (`what_brings_no_resources_is_converted_in_those_around_it`).
- **Default spaces** (8.6.5.6): what is converted is of the device space itself, so what
  the resources have that space be goes from them, and what was painted in that names it
  (`a_default_space_is_named_by_what_was_painted_in_it`). What they have the other two be
  stays, and is the space their colours are converted from.
- **Of an annotation and a field** the colours are converted that say how an appearance is
  still to be made: an annotation's `/C` and `/IC`, the `/BC` and `/BG` of a widget's
  `/MK`, and the operators of a `/DA`, wherever each is written
  (`annotations_state_their_colours_in_the_space`). The `/IC` of a redaction is of
  DeviceRGB always (Table 192): it goes to a grey of three equal components, and is light
  still in a document that goes to ink.
- **The output intents**, the document's and those of its pages, which say for what device
  the colours that it had were made (14.11.5), stay unless
  `RecolourOptions::remove_output_intents` has them go
  (`output_intents_go_where_they_are_to`). Nothing else that a document says of itself
  changes, so one that claims to be of PDF/A or PDF/X claims it still, whether or not its
  colours are of what its intent describes.
- **What stays**: the space that a transparency group blends in (11.6.6) and the backdrop
  of a mask, so that what is translucent comes out as it did; transfer functions, halftones
  and overprint; and what is no paint, the style of rich text, the colour of an outline's
  item and those of a structure element's layout.
- **What is off is said**: `RecolourReport::deviation` is how far a colour of any shading or
  colorant is at most from what it was in the space asked for, in levels of 255, none where
  all of them are exact, and never more than one.
- **What is left is said**, by its object and why, in `RecolourReport::left`: a part of a
  page, a stream or an image that does not decode, and a shading or a colorant that has no
  function which gives its colours (`Unread`, `what_is_not_read_is_said_to_stay`); one that
  would come out longer than it may be, holds more than 2²⁸ samples, or is a shading or a
  colorant that no table of some half a million comes within a level of (`TooLarge`,
  `a_shading_that_stays_is_said_to`, `what_stands_for_too_many_colorants_stays`); and
  an image with a mask that no other could have (`Masked`,
  `an_image_that_stays_is_said_to`): an opacity that a JPEG 2000 codestream says is its own,
  beside an `/SMask` or of an inline image.

**Paragraphs** ([design](../design/text-editing.md)). `PageObjects::paragraphs()` has
the text of a page as paragraphs, each of what one stream draws. First come those of the
structure tree, in its order, one for what each element with text of its own claims
(`a_tagged_paragraph_is_read_with_its_lines`); then the text no such element claims,
which on an untagged page is all of it, as its lines show it
(`an_untagged_paragraph_is_grouped`, `a_tagged_page_has_the_rest_of_its_text`). A
`Paragraph` has:

- its **element**, where one claims it, by its object, its type as the file has it and
  the standard type that stands for. A `P`, a heading, the label and the body of a
  list's item and a table's cell hold text, and so does an element of a type nothing
  says anything of. A span, a link and what else stands in a line of one is part of it,
  and a note, a figure and a paragraph inside one are not
  (`what_is_in_a_line_is_of_the_paragraph`, `text_is_held_by_what_has_its_lines`);
- its **lines**, from the top down, or from the right where text goes down columns, by
  where their glyphs stand, whatever order and however many pieces they are drawn in
  (`lines_are_read_where_they_stand`). Text that goes on at the head of the next column,
  or turned, is another paragraph of the same element (`a_box_is_a_paragraph`);
- the **runs** that show each line, in the order they read: the object, which of its
  glyphs, what those read as, their font and its size, the `/MCID` they are claimed by,
  and the sequence that states what they read as where one does;
- its **text**, in logical order (`a_line_reads_the_way_its_script_does`), each line
  joined to the next by what the break between them stood for: a space; nothing where
  either has one, after a dash, and in a script that sets none between words; and where a
  hyphen parts a word a soft hyphen, U+00AD, in its place
  (`lines_join_as_their_break_says`, `a_break_stands_for_what_its_script_sets`). A line is
  read the way its paragraph goes, one that begins and ends in words of the other
  direction as well (`a_line_is_read_as_its_paragraph_goes`,
  `untagged_lines_are_read_as_their_column_goes`): the way the structure says by a
  `/WritingMode` (`a_paragraph_goes_the_way_its_element_says`), or else the way its lines
  do, the side they are flush with telling where some go one way and some the other. A
  comma, a bracket or a hyphen is read with the word it is of
  (`a_mark_is_read_with_its_word`). Glyphs in a sequence that states a text (14.9.4) read
  each as what it shows of that (`a_stated_line_is_read_glyph_by_glyph`), or together as
  that where they say something else themselves
  (`a_stated_text_is_read_in_place_of_the_glyphs`);
- its **setting**: the box its lines stand in, the step from one baseline to the next,
  the space between two words of a line that nothing stretches, and its alignment, left,
  right, centred or justified (`box_and_alignment_are_read`). An indent is no edge, a
  line that fills the box by itself does not make a paragraph a justified one, since its
  spaces tell, and a line of one that ended by itself does not make it another
  (`an_alignment_is_told_by_edges_and_spaces`). The sides are those of the text, so a box
  is turned as its lines are, `Left` is the top of a column, and what reads from the right
  is measured from there (`a_box_is_where_the_page_shows_it`,
  `an_alignment_is_of_its_script`).

What a form draws is claimed by the sequence the form stands in, or by one of its own:
by the stream the `/MCR` names, or where it names none by the only one with a sequence of
that number, which is how `Document::structure` joins it to the page's text
(`what_a_form_draws_is_claimed_where_it_is_drawn`). The tree is read once a `Reader`,
whatever number of its pages are asked, and the paragraphs of a page once.

Text no element claims is one paragraph where it is of one block of the region
segmentation ([content-and-text](content-and-text.md)) and of one column of it. The
labels of a list that stand apart from its items, the cells of a table and the parts of
a line set side by side are paragraphs of their own
(`a_line_is_cut_where_a_column_goes_down`), and words that a line filled to its box or a
font with wide spaces sets apart are not (`a_wide_space_of_a_font_cuts_no_line`).
Another paragraph begins after a wider step down, after a line that had room for the
word that begins the next, with the next item of a list, and at an indent
(`a_list_is_divided_into_its_items`, `an_indent_is_told_by_the_line_after_it`),
whichever side the lines are held to and whichever way they run
(`an_untagged_paragraph_is_of_any_setting`, `an_untagged_paragraph_is_of_its_script`),
and in each drawing of a form (`a_form_has_paragraphs_of_its_own`). Two that nothing of
this parts, the last line of the first being full, read as one. They come in the order
the segmentation reads them, what an artifact draws among them. What a layer that is off
hides is read as extraction reads it, tagged or not, and is a paragraph apart from the
text that is seen (`what_a_layer_hides_is_a_paragraph_of_its_own`).

`PageObjects::shaped(paragraph, text, faces)` says what the fonts of a paragraph would
show another text by in its place, and what they lack for it
(`new_text_is_shaped_with_the_subset`). The two texts are compared word by word. A word
the paragraph has already keeps the glyphs it is shown by; another is set in the runs of
what it takes the place of, each of its characters as the one it stands for
(`a_word_is_of_the_runs_of_the_one_before_it`), and is shaped: by the program its font
embeds, or by the one of `faces` that program was cut from. So letters join, conjuncts
form, and a ligature is one glyph where the program has that glyph and its letters where
it has those (`a_ligature_is_not_asked_of_a_program_without_it`). That a program was cut
from a face is held glyph by glyph (`every_kind_of_program_says_which_glyph_it_is`), and
a program is asked by itself only where the codes of the font agree with it on which
glyph is whose (`a_program_is_believed_where_its_codes_say_the_same`). What no program
says is shown by the codes that stand for it, those the text around it is shown by first
(`a_new_character_is_shown_as_the_text_around_it_shows_it`), which is all there is for a
font that embeds none. What the font of its run lacks a character has from another font
of the paragraph that is as heavy and as slanted, where one shows it
(`a_character_is_of_the_font_that_has_it`). Each glyph has its run, its number in the
program and its code, where it has one (`a_glyph_of_no_code_is_told`); the characters
nothing shows are listed once each, and white space is never one
(`white_space_is_never_missing`). Nothing is changed by it.

`edit_paragraphs(editor, page, edits, faces)` has paragraphs of a page say other texts,
each by a `ParagraphEdit`: which paragraph, by its place among the page's or by a text
it holds, and all that it is to say (`every_path_is_reached_by_place_and_by_text`). The
text is laid out where the old one stood (`a_reflowed_paragraph_stays_in_its_box`,
`any_change_reads_back`):

- **what stays the same stays as it is.** A word the paragraph had keeps the glyphs it
  was shown by and what stands between them, and a run no word of which changes or moves
  is not written (`what_stays_the_same_is_shown_as_it_was`). A word that changed is set
  anew, each of its characters with the font, the size, the colour and the spacing of
  the one it stands for (`new_text_is_set_as_what_it_stands_for`). What that font does
  not show another one of the paragraph that is as heavy and as slanted does, as large
  and in the same colour (`a_word_is_shown_in_another_font_of_its_paragraph`,
  `another_font_shows_a_word_as_large_as_its_own`,
  `a_word_of_another_script_is_in_the_font_there_is_for_it`), by a code that is said to
  stand for it (`a_font_of_symbols_is_asked_for_no_letter`), then the faces that show a
  placeholder's value, and any other font of the paragraph before a font of names does
  (`a_font_of_another_weight_is_asked_after_every_face`);
- **only the lines a change reaches are broken again**: from the one before the first
  word changed, which may have room for more, up to where a line begins with a word that
  began one and all after it is the same. The lines from there on stay, or move whole by
  as many lines as there are more or fewer
  (`what_follows_a_change_stands_where_it_can`). A line holds the words that fit the box
  from where it begins, parted where UAX #14 lets a line end, and one that fits no line
  stands on one by itself;
- **a line stands where one of the paragraph did**: on the baseline of the one of its
  number, and past the last a leading below the one before it. It begins where the
  paragraph's lines begin, ends where they end or has its middle where theirs is, as the
  paragraph is aligned. The indent of the first line stays, and so does a place of its
  own a later one has;
- **a line of a justified paragraph fills the box** (`justified_lines_fill_the_box`): by
  the spaces between its words, each widened alike, and by what stands between its
  ideographs, which have none (`ideographs_are_spread_to_fill_a_line`). It ends where it
  did as long as its spaces are then as others of the paragraph's are, so what follows it
  is not written (`a_filled_line_ends_where_it_did_if_it_can`), and its spaces are drawn in
  as far as those of a line that is, and no further
  (`a_filled_line_is_as_tight_as_others_are`). The last line, and one that ends by itself,
  has the spaces it has by itself where the paragraph's had
  (`a_line_that_ends_by_itself_is_not_filled`). What stands before a tab stays
  (`a_line_is_filled_from_its_tab_on`);
- **a line that ended by itself ends there still**, as the lines of an address do, which
  had room for what comes next; and so does one at each line feed of the new text
  (`a_line_that_ends_by_itself_does_so_still`);
- **a line is drawn as the bidi algorithm has it in its paragraph** (UAX #9): a number
  and a word of the other direction keep their own order inside it, and Arabic letters
  are joined (`joined_letters_are_laid_out_from_the_right`). A word that stays is drawn
  the other way about where what stands beside it, on another line as well, has it so
  (`a_line_stands_by_the_levels_of_its_paragraph`), and a line feed, or a line that
  ended by itself, parts two paragraphs
  (`a_line_that_ends_by_itself_is_the_last_of_its_paragraph`). The text goes the way the
  paragraph did, or its element says it does. One that has less than half of the letters
  left that went that way is another text, and goes as its own do, and one that holds
  nothing that is drawn from the right goes from the left
  (`a_new_text_goes_its_own_way`). Its lines are flush with the side they were, and a
  justified one is filled from either (`lines_are_filled_from_the_right`);
- **a column is laid out as a line is** (`vertical_paragraphs_edit`,
  `any_change_of_a_column_reads_back`): from its top down, the next one to its left,
  broken where text of its script is, and filled by what stands between its characters
  where the paragraph's are (`a_filled_column_stays_filled`). A character that goes over
  a box is drawn after that there as well
  (`a_character_goes_over_the_box_it_goes_onto_in_a_column`);
- **a word is parted at a soft hyphen, U+00AD**, where a line ends in it and nowhere
  else. The hyphen that is shown there, by another font of the paragraph where the
  word's has none (`a_hyphen_is_shown_in_another_font`), is in a sequence that states
  it, so the text reads back with it, and one that was shown for that alone is taken off
  where no line ends in it any more (`a_word_is_parted_where_a_line_ends_in_it`);
- **what stands apart stays apart**: a bullet that has no text and what comes after it,
  a value after its label and a wide space (`a_bullet_and_a_tab_stay_where_they_are`),
  and the words of a font that has no space (`words_that_stand_apart_go_on_to`);
- **its structure stays.** Each word is shown in the place in the stream of the run it
  stands for, and so in that run's marked content: the element that claimed the
  paragraph claims the new text, and what another does reads as it did
  (`an_edited_paragraph_keeps_its_structure`);
- **no word is hidden by what is painted there.** One that goes onto a box behind the
  text, as a marked word has, is drawn after that
  (`a_word_goes_over_the_box_it_goes_onto`, `any_change_is_seen_over_what_is_painted`):
  by another run where its own is drawn before it, one of the same marked content or of
  the same element, in the word's own font and colour. What follows the word is drawn
  after it still (`what_follows_a_word_is_drawn_after_it`). What is painted over the
  text stays over what stands there then
  (`what_is_painted_with_a_line_stays_where_it_was`), and a line under a word asks for
  nothing (`a_word_stays_with_its_run_where_it_is_seen`). The boxes and lines themselves
  stay where they are;
- **text from the right is extracted as what it says**, a line after another
  (`right_to_left_paragraphs_edit`, `any_change_is_extracted_as_it_reads`). A word that
  goes to another line, and would be drawn between those of the one it was on, is shown
  by a run that is drawn with its line, in its own font and colour
  (`a_word_is_shown_where_its_line_is_drawn`). A line that a reader would have go the
  other way, as one that begins and ends in Latin words does, has the paragraph's
  element say which way it goes, by a `/WritingMode`
  (`an_element_is_made_to_say_which_way_its_text_goes`,
  `an_element_on_two_pages_says_what_holds_on_both`), or else states its own text. A
  word that no other run may show, one in a `Span` of its own, stays where it is drawn,
  and where that is out of its turn a reader has it there by itself
  (`a_word_stays_in_the_element_it_is_of`,
  `a_state_no_operator_sets_stays_with_its_run`).

**A text there is no room for is refused**, and nothing is written
(`overflow_is_refused_and_changes_nothing`). The room is the box of the paragraph, and
with `ParagraphEdit::in_area` an area of the page as well, below the box or beside it
(`a_text_goes_on_in_the_area_it_is_given`,
`an_area_is_beside_the_lines_whichever_way_they_go`). A line is as wide there as the
paragraph's own lines let it be: the words they begin with did not fit the lines before
them (`lines_go_as_far_as_the_words_on_them_let_them`). `EditError::Overflow` names the
paragraph and has the text of each line that would stand outside. A justified text is
set as tight as the paragraph's tightest line before that
(`a_justified_text_is_set_tight_before_it_is_refused`). What is drawn beside the
paragraph is not looked at: whose an area is the caller knows.

**No clip cuts what it did not.** A word that goes where the clip its run is drawn under
would cut it is shown by another run of the paragraph whose clip has room for it
(`a_word_is_shown_where_a_clip_leaves_it_room`), and where there is none the edit is
refused as `EditError::CutByClip`, naming the run (`what_a_clip_would_cut_is_refused`).
A clip that is tighter than the letters' boxes, or cut some of the paragraph already, is
no reason to refuse what it cuts no more of (`a_clip_cuts_as_much_as_it_did`).

A paragraph is named by its place among `PageObjects::paragraphs`
(`ParagraphEdit::new`), and one the page has not is refused as
`EditError::NoSuchParagraph` (`a_paragraph_is_named_by_its_place`); or by any text it
holds (`ParagraphEdit::holding`), in the order that is read
(`a_right_to_left_paragraph_is_named_by_what_it_says`) and however it and the paragraph
are broken into lines: white space, and a hyphen a word may be parted by, are no
difference. No other paragraph of the page may hold it: where none does, or several, as
where a form is drawn twice, the edit is refused as `EditError::NotOneParagraph`, which
has the places of those that do (`a_paragraph_is_named_by_a_text_it_holds`).

A paragraph that is to say nothing is taken off, and what it says already is no change.
One a form draws is edited where it is drawn and nowhere else
(`a_paragraph_of_a_form_is_edited_there`). The list applies whole or not at all, as
`apply`'s does, and of two edits of one paragraph the later wins. What is drawn beside
the text — an underline, the rectangle of a link — is no part of it and stays where it
is.

**What says something of a text says it of the new one**
([design](../design/text-editing.md), "What states the text"), whichever of these edits
brings that: a paragraph's, a run's, a run or a form taken off, or a placeholder's
value.

- **What stands for a text** (`/ActualText`, 14.9.4), in the property list of a
  marked-content sequence around it, or in an element of the structure tree that claims
  it or is around one that does, has the new text in the place of the old, however it
  broke that into lines, and goes on saying what else it did
  (`a_sequence_says_the_new_text`, `an_element_says_the_new_text`,
  `an_element_on_two_pages_says_what_each_does`). Where it did not say the old text, or
  has it in several places and nothing tells which of them it is, it says nothing any
  more, and what is drawn speaks for itself. Only the outermost of several is read, so
  those inside it, around what is new, say nothing either
  (`only_the_outermost_says_what_is_read`).
- **What a text is short for** (`/E`, 14.9.5) goes with it, and what it is in other
  words (`/Alt`, 14.9.3) stays, unless that is the old text itself.
- **It is written where it stands.** A property list the content holds is written there,
  and moves with the sequence (`a_sequence_moved_says_the_new_text`); one `/Properties`
  names is copied, since others may name it
  (`a_property_list_two_sequences_name_is_copied`); and an element is written in the
  object it is in, its own or that of what it is written inside
  (`an_element_is_written_where_it_stands`).
- **What a form draws in several places** is one text to an element that claims it by
  the form's stream. That says another once each of them on the page does, and claims
  nothing a copy of the form draws (`what_a_form_shows_is_said_where_it_is_claimed`).

**Trimming.** `trim::apply(&mut editor, &TrimOptions::to(area))` takes out of every page
what stands outside an area of it, and `trim::page` out of one. The area is a rectangle, or
one of the page's own boxes (14.11.2) with a margin at each side, outward where it is more
than nothing (`TrimArea::PageBox`, `TrimMargins`). An object that has no area in common with
it goes from the stream it is written in, and one that crosses its edge stays whole, under a
clip to it (`outside_objects_go_and_the_render_stays`). `TrimOptions::without(area)` turns
that about: what is wholly inside goes, all around it stays, and the clip is to what is
around (`what_is_around_an_area_stays`, `boxes_with_margins_keep_or_exclude`). A rectangle is
of the space a page's content begins in (8.3.2.3), as the boxes are, before the page is
rotated; and the boxes stay what they were. A second trimming changes nothing.

- **Where an object stands** is read from the boxes of what shows of it: of a path as it is
  filled and as it is stroked, of the em box and the outline of each glyph, of an image's
  square (8.9.5.2) and a mesh's geometry, each as far as the clips in force let it through
  (`shadings_go_by_the_clip_they_paint`). It goes where each of those is to go, by itself
  (`what_has_no_part_inside_goes`), and one that the clips let nothing of through where all
  of its box is. What ends within a pixel of where a clip does, at 72 dots to the inch, is
  taken to show there with all of itself, for a render shows a trace of such
  (`what_is_cut_off_within_a_pixel_shows`). A line is taken to be a point wide at least, and
  a glyph to reach a point past its outline, as neither does more in a render at 72 dots to
  the inch; and a glyph that no face is found for to reach a fifth of an em past its em box.
- **A path goes with every operator that makes it**
  (`a_path_goes_with_all_that_makes_it`), and where it clips an `n` stands for its paint
  (8.5.4, `a_path_that_clips_ends_unpainted`).
- **Text goes by the operator that shows it**: one of whose glyphs any stays keeps all of
  them, hidden by the clip and in the file still, for a trimming is no redaction.
  What is left stands where it stood, which a `Tm` says where something went on from a
  place that nothing moves to any more (`text_goes_by_the_operators_that_show_it`); text
  drawn by procedures goes likewise (9.6.5, `text_drawn_by_procedures_goes`). Where every
  glyph is gone that a text object was to clip by, nothing shows after it, as nothing did
  (9.3.6, `text_that_clips_still_does`). Marked-content sequences stay, with nothing in
  them where that is what it comes to.
- **A name goes with the last that uses it**: what an image or a shading was named by in the
  resources of the stream that drew it goes from them where nothing left in that names it,
  so that a save under `garbage_collect` no longer writes the object
  (`images_go_and_so_do_their_names`). A name that nothing used before stays.
- **A form is trimmed where it is drawn**, and so is the group of a soft mask: where two
  drawings of it come to something else each has its own, and `page` copies what other pages
  draw too (`forms_are_trimmed_where_they_are_drawn`,
  `what_others_draw_stays_as_it_was`). A form goes with the last of what it draws, and a
  mask's group stays with nothing in it, for that masks still
  (`masks_are_trimmed_where_they_are_set`). A form without the `/BBox` that 8.10.2 asks for
  goes or stays as one object (`a_form_without_a_box_goes_as_one`).
- **What is drawn the same everywhere stays as it is**: the cell of a tiling pattern, the
  procedure of a glyph, and the annotations of a page with their appearances.
- **The clip** is written only where something that stays would show in what is not kept,
  before everything else and in a `q` of its own, whose `Q` is after everything else. To what
  is around an area it is that area in a rectangle under the even-odd rule (8.5.3.3.3), which
  reaches past the page as far as a page goes at most (Annex C.2). What the content leaves
  open ends before that, and a `Q` that restored nothing goes, for it would restore the clip
  (`the_clip_is_closed_after_all_of_the_page`).
- **What is painted together stays so.** A render puts images together that are drawn with
  nothing else painted between them, and adds up what each covers of the pixels on the edge
  between two ([rendering](rendering.md)). Where something went that was painted between two
  that meet, an empty text object stands for it; and an image stays, under the clip, that
  such an edge may turn on (`images_beside_each_other_meet_as_they_did`). Text that is
  painted as one (9.3.8) is so still where the first glyph of it is gone, or the page stays
  as it was (`text_painted_as_one_stays_so`).

**A trimmed page draws what it drew**, byte for byte, in every pixel wholly in what is kept,
at 72 to 300 dots to the inch, and its content nothing in any wholly in what is not
(`any_page_draws_inside_what_it_drew`). A pixel whose side is on the edge is one or the
other as far as a coordinate says, which at some resolutions is to within its rounding. One
thing may be a level of 255 off: a gradient that so few pixels are left of under the clip,
some thousand, that a render evaluates its function for each and not a table of it.

**What a trimming leaves is said**, in `TrimReport::left`. Text in no font that is found, or
shown with more operands than are read of one operator, a form deeper than any is run and an
image to go without its `EI` stay under the clip, and a page is trimmed beside a part of
its content that does not decode (`Unread`, `what_is_not_read_stays`). A page stays as it was
where a path goes on from a point that is no longer where it was (8.5.2.1), or would be ended
by what is written for text that clips or that procedures draw (`Follows`,
`a_page_stays_that_goes_on_from_what_is_gone`), where what stays would be painted
another way without what goes (`Together`, which an image is said by too that stays for
that), where a stream that draws itself would be drawn once more (`DrawsItself`), where it
would come out larger than it may (`TooLarge`), and where margins leave no area of the box
that is meant (`NoArea`). A rectangle without an area is an error (`FilterError::NoArea`).

**Auto-crop.** `trim::auto_crop(&mut editor, &CropOptions::with_margin(points))` sets the
crop box of every page to the box of what the page draws, moved outward by a margin at each
side, and `trim::auto_crop_page` that of one (`auto_crop_takes_the_marks_box`). Nothing is
taken out of the file, and no other box of the page is written: one that the page does not
state is its crop box's (14.11.2), and follows it.

- **What a page draws** is the box of its marks, as `Page::analysis` has it for the render
  options that `CropOptions::render` names ([rendering](rendering.md),
  [design](../design/page-analysis.md)): layers count as they are shown and annotations where
  such a render has them (`what_counts_as_drawn_is_asked_for`). A mark is what is painted
  and not what is seen of it, so a page that begins with a white fill over all of it draws
  all of it.
- **Text that no face is found for** is no mark, since no render here paints it, and is
  painted elsewhere. It counts by its em boxes and a fifth of an em around them, as a
  trimming takes it to reach; `CropOptions::fonts` finds faces for it, and with one it
  counts by its outlines.
- **The box is no larger than it was**: what a page's crop box hides stays hidden whatever
  the margin is. A page keeps the one it has where the new one is the same, so that a second
  run writes nothing, and where nothing says another, which `CropReport::left` names: one
  that draws nothing or that margins turned inward leave nothing of (`NoArea`), and one a
  part of whose content does not decode (`Unread`,
  `a_page_stays_uncropped_that_nothing_is_known_of`).

**Transactions.** `transaction(|tx| ...)` snapshots every field an edit
changes — the objects written and deleted, the object-number counter, the
page order, the trailer entries, whether anything came from an encrypted
document, and the copies recorded — and restores them if the closure returns
`Err`. It is a closure rather than
a begin/commit/rollback triple because the failure it prevents is silent —
a closure has no scope exit that neither commits nor rolls back. The
object-number counter is restored deliberately: leaving it advanced grows
the file on every *failed* edit. [Forms](forms.md) build their all-or-nothing
multi-field fill on this primitive.

**A document that has not all come.** Over a `ByteSource` that lacks a range
([opening](opening.md)) what is read of it is as if it were not there. What is
copied out of a document is therefore all of it or nothing, and so is a
redaction: a page, an object or a page's look that needs what has not come is
not brought over, a redaction is not applied, the editor is as it was, and the
call answers as for a page that is not there or, where it has an error for it,
with `OpenError::SourceUnavailable` and the range. Asked again when that has
come, it does all of it (`a_copy_is_whole_or_is_not_made`,
`a_copy_that_is_not_made_changes_nothing`,
`a_redaction_is_of_all_there_is_or_is_not_made`). Any other edit works from what
is there, and so does a save, which has no error to answer with.
`if_arrived(|editor| ...)` runs an edit, several, or the save itself on the same
terms and answers the range, `SourceMiss`, where one was missing; without a
closure, `begin_attempt()` begins one and `end_attempt()` ends it so
(`an_edit_is_made_of_all_there_is_or_not_at_all`,
`a_save_is_of_the_whole_file_or_is_not_made`). It costs nothing over a document
whose bytes are in hand.

**Undoing and doing again.** `keep_journal()` has an editor keep a journal: from then on
each public operation that changes it, the editor's or a pass of the engine's over it, is an
entry under the name it is called by. `undo()` puts the editor back to before the last entry
that stands, `redo()` to after the last one that was undone, and each returns the name.

*An entry is a state.* It holds the state the editor was in before its operation, the
checkpoint a transaction takes, so undoing works nothing out backwards. The number the next
object is given, the numbers of drawn looks that are free again and the objects deleted are
what they were, and a save writes the bytes it wrote before the operation, whether it is an
update or a rewrite; done again, those it wrote after it
(`every_operation_undoes_to_the_previous_save`, over every operation there is: a test reads
the sources for one that has no row or begins no entry). So is any sequence of them, back to
the file that was opened and forward again (`random_sequences_undo_to_the_original`).

*An operation made of others is one entry.* So is a transaction; a pass over many pages,
`watermark::Watermark::add` by its name; a merge, from its making to its end; and whatever a
caller does in `operation(name, body)`, or between `begin_operation(name)` and the
`end()` of what that returns
(`an_operation_that_is_begun_and_ended_is_the_entry_a_closures_is`). An operation that is refused, is rolled back or
finds nothing to do is no entry, and leaves what was undone to be done again, which one that
changes something does not (`what_changes_nothing_is_no_entry`). Within an operation nothing
is undone. Restoring a checkpoint takes back the entries since it was taken, where the
journal has the state it is of, and is an operation like others where it has not
(`a_checkpoint_that_is_restored_takes_its_entries_back`).

*What it costs is what is replaced.* The editor holds what it has written, by the objects'
numbers, in trees of sixteen whose copies share every node that neither has written since
(`edit/shared.rs`). A checkpoint costs a few counts; an entry costs the objects its
operation wrote over or deleted, with the nodes that lead to them, and nothing for an object
that is the file's. Together the entries hold `limits::MAX_JOURNAL_BYTES` bytes at most, or
what `limit_journal()` says: the oldest are let go first, and what an operation replaced is
counted as the next one begins or the journal is asked. An entry that is larger than that by
itself cannot be undone, nor any before it (`a_journal_holds_no_more_than_it_may`). What was
redacted or sanitised is in the journal like anything else that was replaced;
`end_journal()` lets go of all of it.

*What is in it is told.* `journal()` lists the operations that stand, in the order they were
done, and those that are undone, in the order they would be done again: each by its name,
with the objects it added, changed and deleted, by their numbers, and with whether it
changed which pages there are, or their order, and whether it changed the trailer. It says
how many were let go, and how many bytes the rest hold. That is read off the two states an
operation stands between, by what they do not share, so listing one costs what it changed
and not what the document has (`an_entry_names_what_its_operation_touched`, over every
operation there is).

*A save leaves it.* The editor's saves write the document as it stands and are no operation,
so whatever was saved on the way, undoing goes back to where the journal begins
(`the_journal_is_inspected_and_snapshots_keep_it`). The ones that sign or stamp the document
are among them: the field they write is in the file alone
([signatures](signatures.md)). `write::save` runs passes that change
the document it saves, and is an entry where they do. `write::snapshot` writes the same
bytes and takes back what its passes did, for saving in the middle of a session: an editor
that goes on after one still has its fonts whole (`a_snapshot_leaves_the_editor_as_it_was`).

**A journal beside its file.** `save_journal(file)` writes the journal as a file of its own,
and `Document::resume(&journal)` makes an editor of it that stands where the first one
stood, saves the bytes that one would, and undoes and does again what it would have
(`a_journal_round_trips`, over every operation there is). The faces `set_stand_ins()` gave,
which objects a `GraftMap` has brought in and what the journal may hold are the session's own
and are not in it.

*It belongs to bytes.* `file` is what the document was opened from, or an update of that
which the editor saved, signed or not; the journal states its length and its SHA-256, and
beside any other bytes it is refused as `JournalError::OtherBytes`. Every state is of changes
to the file that was opened, and an update has all of that in front, so the editor that
resumes edits that file again. A rewrite has nothing of what was there before it, so no
journal is written beside one: the file that was opened is kept with its journal, which has
the state the document is in as well as the ones before it.

*It holds what was taken out*, by deleting, sanitising or redacting, so it goes only to who
may have that. Of an encrypted document that was opened with its password the states are
encrypted under a key derived from the document's own, and nobody reads or makes one without
it (`the_journal_of_an_encrypted_document_is_encrypted`); one that would hold what came out
of an encrypted document in the clear is refused as `JournalError::WouldDecrypt`. Any other
is in the clear, as its document is.

*It is somebody's file.* What is not as it was written is refused by its digest, and what an
attacker wrote with a digest that agrees is read within the bounds an object of a document
is, with `limits::MAX_JOURNAL_STRUCTURE` on what it all takes beside its own bytes, which a
journal that is written is held to as well. What it says can then only be a state that some
document is edited to: `fuzz/fuzz_targets/journal.rs` reads states of any bytes, and holds
the editor to undoing, doing again and editing from each.

**Copies.** `record_copy(copy, source)` records that an object the editor
writes is a copy of one of the document's own, and `copies()` hands the
records back by ascending number, in the editor's numbers, which every save
writes as they are but a linearized one. Every writer that copies one of the
document's objects records it: the redactor's copy of a form for a
placement, `import_page` of the document's own page (the page and every
object it reaches) and `import_page_as_form` of one (every object its
resources and its `/Group` reach). Nothing a save writes depends on the
records, a rollback forgets them, and an object is no copy of itself. They are
what lets the validate-on-save helper count a defect a copy carries as its
source's
(`docs/design/validate-on-save.md`;
`copies_are_recorded_with_their_sources_and_rolled_back`). They are plumbing
rather than the surface — the redactor that records copies is the facade's
and the tests that read them are in both crates, so neither can be restricted
— and both are `#[doc(hidden)]`, which the bindings coverage check reads as no
part of the facade ([bindings](bindings.md)).

**Measurement** (12.9). A page's `/VP` is read by `Page::viewports()` as
`measure::Viewport`s, boxes of the page with a name and a measure of their own,
in the array's order; `Page::viewport_at(x, y)` is the one a measurement there
goes by, the last whose box holds the point. A scale drawing's measure (`/RL`)
is a `RectilinearMeasure`: the scale for a person to read, the origin, what
turns the unit of `y` into that of `x`, and a list of `NumberFormat`s each for
a change along `x` and `y`, a distance, an area, an angle and a slope. A
measure of another subtype is `Measure::Other`, by its name.
`Document::measured(reference)` reads the measure an annotation, an image or a
form XObject carries on its own account. Everything is as the file states it: an entry it leaves out, or
states as something its table does not allow, is `None` or empty and nothing is
defaulted, and a list holding one entry that is no number format is no list,
since each format goes on from what the one before it left. A listing copies
at most `measure::MAX_MEASURE_BYTES` (64 MiB) and marks a viewport it cut
`incomplete`.

`measure::add_viewport(&mut editor, page, &viewport)`, `set_viewport`,
`remove_viewport` and `set_measured(&mut editor, reference, &measured)` write
them. Each changes the entries whose value differs from what the file states
and no other, so an entry with a key no table lists, one the reader could not
make sense of and a dictionary something else shares stay as they stand
(`setting_a_viewport_leaves_every_other_entry_as_it_stands`), and only the page
named changes: a viewport several pages name becomes that page's own. What a
table does not allow is refused as `MeasureError::Invalid` with the entry's key
and nothing written: a required entry left out, a number that is not finite, a
box of no area, a decimal's precision that is no multiple of ten. So is a value
that was itself read incompletely, since writing it would take away what the
reader left out.

**What a drawing measures** (12.9). A `measure::Scale` is a scale drawing's
measure and the way its axes run: `distance` is how long the way through some
points is, `area` what they enclose, `angle` the one between two ways, `slope`
how steep one is, and `change_in_x` and `change_in_y` how far it goes along
each axis. What is measured is turned into the unit of `/X`'s first format
before anything is worked out, each axis by its own factor, so a drawing whose
axes differ is measured as what it shows. `Page::scale_at(x, y)` is the scale
of what begins there, by the viewport that `Page::viewport_at` finds;
`Page::scale_of(index)` that of an annotation, by its own `/Measure` or else by
the viewport its first point is in, which for a square and a circle is the
lower left corner. The axes run as the viewport's box says by the corner it
gives first (Table 260, `Viewport::axes()`), whatever the page's `/Rotate` is,
and as the page's own where there is no viewport.

`Scale::length_of(&annotation)` is how long a line or a polyline is, and how
long a polygon, a square or a circle is all round; `area_of` is what one of the
last three encloses, a part that a polygon goes round the other way counting
against the rest. The curves of a `/Path` are measured as curves, and a square
and a circle are `/Rect` less its `/RD`, whatever the width of the border
(`a_known_scale_gives_known_lengths_and_areas`).

A `Measurement` is a value, in the unit of the first number format, and the text
that 12.9's algorithm makes of all of them: the whole units of each from the
largest down for as long as something is left, and in the last the fraction as
its `/F`, `/D` and `/FD` say — `1 mi 2,378 ft 7 5/8 in`
(`a_value_is_shared_out_among_its_units`). Where the algorithm leaves a choice,
units that are rounded up to one of the unit before are carried to that,
`2 mi 0 ft 0 in` and not `1 mi 5,280 ft`; a value that is whole but for the
last digits a number holds is whole; and a text has no space at either end. What
is not measured says why as `Unmeasured`: there is no measure, or one that is no
scale drawing's, by its subtype; an entry of it has no number formats, or a
factor that is not more than nothing; its axes have units that no `/CYX` turns
into one another, which a slope and a change along an axis do without; it was
read incompletely; or there is nothing of the kind to measure.

`Annotation::dimension()` makes a line, a polyline or a polygon a dimension, which
is there to show what it measures, by its `/IT` and a line by its `/Cap` too.
`measure::caption_dimension(&mut editor, reference)` has one say it: its
`/Contents` becomes how long a line or a polyline is, or the area of a polygon, at
the scale `Page::scale_of` finds, and its appearance is drawn with that.
`measure::caption_dimensions(&mut editor, page)` does so for every dimension of a
page, and answers for each with what it measures or with why it was left as it was
(`dimension_captions_show_their_measurement`). A caption does not follow the
drawing by itself: after a dimension or a scale is changed it is asked for again.

**Maps** (ISO 32000-2 12.10). A measure of the subtype `/GEO` is a
`geo::GeoMeasure`: the `CoordinateSystem` its places are in, stated by
well-known text, by a code of the EPSG registry or by both; the `Registration`,
which says of positions in the holder's unit square which places they show; the
outline of the map; the system and the units to show a person; and 2.0's
matrix. The `/GEO` of a 3D or a rich media annotation is one too, of the scene
it shows, its places and positions in triples. A viewport, an image and a form
XObject may have a `geo::PointData` beside theirs (`/PtData`), a list of places
of its own. All are read and written with the object that holds them, by the
calls above and their rules (`geo_dictionaries_round_trip`,
`changing_a_map_leaves_every_other_entry_as_it_stands`), and copied out of the
same budget.

The dictionaries came to PDF 1.7 as a developer extension, `/ADBE` at level 3,
which a 1.7 document declares when it is given one; what came with 2.0 alone, a
matrix, a viewport's list of places and a scene's map, is refused in a document
that declares less (`a_map_in_a_1_7_document_declares_its_extension`). Refused
besides: a definition that is not ASCII, a position outside the unit square,
positions that are not one a place, and a point that has not a number for each
name of its list (`what_no_table_allows_of_a_map_is_refused_and_nothing_is_written`).

`Viewport::georeference()` lays a viewport's map on the page, and
`GeoMeasure::georeference(bbox)` any other on the box of its holder: `[0 0 1 1]`
for an image, the `/BBox` for a form. The `Georeference` they give is the
affine from the box's points to the registered places that fits them best, and
answers both ways: `registered_at(x, y)` is the place a point shows, in the
numbers `/GPTS` states places in, and `position_of_registered(place)` the point
that shows a place (`page_points_map_by_the_affine`). The box's first corner is
where the unit square begins. A map in degrees that runs over the antimeridian
runs on past 180, since its longitudes as stated would have its east on the
left (`a_map_runs_on_over_the_antimeridian`). A map that registers fewer than
three positions off one line, a scene's, and a box of no area are each a
`GeoError` (`a_map_that_does_not_say_where_it_lies_is_refused`).

From the system's definition, read from well-known text, the same
`Georeference` answers in the units people use
([design](../design/geospatial.md)): `place_at(x, y)` is the latitude and
longitude a point shows, worked out through the map's projection, `projected_at`
the easting and northing, and `wgs84_at` the latitude and longitude on WGS 84,
where the definition says how its datum lies about it; `position_of`,
`position_of_projected` and `position_of_wgs84` go back
(`page_points_give_latitude_and_longitude`,
`a_geographic_maps_places_go_to_wgs_84_and_back`). A map registered in degrees
under a projected system, as the extension's files are, is projected before the
affine is fitted, and `/PCSM` stands before the registration where a map has
one. A question whose answer needs what a map does not say is a `GeoError` of its
own, and the others are answered all the same
(`a_system_that_is_not_understood_says_so_and_answers_the_rest`).

**3D artwork** (13.6). `Page::artworks()` reads each of a page's 3D annotations,
and `Document::artwork(reference)` one of them, as a `three_d::Artwork`: the
stream of the artwork, by itself or through a reference dictionary that several
annotations share, the box it is drawn in, when it is brought to life and put
away, how its motions are played, its views, and which of them it is shown from at
first. A `View` is where the artwork is seen from, by a matrix or by a camera of
the artwork's own; how it is projected and clipped; what it is drawn over; its
render mode, its lighting scheme and the planes it is cut by; and what becomes of
single nodes. What a dictionary leaves out, or states as something its table does
not list, is the table's default (`what_is_not_stated_is_its_tables_default`,
`what_a_table_does_not_list_is_passed_over`). What PDF 2.0 adds is read whatever
the document declares, and the one default the two versions differ in, whether the
lines a plane cuts are drawn, goes by the version. A listing copies at most
`three_d::MAX_ARTWORK_BYTES` (64 MiB) and marks an artwork it cut `incomplete`.

`Artwork::scene(&document)` reads a Universal 3D stream into a
`three_d::scene::Scene`: its nodes, models, lights, views, shaders, materials,
textures and motions, each by its name ([design](../design/3d.md)).
`Scene::placed(&mut Budget::new())` gives every model where it stands in the
world, with the node that shows it, the matrix that lays it there, the shaders of
each of its parts and its triangles, points or lines, their counts the ones the
file states (`views_read_and_meshes_export`). `NodeName::find` finds the node a
view names among the scene's
(`a_view_finds_a_node_by_its_name_in_either_encoding`).

A page draws the artwork where its annotation is, from the view it opens with, by
`RenderOptions::artwork` ([rendering](rendering.md)).
`Scene::draw(&shot, &mut Budget::new())` draws what a camera sees of a scene into a
`Picture` of as many pixels as are asked for. The `Shot` says from where, in
perspective or not, between which planes, over which colour, in which of the
fifteen render modes, lit by which of the twelve lighting schemes, and, for a
camera of the artwork's own, with which passes and which fog. Faces, lines, dots
and boxes are drawn as the mode has them, and a surface by its shaders one after
another: its material in the light, the textures over it, and how each is blended
into what is behind. The images of textures are read by this engine's own PNG,
JPEG and TIFF decoders, by what they are and not by what the artwork calls them
(`an_artworks_textures_are_on_its_picture`). A texture that cannot be had whole,
since an image of it is in another file, breaks off or is in no format that is
read, is left off the surface, and `Picture::bare` names it with the reason.

`Scene::stage(&shot, &mut Budget::new())` makes the same picture ready and draws
none of it, and `Staged::draw` draws any window of that, from as many threads as
there are: a window is the picture's own pixels, byte for byte
(`a_pixel_is_the_same_in_whatever_window_it_is_drawn`), and a picture may be up to
524 288 pixels wide and high. One that takes more than a `Budget` allows is refused
when it is made ready, whichever window is then asked for.

`Shot::sections` cuts the scene open by planes, each a `Section` through a place
with the turns of a cross-section dictionary (`a_cut_cube_shows_its_inside`), with
the square that shows a plane and the lines it cuts the scene in where they are
asked for. `Shot::nodes` says what is made of single nodes: whether they are seen,
how opaque they are, where they stand and in which mode they are drawn, the first
two for all that hangs from them too. `Scene::posed` gives the places in the world
the nodes then have.

**Multimedia** (13.2 to 13.4). Nothing here plays, opens or fetches anything: it reads
what a document has for its host to play, and how it asks for that to be played.
`Page::media()` has the annotations of a page that media play on, and
`Document::media(reference)` one of them, each a `media::MediaAnnotation` with its
place, its rectangle and what it has. A screen annotation (12.5.6.18) has a title and
the actions that each thing that happens at it sets off, those of its `/A` and then
those of its `/AA` in the order of Table 194 (`a_screen_says_what_its_events_set_off`),
and a button, a link or any other annotation is among them, with the same, where it
has something played (`a_button_that_plays_something_is_among_a_pages_media`). A
rendition action names the rendition it plays, which `Document::rendition` reads, and
`Document::renditions()` has those that the document has by name for its scripts.

A `Rendition` is a medium or a choice of several, with its name and the `Criteria` that
its host has to meet (13.2.3). `Rendition::choose` asks the host of one after another
whether it can play it, of a choice before the renditions in it, and answers with the
first medium that it can (`the_first_medium_that_can_be_played_is_chosen`). A medium is
a clip, with how it is played, its `PlayParameters`, and where, its `ScreenParameters`.
A clip is its `ClipData`, with the sections that cut a part out of them where it has
any: a file or a form XObject; its MIME type; what is said in its place, in several
languages; the players that may play it, which `MediaRendition::admits` judges by the
algorithm of 13.2.7.2 (`players_are_admitted_by_the_algorithm`); and when a host may
write it into a file of its own, which `TemporaryFiles::allowed` answers by the
permissions of the document. The bytes of a file that is in the document are
`Document::embedded_file_data`'s, as they were embedded
(`renditions_and_clips_parse`). One that is not is a path or a URL, for the host to
find or to leave.

What an `/MH` asks has to be honoured, and what a `/BE` asks is honoured as well as can
be (13.2.2). An `Asked` value says which of the two it is, an entry of `/MH` before one
of `/BE`, and what neither states is its table's default
(`what_is_not_stated_is_its_tables_default`). `Rendition::non_viable` says why a
rendition is not to be played whatever its host has: an `/MH` that asks something no
table has, a kind there is not, a clip that comes to no data, permissions that are not
known. What such a rendition states is read all the same
(`what_has_to_be_honoured_has_to_be_known`). A listing, and a rendition by itself,
copies at most `MAX_ANNOTATION_BYTES`, follows renditions and clips in one another as
deep as `MAX_RESOLVE_DEPTH` and none into itself, and marks what it cut `incomplete`
(`what_leads_back_is_cut_and_what_is_copied_is_bounded`); one that can pay for no more
ends with what it came to (`a_listing_says_where_it_ends`).

A sound (13.3) is a sound annotation's, or one that a sound action names, which
`Document::sound` reads: a `media::Sound` with its rate, how many channels it has, how
many bits a sample has and how one is written, as the stream states them or by the
defaults of Table 294 (`a_sound_is_what_its_dictionary_states`). `Sound::samples`
decodes them, as they are asked for, to whole numbers with silence at nought: unsigned
and signed ones of 1 to 32 bits, the most significant first and none on a byte of its
own, and those of the µ-law and the A-law of ITU-T G.711, whose 14 and 13 bits are at
the top of 16 (`sounds_decode_by_the_codec_formulas`). `Sound::wave` makes a WAVE file
of them, for a host whose player takes one, no longer than `MAX_DECODED_STREAM`
(`a_wave_file_has_the_samples`). A sound whose stream has a `/F` is in that file, which
says itself what it holds: `Sound::file_data` has the file, from the document where
that embeds it and from the host otherwise, asked as a save asks for the bytes of any
stream that is in another file ([writing](writing.md))
(`a_sound_in_another_file_is_the_file`).

A movie annotation (13.4) has its title, by which an action may name it, and its
`media::Movie`: the file, how large its box is in pixels, how it is turned, and what
stands for it while it is not being played. `playing` is how it is played when it is
activated, each entry of Table 296 that says so, and `None` where it is not played
then.

Rich media (ISO 32000-2 13.7, which Adobe's supplement to PDF 1.7 of extension level 3
had before) are read in a document of any version. `media::RichMedia` has the files
that are there, by the names that they ask for one another by; the configurations in
which they are played together, each with its instances, each of which plays one file;
the views of the 3D artworks among them, each a `three_d::View` with a picture of what
is seen from it and how instances stand in it; and what begins and ends it, in which
configuration and view it begins, how motions are played, and where it is shown.
`Document::rich_media(annotation)` is the rich media of one annotation by its object,
where it has any (`movies_and_rich_media_extract`).
`RichMedia::configuration()` and `RichMedia::view()` are those it begins with: the
first of each where none is named, and one that is named and in no list all the same
(`what_is_named_and_not_listed_is_read_all_the_same`). What a Flash movie is given,
which PDF 2.0 has no longer, is read too, since a file whose video such a movie plays
names the video there. The bytes of each file are `Document::embedded_file_data`'s,
as they were embedded (`movies_and_rich_media_extract`), and those of a U3D file
`three_d::scene::Scene::parse` reads. What the tables of a movie or of rich media
have a default for is that where nothing they have is stated
(`what_movies_and_rich_media_do_not_state_is_their_tables_default`).

`tpdf media list` prints a line for each file and each sound that the annotations of a
document's pages have or have played, by the first of those, and for each that is only
in a rendition with a name, by that. A file is as `attachments list` has one, with the
type that is stated of it where it is played, and a sound with its length, its
channels, its rate and how its samples are written (`tools/tpdf/src/media.rs`,
`list_prints_what_the_document_has_to_be_played`). `tpdf media extract --out DIR`
writes the files as they are in the document and the sounds as WAVE files, under names
that `attachments extract` would give them, says of each that is not written why, and
writes over nothing (`extract_writes_each_medium_byte_for_byte`). `--page`, `--pages`
and `--number` narrow either to the annotations they name.

**A font's text** (9.10.3). `add_to_unicode(font, texts)` has a font state the
text of codes it states none of. The font is given a `/ToUnicode` CMap of its
own, since another may name the one it had, in the codespace of its encoding;
and the CMap holds what the font stated already, by its `/ToUnicode` and, for a
simple font, by its encoding, since a reader that finds one need look no
further (9.10.2). A code that has a text keeps it, and a control character is no
text an encoding gives: Annex D names no glyph for its code
(`a_code_no_encoding_names_is_given_a_text`). `ToUnicodeAdded` says which
codes the font states now and did not before, and which no string of it can
show (9.7.6.2), and where no code is added nothing is written. The facade's
`write_matched_to_unicode` calls it with what glyphs read as by their outlines
([content-and-text.md](content-and-text.md)).

**Annotations** (12.5). Reading and rendering of existing `/AP` appearance
streams is the [renderer](rendering.md)'s job; the editor adds and removes.
`add_uri_link` builds a link annotation that opens a URI (12.6.4.7) from
the quadrilaterals it is live over — its `/QuadPoints`, counter-clockwise
from the lower left as 12.5.6.5 Table 173 orders a link's, its `/Rect` the
smallest rectangle holding them, no border, printing — and adds it through
`add_annotation`, an IRI as the URI it stands for
([creation](creation.md), "Navigation"); it refuses a target with a character
no IRI has, an empty one, no quads and a corner that is not a finite number.
`link_regions` lists the regions a page's links make live as the editor has
the page, each link's `/QuadPoints` where it has a whole number of
quadrilaterals inside its `/Rect`, and its `/Rect` otherwise.
`add_annotation` inserts a dictionary into a page's `/Annots`, and
`appearance.rs` synthesises an appearance stream for it where it has none, so
a viewer that draws only `/AP` (most of them) shows the annotation: most
subtypes from what their dictionaries say, and `Text`, `FileAttachment`,
`Sound`, `Caret`, `Stamp`, `Watermark`, `Redact`, `Movie`, `Screen`, `3D`,
`RichMedia`, `PrinterMark` and `Projection` from a look this repository states.
What the standard names and does not draw — an icon, a stamp, a poster — is
drawn from such a design (ruling 23), each look written down in
[annotation-looks](../design/annotation-looks.md) before it is drawn, and each a
golden a person reads against it. The two subtypes
`appearance::UNDETERMINED_SUBTYPES` names, `Widget` and `TrapNet`, are declined,
as an unknown one is: neither has a look its dictionary or a design can give
(the refusal table below). What the
dictionary refers to — coordinates in an array of their own, a font the form's
`/DR` names — is read as the editor has it, so a font put and an annotation
that uses it can be one edit
(`an_appearance_is_drawn_from_what_the_editor_has`).
`Highlight`, `Underline`, `StrikeOut`, `Square`, `Circle`, `Text` and `Link`
(which draws none: 12.5.6.5's convention is no border) are pinned byte for
byte for the dictionaries the editor's own constructors make, which carry
none of `/CA`, `/ca`, `/RD`, a `/BS /S /D` or a `/Border` dash
(`the_seven_first_subtypes_are_drawn_exactly_as_they_were`). With one of
those entries they draw what it says — under `/CA` an
underline is preceded by `/GS0 gs` and gains an `ExtGState`, and a square
with `/RD [5 4 3 2]` is drawn at `16 23 90 32` rather than `11 21 98 38`
(`the_first_seven_draw_what_an_entry_they_did_not_read_says`) — and with
a malformed entry they are declined, as every subtype is (below). A
**`Line`** (12.5.6.7) is drawn as `/L` in `/C` at the `/BS` width
and dash, Table 176's ten endings filled with `/IC`, and Figure 60's leader
lines from `/LL`, `/LLE` and `/LLO`; the endings go at the ends of the line
proper, which the leader lines lift off `/L`, and with no leader lines `/LLO`
— the gap before they begin — offsets nothing. `/Cap true` shows its `/Contents`
along the line proper (below). Table 176 names each ending's shape and
not its size; each is drawn three line widths (at least three points) from
its point, so a square ending is six widths across and an arrowhead six
widths long. An absent `/C` strokes a line-like annotation black, as
`Underline` does; an empty one is 12.5.2's "transparent". The four text
markups read a quad's corners in either order files hold them in: by rows — the
upper left, the upper right, the lower left, the lower right — or round the
outline, counter-clockwise from the foot of the text, which is what 12.5.6.10's
text says, or clockwise from its head
(`a_quad_is_read_in_the_standards_order_too`). An `Underline` and a `StrikeOut` are a
line along each quad's foot, 6% and 42% of its height above it, which turns with the
text it marks (`an_underline_runs_along_turned_text`). A
**`Square`** or **`Circle`** (12.5.6.8) is drawn inside Table 177's `/RD`
when it has one — the left, top, right and bottom differences between
`/Rect` and the shape, each at least zero and together leaving the shape a
width and a height — and its border is dashed as a line's is. A
**`Polygon`** (12.5.6.9) is its `/Vertices` joined, closed and filled with
`/IC`; a **`PolyLine`** is the same path left open, with a line's `/LE`
endings at its first and last vertex, facing along its end segments (past a
vertex written twice), and its `/IC` filling only those. Both stroke black
when `/C` is absent, as a line does, and need two distinct vertices to draw
anything. A **`Squiggly`** (12.5.6.10), the fourth text markup, is a zigzag
under each quad's text in the quad's own frame — along its baseline, so a
quad on turned text gets a turned zigzag — in a band from 3% to 3% + ⅙ of
the quad's height, its strokes at forty-five degrees and as thick as an
underline's, and black when `/C` is absent or empty, as an underline is. It
is drawn without a vertex per tooth: the band is clipped and each set of
parallel strokes is the dashes of one wide diagonal line, so a quad costs the
same thirteen operators however long it is, where a loop over teeth would let
eight numbers — a quad a kilometre long on a point of text — ask for a
million. The two lines are stroked as one path, so the zigzag is no darker
where its strokes meet at an opacity under one. The lines are diagonal in the quad's frame rather than straight
under a shear because a renderer that strokes in device space with one
scale for the width squares a sheared dash back into a vertical bar; the
diagonal construction stays clear of that under either reading and under
other renderers too. A **`Caret`** (12.5.6.11) is the typographic caret, filled in `/C`
(black when absent) inside `/Rect` less Table 180's `/RD`: a spike from the
middle of the bottom edge to the middle of the top, its sides cubics bowed
in from the bottom corners. 12.5.6.11 names the symbol and not its outline,
so the outline is this module's choice and is written down here — an
invention, as `Text`'s note is; and `/Sy /P` adds a ¶ in the upper right quarter
of its box (below). An
**`Ink`** (12.5.6.13) strokes each path of `/InkList` in `/C` (black when
absent) at the `/BS` width and dash, through every point with straight
lines — Table 182 leaves "straight lines or curves" to the implementation —
and round caps and joins, the shape a pen leaves; a path of one point is a
dot, and the paths are never joined to each other. A path written as a
reference is drawn once however often the list names it, so a small file
cannot ask for one large array many times over. A **`FreeText`** (12.5.6.6)
is its `/RC` with its styles where it has one (*Rich text*, below), and otherwise
`/Contents` in the font its `/DA` names, of any kind, and what that font
does not draw in the next that does (the design's
[Text](../design/annotation-looks.md#text)): a composite font shaped through its
program, a simple one by the byte its encoding (9.6.6) gives a character — the
lowest, by `/BaseEncoding` and `/Differences`, StandardEncoding when the font
names none, that `/ToUnicode`, where it maps the byte, agrees with. So `é` is 0xE9
in a WinAnsi font, and in a StandardEncoding one, which has no `é`, is the nearest
standard face's; and a straight quote is 0xA9 there, where 0x27 is a right quote.
Text nothing at hand draws leaves the annotation without an appearance. Its box
is `/Rect` less `/RD`, filled with `/C` (12.5.2's "background of the
annotation's icon", which a free text annotation's box is) and bordered at
the `/BS` width and dash in the text's colour, since ISO 32000-1 names no
other; the text is laid out as a multiline field's is — two units in from
the border, broken at each mandatory break UAX #14 names (a line feed, a
carriage return with or without its line feed, a next line, a line or
paragraph separator, a vertical tab, a form feed), none of them drawn, and
otherwise at the last opportunity the untailored algorithm allows that fits —
after a space or a hyphen, between two ideographs — and, for a word wider
than the box, between two of its typographic character units (UAX #29's
extended grapheme clusters, a mark never starting one), as many as fit and at
least one, so a letter keeps its marks, a Hangul syllable its jamo, an emoji
its modifier and its ZWJ sequence and a flag both its halves however narrow
the box (`tinker_pdf_unicode`, the line breaker layout breaks a book by;
`a_free_text_breaks_between_units_and_where_uax14_allows`); the spaces it
breaks at belong to neither line, the first baseline sits 0.85
of the size below the top and the lines 1.15 apart, aligned by `/Q` and
clipped to the box — in the `/DA` font, size and colour, a size of zero being
the largest whole size from twelve down to four at which every line fits. A
line wholly below the box is not written, nor any after it, and each line
after the first costs its text and at most one number (`TL` once, then `T*`),
so that the stream grows with what the box shows rather than with a large
number repeated once a line; the lines are laid out one at a time and the
layout stops where the writing does — each line's break opportunities
decided over as long a start of its paragraph as the line reaches, twice as
long each time one is too short, and its units walked from its own start — so
a long `/Contents` in a box narrower than a glyph costs the lines the box
shows, and one with no room inside its border is not laid out at all.
Only the font, the size and a `g`, `rg` or `k` colour are read from `/DA`;
the rest of the string is not copied into the appearance, where a `Q` or an
`ET` of the producer's would unbalance it. `/DA` is read with the object
lexer, as the content stream it is (7.2): the font's name is `#`-decoded to
find it in `/DR` and written back escaped as the resource key is, a
delimiter ends a name, and a string that needs any leniency to lex — an
exponent, an unterminated string, a stray delimiter — is not read, and the
annotation is given no appearance. Under `/IT /FreeTextCallout`,
Table 174's `/CL` callout is stroked as the border is, from the point it
calls out to the box, with `/LE`'s ending, filled with `/IC`, at that point; and
under `/IT /FreeTextTypeWriter`, or `/FreeTextTypewriter` as files also spell it,
the text is bare, with a border only where `/BS` or `/Border` states one and no
callout ([Free text](../design/annotation-looks.md#free-text)). Every
synthesised appearance carries 12.5.6.2's `/CA` (and ISO 32000-2's `/ca` for
what is filled) as the `ExtGState` it selects, since a renderer reads
opacity from the content and not from the annotation.
An entry is read only when it is what its table says it is: one that is
present and is not — `/L`, `/Vertices`, an `/InkList` path, `/CL`, `/RD`,
`/QuadPoints`, a colour or `/Rect` holding anything but finite numbers
within Annex C's real (±3.403 × 10³⁸), or the wrong count of them; an `/RD`
Table 177 forbids; a dash 8.4.3.6 refuses (a negative or non-finite element, or
every one zero) or one of more than `limits::MAX_DASH_ELEMENTS` elements, or a
`/BS /S` Table 166 does not name; an `/LE` that is not names Table 176 lists; a
negative `/LLE` or `/LLO`; a `/CA`, `/ca`, `/LL` that is not a number; a `/Q`
other than 0, 1 or 2; a negative `/DA` size — declines the appearance rather than
being read past (`a_malformed_entry_declines_the_appearance`). Declining
repairs nothing, so it is not a leniency with a warning to emit; the
annotation is left as it came, as one of an unknown subtype is. For a caller that
works with dictionaries, `tinker_pdf_cos::annot` makes the common shapes':
`highlight(doc, quads, color)`, whose
`/Rect` holds the quads whichever way the text under them runs
(`a_highlights_rectangle_holds_text_that_is_turned`), `square(doc, rect, color, width)`,
`text_note(doc, rect, contents, open)` and `link(doc, rect, page)`.

**Flattening.** `DocumentEditor::flatten(&pages, policy)` paints annotations into what
their pages draw and takes them off (12.5.5). A `FlattenPolicy` says which: by `usage`
those that are seen anywhere, those a print has or those a screen shows, which their
`/F` says (Table 165: `Hidden`, `NoView`, `Print`, and `Invisible` of a subtype the
standard does not have); and by `widgets` and `others` the widgets of form fields,
everything else, or both. The default is all of them, and `flatten_annotations(page)` is
that for one page. A signature field's widget stays whatever the policy is, signed or
not, and so does a link.

A page draws the same before and after, on a screen, in a print and for an export,
whatever is asked of its layers (`each_policy_keeps_its_survivors`):

- The appearances are painted by one form of the page's resources, which is drawn as a
  stamp over the page is: under a name those, its own or inherited, do not have; from a
  stream of its own after the page's; and outside whatever those leave changed or open.
- One whose annotation has a `/BM` (ISO 32000-2) is still painted in that blend mode,
  which a graphics state selects, as one transparency group: its form where that says it
  is one, and else a copy of the form that does. One whose annotation has `NoRotate`, or
  is a text annotation, which never turns (12.5.6.4), is
  painted upright on a page that is shown turned, and one that has `NoZoom` as large as
  it is at the page's own size.
- An appearance is flattened as it is drawn: the one state there is where no `/AS`
  chooses, a `/Matrix` that is not six numbers as none. What content draws has to say that
  it is a form, have a `/BBox` and name its own resources, all of which an appearance is
  drawn without, so one that does not is painted by a copy that does
  (`an_appearance_is_flattened_as_it_is_drawn`).
- One that is in a layer, by its annotation's `/OC` or its form's (Table 95), is painted
  in that layer still (`an_appearance_in_a_layer_is_flattened_in_it`).
- A 3D annotation is painted by its normal appearance, whatever a render shows of its
  artwork ([3d](../design/3d.md)).
- One that a screen shows and a print does not have, or the other way round, is painted
  in a layer that the document is given for it, `Screen only` or `Print only`. Every
  configuration has the layer on or off as it is on a screen, in its `/Locked`, so that no
  reader's user turns it, and in an `/AS` entry (8.11.4.4) that has a print turn it to what
  the group's `/Usage` says; none has it in its `/Order`
  (`a_layer_says_where_what_is_flattened_is_seen`). A profile that allows no `/AS`, as
  PDF/UA-1 7.10 does not, allows no such layer: what goes into one there has to stay an
  annotation.
- One that lies over an annotation that stays, where both are seen, stays too, because an
  annotation is drawn over all of its page's content. `FlattenPolicy::covering` has it
  flattened all the same, and it is under that one then
  (`what_lies_over_a_survivor_goes_when_it_is_asked_to`). One that has an edge in common
  with it does not lie over it: only the pixels that this edge cuts are blended in another
  order.

`Flattened` says how many annotations were `painted`, how many went with them (`taken`),
and which of those the policy asks for stay (`kept`), each with its page, its place in
that page's `/Annots` and the reason: `Signature`, `Link`, `Covers`, `Unseen`, which is
one that its `/F` hides, whose rectangle or box encloses nothing, that is a reply to one
that stays, or that is made for a view of a 3D annotation (13.6.6), `Unread`, which is on
a page with more content than is read ([document model](document-model.md)), and
`NoAppearance`, which nothing says the look of; `redraw_annotation` gives it one. One in a
state that has no picture, as a box that is not ticked can be, is flattened to nothing.
Where nothing is painted nothing is changed.

With an annotation goes what is there only for it
(`what_is_only_there_for_an_annotation_goes_with_it`): its window; what is made for a view
of it, where it is a 3D annotation, since its page has no view of it any more
(`what_is_made_for_a_view_goes_with_the_picture`); and what answers it and is not seen,
with its windows: every reply, whatever look it has (below), and what its `/F` hides of
its group. A subordinate of its group that is seen is painted for itself or stays,
answering nothing. A widget leaves the form: its field goes when no page
has a widget of it any more, and so does a field above that has nothing under it any
more; none of them stays in the `/CO`; an `/XFA`, which describes the whole form anew
(12.7.8), goes with the first; and a form without a field goes, but for the fonts a free
text annotation is set in (`edit/fields.rs`). What an annotation had beside its look, as
the file it attached, the sound it played or what was written in it, is no longer reached
by anything, and a save that collects garbage leaves it out.

In a tagged document what is painted is in the structure tree where the annotation was
(14.7.4.2; `a_tagged_page_is_flattened_into_its_structure`). It is a marked sequence of
the form that paints a page's annotations, the element that had the annotation has it in
that place, and the parent tree has the elements by that form's `/StructParents`:

- A field's `Form` says what the field was, by the PrintField attributes of 14.8.5.6: its
  `/Role`; for a button that is ticked or not, which; and its `/TU` as `/Desc`. They stand
  in the place of any the element had, and `/checked` is `/Checked` in a PDF 2.0 document.
  The `Form` of a box that is not ticked stays too, though there is nothing in it.
- An `Annot` that no annotation is left in is a `Figure` where drawings are all it has,
  with what their `/Contents` said as its `/Alt` where it has neither that nor an
  `/ActualText`, and with the rectangle as the `/BBox` of its layout where that is of one
  drawing. With text in it, and for a free text annotation, it is a `Span`.
- An element of any other type stays what it is. One that nothing is painted in leaves the
  tree as it does with an annotation that is removed.
- Content that a look had marked itself stays its own element's, in the form it is painted
  by, and the look is not marked again.
- A printer's mark is a page artifact (14.8.2.2.2), and so not read as text. What no
  element had is painted unmarked.

**Making an annotation.** `annotate::add(&mut editor, page, &annotation)` writes an
`Annotation`, the type `Page::annotations()` answers with
([document-model](document-model.md)), at the end of a page's `/Annots`, but before a
trap network, which stays the last (12.5.6.21), with the appearance above, and returns
its reference. A constructor makes one with what its
subtype's own table requires: `Annotation::text`, `free_text`, `callout`,
`typewriter`, `line`, `square`, `circle`, `polygon`, `polyline`, `highlight`,
`underline`, `squiggly`, `strike_out`, `caret`, `stamp`, `ink`, `file_attachment`,
`sound`, `redact`, `redact_rect` and `projection`, which are the markup annotations
of 12.5.6. It prints (`/F` 4), and everything else of it is at its table's default
until the caller sets the field that holds it: Table 164's entries and Table 170's,
the subtype's own in `payload`, and what ISO 32000-2 adds to them — `/ca`, `/BM`,
`/Lang`, `/AF`, `/ExData`, and the `/Path` of a polygon, a polyline and an ink
annotation. `Border::solid`, `dashed`, `styled` and `with_corner_radii` make a
border, `AnnotationFlags::with_print` and its nine like set a flag, and
`set_modified` and `set_created` spell a date.

What is written is what was given: it reads back as it was made, over the editor and
from the saved file, and is drawn as its entries say
(`every_subtype_writes_reads_and_draws`). A number is written as it was given; an
entry at its table's default is not written; `/P` names the page; a `/Contents`' own
line ends are written as the carriage returns 12.5.6.2 separates paragraphs by; a
file specification is an object of its own (7.11.3); and a border is a `/BS`, or a
`/Border` where its corners are round or the subtype's table has no `/BS`.

An annotation its own points place — a line, a polygon, a polyline, an ink
annotation, a text markup, a redaction over quadrilaterals — needs no `/Rect` of its
caller's. A `rect` of zeros, which its constructor gives it, is worked out from what
its look draws: that, out to the hundredth of a unit, and a unit more on every side.
One a caller gives is written as it is, and cuts off what is drawn outside it
(12.5.5), but for a text box's, which is widened to hold its callout with `/RD` as
much wider, so that the box stays where it was given.

`annotate::read(&editor, reference)` and `annotate::on_page(&editor, page)` read
annotations as the editor has them, before anything is saved. What a table does not
allow is refused as `AnnotateError::Invalid` with the entry's key, and nothing is
written (`what_a_table_does_not_allow_is_refused`): a required entry left out, or a
reference to nothing (`Fault::Missing`); a number that is not finite (`NotFinite`),
or one the entry has no meaning for, or a count of them (`OutOfRange`); a name its
table does not list, a reference to another type of object, an entry the subtype's
tables do not have (`NotAllowed`); what is another object's to say, as a pop-up's
text is its parent's (`Elsewhere`); and what the model names without reading, which
a copy could not say again (`Unread`). An annotation that was itself read
incompletely is refused whole, and so is one with another subtype's payload.

**An annotation that attaches a file.** 7.11.4 has a file that an annotation attaches to
its page (12.5.6.15) be in the document. `annotate::embed(&mut editor, &EmbeddedFile)`
puts it there, with its size, its type, its dates and its checksum, and answers with the
`FileSpec` that `Annotation::file_attachment` takes; one that names no embedded stream is
refused. The annotation's payload says of the file its name, its description and its
stream, and `Document::embedded_file_data(stream)` extracts it byte for byte, held against
its checksum ([document-model](document-model.md);
`file_attachment_annotations_round_trip`). The document's own files, which `attachments()`
lists, are others. A `FileSpec` that is changed — another name, a description, the stream
of another file — is written as a specification of that annotation's own, with what else
the one before said of the file: its relationship, its item of a collection, the names of
one system. A file outside the document that a producer attached all the same stays as it
is stated until it is given another. A file that the annotation has no more, or that went
with it, is deleted where nothing else in the document has it
(`an_annotations_file_goes_with_it`).

**Rich text.** What a markup annotation says is in its `/RC` with its styles, and what a
field says in its `/RV` (12.7.3.4): XHTML whose elements state a few properties of CSS,
over a default style, `/DS`. `rich_text::RichTextTree::read(rich, default_style)` reads one
into its elements and its texts, each with the `RichTextStyle` that all of it comes to: the
families, the size, the weight, the slope and the width of the letters, their colour, the
edge the lines are set to, how far above its line the text stands, and the lines under, over
and through it (`rich_text_parses_to_its_tree`).

- It is read by the reader of markup, the cascade and the values that a chapter of an
  [EPUB](epub.md) is read by, so what those have beyond the elements and the properties of
  12.7.3.4 is read of a rich text too, a `<u>`, a list or the rules of a `<style>` among it.
  Nothing that it names is fetched.
- The default style is under every other. What nothing says is as CSS has it: twelve points
  of black serif letters, set to where the text starts; and a paragraph has no room round it.
- `font` is every property that it is short for (CSS 2.2 15.8), in the order that 12.7.3.4
  has them, in any that CSS has, and with the size after the family, as some have it.
- An XML declaration says nothing of characters that are known already, and an element in a
  namespace that nobody has, as the standard's own example spells it, is XHTML's.
- A text that is not well-formed XML is read as HTML, so that nothing it says is lost, which
  `RichTextWarning::NotXml` says. A property that is not honoured, or not at the value it
  has, and a declaration that cannot be read are warnings with the property and how many
  times it is declared.

A free text annotation is drawn from its `/RC` and its `/DS`, over what its `/DA` and its
`/Q` have for what neither says ([the design](../design/annotation-looks.md#rich-text)): as
the same XHTML is laid out in its box by `HtmlBox`, and reading as that says
(`rich_free_text_renders_as_its_xhtml`). Its families are looked for among the fonts of the
form's `/DR` before any other. A `/DA` with no size has it be as large as all of it fits
(`a_rich_text_with_no_size_is_as_large_as_its_box_has_it`), and what is past an edge of the
box is cut there. Where it cannot be read or set, or no font at hand has a character of it,
the look is that of its `/Contents`, and the document's warnings say so, and what is not
honoured of one that is shown: `WarningKind::RichText` with a `RichTextFault`
(`a_rich_text_that_cannot_be_set_leaves_the_plain_one`). A line's caption, a dimension's and
a pop-up's window show an `/RC` too, the captions in lines of their own where a plain one
stands (`rich_captions_and_windows_render_as_their_xhtml`,
`a_rich_caption_is_where_a_plain_one_is`). An editor made of `tinker_pdf_cos` alone reads no
markup, and draws `/Contents`; a build without the feature `html`
([architecture](../architecture.md), *What a build leaves out*) has nothing to set it by, and
does the same with `RichTextFault::Unset` said of each
(`a_rich_text_that_is_not_set_shows_the_plain_one`).

**Changing an annotation.** `annotate::update(&mut editor, reference, &annotation)`
writes an annotation that was read and changed over the one it was, whether the file
had it or the editor made it. Its points are lists to add to, change and clear —
`Annotation::vertices_mut`, `strokes_mut`, `path_mut`, `quads_mut` and `callout_mut` —
as are its line endings (`endings_mut`), and the rest of it is fields: the border, the
colours, the opacities, the intent, the blend mode it is painted in, the optional
content it belongs to. `move_by` moves everything that says where it is, `turn` and
`turn_about` turn it, and a markup annotation is made one of another subtype by its
`kind` and `payload`. One its page holds in place is given an object of its own by
`annotate::reference_of(&mut editor, page, index)`, since that is what a change needs.
Each edit re-reads as it was written and is drawn as an annotation made so is
(`geometry_and_looks_edit`).

A change says what it changes and nothing else: an entry the model does not hold, one
that could not be read, one that is wrong and was left so, and a number as the file
spells it are what they were (`what_an_edit_says_nothing_of_stays_as_it_stands`). What
is changed is held to the tables as in an annotation that is made, so that what a
table requires cannot be cleared, and nothing is written on an error
(`what_an_edit_does_not_allow_is_refused`). A `/Rect` that was left alone is worked out
again where the points, the endings, the border, the caption or the callout now go
further or less far, and one that is given is written as it is. An `/RC` that is left as it
was where `/Contents` is given other words is written anew as those words in its default
style, a paragraph a line, so that both say one thing (`new_contents_are_said_richly_too`).
`/M` is the caller's to say with a change. A flag that locks an annotation or makes it read
only is for whoever takes a user's input, and refuses nothing here.

The appearance goes with it. The one this engine drew is drawn again where something
it shows changed, and what an editor draws takes the place of what it drew before, so
that a hundred changes are one look in the file; where nothing did, as where it is moved
whole, it is what it was. A look that the file has is this engine's where drawing it again
over the file, with the faces and the rich text that the editor has, makes the same one.
Somebody else's drawing of an annotation whose dictionary says how it looks stands
for as long as what it shows does — the author, the date, the place can change under
it — and gives way to this engine's once its points, its colour or its text are others.
A picture that no entry describes, a stamp's, a poster's, a watermark's, stands
whatever changes, but for a stamp that is given another name; and a widget's is its
field's value, and is fitted to its `/Rect`.

No entry says that an annotation is turned: the `/Matrix` of its appearance does
(12.5.5), under a `/Rect` that is the upright rectangle round it. `Annotation::turned`
is read from that, whoever drew it — the angle, and the box it is drawn in as it is
before it is turned — and written as that, with `/RD`, which goes round with the box, as
much inside the rectangle as it was inside the box. An appearance somebody else drew is
turned by a form round it, and one that is turned back is itself again. A turned
annotation that is given another `/Rect` fills it as far as its box goes in it at that
angle and in its proportions. What its own points place — a line, a polygon, ink, a mark
on text — is turned by turning those, and a redaction or a link that is all of its
rectangle becomes one over the quadrilateral the rectangle is turned into. A pop-up
window stands upright, and a widget is turned by its field (`/MK /R`, Table 189):
neither turns here, and a turn nothing is drawn to hold is refused.

**Appearances that are out of date.** What `annotate` changes is drawn there and then.
Whoever writes an annotation's objects itself — its dictionary, or a border style, a
colour or a file it refers to, with `DocumentEditor::put` — leaves the appearance as it
was, and `annotate::refresh(&mut editor, page)` draws again those of a page's
annotations that are then out of date, no other, and answers with the annotations they
are of (`the_update_cycle_regenerates_exactly_the_changed`). One is out of date where
the entries its look is drawn from ask for another than they did when it was drawn, was
given or was opened, so nothing has to be told of an edit: a change that is taken back is
none, nor is one of what no look shows, an author or a date, nor a move of the whole of
it. What becomes of the appearance is what `annotate::update` makes of it. An annotation
that was added as a dictionary has its first one drawn; one the file has without an
appearance goes without until it says something else, or until
`annotate::redraw(&mut editor, reference)`, which draws one whether or not there is a
reason to. A look that stands turned is drawn upright once its `/Rect` is written as no
turn of it fills. The fonts a text box is set in are the form's (`/DR`, `/DA`) and no
entry of its own, so a change of those is for `redraw`.

All of it is the editor's until it is saved: the document it edits is as it was opened,
to the byte, and an editor that is dropped leaves nothing behind.

**An annotation shown by a picture.** `annotate::set_appearance(&mut editor, reference,
kind, state, &list)` has an annotation shown by what a display list draws: a page of any
document, as it is seen — the way its `/Rotate` turns it, under the usage and the layers
the list was recorded for, and with the annotations it has there, a 3D one by its normal
appearance as in flattening (`an_annotation_is_shown_by_what_a_list_draws`). It is a form
of the page's own content, text where that is text, and 12.5.5 fits it to `/Rect`, so a
rectangle of the page's proportions keeps them. `AppearanceKind` says when it is shown
(Table 168): `Normal`, `Rollover` while the pointer is over the annotation, `Down` while
a button is held down on it; and `state` in which of the annotation's states, or, for
`None`, whatever that is. A normal appearance is one an annotation cannot be without, so
one that has none is drawn its own beside a rollover or a down one, and
`annotate::remove_appearance` takes any but the last normal one
(`an_annotation_is_shown_by_what_is_done_with_it`,
`what_an_annotation_cannot_be_shown_by_is_refused`). `DocumentEditor` has the same for a
form XObject a caller made (`set_annotation_appearance`), and `Annotation::appearances`
lists what there is.

A picture stands as somebody else's drawing does: moved and turned with its annotation,
a stamp's until the stamp has another name, and a square's until the square has another
colour, border or size, when it is drawn as a square again and its rollover and down
appearances go too (`a_picture_stands_while_it_is_one_of_its_annotation`).

What the list did not show is not in the picture, and is in the file: its content stands
in an optional content group named `Hidden`, which every configuration of the document
has off and locked and which no `/Order` lists. Content that is not to leave with the
file is taken out of the page before a picture is made of it.

**Pop-ups, replies and links.** A pop-up window and the annotation it is of name each
other (12.5.6.14), and it is enough to say it of one: `Annotation::popup_window(parent,
rect)` makes a window for an annotation, `Annotation::parent` and `Annotation::popup`
give one that is there to another, and whichever of the two is written, the other names
it back. Both are on one page, a window is nobody else's and its annotation has no
other, and a window that nobody has any more goes, since one "shall not appear alone".
`Annotation::open_mut` says whether a note or a window is open when its page is first
shown, each of itself (Tables 172 and 183).

`Annotation::reply(to, contents)` answers an annotation (`/IRT`), and an `/RT` of
`Group` makes one a subordinate of the group another is the primary of (12.5.6.2). A
reply is shown with what it answers and not by itself, so it needs no rectangle: it is
written with one of no width and no height at the upper left corner of what it answers,
which has no appearance. One that is given a rectangle has the look of a note, which no
page shows either (below). What an annotation answers is on its page and is neither itself nor below it, and the primary of a group
answers nothing (`what_cannot_be_tied_is_refused`).

`annotate::remove(&mut editor, reference)` takes an annotation off its page and out of
the document with what is there only for it — what answers it, what answers that, and
the window of each — and answers with the references that went
(`popups_replies_and_links_edit`). Only the thread it begins goes: a reply, or a
subordinate of a group, that is removed leaves what it answered and what else does, and
a window leaves its annotation, which then has none. A group is therefore removed by its
primary, and whoever takes a user's cut of any of it passes that. An **orphaned reply**,
one whose `/IRT` refers to nothing because whatever deleted what it answered left it, or
because it was on another page than Table 170 allows, is a comment of its own: it is
read with no `in_reply_to`, and stays (`an_answer_to_nothing_is_a_comment`). In a tagged
document the annotation leaves the structure tree: the `/OBJR` of the element that had
it and its key in the parent tree go, and so does that element where it is an `Annot`, a
`Link` or a `Form` with nothing else in it, and one of those three above it that is then
left with nothing, so that a link's text is still read in its
place (`a_tagged_link_leaves_its_text`). The files it attached go with it, by its `/FS`
or its `/AF`, where nothing else has them. What else only the annotation referred to and
this editor did not draw — the appearance it came with, a sound — is left out by a save
that collects garbage. A form's widget is its field's, and is refused.
`annotate::remove_from(&mut editor, &which)` does the same for several annotations of one
page or of many at once, each by its place in its page's list, so that one a page holds in
place goes too, and a page of thousands and the document are read once; it answers with the
places of each list that are gone (`several_annotations_of_a_page_are_removed`).

**Threads and states.** `review::of(&document)` reads what is said of a document: a
`Comment` for each of its markup annotations (12.5.6.2), with its page, its place in that
page's list and the `Annotation` it is. They come thread after thread. A comment that
answers none begins a thread, in the order the pages list those, and is followed by the
replies to it, each with the replies to that before the next, in the order of the list;
`Comment::answers` is the place of the one it is a reply to, and `Comment::depth` how many
are above it. `Review::threads` has them apart, and `Review::replies` those to one comment.
`review::of_page` reads one page, and `review::over(&editor)` and `review::over_page` a
document as it is being edited (`threads_and_states_round_trip`).

What is a part of a comment is not one by itself:

- The subordinates of a group (`/RT /Group`) are its primary's, in `Comment::group`, since
  the text, the author, the dates and the subject of the primary are those of the whole
  group. What is said in reply to one of them is a reply to the comment.
- A text annotation that answers a comment and has a `/State` of one of the two models
  (Table 171: `Marked` and `Unmarked`; `None`, `Accepted`, `Rejected`, `Cancelled` and
  `Completed`) says that a user set the comment to that state: a `StateChange`, in
  `Comment::changes`. One that answers another such note, as 12.5.6.3 has a user's next
  change written, is of the comment that one is of, and a reply to a note is a reply to its
  comment. A state named without its model is of the model that has it, and a model without
  a state is at its default. A note whose state neither model has is a reply
  (`a_note_that_changes_nothing_is_a_comment`).

**A user's latest state** is the one that `Comment::states` and `Comment::state_of(user,
model)` have. The notes of one user and one model are gone through in the order their page
lists them, and each takes the place of the one before, unless it has a date and that is
earlier than one already come by: so the latest date decides, and the order in the file
where dates are the same or one is missing
(`the_latest_change_is_by_date_and_then_by_place`). A note's date is its `/M`, or its
`/CreationDate` where that is no date, and dates are compared as moments: with the offset
each states, and one that states none as Universal Time (7.9.4; `Date::unix_seconds`). A
user who has set none has the comment in the default state of either model.

`review::set_state(&mut editor, comment, user, state, date)` has a user set one: it adds a
text annotation without a look that answers the user's last note of that model, or else the
comment, and says the state, who and when. A date before one of that user's by the same
model is refused, since the state would not be the latest, and so is a state of a link, a
widget, a window or such a note (`a_state_that_cannot_be_set_is_refused`).

**What answers what** is read once for whatever draws a page and whatever reads its
comments (`tinker_pdf_cos::answers`), so that every comment is either drawn by itself or in
the thread of one that is. An `/IRT` has to name a markup annotation that the same page
lists: one that names nothing there, a link or a widget is a comment that begins its own
thread, and of annotations that answer each other in a ring the first in the list does.

**A page draws no reply** (Table 170: "Conforming readers shall not display replies to an
annotation individually but together in the form of threaded comments"), whatever its `/F`
and its look are, state notes among them: not a render, a display list or `to_svg`, not
`Page::images` or a page placed on another; `Page::render_annotation` and
`Page::annotation_text` say `NotDrawn::Reply`; and a flattening takes it with what it
answers. A subordinate of a group is drawn as any annotation is, and so is what answers
nothing on its page (`a_reply_is_drawn_in_its_thread_alone`). A redaction still cuts the
look of a reply, as it does that of a hidden annotation: the file has it.

**Some of the comments, in an order**: `Review::select(&filter, &order)` gives those that a
`review::Filter` admits, by their places in `Review::comments`
(`comments_filter_and_sort`). A filter asks who made a comment, an empty name standing for
nobody it names, for a date from a moment on and until one, for what the comment is, for
the states it is in, by whichever user or by one, for its page, and whether it is a reply.
What is left empty asks nothing, a comment with no date is in no span of time, and a group
is whatever its annotations are: a caret and the words it has struck out are found as
either. A comment is in a state where some user has it in that, and in `None` or
`Unmarked`, which every comment begins in, where no user has it in another state of the
model (`Comment::is_in`).

An order is a list of `SortBy`: by page, by author, letter for letter, by date, by the name
of the `/Subtype`, or by the state of a model that a comment was put in last, whoever did
(`Comment::state`), in the order `State` has them; each from the first or from the last.
What is alike by the first of them is in order by the next, and what is alike by all stays
as the threads have it. A comment that names nobody or has no date comes last either way.

**Their spelling** is checked with that of a form's fields, by a dictionary of the host's
and by the same rules ([forms](forms.md)): `spelling::of(&document, &dictionary)` and
`spelling::over(&editor, &dictionary)` go through the comments of a document, and
`spelling::of_page` and `spelling::over_page` through those of a page. A `Place::Comment`
names the page, which of its annotations the comment is, and which of its texts has the
words: its `/Contents`, or the characters of its `/RC`, each paragraph of which ends with a
line feed, and a word that several elements have parts of is one word. Each is asked for in
the language of its annotation, where that states one
(`comments_flag_exactly_the_planted_misspellings`).

**A summary of the comments**: `review::Summary::insert(&mut editor, index)` sets the
comments a document has on pages of its own, and puts those before page `index` or after the
last (`the_summary_lists_every_comment_once`). Every comment is in it once, thread after
thread, a reply under what it answers and `indent` points further in, never past the middle.

- Above what a comment says stands a line about it: its page, by its label or, where the
  document has none, by its number with the pages of the summary counted; who made it; when,
  as ISO 8601 writes a date, in the zone that it states; and what it is about (`/Subj`) or,
  for one that begins a thread and does not say, the name of its `/Subtype`.
- Below it stand the states that users have set it to, `Ada: Accepted`, but for the one that
  every comment begins in.
- All of that is a link to the comment that begins the thread, its upper left corner at that
  of the window however its page is turned: a page shows no reply by itself.

`Summary`'s fields say what each is set in, what stands above the first, how large the pages
are and how much of them is free, and what a page, a kind and a state are called.
`Summary::filter` and `Summary::order` are those of `Review::select`: a thread is listed
where the filter admits a comment of it, and then all of it is, in the order that the
comments that begin the threads are in
(`a_summary_is_of_the_threads_and_in_the_order_asked_for`). A comment that a page has no
more room for starts the next, and one longer than a page is broken between its lines, a
link on each part (`a_long_summary_goes_on_from_page_to_page`). In a document that reads
from right to left the comments start at the right. In a tagged one the summary is a list
(`L`), the replies to a comment a list of their own in its item, and in one that claims to
be PDF/A it is drawn as that allows or refused. `SummaryError` says why there is none, and
`InsertedSummary` which pages it is on, how many comments they have, the characters no font
had, and the first page that a review had no room for.

**Comments brought into a newer version**: `review::migrate(&old, &mut editor)` puts the
comments of `old` into the document of the editor, a newer version of it, each where the
text it is on is there (`comments_follow_their_text`). The two are compared as
`Document::compare_text` compares them ([content-and-text](content-and-text.md),
"Comparing two documents"), so a comment goes with its text down the page, to another page
and to another place of the document.

- **A text markup** is put over its words as the new version sets them, a quadrilateral for
  each line, and over what was put in between two of them. A part of a word that is marked
  stays that part (`a_part_of_a_word_and_a_word_put_right`).
- **A square, a circle and a redaction of a rectangle** are drawn as far round the words
  whose middles are in them as they were. Where the new version has those apart, they are
  drawn round the most of them that are together on one page.
- **Anything else** is moved with the nearest word that it is over, a text box with a
  callout, and a line with an ending at one of its ends, with the one they point at. What is
  over none is moved with the nearest word there still is of the block it is beside, and
  stays as far from the side of that as it was; beside a paragraph that was written anew it
  stays beside what is written there now
  (`a_comment_beside_text_that_is_written_anew_stays_there`). An icon, a window, a stamp and
  a text box that were all on their page are kept on it
  (`comments_of_every_kind_go_with_their_text`).
- **Where its lines run another way** in the new version a comment is turned with them, by
  quarters. An icon and a window stand upright beside them (`a_comment_turns_with_its_text`).
- **On a page that is a drawing** a comment goes with the page. That is the one with the
  title that it alone had, which a running head or a page number says nothing of
  (`a_drawing_is_known_by_its_title`). A page with no text at all is the one that is as far
  among such pages between two that both versions are known to have; where the two do not
  have as many of them there, the comment is `Migrated::NoText`, and is not put anywhere
  (`a_comment_on_a_page_without_text_keeps_its_place`).

A title, a label or another block of fewer than four words that each version has once is
followed wherever it stands, though the comparison says no more than that others are in its
place. A comment on words that others were put in the place of is on those, and `whole` in
its `Migrated::Placed` says that not all of its text is there, as it does of one beside a
block that half the words of are gone. One that the new version has nothing of the text of is
`Migrated::Deleted`: reported, and not put anywhere. A thread stays
together, on one page: the comment that begins it with its window, the subordinates of its
group, the replies and the notes of its states. A subordinate that marks text which is gone
is left behind, and what answered it answers the comment (`a_thread_is_brought_whole`). A
comment on a view of a 3D annotation (13.6.6) is `Migrated::Artwork`, for a comparison of
text says nothing of it, and one that cannot be written where it goes is
`Migrated::Refused` with its thread; neither is put anywhere
(`a_comment_that_cannot_be_brought_is_reported`).

A comment is brought with all it has, but for where it is: who made it and when, what it
says, how it looks, what is attached to it and its layer, which is the new version's of that
name where there is one (`a_comment_stays_on_its_layer`). One that the new version has
already is left as it is there, and is given the replies and the states that it has not, so
the same comments brought again change nothing (`comments_that_are_there_are_left`). A
comment is the same by its name (`/NM`), its kind, its author and its `/CreationDate`, and
one without a name by all of what it says and its place.
Comments that go to another copy of the same version, without the document that they were
made in, travel in a file of form data ([forms](forms.md), "Exchanging annotations").

What the comments of one review take is bounded by `MAX_ANNOTATION_BYTES`: their text, a
kilobyte for each annotation read and 32 bytes for each that is listed. A page the rest
does not do for is not read, nor any after it, and `Review::unread` names it;
`review::of_page` reads each by itself
(`a_page_that_the_budget_does_not_do_for_is_not_read`). To check their spelling is to read
the rich texts that are streams as well, within the same bound again, and
`Spelling::unread` names the first page that is not checked.

A link is `Annotation::link(rect)`, which draws no border and is live over its
quadrilaterals where it is given some (`quads_mut`). `annotate::add_link` adds one that
goes to a `Target` — a page and a view of it, a named destination or a URI, an IRI as
the URI it stands for — and `annotate::set_link_target` sends one elsewhere: `/Dest` or
`/A` says where, one of them (12.5.6.5), and nothing is left of what it had. A page there
is not, a name no destination has and a target that is no IRI are refused, and so is a
link given to `annotate::add`, which would go nowhere.

**Annotation looks.** What each reads from its dictionary; the looks themselves are
stated in [annotation-looks](../design/annotation-looks.md):

- **Icons** — `Text` (12.5.6.4), `FileAttachment` (12.5.6.15) and `Sound`
  (12.5.6.16): the one `/Name` names, of Table 172's seven, Table 184's four and
  Table 185's two, and the entry's default — `Note`, `PushPin`, `Speaker` —
  where it names none or one of a producer's own; and `Projection` (ISO
  32000-2 12.5.6.24), which has one, a cube over a dimension line. Its body is
  `/C`: a yellow, a steel blue or a green without one, and nothing where it is
  empty. It is drawn in the largest square `/Rect` has room for, its outline
  black and its marks in black or white, whichever shows on the body; the note
  fills `/Rect` whatever its shape.
- **`Stamp`** (12.5.6.12): the words of its `/Name`, lettered in capitals inside
  a double frame the size of `/Rect`, all in `/C` — a deep red without one, and
  no stamp for an empty one. The standard's fourteen names and any of a
  producer's own are read the same way: `ForPublicRelease` says
  `FOR PUBLIC RELEASE`. The letters are paths, so a stamp reads the same with no
  fonts. An **image stamp** (ISO 32000-2's `/IT /StampImage`) is its image,
  which no entry of the dictionary names, so it has a door of its own:
  `add_image(&ImageData)` writes an image XObject in the editor, by the writer
  `DocumentBuilder::add_image` uses and with its refusals, and
  `add_image_stamp(page, annotation, image)` adds the stamp drawn from it, as
  large as fits `/Rect` in the image's proportions, over `/C` where there is one.
- **`Popup`** (12.5.6.14): a window the size of `/Rect` with its parent's `/T`
  and `/M` in a bar of its parent's `/C`, and its parent's `/Contents` under it,
  or its own entries where it has no parent. The clause has a pop-up have no
  appearance stream, so `add_annotation` gives it no `/AP`;
  `add_popup_window(popup)` adds the window to the document as a form XObject,
  which `stamp` puts on a page, and `appearance::synthesize` hands it back
  without touching the document. A window reads no `/CA`, which Table 170 keeps
  from it.
- **`Watermark`** (12.5.6.22): its `/Contents`, a line for each of the text's
  own, along the diagonal of `/Rect` and as large as goes inside it, in `/C` or
  a light grey. `/FixedPrint` changes nothing in the appearance.
- **`Redact`** (12.5.6.23): two appearances, one for each of a redaction's
  lives. `/N` is the mark, each region — each of `/QuadPoints`, or `/Rect` —
  outlined and crossed in `/C` or a red, and nothing filled, so what would be
  removed is still there to read. `/R` is the overlay, what stands in its place
  once it is removed: `/RO`, or each region filled with `/IC` and `/OverlayText`
  set along it in `/DA`'s font, size and colour by `/Q`, over and over until the
  region is full under `/Repeat`. A redaction whose entries leave its regions
  bare has no `/R`. `appearance::redaction_overlay(doc, redaction, rect)` draws
  the overlay for a rectangle and any dictionary with a redaction's entries,
  whether or not a page has the annotation, and hands it back as a `Drawn`: the
  form, and the objects it brings with it, such as a font it embeds, which
  `DocumentEditor::add_drawn` adds to a document. Marking is not removing: the
  content goes by `redact::apply` (below).
- **Posters** — what stands where a medium would play, on a ground of `/C`, or a
  dark slate, with a black border at `/BS`'s or `/Border`'s width, and a mark in
  the middle that says what plays: a triangle in a ring, a speaker or a cube.
  **`Movie`** (12.5.6.17) is the image its movie dictionary's `/Poster` is, in
  `/Aspect`'s proportions and turned by `/Rotate`, where that is an image; a
  poster to be taken out of the movie file is not read, and is the mark.
  **`Screen`** (12.5.6.18) is its `/MK`'s icon (`/I`) as its icon fit (`/IF`)
  places it, turned by `/R`, over `/BG` and in a border of `/BC`, and the mark
  where it has no icon. **`3D`** (13.6.2) is a cube in its view box (`/3DB`), on
  the background of the view it opens with — `/3DV`, the artwork's own default,
  or its first — and draws none of the model. **`RichMedia`** (ISO 32000-2
  13.7.2) is the mark of the configuration its activation names, or of the
  first.
- **Cloudy borders** (12.5.4 Table 167): the border of a `Square`, a `Circle`, a
  `Polygon` and a `FreeText` box whose `/BE` has `/S /C` is the outside of a row
  of discs along its outline, five units in radius for each unit of `/I`, at the
  width and the dash the border has without it, and the inside is filled out to
  them. The outline is where `/RD` or the vertices put it, drawn in where a
  scallop would leave `/Rect`. An outline that crosses itself, or turns inwards,
  has a cloud round all it encloses. A `/BE` with no intensity is no effect.
- **Border styles** (12.5.4 Tables 164 and 166), on a `Square`, a `Circle`, a
  `FreeText` box and a poster: `/BS`'s `/S /B` and `/I` add a band inside the
  border, lit above and to the left or below and to the right, in shades of the
  fill; `/U` is one line along the foot in place of the border; and a `/Border`'s
  radii round a box's corners. A border of no width is none, so a square or a
  circle with one and with no fill is given no appearance. What is drawn along its
  own points — a `Line`, a `Polygon`, a `PolyLine`, an `Ink` path — takes the
  width and the dash alone, which are all its table has it read.
- **A line's caption** (12.5.6.7 Table 175): under `/Cap true`, the lines of a
  `Line`'s `/Contents`, turned with it and reading from left to right whichever
  way it was drawn, or up an upright one. `/CP /Inline` breaks the line round
  them and `/Top` stands them on it, as a caption too long for the line stands
  whatever `/CP` says; `/CO` moves them along the line and across it. They are in
  the annotation's `/DA`'s size and colour where it has one, and nine units high
  in the line's colour where it has none. `/Rect` holds what is shown of a caption
  as it does of an ending: one drawn past it is cut there. A caption with text
  nothing at hand draws is left out and the line is drawn whole.
- **A dimension's caption** (12.5.6.9 Table 178): the `/Contents` of a `PolyLine`
  whose `/IT` is `/PolyLineDimension`, on top of its longest side and clear of a
  curved one, and of a `Polygon` whose `/IT` is `/PolygonDimension`, level in the
  middle of the shape, in the `/DA`'s size and colour or in one that shows on the
  interior. One nothing at hand draws leaves the shape as it is without.
- **A caret's paragraph symbol** (12.5.6.11 Table 180's `/Sy /P`): a ¶ drawn as a
  path, in the caret's colour, standing at half the height of the caret's box in
  the quarter to the right of its spike.
- **`PrinterMark`** (12.5.6.20): ink on the sheet for the press, so `/C` is not
  read. `/MN` names a `ColorBar`, eleven patches of process colours along
  `/Rect`; a `RegistrationTarget`, a ring and a cross in the `All` colorant and
  so on every plate, which a mark with no name is too; or a mark of a producer's
  own, whose words are lettered in that colorant.

A window, a watermark, an overlay and a caption are text in a font, which 12.5.6
gives only the overlay a `/DA` to name: the annotation's `/DA` where it has one,
the face the form's `/DA` names where it has none, and Helvetica where neither
names one. What that font does not draw is in the next that does, as a free text
annotation's is.

**Faces of the caller's.** `DocumentEditor::set_stand_ins(faces)` gives an editor
faces for the text of the annotations it draws, and of a field's rich text: a
`StandIns` is asked for the characters nothing of the document's and no standard text
face draws, with the text they are in, its language, and how the font asked for is cut
(`StandInAsked`), and answers with a program and its name (`StandIn`), whose drawn
glyphs are embedded with the appearance. A field's plain value asks for none
([forms](forms.md)). A function of that signature is a `StandIns`
(`a_function_lends_as_a_type_does`). An editor from `Document::editor()` has the faces the build
carries — in a `bundled-fonts` build the three text families and the regions', and
with `fallback-*` the scripts' and the symbols' — and one made without them, or
given none, has the fonts a reader has and no more. A face a `FontProvider` lends a
render is not embedded: nothing says a file may carry it.

**Redaction.** The whole point is that the content is *gone*, not covered —
a black rectangle over text leaves the text in the stream for any extractor
to find. `redact::apply(&mut editor, page, &[Redaction { area, mark }])`
rewrites the content itself: every text-showing operator whose
glyphs fall inside a redaction rectangle has those glyphs removed and is
re-emitted with a displacement in their place, so surviving text keeps its
position. It is a filter over the stream's operators, on the pipeline above, and
writes every one of them anew through
the token writer ([content and text](content-and-text.md), "Writing tokens
back"), so a name with an escape in it, a string holding a carriage return and
a number all read back as they were
(`an_escaped_name_survives_the_rewrite`,
`a_carriage_return_code_survives_the_rewrite`); and a `TJ` array a cut makes
longer than one operator is handed is written as several, which show the same
(`an_array_a_cut_makes_too_long_is_written_as_several`). The rectangle is given by
any two of its opposite corners
(`a_rectangle_covers_an_image_from_whichever_corner_it_is_given`). `mark` paints
the area black afterwards — cosmetic, because the content is already gone; it
tells a reader something was removed rather than leaving a gap that reads as if
nothing was there. It is painted in the graphics state the page begins in and
outside everything its content opens, so that it stands over the area whatever the
content leaves behind it, a space of its own, a clip or a layer that is off
(`marks_are_drawn_whatever_the_content_leaves_behind`), as an artifact (14.8.2.2)
and as far as the page's media box goes.

*Which glyphs a rectangle covers* needs the whole `Tm` and
`cm` matrices, not a translation — a scaled or rotated run measured as a
translation cuts the wrong glyphs, which is the worst failure a redaction
can have because it looks like it worked. Both matrices are carried whole,
so a rotated or skewed run is **cut along its own baseline**: the glyph box
is a parallelogram in page space and whether it meets the rectangle is a
separating-axis test rather than a comparison of two intervals, while the
replacement displacement needs no frame of its own, because 9.4.3 already
measures a `TJ` number in unscaled text space — the run's own frame — and
the gap a removed glyph leaves therefore rotates with the run for free. The
surviving sub-runs keep the original text matrix untouched; giving each a
fresh `Tm` at its own origin is the answer that looks plausible on screen
and is wrong four ways, which `emit_array`'s doc comment sets out. A
**vertical** run (9.7.4.3) is cut down its own column by the same test: the
pen walks text-space y by `/W2`'s `w1` (signed, and with no horizontal scale
in it), the glyph box is the horizontal one stood on end where the
position vector puts the glyph — `-v_x` to `w0 - v_x` across, and along the
column the glyph's cell joined with the default cell measured from its
horizontal origin `v_y` below the pen, where the interpreter draws it — and
a `TJ` number or a removed glyph's gap displaces along y in thousandths of
`Tfs` alone (`redact.rs`'s `vertical_runs` module, against an `Identity-V`
font whose `/W2` gives one glyph a different advance, so a gap of the wrong
length would move every glyph after it). A **Type 3** run is measured in the
font's own glyph space
(9.6.5): the advance is the horizontal component of the width carried
through `/FontMatrix` (`w0 · a`, what the interpreter advances by), and the
glyph box is a glyph-space rectangle — `0` to `w0` along, the `/FontBBox`
height joined with one em across — carried through all six numbers of the
matrix, so a scaled, skewed, rotated or translated glyph space is cut where
its procedures draw (`type3_glyph_space`, where the skewed and rotated
fixtures each name the neighbour an upright box would cut).
A glyph
the rectangle covers only *partly* is removed, because a content stream can
show a glyph or not show it and only one of those two can leak. One that it only
touches stays, and so does one that it reaches into by no more than the rounding of the sums
that say where the two end: the box that the text of a page gives for a glyph covers that glyph
and neither of its neighbours (`the_box_of_a_glyph_covers_that_glyph_alone`). An operator that
the renderer passes over moves nothing here either — a `cm`, a `Td` or a `Tf` short of an
operand, a transform that is no number any more, a `q` past those that are held open —
so what is measured is where the text is drawn
(`an_operator_that_does_nothing_moves_nothing`,
`a_state_is_saved_as_the_renderer_saves_it`).

*The page is
read as the editor has it* — its place in the editor's page order, its
content as the editor now holds it, and `/Resources` inherited through the
page tree when the page has none (7.7.3.4; `redact.rs`'s `editor_reads`
module: a second redaction of a page, a moved page and inherited resources,
one test each). Its
**fonts** are read through the editor too: every object a
font reaches — dictionary, descriptor, widths, encoding, CMaps, a Type 3
face's procedures and resources — through `cos::font::from_resources_in`, the
font loader generic over `Resolve`, so a run in a font only the editor
holds (a page `import_page` copied in, a font object a caller wrote) is
measured and cut
(`a_run_in_a_font_only_the_editor_holds_is_cut`). A font a `gs` selects by
reference (8.4.5's `/Font [font size]`) is the pen's font as a `Tf`'s is, and
the scan reads its Type 3 face's procedures as at a `Tf`, whether the scope's
`/Font` names the object or not, so text the renderer draws in it is text the
redaction measures (`text_whose_font_gs_set_is_redacted_as_tf_text`).

*Everything the page draws is cut, wherever it says it.* **Form XObjects** are
followed, each
resolving names against its own `/Resources` (8.10.1), because forms are how
most producers place repeated content and a redaction driven straight
through one would leave the secret in the form — to at least the sixteen
levels of nesting the interpreter draws
(`text_as_deep_in_forms_as_the_renderer_draws_is_redacted`, and
`the_renderer_draws_no_deeper_than_the_walk_measures`, which pins the
two limits together). A form begins in the graphics state at its `Do`, so a
spacing, a scale, a rise, a leading, a font or a text matrix that is in force there
moves what it shows until it sets its own, and it is measured in that state
(`what_is_drawn_is_cut_in_the_state_it_is_drawn_in`), a glyph's procedure in the one
that shows the glyph
(`a_procedure_is_measured_in_the_state_that_shows_its_glyph`); one that is drawn twice
at one place in two states, or in two scopes that lend it their names, is cut in each
(`a_form_drawn_in_two_states_in_one_place_is_cut_in_each`,
`a_form_without_resources_is_cut_in_each_scope_that_draws_it`). The group of a
**soft mask** (11.6.5.2) is a form drawn at
the `gs` that sets its state, and is measured there
(`a_soft_mask_group_is_measured_where_its_gs_places_it`). The **cell of a tiling
pattern** is measured at every tile of its lattice under a rectangle, the
lattice anchored where 8.7.2 has it and to the page's own space, where another
reader may
(`a_cell_a_form_paints_with_is_measured_in_the_forms_space_too`), and so is what
it draws: a form, an image, a mask's group and another cell, to the depth the
renderer draws cells in cells. An **annotation's
appearance** (12.5.5) is a form the page draws over itself, and is cut as
one: every appearance an annotation on the page can show — each of `/N`,
`/R` and `/D`, every state of each whatever `/AS` selects, and a hidden
annotation's too — is a placement of its form at the transform the renderer
draws it with, the `/BBox` carried through the form's `/Matrix` and fitted
onto `/Rect`, each read by the function the renderer reads it by. One that brings
no `/Resources` names its fonts, and what it draws, in the page's, as it is drawn
(`an_appearance_without_resources_is_measured_in_the_pages`). An
annotation that stays upright on a page that is shown turned (`/NoRotate`) is
seen turned about the upper left corner of its `/Rect`, and its appearance
loses what a rectangle covers there and what one covers where `/Rect` puts it,
as a viewer that does not read the flag shows it
(`an_appearance_that_stays_upright_is_cut_where_it_is_seen`). One that keeps
its size however far a viewer zooms (`/NoZoom`) is seen at every size of the page's
about that corner, and loses what a rectangle covers at **any** zoom: all of it that
lies in the direction the rectangle is in from the corner, however far off that is, and
the whole of it where the rectangle is over the corner itself, into which it shrinks as
a viewer zooms in. A sticky note is both, whatever its flags say (12.5.6.4)
(`an_appearance_that_keeps_its_size_is_cut_where_any_zoom_shows_it`). The annotation is
rewritten rather than removed
(`redact.rs`'s `appearance_streams`, every test
read back flattened, by extraction, and by ink).

*Words can be a clip* (9.3.6), through which what is painted after them is seen and nothing
else of it. Where every glyph of a text object goes that was one, a clip that lets nothing
be seen is written in their place, since without it all of that would be seen
(`a_clip_of_words_that_went_lets_nothing_be_seen`).

*A stream drawn at several places is cut exactly at each.* Every placement is
measured against the stream as
it was, and each distinct outcome gets a stream of its own — a copy of the
form cut in that placement's frame, which the placement's `Do` is pointed at
through a fresh resource name (`Rd` and the copy's object number) in a
resources dictionary of the page's, or of the enclosing copy's, own; a mask's
group through a copy of the graphics state that sets it, and an annotation's
appearance through an `/AP` of its own, since a shared `/AP` dictionary draws for
the others too. Each
copy is recorded as a copy of the form (`DocumentEditor::record_copy`), so a
save's reader counts what a damaged form's dictionary carries into its
copies as the form's (`docs/design/validate-on-save.md`). A form
drawn inside a copied form is decided first, because a form whose `Do` names
a copy is itself a different outcome. Placements that cut the same share one
stream, and a form nothing was cut from is not written at all. A rewritten form is
written
back as plain operators with the encoding keys of its dictionary dropped
(`/Filter`, `/DecodeParms`, `/DL` and the external-file keys;
`a_compressed_form_is_written_back_as_a_stream_that_decodes`, which holds
the saved file to the strict validator). The
guard that stops a self-referential form recursing is keyed by the transform, and by
what the stream goes by of the state it begins in (`redact/state.rs`),
as well as by the object — bitwise and not by tolerance, because two
transforms an ulp apart are two placements and calling them one is a
decision not to cut — and what bounds the walk is a cap on placements per
form (`MAX_PLACEMENTS`) rather than any comparison of floats. A form that
draws itself, directly or through another, and one placed past the cap are
cut for all their placements at once, in one stream, with
everything they draw, and `RedactionWarning::RepeatedForm` names the
widened cut (`a_form_whose_placements_are_cut_differently_is_cut_exactly_at_each`,
and the tests beside it in `redact.rs`'s `tests`). The subsetter walks the
editor's view, where the copies resolve, so a glyph drawn only in a copy
stays in the program (`subset.rs`'s `redacted_copies`).

*What another page draws is left to it.* A redaction of one page redacts that page
and no other. A content stream two pages name, one that is drawn as a form as
well, a form, a mask's group or a cell that anything else **draws** — another page,
a form, a pattern or an annotation appearance there, a Type 3 glyph's procedure
anywhere — keeps its words for that, and the redacted page draws a copy without
them; a page object that stands at two places in the page tree is parted, and the
place that was asked for is redacted. So words two pages draw through one stream
are gone from the file **once both pages are redacted**, and a stream nothing draws
any more is not left in it (`redact/shares.rs`'s tests). Drawn
rather than named, because one `/Resources` shared by every page names every
form, and counting that would leave covered text in a stream with nothing drawing
it. That read
(`drawers.rs`) is made once for all the pages of an editor that are redacted one
after another, and only when such a form arises
(`redact.rs`'s `forms_elsewhere`, a page two that draws the form directly,
through a form of its own, as an annotation's appearance, from a glyph
procedure and from a pattern's cell, and one whose resources only name it). It
reads the tokens of every stream the pages reach, at any depth, and a stream
that brings no resources in the scope of everything that runs it (8.10.1),
since one name is another form in each
(`a_form_another_page_draws_through_one_without_resources_is_left_whole`).
What it may read over again that way is bounded, `MAX_READ_AGAIN`; past it a
form no drawer was found of is cut in place, for whatever draws it, and named
`RepeatedForm`
(`a_form_whose_drawers_were_not_all_read_is_cut_in_place_and_named`). An image that goes
whole is the exception: it is scrubbed for everything that draws it.

*An image goes whole, or loses what is under the rectangles*, as
`RedactionOptions::images` says. With `ImageMode::Remove`, which `redact::apply` does, one
that a rectangle touches is scrubbed to a blank sample, an inline image (8.9.7) as much as
an XObject, and a stencil mask to a stencil sample that paints nothing. An
inline image the rectangles do not touch is written back byte for byte
(`an_inline_image_is_carried_through_a_rewrite_byte_for_byte`,
`an_inline_image_under_a_redaction_is_scrubbed`). One a **form** or an
appearance draws is scrubbed the same way
(`an_inline_image_a_form_draws_under_a_redaction_is_scrubbed`).
An image already blank is not counted again. What an image names beside its samples goes
with them where nothing else names it: the mask, which has its outline, its other sizes,
the shapes that its coder keeps apart, and what another writer has said of it
(`what_a_scrubbed_image_was_drawn_with_goes_too`). One that was masked hides nothing of
what is behind it once it is scrubbed (`a_scrubbed_image_that_was_masked_hides_nothing`).

`ImageMode::Blank` blanks every sample that any of a rectangle is over, wherever the image
stands, turned or skewed, and leaves every other as it was
(`blanked_samples_are_the_fill_and_the_rest_unchanged`). A blank sample is white in the
image's own space, or of no ink, whatever its `/Decode` makes of the numbers, a palette's
is its lightest entry, and a stencil's paints nothing. What masks the image, an `/SMask` or
a stencil, is blanked with it in a size of its own, so that nothing is seen through it
there; one that lets the same be seen everywhere says nothing, and stays
(`what_masks_an_image_is_blanked_with_it`). The image is written without loss, whatever
codec it came in: another pass through a lossy one would change what no rectangle covers.
So it can take more room than it did.

Each place that draws an image loses what is under the rectangles there: places that lose
something else draw copies, and what another page draws stays as it was
(`an_image_is_blanked_at_each_place_alone`). One that more is asked of than is held, more
outcomes than `MAX_PLACEMENTS` or copies past `MAX_FORM_COPY_BYTES` at a byte a pixel, is
blanked for all its places at once, and so is one in the cell of a pattern, for every tile
runs that; `RepeatedForm` names both (`an_image_in_a_cell_is_blanked_for_every_tile`). An
image goes whole, and `WholeImage` names it, where its samples or those of its mask cannot
be read, or where no stream of samples says what its codec does, as of colours that are
multiplied by an opacity already (`an_image_that_cannot_be_read_goes_whole_and_is_named`).
An inline image is blanked where it is written
(`an_inline_image_is_blanked_where_it_is_covered`).

`ImageMode::RemoveUnlessInvisible` scrubs an image whole as well, and only where a rectangle
covers any of it that can be seen: one that is covered no further than it is clipped away
stays, and so does one that is turned and stands beside the rectangles, though the box around
it does not (`each_image_mode_keeps_its_survivors`). So what a clip hides under a rectangle
stays in the file, for whoever takes the image out of it. What can be seen is told by the box
around each clip, which can be more than the clip lets be seen and never less, and an image
behind another thing, or painted without opacity, is taken to be seen. One that a form draws
goes where any place that draws the form shows it
(`an_image_is_seen_where_any_place_shows_it`). `ImageMode::Keep` looks at none, so a picture
of words stays in the file as it was, under a mark as well.

*A caller can ask for less.* `redact::apply_with` takes `RedactionOptions`, whose every
mode removes unless something is asked to stay by its name. With `TextMode::Keep` all of
the text stays, wherever the page draws it, and no run is said to be left whole: the
marks are drawn, and the words under them are searched for, copied and read out of the
file as before, which is a page that is marked and not one that is redacted
(`text_none_marks_only`).

`TextMode::Invisible` takes out that text alone which is drawn and not seen, in text
rendering mode 3 (9.3.6): it is how a scanned page carries its words, behind its picture.
The page looks as it did, and what can be seen stays, under the rectangles as well
(`only_invisible_text_goes`, `the_invisible_text_of_a_rectangle_goes_alone`). The mode is the
one in the state the words are shown in, wherever that was set, so a form that is drawn in
two of them draws two (`a_word_is_as_invisible_as_the_state_it_is_shown_in`). A whole page is
asked for with `Redaction::everywhere()`, a rectangle that has no end: everything is under
that, so what no place can be told for goes as well and nothing is named, in any of the modes
(`what_has_no_place_goes_from_the_whole_page`,
`a_rectangle_without_an_end_is_over_all_there_is`). Words that something else hides — a picture
over them, a clip, a layer that is off, a colour — are not told from those that are seen, and
stay, and so do the glyphs of a Type 3 font, which are painted in every mode.

*A path goes whole or stays whole.* The bar of a chart, a signature and a word drawn as
the outlines of its letters say what text does, and `RedactionOptions::line_art` says
what becomes of them. `LineArtMode::Covered`, which `redact::apply`
does, removes a path that the rectangles cover together, all of it or all that its clip
lets be seen of it. One that is seen beside them as well — a frame around a word, a rule
through it, the ground of the page — stays, with what of it is under them, and
`RedactionReport::paths_left` counts it. `LineArtMode::Touched` removes every path that a
rectangle touches, with all of it that is seen elsewhere, and `LineArtMode::Keep` none, so
that what is drawn there stays in the file, under a mark as well
(`each_line_art_mode_keeps_its_survivors`). A path is measured as it is painted: a fill
where its rule has it, a stroke as wide as its pen is there, with its joins and its caps
and as if it had no dashes. A shading that `sh` paints is as large as its clip and its
`/BBox` let it be (`a_shading_goes_as_what_is_seen_of_it`). A path that is a clip as well
stays one where it goes, and paints nothing, unless the rectangles cover that whole: a
clip that lets nothing be seen stands in its place then, for the outlines of a word can be
a clip. One that is a plain box stays, and a path that is neither painted nor a clip goes
where a rectangle touches it. What is painted *with* is judged by what is
painted: the paths of a tiling pattern's cell stay, and those of a glyph's procedure that text
shows yet, and in the group of a soft mask, through which what stands beside the rectangles is
painted too, a path goes where they cover it and not where they only touch it
(`a_mask_and_a_pattern_keep_what_shows_beside_the_rectangle`). In an appearance that keeps
its size however far a viewer zooms, text and images are measured at any zoom, and line
art at magnification 1: a word is told from its own place, and a path is told from
nothing, so the icon of a note above a rectangle and to the left of it, which some zoom
shows under it, stays
(`the_icon_of_a_note_is_judged_at_its_own_size`).

*A Type 3 glyph goes whole, and its words with it.* One whose
procedure draws text or an image (9.6.5) is measured through the
procedure, under the transform the interpreter runs it with, because the
procedure can draw far outside the glyph's own box; a use whose procedure
draws under a rectangle is removed whole, as a partly covered glyph is
(`glyph_procedures`, which also follows a procedure into
a form it draws and bounds one that shows its own glyph). So is one that paints under a
rectangle with a pattern whose cell shows text or draws an image, wherever in the cell that
stands: a lattice has no end, and what is seen of it is what is painted with it. A procedure
is measured in the scope that showed the glyph, and
in the font's own `/Resources`, where 9.6.5 puts what it names — each way
round, so a name only one has resolves and one they bind differently is
measured as each binds it (`a_procedure_is_measured_in_the_fonts_own_resources_too`).

The procedure is the font's, and draws the same glyph for every other use, on any page. So
its words go from all of it, and what they looked like stays where text shows the glyph yet:
they become the outlines of their glyphs, as `outline_text` has them, in the procedure and in
copies of the forms, of the groups of masks and of the cells that it draws
(`covered_words_leave_every_procedure_stream`, `what_a_procedure_draws_is_cut`). Those copies
are named in the font's own `/Resources`, which a font that has none is given
(`redact/procedures.rs`). Where no text shows the glyph any more its procedure draws nothing,
`0 0 d0`, and what nothing else draws of all it drew, a form, a group, a cell or an image, is
emptied with it (`a_procedure_is_as_the_text_that_is_left_has_it`). What shows it is found by a
run over everything that the pages draw (`redact/showings.rs`), which is made where such a
glyph went and nowhere else. A procedure of paths, or of an image that is written into it, says
no more than the shape of a letter: it stays, for the subset below to take out.

Some words cannot stay as outlines: those of a face that this build has no outlines for, those
that `outline_text` leaves, and those that come out as two things at two uses, for the text
around them sets what the procedure goes by. They are drawn nowhere from then on, at the uses
that no rectangle covers as well, with all else that the procedure draws as it was, and
`RedactionWarning::LostGlyph` names the font
(`a_glyph_that_is_shown_in_two_ways_loses_its_words`).

*What says it elsewhere goes with it.* What stands under a rectangle may be said beside the
content too, where no rectangle is, and by default a redaction takes that out as well.
`RedactionOptions::leave` (`Residue`) has a switch for each kind of place that a caller has
it leave as it is, `Residue::ALL` has them all, and `RedactionReport::scrubbed` counts what
went. `no_residue_anywhere` has the same words said in each place, and seeks them in every
string, every name and every stream of the file that is written, as each encoding of a text
string spells them, in its revisions and in what a viewer finds in it.

- **`structure`**: the property list of marked content (14.6) that anything went of, be that
  one letter, says no words any more. Its `/ActualText`, `/Alt` and `/E` (14.9) go, and every
  other entry whose value is a string or has one, but the language. Whatever draws in the
  sequence counts: text, a path, an image, a form, a pattern or a mask that something is
  painted with, and the procedure of a glyph, whose own lists say nothing either once its
  words went. So the sequences around it lose theirs too, and so does a marked point that
  stands in it. A list that the resources name, and that a sequence nothing went of names as
  well, is another under a name of its own from then on; one that is a layer (8.11.2) stays
  what it is, for it says nothing of what is in it
  (`what_lost_nothing_says_what_it_said`; `redact/marked.rs`).
  In the structure tree (14.7) the elements that have what went say no words either, nor do
  those they are in: `/ActualText`, `/Alt`, `/E` and `/Phoneme` go, and a `Figure` or a
  `Formula`, which is told by its description, has `[…]` for one. What nothing is left of
  is no element's any more: neither the element nor the tree of the parents (14.7.4.4) has it,
  its marked content is an artifact (14.8.2.2), and an element with nothing left in it goes,
  out of the tree of the identifiers as well. Three kinds stay with nothing in them, for
  without them what is left would be read as something else: the cells and rows of a table
  that something is left of, and the parts of a ruby or a warichu; a heading without which the
  next one would stand more than a level below the one before; and the first element of a tree
  that nothing is left in. So the page passes what it passed of PDF/UA
  (`a_tagged_page_passes_what_it_passed`; `edit/emptied.rs`). What a form draws is an element's
  by the form, so an element loses it only where the form itself is cut, and not where a copy
  of it is drawn in its place, which is no element's.
  Every other list and element of the document says `[…]` for each word that went, whatever
  page or form it is of.
- **`private_data`**: what other programs keep beside the content, for that is made of it: the
  `/PieceInfo` of the page, of the document and of a form that something went of (14.5), the
  page's `/Thumb` (12.3.4), and the file that such a form stands for or is a proof of (`/Ref`
  and `/OPI`; 8.10.4, 14.11.7; `redact/residue.rs`).
- **`annotations`**: one whose `/Rect` is all under the rectangles together goes whole, with
  its window and what answers it, with what the structure tree has of it, and a widget with its
  field where that has no other. So does a link where a rectangle is over any of the regions
  that a click follows it in (12.5.6.5), for it has no words that could be cut. Any other is cut
  as the content is, and stays (`annotations_outside_the_areas_are_unchanged`;
  `redact/annotated.rs`).
- **`annotation_text`**: one that stays and that something went of which it shows says `[…]` for
  its `/Contents` and has no `/RC`, and so does one whose words a viewer writes by itself, a free
  text or the caption of a line without an appearance, where a rectangle is over any of its
  `/Rect`. Every other annotation of the document says `[…]` for each word that went, in its
  `/Contents`, its `/RC`, its `/Subj` and its `/T`.
- **`field_values`**: a field has no value and no default any more where something went of what
  one of its widgets shows, a button none of its captions and icons, and a box is not ticked. The
  value of any other goes that says a word which went, and its choices, its `/TU` and its
  captions say `[…]` for that. A state that a button can be in and that is called by such a word
  has another name from then on, in the values of the field and in what draws it alike
  (`a_button_is_in_the_state_that_it_was_in`). The form in another format, the `/XFA` of it
  (12.7.8), goes whole.
- **`outline`**: the title of a section (12.3.3) says `[…]` for each word that went.
- **`destinations`**: one whose name says a word which went (12.3.2.3) has another name from
  then on, which has `redacteda` and so on for that, wherever it is named: in the tree of the
  names or the catalog's `/Dests`, and in every link, section and action. So whatever went
  there still does (`what_is_called_otherwise_is_found_yet`; `edit/renamed.rs`).
- **`attachments`**: a file that the document has in it (7.11.4) goes whole where it says a word
  which went, for it is not the document's to say less in, and with it what lists it. It is read
  as text in each encoding that has, with its markup and without; an archive by the files in it,
  as the formats of office programs are; and a PDF as this engine reads one
  (`a_file_is_read_for_the_words`; `redact/files.rs`). One that cannot be read whole goes as
  well, and `RedactionWarning::UnreadFile` names it: what it says is not known. So does a text
  of the document, or content that no page draws, which is packed by a filter that there is
  none of (`what_cannot_be_unpacked_goes`). What a file is called and what is said of it has the
  words taken out.
- **`metadata`**: the information of the document (14.3.3) and the metadata of the document and
  of anything in it (14.3.2) say `[…]` for a word that went. A property that a producer has the
  document have and that is called by such a word has another name from then on, in both alike.
- **`other_text`**: whatever else the document leads to: the labels of pages, the names of
  layers, the titles of articles, addresses and scripts, and every string that is of no kind
  that is known, in the trailer as well. Content that no page draws and that shows such a word
  is empty from then on: a form that is only named, the look of an annotation that has no place,
  the page of a template, the procedure of a glyph that no text shows.

What is said on another page, or on none, is told by its words, for no rectangle is there. A
word of two characters or more is one that went once a letter of it did, and so are two that
stood side by side where one of them did and the two tell something, as a first name and a
surname do. It is looked for in any case and with or without its accents, run together with
others in a name as well, and in both halves where a hyphen had parted it at the end of a line.
It goes as soon as no page of the document shows it any more
(`a_word_is_said_as_long_as_a_page_shows_it`; `redact/words.rs`, `redact/elsewhere.rs`). One that
no text showed and that was in the `/ActualText` of something which went is looked for as well
(`a_word_that_stood_for_what_went_goes_elsewhere_too`), but stays for as long as it is in that of
anything which stays, for what is drawn there may look like it
(`a_word_stays_that_something_else_is_said_to_be`). In a name, an address, a script, a file and
in content that no page draws a word counts only where it tells which text it is of: it has three
letters or four digits, and is not one that every text has
(`a_word_that_tells_nothing_is_left_in_a_name`). `TextMode::Keep` and `TextMode::Invisible` leave
the annotations, and all that says words elsewhere, as they are: the words are on the page yet.

Nothing of this is looked at where nothing went, and it is not looked for:

- words that are no text: those that a path draws or a picture shows where no rectangle is, and
  what an attached picture, sound or film has in it;
- the names that a content stream calls its resources by, those of colorants and fonts, the
  types and classes of structure elements, and the keys and names that a producer has in entries
  of its own: a program goes by them, and no reader is shown one;
- what an attached file says in a way of its own, such as the escapes of a rich text format;
- content that no page draws and that has no resources of its own to say what its text is in;
- what no reader comes to in content that nothing went of: a comment, or an operand too many.

*A save that rewrites the file has none of it.* Once anything went, every save of the editor
leaves out the objects that nothing in the document leads to, whatever a caller has left: what
the redaction let go of, and what earlier states of the file had left behind before that
(`what_nothing_reads_goes_with_the_words`). `WriteMode::Rewrite`, the default, writes what the
document is, and neither its earlier revisions nor the streams that its objects were packed in
(`a_rewrite_leaves_what_the_file_was_behind`). `WriteMode::Incremental` appends to the file as
it was (7.5.6): what went is in nothing that a viewer shows of the last revision, and in the file
yet (`an_incremental_save_has_what_went_in_the_file_yet`).

*A redaction can be marked first*, for someone to look over (12.5.6.23). A mark is an
`Annotation` as any other is: `Annotation::redact` makes one over the quadrilaterals of some
text, `Annotation::redact_rect` one over a rectangle, and `annotate` puts it on a page, changes
it and takes it off. It draws each of its regions outlined and crossed in its colour, and fills
none, so what would go is there to be read. Its payload says what is to stand over them once
that is gone: a fill (`/IC`), words and what they are set in (`/OverlayText`, `/DA` and `/Q`),
repeated until they fill each region (`/Repeat`), or a form (`/RO`), which stands for all of
those. `Annotation::set_redaction_codes` has those words be the codes of the reasons, with commas
between, and `Annotation::redaction_codes` reads them again, whatever program wrote them:
`redact::FOIA_CODES` and `redact::PRIVACY_ACT_CODES` have the exemptions of the two laws of the
United States that most of them are of. `redact::marks(&editor, page)` lists the marks of a page
(`marks_round_trip`, `codes_are_the_words_of_a_mark`; `redact/marks.rs`).

`redact::apply_marks(&mut editor, page, &options)` applies them. What each covers — its
quadrilaterals, or its rectangle where it has none — is redacted as `redact::apply_with` does it,
in every way this says. Then what the mark says is to stand there is drawn over it by
`appearance::redaction_overlay`, each a form of its own; one that says nothing of it leaves the
page bare there; and the mark goes, with its window and what answers it
(`applying_marks_equals_direct_redaction_plus_the_overlay`,
`a_mark_goes_with_all_that_is_its_own`). What the overlays say the page says from then on, and it
is no residue (`an_overlay_says_what_it_is_given`); but in a document that marks its content,
where they are artifacts (`what_stands_on_a_tagged_page_is_an_artifact`).

A quadrilateral that is turned is redacted as up to 32 rectangles, a step each, that together
cover all of it and reach no more than a quarter of a unit beyond it where so many are enough. So
of a page that was scanned askew the lines above and below a marked one stay
(`a_mark_that_is_turned_covers_what_it_is_over`), and so they do where a program redacts the quads
of a search by `Redaction::over`. A page's marks come to 4 096 rectangles at most: turned ones are
made of fewer where there are many, and regions that follow one another are taken together where
there are more than that, which the report names (`redact/regions.rs`).

*A page can be left as one image of what it looks like*, where nothing is to be in the file but
what can be seen of it. `redact::flatten_to_image(&document, &mut editor, &pages, dpi)` draws
each page as the editor has it, and so after what was redacted and applied there, and has the
page draw what came of that and nothing else: an image without loss, of a sample for each pixel,
that stands so that the page rendered at that resolution again is the same to the pixel
(`a_flattened_page_is_one_image_and_no_text`). A page of more samples than a stream is read with
(`MAX_DECODED_STREAM`) is drawn at a resolution at which it has no more, and
`RenderWarning::PageScaledDown` says so
(`a_page_has_no_more_pixels_than_its_image_can_be_read_with`). Its annotations go, with the
fields that are on no other page, and so do its elements of the structure tree, its thumbnail,
its metadata and what other programs kept with it. Its boxes stay, its `/Rotate` and its
`/UserUnit`, how it comes on in a presentation, and the articles and the document part it is of
(`nothing_but_the_image_is_left_of_a_page`). In a tagged document the image is an artifact, for
nobody has said what there is to be seen on it
(`a_flattened_page_has_no_element_of_the_structure_tree`). What the rest of the document says of
the page stays, since the page shows it yet: what is to go is redacted first
(`redact/flattened.rs`).

*What cannot be measured is named* in
`RedactionReport::warnings`, because a redaction that silently fails to redact is
worse than one that
refuses: the caller believes the content is gone and distributes the file. Two of
that type's thirteen classes are a run that is left whole, one a stream of more XObjects
than one stream's walk follows and one a mark that is at no place; one is of what a mark was
to say, that is black for it; the others are of more that went than the rectangles
ask for, all of them in the refusal table below.
A warning says that something was not measured, not that it was covered, so
warnings are raised only when there is at least one rectangle to fall under.

The acceptance test is not "does it look right" but two
assertions at once: decompress every stream in the output and assert the
needle bytes are absent, **and** render the redacted page and assert there
is no ink inside the rectangle. A stream check alone would pass a build that
left the glyph in an untouched duplicate stream; an ink check alone would
pass the black-rectangle non-redaction this module exists to refuse. Neither
half is the property.

**Finding what says who somebody is.** `Document::patterns(&options)` and
`Page::patterns(&options)` find the numbers of cards and bank accounts, the numbers a
state gives a person, telephone numbers, e-mail addresses, days and the addresses of
machines in the text of the pages (`crates/tinker-pdf/src/patterns.rs`). Each is a
`PagePattern`: what it is (`PatternKind`), its page, a quad for each line that has some
of it, its text as the page has it, and its value by itself, so that one that is written
in two ways is found to be one. `patterns::find(text, &options)` does the same in a
string, for the value of a field, a note or a title. Nothing is looked up anywhere: what
is found has the shape and the check digits of a number that somebody may have.

*What is read.* A page's text in the order it is read in, block by block and line by
line. A value may go on over the end of a line, which is one more space, and not over the
end of a block. Every space there is is one space, and every dash one dash; digits,
letters and signs in full width are those of ASCII, and a ligature its letters; a soft
hyphen and what else is not seen is passed over. Two spaces, a tab, or a gap wider than
the letters are high part two columns, and no value goes over one.

*What keeps chance matches out.* A character is of one value at most, that of the kind
with the stronger rule: accounts, cards, the numbers of a state, addresses, days,
telephone numbers. A number stands by itself: beside a letter, a digit, or a sign with a
digit behind it, it is part of something longer, and so is one that is written in groups
beside one more group. Then each kind has its own rule.

| Kind | How it is written | What it is held to | Rule from |
| --- | --- | --- | --- |
| `CardNumber` | 13 to 19 digits in one piece, in fours, or 4-6-4, 4-6-5, 6 and the rest, or 8 and the rest; one space or one dash between two groups, the same throughout | the first digits and the length of a scheme's numbers, below; the check digit of Luhn's formula | ISO/IEC 7812-1 and the schemes |
| `Iban` | in one piece, in fours, or, of an account that is all digits, in any groups | a country that has one, its length and its make-up of digits and letters; the check digits, by 97 | ISO 13616-1 and the registry of 13616-2; ISO/IEC 7064 |
| `NationalId` | the forms below | the rule below | below |
| `Email` | a name of letters, digits and `._%+-&=~'`, an `@` and a domain of two parts or more | at most 64 characters and 255; a last part of letters. A line may end after the `@`, a stop or a dash of the domain, as long as what stands before it is no address by itself; one that is broken before its `@` is found from the start of the line on | RFC 5321, 1035 |
| `IpAddress` | four numbers up to 255 with stops, or eight groups of hexadecimal digits with colons, fewer around `::` | no nought before a number. A clause of a standard is four numbers too, so one of them is 0 or more than 30, or a port, the length of a network or the word IP says what it is. Around `::` three groups, or two with a digit | RFC 791, 4291 |
| `Date` | `2024-03-12`, `12.03.2024`, `3/12/24`, `2024年3月12日`; or with the name of the month in English, German, French, Spanish, Italian, Portuguese, Dutch, Swedish, Danish, Norwegian, Polish, Czech or Finnish | a day that the calendar has, from the year 1000 to 2999. Its `value` is `2024-03-12` where one number alone can be the month | — |
| `PhoneNumber` | `+` or `00`, a country's code and groups, with a nought in brackets or without | a code that is assigned; the length and the first digits of its plan, or 10 to 15 digits where the plan is not here | ITU-T E.123, E.164 |
| `PhoneNumber` of `phone_regions` | as the region writes it, below | the length, the first digits and the groups of its plan | the region's plan |

*The numbers of cards* begin with 4 (13, 16 or 19 digits); 2221 to 2720 or 51 to 55 (16);
34 or 37 (15); 300 to 305, 3095, 36, 38 or 39 (14 to 19); and 2200 to 2204, 3528 to 3589,
50, 56 to 69, 81 or 82 (16 to 19).

*The numbers of states.* A rule that lets more than one number in a hundred of its length
through does not tell one from any other number: such a number has to have its name before
it, at most forty characters away in the same block, on the line, above it or in the
column beside. In the forms of the third column the rule is enough.

| `NationalId` | Name it needs | Written, `9` a digit, `A` a letter, `*` either | The rule | Published by |
| --- | --- | --- | --- | --- |
| `AustrianSvnr` | — | `9999 999999`, or in one piece | the fourth digit is the sum of the others by 11, with the weights 3 7 9 5 8 4 2 1 6; the last six are the day of birth | Dachverband der Sozialversicherungsträger |
| `BalticPersonalCode` | — | `99999999999` | the day of birth; the last digit is the sum by 11 with the weights 1 to 9 and 1, or where that is ten with 3 to 9 and 1 to 3 | Estonia, EVS 585; Lithuania, Gyventojų registras |
| `BelgianRegisterNumber` | — | `99.99.99-999.99`, `99.99.99-999 99`, `999999-999 99`, or in one piece | the day of birth; the last two are 97 less the nine before them by 97, with a 2 before those from 2000 on | royal decree of 3 April 1984 |
| `BrazilianCpf` | CPF, but for the first form | `999.999.999-99`; `999999999-99`, or in one piece | two digits, each from the sum by 11 of those before it with weights down to 2; not one digit eleven times | Receita Federal |
| `BritishNhsNumber` | NHS | `999 999 9999`, with dashes, or in one piece | 11 less the sum by 11 with the weights 10 to 2 | NHS Data Model and Dictionary |
| `BulgarianEgn` | ЕГН, EGN | `9999999999` | the day of birth; the sum by 11 with the weights 2 4 8 5 10 9 7 3 6 | Закон за гражданската регистрация |
| `CanadianSin` | SIN, NAS, social insurance, assurance sociale | `999 999 999`, with dashes, or in one piece | Luhn's formula; does not begin with 8 | Employment and Social Development Canada |
| `ChineseResidentId` | — | `99999999999999999*` | the day of birth; the check character of ISO/IEC 7064 MOD 11-2 | GB 11643 |
| `CroatianOib` | OIB | `99999999999` | the check digit of ISO/IEC 7064 MOD 11,10 | Zakon o osobnom identifikacijskom broju |
| `CzechBirthNumber` | rodné číslo, r. č., but for the first form | `999999/9999`; in one piece | the day of birth; the ten digits are a multiple of 11 | Czechia, 133/2000 Sb.; Slovakia, 301/1995 Z. z. |
| `DutchBsn` | BSN, burgerservicenummer, sofinummer | `999999999`, `9999.99.999`, `999 999 999` | the sum with the weights 9 to 2, less the last digit, is a multiple of 11 | Logisch ontwerp BSN |
| `FinnishHetu` | — | `999999-999*`, with `+` or a letter for the dash | the day of birth; the character for the nine digits by 31 | Digi- ja väestötietovirasto |
| `FrenchNir` | — | `9 99 99 9* 999 999 99`, or in one piece | the sex, the month; the last two are 97 less the thirteen before them by 97, with 2A as 19 and 2B as 18 | Insee, décret 82-103 |
| `GermanTaxId` | — | `99 999 999 999`, or in one piece | does not begin with 0; of the first ten digits one is there twice or three times and no other more than once; MOD 11,10 | Bundeszentralamt für Steuern |
| `IndianAadhaar` | Aadhaar, UID, आधार | `9999 9999 9999`, with dashes, or in one piece | begins with 2 to 9; Verhoeff's check digit | UIDAI |
| `IrishPpsNumber` | — | `9999999A`, `9999999AA` | the letter for the sum by 23 with the weights 8 to 2, and 9 for the second letter | Department of Social Protection |
| `ItalianCodiceFiscale` | — | `AAAAAA**A**A***A`, or in its groups | the month and the day of birth; the letter for the sum by 26 of the values of its characters | decreto ministeriale 23 dicembre 1976 |
| `JapaneseMyNumber` | 個人番号, マイナンバー, My Number | `9999 9999 9999`, with dashes, or in one piece | 11 less the sum by 11 with the weights 6 to 2 and 7 to 2 | 平成26年総務省令第85号 |
| `MexicanCurp` | — | `AAAA999999AAAAAA*9` | the day of birth, the sex, the state; the sum by ten with the weights 18 to 2 | Renapo |
| `NorwegianIdentityNumber` | — | `999999 99999`, or in one piece | the day of birth, with 40 more in a D number; two digits, each from the sum by 11 | Skatteetaten |
| `PolishPesel` | PESEL | `99999999999` | the day of birth, with the century in the month; the sum by ten with the weights 1 3 7 9 | Ministerstwo Cyfryzacji |
| `RomanianCnp` | — | `9999999999999` | the day of birth, the county; the sum by 11 with the weights 2 7 9 1 4 6 3 5 8 2 7 9 | Direcția Generală pentru Evidența Persoanelor |
| `SouthAfricanId` | — | `999999 9999 999`, or in one piece | the day of birth; the digit for a citizen; Luhn's formula | Department of Home Affairs |
| `SpanishDni` | — | `99999999A`, `99.999.999-A`, and for a foreigner `A9999999A` | the letter for the number by 23, with X, Y and Z as 0, 1 and 2 | Ministerio del Interior |
| `SwedishPersonnummer` | — | `999999-9999`, with the century, with `+`, or in one piece | the day of birth, with 60 more in a co-ordination number; Luhn's formula | Skatteverket, SKV 704 |
| `SwissAhv` | — | `756.9999.9999.99`, or in one piece | the check digit of an article's number, EAN-13 | Zentrale Ausgleichsstelle |
| `TurkishKimlik` | — | `99999999999` | does not begin with 0; seven times the digits at the odd places less those at the even ones by ten, and the sum of all by ten | Nüfus ve Vatandaşlık İşleri Genel Müdürlüğü |
| `UnitedStatesSsn` | SSN, social security, but for the first form | `999-99-9999`; `999 99 9999`, or in one piece | **has no check digit**: none that is impossible, with 000, 666 or 900 and more first, 00 in the middle or 0000 last | Social Security Administration, POMS RM 10201.035 |

*Telephone numbers of a region* are found where `phone_regions` names it, since what is
one in Denmark is any row of pairs elsewhere, and none is named by default. Twenty have a
plan: Australia, Austria, Belgium, Brazil, Denmark, France, Germany, India, Ireland,
Italy, Japan, the Netherlands, the North American plan, Norway, Poland, Portugal, Spain,
Sweden, Switzerland and the United Kingdom. Between two groups stands a space, a dash, a
stop or a slash, and the first may be in brackets. A number in one piece is found where it
begins with the nought of a call within the country and is as long as the longest of its
plan, but for Austria, Germany and Sweden, where it has to be in groups. The `value` of
either way to write one has `+` and the code: `020 7946 0958` is `+442079460958`.

**Font subsetting on rewrite** (9.6.4, 9.9). `subset::apply(&mut editor)`
cuts each embedded font program down to the glyphs the document draws. A
program written through whole costs two things:

- **Size.** The whole face is carried however little of it the document
  draws. A subset is not empty even for a page drawing none of it, and
  should not be, since `cmap`, `hmtx`, `OS/2` and the three hinting tables
  are copied through for the readers that interpret them.
- **Disclosure.** Redaction removes the *text*. It does not remove the
  **glyphs**, which sit in the program exactly as they were, and a face whose
  `glyf` entries are `J`, `o`, `h`, `n`, `S`, `m`, `i`, `t` and `h` names what
  the redaction was for. So a redaction that must not disclose runs this
  afterwards, and the removed letters' outlines are then absent from the
  program that remains — asserted against its own `loca` and `glyf`, not
  against a picture.

**It is whole-document and it runs last.** A font used on page two must keep
page two's glyphs however thoroughly page one was redacted, so there is no
per-page form of the operation that is not wrong; and it reads the content the
*editor* now has rather than the file, so an edit applied first is an edit this
sees — through `DocumentEditor::view`, the editor's state as a document of its
own, so the page order it has, a page it inserted and a copy of a form a
redaction made all resolve. Run the other way round it would keep exactly what
the redaction removed.
Save with `WriteMode::Rewrite` if the removal has to be real — an incremental
save appends and leaves the original program's bytes in the file, the same
caveat redaction carries.

**Which glyphs count as used.** Err toward inclusion: a glyph wrongly excluded
is a blank or a wrong glyph on the page, with nothing in the file saying so.
Counted are a page's own content stream; a form XObject it draws, at any depth
(8.10); a Type 3 glyph procedure entered because its own glyph was shown
(9.6.5); **every** appearance stream under an annotation's `/AP` — `/N`,
`/D` and `/R`, and every state of each, whatever `/AS` currently selects, since
12.5.5 lets a viewer switch states with no edit to the file and a subset cut to
today's state loses tomorrow's tick; and a tiling pattern's cell or a soft
mask's group anything of those paints with (8.7.3.2, 11.6.5.2), each in its
own `/Resources` or the scope that painted, which the interpreter runs
neither of. A hidden annotation's
appearance counts too: the flag is a viewer's instruction, and clearing it is
one bit.

**Type 3 fonts** have no program to cut: a glyph is a procedure in
`/CharProcs`, and the procedures are the face's outlines. A redaction takes the words out of
one that says any, and leaves the shape of a letter where it was. So the same pass
empties every procedure nothing the document shows still runs, writing
`0 0 d0` over the stream in place and leaving the font dictionary as it was.
A procedure is a stream (9.6.4 Table 110): a `/CharProcs` entry that names
anything else — a damaged file's entry naming its catalog — is none, and
nothing is written over it
(`a_char_procs_entry_that_names_no_stream_is_no_procedure`).
Which procedures run is learned where the interpreter asks for one, since a
Type 3 glyph is run rather than shown and no device hears of it — and,
for a code whose procedure this engine could not run (no `/FontMatrix`, a
procedure that does not decode), where it shows the glyph instead, because
a reader that defaults the matrix runs it. Kept: a
procedure under **any** name `/Differences` gives a shown code, not only the
first, which is the one this engine draws; and a stream another font keeps
or leaves whole. A shown code `/Differences` gives no name leaves the font
whole, as a code mapped only by guess leaves a program whole. A Type 3 font is left whole, and listed, for the reasons a
program is — no walked scope names it, the AcroForm `/DR` does, a Type 3
font's own `/Resources` does, or it has no object — and one left whole makes
`SubsetOutcome::removed` false, as a program does (`subset.rs`'s
`type3_fonts`).

**How the encoding survives.** `tinker_pdf_font::subset` does not renumber — a
dropped glyph becomes a zero-length `loca` entry rather than a gap the later
glyphs shuffle into — so `/FirstChar`, `/LastChar`, `/Widths`, `/W`, `/DW`,
`/Encoding`, `/Differences`, `/CIDToGIDMap` and `/ToUnicode` are all still
correct **because they are unchanged**, and the cut changes none of them
(`font_dictionaries_are_untouched_except_for_the_subset_tag`); only one program
made of several, which `SaveOptions::unify_fonts` asks for, may give a CIDFont
another `/CIDToGIDMap` ([writing](writing.md)). Three names do
move, all under one tag, 9.6.4's six letters from the same `subset_tag` the
*builder* names its subsets with: `/BaseFont` on the font dictionary,
`/BaseFont` on a composite font's descendant and `/FontName` in the
descriptor. Each stays the name it was but for the tag: a composite font over
a CFF is named after its CMap as well (9.7.6.2), its descendant and the
descriptor after the face alone (9.8.1). A tag already there is
replaced, never stacked. One thing moves on the stream: `/Length1`, which
Table 126 defines as the decoded length of a `/FontFile2`; a `/FontFile3` has
none and a stale one is dropped rather than carried.

**A Type 1 program** (`/FontFile`) is cut by `tinker_pdf_font::subset_type1`
([design](../design/subsetting.md), *Type 1 on save*), over the glyphs the
walk records through the one Type 1 selection the renderer draws by — each
shown code's charstring, and, where the code's text and the program's
built-in encoding reach two, both. It names its glyphs, so its charstrings
can go: the subset keeps the shown glyphs, `.notdef` and every `seac`
component, deletes the rest, and rewrites each subroutine no kept glyph
reaches as `return` at its own number. Its stream states the subset's
`/Length1`, `/Length2` and `/Length3` — clear text, encrypted portion,
trailer (ISO 32000-2 Table 125) — and a descriptor carrying `/CharSet` has
it rewritten to the subset's names, or dropped where a name cannot be
written as one; one with none gains none. A program it refuses by name is
left whole as `ProgramNotRebuildable`, a code only a guess reaches leaves the
font whole as `CodeNotMapped`, and a `/FontFile` whose bytes are no Type 1
program is cut as what they are. Asked by `SaveOptions::type1`, the pass
converts a Type 1 program it cuts to CFF instead — `/FontFile3 /Subtype
/Type1C`, cut by the CFF subsetter, every shown code reaching the glyph it
drew through a CFF program's route — and cuts one it cannot convert as a
Type 1 program, naming it in `SubsetReport::unconverted`
([writing](writing.md)).

**The unit of work is the program, not the font dictionary.** Two font
dictionaries may point at one `/FontFile2`, and subsetting it for one of them
would take the other's glyphs away, so every font that names a given stream is
found first, their glyph sets unioned, and the stream left whole if any one of
those fonts is one this pass will not bound. The fonts are found among the
objects the editor has, a page brought in from another document as well as the
file's own, by the `/Type /Font` that 9.5 requires of one or by a resource
dictionary that names them as one. A composite font may have its descendant
written in its own array (Table 121), and a descriptor, which has to be an
object, is read where it is none: either is made an object of its own first, so
that the font is cut, named and counted among those of a program like any other
(`a_font_with_a_part_inside_it_is_cut_like_any_other`,
`a_program_is_cut_for_a_font_with_a_part_inside_it_as_well`). Two streams that
hold one program are one as well: pages brought in one by one from a document
each bring a copy of the faces they share, and every font of the copies then
names the first of them, the others going and `SubsetReport::joined` naming them
(`the_programs_of_pages_brought_in_are_cut_and_equal_ones_are_one`).

**Each stream is decoded once a pass.** The walk and the cut are one
operation: every page's scope, and every form, cell, group and appearance
scope under it, reads each stream through the pass's decoded streams, keyed
by the stream's reference in the view, so a program every page draws and its
CMaps, a form, a Type 3 procedure, a tiling cell and an appearance shared by
many annotations are decoded by the first page that reads them, and the cut
reads each program, and each procedure it measures, from what the walk
decoded. A stream the editor has itself written or deleted
(`DocumentEditor::has_changed`) — a program the cut has replaced, a procedure
it has emptied — is read from the editor and never from what was decoded; any
other is the file's, which is what the view's untouched objects are. The
decoded streams go when the pass returns.

## API

```rust
let doc = tinker_pdf::Document::open(bytes)?;
let mut editor = doc.editor();

editor.rotate_page(0, 90);
editor.move_page(3, 0);
editor.keep_pages(&[0, 1, 2]);

let report = tinker_pdf::redact::apply(
    &mut editor,
    0,
    &[tinker_pdf::redact::Redaction { area: rect, mark: true }],
)
.expect("page 0 exists"); // None only when the page does not
// report.operations cut, report.glyphs and report.paths removed, report.images that
// lost anything, report.warnings: runs left whole because they could not be measured

let bytes = editor.save(&tinker_pdf::WriteOptions::default());
```

```rust
use tinker_pdf::patterns::{PatternOptions, PhoneRegion};

let mut options = PatternOptions::default(); // every kind, and no region's telephone numbers
options.phone_regions = vec![PhoneRegion::UnitedKingdom];
for found in doc.patterns(&options) {
    println!("page {}: {:?} {}", found.page + 1, found.kind, found.text);
}
```

`DocumentEditor` (facade re-export of `tinker_pdf_cos::DocumentEditor`):
`document()`, `is_dirty()`, `has_changed()`, `changed_numbers()`, `revision()`,
`allocate()`, `upcoming()`, `get()`, `put()`,
`put_stream()`, `delete()`, `intern()`, `stream_bytes()`, `object_at()`,
`entry_at()`, `set_entry()`, `remove_entry()`, `graft()`, `graft_page()`,
`copy_object()`, `difference()`, `catalog()`,
`update_catalog()`,
`add_name_tree()`, `add_number_tree()`, `add_named_destination()`,
`set_layer_visible()`, `add_layer()`, `remove_layer()`,
`set_layer_visible_in()`, `set_layer_locked()`, `set_layer_order()`,
`set_radio_layers()`, `add_layer_membership()`, `add_layer_configuration()`,
`remove_layer_configuration()`, `choose_layer_configuration()`, `set_layer_of()`,
`is_layer()`,
`set_trailer_entry()`, `set_info()`,
`view()`,
`transaction()`, `if_arrived()`, `begin_attempt()`, `end_attempt()`, `checkpoint()`, `restore()`, `keep_journal()`,
`end_journal()`, `limit_journal()`, `undo()`, `redo()`, `operation()`, `begin_operation()`, `journal()`, `save_journal()`,
`resume()`, `page_refs()`, `page_count()`,
`page_ref()`,
`delete_page()`,
`move_page()`, `rotate_page()`, `set_crop_box()`, `insert_page()`,
`import_page()`, `import_pages()`,
`keep_pages()`, `part_page()`, `append_content()`, `add_resource()`, `add_form()`,
`add_image()`,
`import_page_as_form()`, `import_pages_as_forms()`, `stamp()`,
`stamp_marked()`, `page_forms()`, `restamp()`, `unstamp()`,
`delete_unreached()`, `page_contents()`, `page_resources()`,
`name_resource()`, `page_box()`, `flatten()`, `flatten_annotations()`,
`add_annotation()`, `add_annotation_stated()`, `update_annotation()`,
`refresh_annotations()`, `redraw_annotation()`, `set_annotation_appearance()`,
`set_annotation_drawing()`, `remove_annotation_appearance()`,
`annotation_object()`, `remove_annotation()`, `remove_annotations()`, `unfit_tie()`,
`unfit_change()`, `tie()`, `leave_files()`, `set_link_target()`, `has_named_destination()`,
`add_image_stamp()`,
`add_popup_window()`, `add_drawn()`,
`set_stand_ins()`, `add_uri_link()`,
`link_regions()`,
`add_to_unicode()`, `set_page_thumbnail()`, `remove_page_thumbnails()`,
`set_page_transition()`, `set_page_duration()`,
`set_page_boundary()`, `set_trim_box()`,
`set_art_box()`,
`set_bleed_box()`, `set_page_labels()`, `shift_page_labels()`,
`attach_file()`, `attached_file()`, `replace_attached_file()`, `detach_file()`,
`detach_files()`, `attach_encrypted_payload()`, `embed_file()`, `associate_file()`,
`remove_associated_file()`,
`set_portfolio()`, `set_portfolio_details()`,
`move_portfolio_file()`, `set_outline()`, `set_article_threads()`,
`set_title()`, `set_author()`, `set_subject()`, `set_keywords()`,
`set_creator()`, `set_producer()`, `set_creation_date()`,
`set_modification_date()`, `set_trapped()`, `set_xmp_metadata()`,
`set_viewer_preferences()`, `set_language()`, `set_page_mode()`, `set_page_layout()`,
`set_mark_info()`, `sanitise()`, the [forms](forms.md) methods, and
`save(&WriteOptions) -> Vec<u8>`. The document operations' types are on the
facade beside it: `PageLabelRange`, `PageLabelError`, `LabelStyle`, `ArticleThread`,
`Bead`, `ArticleError`,
`EmbeddedFile`, `AttachError`, `Detached`, `FileHolder`, `AssociateError`,
`MetadataSync`, `ViewerPreferences` and its enums, `PageMode`, `PageArrangement`, `MarkInfo`, `PageBoundary`, `LayerUsage` with
`PageElement` and `PrintElement`, `LayerMembership` with `LayerPolicy` and
`LayerExpression`, `NewLayerConfiguration` with `LayerBase` and `LayerEntry`,
`TreeWriteError`, `ToUnicodeAdded`, `ToUnicodeError`, for flattening
`FlattenPolicy`, `FlattenUsage`, `Flattened`, `KeptAnnotation` and `WhyKept`,
for sanitising `Sanitise`, `SanitiseReport`, `RemovedEntry`,
`DeletedObject`, `EntryHolder`, `PathStep` and `Removal`, for paths
`ObjectPath`, of the same holder and steps, and `ObjectPathError`, and for
copies and comparisons `GraftMap`, `Difference` and `DifferenceKind`.
`Stamps` (`new`, `builder`, `page_size`, `draw`, `builder_for`, `of_builder`,
`apply`) draws on the
editor's pages with a builder:

```rust
use tinker_pdf::typeset::{SetText, TextFont, TextStyle};
use tinker_pdf::{Document, StampPlacement, Stamps, WriteOptions};

let document = Document::open(std::fs::read("contract.pdf")?)?;
let mut editor = document.editor();
let font = TextFont::new(std::fs::read("NotoSans-Regular.ttf")?)?;
let style = TextStyle::new(&font, 9.0);

let mut stamps = Stamps::new(&editor)?;
for index in 0..document.page_count() {
    let (width, _) = stamps.page_size(index).unwrap_or_default();
    stamps.draw(index, StampPlacement::Over, |builder, page| {
        let line = style.line("Approved");
        let at = [1.0, 0.0, 0.0, 1.0, width - 36.0 - line.width(), 24.0];
        line.draw(builder, page, at);
    });
}
stamps.apply(&mut editor);
let signed = editor.save(&WriteOptions::default());
```

`page_ranges::PageRanges` (`parse`, `pages`, `items`, `check`, `run`), with
`PageNumber` and the errors `PageRangeError` and `PageRangeProblem`, reads a list
of pages, and `page_ranges::DuplexScan` (`of`, `collated`) with `BackOrder` and
`UnevenSides` orders the sides of a stack of sheets:

```rust
use tinker_pdf::page_ranges::{DuplexScan, PageRanges};

let list = PageRanges::parse("1-last,not 3")?;
list.check(document.page_count())?;
for index in list.pages(document.page_count()) {
    editor.rotate_page(index, 90);
}

let read = DuplexScan::of(scan.page_count()).collated()?;
scan_editor.keep_pages(&read);
```

`geometry::{set_boxes, scale, resize, add_margins, add_bleed, flatten_rotation,
normalise_origins, flatten_inherited}`, with `BoxExtent`, `Insets`, `PaperSize`,
`Resize`, `Scale`, `Bleed` and `GeometryError`, change the geometry of pages:

```rust
use tinker_pdf::geometry::{resize, set_boxes, BoxExtent, Insets, PaperSize, Resize};
use tinker_pdf::PageBoundary;

let pages = PageRanges::parse("2-last")?.pages(document.page_count());
resize(&mut editor, &pages, &Resize::to(PaperSize::A4))?;
// Three millimetres within the media box, on every side.
let within = BoxExtent::Inside {
    boundary: PageBoundary::MediaBox,
    by: Insets::all(3.0 * 72.0 / 25.4),
};
set_boxes(&mut editor, &pages, PageBoundary::TrimBox, within)?;
```

`bookmarks::{of, export, import}`, with `Bookmarks`, `LeftOut`, `Unwritten`,
`OutlineFormat`, `OUTLINE_FORMAT_VERSION` and the errors `ImportError` and
`ImportDefect`, take an outline out as text and put it back, and
`bookmarks::generate`, with `GenerateOptions`, `Generated`, `Heading` and
`HeadingSource`, makes one of the headings:

```rust
use tinker_pdf::bookmarks::{self, OutlineFormat};

let outline = bookmarks::of(&document);
let text = bookmarks::export(&outline.entries, OutlineFormat::Text);
// ... and once it has been edited:
editor.set_outline(&bookmarks::import(&text, OutlineFormat::Text)?);

let headings = bookmarks::generate(&document, &bookmarks::GenerateOptions::default());
editor.set_outline(&headings.entries);
```

`thumbnails::embed`, with `ThumbnailOptions`, `Embedded` and `ThumbnailError`, and
`Page::thumbnail` draw and read the pictures of pages in small:

```rust
use tinker_pdf::thumbnails::{self, ThumbnailOptions};

let every: Vec<u32> = (0..document.page_count()).collect();
thumbnails::embed(&document, &mut editor, &every, &ThumbnailOptions::default())?;
```

`toc::TableOfContents` (`new`, `insert`) with its public fields,
`toc::InsertedContents` and `toc::TocError` make a table of contents:

```rust
use tinker_pdf::toc::TableOfContents;

let mut contents = TableOfContents::new(&TextStyle::new(&font, 11.0));
contents.heading = Some(("Contents".to_string(), TextStyle::new(&font, 18.0)));
let inserted = contents.insert(&mut editor, 1)?;
```

`pagination::HeaderFooter` (`new`, `add`, `recorded`) with its public fields and
`Band`, `Tokens` (`new`, `expand`) with `PageSet`, `Parity` and `BatesCounter`,
`Paginated`, `RecordedHeaderFooter` (`replace`, `remove`) with `RecordedStyle`
(`with_fonts`), and the errors `PaginationError`, `TokenError` and
`TokenProblem` set headers and footers:

```rust
use tinker_pdf::pagination::{HeaderFooter, Tokens};

let mut texts = HeaderFooter::new(Tokens::new(today));
texts.header.right = "{date:D.M.YYYY}".to_string();
texts.footer.center = "Page {page} of {pages}".to_string();
texts.add(&mut editor, &TextStyle::new(&font, 9.0))?;

// Later, in the document that was saved.
for set in HeaderFooter::recorded(&editor) {
    let mut settings = set.settings.clone();
    settings.header.right = "Final".to_string();
    let style = set.style.with_fonts(vec![font.clone()]);
    set.replace(&mut editor, &settings, &style)?;
}
```

`bates::BatesNumbering` (`new`, `number`, `recorded`) with its public fields and
`bates::BatesRange` number the pages of a set of documents:

```rust
use tinker_pdf::bates::BatesNumbering;
use tinker_pdf::pagination::BatesCounter;

let counter = BatesCounter { prefix: "ACME".to_string(), ..BatesCounter::default() };
let mut numbering = BatesNumbering::new(counter, today);
for document in &documents {
    let mut editor = document.editor();
    let range = numbering.number(&mut editor, &TextStyle::new(&font, 9.0))?;
    println!("{} to {}", range.first, range.last);
    // Save the editor's document.
}
```

`watermark::Watermark` (`new`, `background`, `add`, `recorded`) with its public
fields and `Carrier`, `Occasion` and `Scale`, `WatermarkSource`, `Watermarked`,
`RecordedWatermark` (`replace`, `remove`) with `RecordedSource`, and
`WatermarkError` draw watermarks and backgrounds:

```rust
use tinker_pdf::watermark::{Scale, Watermark, WatermarkSource};

let mut watermark = Watermark::new(today);
watermark.rotation = 45.0;
watermark.scale = Scale::Within(0.8);
watermark.opacity = 0.25;
let style = TextStyle::new(&font, 72.0);
let source = WatermarkSource::Text { text: "DRAFT", style: &style, color: None };
watermark.add(&mut editor, source)?;

// Later, in the document that was saved.
for set in Watermark::recorded(&editor) {
    set.remove(&mut editor);
}
```

`print_marks::PrintMarks` (`new`, `add`) with its public fields and `MarkCarrier` and
`MarkInformation`, `Marked`, `MarkedPage`, `PlacedMark` and `PrintMark`,
`print_marks::remove` and `PrintMarksError` put a printer's marks round pages:

```rust
use tinker_pdf::pagination::Tokens;
use tinker_pdf::print_marks::{MarkInformation, PrintMarks};

let mut marks = PrintMarks::new(Tokens::new(today));
marks.information = Some(MarkInformation {
    text: "{label}  {date}".to_owned(),
    style: TextStyle::new(&font, 8.0),
});
let marked = marks.add(&mut editor)?;
```

`overlay::Overlay` (`over`, `under`, `lay`) with its public fields, `PageMap`
(`every`, `cycling`, `pairs`), `Scale` and `OverlayError` lay pages on pages, and
`DocumentEditor::import_shown_pages(&source, &pages)` brings pages in as forms
that draw what is shown of them, each upright from the origin in points:

```rust
use tinker_pdf::overlay::{Overlay, PageMap};
use tinker_pdf::page_ranges::PageRanges;

// A first sheet with the address on it, and plain ones for all the others.
let map = PageMap {
    from: PageRanges::parse("1")?,
    to: PageRanges::default(),
    repeat: Some(PageRanges::parse("2")?),
};
let laid = Overlay::under(map).lay(&mut editor, &paper)?;
```

`impose::{Grid, Booklet, Tiles, Poster}`, with `Order`, `Scale` and `PosterSize`,
lay pages on `Sheet`s of `PlacedPage`s and `Mark`s, which `impose::impose` draws,
or say with an `ImposeError` why there are none:

```rust
use tinker_pdf::geometry::PaperSize;
use tinker_pdf::impose::{impose, Grid};

let pages = PageRanges::default().pages(document.page_count());
let sheets = Grid::n_up(6, PaperSize::A4).sheets(&document, &pages)?;
let handout = impose(&document, &sheets)?;
```

`split::{by_count, by_outline, by_size}` answer with a `Split` of `Piece`s
(`editor`, `save`) and `SplitWarning`s, or a `SplitError`, and
`split::by_blank_pages` with the `Split` alone:

```rust
use tinker_pdf::split::by_outline;
use tinker_pdf::write::SaveOptions;

for piece in by_outline(&document)?.pieces {
    let saved = piece.save(&document, &SaveOptions::default())?;
    std::fs::write(format!("{}.pdf", piece.name), saved.bytes)?;
}
```

`Merge` is on the facade — `new(&mut editor, MergeOptions)`,
`append(&document, name)`, `insert(&document, name, index)`, `editor()`, for
asking `check_save` of what has been put in so far, and `finish()` — with
`MergeOptions`, `Renaming`, `OutlineMode`, `MergeError`, `Merged`, `Renamed`,
`NameKind`, `MergeWarning` and `MergeWarningKind`. `merge_documents(&mut editor,
&sources, options)` is one merge of a list of `MergeSource`s, each a document, its
name and the page it goes in before; it answers with `MergedDocuments`, or with a
`MergeRefusal` that names the document refused, having changed nothing
(`a_list_of_documents_is_merged_as_each_of_them_is`).
`redact::{Redaction, RedactionOptions, TextMode, ImageMode, LineArtMode, Residue,
RedactionReport, Scrubbed, RedactionWarning, apply, apply_with, marks, apply_marks, FOIA_CODES,
PRIVACY_ACT_CODES, flatten_to_image, FlattenedPage, FlattenError}`
and the two caps `redact::{MAX_PLACEMENTS, MAX_FORM_COPY_BYTES}` live in the facade
(`apply` is `apply_with` with the default `RedactionOptions`, which remove, and both
return `Option<RedactionReport>`, `None` for a page that does not
exist; the report counts `operations`, `glyphs`, `images`, `paths` and `paths_left`, with what
was `scrubbed` elsewhere and the marks that were `applied`, and carries
`warnings: Vec<RedactionWarning>` — empty is the answer a caller wants,
since the list says what was left because it could not be tested against the
rectangles at all, and what went that none of them covers)
because glyph coverage needs both the content tokenizer and font metrics
(ruling 8, [rulings.md](../rulings.md)).

`annotate::{add, update, remove, remove_from, refresh, redraw, set_appearance,
remove_appearance, add_link, set_link_target, embed, read, on_page, on_page_from,
reference_of, AnnotateError, Fault}` are on the facade, with `Annotation`'s constructors —
one for each subtype, and `new(kind, rect, payload)` for any, over
`AnnotationPayload::of(&kind)`, the entries of a kind at their tables' defaults
(`a_kinds_payload_is_that_of_an_annotation_that_states_nothing`) — and what changes one, `Turned`,
`AppearanceKind`, `Border`'s constructors and `AnnotationFlags`' setters. For a caller
that works with dictionaries, `update_annotation()`, `refresh_annotations()`,
`redraw_annotation()`, `set_annotation_appearance()`, `set_annotation_drawing()` — over a
`tinker_pdf_cos::edit::PageDrawing`, a page, its annotations that are shown and what of
its optional content is — `remove_annotation_appearance()`, `annotation_object()`,
`remove_annotation()`, `remove_annotations()` and `set_link_target()` are the editor's, over
`tinker_pdf_cos::appearance::turned`; and
`unfit_tie()` and `unfit_change()` say which of `/IRT`, `/Popup` and `/Parent` cannot be,
`tie()` has the other ends say what one now does, and `leave_files()` deletes the files
that nothing has once one does not attach them any more.

`review::{of, of_page, over, over_page, set_state, Review, Comment, Subordinate,
StateChange, State, StateModel, Filter, SortBy, SortKey, Summary, InsertedSummary,
SummaryError, migrate, Migration, MigratedComment, Migrated, MigrateError}` are on the
facade: the comments of a document or a page, as it is or as an
editor has it, in their threads, and the state each user has them in. `Review`'s
`threads()`, `replies()` and `find()` go through them, its `select()` picks some in an order,
`Summary::insert()` sets them on pages and `migrate()` brings them into a newer version;
`Comment`'s `author()`, `date()`, `states()`,
`state_of()`, `state()` and `is_in()` read one; over
`tinker_pdf_cos::{answers, Answer}`, which says which annotations of a page answer others,
and `Date::unix_seconds()`.

`rich_text::{RichTextTree, RichTextNode, RichTextStyle, FontStretch, RichTextWarning,
RichTextError}` are on the facade: a tree's `read()`, `root()`, `children()`, `parent()`,
`name()`, `text()`, `attribute()`, `style()` and `warnings()`. The `/RC` it reads is
`Annotation::rich_text` and the `/RV` is `Field::rich_value`. `RichTextFault` is there too,
what `WarningKind::RichText` says of a look.

`measure::{Viewport, Measure, RectilinearMeasure, NumberFormat, FractionStyle,
UnitPlace, Measured, MeasureError, Fault, add_viewport, set_viewport,
remove_viewport, set_measured, MAX_MEASURE_BYTES, Scale, Axes, Measurement,
Unmeasured, CaptionError, Captioned, caption_dimension, caption_dimensions}` are on
the facade, with `Page::viewports()`, `Page::viewport_at()`, `Page::scale_at()`,
`Page::scale_of()` and `Document::measured()`; and
`geo::{GeoMeasure, Registration, CoordinateSystem, SystemKind, DisplayUnits,
LinearUnit, AreaUnit, AngularUnit, PointData, PointAxis, Georeference,
GeoError}`, with `Viewport::georeference()`.

`three_d::{Artwork, ArtworkFormat, ArtworkError, InitialView, View, Camera,
NodeName, NodeState, Projection, Lens, ConeWidth, BoxSide, Clipping, Background,
RenderMode, RenderStyle, LightingScheme, CrossSection, Activation, ActivatedBy,
DeactivatedBy, ArtworkState, Window, WindowSize, WindowPlace, AnimationStyle,
Playing, Units, Unit, ArtworkRendering, MAX_ARTWORK_BYTES}` are on the facade, with
`Page::artworks()` and `Document::artwork()`, and what an artwork holds is
`three_d::scene`. `three_d::read_scene(bytes)` reads a file of U3D that stands by
itself, with this engine's decoders for its textures, `three_d::bitmap(&picture)` is
a picture as a `Bitmap` of sixteen bits a component, and `three_d::window(&staged,
from, size)` a window of one made ready
(`a_scene_by_itself_is_drawn_as_a_bitmap`).

`media::{MediaAnnotation, MediaContent, Screen, EventActions, AnnotationEvent, Asked,
NamedRendition, MediaFile, LanguageTexts, Rendition, RenditionKind, MediaRendition,
NonViable, Criteria, MinimumDepth, MinimumSize, Monitor, MediaClip, ClipSection,
MediaOffset, ClipData, MediaSource, TemporaryFiles, Players, Software,
SoftwareIdentifier, PlayParameters, Fit, PlayDuration, ScreenParameters, PlayWindow,
FloatingWindow, WindowAnchor, WindowPosition, Offscreen, Resizing, Sound, SoundEncoding,
Samples, SoundError, MovieAnnotation, Movie, MoviePoster, RichMedia, RichMediaAsset,
RichMediaConfiguration, RichMediaInstance, RichMediaKind, RichMediaParameters,
RichMediaBinding, CuePoint, TextOrStream, RichMediaView, InstanceState,
RichMediaActivation, Chosen}` are on the facade, with `Page::media()`,
`Document::media()`, `Document::rendition()`, `Document::renditions()` and
`Document::sound()`.

`subset::{SubsetReport, Subsetted, Joined, Apart, ApartReason, Type3Subsetted, Untouched, UntouchedReason, apply}`
are on the facade too, and with them
`subset::{Standard14Report, DroppedProgram, KeptProgram, KeptReason}`, what a
save says of the programs of the standard fonts where
`SaveOptions::standard_14` asks for them to go ([writing](writing.md)).
`apply(&mut editor) -> SubsetReport` takes no page: it is
whole-document by construction. `SubsetReport::subsetted` carries each
program's object, its new `/BaseFont`, the bytes before and after, and how many
glyphs were asked for; `untouched` carries every program written through whole
with its `UntouchedReason`; `type3` carries each Type 3 font measured — its
object, its name, its procedures' bytes before and after, and how many it
kept and emptied — and `type3_untouched` each one left whole, with the font
dictionary as `Untouched::program`; `joined` names each stream that is gone
because another holds the same program, or one that its glyphs are part of now
(`SaveOptions::unify_fonts`, [writing](writing.md)), with the one its fonts name;
`bytes_before()`/`bytes_after()` total all five. `apart` names each program that
`unify_fonts` made one with no other, and why.
An empty `untouched` is the answer a caller wants; a non-empty one is not an
error list, since a document whose every face is already a tight subset reports
all of them and is right to.

`tinker_pdf::write::save` is the facade's save door and runs this pass by
default, in the one order that is right — after every other edit, before the
serializer ([writing](writing.md)). Calling `apply` by hand is correct too,
and is what a caller wants when the report has to be read before the bytes
are written.

```rust
// The arranged form: a rewrite that subsets, with the report on the way out.
use tinker_pdf::write::{save, SaveOptions};

let saved = save(&mut editor, &SaveOptions::default());
if !saved.fonts.removed() {
    // Not a failure. `removed()` is false whenever *any* program went through
    // whole, because such a program still carries every outline it had.
    for whole in saved.fonts.report().into_iter().flat_map(|r| &r.untouched) {
        // Each line names a program and why it went through whole (ruling 10),
        // so a caller checking for disclosure can see what is still in the file.
        println!("{whole}");
    }
}
std::fs::write("out.pdf", &saved.bytes)?;
```

```rust
// By hand: the report in hand before anything is serialized, for a caller
// who decides from it whether to write at all.
let report = tinker_pdf::subset::apply(&mut editor); // after every other edit
if report.untouched.is_empty() {
    let bytes = editor.save(&tinker_pdf::WriteOptions {
        mode: tinker_pdf::WriteMode::Rewrite, // an incremental save keeps the old bytes
        ..Default::default()
    });
}
```

`page_objects` reads a page of an editor into objects: `read(&editor, page)` for
one page and `Reader::new(&editor)` with `page(index)` and `page_count()` for
several, each handing back a `PageObjects` — `objects()`, `object(&ObjectId)`,
`walk()`, `clips()`, `scopes()`, `index()`, `drawn()`, `kept()`, `paragraphs()`,
`shaped(paragraph, text, &[FontMetrics])`, a `Shaped` with its `glyphs` and what
is `missing`, and `copy(&ObjectId)`, an `ObjectCopy` that `under(matrix)` places
— or a `ReadError`: `NoSuchPage`, or `Unreadable` where the edited document does
not read back. `apply(&mut editor, &page, &[Edit])` edits one — `Edit::Remove`,
`Matrix`, `Fill`, `Stroke`, `Blend`, `Dash`, `Text`, `Font`, `Insert` with
`Inserted::Object` or `Inserted::Operators`, `Move` — and returns `Applied` or
an `EditError`; `apply_with_faces`, given `&[FontMetrics]` as well, returns
`Edited`: `applied`, and `warnings`, a `FaceWarning` each. `edit_paragraphs(&mut
editor, &page, &[ParagraphEdit], &[FontMetrics])` returns that or an `EditError`
too; a `ParagraphEdit`, made by `new(index, text)` or `holding(held, text)` and
given more room by `in_area(quad)`, names its paragraph by a `WhichParagraph`:
`At` or `Holding`. `replace_placeholders(&mut editor, &page, &[Placeholder],
&[FontMetrics])` returns `Replaced` — `applied`, `places`, a `PlaceholderPlace`
each, `warnings` and `count(index)` — or an `EditError`; a `Placeholder` stands
as its `PlaceholderAlign` has it: `Start`, `Left`, `Center` or `Right`.

`content_filter` rewrites content: `page(&mut editor, index, &mut filter)` for one
page, and `Pass::new(&mut editor)` with `page(index, &mut filter)` and
`stream(object, &mut filter)` for several streams of one document, each returning
`Applied` or a `FilterError`. A filter is a `ContentFilter`, which is given a
`ContentOperation` — `operator()`, `operands()` as `Token`s, `written()`,
`is_complete()` and `state()`, a `ContentState` — and says what stands in its place
with `ContentEdits`: `keep`, `remove`, `write`, `write_bytes`, `write_first`,
`place` and `take_back`. `clean::{CleanOptions, CleanReport, apply, page}` is a filter
of the facade's own, and so are `outline_text::{OutlineOptions, OutlineReport, TextLeft,
WhyLeft, apply, page}`, `recolour::{DeviceSpace, RecolourOptions, RecolourReport,
ColourLeft, WhyLeft, apply}` and `trim::{TrimArea, TrimMargins, TrimOptions, TrimReport,
TrimLeft, WhyLeft, apply, page}`, beside which `trim::{CropOptions, CropReport, auto_crop,
auto_crop_page}` set the crop box.

**From the command line.** `tpdf`'s write half is these calls (ruling 11,
`tools/tpdf/src/writing.rs`): `merge` is `Merge` over the later files, in the
order given, `convert` is a save of what `Document::open_with` opened, with
`Merge::insert` of what `--insert` names, `split` is `keep_pages` per item of its
list of pages, or with `--by` each piece of `split::by_count`, `by_outline`,
`by_size` or `by_blank_pages` through `Piece::save`, `collate` is
`DuplexScan::collated` over one file or over two put together with
`import_pages`, and `keep_pages` in that order, `rotate` is `rotate_page`,
`attach` is `attach_file`, `stamp` is `import_pages_as_forms` of one page, as
large on paper as it is by itself, and then `stamp` per page, `overlay` is one
`Overlay` of the pages of `--stamp`'s file by the map that `--stamp-pages`,
`--repeat` and `--pages` name, `impose` is the sheets of the layout that `--n-up`,
`--grid`, `--booklet`, `--tiles` or `--poster` names, drawn by `impose::impose`,
`sanitise` is
`sanitise` with each flag one `Sanitise` field and `--all` `Sanitise::ALL` (no
flag at all is refused, since the facade's `Sanitise::default()` is nothing),
`clean` is `clean::apply` with a flag for each
`CleanOptions` field and none of them the default, which is all four
(`clean_writes_the_bytes_the_facade_does`), `linearize` is a save of the document as
it is under `WriteOptions::linearize`, and the two have the flags that say how the
file is written ([writing](writing.md)), `outline-text` is `outline_text::apply`
with the faces of `--fonts` and `--metric-matching`
(`outline_text_writes_the_bytes_the_facade_does`), `repair` is a save of
`Document::repaired`, or, where `first_repair` finds nothing, of the document as it
is, whose tables are right then and are kept, with `structure::repair` before it where
`--structure` asks for that, and what was wrong listed, up to twenty things and then
how many more there are (`repair_writes_the_bytes_the_facade_does`,
`repair_mends_a_structure_tree_where_it_is_asked_to`), `recolour` is
`recolour::apply` to the space of `--to gray|rgb|cmyk`, with
`--remove-output-intents` the option of that name
(`recolour_writes_the_bytes_the_facade_does`), `trim` is `trim::apply` to what
`--area` names, a rectangle or a box of the page with the margins of `--margin`,
kept or with `--exclude` taken out, and `trim::auto_crop` with `--auto`, each a page
at a time where `--page` or `--pages` names some
(`trim_writes_the_bytes_the_facade_does`), `optimise` edits nothing and saves by a
preset ([writing](writing.md), `optimise_writes_the_bytes_the_facade_does`),
`header-footer` is
`HeaderFooter::add`, and with `--update` or `--remove` the `replace` or the
`remove` of what `recorded` finds, `bates` is one `BatesNumbering` over its files
in the order they are given, or with `--remove` the `remove` of what its
`recorded` finds in each,
`watermark` is one `Watermark` of a text or of a page of `--stamp`'s file,
whatever the facade opens that as, changed and taken off as headers are, and
`encrypt` and `decrypt` change only `WriteOptions::encryption`.
`header-footer` and `bates` ask for the face and the size, `--font` and
`--size`, since the facade has no default for either; an update keeps the
recorded size, and everything else that is not given. They fill in what a host
knows: `{file}` is the name of the file that is written, and `{date}` the time,
in UTC, unless `--date` says another. With pages given, `--update` and
`--remove` mean the sets that are on none but those pages. `bates` writes each
file into a directory under its own name, opens every one before it writes any,
since a set half of which is numbered is none, and prints each one's
`BatesRange` and the number that is next. `watermark --update` keeps what the
watermark shows unless `--text` or `--stamp` is given, and asks for the face
where a text is set anew; the date it records is always that of the change.
`annots remove` (`tools/tpdf/src/annots.rs`) is `annotate::remove_from`, of the
annotations of the pages it is asked for that `--number` has the numbers of, as
`annots list` prints them, and that are of a subtype `--subtype` has, or of
`--all`; it names each that went, what went with another as that. It is refused
with no flag that says which, for a number the page does not have or one without
its page where there are several, for a subtype that neither ISO 32000 nor the
file has, and for a form's widget that is asked for by its number or its subtype,
which it otherwise leaves and counts (`remove_refuses_what_it_cannot_tell`,
`the_widgets_of_a_form_are_left`). `annots export` is `form_data::export_annotations`
of every annotation, or of those that the same flags name, written as the FDF file
that it makes, and with `--since N` of those that are not as revision N has them.
`annots import` is `form_data::import_annotations` of such a file into a document,
where `--replace` is `KnownAnnotations::Replace` and `--page-map 3:1,5-7:2` says that
page 3 of the data is page 1 of the document and pages 5 to 7 are 2 to 4
([forms](forms.md), *Exchanging annotations*;
`one_copy_is_given_what_another_is_marked_up_with`, `the_pages_of_the_data_are_mapped`), and
`--data-password` opens a file that is encrypted
(`the_annotations_of_an_encrypted_file_are_put_in_with_its_password`). Each says how many
went, how many stayed behind of each subtype that no FDF file has, any other that did with
why, and which go without something that they had (`what_does_not_go_along_is_told`), and
`import` how many have actions or scripts of the file, which are the document's own then.
What is gone since the revision, which the file cannot say, `export` prints with the `annots
remove` that takes it out of an older copy: that, and the file imported with `--replace`,
make of it what the newer one is (`an_older_copy_is_brought_up_to_date`). With nothing
written `export` refuses an annotation that is asked for by its number or its subtype and
may not be in such a file, and `import` a map to a page that the document does not have, or
of one page twice (`the_exchange_refuses_what_it_cannot_do`). What `export` writes of an
encrypted document is not encrypted
(`the_annotations_of_an_encrypted_document_are_exported`).
`annots flatten`, `forms flatten` and `bake`
(`tools/tpdf/src/flatten.rs`) are `flatten` of the pages asked for: of every
annotation but a form's widgets, of those, and of both. `--usage
all|print|screen` is the policy's `usage` and `--covering` its `covering`, and
each annotation that stays is named with why, by the number `annots list` has
for it in the file that is written (`each_command_writes_what_the_facade_does`,
`what_stays_is_said_with_why`). `redact` (`tools/tpdf/src/redact.rs`) is
`redact::apply_with` page by page, of the rectangles that `--area` has for the pages asked
for, of those that `--areas` names a file of, each line the pages of one, as `--pages`
has them, and then its corners, and of `Redaction::over` what `--search` finds, in the text of
those pages as `grep` finds it by the same flags and in what their annotations draw.
`--text remove|none`, `--images remove|blank|unless-invisible|none` and
`--line-art covered|touched|none` are the modes, and
each rectangle is marked unless `--no-marks` says not. What the document says elsewhere of what
went goes with no flag to ask for it, and `--leave` lists the places that are left as they are,
by the names of the members of `Residue`, or `all` of them
(`redact_scrubs_every_place_that_it_is_not_told_to_leave`, `a_fixture_says_nothing_of_what_went`).
`--invisible-text` in the place of the modes is `TextMode::Invisible` with images and paths kept
and nothing marked, of `Redaction::everywhere()` on each page asked for where no rectangle is
given (`redact_takes_out_the_invisible_text_as_the_facade_does`). It prints how much went, how
many paths stay because they reach past the rectangles, how much was scrubbed of each place, and
each `RedactionWarning` as it displays itself, with its page, and what still says a word that was
searched for, in any place `grep` looks in (`what_a_search_finds_and_what_says_it_yet_is_said`).
`--mark` puts a mark over each of those places instead and takes nothing out, with what `--fill`,
`--overlay` or `--code` and `--repeat` say is to stand there, and `--apply` is
`redact::apply_marks` of the pages asked for
(`redact_searches_marks_and_applies_as_the_facade_does`). `--flatten` leaves each page that it
redacts as one image by `redact::flatten_to_image`, drawn as `render` draws it by `--dpi`,
`--fonts` and `--metric-matching`, and names what could not be drawn of it as it is
(`redact_flattens_as_the_facade_does`, `a_page_is_flattened_as_it_is_rendered`). What it writes
is what the facade writes (`redact_writes_the_bytes_the_facade_does`,
`redact_does_with_images_what_the_facade_does`, `areas_are_on_the_pages_they_name`,
`what_is_left_is_said_with_why`); a rectangle nothing can be under is refused, and so is every
flag it would ignore (`what_cannot_be_asked_of_it_is_refused`).
`attachments add` is `attach`, and with
`--replace` it is `replace_attached_file`, the type and the description left as
they were where no flag gives another. `attachments remove` is `detach_files`,
of the file that `--name` names or of `--all`, and says which of them something
else in the document still has. (`attachments list` and `attachments extract`
are [document-model](document-model.md)'s, and `forms fill`, `forms reset` and
`forms detect` [forms](forms.md)'s.)
`create` alone edits nothing: it makes a document of the text of its pages
([creation](creation.md)). Every other one saves through `write::save` as a
rewrite and takes `--font-policy subset|keep`, defaulting to the facade's
subset, or to the preset's under `optimise`, and printing the report above, a
program left whole named with its reason; the image policy is there too, off unless asked
([writing](writing.md)), but with `redact`, which codes nothing anew. `split`, `outline-text`,
`recolour`, `trim --area`, `redact`, `annots import`, `annots remove`,
`attachments remove`, `forms fill`, `forms reset` and the three that flatten set
`garbage_collect`, the option that the documentation of what each calls pairs with it, and
`merge`, `convert --insert`, `collate` of two files and `forms fill --join`
`deduplicate_streams`, which writes once what two files both hold
(`a_merge_writes_a_resource_its_pages_share_once`). The size `split --by size`
keeps within is that of the files it writes, whatever flags it is given. Each of
these asks the editor before it writes whether the save would undo an encryption,
and maps the answer into its own words: every one but `encrypt` and `decrypt`
refuses an encrypted input, or a page or stamp copied in from one, which a rewrite
asking for no encryption writes decrypted (`DocumentEditor::check_save`,
`SaveRefusal::WouldDecrypt`), and those two refuse to lift an owner's
restrictions with only the user's authority
(`SaveRefusal::OwnerAuthorityNeeded`, `check_decrypt`;
[encryption](encryption.md)). The save doors do not ask, so the C ABI and a
binding, which save without asking, rewrite an encrypted input decrypted;
whether the save doors refuse is [ROADMAP](../ROADMAP.md) H-10.

`merge`'s `--renaming numbered|named` and `--outline joined|per-document` are
`MergeOptions`' two fields, and a file goes by its own name, without the
extension, wherever its document's is said: what it writes is what the facade's
merge writes (`a_merge_of_two_forms_and_of_two_tagged_files_is_the_facades`). Under
each file's line it lists `Merged::renamed`, up to twenty names of one kind and then
how many more there are, since two files one program wrote share a name for every
page and heading (`a_merge_lists_twenty_names_of_a_kind_and_counts_the_rest`), and
every one of `Merged::warnings`
(`a_merge_says_what_was_left_out_and_of_which_file`).

`convert` writes a file of any format the engine opens as the PDF it was laid out
into as it was opened, held over `testdata/formats/`, a file of each
(`convert_writes_a_file_of_every_format_as_the_facade_does`). Markdown is told by
its file's name, `.md` or `.markdown` in any case, since nothing in it tells it from
other text (`convert_reads_markdown_by_its_name`). `--page-size W,H` and
`--font-size S` are `OpenOptions`' page and font size, what the facade's default is
where they are not given; one that no page can be laid out on, which the facade
replaces with its own, is refused, and so is either where every file given states the
size of its pages (`convert_lays_a_file_out_on_the_page_asked_for`,
`convert_refuses_what_it_would_ignore`). `--insert FILE` puts the pages of a second
file among the first's, `--before N` or after the last page, each of any format,
and joins the two as `merge` does, under `--renaming` and `--outline`
(`convert_puts_in_the_pages_of_every_format_as_the_facade_does`,
`convert_puts_pages_into_a_file_of_any_format`). Under each file's line it lists
what its conversion left out or read otherwise than it is written,
`ArchiveReport::warnings`, up to twenty and then how many more there are
(`convert_says_what_was_not_converted_and_of_which_file`), then what the merge
renamed and warned of.

`tpdf revisions` (`tools/tpdf/src/revisions.rs`) lists a file's revisions with
the length each left the file at, `--diff M,N` lists what changed from one to
another — an object added or removed, and each place in one that changed, by
its path, with what stood there and what does — and `--extract N` and
`--roll-back N` write a revision out, the first its bytes and the second the
document rolled back to it. Neither is a rewrite: what they write is the file's
own bytes, so they take no policy, and an encrypted input needs no more than the
password that opens it.

`tpdf bookmarks`, `tpdf labels` and `tpdf metadata` (`tools/tpdf/src/settings.rs`)
are what a file says of the whole of it. `get` prints it as `set` takes it.

- `bookmarks get` prints the outline as `bookmarks::export` writes it, as text or with
  `--json` as JSON, and on standard error what that leaves out. `bookmarks set
  --bookmarks FILE` sets the outline a file of either form is, and with `--headings`
  both are of the one `bookmarks::generate` makes, and say how many of its headings
  are inferred. An entry that goes to a page the file does not have is refused, where
  `set_outline` would have it go nowhere (`bookmarks_are_printed_and_set`,
  `bookmarks_that_cannot_be_set_are_refused`, `an_outline_is_made_of_the_headings`).
- `labels get` prints a line for each range, the page it begins at and what the pages
  are called from there: `1={i}`, `9={1}`, `80=A-{1:5}`. `labels set --label` takes the
  same, once for each range (`labels_are_set_and_printed`,
  `a_range_of_labels_is_read_as_it_is_written`).
- `metadata get` prints the entries of `/Info`, the language, how the file opens and what
  it says of its tags, each by the name of the flag of `metadata set` that writes it,
  and the packet of XMP with `--xmp`. `--clear` takes out what it names. Where `/Info`
  is changed beside a packet, or a packet beside `/Info`, it says that the other is as
  it was (`metadata_is_set_printed_and_cleared`, `metadata_that_is_none_is_refused`).

`tpdf layers` (`tools/tpdf/src/layers.rs`) changes the layers of a file, which it knows
by their numbers as `layers list` prints them ([document-model](document-model.md)), or by
a name, which is every layer that has it. `layers add` is `add_layer`, a layer of the name
that `--name` gives, hidden with `--hidden`, or with `--when view|print` one whose usage
has it on a screen alone or in a print alone, and `set_layer_of` for each of the
annotations that the flags of `annots` name (`add_writes_what_the_facade_does`).
`layers set` is `set_layer_visible_in` for what `--hide` names and then for what `--show`
does, in the configuration the document opens in or in that of `--configuration`
(`set_writes_what_the_facade_does`), and `layers choose` is `choose_layer_configuration`
(`choose_writes_what_the_facade_does`). Both read what they are to write before they write
it, and say of each layer that is another than it was; one that would not be as it was
asked for, as the second of a collection of which one is shown at a time, is refused, and
no file is written (`what_cannot_be_told_is_refused`).

## Refused by name

| What | How it shows | Why | See |
| --- | --- | --- | --- |
| Finding a number of a state whose rule lets more than one in a hundred through, where its name is not beside it | none — not found (`a_number_with_a_weak_rule_needs_its_name`) | nothing tells it from any other number of its length | — |
| Finding a value that goes on in another block, or over the gap between two columns | none — not found (`a_number_is_one_however_its_signs_are_written`) | what stands last in one cell and first in the next is not one value, and of any few numbers side by side some would pass for one | — |
| Mending a `/ParentTree` that does not have what the structure tree has | `StructureWarning::ParentTreeDisagreement` says so, and `structure::repair` leaves it as it is | which of the two is right is told by the content of the page, which a repair of the tree does not read. **Not permanent**: [ROADMAP](../ROADMAP.md) SD-08 | 14.7.4.4 |
| Taking an element out of the structure tree with the content that is in it | `StructureEditError::HasContent` | the content is drawn on its page all the same, and has to be in an element or be marked as an artifact (14.8.2.2), which no edit makes it. **Not permanent**: [ROADMAP](../ROADMAP.md) SD-08 | 14.8.2.2 |
| Repairing an encrypted document that no password has opened, or one whose source cannot supply all of it | `RepairError::Locked`, `SourceUnavailable` | what its object streams have is found by reading them, and a repair that left them out would lose it | [opening](opening.md) |
| Redacting a run whose `Tf` named a font the resources in scope do not have | left whole, `UnknownFont` (`a_run_whose_font_is_not_in_scope_is_left_uncut_and_reported`) | no metrics at all, so no glyph can be placed. Permanent | — |
| Redacting a run whose text rendering matrix is not finite | left whole, `UnmeasurableFrame` (`a_non_finite_text_matrix_is_left_uncut_and_reported`) | a position that is not a number cannot be compared with a rectangle. Permanent. The whole showing operand is left, never half of it | — |
| Cutting a **path** where the edge of a rectangle crosses it | it goes whole or stays whole, as the mode asks, and `RedactionReport::paths_left` counts those that stay (`what_goes_and_what_stays_is_counted`) | what is left beside the rectangle would be another path, whose new edge is drawn and whose curves are other curves; a caller who wants nothing of it under the rectangle asks for `LineArtMode::Touched` | 8.5 |
| Measuring a path that begins with a line rather than with a point, or that goes too far off for a place there to be told from another | it is removed, wherever a renderer draws it, and `RedactionWarning::UnmeasuredPaths` counts those; not in the mode that keeps every path (`a_path_that_cannot_be_measured_goes_and_is_named`) | nothing says whether a rectangle covers it, and what cannot be measured is removed rather than kept | 8.5.2.1 |
| Cutting exactly, a copy per placement, a form that **draws itself** (directly or through another form), one **placed past `MAX_PLACEMENTS`**, or one whose distinct cuts would take a redaction past **`MAX_FORM_COPY_BYTES`** (32 MiB of held cuts, `a_walk_past_its_copy_budget_cuts_the_form_in_place`) — and every form any of them draws | the cut is the union over every placement, in one stream, a copy where another page draws the form (`a_form_cut_together_that_another_page_draws_is_cut_in_a_copy`), and `RedactionWarning::RepeatedForm` names the form and its placement count when that was wider than a placement asked for or a placement went unmeasured (`a_self_referential_form_under_a_moving_transform_terminates`, `a_form_drawn_by_one_placed_past_the_cap_is_cut_with_it`) | a copy per placement of a form that draws itself would be a copy per round of a recursion, and a placement past the cap was never measured, so no copy could say what it should hold; what such a form draws goes the same way because its one stream names its children by their own objects. Over-removal is the direction this module errs in everywhere; the alternative here is the leak | 8.10 |
| Cutting a **tiling pattern's cell** at the tiles a rectangle covers alone | the cell is measured at every tile of its lattice whose `/BBox` meets a rectangle and cut in one stream, so at every tile wherever the pattern paints on the page; `RedactionWarning::RepeatedForm` names the pattern and the tiles measured (`a_tiling_cell_whose_text_is_under_a_rectangle_is_cut_at_its_tiles`). A tile the fill does not reach is measured too | every tile runs the cell's one stream, and a copy per tile would be a pattern per tile; the cell is measured by itself, without what is painted with it, so a tile the fill reaches is not told from one it does not, and measuring both removes more, never less | 8.7.3 |
| Measuring a tiling cell with more than `MAX_PLACEMENTS` tiles under the rectangles, counted over every space its lattice is anchored to, or one whose `/Matrix`, `/BBox` or steps place no lattice | the cell is cut as if a rectangle covered it whole, and `RedactionWarning::PatternOrMask` names it, when it shows text or draws an image (`a_cell_anchored_past_its_bound_is_cut_where_measured_and_named`, `a_tiling_pattern_whose_cell_shows_text_is_named`) | the tile count bounds the work a lattice of tiny cells under a page-sized rectangle would ask (ruling 1), and what cannot be measured is removed rather than kept | ruling 1, 8.7.3 |
| Measuring more than `MAX_PLACEMENTS` distinct placements of one form | the count in `RepeatedForm` saturates at the cap, which is how a caller tells "too much went" from "something may have survived" (`a_form_placed_more_times_than_the_cap_saturates_its_count`) | a form that invokes itself under a matrix that moves each round makes a fresh placement every time; a count bounds it, where a tolerance on matrices would have to be loose enough to call two real placements one | ruling 1 |
| Telling whether an attached file says what went, where that is encrypted or damaged, is packed in a way that this engine does not undo, or is past the bounds of what is read (256 MiB of all the files of a document, unpacked, and four files each in another) | the file goes, and `RedactionWarning::UnreadFile` names it (`a_file_is_read_for_the_words`); one that a caller has left by `Residue::attachments` stays | what cannot be read may say it, and what cannot be measured is removed rather than kept | 7.11.4 |
| Following more than 4 096 `Do`s of one content stream | the ones past the bound are written back as they were and never resolved — an image they draw is tested against no rectangle, a form not entered — and `RedactionWarning::TooManyXObjects` counts them (`a_stream_of_more_xobjects_than_the_walk_follows_is_reported`) | the walk holds a use per `Do`, and a content stream may be 128 MiB of six-byte `/a Do`s; a page of more than four thousand XObject placements — a map, a tiled scan — has to be told it was not measured whole | ruling 1 |
| Applying a mark that states neither a rectangle nor quadrilaterals | it stays on its page, and `RedactionWarning::UnplacedMark` counts it (`a_mark_that_cannot_be_done_as_it_asks_is_named`) | nothing says what it was to cover, and a page that has it yet is one that is not done. Permanent | 12.5.6.23 |
| Drawing over what a mark covered what it says is to stand there, where an entry of it cannot be read, no face at hand has the letters of its words, or the overlays of one page come to more than 16 MiB | the region is black, and `RedactionWarning::UndrawnOverlay` counts it (`a_mark_that_cannot_be_done_as_it_asks_is_named`, `a_page_is_given_no_more_than_so_much_to_draw`) | a reader is to see that something was there, and other words than those the mark has are not this engine's to put there | 12.5.6.23, ruling 1 |
| Telling apart more than 4 096 regions that the marks of one page cover | those that follow one another are taken together, what stands between them goes too, and `RedactionWarning::JoinedRegions` counts them (`as_many_as_there_are_come_to_no_more_than_are_looked_at`) | every glyph is held against every region, and a file that has as many of either as it has room for asks for their product | ruling 1 |
| The text of a free text annotation, a pop-up's window, a watermark, a redaction's overlay or a caption that holds something no font at hand draws: a letter neither the document's font nor a standard one has — Cyrillic, an `Ā` — or letters that join, stack or are drawn out of their order, as Arabic's and the Indic scripts' are, where none of the document's fonts embeds a program that draws them; each in a build that carries no face for them and an editor that was given none | no appearance is synthesised, or for a caption what it is of is drawn without it, and the annotation renders only if it carries its own (`what_nothing_draws_has_no_appearance`, `letters_nothing_can_shape_are_not_drawn`) | the only fonts a file can leave to its reader are the standard fourteen and the registered collections', and a box of wrong letters or question marks is a wrong appearance: this module draws none rather than one. Permanent for a build without a face; `DocumentEditor::set_stand_ins` gives an editor one | 9.6.2.2, 9.7.3, 12.5.6.6 |
| An appearance whose text's `/DA` does not lex cleanly, or names no font | none, and for a caption what it is of is drawn without it (`a_default_appearance_is_lexed_as_a_content_stream`, `a_free_text_without_its_font_is_in_a_standard_one`) | what such a string names is a guess, and a free text annotation's `/DA` is required. Permanent | 12.5.6.6, 12.7.3.3 |
| The operators of a `/DA` other than its `Tf` and its `g`, `rg` or `k` | they are not read | they are the producer's text, and copying them into the appearance could unbalance its `q`/`Q` or `BT`/`ET` | 12.5.6.6 |
| An appearance for a `Widget` or a `TrapNet` annotation that has none | `add_annotation` inserts the dictionary and synthesises no `/AP`, so the annotation renders only if it carries its own (`the_subtypes_no_dictionary_determines_are_declined`; `every_subtype_of_12_5_6_is_drawn_or_declined` fails if a subtype is neither drawn nor named in `appearance::UNDETERMINED_SUBTYPES`) | a widget's look is its field's, which the form filler builds from the value (`fill.rs`, 12.7) and the annotation alone does not say; a trap network's appearance is its traps (14.11.6.2), worked out from the colours that meet on the page and the inks they print in and printed over everything, so a picture put in their place is ink on the sheet. Permanent, for both; making the traps is [ROADMAP](../ROADMAP.md) FO-24 | 12.5.6.19, 12.5.6.21 |
| An appearance for a `Stamp` that has none, where its `/IT` is `StampImage` or `StampSnapshot`, or its `/Name` holds a character that is not printable ASCII or more than 127 bytes | `add_annotation` inserts the dictionary and synthesises no `/AP` (`a_stamp_says_its_name_or_is_not_drawn`); an image stamp's image goes to `add_image_stamp` | the dictionary of a stamp that is a picture does not say which picture, and a name past ASCII has no letterform in the design. Permanent | 12.5.6.12, Annex C |
| A place on a map whose coordinate system is stated by its EPSG code alone, by a definition with a projection the [design](../design/geospatial.md) does not list, or on a datum whose way to WGS 84 is a grid of differences | `GeoError::Code`, `Definition` or `NoTransformation` from the calls that need it; the system is handed back as the file states it, and what the file's own numbers answer is answered (`a_system_that_is_not_understood_says_so_and_answers_the_rest`) | the registry and the grids are data beside the document, under terms ruling 18 does not admit. Permanent | ISO 32000-2 12.10 |
| Writing a measure of a subtype other than `/RL` and `/GEO` | `MeasureError::Invalid` with `Subtype`, nothing written; one the file has stays as it stands | a dictionary this engine cannot say the meaning of is one it cannot write | 12.9 |
| An annotation without `/AP` whose dictionary has an entry that is present and not what its table says — coordinates or colours that are not finite numbers within Annex C's real limit or not the count Table 175, 177, 178, 180 or 182 asks for, an `/RD` Table 177 forbids, a dash 8.4.3.6 refuses or that is longer than one is read to be, a `/BS /S` Table 166 does not name, an `/LE` name Table 176 does not list, a negative `/LLE` or `/LLO`, a `/CA`, `/ca` or `/LL` that is not a number, a `/Q` other than 0, 1 or 2, a negative `/DA` size, a movie's `/Rotate` or a screen's `/R` that is no quarter turn, a `/Poster` that refers to no image, an `/I` that is no form XObject with a size, an `/IF` name Table 247 does not list, a `/3DV` that names no view of its artwork, a `/BE` whose `/S` Table 167 does not name or whose `/I` is not a number, a `/Cap` that is no boolean and under a true one a `/CP` Table 175 does not name or a `/CO` that is not two numbers, a `/Sy` Table 180 does not name | no appearance is synthesised (`a_malformed_entry_declines_the_appearance`) | what would be drawn from what is left is a shape the producer did not write: one bad element of `/L` re-paired moves every later coordinate, and a forbidden `/RD` read past puts the shape somewhere else. Declining repairs nothing, so no warning is emitted; the annotation is left as it came | 12.5.6 |
| Drawing the words of a Type 3 glyph's procedure as they were, at a use that no rectangle covers, where the glyph goes at another and they cannot become outlines that are the same for every use: in a face that this build has no outlines for, in a text object that `outline_text` leaves, shown without a text object of their own, or by text that sets two states which they go by | they go from the procedure, and so from every use; what else it draws stays, and `RedactionWarning::LostGlyph` names the font (`a_glyph_that_is_shown_in_two_ways_loses_its_words`) | the procedure is the font's: every use of the glyph on every page runs it, and it is not to say what a covered use drew ([ruling 23](../rulings.md), H-11). A glyph for each use would be another code in every string that shows it, in a font that has 256 | 9.6.5 |
| Measuring a glyph procedure that shows glyphs whose procedures show glyphs, past `MAX_PLACEMENTS` streams for one use | the use is removed as though covered, and `RedactionWarning::UnboundedProcedure` names the font and counts the uses (`a_glyph_procedure_that_shows_its_own_glyph_ends_and_errs_toward_removal`). It names the font as well whenever what the procedure draws past where the budget stopped is in no group named for it, whatever removed the use — the glyph's own box included (`a_covered_use_whose_measurement_ran_out_says_so`); a mask's group that the budget cut short, or left nothing to measure with, is named `PatternOrMask` by the state that sets it (`a_group_after_a_naming_that_spent_the_budget_is_named`). What was not measured loses its words as the rest of the procedure does | a procedure can show its own glyph, and a face that branches makes the measurement exponential; the budget is per use (`every_use_of_a_glyph_has_a_budget_of_its_own`), so only such a face reaches it | ruling 1 |
| Subsetting a program `tinker_pdf_font::subset` or `subset_type1` will not rebuild — a CFF whose charstrings can be neither renumbered nor flattened without guessing, a Type 1 program refused by one of `Type1Refusal`'s names, bytes that are no sfnt, CFF or Type 1 program | the program is written through exactly as it arrived, `UntouchedReason::ProgramNotRebuildable` | ruling 2: a document that renders is worth more than one that is small | [fonts](fonts.md) |
| A subset that comes out no smaller than the face | whole face, `SubsetNotSmaller` (`a_subset_that_is_no_smaller_is_refused_and_named`) | the face is both smaller and the one the producer tested — the same reason the builder refuses it | [fonts](fonts.md) |
| Subsetting a font any of whose shown codes resolved only by 9.6.6.4's **closing guess** — read the code as the glyph index — or only by the name the program's `post` table gives the glyph | whole face, `CodeNotMapped` (`a_font_whose_codes_resolve_only_by_guess_is_left_whole_and_reported`) | the guess is not a statement the font made, and two readers are free to guess differently; a glyph dropped on one guess is a glyph the other reader draws and no longer has; and a subset carries no `post` table, so one read by it would leave a reader the guess | 9.6.5.4, 9.6.6.4 |
| Subsetting a font the AcroForm `/DR` names for a field's `/DA` | whole face, `FieldResource` (`a_font_the_acroform_default_resources_name_is_left_whole_and_reported`) | a `/DA` is a promise about *future* uses: the field's value can be retyped and the generated appearance may draw any character the font has, so there is no set to bound | 12.7.3.3 |
| Subsetting a font no walked resource dictionary names — one reached only from a form XObject nothing draws | whole face, `ScopeNotWalked` (`a_font_no_walked_scope_names_is_left_whole_and_reported`) | "no glyphs were shown through it" is then ignorance rather than a measurement | — |
| Subsetting a font a **Type 3 font's own `/Resources`** names | whole face, `Type3Resource` (`a_font_a_type3_fonts_own_resources_name_is_left_whole_and_reported`) | this engine runs a glyph procedure in its font's resources (Table 121), and a reader that does not read them in the *enclosing* scope; the walk runs it in the enclosing scope, so a `/F0` inside a procedure is credited to the enclosing `/F0`, which merely gains glyphs it may not need, and again in the font's resources for what it draws through them, and the Type 3 font's own `/F0` is left whole rather than cut to that walk, whether the page refers to the Type 3 font or has it written into its `/Font` | 9.6.5 |
| Subsetting a font written **directly** into a resource dictionary rather than by reference | whole face, `NotAnObject` (`a_font_written_directly_into_the_resources_is_left_whole_and_reported`) | there is no object to key glyph usage by; the refusal also protects a program such a font *shares* with one that does have an object, which would otherwise be cut to the other font's glyphs | — |
| Subsetting a program a `/FontDescriptor` embeds that **no font dictionary names** | whole face, `NoFontNamesIt` (`a_program_no_font_dictionary_names_is_left_whole_and_reported`) | there is no font, so no encoding and no glyph usage — nothing to subset it against. It is *reported* because a `Rewrite` keeps unreferenced objects unless `garbage_collect` asks otherwise, so every outline is still in the output | 9.8.1 |
| Running the subsetter automatically from `DocumentEditor::save` | it cannot: `save` takes `&self` and the pass rewrites the editor, and `WriteOptions` is a crate below the interpreter that drives the walk. That door writes every program through as it arrived and does not offer to do otherwise | a flag the crate carrying it cannot act on would read as done and do nothing, on the one path where that is a disclosure. The switch is `tinker_pdf::write::SaveOptions::fonts`, which **defaults to subsetting** | [writing](writing.md) |
| Merging what only one document can say of the whole: a second portfolio (`/Collection`), a hierarchy of document parts, an XFA form, a place to open at, preferences of how it is viewed | the document's stands, or it has none, and a source's that is not the same is a typed `MergeWarningKind`, `NotCarried` with its key (`what_one_document_says_for_all_is_told_of`, `what_a_form_leaves_behind_is_told_of`) | each is of its own document's pages, and of two a reader would take one | [design](../design/merge.md) |
| Keeping `/Info` and the XMP packet in step | each `/Info` setter and `set_xmp_metadata` returns `MetadataSync::OtherHalfUnchanged` when the other half exists and was left as it was (`a_caller_supplied_packet_is_written_verbatim_and_uncompressed`) | `tinker-pdf-cos`, whose setters these are, neither parses nor rewrites XML; the caller who is told is the one who can make them agree, with the packet's own model for the one half | [document model](document-model.md) |
| An outline's item whose action is of another kind than going to a place in the document or to a URI, or has more actions after it, as an entry that `bookmarks::of` reads | `Bookmarks::left_out` names it, with the item's place and title and the kind of each action (`what_an_outline_says_beside_its_entries_is_told`); the entry goes where the item does, or nowhere | an `OutlineEntry` has a `Target`, which no other action is; the item in the document stands as it did until another outline is set | 12.6 |
| A heading of a page with no tags that is set as the text around it is, or that differs from it in anything but its size and its weight | not in the outline that `bookmarks::generate` makes, whose `Heading::source` says `Inferred` of those that are (`a_heading_is_stated_or_inferred_page_by_page`) | nothing the page draws says that it is one; a number, a colour or a line of capitals is in the text as often as over it. An entry it should have is one to add to `Generated::entries` | 14.8.4.3 |
| Page labels with no range at page 0, past the last page, numbering from 0, or two at one page | `PageLabelError`, nothing written (`page_label_refusals_write_nothing`) | 12.4.2 requires page 0's entry and Table 159 a `/St` of at least 1; which of two ranges at one page the caller meant is theirs to say | 12.4.2 |
| Text for the codes of an object that is no font a content stream selects, a composite font's descendant among them; of a composite font whose `/Encoding` is no CMap that reads; or of a font that would state more than 65 536 codes or 2²⁰ UTF-16 units | `ToUnicodeError::NotAFont`, `EncodingUnread`, `TooLarge`, nothing written | only a font that is selected has a `/ToUnicode` a reader looks in; a CMap over codes nobody knows says nothing; and what is written is bounded as what is read is | 9.5, 9.7.5, 9.10.3 |
| An article with no bead, or a bead on a page that is not there or of no area | `ArticleError`, nothing written (`an_article_that_leads_nowhere_is_refused`) | Table 160 has an article name its first bead, and a bead is a place on a page | 12.4.3 |
| A page's transition by a direction Table 162 keeps for other styles, at a scale of nothing or below, or in a time below nothing | `set_page_transition` returns false, nothing written (`PageTransition::is_writable`) | a viewer that goes by the table has nothing to show for it; one that a document has all the same is read as it says | 12.4.4 |
| A second attachment under a name already filed | `AttachError::NameTaken`, nothing written | two entries under one key is a tree a reader resolves by whichever it reaches first | 7.9.6 |
| An attached file read back, replaced or detached by a name nothing is filed under; read back or replaced by one that two are | `AttachError::NotAttached`, `AttachError::NameShared`, nothing written | which of two files is meant is not to be told by the name they share; `detach_file` takes both out, since both are what the name says | 7.9.6 |
| Reading back an attached file that is not in the document, or whose stream is missing or cannot be decoded | `AttachError::Unreadable` | a specification may name a file outside the document, and no bytes are made up for one; it can be replaced and detached all the same | 7.11.3 |
| A portfolio with two fields of one key, two folders of one number, or two of one name in one folder; one without a folder that a file is in; one sorted by a field that it has not; a folder's name that no file can have; and what is listed of a file and is not of its field's kind | `PortfolioError`, nothing written (`a_portfolio_that_cannot_be_is_refused`) | a reader takes a field by its key and a folder by its number, and which of two was meant is the caller's to say; a file whose folder is gone is in none | 12.3.5, 7.11.6 |
| A portfolio shown by a navigator, where the document has none | `PortfolioError::NoNavigator`, nothing written | a navigator is a program that the document carries, and none is made here | 12.3.5 |
| A MIME type that cannot be a name, or a date 7.9.4 cannot spell | `AttachError::MimeType`, `AttachError::Date`; `set_creation_date` returns `None` | a `/Subtype` with a space in it is not a MIME type, and a year of five digits is not a PDF date | 7.9.4 |
| A language that has not the shape of a language tag, such as `en_US` | `set_language` returns false, nothing written (`a_language_that_is_none_is_refused`) | `/Lang` is a tag of BCP 47, and a reader makes nothing of what is none; an empty one is written, since it says that the language is not known | 14.9.2.2 |
| A viewer preference page range from page 0 or backwards, or zero copies | `set_viewer_preferences` returns false (`ViewerPreferences::is_writable`) | Table 147 numbers pages from 1; which of two numbers the caller meant is theirs to say | 12.2 |
| Sanitising the bytes an incremental save keeps | nothing is refused; the original objects stay in the prefix, as redaction's do | 7.5.6: an update appends. The report says what left the *document*; only a rewrite makes that what left the *file* | [writing](writing.md) |
| A link left with neither `/A` nor `/Dest` after sanitising | the link leaves its page's `/Annots` with its action, for its action's reason (`actions_alone_leave_the_scripts`) | 12.5.6.5: a link exists to be followed, and the strict validator refuses one that goes nowhere | 12.5.6.5 |
| Removing an element from an array other than one in an action slot or `/Annots` | never done; an action found there stays | a name tree's `/Names` is positional pairs, and one element out would shift every key onto the wrong value | 7.9.6 |
| Removing an action's `/Next` successors that are not themselves removed | they go with the action when nothing else reaches them | the chain is part of the action (12.6.2); what else still reaches stays | 12.6.2 |
| Reading an XFA form's scripts to decide what to keep | `/XFA` is removed whole under `javascript` (`Removal::XfaForm`) | XFA's packets carry `<script>` elements this engine does not parse | [forms](forms.md); [ROADMAP](../ROADMAP.md) AN-27, AN-30 |
| Changing how a page's object is drawn where it cannot be: under a matrix that draws nothing, or where the one in force cannot be undone; by a number its operator does not admit; in a colour space or a pattern the page's resources do not name, or with another number of components than the space has; and where 64 graphics states are saved already | `EditError::Singular`, `BadNumber`, `NoSuchResource`, `BadColor` and `TooDeep`, each naming the object, and nothing written (`a_state_edit_that_cannot_be_made_is_refused`) | the object would be drawn otherwise than asked, or not at all: the interpreter opens no `q` past the sixty-fourth | 8.4.2, 8.6.8 |
| Scaling or turning a **stroked** run that cannot leave its text object: one in marked content opened inside the object, or in an object that clips by its outlines | `EditError::SplitsSequence` and `ClippingText`, and nothing written (`a_run_that_cannot_be_set_apart_is_placed_or_refused`) | a text matrix scales no stroke (9.3.6 has its width in user space), and the CTM cannot be changed inside `BT`; ending the object there would cut the sequence in two, or clip what follows by less. Permanent | 8.2, 9.3.6, 14.6.1 |
| Giving a run, by `apply`, a character its font cannot show: one no code of it stands for, or one its own program has no glyph for, left out of a subset or never in the face | `EditError::NoCode` and `NoGlyph`, each naming the character and the font, and nothing written (`a_character_the_font_cannot_draw_is_refused_by_name`) | the run would draw `.notdef`, or a glyph that says something else, and `apply` writes no font and changes none. `apply_with_faces` shows the character | 9.10.2, 9.6.6.4 |
| The scene of 3D artwork in another format than U3D | `ArtworkError::Format`, naming it (`an_artwork_that_is_not_read_says_why`); the annotation and its views are read all the same | PRC is read by its standard, ISO 14739-1, and the `/STEP` of ISO/TS 24064 by that one. **Not permanent** for PRC: [ROADMAP](../ROADMAP.md) AN-11a | 13.6.3 |
| Playing a medium, opening a player or a window for it, fetching a file that it names outside the document, or writing one for a player | never done: `Page::media` and `Document::rendition` say what is asked, and `Document::embedded_file_data` has the bytes of a file that is in the document | which players there are, whose windows and whose network they are, and what a person wants to see and hear, are the host's to know. Permanent | 13.2 |
| A rendition that is not to be played whatever its host has | `Rendition::non_viable` says why, the first reason there is, and `Rendition::choose` passes it by; what it states is read all the same (`what_has_to_be_honoured_has_to_be_known`) | what an `/MH` asks has to be honoured, and nothing says how to honour what no table has. Permanent | 13.2.2 |
| The samples of a sound that a `/CO` compresses, that is written in a way Table 294 does not have, or whose samples have no bits or more than 32 | `SoundError`, naming what the dictionary says (`a_sound_without_samples_says_why`) | no standard values have been defined for `/CO`, and what no table has cannot be read. Permanent | 13.3 |
| The samples of a sound that is in a file of its own | `SoundError::External`; the file is `Sound::file_data`'s, as it is | it is an AIFF, a WAVE or an AU file, whichever its host's player reads, and nothing in the document says what it holds. Permanent | 13.3 |
| The square of a cross-section as wide as the artwork gets while its motions play | it is as wide as the diagonal of the box round the artwork at rest (`a_square_is_as_wide_as_all_there_is`) | a scene's motions are read, and nothing lays them on its nodes yet. **Not permanent**: [ROADMAP](../ROADMAP.md) AN-11c | 13.6.4.6 |
| A text down a column, a run's or a placeholder's value, with a character neither the run's font nor any face at hand shows | `EditError::NoCode` and `NoGlyph`, and nothing written (`a_value_nothing_shows_changes_nothing`) | along a line it would go in a standard font under its name, and a simple font writes down no column. A face that has it, handed over, shows it | 9.7.4.3 |
| Embedding a face for a value from a program that is no `sfnt`, a bare CFF or a Type 1, or one whose licence keeps it out of a document | the face is passed over for the next at hand, and `FaceWarning` names the one that was used | the shaper reads an `sfnt`'s tables; what the licence of a face forbids is not this engine's to do | 9.9.1 |
| Naming a paragraph by a text none of the page's holds, or several do | `EditError::NotOneParagraph`, with the places of those that hold it, and nothing written (`a_paragraph_is_named_by_a_text_it_holds`) | which of them is meant nothing says, not even that one says that text and no more. A longer text, or its place, names one. Permanent | — |
| A text a paragraph's box has no room for, nor an area given with it | `EditError::Overflow`, with the text of each line that would stand outside, and nothing written (`overflow_is_refused_and_changes_nothing`) | what is beside a paragraph on its page is not the paragraph's, and nothing in the file says which of it is free. The caller who knows gives the area. Permanent | — |
| A paragraph's text where every clip its runs are drawn under would cut some of it | `EditError::CutByClip`, naming the run, and nothing written (`what_a_clip_would_cut_is_refused`) | no operator draws outside a clip, and a run is not taken out of the graphics state it is drawn in. Permanent | 8.5.4 |
| Finding a placeholder over the end of a line, or one part of which a page draws and a form it draws the rest | it is not found: its `count` is 0 | its value has one line to stand on, and nothing on a page says that the text of one line goes on in another. Permanent | — |
| Showing a run in another font where a glyph of it has no text, or in another font or size where it is written with more operands than are read | `EditError::NoText` and `PartlyRead`, and nothing written | what the run says is not known whole, so what would be shown again is not what it shows. Either may be given text instead | 9.10.2 |
| Keeping a structure element's claim on what a form draws where an edit copies the form | the copy keeps the form's marked content, its `/MCID`s with it, and an `/MCR` whose `/Stm` names the form goes on naming it, so what the copy draws is claimed by no element (`a_copy_of_a_form_is_claimed_by_no_element`) | `page_objects` writes what the elements of the structure tree say of a text it changes and nothing else of it, and claiming the copy's sequences is an edit to what they hold. **Not permanent**: [ROADMAP](../ROADMAP.md) SD-08 | 14.7.4.2 |
| Paying for the walk on a save that changed one annotation | `FontPolicy::Keep` on `write::save`, or `DocumentEditor::save`, which does not subset | the pass is whole-document and order-dependent and costs a full interpretation of every page. The default is `Subset`, because forgetting costs a disclosure and paying costs time | [writing](writing.md) |

## Verified

- `crates/tinker-pdf/tests/repair_on_demand.rs` — a document damaged in each way that an
  open finds and each that only reading its objects does, repaired before it is edited:
  every edit is in what is saved, in a rewrite and in an update, and what is saved is
  read as it is written. The mode that refuses a repair names each damage, in hand and
  streamed, and refuses no sound document, committed fixtures among them. A structure
  tree with each thing that can be wrong with one is told of it by name and mended to the
  tree the test states, object for object, and arbitrary trees have nothing wrong with
  them once they are mended.
- `crates/tinker-pdf-cos/tests/revisions.rs` — a document rolled back to each
  revision of files saved one to three times, over seven layouts of the first
  save, is that revision's bytes, rewrites as a fresh open of them does and
  takes an edit as it would; and `tools/tpdf/src/revisions.rs` runs the command
  over the committed fixtures, one of them encrypted, saved again: what it lists,
  each line of a comparison both ways, and the file each revision is written to.
- `crates/tinker-pdf/tests/merge.rs` — documents of three pages, each as wide as
  no other, with links, actions, chains, an outline and an opening entry that say
  pages every way there is, put after, before and inside one another: what each
  page says of pages is what it said in its own document, in an update and in a
  rewrite. Documents with something alike, something of their own and something
  no other has under each kind of name: every tree holds what the policy has it
  hold, each entry told whose it is by what it says. Documents of four pages with
  an outline or none and labels or none, each put into each other at every index
  and all into one: the outline and the labels are those worked out from what each
  says alone, in both modes. Outlines that hang together wrongly, one way each: the
  joined one is what a reader meets of them, and the validator finds nothing wrong
  with it.
- `crates/tinker-pdf/tests/insert_converted.rs` — a document of each format that
  opens, one at a time at the front of a PDF, inside it and after it, and all of
  them between two of its pages: each page put in is held, pixel for pixel, word
  for word and link for link, to the page of the opened document it came from, and
  each page around them to what it was, in an update and in a rewrite.
- `crates/tinker-pdf/tests/incremental_reopen.rs` — an edit appended through
  `write::append` reads, page for page, as a fresh open of the file and its
  update ([writing](writing.md) gives the cases); `edit/tests.rs`'s
  `the_changed_numbers_are_the_sections_objects` holds `changed_numbers` to
  the rows of the section `save_update` writes.
- `crates/tinker-pdf/tests/page_objects.rs` — a page of one object of each kind
  reads as what the builder wrote, field by field, and again with its content
  cut before every operator; image objects match `Page::images`' placements; a
  colour reads as an operator, a named space or a form's inheritance set it; a
  composite font's run reads through its mapping, and a run whose font nothing
  holds has no glyph; a hidden layer is named on what it hides, a form's
  children among them; a page reads as its editor has it, moved and appended
  to, and with the resources it inherits. An empty edit list leaves every page
  of every committed document untouched. `content_grammar_support` is 8.2
  transcribed — which operators each graphics object admits, their operands, and
  what has to be closed — and every stream an edit writes is held to it, with
  the strict validator beside it. A page with an object of each kind removed is
  the page built without it to the byte, at two scales, with every other
  operator's bytes kept and the text left where it was; and one with an object
  moved, recoloured, blended or dashed, or a run given other text or another
  font, is the page built with it so. A page with an object of another inserted,
  one with its objects in another order and one with a caller's operators drawn
  between two of its objects are the pages built so, whatever state each object
  takes over and whatever the other page calls its resources. The same edits
  inside a form draw as the form built so, a transparency group as well as one
  that is none, and what else draws the form, by each way a document has, draws
  what it did. `determinism.rs` holds a page with one edit of each kind to one
  picture and one file on every target ([determinism](determinism.md)). The fuzz
  target `page_objects` edits a page of any content as its input says and holds that
  a refused list changes nothing, that the page beside it draws what it did and that
  the saved file reads back; `paragraph_edit` has the paragraphs of such a page say
  other texts and holds the same of that, and that one given the text it has is left
  alone. `crates/tinker-pdf/tests/fuzz_seeds.rs` replays the seeds of both, whole, cut
  and changed, and validates what each saves.
- `crates/tinker-pdf/tests/placeholders.rs` — pages of the builder with placeholders
  shown whole, cut between two runs and two fonts, kerned, by each operator that shows
  text, in a form and in a composite font's codes read back with every value in the
  place of what stood for it. What stands beside each is held glyph by glyph to where
  it stood, under spacing, scaling, a rise, a turned and a mirrored line, and with a
  value wider, narrower and of nothing; and a page drawn so is the page built so, to
  the byte. Where a value held to each edge or to the middle stands is held to where
  the font's widths put it, over two runs in two fonts, on a line that reads from the
  right and down a column. The files saved are held as the edits' are.
- `crates/tinker-pdf/tests/placeholder_faces.rs` — values the font of their
  placeholder lacks characters of, in both builds. A Greek and an Arabic one in a
  Latin subset read back, in faces handed over and with none, and in those are drawn as
  the page built with the shaper's glyphs is, to the byte; what each is embedded with
  is the glyphs shown. Values in Devanagari, Tamil, Thai, Khmer, Hebrew with its
  points, Georgian and one that mixes directions read back as given. Where each glyph
  stands is held to the shaper's own positions with the spacing, the scale, the rise
  and the matrix of its run, down a column as well, and beside a Type 3 font to the
  size its letters are drawn at. `determinism.rs` holds a page of values to one file on
  every target ([determinism](determinism.md)).
- `crates/tinker-pdf/tests/content_filter.rs` — a filter hears every operator of a
  page once, with the state before it and none of what a form draws; the streams
  that change are written, one that several pages draw once for all of them, and no
  other; a form keeps its entries as the file states them; what is refused leaves
  the editor clean; and a page draws what a filter wrote. In
  `tinker-pdf-content`, `filter.rs` holds the reading to the interpreter's own over
  the content fuzz targets' seeds, and what a stream reads as afterwards to what was
  said of each operator, over arbitrary streams.
- `crates/tinker-pdf/tests/content_clean.rs` — each kind of stream a page names is
  cleaned once, an image is not, and both pages of the document draw what they did;
  streams that pages share, alike and otherwise; `q` and `Q` counted over streams that
  leave paths, text objects, images and saves open, past the depth the interpreter
  keeps too; the colours and the sequences of a tagged page that leaks its state, with
  what a stamp and an appended stream then draw; and over arbitrary content in any
  number of streams, that it reads as the operators it did and is clean after one
  cleaning. `determinism.rs` holds every fixture to its render and its text, and the
  file of one cleaned page to a fingerprint (`a_cleaned_page_is_the_same_bytes_on_every_target`).
  The write benches time a hundred pages cleaned and saved.
- `crates/tinker-pdf/tests/content_clean_census.rs` — run by hand over the fetched
  corpora, of whose files it reads one in sixteen, which their paths say: each page is
  drawn before its document is cleaned and saved and after, and is to come to the same
  bytes, its `q` and `Q` as many. By itself it does so over the documents of
  `testdata/`.
- `crates/tinker-pdf/tests/text_to_outlines.rs` — a page of a TrueType, a CFF and a
  Type 1 font, filled, stroked and both, upright, scaled, raised and turned, is the
  same picture to the byte after its conversion and holds no text and no font, and so
  is one that clips by its glyphs in each of the four modes; what a text object clips
  by, with others around it, inside it and after it; a document converted, saved and
  opened again over each kind of stream a page draws, a form drawn in several states,
  a form that draws itself, pages that share their content and one page apart from the
  others; a page of two Type 3 fonts, one with resources of its own and one without,
  whose glyphs are coloured, give their shape alone, and draw images, forms, shadings,
  patterns, masks, themselves and what shows them; each reason text stays for, with what it says and the
  picture unchanged; and
  over arbitrary pages of text state, text objects opened and closed anywhere,
  translucent paints, masks, paths, forms that draw one another, tiling cells and
  glyphs whose procedures are as arbitrary, that
  a page draws what it drew and holds no text but what is said to stay.
  `determinism.rs` holds the file of one such page to a fingerprint
  (`an_outlined_page_is_the_same_bytes_on_every_target`).
- `crates/tinker-pdf/tests/recolour.rs` — a page that states its colours by every
  operator there is, itself and in a form, the cells of a coloured and an uncoloured
  pattern, a mask's group, an appearance and the glyphs of a Type 3 font, is in each space
  its own render converted in the test, and no stream of it states a colour in another;
  calibrated colours, default spaces and those that name them, colours in force across
  saves and forms, fonts that share their procedures and none of their resources, and what
  brings none; images of each depth and codec, by their samples and by the page, with each
  kind of mask, in the content, drawn in several ways and nowhere; shadings of each type
  and each kind of function, by what the function gives and by the page, painted by `sh` and
  through patterns, in several ways, with a function or a palette of their own; colorants,
  by their plates and by what stands for them, wherever a space leads to one; what
  annotations and fields state; what is not read and which images, shadings and colorants
  stay; and over arbitrary pages of such streams, that each is drawn converted and converts
  to nothing more. The units of `recolour/functions.rs` hold each way of converting a
  function to what it is of between its samples too.
- `crates/tinker-pdf/tests/trim.rs` — a page with an object of each kind inside a rectangle,
  across its edge and outside, in the content and in a form, against the objects read from it
  and its own render, for the rectangle kept and for it taken out; pages with boxes of their
  own, one of them rotated, each box with margins outward and inward, both ways, against the
  objects the test places; then each kind by itself, with what becomes of its operators word
  for word: paths that clip, text by every operator that shows and moves it, text that clips,
  images and shadings with their names, forms drawn in two places, by two pages, by an
  annotation and without a box, masks' groups, glyphs by procedures, content that leaves
  saves, text, paths and images open, images edge to edge and text painted as one; what is
  not read; and over arbitrary pages of such streams, that each draws in what is kept what it
  drew and nothing elsewhere, or is said to stay. For auto-crop, pages whose marks the test
  knows, one of them turned and one with a crop box, each against those marks, the box the
  analysis reads and the part of the page's render that is in it. The units of `trim/runs.rs`
  hold which images stay of those that are put together, and those of
  `content_filter/marks.rs` what a clip lets through.
- `crates/tinker-pdf/tests/text_editing.rs` — pages the builder tags, with a paragraph
  of each alignment, lists, tables, notes, spans and links, and pages it does not, of
  prose, columns and headings, read as the paragraphs drawn, field by field: their
  lines, their runs, their element, their box and how they are set. The same pages, with
  a word of one paragraph another, say that and all else what they said.
- `crates/tinker-pdf/tests/paragraph_fonts.rs` and `font_gains.rs` — a text shaped with
  the font of its paragraph has the glyphs the whole face has for it, its ligatures and
  joined forms among them, by their numbers in the program and their codes; and a font
  given a text it lacks characters of gains the glyphs the text needs and no other, by
  count and by number, in each kind of program, with their widths, their names and what
  they read as.
- `crates/tinker-pdf/tests/paragraph_edits.rs` — paragraphs given other texts. Where the
  lines are broken and where each word stands on them is held to a page the builder
  typesets with the new text, for each alignment, over runs of several fonts, sizes and
  colours, drawn by each operator that shows text and in a form; pages of random words,
  broken, spaced and coloured at random, read back as what each is given, inside their
  box; and what is drawn over a box is seen over it after.
- `crates/tinker-pdf/tests/paragraph_room.rs` — texts there is no room for, refused with
  the lines that would stand outside, or with the run a clip would cut, and the document
  as it was to the byte; and those there is room for once an area is given, a line is
  set tighter or another run shows a word.
- `crates/tinker-pdf/tests/text_directions.rs` — paragraphs from the right and of both
  directions, in Hebrew and Arabic with words of Latin and numbers, read as the text
  their lines are drawn from; given another text they are the page typeset with it, and
  extraction has them line for line as what they say, over random words, runs, colours,
  clips and sequences.
- `crates/tinker-pdf/tests/text_columns.rs` — paragraphs down columns: a Japanese one
  given another text is the page typeset with it, its marks in the forms a column has
  for them, and so are random ones.
- `crates/tinker-pdf/tests/text_statements.rs` — what sequences and elements say of a
  text that changes, read from the property lists and the structure tree of the file
  saved.
- `crates/tinker-pdf/tests/editor_stamp.rs` — a stamp over paints on top and
  one under beneath; the page's own content streams are the same objects,
  unredefined by the update, with the same bytes; two pages sharing one
  `/Resources` are stamped independently, neither touching the shared object
  and the new name stepping past an existing `Stamp0`; a page ending with a
  stray `cm` is bracketed and the stripe lands at the page's scale, and so
  does one whose `cm` precedes a `q` it never closes; a hidden layer the page
  leaves open is closed before the stamp, which shows; a page whose text used
  `TD` is bracketed, so a stamp positioned with `T*` lands where it would on a
  blank page, while one that used `Td` is not; inherited
  resources are copied onto the page and the tree node is not in the update;
  another document's page stamps as a form with its image, and leaves its
  structure's marks behind and brings its layers; pages brought in together
  share what they draw with; a stamp in a marked sequence stands outside
  whatever the page left open; stamps found in the saved file are drawn as
  another form, and taken off, which leaves the page's picture, its content and
  the count of the file's objects as they were
  (`a_stamp_is_changed_and_taken_off_again`); and a page whose annotation is
  flattened renders pixel for pixel as it did, at every turn, with and without
  `NoRotate` and in its layer; every saved file is clean under the strict
  validator.
- `crates/tinker-pdf-cos/src/edit/unstamp.rs`'s tests — over pages whose
  content changes the state, leaves a save, a text object or a sequence open,
  or closes more than it opened, stamps over and under taken off in every
  order leave the page's own streams and its own or inherited resources; a
  drawing is found in streams joined and parted between any two tokens, and
  nothing that only looks like one is; and what is deleted is what nothing
  reaches.
- `crates/tinker-pdf/tests/page_ranges.rs` — a table of lists of pages has every
  form of the grammar, over documents longer and shorter than it asks for, and
  another every way of being none, each with the item and what is wrong with it
  (`every_form_of_the_grammar`); a list of numbers alone names what counting them
  out names, over every text of up to six of the characters it can have; a list
  held to a document is refused for each page, range and item the document has
  nothing for; and the sides of a stack, in either order of its backs and with the
  last one missing, come out as the pages of its sheets. In `tools/tpdf`,
  `--pages` in every form is the facade's list of it, over what is read
  (`page_lists_are_the_facades_grammar`), what is written and each piece of a
  `split` (`split_writes_a_file_for_every_form_of_an_item`), and `collate` puts
  scans of one file and of two together, their pictures with them
  (`collate_puts_the_sides_of_a_stack_together`).
- `crates/tinker-pdf/tests/geometry_edits.rs` — one function writes a document
  whose page draws and states something of every kind that lies somewhere on a
  page, and its twin, written from the start as a change is to leave it, with no
  `cm` that makes up for it: boxes stated and moved within others, origins made
  the corner of pages turned every way and cropped, and what the page tree hands
  down written on the pages come out as the twin, in their pictures byte for byte,
  their boxes, text, annotations, links, viewports and whatever leads to them, and
  no page takes anything of a node any more (`boxes_origins_and_inheritance`); and
  so do pages of every turn that are scaled, put on larger and on smaller paper,
  magnified, given margins and given a bleed (`scale_resize_and_margins`). A page
  whose turn is flattened is shown as it was, pixel for pixel, with everything that
  stands on it (`rotation_flattens_into_content`). A page with a `/UserUnit` comes
  out of each of these, and of a stamp, an imported page, a drawing, a watermark
  and a text layer put on it, as the page does that has the same said in points
  (`placements_on_user_unit_pages`).
  Insets leave the part of the picture that is so far from its sides at every
  turn; what a page draws beyond its edge is a bleed and never on a margin; a page
  at two places is changed at the one; a header put on before a change is replaced
  and taken off after it; and what is refused changes nothing.
  `crates/tinker-pdf-cos/src/edit/space.rs`'s tests hold everything that is said
  anew to numbers worked out by hand, for a page that is moved, one that is made
  larger, one that is turned and one on other paper, and `boxes.rs`'s what a tree of
  nodes hands down.
- `crates/tinker-pdf/tests/drawn_pages.rs` — what `Stamps` draws on a page of
  any turn and crop box is, pixel for pixel, the same calls made on a new page
  as large as that one is shown
  (`what_is_drawn_stands_where_the_page_is_shown`); what drawings share is
  written once and two alike are one form; they are laid over and under the
  page in the order they were drawn; in a marked document they are artifacts,
  and one that conforms to PDF/A-1 or PDF/A-2 still does; and a drawing goes
  with its page, and is at one place of a page at several.
- `crates/tinker-pdf/tests/outline_settings.rs` — an outline of every kind of
  place, in colours and styles and with titles that are hard to write, and that of a
  file another producer wrote, are the same outline after they are written as text in
  each form, read from it and set in the document, in an update and in a rewrite; and
  an outline whose items do what no entry says is read with each such thing told. The
  outline generated of each committed book is the headings its structure tree tags,
  read from the tree and the text of the pages, in their places and nested by their
  levels; read as if it had no tags, each has the same headings, inferred; and a
  document with tagged pages and one that is not has those of each page, by either.
  Every value of the language, the page mode, the page layout and the marks is set on a
  built document, on a fixture and on one that states others, one after another in an
  editor and by itself, and read back from it, from an update and from a rewrite. In
  `bookmarks/forms.rs`, both forms are held to texts written out by hand, each defect
  of one to its line, and arbitrary entries to what comes back of them.
- `crates/tinker-pdf/tests/thumbnails.rs` — the pages of a built document of three
  shapes, one of them turned, and of two fixtures are given thumbnails in colour and in
  grey, and each read back, from an update and from a rewrite, is the render of its page
  at that scale, sample for sample. They follow their pages when those are moved, are
  drawn again as a page is by then, and are taken out with nothing left of them. One of
  another producer's is read by its space and its `/Decode`, in samples of two, four and
  twelve bits, and refused where it is not whole.
- `crates/tinker-pdf/tests/threads.rs` — articles over several pages, two of them on
  one, written in an update and in a rewrite: what is read back is what was given, each
  bead leads to the next and the one before and is on its page's list, they go where
  their pages go, and what is replaced or taken out leaves no bead in the file. A page
  for each style of transition, with each thing it goes by, says it in both modes and
  nothing once it is taken out.
- `crates/tinker-pdf/tests/toc.rs` — the contents of an outline of three
  levels extract as its titles and the places of its pages, each entry as far
  in as its level and its dots in columns
  (`the_contents_page_reads_as_the_outline`); every link of contents over
  several pages goes where the outline's entry goes and covers what the entry
  says (`entries_link_to_their_targets`); labels are printed and stay with
  their pages; long titles wrap and break across pages; contents read from the
  right are mirrored; a tagged document keeps every PDF/UA rule it kept, with
  the contents in its tree, and one that conforms to PDF/A still does; and what
  cannot be made is refused, changing nothing. The determinism suite holds the
  bytes and the pixels of two pages of contents
  ([determinism](determinism.md)).
- `crates/tinker-pdf/tests/pagination.rs` — a table of texts, sets of pages and
  what each page then says (`tokens_expand_per_page`), and every way a token
  can stand for nothing; the header and the footer of a tagged document's pages
  stand where the margins say, are in artifacts that say what they are and in
  no element, and break no PDF/UA rule the document kept
  (`headers_and_footers_pass_the_artifact_rules`); they stand as the page is
  shown at every turn; long texts stay clear of each other and of the margins;
  what is changed is the header alone, and what is taken off leaves every page
  its picture and its content to the byte and the file the objects it had, over
  committed fixtures and pages whose content leaves its state changed or open,
  in both write modes (`update_and_removal_restore_the_render`); sets are told
  apart after their pages were brought into another document, and a page the
  document names at several places has the number of each; another producer's
  records are kept; and a document that conforms to PDF/A still does.
  `crates/tinker-pdf/src/marks.rs`'s tests hold what is read as a record to
  being one.
- `crates/tinker-pdf/tests/bates.rs` — the numbers of three documents run on
  from each to the next, each page bears its own and the report of each
  document is what its first and its last bear
  (`numbers_run_on_across_files`); a page without room leaves a gap that is
  named; a document that cannot be numbered leaves the counter where it was;
  numbers and headers are found, changed and taken off apart; and numbers that
  are taken off leave every page its picture and its content to the byte and
  the file the objects it had, over the files and the pages the headers are
  taken off, in both write modes (`removal_restores_the_render`). The
  determinism suite holds the bytes and the pixels of a page with a header and
  a footer and of numbered ones ([determinism](determinism.md)).
- `crates/tinker-pdf/tests/watermark.rs` — a text, an image, a page and an SVG
  at every kind of setting, over the page, under it and as an annotation, are
  the picture of the same thing drawn through a matrix the test works out
  itself, and taken off leave the original picture to the byte
  (`watermarks_place_and_remove`). One stands as the page is shown on turned
  and cropped pages; a background reaches every corner at any angle; an
  annotation is where 12.5.6.22 has a reader put it on paper of another size; a
  removal leaves each page its content and the file its objects and its layers;
  what was put on is read back, changed where it is, and put on the one of a
  page's places that was asked for; one in a font that is only named has its
  letters where the text itself has them, in a build with a face for it and in
  one without (`a_text_in_a_font_that_is_only_named_is_a_watermark`); one for
  paper alone is drawn by a render for print and by none for a screen, and the
  other way about, in a layer and as an annotation (`usage_is_honoured`); and
  what a document claims of itself holds after it or the watermark is refused
  (`a_watermark_keeps_what_the_document_claims`).
  `crates/tinker-pdf/src/watermark.rs`'s tests hold the geometry, and
  `crates/tinker-pdf-cos/src/edit/layers.rs`'s the layers that are added and
  taken out. The determinism suite holds the bytes and the pixels of a page with
  three of them ([determinism](determinism.md)).
- `crates/tinker-pdf/tests/print_marks.rs` — where every mark stands is worked out
  anew from the boxes of the page, with and without a trim box and a bleed box, with a
  bleed on two sides, under a crop box that shows no more than what is left, on a small
  page, turned each way and in units of two points; and found there in what `add`
  answers and in the pixels of the page that is saved and opened again, which has
  nothing else outside its bleed
  (`marks_sit_at_the_geometry_computed_from_the_boxes`). The plates of a square have
  the ink and the tint it is of and no other, and those under a line and a target all
  have some (`the_bars_are_in_the_inks_of_the_page`). Each is an annotation as 14.11.3
  has it; the information reads upright; marks are put in the place of older ones and
  taken off; what was not shown is not; and archival documents of every part keep to it
  (`marks_keep_what_the_document_claims`). The determinism roster holds the bytes and
  the pixels of a marked page ([determinism](determinism.md)).
- `crates/tinker-pdf/tests/impose.rs` — where every layout puts a page is worked
  out anew from the size of the paper and of the page: grids of 2, 4, 6, 8, 9 and
  16 by row and by column, from the left and from the right, with gaps, margins and
  borders, booklets, tiles, and posters with their overlap
  (`placement_matrices_are_recomputed`). A sheet is drawn as the pictures of its
  pages are, put where the matrices say (`n_up_sheets_render_as_placed`), whatever
  the turn, the crop box, the unit and the annotations of a page; and what is
  imposed is a sound document of its own, its pages in it once. The order of a
  booklet of 1 to 17 pages is worked out by folding, and its sheets are drawn so
  (`booklets_order_and_place`). A tile is the picture of its region of the page,
  byte for byte (`tiles_render_as_their_regions`). The sheets of a poster have the
  strip asked for in common, and their marks stand where the test works them out
  (`posters_overlap_and_mark`). `tpdf impose` writes the file the facade does for
  every layout (`impose_does_what_the_facade_does`), and the determinism suite
  holds the bytes and the pixels of a sheet ([determinism](determinism.md)).
- `crates/tinker-pdf/tests/split.rs` — the pieces of a generated document by
  counts of pages and by its outline are the pages and the names they are to be,
  and each is a sound document with the text, the outline and the labels of its
  pages and with no other page object (`count_and_outline_splits`); items out of
  the order of the pages, several on one page and none that goes to a page are
  told apart, and a piece is made of any pages. By size no piece is written larger
  than the limit, but for a page that is over it by itself, which is a piece by
  itself and is said to be, and none would hold one page more
  (`size_splits_stay_under_the_limit`). Blank pages part a document and are in no
  piece, and a page with anything on it parts none (`blank_separators_split`).
  `crates/tinker-pdf/src/split.rs`'s tests hold the names, and
  `crates/tinker-pdf-cos/src/edit/removed.rs`'s what is taken out of a document
  with a page, kind by kind, with nothing left that leads to one. `tpdf split
  --by` writes the facade's pieces, each under its name, and nothing where there
  is nothing to split by (`split_by_writes_the_pieces_of_the_facade`), and those
  of the outline fixture have their own pages and no other in them
  (`split_by_leaves_the_other_pages_of_a_fixture_out`).
- `crates/tinker-pdf/tests/page_maps.rs` — maps of every kind over documents of
  several lengths put the page expected on each page and on no other, over what
  it draws and under it, by the forms it has and by the picture
  (`maps_place_the_expected_pages`). A page that is turned, cropped, of another
  unit or has an annotation is laid as it is shown on pages that are; where it
  is put is recomputed; it is written once for all the pages that have it; on a
  tagged page it is an artifact; and what cannot be laid changes nothing. With its
  layer hidden each page is the picture it was, and with it shown the picture it
  is with no layer (`overlays_in_a_layer_toggle`). `tpdf overlay` writes the file
  the facade does (`overlay_does_what_the_facade_does`), and the determinism suite
  holds the bytes and the pixels of a document with pages laid on it
  ([determinism](determinism.md)).
- `crates/tinker-pdf-cos/tests/page_operations.rs` — every way of changing
  the page order over a page tree with a node that hands its pages resources,
  a size, a crop and a turn, each page read afterwards as it was; delete,
  move, rotate, insert, import, keep, append; a page kept twice, and one a
  document names at several places, changed at one of them; each saved in both
  modes. `crates/tinker-pdf-cos/src/edit/part.rs`'s tests read every object a
  page made one of its own brings: its annotations and what they name, a
  field's second widget and the structure's second items.
- `crates/tinker-pdf-cos/tests/removed_pages.rs` — every page of documents whose
  outline, named destinations, links, structure, form, articles, parts and actions
  go to pages in every way there is taken out, by itself, with another and as all
  but one, in each mode of saving: nothing in the file leads to a page that is not
  in the page tree, and one that collects has none. The outline and the structure
  that are left are written out in the test, the elements held to the tree that
  finds them, and so is what the document opens with; a page put back is as it was;
  a page that came with an edit goes as well; and a signed save leads to none. Other
  suites that take pages out hold what they save to the same check
  (`removed_support`), and `crates/tinker-pdf/tests/split.rs` holds a document that
  claims PDF/UA-1 to the rules it kept, as a piece and with its pages taken out.
- `crates/tinker-pdf-cos/tests/editor_to_unicode.rs` — text added to a simple
  font keeps its encoding's and its `/ToUnicode`'s, and to a composite one is
  written in the widths of its codes; a code no string shows is named and left;
  adding nothing writes nothing; and each refusal writes nothing.
- `crates/tinker-pdf/tests/flatten_policies.rs` — a page's pixels before its
  annotations are flattened and after, twice over, where it draws with resources
  it inherits and its content ends with the state changed, a save open and a
  hidden layer's sequence open; where its annotations have blend modes, over
  forms of every kind of group and of none; where an appearance is a stream that
  does not say it is a form, has no box or no resources, or has a matrix that is none;
  and where the appearances are in layers, in each choice of those and for each usage.
  `each_policy_keeps_its_survivors` flattens a page of twenty-one annotations by every
  policy, and holds what stays, the reasons, the form's fields and the page's pixels in
  each use, choice of layers and configuration to what the test works out from the flags.
  `crates/tinker-pdf-cos/src/edit/fields.rs` has the tests of what a form is left with and
  of what a field's element says of it, `edit/structure.rs` those of what each kind of
  element becomes, and `pdfua_rules.rs`'s `a_tagged_form_is_flattened_and_conforms` holds
  a tagged form to the PDF/UA rules before and after.
- `crates/tinker-pdf-cos/tests/journal.rs` — every operation of the editor over one
  document that has something for each: what three kinds of save write before it and after
  it is what they write once it is undone and once it is done again, and once it is called
  anew. A session of many operations goes back through every state it was in and forward
  again, and sequences of them drawn at random, some undone and done again on the way, to
  the file and to where they ended; a journal holds no more than it may, and what is let go
  for that; its file reads back as the journal it was, beside its own bytes and no others,
  and one cut short or changed anywhere is refused; and the sources are read for an
  operation without a row or an entry. `crates/tinker-pdf-cos/tests/journal_seeds.rs`
  replays the seeds of the fuzz target. `crates/tinker-pdf/tests/journal.rs`
  holds passes of the engine's to being one entry each, and all of them to beginning one.
  `edit/shared.rs` holds its maps to a plain map through runs of writes, and what a copy of
  one costs to the nodes and values it does not share.
- `crates/tinker-pdf-cos/tests/form_transactions.rs` — `transaction`
  restores the first four fields (the fifth, the trailer entries, is
  `trailer_overlay.rs`'s).
- `crates/tinker-pdf/tests/annotation_appearances.rs` — an appearance is
  clipped to its box and drawn where its flags and its usage say; and the looks
  [annotation-looks](../design/annotation-looks.md) states, each read on the
  rendered page at the places the test computes from that document's numbers and
  the dictionary's entries: `stamps_are_drawn` holds each standard name's frame,
  ink and words, and an image stamp's image and ground; `icons_are_drawn` each
  icon of three tables, its body, its outline and its marks, in squares and in
  rectangles wider and higher, under a light, a dark, an empty and no `/C`; and
  `popups_redact_overlays_and_watermarks_are_drawn` a window's frame, bar, title,
  date and lines, a mark's outline and diagonals on level and turned regions, an
  overlay's fill and its text under each `/Q`, repeated, at a chosen size and
  from `/RO`, and a watermark's every letter along the diagonal; and
  `posters_and_print_marks_are_drawn` a movie's image at each `/Rotate` and
  `/Aspect`, a screen's icon under each icon fit and turn, a 3D artwork's ground
  for each way a view is named and its view box, each medium's mark, and a
  registration target on every plate its page has.
- `crates/tinker-pdf/tests/review.rs` — a file of known threads, groups and states, each
  comment told in one line with who says it, how deep it is and the state every user has it
  in, is read as those lines, page by page and over an editor too; and so it is once replies,
  a subordinate and states are added to it, in an update and in a rewrite. A page of
  annotations that each have a look of one colour, a comment, replies to it, a subordinate
  of its group, a reply to that, a state note, and what answers nothing or a link, has the
  colours of those that are drawn, and of no reply, in a render of each usage, a display
  list, SVG and a patch that takes the comment off the page, placed on another page and
  flattened. A table of filters and orders has, for each, the letters of the comments it
  picks out of seven, one of which names nobody, one has no date and one is a group. A
  summary put before the first page, between two and after the last has the lines the test
  states for every comment, and its links, by their rectangles and where they go, are one a
  comment, to the corner of what begins the thread on the page the line names; one of a
  comment of fourteen hundred words has all of them over its pages, each page linked, and
  names every page by the number or the label it has in the saved file; and a tagged and an
  archival document with one break no rule they kept. Two versions of a text of paragraphs,
  some moved, taken out, put in and edited in the second, set in three pairs of measures,
  have each of seventy comments over the words the test finds by their spelling, on their
  page and line by line, or reported and nowhere; and one of every kind, a turned line, a
  part of a word, a thread with its states, a sheet known by its title and a page of a
  drawing alone each have the place the test works out. In `review/tests.rs`, tables: the
  states of Table 171, the latest of a user's states over orders of dates, what answers
  what, and the pages a budget does for.
- `crates/tinker-pdf/tests/spelling.rs` — words that a dictionary does not know, planted in
  what the comments of two pages say, in `/Contents` and in rich texts that are a string, a
  stream and no XML, one word of them in two elements: those words are found and no others,
  and none of a pop-up's, a link's, a state note's or a subordinate's text; of the document,
  of a page, over an editor that adds a comment, and in what that saves.
- `crates/tinker-pdf/tests/annotation_editing.rs` — annotations made through
  `annotate`, each said three ways: as the model has it, as the dictionary its
  tables give it, and as colours at points of the page worked out by hand.
  `every_subtype_writes_reads_and_draws` makes one of every markup subtype, and each
  of a subtype's own entries, over a ground, with one opacity for what is stroked,
  another for what is filled and a blend mode: the file holds that dictionary entry
  by entry, the reader answers with the annotation that was made, over the editor
  and from the file and for a copy made of what it read, and the page has those
  colours; one its points place has a `/Rect` that cuts nothing off and is no more
  than a unit and a pixel larger than what is drawn and what it is about, the text
  under a mark or a line's two points. And
  `what_a_table_does_not_allow_is_refused` gives a wrong value for each entry that
  can have one and finds its key and its fault in the error and the editor as it was.
  `geometry_and_looks_edit` changes annotations that a file has: a corner, a stroke, a
  run of text and a curve more and less, endings and a callout given and taken away, an
  intent, each kind turned by quarters and at an angle, on and back, moved and made
  larger, round corners and square ones, each blend mode's own arithmetic, and a group
  that is on and off; what it finds is the stated dictionary, the annotation that was
  asked for, the colours at points of the upright one turned with it, and the pixels of
  one made so. `what_an_edit_says_nothing_of_stays_as_it_stands` edits a dictionary of
  wrong values and entries no table has, `an_annotation_held_in_place_is_edited` one
  that is no object, `an_annotation_is_made_one_of_another_kind` turns a line into a
  polyline and into a square and lists the entries each then has, and
  `what_an_edit_does_not_allow_is_refused` clears what a table requires and turns what
  cannot. `popups_replies_and_links_edit` makes, changes and removes them in steps, each
  a save of the last one's file, after which the page's list is told in one line, who
  answers whom and whose window is whose: a window opened, closed, moved from one
  annotation to another and let go of, answers to answers and one of a group, a link sent
  to a page, to a name and to a URI; and with the first of them removed the page has the
  pixels it began with. `what_cannot_be_tied_is_refused`,
  `an_answer_to_nothing_is_a_comment` and `a_tagged_link_leaves_its_text`, whose tree is
  read back with and without the annotation, are beside it, and the ties themselves, the
  tree entries and the elements that go are unit tests in
  `crates/tinker-pdf-cos/src/edit/threads.rs`, `trees.rs` and `structure.rs`.
  `the_update_cycle_regenerates_exactly_the_changed` writes the dictionaries of four
  squares, and an object one of them refers to, behind `annotate`'s back, round after
  round, and counts what is drawn again, what of the file's objects changed and that a
  second call changes nothing; the file that was opened holds none of the streams, the
  one that is saved each of them, and the page the new colours.
  `an_annotation_is_shown_by_what_a_list_draws` makes a stamp of a page with text, two
  layers and four annotations, turned each way, for the layers it opens with and for the
  others, and compares the page with the list's own render, pixel for pixel;
  `an_annotation_is_shown_by_what_is_done_with_it` gives a button pictures for the
  pointer and for its states, one by one and back, and
  `a_picture_stands_while_it_is_one_of_its_annotation` and
  `what_an_annotation_cannot_be_shown_by_is_refused` do what their names say. What a look
  is asked for by, entry by entry, what is out of date after each kind of edit, and the
  forms and the hidden layer a picture is written as are unit tests in
  `crates/tinker-pdf-cos/src/appearance/redrawn.rs`, `edit/basis.rs`, `edit/pictures.rs`
  and `edit/layers.rs`.
- `crates/tinker-pdf/tests/rich_text.rs` — rich text: `rich_text_parses_to_its_tree` reads
  12.7.3.4's own example, one with each element and each property that the clause has, and
  others as those that write them have them, and holds each text to the elements that it is
  in and to the style that a person works out for it, and what is not honoured to the
  warnings it is told by. Markup that is no XML, what stands before the markup, the rules of
  a `<style>` and a text of more than is read of one are beside it, and a `font` in each
  order of its parts, among other declarations, is in the unit tests of
  `crates/tinker-pdf/src/rich_text/declared.rs`. `rich_free_text_renders_as_its_xhtml` has
  an editor draw a text box for each of its texts, a string and a stream, and holds the page
  to one on which the same XHTML is laid out in the box by itself, under a style sheet that
  says what the `/DS`, the `/DA` and the `/Q` do: each pixel, what the two read as, and the
  words a person reads. `a_rich_text_with_no_size_is_as_large_as_its_box_has_it` works its
  size out by laying the text out at each, `a_paragraph_with_nothing_in_it_is_a_line` has a
  blank line in the ways that it is written, `a_rich_text_is_in_the_look_that_its_annotation_has`
  sets one in a cloud, under a callout and seen through, and
  `a_rich_text_that_cannot_be_set_leaves_the_plain_one` damages one in turn.
  `rich_captions_and_windows_render_as_their_xhtml` does as much for the captions of a line
  and of each kind of dimension, level, upright and at a slope, on the line and over it, and
  for a pop-up's window. What an editor
  asks of who sets one, and how a page that it is handed becomes content, are unit tests in
  `crates/tinker-pdf-cos/src/appearance/rich.rs`, and which of a form's fonts has a family
  in `crates/tinker-pdf/src/rich_text/form_fonts.rs`.
- `crates/tinker-pdf/tests/annotation_borders.rs` — a border's effect and its
  style, held to
  the geometry [annotation-looks](../design/annotation-looks.md) gives it, in the
  appearance's path and on the rendered page:
  `cloud_arcs_follow_their_geometry` works out a cloud's centres and radius from
  the intensity, `/RD`, the width and the vertices, and has every arc start where
  its circle leaves the one before and end where it meets the one after, on
  squares, a circle, polygons with a corner turning inwards and either way round,
  and a text box, under a solid and a dashed border; and
  `border_styles_draw_their_geometry` works out the colour of every pixel of a
  beveled, an inset, an underlined and a rounded box and of a beveled and an inset
  circle, walks eight dash patterns round a box and a circle, and has a text box
  and a poster drawn with the same edge.
- `crates/tinker-pdf/tests/line_captions.rs` — a line's caption and its leader
  lines: `captions_and_leaders_place_as_computed` works out from `/L`, `/LL`,
  `/LLE`, `/LLO`, `/CP` and `/CO` where each letter and each piece of the line is
  and reads every pixel of the page against it, for lines in every direction, in
  the line and on top of it, one line of text and several, a caption moved off the
  line and past its end, and one there is no room for; and
  `the_carets_paragraph_symbol_is_drawn` does the same for a caret and the ¶ in a
  quarter of its box.
- `crates/tinker-pdf/tests/measurement.rs` — viewports and measures read, written
  and changed; and what a drawing measures:
  `a_known_scale_gives_known_lengths_and_areas` draws a line, a polyline, a polygon,
  a square, a circle and a `/Path`'s curves at eight units to the foot and holds
  their lengths and areas to what is worked out by hand;
  `the_first_point_says_by_which_scale` has overlapping viewports and annotations
  with measures of their own; `axes_are_measured_along_as_the_viewport_turns_them`
  measures time against distance along axes turned each way; and
  `a_scale_that_is_not_said_is_refused` names what is missing;
  `dimension_captions_show_their_measurement` has a dimension of each kind say what
  it measures and draw as one that was captioned by hand, and no other annotation
  say anything new. The unit tests of
  `crates/tinker-pdf/src/measure/scale.rs` hold the texts: 12.9's own example, each
  entry of Table 263, and numbers too large or too odd to write.
- `crates/tinker-pdf/tests/free_text.rs` — free text in every font its `/DA` can
  ask for: `free_text_in_every_font_case_draws` has every pixel of the page be
  where the fonts' stated advances put the glyphs' boxes, and the annotation read
  as it was written, for a composite font with and without a `/ToUnicode`, a
  CID-keyed CFF, a registered collection's font, a TrueType, a CFF and a Type 1 font
  with a glyph their encoding has no byte for, a glyph an embedded font lacks,
  Hebrew, a letter and its mark, a symbolic font, a Type 3 font, and fonts the `/DR`
  lacks; its neighbours do the same for joined letters, a column, and characters
  only Symbol, ZapfDingbats or a region's font has. And
  `callouts_quadding_and_typewriter` works out from the entries what is at each point
  of a page: a callout's line by way of its knee with each of Table 176's endings, the
  lines of a text at each of `/Q`'s three places, and a typewriter's text with and
  without a border and a ground of its own.
- `crates/tinker-pdf/tests/appearance_synthesis.rs` — one fixture per
  subtype, its annotation written as PDF text with no `/AP`: added through
  the editor, saved, reopened through the facade and rendered, and the page
  read at points 12.5.6 puts inside the shape and at points it puts outside.
  A line along `/L` at its width and no further; its arrowhead and square
  endings filled with `/IC` and bordered with `/C`; a dash from its first
  point; leader lines that lift the line proper off its points by `/LLO`
  and `/LL` and run `/LLE` past it, its square endings filled where the
  line proper ends and nothing at the points in `/L`; and half opacity reaching the page as
  half the colour. A square bordered inside its `/Rect` and filled, moved
  inside it by `/RD`, and dashed from its lower-left corner; a circle
  inscribed in its `/Rect`, its corners left white, and its fill at half
  opacity. A polygon closed back to its first vertex and filled; a polyline
  left open and unfilled, a square ending at its first vertex and a closed
  arrow at its last, pointing on along the last segment. A highlight filling
  its quad and nothing past it; an underline under the quad's text and a
  strike-out through it; a squiggly underline's crests drawn at the band's
  top and not its bottom, its troughs the other way round, white between
  its strokes; and the same zigzag along a quad turned a quarter. A caret
  flaring from the bottom of the rectangle its `/RD` leaves, white beside
  its spike and between `/RD` and `/Rect`. An ink annotation's three paths
  — a peak, a bar and a dot — each stroked with round caps and joins and
  none joined to the next, and a path named twice by reference drawn once.
  A free text box filled with `/C` and bordered in its text's colour; its
  contents in the `/DR` font the `/DA` names — `render_support`'s synthetic
  face, embedded — wrapped onto three lines where the layout puts them, and
  set against the right side by `/Q 2`; and a callout from the box to the
  point it calls out, drawn only under `/IT /FreeTextCallout`.
- `crates/tinker-pdf/tests/surface_goldens.rs`'s `annotation-appearances`
  golden — one page of every subtype synthesis draws from a design this
  repository states: a line and a polyline with their endings, a square, a
  circle and a polygon, an ink path, the four text markups and a free text
  box in the `/DR`'s embedded face — held byte for byte in both builds and
  listed unreviewed until a person reads it against 12.5.5 and 12.5.6. A page of
  each family of looks is a golden beside it, to be read against the design:
  `stamp-looks`, the fourteen standard stamps and an image stamp; `icon-looks`,
  the thirteen icons in two colours; `window-looks`, a pop-up's window, a
  redaction's marks and overlays and two watermarks. `appearance.rs`'s own tests pin `Highlight`, `Underline`, `StrikeOut`,
  `Square`, `Circle`, `Text` and `Link` byte for byte and
  each ending's path, decline every subtype whose appearance no dictionary
  determines and every dictionary with a malformed entry, fail if a subtype
  of 12.5.6 is in neither list, and put dictionaries of hostile numbers
  — none, too few, enormous, infinite, not a number — and `/DA` strings of
  arbitrary bytes through every subtype without a panic, every stream they
  write read back by the crate's own lexer with no leniency
  (`synthesis_never_panics_whatever_the_numbers`). A whole number past a
  32-bit integer is written as a real, which a reader takes whole. The fuzz
  target `annotation_appearance` drives the same synthesis, and
  `redaction_overlay`, from arbitrary bytes parsed as one dictionary, against a
  form whose `/DR` holds four fonts, and asserts the same two properties: output
  bounded by the input, and lexing clean.
- `crates/tinker-pdf/tests/editor_docops.rs` — the document operations, from
  outside the crate: each setter's output saved **incrementally and as a
  rewrite**, reopened through `Document::open`, read back through the public
  reader (`page_labels`, `attachments` and the stream's own bytes and MD5,
  `outline` with its destination kinds, `metadata`, `xmp_metadata`,
  `viewer_preferences`, `Page::trim_box` and its siblings) and handed to the
  strict validator, which must find nothing. Replacement deletes the old
  structure; every refusal leaves the editor as it was; every setter on one
  editor composes through the catalog.
- `crates/tinker-pdf/tests/media.rs` — multimedia, in files that are written out in the
  test: a screen annotation whose click plays a choice of media, with every entry of
  every table of 13.2 that these have at another value than its default, and its clip a
  section of a section of an embedded file, whose bytes are the ones that were written;
  the defaults; every value and entry of an `/MH` that is not known, and the same in a
  `/BE`; the order in which a choice asks its host; players by lists, versions, systems
  and names; languages and permissions; renditions and clips that are in themselves,
  lie too deep, or copy one text too often; a button and links that have something
  played, and those that have nothing; and sounds: every character signal of the
  two laws of G.711 against the decision values of its tables, which are written out
  there, numbers of every size from 1 to 32 bits in up to nine channels, the WAVE file
  read by its header, sounds in files of a host's and of the document's own, and what
  has no samples. A movie with every entry of its tables, and rich media whose files
  are played in three configurations, each file byte for byte; their defaults, stated
  by nothing and by what no table has; and a configuration, a view and a Flash movie's
  parameters that PDF 2.0 would not have as they are. And `tools/tpdf/src/media.rs`
  lists a medium of each kind, and writes them out byte for byte.
- `crates/tinker-pdf/tests/portfolio.rs` — a portfolio with a field of every kind,
  folders in folders and files in them reads back as it was handed over by both save
  modes, every file byte for byte, and one handed back as it reads is the same; files
  and folders put in, moved, renamed and taken out, a field gone with what was listed
  under it, and what is not read of a portfolio still there; every one that cannot be
  refused by name with nothing written; and a sanitised document that is none.
- `crates/tinker-pdf/tests/attachments.rs` — an attached file read back,
  updated and deleted, each saved both ways, reopened and held to the strict
  validator, with a rewrite's bytes searched for what was replaced or deleted;
  a digit of a file changed in the saved bytes, handed over with its warning;
  a specification that the tree, the catalog's `/AF` and an annotation share,
  one with more to it than an `EmbeddedFile`, ones written in place, two under
  one name, and the refusals. Of an annotation's file: every byte there is out of
  each kind of save, and one that is replaced, and removed with its annotation,
  whose specification and stream nothing has any more.
- `crates/tinker-pdf-cos/tests/editor_structures.rs` — replacing a structure
  on a file whose old one is damaged or written in place, each saved both
  ways and held to the strict validator: an old outline's dangling `/Next` at
  the number that becomes the new outline's root, a page inserted earlier, or
  an object a caller has put and not linked, deletes none of them; a `/Next`
  into a page and a label tree's `/Kids` into the page tree delete no page;
  an outline and a label tree written directly into the catalog have their
  nodes deleted; an attachment tree written directly into `/Names`, with its
  leaves in place or as objects of their own, keeps its file beside the new
  one; and a UTC offset no zone has, `i32::MIN` included, is refused by
  `set_creation_date`, `set_modification_date` and `attach_file` rather than
  panicking, with the widest offsets the syntax spells still written.
- `crates/tinker-pdf-cos/tests/sanitise.rs` — one hand-written fixture with
  every kind in every place a viewer looks (listed in the file's header) and
  what must survive beside them. After `Sanitise::ALL`, saved both ways:
  `script_summary` is empty, no attachment, packet or `/Info` is left, the
  page and annotation `/AA` the walkers miss are asserted by hand, the named
  destinations, the `/GoTo` in the same `/AA` and the viewer preferences
  stay, the strict validator passes, and a rewrite's bytes hold none of the
  scripts, file contents, metadata or URLs. The report is checked against
  the object sets themselves: every object that differs is a holder or
  deleted, every reported path was there before and is gone after, and an
  object named nowhere is unchanged. Each switch is run alone against the
  same fixture, and a second pass finds nothing.
  `an_action_dressed_as_something_else_is_still_taken_out` — an `/AA` entry
  with an extra `/K`, one with `/Type /Whatever`, an `/OpenAction` whose `/S`
  is a reference, a navigation action with `/P` whose `/Next` is script, and
  an indirect action with an odd `/Type` whose `/Next` is an indirect array,
  all taken out by `Sanitise::ALL` with `script_summary` empty after, beside
  a structure element role-mapped to `URI` that stays;
  `what_a_reference_to_a_reference_leads_to_is_taken_out` — the same where
  the document's names and form, a page's annotations and events, and an
  action and its `/S` are each behind a reference to a reference;
  `the_scripts_of_artworks_and_rich_media_go_with_the_scripts` — an artwork's
  `/OnInstantiate` and an activation's `/Scripts`, which the other three
  switches leave, and a `/Scripts` elsewhere that stays;
  `an_imported_page_keeps_its_content_when_its_link_goes` — the content and
  font of a page `import_page` added survive sanitising its link, and both
  saves draw what the source drew; and
  `info_taken_out_does_not_come_back_from_an_earlier_trailer` — an
  incremental update writes `/Info null`, so an `/Info` something else still
  names does not come back through the earlier trailer.
- Redaction tests live beside `crates/tinker-pdf/src/redact.rs`: multi-page
  fixtures, text inside form XObjects, a self-referential form that
  terminates and one that does so under a transform that moves each round,
  a form drawn twice cut at the placement the rectangle covers and at both
  when both are covered, two placements cut differently each cut exactly at
  its own rectangle (read back by extraction and by ink), placements that cut
  the same sharing one copy, a nested form measured and copied at every
  placement of its parent, a second redaction cutting the copy the first
  made and keeping a form's in-place cut, a form another page draws left
  whole, a form placed past the cap cut in place with everything it
  draws, an image drawn twice scrubbed from its second placement, scaled
  runs, and the needle-bytes-absent assertion over every
  decompressed stream. Three further modules carry the rotated cut: a
  quarter turn, an oblique rotation, a skew, a rotation that lives in the
  `cm` rather than the `Tm`, and the matrix and the `TJ` gaps re-emitted in
  the run's own units (`rotated_runs`); a vertical column cut exactly at the
  covered glyphs with every kept glyph extracted where it was, the gap
  emitted down the column in the vertical thousandth, a `TJ` number keeping
  its axis, the box centred on the pen and placed by `v_y`, and a column
  turned a quarter turn (`vertical_runs`); a Type 3 glyph space in hundredths, skewed, rotated
  and translated, each cut at the glyph the arithmetic says the rectangle
  covers with every other pixel of the page rendered as before, a malformed
  `/FontMatrix` read as the renderer reads it, and a `/FontBBox` that
  descends or understates (`type3_glyph_space`); `'`, `"` and an existing `TJ`
  adjustment surviving a cut (`showing_operators`); and one test per
  unmeasurable-run `RedactionWarning` variant (`refusals`) — the third
  variant, `RepeatedForm`, is about a form rather than a run and its tests
  sit with the other form ones. Their fixtures are a Type 3 font
  whose every glyph fills its em square, so the geometry a test computes by
  hand from 9.4.2 to 9.4.4 and the ink the renderer draws are the same
  rectangle — which is what lets each of them assert the safety property at
  both levels, the covered glyph's code absent from every stream **and** no
  ink inside the rectangle.
- Three more redaction modules draw in the vendored Liberation Serif, so what
  they cut is read back by the extractor as well as by ink. `forms_elsewhere`:
  a form cut at every placement on page one, left whole for a page two that
  draws it directly, through a form of its own, as an annotation's
  appearance, from a glyph procedure or from a pattern's cell — page two
  extracting and rendering exactly as before — and cut in place when page
  two's resources only name it; a form page two meets deep and then shallow
  followed into; one drawn through a form without resources that two pages
  share looked up on each; a form cut for all its placements at once in a copy
  where page two draws it; and one whose drawers were not all read named.
  `redact/shares.rs`: content streams, forms, groups and cells that two pages draw,
  each redacted on one page, on the other and on both; a page with a stream of its
  own beside one it shares; and a page object that stands twice. `appearance_streams`:
  an annotation's appearance cut where 12.5.5 fits it onto `/Rect`, a
  quarter-turned one where its `/Matrix` turns it, one whose `/Matrix` is not
  six numbers where it is drawn by none, both states of `/N` and of
  `/D`, the `/R` and a hidden annotation's appearance all cut, one appearance
  two annotations share cut only under the one covered (whether that one is
  an object or written into `/Annots`), one no rectangle touches left as it
  was, and one with no `/Resources` measured in the page's.
  `glyph_procedures`: a Type 3 glyph whose procedure shows text, draws an
  inline image or draws a form, removed at the use that draws under a
  rectangle and drawn at the others as it was, by a procedure that does not say it; one
  that shows its own glyph ending; every use with a budget of its own; a
  procedure's text in a font no scope has reported; and a glyph in a form
  drawn twice measured at each placement.
- What the procedures of Type 3 glyphs say is in `crates/tinker-pdf/tests/redact_type3.rs`:
  one glyph shown under a rectangle and beside it, whose words are shown by every operator, in
  the font's names and in the page's, in the state of the text around them, by a form, a mask,
  a pattern and another glyph, the other use on the page, on another, and in each thing that a
  page draws; every stream searched, and every pixel beside the rectangle compared.
- What becomes of paths, and that text stays that is asked to, is in
  `crates/tinker-pdf/tests/redact_line_art.rs`: paths and
  shadings each known by a number, filled, stroked, clipped, turned, through a clip and as
  one, in a form drawn once and twice, in an appearance, in a mask's group and in a cell,
  each asked for in the streams of the saved file and every pixel beside the rectangle
  compared. `redact/line_art.rs` holds where a path stands to the coverage the rasteriser
  gives the same path, over generated ones.
- That the words nobody sees go and no other is in
  `crates/tinker-pdf/tests/redact_invisible.rs`: both in one text object, shown by every
  operator there is, in the page and in each thing that a page draws, the streams searched
  and the pages compared pixel by pixel; the mode set around them, inside a `q` and before
  the form that shows them; and words that stand nowhere.
- What becomes of images is in `crates/tinker-pdf/tests/redact_images.rs`: one of every
  space, depth and codec blanked under a rectangle where it stands upright, turned, skewed
  and flipped, each sample held to whether it is under it by the test's own geometry; at
  several places, in forms, on two pages and in a cell; with its masks; inline; one that
  cannot be read; and what a scrubbed one leaves of what it named. `redact/images.rs` holds
  what is covered to points of generated images, and the blank pixel of each space.
- That nothing says elsewhere what went is in `crates/tinker-pdf/tests/redact_residue.rs`:
  words under a rectangle that each place of a document says as well, sought in every decoded
  stream, in every string by each encoding that one can have, in every name, and in what a
  viewer shows and extracts; each place left by its own switch; words that another page shows
  yet; a tagged page held to the rules it passed; and a rewrite and an incremental save held to
  what each has of the file that was.
- The detectors of `patterns` are held in `src/patterns/tests.rs` to the examples that the
  publishers of each rule give, or to numbers made by it apart from the code: one card of
  each scheme, the account that the registry has as the example of each country, one number
  of each state in each of its forms; and to those that one digit, one sign or one day that
  there is not makes none. `crates/tinker-pdf/tests/pattern_redaction.rs` plants one of each
  on a page and in columns, holds each to the quads that the page's own search has for it,
  and finds nothing on the committed documents but the day that five books were made on.
- What marks say and do is in `crates/tinker-pdf/tests/redact_marks.rs`: each entry of one
  written and read again, over the editor and from the file; an applied one held to its
  rectangles redacted and its overlay drawn by hand, in the operators of the page and in every
  pixel; what goes with one; one that is turned; and one that cannot be done as it asks.
  `redact/regions.rs` holds the steps of a turned region to the points of it.
- A page that is left as one image is in `crates/tinker-pdf/tests/redact_flatten.rs`: pages cut,
  turned and in other units, at several resolutions, each pixel compared with the redacted page;
  one with all that a page can have, of which nothing is in the file any more; the pages beside
  it; one of a tagged document; and what is refused.
- Beside them, in Helvetica: `patterns_and_masks` (a tiling pattern or a
  soft mask that shows text named, one of paths not, in the scope of the
  stream that painted, and what a glyph procedure paints with going with it), `xobject_cap`
  (4 096 `Do`s followed, the 4 097th named), the depth pair in `tests`
  (sixteen levels of forms redacted, seventeen not drawn), and `hostile`:
  one two-page file over every kind of content above — appearances and their
  states, procedures that show text and draw forms, a form drawn twice and
  on the second page, a pattern, a mask, an inline image — put through
  deterministic injuries and then redacted twice, subsetted and saved, with
  nothing asserted but that nothing panics. `tests/hostile_input.rs` does the
  same for the reading surface and does not edit.
- Subsetting-on-rewrite tests live beside `crates/tinker-pdf/src/subset.rs`,
  over the **vendored Liberation faces**, which are third-party
  bytes: which of their glyphs are composite, what those are built from and
  where `loca` puts them are facts about the face and not about a fixture
  written to pass. The document around them is this engine's own writer, which
  is a container and not an adjudicator, and that is said in the module's own
  documentation rather than implied. What is asserted: the rewrite renders
  **identically** to the original and the program shrank; every glyph the page
  shows is still in the program and the `/BaseFont` carries a well-formed
  9.6.4 tag on all three names that must agree; the font dictionary is
  untouched except for that tag, `/Widths` and `/FirstChar` included; a glyph
  shown only in an annotation appearance survives, and so does one in a state
  `/AS` does not select, whether the state dictionary is written inline or
  reached by reference; a shown composite glyph's components survive; two
  fonts in one scope each keep their own glyphs and neither the other's; an
  existing tag is replaced rather than stacked; and one test per
  `UntouchedReason`, since a refusal nothing can reach is not a refusal.
  The disclosure property has its own: after redacting one of two lines, the
  removed letters' outlines are **absent** from the embedded program, read back
  through its own `loca` and `glyf`, while the kept line's are there and render
  unchanged. `crates/tinker-pdf/src/write.rs` repeats that one through the
  **arranged** door, where nobody asked for a subset at all, and carries the
  counterfactual beside it: the same redaction under `FontPolicy::Keep` still
  has every removed letter's outline in the file. `type3_fonts`,
  over Type 3 faces written here whose procedures are boxes of different
  heights: a procedure nothing shows emptied and one shown kept, the page
  rendering exactly as it did; a stream two fonts share kept for the one that
  shows it; every name `/Differences` gives a shown code kept; a glyph a form
  shows keeping its procedure; a font no walked scope names, and one written
  into the resources, left whole and listed; and `removed()` false over the
  first and true once it is walked. `redact.rs`'s `glyph_procedures` carries
  the disclosure half: a procedure whose last use was redacted is the empty
  one from then on. `tests/subset_breadth.rs` saves Type 1 fonts
  written byte by byte in the test through the default save: every page
  drawing pixel for pixel as before from a program holding exactly the drawn
  glyphs, `.notdef` and an accent's components; the strict validator empty;
  the bytes before and after reported under the new tag; the three lengths
  adding up to the subset; `/CharSet` rewritten and none added; both glyphs
  kept where a code's text and the built-in encoding part; a program two
  fonts share cut once for both; and a code only a guess reaches, and a
  program the subsetter refuses, each left whole and named. It saves a CFF
  whose glyph computes its subroutine's number too: the subset flattened,
  the page drawing pixel for pixel, every kept glyph's outline and advance
  the original's, the unshown glyph gone, the program reported cut and
  smaller, and the strict validator empty.
- **The same pass, over the corpus**:
  `crates/tinker-pdf/tests/cff_subset_census.rs` runs
  `subset::apply` over every fetched PDF and asserts, over documents
  nobody here wrote: every font dictionary identical but for `/BaseFont`,
  every descriptor but for `/FontName`, every cut program still declaring the
  same glyph count and still parsing, none larger than it was, `/Length1`
  describing the bytes it is on (Table 126), and every embedded program in
  one list or the other. A file `Document::open` lays out from another format
  is a PDF this engine wrote, so it is counted apart and not walked, and the
  census prints it by path, every refused file with its error, every program
  left whole as `ScopeNotWalked` by path and object number, and the outcome of
  every program a tiling pattern's cell or a soft mask's group names.
- Every edited document is written through the [writer](writing.md), whose
  output is held to the strict validator (`strict_validator.rs`); the
  `render_page` and
  `cos_document` fuzz targets cover the reader side of what the editor
  produces.
