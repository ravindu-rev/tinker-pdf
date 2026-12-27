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
/// its colour and image, over that, where it may be seen through, and none under it; and a
/// cell, a row or a row group that nothing is seen through has nothing under it.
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
    let row = |y: f64| {
        let (cell, row) = ([0.0, y, 20.0, 12.0], [0.0, y, 40.0, 12.0]);
        [part("one", cell, one), part("group", row, whole)]
    };
    assert_eq!(parts_of(&laid.pages[0]), [row(0.0), row(12.0)].concat());
    let boxes = laid.pages[0].boxes.iter();
    let colours: Vec<u8> = boxes.map(|part| part.background.a).collect();
    assert_eq!(colours, [0, 100, 0, 100]);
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

/// A box whose background is told from any other by a number.
fn coloured(mut style: ComputedStyle, number: u8) -> ComputedStyle {
    style.background_color = Color {
        r: number,
        g: 0,
        b: 0,
        a: 200,
    };
    style
}

/// Every background on a page, and on what the page has again, by its number.
fn backgrounds(page: &Page) -> Vec<(u8, [f64; 4])> {
    let again = page.repeated.iter().flat_map(|again| &again.boxes);
    let boxes = page.boxes.iter().chain(again);
    let seen = boxes.filter(|part| part.background.a != 0);
    seen.map(|part| (part.background.r, [part.x, part.y, part.width, part.height]))
        .collect()
}

/// A table of three columns, the cells as far apart as is said, with a row group, 1, whose
/// rows are 2, 3 and 4: the first has a cell over two rows and one over two columns, the
/// second nothing more, and the third one cell, without two.
fn of_three_rows(across: f64, down: f64) -> BoxNode {
    let row = |number: u8, cells: Vec<BoxNode>| {
        BoxNode::element(coloured(styled(Display::TableRow), number), cells)
    };
    let rows = vec![
        row(
            2,
            vec![cell_of("aa").with_span(1, 2), cell_of("bb").with_span(2, 1)],
        ),
        row(3, vec![cell_of("cc"), cell_of("dd")]),
        row(4, vec![cell_of("ee")]),
    ];
    let group = BoxNode::element(coloured(styled(Display::TableRowGroup), 1), rows);
    let mut style = coloured(styled(Display::Table), 9);
    style.border_spacing = BorderSpacing {
        horizontal: across,
        vertical: down,
    };
    BoxNode::element(style, vec![group])
}

/// **In the space between cells that are apart nothing is seen but the table's own ground**
/// (§17.6.1): a row's and a row group's are painted in each cell that begins in them, all of
/// it however many rows it is in, and in the place of one that is missing.
#[test]
fn between_cells_that_are_apart_only_the_tables_ground_is_seen() {
    let laid = run(&of_three_rows(3.0, 2.0), 200.0, 400.0);
    let page = backgrounds(&laid.pages[0]);
    let table = (9, [0.0, 0.0, 72.0, 44.0]);
    let mut expected = vec![table];
    let rows = [
        (2, vec![[3.0, 2.0, 20.0, 26.0], [26.0, 2.0, 43.0, 12.0]]),
        (3, vec![[26.0, 16.0, 20.0, 12.0], [49.0, 16.0, 20.0, 12.0]]),
        // The two that it has not are one box, as wide as both and what is between them.
        (4, vec![[3.0, 30.0, 20.0, 12.0], [26.0, 30.0, 43.0, 12.0]]),
    ];
    for (row, cells) in rows {
        for own in [1, row] {
            expected.extend(cells.iter().map(|cell| (own, *cell)));
        }
    }
    assert_eq!(page, expected);
}

/// **Where they are not apart a row is painted in one piece**, and a row group too: what is
/// parted would be seen to be at the edges. A row that a cell goes through is not one piece,
/// for what is under that cell is all of the row that it begins in.
#[test]
fn a_row_of_cells_with_no_space_between_them_is_one_piece() {
    let laid = run(&of_three_rows(0.0, 0.0), 200.0, 400.0);
    let whole = [0.0, 0.0, 60.0, 36.0];
    let expected = vec![
        (9, whole),
        (1, whole),
        (2, [0.0, 0.0, 20.0, 24.0]),
        (2, [20.0, 0.0, 40.0, 12.0]),
        (3, [20.0, 12.0, 20.0, 12.0]),
        (3, [40.0, 12.0, 20.0, 12.0]),
        (4, [0.0, 24.0, 60.0, 12.0]),
    ];
    assert_eq!(backgrounds(&laid.pages[0]), expected);
    // With space between the rows alone each is a piece, and the row group is in as many.
    let mut children = Vec::new();
    for body in ["aa bb", "cc dd"] {
        let cells = body.split(' ').map(cell_of).collect();
        children.push(BoxNode::element(
            coloured(styled(Display::TableRow), 2),
            cells,
        ));
    }
    let group = BoxNode::element(coloured(styled(Display::TableRowGroup), 1), children);
    let mut style = styled(Display::Table);
    style.border_spacing.vertical = 5.0;
    let laid = run(&BoxNode::element(style, vec![group]), 200.0, 400.0);
    let rows = [[0.0, 5.0, 40.0, 12.0], [0.0, 22.0, 40.0, 12.0]];
    let expected = rows.map(|row| [(1, row), (2, row)]).concat();
    assert_eq!(backgrounds(&laid.pages[0]), expected);
}

/// The image of a row group and of a row is positioned in all of the box, whose edges are
/// those of its first cell and its last, and a header that a page has again is so painted
/// there.
#[test]
fn a_rows_image_is_positioned_in_the_row_and_seen_in_its_cells() {
    let cells = |body: &str| body.split(' ').map(cell_of).collect::<Vec<_>>();
    let own = |name: &str, display| pictured(styled(display), name);
    let mut kept_head = kept(Display::TableHeaderGroup);
    kept_head = pictured(kept_head, "head");
    let head = BoxNode::element(kept_head, vec![row_of(cells("aa bb"))]);
    let row = || BoxNode::element(own("row", Display::TableRow), cells("cc dd"));
    let mut style = styled(Display::Table);
    style.border_spacing = BorderSpacing {
        horizontal: 3.0,
        vertical: 2.0,
    };
    let rows = (0..5).map(|_| row()).collect();
    let body = BoxNode::element(styled(Display::TableRowGroup), rows);
    let laid = run(&BoxNode::element(style, vec![head, body]), 200.0, 64.0);
    assert_eq!(laid.pages.len(), 2);
    let at = |name: &str, y: f64| {
        let area = [3.0, y, 43.0, 12.0];
        [
            part(name, [3.0, y, 20.0, 12.0], area),
            part(name, [26.0, y, 20.0, 12.0], area),
        ]
    };
    for (page, count) in [(0, 3), (1, 2)] {
        let mut expected = at("head", 2.0).to_vec();
        for row in 0..count {
            expected.extend(at("row", 16.0 + 14.0 * f64::from(row)));
        }
        let mut parts = parts_of(&laid.pages[page]);
        parts.sort_by(|a, b| a.1[1].total_cmp(&b.1[1]).then(a.1[0].total_cmp(&b.1[0])));
        assert_eq!(parts, expected, "page {page}");
    }
}
