//! What is higher than a page, in whatever it is: `css-break-3` §4.1 and §4.4.
//!
//! A line is twelve points high and a page sixty, so that a picture of a hundred and fifty
//! is on three pages, as much further up on each as a page is high.

use super::*;

/// A picture as a box of its own, twenty points wide.
fn picture_of(high: f64) -> BoxNode {
    let mut style = block();
    style.width = basis(20.0);
    BoxNode::replaced(style, Intrinsic::raster(20.0, high)).with_anchor(9)
}

/// The same on a line.
fn inline_picture(high: f64) -> BoxNode {
    BoxNode::replaced(base(), Intrinsic::raster(20.0, high)).with_anchor(9)
}

/// Where the top of the picture is on each page, and what of the page it is drawn on: first
/// what the document has there, and then what the page has again.
type Slices = Vec<(Vec<(f64, (f64, f64))>, Vec<(f64, (f64, f64))>)>;

fn slices(laid: &Layout) -> Slices {
    let of = |page: &crate::Page| -> Vec<(f64, (f64, f64))> {
        let pictures = page
            .replaced
            .iter()
            .filter(|picture| picture.anchor == Some(9));
        let on = |picture: &crate::ReplacedFragment| {
            let cut = page.cuts.iter().find(|cut| cut.anchor == 9);
            let cut = cut.map_or((f64::NEG_INFINITY, f64::INFINITY), |cut| {
                (cut.y, cut.height)
            });
            (picture.y, cut)
        };
        pictures.map(on).collect()
    };
    let pages = laid.pages.iter();
    pages
        .map(|page| (of(page), page.repeated.iter().flat_map(of).collect()))
        .collect()
}

/// A picture of a hundred and fifty points from the top of `first` on.
fn on_three_pages(first: usize, pages: usize) -> Slices {
    let mut slices = vec![(vec![], vec![]); pages];
    slices[first].0 = vec![(0.0, (0.0, 60.0))];
    slices[first + 1].1 = vec![(-60.0, (0.0, 60.0))];
    slices[first + 2].1 = vec![(-120.0, (0.0, 60.0))];
    slices
}

/// **A picture that no page has room for is on each page that has some of it**, in a table's
/// cell, in a flex item along either axis, in a column, in a float and by itself, as a box and
/// on a line: each slice is a page's height further up than the one before, and cut where the
/// page ends. It is the document's once.
#[test]
fn a_picture_higher_than_a_page_is_sliced_in_every_context() {
    let on_a_line = || BoxNode::element(block(), vec![inline_picture(150.0)]);
    for (kind, picture) in [("a box", picture_of(150.0)), ("on a line", on_a_line())] {
        let cell = BoxNode::element(styled(Display::TableCell), vec![picture.clone()]);
        let mut columns = block();
        columns.column_count = ColumnCount::Count(2);
        let flex = |along| {
            let mut container = flex_container(along, FlexWrap::NoWrap);
            container.align_items = AlignItems::FlexStart;
            BoxNode::element(container, vec![picture.clone()])
        };
        let nested = BoxNode::element(
            styled(Display::TableCell),
            vec![table_of(vec![row_of(vec![cell.clone(), cell_of("n")])])],
        );
        for (round, node) in [
            ("nothing", picture.clone()),
            ("a cell", table_of(vec![row_of(vec![cell])])),
            ("a cell in a cell", table_of(vec![row_of(vec![nested])])),
            ("a flex row", flex(FlexDirection::Row)),
            ("a flex column", flex(FlexDirection::Column)),
            ("a column", BoxNode::element(columns, vec![picture.clone()])),
            (
                "a float",
                BoxNode::element(floated(Float::Left, 20.0), vec![picture.clone()]),
            ),
        ] {
            let tree = BoxNode::element(block(), vec![node, para("z")]);
            let laid = run(&tree, 100.0, 60.0);
            conserved(&tree, &laid);
            assert_eq!(
                slices(&laid)[..3],
                on_three_pages(0, 3),
                "{kind} in {round}"
            );
            let about_bands = |(warning, _): &&(Warning, usize)| {
                matches!(
                    warning,
                    Warning::TableRowTallerThanPage
                        | Warning::FlexLineTallerThanPage
                        | Warning::ColumnTallerThanPage
                )
            };
            assert_eq!(
                laid.warnings.iter().find(about_bands),
                None,
                "{kind} in {round}"
            );
        }
    }
}

/// What is after it in the document is under the end of it, and what is beside it is cut
/// between its own lines, where the page ends in both.
#[test]
fn what_is_beside_and_after_a_sliced_picture_is_whole_on_its_pages() {
    let mut top = styled(Display::TableCell);
    top.vertical_align = VerticalAlign::Top;
    let cell = |inside: Vec<BoxNode>| BoxNode::element(top.clone(), inside);
    let mut beside = block();
    beside.width = basis(10.0);
    let beside = BoxNode::element(beside, vec![text("a b c d e f g")]);
    let row = row_of(vec![
        cell(vec![picture_of(150.0), para("u")]),
        cell(vec![beside]),
    ]);
    let tree = BoxNode::element(block(), vec![table_of(vec![row]), para("z")]);
    let laid = run(&tree, 100.0, 64.0);
    conserved(&tree, &laid);
    // Five lines are sixty high, and the sixth would end at seventy-two.
    let tops =
        ["a", "e", "f", "g", "u", "z"].map(|line| (page_of(&laid, line), placed(&laid, line).1));
    let expected = [
        (0, 0.0),
        (0, 48.0),
        (1, 0.0),
        (1, 12.0),
        (2, 26.0),
        (2, 38.0),
    ];
    assert_eq!(tops, expected);
    let expected = [
        (vec![(0.0, (0.0, 60.0))], vec![]),
        (vec![], vec![(-60.0, (0.0, 64.0))]),
        (vec![], vec![(-124.0, (0.0, 64.0))]),
    ];
    assert_eq!(slices(&laid), expected);
}

/// A picture that a page has room for is not cut: the page of the band that has none for it
/// ends over it, as it ends over a line.
#[test]
fn a_picture_in_a_band_is_whole_where_a_page_has_room_for_it() {
    let lines = |count: usize| (0..count).map(|_| para("l"));
    let mut inside: Vec<BoxNode> = lines(3).collect();
    inside.push(picture_of(40.0));
    inside.extend(lines(3));
    let cell = BoxNode::element(styled(Display::TableCell), inside);
    let laid = laid_on(&table_of(vec![row_of(vec![cell])]), 60.0);
    let whole = (f64::NEG_INFINITY, f64::INFINITY);
    let expected = [
        (vec![], vec![]),
        (vec![(0.0, whole)], vec![]),
        (vec![], vec![]),
    ];
    assert_eq!(slices(&laid), expected);
}

fn laid_on(node: &BoxNode, high: f64) -> Layout {
    let tree = BoxNode::element(block(), vec![node.clone()]);
    let laid = run(&tree, 100.0, high);
    conserved(&tree, &laid);
    laid
}

/// **A band in a band, and a box of lines on a line, are broken between the lines in them**
/// (`css-break-3` §4.1: a line box too high for its page may be split in the inline blocks on
/// it), and nothing of them is on two pages.
#[test]
fn what_holds_lines_is_broken_between_them() {
    let lines: Vec<BoxNode> = ('a'..='l').map(|line| para(&line.to_string())).collect();
    let cell = |inside: Vec<BoxNode>| BoxNode::element(styled(Display::TableCell), inside);
    let inner = table_of(vec![row_of(vec![cell(lines.clone())])]);
    let stands = BoxNode::element(styled(Display::InlineBlock), lines.clone());
    let along = flex_container(FlexDirection::Column, FlexWrap::NoWrap);
    for (kind, node) in [
        (
            "a table in a cell",
            table_of(vec![row_of(vec![cell(vec![inner])])]),
        ),
        ("on a line", BoxNode::element(block(), vec![stands.clone()])),
        (
            "on a line in a cell",
            table_of(vec![row_of(vec![cell(vec![stands])])]),
        ),
        (
            "in a flex column",
            BoxNode::element(along, vec![BoxNode::element(block(), lines)]),
        ),
    ] {
        let laid = laid_on(&node, 62.0);
        let tops = |page: &crate::Page| -> Vec<(String, f64)> {
            let runs = page.runs.iter().filter(|run| !run.text.trim().is_empty());
            runs.map(|run| (run.text.clone(), run.y - BASELINE))
                .collect()
        };
        let pages: Vec<Vec<(String, f64)>> = laid.pages.iter().map(tops).collect();
        let expected: Vec<Vec<(String, f64)>> = [("abcde"), ("fghij"), ("kl")]
            .iter()
            .map(|page| {
                let lines = page.chars().enumerate();
                lines
                    .map(|(at, line)| (line.to_string(), 12.0 * at as f64))
                    .collect()
            })
            .collect();
        assert_eq!(pages, expected, "{kind}");
        assert!(laid
            .pages
            .iter()
            .all(|page| page.repeated.is_empty() && page.cuts.is_empty()));
    }
}

/// A letter that no page has room for is on each that has some of it, and is read once.
#[test]
fn a_letter_higher_than_a_page_is_sliced_and_read_once() {
    let mut huge = base();
    huge.font_size = 100.0;
    let letter = BoxNode::text(huge, "x").with_anchor(9);
    let cell = BoxNode::element(styled(Display::TableCell), vec![letter.clone()]);
    for node in [
        table_of(vec![row_of(vec![cell])]),
        BoxNode::element(block(), vec![letter]),
    ] {
        let laid = laid_on(&node, 60.0);
        assert_eq!(laid.text(), "x");
        let own = |page: &crate::Page| -> Vec<f64> { page.runs.iter().map(|run| run.y).collect() };
        // Its line is a hundred and twenty high, and its baseline is ninety down that.
        let pages: Vec<(Vec<f64>, Vec<f64>)> = laid
            .pages
            .iter()
            .map(|page| (own(page), page.repeated.iter().flat_map(own).collect()))
            .collect();
        assert_eq!(pages, [(vec![90.0], vec![]), (vec![], vec![30.0])]);
        let cut = crate::CutFragment {
            anchor: 9,
            y: 0.0,
            height: 60.0,
        };
        assert_eq!(laid.pages[0].cuts, std::slice::from_ref(&cut));
        assert_eq!(laid.pages[1].repeated[0].cuts, [cut]);
    }
}

/// The room that a style gives a box and that nothing is in is on as many pages as it takes,
/// with the box's ground (`css-break-3` §5.3), and what is after it is under the end of it.
#[test]
fn a_box_that_is_stated_higher_than_a_page_goes_on_over_some() {
    let mut high = tinted(block());
    high.height = basis(150.0);
    let laid = laid_on(
        &BoxNode::element(
            block(),
            vec![BoxNode::element(high, vec![text("a")]), para("z")],
        ),
        60.0,
    );
    let grounds: Vec<_> = (0..3).map(|page| painted_grounds(&laid, page)).collect();
    let part = |height: f64| vec![(0.0, 0.0, 100.0, height)];
    assert_eq!(grounds, [part(60.0), part(60.0), part(30.0)]);
    assert_eq!((page_of(&laid, "z"), placed(&laid, "z").1), (2, 30.0));
}

/// The pages of a table in parts are the whole one's, wherever a part ends in a row that a
/// picture is on three pages of.
#[test]
fn what_is_sliced_costs_the_budget_what_there_is_again() {
    let limits = Limits {
        max_layout_work: 2_000,
        ..Limits::DEFAULT
    };
    let laid = |high: f64| {
        let cell = BoxNode::element(styled(Display::TableCell), vec![picture_of(high)]);
        let options = Options::new(100.0, 60.0);
        layout(
            &table_of(vec![row_of(vec![cell])]),
            &METRICS,
            &options,
            &limits,
        )
    };
    assert!(laid(150.0).is_ok());
    let refused = laid(6_000.0);
    assert!(
        matches!(refused, Err(Refusal::TooMuchLayoutWork { .. })),
        "{refused:?}"
    );
}
