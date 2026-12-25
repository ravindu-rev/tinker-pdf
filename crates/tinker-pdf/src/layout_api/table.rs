//! Tables: their rows and cells, and what is said of their columns.

use super::{elements, holders, Block, Element, Head, Length, Step, Style};

/// A table: rows of cells, one below another, in columns.
///
/// ```
/// use tinker_pdf::layout_api::{Align, Cell, Layout, Row, Style, Table};
/// use tinker_pdf::PageBox;
///
/// # fn main() -> Result<(), tinker_pdf::layout_api::LayoutError> {
/// let price = |amount: f64| Cell::new(format!("{amount:.2}")).style(Style::new().align(Align::End));
/// let lines = [("Paper", 4.2), ("Ink", 18.0)];
/// let table = Table::new()
///     .header(Row::new(["What", "Price"]))
///     .rows(lines.map(|(what, amount)| Row::new([what]).cell(price(amount))))
///     .footer(Row::new(["Together"]).cell(price(22.2)));
/// let (builder, _) = Layout::new().add(table).pages(PageBox::new(300.0, 200.0))?;
/// # let document = tinker_pdf::Document::open(builder.finish()).expect("it opens");
/// # let text = document.page(0).expect("a page").text().plain_text();
/// # let read = text.split_whitespace().collect::<String>();
/// # assert_eq!(read, "WhatPricePaper4.20Ink18.00Together22.20");
/// # Ok(())
/// # }
/// ```
///
/// It is as wide as its cells need, a column as wide as the widest of its own, and no
/// wider than what it is in, where its [`Style`] and its [`Column`]s say nothing else
/// (CSS 2.2 §17.5.2). As HTML has it there are two CSS pixels between its cells and one
/// round what is in each, and no lines: a border is of a style, of the table or of its
/// cells, and [`Style::collapsed_borders`] has those of two that meet be one.
///
/// One that is higher than the page has room for goes on to the next between two of its
/// rows, and has its header over them there again and its footer under them. A row is on
/// two pages where it is higher than one, or where a cell over many rows is, and
/// [`Style::keep_with_next`] and the others that say where a page ends are for a [`Row`] and
/// a [`RowGroup`] as for any box.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    element: Element,
    caption: Vec<Step>,
    columns: Element,
    header: Element,
    /// The rows of the groups that are whole.
    groups: Vec<Step>,
    /// The rows after them that are of no group of their own.
    rows: Element,
    footer: Element,
}

impl Table {
    /// One with no rows.
    #[must_use]
    pub fn new() -> Table {
        Table {
            element: Element::new("table"),
            caption: Vec::new(),
            columns: Element::new("colgroup"),
            header: Element::new("thead"),
            groups: Vec::new(),
            rows: Element::new("tbody"),
            footer: Element::new("tfoot"),
        }
        .repeat_header(true)
        .repeat_footer(true)
    }

    /// The same under a caption, which says what the table shows.
    #[must_use]
    pub fn caption(mut self, content: impl Into<Block>) -> Table {
        let mut caption = Element::new("caption");
        caption.inside = content.into().0;
        self.caption = caption.steps();
        self
    }

    /// What it shows and how it is to be read, for who has it read aloud. It is not on
    /// the page.
    #[must_use]
    pub fn summary(mut self, text: &str) -> Table {
        self.element.head.set("summary", text.to_owned());
        self
    }

    /// The same with these columns after those it says something of, from the one its
    /// lines begin with on. A number is how many points wide one is.
    #[must_use]
    pub fn columns<T: Into<Column>>(mut self, columns: impl IntoIterator<Item = T>) -> Table {
        for column in columns {
            self.columns.inside.extend(column.into().element.steps());
        }
        self
    }

    /// The same with a header row, after those it has: each of its cells says what is in
    /// its column, and is set as a header of HTML is, bold and in the middle.
    #[must_use]
    pub fn header(mut self, row: Row) -> Table {
        self.header.inside.extend(headings(row));
        self
    }

    /// Whether its header rows are over the first of its rows on each page that it goes on
    /// to, which they are where nothing is said: `css-tables-3` has them there where they
    /// are no higher than a quarter of the page. The report says of how many pages they are
    /// not, being higher, or a row there being too high to stand under them.
    ///
    /// They are read once, on the first of the pages: on the others they are drawn and no
    /// part of the text.
    #[must_use]
    pub fn repeat_header(mut self, repeat: bool) -> Table {
        self.header.head.style = on_each_page(repeat);
        self
    }

    /// The same with `row` after the rows it has.
    #[must_use]
    pub fn row(mut self, row: Row) -> Table {
        self.rows.inside.extend(row.element.steps());
        self
    }

    /// The same with each of `rows` after the rows it has.
    #[must_use]
    pub fn rows(self, rows: impl IntoIterator<Item = Row>) -> Table {
        rows.into_iter().fold(self, Table::row)
    }

    /// The same with a group of rows that has a style, a class or a name of its own, after
    /// the rows it has.
    #[must_use]
    pub fn group(mut self, group: RowGroup) -> Table {
        self.end_group();
        self.groups.extend(group.element.steps());
        self
    }

    /// The same with a footer row, after those it has: it is below every other row,
    /// whichever is added after it.
    #[must_use]
    pub fn footer(mut self, row: Row) -> Table {
        self.footer.inside.extend(row.element.steps());
        self
    }

    /// Whether its footer rows are under the last of its rows on each page that it goes on
    /// from, as [`Table::repeat_header`] says of the header. They are read on the last.
    #[must_use]
    pub fn repeat_footer(mut self, repeat: bool) -> Table {
        self.footer.head.style = on_each_page(repeat);
        self
    }

    /// Has the rows that are in no group be one.
    fn end_group(&mut self) {
        let rows = std::mem::replace(&mut self.rows, Element::new("tbody"));
        self.groups.extend(some(rows));
    }

    /// The table without the rows of its body, and those, in the groups they are in: with
    /// it whether the next that comes is of the last of them.
    pub(super) fn apart(mut self) -> (Around, Vec<Step>, bool) {
        let goes_on = !self.rows.inside.is_empty();
        self.end_group();
        let mut over = self.caption;
        over.extend(some(self.columns));
        over.extend(some(self.header));
        let around = Around {
            head: self.element.head,
            over,
            under: some(self.footer),
        };
        (around, self.groups, goes_on)
    }
}

/// A table without the rows of its body.
pub(super) struct Around {
    pub(super) head: Head,
    /// What is in it over them: its caption, its columns and its header.
    pub(super) over: Vec<Step>,
    /// And under them, its footer.
    pub(super) under: Vec<Step>,
}

impl Default for Table {
    fn default() -> Table {
        Table::new()
    }
}

/// What asks for a header or a footer on each page (`css-tables-3` §6.2): that no page is to
/// break in it.
fn on_each_page(repeat: bool) -> Style {
    match repeat {
        true => Style::new().keep_together(),
        false => Style::new(),
    }
}

/// The steps of a part of a table, where there is anything in it.
fn some(part: Element) -> Vec<Step> {
    match part.inside.is_empty() {
        true => Vec::new(),
        false => part.steps(),
    }
}

/// The steps of a row whose cells say what their columns are, but for one that says what
/// its row is.
fn headings(row: Row) -> Vec<Step> {
    let mut steps = row.element.steps();
    let mut depth = 0usize;
    for step in &mut steps {
        match step {
            Step::Open(head) => {
                // What is directly in the row, which is the first of them.
                if depth == 1 && head.name == "td" {
                    head_of(head, "col");
                }
                depth += 1;
            }
            Step::Text(_) => {}
            Step::Close => depth = depth.saturating_sub(1),
        }
    }
    steps
}

/// Makes a cell a header, of its column or of its row.
fn head_of(cell: &mut Head, scope: &'static str) {
    cell.name = "th";
    cell.set("scope", scope.to_owned());
}

impl From<Table> for Block {
    fn from(table: Table) -> Block {
        let (around, rows, _) = table.apart();
        let mut inside = around.over;
        inside.extend(rows);
        inside.extend(around.under);
        let head = around.head;
        Block(Element { head, inside }.steps())
    }
}

/// A column of a [`Table`], or some that are alike, side by side: how wide it is, and by
/// its [`Style`] what its ground is.
#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    element: Element,
}

impl Column {
    /// One that is as wide as its cells need.
    #[must_use]
    pub fn new() -> Column {
        Column {
            element: Element::new("col"),
        }
    }

    /// One that is so wide, or as much wider as something in it is that cannot be broken.
    #[must_use]
    pub fn of(width: impl Into<Length>) -> Column {
        Column::new().style(Style::new().width(width))
    }

    /// The same for `columns` of them side by side, up to 1000.
    #[must_use]
    pub fn times(mut self, columns: u32) -> Column {
        self.element.head.set("span", columns.to_string());
        self
    }
}

impl Default for Column {
    fn default() -> Column {
        Column::new()
    }
}

impl<L: Into<Length>> From<L> for Column {
    fn from(width: L) -> Column {
        Column::of(width)
    }
}

/// Rows of a [`Table`] that are one: with a style, a class or a name that all of them
/// have.
#[derive(Clone, Debug, PartialEq)]
pub struct RowGroup {
    pub(super) element: Element,
}

impl RowGroup {
    /// A group of these rows.
    #[must_use]
    pub fn new(rows: impl IntoIterator<Item = Row>) -> RowGroup {
        let mut element = Element::new("tbody");
        for row in rows {
            element.inside.extend(row.element.steps());
        }
        RowGroup { element }
    }

    /// The same with `row` after the rows it has.
    #[must_use]
    pub fn row(mut self, row: Row) -> RowGroup {
        self.element.inside.extend(row.element.steps());
        self
    }
}

/// A row of a [`Table`]: cells side by side, each in the next column that no cell of a row
/// above it reaches into.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub(super) element: Element,
}

impl Row {
    /// A row of these cells.
    #[must_use]
    pub fn new<T: Into<Cell>>(cells: impl IntoIterator<Item = T>) -> Row {
        cells.into_iter().fold(Row::default(), Row::cell)
    }

    /// The same with `cell` after those it has.
    #[must_use]
    pub fn cell(mut self, cell: impl Into<Cell>) -> Row {
        self.element.inside.extend(cell.into().element.steps());
        self
    }
}

/// A row with no cells.
impl Default for Row {
    fn default() -> Row {
        Row {
            element: Element::new("tr"),
        }
    }
}

/// A cell of a [`Row`]: blocks, which text by itself is as well.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    element: Element,
}

impl Cell {
    /// A cell.
    #[must_use]
    pub fn new(content: impl Into<Block>) -> Cell {
        let element = Element::new("td");
        Cell { element }.add(content)
    }

    /// The same over so many columns, up to 1000, and so many rows of its group: over all
    /// of them that are left at 0.
    #[must_use]
    pub fn span(mut self, columns: u32, rows: u32) -> Cell {
        self.element.head.set("colspan", columns.to_string());
        self.element.head.set("rowspan", rows.to_string());
        self
    }

    /// The same as the cell that says what its row is, set as a header of HTML is. A cell
    /// of a [`Table::header`] row that is not told so says what its column is.
    #[must_use]
    pub fn heading(mut self) -> Cell {
        head_of(&mut self.element.head, "row");
        self
    }
}

impl<T: Into<Block>> From<T> for Cell {
    fn from(content: T) -> Cell {
        Cell::new(content)
    }
}

elements! { Table Column RowGroup Row Cell }

holders! {
    Cell of Block;
}
