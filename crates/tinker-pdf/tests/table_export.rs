//! Tables written out (`docs/design/table-reconstruction.md`, "Exports"): each
//! format re-read by a parser that shares nothing with the writer — CSV's,
//! Markdown's and JSON's in `table_support`, HTML's the engine's own tree
//! builder — and held to the grid the fixture was drawn from.

mod table_support;
mod text_support;
mod written_support;

use table_support::{
    array, csv, csv_tables, grid_of, json_table, json_tables, markdown_tables, pipe_table, read,
    two_tables, Headed, Read, BOTH, GOODS, QUOTES,
};
use text_support::Json;
use tinker_pdf::tables::MAX_TABLE_SLOTS;
use tinker_pdf::{
    Document, InferredTable, StatedTable, TableAttributes, TableFormat, TableOptions, TablePage,
    TableScope, TableWarning, TableWriter, Tag, TABLE_FORMAT_VERSION,
};
use tinker_pdf_cos::build::{DocumentBuilder, PageBuilder};
use tinker_pdf_xml::html;

/// One cell of a fixture: where it starts, how far it spans, and its lines.
struct Cell {
    row: usize,
    column: usize,
    row_span: usize,
    col_span: usize,
    lines: Vec<String>,
}

fn cell(row: usize, column: usize, lines: &[&str]) -> Cell {
    spanning(row, column, (1, 1), lines)
}

fn spanning(row: usize, column: usize, spans: (usize, usize), lines: &[&str]) -> Cell {
    Cell {
        row,
        column,
        row_span: spans.0,
        col_span: spans.1,
        lines: lines.iter().map(ToString::to_string).collect(),
    }
}

/// A ruled grid of `rows` by `columns`: its cells drawn with a rule round
/// each, 130 points wide and 40 tall, their lines 12 points apart.
struct Fixture {
    rows: usize,
    columns: usize,
    cells: Vec<Cell>,
}

const WIDTH: f64 = 130.0;
const HEIGHT: f64 = 40.0;

impl Fixture {
    /// The grid the fixture states, slot by slot: each cell's text in the
    /// first slot it covers, its lines each on one, and nothing in the rest.
    fn grid(&self) -> Vec<Vec<String>> {
        let mut out = vec![vec![String::new(); self.columns]; self.rows];
        for cell in &self.cells {
            out[cell.row][cell.column] = cell.lines.join("\n");
        }
        out
    }

    fn rectangle(cell: &Cell) -> (f64, f64, f64, f64) {
        (
            40.0 + cell.column as f64 * WIDTH,
            740.0 - (cell.row + cell.row_span) as f64 * HEIGHT,
            40.0 + (cell.column + cell.col_span) as f64 * WIDTH,
            740.0 - cell.row as f64 * HEIGHT,
        )
    }

    fn draw(page: &mut PageBuilder, cell: &Cell) {
        let (x0, _, _, y1) = Self::rectangle(cell);
        for (nth, line) in cell.lines.iter().enumerate() {
            if !line.is_empty() {
                page.text(b"F1", 10.0, x0 + 4.0, y1 - 14.0 - nth as f64 * 12.0, line);
            }
        }
    }

    /// The page the fixture is drawn on, its text tagged as a `Table` where
    /// `tagged` says so, and its rules drawn first, as artifacts.
    fn document(&self, tagged: bool) -> Document {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        builder.add_page(612.0, 792.0, |page| {
            let mut rules = String::from("0.5 w\n");
            for cell in &self.cells {
                let (x0, y0, x1, y1) = Self::rectangle(cell);
                rules.push_str(&format!("{x0} {y0} {} {} re S\n", x1 - x0, y1 - y0));
            }
            page.raw(rules.as_bytes());
            if !tagged {
                for cell in &self.cells {
                    Self::draw(page, cell);
                }
                return;
            }
            page.tagged_with(&Tag::new(b"Table"), |page| {
                for row in 0..self.rows {
                    page.tagged_with(&Tag::new(b"TR").keep_empty(), |page| {
                        for cell in self.cells.iter().filter(|cell| cell.row == row) {
                            let span = |span: usize| {
                                (span > 1).then(|| u32::try_from(span).expect("a small span"))
                            };
                            let mut attributes = TableAttributes::default();
                            attributes.row_span = span(cell.row_span);
                            attributes.col_span = span(cell.col_span);
                            let mut tag = Tag::new(b"TD").keep_empty();
                            if !attributes.is_empty() {
                                tag = tag.table(attributes);
                            }
                            page.tagged_with(&tag, |page| Self::draw(page, cell));
                        }
                    });
                }
            });
        });
        let bytes = builder.finish();
        written_support::authored("a table to export", &bytes);
        Document::open(bytes).expect("it opens")
    }

    fn inferred(&self) -> InferredTable {
        let page = self.document(false).page(0).expect("a page");
        let mut found = page.inferred_tables(&TableOptions::default()).tables;
        assert_eq!(found.len(), 1, "the grid is one table");
        found.remove(0)
    }

    fn stated(&self) -> StatedTable {
        let page = self.document(true).page(0).expect("a page");
        let mut found = page.stated_tables();
        assert_eq!(found.len(), 1, "the tree states one table");
        found.remove(0)
    }
}

/// Every character a format has a use for, a cell of several lines, an empty
/// one, and a cell that spans two rows and one that spans two columns.
fn awkward() -> Fixture {
    Fixture {
        rows: 5,
        columns: 4,
        cells: vec![
            cell(0, 0, &["Name"]),
            cell(0, 1, &["He said \"hi\""]),
            cell(0, 2, &["a, b, c"]),
            cell(0, 3, &["x | y"]),
            cell(1, 0, &["back\\slash \\| pipe"]),
            cell(1, 1, &["two lines,", "the \"second\""]),
            cell(1, 2, &["<br> & &amp;"]),
            cell(1, 3, &["*b* _i_ `c`"]),
            spanning(2, 0, (2, 1), &["down", "and", "on"]),
            spanning(2, 1, (1, 2), &["across, the two"]),
            cell(2, 3, &["[a](b) ~~c~~"]),
            cell(3, 1, &["- 1", "# 2"]),
            cell(3, 2, &[""]),
            cell(3, 3, &["=SUM(A1)"]),
            cell(4, 0, &["\""]),
            cell(4, 1, &[","]),
            cell(4, 2, &["|"]),
            cell(4, 3, &["\\"]),
        ],
    }
}

/// **CSV and Markdown read back to the grid**: a table of every character
/// either format gives a meaning to — quotes, commas, pipes, backslashes and
/// the marks Markdown reads — of cells of several lines, of an empty cell, and
/// of a cell that spans two rows and one that spans two columns, inferred from
/// its rules and stated by its tags, is written in each format and re-read by a
/// parser of that format alone. It has the grid's rows and columns, each cell's
/// text in its first slot and nothing in its others.
#[test]
fn csv_and_markdown_read_back_to_the_grid() {
    let fixture = awkward();
    let inferred = fixture.inferred();
    let stated = fixture.stated();
    for table in [
        (inferred.rows, inferred.columns),
        (stated.rows, stated.columns),
    ] {
        assert_eq!(table, (fixture.rows, fixture.columns));
    }
    let grid = fixture.grid();
    for (name, written) in [
        ("inferred", inferred.serialize(TableFormat::Csv)),
        ("stated", stated.serialize(TableFormat::Csv)),
    ] {
        assert_eq!(csv(&written), grid, "{name}:\n{written}");
    }
    for (name, written) in [
        ("inferred", inferred.serialize(TableFormat::Markdown)),
        ("stated", stated.serialize(TableFormat::Markdown)),
    ] {
        assert_eq!(pipe_table(&written), grid, "{name}:\n{written}");
    }
}

impl Fixture {
    fn read(&self) -> Read {
        let cells = self.cells.iter().map(|cell| {
            (
                cell.row,
                cell.column,
                cell.row_span,
                cell.col_span,
                cell.lines.join("\n"),
            )
        });
        (self.rows, self.columns, cells.collect())
    }
}

/// `text` as the content of a page's body, as HTML's own parser reads it.
///
/// # Panics
/// On a parse error: an element that is not closed, or one where no element of
/// that name may be.
fn html_body(text: &str) -> html::Document {
    let body = (html::Namespace::Html, "body");
    let doc = html::parse_fragment(text, body, &tinker_pdf_xml::Limits::default());
    assert_eq!((doc.errors(), doc.stopped()), (0, None), "{text}");
    doc
}

/// The elements of `names` nearest under node `at`.
fn under(doc: &html::Document, at: usize, names: &[&str]) -> Vec<usize> {
    let mut out = Vec::new();
    for &child in &doc.nodes()[at].children {
        match doc.nodes()[child].element() {
            Some(element) if names.contains(&element.name.as_str()) => out.push(child),
            _ => out.extend(under(doc, child, names)),
        }
    }
    out
}

/// The attribute `name` of the element node `at` is.
fn attribute<'a>(doc: &'a html::Document, at: usize, name: &str) -> Option<&'a str> {
    doc.nodes()[at]
        .element()
        .expect("an element")
        .attribute(name)
}

/// The text of a cell: its own, a `<br>` the end of a line, and `[]` where a
/// table stands in it.
fn html_text(doc: &html::Document, at: usize) -> String {
    let children = doc.nodes()[at].children.iter();
    let texts = children.map(|&child| match &doc.nodes()[child].data {
        html::NodeData::Text(text) => text.clone(),
        html::NodeData::Element(element) if element.name == "br" => "\n".to_string(),
        html::NodeData::Element(element) if element.name == "table" => "[]".to_string(),
        other => panic!("{other:?} in a cell"),
    });
    texts.collect()
}

/// The table element node `at` as HTML forms one (4.9.12): each cell of a row
/// at the first slot after the one before it that no cell covers.
fn html_table(doc: &html::Document, at: usize) -> Read {
    let mut covered = std::collections::BTreeSet::new();
    let mut cells = Vec::new();
    let rows = under(doc, at, &["tr"]);
    let mut columns = 0;
    for (row, tr) in rows.iter().enumerate() {
        let mut column = 0;
        for cell in under(doc, *tr, &["td", "th"]) {
            while covered.contains(&(row, column)) {
                column += 1;
            }
            let span = |name| attribute(doc, cell, name).map_or(1, |n| n.parse().expect("a span"));
            let (row_span, col_span): (usize, usize) = (span("rowspan"), span("colspan"));
            for r in row..row + row_span {
                for c in column..column + col_span {
                    assert!(covered.insert((r, c)), "two cells cover {r}, {c}");
                }
            }
            cells.push((row, column, row_span, col_span, html_text(doc, cell)));
            column += col_span;
            columns = columns.max(column);
        }
    }
    (rows.len(), columns, cells)
}

/// **JSON and HTML read back to the grid**, spans included: the table
/// [`csv_and_markdown_read_back_to_the_grid`] writes, inferred from its rules
/// and stated by its tags, re-read from JSON by a parser of its own and from
/// HTML by the engine's own tree builder, has the grid's rows and columns, and
/// each cell in its place, over the rows and the columns it spans, with its
/// text in its lines.
#[test]
fn json_and_html_read_back_to_the_grid() {
    let fixture = awkward();
    let (inferred, stated) = (fixture.inferred(), fixture.stated());
    for (name, written) in [
        ("inferred", inferred.serialize(TableFormat::Json)),
        ("stated", stated.serialize(TableFormat::Json)),
    ] {
        let table = text_support::parse(&written).unwrap_or_else(|e| panic!("{e} in {written}"));
        assert_eq!(table.get("source").and_then(Json::str), Some(name));
        assert_eq!(json_table(&table), fixture.read(), "{written}");
    }
    for (name, written) in [
        ("inferred", inferred.serialize(TableFormat::Html)),
        ("stated", stated.serialize(TableFormat::Html)),
    ] {
        let doc = html_body(&written);
        let tables = under(&doc, doc.root(), &["table"]);
        assert_eq!(tables.len(), 1, "{written}");
        assert_eq!(attribute(&doc, tables[0], "data-source"), Some(name));
        assert_eq!(html_table(&doc, tables[0]), fixture.read(), "{written}");
    }
}

/// The document's tables written in `format`, the writer emptied after each
/// page: what one that is not writes.
fn written(doc: &Document, format: TableFormat) -> String {
    let pages: Vec<TablePage> = doc
        .tables(0..doc.page_count(), &TableOptions::default())
        .collect();
    let (mut whole, mut emptied) = (TableWriter::new(format), TableWriter::new(format));
    let mut out = String::new();
    for page in &pages {
        whole.page(page);
        emptied.page(page);
        out.push_str(&emptied.take());
    }
    out.push_str(&emptied.finish());
    assert_eq!(out, whole.finish());
    out
}

/// A document's tables as HTML: each under the heading before it, in lower
/// case, in one document that says what it is.
fn html_tables(text: &str) -> Vec<(String, Read)> {
    let doc = html::parse(text, &tinker_pdf_xml::Limits::default());
    assert_eq!((doc.errors(), doc.stopped()), (0, None), "{text}");
    let main = under(&doc, doc.root(), &["main"])[0];
    assert_eq!(
        attribute(&doc, main, "data-format"),
        Some("tinker-pdf/tables")
    );
    let version = TABLE_FORMAT_VERSION.to_string();
    assert_eq!(
        attribute(&doc, main, "data-version"),
        Some(version.as_str())
    );
    let nodes = under(&doc, main, &["h2", "table"]);
    let pairs = nodes.chunks(2).map(|pair| {
        let [heading, table] = pair else {
            panic!("a heading and no table: {text}");
        };
        let name = |at: usize| doc.nodes()[at].element().map(|e| e.name.as_str());
        assert_eq!((name(*heading), name(*table)), (Some("h2"), Some("table")));
        (
            html_text(&doc, *heading).to_lowercase(),
            html_table(&doc, *table),
        )
    });
    pairs.collect()
}

/// **A document's tables read back under their headings**: two tables, one of
/// them cut by a page break, written page by page in each format, are read back
/// to both grids, the cut one whole; each under the pages it is on and its place
/// on the first of them, both from 1. A table the structure tree states is
/// written the same way.
#[test]
fn a_documents_tables_read_back_under_their_headings() {
    let inferred = Document::open(two_tables()).expect("it opens");
    let headings = BOTH.map(str::to_string);
    let both: Vec<(String, Read)> = headings
        .into_iter()
        .zip([read(3, &QUOTES), read(7, &GOODS)])
        .collect();
    let fixture = awkward();
    let stated = vec![("page 1, table 1".to_string(), fixture.read())];
    for (doc, tables) in [(inferred, both), (fixture.document(true), stated)] {
        let rows: Vec<Headed> = tables
            .iter()
            .map(|(heading, table)| (heading.clone(), grid_of(table)))
            .collect();
        assert_eq!(csv_tables(&written(&doc, TableFormat::Csv)), rows);
        assert_eq!(markdown_tables(&written(&doc, TableFormat::Markdown)), rows);
        assert_eq!(json_tables(&written(&doc, TableFormat::Json)), tables);
        assert_eq!(html_tables(&written(&doc, TableFormat::Html)), tables);
    }
}

/// **JSON says what each page holds of a table**: which rows of the whole, its
/// box there, and how many rows of the header it has again; and a page no table
/// begins on is a page of it all the same. A writer handed no page has written
/// its format's markup and nothing else.
#[test]
fn json_says_what_each_page_holds_of_a_table() {
    let doc = Document::open(two_tables()).expect("it opens");
    let json = written(&doc, TableFormat::Json);
    assert!(
        json.starts_with(concat!(
            "{\"format\":\"tinker-pdf/tables\",\"version\":1,\"pages\":[\n",
            "{\"index\":0,\"tables\":[{\"table\":0,\"source\":\"inferred\",\"evidence\":\"ruled\","
        )),
        "{json}"
    );
    assert!(
        json.contains(concat!(
            "\"parts\":[{\"page\":0,\"rows\":[0,5],\"bbox\":[72,80,372,280],\"repeated\":0},",
            "{\"page\":1,\"rows\":[5,7],\"bbox\":[72,600,372,720],\"repeated\":1}]}],\"warnings\":[]},\n"
        )),
        "{json}"
    );
    assert!(
        json.ends_with("\n{\"index\":1,\"tables\":[],\"warnings\":[]}\n]}\n"),
        "{json}"
    );

    let empty = |format| TableWriter::new(format).finish();
    assert_eq!(
        empty(TableFormat::Json),
        "{\"format\":\"tinker-pdf/tables\",\"version\":1,\"pages\":[\n]}\n"
    );
    assert_eq!(html_tables(&empty(TableFormat::Html)), []);
    assert_eq!(empty(TableFormat::Csv) + &empty(TableFormat::Markdown), "");
}

/// **What a table is, is said with it**: an inferred one's evidence, what sets
/// its first row apart, its box and each cell's, to the byte.
#[test]
fn an_inferred_table_says_what_it_was_inferred_from() {
    let fixture = Fixture {
        rows: 2,
        columns: 2,
        cells: vec![
            spanning(0, 0, (1, 2), &["a"]),
            cell(1, 0, &["b"]),
            cell(1, 1, &["c", "d"]),
        ],
    };
    let table = fixture.inferred();
    assert_eq!(
        table.serialize(TableFormat::Json),
        concat!(
            r#"{"source":"inferred","evidence":"ruled","header_evidence":"first-row","#,
            r#""rows":2,"columns":2,"rtl":false,"bbox":[40,660,300,740],"cells":["#,
            r#"{"row":0,"column":0,"row_span":1,"col_span":2,"text":"a","bbox":[40,700,300,740]},"#,
            r#"{"row":1,"column":0,"row_span":1,"col_span":1,"text":"b","bbox":[40,660,170,700]},"#,
            r#"{"row":1,"column":1,"row_span":1,"col_span":1,"text":"c\nd","bbox":[170,660,300,700]}"#,
            "],\"warnings\":[]}\n"
        )
    );
    assert_eq!(
        table.serialize(TableFormat::Html),
        concat!(
            "<table data-source=\"inferred\" data-evidence=\"ruled\" ",
            "data-header-evidence=\"first-row\">\n",
            "<tr><td colspan=\"2\">a</td></tr>\n",
            "<tr><td>b</td><td>c<br>d</td></tr>\n",
            "</table>\n"
        )
    );
}

/// **What a producer states of a table is said with it**: which cells are
/// headers and of what, the identifiers that tie a cell to its headers, and what
/// the table is for. A `<th>` is a stated `TH` and nothing else.
#[test]
fn a_stated_table_says_what_its_producer_states() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        let mut about = TableAttributes::default();
        about.summary = Some("What each weighs".to_string());
        page.tagged_with(&Tag::new(b"Table").table(about), |page| {
            for (y, cells) in [
                (
                    700.0,
                    [
                        ("Item", Some(TableScope::Both)),
                        ("Weight", Some(TableScope::Column)),
                    ],
                ),
                (680.0, [("Pear", Some(TableScope::Row)), ("180 g", None)]),
            ] {
                page.tagged_with(&Tag::new(b"TR"), |page| {
                    for (x, (text, scope)) in [72.0, 172.0].into_iter().zip(cells) {
                        let mut attributes = TableAttributes::default();
                        attributes.scope = scope;
                        let tag = if scope.is_some() {
                            Tag::new(b"TH").id(text.as_bytes())
                        } else {
                            attributes.headers = vec![b"Weight".to_vec(), b"Pear".to_vec()];
                            Tag::new(b"TD")
                        };
                        page.tagged_with(&tag.table(attributes), |page| {
                            page.text(b"F1", 10.0, x, y, text);
                        });
                    }
                });
            }
        });
    });
    let bytes = builder.finish();
    written_support::authored("a table that says what it is", &bytes);
    let doc = Document::open(bytes).expect("it opens");
    let table = &doc.page(0).expect("a page").stated_tables()[0];

    let written = table.serialize(TableFormat::Json);
    let json = text_support::parse(&written).expect("JSON");
    let string = |of: &Json, key: &str| of.get(key).and_then(Json::str).map(str::to_string);
    assert_eq!(
        string(&json, "summary").as_deref(),
        Some("What each weighs")
    );
    assert_eq!(
        (json.get("evidence"), json.get("header_evidence")),
        (None, None)
    );
    let cells = array(&json, "cells");
    let said: Vec<_> = cells
        .iter()
        .map(|cell| {
            (
                cell.get("header").cloned(),
                string(cell, "scope"),
                string(cell, "id"),
            )
        })
        .collect();
    let th = |scope: &str, id: &str| {
        (
            Some(Json::Bool(true)),
            Some(scope.to_string()),
            Some(id.to_string()),
        )
    };
    assert_eq!(
        said,
        [
            th("both", "Item"),
            th("column", "Weight"),
            th("row", "Pear"),
            (Some(Json::Bool(false)), None, None),
        ]
    );
    let heads: Vec<_> = array(&cells[3], "headers")
        .iter()
        .filter_map(Json::str)
        .collect();
    assert_eq!(heads, ["Weight", "Pear"]);
    assert_eq!(cells[0].get("headers"), None);
    // The box is the text's, since a stated table says nothing of its own.
    let (x0, y0, x1, y1) = table.quad.expect("a quad").bounds();
    let bbox: Vec<f64> = array(&json, "bbox").iter().filter_map(Json::num).collect();
    assert_eq!(bbox.len(), 4);
    for (written, number) in bbox.iter().zip([x0, y0, x1, y1]) {
        assert!((written - number).abs() <= 0.0005, "{written} for {number}");
    }

    assert_eq!(
        table.serialize(TableFormat::Html),
        concat!(
            "<table data-source=\"stated\" data-summary=\"What each weighs\">\n",
            "<tr><th>Item</th><th scope=\"col\">Weight</th></tr>\n",
            "<tr><th scope=\"row\">Pear</th><td>180 g</td></tr>\n",
            "</table>\n"
        )
    );
}

/// **A stated table counted from the right says so**, which only where its
/// cells stand shows: each later cell of a row to the left of the one before.
/// The same cells from the left do not, nor does a table whose lines run up the
/// page, whose rows do too.
#[test]
fn a_stated_table_counted_from_the_right_says_so() {
    let table = |label: &str, places: [[(f64, f64); 2]; 2], turn: [f64; 4]| {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        builder.add_page(612.0, 792.0, |page| {
            page.tagged_with(&Tag::new(b"Table"), |page| {
                for (row, texts) in places.iter().zip([["a", "bb"], ["ccc", "d"]]) {
                    page.tagged_with(&Tag::new(b"TR"), |page| {
                        for ((x, y), text) in row.iter().zip(texts) {
                            let [a, b, c, d] = turn;
                            let shown =
                                format!("BT /F1 10 Tf {a} {b} {c} {d} {x} {y} Tm ({text}) Tj ET\n");
                            page.tagged(b"TD", |page| page.raw(shown.as_bytes()));
                        }
                    });
                }
            });
        });
        let bytes = builder.finish();
        written_support::authored(label, &bytes);
        let doc = Document::open(bytes).expect("it opens");
        let table = doc.page(0).expect("a page").stated_tables().remove(0);
        let json = text_support::parse(&table.serialize(TableFormat::Json)).expect("JSON");
        let html = html_body(&table.serialize(TableFormat::Html));
        let element = under(&html, html.root(), &["table"])[0];
        (
            json.get("rtl").cloned(),
            attribute(&html, element, "dir").map(str::to_string),
        )
    };
    let upright = [1.0, 0.0, 0.0, 1.0];
    let columns = |first: f64, second: f64| {
        [
            [(first, 700.0), (second, 700.0)],
            [(first, 680.0), (second, 680.0)],
        ]
    };
    assert_eq!(
        table("from the right", columns(300.0, 100.0), upright),
        (Some(Json::Bool(true)), Some("rtl".to_string()))
    );
    assert_eq!(
        table("from the left", columns(100.0, 300.0), upright),
        (Some(Json::Bool(false)), None)
    );
    // Up the page, the second row to the right of the first.
    let up = [
        [(100.0, 200.0), (100.0, 400.0)],
        [(120.0, 200.0), (120.0, 400.0)],
    ];
    assert_eq!(
        table("up the page", up, [0.0, 1.0, -1.0, 0.0]),
        (Some(Json::Bool(false)), None)
    );
}

/// **A table in a cell is written where it stands in it**: in JSON an object of
/// the cell's, with the run of the cell's text that is its own, and in HTML a
/// `<table>` between the lines above it and under it.
#[test]
fn a_table_in_a_cell_is_written_where_it_stands() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        page.raw(
            b"0.5 w 72 500 200 100 re S 272 500 200 100 re S\n\
              90 540 60 20 re S 150 540 60 20 re S 90 520 60 20 re S 150 520 60 20 re S\n\
              BT /F1 10 Tf 76 588 Td (\\311t\\351) Tj ET\n",
        );
        for (x, y, text) in [
            (76.0, 572.0, "sizes"),
            (94.0, 546.0, "Small"),
            (154.0, 546.0, "36"),
            (94.0, 526.0, "Large"),
            (154.0, 526.0, "44"),
            (76.0, 506.0, "and more"),
            (276.0, 588.0, "Price"),
        ] {
            page.text(b"F1", 10.0, x, y, text);
        }
    });
    let bytes = builder.finish();
    written_support::authored("a table in a cell, to export", &bytes);
    let doc = Document::open(bytes).expect("it opens");
    let page = doc.page(0).expect("a page");
    let table = &page.inferred_tables(&TableOptions::default()).tables[0];
    let slot = |row, column, text: &str| (row, column, 1, 1, text.to_string());
    let inner = (
        2,
        2,
        vec![
            slot(0, 0, "Small"),
            slot(0, 1, "36"),
            slot(1, 0, "Large"),
            slot(1, 1, "44"),
        ],
    );

    let written = table.serialize(TableFormat::Json);
    let json = text_support::parse(&written).expect("JSON");
    // Two bytes to a letter with an accent: the run is counted in characters.
    let text = "\u{c9}t\u{e9}\nsizes\nSmall 36\nLarge 44\nand more";
    assert_eq!(
        json_table(&json),
        (1, 2, vec![slot(0, 0, text), slot(0, 1, "Price")])
    );
    let cells = array(&json, "cells");
    let [nested] = array(&cells[0], "tables") else {
        panic!("one table in it: {written}");
    };
    assert_eq!(json_table(nested), inner);
    let at: Vec<usize> = array(nested, "at")
        .iter()
        .filter_map(|n| n.num().map(|n| n as usize))
        .collect();
    let run: String = text.chars().skip(at[0]).take(at[1] - at[0]).collect();
    assert_eq!(run, "Small 36\nLarge 44");
    assert_eq!(cells[1].get("tables"), None);

    let doc = html_body(&table.serialize(TableFormat::Html));
    let outer = under(&doc, doc.root(), &["table"])[0];
    assert_eq!(
        html_table(&doc, outer),
        (
            1,
            2,
            vec![
                slot(0, 0, "\u{c9}t\u{e9}\nsizes[]and more"),
                slot(0, 1, "Price")
            ]
        )
    );
    let within = under(&doc, outer, &["table"]);
    assert_eq!(within.len(), 1);
    assert_eq!(html_table(&doc, within[0]), inner);
}

/// **A cell's text is its lines.** Two lines of a cell are parted by a line
/// feed; two runs a gap parts on one baseline, which the page reads as two
/// lines, by a space, unless one is drawn; and `text` is still the characters
/// end to end, which the cell's characters spell.
#[test]
fn a_cells_text_is_its_lines() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        page.raw(b"0.5 w 72 600 m 472 600 l S 72 560 m 472 560 l S 72 520 m 472 520 l S\n");
        page.raw(b"72 520 m 72 600 l S 272 520 m 272 600 l S 472 520 m 472 600 l S\n");
        page.text(b"F1", 10.0, 76.0, 586.0, "Name:");
        page.text(b"F1", 10.0, 200.0, 586.0, "Ada");
        page.text(b"F1", 10.0, 76.0, 572.0, "born here");
        page.text(b"F1", 10.0, 276.0, 586.0, "Name: ");
        page.text(b"F1", 10.0, 400.0, 586.0, "Eve");
        page.text(b"F1", 10.0, 76.0, 546.0, "c");
    });
    let bytes = builder.finish();
    written_support::authored("a cell of lines and gaps", &bytes);
    let doc = Document::open(bytes).expect("it opens");
    let page = doc.page(0).expect("a page");
    let found = page.inferred_tables(&TableOptions::default()).tables;
    assert_eq!(found.len(), 1);
    let read: Vec<(&str, String)> = found[0]
        .cells
        .iter()
        .map(|cell| (cell.text.as_str(), cell.plain_text()))
        .collect();
    assert_eq!(
        read,
        [
            ("Name:Adaborn here", "Name: Ada\nborn here".to_string()),
            ("Name: Eve", "Name: Eve".to_string()),
            ("c", "c".to_string()),
            ("", String::new()),
        ]
    );
    assert_eq!(found[0].cells[0].line_starts, [5, 8]);
}

/// **No record is an empty line**: a table of one column writes an empty cell
/// as a pair of quotes, since a reader that passes over an empty line would
/// lose the row.
#[test]
fn an_empty_cell_of_a_one_column_table_is_written() {
    let fixture = Fixture {
        rows: 3,
        columns: 1,
        cells: vec![
            cell(0, 0, &["first"]),
            cell(1, 0, &[""]),
            cell(2, 0, &["last"]),
        ],
    };
    for written in [
        fixture.inferred().serialize(TableFormat::Csv),
        fixture.stated().serialize(TableFormat::Csv),
    ] {
        assert_eq!(written, "first\r\n\"\"\r\nlast\r\n");
        assert_eq!(csv(&written), fixture.grid());
    }
    assert_eq!(
        fixture.inferred().serialize(TableFormat::Markdown),
        "| first |\n| --- |\n|  |\n| last |\n"
    );
}

/// A stated table of `tall` cells in its first row, each spanning every row,
/// and one cell more in each of `rows` rows: a square of slots from a line of
/// cells.
fn tall_cells(tall: usize, rows: usize) -> StatedTable {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        page.tagged_with(&Tag::new(b"Table"), |page| {
            for row in 0..rows {
                page.tagged_with(&Tag::new(b"TR"), |page| {
                    if row == 0 {
                        let mut attributes = TableAttributes::default();
                        attributes.row_span = u32::try_from(rows).ok();
                        let tag = Tag::new(b"TD").table(attributes);
                        for _ in 0..tall {
                            page.tagged_with(&tag, |page| {
                                page.text(b"F1", 1.0, 72.0, 700.0, "t");
                            });
                        }
                    }
                    page.tagged_with(&Tag::new(b"TD"), |page| {
                        page.text(b"F1", 1.0, 72.0, 600.0, "s");
                    });
                });
            }
        });
    });
    let bytes = builder.finish();
    written_support::authored("a table of tall cells", &bytes);
    let doc = Document::open(bytes).expect("it opens");
    let mut found = doc.page(0).expect("a page").stated_tables();
    assert_eq!(found.len(), 1);
    found.remove(0)
}

/// **A stated table is not written as the square of its cells.** A row of 1 023
/// cells that span every row, and a cell more in each, is a grid of as many
/// slots as [`MAX_TABLE_SLOTS`] at 1 024 rows, and is written slot by slot; at
/// one row more it says so, and each row is its own cells alone, every one of
/// them written.
#[test]
fn a_table_of_more_slots_than_the_cap_is_written_in_its_cells() {
    let full = tall_cells(1_023, 1_024);
    assert_eq!(full.rows * full.columns, MAX_TABLE_SLOTS);
    assert!(full.warnings.is_empty(), "{:?}", full.warnings);
    let written = csv(&full.serialize(TableFormat::Csv));
    assert_eq!(written.len(), 1_024);
    assert!(written.iter().all(|record| record.len() == 1_024));
    assert_eq!(written[1][1_022], "");
    assert_eq!(written[1][1_023], "s");

    let sparse = tall_cells(1_023, 1_025);
    assert_eq!(
        sparse.warnings,
        [TableWarning::SparseGrid {
            rows: 1_025,
            columns: 1_024
        }]
    );
    let text = sparse.serialize(TableFormat::Csv);
    let written = csv(&text);
    assert_eq!(written.len(), 1_025);
    assert_eq!(written[0].len(), 1_024);
    assert!(written[1..].iter().all(|record| record == &["s"]));
    assert!(text.len() < 10 * sparse.cells.len(), "{} bytes", text.len());
    // A pipe table's rows are read to the width of its first.
    let markdown = sparse.serialize(TableFormat::Markdown);
    assert_eq!(markdown.lines().count(), 1_026);
    assert_eq!(markdown.lines().nth(2), Some("| s |"));
}

/// **A cell the file's arithmetic leaves no column is still written**, a
/// further field at the end of its row: a cell spanning four billion columns
/// takes every one a table of its cells can have.
#[test]
fn a_cell_with_no_column_left_is_a_further_field() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        page.tagged_with(&Tag::new(b"Table"), |page| {
            page.tagged_with(&Tag::new(b"TR"), |page| {
                let mut attributes = TableAttributes::default();
                attributes.col_span = Some(u32::MAX);
                page.tagged_with(&Tag::new(b"TD").table(attributes), |page| {
                    page.text(b"F1", 10.0, 72.0, 700.0, "wide");
                });
                page.tagged_with(&Tag::new(b"TD"), |page| {
                    page.text(b"F1", 10.0, 172.0, 700.0, "beyond");
                });
            });
        });
    });
    let bytes = builder.finish();
    written_support::authored("a cell past the last column", &bytes);
    let doc = Document::open(bytes).expect("it opens");
    let table = &doc.page(0).expect("a page").stated_tables()[0];
    assert_eq!((table.rows, table.columns), (1, 2));
    assert_eq!(
        csv(&table.serialize(TableFormat::Csv)),
        [["wide", "", "beyond"]]
    );
    assert_eq!(
        pipe_table(&table.serialize(TableFormat::Markdown)),
        [["wide", "", "beyond"]]
    );
}
