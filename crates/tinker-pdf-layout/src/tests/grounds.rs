//! The background images of a table's columns and column groups, which each cell in them has its
//! part of (CSS 2.2 §17.5.1): what they are positioned in is the whole of the box, as a page
//! or a column has that.
//!
//! A letter is ten points wide and a line twelve high.

use super::*;
use crate::Page;
use tinker_pdf_css::property::{BorderSpacing, Image, ImageRef};

/// A box with a background image that is found by its name.
fn pictured(mut style: ComputedStyle, name: &str) -> ComputedStyle {
    style.background_image = Some(Image::Url(ImageRef {
        href: name.to_string(),
        base: None,
    }));
    style
}

fn column(name: &str) -> BoxNode {
    let style = styled(Display::TableColumn);
    let style = match name {
        "" => style,
        name => pictured(style, name),
    };
    BoxNode::element(style, Vec::new())
}

/// Every box with an image on a page, and on what the page has again: the image's name, the
/// box's own place and size, and those of what the image is positioned in.
type Part = (String, [f64; 4], Option<[f64; 4]>);

fn parts_of(page: &Page) -> Vec<Part> {
    let again = page.repeated.iter().flat_map(|again| &again.boxes);
    let boxes = page.boxes.iter().chain(again);
    let parts = boxes.filter_map(|part| {
        let layer = part.image.as_ref()?;
        let Image::Url(image) = &layer.image else {
            return None;
        };
        let area = layer
            .area
            .map(|area| [area.x, area.y, area.width, area.height]);
        let place = [part.x, part.y, part.width, part.height];
        Some((image.href.clone(), place, area))
    });
    parts.collect()
}

fn part(name: &str, place: [f64; 4], area: [f64; 4]) -> Part {
    (name.to_string(), place, Some(area))
}

fn rows(count: usize) -> Vec<BoxNode> {
    let row = |at: usize| row_of(vec![cell_of("aa"), cell_of("bb"), cell_of(&at.to_string())]);
    (1..=count).map(row).collect()
}

/// **An image is positioned in the whole of the column or the group** and painted over each
/// cell that begins in it, however many rows and columns that spans: from the top of the first
/// row to the bottom of the last, without the spacing round them.
#[test]
fn a_columns_image_is_positioned_in_all_of_the_column() {
    let group = BoxNode::element(
        pictured(styled(Display::TableColumnGroup), "group"),
        vec![column(""), column("second")],
    );
    let mut style = styled(Display::Table);
    style.border_spacing = BorderSpacing {
        horizontal: 3.0,
        vertical: 2.0,
    };
    let wide = cell_of("dd").with_span(2, 1);
    let high = cell_of("aa").with_span(1, 2);
    let table = vec![
        group,
        column("third"),
        row_of(vec![high, cell_of("bb"), cell_of("cc")]),
        row_of(vec![wide]),
        row_of(vec![cell_of("ee"), cell_of("ff"), cell_of("gg")]),
    ];
    let tree = BoxNode::element(block(), vec![para("over"), BoxNode::element(style, table)]);
    let laid = run(&tree, 300.0, 400.0);
    conserved(&tree, &laid);
    assert_eq!(laid.warnings, []);
    // Three columns of twenty with three between them, and three rows of twelve with two.
    let (group, second, third) = (
        [3.0, 14.0, 43.0, 40.0],
        [26.0, 14.0, 20.0, 40.0],
        [49.0, 14.0, 20.0, 40.0],
    );
    let expected = vec![
        part("group", [3.0, 14.0, 20.0, 26.0], group),
        part("group", [26.0, 14.0, 20.0, 12.0], group),
        part("second", [26.0, 14.0, 20.0, 12.0], second),
        part("third", [49.0, 14.0, 20.0, 12.0], third),
        part("group", [26.0, 28.0, 43.0, 12.0], group),
        part("second", [26.0, 28.0, 43.0, 12.0], second),
        part("group", [3.0, 42.0, 20.0, 12.0], group),
        part("group", [26.0, 42.0, 20.0, 12.0], group),
        part("second", [26.0, 42.0, 20.0, 12.0], second),
        part("third", [49.0, 42.0, 20.0, 12.0], third),
    ];
    assert_eq!(parts_of(&laid.pages[0]), expected);
}

/// **On each page it is positioned in what that has of the column**, with the header and the
/// footer that are there again, and on those the image is the same one.
#[test]
fn on_each_page_an_image_is_positioned_in_the_columns_part_of_it() {
    let head = |body: &str| row_of(vec![cell_of(body), cell_of("h"), cell_of("h")]);
    let mut style = bordered(styled(Display::Table), 4.0);
    style.border_spacing.vertical = 2.0;
    let table = |display: Option<[Display; 2]>| {
        let mut table = vec![column("one")];
        let ends = display.map(|kinds| kinds.map(kept));
        if let Some([head_style, _]) = &ends {
            table.push(BoxNode::element(head_style.clone(), vec![head("H")]));
        }
        table.push(group_of(Display::TableRowGroup, rows(8)));
        if let Some([_, foot_style]) = &ends {
            table.push(BoxNode::element(foot_style.clone(), vec![head("F")]));
        }
        BoxNode::element(style.clone(), table)
    };
    // Rows of twelve with two between them on pages of eighty: five under the border and the
    // spacing of the first, and three on the second.
    let laid = run(&table(None), 200.0, 80.0);
    assert_eq!(laid.pages.len(), 2);
    for (page, (top, height, count)) in [(6.0, 68.0, 5), (0.0, 40.0, 3)].into_iter().enumerate() {
        let area = [4.0, top, 20.0, height];
        let cells = (0..count).map(|at| {
            let y = top + 14.0 * f64::from(at);
            part("one", [4.0, y, 20.0, 12.0], area)
        });
        let expected: Vec<Part> = cells.collect();
        assert_eq!(parts_of(&laid.pages[page]), expected, "page {page}");
    }
    // With both on each page there is room for them and three rows.
    let ends = Some([Display::TableHeaderGroup, Display::TableFooterGroup]);
    let laid = run(&table(ends), 200.0, 84.0);
    assert_eq!(laid.pages.len(), 3);
    for (page, count) in [3, 3, 2].into_iter().enumerate() {
        let of_all = f64::from(count + 2);
        let area = [4.0, 6.0, 20.0, 14.0 * of_all - 2.0];
        let mut parts = parts_of(&laid.pages[page]);
        parts.sort_by(|a, b| a.1[1].total_cmp(&b.1[1]));
        let cells = (0..count + 2).map(|at| {
            let y = 6.0 + 14.0 * f64::from(at);
            part("one", [4.0, y, 20.0, 12.0], area)
        });
        assert_eq!(parts, cells.collect::<Vec<_>>(), "page {page} of three");
    }
}

/// It is what a column of a multi-column container has of the table as well, and each table in
/// another has its own.
#[test]
fn in_columns_an_image_is_positioned_in_what_each_has_of_the_table() {
    let mut children = vec![column("one")];
    children.extend(rows(5));
    let mut style = styled(Display::Table);
    style.border_spacing = BorderSpacing::ZERO;
    let table = BoxNode::element(style.clone(), children);
    let set = BoxNode::element(multicol(Some(2), None, Some(10.0)), vec![table.clone()]);
    let laid = run(
        &BoxNode::element(block(), vec![para("over"), set]),
        210.0,
        400.0,
    );
    let areas = |parts: Vec<Part>| -> Vec<([f64; 2], Option<[f64; 4]>)> {
        let parts = parts.into_iter();
        parts
            .map(|(_, place, area)| ([place[0], place[1]], area))
            .collect()
    };
    let (first, second) = ([0.0, 12.0, 20.0, 36.0], [110.0, 12.0, 20.0, 24.0]);
    assert_eq!(
        areas(parts_of(&laid.pages[0])),
        [
            ([0.0, 12.0], Some(first)),
            ([0.0, 24.0], Some(first)),
            ([0.0, 36.0], Some(first)),
            ([110.0, 12.0], Some(second)),
            ([110.0, 24.0], Some(second)),
        ]
    );

    let cell = |inside: Vec<BoxNode>| BoxNode::element(styled(Display::TableCell), inside);
    let outer = vec![
        column("two"),
        row_of(vec![cell(vec![table]), cell_of("x")]),
        row_of(vec![cell_of("y"), cell_of("z")]),
    ];
    let laid = run(&BoxNode::element(style, outer), 210.0, 400.0);
    let parts = parts_of(&laid.pages[0]).into_iter();
    let (parts, own) = parts.partition(|(name, ..)| name == "two");
    let whole = Some([0.0, 0.0, 50.0, 72.0]);
    assert_eq!(areas(parts), [([0.0, 0.0], whole), ([0.0, 60.0], whole)]);
    let inner = Some([0.0, 0.0, 20.0, 60.0]);
    let expected: Vec<_> = (0..5)
        .map(|at| ([0.0, 12.0 * f64::from(at)], inner))
        .collect();
    assert_eq!(areas(own), expected);
}

/// What is over a column is painted over its image: a row group has its own ground, in all of
/// its colour and image, over that, where it may be seen through; and a cell, a row or a row
/// group that nothing is seen through has nothing under it.
#[test]
fn the_ground_of_a_row_group_is_over_a_columns_image() {
    let mut see_through = tinted(styled(Display::TableRowGroup));
    see_through.background_color.a = 100;
    let table = |group: ComputedStyle, row: ComputedStyle, cell: ComputedStyle| {
        let cells = vec![BoxNode::element(cell, vec![text("aa")]), cell_of("bb")];
        let rows = vec![
            row_of(vec![cell_of("cc"), cell_of("dd")]),
            BoxNode::element(row, cells),
        ];
        let mut style = styled(Display::Table);
        style.border_spacing = BorderSpacing::ZERO;
        BoxNode::element(style, vec![column("one"), BoxNode::element(group, rows)])
    };
    let [group, row, cell] = [
        Display::TableRowGroup,
        Display::TableRow,
        Display::TableCell,
    ]
    .map(styled);
    let names = |tree: &BoxNode| -> Vec<String> {
        let parts = parts_of(&run(tree, 200.0, 400.0).pages[0]);
        parts.into_iter().map(|(name, ..)| name).collect()
    };
    let both = ["one", "one"];
    assert_eq!(
        names(&table(group.clone(), row.clone(), cell.clone())),
        both
    );
    let covered = table(tinted(group.clone()), row.clone(), cell.clone());
    assert_eq!(names(&covered), [""; 0]);
    let covered = table(group.clone(), tinted(row.clone()), cell.clone());
    assert_eq!(names(&covered), ["one"]);
    let covered = table(group.clone(), row.clone(), tinted(cell.clone()));
    assert_eq!(names(&covered), ["one"]);

    let over = table(pictured(see_through, "group"), row, cell);
    let laid = run(&over, 200.0, 400.0);
    let (whole, one) = ([0.0, 0.0, 40.0, 24.0], [0.0, 0.0, 20.0, 24.0]);
    let first = ("group".to_string(), whole, None);
    let cells = |y: f64| {
        let place = [0.0, y, 20.0, 12.0];
        [part("one", place, one), part("group", place, whole)]
    };
    let expected: Vec<Part> = std::iter::once(first)
        .chain(cells(0.0))
        .chain(cells(12.0))
        .collect();
    assert_eq!(parts_of(&laid.pages[0]), expected);
    let boxes = laid.pages[0].boxes.iter();
    let colours: Vec<u8> = boxes.map(|part| part.background.a).collect();
    assert_eq!(colours, [100, 0, 100, 0, 100]);
}

/// The parts are what is painted for a box and the box has none of its own: where each box is
/// has a cell's under it and not a column's.
#[test]
fn a_columns_box_is_not_among_those_of_a_page() {
    let mut children = vec![column("one")];
    children.extend(rows(2));
    let tree = BoxNode::element(styled(Display::Table), children);
    let mut options = Options::new(200.0, 400.0);
    options.framed = true;
    let laid = layout(&tree, &METRICS, &options, &Limits::DEFAULT).expect("it is laid out");
    let frames = laid.pages[0].frames.as_ref().expect("they are asked for");
    let drawn = frames
        .iter()
        .filter(|frame| frame.kind == FrameKind::Drawing);
    assert_eq!(drawn.count(), 2);
    let boxes = frames
        .iter()
        .filter(|frame| matches!(frame.kind, FrameKind::Box { .. }));
    // The table, two rows and six cells.
    assert_eq!(boxes.count(), 9);
}
