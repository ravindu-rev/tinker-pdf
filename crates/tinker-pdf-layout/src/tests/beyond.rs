//! What a box holds past its height: CSS 2.2 §10.6.3, §10.7 and §11.1, and `css-break-3`
//! §2.1 for the pages that it goes on over.
//!
//! A line is twelve points high and a letter ten wide, so that a box of forty points sets
//! four letters to the line and each number here can be added up.

use std::collections::BTreeMap;

use super::*;

/// A box with a ground of its own that is no higher than `height`, which it states or which
/// is the most that it may have.
fn low(height: f64, states: bool, children: Vec<BoxNode>) -> BoxNode {
    let mut style = tinted(block());
    match states {
        true => style.height = basis(height),
        false => style.max_height = max_px(height),
    }
    BoxNode::element(style, children)
}

/// Lines of one letter each, for a box ten points wide.
fn letters(count: usize) -> String {
    let letters = ('a'..='z').cycle().take(count);
    letters.flat_map(|letter| [letter, ' ']).collect()
}

/// [`low`], ten points wide, with so many of those lines in it.
fn column_of(height: f64, lines: usize) -> BoxNode {
    let mut column = low(height, true, vec![text(&letters(lines))]);
    column.style.width = basis(10.0);
    column
}

/// The lines that each page has of `body`, by the letter and where it is down the page.
fn lines_on(laid: &Layout, body: &str) -> Vec<Vec<(String, f64)>> {
    let pages = laid.pages.iter().map(|page| {
        let runs = page.runs.iter().filter(|run| run.painted);
        let runs = runs.filter(|run| body.contains(run.text.trim()));
        runs.map(|run| (run.text.trim().to_string(), run.y - 9.0))
            .collect()
    });
    pages.collect()
}

/// The first and the last of the lines that each page has of `body`, and where they are.
fn ends_on(laid: &Layout, body: &str) -> Vec<Option<[(String, f64); 2]>> {
    let pages = lines_on(laid, body).into_iter();
    let ends = pages.map(|page| Some([page.first()?.clone(), page.last()?.clone()]));
    ends.collect()
}

fn at(line: &str, y: f64) -> (String, f64) {
    (line.to_string(), y)
}

/// **A box is as high as its `height` or its `max-height` says, and what is after it begins
/// there** (§10.6.3, §10.7): what it holds past that is where it would be if the box were
/// higher, over what is after it (§11.1).
#[test]
fn a_box_is_as_high_as_it_says_whatever_it_holds() {
    for states in [true, false] {
        for height in [0.0, 6.0, 12.0, 18.0, 24.0, 40.0, 48.0] {
            let mut held = low(height, states, vec![text("aaaa bbbb cccc dddd")]);
            held.style.width = basis(40.0);
            let laid = laid_on_a_page(vec![held, para("z")]);
            let what = format!("{height}, stated: {states}");
            assert_eq!(
                painted_grounds(&laid, 0),
                [(0.0, 0.0, 40.0, height)],
                "{what}"
            );
            let lines = ["aaaa", "bbbb", "cccc", "dddd", "z"];
            let tops = lines.map(|line| placed(&laid, line).1);
            assert_eq!(tops, [0.0, 12.0, 24.0, 36.0, height], "{what}");
            assert_eq!(laid.warnings, [], "{what}");
        }
    }
}

/// **A child that the edge goes through is drawn as the one box it is**, and what is in the
/// box is under the boxes after it, which are later in the document (Appendix E).
#[test]
fn a_child_that_the_edge_goes_through_is_one_box() {
    let child = |body: &str| {
        let mut style = tinted(block());
        style.width = basis(40.0);
        BoxNode::element(style, vec![text(body)])
    };
    let children = ["aaaa", "bbbb cccc", "dddd"].map(child).to_vec();
    let mut after = para("z");
    after.style = tinted(after.style);
    let laid = laid_on_a_page(vec![low(18.0, false, children), after]);
    let grounds = [
        (0.0, 0.0, 200.0, 18.0),
        (0.0, 0.0, 40.0, 12.0),
        (0.0, 12.0, 40.0, 24.0),
        (0.0, 36.0, 40.0, 12.0),
        (0.0, 18.0, 200.0, 12.0),
    ];
    assert_eq!(painted_grounds(&laid, 0), grounds);
}

/// The margins at the edge: one under the last child is under the box where the box's
/// `height` is `auto`, and is in the box where it is not or where an edge is under it
/// (§8.3.1), and then there is nothing of it past the content.
#[test]
fn the_margin_under_the_last_child_is_under_a_box_of_no_stated_height() {
    let after = |states: bool, padded: bool| {
        let mut last = para("b");
        last.style.margin.bottom = px(20.0);
        let mut held = low(18.0, states, vec![para("a"), last]);
        held.style.margin.bottom = px(5.0);
        if padded {
            held.style.padding.bottom = LengthPercentage::Px(3.0);
        }
        let laid = laid_on_a_page(vec![held, para("z")]);
        (painted_grounds(&laid, 0)[0].3, placed(&laid, "z").1)
    };
    assert_eq!(after(false, false), (18.0, 38.0));
    assert_eq!(after(true, false), (18.0, 23.0));
    assert_eq!(after(false, true), (21.0, 26.0));
    assert_eq!(after(true, true), (21.0, 26.0));
}

/// A negative one there has the edge be over the end of the content as well, and takes
/// nothing of that out of the flow: the box is as high as the two of them come to, and where
/// a page has no room for its last line that is on the next one with the box's edge.
#[test]
fn a_negative_margin_under_the_last_child_is_no_height() {
    let mut last = para("b");
    last.style.margin.bottom = px(-5.0);
    let mut held = tinted(block());
    held.padding.bottom = LengthPercentage::Px(3.0);
    let held = BoxNode::element(held, vec![para("a"), last]);
    let tree = BoxNode::element(block(), vec![held, para("z")]);
    let laid = run(&tree, 100.0, 400.0);
    assert_eq!(painted_grounds(&laid, 0), [(0.0, 0.0, 100.0, 22.0)]);
    assert_eq!(placed(&laid, "z").1, 22.0);
    let laid = run(&tree, 100.0, 23.0);
    assert_eq!((page_of(&laid, "b"), page_of(&laid, "z")), (1, 1));
    assert_eq!(placed(&laid, "z").1, 10.0);
}

/// **It goes on over the pages that it takes beside what is after the box** (`css-break-3`
/// §2.1), each cut where the rules for itself allow it and neither by the other.
#[test]
fn what_is_past_a_box_goes_on_over_pages_beside_what_is_after_it() {
    let after = |count: usize| ("NOPQRSTUVW"[..count].chars()).map(|c| para(&c.to_string()));
    let tree = |count: usize| {
        let children = [column_of(24.0, 12)].into_iter().chain(after(count));
        BoxNode::element(block(), children.collect())
    };
    let own = &letters(26);
    let laid = run(&tree(7), 100.0, 60.0);
    conserved(&tree(7), &laid);
    let held = [
        Some([at("a", 0.0), at("e", 48.0)]),
        Some([at("f", 0.0), at("j", 48.0)]),
        Some([at("k", 0.0), at("l", 12.0)]),
    ];
    assert_eq!(ends_on(&laid, own), held);
    let others = [
        Some([at("N", 24.0), at("P", 48.0)]),
        Some([at("Q", 0.0), at("T", 36.0)]),
        None,
    ];
    assert_eq!(ends_on(&laid, "NOPQRSTUVW"), others);
    assert_eq!(laid.warnings, []);

    // What is after the box may be the longer of the two.
    let mut children = vec![column_of(24.0, 7)];
    children.extend(after(10));
    let laid = run(&BoxNode::element(block(), children), 100.0, 60.0);
    assert_eq!(laid.pages.len(), 3);
    assert_eq!(ends_on(&laid, own)[1], Some([at("f", 0.0), at("g", 12.0)]));
    assert_eq!(
        ends_on(&laid, "NOPQRSTUVW")[2],
        Some([at("V", 0.0), at("W", 12.0)])
    );
    assert_eq!(laid.warnings, []);
}

/// A box higher than a page has some of its height on each, though what it holds is on none
/// but the first (`css-break-3` §5.3), and what is after it is under the last of that.
#[test]
fn the_height_of_a_box_is_used_up_over_pages() {
    // Two lines past a hundred and thirty points, which are two pages and ten.
    let before = vec![para("a"), para("b"), column_of(130.0, 12), para("z")];
    let tree = BoxNode::element(block(), before);
    let laid = run(&tree, 100.0, 60.0);
    conserved(&tree, &laid);
    let grounds: Vec<_> = (0..laid.pages.len())
        .map(|page| painted_grounds(&laid, page))
        .collect();
    let part = |y: f64, height: f64| vec![(0.0, y, 10.0, height)];
    assert_eq!(
        grounds,
        [part(24.0, 36.0), part(0.0, 60.0), part(0.0, 34.0)]
    );
    assert_eq!(page_of(&laid, "z"), 2);
    assert_eq!(placed(&laid, "z").1, 34.0);
    let ends = ends_on(&laid, &letters(12));
    assert_eq!(ends[2], Some([at("i", 0.0), at("l", 36.0)]));
    assert_eq!(laid.warnings, []);
}

/// **Where its first line has no room the box goes on to the next page with it**, and where
/// a page may end between what the box has kept and what it has not, the box does not
/// (`css-break-3` §4.4).
#[test]
fn a_page_ends_before_what_is_past_a_box_only_where_it_may() {
    let mut spaced = para("s");
    spaced.style.height = basis(54.0);
    let tree = BoxNode::element(block(), vec![spaced, column_of(6.0, 2), para("z")]);
    let laid = run(&tree, 100.0, 60.0);
    conserved(&tree, &laid);
    assert_eq!(ends_on(&laid, "ab")[1], Some([at("a", 0.0), at("b", 12.0)]));
    assert_eq!((page_of(&laid, "z"), placed(&laid, "z").1), (1, 6.0));

    // Of two paragraphs of two lines the second does not fit, and the box's edge does.
    let two = |body: &str| {
        let mut two = para(body);
        two.style.width = basis(10.0);
        two
    };
    let mut spaced = para("s");
    spaced.style.height = basis(20.0);
    let held = low(26.0, true, vec![two("a b"), two("c d")]);
    let after = para("z");
    let tree = BoxNode::element(block(), vec![spaced, held, after]);
    let laid = run(&tree, 100.0, 60.0);
    conserved(&tree, &laid);
    assert_eq!(
        ends_on(&laid, "ab")[0],
        Some([at("a", 20.0), at("b", 32.0)])
    );
    assert_eq!(ends_on(&laid, "cd")[1], Some([at("c", 0.0), at("d", 12.0)]));
    assert_eq!((page_of(&laid, "z"), placed(&laid, "z").1), (0, 46.0));
    assert_eq!(laid.warnings, []);
}

/// A page break that is asked for in it ends the page for it, and for nothing beside it; one
/// after the last thing in it is one after the box (`css-break-3` §3.1.1).
#[test]
fn a_page_break_past_a_box_is_its_own() {
    let mut second = para("b");
    second.style.page_break_before = PageBreak::Always;
    let children = vec![para("a"), second.clone(), para("c")];
    let tree = BoxNode::element(
        block(),
        vec![low(6.0, true, children), para("y"), para("z")],
    );
    let laid = run(&tree, 100.0, 60.0);
    conserved(&tree, &laid);
    assert_eq!(
        lines_on(&laid, "abc"),
        [vec![at("a", 0.0)], vec![at("b", 0.0), at("c", 12.0)]]
    );
    assert_eq!(
        lines_on(&laid, "yz"),
        [vec![at("y", 6.0), at("z", 18.0)], vec![]]
    );

    let mut last = para("b");
    last.style.page_break_after = PageBreak::Always;
    let tree = BoxNode::element(
        block(),
        vec![low(6.0, true, vec![para("a"), last]), para("z")],
    );
    let laid = run(&tree, 100.0, 60.0);
    assert_eq!(
        lines_on(&laid, "abz"),
        [vec![at("a", 0.0), at("b", 12.0)], vec![at("z", 0.0)]]
    );
}

/// The boxes that a flow of its own is of, each `held` in a box of that kind which is `high`
/// down the page.
fn in_each_kind(held: &BoxNode, high: f64) -> Vec<(&'static str, BoxNode)> {
    let holds = |mut style: ComputedStyle| {
        style.width = basis(20.0);
        BoxNode::element(style, vec![held.clone()])
    };
    let cell = BoxNode::element(styled(Display::TableCell), vec![held.clone()]);
    let mut round = holds(styled(Display::InlineBlock));
    round.style.vertical_align = VerticalAlign::Top;
    let item = holds(block());
    let mut along = flex_container(FlexDirection::Column, FlexWrap::NoWrap);
    along.align_items = AlignItems::FlexStart;
    let mut relative = block();
    relative.position = Position::Relative;
    let kinds = [
        ("block", holds(block())),
        ("float", holds(floated(Float::Left, 20.0))),
        (
            "absolute",
            holds(placed_at(Position::Absolute, None, None, None)),
        ),
        ("inline block", round),
        ("cell", table_of(vec![row_of(vec![cell])])),
        (
            "flex row",
            BoxNode::element(
                flex_container(FlexDirection::Row, FlexWrap::NoWrap),
                vec![item.clone()],
            ),
        ),
        ("flex column", BoxNode::element(along, vec![item])),
        (
            "in a box in it",
            BoxNode::element(relative, vec![holds(block())]),
        ),
    ];
    let over = |node: BoxNode| {
        let mut spaced = para("S");
        spaced.style.height = basis(high);
        BoxNode::element(block(), vec![spaced, node])
    };
    kinds.map(|(kind, node)| (kind, over(node))).into()
}

/// **So it is in every kind of box**, whose own flow it is in: a float, one that is
/// positioned, one on a line, a cell and a flex item. What the page has no room for is at the
/// top of the next one.
#[test]
fn what_is_past_a_box_in_any_kind_of_box_goes_on_over_pages() {
    for (kind, tree) in in_each_kind(&column_of(12.0, 9), 24.0) {
        let laid = run(&tree, 100.0, 60.0);
        conserved(&tree, &laid);
        let held = [
            Some([at("a", 24.0), at("c", 48.0)]),
            Some([at("d", 0.0), at("h", 48.0)]),
            Some([at("i", 0.0), at("i", 0.0)]),
        ];
        let ends = ends_on(&laid, &letters(9));
        // The rules for lines keep two of them together.
        let last = [
            Some([at("a", 24.0), at("c", 48.0)]),
            Some([at("d", 0.0), at("g", 36.0)]),
            Some([at("h", 0.0), at("i", 12.0)]),
        ];
        assert!(ends == held || ends == last, "{kind}: {ends:?}");
        assert_eq!(
            painted_grounds(&laid, 0),
            [(0.0, 24.0, 10.0, 12.0)],
            "{kind}"
        );
        assert_eq!(laid.warnings, [], "{kind}");
    }
}

/// In a box that is on every page (§9.6.1) it is all on each: there is no other for the rest
/// of it, wherever a break is asked for.
#[test]
fn what_is_past_a_box_on_every_page_is_whole_on_each() {
    let mut second = para("b");
    second.style.page_break_before = PageBreak::Always;
    let held = low(6.0, true, vec![para("a"), second, para("c d e f")]);
    let mut fixed = placed_at(Position::Fixed, Some(0.0), Some(40.0), None);
    fixed.width = basis(10.0);
    let mut next = para("N");
    next.style.page_break_before = PageBreak::Always;
    let children = vec![BoxNode::element(fixed, vec![held]), para("M"), next];
    let laid = run(&BoxNode::element(block(), children), 100.0, 60.0);
    let all = Some([at("a", 0.0), at("f", 60.0)]);
    assert_eq!(ends_on(&laid, "abcdef"), [all.clone(), all]);
    assert_eq!(laid.warnings, []);
}

/// One in another goes on beside that as that does beside the column.
#[test]
fn what_is_past_a_box_that_is_past_a_box_goes_on_beside_it() {
    // The outer box holds the inner one and a line after it at 24 down.
    let inner = column_of(24.0, 12);
    let outer = low(12.0, true, vec![inner, para("M"), para("N")]);
    let mut children = vec![outer];
    children.extend(["V", "W", "X", "Y", "Z"].map(para));
    let tree = BoxNode::element(block(), children);
    let laid = run(&tree, 100.0, 60.0);
    conserved(&tree, &laid);
    let held = [
        Some([at("a", 0.0), at("e", 48.0)]),
        Some([at("f", 0.0), at("j", 48.0)]),
        Some([at("k", 0.0), at("l", 12.0)]),
    ];
    assert_eq!(ends_on(&laid, &letters(12)), held);
    assert_eq!(lines_on(&laid, "MN")[0], [at("M", 24.0), at("N", 36.0)]);
    assert_eq!(
        ends_on(&laid, "VWXYZ")[0],
        Some([at("V", 12.0), at("Y", 48.0)])
    );
    assert_eq!(
        ends_on(&laid, "VWXYZ")[1],
        Some([at("Z", 0.0), at("Z", 0.0)])
    );
}

/// **A box that clips cuts off what boxes in it hold past their own height** where it cuts
/// its own (`css-overflow-3` §3.1), and no page is there for what nobody sees.
#[test]
fn a_box_that_clips_cuts_off_what_is_past_a_box_in_it() {
    let mut round = overflowing(Overflow::Hidden);
    round.width = basis(50.0);
    for (kind, inside) in [
        ("itself", vec![column_of(12.0, 9)]),
        (
            "in a cell",
            vec![table_of(vec![row_of(vec![BoxNode::element(
                styled(Display::TableCell),
                vec![column_of(12.0, 9)],
            )])])],
        ),
    ] {
        let mut children = inside;
        children.push(para("M"));
        let round = BoxNode::element(round.clone(), children).with_anchor(7);
        let tree = BoxNode::element(block(), vec![round, para("Z")]);
        let laid = run(&tree, 100.0, 60.0);
        conserved(&tree, &laid);
        assert_eq!(laid.pages.len(), 1, "{kind}");
        // Two lines high: the box in it with the one after that.
        assert_eq!(painted_text(&laid, 0), "a b M Z".replace(' ', ""), "{kind}");
        assert_eq!(placed(&laid, "Z").1, 24.0, "{kind}");
        let clip = &laid.pages[0].clips[0];
        assert_eq!((clip.anchor, clip.y, clip.height), (7, 0.0, 24.0), "{kind}");
    }
    // One that all of it fits in clips nothing.
    let held = BoxNode::element(round, vec![column_of(12.0, 2), para("M")]).with_anchor(7);
    let laid = laid_on_a_page(vec![held]);
    assert_eq!(laid.pages[0].clips, []);
}

/// What is said of the first line and of the last of a box is said of those past its height
/// too: the mark of a list's item is on the one, and an inline block stands on the other
/// (§12.5.1, §10.8.1).
#[test]
fn the_lines_past_a_box_are_its_lines() {
    let mut item = low(0.0, true, vec![text("aaaa bbbb")]);
    item.style.display = Display::ListItem;
    item.style.width = basis(40.0);
    item.style.margin.left = px(30.0);
    let laid = laid_on_a_page(vec![item]);
    let mark = laid.pages[0].runs.iter().find(|run| run.generated).unwrap();
    assert_eq!((mark.x, mark.y), (30.0 - 5.0 - 10.0, 9.0));

    let mut stands = styled(Display::InlineBlock);
    stands.width = basis(40.0);
    stands.height = basis(12.0);
    let stands = BoxNode::element(stands, vec![text("aaaa bbbb cccc")]);
    let tree = BoxNode::element(block(), vec![text("x"), stands]);
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(placed(&laid, "x").1, placed(&laid, "cccc").1);
}

/// It is moved with the box (§9.4.3), and what floats in it or is positioned in it is on the
/// pages that it goes on over.
#[test]
fn what_is_past_a_box_takes_along_what_is_in_it() {
    let mut moved = column_of(6.0, 2);
    moved.style.position = Position::Relative;
    moved.style.inset.top = Inset::Length(LengthPercentage::Px(40.0));
    moved.style.inset.left = Inset::Length(LengthPercentage::Px(30.0));
    let laid = laid_on_a_page(vec![moved, para("z")]);
    assert_eq!(
        [placed(&laid, "a"), placed(&laid, "b")],
        [(30.0, 40.0), (30.0, 52.0)]
    );
    assert_eq!(placed(&laid, "z").1, 6.0);

    // Twelve lines over the paragraph with the two, two pages and two lines.
    let mut lines = block();
    lines.width = basis(10.0);
    let lines = BoxNode::element(lines, vec![text(&letters(12))]);
    let beside = vec![
        float_box(Float::Right, 10.0, "F"),
        away([None; 4], "P"),
        text("mm"),
    ];
    let held = low(24.0, true, vec![lines, BoxNode::element(block(), beside)]);
    let tree = BoxNode::element(block(), vec![held, para("z")]);
    let laid = run(&tree, 100.0, 60.0);
    conserved(&tree, &laid);
    for line in ["F", "P", "mm"] {
        assert_eq!(
            (page_of(&laid, line), placed(&laid, line).1),
            (2, 24.0),
            "{line}"
        );
    }
}

/// A float that the content past a box is all under is on the page that has its place, where
/// that content has no room there and begins on the next one.
#[test]
fn a_float_over_what_is_past_a_box_is_not_taken_along() {
    let under = BoxNode::replaced(block(), Intrinsic::raster(20.0, 50.0));
    let round = BoxNode::element(block(), vec![float_box(Float::Left, 10.0, "a")]);
    let held = low(
        0.0,
        true,
        vec![BoxNode::element(block(), vec![round, under])],
    );
    let laid = run(&BoxNode::element(block(), vec![held]), 100.0, 60.0);
    assert_eq!((page_of(&laid, "a"), placed(&laid, "a")), (0, (0.0, 0.0)));
    let pictures = laid.pages.iter().map(|page| &page.replaced);
    let pictures: Vec<Vec<f64>> = pictures
        .map(|pictures| pictures.iter().map(|picture| picture.y).collect())
        .collect();
    assert_eq!(pictures, [vec![], vec![0.0]]);
}

/// §9.2 to §9.4 of flexbox: a container is as high as its `max-height` has it be, or its
/// `height`, and an item that is stretched to its line is as high as that, whatever either
/// holds.
#[test]
fn a_flex_container_and_its_items_are_as_high_as_they_say() {
    for states in [true, false] {
        let mut container = flex_container(FlexDirection::Row, FlexWrap::NoWrap);
        match states {
            true => container.height = basis(18.0),
            false => container.max_height = max_px(18.0),
        }
        let mut stretched = tinted(block());
        stretched.width = basis(10.0);
        let mut start = stretched.clone();
        start.align_self = AlignSelf::FlexStart;
        let items = [stretched, start];
        let items = items.map(|style| BoxNode::element(style, vec![text(&letters(9))]));
        let container = BoxNode::element(container, items.to_vec());
        let tree = BoxNode::element(block(), vec![container, para("Z")]);
        let laid = run(&tree, 100.0, 60.0);
        conserved(&tree, &laid);
        let grounds = painted_grounds(&laid, 0);
        assert_eq!(grounds[0], (0.0, 0.0, 10.0, 18.0), "stated: {states}");
        assert_eq!(grounds[1].0, 10.0);
        assert!(grounds[1].3 > 18.0, "{grounds:?}");
        assert_eq!(placed(&laid, "Z").1, 18.0);
        // Two columns of nine lines, of which a page has five.
        let on: Vec<usize> = lines_on(&laid, &letters(9)).iter().map(Vec::len).collect();
        assert_eq!(on.iter().sum::<usize>(), 18, "{on:?}");
        assert_eq!(laid.warnings, []);
    }
}

/// Two columns of 45 points with ten between them.
fn two_columns(children: Vec<BoxNode>) -> BoxNode {
    let mut container = block();
    container.column_count = ColumnCount::Count(2);
    container.column_gap = Gap::Length(LengthPercentage::Px(10.0));
    BoxNode::element(container, children)
}

/// **A column is a fragmentainer as a page is** (`css-break-3` §2.1): what a box in one holds
/// past its height goes on at the top of the next, beside what that has, and the columns are
/// as high as they have to be for all of it.
#[test]
fn what_is_past_a_box_in_a_column_goes_on_in_the_next_one() {
    let children = vec![column_of(12.0, 6), para("M"), para("N")];
    let tree = BoxNode::element(block(), vec![two_columns(children), para("Z")]);
    let laid = run(&tree, 100.0, 400.0);
    conserved(&tree, &laid);
    let at = |lines: &[&str]| -> Vec<(f64, f64)> {
        lines.iter().map(|line| placed(&laid, line)).collect()
    };
    assert_eq!(at(&["a", "b", "c"]), [(0.0, 0.0), (0.0, 12.0), (0.0, 24.0)]);
    assert_eq!(
        at(&["d", "e", "f"]),
        [(55.0, 0.0), (55.0, 12.0), (55.0, 24.0)]
    );
    assert_eq!(
        at(&["M", "N", "Z"]),
        [(0.0, 12.0), (0.0, 24.0), (0.0, 36.0)]
    );
    assert_eq!(painted_grounds(&laid, 0), [(0.0, 0.0, 10.0, 12.0)]);
    assert_eq!(laid.warnings, []);
}

/// A box in it is a fragment in each column that it is in, under the boxes after it there as
/// anywhere, and what floats in it and what stands in it is where it is.
#[test]
fn the_boxes_past_a_box_in_a_column_are_in_the_columns_that_they_are_in() {
    // A child of five lines, whose fourth has a float beside it and a box that is out of
    // the flow before it.
    let mut lines = tinted(block());
    lines.width = basis(20.0);
    let held = vec![
        text("a b c "),
        BoxNode::element(
            block(),
            vec![
                float_box(Float::Right, 10.0, "F"),
                away([None; 4], "P"),
                text("d"),
            ],
        ),
        text("e"),
    ];
    let held = low(0.0, true, vec![BoxNode::element(lines, held)]);
    let mut after = para("M N O P");
    after.style = tinted(after.style);
    after.style.width = basis(10.0);
    let tree = two_columns(vec![held, after]);
    let laid = run(&tree, 100.0, 400.0);
    conserved(&tree, &laid);
    // Three lines in the first column with three of the paragraph over them, and two in the
    // second.
    let grounds = [
        (0.0, 0.0, 45.0, 0.0),
        (0.0, 0.0, 20.0, 36.0),
        (0.0, 0.0, 10.0, 36.0),
        (55.0, 0.0, 20.0, 24.0),
        (55.0, 0.0, 10.0, 12.0),
    ];
    let mut painted = painted_grounds(&laid, 0);
    // The box out of the flow is over them all.
    assert_eq!(painted.pop(), Some((55.0, 0.0, 10.0, 12.0)));
    assert_eq!(painted, grounds);
    assert_eq!(placed(&laid, "d"), (55.0, 0.0));
    assert_eq!(placed(&laid, "F"), (65.0, 0.0));
    assert_eq!(placed(&laid, "e"), (55.0, 12.0));
}

/// Where the columns are not enough for it on a page there are more on the next one, though
/// nothing else is in those.
#[test]
fn what_is_past_a_box_has_columns_on_the_pages_after() {
    let children = vec![column_of(12.0, 10), para("M"), para("N")];
    let mut container = two_columns(children);
    container.style.column_rule_width = 2.0;
    container.style.column_rule_style = BorderStyle::Solid;
    let tree = BoxNode::element(block(), vec![container, para("Z")]);
    let laid = run(&tree, 100.0, 40.0);
    conserved(&tree, &laid);
    // Three lines to a column of the first page, and the four that are left in two of two.
    let held = [
        Some([at("a", 0.0), at("f", 24.0)]),
        Some([at("g", 0.0), at("j", 12.0)]),
    ];
    assert_eq!(ends_on(&laid, &letters(10)), held);
    assert_eq!(
        ends_on(&laid, "MN"),
        [Some([at("M", 12.0), at("N", 24.0)]), None]
    );
    assert_eq!((page_of(&laid, "Z"), placed(&laid, "Z").1), (1, 24.0));
    let rules = |page: usize| -> Vec<(f64, f64)> {
        let rules = laid.pages[page]
            .boxes
            .iter()
            .filter(|part| part.width == 2.0);
        rules.map(|part| (part.y, part.height)).collect()
    };
    assert_eq!([rules(0), rules(1)], [[(0.0, 36.0)], [(0.0, 24.0)]]);
    assert_eq!(laid.warnings, []);
}

/// **A page that is asked says which box each of those lines is in** and where it is, on each
/// page and in each column, and the box is where it is painted and no higher.
#[test]
fn a_page_says_which_box_the_lines_past_it_are_in() {
    let held = || column_of(12.0, 4).with_anchor(7);
    let columns = BoxNode::element(block(), vec![two_columns(vec![held()]).with_anchor(8)]);
    let column = BoxNode::element(block(), vec![held()]);
    for (tree, high, places) in [
        (
            column,
            24.0,
            [(0, 0.0, 0.0), (0, 0.0, 12.0), (1, 0.0, 0.0), (1, 0.0, 12.0)],
        ),
        (
            columns,
            400.0,
            [
                (0, 0.0, 0.0),
                (0, 0.0, 12.0),
                (0, 55.0, 0.0),
                (0, 55.0, 12.0),
            ],
        ),
    ] {
        let pages = framed(&tree, Options::new(100.0, high));
        let frames = pages.iter().enumerate();
        let frames =
            frames.flat_map(|(page, frames)| frames.iter().map(move |frame| (page, frame)));
        let of_it: Vec<_> = frames.filter(|(_, frame)| frame.0 == Some(7)).collect();
        let lines = of_it.iter().filter(|(_, (_, is_line, _))| *is_line);
        let lines = lines.map(|(page, (_, _, (x, y, _, _)))| (*page, *x, *y));
        assert_eq!(lines.collect::<Vec<_>>(), places);
        let boxes = of_it.iter().filter(|(_, (_, is_line, _))| !is_line);
        let boxes = boxes.map(|(page, (_, _, place))| (*page, *place));
        assert_eq!(boxes.collect::<Vec<_>>(), [(0, (0.0, 0.0, 10.0, 12.0))]);
    }
}

/// Fifteen such boxes cost what they hold, however many others are beside them, and so do a
/// hundred and fifty: each item is looked at once for what goes on beside it, each time for
/// the pages that this is on.
#[test]
fn what_goes_on_beside_the_column_costs_what_there_is_of_it() {
    let cost = |count: usize| {
        let boxes = (0..count).flat_map(|_| [column_of(6.0, 3), para("z"), para("z")]);
        let tree = BoxNode::element(block(), boxes.collect());
        let mut budget = Budget::new(&Limits::DEFAULT);
        crate::fragment::BESIDE_LOOKED.with(|looked| looked.set(0));
        let options = Options::new(100.0, 60.0);
        let laid = layout_with(&tree, &METRICS, &options, &Limits::DEFAULT, &mut budget)
            .expect("under every cap");
        conserved(&tree, &laid);
        let looked = crate::fragment::BESIDE_LOOKED.with(std::cell::Cell::get);
        (budget.layout(), looked)
    };
    let (few, many) = (cost(150), cost(600));
    assert!(few.0 > 0 && few.1 > 0);
    assert!(many.0 * 10 <= few.0 * 44, "{few:?} and {many:?}");
    assert!(many.1 * 10 <= few.1 * 44, "{few:?} and {many:?}");
}

/// A nest of boxes that each hold more than their height, to the last level there may be:
/// each is laid out, cut and drawn on a thread's own stack, and what that costs does not
/// grow by the levels over what is looked at.
#[test]
fn a_nest_of_boxes_lower_than_what_they_hold_is_laid_out_to_the_last_level() {
    const LEVELS: usize = 250;
    let stack = if cfg!(debug_assertions) { 4 } else { 2 } << 20;
    let work = || {
        let mut node = column_of(6.0, 30);
        for level in 0..LEVELS {
            let height = 5.0 / (level + 1) as f64;
            node = low(height, level % 2 == 0, vec![node, text("m")]);
        }
        let tree = BoxNode::element(block(), vec![node, para("Z")]);
        let laid = run(&tree, 100.0, 60.0);
        conserved(&tree, &laid);
        (
            laid.pages.len(),
            painted_text(&laid, 0).matches('m').count(),
        )
    };
    let thread = std::thread::Builder::new().stack_size(stack).spawn(work);
    let (pages, lines) = thread.expect("a thread").join().expect("no panic");
    assert_eq!(pages, 6);
    assert!(lines > 200, "{lines}");
}

/// A tree in a line: what of each box is not as it would be if nothing were said of it.
fn told(node: &BoxNode) -> String {
    let children = match &node.content {
        Content::Text(text) => return format!("{text:?}"),
        Content::Children(children) => children.as_slice(),
        _ => &[],
    };
    let (style, plain) = (format!("{:#?}", node.style), format!("{:#?}", block()));
    let one = |field: &str| field.split_whitespace().collect::<String>();
    let fields = |style: &str| -> Vec<String> {
        let mut fields = vec![String::new()];
        for line in style.lines() {
            let starts = line.starts_with("    ") && !line.starts_with("     ");
            if starts && !line.trim_start().starts_with([']', '}', ')']) {
                fields.push(String::new());
            }
            fields.last_mut().unwrap().push_str(line);
        }
        fields.iter().map(|field| one(field)).collect()
    };
    let said = fields(&style).into_iter().zip(fields(&plain));
    let said = said.filter(|(said, plain)| said != plain && !said.starts_with("background"));
    let said: Vec<String> = said.map(|(said, _)| said).collect();
    let children: Vec<String> = children.iter().map(told).collect();
    format!("<{}>[{}]", said.join(" "), children.join(" "))
}

/// Has nothing in a tree float.
fn without_floats(node: &mut BoxNode) {
    node.style.float = Float::None;
    if let Content::Children(children) = &mut node.content {
        children.iter_mut().for_each(without_floats);
    }
}

/// Numbers that are the same each time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 33).unwrap() % sides
    }

    fn pick<T: Clone>(&mut self, of: &[T]) -> T {
        of[self.roll(of.len())].clone()
    }

    /// A box of some kind with others in it, no more than `depth` deep. Each picture has an
    /// anchor of its own, from a thousand on.
    fn node(&mut self, depth: usize) -> BoxNode {
        if depth == 0 || self.roll(4) == 0 {
            return match self.roll(6) {
                0 => {
                    let high = self.pick(&[10.0, 30.0, 50.0, 130.0]);
                    let picture = BoxNode::replaced(block(), Intrinsic::raster(20.0, high));
                    picture.with_anchor(1000 + self.roll(1 << 20) as u32)
                }
                _ => para(&letters(1 + self.roll(5))),
            };
        }
        let mut style = tinted(block());
        match self.roll(4) {
            0 => style.height = basis(self.pick(&[0.0, 6.0, 12.0, 30.0, 70.0])),
            1 => style.max_height = max_px(self.pick(&[0.0, 6.0, 18.0, 40.0])),
            2 => style.min_height = min_px(self.pick(&[6.0, 20.0])),
            _ => {}
        }
        style.margin.top = px(self.pick(&[0.0, 0.0, 3.0, 9.0]));
        style.margin.bottom = px(self.pick(&[0.0, 0.0, 4.0, 8.0]));
        style.padding.top = LengthPercentage::Px(self.pick(&[0.0, 0.0, 2.0]));
        style.padding.bottom = LengthPercentage::Px(self.pick(&[0.0, 0.0, 2.0]));
        if self.roll(8) == 0 {
            style.column_span = ColumnSpan::All;
        }
        let children = |dice: &mut Dice| {
            let count = 1 + dice.roll(3);
            (0..count).map(|_| dice.node(depth - 1)).collect()
        };
        match self.roll(12) {
            0 => {
                style.float = self.pick(&[Float::Left, Float::Right]);
                style.width = basis(30.0);
                return BoxNode::element(style, children(self));
            }
            1 => {
                style.position = Position::Relative;
            }
            2 => {
                style.overflow_x = Overflow::Hidden;
                style.overflow_y = Overflow::Hidden;
                return BoxNode::element(style, children(self)).with_anchor(7);
            }
            3 => {
                let away = away([None; 4], "p");
                let mut inside: Vec<BoxNode> = children(self);
                inside.push(away);
                return BoxNode::element(style, inside);
            }
            6 => {
                let cells = (0..1 + self.roll(2))
                    .map(|_| BoxNode::element(styled(Display::TableCell), children(self)));
                let rows = vec![row_of(cells.collect()), row_of(vec![cell_of("r")])];
                return table_of(rows);
            }
            9 => {
                style.column_count = ColumnCount::Count(2);
                style.max_height = MaxSize::None;
                let mut inside: Vec<BoxNode> = children(self);
                inside.iter_mut().for_each(without_floats);
                return BoxNode::element(style, inside);
            }
            7 | 8 => {
                let along = self.pick(&[FlexDirection::Row, FlexDirection::Column]);
                let mut container = flex_container(along, FlexWrap::NoWrap);
                (container.height, container.max_height) = (style.height, style.max_height);
                return BoxNode::element(container, children(self));
            }
            10 => {
                let mut set = styled(Display::InlineBlock);
                (set.height, set.max_height) = (style.height, style.max_height);
                let set = BoxNode::element(set, children(self));
                return BoxNode::element(style, vec![text("a "), set, text(" b c")]);
            }
            _ => {}
        }
        BoxNode::element(style, children(self))
    }
}

/// What of a picture is on each page, from where to where down it, by the page; and how high
/// it is.
type Parts = (Vec<(usize, f64, f64)>, f64);

/// The parts of each picture, by its anchor.
fn pictures(laid: &Layout, high: f64) -> BTreeMap<u32, Parts> {
    let mut pictures: BTreeMap<u32, Parts> = BTreeMap::new();
    for (at, page) in laid.pages.iter().enumerate() {
        for sheet in std::iter::once(page).chain(&page.repeated) {
            for picture in &sheet.replaced {
                let anchor = picture.anchor.expect("each has one");
                let cut = sheet.cuts.iter().find(|cut| cut.anchor == anchor);
                let (top, bottom) = cut.map_or((0.0, high), |cut| (cut.y, cut.y + cut.height));
                let from = (top - picture.y).max(0.0);
                let to = (bottom - picture.y).min(picture.height);
                let known = pictures.entry(anchor).or_default();
                known.0.push((at, from, to));
                known.1 = picture.height;
            }
        }
    }
    pictures
}

/// **Whatever holds what, every line is on a page and all of it is**, and each text is read
/// in its order: over a thousand documents of boxes in boxes of every kind, many of them
/// lower than what they hold, on pages of six sizes. And so is every picture, or it is on as
/// many pages as it takes, each going on where the one before ends.
///
/// What a box clips may end past the page that it is on, where nobody sees it, and one that
/// is positioned stays where it is.
#[test]
fn every_line_of_any_document_is_all_on_a_page() {
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    let (mut looked, mut gone_on, mut sliced) = (0, 0, 0);
    for case in 0..1_000 {
        let children = (0..1 + dice.roll(4)).map(|_| dice.node(3)).collect();
        let tree = BoxNode::element(block(), children);
        let high = dice.pick(&[26.0, 40.0, 60.0, 61.0, 100.0, 400.0]);
        let laid = run(&tree, 100.0, high);
        conserved(&tree, &laid);
        if laid.pages.iter().any(|page| !page.clips.is_empty()) {
            continue;
        }
        looked += 1;
        gone_on += usize::from(laid.pages.len() > 1);
        for (at, page) in laid.pages.iter().enumerate() {
            let runs = page.runs.iter().filter(|run| run.painted);
            for run in runs.filter(|run| !run.text.contains('p')) {
                let (top, bottom) = (run.y - BASELINE, run.y + 3.0);
                assert!(
                    top > -1e-6 && bottom < high + 1e-6,
                    "case {case}: {:?} is from {top} to {bottom} of page {at}, {high} high: {}",
                    run.text,
                    told(&tree),
                );
            }
        }
        let pictures = pictures(&laid, high).into_iter();
        for (anchor, (parts, height)) in pictures.filter(|(_, (_, height))| *height > 0.0) {
            sliced += usize::from(parts.len() > 1);
            assert!(parts.len() == 1 || height > high, "case {case}: {parts:?}");
            let mut before = (None, 0.0);
            for (page, from, to) in &parts {
                let follows = before.0.is_none_or(|before| before + 1 == *page);
                assert!(
                    follows && (from - before.1).abs() < 1e-6 && to > from,
                    "case {case}: {anchor} is on {parts:?}, {high} high: {}",
                    told(&tree),
                );
                before = (Some(*page), *to);
            }
            assert!((before.1 - height).abs() < 1e-6, "case {case}: {parts:?}");
        }
    }
    assert!(
        looked > 500 && gone_on > 300,
        "{looked}, {gone_on} on more pages"
    );
    assert!(sliced > 50, "{sliced} pictures on more pages than one");
}
