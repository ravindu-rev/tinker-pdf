//! A table as Markdown passes it on: an HTML `table` element, and what its cells hold as
//! the elements HTML has for that.
//!
//! An empty line ends what CommonMark passes on (§4.6), and none of it is: a row is a
//! line, and what stands in one has no line's end of its own.

use std::fmt::Write as _;

use tinker_pdf_content::serialize::html_escape;

use super::super::text::collapses;
use super::super::{ExportBlock, ExportCell, ExportFormula, ExportImage, ExportItem, Inline};
use super::inline::{names, reference, tag};
use super::{is_paragraph, numbers, page_start, written};
use crate::tables::export::{html_cells, HtmlCell};
use crate::tables::sparse_grid;

/// The table of `rows` rows and `columns` columns that `cells` make.
pub(super) fn table(cells: &[ExportCell], rows: usize, columns: usize) -> String {
    let sparse = sparse_grid(rows, columns, cells.len());
    let placed = cells.iter().map(|cell| HtmlCell {
        row: cell.row,
        column: cell.column,
        row_span: cell.row_span,
        col_span: cell.col_span,
        held: Some(cell),
    });
    let mut cells = html_cells(placed, rows, columns, sparse)
        .into_iter()
        .peekable();
    let mut out = String::from("<table>\n");
    for row in 0..rows {
        out.push_str("<tr>");
        while let Some(cell) = cells.next_if(|cell| cell.row <= row) {
            let name = match cell.held {
                Some(ExportCell { header: true, .. }) => "th",
                _ => "td",
            };
            cell.open(name, &mut out);
            out.push('>');
            if let Some(cell) = cell.held {
                blocks(&mut out, &cell.blocks);
            }
            let _ = write!(out, "</{name}>");
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</table>");
    out
}

/// Writes what a cell or an item of a list holds, with no `p` round its paragraph where
/// it holds one and nothing but lists after it.
fn blocks(out: &mut String, blocks: &[ExportBlock]) {
    let mut held = written(blocks);
    let alone = held.next().is_some_and(is_paragraph)
        && held.all(|block| matches!(block, ExportBlock::List { .. }));
    for block in written(blocks) {
        match block {
            ExportBlock::PageStart { page } => out.push_str(&page_start(*page)),
            ExportBlock::Heading { level, content, .. } => {
                let level = (*level).clamp(1, 6);
                let _ = write!(out, "<h{level}>");
                parts(out, content, false);
                let _ = write!(out, "</h{level}>");
            }
            ExportBlock::Paragraph { content, .. } => {
                paragraph(out, alone, |out| parts(out, content, false));
            }
            ExportBlock::Image { image, .. } => paragraph(out, alone, |out| picture(out, image)),
            ExportBlock::Formula { formula, .. } => {
                paragraph(out, alone, |out| element(out, formula));
            }
            ExportBlock::List {
                ordered,
                start,
                items,
                ..
            } => list(out, *ordered, *start, items),
            ExportBlock::Table {
                cells,
                rows,
                columns,
                ..
            } => out.push_str(&table(cells, *rows, *columns)),
        }
    }
}

fn paragraph(out: &mut String, alone: bool, said: impl FnOnce(&mut String)) {
    if alone {
        return said(out);
    }
    out.push_str("<p>");
    said(out);
    out.push_str("</p>");
}

fn list(out: &mut String, ordered: bool, start: i32, items: &[ExportItem]) {
    let name = if ordered { "ol" } else { "ul" };
    let mut next = numbers(start, items).next().unwrap_or(start);
    let _ = write!(out, "<{name}");
    if ordered && next != 1 {
        let _ = write!(out, " start=\"{next}\"");
    }
    out.push('>');
    for (item, number) in items.iter().zip(numbers(start, items)) {
        out.push_str("<li");
        if ordered && number != next {
            let _ = write!(out, " value=\"{number}\"");
        }
        next = number.saturating_add(1);
        out.push('>');
        blocks(out, &item.blocks);
        out.push_str("</li>");
    }
    let _ = write!(out, "</{name}>");
}

/// Writes what a block says, where `linked` says that it is in a link, in which none is.
fn parts(out: &mut String, content: &[Inline], linked: bool) {
    for part in content {
        match part {
            Inline::Text(text) => html_escape(out, &one_line(text)),
            Inline::Image(image) => picture(out, image),
            Inline::Formula(formula) => element(out, formula),
            Inline::Emphasis {
                strong,
                emphasis,
                content,
            } => {
                out.push_str(tag(*strong, *emphasis, true));
                parts(out, content, linked);
                out.push_str(tag(*strong, *emphasis, false));
            }
            Inline::Link { target, content } if !linked => {
                out.push_str("<a href=\"");
                html_escape(out, &reference(target));
                out.push_str("\">");
                parts(out, content, true);
                out.push_str("</a>");
            }
            Inline::Link { content, .. } => parts(out, content, linked),
        }
    }
}

fn picture(out: &mut String, image: &ExportImage) {
    let words = one_line(image.alt.as_deref().unwrap_or_default());
    let mut words = words.trim_matches(' ');
    for name in names(image) {
        let _ = write!(out, "<img src=\"{name}\" alt=\"");
        html_escape(out, std::mem::take(&mut words));
        out.push_str("\" />");
    }
}

fn element(out: &mut String, formula: &ExportFormula) {
    if let Some(markup) = formula.zone.mathml() {
        out.push_str(&one_line(&markup));
    }
}

/// `text` with one space for each run of white space, a line's end among it.
fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if !collapses(c) {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out
}
