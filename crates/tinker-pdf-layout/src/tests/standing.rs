//! Where a box that is out of the flow stands on the line that the document has it in, where
//! no inset says where it is: its static position, CSS 2.2 §10.3.7 and §10.6.4 with
//! `css-position-3` §3.5.2.
//!
//! A letter is ten points wide and a line twelve high.

use super::*;

/// A box that is out of the flow and has the insets, which reads `body`, and which would be on
/// the line were it in the flow.
fn apart(insets: [Option<f64>; 4], body: &str) -> BoxNode {
    let mut style = tinted(inset_by(Position::Absolute, insets));
    style.display = Display::Inline;
    BoxNode::element(style, vec![text(body)])
}

fn stands(body: &str) -> BoxNode {
    apart([None; 4], body)
}

/// The same of a box that would be a block.
fn below(body: &str) -> BoxNode {
    let mut node = stands(body);
    node.style.display = Display::Block;
    node
}

fn paragraph(set: impl FnOnce(&mut ComputedStyle), inside: Vec<BoxNode>) -> BoxNode {
    let mut style = block();
    set(&mut style);
    BoxNode::element(style, inside)
}

/// Where the box is that reads `P`, in a paragraph under one of a line, on a page of a
/// hundred points.
fn on(set: impl FnOnce(&mut ComputedStyle), inside: Vec<BoxNode>) -> (f64, f64) {
    let tree = BoxNode::element(block(), vec![para("over"), paragraph(set, inside)]);
    let laid = run(&tree, 100.0, 400.0);
    conserved(&tree, &laid);
    assert_eq!(laid.warnings, []);
    let (x, y) = placed(&laid, "P");
    (x, y - 12.0)
}

/// **It stands after what is before it on the line, at the line's top**, whichever line that
/// is and wherever its text begins.
#[test]
fn a_box_stands_on_the_line_after_what_is_before_it() {
    let plain = |_: &mut ComputedStyle| {};
    let narrow = |style: &mut ComputedStyle| style.width = basis(50.0);
    assert_eq!(on(plain, vec![stands("P"), text("aa bb")]), (0.0, 0.0));
    assert_eq!(
        on(plain, vec![text("aa "), stands("P"), text("bb")]),
        (30.0, 0.0)
    );
    assert_eq!(on(plain, vec![text("aa"), stands("P")]), (20.0, 0.0));
    let third = vec![text("aaaa bbbb cc"), stands("P"), text("dd")];
    assert_eq!(on(narrow, third), (20.0, 24.0));
    // In boxes on the line.
    let inner = BoxNode::element(base(), vec![text("bb"), stands("P"), text("c")]);
    let outer = BoxNode::element(base(), vec![text("aa "), inner]);
    assert_eq!(on(plain, vec![outer]), (50.0, 0.0));
    // The line is not where its room begins.
    let aligned = |align| move |style: &mut ComputedStyle| style.text_align = align;
    let inside = || vec![text("aa"), stands("P"), text("bb")];
    assert_eq!(on(aligned(TextAlign::Center), inside()), (50.0, 0.0));
    assert_eq!(on(aligned(TextAlign::Right), inside()), (80.0, 0.0));
    let indented = |style: &mut ComputedStyle| style.text_indent = LengthPercentage::Px(15.0);
    assert_eq!(on(indented, inside()), (35.0, 0.0));
    let float = float_box(Float::Left, 30.0, "F");
    assert_eq!(on(plain, vec![float, text("aa"), stands("P")]), (50.0, 0.0));
}

/// Where the line ends at it: it is still on that if the line had no more room, and on the
/// next one after a break that is forced, whether anything else is on that or not.
#[test]
fn a_box_at_the_end_of_a_line_is_on_it_unless_a_break_is_before_it() {
    let narrow = |style: &mut ComputedStyle| style.width = basis(50.0);
    let kept = |style: &mut ComputedStyle| style.white_space = WhiteSpace::Pre;
    let broken = vec![text("aaaa "), stands("P"), text("bbbb")];
    assert_eq!(on(narrow, broken), (40.0, 0.0));
    let line = |body: &str| {
        let mut own = base();
        own.white_space = WhiteSpace::Pre;
        BoxNode::text(own, body)
    };
    assert_eq!(
        on(kept, vec![line("aa\n"), stands("P"), line("bb")]),
        (0.0, 12.0)
    );
    assert_eq!(on(kept, vec![line("aa\n"), stands("P")]), (0.0, 12.0));
}

/// **A block would break the line**: it is at the left edge of the box that the lines are in,
/// under the line that has what is before it, and over them all where nothing is.
#[test]
fn a_box_that_would_be_a_block_is_under_its_line() {
    let centred = |style: &mut ComputedStyle| style.text_align = TextAlign::Center;
    assert_eq!(on(centred, vec![below("P"), text("aa bb")]), (0.0, 0.0));
    assert_eq!(
        on(centred, vec![text(" "), below("P"), text("aa bb")]),
        (0.0, 0.0)
    );
    assert_eq!(
        on(centred, vec![text("aa "), below("P"), text("bb")]),
        (0.0, 12.0)
    );
    let inner = BoxNode::element(base(), vec![text("aa"), below("P")]);
    assert_eq!(on(centred, vec![inner]), (0.0, 12.0));
}

/// A line that is read from the right has it to the left of what is before it.
#[test]
fn a_box_on_a_line_from_the_right_is_to_the_left() {
    let from_the_right = |style: &mut ComputedStyle| style.direction = Direction::Rtl;
    let inside = vec![text("aa"), stands("P"), text("bb")];
    // The four letters end at a hundred, and two of them are before it.
    assert_eq!(on(from_the_right, inside), (70.0, 0.0));
    assert_eq!(
        on(from_the_right, vec![stands("P"), text("aa")]),
        (90.0, 0.0)
    );
}

/// Of the two only the one that no inset states is the line's to say.
#[test]
fn an_inset_says_where_it_is_on_its_own_axis() {
    let inside = |insets| vec![text("aa"), apart(insets, "P"), text("bb")];
    let container = |style: &mut ComputedStyle| style.position = Position::Relative;
    assert_eq!(
        on(container, inside([Some(5.0), None, None, None])),
        (20.0, 5.0)
    );
    assert_eq!(
        on(container, inside([None, None, None, Some(7.0)])),
        (7.0, 0.0)
    );
    assert_eq!(
        on(container, inside([None, Some(7.0), None, None])),
        (83.0, 0.0)
    );
}

/// **It is no wider than what is left of its containing block after that**: §10.3.7 has a box of
/// `auto` width shrink to fit into it, which is known when the line is.
#[test]
fn a_box_on_a_line_fits_into_the_rest_of_its_containing_block() {
    let tree = |lead: &str| {
        let inside = vec![text(lead), stands("ppp qqq rrr")];
        BoxNode::element(block(), vec![paragraph(|_| {}, inside), para("z")])
    };
    for (lead, lines) in [
        ("", vec![("ppp qqq", (0.0, 0.0)), ("rrr", (0.0, 12.0))]),
        (
            "aaaaaa",
            vec![
                ("ppp", (60.0, 0.0)),
                ("qqq", (60.0, 12.0)),
                ("rrr", (60.0, 24.0)),
            ],
        ),
    ] {
        let tree = tree(lead);
        let laid = run(&tree, 100.0, 400.0);
        conserved(&tree, &laid);
        for (line, place) in lines {
            assert_eq!(placed(&laid, line), place, "after {lead:?}");
        }
        assert_eq!(placed(&laid, "z").0, 0.0);
    }
}

/// It goes with the line wherever that goes: in a cell, an inline block and a float, and on
/// the page that the line is on.
#[test]
fn a_box_goes_with_the_line_that_it_stands_on() {
    let inside = || paragraph(|_| {}, vec![text("aa"), stands("P")]);
    let cell = |inside| BoxNode::element(styled(Display::TableCell), vec![inside]);
    let row = row_of(vec![cell_of("cccc"), cell(inside())]);
    let stands_in = BoxNode::element(styled(Display::InlineBlock), vec![inside()]);
    let round = BoxNode::element(block(), vec![text("xx "), stands_in]);
    let float = BoxNode::element(floated(Float::Right, 40.0), vec![inside()]);
    for (kind, node, x) in [
        ("a cell", table_of(vec![row]), 60.0),
        ("an inline block", round, 50.0),
        ("a float", float, 80.0),
    ] {
        let mut spaced = para("s");
        spaced.style.height = basis(55.0);
        let tree = BoxNode::element(block(), vec![spaced, node, para("z")]);
        let laid = run(&tree, 100.0, 60.0);
        conserved(&tree, &laid);
        assert_eq!(page_of(&laid, "P"), page_of(&laid, "aa"), "{kind}");
        assert_eq!(placed(&laid, "P"), (x, 0.0), "{kind}");
    }
}

/// Two thousand of them on lines of a few hundred cost what there is on the lines.
#[test]
fn many_boxes_on_a_line_cost_what_is_on_it() {
    let inside: Vec<BoxNode> = (0..2_000).flat_map(|_| [text("a"), stands("P")]).collect();
    let tree = BoxNode::element(block(), inside);
    let laid = run(&tree, 1.0e6, 400.0);
    conserved(&tree, &laid);
    let runs = laid.pages[0].runs.iter().filter(|run| run.text == "P");
    let places: Vec<f64> = runs.map(|run| run.x).collect();
    let expected: Vec<f64> = (1..=2_000).map(|at| 10.0 * f64::from(at)).collect();
    assert_eq!(places, expected);
}
