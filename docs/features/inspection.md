# Inspection

What a document is made of, for whoever looks at it: what stands at a path into it,
the way to each of its objects, and where the bytes of its file go. And whether that
is laid out as ISO 32000 has it, part by part, with an exit status for each that a
script can rely on.

## What it does

**What stands at a path.** `inspect::find` follows a path into a document and answers
each place that it leads to: its label, the object it is where it is one of its own,
and its value, a stream being its dictionary and where its data is. A path is the
editor's ([editing](editing.md)), from the trailer by the keys of dictionaries and the
positions of arrays, `/Root/Pages/Kids/0`, or from an object, `12 0 R/Resources`; each
reference on the way is followed (7.3.10). Three things make it one for looking at a
document:

- `*` is every key or position there is, null entries left out (7.3.7), in the order
  that the dictionary lists them: `/Root/Names/*`.
- `pages` is the document's pages, by their numbers from 1 as a reader counts them or
  all of them, so that `pages/*/Resources/Font/*/BaseFont` is the name of each font of
  each page. A page has the four entries that it inherits from the page tree as well as
  its own (7.7.3.4), and the place says which node it has one from.
- The `/` before the first step may be left out: `Root/Pages/Count`.

A path without a `*` is of one place, and where nothing stands there the error says how
far it goes. One with a `*` finds what there is, which may be nothing. A document may
lead round and a `*` is as many ways as there are entries, so a path is followed to
65 536 places, past a million entries and to four million values at the most, and
`Findings::is_cut` says where there are more
(`a_path_of_too_many_places_is_cut`).

`inspect::spelled` gives a value as a file spells it, in ASCII and on one line, with
nothing of it lost: a real reads back as the very one, and a string that is no text is in
its digits.

**The way to an object.** `inspect::Labels` goes over a document once and has the way
from the trailer to each object that it leads to, one that passes the fewest references:
`/Root/Pages/Kids/0/Contents` says what `12 0 R` is there for. An object without one is
used by nothing, or is what other objects are stored in (7.5.7, 7.5.8).

**`tpdf show <path> <file.pdf>`** prints a line for each place, its label, its object and
its value, and exits with 1 where there is none.

**Where the bytes go.** `space_audit::audit` gives how many bytes of the file each use
takes, and its largest objects. The uses add up to the length of the file, whatever the
file holds: it is walked from its first byte to its last and each stretch of it is
counted once (`crates/tinker-pdf-cos/src/stretches.rs`).

| Use | What is counted to it |
| --- | --- |
| `Images`, `Fonts`, `Content`, `Graphics` | what a page is drawn with, each with what only it names; `Graphics` is colours and their profiles, shadings, functions and graphics states |
| `Structure`, `Forms`, `Annotations` | the logical structure, the fields with their widgets, the other annotations, and the looks of both |
| `Metadata`, `Thumbnails`, `Attachments` | the packets and the information dictionary, the pages in small, the files in the file |
| `Document` | the rest of what the trailer leads to: the catalog, the pages, the outline, names, actions, layers |
| `CrossReference` | tables, their streams and trailers, and what a linearized file says of itself |
| `Unreferenced` | objects that nothing leads to, as far as the document can be read |
| `OldRevisions` | objects that a later revision replaced or freed (7.5.6) |
| `Spacing`, `Unknown` | the header, comments and the white space between objects; and what is none of all this, an object stream that cannot be read among it |

An object is for what it says it is, and where it does not say for what leads to it in the
fewest steps from the trailer, a reference being none of them (7.3.10). One in an object
stream takes as large a part of that as of what it holds, to the byte. The bytes are the
file's: compressed, and encrypted where it is.

**The check.** `Document::validate` reads a file again with the leniency ladder off
and says what is wrong with it: each finding a `Defect`, with the object and the byte
it is at. What it reads, and what it cannot establish, is in
[verification](../verification.md).

**Every defect is of one part of the file**, its `DefectCategory`
(`DefectKind::category`), so that a caller who asks one question of a file, whether its
cross-reference holds for one, can tell the answer from the rest. What the reader
repaired is a defect of the part that it repaired. The match that says so has no arm
for the rest, so a rule that comes is not built before it has a category.

**`tpdf check --strict` exits by the first part that has a defect**, in this order,
which is the one in which a part explains the next:

| Status | Category | What is wrong there |
| --- | --- | --- |
| 3 | `cross-reference` | where the objects are: `startxref`, the tables, the streams and the chain of them, and each entry against its object (7.5.4, 7.5.6, 7.5.8) |
| 4 | `stream-lengths` | a stream's `/Length`, and the `endstream` it leads to (7.3.8) |
| 5 | `encryption` | what the file says of how it is encrypted (7.6) |
| 6 | `linearization` | the parameter dictionary and the hint tables (Annex F) |
| 7 | `object-streams` | their headers, and the objects in them (7.5.7) |
| 8 | `page-tree` | its nodes, how many pages each has, and the box a page has to have (7.7.3) |
| 9 | `file-frame` | the header, the end of the file, and the trailer (7.5.2, 7.5.5) |
| 10 | `objects` | how an object is written, and that what it refers to is there (7.3) |
| 11 | `stream-data` | what a stream's filters make of its data (7.4) |
| 12 | `document` | what the document says: its catalog, outline, annotations and attachments, and what its pages draw with |

The other statuses are every command's: 0 where each file opened and nothing that was
asked for was found, 1 where a file did not open, or breaks a clause of the standard it
claims (`--pdfa`, `--pdfua`, `--pdfx`) or was not judged to its end by it, and 2 for the
command line. A file that did not open goes before a defect of any other, and a defect
before a clause. Of several files, the status is that of the first part that has a
defect in any. The statuses are a contract: none is changed and none is given to another
category. Under each file every category that has a defect is named with their count,
and at the end those of all.

## API

```rust
use tinker_pdf::inspect::{find, spelled, Labels};
use tinker_pdf::{category_counts, DefectCategory, Document};

let document = Document::open(bytes)?;
for font in find(&document, "pages/*/Resources/Font/*")?.found {
    // `font.path` is a path of the editor's, `font.object` its object.
    println!("{}  {}", font.label, spelled(&document, &font.value));
}
let labels = Labels::of(&document);
for object in labels.objects() {
    if let Some(path) = labels.path(object) {
        println!("{object}  {path}");
    }
}

let audit = tinker_pdf::space_audit::audit(&document, 20);
for taken in &audit.uses {
    println!("{:?}: {} of {} bytes", taken.of, taken.bytes, audit.length);
}

let defects = document.validate();
let of = category_counts(&defects);             // each of them, those with none too
let holds = of[&DefectCategory::CrossReference] == 0;
for defect in &defects {
    println!("{}: {defect}", defect.kind.category().as_str());
}
```

## Refused by name

| What | Typed variant | Why (one line) | See |
| --- | --- | --- | --- |
| A path that is none | `ObjectPathError::Malformed`, with the byte it stops being one at | a step is a name as 7.3.5 spells it, a position or a `*`, and a page is a number from 1 | 7.3.5 |
| A path without a `*` to a place that is not there | `ObjectPathError::Missing`, with the part of it that is not | a null entry and a reference to nothing are no place (7.3.7, 7.3.10) | 7.3.10 |
| A step into a value that has none | `ObjectPathError::NothingInside` | a number, a string and a name hold nothing, and an array has no keys | 7.3 |

## Verified

`crates/tinker-pdf/tests/inspection.rs` walks every committed document by itself and
holds each path to what stands there, to the editor's reading of the same path, and each
label to the fewest references; and a document made for it to what none of those has.
`tools/tpdf/tests/show.rs` holds the command to the engine over `testdata/`.

`crates/tinker-pdf/tests/space_audit.rs` holds the uses of every committed document to its
length, of what each layout makes of it and of what is left of it cut short, behind other
bytes and written over; and each object of a document of every use to what it is for and to
the bytes it was written in.

`tools/tpdf/tests/check.rs` damages each part of a file that this engine wrote, by as
many bytes as there were, and holds the command to the one category it names and to its
status, a file of two damages and two files to the first, and the help to the table. A
clean file exits with 0. What each rule finds is held by
`crates/tinker-pdf-cos/tests/strict_validator.rs`.
