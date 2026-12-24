# Merging documents

`DocumentEditor::import_page` copies a page with everything it reaches and
nothing that reaches it: no field, outline item, named destination, tag, label
or layer list of the page's own document comes along. This design is the merge
that brings them (ROADMAP row ED-13): every page of one document put into
another, and each structure of its catalog joined to the one the other has, so
that a form still fills, a link still lands, a layer still hides and a tagged
page is still tagged.

The merge is the facade's (`crates/tinker-pdf/src/merge/`), over the editor's
grafts ([editing](../features/editing.md)). Inserting any opened document into a
PDF is this merge at an index, since every format opens as a PDF, and mail merge
(AN-21) is this merge of one form's filled copies.

## Scope

- **The object map** (ED-13.2): one `GraftMap` a source, the pages first and
  every other structure after them through the same map, so that whatever names a
  page, a field or a layer names the copy.
- **Names** (ED-13.3): the name trees, joined, with the one renaming policy.
- **Forms** (ED-13.4): fields, default resources, calculation order.
- **Structure** (ED-13.5): the trees, the parent tree, the role and class maps,
  the identifiers and the namespaces.
- **Outlines and page labels** (ED-13.6), **layers, output intents and viewer
  preferences** (ED-13.7), with every other entry a catalog can have.
- `tpdf merge` over all of it, and the fingerprint (ED-13.8).
- **Documents of other formats**: each is a PDF once it is open, and `insert` takes
  it as any; `tpdf convert --insert`, and a fingerprint of its own.

## Non-goals

- **Some of a source's pages.** A merge takes a document whole. Splitting is
  ED-12's, and what names a page that is gone is left out by the save
  (`DocumentEditor::keep_pages`); a document cut by either merges like any
  other.
- **Rewriting a script.** A script that names a field, a destination or a page
  by its name is text of a language this engine does not edit. The merge says
  which scripts name something it renamed.
- **One field of two.** Two documents' fields of one name are two fields, which
  keep a value each. Filling both from one record is the caller's.
- **One font of two subsets** of a face: ED-24. Two streams that are the same
  are written once by `deduplicate_streams`.
- **A source's signatures.** A signature signs the bytes of its own file, and no
  copy of it says anything of another.
- **Document parts** (`/DPartRoot`) and **portfolios** (`/Collection`): a
  source's are reported and not carried. SD-14 reads the first, and
  `Document::portfolio` the second.

## Design

### The call

```rust
let mut merge = Merge::new(&mut editor, MergeOptions::default());
merge.append(&second, "second")?;
merge.insert(&third, "third", 4)?;
let merged = merge.finish();
```

`Merge` holds the editor of the document merged **into**, called *the document*
below, and what it has learnt of it: which names are taken, which layers there
are, where each source's pages came to. `insert` copies one source's pages to an
index and returns where they are; `append` is `insert` at the end. What the
catalog holds is written once, by `finish`, however many sources there were, so a
merge of a thousand documents reads each structure of each document once and
writes each joined structure once: its cost is linear in what it is given.

A `Merge` dropped before `finish` leaves the editor as it was before `new`, by a
checkpoint taken there, so nothing is ever half joined. `insert` fails only
before it has changed anything: the index is past the last page, or a document
still needs its password (`MergeError`).

Nothing of a source is needed once `insert` returns, so sources are opened,
added and dropped one at a time.

**A kind no source has is not touched.** A merge of documents with nothing but
pages is what `import_page` for each page gives, but that what the pages of one
source share is copied once.

### One map a source

Everything of a source goes through one `GraftMap`, in this order: the pages,
then each structure of the table below. A reference to a page is the reference
to its copy wherever it stands, which is what lands a link, an outline item, a
bead, a structure element's `/Pg` and a calculation's field on the right object
without any of them being looked for. Three objects are not copied but **set**
in the map, so that a copy names the document's own: the outline's root, the
structure tree's root, for which the element that the source's go in stands where
there is one, and each namespace the two documents have alike.

What has to read otherwise here is changed in the source's object as the map
copies it, so that no object is written twice and what a change takes out is not
copied at all. The map asks one function of each object it is about to copy;
the function knows dictionaries by the entries the standard gives them:

| Entry | Is copied as |
| --- | --- |
| `/StructParent`, `/StructParents` | the number the joined parent tree files the entry under, and left out where the source's tree files none: a number left as it was would be claimed by an element of the other document |
| `/Dest`, and `/D` of a go-to action | a renamed destination's new name; an explicit destination that says its page by number says the page, and one whose number no page has says none |
| in each target of a go-to-embedded action that is a file embedded in the action's own document (12.6.4.4), wherever on its way that comes, `/N`, and `/P` | a renamed embedded file's new name; a renamed destination's, or the number the page has once every page has come: a target says a page by number or by name, and by reference never |
| `/D` of a go-to-embedded action whose way comes back to its own document | as `/P` of a target |
| `/D` of an action that goes to an article thread of its own document, by its number or its title (12.6.4.6) | the thread, by reference; the number it has here where it is no object of its own; and null where it says none |
| `/Script` of what handles a requirement (12.10.2) | the renamed script's new name |
| the element that `/SD` of such an action says first, by its identifier | as the joined tree calls it |
| `/TemplateInstantiated` of a page | the renamed template's new name |
| `/N` of a rendition, which is its name in the tree (Table 266) | the renamed rendition's new name |
| `/DA` | the operand of `Tf`, `gs`, `cs`, `CS`, `scn` and `SCN` as the joined default resources call it |
| `/T` of a hide action, `/Fields` of a submit or a reset action and of a signature field's lock | the renamed field's new name, a child's with it |
| `/T` of the first field that has one, on the way down from each the form lists | the field's new name |
| `/DA` and `/Q` of a field the form lists that has none | what the source's form says for it, where the joined form says something else |
| `/V` of a signature field | left out |
| a structure element's `/S`, `/C`, `/ID`; `/Headers` of a table attribute | as the joined tree calls them |
| `/DPart` of a page | left out |

The document's own objects are read by the same function as the first source is
put in, for the names they say and for a page's number, or a thread's number or
title, that none of its own has, which then says none: one put in after them would
have it. Its own
destinations that say a page by number are given the reference before the first
insertion that moves a page, and its own targets their pages' new numbers with
the sources'. Appending moves none.

A plain `import_page` carries no structure tree, so the pages it copies from
another document claim no place in one: `/StructParent` and `/StructParents` are
left out there too.

### The renaming policy

One policy serves every name a merge can find taken: destinations, embedded
files, scripts and the entries of the other name trees, fields, default
resources, structure types, classes and identifiers, and the configurations of
the layers.

- **A name keeps its bytes unless it is taken.** It is taken where the document,
  or a source merged before, has the name for something else.
- **The same thing under the same name is one thing.** Two entries whose values
  are the same (`DocumentEditor::difference`) are one, and nothing is renamed:
  the script every form of one producer carries, `/Helv` in two forms' default
  resources, a role map's `/Body /P`. A value that reaches a page is never the
  same as another document's, nor is a field's, which has a value to keep. A
  rendition, which says its own name, is compared as it would be under the name
  it would share.
- **A taken name is renamed in the source**, and in the document only where it is
  a structure type that can be called nothing else ([below](#structure)):
  `Renaming::Numbered` writes `name_2`, or the next number that neither the
  documents merged so far nor the source itself uses; `Renaming::Named` writes
  the source's name in front, `second_name`, and numbers that where it is taken
  too. What a source renames is compared with the last thing the same name was
  given to as well, so a hundred documents that agree with each other and not
  with the first share one new name.
- **The bytes are kept** with the addition written in their own encoding: a name
  that is a UTF-16BE text string has it in UTF-16BE. A full stop in a source's
  name is written `_` in a field's, where it would say a child (12.7.3.2), and a
  name object that its source's name would make longer than one can be (127
  bytes, Table C.1) is numbered.
- **Everything of the source that says the name says the new one**: by the table
  above, and nothing else does. `Merged::renamed` lists each, with what it is a
  name of and whose: documents are numbered as they are put in, from one, and
  the one they are put into is none.
- **A name that names nothing goes on naming nothing.** One that a source says
  and has nothing under is renamed where the document has something of that name,
  and one that the document says and has nothing under is not given to a source's
  thing. A standard font under the name every form has for it, `/Helv` or
  `/ZaDb`, is what a reader takes the name for where nothing has it, so such a
  font neither takes another document's name nor loses its own. What a page says of
  the template it was made from, and what handles a requirement of its script, is
  left as it is where its document has none of that name: no reader goes anywhere
  by it.

A name is compared by its bytes, which is how a tree is searched (7.9.6), and a
field's and a configuration's as the text it is.

### What each structure becomes

`/Names` (7.7.4), each entry a name tree but where it says:

| Entry | The joined document has |
| --- | --- |
| `/Dests`, and the catalog's own `/Dests` (12.3.2.3) | both documents' entries, each in the kind of table it was in; the two tables are one set of names, because a reader looks a name up in both. A source's dictionary that has no room in the document's goes to the tree whole, and what says its names by name objects says them by strings. A named destination stays named (ruling 6) |
| `/EmbeddedFiles`, `/JavaScript`, `/AP`, `/Renditions`, `/AlternatePresentations`, `/Pages`, `/Templates` | both documents' entries. Scripts run in the order of their names, a renamed one in its new name's place |
| `/URLS` | both documents' entries; a URL both have names both their content sets, in one array (14.10.3) |
| `/IDS` | both documents' entries; a digest both have is one content set, the document's |
| any other | joined as a name tree where it is one, having `/Names` or `/Kids`; otherwise the source's, as it stands, where the document has none, and the document's where it has one |

The catalog (ISO 32000-2 Table 29):

| Entry | The joined document has |
| --- | --- |
| `/Version` | the later, written where a source is of 2.0 or later and the document is not, and where one declares an extension of a later version than the document's (7.12.3) |
| `/Extensions` | every extension either declares, by `declare_extension`. Below 2.0 a prefix has one (7.12.2): another that a source has under it is `NotCarried`, as `Extensions/` and the prefix |
| `/PageLabels`, `/Outlines`, `/AcroForm`, `/StructTreeRoot`, `/MarkInfo`, `/Lang`, `/OCProperties`, `/OutputIntents` | as below |
| `/Threads`, `/AF` | the source's after the document's |
| `/Requirements` | the source's after the document's, but those the document has alike, the scripts that handle one being called what they are here |
| `/AA` | for each event, the document's action and then each source's, chained by `/Next` (12.6.2) after what the document's does. One that is alike the document's or the last source's, and says nothing of its own document, a script, a named action or a way out of it, is done once |
| `/ViewerPreferences`, `/URI`, `/SpiderInfo`, `/PieceInfo`, `/Legal`, `/Perms`, `/DSS`, `/Collection`, `/DPartRoot`, and an entry this table does not name | the document's; a source's that is not the same is reported, `MergeWarningKind::NotCarried` with its key. The pages the document's `/PrintPageRange` prints (Table 147) are the pages it printed: a pair of them that others come into is as many pairs |
| `/OpenAction` | the document's: a document opens in one place. A source's is reported where it is more than a place to go to, but for one that is alike and says nothing of its own document |
| `/PageLayout`, `/PageMode`, `/Metadata`, `/NeedsRendering`, and the trailer's `/Info` | the document's |

A document that says of itself what a source does not say (a PDF/A, PDF/UA or
PDF/X claim in its metadata) is left saying it, and
`MergeWarningKind::ClaimNotShared` names the claim. What a source says is enough
where it asks for no less: a higher level of the same part of PDF/A, part 2 where
the document is of part 3, and part 4 alone where it is of one of its levels.

A document with no pages of its own says nothing of any: what the sources say of
theirs, `/Marked` and `/Lang`, is then the joined document's.

### Forms

The source's root fields follow the document's in `/Fields`; every widget they
have is on a page already copied, so a field and its widget are the objects the
page shows.

- **A field is renamed at its root**, by the first part of its name, the text
  before the first full stop, where the first field with a name on the way down
  says it: that is what tells every field under it apart from the other
  document's. Two root fields of one name are one field to a reader (12.7.3.2)
  and are renamed alike.
- **`/DR`** has the document's resources and the source's, category by category,
  under the policy. The procedure sets are one list of both.
- **What the source's form said for its fields is said on them.** A form's `/DA`
  and `/Q` hold for each field that has none (12.7.2), and a joined form has
  one of each, so where the source's differ they are written on its root fields.
  A source whose form has no `/DA` has none written: its fields drew without one.
- **`/CO`** is the document's order and then the source's.
- **`/NeedAppearances`** and `/SigFlags`' first bit are set where either sets
  them. The second, which asks for updates only, is about a signature and stays
  the document's.
- **A signature field arrives unsigned**, `MergeWarningKind::SignatureDropped`
  for each. What it draws stays.
- **`/XFA`** describes one document's pages and fields. A source's is not
  carried, and the document's stays although it knows none of the fields added:
  either is reported.
- **A script that says a renamed name** is reported once a name,
  `MergeWarningKind::ScriptNames`, with how many scripts do. A script says a field
  where one of its string literals is the field's name, alone, in a list
  separated by commas, or before a full stop, so that a field called `a` is not
  found in every script with that letter; and anything else, a destination, a
  file, a template, where a literal is its name. A resource is not looked for.
  Scripts are searched wherever the source has one, each once, and only where a
  name of the source is another here.
- **Any other entry of the form** is the document's, and a source's that is not
  the same is `NotCarried`, as `AcroForm/` and its key.

What is joined is written in the form's own dictionary: an array of fields or a
dictionary of resources that is an object may be something else as well, a page's
annotations or its resources, which it stays.

Where the document has no form, the source's is the form.

### Structure

The source's elements hang from the document's root, their `/P` with them, each an
object of its own, as every element is to be (Table 323): one that is written in
the root, or in a `Document` there, is made one.

- **Where they go.** Among the root's children in the order of the pages: before
  the first child whose content all comes after the pages inserted, and inside a
  `Document` that the insertion falls in the middle of. At the end for pages
  appended. Headings go down a level at a time (ISO 14289-1 7.4.2), and what was
  a section's goes on being it: where the next heading after that place is more
  than a level under the last the source has, the source goes on past it.
- **A `Document` of its own** is what a source's elements are put in where one of
  them is an `H`, which is the heading of what holds it, and where a list has as
  many as are read. Where the document's own list has, what comes before the
  source goes in one and what comes after it in another.
- **One `Document` in PDF 2.0.** Where the document's root has one child, a
  `Document` of the PDF 2.0 namespace, the joined root has one too: the two
  documents stand inside a new `Document` of that namespace, which the next
  source joins, and a source whose root holds anything else is given a `Document`
  of its own.
- **The parent tree** (14.7.4.4) has the document's entries under their numbers
  and the source's under the numbers after: `/ParentTreeNextKey`, or past the
  greatest key the tree has and every number the document's pages, annotations and
  forms state, whether something is filed under it or not. Past the last that a
  file can state with its next (Table C.1) come the first of those that nothing
  is under or says.
- **`/RoleMap` and `/ClassMap`** are joined under the policy. A type the document
  has a meaning for is taken: one its role map maps to something else, a standard
  type the source maps, and one an element of the document uses and maps nowhere.
  What a type stands for is settled before the way to it, so two role maps that
  take a type to one meaning by different ways have it alike. An entry that no
  element says comes under its own name, and not at all where that is taken.
- **A type that can be called nothing else** is a standard one, which is known by
  its name, and one that an element in a namespace says, which is the namespace's.
  Where the document's role map has another meaning for one that a source's
  elements say, or for the `Document` that a merge makes, it is the document's own
  elements of the type that are renamed, with what the role map says of it: the
  one thing of the document's that a merge renames.
- **`/IDTree`** has both documents' identifiers. An identifier is taken where an
  element of the document has it, in its tree or not, and is one element's: no two
  are alike.
- **`/Namespaces`** of one URI that map their types alike are one, the document's,
  and otherwise two dictionaries: a namespace's types are named by whoever owns
  the URI, so they are not renamed, and an element says which it means by
  reference.
- **`/PronunciationLexicon` and `/AF`**: the source's after the document's.
- **Language.** The catalog's `/Lang` is the document's. Where the source states
  another, its top elements that state none are given it, or the `Document` they
  are put in. One that states none is left as it is, and one that has no elements
  to say it is reported, `NotCarried`.
- **Headings.** A document's headings are either all `H` or all numbered
  (14.8.4.3.5), and a document of each kind joined would be neither. The one with
  `H` is numbered: a heading's level is one more than the number of elements
  around its own whose heading has been read, which starts at `H1` and never
  skips a level. It is then of the standard type and of no namespace.
  `MergeWarningKind::HeadingsNumbered` counts them.
- **`/MarkInfo`.** `/Marked` stays what the document says. A source that says
  otherwise is reported, `MergeWarningKind::Tagging`: its pages are not tagged and the
  document says they are, or the reverse. `/UserProperties` and `/Suspects` are
  set where either sets them.

So a check that both documents pass, the joined document passes.

### Outlines

The items themselves are copied, with their colours, styles, actions and
structure elements, and linked into one outline.

`OutlineMode::Joined` puts a source's top items among the document's, in the
order of the pages: before the first item that leads to a page after those
inserted, at the end for pages appended. An item leads to the page of its own
destination or, where it has none, to that of the first item in it that has one.
`OutlineMode::PerDocument` gives every document an item that leads to its first
page and holds its outline, closed, and puts the items in the order of the pages
too. It is called by the name the document was put in as, or by the document's own
title where that is empty; that of the document merged into is called what the
mode says. A document with no outline has its item all the same, and one with
neither an outline nor a page has none.

What is linked is what a reader meets of each outline from the root's `/First`
on: an item, those in it, and its `/Next`. An item is met once, so a list that
comes back to one ends there. Whatever an item says of its parent, its
neighbours, its ends and its count that is then not so is written afresh. Where a
damaged outline comes to something that is no item, a page or a stream, that stays
what it is, and an item of its own has what Table 153 lets one say; a root that
is the catalog or a page is dealt with alike. Any other entry of the root is the
document's where it has one, and a source's that is not the same is `NotCarried`.

### Page labels

Every page keeps the label its own document gives it. A range is moved with the
pages it covers, and one an insertion falls inside is continued after it at the
number it had reached. Pages that a tree has no range for have a range that says
nothing, and a range of the document's past its last page, which labels none, is
left out: it would label the pages that come to stand there.

A document without labels shows its pages' numbers. Where another has labels,
those numbers are written as its pages' labels, but for a source put in after the
last page: its pages go on from the label that one has, as every page added there
does. Where no document has labels, nothing is written.

### Layers

A group is shown when the joined document opens if it was shown when its own
document did, and in each configuration as it was in that of its own document.
Where the document has no layers, those of the first source that has any are its,
whole, and the next source's are joined to them.

- **`/D`** is the document's, with the source's groups added to `/OCGs`, to `/ON`
  or `/OFF` as `/BaseState` leaves them wrong, and to `/Order`, `/RBGroups`,
  `/Locked` and `/AS` after its own. An array without a label is the sublayers of
  the group before it (Table 99), so where the document's order ends with a group
  and the source's begins with such an array, an empty one stands between them.
- **`/Intent`** is the document's, with the source's names added where a group of
  the source's would otherwise have no effect (8.11.2.3). A group that had none in
  its own document, and that the wider set gives one, is listed as shown and is
  locked, since there it could not be turned off, and the uses that `/AS` applies
  the usages of the groups for leave it out. A membership dictionary has it as on.
  One that a configuration names and `/OCGs` does not is left unknown, which is
  shown too.
- **`/Configs`** has both documents' alternates. An alternate decides its own
  document's groups and leaves the others as `/D` shows them, so each is rewritten
  to start from `/Unchanged` and to list those of its own document's groups that
  are otherwise than `/D` has them, or that it names itself. What `/D` has the
  others locked in and used for it has too, since those are no alternate's from
  `/D`; an order or radio buttons it has only where it has its own, since where it
  has none it has `/D`'s (Table 99).
- **What a configuration is called** is a name under the policy,
  `NameKind::LayerConfiguration`: a reader is given the names to choose by. Two that
  one document calls alike are still. Where the default is called nothing it is
  called what the first source's that has a name is.
- **`/ListMode`**, and any entry the standard does not name, is the document's; a
  source's that is not the same is `NotCarried`, by its way from
  `OCProperties/`, and the mode only where the source has an order, which is what
  it is about. `/Creator` says whose the document's is.
- **An order in PDF/A** of the parts that have layers is of every group (ISO
  19005-2 6.9), so in a document that says it is one, a document that says no order
  has its groups in the joined one, as it lists them.

### Output intents

A source's intent the document has alike is the document's. One of a subtype the
document has none of is added, and names the document's profile where it has that
one alike. One of a subtype the document has another of is not added, since two
would leave what a device colour means undecided: `MergeWarningKind::OutputIntentDiffers`
names it, and where the joined document is PDF 2.0 the source's pages carry it
instead (ISO 32000-2 7.7.3.3), unless they state their own of that subtype. The
intents of a document that says it is PDF/A have one profile between them (ISO
19005-1 6.2.2), so there one with another profile is not added whatever its
subtype.

### Bounds

| Bound | Over it |
| --- | --- |
| `limits::MAX_TREE_ENTRIES` entries of one joined tree, which is what a reader reads | the entries past it are left out, `MergeWarningKind::EntriesDropped`, and what says a number of the parent tree's that is left out says none; a tree of the document's that was read to it is left as it is |
| `limits::MAX_DICT_ENTRIES` types of the role map, and classes of the class map | left out, `MergeWarningKind::EntriesDropped` |
| 65 536 elements in one list, which is what a reader reads | in a `Document` of their own, [above](#structure) |
| `limits::MAX_DICT_ENTRIES` entries of the catalog's `/Dests` | in the name tree |
| `limits::MAX_MERGED_COMPARED` bytes compared, and sixteen for each byte of the documents, to tell what two have under one name, or in one list, for one thing | taken for two things |
| `limits::MAX_MERGED_REWRITTEN` bytes, and sixteen for each byte of a document, of what its objects say that is something else here: a value that many of them share is read for each, and written in each, since what one says as a destination another may say as a title | says what it said, `MergeWarningKind::NotAllRewritten` |
| `MAX_LISTED_GROUPS` groups decided and listed by the alternates of all documents | left out, `MergeWarningKind::EntriesDropped`, and one of the document's is null, which leaves the others their places |
| 256 configurations, which is what a reader reads; 256 output intents of one document; 1 024 extensions that sources add | left out, `MergeWarningKind::EntriesDropped` |
| 256 requirements of one document held against those of another | taken for others |
| `limits::MAX_ARRAY_LEN` groups, threads, associated files or requirements | left out, `MergeWarningKind::EntriesDropped`, and a group is then unknown |
| `limits::MAX_SCRIPT_TOTAL` bytes of one source's scripts searched for a renamed name | not searched, `MergeWarningKind::ScriptsUnread` |
| `limits::MAX_ARRAY_LEN` fields the joined form lists, and `limits::MAX_DICT_ENTRIES` default resources of one category | left out, `MergeWarningKind::EntriesDropped` |

Every walk of a source keeps its place in a list and visits an object once, so a
cycle ends and depth costs no stack. A joined tree of more elements than
`Document::structure` reads is written whole, and is read as far as that goes, and
so is an outline deeper or longer than `Document::outline` reads.

### What the rows that wait on this one take from it

- **AN-21** takes `append` of one form's copies and the field policy.
- **SD-14** takes the document parts, which are reported here and not carried.

## Milestones

1. **The map** (ED-13.2). Exit: `merge.rs`'s `links_land_on_the_right_pages`:
   links and destinations in both sources, by reference, by number and by name,
   from annotations, outline items and actions, land on their own pages, for
   pages appended and inserted.
2. **Names** (ED-13.3). Exit: `name_trees_merge_and_rename`: each tree holds both
   sources' entries, a name in conflict is renamed as each policy says, and every
   link to a renamed destination lands where it did.
3. **Forms** (ED-13.4). Exit: `two_forms_merge_and_fill`: both forms' fields fill
   through the form API, the calculation order is both documents', and each
   filled field's appearance is regenerated in its own font.
4. **Structure** (ED-13.5). Exit:
   `a_merged_tagged_document_passes_what_each_source_passed`, over pairs of tagged
   documents that share types, classes, identifiers and heading kinds and mean
   different things by them.
5. **Outlines and labels** (ED-13.6). Exit: `outlines_and_labels_merge`: both
   modes, and the labels of every page, as the test works them out from the
   sources.
6. **The rest of the catalog** (ED-13.7). Exit:
   `layers_intents_and_preferences_merge`: the visibility of every group under
   every configuration, the intents and the preferences read back as this design
   states, each warning typed. Beside it `a_layer_shows_what_it_showed_in_its_own_document`
   holds generated layers of three documents, under every configuration and for
   every use, to what each document shows alone.
7. **The command and the fingerprint** (ED-13.8). Exit:
   `a_merge_of_two_forms_and_of_two_tagged_files_is_the_facades` in `tools/tpdf`:
   `tpdf merge` writes what the facade writes, under each renaming and each outline
   mode; and `determinism.rs`'s `merged_documents_are_the_same_bytes_on_every_target`
   holds three merged documents' bytes and pictures on every target.
8. **Documents of other formats**. Exit: `insert_converted.rs`'s
   `inserted_pages_render_as_the_opened_document`: what is put in draws, says and
   links as the opened document does; `tools/tpdf`'s
   `convert_puts_in_the_pages_of_every_format_as_the_facade_does`:
   `tpdf convert --insert` writes what the facade writes; and `determinism.rs`'s
   `pages_of_every_format_put_into_a_pdf_are_the_same_bytes_on_every_target` holds
   the bytes on every target.

## Risks

| Risk | Answer |
| --- | --- |
| A merge that gave pages now gives a form, an outline and scripts nobody asked for | each is what the source's own pages rely on, and a kind no source has is left alone; the document's own never changes its names |
| A renamed name is said somewhere the table does not list | the entries the standard gives a name are the table; a script is searched and reported; anything private to a producer (`/PieceInfo`) is not read by any other |
| A hostile source makes a joined structure large | every bound above is on what is written, and what a map copies is what the source holds |
| Two documents' scripts share one global scope | a function both define is the later one's, which no renaming mends; the scripts are kept under their names, once where they are the same |
| A script asks for a field its own document has not, and finds the other's | a script is not edited, and its strings are not all names: only one that says a renamed name is reported |
| A check passed by each source fails for the two | milestone 4's test runs every check the validator has over the joined document and compares it with each source's |
