//! Readers of the forms a table is written out in
//! (`docs/design/table-reconstruction.md`, "Exports"), which share nothing with
//! the writer: CSV's and Markdown's by hand and JSON's over `text_support`, a
//! table alone and a document's, and the two tables a document's are read back
//! to. `table_export.rs` holds the library's writer to them, and
//! `tools/tpdf/tests/text_tables.rs` what `tpdf text --tables --format` prints.
//!
//! # Why the allow
//!
//! Each test binary that takes this module compiles its own copy and uses a
//! different subset of it.

#![allow(
    dead_code,
    reason = "shared by several test binaries; each uses a different subset"
)]

use tinker_pdf::{DocumentBuilder, PageBuilder};

use crate::text_support::{self, Json};
use crate::written_support;

/// RFC 4180, §2: records ended by CR LF, fields parted by commas, a field in
/// quotes holding anything with its quotes doubled.
///
/// # Panics
/// On a record not ended by CR LF, a quote inside a field with none round it,
/// anything after a closing quote, a quote never closed, and an empty line.
pub fn csv(text: &str) -> Vec<Vec<String>> {
    let mut rest = text;
    let records = csv_records(&mut rest);
    assert!(rest.is_empty(), "an empty line at {rest:?}");
    records
}

/// The records at the start of `text`, which is left at the first line with
/// nothing on it, or at its end.
fn csv_records(text: &mut &str) -> Vec<Vec<String>> {
    let mut records = Vec::new();
    let mut rest = *text;
    while !rest.is_empty() && !rest.starts_with("\r\n") {
        let mut record = Vec::new();
        loop {
            let mut field = String::new();
            if let Some(quoted) = rest.strip_prefix('"') {
                rest = quoted;
                loop {
                    let at = rest.find('"').expect("the quote is closed");
                    field.push_str(&rest[..at]);
                    rest = &rest[at + 1..];
                    match rest.strip_prefix('"') {
                        Some(more) => {
                            field.push('"');
                            rest = more;
                        }
                        None => break,
                    }
                }
            } else {
                let at = rest
                    .find([',', '\r', '\n', '"'])
                    .expect("the field is ended");
                field.push_str(&rest[..at]);
                rest = &rest[at..];
            }
            record.push(field);
            if let Some(more) = rest.strip_prefix(',') {
                rest = more;
                continue;
            }
            rest = rest
                .strip_prefix("\r\n")
                .unwrap_or_else(|| panic!("a record ends in CR LF, not {rest:?}"));
            break;
        }
        records.push(record);
    }
    *text = rest;
    records
}

/// A table of a document as a reader has it: what its heading says, and its
/// rows.
pub type Headed = (String, Vec<Vec<String>>);

/// A document's tables as CSV: each under a line that begins with a number
/// sign, an empty line between two.
///
/// # Panics
/// On a table under no such line, an empty line with nothing after it, and
/// where [`csv`] does.
pub fn csv_tables(text: &str) -> Vec<Headed> {
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let (line, records) = rest.split_once("\r\n").expect("a heading is ended");
        let heading = line
            .strip_prefix("# ")
            .unwrap_or_else(|| panic!("{line:?} is no heading"));
        rest = records;
        out.push((heading.to_string(), csv_records(&mut rest)));
        if let Some(next) = rest.strip_prefix("\r\n") {
            assert!(!next.is_empty(), "an empty line and no table after it");
            rest = next;
        }
    }
    out
}

/// A pipe table as GitHub Flavored Markdown reads one (§4.10): the header row,
/// the delimiter row, as wide, and the rows after it, each cut at the pipes no
/// backslash stands before, its cells trimmed, then read as inline text: a
/// backslash before punctuation gives the punctuation, and `<br>` ends a line.
///
/// # Panics
/// Where the delimiter row is not one or not as wide as the header, where a row
/// is another width, and on a character that would open something and is not
/// escaped.
pub fn pipe_table(text: &str) -> Vec<Vec<String>> {
    fn cells(line: &str) -> Vec<String> {
        let inner = line
            .strip_prefix('|')
            .and_then(|line| line.strip_suffix('|'))
            .unwrap_or_else(|| panic!("a pipe at each end of {line:?}"));
        let mut out = vec![String::new()];
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            let last = out.last_mut().expect("a cell");
            match c {
                '\\' => {
                    last.push(c);
                    last.push(chars.next().expect("something escaped"));
                }
                '|' => out.push(String::new()),
                c => last.push(c),
            }
        }
        out.iter().map(|cell| cell.trim().to_string()).collect()
    }
    fn inline(cell: &str) -> String {
        let mut out = String::new();
        let mut rest = cell;
        while let Some(c) = rest.chars().next() {
            if let Some(after) = rest.strip_prefix("<br>") {
                out.push('\n');
                rest = after;
                continue;
            }
            rest = &rest[c.len_utf8()..];
            if c == '\\' {
                let escaped = rest.chars().next().expect("something escaped");
                assert!(escaped.is_ascii_punctuation(), "{escaped:?} in {cell:?}");
                out.push(escaped);
                rest = &rest[escaped.len_utf8()..];
                continue;
            }
            assert!(!"`*_[]<&~|".contains(c), "{c:?} bare in {cell:?}");
            out.push(c);
        }
        out
    }
    assert!(text.ends_with('\n'), "the last row is ended");
    let mut lines = text.lines();
    let header = cells(lines.next().expect("a header row"));
    let delimiter = cells(lines.next().expect("a delimiter row"));
    assert!(delimiter.iter().all(|cell| cell == "---"), "{delimiter:?}");
    assert_eq!(delimiter.len(), header.len());
    std::iter::once(header)
        .chain(lines.map(cells))
        .map(|row| {
            assert_eq!(row.len(), delimiter.len(), "{row:?}");
            row.iter().map(|cell| inline(cell)).collect()
        })
        .collect()
}

/// A document's tables as Markdown: each under a heading of the second level,
/// an empty line under it and between two. The heading is given in lower case.
///
/// # Panics
/// On a table under no such heading, an empty line too many or too few, and
/// where [`pipe_table`] does.
pub fn markdown_tables(text: &str) -> Vec<Headed> {
    let mut out = Vec::new();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let heading = line
            .strip_prefix("## ")
            .unwrap_or_else(|| panic!("{line:?} is no heading"));
        assert_eq!(lines.next(), Some(""), "under {heading}");
        let mut table = String::new();
        while let Some(row) = lines.next_if(|line| !line.is_empty()) {
            table.push_str(row);
            table.push('\n');
        }
        out.push((heading.to_lowercase(), pipe_table(&table)));
        assert!(lines.next().is_none() || lines.peek().is_some(), "{text}");
    }
    out
}

/// A cell as a reader of a format with spans has it: its row and its column,
/// how many of each it spans, and its text.
pub type Slot = (usize, usize, usize, usize, String);

/// A table as a reader has it: its rows, its columns, and its cells.
pub type Read = (usize, usize, Vec<Slot>);

/// `table` slot by slot, as a format with no spans has it: each cell's text in
/// the first slot it covers, and nothing in the rest.
pub fn grid_of((rows, columns, cells): &Read) -> Vec<Vec<String>> {
    let mut out = vec![vec![String::new(); *columns]; *rows];
    for (row, column, _, _, text) in cells {
        out[*row][*column].clone_from(text);
    }
    out
}

/// The whole number `key` holds in a JSON object.
pub fn whole(object: &Json, key: &str) -> usize {
    match object.get(key) {
        Some(Json::Number(lexeme)) => lexeme.parse().expect("a whole number"),
        other => panic!("{key} is {other:?}"),
    }
}

pub fn array<'a>(object: &'a Json, key: &str) -> &'a [Json] {
    object
        .get(key)
        .and_then(Json::arr)
        .unwrap_or_else(|| panic!("no array {key} in {object:?}"))
}

/// The table a JSON object says it is.
pub fn json_table(table: &Json) -> Read {
    let cells = array(table, "cells").iter().map(|cell| {
        let text = cell.get("text").and_then(Json::str).expect("a cell's text");
        (
            whole(cell, "row"),
            whole(cell, "column"),
            whole(cell, "row_span"),
            whole(cell, "col_span"),
            text.to_string(),
        )
    });
    (
        whole(table, "rows"),
        whole(table, "columns"),
        cells.collect(),
    )
}

/// A document's tables as JSON: each under what a heading would say of it, from
/// the first and the last page of its `parts` and its `table`.
///
/// # Panics
/// Where the text is not JSON, or not of the format's first version.
pub fn json_tables(text: &str) -> Vec<(String, Read)> {
    let json = text_support::parse(text).unwrap_or_else(|e| panic!("{e} in {text}"));
    let format = json.get("format").and_then(Json::str);
    assert_eq!(
        (format, whole(&json, "version")),
        (Some("tinker-pdf/tables"), 1)
    );
    let mut out = Vec::new();
    for page in array(&json, "pages") {
        for table in array(page, "tables") {
            let on = |part: Option<&Json>| whole(part.expect("a part"), "page") + 1;
            let parts = array(table, "parts");
            let (first, last) = (on(parts.first()), on(parts.last()));
            assert_eq!(first, whole(page, "index") + 1, "its page is its first");
            let pages = if first == last {
                format!("page {first}")
            } else {
                format!("pages {first}-{last}")
            };
            let heading = format!("{pages}, table {}", whole(table, "table") + 1);
            out.push((heading, json_table(table)));
        }
    }
    out
}

/// One cell of [`two_tables`]: its row, its column, how many columns it spans,
/// and its text.
type Drawn = (usize, usize, usize, &'static str);

/// The first of [`two_tables`]: each character a format has a use for, a cell
/// of two lines, and one over both columns.
pub const QUOTES: [Drawn; 5] = [
    (0, 0, 1, "Name"),
    (0, 1, 1, "Said"),
    (1, 0, 1, "Ada,\nthen Eve"),
    (1, 1, 1, "\"yes\" | \"no\""),
    (2, 0, 2, "a < b & c \\ *d*"),
];

/// The second of [`two_tables`]: a header and six rows.
pub const GOODS: [Drawn; 14] = [
    (0, 0, 1, "Item"),
    (0, 1, 1, "Weight"),
    (1, 0, 1, "Apple"),
    (1, 1, 1, "150"),
    (2, 0, 1, "Banana"),
    (2, 1, 1, "120"),
    (3, 0, 1, "Cherry"),
    (3, 1, 1, "5"),
    (4, 0, 1, "Date"),
    (4, 1, 1, "8"),
    (5, 0, 1, "Fig"),
    (5, 1, 1, "50"),
    (6, 0, 1, "Grape"),
    (6, 1, 1, "4"),
];

/// What a heading says of each of [`two_tables`], over both of its pages.
pub const BOTH: [&str; 2] = ["page 1, table 1", "pages 1-2, table 2"];

/// A fixture's cells as a reader has them.
pub fn read(rows: usize, cells: &[Drawn]) -> Read {
    let slot = |(row, column, across, text): &Drawn| (*row, *column, 1, *across, text.to_string());
    (rows, 2, cells.iter().map(slot).collect())
}

/// A document of two pages and two tables, ruled and untagged: [`QUOTES`] on
/// the first page, and [`GOODS`] from the foot of it to the head of the next,
/// where its header is repeated over the last two rows.
pub fn two_tables() -> Vec<u8> {
    const HEIGHT: f64 = 40.0;
    // The cells `cells` gives, the row `from` at `top`.
    fn ruled(page: &mut PageBuilder, top: f64, from: usize, cells: &[Drawn]) {
        for (row, column, across, text) in cells {
            let x = 72.0 + *column as f64 * 150.0;
            let y = top - (row - from) as f64 * HEIGHT;
            let (width, height) = (*across as f64 * 150.0, -HEIGHT);
            page.raw(format!("0.5 w {x} {y} {width} {height} re S\n").as_bytes());
            for (line, text) in text.lines().enumerate() {
                page.text(b"F1", 10.0, x + 4.0, y - 14.0 - line as f64 * 12.0, text);
            }
        }
    }
    let (header, rows) = GOODS.split_at(2);
    let (above, below) = rows.split_at(8);
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        ruled(page, 740.0, 0, &QUOTES);
        page.text(
            b"F1",
            10.0,
            72.0,
            560.0,
            "What the season's goods weigh is below.",
        );
        ruled(page, 280.0, 0, header);
        ruled(page, 280.0, 0, above);
    });
    builder.add_page(612.0, 792.0, |page| {
        ruled(page, 720.0, 0, header);
        ruled(page, 680.0, 5, below);
        page.text(b"F1", 10.0, 72.0, 400.0, "Each is the weight of one.");
    });
    let bytes = builder.finish();
    written_support::authored("two tables, one of them over two pages", &bytes);
    bytes
}
