//! Tables, stated and inferred (`docs/design/table-reconstruction.md`), held
//! over a first-party holdout set.
//!
//! # What adjudicates
//!
//! The answer key is a **structure tree**: the `Table`, `TR`, `TH` and `TD`
//! elements a producer wrote. For the corpus that producer is a third party,
//! and `table_census.rs` is where it is read; here it is this engine's EPUB
//! writer, whose tables `epub_structure.rs` holds to the XHTML markup — the
//! author's grid, which this engine did not choose — and the tagging API,
//! whose fixtures are arithmetic with a known answer. What a fixture here
//! cannot show is said where it applies: the layout that drew a book's rules
//! and the inference that reads them share an author.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod epub_support;
mod written_support;

use epub_support::book::styled_book;
use tinker_pdf::tables::{MAX_TABLE_DEPTH, MAX_TABLE_RULES};
use tinker_pdf::{
    Document, DocumentTable, HeaderEvidence, InferredTable, NestedTable, PageBuilder, PageTables,
    StatedTable, TableAttributes, TableEvidence, TableGrid, TableOptions, TablePage, TableRule,
    TableRules, TableScope, TableSource, TableWarning, Tag,
};
use tinker_pdf_cos::build::{DocumentBuilder, FormXObject};

fn open(bytes: Vec<u8>) -> Document {
    converted("open", Document::open(bytes).expect("the fixture opens"))
}

/// The stated tables of every page of `doc`, each with the index of its page.
fn stated(doc: &Document) -> Vec<(u32, StatedTable)> {
    let mut out = Vec::new();
    for index in 0..doc.page_count() {
        let page = doc.page(index).expect("a page");
        out.extend(page.stated_tables().into_iter().map(|t| (index, t)));
    }
    out
}

/// A table with a header row, a column span and a row span, as an EPUB
/// author writes one.
const FRUIT: &str = concat!(
    "<table>",
    r#"<thead><tr><th scope="col">Name</th><th scope="col">Weight</th><th scope="col">Price</th></tr></thead>"#,
    "<tbody>",
    "<tr><td>Apple</td><td>150</td><td>1.20</td></tr>",
    r#"<tr><td colspan="2">Banana split</td><td>3.40</td></tr>"#,
    r#"<tr><td rowspan="2">Cherry</td><td>5</td><td>0.10</td></tr>"#,
    "<tr><td>6</td><td>0.12</td></tr>",
    "</tbody></table>"
);

// ---- stated tables ---------------------------------------------------------------

/// **A book's table reads back as its author wrote it** — rows, columns,
/// spans, header cells, `/Scope` and every cell's text — through the tree
/// this engine's EPUB writer made from the markup and the characters the
/// join claims for each cell on the page it was drawn on.
#[cfg(feature = "epub")]
#[test]
fn a_books_table_reads_back_as_its_markup_states_it() {
    let doc = open(styled_book("en", "td, th { padding: 4px }", FRUIT));
    let tables = stated(&doc);
    assert_eq!(tables.len(), 1, "one table, on one page");
    let (_, table) = &tables[0];
    assert_eq!((table.rows, table.columns), (5, 3));
    assert!(table.warnings.is_empty(), "{:?}", table.warnings);
    let grid: Vec<(usize, usize, usize, usize, bool, &str)> = table
        .cells
        .iter()
        .map(|c| {
            (
                c.row,
                c.column,
                c.row_span,
                c.col_span,
                c.header,
                c.text.as_str(),
            )
        })
        .collect();
    assert_eq!(
        grid,
        [
            (0, 0, 1, 1, true, "Name"),
            (0, 1, 1, 1, true, "Weight"),
            (0, 2, 1, 1, true, "Price"),
            (1, 0, 1, 1, false, "Apple"),
            (1, 1, 1, 1, false, "150"),
            (1, 2, 1, 1, false, "1.20"),
            (2, 0, 1, 2, false, "Banana split"),
            (2, 2, 1, 1, false, "3.40"),
            (3, 0, 2, 1, false, "Cherry"),
            (3, 1, 1, 1, false, "5"),
            (3, 2, 1, 1, false, "0.10"),
            (4, 1, 1, 1, false, "6"),
            (4, 2, 1, 1, false, "0.12"),
        ]
    );
    assert!(table
        .cells
        .iter()
        .filter(|c| c.header)
        .all(|c| c.scope == Some(TableScope::Column)));
    // The characters are the page's own: each cell's quad lies inside the
    // table's, and the text the join claims is the text the cell spells.
    let outer = table.quad.expect("the table draws text").bounds();
    for cell in &table.cells {
        let spelled: String = cell.chars.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(spelled, cell.text);
        let (x0, y0, x1, y1) = cell.quad.expect("a drawn cell").bounds();
        assert!(x0 >= outer.0 && y0 >= outer.1 && x1 <= outer.2 && y1 <= outer.3);
    }
}

/// Builds a one-page document whose one table is `rows`, each a list of
/// `(text, row span, column span)`, tagged with the tagging API.
fn tagged_table(rows: &[&[(&str, u32, u32)]]) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        page.tagged_with(&Tag::new(b"Table"), |page| {
            for (r, cells) in rows.iter().enumerate() {
                page.tagged_with(&Tag::new(b"TR"), |page| {
                    for (c, (text, row_span, col_span)) in cells.iter().enumerate() {
                        let mut attributes = TableAttributes::default();
                        attributes.row_span = (*row_span > 1).then_some(*row_span);
                        attributes.col_span = (*col_span > 1).then_some(*col_span);
                        let tag = if attributes.is_empty() {
                            Tag::new(b"TD")
                        } else {
                            Tag::new(b"TD").table(attributes)
                        };
                        page.tagged_with(&tag, |page| {
                            page.text(
                                b"F1",
                                10.0,
                                72.0 + c as f64 * 80.0,
                                700.0 - r as f64 * 20.0,
                                text,
                            );
                        });
                    }
                });
            }
        });
    });
    open(built("tagged table", builder))
}

/// **Spans that do not add up are named, not repaired.** A column span
/// reaching into a slot a row span above already holds, and a row span past
/// the last row: each cell is reported where its row's free column put it,
/// at the span it states, with `SpanInconsistent` naming it.
#[test]
fn spans_that_do_not_add_up_are_named_and_not_repaired() {
    // Row 0: A, then B spanning two rows. Row 1: C spanning two columns —
    // into column 1, which B still holds.
    let doc = tagged_table(&[&[("A", 1, 1), ("B", 2, 1)], &[("C", 1, 2)]]);
    let table = &stated(&doc)[0].1;
    assert!(
        table
            .warnings
            .contains(&TableWarning::SpanInconsistent { row: 1, column: 0 }),
        "{:?}",
        table.warnings
    );
    let c = table.cells.iter().find(|c| c.text == "C").expect("C");
    assert_eq!((c.row, c.column, c.col_span), (1, 0, 2));

    // A row span of five in a table of two rows.
    let doc = tagged_table(&[&[("A", 5, 1), ("B", 1, 1)], &[("C", 1, 1)]]);
    let table = &stated(&doc)[0].1;
    assert!(table
        .warnings
        .contains(&TableWarning::SpanInconsistent { row: 0, column: 0 }));
    assert_eq!(table.cells[0].row_span, 5, "the span the file states");
}

/// **A row that fills fewer columns than the table is ragged**, and said to
/// be: the first such row, how many it fills, how many the table has.
#[test]
fn a_ragged_row_is_named() {
    let doc = tagged_table(&[&[("A", 1, 1), ("B", 1, 1), ("C", 1, 1)], &[("D", 1, 1)]]);
    let table = &stated(&doc)[0].1;
    assert_eq!((table.rows, table.columns), (2, 3));
    assert_eq!(
        table.warnings,
        [TableWarning::RaggedRows {
            row: 1,
            width: 1,
            columns: 3
        }]
    );
    // And a regular one is not.
    let doc = tagged_table(&[&[("A", 1, 1), ("B", 1, 1)], &[("C", 1, 2)]]);
    assert!(stated(&doc)[0].1.warnings.is_empty());
}

/// **A cell spanning four billion columns is a clamp, not an allocation.** A
/// table has no more columns than cells, so the grid stops there and the
/// span is named.
#[test]
fn a_vast_span_is_clamped_and_named() {
    let doc = tagged_table(&[&[("A", 1, u32::MAX), ("B", u32::MAX, 1)], &[("C", 1, 1)]]);
    let table = &stated(&doc)[0].1;
    assert!(table.columns <= 3, "{} columns", table.columns);
    assert!(table
        .warnings
        .iter()
        .any(|w| matches!(w, TableWarning::SpanInconsistent { .. })));
}

/// **And past the first row and column.** A span of four billion added to a
/// row or a column past the first overflows a 32-bit `usize` — wasm32 is a
/// first-class target — so the spans are compared with what is left of the
/// table rather than added to where they start. The cell is placed where its
/// row's free column puts it, at the spans the file states, and named.
#[test]
fn a_vast_span_past_the_first_row_and_column_is_clamped_and_named() {
    let doc = tagged_table(&[
        &[("A", 1, 1), ("B", 1, 1)],
        &[("C", 1, 1), ("D", u32::MAX, u32::MAX)],
    ]);
    let table = &stated(&doc)[0].1;
    assert_eq!(table.rows, 2);
    assert!(table.columns <= 4, "{} columns", table.columns);
    assert!(
        table
            .warnings
            .contains(&TableWarning::SpanInconsistent { row: 1, column: 1 }),
        "{:?}",
        table.warnings
    );
    let d = table.cells.iter().find(|c| c.text == "D").expect("D");
    assert_eq!((d.row, d.column), (1, 1));
    assert_eq!(
        (d.row_span, d.col_span),
        (u32::MAX as usize, u32::MAX as usize)
    );
}

/// **A page of many small stated tables is read in bounded work.** Each
/// table's cells were joined by a call of their own, and each call grouped
/// the whole page's characters by sequence again — the page's characters
/// times its tables, from a tree whose element cap allows tens of thousands
/// of one-cell tables. Four thousand of them here, each of four characters,
/// each read back with its text; and asked through `Page::tables`, which
/// reads them once more.
#[test]
fn a_page_of_many_small_stated_tables_is_read_in_bounded_work() {
    const TABLES: usize = 4_000;
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        for at in 0..TABLES {
            let (x, y) = (
                20.0 + (at % 40) as f64 * 14.0,
                760.0 - (at / 40) as f64 * 7.0,
            );
            page.tagged_with(&Tag::new(b"Table"), |page| {
                page.tagged_with(&Tag::new(b"TR"), |page| {
                    page.tagged_with(&Tag::new(b"TD"), |page| {
                        page.text(b"F1", 4.0, x, y, "abcd");
                    });
                });
            });
        }
    });
    let doc = open(built(
        "a page of many small stated tables is read in bounded work",
        builder,
    ));
    let page = doc.page(0).expect("a page");
    let tables = page.stated_tables();
    assert_eq!(tables.len(), TABLES);
    for table in &tables {
        assert_eq!((table.rows, table.columns), (1, 1));
        assert_eq!(table.cells.len(), 1);
        assert_eq!(table.cells[0].text, "abcd");
    }
    let PageTables::Stated(again) = page.tables(TableSource::Inferred) else {
        panic!("a page that states tables answers with them");
    };
    assert_eq!(again.len(), TABLES);
}

/// One page whose `TD` holds a list: an `L`, an `LI`, an `Lbl` whose
/// sequence's property list carries `/MCID 0` and `/ActualText <FEFFF0B7>`
/// around a drawn bullet, and an `LBody` drawing ` Bullet One` — the shape a
/// word processor writes for a bulleted cell. Built from bytes, as
/// `tagged_pdf.rs`'s fixtures are, because the property list's `/ActualText`
/// is the point.
fn a_bulleted_cell(label: &str) -> Vec<u8> {
    let content = format!(
        "/Lbl << /MCID 0 {label} >> BDC BT /F0 12 Tf 5 40 Td (\\267) Tj ET EMC\n\
         /LBody << /MCID 1 >> BDC BT /F0 12 Tf 12 40 Td ( Bullet One) Tj ET EMC\n"
    );
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 5 0 R /MarkInfo << /Marked true >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 60] /StructParents 0\n\
   /Resources << /Font << /F0 4 0 R >> >> /Contents 6 0 R >>\nendobj\n\
4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
5 0 obj\n<< /Type /StructTreeRoot /K 10 0 R >>\nendobj\n\
6 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
10 0 obj\n<< /S /Table /Pg 3 0 R /K [11 0 R] >>\nendobj\n\
11 0 obj\n<< /S /TR /Pg 3 0 R /K [12 0 R] >>\nendobj\n\
12 0 obj\n<< /S /TD /Pg 3 0 R /K [13 0 R] >>\nendobj\n\
13 0 obj\n<< /S /L /Pg 3 0 R /K [14 0 R] >>\nendobj\n\
14 0 obj\n<< /S /LI /Pg 3 0 R /K [15 0 R 16 0 R] >>\nendobj\n\
15 0 obj\n<< /S /Lbl /Pg 3 0 R /K [0] >>\nendobj\n\
16 0 obj\n<< /S /LBody /Pg 3 0 R /K [1] >>\nendobj\n\
trailer\n<< /Size 17 /Root 1 0 R >>\n%%EOF\n",
        content.len()
    )
    .into_bytes()
}

/// **A cell whose label a property list states is spelled by its
/// characters.** The list's `/ActualText` stands on the bullet's glyph as
/// `Page::text` stands it, so the cell's text, `\u{F0B7} Bullet One`, is its
/// characters', and its quad encloses the bullet.
#[test]
fn a_cell_whose_label_a_property_list_states_is_spelled_by_its_characters() {
    let doc = open(a_bulleted_cell("/ActualText <FEFFF0B7>"));
    let tables = stated(&doc);
    assert_eq!(tables.len(), 1, "one stated table");
    let cell = &tables[0].1.cells[0];
    assert_eq!(cell.text, "\u{F0B7} Bullet One");
    let spelled: String = cell.chars.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(spelled, cell.text, "spelled by its characters");

    let page = doc.page(0).expect("a page");
    let text = page.text();
    let bullet = text
        .lines()
        .iter()
        .flat_map(|line| line.chars.iter())
        .find(|c| c.mcid == Some(0))
        .expect("the bullet's character");
    let (x0, y0, x1, y1) = bullet.quad.bounds();
    let (cx0, cy0, cx1, cy1) = cell.quad.expect("the cell's quad").bounds();
    assert!(
        cx0 <= x0 && cy0 <= y0 && x1 <= cx1 && y1 <= cy1,
        "the cell's quad {:?} encloses the bullet's {:?}",
        (cx0, cy0, cx1, cy1),
        (x0, y0, x1, y1)
    );
}

/// The page [`a_bulleted_cell`] builds, with the bullet's `/ActualText` on
/// the `Lbl` **element** rather than on its sequence's property list, and
/// `bullet` the content the label draws inside its sequence.
fn a_cell_whose_label_its_element_states(bullet: &str) -> Vec<u8> {
    let content = format!(
        "/Lbl << /MCID 0 >> BDC {bullet} EMC\n\
         /LBody << /MCID 1 >> BDC BT /F0 12 Tf 12 40 Td ( Bullet One) Tj ET EMC\n"
    );
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 5 0 R /MarkInfo << /Marked true >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 60] /StructParents 0\n\
   /Resources << /Font << /F0 4 0 R >> >> /Contents 6 0 R >>\nendobj\n\
4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
5 0 obj\n<< /Type /StructTreeRoot /K 10 0 R >>\nendobj\n\
6 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
10 0 obj\n<< /S /Table /Pg 3 0 R /K [11 0 R] >>\nendobj\n\
11 0 obj\n<< /S /TR /Pg 3 0 R /K [12 0 R] >>\nendobj\n\
12 0 obj\n<< /S /TD /Pg 3 0 R /K [13 0 R] >>\nendobj\n\
13 0 obj\n<< /S /L /Pg 3 0 R /K [14 0 R] >>\nendobj\n\
14 0 obj\n<< /S /LI /Pg 3 0 R /K [15 0 R 16 0 R] >>\nendobj\n\
15 0 obj\n<< /S /Lbl /Pg 3 0 R /ActualText <FEFFF0B7> /K [0] >>\nendobj\n\
16 0 obj\n<< /S /LBody /Pg 3 0 R /K [1] >>\nendobj\n\
trailer\n<< /Size 17 /Root 1 0 R >>\n%%EOF\n",
        content.len()
    )
    .into_bytes()
}

/// **A cell whose label an element states is spelled by its characters**, as
/// the owner chose under H-166. The structured view gives an element's
/// `/ActualText` no characters (`tagged_pdf.rs` holds that); the table
/// reader stands it on the glyph the label draws, so the cell's text,
/// `\u{F0B7} Bullet One`, is its characters' and its quad encloses the
/// bullet.
#[test]
fn a_cell_whose_label_an_element_states_is_spelled_by_its_characters() {
    let doc = open(a_cell_whose_label_its_element_states(
        "BT /F0 12 Tf 5 40 Td (\\267) Tj ET",
    ));
    let tables = stated(&doc);
    assert_eq!(tables.len(), 1, "one stated table");
    let cell = &tables[0].1.cells[0];
    assert_eq!(cell.text, "\u{F0B7} Bullet One");
    let spelled: String = cell.chars.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(spelled, cell.text, "spelled by its characters");

    let page = doc.page(0).expect("a page");
    let text = page.text();
    let bullet = text
        .lines()
        .iter()
        .flat_map(|line| line.chars.iter())
        .find(|c| c.mcid == Some(0))
        .expect("the bullet's glyph");
    let (x0, y0, x1, y1) = bullet.quad.bounds();
    let stood = cell
        .chars
        .first()
        .expect("the label's character")
        .quad
        .bounds();
    assert_eq!(stood, (x0, y0, x1, y1), "the label stands on its glyph");
    let (cx0, cy0, cx1, cy1) = cell.quad.expect("the cell's quad").bounds();
    assert!(
        cx0 <= x0 && cy0 <= y0 && x1 <= cx1 && y1 <= cy1,
        "the cell's quad {:?} encloses the bullet's {:?}",
        (cx0, cy0, cx1, cy1),
        (x0, y0, x1, y1)
    );

    // The structured view is unchanged: the element's run has no
    // characters.
    let structured = doc
        .structure()
        .expect("a tree")
        .text_for_page(0, &page.text());
    let label = structured
        .nodes
        .iter()
        .find(|node| node.text == "\u{F0B7}")
        .expect("the label's run");
    assert!(label.chars.is_empty(), "{label:?}");
}

/// **A cell whose label draws no glyph has no characters.** The bullet is a
/// filled square rather than a glyph, so nothing the label replaces reads,
/// and no characters could spell `\u{F0B7} Bullet One`: the cell keeps none,
/// and its quad still encloses what its subtree draws.
#[test]
fn a_cell_whose_label_draws_no_glyph_has_no_characters() {
    let doc = open(a_cell_whose_label_its_element_states("5 40 6 6 re f"));
    let tables = stated(&doc);
    assert_eq!(tables.len(), 1, "one stated table");
    let cell = &tables[0].1.cells[0];
    assert_eq!(cell.text, "\u{F0B7} Bullet One");
    assert!(cell.chars.is_empty(), "{:?}", cell.chars);

    let page = doc.page(0).expect("a page");
    let text = page.text();
    let body: Vec<_> = text
        .lines()
        .iter()
        .flat_map(|line| line.chars.iter())
        .filter(|c| c.mcid == Some(1))
        .collect();
    assert!(!body.is_empty(), "the body's characters");
    let (cx0, cy0, cx1, cy1) = cell.quad.expect("the cell's quad").bounds();
    for c in body {
        let (x0, y0, x1, y1) = c.quad.bounds();
        assert!(
            cx0 <= x0 && cy0 <= y0 && x1 <= cx1 && y1 <= cy1,
            "the cell's quad {:?} encloses ` Bullet One`'s {:?}",
            (cx0, cy0, cx1, cy1),
            (x0, y0, x1, y1)
        );
    }
    assert_eq!(tables[0].1.quad, cell.quad, "and so does the table's");
}

/// **A table is stated only on the page that holds it.** A two-page document
/// whose second page holds a table, a `Span` in its cell stating
/// `/ActualText`, states the table there and on no other page: the element's
/// text reads where its content is, not on every page the join reads.
#[test]
fn a_table_is_stated_only_on_the_page_that_holds_it() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(200.0, 100.0, |page| {
        page.tagged_with(&Tag::new(b"P"), |page| {
            page.text(b"F1", 12.0, 10.0, 50.0, "before");
        });
    });
    builder.add_page(200.0, 100.0, |page| {
        page.tagged_with(&Tag::new(b"Table"), |page| {
            page.tagged_with(&Tag::new(b"TR"), |page| {
                page.tagged_with(&Tag::new(b"TD"), |page| {
                    page.tagged_with(&Tag::new(b"Span").actual_text("ffi"), |page| {
                        page.text(b"F1", 12.0, 10.0, 50.0, "o");
                    });
                });
            });
        });
    });
    let doc = open(built(
        "a table is stated only on the page that holds it",
        builder,
    ));
    let tables = stated(&doc);
    let pages: Vec<u32> = tables.iter().map(|(index, _)| *index).collect();
    assert_eq!(pages, [1], "stated on its own page alone");
    assert_eq!(tables[0].1.cells[0].text, "ffi");
}

/// An untagged page states no table, and a tagged page with none states none.
#[cfg(feature = "epub")]
#[test]
fn no_tree_and_no_table_state_nothing() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        page.text(b"F1", 10.0, 72.0, 700.0, "plain")
    });
    assert!(stated(&open(built("no tree and no table state nothing", builder))).is_empty());
    let doc = open(styled_book("en", "", "<p>No table here.</p>"));
    assert!(stated(&doc).is_empty());
}

/// Every committed book's stated tables, counted and read: measured when this
/// landed, five of the nine books carry one table of twelve cells each, every
/// one regular and every cell's characters spelling its text.
#[cfg(feature = "epub")]
#[test]
fn the_committed_books_tables_are_read() {
    let books = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/epub");
    let mut entries: Vec<_> = std::fs::read_dir(books)
        .expect("the committed books")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "epub"))
        .collect();
    entries.sort();
    let mut total = 0usize;
    for path in entries {
        let doc = open(std::fs::read(&path).expect("readable"));
        let tables = stated(&doc);
        let cells: usize = tables.iter().map(|(_, t)| t.cells.len()).sum();
        for (_, table) in &tables {
            assert!(table.warnings.is_empty(), "{path:?}: {:?}", table.warnings);
            for cell in &table.cells {
                let spelled: String = cell.chars.iter().map(|c| c.text.as_str()).collect();
                assert_eq!(spelled, cell.text, "{path:?}");
            }
        }
        println!(
            "{:<28} {} tables, {cells} cells",
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            tables.len()
        );
        total += tables.len();
    }
    println!("{total} stated tables across the committed books");
    assert_eq!(total, 5);
}

// ---- rules ---------------------------------------------------------------------------

/// A one-page document whose content is `content`, with Helvetica as `/F1`.
fn drawn(content: &str) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| page.raw(content.as_bytes()));
    open(built("drawn", builder))
}

fn rules(doc: &Document) -> TableRules {
    doc.page(0).expect("a page").table_rules()
}

/// The lines of a grid of `rows` by `columns` cells, 100 points wide and 20
/// tall, its top left corner at (72, 600): `(y of each horizontal line, x of
/// each vertical one)`.
fn grid_lines(rows: usize, columns: usize) -> (Vec<f64>, Vec<f64>) {
    let ys = (0..=rows).map(|r| 600.0 - r as f64 * 20.0).collect();
    let xs = (0..=columns).map(|c| 72.0 + c as f64 * 100.0).collect();
    (ys, xs)
}

/// **A grid stroked as lines yields its lines**: three rows of four cells,
/// drawn as four horizontal and five vertical strokes half a point wide,
/// read back as nine rules at the coordinates the grid was drawn at, each
/// the full length and the stroke's weight.
#[test]
fn a_stroked_grid_yields_its_lines_where_they_were_drawn() {
    let (ys, xs) = grid_lines(3, 4);
    let mut content = String::from("0.5 w\n");
    for y in &ys {
        content.push_str(&format!("72 {y} m 472 {y} l S\n"));
    }
    for x in &xs {
        content.push_str(&format!("{x} 540 m {x} 600 l S\n"));
    }
    let read = rules(&drawn(&content));
    assert!(read.warnings.is_empty(), "{:?}", read.warnings);
    let mut expected: Vec<TableRule> = ys
        .iter()
        .map(|y| TableRule {
            horizontal: true,
            at: *y,
            from: 72.0,
            to: 472.0,
            width: 0.5,
        })
        .chain(xs.iter().map(|x| TableRule {
            horizontal: false,
            at: *x,
            from: 540.0,
            to: 600.0,
            width: 0.5,
        }))
        .collect();
    expected.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut got = read.rules.clone();
    got.sort_by(|a, b| a.at.total_cmp(&b.at));
    assert_eq!(got, expected);
}

/// **A grid drawn as twelve cells' borders yields forty-eight**: each cell's
/// four sides a filled rectangle three quarters of a point thick — which is
/// how the EPUB path draws a CSS border — each read as a rule along its long
/// side, centred on the rectangle, as thick as it is thin.
#[test]
fn a_grid_of_cell_borders_yields_four_rules_a_cell() {
    let t = 0.75;
    let mut content = String::new();
    let mut expected = Vec::new();
    for row in 0..3 {
        for column in 0..4 {
            let (x0, y1) = (72.0 + column as f64 * 100.0, 600.0 - row as f64 * 20.0);
            let (x1, y0) = (x0 + 100.0, y1 - 20.0);
            for (x, y, w, h) in [
                (x0, y1 - t, 100.0, t),
                (x0, y0, 100.0, t),
                (x0, y0, t, 20.0),
                (x1 - t, y0, t, 20.0),
            ] {
                content.push_str(&format!("{x} {y} {w} {h} re f\n"));
                expected.push(if w > h {
                    TableRule {
                        horizontal: true,
                        at: y + t / 2.0,
                        from: x,
                        to: x + w,
                        width: t,
                    }
                } else {
                    TableRule {
                        horizontal: false,
                        at: x + t / 2.0,
                        from: y,
                        to: y + h,
                        width: t,
                    }
                });
            }
        }
    }
    let read = rules(&drawn(&content));
    assert_eq!(read.rules.len(), 48);
    for (got, want) in read.rules.iter().zip(&expected) {
        assert_eq!(got.horizontal, want.horizontal);
        for (a, b) in [
            (got.at, want.at),
            (got.from, want.from),
            (got.to, want.to),
            (got.width, want.width),
        ] {
            assert!((a - b).abs() < 1e-9, "{got:?} against {want:?}");
        }
    }
}

/// **A rectangular clip cuts a rule, and `Q` lifts it**; a clip that is not a
/// rectangle refuses the rule outright and says how many it refused.
#[test]
fn a_rule_is_cut_to_a_rectangular_clip_and_refused_under_any_other() {
    let read = rules(&drawn(concat!(
        "q 100 100 50 50 re W n 0 125 m 300 125 l S Q\n",
        "0 175 m 300 175 l S\n",
    )));
    assert!(read.warnings.is_empty());
    assert_eq!(
        read.rules
            .iter()
            .map(|r| (r.at, r.from, r.to))
            .collect::<Vec<_>>(),
        [(125.0, 100.0, 150.0), (175.0, 0.0, 300.0)]
    );

    let read = rules(&drawn(concat!(
        "q 100 100 m 200 100 l 150 200 l h W n 0 125 m 300 125 l S Q\n",
        "0 175 m 300 175 l S\n",
    )));
    assert_eq!(
        read.warnings,
        [TableWarning::ClipNotRectangular { rules: 1 }]
    );
    assert_eq!(read.rules.len(), 1, "the rule after Q is read");
}

/// **A form that leaves a `q` open does not leave its clip on the page.** The
/// interpreter runs a form on a graphics-state stack of its own and drops
/// whatever `q` the form left open without a `Q`, so the observer's clip
/// stack has to go back to where the form found it — or the form's `/BBox`
/// clip stays in force for the rest of the page, and every rule drawn after
/// it outside that box is lost without a warning. A form that clips itself to
/// a corner and leaves its `q` open, drawn before a ruled grid — on its own,
/// and inside a `q`…`Q` of the page's, whose `Q` must find the page's clip
/// and not the form's: the grid's nine rules are read and its table found, as
/// they are with the form's `Q` written.
#[test]
fn a_form_that_leaves_a_q_open_does_not_clip_the_page() {
    let (ys, xs) = grid_lines(3, 4);
    let mut grid = String::from("0.5 w\n");
    for y in &ys {
        grid.push_str(&format!("72 {y} m 472 {y} l S\n"));
    }
    for x in &xs {
        grid.push_str(&format!("{x} 540 m {x} 600 l S\n"));
    }
    let shapes = [
        (&b"q 0 0 10 10 re W n 0 0 5 5 re f Q"[..], false),
        (&b"q 0 0 10 10 re W n 0 0 5 5 re f"[..], false),
        (&b"q 0 0 10 10 re W n 0 0 5 5 re f"[..], true),
    ];
    for (content, bracketed) in shapes {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        assert!(builder.add_form(
            b"Fm0",
            &FormXObject {
                bbox: [0.0, 0.0, 20.0, 20.0],
                matrix: None,
                group: None,
                content,
            },
        ));
        builder.add_page(612.0, 792.0, |page| {
            if bracketed {
                page.raw(b"q 0 0 612 792 re W n\n");
            }
            assert!(page.form(b"Fm0"));
            if bracketed {
                page.raw(b"Q\n");
            }
            page.raw(grid.as_bytes());
            for row in 0..3 {
                for column in 0..4 {
                    let (x, y) = (76.0 + column as f64 * 100.0, 586.0 - row as f64 * 20.0);
                    page.text(b"F1", 10.0, x, y, &format!("r{row}c{column}"));
                }
            }
        });
        let doc = open(built(
            "a form that leaves a q open does not clip the page",
            builder,
        ));
        let page = doc.page(0).expect("a page");
        let name = format!(
            "{} (bracketed {bracketed})",
            String::from_utf8_lossy(content)
        );
        let read = page.table_rules();
        assert!(read.warnings.is_empty(), "{name}: {:?}", read.warnings);
        assert_eq!(read.rules.len(), 9, "{name}");
        let found = page.inferred_tables(&TableOptions::default());
        assert_eq!(found.tables.len(), 1, "{name}");
        let table = &found.tables[0];
        assert_eq!(table.evidence, TableEvidence::Ruled, "{name}");
        assert_eq!((table.rows, table.columns), (3, 4), "{name}");
    }
}

/// **Past the cap no rule is read**, and the warning says how many there
/// were — the firing test the bounds ledger names, spending the cap and one
/// more.
#[test]
fn a_page_past_the_rule_cap_has_no_rules_read() {
    let mut content = String::new();
    for at in 0..=MAX_TABLE_RULES {
        let (x, y) = (
            (at % 100) as f64 * 5.0 + 20.0,
            (at / 100) as f64 * 4.0 + 20.0,
        );
        content.push_str(&format!("{x} {y} m {} {y} l\n", x + 3.0));
    }
    content.push_str("S\n");
    let read = rules(&drawn(&content));
    assert_eq!(
        read.warnings,
        [TableWarning::TooManyRules {
            drawn: MAX_TABLE_RULES + 1
        }]
    );
    assert!(read.rules.is_empty());
}

/// **Past the cap no fill is read either, and that is said.** A grid whose
/// first row is shaded, which is `FillBeneath` on its own, on a page that
/// then fills the cap's worth of small squares: the fills were kept up to the
/// cap with nothing said, so this shading, drawn first, was read as a header
/// where one drawn last would have been lost without a word. Now, as with
/// rules, none is read past the cap, the header is `FirstRow` — no evidence
/// — and `TooManyFills` says how many there were.
#[test]
fn a_page_past_the_fill_cap_has_no_fills_read() {
    let mut squares = String::from("0.85 g 72 580 300 20 re f\n0.5 g\n");
    for at in 0..MAX_TABLE_RULES {
        let (x, y) = (20 + (at % 128) * 4, 20 + (at / 128) * 3);
        squares.push_str(&format!("{x} {y} 3 3 re\n"));
    }
    squares.push_str("f\n");
    let thin = "72 580 m 372 580 l S\n";
    let doc = grid_with(&squares, thin);
    let found = doc
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    assert_eq!(
        found.warnings,
        [TableWarning::TooManyFills {
            drawn: MAX_TABLE_RULES + 1
        }]
    );
    assert_eq!(found.tables.len(), 1);
    assert_eq!(found.tables[0].header, HeaderEvidence::FirstRow);
    assert_eq!(
        rules(&doc).warnings,
        [TableWarning::TooManyFills {
            drawn: MAX_TABLE_RULES + 1
        }]
    );
}

/// **What is not a rule is not read as one**: a curve, a diagonal, a stroke
/// five points wide, a filled square, and a line shorter than two points.
#[test]
fn curves_diagonals_bars_and_dots_are_not_rules() {
    let read = rules(&drawn(concat!(
        "0.5 w 72 100 m 100 150 200 150 300 100 c S\n",
        "72 200 m 300 260 l S\n",
        "5 w 72 300 m 300 300 l S 0.5 w\n",
        "72 400 50 50 re f\n",
        "72 500 m 73 500 l S\n",
    )));
    assert!(read.rules.is_empty(), "{:?}", read.rules);
}

// ---- inferred tables: the lattice ----------------------------------------------------

fn hidden() -> TableOptions {
    TableOptions {
        hide_structure: true,
    }
}

/// A character's identity across two readings of one page: origin and text.
type Key = (u64, u64, String);

fn key(c: &tinker_pdf::TextChar) -> Key {
    (c.origin.0.to_bits(), c.origin.1.to_bits(), c.text.clone())
}

/// The design's scores for one stated table against the inferred ones:
/// whether one was found over it, whether its grid matches exactly, and how
/// many of the stated cells' characters the inference put in the same row and
/// column, of how many.
fn score(stated: &StatedTable, inferred: &[InferredTable]) -> (bool, bool, usize, usize) {
    let total: usize = stated.cells.iter().map(|c| c.chars.len()).sum();
    let Some(quad) = stated.quad else {
        return (false, false, 0, total);
    };
    let (sx0, sy0, sx1, sy1) = quad.bounds();
    let found = inferred.iter().find(|t| {
        let (x0, y0, x1, y1) = t.bounds.bounds();
        let overlap = (sx1.min(x1) - sx0.max(x0)).max(0.0) * (sy1.min(y1) - sy0.max(y0)).max(0.0);
        overlap * 2.0 >= (sx1 - sx0) * (sy1 - sy0)
    });
    let Some(table) = found else {
        return (false, false, 0, total);
    };
    let grid = table.rows == stated.rows && table.columns == stated.columns;
    let mut place = std::collections::BTreeMap::new();
    for cell in &table.cells {
        for c in &cell.chars {
            place.insert(key(c), (cell.row, cell.column));
        }
    }
    let agreeing = stated
        .cells
        .iter()
        .flat_map(|cell| cell.chars.iter().map(move |c| (cell, c)))
        .filter(|(cell, c)| place.get(&key(c)) == Some(&(cell.row, cell.column)))
        .count();
    (true, grid, agreeing, total)
}

/// Three rows of four cells, ruled with half-point strokes, each cell's text
/// `r{row}c{column}` drawn at its top left; `tag` tags the table row by row
/// in the tree, and the text is drawn **column by column**, as a producer
/// that fills a table a column at a time would.
fn ruled_grid(tag: bool) -> Document {
    let (ys, xs) = grid_lines(3, 4);
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        let mut rules = String::from("0.5 w\n");
        for y in &ys {
            rules.push_str(&format!("72 {y} m 472 {y} l S\n"));
        }
        for x in &xs {
            rules.push_str(&format!("{x} 540 m {x} 600 l S\n"));
        }
        page.raw(rules.as_bytes());
        let draw = |page: &mut tinker_pdf_cos::build::PageBuilder, row: usize, column: usize| {
            let (x, y) = (76.0 + column as f64 * 100.0, 586.0 - row as f64 * 20.0);
            page.text(b"F1", 10.0, x, y, &format!("r{row}c{column}"));
        };
        if tag {
            page.tagged_with(&Tag::new(b"Table"), |page| {
                for row in 0..3 {
                    page.tagged_with(&Tag::new(b"TR"), |page| {
                        for column in 0..4 {
                            let order = (row * 4 + column) as u64;
                            page.tagged_with(&Tag::new(b"TD").keyed(order + 1, order), |page| {
                                draw(page, row, column)
                            });
                        }
                    });
                }
            });
        } else {
            for column in 0..4 {
                for row in 0..3 {
                    draw(page, row, column);
                }
            }
        }
    });
    open(built("ruled grid", builder))
}

/// **A ruled grid is read row by row however it was drawn.** Untagged, its
/// text drawn a column at a time: one table, three rows, four columns, each
/// cell's text the one drawn inside it, ruled evidence, and a permutation
/// that is every character of the table once.
#[test]
fn a_ruled_grid_is_read_row_by_row_however_it_was_drawn() {
    let doc = ruled_grid(false);
    let page = doc.page(0).expect("a page");
    let found = page.inferred_tables(&TableOptions::default());
    assert!(found.warnings.is_empty(), "{:?}", found.warnings);
    assert_eq!(found.tables.len(), 1);
    let table = &found.tables[0];
    assert_eq!((table.rows, table.columns), (3, 4));
    assert_eq!(table.evidence, TableEvidence::Ruled);
    for cell in &table.cells {
        assert_eq!(cell.text, format!("r{}c{}", cell.row, cell.column));
    }
    let text: String = table.cells.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(text, "r0c0r0c1r0c2r0c3r1c0r1c1r1c2r1c3r2c0r2c1r2c2r2c3");
    let mut seen = table.permutation.clone();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), table.permutation.len());
    assert_eq!(table.permutation.len(), 12 * 4);
    // The page's own text is not touched.
    assert_eq!(
        page.text().plain_text(),
        ruled_grid(false)
            .page(0)
            .expect("a page")
            .text()
            .plain_text()
    );
}

/// **Against the tree it hid.** The same grid tagged row by row in the tree
/// and drawn column by column: with the tree hidden, the table is found over
/// the stated one, its grid is the stated grid, and every stated cell's
/// characters are in the same row and column — where the stream's order
/// reads the table a column at a time.
#[test]
fn a_ruled_grid_matches_the_table_it_was_tagged_as() {
    let doc = ruled_grid(true);
    let page = doc.page(0).expect("a page");
    let stated = page.stated_tables();
    assert_eq!(stated.len(), 1);
    let inferred = page.inferred_tables(&hidden());
    assert_eq!(inferred.warnings, [TableWarning::TreePresent]);
    let (found, grid, agreeing, total) = score(&stated[0], &inferred.tables);
    println!("ruled grid: found {found} grid {grid} cells {agreeing}/{total}");
    assert!(found && grid);
    assert_eq!(agreeing, total);
    assert_eq!(total, 48);
    // Without hiding it, the tree's table is the answer and nothing is
    // inferred.
    let declined = page.inferred_tables(&TableOptions::default());
    assert!(declined.tables.is_empty());
    assert_eq!(declined.warnings, [TableWarning::TreePresent]);
    assert!(matches!(
        page.tables(TableSource::Inferred),
        PageTables::Stated(_)
    ));
}

/// A three-column table of five rows, every cell bordered, as an EPUB author
/// sets one: `collapse` merges adjacent borders, `separate` leaves the CSS
/// default spacing between them.
fn bordered_book(model: &str) -> Document {
    let mut body = String::from("<table><tr><th>Name</th><th>Weight</th><th>Price</th></tr>");
    for (name, weight, price) in [
        ("Apple", "150", "1.20"),
        ("Banana", "120", "0.80"),
        ("Cherry", "5", "0.10"),
        ("Damson", "30", "0.45"),
    ] {
        body.push_str(&format!(
            "<tr><td>{name}</td><td>{weight}</td><td>{price}</td></tr>"
        ));
    }
    body.push_str("</table>");
    open(styled_book(
        "en",
        &format!("table {{ border-collapse: {model} }} td, th {{ border: 1px solid black; padding: 4px }}"),
        &body,
    ))
}

/// **A book's bordered table is recovered exactly**, in both of CSS 2.2
/// §17.6's border models: the answer key is the XHTML grid, through the tree
/// this engine's EPUB writer made of it; the rules are the borders its layout
/// drew. Found, the same grid, every character in its stated cell. What this
/// cannot show is said in the module documentation: the layout that drew the
/// rules and the inference that reads them share an author.
#[cfg(feature = "epub")]
#[test]
fn a_books_bordered_table_is_recovered_exactly() {
    for model in ["collapse", "separate"] {
        let doc = bordered_book(model);
        let mut scored = 0;
        for index in 0..doc.page_count() {
            let page = doc.page(index).expect("a page");
            let stated = page.stated_tables();
            if stated.is_empty() {
                continue;
            }
            let inferred = page.inferred_tables(&hidden());
            for table in &stated {
                let (found, grid, agreeing, total) = score(table, &inferred.tables);
                println!("{model}: found {found} grid {grid} cells {agreeing}/{total}");
                assert!(found && grid, "{model}: {} tables", inferred.tables.len());
                assert_eq!(agreeing, total, "{model}");
                scored += 1;
            }
        }
        assert_eq!(scored, 1, "{model}");
    }
}

/// **Nothing that is not a table is one**: a framed paragraph is a box of
/// one cell; a grid of empty boxes is a form; and no committed book's page
/// whose tree states no table, nor any committed `testdata` page, yields one.
#[test]
fn boxes_forms_and_untabled_pages_are_not_tables() {
    let boxed = drawn(concat!(
        "0.5 w 72 500 400 100 re S\n",
        "BT /F1 10 Tf 80 580 Td (A framed paragraph of prose, inside one box.) Tj ET\n",
    ));
    assert!(boxed
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default())
        .tables
        .is_empty());

    let (ys, xs) = grid_lines(4, 4);
    let mut form = String::from("0.5 w\n");
    for y in &ys {
        form.push_str(&format!("72 {y} m 472 {y} l S\n"));
    }
    for x in &xs {
        form.push_str(&format!("{x} 520 m {x} 600 l S\n"));
    }
    // Two labels in sixteen boxes: text in fewer than one cell in four.
    form.push_str("BT /F1 10 Tf 76 586 Td (Name:) Tj ET\n");
    form.push_str("BT /F1 10 Tf 76 566 Td (Date:) Tj ET\n");
    let form = drawn(&form);
    assert!(form
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default())
        .tables
        .is_empty());

    let mut extras = 0usize;
    let mut pages = 0usize;
    for dir in [
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata"),
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/epub"),
    ] {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .expect("the committed fixtures")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("pdf" | "epub")))
            .collect();
        entries.sort();
        for path in entries {
            let Ok(doc) = Document::open(std::fs::read(&path).expect("readable")) else {
                continue;
            };
            let doc = converted("a committed fixture", doc);
            for index in 0..doc.page_count() {
                let page = doc.page(index).expect("a page");
                if !page.stated_tables().is_empty() {
                    continue;
                }
                pages += 1;
                let found = page.inferred_tables(&hidden()).tables.len();
                if found > 0 {
                    println!("{path:?} page {index}: {found} tables");
                }
                extras += found;
            }
        }
    }
    println!("{extras} tables inferred over {pages} committed pages that state none");
    assert_eq!(extras, 0);
}

/// **A table in a cell is that cell's**, and a page lists the table around it
/// alone; **a table ending in the foot band may continue**; **a glyph across a
/// rule is counted**.
#[test]
fn nested_continued_and_crossed_tables_are_named() {
    let (ys, xs) = grid_lines(3, 4);
    let mut content = String::from("0.5 w\n");
    for y in &ys {
        content.push_str(&format!("72 {y} m 472 {y} l S\n"));
    }
    for x in &xs {
        content.push_str(&format!("{x} 540 m {x} 600 l S\n"));
    }
    for row in 0..3 {
        for column in 0..4 {
            let (x, y) = (76.0 + column as f64 * 100.0, 586.0 - row as f64 * 20.0);
            content.push_str(&format!(
                "BT /F1 10 Tf {x} {y} Td (r{row}c{column}) Tj ET\n"
            ));
        }
    }
    // Beside it, a grid of its own whose bottom-right cell — 372 to 472
    // across, 360 to 420 down — holds a two-by-two grid ruled small, every
    // inner line well over half an em from the cell's.
    let mut outer = String::from("0.5 w\n");
    for y in [480.0, 420.0, 360.0] {
        outer.push_str(&format!("272 {y} m 472 {y} l S\n"));
    }
    for x in [272.0, 372.0, 472.0] {
        outer.push_str(&format!("{x} 360 m {x} 480 l S\n"));
    }
    for (x, y, text) in [
        (276.0, 466.0, "a"),
        (376.0, 466.0, "b"),
        (276.0, 406.0, "c"),
    ] {
        outer.push_str(&format!("BT /F1 10 Tf {x} {y} Td ({text}) Tj ET\n"));
    }
    outer.push_str("0.2 w 385 370 m 460 370 l S 385 390 m 460 390 l S 385 410 m 460 410 l S\n");
    outer.push_str("385 370 m 385 410 l S 420 370 m 420 410 l S 460 370 m 460 410 l S\n");
    outer.push_str("BT /F1 10 Tf 390 395 Td (d) Tj ET BT /F1 10 Tf 425 375 Td (e) Tj ET\n");
    let nested = drawn(&outer);
    let found = nested
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    let shapes: Vec<(usize, usize)> = found.tables.iter().map(|t| (t.rows, t.columns)).collect();
    assert_eq!(shapes, [(2, 2)]);
    assert_eq!(found.tables[0].warnings, []);
    let holders: Vec<usize> = found.tables[0]
        .cells
        .iter()
        .map(|c| c.tables.len())
        .collect();
    assert_eq!(holders, [0, 0, 0, 1]);
    let inner = &found.tables[0].cells[3].tables[0].table;
    let texts: Vec<&str> = inner.cells.iter().map(|c| c.text.as_str()).collect();
    assert_eq!((inner.rows, inner.columns), (2, 2));
    assert_eq!(texts, ["d", "", "", "e"]);

    let doc = drawn(&content);
    let found = doc
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    assert_eq!(found.tables.len(), 1);
    assert!(
        found.tables[0].warnings.is_empty(),
        "{:?}",
        found.tables[0].warnings
    );

    // The same grid at the foot of the page, its last rule at y = 40.
    let shifted: String = content
        .lines()
        .take(1 + ys.len() + xs.len())
        .map(|l| {
            l.replace(" 600", " 100")
                .replace(" 580", " 80")
                .replace(" 560", " 60")
                .replace(" 540", " 40")
                + "\n"
        })
        .collect();
    let mut low = shifted;
    for row in 0..3 {
        for column in 0..4 {
            let (x, y) = (76.0 + column as f64 * 100.0, 86.0 - row as f64 * 20.0);
            low.push_str(&format!(
                "BT /F1 10 Tf {x} {y} Td (r{row}c{column}) Tj ET\n"
            ));
        }
    }
    let found = drawn(&low)
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    assert_eq!(found.tables.len(), 1);
    assert!(found.tables[0]
        .warnings
        .contains(&TableWarning::MayContinue));

    // A word drawn across the rule at x = 172: set from 148, its second `d`
    // runs from 170.2 to 175.8, so the rule passes through its middle.
    let mut crossed = content
        .lines()
        .take(1 + ys.len() + xs.len())
        .map(|l| format!("{l}\n"))
        .collect::<String>();
    crossed.push_str("BT /F1 10 Tf 148 586 Td (straddling) Tj ET\n");
    crossed.push_str("BT /F1 10 Tf 280 566 Td (inside) Tj ET\n");
    let found = drawn(&crossed)
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    assert_eq!(found.tables.len(), 1);
    assert!(found.tables[0]
        .warnings
        .iter()
        .any(|w| matches!(w, TableWarning::TextCrossesRule { chars } if *chars > 0)));
}

/// Every stream position the page's tables hold, each once, or a panic
/// naming the one held twice.
fn held_once(tables: &[InferredTable]) -> usize {
    let mut seen = std::collections::BTreeSet::new();
    for table in tables {
        for at in &table.permutation {
            assert!(seen.insert(*at), "character {at} is in two tables");
        }
    }
    seen.len()
}

/// **A table in a merged cell is nested too, and no character is in two
/// tables of the page's.** A grid of two rows whose second row is one cell
/// across both columns — no rule at x = 222 under y = 560 — holds a small grid
/// of its own that straddles where that rule would be: in no one grid cell of
/// the outer table, and in the one cell those two make.
#[test]
fn a_table_in_a_merged_cell_is_nested_and_held_once() {
    let mut content = String::from("0.5 w\n");
    for y in [600.0, 560.0, 480.0] {
        content.push_str(&format!("72 {y} m 372 {y} l S\n"));
    }
    content.push_str("72 480 m 72 600 l S 372 480 m 372 600 l S 222 560 m 222 600 l S\n");
    for y in [545.0, 525.0, 505.0] {
        content.push_str(&format!("150 {y} m 300 {y} l S\n"));
    }
    for x in [150.0, 225.0, 300.0] {
        content.push_str(&format!("{x} 505 m {x} 545 l S\n"));
    }
    for (x, y, text) in [
        (80.0, 575.0, "a"),
        (230.0, 575.0, "b"),
        (155.0, 530.0, "c"),
        (230.0, 530.0, "d"),
        (155.0, 510.0, "e"),
        (230.0, 510.0, "f"),
    ] {
        content.push_str(&format!("BT /F1 10 Tf {x} {y} Td ({text}) Tj ET\n"));
    }
    let found = drawn(&content)
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    let shapes: Vec<(usize, usize)> = found.tables.iter().map(|t| (t.rows, t.columns)).collect();
    assert_eq!(shapes, [(2, 2)]);
    let table = &found.tables[0];
    assert_eq!(table.warnings, []);
    let merged = table
        .cells
        .iter()
        .find(|c| c.row == 1)
        .expect("the merged row");
    assert_eq!(merged.col_span, 2);
    assert_eq!(merged.text, "cdef");
    let [inner] = merged.tables.as_slice() else {
        panic!("one table in it: {:?}", merged.tables);
    };
    assert_eq!(inner.chars, 0..4);
    let texts: Vec<&str> = inner.table.cells.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(texts, ["c", "d", "e", "f"]);
    assert_eq!(held_once(&found.tables), 6);
}

/// **Lattices that pass each other are no table.** Two small grids, each
/// connected, whose frames overlap with neither inside the other — one's
/// verticals run past the other's corner without meeting a rule of it —
/// would each claim what lies in the overlap; neither is read, and the page
/// says so.
#[test]
fn lattices_whose_frames_cross_are_no_table() {
    let content = concat!(
        "0.5 w\n",
        // One grid: a row of two cells, 72 to 272 across, 560 to 600 down.
        "72 600 m 272 600 l S 72 560 m 272 560 l S\n",
        "72 560 m 72 600 l S 172 560 m 172 600 l S 272 560 m 272 600 l S\n",
        // The other: a row of two cells, 250 to 400 across, 540 to 580
        // down — its leftmost vertical drawn under its frame, its top rule
        // starting right of the first grid's.
        "250 540 m 400 540 l S 300 580 m 400 580 l S\n",
        "250 500 m 250 540 l S 300 520 m 300 590 l S 400 520 m 400 590 l S\n",
        "BT /F1 10 Tf 80 575 Td (a) Tj ET BT /F1 10 Tf 180 575 Td (b) Tj ET\n",
        "BT /F1 10 Tf 260 552 Td (c) Tj ET BT /F1 10 Tf 320 552 Td (d) Tj ET\n",
    );
    let found = drawn(content)
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    assert!(found.tables.is_empty(), "{:?}", found.tables);
    assert_eq!(
        found.warnings,
        [TableWarning::LatticesCross { lattices: 2 }]
    );

    // Nor is a table inside one of them, whose text may be either's.
    let mut inside = content.to_owned();
    inside.push_str("85 590 m 155 590 l S 85 568 m 155 568 l S\n");
    inside.push_str("85 568 m 85 590 l S 120 568 m 120 590 l S 155 568 m 155 590 l S\n");
    inside.push_str("BT /F1 10 Tf 125 575 Td (e) Tj ET\n");
    let found = drawn(&inside)
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    assert!(found.tables.is_empty(), "{:?}", found.tables);
    assert_eq!(
        found.warnings,
        [TableWarning::LatticesCross { lattices: 2 }]
    );

    // Either grid alone is a table.
    let alone: String = content
        .lines()
        .filter(|l| !l.starts_with("250") && !l.contains("(c)"))
        .map(|l| format!("{l}\n"))
        .collect();
    let found = drawn(&alone)
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    assert_eq!(found.tables.len(), 1);
    assert!(found.warnings.is_empty(), "{:?}", found.warnings);
}

/// **Nine hundred small tables are read, each character once.** Thirty rows
/// of thirty grids of two cells, a letter in each: every grid a table, and
/// each reading only the characters within its own frame.
#[test]
fn a_page_of_small_tables_reads_each_one() {
    let mut content = String::from("0.2 w\n");
    for row in 0..30 {
        for column in 0..30 {
            let (x, y) = (8.0 + column as f64 * 20.0, 20.0 + row as f64 * 25.0);
            let (right, top) = (x + 16.0, y + 8.0);
            content.push_str(&format!(
                "{x} {y} m {right} {y} l S {x} {top} m {right} {top} l S\n"
            ));
            for v in [x, x + 8.0, right] {
                content.push_str(&format!("{v} {y} m {v} {top} l S\n"));
            }
            for cell in 0..2 {
                content.push_str(&format!(
                    "BT /F1 4 Tf {} {} Td (x) Tj ET\n",
                    x + 2.0 + cell as f64 * 8.0,
                    y + 2.5
                ));
            }
        }
    }
    let doc = drawn(&content);
    let page = doc.page(0).expect("a page");
    let found = page.inferred_tables(&TableOptions::default());
    assert_eq!(found.tables.len(), 900);
    assert!(found.tables.iter().all(|t| t.cells.len() == 2));
    assert_eq!(held_once(&found.tables), 1_800);
}

/// **A page of hatching is not a table, and is not a square's worth of
/// cells.** Two hundred lines each way, one word in one cell: a lattice of
/// nearly forty thousand cells that holds text in one, refused before a cell
/// is made.
#[test]
fn a_page_of_hatching_makes_no_cells() {
    let mut content = String::from("0.2 w\n");
    for at in 0..200 {
        let v = 20.0 + at as f64 * 2.8;
        content.push_str(&format!("20 {v} m 580 {v} l S {v} 20 m {v} 580 l S\n"));
    }
    content.push_str("BT /F1 1 Tf 21 21 Td (x) Tj ET\n");
    let found = drawn(&content)
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    assert!(found.tables.is_empty());
    assert_eq!(found.rules.len(), 400);
}

/// **A cell of two lines reads top line first**, whichever the producer drew
/// first.
#[test]
fn a_cell_of_two_lines_reads_from_its_top_line() {
    let read = drawn(concat!(
        "0.5 w 72 600 m 272 600 l S 72 560 m 272 560 l S 72 520 m 272 520 l S\n",
        "72 520 m 72 600 l S 172 520 m 172 600 l S 272 520 m 272 600 l S\n",
        "BT /F1 10 Tf 76 572 Td (second) Tj ET BT /F1 10 Tf 76 586 Td (first) Tj ET\n",
        "BT /F1 10 Tf 176 586 Td (b) Tj ET BT /F1 10 Tf 76 546 Td (c) Tj ET\n",
    ));
    let found = read
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    assert_eq!(found.tables.len(), 1);
    assert_eq!(found.tables[0].cells[0].text, "firstsecond");
}

/// **Rules that stop short of each other still meet**: the verticals of a
/// grid drawn two points short of the horizontals at both ends, as a
/// producer that leaves the corners open draws them, rule one table.
#[test]
fn rules_that_stop_short_still_meet() {
    let (ys, xs) = grid_lines(3, 4);
    let mut content = String::from("0.5 w\n");
    for y in &ys {
        content.push_str(&format!("72 {y} m 472 {y} l S\n"));
    }
    for x in &xs {
        content.push_str(&format!("{x} 542 m {x} 598 l S\n"));
    }
    for row in 0..3 {
        for column in 0..4 {
            let (x, y) = (76.0 + column as f64 * 100.0, 586.0 - row as f64 * 20.0);
            content.push_str(&format!(
                "BT /F1 10 Tf {x} {y} Td (r{row}c{column}) Tj ET\n"
            ));
        }
    }
    let found = drawn(&content)
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    let shapes: Vec<(usize, usize)> = found.tables.iter().map(|t| (t.rows, t.columns)).collect();
    assert_eq!(shapes, [(3, 4)]);
}

/// The width of "Weight" in Helvetica at ten points, by the font's own metrics: W 944,
/// e 556, i 222, g 556, h 556, t 278.
const WEIGHT: f64 = 31.12;

/// Three rows of `columns` cells of "Weight", `padding` points of paper between a cell's
/// sides and its text, over the text and under it, with `extra` drawn after them and all of
/// it turned as `turn` says. The first cell's text starts at (72 + `padding`, 590).
fn cells_of_weight(columns: usize, padding: f64, extra: &str, turn: &str) -> Document {
    let (wide, high) = (WEIGHT + 2.0 * padding, 10.0 + 2.0 * padding);
    // A tenth of the ten points is under where the letters end, and a fifth is their descent.
    let top = 590.0 + 7.5 + padding;
    let mut content = format!("{turn} 0.5 w\n");
    for row in 0..=3 {
        let y = top - row as f64 * high;
        let end = 72.0 + columns as f64 * wide;
        content.push_str(&format!("72 {y} m {end} {y} l S\n"));
    }
    for column in 0..=columns {
        let x = 72.0 + column as f64 * wide;
        content.push_str(&format!("{x} {} m {x} {top} l S\n", top - 3.0 * high));
    }
    for row in 0..3 {
        for column in 0..columns {
            let x = 72.0 + column as f64 * wide + padding;
            let y = 590.0 - row as f64 * high;
            content.push_str(&format!("BT /F1 10 Tf {x} {y} Td (Weight) Tj ET\n"));
        }
    }
    content.push_str(extra);
    drawn(&content)
}

/// Holds `document` to be read as one table of `shape`'s rows and columns, "Weight" in each
/// cell, on a page of `rules` rules.
fn is_a_table_of_weights(what: &str, document: &Document, shape: (usize, usize), rules: usize) {
    let found = document
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    assert_eq!(found.tables.len(), 1, "{what}");
    let table = &found.tables[0];
    assert_eq!((table.rows, table.columns), shape, "{what}");
    assert!(table.warnings.is_empty(), "{what}: {:?}", table.warnings);
    assert_eq!(table.cells.len(), shape.0 * shape.1, "{what}");
    for cell in &table.cells {
        assert_eq!(cell.text, "Weight", "{what}");
        assert_eq!((cell.row_span, cell.col_span), (1, 1), "{what}");
    }
    assert_eq!(table.header, HeaderEvidence::FirstRow, "{what}");
    assert_eq!(
        found.rules.len(),
        rules,
        "{what}: the page's rules are all told"
    );
}

/// **An underline in a cell is no rule of its table**, nor is a line through a word: it ends
/// where its letters do, which in a cell of a pixel's padding is near enough to the cell's
/// sides to meet them, and the row that it is in is one row. Neither is one drawn a letter at
/// a time, two under one word, or one of a table that is turned.
#[test]
fn a_line_of_a_cells_text_is_no_rule_of_the_table() {
    let padding = 0.75;
    let x = 72.0 + padding;
    let under = format!("{x} 588.6 {WEIGHT} 0.5 re f\n");
    // Under "We" and under "ight", and through the word.
    let first = 15.0;
    let parts = format!(
        "{x} 588.6 {first} 0.5 re f {} 588.6 {} 0.5 re f\n",
        x + first,
        WEIGHT - first
    );
    let begins = format!("{x} 588.6 {first} 0.5 re f\n");
    let ends = format!("{} 588.6 {} 0.5 re f\n", x + first, WEIGHT - first);
    let through = format!("0.5 w {x} 592.8 m {} 592.8 l S\n", x + WEIGHT);
    let double = format!("{x} 588.9 {WEIGHT} 0.4 re f {x} 587.9 {WEIGHT} 0.4 re f\n");
    let whole = "";
    let turned = "0 1 -1 0 700 300 cm";
    for (what, extra, more, turn) in [
        ("no line", "", 0, whole),
        ("under the word", under.as_str(), 1, whole),
        ("in two parts", parts.as_str(), 2, whole),
        ("under its first letters", begins.as_str(), 1, whole),
        ("under its last letters", ends.as_str(), 1, whole),
        ("through it", through.as_str(), 1, whole),
        ("two under it", double.as_str(), 2, whole),
        ("under a turned word", under.as_str(), 1, turned),
        ("through a turned word", through.as_str(), 1, turned),
    ] {
        let document = cells_of_weight(2, padding, extra, turn);
        // The rows of a table on its side are the page's columns.
        let shape = if turn.is_empty() { (3, 2) } else { (2, 3) };
        is_a_table_of_weights(what, &document, shape, 7 + more);
    }
}

/// **A side of a cell that is full of text is a rule of the table**, though it is as near
/// under the letters as an underline and as long as they are: a rule across it ends it at
/// both ends or meets it on its way.
#[test]
fn a_side_of_a_cell_that_its_text_fills_is_a_rule_of_the_table() {
    // The rules are two and a half points under the letters' feet, and end where they do.
    for columns in [1, 2] {
        let document = cells_of_weight(columns, 0.0, "", "");
        is_a_table_of_weights("full cells", &document, (3, columns), 5 + columns);
    }
    // Each cell's own sides, drawn a side at a time and in dashes.
    let mut sides = String::new();
    let mut dashes = String::new();
    let mut texts = String::new();
    for row in 0..3 {
        for column in 0..2 {
            let (x0, y0) = (72.0 + column as f64 * WEIGHT, 587.5 - row as f64 * 10.0);
            let (x1, y1) = (x0 + WEIGHT, y0 + 10.0);
            for y in [y0, y1] {
                sides.push_str(&format!("{x0} {y} m {x1} {y} l S\n"));
                for dash in 0..6 {
                    let x = x0 + 0.5 + dash as f64 * 5.0;
                    dashes.push_str(&format!("{x} {} 3 0.75 re f\n", y - 0.375));
                }
            }
            for x in [x0, x1] {
                sides.push_str(&format!("{x} {y0} m {x} {y1} l S\n"));
                dashes.push_str(&format!("{x} {y0} m {x} {y1} l S\n"));
            }
            let y = 590.0 - row as f64 * 10.0;
            texts.push_str(&format!("BT /F1 10 Tf {x0} {y} Td (Weight) Tj ET\n"));
        }
    }
    let sides = drawn(&format!("0.5 w {sides}{texts}"));
    is_a_table_of_weights("each cell's sides", &sides, (3, 2), 24);
    let dashes = drawn(&format!("0.5 w {dashes}{texts}"));
    is_a_table_of_weights("dashes", &dashes, (3, 2), 6 * (2 * 6 + 2));
}

/// **A book's table of links is recovered exactly** in both of CSS 2.2 §17.6's border models,
/// with a pixel's padding and with none: the underlines are where the layout drew them.
#[cfg(feature = "epub")]
#[test]
fn a_books_table_of_links_is_recovered_exactly() {
    let mut body = String::from("<table>");
    for (name, price) in [("Apple", "1.20"), ("Banana", "0.80"), ("Fig", "0.10")] {
        body.push_str(&format!(
            "<tr><td><a href=\"#x\">{name}</a></td><td>{price} <a href=\"#x\">each</a></td></tr>"
        ));
    }
    body.push_str("</table>");
    for model in ["collapse", "separate"] {
        for padding in [0, 1, 4] {
            let what = format!("{model}, padding {padding}");
            let doc = open(styled_book(
                "en",
                &format!(
                    "table {{ border-collapse: {model} }} a {{ text-decoration: underline }} \
                     td {{ border: 1px solid black; padding: {padding}px }}"
                ),
                &body,
            ));
            let page = doc.page(0).expect("a page");
            let stated = page.stated_tables();
            assert_eq!(stated.len(), 1, "{what}");
            let inferred = page.inferred_tables(&hidden());
            let (found, grid, agreeing, total) = score(&stated[0], &inferred.tables);
            assert!(found && grid, "{what}: {} tables", inferred.tables.len());
            assert_eq!(agreeing, total, "{what}");
        }
    }
}

// ---- spans, header evidence, direction --------------------------------------------

/// **A book's spanned table is recovered with its spans**: [`FRUIT`] —
/// a column span and a row span — bordered cell by cell, in both border
/// models. Where the markup merges cells the layout draws no border between
/// them, so the lattice has no rule there, and the shape the missing rules
/// leave is the span. Every cell at its stated place with its stated span,
/// and every character in its stated cell.
#[cfg(feature = "epub")]
#[test]
fn a_books_spanned_table_is_recovered_with_its_spans() {
    for model in ["collapse", "separate"] {
        let doc = open(styled_book(
            "en",
            &format!(
                "table {{ border-collapse: {model} }} td, th {{ border: 1px solid black; padding: 4px }}"
            ),
            FRUIT,
        ));
        let page = doc.page(0).expect("a page");
        let stated = page.stated_tables();
        assert_eq!(stated.len(), 1);
        let inferred = page.inferred_tables(&hidden());
        let (found, grid, agreeing, total) = score(&stated[0], &inferred.tables);
        println!("{model}: found {found} grid {grid} cells {agreeing}/{total}");
        assert!(found && grid, "{model}");
        assert_eq!(agreeing, total, "{model}");
        let table = &inferred.tables[0];
        let shape = |cells: Vec<(usize, usize, usize, usize)>| {
            let mut cells = cells;
            cells.sort_unstable();
            cells
        };
        assert_eq!(
            shape(
                table
                    .cells
                    .iter()
                    .map(|c| (c.row, c.column, c.row_span, c.col_span))
                    .collect()
            ),
            shape(
                stated[0]
                    .cells
                    .iter()
                    .map(|c| (c.row, c.column, c.row_span, c.col_span))
                    .collect()
            ),
            "{model}"
        );
        assert!(table.warnings.is_empty(), "{model}: {:?}", table.warnings);
    }
}

/// A three-by-three ruled grid whose interior rules are those `keep` lets
/// through — `(horizontal, index along the other axis, row or column)` —
/// with a letter in every cell.
fn partly_ruled(keep: impl Fn(bool, usize, usize) -> bool) -> Document {
    let mut content = String::from("0.5 w 72 600 m 372 600 l S 72 540 m 372 540 l S\n");
    content.push_str("72 540 m 72 600 l S 372 540 m 372 600 l S\n");
    for row in 0..3 {
        for column in 0..3 {
            let (x0, y1) = (72.0 + column as f64 * 100.0, 600.0 - row as f64 * 20.0);
            // The rule under this cell and the one to its right.
            if row < 2 && keep(true, row, column) {
                content.push_str(&format!(
                    "{x0} {} m {} {} l S\n",
                    y1 - 20.0,
                    x0 + 100.0,
                    y1 - 20.0
                ));
            }
            if column < 2 && keep(false, row, column) {
                content.push_str(&format!(
                    "{} {} m {} {y1} l S\n",
                    x0 + 100.0,
                    y1 - 20.0,
                    x0 + 100.0
                ));
            }
            let letter = (b'a' + (row * 3 + column) as u8) as char;
            content.push_str(&format!(
                "BT /F1 10 Tf {} {} Td ({letter}) Tj ET\n",
                x0 + 4.0,
                y1 - 14.0
            ));
        }
    }
    drawn(&content)
}

/// **A missing rule is a span; a shape that is not a rectangle is named.**
/// The rule between the first two cells of the top row left out is a column
/// span of two; leave out the rule under the first cell as well and the
/// three cells make an L, which no span describes, so they stay grid cells
/// and `SpanNotRectangular` says where.
#[test]
fn a_missing_rule_is_a_span_and_an_l_is_named() {
    let doc = partly_ruled(|horizontal, row, column| !(!horizontal && row == 0 && column == 0));
    let table = &doc
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default())
        .tables[0];
    let first = &table.cells[0];
    assert_eq!(
        (first.row, first.column, first.row_span, first.col_span),
        (0, 0, 1, 2)
    );
    assert_eq!(first.text, "ab");
    assert_eq!(table.cells.len(), 8);
    assert!(table.warnings.is_empty(), "{:?}", table.warnings);

    let doc = partly_ruled(|horizontal, row, column| {
        // Neither rule of the first cell — not the one to its right, not
        // the one under it.
        let _ = horizontal;
        row != 0 || column != 0
    });
    let table = &doc
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default())
        .tables[0];
    assert_eq!(
        table.warnings,
        [TableWarning::SpanNotRectangular { row: 0, column: 0 }]
    );
    assert_eq!(table.cells.len(), 9, "the L stays three grid cells");
}

/// A ruled three-by-three grid of letters, with `extra` drawn under it.
fn grid_with(extra: &str, rule_under_first: &str) -> Document {
    let mut content = String::from(extra);
    content.push_str("0 g 0.5 w 72 600 m 372 600 l S 72 540 m 372 540 l S 72 560 m 372 560 l S\n");
    content.push_str(rule_under_first);
    for x in [72.0, 172.0, 272.0, 372.0] {
        content.push_str(&format!("{x} 540 m {x} 600 l S\n"));
    }
    for row in 0..3 {
        for column in 0..3 {
            let letter = (b'a' + (row * 3 + column) as u8) as char;
            content.push_str(&format!(
                "BT /F1 10 Tf {} {} Td ({letter}) Tj ET\n",
                76.0 + column as f64 * 100.0,
                586.0 - row as f64 * 20.0
            ));
        }
    }
    drawn(&content)
}

fn header_of(doc: &Document) -> HeaderEvidence {
    doc.page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default())
        .tables[0]
        .header
}

/// **Header evidence is what the ink shows.** A grey fill under the first
/// row and none under the second: `FillBeneath`. The unfilled twin:
/// `FirstRow`, which is no evidence and says so. A rule under the first row
/// three times the others' weight, or doubled where they are single:
/// `RuleBeneath`. A book whose header cells have a background: `FillBeneath`.
#[cfg(feature = "epub")]
#[test]
fn header_evidence_is_what_the_ink_shows() {
    let thin = "72 580 m 372 580 l S\n";
    assert_eq!(
        header_of(&grid_with("0.85 g 72 580 300 20 re f\n", thin)),
        HeaderEvidence::FillBeneath
    );
    assert_eq!(header_of(&grid_with("", thin)), HeaderEvidence::FirstRow);
    // Shading under both rows is a striped table, not a header.
    assert_eq!(
        header_of(&grid_with("0.85 g 72 560 300 40 re f\n", thin)),
        HeaderEvidence::FirstRow
    );
    assert_eq!(
        header_of(&grid_with("", "1.5 w 72 580 m 372 580 l S 0.5 w\n")),
        HeaderEvidence::RuleBeneath
    );
    assert_eq!(
        header_of(&grid_with(
            "",
            "72 580 m 372 580 l S 72 581.5 m 372 581.5 l S\n"
        )),
        HeaderEvidence::RuleBeneath
    );

    let book = open(styled_book(
        "en",
        "table { border-collapse: collapse } td, th { border: 1px solid black; padding: 4px } th { background: #cccccc }",
        "<table><tr><th>Name</th><th>Price</th></tr><tr><td>Apple</td><td>1.20</td></tr><tr><td>Banana</td><td>0.80</td></tr></table>",
    ));
    let page = book.page(0).expect("a page");
    let found = page.inferred_tables(&hidden());
    assert_eq!(found.tables.len(), 1);
    assert_eq!(found.tables[0].header, HeaderEvidence::FillBeneath);
}

/// A one-row table sets no row apart.
#[test]
fn a_one_row_table_has_no_header_evidence() {
    let doc = drawn(concat!(
        "0.5 w 72 600 m 372 600 l S 72 580 m 372 580 l S\n",
        "72 580 m 72 600 l S 172 580 m 172 600 l S 272 580 m 272 600 l S 372 580 m 372 600 l S\n",
        "BT /F1 10 Tf 76 586 Td (a) Tj ET BT /F1 10 Tf 176 586 Td (b) Tj ET BT /F1 10 Tf 276 586 Td (c) Tj ET\n",
    ));
    assert_eq!(header_of(&doc), HeaderEvidence::None);
}

/// The letters [`hebrew`] has a face for.
const HEBREW: &str = "\u{5D0}\u{5D1}\u{5D2}\u{5D3}\u{5D4}\u{5D5}";

/// A page of `ink`, and of Hebrew letters, each drawn twice over where it says
/// at ten points, in visual order the way a producer draws them.
fn hebrew(label: &str, ink: &str, letters: &[(char, f64, f64)]) -> Document {
    use epub_support::typeface::Face;
    use tinker_pdf_cos::build::{Glyph, PlacedGlyph};
    let face = Face::new("Fixture Hebrew", HEBREW);
    let program = face.build();
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F0", b"FixtureHebrew", &program));
    let mut content = ink.as_bytes().to_vec();
    for (letter, x, y) in letters {
        let text = letter.to_string();
        let glyphs: Vec<PlacedGlyph<'_>> = (0..2)
            .map(|i| PlacedGlyph {
                glyph: Glyph {
                    id: face.glyph_of(*letter).expect("covered"),
                    text: &text,
                },
                x: i as f64 * 5.0,
                rise: 0.0,
            })
            .collect();
        assert!(builder.glyph_run(
            &mut content,
            b"F0",
            10.0,
            [1.0, 0.0, 0.0, 1.0, *x, *y],
            &glyphs
        ));
    }
    builder.add_page(612.0, 792.0, |page| page.raw(&content));
    open(built(label, builder))
}

/// **A right-to-left table is read from the right.** A ruled two-by-three
/// grid of Hebrew words, each set in visual order the way a producer draws
/// one: most of the table's characters are on right-to-left lines, so column
/// 0 is the rightmost and each row reads right to left.
#[test]
fn a_right_to_left_table_reads_from_the_right() {
    let letters: Vec<char> = HEBREW.chars().collect();
    let ink = concat!(
        "0.5 w 72 600 m 372 600 l S 72 580 m 372 580 l S 72 560 m 372 560 l S\n",
        "72 560 m 72 600 l S 172 560 m 172 600 l S 272 560 m 272 600 l S 372 560 m 372 600 l S\n",
    );
    // Cell (row, grid column) holds two copies of one letter, so which cell
    // a reading puts first is visible in its text.
    let mut drawn = Vec::new();
    for row in 0..2 {
        for column in 0..3 {
            let (x, y) = (90.0 + column as f64 * 100.0, 586.0 - row as f64 * 20.0);
            drawn.push((letters[row * 3 + column], x, y));
        }
    }
    let doc = hebrew("a right to left table reads from the right", ink, &drawn);
    let found = doc
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    assert_eq!(found.tables.len(), 1);
    let table = &found.tables[0];
    let first = &table.cells[0];
    assert_eq!((first.row, first.column), (0, 0));
    // The rightmost cell of the top row — grid column 2 — is read first.
    assert_eq!(first.text, letters[2].to_string().repeat(2));
    let row: String = table
        .cells
        .iter()
        .filter(|c| c.row == 0)
        .map(|c| c.text.chars().next().unwrap_or(' '))
        .collect();
    assert_eq!(
        row,
        [letters[2], letters[1], letters[0]]
            .iter()
            .collect::<String>()
    );
    let (x0, _, _, _) = first.quad.bounds();
    assert!(x0 > 270.0, "column 0 is the rightmost");
}

// ---- aligned tables -------------------------------------------------------------

/// **A committed book's unruled table is found by its alignment.** The two
/// calibre books and three of the pandoc ones lay their twelve-cell table out
/// as a grid with no border round its cells: the header row over its columns,
/// the body rows starting at three recurring left edges. With the tree hidden
/// it is found as an `Aligned` table — named `NoRules` — over the stated one,
/// with the stated grid and every character in its stated cell: recall over
/// the committed books' five stated tables is five, by alignment, and none by
/// rules.
#[cfg(feature = "epub")]
#[test]
fn a_committed_books_unruled_table_is_found_by_its_alignment() {
    let books = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/epub");
    let mut entries: Vec<_> = std::fs::read_dir(books)
        .expect("the committed books")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "epub"))
        .collect();
    entries.sort();
    let (mut stated_count, mut found_aligned, mut found_ruled) = (0usize, 0usize, 0usize);
    for path in entries {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let doc = open(std::fs::read(&path).expect("readable"));
        for index in 0..doc.page_count() {
            let page = doc.page(index).expect("a page");
            let stated = page.stated_tables();
            if stated.is_empty() {
                continue;
            }
            let inferred = page.inferred_tables(&hidden());
            for table in &stated {
                stated_count += 1;
                let (found, grid, agreeing, total) = score(table, &inferred.tables);
                let evidence = inferred.tables.first().map(|t| t.evidence);
                println!(
                    "{name}: found {found} ({evidence:?}) grid {grid} cells {agreeing}/{total}"
                );
                assert!(found && grid, "{name}");
                assert_eq!(agreeing, total, "{name}");
                let t = &inferred.tables[0];
                assert_eq!(t.evidence, TableEvidence::Aligned, "{name}");
                assert_eq!(t.warnings, [TableWarning::NoRules], "{name}");
                if found {
                    match evidence {
                        Some(TableEvidence::Aligned) => found_aligned += 1,
                        _ => found_ruled += 1,
                    }
                }
            }
        }
    }
    println!("{stated_count} stated tables: {found_aligned} found aligned, {found_ruled} ruled");
    assert_eq!((stated_count, found_aligned, found_ruled), (5, 5, 0));
}

/// A line of words, deterministic in `seed`, at least `length` characters.
fn prose(seed: usize, length: usize) -> String {
    const WORDS: &[&str] = &[
        "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india",
        "juliett", "kilo", "lima", "mike", "november", "oscar", "papa",
    ];
    let mut out = String::new();
    let mut at = seed.wrapping_mul(7);
    while out.len() < length {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(WORDS[at % WORDS.len()]);
        at = at.wrapping_mul(31).wrapping_add(17);
    }
    out
}

/// **Prose is not a table**: a paragraph, whose lines are one fragment each;
/// two columns of it side by side, whose rows are two fragments starting at
/// two recurring edges — columns of a page, both as wide as a column of prose
/// is; and two rows of aligned words, one fewer than a run needs.
#[test]
fn prose_in_one_column_or_two_is_not_a_table() {
    let mut paragraph = String::new();
    for row in 0..12 {
        paragraph.push_str(&format!(
            "BT /F1 10 Tf 72 {} Td ({}) Tj ET\n",
            700 - row * 12,
            prose(row, 90)
        ));
    }
    let found = drawn(&paragraph)
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    assert!(found.tables.is_empty());

    let mut columns = String::new();
    for row in 0..20 {
        for (x, seed) in [(72, row), (324, 100 + row)] {
            columns.push_str(&format!(
                "BT /F1 10 Tf {x} {} Td ({}) Tj ET\n",
                700 - row * 12,
                prose(seed, 40)
            ));
        }
    }
    let found = drawn(&columns)
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    assert!(found.tables.is_empty(), "{} tables", found.tables.len());

    let two = drawn(concat!(
        "BT /F1 10 Tf 72 700 Td (Name) Tj ET BT /F1 10 Tf 200 700 Td (Price) Tj ET\n",
        "BT /F1 10 Tf 72 688 Td (Apple) Tj ET BT /F1 10 Tf 200 688 Td (1.20) Tj ET\n",
    ));
    assert!(two
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default())
        .tables
        .is_empty());
}

/// **An unruled table tagged as one is found as one**, against the tree it
/// hid: four rows of three short cells at recurring left edges — each row
/// set up to a point off the others, as a producer rounding positions sets
/// them, which the quarter-em tolerance absorbs — drawn a column at a time.
#[test]
fn an_unruled_tagged_table_is_found_by_its_alignment() {
    let cells = [
        ["Name", "Weight", "Price"],
        ["Apple", "150", "1.20"],
        ["Banana", "120", "0.80"],
        ["Cherry", "5", "0.10"],
    ];
    // The tagging API orders by key within a parent, so the table is built
    // with its cells keyed in reading order and drawn column by column.
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        page.tagged_with(&Tag::new(b"Table"), |page| {
            for c in 0..3 {
                for (r, row) in cells.iter().enumerate() {
                    let order = (r * 3 + c) as u64;
                    page.tagged_with(&Tag::new(b"TR").keyed(1000 + r as u64, r as u64), |page| {
                        page.tagged_with(&Tag::new(b"TD").keyed(order + 1, order), |page| {
                            let jitter = [0.0, 0.8, -0.6, 1.0][r];
                            page.text(
                                b"F1",
                                10.0,
                                72.0 + c as f64 * 90.0 + jitter,
                                700.0 - r as f64 * 14.0,
                                row[c],
                            );
                        });
                    });
                }
            }
        });
    });
    let doc = open(built(
        "an unruled tagged table is found by its alignment",
        builder,
    ));
    let page = doc.page(0).expect("a page");
    let stated = page.stated_tables();
    assert_eq!(stated.len(), 1);
    assert_eq!((stated[0].rows, stated[0].columns), (4, 3));
    let inferred = page.inferred_tables(&hidden());
    let (found, grid, agreeing, total) = score(&stated[0], &inferred.tables);
    println!("unruled: found {found} grid {grid} cells {agreeing}/{total}");
    assert!(found && grid);
    assert_eq!(agreeing, total);
    assert_eq!(inferred.tables[0].evidence, TableEvidence::Aligned);
}

/// **Monospaced text is not a table.** A listing in Courier whose every word
/// is four letters long: each word starts where the one above it does, so a
/// line cut at its spaces would be a grid of aligned columns. A Courier space
/// is three fifths of an em, short of [`tinker_pdf::tables::ALIGNED_GAP_EMS`],
/// so each line is one fragment and nothing aligns.
#[test]
fn a_monospaced_listing_is_not_a_table() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F2", b"Courier");
    builder.add_page(612.0, 792.0, |page| {
        for row in 0..10 {
            let words: Vec<&str> = (0..8)
                .map(|w| ["load", "push", "jump", "test", "move", "call"][(row * 5 + w * 3) % 6])
                .collect();
            page.text(
                b"F2",
                10.0,
                72.0,
                700.0 - row as f64 * 12.0,
                &words.join(" "),
            );
        }
    });
    let doc = open(built("a monospaced listing is not a table", builder));
    let found = doc
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    assert!(found.tables.is_empty(), "{} tables", found.tables.len());
}

/// **Columns aligned with spaces in one string are columns.** Each row of a
/// table drawn as a single string, its cells padded apart with runs of
/// spaces, as a plain-text report is: the spaces are glyphs, and they are the
/// gap, not ink across it, so the rows still cut into their cells.
#[test]
fn columns_aligned_with_spaces_are_found() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F2", b"Courier");
    builder.add_page(612.0, 792.0, |page| {
        for (row, text) in [
            "Name      Weight    Price",
            "Apple     150       1.20",
            "Banana    120       0.80",
            "Cherry    5         0.10",
        ]
        .iter()
        .enumerate()
        {
            page.text(b"F2", 10.0, 72.0, 700.0 - row as f64 * 12.0, text);
        }
    });
    let doc = open(built("columns aligned with spaces are found", builder));
    let found = doc
        .page(0)
        .expect("a page")
        .inferred_tables(&TableOptions::default());
    assert_eq!(found.tables.len(), 1);
    let table = &found.tables[0];
    assert_eq!((table.rows, table.columns), (4, 3));
    let texts: Vec<String> = table
        .cells
        .iter()
        .map(|c| c.text.trim().to_string())
        .collect();
    assert_eq!(
        texts,
        [
            "Name", "Weight", "Price", "Apple", "150", "1.20", "Banana", "120", "0.80", "Cherry",
            "5", "0.10"
        ]
    );
}

/// The grid of the one table a page of `rows` has, each a list of texts in Helvetica at ten
/// points and where they start, `space` standing between their words in a `TJ` array: its
/// size, and the text of its cells row by row.
fn aligned_grid(rows: &[&[(f64, &str)]], space: &str) -> (usize, usize, Vec<String>) {
    let mut content = String::new();
    for (row, texts) in rows.iter().enumerate() {
        let y = 700.0 - row as f64 * 14.0;
        for (x, text) in *texts {
            let words = text.replace(' ', &format!(") {space} ("));
            content.push_str(&format!("BT /F1 10 Tf {x} {y} Td [({words})] TJ ET\n"));
        }
    }
    let table = only(&drawn(&content), &TableOptions::default());
    assert_eq!(table.evidence, TableEvidence::Aligned);
    let texts = table.cells.iter().map(|cell| cell.text.trim().to_owned());
    (table.rows, table.columns, texts.collect())
}

/// **A column that starts a word space from the one before is a column.** A table as wide
/// as what it holds, the way a browser prints one without borders: the widest cell of a
/// column ends two fifths of an em before the next column starts, which is no gap
/// [`tinker_pdf::tables::ALIGNED_GAP_EMS`] cuts a line at. Its page draws the spaces
/// between its words, so a gap with none in it, where the cells of other rows start, is
/// one between two cells.
#[test]
fn a_column_a_word_space_from_the_one_before_is_found() {
    let texts = |of: &[&str]| of.iter().map(|text| text.to_string()).collect::<Vec<_>>();
    // `Directory` is four ems wide in Helvetica.
    let tight: [&[(f64, &str)]; 3] = [
        &[
            (72.0, "Reading"),
            (116.0, "Where it lives"),
            (300.0, "The author"),
        ],
        &[
            (72.0, "Directory"),
            (116.0, "Central directory"),
            (300.0, "The writer"),
        ],
        &[
            (72.0, "Order"),
            (116.0, "File headers"),
            (300.0, "The writer"),
        ],
    ];
    let cells = texts(&[
        "Reading",
        "Where it lives",
        "The author",
        "Directory",
        "Central directory",
        "The writer",
        "Order",
        "File headers",
        "The writer",
    ]);
    assert_eq!(aligned_grid(&tight, "( )"), (3, 3, cells));

    // A cell drawn across where the others start, its own words apart by drawn spaces:
    // that is no place a column starts in this table, and nothing is cut there.
    let mut across = tight.to_vec();
    across.push(&[(72.0, "The sum of all three"), (300.0, "The reader")]);
    let (rows, columns, cells) = aligned_grid(&across, "( )");
    assert_eq!((rows, columns), (4, 2));
    assert_eq!(
        cells[2..4],
        texts(&["DirectoryCentral directory", "The writer"])
    );

    // The same rows with their words set apart by moving the pen: a gap without a space is
    // what this page has between any two words, and says nothing of cells.
    let (rows, columns, cells) = aligned_grid(&tight, "-278");
    assert_eq!((rows, columns), (3, 2));
    assert_eq!(
        cells[2..4],
        texts(&["DirectoryCentraldirectory", "Thewriter"])
    );
}

/// A right-to-left table of such columns, each read from its right edge.
#[test]
fn a_close_column_of_a_right_to_left_table_is_found() {
    use epub_support::typeface::Face;
    use tinker_pdf_cos::build::{Glyph, PlacedGlyph};
    let face = Face::new("Fixture Hebrew", &format!("{HEBREW} "));
    let program = face.build();
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F0", b"FixtureHebrew", &program));
    let mut content = Vec::new();
    // Each cell's text, in the order it is drawn, ends at its column's right edge; a glyph
    // is five points wide. The first column's cell in the middle row reaches to four
    // points from the second's edge.
    let rows = [
        [
            ("\u{5D0}\u{5D1}", 540.0),
            ("\u{5D2} \u{5D3}", 500.0),
            ("\u{5D4}", 400.0),
        ],
        [
            ("\u{5D1}\u{5D0}\u{5D2}\u{5D1}\u{5D0}\u{5D2}\u{5D3}", 540.0),
            ("\u{5D3} \u{5D4}\u{5D5}", 500.0),
            ("\u{5D5}", 400.0),
        ],
        [
            ("\u{5D2}\u{5D3}", 540.0),
            ("\u{5D5} \u{5D0}", 500.0),
            ("\u{5D1}", 400.0),
        ],
    ];
    for (row, cells) in rows.iter().enumerate() {
        for (text, right) in cells {
            let drawn: Vec<String> = text.chars().map(String::from).collect();
            let width = drawn.len() as f64 * 5.0;
            let glyphs: Vec<PlacedGlyph<'_>> = drawn
                .iter()
                .zip(text.chars())
                .enumerate()
                .map(|(at, (text, letter))| PlacedGlyph {
                    glyph: Glyph {
                        id: face.glyph_of(letter).expect("covered"),
                        text,
                    },
                    x: at as f64 * 5.0,
                    rise: 0.0,
                })
                .collect();
            let at = [1.0, 0.0, 0.0, 1.0, right - width, 700.0 - row as f64 * 14.0];
            assert!(builder.glyph_run(&mut content, b"F0", 10.0, at, &glyphs));
        }
    }
    builder.add_page(612.0, 792.0, |page| page.raw(&content));
    let doc = open(built(
        "a close column of a right to left table is found",
        builder,
    ));
    let table = only(&doc, &TableOptions::default());
    assert!(table.right_to_left);
    assert_eq!((table.rows, table.columns), (3, 3));
    let counts: Vec<usize> = table
        .cells
        .iter()
        .map(|cell| cell.text.trim().chars().count())
        .collect();
    assert_eq!(counts, [2, 3, 1, 7, 4, 1, 2, 3, 1]);
}

// ---- tables inside cells ------------------------------------------------------------

/// The one table of `doc`'s one page, inferred.
fn only(doc: &Document, options: &TableOptions) -> InferredTable {
    let mut found = doc.page(0).expect("a page").inferred_tables(options);
    assert_eq!(found.tables.len(), 1, "{:?}", found.tables);
    found.tables.remove(0)
}

/// Draws `grid`'s text into `page`, tagged as a `Table` of its own; `inside` is
/// another drawn so within the cell of that row and column.
fn tag_grid(page: &mut PageBuilder, grid: &Ruled, inside: Option<((usize, usize), &Ruled)>) {
    page.tagged_with(&Tag::new(b"Table"), |page| {
        for row in 0..grid.rows.len() {
            page.tagged_with(&Tag::new(b"TR"), |page| {
                for cell in grid.cells().iter().filter(|cell| cell.0 == row) {
                    let mut attributes = TableAttributes::default();
                    attributes.row_span = (cell.2 > 1).then_some(cell.2 as u32);
                    attributes.col_span = (cell.3 > 1).then_some(cell.3 as u32);
                    let mut tag = Tag::new(b"TD");
                    if !attributes.is_empty() {
                        tag = tag.table(attributes);
                    }
                    page.tagged_with(&tag, |page| {
                        let (x, y) = grid.place(cell);
                        page.text(b"F1", 10.0, x, y, &cell.4);
                        if let Some((_, inner)) = inside.filter(|(at, _)| *at == (cell.0, cell.1)) {
                            tag_grid(page, inner, None);
                        }
                    });
                }
            });
        }
    });
}

/// **A table in a cell is read as that cell's, as its tagged twin states it.**
/// Three rows of three tall cells, two merged in the second, and in the merged
/// one a line of its own over a grid of two by two: the page has one table,
/// whose grid is the one it is without the inner grid, and the inner grid is
/// the merged cell's, both equal to the `Table` elements the twin states, one
/// in a cell of the other. A grid that crosses a border of its cell instead is
/// in no one cell, and is named and not read.
#[test]
fn a_nested_table_recovers_as_its_tagged_twin() {
    let outer = Ruled {
        height: 80.0,
        rows: vec![
            row(&["Shirt", "Cotton", "12.00"]),
            row(&["Trousers", "Sizes", "<"]),
            row(&["Socks", "Wool", "4.50"]),
        ],
        ..Ruled::new(600.0, &[])
    };
    let inner = Ruled {
        xs: vec![240.0, 330.0, 450.0],
        rows: vec![row(&["Small", "36"]), row(&["Large", "44"])],
        ..Ruled::new(495.0, &[])
    };
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        page.raw(outer.ink().as_bytes());
        page.raw(inner.ink().as_bytes());
        tag_grid(page, &outer, Some(((1, 1), &inner)));
    });
    let twin = open(built("a table in a cell, tagged", builder));
    let stated = twin.page(0).expect("a page").stated_tables();
    let [around, within] = stated.as_slice() else {
        panic!("two elements, two tables: {stated:?}");
    };
    assert_eq!(stated_slots(within), (2, 2, inner.cells()));

    let both = Leaf {
        lines: Vec::new(),
        grids: vec![outer.clone(), inner.clone()],
    };
    let plain = laid("a table in a cell", &[both], false);
    for (doc, options) in [(&plain, TableOptions::default()), (&twin, hidden())] {
        let table = only(doc, &options);
        assert_eq!(table.warnings, []);
        assert_eq!(inferred_slots(&table), stated_slots(around));
        let holders: Vec<usize> = table.cells.iter().map(|cell| cell.tables.len()).collect();
        assert_eq!(holders, [0, 0, 0, 0, 1, 0, 0, 0]);
        let cell = &table.cells[4];
        let NestedTable {
            chars,
            table: child,
        } = &cell.tables[0];
        assert_eq!(inferred_slots(child), stated_slots(within));
        assert_eq!(
            (child.warnings.len(), child.header),
            (0, HeaderEvidence::FirstRow)
        );

        // The cell's text is its own line and the table's, its characters the
        // table's in the table's order, and each once in the page's.
        assert_eq!(cell.text, "SizesSmall36Large44");
        assert_eq!(cell.plain_text(), "Sizes\nSmall 36\nLarge 44");
        assert_eq!(*chars, 5..cell.chars.len());
        let theirs: String = child.cells.iter().map(|cell| cell.text.as_str()).collect();
        let held: String = cell.chars[chars.clone()]
            .iter()
            .map(|c| c.text.as_str())
            .collect();
        assert_eq!(held, theirs);
        let from = table.cells[..4]
            .iter()
            .map(|cell| cell.chars.len())
            .sum::<usize>();
        assert_eq!(
            table.permutation[from + chars.start..from + chars.end],
            child.permutation
        );
        let page = doc.page(0).expect("a page");
        let drawn = page
            .text()
            .blocks()
            .iter()
            .flat_map(|b| &b.lines)
            .map(|l| l.chars.len())
            .sum();
        assert_eq!(held_once(std::slice::from_ref(&table)), drawn);

        // Written out, the child is lines of its cell.
        assert_eq!(
            table.serialize(tinker_pdf::TableFormat::Markdown),
            concat!(
                "| Shirt | Cotton | 12.00 |\n| --- | --- | --- |\n",
                "| Trousers | Sizes<br>Small 36<br>Large 44 |  |\n| Socks | Wool | 4.50 |\n"
            )
        );
    }

    // The table around it is what it is alone.
    let bare = Leaf {
        lines: Vec::new(),
        grids: vec![outer.clone()],
    };
    let table = only(
        &laid("the table around", &[bare], false),
        &TableOptions::default(),
    );
    assert_eq!(inferred_slots(&table), (3, 3, outer.cells()));

    // The line between two cells is drawn for the top of its row alone, and
    // the inner grid stands across where it would go on.
    let ink = concat!(
        "0.5 w 72 600 m 472 600 l S 72 480 m 472 480 l S\n",
        "72 480 m 72 600 l S 472 480 m 472 600 l S 272 530 m 272 600 l S\n",
        "0.5 w 200 520 m 340 520 l S 200 490 m 340 490 l S\n",
        "200 490 m 200 520 l S 250 490 m 250 520 l S 340 490 m 340 520 l S\n",
        "BT /F1 10 Tf 80 586 Td (a) Tj ET BT /F1 10 Tf 280 586 Td (b) Tj ET\n",
        "BT /F1 10 Tf 210 500 Td (c) Tj ET BT /F1 10 Tf 300 500 Td (d) Tj ET\n",
    );
    let table = only(&drawn(ink), &TableOptions::default());
    assert_eq!(table.warnings, [TableWarning::NestedLattice]);
    let texts: Vec<&str> = table.cells.iter().map(|cell| cell.text.as_str()).collect();
    assert_eq!(texts, ["ac", "bd"]);
    assert!(table.cells.iter().all(|cell| cell.tables.is_empty()));
}

/// **A nested table's text stands where the table does in its cell**: after
/// the lines above it and what stands before it on its own lines, and before
/// the rest, though one line of the page runs through all of it; two in one
/// cell each in its place; and from the right in a table read from the right,
/// whose direction is its own text's.
#[test]
fn a_nested_tables_text_stands_where_the_table_does() {
    let outer = |rows: &[&[&str]]| Ruled {
        xs: vec![72.0, 392.0, 472.0],
        height: 120.0,
        rows: rows.iter().map(|cells| row(cells)).collect(),
        ..Ruled::new(600.0, &[])
    };
    let grid = |x: f64, top: f64, cells: [&str; 4]| Ruled {
        xs: vec![x, x + 40.0, x + 80.0],
        rows: vec![row(&cells[..2]), row(&cells[2..])],
        ..Ruled::new(top, &[])
    };
    // On the inner grid's first line, "left", "a", "b" and "right" share a
    // baseline.
    let leaf = Leaf {
        lines: vec![
            (290.0, 556.0, "right"),
            (80.0, 495.0, "under"),
            (80.0, 556.0, "left"),
        ],
        grids: vec![
            outer(&[&["above", "beside"]]),
            grid(180.0, 570.0, ["a", "b", "c", "d"]),
        ],
    };
    let table = only(
        &laid("text round a table", &[leaf], false),
        &TableOptions::default(),
    );
    let cell = &table.cells[0];
    assert_eq!(cell.text, "aboveleftabcdrightunder");
    assert_eq!(cell.tables[0].chars, 9..13);
    assert_eq!(cell.plain_text(), "above\nleft\na b\nc d\nright\nunder");
    assert_eq!(table.cells[1].text, "beside");

    // Two side by side, and one under them.
    let leaf = Leaf {
        lines: vec![(185.0, 556.0, "then"), (80.0, 514.0, "last")],
        grids: vec![
            Ruled {
                height: 140.0,
                ..outer(&[&["first", "beside"]])
            },
            grid(230.0, 570.0, ["e", "f", "g", "h"]),
            grid(90.0, 570.0, ["a", "b", "c", "d"]),
            grid(120.0, 510.0, ["i", "j", "k", "l"]),
        ],
    };
    let table = only(
        &laid("three tables in a cell", &[leaf], false),
        &TableOptions::default(),
    );
    let cell = &table.cells[0];
    assert_eq!(cell.text, "firstabcdthenefghlastijkl");
    let places: Vec<_> = cell
        .tables
        .iter()
        .map(|nested| nested.chars.clone())
        .collect();
    assert_eq!(places, [5..9, 13..17, 21..25]);

    // A letter in each: `left` stands before the inner grid from the left, and
    // is read after it from the right.
    let letters: Vec<char> = HEBREW.chars().collect();
    let ink = outer(&[&["", ""]]).ink() + &grid(180.0, 570.0, [""; 4]).ink();
    let places = [
        (80.0, 556.0),
        (190.0, 556.0),
        (230.0, 556.0),
        (190.0, 536.0),
        (290.0, 556.0),
        (400.0, 586.0),
    ];
    let drawn: Vec<_> = letters
        .iter()
        .zip(places)
        .map(|(c, (x, y))| (*c, x, y))
        .collect();
    let doc = hebrew("a right to left table in a cell", &ink, &drawn);
    let table = only(&doc, &TableOptions::default());
    let read = |text: &str| -> Vec<usize> {
        let place = |c: char| letters.iter().position(|letter| *letter == c);
        text.chars().step_by(2).filter_map(place).collect()
    };
    assert!(table.right_to_left);
    let texts: Vec<Vec<usize>> = table.cells.iter().map(|cell| read(&cell.text)).collect();
    assert_eq!(texts, [vec![5], vec![4, 2, 1, 3, 0]]);
    assert_eq!(table.cells[1].tables[0].chars, 2..8);
    let child = &table.cells[1].tables[0].table;
    assert!(child.right_to_left);
    // Written out, the outer says so and the inner has it from there.
    let written = table.serialize(tinker_pdf::TableFormat::Html);
    assert_eq!(written.matches("<table ").count(), 2);
    assert_eq!(written.matches(" dir=").count(), 1);
    assert!(written.contains(" dir=\"rtl\">\n<tr>"), "{written}");
    let written = table.serialize(tinker_pdf::TableFormat::Json);
    assert_eq!(written.matches("\"rtl\":true").count(), 2);
    let texts: Vec<Vec<usize>> = child.cells.iter().map(|cell| read(&cell.text)).collect();
    assert_eq!(texts, [vec![2], vec![1], vec![], vec![3]]);
}

/// `count` lattices one inside another, each a row of two cells: the next in
/// the first, and a letter in the second where `text` says so, the innermost's
/// two holding a letter each.
fn inside_one_another(count: usize, text: bool) -> String {
    let mut out = String::from("0.5 w\n");
    for at in 0..count {
        let step = at as f64 * 10.0;
        let (x0, line, x1) = (20.0 + step, 560.0 - 5.0 * step, 600.0 - 5.0 * step);
        let (y0, y1) = (300.0 + step, 780.0 - step);
        out.push_str(&format!("{x0} {y0} {} {} re S\n", x1 - x0, y1 - y0));
        out.push_str(&format!("{line} {y0} m {line} {y1} l S\n"));
        if at + 1 == count {
            out.push_str(&format!("BT /F1 10 Tf {} 500 Td (l) Tj ET\n", x0 + 10.0));
        }
        if text || at + 1 == count {
            out.push_str(&format!("BT /F1 10 Tf {} 500 Td (r) Tj ET\n", line + 10.0));
        }
    }
    out
}

/// **Tables are read one inside another to [`MAX_TABLE_DEPTH`]**, and one more
/// is named by the table around it, or by the page where no table is; every
/// character is held once whichever it is.
#[test]
fn tables_inside_one_another_are_read_to_the_cap() {
    for past in [0, 1] {
        let doc = drawn(&inside_one_another(MAX_TABLE_DEPTH + past, true));
        let table = only(&doc, &TableOptions::default());
        assert_eq!(
            held_once(std::slice::from_ref(&table)),
            MAX_TABLE_DEPTH + past + 1
        );
        let mut depth = 1;
        let mut table = &table;
        while let [nested] = table.cells[0].tables.as_slice() {
            assert_eq!(table.warnings, []);
            assert_eq!(table.cells[1].text, "r");
            table = &nested.table;
            depth += 1;
        }
        assert_eq!(depth, MAX_TABLE_DEPTH);
        let texts: Vec<&str> = table.cells.iter().map(|cell| cell.text.as_str()).collect();
        if past == 0 {
            assert_eq!(table.warnings, []);
            assert_eq!(texts, ["l", "r"]);
        } else {
            // The ninth's letters are the eighth's first cell's.
            assert_eq!(table.warnings, [TableWarning::NestedLattice]);
            assert_eq!(texts, ["lr", "r"]);
        }
    }
    let page = |count: usize| {
        let doc = drawn(&inside_one_another(count, false));
        let found = doc
            .page(0)
            .expect("a page")
            .inferred_tables(&TableOptions::default());
        (found.tables.len(), found.warnings)
    };
    assert_eq!(page(MAX_TABLE_DEPTH), (1, vec![]));
    assert_eq!(
        page(MAX_TABLE_DEPTH + 1),
        (0, vec![TableWarning::NestedLattice])
    );
}

/// **A frame that is no table hides none inside it.** A form's frame of two
/// boxes, one empty and a table in the other, is a lattice with text in one
/// cell: the table inside is the page's own.
#[test]
fn a_frame_that_is_no_table_hides_none_inside_it() {
    let inner = Ruled::new(560.0, &[HEADER, GOODS[0], GOODS[1]]);
    let mut leaf = Leaf {
        lines: Vec::new(),
        grids: vec![inner.clone()],
    };
    let alone = laid("a table in no frame", std::slice::from_ref(&leaf), false);
    let alone = only(&alone, &TableOptions::default());
    leaf.grids.push(Ruled {
        xs: vec![50.0, 500.0, 560.0],
        height: 160.0,
        rows: vec![row(&["", ""])],
        ..Ruled::new(600.0, &[])
    });
    let framed = laid("a table in a frame", &[leaf], false);
    let framed = only(&framed, &TableOptions::default());
    assert_eq!(inferred_slots(&framed), (3, 3, inner.cells()));
    assert_eq!(inferred_slots(&framed), inferred_slots(&alone));
    assert_eq!(framed.bounds.bounds(), alone.bounds.bounds());
    assert_eq!(framed.warnings, []);
}

/// **What shades a table inside a cell says nothing of the row around it**: a
/// grid whose first row is shaded, over a row whose cell holds a table with a
/// shaded row under the cell's middle, has a shaded header still.
#[test]
fn a_nested_tables_shading_is_its_own() {
    let outer = Ruled {
        xs: vec![72.0, 272.0, 472.0],
        height: 100.0,
        rows: vec![row(&["Item", "Sizes"]), row(&["Shirt", ""])],
        shaded: vec![0],
        ..Ruled::new(600.0, &[])
    };
    // The inner grid's one shaded row lies across the middle of its cell, at
    // 450.
    let inner = Ruled {
        xs: vec![290.0, 350.0, 450.0],
        rows: vec![row(&["Small", "36"]), row(&["Large", "44"])],
        shaded: vec![0],
        ..Ruled::new(460.0, &[])
    };
    let leaf = Leaf {
        lines: Vec::new(),
        grids: vec![outer, inner],
    };
    let table = only(
        &laid("two shaded tables", &[leaf], false),
        &TableOptions::default(),
    );
    assert_eq!(table.header, HeaderEvidence::FillBeneath);
    let child = &table.cells[3].tables[0].table;
    assert_eq!(child.header, HeaderEvidence::FillBeneath);
}

// ---- tables across pages ----------------------------------------------------------

/// A page to lay out: its lines of text, each where it stands and at ten
/// points, and its ruled grids.
#[derive(Clone, Default)]
struct Leaf {
    lines: Vec<(f64, f64, &'static str)>,
    grids: Vec<Ruled>,
}

/// A grid ruled a cell at a time.
#[derive(Clone)]
struct Ruled {
    /// Where its column lines stand, and its top, and how tall its rows are.
    xs: Vec<f64>,
    top: f64,
    height: f64,
    /// Each row's cells: `<` is covered by the cell to its left, and `^` by
    /// the one above it.
    rows: Vec<Vec<String>>,
    /// The rows a grey fill lies under.
    shaded: Vec<usize>,
    /// How heavy a rule lies under the first row, where one does.
    ruled_off: Option<f64>,
}

/// Where a cell of a [`Ruled`] grid starts, how far it spans, and its text.
type Slot = (usize, usize, usize, usize, String);

/// A row of a [`Ruled`] grid.
fn row(cells: &[&str]) -> Vec<String> {
    cells.iter().map(ToString::to_string).collect()
}

impl Ruled {
    fn new(top: f64, rows: &[[&str; 3]]) -> Ruled {
        Ruled {
            xs: vec![72.0, 222.0, 322.0, 472.0],
            top,
            height: 20.0,
            rows: rows.iter().map(|cells| row(cells)).collect(),
            shaded: Vec::new(),
            ruled_off: None,
        }
    }

    fn cells(&self) -> Vec<Slot> {
        let marked = |row: usize, column: usize, mark: &str| {
            let cell = self.rows.get(row).and_then(|row| row.get(column));
            cell.is_some_and(|cell| cell == mark)
        };
        let mut out = Vec::new();
        for (row, cells) in self.rows.iter().enumerate() {
            for (column, text) in cells.iter().enumerate() {
                if matches!(text.as_str(), "<" | "^") {
                    continue;
                }
                let wide = (column + 1..).take_while(|c| marked(row, *c, "<"));
                let tall = (row + 1..).take_while(|r| marked(*r, column, "^"));
                out.push((
                    row,
                    column,
                    tall.count() + 1,
                    wide.count() + 1,
                    text.clone(),
                ));
            }
        }
        out
    }

    /// The content that rules it, and shades it.
    fn ink(&self) -> String {
        let mut out = String::from("0.85 g\n");
        let y = |row: usize| self.top - row as f64 * self.height;
        let (left, right) = (self.xs[0], self.xs[self.xs.len() - 1]);
        for row in &self.shaded {
            out.push_str(&format!(
                "{left} {} {} {} re f\n",
                y(row + 1),
                right - left,
                self.height
            ));
        }
        out.push_str("0 g 0.5 w\n");
        for (row, column, tall, wide, _) in self.cells() {
            let (x0, x1) = (self.xs[column], self.xs[column + wide]);
            let (y0, y1) = (y(row + tall), y(row));
            out.push_str(&format!("{x0} {y0} {} {} re S\n", x1 - x0, y1 - y0));
        }
        if let Some(weight) = self.ruled_off {
            out.push_str(&format!(
                "{weight} w {left} {} m {right} {} l S\n",
                y(1),
                y(1)
            ));
        }
        out
    }

    /// Where a cell's text stands.
    fn place(&self, cell: &Slot) -> (f64, f64) {
        (
            self.xs[cell.1] + 4.0,
            self.top - cell.0 as f64 * self.height - 14.0,
        )
    }
}

/// The document `leaves` are the pages of. With `twin` the grids are one
/// tagged `Table`, whose elements run on from page to page, and the first row
/// of each part after the first is an artifact where it repeats the header.
fn laid(label: &str, leaves: &[Leaf], twin: bool) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    let mut before = 0usize;
    let header = leaves
        .first()
        .and_then(|leaf| leaf.grids.first())
        .map(|grid| grid.rows[0].clone());
    for (page_at, leaf) in leaves.iter().enumerate() {
        builder.add_page(612.0, 792.0, |page| {
            for grid in &leaf.grids {
                page.raw(grid.ink().as_bytes());
            }
            for (x, y, text) in &leaf.lines {
                page.text(b"F1", 10.0, *x, *y, text);
            }
            for grid in &leaf.grids {
                let repeats =
                    usize::from(twin && page_at > 0 && grid.rows.first() == header.as_ref());
                for cell in grid.cells() {
                    let (x, y) = grid.place(&cell);
                    let (row, column, tall, wide, text) = cell;
                    if !twin {
                        page.text(b"F1", 10.0, x, y, &text);
                    } else if row < repeats {
                        let drawn =
                            format!("/Artifact BMC BT /F1 10 Tf {x} {y} Td ({text}) Tj ET EMC\n");
                        page.raw(drawn.as_bytes());
                    } else {
                        let row = (before + row - repeats) as u64;
                        let mut attributes = TableAttributes::default();
                        attributes.row_span = (tall > 1).then_some(tall as u32);
                        attributes.col_span = (wide > 1).then_some(wide as u32);
                        let place = 1_000 + row * 10 + column as u64;
                        let mut tag = Tag::new(b"TD").keyed(place, column as u64);
                        if !attributes.is_empty() {
                            tag = tag.table(attributes);
                        }
                        page.tagged_with(&Tag::new(b"Table").keyed(1, 1), |page| {
                            page.tagged_with(&Tag::new(b"TR").keyed(10 + row, row), |page| {
                                page.tagged_with(&tag, |page| {
                                    page.text(b"F1", 10.0, x, y, &text);
                                });
                            });
                        });
                    }
                }
                before += grid.rows.len() - repeats;
            }
        });
    }
    open(built(label, builder))
}

/// A table's grid as a fixture has it, whoever read it.
fn slots(grid: &TableGrid) -> (usize, usize, Vec<Slot>) {
    match grid {
        TableGrid::Stated(table) => stated_slots(table),
        TableGrid::Inferred(table) => inferred_slots(table),
    }
}

fn stated_slots(table: &StatedTable) -> (usize, usize, Vec<Slot>) {
    let cells = table.cells.iter();
    let cells = cells.map(|c| (c.row, c.column, c.row_span, c.col_span, c.plain_text()));
    (table.rows, table.columns, cells.collect())
}

fn inferred_slots(table: &InferredTable) -> (usize, usize, Vec<Slot>) {
    let cells = table.cells.iter();
    let cells = cells.map(|c| (c.row, c.column, c.row_span, c.col_span, c.plain_text()));
    (table.rows, table.columns, cells.collect())
}

/// The inferred grid of a document's table.
fn inferred_grid(table: &DocumentTable) -> &InferredTable {
    match &table.grid {
        TableGrid::Inferred(grid) => grid,
        TableGrid::Stated(_) => panic!("a stated table"),
    }
}

/// The document's tables, page by page, each table by its first page.
fn across(doc: &Document, options: &TableOptions) -> Vec<(u32, DocumentTable)> {
    let pages: Vec<TablePage> = doc.tables(0..doc.page_count(), options).collect();
    let indices: Vec<u32> = pages.iter().map(|page| page.index).collect();
    assert_eq!(
        indices,
        (0..doc.page_count()).collect::<Vec<_>>(),
        "each page once, in order"
    );
    let tables = |page: TablePage| {
        page.tables
            .into_iter()
            .map(move |table| (page.index, table))
    };
    pages.into_iter().flat_map(tables).collect()
}

/// Fills a page with prose from `top` down to eighty points from its foot.
fn fill(leaf: &mut Leaf, top: f64) {
    let lines = (0..).map(|line| top - f64::from(line) * 14.0);
    let prose = lines.take_while(|y| *y >= 80.0);
    leaf.lines
        .extend(prose.map(|y| (72.0, y, "What is said of the goods, line after line.")));
}

/// How many pages each table of `leaves` lies on.
fn lengths(label: &str, leaves: &[Leaf]) -> Vec<usize> {
    let doc = laid(label, leaves, false);
    let tables = across(&doc, &TableOptions::default());
    tables.iter().map(|(_, table)| table.parts.len()).collect()
}

const HEADER: [&str; 3] = ["Item", "Weight", "Price"];

/// The rows of the table the fixtures cut, two of its cells spanning.
const GOODS: [[&str; 3]; 14] = [
    ["Apple", "150", "1.20"],
    ["Apricot", "35", "0.40"],
    ["Banana", "120", "0.80"],
    ["Cherry", "5", "0.10"],
    ["^", "6", "0.12"],
    ["Currant", "1", "0.02"],
    ["Date", "8", "0.15"],
    ["Fig", "50", "0.60"],
    ["Grape", "4", "0.05"],
    ["Lemon and lime", "<", "0.90"],
    ["Mango", "200", "1.75"],
    ["Orange", "130", "0.70"],
    ["Peach", "150", "1.10"],
    ["Quince", "90", "1.30"],
];

/// The goods over two pages: a header and nine rows under a paragraph, the
/// last rule eighty points from the foot of the page, and the five left at the
/// head of the next, under the header again where `repeated` says so.
fn cut(repeated: bool) -> [Leaf; 2] {
    let mut first = vec![HEADER];
    first.extend(GOODS.iter().take(9));
    let mut second = Vec::new();
    if repeated {
        second.push(HEADER);
    }
    second.extend(GOODS.iter().skip(9));
    [
        Leaf {
            lines: vec![
                (
                    72.0,
                    700.0,
                    "The goods of the season, with what each weighs and costs.",
                ),
                (72.0, 300.0, "Table 3. Goods by weight"),
            ],
            grids: vec![Ruled::new(280.0, &first)],
        },
        Leaf {
            lines: vec![(72.0, 400.0, "Prices are for one of each.")],
            grids: vec![Ruled::new(720.0, &second)],
        },
    ]
}

/// **A table a page break cut is one, as its tagged twin states it.** Fourteen
/// rows under a header, nine on the first page and five on the next, with a
/// span on each: read from the ruling, the two parts are one grid of fifteen
/// rows equal to the `Table` element the twin carries over both pages, and to
/// what is inferred over the twin with its tree hidden. Where the header is
/// repeated on the second page it is left out of the grid and kept in the
/// part.
#[test]
fn a_two_page_table_joins_as_its_tagged_twin() {
    for repeated in [false, true] {
        let leaves = cut(repeated);
        let twin = laid("a table over two pages, tagged", &leaves, true);
        let stated = across(&twin, &TableOptions::default());
        assert_eq!(stated.len(), 1, "one element, one table");
        let (begins, stated) = &stated[0];
        assert_eq!((*begins, stated.index), (0, 0));
        assert!(matches!(stated.grid, TableGrid::Stated(_)));
        let whole = slots(&stated.grid);
        let mut rows = vec![HEADER];
        rows.extend(GOODS);
        assert_eq!(whole, (15, 3, Ruled::new(0.0, &rows).cells()));
        let parts = |table: &DocumentTable| -> Vec<(u32, std::ops::Range<usize>, usize)> {
            let parts = table.parts.iter();
            parts
                .map(|part| (part.page, part.rows.clone(), part.repeated.len()))
                .collect()
        };
        assert_eq!(parts(stated), [(0, 0..10, 0), (1, 10..15, 0)]);
        assert_eq!(stated.pages(), 0..2);

        let plain = laid("a table over two pages", &leaves, false);
        for (doc, options) in [(&plain, TableOptions::default()), (&twin, hidden())] {
            let tables = across(doc, &options);
            assert_eq!(tables.len(), 1, "repeated {repeated}");
            let (begins, table) = &tables[0];
            assert_eq!((*begins, table.index), (0, 0));
            assert_eq!(slots(&table.grid), whole, "repeated {repeated}");
            let dropped = if repeated { 3 } else { 0 };
            assert_eq!(parts(table), [(0, 0..10, 0), (1, 10..15, dropped)]);
            let grid = inferred_grid(table);
            assert_eq!(grid.warnings, [], "it ends on the second page");

            // Each part is the table its own page has, and the permutation its
            // positions there, the repeated cells' aside.
            let alone = |index: u32| doc.page(index).expect("a page").inferred_tables(&options);
            let (first, second) = (&alone(0).tables[0], &alone(1).tables[0]);
            assert!(first.warnings.contains(&TableWarning::MayContinue));
            assert!(!second.warnings.contains(&TableWarning::MayContinue));
            assert_eq!(grid.bounds.bounds(), first.bounds.bounds());
            let bounds: Vec<_> = table
                .parts
                .iter()
                .map(|part| part.bounds.map(|b| b.bounds()))
                .collect();
            assert_eq!(
                bounds,
                [Some(first.bounds.bounds()), Some(second.bounds.bounds())]
            );
            let left_out: usize = table.parts[1]
                .repeated
                .iter()
                .map(|cell| cell.chars.len())
                .sum();
            let texts: Vec<&str> = table.parts[1]
                .repeated
                .iter()
                .map(|cell| cell.text.as_str())
                .collect();
            assert_eq!(
                texts,
                if repeated {
                    HEADER.to_vec()
                } else {
                    Vec::new()
                }
            );
            let mut permutation = first.permutation.clone();
            permutation.extend(&second.permutation[left_out..]);
            assert_eq!(grid.permutation, permutation);
            let chars: usize = grid.cells.iter().map(|cell| cell.chars.len()).sum();
            assert_eq!(chars, grid.permutation.len());
        }
    }
}

/// **Two tables on consecutive pages are two.** The goods' table and another
/// at the head of the next page: with a heading or a caption between them,
/// other columns, a header of its own the ink sets apart, room left for its
/// first row under the first, or text under the first; and a page a thing,
/// each with the same header under a title of its own, set where the last
/// page's was.
#[test]
fn unrelated_tables_on_consecutive_pages_stay_apart() {
    let joined = [cut(false), cut(true)];
    for leaves in &joined {
        assert_eq!(lengths("two parts of a table", leaves), [2]);
    }
    type Change = fn(&mut [Leaf; 2]);
    let changes: [(&str, bool, Change); 13] = [
        ("a heading over the second", false, |leaves| {
            leaves[1].grids[0].top = 660.0;
            leaves[1].lines.push((72.0, 672.0, "Other goods"));
        }),
        (
            "a caption over the second, in the head band",
            true,
            |leaves| {
                leaves[1]
                    .lines
                    .push((72.0, 726.0, "Table 4. Goods by price"));
            },
        ),
        ("a column of another width", false, |leaves| {
            leaves[1].grids[0].xs = vec![72.0, 192.0, 322.0, 472.0];
        }),
        ("one column fewer", false, |leaves| {
            let grid = &mut leaves[1].grids[0];
            grid.xs = vec![72.0, 222.0, 472.0];
            grid.rows = vec![row(&["Pear", "110"]), row(&["Plum", "40"])];
        }),
        ("a shaded header of its own", false, |leaves| {
            let grid = &mut leaves[1].grids[0];
            grid.rows[0] = row(&["Buyer", "Bought", "Paid"]);
            grid.shaded = vec![0];
        }),
        ("a header of its own over a heavy rule", false, |leaves| {
            let grid = &mut leaves[1].grids[0];
            grid.rows[0] = row(&["Buyer", "Bought", "Paid"]);
            grid.ruled_off = Some(1.5);
        }),
        // The second page's text runs to its foot, four rows under where the
        // first page's table ends.
        ("room for the row under the first", false, |leaves| {
            leaves[0].grids[0].top = 360.0;
            fill(&mut leaves[1], 380.0);
        }),
        (
            "a line under the first, and no header repeated",
            false,
            |leaves| {
                leaves[0].grids[0].top = 344.0;
                leaves[0].lines.push((72.0, 132.0, "Total: 854 grams"));
            },
        ),
        ("a paragraph under the first", true, |leaves| {
            leaves[0].grids[0].top = 360.0;
            leaves[0]
                .lines
                .push((72.0, 130.0, "That is the whole of them."));
        }),
        ("the header and nothing else", true, |leaves| {
            leaves[1].grids[0].rows.truncate(1);
        }),
        ("another title in the same place", true, |leaves| {
            leaves[0].lines.push((72.0, 760.0, "Goods sold by Ada"));
            leaves[1].lines.push((72.0, 760.0, "Goods sold by Grace"));
        }),
        ("the same table again", true, |leaves| {
            leaves[1].grids[0].rows = leaves[0].grids[0].rows.clone();
        }),
        ("a table between them", false, |leaves| {
            let over = Ruled {
                xs: vec![72.0, 272.0, 472.0],
                rows: vec![row(&["Season", "Autumn"])],
                ..Ruled::new(740.0, &[])
            };
            leaves[1].grids[0].top = 700.0;
            leaves[1].grids.insert(0, over);
        }),
    ];
    for (label, repeated, change) in changes {
        let mut leaves = cut(repeated);
        change(&mut leaves);
        let parts = lengths(label, &leaves);
        assert!(
            parts.len() > 1 && parts.iter().all(|parts| *parts == 1),
            "{label}: {parts:?}"
        );
    }
}

/// **What is not the tables' is looked through.** Between the two parts stand
/// a running head and a page number that grows a digit, a head the first page
/// has none of, a caption continued, a header block ruled as a table of its
/// own, or a footnote; the second part stands further right, as on the other
/// page of a book; its first row is shaded as a stripe is; or the first page
/// ends well above its foot because the row that did not fit is tall.
#[test]
fn what_stands_between_two_parts_is_looked_through() {
    type Change = fn(&mut [Leaf; 2]);
    let changes: [(&str, bool, Change); 10] = [
        ("a running head and a page number", false, |leaves| {
            for (leaf, number) in leaves.iter_mut().zip(["Page 9", "Page 10"]) {
                leaf.lines.push((72.0, 756.0, "Goods of the season"));
                leaf.lines.push((290.0, 40.0, number));
            }
        }),
        ("a page number on the second page alone", false, |leaves| {
            leaves[1].lines.push((300.0, 40.0, "2"));
        }),
        ("a head the first page has none of", false, |leaves| {
            leaves[1].lines.push((400.0, 756.0, "Goods of the season"));
        }),
        ("a caption continued", true, |leaves| {
            leaves[0].lines[1].2 = "Table 3";
            leaves[1].lines.push((72.0, 726.0, "Table 3 (continued)"));
        }),
        // As LaTeX's `longtable` is most often set, over a tall foot margin.
        (
            "a note under the first and the label over the second",
            true,
            |leaves| {
                leaves[0].grids[0].top = 344.0;
                leaves[0].lines[1].1 = 350.0;
                leaves[0]
                    .lines
                    .push((380.0, 132.0, "Continued on next page"));
                leaves[1]
                    .lines
                    .push((72.0, 726.0, "Table 3 -- continued from previous page"));
            },
        ),
        ("a header block of two cells", false, |leaves| {
            for (leaf, number) in leaves.iter_mut().zip(["Sheet 1 of 2", "Sheet 2 of 2"]) {
                let block = Ruled {
                    xs: vec![72.0, 272.0, 472.0],
                    rows: vec![row(&["Form 27", number])],
                    ..Ruled::new(770.0, &[])
                };
                leaf.grids.insert(0, block);
            }
        }),
        ("a footnote under the first", false, |leaves| {
            leaves[0].grids[0].top = 300.0;
            leaves[0].lines[1].1 = 320.0;
            leaves[0]
                .lines
                .push((72.0, 84.0, "* Weights are in grams."));
        }),
        ("the second further right", false, |leaves| {
            for x in &mut leaves[1].grids[0].xs {
                *x += 36.0;
            }
        }),
        ("rows striped", false, |leaves| {
            leaves[0].grids[0].shaded = vec![2, 4, 6, 8];
            leaves[1].grids[0].shaded = vec![0, 2, 4];
        }),
        ("a tall row that did not fit", false, |leaves| {
            leaves[0].grids[0].top = 360.0;
            leaves[1].grids[0].height = 100.0;
            leaves[1].lines.clear();
            fill(&mut leaves[1], 200.0);
        }),
    ];
    for (label, repeated, change) in changes {
        let mut leaves = cut(repeated);
        change(&mut leaves);
        let doc = laid(label, &leaves, false);
        let tables = across(&doc, &TableOptions::default());
        let joined: Vec<_> = tables
            .iter()
            .filter(|(_, table)| table.parts.len() == 2)
            .collect();
        let [(0, table)] = joined.as_slice() else {
            panic!(
                "{label}: {:?}",
                tables
                    .iter()
                    .map(|(at, t)| (at, t.parts.len()))
                    .collect::<Vec<_>>()
            );
        };
        assert_eq!(slots(&table.grid).0, 15, "{label}");
    }
}

/// **A table runs over as many pages as it needs**, two of them side by side
/// each to its own next part: a page is handed out once the tables that begin
/// on it have ended, and the parts of a run of the pages are joined in it
/// alone, a table that goes on past its end saying so.
#[test]
fn a_table_runs_over_as_many_pages_as_it_needs() {
    let name = |table: usize, row: usize| format!("{} {}", ["Ash", "Oak"][table], row + 1);
    // `rows` rows from the `from`th of each table, the last ending at `end`.
    let page = |rows: usize, from: usize, end: f64| -> Leaf {
        let grid = |left: f64, table: usize| Ruled {
            xs: vec![left, left + 100.0, left + 200.0],
            top: end + rows as f64 * 20.0,
            rows: (from..from + rows)
                .map(|at| row(&[&name(table, at), "wood"]))
                .collect(),
            ..Ruled::new(0.0, &[])
        };
        Leaf {
            lines: Vec::new(),
            grids: vec![grid(72.0, 0), grid(320.0, 1)],
        }
    };
    let mut leaves = vec![
        page(4, 0, 80.0),
        page(32, 4, 80.0),
        page(32, 36, 80.0),
        page(5, 68, 620.0),
    ];
    leaves.push(Leaf {
        lines: vec![(72.0, 700.0, "The end.")],
        grids: Vec::new(),
    });
    let doc = laid("two tables over four pages", &leaves, false);
    let options = TableOptions::default();
    let tables = across(&doc, &options);
    assert_eq!(tables.len(), 2);
    for (at, (begins, table)) in tables.iter().enumerate() {
        assert_eq!((*begins, table.index, table.pages()), (0, at, 0..4));
        let rows: Vec<_> = table.parts.iter().map(|part| part.rows.clone()).collect();
        assert_eq!(rows, [0..4, 4..36, 36..68, 68..73]);
        let (rows, columns, cells) = slots(&table.grid);
        assert_eq!((rows, columns), (73, 2));
        let names = cells.iter().filter(|cell| cell.1 == 0);
        let names: Vec<&str> = names.map(|cell| cell.4.as_str()).collect();
        assert_eq!(names, (0..73).map(|row| name(at, row)).collect::<Vec<_>>());
        assert_eq!(inferred_grid(table).warnings, []);
    }

    // The middle two pages alone, a run past the end of the document, and one
    // of no page.
    let middle: Vec<TablePage> = doc.tables(1..3, &options).collect();
    assert_eq!(
        middle.iter().map(|page| page.index).collect::<Vec<_>>(),
        [1, 2]
    );
    assert_eq!(middle[0].tables.len(), 2);
    assert!(middle[1].tables.is_empty());
    for table in &middle[0].tables {
        assert_eq!(table.pages(), 1..3);
        assert_eq!(inferred_grid(table).warnings, [TableWarning::MayContinue]);
    }
    let last: Vec<u32> = doc
        .tables(3..u32::MAX, &options)
        .map(|page| page.index)
        .collect();
    assert_eq!(last, [3, 4]);
    assert_eq!(doc.tables(5..9, &options).count(), 0);
}

/// **A stated table over two pages is given once**, whatever page its cells
/// draw on: a cell cut in two by the break has the text of both its halves, a
/// further line where the second begins, and the rectangle of the first; and
/// each page alone still gives the whole grid with its own text.
#[test]
fn a_stated_table_over_two_pages_is_given_once() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    // (page, row, column, y, text): the second row's first cell on both pages.
    let drawn = [
        (0, 0, 0, 100.0, "one"),
        (0, 0, 1, 100.0, "two"),
        (0, 1, 0, 80.0, "three"),
        (1, 1, 0, 700.0, "and more"),
        (1, 1, 1, 700.0, "four"),
        (1, 2, 0, 680.0, "five"),
        (1, 2, 1, 680.0, "six"),
    ];
    for at in 0..3 {
        builder.add_page(612.0, 792.0, |page| {
            page.text(b"F1", 10.0, 72.0, 750.0, "a head");
            for (_, row, column, y, text) in drawn.iter().filter(|cell| cell.0 == at) {
                let place = 100 + row * 10 + column;
                page.tagged_with(&Tag::new(b"Table").keyed(1, 1), |page| {
                    page.tagged_with(&Tag::new(b"TR").keyed(10 + row, *row), |page| {
                        page.tagged_with(&Tag::new(b"TD").keyed(place, *column), |page| {
                            page.text(b"F1", 10.0, 72.0 + *column as f64 * 100.0, *y, text);
                        });
                    });
                });
            }
        });
    }
    let doc = open(built("a stated table over two pages", builder));
    let tables = across(&doc, &TableOptions::default());
    assert_eq!(tables.len(), 1);
    let (begins, table) = &tables[0];
    assert_eq!((*begins, table.pages()), (0, 0..2));
    let TableGrid::Stated(grid) = &table.grid else {
        panic!("a stated table");
    };
    let texts: Vec<String> = grid.cells.iter().map(|cell| cell.plain_text()).collect();
    assert_eq!(
        texts,
        ["one", "two", "three\nand more", "four", "five", "six"]
    );
    let rows: Vec<_> = table.parts.iter().map(|part| part.rows.clone()).collect();
    assert_eq!(rows, [0..2, 1..3]);
    let cut = &grid.cells[2];
    assert_eq!(cut.text, "threeand more");
    assert_eq!(cut.line_starts, [5]);
    assert!(
        cut.quad.expect("it draws").bounds().3 < 100.0,
        "the first page's half"
    );

    // Page by page the grid is whole, its text the page's.
    let alone = stated(&doc);
    assert_eq!(
        alone.iter().map(|(page, _)| *page).collect::<Vec<_>>(),
        [0, 1]
    );
    for (at, (_, page)) in alone.iter().enumerate() {
        assert_eq!((page.rows, page.columns), (3, 2));
        let expected: Vec<&str> = [
            ["one", "two", "three", "", "", ""],
            ["", "", "and more", "four", "five", "six"],
        ][at]
            .to_vec();
        let texts: Vec<&str> = page.cells.iter().map(|cell| cell.text.as_str()).collect();
        assert_eq!(texts, expected);
        assert_eq!(
            table.parts[at].bounds.map(|b| b.bounds()),
            page.quad.map(|q| q.bounds())
        );
    }
}

/// **An unruled table runs overleaf too**: columns aligned at the foot of one
/// page and at the same places at the head of the next, the header repeated or
/// not, are one table on the evidence of alignment.
#[test]
fn an_unruled_table_joins_across_pages() {
    for repeated in [false, true] {
        let rows = |goods: &[[&'static str; 3]], top: f64| -> Vec<(f64, f64, &'static str)> {
            goods
                .iter()
                .enumerate()
                .flat_map(|(row, cells)| {
                    let y = top - row as f64 * 14.0;
                    [72.0, 222.0, 322.0]
                        .into_iter()
                        .zip(*cells)
                        .map(move |(x, text)| (x, y, text))
                })
                .collect()
        };
        let mut first = vec![HEADER];
        first.extend(GOODS.iter().take(3));
        let mut second = if repeated { vec![HEADER] } else { Vec::new() };
        second.extend(GOODS.iter().skip(10));
        let leaves = [
            Leaf {
                lines: rows(&first, 74.0 + 14.0 * 3.0),
                grids: Vec::new(),
            },
            Leaf {
                lines: rows(&second, 712.0),
                grids: Vec::new(),
            },
        ];
        let doc = laid("an unruled table over two pages", &leaves, false);
        let tables = across(&doc, &TableOptions::default());
        assert_eq!(tables.len(), 1, "repeated {repeated}");
        let table = &tables[0].1;
        assert_eq!(table.pages(), 0..2);
        let grid = inferred_grid(table);
        assert_eq!(grid.evidence, TableEvidence::Aligned);
        assert_eq!(grid.warnings, [TableWarning::NoRules]);
        let mut expected = vec![HEADER];
        expected.extend(GOODS.iter().take(3));
        expected.extend(GOODS.iter().skip(10));
        assert_eq!(
            slots(&table.grid),
            (8, 3, Ruled::new(0.0, &expected).cells())
        );
    }
}

/// **A table may continue where nothing under it says that it ended**: with its
/// last rule in the lowest quarter of the page, above the foot band, and under
/// it nothing, a page number, or text in another column; and not over a line of
/// its own column.
#[test]
fn a_table_that_ends_its_page_may_continue() {
    let under = |lines: &[(f64, f64, &'static str)], end: f64| -> bool {
        let leaf = Leaf {
            lines: lines.to_vec(),
            grids: vec![Ruled {
                xs: vec![72.0, 172.0, 272.0],
                rows: vec![row(&["a", "b"]), row(&["c", "d"])],
                ..Ruled::new(end + 40.0, &[])
            }],
        };
        let doc = laid("a table that ends its page", &[leaf], false);
        let page = doc.page(0).expect("a page");
        let found = page.inferred_tables(&TableOptions::default());
        assert_eq!(found.tables.len(), 1);
        found.tables[0]
            .warnings
            .contains(&TableWarning::MayContinue)
    };
    assert!(under(&[], 150.0));
    assert!(under(&[(150.0, 40.0, "12")], 150.0));
    assert!(under(&[(320.0, 120.0, "the next column's text")], 150.0));
    assert!(!under(&[(72.0, 120.0, "the text after it")], 150.0));
    assert!(!under(&[], 250.0), "above the lowest quarter");
    // In the foot band a line under it is the page's foot, or a note.
    assert!(under(&[(72.0, 60.0, "a note")], 90.0));
}

/// What `builder` writes, held to the validate-on-save helper as a document
/// this engine wrote from nothing it did not write.
#[track_caller]
fn built(label: &str, builder: tinker_pdf::DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}

/// `document`, and what `Document::open` synthesised for it held to the
/// validate-on-save helper. A PDF is opened, not written, and is handed back
/// as it is.
#[track_caller]
fn converted(label: &str, document: tinker_pdf::Document) -> tinker_pdf::Document {
    if document.archive().is_some() {
        written_support::synthesised(label, document)
    } else {
        document
    }
}
