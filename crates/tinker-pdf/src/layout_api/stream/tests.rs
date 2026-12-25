//! A table whose rows come one after the other is held to the [`Table`] that has all of
//! them, wherever its parts end.

use std::collections::HashMap;

use tinker_pdf_cos::build::{StreamedBuilder, Tag};
use tinker_pdf_cos::WriteOptions;

use super::super::{
    Align, Cell, Column, Division, Edges, Font, Image, Length, Line, List, Paragraph, Rule, Side,
    Span, Style, VerticalAlign,
};
use super::*;
use crate::epub::read::Unavailable;
use crate::epub::{lay_out_one, Loose};
use crate::structure::{StructElement, StructKid};
use crate::subset::tests_support::face;
use crate::subset::tests_support::written_support::authored;
use crate::{ArchiveWarning, Bitmap, BitmapSpace, Color, Document, PixelFormat, RenderOptions};

#[path = "../../../tests/pdfa_support/mod.rs"]
mod pdfa_support;

const RED: Color = Color::rgb(160, 32, 32);
const BLUE: Color = Color::rgb(32, 96, 192);
const SAND: Color = Color::rgb(240, 236, 208);

/// What a table is given next.
#[derive(Clone)]
enum Next {
    Row(Row),
    Group(RowGroup),
    /// A group that the rows after it are of.
    Begun(RowGroup),
    /// The end of that.
    End,
}

/// A document with a table, as what it is made of.
#[derive(Clone)]
struct Given {
    over: Layout,
    table: Table,
    body: Vec<Next>,
    under: Vec<Block>,
    page: PageBox,
    /// Whether the table says itself how wide it is.
    is_sized: bool,
}

/// A layout in the face that the repository has, on lines of nine points.
fn set() -> Layout {
    Layout::new()
        .font(Font::new("Own", face()))
        .stylesheet("td, th { padding: 1pt 2pt }")
        .style(
            Style::new()
                .font_family("Own")
                .font_size(9.0)
                .line_height(1.0),
        )
}

/// Pages with room for some rows of it.
fn small() -> PageBox {
    PageBox::new(170.0, 120.0).with_margin(8.0)
}

impl Given {
    fn of(table: Table, rows: impl IntoIterator<Item = Row>) -> Given {
        Given {
            over: set().language("en").title("A table"),
            table,
            body: rows.into_iter().map(Next::Row).collect(),
            under: Vec::new(),
            page: small(),
            is_sized: false,
        }
    }

    fn body(body: impl IntoIterator<Item = Next>) -> Given {
        Given {
            body: body.into_iter().collect(),
            ..Given::of(Table::new(), [])
        }
    }

    fn table(mut self, table: Table) -> Given {
        self.table = table;
        self
    }

    fn over(mut self, more: impl FnOnce(Layout) -> Layout) -> Given {
        self.over = more(self.over);
        self
    }

    fn under(mut self, more: impl Into<Block>) -> Given {
        self.under.push(more.into());
        self
    }

    /// Of a table that says how wide it is.
    fn sized(self) -> Given {
        Given {
            is_sized: true,
            ..self
        }
    }

    /// The document with all of the table in it, which is as wide as a streamed one.
    fn all(&self) -> Layout {
        let mut table = self.table.clone().class("whole");
        let mut begun: Option<RowGroup> = None;
        for next in self.body.iter().cloned() {
            let (more, then) = match (next, begun.take()) {
                (Next::Row(row), Some(group)) => (vec![], Some(group.row(row))),
                (Next::Row(row), None) => {
                    table = table.row(row);
                    (vec![], None)
                }
                (Next::Begun(group), before) => (before.into_iter().collect(), Some(group)),
                (Next::Group(group), before) => (before.into_iter().chain([group]).collect(), None),
                (Next::End, before) => (before.into_iter().collect(), None),
            };
            table = more.into_iter().fold(table, Table::group);
            begun = then;
        }
        table = begun.into_iter().fold(table, Table::group);
        let mut layout = self.over.clone();
        layout.stylesheet += ".whole { table-layout: fixed }";
        if !self.is_sized {
            // As wide with its border as what it is in.
            layout.stylesheet += ".whole { width: 100%; box-sizing: border-box }";
        }
        layout.add(table).add_all(self.under.clone())
    }

    /// That document, and what is told of it.
    fn whole(&self) -> (Vec<u8>, HtmlReport) {
        let laid = self.all().pages_with(self.page, &mut Shelf);
        let (builder, report) = laid.expect("it is laid out");
        (builder.finish(), report)
    }

    /// Lays it out on the pages of `builder`, which no layout is given, and gives what was
    /// tolerated in it.
    fn whole_on(&self, builder: &mut DocumentBuilder) -> Vec<ArchiveWarning> {
        let layout = self.all();
        let (tree, files) = layout.written().expect("every style is one");
        let mut own = Beside {
            files,
            resources: &mut Shelf,
        };
        let laid = lay_out_one(
            &mut DataUrls(&mut own),
            builder,
            "",
            Loose::Markup(tree),
            &sheet_of(&layout.stylesheet, self.page).0,
            &Limits::DEFAULT,
        );
        laid.warnings
    }

    /// Streams it into `builder`, laying out what there is of it after every so many of what
    /// it is given.
    fn stream(
        &self,
        every: usize,
        builder: &mut DocumentBuilder,
    ) -> Result<HtmlReport, LayoutError> {
        let (over, table, mut shelf) = (self.over.clone(), self.table.clone(), Shelf);
        let mut stream = over.stream_table_with(table, self.page, builder, &mut shelf)?;
        for (at, next) in self.body.iter().cloned().enumerate() {
            match next {
                Next::Row(row) => stream.row(row)?,
                Next::Group(group) => stream.group(group)?,
                Next::Begun(group) => stream.begin_group(group)?,
                Next::End => stream.end_group(),
            }
            if (at + 1) % every == 0 {
                stream.lay_out(true)?;
            }
        }
        for more in self.under.iter().cloned() {
            stream.below(more)?;
        }
        stream.finish()
    }

    /// Holds the streamed document to the whole one, with a part for each row, with some in
    /// one, and with all of them, and into a sink as well; and gives the whole one.
    #[track_caller]
    fn holds(self, label: &str) -> Document {
        let (bytes, told) = self.whole();
        let whole = authored(label, bytes);
        for every in [1, 5, usize::MAX] {
            let label = format!("{label}, laid out at every {every}");
            let (bytes, report) = match every {
                5 => {
                    let options = WriteOptions::default();
                    let builder = DocumentBuilder::new().stream_to(Vec::new(), &options);
                    let mut builder = builder.expect("nothing is refused");
                    let report = self.stream(every, &mut builder);
                    (builder.finish().expect("a vector takes it"), report)
                }
                _ => {
                    let mut builder = DocumentBuilder::new();
                    let report = self.stream(every, &mut builder);
                    (builder.finish(), report)
                }
            };
            let report = report.unwrap_or_else(|error| panic!("{label}: {error}"));
            assert_eq!(report.pages(), told.pages(), "{label}");
            assert_eq!(report.warnings(), told.warnings(), "{label}");
            let streamed = authored(&label, bytes);
            are_the_same(&label, Pages::all(&streamed), Pages::all(&whole));
            let metadata = |document: &Document| format!("{:?}", document.metadata());
            assert_eq!(metadata(&streamed), metadata(&whole), "{label}");
        }
        whole
    }
}

/// A picture of one colour, of so many samples each way.
fn picture(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
    let bitmap = Bitmap {
        width,
        height,
        format: PixelFormat::Rgb8,
        stride: width as usize * 3,
        data: color.repeat((width * height) as usize),
        warnings: Vec::new(),
        premultiplied: false,
        stats: None,
        space: BitmapSpace::Srgb,
    };
    bitmap.to_png().expect("a picture")
}

/// What styles may name.
struct Shelf;

impl Resources for Shelf {
    fn fetch(
        &mut self,
        _: &str,
        reference: &str,
        _: &Limits,
    ) -> Result<(String, Vec<u8>), Unavailable> {
        match reference {
            "dots.png" => Ok((reference.to_owned(), picture(3, 3, [32, 160, 96]))),
            _ => Err(Unavailable::Missing),
        }
    }
}

/// Some of a document's pages, as they are in one that has no others.
#[derive(Clone, Copy)]
struct Pages<'a> {
    of: &'a Document,
    first: u32,
    count: u32,
}

impl<'a> Pages<'a> {
    fn all(of: &'a Document) -> Pages<'a> {
        Pages {
            of,
            first: 0,
            count: of.page_count(),
        }
    }

    fn page(&self, index: u32) -> crate::Page {
        self.of.page(self.first + index).expect("a page")
    }

    fn drawn(&self, index: u32) -> Bitmap {
        self.page(index).render(&RenderOptions::default())
    }

    fn text(&self, index: u32) -> String {
        self.page(index).text().plain_text()
    }

    /// The text of each, a space between its words.
    fn texts(&self) -> Vec<String> {
        let words = |text: String| text.split_whitespace().collect::<Vec<_>>().join(" ");
        (0..self.count)
            .map(|index| words(self.text(index)))
            .collect()
    }

    /// Which of them a page of the document is, of those before them a number below nought.
    fn told(&self, page: Option<u32>) -> Option<i64> {
        page.map(|page| i64::from(page) - i64::from(self.first))
    }

    /// Where the links of one are, to a thousandth of a point, and what they lead to.
    fn links(&self, index: u32) -> Vec<String> {
        let link = |link: crate::Link| {
            use tinker_pdf_cos::dest::{Action, Destination};
            let to = match link.target {
                Some(Action::GoTo(Destination::Explicit {
                    page_index, kind, ..
                })) => format!("{:?} {kind:?}", self.told(page_index)),
                target => format!("{target:?}"),
            };
            let rect = link.rect;
            let sides = [rect.x0, rect.y0, rect.x1, rect.y1].map(|side| format!("{side:.3}"));
            format!("{} {to}", sides.join(" "))
        };
        self.page(index).links().into_iter().map(link).collect()
    }

    /// Whether something of an element is on one of them.
    fn have(&self, element: &StructElement) -> bool {
        element.kids.iter().any(|kid| match kid {
            StructKid::Element(element) => self.have(element),
            StructKid::Content { page, .. } => {
                let here = self.first..self.first + self.count;
                page.is_some_and(|page| here.contains(&page))
            }
            StructKid::Object(_) => false,
        })
    }

    /// Every element of the structure: how deep it is, all that is said of it, and what is in
    /// it, a link being the place that it has on its page. What is in the outermost one and
    /// on none of these pages is left out, where the document has others.
    fn structure(&self) -> Vec<String> {
        let mut places = HashMap::new();
        for page in 0..self.count {
            for (at, link) in self.page(page).links().iter().enumerate() {
                places.insert(link.reference, (page, at));
            }
        }
        let Some(tree) = self.of.structure() else {
            return Vec::new();
        };
        assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
        fn below(kids: &[StructKid]) -> impl Iterator<Item = &StructElement> {
            kids.iter().rev().filter_map(|kid| match kid {
                StructKid::Element(element) => Some(&**element),
                _ => None,
            })
        }
        let of = |kid: &StructKid| match kid {
            StructKid::Element(_) => "element".to_owned(),
            StructKid::Content { page, mcid, .. } => format!("{mcid} of {:?}", self.told(*page)),
            StructKid::Object(object) => format!("link {:?}", places.get(&Some(*object))),
        };
        let is_all = self.count == self.of.page_count();
        let mut walk: Vec<(usize, &StructElement)> = Vec::new();
        walk.extend(below(&tree.kids).map(|element| (0, element)));
        let mut out = Vec::new();
        while let Some((depth, element)) = walk.pop() {
            let is_here = |element: &StructElement| depth > 0 || is_all || self.have(element);
            let kids = element.kids.iter().filter(|kid| match kid {
                StructKid::Element(element) => is_here(element),
                _ => true,
            });
            out.push(format!(
                "{depth} {} {} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                element.raw_type,
                element.standard_type,
                element.title,
                element.lang,
                element.alt,
                element.actual_text,
                element.id.as_deref().map(String::from_utf8_lossy),
                element.table,
                element.list,
                element.namespace_attributes,
                self.told(element.page),
                kids.map(of).collect::<Vec<_>>(),
            ));
            let below = below(&element.kids).filter(|element| is_here(element));
            walk.extend(below.map(|kid| (depth + 1, kid)));
        }
        out
    }
}

/// The text of each page of a document, a space between its words.
fn texts(document: &Document) -> Vec<String> {
    Pages::all(document).texts()
}

/// Holds `streamed` to have what `whole` has on as many pages: the same picture and text, and
/// as many links.
#[track_caller]
fn are_drawn_the_same(label: &str, streamed: Pages<'_>, whole: Pages<'_>) {
    assert_eq!(streamed.texts(), whole.texts(), "{label}");
    for index in 0..whole.count {
        let label = format!("{label}, page {index}");
        assert_eq!(streamed.text(index), whole.text(index), "{label}");
        let (streamed, whole) = (streamed.drawn(index), whole.drawn(index));
        assert_eq!(streamed.warnings, whole.warnings, "{label}");
        let size = |of: &Bitmap| (of.width, of.height);
        assert_eq!(size(&streamed), size(&whole), "{label}");
        assert!(streamed.data == whole.data, "{label} is another picture");
    }
}

/// Holds `streamed` to be what `whole` is: what is drawn, what it leads to and how it is told
/// to be made.
#[track_caller]
fn are_the_same(label: &str, streamed: Pages<'_>, whole: Pages<'_>) {
    are_drawn_the_same(label, streamed, whole);
    for index in 0..whole.count {
        let label = format!("{label}, page {index}");
        let structured = |pages: Pages<'_>| {
            let text = pages.page(index).structured_text();
            text.map(|text| text.plain_text())
        };
        assert_eq!(structured(streamed), structured(whole), "{label}");
        assert_eq!(streamed.links(index), whole.links(index), "{label}");
    }
    let (ours, theirs) = (streamed.structure(), whole.structure());
    for (at, (ours, theirs)) in ours.iter().zip(&theirs).enumerate() {
        assert_eq!(ours, theirs, "{label}, element {at}");
    }
    assert_eq!(ours.len(), theirs.len(), "{label}");
}

/// So many rows of a number and what is said of it.
fn numbered(rows: std::ops::RangeInclusive<usize>) -> impl Iterator<Item = Row> {
    rows.map(|number| Row::new([number.to_string(), format!("row {number}")]))
}

/// A table with a header, a footer and a caption, under text and over it.
#[test]
fn a_streamed_table_is_the_whole_one() {
    let table = Table::new()
        .caption("Squares of numbers")
        .summary("A row for each")
        .header(Row::new(["Number", "Name"]))
        .footer(Row::new([Cell::new("No more than these").span(2, 1)]))
        .row(Row::new(["0", "row 0"]));
    let made = Given::of(table, numbered(1..=30))
        .over(|layout| {
            layout
                .add(Paragraph::heading(1, "Numbers"))
                .add(Paragraph::new("and what they are"))
        })
        .under(Paragraph::new("and so on, after all of them"))
        .under("the end")
        .holds("a plain table");
    let pages = texts(&made);
    assert!(pages.len() > 4, "{pages:?}");
    assert!(
        pages[0].starts_with("Numbers and what they are"),
        "{pages:?}"
    );
    assert!(pages[pages.len() - 1].ends_with("the end"), "{pages:?}");
}

fn lined() -> Style {
    Style::new().border(Rule::solid(0.75))
}

/// Its borders, its spacing and its grounds are on each page as they are on the first,
/// borders being each its own and those that meet being one.
#[test]
fn borders_and_grounds_are_on_every_page() {
    let cell = |text: String, width: f64| Cell::new(text).style(lined().padding(width));
    let row = |number: usize| {
        let style = match number % 4 {
            0 => Style::new().background(SAND),
            1 => Style::new().declare("border", "3pt solid #2060c0"),
            _ => Style::new(),
        };
        let wide = 1.0 + (number % 3) as f64;
        Row::new([number, number * number].map(|of| cell(of.to_string(), wide))).style(style)
    };
    let table = |own: Style| {
        Table::new()
            .header(Row::new(["a", "b"].map(|text| cell(text.to_owned(), 2.0))))
            .footer(Row::new(["c", "d"].map(|text| cell(text.to_owned(), 1.0))))
            .columns([
                Column::of(40.0).style(Style::new().background(Color::rgb(208, 240, 224))),
                Column::new(),
            ])
            .style(
                own.border(Rule::of(Line::Double, 4.0).color(RED))
                    .background(SAND),
            )
    };
    let kinds = [
        ("borders apart", Style::new().cell_spacing(3.0)),
        (
            "borders with nothing between",
            Style::new().cell_spacing(0.0),
        ),
        ("borders as one", Style::new().collapsed_borders()),
        (
            "in a box of its own",
            Style::new()
                .width(110.0)
                .centered()
                .rounded(9.0)
                .padding(4.0)
                .declare("box-shadow", "2pt 2pt 1pt #808080")
                .declare("background-image", "url(dots.png)")
                .declare("outline", "1pt dashed #2060c0"),
        ),
    ];
    for (label, own) in kinds {
        let given = Given::of(table(own), (1..=22).map(row))
            .over(|layout| layout.add("before it"))
            .under("after it");
        let made = match label {
            "in a box of its own" => given.sized().holds(label),
            _ => given.holds(label),
        };
        assert!(
            made.page_count() > 4,
            "{label}: {} pages",
            made.page_count()
        );
    }
}

/// Rows that are kept together or apart, and groups that are: whole ones, some that are
/// begun and have more, and some with none.
#[test]
fn keeps_and_breaks_are_kept() {
    let row = |number: usize| {
        let style = match number {
            7 | 23 => Style::new().break_before(),
            9 | 10 | 16 => Style::new().keep_with_next(),
            18 => Style::new().break_after(),
            21 => Style::new().keep_with_previous(),
            26..=29 => Style::new().keep_with_next().keep_with_previous(),
            _ => Style::new(),
        };
        Row::new([number.to_string(), format!("row {number}")]).style(style)
    };
    let table = Table::new().header(Row::new(["Number", "Name"]));
    let made = Given::of(table.clone(), (1..=34).map(row)).holds("rows with their own breaks");
    let pages = texts(&made);
    let on = |number: usize| {
        let row = format!("row {number}");
        pages
            .iter()
            .position(|page| page.split(' ').collect::<Vec<_>>().join(" ").contains(&row))
    };
    assert!(
        on(6) < on(7) && on(18) < on(19) && on(22) < on(23),
        "{pages:?}"
    );
    assert_eq!(
        (on(9), on(10), on(16)),
        (on(10), on(11), on(17)),
        "{pages:?}"
    );

    let group = |rows: std::ops::RangeInclusive<usize>| RowGroup::new(rows.map(row));
    let none = || RowGroup::new([]);
    let together = || Style::new().keep_together();
    let rows = |rows: std::ops::RangeInclusive<usize>| rows.map(row).map(Next::Row);
    let mut body = vec![
        Next::Begun(none()),
        Next::Group(group(1..=3).style(together().background(SAND))),
        Next::Group(none().id("none").style(Style::new().break_before())),
        Next::Group(group(4..=6).style(together())),
        Next::Begun(
            group(8..=8)
                .style(Style::new().break_before().color(RED))
                .id("many"),
        ),
    ];
    body.extend(rows(9..=22));
    body.push(Next::Begun(none().style(together())));
    body.extend(rows(24..=30));
    body.push(Next::End);
    body.push(Next::Group(none()));
    body.extend(rows(31..=34));
    let table = table.row(row(0)).group(group(1..=2)).group(none());
    Given::body(body.clone())
        .table(table.clone())
        .holds("groups of rows");
    let lined = table.style(
        Style::new()
            .collapsed_borders()
            .declare("break-inside", "auto"),
    );
    Given::body(body)
        .table(lined)
        .over(|mut layout| {
            layout.stylesheet +=
                "tr, tbody { border: 1pt solid #a02020 } td { border: 2pt dotted }";
            layout.add(Paragraph::new("over it").style(Style::new().keep_with_next()))
        })
        .holds("groups of rows, their borders as one");
}

/// Cells over many rows and columns, whose rows are on one page or on many.
#[test]
fn cells_over_rows_and_columns_are_where_they_are() {
    let over =
        |text: &str, columns: u32, rows: u32| Cell::new(text).span(columns, rows).style(lined());
    let row = |number: usize| {
        let row = Row::new([Cell::new(number.to_string()).style(lined())]);
        match number {
            2 => row
                .cell(over("three rows", 1, 3))
                .cell(over("two of it", 1, 2)),
            4 => row.cell(over("beside", 1, 1)),
            7 => row.cell(over("both", 2, 1)),
            9 => row.cell(over(
                "over so many rows that no page has the room for it",
                1,
                14,
            )),
            10 => row.cell(over("in the last column", 1, 5)),
            24 => row.cell(over("past the end of all of it", 2, 90)),
            27 => Row::default(),
            _ => row,
        }
    };
    let table = Table::new()
        .header(Row::new(["a"]).cell(Cell::new("b and c").span(2, 1)))
        .columns([Column::of(20.0), Column::of(70.0), Column::new()]);
    for (label, own) in [
        ("cells over rows", Style::new()),
        (
            "cells over rows, their borders as one",
            Style::new().collapsed_borders(),
        ),
    ] {
        let made = Given::of(table.clone().style(own), (1..=30).map(row)).holds(label);
        assert!(
            made.page_count() > 3,
            "{label}: {} pages",
            made.page_count()
        );
    }

    // To the end of a group, however many rows that has.
    let open = |number: usize, text: &str| {
        Row::new([number.to_string()])
            .cell(over(text, 1, 0))
            .cell("c")
    };
    let body = [
        Next::Row(row(1)),
        Next::Begun(RowGroup::new([open(2, "the rest of the first")])),
        Next::Row(Row::new(["3", "beside"])),
        Next::Row(Row::new(["4", "beside"])),
        Next::Begun(RowGroup::new([])),
        Next::Row(open(
            5,
            "the rest of the second, which is over more than a page has",
        )),
    ];
    let more = (6..=20).map(|number| Next::Row(Row::new([number.to_string()])));
    let last = [Next::End, Next::Row(row(21)), Next::Row(open(22, "alone"))];
    Given::body(body.into_iter().chain(more).chain(last))
        .table(table)
        .holds("cells to the end of their group");
}

/// Tables with nothing in them, with one row, and with rows that fill their pages.
#[test]
fn tables_of_few_rows_and_of_full_pages_are_the_whole_ones() {
    let one = || Row::new(["one", "row"]);
    let made = Given::of(Table::new(), []).holds("a table with nothing in it");
    assert_eq!(made.page_count(), 1);
    Given::of(Table::new().style(lined()), [])
        .over(|layout| layout.add("over it"))
        .under("under it")
        .holds("nothing between text");
    let parts = || {
        Table::new()
            .caption("Of nothing")
            .header(Row::new(["a", "b"]))
            .footer(Row::new(["c", "d"]))
    };
    Given::of(parts(), []).holds("a header and a footer with nothing between them");
    Given::of(parts(), [one()]).holds("one row");
    Given::of(Table::new(), [one()]).holds("one row and nothing else");
    Given::of(Table::new(), [Row::default(), Row::default()]).holds("rows without cells");
    Given::of(Table::new(), [Row::default(), one(), Row::default()])
        .holds("a row between two without cells");
    let bodies = [
        Next::Group(RowGroup::new([])),
        Next::Group(RowGroup::new([])),
    ];
    Given::body(bodies).holds("groups without rows");

    // Rows of nine points with nothing between them, on pages with the room for eight and for
    // what is round them.
    let bare = |mut layout: Layout| {
        layout.stylesheet = "td, th { padding: 0 }".to_owned();
        layout
    };
    let page = |rows: usize, more: f64| {
        let height = 9.0 * rows as f64 + more;
        PageBox::new(170.0, 16.0 + height).with_margin(8.0)
    };
    for (label, table, rows, page) in [
        ("eight to a page", Table::new(), 8, page(8, 0.0)),
        (
            "seven and a header",
            Table::new().header(Row::new(["a", "b"])),
            7,
            page(8, 0.0),
        ),
        ("six between two", parts_of_two(), 6, page(8, 0.0)),
        (
            "six between two, in a border",
            parts_of_two().style(lined().padding(2.0)),
            6,
            page(8, 5.5),
        ),
    ] {
        let table = table.style(Style::new().cell_spacing(0.0));
        for past in [0, 1] {
            let given = Given {
                page,
                ..Given::of(table.clone(), numbered(1..=3 * rows + past)).over(bare)
            };
            let made = given.holds(&format!("{label}, and {past}"));
            assert_eq!(made.page_count(), 3 + past as u32, "{label}, and {past}");
        }
        // With a line that has no room there under it.
        let given = Given {
            page,
            ..Given::of(table, numbered(1..=2 * rows))
                .over(bare)
                .under("under it")
        };
        let made = given.holds(&format!("{label}, and a line"));
        assert_eq!(made.page_count(), 3, "{label}");
    }
}

fn parts_of_two() -> Table {
    Table::new()
        .header(Row::new(["a", "b"]))
        .footer(Row::new(["c", "d"]))
}

/// Rows that no page has the room for, by their text, by a stated height, and by one that
/// cannot be broken.
#[test]
fn rows_higher_than_a_page_go_on_to_the_next() {
    let long = "a text that is over more lines than there are on a page, and is on many ".repeat(9);
    let row = |number: usize| {
        let row = Row::new([number.to_string(), format!("row {number}")]);
        match number {
            4 => row.cell(Paragraph::new(long.clone())),
            9 => row.style(Style::new().height(250.0).background(SAND)),
            12 => row.cell(
                Division::new().style(Style::new().height(130.0).keep_together().background(BLUE)),
            ),
            15 => row.style(Style::new().keep_together()).cell(long.clone()),
            _ => row,
        }
    };
    let table = || {
        Table::new()
            .header(Row::new(["Number", "Name", "More"]))
            .footer(Row::new(["The end"]))
    };
    for (label, own) in [
        ("high rows", Style::new()),
        (
            "high rows, their borders as one",
            lined().collapsed_borders(),
        ),
        (
            "high rows in no more than one line",
            lined().keep_together(),
        ),
    ] {
        let made = Given::of(table().style(own), (1..=20).map(row))
            .over(|layout| layout.add(Paragraph::new("over it")))
            .holds(label);
        assert!(
            made.page_count() > 12,
            "{label}: {} pages",
            made.page_count()
        );
    }
}

/// Text from the right, in a table whose first column is on the right, and in one of whose
/// cells some are and others are not: which way the table and its groups go is by all of
/// them.
#[test]
fn directions_are_those_of_all_of_the_table() {
    let word = "\u{5e9}\u{5dc}\u{5d5}\u{5dd} (1) ";
    let right = || Style::new().right_to_left();
    let row = |number: usize| Row::new([format!("{word}{number}"), format!("and {number}")]);
    let table = || {
        Table::new()
            .header(Row::new([word, "beside it"]))
            .columns([Column::of(90.0)])
    };
    Given::of(table().style(right()), (1..=24).map(row)).holds("a table from the right");
    Given::of(table(), (1..=24).map(|number| row(number).style(right())))
        .holds("rows from the right in a table from the left");
    let mixed = |number: usize| {
        let style = match number % 7 {
            0 | 3 | 5 => right(),
            _ => Style::new(),
        };
        Row::new([word, "x"].map(|text| Cell::new(text).style(style.clone())))
    };
    let group = |rows: std::ops::RangeInclusive<usize>| RowGroup::new(rows.map(mixed));
    let mut body = vec![
        Next::Begun(group(1..=2)),
        Next::Group(group(3..=3)),
        Next::Begun(RowGroup::new([])),
    ];
    body.extend((4..=30).map(mixed).map(Next::Row));
    Given::body(body)
        .table(table().footer(row(0).style(right())))
        .over(|layout| layout.language("he").style(right()))
        .holds("cells that go both ways");
}

/// Pictures that are in many rows or in one, and links to rows that are there already, to
/// some that are still to come, to one that never does, and to others' pages.
#[test]
fn pictures_and_links_are_those_of_the_whole_one() {
    let seal = Image::new(picture(8, 4, [160, 32, 32])).alt("a seal");
    let row = |number: usize| {
        let place = |number: usize| format!("#row-{number}");
        let own = Image::new(picture(4 + number as u32, 6, [number as u8, 32, 160]));
        let same = Image::new(picture(8, 4, [160, 32, 32])).decorative();
        let links = Paragraph::new(Span::new("next ").link(&place(number + 1)))
            .add(Span::new("before ").link(&place(number.saturating_sub(3))))
            .add(Span::new("last ").link("#last"))
            .add(Span::new("site").link("https://example.org/"));
        let cell = match number % 3 {
            0 => Cell::new(own.alt("its own")).add(seal.clone()),
            1 => Cell::new(seal.clone().style(Style::new().width(12.0))),
            _ => Cell::new(same),
        };
        let row = Row::new([cell, links.into()]).id(&format!("row-{number}"));
        match number % 5 {
            0 => row.style(Style::new().declare("background-image", "url(dots.png)")),
            _ => row,
        }
    };
    let table = Table::new()
        .id("table")
        .header(Row::new([
            Cell::new(seal.clone()),
            Cell::new(Span::new("last").link("#last")),
        ]))
        .footer(Row::new([
            Cell::new("under them").id("foot"),
            Cell::new(Span::new("the table").link("#table")),
        ]));
    let made = Given::of(table.clone(), (1..=20).map(row))
        .over(|layout| {
            layout
                .add(Paragraph::new(Span::new("to the 9th").link("#row-9")).id("top"))
                .add(seal.clone())
        })
        .under(Paragraph::new(Span::new("to the top").link("#top")).id("last"))
        .under(Paragraph::new(Span::new("nowhere").link("#none")))
        .holds("pictures and links");
    let all: Vec<String> = (0..made.page_count())
        .flat_map(|page| Pages::all(&made).links(page))
        .collect();
    assert!(all.len() > 80, "{all:?}");

    // An id that two rows have is the first's, and one that an element with no text has is
    // that of no place.
    let row = |number: usize| {
        let to = ["twice", "empty", "here", "foot"][number % 4];
        let link = Span::new(format!("to {to}")).link(&format!("#{to}"));
        let row = Row::new([Cell::new(link), Cell::new(number.to_string())]);
        match number {
            6 | 15 => row.id("twice"),
            9 => row.cell(Division::new().id("empty").style(Style::new().height(4.0))),
            21 => row.id("here"),
            _ => row,
        }
    };
    let made = Given::of(
        table.header(Row::default().cell("1").cell("2").cell("3")),
        (1..=26).map(row),
    )
    .holds("the same id twice, and one of nothing");
    let tree = made.structure().expect("a structure tree");
    assert!(!tree.elements().is_empty());
}

/// What a style sheet says of a row by where it is among the others, and what is counted
/// over them.
#[test]
fn selectors_and_counters_go_on_over_the_rows() {
    let sheet = "table { counter-reset: row group }
        tbody { counter-increment: group; counter-reset: own }
        tbody > tr { counter-increment: row own }
        tbody td:first-child::before {
          content: counter(row) '/' counters(own, '.') '/' counter(group) ' ' }
        tr:nth-child(3n + 2) { background: #f0ecd0 }
        tr:nth-child(4 of .odd) { color: #a02020 }
        tr:first-child td { border-top: 1pt solid #2060c0 }
        .odd + tr td { padding-left: 6pt }
        .late ~ tr { font-weight: bold }
        tbody:nth-of-type(2) td { text-decoration: underline }
        tbody + tbody > tr:first-of-type { background: #d0f0e0 }
        .under::before { content: 'after ' counter(row) ' ' }";
    let row = |number: usize| {
        let row = Row::new([format!("row {number}"), "x".to_owned()]);
        let row = if number % 2 == 1 {
            row.class("odd")
        } else {
            row
        };
        if number == 11 {
            row.class("late")
        } else {
            row
        }
    };
    let table = Table::new()
        .header(Row::new(["a", "b"]))
        .footer(Row::new(["all"]));
    let with = |mut layout: Layout| {
        layout.stylesheet += sheet;
        layout
    };
    let made = Given::of(table.clone(), (1..=26).map(row))
        .over(with)
        .under(Paragraph::new("them").class("under"))
        .holds("rows that are counted");
    let pages = texts(&made);
    assert!(pages.concat().contains("26/26/1 row 26"), "{pages:?}");
    assert!(pages.concat().contains("after 26 them"), "{pages:?}");
    let mut body: Vec<Next> = Vec::new();
    for group in 0..6 {
        let rows = 5 * group + 1..=5 * group + 1 + group % 3;
        body.push(Next::Begun(RowGroup::new(rows.map(row))));
        body.extend((5 * group + 4..=5 * group + 5).map(row).map(Next::Row));
    }
    let made = Given::body(body)
        .table(table)
        .over(with)
        .under(Paragraph::new("them").class("under"))
        .holds("rows that are counted, in groups");
    let pages = texts(&made);
    assert!(pages.concat().contains("24/5/6 row 30"), "{pages:?}");
    // Pages end in a row that is the first there is, and no more rows are gone after them.
    let high = |number: usize| {
        let high = Division::new().style(Style::new().height(500.0));
        Row::new([Cell::new(format!("row {number}")), Cell::new(high)])
    };
    let rows = (1..=9).map(|number| match number % 3 {
        2 => high(number),
        _ => row(number),
    });
    let made = Given::of(Table::new().header(Row::new(["a", "b"])), rows)
        .over(with)
        .holds("rows that are counted, some higher than a page");
    let pages = texts(&made);
    assert!(pages.len() > 6, "{pages:?}");
    assert!(pages.concat().contains("9/9/1 row 9"), "{pages:?}");
}

/// Everything that a cell may have in it: boxes at a side and columns, lists and other
/// tables, boxes that are moved, turned, seen through or cut, and one placed in its cell.
#[test]
fn what_is_in_a_cell_is_what_it_is_anywhere() {
    let words = "words that are beside it and under it where they are more than it is high ";
    let square = |side: Side| {
        let style = Style::new().float(side).width(14.0).height(14.0);
        Division::new().style(style.background(BLUE))
    };
    let cell = |number: usize| -> Cell {
        match number % 12 {
            1 => Cell::new(square(Side::Left)).add(words),
            2 => Cell::new(square(Side::Right)).add("few"),
            3 => Division::new()
                .style(
                    Style::new()
                        .columns(2)
                        .column_gap(4.0)
                        .column_rule(Rule::solid(0.5)),
                )
                .add(words)
                .into(),
            4 => List::numbered_from(3).items(["three", "four"]).into(),
            5 => Table::new()
                .header(Row::new(["in", "it"]))
                .rows(numbered(1..=2))
                .style(lined().collapsed_borders())
                .into(),
            6 => Division::new()
                .style(
                    Style::new()
                        .declare("transform", "rotate(8deg)")
                        .background(SAND),
                )
                .add("turned")
                .into(),
            7 => Paragraph::new(words)
                .style(
                    Style::new()
                        .height(12.0)
                        .declare("overflow", "hidden")
                        .rounded(3.0),
                )
                .into(),
            8 => Paragraph::new("seen through")
                .style(Style::new().declare("opacity", "0.4").background(RED))
                .into(),
            9 => Cell::new("placed")
                .style(Style::new().declare("position", "relative"))
                .add(
                    Division::new().add("x").style(
                        Style::new()
                            .declare("position", "absolute")
                            .declare("right", "1pt")
                            .declare("top", "2pt")
                            .background(SAND),
                    ),
                ),
            10 => Paragraph::new(words)
                .style(Style::new().align(Align::Justify))
                .into(),
            11 => Cell::new(
                Paragraph::new("moved").style(
                    Style::new()
                        .declare("position", "relative")
                        .declare("left", "6pt"),
                ),
            ),
            _ => Cell::new(Paragraph::new("large").style(Style::new().font_size(19.0)))
                .style(Style::new().vertical_align(VerticalAlign::Bottom)),
        }
    };
    let row = |number: usize| {
        let mid = Style::new().vertical_align(VerticalAlign::Middle);
        Row::new([
            Cell::new(number.to_string()).style(mid),
            cell(number),
            "x".into(),
        ])
    };
    let table = Table::new()
        .header(Row::new(["No.", "What is in it", "x"]))
        .columns([Column::of(Length::Percent(15.0)), Column::of(100.0)]);
    let made = Given::of(table, (1..=25).map(row)).holds("cells of every kind");
    assert!(made.page_count() > 5, "{} pages", made.page_count());
}

/// Headers and footers that are on one page only, or are too high to be on each, a caption
/// under the table, and rows that are not seen.
#[test]
fn headers_footers_and_captions_are_where_they_would_be() {
    let row = |number: usize| {
        let row = Row::new([number.to_string(), format!("row {number}")]);
        match number % 6 {
            1 => row.style(Style::new().declare("visibility", "hidden")),
            2 => row.style(Style::new().height(17.0)),
            4 => row.style(Style::new().declare("visibility", "collapse")),
            5 => row.style(Style::new().declare("opacity", "0.5").background(SAND)),
            _ => row,
        }
    };
    let table = || {
        Table::new()
            .caption("What it shows")
            .header(Row::new(["a", "b"]).style(Style::new().background(SAND)))
            .header(Row::new([Cell::new("over both").span(2, 1)]))
            .footer(Row::new(["c", "d"]))
            .style(lined())
    };
    let below = Style::new().declare("caption-side", "bottom");
    let high = Row::new(["high"]).style(Style::new().height(40.0));
    for (label, table) in [
        ("a header once", table().repeat_header(false)),
        ("a footer once", table().repeat_footer(false)),
        (
            "both once",
            table()
                .repeat_header(false)
                .repeat_footer(false)
                .style(below),
        ),
        ("a header that is too high", table().header(high.clone())),
        ("a footer that is too high", table().footer(high)),
        (
            "borders of a header, as one",
            table()
                .style(Style::new().collapsed_borders())
                .columns([20.0]),
        ),
    ] {
        Given::of(table, (1..=26).map(row))
            .over(|mut layout| {
                layout.stylesheet += "th { border-bottom: 2pt solid #2060c0 }";
                layout.add("over it")
            })
            .under("under it")
            .holds(label);
    }
}

/// What is over a table and under it: boxes at a side that reach down beside it, one that is
/// round all of the document, breaks, and text that goes on over pages.
#[test]
fn what_is_round_a_table_is_as_it_would_be() {
    let long = "text over the table and under it, that is on more than one of the pages ".repeat(5);
    let table = || {
        Table::new()
            .header(Row::new(["Number", "Name"]))
            .footer(Row::new(["", "end"]))
    };
    let aside = |side: Side| {
        let style = Style::new().float(side).width(30.0).height(50.0);
        Division::new().add("aside").style(style.background(SAND))
    };
    Given::of(table(), numbered(1..=20))
        .over(|layout| {
            let framed = lined()
                .padding(5.0)
                .background(Color::rgb(224, 236, 248))
                .rounded(8.0);
            layout
                .style(framed)
                .add(Paragraph::new(long.clone()))
                .add(aside(Side::Left))
        })
        .under(aside(Side::Right))
        .under(Paragraph::new(long.clone()))
        .holds("a frame round all of it");
    Given::of(table(), numbered(1..=20))
        .over(|layout| layout.add(Paragraph::new("alone").style(Style::new().break_after())))
        .under(Paragraph::new("alone").style(Style::new().break_before()))
        .under(super::super::Break::Page)
        .under(Table::new().row(Row::new(["another"])))
        .holds("a table between breaks");
    let apart = Style::new().break_before().margin(Edges::sides(9.0, 0.0));
    Given::of(table().style(apart), numbered(1..=20))
        .over(|layout| layout.add(Paragraph::new(long.clone()).style(Style::new().columns(2))))
        .under(Paragraph::new("with it").style(Style::new().keep_with_previous()))
        .holds("a table with a break of its own");
    // Lines that are kept with it, and a table that is higher than what is left of the page.
    let kept = |text: &str| Paragraph::new(text).style(Style::new().keep_with_next());
    Given::of(table(), numbered(1..=12))
        .over(|layout| {
            let lines = (1..=6).map(|line| Paragraph::new(format!("line {line}")));
            layout
                .add_all(lines)
                .add_all(["kept", "with", "it"].map(kept))
        })
        .holds("a table that goes on to the next page with what is over it");
}

/// What ends a table that is streamed, with parts of so many rows, and at which call: none of
/// its rows, where it is one of the others. Its pages, where it is whole.
fn ended(given: &Given, every: usize) -> (String, Option<usize>) {
    let said = |error: LayoutError| format!("{error:?}");
    let mut builder = DocumentBuilder::new();
    let (over, table, mut shelf) = (given.over.clone(), given.table.clone(), Shelf);
    let stream = over.stream_table_with(table, given.page, &mut builder, &mut shelf);
    let mut stream = match stream {
        Ok(stream) => stream,
        Err(error) => return (said(error), None),
    };
    for (at, next) in given.body.iter().cloned().enumerate() {
        let given = match next {
            Next::Row(row) => stream.row(row),
            Next::Group(group) => stream.group(group),
            Next::Begun(group) => stream.begin_group(group),
            Next::End => {
                stream.end_group();
                Ok(())
            }
        };
        let laid = match (at + 1) % every {
            0 => given.and_then(|()| stream.lay_out(true)),
            _ => given,
        };
        if let Err(error) = laid {
            // And it is told again by whatever is asked of it.
            let error = said(error);
            let again = [
                stream.row(Row::new(["more"])),
                stream.group(RowGroup::new([])),
                stream.below("more"),
                stream.finish().map(|_| ()),
            ];
            for again in again {
                assert_eq!(again.map_err(said), Err(error.clone()));
            }
            return (error, Some(at));
        }
    }
    for more in given.under.iter().cloned() {
        stream.below(more).expect("nothing is asked of it yet");
    }
    let ended = stream.finish();
    let error = ended.map_or_else(said, |report| format!("{} pages", report.pages()));
    (error, None)
}

/// **A table is refused by name where its pages would turn on the rows to come**, with the
/// row that asks, however its parts are cut.
#[test]
fn a_table_that_needs_the_rows_to_come_is_refused_by_name() {
    let declared = |property: &str, value: &str| Style::new().declare(property, value);
    let table = || Table::new().header(Row::new(["Number", "Name"]));
    let given = |table: Table| Given::of(table, numbered(0..=24));
    let with = |style: &'static str| {
        given(table()).over(move |mut layout| {
            layout.stylesheet += style;
            layout
        })
    };
    // The eighth of them, in place of that row, and one that has it in its last cell.
    let eighth = |row: Row| {
        let mut given = given(table());
        given.body[8] = Next::Row(row);
        given
    };
    let own = |style: Style| {
        let cell = Cell::new(Division::new().add("own").style(style));
        eighth(Row::new(["8"]).cell(cell))
    };
    let asks = |asked: &'static str| NotStreamed::StillToCome { asked };
    let absolute = || declared("position", "absolute").declare("top", "3pt");
    let cases: Vec<(&str, Given, Option<usize>, NotStreamed)> = vec![
        (
            "at a side",
            given(table().style(Style::new().float(Side::Left))),
            None,
            NotStreamed::Table,
        ),
        (
            "out of the flow",
            given(table().style(absolute())),
            None,
            NotStreamed::Table,
        ),
        (
            "no table",
            given(table().style(declared("display", "block"))),
            None,
            NotStreamed::Table,
        ),
        (
            "not there",
            given(table().style(declared("display", "none"))),
            None,
            NotStreamed::Table,
        ),
        (
            "in columns",
            given(table()).over(|layout| layout.style(Style::new().columns(2))),
            None,
            NotStreamed::Table,
        ),
        (
            "rows that are a header",
            with("tbody { display: table-header-group }").table(Table::new()),
            Some(0),
            NotStreamed::Row,
        ),
        (
            "a row that is none",
            eighth(Row::new(["8"]).style(declared("display", "block"))),
            Some(8),
            NotStreamed::Row,
        ),
        (
            "a row of the style sheet",
            with("tbody::before { content: 'before'; display: table-row }"),
            None,
            NotStreamed::Row,
        ),
        (
            "text of the style sheet in no row",
            with("tbody::after { content: 'after' }"),
            None,
            NotStreamed::Row,
        ),
        (
            "cut by what it is in",
            with("html, body { overflow: hidden }"),
            None,
            NotStreamed::Clipped,
        ),
        (
            "more cells than columns",
            eighth(Row::new(["8", "x", "too many"])),
            Some(8),
            NotStreamed::Columns { columns: 2 },
        ),
        (
            "on every page",
            own(declared("position", "fixed")),
            Some(8),
            NotStreamed::Positioned,
        ),
        (
            "on the first page",
            own(absolute()),
            Some(8),
            NotStreamed::Positioned,
        ),
        (
            "on the first page, from under it",
            given(table()).under(Division::new().add("own").style(absolute())),
            None,
            NotStreamed::Positioned,
        ),
        (
            "by the end of all of it",
            given(table()).over(|layout| {
                let last = declared("position", "absolute").declare("bottom", "0");
                layout
                    .style(declared("position", "relative"))
                    .add(Division::new().add("own").style(last))
            }),
            None,
            NotStreamed::Height,
        ),
        (
            "by the end of its rows",
            with("tr:nth-last-child(2) { color: red }"),
            Some(0),
            asks(":nth-last-child()"),
        ),
        (
            "by the last of its groups",
            with("tbody:last-child { color: red }"),
            None,
            asks(":last-child"),
        ),
        (
            "by a count of them",
            with(
                "table { counter-reset: row } tr { counter-increment: row }
                tfoot td::after { content: counter(row) }",
            ),
            None,
            asks("counter()"),
        ),
    ];
    for (label, given, row, why) in cases {
        let given = match label {
            "by a count of them" => {
                let table = given.table.clone().footer(Row::new(["all", "of them"]));
                given.table(table)
            }
            _ => given,
        };
        let expected = format!("{:?}", LayoutError::Table { row, why });
        for every in [1, 7, usize::MAX] {
            let (error, at) = ended(&given, every);
            assert_eq!(error, expected, "{label}, at every {every}");
            if let (Some(row), Some(at)) = (row, at) {
                assert!(at >= row, "{label}: told by row {at} of row {row}");
            }
        }
    }
}

/// Characters that the encoding of a face does not have: each has the code that it would have
/// were all of them there, as far as there are codes, and one with none or with no glyph is
/// told of once for each time that it is written, however many pages have the header again.
#[test]
fn characters_have_the_codes_they_would_have() {
    let some = |from: u32| {
        (from..from + 12)
            .filter_map(char::from_u32)
            .collect::<String>()
    };
    let row = |number: u32| {
        let text = match number % 2 {
            0 => some(0x3b1 + number / 2),
            _ => some(0x4e00 + 12 * number),
        };
        let style =
            Style::new().declare("font-weight", if number % 3 == 0 { "700" } else { "400" });
        Row::new([number.to_string(), text]).style(style)
    };
    let table = Table::new().header(Row::new(["\u{416}\u{4e01}", "a"]));
    let own = Style::new().font_family("serif");
    let made = Given::of(table, (1..=44).map(row))
        .over(|layout| layout.style(own))
        .holds("characters of many scripts");
    assert!(made.page_count() > 3, "{} pages", made.page_count());
}

/// **Where nothing may be seen through a colour is what paper shows there** (ISO 19005-1
/// 6.4), in the rows, in what is on every page and in the borders that are one: each element
/// is counted once, as those of the whole table are, and nothing is refused for its colour.
/// What has no such colour, an `opacity` or a shadow, is refused as often as there; and in
/// part 2, which has transparency, there is none of either.
#[test]
fn colours_are_as_paper_has_them_where_none_is_seen_through() {
    use tinker_pdf_cos::{ArchivalLevel, ArchivalPart, ArchivalProfile, DeviceSpace};
    let archival = |part: ArchivalPart| {
        DocumentBuilder::archival(ArchivalProfile {
            part,
            level: Some(ArchivalLevel::A),
            destination_profile: pdfa_support::srgb_like(),
            destination_space: DeviceSpace::Rgb,
            output_condition: "Custom".to_owned(),
            language: Some("en".to_owned()),
        })
    };
    let glass = |css: &'static str| {
        let row = |number: usize| {
            let row = Row::new([number.to_string(), format!("row {number}")]);
            match number % 4 {
                0 => row.class("glass"),
                1 => row.class("tinted"),
                _ if number == 11 => row.class("late"),
                _ => row,
            }
        };
        let table = Table::new()
            .header(Row::new(["Number", "Name"]).class("glass"))
            .footer(Row::new(["", "the end"]).class("tinted"));
        Given::of(table, (1..=26).map(row))
            .over(|mut layout| {
                layout.stylesheet += ".glass { color: rgb(0 0 160 / 0.6) }
                    .glass td, .glass th { border: 1pt solid rgb(160 0 0 / 0.5) }
                    .tinted { background: rgb(0 160 0 / 0.25) }
                    .tinted td:first-child { background: rgb(160 0 160 / 0.4) }";
                layout.stylesheet += css;
                layout.add("over it")
            })
            .under(Paragraph::new("under it").class("glass"))
    };
    let collapsed = "table { border-collapse: collapse; border: 2pt solid rgb(0 0 0 / 0.3) }";
    let shadows = "tr { box-shadow: 1pt 1pt rgb(0 0 0 / 0.5) } .late ~ tr { opacity: 0.7 }
        .tinted td { text-shadow: 1pt 1pt rgb(0 0 0 / 0.2); opacity: 0.4 }";
    for (label, css, refused) in [
        ("borders apart", "", 0),
        ("borders as one", collapsed, 0),
        ("with shadows", shadows, 7),
    ] {
        let given = glass(css);
        for part in [ArchivalPart::One, ArchivalPart::Two] {
            let label = format!("{label}, in part {part:?}");
            let mut whole = archival(part);
            let told = given.whole_on(&mut whole);
            let refusals = whole.refusals().to_vec();
            let kept = whole.finish_archival().expect("it is one to be kept");
            let kept = authored(&label, kept);
            assert!(kept.page_count() > 3, "{label}");
            let counted = |of: &str| {
                told.iter().find_map(|warning| match warning {
                    ArchiveWarning::UnimplementedProperty { property, elements } => {
                        (*property == of).then_some(*elements)
                    }
                    _ => None,
                })
            };
            let is_one = part == ArchivalPart::One;
            // One for each alpha that there is.
            assert_eq!(refusals.len(), if is_one { refused } else { 0 }, "{label}");
            assert_eq!(counted("background-color").is_some(), is_one, "{label}");
            // The cells of six rows and of the header, and the line under the table.
            assert_eq!(counted("color"), is_one.then_some(2 * 7 + 1), "{label}");
            for every in [1, 5, usize::MAX] {
                let label = format!("{label}, laid out at every {every}");
                let mut streamed = archival(part);
                let report = given.stream(every, &mut streamed);
                let report = report.expect("it is laid out");
                assert_eq!(report.warnings(), told, "{label}");
                assert_eq!(streamed.refusals(), refusals, "{label}");
                assert_eq!(streamed.archival_refusal(), None, "{label}");
                let streamed = authored(&label, streamed.finish());
                are_the_same(&label, Pages::all(&streamed), Pages::all(&kept));
            }
        }
        // And where there is transparency each is seen through, on every page.
        given.holds(label);
    }
}

/// A face with a range of weights, of which each row asks for another: each is written once,
/// when it is met.
#[test]
fn faces_are_at_the_weights_that_the_rows_ask_for() {
    let face = include_bytes!("../../../../tinker-pdf-font/tests/variable/variable-glyf.ttf");
    let row = |number: u32| {
        let weight = 100 + 40 * (number * 7 % 20);
        let style = Style::new().declare("font-weight", &weight.to_string());
        Row::new([number.to_string(), "aAbB".to_owned()]).style(style)
    };
    let table = Table::new().header(Row::new(["AB", "ab"]));
    Given::of(table, (1..=30).map(row))
        .over(|layout| {
            let own = Style::new().font_family("Var");
            layout.font(Font::new("Var", face.to_vec())).style(own)
        })
        .holds("a face of many weights");
}

/// A builder that writes to `sink` as it goes.
fn into<W: std::io::Write + Send + 'static>(sink: W) -> StreamedBuilder<W> {
    let builder = DocumentBuilder::new().stream_to(sink, &WriteOptions::default());
    builder.expect("nothing is refused")
}

/// What `calls` make of a document that is written at its end, and of one that is as it is
/// made.
fn both(label: &str, calls: impl Fn(&mut DocumentBuilder)) -> [Document; 2] {
    let mut whole = DocumentBuilder::new();
    calls(&mut whole);
    let mut written = into(Vec::new());
    calls(&mut written);
    let written = written.finish().expect("a vector takes it");
    [(whole.finish(), "at its end"), (written, "as it is made")]
        .map(|(bytes, how)| authored(&format!("{label}, written {how}"), bytes))
}

/// **A document has as many of them as its caller likes, and pages of its caller's own.** Each
/// table is what it is alone, on the pages after those there are, though the others and the
/// caller have fonts and pictures of the same names, elements of the same numbers and of the
/// same `id`s; and the document's title is the one that it was given first.
#[test]
fn a_document_has_more_than_one_and_pages_of_its_callers() {
    let link = |to: &str| Paragraph::new(Span::new(to).link(&format!("#{to}")));
    let tables = [([160, 32, 32], 1..=18), ([32, 96, 192], 40..=60)].map(|(color, rows)| {
        let seal = move || Cell::new(Image::new(picture(8, 4, color)).alt("a seal"));
        let rows = numbered(rows).map(move |row| row.cell(seal()));
        Given::of(parts_of_two().id("table"), rows)
            .over(|layout| layout.add(link("table")).add(link("end")))
            .under(Paragraph::new("the end").id("end"))
    });
    let [first, second] = tables;
    let second = second.over(|layout| {
        let own = Style::new().font_family("serif").font_size(8.0);
        layout.title("Another").language("fr").style(own)
    });
    let wholes = [&first, &second].map(|given| authored("alone", given.whole().0));
    let own = |builder: &mut DocumentBuilder, order: u64| {
        builder.add_base_font(b"F", b"Courier");
        builder.add_page(100.0, 50.0, |page| {
            page.tagged_with(&Tag::new(b"P").keyed(1, order), |page| {
                page.text(b"F", 9.0, 5.0, 5.0, &format!("its caller's {order}"));
            });
        });
    };
    let made = both("two tables", |builder| {
        own(builder, 1);
        for (order, given) in [(2, &first), (3, &second)] {
            given.stream(5, builder).expect("it is laid out");
            own(builder, order);
        }
    });
    for document in &made {
        let mut first = 1;
        for whole in &wholes {
            let count = whole.page_count();
            let of = Pages {
                of: document,
                first,
                count,
            };
            are_the_same("in one document", of, Pages::all(whole));
            let own = Pages {
                first: first + count,
                count: 1,
                ..of
            };
            assert!(
                own.texts()[0].starts_with("its caller's"),
                "{:?}",
                own.texts()
            );
            first += count + 1;
        }
        assert_eq!(document.page_count(), first);
        assert_eq!(document.metadata().title.as_deref(), Some("A table"));
        // What its caller has under one number is one element, on the pages round the tables.
        let tree = document.structure().expect("a structure tree");
        let own = tree.elements().into_iter().filter(|element| {
            let text = element
                .kids
                .iter()
                .filter(|kid| matches!(kid, StructKid::Content { .. }));
            element.raw_type == "P" && text.count() == 3
        });
        assert_eq!(own.count(), 1);
    }
}

/// **What a call was given with a style that CSS does not have is not in the table**, and the
/// table goes on with what comes next. One that has it from the start is not begun.
#[test]
fn a_style_that_css_does_not_have_is_left_out_by_itself() {
    let wrong = || Style::new().declare("colour", "red");
    let is_told = |told: Result<(), LayoutError>| {
        let error = told.expect_err("it has none of it");
        assert!(matches!(&error, LayoutError::Style { property, .. } if property == "colour"));
    };
    let mut builder = DocumentBuilder::new();
    for (layout, table) in [
        (set().style(wrong()), Table::new()),
        (
            set().add(Paragraph::new("over").style(wrong())),
            Table::new(),
        ),
        (set(), Table::new().style(wrong())),
        (set(), Table::new().header(Row::new(["a"]).style(wrong()))),
        (
            set(),
            Table::new().row(Row::new([Cell::new("a").style(wrong())])),
        ),
        (set(), Table::new().group(RowGroup::new([]).style(wrong()))),
        (set(), Table::new().columns([Column::new().style(wrong())])),
    ] {
        is_told(
            layout
                .stream_table(table, small(), &mut builder)
                .map(|_| ()),
        );
    }
    assert_eq!(builder.pages_there(), 0);
    let table = Table::new().row(Row::new(["1"]));
    let begun = set().stream_table(table, small(), &mut builder);
    let mut stream = begun.expect("it is begun");
    let inner = Paragraph::new("within").style(wrong());
    is_told(stream.row(Row::new([Cell::new(inner)])));
    is_told(stream.group(RowGroup::new([
        Row::new(["not it"]),
        Row::new(["nor"]).style(wrong()),
    ])));
    is_told(stream.begin_group(RowGroup::new([Row::new(["nor it"])]).style(wrong())));
    is_told(stream.below(Paragraph::new("nor this").style(wrong())));
    let rows = [
        Row::new(["2"]),
        Row::new(["nor that"]).style(wrong()),
        Row::new(["not met"]),
    ];
    is_told(stream.rows(rows));
    stream.row(Row::new(["3"])).expect("it goes on");
    stream.below("4").expect("it goes on");
    let report = stream.finish().expect("it is laid out");
    assert_eq!(report.pages(), 1);
    let document = authored("rows without a style that is none", builder.finish());
    assert_eq!(texts(&document), ["1 2 3 4"]);
}

/// What takes so many bytes of a file, and is full then.
struct Full(usize);

impl std::io::Write for Full {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let left = self.0.checked_sub(bytes.len());
        self.0 = left.ok_or(std::io::ErrorKind::StorageFull)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// **A table ends where its document has no room left**, and each call says so from then on:
/// no row is laid out for a file that is not there.
#[test]
fn a_table_ends_where_its_document_is_full() {
    let mut builder = into(Full(3_000));
    let long = "a row that is over some lines ".repeat(9);
    let mut stream = set()
        .stream_table(Table::new(), small(), &mut builder)
        .expect("it is begun");
    let given = (0..400).find_map(|at| Some((at, stream.row(Row::new([long.clone()])).err()?)));
    let (at, error) = given.expect("it is full before the last of them");
    assert!(at > 0, "the first is on no page yet");
    let is_full = |told: LayoutError| matches!(told, LayoutError::Sink(kind) if kind == std::io::ErrorKind::StorageFull);
    assert!(is_full(error));
    assert!(stream.row(Row::new(["more"])).is_err_and(is_full));
    assert!(stream.group(RowGroup::new([])).is_err_and(is_full));
    assert!(stream.below("more").is_err_and(is_full));
    assert!(stream.finish().is_err_and(is_full));
    // Nor is another begun on it.
    let another = set().stream_table(Table::new(), small(), &mut builder);
    assert!(another.is_err_and(is_full));
    let error = builder.finish().err().map(|error| error.kind());
    assert_eq!(error, Some(std::io::ErrorKind::StorageFull));
}

/// **A table that is broken off leaves the pages that are done**, which are as they would be
/// had it gone on; the document goes on after them, and has no link to what never came.
#[test]
fn a_table_that_is_broken_off_leaves_its_pages() {
    let row = |number: usize| {
        let next = Span::new("next").link(&format!("#row-{}", number + 1));
        let row = Row::new([Cell::new(number.to_string()), Cell::new(next)]);
        row.id(&format!("row-{number}"))
    };
    let given = Given::of(parts_of_two(), (1..=60).map(row));
    let whole = authored("all of it", given.whole().0);
    let made = both("a table that is broken off", |builder| {
        let layout = given.over.clone();
        let stream = layout.stream_table(given.table.clone(), given.page, builder);
        let mut stream = stream.expect("it is begun");
        stream.rows((1..=30).map(row)).expect("they are rows");
        stream.lay_out(true).expect("they are laid out");
        drop(stream);
        builder.add_page(100.0, 50.0, |_| {});
    });
    for document in &made {
        let count = document.page_count() - 1;
        assert!(count > 2 && count < whole.page_count(), "{count} pages");
        let of = |of| Pages {
            of,
            first: 0,
            count,
        };
        are_drawn_the_same("broken off", of(document), of(&whole));
        let links = |pages: Pages<'_>| (0..count).flat_map(|at| pages.links(at)).collect();
        let [ours, mut theirs]: [Vec<String>; 2] = [links(of(document)), links(of(&whole))];
        // The last of them leads to the page that is not there.
        theirs.pop();
        assert_eq!(ours, theirs);
        assert_eq!(texts(document)[count as usize], "");
    }
}

/// The elements that steps write, whatever is in them, and none for what is in none.
#[test]
fn steps_are_the_elements_that_they_write() {
    let row = |text: &str| {
        Row::new([
            Cell::new(text),
            Cell::new(Table::new().row(Row::new(["in"]))),
        ])
    };
    let rows = [row("one"), Row::default(), row("two")].map(|row| row.element.steps());
    let elements = elements_of(rows.concat()).into_iter();
    assert_eq!(elements.map(Element::steps).collect::<Vec<_>>(), rows);
    assert_eq!(
        elements_of(vec![Step::Text("in none".to_owned()), Step::Close]).len(),
        0
    );
    let weights = rows.iter().map(|row| weight_of(row).expect("no style"));
    let [one, none, two] = weights.collect::<Vec<_>>()[..] else {
        panic!("three rows");
    };
    assert_eq!((none, one), (ELEMENT, two));
    assert!(one > 6 * ELEMENT, "{one}");
}

/// How many tables are put together, which is few of those that there are.
const ROUNDS: usize = 8;

/// Numbers in no order, which are the same each time.
struct Dice(u32);

impl Dice {
    fn next(&mut self, bound: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) % bound
    }

    /// Whether one of so many is met.
    fn one_in(&mut self, many: u32) -> bool {
        self.next(many) == 0
    }

    fn of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.next(all.len() as u32) as usize]
    }
}

/// Some of what may be declared of any of a table's boxes.
fn declared_at_random(dice: &mut Dice, all: &[(&str, &str)], most: u32) -> Style {
    let declared = 0..dice.next(most + 1);
    declared.fold(Style::new(), |style, _| {
        let (property, value) = dice.of(all);
        style.declare(property, value)
    })
}

/// A table with rows of every kind, in groups or in none, under a sheet with some rules.
fn at_random(dice: &mut Dice) -> Given {
    const ANY: [(&str, &str); 14] = [
        ("background", "#f0ecd0"),
        ("color", "#a02020"),
        ("opacity", "0.6"),
        ("position", "relative"),
        ("top", "3pt"),
        ("transform", "rotate(4deg)"),
        ("font-size", "11pt"),
        ("letter-spacing", "0.5pt"),
        ("direction", "rtl"),
        ("visibility", "hidden"),
        ("vertical-align", "bottom"),
        ("height", "31pt"),
        ("text-align", "right"),
        ("overflow", "hidden"),
    ];
    const RULES: [(&str, &str); 5] = [
        ("border", "1pt solid #2060c0"),
        ("border", "3pt double"),
        ("border-top", "2pt dashed #a02020"),
        ("border-bottom", "4pt solid #20a060"),
        ("border-left", "2pt solid"),
    ];
    const BREAKS: [(&str, &str); 6] = [
        ("break-inside", "avoid"),
        ("break-before", "page"),
        ("break-after", "page"),
        ("break-before", "avoid"),
        ("break-after", "avoid"),
        ("break-inside", "auto"),
    ];
    const SHEETS: [&str; 8] = [
        "tr:nth-child(2n) td { background: #e0e8f8 }",
        "tr:first-child td { border-top: 2pt solid }",
        "tr + tr td { padding-top: 3pt }",
        "table { counter-reset: row } tbody tr { counter-increment: row }
         tbody td:first-child::before { content: counter(row) '. ' }",
        "tr:nth-of-type(3n + 1) { font-weight: bold }",
        ".x ~ tr { color: #2060c0 }",
        "tbody + tbody td { border-left: 1pt solid }",
        "td { orphans: 1; widows: 1 }",
    ];
    let columns = 1 + dice.next(3);
    let words = "some words that are in a cell and go on for as long as they are there ";
    let cell = |dice: &mut Dice, across: u32, down: u32| {
        let text = match dice.next(6) {
            0 => words.repeat(1 + dice.next(3) as usize),
            1 => String::new(),
            _ => words[..dice.next(30) as usize].to_owned(),
        };
        let mut style = declared_at_random(dice, &ANY, 1);
        if dice.one_in(4) {
            style = style.and(declared_at_random(dice, &RULES, 2));
        }
        let square = |float: Side| {
            let style = Style::new().float(float).width(9.0).height(11.0);
            Division::new().style(style.background(BLUE))
        };
        let cell = match dice.next(18) {
            0 => Cell::new(Division::new().style(Style::new().height(f64::from(dice.next(90))))),
            1 => Cell::new(List::bulleted().items(["a", "b"])),
            2 => Cell::new(Image::new(picture(6, 9, [160, 96, 32])).alt("a picture")),
            3 => Cell::new(square(Side::Left)).add(text),
            4 => Cell::new(square(Side::Right)),
            5 => Cell::new(Table::new().rows(numbered(1..=dice.next(3) as usize))),
            6 => Cell::new(Paragraph::new(
                Span::new(text).link(dice.of(&["#one", "#two", "#no"])),
            )),
            7 => Cell::new(Paragraph::new(text).id(dice.of(&["one", "two"]))),
            _ => Cell::new(text),
        };
        cell.span(across, down).style(style)
    };
    // A row, under others whose cells reach so many rows down into it.
    let row = |dice: &mut Dice, reach: &mut Vec<u32>| {
        let mut cells: Vec<Cell> = Vec::new();
        let end = if dice.one_in(9) {
            dice.next(columns + 1)
        } else {
            columns
        };
        let mut column = 0;
        while column < end {
            let free = reach[column as usize..]
                .iter()
                .take_while(|down| **down == 0);
            let free = free.count() as u32;
            let (across, down) = match free {
                0 => (1, 0),
                _ if dice.one_in(7) => (1 + dice.next(free.min(2)), dice.of(&[0, 2, 2, 3, 9])),
                _ => (1, 1),
            };
            if free > 0 {
                cells.push(cell(dice, across, down));
                let reach = &mut reach[column as usize..(column + across) as usize];
                reach.fill(if down == 0 { u32::MAX } else { down });
            }
            column += across;
        }
        if dice.one_in(200) {
            cells.push(cell(dice, 1, 1));
        }
        reach
            .iter_mut()
            .for_each(|down| *down = down.saturating_sub(1));
        let mut style = match dice.one_in(3) {
            true => declared_at_random(dice, &ANY, 2),
            false => Style::new(),
        };
        if dice.one_in(4) {
            style = style.and(declared_at_random(dice, &BREAKS, 2));
        }
        if dice.one_in(6) {
            style = style.and(declared_at_random(dice, &RULES, 2));
        }
        let row = Row::new(cells).style(style);
        if dice.one_in(5) {
            row.class("x")
        } else {
            row
        }
    };
    let heads = |dice: &mut Dice| -> Vec<Row> {
        let rows = 0..dice.next(3);
        rows.map(|_| Row::new((0..columns).map(|_| cell(dice, 1, 1)).collect::<Vec<_>>()))
            .collect()
    };
    let mut table = Table::new();
    for row in heads(dice) {
        table = table.header(row);
    }
    for row in heads(dice) {
        table = table.footer(row);
    }
    if dice.one_in(2) {
        table = table.caption("a caption");
    }
    table = table.columns([Column::new().times(columns)]);
    table = table.style(match dice.one_in(2) {
        true => Style::new().collapsed_borders(),
        false => Style::new().cell_spacing(f64::from(dice.next(4))),
    });
    table = table.style(declared_at_random(dice, &RULES, 2));
    table = table.style(declared_at_random(dice, &ANY, 2));
    // As the whole one has it, which a height is stated by.
    table = table.style(Style::new().declare("box-sizing", "border-box"));
    table = table
        .repeat_header(!dice.one_in(4))
        .repeat_footer(!dice.one_in(4));
    let mut body = Vec::new();
    let mut reach = vec![0; columns as usize];
    for _ in 0..dice.next(26) {
        let mut group = |dice: &mut Dice| {
            reach.fill(0);
            let rows: Vec<Row> = (0..dice.next(4)).map(|_| row(dice, &mut reach)).collect();
            let style = declared_at_random(dice, &ANY, 1);
            let style = style.and(declared_at_random(dice, &BREAKS, 1));
            RowGroup::new(rows).style(style.and(declared_at_random(dice, &RULES, 1)))
        };
        body.push(match dice.next(16) {
            0 => Next::Group(group(dice)),
            1 => Next::Begun(group(dice)),
            2 if matches!(body.last(), Some(Next::Begun(_))) => Next::End,
            _ => {
                if matches!(body.last(), Some(Next::Group(_) | Next::End)) {
                    reach.fill(0);
                }
                Next::Row(row(dice, &mut reach))
            }
        });
    }
    let sheet = dice.of(&SHEETS);
    let mut given = Given::body(body).table(table).over(|mut layout| {
        layout.stylesheet += sheet;
        layout
    });
    if dice.one_in(2) {
        given = given.over(|layout| layout.add(Paragraph::new(words)));
    }
    if dice.one_in(3) {
        given = given.over(|layout| layout.style(lined().padding(4.0)));
    }
    if dice.one_in(4) {
        let aside = Style::new().float(Side::Left).width(24.0).height(66.0);
        given = given.over(|layout| layout.add(Division::new().style(aside.background(SAND))));
    }
    given.page = PageBox::new(170.0, f64::from(90 + 10 * dice.next(8))).with_margin(8.0);
    if dice.one_in(2) {
        given = given.under(Paragraph::new(words));
    }
    given
}

/// Tables put together in no order, whichever of what they may be they are: each is the whole
/// one, or is refused, for the same however its parts are cut.
#[test]
fn tables_put_together_at_random_are_the_whole_ones() {
    let mut dice = Dice(0x2545_F491);
    let mut held = 0;
    for number in 0..ROUNDS {
        let given = at_random(&mut dice);
        let label = format!("table {number}");
        let ended = [1, usize::MAX].map(|every| ended(&given, every).0);
        assert_eq!(ended[0], ended[1], "{label}");
        if ended[0].ends_with(" pages") {
            given.holds(&label);
            held += 1;
        }
    }
    assert!(held > ROUNDS / 2, "{held} of {ROUNDS}");
}
