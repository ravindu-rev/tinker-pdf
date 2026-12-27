//! Tables written out: a grid as CSV, a Markdown pipe table, JSON or an HTML
//! table, and a document's, each under a heading, by a [`TableWriter`]
//! (`docs/design/table-reconstruction.md`, "Exports").
//!
//! One rule for every format: a cell's text is its lines
//! ([`InferredCell::plain_text`]). JSON and HTML say how far a cell spans; CSV
//! and Markdown have no spans, so they hold it in the first slot the cell
//! covers — its top row, its first column in the table's direction — with the
//! cell's other slots empty, so every row has the table's columns and no text
//! is written twice.
//!
//! # The size of what is written
//!
//! A table inferred from a page has at most
//! [`LATTICE_TEXT_SHARE`](super::LATTICE_TEXT_SHARE) slots for each character
//! of its text. A stated one has the file's arithmetic: a row of tall cells
//! over a column of single ones is a square of empty slots, so past
//! [`MAX_TABLE_SLOTS`](super::MAX_TABLE_SLOTS) CSV and Markdown write such a
//! table in the size of its cells
//! ([`TableWarning::SparseGrid`](super::TableWarning)), as JSON and HTML do any.

use std::fmt::Write as _;
use std::ops::Range;

use tinker_pdf_content::serialize::{html_escape, json_bbox, json_string};
use tinker_pdf_content::{Quad, TextChar};
use tinker_pdf_cos::TableScope;

use super::{
    sparse_grid, DocumentTable, HeaderEvidence, InferredCell, InferredTable, StatedCell,
    StatedTable, TableEvidence, TableGrid, TablePage, TablePart, TableWarning,
};

/// The version of the JSON object and the HTML document a [`TableWriter`]
/// writes. It changes when a key changes meaning or goes away; a new key does
/// not change it.
pub const TABLE_FORMAT_VERSION: u32 = 1;

/// The form a table is written out in ([`InferredTable::serialize`],
/// [`StatedTable::serialize`]), and a document's tables are ([`TableWriter`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TableFormat {
    /// Comma-separated values, as RFC 4180 has them: a record a row, ended by
    /// a carriage return and a line feed, and a field in quotes, its own
    /// quotes doubled, where it holds a quote, a comma or a line's end, or a
    /// space at either end.
    Csv,
    /// A pipe table, GitHub Flavored Markdown's: the first row the header row
    /// such a table must have, whatever the evidence says of it, a line of a
    /// cell ended by `<br>`, and every character Markdown would read as its
    /// own escaped.
    Markdown,
    /// JSON (RFC 8259): an object of what the table is — stated, or inferred
    /// from which evidence — its size, direction and box, every cell with its
    /// place, its spans, its text and its box, and its warnings. The one format
    /// that says all a table holds; a table inside a cell is an object in it.
    Json,
    /// An HTML `<table>`: a row a `<tr>`, a cell's spans `rowspan` and
    /// `colspan`, a line of it ended by `<br>`, and a table inside it a
    /// `<table>` where that stands. A cell is a `<th>` where the structure tree
    /// states one, and nowhere else: what sets a first row apart is
    /// `data-header-evidence`.
    Html,
}

impl InferredTable {
    /// This table alone, written out in `format`.
    #[must_use]
    pub fn serialize(&self, format: TableFormat) -> String {
        let mut out = String::new();
        Grid::of_inferred(self).write(format, &mut out);
        out
    }
}

impl StatedTable {
    /// This table alone, written out in `format`. One that is a
    /// [`TableWarning::SparseGrid`](super::TableWarning) has each row's own
    /// cells alone in a format with no spans.
    #[must_use]
    pub fn serialize(&self, format: TableFormat) -> String {
        let mut out = String::new();
        Grid::of_stated(self).write(format, &mut out);
        out
    }
}

/// Writes a document's tables in one [`TableFormat`], a page of
/// [`Document::tables`](crate::Document::tables) at a time.
///
/// JSON is one object of `format`, `version` and `pages`, a page of it a line:
/// its `index` from 0, its `tables` and its `warnings`. A table is the object
/// that [`InferredTable::serialize`] or [`StatedTable::serialize`] writes, with
/// `table` before its members, its place on its page from 0, and `parts` after
/// them, what each page holds of it. The other formats put a heading over each
/// table that names its pages and its place on the first of them, both from 1:
/// `# page 1, table 2` in CSV, after an empty line but for the first, which no
/// record is; `## Page 1, table 2` in Markdown; and `<h2>Page 1, table 2</h2>`
/// in one HTML document.
///
/// The tables need not be held at once: [`TableWriter::take`] hands back what
/// has been written so far, and [`TableWriter::finish`] the rest with the
/// closing markup.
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
/// #     page.raw(ruled(60.0, &[["Item", "Rate"], ["Water", "31.20"]]).as_bytes());
/// # });
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.raw(
/// #         ruled(195.0, &[["Item", "Rate"], ["Waste", "12.00"], ["Meter", "4.80"]])
/// #             .as_bytes(),
/// #     );
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{TableFormat, TableOptions, TableWriter};
///
/// let mut writer = TableWriter::new(TableFormat::Csv);
/// let mut file = String::new();
/// for page in document.tables(0..document.page_count(), &TableOptions::default()) {
///     writer.page(&page);
///     file += &writer.take();
/// }
/// file += &writer.finish();
/// assert!(file.starts_with("# pages 1-2, table 1\r\nItem,Rate\r\n"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct TableWriter {
    format: TableFormat,
    out: String,
    /// Whether a page of JSON, or a table of another format, stands before
    /// what is written next.
    begun: bool,
}

impl TableWriter {
    /// A writer with the format's opening markup already written.
    #[must_use]
    pub fn new(format: TableFormat) -> TableWriter {
        let mut out = String::new();
        match format {
            TableFormat::Csv | TableFormat::Markdown => {}
            TableFormat::Json => {
                let _ = write!(
                    out,
                    "{{\"format\":\"tinker-pdf/tables\",\"version\":{TABLE_FORMAT_VERSION},\"pages\":["
                );
            }
            TableFormat::Html => {
                out.push_str(
                    "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n\
                     <title>tinker-pdf tables</title>\n<style>\n\
                     table{border-collapse:collapse}\n\
                     th,td{border:1px solid #999;padding:.2em .5em;vertical-align:top}\n\
                     </style>\n</head>\n<body>\n",
                );
                let _ = writeln!(
                    out,
                    "<main data-format=\"tinker-pdf/tables\" data-version=\"{TABLE_FORMAT_VERSION}\">"
                );
            }
        }
        TableWriter {
            format,
            out,
            begun: false,
        }
    }

    /// Writes the tables that begin on `page`.
    pub fn page(&mut self, page: &TablePage) {
        if self.format != TableFormat::Json {
            for table in &page.tables {
                self.table(page.index, table);
            }
            return;
        }
        if self.begun {
            self.out.push(',');
        }
        self.begun = true;
        let _ = write!(self.out, "\n{{\"index\":{}", page.index);
        json_list(&mut self.out, "tables", &page.tables, json_document_table);
        json_list(&mut self.out, "warnings", &page.warnings, json_warning);
        self.out.push('}');
    }

    /// Writes a table that begins on `page` under its heading, in a format
    /// that has one.
    fn table(&mut self, page: u32, table: &DocumentTable) {
        // Counted from 1, so the end of its pages is the number of the last.
        let (first, last) = (u64::from(page) + 1, u64::from(table.pages().end));
        let (one, several) = match self.format {
            TableFormat::Csv => ("page", "pages"),
            _ => ("Page", "Pages"),
        };
        let pages = if last > first {
            format!("{several} {first}-{last}")
        } else {
            format!("{one} {first}")
        };
        let heading = format!("{pages}, table {}", table.index.saturating_add(1));
        let between = std::mem::replace(&mut self.begun, true);
        let out = &mut self.out;
        let _ = match self.format {
            TableFormat::Csv if between => write!(out, "\r\n# {heading}\r\n"),
            TableFormat::Csv => write!(out, "# {heading}\r\n"),
            TableFormat::Markdown if between => write!(out, "\n## {heading}\n\n"),
            TableFormat::Markdown => write!(out, "## {heading}\n\n"),
            TableFormat::Html => writeln!(out, "<h2>{heading}</h2>"),
            TableFormat::Json => Ok(()),
        };
        Grid::of(&table.grid).write(self.format, out);
    }

    /// What has been written since the last call, leaving the writer ready for
    /// the next page.
    pub fn take(&mut self) -> String {
        std::mem::take(&mut self.out)
    }

    /// The rest of what is written, closing markup included.
    #[must_use]
    pub fn finish(mut self) -> String {
        match self.format {
            TableFormat::Csv | TableFormat::Markdown => {}
            TableFormat::Json => self.out.push_str("\n]}\n"),
            TableFormat::Html => self.out.push_str("</main>\n</body>\n</html>\n"),
        }
        self.out
    }
}

impl InferredCell {
    /// The cell's text as it stands in the cell, a line of it to a line: its
    /// characters, with a line feed where a further line begins
    /// ([`InferredCell::line_starts`]), or a space where the two share a
    /// baseline and neither has white space there. A table inside it is lines
    /// of its own, one for each row with any text, the row's cells parted by a
    /// space.
    #[must_use]
    pub fn plain_text(&self) -> String {
        self.spelled().0
    }

    /// [`InferredCell::plain_text`], and which bytes of it are each of the
    /// cell's tables', in their order.
    fn spelled(&self) -> (String, Vec<Range<usize>>) {
        let lines = |range| in_lines(&self.chars, &self.line_starts, range);
        if self.tables.is_empty() {
            return (lines(0..self.chars.len()), Vec::new());
        }
        let mut out = String::new();
        let mut places = Vec::with_capacity(self.tables.len());
        let mut from = 0;
        for nested in &self.tables {
            further(&mut out, &lines(from..nested.chars.start));
            let mut place: Option<Range<usize>> = None;
            let mut cells = nested.table.cells.iter().peekable();
            for row in 0..nested.table.rows {
                let mut line = String::new();
                while let Some(cell) = cells.next_if(|cell| cell.row <= row) {
                    let text = cell.plain_text();
                    if !line.is_empty() && !text.is_empty() {
                        line.push(' ');
                    }
                    line.push_str(&text);
                }
                if let Some(written) = further(&mut out, &line) {
                    let start = place.map_or(written.start, |place| place.start);
                    place = Some(start..written.end);
                }
            }
            places.push(place.unwrap_or(out.len()..out.len()));
            from = nested.chars.end;
        }
        further(&mut out, &lines(from..self.chars.len()));
        (out, places)
    }
}

/// Adds `text` to `out` as further lines, where it has more than white space,
/// and says where it then stands.
fn further(out: &mut String, text: &str) -> Option<Range<usize>> {
    if text.trim().is_empty() {
        return None;
    }
    if !out.is_empty() {
        out.push('\n');
    }
    let from = out.len();
    out.push_str(text);
    Some(from..out.len())
}

impl StatedCell {
    /// The cell's text as it stands in the cell, a line of it to a line, as
    /// [`InferredCell::plain_text`] gives it; its [`StatedCell::text`] where
    /// no characters spell that.
    #[must_use]
    pub fn plain_text(&self) -> String {
        if self.chars.is_empty() {
            return self.text.clone();
        }
        in_lines(&self.chars, &self.line_starts, 0..self.chars.len())
    }
}

/// The text of those of `chars` in `range`, broken where `starts` says a
/// further line of the page begins.
fn in_lines(chars: &[TextChar], starts: &[usize], range: Range<usize>) -> String {
    let mut out = String::new();
    let first = starts.partition_point(|start| *start <= range.start);
    let mut starts = starts.get(first..).unwrap_or_default().iter().peekable();
    let mut last: Option<&TextChar> = None;
    for (at, c) in range.clone().zip(chars.get(range).unwrap_or_default()) {
        while starts.next_if(|start| **start < at).is_some() {}
        if let Some(before) = last.filter(|_| starts.peek() == Some(&&at)) {
            let spaced =
                out.ends_with(char::is_whitespace) || c.text.starts_with(char::is_whitespace);
            if !on_one_baseline(before, c) {
                out.push('\n');
            } else if !spaced {
                out.push(' ');
            }
        }
        out.push_str(&c.text);
        last = Some(c);
    }
    out
}

/// Whether `b` stands on the line `a` is set on, as their glyphs stand on the
/// page: its origin within half the smaller one's size of `a`'s baseline.
/// Not, for two glyphs one under the other in a vertical column.
pub(super) fn on_one_baseline(a: &TextChar, b: &TextChar) -> bool {
    let (ux, uy) = along(a);
    let across = (b.origin.0 - a.origin.0) * uy - (b.origin.1 - a.origin.1) * ux;
    across.abs() <= a.size.min(b.size) / 2.0
}

/// The way a glyph's line runs on the page, as a vector of length one: the
/// page's own axis for a glyph of no width, which runs along nothing.
fn along(c: &TextChar) -> (f64, f64) {
    let (dx, dy) = (c.quad.lr.0 - c.quad.ll.0, c.quad.lr.1 - c.quad.ll.1);
    let length = (dx * dx + dy * dy).sqrt();
    if length > 0.0 && length.is_finite() {
        (dx / length, dy / length)
    } else {
        (1.0, 0.0)
    }
}

/// Whether a stated table's columns run from the right, which the file does not
/// say and where its cells stand does: of the cells next to one another in a
/// row, more follow to the left, along the line the first one's text is set on,
/// than to the right.
fn right_to_left(cells: &[StatedCell]) -> bool {
    let (mut left, mut right) = (0usize, 0usize);
    // The cell before, and its centre.
    let mut last: Option<(&StatedCell, (f64, f64))> = None;
    for cell in cells {
        let Some(quad) = cell.quad.filter(Quad::is_finite) else {
            continue;
        };
        let (x0, y0, x1, y1) = quad.bounds();
        let centre = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        if let Some((before, from)) = last.filter(|(before, _)| before.row == cell.row) {
            let (ux, uy) = before.chars.first().map_or((1.0, 0.0), along);
            let (dx, dy) = (centre.0 - from.0, centre.1 - from.1);
            let (along, across) = (dx * ux + dy * uy, dx * uy - dy * ux);
            // One under the other says nothing of the way a row runs.
            if along.abs() > across.abs() {
                left += usize::from(along < 0.0);
                right += usize::from(along > 0.0);
            }
        }
        last = Some((cell, centre));
    }
    left > right
}

/// A table as an export reads it: what it is, its size, and its cells row by
/// row, each row's by column.
struct Grid<'a> {
    source: Source<'a>,
    rows: usize,
    columns: usize,
    right_to_left: bool,
    bounds: Option<Quad>,
    cells: Vec<Placed<'a>>,
    warnings: &'a [TableWarning],
    /// Whether the slots no cell starts in are left out ([`sparse_grid`]).
    sparse: bool,
}

/// Where a table came from.
#[derive(Clone, Copy)]
enum Source<'a> {
    /// The structure tree, with what the table is for where it says so.
    Stated(Option<&'a str>),
    /// What the page draws: the evidence, and what sets its first row apart.
    Inferred(TableEvidence, HeaderEvidence),
}

/// One cell of a [`Grid`]: where it starts and how far it spans, its text in
/// lines, and where it is.
struct Placed<'a> {
    row: usize,
    column: usize,
    row_span: usize,
    col_span: usize,
    text: String,
    bounds: Option<Quad>,
    /// The tables inside it, each with the bytes of `text` that are its own.
    tables: Vec<(Range<usize>, &'a InferredTable)>,
    /// The cell the structure tree states, for a stated table's.
    stated: Option<&'a StatedCell>,
}

impl<'a> Grid<'a> {
    fn of(grid: &'a TableGrid) -> Grid<'a> {
        match grid {
            TableGrid::Stated(table) => Grid::of_stated(table),
            TableGrid::Inferred(table) => Grid::of_inferred(table),
        }
    }

    fn of_inferred(table: &'a InferredTable) -> Grid<'a> {
        let cells = table.cells.iter().map(|cell| {
            let (text, places) = cell.spelled();
            let tables = cell.tables.iter().map(|nested| &nested.table);
            Placed {
                row: cell.row,
                column: cell.column,
                row_span: cell.row_span,
                col_span: cell.col_span,
                text,
                bounds: Some(cell.quad),
                tables: places.into_iter().zip(tables).collect(),
                stated: None,
            }
        });
        Grid {
            source: Source::Inferred(table.evidence, table.header),
            rows: table.rows,
            columns: table.columns,
            right_to_left: table.right_to_left,
            bounds: Some(table.bounds),
            cells: cells.collect(),
            warnings: &table.warnings,
            sparse: false,
        }
    }

    fn of_stated(table: &'a StatedTable) -> Grid<'a> {
        let cells = table.cells.iter().map(|cell| Placed {
            row: cell.row,
            column: cell.column,
            row_span: cell.row_span,
            col_span: cell.col_span,
            text: cell.plain_text(),
            bounds: cell.quad,
            tables: Vec::new(),
            stated: Some(cell),
        });
        Grid {
            source: Source::Stated(table.summary.as_deref()),
            rows: table.rows,
            columns: table.columns,
            right_to_left: right_to_left(&table.cells),
            bounds: table.quad,
            cells: cells.collect(),
            warnings: &table.warnings,
            sparse: sparse_grid(table.rows, table.columns, table.cells.len()),
        }
    }

    /// The table alone, as `format` has one.
    fn write(&self, format: TableFormat, out: &mut String) {
        match format {
            // A table of no column has no field to write.
            TableFormat::Csv | TableFormat::Markdown if self.columns == 0 => {}
            TableFormat::Csv => {
                for fields in self.fields() {
                    csv_record(out, &fields);
                }
            }
            TableFormat::Markdown => self.pipe_table(out),
            TableFormat::Json => {
                out.push('{');
                self.json(out);
                out.push_str("}\n");
            }
            TableFormat::Html => {
                self.html(out, false);
                out.push('\n');
            }
        }
    }

    /// Each row as its fields: an empty one for each slot before a cell and
    /// after the last, but in a sparse grid, whose rows are their own cells.
    /// A cell the file's arithmetic leaves no column is a further field at
    /// the end of its row.
    fn fields(&self) -> impl Iterator<Item = Vec<&str>> + '_ {
        let mut cells = self.cells.iter().peekable();
        (0..self.rows).map(move |row| {
            let mut fields: Vec<&str> = Vec::new();
            while let Some(cell) = cells.next_if(|cell| cell.row <= row) {
                if !self.sparse {
                    fields.resize(fields.len().max(cell.column.min(self.columns)), "");
                }
                fields.push(&cell.text);
            }
            if !self.sparse {
                fields.resize(fields.len().max(self.columns), "");
            }
            fields
        })
    }
}

// ---------------------------------------------------------------------------
// CSV
// ---------------------------------------------------------------------------

/// One record of RFC 4180. A record of one empty field, or of none, is `""`,
/// so that no record is an empty line, which many a reader passes over.
fn csv_record(out: &mut String, fields: &[&str]) {
    if fields.iter().all(|field| field.is_empty()) && fields.len() < 2 {
        out.push_str("\"\"");
    }
    for (at, field) in fields.iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        csv_field(out, field);
    }
    out.push_str("\r\n");
}

/// One field: in quotes, its own doubled, where it holds a quote, a comma, a
/// carriage return or a line feed (§2, rules 6 and 7), or a space at either
/// end, which is the field's own (rule 4) and which a reader may trim from one
/// with no quotes. A control character the format has no place for is U+FFFD.
fn csv_field(out: &mut String, field: &str) {
    let quoted = field.contains(['"', ',', '\r', '\n'])
        || field.starts_with(char::is_whitespace)
        || field.ends_with(char::is_whitespace);
    if quoted {
        out.push('"');
    }
    for c in field.chars() {
        match c {
            '"' => out.push_str("\"\""),
            c => out.push(carried(c)),
        }
    }
    if quoted {
        out.push('"');
    }
}

/// `c`, or U+FFFD for a control character a text format has no place for: any
/// but a tab, a line feed and a carriage return.
fn carried(c: char) -> char {
    if c.is_control() && !matches!(c, '\t' | '\n' | '\r') {
        '\u{FFFD}'
    } else {
        c
    }
}

// ---------------------------------------------------------------------------
// Markdown
// ---------------------------------------------------------------------------

impl Grid<'_> {
    fn pipe_table(&self, out: &mut String) {
        // Every row of a pipe table is read to the width of its first, so that
        // one is as wide as the widest.
        let width = self.fields().map(|fields| fields.len()).max().unwrap_or(0);
        for (at, mut fields) in self.fields().enumerate() {
            if at == 0 {
                fields.resize(width, "");
            }
            pipe_row(out, &fields);
            if at == 0 {
                out.push('|');
                for _ in 0..width {
                    out.push_str(" --- |");
                }
                out.push('\n');
            }
        }
    }
}

fn pipe_row(out: &mut String, fields: &[&str]) {
    out.push('|');
    for field in fields {
        out.push(' ');
        pipe_cell(out, field);
        out.push_str(" |");
    }
    out.push('\n');
}

/// The text of one cell, on one line: each of its own lines but the last ended
/// by `<br>`, its white space at either end left out and a tab a space, as a
/// pipe table reads them, and a backslash before each character that would
/// open or close something (CommonMark §2.4, §6; GFM §4.10, §6.5): `\`, a
/// backtick, `*`, `_`, `[`, `]`, `<`, `&`, `~` and the pipe itself.
fn pipe_cell(out: &mut String, text: &str) {
    for (at, line) in lines(text).enumerate() {
        if at > 0 {
            out.push_str("<br>");
        }
        for c in line.trim_matches([' ', '\t']).chars() {
            match c {
                '\t' => out.push(' '),
                '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '&' | '~' | '|' => {
                    out.push('\\');
                    out.push(c);
                }
                c => out.push(carried(c)),
            }
        }
    }
}

/// The lines of `text`, each ended by a line feed, by a carriage return, or by
/// the two together.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let text = rest?;
        let end = text.find(['\n', '\r']);
        let (line, after) = end.map_or((text, None), |at| {
            let (line, after) = text.split_at(at);
            let after = after.strip_prefix("\r\n");
            (line, after.or_else(|| text.get(at + 1..)))
        });
        rest = after;
        Some(line)
    })
}

// ---------------------------------------------------------------------------
// JSON
// ---------------------------------------------------------------------------

impl Grid<'_> {
    /// The members of the table's object, with no brace round them.
    fn json(&self, out: &mut String) {
        match self.source {
            Source::Stated(summary) => {
                out.push_str("\"source\":\"stated\"");
                if let Some(summary) = summary {
                    out.push_str(",\"summary\":");
                    json_string(out, summary);
                }
            }
            Source::Inferred(evidence, header) => {
                let (evidence, header) = (evidence_name(evidence), header_name(header));
                let _ = write!(
                    out,
                    "\"source\":\"inferred\",\"evidence\":\"{evidence}\",\"header_evidence\":\"{header}\""
                );
            }
        }
        let _ = write!(
            out,
            ",\"rows\":{},\"columns\":{},\"rtl\":{},\"bbox\":",
            self.rows, self.columns, self.right_to_left
        );
        json_quad(out, self.bounds);
        json_list(out, "cells", &self.cells, |out, cell| cell.json(out));
        json_list(out, "warnings", self.warnings, json_warning);
    }
}

/// A table of a document: its place on its page, what it is, and what each page
/// holds of it.
fn json_document_table(out: &mut String, table: &DocumentTable) {
    let _ = write!(out, "{{\"table\":{},", table.index);
    Grid::of(&table.grid).json(out);
    json_list(out, "parts", &table.parts, json_part);
    out.push('}');
}

fn json_part(out: &mut String, part: &TablePart) {
    let _ = write!(
        out,
        "{{\"page\":{},\"rows\":[{},{}],\"bbox\":",
        part.page, part.rows.start, part.rows.end
    );
    json_quad(out, part.bounds);
    // Every slot of an inferred grid is a cell's, so the lowest of the cells
    // left out says how many rows were.
    let below = |cell: &InferredCell| cell.row.saturating_add(cell.row_span);
    let rows = part.repeated.iter().map(below).max().unwrap_or(0);
    let _ = write!(out, ",\"repeated\":{rows}}}");
}

impl Placed<'_> {
    fn json(&self, out: &mut String) {
        let _ = write!(
            out,
            "{{\"row\":{},\"column\":{},\"row_span\":{},\"col_span\":{},\"text\":",
            self.row, self.column, self.row_span, self.col_span
        );
        json_string(out, &self.text);
        out.push_str(",\"bbox\":");
        json_quad(out, self.bounds);
        if let Some(cell) = self.stated {
            let _ = write!(out, ",\"header\":{}", cell.header);
            if let Some(scope) = cell.scope {
                let scope = match scope {
                    TableScope::Row => "row",
                    TableScope::Column => "column",
                    TableScope::Both => "both",
                };
                let _ = write!(out, ",\"scope\":\"{scope}\"");
            }
            if let Some(id) = &cell.id {
                out.push_str(",\"id\":");
                json_bytes(out, id);
            }
            if !cell.headers.is_empty() {
                json_list(out, "headers", &cell.headers, |out, id| json_bytes(out, id));
            }
        }
        if !self.tables.is_empty() {
            let mut counted = Counted::new(&self.text);
            json_list(out, "tables", &self.tables, |out, (place, table)| {
                let (start, end) = (counted.to(place.start), counted.to(place.end));
                let _ = write!(out, "{{\"at\":[{start},{end}],");
                Grid::of_inferred(table).json(out);
                out.push('}');
            });
        }
        out.push('}');
    }
}

/// How many characters of a text stand before a byte of it, asked in ascending
/// order.
struct Counted<'a> {
    text: &'a str,
    at: usize,
    chars: usize,
}

impl Counted<'_> {
    fn new(text: &str) -> Counted<'_> {
        Counted {
            text,
            at: 0,
            chars: 0,
        }
    }

    fn to(&mut self, at: usize) -> usize {
        let passed = self.text.get(self.at..at).unwrap_or_default();
        self.chars += passed.chars().count();
        self.at = at;
        self.chars
    }
}

/// A further member of an object, `,"name":[…]`, an item at a time.
fn json_list<T>(out: &mut String, name: &str, items: &[T], mut write: impl FnMut(&mut String, &T)) {
    let _ = write!(out, ",\"{name}\":[");
    for (at, item) in items.iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        write(out, item);
    }
    out.push(']');
}

/// The box around `quad`, or `null` for none and for one with no finite place.
fn json_quad(out: &mut String, quad: Option<Quad>) {
    json_bbox(out, quad.filter(Quad::is_finite).map(|quad| quad.bounds()));
}

/// A byte string of the file's as a string of the characters of those codes.
fn json_bytes(out: &mut String, bytes: &[u8]) {
    let text: String = bytes.iter().copied().map(char::from).collect();
    json_string(out, &text);
}

fn evidence_name(evidence: TableEvidence) -> &'static str {
    match evidence {
        TableEvidence::Ruled => "ruled",
        TableEvidence::Aligned => "aligned",
    }
}

fn header_name(header: HeaderEvidence) -> &'static str {
    match header {
        HeaderEvidence::None => "none",
        HeaderEvidence::FillBeneath => "fill-beneath",
        HeaderEvidence::RuleBeneath => "rule-beneath",
        HeaderEvidence::FirstRow => "first-row",
    }
}

/// A warning as an object: its `kind`, its name in lower case with hyphens, and
/// its numbers by theirs.
fn json_warning(out: &mut String, warning: &TableWarning) {
    let (kind, numbers): (&str, &[(&str, usize)]) = match *warning {
        TableWarning::SpanInconsistent { row, column } => {
            ("span-inconsistent", &[("row", row), ("column", column)])
        }
        TableWarning::RaggedRows {
            row,
            width,
            columns,
        } => (
            "ragged-rows",
            &[("row", row), ("width", width), ("columns", columns)],
        ),
        TableWarning::SparseGrid { rows, columns } => {
            ("sparse-grid", &[("rows", rows), ("columns", columns)])
        }
        TableWarning::TooManyRules { drawn } => ("too-many-rules", &[("drawn", drawn)]),
        TableWarning::TooManyFills { drawn } => ("too-many-fills", &[("drawn", drawn)]),
        TableWarning::ClipNotRectangular { rules } => ("clip-not-rectangular", &[("rules", rules)]),
        TableWarning::TextCrossesRule { chars } => ("text-crosses-rule", &[("chars", chars)]),
        TableWarning::MayContinue => ("may-continue", &[]),
        TableWarning::NestedLattice => ("nested-lattice", &[]),
        TableWarning::SpanNotRectangular { row, column } => {
            ("span-not-rectangular", &[("row", row), ("column", column)])
        }
        TableWarning::NoRules => ("no-rules", &[]),
        TableWarning::TreePresent => ("tree-present", &[]),
        TableWarning::LatticesCross { lattices } => ("lattices-cross", &[("lattices", lattices)]),
    };
    let _ = write!(out, "{{\"kind\":\"{kind}\"");
    for (name, number) in numbers {
        let _ = write!(out, ",\"{name}\":{number}");
    }
    out.push('}');
}

// ---------------------------------------------------------------------------
// HTML
// ---------------------------------------------------------------------------

/// The most columns and the most rows an HTML cell spans: a parser reads a
/// larger `colspan` or `rowspan` as these (HTML, 4.9.11).
const HTML_COLUMNS: usize = 1_000;
const HTML_ROWS: usize = 65_534;

/// A cell as HTML has it, or a part of one that spans more than a cell may: its
/// first part holds what the cell does, and the others hold its place, empty.
pub(crate) struct HtmlCell<C> {
    pub(crate) row: usize,
    pub(crate) column: usize,
    pub(crate) row_span: usize,
    pub(crate) col_span: usize,
    pub(crate) held: Option<C>,
}

/// `cells` as HTML has them, row by row, each no further than the table of `rows` and
/// `columns`: a span the file runs past it would widen the table for a reader. The
/// spans of a `sparse` grid have no bound but the file's arithmetic, so what is past
/// the most a cell may span is not written.
pub(crate) fn html_cells<C>(
    cells: impl ExactSizeIterator<Item = HtmlCell<C>>,
    rows: usize,
    columns: usize,
    sparse: bool,
) -> Vec<HtmlCell<C>> {
    let count = cells.len();
    let mut out = Vec::with_capacity(count);
    for mut cell in cells {
        let room = |of: usize, from: usize| of.saturating_sub(from).max(1);
        let mut high = cell.row_span.clamp(1, room(rows, cell.row));
        let mut wide = cell.col_span.clamp(1, room(columns, cell.column));
        if sparse {
            (high, wide) = (high.min(HTML_ROWS), wide.min(HTML_COLUMNS));
        }
        for down in (0..high).step_by(HTML_ROWS) {
            for along in (0..wide).step_by(HTML_COLUMNS) {
                out.push(HtmlCell {
                    row: cell.row + down,
                    column: cell.column + along,
                    row_span: (high - down).min(HTML_ROWS),
                    col_span: (wide - along).min(HTML_COLUMNS),
                    held: cell.held.take(),
                });
            }
        }
    }
    if out.len() > count {
        crate::sort::by_key(&mut out, |cell| (cell.row, cell.column));
    }
    out
}

impl<C> HtmlCell<C> {
    /// Writes the start of the cell's own start tag: its `name`, and its spans.
    pub(crate) fn open(&self, name: &str, out: &mut String) {
        let _ = write!(out, "<{name}");
        for (span, count) in [("rowspan", self.row_span), ("colspan", self.col_span)] {
            if count > 1 {
                let _ = write!(out, " {span}=\"{count}\"");
            }
        }
    }
}

impl Grid<'_> {
    /// The table's element, inside text that is right to left where `around`
    /// says so.
    fn html(&self, out: &mut String, around: bool) {
        match self.source {
            Source::Stated(summary) => {
                out.push_str("<table data-source=\"stated\"");
                if let Some(summary) = summary {
                    out.push_str(" data-summary=\"");
                    html_escape(out, summary);
                    out.push('"');
                }
            }
            Source::Inferred(evidence, header) => {
                let (evidence, header) = (evidence_name(evidence), header_name(header));
                let _ = write!(
                    out,
                    "<table data-source=\"inferred\" data-evidence=\"{evidence}\" \
                     data-header-evidence=\"{header}\""
                );
            }
        }
        if self.right_to_left != around {
            let direction = if self.right_to_left { "rtl" } else { "ltr" };
            let _ = write!(out, " dir=\"{direction}\"");
        }
        out.push_str(">\n");
        let mut cells = self.html_cells().into_iter().peekable();
        for row in 0..self.rows {
            out.push_str("<tr>");
            while let Some(cell) = cells.next_if(|cell| cell.row <= row) {
                cell.write(out, self.right_to_left);
            }
            out.push_str("</tr>\n");
        }
        out.push_str("</table>");
    }

    fn html_cells(&self) -> Vec<HtmlCell<&Placed<'_>>> {
        let cells = self.cells.iter().map(|cell| HtmlCell {
            row: cell.row,
            column: cell.column,
            row_span: cell.row_span,
            col_span: cell.col_span,
            held: Some(cell),
        });
        html_cells(cells, self.rows, self.columns, self.sparse)
    }
}

impl HtmlCell<&Placed<'_>> {
    fn write(&self, out: &mut String, right_to_left: bool) {
        let stated = self.held.and_then(|cell| cell.stated);
        let header = stated.filter(|cell| cell.header);
        let name = if header.is_some() { "th" } else { "td" };
        self.open(name, out);
        match header.and_then(|cell| cell.scope) {
            Some(TableScope::Row) => out.push_str(" scope=\"row\""),
            Some(TableScope::Column) => out.push_str(" scope=\"col\""),
            // HTML has no word for both, and its default is the cell's place.
            Some(TableScope::Both) | None => {}
        }
        out.push('>');
        if let Some(cell) = self.held {
            let mut from = 0;
            for (place, table) in &cell.tables {
                html_lines(out, cell.beside(from..place.start));
                Grid::of_inferred(table).html(out, right_to_left);
                from = place.end;
            }
            html_lines(out, cell.beside(from..cell.text.len()));
        }
        let _ = write!(out, "</{name}>");
    }
}

impl Placed<'_> {
    /// What of the text stands between two of the cell's tables, or between one
    /// and an end of the cell, without the line's end that parts it from each.
    fn beside(&self, range: Range<usize>) -> &str {
        let (first, last) = (range.start == 0, range.end == self.text.len());
        let text = self.text.get(range).unwrap_or_default();
        let text = text.strip_prefix('\n').filter(|_| !first).unwrap_or(text);
        text.strip_suffix('\n').filter(|_| !last).unwrap_or(text)
    }
}

/// `text` with each of its lines but the last ended by `<br>`.
fn html_lines(out: &mut String, text: &str) {
    for (at, line) in lines(text).enumerate() {
        if at > 0 {
            out.push_str("<br>");
        }
        html_escape(out, line);
    }
}

#[cfg(test)]
mod tests {
    use super::{csv_record, json_warning, lines, pipe_row, Grid, TableFormat, TableWarning};
    use crate::tables::{StatedCell, StatedTable};

    fn record(fields: &[&str]) -> String {
        let mut out = String::new();
        csv_record(&mut out, fields);
        out
    }

    fn row(fields: &[&str]) -> String {
        let mut out = String::new();
        pipe_row(&mut out, fields);
        out
    }

    /// A field is quoted where a reader would lose or cut it bare, and only
    /// there; a control character neither format can carry is U+FFFD.
    #[test]
    fn a_field_is_quoted_where_it_must_be() {
        assert_eq!(record(&["a", "b c", ""]), "a,b c,\r\n");
        assert_eq!(record(&["a\"b", "c,d"]), "\"a\"\"b\",\"c,d\"\r\n");
        assert_eq!(record(&["a\n\nb", "c\rd"]), "\"a\n\nb\",\"c\rd\"\r\n");
        assert_eq!(record(&[" a", "b "]), "\" a\",\"b \"\r\n");
        assert_eq!(record(&["\u{0}\ta\u{1b}"]), "\u{FFFD}\ta\u{FFFD}\r\n");
        assert_eq!(record(&[""]), "\"\"\r\n");
        assert_eq!(record(&[]), "\"\"\r\n");
        assert_eq!(record(&["", ""]), ",\r\n");
    }

    /// A text's lines are ended by a line feed, a carriage return, or the two
    /// together, and one that ends with one has an empty line after it.
    #[test]
    fn a_line_is_ended_three_ways() {
        let read = |text| lines(text).collect::<Vec<_>>();
        assert_eq!(read(""), [""]);
        assert_eq!(read("a"), ["a"]);
        assert_eq!(read("a\nb\rc\r\nd"), ["a", "b", "c", "d"]);
        assert_eq!(read("\n\r\r\n\u{e9}\n"), ["", "", "", "\u{e9}", ""]);
    }

    /// A warning is written under its own name, in lower case with hyphens, and
    /// its numbers under theirs.
    #[test]
    fn a_warning_is_written_by_its_name() {
        let every = [
            TableWarning::SpanInconsistent { row: 1, column: 2 },
            TableWarning::RaggedRows {
                row: 3,
                width: 4,
                columns: 5,
            },
            TableWarning::SparseGrid {
                rows: 6,
                columns: 7,
            },
            TableWarning::TooManyRules { drawn: 8 },
            TableWarning::TooManyFills { drawn: 9 },
            TableWarning::ClipNotRectangular { rules: 10 },
            TableWarning::TextCrossesRule { chars: 11 },
            TableWarning::MayContinue,
            TableWarning::NestedLattice,
            TableWarning::SpanNotRectangular {
                row: 12,
                column: 13,
            },
            TableWarning::NoRules,
            TableWarning::TreePresent,
            TableWarning::LatticesCross { lattices: 14 },
        ];
        for warning in every {
            // `RaggedRows { row: 3, width: 4, columns: 5 }`
            let debug = format!("{warning:?}").replace([' ', '}'], "");
            let (name, numbers) = debug.split_once('{').unwrap_or((&debug, ""));
            let mut kind = String::new();
            for c in name.chars() {
                if c.is_ascii_uppercase() && !kind.is_empty() {
                    kind.push('-');
                }
                kind.push(c.to_ascii_lowercase());
            }
            let mut expected = format!("{{\"kind\":\"{kind}\"");
            for number in numbers.split(',').filter(|number| !number.is_empty()) {
                let (name, number) = number.split_once(':').expect("a name and a number");
                expected.push_str(&format!(",\"{name}\":{number}"));
            }
            expected.push('}');
            let mut written = String::new();
            json_warning(&mut written, &warning);
            assert_eq!(written, expected);
        }
    }

    /// A stated table of `rows` by `columns` holding `cells`: each its row, its
    /// column, its spans and its text.
    fn stated(
        (rows, columns): (usize, usize),
        cells: impl IntoIterator<Item = (usize, usize, usize, usize, &'static str)>,
    ) -> StatedTable {
        let cells = cells
            .into_iter()
            .map(|(row, column, row_span, col_span, text)| StatedCell {
                row,
                column,
                row_span,
                col_span,
                header: false,
                scope: None,
                headers: Vec::new(),
                id: None,
                text: text.to_string(),
                chars: Vec::new(),
                line_starts: Vec::new(),
                quad: None,
            });
        StatedTable {
            element: None,
            rows,
            columns,
            cells: cells.collect(),
            quad: None,
            summary: None,
            warnings: Vec::new(),
        }
    }

    /// A cell that spans more columns or more rows than HTML lets one is
    /// followed by empty ones in the rest of its place, so the cells after it
    /// and under it are read where they are; and no span reaches past the table.
    #[test]
    fn a_span_past_the_most_of_html_is_held_by_empty_cells() {
        let after = (0..2_300).map(|column| (1, column, 1, 1, ""));
        let wide = [
            (0, 0, 9, 2_299, "wide"),
            (0, 2_299, 1, u32::MAX as usize, "a"),
        ];
        let wide = stated((2, 2_300), wide.into_iter().chain(after));
        let written = wide.serialize(TableFormat::Html);
        let first = written.lines().nth(1).expect("a first row");
        assert_eq!(
            first,
            "<tr><td rowspan=\"2\" colspan=\"1000\">wide</td>\
             <td rowspan=\"2\" colspan=\"1000\"></td>\
             <td rowspan=\"2\" colspan=\"299\"></td><td>a</td></tr>"
        );

        let rows = 65_540;
        let singles = (0..rows).map(|row| (row, 1, 1, 1, "s"));
        let tall = std::iter::once((0, 0, rows, 1, "tall")).chain(singles);
        let tall = stated((rows, 2), tall);
        let grid = Grid::of_stated(&tall);
        assert!(!grid.sparse);
        let parts: Vec<_> = grid
            .html_cells()
            .iter()
            .filter(|cell| cell.column == 0)
            .map(|cell| (cell.row, cell.row_span, cell.held.is_some()))
            .collect();
        assert_eq!(parts, [(0, 65_534, true), (65_534, 6, false)]);
        let written = tall.serialize(TableFormat::Html);
        assert_eq!(
            written.lines().nth(65_535),
            Some("<tr><td rowspan=\"6\"></td><td>s</td></tr>")
        );

        // A sparse grid is written in the size of its cells.
        let cells = (0..2_000).map(|row| (row, 0, 1, 1_000_000, "s"));
        let sparse = Grid::of_stated(&stated((2_000, 1_000_000), cells))
            .html_cells()
            .len();
        assert_eq!(sparse, 2_000);
    }

    /// What a file says is text in every format, whatever it spells: markup, a
    /// quote, a control character, a noncharacter.
    #[test]
    fn a_hostile_text_is_text() {
        let hostile = "</td><script>\"'&\\\u{0}\u{1b}\u{FFFE}\u{2028}\r\n|`\n";
        let mut table = stated((1, 1), [(0, 0, 1, 1, hostile)]);
        table.summary = Some("\"><b>&".to_string());
        table.cells[0].id = Some(b"\"\xe9\n".to_vec());
        table.cells[0].headers = vec![b"\\".to_vec(), Vec::new()];
        assert_eq!(
            table.serialize(TableFormat::Html),
            "<table data-source=\"stated\" data-summary=\"&quot;&gt;&lt;b&gt;&amp;\">\n\
             <tr><td>&lt;/td&gt;&lt;script&gt;&quot;&#39;&amp;\\\u{FFFD}\u{FFFD}\u{FFFD}\u{2028}\
             <br>|`<br></td></tr>\n</table>\n"
        );
        assert_eq!(
            table.serialize(TableFormat::Json),
            "{\"source\":\"stated\",\"summary\":\"\\\"><b>&\",\"rows\":1,\"columns\":1,\
             \"rtl\":false,\"bbox\":null,\"cells\":[{\"row\":0,\"column\":0,\"row_span\":1,\
             \"col_span\":1,\"text\":\"</td><script>\\\"'&\\\\\\u0000\\u001b\u{FFFE}\\u2028\
             \\r\\n|`\\n\",\"bbox\":null,\"header\":false,\"id\":\"\\\"\u{e9}\\n\",\
             \"headers\":[\"\\\\\",\"\"]}],\"warnings\":[]}\n"
        );
    }

    /// A cell is on one line of a pipe table whatever ends its own, a carriage
    /// return and a line feed one end between them; the white space at a line's
    /// ends is left out and a tab is a space.
    #[test]
    fn a_pipe_cell_is_one_line() {
        assert_eq!(
            row(&["a\n\nb", "c\r\nd\re"]),
            "| a<br><br>b | c<br>d<br>e |\n"
        );
        assert_eq!(row(&["  a \tb\t\n c", ""]), "| a  b<br>c |  |\n");
        assert_eq!(row(&["\\|", "\u{7}"]), "| \\\\\\| | \u{FFFD} |\n");
    }
}
