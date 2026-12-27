//! Tables: the ones a producer **stated** in the structure tree, and — opt-in,
//! labelled as such — the ones this engine **infers** from what a page draws.
//!
//! Design: `docs/design/table-reconstruction.md`. This module holds both
//! halves, and they are different types on purpose: a [`StatedTable`] is a
//! reader of what the file says, and a guessed grid is never one.
//!
//! # Stated tables
//!
//! [`crate::Page::stated_tables`] walks the structure tree's `Table` elements
//! (14.8.4.3.4, after the role map), their `TR` rows — through `THead`,
//! `TBody` and `TFoot`, which group rows and say nothing about the grid — and
//! each row's `TH` and `TD` cells, and gives each cell the characters
//! [`crate::StructureTree::text_for_page`]'s join claims for it over the
//! **same** [`crate::TextPage`] [`crate::Page::text`] returns. Cells are placed on the
//! grid the way a table model places them: each in the first column of its
//! row that no cell above still spans, `/RowSpan` and `/ColSpan` (Table 349)
//! taken as written. A placement the arithmetic does not allow — a cell over
//! a slot another already holds, a row span past the last row — is
//! [`TableWarning::SpanInconsistent`] rather than a repair, and a row whose
//! width is not the table's is [`TableWarning::RaggedRows`]: the reader says
//! what the file said, and that it did not add up.
//!
//! # Rules
//!
//! [`crate::Page::table_rules`] is the evidence an inferred table is built on,
//! read on its own: every stroked segment and thin filled rectangle the page
//! draws that a table could be ruled with, in default user space, cut to the
//! rectangular clip in force when it was drawn — the page read through the
//! same one interpretation the text is (`observe.rs`). A rule under a clip that
//! is not a rectangle is refused and counted
//! ([`TableWarning::ClipNotRectangular`]); a page that draws more than
//! [`MAX_TABLE_RULES`] has none read ([`TableWarning::TooManyRules`]).
//!
//! # Inferred tables
//!
//! [`crate::Page::inferred_tables`] — opt-in, never the default, and never a
//! structure element — builds tables from the page's rules. Rules along one
//! axis within [`LATTICE_MERGE_EMS`] of each other are one lattice line (the
//! two halves of a collapsed CSS border, the two borders of cells with
//! spacing between), and collinear pieces whose gaps are no wider are one
//! segment; a segment shorter than [`RULE_MIN_EMS`] is not a rule. Nor is a
//! line of the text in a cell, an underline or one through a word, however
//! near the cell's borders it ends. A horizontal and a vertical line meet
//! when each reaches the other to within the same distance, and a lattice is
//! a maximal set of lines joined by meetings. Its row lines and column lines
//! bound the cells; every character goes to the cell holding the centre of
//! its box, so a line the text device joined across two cells is split at the
//! rule, and a glyph straddling a rule is counted
//! ([`TableWarning::TextCrossesRule`]). Rows are read top to bottom and cells
//! left to right, and [`InferredTable::permutation`] gives every character's
//! stream position, so the caller can undo the table character for character.
//!
//! **What is not a table.** A lattice of one cell is a box. One with text in
//! fewer than two cells, or in fewer than one cell in [`LATTICE_TEXT_SHARE`],
//! is a grid of empty boxes — a form — or a page of hatching. Two lattices
//! whose frames overlap with neither inside the other have lines that pass
//! each other without meeting, which no table draws, and neither is read
//! ([`TableWarning::LatticesCross`]). On a page whose structure tree states a
//! table, the stated one is the answer ([`TableWarning::TreePresent`]): a guess
//! is never preferred to a statement.
//!
//! **A table in a cell.** A lattice inside one cell of another, a cell merged
//! from several among them, is a table of that cell's
//! ([`InferredCell::tables`]), and the table around it is what it is without
//! it: its characters are the cell's too, together and in its own order, so of
//! the tables a page lists no two hold one character. One that is in no one
//! cell is not read and is named ([`TableWarning::NestedLattice`]). One inside a
//! lattice that is no table is read as if that were not there.
//!
//! **A table a page break cut** is two on the pages it lies on. One that ends
//! in the page's foot band, or in the lowest [`TABLE_FOOT`] of the page with
//! nothing under it but what lies in that band, may continue overleaf
//! ([`TableWarning::MayContinue`]), and [`crate::Document::tables`] joins it to
//! the part on the next page (`across.rs`).
//!
//! # Every question is bounded
//!
//! The spans are the file's, so a cell may claim four billion columns. A
//! table has no more columns than it has cells — a column no cell starts in
//! is a span reaching past the table — so the grid is clamped there and the
//! clamp named. Placement asks of a column only where it is next free, which a
//! segment tree over the columns answers in a logarithm, so a table whose
//! every cell spans every row is a sort and not a square.
//!
//! # A tree's tables, found once
//!
//! A tree is walked once for its tables, each cell noted under every page its
//! subtree names (`StatedIndex`), so a page's are read from the elements that
//! name the page, and a table over a run of pages costs its own content and
//! not its whole grid again on each of them.
//!
//! # Tables written out
//!
//! [`InferredTable::serialize`] and [`StatedTable::serialize`] write a table
//! in a [`TableFormat`] (`export.rs`).
//!
//! # A page's tables
//!
//! One whose cells have rules round them, as a file of commas:
//!
//! ```
//! # /// A table of two columns, each cell 20 high and with a rule round it, from `top` down.
//! # fn ruled(top: f64, rows: &[[&str; 2]]) -> String {
//! #     let mut drawn = "0.5 w ".to_owned();
//! #     for (at, row) in rows.iter().enumerate() {
//! #         let foot = top - 20.0 * (at + 1) as f64;
//! #         for (x, words) in [20, 140].into_iter().zip(row) {
//! #             drawn += &format!("{x} {foot} 120 20 re S BT /F1 10 Tf ");
//! #             drawn += &format!("{} {} Td ({words}) Tj ET ", x + 6, foot + 6.0);
//! #         }
//! #     }
//! #     drawn
//! # }
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.raw(
//! #         ruled(180.0, &[["Item", "Rate"], ["Water", "31.20"], ["Waste", "12.00"]])
//! #             .as_bytes(),
//! #     );
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::tables::{InferredTable, InferredTables, TableOptions};
//! use tinker_pdf::tables::{TableEvidence, TableFormat};
//!
//! let page = document.page(0).ok_or("a page")?;
//! let found: InferredTables = page.inferred_tables(&TableOptions::default());
//! let table: &InferredTable = &found.tables[0];
//! assert_eq!((table.rows, table.columns, table.evidence), (3, 2, TableEvidence::Ruled));
//! assert_eq!(table.serialize(TableFormat::Csv), "Item,Rate\r\nWater,31.20\r\nWaste,12.00\r\n");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! One that a program tagged says itself what each cell is, and is preferred to
//! any guess:
//!
//! ```
//! # let markup = r#"<!DOCTYPE html><html lang="en"><body><table>
//! # <tr><th>Item</th><th>Rate</th></tr><tr><td>Water</td><td>31.20</td></tr>
//! # </table></body></html>"#;
//! # let document = tinker_pdf::Document::open(markup.as_bytes())?;
//! use tinker_pdf::tables::{PageTables, StatedCell, StatedTable, TableFormat, TableSource};
//!
//! let page = document.page(0).ok_or("a page")?;
//! let PageTables::Stated(tables) = page.tables(TableSource::Inferred) else {
//!     return Err("its tags say so")?;
//! };
//! let table: &StatedTable = &tables[0];
//! let heads = table.cells.iter().filter(|cell: &&StatedCell| cell.header);
//! let heads: Vec<String> = heads.map(|cell| cell.plain_text()).collect();
//! assert_eq!(heads, ["Item", "Rate"]);
//! assert!(table.serialize(TableFormat::Markdown).contains("| Water | 31.20 |"));
//! assert_eq!(page.stated_tables().len(), 1);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! One value of one, by the row and the column that it is in, and which row the
//! page sets apart:
//!
//! ```
//! # /// A table of two columns, each cell 20 high and with a rule round it, from `top` down.
//! # fn ruled(top: f64, rows: &[[&str; 2]]) -> String {
//! #     let mut drawn = "0.5 w ".to_owned();
//! #     for (at, row) in rows.iter().enumerate() {
//! #         let foot = top - 20.0 * (at + 1) as f64;
//! #         for (x, words) in [20, 140].into_iter().zip(row) {
//! #             drawn += &format!("{x} {foot} 120 20 re S BT /F1 10 Tf ");
//! #             drawn += &format!("{} {} Td ({words}) Tj ET ", x + 6, foot + 6.0);
//! #         }
//! #     }
//! #     drawn
//! # }
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.raw(b"0.8 g 20 160 240 20 re f 0 g");
//! #     page.raw(
//! #         ruled(180.0, &[["Item", "Rate"], ["Water", "31.20"], ["Waste", "12.00"]])
//! #             .as_bytes(),
//! #     );
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::tables::{HeaderEvidence, InferredCell, InferredTable, TableOptions};
//!
//! /// What stands in the row that begins with `item`, in the column called `head`.
//! fn value(table: &InferredTable, item: &str, head: &str) -> Option<String> {
//!     let of = |words: &str| table.cells.iter().find(|cell| cell.plain_text() == words);
//!     let (row, column) = (of(item)?.row, of(head)?.column);
//!     let is_there = |cell: &&InferredCell| (cell.row, cell.column) == (row, column);
//!     table.cells.iter().find(is_there).map(|cell| cell.plain_text())
//! }
//!
//! let found = document.page(0).ok_or("a page")?.inferred_tables(&TableOptions::default());
//! assert_eq!(value(&found.tables[0], "Waste", "Rate").as_deref(), Some("12.00"));
//! assert_eq!(found.tables[0].header, HeaderEvidence::FillBeneath);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # A document's tables
//!
//! One that goes on over a page is one, and says which of its rows each page
//! has:
//!
//! ```
//! # /// A table of two columns, each cell 20 high and with a rule round it, from `top` down.
//! # fn ruled(top: f64, rows: &[[&str; 2]]) -> String {
//! #     let mut drawn = "0.5 w ".to_owned();
//! #     for (at, row) in rows.iter().enumerate() {
//! #         let foot = top - 20.0 * (at + 1) as f64;
//! #         for (x, words) in [20, 140].into_iter().zip(row) {
//! #             drawn += &format!("{x} {foot} 120 20 re S BT /F1 10 Tf ");
//! #             drawn += &format!("{} {} Td ({words}) Tj ET ", x + 6, foot + 6.0);
//! #         }
//! #     }
//! #     drawn
//! # }
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.raw(ruled(60.0, &[["Item", "Rate"], ["Water", "31.20"]]).as_bytes());
//! # });
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.raw(
//! #         ruled(195.0, &[["Item", "Rate"], ["Waste", "12.00"], ["Meter", "4.80"]])
//! #             .as_bytes(),
//! #     );
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::tables::{DocumentTable, TableGrid, TableOptions, TablePage, TablePart};
//!
//! let pages: Vec<TablePage> = document.tables(0..2, &TableOptions::default()).collect();
//! assert_eq!((pages[0].tables.len(), pages[1].tables.len()), (1, 0));
//! let table: &DocumentTable = &pages[0].tables[0];
//! assert_eq!(table.pages(), 0..2);
//! let rows = |part: &TablePart| part.rows.clone();
//! assert_eq!(table.parts.iter().map(rows).collect::<Vec<_>>(), [0..2, 2..4]);
//! // The row that heads it again on the second page is none of its own.
//! let TableGrid::Inferred(grid) = &table.grid else { return Err("its rules")? };
//! assert_eq!((grid.rows, table.parts[1].repeated.len()), (4, 2));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A program that reads them as JSON looks at the version first:
//!
//! ```
//! # /// A table of two columns, each cell 20 high and with a rule round it, from `top` down.
//! # fn ruled(top: f64, rows: &[[&str; 2]]) -> String {
//! #     let mut drawn = "0.5 w ".to_owned();
//! #     for (at, row) in rows.iter().enumerate() {
//! #         let foot = top - 20.0 * (at + 1) as f64;
//! #         for (x, words) in [20, 140].into_iter().zip(row) {
//! #             drawn += &format!("{x} {foot} 120 20 re S BT /F1 10 Tf ");
//! #             drawn += &format!("{} {} Td ({words}) Tj ET ", x + 6, foot + 6.0);
//! #         }
//! #     }
//! #     drawn
//! # }
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.raw(
//! #         ruled(180.0, &[["Item", "Rate"], ["Water", "31.20"], ["Waste", "12.00"]])
//! #             .as_bytes(),
//! #     );
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::tables::{TableFormat, TableOptions, TableWriter, TABLE_FORMAT_VERSION};
//!
//! let mut writer = TableWriter::new(TableFormat::Json);
//! document.tables(0..1, &TableOptions::default()).for_each(|page| writer.page(&page));
//! let version = format!("\"version\":{},", TABLE_FORMAT_VERSION);
//! assert!(writer.finish().contains(&version));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What a table is told by
//!
//! The rules of a page, whether they make a table or not:
//!
//! ```
//! # /// A table of two columns, each cell 20 high and with a rule round it, from `top` down.
//! # fn ruled(top: f64, rows: &[[&str; 2]]) -> String {
//! #     let mut drawn = "0.5 w ".to_owned();
//! #     for (at, row) in rows.iter().enumerate() {
//! #         let foot = top - 20.0 * (at + 1) as f64;
//! #         for (x, words) in [20, 140].into_iter().zip(row) {
//! #             drawn += &format!("{x} {foot} 120 20 re S BT /F1 10 Tf ");
//! #             drawn += &format!("{} {} Td ({words}) Tj ET ", x + 6, foot + 6.0);
//! #         }
//! #     }
//! #     drawn
//! # }
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.raw(
//! #         ruled(180.0, &[["Item", "Rate"], ["Water", "31.20"], ["Waste", "12.00"]])
//! #             .as_bytes(),
//! #     );
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::tables::{TableRule, TableRules, RULE_MIN_EMS};
//!
//! let drawn: TableRules = document.page(0).ok_or("a page")?.table_rules();
//! assert!(drawn.warnings.is_empty());
//! // The table's text is of ten points, and none of its rules is shorter than its letters.
//! let length = |rule: &TableRule| rule.to - rule.from;
//! assert!(drawn.rules.iter().map(length).all(|length| length >= 10.0 * RULE_MIN_EMS));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A page without any may have rows of words that begin in the same places, as
//! often as makes a table of them:
//!
//! ```
//! # let page = |rows: usize| {
//! #     let mut builder = tinker_pdf::DocumentBuilder::new();
//! #     builder.add_base_font(b"F1", b"Helvetica");
//! #     builder.add_page(300.0, 200.0, |page| {
//! #         for row in 0..rows {
//! #             let y = 170.0 - 18.0 * row as f64;
//! #             page.text(b"F1", 12.0, 20.0, y, "Water");
//! #             page.text(b"F1", 12.0, 160.0, y, "31.20");
//! #         }
//! #     });
//! #     let document = tinker_pdf::Document::open(builder.finish()).expect("it opens");
//! #     document.page(0).expect("a page")
//! # };
//! use tinker_pdf::tables::{TableEvidence, TableOptions, TableWarning, ALIGNED_REPEATS};
//!
//! // `page` is a page of so many lines, each a word and a number far to the right of it.
//! let found = |rows: usize| page(rows).inferred_tables(&TableOptions::default()).tables;
//! assert!(found(ALIGNED_REPEATS - 1).is_empty());
//! let table = &found(ALIGNED_REPEATS)[0];
//! assert_eq!((table.evidence, table.columns), (TableEvidence::Aligned, 2));
//! assert_eq!(table.warnings, [TableWarning::NoRules]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What is a table
//!
//! What makes a table of three rows that no rule is drawn round: how far their
//! words are apart, how well the second ones stand under each other, and how
//! far one row is from the next:
//!
//! ```
//! # let is_table = |gap: f64, off: f64, apart: f64| {
//! #     let mut builder = tinker_pdf::DocumentBuilder::new();
//! #     builder.add_base_font(b"F1", b"Helvetica");
//! #     builder.add_page(300.0, 200.0, |page| {
//! #         for row in 0..3 {
//! #             let y = 170.0 - 12.0 * apart * row as f64;
//! #             // A space is 0.278 of an em, and an `m` 0.833.
//! #             let spaces = (gap / 0.278).round();
//! #             let words = "mmm".to_owned() + &" ".repeat(spaces as usize);
//! #             page.text(b"F1", 12.0, 20.0, y, &words);
//! #             let next = 3.0 * 0.833 + 0.278 * spaces + off * (row % 2) as f64;
//! #             page.text(b"F1", 12.0, 20.0 + 12.0 * next, y, "31.20");
//! #         }
//! #     });
//! #     let page = tinker_pdf::Document::open(builder.finish())
//! #         .expect("it opens")
//! #         .page(0)
//! #         .expect("a page");
//! #     !page.inferred_tables(&tinker_pdf::TableOptions::default()).tables.is_empty()
//! # };
//! use tinker_pdf::tables::{ALIGNED_EDGE_EMS, ALIGNED_GAP_EMS, ALIGNED_ROW_LINES};
//!
//! // `is_table` is whether the rows are found to be one: with so many ems of spaces between the
//! // words, the second one of every other row so many ems further on, and the rows so many lines
//! // apart.
//! assert!(is_table(1.2 * ALIGNED_GAP_EMS, 0.0, 1.5));
//! assert!(!is_table(0.8 * ALIGNED_GAP_EMS, 0.0, 1.5));
//! assert!(is_table(3.0, 0.8 * ALIGNED_EDGE_EMS, 1.5));
//! assert!(!is_table(3.0, 1.6 * ALIGNED_EDGE_EMS, 1.5));
//! assert!(is_table(3.0, 0.0, 0.9 * ALIGNED_ROW_LINES));
//! assert!(!is_table(3.0, 0.0, 1.5 * ALIGNED_ROW_LINES));
//! ```

use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_content::text::INSERTED_SPACE_GAP;
use tinker_pdf_content::{Quad, TextChar, TextPage};
use tinker_pdf_cos::{ObjRef, TableScope};

use crate::observe::{Fill, Observed};
use crate::reading_order::ordered;
use crate::structure::{self, ElementRun, StructElement, StructKid, StructureTree, TextSource};
use crate::text_model::{RULE_ACROSS, RULE_JOIN};
use crate::Page;

mod across;
pub(crate) mod export;

pub(crate) use across::{headed, shaded_rows, Joiner};
pub use across::{DocumentTable, DocumentTables, TableGrid, TablePage, TablePart, CAPTION_EMS};
pub use export::{TableFormat, TableWriter, TABLE_FORMAT_VERSION};

/// How many rules one page may contribute to table reconstruction.
///
/// Finding where rules meet is quadratic in their number — every horizontal
/// rule against every vertical one — and a page of hatching is a denial of
/// service with a table's name. Past this the page's rules are not read at
/// all and [`TableWarning::TooManyRules`] says how many there were; the text
/// is untouched, and so is every other inference. The same number bounds the
/// filled rectangles kept as header evidence, read the same way: past it none
/// is, and [`TableWarning::TooManyFills`] says how many there were. It bounds
/// what [`form_detect`](crate::form_detect) reads of a page too, its lines, its
/// filled rectangles, its other shapes and its images, each by itself; past any
/// of them a page has no field found on it, and
/// [`DetectionWarning::TooMuchDrawn`](crate::form_detect::DetectionWarning::TooMuchDrawn)
/// says so.
///
/// | | Rules |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 16 384 |
/// | Any other fixture here: a ruled grid of a dozen cells drawn as cell borders | 48 |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 8 000 |
/// | A 300-page reflowable book | 240 |
/// | **This cap** | **16 384** |
///
/// The comic is one image a page. The fixed document is gap 30's yardstick,
/// 2 000 drawable elements a page, taken at its worst for this count: every
/// element a stroked rectangle, four rules each. The book is arithmetic about
/// what the EPUB path draws: a forty-cell table with a border on every cell,
/// a border being four filled rectangles, plus its frame and a rule under its
/// header — about 170 — rounded up. At the cap the junction search is 2^26
/// comparisons, a fraction of a second. **Not sized from the corpus**, which
/// the design asked for: the fetched corpora were not reachable where this
/// landed, so `table_census.rs` prints the most rules any corpus page draws
/// and this number is owed a look against it.
///
/// ```
/// # let lines = (0..=tinker_pdf::tables::MAX_TABLE_RULES).map(|n| (n % 128 * 4, n / 128 * 4));
/// # let lines: String = lines.map(|(x, y)| format!("{x} {y} m {} {y} l S ", x + 3)).collect();
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(600.0, 600.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 580.0, "A field of grass");
/// #     page.raw(lines.as_bytes());
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::tables::{TableOptions, TableWarning, MAX_TABLE_RULES};
///
/// // A drawing of a line more than that, which nobody would take for a table.
/// let page = document.page(0).ok_or("a page")?;
/// let found = page.inferred_tables(&TableOptions::default());
/// assert!(found.tables.is_empty() && found.rules.is_empty());
/// let drawn = MAX_TABLE_RULES + 1;
/// assert!(found.warnings.contains(&TableWarning::TooManyRules { drawn }));
/// assert_eq!(page.text().plain_text(), "A field of grass\n");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const MAX_TABLE_RULES: usize = 1 << 14;

/// How close two rules along one axis may be, and how near a rule's end may
/// come to another rule, and still be one lattice line or a meeting, in ems of
/// the page's median text size.
///
/// The two borders of adjacent cells with CSS's default `border-spacing`
/// stand 2.25 pt apart at twelve points, and a separated border stops that
/// short of its neighbour; half an em takes both, and a cell is never
/// narrower than half an em of text and its padding.
///
/// A table whose cells each have a border of their own, with some room between
/// them:
///
/// ```
/// # let is_table = |ems: f64| {
/// #     let apart = 10.0 * ems;
/// #     let mut drawn = "0.5 w ".to_owned();
/// #     for (at, words) in ["Water", "31.20", "Waste", "12.00"].iter().enumerate() {
/// #         let x = 20.0 + (at % 2) as f64 * (100.0 + apart);
/// #         let y = 140.0 - (at / 2) as f64 * (20.0 + apart);
/// #         let cell = format!(
/// #             "{x} {y} 100 20 re S BT /F1 10 Tf {} {} Td ({words}) Tj ET ",
/// #             x + 9.0,
/// #             y + 6.0
/// #         );
/// #         drawn += &cell;
/// #     }
/// #     let mut builder = tinker_pdf::DocumentBuilder::new();
/// #     builder.add_base_font(b"F1", b"Helvetica");
/// #     builder.add_page(300.0, 200.0, |page| page.raw(drawn.as_bytes()));
/// #     let page = tinker_pdf::Document::open(builder.finish())
/// #         .expect("it opens")
/// #         .page(0)
/// #         .expect("a page");
/// #     let found = page.inferred_tables(&tinker_pdf::TableOptions::default());
/// #     found
/// #         .tables
/// #         .iter()
/// #         .any(|table| table.evidence == tinker_pdf::tables::TableEvidence::Ruled)
/// # };
/// use tinker_pdf::tables::LATTICE_MERGE_EMS;
///
/// // `is_table` is whether four cells that are so many ems apart are found to be one.
/// assert!(is_table(0.8 * LATTICE_MERGE_EMS));
/// assert!(!is_table(1.5 * LATTICE_MERGE_EMS));
/// ```
pub const LATTICE_MERGE_EMS: f64 = 0.5;

/// The shortest lattice segment, in ems, after collinear pieces are merged.
///
/// **One, not the design's two**: a single-line row with CSS's ordinary
/// padding is about one and three quarter ems tall, so at two a one-row
/// table's verticals — and every row's, before they are merged — were not
/// rules. An underline is as long as a word or a line is, and no rule at any
/// length: it is told by the letters over it.
pub const RULE_MIN_EMS: f64 = 1.0;

/// How far past the letters that it is under or through a rule may run and be
/// a line of theirs, in ems: what the rounding of their widths comes to. The
/// border of a cell runs on over the cell's padding, which is a pixel where a
/// sheet states none, a sixteenth of an em.
const TEXT_LINE_OVERRUN_EMS: f64 = 0.05;

/// A lattice whose cells hold text in fewer than one in this many is not a
/// table: a form's empty boxes, or a page of hatching. It also bounds what is
/// made: cells are made only for a lattice that passes, so at most this
/// multiple of the page's characters.
///
/// A form that nobody has filled in is a grid as much as a table is:
///
/// ```
/// # let is_table = |filled: usize| {
/// #     let mut drawn = "0.5 w ".to_owned();
/// #     for cell in 0..12 {
/// #         let (x, y) = (20 + cell % 3 * 80, 140 - cell / 3 * 20);
/// #         drawn += &format!("{x} {y} 80 20 re S ");
/// #         if cell < filled {
/// #             drawn += &format!("BT /F1 10 Tf {} {} Td (Mills) Tj ET ", x + 6, y + 6);
/// #         }
/// #     }
/// #     let mut builder = tinker_pdf::DocumentBuilder::new();
/// #     builder.add_base_font(b"F1", b"Helvetica");
/// #     builder.add_page(300.0, 200.0, |page| page.raw(drawn.as_bytes()));
/// #     let page = tinker_pdf::Document::open(builder.finish())
/// #         .expect("it opens")
/// #         .page(0)
/// #         .expect("a page");
/// #     !page.inferred_tables(&tinker_pdf::TableOptions::default()).tables.is_empty()
/// # };
/// use tinker_pdf::tables::LATTICE_TEXT_SHARE;
///
/// // `is_table` is whether a grid of twelve boxes is found to be one, so many of them filled in.
/// let enough = 12 / LATTICE_TEXT_SHARE;
/// assert!(is_table(enough) && !is_table(enough - 1));
/// ```
pub const LATTICE_TEXT_SHARE: usize = 4;

/// The narrowest gap between two glyphs of a line that cuts it into two
/// fragments for an aligned table, in ems: a word space is a quarter to a
/// third of one, so a gap of a whole em is a gap between cells. A narrower one
/// cuts it only where a column of the table that they make starts past it.
pub const ALIGNED_GAP_EMS: f64 = 1.0;

/// How far apart, in ems, the edges of fragments may be and still start one
/// column of an aligned table (the design's quarter em).
pub const ALIGNED_EDGE_EMS: f64 = 0.25;

/// On how many rows a column's start must recur — and how many consecutive
/// rows of two fragments or more make a run — for an aligned table (the
/// design's three).
pub const ALIGNED_REPEATS: usize = 3;

/// How many lines apart two rows of an aligned table may stand and still be
/// one run.
pub const ALIGNED_ROW_LINES: f64 = 2.0;

/// The share of a page's height, from its foot, in which a table that ends with
/// nothing under it may continue overleaf ([`TableWarning::MayContinue`]): many
/// a page's body ends above its foot band, and a row that did not fit leaves
/// its own height empty besides.
///
/// ```
/// # /// A table of two columns, each cell 20 high and with a rule round it, from `top` down.
/// # fn ruled(top: f64, rows: &[[&str; 2]]) -> String {
/// #     let mut drawn = "0.5 w ".to_owned();
/// #     for (at, row) in rows.iter().enumerate() {
/// #         let foot = top - 20.0 * (at + 1) as f64;
/// #         for (x, words) in [20, 140].into_iter().zip(row) {
/// #             drawn += &format!("{x} {foot} 120 20 re S BT /F1 10 Tf ");
/// #             drawn += &format!("{} {} Td ({words}) Tj ET ", x + 6, foot + 6.0);
/// #         }
/// #     }
/// #     drawn
/// # }
/// # let page = |foot: f64| {
/// #     let mut builder = tinker_pdf::DocumentBuilder::new();
/// #     builder.add_base_font(b"F1", b"Helvetica");
/// #     let drawn = ruled(foot + 40.0, &[["Item", "Rate"], ["Water", "31.20"]]);
/// #     builder.add_page(300.0, 200.0, |page| page.raw(drawn.as_bytes()));
/// #     tinker_pdf::Document::open(builder.finish())
/// #         .expect("it opens")
/// #         .page(0)
/// #         .expect("a page")
/// # };
/// use tinker_pdf::tables::{TableOptions, TableWarning, TABLE_FOOT};
///
/// // `page` is a page 200 high with a table that ends so far up.
/// let may_go_on = |foot: f64| {
///     let found = page(foot).inferred_tables(&TableOptions::default());
///     found.tables[0].warnings.contains(&TableWarning::MayContinue)
/// };
/// assert!(may_go_on(0.9 * TABLE_FOOT * 200.0));
/// assert!(!may_go_on(1.1 * TABLE_FOOT * 200.0));
/// ```
pub const TABLE_FOOT: f64 = 0.25;

/// The most slots, rows by columns, a stated table's grid is written out slot
/// by slot at, whatever its cells are; a grid of [`SLOTS_A_CELL`] slots to a
/// cell or fewer is written so at any size.
///
/// A format with no spans writes a field for every slot, and a stated table's
/// slots are the file's arithmetic: `n` cells, half of them in one row and
/// each spanning the rows of the other half, are a grid of `n²/4` slots. Past
/// this the table is [`TableWarning::SparseGrid`], and written so in the size
/// of its cells.
///
/// | | Slots |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 1 048 576 |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 2 000 |
/// | A 300-page reflowable book | 40 |
/// | **This cap** | **1 048 576** |
///
/// A page of the fixed document holds two thousand drawable elements, so a
/// table of that many cells at the most, and the book's largest table is forty
/// cells. A joined table of a thousand pages of such cells is two million slots
/// and one to a cell, which the second rule writes whole.
///
/// Whether each row of a table has a field for each of its columns in a file of
/// commas, for a caller who is to read it so:
///
/// ```
/// # let markup = r#"<!DOCTYPE html><html lang="en"><body><table>
/// # <tr><th>Item</th><th>Rate</th></tr><tr><td>Water</td><td>31.20</td></tr>
/// # </table></body></html>"#;
/// # let document = tinker_pdf::Document::open(markup.as_bytes())?;
/// use tinker_pdf::tables::{StatedTable, TableWarning, MAX_TABLE_SLOTS};
///
/// let tables = document.page(0).ok_or("a page")?.stated_tables();
/// let is_square = |table: &StatedTable| {
///     let is_sparse = |warning: &TableWarning| matches!(warning, TableWarning::SparseGrid { .. });
///     table.rows * table.columns <= MAX_TABLE_SLOTS || !table.warnings.iter().any(is_sparse)
/// };
/// assert!(is_square(&tables[0]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const MAX_TABLE_SLOTS: usize = 1 << 20;

/// How many slots to a cell a grid past [`MAX_TABLE_SLOTS`] may have and still
/// be written out slot by slot: an empty field is a byte or two, so its slots
/// cost no more than its cells' own text and boxes did to read.
const SLOTS_A_CELL: usize = 64;

/// Whether a grid of `rows` by `columns` holding `cells` cells is too sparse to
/// write a field for each of its slots ([`MAX_TABLE_SLOTS`]).
pub(crate) fn sparse_grid(rows: usize, columns: usize, cells: usize) -> bool {
    rows.saturating_mul(columns) > MAX_TABLE_SLOTS.max(cells.saturating_mul(SLOTS_A_CELL))
}

/// How many lattices, one inside another, are read: one with this many frames
/// around it is not, whether or not each of those is a table, and
/// [`TableWarning::NestedLattice`] says so.
///
/// A cell keeps its own copy of the characters in it, those of a table inside
/// it among them, and a lattice is read for its text before it is known for a
/// table: so a page's text is walked, and kept, once for each frame around it,
/// and a page may draw thousands one inside another.
///
/// | | Deep |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 8 |
/// | Any other fixture here: a table in a cell of a table | 2 |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 1 |
/// | A 300-page reflowable book | 2 |
/// | **This cap** | **8** |
///
/// The fixed document is a report's ruled tables, and the book one that sets a
/// table in a cell. Mark-up that lays a page out in tables nests them deeper,
/// but draws rules round few of them.
///
/// ```
/// # let page = |frames: usize| {
/// #     let mut drawn = "0.5 w ".to_owned();
/// #     for frame in 0..frames {
/// #         let (x, y) = (10 + 40 * frame, 10 + 12 * frame);
/// #         let (width, height) = (580 - 52 * frame, 240 - 24 * frame);
/// #         drawn += &format!("{x} {y} {width} {height} re S ");
/// #         drawn += &format!("{0} {y} m {0} {1} l S ", x + 28, y + height);
/// #         drawn += &format!("BT /F1 8 Tf {} 126 Td (a) Tj ET ", x + 10);
/// #     }
/// #     drawn += "BT /F1 8 Tf 420 126 Td (b) Tj ET";
/// #     let mut builder = tinker_pdf::DocumentBuilder::new();
/// #     builder.add_base_font(b"F1", b"Helvetica");
/// #     builder.add_page(600.0, 260.0, |page| page.raw(drawn.as_bytes()));
/// #     tinker_pdf::Document::open(builder.finish())
/// #         .expect("it opens")
/// #         .page(0)
/// #         .expect("a page")
/// # };
/// use tinker_pdf::tables::{InferredTable, NestedTable, TableOptions, MAX_TABLE_DEPTH};
///
/// /// How many tables there are one in another, from this one on.
/// fn depth(table: &InferredTable) -> usize {
///     let inside = table.cells.iter().flat_map(|cell| &cell.tables);
///     1 + inside.map(|one: &NestedTable| depth(&one.table)).max().unwrap_or(0)
/// }
///
/// // `page` is a page of so many tables, each in a cell of the one before it.
/// let found = |frames: usize| page(frames).inferred_tables(&TableOptions::default());
/// assert_eq!(depth(&found(MAX_TABLE_DEPTH).tables[0]), MAX_TABLE_DEPTH);
/// assert_eq!(depth(&found(MAX_TABLE_DEPTH + 1).tables[0]), MAX_TABLE_DEPTH);
/// ```
pub const MAX_TABLE_DEPTH: usize = 8;

/// A straight, axis-aligned stretch of ink a table could be ruled with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TableRule {
    /// Whether it runs along `x`.
    pub horizontal: bool,
    /// Where it stands across its length: `y` for a horizontal rule, `x` for
    /// a vertical one, in default user space.
    pub at: f64,
    /// Where it starts along its length; never more than `to`.
    pub from: f64,
    /// Where it ends along its length.
    pub to: f64,
    /// Its weight, in the same units: a stroke's width, or a filled
    /// rectangle's thinner dimension.
    pub width: f64,
}

/// Which tables a caller asks [`crate::Page::tables`] for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TableSource {
    /// The tables the structure tree states: [`crate::Page::stated_tables`].
    #[default]
    Stated,
    /// Tables inferred from what the page draws, labelled as such:
    /// [`crate::Page::inferred_tables`].
    Inferred,
}

/// A page's tables, labelled by where they came from.
#[derive(Clone, Debug)]
pub enum PageTables {
    /// What the structure tree states.
    Stated(Vec<StatedTable>),
    /// What this engine inferred from the page's geometry.
    Inferred(InferredTables),
}

/// How [`crate::Page::inferred_tables`] reads the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableOptions {
    /// Infer even on a page whose structure tree states a table.
    ///
    /// For **measuring** the inference against the tables it hid; the answer
    /// carries [`TableWarning::TreePresent`].
    pub hide_structure: bool,
}

/// What the page shows about a table's first row — evidence, never a header.
///
/// A `TH` is a producer's statement; this is what the ink says, and a caller
/// decides what it means.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HeaderEvidence {
    /// The table has one row, so no row is set apart.
    None,
    /// Every cell of the first row is shaded and no cell of the second is.
    FillBeneath,
    /// The rule under the first row is heavier than the table's other
    /// interior rules, by half again, or doubled where they are single.
    RuleBeneath,
    /// Nothing sets the first row apart: no evidence, and said so.
    FirstRow,
}

/// What a table was inferred from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TableEvidence {
    /// A lattice of drawn rules.
    Ruled,
    /// Text whose fragments start in recurring columns, where no rule was
    /// drawn: weaker evidence, and never averaged with [`Self::Ruled`].
    Aligned,
}

/// One cell of an [`InferredTable`].
#[derive(Clone, Debug)]
pub struct InferredCell {
    /// The row it starts in, from the top, from 0.
    pub row: usize,
    /// The column it starts in, in reading order, from 0.
    pub column: usize,
    /// How many rows it spans.
    pub row_span: usize,
    /// How many columns it spans.
    pub col_span: usize,
    /// Its text, in the order its characters are read.
    pub text: String,
    /// Its characters, taken unchanged from the page the table was inferred
    /// over, those of the tables inside it among them.
    pub chars: Vec<TextChar>,
    /// Where in [`InferredCell::chars`] a further line of the page begins,
    /// ascending: none for a cell whose text is on one of the page's lines.
    /// [`InferredCell::plain_text`] breaks the text there.
    pub line_starts: Vec<usize>,
    /// The tables inside it, in the order they are read.
    pub tables: Vec<NestedTable>,
    /// The cell's rectangle, between the lattice lines that bound it.
    pub quad: Quad,
}

/// A table inside a cell of another ([`InferredCell::tables`]).
///
/// A table in a cell of another, by itself and as a part of what the cell says:
///
/// ```
/// # let mut drawn = "0.5 w ".to_owned();
/// # for frame in 0..2 {
/// #     let (x, y) = (10 + 40 * frame, 10 + 12 * frame);
/// #     let (width, height) = (270 - 52 * frame, 80 - 24 * frame);
/// #     drawn += &format!("{x} {y} {width} {height} re S ");
/// #     drawn += &format!("{0} {y} m {0} {1} l S ", x + 28, y + height);
/// # }
/// # drawn += "BT /F1 8 Tf 16 46 Td (Item) Tj 40 0 Td (Water) Tj 60 0 Td (31.20) Tj ET";
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 100.0, |page| page.raw(drawn.as_bytes()));
/// # let page = tinker_pdf::Document::open(builder.finish())?.page(0).ok_or("a page")?;
/// use tinker_pdf::tables::{NestedTable, TableOptions};
///
/// let found = page.inferred_tables(&TableOptions::default());
/// let cell = &found.tables[0].cells[1];
/// let inside: &NestedTable = cell.tables.first().ok_or("a table in it")?;
/// let own = inside.table.cells.iter().map(|cell| cell.plain_text());
/// assert_eq!(own.collect::<Vec<_>>(), ["Water", "31.20"]);
/// let chars = &cell.chars[inside.chars.clone()];
/// assert!(chars.iter().map(|one| one.text.as_str()).collect::<String>().starts_with("Water"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct NestedTable {
    /// Which of the cell's characters ([`InferredCell::chars`]) are the
    /// table's, in its own order.
    pub chars: std::ops::Range<usize>,
    /// The table.
    pub table: InferredTable,
}

/// A table this engine **inferred** from what a page draws.
///
/// Not the file's statement of a table — see the module documentation — and
/// carrying its evidence and its undo.
#[derive(Clone, Debug)]
pub struct InferredTable {
    /// How many rows.
    pub rows: usize,
    /// How many columns.
    pub columns: usize,
    /// The cells, row by row in reading order.
    pub cells: Vec<InferredCell>,
    /// Whether its columns are counted from the right: most of its characters
    /// are on right-to-left lines.
    pub right_to_left: bool,
    /// The rectangle the lattice's outer lines bound.
    pub bounds: Quad,
    /// What the table was built from.
    pub evidence: TableEvidence,
    /// What the page shows about its first row.
    pub header: HeaderEvidence,
    /// For each character in the table's order, its position in the page's
    /// characters in stream order — blocks, then lines, then characters.
    pub permutation: Vec<usize>,
    /// What building it had to tolerate.
    pub warnings: Vec<TableWarning>,
}

/// A page's inferred tables, the rules they were built from, and what reading
/// the page had to tolerate.
#[derive(Clone, Debug, Default)]
pub struct InferredTables {
    /// The tables, top to bottom.
    pub tables: Vec<InferredTable>,
    /// Every rule the page draws: the evidence, whether or not a table was
    /// made of it.
    pub rules: Vec<TableRule>,
    /// Page-level warnings: the ink's ([`TableWarning::TooManyRules`],
    /// [`TableWarning::TooManyFills`], [`TableWarning::ClipNotRectangular`]),
    /// [`TableWarning::LatticesCross`], [`TableWarning::TreePresent`], and
    /// [`TableWarning::NestedLattice`] of a lattice no table is around.
    pub warnings: Vec<TableWarning>,
}

/// A page's rules and what reading them had to tolerate.
#[derive(Clone, Debug, Default)]
pub struct TableRules {
    /// The rules, in the order the page drew them.
    pub rules: Vec<TableRule>,
    /// [`TableWarning::TooManyRules`], [`TableWarning::TooManyFills`] and
    /// [`TableWarning::ClipNotRectangular`].
    pub warnings: Vec<TableWarning>,
}

/// One table the structure tree states, on one page.
#[derive(Clone, Debug)]
pub struct StatedTable {
    /// The `Table` element's own reference, when it had one.
    pub element: Option<ObjRef>,
    /// How many rows: the `TR` elements, in the tree's order.
    pub rows: usize,
    /// How many columns the placed cells reach.
    pub columns: usize,
    /// The cells, row by row in the tree's order.
    pub cells: Vec<StatedCell>,
    /// The quad enclosing every character the table's cells claim on this
    /// page; `None` when they claim none here.
    pub quad: Option<Quad>,
    /// `/Summary` (Table 349), what the table is for.
    pub summary: Option<String>,
    /// What the table's arithmetic did not allow.
    pub warnings: Vec<TableWarning>,
}

/// One cell of a [`StatedTable`].
#[derive(Clone, Debug)]
pub struct StatedCell {
    /// The row it starts in, from 0.
    pub row: usize,
    /// The column it starts in, from 0.
    pub column: usize,
    /// How many rows it spans: `/RowSpan`, 1 when the file states none.
    pub row_span: usize,
    /// How many columns: `/ColSpan`, 1 when the file states none.
    pub col_span: usize,
    /// Whether the element is a `TH` rather than a `TD`.
    pub header: bool,
    /// `/Scope` (Table 349), for a header cell that states one.
    pub scope: Option<TableScope>,
    /// `/Headers`: the identifiers of the cells that head this one.
    pub headers: Vec<Vec<u8>>,
    /// `/ID`, the cell's own identifier.
    pub id: Option<Vec<u8>>,
    /// The cell's text on this page, its runs in structure order.
    pub text: String,
    /// The characters the cell claims on this page, which spell
    /// [`StatedCell::text`]. A property list's `/ActualText` keeps the
    /// characters [`crate::Page::text`] stands it on, each on the glyph it
    /// replaces (ruling 14), and an element's is stood on the glyphs its
    /// replaced content draws by the same rule. Empty where some stated text
    /// in the cell replaces content that draws nothing that reads — a
    /// property list's or an element's (14.9.4) — since no characters could
    /// spell it, or where the cell draws nothing here.
    pub chars: Vec<TextChar>,
    /// Where in [`StatedCell::chars`] a further line of the page begins, as
    /// [`InferredCell::line_starts`] says it.
    pub line_starts: Vec<usize>,
    /// The quad enclosing what the cell's subtree draws on this page, its
    /// characters' and those of any content a stated text replaces; `None`
    /// when it draws nothing.
    pub quad: Option<Quad>,
}

/// What a table reader had to tolerate, or would not do (ruling 10).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TableWarning {
    /// A cell's `/RowSpan` or `/ColSpan` puts it over a slot another cell
    /// already holds, past the last row, or past the most columns a table of
    /// this many cells can have. The cell is reported where its row's free
    /// column put it, at the span it states.
    ///
    /// Remedy: mend the table's tags with `structure::repair`, or have the
    /// program that made the document tag it again.
    SpanInconsistent {
        /// The row the cell starts in.
        row: usize,
        /// The column it starts in.
        column: usize,
    },
    /// A row whose cells, with the row spans reaching into it, fill a
    /// different number of columns from the table's.
    ///
    /// Remedy: mend the table's tags with `structure::repair`, where the table
    /// is a tagged one. Otherwise look at the row.
    RaggedRows {
        /// The first such row.
        row: usize,
        /// How many columns it fills.
        width: usize,
        /// How many the table has.
        columns: usize,
    },
    /// A stated table's grid is far larger than its cells — more than
    /// [`MAX_TABLE_SLOTS`] slots, and more than 64 to a cell — so a format
    /// that has no spans writes each of its rows as the row's own cells alone,
    /// with no field for a slot a span covers or no cell holds.
    ///
    /// Remedy: write the table in a format that has spans, such as HTML.
    SparseGrid {
        /// How many rows.
        rows: usize,
        /// How many columns.
        columns: usize,
    },
    /// The page draws more than [`MAX_TABLE_RULES`] rules, so none were read.
    ///
    /// Remedy: raise `reading.max_table_rules`, of `OpenOptions::limits`, or
    /// read that part of the page by its words (`Page::word_boxes`).
    TooManyRules {
        /// How many it draws.
        drawn: usize,
    },
    /// The page fills more than [`MAX_TABLE_RULES`] rectangles too large to
    /// be rules, so none were read, and no table on it has
    /// [`HeaderEvidence::FillBeneath`] whatever its shading.
    ///
    /// Remedy: none is needed for the cells: only which row is the header is
    /// not told by its shading. `reading.max_table_rules`, of
    /// `OpenOptions::limits`, has more of them read.
    TooManyFills {
        /// How many it fills.
        drawn: usize,
    },
    /// Rules drawn under a clip that is not a rectangle, which were not read:
    /// whether any of one shows through is not a question a rectangle answers.
    ///
    /// Remedy: look at the table: a row or a column may be missing.
    ClipNotRectangular {
        /// How many.
        rules: usize,
    },
    /// Glyphs whose boxes straddle an interior rule of the table: each was
    /// put in the cell holding its centre.
    ///
    /// Remedy: look at the cells on both sides of the rule.
    TextCrossesRule {
        /// How many.
        chars: usize,
    },
    /// The table ends in the page's foot band, or in the lowest [`TABLE_FOOT`]
    /// of the page with nothing under it but what lies in that band, so it may
    /// continue on the next page, where it is a second table;
    /// [`crate::Document::tables`] joins the two.
    ///
    /// Remedy: read the tables of the whole document (`Document::tables`),
    /// which joins the two.
    MayContinue,
    /// A lattice inside this table's frame was not read: it lies in no one
    /// cell of it, across a border a rule draws in part, or in a shape of
    /// merged cells that is no rectangle; or it crosses another
    /// ([`TableWarning::LatticesCross`]), or has [`MAX_TABLE_DEPTH`] frames
    /// around it. Its characters are in the cells that hold their centres.
    ///
    /// Remedy: look at the cell that holds the inner table: its words stand in
    /// it one after another.
    NestedLattice,
    /// The ruling of a lattice merges grid cells into a shape that is not a
    /// rectangle where a rule is missing, so no span can be read from it; the
    /// grid cells are reported as they are. For a stated table: see
    /// [`TableWarning::SpanInconsistent`].
    ///
    /// Remedy: look at the cells there: one that is meant may be read as
    /// several.
    SpanNotRectangular {
        /// The first grid row of the shape.
        row: usize,
        /// Its first grid column.
        column: usize,
    },
    /// The table was inferred from aligned text, not from rules: nothing the
    /// page drew bounds its cells.
    ///
    /// Remedy: look at the table: its columns are told by where its words stand
    /// alone.
    NoRules,
    /// The page's structure tree states a table, so the stated one is the
    /// answer and nothing was inferred — or, with
    /// [`TableOptions::hide_structure`], the inference is a measurement.
    ///
    /// Remedy: none is needed: the table is the one that the document states.
    TreePresent,
    /// Lattices whose frames overlap with neither inside the other: their
    /// lines pass each other without meeting, which no table draws, and which
    /// of them owns the overlap is not a question the lines answer. None of
    /// them was read.
    ///
    /// Remedy: read that part of the page by its words (`Page::word_boxes`).
    LatticesCross {
        /// How many.
        lattices: usize,
    },
}

impl Page {
    /// The rules this page draws: the evidence an inferred table is built
    /// on, read on its own. See the module documentation.
    ///
    /// Why no table is found on a page, for whoever sees one there: nothing is
    /// drawn round it.
    ///
    /// ```
    /// # let mut builder = tinker_pdf::DocumentBuilder::new();
    /// # builder.add_base_font(b"F1", b"Helvetica");
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.text(b"F1", 12.0, 20.0, 170.0, "Water 31.20");
    /// #     page.text(b"F1", 12.0, 20.0, 150.0, "Waste 12.00");
    /// # });
    /// # let document = tinker_pdf::Document::open(builder.finish())?;
    /// use tinker_pdf::tables::TableOptions;
    ///
    /// let page = document.page(0).ok_or("a page")?;
    /// assert!(page.inferred_tables(&TableOptions::default()).tables.is_empty());
    /// assert!(page.table_rules().rules.is_empty() && page.stated_tables().is_empty());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn table_rules(&self) -> TableRules {
        rules_of(&Observed::read(self, false))
    }

    /// The page's tables from `source`, labelled by where they came from.
    ///
    /// [`TableSource::Inferred`] on a page whose structure tree states a table
    /// answers with the stated ones: a guess is never preferred to a
    /// statement.
    ///
    /// Each table of a page as Markdown, however it is known:
    ///
    /// ```
    /// # /// A table of two columns, each cell 20 high and with a rule round it, from `top` down.
    /// # fn ruled(top: f64, rows: &[[&str; 2]]) -> String {
    /// #     let mut drawn = "0.5 w ".to_owned();
    /// #     for (at, row) in rows.iter().enumerate() {
    /// #         let foot = top - 20.0 * (at + 1) as f64;
    /// #         for (x, words) in [20, 140].into_iter().zip(row) {
    /// #             drawn += &format!("{x} {foot} 120 20 re S BT /F1 10 Tf ");
    /// #             drawn += &format!("{} {} Td ({words}) Tj ET ", x + 6, foot + 6.0);
    /// #         }
    /// #     }
    /// #     drawn
    /// # }
    /// # let mut builder = tinker_pdf::DocumentBuilder::new();
    /// # builder.add_base_font(b"F1", b"Helvetica");
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.raw(
    /// #         ruled(180.0, &[["Item", "Rate"], ["Water", "31.20"], ["Waste", "12.00"]])
    /// #             .as_bytes(),
    /// #     );
    /// # });
    /// # let document = tinker_pdf::Document::open(builder.finish())?;
    /// use tinker_pdf::tables::{PageTables, TableFormat, TableSource};
    ///
    /// let page = document.page(0).ok_or("a page")?;
    /// let format = TableFormat::Markdown;
    /// let written: Vec<String> = match page.tables(TableSource::Inferred) {
    ///     PageTables::Stated(tables) => tables.iter().map(|one| one.serialize(format)).collect(),
    ///     PageTables::Inferred(found) => {
    ///         found.tables.iter().map(|one| one.serialize(format)).collect()
    ///     }
    /// };
    /// assert_eq!(written.len(), 1);
    /// assert!(written[0].starts_with("| Item | Rate |\n"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn tables(&self, source: TableSource) -> PageTables {
        let stated = self.stated_tables();
        match source {
            TableSource::Stated => PageTables::Stated(stated),
            TableSource::Inferred if !stated.is_empty() => PageTables::Stated(stated),
            // Read once: the page states none, which is what the inference
            // would ask the tree again to learn.
            TableSource::Inferred => {
                PageTables::Inferred(self.inferred_tables_beside(&TableOptions::default(), false))
            }
        }
    }

    /// Tables inferred from what this page draws, labelled as such.
    ///
    /// Opt-in and never the default; see the module documentation. On a page
    /// whose structure tree states a table it infers nothing and says so
    /// ([`TableWarning::TreePresent`]) unless
    /// [`TableOptions::hide_structure`] is set.
    #[must_use]
    pub fn inferred_tables(&self, options: &TableOptions) -> InferredTables {
        self.inferred_tables_beside(options, !self.stated_tables().is_empty())
    }

    /// [`Page::inferred_tables`], told whether the tree states a table here.
    fn inferred_tables_beside(&self, options: &TableOptions, stated: bool) -> InferredTables {
        if stated && !options.hide_structure {
            return InferredTables {
                warnings: vec![TableWarning::TreePresent],
                ..InferredTables::default()
            };
        }
        let observed = Observed::read(self, options.hide_structure);
        infer_tables(&observed, self.crop_box(), stated).tables
    }

    /// The tables this page's structure tree states, in tree order: every
    /// `Table` element with a cell that claims text on this page, or whose
    /// `/Pg` is this page.
    ///
    /// Empty for an untagged document. A reader of what the producer said;
    /// nothing here is inferred.
    #[must_use]
    pub fn stated_tables(&self) -> Vec<StatedTable> {
        let Some(tree) = structure::bind(&self.doc) else {
            return Vec::new();
        };
        let (index, tables) = (self.inner.index, StatedIndex::of(tree));
        if !tables.names(index) {
            return Vec::new();
        }
        let text = self.text();
        let here = tables.read(index, &text);
        if here.is_empty() {
            return Vec::new();
        }
        let lines = Lines::of(&text);
        here.into_iter()
            .map(|(table, runs)| {
                let mut grid = tables.grid(table);
                grid.write(runs, &lines);
                grid
            })
            .collect()
    }
}

/// The rules of an observed page, with the warnings reading them earned.
pub(crate) fn rules_of(observed: &Observed) -> TableRules {
    let mut warnings = Vec::new();
    if observed.rules_drawn > observed.held.max_table_rules {
        warnings.push(TableWarning::TooManyRules {
            drawn: observed.rules_drawn,
        });
    }
    if observed.fills_drawn > observed.held.max_table_rules {
        warnings.push(TableWarning::TooManyFills {
            drawn: observed.fills_drawn,
        });
    }
    if observed.rules_unclipped > 0 {
        warnings.push(TableWarning::ClipNotRectangular {
            rules: observed.rules_unclipped,
        });
    }
    TableRules {
        rules: observed.rules.clone(),
        warnings,
    }
}

/// The tables a structure tree states, found in one walk of it: each one's
/// rows and cells, and which of them name which page.
///
/// A table's rows are `TR` elements found through any grouping element, and a
/// row's cells `TH` and `TD` elements found through anything but another row. A
/// `Table` inside a cell is a table of its own.
pub(crate) struct StatedIndex {
    tree: StructureTree,
    /// Each element of the tree, in the order the walk met it: its parent, by
    /// its place here, and its own place among its parent's kids.
    elements: Vec<(u32, u32)>,
    /// The tables, in the tree's order.
    tables: Vec<StatedAt>,
    /// The tables whose subtree names each page.
    on: BTreeMap<u32, BTreeSet<usize>>,
}

/// One table of a [`StatedIndex`].
struct StatedAt {
    /// The `Table` element.
    element: u32,
    /// How many `TR` rows it has.
    rows: usize,
    /// Its cells in the tree's order, each with its row.
    cells: Vec<(usize, u32)>,
    /// The cells whose subtree names each page, by their places in
    /// [`StatedAt::cells`].
    on: BTreeMap<u32, BTreeSet<usize>>,
}

/// What of a table the walk of a tree is in: nothing a row could be of, the
/// table of that place, or its row of that number.
#[derive(Clone, Copy)]
enum Within {
    Nothing,
    Table(usize),
    Row(usize, usize),
}

/// The walk [`StatedIndex::of`] makes.
struct StatedWalk {
    /// The page a content reference that names none is on
    /// ([`StructureTree::unpaged`]).
    unpaged: Option<u32>,
    elements: Vec<(u32, u32)>,
    tables: Vec<StatedAt>,
    on: BTreeMap<u32, BTreeSet<usize>>,
}

impl StatedWalk {
    /// Walks `kids`, whose parent is `parent`, and gives the pages their
    /// subtrees name. As deep as the tree, which is read to a bounded depth.
    fn kids(&mut self, kids: &[StructKid], parent: u32, within: Within) -> BTreeSet<u32> {
        let mut pages = BTreeSet::new();
        for (at, kid) in kids.iter().enumerate() {
            let element = match kid {
                StructKid::Content { page, .. } => {
                    pages.extend(page.or(self.unpaged));
                    continue;
                }
                StructKid::Object(_) => continue,
                StructKid::Element(element) => element,
            };
            let place = |at: usize| u32::try_from(at).unwrap_or(u32::MAX);
            let id = place(self.elements.len());
            self.elements.push((parent, place(at)));
            let mut table = None;
            let mut cell = None;
            let inside = match (element.standard_type.as_str(), within) {
                ("Table", _) => {
                    let of = self.tables.len();
                    self.tables.push(StatedAt {
                        element: id,
                        rows: 0,
                        cells: Vec::new(),
                        on: BTreeMap::new(),
                    });
                    table = Some(of);
                    Within::Table(of)
                }
                ("TR", Within::Table(of)) => {
                    let row = self.tables.get_mut(of).map_or(0, |table| {
                        table.rows += 1;
                        table.rows - 1
                    });
                    Within::Row(of, row)
                }
                ("TH" | "TD", Within::Row(of, row)) => {
                    if let Some(table) = self.tables.get_mut(of) {
                        cell = Some((of, table.cells.len()));
                        table.cells.push((row, id));
                    }
                    Within::Nothing
                }
                ("TR" | "TH" | "TD", _) => Within::Nothing,
                _ => within,
            };
            let mut named = self.kids(&element.kids, id, inside);
            named.extend(element.page);
            for page in &named {
                if let Some((of, cell)) = cell {
                    if let Some(table) = self.tables.get_mut(of) {
                        table.on.entry(*page).or_default().insert(cell);
                    }
                }
                if let Some(table) = table {
                    self.on.entry(*page).or_default().insert(table);
                }
            }
            // The fewer into the more, so a chain of elements moves one set up
            // it.
            if named.len() > pages.len() {
                std::mem::swap(&mut named, &mut pages);
            }
            pages.extend(named);
        }
        pages
    }
}

/// One table of a [`StatedIndex`] for a reader that walks the tree itself: its
/// grid, its cells placed and none of their text read.
pub(crate) struct StatedGrid {
    pub(crate) grid: StatedTable,
    /// Each cell's place among the grid's, by its element's place in the order
    /// a walk of the tree meets the elements in, from 0.
    pub(crate) cells: BTreeMap<u32, usize>,
    /// The cells whose subtree names each page.
    on: BTreeMap<u32, BTreeSet<usize>>,
}

impl StatedGrid {
    /// The rows of the table that `pages` hold a part of: every row, where no
    /// other page has any, and those from the first to the last with a cell on
    /// them where one has. None where no cell names one of them.
    pub(crate) fn rows_on(&self, pages: &std::ops::Range<u32>) -> std::ops::Range<usize> {
        let mut rows = 0..0usize;
        let here = self.on.iter().filter(|(page, _)| pages.contains(page));
        for cell in here.flat_map(|(_, cells)| cells) {
            let Some(row) = self.grid.cells.get(*cell).map(|cell| cell.row) else {
                continue;
            };
            rows = if rows.is_empty() {
                row..row + 1
            } else {
                rows.start.min(row)..rows.end.max(row + 1)
            };
        }
        if !rows.is_empty() && self.on.keys().all(|page| pages.contains(page)) {
            rows = 0..self.grid.rows;
        }
        rows
    }

    /// The first of `pages` a cell names.
    pub(crate) fn first_page_in(&self, pages: &std::ops::Range<u32>) -> Option<u32> {
        self.on.keys().copied().find(|page| pages.contains(page))
    }
}

impl StatedIndex {
    pub(crate) fn of(tree: StructureTree) -> StatedIndex {
        let mut walk = StatedWalk {
            unpaged: tree.unpaged(),
            elements: Vec::new(),
            tables: Vec::new(),
            on: BTreeMap::new(),
        };
        // No element is at the last place there is: the root's kids have no
        // parent here.
        walk.kids(&tree.kids, u32::MAX, Within::Nothing);
        StatedIndex {
            tree,
            elements: walk.elements,
            tables: walk.tables,
            on: walk.on,
        }
    }

    /// The tree whose tables these are.
    pub(crate) fn tree(&self) -> &StructureTree {
        &self.tree
    }

    /// The grid of the tree's `table`th table, in the order a walk of the tree
    /// meets them.
    pub(crate) fn stated_grid(&self, table: usize) -> Option<StatedGrid> {
        let at = self.tables.get(table)?;
        let cells = at.cells.iter().map(|(_, element)| *element).zip(0..);
        Some(StatedGrid {
            grid: self.grid(table),
            cells: crate::sort::map(cells),
            on: at.on.clone(),
        })
    }

    /// Whether some table names page `index`, so that it may hold one.
    fn names(&self, index: u32) -> bool {
        self.on.contains_key(&index)
    }

    /// Whether `table` names page `index`.
    fn table_names(&self, table: usize, index: u32) -> bool {
        self.on
            .get(&index)
            .is_some_and(|tables| tables.contains(&table))
    }

    /// The element the walk met `at`th: up to the root by its parents, and
    /// down again.
    fn element(&self, at: u32) -> Option<&StructElement> {
        let mut path = Vec::new();
        let mut up = at;
        while let Some(&(parent, kid)) = self.elements.get(up as usize) {
            path.push(kid);
            up = parent;
        }
        let mut kids = &self.tree.kids;
        let mut found = None;
        while let Some(kid) = path.pop() {
            let StructKid::Element(element) = kids.get(kid as usize)? else {
                return None;
            };
            kids = &element.kids;
            found = Some(&**element);
        }
        found
    }

    /// The tables on page `index`, whose text is `text`, each with what its
    /// cells claim there: those with a cell that claims text, and those whose
    /// `/Pg` is the page. In the tree's order.
    fn read(&self, index: u32, text: &TextPage) -> Vec<(usize, Vec<CellRuns>)> {
        let named = self.on.get(&index).into_iter().flatten().copied();
        let mut found: Vec<(usize, Vec<CellRuns>)> = named.map(|at| (at, Vec::new())).collect();
        // Every table's cells joined in one call, so the page's characters
        // are grouped by sequence once for the page and not once a table:
        // a call a table was the page's characters times its tables.
        let mut asked: Vec<(usize, usize, &StructElement)> = Vec::new();
        for (place, (table, _)) in found.iter().enumerate() {
            let Some(table) = self.tables.get(*table) else {
                continue;
            };
            for cell in table.on.get(&index).into_iter().flatten() {
                let at = table.cells.get(*cell).map(|(_, element)| *element);
                if let Some(element) = at.and_then(|at| self.element(at)) {
                    asked.push((place, *cell, element));
                }
            }
        }
        let elements: Vec<&StructElement> = asked.iter().map(|(_, _, element)| *element).collect();
        let runs = self.tree.element_runs(&elements, index, text);
        for ((place, cell, _), runs) in asked.into_iter().zip(runs) {
            if let Some((_, cells)) = found.get_mut(place) {
                cells.push(CellRuns { cell, runs });
            }
        }
        found.retain(|(table, cells)| {
            let element = self.tables.get(*table).map(|table| table.element);
            element.and_then(|at| self.element(at)).and_then(|e| e.page) == Some(index)
                || cells
                    .iter()
                    .flat_map(|cell| &cell.runs)
                    .any(|run| !run.node.text.is_empty())
        });
        found
    }

    /// `table`'s grid, its cells placed and none of their text read.
    fn grid(&self, table: usize) -> StatedTable {
        let Some((at, table)) = self
            .tables
            .get(table)
            .and_then(|at| Some((at, self.element(at.element)?)))
        else {
            return placed(None, 0, &[]);
        };
        let cells: Vec<(usize, &StructElement)> = at
            .cells
            .iter()
            .filter_map(|(row, element)| Some((*row, self.element(*element)?)))
            .collect();
        placed(Some(table), at.rows, &cells)
    }
}

/// What one cell of a stated table claims on a page.
struct CellRuns {
    /// Its place among the table's cells.
    cell: usize,
    runs: Vec<ElementRun>,
}

/// Which of a page's lines each of its characters is on, by the sequence that
/// claims the character and where it stands: what a cell read through the
/// structure tree has of it.
struct Lines(BTreeMap<(u64, u32, u64, u64), usize>);

impl Lines {
    fn of(page: &TextPage) -> Lines {
        let lines = page.blocks().iter().flat_map(|block| &block.lines);
        Lines(crate::sort::map(lines.enumerate().flat_map(
            |(at, line)| {
                line.chars
                    .iter()
                    .filter_map(move |c| Some((Lines::key(c)?, at)))
            },
        )))
    }

    /// `c`'s place among the sequences, for one some sequence claims.
    fn key(c: &TextChar) -> Option<(u64, u32, u64, u64)> {
        let (x, y) = c.origin;
        Some((c.stream, c.mcid?, x.to_bits(), y.to_bits()))
    }

    /// Where in `chars` a further line of the page begins: where the page's
    /// line changes, and beside a character on none of them, one a stated text
    /// stands on its span's box, where the baseline does.
    fn starts(&self, chars: &[TextChar]) -> Vec<usize> {
        let line = |c: &TextChar| Lines::key(c).and_then(|key| self.0.get(&key).copied());
        let mut out = Vec::new();
        let mut last: Option<(Option<usize>, &TextChar)> = None;
        for (at, c) in chars.iter().enumerate() {
            let on = line(c);
            if let Some((before, previous)) = last {
                let further = match (before, on) {
                    (Some(a), Some(b)) => a != b,
                    _ => !export::on_one_baseline(previous, c),
                };
                if further {
                    out.push(at);
                }
            }
            last = Some((on, c));
        }
        out
    }
}

/// `table`'s grid: its cells, each with its row, placed, and none of their
/// text.
fn placed(
    table: Option<&StructElement>,
    rows: usize,
    elements: &[(usize, &StructElement)],
) -> StatedTable {
    // A table of `n` cells has at most `n` columns that any cell starts in.
    let limit = elements.len().max(1);
    let mut grid = Occupancy::new(limit);
    let mut warnings = Vec::new();
    let mut cells = Vec::with_capacity(elements.len());
    let mut widths = vec![0i64; rows + 1];
    let mut cursor = 0usize;
    let mut last = 0usize;
    for (row, element) in elements {
        let row = *row;
        if row != last {
            (cursor, last) = (0, row);
        }
        let attributes = element.table.as_ref();
        let span = |value: Option<u32>| value.map_or(1, |v| (v as usize).max(1));
        let mut row_span = span(attributes.and_then(|a| a.row_span));
        let mut col_span = span(attributes.and_then(|a| a.col_span));
        let column = grid.first_free(cursor, row).unwrap_or(limit);
        let mut fits = true;
        // Each span against what is left of the table, never added to
        // where it starts first: a `/RowSpan` of four billion in the
        // second row overflows a 32-bit `usize`.
        let rows_left = rows.saturating_sub(row);
        if row_span > rows_left {
            row_span = rows_left;
            fits = false;
        }
        if column >= limit || col_span > limit - column {
            col_span = limit.saturating_sub(column).max(1);
            fits = false;
        }
        if column < limit {
            if grid.max(column, column + col_span) > row {
                fits = false;
            }
            grid.assign(column, column + col_span, row + row_span);
        }
        if !fits {
            warnings.push(TableWarning::SpanInconsistent { row, column });
        }
        // How many columns each row fills, as a difference array over
        // the rows, so a span costs two entries whatever its height.
        let filled = i64::try_from(col_span).unwrap_or(i64::MAX);
        if let Some(start) = widths.get_mut(row) {
            *start = start.saturating_add(filled);
        }
        if let Some(end) = widths.get_mut(row + row_span) {
            *end = end.saturating_sub(filled);
        }
        cursor = column.saturating_add(col_span);
        cells.push(StatedCell {
            row,
            column,
            row_span: span(attributes.and_then(|a| a.row_span)),
            col_span: span(attributes.and_then(|a| a.col_span)),
            header: element.standard_type == "TH",
            scope: attributes.and_then(|a| a.scope),
            headers: attributes.map(|a| a.headers.clone()).unwrap_or_default(),
            id: element.id.clone(),
            text: String::new(),
            chars: Vec::new(),
            line_starts: Vec::new(),
            quad: None,
        });
    }
    let columns = cells
        .iter()
        .map(|c| c.column.saturating_add(c.col_span).min(limit))
        .max()
        .unwrap_or(0);
    let mut width = 0i64;
    for (row, delta) in widths.iter().take(rows).enumerate() {
        width = width.saturating_add(*delta);
        let filled = usize::try_from(width).unwrap_or(0);
        if filled != columns {
            warnings.push(TableWarning::RaggedRows {
                row,
                width: filled,
                columns,
            });
            break;
        }
    }
    if sparse_grid(rows, columns, cells.len()) {
        warnings.push(TableWarning::SparseGrid { rows, columns });
    }
    StatedTable {
        element: table.and_then(|table| table.reference),
        rows,
        columns,
        quad: None,
        cells,
        summary: table
            .and_then(|table| table.table.as_ref())
            .and_then(|a| a.summary.clone()),
        warnings,
    }
}

impl StatedTable {
    /// Puts what its cells claim on one page into them, after what they hold
    /// of the pages before it, and gives the rows of the cells that claim
    /// text there and the quad enclosing all they draw there.
    ///
    /// A cell keeps the quad of the first page it draws on, and the table the
    /// first of its own.
    fn write(
        &mut self,
        runs: Vec<CellRuns>,
        lines: &Lines,
    ) -> (std::ops::Range<usize>, Option<Quad>) {
        let mut rows = 0..0usize;
        let mut drawn_in_table: Vec<TextChar> = Vec::new();
        for CellRuns { cell, runs } in runs {
            let Some(cell) = self.cells.get_mut(cell) else {
                continue;
            };
            let text: String = runs.iter().map(|run| run.node.text.as_str()).collect();
            let (chars, drawn) = cell_chars(&runs);
            if cell.quad.is_none() {
                cell.quad = enclosing(drawn.iter());
            }
            drawn_in_table.extend(drawn);
            if text.is_empty() {
                continue;
            }
            rows = if rows.is_empty() {
                cell.row..cell.row + 1
            } else {
                rows.start.min(cell.row)..rows.end.max(cell.row + 1)
            };
            // Characters that spell the text of one page and not of another
            // spell the cell's no more.
            let spelled = cell.text.is_empty() || !cell.chars.is_empty();
            cell.text.push_str(&text);
            if spelled && !chars.is_empty() {
                let from = cell.chars.len();
                cell.line_starts.extend((from > 0).then_some(from));
                let starts = lines.starts(&chars);
                cell.line_starts.extend(starts.iter().map(|at| from + at));
                cell.chars.extend(chars);
            } else {
                cell.chars.clear();
                cell.line_starts.clear();
            }
        }
        let quad = enclosing(drawn_in_table.iter());
        if self.quad.is_none() {
            self.quad = quad;
        }
        (rows, quad)
    }
}

/// A cell's characters, and every character its subtree draws on the page,
/// from its runs.
///
/// A run an element's `/ActualText` states has no characters of its own;
/// its text is stood on the characters the replaced content draws, each on
/// the glyph whose text it continues with and the rest on their box, as
/// `Page::text` stands a property list's (ruling 14). A cell any of whose
/// stated text replaces content that draws nothing that reads keeps no
/// characters, since none could spell its text; what its subtree draws
/// still bounds its quad.
fn cell_chars(runs: &[ElementRun]) -> (Vec<TextChar>, Vec<TextChar>) {
    let mut chars = Vec::new();
    let mut drawn = Vec::new();
    let mut spelled = true;
    for run in runs {
        let node = &run.node;
        let stated = node.source == TextSource::ActualText && node.chars.is_empty();
        if !stated || node.text.is_empty() {
            chars.extend(node.chars.iter().cloned());
            drawn.extend(node.chars.iter().cloned());
            continue;
        }
        drawn.extend(run.replaced.iter().cloned());
        let glyphs: Vec<&TextChar> = run.replaced.iter().filter(|c| !c.text.is_empty()).collect();
        if glyphs.is_empty() {
            spelled = false;
            continue;
        }
        chars.extend(crate::text_order::stated_chars(&node.text, &glyphs, None));
    }
    if !spelled {
        chars.clear();
    }
    (chars, drawn)
}

/// The axis-aligned quad enclosing `chars`, or `None` for none with a finite
/// quad.
pub(crate) fn enclosing<'a>(chars: impl Iterator<Item = &'a TextChar>) -> Option<Quad> {
    let mut out: Option<(f64, f64, f64, f64)> = None;
    for c in chars {
        if !c.quad.is_finite() {
            continue;
        }
        let (x0, y0, x1, y1) = c.quad.bounds();
        out = Some(match out {
            None => (x0, y0, x1, y1),
            Some((a, b, cc, d)) => (a.min(x0), b.min(y0), cc.max(x1), d.max(y1)),
        });
    }
    out.map(|(x0, y0, x1, y1)| Quad {
        ul: (x0, y1),
        ur: (x1, y1),
        ll: (x0, y0),
        lr: (x1, y0),
    })
}

// ---------------------------------------------------------------------------
// Inferred tables: the lattice
// ---------------------------------------------------------------------------

/// A page's inferred tables, with what joining one to the next page's reads
/// beside them.
#[derive(Default)]
pub(crate) struct Inference {
    pub(crate) tables: InferredTables,
    /// The lines each table stands on, table for table.
    shapes: Vec<Shape>,
    /// The page's median text size.
    em: f64,
}

impl Inference {
    /// Forgets the tables, and keeps what the page says beside them.
    pub(crate) fn clear(&mut self) {
        self.tables.tables.clear();
        self.shapes.clear();
    }
}

/// The lines a table's grid stands on.
#[derive(Clone, Debug, Default)]
struct Shape {
    /// Its columns' edges, left to right: the lines of a ruled table, and where
    /// the columns of an aligned one start.
    edges: Vec<f64>,
    /// The lines of a ruled table's rows, top first; none for an aligned one.
    rows: Vec<f64>,
}

/// Infers the tables of an observed page, whose crop box is `frame`: ruled,
/// then aligned where no ruled table stands, each saying whether it may
/// continue overleaf. `stated` says that the page's structure tree states a
/// table, which the inference is read beside.
fn infer_tables(observed: &Observed, frame: (f64, f64, f64, f64), stated: bool) -> Inference {
    let mut read = tables_of(observed, true);
    if stated {
        read.tables.warnings.insert(0, TableWarning::TreePresent);
    }
    let foot = foot_of(frame, crate::reading_order::MARGIN_BAND);
    let low = foot_of(frame, TABLE_FOOT);
    let bounds: Vec<(f64, f64, f64, f64)> = read
        .tables
        .tables
        .iter()
        .map(|table| table.bounds.bounds())
        .collect();
    // Asked of a page some table of which ends low, and of no other.
    if bounds.iter().all(|table| table.1 > low) {
        return read;
    }
    let lines = observed.text.lines();
    let marks: Vec<(f64, f64, f64, f64)> = lines
        .into_iter()
        .filter(|line| !line.text.trim().is_empty() && line.quad.is_finite())
        .map(|line| line.quad.bounds())
        .chain(observed.images.iter().copied())
        .filter(|mark| mark.3 > foot)
        .collect();
    let under = highest_under(&bounds, &marks);
    let tables = read.tables.tables.iter_mut();
    for ((table, bounds), under) in tables.zip(&bounds).zip(under) {
        if bounds.1 <= foot || (bounds.1 <= low && under.is_none()) {
            table.warnings.push(TableWarning::MayContinue);
        }
    }
    read
}

/// The ruled tables of an observed page alone — what the reading-order
/// inference hands off (`crate::reading_order`).
pub(crate) fn ruled(observed: &Observed) -> Inference {
    tables_of(observed, false)
}

/// Every table an observed page draws, ruled or of aligned text — what tells the text
/// of a cell from that beside it (`crate::reading_order::glyph_blocks`).
pub(crate) fn drawn_tables(observed: &Observed) -> Vec<InferredTable> {
    tables_of(observed, true).tables.tables
}

fn tables_of(observed: &Observed, aligned: bool) -> Inference {
    let read = rules_of(observed);
    let mut warnings = read.warnings.clone();
    let page = &observed.text;
    let flat: Vec<&TextChar> = page
        .blocks()
        .iter()
        .flat_map(|b| b.lines.iter())
        .flat_map(|l| l.chars.iter())
        .collect();
    let em = median_size(&flat).unwrap_or(10.0);
    // Which of the text device's lines each character is on, by its place
    // among the page's lines, with that line's top and whether it reads
    // right to left.
    let line_of: Vec<LineOf> = page
        .blocks()
        .iter()
        .flat_map(|b| b.lines.iter())
        .enumerate()
        .flat_map(|(at, line)| {
            let top = line.quad.bounds().3;
            let rtl = line.rtl;
            line.chars.iter().map(move |_| LineOf { at, top, rtl })
        })
        .collect();
    let lines = lattice_lines(&without_text_lines(&read.rules, page, em), em);
    let centres = Centres::of(&flat);
    let lattices = Lattices::of(
        components(&lines, em),
        Inked {
            flat: &flat,
            line_of: &line_of,
            centres: &centres,
            fills: &observed.fills,
        },
        observed.held.max_table_depth,
    );
    if lattices.crossing > 0 {
        warnings.push(TableWarning::LatticesCross {
            lattices: lattices.crossing,
        });
    }
    let (mut tables, too_deep) = lattices.tables();
    if too_deep {
        warnings.push(TableWarning::NestedLattice);
    }
    // Aligned text where no ruled table stands: the characters whose centres
    // a ruled table's frame holds are found frame by frame through the same
    // sorted centres, not by asking every character about every frame.
    if aligned {
        let mut ruled = vec![false; flat.len()];
        for (table, _) in &tables {
            for at in centres.held(table.bounds.bounds()) {
                if let Some(flag) = ruled.get_mut(at) {
                    *flag = true;
                }
            }
        }
        tables.extend(infer_aligned(
            fragments(page, &flat, em, &ruled),
            &flat,
            &line_of,
            em,
        ));
    }
    // Top to bottom, then left to right, as a page is read.
    crate::sort::by(&mut tables, |(a, _), (b, _)| {
        let (ab, bb) = (a.bounds.bounds(), b.bounds.bounds());
        bb.3.total_cmp(&ab.3).then(ab.0.total_cmp(&bb.0))
    });
    let (tables, shapes) = tables.into_iter().unzip();
    Inference {
        tables: InferredTables {
            tables,
            rules: read.rules,
            warnings,
        },
        shapes,
        em,
    }
}

/// What the page draws, as a lattice is read against it.
#[derive(Clone, Copy)]
struct Inked<'a> {
    /// The page's characters in stream order, the line each is on, and their
    /// centres.
    flat: &'a [&'a TextChar],
    line_of: &'a [LineOf],
    centres: &'a Centres,
    fills: &'a [Fill],
}

/// A page's lattices, and which of them lies inside which.
///
/// Two lattices are two components: no line of one meets a line of the other.
/// So where their frames overlap, either one lies in the other, or their lines
/// pass each other without meeting, which is hatching and no table. Every pair
/// is one comparison of two rectangles: at the rule cap, a few million.
struct Lattices<'a> {
    lattices: Vec<Lattice>,
    frames: Vec<(f64, f64, f64, f64)>,
    /// The lattices each is the smallest frame around.
    inside: Vec<Vec<usize>>,
    /// How many frames are around each.
    depth: Vec<usize>,
    /// Which are not read: those that cross another, and what lies in them.
    crossed: Vec<bool>,
    /// How many cross another.
    crossing: usize,
    page: Inked<'a>,
    /// How many frames within one another are read, [`MAX_TABLE_DEPTH`] where
    /// nobody set another number.
    deepest: usize,
}

impl<'a> Lattices<'a> {
    fn of(lattices: Vec<Lattice>, page: Inked<'a>, deepest: usize) -> Lattices<'a> {
        let frames: Vec<(f64, f64, f64, f64)> = lattices.iter().map(Lattice::bounds).collect();
        let mut depth = vec![0usize; frames.len()];
        // The smallest frame around each so far.
        let mut around: Vec<Option<usize>> = vec![None; frames.len()];
        let mut crossed = vec![false; frames.len()];
        for (a, fa) in frames.iter().enumerate() {
            for (b, fb) in frames.iter().enumerate().skip(a + 1) {
                let (inner, outer, frame) = if !overlaps(*fa, *fb) {
                    continue;
                } else if contains(*fa, *fb) {
                    (b, a, *fa)
                } else if contains(*fb, *fa) {
                    (a, b, *fb)
                } else {
                    for at in [a, b] {
                        if let Some(flag) = crossed.get_mut(at) {
                            *flag = true;
                        }
                    }
                    continue;
                };
                if let Some(depth) = depth.get_mut(inner) {
                    *depth += 1;
                }
                if let Some(slot) = around.get_mut(inner) {
                    let smallest = slot.and_then(|at| frames.get(at));
                    if smallest.is_none_or(|smallest| contains(*smallest, frame)) {
                        *slot = Some(outer);
                    }
                }
            }
        }
        let crossing = crossed.iter().filter(|crossed| **crossed).count();
        // From the outermost in, so what lies in one that crosses is known by
        // the frame next around it.
        let mut order: Vec<usize> = (0..frames.len()).collect();
        crate::sort::by_key(&mut order, |at| depth.get(*at).copied());
        let mut inside = vec![Vec::new(); frames.len()];
        for at in order {
            let Some(outer) = around.get(at).copied().flatten() else {
                continue;
            };
            if let Some(inside) = inside.get_mut(outer) {
                inside.push(at);
            }
            if crossed.get(outer) == Some(&true) {
                if let Some(flag) = crossed.get_mut(at) {
                    *flag = true;
                }
            }
        }
        Lattices {
            lattices,
            frames,
            inside,
            depth,
            crossed,
            crossing,
            page,
            deepest,
        }
    }

    /// The tables of the page, and whether a lattice in none of them lies too
    /// deep to be read ([`MAX_TABLE_DEPTH`]).
    fn tables(&self) -> (Vec<(InferredTable, Shape)>, bool) {
        let mut tables = Vec::new();
        let mut too_deep = false;
        let outermost = (0..self.lattices.len()).filter(|at| self.depth.get(*at) == Some(&0));
        let mut pending: Vec<usize> = outermost.collect();
        while let Some(at) = pending.pop() {
            if self.crossed.get(at) != Some(&false) {
                continue;
            }
            if !self.reads(at) {
                too_deep = true;
                continue;
            }
            let shape = self.lattices.get(at).map(Lattice::shape);
            match self.table(at).zip(shape) {
                Some(table) => tables.push(table),
                None => pending.extend(self.inside.get(at).into_iter().flatten()),
            }
        }
        (tables, too_deep)
    }

    /// Whether lattice `at` is one that is read: none that crosses another, or
    /// lies in one that does, and none too deep.
    fn reads(&self, at: usize) -> bool {
        self.crossed.get(at) == Some(&false)
            && self
                .depth
                .get(at)
                .is_some_and(|depth| *depth < self.deepest)
    }

    /// The table lattice `at` rules, with the tables inside its cells; `None`
    /// for one that is none ([`Lattice::grid`]). Each is read inside the one
    /// around it, no deeper than [`MAX_TABLE_DEPTH`].
    fn table(&self, at: usize) -> Option<InferredTable> {
        let lattice = self.lattices.get(at)?;
        let mut grid = lattice.grid(&self.page.centres.within(lattice.bounds()), self.page.flat)?;
        let mut pending: Vec<usize> = self.inside.get(at)?.clone();
        while let Some(inner) = pending.pop() {
            let frame = self.frames.get(inner).filter(|_| self.reads(inner));
            let Some(cell) = frame.and_then(|frame| grid.around(lattice, *frame)) else {
                if !grid.warnings.contains(&TableWarning::NestedLattice) {
                    grid.warnings.push(TableWarning::NestedLattice);
                }
                continue;
            };
            match self.table(inner) {
                Some(table) => cell.tables.push(table),
                None => pending.extend(self.inside.get(inner).into_iter().flatten()),
            }
        }
        Some(grid.table(lattice, &self.page))
    }
}

/// Whether two `(x0, y0, x1, y1)` rectangles share any interior.
fn overlaps(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

/// Whether rectangle `outer` holds rectangle `inner`.
fn contains(outer: (f64, f64, f64, f64), inner: (f64, f64, f64, f64)) -> bool {
    inner.0 >= outer.0 && inner.2 <= outer.2 && inner.1 >= outer.1 && inner.3 <= outer.3
}

/// The page's characters by the centres of their boxes, along each axis, so a
/// lattice reads only the characters within its frame: of the two runs a
/// binary search finds — those within its columns' span, and those within
/// its rows' — the shorter. The frames read overlap only one inside another, to
/// [`MAX_TABLE_DEPTH`], so a page of a thousand small tables is not a thousand
/// walks over every character.
pub(crate) struct Centres {
    by_x: Vec<(f64, usize)>,
    by_y: Vec<(f64, usize)>,
    /// Each character's centre by its stream position, not a number where
    /// its quad is not finite, so that no frame holds it.
    centre_x: Vec<f64>,
    centre_y: Vec<f64>,
}

impl Centres {
    fn of(flat: &[&TextChar]) -> Centres {
        Centres::at(
            flat.iter()
                .map(|c| {
                    c.quad.is_finite().then(|| {
                        let (x0, y0, x1, y1) = c.quad.bounds();
                        ((x0 + x1) / 2.0, (y0 + y1) / 2.0)
                    })
                })
                .collect(),
        )
    }

    /// From each character's centre, by stream position, `None` where its
    /// quad is not finite.
    pub(crate) fn at(centres: Vec<Option<(f64, f64)>>) -> Centres {
        let mut by_x = Vec::with_capacity(centres.len());
        let mut by_y = Vec::with_capacity(centres.len());
        let mut centre_x = vec![f64::NAN; centres.len()];
        let mut centre_y = vec![f64::NAN; centres.len()];
        for (at, centre) in centres.into_iter().enumerate() {
            let Some((x, y)) = centre else {
                continue;
            };
            by_x.push((x, at));
            by_y.push((y, at));
            if let (Some(cx), Some(cy)) = (centre_x.get_mut(at), centre_y.get_mut(at)) {
                *cx = x;
                *cy = y;
            }
        }
        crate::sort::by(&mut by_x, |a, b| a.0.total_cmp(&b.0));
        crate::sort::by(&mut by_y, |a, b| a.0.total_cmp(&b.0));
        Centres {
            by_x,
            by_y,
            centre_x,
            centre_y,
        }
    }

    /// The characters whose centres lie strictly inside `(x0, y0, x1, y1)`
    /// along one axis — the axis whose run is shorter; [`Lattice::slot`]
    /// decides the other.
    fn within(&self, (x0, y0, x1, y1): (f64, f64, f64, f64)) -> Vec<usize> {
        let run = |axis: &[(f64, usize)], lo: f64, hi: f64| -> std::ops::Range<usize> {
            let from = axis.partition_point(|(c, _)| *c <= lo);
            from..axis.partition_point(|(c, _)| *c < hi).max(from)
        };
        let (across, down) = (run(&self.by_x, x0, x1), run(&self.by_y, y0, y1));
        let (axis, range) = if across.len() <= down.len() {
            (&self.by_x, across)
        } else {
            (&self.by_y, down)
        };
        axis.get(range)
            .unwrap_or_default()
            .iter()
            .map(|(_, at)| *at)
            .collect()
    }

    /// The characters whose centres `(x0, y0, x1, y1)` holds, its edges
    /// included: the shorter axis's run, each checked along the other.
    pub(crate) fn held(&self, (x0, y0, x1, y1): (f64, f64, f64, f64)) -> Vec<usize> {
        // An edge that is not a number holds nothing, as comparing with it
        // says; the runs alone would read it as no bound at all.
        if [x0, y0, x1, y1].iter().any(|v| v.is_nan()) {
            return Vec::new();
        }
        let run = |axis: &[(f64, usize)], lo: f64, hi: f64| -> std::ops::Range<usize> {
            let from = axis.partition_point(|(c, _)| *c < lo);
            from..axis.partition_point(|(c, _)| *c <= hi).max(from)
        };
        let (across, down) = (run(&self.by_x, x0, x1), run(&self.by_y, y0, y1));
        let (run, other, lo, hi) = if across.len() <= down.len() {
            (self.by_x.get(across), &self.centre_y, y0, y1)
        } else {
            (self.by_y.get(down), &self.centre_x, x0, x1)
        };
        run.unwrap_or_default()
            .iter()
            .map(|(_, at)| *at)
            .filter(|at| other.get(*at).is_some_and(|c| *c >= lo && *c <= hi))
            .collect()
    }
}

/// The `y` that `share` of the page's height lies under, from its foot.
fn foot_of(frame: (f64, f64, f64, f64), share: f64) -> f64 {
    let (_, y0, _, y1) = frame;
    y0.min(y1) + (y1 - y0).abs() * share
}

/// For each of `tables`, the top of the highest of `marks` that stands under
/// it: one whose middle is below the table's foot, and that shares some of its
/// width. Both are `(x0, y0, x1, y1)`.
///
/// The tables are asked from the lowest up and the marks laid down in the same
/// order, each over the stretch of the page it covers, so a page of many of
/// both costs a sort and a logarithm each and not their product.
fn highest_under(
    tables: &[(f64, f64, f64, f64)],
    marks: &[(f64, f64, f64, f64)],
) -> Vec<Option<f64>> {
    let middle = |mark: &(f64, f64, f64, f64)| (mark.1 + mark.3) / 2.0;
    let mut rising: Vec<(f64, f64, f64, f64)> = marks
        .iter()
        .copied()
        .filter(|mark| mark.0 < mark.2 && middle(mark).is_finite())
        .collect();
    crate::sort::by(&mut rising, |a, b| middle(a).total_cmp(&middle(b)));
    let mut edges: Vec<f64> = rising.iter().flat_map(|mark| [mark.0, mark.2]).collect();
    crate::sort::by(&mut edges, f64::total_cmp);
    edges.dedup();
    let mut tops = Tops::new(edges.len().saturating_sub(1));
    let mut order: Vec<usize> = (0..tables.len()).collect();
    let foot = |at: &usize| tables.get(*at).map_or(0.0, |table| table.1);
    crate::sort::by(&mut order, |a, b| foot(a).total_cmp(&foot(b)));
    let mut rising = rising.iter().peekable();
    let mut out = vec![None; tables.len()];
    for at in order {
        let Some(&(x0, y0, x1, _)) = tables.get(at) else {
            continue;
        };
        while let Some(mark) = rising.next_if(|mark| middle(mark) < y0) {
            let from = edges.partition_point(|edge| *edge < mark.0);
            let to = edges.partition_point(|edge| *edge < mark.2);
            tops.raise(from, to, mark.3);
        }
        let from = edges.partition_point(|edge| *edge <= x0).saturating_sub(1);
        let to = edges.partition_point(|edge| *edge < x1);
        if let Some(slot) = out.get_mut(at) {
            *slot = tops.highest(from, to);
        }
    }
    out
}

/// The highest top laid over each stretch of an axis: a segment tree whose
/// every node keeps the highest laid over the whole of it and the highest laid
/// anywhere in it, so laying one down and asking for the highest over a range
/// are each a logarithm in the stretches.
struct Tops {
    n: usize,
    whole: Vec<f64>,
    any: Vec<f64>,
}

impl Tops {
    fn new(n: usize) -> Tops {
        let size = 4 * n.max(1);
        Tops {
            n: n.max(1),
            whole: vec![f64::NEG_INFINITY; size],
            any: vec![f64::NEG_INFINITY; size],
        }
    }

    /// Lays `top` over the stretches `lo..hi`.
    fn raise(&mut self, lo: usize, hi: usize, top: f64) {
        self.raise_in(1, (0, self.n), (lo, hi), top);
    }

    fn raise_in(
        &mut self,
        node: usize,
        (from, to): (usize, usize),
        span: (usize, usize),
        top: f64,
    ) {
        let (lo, hi) = span;
        if hi <= from || to <= lo {
            return;
        }
        if let Some(any) = self.any.get_mut(node) {
            *any = any.max(top);
        }
        if lo <= from && to <= hi {
            if let Some(whole) = self.whole.get_mut(node) {
                *whole = whole.max(top);
            }
            return;
        }
        let mid = from + (to - from) / 2;
        self.raise_in(2 * node, (from, mid), span, top);
        self.raise_in(2 * node + 1, (mid, to), span, top);
    }

    /// The highest top over any of the stretches `lo..hi`, where one is laid.
    fn highest(&self, lo: usize, hi: usize) -> Option<f64> {
        let top = self.highest_in(1, (0, self.n), (lo, hi));
        (top > f64::NEG_INFINITY).then_some(top)
    }

    fn highest_in(&self, node: usize, (from, to): (usize, usize), span: (usize, usize)) -> f64 {
        let (lo, hi) = span;
        let at = |values: &[f64]| values.get(node).copied().unwrap_or(f64::NEG_INFINITY);
        if hi <= from || to <= lo {
            return f64::NEG_INFINITY;
        }
        if lo <= from && to <= hi {
            return at(&self.any);
        }
        let mid = from + (to - from) / 2;
        at(&self.whole)
            .max(self.highest_in(2 * node, (from, mid), span))
            .max(self.highest_in(2 * node + 1, (mid, to), span))
    }
}

/// The median size of `chars`, or `None` for none.
fn median_size(chars: &[&TextChar]) -> Option<f64> {
    let mut sizes: Vec<f64> = chars
        .iter()
        .map(|c| c.size)
        .filter(|s| s.is_finite() && *s > 0.0)
        .collect();
    crate::sort::by(&mut sizes, f64::total_cmp);
    sizes.get(sizes.len() / 2).copied()
}

/// One line of a lattice: rules along one axis at one position, merged.
#[derive(Clone, Copy, Debug)]
struct Line {
    horizontal: bool,
    at: f64,
    from: f64,
    to: f64,
    /// The heaviest rule merged into it.
    weight: f64,
    /// How many distinct strokes, a point or more apart, were merged into it:
    /// two for a doubled rule.
    strands: usize,
}

/// `rules` along one axis on one line that abut, as one rule each, with their
/// places in `rules`: an underline is drawn a word at a time, and a row's rule
/// a cell at a time.
fn abutting(rules: &[TableRule], horizontal: bool) -> Vec<(TableRule, Vec<usize>)> {
    let mut axis: Vec<(TableRule, usize)> = rules
        .iter()
        .copied()
        .zip(0..)
        .filter(|(rule, _)| rule.horizontal == horizontal)
        .collect();
    crate::sort::by(&mut axis, |(a, _), (b, _)| a.at.total_cmp(&b.at));
    let mut out: Vec<(TableRule, Vec<usize>)> = Vec::new();
    let mut rest = axis.as_mut_slice();
    while let Some(first) = rest.first().map(|(rule, _)| rule.at) {
        let end = rest.partition_point(|(rule, _)| rule.at <= first + RULE_ACROSS);
        let (line, further) = rest.split_at_mut(end.max(1));
        rest = further;
        crate::sort::by(line, |(a, _), (b, _)| a.from.total_cmp(&b.from));
        let mut open = false;
        for (rule, at) in line.iter() {
            match out.last_mut().filter(|_| open) {
                Some((whole, places)) if rule.from <= whole.to + RULE_JOIN => {
                    whole.to = whole.to.max(rule.to);
                    whole.width = whole.width.max(rule.width);
                    places.push(*at);
                }
                _ => out.push((*rule, vec![*at])),
            }
            open = true;
        }
    }
    out
}

/// `rules` without the lines of the text itself: an underline and a line
/// through a word end where letters do, and in a cell of little padding that
/// is near enough to its borders to meet them.
///
/// A rule as short as a dash is left: it may be one of a border's. So is one
/// that a rule across it bounds at both ends, or meets on its way, which is a
/// side of cells whose text fills them.
fn without_text_lines(rules: &[TableRule], text: &TextPage, em: f64) -> Vec<TableRule> {
    let mut of_the_text: BTreeSet<usize> = BTreeSet::new();
    for horizontal in [true, false] {
        let mut lines = abutting(rules, horizontal);
        lines.retain(|(line, _)| line.to - line.from >= RULE_MIN_EMS * em);
        let boxes: Vec<(f64, f64, f64, f64)> = lines
            .iter()
            .map(|(line, _)| {
                let (low, high) = (line.at - line.width / 2.0, line.at + line.width / 2.0);
                if horizontal {
                    (line.from, low, line.to, high)
                } else {
                    (low, line.from, high, line.to)
                }
            })
            .collect();
        let with_text = crate::text_model::drawn_with_text(&boxes, text, TEXT_LINE_OVERRUN_EMS);
        if !with_text.contains(&true) {
            continue;
        }
        let mut across: Vec<&TableRule> = rules
            .iter()
            .filter(|rule| rule.horizontal != horizontal)
            .collect();
        crate::sort::by(&mut across, |a, b| a.at.total_cmp(&b.at));
        // A side ends at the middle of the rule that ends it, or at an edge.
        let ends = |rule: &TableRule| rule.width / 2.0 + RULE_ACROSS;
        let widest = across.iter().map(|rule| ends(rule)).fold(0.0, f64::max);
        let is_bounded = |line: &TableRule| {
            let from = across.partition_point(|rule| rule.at < line.from - widest);
            let to = across.partition_point(|rule| rule.at <= line.to + widest);
            let (mut before, mut after) = (false, false);
            for rule in across.get(from..to).unwrap_or_default() {
                let (near, aside) = (ends(rule), ends(line));
                if line.from - near <= rule.at
                    && rule.at <= line.to + near
                    && rule.from - aside <= line.at
                    && line.at <= rule.to + aside
                {
                    before |= rule.at < line.to - near;
                    after |= rule.at > line.from + near;
                }
            }
            before && after
        };
        for ((line, places), with_text) in lines.into_iter().zip(with_text) {
            if with_text && !is_bounded(&line) {
                of_the_text.extend(places);
            }
        }
    }
    let kept = rules.iter().zip(0..);
    kept.filter(|(_, at)| !of_the_text.contains(at))
        .map(|(rule, _)| *rule)
        .collect()
}

/// The page's rules as lattice lines: rules along one axis within
/// [`LATTICE_MERGE_EMS`] of each other are one line — the two halves of a
/// collapsed CSS border, or the two borders of adjacent cells with spacing
/// between them — and collinear pieces whose gaps are no wider are one
/// segment. A segment shorter than [`RULE_MIN_EMS`] is not a rule.
fn lattice_lines(rules: &[TableRule], em: f64) -> Vec<Line> {
    let merge = LATTICE_MERGE_EMS * em;
    let mut out = Vec::new();
    for horizontal in [true, false] {
        let mut axis: Vec<&TableRule> = rules
            .iter()
            .filter(|r| r.horizontal == horizontal)
            .collect();
        crate::sort::by(&mut axis, |a, b| a.at.total_cmp(&b.at));
        let mut start = 0usize;
        while start < axis.len() {
            let Some(first) = axis.get(start).map(|r| r.at) else {
                break;
            };
            let mut end = start + 1;
            while axis.get(end).is_some_and(|r| r.at - first <= merge) {
                end += 1;
            }
            let cluster: Vec<&TableRule> = axis.get(start..end).unwrap_or_default().to_vec();
            start = end;
            // Where the line stands: midway between its outermost strokes.
            let low = cluster.iter().map(|r| r.at).fold(f64::INFINITY, f64::min);
            let high = cluster
                .iter()
                .map(|r| r.at)
                .fold(f64::NEG_INFINITY, f64::max);
            let at = (low + high) / 2.0;
            // Distinct strokes: positions a point or more apart.
            let mut strands = 0usize;
            let mut last = f64::NEG_INFINITY;
            for r in &cluster {
                if r.at - last >= 1.0 {
                    strands += 1;
                    last = r.at;
                }
            }
            let mut pieces: Vec<(f64, f64, f64)> =
                cluster.iter().map(|r| (r.from, r.to, r.width)).collect();
            crate::sort::by(&mut pieces, |a, b| a.0.total_cmp(&b.0));
            let mut current: Option<(f64, f64, f64)> = None;
            let flush = |piece: (f64, f64, f64), out: &mut Vec<Line>| {
                if piece.1 - piece.0 >= RULE_MIN_EMS * em {
                    out.push(Line {
                        horizontal,
                        at,
                        from: piece.0,
                        to: piece.1,
                        weight: piece.2,
                        strands,
                    });
                }
            };
            for (from, to, width) in pieces {
                current = match current {
                    Some((a, b, w)) if from <= b + merge => Some((a, b.max(to), w.max(width))),
                    Some(done) => {
                        flush(done, &mut out);
                        Some((from, to, width))
                    }
                    None => Some((from, to, width)),
                };
            }
            if let Some(done) = current {
                flush(done, &mut out);
            }
        }
    }
    out
}

/// A connected set of lines, as a lattice: its row lines from the top and
/// its column lines from the left, and the segments themselves.
#[derive(Clone, Debug)]
struct Lattice {
    /// `y` of every horizontal line, descending.
    ys: Vec<f64>,
    /// `x` of every vertical line, ascending.
    xs: Vec<f64>,
    /// The segments, horizontal and vertical, each sorted by where it
    /// stands, then where it starts.
    horizontals: Vec<Line>,
    verticals: Vec<Line>,
    /// How near a segment's end may come to a boundary and still rule it.
    reach: f64,
}

/// The lines that meet, grouped: a horizontal and a vertical line meet when
/// each reaches the other to within [`LATTICE_MERGE_EMS`], and a lattice is a
/// maximal set of lines joined by meetings. A lattice of fewer than two cells
/// is a box, not a table.
fn components(lines: &[Line], em: f64) -> Vec<Lattice> {
    let reach = LATTICE_MERGE_EMS * em;
    let mut parent: Vec<usize> = (0..lines.len()).collect();
    fn root(parent: &mut [usize], mut at: usize) -> usize {
        while let Some(&up) = parent.get(at) {
            if up == at {
                break;
            }
            // Halve the path as it is walked, so every later find is short.
            let grand = parent.get(up).copied().unwrap_or(up);
            if let Some(slot) = parent.get_mut(at) {
                *slot = grand;
            }
            at = grand;
        }
        at
    }
    // Verticals by `x`, so each horizontal asks only those within its reach.
    let mut verticals: Vec<usize> = (0..lines.len())
        .filter(|i| lines.get(*i).is_some_and(|l| !l.horizontal))
        .collect();
    crate::sort::by(&mut verticals, |a, b| {
        let at = |i: &usize| lines.get(*i).map_or(0.0, |l| l.at);
        at(a).total_cmp(&at(b))
    });
    let xs: Vec<f64> = verticals
        .iter()
        .map(|i| lines.get(*i).map_or(0.0, |l| l.at))
        .collect();
    for (h, line) in lines.iter().enumerate().filter(|(_, l)| l.horizontal) {
        let from = xs.partition_point(|x| *x < line.from - reach);
        let to = xs.partition_point(|x| *x <= line.to + reach);
        for v in verticals.get(from..to).unwrap_or_default() {
            let Some(vertical) = lines.get(*v) else {
                continue;
            };
            if line.at >= vertical.from - reach && line.at <= vertical.to + reach {
                let (a, b) = (root(&mut parent, h), root(&mut parent, *v));
                if a != b {
                    if let Some(slot) = parent.get_mut(a) {
                        *slot = b;
                    }
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<Line>> = BTreeMap::new();
    for (at, line) in lines.iter().enumerate() {
        let r = root(&mut parent, at);
        groups.entry(r).or_default().push(*line);
    }
    let mut out = Vec::new();
    for (_, group) in groups {
        let mut ys: Vec<f64> = group
            .iter()
            .filter(|l| l.horizontal)
            .map(|l| l.at)
            .collect();
        let mut xs: Vec<f64> = group
            .iter()
            .filter(|l| !l.horizontal)
            .map(|l| l.at)
            .collect();
        crate::sort::by(&mut ys, |a, b| b.total_cmp(a));
        ys.dedup();
        crate::sort::by(&mut xs, f64::total_cmp);
        xs.dedup();
        if ys.len() < 2 || xs.len() < 2 || (ys.len() - 1) * (xs.len() - 1) < 2 {
            continue;
        }
        let by_place = |a: &Line, b: &Line| a.at.total_cmp(&b.at).then(a.from.total_cmp(&b.from));
        let mut horizontals: Vec<Line> = group.iter().filter(|l| l.horizontal).copied().collect();
        let mut verticals: Vec<Line> = group.iter().filter(|l| !l.horizontal).copied().collect();
        crate::sort::by(&mut horizontals, by_place);
        crate::sort::by(&mut verticals, by_place);
        out.push(Lattice {
            ys,
            xs,
            horizontals,
            verticals,
            reach,
        });
    }
    out
}

impl Lattice {
    /// `(x0, y0, x1, y1)`.
    fn bounds(&self) -> (f64, f64, f64, f64) {
        (
            self.xs.first().copied().unwrap_or(0.0),
            self.ys.last().copied().unwrap_or(0.0),
            self.xs.last().copied().unwrap_or(0.0),
            self.ys.first().copied().unwrap_or(0.0),
        )
    }

    /// The lines its grid stands on.
    fn shape(&self) -> Shape {
        Shape {
            edges: self.xs.clone(),
            rows: self.ys.clone(),
        }
    }

    /// The row and column whose grid cell holds `(x, y)`, or `None` outside.
    fn slot(&self, x: f64, y: f64) -> Option<(usize, usize)> {
        let (x0, y0, x1, y1) = self.bounds();
        if !(x > x0 && x < x1 && y > y0 && y < y1) {
            return None;
        }
        let column = self.xs.partition_point(|at| *at <= x).checked_sub(1)?;
        let row = self.ys.partition_point(|at| *at >= y).checked_sub(1)?;
        Some((row, column))
    }

    /// Whether a segment of `lines` stands at `at` and covers at least half
    /// of `from..to`, reaching to within the lattice's reach.
    fn ruled(&self, lines: &[Line], at: f64, from: f64, to: f64) -> bool {
        let first = lines.partition_point(|l| l.at < at);
        let need = (to - from) / 2.0;
        lines
            .get(first..)
            .unwrap_or_default()
            .iter()
            .take_while(|l| l.at == at)
            .any(|l| (l.to + self.reach).min(to) - (l.from - self.reach).max(from) >= need)
    }

    /// The heaviest segment and the most strands at `at` among `lines`.
    fn weight_at(lines: &[Line], at: f64) -> (f64, usize) {
        let first = lines.partition_point(|l| l.at < at);
        lines
            .get(first..)
            .unwrap_or_default()
            .iter()
            .take_while(|l| l.at == at)
            .fold((0.0f64, 0usize), |(w, s), l| {
                (w.max(l.weight), s.max(l.strands))
            })
    }

    /// The cells this lattice rules, each with the characters it holds; `None`
    /// when fewer than two of its grid cells hold any text, or fewer than one
    /// in [`LATTICE_TEXT_SHARE`] — a grid of empty boxes, a form or a page of
    /// hatching, and not a table. Checked before any cell is made, so the
    /// cells made are at most that multiple of the page's characters.
    ///
    /// A grid cell whose boundary with its neighbour is not ruled is one cell
    /// with it: the merged shape is a span when it is a rectangle, and named
    /// ([`TableWarning::SpanNotRectangular`]) and left as its grid cells when
    /// it is not.
    fn grid(&self, within: &[usize], flat: &[&TextChar]) -> Option<RuledGrid> {
        let rows = self.ys.len().checked_sub(1)?;
        let columns = self.xs.len().checked_sub(1)?;
        let mut held: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
        for &at in within {
            let Some(c) = flat.get(at).filter(|c| c.quad.is_finite()) else {
                continue;
            };
            let (x0, y0, x1, y1) = c.quad.bounds();
            if let Some(slot) = self.slot((x0 + x1) / 2.0, (y0 + y1) / 2.0) {
                held.entry(slot).or_default().push(at);
            }
        }
        let slots = rows.checked_mul(columns)?;
        if held.len() < 2 || held.len().saturating_mul(LATTICE_TEXT_SHARE) < slots {
            return None;
        }
        let mut warnings = Vec::new();

        // Grid cells joined across every boundary no rule draws.
        let mut parent: Vec<usize> = (0..slots).collect();
        fn root(parent: &mut [usize], mut at: usize) -> usize {
            while let Some(&up) = parent.get(at) {
                if up == at {
                    break;
                }
                let grand = parent.get(up).copied().unwrap_or(up);
                if let Some(slot) = parent.get_mut(at) {
                    *slot = grand;
                }
                at = grand;
            }
            at
        }
        let join = |parent: &mut Vec<usize>, a: usize, b: usize| {
            let (ra, rb) = (root(parent, a), root(parent, b));
            if ra != rb {
                // The smaller index stays the root, so a shape's root is its
                // first grid cell in reading order of the grid.
                let (keep, child) = (ra.min(rb), ra.max(rb));
                if let Some(slot) = parent.get_mut(child) {
                    *slot = keep;
                }
            }
        };
        let at = |v: &[f64], i: usize| v.get(i).copied().unwrap_or(0.0);
        for row in 0..rows {
            for column in 0..columns {
                let here = row * columns + column;
                let (top, bottom) = (at(&self.ys, row), at(&self.ys, row + 1));
                let (left, right) = (at(&self.xs, column), at(&self.xs, column + 1));
                if column + 1 < columns && !self.ruled(&self.verticals, right, bottom, top) {
                    join(&mut parent, here, here + 1);
                }
                if row + 1 < rows && !self.ruled(&self.horizontals, bottom, left, right) {
                    join(&mut parent, here, here + columns);
                }
            }
        }
        // Each shape: its grid cells, which make one cell when they make a
        // rectangle and stay grid cells when they do not.
        let mut shapes: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for slot in 0..slots {
            let r = root(&mut parent, slot);
            shapes.entry(r).or_default().push(slot);
        }
        // (row, column, row span, column span) of every cell.
        let mut placed: Vec<(usize, usize, usize, usize)> = Vec::new();
        for members in shapes.into_values() {
            let rows_of = members.iter().map(|s| s / columns);
            let columns_of = members.iter().map(|s| s % columns);
            let (r0, r1) = (
                rows_of.clone().min().unwrap_or(0),
                rows_of.max().unwrap_or(0),
            );
            let (c0, c1) = (
                columns_of.clone().min().unwrap_or(0),
                columns_of.max().unwrap_or(0),
            );
            let (height, width) = (r1 - r0 + 1, c1 - c0 + 1);
            if height * width == members.len() {
                placed.push((r0, c0, height, width));
            } else {
                warnings.push(TableWarning::SpanNotRectangular {
                    row: r0,
                    column: c0,
                });
                placed.extend(members.iter().map(|s| (s / columns, s % columns, 1, 1)));
            }
        }
        crate::sort::ascending(&mut placed);
        let mut cells = Vec::with_capacity(placed.len());
        let mut cell_of = vec![0usize; slots];
        // Glyphs that run across a rule: one of their cell's sides, inside the
        // table, passes through the middle half of their box. One merely
        // touching a rule at its edge does not.
        let mut crossing = 0usize;
        for (row, column, row_span, col_span) in placed {
            let (x0, x1) = (at(&self.xs, column), at(&self.xs, column + col_span));
            let (y1, y0) = (at(&self.ys, row), at(&self.ys, row + row_span));
            let mut chars: Vec<usize> = Vec::new();
            for r in row..row + row_span {
                for c in column..column + col_span {
                    chars.extend(held.remove(&(r, c)).unwrap_or_default());
                    if let Some(slot) = cell_of.get_mut(r * columns + c) {
                        *slot = cells.len();
                    }
                }
            }
            for c in chars.iter().filter_map(|at| flat.get(*at)) {
                let (left, _, right, _) = c.quad.bounds();
                let quarter = (right - left) / 4.0;
                let before = column > 0 && x0 > left + quarter;
                let after = column + col_span < columns && x1 < right - quarter;
                crossing += usize::from(before || after);
            }
            cells.push(RuledCell {
                row,
                column,
                row_span,
                col_span,
                frame: (x0, y0, x1, y1),
                chars,
                tables: Vec::new(),
            });
        }
        if crossing > 0 {
            warnings.insert(0, TableWarning::TextCrossesRule { chars: crossing });
        }
        Some(RuledGrid {
            rows,
            columns,
            cells,
            cell_of,
            warnings,
        })
    }

    /// What the ink says about the first row: shading under every first-row
    /// cell and none under the second's, or a heavier or doubled rule under
    /// it than the table's other interior rules.
    fn header(&self, cells: &[InferredCell], rows: usize, fills: &[Fill]) -> HeaderEvidence {
        if rows < 2 {
            return HeaderEvidence::None;
        }
        let shaded = |cell: &InferredCell| {
            let (x0, y0, x1, y1) = cell.quad.bounds();
            let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            fills.iter().any(|f| {
                let (a, b, c, d) = f.rect;
                f.inked && a <= cx && cx <= c && b <= cy && cy <= d
            })
        };
        let first: Vec<&InferredCell> = cells.iter().filter(|c| c.row == 0).collect();
        let second: Vec<&InferredCell> = cells.iter().filter(|c| c.row == 1).collect();
        if !first.is_empty() && first.iter().all(|c| shaded(c)) && !second.iter().any(|c| shaded(c))
        {
            return HeaderEvidence::FillBeneath;
        }
        let beneath = Lattice::weight_at(&self.horizontals, self.ys.get(1).copied().unwrap_or(0.0));
        let others: Vec<(f64, usize)> = self
            .ys
            .iter()
            .skip(2)
            .take(rows.saturating_sub(2))
            .map(|y| Lattice::weight_at(&self.horizontals, *y))
            .collect();
        if !others.is_empty() {
            let heaviest = others.iter().map(|o| o.0).fold(0.0f64, f64::max);
            let most = others.iter().map(|o| o.1).max().unwrap_or(0);
            if beneath.0 >= heaviest * 1.5 || beneath.1 > most {
                return HeaderEvidence::RuleBeneath;
            }
        }
        HeaderEvidence::FirstRow
    }
}

/// The cells a lattice rules, row by row from the left, before their text is
/// put in order.
struct RuledGrid {
    rows: usize,
    columns: usize,
    cells: Vec<RuledCell>,
    /// The cell each grid cell is in, row by row.
    cell_of: Vec<usize>,
    warnings: Vec<TableWarning>,
}

/// One cell of a [`RuledGrid`].
struct RuledCell {
    row: usize,
    column: usize,
    row_span: usize,
    col_span: usize,
    /// Its rectangle.
    frame: (f64, f64, f64, f64),
    /// The characters whose centres it holds, by their places in the stream.
    chars: Vec<usize>,
    /// The tables inside it, which some of those are in.
    tables: Vec<InferredTable>,
}

impl RuledGrid {
    /// The one cell of `lattice`, whose grid this is, that holds `frame`, where
    /// one does.
    fn around(&mut self, lattice: &Lattice, frame: (f64, f64, f64, f64)) -> Option<&mut RuledCell> {
        let (x0, y0, x1, y1) = frame;
        let (row, column) = lattice.slot((x0 + x1) / 2.0, (y0 + y1) / 2.0)?;
        let cell = self.cell_of.get(row * self.columns + column)?;
        let cell = self.cells.get_mut(*cell)?;
        contains(cell.frame, frame).then_some(cell)
    }

    /// The table `lattice`, whose grid this is, rules. Its columns are counted,
    /// and its cells read, right to left when most of its characters are on
    /// right-to-left lines: its own, since a table inside a cell has a
    /// direction of its own.
    fn table(self, lattice: &Lattice, page: &Inked) -> InferredTable {
        let RuledGrid {
            rows,
            columns,
            mut cells,
            warnings,
            ..
        } = self;
        for cell in cells.iter_mut().filter(|cell| !cell.tables.is_empty()) {
            let inside = cell.tables.iter().flat_map(|table| &table.permutation);
            let inside: BTreeSet<usize> = crate::sort::set(inside.copied());
            cell.chars.retain(|at| !inside.contains(at));
        }
        let own = cells.iter().flat_map(|cell| &cell.chars);
        let tables = cells.iter().flat_map(|cell| &cell.tables);
        let right_to_left = mostly_right_to_left(own, page.line_of)
            .or_else(|| {
                let theirs = tables.flat_map(|table| &table.permutation);
                mostly_right_to_left(theirs, page.line_of)
            })
            .unwrap_or(false);
        if right_to_left {
            for cell in &mut cells {
                cell.column = columns - cell.column - cell.col_span;
            }
            crate::sort::by_key(&mut cells, |cell| (cell.row, cell.column));
        }

        let mut permutation = Vec::new();
        let mut out = Vec::with_capacity(cells.len());
        for cell in cells {
            let (x0, y0, x1, y1) = cell.frame;
            let (chars, tables) = arranged(cell.chars, cell.tables, right_to_left, page);
            permutation.extend(&chars);
            let text_chars: Vec<TextChar> = chars
                .iter()
                .filter_map(|i| page.flat.get(*i).map(|c| (*c).clone()))
                .collect();
            out.push(InferredCell {
                row: cell.row,
                column: cell.column,
                row_span: cell.row_span,
                col_span: cell.col_span,
                text: text_chars.iter().map(|c| c.text.as_str()).collect(),
                chars: text_chars,
                line_starts: line_starts(&chars, page.line_of),
                tables,
                quad: rect(x0, y0, x1, y1),
            });
        }
        // What shades a table inside a cell says nothing of the cell's row.
        let inside = out.iter().flat_map(|cell| &cell.tables);
        let inside: Vec<_> = inside.map(|t| t.table.bounds.bounds()).collect();
        let own = |fill: &&Fill| !inside.iter().any(|frame| contains(*frame, fill.rect));
        let header = if inside.is_empty() {
            lattice.header(&out, rows, page.fills)
        } else {
            let fills: Vec<Fill> = page.fills.iter().filter(own).copied().collect();
            lattice.header(&out, rows, &fills)
        };
        let (x0, y0, x1, y1) = lattice.bounds();
        InferredTable {
            rows,
            columns,
            cells: out,
            right_to_left,
            bounds: rect(x0, y0, x1, y1),
            evidence: TableEvidence::Ruled,
            header,
            permutation,
            warnings,
        }
    }
}

/// Whether most of `chars` are on right-to-left lines; `None` of none.
fn mostly_right_to_left<'a>(
    chars: impl Iterator<Item = &'a usize>,
    line_of: &[LineOf],
) -> Option<bool> {
    let (mut all, mut rtl) = (0usize, 0usize);
    for at in chars {
        all += 1;
        rtl += usize::from(line_of.get(*at).is_some_and(|line| line.rtl));
    }
    (all > 0).then_some(rtl * 2 > all)
}

/// The characters of a cell in the order they are read, those of the `tables`
/// inside it among its `own`; and those tables, each with where its characters
/// are.
///
/// A table's characters stand together, in its own order: after the characters
/// of the cell's lines above it, and of those level with it that come before it
/// in the direction the cell is read, and before the rest ([`read_before`]).
fn arranged(
    mut own: Vec<usize>,
    mut tables: Vec<InferredTable>,
    right_to_left: bool,
    page: &Inked,
) -> (Vec<usize>, Vec<NestedTable>) {
    order_cell(&mut own, page.line_of);
    if tables.is_empty() {
        return (own, Vec::new());
    }
    // How far along the direction of reading something starts.
    let along = |x0: f64, x1: f64| if right_to_left { -x1 } else { x0 };
    let stands = |table: &InferredTable| {
        let (x0, y0, x1, y1) = table.bounds.bounds();
        (y1, y0, along(x0, x1))
    };
    crate::sort::by(&mut tables, |a, b| {
        let (a, b) = (stands(a), stands(b));
        b.0.total_cmp(&a.0).then(a.2.total_cmp(&b.2))
    });
    let line = |at: &usize| page.line_of.get(*at).map(|line| line.at);
    let lines: Vec<(f64, Vec<f64>)> = own
        .chunk_by(|a, b| line(a) == line(b))
        .map(|chars| {
            let boxes = chars.iter().filter_map(|at| page.flat.get(*at));
            let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
            let mut starts = Vec::with_capacity(chars.len());
            for (x0, y0, x1, y1) in boxes.map(|c| c.quad.bounds()) {
                (low, high) = (low.min(y0), high.max(y1));
                let centre = (x0 + x1) / 2.0;
                starts.push(along(centre, centre));
            }
            ((low + high) / 2.0, starts)
        })
        .collect();
    let stand: Vec<(f64, f64, f64)> = tables.iter().map(stands).collect();
    let before = read_before(&lines, &stand).into_iter().flatten();
    let mut order: Vec<(usize, usize)> = before.zip(own).collect();
    // Stable, so the characters read before one table keep their order.
    crate::sort::by_key(&mut order, |(table, _)| *table);
    let mut order = order.into_iter().peekable();
    let mut chars = Vec::new();
    let mut nested = Vec::with_capacity(tables.len());
    for (place, table) in tables.into_iter().enumerate() {
        while let Some((_, at)) = order.next_if(|(table, _)| *table <= place) {
            chars.push(at);
        }
        let from = chars.len();
        chars.extend(&table.permutation);
        nested.push(NestedTable {
            chars: from..chars.len(),
            table,
        });
    }
    chars.extend(order.map(|(_, at)| at));
    (chars, nested)
}

/// Which of the `tables` inside a cell each character of its `lines` is read
/// before, by the table's place: the next along the character's line of those
/// level with it, or where there is none the first under the line; and how many
/// tables there are, for a character read after them all.
///
/// Each line is the height of its middle, and how far along it each of its
/// characters is; each table its top, its foot and how far along it starts, by
/// their tops from the highest. The lines are asked from the highest down with
/// the tables level with each kept by where they start, so a cell of many of
/// both costs a sort and a logarithm each and not their product.
fn read_before(lines: &[(f64, Vec<f64>)], tables: &[(f64, f64, f64)]) -> Vec<Vec<usize>> {
    let height = |at: &usize| lines.get(*at).map_or(f64::NAN, |line| line.0);
    let foot = |at: &usize| tables.get(*at).map_or(f64::NAN, |table| table.1);
    let start = |at: usize| tables.get(at).map_or(0, |table| ordered(table.2));
    let mut order: Vec<usize> = (0..lines.len()).collect();
    crate::sort::by(&mut order, |a, b| height(b).total_cmp(&height(a)));
    let mut ending: Vec<usize> = (0..tables.len()).collect();
    crate::sort::by(&mut ending, |a, b| foot(b).total_cmp(&foot(a)));
    let mut ending = ending.into_iter().peekable();
    let mut level: BTreeSet<(u64, usize)> = BTreeSet::new();
    let mut begun = 0usize;
    let mut out = vec![Vec::new(); lines.len()];
    for at in order {
        let Some((middle, chars)) = lines.get(at) else {
            continue;
        };
        while tables.get(begun).is_some_and(|table| table.0 >= *middle) {
            level.insert((start(begun), begun));
            begun += 1;
        }
        while let Some(ended) = ending.next_if(|table| foot(table) >= *middle) {
            level.remove(&(start(ended), ended));
        }
        let next = |x: &f64| level.range((ordered(*x), 0)..).next();
        if let Some(out) = out.get_mut(at) {
            *out = chars
                .iter()
                .map(|x| next(x).map_or(begun, |(_, table)| *table))
                .collect();
        }
    }
    out
}

/// A cell's characters in the order they are read: the text device's lines
/// that reach into the cell, top first, each line's characters in the page's
/// own order, which is logical (ruling 14). A stable sort, so stream order
/// decides between two lines level with each other.
fn order_cell(chars: &mut [usize], line_of: &[LineOf]) {
    let key = |at: &usize| {
        line_of
            .get(*at)
            .map_or((usize::MAX, 0.0), |l| (l.at, l.top))
    };
    crate::sort::by(chars, |a, b| {
        let ((la, ta), (lb, tb)) = (key(a), key(b));
        tb.total_cmp(&ta).then(la.cmp(&lb)).then(a.cmp(b))
    });
}

/// Where in a cell's characters, in the order they are read, a further line of
/// the page begins.
fn line_starts(chars: &[usize], line_of: &[LineOf]) -> Vec<usize> {
    let line = |at: &usize| line_of.get(*at).map(|l| l.at);
    chars
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair.first().map(line) != pair.last().map(line))
        .map(|(at, _)| at + 1)
        .collect()
}

/// The text device's line a character is on.
#[derive(Clone, Copy, Debug)]
struct LineOf {
    /// Its place among the page's lines.
    at: usize,
    /// Its top.
    top: f64,
    /// Whether it holds a right-to-left character (ruling 14).
    rtl: bool,
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Quad {
    Quad {
        ul: (x0, y1),
        ur: (x1, y1),
        ll: (x0, y0),
        lr: (x1, y0),
    }
}

// ---------------------------------------------------------------------------
// Inferred tables: aligned text, where no rule was drawn
// ---------------------------------------------------------------------------

/// One stretch of a text line between gaps of [`ALIGNED_GAP_EMS`] or more.
#[derive(Clone, Debug)]
struct Fragment {
    /// The page's characters it holds, by their stream position.
    chars: Vec<usize>,
    /// The gaps in it as wide as a space that no space is drawn in, left to right.
    gaps: Vec<Gap>,
    /// How many of its glyphs a drawn space parts from the one before.
    spaces: usize,
    x0: f64,
    x1: f64,
    y0: f64,
    y1: f64,
    baseline: f64,
    rtl: bool,
}

/// A gap in a [`Fragment`]'s ink, of [`INSERTED_SPACE_GAP`] or more and less than
/// [`ALIGNED_GAP_EMS`], that no space is drawn in.
#[derive(Clone, Copy, Debug)]
struct Gap {
    /// The place in [`Fragment::chars`] of the first character past it.
    at: usize,
    /// Where the ink before it ends, and where the ink past it starts.
    from: f64,
    to: f64,
}

impl Gap {
    /// Where a cell that the gap sets apart starts, read in the table's direction.
    fn edge(&self, right_to_left: bool) -> f64 {
        if right_to_left {
            self.from
        } else {
            self.to
        }
    }
}

impl Fragment {
    /// The parts it is cut into at the gaps `cuts` picks, left to right.
    fn cut(self, flat: &[&TextChar], cuts: impl Fn(&Gap) -> bool) -> Vec<Fragment> {
        let at: Vec<usize> = self
            .gaps
            .iter()
            .filter(|gap| cuts(gap))
            .map(|gap| gap.at)
            .collect();
        if at.is_empty() {
            return vec![self];
        }
        let ends = at.iter().copied().chain([self.chars.len()]);
        core::iter::once(0)
            .chain(at.iter().copied())
            .zip(ends)
            .filter_map(|(start, end)| {
                let chars = self.chars.get(start..end)?.to_vec();
                let inked = chars
                    .iter()
                    .filter_map(|at| flat.get(*at))
                    .filter(|c| !c.text.trim().is_empty())
                    .map(|c| c.quad.bounds());
                let (x0, y0, x1, y1) = inked
                    .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))?;
                Some(Fragment {
                    chars,
                    gaps: Vec::new(),
                    spaces: 0,
                    x0,
                    x1,
                    y0,
                    y1,
                    ..self
                })
            })
            .collect()
    }
}

/// The fragments of the page's lines that no ruled table holds — `ruled`
/// flags, by stream position, the characters whose centres a ruled table's
/// frame holds — each line cut at every gap of [`ALIGNED_GAP_EMS`] or more
/// between neighbouring glyphs.
fn fragments(page: &TextPage, flat: &[&TextChar], em: f64, ruled: &[bool]) -> Vec<Fragment> {
    let gap = ALIGNED_GAP_EMS * em;
    let space = INSERTED_SPACE_GAP * em;
    let mut out = Vec::new();
    let mut next = 0usize;
    for line in page.blocks().iter().flat_map(|b| b.lines.iter()) {
        let first = next;
        next += line.chars.len();
        if line.wmode != tinker_pdf_content::WritingMode::Horizontal {
            continue;
        }
        // The line's glyphs left to right, so a gap is between neighbours on
        // the page whatever order the line is read in.
        let mut placed: Vec<(usize, (f64, f64, f64, f64))> = (first..next)
            .filter_map(|at| {
                let c = flat.get(at)?;
                c.quad.is_finite().then(|| (at, c.quad.bounds()))
            })
            .filter(|(at, _)| !ruled.get(*at).copied().unwrap_or(false))
            .collect();
        crate::sort::by(&mut placed, |a, b| a.1 .0.total_cmp(&b.1 .0));
        let mut current: Option<Fragment> = None;
        // Whether a space is drawn past the last ink.
        let mut spaced = false;
        for (at, (x0, y0, x1, y1)) in placed {
            // A space is part of the gap it stands in, not ink that closes
            // it: a producer that aligns columns with spaces in one string
            // draws them as glyphs. It stays with the fragment before it, so
            // no character leaves the table, and moves no edge.
            if flat.get(at).is_some_and(|c| c.text.trim().is_empty()) {
                if let Some(f) = current.as_mut() {
                    f.chars.push(at);
                }
                spaced = true;
                continue;
            }
            let baseline = flat.get(at).map_or(y0, |c| c.origin.1);
            let starts = current.as_ref().is_none_or(|f| x0 - f.x1 >= gap);
            if starts {
                out.extend(current.take());
                current = Some(Fragment {
                    chars: vec![at],
                    gaps: Vec::new(),
                    spaces: 0,
                    x0,
                    x1,
                    y0,
                    y1,
                    baseline,
                    rtl: line.rtl,
                });
            } else if let Some(f) = current.as_mut() {
                if spaced {
                    f.spaces += 1;
                } else if x0 - f.x1 >= space {
                    f.gaps.push(Gap {
                        at: f.chars.len(),
                        from: f.x1,
                        to: x0,
                    });
                }
                f.chars.push(at);
                f.x1 = f.x1.max(x1);
                f.y0 = f.y0.min(y0);
                f.y1 = f.y1.max(y1);
            }
            spaced = false;
        }
        out.extend(current);
    }
    out
}

/// Tables of aligned text, labelled [`TableEvidence::Aligned`]: runs of at
/// least three consecutive rows — fragments sharing a baseline to within half
/// an em — each with two fragments or more, whose column starts recur. A
/// column is a left edge (a right edge, on a right-to-left table) that
/// [`ALIGNED_REPEATS`] rows share to within [`ALIGNED_EDGE_EMS`]; a fragment
/// belongs to the last column starting at or before it. Two columns of prose
/// side by side are columns of a page, not of a table: a run in which more
/// than one column is as wide as [`crate::reading_order::COLUMN_MIN_WIDTH_EMS`]
/// is not one.
///
/// A column may start nearer to the one before it than [`ALIGNED_GAP_EMS`], a table being
/// no wider than what it holds. On a page that draws the spaces between its words, a gap
/// as wide as one that has none in it is not between two words, so it may be between two
/// cells, and is where a column starts there: [`close_starts`].
fn infer_aligned(
    fragments: Vec<Fragment>,
    flat: &[&TextChar],
    line_of: &[LineOf],
    em: f64,
) -> Vec<(InferredTable, Shape)> {
    // Whether the page draws the spaces between its words: more of them than it leaves
    // gaps as wide as one with none, which text set by moving the pen from word to word
    // does, and text whose letters are set apart.
    let spaces: usize = fragments.iter().map(|f| f.spaces).sum();
    let draws_spaces = spaces > fragments.iter().map(|f| f.gaps.len()).sum();
    // Rows: fragments by baseline, top first.
    let mut fragments = fragments;
    crate::sort::by(&mut fragments, |a, b| {
        b.baseline
            .total_cmp(&a.baseline)
            .then(a.x0.total_cmp(&b.x0))
    });
    let mut rows: Vec<Vec<Fragment>> = Vec::new();
    for fragment in fragments {
        match rows.last_mut() {
            Some(row)
                if row
                    .first()
                    .is_some_and(|f| (f.baseline - fragment.baseline).abs() <= em * 0.5) =>
            {
                row.push(fragment);
            }
            _ => rows.push(vec![fragment]),
        }
    }
    // Runs of consecutive rows of two fragments or more, no further apart
    // than two lines.
    let mut runs: Vec<Vec<Vec<Fragment>>> = Vec::new();
    let mut current: Vec<Vec<Fragment>> = Vec::new();
    let mut last_baseline: Option<f64> = None;
    for row in rows {
        let baseline = row.first().map_or(0.0, |f| f.baseline);
        let near = last_baseline.is_none_or(|b| b - baseline <= ALIGNED_ROW_LINES * em * 1.2);
        if row.len() >= 2 && near {
            current.push(row);
        } else {
            if current.len() >= ALIGNED_REPEATS {
                runs.push(std::mem::take(&mut current));
            }
            current.clear();
            if row.len() >= 2 {
                current.push(row);
            }
        }
        last_baseline = Some(baseline);
    }
    if current.len() >= ALIGNED_REPEATS {
        runs.push(current);
    }
    runs.into_iter()
        .filter_map(|run| aligned_table(run, flat, line_of, em, draws_spaces))
        .collect()
}

/// Where at least [`ALIGNED_REPEATS`] rows share an edge to within `tolerance` of the
/// least, left to right: `edges` are the rows' edges, each beside the row it is in.
fn recurring(mut edges: Vec<(f64, usize)>, tolerance: f64) -> Vec<f64> {
    crate::sort::by(&mut edges, |a, b| a.0.total_cmp(&b.0));
    let mut starts: Vec<f64> = Vec::new();
    let mut at = 0usize;
    while at < edges.len() {
        let Some(&(first, _)) = edges.get(at) else {
            break;
        };
        let mut end = at + 1;
        while edges.get(end).is_some_and(|e| e.0 - first <= tolerance) {
            end += 1;
        }
        let mut rows: Vec<usize> = edges
            .get(at..end)
            .unwrap_or_default()
            .iter()
            .map(|e| e.1)
            .collect();
        crate::sort::ascending(&mut rows);
        rows.dedup();
        if rows.len() >= ALIGNED_REPEATS {
            starts.push(first);
        }
        at = end;
    }
    starts
}

/// Whether `x` is within `tolerance` of one of `starts`, which ascend.
fn is_near(starts: &[f64], x: f64, tolerance: f64) -> bool {
    let from = starts.partition_point(|start| *start < x - tolerance);
    starts
        .get(from)
        .is_some_and(|start| *start <= x + tolerance)
}

/// The columns of `run`, beside those that start at `starts`, whose starts recur only once
/// the gaps in its fragments that no space is drawn in are counted for gaps between cells:
/// each where [`ALIGNED_REPEATS`] rows have a fragment start or ink begin past such a gap,
/// and no row has ink across it.
fn close_starts(
    run: &[Vec<Fragment>],
    starts: &[f64],
    right_to_left: bool,
    tolerance: f64,
) -> Vec<f64> {
    let mut edges: Vec<(f64, usize)> = Vec::new();
    // Each stretch of ink between two gaps, by where it starts, with the furthest that one
    // starting no later reaches: what lies across a place is then one search.
    let mut ink: Vec<(f64, f64)> = Vec::new();
    for (r, f) in run
        .iter()
        .enumerate()
        .flat_map(|(r, row)| row.iter().map(move |f| (r, f)))
    {
        edges.push((if right_to_left { f.x1 } else { f.x0 }, r));
        edges.extend(f.gaps.iter().map(|gap| (gap.edge(right_to_left), r)));
        let ends = f.gaps.iter().map(|gap| gap.from).chain([f.x1]);
        let begins = core::iter::once(f.x0).chain(f.gaps.iter().map(|gap| gap.to));
        ink.extend(begins.zip(ends));
    }
    edges.retain(|(x, _)| !is_near(starts, *x, tolerance));
    crate::sort::by(&mut ink, |a, b| a.0.total_cmp(&b.0));
    let mut furthest = f64::NEG_INFINITY;
    for (_, end) in &mut ink {
        furthest = furthest.max(*end);
        *end = furthest;
    }
    let mut found = recurring(edges, tolerance);
    found.retain(|x| {
        let before = ink.partition_point(|(start, _)| *start < x - tolerance);
        let reached = before.checked_sub(1).and_then(|last| ink.get(last));
        reached.is_none_or(|(_, end)| *end <= x + tolerance)
    });
    found
}

/// One run of rows as a table, or `None` when its columns do not recur or
/// look like a page's; `draws_spaces` where its page draws the spaces between words.
fn aligned_table(
    run: Vec<Vec<Fragment>>,
    flat: &[&TextChar],
    line_of: &[LineOf],
    em: f64,
    draws_spaces: bool,
) -> Option<(InferredTable, Shape)> {
    let total: usize = run.iter().flatten().map(|f| f.chars.len()).sum();
    let rtl_chars: usize = run
        .iter()
        .flatten()
        .filter(|f| f.rtl)
        .map(|f| f.chars.len())
        .sum();
    let right_to_left = rtl_chars * 2 > total;
    // A column's edge: where its fragments start in reading order.
    let edge = |f: &Fragment| if right_to_left { f.x1 } else { f.x0 };
    let tolerance = ALIGNED_EDGE_EMS * em;
    let edges = run
        .iter()
        .enumerate()
        .flat_map(|(r, row)| row.iter().map(move |f| (edge(f), r)))
        .collect();
    let mut starts = recurring(edges, tolerance);
    let mut run = run;
    if draws_spaces && starts.len() > 1 {
        starts.extend(close_starts(&run, &starts, right_to_left, tolerance));
        crate::sort::by(&mut starts, f64::total_cmp);
        let cuts = |gap: &Gap| is_near(&starts, gap.edge(right_to_left), tolerance);
        for row in &mut run {
            let fragments = std::mem::take(row).into_iter();
            row.extend(fragments.flat_map(|f| f.cut(flat, cuts)));
        }
    }
    if starts.len() < 2 {
        return None;
    }
    // Reading order of the columns: left to right, or right to left.
    if right_to_left {
        starts.reverse();
    }
    // A binary search: starts ascend left to right, and descend right to
    // left.
    let column_of = |f: &Fragment| -> usize {
        let e = edge(f);
        let after = if right_to_left {
            starts.partition_point(|s| *s >= e - tolerance)
        } else {
            starts.partition_point(|s| *s <= e + tolerance)
        };
        after.saturating_sub(1)
    };
    let columns = starts.len();
    let mut widths: Vec<Vec<f64>> = vec![Vec::new(); columns];
    let mut grid: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    let mut bands: Vec<(f64, f64)> = Vec::with_capacity(run.len());
    for (r, row) in run.iter().enumerate() {
        let top = row.iter().map(|f| f.y1).fold(f64::NEG_INFINITY, f64::max);
        let bottom = row.iter().map(|f| f.y0).fold(f64::INFINITY, f64::min);
        bands.push((bottom, top));
        for f in row {
            let c = column_of(f);
            if let Some(w) = widths.get_mut(c) {
                w.push(f.x1 - f.x0);
            }
            grid.entry((r, c))
                .or_default()
                .extend(f.chars.iter().copied());
        }
    }
    // Text in fewer than one cell in four is not a table, checked before any
    // cell is made, as for a lattice.
    let slots = run.len().checked_mul(columns)?;
    if grid.len().saturating_mul(LATTICE_TEXT_SHARE) < slots {
        return None;
    }
    // Prose set in columns is not a table.
    let mut wide = 0usize;
    for w in &mut widths {
        crate::sort::by(w, f64::total_cmp);
        if w.get(w.len() / 2)
            .is_some_and(|m| *m >= crate::reading_order::COLUMN_MIN_WIDTH_EMS * em)
        {
            wide += 1;
        }
    }
    if wide > 1 {
        return None;
    }
    let rows = run.len();
    let left = run
        .iter()
        .flatten()
        .map(|f| f.x0)
        .fold(f64::INFINITY, f64::min);
    let right = run
        .iter()
        .flatten()
        .map(|f| f.x1)
        .fold(f64::NEG_INFINITY, f64::max);
    let low = bands.iter().map(|b| b.0).fold(f64::INFINITY, f64::min);
    let high = bands.iter().map(|b| b.1).fold(f64::NEG_INFINITY, f64::max);
    // Column extents in page terms: from a column's start to the next's.
    let mut bounds_x: Vec<f64> = starts.clone();
    crate::sort::by(&mut bounds_x, f64::total_cmp);
    let mut permutation = Vec::new();
    let mut cells = Vec::with_capacity(rows * columns);
    for r in 0..rows {
        for c in 0..columns {
            let mut chars = grid.remove(&(r, c)).unwrap_or_default();
            order_cell(&mut chars, line_of);
            permutation.extend(chars.iter().copied());
            let held: Vec<TextChar> = chars
                .iter()
                .filter_map(|i| flat.get(*i).map(|ch| (*ch).clone()))
                .collect();
            // The page column this reading column is.
            let page_column = if right_to_left { columns - 1 - c } else { c };
            let x0 = if page_column == 0 {
                left
            } else {
                bounds_x.get(page_column).copied().unwrap_or(left)
            };
            let x1 = bounds_x.get(page_column + 1).copied().unwrap_or(right);
            let (y0, y1) = bands.get(r).copied().unwrap_or((low, high));
            cells.push(InferredCell {
                row: r,
                column: c,
                row_span: 1,
                col_span: 1,
                text: held.iter().map(|ch| ch.text.as_str()).collect(),
                chars: held,
                line_starts: line_starts(&chars, line_of),
                tables: Vec::new(),
                quad: rect(x0, y0, x1, y1),
            });
        }
    }
    let table = InferredTable {
        rows,
        columns,
        cells,
        right_to_left,
        bounds: rect(left, low, right, high),
        evidence: TableEvidence::Aligned,
        header: if rows < 2 {
            HeaderEvidence::None
        } else {
            HeaderEvidence::FirstRow
        },
        permutation,
        warnings: vec![TableWarning::NoRules],
    };
    let shape = Shape {
        edges: bounds_x,
        rows: Vec::new(),
    };
    Some((table, shape))
}

/// For each column of a table, the first row at which it is free again — a
/// segment tree with range assignment, so placing a cell and asking where the
/// next free column is are each a logarithm in the columns.
struct Occupancy {
    n: usize,
    /// Per node: the least and the greatest value under it, and a pending
    /// assignment to push down.
    low: Vec<usize>,
    high: Vec<usize>,
    pending: Vec<Option<usize>>,
}

impl Occupancy {
    fn new(n: usize) -> Occupancy {
        let size = 4 * n.max(1);
        Occupancy {
            n: n.max(1),
            low: vec![0; size],
            high: vec![0; size],
            pending: vec![None; size],
        }
    }

    fn apply(&mut self, node: usize, value: usize) {
        if let (Some(l), Some(h), Some(p)) = (
            self.low.get_mut(node),
            self.high.get_mut(node),
            self.pending.get_mut(node),
        ) {
            *l = value;
            *h = value;
            *p = Some(value);
        }
    }

    fn push(&mut self, node: usize) {
        if let Some(value) = self.pending.get_mut(node).and_then(Option::take) {
            self.apply(2 * node, value);
            self.apply(2 * node + 1, value);
        }
    }

    fn pull(&mut self, node: usize) {
        let at = |values: &[usize], i: usize| values.get(i).copied().unwrap_or(0);
        let low = at(&self.low, 2 * node).min(at(&self.low, 2 * node + 1));
        let high = at(&self.high, 2 * node).max(at(&self.high, 2 * node + 1));
        if let Some(l) = self.low.get_mut(node) {
            *l = low;
        }
        if let Some(h) = self.high.get_mut(node) {
            *h = high;
        }
    }

    /// Sets every column in `lo..hi` to `value`.
    fn assign(&mut self, lo: usize, hi: usize, value: usize) {
        self.assign_in(1, 0, self.n, lo, hi.min(self.n), value);
    }

    fn assign_in(
        &mut self,
        node: usize,
        from: usize,
        to: usize,
        lo: usize,
        hi: usize,
        value: usize,
    ) {
        if hi <= from || to <= lo {
            return;
        }
        if lo <= from && to <= hi {
            self.apply(node, value);
            return;
        }
        self.push(node);
        let mid = from + (to - from) / 2;
        self.assign_in(2 * node, from, mid, lo, hi, value);
        self.assign_in(2 * node + 1, mid, to, lo, hi, value);
        self.pull(node);
    }

    /// The greatest value over `lo..hi`.
    fn max(&mut self, lo: usize, hi: usize) -> usize {
        self.max_in(1, 0, self.n, lo, hi.min(self.n))
    }

    fn max_in(&mut self, node: usize, from: usize, to: usize, lo: usize, hi: usize) -> usize {
        if hi <= from || to <= lo {
            return 0;
        }
        if lo <= from && to <= hi {
            return self.high.get(node).copied().unwrap_or(0);
        }
        self.push(node);
        let mid = from + (to - from) / 2;
        self.max_in(2 * node, from, mid, lo, hi)
            .max(self.max_in(2 * node + 1, mid, to, lo, hi))
    }

    /// The first column at or after `from` that is free at `row`.
    fn first_free(&mut self, from: usize, row: usize) -> Option<usize> {
        self.first_in(1, 0, self.n, from, row)
    }

    fn first_in(
        &mut self,
        node: usize,
        lo: usize,
        hi: usize,
        from: usize,
        row: usize,
    ) -> Option<usize> {
        if hi <= from || self.low.get(node).copied().unwrap_or(0) > row {
            return None;
        }
        if hi - lo == 1 {
            return Some(lo);
        }
        self.push(node);
        let mid = lo + (hi - lo) / 2;
        self.first_in(2 * node, lo, mid, from, row)
            .or_else(|| self.first_in(2 * node + 1, mid, hi, from, row))
    }
}

#[cfg(test)]
mod tests {
    use super::{highest_under, read_before, Centres, Occupancy};

    /// What a frame holds, by the sorted centres, against asking every
    /// character: points on a coarse grid so that edges are hit exactly, a
    /// few with no centre, and frames of every shape including inverted and
    /// not-a-number ones, which hold nothing.
    #[test]
    fn a_frame_holds_what_asking_every_centre_says_it_does() {
        let mut state = 11u64;
        let mut next = |modulo: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % modulo
        };
        let points: Vec<Option<(f64, f64)>> = (0..400)
            .map(|_| {
                let (x, y) = (next(40) as f64, next(40) as f64);
                (next(17) != 0).then_some((x, y))
            })
            .collect();
        let centres = Centres::at(points.clone());
        let mut frames: Vec<(f64, f64, f64, f64)> = (0..300)
            .map(|_| {
                let (x, y) = (next(44) as f64 - 2.0, next(44) as f64 - 2.0);
                (x, y, x + next(12) as f64, y + next(12) as f64)
            })
            .collect();
        frames.push((10.0, 10.0, 5.0, 20.0));
        frames.push((f64::NAN, 0.0, 40.0, 40.0));
        frames.push((0.0, 0.0, 40.0, f64::NAN));
        for frame in frames {
            let (a, b, c, d) = frame;
            let mut expect: Vec<usize> = points
                .iter()
                .enumerate()
                .filter(|(_, p)| p.is_some_and(|(x, y)| x >= a && x <= c && y >= b && y <= d))
                .map(|(at, _)| at)
                .collect();
            let mut got = centres.held(frame);
            expect.sort_unstable();
            got.sort_unstable();
            assert_eq!(got, expect, "{frame:?}");
        }
    }

    /// What stands under a table, by the sweep, against asking every mark: on
    /// a coarse grid, so that edges and feet are hit exactly, with marks of no
    /// width and one of no height there is, which stand under nothing.
    #[test]
    fn what_stands_under_a_table_is_what_asking_every_mark_says() {
        let mut state = 5u64;
        let mut next = |modulo: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % modulo
        };
        let mut boxes = |count: usize, wide: u64, least: u64| -> Vec<(f64, f64, f64, f64)> {
            (0..count)
                .map(|_| {
                    let (x, y) = (next(40) as f64, next(40) as f64);
                    (
                        x,
                        y,
                        x + (least + next(wide)) as f64,
                        y + 1.0 + next(6) as f64,
                    )
                })
                .collect()
        };
        for count in [0, 1, 3, 40, 200] {
            let mut marks = boxes(count, 9, 0);
            marks.push((0.0, f64::NAN, 60.0, 1.0));
            let tables = boxes(60, 20, 1);
            let expect: Vec<Option<f64>> = tables
                .iter()
                .map(|(x0, y0, x1, _)| {
                    let under = marks
                        .iter()
                        .filter(|(a, b, c, d)| a < c && (b + d) / 2.0 < *y0 && a < x1 && c > x0);
                    under.map(|mark| mark.3).max_by(f64::total_cmp)
                })
                .collect();
            assert_eq!(highest_under(&tables, &marks), expect, "{count} marks");
        }
    }

    /// Which table in its cell a character is read before, by the sweep,
    /// against asking every table: ones that lie apart, side by side and one
    /// under another, some starting at one place, and lines above, between,
    /// beside and under them, at their very tops and feet too.
    #[test]
    fn what_a_character_is_read_before_is_what_asking_every_table_says() {
        let mut state = 3u64;
        let mut next = |modulo: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % modulo
        };
        for count in [0usize, 1, 2, 7, 25] {
            // One table to a slot of a five by five grid, so that none lies
            // over another: ten apart, and up to nine across and down.
            let mut tables: Vec<(f64, f64, f64)> = (0..count)
                .map(|slot| {
                    let (x, y) = ((slot % 5 * 10) as f64, (slot / 5 * 10) as f64);
                    let foot = y + next(3) as f64;
                    (foot + 1.0 + next(6) as f64, foot, x + next(3) as f64)
                })
                .collect();
            tables.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.2.total_cmp(&b.2)));
            let lines: Vec<(f64, Vec<f64>)> = (0..80)
                .map(|_| {
                    let along = (0..6).map(|_| next(55) as f64 - 2.0).collect();
                    (next(110) as f64 / 2.0 - 2.0, along)
                })
                .collect();
            let asked = |middle: f64, x: f64| {
                let level = tables.iter().enumerate().filter(|(_, (top, foot, start))| {
                    *top >= middle && *foot < middle && *start >= x
                });
                let next = level.min_by(|a, b| a.1 .2.total_cmp(&b.1 .2).then(a.0.cmp(&b.0)));
                let under = tables.iter().position(|(top, _, _)| *top < middle);
                next.map_or(under.unwrap_or(tables.len()), |(at, _)| at)
            };
            let expect: Vec<Vec<usize>> = lines
                .iter()
                .map(|(middle, along)| along.iter().map(|x| asked(*middle, *x)).collect())
                .collect();
            assert_eq!(read_before(&lines, &tables), expect, "{count} tables");
        }
    }

    /// The segment tree, against the plain array it stands for.
    #[test]
    fn the_occupancy_tree_is_the_array_it_stands_for() {
        let n = 37;
        let mut tree = Occupancy::new(n);
        let mut plain = vec![0usize; n];
        let mut state = 7u64;
        for step in 0..2_000 {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            let a = (state >> 33) as usize % n;
            let b = a + 1 + (state >> 45) as usize % (n - a);
            let value = (state >> 20) as usize % 9;
            match step % 3 {
                0 => {
                    tree.assign(a, b, value);
                    for v in plain.iter_mut().take(b).skip(a) {
                        *v = value;
                    }
                }
                1 => {
                    let expect = plain[a..b].iter().copied().max().unwrap_or(0);
                    assert_eq!(tree.max(a, b), expect, "max {a}..{b}");
                }
                _ => {
                    let expect = (a..n).find(|c| plain[*c] <= value);
                    assert_eq!(
                        tree.first_free(a, value),
                        expect,
                        "first free from {a} at {value}"
                    );
                }
            }
        }
    }
}
