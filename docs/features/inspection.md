# Inspection

Whether a file is laid out as ISO 32000 has it, and where it is not, part by part,
with an exit status for each that a script can rely on.

## What it does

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
asked for was found, 1 where a file did not open or breaks a clause of the standard it
claims (`--pdfa`, `--pdfua`, `--pdfx`), and 2 for the command line. A file that did not
open goes before a defect of any other, and a defect before a clause. Of several files,
the status is that of the first part that has a defect in any. The statuses are a
contract: none is changed and none is given to another category. Under each file every
category that has a defect is named with their count, and at the end those of all.

## API

```rust
use tinker_pdf::{category_counts, DefectCategory, Document};

let defects = Document::open(bytes)?.validate();
let of = category_counts(&defects);             // each of them, those with none too
let holds = of[&DefectCategory::CrossReference] == 0;
for defect in &defects {
    println!("{}: {defect}", defect.kind.category().as_str());
}
```

## Verified

`tools/tpdf/tests/check.rs` damages each part of a file that this engine wrote, by as
many bytes as there were, and holds the command to the one category it names and to its
status, a file of two damages and two files to the first, and the help to the table. A
clean file exits with 0. What each rule finds is held by
`crates/tinker-pdf-cos/tests/strict_validator.rs`.
