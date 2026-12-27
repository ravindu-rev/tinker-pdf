# Inspection

What a document is made of, for whoever looks at it: what stands at a path into it,
the way to each of its objects, where the bytes of its file go, and all of it as JSON.
And whether its file is laid out as ISO 32000 has it, part by part, with an exit status
for each that a script can rely on.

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

**A document as JSON.** `json_form::to_json` writes a document as JSON (RFC 8259) with
nothing of it lost: every object of the file with its number and generation and where it
is, its streams with their data in base64 as the file has it behind its filters, the
trailer, and each section of the cross-reference as the file spells it, its kind, its
offset, its entries, free ones among them, and its own trailer. JSON has five kinds of
value and PDF nine (7.3), so a value's kind is told by how it is written:

| PDF | JSON |
| --- | --- |
| null, a boolean | the same |
| an integer | a number without a point: `12` |
| a real | a number with one: `0.5`, `12.0` |
| a name | a string from its `/` on, spelled as 7.3.5 has it: `"/Type"`, `"/A#20B"` |
| a string between parentheses | a string between parentheses, a character for each byte, U+0000 to U+00FF: `"(Hello)"` |
| a string of digits | its digits between angle brackets: `"<48656C6C6F>"` |
| an array, a dictionary | an array, and an object whose keys are spelled as names |
| a reference | a string: `"12 0 R"` |

A number has the digits it takes to be read back as the very one. What was encrypted is
written as it is read, and says that it was; a document that is locked is not written.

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

**The grammar of objects.** `tinker-pdf-cos` has the tables of the PDF Association's
object model for PDF 1.0 to 2.0: each type of object, and of each of its keys the types
of its value, the versions that brought and deprecated it, whether it has to be there and
to be an object of its own, its default, the values there may be and the types of object
it leads to (`crates/tinker-pdf-cos/src/validate/grammar.rs`). Every cell is there as it
is published, and is read into what it says; what a rule makes depend on another key is
in the model's own predicates. Nothing that opens, draws or writes a document reaches the
tables, so a build that does no more is without them
([THIRDPARTY.md](../../THIRDPARTY.md)).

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

std::fs::write("report.json", tinker_pdf::json_form::to_json(&document)?)?;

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
| The JSON of a document that no password has opened | `JsonFormError::Unreadable` | its strings and its streams would be said to be what they are not | 7.6 |
| The JSON of a document that would have more than 256 bytes of it for each byte of the file, a file of less than 1 MiB having as much as one of that length | `JsonFormError::TooLarge` | an object stream holds one byte a million times over in a few hundred, and what it holds is written out here (`MAX_JSON_MULTIPLE`) | 7.5.7 |

## Verified

`crates/tinker-pdf/tests/json_form.rs` reads the JSON of every committed document with a
reader of its own and holds it to the document, object by object, stream by stream and
entry by entry, of what each layout makes of it and what an update adds to it; and one of
every kind of value to the form that each has.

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
