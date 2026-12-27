//! An export written as Markdown: CommonMark 0.31.2, with a table in the HTML that
//! CommonMark passes on, having no syntax of its own for one
//! (`docs/design/markdown-export.md`, "Writing CommonMark").
//!
//! The blocks are written one after another here, each line of one behind the columns
//! of the list items it is in; what a block says by [`inline`], and a table by
//! [`html`]. What the writer has to know of a reader — what a line would open, where a
//! run of asterisks may stand — it asks this engine's own ([`crate::markdown`]), so
//! that what is written is read back as what it was.

use tinker_pdf_content::serialize::html_char;

use super::text::collapses;
use super::{Export, ExportBlock, ExportItem, Inline};

mod html;
mod inline;

pub(super) use inline::destination;

/// The greatest number an item of a list is written with: the nine digits a marker may
/// have (CommonMark §5.2), and it has no sign.
const MAX_NUMBER: i32 = 999_999_999;

impl Export {
    /// The export as Markdown: CommonMark 0.31.2, which
    /// [`crate::markdown::to_html`], as any reader of it, reads back to the same
    /// headings, paragraphs, lists and tables.
    ///
    /// An empty line stands between two blocks, and a paragraph is one line. A list is
    /// `-` items or `1.` items, each with its own number, with no empty line between them
    /// where each holds one paragraph and no more than lists under it. A table is an HTML
    /// `<table>`, a row a line, for CommonMark has none, and its cells may span and hold
    /// what any other block does. Where a page starts, `<div id="page-5"></div>` stands, 1
    /// the first page: on a line of its own but in a table, where it is in the cell the
    /// page starts in. A link to a page leads there.
    ///
    /// An image is `![its words](p0005-000)`, its page from 1 and its place among
    /// [`Page::images`](crate::Page::images) from 0, one for each image a figure names,
    /// and with nothing between the parentheses for a figure that names none. A formula is
    /// its `<math>` element ([`MathZone::mathml`](crate::MathZone::mathml)). What is
    /// emphasised stands between asterisks, and between `<em>` or `<strong>` and its end
    /// where they would not be read as that, as where a letter touches the outside of
    /// a mark and a parenthesis its inside. A character that would be read as Markdown has a
    /// backslash before it, so that what the document says is what is read.
    ///
    /// ```
    /// # let markup = r#"<!DOCTYPE html><html lang="en"><body><h1>Rates</h1>
    /// # <p>Water is <b>31.20</b>, by <a href="https://a.example/">the board</a>.</p>
    /// # <h2>Appeals</h2><ol><li>Write to the office.</li><li>Wait for an answer.</li></ol>
    /// # <table><tr><th>Item</th><th>Rate</th></tr><tr><td>Water</td><td>31.20</td></tr></table>
    /// # </body></html>"#;
    /// # let document = tinker_pdf::Document::open(markup.as_bytes())?;
    /// use tinker_pdf::export::ExportOptions;
    ///
    /// let markdown = document.export(&ExportOptions::default()).markdown();
    /// assert!(
    ///     markdown.contains("\n## Appeals\n\n1. Write to the office.\n2. Wait for an answer.\n")
    /// );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn markdown(&self) -> String {
        let mut out = write(&self.blocks);
        if !out.is_empty() {
            out.push('\n');
        }
        out
    }
}

/// `blocks` as Markdown, but for the end of the last line.
pub(super) fn write(blocks: &[ExportBlock]) -> String {
    let mut writer = Writer::default();
    writer.blocks(blocks, false);
    writer.out
}

/// What the page `page`, from 0, is known by in what is written.
fn page_name(page: u32) -> String {
    format!("page-{}", u64::from(page) + 1)
}

/// What stands where the page `page` starts: an element that draws nothing.
fn page_start(page: u32) -> String {
    format!("<div id=\"{}\"></div>", page_name(page))
}

/// Those of `blocks` that anything is written for: a paragraph that says nothing and a
/// list of no item are not.
pub(super) fn written(blocks: &[ExportBlock]) -> impl Iterator<Item = &ExportBlock> {
    blocks.iter().filter(|block| match block {
        ExportBlock::Paragraph { content, .. } => content.iter().any(says),
        ExportBlock::Formula { formula, .. } => formula.zone.tree.is_some(),
        ExportBlock::List { items, .. } => !items.is_empty(),
        _ => true,
    })
}

/// Whether `part` says anything but white space.
fn says(part: &Inline) -> bool {
    match part {
        Inline::Text(text) => !text.chars().all(collapses),
        Inline::Emphasis { content, .. } | Inline::Link { content, .. } => content.iter().any(says),
        Inline::Formula(formula) => formula.zone.tree.is_some(),
        Inline::Image(_) => true,
    }
}

/// `text` with one space for each run of white space, a line's end among it, and U+FFFD
/// for what HTML has no place for.
pub(super) fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if !collapses(c) {
            out.push(if html_char(c) { c } else { '\u{FFFD}' });
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out
}

/// Whether `block` is written as a paragraph.
fn is_paragraph(block: &ExportBlock) -> bool {
    matches!(
        block,
        ExportBlock::Paragraph { .. } | ExportBlock::Image { .. } | ExportBlock::Formula { .. }
    )
}

/// The number of each of `items`, the first of which is `start`'s where it has none of
/// its own.
pub(super) fn numbers(start: i32, items: &[ExportItem]) -> impl Iterator<Item = i32> + '_ {
    items.iter().scan(start, |next, item| {
        let own = item.value.unwrap_or(*next);
        *next = own.saturating_add(1);
        Some(own)
    })
}

/// Whether `items` stand with no empty line between them, nor between what each holds:
/// one paragraph, or none, and lists after it.
fn is_tight(items: &[ExportItem]) -> bool {
    items.iter().all(|item| {
        let mut held = written(&item.blocks);
        held.next()
            .is_none_or(|first| is_paragraph(first) && held.all(goes_under_a_paragraph))
    })
}

/// Whether `block` is a list that is read as one on the line under a paragraph's: one
/// whose first item is not empty and has no other number than 1 (CommonMark §5.2).
fn goes_under_a_paragraph(block: &ExportBlock) -> bool {
    let ExportBlock::List {
        ordered,
        start,
        items,
        ..
    } = block
    else {
        return false;
    };
    let holds = |item: &ExportItem| written(&item.blocks).next().is_some();
    items.first().is_some_and(holds) && (!ordered || numbers(*start, items).next() == Some(1))
}

/// Blocks as they are written, one after another.
#[derive(Default)]
struct Writer {
    out: String,
    /// How many columns the lines of the item being written are set in by.
    indent: usize,
    /// The end of the marker of the item being written, while its line has nothing
    /// else.
    marker: Option<char>,
}

impl Writer {
    /// Goes to the line that what is written next is on: the next, or the one of a
    /// marker with nothing behind it yet.
    fn line(&mut self) {
        if self.marker.take().is_some() {
            self.out.push(' ');
            return;
        }
        if !self.out.is_empty() {
            self.out.push('\n');
        }
        self.out.extend(std::iter::repeat_n(' ', self.indent));
    }

    /// Writes `blocks`, with an empty line between two unless they stand in a list that
    /// is `tight`.
    fn blocks(&mut self, blocks: &[ExportBlock], tight: bool) {
        let mut begun = false;
        // Whether the block before is a numbered list or another, and whether it has the
        // second of the two markers of its kind.
        let mut list: Option<(bool, bool)> = None;
        for block in written(blocks) {
            if std::mem::replace(&mut begun, true) && !tight {
                self.out.push('\n');
            }
            let before = list.take();
            match block {
                ExportBlock::PageStart { page } => {
                    self.line();
                    self.out.push_str(&page_start(*page));
                }
                ExportBlock::Heading { level, content, .. } => {
                    self.line();
                    let marks = usize::from((*level).clamp(1, 6));
                    self.out.extend(std::iter::repeat_n('#', marks));
                    let text = inline::Line::of(content).heading();
                    if !text.is_empty() {
                        self.out.push(' ');
                        self.out.push_str(&text);
                    }
                }
                ExportBlock::Paragraph { content, .. } => {
                    self.paragraph(inline::Line::of(content));
                }
                ExportBlock::Image { image, .. } => {
                    let mut line = inline::Line::default();
                    line.image(image);
                    self.paragraph(line);
                }
                ExportBlock::Formula { formula, .. } => {
                    let mut line = inline::Line::default();
                    line.formula(formula);
                    self.paragraph(line);
                }
                ExportBlock::List {
                    ordered,
                    start,
                    items,
                    ..
                } => {
                    // Two lists of one marker, one after the other, would be one; and
                    // three hyphens on a line that has nothing else are a break (§4.1).
                    let second = match before {
                        Some((kind, second)) if kind == *ordered => !second,
                        _ => !ordered && self.marker == Some('-'),
                    };
                    self.list(*ordered, second, *start, items);
                    list = Some((*ordered, second));
                }
                ExportBlock::Table {
                    cells,
                    rows,
                    columns,
                    ..
                } => {
                    for line in html::table(cells, *rows, *columns).lines() {
                        self.line();
                        self.out.push_str(line);
                    }
                }
            }
        }
    }

    fn paragraph(&mut self, line: inline::Line) {
        let hyphen = self.marker == Some('-');
        self.line();
        self.out.push_str(&line.paragraph(hyphen));
    }

    /// Writes a list, `second` whether with the second marker of its kind.
    fn list(&mut self, ordered: bool, second: bool, start: i32, items: &[ExportItem]) {
        let tight = is_tight(items);
        for (at, (item, number)) in items.iter().zip(numbers(start, items)).enumerate() {
            let marker = match (ordered, second) {
                (false, false) => "-".to_string(),
                (false, true) => "*".to_string(),
                (true, false) => format!("{}.", number.clamp(0, MAX_NUMBER)),
                (true, true) => format!("{})", number.clamp(0, MAX_NUMBER)),
            };
            if at > 0 && !tight {
                self.out.push('\n');
            }
            self.line();
            self.out.push_str(&marker);
            self.marker = marker.chars().next_back();
            self.indent += marker.len() + 1;
            self.blocks(&item.blocks, tight);
            self.indent -= marker.len() + 1;
            self.marker = None;
        }
    }
}
