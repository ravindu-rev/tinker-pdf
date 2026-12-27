//! A table of any number of rows, which are given one at a time and written as they are laid
//! out (`docs/design/layout-api.md`, *A table of any length*).

use core::fmt;

use tinker_pdf_cos::DocumentBuilder;
use tinker_pdf_css::Refusal as CssRefusal;
use tinker_pdf_layout::part::NotInParts;
use tinker_pdf_layout::Refusal as LayoutRefusal;

use super::table::Around;
use super::{Beside, Block, Element, Files, Head, Layout, LayoutError, Row, RowGroup, Step, Table};
use crate::epub::parts::{Refused, Stream};
use crate::epub::read::{NoResources, Resources};
use crate::epub::xhtml::Dom;
use crate::epub::Limits;
use crate::host_resources::HostResources;
use crate::html::{error_of, sheet_of, HtmlError, HtmlReport, PageBox};
use crate::standalone::DataUrls;

/// How much more there has to be of a table before it is laid out again ([`weight_of`]): some
/// pages of an ordinary one, so that most of what is laid out is new.
const FEW: usize = 1 << 14;

/// How much an element weighs by itself, against a byte of what is in it.
const ELEMENT: usize = 16;

/// What laying out what these steps write comes to, by how many elements it is and how much
/// there is in them.
///
/// # Errors
/// [`LayoutError::Style`], of the first [`Style`](super::Style) in it that has one.
fn weight_of(steps: &[Step]) -> Result<usize, LayoutError> {
    let mut weight = 0;
    for step in steps {
        weight += match step {
            Step::Open(head) => weight_of_head(head)?,
            Step::Text(text) => text.len(),
            Step::Close => 0,
        };
    }
    Ok(weight)
}

fn weight_of_head(head: &Head) -> Result<usize, LayoutError> {
    let style = head.style.attribute()?.map_or(0, |style| style.len());
    let stated = head.attributes.iter().map(|(_, value)| value.len());
    Ok(ELEMENT + style + stated.sum::<usize>())
}

/// The elements that these steps write, one after the other.
fn elements_of(steps: Vec<Step>) -> Vec<Element> {
    let mut elements: Vec<Element> = Vec::new();
    // How many of what is in the last of them are open.
    let mut open: Option<usize> = None;
    for step in steps {
        open = match (&step, open) {
            (Step::Open(_), open) => Some(open.map_or(0, |open| open + 1)),
            (Step::Close, open) => open.and_then(|open| open.checked_sub(1)),
            (Step::Text(_), open) => open,
        };
        match (step, open) {
            (Step::Open(head), Some(0)) => elements.push(Element {
                head: *head,
                inside: Vec::new(),
            }),
            (step, Some(_)) => {
                if let Some(last) = elements.last_mut() {
                    last.inside.push(step);
                }
            }
            (_, None) => {}
        }
    }
    elements
}

/// A row whose page is not done yet.
struct Held {
    steps: Vec<Step>,
    weight: usize,
}

impl Held {
    fn of(row: Element) -> Result<Held, LayoutError> {
        let steps = row.steps();
        Ok(Held {
            weight: weight_of(&steps)?,
            steps,
        })
    }
}

/// Some of the rows of the table's body, as far as they are held.
struct Group {
    head: Head,
    rows: Vec<Held>,
    /// What the group weighs without its rows.
    weight: usize,
}

impl Group {
    fn of(group: Element) -> Result<Group, LayoutError> {
        let (head, inside) = (group.head, group.inside);
        let rows = elements_of(inside).into_iter().map(Held::of);
        Ok(Group {
            weight: weight_of_head(&head)?,
            rows: rows.collect::<Result<_, _>>()?,
            head,
        })
    }

    fn weight(&self) -> usize {
        self.weight + self.rows.iter().map(|row| row.weight).sum::<usize>()
    }
}

/// Why a table cannot be written as its rows come ([`LayoutError::Table`]): what is on the
/// pages that are done would turn on rows that are not there yet.
///
/// A [`Table`] that is laid out as a whole has none of these. Which of them a table has is by
/// what it and its style sheet say, and never by how many rows a page has.
///
/// Remedy: lay the table out whole, with `layout_api::Layout` and without a
/// stream.
///
/// A row with a cell past the last column, which the table is told of too late:
///
/// ```
/// use tinker_pdf::layout_api::{Layout, LayoutError, NotStreamed, Row, Table};
/// use tinker_pdf::{DocumentBuilder, PageBox};
///
/// let mut document = DocumentBuilder::new();
/// let table = Table::new().header(Row::new(["What", "Price"]));
/// let mut table = Layout::new().stream_table(table, PageBox::default(), &mut document)?;
/// table.row(Row::new(["Paper", "4.20"]))?;
/// table.row(Row::new(["Ink", "18.00", "blue"]))?;
/// let error = table.finish().err().ok_or("it is written")?;
/// let LayoutError::Table { row, why } = error else {
///     return Err(error.into());
/// };
/// assert_eq!((row, why), (Some(1), NotStreamed::Columns { columns: 2 }));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotStreamed {
    /// The table is not a block in the column of the page: its style has it float, be out of
    /// the flow or be displayed as something else, or has its groups in another order.
    Table,
    /// The row is not displayed as one of the table's body, or the style sheet has one there
    /// that was not given, as with `tbody::before`.
    Row,
    /// The row has a cell past the last column. The columns are those that the header, the
    /// footer, what [`Table::columns`] says and the first row with a cell in it have.
    ///
    /// Remedy: give the row no more cells than the table has columns, or say
    /// the columns first (`layout_api::Table::columns`).
    Columns {
        /// How many columns there are.
        columns: usize,
    },
    /// A box is out of the flow, in the row or after the table, that may be on a page before
    /// the one where it is written, or on every page.
    Positioned,
    /// A box is placed or as high as it is by how high the box is that the table is in, and
    /// no style states that; or what is stated is less than the rows take, and the box's
    /// ground or what is after it shows where it ends.
    Height,
    /// The table is in a box that clips what is past its edges.
    Clipped,
    /// The style sheet asks of the row, or of what is round it, how the table goes on.
    StillToCome {
        /// What it asks by: a selector such as `:nth-last-child()`, or a counter.
        asked: &'static str,
    },
    /// There is no table: none was begun ([`HeldTableStream::begin`]), or it is finished.
    ///
    /// Remedy: begin a table first (`layout_api::HeldTableStream::begin`).
    NotBegun,
}

impl fmt::Display for NotStreamed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotStreamed::Table => f.write_str("it is not a block in the column of the page"),
            NotStreamed::Row => f.write_str("a row is not displayed as one of its body"),
            NotStreamed::Columns { columns } => {
                write!(f, "a cell is past the last of its {columns} columns")
            }
            NotStreamed::Positioned => {
                f.write_str("a box out of the flow may be on a page that is written before it")
            }
            NotStreamed::Height => f.write_str(
                "what is on a page before the last rows turns on how high the box is that \
                 the table is in",
            ),
            NotStreamed::Clipped => f.write_str("it is in a box that clips what is past its edges"),
            NotStreamed::StillToCome { asked } => {
                write!(
                    f,
                    "the style sheet asks by `{asked}` for rows that are still to come"
                )
            }
            NotStreamed::NotBegun => f.write_str("no table is begun"),
        }
    }
}

impl From<NotInParts> for NotStreamed {
    fn from(why: NotInParts) -> NotStreamed {
        match why {
            NotInParts::Row(_) => NotStreamed::Row,
            NotInParts::Columns { columns, .. } => NotStreamed::Columns { columns },
            NotInParts::Positioned(_) => NotStreamed::Positioned,
            NotInParts::Height(_) => NotStreamed::Height,
            NotInParts::Clipped => NotStreamed::Clipped,
            // The table itself, and whatever else is said of it as a whole.
            _ => NotStreamed::Table,
        }
    }
}

/// Why nothing more of a table is written.
#[derive(Clone, Copy)]
enum Failure {
    Html(HtmlError),
    Table(Option<usize>, NotStreamed),
    Sink(std::io::ErrorKind),
}

impl From<Failure> for LayoutError {
    fn from(failure: Failure) -> LayoutError {
        match failure {
            Failure::Html(error) => LayoutError::Html(error),
            Failure::Table(row, why) => LayoutError::Table { row, why },
            Failure::Sink(kind) => LayoutError::Sink(kind),
        }
    }
}

/// A table that is given its rows one at a time, and whose pages are in the document as soon
/// as they are full: of a [`Layout`], by [`Layout::stream_table`].
///
/// The rows of a page that is done are let go of. With a builder that writes to a file as it
/// goes ([`DocumentBuilder::stream_to`]) a table may have any number of them, and what is in
/// memory is as for a few pages.
///
/// ```
/// use tinker_pdf::layout_api::{Layout, Paragraph, Row, Table};
/// use tinker_pdf::{DocumentBuilder, PageBox, WriteOptions};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// // A vector takes the document here, as a file would.
/// let mut document = DocumentBuilder::new().stream_to(Vec::new(), &WriteOptions::default())?;
/// let mut table = Layout::new()
///     .add(Paragraph::heading(1, "Squares"))
///     .stream_table(
///         Table::new().header(Row::new(["Number", "Its square"])),
///         PageBox::new(300.0, 200.0),
///         &mut document,
///     )?;
/// for number in 1..=50u32 {
///     table.row(Row::new([number.to_string(), (number * number).to_string()]))?;
/// }
/// let report = table.finish()?;
/// let file = document.finish()?;
/// # let document = tinker_pdf::Document::open(file)?;
/// # assert_eq!(document.page_count() as usize, report.pages());
/// # let last = document.page(document.page_count() - 1).expect("the last page");
/// # assert!(last.text().plain_text().contains("2500"));
/// # Ok(())
/// # }
/// ```
///
/// Its rows may be in groups, as they come or a whole group at a time, and what is said
/// under the table is given to it as well:
///
/// ```
/// use tinker_pdf::layout_api::{Cell, Layout, Row, RowGroup, Table};
/// use tinker_pdf::{Document, DocumentBuilder, PageBox};
///
/// let mut document = DocumentBuilder::new();
/// let page = PageBox::new(300.0, 200.0);
/// let mut sales = Layout::new().stream_table(Table::new(), page, &mut document)?;
/// for month in ["January", "February"] {
///     sales.begin_group(RowGroup::new([Row::new([Cell::new(month).span(2, 1)])]))?;
///     sales.rows((1..=9).map(|day| Row::new([day.to_string(), "100.00".to_owned()])))?;
///     sales.end_group();
/// }
/// sales.group(RowGroup::new([Row::new(["Together", "1800.00"])]))?;
/// sales.below("Sums are without tax.")?;
/// sales.finish()?;
/// let document = Document::open(document.finish())?;
/// let tree = document.structure().ok_or("it is tagged")?;
/// let elements = tree.elements();
/// assert_eq!(elements.iter().filter(|one| one.standard_type == "TBody").count(), 3);
/// let last = document.page(document.page_count() - 1).ok_or("a page")?.text();
/// assert!(last.plain_text().ends_with("Sums are without tax.\n"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Its pages
///
/// They are those of the [`Table`] with the same rows whose style has `table-layout: fixed`:
/// nobody can say how wide a column needs to be for rows that are not there yet, so it is as
/// wide as its [`Column`](super::Column) says or as a cell of the first row does, and what is
/// left is shared by the others. A table whose style states no width is, with its border and
/// its padding, as wide as what it is in, as that one is with `width: 100%`. The document has
/// the same text, structure and links.
///
/// What the pages that are done would have to know of the rows to come is
/// [`LayoutError::Table`], of the row that asks for it. It is told of by the time that the
/// pages of the row are made, which is by some call after the one that gave it, or by
/// [`TableStream::finish`].
///
/// # What is held
///
/// The layout without the table's rows, its faces, and what the document has of each picture,
/// which may be on every page. The rows that are on no page yet that is done, which are as many
/// as some pages have: a cell over many rows holds all of them, as they are on one page if one
/// has the room. And of each row that is written a few bytes: the number of its element in the
/// structure, and where in the file that is and each one in it. Of an element with an `id` it is
/// the page as well, for what leads there.
///
/// # An error, and the end
///
/// After an error the table is done with, but for a [`LayoutError::Style`], which is of what
/// the call was given: that is not in the table, which goes on. The pages that there are stay
/// in the document. So they do where a stream is dropped without [`TableStream::finish`],
/// which is how one is broken off; and what of it is on no page then is nowhere.
#[must_use = "the last of its pages are made by `finish`"]
pub struct TableStream<'b> {
    builder: &'b mut DocumentBuilder,
    resources: Option<&'b mut (dyn Resources + 'b)>,
    rows: Rows,
}

/// A [`TableStream`] that has its builder for its own until it gives that back: for a caller
/// that cannot lend one for as long as rows come, as none in another language can.
///
/// It writes one table after the other, each begun with the layout that is over it.
///
/// ```
/// use tinker_pdf::layout_api::{HeldTableStream, Layout, Row, Table};
/// use tinker_pdf::{Document, DocumentBuilder, PageBox};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let mut stream = HeldTableStream::new(DocumentBuilder::new());
/// stream.begin(Layout::new(), Table::new(), PageBox::new(300.0, 200.0))?;
/// for number in 1..=50u32 {
///     stream.row(Row::new([number.to_string(), (number * number).to_string()]))?;
/// }
/// let report = stream.finish()?;
/// let document = Document::open(stream.into_builder().finish())?;
/// assert_eq!(document.page_count() as usize, report.pages());
/// # Ok(())
/// # }
/// ```
///
/// The first of two tables, with its rows in groups, a picture of the host's under them
/// and a line of text after it:
///
/// ```
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
/// # let paper = std::fs::read(file)?;
/// use std::sync::Arc;
/// use tinker_pdf::layout_api::{HeldTableStream, Layout, Row, RowGroup, Style, Table};
/// use tinker_pdf::{Document, DocumentBuilder, HostResources, PageBox, ResourceName};
///
/// let shelf = move |name: &ResourceName| (name.as_str() == "paper.png").then(|| paper.clone());
/// let shelf = HostResources::new(Arc::new(shelf));
/// let paper = Style::new().declare("background-image", "url(paper.png)");
/// let page = PageBox::new(300.0, 200.0);
///
/// let mut stream = HeldTableStream::new(DocumentBuilder::new()).with_resources(shelf);
/// stream.begin(Layout::new(), Table::new().style(paper), page)?;
/// stream.begin_group(RowGroup::new([Row::new(["January"])]))?;
/// stream.rows(["20.00", "40.00"].map(|sum| Row::new([sum])))?;
/// stream.end_group();
/// stream.group(RowGroup::new([Row::new(["60.00"])]))?;
/// stream.below("Paid on 9 March.")?;
/// assert!(stream.finish()?.warnings().is_empty());
///
/// stream.begin(Layout::new(), Table::new(), page)?;
/// stream.row(Row::new(["February"]))?;
/// stream.finish()?;
/// let document = Document::open(stream.into_builder().finish())?;
/// assert_eq!(document.page_count(), 2);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct HeldTableStream {
    builder: DocumentBuilder,
    resources: Option<HostResources>,
    rows: Option<Rows>,
}

/// What a table is written to, and who answers for what a layout's files are not.
struct To<'r> {
    builder: &'r mut DocumentBuilder,
    resources: &'r mut (dyn Resources + 'r),
}

/// A table whose rows come one after the other, as far as it is not written.
struct Rows {
    parts: Stream,
    page: PageBox,
    /// All that is before the table.
    layout: Layout,
    around: Around,
    /// What is after it.
    below: Vec<Step>,
    groups: Vec<Group>,
    /// Whether the next row is of the last of them.
    goes_on: bool,
    /// How many rows were before the first of them.
    done: usize,
    /// What the layout weighs without the rows and what is after them.
    constant: usize,
    /// How much of what there is was laid out already and has to be again, and how much was
    /// not.
    again: usize,
    new: usize,
    failure: Option<Failure>,
}

impl fmt::Debug for TableStream<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.rows.told_as("TableStream", f)
    }
}

impl fmt::Debug for HeldTableStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.rows {
            Some(rows) => rows.told_as("HeldTableStream", f),
            None => f.debug_struct("HeldTableStream").finish_non_exhaustive(),
        }
    }
}

impl Layout {
    /// Lays it out on new pages at the end of `builder`, with `table` under it, whose rows
    /// come one after the other: each is given to the [`TableStream`], and is on a page of
    /// the document, and let go of, as soon as that is full.
    ///
    /// What `table` has of rows are its first. The layout's title is the document's where
    /// that has none. `builder` is one that writes the document as it is made
    /// ([`DocumentBuilder::stream_to`]), or any other; other pages may be in it, and come
    /// after.
    ///
    /// A table behind a page that the document has already:
    ///
    /// ```
    /// use tinker_pdf::layout_api::{Layout, Paragraph, Row, Table};
    /// use tinker_pdf::{Document, DocumentBuilder, PageBox};
    ///
    /// let mut document = DocumentBuilder::new();
    /// document.add_page(300.0, 200.0, |page| page.fill_rect(0.0, 0.0, 300.0, 200.0, 0.9));
    /// let squares = Layout::new().title("Squares").add(Paragraph::heading(1, "Squares"));
    /// let page = PageBox::new(300.0, 200.0);
    /// let mut table = squares.stream_table(Table::new(), page, &mut document)?;
    /// for number in 1..=9u32 {
    ///     table.row(Row::new([number.to_string(), (number * number).to_string()]))?;
    /// }
    /// assert_eq!(table.finish()?.pages(), 2);
    /// let document = Document::open(document.finish())?;
    /// assert_eq!(document.page_count(), 3);
    /// assert_eq!(document.metadata().title.as_deref(), Some("Squares"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Those of [`Layout::pages`]; [`LayoutError::Table`] and [`LayoutError::Sink`] as
    /// [`TableStream::row`] has them.
    pub fn stream_table<'b>(
        self,
        table: Table,
        page: PageBox,
        builder: &'b mut DocumentBuilder,
    ) -> Result<TableStream<'b>, LayoutError> {
        TableStream::begin(self, table, page, builder, None)
    }

    /// [`Layout::stream_table`], with `resources` answering as in [`Layout::pages_with`], as
    /// long as rows come.
    ///
    /// Rows on a paper that is a file of the host's, which is asked for once:
    ///
    /// ```
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
    /// # let paper = std::fs::read(file)?;
    /// use std::sync::Arc;
    /// use tinker_pdf::layout_api::{Layout, Row, Style, Table};
    /// use tinker_pdf::{DocumentBuilder, HostResources, PageBox, ResourceName};
    ///
    /// let shelf =
    ///     move |name: &ResourceName| (name.as_str() == "paper.png").then(|| paper.clone());
    /// let mut shelf = HostResources::new(Arc::new(shelf));
    /// let paper = Style::new().declare("background-image", "url(paper.png)");
    /// let (mut document, page) = (DocumentBuilder::new(), PageBox::new(300.0, 200.0));
    /// let mut table =
    ///     Layout::new().stream_table_with(Table::new(), page, &mut document, &mut shelf)?;
    /// for number in 1..=50u32 {
    ///     table.row(Row::new([number.to_string()]).style(paper.clone()))?;
    /// }
    /// assert!(table.finish()?.warnings().is_empty());
    /// assert_eq!(shelf.tally().answered, 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Those of [`Layout::stream_table`].
    pub fn stream_table_with<'b, R: Resources>(
        self,
        table: Table,
        page: PageBox,
        builder: &'b mut DocumentBuilder,
        resources: &'b mut R,
    ) -> Result<TableStream<'b>, LayoutError> {
        TableStream::begin(self, table, page, builder, Some(resources))
    }
}

/// Who answers for what a layout's files are not.
fn answering<'r, 'b: 'r>(
    resources: &'r mut Option<&'b mut (dyn Resources + 'b)>,
    nobody: &'r mut NoResources,
) -> &'r mut (dyn Resources + 'r) {
    match resources {
        Some(resources) => &mut **resources,
        None => nobody,
    }
}

/// A tree of part of a layout, what its files are, and which of its elements the table is.
type Tree = (Dom, Files, usize);

/// The tree of a layout with a table under it that has the rows of these groups, and with
/// what is below that where that is all of them.
fn tree_of(
    layout: &Layout,
    around: &Around,
    groups: &[Group],
    below: Option<&[Step]>,
) -> Result<Tree, LayoutError> {
    let mut writer = layout.begun(Files::Part(Default::default()))?;
    let table = writer.tree.nodes.len();
    writer.open(&around.head)?;
    writer.steps(&around.over)?;
    for group in groups {
        writer.open(&group.head)?;
        for row in &group.rows {
            writer.steps(&row.steps)?;
        }
        writer.close();
    }
    writer.steps(&around.under)?;
    writer.close();
    writer.steps(below.unwrap_or_default())?;
    let (tree, files) = writer.whole();
    Ok((tree, files, table))
}

impl<'b> TableStream<'b> {
    fn begin(
        layout: Layout,
        table: Table,
        page: PageBox,
        builder: &'b mut DocumentBuilder,
        mut resources: Option<&'b mut (dyn Resources + 'b)>,
    ) -> Result<TableStream<'b>, LayoutError> {
        let mut nobody = NoResources;
        let mut to = To {
            builder: &mut *builder,
            resources: answering(&mut resources, &mut nobody),
        };
        let rows = Rows::begin(layout, table, page, &mut to)?;
        Ok(TableStream {
            builder,
            resources,
            rows,
        })
    }

    /// What `does` does with the table and what it is written to.
    fn with<T>(&mut self, does: impl FnOnce(&mut Rows, &mut To<'_>) -> T) -> T {
        let mut nobody = NoResources;
        let mut to = To {
            builder: &mut *self.builder,
            resources: answering(&mut self.resources, &mut nobody),
        };
        does(&mut self.rows, &mut to)
    }

    /// Gives it its next row, which is of the group that the last one is of
    /// ([`TableStream::begin_group`]), or after a whole group of none.
    ///
    /// # Errors
    ///
    /// [`LayoutError::Style`], where the row has it: it is not in the table then, and the next
    /// may be given. The others are the end of the table, and each call tells them again:
    /// [`LayoutError::Table`] for this row or one before it, [`LayoutError::Html`], and
    /// [`LayoutError::Sink`] where what the document is written to took no more.
    pub fn row(&mut self, row: Row) -> Result<(), LayoutError> {
        self.with(|rows, to| rows.row(row, to))
    }

    /// Gives it each of `rows`, as [`TableStream::row`] does.
    ///
    /// # Errors
    ///
    /// Those of [`TableStream::row`], at the first row that has one: none after it is taken.
    pub fn rows(&mut self, rows: impl IntoIterator<Item = Row>) -> Result<(), LayoutError> {
        rows.into_iter().try_for_each(|row| self.row(row))
    }

    /// Gives it a whole group of rows, as [`Table::group`] does. The next row is of none.
    ///
    /// # Errors
    ///
    /// Those of [`TableStream::row`]: with a [`LayoutError::Style`] none of the group is in the
    /// table.
    pub fn group(&mut self, group: RowGroup) -> Result<(), LayoutError> {
        self.begin_group(group)?;
        self.end_group();
        Ok(())
    }

    /// Begins a group with the rows that `group` has, which the next rows are of until
    /// [`TableStream::end_group`] or another group.
    ///
    /// # Errors
    ///
    /// Those of [`TableStream::group`].
    pub fn begin_group(&mut self, group: RowGroup) -> Result<(), LayoutError> {
        self.with(|rows, to| rows.begin_group(group, to))
    }

    /// Ends the group that is begun: the next row is of none.
    pub fn end_group(&mut self) {
        self.rows.goes_on = false;
    }

    /// Has `more` be under the table, after what is there. It is held until the end.
    ///
    /// # Errors
    ///
    /// [`LayoutError::Style`], where `more` has it: then it is not there. The others tell again
    /// what [`TableStream::row`] did.
    pub fn below(&mut self, more: impl Into<Block>) -> Result<(), LayoutError> {
        self.rows.below(more.into(), self.builder)
    }

    /// Lays out what is left, which is all of a table that has had few rows, with what is
    /// [`TableStream::below`] the table. The report is as [`Layout::pages`] has it.
    ///
    /// # Errors
    ///
    /// Those of [`TableStream::row`] but [`LayoutError::Style`].
    pub fn finish(mut self) -> Result<HtmlReport, LayoutError> {
        self.with(|rows, to| rows.end(to))?;
        Ok(self.rows.report())
    }
}

impl HeldTableStream {
    /// One that writes to `builder`, which may have pages already.
    #[must_use]
    pub fn new(builder: DocumentBuilder) -> HeldTableStream {
        HeldTableStream {
            builder,
            resources: None,
            rows: None,
        }
    }

    /// The same, with `resources` answering as in [`Layout::stream_table_with`].
    #[must_use]
    pub fn with_resources(mut self, resources: HostResources) -> HeldTableStream {
        self.resources = Some(resources);
        self
    }

    /// Begins a table, as [`Layout::stream_table`] does. One that is not finished is broken
    /// off, as a [`TableStream`] that is dropped is.
    ///
    /// # Errors
    ///
    /// Those of [`Layout::stream_table`]: then there is no table.
    pub fn begin(
        &mut self,
        layout: Layout,
        table: Table,
        page: PageBox,
    ) -> Result<(), LayoutError> {
        self.rows = None;
        let mut nobody = NoResources;
        let mut to = self.to(&mut nobody).0;
        let rows = Rows::begin(layout, table, page, &mut to)?;
        self.rows = Some(rows);
        Ok(())
    }

    /// What it is written to, and the table.
    fn to<'r>(&'r mut self, nobody: &'r mut NoResources) -> (To<'r>, Option<&'r mut Rows>) {
        let to = To {
            builder: &mut self.builder,
            resources: match &mut self.resources {
                Some(resources) => resources,
                None => nobody,
            },
        };
        (to, self.rows.as_mut())
    }

    /// What `does` does with the table and what it is written to.
    fn with<T>(
        &mut self,
        does: impl FnOnce(&mut Rows, &mut To<'_>) -> Result<T, LayoutError>,
    ) -> Result<T, LayoutError> {
        let mut nobody = NoResources;
        let (mut to, rows) = self.to(&mut nobody);
        let rows = rows.ok_or(LayoutError::Table {
            row: None,
            why: NotStreamed::NotBegun,
        })?;
        does(rows, &mut to)
    }

    /// [`TableStream::row`].
    ///
    /// # Errors
    ///
    /// Those of [`TableStream::row`], and [`NotStreamed::NotBegun`] where there is no table.
    pub fn row(&mut self, row: Row) -> Result<(), LayoutError> {
        self.with(|rows, to| rows.row(row, to))
    }

    /// [`TableStream::rows`].
    ///
    /// # Errors
    ///
    /// Those of [`HeldTableStream::row`], at the first row that has one: none after it is
    /// taken.
    pub fn rows(&mut self, rows: impl IntoIterator<Item = Row>) -> Result<(), LayoutError> {
        rows.into_iter().try_for_each(|row| self.row(row))
    }

    /// [`TableStream::group`].
    ///
    /// # Errors
    ///
    /// Those of [`TableStream::group`], and [`NotStreamed::NotBegun`] where there is no table.
    pub fn group(&mut self, group: RowGroup) -> Result<(), LayoutError> {
        self.begin_group(group)?;
        self.end_group();
        Ok(())
    }

    /// [`TableStream::begin_group`].
    ///
    /// # Errors
    ///
    /// Those of [`HeldTableStream::group`].
    pub fn begin_group(&mut self, group: RowGroup) -> Result<(), LayoutError> {
        self.with(|rows, to| rows.begin_group(group, to))
    }

    /// [`TableStream::end_group`].
    pub fn end_group(&mut self) {
        if let Some(rows) = &mut self.rows {
            rows.goes_on = false;
        }
    }

    /// [`TableStream::below`].
    ///
    /// # Errors
    ///
    /// Those of [`TableStream::below`], and [`NotStreamed::NotBegun`] where there is no table.
    pub fn below(&mut self, more: impl Into<Block>) -> Result<(), LayoutError> {
        self.with(|rows, to| rows.below(more.into(), to.builder))
    }

    /// [`TableStream::finish`]. Another table may be begun after it.
    ///
    /// # Errors
    ///
    /// Those of [`TableStream::finish`], and [`NotStreamed::NotBegun`] where there is no table.
    pub fn finish(&mut self) -> Result<HtmlReport, LayoutError> {
        self.with(|rows, to| rows.end(to))?;
        let rows = self.rows.take();
        rows.map(Rows::report).ok_or(LayoutError::Table {
            row: None,
            why: NotStreamed::NotBegun,
        })
    }

    /// The builder, with the pages that are written: all of a table that is finished, and of
    /// one that is not those that are full.
    #[must_use]
    pub fn into_builder(self) -> DocumentBuilder {
        self.builder
    }
}

impl Rows {
    /// Says how much there is of it, in a debug form of what has it.
    fn told_as(&self, name: &str, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let held: usize = self.groups.iter().map(|group| group.rows.len()).sum();
        f.debug_struct(name)
            .field("done", &self.done)
            .field("held", &held)
            .finish_non_exhaustive()
    }

    fn begin(
        layout: Layout,
        table: Table,
        page: PageBox,
        to: &mut To<'_>,
    ) -> Result<Rows, LayoutError> {
        let (around, rows, goes_on) = table.apart();
        let groups = elements_of(rows).into_iter().map(Group::of);
        let groups = groups.collect::<Result<Vec<Group>, LayoutError>>()?;
        let mut constant = weight_of_head(&around.head)?;
        for steps in [&layout.inside, &around.over, &around.under] {
            constant += weight_of(steps)?;
        }
        // Its style sheets and its faces, which are read once.
        let (tree, files, _) = tree_of(&layout, &around, &[], None)?;
        let mut beside = Beside {
            files,
            resources: &mut *to.resources,
        };
        let parts = Stream::begin(
            &mut DataUrls(&mut beside),
            to.builder,
            &tree,
            &sheet_of(&layout.stylesheet, page).0,
            &Limits::DEFAULT,
        );
        let parts = parts.map_err(error_of)?;
        if let Some(title) = tree.title().filter(|_| !to.builder.has_info(b"Title")) {
            to.builder.set_info(b"Title", &title);
        }
        let mut stream = Rows {
            parts,
            page,
            layout,
            around,
            below: Vec::new(),
            new: constant + groups.iter().map(Group::weight).sum::<usize>(),
            groups,
            goes_on,
            done: 0,
            constant,
            again: 0,
            failure: None,
        };
        stream.go_on(to)?;
        Ok(stream)
    }

    fn row(&mut self, row: Row, to: &mut To<'_>) -> Result<(), LayoutError> {
        self.is_going(to.builder)?;
        let row = Held::of(row.element)?;
        self.new += row.weight;
        if !self.goes_on {
            self.groups.push(Group::of(Element::new("tbody"))?);
            self.goes_on = true;
        }
        if let Some(last) = self.groups.last_mut() {
            last.rows.push(row);
        }
        self.go_on(to)
    }

    fn begin_group(&mut self, group: RowGroup, to: &mut To<'_>) -> Result<(), LayoutError> {
        self.is_going(to.builder)?;
        let group = Group::of(group.element)?;
        self.new += group.weight();
        self.groups.push(group);
        self.goes_on = true;
        self.go_on(to)
    }

    fn below(&mut self, more: Block, builder: &DocumentBuilder) -> Result<(), LayoutError> {
        self.is_going(builder)?;
        weight_of(&more.0)?;
        self.below.extend(more.0);
        Ok(())
    }

    /// Lays out what is left.
    fn end(&mut self, to: &mut To<'_>) -> Result<(), LayoutError> {
        self.is_going(to.builder)?;
        self.lay_out(false, to)
    }

    /// What laying all of it out came to.
    fn report(self) -> HtmlReport {
        let (sheet, unusable) = sheet_of(&self.layout.stylesheet, self.page);
        let (pages, mut warnings, cost) = self.parts.report();
        warnings.splice(0..0, unusable);
        HtmlReport::of(pages, warnings, cost, &sheet)
    }

    /// Tells again of what ended the table, if something did.
    fn is_going(&mut self, builder: &DocumentBuilder) -> Result<(), LayoutError> {
        if self.failure.is_none() {
            self.failure = builder.sink_error().map(Failure::Sink);
        }
        match self.failure {
            Some(failure) => Err(failure.into()),
            None => Ok(()),
        }
    }

    /// Lays out what there is once there is as much more of it as there is to be laid out
    /// again: so what all of it costs grows with what is given, however much is held.
    fn go_on(&mut self, to: &mut To<'_>) -> Result<(), LayoutError> {
        match self.new >= self.again.max(FEW) {
            true => self.lay_out(true, to),
            false => self.is_going(to.builder),
        }
    }

    /// Lays out what there is, and lets go of the rows that are done.
    fn lay_out(&mut self, goes_on: bool, to: &mut To<'_>) -> Result<(), LayoutError> {
        let below = (!goes_on).then_some(&self.below[..]);
        let (tree, files, table) = tree_of(&self.layout, &self.around, &self.groups, below)?;
        let mut beside = Beside {
            files,
            resources: &mut *to.resources,
        };
        let mut resources = DataUrls(&mut beside);
        let parts = &mut self.parts;
        let laid = parts.part(&mut resources, to.builder, tree, table, goes_on);
        match laid {
            Ok((groups, rows)) => {
                let groups = self.groups.drain(..groups);
                self.done += rows + groups.map(|group| group.rows.len()).sum::<usize>();
                if let Some(first) = self.groups.first_mut() {
                    first.rows.drain(..rows);
                }
            }
            Err(refused) => self.failure = Some(self.told(refused)),
        }
        self.again = self.constant + self.groups.iter().map(Group::weight).sum::<usize>();
        self.new = 0;
        self.is_going(to.builder)
    }

    /// Why a part was refused, as its caller is told.
    fn told(&self, refused: Refused) -> Failure {
        let given = |row: Option<usize>| row.map(|row| self.done + row);
        match refused {
            Refused::Styles(CssRefusal::StillToCome { asked, .. }, row) => {
                Failure::Table(given(row), NotStreamed::StillToCome { asked })
            }
            Refused::Layout(LayoutRefusal::NotInParts(why), row) => {
                Failure::Table(given(row), why.into())
            }
            Refused::Styles(..) => Failure::Html(HtmlError::StyleRefused),
            Refused::Layout(..) => Failure::Html(HtmlError::LayoutRefused),
        }
    }
}

#[cfg(test)]
mod tests;
