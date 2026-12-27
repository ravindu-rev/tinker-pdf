//! What spans the columns of a container from somewhere in its content, `css-multicol-1`
//! §6.1.
//!
//! The container is a hundred points wide with two columns of forty-five and ten between
//! them, so that the second one is at fifty-five.

use super::*;

/// Two columns of 45 points with ten between them.
fn two_columns(children: Vec<BoxNode>) -> BoxNode {
    BoxNode::element(multicol(Some(2), None, Some(10.0)), children)
}

/// A box that spans the columns.
fn spanning(change: impl FnOnce(&mut ComputedStyle), body: &str) -> BoxNode {
    let mut style = block();
    style.column_span = ColumnSpan::All;
    change(&mut style);
    BoxNode::element(style, vec![text(body)])
}

fn section(style: ComputedStyle, inside: Vec<BoxNode>) -> BoxNode {
    BoxNode::element(style, inside)
}

/// Where each of `lines` is.
fn places<const N: usize>(laid: &Layout, lines: [&str; N]) -> [(f64, f64); N] {
    lines.map(|line| placed(laid, line))
}

/// **The columns are balanced over it and under it**, however deep it is in what the
/// container holds, and it is as wide as the container.
#[test]
fn a_box_deep_in_the_columns_spans_them() {
    let inside = vec![
        para("a"),
        para("b"),
        spanning(|_| {}, "ssssssss s"),
        para("c"),
        para("d"),
    ];
    let mut content = section(block(), inside);
    for depth in 0..5 {
        let tree = BoxNode::element(block(), vec![two_columns(vec![content.clone()]), para("z")]);
        let laid = run(&tree, 100.0, 400.0);
        conserved(&tree, &laid);
        let expected = [
            (0.0, 0.0),
            (55.0, 0.0),
            (0.0, 24.0),
            (55.0, 24.0),
            (0.0, 36.0),
        ];
        assert_eq!(
            places(&laid, ["a", "b", "c", "d", "z"]),
            expected,
            "{depth} deeper"
        );
        // Ten letters are as wide as the container.
        assert_eq!(placed(&laid, "ssssssss s"), (0.0, 12.0));
        assert_eq!(laid.warnings, []);
        content = section(block(), vec![content]);
    }
}

/// Each box that it is in has a fragment on both sides, and none is round it; and what is over
/// its content is over the box that spans (§6.1: *"the top margin/border/padding is above the
/// spanning element, as an empty fragment"*).
#[test]
fn the_boxes_round_what_spans_are_over_it_and_under_it() {
    let inside = |spans: BoxNode| vec![para("a"), para("b"), spans, para("c")];
    let ground = |style: &mut ComputedStyle| {
        *style = {
            let mut own = tinted(style.clone());
            own.padding.top = LengthPercentage::Px(3.0);
            own
        }
    };
    let content = section(tinted(block()), inside(spanning(ground, "s")));
    let laid = laid_in(vec![content]);
    let grounds = [
        (0.0, 12.0, 100.0, 15.0),
        (0.0, 0.0, 45.0, 12.0),
        (55.0, 0.0, 45.0, 12.0),
        (0.0, 27.0, 45.0, 12.0),
    ];
    assert_eq!(painted_grounds(&laid, 0), grounds);

    // One that a box begins with.
    let mut padded = tinted(block());
    padded.padding.top = LengthPercentage::Px(5.0);
    let content = section(padded, vec![spanning(|_| {}, "s"), para("c")]);
    let laid = laid_in(vec![content]);
    let grounds = [(0.0, 0.0, 45.0, 5.0), (0.0, 17.0, 45.0, 12.0)];
    assert_eq!(painted_grounds(&laid, 0), grounds);
    assert_eq!(places(&laid, ["s", "c"]), [(0.0, 5.0), (0.0, 17.0)]);
}

fn laid_in(children: Vec<BoxNode>) -> Layout {
    let tree = BoxNode::element(block(), vec![two_columns(children)]);
    let laid = run(&tree, 100.0, 400.0);
    conserved(&tree, &laid);
    laid
}

/// Its margins collapse with nothing in the columns, whose boxes are formatting contexts,
/// and with those of another right under it.
#[test]
fn the_margins_of_what_spans_are_its_own() {
    let margins = |style: &mut ComputedStyle| {
        style.margin.top = px(8.0);
        style.margin.bottom = px(6.0);
    };
    let inside = vec![
        para("a"),
        spanning(margins, "s"),
        spanning(margins, "t"),
        para("c"),
    ];
    let laid = laid_in(vec![section(block(), inside)]);
    // A line and eight; a line, and eight for the six and the eight; a line and six.
    let expected = [(0.0, 0.0), (0.0, 20.0), (0.0, 40.0), (0.0, 58.0)];
    assert_eq!(places(&laid, ["a", "s", "t", "c"]), expected);
}

/// **It is a box of the container's own formatting context or it spans nothing**: not from in
/// a float, a flex item, a cell, an inline block or a scroll container, nor from in a box that
/// is turned, whose `fixed` descendants it is a containing block for.
#[test]
fn a_box_in_another_formatting_context_spans_nothing() {
    let cell = |inside| BoxNode::element(styled(Display::TableCell), vec![inside]);
    let mut turned = block();
    turned.transform = vec![tinker_pdf_css::property::Transform::Rotate(0.0)];
    let plain = |style: ComputedStyle| move |inside| BoxNode::element(style.clone(), vec![inside]);
    let row = flex_container(FlexDirection::Row, FlexWrap::NoWrap);
    type Round = Box<dyn Fn(BoxNode) -> BoxNode>;
    let kinds: Vec<(&str, Round)> = vec![
        ("a float", Box::new(plain(floated(Float::Left, 45.0)))),
        ("a flex item", Box::new(plain(row))),
        (
            "a cell",
            Box::new(move |inside| table_of(vec![row_of(vec![cell(inside)])])),
        ),
        (
            "an inline block",
            Box::new(plain(styled(Display::InlineBlock))),
        ),
        (
            "a scroll container",
            Box::new(plain(overflowing(Overflow::Hidden))),
        ),
        ("a box that is turned", Box::new(plain(turned))),
    ];
    for (kind, round) in kinds {
        let inside = round(section(block(), vec![spanning(|_| {}, "sss sss")]));
        let laid = laid_in(vec![inside, para("a")]);
        // As narrow as its column, it has two lines.
        let lines = laid.pages[0].runs.iter().filter(|run| run.text == "sss");
        assert_eq!(lines.count(), 2, "{kind}");
        assert_eq!(laid.warnings, [], "{kind}");
    }
}

/// It spans the nearest container's columns and no others, from in one of those as well.
#[test]
fn a_box_spans_the_columns_that_it_is_in_and_no_others() {
    let inner = BoxNode::element(
        multicol(Some(3), None, Some(0.0)),
        vec![section(
            block(),
            vec![para("a"), spanning(|_| {}, "s"), para("b")],
        )],
    );
    let laid = laid_in(vec![para("x"), inner, para("y")]);
    // All of it is in the first column, a line apart, and the last paragraph in the second.
    let expected = [
        (0.0, 0.0),
        (0.0, 12.0),
        (0.0, 24.0),
        (55.0, 0.0),
        (55.0, 12.0),
    ];
    assert_eq!(places(&laid, ["x", "a", "s", "b", "y"]), expected);
}

/// What floats over it is in the columns over it and beside nothing under it, and what is out
/// of the flow is where the boxes round it are; its own is placed in the container.
#[test]
fn what_is_out_of_the_flow_is_on_its_side_of_what_spans() {
    let mut round = placed_at(Position::Relative, None, None, None);
    round.padding.left = LengthPercentage::Px(5.0);
    let mut held = block();
    held.column_span = ColumnSpan::All;
    let corner = away([Some(0.0), Some(0.0), None, None], "C");
    let inside = vec![
        float_box(Float::Left, 10.0, "F"),
        para("a"),
        away([None; 4], "P"),
        BoxNode::element(held, vec![corner, text("s")]),
        away([None; 4], "Q"),
        para("b"),
    ];
    let mut container = two_columns(vec![section(round, inside)]);
    container.style.position = Position::Relative;
    let laid = run(&BoxNode::element(block(), vec![container]), 100.0, 400.0);
    let expected = [
        (5.0, 0.0),
        (15.0, 0.0),
        (5.0, 12.0),
        (0.0, 12.0),
        (90.0, 0.0),
    ];
    assert_eq!(places(&laid, ["F", "a", "P", "s", "C"]), expected);
    assert_eq!(places(&laid, ["Q", "b"]), [(5.0, 24.0), (5.0, 24.0)]);
}

/// A page ends between the columns and it, and in it, as it does in a block of the page's own.
#[test]
fn a_page_ends_in_what_spans_as_in_any_block() {
    let mut style = block();
    style.column_span = ColumnSpan::All;
    let lines = BoxNode::element(style, ["s", "t", "u", "v"].map(para).to_vec());
    let inside = vec![para("a"), para("b"), para("c"), para("d"), lines, para("e")];
    let tree = BoxNode::element(block(), vec![two_columns(vec![section(block(), inside)])]);
    let laid = run(&tree, 100.0, 50.0);
    conserved(&tree, &laid);
    let on = |line: &str| (page_of(&laid, line), placed(&laid, line).1);
    let expected = [
        (0, 0.0),
        (0, 12.0),
        (0, 24.0),
        (0, 36.0),
        (1, 0.0),
        (1, 12.0),
        (1, 24.0),
    ];
    assert_eq!(["a", "d", "s", "t", "u", "v", "e"].map(on), expected);
}

/// A container that is as wide as what is in it is as wide as that box needs, or as its
/// columns do.
#[test]
fn a_container_is_as_wide_as_what_spans_it() {
    for (body, width) in [("ssssssssss", 100.0), ("s", 60.0)] {
        let mut style = tinted(multicol(Some(2), None, Some(0.0)));
        style.float = Float::Left;
        let inside = vec![para("aaa"), spanning(|_| {}, body), para("bb")];
        let tree = BoxNode::element(
            block(),
            vec![BoxNode::element(style, vec![section(block(), inside)])],
        );
        let laid = run(&tree, 400.0, 400.0);
        conserved(&tree, &laid);
        assert_eq!(painted_grounds(&laid, 0)[0].2, width);
    }
}

/// In what a box holds past its height it is under the columns that have the box, and in what
/// a box cuts off it is cut off as well.
#[test]
fn what_spans_in_a_box_that_ends_over_it() {
    let inside = || vec![para("a"), para("b"), spanning(|_| {}, "s"), para("c")];
    let mut low = block();
    low.height = basis(6.0);
    let laid = laid_in(vec![section(low.clone(), inside()), para("z")]);
    // Three lines past the box, and it under them all with what is after the box.
    let tops = ["a", "b", "c", "s", "z"].map(|line| placed(&laid, line).1);
    assert_eq!(tops, [0.0, 12.0, 0.0, 24.0, 36.0]);

    low.overflow_x = Overflow::Clip;
    low.overflow_y = Overflow::Clip;
    let clipped = section(low, inside()).with_anchor(3);
    let laid = laid_in(vec![clipped, para("z")]);
    assert_eq!(painted_text(&laid, 0), "az");
}

/// A container is as high as what floats in it, where that is all there is in it or under
/// what spans its columns: it is a formatting context (CSS 2.2 §10.6.7).
#[test]
fn a_container_of_nothing_but_floats_holds_them() {
    let float = || float_box(Float::Left, 10.0, "f g");
    let only = BoxNode::element(block(), vec![two_columns(vec![float()]), para("z")]);
    let laid = run(&only, 100.0, 400.0);
    conserved(&only, &laid);
    assert_eq!(
        places(&laid, ["f", "g", "z"]),
        [(0.0, 0.0), (0.0, 12.0), (0.0, 24.0)]
    );

    let inside = section(block(), vec![para("a"), spanning(|_| {}, "s"), float()]);
    let under = BoxNode::element(block(), vec![two_columns(vec![inside]), para("z")]);
    let laid = run(&under, 100.0, 400.0);
    conserved(&under, &laid);
    let expected = [(0.0, 0.0), (0.0, 12.0), (0.0, 24.0), (0.0, 48.0)];
    assert_eq!(places(&laid, ["a", "s", "f", "z"]), expected);
}

/// **A break between two columns takes the margins that it is in** (`css-break-3` §5.2), so
/// that of two boxes with a margin between them each begins at the top of its column, and
/// the container is as high as the higher; and the margin over the first box is no place for
/// a break, with which a column would have nothing in it that is read.
#[test]
fn a_column_neither_begins_nor_ends_in_a_margin() {
    let spaced = |body: &str, top: f64, bottom: f64| {
        let mut own = para(body);
        (own.style.margin.top, own.style.margin.bottom) = (px(top), px(bottom));
        own
    };
    let set = |inside: Vec<BoxNode>| {
        let tree = BoxNode::element(block(), vec![two_columns(inside), para("z")]);
        let laid = run(&tree, 100.0, 400.0);
        conserved(&tree, &laid);
        laid
    };
    let two = set(vec![spaced("a", 0.0, 8.0), spaced("b", 8.0, 0.0)]);
    assert_eq!(
        places(&two, ["a", "b", "z"]),
        [(0.0, 0.0), (55.0, 0.0), (0.0, 12.0)]
    );
    // One in the middle of a column is there, and one over all of the content.
    let three = set(vec![
        spaced("a", 5.0, 0.0),
        spaced("b", 8.0, 0.0),
        spaced("c", 8.0, 0.0),
    ]);
    let expected = [(0.0, 5.0), (55.0, 0.0), (55.0, 20.0), (0.0, 32.0)];
    assert_eq!(places(&three, ["a", "b", "c", "z"]), expected);
    let alone = set(vec![spaced("a", 20.0, 0.0)]);
    assert_eq!(places(&alone, ["a", "z"]), [(0.0, 20.0), (0.0, 32.0)]);
    let lines = set(vec![spaced("aaaa bbbb", 20.0, 0.0)]);
    let expected = [(0.0, 20.0), (55.0, 0.0), (0.0, 32.0)];
    assert_eq!(places(&lines, ["aaaa", "bbbb", "z"]), expected);
}

/// **A column is as high as what floats in it** (CSS 2.2 §10.6.7, for each is a formatting
/// context), so what comes after the container is under that; and a float is in the column of
/// the line that it is beside at its top, which goes into the next one with it.
#[test]
fn a_column_is_as_high_as_what_floats_in_it() {
    let float = |body: &str| float_box(Float::Left, 20.0, body);
    let set = |inside: Vec<BoxNode>, height: f64| {
        let tree = BoxNode::element(block(), vec![two_columns(inside), para("z")]);
        let laid = run(&tree, 100.0, height);
        conserved(&tree, &laid);
        laid
    };
    // Three lines high, beside one, and beside three of four.
    let one = set(vec![float("f g h"), para("a")], 400.0);
    assert_eq!(
        places(&one, ["f", "a", "z"]),
        [(0.0, 0.0), (20.0, 0.0), (0.0, 36.0)]
    );
    let mut inside = vec![float("f g h")];
    inside.extend(four_paragraphs());
    let four = set(inside, 400.0);
    let expected = [(20.0, 24.0), (55.0, 0.0), (0.0, 36.0)];
    assert_eq!(places(&four, ["c", "d", "z"]), expected);
    // One that the first column has no room for: that would be as high as all four lines.
    let mut inside = vec![para("a"), float("f g h")];
    inside.extend(four_paragraphs().split_off(1));
    let next = set(inside, 400.0);
    let expected = [
        (0.0, 0.0),
        (55.0, 0.0),
        (75.0, 0.0),
        (75.0, 24.0),
        (0.0, 36.0),
    ];
    assert_eq!(places(&next, ["a", "f", "b", "d", "z"]), expected);
    // One that no page has room for is in a set of one column, and the pages go through it.
    let inside = vec![para("a"), para("b"), float("f g h i"), para("c")];
    let high = set(inside, 40.0);
    let expected = [(0.0, 0.0), (0.0, 12.0), (0.0, 24.0), (20.0, 24.0)];
    assert_eq!(places(&high, ["a", "b", "f", "c"]), expected);
    assert_eq!((page_of(&high, "i"), placed(&high, "i").1), (1, 24.0));
    assert_eq!((page_of(&high, "z"), placed(&high, "z").1), (2, 0.0));
}

/// A float in a margin that the break between two columns is in is at the top of the second,
/// with what there is of the margin under that; or at the end of the first, if there is room.
#[test]
fn a_float_in_the_margin_of_a_break_is_under_it_or_over_it() {
    let spaced = |body: &str, top: f64, bottom: f64| {
        let mut own = para(body);
        (own.style.margin.top, own.style.margin.bottom) = (px(top), px(bottom));
        own
    };
    let set = |float: &str, after: Vec<BoxNode>| {
        let mut inside = vec![spaced("a", 0.0, 8.0), float_box(Float::Left, 20.0, float)];
        inside.extend(after);
        let tree = BoxNode::element(block(), vec![two_columns(inside), para("z")]);
        let laid = run(&tree, 100.0, 400.0);
        conserved(&tree, &laid);
        laid
    };
    // The margins under `a` and over `b` are one of twenty, which the float begins eight down.
    let under = set("f g", vec![spaced("b", 20.0, 0.0)]);
    let expected = [(0.0, 0.0), (55.0, 0.0), (75.0, 12.0), (0.0, 24.0)];
    assert_eq!(places(&under, ["a", "f", "b", "z"]), expected);
    let over = set("f", vec![spaced("b", 20.0, 0.0), para("c"), para("d")]);
    let expected = [
        (0.0, 0.0),
        (0.0, 20.0),
        (55.0, 0.0),
        (55.0, 24.0),
        (0.0, 36.0),
    ];
    assert_eq!(places(&over, ["a", "f", "b", "d", "z"]), expected);
    // With nothing under it.
    let last = set("f g", Vec::new());
    assert_eq!(
        places(&last, ["a", "f", "z"]),
        [(0.0, 0.0), (55.0, 0.0), (0.0, 24.0)]
    );
}
