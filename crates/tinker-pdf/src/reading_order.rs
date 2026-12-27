//! Reading order, named: the content stream's, the structure tree's, and one
//! this engine **infers** from geometry for a page that states none.
//!
//! [`crate::Page::text`] reports a page in the order its content stream drew
//! it — `TextDevice` sorts nothing, and the facade sorts only within a line
//! holding a right-to-left character (ruling 14). A tagged page states its
//! own order in its structure tree (14.8), which [`crate::Page::structured_text`]
//! joins. An untagged page states nothing, and a two-column page whose
//! producer wrote line by line across both columns reads interleaved.
//!
//! [`crate::Page::text_in`] names the three, and [`ReadingOrder::Inferred`] is
//! the one this module adds: columns found from the whitespace between lines,
//! blocks ordered top to bottom inside a column, a block that crosses a column
//! boundary placed before the columns under it; running heads, running feet
//! and page numbers found by their recurring on the pages around this one,
//! set aside first and last with their roles; footnotes — small text at
//! the foot of a column, under a separator rule or opening with a raised
//! marker — read after the body in the order of their reference marks; and
//! ruled tables, found first by [`crate::Page::inferred_tables`]'s inference
//! and each read as one [`Role::Table`] block where it stands
//! ([`InferenceWarning::TableSuspected`]), so its cells are read whole and its
//! own columns are never taken for the page's. A page that is mostly table, or
//! mostly vertical or rotated lines, is declined rather than guessed at.
//! [`crate::Page::regions`] answers the same inference as places — bands,
//! columns, furniture, notes, tables and unplaced blocks, each a rectangle
//! holding blocks of the order, and the images the page draws, each placed in
//! the band and column its box falls in — read off the order in one pass, so
//! the two cannot disagree ([`PageRegions`]).
//! Design: `docs/design/reading-order.md`.
//!
//! # The label is a type
//!
//! A wrong inference is not a crash and not a warning: it is a page read in an
//! order a person would not read it, silently. So the inferred answer is an
//! [`InferredOrder`] — never a [`TextPage`], never the default, and never
//! merged into what [`crate::Page::text`] returns — and it carries
//! [`InferredOrder::permutation`], the stream position of every character it
//! placed, so a caller who finds it wrong has the stream order one index
//! lookup away. Nothing that reads a page without asking — search, selection,
//! redaction, the structured view — can see an inference exist.
//!
//! A guess is never preferred to a statement: on a page whose document carries
//! a structure tree, [`crate::Page::text_in`] with [`ReadingOrder::Inferred`]
//! answers with the tree's order, labelled [`OrderedText::Stated`], and
//! [`crate::Page::inferred_order`] declines ([`DeclineReason::TreePresent`]).
//! [`InferenceOptions::hide_structure`] is the one way past that, and it
//! exists so the inference can be **measured** against the tree it hid.
//!
//! # Every threshold is a constant
//!
//! In ems of the page's median line size, so a page set at 7 pt and one at
//! 12 pt meet the same rule, and each is named once below. Nothing here needs
//! a transcendental, so the same page gives the same order on every target
//! (ruling 4).
//!
//! # A page, read down its columns
//!
//! The program that made this one drew it line by line, across both:
//!
//! ```
//! # let left = [
//! #     "Rates for water are due in",
//! #     "March. Who pays later has",
//! #     "a tenth more to pay, and",
//! #     "is told so by a letter.",
//! # ];
//! # let right = [
//! #     "The office is open from",
//! #     "nine to twelve. In August",
//! #     "it is closed, and a letter",
//! #     "is answered in September.",
//! # ];
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     for (row, (left, right)) in left.iter().zip(right).enumerate() {
//! #         let y = 160.0 - 14.0 * row as f64;
//! #         page.text(b"F1", 10.0, 20.0, y, left);
//! #         page.text(b"F1", 10.0, 170.0, y, right);
//! #     }
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::reading_order::{InferenceOptions, InferredOrder};
//!
//! let page = document.page(0).ok_or("a page")?;
//! let order: InferredOrder = page.inferred_order(&InferenceOptions::default());
//! assert_eq!(order.columns, 2);
//! let text = order.plain_text();
//! let after = |line: &str| text.lines().skip_while(|one| *one != line).nth(1).map(str::to_owned);
//! assert_eq!(after("March. Who pays later has").as_deref(), Some("a tenth more to pay, and"));
//! // Every letter is there, and some stand elsewhere than they were drawn.
//! assert_eq!(order.chars().len(), order.permutation.len());
//! assert!(order.moved() > 0 && order.declined().is_none());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A caller who has documents of every sort asks for an order, and is told
//! which one it got. What a document says of itself is never guessed at:
//!
//! ```
//! # let markup = r#"<!DOCTYPE html><html lang="en">
//! # <body><h1>Rates</h1><p>Water is 31.20.</p></body></html>"#;
//! # let document = tinker_pdf::Document::open(markup.as_bytes())?;
//! # let left = [
//! #     "Rates for water are due in",
//! #     "March. Who pays later has",
//! #     "a tenth more to pay, and",
//! #     "is told so by a letter.",
//! # ];
//! # let right = [
//! #     "The office is open from",
//! #     "nine to twelve. In August",
//! #     "it is closed, and a letter",
//! #     "is answered in September.",
//! # ];
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     for (row, (left, right)) in left.iter().zip(right).enumerate() {
//! #         let y = 160.0 - 14.0 * row as f64;
//! #         page.text(b"F1", 10.0, 20.0, y, left);
//! #         page.text(b"F1", 10.0, 170.0, y, right);
//! #     }
//! # });
//! # let untagged = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::reading_order::{OrderedText, ReadingOrder};
//!
//! let read = |document: &tinker_pdf::Document| -> Option<OrderedText> {
//!     document.page(0)?.text_in(ReadingOrder::Inferred)
//! };
//! let text = read(&untagged).ok_or("a page")?;
//! assert_eq!(text.order(), ReadingOrder::Inferred);
//! assert!(text.plain_text().starts_with("Rates for water are due in\nMarch."));
//! assert_eq!(read(&document).map(|text| text.order()), Some(ReadingOrder::Stated));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! And one who measures how good the guess is against what the document says,
//! has it guess all the same:
//!
//! ```
//! # let markup = r#"<!DOCTYPE html><html lang="en">
//! # <body><h1>Rates</h1><p>Water is 31.20.</p></body></html>"#;
//! # let document = tinker_pdf::Document::open(markup.as_bytes())?;
//! use tinker_pdf::reading_order::{DeclineReason, InferenceOptions, InferenceWarning};
//!
//! let page = document.page(0).ok_or("a page")?;
//! let order = page.inferred_order(&InferenceOptions::default());
//! assert_eq!(order.declined(), Some(DeclineReason::TreePresent));
//! let order = page.inferred_order(&InferenceOptions { hide_structure: true });
//! assert_eq!(order.declined(), None);
//! assert!(order.warnings.contains(&InferenceWarning::TreePresent));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What a page repeats
//!
//! The text of a document without what stands at the top and at the foot of all
//! of its pages:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 8.0, 20.0, 184.0, "The water board");
//! #     page.text(b"F1", 10.0, 20.0, 140.0, "Rates are due in March.");
//! #     page.text(b"F1", 10.0, 20.0, 126.0, "They are paid at the office.");
//! #     page.text(b"F1", 8.0, 146.0, 8.0, "1");
//! # });
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 8.0, 20.0, 184.0, "The water board");
//! #     page.text(b"F1", 10.0, 20.0, 140.0, "Appeals are heard in April.");
//! #     page.text(b"F1", 10.0, 20.0, 126.0, "Who appeals is to be there.");
//! #     page.text(b"F1", 8.0, 146.0, 8.0, "2");
//! # });
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 8.0, 20.0, 184.0, "The water board");
//! #     page.text(b"F1", 10.0, 20.0, 140.0, "The office is closed in August.");
//! #     page.text(b"F1", 10.0, 20.0, 126.0, "It opens on the first of September.");
//! #     page.text(b"F1", 8.0, 146.0, 8.0, "3");
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::reading_order::{InferenceOptions, InferredBlock, InferredPages, Role};
//!
//! let pages: InferredPages = document.inferred_pages(0..3, &InferenceOptions::default());
//! let mut body = Vec::new();
//! for (_, order) in pages {
//!     let own = order.blocks.into_iter().filter(|block: &InferredBlock| block.role == Role::Body);
//!     body.extend(own.flat_map(|block| block.lines).map(|line| line.text));
//! }
//! assert_eq!(body.len(), 6);
//! assert!(!body.iter().any(|line| line == "The water board" || line == "2"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! For one page it reads the margins of those around it, as far as the window
//! goes:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 8.0, 20.0, 184.0, "The water board");
//! #     page.text(b"F1", 10.0, 20.0, 140.0, "Rates are due in March.");
//! #     page.text(b"F1", 10.0, 20.0, 126.0, "They are paid at the office.");
//! #     page.text(b"F1", 8.0, 146.0, 8.0, "1");
//! # });
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 8.0, 20.0, 184.0, "The water board");
//! #     page.text(b"F1", 10.0, 20.0, 140.0, "Appeals are heard in April.");
//! #     page.text(b"F1", 10.0, 20.0, 126.0, "Who appeals is to be there.");
//! #     page.text(b"F1", 8.0, 146.0, 8.0, "2");
//! # });
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 8.0, 20.0, 184.0, "The water board");
//! #     page.text(b"F1", 10.0, 20.0, 140.0, "The office is closed in August.");
//! #     page.text(b"F1", 10.0, 20.0, 126.0, "It opens on the first of September.");
//! #     page.text(b"F1", 8.0, 146.0, 8.0, "3");
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::reading_order::{InferenceOptions, Role, RUNNING_REPEATS, RUNNING_WINDOW};
//!
//! let options = InferenceOptions::default();
//! let order = document.inferred_order(1, &options).ok_or("a page")?;
//! let roles: Vec<Role> = order.blocks.iter().map(|block| block.role).collect();
//! assert_eq!(roles, [Role::RunningHead, Role::Body, Role::PageNumber]);
//! // Its head is on as many others as it takes to be one.
//! assert_eq!(document.page_count() as usize, 1 + RUNNING_REPEATS);
//!
//! let (orders, stats) = document.inferred_orders_counted(1..2, &options);
//! assert_eq!((orders.len(), stats.pages_interpreted), (1, 3));
//! assert!(stats.pages_interpreted <= u64::from(RUNNING_WINDOW) + 1);
//! assert_eq!(document.inferred_orders(0..3, &options).len(), 3);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # The parts of a page
//!
//! Where its columns are, for a reader that shows one after another on a small
//! screen:
//!
//! ```
//! # let left = [
//! #     "Rates for water are due in",
//! #     "March. Who pays later has",
//! #     "a tenth more to pay, and",
//! #     "is told so by a letter.",
//! # ];
//! # let right = [
//! #     "The office is open from",
//! #     "nine to twelve. In August",
//! #     "it is closed, and a letter",
//! #     "is answered in September.",
//! # ];
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     for (row, (left, right)) in left.iter().zip(right).enumerate() {
//! #         let y = 160.0 - 14.0 * row as f64;
//! #         page.text(b"F1", 10.0, 20.0, y, left);
//! #         page.text(b"F1", 10.0, 170.0, y, right);
//! #     }
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::reading_order::{
//!     InferenceOptions, PageRegions, Region, RegionItem, RegionRole,
//! };
//!
//! let page = document.page(0).ok_or("a page")?;
//! let parts: PageRegions = page.regions(&InferenceOptions::default());
//! let columns = parts.regions.iter().filter(|one: &&Region| one.role == RegionRole::Column);
//! let first_line = |column: &Region| match column.content[0] {
//!     RegionItem::Block(at) => parts.order.blocks[at].lines[0].text.clone(),
//!     RegionItem::Region(_) => String::new(),
//! };
//! let first_lines: Vec<String> = columns.map(first_line).collect();
//! assert_eq!(first_lines, ["Rates for water are due in", "The office is open from"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What an order is told by
//!
//! Text of ten points in two columns, each line of twelve letters m:
//!
//! ```
//! # let inferred = |draw: &dyn Fn(&mut tinker_pdf_cos::PageBuilder)| {
//! #     let mut builder = tinker_pdf::DocumentBuilder::new();
//! #     builder.add_base_font(b"F1", b"Helvetica");
//! #     builder.add_page(420.0, 400.0, |page| draw(page));
//! #     let document = tinker_pdf::Document::open(builder.finish()).expect("it opens");
//! #     let page = document.page(0).expect("a page");
//! #     page.inferred_order(&tinker_pdf::reading_order::InferenceOptions::default())
//! # };
//! # let columns = |gap: f64, letters: usize, crossed: usize, rows: usize| {
//! #     let order = inferred(&|page| {
//! #         for row in 0..rows {
//! #             let y = 340.0 - 14.0 * row as f64;
//! #             let across = "m".repeat(if row < crossed { 40 } else { 12 });
//! #             page.text(b"F1", 10.0, 20.0, y, &across);
//! #             if row >= crossed {
//! #                 let x = 20.0 + 12.0 * 8.33 + 10.0 * gap;
//! #                 page.text(b"F1", 10.0, x, y, &"m".repeat(letters));
//! #             }
//! #         }
//! #     });
//! #     order.columns
//! # };
//! use tinker_pdf::reading_order::{COLUMN_FREE_SHARE, COLUMN_GAP_EMS};
//! use tinker_pdf::reading_order::{COLUMN_MIN_WIDTH_EMS, MIN_COLUMN_LINES};
//!
//! // `columns` is how many are found: with a gap of so many ems, so many letters on a line of the
//! // second, so many lines across both over them, and so many lines in all.
//! assert_eq!(columns(1.2 * COLUMN_GAP_EMS, 12, 0, 10), 2);
//! assert_eq!(columns(0.8 * COLUMN_GAP_EMS, 12, 0, 10), 1);
//! // A letter is five sixths of an em.
//! let narrowest = (COLUMN_MIN_WIDTH_EMS * 1.2) as usize;
//! assert_eq!([narrowest + 1, narrowest - 1].map(|letters| columns(2.0, letters, 0, 10)), [2, 1]);
//! let crossed = |share: f64| columns(2.0, 12, (20.0 * share) as usize, 20);
//! assert_eq!([crossed(0.9 - COLUMN_FREE_SHARE), crossed(1.2 - COLUMN_FREE_SHARE)], [2, 1]);
//! assert_eq!(columns(2.0, 12, 0, MIN_COLUMN_LINES / 2), 1);
//! ```
//!
//! Two lines of ten points are of one block, or of two, by how far apart they
//! are and how large the second one is; and of two that stand beside each other
//! the one that was drawn first is the first, unless the other is higher:
//!
//! ```
//! # let inferred = |draw: &dyn Fn(&mut tinker_pdf_cos::PageBuilder)| {
//! #     let mut builder = tinker_pdf::DocumentBuilder::new();
//! #     builder.add_base_font(b"F1", b"Helvetica");
//! #     builder.add_page(420.0, 400.0, |page| draw(page));
//! #     let document = tinker_pdf::Document::open(builder.finish()).expect("it opens");
//! #     let page = document.page(0).expect("a page");
//! #     page.inferred_order(&tinker_pdf::reading_order::InferenceOptions::default())
//! # };
//! # let blocks = |lines: f64, size: f64| {
//! #     let order = inferred(&|page| {
//! #         page.text(b"F1", 10.0, 20.0, 300.0, "Water is 31.20.");
//! #         page.text(b"F1", size, 20.0, 290.0 - 10.0 * lines, "Waste is 12.00.");
//! #     });
//! #     order.blocks.len()
//! # };
//! # let first = |ems: f64| {
//! #     let order = inferred(&|page| {
//! #         page.text(b"F1", 10.0, 300.0, 300.0, "first");
//! #         page.text(b"F1", 10.0, 20.0, 300.0 + 10.0 * ems, "second");
//! #     });
//! #     order.blocks[0].lines[0].text.clone()
//! # };
//! use tinker_pdf::reading_order::{BLOCK_GAP_LINES, BLOCK_SIZE_RATIO, ROW_TOLERANCE_EMS};
//!
//! // `blocks` is how many there are of two lines with so many of their heights between them, the
//! // second of so many points and the first of ten.
//! assert_eq!([0.8, 1.6].map(|times| blocks(times * BLOCK_GAP_LINES, 10.0)), [1, 2]);
//! assert_eq!([1.05, 0.9].map(|times| blocks(1.2, times * 10.0 * BLOCK_SIZE_RATIO)), [1, 2]);
//! // `first` is what is read first of two, the second of them drawn so many ems higher.
//! assert_eq!(first(0.8 * ROW_TOLERANCE_EMS), "first");
//! assert_eq!(first(1.6 * ROW_TOLERANCE_EMS), "second");
//! ```
//!
//! A note at the foot of a page is smaller than what it is a note to, and it
//! begins with a raised mark or stands under a rule of some length:
//!
//! ```
//! # let inferred = |draw: &dyn Fn(&mut tinker_pdf_cos::PageBuilder)| {
//! #     let mut builder = tinker_pdf::DocumentBuilder::new();
//! #     builder.add_base_font(b"F1", b"Helvetica");
//! #     builder.add_page(420.0, 400.0, |page| draw(page));
//! #     let document = tinker_pdf::Document::open(builder.finish()).expect("it opens");
//! #     let page = document.page(0).expect("a page");
//! #     page.inferred_order(&tinker_pdf::reading_order::InferenceOptions::default())
//! # };
//! # let is_note = |size: f64, raise: f64, rule: f64| {
//! #     let order = inferred(&|page| {
//! #         for row in 0..10 {
//! #             let y = 360.0 - 14.0 * f64::from(row);
//! #             let line = "Who pays later than in March has a tenth more to pay, \
//! #             and is told so by a letter";
//! #             page.text(b"F1", 10.0, 20.0, y, line);
//! #         }
//! #         let mut foot = format!("0.5 w 20 80 m {} 80 l S ", 20.0 + 380.0 * rule);
//! #         foot += &format!("BT /F1 6 Tf {} Ts 20 60 Td (1) Tj ", 10.0 * size * raise);
//! #         foot += &format!("0 Ts /F1 {} Tf (By a ruling of the board.) Tj ET", 10.0 * size);
//! #         page.raw(foot.as_bytes());
//! #     });
//! #     order
//! #         .blocks
//! #         .iter()
//! #         .any(|block| block.role == tinker_pdf::reading_order::Role::Footnote)
//! # };
//! use tinker_pdf::reading_order::{FOOTNOTE_SIZE_RATIO, MARGIN_BAND, RAISE_EMS, SEPARATOR_SHARE};
//!
//! // `is_note` is whether one of so much of the text's size is found to be one, its mark so many
//! // ems raised and the rule over it of so much of the column's width.
//! assert!(is_note(0.8, 0.4, 0.0) && is_note(0.8, 0.0, 0.5));
//! assert!(!is_note(1.1 * FOOTNOTE_SIZE_RATIO, 0.4, 0.5));
//! assert!(!is_note(0.8, 0.5 * RAISE_EMS, 0.0));
//! assert!(!is_note(0.8, 0.0, 0.5 * SEPARATOR_SHARE));
//! // It stands higher than where a page's number would be looked for.
//! assert!(60.0 > MARGIN_BAND * 400.0);
//! ```

use std::collections::BTreeMap;
use std::sync::Arc;

use tinker_pdf_content::{Quad, Rgb, TextChar, TextLine, TextPage, WritingMode};
use tinker_pdf_cos::CosDocument;

use crate::observe::Observed;
use crate::stats::{self, Counter, Stats, Work};
use crate::structure::StructuredText;
use crate::tables::{TableEvidence, TableRule};
use crate::{Document, Page};

/// The narrowest vertical whitespace gap that can separate two columns, in
/// ems of the page's median line size.
///
/// **Four fifths of an em, not the design's one and a half**, and the
/// evidence is two producers' defaults. `css-multicol-1` §4.1 makes
/// `column-gap: normal` 1em, and the EPUB path lays it out so; LaTeX's
/// `\columnsep` is 10 pt in a 10 pt document. A justified column ends exactly
/// at its edge, so the whitespace between two such columns is the gap itself,
/// and at 1.5 em both read as one column, interleaved — the failure the
/// inference exists to undo (`a_two_column_book_reads_down_its_columns`). One
/// em exactly would be a threshold met to the last bit of a sum of advances,
/// so the rule sits a fifth below it. A word space is a quarter to a third of
/// an em, and a gap must also be free of text over [`COLUMN_FREE_SHARE`] of the
/// body's height, which no run of word spaces is.
pub const COLUMN_GAP_EMS: f64 = 0.8;

/// The share of the body's height a column gap must be free of text over.
///
/// A gap crossed by lines over more than the rest — `1 - 0.6` of the height —
/// is a page whose text runs across it, which is one column. A full-width
/// heading over two columns crosses the gap for a line or two and leaves it.
pub const COLUMN_FREE_SHARE: f64 = 0.6;

/// The narrowest a column of text may be, in ems, on either side of a gap.
///
/// A column of prose is set to a measure of a dozen ems and more; a column
/// of short labels beside their values is a few, and reading every label
/// before any value is the one order nobody wants. So a gap whose text on
/// either side is narrower than this separates nothing, and the near miss is
/// named. Not in the design, which did not meet the form; added with
/// `labels_beside_their_values_are_one_column` beside it.
pub const COLUMN_MIN_WIDTH_EMS: f64 = 8.0;

/// How far apart, in ems, the tops of two blocks may be and still be one row,
/// read in the order the content stream drew them.
///
/// Two cells of a table row, two labels on one baseline, and the halves of a
/// line a producer drew in two pieces all sit at one height, and the stream's
/// order between them is the only evidence there is about which comes first.
pub const ROW_TOLERANCE_EMS: f64 = 0.25;

/// The vertical gap, in line heights, past which two lines are two blocks.
///
/// `TextDevice`'s own rule (1.5), applied again after columns are found,
/// because a block of the content stream may hold lines of two columns.
pub const BLOCK_GAP_LINES: f64 = 1.5;

/// The ratio of line sizes past which two adjacent lines are two blocks: a
/// heading over its paragraph, a footnote under its body.
pub const BLOCK_SIZE_RATIO: f64 = 0.9;

/// Fewer horizontal lines than this and a page's columns are not looked for.
///
/// Two lines side by side are a column gap by the arithmetic and a label and
/// its value by any reading, and there is no third line to say which.
pub const MIN_COLUMN_LINES: usize = 3;

/// The share of the page's height, at its top and at its foot, in which a
/// running head, a running foot or a page number is looked for (the design's
/// twelve per cent).
///
/// A line is in a band when the whole of it is; the first line of a body that
/// starts high on the page and runs on below the band is body by that rule,
/// because the block it begins is not a margin block.
pub const MARGIN_BAND: f64 = 0.12;

/// How many pages around a page are read for evidence that a margin line
/// recurs: up to half before it and half after, fewer at either end of the
/// document.
///
/// The design's K, taken around the page rather than from the front of the
/// document: a running head names the chapter it is in, and page 300's is not
/// on pages 1 to 16. Bounded, so an inferred order costs at most this many
/// other pages' text, whatever the document's length.
pub const RUNNING_WINDOW: u32 = 16;

/// On how many other pages a margin line must recur, at the same place to
/// within an em, to be a running head or foot.
///
/// Two, because a recto and a verso head each recur on every other page, and
/// one recurrence is a coincidence as often as a convention.
pub const RUNNING_REPEATS: usize = 2;

/// The largest a footnote's text may be, as a share of the body's median line
/// size (the design's 0.9): a note is set smaller than what it annotates.
pub const FOOTNOTE_SIZE_RATIO: f64 = 0.9;

/// How far above its line's baseline a glyph must stand to be raised — a
/// reference mark, or the marker that opens a note — as a share of the line's
/// size. A superscript is raised a third of an em or so; a fifth keeps an
/// accent's jitter out.
pub const RAISE_EMS: f64 = 0.2;

/// The shortest a footnote separator may be, as a share of the width of the
/// column whose notes it heads (the design's third).
pub const SEPARATOR_SHARE: f64 = 1.0 / 3.0;

/// Which order a caller asks [`crate::Page::text_in`] for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ReadingOrder {
    /// The order the content stream drew the page in: [`crate::Page::text`],
    /// named. The default, as it always has been.
    #[default]
    Stream,
    /// The order the structure tree states (14.8): [`crate::Page::structured_text`].
    /// There is none for an untagged document.
    Stated,
    /// An order this engine inferred from the page's geometry, labelled as
    /// such: [`crate::Page::inferred_order`].
    Inferred,
}

/// How [`crate::Page::inferred_order`] reads the page.
///
/// `Default` is the inference a caller wants: on a page whose document is
/// tagged, it declines in favour of the tree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InferenceOptions {
    /// Infer even where the document carries a structure tree, and read the
    /// page as an untagged reader would — `/Artifact` scopes (14.8.2.2)
    /// extracted as content rather than dropped.
    ///
    /// For **measuring** the inference against the tree it hid, which is the
    /// only third-party statement about reading order there is at scale. The
    /// answer carries [`InferenceWarning::TreePresent`], and its
    /// [`InferredOrder::permutation`] indexes the page read that way, which
    /// holds the artifacts' characters as well as [`crate::Page::text`]'s.
    pub hide_structure: bool,
}

/// A page's text in the order a caller asked for, labelled by which order it
/// is.
#[derive(Clone, Debug)]
#[allow(
    clippy::large_enum_variant,
    reason = "one value a request for a page's text, handed to the caller; boxing a variant \
              would put a box in the public API and save nothing"
)]
pub enum OrderedText {
    /// The content stream's order — [`crate::Page::text`].
    Stream(TextPage),
    /// The structure tree's order — [`crate::Page::structured_text`].
    Stated(StructuredText),
    /// An order inferred from geometry — [`crate::Page::inferred_order`].
    Inferred(InferredOrder),
}

impl OrderedText {
    /// Which order this is: what the answer *is*, which for a request for
    /// [`ReadingOrder::Inferred`] on a tagged page is [`ReadingOrder::Stated`].
    #[must_use]
    pub fn order(&self) -> ReadingOrder {
        match self {
            OrderedText::Stream(_) => ReadingOrder::Stream,
            OrderedText::Stated(_) => ReadingOrder::Stated,
            OrderedText::Inferred(_) => ReadingOrder::Inferred,
        }
    }

    /// The text, one line per line (per run, for the stated order).
    #[must_use]
    pub fn plain_text(&self) -> String {
        match self {
            OrderedText::Stream(page) => page.plain_text(),
            OrderedText::Stated(text) => text.plain_text(),
            OrderedText::Inferred(order) => order.plain_text(),
        }
    }
}

/// What a block of an inferred order is taken to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Role {
    /// The page's body text.
    Body,
    /// Text repeated at the top of the page across pages.
    RunningHead,
    /// Text repeated at the foot of the page across pages.
    RunningFoot,
    /// A numeral alone at the head or foot of the page that counts across
    /// pages.
    PageNumber,
    /// A note set below the body it annotates.
    Footnote,
    /// A ruled table — one of [`crate::Page::inferred_tables`]'s, built from
    /// the page's rules — read as one block where it stands among the
    /// columns: its lines row by row, each row's cells in the table's
    /// direction, each cell's lines top first. Its grid is
    /// [`crate::InferredTable`]'s; see [`InferenceWarning::TableSuspected`].
    Table,
    /// Text the inference could not order: a rotated or vertical line, read
    /// where its stream drew it among the body, and the margin blocks of a
    /// page read with no other page to compare it with.
    Unplaced,
    /// Text an `/Artifact` scope (14.8.2.2) drew, read where its stream drew
    /// it: only on a page inferred with the tree hidden
    /// ([`InferenceOptions::hide_structure`]), since no other reading keeps
    /// what such a scope draws, and never furniture, a table or the body.
    Artifact,
}

/// Why an inference declined to guess at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DeclineReason {
    /// The document carries a structure tree, which states the order; see
    /// [`InferenceOptions::hide_structure`].
    ///
    /// Remedy: read the order that the document states (`Document::structure`),
    /// or ask for it to be passed over with `InferenceOptions::hide_structure`.
    TreePresent,
    /// Most of the page's lines are vertical, which nothing here orders.
    ///
    /// Remedy: take the text in the order that it is drawn in.
    VerticalWriting,
    /// Most of the page's lines run at an angle, which nothing here orders.
    ///
    /// Remedy: turn the page first with `DocumentEditor::rotate_page`, or take
    /// the text in the order that it is drawn in.
    RotatedText,
    /// Most of the page's characters are in ruled tables, whose order is the
    /// tables' — [`crate::Page::inferred_tables`] — and not a reading order's.
    ///
    /// Remedy: read the page's tables (`Page::inferred_tables`).
    Table,
}

/// What an inference had to tolerate, or would not do (ruling 10).
///
/// A page this module inferred an order for and a page it was unsure of are
/// told apart here, by name; there is no probability, because no calibration
/// data exists to make one honest.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum InferenceWarning {
    /// A whitespace gap came within a factor of two of separating columns and
    /// did not: the page was read as one column. `gap` is its width, in units
    /// of default user space.
    ///
    /// Remedy: read the page in parts where it has columns (`Page::text_in`).
    ColumnsAmbiguous {
        /// The near miss's width, in units of default user space.
        gap: f64,
    },
    /// Fewer than [`MIN_COLUMN_LINES`] lines of body text, so no columns were
    /// looked for.
    ///
    /// Remedy: none is needed: so few lines are read as they are drawn.
    PageTooSparse {
        /// How many there were.
        lines: usize,
    },
    /// Lines that run at an angle, placed last as [`Role::Unplaced`].
    ///
    /// Remedy: none is needed for the other lines. Turn the page to have these
    /// in order.
    RotatedText {
        /// How many.
        lines: usize,
    },
    /// Vertical lines, placed last as [`Role::Unplaced`].
    ///
    /// Remedy: none is needed for the other lines. These are read in the order
    /// that they are drawn in.
    VerticalWriting {
        /// How many.
        lines: usize,
    },
    /// Ruled tables were found on the page — [`crate::Page::inferred_tables`]'s,
    /// built from its rules — and each was read as one [`Role::Table`] block:
    /// the sibling inference claimed its characters, and none of them was
    /// looked at for columns, running heads or footnotes. A table found from
    /// aligned text alone ([`crate::TableEvidence::Aligned`]) is not handed
    /// off: nothing the page drew bounds it, and its lines are read as any
    /// other lines are.
    ///
    /// Remedy: read the page's tables (`Page::inferred_tables`).
    TableSuspected {
        /// How many tables.
        tables: usize,
    },
    /// The page has no text at all.
    ///
    /// Remedy: have the page's text recognised, where it is a scan, and brought
    /// in with `ocr::add_text_layer`.
    NoBodyText,
    /// Fewer than [`RUNNING_REPEATS`] other pages with text were within
    /// [`RUNNING_WINDOW`] — a one-page document is the common case — so a block
    /// lying wholly in a margin band could be neither confirmed as nor ruled
    /// out from a running head or foot. Each such block is [`Role::Unplaced`],
    /// where it stands, rather than guessed at either way.
    ///
    /// Remedy: look at the blocks that are unplaced: each may be a running head
    /// or a line of the text.
    NoCrossPageEvidence {
        /// How many other pages with text there were to compare.
        pages: usize,
        /// How many blocks were left unplaced for it.
        blocks: usize,
    },
    /// The document carries a structure tree, and this inference was asked to
    /// hide it ([`InferenceOptions::hide_structure`]): the answer is a
    /// measurement, not a reading.
    ///
    /// Remedy: read the order that the document states (`Document::structure`),
    /// where it is the one that is wanted.
    TreePresent,
    /// The inference declined to guess; the blocks are the stream's, each
    /// [`Role::Unplaced`].
    Declined {
        /// Why.
        reason: DeclineReason,
    },
    /// The page drew more than [`crate::tables::MAX_TABLE_RULES`] images, the most its
    /// interpretation keeps, so [`crate::Page::regions`] places none of them
    /// rather than an arbitrary first part.
    ///
    /// Remedy: none is needed for the text. Read the pictures from
    /// `Page::images`, or raise `reading.max_table_rules`, of
    /// `OpenOptions::limits`, which is how many of them are placed as well.
    TooManyImages {
        /// How many it drew.
        images: usize,
    },
}

/// One block of an inferred order.
#[derive(Clone, Debug)]
pub struct InferredBlock {
    /// What the block is taken to be.
    pub role: Role,
    /// Which band of the page it is in, counted from the top: a block that
    /// crosses a column boundary — a heading over two columns, a paragraph set
    /// across the page between two sets of columns — ends one band and heads
    /// the next. 0 on a page with no such block.
    pub section: usize,
    /// The column it was assigned to within its band, counted in reading order
    /// from 0 — so on a right-to-left page column 0 is the rightmost. `None`
    /// for a block that crosses a column boundary and for one outside the
    /// body.
    pub column: Option<usize>,
    /// Its lines, in the order they are read. Each holds characters of the
    /// same [`TextPage`] the order was inferred over, unchanged; a line of the
    /// page that ran across a column boundary is here as one line per column.
    pub lines: Vec<TextLine>,
    /// The block's bounding quad.
    pub quad: Quad,
    /// Where the block's first character sits in
    /// [`InferredOrder::permutation`].
    pub start: usize,
}

/// A page's text in an order this engine **inferred** from geometry.
///
/// Not the file's order — see the module documentation for why that is a type
/// rather than a flag.
#[derive(Clone, Debug, Default)]
pub struct InferredOrder {
    /// The blocks, in inferred reading order.
    pub blocks: Vec<InferredBlock>,
    /// How many columns the body was read as; 1 when no gap separated any.
    pub columns: usize,
    /// For each character in inferred order, its position in the page's
    /// characters in stream order — blocks, then lines, then characters, of
    /// the page it was inferred over. A permutation of `0..n`, so the stream
    /// order is recovered by inverting it.
    pub permutation: Vec<usize>,
    /// What the inference had to tolerate.
    pub warnings: Vec<InferenceWarning>,
}

impl InferredOrder {
    /// The text in inferred order, one line per line.
    #[must_use]
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for block in &self.blocks {
            for line in &block.lines {
                out.push_str(&line.text);
                out.push('\n');
            }
        }
        out
    }

    /// Why the inference declined, if it did.
    #[must_use]
    pub fn declined(&self) -> Option<DeclineReason> {
        self.warnings.iter().find_map(|w| match w {
            InferenceWarning::Declined { reason } => Some(*reason),
            _ => None,
        })
    }

    /// How many characters stand somewhere other than their stream position.
    ///
    /// Zero for a page the inference left exactly as the content stream drew
    /// it — which is every one-column page drawn top to bottom.
    #[must_use]
    pub fn moved(&self) -> usize {
        self.permutation
            .iter()
            .enumerate()
            .filter(|(at, from)| at != *from)
            .count()
    }

    /// Every character, in inferred order.
    #[must_use]
    pub fn chars(&self) -> Vec<&TextChar> {
        self.blocks
            .iter()
            .flat_map(|b| b.lines.iter())
            .flat_map(|l| l.chars.iter())
            .collect()
    }
}

/// What a region of [`PageRegions`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RegionRole {
    /// A band of the page, [`InferredBlock::section`]: what lies between two
    /// runs of blocks that cross the columns, headed by the run above it. An
    /// image that crosses a column gap of the band its height lies in is a
    /// band of its own, holding only that image, its section `None`.
    Band,
    /// One column of a band, [`InferredBlock::column`], in reading order.
    Column,
    /// The blocks of a band that run across its columns and head it.
    Spanner,
    /// Running heads in the head band, or running feet in the foot band
    /// ([`Role::RunningHead`], [`Role::RunningFoot`]).
    RunningHead,
    /// See [`RegionRole::RunningHead`].
    RunningFoot,
    /// Page numbers in one margin band ([`Role::PageNumber`]).
    PageNumber,
    /// Notes at the foot of a column, or below the columns across the page
    /// ([`Role::Footnote`]).
    Footnotes,
    /// A ruled table ([`Role::Table`]), its rectangle the frame its rules
    /// bound.
    Table,
    /// One block the inference could not place ([`Role::Unplaced`]), and
    /// each block of a page it declined.
    Unplaced,
    /// One block an `/Artifact` scope drew ([`Role::Artifact`]), read where
    /// its stream drew it.
    Artifact,
    /// An image the page draws (8.9.5.2), its rectangle the bounds of the
    /// unit square its transform carries it to; it holds nothing. It stands
    /// in the column of the band its box lies in, by its top among what the
    /// column holds; in a [`RegionRole::Band`] of its own where it crosses
    /// the band's column gap; and at the page's top level, by its top, where
    /// no band's height holds it.
    Image,
}

/// What a region, or the page's top level, holds: a block of
/// [`PageRegions::order`], by its index in [`InferredOrder::blocks`], or a
/// region, by its index in [`PageRegions::regions`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RegionItem {
    /// A block of the order.
    Block(usize),
    /// A region.
    Region(usize),
}

/// One region of a page: a place the inferred order reads as one thing.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    /// What it is.
    pub role: RegionRole,
    /// The rectangle it covers, `(x0, y0, x1, y1)` in default user space,
    /// `y` up and `/Rotate` not applied, the space of every quad the order
    /// carries: the union of the bounds of the quads of the blocks it holds,
    /// its regions' rectangles included. A table's is its frame, the extent
    /// the column finder treats as the table's, grown only where a glyph of
    /// a cell stands past a rule, so that it holds every block it holds.
    pub rect: (f64, f64, f64, f64),
    /// The band it is or stands in, [`InferredBlock::section`]; for
    /// [`RegionRole::Footnotes`], the band whose notes it holds. `None` for
    /// running furniture and for a region at the page's top level otherwise.
    pub section: Option<usize>,
    /// The column it is or stands in, in reading order; for
    /// [`RegionRole::Footnotes`], the column whose notes it holds. `None`
    /// across the columns and outside them.
    pub column: Option<usize>,
    /// What it holds, in reading order.
    pub content: Vec<RegionItem>,
}

/// A page's regions, **inferred** — derived from its [`InferredOrder`] and
/// nothing else, so the regions and the order cannot disagree: a walk of
/// [`PageRegions::root`], each region's content in turn, meets every block of
/// the order once, in its order. See [`crate::Page::regions`].
#[derive(Clone, Debug)]
pub struct PageRegions {
    /// Every region, in the order the walk first meets it.
    pub regions: Vec<Region>,
    /// The page's top level, in reading order: the head band's furniture,
    /// the bands, the notes and the foot band's furniture — or, on a page the
    /// inference declined, its blocks, each an [`RegionRole::Unplaced`]
    /// region of its own.
    pub root: Vec<RegionItem>,
    /// The order the regions were read from.
    pub order: InferredOrder,
}

/// What a block's regions hang under and are: one key a level, outermost
/// first, the walk keeping open what the next block's path shares.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Key {
    Band(usize),
    Spanner,
    Column(usize),
    /// A held table, by its frame's bits.
    Table([u64; 4]),
    /// Notes, by the column whose foot they were taken from.
    Notes(Option<usize>),
    /// Running furniture, by its role and whether it is in the head band.
    Furniture(Role, bool),
    /// A block's region of its own, by the block's index.
    Own(usize),
}

impl Key {
    /// Whether a block that keeps its stream place may stand inside a region
    /// of this key: a band or a part of one, never another block's region.
    fn container(self) -> bool {
        matches!(self, Key::Band(_) | Key::Spanner | Key::Column(_))
    }
}

impl PageRegions {
    /// The regions of `order`, whose blocks the inference took from where
    /// `places` says, and an image region for each of `images` where `slots`
    /// and the bands place it (`docs/design/reading-order.md`, "Region
    /// segmentation"); and which region is each image's.
    fn of(
        order: InferredOrder,
        places: &[Place],
        images: &[(f64, f64, f64, f64)],
        slots: &Slots,
    ) -> (PageRegions, Vec<usize>) {
        let declined = order.declined().is_some();
        let mut paths: Vec<Option<Vec<Key>>> = order
            .blocks
            .iter()
            .enumerate()
            .map(|(at, block)| {
                let place = places.get(at).copied().unwrap_or_default();
                Self::path(at, block, &place, declined)
            })
            .collect();
        // A block kept in its stream place stands in what the blocks either
        // side of it share — a column, a band, or the page.
        let containers: Vec<Option<Vec<Key>>> = paths
            .iter()
            .map(|path| {
                path.as_ref()
                    .map(|keys| keys.iter().copied().take_while(|k| k.container()).collect())
            })
            .collect();
        for at in 0..paths.len() {
            if paths.get(at).is_some_and(Option::is_some) {
                continue;
            }
            let before = containers[..at].iter().rev().find_map(Option::as_ref);
            let after = containers
                .get(at + 1..)
                .and_then(|rest| rest.iter().find_map(Option::as_ref));
            let mut path: Vec<Key> = match (before, after) {
                (Some(before), Some(after)) => before
                    .iter()
                    .zip(after)
                    .take_while(|(a, b)| a == b)
                    .map(|(a, _)| *a)
                    .collect(),
                _ => Vec::new(),
            };
            path.push(Key::Own(at));
            if let Some(slot) = paths.get_mut(at) {
                *slot = Some(path);
            }
        }

        let mut regions: Vec<Region> = Vec::new();
        let mut parents: Vec<Option<usize>> = Vec::new();
        let mut root: Vec<RegionItem> = Vec::new();
        let mut open: Vec<(Key, usize)> = Vec::new();
        for (at, path) in paths.iter().enumerate() {
            let (Some(path), Some(block)) = (path, order.blocks.get(at)) else {
                continue;
            };
            let kept = open
                .iter()
                .zip(path)
                .take_while(|((open, _), key)| open == *key)
                .count();
            open.truncate(kept);
            for key in path.iter().skip(kept) {
                let parent = open.last().map(|(_, region)| *region);
                let (section, column) = parent
                    .and_then(|p| regions.get(p))
                    .map_or((None, None), |p| (p.section, p.column));
                let (role, section, column) = match *key {
                    Key::Band(band) => (RegionRole::Band, Some(band), None),
                    Key::Spanner => (RegionRole::Spanner, section, None),
                    Key::Column(c) => (RegionRole::Column, section, Some(c)),
                    Key::Table(_) => (RegionRole::Table, section, column),
                    Key::Notes(foot) => (RegionRole::Footnotes, Some(block.section), foot),
                    Key::Furniture(role, _) => (
                        match role {
                            Role::RunningHead => RegionRole::RunningHead,
                            Role::RunningFoot => RegionRole::RunningFoot,
                            _ => RegionRole::PageNumber,
                        },
                        None,
                        None,
                    ),
                    Key::Own(_) => (
                        if block.role == Role::Artifact {
                            RegionRole::Artifact
                        } else {
                            RegionRole::Unplaced
                        },
                        section,
                        column,
                    ),
                };
                let rect = match *key {
                    Key::Table(_) => places.get(at).and_then(|place| place.frame),
                    _ => None,
                };
                let index = regions.len();
                regions.push(Region {
                    role,
                    rect: rect.unwrap_or((
                        f64::INFINITY,
                        f64::INFINITY,
                        f64::NEG_INFINITY,
                        f64::NEG_INFINITY,
                    )),
                    section,
                    column,
                    content: Vec::new(),
                });
                parents.push(parent);
                match parent.and_then(|p| regions.get_mut(p)) {
                    Some(parent) => parent.content.push(RegionItem::Region(index)),
                    None => root.push(RegionItem::Region(index)),
                }
                open.push((*key, index));
            }
            if let Some(holder) = open.last().and_then(|(_, region)| regions.get_mut(*region)) {
                holder.content.push(RegionItem::Block(at));
                holder.rect = union(holder.rect, block.quad.bounds());
            }
        }
        // A region's rectangle holds its regions', and a region is made
        // after the one that holds it.
        for at in (0..regions.len()).rev() {
            let (Some(rect), Some(Some(parent))) =
                (regions.get(at).map(|r| r.rect), parents.get(at).copied())
            else {
                continue;
            };
            if let Some(parent) = regions.get_mut(parent) {
                parent.rect = union(parent.rect, rect);
            }
        }
        let mut out = PageRegions {
            regions,
            root,
            order,
        };
        let mut placed = out.place_images(&mut parents, images, slots);
        if let Some(new_index) = out.in_walk_order() {
            for region in &mut placed {
                *region = new_index.get(*region).copied().unwrap_or(*region);
            }
        }
        (out, placed)
    }

    /// Each of `images` as an [`RegionRole::Image`] region, holding nothing,
    /// its rectangle its box. One whose middle lies in the height of a band
    /// of the inference stands in that band's column whose slot between the
    /// cuts of `slots` holds it — a column region made for it among the
    /// band's where the band has none of that column — by its top among what
    /// the column holds; one that crosses a cut is a band of its own, set
    /// among the bands by its top; and one no band holds stands at the top
    /// level by its top among its regions. Each region holding one holds its
    /// rectangle.
    ///
    /// "By its top" is before the first item whose top is lower, or last, and
    /// images of one top keep the order the page drew them in. Each holder's
    /// images are sorted by their tops once and merged into what it holds in
    /// one pass, the columns' first, then the bands', then the top level's.
    ///
    /// Answers which region is each image's.
    fn place_images(
        &mut self,
        parents: &mut Vec<Option<usize>>,
        images: &[(f64, f64, f64, f64)],
        slots: &Slots,
    ) -> Vec<usize> {
        if images.is_empty() {
            return Vec::new();
        }
        // The inference's bands and their heights, before any image joins
        // them, so that no image's place depends on another's.
        let bands: Vec<(usize, f64, f64)> = self
            .root
            .iter()
            .filter_map(|item| match *item {
                RegionItem::Region(at) => self
                    .regions
                    .get(at)
                    .filter(|r| r.role == RegionRole::Band)
                    .map(|r| (at, r.rect.1, r.rect.3)),
                RegionItem::Block(_) => None,
            })
            .collect();
        let mut columns: BTreeMap<usize, Vec<RegionItem>> = BTreeMap::new();
        let mut crossing: Vec<RegionItem> = Vec::new();
        let mut outside: Vec<RegionItem> = Vec::new();
        let mut placed: Vec<usize> = Vec::with_capacity(images.len());
        for &image in images {
            let middle = (image.1 + image.3) / 2.0;
            let band = bands
                .iter()
                .find(|(_, bottom, top)| *bottom <= middle && middle <= *top)
                .map(|(at, _, _)| *at);
            // What holds it: a column of its band, a band of its own, or the
            // top level; and the band and column it stands in.
            let (holder, own_band, section, column) = match band {
                Some(band) => match slots.holding(image.0, image.2) {
                    Some(column) => {
                        let section = self.regions.get(band).and_then(|b| b.section);
                        let holder = self.column_of(parents, band, section, column);
                        (Some(holder), false, section, Some(column))
                    }
                    None => {
                        let holder = self.regions.len();
                        self.regions.push(Region {
                            role: RegionRole::Band,
                            rect: image,
                            section: None,
                            column: None,
                            content: Vec::new(),
                        });
                        parents.push(None);
                        (Some(holder), true, None, None)
                    }
                },
                None => (None, false, None, None),
            };
            let at = self.regions.len();
            self.regions.push(Region {
                role: RegionRole::Image,
                rect: image,
                section,
                column,
                content: Vec::new(),
            });
            parents.push(holder);
            placed.push(at);
            let item = RegionItem::Region(at);
            match holder {
                Some(band) if own_band => {
                    if let Some(held) = self.regions.get_mut(band) {
                        held.content.push(item);
                    }
                    crossing.push(RegionItem::Region(band));
                }
                Some(holder) => columns.entry(holder).or_default().push(item),
                None => outside.push(item),
            }
            // Every region holding it holds its rectangle.
            let mut up = holder;
            while let Some(region) = up {
                if let Some(held) = self.regions.get_mut(region) {
                    held.rect = union(held.rect, image);
                }
                up = parents.get(region).copied().flatten();
            }
        }
        // The columns' images, merged into what each column holds.
        for (holder, items) in columns {
            let content = self
                .regions
                .get_mut(holder)
                .map(|held| std::mem::take(&mut held.content))
                .unwrap_or_default();
            let merged = self.merged(content, items, |_| true);
            if let Some(held) = self.regions.get_mut(holder) {
                held.content = merged;
            }
        }
        // The image bands among the bands, and the rest at the top level.
        let root = std::mem::take(&mut self.root);
        let regions = &self.regions;
        let banded = self.merged(root, crossing, |item| {
            matches!(item, RegionItem::Region(at)
                if regions.get(at).is_some_and(|r| r.role == RegionRole::Band))
        });
        let root = self.merged(banded, outside, |_| true);
        self.root = root;
        placed
    }

    /// `items` with each of `placed` set among them by its top — before the
    /// first item `among` counts whose top is lower, and after the last item
    /// it counts where none is — `placed` sorted by top once, the images of
    /// one top in the order given, and merged in one pass.
    fn merged(
        &self,
        items: Vec<RegionItem>,
        mut placed: Vec<RegionItem>,
        among: impl Fn(RegionItem) -> bool,
    ) -> Vec<RegionItem> {
        if placed.is_empty() {
            return items;
        }
        crate::sort::by(&mut placed, |a, b| {
            self.top_of(*b).total_cmp(&self.top_of(*a))
        });
        let mut out = Vec::with_capacity(items.len() + placed.len());
        let mut pending = placed.into_iter().peekable();
        // Where the last item counted among them ends in `out`.
        let mut after_last = None;
        for item in items {
            if among(item) {
                let top = self.top_of(item);
                while let Some(next) = pending.next_if(|next| self.top_of(*next) > top) {
                    out.push(next);
                }
            }
            out.push(item);
            if among(item) {
                after_last = Some(out.len());
            }
        }
        let rest: Vec<RegionItem> = pending.collect();
        let at = after_last.unwrap_or(out.len());
        out.splice(at..at, rest);
        out
    }

    /// The top of what `item` names: a block's quad's, a region's
    /// rectangle's.
    fn top_of(&self, item: RegionItem) -> f64 {
        match item {
            RegionItem::Block(at) => self
                .order
                .blocks
                .get(at)
                .map_or(f64::NEG_INFINITY, |block| block.quad.bounds().3),
            RegionItem::Region(at) => self
                .regions
                .get(at)
                .map_or(f64::NEG_INFINITY, |region| region.rect.3),
        }
    }

    /// Band `band`'s region of column `column`, in reading order: the one
    /// it holds, or one made empty among its columns in their order — before
    /// the first column read after it, or after its last column, or last.
    fn column_of(
        &mut self,
        parents: &mut Vec<Option<usize>>,
        band: usize,
        section: Option<usize>,
        column: usize,
    ) -> usize {
        let content: &[RegionItem] = self
            .regions
            .get(band)
            .map_or(&[], |held| held.content.as_slice());
        let mut place = None;
        let mut after_last = None;
        for (index, item) in content.iter().enumerate() {
            let RegionItem::Region(at) = *item else {
                continue;
            };
            let Some(region) = self
                .regions
                .get(at)
                .filter(|r| r.role == RegionRole::Column)
            else {
                continue;
            };
            match region.column {
                Some(c) if c == column => return at,
                Some(c) if c > column => {
                    place = Some(index);
                    break;
                }
                _ => after_last = Some(index + 1),
            }
        }
        let place = place.or(after_last).unwrap_or(content.len());
        let at = self.regions.len();
        self.regions.push(Region {
            role: RegionRole::Column,
            rect: (
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ),
            section,
            column: Some(column),
            content: Vec::new(),
        });
        parents.push(Some(band));
        if let Some(held) = self.regions.get_mut(band) {
            let place = place.min(held.content.len());
            held.content.insert(place, RegionItem::Region(at));
        }
        at
    }

    /// What a walk of the root meets, each region's content in turn after the
    /// region.
    fn walk(&self) -> Vec<RegionItem> {
        let mut out = Vec::with_capacity(self.regions.len() + self.order.blocks.len());
        // An explicit stack of the items still to visit, last first.
        let mut stack: Vec<RegionItem> = self.root.iter().rev().copied().collect();
        while let Some(item) = stack.pop() {
            out.push(item);
            let RegionItem::Region(at) = item else {
                continue;
            };
            if let Some(region) = self.regions.get(at) {
                stack.extend(region.content.iter().rev().copied());
            }
        }
        out
    }

    /// The regions renumbered in the order a walk of the root first meets
    /// them, each region's content in turn: the new number of each, where any
    /// changes.
    fn in_walk_order(&mut self) -> Option<Vec<usize>> {
        let regions = self.walk().into_iter().filter_map(|item| match item {
            RegionItem::Region(at) => Some(at),
            RegionItem::Block(_) => None,
        });
        let order: Vec<usize> = regions.collect();
        if order.iter().copied().eq(0..self.regions.len()) {
            return None;
        }
        let mut new_index = vec![usize::MAX; self.regions.len()];
        for (index, at) in order.iter().enumerate() {
            if let Some(slot) = new_index.get_mut(*at) {
                *slot = index;
            }
        }
        let renumber = |item: RegionItem| match item {
            RegionItem::Region(at) => RegionItem::Region(new_index.get(at).copied().unwrap_or(at)),
            block => block,
        };
        let mut old: Vec<Option<Region>> = std::mem::take(&mut self.regions)
            .into_iter()
            .map(Some)
            .collect();
        for at in order {
            if let Some(mut region) = old.get_mut(at).and_then(Option::take) {
                region.content = region.content.into_iter().map(renumber).collect();
                self.regions.push(region);
            }
        }
        self.root = std::mem::take(&mut self.root)
            .into_iter()
            .map(renumber)
            .collect();
        Some(new_index)
    }

    /// What block `at` hangs under and is, outermost first: `None` for a
    /// block that keeps its stream place, whose place among the rest decides
    /// it.
    fn path(at: usize, block: &InferredBlock, place: &Place, declined: bool) -> Option<Vec<Key>> {
        if declined {
            return Some(vec![Key::Own(at)]);
        }
        let band = || {
            let part = match block.column {
                Some(column) => Key::Column(column),
                None => Key::Spanner,
            };
            vec![Key::Band(block.section), part]
        };
        Some(match block.role {
            Role::RunningHead | Role::RunningFoot | Role::PageNumber => {
                vec![Key::Furniture(block.role, place.head)]
            }
            Role::Footnote => vec![Key::Notes(place.foot)],
            Role::Body => band(),
            Role::Table => {
                let mut path = band();
                let frame = place.frame.unwrap_or_else(|| block.quad.bounds());
                path.push(Key::Table([
                    frame.0.to_bits(),
                    frame.1.to_bits(),
                    frame.2.to_bits(),
                    frame.3.to_bits(),
                ]));
                path
            }
            Role::Unplaced | Role::Artifact if place.among => return None,
            Role::Unplaced | Role::Artifact => {
                let mut path = band();
                path.push(Key::Own(at));
                path
            }
        })
    }
}

/// The rectangle holding `a` and `b`.
fn union(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> (f64, f64, f64, f64) {
    (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
}

impl Page {
    /// The page's text in the order `order` names, labelled by the order it
    /// is.
    ///
    /// [`ReadingOrder::Stream`] is [`Page::text`]; [`ReadingOrder::Stated`]
    /// is [`Page::structured_text`], `None` for an untagged document;
    /// [`ReadingOrder::Inferred`] is [`Page::inferred_order`] with its
    /// defaults — except on a page whose document carries a structure tree,
    /// where it is the tree's order, [`OrderedText::Stated`]: a guess is never
    /// preferred to a statement.
    ///
    /// A page of two columns whose program drew it line by line, as it was
    /// drawn and as it is read:
    ///
    /// ```
    /// # let left = [
    /// #     "Rates for water are due in",
    /// #     "March. Who pays later has",
    /// #     "a tenth more to pay, and",
    /// #     "is told so by a letter.",
    /// # ];
    /// # let right = [
    /// #     "The office is open from",
    /// #     "nine to twelve. In August",
    /// #     "it is closed, and a letter",
    /// #     "is answered in September.",
    /// # ];
    /// # let mut builder = tinker_pdf::DocumentBuilder::new();
    /// # builder.add_base_font(b"F1", b"Helvetica");
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     for (row, (left, right)) in left.iter().zip(right).enumerate() {
    /// #         let y = 160.0 - 14.0 * row as f64;
    /// #         page.text(b"F1", 10.0, 20.0, y, left);
    /// #         page.text(b"F1", 10.0, 170.0, y, right);
    /// #     }
    /// # });
    /// # let document = tinker_pdf::Document::open(builder.finish())?;
    /// use tinker_pdf::reading_order::{InferenceOptions, ReadingOrder};
    ///
    /// let page = document.page(0).ok_or("a page")?;
    /// let begins = |order: ReadingOrder| {
    ///     Some(page.text_in(order)?.plain_text().lines().nth(1)?.to_owned())
    /// };
    /// assert_eq!(begins(ReadingOrder::Inferred).as_deref(), Some("March. Who pays later has"));
    /// assert_eq!(begins(ReadingOrder::Stream).as_deref(), Some("The office is open from"));
    /// // Nothing in the document says how it is read.
    /// assert_eq!(begins(ReadingOrder::Stated), None);
    /// assert_eq!(page.inferred_order(&InferenceOptions::default()).columns, 2);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn text_in(&self, order: ReadingOrder) -> Option<OrderedText> {
        match order {
            ReadingOrder::Stream => Some(OrderedText::Stream(self.text())),
            ReadingOrder::Stated => self.structured_text().map(OrderedText::Stated),
            ReadingOrder::Inferred => match self.structured_text() {
                Some(stated) => Some(OrderedText::Stated(stated)),
                None => Some(OrderedText::Inferred(
                    self.inferred_order(&InferenceOptions::default()),
                )),
            },
        }
    }

    /// The page's text in an order inferred from its geometry.
    ///
    /// Opt-in and never the default; see the module documentation. On a page
    /// whose document carries a structure tree it declines
    /// ([`DeclineReason::TreePresent`]) unless
    /// [`InferenceOptions::hide_structure`] is set.
    ///
    /// Running heads, feet and page numbers are found by reading the margin
    /// bands of up to [`RUNNING_WINDOW`] pages around this one; that is the
    /// whole of what the inference reads beyond the page, and the answer for a
    /// page is the same whichever of [`Page::inferred_order`],
    /// [`Document::inferred_order`], [`Document::inferred_orders`] and
    /// [`Document::inferred_pages`] asked.
    #[must_use]
    pub fn inferred_order(&self, options: &InferenceOptions) -> InferredOrder {
        let page = self.among_all();
        let end = page.inner.index.saturating_add(1);
        Batch::new(&page.doc, page.fonts.as_ref(), *options, end, None).infer(&page)
    }

    /// The page's regions, **inferred** from its geometry: its bands and the
    /// columns in each, its running heads, running feet and page numbers, its
    /// footnotes, each ruled table's frame, and each block the inference
    /// could not place, every one a rectangle with its role and what it
    /// holds, in reading order (`docs/design/reading-order.md`, "Region
    /// segmentation").
    ///
    /// Derived from [`Page::inferred_order`] with the same `options` — the
    /// same interpretation, the same declines — and nothing else, which
    /// [`PageRegions::order`] carries: a walk of the regions meets every block
    /// once, in the order's order, and each region holds the indices of its
    /// blocks rather than copies. A page the inference declined has no bands:
    /// each of its blocks is an [`RegionRole::Unplaced`] region of its own.
    ///
    /// Each column of a page as a rectangle, to be marked on a picture of it:
    ///
    /// ```
    /// # let left = [
    /// #     "Rates for water are due in",
    /// #     "March. Who pays later has",
    /// #     "a tenth more to pay, and",
    /// #     "is told so by a letter.",
    /// # ];
    /// # let right = [
    /// #     "The office is open from",
    /// #     "nine to twelve. In August",
    /// #     "it is closed, and a letter",
    /// #     "is answered in September.",
    /// # ];
    /// # let mut builder = tinker_pdf::DocumentBuilder::new();
    /// # builder.add_base_font(b"F1", b"Helvetica");
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     for (row, (left, right)) in left.iter().zip(right).enumerate() {
    /// #         let y = 160.0 - 14.0 * row as f64;
    /// #         page.text(b"F1", 10.0, 20.0, y, left);
    /// #         page.text(b"F1", 10.0, 170.0, y, right);
    /// #     }
    /// # });
    /// # let document = tinker_pdf::Document::open(builder.finish())?;
    /// use tinker_pdf::reading_order::{InferenceOptions, RegionRole};
    ///
    /// let page = document.page(0).ok_or("a page")?;
    /// let regions = page.regions(&InferenceOptions::default()).regions;
    /// let columns = regions.iter().filter(|region| region.role == RegionRole::Column);
    /// let left: Vec<f64> = columns.map(|region| region.rect.0).collect();
    /// assert_eq!(left, [20.0, 170.0]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn regions(&self, options: &InferenceOptions) -> PageRegions {
        let page = self.among_all();
        let end = page.inner.index.saturating_add(1);
        let inferred =
            Batch::new(&page.doc, page.fonts.as_ref(), *options, end, None).infer_placed(&page);
        let images = &inferred.images;
        PageRegions::of(inferred.order, &inferred.places, images, &inferred.slots).0
    }
}

impl Document {
    /// Page `index`'s text in an order inferred from its geometry —
    /// [`Page::inferred_order`], for a page of this document.
    ///
    /// `None` when there is no such page.
    #[must_use]
    pub fn inferred_order(&self, index: u32, options: &InferenceOptions) -> Option<InferredOrder> {
        Some(self.page(index)?.inferred_order(options))
    }

    /// The inferred order of every page in `pages` that exists, in page
    /// order — [`Page::inferred_order`] for each, with each page interpreted
    /// once for its own order and for its neighbours' margin bands
    /// ([`Document::inferred_pages`], collected).
    ///
    /// ```
    /// # let mut builder = tinker_pdf::DocumentBuilder::new();
    /// # builder.add_base_font(b"F1", b"Helvetica");
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.text(b"F1", 8.0, 20.0, 184.0, "The water board");
    /// #     page.text(b"F1", 10.0, 20.0, 140.0, "Rates are due in March.");
    /// #     page.text(b"F1", 10.0, 20.0, 126.0, "They are paid at the office.");
    /// #     page.text(b"F1", 8.0, 146.0, 8.0, "1");
    /// # });
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.text(b"F1", 8.0, 20.0, 184.0, "The water board");
    /// #     page.text(b"F1", 10.0, 20.0, 140.0, "Appeals are heard in April.");
    /// #     page.text(b"F1", 10.0, 20.0, 126.0, "Who appeals is to be there.");
    /// #     page.text(b"F1", 8.0, 146.0, 8.0, "2");
    /// # });
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.text(b"F1", 8.0, 20.0, 184.0, "The water board");
    /// #     page.text(b"F1", 10.0, 20.0, 140.0, "The office is closed in August.");
    /// #     page.text(b"F1", 10.0, 20.0, 126.0, "It opens on the first of September.");
    /// #     page.text(b"F1", 8.0, 146.0, 8.0, "3");
    /// # });
    /// # let document = tinker_pdf::Document::open(builder.finish())?;
    /// use tinker_pdf::reading_order::{InferenceOptions, Role};
    ///
    /// let options = InferenceOptions::default();
    /// let orders = document.inferred_orders(0..3, &options);
    /// let has_head = |order: &&tinker_pdf::reading_order::InferredOrder| {
    ///     order.blocks.iter().any(|block| block.role == Role::RunningHead)
    /// };
    /// assert_eq!((orders.len(), orders.iter().filter(has_head).count()), (3, 3));
    /// // Each page is read once for all of them, and again for one that is asked for by itself.
    /// let (again, stats) = document.inferred_orders_counted(0..3, &options);
    /// assert_eq!((again.len(), stats.pages_interpreted), (3, 3));
    /// let first = document.inferred_order(0, &options).ok_or("a page")?;
    /// assert_eq!(first.plain_text(), orders[0].plain_text());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn inferred_orders(
        &self,
        pages: std::ops::Range<u32>,
        options: &InferenceOptions,
    ) -> Vec<InferredOrder> {
        self.inferred_pages(pages, options)
            .map(|(_, order)| order)
            .collect()
    }

    /// [`Document::inferred_orders`], counting: the orders, and what
    /// inferring them did ([`Stats`]) — each page interpreted
    /// (`Stats::pages_interpreted`), one a page of the range and of the
    /// neighbours around it, and what each interpretation read and decoded,
    /// and every page lookup.
    #[must_use]
    pub fn inferred_orders_counted(
        &self,
        pages: std::ops::Range<u32>,
        options: &InferenceOptions,
    ) -> (Vec<InferredOrder>, Stats) {
        let work = Arc::new(crate::stats::begin());
        let orders = InferredPages::new(self, pages, options, Some(Arc::clone(&work)))
            .map(|(_, order)| order)
            .collect();
        (orders, work.stats())
    }

    /// The inferred order of every page in `pages` that exists, a page at a
    /// time and in page order, each with its index: what
    /// [`Document::inferred_orders`] lists, for a caller that writes each
    /// page out before it reads the next.
    ///
    /// Each page is interpreted once. Its interpretation gives its own order
    /// its text and its neighbours' their margin bands: a page ahead of the
    /// one being inferred is read when that one first needs its bands, and
    /// what it gave is kept until its own turn — at most half of
    /// [`RUNNING_WINDOW`] pages ahead — and a page behind keeps only its
    /// bands, until no page still to come is near enough to read them.
    ///
    /// ```
    /// # let mut builder = tinker_pdf::DocumentBuilder::new();
    /// # builder.add_base_font(b"F1", b"Helvetica");
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.text(b"F1", 8.0, 20.0, 184.0, "The water board");
    /// #     page.text(b"F1", 10.0, 20.0, 140.0, "Rates are due in March.");
    /// #     page.text(b"F1", 10.0, 20.0, 126.0, "They are paid at the office.");
    /// #     page.text(b"F1", 8.0, 146.0, 8.0, "1");
    /// # });
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.text(b"F1", 8.0, 20.0, 184.0, "The water board");
    /// #     page.text(b"F1", 10.0, 20.0, 140.0, "Appeals are heard in April.");
    /// #     page.text(b"F1", 10.0, 20.0, 126.0, "Who appeals is to be there.");
    /// #     page.text(b"F1", 8.0, 146.0, 8.0, "2");
    /// # });
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.text(b"F1", 8.0, 20.0, 184.0, "The water board");
    /// #     page.text(b"F1", 10.0, 20.0, 140.0, "The office is closed in August.");
    /// #     page.text(b"F1", 10.0, 20.0, 126.0, "It opens on the first of September.");
    /// #     page.text(b"F1", 8.0, 146.0, 8.0, "3");
    /// # });
    /// # let document = tinker_pdf::Document::open(builder.finish())?;
    /// use tinker_pdf::reading_order::{InferenceOptions, InferredPages};
    ///
    /// let mut pages: InferredPages = document.inferred_pages(1..9, &InferenceOptions::default());
    /// let (index, order) = pages.next().ok_or("a page")?;
    /// assert_eq!(index, 1);
    /// assert!(order.plain_text().contains("Appeals are heard in April."));
    /// // What is written out before the next is read need not all be held.
    /// assert_eq!(pages.map(|(index, _)| index).collect::<Vec<u32>>(), [2]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn inferred_pages(
        &self,
        pages: std::ops::Range<u32>,
        options: &InferenceOptions,
    ) -> InferredPages {
        InferredPages::new(self, pages, options, None)
    }
}

/// The pages [`Document::inferred_pages`] infers, each with its index, in
/// page order: an iterator, so a document's pages are written out as they are
/// inferred rather than held at once.
///
/// A search that is over with the page that it was looking for, and reads none
/// after it:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 8.0, 20.0, 184.0, "The water board");
/// #     page.text(b"F1", 10.0, 20.0, 140.0, "Rates are due in March.");
/// #     page.text(b"F1", 10.0, 20.0, 126.0, "They are paid at the office.");
/// #     page.text(b"F1", 8.0, 146.0, 8.0, "1");
/// # });
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 8.0, 20.0, 184.0, "The water board");
/// #     page.text(b"F1", 10.0, 20.0, 140.0, "Appeals are heard in April.");
/// #     page.text(b"F1", 10.0, 20.0, 126.0, "Who appeals is to be there.");
/// #     page.text(b"F1", 8.0, 146.0, 8.0, "2");
/// # });
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 8.0, 20.0, 184.0, "The water board");
/// #     page.text(b"F1", 10.0, 20.0, 140.0, "The office is closed in August.");
/// #     page.text(b"F1", 10.0, 20.0, 126.0, "It opens on the first of September.");
/// #     page.text(b"F1", 8.0, 146.0, 8.0, "3");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::reading_order::{InferenceOptions, InferredPages};
///
/// let mut pages: InferredPages = document.inferred_pages(0..3, &InferenceOptions::default());
/// let found = loop {
///     let (index, order) = pages.next().ok_or("it is on none")?;
///     if order.plain_text().contains("Appeals") {
///         break index;
///     }
/// };
/// assert_eq!(found, 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct InferredPages {
    batch: Batch,
    /// The next page to infer.
    next: u32,
    /// The end of the range asked for.
    end: u32,
}

impl InferredPages {
    fn new(
        document: &Document,
        pages: std::ops::Range<u32>,
        options: &InferenceOptions,
        work: Option<Arc<Work>>,
    ) -> InferredPages {
        InferredPages {
            batch: Batch::new(
                &document.inner,
                document.fonts.as_ref(),
                *options,
                pages.end,
                work,
            ),
            next: pages.start,
            end: pages.end,
        }
    }

    /// Every page of `document`, with the colours of its glyphs
    /// ([`InferredPages::next_painted`]).
    pub(crate) fn painted(document: &Document, options: &InferenceOptions) -> InferredPages {
        let mut pages = InferredPages::new(document, 0..document.page_count(), options, None);
        pages.batch.colors = true;
        pages
    }

    /// The next page, its index and its order, and beside them the colour of
    /// each glyph it shows, by the glyph's place ([`TextChar::glyph`]) — none
    /// but for pages made to keep them ([`InferredPages::painted`]).
    pub(crate) fn next_painted(&mut self) -> Option<(u32, InferredOrder, Vec<Option<Rgb>>)> {
        while self.next < self.end {
            let index = self.next;
            self.next += 1;
            if let Some(page) = self.batch.page(index) {
                let Inferred { order, colors, .. } = self.batch.infer_placed(&page);
                return Some((index, order, colors));
            }
        }
        None
    }
}

impl Iterator for InferredPages {
    type Item = (u32, InferredOrder);

    fn next(&mut self) -> Option<(u32, InferredOrder)> {
        let (index, order, _) = self.next_painted()?;
        Some((index, order))
    }
}

/// One inference's reading of a document's pages: each page interpreted once,
/// what it gave kept for its own order and its margin bands for its
/// neighbours' (`docs/design/performance.md`, P-02, "Batch inference").
pub(crate) struct Batch {
    doc: Arc<CosDocument>,
    fonts: Option<Arc<crate::fonts::Faces>>,
    options: InferenceOptions,
    /// Whether the document carries a structure tree.
    tagged: bool,
    /// The document's pages, as the page tree counts them.
    count: u32,
    /// The pages this batch infers end here: a neighbour ahead of the page
    /// being inferred and before this keeps what its interpretation gave for
    /// its own turn, and any other keeps only its bands.
    end: u32,
    /// What the pages ahead of the one being inferred gave, read for its
    /// bands and kept for their own turn: at most half of [`RUNNING_WINDOW`].
    ahead: BTreeMap<u32, Observed>,
    /// The margin bands of the pages read that a page still to come reads.
    margins: BTreeMap<u32, Margins>,
    /// Whether whoever asks reads the tables too, and so has an order for a
    /// page however much of it they are.
    beside_tables: bool,
    /// The tally of the operation, when it is counting.
    work: Option<Arc<Work>>,
    /// Whether the glyphs' colours are kept beside the orders.
    colors: bool,
}

/// A page as [`Batch::read`] reads it.
pub(crate) struct ReadPage {
    pub(crate) inferred: Inferred,
    /// What its one interpretation gave.
    pub(crate) observed: Observed,
    /// Its ruled tables, each a block of the order: none where no order was
    /// inferred.
    pub(crate) tables: crate::tables::Inference,
}

impl Batch {
    fn new(
        doc: &Arc<CosDocument>,
        fonts: Option<&Arc<crate::fonts::Faces>>,
        options: InferenceOptions,
        end: u32,
        work: Option<Arc<Work>>,
    ) -> Batch {
        Batch {
            doc: Arc::clone(doc),
            fonts: fonts.cloned(),
            options,
            tagged: has_structure_tree(doc),
            count: tinker_pdf_cos::pages::count_counted(doc, work.as_deref()),
            end,
            ahead: BTreeMap::new(),
            margins: BTreeMap::new(),
            beside_tables: false,
            work,
            colors: false,
        }
    }

    /// The reading of the pages of `document` up to `end` for whoever reads
    /// their tables beside their order.
    pub(crate) fn beside_tables(document: &Document, options: InferenceOptions, end: u32) -> Batch {
        Batch {
            beside_tables: true,
            ..Batch::new(&document.inner, document.fonts.as_ref(), options, end, None)
        }
    }

    /// Page `index`, looked up as [`Document::page`] looks it up.
    pub(crate) fn page(&self, index: u32) -> Option<Page> {
        let inner = tinker_pdf_cos::pages::at_counted(&self.doc, index, self.work.as_deref())?;
        Some(Page {
            doc: Arc::clone(&self.doc),
            inner,
            // Read for its text and rules, never rendered, so nothing it
            // computes is a render's to keep.
            is_whole: false,
            cache: None,
            fonts: self.fonts.clone(),
            // Read with no text option, so no glyph by its outline.
            outlines: std::sync::Arc::default(),
            proofs: std::sync::Arc::default(),
            among: None,
        })
    }

    /// `page` interpreted, counted as a page interpreted.
    fn observe(&self, page: &Page, keep_artifacts: bool) -> Observed {
        stats::count(self.work.as_deref(), Counter::PagesInterpreted);
        Observed::read_counted(page, keep_artifacts, self.colors, self.work.as_ref())
    }

    /// `page`'s inference: its own interpretation, kept from when a page
    /// before it read its bands or made now, and the bands of the pages
    /// around it, each read the first time a page asks for them.
    fn infer(&mut self, page: &Page) -> InferredOrder {
        self.infer_placed(page).order
    }

    /// [`Batch::infer`], with where the inference took each block from
    /// beside the order, for [`PageRegions`].
    fn infer_placed(&mut self, page: &Page) -> Inferred {
        let ReadPage {
            inferred, observed, ..
        } = self.read(page);
        inferred.with_ink(observed)
    }

    /// `page`'s inference, with what it was made from.
    pub(crate) fn read(&mut self, page: &Page) -> ReadPage {
        let index = page.inner.index;
        if self.tagged && !self.options.hide_structure {
            let observed = self.observe(page, false);
            return ReadPage {
                inferred: declined(&observed.text, DeclineReason::TreePresent, Vec::new()),
                observed,
                tables: crate::tables::Inference::default(),
            };
        }
        let keep_artifacts = self.options.hide_structure;
        let observed = match self.ahead.remove(&index) {
            Some(observed) => observed,
            None => self.observe(page, keep_artifacts),
        };
        let frame = page.crop_box();
        // Tables first, then order: the ruled tables' characters, by the same
        // one interpretation, in each table's order.
        let mut tables = crate::tables::ruled(&observed);
        let held: Vec<Held> = tables.tables.tables.iter().map(Held::of).collect();
        // This page's own bands, for the pages after it.
        self.margins
            .entry(index)
            .or_insert_with(|| Margins::of(&observed.text, frame));
        let half = RUNNING_WINDOW / 2;
        let from = index.saturating_sub(half);
        let to = index.saturating_add(half).min(self.count.saturating_sub(1));
        for other in from..=to {
            if self.margins.contains_key(&other) {
                continue;
            }
            let margins = match self.page(other) {
                Some(neighbour) => {
                    let seen = self.observe(&neighbour, keep_artifacts);
                    let margins = Margins::of(&seen.text, neighbour.crop_box());
                    if other > index && other < self.end {
                        self.ahead.insert(other, seen);
                    }
                    margins
                }
                None => Margins::default(),
            };
            self.margins.insert(other, margins);
        }
        // A page the lookups find past the pages the walk counts — a damaged
        // linearized file's hinted page — has no window, and a range that
        // runs backwards is asked for nothing.
        let neighbours: Vec<(i64, &Margins)> = if from <= to {
            self.margins
                .range(from..=to)
                .filter(|(other, _)| **other != index)
                .map(|(other, margins)| (i64::from(*other) - i64::from(index), margins))
                .collect()
        } else {
            Vec::new()
        };
        let whole = self.beside_tables;
        let mut inferred = infer(&observed, frame, &neighbours, &held, whole);
        if inferred.order.declined().is_some() {
            tables.clear();
        }
        if self.tagged {
            inferred
                .order
                .warnings
                .insert(0, InferenceWarning::TreePresent);
        }
        // No page after this one reads the bands of a page before its window.
        let needed = index.saturating_add(1).saturating_sub(half);
        self.margins = self.margins.split_off(&needed);
        ReadPage {
            inferred,
            observed,
            tables,
        }
    }
}

/// The em boxes of the glyphs that show the text of `page`, in the blocks the
/// inference has it in, each block's in the order they read, and each cell of a table a
/// block of its own.
///
/// It is all of the page's text, whatever a structure tree claims of it, whatever is
/// marked as an artifact and whatever is stated in its place, and one interpretation of
/// the page alone: nothing is compared with the pages around it, since a running head is
/// a block by itself whether it is known for one or not.
pub(crate) fn glyph_blocks(
    doc: &Arc<CosDocument>,
    page: &tinker_pdf_cos::pages::Page,
    work: Option<&Arc<Work>>,
) -> Vec<Vec<Quad>> {
    let page = Page {
        doc: Arc::clone(doc),
        inner: page.clone(),
        // Nothing of it is kept.
        is_whole: false,
        fonts: None,
        outlines: std::sync::Arc::default(),
        cache: None,
        proofs: std::sync::Arc::default(),
        among: None,
    };
    stats::count(work.map(|work| &**work), Counter::PagesInterpreted);
    let observed = Observed::drawn_counted(&page, work);
    // The cell each character is in, of whatever table; those with rules are read as
    // units, as [`Page::inferred_order`] reads them.
    let mut cells: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    let mut ruled: Vec<Held> = Vec::new();
    for (table, found) in crate::tables::drawn_tables(&observed).iter().enumerate() {
        let held = Held::of(found);
        for (cell, chars) in held.cells.iter().enumerate() {
            cells.extend(chars.iter().map(|at| (*at, (table, cell))));
        }
        if found.evidence == TableEvidence::Ruled {
            ruled.push(held);
        }
    }
    let order = infer(&observed, page.crop_box(), &[], &ruled, false).order;
    let mut places = order.permutation.iter();
    let mut out = Vec::with_capacity(order.blocks.len());
    for block in &order.blocks {
        let mut parts: BTreeMap<Option<(usize, usize)>, Vec<Quad>> = BTreeMap::new();
        for c in block.lines.iter().flat_map(|line| &line.chars) {
            let cell = places.next().and_then(|at| cells.get(at)).copied();
            if c.glyph.is_some() {
                parts.entry(cell).or_default().push(c.quad);
            }
        }
        out.extend(parts.into_values());
    }
    out
}

/// The order of one page's text by itself, its ruled tables read as units, for a reader
/// of forms: `observed` may be the page turned, as long as its crop box, `frame`, is.
/// Nothing is compared with the pages around it, and it is never declined for being
/// mostly tables, which a form of boxes looks like.
pub(crate) fn order_alone(observed: &Observed, frame: (f64, f64, f64, f64)) -> InferredOrder {
    let ruled = crate::tables::ruled(observed).tables;
    let held: Vec<Held> = ruled.tables.iter().map(Held::of).collect();
    infer(observed, frame, &[], &held, true).order
}

/// Whether the catalog names a structure tree root that is a dictionary —
/// the test [`crate::structure`]'s binding starts with, without the walk.
fn has_structure_tree(doc: &CosDocument) -> bool {
    doc.catalog().is_some_and(|catalog| {
        doc.resolve_key(&catalog, doc.intern(b"StructTreeRoot"))
            .as_dict()
            .is_some()
    })
}

// ---------------------------------------------------------------------------
// The inference
// ---------------------------------------------------------------------------

/// One line of the page, as the inference sees it.
struct Line<'a> {
    /// Which `TextDevice` block it came from.
    block: usize,
    /// Its characters' stream indices, in the line's own order.
    chars: Vec<usize>,
    source: &'a TextLine,
    bounds: (f64, f64, f64, f64),
}

/// A line, or the part of one that falls in one column.
#[derive(Clone)]
struct Piece {
    block: usize,
    chars: Vec<usize>,
    bounds: (f64, f64, f64, f64),
    size: f64,
    wmode: WritingMode,
    rtl: bool,
    /// The held table it is a line of, whose order it keeps.
    table: Option<usize>,
}

/// A ruled table handed off by the table inference: each cell's characters'
/// stream positions, in the table's order, and the frame its rules bound.
struct Held {
    cells: Vec<Vec<usize>>,
    frame: (f64, f64, f64, f64),
}

impl Held {
    /// The table's cells, cut from its permutation: the cells' characters
    /// one after the other, as [`crate::InferredTable::permutation`] holds
    /// them.
    fn of(table: &crate::InferredTable) -> Held {
        let mut rest = table.permutation.as_slice();
        let mut cells = Vec::with_capacity(table.cells.len());
        for cell in &table.cells {
            let (here, after) = rest.split_at(cell.chars.len().min(rest.len()));
            cells.push(here.to_vec());
            rest = after;
        }
        Held {
            cells,
            frame: table.bounds.bounds(),
        }
    }
}

impl Piece {
    fn top(&self) -> f64 {
        self.bounds.3
    }

    fn first(&self) -> usize {
        self.chars.first().copied().unwrap_or(usize::MAX)
    }

    fn middle(&self) -> f64 {
        (self.bounds.1 + self.bounds.3) / 2.0
    }
}

/// Blocks, before they are written out.
struct Draft {
    role: Role,
    section: usize,
    column: Option<usize>,
    pieces: Vec<Piece>,
    /// Whether it is pieces kept where their stream drew them
    /// ([`in_stream_place`]), which the next such piece of its role joins.
    placed: bool,
    /// Where it was taken from, which the order does not keep.
    place: Place,
}

/// What [`PageRegions`] reads of a block beside its [`InferredBlock`]: where
/// the inference took it from, which the order's own fields do not keep.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Place {
    /// For a held table's block, the frame its rules bound.
    pub(crate) frame: Option<(f64, f64, f64, f64)>,
    /// For a footnote, the column whose foot it was taken from, in reading
    /// order; `None` for one set below the columns, across the page.
    foot: Option<usize>,
    /// For running furniture, whether it stands in the head band.
    head: bool,
    /// Whether it keeps its stream place among the rest
    /// ([`in_stream_place`]).
    pub(crate) among: bool,
    /// The blocks of the page's text its first and its last line are of: two
    /// of the order's blocks that are both of one were cut apart by a gap, by
    /// a size, or by what keeps its stream place between them.
    pub(crate) from: (usize, usize),
}

/// An inferred order, and each block's [`Place`], one a block; the images
/// the page drew, and where the inference cut its body into columns.
pub(crate) struct Inferred {
    pub(crate) order: InferredOrder,
    pub(crate) places: Vec<Place>,
    /// Each image's box, as the interpretation kept it.
    images: Vec<(f64, f64, f64, f64)>,
    /// Each glyph's colour, where the interpretation kept them.
    colors: Vec<Option<Rgb>>,
    slots: Slots,
}

impl Inferred {
    /// The inference with the images and the colours `observed` kept, and a
    /// page that drew more images than the cap said to have kept none.
    fn with_ink(mut self, observed: Observed) -> Inferred {
        if observed.images_drawn > observed.held.max_table_rules {
            self.order.warnings.push(InferenceWarning::TooManyImages {
                images: observed.images_drawn,
            });
        }
        self.images = observed.images;
        self.colors = observed.colors;
        self
    }

    /// The page's blocks and `images` as a walk of its regions meets them,
    /// with a region for each of those images where [`crate::Page::regions`]
    /// would have it.
    pub(crate) fn walk(self, images: &[(f64, f64, f64, f64)]) -> Vec<Met> {
        let (regions, placed) = PageRegions::of(self.order, &self.places, images, &self.slots);
        let of: BTreeMap<usize, usize> = crate::sort::map(placed.into_iter().zip(0..));
        let met = regions.walk().into_iter().filter_map(|item| match item {
            RegionItem::Block(at) => Some(Met::Block(at)),
            RegionItem::Region(at) => of.get(&at).copied().map(Met::Image),
        });
        met.collect()
    }
}

/// What a walk of a page's regions meets ([`Inferred::walk`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Met {
    /// A block, by its place in the order.
    Block(usize),
    /// An image, by its place among those the walk was asked of.
    Image(usize),
}

/// Where the inference cut a page's body into columns: the cuts along `x`,
/// ascending, and whether the columns are read from the right.
#[derive(Clone, Debug, Default)]
struct Slots {
    cuts: Vec<f64>,
    rtl: bool,
}

impl Slots {
    /// The column, in reading order, that holds the span `x0..x1` between
    /// two cuts, or `None` when a cut falls inside it — the test a held
    /// table's frame is put to.
    fn holding(&self, x0: f64, x1: f64) -> Option<usize> {
        let next = self.cuts.partition_point(|cut| *cut <= x0);
        if self.cuts.get(next).is_some_and(|cut| *cut < x1) {
            return None;
        }
        Some(if self.rtl {
            self.cuts.len() - next
        } else {
            next
        })
    }
}

/// The order of `page`, as the stream gave it, every block
/// [`Role::Unplaced`] — what an inference that declines returns.
fn declined(
    page: &TextPage,
    reason: DeclineReason,
    mut warnings: Vec<InferenceWarning>,
) -> Inferred {
    let flat = flatten(page);
    let mut next = 0usize;
    let mut drafts = Vec::new();
    for (index, block) in page.blocks().iter().enumerate() {
        let pieces = block
            .lines
            .iter()
            .map(|line| {
                let chars: Vec<usize> = (next..next + line.chars.len()).collect();
                next += line.chars.len();
                piece_of(index, chars, line, &flat)
            })
            .collect();
        drafts.push(Draft {
            role: Role::Unplaced,
            section: 0,
            column: None,
            pieces,
            placed: false,
            place: Place::default(),
        });
    }
    warnings.push(InferenceWarning::Declined { reason });
    write_out(drafts, &flat, 1, warnings, &[])
}

/// Every character of `page`, in stream order.
fn flatten(page: &TextPage) -> Vec<&TextChar> {
    page.blocks()
        .iter()
        .flat_map(|b| b.lines.iter())
        .flat_map(|l| l.chars.iter())
        .collect()
}

/// The enclosing rectangle of `chars`, as `(x0, y0, x1, y1)`; the line's own
/// when no character's quad is finite.
fn bounds_of(chars: &[usize], flat: &[&TextChar], fallback: &Quad) -> (f64, f64, f64, f64) {
    let mut out: Option<(f64, f64, f64, f64)> = None;
    for at in chars {
        let Some(c) = flat.get(*at) else { continue };
        if !c.quad.is_finite() {
            continue;
        }
        let (x0, y0, x1, y1) = c.quad.bounds();
        out = Some(match out {
            None => (x0, y0, x1, y1),
            Some((a, b, c, d)) => (a.min(x0), b.min(y0), c.max(x1), d.max(y1)),
        });
    }
    out.unwrap_or_else(|| {
        let b = fallback.bounds();
        if [b.0, b.1, b.2, b.3].iter().all(|v| v.is_finite()) {
            b
        } else {
            (0.0, 0.0, 0.0, 0.0)
        }
    })
}

fn piece_of(block: usize, chars: Vec<usize>, line: &TextLine, flat: &[&TextChar]) -> Piece {
    let bounds = bounds_of(&chars, flat, &line.quad);
    let size = chars
        .iter()
        .filter_map(|at| flat.get(*at))
        .map(|c| c.size)
        .filter(|s| s.is_finite())
        .fold(0.0f64, f64::max);
    Piece {
        block,
        chars,
        bounds,
        size,
        wmode: line.wmode,
        rtl: line.rtl,
        table: None,
    }
}

/// How a line runs: along the page's `x` axis, at an angle, or down.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Run {
    Across,
    Angled,
    Down,
}

/// Whether `line` runs along the page's `x` axis, as the lines the inference
/// orders do.
pub(crate) fn runs_across(line: &TextLine) -> bool {
    run_of(line) == Run::Across
}

fn run_of(line: &TextLine) -> Run {
    if line.wmode == WritingMode::Vertical {
        return Run::Down;
    }
    for c in &line.chars {
        let (dx, dy) = (c.quad.lr.0 - c.quad.ll.0, c.quad.lr.1 - c.quad.ll.1);
        if !(dx.is_finite() && dy.is_finite()) || (dx.abs() < 1e-9 && dy.abs() < 1e-9) {
            continue;
        }
        // Within about six degrees of the page's `x` axis, running forwards.
        return if dx > 0.0 && dy.abs() <= dx * 0.1 {
            Run::Across
        } else {
            Run::Angled
        };
    }
    Run::Across
}

/// The median of `values`, or `None` for none.
fn median(mut values: Vec<f64>) -> Option<f64> {
    values.retain(|v| v.is_finite() && *v > 0.0);
    if values.is_empty() {
        return None;
    }
    crate::sort::by(&mut values, f64::total_cmp);
    values.get(values.len() / 2).copied()
}

/// Infers an order for the page `observed`, whose crop box is `frame`, beside
/// the margin lines of the pages around it, the ruled `tables` on it read as
/// units: a page that is mostly tables too, where `beside_tables` says their
/// reader has them.
fn infer(
    observed: &Observed,
    frame: (f64, f64, f64, f64),
    neighbours: &[(i64, &Margins)],
    tables: &[Held],
    beside_tables: bool,
) -> Inferred {
    let page = &observed.text;
    let flat = flatten(page);
    let mut warnings = Vec::new();
    if flat.is_empty() {
        warnings.push(InferenceWarning::NoBodyText);
        return Inferred {
            order: InferredOrder {
                columns: 1,
                warnings,
                ..InferredOrder::default()
            },
            places: Vec::new(),
            images: Vec::new(),
            colors: Vec::new(),
            slots: Slots::default(),
        };
    }

    // Tables first: the characters each held table claims, each claimed once;
    // never an artifact's, which keeps its stream place.
    let mut claimed: Vec<Option<usize>> = vec![None; flat.len()];
    let mut held_cells: Vec<Vec<Vec<usize>>> = Vec::with_capacity(tables.len());
    for (t, table) in tables.iter().enumerate() {
        let mut cells = Vec::with_capacity(table.cells.len());
        for cell in &table.cells {
            let mut kept = Vec::with_capacity(cell.len());
            for at in cell {
                if flat.get(*at).is_some_and(|c| c.artifact) {
                    continue;
                }
                if let Some(slot @ None) = claimed.get_mut(*at) {
                    *slot = Some(t);
                    kept.push(*at);
                }
            }
            cells.push(kept);
        }
        held_cells.push(cells);
    }
    let held = claimed.iter().filter(|c| c.is_some()).count();
    let found = held_cells
        .iter()
        .filter(|cells| cells.iter().any(|c| !c.is_empty()))
        .count();
    if found > 0 {
        warnings.push(InferenceWarning::TableSuspected { tables: found });
    }
    if held * 2 > flat.len() && !beside_tables {
        return declined(page, DeclineReason::Table, warnings);
    }

    // The page's lines outside the tables, with the stream index of every
    // character; and, for every character, the line of the page it is on.
    // What an `/Artifact` scope drew is set aside as pieces that keep their
    // stream place (MS-16): no furniture, column or body is read from it.
    let mut lines: Vec<Line<'_>> = Vec::new();
    let mut sources: Vec<(usize, &TextLine)> = Vec::new();
    let mut line_at: Vec<usize> = Vec::with_capacity(flat.len());
    let mut in_place: Vec<(Role, Piece)> = Vec::new();
    // Of a page that is mostly tables, how many lines they hold whole.
    let mut in_tables = 0usize;
    let mut next = 0usize;
    for (block, b) in page.blocks().iter().enumerate() {
        for source in &b.lines {
            let all = next..next + source.chars.len();
            next += source.chars.len();
            line_at.extend(all.clone().map(|_| sources.len()));
            sources.push((block, source));
            let (marked, chars): (Vec<usize>, Vec<usize>) = all
                .clone()
                .filter(|at| claimed.get(*at).is_none_or(Option::is_none))
                .partition(|at| flat.get(*at).is_some_and(|c| c.artifact));
            for run in stream_runs(marked) {
                in_place.push((Role::Artifact, piece_of(block, run, source, &flat)));
            }
            if chars.is_empty() && !all.is_empty() {
                let is_held = |at: usize| claimed.get(at).is_some_and(Option::is_some);
                in_tables += usize::from(beside_tables && all.clone().any(is_held));
                continue;
            }
            let bounds = bounds_of(&chars, &flat, &source.quad);
            lines.push(Line {
                block,
                chars,
                source,
                bounds,
            });
        }
    }

    let (mut across, mut angled, mut down) = (Vec::new(), Vec::new(), Vec::new());
    for (at, line) in lines.iter().enumerate() {
        match run_of(line.source) {
            Run::Across => across.push(at),
            Run::Angled => angled.push(at),
            Run::Down => down.push(at),
        }
    }
    let total = lines.len() + in_tables;
    if down.len() * 2 > total {
        return declined(page, DeclineReason::VerticalWriting, warnings);
    }
    if angled.len() * 2 > total {
        return declined(page, DeclineReason::RotatedText, warnings);
    }
    if !angled.is_empty() {
        warnings.push(InferenceWarning::RotatedText {
            lines: angled.len(),
        });
    }
    if !down.is_empty() {
        warnings.push(InferenceWarning::VerticalWriting { lines: down.len() });
    }

    let em = median(
        across
            .iter()
            .filter_map(|at| lines.get(*at))
            .map(|l| l.source.size)
            .collect(),
    )
    .unwrap_or(10.0);
    let rtl_page = {
        let rtl = across
            .iter()
            .filter_map(|at| lines.get(*at))
            .filter(|l| l.source.rtl)
            .count();
        rtl * 2 > across.len()
    };

    // Running heads, feet and page numbers, by their recurring on the pages
    // around this one: set aside before the columns are looked for, so a
    // head across the page is not taken for a spanner.
    let bands = Bands::of(frame);
    let compared = neighbours.iter().filter(|(_, m)| m.has_text).count();
    let (mut margin_at, mut margin_lines) = (Vec::new(), Vec::new());
    for at in &across {
        let Some(line) = lines.get(*at) else { continue };
        if let Some(here) = MarginLine::of(line.source, line.bounds, &bands) {
            margin_at.push(*at);
            margin_lines.push(here);
        }
    }
    let mut running: Vec<(usize, Role, bool)> = Vec::new(); // (line, role, top)
    let mut furniture_line = vec![false; lines.len()];
    let roles = margin_roles(&margin_lines, neighbours, em);
    for ((at, here), role) in margin_at.iter().zip(&margin_lines).zip(roles) {
        if let Some(role) = role {
            running.push((*at, role, here.top));
            if let Some(slot) = furniture_line.get_mut(*at) {
                *slot = true;
            }
        }
    }
    let body: Vec<&Line<'_>> = across
        .iter()
        .filter(|at| !furniture_line.get(**at).copied().unwrap_or(false))
        .filter_map(|at| lines.get(*at))
        .collect();

    // Each held table's lines: a cell's characters cut where the page's line
    // changes, in the table's order.
    let mut held_pieces: Vec<Vec<Piece>> = Vec::with_capacity(held_cells.len());
    for (t, cells) in held_cells.iter().enumerate() {
        let mut pieces = Vec::new();
        for cell in cells {
            let mut run: Vec<usize> = Vec::new();
            for at in cell {
                let same = run
                    .last()
                    .is_some_and(|prev| line_at.get(*prev) == line_at.get(*at));
                if !same && !run.is_empty() {
                    pieces.extend(table_piece(
                        t,
                        std::mem::take(&mut run),
                        &line_at,
                        &sources,
                        &flat,
                    ));
                }
                run.push(*at);
            }
            pieces.extend(table_piece(t, run, &line_at, &sources, &flat));
        }
        held_pieces.push(pieces);
    }

    // Columns. A held table occupies its whole frame — its rules and the
    // white of its cells are the table's, not a gap — so the column it is
    // set in is not taken for open space, and the gaps between its own
    // columns are not taken for the page's.
    let frames: Vec<(f64, f64, f64, f64)> = held_pieces
        .iter()
        .zip(tables)
        .filter(|(pieces, _)| !pieces.is_empty())
        .map(|(_, table)| {
            let (x0, y0, x1, y1) = table.frame;
            (x0, x1, y0, y1)
        })
        .collect();
    let columns = if body.len() < MIN_COLUMN_LINES {
        warnings.push(InferenceWarning::PageTooSparse { lines: body.len() });
        Columns::default()
    } else {
        find_columns(&body, &flat, em, &frames)
    };
    if let Some(gap) = columns.near_miss {
        warnings.push(InferenceWarning::ColumnsAmbiguous { gap });
    }
    let count = columns.cuts.len() + 1;

    // Each body line to its column, cut where it runs across a gap without
    // touching it, or held whole as a spanner where it does touch it.
    let mut placed: Vec<(Option<usize>, Piece)> = Vec::new();
    for line in &body {
        for (column, chars) in columns.split(line, &flat) {
            let column = column.map(|c| if rtl_page { count - 1 - c } else { c });
            placed.push((column, piece_of(line.block, chars, line.source, &flat)));
        }
    }

    // Each held table as one unit, in its column — or across the columns,
    // where its frame crosses a gap — its lines in its own order.
    for (pieces, table) in held_pieces.into_iter().zip(tables) {
        let (x0, _, x1, _) = table.frame;
        let column = columns
            .holding(x0, x1)
            .map(|c| if rtl_page { count - 1 - c } else { c });
        placed.extend(pieces.into_iter().map(|piece| (column, piece)));
    }

    let drafts = order_body(placed, count, em);

    // Footnotes leave the body before anything else is decided about it, so
    // a note in the foot band is a note and not an unplaced margin block. A
    // held table's own rules are no footnote separator.
    let rules = observed.rules.iter();
    let rules: Vec<TableRule> = rules
        .filter(|r| !tables.iter().any(|t| rules_table(r, t.frame, em)))
        .copied()
        .collect();
    let (mut drafts, notes) = footnotes(drafts, &flat, &rules, em);

    // With nothing to compare, a block lying wholly in a margin band is
    // neither body nor furniture by any evidence there is.
    if compared < RUNNING_REPEATS {
        let mut unplaced = 0usize;
        for draft in &mut drafts {
            if draft.role == Role::Body
                && draft.pieces.iter().all(|p| bands.holds(p.bounds).is_some())
            {
                draft.role = Role::Unplaced;
                unplaced += 1;
            }
        }
        if unplaced > 0 {
            warnings.push(InferenceWarning::NoCrossPageEvidence {
                pages: compared,
                blocks: unplaced,
            });
        }
    }

    // The furniture: heads first and feet last, each across the page in the
    // order it is read.
    let furniture = |top: bool| -> Vec<Draft> {
        let mut found: Vec<(Role, Piece)> = running
            .iter()
            .filter(|(_, _, t)| *t == top)
            .filter_map(|(at, role, _)| {
                let line = lines.get(*at)?;
                Some((
                    *role,
                    piece_of(line.block, line.chars.clone(), line.source, &flat),
                ))
            })
            .collect();
        crate::sort::by(&mut found, |a, b| {
            let (x, y) = (a.1.bounds.0, b.1.bounds.0);
            if rtl_page {
                y.total_cmp(&x)
            } else {
                x.total_cmp(&y)
            }
        });
        found
            .into_iter()
            .map(|(role, piece)| Draft {
                role,
                section: 0,
                column: None,
                pieces: vec![piece],
                placed: false,
                place: Place {
                    head: top,
                    ..Place::default()
                },
            })
            .collect()
    };
    let heads = furniture(true);
    let mut feet = furniture(false);
    let last = drafts.last().map_or(0, |d| d.section);
    for foot in &mut feet {
        foot.section = last;
    }
    let drafts: Vec<Draft> = heads
        .into_iter()
        .chain(drafts)
        .chain(notes)
        .chain(feet)
        .collect();

    // Lines nothing here orders, where their stream drew them among the rest.
    in_place.extend(
        angled
            .iter()
            .chain(down.iter())
            .filter_map(|at| lines.get(*at))
            .map(|line| {
                (
                    Role::Unplaced,
                    piece_of(line.block, line.chars.clone(), line.source, &flat),
                )
            }),
    );

    let frames: Vec<(f64, f64, f64, f64)> = tables.iter().map(|table| table.frame).collect();
    let mut inferred = write_out(
        in_stream_place(drafts, in_place),
        &flat,
        count,
        warnings,
        &frames,
    );
    inferred.slots = Slots {
        cuts: columns.cuts,
        rtl: rtl_page,
    };
    inferred
}

/// `indices`, ascending, cut into runs of consecutive stream positions.
fn stream_runs(indices: Vec<usize>) -> Vec<Vec<usize>> {
    let mut runs: Vec<Vec<usize>> = Vec::new();
    for at in indices {
        match runs.last_mut() {
            Some(run) if run.last().is_some_and(|last| last + 1 == at) => run.push(at),
            _ => runs.push(vec![at]),
        }
    }
    runs
}

/// `drafts` with each of `placed` set among them where its stream drew it
/// (MS-16): after the piece holding the last character the stream drew before
/// it, a draft split there where that piece is not its last, and first where
/// the stream drew none of theirs before it. Pieces set after one piece keep
/// the stream's order, one block a role. Every other piece keeps its place,
/// so a page whose pieces are in stream order stays so with these among them.
///
/// `O(n log n)` in the characters: each placed piece finds the character
/// before it by a binary search over the drafts' characters in stream order.
fn in_stream_place(drafts: Vec<Draft>, mut placed: Vec<(Role, Piece)>) -> Vec<Draft> {
    if placed.is_empty() {
        return drafts;
    }
    crate::sort::by_key(&mut placed, |(_, piece)| piece.first());
    // Each piece of the drafts in order is a slot; each character, its slot.
    let mut by_stream: Vec<(usize, usize)> = Vec::new();
    let mut slots = 0usize;
    for draft in &drafts {
        for piece in &draft.pieces {
            by_stream.extend(piece.chars.iter().map(|at| (*at, slots)));
            slots += 1;
        }
    }
    crate::sort::ascending(&mut by_stream);
    let mut after: BTreeMap<Option<usize>, Vec<(Role, Piece)>> = BTreeMap::new();
    for (role, piece) in placed {
        let first = piece.first();
        let before = by_stream.partition_point(|(at, _)| *at < first);
        let slot = before
            .checked_sub(1)
            .and_then(|at| by_stream.get(at))
            .map(|(_, slot)| *slot);
        after.entry(slot).or_default().push((role, piece));
    }

    let emit = |out: &mut Vec<Draft>, group: Vec<(Role, Piece)>, section: usize| {
        for (role, piece) in group {
            match out.last_mut() {
                Some(last) if last.role == role && last.column.is_none() && last.placed => {
                    last.pieces.push(piece);
                }
                _ => out.push(Draft {
                    role,
                    section,
                    column: None,
                    pieces: vec![piece],
                    placed: true,
                    place: Place::default(),
                }),
            }
        }
    };
    let mut out: Vec<Draft> = Vec::with_capacity(drafts.len() + after.len());
    if let Some(group) = after.remove(&None) {
        emit(&mut out, group, drafts.first().map_or(0, |d| d.section));
    }
    let mut slot = 0usize;
    for draft in drafts {
        let Draft {
            role,
            section,
            column,
            pieces,
            placed,
            place,
        } = draft;
        let mut run: Vec<Piece> = Vec::new();
        for piece in pieces {
            run.push(piece);
            let here = slot;
            slot += 1;
            if let Some(group) = after.remove(&Some(here)) {
                out.push(Draft {
                    role,
                    section,
                    column,
                    pieces: std::mem::take(&mut run),
                    placed,
                    place,
                });
                emit(&mut out, group, section);
            }
        }
        if !run.is_empty() {
            out.push(Draft {
                role,
                section,
                column,
                pieces: run,
                placed,
                place,
            });
        }
    }
    out
}

/// The body, ordered: section by section down the page — a section being what
/// lies between two lines that cross a column gap — each section's columns in
/// reading order, and each spanner before the section under it.
///
/// `O(n log n)` in the pieces: a piece's section is a binary search, and only
/// the `(section, column)` cells that hold something exist, because a hostile
/// page could otherwise ask for a grid of every spanner by every column.
fn order_body(placed: Vec<(Option<usize>, Piece)>, columns: usize, em: f64) -> Vec<Draft> {
    let tolerance = ROW_TOLERANCE_EMS * em;
    let (spanners, pieces): (Vec<_>, Vec<_>) =
        placed.into_iter().partition(|(column, _)| column.is_none());
    // Each spanner is a unit of its own, and a held table across the columns
    // is one unit.
    let spanners = spanner_units(spanners.into_iter().map(|(_, p)| p).collect(), tolerance);

    // A piece's section is how many spanners stand above it.
    let mut mids: Vec<f64> = spanners.iter().map(|unit| unit_middle(unit)).collect();
    crate::sort::by(&mut mids, f64::total_cmp);
    let section_of = |piece: &Piece| -> usize {
        let mid = piece.middle();
        mids.len() - mids.partition_point(|m| *m <= mid)
    };

    // (section, column) -> the pieces in it.
    let mut cells: BTreeMap<(usize, usize), Vec<Piece>> = BTreeMap::new();
    for (column, piece) in pieces {
        let column = column.unwrap_or(0).min(columns.saturating_sub(1));
        cells
            .entry((section_of(&piece), column))
            .or_default()
            .push(piece);
    }

    // Spanners with no section between them are one run, so a full-width
    // paragraph of several lines is one block rather than one per line. A run
    // heads the band under it.
    let mut drafts = Vec::new();
    let mut spanners = spanners.into_iter();
    let mut emitted = 0usize;
    let mut band = 0usize;
    for ((section, column), cell) in cells {
        if emitted < section {
            let run: Vec<Vec<Piece>> = spanners.by_ref().take(section - emitted).collect();
            emitted = section;
            if !run.is_empty() {
                band += 1;
                push_units(&mut drafts, run, band, None);
            }
        }
        for unit in units(cell, tolerance) {
            push_units(&mut drafts, vec![unit], band, Some(column));
        }
    }
    let rest: Vec<Vec<Piece>> = spanners.collect();
    if !rest.is_empty() {
        let band = if drafts.is_empty() { band } else { band + 1 };
        push_units(&mut drafts, rest, band, None);
    }
    // Bands are counted from 0 at the top of the page.
    if let Some(first) = drafts.first().map(|d| d.section) {
        for draft in &mut drafts {
            draft.section -= first;
        }
    }
    drafts
}

/// `pieces` grouped by the stream block they came from — a held table's by
/// its table — each group ordered down the page, a table's left in its own
/// order, and the groups ordered by their tops: the row tolerance leaving
/// the stream's order wherever two stand level.
fn units(pieces: Vec<Piece>, tolerance: f64) -> Vec<Vec<Piece>> {
    let mut groups: Vec<Vec<Piece>> = Vec::new();
    let mut by_block: BTreeMap<(bool, usize), usize> = BTreeMap::new();
    for piece in pieces {
        let key = match piece.table {
            Some(table) => (true, table),
            None => (false, piece.block),
        };
        match by_block.get(&key).and_then(|at| groups.get_mut(*at)) {
            Some(group) => group.push(piece),
            None => {
                by_block.insert(key, groups.len());
                groups.push(vec![piece]);
            }
        }
    }
    for group in &mut groups {
        if !is_table(group) {
            order_rows(group, tolerance);
        }
    }
    // A stream block the text device ran through a table — a line set close
    // above it and one close below — is two units, cut where the table
    // stands, so the table is read between them.
    let mut mids: Vec<f64> = groups
        .iter()
        .filter(|g| is_table(g))
        .map(|g| unit_middle(g))
        .collect();
    if !mids.is_empty() {
        crate::sort::by(&mut mids, f64::total_cmp);
        let between = |above: f64, below: f64| {
            let from = mids.partition_point(|m| *m <= below);
            mids.get(from).is_some_and(|m| *m < above)
        };
        let mut cut = Vec::with_capacity(groups.len());
        for group in groups {
            if is_table(&group) {
                cut.push(group);
                continue;
            }
            let mut current: Vec<Piece> = Vec::new();
            for piece in group {
                if current
                    .last()
                    .is_some_and(|prev| between(prev.middle(), piece.middle()))
                {
                    cut.push(std::mem::take(&mut current));
                }
                current.push(piece);
            }
            cut.push(current);
        }
        groups = cut;
    }
    sort_units(groups, tolerance)
}

/// Spanners, each a unit of its own except a held table's lines, which are
/// one unit in the table's order; ordered down the page.
fn spanner_units(spanners: Vec<Piece>, tolerance: f64) -> Vec<Vec<Piece>> {
    let mut units: Vec<Vec<Piece>> = Vec::new();
    let mut tables: BTreeMap<usize, usize> = BTreeMap::new();
    for piece in spanners {
        let Some(table) = piece.table else {
            units.push(vec![piece]);
            continue;
        };
        match tables.get(&table).and_then(|at| units.get_mut(*at)) {
            Some(unit) => unit.push(piece),
            None => {
                tables.insert(table, units.len());
                units.push(vec![piece]);
            }
        }
    }
    sort_units(units, tolerance)
}

/// Units ordered by their tops, descending, with the units whose tops lie
/// within `tolerance` of a row's first kept in stream order.
fn sort_units(units: Vec<Vec<Piece>>, tolerance: f64) -> Vec<Vec<Piece>> {
    let top = |g: &Vec<Piece>| g.iter().map(Piece::top).fold(f64::NEG_INFINITY, f64::max);
    let first = |g: &Vec<Piece>| g.iter().map(Piece::first).min().unwrap_or(usize::MAX);
    let mut keyed: Vec<(f64, usize, Vec<Piece>)> =
        units.into_iter().map(|g| (top(&g), first(&g), g)).collect();
    crate::sort::by(&mut keyed, |a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    cluster_rows(&mut keyed, tolerance, |k| k.0, |k| k.1);
    keyed.into_iter().map(|(_, _, g)| g).collect()
}

/// Whether a unit is a held table's.
fn is_table(unit: &[Piece]) -> bool {
    unit.first().is_some_and(|p| p.table.is_some())
}

/// The middle of a unit's extent down the page.
fn unit_middle(unit: &[Piece]) -> f64 {
    let low = unit
        .iter()
        .map(|p| p.bounds.1)
        .fold(f64::INFINITY, f64::min);
    let high = unit
        .iter()
        .map(|p| p.bounds.3)
        .fold(f64::NEG_INFINITY, f64::max);
    (low + high) / 2.0
}

/// Appends a run of units: a held table as one [`Role::Table`] block, and the
/// pieces between tables cut into body blocks.
fn push_units(
    drafts: &mut Vec<Draft>,
    units: Vec<Vec<Piece>>,
    section: usize,
    column: Option<usize>,
) {
    let mut loose: Vec<Piece> = Vec::new();
    for unit in units {
        if is_table(&unit) {
            push_blocks(
                drafts,
                std::mem::take(&mut loose),
                Role::Body,
                section,
                column,
            );
            drafts.push(Draft {
                role: Role::Table,
                section,
                column,
                pieces: unit,
                placed: false,
                place: Place::default(),
            });
        } else {
            loose.extend(unit);
        }
    }
    push_blocks(drafts, loose, Role::Body, section, column);
}

/// One line of a held table's cell: the run `chars`, all on one line of the
/// page.
fn table_piece(
    table: usize,
    chars: Vec<usize>,
    line_at: &[usize],
    sources: &[(usize, &TextLine)],
    flat: &[&TextChar],
) -> Option<Piece> {
    let (block, source) = sources.get(*line_at.get(*chars.first()?)?)?;
    let mut piece = piece_of(*block, chars, source, flat);
    piece.table = Some(table);
    Some(piece)
}

/// Whether `rule` is one of the rules of the table whose frame is `frame`:
/// within half an em of it ([`crate::tables::LATTICE_MERGE_EMS`]).
fn rules_table(rule: &TableRule, frame: (f64, f64, f64, f64), em: f64) -> bool {
    let reach = crate::tables::LATTICE_MERGE_EMS * em;
    let (x0, y0, x1, y1) = frame;
    let (along, across) = if rule.horizontal {
        ((x0, x1), (y0, y1))
    } else {
        ((y0, y1), (x0, x1))
    };
    rule.at >= across.0 - reach
        && rule.at <= across.1 + reach
        && rule.from >= along.0 - reach
        && rule.to <= along.1 + reach
}

/// Orders pieces down the page: by top, descending, with pieces whose tops
/// are within `tolerance` of the row's first kept in stream order.
fn order_rows(pieces: &mut [Piece], tolerance: f64) {
    crate::sort::by(pieces, |a, b| {
        b.top().total_cmp(&a.top()).then(a.first().cmp(&b.first()))
    });
    cluster_rows(pieces, tolerance, Piece::top, Piece::first);
}

/// Within each run of `items` (already sorted by `top` descending) whose tops
/// lie within `tolerance` of the run's first, restores stream order by
/// `first`.
fn cluster_rows<T>(
    items: &mut [T],
    tolerance: f64,
    top: impl Fn(&T) -> f64,
    first: impl Fn(&T) -> usize,
) {
    let mut start = 0usize;
    while start < items.len() {
        let Some(head) = items.get(start).map(&top) else {
            break;
        };
        let mut end = start + 1;
        while items
            .get(end)
            .is_some_and(|item| head - top(item) <= tolerance)
        {
            end += 1;
        }
        if let Some(run) = items.get_mut(start..end) {
            crate::sort::by_key(run, |item| first(item));
        }
        start = end;
    }
}

/// Cuts an ordered run of pieces into blocks at vertical gaps and size
/// changes, and appends them.
fn push_blocks(
    drafts: &mut Vec<Draft>,
    pieces: Vec<Piece>,
    role: Role,
    section: usize,
    column: Option<usize>,
) {
    let mut current: Vec<Piece> = Vec::new();
    for piece in pieces {
        let breaks = current.last().is_some_and(|prev| {
            let height = (prev.bounds.3 - prev.bounds.1).max(prev.size).max(1.0);
            let gap = (prev.bounds.1 - piece.bounds.3)
                .abs()
                .min((piece.bounds.1 - prev.bounds.3).abs());
            let (a, b) = (prev.size.max(1e-9), piece.size.max(1e-9));
            gap > height * BLOCK_GAP_LINES || a.min(b) / a.max(b) < BLOCK_SIZE_RATIO
        });
        if breaks {
            drafts.push(Draft {
                role,
                section,
                column,
                pieces: std::mem::take(&mut current),
                placed: false,
                place: Place::default(),
            });
        }
        current.push(piece);
    }
    if !current.is_empty() {
        drafts.push(Draft {
            role,
            section,
            column,
            pieces: current,
            placed: false,
            place: Place::default(),
        });
    }
}

/// The drafts as an [`InferredOrder`].
///
/// Beside it, each block's [`Place`]: the draft's, a held table's block's
/// frame read from `frames` by the table its pieces are lines of, and whether
/// the block keeps its stream place.
fn write_out(
    drafts: Vec<Draft>,
    flat: &[&TextChar],
    columns: usize,
    warnings: Vec<InferenceWarning>,
    frames: &[(f64, f64, f64, f64)],
) -> Inferred {
    let mut permutation = Vec::with_capacity(flat.len());
    let mut blocks = Vec::with_capacity(drafts.len());
    let mut places = Vec::with_capacity(drafts.len());
    for draft in drafts {
        if draft.pieces.is_empty() {
            continue;
        }
        let block = |piece: Option<&Piece>| piece.map_or(0, |piece| piece.block);
        places.push(Place {
            frame: draft
                .pieces
                .first()
                .and_then(|piece| piece.table)
                .and_then(|table| frames.get(table).copied()),
            among: draft.placed,
            from: (block(draft.pieces.first()), block(draft.pieces.last())),
            ..draft.place
        });
        let start = permutation.len();
        let mut lines = Vec::with_capacity(draft.pieces.len());
        for piece in &draft.pieces {
            let chars: Vec<TextChar> = piece
                .chars
                .iter()
                .filter_map(|at| flat.get(*at).map(|c| (*c).clone()))
                .collect();
            permutation.extend(piece.chars.iter().copied());
            let (x0, y0, x1, y1) = piece.bounds;
            lines.push(TextLine {
                text: chars.iter().map(|c| c.text.as_str()).collect(),
                chars,
                quad: rect_quad(x0, y0, x1, y1),
                wmode: piece.wmode,
                rtl: piece.rtl,
                size: piece.size,
            });
        }
        let (x0, y0, x1, y1) = draft.pieces.iter().fold(
            (
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ),
            |(a, b, c, d), p| {
                (
                    a.min(p.bounds.0),
                    b.min(p.bounds.1),
                    c.max(p.bounds.2),
                    d.max(p.bounds.3),
                )
            },
        );
        blocks.push(InferredBlock {
            role: draft.role,
            section: draft.section,
            column: draft.column,
            lines,
            quad: rect_quad(x0, y0, x1, y1),
            start,
        });
    }
    Inferred {
        order: InferredOrder {
            blocks,
            columns,
            permutation,
            warnings,
        },
        places,
        images: Vec::new(),
        colors: Vec::new(),
        slots: Slots::default(),
    }
}

fn rect_quad(x0: f64, y0: f64, x1: f64, y1: f64) -> Quad {
    Quad {
        ul: (x0, y1),
        ur: (x1, y1),
        ll: (x0, y0),
        lr: (x1, y0),
    }
}

// ---------------------------------------------------------------------------
// Footnotes
// ---------------------------------------------------------------------------

/// The baseline of a piece: the median of its characters' origins.
fn baseline(piece: &Piece, flat: &[&TextChar]) -> f64 {
    let mut ys: Vec<f64> = piece
        .chars
        .iter()
        .filter_map(|at| flat.get(*at))
        .map(|c| c.origin.1)
        .filter(|y| y.is_finite())
        .collect();
    crate::sort::by(&mut ys, f64::total_cmp);
    ys.get(ys.len() / 2).copied().unwrap_or(piece.bounds.1)
}

/// Whether the character at `at` stands [`RAISE_EMS`] of its line's size or
/// more above the line's baseline.
fn raised(at: usize, base: f64, size: f64, flat: &[&TextChar]) -> bool {
    flat.get(at).is_some_and(|c| {
        c.origin.1 - base >= RAISE_EMS * size.max(1e-9) && !c.text.trim().is_empty()
    })
}

/// The raised marks of a piece, in its order: runs of raised glyphs, each
/// with the place of its first character.
fn raised_marks(piece: &Piece, flat: &[&TextChar]) -> Vec<(String, usize)> {
    let base = baseline(piece, flat);
    let mut out: Vec<(String, usize)> = Vec::new();
    let mut open = false;
    for at in &piece.chars {
        if raised(*at, base, piece.size, flat) {
            let text = flat.get(*at).map_or("", |c| c.text.as_str());
            match (open, out.last_mut()) {
                (true, Some((mark, _))) => mark.push_str(text),
                _ => out.push((text.to_owned(), *at)),
            }
            open = true;
        } else {
            open = false;
        }
    }
    out
}

/// Whether the first glyph of `piece` that is not a space is raised: a note
/// opening with its marker.
fn opens_raised(piece: &Piece, flat: &[&TextChar]) -> bool {
    let base = baseline(piece, flat);
    piece
        .chars
        .iter()
        .find(|at| flat.get(**at).is_some_and(|c| !c.text.trim().is_empty()))
        .is_some_and(|at| raised(*at, base, piece.size, flat))
}

/// The marker a note opens with: its leading raised glyphs, or a short
/// leading numeral or symbol set on the baseline; `None` for neither.
fn opening_mark(piece: &Piece, flat: &[&TextChar]) -> Option<String> {
    let base = baseline(piece, flat);
    let mut chars = piece
        .chars
        .iter()
        .filter(|at| flat.get(**at).is_some_and(|c| !c.text.trim().is_empty()));
    let first = *chars.next()?;
    if raised(first, base, piece.size, flat) {
        let mut mark: String = flat.get(first).map(|c| c.text.clone()).unwrap_or_default();
        for at in piece.chars.iter().skip_while(|a| **a != first).skip(1) {
            if !raised(*at, base, piece.size, flat) {
                break;
            }
            mark.push_str(flat.get(*at).map_or("", |c| c.text.as_str()));
        }
        return Some(mark);
    }
    // A marker on the baseline: up to three digits or note symbols, then a
    // space.
    let text: String = piece
        .chars
        .iter()
        .filter_map(|at| flat.get(*at))
        .map(|c| c.text.as_str())
        .collect();
    let head: String = text
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit() || "*\u{2020}\u{2021}\u{a7}\u{b6}".contains(*c))
        .collect();
    let rest = text.trim_start().get(head.len()..).unwrap_or("");
    (!head.is_empty()
        && head.chars().count() <= 3
        && rest.starts_with(|c: char| c.is_whitespace() || c == '.'))
    .then_some(head)
}

/// Takes the footnotes out of `drafts`: in the page's last band, the run of
/// blocks at the foot of each column — and below every column, across the
/// page — set at most [`FOOTNOTE_SIZE_RATIO`] of the body's size, under a
/// horizontal rule at least [`SEPARATOR_SHARE`] of the column wide or opening
/// with a raised marker. A run is cut into one note per marker. The notes come
/// back in the order of their reference marks — the raised glyph with the
/// same text in the body — and in position order where none was found.
fn footnotes(
    drafts: Vec<Draft>,
    flat: &[&TextChar],
    rules: &[TableRule],
    em: f64,
) -> (Vec<Draft>, Vec<Draft>) {
    let limit = FOOTNOTE_SIZE_RATIO * em;
    let small = |d: &Draft| {
        d.role == Role::Body
            && !d.pieces.is_empty()
            && d.pieces
                .iter()
                .all(|p| p.size > 0.0 && p.size <= limit + 1e-9)
    };
    // A held table is read as the body is, and is never small.
    let read = |d: &Draft| matches!(d.role, Role::Body | Role::Table);
    let last_section = drafts
        .iter()
        .filter(|d| read(d))
        .map(|d| d.section)
        .max()
        .unwrap_or(0);
    // The groups of the last band, by column (`None` for what crosses the
    // columns), each as the indices of its drafts in order.
    let mut groups: BTreeMap<Option<usize>, Vec<usize>> = BTreeMap::new();
    for (at, draft) in drafts.iter().enumerate() {
        if draft.section == last_section && read(draft) {
            groups.entry(draft.column).or_default().push(at);
        }
    }
    let any_body = drafts.iter().any(|d| d.role == Role::Body && !small(d));
    let mut taken: Vec<usize> = Vec::new();
    if any_body {
        for members in groups.values() {
            let trailing: Vec<usize> = members
                .iter()
                .rev()
                .take_while(|at| drafts.get(**at).is_some_and(small))
                .copied()
                .collect();
            let Some(&top_at) = trailing.last() else {
                continue;
            };
            let Some(top) = drafts.get(top_at) else {
                continue;
            };
            let candidates_top = top
                .pieces
                .iter()
                .map(|p| p.bounds.3)
                .fold(f64::NEG_INFINITY, f64::max);
            // What stands above the run: the column's last block that is not
            // small, or nothing.
            let above = members
                .iter()
                .rev()
                .skip(trailing.len())
                .find_map(|at| drafts.get(*at))
                .map(|d| {
                    d.pieces
                        .iter()
                        .map(|p| p.bounds.1)
                        .fold(f64::INFINITY, f64::min)
                });
            let (left, right) = members
                .iter()
                .filter_map(|at| drafts.get(*at))
                .flat_map(|d| d.pieces.iter())
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
                    (a.min(p.bounds.0), b.max(p.bounds.2))
                });
            let width = (right - left).max(0.0);
            let separated = rules.iter().any(|r| {
                r.horizontal
                    && r.at >= candidates_top
                    && above.is_none_or(|bottom| r.at <= bottom)
                    && r.to - r.from >= SEPARATOR_SHARE * width
                    && r.from < right
                    && r.to > left
            });
            let marked = top.pieces.first().is_some_and(|p| opens_raised(p, flat));
            if separated || marked {
                taken.extend(trailing);
            }
        }
    }
    if taken.is_empty() {
        return (drafts, Vec::new());
    }
    crate::sort::ascending(&mut taken);
    // The notes, cut at every piece that opens with a raised marker.
    let mut body = Vec::with_capacity(drafts.len());
    let mut notes: Vec<(Option<String>, Draft)> = Vec::new();
    for (at, draft) in drafts.into_iter().enumerate() {
        if taken.binary_search(&at).is_err() {
            body.push(draft);
            continue;
        }
        let (section, foot) = (draft.section, draft.column);
        let mut current: Option<(Option<String>, Vec<Piece>)> = None;
        for piece in draft.pieces {
            let opens = opens_raised(&piece, flat);
            if opens || current.is_none() {
                if let Some((mark, pieces)) = current.take() {
                    notes.push((mark, note(pieces, section, foot)));
                }
                current = Some((opening_mark(&piece, flat), vec![piece]));
            } else if let Some((_, pieces)) = current.as_mut() {
                pieces.push(piece);
            }
        }
        if let Some((mark, pieces)) = current {
            notes.push((mark, note(pieces, section, foot)));
        }
    }
    // Reference marks in the body, by their place in the order read.
    let mut marks: BTreeMap<String, usize> = BTreeMap::new();
    let mut place = 0usize;
    for draft in &body {
        for piece in &draft.pieces {
            for (mark, _) in raised_marks(piece, flat) {
                marks.entry(mark).or_insert(place);
                place += 1;
            }
        }
    }
    let mut keyed: Vec<(usize, usize, Draft)> = notes
        .into_iter()
        .enumerate()
        .map(|(at, (mark, draft))| {
            let key = mark
                .and_then(|m| marks.get(&m).copied())
                .unwrap_or(usize::MAX);
            (key, at, draft)
        })
        .collect();
    crate::sort::by_key(&mut keyed, |(key, at, _)| (*key, *at));
    (body, keyed.into_iter().map(|(_, _, d)| d).collect())
}

/// A footnote block, taken from the foot of the column `foot` names, or from
/// below the columns where it names none.
fn note(pieces: Vec<Piece>, section: usize, foot: Option<usize>) -> Draft {
    Draft {
        role: Role::Footnote,
        section,
        column: None,
        pieces,
        placed: false,
        place: Place {
            foot,
            ..Place::default()
        },
    }
}

// ---------------------------------------------------------------------------
// Running heads, feet and page numbers
// ---------------------------------------------------------------------------

/// A page's two margin bands, as `y` ranges in its own coordinates.
struct Bands {
    /// Lines wholly at or above this are in the top band.
    top: f64,
    /// Lines wholly at or below this are in the foot band.
    foot: f64,
}

impl Bands {
    fn of(frame: (f64, f64, f64, f64)) -> Bands {
        let (_, y0, _, y1) = frame;
        let band = (y1 - y0).abs() * MARGIN_BAND;
        Bands {
            top: y0.max(y1) - band,
            foot: y0.min(y1) + band,
        }
    }

    /// `Some(true)` for a rectangle wholly in the top band, `Some(false)` for
    /// one wholly in the foot band.
    fn holds(&self, (_, y0, _, y1): (f64, f64, f64, f64)) -> Option<bool> {
        if !(y0.is_finite() && y1.is_finite()) {
            return None;
        }
        if y0.min(y1) >= self.top {
            Some(true)
        } else if y0.max(y1) <= self.foot {
            Some(false)
        } else {
            None
        }
    }
}

/// The lines of a page that lie wholly in a margin band, which is all of a
/// neighbouring page the inference reads.
#[derive(Clone, Debug, Default)]
pub(crate) struct Margins {
    lines: Vec<MarginLine>,
    /// Whether the page has any text at all: a page of pictures is no
    /// evidence that a head does not recur.
    has_text: bool,
}

impl Margins {
    fn of(page: &TextPage, frame: (f64, f64, f64, f64)) -> Margins {
        let bands = Bands::of(frame);
        let mut out = Margins::default();
        for line in page.lines() {
            // Furniture recurs in what no `/Artifact` scope marked alone, and
            // what one did is no evidence for or against it (MS-16).
            if line.chars.iter().all(|c| c.artifact) {
                continue;
            }
            out.has_text = true;
            if run_of(line) != Run::Across {
                continue;
            }
            let (x0, y0, x1, y1) = line.quad.bounds();
            if let Some(here) = MarginLine::of(line, (x0, y0, x1, y1), &bands) {
                out.lines.push(here);
            }
        }
        out
    }
}

/// One line in a margin band, as it is compared across pages.
#[derive(Clone, Debug)]
struct MarginLine {
    /// The top band, or the foot.
    top: bool,
    /// The text, trimmed, with every decimal digit written `#` and every run
    /// of white space one space — so "Page 3 of 9" and "Page 4 of 9" recur.
    masked: String,
    /// The value, when the text is a numeral and nothing else.
    numeral: Option<i64>,
    bounds: (f64, f64, f64, f64),
}

impl MarginLine {
    fn of(line: &TextLine, bounds: (f64, f64, f64, f64), bands: &Bands) -> Option<MarginLine> {
        let top = bands.holds(bounds)?;
        let mut masked = String::new();
        for word in line.text.split_whitespace() {
            if !masked.is_empty() {
                masked.push(' ');
            }
            masked.extend(
                word.chars()
                    .map(|c| if c.is_ascii_digit() { '#' } else { c }),
            );
        }
        if masked.is_empty() {
            return None;
        }
        Some(MarginLine {
            top,
            masked,
            numeral: numeral(&line.text),
            bounds,
        })
    }

    /// Halfway up the line: the height two margin lines are compared at.
    fn middle(&self) -> f64 {
        (self.bounds.1 + self.bounds.3) / 2.0
    }
}

/// Where along `x` two margin lines are compared: a left edge, a right edge,
/// or a centre — written as the sum of the two edges, so its reach is two ems.
#[derive(Clone, Copy)]
enum Edge {
    Left,
    Right,
    Centre,
}

impl Edge {
    fn of(self, (x0, _, x1, _): (f64, f64, f64, f64)) -> f64 {
        match self {
            Edge::Left => x0,
            Edge::Right => x1,
            Edge::Centre => x0 + x1,
        }
    }

    fn reach(self, em: f64) -> f64 {
        match self {
            Edge::Left | Edge::Right => em,
            Edge::Centre => 2.0 * em,
        }
    }
}

/// What each of `here` is, judged against the same band of `neighbours`, each
/// at its offset in pages from this page: a page number when a neighbour
/// carries the numeral its value plus the offset at the same height, a
/// running head or foot when [`RUNNING_REPEATS`] neighbours carry the same
/// masked text at the same place, and `None` otherwise. The same height is
/// middles within an em; the same place is that and a left edge, a right edge
/// or a centre within an em.
///
/// Asked a neighbour at a time as sweeps ([`within_reach`]), not line against
/// line. Every line of a page against every line of sixteen neighbours was
/// quadratic in the page's margin lines, and those are bounded only by what a
/// content stream decodes to: thousands of one-glyph lines in a band, a few
/// bytes each, cost seconds a page. A sweep costs each neighbour's lines and
/// this page's, times a logarithm.
fn margin_roles(here: &[MarginLine], neighbours: &[(i64, &Margins)], em: f64) -> Vec<Option<Role>> {
    let mut numbered = vec![false; here.len()];
    let mut recurs = vec![0usize; here.len()];
    for (offset, margins) in neighbours {
        let queries = here
            .iter()
            .enumerate()
            .filter_map(|(at, line)| {
                let value = line.numeral?.checked_add(*offset)?;
                Some(((line.top, value), line.middle(), 0.0, at))
            })
            .collect();
        let points = margins
            .lines
            .iter()
            .filter_map(|line| Some(((line.top, line.numeral?), line.middle(), 0.0)))
            .collect();
        for at in within_reach(queries, points, (em, em)) {
            if let Some(slot) = numbered.get_mut(at) {
                *slot = true;
            }
        }

        let mut seen = vec![false; here.len()];
        for edge in [Edge::Left, Edge::Right, Edge::Centre] {
            let queries = here
                .iter()
                .enumerate()
                .map(|(at, line)| {
                    let key = (line.top, line.masked.as_str());
                    (key, line.middle(), edge.of(line.bounds), at)
                })
                .collect();
            let points = margins
                .lines
                .iter()
                .map(|line| {
                    let key = (line.top, line.masked.as_str());
                    (key, line.middle(), edge.of(line.bounds))
                })
                .collect();
            for at in within_reach(queries, points, (em, edge.reach(em))) {
                if let Some(slot) = seen.get_mut(at) {
                    *slot = true;
                }
            }
        }
        for (count, seen) in recurs.iter_mut().zip(seen) {
            *count += usize::from(seen);
        }
    }
    here.iter()
        .zip(numbered)
        .zip(recurs)
        .map(|((line, numbered), recurs)| {
            if numbered {
                Some(Role::PageNumber)
            } else if recurs >= RUNNING_REPEATS {
                Some(if line.top {
                    Role::RunningHead
                } else {
                    Role::RunningFoot
                })
            } else {
                None
            }
        })
        .collect()
}

/// The tags of the `queries`, each `(key, m, x, tag)`, that some point
/// `(key, m, x)` with the same key lies within reach of: its `m` within the
/// first reach of the query's, its `x` within the second.
///
/// Both lists are sorted by key and `m` and swept along `m`, the points
/// within reach held in an ordered set by `x` that each query asks for one
/// range of, so the cost is the queries and the points times a logarithm
/// where comparing each query with each point was their product. A
/// coordinate that is not finite is within reach of nothing, as
/// `(a - b).abs() <= reach` says of it, and nothing is within a reach that is
/// not a number.
pub(crate) fn within_reach<K: Ord + Copy>(
    mut queries: Vec<(K, f64, f64, usize)>,
    mut points: Vec<(K, f64, f64)>,
    (reach_m, reach_x): (f64, f64),
) -> Vec<usize> {
    let mut out = Vec::new();
    if !(reach_m >= 0.0 && reach_x >= 0.0) {
        return out;
    }
    queries.retain(|(_, m, x, _)| m.is_finite() && x.is_finite());
    points.retain(|(_, m, x)| m.is_finite() && x.is_finite());
    crate::sort::by(&mut queries, |a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    crate::sort::by(&mut points, |a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut rest: &[(K, f64, f64, usize)] = &queries;
    while let Some(first) = rest.first() {
        let key = first.0;
        let same = rest.partition_point(|q| q.0 == key).max(1);
        let (group, after) = rest.split_at(same.min(rest.len()));
        rest = after;
        let from = points.partition_point(|p| p.0 < key);
        let to = points.partition_point(|p| p.0 <= key);
        let near = points.get(from..to).unwrap_or_default();
        // The points of `near` within reach along `m` of the query, by `x`,
        // each `x` with how many hold it.
        let mut window: BTreeMap<u64, usize> = BTreeMap::new();
        let (mut low, mut high) = (0usize, 0usize);
        for (_, m, x, tag) in group {
            while let Some((_, pm, px)) = near.get(high) {
                if pm - m > reach_m {
                    break;
                }
                *window.entry(ordered(*px)).or_default() += 1;
                high += 1;
            }
            while low < high {
                let Some((_, pm, px)) = near.get(low) else {
                    break;
                };
                if pm - m >= -reach_m {
                    break;
                }
                let gone = ordered(*px);
                if let Some(count) = window.get_mut(&gone) {
                    *count = count.saturating_sub(1);
                    if *count == 0 {
                        window.remove(&gone);
                    }
                }
                low += 1;
            }
            let (lo, hi) = (ordered(x - reach_x), ordered(x + reach_x));
            if lo <= hi && window.range(lo..=hi).next().is_some() {
                out.push(*tag);
            }
        }
    }
    out
}

/// `value` as an integer that orders as the number does, `-0` with `0`.
pub(crate) fn ordered(value: f64) -> u64 {
    let bits = (value + 0.0).to_bits();
    if bits >> 63 == 1 {
        !bits
    } else {
        bits | 1 << 63
    }
}

/// The value of `text` when it is a page number and nothing else: decimal
/// digits, or a roman numeral in one case, with any of `-–—|()[]` and white
/// space around it.
pub(crate) fn numeral(text: &str) -> Option<i64> {
    let core =
        text.trim_matches(|c: char| c.is_whitespace() || "-\u{2013}\u{2014}|()[].".contains(c));
    if core.is_empty() || core.chars().count() > 9 {
        return None;
    }
    if core.chars().all(|c| c.is_ascii_digit()) {
        return core.parse().ok();
    }
    roman(core)
}

/// A roman numeral's value, when `text` is one written the usual way — the
/// value written back is `text` again, in its own case.
fn roman(text: &str) -> Option<i64> {
    let lower = text.to_ascii_lowercase();
    if text != lower && text != text.to_ascii_uppercase() {
        return None;
    }
    let digit = |c: char| match c {
        'i' => Some(1),
        'v' => Some(5),
        'x' => Some(10),
        'l' => Some(50),
        'c' => Some(100),
        'd' => Some(500),
        'm' => Some(1000),
        _ => None,
    };
    let values: Vec<i64> = lower.chars().map(digit).collect::<Option<_>>()?;
    let mut total = 0i64;
    for (at, value) in values.iter().enumerate() {
        match values.get(at + 1) {
            Some(next) if next > value => total -= value,
            _ => total += value,
        }
    }
    // Only the canonical spelling: "iiii" and "vx" are not page numbers.
    const TABLE: [(i64, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut rest = total;
    let mut spelled = String::new();
    for (value, letters) in TABLE {
        while rest >= value {
            spelled.push_str(letters);
            rest -= value;
        }
    }
    (total > 0 && total < 5000 && spelled == lower).then_some(total)
}

// ---------------------------------------------------------------------------
// Columns
// ---------------------------------------------------------------------------

/// The column gaps found on a page, left to right.
#[derive(Default)]
struct Columns {
    /// Where each gap cuts the page along `x`: the middle of the emptiest
    /// stretch of it. A character whose box holds a cut crosses the gap.
    cuts: Vec<f64>,
    /// The widest gap that came within a factor of two of the rule and missed.
    near_miss: Option<f64>,
}

impl Columns {
    /// The column, counted left to right, that holds the span `x0..x1`
    /// along `x`, or `None` when a cut falls inside it.
    fn holding(&self, x0: f64, x1: f64) -> Option<usize> {
        let next = self.cuts.partition_point(|cut| *cut <= x0);
        if self.cuts.get(next).is_some_and(|cut| *cut < x1) {
            None
        } else {
            Some(next)
        }
    }

    /// `line` as one piece per column it has characters in, counted left to
    /// right, or as one spanner (`None`) when a character's box holds a cut —
    /// a heading set across the gap, as opposed to a line a producer drew
    /// across both columns at once, which touches neither.
    fn split(&self, line: &Line<'_>, flat: &[&TextChar]) -> Vec<(Option<usize>, Vec<usize>)> {
        if self.cuts.is_empty() {
            return vec![(Some(0), line.chars.clone())];
        }
        // `cuts` ascends, so each question is a binary search.
        let mut columns: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut last: Option<usize> = None;
        for at in &line.chars {
            let extent = flat.get(*at).and_then(|c| {
                c.quad.is_finite().then(|| {
                    let (x0, _, x1, _) = c.quad.bounds();
                    (x0, x1)
                })
            });
            let Some((x0, x1)) = extent else {
                // A character with no position rides with the one before it.
                columns.entry(last.unwrap_or(0)).or_default().push(*at);
                continue;
            };
            let next = self.cuts.partition_point(|cut| *cut <= x0);
            if self.cuts.get(next).is_some_and(|cut| *cut < x1) {
                return vec![(None, line.chars.clone())];
            }
            let centre = (x0 + x1) / 2.0;
            let column = self.cuts.partition_point(|cut| *cut < centre);
            columns.entry(column).or_default().push(*at);
            last = Some(column);
        }
        columns
            .into_iter()
            .map(|(c, chars)| (Some(c), chars))
            .collect()
    }
}

/// Finds the vertical whitespace gaps that separate columns.
///
/// Each line is cut into fragments at internal gaps of at least
/// [`COLUMN_GAP_EMS`] — a line a producer drew across two columns is two
/// fragments — and the fragments' extents along `x` cut the body into
/// elementary intervals. An interval is *open* when the fragments over it
/// cover at most `1 - COLUMN_FREE_SHARE` of the body's height; a run of open
/// intervals at least [`COLUMN_GAP_EMS`] wide, with text at least
/// [`COLUMN_MIN_WIDTH_EMS`] wide on both sides, is a gap. Every gap is found
/// in one pass, so three columns are two gaps rather than a cut that
/// recurses. `tables` are the frames of the held tables, as fragments
/// `(x0, x1, y0, y1)`.
fn find_columns(
    body: &[&Line<'_>],
    flat: &[&TextChar],
    em: f64,
    tables: &[(f64, f64, f64, f64)],
) -> Columns {
    let gap_min = COLUMN_GAP_EMS * em;
    // (x0, x1, y0, y1)
    let mut fragments: Vec<(f64, f64, f64, f64)> = Vec::new();
    for line in body {
        let mut boxes: Vec<(f64, f64)> = line
            .chars
            .iter()
            .filter_map(|at| flat.get(*at))
            .filter(|c| c.quad.is_finite())
            .map(|c| {
                let (x0, _, x1, _) = c.quad.bounds();
                (x0, x1)
            })
            .collect();
        crate::sort::by(&mut boxes, |a, b| a.0.total_cmp(&b.0));
        let (_, y0, _, y1) = line.bounds;
        let mut current: Option<(f64, f64)> = None;
        for (x0, x1) in boxes {
            current = match current {
                Some((a, b)) if x0 - b <= gap_min => Some((a, b.max(x1))),
                Some((a, b)) => {
                    fragments.push((a, b, y0, y1));
                    Some((x0, x1))
                }
                None => Some((x0, x1)),
            };
        }
        if let Some((a, b)) = current {
            fragments.push((a, b, y0, y1));
        }
    }
    fragments.extend_from_slice(tables);
    fragments.retain(|f| f.0.is_finite() && f.1.is_finite() && f.1 >= f.0);
    if fragments.len() < MIN_COLUMN_LINES {
        return Columns::default();
    }
    let low = fragments.iter().map(|f| f.2).fold(f64::INFINITY, f64::min);
    let high = fragments
        .iter()
        .map(|f| f.3)
        .fold(f64::NEG_INFINITY, f64::max);
    let height = high - low;
    if !(height.is_finite() && height > 0.0) {
        return Columns::default();
    }

    let mut edges: Vec<f64> = fragments.iter().flat_map(|f| [f.0, f.1]).collect();
    crate::sort::by(&mut edges, f64::total_cmp);
    edges.dedup();
    if edges.len() < 2 {
        return Columns::default();
    }
    // Coverage of each elementary interval `edges[i]..edges[i + 1]`, as a sum
    // of the heights of the fragments over it, by a difference array.
    let index = |x: f64| edges.partition_point(|e| *e < x);
    let mut delta = vec![0.0f64; edges.len() + 1];
    for f in &fragments {
        let (from, to) = (index(f.0), index(f.1));
        if to > from {
            let h = (f.3 - f.2).max(0.0);
            if let Some(d) = delta.get_mut(from) {
                *d += h;
            }
            if let Some(d) = delta.get_mut(to) {
                *d -= h;
            }
        }
    }
    let intervals = edges.len() - 1;
    let mut coverage = Vec::with_capacity(intervals);
    let mut running = 0.0f64;
    for d in delta.iter().take(intervals) {
        running += d;
        coverage.push(running.max(0.0));
    }

    // Maximal runs of intervals at or under `limit`, as index ranges.
    let runs = |limit: f64| -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut start: Option<usize> = None;
        for (i, c) in coverage.iter().enumerate() {
            if *c <= limit {
                start.get_or_insert(i);
            } else if let Some(s) = start.take() {
                out.push((s, i));
            }
        }
        if let Some(s) = start {
            out.push((s, intervals));
        }
        out
    };
    let span =
        |(s, e): (usize, usize)| -> Option<(f64, f64)> { Some((*edges.get(s)?, *edges.get(e)?)) };
    // The text on each side of a run is at least the narrowest column wide,
    // measured over the fragments wholly on that side and no further than
    // the neighbouring gap.
    let extents = Extents::new(&fragments, COLUMN_MIN_WIDTH_EMS * em);

    let mut near_miss: Option<f64> = None;
    let mut miss = |width: f64| near_miss = Some(near_miss.map_or(width, |w: f64| w.max(width)));

    // A run that reaches the first or the last edge is a margin — the ragged
    // end of a column of lines of different lengths — and never a gap, which
    // has text on both sides.
    let inner = |(s, e): &(usize, usize)| *s > 0 && *e < intervals;
    let open_limit = (1.0 - COLUMN_FREE_SHARE) * height;
    let mut candidates: Vec<(usize, usize)> = Vec::new();
    for run in runs(open_limit).into_iter().filter(inner) {
        let Some((a, b)) = span(run) else { continue };
        let width = b - a;
        if width >= gap_min {
            candidates.push(run);
        } else if width * 2.0 >= gap_min && extents.left_of(a) && extents.right_of(b) {
            miss(width);
        }
    }
    // Wide enough, and crossed for too much of the page: free for half the
    // share the rule asks.
    let loose_limit = (1.0 - COLUMN_FREE_SHARE / 2.0) * height;
    for run in runs(loose_limit).into_iter().filter(inner) {
        let Some((a, b)) = span(run) else { continue };
        // Both lists ascend and a strict run lies inside a loose one, so the
        // first candidate starting in this run is the only one to ask about.
        let first = candidates.partition_point(|c| c.0 < run.0);
        let holds_candidate = candidates.get(first).is_some_and(|c| c.1 <= run.1);
        if !holds_candidate && b - a >= gap_min && extents.left_of(a) && extents.right_of(b) {
            miss(b - a);
        }
    }

    // Each candidate needs a column of text on both sides, between it and
    // its neighbours.
    let mut cuts = Vec::new();
    let bounds: Vec<(f64, f64)> = candidates.iter().filter_map(|c| span(*c)).collect();
    for (at, (&run, &(a, b))) in candidates.iter().zip(bounds.iter()).enumerate() {
        let before = at
            .checked_sub(1)
            .and_then(|p| bounds.get(p))
            .map_or(f64::NEG_INFINITY, |g| g.1);
        let after = bounds.get(at + 1).map_or(f64::INFINITY, |g| g.0);
        if !(extents.between(before, a) && extents.between(b, after)) {
            miss(b - a);
            continue;
        }
        // The cut: the middle of the widest of the run's least-covered
        // intervals, so a line that reaches a little into the gap is not
        // taken to cross it.
        let (s, e) = run;
        let least = coverage
            .get(s..e)
            .map_or(0.0, |c| c.iter().copied().fold(f64::INFINITY, f64::min));
        let mut best: Option<(f64, f64)> = None; // (width, middle)
        for i in s..e {
            let (Some(c), Some(lo), Some(hi)) = (coverage.get(i), edges.get(i), edges.get(i + 1))
            else {
                continue;
            };
            if *c <= least && best.is_none_or(|(w, _)| hi - lo > w) {
                best = Some((hi - lo, (lo + hi) / 2.0));
            }
        }
        if let Some((_, middle)) = best {
            cuts.push(middle);
        }
    }
    if !cuts.is_empty() {
        near_miss = None;
    }
    Columns { cuts, near_miss }
}

/// Whether the fragments wholly inside a stretch of `x` make a column: at
/// least two of them, spanning at least `min` from the leftmost start to the
/// rightmost end.
///
/// Every question [`find_columns`] asks is answered without walking every
/// fragment: what lies left of a point and right of one are prefix and
/// suffix sums over two sorted copies, and the stretches between gaps it asks
/// about are disjoint, so walking the fragments that start in each costs the
/// page once. A hostile page of a hundred thousand one-glyph lines is then a
/// sort and not a square.
struct Extents {
    /// `(x1, x0)`, by `x1`, beside the least `x0` up to each.
    by_end: Vec<(f64, f64)>,
    least_start: Vec<f64>,
    /// `(x0, x1)`, by `x0`, beside the greatest `x1` from each on.
    by_start: Vec<(f64, f64)>,
    greatest_end: Vec<f64>,
    min: f64,
}

impl Extents {
    fn new(fragments: &[(f64, f64, f64, f64)], min: f64) -> Extents {
        let mut by_end: Vec<(f64, f64)> = fragments.iter().map(|f| (f.1, f.0)).collect();
        crate::sort::by(&mut by_end, |a, b| a.0.total_cmp(&b.0));
        let mut least = f64::INFINITY;
        let least_start = by_end
            .iter()
            .map(|(_, x0)| {
                least = least.min(*x0);
                least
            })
            .collect();
        let mut by_start: Vec<(f64, f64)> = fragments.iter().map(|f| (f.0, f.1)).collect();
        crate::sort::by(&mut by_start, |a, b| a.0.total_cmp(&b.0));
        let mut greatest = f64::NEG_INFINITY;
        let mut greatest_end: Vec<f64> = by_start
            .iter()
            .rev()
            .map(|(_, x1)| {
                greatest = greatest.max(*x1);
                greatest
            })
            .collect();
        greatest_end.reverse();
        Extents {
            by_end,
            least_start,
            by_start,
            greatest_end,
            min,
        }
    }

    /// The fragments ending at or before `a`.
    fn left_of(&self, a: f64) -> bool {
        let n = self.by_end.partition_point(|(x1, _)| *x1 <= a);
        let (Some(last), Some(least)) = (
            n.checked_sub(1).and_then(|i| self.by_end.get(i)),
            n.checked_sub(1).and_then(|i| self.least_start.get(i)),
        ) else {
            return false;
        };
        n >= 2 && last.0 - least >= self.min
    }

    /// The fragments starting at or after `b`.
    fn right_of(&self, b: f64) -> bool {
        let from = self.by_start.partition_point(|(x0, _)| *x0 < b);
        let (Some(first), Some(greatest)) = (self.by_start.get(from), self.greatest_end.get(from))
        else {
            return false;
        };
        self.by_start.len() - from >= 2 && greatest - first.0 >= self.min
    }

    /// The fragments wholly between `lo` and `hi`.
    fn between(&self, lo: f64, hi: f64) -> bool {
        let from = self.by_start.partition_point(|(x0, _)| *x0 < lo);
        let (mut count, mut left, mut right) = (0usize, f64::INFINITY, f64::NEG_INFINITY);
        for (x0, x1) in self.by_start.get(from..).unwrap_or_default() {
            if *x0 > hi {
                break;
            }
            if *x1 <= hi {
                count += 1;
                left = left.min(*x0);
                right = right.max(*x1);
            }
        }
        count >= 2 && right - left >= self.min
    }
}

#[cfg(test)]
mod tests {
    use super::{margin_roles, numeral, roman, MarginLine, Margins, Role, Slots};

    /// A span between two cuts is in the column there, counted in reading
    /// order — from the right on a right-to-left page — and a span a cut
    /// falls inside is in none.
    #[test]
    fn a_span_is_in_the_column_whose_slot_holds_it() {
        let left = Slots {
            cuts: vec![300.0, 450.0],
            rtl: false,
        };
        assert_eq!(left.holding(72.0, 280.0), Some(0));
        assert_eq!(left.holding(310.0, 440.0), Some(1));
        assert_eq!(left.holding(460.0, 540.0), Some(2));
        assert_eq!(left.holding(72.0, 300.0), Some(0), "touching a cut");
        assert_eq!(left.holding(72.0, 540.0), None);
        assert_eq!(left.holding(290.0, 310.0), None);
        let right = Slots {
            rtl: true,
            ..left.clone()
        };
        assert_eq!(right.holding(72.0, 280.0), Some(2));
        assert_eq!(right.holding(460.0, 540.0), Some(0));
        assert_eq!(right.holding(72.0, 540.0), None);
        assert_eq!(Slots::default().holding(0.0, 612.0), Some(0), "one column");
    }

    /// A one-line margin entry in the top band, `width` wide from `x`, its
    /// middle at `y`.
    fn margin(text: &str, x: f64, width: f64, y: f64) -> MarginLine {
        MarginLine {
            top: true,
            masked: text.replace(|c: char| c.is_ascii_digit(), "#"),
            numeral: numeral(text),
            bounds: (x, y - 4.0, x + width, y + 4.0),
        }
    }

    /// **A page of margin lines beside sixteen neighbours of the same is
    /// judged in bounded work.** Every line of this page against every line
    /// of every neighbour was `16 × 16 000²` comparisons, from content a few
    /// bytes a line; each line here shares its text and height with every
    /// line of every neighbour and its place with none, the shape that leaves
    /// no question answered early. Then lines planted to be answered: a head
    /// on both facing pages, one on only the next, a page number its next
    /// page carries one higher, heads that recur by their left edge alone,
    /// their right edge alone and their centre alone, and a head and a page
    /// number the facing pages carry two ems lower.
    #[test]
    fn margin_lines_are_judged_in_bounded_work() {
        const LINES: usize = 16_000;
        let em = 10.0;
        let spread = |shift: f64| -> Vec<MarginLine> {
            (0..LINES)
                .map(|at| margin("o", 1_000.0 + at as f64 * 30.0 + shift, 5.0, 750.0))
                .collect()
        };
        let mut here = spread(0.0);
        let planted = [
            (
                margin("Chapter 2", 72.0, 60.0, 750.0),
                Some(Role::RunningHead),
            ),
            (margin("Draft", 300.0, 30.0, 750.0), None),
            (margin("7", 500.0, 5.0, 750.0), Some(Role::PageNumber)),
            (margin("Left", 600.0, 40.0, 750.0), Some(Role::RunningHead)),
            (margin("Right", 700.0, 40.0, 750.0), Some(Role::RunningHead)),
            (
                margin("Centre", 800.0, 40.0, 750.0),
                Some(Role::RunningHead),
            ),
            (margin("Low", 900.0, 40.0, 750.0), None),
            (margin("9", 950.0, 5.0, 750.0), None),
        ];
        here.extend(planted.iter().map(|(line, _)| line.clone()));
        let neighbours: Vec<(i64, Margins)> = (-8i64..=8)
            .filter(|offset| *offset != 0)
            .map(|offset| {
                let mut lines = spread(15.0);
                if offset.abs() == 1 {
                    lines.push(margin("Chapter 2", 72.0, 60.0, 751.0));
                    lines.push(margin("Left", 600.0, 80.0, 750.0));
                    lines.push(margin("Right", 660.0, 80.0, 750.0));
                    lines.push(margin("Centre", 785.0, 70.0, 750.0));
                    lines.push(margin("Low", 900.0, 40.0, 730.0));
                }
                if offset == 1 {
                    lines.push(margin("Draft", 300.0, 30.0, 750.0));
                    lines.push(margin("8", 500.0, 5.0, 750.0));
                    lines.push(margin("10", 950.0, 5.0, 730.0));
                }
                (
                    offset,
                    Margins {
                        lines,
                        has_text: true,
                    },
                )
            })
            .collect();
        let neighbours: Vec<(i64, &Margins)> = neighbours.iter().map(|(o, m)| (*o, m)).collect();
        let roles = margin_roles(&here, &neighbours, em);
        assert_eq!(roles.len(), LINES + planted.len());
        assert!(roles.iter().take(LINES).all(Option::is_none));
        let expected: Vec<Option<Role>> = planted.iter().map(|(_, role)| *role).collect();
        assert_eq!(roles.get(LINES..), Some(&expected[..]));
    }

    /// The page numbers a foot carries, and the near misses that are not one.
    #[test]
    fn a_page_number_is_a_numeral_and_nothing_else() {
        assert_eq!(numeral("12"), Some(12));
        assert_eq!(numeral("- 12 -"), Some(12));
        assert_eq!(numeral("\u{2014} 7 \u{2014}"), Some(7));
        assert_eq!(numeral("[iv]"), Some(4));
        assert_eq!(numeral("XLII"), Some(42));
        assert_eq!(numeral("12a"), None);
        assert_eq!(numeral("Page 12"), None);
        assert_eq!(numeral(""), None);
        assert_eq!(numeral("1234567890"), None, "too long to be a page");
    }

    /// Only the canonical spelling of a roman numeral counts, in one case.
    #[test]
    fn a_roman_numeral_is_read_only_as_it_is_written() {
        for (text, value) in [
            ("i", 1),
            ("iv", 4),
            ("ix", 9),
            ("xiv", 14),
            ("mcmxcix", 1999),
        ] {
            assert_eq!(roman(text), Some(value), "{text}");
        }
        for text in ["iiii", "vx", "iiv", "Iv", "mmmmm", "civic"] {
            assert_eq!(roman(text), None, "{text}");
        }
        // A word that is a numeral in canonical form is read as one; the
        // cross-page count is what keeps it from being a page number.
        assert_eq!(roman("mix"), Some(1009));
    }

    /// **A batch holds at most half a window ahead** (P-02.7): inferring the
    /// pages of a book in order, it keeps what a page ahead of the one being
    /// inferred gave for that page's own turn — never more than half of
    /// `RUNNING_WINDOW` of them, each still to be inferred — and the bands of
    /// only the pages a page still to come reads; a batch of one page keeps
    /// nothing ahead.
    #[test]
    fn a_batch_holds_at_most_half_a_window_ahead() {
        use super::{InferenceOptions, InferredPages, RUNNING_WINDOW};
        use tinker_pdf_cos::DocumentBuilder;

        let pages = 30u32;
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        for at in 0..pages {
            builder.add_page(612.0, 792.0, |page| {
                page.text(b"F1", 9.0, 72.0, 760.0, "A Running Head");
                page.text(b"F1", 10.0, 72.0, 600.0, &format!("The body of page {at}"));
                page.text(b"F1", 9.0, 300.0, 40.0, &(at + 1).to_string());
            });
        }
        let document = crate::Document::open({
            let bytes = builder.finish();
            crate::subset::tests_support::written_support::authored(
                "a batch holds at most half a window ahead",
                &bytes,
            );
            bytes
        })
        .expect("the book opens");
        let half = (RUNNING_WINDOW / 2) as usize;
        let mut batch = InferredPages::new(&document, 0..pages, &InferenceOptions::default(), None);
        let mut most = 0;
        let mut inferred = Vec::new();
        while let Some((index, order)) = batch.next() {
            assert!(!order.blocks.is_empty(), "page {index}");
            inferred.push(index);
            let ahead: Vec<u32> = batch.batch.ahead.keys().copied().collect();
            assert!(ahead.len() <= half, "after page {index}: {ahead:?}");
            assert!(
                ahead.iter().all(|at| *at > index && *at < pages),
                "after page {index}: {ahead:?}"
            );
            assert!(
                batch.batch.margins.len() <= RUNNING_WINDOW as usize,
                "after page {index}: {:?}",
                batch.batch.margins.keys().collect::<Vec<_>>()
            );
            most = most.max(ahead.len());
        }
        assert_eq!(inferred, (0..pages).collect::<Vec<_>>());
        assert_eq!(most, half, "the window ahead is reached");

        let page = document.page(12).expect("a page");
        let mut alone = InferredPages::new(&document, 12..13, &InferenceOptions::default(), None);
        let (index, order) = alone.next().expect("the page");
        assert_eq!(index, 12);
        assert!(alone.batch.ahead.is_empty(), "nothing ahead is kept");
        assert_eq!(
            order.plain_text(),
            page.inferred_order(&InferenceOptions::default())
                .plain_text()
        );
        assert!(alone.next().is_none());
    }

    /// A page the lookups find past the pages the tree's walk counts — what a
    /// damaged linearized file's hinted page can be — has no window of
    /// neighbours: it is inferred alone, and nothing asks for a range of
    /// pages that runs backwards.
    #[test]
    fn a_page_past_the_pages_counted_is_inferred_with_no_window() {
        use super::{Batch, InferenceOptions};
        use tinker_pdf_cos::DocumentBuilder;

        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        for at in 0..12u32 {
            builder.add_page(612.0, 792.0, |page| {
                page.text(b"F1", 10.0, 72.0, 600.0, &format!("The body of page {at}"));
            });
        }
        let document = crate::Document::open({
            let bytes = builder.finish();
            crate::subset::tests_support::written_support::authored(
                "a page past the pages counted is inferred with no window",
                &bytes,
            );
            bytes
        })
        .expect("the book opens");
        let page = document.page(11).expect("page twelve");
        let mut batch = Batch::new(&document.inner, None, InferenceOptions::default(), 12, None);
        // The walk counted none of the pages the lookup found.
        batch.count = 0;
        let order = batch.infer(&page);
        assert_eq!(order.plain_text(), "The body of page 11\n");
        assert_eq!(batch.margins.keys().copied().collect::<Vec<_>>(), [11]);
    }
}
