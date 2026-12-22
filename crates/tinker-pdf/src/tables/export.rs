//! Tables written out: a grid as CSV or a Markdown pipe table
//! (`docs/design/table-reconstruction.md`, "Exports").
//!
//! One rule for every format: a cell's text is its lines
//! ([`InferredCell::plain_text`]), and a format with no spans holds it in the
//! first slot the cell covers — its top row, its first column in the table's
//! direction — with the cell's other slots empty, so every row has the
//! table's columns and no text is written twice.
//!
//! # The size of what is written
//!
//! A table inferred from a page has at most
//! [`LATTICE_TEXT_SHARE`](super::LATTICE_TEXT_SHARE) slots for each character
//! of its text. A stated one has the file's arithmetic: a row of tall cells
//! over a column of single ones is a square of empty slots, so past
//! [`MAX_TABLE_SLOTS`](super::MAX_TABLE_SLOTS) such a table is written in the
//! size of its cells ([`TableWarning::SparseGrid`](super::TableWarning)).

use std::ops::Range;

use tinker_pdf_content::TextChar;

use super::{sparse_grid, InferredCell, InferredTable, StatedCell, StatedTable};

/// The form a table is written out in ([`InferredTable::serialize`],
/// [`StatedTable::serialize`]).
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
}

impl InferredTable {
    /// This table alone, written out in `format`.
    #[must_use]
    pub fn serialize(&self, format: TableFormat) -> String {
        Grid::of_inferred(self).write(format)
    }
}

impl StatedTable {
    /// This table alone, written out in `format`. One that is a
    /// [`TableWarning::SparseGrid`](super::TableWarning) has each row's own
    /// cells alone in a format with no spans.
    #[must_use]
    pub fn serialize(&self, format: TableFormat) -> String {
        Grid::of_stated(self).write(format)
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
        let lines = |range| in_lines(&self.chars, &self.line_starts, range);
        if self.tables.is_empty() {
            return lines(0..self.chars.len());
        }
        let mut out = String::new();
        let mut from = 0;
        for nested in &self.tables {
            further(&mut out, &lines(from..nested.chars.start));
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
                further(&mut out, &line);
            }
            from = nested.chars.end;
        }
        further(&mut out, &lines(from..self.chars.len()));
        out
    }
}

/// Adds `text` to `out` as further lines, where it has more than white space.
fn further(out: &mut String, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(text);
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
    let (dx, dy) = (a.quad.lr.0 - a.quad.ll.0, a.quad.lr.1 - a.quad.ll.1);
    let length = (dx * dx + dy * dy).sqrt();
    // A glyph of no width runs along nothing: the page's own axis.
    let (ux, uy) = if length > 0.0 && length.is_finite() {
        (dx / length, dy / length)
    } else {
        (1.0, 0.0)
    };
    let across = (b.origin.0 - a.origin.0) * uy - (b.origin.1 - a.origin.1) * ux;
    across.abs() <= a.size.min(b.size) / 2.0
}

/// A table as an export reads it: its size, and its cells row by row, each
/// row's by column.
struct Grid {
    rows: usize,
    columns: usize,
    cells: Vec<Placed>,
    /// Whether the slots no cell starts in are left out ([`sparse_grid`]).
    sparse: bool,
}

/// One cell of a [`Grid`]: where it starts, and its text in lines.
struct Placed {
    row: usize,
    column: usize,
    text: String,
}

impl Grid {
    fn of_inferred(table: &InferredTable) -> Grid {
        Grid {
            rows: table.rows,
            columns: table.columns,
            cells: table
                .cells
                .iter()
                .map(|cell| Placed {
                    row: cell.row,
                    column: cell.column,
                    text: cell.plain_text(),
                })
                .collect(),
            sparse: false,
        }
    }

    fn of_stated(table: &StatedTable) -> Grid {
        Grid {
            rows: table.rows,
            columns: table.columns,
            cells: table
                .cells
                .iter()
                .map(|cell| Placed {
                    row: cell.row,
                    column: cell.column,
                    text: cell.plain_text(),
                })
                .collect(),
            sparse: sparse_grid(table.rows, table.columns, table.cells.len()),
        }
    }

    fn write(&self, format: TableFormat) -> String {
        let mut out = String::new();
        // A table of no column has no field to write.
        if self.columns == 0 {
            return out;
        }
        match format {
            TableFormat::Csv => {
                for fields in self.fields() {
                    csv_record(&mut out, &fields);
                }
            }
            TableFormat::Markdown => {
                // Every row of a pipe table is read to the width of its first,
                // so that one is as wide as the widest.
                let width = self.fields().map(|fields| fields.len()).max().unwrap_or(0);
                for (at, mut fields) in self.fields().enumerate() {
                    if at == 0 {
                        fields.resize(width, "");
                    }
                    pipe_row(&mut out, &fields);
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
        out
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
    // A carriage return and a line feed end one line between them.
    let text = text.replace("\r\n", "\n");
    let mut first = true;
    for line in text.split(['\n', '\r']) {
        if !first {
            out.push_str("<br>");
        }
        first = false;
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

#[cfg(test)]
mod tests {
    use super::{csv_record, pipe_row};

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
