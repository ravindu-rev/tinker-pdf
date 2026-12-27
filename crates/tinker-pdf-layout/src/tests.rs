//! The crate's own tests, by the specification each is about.
//!
//! # The metrics are one point per point on purpose
//!
//! Every number below is arithmetic a reader can check: a character of a
//! ten-point font is ten points wide, so a hundred-point line holds ten of
//! them, and a line box is twelve points tall because `line-height: normal` is
//! 1.2. A test whose expected number came out of running the code is a
//! regression test and not a test of the specification, and this file is meant
//! to be the second kind.

use tinker_pdf_css::cascade::ComputedStyle;
use tinker_pdf_css::property::{
    AlignContent, AlignItems, AlignSelf, BorderCollapse, BorderStyle, BoxSizing, Clear, Color,
    ColumnCount, ColumnFill, ColumnSpan, ColumnWidth, Direction, Display, FlexDirection, FlexWrap,
    Float, Gap, Hyphens, Inset, JustifyContent, LengthPercentage, LineHeight, ListStylePosition,
    ListStyleType, MarginValue, MaxSize, MinSize, Overflow, OverflowWrap, PageBreak,
    PageBreakInside, Position, Side, Sides, Size, TextAlign, TextDecoration, UnicodeBidi,
    VerticalAlign, Visibility, WhiteSpace, ZIndex,
};

use crate::flex;
use crate::flow::marker_text;
use crate::metrics::FixedPitch;
use crate::table;
use crate::{
    layout, layout_with, BoxNode, Budget, Content, EmbeddingKind, FrameFragment, FrameKind,
    Intrinsic, Layout, Limits, Options, Refusal, Warning,
};

mod beyond;
mod columns;
mod grounds;
mod high;
mod optimal;
mod parts;
mod protruding;
mod standing;

/// One point of advance per point of font size.
const METRICS: FixedPitch = FixedPitch {
    advance: 1.0,
    ascent: 0.8,
    descent: 0.2,
};

fn base() -> ComputedStyle {
    let mut style = ComputedStyle::initial();
    style.font_size = 10.0;
    style
}

fn block() -> ComputedStyle {
    let mut style = base();
    style.display = Display::Block;
    style
}

fn px(value: f64) -> MarginValue {
    MarginValue::Length(LengthPercentage::Px(value))
}

fn text(body: &str) -> BoxNode {
    BoxNode::text(base(), body)
}

fn para(body: &str) -> BoxNode {
    BoxNode::element(block(), vec![text(body)])
}

fn run(tree: &BoxNode, width: f64, height: f64) -> Layout {
    layout(
        tree,
        &METRICS,
        &Options::new(width, height),
        &Limits::DEFAULT,
    )
    .expect("the fixture is under every cap")
}

/// The baselines on one page, which is where a block ended up.
fn baselines(laid: &Layout, page: usize) -> Vec<f64> {
    laid.pages[page].runs.iter().map(|run| run.y).collect()
}

fn page_text(laid: &Layout, page: usize) -> String {
    laid.pages[page]
        .runs
        .iter()
        .filter(|run| !run.generated)
        .map(|run| run.text.as_str())
        .collect()
}

/// The stream text conservation is about: every non-whitespace character, in
/// order.
fn conservable(body: &str) -> String {
    body.chars().filter(|c| !c.is_whitespace()).collect()
}

// ---- css-box-3, the box model ----------------------------------------------

/// An `auto` width fills the containing block, less this box's own margins,
/// borders and padding.
#[test]
fn an_auto_width_block_fills_what_is_left_of_its_containing_block() {
    let mut style = block();
    style.margin.left = px(10.0);
    style.margin.right = px(20.0);
    style.background_color = Color {
        r: 1,
        g: 2,
        b: 3,
        a: 255,
    };
    let tree = BoxNode::element(block(), vec![BoxNode::element(style, vec![text("x")])]);
    let laid = run(&tree, 200.0, 400.0);
    let fragment = &laid.pages[0].boxes[0];
    assert_eq!(fragment.x, 10.0);
    assert_eq!(fragment.width, 170.0);
}

/// `box-sizing` decides whether `width` is the content or the border box, and
/// the difference is only visible on a box that **has** a border and a padding.
///
/// A fixture with neither gets the same answer from both values, which is why
/// this one has both — the same shape as gap 30's ordering fixture and gap 31
/// milestone 3's two containers.
#[test]
fn box_sizing_is_the_difference_between_a_hundred_and_a_hundred_and_thirty() {
    let make = |sizing: BoxSizing| {
        let mut style = block();
        style.width = Size::Length(LengthPercentage::Px(100.0));
        style.box_sizing = sizing;
        style.padding = Sides::all(LengthPercentage::Px(10.0));
        style.border_width = Sides::all(5.0);
        style.border_style = Sides::all(BorderStyle::Solid);
        let tree = BoxNode::element(block(), vec![BoxNode::element(style, vec![text("x")])]);
        let laid = run(&tree, 400.0, 400.0);
        laid.pages[0].boxes[0].width
    };
    assert_eq!(make(BoxSizing::BorderBox), 100.0);
    assert_eq!(make(BoxSizing::ContentBox), 130.0);
}

/// §10.3.3: two `auto` margins centre a box of specified width.
#[test]
fn two_auto_margins_centre_a_block() {
    let mut style = block();
    style.width = Size::Length(LengthPercentage::Px(100.0));
    style.margin.left = MarginValue::Auto;
    style.margin.right = MarginValue::Auto;
    style.background_color = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 255,
    };
    let tree = BoxNode::element(block(), vec![BoxNode::element(style, vec![text("x")])]);
    let laid = run(&tree, 300.0, 400.0);
    assert_eq!(laid.pages[0].boxes[0].x, 100.0);
}

/// §8.3: a percentage margin is a percentage of the containing block's
/// **width**, on all four sides — including the top, which is the one that
/// surprises.
#[test]
fn a_percentage_margin_is_of_the_width_even_at_the_top() {
    let mut style = block();
    style.margin.top = MarginValue::Length(LengthPercentage::Percent(10.0));
    let tree = BoxNode::element(block(), vec![BoxNode::element(style, vec![text("x")])]);
    let laid = run(&tree, 200.0, 400.0);
    // Ten per cent of two hundred is twenty, plus the nine-point ascent-and-
    // leading of the line box. Ten per cent of the *height* would be forty.
    assert_eq!(baselines(&laid, 0), vec![29.0]);
}

/// A border whose style is `none` has a used width of zero, whatever
/// `border-width` says (§8.5.3).
#[test]
fn a_border_width_with_no_border_style_moves_nothing() {
    let mut style = block();
    style.border_width = Sides::all(20.0);
    style.border_style = Sides::all(BorderStyle::None);
    let tree = BoxNode::element(block(), vec![BoxNode::element(style, vec![text("x")])]);
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(baselines(&laid, 0), vec![9.0]);
}

// ---- CSS 2.2 section 8.3.1, collapsing margins ------------------------------
//
// Three cases, three tests, and they are separate on purpose. A single fixture
// with a parent, a first child and an empty sibling exercises all three and
// passes if any two of them are right.

/// Case 1: a box's bottom margin and the next box's top margin collapse.
#[test]
fn margins_collapse_between_adjacent_siblings() {
    let mut first = block();
    first.margin.bottom = px(20.0);
    let mut second = block();
    second.margin.top = px(30.0);
    let tree = BoxNode::element(
        block(),
        vec![
            BoxNode::element(first, vec![text("a")]),
            BoxNode::element(second, vec![text("b")]),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    // 12 for the first line box, then max(20, 30) rather than 20 + 30.
    assert_eq!(baselines(&laid, 0), vec![9.0, 51.0]);
}

/// Case 2: a parent's top margin and its first child's collapse, when nothing
/// separates them.
#[test]
fn margins_collapse_between_a_parent_and_its_first_child() {
    let mut parent = block();
    parent.margin.top = px(20.0);
    let mut child = block();
    child.margin.top = px(30.0);
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            parent,
            vec![BoxNode::element(child, vec![text("a")])],
        )],
    );
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(baselines(&laid, 0), vec![39.0]);
}

/// Case 3: a box with nothing in it collapses **through** itself, so its own
/// two margins and the two around it are all one margin.
#[test]
fn an_empty_boxs_margins_collapse_through_it() {
    let mut empty = block();
    empty.margin.top = px(20.0);
    empty.margin.bottom = px(30.0);
    let tree = BoxNode::element(
        block(),
        vec![para("a"), BoxNode::element(empty, Vec::new()), para("b")],
    );
    let laid = run(&tree, 200.0, 400.0);
    // 12 for the first line, then max(20, 30) — not 20 + 30, and not 20 or 30
    // taken alone with the other lost.
    assert_eq!(baselines(&laid, 0), vec![9.0, 51.0]);
}

/// A border between a parent and its first child stops case 2, which is the
/// clause that says *when* they collapse rather than *that* they do.
#[test]
fn a_border_stops_a_parent_collapsing_with_its_first_child() {
    let mut parent = block();
    parent.margin.top = px(20.0);
    parent.border_width = Sides::all(5.0);
    parent.border_style = Sides::all(BorderStyle::Solid);
    let mut child = block();
    child.margin.top = px(30.0);
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            parent,
            vec![BoxNode::element(child, vec![text("a")])],
        )],
    );
    let laid = run(&tree, 200.0, 400.0);
    // 20 of parent margin, 5 of border, 30 of child margin, 9 of ascent.
    assert_eq!(baselines(&laid, 0), vec![64.0]);
}

/// A page with one box on it that holds `children` and has a flow of its own, as each of
/// the kinds of box that has: a float, an inline block, a box taken out of the flow, a
/// flex item and a table's cell. With it, the top and the height of the box, over and
/// under which it has a margin of five points where it is of a kind that has any.
fn with_flows_of_their_own(children: &[BoxNode]) -> Vec<(&'static str, Layout, (f64, f64))> {
    let grounded = |mut style: ComputedStyle| {
        style.margin.top = px(5.0);
        style.margin.bottom = px(5.0);
        style.background_color = Color::BLACK;
        BoxNode::element(style, children.to_vec())
    };
    let kinds = [
        ("float", vec![grounded(floated(Float::Left, 60.0))]),
        ("inline block", vec![grounded(styled(Display::InlineBlock))]),
        (
            "out of the flow",
            vec![grounded(placed_at(
                Position::Absolute,
                Some(0.0),
                Some(0.0),
                None,
            ))],
        ),
        (
            "flex item",
            vec![BoxNode::element(
                styled(Display::Flex),
                vec![grounded(block())],
            )],
        ),
        (
            "cell",
            vec![table_of(vec![row_of(vec![grounded(styled(
                Display::TableCell,
            ))])])],
        ),
    ];
    let laid = kinds.map(|(kind, body)| {
        let tree = BoxNode::element(block(), body);
        let laid = run(&tree, 200.0, 400.0);
        conserved(&tree, &laid);
        let mut grounds = laid.pages[0].boxes.iter().filter(|b| b.background.a > 0);
        let ground = grounds.next().map(|b| (b.y, b.height));
        assert_eq!(grounds.count(), 0, "{kind}");
        (kind, laid, ground.unwrap())
    });
    laid.into()
}

/// §8.3.1: the margins of a float, of an inline block, of a box that is positioned
/// absolutely and of a flex item *"do not collapse (not even with their in-flow
/// children)"*, at the top nor at the bottom.
#[test]
fn the_margins_in_a_box_with_a_flow_of_its_own_stay_in_it() {
    let child = para_with("X", |style| {
        style.margin.top = px(10.0);
        style.margin.bottom = px(10.0);
    });
    for (kind, laid, ground) in with_flows_of_their_own(&[child]) {
        // The box's own margin, which a cell has none of; then the child's in the box.
        let top = if kind == "cell" { 0.0 } else { 5.0 };
        assert_eq!(baselines(&laid, 0), vec![top + 19.0], "{kind}");
        assert_eq!(ground, (top, 32.0), "{kind}");
    }
}

/// §10.6.7: a box with a flow of its own is as high as the floats in it reach, so what is
/// after it is under them.
#[test]
fn a_box_with_a_flow_of_its_own_is_as_high_as_the_floats_in_it() {
    let picture = BoxNode::element(
        floated(Float::Left, 20.0),
        vec![para("i"), para("j"), para("k")],
    );
    for (kind, laid, ground) in with_flows_of_their_own(&[picture, text("t")]) {
        let top = if kind == "cell" { 0.0 } else { 5.0 };
        assert_eq!(ground, (top, 36.0), "{kind}");
        assert_eq!(placed(&laid, "t"), (20.0, top), "{kind}");
    }
}

/// §8.3.1's arithmetic: the **maximum of the positive** margins plus the
/// **minimum of the negative** ones, which is not the maximum of the signed
/// values.
#[test]
fn a_negative_margin_is_added_rather_than_beaten() {
    let mut first = block();
    first.margin.bottom = px(-10.0);
    let mut second = block();
    second.margin.top = px(30.0);
    let tree = BoxNode::element(
        block(),
        vec![
            BoxNode::element(first, vec![text("a")]),
            BoxNode::element(second, vec![text("b")]),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    // 12 + (30 - 10) + 9. A build that took max() over the signed values would
    // put it at 12 + 30 + 9 = 51.
    assert_eq!(baselines(&laid, 0), vec![9.0, 41.0]);
}

// ---- CSS 2.2 section 9.4.1 and 9.4.2 ---------------------------------------

/// §9.2.1.1: block-level and inline-level siblings, so the inline runs are
/// wrapped in anonymous block boxes.
#[test]
fn inline_siblings_of_a_block_get_an_anonymous_block_each() {
    let tree = BoxNode::element(block(), vec![text("before"), para("middle"), text("after")]);
    let laid = run(&tree, 200.0, 400.0);
    // Three line boxes in document order, not one line with the block's text
    // spliced into it.
    assert_eq!(baselines(&laid, 0), vec![9.0, 21.0, 33.0]);
    assert_eq!(page_text(&laid, 0), "beforemiddleafter");
}

/// §10.8.1's strut: a line box is at least as tall as its block container's
/// own font and `line-height`, and as tall as the tallest inline on it.
#[test]
fn a_line_box_takes_the_taller_of_the_strut_and_its_content() {
    let mut big = base();
    big.font_size = 20.0;
    let tree = BoxNode::element(block(), vec![BoxNode::text(big, "x")]);
    let laid = run(&tree, 400.0, 400.0);
    // 20-point text: line-height 24, ascent 16, half-leading 2, so the
    // baseline is 18 rather than the strut's 9.
    assert_eq!(baselines(&laid, 0), vec![18.0]);
}

/// A `line-height` in points is used as written; a number is re-multiplied by
/// each element's own font size.
#[test]
fn a_line_height_number_and_a_length_are_different_things() {
    let mut number = block();
    number.line_height = LineHeight::Number(2.0);
    let laid = run(&BoxNode::element(number, vec![text("x")]), 400.0, 400.0);
    // 20 tall, ascent 8, half-leading 5, baseline 13.
    assert_eq!(baselines(&laid, 0), vec![13.0]);

    let mut length = block();
    length.line_height = LineHeight::Px(30.0);
    let laid = run(&BoxNode::element(length, vec![text("x")]), 400.0, 400.0);
    assert_eq!(baselines(&laid, 0), vec![18.0]);
}

/// `visibility: hidden` is laid out and not painted; `display: none` is
/// neither.
#[test]
fn hidden_is_laid_out_and_none_is_not() {
    let mut hidden = block();
    hidden.visibility = Visibility::Hidden;
    // `visibility` inherits, and the cascade is what does the inheriting: a
    // fixture that builds computed styles by hand has to do it itself, which
    // is why the text node carries the value as well as the box.
    let mut hidden_text = base();
    hidden_text.visibility = Visibility::Hidden;
    let tree = BoxNode::element(
        block(),
        vec![
            BoxNode::element(hidden, vec![BoxNode::text(hidden_text, "a")]),
            para("b"),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(baselines(&laid, 0), vec![9.0, 21.0]);
    assert!(!laid.pages[0].runs[0].painted);
    assert!(laid.pages[0].runs[1].painted);

    let mut gone = block();
    gone.display = Display::None;
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(gone, vec![text("a")]), para("b")],
    );
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(baselines(&laid, 0), vec![9.0]);
    assert_eq!(page_text(&laid, 0), "b");
}

// ---- css-text-3 section 4.1, white-space processing -------------------------

/// Phase I, §4.1.1, against a source indented the way milestone 1's real books
/// are.
#[test]
fn phase_one_collapses_an_indented_source() {
    // Exactly the shape pandoc and calibre write: a newline and eight spaces
    // between elements, and two spaces after a full stop.
    let source = "\n        The sea.  The sea,\n        and the ships.\n    ";
    let laid = run(&para(source), 4_000.0, 400.0);
    assert_eq!(page_text(&laid, 0), "The sea. The sea, and the ships.");
}

/// Phase I again, across an element boundary — §4.1.1's *"even one outside the
/// boundary of the inline containing that space"*.
///
/// This is the failure that is **not** visible: two spaces between two
/// emphasised words look like one space to anybody reading the page, and the
/// line breaks move.
#[test]
fn phase_one_collapses_across_an_element_boundary() {
    let both_sides = BoxNode::element(
        block(),
        vec![
            BoxNode::element(base(), vec![text("a ")]),
            BoxNode::element(base(), vec![text(" b")]),
        ],
    );
    assert_eq!(page_text(&run(&both_sides, 400.0, 400.0), 0), "a b");

    // **The half that tells a shared collapser from a per-element one**, and
    // the survivor of the first injection pass. In the fixture above the first
    // run *ends* with a space, so a fresh collapser per element removes the
    // second run's leading space as a leading space and answers `a b` too — the
    // right answer for the wrong reason, and a test that cannot fail.
    //
    // Here the first run ends with a letter. A collapser carried across the
    // boundary sees no pending space and keeps the one that follows; a fresh
    // one per element treats it as the start of a context and deletes it,
    // which welds two words into `ab`. §4.1.1's *"even one outside the
    // boundary of the inline containing that space"* is exactly this case.
    let only_the_second = BoxNode::element(
        block(),
        vec![
            BoxNode::element(base(), vec![text("a")]),
            BoxNode::element(base(), vec![text(" b")]),
        ],
    );
    assert_eq!(page_text(&run(&only_the_second, 400.0, 400.0), 0), "a b");
}

/// Phase II, §4.1.2, at the ends of a wrapped line — a **different** phase at a
/// different time, and a build with only phase I sets a space at the start of
/// every line after the first.
#[test]
fn phase_two_trims_the_space_a_line_broke_at() {
    // Ten characters a line: "aaaa bbbb" is nine, so the break is after the
    // space and "bbbb" starts the second line at x = 0.
    let laid = run(&para("aaaaaa bbbb cccc"), 60.0, 400.0);
    assert_eq!(page_text(&laid, 0), "aaaaaabbbbcccc");
    let xs: Vec<f64> = laid.pages[0].runs.iter().map(|r| r.x).collect();
    assert_eq!(xs, vec![0.0, 0.0, 0.0]);
    // And the trailing space of the first line was hung rather than set: the
    // line is six characters wide, not seven.
    assert_eq!(laid.pages[0].runs[0].width, 60.0);
}

/// **Every run carries the bidi paragraph it is part of** (`TextRun::paragraph`),
/// which is what a caller resolving UAX #9 over a paragraph rather than a line
/// gathers its lines by (review of lane 8C).
///
/// `aa bb cc` wrapped to three lines is one paragraph; a preserved newline
/// under `white-space: pre`, a forced break of bidi type `B`, starts the next
/// (`css-writing-modes-3` §2.4), and the next block's text another. Numbered
/// from one in the order they are set.
#[test]
fn every_run_carries_its_bidi_paragraph() {
    let mut pre = block();
    pre.white_space = WhiteSpace::Pre;
    let tree = BoxNode::element(
        block(),
        vec![
            para("aa bb cc"),
            BoxNode::element(pre.clone(), vec![BoxNode::text(pre, "dd\nee")]),
        ],
    );
    let laid = run(&tree, 30.0, 400.0);
    let numbered: Vec<(&str, usize)> = laid.pages[0]
        .runs
        .iter()
        .map(|run| (run.text.as_str(), run.paragraph))
        .collect();
    assert_eq!(
        numbered,
        [("aa", 1), ("bb", 1), ("cc", 1), ("dd", 2), ("ee", 3)]
    );
}

/// `white-space: pre` preserves both the spaces and the segment breaks;
/// `pre-line` preserves the breaks and collapses the spaces.
#[test]
fn pre_and_pre_line_differ_about_the_spaces_and_agree_about_the_breaks() {
    let source = "a   b\nc";
    let mut pre = block();
    pre.white_space = WhiteSpace::Pre;
    let laid = run(
        &BoxNode::element(pre.clone(), vec![BoxNode::text(pre, source)]),
        400.0,
        400.0,
    );
    assert_eq!(page_text(&laid, 0), "a   bc");
    assert_eq!(baselines(&laid, 0), vec![9.0, 21.0]);

    let mut pre_line = block();
    pre_line.white_space = WhiteSpace::PreLine;
    let laid = run(
        &BoxNode::element(pre_line.clone(), vec![BoxNode::text(pre_line, source)]),
        400.0,
        400.0,
    );
    assert_eq!(page_text(&laid, 0), "a bc");
    assert_eq!(baselines(&laid, 0), vec![9.0, 21.0]);
}

/// `white-space: nowrap` collapses like `normal` and does not wrap, and the
/// two facts are separate: a build that made it preserve spaces would still
/// pass a test that only looked at the line count.
#[test]
fn nowrap_collapses_and_does_not_wrap() {
    let mut style = block();
    style.white_space = WhiteSpace::NoWrap;
    let laid = run(
        &BoxNode::element(style.clone(), vec![BoxNode::text(style, "aa  bb cc")]),
        30.0,
        400.0,
    );
    assert_eq!(page_text(&laid, 0), "aa bb cc");
    assert_eq!(baselines(&laid, 0).len(), 1);
}

// ---- css-text-3 section 5.4, overflow-wrap ---------------------------------

/// A word longer than the line overflows under `overflow-wrap: normal` and is
/// broken under `break-word`.
#[test]
fn overflow_wrap_decides_what_happens_to_a_word_longer_than_the_line() {
    let laid = run(&para("aaaaaaaaaa"), 40.0, 400.0);
    assert_eq!(baselines(&laid, 0).len(), 1);
    assert!(laid
        .warnings
        .iter()
        .any(|(w, _)| *w == Warning::LineOverflowed));

    let mut style = block();
    style.overflow_wrap = OverflowWrap::BreakWord;
    let mut inner = base();
    inner.overflow_wrap = OverflowWrap::BreakWord;
    let laid = run(
        &BoxNode::element(style, vec![BoxNode::text(inner, "aaaaaaaaaa")]),
        40.0,
        400.0,
    );
    assert_eq!(baselines(&laid, 0).len(), 3);
    assert_eq!(page_text(&laid, 0), "aaaaaaaaaa");
}

/// One kind of typographic character unit each, as UAX #29 and its one
/// tailoring make them (`grapheme`): every character ten points wide here,
/// a mark included, so each is wider than a ten-point line.
const UNITS: [(&str, &str); 10] = [
    ("a nonspacing mark", "e\u{301}"),
    ("a spacing mark", "\u{915}\u{93f}"),
    ("an enclosing mark", "a\u{20dd}"),
    ("a letter and a ZWJ", "a\u{200d}"),
    ("a Hangul syllable in jamo", "\u{1100}\u{1161}\u{11a8}"),
    ("a conjunct", "\u{915}\u{94d}\u{924}"),
    ("an emoji and its modifier", "\u{1f44d}\u{1f3fd}"),
    ("an emoji ZWJ sequence", "\u{1f469}\u{200d}\u{1f4bb}"),
    ("a flag", "\u{1f1ec}\u{1f1e7}"),
    ("Myanmar's vowel sign AA on its letter", "\u{1019}\u{102c}"),
];

/// Each line's text of three of `unit` in a row, at ten points, the
/// paragraph and its text both set as `set` sets them.
fn unit_lines(unit: &str, set: impl Fn(&mut ComputedStyle)) -> Vec<String> {
    let mut paragraph = block();
    set(&mut paragraph);
    let mut words = base();
    set(&mut words);
    let laid = run(
        &BoxNode::element(paragraph, vec![BoxNode::text(words, unit.repeat(3))]),
        10.0,
        400.0,
    );
    laid.pages[0]
        .runs
        .iter()
        .map(|run| run.text.clone())
        .collect()
}

/// **No break parts a typographic character unit, whatever offers it**
/// (`css-text-3` §5.5: *"CSS never allows soft wrap opportunities within
/// typographic character units"*; §1.4: the extended grapheme cluster). Three
/// of each kind of unit in a line one character wide: `overflow-wrap:
/// anywhere` and `break-word` break the word between units and not between
/// the characters of one (§5.4: *"grapheme clusters must stay together as one
/// unit"*), and `line-break: anywhere` and `word-break: break-all`, whose
/// opportunities UAX #14 places between its LB9 units, break between
/// clusters — so each line is one whole unit, overflowing. The one exception
/// is §5.5's own: `break-all` keeps the ZWJ's glue (LB8a), so three letters
/// joined by it stay one word.
#[test]
fn no_break_parts_a_typographic_character_unit() {
    for (what, unit) in UNITS {
        let whole = vec![unit.to_owned(); 3];
        let anywhere = unit_lines(unit, |style| style.overflow_wrap = OverflowWrap::Anywhere);
        assert_eq!(anywhere, whole, "{what}, overflow-wrap: anywhere");
        let break_word = unit_lines(unit, |style| style.overflow_wrap = OverflowWrap::BreakWord);
        assert_eq!(break_word, whole, "{what}, overflow-wrap: break-word");
        let line_break = unit_lines(unit, |style| {
            style.line_break = tinker_pdf_css::property::LineBreakStrictness::Anywhere;
        });
        assert_eq!(line_break, whole, "{what}, line-break: anywhere");
        let break_all = unit_lines(unit, |style| {
            style.word_break = tinker_pdf_css::property::WordBreak::BreakAll;
        });
        if unit == "a\u{200d}" {
            assert_eq!(
                break_all,
                vec![unit.repeat(3)],
                "{what}, word-break: break-all"
            );
        } else {
            assert_eq!(break_all, whole, "{what}, word-break: break-all");
        }
    }
}

// ---- css-text-3 section 6, alignment and justification ----------------------

/// The three alignments that move a line, and the one that stretches it.
#[test]
fn the_alignments_put_a_line_where_they_say() {
    let at = |align: TextAlign| {
        let mut style = block();
        style.text_align = align;
        let laid = run(&BoxNode::element(style, vec![text("abcd")]), 100.0, 400.0);
        laid.pages[0].runs[0].x
    };
    assert_eq!(at(TextAlign::Left), 0.0);
    assert_eq!(at(TextAlign::Right), 60.0);
    assert_eq!(at(TextAlign::Center), 30.0);
}

/// Justification distributes the slack over the spaces, and **not over the
/// last line of a paragraph**.
#[test]
fn justification_stretches_every_line_but_the_last() {
    let mut style = block();
    style.text_align = TextAlign::Justify;
    // Ten characters a line, and the **last line has a space in it** — which is
    // the whole of what makes this a test. With `aa bb cc dd` the last line is
    // one word, so there is no gap to stretch and a build that justified it
    // anyway gives the same answer; that fixture survived the injection pass.
    let laid = run(
        &BoxNode::element(style, vec![text("aa bb cc dd ee")]),
        100.0,
        400.0,
    );
    assert_eq!(baselines(&laid, 0).len(), 2);
    let first = &laid.pages[0].runs[0];
    // Eight characters of ink and two spaces, in a hundred points: each space
    // takes an extra (100 - 80) / 2 = 10.
    assert_eq!(first.word_spacing, 10.0);
    assert_eq!(first.width, 100.0);
    let last = &laid.pages[0].runs[1];
    assert_eq!(
        last.word_spacing, 0.0,
        "the last line of a paragraph was justified"
    );
    assert_eq!(last.width, 50.0);
}

/// `text-indent` applies to the **first** line of a block and to no other.
#[test]
fn text_indent_is_the_first_line_only() {
    let mut style = block();
    style.text_indent = LengthPercentage::Px(20.0);
    // Six characters a line, twenty points of indent. The first line has forty
    // points to fill and the second has sixty, so the second holds two words
    // where the first holds one — and a build that subtracted the indent from
    // every line's measure sets three lines instead of two. `aaaa bbbb` cannot
    // tell those apart, which is why it is not the fixture: both answers put
    // one word on each line.
    let laid = run(
        &BoxNode::element(style, vec![text("aa bb cc")]),
        60.0,
        400.0,
    );
    let xs: Vec<f64> = laid.pages[0].runs.iter().map(|r| r.x).collect();
    assert_eq!(xs, vec![20.0, 0.0]);
    assert_eq!(page_text(&laid, 0), "aabb cc");
}

/// **`text-indent` is a margin on the line box's start edge** (`css-text-3`
/// §8.1), and a right-to-left block's start edge is its right (review of
/// lane 8C).
///
/// `aa bb cc dd ee` in a hundred points, twenty of indent: the first line has
/// eighty to fill and holds `aa bb cc` exactly, the second holds `dd ee`. Left
/// to right the first line starts at the indent. Right to left the indent is
/// at the right, so the first line — flush with its start, the right — runs
/// from 0 to 80 and the second, fifty points, starts at fifty. A build that
/// put the indent on the left in both directions started the right-to-left
/// first line at twenty and drew it over the indent's place at the right.
///
/// And beside a float the same holds of the band: a ten-point left float
/// leaves the first line 10 to 110 of a 110-point block, so the left-to-right
/// line starts at 30 and the right-to-left one at 10.
#[test]
fn text_indent_is_on_the_start_side_of_a_right_to_left_line() {
    let xs = |direction: Direction, width: f64, float: bool| {
        let mut style = block();
        style.direction = direction;
        style.text_indent = LengthPercentage::Px(20.0);
        let mut children = Vec::new();
        if float {
            children.push(float_box(Float::Left, 10.0, "F"));
        }
        children.push(text("aa bb cc dd ee"));
        let laid = run(&BoxNode::element(style, children), width, 400.0);
        assert_eq!(baselines(&laid, 0).len(), 2 + usize::from(float));
        laid.pages[0]
            .runs
            .iter()
            .filter(|run| run.text != "F")
            .map(|run| run.x)
            .collect::<Vec<f64>>()
    };
    assert_eq!(xs(Direction::Ltr, 100.0, false), [20.0, 0.0]);
    assert_eq!(xs(Direction::Rtl, 100.0, false), [0.0, 50.0]);
    assert_eq!(xs(Direction::Ltr, 110.0, true), [30.0, 0.0]);
    assert_eq!(xs(Direction::Rtl, 110.0, true), [10.0, 60.0]);
}

// ---- css-writing-modes-3 section 2, direction and unicode-bidi --------------

/// **`start` and `end` are the block's sides** (`css-text-3` §7.1), `left`
/// and `right` the page's, and every run carries its paragraph's direction
/// for whoever orders the line — this crate resolves no levels.
///
/// `abcd` is forty points in a hundred, so a line flush with the far edge
/// starts at sixty.
#[test]
fn start_and_end_follow_the_blocks_direction() {
    let at = |align: TextAlign, direction: Direction| {
        let mut style = block();
        style.text_align = align;
        style.direction = direction;
        let laid = run(&BoxNode::element(style, vec![text("abcd")]), 100.0, 400.0);
        let first = &laid.pages[0].runs[0];
        (first.x, first.paragraph_rtl)
    };
    assert_eq!(at(TextAlign::Start, Direction::Ltr), (0.0, Some(false)));
    assert_eq!(at(TextAlign::End, Direction::Ltr), (60.0, Some(false)));
    assert_eq!(at(TextAlign::Start, Direction::Rtl), (60.0, Some(true)));
    assert_eq!(at(TextAlign::End, Direction::Rtl), (0.0, Some(true)));
    assert_eq!(at(TextAlign::Left, Direction::Rtl), (0.0, Some(true)));
    assert_eq!(at(TextAlign::Right, Direction::Ltr), (60.0, Some(false)));
    // The initial value is `start`, so a right-to-left block that says
    // nothing about alignment is set flush right.
    let mut style = block();
    style.direction = Direction::Rtl;
    let laid = run(&BoxNode::element(style, vec![text("abcd")]), 100.0, 400.0);
    assert_eq!(laid.pages[0].runs[0].x, 60.0);
}

/// **A justified right-to-left paragraph's last line is set at its start,
/// the right** (`css-text-3` §7.2: `text-align-last: auto` is `start`).
///
/// `aa bb cc` fills the first line of a hundred points and is stretched to
/// it; `dd ee` is fifty points, so flush right it starts at fifty.
#[test]
fn a_justified_right_to_left_paragraphs_last_line_is_flush_right() {
    let mut style = block();
    style.text_align = TextAlign::Justify;
    style.direction = Direction::Rtl;
    let laid = run(
        &BoxNode::element(style, vec![text("aa bb cc dd ee")]),
        100.0,
        400.0,
    );
    assert_eq!(baselines(&laid, 0).len(), 2);
    let last = laid.pages[0].runs.last().expect("a last line");
    assert_eq!(last.text, "dd ee");
    assert_eq!(last.x, 50.0, "the last line is not flush right");
    let first = &laid.pages[0].runs[0];
    assert_eq!(first.x, 0.0, "a justified line fills the measure");
}

/// **`unicode-bidi: plaintext` leaves a paragraph's direction to UAX #9**,
/// which this crate asks its metrics provider for — and [`FixedPitch`] has
/// no `Bidi_Class` table, so it cannot say: the run carries `None` and the
/// line is aligned by `direction`, as [`crate::metrics::Metrics::first_strong`]
/// says.
#[test]
fn plaintext_without_a_bidi_provider_is_aligned_by_direction() {
    let mut style = block();
    style.unicode_bidi = UnicodeBidi::Plaintext;
    style.direction = Direction::Rtl;
    let laid = run(&BoxNode::element(style, vec![text("abcd")]), 100.0, 400.0);
    let first = &laid.pages[0].runs[0];
    assert_eq!((first.x, first.paragraph_rtl), (60.0, None));
}

/// **A paragraph of many inline boxes costs its boxes, not their square**
/// (found measuring the review of lane 8C).
///
/// `<span>a</span>` and a space, 2 048 times: 4 096 pieces in one
/// formatting context, set ten characters to the line. Measuring a range
/// and setting a line each walked every span of the context, and the line
/// filler measures at every break opportunity, so the paragraph cost its
/// pieces times its opportunities — 10 000 such spans in one `<p>` took
/// 8.3 s and 20 000 took 37 s, against 0.07 and 0.14 s for the same words
/// without them. Held by count, not by a clock: every span either walk looks
/// at is counted ([`crate::flow::SPANS_LOOKED`]), and the paragraph is held
/// to eight looks a piece.
#[test]
fn a_paragraph_of_many_inline_boxes_costs_its_boxes() {
    const BOXES: usize = 2_048;
    let mut children = Vec::new();
    for _ in 0..BOXES {
        children.push(BoxNode::element(base(), vec![text("a")]));
        children.push(text(" "));
    }
    crate::flow::SPANS_LOOKED.with(|looked| looked.set(0));
    let laid = run(&BoxNode::element(block(), children), 100.0, 1.0e6);
    let looked = crate::flow::SPANS_LOOKED.with(std::cell::Cell::get);
    assert_eq!(laid.text().matches('a').count(), BOXES);
    let pieces = 2 * BOXES;
    assert!(
        looked <= 8 * pieces,
        "{looked} spans looked at for a paragraph of {pieces} pieces"
    );
}

/// [`METRICS`] with UAX #9's P2 over a few characters, counting every
/// character it is asked about: Hebrew letters are `R`, ASCII letters `L`,
/// the seven characters of `DerivedBidiClass.txt`'s `B` separators, and
/// everything else is neutral.
struct FirstStrongCounted {
    looked: std::cell::Cell<usize>,
}

impl crate::metrics::Metrics for FirstStrongCounted {
    fn advance(&self, ch: char, font: &crate::metrics::FontRequest<'_>) -> f64 {
        METRICS.advance(ch, font)
    }

    fn vertical(&self, font: &crate::metrics::FontRequest<'_>) -> crate::metrics::Vertical {
        METRICS.vertical(font)
    }

    fn first_strong(&self, text: &str) -> Option<crate::metrics::FirstStrong> {
        use crate::metrics::FirstStrong;
        for c in text.chars() {
            self.looked.set(self.looked.get() + 1);
            match c {
                '\n' | '\r' | '\u{1C}'..='\u{1E}' | '\u{85}' | '\u{2029}' => {
                    return Some(FirstStrong::Separator)
                }
                'a'..='z' | 'A'..='Z' => return Some(FirstStrong::Left),
                '\u{5D0}'..='\u{5EA}' => return Some(FirstStrong::Right),
                _ => {}
            }
        }
        Some(FirstStrong::Neither)
    }
}

/// [`run`] through [`FirstStrongCounted`], and how many characters it was
/// asked about.
fn run_counted(tree: &BoxNode, width: f64, height: f64) -> (Layout, usize) {
    let metrics = FirstStrongCounted {
        looked: std::cell::Cell::new(0),
    };
    let laid = layout(
        tree,
        &metrics,
        &Options::new(width, height),
        &Limits::DEFAULT,
    )
    .expect("the fixture is under every cap");
    (laid, metrics.looked.get())
}

/// [`METRICS`] with one combining mark, U+0301, that belongs to the
/// typographic character unit before it.
struct MarkAware;

impl crate::metrics::Metrics for MarkAware {
    fn advance(&self, ch: char, font: &crate::metrics::FontRequest<'_>) -> f64 {
        METRICS.advance(ch, font)
    }

    fn vertical(&self, font: &crate::metrics::FontRequest<'_>) -> crate::metrics::Vertical {
        METRICS.vertical(font)
    }

    fn letter_spaced(&self, ch: char) -> bool {
        ch != '\u{301}'
    }
}

/// **`letter-spacing` is added once per typographic character unit**
/// (`css-text-3` §10.2): a letter and the mark after it are spaced once,
/// where the provider says which characters are such marks, and a soft
/// hyphen is spaced not at all.
///
/// `ae\u{301}b\u{AD}` in a ten-point face of ten-point characters, at two
/// points of `letter-spacing`: four characters drawn, forty points, and
/// three units spaced, six — forty-six. A provider that says nothing spaces
/// every character it draws, as every provider did before
/// [`crate::metrics::Metrics::letter_spaced`]: forty-eight. The painter
/// moves its pen by the same answer, so a word drawn as wide as it was
/// measured has no gap after a mark that layout did not leave room for.
#[test]
fn letter_spacing_is_added_once_for_a_letter_and_its_marks() {
    let mut spaced = base();
    spaced.letter_spacing = tinker_pdf_css::property::Spacing::Px(2.0);
    let tree = BoxNode::element(block(), vec![BoxNode::text(spaced, "ae\u{301}b\u{AD}")]);
    fn width<M: crate::metrics::Metrics>(tree: &BoxNode, metrics: &M) -> f64 {
        let laid = layout(tree, metrics, &Options::new(200.0, 200.0), &Limits::DEFAULT)
            .expect("the fixture is under every cap");
        laid.pages[0].runs.iter().map(|run| run.width).sum()
    }
    assert_eq!(width(&tree, &MarkAware), 46.0);
    assert_eq!(width(&tree, &METRICS), 48.0);
}

/// **A bidi paragraph ends at a paragraph separator, not at every forced
/// break** (`css-writing-modes-3` §2.4: UAX #9 is applied to every sequence
/// of inline-level boxes *"uninterrupted by any block boundary or 'bidi type
/// B' forced paragraph break"*; review of lane 8C).
///
/// `א`, a forced break, then `ab`, in a `plaintext` block a hundred points
/// wide. UAX #14 breaks the line at all seven: `BK` (U+000B, U+000C, U+2028,
/// U+2029), `CR`, `LF` and `NL`. Four of them are `Bidi_Class` `B` — LF, CR,
/// NL and U+2029 — and start a paragraph of their own, so `ab` finds `a` and
/// is left to right, at the left. U+2028 LINE SEPARATOR is `WS`, U+000C `WS`
/// and U+000B `S`: the line ends and the paragraph does not, so `ab` is the
/// second line of `א`'s right-to-left paragraph, one paragraph number with
/// it, flush right at eighty. The layout started a paragraph at every forced
/// break, and the second line re-decided its direction after each of the
/// three.
#[test]
fn a_bidi_paragraph_ends_at_a_paragraph_separator_not_at_every_forced_break() {
    for (separator, white_space, one_paragraph) in [
        ('\u{2028}', WhiteSpace::Normal, true),
        ('\u{B}', WhiteSpace::Normal, true),
        ('\u{C}', WhiteSpace::Pre, true),
        ('\n', WhiteSpace::Pre, false),
        ('\r', WhiteSpace::Pre, false),
        ('\u{85}', WhiteSpace::Normal, false),
        ('\u{2029}', WhiteSpace::Normal, false),
    ] {
        let mut style = block();
        style.unicode_bidi = UnicodeBidi::Plaintext;
        style.white_space = white_space;
        let mut inner = base();
        inner.white_space = white_space;
        let body = format!("\u{5D0}{separator}ab");
        let tree = BoxNode::element(style, vec![BoxNode::text(inner, body)]);
        let (laid, _) = run_counted(&tree, 100.0, 400.0);
        let runs = &laid.pages[0].runs;
        assert_eq!(runs.len(), 2, "{separator:?} is not two lines: {runs:?}");
        let (first, second) = (&runs[0], &runs[1]);
        assert_eq!(second.text, "ab", "{separator:?}");
        assert_eq!(first.paragraph_rtl, Some(true), "{separator:?}");
        let expected = if one_paragraph {
            (first.paragraph, Some(true), 80.0)
        } else {
            (first.paragraph + 1, Some(false), 0.0)
        };
        assert_eq!(
            (second.paragraph, second.paragraph_rtl, second.x),
            expected,
            "{separator:?}: the line after it is the wrong paragraph's"
        );
    }
}

/// **A paragraph separator inside an isolate ends the paragraph**, whichever
/// of the four it is: P1 splits the text before any isolate is opened, so
/// P2 does not look past it for the paragraph's first strong character.
///
/// `<span isolate>1␤</span>א` in a `plaintext` block: the first paragraph
/// has nothing strong outside its isolate before its separator, so P3 makes
/// it left to right, and `א` is the next paragraph's. The layout asked an
/// isolate's text for `\n` and U+2029 only, so after a CR or a NEL in one it
/// went on to `א` and set the first paragraph right to left.
#[test]
fn every_paragraph_separator_inside_an_isolate_ends_the_paragraph() {
    for separator in ['\n', '\r', '\u{85}', '\u{2029}'] {
        let mut style = block();
        style.unicode_bidi = UnicodeBidi::Plaintext;
        style.white_space = WhiteSpace::Pre;
        let mut inner = base();
        inner.white_space = WhiteSpace::Pre;
        let mut isolate = inner.clone();
        isolate.unicode_bidi = UnicodeBidi::Isolate;
        let tree = BoxNode::element(
            style,
            vec![
                BoxNode::element(
                    isolate,
                    vec![BoxNode::text(inner.clone(), format!("1{separator}"))],
                ),
                BoxNode::text(inner, "\u{5D0}"),
            ],
        );
        let (laid, _) = run_counted(&tree, 100.0, 400.0);
        let directions: Vec<(&str, Option<bool>)> = laid.pages[0]
            .runs
            .iter()
            .map(|run| (run.text.trim_end_matches(separator), run.paragraph_rtl))
            .collect();
        assert_eq!(
            directions,
            [("1", Some(false)), ("\u{5D0}", Some(true))],
            "{separator:?}"
        );
    }
}

/// **A `plaintext` block of a thousand line separators asks each character
/// its direction once**, not once per paragraph after it (review of lane
/// 8C).
///
/// `1` then U+2028, 2 048 times: 4 096 characters, 2 048 lines, one
/// paragraph with no strong character. Held by count, not by a clock:
/// [`FirstStrongCounted`] counts every character P2 is asked about, and the
/// block is held to twice its length. When every forced break started a
/// paragraph, each line asked from its own start to the block's end, past
/// every separator after it — none of them `B`, so nothing stopped the scan
/// — which is `n^2 / 2`, 4 196 352.
#[test]
fn a_plaintext_block_of_line_separators_asks_each_character_once() {
    const LINES: usize = 2_048;
    let mut style = block();
    style.unicode_bidi = UnicodeBidi::Plaintext;
    let body = "1\u{2028}".repeat(LINES);
    let tree = BoxNode::element(style, vec![text(&body)]);
    let (laid, looked) = run_counted(&tree, 100.0, 1.0e6);
    let lines = laid.pages.iter().map(|page| page.runs.len()).sum::<usize>();
    assert_eq!(lines, LINES);
    let characters = 2 * LINES;
    assert!(
        looked <= 2 * characters,
        "{looked} characters looked at for a block of {characters}"
    );
}

/// **An inline box whose `unicode-bidi` is not `normal` opens a level every
/// run inside it carries, outermost first, and a block's opens none**
/// (`css-writing-modes-3` §2.2).
///
/// The level is kept beside the text rather than written into it as a
/// formatting character, so `a b c` is the page's text and no `RLI` is in
/// it; each embedding names the box that opened it.
#[test]
fn an_inline_boxs_unicode_bidi_is_an_embedding_its_runs_carry() {
    let mut paragraph = block();
    paragraph.unicode_bidi = UnicodeBidi::Isolate;
    let mut isolate = base();
    isolate.unicode_bidi = UnicodeBidi::Isolate;
    isolate.direction = Direction::Rtl;
    let mut embed = base();
    embed.unicode_bidi = UnicodeBidi::Embed;
    let mut inner = BoxNode::element(embed, vec![text("c")]);
    inner.anchor = Some(2);
    let mut outer = BoxNode::element(isolate, vec![text("b "), inner]);
    outer.anchor = Some(1);
    let tree = BoxNode::element(paragraph, vec![text("a "), outer]);
    let laid = run(&tree, 200.0, 400.0);
    type Carried = (EmbeddingKind, bool, Option<u32>);
    let carried: Vec<(&str, Vec<Carried>)> = laid.pages[0]
        .runs
        .iter()
        .map(|run| {
            (
                run.text.as_str(),
                run.embeddings
                    .iter()
                    .map(|e| (e.kind, e.rtl, e.anchor))
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        carried,
        vec![
            ("a ", vec![]),
            ("b ", vec![(EmbeddingKind::Isolate, true, Some(1))]),
            (
                "c",
                vec![
                    (EmbeddingKind::Isolate, true, Some(1)),
                    (EmbeddingKind::Embed, false, Some(2)),
                ]
            ),
        ]
    );
    assert_eq!(laid.text(), "a b c");
}

/// **A run carries no more levels than UAX #9 reads**: X1's `max_depth` is
/// 125, past which an embedding overflows and does nothing, so a book of
/// two hundred nested isolating spans costs each run a stack of 125
/// ([`crate::limits::MAX_EMBEDDING_DEPTH`]).
#[test]
fn a_run_carries_no_deeper_a_stack_than_uax9_reads() {
    let mut isolate = base();
    isolate.unicode_bidi = UnicodeBidi::Isolate;
    let mut node = text("x");
    for _ in 0..200 {
        node = BoxNode::element(isolate.clone(), vec![node]);
    }
    let laid = run(&BoxNode::element(block(), vec![node]), 200.0, 400.0);
    let deepest = laid.pages[0]
        .runs
        .iter()
        .find(|run| run.text == "x")
        .expect("the text is set");
    assert_eq!(deepest.embeddings.len(), 125);
}

/// How many distinct stacks of levels a layout's runs hold, told apart by
/// where their levels are: one stack shared by many runs is counted once.
fn stacks_held(laid: &Layout) -> usize {
    laid.pages
        .iter()
        .flat_map(|page| page.runs.iter())
        .filter(|run| !run.embeddings.is_empty())
        .map(|run| run.embeddings.as_ptr())
        .collect::<std::collections::HashSet<_>>()
        .len()
}

/// **A paragraph's runs share one stack of levels, not a copy each** (review
/// of lane 8C).
///
/// Two hundred one-letter words inside 125 nested isolating spans, at a
/// measure of one letter: two hundred lines, each a run carrying the 125
/// levels. They were a copy each, twelve bytes a level — a kilobyte and a
/// half a line, which the review measured as 855 MB against 259 MB for a
/// 400 KB paragraph without the spans. Held by count, not by a clock: the
/// runs hold one stack between them.
#[test]
fn a_paragraphs_runs_share_one_stack_of_levels() {
    let mut isolate = base();
    isolate.unicode_bidi = UnicodeBidi::Isolate;
    let mut node = text(&"a ".repeat(200));
    for _ in 0..125 {
        node = BoxNode::element(isolate.clone(), vec![node]);
    }
    let laid = run(&BoxNode::element(block(), vec![node]), 10.0, 1.0e6);
    let runs: Vec<&crate::TextRun> = laid.pages.iter().flat_map(|p| p.runs.iter()).collect();
    assert_eq!(runs.len(), 200, "not a line a word");
    assert!(runs.iter().all(|run| run.embeddings.len() == 125));
    assert_eq!(stacks_held(&laid), 1, "the runs copy their levels");
}

/// **A stack is made once for each box that opens a level, and closing one
/// goes back to its parent's.**
///
/// Fifty isolating spans of `a`, a space between each, inside three nested
/// isolates: fifty-one stacks, one for each span's `a` and the one every
/// space shares — not one for every piece, nor one for every time the
/// stack changed, which would make a new one for each space after a span
/// closed.
#[test]
fn a_stack_of_levels_is_made_once_for_each_box_that_opens_one() {
    let mut isolate = base();
    isolate.unicode_bidi = UnicodeBidi::Isolate;
    let mut children = Vec::new();
    for _ in 0..50 {
        children.push(BoxNode::element(isolate.clone(), vec![text("a")]));
        children.push(text(" "));
    }
    let mut node = BoxNode::element(isolate.clone(), children);
    for _ in 0..2 {
        node = BoxNode::element(isolate.clone(), vec![node]);
    }
    let laid = run(&BoxNode::element(block(), vec![node]), 2_000.0, 400.0);
    let spaces = laid.pages[0]
        .runs
        .iter()
        .filter(|run| run.text == " ")
        .count();
    assert!(spaces >= 49, "the spaces were not set: {spaces}");
    assert_eq!(stacks_held(&laid), 51);
}

/// **A formatting context of its own opens no level for its runs**: an
/// inline-block inside an isolating span is one neutral of the line outside
/// (UAX #9 reads it as U+FFFC), and the text inside it is its own paragraph,
/// so its runs carry none of the span's embeddings while the span's own text
/// carries its one.
#[test]
fn a_formatting_context_inside_an_isolate_opens_no_level_for_its_runs() {
    let mut isolate = base();
    isolate.unicode_bidi = UnicodeBidi::Isolate;
    isolate.direction = Direction::Rtl;
    let mut atomic = base();
    atomic.display = Display::InlineBlock;
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            isolate,
            vec![text("a "), BoxNode::element(atomic, vec![text("b")])],
        )],
    );
    let laid = run(&tree, 200.0, 400.0);
    let levels = |body: &str| {
        laid.pages[0]
            .runs
            .iter()
            .find(|run| run.text == body)
            .map(|run| run.embeddings.len())
    };
    assert_eq!(levels("a "), Some(1));
    assert_eq!(levels("b"), Some(0));
}

/// **An outside marker stands on its item's inline-start side**
/// (`css-lists-3` §3.1): the right of a right-to-left item, half an em past
/// its content box, where a left-to-right one's stands half an em before it.
#[test]
fn a_right_to_left_items_marker_stands_on_its_right() {
    let mut item = block();
    item.display = Display::ListItem;
    item.list_style_type = ListStyleType::Decimal;
    item.direction = Direction::Rtl;
    let laid = run(
        &BoxNode::element(block(), vec![BoxNode::element(item, vec![text("first")])]),
        200.0,
        400.0,
    );
    let marker = laid.pages[0]
        .runs
        .iter()
        .find(|run| run.generated)
        .expect("a marker");
    assert_eq!(marker.x, 205.0);
    assert_eq!(marker.paragraph_rtl, Some(true));
}

// ---- css-text-3 section 5.4, hyphens --------------------------------------------

/// **A soft hyphen where no line breaks is invisible and measures nothing**,
/// and stays in the run's text: the text is the book's, and conservation
/// counts every character of it.
#[test]
fn a_soft_hyphen_inside_a_line_measures_nothing() {
    let laid = run(&para("ab\u{AD}cd"), 200.0, 400.0);
    let first = &laid.pages[0].runs[0];
    assert_eq!(first.text, "ab\u{AD}cd");
    assert_eq!(first.width, 40.0, "four characters of ten points");
    assert!(!first.hyphenated);
}

/// **A line that breaks at a soft hyphen ends in a hyphen, and has to have
/// room for it** (`css-text-3` §5.4).
///
/// `aaa bbbb&#173;cc` at ninety points: the soft hyphen is eight characters
/// in, and a break there needs room for a ninth, the hyphen — which ninety
/// points has, so the first line is `aaa bbbb` and the hyphen, ninety wide,
/// flagged for the painter. At eighty-five it does not, and the line breaks at
/// the space instead.
#[test]
fn a_line_broken_at_a_soft_hyphen_has_room_for_its_hyphen() {
    let lines = |width: f64| {
        let laid = run(&para("aaa bbbb\u{AD}cc"), width, 400.0);
        laid.pages[0]
            .runs
            .iter()
            .map(|run| (run.text.clone(), run.width, run.hyphenated))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        lines(90.0),
        vec![
            ("aaa bbbb\u{AD}".to_owned(), 90.0, true),
            ("cc".to_owned(), 20.0, false),
        ]
    );
    assert_eq!(
        lines(85.0),
        vec![
            ("aaa".to_owned(), 30.0, false),
            ("bbbb\u{AD}cc".to_owned(), 60.0, false),
        ]
    );
}

/// **Under `hyphens: none` a soft hyphen is no break** — though UAX #14
/// makes it one — and is still invisible.
#[test]
fn hyphens_none_takes_the_break_away() {
    let mut none = base();
    none.hyphens = Hyphens::None;
    let laid = run(
        &BoxNode::element(block(), vec![BoxNode::text(none, "aaaa\u{AD}bbbb")]),
        60.0,
        400.0,
    );
    assert_eq!(baselines(&laid, 0).len(), 1, "the word was broken");
    assert_eq!(laid.pages[0].runs[0].width, 80.0);
    assert!(laid
        .warnings
        .iter()
        .any(|(w, _)| *w == Warning::LineOverflowed));
}

/// **A break inside a word that lands after a soft hyphen shows no hyphen
/// under `hyphens: none`** (`css-text-3` §5.4: under `none` a soft hyphen is
/// never a hyphen; review of lane 8C).
///
/// `aaaa&#173;bbbbbbbb` at forty-five points under `overflow-wrap: anywhere`:
/// `none` took the soft hyphen's break away, so the word has no opportunity
/// and is broken inside, at the largest prefix that fits — `aaaa` and the
/// soft hyphen, forty points, the soft hyphen measuring nothing. That break
/// is not a break *at* the soft hyphen, and nothing is drawn after it; the
/// line used to be flagged as hyphenated because a soft hyphen preceded its
/// end, whatever its `hyphens` said. The rest is broken the same way.
#[test]
fn an_emergency_break_after_a_soft_hyphen_under_none_shows_no_hyphen() {
    let mut none = base();
    none.hyphens = Hyphens::None;
    none.overflow_wrap = OverflowWrap::Anywhere;
    let laid = run(
        &BoxNode::element(block(), vec![BoxNode::text(none, "aaaa\u{AD}bbbbbbbb")]),
        45.0,
        400.0,
    );
    let lines: Vec<(String, f64, bool)> = laid.pages[0]
        .runs
        .iter()
        .map(|run| (run.text.clone(), run.width, run.hyphenated))
        .collect();
    assert_eq!(
        lines,
        vec![
            ("aaaa\u{AD}".to_owned(), 40.0, false),
            ("bbbb".to_owned(), 40.0, false),
            ("bbbb".to_owned(), 40.0, false),
        ]
    );
}

// ---- css-text-3 section 5.3, hyphens: auto ------------------------------------
//
// The words below are the vendored dictionaries' own published words — British
// English's `uni-ver-sity` and `how-ever`, Dutch's `aan-dachts-trek-ker` — so
// every point a test expects is the dictionary author's, never this crate's
// answer recorded.

/// Text in `language`, set in `hyphens`, at the ten-point base.
fn speaking(language: &str, hyphens: Hyphens) -> ComputedStyle {
    let mut style = base();
    style.language = tinker_pdf_css::cascade::Language::new(language);
    style.hyphens = hyphens;
    style
}

/// One paragraph of `children` at `width`: each run's text, width and
/// whether its line ends in a hyphen.
fn hyphen_lines(children: Vec<BoxNode>, width: f64) -> Vec<(String, f64, bool)> {
    let laid = run(&BoxNode::element(block(), children), width, 400.0);
    laid.pages[0]
        .runs
        .iter()
        .map(|run| (run.text.clone(), run.width, run.hyphenated))
        .collect()
}

fn line(text: &str, width: f64, hyphenated: bool) -> (String, f64, bool) {
    (text.to_owned(), width, hyphenated)
}

/// **`hyphens: auto` breaks a word at the last of its dictionary's points
/// that fits, and its line is measured with the hyphen** (`css-text-3`
/// §5.3).
///
/// `university` is ten ten-point letters and its points are `uni-ver-sity`.
/// At seventy-five points `univer` and its hyphen are seventy, which fits, and
/// the whole word does not; at forty-five only `uni` and its hyphen do, then
/// `ver` and its. A capital is the dictionary's letter folded: Dutch's
/// `Aandachtstrekker` breaks where `aan-dachts-trek-ker` says, after the
/// ninth letter at a hundred and five.
#[cfg(feature = "hyphenation")]
#[test]
fn hyphens_auto_breaks_a_word_at_its_dictionarys_points() {
    let british = || {
        vec![BoxNode::text(
            speaking("en-GB", Hyphens::Auto),
            "university",
        )]
    };
    assert_eq!(
        hyphen_lines(british(), 75.0),
        vec![line("univer", 70.0, true), line("sity", 40.0, false)]
    );
    assert_eq!(
        hyphen_lines(british(), 45.0),
        vec![
            line("uni", 40.0, true),
            line("ver", 40.0, true),
            line("sity", 40.0, false),
        ]
    );
    let dutch = vec![BoxNode::text(
        speaking("nl-BE", Hyphens::Auto),
        "Aandachtstrekker",
    )];
    assert_eq!(
        hyphen_lines(dutch, 105.0),
        vec![line("Aandachts", 100.0, true), line("trekker", 70.0, false)]
    );
}

/// **`hyphens: auto` in a language this build has no table for breaks as
/// `manual` does** (§5.3: *"the UA must therefore only automatically
/// hyphenate text for which the content language is known and for which it
/// has an appropriate hyphenation resource"*): a soft hyphen is still a
/// break that draws a hyphen, and a word without one overflows whole — for
/// a language with no dictionary, for American English, whose patterns are
/// not vendored, and for text with no language at all. In every build.
#[test]
fn hyphens_auto_in_a_language_without_a_table_breaks_as_manual() {
    let manual = |body: &str, width: f64| {
        hyphen_lines(
            vec![BoxNode::text(speaking("en-GB", Hyphens::Manual), body)],
            width,
        )
    };
    for language in ["xx", "en-US", ""] {
        let auto = |body: &str, width: f64| {
            hyphen_lines(
                vec![BoxNode::text(speaking(language, Hyphens::Auto), body)],
                width,
            )
        };
        assert_eq!(
            auto("aaa bbbb\u{AD}cc", 90.0),
            vec![line("aaa bbbb\u{AD}", 90.0, true), line("cc", 20.0, false)],
            "{language:?}"
        );
        assert_eq!(
            auto("aaa bbbb\u{AD}cc", 90.0),
            manual("aaa bbbb\u{AD}cc", 90.0)
        );
        assert_eq!(
            auto("university", 75.0),
            vec![line("university", 100.0, false)],
            "{language:?}: no table, no point"
        );
    }
}

/// **`manual` and `none` take no automatic point**, though the language has
/// a table: `university` overflows its line whole under both.
#[cfg(feature = "hyphenation")]
#[test]
fn manual_and_none_take_no_automatic_point() {
    for hyphens in [Hyphens::Manual, Hyphens::None] {
        assert_eq!(
            hyphen_lines(
                vec![BoxNode::text(speaking("en-GB", hyphens), "university")],
                75.0
            ),
            vec![line("university", 100.0, false)],
            "{hyphens:?}"
        );
    }
}

/// **A word that holds a soft hyphen takes no automatic point** (§5.3:
/// *"automatic hyphenation opportunities elsewhere within a word must be
/// ignored if the word contains a conditional hyphen"*): `uni&#173;versity`
/// at seventy-five breaks at its soft hyphen, `uni` and a hyphen, and not at
/// the dictionary's `univer`, which fits; the next word, which holds none,
/// takes its points.
#[cfg(feature = "hyphenation")]
#[test]
fn a_word_holding_a_soft_hyphen_takes_no_automatic_point() {
    assert_eq!(
        hyphen_lines(
            vec![BoxNode::text(
                speaking("en-GB", Hyphens::Auto),
                "uni\u{AD}versity university"
            )],
            75.0
        ),
        vec![
            line("uni\u{AD}", 40.0, true),
            line("versity", 70.0, false),
            line("univer", 70.0, true),
            line("sity", 40.0, false),
        ]
    );
}

/// **A point is kept only where the character before it is in a piece set
/// in `auto` with the word's table** — a word is found across inline boxes
/// (§5.3), and broken only where its own setting allows: `uni` in British
/// English under `auto` and `versity` under `manual` break after `uni` and
/// not after `univer`.
#[cfg(feature = "hyphenation")]
#[test]
fn a_point_is_kept_only_where_its_piece_is_set_in_auto() {
    assert_eq!(
        hyphen_lines(
            vec![
                BoxNode::text(speaking("en-GB", Hyphens::Auto), "uni"),
                BoxNode::text(speaking("en-GB", Hyphens::Manual), "versity"),
            ],
            75.0
        ),
        vec![line("uni", 40.0, true), line("versity", 70.0, false)]
    );
    // And the whole word in `auto` across the same two boxes breaks as one.
    assert_eq!(
        hyphen_lines(
            vec![
                BoxNode::text(speaking("en-GB", Hyphens::Auto), "uni"),
                BoxNode::text(speaking("en-GB", Hyphens::Auto), "versity"),
            ],
            75.0
        ),
        vec![
            line("uni", 30.0, false),
            line("ver", 40.0, true),
            line("sity", 40.0, false),
        ]
    );
}

/// **Each word is looked up once for its context**, however many lines the
/// paragraph takes and however many opportunities are tried, its letters
/// charged to the break budget once beside the characters; text that does
/// not wrap, or is not in `auto`, is not looked up at all.
#[cfg(feature = "hyphenation")]
#[test]
fn each_word_is_looked_up_once_a_context() {
    use crate::hyphenate::LOOKUPS;
    let body = "university university however";
    let spent = |style: ComputedStyle| {
        let tree = BoxNode::element(block(), vec![BoxNode::text(style, body)]);
        let mut budget = Budget::new(&Limits::DEFAULT);
        LOOKUPS.with(|n| n.set(0));
        layout_with(
            &tree,
            &METRICS,
            &Options::new(45.0, 400.0),
            &Limits::DEFAULT,
            &mut budget,
        )
        .expect("under every cap");
        (LOOKUPS.with(std::cell::Cell::get), budget.breaks())
    };
    let (looked_up, auto) = spent(speaking("en-GB", Hyphens::Auto));
    assert_eq!(looked_up, 3, "three words, each once");
    let (none, manual) = spent(speaking("en-GB", Hyphens::Manual));
    assert_eq!(none, 0);
    assert_eq!(
        auto - manual,
        10 + 10 + 7,
        "each word's letters charged once"
    );
    let mut unwrapped = speaking("en-GB", Hyphens::Auto);
    unwrapped.white_space = WhiteSpace::NoWrap;
    assert_eq!(
        spent(unwrapped).0,
        0,
        "a line that does not wrap asks nothing"
    );
}

/// **A shrink-to-fit box breaks its words at their points** — `university`
/// in an `inline-block` with no width, inside seventy-five points, is
/// `univer` and its hyphen over `sity` — since the content sizes a box is
/// measured at go through the same line filler, its points included.
#[cfg(feature = "hyphenation")]
#[test]
fn hyphenation_reaches_a_shrink_to_fit_box() {
    let mut boxed = block();
    boxed.display = Display::InlineBlock;
    let mut container = block();
    container.width = Size::Length(LengthPercentage::Px(75.0));
    let tree = BoxNode::element(
        container,
        vec![BoxNode::element(
            boxed,
            vec![BoxNode::text(
                speaking("en-GB", Hyphens::Auto),
                "university",
            )],
        )],
    );
    let laid = run(&tree, 400.0, 400.0);
    let lines: Vec<(String, bool)> = laid.pages[0]
        .runs
        .iter()
        .map(|run| (run.text.clone(), run.hyphenated))
        .collect();
    assert_eq!(
        lines,
        vec![("univer".to_owned(), true), ("sity".to_owned(), false)]
    );
}

// ---- CSS 2.2 section 12.5, list markers -------------------------------------

/// The five counting styles, at the boundaries a table would get wrong.
#[test]
fn the_marker_counters_are_computed_rather_than_tabled() {
    assert_eq!(marker_text(ListStyleType::Decimal, 42), "42.");
    assert_eq!(marker_text(ListStyleType::LowerAlpha, 1), "a.");
    // Bijective base 26: after `z` comes `aa`, not `ba`, and there is no digit
    // for zero. A table of twenty-six entries gets this wrong silently on the
    // twenty-seventh item of a list.
    assert_eq!(marker_text(ListStyleType::LowerAlpha, 26), "z.");
    assert_eq!(marker_text(ListStyleType::LowerAlpha, 27), "aa.");
    assert_eq!(marker_text(ListStyleType::UpperAlpha, 52), "AZ.");
    assert_eq!(marker_text(ListStyleType::UpperRoman, 4), "IV.");
    assert_eq!(marker_text(ListStyleType::UpperRoman, 1990), "MCMXC.");
    assert_eq!(marker_text(ListStyleType::LowerRoman, 9), "ix.");
    assert_eq!(marker_text(ListStyleType::None, 3), "");
}

/// A marker is generated content: it reaches the page and is **not** part of
/// the conserved character stream.
#[test]
fn a_marker_is_on_the_page_and_out_of_the_conserved_stream() {
    let mut item = block();
    item.display = Display::ListItem;
    item.list_style_type = ListStyleType::Decimal;
    let tree = BoxNode::element(
        block(),
        vec![
            BoxNode::element(item.clone(), vec![text("first")]),
            BoxNode::element(item, vec![text("second")]),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    let markers: Vec<&str> = laid.pages[0]
        .runs
        .iter()
        .filter(|r| r.generated)
        .map(|r| r.text.as_str())
        .collect();
    assert_eq!(markers, vec!["1.", "2."]);
    assert_eq!(laid.text(), "firstsecond");
    // And it sits outside the content box, which is `list-style-position:
    // outside`'s initial value.
    assert!(laid.pages[0].runs[0].x < 0.0);
}

// ---- CSS 2.2 section 13.3, fragmentation ------------------------------------

/// §13.3.1: `page-break-before: always` starts a new page whether or not the
/// current one is full.
#[test]
fn a_forced_break_starts_a_page_with_room_to_spare() {
    let mut second = block();
    second.page_break_before = PageBreak::Always;
    let tree = BoxNode::element(
        block(),
        vec![para("a"), BoxNode::element(second, vec![text("b")])],
    );
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(laid.pages.len(), 2);
    assert_eq!(page_text(&laid, 0), "a");
    assert_eq!(page_text(&laid, 1), "b");
}

/// `page-break-after: always` is the same fact from the other side, and a
/// build that read only one of the two properties passes a test that only has
/// the other.
#[test]
fn page_break_after_forces_one_too() {
    let mut first = block();
    first.page_break_after = PageBreak::Always;
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(first, vec![text("a")]), para("b")],
    );
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(laid.pages.len(), 2);
    assert_eq!(page_text(&laid, 1), "b");
}

/// Rule A: a break at a margin is refused when any element meeting there says
/// `avoid` — and the test has to show the break moving, because the answer
/// where it does not move is the same as the answer with no rule at all.
#[test]
fn rule_a_moves_the_break_up_a_block() {
    let with = |value: PageBreak| {
        let mut third = block();
        third.page_break_before = value;
        let tree = BoxNode::element(
            block(),
            vec![
                para("a"),
                para("b"),
                BoxNode::element(third, vec![text("c")]),
            ],
        );
        // Two line boxes fit; the third does not.
        let laid = run(&tree, 200.0, 30.0);
        page_text(&laid, 0)
    };
    assert_eq!(with(PageBreak::Auto), "ab");
    assert_eq!(with(PageBreak::Avoid), "a");
}

/// Rule A's other half: a forced break **beats** an `avoid` at the same
/// margin, because §13.3.3 says *"at least one of them has the value always"*
/// rather than *"none of them has the value avoid"*.
#[test]
fn a_forced_break_beats_an_avoid_at_the_same_margin() {
    let mut first = block();
    first.page_break_after = PageBreak::Avoid;
    let mut second = block();
    second.page_break_before = PageBreak::Always;
    let tree = BoxNode::element(
        block(),
        vec![
            BoxNode::element(first, vec![text("a")]),
            BoxNode::element(second, vec![text("b")]),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(laid.pages.len(), 2);
}

/// Rule B: a margin whose elements share a `page-break-inside: avoid`
/// ancestor is not a break position.
#[test]
fn rule_b_refuses_a_margin_inside_an_avoiding_ancestor() {
    let with = |value: PageBreakInside| {
        let mut parent = block();
        parent.page_break_inside = value;
        let tree = BoxNode::element(
            block(),
            vec![
                para("a"),
                BoxNode::element(parent, vec![para("b"), para("c")]),
            ],
        );
        let laid = run(&tree, 200.0, 30.0);
        page_text(&laid, 0)
    };
    assert_eq!(with(PageBreakInside::Auto), "ab");
    assert_eq!(with(PageBreakInside::Avoid), "a");
}

/// Rule B is about a **common** ancestor, and the margin between an ordinary
/// paragraph and the first child of an avoiding box has none.
///
/// A build that recorded "either side is inside something that avoids" would
/// refuse a break at the one margin that is the natural place for one — the
/// margin *before* the figure — and would push the whole figure onto the next
/// page for no reason anybody could see.
#[test]
fn rule_b_is_about_a_common_ancestor_and_not_about_either_side() {
    let mut figure = block();
    figure.page_break_inside = PageBreakInside::Avoid;
    let tree = BoxNode::element(
        block(),
        vec![
            para("a"),
            BoxNode::element(figure, vec![para("b"), para("c")]),
        ],
    );
    // Room for one line. The margin between `a` and the figure is a legal
    // break: `a` is not inside the figure, so there is no common ancestor that
    // avoids anything.
    let laid = run(&tree, 200.0, 12.0);
    assert_eq!(page_text(&laid, 0), "a");
    assert_eq!(page_text(&laid, 1), "b");
}

/// Rule C is two constraints and they interact: the same three-line paragraph
/// breaks in three different places for three pairs of values.
#[test]
fn orphans_and_widows_are_two_constraints_over_one_paragraph() {
    let with = |orphans: u16, widows: u16| {
        let mut style = block();
        style.orphans = orphans;
        style.widows = widows;
        let mut inner = base();
        inner.orphans = orphans;
        inner.widows = widows;
        // Ten characters a line, three lines.
        let tree = BoxNode::element(
            block(),
            vec![BoxNode::element(
                style,
                vec![BoxNode::text(inner, "aaaa bbbb cccc dddd eeee")],
            )],
        );
        // Two line boxes fit on a page.
        let laid = run(&tree, 100.0, 30.0);
        (
            laid.pages.iter().map(|p| p.runs.len()).collect::<Vec<_>>(),
            laid.warnings
                .iter()
                .any(|(w, _)| *w == Warning::BreakForcedPastTheRules),
        )
    };
    // One line left behind is enough and one carried forward is enough, so the
    // page takes both lines it has room for.
    assert_eq!(with(1, 1), (vec![2, 1], false));
    // Two carried forward: the break moves **up**, leaving one line behind.
    assert_eq!(with(1, 2), (vec![1, 2], false));
    // Two behind and two forward cannot both hold in a paragraph of three, so
    // §13.3.3's escape has to drop rule C — and says so.
    assert_eq!(with(2, 2), (vec![2, 1], true));
}

/// Rule D: `page-break-inside: avoid` refuses a break between the line boxes
/// of a block, and the break moves to the margin above it.
#[test]
fn rule_d_refuses_a_break_between_the_lines_of_an_avoiding_block() {
    let with = |value: PageBreakInside| {
        let mut style = block();
        style.page_break_inside = value;
        // One line either side is enough, so rule C is out of the way and rule
        // D is the only thing this fixture is about.
        style.orphans = 1;
        style.widows = 1;
        let mut inner = base();
        inner.orphans = 1;
        inner.widows = 1;
        let tree = BoxNode::element(
            block(),
            vec![
                para("a"),
                BoxNode::element(style, vec![BoxNode::text(inner, "bbbb cccc dddd")]),
            ],
        );
        // Five characters a line, so the paragraph is three lines; room for
        // three line boxes on a page.
        let laid = run(&tree, 50.0, 40.0);
        page_text(&laid, 0)
    };
    // Without it the page fills: `a`, then two of the paragraph's three lines.
    assert_eq!(with(PageBreakInside::Auto), "abbbbcccc");
    // With it, the only permitted position is the margin above the paragraph.
    assert_eq!(with(PageBreakInside::Avoid), "a");
}

/// §13.3.3's rules are dropped **one pair at a time**, and the middle tier is
/// where the break actually lands.
///
/// A survivor of the first pass, and the reason is worth keeping: with rules B
/// and D still standing, `choose` finds nothing and falls through to its last
/// resort, which cuts at the overflowing item. That is *also* where the third
/// tier would cut in most fixtures, so a build with only the first tier answers
/// identically. It answers differently exactly when the highest permitted
/// position is **below** the overflow — here, because `widows: 2` forbids
/// breaking before the last line — and then the middle tier keeps two lines on
/// the page where the last resort keeps three.
#[test]
fn the_rules_are_dropped_one_pair_at_a_time() {
    let mut style = block();
    style.page_break_inside = PageBreakInside::Avoid;
    style.orphans = 1;
    style.widows = 2;
    let mut inner = base();
    inner.orphans = 1;
    inner.widows = 2;
    // Five characters a line, four lines; room for three line boxes.
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            style,
            vec![BoxNode::text(inner, "aaaa bbbb cccc dddd")],
        )],
    );
    let laid = run(&tree, 50.0, 40.0);
    assert_eq!(page_text(&laid, 0), "aaaabbbb");
    // Rule D was dropped and rule C was not, so this is the middle tier and not
    // the last resort — which is the difference the warning records.
    assert!(!laid
        .warnings
        .iter()
        .any(|(w, _)| *w == Warning::BreakForcedPastTheRules));
}

/// A box of `content` with a ground, and `top` and `bottom` points of padding.
fn padded(top: f64, bottom: f64, content: Vec<BoxNode>) -> BoxNode {
    let mut style = tinted(block());
    style.padding.top = LengthPercentage::Px(top);
    style.padding.bottom = LengthPercentage::Px(bottom);
    BoxNode::element(style, content)
}

/// [`para`] with something else said of it.
fn para_with(body: &str, state: impl Fn(&mut ComputedStyle)) -> BoxNode {
    let mut node = para(body);
    state(&mut node.style);
    node
}

/// What is read on each page of `children`, a page being `height` high, and where the
/// tops of the grounds on it are and how high those are.
fn grounds(children: Vec<BoxNode>, height: f64) -> Vec<(String, Vec<(f64, f64)>)> {
    let laid = run(&BoxNode::element(block(), children), 200.0, height);
    assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
    let of = |page: &crate::Page| {
        let boxes = page.boxes.iter().filter(|part| part.background.a > 0);
        boxes.map(|part| (part.y, part.height)).collect::<Vec<_>>()
    };
    let pages = laid.pages.iter().enumerate();
    pages
        .map(|(at, page)| (page_text(&laid, at), of(page)))
        .collect()
}

/// §13.3.3 has a page end between two boxes and between two lines, and not between a
/// box's edge and the first or the last child in it, where the edge would be left by
/// itself: the box goes to the next page with its first line, and its last lines go
/// there with its lower edge.
#[test]
fn a_page_does_not_end_between_a_boxs_edge_and_what_is_in_it() {
    let page = |text: &str, boxes: &[(f64, f64)]| (text.to_string(), boxes.to_vec());
    let after = |box_: BoxNode| vec![para("a"), para("b"), box_, para("d")];
    let whole = [page("ab", &[]), page("cd", &[(0.0, 22.0)])];
    assert_eq!(
        grounds(after(padded(10.0, 0.0, vec![para("c")])), 40.0),
        whole
    );
    assert_eq!(
        grounds(after(padded(0.0, 10.0, vec![para("c")])), 40.0),
        whole
    );
    // Nor between two edges, whatever is at the margin in them.
    let nested = |top: f64, bottom: f64| {
        let inner = padded(top, bottom, vec![para("c")]);
        padded(top, bottom, vec![inner])
    };
    let twice = [page("ab", &[]), page("cd", &[(0.0, 22.0), (0.0, 17.0)])];
    assert_eq!(grounds(after(nested(0.0, 5.0)), 45.0), twice);
    let twice = [page("ab", &[]), page("cd", &[(0.0, 22.0), (5.0, 17.0)])];
    assert_eq!(grounds(after(nested(5.0, 0.0)), 45.0), twice);

    // It ends between the children, as it did.
    let three = || {
        let children = vec![para("b"), para("c"), para("d")];
        vec![para("a"), padded(10.0, 10.0, children)]
    };
    let cut = |first: &str, high: f64, second: &str, rest: f64| {
        [page(first, &[(12.0, high)]), page(second, &[(0.0, rest)])]
    };
    assert_eq!(grounds(three(), 40.0), cut("ab", 22.0, "cd", 34.0));
    assert_eq!(grounds(three(), 46.0), cut("abc", 34.0, "d", 22.0));
    // The last fits, and the edge under it does not.
    assert_eq!(grounds(three(), 60.0), cut("abc", 34.0, "d", 22.0));
    // Which is no page of its own at the end of a document either.
    let last = vec![para("a"), padded(0.0, 10.0, vec![para("b"), para("c")])];
    assert_eq!(grounds(last, 40.0), cut("ab", 12.0, "c", 22.0));
}

/// A break value of a first child is its container's, and one of a last child
/// (`css-break-3` §3.1.1): the page ends over the box and under it, and not in it.
#[test]
fn a_break_at_a_boxs_first_or_last_child_is_one_at_the_box() {
    let page = |text: &str, boxes: &[(f64, f64)]| (text.to_string(), boxes.to_vec());
    let before = |text: &str| para_with(text, |style| style.page_break_before = PageBreak::Always);
    let ends = |text: &str| para_with(text, |style| style.page_break_after = PageBreak::Always);

    // Over the outer of two, and once where the box asks for it as well.
    let mut asks = padded(5.0, 0.0, vec![padded(5.0, 0.0, vec![before("b")])]);
    let over = [page("a", &[]), page("bc", &[(0.0, 22.0), (5.0, 17.0)])];
    let around = |box_: &BoxNode| vec![para("a"), box_.clone(), para("c")];
    assert_eq!(grounds(around(&asks), 400.0), over);
    asks.style.page_break_before = PageBreak::Always;
    assert_eq!(grounds(around(&asks), 400.0), over);
    // A document that begins with it has no empty page before it.
    let alone = [page("b", &[(0.0, 22.0), (5.0, 17.0)])];
    assert_eq!(grounds(vec![asks], 400.0), alone);

    // Under the outer of two, and under a gap that a height leaves.
    let last = padded(0.0, 5.0, vec![padded(0.0, 5.0, vec![ends("b")])]);
    let under = [page("ab", &[(12.0, 22.0), (12.0, 17.0)]), page("c", &[])];
    assert_eq!(grounds(around(&last), 400.0), under);
    let mut high = padded(0.0, 0.0, vec![ends("b")]);
    high.style.height = Size::Length(LengthPercentage::Px(30.0));
    let under = [page("ab", &[(12.0, 30.0)]), page("c", &[])];
    assert_eq!(grounds(around(&high), 400.0), under);

    // A break that is avoided there is avoided at the box: a heading in a box of its
    // own stays with the text under it.
    let mut heading = para("b");
    heading.style.page_break_after = PageBreak::Avoid;
    let headed = vec![para("a"), padded(0.0, 4.0, vec![heading]), para("c")];
    let kept = [page("a", &[]), page("bc", &[(0.0, 16.0)])];
    assert_eq!(grounds(headed, 38.0), kept);
    let mut note = para("c");
    note.style.page_break_before = PageBreak::Avoid;
    let noted = vec![para("a"), para("b"), padded(4.0, 0.0, vec![note])];
    let kept = [page("a", &[]), page("bc", &[(12.0, 16.0)])];
    assert_eq!(grounds(noted, 38.0), kept);

    // A caption is the first thing in the box round it and its table.
    let mut table = table_of(vec![caption_of(base(), "b"), row_of(vec![cell_of("c")])]);
    if let Content::Children(children) = &mut table.content {
        children[0].style.page_break_before = PageBreak::Always;
    }
    table.style = tinted(table.style);
    table.style.padding.top = LengthPercentage::Px(5.0);
    let over = [page("a", &[]), page("bc", &[(12.0, 17.0)])];
    assert_eq!(grounds(vec![para("a"), table], 400.0), over);
}

/// Between two children of a box there is a place for a page to end though the first is
/// empty and takes no room, and what is said of a break at the second is said there.
#[test]
fn a_break_after_an_empty_first_child_is_in_the_box() {
    let page = |text: &str, boxes: &[(f64, f64)]| (text.to_string(), boxes.to_vec());
    let empty = || BoxNode::element(block(), Vec::new());
    let forced = || para_with("b", |style| style.page_break_before = PageBreak::Always);
    let box_ = padded(10.0, 0.0, vec![empty(), forced()]);
    let cut = [page("a", &[(12.0, 10.0)]), page("b", &[(0.0, 12.0)])];
    assert_eq!(grounds(vec![para("a"), box_], 400.0), cut);
    // Over the edge of the second, where it has one.
    let second = padded(5.0, 0.0, vec![forced()]);
    let box_ = padded(10.0, 0.0, vec![empty(), second]);
    let cut = [
        page("a", &[(12.0, 10.0)]),
        page("b", &[(0.0, 17.0), (0.0, 17.0)]),
    ];
    assert_eq!(grounds(vec![para("a"), box_], 400.0), cut);
}

/// The margin under the last child of a box that keeps it inside needs no room on a
/// page: the page ends under the box, and the margin is not on it.
#[test]
fn a_margin_kept_in_a_box_moves_nothing_to_the_next_page() {
    let page = |text: &str, boxes: &[(f64, f64)]| (text.to_string(), boxes.to_vec());
    let last = para_with("b", |style| style.margin.bottom = px(10.0));
    let mut kept = padded(0.0, 0.0, vec![last]);
    kept.style.overflow_x = Overflow::Hidden;
    kept.style.overflow_y = Overflow::Hidden;
    let children = |more: &[&str]| {
        let more = more.iter().map(|text| para(text));
        [para("a"), kept.clone()].into_iter().chain(more).collect()
    };
    let first = page("ab", &[(12.0, 12.0)]);
    assert_eq!(grounds(children(&[]), 28.0), std::slice::from_ref(&first));
    let second = page("cd", &[]);
    assert_eq!(grounds(children(&["c", "d"]), 28.0), [first, second]);
    // Where there is room it is in the box.
    let all = page("abcd", &[(12.0, 22.0)]);
    assert_eq!(grounds(children(&["c", "d"]), 400.0), [all]);
}

/// A page break happens **in** the margin, so the margin does not reappear at
/// the top of the next page.
///
/// A survivor of the first pass, and it survived for a flat reason: every
/// fragmentation fixture in this file had zero-height margins, so a build that
/// carried the margin over to the next page put nothing there. CSS 2.2's own
/// model is that the break is *in* the vertical margin between two boxes, and a
/// twenty-point margin at the top of a chapter page is visible in any book.
#[test]
fn a_margin_a_page_breaks_in_does_not_reappear_at_the_top_of_the_next() {
    let mut first = block();
    first.margin.bottom = px(20.0);
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(first, vec![text("a")]), para("b")],
    );
    // Room for exactly one line box, so the break is taken in the margin.
    let laid = run(&tree, 200.0, 12.0);
    assert_eq!(laid.pages.len(), 2);
    assert_eq!(page_text(&laid, 1), "b");
    assert_eq!(baselines(&laid, 1), vec![9.0]);
}

/// A line box taller than a whole page is still emitted, and says so.
///
/// Dropping it would lose a line of the book, which is the one outcome
/// fragmentation must never have.
#[test]
fn a_line_taller_than_the_page_is_kept_and_reported() {
    let mut style = block();
    style.line_height = LineHeight::Px(100.0);
    let laid = run(&BoxNode::element(style, vec![text("a")]), 200.0, 20.0);
    assert_eq!(laid.text(), "a");
    assert!(laid
        .warnings
        .iter()
        .any(|(w, _)| *w == Warning::BreakForcedPastTheRules));
}

// ---- text conservation ------------------------------------------------------

/// Every character in, every character out, in order, across many pages.
///
/// Milestone 4 built this harness against thirteen grey placeholders so that
/// this milestone would inherit it. This is the first build that could violate
/// it.
#[test]
fn text_is_conserved_across_every_page_break() {
    let source: String = (0..40)
        .map(|n| format!("Chapter {n} begins here and runs on for a while. "))
        .collect();
    let tree = BoxNode::element(block(), vec![para(&source), para(&source)]);
    let laid = run(&tree, 120.0, 60.0);
    assert!(laid.pages.len() > 8, "{} pages", laid.pages.len());
    let expected = conservable(&tree.source_text());
    assert_eq!(conservable(&laid.text()), expected);
}

/// `display: none` removes exactly its own subtree's text and nothing else,
/// which is the pair of failures conservation is for: honouring it where it
/// should not be is missing text, and not honouring it is extra text.
#[test]
fn display_none_removes_exactly_its_own_text() {
    let mut gone = block();
    gone.display = Display::None;
    let tree = BoxNode::element(
        block(),
        vec![
            para("keep"),
            BoxNode::element(gone, vec![text("drop"), para("drop")]),
            para("keep"),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(laid.text(), "keepkeep");
}

// ---- CSS 2.2 9.5, floats ----------------------------------------------------

/// A line box is twelve points tall at ten-point text and its baseline is nine
/// of them down: `line-height: normal` is 1.2, the face is 0.8 above the
/// baseline and 0.2 below, and the half-leading is one point either side.
const BASELINE: f64 = 9.0;

fn floated(side: Float, width: f64) -> ComputedStyle {
    let mut style = block();
    style.float = side;
    style.width = Size::Length(LengthPercentage::Px(width));
    style
}

/// A floated box of a stated width, holding one run of text.
fn float_box(side: Float, width: f64, body: &str) -> BoxNode {
    BoxNode::element(floated(side, width), vec![text(body)])
}

/// Where the run reading `body` ended up: its left edge, and the **top** of
/// the line box it is on rather than its baseline.
fn placed(laid: &Layout, body: &str) -> (f64, f64) {
    for page in &laid.pages {
        for run in &page.runs {
            if run.text == body {
                return (run.x, run.y - BASELINE);
            }
        }
    }
    panic!("no run reads {body:?}");
}

/// **Every float fixture asserts this**, because a lost float is a lost
/// paragraph and every other assertion in this file is about a position.
fn conserved(tree: &BoxNode, laid: &Layout) {
    assert_eq!(
        conservable(&laid.text()),
        conservable(&tree.source_text()),
        "text conservation"
    );
}

/// §9.5.1 rule 1: a float's outer edge does not leave its containing block —
/// the **left** edge of a left float and the **right** edge of a right one.
///
/// The containing block is inset from the page on both sides, so a build that
/// clamped to the page rather than to the block fails here and nowhere else:
/// every other fixture in this section is laid out in a containing block that
/// starts at the page's own left edge.
#[test]
fn rule_1_a_float_does_not_leave_its_containing_block() {
    let mut cb = block();
    cb.margin.left = px(50.0);
    cb.margin.right = px(40.0);
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            cb,
            vec![
                float_box(Float::Left, 20.0, "L"),
                float_box(Float::Right, 30.0, "R"),
            ],
        )],
    );
    let laid = run(&tree, 300.0, 400.0);
    assert_eq!(placed(&laid, "L"), (50.0, 0.0));
    // 300 less the 40-point right margin, less the float's own 30.
    assert_eq!(placed(&laid, "R"), (230.0, 0.0));
    conserved(&tree, &laid);
}

/// Rule 2: a left float is to the right of every earlier left float it is
/// beside, or below it.
#[test]
fn rule_2_a_float_does_not_overlap_an_earlier_float_on_its_own_side() {
    let tree = BoxNode::element(
        block(),
        vec![
            float_box(Float::Left, 40.0, "A"),
            float_box(Float::Left, 40.0, "B"),
        ],
    );
    let laid = run(&tree, 300.0, 400.0);
    assert_eq!(placed(&laid, "A"), (0.0, 0.0));
    assert_eq!(placed(&laid, "B"), (40.0, 0.0));
    conserved(&tree, &laid);

    // **And mirrored, which is a different line of code.** Every fixture in
    // this section was built out of left floats until the injection campaign
    // pointed out that the right-hand half of this rule is not exercised by any
    // of them: a rule with two mirrored halves needs both asserted or half of
    // it is untested.
    let mirrored = BoxNode::element(
        block(),
        vec![
            float_box(Float::Right, 40.0, "C"),
            float_box(Float::Right, 40.0, "D"),
        ],
    );
    let laid = run(&mirrored, 300.0, 400.0);
    assert_eq!(placed(&laid, "C"), (260.0, 0.0));
    assert_eq!(placed(&laid, "D"), (220.0, 0.0));
    conserved(&mirrored, &laid);
}

/// Rule 3: a left float's right edge does not cross an earlier **right**
/// float's left edge, and where it would the left float goes below it.
///
/// Not rule 7: nothing here is stacked on its own side, and the containing
/// block is wide enough for either float alone.
#[test]
fn rule_3_a_float_does_not_cross_an_earlier_float_on_the_other_side() {
    let tree = BoxNode::element(
        block(),
        vec![
            float_box(Float::Right, 200.0, "R"),
            float_box(Float::Left, 150.0, "L"),
        ],
    );
    let laid = run(&tree, 300.0, 400.0);
    assert_eq!(placed(&laid, "R"), (100.0, 0.0));
    assert_eq!(placed(&laid, "L"), (0.0, 12.0));
    conserved(&tree, &laid);

    // And mirrored: a right float that cannot get past an earlier left one.
    let mirrored = BoxNode::element(
        block(),
        vec![
            float_box(Float::Left, 200.0, "M"),
            float_box(Float::Right, 150.0, "N"),
        ],
    );
    let laid = run(&mirrored, 300.0, 400.0);
    assert_eq!(placed(&laid, "M"), (0.0, 0.0));
    assert_eq!(placed(&laid, "N"), (150.0, 12.0));
    conserved(&mirrored, &laid);
}

/// Rule 4: a float's outer top is not above the top of its containing block.
///
/// **Every fixture for rules 4, 5 and 6 is built out of negative margins**, and
/// this is the one that says why: with positive margins the static position is
/// already below all three ceilings and none of the three does anything, so a
/// build with all three deleted passes. Here the paragraph's own top margin
/// pulls it thirty points above the containing block's content edge and its
/// bottom margin pulls the float thirty further, so the float's static position
/// is above the block it is in — and rules 5 and 6, which are about that
/// paragraph, are ten points *higher* than rule 4 and cannot be what stopped
/// it.
#[test]
fn rule_4_a_float_does_not_rise_above_its_containing_block() {
    let mut cb = block();
    cb.padding.top = LengthPercentage::Px(50.0);
    let mut early = block();
    early.margin.top = px(-40.0);
    early.margin.bottom = px(-30.0);
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            cb,
            vec![
                BoxNode::element(early, vec![text("aaa")]),
                float_box(Float::Left, 20.0, "F"),
            ],
        )],
    );
    let laid = run(&tree, 300.0, 400.0);
    // The paragraph's border box is at 10 and its line with it; the containing
    // block's content edge is at 50, and that is where the float stops.
    assert_eq!(placed(&laid, "aaa"), (0.0, 10.0));
    assert_eq!(placed(&laid, "F"), (0.0, 50.0));
    conserved(&tree, &laid);
}

/// Rule 5: nor above the border-box top of any box an earlier element made.
///
/// The earlier box here is an empty spacer with a top margin, so its own top
/// (42) is below every line box in the document (0) — which is what makes this
/// rule 5's fixture and not rule 6's, and the containing block's top is 0,
/// which is what stops rule 4 from covering for it.
#[test]
fn rule_5_a_float_does_not_rise_above_an_earlier_box() {
    let mut spacer = block();
    spacer.margin.top = px(30.0);
    spacer.margin.bottom = px(-1000.0);
    spacer.height = Size::Length(LengthPercentage::Px(10.0));
    let tree = BoxNode::element(
        block(),
        vec![
            para("aaa"),
            BoxNode::element(spacer, Vec::new()),
            float_box(Float::Left, 20.0, "F"),
        ],
    );
    let laid = run(&tree, 300.0, 400.0);
    assert_eq!(placed(&laid, "aaa"), (0.0, 0.0));
    assert_eq!(placed(&laid, "F"), (0.0, 42.0));
    conserved(&tree, &laid);
}

/// Rule 6: nor above the top of any line box holding earlier content.
///
/// The earlier paragraph's border box is at 0 and its **line** is at 40,
/// because of a padding rather than a margin — so rule 5's ceiling is 0 here
/// and only rule 6 can be what held the float at 40.
#[test]
fn rule_6_a_float_does_not_rise_above_an_earlier_line_box() {
    let mut early = block();
    early.padding.top = LengthPercentage::Px(40.0);
    early.margin.bottom = px(-1000.0);
    let tree = BoxNode::element(
        block(),
        vec![
            BoxNode::element(early, vec![text("aaa")]),
            float_box(Float::Left, 20.0, "F"),
        ],
    );
    let laid = run(&tree, 300.0, 400.0);
    assert_eq!(placed(&laid, "aaa"), (0.0, 40.0));
    assert_eq!(placed(&laid, "F"), (0.0, 40.0));
    conserved(&tree, &laid);
}

/// Rule 7: two floats that do not fit side by side, and one that is wider than
/// everything and does not move.
///
/// **The second half is the point.** Rule 7 is written *"a left-floating box
/// that has another left-floating box to its left"*, and a build that reads it
/// as *"a float that does not fit its containing block goes below"* passes the
/// first assertion and fails the second: a lone float wider than its container
/// overflows it, exactly where it was written, and going down a line would not
/// help it fit.
#[test]
fn rule_7_two_floats_that_do_not_fit_side_by_side_stack() {
    let tree = BoxNode::element(
        block(),
        vec![
            float_box(Float::Left, 200.0, "A"),
            float_box(Float::Left, 150.0, "B"),
        ],
    );
    let laid = run(&tree, 300.0, 400.0);
    assert_eq!(placed(&laid, "A"), (0.0, 0.0));
    assert_eq!(placed(&laid, "B"), (0.0, 12.0));
    conserved(&tree, &laid);

    let alone = BoxNode::element(block(), vec![float_box(Float::Left, 400.0, "W")]);
    let laid = run(&alone, 300.0, 400.0);
    assert_eq!(placed(&laid, "W"), (0.0, 0.0));
    conserved(&alone, &laid);

    // The same float, with something on the *other* side of it, which is what
    // separates rule 7 from the clamp it looks like. Rule 3 sends `W` below
    // `E`; a build that clamped every float to its containing block's far edge
    // rejects `W` at every height there is and puts it back at the top,
    // straight through `E`. The two answers are the same in every arrangement
    // without an opposite-side float in it, which is why this assertion is
    // here and why the injection campaign is what found that out.
    let opposed = BoxNode::element(
        block(),
        vec![
            float_box(Float::Right, 100.0, "E"),
            float_box(Float::Left, 400.0, "F"),
        ],
    );
    let laid = run(&opposed, 300.0, 400.0);
    assert_eq!(placed(&laid, "E"), (200.0, 0.0));
    assert_eq!(placed(&laid, "F"), (0.0, 12.0));
    conserved(&opposed, &laid);

    // And mirrored, where the clamp is against the containing block's **left**
    // edge: without it the second right float is placed at -50, which is off
    // the page and outside any block on it.
    let mirrored = BoxNode::element(
        block(),
        vec![
            float_box(Float::Right, 200.0, "C"),
            float_box(Float::Right, 150.0, "D"),
        ],
    );
    let laid = run(&mirrored, 300.0, 400.0);
    assert_eq!(placed(&laid, "C"), (100.0, 0.0));
    assert_eq!(placed(&laid, "D"), (150.0, 12.0));
    conserved(&mirrored, &laid);
}

/// Rule 8: as high as possible — which means going back **up** for the third
/// float, not carrying on down the page.
///
/// `B` did not fit beside `A` and went below it. `C` fits beside `B`, and a
/// build that placed each float under the last one puts it at 24 instead: every
/// other rule here is satisfied by that answer.
#[test]
fn rule_8_a_float_is_placed_as_high_as_it_fits() {
    let tree = BoxNode::element(
        block(),
        vec![
            float_box(Float::Left, 200.0, "A"),
            float_box(Float::Left, 150.0, "B"),
            float_box(Float::Left, 50.0, "C"),
        ],
    );
    let laid = run(&tree, 300.0, 400.0);
    assert_eq!(placed(&laid, "A"), (0.0, 0.0));
    assert_eq!(placed(&laid, "B"), (0.0, 12.0));
    assert_eq!(placed(&laid, "C"), (150.0, 12.0));
    conserved(&tree, &laid);
}

/// Rule 9: and then as far to the left, or to the right, as possible.
///
/// Both ends in one fixture, because the rule has two halves and a build that
/// implemented one of them would put every float at the same edge.
#[test]
fn rule_9_a_float_goes_to_the_far_end_of_the_room_it_has() {
    let tree = BoxNode::element(
        block(),
        vec![
            float_box(Float::Left, 50.0, "L"),
            float_box(Float::Right, 50.0, "R"),
        ],
    );
    let laid = run(&tree, 300.0, 400.0);
    assert_eq!(placed(&laid, "L"), (0.0, 0.0));
    assert_eq!(placed(&laid, "R"), (250.0, 0.0));
    conserved(&tree, &laid);
}

/// §9.5.2: `clear` moves a box below the floats on the sides it names, and
/// **only** those sides.
#[test]
fn clearance_moves_a_box_below_the_floats_it_names() {
    let cleared = |value: Clear| {
        let mut style = block();
        style.clear = value;
        let tree = BoxNode::element(
            block(),
            vec![
                float_box(Float::Left, 100.0, "F"),
                BoxNode::element(style, vec![text("x")]),
            ],
        );
        let laid = run(&tree, 300.0, 400.0);
        conserved(&tree, &laid);
        placed(&laid, "x")
    };
    assert_eq!(cleared(Clear::Left), (0.0, 12.0));
    assert_eq!(cleared(Clear::Both), (0.0, 12.0));
    // A left float is not a right one. Both of these leave the paragraph
    // beside the float, shortened — which is the answer `clear: right` is
    // supposed to give and the answer a build that treated every value as
    // `both` never gives.
    assert_eq!(cleared(Clear::Right), (100.0, 0.0));
    assert_eq!(cleared(Clear::None), (100.0, 0.0));
}

/// Clearance is the distance a box **still needs**, not the float's bottom.
///
/// The paragraph's own thirty-point top margin already takes it past the
/// twelve-point float, so its clearance is zero and it sits at 30. A build that
/// moved the box to the float's bottom and then applied the margin puts it at
/// 42, and every fixture whose cleared box has no margin agrees with both.
#[test]
fn clearance_is_what_is_still_needed_and_not_the_floats_bottom() {
    let mut style = block();
    style.clear = Clear::Left;
    style.margin.top = px(30.0);
    let tree = BoxNode::element(
        block(),
        vec![
            float_box(Float::Left, 100.0, "F"),
            BoxNode::element(style, vec![text("x")]),
        ],
    );
    let laid = run(&tree, 300.0, 400.0);
    assert_eq!(placed(&laid, "x"), (0.0, 30.0));
    conserved(&tree, &laid);
}

/// Clearance also **stops the margins either side of it collapsing** (§8.3.1),
/// which is a second job and not a consequence of the first.
///
/// The paragraph above has a 20-point bottom margin, the cleared one a
/// 10-point top margin, and the float ends at 48. Introduce clearance without
/// separating the two margins and they collapse to 20, the six points of
/// clearance are added to that instead of to their sum, and the cleared
/// paragraph lands at 38 — **above the float it was supposed to clear**. Every
/// other fixture here has a float for a predecessor, and a float contributes no
/// adjoining margin at all, so all of them agree with the broken build.
#[test]
fn clearance_does_not_let_the_margins_it_sits_between_collapse() {
    let mut early = block();
    early.margin.bottom = px(20.0);
    let mut cleared = block();
    cleared.clear = Clear::Left;
    cleared.margin.top = px(10.0);
    let tree = BoxNode::element(
        block(),
        vec![
            float_box(Float::Left, 40.0, "aa bb cc dd"),
            BoxNode::element(early, vec![text("a")]),
            BoxNode::element(cleared, vec![text("x")]),
        ],
    );
    let laid = run(&tree, 300.0, 400.0);
    assert_eq!(placed(&laid, "a"), (40.0, 0.0));
    assert_eq!(placed(&laid, "x"), (0.0, 48.0));
    conserved(&tree, &laid);
}

/// Which page the run reading `body` is on, and the top of the line box it is
/// on.
fn page_and_top(laid: &Layout, body: &str) -> (usize, f64) {
    for (page, laid) in laid.pages.iter().enumerate() {
        if let Some(run) = laid.runs.iter().find(|run| run.text == body) {
            return (page, run.y - BASELINE);
        }
    }
    panic!("no run reads {body:?}");
}

/// `lead` lines, a float and `over` beside it, each word of either on a line of
/// its own, and under the float a cleared box reading `x`.
fn over_clearance(
    lead: usize,
    float: &str,
    (over, after): (&str, PageBreak),
    before: PageBreak,
) -> BoxNode {
    let mut upper = block();
    upper.margin.left = px(20.0);
    upper.width = Size::Length(LengthPercentage::Px(20.0));
    upper.page_break_after = after;
    let mut cleared = block();
    cleared.clear = Clear::Left;
    cleared.page_break_before = before;
    let mut children: Vec<BoxNode> = (0..lead).map(|_| para("a")).collect();
    children.push(float_box(Float::Left, 20.0, float));
    children.push(BoxNode::element(upper, vec![text(over)]));
    children.push(BoxNode::element(cleared, vec![text("x")]));
    BoxNode::element(block(), children)
}

/// **The margins over and under clearance are one place to break** (§13.3.3):
/// a box that is not to be parted from the one after it is not parted from it
/// there either, whichever of the two says so.
#[test]
fn clearance_does_not_part_what_a_page_break_would_not() {
    // Three lines and then a float of two, beside a heading: what is under it is
    // the first thing that this page has no room for.
    let heading = |after| {
        let laid = run(
            &over_clearance(3, "F G", ("h", after), PageBreak::Auto),
            300.0,
            60.0,
        );
        (page_and_top(&laid, "h").0, page_and_top(&laid, "x"))
    };
    assert_eq!(heading(PageBreak::Auto), (0, (1, 0.0)));
    assert_eq!(heading(PageBreak::Avoid), (1, (1, 24.0)), "a heading alone");

    // A float that goes past the page's end, so that the page would end over the
    // clearance.
    let upper = |before| {
        let laid = run(
            &over_clearance(3, "F G H I J", ("h i j", PageBreak::Auto), before),
            300.0,
            84.0,
        );
        (page_and_top(&laid, "h").0, page_and_top(&laid, "x"))
    };
    assert_eq!(upper(PageBreak::Auto), (0, (1, 24.0)));
    assert_eq!(upper(PageBreak::Avoid), (1, (1, 60.0)));
}

/// **What two boxes with clearance between them force, they force once**
/// (§13.3.3), and the page after begins with the box that had the clearance: it is
/// past the floats of the page before without any (§9.5.2).
#[test]
fn a_page_break_is_forced_once_at_clearance() {
    use PageBreak::{Always, Auto};
    for (after, before) in [(Always, Auto), (Auto, Always), (Always, Always)] {
        let tree = over_clearance(1, "F G", ("h", after), before);
        let laid = run(&tree, 300.0, 400.0);
        assert_eq!(laid.pages.len(), 2, "{after:?}, {before:?}");
        assert_eq!(page_and_top(&laid, "h"), (0, 12.0));
        assert_eq!(page_and_top(&laid, "x"), (1, 0.0), "{after:?}, {before:?}");
        conserved(&tree, &laid);

        // Where the float goes on to the next page the box is under the rest of it,
        // and on that page.
        let tree = over_clearance(0, "F G H I J", ("h i j", after), before);
        let laid = run(&tree, 300.0, 48.0);
        assert_eq!(laid.pages.len(), 2, "{after:?}, {before:?}");
        assert_eq!(page_and_top(&laid, "J").0, 1);
        assert_eq!(page_and_top(&laid, "x"), (1, 24.0), "{after:?}, {before:?}");
        conserved(&tree, &laid);
    }
}

/// §9.5: a line box is shortened beside a float and **restored below it**.
///
/// The second half is what a build that only narrows the first line gets
/// wrong, and it is the half a reader notices: forty points of the measure come
/// back the moment the figure ends.
#[test]
fn a_line_box_is_shortened_beside_a_float_and_restored_below_it() {
    let tree = BoxNode::element(
        block(),
        vec![float_box(Float::Left, 40.0, "F"), text("aa bb cc dd ee ff")],
    );
    let laid = run(&tree, 100.0, 400.0);
    let runs = &laid.pages[0].runs;
    assert_eq!(runs[0].text, "F");
    // Sixty points of measure beside the float: five characters of it.
    assert_eq!((runs[1].x, runs[1].text.as_str()), (40.0, "aa bb"));
    // And a hundred below it: eight.
    assert_eq!((runs[2].x, runs[2].text.as_str()), (0.0, "cc dd ee"));
    assert_eq!(runs[2].y, 12.0 + BASELINE);
    conserved(&tree, &laid);

    // **The other side is a different line of code**, and the line beside a
    // right float does not move: it is the measure that changes, so the
    // assertion has to be about where the line *broke*. A build that ignored
    // right floats sets eight characters on the first line instead of five and
    // puts every one of them where a reader would expect them.
    let mirrored = BoxNode::element(
        block(),
        vec![
            float_box(Float::Right, 40.0, "F"),
            text("aa bb cc dd ee ff"),
        ],
    );
    let laid = run(&mirrored, 100.0, 400.0);
    let runs = &laid.pages[0].runs;
    assert_eq!(placed(&laid, "F"), (60.0, 0.0));
    assert_eq!((runs[1].x, runs[1].text.as_str()), (0.0, "aa bb"));
    assert_eq!((runs[2].x, runs[2].text.as_str()), (0.0, "cc dd ee"));
    conserved(&mirrored, &laid);
}

/// A float taller than its containing block goes on shortening the line boxes
/// of the blocks after it.
///
/// The containing block is twenty points tall and the float is thirty-six, so
/// two of the next block's lines are beside a float that its own container
/// finished with — which is what *"a float can overflow its containing block"*
/// means and what a build that reset the float context per block loses.
#[test]
fn a_float_taller_than_its_containing_block_goes_on_shortening_lines() {
    let mut cb = block();
    cb.height = Size::Length(LengthPercentage::Px(20.0));
    let tree = BoxNode::element(
        block(),
        vec![
            BoxNode::element(cb, vec![float_box(Float::Left, 40.0, "aa bb cc")]),
            BoxNode::element(block(), vec![text("dd ee ff gg hh")]),
        ],
    );
    let laid = run(&tree, 100.0, 400.0);
    assert_eq!(placed(&laid, "aa"), (0.0, 0.0));
    assert_eq!(placed(&laid, "cc"), (0.0, 24.0));
    assert_eq!(placed(&laid, "dd ee"), (40.0, 20.0));
    assert_eq!(placed(&laid, "ff gg"), (40.0, 32.0));
    assert_eq!(placed(&laid, "hh"), (0.0, 44.0));
    conserved(&tree, &laid);
}

/// A float inside a paragraph does not break the paragraph in two.
///
/// The words either side of it are one inline formatting context and set as one
/// line, and the float's own text reads **between** them — which is document
/// order and not emission order, and the reason [`crate::TextRun::order`]
/// exists.
#[test]
fn a_float_inside_a_paragraph_keeps_the_paragraph_whole() {
    let mut style = floated(Float::Left, 20.0);
    style.display = Display::Inline;
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            block(),
            vec![
                text("aa "),
                BoxNode::element(style, vec![text("F")]),
                text("bb cc"),
            ],
        )],
    );
    let laid = run(&tree, 100.0, 400.0);
    let runs = &laid.pages[0].runs;
    let read: Vec<&str> = runs.iter().map(|run| run.text.as_str()).collect();
    assert_eq!(read, vec!["aa ", "F", "bb cc"]);
    // One line, at the eighty points the float left of the measure.
    assert_eq!((runs[0].x, runs[0].y), (20.0, BASELINE));
    assert_eq!((runs[2].x, runs[2].y), (50.0, BASELINE));
    conserved(&tree, &laid);
}

/// **A float that would fall off the page bottom is pushed to the next page**,
/// whole, because nothing of it has been drawn yet.
///
/// This is the fragmentation interaction and the one that loses text: a build
/// that drew the float where the column put it would put it eight points past
/// the foot of the page, and a build that stopped paginating when the column
/// ran out would not draw it at all.
#[test]
fn a_float_that_would_fall_off_the_page_bottom_is_pushed_whole() {
    let tree = BoxNode::element(
        block(),
        vec![
            para("aaaa bbbb cccc dddd eeee ffff"),
            float_box(Float::Left, 40.0, "xx"),
            para("gg hh ii"),
        ],
    );
    let laid = run(&tree, 100.0, 40.0);
    assert_eq!(laid.pages.len(), 2);
    assert!(
        !laid.pages[0].runs.iter().any(|run| run.text == "xx"),
        "the float was drawn on the page it did not fit"
    );
    assert!(laid.pages[1].runs.iter().any(|run| run.text == "xx"));
    // **Pushed, not broken**, which is the whole difference and is a warning
    // rather than a position: a build that drew the float's zero-height top
    // margin on the first page and the rest of it on the second puts every run
    // in the same place as this one and is doing something else.
    assert!(
        !laid
            .warnings
            .iter()
            .any(|(w, _)| *w == Warning::FloatBrokenAcrossPages),
        "the float was broken where it should have been pushed"
    );
    for (at, page) in laid.pages.iter().enumerate() {
        for run in &page.runs {
            assert!(
                run.y - BASELINE >= -1e-9 && run.y + 3.0 <= 40.0 + 1e-9,
                "page {at} draws {:?} at {} on a page 40 points tall",
                run.text,
                run.y
            );
        }
    }
    conserved(&tree, &laid);
}

/// A float too tall for the page it **began** on is broken across the boundary
/// and says so.
///
/// Pushing is not available once part of it is drawn — the lines beside it were
/// shortened for a float in that position — so what is left of it continues at
/// the top of the next page, and [`Warning::FloatBrokenAcrossPages`] names the
/// gap between that and `css-break-3`.
#[test]
fn a_float_broken_across_a_page_keeps_all_of_itself_and_says_so() {
    let tree = BoxNode::element(
        block(),
        vec![
            float_box(Float::Left, 40.0, "aa bb cc dd"),
            text("one two three four five six seven"),
        ],
    );
    let laid = run(&tree, 100.0, 40.0);
    assert_eq!(laid.pages.len(), 2);
    assert!(laid
        .warnings
        .iter()
        .any(|(w, _)| *w == Warning::FloatBrokenAcrossPages));
    let page_one: Vec<&str> = laid.pages[0]
        .runs
        .iter()
        .map(|run| run.text.as_str())
        .collect();
    assert_eq!(page_one[..3], ["aa", "bb", "cc"]);
    assert!(laid.pages[1].runs.iter().any(|run| run.text == "dd"));
    for page in &laid.pages {
        for run in &page.runs {
            assert!(run.y - BASELINE >= -1e-9 && run.y + 3.0 <= 40.0 + 1e-9);
        }
    }
    conserved(&tree, &laid);
}

/// §9.5's second sentence: a line box with no room left beside a float is
/// **shifted down** until it has some.
///
/// The float leaves ten points of measure, which is a third of the first word,
/// so the line goes under the float and gets the whole hundred. A build with
/// only the first sentence sets that paragraph one character per line down a
/// ten-point gutter and every word of it is still there, which is why text
/// conservation cannot be what catches this.
#[test]
fn a_line_with_no_room_beside_a_float_goes_under_it() {
    let tree = BoxNode::element(
        block(),
        vec![float_box(Float::Left, 90.0, "x"), text("aaa bbb")],
    );
    let laid = run(&tree, 100.0, 400.0);
    assert_eq!(placed(&laid, "aaa bbb"), (0.0, 12.0));
    conserved(&tree, &laid);

    // **Under the next float down, not under the last one.** Two floats at two
    // heights: the first leaves ten points and the second leaves eighty, and
    // the line belongs beside the second. A build that went to the bottom of
    // every float it could see loses the eighty points and sets the paragraph
    // a line lower than it belongs, which is a page that looks perfectly
    // ordinary.
    let stepped = BoxNode::element(
        block(),
        vec![
            float_box(Float::Left, 90.0, "x"),
            float_box(Float::Left, 20.0, "y"),
            text("aaa bbb"),
        ],
    );
    let laid = run(&stepped, 100.0, 400.0);
    assert_eq!(placed(&laid, "y"), (0.0, 12.0));
    assert_eq!(placed(&laid, "aaa bbb"), (20.0, 12.0));
    conserved(&stepped, &laid);

    // And a word that would not fit the **full** measure either is not a
    // reason to go looking below anything: that line overflows wherever it is
    // put, and moving it down loses the float's own gutter for nothing.
    let long = BoxNode::element(
        block(),
        vec![float_box(Float::Left, 90.0, "x"), text("aaaaaaaaaaaaaaa")],
    );
    let laid = run(&long, 100.0, 400.0);
    assert_eq!(placed(&laid, "aaaaaaaaaaaaaaa"), (90.0, 0.0));
    conserved(&long, &laid);
}

/// A float that outlives the column it was written in still gets a page.
///
/// The book is one line long and the figure beside it is four. The column runs
/// out on the first page and the float does not, and a build that stopped
/// paginating when the column ran out simply never draws the rest of it —
/// which is a lost paragraph that renders beautifully, and the exact defect
/// milestone 4 built text conservation against.
#[test]
fn a_float_outliving_the_column_still_gets_a_page() {
    let tree = BoxNode::element(
        block(),
        vec![float_box(Float::Left, 40.0, "aa bb cc dd"), text("z")],
    );
    let laid = run(&tree, 100.0, 40.0);
    assert_eq!(laid.pages.len(), 2);
    assert!(laid.pages[1].runs.iter().any(|run| run.text == "dd"));
    conserved(&tree, &laid);
}

/// A float continuing onto a page starts at the **top** of it.
///
/// The column and the float are cut at different heights — the float has a
/// six-point top margin and the text has none — so the float's next item
/// belongs six points above the page the column broke at. Drawn where the
/// column would put it, it is six points off the top of the page; drawn at the
/// top of the page, it is beside the text it was written beside. Every fixture
/// whose two cuts happened to coincide agrees with both.
#[test]
fn a_float_continuing_onto_a_page_starts_at_the_top_of_it() {
    let mut style = floated(Float::Left, 40.0);
    style.margin.top = px(6.0);
    let tree = BoxNode::element(
        block(),
        vec![
            para("aa"),
            BoxNode::element(style, vec![text("bb cc dd")]),
            text("ee ff gg hh ii jj kk ll mm nn"),
        ],
    );
    let laid = run(&tree, 100.0, 40.0);
    assert_eq!(laid.pages.len(), 2);
    assert!(laid.pages[0].runs.iter().any(|run| run.text == "bb"));
    let continued = laid.pages[1]
        .runs
        .iter()
        .find(|run| run.text == "cc")
        .expect("the float continues on the second page");
    assert_eq!((continued.x, continued.y), (0.0, BASELINE));
    conserved(&tree, &laid);
}

/// **Where the column ended sooner than the float it does so too.** A break ends the first
/// page after one line and the float beside it has five there, so that page is further up
/// the column than what is left of the float. An absolutely positioned box is broken alike.
#[test]
fn a_float_goes_on_at_the_top_of_a_page_that_a_break_begins() {
    let lines = vec![text("a b c d e f g")];
    let mut positioned = inset_by(Position::Absolute, [None; 4]);
    positioned.width = basis(10.0);
    for style in [floated(Float::Left, 10.0), positioned] {
        let mut next = para("N");
        next.style.page_break_before = PageBreak::Always;
        let node = BoxNode::element(style, lines.clone());
        let tree = BoxNode::element(block(), vec![node, para("M"), next]);
        let laid = run(&tree, 100.0, 60.0);
        conserved(&tree, &laid);
        let tops = |page: usize| -> Vec<(&str, f64)> {
            let runs = laid.pages[page].runs.iter();
            runs.map(|run| (run.text.as_str(), run.y - BASELINE))
                .collect()
        };
        assert_eq!(laid.pages.len(), 2);
        assert_eq!(tops(0)[4..], [("e", 48.0), ("M", 0.0)]);
        assert_eq!(tops(1), [("f", 0.0), ("g", 12.0), ("N", 0.0)]);
    }
}

/// §10.3.5: a float with no stated width is shrunk to fit its content.
///
/// `min(max(preferred minimum, available), preferred)`, and all three are
/// visible here: the preferred width of `"aa bb"` is fifty points, which is
/// less than the hundred available, so the float is fifty wide and the
/// paragraph beside it gets the other fifty. A build that gave an `auto` float
/// the whole containing block — which is what `width: auto` means for every
/// *other* block — leaves the paragraph nothing.
#[test]
fn a_float_with_no_width_is_shrunk_to_fit() {
    let mut style = block();
    style.float = Float::Left;
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(style, vec![text("aa bb")]), text("cc dd")],
    );
    let laid = run(&tree, 100.0, 400.0);
    assert_eq!(placed(&laid, "aa bb"), (0.0, 0.0));
    assert_eq!(placed(&laid, "cc dd"), (50.0, 0.0));
    conserved(&tree, &laid);
}

/// **A percentage is of the containing block's width and is taken once.** A
/// float, an inline-block and a positioned box are laid out in the width found
/// for them, and half of that again is a quarter.
#[test]
fn a_percentage_is_taken_once_of_the_containing_block() {
    let percent = LengthPercentage::Percent;
    let mut half = block();
    half.width = Size::Length(percent(50.0));
    half.margin.left = MarginValue::Length(percent(5.0));
    half.padding.left = percent(5.0);
    let (mut floated, mut inline, mut placed_box) = (half.clone(), half.clone(), half);
    floated.float = Float::Left;
    inline.display = Display::InlineBlock;
    placed_box.position = Position::Absolute;
    for style in [floated, inline, placed_box] {
        let node = BoxNode::element(style, vec![text("aaa bbb ccc")]);
        let laid = run(&BoxNode::element(block(), vec![node]), 200.0, 400.0);
        // Ten points of margin, ten of padding, and a hundred for the text.
        assert_eq!(placed(&laid, "aaa bbb"), (20.0, 0.0));
        assert_eq!(placed(&laid, "ccc"), (20.0, 12.0));
    }

    let mut most = block();
    most.float = Float::Left;
    most.max_width = MaxSize::Length(percent(20.0));
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(most, vec![text("aa bb")]), text("cc dd")],
    );
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(placed(&laid, "bb"), (0.0, 12.0));
    assert_eq!(placed(&laid, "cc dd"), (40.0, 0.0));
}

/// The box of the first painted element of a page: its left edge and how wide it is.
fn first_across(laid: &Layout) -> (f64, f64) {
    let first = &laid.pages[0].boxes[0];
    (first.x, first.width)
}

/// **A stated width is held to `min-width` and `max-width` out of the flow too** (CSS 2.2
/// §10.4), and what is beside the box or places it goes by the width it has.
#[test]
fn a_width_stated_for_a_box_apart_is_held_to_its_least_and_its_most() {
    let across = |change: &dyn Fn(&mut ComputedStyle)| {
        let mut style = tinted(block());
        style.width = basis(100.0);
        style.max_width = max_px(40.0);
        change(&mut style);
        let node = BoxNode::element(style, vec![text("a")]);
        let tree = BoxNode::element(block(), vec![node, text("|")]);
        let laid = run(&tree, 200.0, 400.0);
        assert_eq!(laid.warnings, Vec::new());
        (first_across(&laid), placed(&laid, "|").0)
    };
    assert_eq!(
        across(&|style| style.float = Float::Right),
        ((160.0, 40.0), 0.0)
    );
    assert_eq!(
        across(&|style| style.float = Float::Left),
        ((0.0, 40.0), 40.0)
    );
    assert_eq!(
        across(&|style| style.display = Display::InlineBlock),
        ((0.0, 40.0), 40.0)
    );
    let from_the_right = |style: &mut ComputedStyle| {
        style.position = Position::Absolute;
        style.inset.right = Inset::Length(LengthPercentage::Px(10.0));
    };
    assert_eq!(across(&from_the_right), ((150.0, 40.0), 0.0));
    // And of the border box, where they are stated of that.
    let bordered = |style: &mut ComputedStyle| {
        style.float = Float::Right;
        style.box_sizing = BoxSizing::BorderBox;
        style.padding.left = LengthPercentage::Px(30.0);
    };
    assert_eq!(across(&bordered), ((160.0, 40.0), 0.0));
    let widened = |style: &mut ComputedStyle| {
        style.float = Float::Right;
        style.min_width = MinSize::Length(LengthPercentage::Percent(60.0));
    };
    assert_eq!(across(&widened), ((80.0, 120.0), 0.0));
}

/// **A negative margin draws a box out of what it is in, wherever that is laid out**: the
/// page's left edge is the least there is of a box in the page's own flow alone, and a box
/// that is drawn out is not too wide for what it is in.
#[test]
fn a_negative_margin_draws_a_box_out_of_a_flow_of_its_own() {
    let mut inset = block();
    inset.margin.left = px(50.0);
    let beside = |style: ComputedStyle| {
        let node = BoxNode::element(style, vec![text("a")]);
        let inner = BoxNode::element(inset.clone(), vec![node, text("|")]);
        let laid = run(&BoxNode::element(block(), vec![inner]), 200.0, 400.0);
        assert_eq!(laid.warnings, Vec::new());
        (first_across(&laid), placed(&laid, "|").0)
    };
    let mut pulled = tinted(floated(Float::Left, 40.0));
    pulled.margin.left = px(-15.0);
    assert_eq!(beside(pulled.clone()), ((35.0, 40.0), 75.0));
    pulled.float = Float::None;
    pulled.display = Display::InlineBlock;
    assert_eq!(beside(pulled), ((35.0, 40.0), 75.0));
    // Which is how a positioned box is centred in a width it need not know.
    let mut centred = tinted(placed_at(Position::Absolute, Some(0.0), None, None));
    centred.inset.left = Inset::Length(LengthPercentage::Percent(50.0));
    centred.margin.left = px(-50.0);
    centred.width = basis(100.0);
    assert_eq!(beside(centred), ((50.0, 100.0), 50.0));

    // A box in a float, and the float as wide as the two of them are.
    let mut child = tinted(block());
    child.margin.left = px(-10.0);
    let child = BoxNode::element(child, vec![text("abcd")]);
    let mut float = floated(Float::Left, 0.0);
    float.width = Size::Auto;
    float.padding.left = LengthPercentage::Px(20.0);
    let float = BoxNode::element(float, vec![child]);
    let laid = run(
        &BoxNode::element(block(), vec![float, text("|")]),
        200.0,
        400.0,
    );
    assert_eq!(laid.warnings, Vec::new());
    assert_eq!(first_across(&laid), (10.0, 40.0));
    assert_eq!(placed(&laid, "|"), (50.0, 0.0));

    // In the page's flow a box goes no further than the page's edge, and one that is
    // drawn out over the other edge for it is too wide for the page.
    let across = |least: f64, margin: f64| {
        let mut style = tinted(block());
        style.margin.left = px(margin);
        style.margin.right = px(margin);
        let mut inset = block();
        inset.margin.left = px(least);
        inset.margin.right = px(least);
        let node = BoxNode::element(style, vec![text("a")]);
        let laid = run(&BoxNode::element(inset, vec![node]), 200.0, 400.0);
        let first = first_across(&laid);
        let warned: Vec<Warning> = laid
            .warnings
            .into_iter()
            .map(|(warning, _)| warning)
            .collect();
        (first, warned)
    };
    assert_eq!(across(50.0, -10.0), ((40.0, 120.0), vec![]));
    let over = vec![Warning::ContentOverflowedPage];
    assert_eq!(across(0.0, -10.0), ((0.0, 220.0), over));
}

/// And so with a cell's padding, which is of its table's width and not of its
/// column's, on both sides and wherever the column is measured or filled.
#[test]
fn a_cells_padding_is_a_percentage_of_its_table() {
    let mut style = styled(Display::TableCell);
    style.padding.left = LengthPercentage::Percent(10.0);
    style.padding.right = LengthPercentage::Percent(10.0);
    let padded = BoxNode::element(style, vec![text("aa bb")]);
    let tree = table_of(vec![row_of(vec![padded, cell_of("c")])]);
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(placed(&laid, "aa bb"), (20.0, 0.0));
    assert_eq!(placed(&laid, "c"), (90.0, 0.0));
}

/// How wide a box is that takes no more than it needs, in a page of 200 points: where
/// what is beside it begins.
fn shrunk(mut style: ComputedStyle, content: Vec<BoxNode>) -> f64 {
    style.float = Float::Left;
    let node = BoxNode::element(style, content);
    let tree = BoxNode::element(block(), vec![node, text("|")]);
    placed(&run(&tree, 200.0, 400.0), "|").0
}

/// **A box that shrinks to fit is as wide as what it holds, wherever that stands**
/// (`css-sizing-3` §5.2): the room that a line, a block or a float leaves beside it
/// is no part of it, nor is what is out of the flow.
#[test]
fn a_shrunk_box_is_as_wide_as_what_it_holds_wherever_that_stands() {
    for align in [
        TextAlign::Left,
        TextAlign::Right,
        TextAlign::Center,
        TextAlign::Start,
        TextAlign::End,
        TextAlign::Justify,
    ] {
        for direction in [Direction::Ltr, Direction::Rtl] {
            let mut style = block();
            style.text_align = align;
            style.direction = direction;
            let width = shrunk(style, vec![text("aaa bbb")]);
            assert_eq!(width, 70.0, "{align:?} {direction:?}");
        }
    }
    let mut centred = block();
    centred.width = basis(50.0);
    centred.margin.left = MarginValue::Auto;
    centred.margin.right = MarginValue::Auto;
    let centred = BoxNode::element(centred, vec![text("a")]);
    assert_eq!(shrunk(block(), vec![centred]), 50.0);
    let right = float_box(Float::Right, 30.0, "a");
    assert_eq!(shrunk(block(), vec![right, text("bbb")]), 60.0);
    let apart = placed_at(Position::Absolute, None, None, None);
    let apart = BoxNode::element(apart, vec![text("aaaaaaaa")]);
    assert_eq!(shrunk(block(), vec![apart, text("bb")]), 20.0);
}

/// And so with the cells of a table: a heading in the middle of its cell has its
/// column no wider than it is.
#[test]
fn a_centred_cell_has_its_column_no_wider_than_its_text() {
    let cell = |body: &str| {
        let mut style = styled(Display::TableCell);
        style.text_align = TextAlign::Center;
        BoxNode::element(style, vec![text(body)])
    };
    let tree = table_of(vec![
        row_of(vec![cell("aaaa"), cell("bb")]),
        row_of(vec![cell("cc"), cell("dddd")]),
    ]);
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(placed(&laid, "aaaa"), (0.0, 0.0));
    assert_eq!(placed(&laid, "bb"), (50.0, 0.0));
    assert_eq!(placed(&laid, "cc"), (10.0, 12.0));
    assert_eq!(placed(&laid, "dddd"), (40.0, 12.0));
}

/// What is on the right of what a box holds counts as what is on the left of it
/// does: its own padding, border and margin, and those of what is in it.
#[test]
fn what_is_on_the_right_of_a_boxs_content_counts_in_its_width() {
    let mut inner = block();
    inner.padding = Sides::all(LengthPercentage::Px(6.0));
    inner.border_width = Sides::all(1.0);
    inner.border_style = Sides::all(BorderStyle::Solid);
    inner.margin.left = px(3.0);
    inner.margin.right = px(5.0);
    let outer = inner.clone();
    let inner = BoxNode::element(inner, vec![text("aa bb")]);
    assert_eq!(shrunk(block(), vec![inner.clone()]), 72.0);
    assert_eq!(shrunk(outer, vec![inner.clone()]), 94.0);
    let cell = BoxNode::element(styled(Display::TableCell), vec![inner]);
    let laid = run(
        &table_of(vec![row_of(vec![cell, cell_of("c")])]),
        200.0,
        400.0,
    );
    assert_eq!(placed(&laid, "aa bb"), (10.0, 7.0));
    assert_eq!(placed(&laid, "c").0, 72.0);
}

/// A box that states its width counts for that, whatever is in it, and one that
/// states a least or a greatest is held to it. A percentage of a width that turns on
/// the box is none (`css-sizing-3` §5.2.1).
#[test]
fn a_width_that_is_stated_is_what_a_box_counts_for() {
    let with = |set: &dyn Fn(&mut ComputedStyle)| {
        let mut style = block();
        set(&mut style);
        shrunk(
            block(),
            vec![BoxNode::element(style, vec![text("aaa bbb")])],
        )
    };
    assert_eq!(with(&|style| style.width = basis(110.0)), 110.0);
    assert_eq!(with(&|style| style.width = basis(20.0)), 20.0);
    assert_eq!(with(&|style| style.min_width = min_px(90.0)), 90.0);
    assert_eq!(with(&|style| style.max_width = max_px(40.0)), 40.0);
    let half = LengthPercentage::Percent(50.0);
    assert_eq!(with(&|style| style.width = Size::Length(half)), 70.0);
    assert_eq!(with(&|style| style.min_width = MinSize::Length(half)), 70.0);
    assert_eq!(with(&|style| style.max_width = MaxSize::Length(half)), 70.0);
    assert_eq!(with(&|style| style.padding.right = half), 70.0);
}

/// A picture counts for its width, on a line as by itself, so what is in the next
/// cell is beside it and not over it; and one that may be no wider than what holds it
/// lets that be narrower than itself.
#[test]
fn a_picture_counts_for_its_width() {
    let whole = picture(Intrinsic::raster(40.0, 30.0));
    let mut inline = whole.clone();
    inline.style.display = Display::Inline;
    for picture in [whole, inline] {
        let line = vec![picture.clone(), text("a")];
        assert_eq!(shrunk(block(), vec![picture.clone()]), 40.0);
        let beside = if picture.style.display == Display::Inline {
            50.0
        } else {
            40.0
        };
        assert_eq!(shrunk(block(), line), beside);
        let cell = BoxNode::element(styled(Display::TableCell), vec![picture]);
        let laid = run(
            &table_of(vec![row_of(vec![cell, cell_of("c")])]),
            200.0,
            400.0,
        );
        assert_eq!(placed(&laid, "c").0, 40.0);
    }

    let mut narrowed = picture(Intrinsic::raster(150.0, 75.0));
    narrowed.style.max_width = MaxSize::Length(LengthPercentage::Percent(100.0));
    let cell = BoxNode::element(styled(Display::TableCell), vec![narrowed]);
    let laid = run(
        &table_of(vec![row_of(vec![cell, cell_of("word")])]),
        100.0,
        400.0,
    );
    let drawn = only_replaced(&laid, 0);
    assert_eq!((drawn.width, drawn.height), (60.0, 30.0));
    assert_eq!(placed(&laid, "word").0, 60.0);
}

/// A table in a cell that is to be all of it leaves the cell as wide as its own
/// columns are.
#[test]
fn a_table_that_fills_a_cell_has_the_cell_as_wide_as_its_columns() {
    let mut inner = styled(Display::Table);
    inner.width = Size::Length(LengthPercentage::Percent(100.0));
    let inner = BoxNode::element(inner, vec![row_of(vec![cell_of("aa"), cell_of("bbb")])]);
    let cell = BoxNode::element(styled(Display::TableCell), vec![inner]);
    let laid = run(
        &table_of(vec![row_of(vec![cell, cell_of("c")])]),
        200.0,
        400.0,
    );
    assert_eq!(placed(&laid, "bbb").0, 20.0);
    assert_eq!(placed(&laid, "c").0, 50.0);
}

/// `css-flexbox-1` §9.9: a row is as wide as its items and the gaps between them, and
/// a column as the widest of them; and where its items may be on several lines, a row
/// need be no wider than one of them.
#[test]
fn a_flex_container_is_as_wide_as_its_items() {
    let items = || {
        vec![
            flex_item("aa", 0.0, 1.0, Size::Auto),
            flex_item("bbb", 1.0, 1.0, basis(0.0)),
        ]
    };
    let mut row = flex_container(FlexDirection::Row, FlexWrap::NoWrap);
    row.column_gap = Gap::Length(LengthPercentage::Px(10.0));
    row.justify_content = JustifyContent::SpaceBetween;
    assert_eq!(shrunk(row, items()), 60.0);
    let column = flex_container(FlexDirection::Column, FlexWrap::NoWrap);
    assert_eq!(shrunk(column, items()), 30.0);
    // A picture is an item as wide as it is, and what an item states it is.
    let mut stated = block();
    stated.width = basis(70.0);
    stated.margin.left = px(5.0);
    let stated = BoxNode::element(stated, vec![text("a")]);
    let drawn = vec![picture(Intrinsic::raster(40.0, 30.0)), stated];
    for (direction, width) in [(FlexDirection::Row, 115.0), (FlexDirection::Column, 75.0)] {
        let style = flex_container(direction, FlexWrap::NoWrap);
        assert_eq!(shrunk(style, drawn.clone()), width, "{direction:?}");
    }

    for (wrap, second) in [
        (FlexWrap::NoWrap, (20.0, 0.0)),
        (FlexWrap::Wrap, (0.0, 12.0)),
    ] {
        let mut style = flex_container(FlexDirection::Row, wrap);
        style.float = Float::Left;
        let laid = run(
            &BoxNode::element(block(), vec![BoxNode::element(style, items())]),
            40.0,
            400.0,
        );
        assert_eq!(placed(&laid, "bbb"), second, "{wrap:?}");
    }
}

/// `css-multicol-1` §3: a box of columns is as wide as each of them asks to be, by
/// their number and with the gaps between them, and what spans them counts once.
#[test]
fn a_multi_column_box_is_as_wide_as_its_columns() {
    let of = |count, width, content| shrunk(multicol(count, width, Some(10.0)), content);
    assert_eq!(of(Some(2), None, vec![para("aaa bbb")]), 150.0);
    assert_eq!(of(None, Some(50.0), vec![para("aa")]), 50.0);
    assert_eq!(of(Some(2), Some(50.0), vec![para("aa")]), 110.0);
    let mut across = block();
    across.column_span = ColumnSpan::All;
    let across = BoxNode::element(across, vec![text("aaaaaaaaaaaa")]);
    let parted = vec![para("aa"), across, para("bbb")];
    assert_eq!(of(Some(2), None, parted.clone()), 120.0);
    assert_eq!(of(Some(4), None, parted), 150.0);
}

/// `css-text-3` §5.4: what holds a word that may be broken anywhere can be narrower
/// than the word, and what holds one that is broken only where it does not fit cannot.
#[test]
fn a_word_that_may_be_broken_anywhere_sets_no_least_width() {
    for (wrap, lines) in [
        (OverflowWrap::Normal, 1),
        (OverflowWrap::BreakWord, 1),
        (OverflowWrap::Anywhere, 2),
    ] {
        let mut style = base();
        style.overflow_wrap = wrap;
        let word = BoxNode::text(style.clone(), "aaaaaaaa");
        style.display = Display::TableCell;
        let cell = BoxNode::element(style, vec![word]);
        let laid = run(&table_of(vec![row_of(vec![cell])]), 50.0, 400.0);
        assert_eq!(laid.pages[0].runs.len(), lines, "{wrap:?}");
    }
}

/// Where a box is as narrow as it can be, a float in it is on a line of its own, and
/// so is the word after it.
#[test]
fn the_least_width_of_a_box_has_its_floats_beside_nothing() {
    let mut style = block();
    style.float = Float::Left;
    let inner = vec![float_box(Float::Left, 30.0, "a"), text("bbbb")];
    let tree = BoxNode::element(block(), vec![BoxNode::element(style, inner), text("|")]);
    let laid = run(&tree, 50.0, 400.0);
    assert_eq!(placed(&laid, "bbbb"), (0.0, 12.0));
    assert_eq!(placed(&laid, "|"), (0.0, 24.0));
}

fn caption_of(style: ComputedStyle, body: &str) -> BoxNode {
    let mut style = style;
    style.display = Display::TableCaption;
    BoxNode::element(style, vec![text(body)])
}

/// §17.4 and §17.5.2.2: a caption is as wide as its table is, and has the table no
/// narrower than it can be itself, whatever width the table states.
#[test]
fn a_caption_is_set_in_the_width_of_its_table() {
    let mut centred = base();
    centred.text_align = TextAlign::Center;
    let rows = row_of(vec![cell_of("cc"), cell_of("ddd")]);
    let tree = table_of(vec![caption_of(centred, "aaa bbb"), rows.clone()]);
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(placed(&laid, "aaa"), (10.0, 0.0));
    assert_eq!(placed(&laid, "bbb"), (10.0, 12.0));
    assert_eq!(placed(&laid, "cc"), (0.0, 24.0));
    conserved(&tree, &laid);

    for width in [Size::Auto, basis(60.0)] {
        let mut style = tinted(styled(Display::Table));
        style.width = width;
        let tree = BoxNode::element(style, vec![caption_of(base(), "a bbbbbbbb"), rows.clone()]);
        let laid = run(&tree, 200.0, 400.0);
        assert_eq!(first_width(&laid, 0), 80.0, "{width:?}");
        assert_eq!(placed(&laid, "bbbbbbbb"), (0.0, 12.0), "{width:?}");
        assert_eq!(shrunk(block(), vec![tree]), 80.0, "{width:?}");
    }

    let alone = table_of(vec![caption_of(base(), "aaa bbb")]);
    assert_eq!(placed(&run(&alone, 200.0, 400.0), "aaa bbb"), (0.0, 0.0));
}

/// `css-flexbox-1` §9.4 step 7: an item of a column that states its width has it, and
/// is aligned by it.
#[test]
fn an_item_of_a_column_has_the_width_that_it_states() {
    let column = |set: &dyn Fn(&mut ComputedStyle)| {
        let mut style = block();
        style.width = basis(60.0);
        set(&mut style);
        let item = BoxNode::element(style, vec![text("aa bb cc dd")]);
        let style = flex_container(FlexDirection::Column, FlexWrap::NoWrap);
        run(&BoxNode::element(style, vec![item]), 200.0, 400.0)
    };
    for (align, left) in [
        (AlignSelf::Auto, 0.0),
        (AlignSelf::Center, 70.0),
        (AlignSelf::FlexEnd, 140.0),
    ] {
        let laid = column(&|style| style.align_self = align);
        assert_eq!(placed(&laid, "aa bb"), (left, 0.0), "{align:?}");
        assert_eq!(placed(&laid, "cc dd"), (left, 12.0), "{align:?}");
    }
    let laid = column(&|style| {
        style.width = basis(80.0);
        style.box_sizing = BoxSizing::BorderBox;
        style.padding.left = LengthPercentage::Px(5.0);
        style.padding.right = LengthPercentage::Px(15.0);
    });
    assert_eq!(placed(&laid, "cc dd"), (5.0, 12.0));
    let laid = column(&|style| style.width = Size::Length(LengthPercentage::Percent(40.0)));
    assert_eq!(placed(&laid, "dd"), (0.0, 12.0));
    let laid = column(&|style| {
        style.width = basis(180.0);
        style.max_width = max_px(60.0);
        style.align_self = AlignSelf::Center;
    });
    assert_eq!(placed(&laid, "cc dd"), (70.0, 12.0));
}

/// §10.3.3: of two `auto` margins each has half of what is left of the containing
/// block, and one has all of it.
#[test]
fn one_auto_margin_has_all_that_is_left() {
    let at = |left, right| {
        let mut style = block();
        style.width = basis(50.0);
        style.margin.left = left;
        style.margin.right = right;
        let tree = BoxNode::element(style, vec![text("a")]);
        placed(&run(&tree, 200.0, 400.0), "a").0
    };
    assert_eq!(at(MarginValue::Auto, px(20.0)), 130.0);
    assert_eq!(at(px(20.0), MarginValue::Auto), 20.0);
    assert_eq!(at(MarginValue::Auto, MarginValue::Auto), 75.0);
    assert_eq!(at(MarginValue::Auto, px(180.0)), 0.0);
}

/// And a table is as wide as its columns are, so its margins have what they leave:
/// what is in it, its caption and what is placed by it go with it.
#[test]
fn auto_margins_of_a_table_have_what_its_columns_leave() {
    let at = |left, right| {
        let mut style = tinted(styled(Display::Table));
        style.position = Position::Relative;
        style.margin.left = left;
        style.margin.right = right;
        let mut first = styled(Display::TableCell);
        first.position = Position::Static;
        let apart = placed_at(Position::Absolute, None, None, Some(0.0));
        let apart = BoxNode::element(apart, vec![text("e")]);
        let first = BoxNode::element(first, vec![text("bbb"), apart]);
        let rows = row_of(vec![first, cell_of("c")]);
        let tree = BoxNode::element(style, vec![caption_of(base(), "a"), rows]);
        let laid = run(&tree, 200.0, 400.0);
        assert_eq!(first_width(&laid, 0), 40.0);
        let texts = ["a", "bbb", "c", "e"].map(|body| placed(&laid, body).0);
        assert_eq!(laid.pages[0].boxes[0].x, texts[0]);
        texts
    };
    let auto = MarginValue::Auto;
    assert_eq!(at(auto, auto), [80.0, 80.0, 110.0, 110.0]);
    assert_eq!(at(auto, px(20.0)), [140.0, 140.0, 170.0, 170.0]);
    assert_eq!(at(px(20.0), auto), [20.0, 20.0, 50.0, 50.0]);
}

/// `css-flexbox-1` §8.1: what is left on a line of flex items is their `auto`
/// margins', in equal parts, and there is none of it for `justify-content` or
/// `align-self` then.
#[test]
fn auto_margins_of_flex_items_have_what_is_left() {
    let item = |body: &str, auto: &[Side]| {
        let mut style = block();
        for side in auto {
            style.margin.set(*side, MarginValue::Auto);
        }
        BoxNode::element(style, vec![text(body)])
    };
    let laid = |direction, items: Vec<BoxNode>| {
        let mut style = flex_container(direction, FlexWrap::NoWrap);
        style.justify_content = JustifyContent::Center;
        style.height = basis(52.0);
        run(&BoxNode::element(style, items), 200.0, 400.0)
    };
    let sides = [Side::Left, Side::Right];
    let row = laid(
        FlexDirection::Row,
        vec![item("aa", &[]), item("bb", &[Side::Left])],
    );
    assert_eq!(lefts(&row), [0.0, 180.0]);
    let row = laid(
        FlexDirection::Row,
        vec![item("aa", &sides), item("bb", &sides)],
    );
    assert_eq!(lefts(&row), [40.0, 140.0]);
    let turned = vec![item("aa", &[Side::Left]), item("bb", &[])];
    let row = laid(FlexDirection::RowReverse, turned);
    assert_eq!((placed(&row, "aa").0, placed(&row, "bb").0), (180.0, 0.0));

    // Across the line, and down a column.
    for (auto, top) in [
        (&[Side::Top][..], 40.0),
        (&[Side::Top, Side::Bottom][..], 20.0),
        (&[Side::Bottom][..], 0.0),
    ] {
        let row = laid(FlexDirection::Row, vec![item("aa", auto)]);
        assert_eq!(placed(&row, "aa").1, top, "{auto:?}");
        let column = laid(FlexDirection::Column, vec![item("aa", auto)]);
        assert_eq!(placed(&column, "aa"), (0.0, top), "{auto:?}");
    }
    let column = laid(FlexDirection::Column, vec![item("aa", &sides)]);
    assert_eq!(placed(&column, "aa").0, 90.0);
    let row = flex_container(FlexDirection::Row, FlexWrap::NoWrap);
    assert_eq!(
        shrunk(row, vec![item("aa", &sides), item("bb", &sides)]),
        40.0
    );
}

// ---- warnings ---------------------------------------------------------------

/// What a style asks for and is not done is named rather than approximated: a page that is
/// plausible and wrong is the failure that this crate is organised against. Here a page
/// break is asked for between two rows that a cell spans, where a page would cut the cell.
#[test]
fn what_is_not_done_is_named_rather_than_approximated() {
    let mut tall = cell_of("a");
    tall.span.rows = 2;
    let mut second = row_of(vec![cell_of("c")]);
    second.style.page_break_before = PageBreak::Always;
    let tree = table_of(vec![row_of(vec![tall, cell_of("b")]), second]);
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(laid.pages.len(), 1);
    assert_eq!(laid.warnings, [(Warning::BreakAcrossARowspan, 1)]);
}

/// A warning is counted, not repeated — ruling 10's shape and
/// `tinker_pdf_css::parser::Report`'s.
#[test]
fn warnings_are_deduplicated_with_a_count() {
    let mut narrow = block();
    narrow.width = basis(5.0);
    let children = (0..5).map(|_| BoxNode::element(narrow.clone(), vec![text("a")]));
    let tree = BoxNode::element(block(), children.collect());
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(laid.warnings, [(Warning::LineOverflowed, 5)]);
}

// ---- bounds -----------------------------------------------------------------

/// Every cap fires **by its own refusal**, and each is built by handing the
/// real constant the input it bounds rather than by lowering it.
/// The depth cap is enforced in **two** places — the block walk and the inline
/// gather — and each is reached by a different tree.
///
/// A survivor of the first injection pass, and this session's named failure
/// mode: deleting the check in `block` changed no answer, because the fixture
/// was a chain of blocks ending in *text*, and the text is gathered one level
/// deeper than the last block. The gather's own check caught it, so the block's
/// was never the reason.
#[test]
fn a_tree_of_blocks_past_the_depth_cap_is_refused_by_name() {
    // No text anywhere, so the inline gather never runs and this is the block
    // walk's check or nothing.
    let mut node = BoxNode::element(block(), Vec::new());
    for _ in 0..(Limits::DEFAULT.max_depth + 2) {
        node = BoxNode::element(block(), vec![node]);
    }
    let refusal = layout(
        &node,
        &METRICS,
        &Options::new(200.0, 400.0),
        &Limits::DEFAULT,
    )
    .expect_err("a tree of blocks past the depth cap");
    assert!(matches!(refusal, Refusal::TooDeep { .. }));
}

/// Of every kind of box, one in the next to past the cap: each is refused by
/// name on a thread that has the stack of one nobody asked more for, which an
/// unoptimised build is given twice of, its frames being that much larger. Each
/// kind goes down through functions of its own.
#[test]
fn a_nest_of_any_kind_of_box_reaches_the_depth_cap_in_a_threads_stack() {
    type Kind = (&'static str, fn(&mut ComputedStyle));
    const KINDS: [Kind; 8] = [
        ("block", |_| {}),
        ("float", |style| style.float = Float::Left),
        ("inline-block", |style| style.display = Display::InlineBlock),
        ("absolute", |style| style.position = Position::Absolute),
        ("fixed", |style| style.position = Position::Fixed),
        ("flex", |style| style.display = Display::Flex),
        ("columns", |style| {
            style.column_count = ColumnCount::Count(2)
        }),
        ("table-cell", |style| style.display = Display::TableCell),
    ];
    let stack = if cfg!(debug_assertions) { 4 } else { 2 } << 20;
    for (kind, set) in KINDS {
        // Shrunk to fit, which lays a box out to measure it first, and as wide
        // as it says.
        for width in [Size::Auto, Size::Length(LengthPercentage::Px(50.0))] {
            let work = move || {
                let mut style = block();
                style.width = width;
                set(&mut style);
                let mut node = para("a");
                for _ in 0..(Limits::DEFAULT.max_depth + 2) {
                    node = BoxNode::element(style.clone(), vec![node]);
                }
                let options = Options::new(200.0, 400.0);
                layout(&node, &METRICS, &options, &Limits::DEFAULT).err()
            };
            let thread = std::thread::Builder::new().stack_size(stack).spawn(work);
            let refusal = thread.expect("a thread").join().expect("no panic");
            assert!(
                matches!(refusal, Some(Refusal::TooDeep { .. })),
                "{kind}: {refusal:?}"
            );
        }
    }
}

#[test]
fn a_tree_of_inlines_past_the_depth_cap_is_refused_by_name() {
    // One block and then nothing but inlines, so the block walk never recurses
    // and this is the gather's check or nothing.
    let mut node = text("a");
    for _ in 0..(Limits::DEFAULT.max_depth + 2) {
        node = BoxNode::element(base(), vec![node]);
    }
    let refusal = layout(
        &BoxNode::element(block(), vec![node]),
        &METRICS,
        &Options::new(200.0, 400.0),
        &Limits::DEFAULT,
    )
    .expect_err("a tree of inlines past the depth cap");
    assert!(matches!(refusal, Refusal::TooDeep { .. }));
}

/// Each of the three below builds the **real** constant's own input rather
/// than lowering the constant, which is gap 29's discipline: *a cap proved only
/// against a lowered copy of itself has not been proved to fire.*
#[test]
fn a_tree_past_the_box_cap_is_refused_by_name() {
    let children: Vec<BoxNode> = (0..=Limits::DEFAULT.max_boxes).map(|_| text("a")).collect();
    let refusal = layout(
        &BoxNode::element(block(), children),
        &METRICS,
        &Options::new(200.0, 400.0),
        &Limits::DEFAULT,
    )
    .expect_err("a tree past the box cap");
    assert!(matches!(refusal, Refusal::TooManyBoxes { .. }));
}

#[test]
fn a_paragraph_past_the_line_break_budget_is_refused_by_name() {
    // One character over the cap, and it is refused **before** the class table
    // allocates a unit per character — which is what keeps a four-million-
    // character fixture four megabytes rather than a hundred and fifty.
    let long = "a".repeat(Limits::DEFAULT.max_break_work + 1);
    let refusal = layout(
        &para(&long),
        &METRICS,
        &Options::new(200.0, 400.0),
        &Limits::DEFAULT,
    )
    .expect_err("a paragraph past the break budget");
    assert!(matches!(refusal, Refusal::TooMuchLineBreaking { .. }));
    // And one character under it is read, so the cap is a boundary rather than
    // a floor.
    let short = "a".repeat(Limits::DEFAULT.max_break_work - 1);
    assert!(layout(
        &para(&short),
        &METRICS,
        &Options::new(2_000_000.0, 400.0),
        &Limits::DEFAULT,
    )
    .is_ok());
}

/// The break budget is a **total**, spent across every formatting context in
/// a book and never refunded.
///
/// A survivor of the first pass: the firing test above is one paragraph over
/// the cap, so a build that assigned the count instead of adding it answered
/// identically. This one is three paragraphs, each comfortably under the cap
/// and over it together — `tinker-pdf-css`'s
/// `the_token_total_is_spent_across_sheets_and_not_per_sheet`, one crate up.
/// The cap is lowered here on purpose and the real constant is fired above:
/// what is being tested is the arithmetic, not the number.
#[test]
fn the_break_total_is_spent_across_paragraphs_and_not_per_paragraph() {
    let limits = Limits {
        max_break_work: 10,
        ..Limits::DEFAULT
    };
    let one = BoxNode::element(block(), vec![para("aaaa")]);
    assert!(layout(&one, &METRICS, &Options::new(200.0, 400.0), &limits).is_ok());
    let three = BoxNode::element(block(), vec![para("aaaa"), para("aaaa"), para("aaaa")]);
    let refusal = layout(&three, &METRICS, &Options::new(200.0, 400.0), &limits)
        .expect_err("three paragraphs past the total");
    assert!(matches!(refusal, Refusal::TooMuchLineBreaking { .. }));
}

#[test]
fn a_book_past_the_page_cap_is_refused_by_name() {
    // A preserved newline is a line box, and a page twelve points tall holds
    // exactly one twelve-point line — so the flow is one page per character.
    let mut style = block();
    style.white_space = WhiteSpace::Pre;
    let mut inner = base();
    inner.white_space = WhiteSpace::Pre;
    let breaks = "\n".repeat(Limits::DEFAULT.max_pages + 1);
    let refusal = layout(
        &BoxNode::element(style, vec![BoxNode::text(inner, breaks)]),
        &METRICS,
        &Options::new(200.0, 12.0),
        &Limits::DEFAULT,
    )
    .expect_err("a book past the page cap");
    assert!(matches!(refusal, Refusal::TooManyPages { .. }));
}

/// **The float total fires by its own refusal**, and it is reached by floats
/// rather than by lowering it.
///
/// A thousand-odd figures in one chapter, each examined against the ones before
/// it: the work is the square of the float count while every other cap is
/// satisfied — three thousand floats is twelve thousand boxes against a cap of
/// 2 097 152 and three thousand characters against a break total of four
/// million.
/// That is the shape [`crate::limits::MAX_LAYOUT_WORK`] exists for and the one
/// neither of the other two work caps can see, because the work is their
/// **product** rather than either of them.
#[test]
fn a_book_past_the_float_work_total_is_refused_by_name() {
    // 17 992 500 examinations, measured rather than derived: milestone 13
    // raised the cap fourfold and every fixture here was re-measured against
    // the new one with `Budget::layout()` at an unreachable ceiling.
    let floats: Vec<BoxNode> = (0..3_000)
        .map(|_| float_box(Float::Left, 40.0, "x"))
        .collect();
    let refusal = layout(
        &BoxNode::element(block(), floats),
        &METRICS,
        &Options::new(100.0, 400.0),
        &Limits::DEFAULT,
    )
    .expect_err("a book past the float total");
    assert!(
        matches!(refusal, Refusal::TooMuchLayoutWork { .. }),
        "{refusal:?}"
    );
}

/// **And it fires the other way too**, because the total is charged in two
/// places and a total charged in two places has two reachable halves.
///
/// Twelve hundred figures is 3 597 000 examinations to place — a long way
/// under the cap — and the three thousand six hundred line boxes after them ask
/// all twelve hundred for their measure, which is the other 15 120 000. Both
/// halves are **individually** under the cap and together they are over it:
/// delete either charge and this book lays out; delete neither and it is
/// refused by name.
#[test]
fn a_book_past_the_float_work_total_through_its_line_boxes_is_refused_by_name() {
    let mut children: Vec<BoxNode> = (0..1_200)
        .map(|_| float_box(Float::Left, 60.0, "x"))
        .collect();
    children.push(para(&"aaaa bbbb ".repeat(3_600)));
    let refusal = layout(
        &BoxNode::element(block(), children),
        &METRICS,
        &Options::new(100.0, 400.0),
        &Limits::DEFAULT,
    )
    .expect_err("a book past the float total");
    assert!(
        matches!(refusal, Refusal::TooMuchLayoutWork { .. }),
        "{refusal:?}"
    );
}

/// And a third time, through `clear`.
///
/// §9.5.2 asks the same question of the same list — *how far down do the floats
/// on these sides reach* — and a book may ask it once per block. A thousand
/// figures and fourteen thousand cleared blocks is fourteen million
/// examinations that neither of the other two fixtures makes, and the scan
/// behind it is the same quadratic: blocks times floats, with both bounded only
/// by the box cap.
#[test]
fn a_book_past_the_float_work_total_through_its_clearances_is_refused_by_name() {
    let mut cleared = block();
    cleared.clear = Clear::Left;
    let mut children: Vec<BoxNode> = (0..1_000)
        .map(|_| float_box(Float::Left, 60.0, "x"))
        .collect();
    children.extend((0..14_000).map(|_| BoxNode::element(cleared.clone(), Vec::new())));
    let refusal = layout(
        &BoxNode::element(block(), children),
        &METRICS,
        &Options::new(100.0, 400.0),
        &Limits::DEFAULT,
    )
    .expect_err("a book past the float total");
    assert!(
        matches!(refusal, Refusal::TooMuchLayoutWork { .. }),
        "{refusal:?}"
    );
}

/// And it is not reached by a book that is merely long: the same thousand
/// figures spread over the forty spine items of the plan's own yardstick spend
/// a fraction of it.
///
/// A cap that a real book reaches is a cap that refuses real books, which is
/// the failure gap 18a's milestone 8 records in the other direction.
#[test]
fn an_illustrated_chapter_is_nowhere_near_the_float_work_total() {
    let mut children: Vec<BoxNode> = Vec::new();
    for _ in 0..25 {
        children.push(float_box(Float::Left, 40.0, "x"));
        children.push(para("aa bb cc dd ee ff gg hh ii jj kk ll mm nn oo pp"));
    }
    let mut budget = Budget::new(&Limits::DEFAULT);
    layout_with(
        &BoxNode::element(block(), children),
        &METRICS,
        &Options::new(300.0, 400.0),
        &Limits::DEFAULT,
        &mut budget,
    )
    .expect("a chapter with a figure every other paragraph");
    assert!(
        budget.layout() * 100 < Limits::DEFAULT.max_layout_work,
        "a chapter with 25 figures spent {} of {}",
        budget.layout(),
        Limits::DEFAULT.max_layout_work
    );
}

/// A page with no area is refused by name rather than paginated for ever.
#[test]
fn a_page_with_no_room_is_refused_by_name() {
    for (width, height) in [(0.0, 100.0), (100.0, 0.0), (f64::NAN, 100.0)] {
        let refusal = layout(
            &para("a"),
            &METRICS,
            &Options::new(width, height),
            &Limits::DEFAULT,
        )
        .expect_err("a page with no area");
        assert!(matches!(refusal, Refusal::PageTooSmall { .. }));
    }
}

/// A book with nothing in it is one empty page rather than none.
#[test]
fn an_empty_tree_is_one_empty_page() {
    let laid = run(&BoxNode::element(block(), Vec::new()), 200.0, 400.0);
    assert_eq!(laid.pages.len(), 1);
    assert!(laid.pages[0].runs.is_empty());
}

/// The same tree twice is the same layout — ruling 4, on the one thing here
/// that could have been ordered by a hash map.
#[test]
fn laying_the_same_tree_out_twice_agrees() {
    let mut style = block();
    style.float = Float::Left;
    style.clear = Clear::Left;
    let tree = BoxNode::element(
        block(),
        vec![
            BoxNode::element(style, vec![text("a")]),
            para("bbbb cccc dddd"),
        ],
    );
    let first = run(&tree, 100.0, 40.0);
    let second = run(&tree, 100.0, 40.0);
    assert_eq!(first.warnings, second.warnings);
    assert_eq!(first.text(), second.text());
    assert_eq!(
        first.pages.iter().map(|p| p.runs.len()).collect::<Vec<_>>(),
        second
            .pages
            .iter()
            .map(|p| p.runs.len())
            .collect::<Vec<_>>()
    );
}

/// A `Content::Text` directly on a block is the same as one wrapped in an
/// inline, which is what keeps the caller from having to build a wrapper.
#[test]
fn text_directly_on_a_block_lays_out() {
    let laid = run(&BoxNode::text(block(), "hello"), 200.0, 400.0);
    assert_eq!(page_text(&laid, 0), "hello");
}

/// A box background reaches the page and covers the lines inside it.
#[test]
fn a_background_covers_the_lines_it_holds() {
    let mut style = block();
    style.background_color = Color {
        r: 9,
        g: 8,
        b: 7,
        a: 255,
    };
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(style, vec![text("aaaa bbbb")])],
    );
    let laid = run(&tree, 60.0, 400.0);
    let fragment = &laid.pages[0].boxes[0];
    assert_eq!(fragment.y, 0.0);
    assert_eq!(fragment.height, 24.0);
    assert_eq!(fragment.background.r, 9);
}

/// `padding` is inside the border box and pushes the content in.
#[test]
fn padding_moves_the_content_and_not_the_box() {
    let mut style = block();
    style.padding = Sides::all(LengthPercentage::Px(10.0));
    style.background_color = Color {
        r: 1,
        g: 1,
        b: 1,
        a: 255,
    };
    let tree = BoxNode::element(block(), vec![BoxNode::element(style, vec![text("a")])]);
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(laid.pages[0].boxes[0].x, 0.0);
    assert_eq!(laid.pages[0].boxes[0].width, 200.0);
    assert_eq!(laid.pages[0].runs[0].x, 10.0);
    assert_eq!(baselines(&laid, 0), vec![19.0]);
}

/// `Sides::get` is exercised on all four edges, so a build that read the top
/// for the bottom fails.
#[test]
fn each_edge_is_its_own() {
    let mut style = block();
    style.margin = Sides {
        top: px(1.0),
        right: px(2.0),
        bottom: px(4.0),
        left: px(8.0),
    };
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(style, vec![text("a")]), para("b")],
    );
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(laid.pages[0].runs[0].x, 8.0);
    // 1 of top margin, 9 of ascent; then 12 of line, 4 of bottom margin, 9.
    assert_eq!(baselines(&laid, 0), vec![10.0, 26.0]);
    assert_eq!(
        laid.pages[0].runs[0].width + 8.0,
        10.0 + 8.0,
        "the left margin moved the run and the right margin did not"
    );
    let _ = Side::Right;
    assert!(matches!(Content::Text(String::new()), Content::Text(_)));
}

// ---- CSS 2.2 §17, tables ----------------------------------------------------
//
// Milestone 11. Every number below is arithmetic a reader can check at the
// file's own metrics: a character is as wide as the font is tall, so "abc" at
// ten points is thirty points of max-content and, being one word, thirty of
// min-content too.

fn styled(display: Display) -> ComputedStyle {
    let mut style = base();
    style.display = display;
    style
}

fn table_of(children: Vec<BoxNode>) -> BoxNode {
    BoxNode::element(styled(Display::Table), children)
}

fn row_of(cells: Vec<BoxNode>) -> BoxNode {
    BoxNode::element(styled(Display::TableRow), cells)
}

fn cell_of(body: &str) -> BoxNode {
    BoxNode::element(styled(Display::TableCell), vec![text(body)])
}

fn group_of(display: Display, rows: Vec<BoxNode>) -> BoxNode {
    BoxNode::element(styled(display), rows)
}

/// A whitespace-only anonymous inline box, which is what a producer's newline
/// between two tags becomes.
fn gap() -> BoxNode {
    text("\n  ")
}

/// The `x` of every text run on a page, in the order the runs read.
fn xs(laid: &Layout, page: usize) -> Vec<f64> {
    laid.pages[page].runs.iter().map(|run| run.x).collect()
}

fn close(left: f64, right: f64) -> bool {
    (left - right).abs() < 1e-9
}

/// **A cell set at its own max-content width keeps its line** (§17.5.2.2).
///
/// The cell's max-content width is its trial line's runs, each measured
/// whole, and the line filler sums the same advances from one break
/// opportunity to the next; the two sums, taken in another order, can differ
/// by a rounding error. At a tenth of a point an advance, `abcd efg` summed
/// whole falls a rounding error short of `abcd ` and `efg` summed apart, and
/// the cell broke its line at the width measured for it. A line that fits to
/// within `flow.rs`'s `EPSILON` fits, so it is one line.
#[test]
fn a_cell_at_its_max_content_width_keeps_its_line_past_a_rounding_error() {
    const TENTH: FixedPitch = FixedPitch {
        advance: 0.01,
        ..METRICS
    };
    let tree = table_of(vec![row_of(vec![cell_of("abcd efg"), cell_of("x")])]);
    let laid = layout(&tree, &TENTH, &Options::new(200.0, 400.0), &Limits::DEFAULT)
        .expect("the fixture is under every cap");
    let runs: Vec<(&str, f64)> = laid.pages[0]
        .runs
        .iter()
        .filter(|run| !run.generated && run.text.trim() != "x")
        .map(|run| (run.text.as_str(), run.y))
        .collect();
    assert!(
        !runs.is_empty() && runs.iter().all(|(_, y)| *y == runs[0].1),
        "the cell broke its line: {runs:?}"
    );
}

/// A box that shrinks to fit a table is as wide as the table, whose last
/// column has a padding no text reaches: the table is laid out in the width it
/// measured, so its lines stay whole and nothing runs past it.
#[test]
fn a_box_that_shrinks_to_fit_a_table_is_as_wide_as_the_table() {
    let mut padded = styled(Display::TableCell);
    padded.padding = Sides::all(LengthPercentage::Px(5.0));
    let padded = || BoxNode::element(padded.clone(), vec![text("ab cd")]);
    let white = Color {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };
    let mut floated = styled(Display::Table);
    floated.float = Float::Left;
    floated.background_color = white;
    let table =
        |style: ComputedStyle| BoxNode::element(style, vec![row_of(vec![padded(), padded()])]);
    let laid = run(
        &BoxNode::element(block(), vec![table(floated)]),
        400.0,
        400.0,
    );
    // Two columns of five characters and ten of padding.
    assert_eq!(laid.pages[0].boxes[0].width, 120.0);
    let lines = |laid: &Layout| -> Vec<(String, f64, f64)> {
        let runs = laid.pages[0].runs.iter();
        runs.map(|run| (run.text.clone(), run.x, run.y)).collect()
    };
    let whole = |x: f64| ("ab cd".to_owned(), x, 5.0 + 9.0);
    assert_eq!(lines(&laid), [whole(5.0), whole(65.0)]);
    assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);

    // And so is the column of a table that holds one.
    let nested = table_of(vec![row_of(vec![
        BoxNode::element(
            styled(Display::TableCell),
            vec![table(styled(Display::Table))],
        ),
        cell_of("e"),
    ])]);
    let laid = run(&nested, 400.0, 400.0);
    assert_eq!(
        lines(&laid),
        [whole(5.0), whole(65.0), ("e".to_owned(), 120.0, 14.0)]
    );
}

// ---- §17.2.1, the anonymous table objects ----------------------------------

/// Step 1: a `table-column` box's children generate nothing.
///
/// Two consequences and both are asserted: the step is counted, **and** the
/// text inside the `<col>` does not reach the page. A test for the counter
/// alone would pass on a build that counted it and set the text anyway.
#[test]
fn a_columns_children_generate_no_boxes() {
    let column = BoxNode::element(styled(Display::TableColumn), vec![text("lost")]);
    let tree = table_of(vec![column, row_of(vec![cell_of("kept")])]);
    let generated = table::generate(&tree).generated;
    assert_eq!(generated.count(table::Step::DropColumnChildren), 1);
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(laid.text(), "kept");
}

/// Step 2: a `table-column-group`'s child that is not a `table-column`
/// generates nothing.
///
/// **Not step 1 under another name.** Step 1 is about a column's children and
/// this is about a column group's non-column children, and the fixture keeps
/// them apart by having no `table-column` in it at all — so a build with only
/// step 1 sets the `<div>`'s text.
#[test]
fn a_column_groups_non_column_child_generates_no_box() {
    let group = BoxNode::element(
        styled(Display::TableColumnGroup),
        vec![BoxNode::element(block(), vec![text("lost")])],
    );
    let tree = table_of(vec![group, row_of(vec![cell_of("kept")])]);
    let built = table::generate(&tree);
    assert_eq!(
        built
            .generated
            .count(table::Step::DropNonColumnFromColumnGroup),
        1
    );
    assert_eq!(built.generated.count(table::Step::DropColumnChildren), 0);
    // The second consequence, and the one a counter alone would miss: the
    // `<div>` did not become a **column**. A build that took every child of a
    // column group for a column would give the table a column described by a
    // box that is not one, and §17.5.2.1 would read its `width`.
    assert_eq!(
        built.columns.len(),
        1,
        "the stray child became a column: {:?}",
        built.columns.len()
    );
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(laid.text(), "kept");
}

/// Step 3: the newline a producer writes between `</tr>` and `<tr>` is not a
/// cell.
///
/// The second consequence is the one that matters: without this step the table
/// has an extra anonymous row in it, so the fixture asserts the **number of
/// rows** as well as the counter.
#[test]
fn whitespace_between_two_rows_is_not_a_row_of_its_own() {
    let tree = table_of(vec![
        gap(),
        row_of(vec![cell_of("a")]),
        gap(),
        row_of(vec![cell_of("b")]),
        gap(),
    ]);
    let tree_box = table::generate(&tree);
    assert_eq!(
        tree_box
            .generated
            .count(table::Step::DropWhitespaceInContainer),
        3
    );
    assert_eq!(tree_box.generated.count(table::Step::RowForTableChild), 0);
    assert_eq!(tree_box.visual_rows().len(), 2);
    // **And the *"if any"* half of rule 3**, which is a separate clause and a
    // separate defect: a whitespace-only child with no sibling on either side
    // is removed too. A build that required a neighbour on both sides gives a
    // table of nothing but indentation one empty row, which is a table with a
    // blank line in it.
    let only = table_of(vec![gap()]);
    assert!(table::generate(&only).visual_rows().is_empty());
}

/// Step 4: white space between two internal table siblings, in a parent that
/// is not a table at all.
///
/// Step 3's parent is a tabular container and this one's is the `<div>` step 9
/// is about, which is why they are two rules. A build with only step 3 ends the
/// misparented run at the newline and wraps the two cells in **two** anonymous
/// tables, side by side, which looks like a table.
#[test]
fn whitespace_between_two_misparented_cells_does_not_end_the_run() {
    let children = vec![cell_of("a"), gap(), cell_of("b")];
    assert!(table::is_whitespace_between_table_boxes(&children, 1));
    assert_eq!(table::misparented_run(&children, 0), 3);
    // And it is genuinely about white space: a paragraph there ends the run.
    let broken = vec![cell_of("a"), para("x"), cell_of("b")];
    assert!(!table::is_whitespace_between_table_boxes(&broken, 1));
    assert_eq!(table::misparented_run(&broken, 0), 1);
}

/// Step 5: a table's child that is not a proper table child is wrapped in an
/// anonymous row holding an anonymous cell.
#[test]
fn a_tables_stray_child_gets_an_anonymous_row() {
    let tree = table_of(vec![para("stray"), row_of(vec![cell_of("real")])]);
    let generated = table::generate(&tree).generated;
    assert_eq!(generated.count(table::Step::RowForTableChild), 1);
    assert_eq!(generated.count(table::Step::CellForRowChild), 1);
    let laid = run(&tree, 200.0, 400.0);
    // Two rows, one under the other, and the stray text is not lost.
    assert_eq!(laid.text(), "strayreal");
    // A line box is twelve points and its baseline is one of leading plus
    // eight of ascent.
    assert_eq!(baselines(&laid, 0), vec![9.0, 21.0]);
}

/// Step 6: a row group's child that is not a row is wrapped in an anonymous
/// row.
///
/// **Not step 5.** The parent here is a `<tbody>`, and the fixture has a real
/// row group in it so a build with only step 5 leaves the paragraph unwrapped
/// and loses it.
#[test]
fn a_row_groups_stray_child_gets_an_anonymous_row() {
    let group = group_of(
        Display::TableRowGroup,
        vec![para("stray"), row_of(vec![cell_of("real")])],
    );
    let tree = table_of(vec![group]);
    let generated = table::generate(&tree).generated;
    assert_eq!(generated.count(table::Step::RowForRowGroupChild), 1);
    assert_eq!(generated.count(table::Step::RowForTableChild), 0);
    assert_eq!(run(&tree, 200.0, 400.0).text(), "strayreal");
}

/// Step 7: a row's child that is not a cell is wrapped in an anonymous cell.
///
/// A `<div>` between two `<td>`s is what a producer writes, and without this
/// step it generates no box at all — a lost paragraph, which is the failure
/// text conservation exists to name.
#[test]
fn a_rows_stray_child_gets_an_anonymous_cell() {
    let row = row_of(vec![cell_of("a"), para("stray"), cell_of("b")]);
    let tree = table_of(vec![row]);
    let generated = table::generate(&tree).generated;
    assert_eq!(generated.count(table::Step::CellForRowChild), 1);
    let laid = run(&tree, 300.0, 400.0);
    assert_eq!(laid.text(), "astrayb");
    // Three cells side by side, which is what says the stray became a *cell*
    // and not a row.
    assert_eq!(baselines(&laid, 0), vec![9.0, 9.0, 9.0]);
}

/// Step 8: **the `<tbody>` a real book leaves out.**
///
/// XHTML has no tree-construction stage, so a `<table>` of bare `<tr>`s arrives
/// with no row group at all. Consecutive bare rows share **one** anonymous
/// group rather than getting one each, which is the half of this step a build
/// gets wrong without noticing: one group per row lays the table out
/// identically and every `<tfoot>` after it is then in the wrong place.
#[test]
fn a_table_of_bare_rows_gets_the_row_group_the_book_left_out() {
    let tree = table_of(vec![
        row_of(vec![cell_of("a")]),
        row_of(vec![cell_of("b")]),
        row_of(vec![cell_of("c")]),
    ]);
    let generated = table::generate(&tree);
    assert_eq!(generated.generated.count(table::Step::GroupForBareRows), 1);
    assert_eq!(generated.groups.len(), 1);
    assert_eq!(generated.groups[0].rows.len(), 3);
    assert!(generated.groups[0].node.is_none());
}

/// Step 9: an internal table box whose parent is not a table.
///
/// It is [`table::misparented_run`] rather than one of [`table::generate`]'s
/// steps because its input is a block container's child list, and a counter for
/// it inside `Generated` could never be bumped. Both consequences are asserted:
/// the run is found, and the two cells end up **side by side**, which only
/// happens if an anonymous table was generated around them.
#[test]
fn a_stray_cell_outside_a_table_gets_an_anonymous_table() {
    let tree = BoxNode::element(block(), vec![cell_of("a"), cell_of("b"), para("after")]);
    let children = match &tree.content {
        Content::Children(children) => children,
        _ => unreachable!(),
    };
    assert_eq!(table::misparented_run(children, 0), 2);
    let laid = run(&tree, 300.0, 400.0);
    assert_eq!(laid.text(), "abafter");
    let baselines = baselines(&laid, 0);
    assert_eq!(
        baselines[0], baselines[1],
        "the two stray cells are on one row, so an anonymous table wrapped them"
    );
    assert!(
        baselines[2] > baselines[1],
        "and the paragraph after them is not in it"
    );
}

/// The same for a block that has nothing in it but internal table boxes, as a
/// `table` has not that a book's style makes a block: they are the rows of a
/// table and not the words of a line.
#[test]
fn a_block_of_nothing_but_rows_gets_an_anonymous_table() {
    let rows = vec![
        row_of(vec![cell_of("a"), cell_of("b")]),
        row_of(vec![cell_of("c"), cell_of("d")]),
    ];
    let laid = run(&BoxNode::element(block(), rows), 300.0, 400.0);
    assert_eq!(laid.text(), "abcd");
    let runs = &laid.pages[0].runs;
    let [a, b, c, d] = [&runs[0], &runs[1], &runs[2], &runs[3]];
    assert_eq!([a.y, c.y], [b.y, d.y], "two cells to a row");
    assert_eq!([a.x, b.x], [c.x, d.x], "and two to a column");
    assert!(a.y < c.y && a.x < b.x);
}

/// The eight steps [`table::generate`] performs are the eight [`table::Step`]
/// names, and a ninth added without a place in the order fails here.
#[test]
fn the_generation_steps_are_a_sequence() {
    assert_eq!(table::Step::ALL.len(), 8);
    let mut sorted = table::Step::ALL.to_vec();
    sorted.sort_unstable();
    assert_eq!(
        sorted.as_slice(),
        table::Step::ALL.as_slice(),
        "the array is not in the order the variants declare"
    );
    let tree = table_of(vec![row_of(vec![cell_of("a")])]);
    assert_eq!(
        table::generate(&tree).generated.fired(),
        vec![table::Step::GroupForBareRows],
        "an ordinary table of bare rows needs exactly one step"
    );
}

// ---- §17.5, the grid, colspan and rowspan ----------------------------------

/// `colspan` takes the slots it says, and the cells after it start past them.
#[test]
fn a_colspan_takes_the_slots_it_says() {
    // A stated width, because an `auto` table shrinks to its content
    // (§17.5.2.2) and five one-character cells would make every column ten
    // points wide — a fixture whose numbers are about the text rather than
    // about the grid.
    let mut style = styled(Display::Table);
    style.width = Size::Length(LengthPercentage::Px(300.0));
    let tree = BoxNode::element(
        style,
        vec![
            row_of(vec![cell_of("a").with_span(2, 1), cell_of("b")]),
            row_of(vec![cell_of("c"), cell_of("d"), cell_of("e")]),
        ],
    );
    let laid = run(&tree, 300.0, 400.0);
    let x = xs(&laid, 0);
    assert_eq!(x.len(), 5);
    // Three equal columns of a hundred points: the spanning cell is at zero and
    // the one after it is at two hundred.
    assert!(close(x[0], 0.0) && close(x[1], 200.0), "{x:?}");
    assert!(
        close(x[2], 0.0) && close(x[3], 100.0) && close(x[4], 200.0),
        "{x:?}"
    );
}

/// `rowspan` occupies the slot below, so the next row's first cell starts one
/// column to the right.
#[test]
fn a_rowspan_pushes_the_next_rows_cells_right() {
    let tree = table_of(vec![
        row_of(vec![cell_of("a").with_span(1, 2), cell_of("b")]),
        row_of(vec![cell_of("c")]),
    ]);
    let laid = run(&tree, 200.0, 400.0);
    let x = xs(&laid, 0);
    assert!(close(x[0], 0.0) && x[1] > x[0], "{x:?}");
    assert!(
        close(x[2], x[1]),
        "the second row's only cell is under `b` and not under `a`: {x:?}"
    );
}

/// `rowspan="0"` is HTML's *"to the end of this row group"*, which is the one
/// place zero is a value and not a mistake.
#[test]
fn a_rowspan_of_zero_reaches_the_end_of_its_row_group() {
    let tree = table_of(vec![group_of(
        Display::TableRowGroup,
        vec![
            row_of(vec![cell_of("a").with_span(1, 0), cell_of("b")]),
            row_of(vec![cell_of("c")]),
            row_of(vec![cell_of("d")]),
        ],
    )]);
    let laid = run(&tree, 200.0, 400.0);
    let x = xs(&laid, 0);
    assert!(
        close(x[2], x[1]) && close(x[3], x[1]) && x[1] > x[0],
        "both later rows are beside the spanning cell: {x:?}"
    );
    assert!(
        laid.warnings.is_empty(),
        "a span to the end of the group is not a clamp: {:?}",
        laid.warnings
    );
}

/// A `rowspan` past the last row of its row group is clamped **to the group**
/// and says so — CSS 2.2 §17.5's own rule, and not "to the table".
#[test]
fn a_rowspan_past_its_row_group_is_clamped_and_says_so() {
    let tree = table_of(vec![
        group_of(
            Display::TableRowGroup,
            vec![row_of(vec![cell_of("a").with_span(1, 4), cell_of("b")])],
        ),
        group_of(Display::TableRowGroup, vec![row_of(vec![cell_of("c")])]),
    ]);
    let laid = run(&tree, 200.0, 400.0);
    assert!(
        laid.warnings
            .iter()
            .any(|(warning, _)| *warning == Warning::RowspanPastTheRowGroup),
        "{:?}",
        laid.warnings
    );
    let x = xs(&laid, 0);
    assert!(
        close(x[2], x[0]),
        "the second group's row starts at the left edge, so the span stopped at \
         its own group: {x:?}"
    );
}

// ---- §17.5.2.2, the automatic algorithm, which is two passes ---------------

/// **The whole of this milestone's width claim, and it is about the algorithm
/// rather than about a table that came out looking plausible.**
///
/// §17.5.2.2 computes a minimum and a maximum content width per column
/// *first*, and distributes the table's width over them *second*. A one-pass
/// approximation that gives each column a share of the available width in
/// proportion to its content is a perfectly ordinary thing to write, and it
/// agrees with this everywhere except where a column's minimum is greater than
/// its proportional share.
///
/// So the fixture is one where they differ: column B is one unbreakable word of
/// fifty points and column A is nine short ones. The one-pass answer gives B
/// twenty-five points — **below its own minimum**, which is a table whose text
/// overflows its cell — and the two-pass answer gives it fifty.
#[test]
fn the_automatic_algorithm_is_two_pass_and_a_one_pass_answer_differs() {
    let cells = [
        table::CellWidths {
            left: 0,
            columns: 1,
            min: 10.0,
            max: 170.0,
            specified: None,
        },
        table::CellWidths {
            left: 1,
            columns: 1,
            min: 50.0,
            max: 50.0,
            specified: None,
        },
    ];
    // The first pass, asserted on its own. It is a value and not an
    // intermediate a debugger could see, which is what makes this an assertion.
    let constraints = table::constraints(2, &cells, &[None, None]);
    assert_eq!(constraints.min, vec![10.0, 50.0]);
    assert_eq!(constraints.max, vec![170.0, 50.0]);
    assert_eq!(constraints.total_min(), 60.0);
    assert_eq!(constraints.total_max(), 220.0);

    // The second pass.
    let widths = table::distribute(&constraints, 110.0);
    assert_eq!(widths, vec![60.0, 50.0]);

    // And the one-pass answer, computed here so the difference is a number in
    // this file rather than a claim in a comment.
    let one_pass: Vec<f64> = cells
        .iter()
        .map(|cell| 110.0 * cell.max / constraints.total_max())
        .collect();
    assert_eq!(one_pass, vec![85.0, 25.0]);
    assert!(
        one_pass[1] < constraints.min[1],
        "the fixture does not distinguish the two algorithms"
    );
    assert_ne!(widths, one_pass);
}

/// And the same table, laid out, so the algorithm reaches the page.
#[test]
fn the_two_pass_widths_are_the_widths_the_cells_get() {
    let mut painted = styled(Display::TableCell);
    painted.background_color = Color {
        r: 1,
        g: 2,
        b: 3,
        a: 255,
    };
    let wide = BoxNode::element(painted.clone(), vec![text("a a a a a a a a a")]);
    let narrow = BoxNode::element(painted, vec![text("bbbbb")]);
    let tree = table_of(vec![row_of(vec![wide, narrow])]);
    let laid = run(&tree, 110.0, 400.0);
    let boxes = &laid.pages[0].boxes;
    assert_eq!(boxes.len(), 2);
    assert!(close(boxes[0].width, 60.0), "{:?}", boxes[0]);
    assert!(close(boxes[1].width, 50.0), "{:?}", boxes[1]);
    assert!(close(boxes[1].x, 60.0), "{:?}", boxes[1]);
}

/// §17.5.2.2 applies a spanning cell **after** every single-column one, and
/// the order is the algorithm rather than a convenience.
///
/// A spanning cell met first pushes its whole minimum into the columns it
/// touches, and the single-column cells that follow cannot take it back — so
/// the table is wider than it needs to be, which looks like a table.
#[test]
fn a_spanning_cell_raises_its_columns_after_the_single_ones() {
    let cells = [
        table::CellWidths {
            left: 0,
            columns: 2,
            min: 100.0,
            max: 100.0,
            specified: None,
        },
        table::CellWidths {
            left: 0,
            columns: 1,
            min: 80.0,
            max: 80.0,
            specified: None,
        },
        table::CellWidths {
            left: 1,
            columns: 1,
            min: 10.0,
            max: 10.0,
            specified: None,
        },
    ];
    let constraints = table::constraints(2, &cells, &[None, None]);
    // The single-column cells already sum to ninety, so the spanning cell needs
    // ten more and not a hundred.
    assert_eq!(constraints.total_min(), 100.0);
    assert!(
        constraints.min[0] > 80.0 && constraints.min[1] > 10.0,
        "the deficit went to both columns: {constraints:?}"
    );
}

/// §17.5.2.2's `auto` width: a table narrower than its containing block takes
/// its own maximum and does not fill the page.
#[test]
fn an_auto_width_table_takes_its_maximum_and_not_the_measure() {
    let constraints = table::Constraints {
        min: vec![10.0, 10.0],
        max: vec![40.0, 40.0],
    };
    assert_eq!(table::automatic_width(&constraints, 400.0, 0.0), 80.0);
    // And one wider than the measure takes the measure, down to its minimum.
    assert_eq!(table::automatic_width(&constraints, 50.0, 0.0), 50.0);
    let wide = table::Constraints {
        min: vec![100.0, 100.0],
        max: vec![400.0, 400.0],
    };
    assert_eq!(
        table::automatic_width(&wide, 50.0, 0.0),
        200.0,
        "a table cannot be narrower than the sum of its minimums"
    );
}

// ---- §17.5.2.1, the fixed algorithm ----------------------------------------

/// §17.5.2.1's own first sentence: **`width: auto` means use the automatic
/// algorithm**, whatever `table-layout` says.
///
/// The two answers differ here by construction: the fixed algorithm would
/// divide two hundred points into two columns of a hundred, and the automatic
/// one gives the wide column its content and the narrow one its own.
#[test]
fn table_layout_fixed_with_an_auto_width_uses_the_automatic_algorithm() {
    let mut style = styled(Display::Table);
    style.table_layout = tinker_pdf_css::property::TableLayout::Fixed;
    let tree = BoxNode::element(
        style,
        vec![row_of(vec![cell_of("a a a a a a a a a"), cell_of("bbbbb")])],
    );
    let laid = run(&tree, 110.0, 400.0);
    let x = xs(&laid, 0);
    // The wide cell wraps into several lines and the narrow one is the last
    // run, at the second column's left edge: sixty under the automatic
    // algorithm and fifty-five under the fixed one's even division.
    assert!(
        close(*x.last().expect("a run"), 60.0),
        "an auto-width table took the fixed algorithm's even columns: {x:?}"
    );
}

/// And with a stated width it is the fixed algorithm, which reads the **first
/// row** and nothing else.
///
/// **The obvious fixture cannot fail**, and the injection matrix is what said
/// so. Putting a stated width on the *same* column in both rows makes the two
/// builds agree by accident: the first row is walked first either way, and
/// §17.5.2.1's *"a column already given a width keeps it"* then discards the
/// second row's. So the second row states a width on a column the first row
/// left `auto`, which is the only arrangement in which the two answers differ —
/// first row only gives the auto column all 160 points that are left, and
/// every row gives it 150 and shares the surplus.
#[test]
fn the_fixed_algorithm_reads_the_first_row_and_ignores_the_rest() {
    let mut style = styled(Display::Table);
    style.table_layout = tinker_pdf_css::property::TableLayout::Fixed;
    style.width = Size::Length(LengthPercentage::Px(200.0));
    let mut first = styled(Display::TableCell);
    first.width = Size::Length(LengthPercentage::Px(40.0));
    let mut second = styled(Display::TableCell);
    second.width = Size::Length(LengthPercentage::Px(150.0));
    let tree = BoxNode::element(
        style,
        vec![
            row_of(vec![BoxNode::element(first, vec![text("a")]), cell_of("b")]),
            row_of(vec![
                cell_of("c"),
                BoxNode::element(second, vec![text("d")]),
            ]),
        ],
    );
    let laid = run(&tree, 300.0, 400.0);
    let x = xs(&laid, 0);
    assert!(
        close(x[1], 40.0),
        "the first row's forty-point cell set the first column: {x:?}"
    );
    assert!(
        close(x[2], 0.0) && close(x[3], 40.0),
        "the second row's hundred-and-fifty-point cell changed nothing: {x:?}"
    );
}

/// A `<col>`'s width beats a first-row cell's, which is the order §17.5.2.1
/// states its three sources in.
#[test]
fn a_columns_width_beats_the_first_rows_cell() {
    let declared = [Some(30.0), None];
    let first = [table::CellWidths {
        left: 0,
        columns: 1,
        min: 0.0,
        max: 0.0,
        specified: Some(90.0),
    }];
    assert_eq!(table::fixed(2, &declared, &first, 100.0), vec![30.0, 70.0]);
    // And with no column box the cell decides, which is what says the
    // assertion above is about the order and not about the number.
    assert_eq!(
        table::fixed(2, &[None, None], &first, 100.0),
        vec![90.0, 10.0]
    );
}

// ---- §17.6.1, the separated border model -----------------------------------

/// `border-spacing` goes between every pair of cells **and** at the four
/// edges, which is the half a build leaves out.
#[test]
fn border_spacing_is_between_the_cells_and_at_the_edges() {
    let mut style = styled(Display::Table);
    style.table_layout = tinker_pdf_css::property::TableLayout::Fixed;
    style.width = Size::Length(LengthPercentage::Px(200.0));
    style.border_spacing = tinker_pdf_css::property::BorderSpacing {
        horizontal: 6.0,
        vertical: 0.0,
    };
    let tree = BoxNode::element(style, vec![row_of(vec![cell_of("a"), cell_of("b")])]);
    let laid = run(&tree, 300.0, 400.0);
    let x = xs(&laid, 0);
    // 200 less three gaps of six is 182, so each column is 91.
    assert!(close(x[0], 6.0), "the left edge has a gap too: {x:?}");
    assert!(close(x[1], 103.0), "{x:?}");
}

/// It takes **two** lengths and they are two directions.
///
/// A build that kept one number is right about every fixture written with one
/// value and wrong about every book that writes two.
#[test]
fn border_spacing_is_two_directions() {
    let mut style = styled(Display::Table);
    style.border_spacing = tinker_pdf_css::property::BorderSpacing {
        horizontal: 0.0,
        vertical: 20.0,
    };
    let tree = BoxNode::element(
        style,
        vec![
            row_of(vec![cell_of("a"), cell_of("b")]),
            row_of(vec![cell_of("c"), cell_of("d")]),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(
        xs(&laid, 0)[1],
        10.0,
        "the horizontal spacing is zero, so the second column starts where the \
         first one's ten points of text end"
    );
    let baselines = baselines(&laid, 0);
    // 20 of spacing, 1 of leading, 8 of ascent; then 12 of line, 20 of
    // spacing, 9.
    assert_eq!(baselines, vec![29.0, 29.0, 61.0, 61.0]);
}

// ---- §17.6.2.1, the five ordered rules -------------------------------------

fn edge(style: BorderStyle, width: f64, origin: table::Origin) -> table::Edge {
    table::Edge {
        style,
        width,
        color: Color::BLACK,
        origin,
    }
}

/// Rule 1: `hidden` beats everything, **including a wider border**.
///
/// It is the only rule that can make a border disappear, and it has to be first
/// for exactly that reason: reached after rule 3 the wide solid border has
/// already won and the author's `border-style: hidden` draws a line.
#[test]
fn a_hidden_border_beats_a_wider_one() {
    let won = table::resolve(
        edge(BorderStyle::Hidden, 1.0, table::Origin::Row),
        edge(BorderStyle::Solid, 8.0, table::Origin::Cell),
    );
    assert_eq!(won.style, BorderStyle::Hidden);
    assert_eq!(won.used_width(), 0.0);
    // Both ways round, because the two arguments are not symmetric anywhere
    // else in this function.
    let other = table::resolve(
        edge(BorderStyle::Solid, 8.0, table::Origin::Cell),
        edge(BorderStyle::Hidden, 1.0, table::Origin::Row),
    );
    assert_eq!(other.style, BorderStyle::Hidden);
}

/// Rule 2: `none` has the lowest priority, **including against a narrower
/// border**.
///
/// Written as its own arm and not left to rule 3, because a `border-style: none`
/// with a stated `border-width` is a real declaration and would win on width.
#[test]
fn a_none_border_loses_to_a_narrower_one() {
    let won = table::resolve(
        edge(BorderStyle::None, 8.0, table::Origin::Cell),
        edge(BorderStyle::Solid, 1.0, table::Origin::Table),
    );
    assert_eq!(won.style, BorderStyle::Solid);
    assert_eq!(won.width, 1.0);
    assert_eq!(
        table::resolve(
            edge(BorderStyle::None, 8.0, table::Origin::Cell),
            edge(BorderStyle::None, 1.0, table::Origin::Table),
        )
        .used_width(),
        0.0
    );
}

/// Rule 3: at different widths the wider wins, whatever the style order and
/// whatever the box says.
#[test]
fn the_wider_border_wins() {
    let won = table::resolve(
        // A `double`, which outranks `solid` at rule 4, and on a cell, which
        // outranks a table at rule 5 — so only rule 3 can decide this.
        edge(BorderStyle::Double, 1.0, table::Origin::Cell),
        edge(BorderStyle::Solid, 4.0, table::Origin::Table),
    );
    assert_eq!(won.style, BorderStyle::Solid);
    assert_eq!(won.width, 4.0);
}

/// Rule 4: at equal widths the style order decides, and it is the
/// specification's order rather than alphabetical or declaration order.
#[test]
fn at_equal_widths_the_style_order_decides() {
    // `double` over `solid`, and the `solid` is on the cell so rule 5 would
    // decide the other way.
    let won = table::resolve(
        edge(BorderStyle::Double, 2.0, table::Origin::Table),
        edge(BorderStyle::Solid, 2.0, table::Origin::Cell),
    );
    assert_eq!(won.style, BorderStyle::Double);
    // And the whole of the order this build's `BorderStyle` can express.
    for (better, worse) in [
        (BorderStyle::Double, BorderStyle::Solid),
        (BorderStyle::Solid, BorderStyle::Dashed),
        (BorderStyle::Dashed, BorderStyle::Dotted),
    ] {
        assert_eq!(
            table::resolve(
                edge(worse, 2.0, table::Origin::Cell),
                edge(better, 2.0, table::Origin::Table),
            )
            .style,
            better,
            "{better:?} does not beat {worse:?}"
        );
    }
}

/// Rule 5: at equal widths and equal styles the box decides, cell first and
/// table last.
#[test]
fn at_equal_widths_and_styles_the_box_decides() {
    let order = [
        table::Origin::Table,
        table::Origin::ColumnGroup,
        table::Origin::Column,
        table::Origin::RowGroup,
        table::Origin::Row,
        table::Origin::Cell,
    ];
    for window in order.windows(2) {
        let (worse, better) = (window[0], window[1]);
        let won = table::resolve(
            edge(BorderStyle::Solid, 2.0, worse),
            edge(BorderStyle::Solid, 2.0, better),
        );
        assert_eq!(won.origin, better, "{better:?} does not beat {worse:?}");
        let other = table::resolve(
            edge(BorderStyle::Solid, 2.0, better),
            edge(BorderStyle::Solid, 2.0, worse),
        );
        assert_eq!(other.origin, better, "and not in the other order either");
    }
}

/// The collapsing model ignores `border-spacing`, §17.6.2's own first
/// sentence.
///
/// It is zeroed at [`crate::style::consume`] rather than at each reader, so a
/// build cannot forget it in one of the four places it is read.
#[test]
fn border_collapse_ignores_border_spacing() {
    let mut style = styled(Display::Table);
    style.border_collapse = tinker_pdf_css::property::BorderCollapse::Collapse;
    style.border_spacing = tinker_pdf_css::property::BorderSpacing {
        horizontal: 30.0,
        vertical: 30.0,
    };
    let tree = BoxNode::element(style, vec![row_of(vec![cell_of("a"), cell_of("b")])]);
    let laid = run(&tree, 200.0, 400.0);
    let x = xs(&laid, 0);
    // With the thirty points honoured the first cell would start at thirty and
    // the second at seventy.
    assert!(close(x[0], 0.0) && close(x[1], 10.0), "{x:?}");
}

/// A collapsed border is half a width on each side of an **inner** grid line
/// and the whole of it at an outer one.
#[test]
fn a_collapsed_border_is_shared_between_the_cells_beside_it() {
    let mut table_style = styled(Display::Table);
    table_style.border_collapse = tinker_pdf_css::property::BorderCollapse::Collapse;
    table_style.table_layout = tinker_pdf_css::property::TableLayout::Fixed;
    table_style.width = Size::Length(LengthPercentage::Px(200.0));
    let mut cell = styled(Display::TableCell);
    cell.border_style = Sides::all(BorderStyle::Solid);
    cell.border_width = Sides::all(4.0);
    let tree = BoxNode::element(
        table_style,
        vec![row_of(vec![
            BoxNode::element(cell.clone(), vec![text("a")]),
            BoxNode::element(cell, vec![text("b")]),
        ])],
    );
    let laid = run(&tree, 300.0, 400.0);
    let x = xs(&laid, 0);
    assert!(
        close(x[0], 4.0),
        "the table's outer edge keeps the whole width: {x:?}"
    );
    assert!(close(x[1], 102.0), "and the shared edge is halved: {x:?}");
}

/// A `hidden` border removes the line it collapsed with, on the page and not
/// only in [`table::resolve`].
///
/// §17.6.2.1's rule 1 is the only rule that can make a border *disappear*, and
/// [`table::Edge::used_width`] is the second half of it: a build that resolved
/// the conflict correctly and then drew the winner's stated width would draw
/// the border the author hid. Two halves, two places, and this is the fixture
/// for the second.
#[test]
fn a_hidden_border_leaves_no_ink_where_it_won() {
    let mut table_style = styled(Display::Table);
    table_style.border_collapse = tinker_pdf_css::property::BorderCollapse::Collapse;
    table_style.table_layout = tinker_pdf_css::property::TableLayout::Fixed;
    table_style.width = Size::Length(LengthPercentage::Px(200.0));
    let mut left = styled(Display::TableCell);
    left.border_style = Sides::all(BorderStyle::Solid);
    left.border_width = Sides::all(8.0);
    let mut right = styled(Display::TableCell);
    right.border_style = Sides::all(BorderStyle::Hidden);
    right.border_width = Sides::all(4.0);
    let tree = BoxNode::element(
        table_style,
        vec![row_of(vec![
            BoxNode::element(left, vec![text("a")]),
            BoxNode::element(right, vec![text("b")]),
        ])],
    );
    let laid = run(&tree, 300.0, 400.0);
    let x = xs(&laid, 0);
    assert!(
        close(x[1], 100.0),
        "the hidden border was drawn at the shared edge: {x:?}"
    );
    assert!(
        close(x[0], 8.0),
        "and the solid border on the table's own edge still is: {x:?}"
    );
}

/// The whole of §17.6.2's point: two adjacent one-point borders are **one**
/// line and not two.
#[test]
fn two_adjacent_borders_collapse_into_one() {
    let mut cell = styled(Display::TableCell);
    cell.border_style = Sides::all(BorderStyle::Solid);
    cell.border_width = Sides::all(2.0);
    let build = |collapse: bool| {
        let mut style = styled(Display::Table);
        style.table_layout = tinker_pdf_css::property::TableLayout::Fixed;
        style.width = Size::Length(LengthPercentage::Px(200.0));
        if collapse {
            style.border_collapse = tinker_pdf_css::property::BorderCollapse::Collapse;
        }
        let tree = BoxNode::element(
            style,
            vec![row_of(vec![
                BoxNode::element(cell.clone(), vec![text("a")]),
                BoxNode::element(cell.clone(), vec![text("b")]),
            ])],
        );
        xs(&run(&tree, 300.0, 400.0), 0)
    };
    let separated = build(false);
    let collapsed = build(true);
    assert!(close(separated[1], 102.0), "{separated:?}");
    assert!(close(collapsed[1], 101.0), "{collapsed:?}");
}

fn bordered(mut style: ComputedStyle, width: f64) -> ComputedStyle {
    style.border_width = Sides::all(width);
    style.border_style = Sides::all(BorderStyle::Solid);
    style
}

/// A table of the style whose borders are one.
fn collapsed(mut style: ComputedStyle, children: Vec<BoxNode>) -> BoxNode {
    style.border_collapse = BorderCollapse::Collapse;
    BoxNode::element(style, children)
}

/// Each box of the first page: where it is, how large, and how wide its borders are.
fn rules(laid: &Layout) -> Vec<([f64; 4], [f64; 4])> {
    let boxes = laid.pages[0].boxes.iter();
    boxes
        .map(|one| {
            let width = one.border_width;
            (
                [one.x, one.y, one.width, one.height],
                [width.top, width.right, width.bottom, width.left],
            )
        })
        .collect()
}

/// **A table whose borders are one draws its own once** (§17.6.2): it is on the grid's outer
/// lines, which are the cells' to draw, and the table's box has none and no padding.
///
/// Six points of the table's border win over the cells' two at the outer lines, and the
/// line between the cells is one point of each. The table is two hundred points wide with
/// all of it, and twelve of line and twice six high.
#[test]
fn a_collapsed_tables_own_border_is_on_its_outer_lines() {
    let mut style = bordered(styled(Display::Table), 6.0);
    style.table_layout = tinker_pdf_css::property::TableLayout::Fixed;
    style.width = Size::Length(LengthPercentage::Px(200.0));
    style.padding = Sides::all(LengthPercentage::Px(20.0));
    let cell = |body: &str| {
        let style = bordered(styled(Display::TableCell), 2.0);
        BoxNode::element(style, vec![text(body)])
    };
    let table = collapsed(style, vec![row_of(vec![cell("a"), cell("b")])]);
    let laid = run(
        &BoxNode::element(block(), vec![table, para("c")]),
        300.0,
        400.0,
    );
    assert_eq!(
        rules(&laid),
        [
            ([0.0, 0.0, 100.0, 24.0], [6.0, 1.0, 6.0, 6.0]),
            ([100.0, 0.0, 100.0, 24.0], [6.0, 6.0, 6.0, 1.0]),
        ]
    );
    assert_eq!(placed(&laid, "a"), (6.0, 6.0));
    assert_eq!(placed(&laid, "b"), (101.0, 6.0));
    assert_eq!(placed(&laid, "c"), (0.0, 24.0));
}

/// The table's border is its own box's where there is no cell to draw it.
#[test]
fn a_collapsed_table_without_a_cell_draws_its_own_border() {
    let mut style = bordered(styled(Display::Table), 6.0);
    style.padding = Sides::all(LengthPercentage::Px(4.0));
    let none = BoxNode::element(styled(Display::None), vec![cell_of("not there")]);
    for children in [
        Vec::new(),
        vec![gap(), row_of(Vec::new()), gap()],
        vec![
            BoxNode::element(styled(Display::TableColumn), Vec::new()),
            group_of(Display::TableRowGroup, vec![row_of(vec![gap(), none])]),
        ],
    ] {
        let laid = run(&collapsed(style.clone(), children), 300.0, 400.0);
        assert_eq!(rules(&laid), [([0.0, 0.0, 300.0, 20.0], [6.0; 4])]);
    }
}

/// Neither a row nor a row group draws a border: where borders are one, theirs meet the
/// others at the cells' edges (§17.6.2.1), and where they are apart they have none
/// (§17.6.1).
#[test]
fn the_borders_of_rows_and_groups_are_the_cells_to_draw() {
    let row = |body: &str| {
        let style = bordered(styled(Display::TableRow), 2.0);
        BoxNode::element(style, vec![cell_of(body)])
    };
    let group = BoxNode::element(
        bordered(styled(Display::TableRowGroup), 6.0),
        vec![row("aa"), row("bb")],
    );
    let laid = run(
        &collapsed(styled(Display::Table), vec![group.clone()]),
        300.0,
        400.0,
    );
    assert_eq!(
        rules(&laid),
        [
            ([0.0, 0.0, 32.0, 19.0], [6.0, 6.0, 1.0, 6.0]),
            ([0.0, 19.0, 32.0, 19.0], [1.0, 6.0, 6.0, 6.0]),
        ]
    );
    let laid = run(&table_of(vec![group]), 300.0, 400.0);
    assert_eq!(rules(&laid), []);
    assert_eq!(placed(&laid, "aa"), (0.0, 0.0));
}

/// **A cell that a row has none for has the lines round it all the same** (§17.5.1): those
/// of the table, of the cells next to it and of its row.
///
/// The second row's one cell is over the first of three columns, and the others are one
/// place without a cell: with the other half of the line between the two, and the table's
/// border to the right and under it.
#[test]
fn a_missing_cell_has_the_lines_round_it() {
    let cell = |body: &str| {
        let style = bordered(styled(Display::TableCell), 2.0);
        BoxNode::element(style, vec![text(body)])
    };
    let table = collapsed(
        bordered(styled(Display::Table), 4.0),
        vec![
            row_of(vec![cell("a"), cell("b"), cell("c")]),
            row_of(vec![cell("d")]),
        ],
    );
    let laid = run(&table, 300.0, 400.0);
    assert_eq!(
        rules(&laid),
        [
            ([0.0, 0.0, 15.0, 17.0], [4.0, 1.0, 1.0, 4.0]),
            ([15.0, 0.0, 12.0, 17.0], [4.0, 1.0, 1.0, 1.0]),
            ([27.0, 0.0, 15.0, 17.0], [4.0, 4.0, 1.0, 1.0]),
            ([0.0, 17.0, 15.0, 17.0], [1.0, 1.0, 4.0, 4.0]),
            ([15.0, 17.0, 27.0, 17.0], [1.0, 4.0, 4.0, 1.0]),
        ]
    );
}

/// The ground of a column goes on under a cell that is missing from it, whichever way the
/// borders are, and there is nothing else to see of the cell.
#[test]
fn a_columns_ground_is_under_its_missing_cells() {
    let mut column = styled(Display::TableColumn);
    let plain = BoxNode::element(column.clone(), Vec::new());
    column = tinted(column);
    let columns = vec![plain, BoxNode::element(column, Vec::new())];
    let mut children = columns;
    children.push(row_of(vec![cell_of("a"), cell_of("bb")]));
    children.push(row_of(vec![cell_of("c")]));
    for table in [
        table_of(children.clone()),
        collapsed(styled(Display::Table), children),
    ] {
        let laid = run(&table, 300.0, 400.0);
        assert_eq!(
            rules(&laid),
            [
                ([10.0, 0.0, 20.0, 12.0], [0.0; 4]),
                ([10.0, 12.0, 20.0, 12.0], [0.0; 4]),
            ]
        );
    }
}

/// **A row with nothing in it has no lines of its own**: what is stated over it and under it
/// meets at one, which is the table's first or last where there is no cell beyond it.
///
/// Four points of the table's border are at the top and at the foot of the cells. Between
/// them the five of the second cell win at the one line that the rows between the two are
/// at, and seven of such a row win over those.
#[test]
fn a_row_with_nothing_in_it_is_no_part_of_the_lines() {
    let cell = |border: f64, body: &str| {
        let style = bordered(styled(Display::TableCell), border);
        row_of(vec![BoxNode::element(style, vec![text(body)])])
    };
    let empty = |border: f64| BoxNode::element(bordered(styled(Display::TableRow), border), vec![]);
    for (between, line) in [(0.0, 5.0), (7.0, 7.0)] {
        let table = collapsed(
            bordered(styled(Display::Table), 4.0),
            vec![
                empty(0.0),
                cell(1.0, "a"),
                empty(0.0),
                empty(between),
                cell(5.0, "b"),
                group_of(Display::TableRowGroup, vec![empty(0.0)]),
            ],
        );
        let (high, half) = (16.0 + line / 2.0, line / 2.0);
        assert_eq!(
            rules(&run(&table, 300.0, 400.0)),
            [
                ([0.0, 0.0, 20.0, high], [4.0, 4.0, half, 4.0]),
                ([0.0, high, 20.0, high + 1.0], [half, 5.0, 5.0, 5.0]),
            ]
        );
    }
    // One that states a height is a row as any other, without a cell.
    let mut high = styled(Display::TableRow);
    high.height = Size::Length(LengthPercentage::Px(30.0));
    let table = collapsed(
        bordered(styled(Display::Table), 4.0),
        vec![cell(1.0, "a"), BoxNode::element(high, Vec::new())],
    );
    assert_eq!(
        rules(&run(&table, 300.0, 400.0)),
        [
            ([0.0, 0.0, 18.0, 16.5], [4.0, 4.0, 0.5, 4.0]),
            ([0.0, 16.5, 18.0, 30.0], [0.5, 4.0, 4.0, 4.0]),
        ]
    );
}

/// A line that two cells share is one line where the two differ in nothing but the colour:
/// the one on the left has it, or the one over it (§17.6.2.1).
#[test]
fn a_line_between_two_colours_is_the_first_ones() {
    let coloured = |r: u8| Color { r, ..Color::BLACK };
    let cell = |r: u8| {
        let mut style = bordered(styled(Display::TableCell), 2.0);
        style.border_color = Sides::all(coloured(r));
        BoxNode::element(style, vec![text("a")])
    };
    let table = collapsed(
        styled(Display::Table),
        vec![
            row_of(vec![cell(1), cell(2)]),
            row_of(vec![cell(3), cell(4)]),
        ],
    );
    let laid = run(&table, 300.0, 400.0);
    let colours: Vec<[u8; 4]> = laid.pages[0]
        .boxes
        .iter()
        .map(|one| {
            let color = one.border_color;
            [color.top.r, color.right.r, color.bottom.r, color.left.r]
        })
        .collect();
    assert_eq!(
        colours,
        [[1, 1, 1, 1], [2, 2, 2, 1], [1, 3, 3, 3], [2, 4, 4, 3]]
    );
}

/// The border of a column group goes round its columns and not between them.
#[test]
fn a_column_groups_border_is_not_between_its_columns() {
    let column = || BoxNode::element(styled(Display::TableColumn), Vec::new());
    let group = BoxNode::element(
        bordered(styled(Display::TableColumnGroup), 4.0),
        vec![column(), column()],
    );
    let table = collapsed(
        styled(Display::Table),
        vec![
            group,
            column(),
            row_of(vec![cell_of("a"), cell_of("b"), cell_of("c")]),
        ],
    );
    let laid = run(&table, 300.0, 400.0);
    let sides: Vec<[f64; 4]> = rules(&laid).into_iter().map(|(_, sides)| sides).collect();
    assert_eq!(
        sides,
        [
            [4.0, 0.0, 4.0, 4.0],
            [4.0, 2.0, 4.0, 0.0],
            [0.0, 0.0, 0.0, 2.0]
        ]
    );
}

// ---- fragmentation ---------------------------------------------------------

/// **A table breaks between its rows**, which is where §13.3.3 puts a break
/// position and is what a real book's table needs.
#[test]
fn a_table_breaks_between_its_rows() {
    let rows: Vec<BoxNode> = (0..10).map(|_| row_of(vec![cell_of("x")])).collect();
    let tree = table_of(rows);
    // Twelve points a row, so a page of fifty holds four.
    let laid = run(&tree, 200.0, 50.0);
    assert!(laid.pages.len() > 1, "the table did not break at all");
    // **And it breaks where §13.3.3 permits one**, which is the half a page
    // count cannot see: with no break position between the bands the
    // fragmenter drops rules A to D and cuts anyway, producing the same page
    // count and one warning. Asserting the warning is *absent* is the only
    // thing that separates the two builds — milestone 10's finding, in a
    // second place.
    assert!(
        !laid
            .warnings
            .iter()
            .any(|(warning, _)| *warning == Warning::BreakForcedPastTheRules),
        "the table broke where no rule permits it: {:?}",
        laid.warnings
    );
    assert_eq!(laid.text(), "x".repeat(10));
    assert_eq!(
        laid.pages.iter().map(|page| page.runs.len()).sum::<usize>(),
        10,
        "a row was drawn twice or not at all"
    );
}

/// And it does **not** break across a `rowspan`, because there is no break
/// position inside a cell that spans two rows.
#[test]
fn a_rowspan_keeps_its_rows_on_one_page() {
    let tree = table_of(vec![
        row_of(vec![cell_of("a")]),
        row_of(vec![cell_of("b").with_span(1, 2), cell_of("c")]),
        row_of(vec![cell_of("d")]),
        row_of(vec![cell_of("e")]),
    ]);
    // Three rows fit a page of thirty-six points; the band of two must move
    // whole to the next page rather than being cut in half.
    let laid = run(&tree, 200.0, 30.0);
    let pages: Vec<String> = (0..laid.pages.len())
        .map(|at| page_text(&laid, at))
        .collect();
    assert!(
        pages
            .iter()
            .any(|page| page.contains('b') && page.contains('d')),
        "the spanning cell and the row it spans are not on one page: {pages:?}"
    );
    assert_eq!(laid.text(), "abcde");
}

/// `css-break-3` §3.1's class-3 break: a band taller than a page is **cut**,
/// and every cell of it continues on the next page at the same height.
///
/// The arithmetic is the file's own. A forty-point line holds four ten-point
/// characters and breaks at a space, so `"a b c d ..."` wraps to `"a b"`,
/// `"c d"`, ... — thirteen lines of twelve points, a hundred and fifty-six
/// points of cell against a thirty-point page. That is seven pages, and what
/// this asserts is that it is more than one and that the twenty-six letters
/// are still all there, in order, once.
#[test]
fn a_band_taller_than_a_page_is_cut_at_a_line_box() {
    let body = "a b c d e f g h i j k l m n o p q r s t u v w x y z";
    let tree = table_of(vec![row_of(vec![cell_of(body)])]);
    let laid = run(&tree, 40.0, 30.0);
    assert!(
        laid.pages.len() > 1,
        "the band was drawn on one page rather than cut: {} pages",
        laid.pages.len()
    );
    assert_eq!(
        conservable(&laid.text()),
        conservable(body),
        "the cut lost or repeated a character"
    );
    assert!(
        !laid
            .warnings
            .iter()
            .any(|(w, _)| *w == Warning::TableRowTallerThanPage),
        "a band that was cut is not a band that overflowed: {:?}",
        laid.warnings
    );
    // No line box straddles a page: every line of a page is inside it. A cut
    // taken anywhere but the top of an item that did not fit would put half a
    // line on each of two pages, which reads as a page of text either way.
    for (at, page) in laid.pages.iter().enumerate() {
        for glyph in &page.runs {
            assert!(
                glyph.y >= 0.0 && glyph.y <= 30.0,
                "a run of page {at} sits at {} on a thirty-point page",
                glyph.y
            );
        }
    }
}

/// And the row's own background is cut with it: one fragment per page, each
/// no taller than the page, and the heights add up to the row.
///
/// CSS 2.2 §17.5.1's row layer, `css-break-3` §4's fragment. A build that cut
/// the text and not the decoration draws the whole row's background on **every**
/// page of it, starting above the top margin on all but the first.
#[test]
fn a_cut_band_paints_one_row_fragment_per_page() {
    let body = "a b c d e f g h i j k l m n o p q r s t u v w x y z";
    let mut row = styled(Display::TableRow);
    row.background_color = Color {
        r: 9,
        g: 9,
        b: 9,
        a: 255,
    };
    let tree = table_of(vec![BoxNode::element(row, vec![cell_of(body)])]);
    let laid = run(&tree, 40.0, 30.0);
    let mut total = 0.0;
    let mut fragments = 0usize;
    for (at, page) in laid.pages.iter().enumerate() {
        for fragment in &page.boxes {
            if fragment.background.r != 9 {
                continue;
            }
            fragments += 1;
            total += fragment.height;
            assert!(
                fragment.y >= -1e-9,
                "page {at} paints the row from {}, above its own top edge",
                fragment.y
            );
            assert!(
                fragment.y + fragment.height <= 30.0 + 1e-9,
                "page {at} paints the row to {}, past its own bottom edge",
                fragment.y + fragment.height
            );
        }
    }
    assert!(
        fragments > 1,
        "the row was painted as one fragment rather than one per page"
    );
    assert!(
        close(total, 13.0 * 12.0),
        "the fragments come to {total} and the row is {} tall",
        13.0 * 12.0
    );
}

/// **A box has its borders where it begins and where it ends**, and none where a
/// page cuts it (`css-break-3` §5.4's `slice`): one in the column, cut between
/// its lines, and the cell of a row that is cut through.
///
/// Five lines of twelve points between two borders of two, on pages of thirty:
/// two lines, two and one.
#[test]
fn a_box_a_page_cuts_has_no_border_at_the_cut() {
    let bordered = |display: Display| {
        let mut style = styled(display);
        style.border_width = Sides::all(2.0);
        style.border_style = Sides::all(BorderStyle::Solid);
        style.orphans = 1;
        style.widows = 1;
        style
    };
    let of = |display: Display| BoxNode::element(bordered(display), vec![text("a b c d e")]);
    let in_a_row = table_of(vec![row_of(vec![of(Display::TableCell)])]);
    for (tree, width) in [(of(Display::Block), 14.0), (in_a_row, 14.0)] {
        let laid = run(&tree, width, 30.0);
        let fragments: Vec<(f64, f64, f64)> = laid
            .pages
            .iter()
            .flat_map(|page| &page.boxes)
            .map(|fragment| {
                let border = fragment.border_width;
                assert_eq!((border.left, border.right), (2.0, 2.0));
                (border.top, border.bottom, fragment.height)
            })
            .collect();
        assert_eq!(
            fragments,
            [(2.0, 0.0, 26.0), (0.0, 0.0, 24.0), (0.0, 2.0, 14.0)]
        );
    }
}

// ---- css-tables-3 §6, a table on more pages than one -------------------------

/// A box of a table that a page is not to break in: a row group of it, in these
/// tests, whose rows are then on each page that the table is on.
fn kept(display: Display) -> ComputedStyle {
    let mut style = styled(display);
    style.page_break_inside = PageBreakInside::Avoid;
    style
}

/// A row of one cell for each of the words of `body`.
fn rows_of(body: &str) -> Vec<BoxNode> {
    let row = |word: &str| row_of(vec![cell_of(word)]);
    body.split_whitespace().map(row).collect()
}

/// The words on each page from its top to its bottom, those of a header and a
/// footer that it has again included.
fn words(laid: &Layout) -> Vec<String> {
    let on = |page: &crate::Page| {
        let sheets = std::iter::once(page).chain(&page.repeated);
        let mut runs: Vec<&crate::TextRun> = sheets.flat_map(|sheet| &sheet.runs).collect();
        crate::sort::by(&mut runs, |a, b| a.y.total_cmp(&b.y));
        let words: Vec<&str> = runs.iter().map(|run| run.text.as_str()).collect();
        words.join(" ")
    };
    laid.pages.iter().map(on).collect()
}

/// **A table's header is over its rows on each page they are on, and its footer
/// under them**, where the two are asked to be whole (`css-tables-3` §6.2), and
/// the document's text has each once.
///
/// Rows of twelve points on pages of seventy-two: four of them, with the two.
#[test]
fn a_tables_header_and_footer_are_on_each_page_it_is_on() {
    let table = |header: ComputedStyle, footer: ComputedStyle| {
        table_of(vec![
            BoxNode::element(header, rows_of("H")),
            BoxNode::element(footer, rows_of("F")),
            group_of(Display::TableRowGroup, rows_of("1 2 3 4 5 6 7 8 9")),
        ])
    };
    let (header, footer) = (Display::TableHeaderGroup, Display::TableFooterGroup);
    let laid = run(&table(kept(header), kept(footer)), 100.0, 72.0);
    assert_eq!(words(&laid), ["H 1 2 3 4 F", "H 5 6 7 8 F", "H 9 F"]);
    assert_eq!(laid.text(), "HF123456789");
    assert_eq!(laid.warnings, []);
    let own = |page: usize| page_text(&laid, page);
    assert_eq!([own(0), own(1), own(2)], ["H1234", "5678", "F9"]);
    for page in &laid.pages {
        let of = std::iter::once(page).chain(&page.repeated);
        let mut at: Vec<f64> = of.flat_map(|page| &page.runs).map(|run| run.y).collect();
        crate::sort::by(&mut at, |a, b| a.total_cmp(b));
        for (row, y) in at.iter().enumerate() {
            assert!(close(*y, 9.0 + 12.0 * row as f64), "row {row} at {y}");
        }
    }

    // One of the two, and neither of them.
    let laid = run(&table(kept(header), styled(footer)), 100.0, 72.0);
    assert_eq!(words(&laid), ["H 1 2 3 4 5", "H 6 7 8 9 F"]);
    let laid = run(&table(styled(header), kept(footer)), 100.0, 72.0);
    assert_eq!(words(&laid), ["H 1 2 3 4 F", "5 6 7 8 9 F"]);
    let laid = run(&table(styled(header), styled(footer)), 100.0, 72.0);
    assert_eq!(words(&laid), ["H 1 2 3 4 5", "6 7 8 9 F"]);
}

/// **The room a header takes is its rows', the spacing round them and the edge of
/// the table over them**, which is drawn there again, and so is the footer's: the
/// table's box is whole on each page, and that of what the table is in is cut.
///
/// A spacing of three, a border of two and a padding of one: a header of
/// twenty-one points, and a footer as high.
#[test]
fn a_table_has_its_own_edges_on_each_page_with_its_header_and_footer() {
    let mut table = styled(Display::Table);
    table.border_width = Sides::all(2.0);
    table.border_style = Sides::all(BorderStyle::Solid);
    table.padding = Sides::all(LengthPercentage::Px(1.0));
    table.border_spacing = tinker_pdf_css::property::BorderSpacing {
        horizontal: 0.0,
        vertical: 3.0,
    };
    let mut around = block();
    around.border_width = Sides::all(1.0);
    around.border_style = Sides::all(BorderStyle::Solid);
    let groups = vec![
        BoxNode::element(kept(Display::TableHeaderGroup), rows_of("H")),
        group_of(Display::TableRowGroup, rows_of("1 2 3 4 5")),
        BoxNode::element(kept(Display::TableFooterGroup), rows_of("F")),
    ];
    let tree = BoxNode::element(around, vec![BoxNode::element(table, groups)]);
    let laid = run(&tree, 100.0, 90.0);
    assert_eq!(words(&laid), ["H 1 2 3 F", "H 4 5 F"]);
    let boxes: Vec<Vec<(f64, f64, f64, f64)>> = laid
        .pages
        .iter()
        .map(|page| {
            let of = page.boxes.iter();
            of.map(|b| (b.y, b.height, b.border_width.top, b.border_width.bottom))
                .collect()
        })
        .collect();
    assert_eq!(
        boxes,
        [
            [(0.0, 85.0, 1.0, 0.0), (1.0, 84.0, 2.0, 2.0)],
            [(0.0, 70.0, 0.0, 1.0), (0.0, 69.0, 2.0, 2.0)],
        ]
    );
    let at = |page: usize| -> Vec<f64> {
        let page = &laid.pages[page];
        let copies = page.repeated.iter().flat_map(|again| &again.runs);
        copies.map(|run| run.y).collect()
    };
    // The footer's first line is over the last six points of the table's box, and
    // the header's under the first six.
    assert_eq!(at(0), [85.0 - 6.0 - 12.0 + 9.0]);
    assert_eq!(at(1), [6.0 + 9.0]);
}

/// A header is not on the next page where it is higher than a quarter of one, and
/// each page that the table goes on to is told of.
#[test]
fn a_header_higher_than_a_quarter_of_the_page_is_where_it_is_written() {
    let tree = |header: ComputedStyle| {
        table_of(vec![
            BoxNode::element(header, rows_of("G H")),
            group_of(
                Display::TableRowGroup,
                rows_of("1 2 3 4 5 6 7 8 9 10 11 12"),
            ),
        ])
    };
    let plain = ["G H 1 2 3 4", "5 6 7 8 9 10", "11 12"];
    let laid = run(&tree(kept(Display::TableHeaderGroup)), 100.0, 72.0);
    assert_eq!(words(&laid), plain);
    assert_eq!(laid.warnings, [(Warning::TableHeaderNotRepeated, 2)]);
    let laid = run(&tree(styled(Display::TableHeaderGroup)), 100.0, 72.0);
    assert_eq!(words(&laid), plain);
    assert_eq!(laid.warnings, []);
}

/// What does not fit between a header and a footer has the page to itself: a line
/// of sixty points on a page of seventy-two. A row of many lines is cut there.
#[test]
fn a_row_too_high_for_the_header_and_the_footer_stands_without_them() {
    let table = |middle: BoxNode| {
        let mut rows = rows_of("1");
        rows.push(row_of(vec![middle]));
        rows.extend(rows_of("3"));
        table_of(vec![
            BoxNode::element(kept(Display::TableHeaderGroup), rows_of("H")),
            group_of(Display::TableRowGroup, rows),
            BoxNode::element(kept(Display::TableFooterGroup), rows_of("F")),
        ])
    };
    let mut high = styled(Display::TableCell);
    high.font_size = 50.0;
    let mut line = base();
    line.font_size = 50.0;
    let high = BoxNode::element(high, vec![BoxNode::text(line, "2")]);
    let laid = run(&table(high), 100.0, 72.0);
    assert_eq!(words(&laid), ["H 1 F", "2", "H 3 F"]);
    assert_eq!(laid.warnings, [(Warning::TableHeaderNotRepeated, 1)]);

    let laid = run(&table(cell_of("a b c d e f g h i j")), 10.0, 72.0);
    assert_eq!(words(&laid), ["H 1 a b c F", "H d e f g F", "H h i j 3 F"]);
    assert_eq!(laid.warnings, []);
}

/// **Where a page breaks round a table and between its rows** is as CSS 2.2
/// §13.3.3 has it of any two boxes: the values of both, of the groups that begin
/// and end there, and of the table where the row is its first or its last
/// (`css-break-3` §3.1.1). Four lines to a page.
#[test]
fn a_page_breaks_between_rows_as_their_break_values_say() {
    let with = |mut node: BoxNode, set: &dyn Fn(&mut ComputedStyle)| {
        set(&mut node.style);
        node
    };
    let before =
        |value: PageBreak| move |style: &mut ComputedStyle| style.page_break_before = value;
    let after = |value: PageBreak| move |style: &mut ComputedStyle| style.page_break_after = value;
    let (always, avoid) = (PageBreak::Always, PageBreak::Avoid);
    // The rows of `body` in a table, the one at `at` with what `set` gives it.
    let table = |body: &str, at: usize, set: &dyn Fn(&mut ComputedStyle)| {
        let mut rows = rows_of(body);
        set(&mut rows[at].style);
        table_of(rows)
    };
    let group = |body: &str| group_of(Display::TableRowGroup, rows_of(body));
    let whole = BoxNode::element(kept(Display::TableRowGroup), rows_of("3 4 5 6"));
    let cases: Vec<(&str, Vec<BoxNode>, Vec<&str>)> = vec![
        (
            "a break before a row",
            vec![table("1 2 3 4", 2, &before(always))],
            vec!["1 2", "3 4"],
        ),
        (
            "a break after a group",
            vec![table_of(vec![
                with(group("1 2"), &after(always)),
                group("3"),
            ])],
            vec!["1 2", "3"],
        ),
        (
            "none between two rows kept together",
            vec![table("1 2 3 4 5 6 7 8", 3, &after(avoid))],
            vec!["1 2 3", "4 5 6 7", "8"],
        ),
        (
            "none in a group kept together",
            vec![table_of(vec![group("1 2"), whole, group("7 8")])],
            vec!["1 2", "3 4 5 6", "7 8"],
        ),
        (
            "a break before the first row",
            vec![para("P"), table("1 2", 0, &before(always))],
            vec!["P", "1 2"],
        ),
        (
            "a break after the last row",
            vec![table("1 2", 1, &after(always)), para("Q")],
            vec!["1 2", "Q"],
        ),
        (
            "none after a heading",
            vec![
                para("a"),
                para("b"),
                para("c"),
                with(para("T"), &after(avoid)),
                table("1 2", 0, &|_| {}),
            ],
            vec!["a b c", "T 1 2"],
        ),
        (
            "none between a table and what follows",
            vec![with(table("1 2 3 4", 0, &|_| {}), &after(avoid)), para("Q")],
            vec!["1 2 3", "4 Q"],
        ),
        (
            "none between the last row and what follows",
            vec![table("1 2 3 4", 3, &after(avoid)), para("Q")],
            vec!["1 2 3", "4 Q"],
        ),
    ];
    for (label, children, expected) in cases {
        let laid = run(&BoxNode::element(block(), children), 100.0, 48.0);
        assert_eq!(words(&laid), expected, "{label}");
        assert_eq!(laid.warnings, [], "{label}");
    }

    // A cell in both rows is not cut between them.
    let mut rows = rows_of("1 2 3");
    let Content::Children(cells) = &mut rows[1].content else {
        panic!("a row has cells");
    };
    cells.push(cell_of("s"));
    cells[1].span.rows = 2;
    rows[2].style.page_break_before = PageBreak::Always;
    let laid = run(&table_of(rows), 100.0, 48.0);
    assert_eq!(laid.pages.len(), 1);
    assert_eq!(laid.warnings, [(Warning::BreakAcrossARowspan, 1)]);
}

/// Under a table's last row a page breaks as it does under a block's last child:
/// not before the table's own edge, which would be there alone, and before what
/// its height leaves empty.
#[test]
fn a_tables_last_row_keeps_the_edge_under_it() {
    let table = |set: &dyn Fn(&mut ComputedStyle)| {
        let mut style = styled(Display::Table);
        set(&mut style);
        BoxNode::element(style, rows_of("1 2 3 4"))
    };
    let edged = table(&|style| {
        style.border_width.bottom = 2.0;
        style.border_style.bottom = BorderStyle::Solid;
    });
    assert_eq!(words(&run(&edged, 100.0, 48.0)), ["1 2 3", "4"]);
    let high = table(&|style| {
        style.height = Size::Length(LengthPercentage::Px(80.0));
    });
    assert_eq!(words(&run(&high, 100.0, 48.0)), ["1 2 3 4", ""]);
}

/// A flex container's first line stays with the heading over it, as a table's
/// first row does.
#[test]
fn a_flex_line_stays_with_the_heading_over_it() {
    let mut heading = para("T");
    heading.style.page_break_after = PageBreak::Avoid;
    let mut flex = block();
    flex.display = Display::Flex;
    let children = vec![
        para("a"),
        para("b"),
        para("c"),
        heading,
        BoxNode::element(flex, vec![para("1"), para("2")]),
    ];
    let laid = run(&BoxNode::element(block(), children), 100.0, 48.0);
    assert_eq!(page_text(&laid, 0), "abc");
    assert_eq!(page_text(&laid, 1), "T12");
}

/// What a page has again of a table is drawn and not in the document's text, so
/// how much of it there is comes from no input: it is charged to the budget.
#[test]
fn a_header_on_every_page_is_charged_to_the_budget() {
    let body = "r ".repeat(200);
    let tree = |header: ComputedStyle| {
        table_of(vec![
            BoxNode::element(header, rows_of("H")),
            group_of(Display::TableRowGroup, rows_of(&body)),
        ])
    };
    let limits = Limits {
        max_layout_work: 4_000,
        ..Limits::DEFAULT
    };
    let laid = |header: ComputedStyle| {
        let options = Options::new(100.0, 48.0);
        layout(&tree(header), &METRICS, &options, &limits)
    };
    assert!(laid(styled(Display::TableHeaderGroup)).is_ok());
    let refused = laid(kept(Display::TableHeaderGroup));
    assert!(
        matches!(refused, Err(Refusal::TooMuchLayoutWork { .. })),
        "{refused:?}"
    );
}

// ---- CSS 2.2 §9.2.2, the atomic inline-level box ---------------------------

/// An `inline-block` at a stated width, holding the given text.
fn inline_block(width: Option<f64>, body: &str) -> BoxNode {
    let mut style = block();
    style.display = Display::InlineBlock;
    if let Some(width) = width {
        style.width = Size::Length(LengthPercentage::Px(width));
    }
    BoxNode::element(style, vec![text(body)])
}

/// §9.2.2: an atomic inline box takes **its own** width on the line, and the
/// text after it starts past that width and not past its letters.
///
/// A hundred-point `inline-block` holding one ten-point letter: the letter is
/// at ten and the text after the box is at a hundred and ten. A build that
/// poured its text into the line puts that text at twenty, and the page is a
/// paragraph with a hole in the middle of it that nothing names.
#[test]
fn an_inline_block_takes_its_own_width_on_the_line() {
    let tree = BoxNode::element(
        block(),
        vec![text("x"), inline_block(Some(100.0), "a"), text("y")],
    );
    let laid = run(&tree, 400.0, 400.0);
    assert_eq!(xs(&laid, 0), vec![0.0, 10.0, 110.0]);
    assert_eq!(
        laid.text(),
        "xay",
        "and the replacement character is not text"
    );
}

/// §10.3.9: with `width: auto` the width is **shrink-to-fit**, which is a
/// float's own rule.
#[test]
fn an_auto_width_inline_block_shrinks_to_fit() {
    let tree = BoxNode::element(
        block(),
        vec![text("x"), inline_block(None, "abc"), text("y")],
    );
    let laid = run(&tree, 400.0, 400.0);
    // Three ten-point letters is thirty points of box, so the text after it
    // starts at forty.
    assert_eq!(xs(&laid, 0), vec![0.0, 10.0, 40.0]);
}

/// A paragraph, left to right or right to left, of `children`.
fn paragraph_of(rtl: bool, children: Vec<BoxNode>) -> BoxNode {
    let mut style = block();
    if rtl {
        style.direction = Direction::Rtl;
    }
    BoxNode::element(style, children)
}

/// `css-text-3` §4.1.1 beside an atomic inline: the box is not white space,
/// so a space after it does not follow the one before it, and both are kept.
/// The collapser never saw the box, and the space after it was collapsed
/// into the one before it: `book <inline-block>jazz</inline-block> student`
/// read `book jazzstudent`, left to right and right to left alike.
#[test]
fn the_space_after_an_inline_block_is_kept() {
    for rtl in [false, true] {
        let tree = paragraph_of(
            rtl,
            vec![text("book "), inline_block(None, "jazz"), text(" student")],
        );
        let laid = run(&tree, 400.0, 400.0);
        assert_eq!(page_text(&laid, 0), "book jazz student", "rtl {rtl}");
        // In logical order on the line: the box five letters past the word
        // before it, and the space after it where its four letters end.
        let at = xs(&laid, 0);
        assert_eq!(at.len(), 3, "rtl {rtl}");
        assert!(close(at[1] - at[0], 50.0), "rtl {rtl}: {at:?}");
        assert!(close(at[2] - at[1], 40.0), "rtl {rtl}: {at:?}");
    }
}

/// **A page records each atomic inline its lines set, with its margin box**
/// (`Page::atomics`): a painted `inline-block` its margins set apart from the
/// words beside it, its margin box its border box and its margins; an empty
/// one, which has no fragment and no run; and a line of two blocks and
/// nothing else. Each record's unit stands where its line set the box, as
/// wide, on the line's baseline, in its paragraph, unpainted and of no text,
/// and is stamped between the runs written either side of it.
#[test]
fn a_page_records_each_atomic_inline_with_its_margin_box() {
    let mut spaced = block();
    spaced.display = Display::InlineBlock;
    spaced.width = Size::Length(LengthPercentage::Px(30.0));
    spaced.margin.left = px(5.0);
    spaced.margin.right = px(7.0);
    spaced.margin.top = px(2.0);
    spaced.margin.bottom = px(3.0);
    spaced.background_color = Color {
        r: 1,
        g: 2,
        b: 3,
        a: 255,
    };
    let mut empty = block();
    empty.display = Display::InlineBlock;
    empty.width = Size::Length(LengthPercentage::Px(20.0));
    let tree = paragraph_of(
        false,
        vec![
            text("book "),
            BoxNode::element(spaced, vec![text("jazz")]).with_anchor(1),
            text(" "),
            BoxNode::element(empty, Vec::new()).with_anchor(2),
            text(" student"),
        ],
    );
    let laid = run(&tree, 400.0, 400.0);
    let page = &laid.pages[0];
    assert_eq!(
        page.atomics.iter().map(|a| a.anchor).collect::<Vec<_>>(),
        vec![Some(1), Some(2)]
    );
    let border = &page.boxes[0];
    let (block, gap) = (&page.atomics[0], &page.atomics[1]);
    assert!(close(block.x, border.x - 5.0), "{block:?} {border:?}");
    assert!(close(block.width, border.width + 12.0));
    assert!(close(block.y, border.y - 2.0));
    assert!(close(block.height, border.height + 5.0));
    assert!(close(block.x, 50.0), "five letters past the line's start");
    assert!(
        close(gap.x, block.x + block.width + 10.0),
        "a space past it"
    );
    assert!(close(gap.width, 20.0));
    let line = |text: &str| {
        page.runs
            .iter()
            .find(|run| run.text == text)
            .expect("the run")
    };
    let (book, student) = (line("book "), line(" student"));
    for atomic in [block, gap] {
        let unit = &atomic.unit;
        assert!(close(unit.x, atomic.x) && close(unit.width, atomic.width));
        assert!(close(unit.y, book.y), "on the line's baseline");
        // The baseline crosses the margin box, at its bottom edge for the
        // empty block, which has no line (§10.8.1).
        assert!(atomic.y <= unit.y && unit.y <= atomic.y + atomic.height);
        assert!(unit.text.is_empty() && !unit.painted && unit.generated);
        assert_eq!(unit.paragraph, book.paragraph);
        assert_eq!(unit.anchor, atomic.anchor);
        assert!(book.order < unit.order && unit.order < student.order);
    }
    let jazz = line("jazz");
    assert!(
        jazz.order < block.unit.order,
        "after the runs set inside it"
    );
    assert!(block.unit.order < gap.unit.order);

    let alone = paragraph_of(
        true,
        vec![
            inline_block(Some(30.0), "ab").with_anchor(1),
            inline_block(Some(40.0), "cd").with_anchor(2),
        ],
    );
    let laid = run(&alone, 400.0, 400.0);
    let page = &laid.pages[0];
    let units: Vec<&crate::TextRun> = page.atomics.iter().map(|a| &a.unit).collect();
    assert_eq!(units.len(), 2, "a line of two blocks and nothing else");
    assert!(close(units[0].x + units[0].width, units[1].x), "end to end");
    assert!(close(units[0].y, units[1].y));
    assert_eq!(units[0].paragraph_rtl, Some(true));
    assert!(units[0].order < units[1].order);
}

/// The same after a picture set inline: the space after it is set, where the
/// picture ends.
#[test]
fn the_space_after_an_inline_picture_is_kept() {
    for rtl in [false, true] {
        let mut style = base();
        style.display = Display::Inline;
        let picture = BoxNode::replaced(style, Intrinsic::raster(20.0, 10.0));
        let tree = paragraph_of(rtl, vec![text("book "), picture, text(" student")]);
        let laid = run(&tree, 400.0, 400.0);
        assert_eq!(page_text(&laid, 0), "book  student", "rtl {rtl}");
        let fragment = only_replaced(&laid, 0);
        let after = &laid.pages[0].runs[1];
        assert_eq!(after.text, " student", "rtl {rtl}");
        assert!(close(after.x, fragment.x + 20.0), "rtl {rtl}");
    }
}

/// And the spaces §4.1.1 collapses beside an atomic inline still collapse:
/// two before the box are one, and so are two after it; a space at the
/// start of the paragraph is removed, and the box after it makes the space
/// that follows the box no line's first.
#[test]
fn spaces_beside_an_atomic_inline_collapse_where_css_collapses_them() {
    for rtl in [false, true] {
        let tree = paragraph_of(
            rtl,
            vec![
                text("book  "),
                inline_block(None, "jazz"),
                text("   student"),
            ],
        );
        assert_eq!(
            page_text(&run(&tree, 400.0, 400.0), 0),
            "book jazz student",
            "rtl {rtl}"
        );
        let tree = paragraph_of(
            rtl,
            vec![
                BoxNode::element(base(), vec![text("book ")]),
                BoxNode::element(base(), vec![text(" ")]),
                inline_block(None, "jazz"),
                BoxNode::element(base(), vec![text(" ")]),
                text(" student"),
            ],
        );
        assert_eq!(
            page_text(&run(&tree, 400.0, 400.0), 0),
            "book jazz student",
            "rtl {rtl}"
        );
        let tree = paragraph_of(
            rtl,
            vec![text(" "), inline_block(None, "jazz"), text(" student")],
        );
        assert_eq!(
            page_text(&run(&tree, 400.0, 400.0), 0),
            "jazz student",
            "rtl {rtl}"
        );
    }
}

/// §10.8.1: an inline-block's baseline is the baseline of its **last** line
/// box.
///
/// The last and not the first, and the fixture is built so the two differ. A
/// forty-point strut holds the line's own baseline at thirty-six whatever the
/// box does; the box is two ten-point lines, twenty-four tall, with baselines
/// at nine and twenty-one of its own. Aligned on its last, its first line lands
/// at twenty-four and its second **on** the paragraph's baseline. Aligned on
/// its first, the whole box drops twelve points and its second line hangs below
/// the line it is on — which is what every book with a two-line inline caption
/// looks like in a build that read the wrong sentence.
#[test]
fn an_inline_blocks_baseline_is_its_last_line() {
    let mut big = block();
    big.font_size = 40.0;
    let mut inner = block();
    inner.display = Display::InlineBlock;
    let box_of_two = BoxNode::element(inner, vec![para("a"), para("b")]);
    let tree = BoxNode::element(big, vec![BoxNode::text(base(), "x"), box_of_two]);
    let laid = run(&tree, 400.0, 400.0);
    let ys = baselines(&laid, 0);
    assert_eq!(ys.len(), 3, "{ys:?}");
    // "a", "b", then the paragraph's own "x" — the box's runs were stamped
    // inside it and read before the piece that holds it.
    assert!(
        close(ys[0], 36.0),
        "the paragraph own baseline moved: {ys:?}"
    );
    assert!(close(ys[1], 24.0), "{ys:?}");
    assert!(
        close(ys[2], 36.0),
        "the box last line is not on the paragraph baseline: {ys:?}"
    );
}

/// **One that clips stands on the line by its bottom margin edge** (§10.8.1: *"or if its
/// 'overflow' property has a computed value other than 'visible'"*), for its last line may be
/// one that is not seen. One whose `overflow` is `clip` scrolls nothing and is as any other
/// (`css-overflow-3` §3.1), and so is a flex container (`css-flexbox-1` §8.5).
#[test]
fn an_inline_block_that_clips_stands_on_its_bottom_edge() {
    let at = |display: Display, overflow: Overflow| {
        let mut inner = styled(display);
        inner.margin.bottom = px(3.0);
        (inner.overflow_x, inner.overflow_y) = (overflow, overflow);
        let inner = BoxNode::element(inner, vec![para("a"), para("b")]);
        let tree = BoxNode::element(block(), vec![text("x"), inner]);
        let laid = run(&tree, 200.0, 400.0);
        conserved(&tree, &laid);
        let y = |line: &str| {
            let run = laid.pages[0].runs.iter().find(|run| run.text == line);
            run.expect("it is on the page").y
        };
        (y("x") - y("a"), y("x") - y("b"))
    };
    // Its last baseline is on the line's, or its edge: a line's baseline is so far over its
    // bottom as the strut's descent is.
    let (first, last) = at(Display::InlineBlock, Overflow::Visible);
    assert_eq!((first, last), (12.0, 0.0));
    let (_, over) = at(Display::InlineBlock, Overflow::Hidden);
    let descent = over - 3.0;
    assert!(descent > 0.0 && descent < 12.0, "{over}");
    for overflow in [Overflow::Scroll, Overflow::Auto] {
        assert_eq!(at(Display::InlineBlock, overflow), (over + 12.0, over));
    }
    assert_eq!(at(Display::InlineBlock, Overflow::Clip), (12.0, 0.0));
    let flex = at(Display::InlineFlex, Overflow::Visible);
    assert_eq!(at(Display::InlineFlex, Overflow::Hidden), flex);
}

/// §9.2.2: it is **atomic** — the whole box moves to the next line rather than
/// breaking inside itself.
///
/// A hundred-point measure, eighty points of text, a forty-point box: the box
/// does not fit beside the text, so all of it goes to line two. A build that
/// set its content inline would put the first of its letters at eighty and the
/// second on the next line, splitting a box across a line break, which is the
/// one thing "atomic" forbids.
#[test]
fn an_inline_block_moves_to_the_next_line_whole() {
    let tree = BoxNode::element(
        block(),
        vec![text("xxxxxxxx "), inline_block(Some(40.0), "ab")],
    );
    let laid = run(&tree, 100.0, 400.0);
    let ys = baselines(&laid, 0);
    let x = xs(&laid, 0);
    assert_eq!(ys.len(), 2, "{ys:?}");
    assert!(close(ys[0], 9.0), "{ys:?}");
    assert!(close(ys[1], 21.0), "the box did not move whole: {ys:?}");
    assert!(
        close(x[1], 0.0),
        "the box did not start the second line: {x:?}"
    );
    assert_eq!(conservable(&laid.text()), conservable("xxxxxxxx ab"));
}

/// §16.2: the line's **width** counts the box, which is what `text-align`
/// aligns against.
///
/// A build that placed the box and did not add its width to the line's total
/// gets every left-aligned page right and every centred or right-aligned one
/// wrong by the width of the box. Two hundred points of measure, a
/// hundred-point box and one ten-point letter: right-aligned, the letter sits
/// at ninety and the box at a hundred. Forget the box and the line is ten
/// points long, the letter goes to a hundred and ninety, and the box runs off
/// the page.
#[test]
fn an_inline_blocks_width_is_part_of_the_line_it_is_aligned_on() {
    let mut right = block();
    right.text_align = TextAlign::Right;
    let tree = BoxNode::element(right, vec![text("x"), inline_block(Some(100.0), "a")]);
    let laid = run(&tree, 200.0, 400.0);
    let x = xs(&laid, 0);
    assert!(close(x[0], 90.0), "{x:?}");
    assert!(close(x[1], 100.0), "{x:?}");
}

/// A line that is **moved** takes its boxes with it.
///
/// A line box is moved horizontally whenever it is inside something placed
/// beside something else — a table cell, a float, a flex item, a column — and
/// there are four such places. The box on it is a flow of its own, so a build
/// that moved the runs and not the boxes leaves every `inline-block` at the
/// left edge of the page: the second column of a two-column container puts its
/// text at a hundred and its `inline-block` at zero.
#[test]
fn an_inline_block_moves_with_the_line_that_holds_it() {
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            multicol(Some(2), None, Some(0.0)),
            vec![
                para("a"),
                BoxNode::element(block(), vec![inline_block(Some(30.0), "b")]),
            ],
        )],
    );
    let laid = run(&tree, 200.0, 400.0);
    let x = xs(&laid, 0);
    assert_eq!(x.len(), 2, "{x:?}");
    assert!(close(x[0], 0.0), "{x:?}");
    assert!(
        close(x[1], 100.0),
        "the box stayed at the paragraph's origin: {x:?}"
    );
}

/// And its height makes the line taller, which is the half a build that
/// ignored `height` on an `inline-block` lost.
#[test]
fn an_inline_blocks_height_makes_its_line_taller() {
    let mut style = block();
    style.display = Display::InlineBlock;
    style.height = Size::Length(LengthPercentage::Px(40.0));
    let tall = BoxNode::element(style, vec![text("a")]);
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(tinted(block()), vec![text("x"), tall])],
    );
    let laid = run(&tree, 400.0, 400.0);
    // Nine points over the baseline and thirty-one under it: the box's own
    // baseline is its one line's, nine from its top, and it is forty tall.
    assert!(
        close(laid.pages[0].boxes[0].height, 40.0),
        "{}",
        laid.pages[0].boxes[0].height
    );
}

// ---- CSS 2.2 §9.4.3 and §9.6, the four positions that are not static -------

/// A box at a stated `position` and insets.
fn placed_at(
    position: Position,
    top: Option<f64>,
    left: Option<f64>,
    right: Option<f64>,
) -> ComputedStyle {
    let mut style = block();
    style.position = position;
    let one = |value: Option<f64>| match value {
        Some(px) => Inset::Length(LengthPercentage::Px(px)),
        None => Inset::Auto,
    };
    style.inset = Sides {
        top: one(top),
        right: one(right),
        bottom: Inset::Auto,
        left: one(left),
    };
    style
}

/// §9.4.3: a relatively positioned box is offset, and **nothing else moves**.
///
/// The second half is the clause: §9.4.3 says the offset *"does not affect the
/// layout of any other box"*, so the paragraph after it stays exactly where it
/// was. This module's flow is one column whose `y` never goes backwards, so a
/// build that moved the item rather than the ink would have to move everything
/// after it too — and could not move anything up at all.
#[test]
fn a_relative_offset_moves_the_ink_and_not_the_flow() {
    let moved = BoxNode::element(
        placed_at(Position::Relative, Some(5.0), Some(3.0), None),
        vec![text("a")],
    );
    let tree = BoxNode::element(block(), vec![moved, para("b")]);
    let laid = run(&tree, 200.0, 400.0);
    let ys = baselines(&laid, 0);
    assert!(close(ys[0], 14.0), "the box did not move: {ys:?}");
    assert!(close(ys[1], 21.0), "the box after it moved: {ys:?}");
    assert!(close(xs(&laid, 0)[0], 3.0), "{:?}", xs(&laid, 0));
}

/// `css-position-3` §3.4: with no scrollport, `sticky` **is** `relative`.
///
/// Not a fallback — the value of a parameter a paginated document does not
/// have. Asserted as an equality against `relative` rather than against a
/// number, so the day one of them changes the other has to as well.
#[test]
fn sticky_is_relative_because_a_page_does_not_scroll() {
    let laid_out = |position: Position| {
        let moved = BoxNode::element(
            placed_at(position, Some(5.0), Some(3.0), None),
            vec![text("a")],
        );
        let tree = BoxNode::element(block(), vec![moved, para("b")]);
        let laid = run(&tree, 200.0, 400.0);
        (xs(&laid, 0), baselines(&laid, 0))
    };
    assert_eq!(laid_out(Position::Sticky), laid_out(Position::Relative));
}

/// §9.6 and §9.5: a box out of the flow that an offset or a margin of its own puts
/// above the top of the first page is there, as a relatively positioned one is, and
/// not at the top edge.
#[test]
fn a_box_above_the_first_pages_top_stays_there() {
    let mut raised = floated(Float::Left, 40.0);
    raised.margin.top = px(-5.0);
    for (style, place) in [
        (
            placed_at(Position::Absolute, Some(-8.0), Some(3.0), None),
            (3.0, -8.0),
        ),
        (
            placed_at(Position::Relative, Some(-8.0), Some(3.0), None),
            (3.0, -8.0),
        ),
        (raised, (0.0, -5.0)),
    ] {
        let raised = BoxNode::element(style, vec![text("up")]);
        let tree = BoxNode::element(block(), vec![raised, para("a")]);
        let laid = run(&tree, 200.0, 400.0);
        assert_eq!(placed(&laid, "up"), place);
    }
}

/// §9.6: an absolutely positioned box is **out of flow**, so the content after
/// it closes up over the space it would have taken.
#[test]
fn an_absolute_box_leaves_the_flow_behind_it() {
    let away = BoxNode::element(
        placed_at(Position::Absolute, Some(100.0), None, None),
        vec![text("x")],
    );
    let tree = BoxNode::element(block(), vec![para("a"), away, para("b")]);
    let laid = run(&tree, 200.0, 400.0);
    let ys = baselines(&laid, 0);
    // "a" at nine and "b" at twenty-one — the two lines of an ordinary flow —
    // and "x" a hundred points down.
    //
    // **The order of this vector is the second half of the fixture.** A page's
    // runs are sorted by the reading-order stamp and not by where they were
    // drawn, so the box painted at a hundred and nine still reads between the
    // two lines it was written between. A build that sorted by position would
    // move every `position: absolute` sidebar to the end of its chapter for
    // anything extracting the text.
    assert!(close(ys[0], 9.0), "{ys:?}");
    assert!(close(ys[1], 109.0), "{ys:?}");
    assert!(close(ys[2], 21.0), "{ys:?}");
    assert_eq!(
        laid.text(),
        "axb",
        "and it still reads where it was written"
    );
}

/// §10.1: with no positioned ancestor the containing block is the **initial**
/// one, which in a paginated document is the page box.
#[test]
fn an_absolute_box_with_no_positioned_ancestor_is_against_the_page() {
    let away = BoxNode::element(
        placed_at(Position::Absolute, Some(40.0), Some(30.0), None),
        vec![text("x")],
    );
    let tree = BoxNode::element(block(), vec![para("a"), away]);
    let laid = run(&tree, 200.0, 400.0);
    let ys = baselines(&laid, 0);
    let x = xs(&laid, 0);
    assert!(close(ys[1], 49.0), "{ys:?}");
    assert!(close(x[1], 30.0), "{x:?}");
}

/// §9.6: and with one, it is that ancestor's **padding box** — the nearest one,
/// which is the whole of the rule.
///
/// **The ancestor has a border, and that is not decoration.** §10.1 says the
/// containing block is the positioned ancestor's *padding* box, so the border
/// is exactly the difference between reading the rule and reading the box: a
/// twenty-point left margin, a thirty-point top margin and a four-point border
/// put the padding box at twenty-four and thirty-four, and the child asks for
/// seven and five from there. A build that used the initial containing block
/// puts it at seven and five; one that used the *border* box misses by four in
/// each direction, which is the size of a border and looks like a rounding
/// error.
#[test]
fn an_absolute_box_is_placed_against_its_nearest_positioned_ancestor() {
    let away = BoxNode::element(
        placed_at(Position::Absolute, Some(5.0), Some(7.0), None),
        vec![text("x")],
    );
    let mut anchor = placed_at(Position::Relative, None, None, None);
    anchor.margin.top = px(30.0);
    anchor.margin.left = px(20.0);
    anchor.border_width = Sides::all(4.0);
    anchor.border_style = Sides::all(BorderStyle::Solid);
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(anchor, vec![para("a"), away])],
    );
    let laid = run(&tree, 200.0, 400.0);
    let ys = baselines(&laid, 0);
    let x = xs(&laid, 0);
    assert!(close(ys[1], 48.0), "{ys:?}");
    assert!(close(x[1], 31.0), "{x:?}");
}

/// §10.3.7 and §10.6.4: with neither inset of a pair stated the box stays at
/// its **static position** — where `static` would have put it.
///
/// The case nearly every real stylesheet takes, and the one an implementation
/// leaves out: a build that defaulted the missing insets to zero puts every
/// unpositioned `position: absolute` box in the top-left corner of the page.
#[test]
fn an_absolute_box_with_no_insets_stays_where_static_would_have_put_it() {
    let away = BoxNode::element(
        placed_at(Position::Absolute, None, None, None),
        vec![text("x")],
    );
    let tree = BoxNode::element(block(), vec![para("a"), away]);
    let laid = run(&tree, 200.0, 400.0);
    let ys = baselines(&laid, 0);
    // "a" is one twelve-point line, so the static position is twelve and the
    // box's own baseline is nine below it.
    assert!(close(ys[1], 21.0), "{ys:?}");
    assert!(close(xs(&laid, 0)[1], 0.0), "{:?}", xs(&laid, 0));
}

/// §9.6.1: *"in the case of paged media, fixed boxes are repeated on every
/// page"* — a specification's answer, not a print build's shrug.
#[test]
fn a_fixed_box_is_drawn_on_every_page() {
    let header = BoxNode::element(
        placed_at(Position::Fixed, Some(0.0), Some(0.0), None),
        vec![text("F")],
    );
    let mut children = vec![header];
    children.extend("abcdefgh".chars().map(|c| para(&c.to_string())));
    let tree = BoxNode::element(block(), children);
    let laid = run(&tree, 200.0, 30.0);
    assert!(laid.pages.len() > 1, "{} pages", laid.pages.len());
    for at in 0..laid.pages.len() {
        assert!(
            page_text(&laid, at).contains('F'),
            "page {at} has no fixed box on it: {:?}",
            page_text(&laid, at)
        );
    }
}

/// Text in one is a paragraph of its own on each page: a caller that resolves a
/// paragraph's levels over all of its runs would else read the copies as one text.
#[test]
fn a_fixed_box_has_its_own_paragraphs_on_each_page() {
    let header = placed_at(Position::Fixed, Some(0.0), Some(0.0), None);
    let mut unit = base();
    unit.display = Display::InlineBlock;
    let unit = BoxNode::element(unit, vec![text("U")]);
    let mut children = vec![para("a")];
    children.push(BoxNode::element(header, vec![para("F"), para("G"), unit]));
    children.extend("bcdefgh".chars().map(|c| para(&c.to_string())));
    let laid = run(&BoxNode::element(block(), children), 200.0, 30.0);
    assert!(laid.pages.len() > 2, "{} pages", laid.pages.len());
    let mut numbers: Vec<usize> = Vec::new();
    for page in &laid.pages {
        numbers.extend(page.runs.iter().map(|run| run.paragraph));
        assert_eq!(page.atomics.len(), 1, "the inline block is on each");
        numbers.push(page.atomics[0].unit.paragraph);
    }
    let set = numbers.len();
    assert_eq!(set, 8 + 4 * laid.pages.len());
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(numbers.len(), set, "each is a paragraph of its own");
    assert!(numbers[0] > 0);
}

/// So are they charged to the budget, but for the first: a line on each of many pages
/// is as little to write as the pages are.
#[test]
fn a_fixed_box_on_every_page_is_charged_to_the_budget() {
    let limits = Limits {
        max_layout_work: 4_000,
        ..Limits::DEFAULT
    };
    let laid = |position: Position, lines: usize| {
        let watermark = placed_at(position, Some(0.0), Some(0.0), None);
        let mut children = vec![BoxNode::element(watermark, vec![text("F")])];
        children.extend((0..lines).map(|_| para("a")));
        let tree = BoxNode::element(block(), children);
        let options = Options::new(100.0, 24.0);
        layout(&tree, &METRICS, &options, &limits).map(|laid| laid.pages.len())
    };
    assert_eq!(laid(Position::Fixed, 20), Ok(10));
    assert_eq!(laid(Position::Absolute, 200), Ok(100));
    let refused = laid(Position::Fixed, 200);
    assert!(
        matches!(refused, Err(Refusal::TooMuchLayoutWork { .. })),
        "{refused:?}"
    );
}

/// §9.9.1: `z-index` decides which of two positioned boxes is painted over the
/// other, and nothing else does.
#[test]
fn z_index_decides_which_positioned_box_is_painted_first() {
    let layered = |layer: i32, red: u8| {
        let mut style = placed_at(Position::Absolute, Some(0.0), Some(0.0), None);
        style.z_index = ZIndex::Layer(layer);
        style.background_color = Color {
            r: red,
            g: 0,
            b: 0,
            a: 255,
        };
        BoxNode::element(style, vec![text("x")])
    };
    // Written high-then-low, so a build that painted them in document order
    // gets the opposite answer.
    let tree = BoxNode::element(block(), vec![layered(5, 50), layered(1, 10)]);
    let laid = run(&tree, 200.0, 400.0);
    let reds: Vec<u8> = laid.pages[0]
        .boxes
        .iter()
        .map(|fragment| fragment.background.r)
        .filter(|red| *red == 10 || *red == 50)
        .collect();
    assert_eq!(reds, vec![10, 50], "the lower layer is painted first");
}

/// An absolutely positioned box is **never pushed** to the next page.
///
/// `css-break-3` lets a float that does not fit the page it started on move
/// whole to the next one, and that is exactly what `position: absolute`
/// forbids: pushing it is moving it, and where it is is the whole of what the
/// declaration said. So it is broken where it stands, as a float taller than a
/// page is.
#[test]
fn an_absolute_box_is_broken_rather_than_pushed() {
    let away = BoxNode::element(
        placed_at(Position::Absolute, Some(15.0), Some(0.0), None),
        vec![para("x"), para("y")],
    );
    let mut children = vec![away];
    children.extend("abcd".chars().map(|c| para(&c.to_string())));
    let tree = BoxNode::element(block(), children);
    // A thirty-point page, and a box that starts at fifteen and is twenty-four
    // points of two lines: its first line ends at twenty-seven and fits, its
    // second ends at thirty-nine and does not, and the whole of it **would**
    // fit a page of its own, which is exactly the shape `css-break-3` pushes a
    // float for. A build that shared the float's rule moves all of it to page
    // two, and page one has nothing where the stylesheet put something.
    let laid = run(&tree, 200.0, 30.0);
    assert!(
        page_text(&laid, 0).contains('x'),
        "the box was pushed off the page it was placed on: {:?}",
        page_text(&laid, 0)
    );
    assert!(
        page_text(&laid, 1).contains('y'),
        "and the rest of it is on the next page: {:?}",
        page_text(&laid, 1)
    );
}

/// [`placed_at`] with a `bottom` too, in points: its insets from the top on.
fn inset_by(position: Position, insets: [Option<f64>; 4]) -> ComputedStyle {
    let [top, right, bottom, left] = insets;
    let mut style = placed_at(position, top, left, right);
    if let Some(bottom) = bottom {
        style.inset.bottom = Inset::Length(LengthPercentage::Px(bottom));
    }
    style
}

/// An absolutely positioned box that reads `body`.
fn away(insets: [Option<f64>; 4], body: &str) -> BoxNode {
    let style = tinted(inset_by(Position::Absolute, insets));
    BoxNode::element(style, vec![text(body)])
}

/// A box that is the containing block of what is positioned in it, where the flow has it.
fn relative(change: impl FnOnce(&mut ComputedStyle), children: Vec<BoxNode>) -> BoxNode {
    let mut style = placed_at(Position::Relative, None, None, None);
    change(&mut style);
    BoxNode::element(style, children)
}

/// What a page of 200 by 400 is of that `children` are on.
fn laid_on_a_page(children: Vec<BoxNode>) -> Layout {
    let tree = BoxNode::element(block(), children);
    let laid = run(&tree, 200.0, 400.0);
    conserved(&tree, &laid);
    laid
}

/// The grounds of a page in the order they are painted in: the corner and the size of each.
fn painted_grounds(laid: &Layout, page: usize) -> Vec<(f64, f64, f64, f64)> {
    let boxes = laid.pages[page].boxes.iter();
    boxes
        .filter(|part| part.background.a > 0)
        .map(|part| (part.x, part.y, part.width, part.height))
        .collect()
}

/// §10.6.4: a `bottom` is measured from where the containing block **ends**, which is where
/// its content does, or its `min-height`, or the height it states; and of its padding box.
#[test]
fn a_bottom_is_measured_from_where_the_containing_block_ends() {
    let top = |change: &dyn Fn(&mut ComputedStyle)| {
        let children = vec![
            away([None, None, Some(4.0), Some(0.0)], "x"),
            para("a"),
            para("b"),
        ];
        let laid = laid_on_a_page(vec![para("over"), relative(change, children)]);
        placed(&laid, "x").1
    };
    // A line over it, and 24 high less a line and the 4.
    assert_eq!(top(&|_| {}), 12.0 + 24.0 - 12.0 - 4.0);
    assert_eq!(top(&|style| style.height = basis(100.0)), 12.0 + 84.0);
    assert_eq!(top(&|style| style.min_height = min_px(60.0)), 12.0 + 44.0);
    let padded = |style: &mut ComputedStyle| {
        style.padding.bottom = LengthPercentage::Px(30.0);
        style.border_width.bottom = 5.0;
        style.border_style.bottom = BorderStyle::Solid;
    };
    assert_eq!(top(&padded), 12.0 + 24.0 + 30.0 - 12.0 - 4.0);
}

/// The top edge of a containing block is where its margins end, those of what is in it that
/// collapse with them included (§8.3.1), though what is placed in it is met before that is
/// known.
#[test]
fn what_is_placed_in_a_box_is_under_the_margins_over_it() {
    let mut low = block();
    low.margin.top = px(30.0);
    let low = BoxNode::element(low, vec![text("b")]);
    for insets in [[Some(0.0), None, None, Some(0.0)], [None; 4]] {
        let children = vec![away(insets, "x"), low.clone()];
        let round = relative(|style| style.margin.top = px(10.0), children);
        let laid = laid_on_a_page(vec![para("a"), round]);
        assert_eq!(placed(&laid, "b"), (0.0, 42.0));
        assert_eq!(placed(&laid, "x"), (0.0, 42.0), "{insets:?}");
    }
}

/// §9.4.3: a box that is positioned relatively takes what is placed in it along, however
/// deep that is, and not what is placed against a page.
#[test]
fn a_relative_offset_moves_what_is_placed_in_the_box() {
    let moved = |style: &mut ComputedStyle| {
        style.inset.top = Inset::Length(LengthPercentage::Px(40.0));
        style.inset.left = Inset::Length(LengthPercentage::Px(30.0));
    };
    let inner = away([Some(1.0), None, None, Some(2.0)], "y");
    let mut outer = away([Some(0.0), None, None, Some(0.0)], "x");
    if let Content::Children(children) = &mut outer.content {
        children.push(inner);
    }
    let fixed =
        |insets, body| BoxNode::element(inset_by(Position::Fixed, insets), vec![text(body)]);
    let children = vec![
        outer,
        fixed([Some(5.0), None, None, Some(6.0)], "page"),
        fixed([Some(5.0), None, None, None], "column"),
        para("a"),
    ];
    let laid = laid_on_a_page(vec![relative(moved, children)]);
    assert_eq!(placed(&laid, "a"), (30.0, 40.0));
    assert_eq!(placed(&laid, "x"), (30.0, 40.0));
    assert_eq!(placed(&laid, "y"), (32.0, 41.0));
    assert_eq!(placed(&laid, "page"), (6.0, 5.0));
    // Its place across is the one it has in the flow, which moves.
    assert_eq!(placed(&laid, "column"), (30.0, 5.0));
}

/// A table's cell is where its row is, and as high as that: which is known when the row is.
#[test]
fn what_is_placed_in_a_cell_goes_by_the_cell() {
    let corner = |insets: [Option<f64>; 4], align: VerticalAlign| {
        let mut cell = placed_at(Position::Relative, None, None, None);
        cell.display = Display::TableCell;
        cell.vertical_align = align;
        let cell = BoxNode::element(cell, vec![away(insets, "x"), text("two")]);
        let mut tall = styled(Display::TableCell);
        tall.height = basis(60.0);
        let row = row_of(vec![BoxNode::element(tall, vec![text("one")]), cell]);
        let laid = laid_on_a_page(vec![para("a"), table_of(vec![row])]);
        let is_between = insets[0].is_some() && insets[2].is_some();
        let height = if is_between { 60.0 } else { 12.0 };
        assert_eq!(painted_grounds(&laid, 0)[0].3, height, "{insets:?}");
        placed(&laid, "x")
    };
    let top = [Some(0.0), None, None, Some(0.0)];
    assert_eq!(corner(top, VerticalAlign::Top), (30.0, 12.0));
    assert_eq!(corner(top, VerticalAlign::Middle), (30.0, 12.0));
    let bottom = [None, Some(0.0), Some(0.0), None];
    assert_eq!(corner(bottom, VerticalAlign::Top), (50.0, 60.0));
    // As high as the row, and as wide as its content.
    let both = [Some(0.0), None, Some(0.0), Some(0.0)];
    assert_eq!(corner(both, VerticalAlign::Middle), (30.0, 12.0));
    // Where the flow has it is where the content is.
    assert_eq!(corner([None; 4], VerticalAlign::Top), (30.0, 12.0));
    assert_eq!(corner([None; 4], VerticalAlign::Middle), (30.0, 36.0));
}

/// What is placed in a float, a box on a line, a column or a flex item goes with that to
/// where it is set, wherever its containing block is.
#[test]
fn what_is_out_of_the_flow_goes_with_the_flow_that_it_is_in() {
    let static_box = || away([None; 4], "x");
    let right = || {
        let children = vec![static_box(), text("ab")];
        BoxNode::element(floated(Float::Right, 40.0), children)
    };
    assert_eq!(
        placed(&laid_on_a_page(vec![para("a"), right()]), "x"),
        (160.0, 12.0)
    );
    let around = relative(|_| {}, vec![para("a"), right()]);
    assert_eq!(placed(&laid_on_a_page(vec![around]), "x"), (160.0, 12.0));

    let mut unit = base();
    unit.display = Display::InlineBlock;
    let unit = BoxNode::element(unit, vec![static_box(), para("b"), para("c")]);
    let line = BoxNode::element(block(), vec![text("abc"), unit]);
    let laid = laid_on_a_page(vec![line]);
    assert_eq!(placed(&laid, "b"), (30.0, 0.0));
    assert_eq!(placed(&laid, "x"), (30.0, 0.0));

    let columns = multicol(Some(2), None, Some(10.0));
    let children = vec![para("one"), static_box(), para("two")];
    let laid = laid_on_a_page(vec![para("a"), BoxNode::element(columns, children)]);
    assert_eq!(placed(&laid, "two"), (105.0, 12.0));
    assert_eq!(placed(&laid, "x"), (105.0, 12.0));

    for direction in [FlexDirection::Row, FlexDirection::Column] {
        let container = flex_container(direction, FlexWrap::NoWrap);
        let mut item = block();
        item.margin.left = px(7.0);
        let item = BoxNode::element(item, vec![static_box(), text("item")]);
        let away = away([Some(100.0), None, None, Some(100.0)], "far");
        let last = BoxNode::element(block(), vec![away, text("last")]);
        let children = vec![flex_item("a", 0.0, 0.0, Size::Auto), item, last];
        let laid = laid_on_a_page(vec![BoxNode::element(container, children)]);
        assert_eq!(placed(&laid, "x"), placed(&laid, "item"), "{direction:?}");
        assert_eq!(placed(&laid, "far"), (100.0, 100.0), "{direction:?}");
    }
}

/// §10.3.7 and §10.6.4: a box between a `left` and a `right`, or a `top` and a `bottom`, is
/// as large as they leave it where it states no size of its own, and §10.5 has a percentage
/// be of the containing block's height: **which is what that comes to**, stated or not.
#[test]
fn a_box_is_sized_by_how_high_its_containing_block_comes_to_be() {
    let sized = |change: &dyn Fn(&mut ComputedStyle), stated: Option<f64>| {
        let mut style = tinted(inset_by(
            Position::Absolute,
            [Some(10.0), None, None, Some(0.0)],
        ));
        change(&mut style);
        let children = vec![BoxNode::element(style, vec![text("x")]), para("a")];
        let set = |style: &mut ComputedStyle| {
            style.padding.top = LengthPercentage::Px(88.0);
            style.height = stated.map_or(Size::Auto, basis);
        };
        let laid = laid_on_a_page(vec![relative(set, children)]);
        painted_grounds(&laid, 0)[0]
    };
    let percent = |of: f64| LengthPercentage::Percent(of);
    // 88 and a line, or 88 and 112.
    for (stated, height) in [(None, 100.0), (Some(112.0), 200.0)] {
        let bottom = |style: &mut ComputedStyle| {
            style.inset.bottom = Inset::Length(LengthPercentage::Px(10.0));
        };
        assert_eq!(sized(&bottom, stated), (0.0, 10.0, 10.0, height - 20.0));
        let half = |style: &mut ComputedStyle| style.height = Size::Length(percent(50.0));
        assert_eq!(sized(&half, stated), (0.0, 10.0, 10.0, height / 2.0));
        let least = |style: &mut ComputedStyle| {
            style.min_height = MinSize::Length(percent(30.0));
        };
        assert_eq!(sized(&least, stated), (0.0, 10.0, 10.0, height * 0.3));
        let most = |style: &mut ComputedStyle| {
            bottom(style);
            style.max_height = MaxSize::Length(percent(25.0));
        };
        assert_eq!(sized(&most, stated), (0.0, 10.0, 10.0, height / 4.0));
    }
    // Its own edges are part of what it is given.
    let edged = |style: &mut ComputedStyle| {
        style.inset.bottom = Inset::Length(LengthPercentage::Px(10.0));
        style.padding.top = LengthPercentage::Px(5.0);
        style.margin.bottom = px(15.0);
    };
    assert_eq!(sized(&edged, None), (0.0, 10.0, 10.0, 65.0));
}

/// What is laid out a second time is read where it was the first, and what there is to say of
/// it is said once.
#[test]
fn a_box_that_is_laid_out_again_reads_and_warns_as_one_that_is_not() {
    let mut narrow = block();
    narrow.width = basis(5.0);
    let children = vec![BoxNode::element(narrow, vec![text("x")]), para("y")];
    let laid = |insets: [Option<f64>; 4]| {
        let style = inset_by(Position::Absolute, insets);
        let away = BoxNode::element(style, children.clone());
        let round = relative(|_| {}, vec![para("a"), away, para("b")]);
        laid_on_a_page(vec![round, para("c")])
    };
    let (twice, once) = (
        laid([Some(0.0); 4]),
        laid([Some(0.0), Some(0.0), None, Some(0.0)]),
    );
    for laid in [twice, once] {
        assert_eq!(laid.text(), "axybc");
        assert_eq!(laid.warnings, [(Warning::LineOverflowed, 1)]);
    }
}

/// A picture between two insets has its own size and its `auto` margins what is left of it
/// (§10.3.8, §10.6.5), as a box has that states one.
#[test]
fn auto_margins_centre_a_box_that_is_out_of_the_flow() {
    let mut style = tinted(inset_by(Position::Absolute, [Some(0.0); 4]));
    style.margin = Sides::all(MarginValue::Auto);
    let ground = |node: BoxNode, height: Size| {
        let round = relative(|style| style.height = height, vec![node, para("a")]);
        painted_grounds(&laid_on_a_page(vec![round]), 0)[0]
    };
    let picture = BoxNode::replaced(style.clone(), WIDE);
    // 400 by 100, wider than what it is in: at the left, and as far over it as under it.
    assert_eq!(ground(picture, basis(60.0)), (0.0, -20.0, 400.0, 100.0));
    style.width = basis(100.0);
    style.height = basis(50.0);
    let stated = BoxNode::element(style.clone(), vec![text("x")]);
    assert_eq!(ground(stated, basis(350.0)), (50.0, 150.0, 100.0, 50.0));
    // In one that is as high as its content the same is found once that has ended.
    style.height = basis(4.0);
    let stated = BoxNode::element(style, Vec::new());
    assert_eq!(ground(stated, Size::Auto), (50.0, 4.0, 100.0, 4.0));
}

/// §10.3.7: a box with neither inset is as wide as its content where that fits into what is
/// left **after where it stands**, though in a flow of its own that is not known at first.
#[test]
fn a_box_where_the_flow_has_it_fits_into_what_is_left_after_that() {
    let words = "aaaa bbbb cccc dddd";
    let mut lead = block();
    lead.margin.left = px(120.0);
    let in_a_float =
        |node: BoxNode| BoxNode::element(floated(Float::Right, 80.0), vec![node, text("ab")]);
    let static_box = || away([None; 4], words);
    let cases = [
        BoxNode::element(lead, vec![static_box(), text("ab")]),
        in_a_float(static_box()),
        relative(|_| {}, vec![in_a_float(static_box()), para("a")]),
    ];
    for case in cases {
        let laid = laid_on_a_page(vec![case]);
        // Of a line and nineteen letters, in 80 points.
        assert_eq!(painted_grounds(&laid, 0), [(120.0, 0.0, 80.0, 48.0)]);
    }
}

/// Appendix E: what is painted over what among boxes that are in one another. One with a
/// `z-index` holds all that is in it, and of one without the boxes in it are painted by their
/// own layers in the context round it; and each is under what is in it.
#[test]
fn a_box_with_a_z_index_holds_what_is_positioned_in_it() {
    // Each is told by its left edge.
    let boxed = |left: f64, z: ZIndex, children: Vec<BoxNode>| {
        let mut style = tinted(inset_by(
            Position::Absolute,
            [Some(0.0), None, None, Some(left)],
        ));
        style.z_index = z;
        BoxNode::element(style, children)
    };
    let order = |children: Vec<BoxNode>| -> Vec<f64> {
        let laid = laid_on_a_page(children);
        let grounds = painted_grounds(&laid, 0);
        grounds.iter().map(|(x, ..)| *x).collect()
    };
    let leaf = |left: f64, z: ZIndex| boxed(left, z, vec![text("x")]);
    let (auto, layer) = (ZIndex::Auto, ZIndex::Layer);
    // The first holds a box of a high layer, under the second as it is itself.
    let held = vec![
        boxed(10.0, layer(1), vec![leaf(20.0, layer(9))]),
        leaf(50.0, layer(2)),
    ];
    assert_eq!(order(held), [10.0, 30.0, 50.0]);
    // Held by nothing, that box is over the second.
    let loose = vec![
        boxed(10.0, auto, vec![leaf(20.0, layer(9))]),
        leaf(50.0, layer(2)),
    ];
    assert_eq!(order(loose), [10.0, 50.0, 30.0]);
    // A box under all is painted before the one that it is in only where that holds none.
    let under = |z| vec![boxed(10.0, z, vec![leaf(20.0, layer(-1))])];
    assert_eq!(order(under(auto)), [30.0, 10.0]);
    assert_eq!(order(under(layer(0))), [10.0, 30.0]);
    // Of one layer, and with no text: as the document has them.
    let empty = |left: f64, children: Vec<BoxNode>| {
        let mut node = boxed(left, ZIndex::Auto, children);
        node.style.height = basis(5.0);
        node.style.width = basis(5.0);
        node
    };
    let nests = vec![
        empty(10.0, vec![empty(1.0, Vec::new())]),
        empty(20.0, vec![empty(1.0, Vec::new())]),
    ];
    assert_eq!(order(nests), [10.0, 11.0, 20.0, 21.0]);
}

/// §9.6.1: what is positioned in a `fixed` box is on every page with it, and what is `fixed`
/// in a box that is not is on every page without that.
#[test]
fn what_is_in_a_fixed_box_is_on_every_page_as_that_is() {
    let mut header = BoxNode::element(
        inset_by(Position::Fixed, [Some(2.0), None, None, Some(50.0)]),
        vec![text("F")],
    );
    if let Content::Children(children) = &mut header.content {
        children.push(away([Some(1.0), None, None, Some(10.0)], "x"));
    }
    let children = vec![header, para("a"), para("b"), para("c"), para("d")];
    let laid = run(&BoxNode::element(block(), children), 200.0, 24.0);
    assert_eq!(laid.pages.len(), 2);
    for page in &laid.pages {
        let at = |body: &str| {
            let run = page.runs.iter().find(|run| run.text == body);
            run.map(|run| (run.x, run.y - BASELINE))
        };
        assert_eq!(at("F"), Some((50.0, 2.0)));
        assert_eq!(at("x"), Some((60.0, 3.0)));
    }
}

/// A page with nothing on it but what is on every page has that.
#[test]
fn a_page_with_only_a_fixed_box_on_it_has_the_box() {
    let only = inset_by(Position::Fixed, [Some(2.0), None, None, Some(50.0)]);
    let only = BoxNode::element(only, vec![text("F")]);
    let laid = laid_on_a_page(vec![only]);
    assert_eq!(laid.pages.len(), 1);
    assert_eq!(placed(&laid, "F"), (50.0, 2.0));
}

/// A `fixed` box with no `top` and no `bottom` is on every page where it is on the one that
/// the flow has it on, and not as far down the page as the flow has come.
#[test]
fn a_fixed_box_that_states_no_place_is_where_the_flow_has_it_on_its_page() {
    let fixed = |body: &str| {
        let style = placed_at(Position::Fixed, None, None, Some(0.0));
        BoxNode::element(style, vec![text(body)])
    };
    // Two lines to a page: on the second, under its first line, and at the top of the third.
    let children = vec![
        para("a"),
        para("b"),
        para("c"),
        fixed("F"),
        para("d"),
        fixed("G"),
        para("e"),
    ];
    let laid = run(&BoxNode::element(block(), children), 200.0, 30.0);
    assert_eq!(laid.pages.len(), 3);
    for page in &laid.pages {
        let at = |body: &str| {
            let run = page.runs.iter().find(|run| run.text == body);
            run.map(|run| (run.x, run.y - BASELINE))
        };
        assert_eq!(at("F"), Some((190.0, 12.0)));
        assert_eq!(at("G"), Some((190.0, 0.0)));
    }
}

/// `css-flexbox-1` §4.1: a child that is out of the flow is no item, so there is no gap
/// beside it and nothing goes round it, and where the flow would have it is where it would be
/// as the only one.
#[test]
fn a_flex_containers_child_out_of_the_flow_is_no_item() {
    let laid = |change: &dyn Fn(&mut ComputedStyle), others: bool| {
        let mut container = flex_container(FlexDirection::Row, FlexWrap::NoWrap);
        container.height = basis(100.0);
        container.column_gap = tinker_pdf_css::property::Gap::Length(LengthPercentage::Px(10.0));
        change(&mut container);
        let mut children = vec![away([None; 4], "xx")];
        if others {
            children.insert(0, flex_item("a", 0.0, 0.0, Size::Auto));
            children.push(flex_item("b", 0.0, 0.0, Size::Auto));
        }
        laid_on_a_page(vec![BoxNode::element(container, children)])
    };
    let between = |style: &mut ComputedStyle| {
        style.justify_content = JustifyContent::SpaceBetween;
        style.align_items = AlignItems::FlexEnd;
    };
    let two = laid(&between, true);
    assert_eq!(placed(&two, "a"), (0.0, 88.0));
    assert_eq!(placed(&two, "b"), (190.0, 88.0));
    assert_eq!(placed(&two, "xx"), (0.0, 88.0));
    assert_eq!(
        laid(&between, true).text(),
        "axxb",
        "it reads where it was written"
    );
    let centred = |style: &mut ComputedStyle| {
        style.justify_content = JustifyContent::Center;
        style.align_items = AlignItems::Center;
    };
    for others in [true, false] {
        assert_eq!(placed(&laid(&centred, others), "xx"), (90.0, 44.0));
        let column = |style: &mut ComputedStyle| {
            centred(style);
            style.flex_direction = FlexDirection::Column;
        };
        assert_eq!(placed(&laid(&column, others), "xx"), (90.0, 44.0));
        let end = |style: &mut ComputedStyle| {
            style.justify_content = JustifyContent::FlexEnd;
        };
        assert_eq!(placed(&laid(&end, others), "xx"), (180.0, 0.0));
        let reversed = |style: &mut ComputedStyle| {
            style.flex_direction = FlexDirection::RowReverse;
        };
        assert_eq!(placed(&laid(&reversed, others), "xx"), (180.0, 0.0));
    }
}

/// §11.1.1: a box that clips cuts what is placed in it, on every side, and not what is
/// placed against a box round it.
#[test]
fn a_clip_cuts_what_is_placed_in_the_box() {
    use tinker_pdf_css::property::Overflow;
    let is_cut = |position: Position, insets: [Option<f64>; 4]| {
        let mut style = overflowing(Overflow::Hidden);
        style.position = position;
        style.width = basis(50.0);
        style.height = basis(40.0);
        style.margin.top = px(20.0);
        style.margin.left = px(20.0);
        let children = vec![away(insets, "xx")];
        let round = BoxNode::element(style, children).with_anchor(7);
        let laid = laid_on_a_page(vec![round]);
        !laid.pages[0].clips.is_empty()
    };
    let relative = Position::Relative;
    assert!(!is_cut(relative, [Some(0.0); 4]));
    assert!(!is_cut(relative, [None, Some(0.0), Some(0.0), None]));
    for insets in [
        [Some(-1.0), None, None, Some(0.0)],
        [None, None, Some(-1.0), Some(0.0)],
        [Some(0.0), None, None, Some(-1.0)],
        [Some(0.0), Some(-1.0), None, None],
    ] {
        assert!(is_cut(relative, insets), "{insets:?}");
        assert!(!is_cut(Position::Static, insets), "{insets:?}");
    }
    // And what a relative offset moves out of it, down as well as across.
    for (top, left) in [(-3.0, 0.0), (30.0, 0.0), (0.0, -3.0)] {
        let children = vec![BoxNode::element(
            placed_at(relative, Some(top), Some(left), None),
            vec![text("a")],
        )];
        let mut style = overflowing(Overflow::Hidden);
        style.height = basis(40.0);
        let round = BoxNode::element(style, children).with_anchor(7);
        let laid = laid_on_a_page(vec![round]);
        assert_eq!(laid.pages[0].clips.len(), 1, "{top} {left}");
    }
}

/// A box that is measured by a height which is not known when it is met is laid out a second
/// time, from a copy of what it holds. A nest of them to the depth cap is laid out on a thread
/// that has the stack of one nobody asked more for, and what is in it is laid out once for
/// each such box round it and not twice as often for each.
#[test]
fn a_nest_of_boxes_that_are_laid_out_again_reaches_the_depth_cap() {
    let stack = if cfg!(debug_assertions) { 4 } else { 2 } << 20;
    let work = || {
        let between = inset_by(Position::Absolute, [Some(0.0), None, Some(0.0), Some(0.0)]);
        let round = placed_at(Position::Relative, None, None, None);
        let mut node = para("z");
        for _ in 0..(Limits::DEFAULT.max_depth / 2 - 2) {
            node = BoxNode::element(between.clone(), vec![node]);
            node = BoxNode::element(round.clone(), vec![node, para("a")]);
        }
        let options = Options::new(200.0, 400.0);
        let limits = Limits {
            max_boxes: 200_000,
            ..Limits::DEFAULT
        };
        let laid = layout(&node, &METRICS, &options, &limits);
        laid.map(|laid| (placed(&laid, "z"), laid.text().len()))
    };
    let thread = std::thread::Builder::new().stack_size(stack).spawn(work);
    let laid = thread.expect("a thread").join().expect("no panic");
    let read = Limits::DEFAULT.max_depth / 2 - 1;
    assert_eq!(laid, Ok(((0.0, 0.0), read)));
}

// ---- `css-multicol-1`, the multi-column container --------------------------
//
// Two hundred points of container, ten-point text, twelve-point lines
// throughout. A paragraph of one word is one line and twelve points tall.

/// A multi-column container at a stated count, width and gap.
fn multicol(count: Option<u16>, width: Option<f64>, gap: Option<f64>) -> ComputedStyle {
    let mut style = block();
    style.column_count = match count {
        Some(count) => ColumnCount::Count(count),
        None => ColumnCount::Auto,
    };
    style.column_width = match width {
        Some(width) => ColumnWidth::Px(width),
        None => ColumnWidth::Auto,
    };
    if let Some(gap) = gap {
        style.column_gap = tinker_pdf_css::property::Gap::Length(LengthPercentage::Px(gap));
    }
    style
}

/// Four one-line paragraphs, which is forty-eight points of content.
fn four_paragraphs() -> Vec<BoxNode> {
    vec![para("a"), para("b"), para("c"), para("d")]
}

/// §3.4 and §4 together: two columns of a two-hundred-point box with no gap
/// are a hundred points each, and forty-eight points of content is balanced
/// twenty-four and twenty-four.
///
/// Both halves in one fixture on purpose — the geometry and the balance are
/// separately asserted below, and what this one holds is that they agree.
#[test]
fn two_columns_split_the_box_and_the_content_evenly() {
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            multicol(Some(2), None, Some(0.0)),
            four_paragraphs(),
        )],
    );
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(xs(&laid, 0), vec![0.0, 0.0, 100.0, 100.0]);
    assert_eq!(baselines(&laid, 0), vec![9.0, 21.0, 9.0, 21.0]);
    // And the text still reads in document order, which is the whole reason a
    // container is one item rather than its columns spliced into the flow.
    assert_eq!(laid.text(), "abcd");
}

/// §3.4: `column-width` alone decides the **count**, and the used width is the
/// box's share rather than the length that was asked for.
///
/// Sixty points into two hundred with no gap is three columns, and three
/// columns of two hundred points is sixty-six and two thirds each — not sixty
/// with twenty left over. A build that used the stated width leaves a ragged
/// right edge on every book that writes `column-width`.
#[test]
fn a_column_width_decides_the_count_and_not_the_used_width() {
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            multicol(None, Some(60.0), Some(0.0)),
            vec![para("a"), para("b"), para("c")],
        )],
    );
    let laid = run(&tree, 200.0, 400.0);
    let x = xs(&laid, 0);
    assert_eq!(x.len(), 3, "{x:?}");
    assert!(close(x[0], 0.0), "{x:?}");
    assert!(close(x[1], 200.0 / 3.0), "{x:?}");
    assert!(close(x[2], 400.0 / 3.0), "{x:?}");
}

/// §3.4's fit counts the gaps **between** the columns and not after the last
/// one, which is what the `+ gap` in `floor((available + gap) / (width + gap))`
/// is for.
///
/// A hundred and sixty points, forty-point columns, twenty-point gaps: three
/// columns and two gaps is a hundred and sixty exactly, so three fit. A build
/// that divided by the step without adding the gap back finds two — and the
/// book gets two seventy-point columns where its stylesheet asked for three of
/// forty. The fixture is the boundary case because the boundary is the whole
/// of what the term does.
#[test]
fn the_column_fit_counts_the_gaps_between_the_columns() {
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            multicol(None, Some(40.0), Some(20.0)),
            vec![para("a"), para("b"), para("c")],
        )],
    );
    let laid = run(&tree, 160.0, 400.0);
    assert_eq!(xs(&laid, 0), vec![0.0, 60.0, 120.0]);
}

/// §3.4: with **both** stated the count is the smaller of the two answers, and
/// the width is still the box's share.
///
/// Three columns would fit and two were asked for, so it is two of a hundred —
/// not two of sixty, and not three.
#[test]
fn both_column_properties_take_the_smaller_count() {
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            multicol(Some(2), Some(60.0), Some(0.0)),
            four_paragraphs(),
        )],
    );
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(xs(&laid, 0), vec![0.0, 0.0, 100.0, 100.0]);
}

/// `css-align-3` §8.1: `column-gap: normal` is **one em in a multi-column
/// container** and zero everywhere else, which is why the value is carried to
/// layout unresolved.
///
/// Ten-point text, so ten points of gap: two columns of ninety-five, and the
/// second starts at a hundred and five.
#[test]
fn a_normal_column_gap_is_one_em() {
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            multicol(Some(2), None, None),
            four_paragraphs(),
        )],
    );
    let laid = run(&tree, 200.0, 400.0);
    let x = xs(&laid, 0);
    assert_eq!(x, vec![0.0, 0.0, 105.0, 105.0], "{x:?}");
}

/// §4: `column-fill: auto` fills each column in turn, so a container with no
/// stated height puts all of it in the first.
///
/// The other value is the initial one and is asserted above; this is the half
/// that says the property is read at all.
#[test]
fn column_fill_auto_puts_everything_in_the_first_column() {
    let mut style = multicol(Some(2), None, Some(0.0));
    style.column_fill = ColumnFill::Auto;
    let tree = BoxNode::element(block(), vec![BoxNode::element(style, four_paragraphs())]);
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(xs(&laid, 0), vec![0.0, 0.0, 0.0, 0.0]);
    assert_eq!(baselines(&laid, 0), vec![9.0, 21.0, 33.0, 45.0]);
}

/// A container of `columns` columns a hundred points apart that are filled one after
/// another, with a line for each letter of `lines`, and a line reading `z` under it.
fn filled_in_turn(columns: u16, lines: &str, state: impl Fn(&mut ComputedStyle)) -> BoxNode {
    let mut style = multicol(Some(columns), None, Some(20.0));
    style.width = basis(f64::from(columns) * 100.0 - 20.0);
    style.column_fill = ColumnFill::Auto;
    state(&mut style);
    let lines = lines.chars().map(|c| para(&c.to_string())).collect();
    BoxNode::element(block(), vec![BoxNode::element(style, lines), para("z")])
}

/// §7: where the box states its height, or the most that it may have, `auto` fills
/// each column to that before there is anything in the next. Two lines of twelve
/// points are in the thirty here, and the box is as high as it is stated to be, the
/// last column short of it.
#[test]
fn columns_are_filled_one_after_another_to_the_height_of_their_box() {
    let places = |state: &dyn Fn(&mut ComputedStyle)| {
        let tree = filled_in_turn(3, "abcde", state);
        let laid = run(&tree, 400.0, 400.0);
        assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
        assert_eq!(laid.text(), "abcdez");
        ["a", "b", "c", "d", "e", "z"].map(|line| placed(&laid, line))
    };
    let columns = [
        (0.0, 0.0),
        (0.0, 12.0),
        (100.0, 0.0),
        (100.0, 12.0),
        (200.0, 0.0),
    ];
    let stated = places(&|style| style.height = basis(30.0));
    assert_eq!(stated[..5], columns);
    assert_eq!(stated[5], (0.0, 30.0));
    let raised = places(&|style| {
        style.height = basis(10.0);
        style.min_height = min_px(30.0);
    });
    assert_eq!(raised, stated);
    let lowered = places(&|style| {
        style.height = basis(90.0);
        style.max_height = max_px(30.0);
    });
    assert_eq!(lowered, stated);
    // The most is not the least: the box is as high as its columns.
    let most = places(&|style| style.max_height = max_px(30.0));
    assert_eq!(most[..5], columns);
    assert_eq!(most[5], (0.0, 24.0));
    // And a least is no height to fill a column to.
    let least = places(&|style| style.min_height = min_px(30.0));
    assert_eq!(least[4], (0.0, 48.0));
}

/// What a container's columns do not hold at the height that it states goes on in as
/// many under them, as it does where a page ends: beside the box no page shows it.
#[test]
fn what_does_not_fit_the_columns_goes_on_in_more_under_them() {
    let tree = filled_in_turn(2, "abcdefg", |style| style.height = basis(24.0));
    let laid = run(&tree, 400.0, 400.0);
    assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
    assert_eq!(laid.text(), "abcdefgz");
    for (line, place) in [
        ("a", (0.0, 0.0)),
        ("d", (100.0, 12.0)),
        ("e", (0.0, 24.0)),
        ("f", (0.0, 36.0)),
        ("g", (100.0, 24.0)),
        ("z", (0.0, 48.0)),
    ] {
        assert_eq!(placed(&laid, line), place, "{line}");
    }
}

/// §6.1: what is before a box over all of the columns is balanced across them,
/// whatever `column-fill` says. What is after it is filled to what is left of the
/// height, here thirty-six points of sixty.
#[test]
fn columns_are_balanced_above_a_box_over_all_of_them_and_filled_below_it() {
    let mut tree = filled_in_turn(2, "abscdef", |style| style.height = basis(60.0));
    let Content::Children(boxes) = &mut tree.content else {
        unreachable!("it holds the container and a line");
    };
    let Content::Children(lines) = &mut boxes[0].content else {
        unreachable!("it holds its lines");
    };
    lines[2].style.column_span = ColumnSpan::All;
    let laid = run(&tree, 400.0, 400.0);
    assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
    assert_eq!(laid.text(), "abscdefz");
    for (line, place) in [
        ("a", (0.0, 0.0)),
        ("b", (100.0, 0.0)),
        ("s", (0.0, 12.0)),
        ("c", (0.0, 24.0)),
        ("d", (0.0, 36.0)),
        ("e", (0.0, 48.0)),
        ("f", (100.0, 24.0)),
        ("z", (0.0, 60.0)),
    ] {
        assert_eq!(placed(&laid, line), place, "{line}");
    }
}

/// A container that is stated to be higher than a page has columns as high as the
/// page on the first, and on the next as high as is left: fifteen points of
/// forty-five, for one line. What is past its height is in columns of a page again.
#[test]
fn a_container_higher_than_a_page_fills_the_columns_of_each() {
    let tree = filled_in_turn(2, "abcdefghij", |style| style.height = basis(45.0));
    let laid = run(&tree, 400.0, 30.0);
    let pages: Vec<String> = (0..laid.pages.len())
        .map(|page| page_text(&laid, page))
        .collect();
    assert_eq!(pages, ["abcd", "ef", "ghij", "z"]);
    assert_eq!(placed(&laid, "e"), (0.0, 0.0));
    assert_eq!(placed(&laid, "f"), (100.0, 0.0));
}

/// What is on each page of a flow two hundred points wide that has a line for each
/// letter of `over`, then a container of two columns that holds `content`, then a line
/// reading `z`.
fn over_pages(
    height: f64,
    over: &str,
    content: Vec<BoxNode>,
    state: impl Fn(&mut ComputedStyle),
) -> (Layout, Vec<String>) {
    let mut style = multicol(Some(2), None, Some(0.0));
    state(&mut style);
    let mut children: Vec<BoxNode> = over.chars().map(|c| para(&c.to_string())).collect();
    children.push(BoxNode::element(style, content));
    children.push(para("z"));
    let laid = run(&BoxNode::element(block(), children), 200.0, height);
    assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
    let pages = (0..laid.pages.len()).map(|page| page_text(&laid, page));
    let pages = pages.collect();
    (laid, pages)
}

fn lines_of(letters: &str) -> Vec<BoxNode> {
    letters.chars().map(|c| para(&c.to_string())).collect()
}

/// §7 and §8.1: a container goes on over pages in columns as high as each has room for,
/// what is left of the one that it begins on and then a page, and only those on the
/// last are balanced. Five lines to a page here, one of them over the container.
#[test]
fn a_container_begins_where_it_stands_and_only_its_last_page_is_balanced() {
    let (laid, pages) = over_pages(60.0, "T", lines_of("abcdefghij"), |_| {});
    assert_eq!(pages, ["Tabcdefgh", "ijz"]);
    for (line, place) in [
        ("a", (0.0, 12.0)),
        ("d", (0.0, 48.0)),
        ("e", (100.0, 12.0)),
        ("h", (100.0, 48.0)),
        ("i", (0.0, 0.0)),
        ("j", (100.0, 0.0)),
        ("z", (0.0, 12.0)),
    ] {
        assert_eq!(placed(&laid, line), place, "{line}");
    }
    // Pages that are its own are full, and what fits under what is over it is balanced
    // there, as it is on no more than one page.
    let (laid, pages) = over_pages(30.0, "", lines_of("abcdefghijk"), |_| {});
    assert_eq!(pages, ["abcd", "efgh", "ijk", "z"]);
    assert_eq!(placed(&laid, "k"), (100.0, 0.0));
    let (laid, pages) = over_pages(60.0, "TU", lines_of("abcdef"), |_| {});
    assert_eq!(pages, ["TUabcdef", "z"]);
    assert_eq!(placed(&laid, "d"), (100.0, 24.0));
}

/// Where there is no room for a line in each column, or for as many lines of a
/// paragraph as are to be together, a container begins the next page, and under what
/// is not to be parted from it.
#[test]
fn a_container_with_no_room_for_its_first_lines_begins_the_next_page() {
    let (_, pages) = over_pages(30.0, "TU", lines_of("abcdef"), |_| {});
    assert_eq!(pages, ["TU", "abcd", "efz"]);

    // One line of three is alone, and two are not.
    let words = || vec![para("aaaaaaaa bbbbbbbb cccccccc dddddddd eeeeeeee")];
    let (_, pages) = over_pages(36.0, "TU", words(), |_| {});
    assert_eq!(
        pages,
        ["TU", "aaaaaaaabbbbbbbbccccccccddddddddeeeeeeee", "z"]
    );
    let (_, pages) = over_pages(36.0, "T", words(), |_| {});
    assert_eq!(pages[0], "Taaaaaaaabbbbbbbbccccccccdddddddd");

    let mut heading = para("H");
    heading.style.page_break_after = PageBreak::Avoid;
    let mut style = multicol(Some(2), None, Some(0.0));
    style.margin.top = px(12.0);
    let columns = BoxNode::element(style, lines_of("abcdefgh"));
    let children = vec![para("T"), para("U"), heading, columns];
    let laid = run(&BoxNode::element(block(), children), 200.0, 40.0);
    let pages: Vec<String> = (0..laid.pages.len())
        .map(|page| page_text(&laid, page))
        .collect();
    assert_eq!(pages, ["TU", "Hab", "cdefgh"]);
    assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
}

/// A container that is not to be broken is moved whole where a page holds it, and one
/// that no page holds begins where it stands.
#[test]
fn a_container_that_is_not_to_be_broken_is_moved_whole() {
    let whole = |style: &mut ComputedStyle| style.page_break_inside = PageBreakInside::Avoid;
    let (laid, pages) = over_pages(60.0, "T", lines_of("abcdefghij"), whole);
    assert_eq!(pages, ["T", "abcdefghij", "z"]);
    assert_eq!(placed(&laid, "f"), (100.0, 0.0));
    let (_, pages) = over_pages(60.0, "T", lines_of("abcdefghijkl"), whole);
    assert_eq!(pages, ["Tabcdefgh", "ijklz"]);
    // Its two sets of columns are one thing to keep.
    let stated = |style: &mut ComputedStyle| {
        whole(style);
        style.column_fill = ColumnFill::Auto;
        style.height = basis(24.0);
    };
    let (_, pages) = over_pages(60.0, "TU", lines_of("abcdefgh"), stated);
    assert_eq!(pages, ["TU", "abcdefghz"]);
}

/// The columns of a container that states its height are filled to what each page has of
/// that: of sixty points twenty-four are on the first page, and the rest on the next.
#[test]
fn a_stated_height_is_filled_from_the_page_that_it_begins_on() {
    let (laid, pages) = over_pages(48.0, "TU", lines_of("abcdefg"), |style| {
        style.column_fill = ColumnFill::Auto;
        style.height = basis(60.0);
    });
    assert_eq!(pages, ["TUabcd", "efgz"]);
    assert_eq!(placed(&laid, "c"), (100.0, 24.0));
    assert_eq!(placed(&laid, "g"), (0.0, 24.0));
    assert_eq!(placed(&laid, "z"), (0.0, 36.0));
}

/// The room that is left on a page is what the column has left there once it is cut:
/// after a break that a box asks for, and under a table that has its header over the
/// rows on each page.
#[test]
fn the_room_for_a_container_is_that_of_the_page_it_comes_to_be_on() {
    let mut chapter = para("U");
    chapter.style.page_break_before = PageBreak::Always;
    let mut header = group_of(Display::TableHeaderGroup, vec![row_of(vec![cell_of("H")])]);
    header.style.page_break_inside = PageBreakInside::Avoid;
    let rows = "123456"
        .chars()
        .map(|c| row_of(vec![cell_of(&c.to_string())]));
    let rows = group_of(Display::TableRowGroup, rows.collect());
    let table = table_of(vec![header, rows]);
    for (over, expected) in [
        (vec![para("T"), chapter], ["T", "Uabcdefgh", "ij"]),
        // The header, `5` and `6` leave two lines.
        (vec![table], ["H1234", "56abcd", "efghij"]),
    ] {
        let mut children = over;
        let style = multicol(Some(2), None, Some(0.0));
        children.push(BoxNode::element(style, lines_of("abcdefghij")));
        let laid = run(&BoxNode::element(block(), children), 200.0, 60.0);
        let pages: Vec<String> = (0..laid.pages.len())
            .map(|page| page_text(&laid, page))
            .collect();
        assert_eq!(pages, expected);
        assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
    }
}

/// Wherever on its page a container begins, however long it is and whatever number of
/// columns it has, with a box over all of them in the middle of it or not, each of its
/// lines is in a page, after the one before it, and no page is empty.
#[test]
fn a_container_is_read_whole_wherever_it_begins() {
    let letters = "abcdefghijklmnopqr";
    for (height, over, lines) in [24.0, 30.0, 47.0, 60.0]
        .into_iter()
        .flat_map(|height| (0..6).map(move |over| (height, over)))
        .flat_map(|(height, over)| (1..=letters.len()).map(move |lines| (height, over, lines)))
    {
        let (over, inside) = (&"TUVWXY"[..over], &letters[..lines]);
        for (count, avoid, spanned) in [
            (1, false, false),
            (2, false, false),
            (3, false, false),
            (2, true, false),
            (2, false, true),
        ] {
            let mut content = lines_of(inside);
            if spanned {
                content[lines / 2].style.column_span = ColumnSpan::All;
            }
            let (laid, pages) = over_pages(height, over, content, |style| {
                style.column_count = ColumnCount::Count(count);
                if avoid {
                    style.page_break_inside = PageBreakInside::Avoid;
                }
            });
            let case = format!("{over}{inside} at {height} in {count}: {pages:?}");
            assert_eq!(pages.concat(), format!("{over}{inside}z"), "{case}");
            assert!(pages.iter().all(|page| !page.is_empty()), "{case}");
            for line in pages.concat().chars() {
                let top = placed(&laid, &line.to_string()).1;
                assert!(
                    (-0.001..=height - 12.0 + 0.001).contains(&top),
                    "{line} of {case}"
                );
            }
        }
    }
}

/// §7's balance is a **search and not a division**: five lines into two columns
/// is three and two, because thirty is the shortest height that fits.
///
/// `total / count` is thirty-six halved, which is thirty — and here the two
/// agree. What a division cannot do is the case where the even share lands
/// inside a line box: seven lines is eighty-four, half is forty-two, and
/// forty-two points of column holds three lines and a half. The search returns
/// forty-eight, which is four lines and three.
#[test]
fn the_balance_is_a_search_and_lands_on_a_line_boundary() {
    let seven = vec![
        para("a"),
        para("b"),
        para("c"),
        para("d"),
        para("e"),
        para("f"),
        para("g"),
    ];
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(multicol(Some(2), None, Some(0.0)), seven)],
    );
    let laid = run(&tree, 200.0, 400.0);
    let x = xs(&laid, 0);
    let first: usize = x.iter().filter(|at| close(**at, 0.0)).count();
    assert_eq!(first, 4, "the first column does not hold four lines: {x:?}");
    assert_eq!(x.len(), 7, "{x:?}");
    assert_eq!(laid.text(), "abcdefg");
}

/// §5.1: the column rule is drawn **in the middle of the gap**, at the height
/// of the columns.
///
/// Twenty points of gap between two ninety-point columns, and a four-point
/// rule: the gap runs from ninety to a hundred and ten and the rule from
/// ninety-eight.
#[test]
fn a_column_rule_is_drawn_down_the_middle_of_the_gap() {
    let mut style = multicol(Some(2), None, Some(20.0));
    style.column_rule_width = 4.0;
    style.column_rule_style = BorderStyle::Solid;
    style.column_rule_color = Color {
        r: 7,
        g: 7,
        b: 7,
        a: 255,
    };
    let tree = BoxNode::element(block(), vec![BoxNode::element(style, four_paragraphs())]);
    let laid = run(&tree, 200.0, 400.0);
    let rule = laid.pages[0]
        .boxes
        .iter()
        .find(|fragment| fragment.background.r == 7)
        .expect("the rule was not drawn");
    assert!(close(rule.x, 98.0), "{rule:?}");
    assert!(close(rule.width, 4.0), "{rule:?}");
    assert!(close(rule.height, 24.0), "{rule:?}");
    // And there is exactly one, because one gap has one rule in it.
    assert_eq!(
        laid.pages[0]
            .boxes
            .iter()
            .filter(|fragment| fragment.background.r == 7)
            .count(),
        1
    );
}

/// §6: a `column-span: all` child **interrupts the columns**: the children
/// before it are one balanced column set, it is a block across the whole
/// container, and the children after it are a second set beneath it — so
/// two paragraphs either side of a spanning heading sit side by side above
/// and below it, and nothing is named.
#[test]
fn column_span_all_on_a_child_makes_a_column_set_either_side() {
    let mut spanning = block();
    spanning.column_span = ColumnSpan::All;
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            multicol(Some(2), None, Some(0.0)),
            vec![
                para("a"),
                para("b"),
                BoxNode::element(spanning, vec![text("span")]),
                para("c"),
                para("d"),
            ],
        )],
    );
    let laid = run(&tree, 200.0, 400.0);
    assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
    assert_eq!(laid.text(), "abspancd", "in reading order");
    let (a, b, span, c, d) = (
        placed(&laid, "a"),
        placed(&laid, "b"),
        placed(&laid, "span"),
        placed(&laid, "c"),
        placed(&laid, "d"),
    );
    assert_eq!(a, (0.0, 0.0), "the first set's first column");
    assert_eq!(b, (100.0, 0.0), "balanced into its second");
    assert_eq!(span.0, 0.0, "the spanner starts at the container's left");
    assert!(span.1 > a.1, "below the first set: {span:?}");
    assert_eq!(c.0, 0.0, "the second set begins again in column one");
    assert!(c.1 > span.1, "below the spanner: {c:?}");
    assert_eq!(d, (100.0, c.1), "and balances beside it");
}

/// A container taller than a page becomes **several column sets**, stacked —
/// and is never cut across pages.
///
/// It looked for nothing at first: a container is an `Abreast` and the page
/// cutter already cuts those at one height across every column. That geometry
/// is even right — it is what a multi-column container looks like over two
/// pages. **The reading order is not.** Cutting at one height puts the top of
/// column one and the top of column two on the same page and the bottoms of
/// both on the next, so the book reads *across* the columns instead of down
/// them, and a page's runs are sorted by a stamp that cannot repair it.
///
/// So the column height is capped at the page's and the container becomes one
/// band per page-worth of content. Each is short enough to be **moved** whole
/// rather than divided, which is what `css-break-3` §5 makes of a
/// multi-column container across a fragmentainer boundary anyway.
#[test]
fn a_multi_column_container_taller_than_a_page_becomes_several_sets() {
    let many: Vec<BoxNode> = "abcdefghij".chars().map(|c| para(&c.to_string())).collect();
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(multicol(Some(2), None, Some(0.0)), many)],
    );
    // Ten twelve-point lines is a hundred and twenty points of content; a
    // thirty-point page holds two columns of two lines each, so the container
    // is three sets and takes three pages.
    let laid = run(&tree, 200.0, 30.0);
    assert!(laid.pages.len() > 1, "{} pages", laid.pages.len());
    assert!(
        !laid
            .warnings
            .iter()
            .any(|(w, _)| *w == Warning::ColumnTallerThanPage),
        "a container that was moved is not one that overflowed: {:?}",
        laid.warnings
    );
    // **The claim, and it is per page.** Reading the pages in order and each
    // page in reading order gives the document back. A build that cut one set
    // across two pages gives `abcfghde...`: the tops of both columns, then the
    // bottoms of both.
    let read: String = (0..laid.pages.len())
        .map(|at| page_text(&laid, at))
        .collect();
    assert_eq!(
        conservable(&read),
        conservable("abcdefghij"),
        "the book reads across its columns instead of down them"
    );
}

// ---- CSS 2.2 §10.8.1 and §17.5.3, `vertical-align` -------------------------
//
// The arithmetic throughout: a ten-point font is eight points of ascent and
// two of descent, `line-height: normal` is 1.2, so the half-leading is one
// point and an inline box is nine points over its baseline and three under.
// A twenty-point font is eighteen and six.

/// A run of text at its own size and alignment, which is what makes it a span
/// of its own rather than part of the paragraph's.
fn inline_at(body: &str, size: f64, align: VerticalAlign) -> BoxNode {
    let mut style = base();
    style.font_size = size;
    style.vertical_align = align;
    BoxNode::text(style, body)
}

/// One plain run and one aligned one, and the distance between their
/// baselines, which is the whole of what `vertical-align` decides.
fn shift_of(size: f64, align: VerticalAlign) -> f64 {
    let tree = BoxNode::element(block(), vec![text("a"), inline_at("b", size, align)]);
    let laid = run(&tree, 400.0, 400.0);
    let ys = baselines(&laid, 0);
    assert_eq!(ys.len(), 2, "{ys:?}");
    ys[1] - ys[0]
}

/// §10.8.1: `super` raises the box and `sub` lowers it, and **not by the same
/// amount** — a descender has less room under a baseline than an ascender has
/// over it. Both offsets are undefined by §10.8.1 and named in `flow.rs`.
#[test]
fn super_raises_a_run_and_sub_lowers_it_by_a_different_amount() {
    assert!(
        close(shift_of(10.0, VerticalAlign::Super), -10.0 / 3.0),
        "{}",
        shift_of(10.0, VerticalAlign::Super)
    );
    assert!(
        close(shift_of(10.0, VerticalAlign::Sub), 2.0),
        "{}",
        shift_of(10.0, VerticalAlign::Sub)
    );
}

/// §10.8.1: a **positive** length raises the box, which is the one place this
/// module's downward `y` and the specification's wording disagree in sign.
///
/// A build that dropped the flip puts every `vertical-align: 0.2em` marker
/// below the line instead of above it, and the page still reads.
#[test]
fn a_positive_vertical_align_length_raises_the_box() {
    assert!(
        close(
            shift_of(10.0, VerticalAlign::Length(LengthPercentage::Px(5.0))),
            -5.0
        ),
        "{}",
        shift_of(10.0, VerticalAlign::Length(LengthPercentage::Px(5.0)))
    );
}

/// §10.8.1: `text-top` aligns the top of the box with the top of the
/// **parent's content area**, and `text-bottom` the bottoms.
///
/// A five-point run in a ten-point paragraph: four points of ascent against
/// eight, so its baseline rises four; one point of descent against two, so it
/// falls one. Two different numbers from one fixture, which is what makes it a
/// test of the clause rather than of a sign.
#[test]
fn text_top_and_text_bottom_are_the_parents_content_area() {
    assert!(
        close(shift_of(5.0, VerticalAlign::TextTop), -4.0),
        "{}",
        shift_of(5.0, VerticalAlign::TextTop)
    );
    assert!(
        close(shift_of(5.0, VerticalAlign::TextBottom), 1.0),
        "{}",
        shift_of(5.0, VerticalAlign::TextBottom)
    );
}

/// §10.8.1: `middle` puts the box's midpoint on the parent's baseline plus
/// half the parent's x-height.
///
/// Half of ten points of font is five of x-height by this build's stated
/// approximation, so two and a half above the baseline; a five-point run's
/// midpoint is one and a half above its own. The difference is one point up.
#[test]
fn middle_is_the_parents_baseline_plus_half_an_x_height() {
    assert!(
        close(shift_of(5.0, VerticalAlign::Middle), -1.0),
        "{}",
        shift_of(5.0, VerticalAlign::Middle)
    );
}

/// §10.8.1: `top` and `bottom` are aligned to the **line box**, which is why
/// they cannot be decided when the box is met.
///
/// A five-point run is four and a half over its baseline and one and a half
/// under; the line box is nine over and three under. `top` puts its top on the
/// line's, so its baseline sits four and a half below the paragraph's; `bottom`
/// puts its bottom on the line's, one and a half below.
#[test]
fn top_and_bottom_are_aligned_to_the_line_box() {
    assert!(
        close(shift_of(5.0, VerticalAlign::Top), -4.5),
        "{}",
        shift_of(5.0, VerticalAlign::Top)
    );
    assert!(
        close(shift_of(5.0, VerticalAlign::Bottom), 1.5),
        "{}",
        shift_of(5.0, VerticalAlign::Bottom)
    );
}

/// §10.8.1: a raised box **grows the line box**, because the line box is the
/// extent of everything on it.
///
/// Without this the superscript is drawn over the line above and the paragraph
/// is exactly as tall as it was, which is a page that looks right until two
/// lines are close together.
#[test]
fn a_raised_box_makes_its_line_taller() {
    let plain = BoxNode::element(tinted(block()), vec![text("a"), text("b")]);
    let raised = BoxNode::element(
        tinted(block()),
        vec![text("a"), inline_at("b", 10.0, VerticalAlign::Super)],
    );
    let height = |tree: BoxNode| {
        let laid = run(&BoxNode::element(block(), vec![tree]), 400.0, 400.0);
        laid.pages[0].boxes[0].height
    };
    let flat = height(plain);
    assert!(close(flat, 12.0), "{flat}");
    // Nine over the baseline plus the three and a third the superscript rose,
    // and three under it.
    let tall = height(raised);
    assert!(close(tall, 12.0 + 10.0 / 3.0), "{tall}");
}

/// And a `top`-aligned box taller than the line grows it **downward**, which
/// is what keeps the edge it was aligned to where it was put.
///
/// A twenty-point run is eighteen over and six under, twenty-four in all,
/// against a line that is nine over and three under. Aligned to the top, the
/// nine over is kept and the three under becomes fifteen — and its own
/// baseline lands nine below the paragraph's.
#[test]
fn a_tall_top_aligned_box_grows_the_line_downward() {
    let tree = BoxNode::element(
        tinted(block()),
        vec![text("a"), inline_at("b", 20.0, VerticalAlign::Top)],
    );
    let laid = run(&BoxNode::element(block(), vec![tree]), 400.0, 400.0);
    assert!(
        close(laid.pages[0].boxes[0].height, 24.0),
        "{}",
        laid.pages[0].boxes[0].height
    );
    let ys = baselines(&laid, 0);
    assert!(close(ys[1] - ys[0], 9.0), "{ys:?}");
}

/// An inline box at its own size and alignment round `children`.
fn span_at(size: f64, align: VerticalAlign, children: Vec<BoxNode>) -> BoxNode {
    let mut style = base();
    style.display = Display::Inline;
    style.font_size = size;
    style.vertical_align = align;
    BoxNode::element(style, children)
}

/// §10.8.1 is of the inline box and not of the text in it: `vertical-align` is no inherited
/// property, so that the text itself says nothing, and goes where its box does.
#[test]
fn the_text_in_an_inline_box_stands_where_the_box_does() {
    for align in [
        VerticalAlign::Baseline,
        VerticalAlign::Sub,
        VerticalAlign::Super,
        VerticalAlign::Top,
        VerticalAlign::TextTop,
        VerticalAlign::Middle,
        VerticalAlign::Bottom,
        VerticalAlign::TextBottom,
        VerticalAlign::Length(LengthPercentage::Px(3.0)),
    ] {
        let inside = inline_at("b", 5.0, VerticalAlign::Baseline);
        let tree = BoxNode::element(block(), vec![text("a"), span_at(5.0, align, vec![inside])]);
        let ys = baselines(&run(&tree, 400.0, 400.0), 0);
        assert!(
            close(ys[1] - ys[0], shift_of(5.0, align)),
            "{align:?}: {ys:?}"
        );
    }
}

/// §10.8.1 states each value against the **parent box**, which in a box of another size is
/// not the paragraph, and what is in two boxes is moved by both.
///
/// The outer box is of twenty points and raised by a third of the paragraph's ten. In it
/// `sub` is a fifth of twenty; `text-top` takes a five-point box's four points of ascent to
/// the sixteen of the outer box; and `middle` is five points up, half of its x-height, and
/// one and a half down again.
#[test]
fn an_inline_box_is_aligned_by_the_box_that_it_is_in() {
    let raised = -10.0 / 3.0;
    for (align, shift) in [
        (VerticalAlign::Baseline, 0.0),
        (VerticalAlign::Sub, 4.0),
        (VerticalAlign::Super, -20.0 / 3.0),
        (VerticalAlign::TextTop, 4.0 - 16.0),
        (VerticalAlign::TextBottom, 4.0 - 1.0),
        (VerticalAlign::Middle, -5.0 + 1.5),
    ] {
        let inner = span_at(
            5.0,
            align,
            vec![inline_at("c", 5.0, VerticalAlign::Baseline)],
        );
        let outer = span_at(
            20.0,
            VerticalAlign::Super,
            vec![inline_at("b", 20.0, VerticalAlign::Baseline), inner],
        );
        let tree = BoxNode::element(block(), vec![text("a"), outer, text("d")]);
        let ys = baselines(&run(&tree, 400.0, 400.0), 0);
        assert!(close(ys[1] - ys[0], raised), "{align:?}: {ys:?}");
        assert!(close(ys[2] - ys[0], raised + shift), "{align:?}: {ys:?}");
        assert!(close(ys[3], ys[0]), "what follows is on the line: {ys:?}");
    }
}

/// A run says how far over its line it is, which all of the boxes that it is in have a part in:
/// from where it is that is the line's baseline, whichever of the line's runs is asked.
#[test]
fn a_run_says_how_far_over_its_line_it_is() {
    let lowered = span_at(
        5.0,
        VerticalAlign::Sub,
        vec![inline_at("c", 5.0, VerticalAlign::Baseline)],
    );
    let raised = span_at(
        20.0,
        VerticalAlign::Super,
        vec![inline_at("b", 20.0, VerticalAlign::Baseline), lowered],
    );
    let top = span_at(
        5.0,
        VerticalAlign::Top,
        vec![inline_at("e", 5.0, VerticalAlign::Baseline)],
    );
    let tree = BoxNode::element(block(), vec![text("a"), raised, text("d"), top]);
    let laid = run(&tree, 400.0, 400.0);
    let runs = &laid.pages[0].runs;
    let rises: Vec<f64> = runs.iter().map(|run| run.rise).collect();
    let over = 10.0 / 3.0;
    let expected = [0.0, over, over - 4.0, 0.0];
    for (rise, expected) in rises.iter().zip(expected) {
        assert!(close(*rise, expected), "{rises:?}");
    }
    assert!(rises[4] > over, "it is at the top of the line: {rises:?}");
    for run in runs {
        assert!(
            close(run.y + run.rise, runs[0].y),
            "{:?}: {rises:?}",
            run.text
        );
    }
}

/// §10.8.1's aligned subtree: a box that is aligned with an edge of the line goes there with
/// all that is in it, and the edge meets the highest or the lowest of that.
///
/// Five-point text is four and a half over its baseline and one and a half under. With a
/// neighbour raised by four in the same box they are eight and a half over and one and a half
/// under together, on a line of nine and three.
#[test]
fn what_is_in_a_box_aligned_with_an_edge_goes_there_as_one() {
    let small = |body| inline_at(body, 5.0, VerticalAlign::Baseline);
    let raised = || {
        let align = VerticalAlign::Length(LengthPercentage::Px(4.0));
        span_at(5.0, align, vec![small("c")])
    };
    let shifts = |outer: BoxNode| {
        let tree = BoxNode::element(block(), vec![text("a"), outer]);
        let ys = baselines(&run(&tree, 400.0, 400.0), 0);
        [ys[1] - ys[0], ys[2] - ys[0]]
    };
    let top = shifts(span_at(5.0, VerticalAlign::Top, vec![small("b"), raised()]));
    assert!(close(top[0], -0.5) && close(top[1], -4.5), "{top:?}");
    let bottom = shifts(span_at(
        5.0,
        VerticalAlign::Bottom,
        vec![small("b"), raised()],
    ));
    assert!(
        close(bottom[0], 1.5) && close(bottom[1], -2.5),
        "{bottom:?}"
    );
    // One in the other is aligned with the line itself, and not with what it is in.
    let lowest = span_at(5.0, VerticalAlign::Bottom, vec![small("c")]);
    let both = shifts(span_at(5.0, VerticalAlign::Top, vec![small("b"), lowest]));
    assert!(close(both[0], -4.5) && close(both[1], 1.5), "{both:?}");
}

/// §10.8.1: an inline box takes the height of its own `line-height` on each line that it is
/// on, though all of the letters there are of smaller boxes in it, wherever it stands and
/// whatever stands in it.
///
/// A box of twenty points is eighteen over its baseline and six under, and the ten-point
/// letters in it nine and three, as the line is of itself.
#[test]
fn an_inline_box_is_as_high_as_it_is_without_letters_of_its_own() {
    use VerticalAlign::{Baseline, Bottom, Top};
    let raised = VerticalAlign::Length(LengthPercentage::Px(4.0));
    let small = || inline_at("b", 10.0, Baseline);
    let line = |inside: Vec<BoxNode>| {
        let tree = BoxNode::element(tinted(block()), inside);
        let laid = run(&BoxNode::element(block(), vec![tree]), 400.0, 400.0);
        let baseline = baselines(&laid, 0).first().copied();
        (laid.pages[0].boxes[0].height, baseline.expect("a line"))
    };
    for (what, inside, height, baseline) in [
        (
            "in line",
            span_at(20.0, Baseline, vec![small()]),
            24.0,
            18.0,
        ),
        // Twenty-two over the line's baseline and two under it, where the strut has three.
        ("raised", span_at(20.0, raised, vec![small()]), 25.0, 18.0),
        (
            "round a box round the letters",
            span_at(20.0, Baseline, vec![span_at(5.0, Baseline, vec![small()])]),
            24.0,
            18.0,
        ),
        (
            "in a box that adds nothing",
            span_at(5.0, Baseline, vec![span_at(20.0, Baseline, vec![small()])]),
            24.0,
            18.0,
        ),
        // The box goes to the top of the line with what is in it.
        ("at an edge", span_at(20.0, Top, vec![small()]), 24.0, 18.0),
        // The letters go to the edge, and the box round them stays.
        (
            "round what is at an edge",
            span_at(20.0, Baseline, vec![span_at(10.0, Top, vec![small()])]),
            24.0,
            9.0,
        ),
        (
            "round what is at the other edge",
            span_at(20.0, Baseline, vec![span_at(10.0, Bottom, vec![small()])]),
            24.0,
            21.0,
        ),
        // The second box at an edge is in one that the first letters are not in.
        (
            "beside letters at an edge",
            span_at(
                10.0,
                Top,
                vec![
                    small(),
                    span_at(20.0, Baseline, vec![span_at(10.0, Bottom, vec![small()])]),
                ],
            ),
            24.0,
            18.0,
        ),
    ] {
        let (high, at) = line(vec![inside]);
        assert!(
            close(high, height) && close(at, baseline),
            "{what}: {high} {at}"
        );
    }

    // A line that the box is not on is as high as without it, and two that it is on both are.
    let words = |of: &str| inline_at(of, 10.0, Baseline);
    let tree = BoxNode::element(
        block(),
        vec![
            span_at(20.0, Baseline, vec![words("aaaa bbbb")]),
            text(" cccc"),
        ],
    );
    let laid = run(&tree, 40.0, 400.0);
    let ys = baselines(&laid, 0);
    assert!(
        close(ys[0], 18.0) && close(ys[1], 42.0) && close(ys[2], 57.0),
        "{ys:?}"
    );
}

/// What the boxes at the edges of a line are in is looked at on every line that they are on,
/// once for all that is in them: it is charged to the budget.
#[test]
fn boxes_at_the_edges_of_many_lines_are_charged_to_the_budget() {
    let laid = |align: VerticalAlign, width: f64| {
        let letters = (0..200).map(|_| inline_at("a ", 10.0, VerticalAlign::Baseline));
        let mut inside: Vec<BoxNode> = letters.collect();
        for _ in 0..100 {
            inside = vec![span_at(10.0, align, inside)];
        }
        let limits = Limits {
            max_layout_work: 10_000,
            ..Limits::DEFAULT
        };
        let options = Options::new(width, 1.0e6);
        layout(
            &BoxNode::element(block(), inside),
            &METRICS,
            &options,
            &limits,
        )
    };
    // All of the letters on one line, and a line for each where the boxes are at no edge.
    assert!(laid(VerticalAlign::Top, 1.0e5).is_ok());
    assert!(laid(VerticalAlign::Baseline, 10.0).is_ok());
    let refused = laid(VerticalAlign::Top, 10.0);
    assert!(
        matches!(refused, Err(Refusal::TooMuchLayoutWork { .. })),
        "{refused:?}"
    );
}

/// §10.8.1 of a box that is no inline one (§9.2.2): it goes to the edge of the line that it
/// is aligned with, and is raised with the box it is in.
///
/// A twenty-point line is eighteen over its baseline and six under, and a ten-point block
/// twelve high with its baseline nine down.
#[test]
fn an_atomic_box_stands_where_its_alignment_has_it() {
    let set = |align: VerticalAlign, round: Option<VerticalAlign>| {
        let mut atomic = inline_block(Some(30.0), "b");
        atomic.style.vertical_align = align;
        let atomic = match round {
            Some(round) => span_at(20.0, round, vec![atomic]),
            None => atomic,
        };
        let line = inline_at("a", 20.0, VerticalAlign::Baseline);
        let laid = run(&BoxNode::element(block(), vec![line, atomic]), 400.0, 400.0);
        let page = &laid.pages[0];
        let (a, b) = (&page.runs[0], &page.runs[1]);
        let block = &page.atomics[0];
        assert!(close(b.y, block.y + 9.0), "the text goes with its block");
        assert!(close(block.unit.y, b.y), "and so does the line's unit");
        (a.y, block.y, block.y + block.height)
    };
    let (baseline, over, _) = set(VerticalAlign::Baseline, None);
    assert!(close(baseline, 18.0) && close(over, 9.0));
    let (baseline, over, _) = set(VerticalAlign::Top, None);
    assert!(close(baseline, 18.0) && close(over, 0.0), "{over}");
    let (_, _, under) = set(VerticalAlign::Bottom, None);
    assert!(close(under, 24.0), "{under}");
    // Raised by a length in a box that is lowered by two: seven up, five down.
    let up = VerticalAlign::Length(LengthPercentage::Px(7.0));
    let down = VerticalAlign::Length(LengthPercentage::Px(-2.0));
    let (baseline, over, _) = set(up, Some(down));
    assert!(close(over, baseline - 9.0 - 5.0), "{baseline} {over}");
}

/// §9.2.1.1 breaks an inline box round a block in it and does not end it: the text on both
/// sides of the block still stands where the box has it, and still carries the bidi level
/// that the box opens. The block itself has neither.
#[test]
fn an_inline_box_that_a_block_breaks_is_still_round_its_text() {
    let mut inner = span_at(
        10.0,
        VerticalAlign::Super,
        vec![
            text("b"),
            BoxNode::element(block(), vec![text("c")]),
            text("d"),
        ],
    );
    inner.style.unicode_bidi = UnicodeBidi::Isolate;
    let outer = span_at(10.0, VerticalAlign::Super, vec![inner, text("e")]);
    let tree = BoxNode::element(block(), vec![text("a"), outer, text("f")]);
    let laid = run(&tree, 400.0, 400.0);
    let runs = &laid.pages[0].runs;
    let read: Vec<&str> = runs.iter().map(|run| run.text.as_str()).collect();
    assert_eq!(read, ["a", "b", "c", "d", "e", "f"]);
    let step = 10.0 / 3.0;
    assert!(close(runs[0].y - runs[1].y, 2.0 * step), "before the block");
    assert!(close(runs[5].y - runs[3].y, 2.0 * step), "after it");
    assert!(close(runs[5].y - runs[4].y, step), "in the outer box alone");
    let levels: Vec<usize> = runs.iter().map(|run| run.embeddings.len()).collect();
    assert_eq!(levels, [0, 1, 0, 1, 0, 0]);
}

// ---- CSS 2.2 §16.3.1, the lines drawn with text -----------------------------

const RED: Color = Color {
    r: 200,
    g: 0,
    b: 0,
    a: 255,
};
const BLUE: Color = Color {
    r: 0,
    g: 0,
    b: 200,
    a: 255,
};

/// `node`, whose own text and all that is in it has a line of a colour drawn with it.
fn ruled(mut node: BoxNode, line: TextDecoration, colour: Color) -> BoxNode {
    node.style.text_decoration = line;
    node.style.color = colour;
    node
}

/// A plain inline box of ten-point letters.
fn span(children: Vec<BoxNode>) -> BoxNode {
    span_at(10.0, VerticalAlign::Baseline, children)
}

type Ruled = (TextDecoration, Color, f64, f64);

/// The lines drawn with the run that reads `body`: which, in what colour, by letters of what
/// size, and how far below the run's baseline.
fn lines_with(laid: &Layout, body: &str) -> Vec<Ruled> {
    let runs = laid.pages.iter().flat_map(|page| page.runs.iter());
    let mut runs = runs.filter(|run| run.text == body);
    let run = runs
        .next()
        .unwrap_or_else(|| panic!("no run reads {body:?}"));
    let lines = run.decorations.iter();
    lines
        .map(|line| (line.line, line.color, line.font_size, line.y))
        .collect()
}

/// §16.3.1: the line is the element's that asks for it and goes on through all that is in
/// it, in that element's colour and by the size of its letters; and not past it.
#[test]
fn a_line_goes_with_all_that_is_in_the_element() {
    let mut small = inline_at("b", 5.0, VerticalAlign::Baseline);
    small.style.color = BLUE;
    let inner = span_at(5.0, VerticalAlign::Baseline, vec![small]);
    let element = ruled(
        span_at(
            20.0,
            VerticalAlign::Baseline,
            vec![inline_at("a", 20.0, VerticalAlign::Baseline), inner],
        ),
        TextDecoration::Underline,
        RED,
    );
    let laid = run(
        &BoxNode::element(block(), vec![element, text("c")]),
        400.0,
        400.0,
    );
    let line = (TextDecoration::Underline, RED, 20.0, 0.0);
    assert_eq!(lines_with(&laid, "a"), [line]);
    assert_eq!(lines_with(&laid, "b"), [line]);
    assert_eq!(lines_with(&laid, "c"), []);
    // A text box has its own as well, for a tree that says so of the text itself.
    let own = ruled(text("d"), TextDecoration::LineThrough, BLUE);
    let laid = run(&BoxNode::element(block(), vec![own]), 400.0, 400.0);
    let line = (TextDecoration::LineThrough, BLUE, 10.0, 0.0);
    assert_eq!(lines_with(&laid, "d"), [line]);
}

/// The line is straight: it goes by the baseline of the element that asks for it, and what
/// is raised in the element, or is aligned with an edge of the line, moves away from it.
#[test]
fn a_line_stays_on_its_elements_baseline() {
    let raise = VerticalAlign::Length(LengthPercentage::Px(4.0));
    let raised = |body: &str| {
        span_at(
            5.0,
            raise,
            vec![inline_at(body, 5.0, VerticalAlign::Baseline)],
        )
    };
    let topped = inline_at("d", 5.0, VerticalAlign::Top);
    let outer = ruled(
        span(vec![text("a"), raised("b"), topped]),
        TextDecoration::Underline,
        RED,
    );
    let within = ruled(raised("c"), TextDecoration::Underline, BLUE);
    let laid = run(
        &BoxNode::element(block(), vec![outer, within]),
        400.0,
        400.0,
    );
    let ys = baselines(&laid, 0);
    let below = |body| lines_with(&laid, body)[0].3;
    assert!(close(below("a"), 0.0));
    assert!(close(below("b"), 4.0), "raised out of the line's element");
    assert!(close(below("c"), 0.0), "raised with it");
    // A five-point box four and a half over its baseline, at the top of a line that is
    // nine over its own.
    assert_eq!(page_text(&laid, 0), "abdc");
    assert!(close(ys[0] - ys[2], 4.5), "{ys:?}");
    assert!(close(below("d"), 4.5));
}

/// What is in two elements that ask for a line has both, the outer one's first, so that the
/// inner one's is drawn over it. Where nothing of the outer one's would be seen under it, the
/// outer one's is not drawn.
#[test]
fn what_is_in_two_elements_has_the_lines_of_both() {
    let both = |line: TextDecoration, size: f64, colour: Color| {
        let letters = inline_at("b", size, VerticalAlign::Baseline);
        let inner = span_at(size, VerticalAlign::Baseline, vec![letters]);
        let outer = span(vec![ruled(inner, line, colour)]);
        let outer = ruled(outer, TextDecoration::Underline, RED);
        let laid = run(&BoxNode::element(block(), vec![outer]), 400.0, 400.0);
        lines_with(&laid, "b")
    };
    let outer = (TextDecoration::Underline, RED, 10.0, 0.0);
    let through = (TextDecoration::LineThrough, BLUE, 10.0, 0.0);
    let lines = both(TextDecoration::LineThrough, 10.0, BLUE);
    assert_eq!(lines, [outer, through]);
    let smaller = (TextDecoration::Underline, BLUE, 5.0, 0.0);
    let lines = both(TextDecoration::Underline, 5.0, BLUE);
    assert_eq!(lines, [outer, smaller]);
    let over = (TextDecoration::Underline, BLUE, 10.0, 0.0);
    assert_eq!(both(TextDecoration::Underline, 10.0, BLUE), [over]);
    // The outer one's is seen through one that is not opaque.
    let glass = Color { a: 128, ..BLUE };
    let through = (TextDecoration::Underline, glass, 10.0, 0.0);
    let lines = both(TextDecoration::Underline, 10.0, glass);
    assert_eq!(lines, [outer, through]);

    // Two blocks' lines are of the same lines of text, whatever the size of their letters.
    let blocks = |colour: Color| {
        let mut outer = BoxNode::element(block(), vec![ruled(para("b"), over.0, colour)]);
        outer.style.font_size = 20.0;
        let laid = run(&ruled(outer, TextDecoration::Underline, RED), 400.0, 400.0);
        lines_with(&laid, "b")
    };
    assert_eq!(blocks(BLUE), [over]);
    assert_eq!(blocks(glass), [outer, through]);
}

/// A block's line goes with the text of the blocks in it, by the letters of the block whose
/// lines of text they are: a list item's inside marker, a cell, an item of a flex box and
/// what is in columns among them.
#[test]
fn a_blocks_line_goes_with_the_blocks_in_it() {
    let line = |size: f64| [(TextDecoration::Underline, RED, size, 0.0)];
    let inside = |node: BoxNode| {
        let mut outer = BoxNode::element(block(), vec![node, para("z")]);
        outer.style.font_size = 20.0;
        let laid = run(&ruled(outer, TextDecoration::Underline, RED), 400.0, 400.0);
        assert_eq!(lines_with(&laid, "z"), line(10.0));
        laid
    };
    assert_eq!(lines_with(&inside(para("a")), "a"), line(10.0));
    // A text of the block itself is an anonymous block's, whose letters are the block's.
    assert_eq!(lines_with(&inside(text("a")), "a"), line(20.0));
    // And one that is all there is in its block.
    let alone = BoxNode::text(block(), "a");
    assert_eq!(lines_with(&inside(alone), "a"), line(10.0));

    let table = table_of(vec![row_of(vec![cell_of("a")])]);
    assert_eq!(lines_with(&inside(table), "a"), line(10.0));
    let mut item = block();
    item.display = Display::ListItem;
    item.list_style_position = ListStylePosition::Inside;
    for children in [vec![text("a")], vec![para("a")]] {
        let laid = inside(BoxNode::element(item.clone(), children));
        let marker = laid.pages[0].runs.iter().find(|run| run.generated);
        let marker = marker.expect("the marker").text.clone();
        assert_eq!(lines_with(&laid, &marker), line(10.0));
        assert_eq!(lines_with(&laid, "a"), line(10.0));
    }
    let flex = BoxNode::element(
        styled(Display::Flex),
        vec![flex_item("a", 1.0, 1.0, Size::Auto)],
    );
    assert_eq!(lines_with(&inside(flex), "a"), line(10.0));
    let columns = BoxNode::element(multicol(Some(2), None, None), vec![para("a"), para("b")]);
    assert_eq!(lines_with(&inside(columns), "b"), line(10.0));
}

/// A row's line and a row group's go with their cells, and with no other's.
#[test]
fn a_rows_line_goes_with_its_cells() {
    let line = |colour| [(TextDecoration::Underline, colour, 10.0, 0.0)];
    let row = ruled(
        row_of(vec![cell_of("a"), cell_of("b")]),
        TextDecoration::Underline,
        RED,
    );
    let group = group_of(Display::TableRowGroup, vec![row_of(vec![cell_of("c")])]);
    let group = ruled(group, TextDecoration::Underline, BLUE);
    let tree = table_of(vec![row, group, row_of(vec![cell_of("d")])]);
    let laid = run(&BoxNode::element(block(), vec![tree]), 400.0, 400.0);
    assert_eq!(lines_with(&laid, "a"), line(RED));
    assert_eq!(lines_with(&laid, "b"), line(RED));
    assert_eq!(lines_with(&laid, "c"), line(BLUE));
    assert_eq!(lines_with(&laid, "d"), []);
}

/// §16.3.1: the lines *"are not propagated to floating and absolutely positioned
/// descendants, nor to the contents of atomic inline-level descendants"*, whose own do go
/// with what is in them.
#[test]
fn a_line_stops_at_what_is_out_of_the_flow_and_at_what_is_one_box() {
    let mut apart = block();
    apart.position = Position::Absolute;
    let inline = |node: BoxNode| {
        let outer = ruled(span(vec![text("a"), node]), TextDecoration::Underline, RED);
        run(&BoxNode::element(block(), vec![outer]), 400.0, 400.0)
    };
    let blocks = |node: BoxNode| {
        let outer = BoxNode::element(block(), vec![para("a"), node]);
        let outer = ruled(outer, TextDecoration::Underline, RED);
        run(&BoxNode::element(block(), vec![outer]), 400.0, 400.0)
    };
    let set: [&dyn Fn() -> BoxNode; 3] = [
        &|| float_box(Float::Left, 50.0, "b"),
        &|| BoxNode::element(apart.clone(), vec![text("b")]),
        &|| inline_block(Some(50.0), "b"),
    ];
    for node in set {
        for laid in [inline(node()), blocks(node())] {
            assert_eq!(lines_with(&laid, "a").len(), 1);
            assert_eq!(lines_with(&laid, "b"), []);
        }
        let own = ruled(node(), TextDecoration::Overline, BLUE);
        let line = (TextDecoration::Overline, BLUE, 10.0, 0.0);
        assert_eq!(lines_with(&inline(own.clone()), "b"), [line]);
        assert_eq!(lines_with(&blocks(own), "b"), [line]);
    }
}

/// An inline box that a block breaks draws its line with the text on both sides of the block
/// and with the block's, §16.3.1's *"any block-level boxes that split the inline"*.
#[test]
fn a_box_that_a_block_breaks_has_its_line_with_all_of_it() {
    let inner = ruled(
        span(vec![text("b"), para("c"), text("d")]),
        TextDecoration::LineThrough,
        BLUE,
    );
    let outer = ruled(
        span(vec![text("a"), inner, text("e")]),
        TextDecoration::Underline,
        RED,
    );
    let tree = BoxNode::element(block(), vec![outer, text("f")]);
    let laid = run(&tree, 400.0, 400.0);
    let under = (TextDecoration::Underline, RED, 10.0, 0.0);
    let through = (TextDecoration::LineThrough, BLUE, 10.0, 0.0);
    for body in ["b", "c", "d"] {
        assert_eq!(lines_with(&laid, body), [under, through], "{body}");
    }
    for body in ["a", "e"] {
        assert_eq!(lines_with(&laid, body), [under], "{body}");
    }
    assert_eq!(lines_with(&laid, "f"), []);
}

/// What is in many boxes has a line of each to be drawn with every run, which no count of
/// the boxes or of the characters says: it is charged to the budget.
#[test]
fn the_lines_of_nested_boxes_are_charged_to_the_budget() {
    let tree = |sizes: usize| {
        let mut node = text(&"a ".repeat(200));
        for at in 0..100 {
            let size = 10.0 + (at % sizes) as f64;
            let round = span_at(size, VerticalAlign::Baseline, vec![node]);
            node = ruled(round, TextDecoration::Underline, RED);
        }
        BoxNode::element(block(), vec![node])
    };
    let limits = Limits {
        max_layout_work: 10_000,
        ..Limits::DEFAULT
    };
    let laid = |sizes| {
        let options = Options::new(10.0, 1.0e6);
        layout(&tree(sizes), &METRICS, &options, &limits)
    };
    // A hundred lines at one place are one.
    let one = laid(1).expect("one line a run");
    assert!(one.pages[0]
        .runs
        .iter()
        .all(|run| run.decorations.len() == 1));
    let refused = laid(100);
    assert!(
        matches!(refused, Err(Refusal::TooMuchLayoutWork { .. })),
        "{refused:?}"
    );
}

// ---- §17.5.3, `vertical-align` on a table cell ------------------------------

/// A cell at its own font size and alignment.
fn cell_aligned(body: &str, size: f64, align: VerticalAlign) -> BoxNode {
    let mut cell = styled(Display::TableCell);
    cell.vertical_align = align;
    cell.font_size = size;
    let mut inner = base();
    inner.font_size = size;
    BoxNode::element(cell, vec![BoxNode::text(inner, body)])
}

/// The baselines of a two-cell row whose first cell is twenty-point and whose
/// second is ten-point and aligned as stated.
fn row_baselines(align: VerticalAlign) -> Vec<f64> {
    let tree = table_of(vec![row_of(vec![
        cell_aligned("A", 20.0, VerticalAlign::Baseline),
        cell_aligned("b", 10.0, align),
    ])]);
    let laid = run(&tree, 400.0, 400.0);
    baselines(&laid, 0)
}

/// §17.5.3: `baseline` is the initial value and it is **not** `top`.
///
/// A twenty-point cell is eighteen points over its baseline and a ten-point
/// one is nine, so the small cell is pushed nine points down to sit on the
/// row's baseline — and both first lines are on one line, which is what a row
/// of a heading and its body is supposed to look like. `top` leaves the small
/// one at nine and the two are nine points apart.
#[test]
fn a_cells_initial_vertical_align_is_baseline_and_not_top() {
    let on_the_baseline = row_baselines(VerticalAlign::Baseline);
    assert!(
        close(on_the_baseline[0], on_the_baseline[1]),
        "the two cells are not on one baseline: {on_the_baseline:?}"
    );
    let at_the_top = row_baselines(VerticalAlign::Top);
    assert!(
        close(at_the_top[0] - at_the_top[1], 9.0),
        "`top` did not leave the small cell at the row's top edge: {at_the_top:?}"
    );
}

/// §17.5.3's other two: `bottom` puts the content at the foot of the cell box
/// and `middle` halfway.
///
/// The row is twenty-four points tall, which is the tall cell's line box. The
/// short cell's own is twelve, so twelve points are free: `bottom` spends all
/// of them and `middle` half.
#[test]
fn bottom_and_middle_spend_a_cells_free_height() {
    let bottom = row_baselines(VerticalAlign::Bottom);
    // Twelve points down, and nine more to its own baseline.
    assert!(close(bottom[1], 21.0), "{bottom:?}");
    let middle = row_baselines(VerticalAlign::Middle);
    assert!(close(middle[1], 15.0), "{middle:?}");
}

/// §17.5.3: *"other values behave as `baseline`"* — the four §10.8.1 values a
/// cell has no way to honour.
///
/// Read exactly, so a build cannot quietly treat `super` on a cell as a raise
/// and put the cell's whole content three points above its own box.
#[test]
fn an_inline_only_value_on_a_cell_behaves_as_baseline() {
    assert_eq!(
        row_baselines(VerticalAlign::Super),
        row_baselines(VerticalAlign::Baseline)
    );
    assert_eq!(
        row_baselines(VerticalAlign::TextTop),
        row_baselines(VerticalAlign::Baseline)
    );
}

/// §17.5.3: a cell pushed down to reach its row's baseline needs the room it
/// was pushed into, so the **row** is taller than its tallest cell.
///
/// A ten-point cell whose baseline is nine, beside a twenty-point one whose
/// baseline is eighteen: the small one is pushed nine down and its twelve
/// points of line now end at twenty-one, which fits the tall cell's
/// twenty-four. Make the small cell two lines and it ends at thirty-three, and
/// a build that sized the row from the cell heights alone draws its last line
/// over the row below.
#[test]
fn a_row_is_tall_enough_for_the_baseline_it_imposed() {
    let mut cell = styled(Display::TableCell);
    cell.font_size = 10.0;
    let mut inner = base();
    inner.font_size = 10.0;
    let tree = table_of(vec![
        row_of(vec![
            cell_aligned("A", 20.0, VerticalAlign::Baseline),
            BoxNode::element(cell, vec![BoxNode::text(inner, "b b")]),
        ]),
        row_of(vec![cell_aligned("c", 10.0, VerticalAlign::Baseline)]),
    ]);
    let laid = run(&tree, 20.0, 400.0);
    let ys = baselines(&laid, 0);
    // "b b" wraps to two lines at twenty points of column, so the second cell
    // runs from nine to thirty-three and the row must be thirty-three tall.
    // The next row's first baseline is thirty-three plus its own nine.
    let last = ys.last().copied().expect("a run on the second row");
    assert!(
        close(last, 42.0),
        "the second row started before the first one ended: {ys:?}"
    );
}

/// A cell with no line in it has nothing to put on its row's baseline: it is at the top
/// of the row, and the row is as high as its cells are.
///
/// Both cells have eight points of padding, and one has a line of twelve. Moved down to
/// the row's baseline, seventeen points under its top, the empty one would end five
/// points under the other and have the row thirty-three points high.
#[test]
fn a_cell_with_no_line_in_it_is_at_the_top_of_its_row() {
    let padded = |children: Vec<BoxNode>| {
        let mut cell = tinted(styled(Display::TableCell));
        cell.padding = Sides::all(LengthPercentage::Px(8.0));
        BoxNode::element(cell, children)
    };
    for empty_first in [false, true] {
        let mut cells = vec![padded(vec![text("a")]), padded(Vec::new())];
        if empty_first {
            cells.reverse();
        }
        let tree = table_of(vec![row_of(cells), row_of(vec![cell_of("c")])]);
        let laid = run(&tree, 200.0, 400.0);
        let boxes = &laid.pages[0].boxes;
        let extents: Vec<(f64, f64)> = boxes.iter().map(|cell| (cell.y, cell.height)).collect();
        assert_eq!(extents, vec![(0.0, 28.0); 2]);
        assert_eq!(placed(&laid, "a").1, 8.0);
        assert_eq!(placed(&laid, "c").1, 28.0);
    }
}

/// So is one that holds a picture that is a block, and the words beside it stay at the
/// top as well, where the foot of the picture on the baseline would have them under it.
#[test]
fn a_picture_in_a_cell_leaves_the_words_beside_it_at_the_top() {
    let shown = picture(Intrinsic::raster(40.0, 30.0));
    let holds_it = BoxNode::element(styled(Display::TableCell), vec![shown]);
    let tree = table_of(vec![
        row_of(vec![cell_of("a"), holds_it]),
        row_of(vec![cell_of("b")]),
    ]);
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(placed(&laid, "a").1, 0.0);
    assert_eq!(only_replaced(&laid, 0).y, 0.0);
    assert_eq!(placed(&laid, "b").1, 30.0);
}

/// A cell's first line is its first however many tables that is in, so a cell with a
/// table in its table is on its row's baseline too.
#[test]
fn a_cells_first_line_may_be_in_a_table_in_a_table() {
    let holds = |inner| BoxNode::element(styled(Display::TableCell), vec![inner]);
    let innermost = table_of(vec![row_of(vec![cell_of("b")])]);
    let inner = table_of(vec![row_of(vec![holds(innermost)])]);
    let tree = table_of(vec![row_of(vec![
        cell_aligned("A", 20.0, VerticalAlign::Baseline),
        holds(inner),
    ])]);
    assert_eq!(baselines(&run(&tree, 400.0, 400.0), 0), vec![18.0, 18.0]);
}

// ---- CSS 2.2 §10.4 and §10.7, the min/max clamps ---------------------------
//
// Every number below is the file's own arithmetic. A two-hundred-point
// containing block, a ten-point font, one point of advance per point.

/// Shorthands for the two sizing properties, so a fixture reads as the
/// declaration it stands for.
fn min_px(value: f64) -> MinSize {
    MinSize::Length(LengthPercentage::Px(value))
}

fn max_px(value: f64) -> MaxSize {
    MaxSize::Length(LengthPercentage::Px(value))
}

/// The width of the first painted box on a page, which is what the clamp moves.
fn first_width(laid: &Layout, page: usize) -> f64 {
    laid.pages[page].boxes[0].width
}

fn tinted(mut style: ComputedStyle) -> ComputedStyle {
    style.background_color = Color {
        r: 1,
        g: 2,
        b: 3,
        a: 255,
    };
    style
}

/// §10.4: `max-width` narrows an `auto` width, and `min-width` widens it.
///
/// An `auto` width fills the two-hundred-point containing block; a
/// `max-width: 80px` makes the used width eighty, and a `min-width: 150px` on
/// a box whose `width: 40px` would have been forty makes it a hundred and
/// fifty. Two boxes and not one, because a build that clamped one way and not
/// the other passes every fixture written for the other.
#[test]
fn a_max_width_narrows_a_box_and_a_min_width_widens_one() {
    let mut narrowed = tinted(block());
    narrowed.max_width = max_px(80.0);
    let mut widened = tinted(block());
    widened.width = Size::Length(LengthPercentage::Px(40.0));
    widened.min_width = min_px(150.0);
    let tree = BoxNode::element(
        block(),
        vec![
            BoxNode::element(narrowed, vec![text("x")]),
            BoxNode::element(widened, vec![text("y")]),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    let widths: Vec<f64> = laid.pages[0].boxes.iter().map(|b| b.width).collect();
    assert_eq!(widths, vec![80.0, 150.0]);
}

/// §10.4 **is not `clamp`**: the maximum is applied first and the minimum
/// second, so a `min-width` larger than the `max-width` wins.
///
/// This is the clause a build gets wrong by reaching for the obvious library
/// function — which would also panic on the pair, and ruling 1 says never.
#[test]
fn a_min_width_larger_than_the_max_width_wins() {
    let mut style = tinted(block());
    style.min_width = min_px(150.0);
    style.max_width = max_px(50.0);
    let tree = BoxNode::element(block(), vec![BoxNode::element(style, vec![text("x")])]);
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(first_width(&laid, 0), 150.0);
}

/// `css-ui-3` §5.1: `box-sizing: border-box` measures the **min/max**
/// properties from the border box too, not only `width`.
///
/// The fixture has a border and a padding, because on a box with neither the
/// two readings give the same answer — the same shape `box_sizing_is_the_
/// difference_between_a_hundred_and_a_hundred_and_thirty` has.
#[test]
fn box_sizing_measures_the_max_width_from_the_border_box_as_well() {
    let make = |sizing: BoxSizing| {
        let mut style = tinted(block());
        style.box_sizing = sizing;
        style.padding = Sides::all(LengthPercentage::Px(10.0));
        style.border_width = Sides::all(5.0);
        style.border_style = Sides::all(BorderStyle::Solid);
        style.max_width = max_px(100.0);
        let tree = BoxNode::element(block(), vec![BoxNode::element(style, vec![text("x")])]);
        first_width(&run(&tree, 200.0, 400.0), 0)
    };
    // The painted fragment is the border box either way. `content-box` reads
    // the hundred as the content and adds thirty; `border-box` reads it as the
    // whole and the content is seventy.
    assert_eq!(make(BoxSizing::ContentBox), 130.0);
    assert_eq!(make(BoxSizing::BorderBox), 100.0);
}

/// `css-sizing-3` §3.3: `box-sizing` is of the heights as it is of the widths, on every
/// kind of box that states one. Of a hundred points thirty are the paddings and borders
/// here, and fifty where the paddings are a tenth of the two hundred points round them.
#[test]
fn box_sizing_measures_the_heights_from_the_border_box() {
    let with = |state: &dyn Fn(&mut ComputedStyle)| {
        [BoxSizing::ContentBox, BoxSizing::BorderBox].map(|sizing| {
            let mut style = tinted(block());
            style.box_sizing = sizing;
            style.padding = Sides::all(LengthPercentage::Px(10.0));
            style.border_width = Sides::all(5.0);
            style.border_style = Sides::all(BorderStyle::Solid);
            state(&mut style);
            style
        })
    };
    let height = |tree: &BoxNode| {
        let laid = run(tree, 200.0, 400.0);
        laid.pages[0].boxes[0].height
    };
    let block_of = |style: ComputedStyle| {
        height(&BoxNode::element(
            block(),
            vec![BoxNode::element(style, lines_of("abc"))],
        ))
    };
    let of = |state: &dyn Fn(&mut ComputedStyle)| with(state).map(block_of);
    assert_eq!(of(&|_| {}), [66.0, 66.0]);
    assert_eq!(of(&|style| style.height = basis(100.0)), [130.0, 100.0]);
    assert_eq!(
        of(&|style| style.min_height = min_px(100.0)),
        [130.0, 100.0]
    );
    let clipped = |style: &mut ComputedStyle| {
        style.max_height = max_px(40.0);
        style.overflow_x = Overflow::Hidden;
        style.overflow_y = Overflow::Hidden;
    };
    assert_eq!(of(&clipped), [66.0, 40.0]);
    let percent = |style: &mut ComputedStyle| {
        style.height = basis(100.0);
        style.padding = Sides::all(LengthPercentage::Percent(10.0));
    };
    assert_eq!(of(&percent), [150.0, 100.0]);
    // Its edges alone are higher than what it states, and its content is.
    assert_eq!(of(&|style| style.height = basis(20.0)), [50.0, 30.0]);

    // An item of a flex container, along it and across it, and the container.
    for direction in [FlexDirection::Row, FlexDirection::Column] {
        for state in [
            &(|style: &mut ComputedStyle| style.height = basis(100.0)) as &dyn Fn(&mut _),
            &|style: &mut ComputedStyle| style.min_height = min_px(100.0),
        ] {
            let items = with(state).map(|style| {
                let item = BoxNode::element(style, vec![text("a")]);
                let container = flex_container(direction, FlexWrap::NoWrap);
                height(&BoxNode::element(container, vec![item]))
            });
            assert_eq!(items, [130.0, 100.0], "{direction:?}");
        }
    }
    let centred = with(&|style| {
        style.display = Display::Flex;
        style.align_items = AlignItems::Center;
        style.height = basis(100.0);
    });
    let top = |style| {
        let container = BoxNode::element(style, vec![para("a")]);
        placed(&run(&container, 200.0, 400.0), "a").1
    };
    assert_eq!(centred.map(top), [59.0, 44.0]);

    // Each of two cells has half of the border between them.
    let cells = with(&|style| {
        style.display = Display::TableCell;
        style.height = basis(100.0);
    });
    let cells = cells.map(|style| {
        let mut table = styled(Display::Table);
        table.border_collapse = BorderCollapse::Collapse;
        let row = |body| row_of(vec![BoxNode::element(style.clone(), vec![text(body)])]);
        height(&BoxNode::element(table, vec![row("a"), row("b")]))
    });
    assert_eq!(cells, [127.5, 100.0]);

    // A picture is as wide as its height has it, floated and in the flow.
    for float in [Float::None, Float::Left] {
        let pictures = with(&|style| {
            style.height = basis(55.0);
            style.float = float;
        });
        let pictures = pictures.map(|style| {
            let picture = BoxNode::replaced(style, WIDE);
            let laid = run(&BoxNode::element(block(), vec![picture]), 400.0, 400.0);
            let picture = only_replaced(&laid, 0);
            (picture.width, picture.height)
        });
        assert_eq!(pictures, [(220.0, 55.0), (100.0, 25.0)], "{float:?}");
    }
}

/// §10.4: a percentage `max-width` is a percentage of the containing block.
#[test]
fn a_percentage_max_width_is_of_the_containing_block() {
    let mut style = tinted(block());
    style.max_width = MaxSize::Length(LengthPercentage::Percent(25.0));
    let tree = BoxNode::element(block(), vec![BoxNode::element(style, vec![text("x")])]);
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(first_width(&laid, 0), 50.0);
}

/// §10.3.3: two `auto` margins centre a box the **clamp** made narrow, not
/// only one the book gave a `width`.
///
/// §10.4's second pass runs *"as if `width` were the clamped value"*, and by
/// then it is not `auto`. A build that keyed the centring on the declared
/// `width` alone leaves every `max-width`-narrowed figure hard against the
/// left margin, which is a page that looks deliberate.
#[test]
fn a_max_width_narrowed_box_with_auto_margins_is_centred() {
    let mut style = tinted(block());
    style.max_width = max_px(100.0);
    style.margin.left = MarginValue::Auto;
    style.margin.right = MarginValue::Auto;
    let tree = BoxNode::element(block(), vec![BoxNode::element(style, vec![text("x")])]);
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(laid.pages[0].boxes[0].x, 50.0);
    assert_eq!(first_width(&laid, 0), 100.0);
}

/// §10.7: `min-height` pads the flow out to it, exactly as `height` does.
#[test]
fn a_min_height_pads_the_flow_out_to_it() {
    let mut style = tinted(block());
    style.min_height = min_px(100.0);
    let tree = BoxNode::element(block(), vec![BoxNode::element(style, vec![text("x")])]);
    let laid = run(&tree, 200.0, 400.0);
    // One line of twelve points, padded out to a hundred.
    assert_eq!(laid.pages[0].boxes[0].height, 100.0);
}

/// §10.7: a `max-height` **taller** than the content clamps a `height` that
/// would have padded past it.
#[test]
fn a_max_height_clamps_the_height_it_would_have_padded_to() {
    let mut style = tinted(block());
    style.height = Size::Length(LengthPercentage::Px(200.0));
    style.max_height = max_px(100.0);
    let tree = BoxNode::element(block(), vec![BoxNode::element(style, vec![text("x")])]);
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(laid.pages[0].boxes[0].height, 100.0);
}

/// And a `max-height` **shorter** than the content is how high the box is, and there is
/// nothing to say of it: the content is all drawn ([`beyond`]).
#[test]
fn a_max_height_shorter_than_the_content_is_how_high_the_box_is() {
    let mut style = tinted(block());
    style.max_height = max_px(6.0);
    let tree = BoxNode::element(block(), vec![BoxNode::element(style, vec![text("x")])]);
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(laid.pages[0].boxes[0].height, 6.0);
    assert_eq!(placed(&laid, "x"), (0.0, 0.0));
    assert_eq!(laid.warnings, []);
}

/// §10.5: a percentage `min-height` against a containing block whose height is
/// `auto` behaves as `auto`, so it pads nothing.
///
/// The same sentence `height` already obeys. A build that resolved it against
/// the page instead makes every `min-height: 100%` book one screen per
/// paragraph.
#[test]
fn a_percentage_min_height_against_an_auto_height_is_auto() {
    let mut style = tinted(block());
    style.min_height = MinSize::Length(LengthPercentage::Percent(100.0));
    let tree = BoxNode::element(block(), vec![BoxNode::element(style, vec![text("x")])]);
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(laid.pages[0].boxes[0].height, 12.0);
}

// ---- CSS 2.2 §10.3.2, §10.6.2 and §10.4's table, the replaced box ----------
//
// A replaced element is the one box whose size comes from outside CSS, so
// every number below starts from an intrinsic pair the fixture states and
// nothing here is a measurement of this engine's own output.
//
// # Counted injection, over `cargo test --no-fail-fast -p tinker-pdf-layout`
//
// | Defect injected | Tests that failed |
// | --- | ---: |
// | the replaced box is laid out and never emitted as a fragment | 18 |
// | §10.4's constraint table replaced by the ordinary clamp | 1 |
// | `width` stated and `height` auto handled as though both were stated | 1 |
// | the picture drawn at the border box's corner, not the content box's | 1 |
// | the picture emitted once per page fragment rather than once per box | 1 |
// | `Intrinsic::raster`'s degenerate-side guard removed | 1 |
// | a floating replaced box sent through shrink-to-fit | 1 |
// | `css-display-3` §2.2 ignored: the inner display type dispatched | 1 |
//
// **§10.4's two-violation rows caught nothing at all, and there were five such
// checks.** Measured 16 September 2026, each reintroduced one at a time over
// `cargo test --no-fail-fast -p <crate>`, before the fixtures below existed:
//
// | Defect injected | layout | tinker-pdf |
// | --- | ---: | ---: |
// | both-maxima rows deleted, so a single-violation row answers | 0 | 0 |
// | both-minima rows deleted, the same way | 0 | 0 |
// | the two mixed rows deleted, the same way | 0 | 0 |
// | the *h < min-height* row clamps the height and leaves the width | 0 | 0 |
// | §10.6.2 case 4 answered as a flat 150 rather than `min(w / 2, 150)` | 0 | 0 |
//
// Six of §10.4's ten constraint rows were held by nothing, and the one row the
// file did hold -- `max-width` -- is the row a plain clamp already agrees with.
// The fixtures below take the first, second, fourth and fifth of those counts
// to **1, 1, 1 and 1**. The mixed rows stay at 0 and no fixture can raise them:
// each is an identity of the row that answers it, so they are deleted and their
// answers asserted instead.
//
// **Two of those caught nothing the first time and both were real.** Breaking
// the `(width stated, height auto)` case changed no answer, because the clamp
// below it recomputed the height unconditionally and every value that arm
// produced was discarded — the clamp now re-derives only a width it actually
// moved, which is also §10.6.2 case 1's own precedence. And emitting a picture
// once per *fragment* changed no answer, because every fixture here was a box
// of one flow item and one item is on one page;
// `a_picture_whose_box_is_cut_above_it_is_still_drawn_once` is the padded box
// that is three.
//
// §10.4's row is 1 rather than 3 and that is a measurement, not a weakness in
// the fixtures: for a width constraint the table and the ordinary clamp agree
// exactly — clamp the width, re-derive the height through the ratio — and they
// part only where the *height* is the constrained axis. Which is the row
// `a_max_height_shorter_than_the_picture_scales_the_width_with_it` is.

/// A picture, as a block-level replaced box.
fn picture(intrinsic: Intrinsic) -> BoxNode {
    let mut style = block();
    style.background_color = Color {
        r: 1,
        g: 2,
        b: 3,
        a: 255,
    };
    BoxNode::replaced(style, intrinsic)
}

/// The one replaced fragment on a page.
fn only_replaced(laid: &Layout, page: usize) -> &crate::ReplacedFragment {
    let replaced = &laid.pages[page].replaced;
    assert_eq!(replaced.len(), 1, "{replaced:?}");
    &replaced[0]
}

/// A 4:1 source, so a stretched box and a scaled one can never agree by
/// accident: at this ratio a wrong axis is out by a factor of four.
const WIDE: Intrinsic = Intrinsic {
    width: Some(400.0),
    height: Some(100.0),
    ratio: Some(4.0),
};

/// §10.3.2's first case and §10.6.2's first: neither `width` nor `height` is
/// stated, so the used size **is** the intrinsic size.
///
/// The claim is against the source's own numbers rather than against a literal,
/// which is what makes this a test of the rule and not of the fixture.
#[test]
fn a_replaced_box_with_neither_dimension_stated_is_its_intrinsic_size() {
    let tree = BoxNode::element(block(), vec![picture(WIDE)]);
    let laid = run(&tree, 1000.0, 1000.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!(fragment.width, WIDE.width.expect("an intrinsic width"));
    assert_eq!(fragment.height, WIDE.height.expect("an intrinsic height"));
    // And the flow is as tall as the picture, which is the half of this that
    // `Page::replaced` alone cannot say: a fragment at the right size inside a
    // box of the wrong height overlaps whatever follows it.
    assert_eq!(laid.pages[0].boxes[0].height, 100.0);
}

/// §10.6.2's second case: `width` stated, `height` `auto`, so the height is
/// *(used width) ÷ (intrinsic ratio)* — **not** the intrinsic height.
///
/// A quarter of the source's width, so the height must be a quarter of the
/// source's height. A build that read a stated `width` as though both were
/// stated leaves the height at 100 and draws the picture four times too tall.
#[test]
fn a_stated_width_scales_the_height_by_the_intrinsic_ratio() {
    let mut node = picture(WIDE);
    node.style.width = Size::Length(LengthPercentage::Px(100.0));
    let tree = BoxNode::element(block(), vec![node]);
    let laid = run(&tree, 1000.0, 1000.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!(fragment.width, 100.0);
    assert_eq!(fragment.height, 100.0 / WIDE.ratio.expect("a ratio"));
}

/// §10.3.2's second case, the other way round: `height` stated, `width` `auto`,
/// so the width is *(used height) × (intrinsic ratio)*.
///
/// Both directions and not one, because a build that scaled only from the width
/// passes the fixture above and draws every `height`-constrained picture at its
/// full intrinsic width.
#[test]
fn a_stated_height_scales_the_width_by_the_intrinsic_ratio() {
    let mut node = picture(WIDE);
    node.style.height = Size::Length(LengthPercentage::Px(25.0));
    let tree = BoxNode::element(block(), vec![node]);
    let laid = run(&tree, 1000.0, 1000.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!(fragment.height, 25.0);
    assert_eq!(fragment.width, 25.0 * WIDE.ratio.expect("a ratio"));
}

/// Both stated: both used, and the ratio is **ignored**.
///
/// CSS has no `object-fit` here and neither does this build, so a declaration
/// that disagrees with the source's proportions stretches the picture. Asserted
/// rather than assumed, because "preserve the ratio" is the plausible wrong
/// answer and it would silently letterbox every author who meant what they
/// wrote.
#[test]
fn both_dimensions_stated_are_both_used_and_the_ratio_is_ignored() {
    let mut node = picture(WIDE);
    node.style.width = Size::Length(LengthPercentage::Px(50.0));
    node.style.height = Size::Length(LengthPercentage::Px(50.0));
    let tree = BoxNode::element(block(), vec![node]);
    let laid = run(&tree, 1000.0, 1000.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!((fragment.width, fragment.height), (50.0, 50.0));
}

/// §10.3.2's and §10.6.2's last cases: a source that states nothing about its
/// own size is 300 by 150.
#[test]
fn a_replaced_box_with_no_intrinsic_size_at_all_is_three_hundred_by_a_hundred_and_fifty() {
    let tree = BoxNode::element(block(), vec![picture(Intrinsic::NONE)]);
    let laid = run(&tree, 1000.0, 1000.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!((fragment.width, fragment.height), (300.0, 150.0));
}

/// A ratio and no dimensions: `css-images-3` §5.3.2's default sizing algorithm,
/// which is the largest rectangle of that ratio inside §5.3.1's 300 by 150.
///
/// At 4:1 the width binds at 300 and the height falls to 75; at 1:4 the height
/// binds at 150 and the width falls to 37.5. Both, because a build that only
/// ever capped the width is right about the first and draws the second 600
/// points tall.
#[test]
fn a_ratio_with_no_dimensions_fits_the_default_object_size() {
    let of = |ratio: f64| {
        let intrinsic = Intrinsic {
            width: None,
            height: None,
            ratio: Some(ratio),
        };
        let tree = BoxNode::element(block(), vec![picture(intrinsic)]);
        let laid = run(&tree, 1000.0, 1000.0);
        let fragment = only_replaced(&laid, 0);
        (fragment.width, fragment.height)
    };
    assert_eq!(of(4.0), (300.0, 75.0));
    assert_eq!(of(0.25), (37.5, 150.0));
}

/// **§10.4's constraint table, and the clause that makes it a table.**
///
/// `img { max-width: 100% }` is on almost every reflowable book's stylesheet,
/// and it is the case §10.4 stops using its ordinary *"apply the rules again"*
/// instruction for: a picture wider than its measure, with `width` and `height`
/// both `auto` and an intrinsic ratio, takes row *w > max-width* of the table,
/// whose used height is `max(max-width × h ÷ w, min-height)`.
///
/// So a 400 × 100 source in a 200-point measure is 200 × 50 and **not** 200 ×
/// 100. The second is exactly what clamping the width alone produces, which is
/// a picture squashed to half its proportions on every page of every book that
/// declares the rule — and every other fixture in this file passes with it.
#[test]
fn a_max_width_narrower_than_the_picture_scales_the_height_with_it() {
    let mut node = picture(WIDE);
    node.style.max_width = MaxSize::Length(LengthPercentage::Percent(100.0));
    let tree = BoxNode::element(block(), vec![node]);
    let laid = run(&tree, 200.0, 1000.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!((fragment.width, fragment.height), (200.0, 50.0));
}

/// The same table's *h > max-height* row, which scales the **width** down.
#[test]
fn a_max_height_shorter_than_the_picture_scales_the_width_with_it() {
    let mut node = picture(WIDE);
    node.style.max_height = max_px(50.0);
    let tree = BoxNode::element(block(), vec![node]);
    let laid = run(&tree, 1000.0, 1000.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!((fragment.width, fragment.height), (200.0, 50.0));
}

/// A `min-width` wider than the picture takes the table's *w < min-width* row
/// and scales the height **up** with it.
#[test]
fn a_min_width_wider_than_the_picture_scales_the_height_with_it() {
    let mut node = picture(WIDE);
    node.style.min_width = min_px(800.0);
    let tree = BoxNode::element(block(), vec![node]);
    let laid = run(&tree, 1000.0, 1000.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!((fragment.width, fragment.height), (800.0, 200.0));
}

/// The table's *h < min-height* row, which scales the **width** up with it:
/// the resolved width is `min(min-height x w / h, max-width)`.
///
/// The `min-width` fixture above does not reach this one. A 400 x 100 source
/// under `min-height: 400px` is 1600 x 400, and the plausible wrong answer --
/// raise the height, leave the width alone -- is 400 x 400: a picture at a
/// quarter of its own proportions on every page a stylesheet gives a floor to.
#[test]
fn a_min_height_taller_than_the_picture_scales_the_width_with_it() {
    let mut node = picture(WIDE);
    node.style.min_height = min_px(400.0);
    let tree = BoxNode::element(block(), vec![node]);
    let laid = run(&tree, 2000.0, 2000.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!((fragment.width, fragment.height), (1600.0, 400.0));
}

/// **Both maxima violated** -- the first two of §10.4's two-violation rows, and
/// the guard between them, `max-width / w <= max-height / h`, which decides
/// which maximum the picture is scaled by.
///
/// Both cases below resolve to 200 x 50 by different formulas, and that is what
/// makes them a pair rather than one fixture written twice: with the guard
/// turned round each takes the other's row and both become 320 x 80, which
/// violates the very maximum that selected the row. With neither row present,
/// the second falls to the *w > max-width* row and is 320 x 80 as well.
#[test]
fn both_maxima_violated_scale_by_whichever_binds_harder() {
    let of = |max_w: f64, max_h: f64| {
        let mut node = picture(WIDE);
        node.style.max_width = max_px(max_w);
        node.style.max_height = max_px(max_h);
        let tree = BoxNode::element(block(), vec![node]);
        let laid = run(&tree, 2000.0, 2000.0);
        let fragment = only_replaced(&laid, 0);
        (fragment.width, fragment.height)
    };
    // max-width / w = 0.5 <= max-height / h = 0.8, so the width binds and the
    // height follows at max(min-height, max-width x h / w) = max(0, 50).
    assert_eq!(of(200.0, 80.0), (200.0, 50.0));
    // 0.8 > 0.5, so the height binds and the width follows at
    // max(min-width, max-height x w / h) = max(0, 200).
    assert_eq!(of(320.0, 50.0), (200.0, 50.0));
}

/// **Both minima violated** -- the same pair of rows the other way up, with
/// `min-width / w <= min-height / h` as the guard.
///
/// Both cases resolve to 1600 x 400, again by different formulas: turning the
/// guard round makes the first 600 x 150 -- short of the `min-height` that
/// selected the row -- and the second 800 x 200, short of the `min-width`. With
/// neither row present, the first falls to the *w < min-width* row and is
/// 600 x 150.
#[test]
fn both_minima_violated_scale_by_whichever_binds_harder() {
    let of = |min_w: f64, min_h: f64| {
        let mut node = picture(WIDE);
        node.style.min_width = min_px(min_w);
        node.style.min_height = min_px(min_h);
        let tree = BoxNode::element(block(), vec![node]);
        let laid = run(&tree, 2000.0, 2000.0);
        let fragment = only_replaced(&laid, 0);
        (fragment.width, fragment.height)
    };
    // min-width / w = 1.5 <= min-height / h = 4, so the height binds and the
    // width follows at min(max-width, min-height x w / h) = min(inf, 1600).
    assert_eq!(of(600.0, 400.0), (1600.0, 400.0));
    // 4 > 2, so the width binds and the height follows at
    // min(max-height, min-width x h / w) = min(inf, 400).
    assert_eq!(of(1600.0, 200.0), (1600.0, 400.0));
}

/// A minimum on one axis and a maximum on the other: §10.4's last two rows,
/// whose resolved pair is just the two constraints.
///
/// `replaced_size` does not transcribe either row, because each is an identity
/// of the single-violation row that answers it -- the proof is beside the match
/// arms in `flow.rs`, and deleting the two rows failed 0 tests in either crate,
/// which is what sent someone to look for a proof. The numbers are asserted
/// here so that what §10.4 says the pair is stays pinned now that no row in the
/// match says it.
#[test]
fn a_minimum_on_one_axis_and_a_maximum_on_the_other_are_both_honoured() {
    // w < min-width and h > max-height.
    let mut node = picture(WIDE);
    node.style.min_width = min_px(800.0);
    node.style.max_height = max_px(50.0);
    let tree = BoxNode::element(block(), vec![node]);
    let laid = run(&tree, 2000.0, 2000.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!((fragment.width, fragment.height), (800.0, 50.0));

    // w > max-width and h < min-height.
    let mut node = picture(WIDE);
    node.style.max_width = max_px(200.0);
    node.style.min_height = min_px(400.0);
    let tree = BoxNode::element(block(), vec![node]);
    let laid = run(&tree, 2000.0, 2000.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!((fragment.width, fragment.height), (200.0, 400.0));
}

/// §10.6.2's case 4: a `height` of `auto` with neither an intrinsic height nor
/// a ratio to derive one from is *"the height of the largest rectangle that has
/// a 2:1 ratio, has a height not greater than 150px, and has a width not
/// greater than the device width"* -- half the used width, capped at 150.
///
/// Both sides of the cap, because a build that answered a flat 150 is right
/// about the second and draws the first three times too tall. The 300 x 150
/// fixture above cannot tell those apart: at a used width of 300 the cap and
/// the half are the same number, which is why it is 300 by 150 in the first
/// place.
#[test]
fn a_height_with_nothing_to_derive_it_from_is_half_the_width_capped_at_150() {
    let of = |width: f64| {
        let mut node = picture(Intrinsic::NONE);
        node.style.width = Size::Length(LengthPercentage::Px(width));
        let tree = BoxNode::element(block(), vec![node]);
        let laid = run(&tree, 2000.0, 2000.0);
        let fragment = only_replaced(&laid, 0);
        (fragment.width, fragment.height)
    };
    assert_eq!(of(100.0), (100.0, 50.0));
    assert_eq!(of(400.0), (400.0, 150.0));
}

/// The table is for `width: auto` **and** `height: auto` only. With a stated
/// `width`, §10.4's ordinary instruction applies and the clamp is the ordinary
/// one — the height follows the *clamped* width, because applying §10.3's rules
/// again is what §10.4 says to do.
#[test]
fn a_stated_width_past_its_max_leaves_the_height_following_the_clamped_width() {
    let mut node = picture(WIDE);
    node.style.width = Size::Length(LengthPercentage::Px(800.0));
    node.style.max_width = max_px(100.0);
    let tree = BoxNode::element(block(), vec![node]);
    let laid = run(&tree, 1000.0, 1000.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!((fragment.width, fragment.height), (100.0, 25.0));
}

/// The picture is drawn **inside** the box's border and padding, CSS 2.2 §8.1,
/// and the border box is the content box plus both.
///
/// The one number this pins that nothing else does is the fragment's origin: a
/// build that drew at the border box's corner puts every bordered figure up and
/// to the left of where it belongs, by an amount no size assertion can see.
#[test]
fn a_replaced_box_draws_inside_its_border_and_padding() {
    let mut node = picture(WIDE);
    node.style.margin.left = px(7.0);
    node.style.border_width = Sides::all(3.0);
    node.style.border_style = Sides::all(BorderStyle::Solid);
    node.style.padding = Sides::all(LengthPercentage::Px(5.0));
    let tree = BoxNode::element(block(), vec![node]);
    let laid = run(&tree, 1000.0, 1000.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!(fragment.x, 7.0 + 3.0 + 5.0);
    assert_eq!(fragment.y, 3.0 + 5.0);
    // And the border box around it is the content box plus both, on both axes.
    let border_box = &laid.pages[0].boxes[0];
    assert_eq!(border_box.x, 7.0);
    assert_eq!(border_box.width, 400.0 + 16.0);
    assert_eq!(border_box.height, 100.0 + 16.0);
}

/// §9.2.2: an inline replaced element is an **atomic inline-level box**, placed
/// on a line beside the text rather than taking a line of its own.
///
/// The picture is 40 by 20 in a measure that holds far more, so the two words
/// either side of it must be on one line with it — and the fragment's `x` must
/// be past the first word's advance, which is what makes it *on* the line
/// rather than at the margin.
#[test]
fn an_inline_replaced_box_sits_on_the_line_beside_its_text() {
    let mut style = base();
    style.display = Display::Inline;
    let intrinsic = Intrinsic::raster(40.0, 20.0);
    let tree = BoxNode::element(
        block(),
        vec![text("ab"), BoxNode::replaced(style, intrinsic), text("cd")],
    );
    let laid = run(&tree, 500.0, 500.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!((fragment.width, fragment.height), (40.0, 20.0));
    // Two characters of a ten-point fixed-pitch face.
    assert_eq!(fragment.x, 20.0);
    // One line box, and the text on both sides of the picture is on it.
    assert_eq!(page_text(&laid, 0), "abcd");
    let tops: Vec<f64> = laid.pages[0].runs.iter().map(|run| run.y).collect();
    assert_eq!(tops.len(), 2);
    assert_eq!(tops[0], tops[1]);
}

/// `visibility: hidden` lays the box out and paints nothing, CSS 2.2 §11.2 —
/// and a picture is ink like a background.
///
/// The flow is still as tall as the picture, which is the half that makes this
/// `hidden` rather than `display: none`.
#[test]
fn a_hidden_replaced_box_is_laid_out_and_not_painted() {
    let mut node = picture(WIDE);
    node.style.visibility = Visibility::Hidden;
    let tree = BoxNode::element(block(), vec![node, para("after")]);
    let laid = run(&tree, 1000.0, 1000.0);
    assert!(laid.pages[0].replaced.is_empty(), "a hidden picture is ink");
    assert_eq!(baselines(&laid, 0), vec![100.0 + 0.8 * 10.0 + 1.0]);
}

/// The anchor is carried from the node to the fragment unchanged, and it is the
/// only thing that says **which** picture a box is.
///
/// Two pictures, so a build that carried one anchor to both fragments — or
/// dropped them and left `None` — cannot pass.
#[test]
fn every_replaced_fragment_carries_its_nodes_anchor() {
    let tree = BoxNode::element(
        block(),
        vec![
            picture(WIDE).with_anchor(11),
            picture(Intrinsic::raster(10.0, 10.0)).with_anchor(22),
        ],
    );
    let laid = run(&tree, 1000.0, 1000.0);
    let anchors: Vec<Option<u32>> = laid.pages[0]
        .replaced
        .iter()
        .map(|fragment| fragment.anchor)
        .collect();
    assert_eq!(anchors, vec![Some(11), Some(22)]);
}

/// A picture is drawn **once**, on the page its box begins on, however the
/// pagination falls.
///
/// A 100-point picture in a 60-point page: §13.3.3 offers no break position
/// inside a box with no line boxes in it, so the box is drawn where it starts
/// and overflows. Two fragments would be the same photograph printed twice at
/// two different heights, which is what a per-page emission produces.
#[test]
fn a_replaced_box_taller_than_its_page_is_drawn_once_where_it_starts() {
    let tree = BoxNode::element(block(), vec![para("first"), picture(WIDE)]);
    let laid = run(&tree, 1000.0, 60.0);
    let drawn: Vec<(usize, f64)> = laid
        .pages
        .iter()
        .enumerate()
        .flat_map(|(at, page)| page.replaced.iter().map(move |f| (at, f.y)))
        .collect();
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    // The second page, because the first holds the paragraph and the picture
    // did not fit under it; at that page's own top, because the box began
    // there.
    assert_eq!(drawn[0], (1, 0.0));
}

/// The same picture, once, when the page break falls **inside its own box but
/// above the picture** — which is the case the once-per-box guard is for and
/// the one a single-item fixture cannot reach.
///
/// A replaced box with padding is three flow items: the padding above, the
/// picture, the padding below. Put the break between the first two and the box
/// has a fragment on each page, so a build that emitted the picture once per
/// *fragment* draws the same photograph twice at two different heights. The
/// fixture above cannot see that: with no padding the box is one item, and one
/// item is on one page.
///
/// **Found by a counted injection that caught nothing.** Removing the guard
/// left every replaced fixture green, which is what a guard with no fixture
/// looks like from the outside.
#[test]
fn a_picture_whose_box_is_cut_above_it_is_still_drawn_once() {
    let mut node = picture(WIDE);
    node.style.padding = Sides::all(LengthPercentage::Px(40.0));
    let tree = BoxNode::element(block(), vec![para("first"), node]);
    let laid = run(&tree, 1000.0, 105.0);
    let drawn: Vec<(usize, f64)> = laid
        .pages
        .iter()
        .enumerate()
        .flat_map(|(at, page)| page.replaced.iter().map(move |f| (at, f.y)))
        .collect();
    // The box really is cut, and into three: the padding above, the picture,
    // the padding below, one to a page. A fixture whose break fell elsewhere
    // would be asserting the guard against a case that never happens, so this
    // is checked rather than assumed.
    let fragments = laid
        .pages
        .iter()
        .flat_map(|page| page.boxes.iter())
        .filter(|b| b.width == 400.0 + 80.0)
        .count();
    assert_eq!(fragments, 3, "the padded box is not cut across pages");
    // And the picture is drawn once, on the page that has room for it, which its
    // padding is not on.
    assert_eq!(drawn, [(2, 0.0)]);
}

/// A `float: left` picture is shrunk to its own width and not to the measure.
///
/// §10.3.6 sends a floating replaced box through §10.3.2 rather than through
/// shrink-to-fit, and shrink-to-fit measures how far right the *text* reached —
/// which for a picture is nowhere. A build that skipped the sentence gives
/// every floated figure a width of zero and lets the text run straight over it.
#[test]
fn a_floated_picture_is_its_own_width_and_not_a_shrink_to_fit_of_nothing() {
    let mut node = picture(WIDE);
    node.style.float = Float::Left;
    let tree = BoxNode::element(block(), vec![node, para("abcdefghij")]);
    let laid = run(&tree, 500.0, 500.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!((fragment.width, fragment.height), (400.0, 100.0));
    // And the line beside it starts past it, which is what a float of a real
    // width does to the text it is beside.
    assert_eq!(laid.pages[0].runs[0].x, 400.0);
}

/// `css-display-3` §2.2: *"replaced elements ... ignore the inner display
/// type"*. `img { display: flex }` is a block-level picture, not an empty flex
/// container.
#[test]
fn a_replaced_box_ignores_its_inner_display_type() {
    let mut node = picture(WIDE);
    node.style.display = Display::Flex;
    let tree = BoxNode::element(block(), vec![node]);
    let laid = run(&tree, 1000.0, 1000.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!((fragment.width, fragment.height), (400.0, 100.0));
}

/// A degenerate source — a zero dimension — yields no ratio rather than one of
/// zero or of infinity, so the box falls to §10.3.2's last case instead of
/// multiplying by it.
///
/// Every ratio row of §10.3.2 and §10.6.2 multiplies or divides by the ratio,
/// and a zero or an infinity there is a size that is `NaN` or unbounded on a
/// page. `Intrinsic::raster` is where that is refused, and this is the fixture
/// that says the refusal reaches the page.
#[test]
fn a_zero_sided_source_has_no_ratio_and_takes_the_default_size() {
    assert_eq!(Intrinsic::raster(0.0, 100.0), Intrinsic::NONE);
    assert_eq!(Intrinsic::raster(100.0, f64::NAN), Intrinsic::NONE);
    let tree = BoxNode::element(block(), vec![picture(Intrinsic::raster(400.0, 0.0))]);
    let laid = run(&tree, 1000.0, 1000.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!((fragment.width, fragment.height), (300.0, 150.0));
}

/// A picture inside a table cell is drawn inside the cell, which is the band
/// path rather than the column path — a second walk, and the one a build adds
/// the fragment to first and then forgets.
#[test]
fn a_picture_in_a_table_cell_is_drawn_in_the_cell() {
    let mut cell = base();
    cell.display = Display::TableCell;
    let tree = table_of(vec![row_of(vec![
        cell_of("a"),
        BoxNode::element(cell, vec![picture(Intrinsic::raster(30.0, 20.0))]),
    ])]);
    let laid = run(&tree, 500.0, 500.0);
    let fragment = only_replaced(&laid, 0);
    assert_eq!((fragment.width, fragment.height), (30.0, 20.0));
    // The second column, so the fragment's `x` is past the first cell.
    assert!(fragment.x > 0.0, "{fragment:?}");
}

// ---- nesting, and the work cap it multiplies -------------------------------

/// A table inside a cell is laid out inside it.
#[test]
fn a_nested_table_is_laid_out_inside_its_cell() {
    let inner = table_of(vec![row_of(vec![cell_of("i"), cell_of("j")])]);
    let outer = table_of(vec![row_of(vec![
        BoxNode::element(styled(Display::TableCell), vec![inner]),
        cell_of("k"),
    ])]);
    let laid = run(&outer, 200.0, 400.0);
    let x = xs(&laid, 0);
    assert_eq!(laid.text(), "ijk");
    assert!(
        x[0] < x[1] && x[1] < x[2],
        "the inner table's two cells are inside the outer one's first: {x:?}"
    );
    assert!(x[1] < 100.0, "the nested table overflowed its cell: {x:?}");
}

/// **A hostile `colspan` is refused by the layout total**, which is the first
/// of the three places tables charge it.
///
/// A `colspan` is a number in the file and the slots it claims are the work, so
/// five boxes can ask for five and a half million slots — a quantity neither the
/// box cap nor the line-break cap can see, because it is neither a box nor a
/// character.
#[test]
fn a_hostile_colspan_is_refused_by_the_work_total() {
    let rows: Vec<BoxNode> = (0..5)
        .map(|_| row_of(vec![cell_of("x").with_span(1_100_000, 1)]))
        .collect();
    let refusal = layout(
        &table_of(rows),
        &METRICS,
        &Options::new(200.0, 400.0),
        &Limits::DEFAULT,
    )
    .expect_err("a table past the layout total");
    assert!(
        matches!(refusal, Refusal::TooMuchLayoutWork { .. }),
        "{refusal:?}"
    );
}

/// **The second of the three places**, and it has its own fixture because a
/// total charged in three places has three reachable halves.
///
/// The grid is rows by columns and neither factor bounds the other. Four
/// thousand one hundred rows whose first one holds a cell spanning as many
/// columns is 8 199 slots to *place* — a long way under the total — and
/// 16 810 000 to *hold*. Delete the grid charge and this book lays out; delete
/// the placement charge and it still refuses.
#[test]
fn a_grid_of_many_rows_and_many_columns_is_refused_by_the_work_total() {
    let mut rows = vec![row_of(vec![cell_of("x").with_span(4_100, 1)])];
    rows.extend((0..4_099).map(|_| row_of(vec![cell_of("y")])));
    let refusal = layout(
        &table_of(rows),
        &METRICS,
        &Options::new(200.0, 400.0),
        &Limits::DEFAULT,
    )
    .expect_err("a grid past the layout total");
    assert!(
        matches!(refusal, Refusal::TooMuchLayoutWork { .. }),
        "{refusal:?}"
    );
}

/// **And the third**: §17.5.2.2 spreads every spanning cell over every column
/// it touches, and that is a third quantity again.
///
/// One row of 4 200 000 columns is 4 200 000 slots to place and 4 200 000 to
/// hold — 8 400 000 together, under the total — and 8 400 000 more to
/// distribute. It refuses only with all three charged, which is what makes this
/// the fixture for the third rather than a second copy of the first.
#[test]
fn the_width_distribution_is_charged_as_well_as_the_grid() {
    let refusal = layout(
        &table_of(vec![row_of(vec![cell_of("x").with_span(4_200_000, 1)])]),
        &METRICS,
        &Options::new(200.0, 400.0),
        &Limits::DEFAULT,
    )
    .expect_err("a distribution past the layout total");
    assert!(
        matches!(refusal, Refusal::TooMuchLayoutWork { .. }),
        "{refusal:?}"
    );
}

/// **And a nested table multiplies it**, which is why gap 31's bounds table
/// named a nested table beside the two-pass algorithm in the same sentence.
///
/// The two fixtures hold the *same* inner table and differ only in whether it
/// is inside a cell. Alone it is under the total; wrapped, the outer table
/// lays its cell out three times — twice to measure it and once to set it —
/// and the same work is charged three times over.
#[test]
fn a_nested_table_multiplies_the_work_total() {
    let inner = |span: u32| {
        table_of(vec![row_of(vec![
            cell_of("x").with_span(span, 1),
            cell_of("y"),
        ])])
    };
    // 8 000 004 alone and 24 000 016 nested, either side of a cap of
    // 16 000 000: the pair only proves the multiplication while both are true.
    let span = 2_000_000;
    let alone = layout(
        &inner(span),
        &METRICS,
        &Options::new(200.0, 400.0),
        &Limits::DEFAULT,
    );
    assert!(
        alone.is_ok(),
        "the inner table alone is already past the total, so the pair proves \
         nothing: {alone:?}"
    );
    let nested = table_of(vec![row_of(vec![BoxNode::element(
        styled(Display::TableCell),
        vec![inner(span)],
    )])]);
    let refusal = layout(
        &nested,
        &METRICS,
        &Options::new(200.0, 400.0),
        &Limits::DEFAULT,
    )
    .expect_err("the same table, nested, is past it");
    assert!(
        matches!(refusal, Refusal::TooMuchLayoutWork { .. }),
        "{refusal:?}"
    );
}

// ---- conservation and reading order ----------------------------------------

/// **Every character of a table survives it**, which is a lost cell's only
/// witness: a table with one column missing renders beautifully.
#[test]
fn every_character_of_a_table_survives_it() {
    let source = table_of(vec![
        BoxNode::element(styled(Display::TableCaption), vec![text("caption")]),
        group_of(
            Display::TableHeaderGroup,
            vec![row_of(vec![cell_of("h1"), cell_of("h2")])],
        ),
        gap(),
        group_of(
            Display::TableRowGroup,
            vec![
                row_of(vec![cell_of("a1"), cell_of("a2")]),
                row_of(vec![
                    cell_of("b1").with_span(2, 1),
                    BoxNode::element(styled(Display::TableCell), vec![para("nested")]),
                ]),
            ],
        ),
    ]);
    let laid = run(&source, 200.0, 400.0);
    assert_eq!(
        conservable(&laid.text()),
        conservable(&source.source_text()),
        "a cell was lost or repeated"
    );
}

/// **A table has one header and one footer**, the first group of each kind:
/// CSS 2.2 §17.2 has another *"treated as if it had `display: table-row-group`"*,
/// which is drawn where it is written.
#[test]
fn a_second_header_or_footer_group_is_drawn_where_it_is_written() {
    let of = |display, body| group_of(display, vec![row_of(vec![cell_of(body)])]);
    let source = table_of(vec![
        of(Display::TableFooterGroup, "foot"),
        of(Display::TableRowGroup, "one"),
        of(Display::TableHeaderGroup, "head"),
        of(Display::TableFooterGroup, "two"),
        of(Display::TableHeaderGroup, "three"),
        of(Display::TableRowGroup, "four"),
    ]);
    let laid = run(&source, 200.0, 400.0);
    let mut drawn: Vec<&crate::TextRun> = laid.pages[0].runs.iter().collect();
    crate::sort::by(&mut drawn, |a, b| a.y.total_cmp(&b.y));
    let drawn: Vec<&str> = drawn.iter().map(|run| run.text.as_str()).collect();
    assert_eq!(drawn, ["head", "one", "two", "three", "four", "foot"]);
}

/// **A `<tfoot>` written first is read first and drawn last**, which is
/// milestone 10's finding in two dimensions.
///
/// HTML 4.01 required `<tfoot>` before `<tbody>` and real books therefore
/// contain it. §17.2 renders it below, and a build whose reading order is its
/// emission order reports the footer's text in the middle of the table — which
/// fails an *ordered* text conservation on a book that lost nothing at all.
#[test]
fn a_footer_group_written_first_is_read_first_and_drawn_last() {
    let source = table_of(vec![
        group_of(
            Display::TableFooterGroup,
            vec![row_of(vec![cell_of("foot")])],
        ),
        group_of(Display::TableRowGroup, vec![row_of(vec![cell_of("body")])]),
    ]);
    let laid = run(&source, 200.0, 400.0);
    // Read in document order: the footer first.
    assert_eq!(laid.text(), "footbody");
    assert_eq!(
        conservable(&laid.text()),
        conservable(&source.source_text())
    );
    // Drawn in visual order: the footer last. The page's own vector is the ink
    // order and is sorted by the stamp, so the *baselines* are what says which
    // was drawn where.
    let runs = &laid.pages[0].runs;
    let foot = runs
        .iter()
        .find(|run| run.text == "foot")
        .expect("the foot");
    let body = runs
        .iter()
        .find(|run| run.text == "body")
        .expect("the body");
    assert!(
        foot.y > body.y,
        "the footer group was drawn above the body: {} vs {}",
        foot.y,
        body.y
    );
}

/// And it survives a page boundary, which is where a fragmenter loses a row.
#[test]
fn a_tables_text_is_conserved_across_a_page_boundary() {
    let rows: Vec<BoxNode> = (0..20)
        .map(|at| row_of(vec![cell_of(&format!("r{at}")), cell_of("z")]))
        .collect();
    let source = table_of(rows);
    let laid = run(&source, 200.0, 40.0);
    assert!(laid.pages.len() > 4, "{} pages", laid.pages.len());
    assert_eq!(
        conservable(&laid.text()),
        conservable(&source.source_text())
    );
}

// ---- §17.4 and §17.5.3, the rest of the model ------------------------------

/// A table with an edge on every side, five of border and four of padding, seven under
/// what is over it, with a caption in `style`, a cell of three letters and what else is
/// `set`.
fn edged(style: ComputedStyle, set: &dyn Fn(&mut ComputedStyle)) -> BoxNode {
    let mut table = bordered(styled(Display::Table), 5.0);
    table.padding = Sides::all(LengthPercentage::Px(4.0));
    table.margin.top = px(7.0);
    set(&mut table);
    let children = vec![caption_of(style, "cap"), row_of(vec![cell_of("aaa")])];
    BoxNode::element(table, children)
}

/// §17.4: a caption is no part of its table's box, whose border and padding are round its
/// rows alone. It is as wide as that box, and the table has its margin over both.
///
/// The rows are thirty wide and twelve high, and the edges make eighteen more of each.
#[test]
fn a_tables_box_is_under_its_caption_and_not_round_it() {
    let boxes = |tree: &BoxNode| rules(&run(tree, 300.0, 400.0));
    let table = [0.0, 19.0, 48.0, 30.0];
    let plain = edged(base(), &|_| {});
    assert_eq!(boxes(&plain), [(table, [5.0; 4])]);
    let laid = run(&plain, 300.0, 400.0);
    assert_eq!(placed(&laid, "cap"), (0.0, 7.0));
    assert_eq!(placed(&laid, "aaa"), (9.0, 28.0));
    let caption = ([0.0, 7.0, 48.0, 12.0], [0.0; 4]);
    let ground = edged(tinted(base()), &|_| {});
    assert_eq!(boxes(&ground), [caption, (table, [5.0; 4])]);

    // A stated height is the table's own, less its edges.
    let high = edged(base(), &|table| table.height = basis(50.0));
    assert_eq!(boxes(&high), [([0.0, 19.0, 48.0, 68.0], [5.0; 4])]);

    // The caption has the table no narrower than it is itself, edges and all.
    let mut wide = edged(base(), &|_| {});
    if let Content::Children(children) = &mut wide.content {
        children[0] = caption_of(base(), "a bbbbbbbb");
    }
    assert_eq!(boxes(&wide), [([0.0, 31.0, 80.0, 30.0], [5.0; 4])]);
    assert_eq!(shrunk(block(), vec![wide]), 80.0);

    // One with no row has its edges, as wide as what holds it.
    let children = vec![caption_of(base(), "cap")];
    let empty = BoxNode::element(bordered(styled(Display::Table), 5.0), children);
    let laid = run(
        &BoxNode::element(block(), vec![empty, para("b")]),
        300.0,
        400.0,
    );
    assert_eq!(rules(&laid), [([0.0, 12.0, 300.0, 10.0], [5.0; 4])]);
    assert_eq!(placed(&laid, "b"), (0.0, 22.0));
}

/// The box round a table and its captions is a formatting context (§17.4), and so is each
/// caption (§9.4.1): no margin of a caption meets one of the table, or one in it one of its
/// own, and a float in a caption has the caption reach over it.
#[test]
fn the_margins_of_a_caption_meet_none_of_its_tables() {
    let table = |caption: BoxNode| {
        let mut style = bordered(styled(Display::Table), 5.0);
        style.margin.top = px(7.0);
        BoxNode::element(style, vec![caption, row_of(vec![cell_of("aaa")])])
    };
    let mut style = styled(Display::TableCaption);
    style.margin.top = px(3.0);
    style.margin.bottom = px(6.0);
    let inner = para_with("cap", |style| {
        style.margin.top = px(2.0);
        style.margin.bottom = px(4.0);
    });
    let caption = BoxNode::element(tinted(style.clone()), vec![inner]);
    let laid = run(&table(caption), 300.0, 400.0);
    // Seven and three over the caption, two and four round the line in it, six under it.
    assert_eq!(placed(&laid, "cap"), (0.0, 12.0));
    assert_eq!(
        rules(&laid),
        [
            ([0.0, 10.0, 40.0, 18.0], [0.0; 4]),
            ([0.0, 34.0, 40.0, 22.0], [5.0; 4]),
        ]
    );

    let mut long = floated(Float::Left, 10.0);
    long.height = basis(50.0);
    let float = BoxNode::element(long, vec![text("f")]);
    let caption = BoxNode::element(style, vec![float, text("c")]);
    let laid = run(&table(caption), 300.0, 400.0);
    assert_eq!(placed(&laid, "c"), (10.0, 10.0));
    assert_eq!(rules(&laid), [([0.0, 66.0, 40.0, 22.0], [5.0; 4])]);
}

/// §17.4 has a table's `position` be that of the box round it and its captions. So what is
/// positioned in it is by the corner of that one, and its insets move the captions as well.
#[test]
fn a_positioned_table_is_the_box_round_its_captions() {
    let apart = placed_at(Position::Absolute, Some(1.0), Some(2.0), None);
    let apart = BoxNode::element(apart, vec![text("p")]);
    let row = row_of(vec![BoxNode::element(
        styled(Display::TableCell),
        vec![text("aaa"), apart],
    )]);
    let mut style = bordered(styled(Display::Table), 5.0);
    style.position = Position::Relative;
    style.margin.top = px(7.0);
    let at = |style: &ComputedStyle, children: Vec<BoxNode>| {
        let laid = run(&BoxNode::element(style.clone(), children), 300.0, 400.0);
        let at = ["cap", "aaa", "p"].map(|text| match laid.text().contains(text) {
            true => placed(&laid, text),
            false => (0.0, 0.0),
        });
        (at, rules(&laid)[0].0)
    };
    let caption = || caption_of(base(), "cap");
    let table = [0.0, 19.0, 40.0, 22.0];
    assert_eq!(
        at(&style, vec![caption(), row.clone()]),
        ([(0.0, 7.0), (5.0, 24.0), (2.0, 8.0)], table)
    );
    assert_eq!(
        at(&style, vec![row.clone()]),
        (
            [(0.0, 0.0), (5.0, 12.0), (2.0, 8.0)],
            [0.0, 7.0, 40.0, 22.0]
        )
    );
    style.inset.top = Inset::Length(LengthPercentage::Px(100.0));
    assert_eq!(
        at(&style, vec![caption(), row]),
        (
            [(0.0, 107.0), (5.0, 124.0), (2.0, 108.0)],
            [0.0, 119.0, 40.0, 22.0]
        )
    );
}

/// A table that is transformed turns about the box round it and its captions
/// (`css-transforms-1` §3), which is there for that alone and draws nothing.
#[test]
fn a_transformed_table_turns_with_its_captions() {
    let turned = edged(base(), &|table| {
        table.transform = vec![tinker_pdf_css::property::Transform::Rotate(90.0)];
        table.background_color = Color::BLACK;
    });
    let laid = run(&turned.with_anchor(3), 300.0, 400.0);
    assert_eq!(
        rules(&laid),
        [
            ([0.0, 7.0, 48.0, 42.0], [0.0; 4]),
            ([0.0, 19.0, 48.0, 30.0], [5.0; 4]),
        ]
    );
    let boxes = &laid.pages[0].boxes;
    assert_eq!((boxes[0].anchor, boxes[1].anchor), (Some(3), Some(3)));
    assert_eq!(boxes[0].background.a, 0);
}

/// §17.4: a caption is set above its table.
#[test]
fn a_caption_is_set_above_its_table() {
    let tree = table_of(vec![
        BoxNode::element(styled(Display::TableCaption), vec![text("cap")]),
        row_of(vec![cell_of("a")]),
    ]);
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(laid.text(), "capa");
    let baselines = baselines(&laid, 0);
    assert!(baselines[0] < baselines[1], "{baselines:?}");
}

/// §17.5.3: a cell's box is its row's height, whatever its own content came
/// to.
///
/// A one-line cell beside a five-line one is painted five lines tall, and a
/// build without the rule draws a table with ragged backgrounds.
#[test]
fn a_cells_background_fills_its_whole_row() {
    let mut painted = styled(Display::TableCell);
    painted.background_color = Color {
        r: 9,
        g: 9,
        b: 9,
        a: 255,
    };
    let tree = table_of(vec![row_of(vec![
        BoxNode::element(painted.clone(), vec![text("one")]),
        BoxNode::element(painted, vec![text("a a a a a a a a a a")]),
    ])]);
    let laid = run(&tree, 100.0, 400.0);
    let boxes = &laid.pages[0].boxes;
    assert_eq!(boxes.len(), 2);
    assert!(
        close(boxes[0].height, boxes[1].height),
        "the short cell is {} tall and the tall one {}",
        boxes[0].height,
        boxes[1].height
    );
    assert!(boxes[0].height > 12.0, "the row is more than one line tall");
}

/// An empty cell still takes its column, so the cells after it are where the
/// grid says.
#[test]
fn an_empty_cell_still_takes_its_column() {
    let empty = BoxNode::element(styled(Display::TableCell), Vec::new());
    // A fixed layout, because that is the algorithm that gives an empty column
    // a width at all: §17.5.2.2 would give it its content's, which is nothing.
    let mut style = styled(Display::Table);
    style.table_layout = tinker_pdf_css::property::TableLayout::Fixed;
    style.width = Size::Length(LengthPercentage::Px(300.0));
    let tree = BoxNode::element(style, vec![row_of(vec![cell_of("a"), empty, cell_of("c")])]);
    let laid = run(&tree, 300.0, 400.0);
    let x = xs(&laid, 0);
    assert_eq!(x.len(), 2);
    assert!(
        close(x[1], 200.0),
        "the third cell is in the third column: {x:?}"
    );
}

/// A row group's background is painted under its rows' and its cells'.
#[test]
fn a_row_group_paints_under_its_cells() {
    let mut group = styled(Display::TableRowGroup);
    group.background_color = Color {
        r: 1,
        g: 1,
        b: 1,
        a: 255,
    };
    let mut cell = styled(Display::TableCell);
    cell.background_color = Color {
        r: 2,
        g: 2,
        b: 2,
        a: 255,
    };
    let tree = table_of(vec![BoxNode::element(
        group,
        vec![row_of(vec![BoxNode::element(cell, vec![text("a")])])],
    )]);
    let laid = run(&tree, 200.0, 400.0);
    let boxes = &laid.pages[0].boxes;
    assert_eq!(boxes.len(), 2);
    assert_eq!(boxes[0].background.r, 1, "the group is not painted first");
    assert_eq!(boxes[1].background.r, 2);
}

// ---- `css-flexbox-1`, milestone 12 -----------------------------------------

/// A flex container at a stated direction and wrap, with everything else at its
/// initial value.
fn flex_container(direction: FlexDirection, wrap: FlexWrap) -> ComputedStyle {
    let mut style = base();
    style.display = Display::Flex;
    style.flex_direction = direction;
    style.flex_wrap = wrap;
    style
}

/// One flex item at a stated `flex` shorthand, holding one word.
fn flex_item(body: &str, grow: f64, shrink: f64, basis: Size) -> BoxNode {
    let mut style = block();
    style.flex_grow = grow;
    style.flex_shrink = shrink;
    style.flex_basis = basis;
    BoxNode::element(style, vec![text(body)])
}

fn basis(value: f64) -> Size {
    Size::Length(LengthPercentage::Px(value))
}

/// The left edge of every run on a page, which is where a row container put its
/// items.
fn lefts(laid: &Layout) -> Vec<f64> {
    xs(laid, 0)
}

/// `display: flex` lays its children out **beside** one another, which is the
/// difference between a flex container and every other block container in this
/// crate.
#[test]
fn a_flex_container_puts_its_items_on_one_line() {
    let tree = BoxNode::element(
        flex_container(FlexDirection::Row, FlexWrap::NoWrap),
        vec![
            flex_item("aa", 0.0, 1.0, Size::Auto),
            flex_item("bb", 0.0, 1.0, Size::Auto),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    let x = lefts(&laid);
    let y = baselines(&laid, 0);
    assert_eq!(x.len(), 2, "{x:?}");
    assert!(x[1] > x[0], "the second item is beside the first: {x:?}");
    assert!(close(y[0], y[1]), "and on the same line: {y:?}");
    assert_eq!(laid.text(), "aabb");
}

/// `display: inline-flex` is a flex layout inside and an **atomic inline** on
/// the outside, `css-flexbox-1` §3: in a paragraph, the text before it, its
/// two items and the text after it are on one line, the items side by side,
/// and nothing is warned about. As the root it is blockified (CSS 2.2 §9.7)
/// and is the flex container it says it is.
#[test]
fn inline_flex_is_a_flex_container_set_on_the_line() {
    let mut style = flex_container(FlexDirection::Row, FlexWrap::NoWrap);
    style.display = Display::InlineFlex;
    let flex = BoxNode::element(
        style.clone(),
        vec![
            flex_item("aa", 0.0, 1.0, Size::Auto),
            flex_item("bb", 0.0, 1.0, Size::Auto),
        ],
    );
    let tree = BoxNode::element(block(), vec![text("x "), flex, text(" y")]);
    let laid = run(&tree, 200.0, 400.0);
    let x = lefts(&laid);
    let y = baselines(&laid, 0);
    assert_eq!(laid.text().replace(' ', ""), "xaabby");
    assert_eq!(x.len(), 4, "{x:?}");
    assert!(
        x.windows(2).all(|pair| pair[1] > pair[0]),
        "left to right on one line: {x:?}"
    );
    assert!(
        y.iter().all(|baseline| close(*baseline, y[0])),
        "one baseline: {y:?}"
    );
    assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
    let root = BoxNode::element(
        style,
        vec![
            flex_item("aa", 0.0, 1.0, Size::Auto),
            flex_item("bb", 0.0, 1.0, Size::Auto),
        ],
    );
    let laid = run(&root, 200.0, 400.0);
    let x = lefts(&laid);
    assert!(x[1] > x[0], "a flex layout: {x:?}");
    assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
    // §8.5: a flex container's baseline is its **first** baseline set, where
    // an inline-block's is its last line's — so the text beside a column of
    // two items sits on the first item's baseline.
    let mut column = flex_container(FlexDirection::Column, FlexWrap::NoWrap);
    column.display = Display::InlineFlex;
    let stacked = BoxNode::element(
        column,
        vec![
            flex_item("aa", 0.0, 1.0, Size::Auto),
            flex_item("bb", 0.0, 1.0, Size::Auto),
        ],
    );
    let laid = run(
        &BoxNode::element(block(), vec![text("x "), stacked]),
        200.0,
        400.0,
    );
    let at = |word: &str| {
        laid.pages[0]
            .runs
            .iter()
            .find(|run| run.text.trim() == word)
            .map(|run| run.y)
            .unwrap_or_else(|| panic!("no run {word}"))
    };
    assert!(close(at("x"), at("aa")), "{} {}", at("x"), at("aa"));
    assert!(at("bb") > at("aa"), "the second item is below the first");
}

/// `flex-direction: column` stacks the items and `row` sets them side by side,
/// and the same fixture says which is which.
#[test]
fn flex_direction_decides_which_axis_is_the_main_one() {
    let items = || {
        vec![
            flex_item("aa", 0.0, 1.0, Size::Auto),
            flex_item("bb", 0.0, 1.0, Size::Auto),
        ]
    };
    let across = run(
        &BoxNode::element(
            flex_container(FlexDirection::Row, FlexWrap::NoWrap),
            items(),
        ),
        200.0,
        400.0,
    );
    let down = run(
        &BoxNode::element(
            flex_container(FlexDirection::Column, FlexWrap::NoWrap),
            items(),
        ),
        200.0,
        400.0,
    );
    let (ax, ay) = (lefts(&across), baselines(&across, 0));
    let (dx, dy) = (lefts(&down), baselines(&down, 0));
    assert!(ax[1] > ax[0] && close(ay[0], ay[1]), "row: {ax:?} {ay:?}");
    assert!(
        close(dx[0], dx[1]) && dy[1] > dy[0],
        "column: {dx:?} {dy:?}"
    );
}

/// `row-reverse` is not `row` read backwards by the caller: main-start is the
/// **right** edge, so the first item in the document is the rightmost one.
#[test]
fn row_reverse_puts_the_first_item_last() {
    let tree = BoxNode::element(
        flex_container(FlexDirection::RowReverse, FlexWrap::NoWrap),
        vec![
            flex_item("aa", 0.0, 1.0, basis(50.0)),
            flex_item("bb", 0.0, 1.0, basis(50.0)),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    let x = lefts(&laid);
    assert!(x[0] > x[1], "the first item is on the right: {x:?}");
    assert!(close(x[0], 150.0) && close(x[1], 100.0), "{x:?}");
    // And the text still reads in document order, which is §5.1's own limit:
    // the boxes move and the words do not.
    assert_eq!(laid.text(), "aabb");
}

/// `flex-wrap: nowrap` overflows and `wrap` starts a second line, over the same
/// three items that do not fit.
#[test]
fn flex_wrap_is_the_difference_between_overflowing_and_a_second_line() {
    let items = || {
        vec![
            flex_item("a", 0.0, 0.0, basis(80.0)),
            flex_item("b", 0.0, 0.0, basis(80.0)),
            flex_item("c", 0.0, 0.0, basis(80.0)),
        ]
    };
    let one = run(
        &BoxNode::element(
            flex_container(FlexDirection::Row, FlexWrap::NoWrap),
            items(),
        ),
        200.0,
        400.0,
    );
    let two = run(
        &BoxNode::element(flex_container(FlexDirection::Row, FlexWrap::Wrap), items()),
        200.0,
        400.0,
    );
    let (ox, oy) = (lefts(&one), baselines(&one, 0));
    let (wx, wy) = (lefts(&two), baselines(&two, 0));
    assert!(
        close(oy[0], oy[1]) && close(oy[1], oy[2]) && close(ox[2], 160.0),
        "nowrap keeps one line and overflows: {ox:?} {oy:?}"
    );
    assert!(
        close(wy[0], wy[1]) && wy[2] > wy[1] && close(wx[2], 0.0),
        "wrap starts a second line: {wx:?} {wy:?}"
    );
}

/// `wrap-reverse` stacks the lines the other way, which is a different fact
/// from wrapping at all.
#[test]
fn wrap_reverse_stacks_the_lines_upwards() {
    let tree = BoxNode::element(
        flex_container(FlexDirection::Row, FlexWrap::WrapReverse),
        vec![
            flex_item("a", 0.0, 0.0, basis(120.0)),
            flex_item("b", 0.0, 0.0, basis(120.0)),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    let y = baselines(&laid, 0);
    assert!(y[0] > y[1], "the first line is below the second: {y:?}");
    assert_eq!(laid.text(), "ab");
}

/// `flex-grow` shares the free space out in proportion to the factor.
#[test]
fn flex_grow_shares_the_free_space_in_proportion() {
    let tree = BoxNode::element(
        flex_container(FlexDirection::Row, FlexWrap::NoWrap),
        vec![
            flex_item("a", 1.0, 1.0, basis(0.0)),
            flex_item("b", 3.0, 1.0, basis(0.0)),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    let x = lefts(&laid);
    // 200 in the ratio 1:3 is 50 and 150, so the second item starts at 50.
    assert!(close(x[0], 0.0) && close(x[1], 50.0), "{x:?}");
}

/// `flex-shrink` takes the overflow back in proportion to the factor **times
/// the base size**, which is not the same as in proportion to the factor.
///
/// The two answers differ here on purpose: one item of 300 and one of 100 in a
/// container of 200 overflow by 200. Scaled by the base size the shares are
/// 3:1, so the wide one loses 150 and the narrow one 50 — 150 and 50. In
/// proportion to the raw factor they would lose 100 each, which is 200 and 0
/// and puts the narrow item at zero width.
#[test]
fn flex_shrink_is_scaled_by_the_base_size() {
    let tree = BoxNode::element(
        flex_container(FlexDirection::Row, FlexWrap::NoWrap),
        vec![
            flex_item("a", 0.0, 1.0, basis(300.0)),
            flex_item("b", 0.0, 1.0, basis(100.0)),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    let x = lefts(&laid);
    assert!(close(x[1], 150.0), "the second item starts at 150: {x:?}");
}

/// `flex-basis` is read **before** `width`, which is the whole point of the
/// property.
#[test]
fn flex_basis_beats_the_width_property() {
    let mut with_width = block();
    with_width.width = Size::Length(LengthPercentage::Px(150.0));
    with_width.flex_basis = basis(50.0);
    let tree = BoxNode::element(
        flex_container(FlexDirection::Row, FlexWrap::NoWrap),
        vec![
            BoxNode::element(with_width, vec![text("a")]),
            flex_item("b", 0.0, 0.0, basis(20.0)),
        ],
    );
    let laid = run(&tree, 400.0, 400.0);
    let x = lefts(&laid);
    assert!(
        close(x[1], 50.0),
        "the first item is 50 wide and not 150: {x:?}"
    );
}

/// `justify-content` moves the items along the **main** axis, which a column of
/// y-offsets cannot see.
#[test]
fn justify_content_puts_the_line_where_it_says() {
    let at = |kind| {
        let mut style = flex_container(FlexDirection::Row, FlexWrap::NoWrap);
        style.justify_content = kind;
        let laid = run(
            &BoxNode::element(
                style,
                vec![
                    flex_item("a", 0.0, 0.0, basis(50.0)),
                    flex_item("b", 0.0, 0.0, basis(50.0)),
                ],
            ),
            200.0,
            400.0,
        );
        lefts(&laid)
    };
    let start = at(JustifyContent::FlexStart);
    assert!(close(start[0], 0.0) && close(start[1], 50.0), "{start:?}");
    let end = at(JustifyContent::FlexEnd);
    assert!(close(end[0], 100.0) && close(end[1], 150.0), "{end:?}");
    let centre = at(JustifyContent::Center);
    assert!(
        close(centre[0], 50.0) && close(centre[1], 100.0),
        "{centre:?}"
    );
    let between = at(JustifyContent::SpaceBetween);
    assert!(
        close(between[0], 0.0) && close(between[1], 150.0),
        "{between:?}"
    );
    let around = at(JustifyContent::SpaceAround);
    assert!(
        close(around[0], 25.0) && close(around[1], 125.0),
        "{around:?}"
    );
    let evenly = at(JustifyContent::SpaceEvenly);
    assert!(
        close(evenly[0], 100.0 / 3.0) && close(evenly[1], 200.0 / 3.0 + 50.0),
        "{evenly:?}"
    );
}

/// `align-items` moves every item along the **cross** axis, and `stretch` moves
/// none of them because it resizes them instead.
#[test]
fn align_items_puts_a_short_item_where_it_says() {
    let at = |kind| {
        let mut style = flex_container(FlexDirection::Row, FlexWrap::NoWrap);
        style.align_items = kind;
        let mut tall = block();
        tall.height = Size::Length(LengthPercentage::Px(60.0));
        let laid = run(
            &BoxNode::element(
                style,
                vec![
                    BoxNode::element(tall, vec![text("a")]),
                    flex_item("b", 0.0, 0.0, basis(50.0)),
                ],
            ),
            200.0,
            400.0,
        );
        baselines(&laid, 0)
    };
    let start = at(AlignItems::FlexStart);
    assert!(close(start[0], start[1]), "both at the top: {start:?}");
    let end = at(AlignItems::FlexEnd);
    assert!(end[1] > end[0], "the short one at the bottom: {end:?}");
    let centre = at(AlignItems::Center);
    let (top, bottom) = (at(AlignItems::FlexStart), at(AlignItems::FlexEnd));
    assert!(
        centre[1] > top[1] && centre[1] < bottom[1],
        "and between the two: {centre:?}"
    );
}

/// `align-self` is one item's answer and overrides the container's, which is a
/// different fact from `align-items` working at all.
#[test]
fn align_self_overrides_the_containers_align_items() {
    let mut style = flex_container(FlexDirection::Row, FlexWrap::NoWrap);
    style.align_items = AlignItems::FlexStart;
    let mut tall = block();
    tall.height = Size::Length(LengthPercentage::Px(60.0));
    let mut moved = block();
    moved.flex_basis = basis(50.0);
    moved.align_self = AlignSelf::FlexEnd;
    let tree = BoxNode::element(
        style,
        vec![
            BoxNode::element(tall, vec![text("a")]),
            BoxNode::element(moved, vec![text("b")]),
            flex_item("c", 0.0, 0.0, basis(50.0)),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    let y = baselines(&laid, 0);
    assert!(
        y[1] > y[0] && close(y[2], y[0]),
        "only the item that asked for it moved: {y:?}"
    );
}

/// `align-content` moves the **lines** and has no effect on a single-line
/// container, which is §8.4's own first sentence.
#[test]
fn align_content_moves_the_lines_and_only_when_there_are_two() {
    let at = |kind, wrap| {
        let mut style = flex_container(FlexDirection::Row, wrap);
        style.align_content = kind;
        style.height = Size::Length(LengthPercentage::Px(200.0));
        let laid = run(
            &BoxNode::element(
                style,
                vec![
                    flex_item("a", 0.0, 0.0, basis(120.0)),
                    flex_item("b", 0.0, 0.0, basis(120.0)),
                ],
            ),
            200.0,
            400.0,
        );
        baselines(&laid, 0)
    };
    let start = at(AlignContent::FlexStart, FlexWrap::Wrap);
    let end = at(AlignContent::FlexEnd, FlexWrap::Wrap);
    assert!(
        end[0] > start[0],
        "two lines move to the bottom: {start:?} {end:?}"
    );
    // And the same declaration over one line moves nothing at all.
    let one_start = at(AlignContent::FlexStart, FlexWrap::NoWrap);
    let one_end = at(AlignContent::FlexEnd, FlexWrap::NoWrap);
    assert_eq!(
        one_start, one_end,
        "align-content has no effect on a single-line container"
    );
}

/// `order` moves the boxes and does **not** move the words, which is §5.4's own
/// note and the reason text conservation survives it.
#[test]
fn order_moves_the_boxes_and_not_the_reading_order() {
    let mut second = block();
    second.flex_basis = basis(50.0);
    second.order = -1;
    let tree = BoxNode::element(
        flex_container(FlexDirection::Row, FlexWrap::NoWrap),
        vec![
            flex_item("aa", 0.0, 0.0, basis(50.0)),
            BoxNode::element(second, vec![text("bb")]),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    let runs = &laid.pages[0].runs;
    let placed: Vec<(f64, &str)> = runs.iter().map(|r| (r.x, r.text.as_str())).collect();
    assert!(
        placed.iter().find(|(_, t)| *t == "bb").expect("bb").0 < 1e-9,
        "the ordered item is first on the line: {placed:?}"
    );
    assert_eq!(
        laid.text(),
        "aabb",
        "and the words still read in document order"
    );
}

/// §9.7's loop, rather than one division: an item that cannot shrink past its
/// content gives the space back and the **other** item absorbs it.
#[test]
fn the_flexible_length_resolution_redistributes_after_a_minimum_bites() {
    let items = [
        flex::Item {
            grow: 0.0,
            shrink: 1.0,
            base: 100.0,
            hypothetical: 100.0,
            min: 90.0,
            max: f64::INFINITY,
            extra: 0.0,
        },
        flex::Item {
            grow: 0.0,
            shrink: 1.0,
            base: 100.0,
            hypothetical: 100.0,
            min: 0.0,
            max: f64::INFINITY,
            extra: 0.0,
        },
    ];
    let used = flex::resolve(&items, 100.0);
    // One pass would give 50 and 50, then clamp the first to 90 and stop --
    // 140 in a container of 100. The loop freezes the first at 90 and gives the
    // rest of the deficit to the second.
    assert!(close(used[0], 90.0) && close(used[1], 10.0), "{used:?}");
}

/// §9.7 step 4b's `< 1` clause: flex factors summing to less than one
/// distribute only that fraction of the free space.
#[test]
fn flex_factors_below_one_leave_the_rest_of_the_space_empty() {
    let items = [flex::Item {
        grow: 0.5,
        shrink: 1.0,
        base: 0.0,
        hypothetical: 0.0,
        min: 0.0,
        max: f64::INFINITY,
        extra: 0.0,
    }];
    let used = flex::resolve(&items, 200.0);
    assert!(
        close(used[0], 100.0),
        "half the room and not all of it: {used:?}"
    );
}

/// §9.3's own clause: a line takes at least one item however wide it is.
#[test]
fn a_flex_line_always_takes_one_item() {
    let items = [
        flex::Item {
            grow: 0.0,
            shrink: 0.0,
            base: 500.0,
            hypothetical: 500.0,
            min: 0.0,
            max: f64::INFINITY,
            extra: 0.0,
        },
        flex::Item {
            grow: 0.0,
            shrink: 0.0,
            base: 500.0,
            hypothetical: 500.0,
            min: 0.0,
            max: f64::INFINITY,
            extra: 0.0,
        },
    ];
    assert_eq!(
        flex::lines(&items, 100.0, FlexWrap::Wrap, 0.0),
        vec![(0, 1), (1, 2)]
    );
    assert_eq!(
        flex::lines(&items, 100.0, FlexWrap::NoWrap, 0.0),
        vec![(0, 2)],
        "and `nowrap` is one line whatever it costs"
    );
}

/// §5.4's stability: two items in the same ordinal group keep document order.
#[test]
fn the_order_sort_is_stable() {
    assert_eq!(flex::ordered(&[2, 1, 2, 1]), vec![1, 3, 0, 2]);
}

/// A flex item's text is conserved through wrapping, ordering and alignment,
/// which is the invariant a box-moving milestone is most likely to break.
#[test]
fn a_flex_container_conserves_its_text() {
    let mut style = flex_container(FlexDirection::RowReverse, FlexWrap::Wrap);
    style.justify_content = JustifyContent::SpaceBetween;
    style.align_items = AlignItems::Center;
    let mut ordered = block();
    ordered.order = -2;
    ordered.flex_basis = basis(90.0);
    let tree = BoxNode::element(
        style,
        vec![
            flex_item("one", 0.0, 0.0, basis(90.0)),
            BoxNode::element(ordered, vec![text("two")]),
            flex_item("three", 0.0, 0.0, basis(90.0)),
            flex_item("four", 0.0, 0.0, basis(90.0)),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    // Each item is its own block, so the words meet with nothing between them:
    // what is asserted is that every character survived reversing the
    // direction, wrapping the line, reordering one item and centring them all.
    assert_eq!(laid.text(), "onetwothreefour");
}

/// A flex line taller than a page is **cut**, which is the same class-3 break
/// a table band gets and the reason the two are one payload.
///
/// Six paragraphs of one twelve-point line each is seventy-two points of
/// column container against a thirty-point page: two lines a page, three
/// pages, and the letters in order.
#[test]
fn a_flex_line_taller_than_a_page_is_cut() {
    let tree = BoxNode::element(
        flex_container(FlexDirection::Column, FlexWrap::NoWrap),
        vec![
            para("a"),
            para("b"),
            para("c"),
            para("d"),
            para("e"),
            para("f"),
        ],
    );
    let laid = run(&tree, 200.0, 30.0);
    assert!(
        laid.pages.len() > 1,
        "the line was drawn on one page rather than cut: {} pages",
        laid.pages.len()
    );
    assert!(
        !laid
            .warnings
            .iter()
            .any(|(w, _)| *w == Warning::FlexLineTallerThanPage),
        "a line that was cut is not a line that overflowed: {:?}",
        laid.warnings
    );
    assert_eq!(laid.text(), "abcdef");
    let per_page: Vec<String> = (0..laid.pages.len())
        .map(|at| page_text(&laid, at))
        .collect();
    assert!(
        per_page.iter().all(|page| !page.is_empty()),
        "the cut left a page with nothing on it: {per_page:?}"
    );
}

/// A row container of several lines **can** be broken between two of them,
/// which is the other half of the sentence above.
#[test]
fn a_row_container_breaks_between_its_lines() {
    let tree = BoxNode::element(
        flex_container(FlexDirection::Row, FlexWrap::Wrap),
        vec![
            flex_item("a", 0.0, 0.0, basis(120.0)),
            flex_item("b", 0.0, 0.0, basis(120.0)),
            flex_item("c", 0.0, 0.0, basis(120.0)),
        ],
    );
    let laid = run(&tree, 200.0, 26.0);
    assert!(laid.pages.len() > 1, "one page holds every line");
    assert!(
        !laid
            .warnings
            .iter()
            .any(|(w, _)| *w == Warning::FlexLineTallerThanPage),
        "a line that fits is not a line that overflows: {:?}",
        laid.warnings
    );
    assert_eq!(laid.text(), "abc");
}

/// A flex item with one property tweaked, so a clause can be a fixture without
/// a second constructor per property.
fn tweaked_item(
    body: &str,
    grow: f64,
    shrink: f64,
    basis_value: Size,
    tweak: impl FnOnce(&mut ComputedStyle),
) -> BoxNode {
    let mut style = block();
    style.flex_grow = grow;
    style.flex_shrink = shrink;
    style.flex_basis = basis_value;
    tweak(&mut style);
    BoxNode::element(style, vec![text(body)])
}

/// `css-flexbox-1` §9.7 step 4d: a `max-width` stops a `flex-grow` item, and
/// the space it refused goes to the other one.
///
/// Two items of a hundred points of basis in a three-hundred-point container:
/// a hundred points of free space, shared equally by `flex-grow: 1` each, and
/// both would be a hundred and fifty. A `max-width: 120px` on the first freezes
/// it at a hundred and twenty and §9.7's **loop** — not a division — gives the
/// other the thirty it gave back, so it is a hundred and eighty.
#[test]
fn a_max_width_freezes_a_growing_item_and_the_rest_absorbs_it() {
    let capped = tweaked_item("a", 1.0, 1.0, basis(100.0), |style| {
        style.max_width = max_px(120.0);
    });
    let tree = BoxNode::element(
        flex_container(FlexDirection::Row, FlexWrap::NoWrap),
        vec![capped, flex_item("b", 1.0, 1.0, basis(100.0))],
    );
    let laid = run(&tree, 300.0, 400.0);
    let x = xs(&laid, 0);
    assert_eq!(x.len(), 2, "{x:?}");
    assert!(close(x[0], 0.0), "{x:?}");
    assert!(
        close(x[1], 120.0),
        "the capped item did not stop at its maximum: {x:?}"
    );
}

/// §4.5: a **stated** `min-width` replaces the automatic minimum rather than
/// losing to it.
///
/// §4.5 applies to `min-width: auto` and to nothing else. The automatic
/// minimum of an item holding `"wide"` is forty points — its longest word —
/// and a `min-width: 10px` says the item may be ten. A build that took the
/// larger of the two could never make a flex item narrower than a word,
/// however small a minimum the book wrote.
#[test]
fn a_stated_min_width_replaces_the_automatic_minimum() {
    let make = |minimum: MinSize| {
        let item = tweaked_item("wide", 0.0, 1.0, basis(100.0), |style| {
            style.min_width = minimum;
        });
        let tree = BoxNode::element(
            flex_container(FlexDirection::Row, FlexWrap::NoWrap),
            vec![item, flex_item("b", 0.0, 1.0, basis(100.0))],
        );
        let laid = run(&tree, 60.0, 400.0);
        xs(&laid, 0)[1]
    };
    // Two hundred points of basis into sixty: a hundred and forty to shrink
    // away, shared equally by the scaled factors, so both items want thirty.
    // `"wide"` is forty points of automatic minimum and **does** bite at
    // thirty: the first item freezes at forty and §9.7's loop gives the second
    // what is left, which is twenty. So the second item's left edge is at
    // forty.
    //
    // A stated `min-width: 10px` is smaller than the automatic minimum, and
    // the whole clause is that it **replaces** it rather than losing to it: no
    // minimum bites, both items are thirty, and the second starts at thirty. A
    // build that took the larger of the two gives forty for both values, which
    // is why the fixture is a minimum below the automatic one and not above it.
    assert!(
        close(make(MinSize::Auto), 40.0),
        "the automatic minimum did not bite: {}",
        make(MinSize::Auto)
    );
    assert!(
        close(make(min_px(10.0)), 30.0),
        "a stated minimum smaller than the automatic one did not replace it: {}",
        make(min_px(10.0))
    );
}

/// §9.2 step 4 and §9.3 step 5: the **hypothetical** main size is what lines
/// are collected against, so a `max-width` decides how many lines there are.
///
/// Three items of a hundred points of basis, each capped at fifty, in a
/// two-hundred-and-fifty-point container. Clamped, the hypothetical sizes are
/// fifty and a hundred and fifty fits one line. Unclamped they are a hundred,
/// two fit and the third wraps — and every item still ends up fifty wide,
/// because §9.7 step 4d clamps them anyway. The sizes are right and the book
/// has a line break in it that nothing asked for, which is why this clause
/// needs a fixture of its own.
#[test]
fn a_max_width_decides_how_many_flex_lines_there_are() {
    let capped = || {
        tweaked_item("x", 0.0, 0.0, basis(100.0), |style| {
            style.max_width = max_px(50.0);
        })
    };
    let tree = BoxNode::element(
        flex_container(FlexDirection::Row, FlexWrap::Wrap),
        vec![capped(), capped(), capped()],
    );
    let laid = run(&tree, 250.0, 400.0);
    let ys = baselines(&laid, 0);
    assert_eq!(ys.len(), 3, "{ys:?}");
    assert!(
        close(ys[0], ys[1]) && close(ys[1], ys[2]),
        "the items wrapped onto more than one line: {ys:?}"
    );
}

/// §9.4 step 11: a column container's item is stretched across the cross axis
/// *"clamped by the used min and max cross sizes"* — which for a column
/// container is `max-width`.
///
/// The axis mapping is the clause: `max-width` is a **cross** maximum here and
/// a main one in a row container, and a build that read it on the main axis of
/// both honours half the books.
/// **What this asserts is where the item sits, not how wide it is.** A flex
/// item is laid out again through the ordinary block path, which clamps its
/// width a second time — so a build that skipped the clamp *here* still paints
/// a box of the right width, and a fixture that only measured the width would
/// pass with this step missing entirely. What such a build gets wrong is the
/// item's **cross size as §8.3 sees it**, which is the number the alignment is
/// computed against: `align-items: center` then centres a hundred and seventy
/// points of box that is drawn twenty wide, and the paragraph starts fifteen
/// points from the left of a two-hundred-point page instead of ninety.
#[test]
fn a_max_width_clamps_a_column_containers_cross_size() {
    let mut container = flex_container(FlexDirection::Column, FlexWrap::NoWrap);
    container.align_items = AlignItems::Center;
    let mut item = tinted(block());
    item.max_width = max_px(20.0);
    let tree = BoxNode::element(
        container,
        vec![BoxNode::element(item, vec![text("aa bb cc dd ee ff")])],
    );
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(
        first_width(&laid, 0),
        20.0,
        "the stretch ran past the maximum"
    );
    let x = xs(&laid, 0);
    assert!(
        close(x[0], 90.0),
        "a twenty-point item centred in two hundred points starts at ninety: {x:?}"
    );
}

/// §9.4 step 8 and §9.2: a container is no lower than its `min-height`, so what is over
/// is there to align its lines in where it is a row, and to share among its items or to
/// put round them where it is a column.
#[test]
fn a_containers_least_height_is_there_for_its_items() {
    let laid_out = |direction, wrap, state: &dyn Fn(&mut ComputedStyle)| {
        let mut container = flex_container(direction, wrap);
        container.min_height = min_px(100.0);
        container.align_items = AlignItems::FlexStart;
        container.align_content = AlignContent::FlexStart;
        state(&mut container);
        let mut first = flex_item("a", 0.0, 0.0, Size::Auto);
        first.style = tinted(first.style);
        let items = vec![first, flex_item("b", 0.0, 0.0, Size::Auto)];
        let container = BoxNode::element(container, items);
        let tree = BoxNode::element(block(), vec![container, para("z")]);
        let laid = run(&tree, 200.0, 400.0);
        assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
        let [a, b, z] = ["a", "b", "z"].map(|line| placed(&laid, line).1);
        assert_eq!(z, 100.0);
        (a, b, laid.pages[0].boxes[0].height)
    };
    let row = |wrap, state: &dyn Fn(&mut ComputedStyle)| laid_out(FlexDirection::Row, wrap, state);
    let one = FlexWrap::NoWrap;
    assert_eq!(row(one, &|_| {}), (0.0, 0.0, 12.0));
    let centred = |style: &mut ComputedStyle| style.align_items = AlignItems::Center;
    assert_eq!(row(one, &centred), (44.0, 44.0, 12.0));
    let stretched = |style: &mut ComputedStyle| style.align_items = AlignItems::Stretch;
    assert_eq!(row(one, &stretched), (0.0, 0.0, 100.0));
    let at_the_end = |style: &mut ComputedStyle| style.align_content = AlignContent::FlexEnd;
    let narrow = |style: &mut ComputedStyle| {
        at_the_end(style);
        style.width = basis(10.0);
    };
    assert_eq!(row(FlexWrap::Wrap, &narrow), (76.0, 88.0, 12.0));

    let column = |state: &dyn Fn(&mut ComputedStyle)| {
        laid_out(FlexDirection::Column, FlexWrap::NoWrap, state)
    };
    assert_eq!(column(&|_| {}), (0.0, 12.0, 12.0));
    let centred = |style: &mut ComputedStyle| style.justify_content = JustifyContent::Center;
    assert_eq!(column(&centred), (38.0, 50.0, 12.0));

    let mut grown = flex_container(FlexDirection::Column, FlexWrap::NoWrap);
    grown.min_height = min_px(100.0);
    let items = vec![
        flex_item("a", 0.0, 0.0, Size::Auto),
        flex_item("b", 1.0, 0.0, Size::Auto),
        flex_item("c", 0.0, 0.0, Size::Auto),
    ];
    let laid = run(&BoxNode::element(grown, items), 200.0, 400.0);
    assert_eq!(placed(&laid, "c").1, 88.0);
}

/// §9.2 and §9.3: `max-height` is the most a column container has for its items, which
/// wrap at it where it says that they may, and give way to it where they can. What does
/// not fit goes on past the container, at the end that the items are not laid from (§9.5).
#[test]
fn a_column_containers_greatest_height_is_what_its_items_have() {
    let laid_out = |direction, wrap, least: Option<f64>| {
        let mut container = flex_container(direction, wrap);
        container.max_height = max_px(60.0);
        let items = ["a", "b", "c"].map(|body| {
            let mut item = para(body);
            item.style.height = basis(30.0);
            item.style.min_height = least.map_or(MinSize::Auto, min_px);
            item
        });
        let container = BoxNode::element(container, items.to_vec());
        let tree = BoxNode::element(block(), vec![para("T"), container, para("z")]);
        run(&tree, 200.0, 400.0)
    };
    let tops = |laid: &Layout| ["a", "b", "c", "z"].map(|line| placed(laid, line).1);

    let wrapped = laid_out(FlexDirection::Column, FlexWrap::Wrap, None);
    assert_eq!(tops(&wrapped), [12.0, 42.0, 12.0, 72.0]);
    assert!(wrapped.warnings.is_empty(), "{:?}", wrapped.warnings);
    let given_way = laid_out(FlexDirection::Column, FlexWrap::NoWrap, None);
    assert_eq!(tops(&given_way), [12.0, 32.0, 52.0, 72.0]);
    assert!(given_way.warnings.is_empty(), "{:?}", given_way.warnings);
    for (direction, expected) in [
        (FlexDirection::Column, [12.0, 42.0, 72.0, 72.0]),
        (FlexDirection::ColumnReverse, [42.0, 12.0, -18.0, 72.0]),
    ] {
        let laid = laid_out(direction, FlexWrap::NoWrap, Some(30.0));
        assert_eq!(tops(&laid), expected, "{direction:?}");
        assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
    }
}

/// CSS 2.2 §10.5: a percentage of a height that is not known is `auto`, on a flex
/// container and a table's row as on any other box: it is not one of the width round it.
#[test]
fn a_percentage_height_is_none_of_the_width() {
    for direction in [FlexDirection::Row, FlexDirection::Column] {
        let mut container = flex_container(direction, FlexWrap::NoWrap);
        container.height = Size::Length(LengthPercentage::Percent(100.0));
        container.justify_content = JustifyContent::FlexEnd;
        let mut item = flex_item("a", 0.0, 0.0, Size::Auto);
        item.style = tinted(item.style);
        let container = BoxNode::element(container, vec![item]);
        let laid = run(
            &BoxNode::element(block(), vec![container, para("z")]),
            200.0,
            400.0,
        );
        assert_eq!(laid.pages[0].boxes[0].height, 12.0, "{direction:?}");
        assert_eq!(placed(&laid, "a").1, 0.0, "{direction:?}");
        assert_eq!(placed(&laid, "z").1, 12.0, "{direction:?}");
    }
    let mut row = row_of(vec![cell_of("a")]);
    row.style.height = Size::Length(LengthPercentage::Percent(100.0));
    let tree = BoxNode::element(block(), vec![table_of(vec![row]), para("z")]);
    assert_eq!(placed(&run(&tree, 200.0, 400.0), "z").1, 12.0);
}

// ---- `css-align-3` §8.1, the gap between flex items ------------------------

/// A flex container with the two gaps stated.
fn gapped(direction: FlexDirection, wrap: FlexWrap, column: f64, row: f64) -> ComputedStyle {
    let mut style = flex_container(direction, wrap);
    style.column_gap = Gap::Length(LengthPercentage::Px(column));
    style.row_gap = Gap::Length(LengthPercentage::Px(row));
    style
}

/// §8.1: `column-gap` separates the **items** of a row container, and it goes
/// between them and not after the last.
///
/// Three fifty-point items and a twenty-point gap: the second starts at
/// seventy and the third at a hundred and forty. A build that added a gap after
/// the last one would put the same items in the same places and only be wrong
/// about how much room they took, which is why the wrapping fixture below
/// exists as well.
#[test]
fn a_column_gap_separates_a_row_containers_items() {
    let tree = BoxNode::element(
        gapped(FlexDirection::Row, FlexWrap::NoWrap, 20.0, 0.0),
        vec![
            flex_item("a", 0.0, 0.0, basis(50.0)),
            flex_item("b", 0.0, 0.0, basis(50.0)),
            flex_item("c", 0.0, 0.0, basis(50.0)),
        ],
    );
    let laid = run(&tree, 400.0, 400.0);
    assert_eq!(xs(&laid, 0), vec![0.0, 70.0, 140.0]);
}

/// §8.1's axis mapping: in a **column** container it is `row-gap` that
/// separates the items, because `row-gap` is the block-axis gap and a column
/// container's main axis is the block axis.
///
/// The same declaration on the same items in the other direction. A build that
/// read `column-gap` as "the gap between flex items" gets every row container
/// right and every column container wrong, and no fixture written in one
/// direction can tell.
#[test]
fn a_column_containers_items_are_separated_by_the_row_gap() {
    let tree = BoxNode::element(
        gapped(FlexDirection::Column, FlexWrap::NoWrap, 99.0, 20.0),
        vec![para("a"), para("b")],
    );
    let laid = run(&tree, 400.0, 400.0);
    let ys = baselines(&laid, 0);
    // Twelve-point lines: the second item's baseline is twelve plus twenty of
    // gap below the first's.
    assert!(close(ys[1] - ys[0], 32.0), "{ys:?}");
}

/// A column container that states no height is as high as its items and the gaps between
/// them, so none of them gives way to a gap, `column-reverse` has them in that height,
/// and nothing is said to overflow.
#[test]
fn a_column_container_of_no_stated_height_holds_its_gaps() {
    let tall = |body| {
        let mut item = para(body);
        item.style.height = basis(50.0);
        item
    };
    for (direction, tops) in [
        (FlexDirection::Column, [12.0, 82.0, 132.0]),
        (FlexDirection::ColumnReverse, [82.0, 12.0, 132.0]),
    ] {
        let container = gapped(direction, FlexWrap::NoWrap, 0.0, 20.0);
        let container = BoxNode::element(container, vec![tall("a"), tall("b")]);
        let tree = BoxNode::element(block(), vec![para("T"), container, para("z")]);
        let laid = run(&tree, 200.0, 400.0);
        let found = ["a", "b", "z"].map(|line| placed(&laid, line).1);
        assert_eq!(found, tops, "{direction:?}");
        assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
    }
}

/// §9.3 step 5: the gap is part of what a line has to **fit**, so it decides
/// where the container wraps.
///
/// Two fifty-point items in a hundred-and-ten-point container: with no gap
/// they share a line, and with a twenty-point gap they cannot — a hundred and
/// twenty is more than a hundred and ten. A build that collected lines without
/// the gaps keeps them on one line and then overflows by exactly the gap it
/// forgot.
#[test]
fn the_gap_decides_where_a_flex_container_wraps() {
    let laid_out = |gap: f64| {
        let tree = BoxNode::element(
            gapped(FlexDirection::Row, FlexWrap::Wrap, gap, 0.0),
            vec![
                flex_item("a", 0.0, 0.0, basis(50.0)),
                flex_item("b", 0.0, 0.0, basis(50.0)),
            ],
        );
        let laid = run(&tree, 110.0, 400.0);
        baselines(&laid, 0)
    };
    let together = laid_out(0.0);
    assert!(close(together[0], together[1]), "{together:?}");
    let apart = laid_out(20.0);
    assert!(
        !close(apart[0], apart[1]),
        "the gap did not push the second item onto its own line: {apart:?}"
    );
}

/// §9.7: the gaps are **not free space**, so a `flex-grow` item does not grow
/// into them.
///
/// Two items of no basis at all in a two-hundred-point container with a
/// twenty-point gap: a hundred and eighty points to share, ninety each, and the
/// second starts at a hundred and ten. A build that gave §9.7 the whole
/// container makes them a hundred each, and the line is twenty points too long.
#[test]
fn a_growing_item_does_not_grow_into_the_gap() {
    let tree = BoxNode::element(
        gapped(FlexDirection::Row, FlexWrap::NoWrap, 20.0, 0.0),
        vec![
            flex_item("a", 1.0, 0.0, basis(0.0)),
            flex_item("b", 1.0, 0.0, basis(0.0)),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    let x = xs(&laid, 0);
    assert!(close(x[0], 0.0), "{x:?}");
    assert!(close(x[1], 110.0), "{x:?}");
}

/// §8.2: and `justify-content` measures its free space against a line that
/// includes the gaps.
///
/// Two fifty-point items, a twenty-point gap and a two-hundred-point
/// container: the line is a hundred and twenty long, eighty is free, and
/// centring puts the first item at forty. A build that left the gap out of the
/// line's length centres a hundred points and starts at fifty.
#[test]
fn justify_content_counts_the_gap_in_the_lines_length() {
    let mut style = gapped(FlexDirection::Row, FlexWrap::NoWrap, 20.0, 0.0);
    style.justify_content = JustifyContent::Center;
    let tree = BoxNode::element(
        style,
        vec![
            flex_item("a", 0.0, 0.0, basis(50.0)),
            flex_item("b", 0.0, 0.0, basis(50.0)),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    assert_eq!(xs(&laid, 0), vec![40.0, 110.0]);
}

/// §8.1: and `row-gap` separates the **lines** of a row container.
#[test]
fn a_row_gap_separates_a_row_containers_lines() {
    let tree = BoxNode::element(
        gapped(FlexDirection::Row, FlexWrap::Wrap, 0.0, 20.0),
        vec![
            flex_item("a", 0.0, 0.0, basis(120.0)),
            flex_item("b", 0.0, 0.0, basis(120.0)),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    let ys = baselines(&laid, 0);
    // Two lines of twelve points with twenty between them.
    assert!(close(ys[1] - ys[0], 32.0), "{ys:?}");
}

/// §4: a run of child text becomes an anonymous flex item, and a run that is
/// all white space does not.
#[test]
fn a_run_of_child_text_is_an_anonymous_flex_item() {
    let tree = BoxNode::element(
        flex_container(FlexDirection::Row, FlexWrap::NoWrap),
        vec![text("aa"), flex_item("bb", 0.0, 0.0, basis(50.0))],
    );
    let laid = run(&tree, 200.0, 400.0);
    let x = lefts(&laid);
    assert_eq!(x.len(), 2, "the bare text got a box of its own: {x:?}");
    assert!(x[1] > x[0], "{x:?}");
    assert_eq!(laid.text(), "aabb");

    // And the white space every producer writes between two elements does not
    // become a third item.
    let spaced = BoxNode::element(
        flex_container(FlexDirection::Row, FlexWrap::NoWrap),
        vec![
            flex_item("aa", 0.0, 0.0, basis(50.0)),
            text("\n  "),
            flex_item("bb", 0.0, 0.0, basis(50.0)),
        ],
    );
    let laid = run(&spaced, 200.0, 400.0);
    assert_eq!(lefts(&laid).len(), 2, "the white space is not an item");
}

/// §3: `float` does not apply to a flex item, and the failure it prevents is a
/// figure taken out of the line and put against the container's edge.
#[test]
fn a_float_declaration_on_a_flex_item_does_nothing() {
    let mut floated = block();
    floated.float = Float::Right;
    floated.flex_basis = basis(50.0);
    let tree = BoxNode::element(
        flex_container(FlexDirection::Row, FlexWrap::NoWrap),
        vec![
            flex_item("a", 0.0, 0.0, basis(50.0)),
            BoxNode::element(floated, vec![text("b")]),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    let x = lefts(&laid);
    assert!(
        close(x[1], 50.0),
        "the item is where §9 put it and not where §9.5 would: {x:?}"
    );
}

/// §9.4 step 11: `stretch` makes an item as tall as its line, which is a size
/// and not a position — so it is the item's painted box that says so.
#[test]
fn stretch_makes_an_item_as_tall_as_its_line() {
    let mut style = flex_container(FlexDirection::Row, FlexWrap::NoWrap);
    style.align_items = AlignItems::Stretch;
    let mut tall = block();
    tall.height = Size::Length(LengthPercentage::Px(60.0));
    let mut short = block();
    short.flex_basis = basis(50.0);
    short.background_color = Color {
        r: 9,
        g: 9,
        b: 9,
        a: 255,
    };
    let tree = BoxNode::element(
        style,
        vec![
            BoxNode::element(tall, vec![text("a")]),
            BoxNode::element(short, vec![text("b")]),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    let painted = laid.pages[0]
        .boxes
        .iter()
        .find(|b| b.background.r == 9)
        .expect("the short item is painted");
    assert!(
        close(painted.height, 60.0),
        "the short item's box is the line's height: {painted:?}"
    );
}

// ---- what the injection matrix asked for -----------------------------------

/// `css-align-3` §9.3's **fallback alignment**: with negative free space,
/// `space-between` behaves as `flex-start` and the other two as `center`.
///
/// The matrix asked for this. Every `justify-content` fixture above has room to
/// spare, and a build with no fallback pulls an overflowing line apart
/// *backwards* — `free / (count - 1)` is negative, so the second item is drawn
/// to the **left** of the first and the line reads in reverse.
#[test]
fn an_overflowing_line_falls_back_to_a_different_alignment() {
    let at = |kind| {
        let mut style = flex_container(FlexDirection::Row, FlexWrap::NoWrap);
        style.justify_content = kind;
        let laid = run(
            &BoxNode::element(
                style,
                vec![
                    flex_item("a", 0.0, 0.0, basis(150.0)),
                    flex_item("b", 0.0, 0.0, basis(150.0)),
                ],
            ),
            200.0,
            400.0,
        );
        lefts(&laid)
    };
    let between = at(JustifyContent::SpaceBetween);
    assert!(
        close(between[0], 0.0) && close(between[1], 150.0),
        "space-between falls back to flex-start: {between:?}"
    );
    let around = at(JustifyContent::SpaceAround);
    assert!(
        close(around[0], -50.0) && close(around[1], 100.0),
        "and space-around to center, which overflows both ends equally: \
         {around:?}"
    );
    let evenly = at(JustifyContent::SpaceEvenly);
    assert_eq!(around, evenly, "space-evenly falls back the same way");
}

/// `css-flexbox-1` §8.3's `baseline`: the items' **first baselines** are
/// aligned, which is not the same as their tops and not the same as their
/// centres.
///
/// The matrix asked for this too. Two items whose first lines sit at different
/// heights inside their own boxes — one has a padding above its text — are
/// aligned so that the two lines share a baseline, which moves the item with
/// *less* padding down.
#[test]
fn align_items_baseline_lines_the_text_up() {
    let mut style = flex_container(FlexDirection::Row, FlexWrap::NoWrap);
    style.align_items = AlignItems::Baseline;
    let mut padded = block();
    padded.flex_basis = basis(60.0);
    padded.padding = Sides::all(LengthPercentage::Px(0.0));
    padded.padding.top = LengthPercentage::Px(20.0);
    let tree = BoxNode::element(
        style,
        vec![
            BoxNode::element(padded, vec![text("a")]),
            flex_item("b", 0.0, 0.0, basis(60.0)),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    let y = baselines(&laid, 0);
    assert!(
        close(y[0], y[1]),
        "the two first baselines are the same line: {y:?}"
    );
    // **And where** the shared line is, which the assertion above cannot see:
    // the line's baseline is the **largest** of the items' own, so it is the
    // padded item's 29 and not the unpadded item's 9. The injection matrix
    // found this -- a build that took the smallest, or zero, aligns the two
    // items with each other perfectly and draws them both above the line box.
    assert!(
        close(y[0], 29.0),
        "the line's baseline is the deepest item's: {y:?}"
    );
    // And the control: the same document aligned to the top puts them 20 apart,
    // which is what says the assertion above is about §8.3 and not about two
    // boxes that happened to agree.
    let mut top = flex_container(FlexDirection::Row, FlexWrap::NoWrap);
    top.align_items = AlignItems::FlexStart;
    let mut padded = block();
    padded.flex_basis = basis(60.0);
    padded.padding = Sides::all(LengthPercentage::Px(0.0));
    padded.padding.top = LengthPercentage::Px(20.0);
    let laid = run(
        &BoxNode::element(
            top,
            vec![
                BoxNode::element(padded, vec![text("a")]),
                flex_item("b", 0.0, 0.0, basis(60.0)),
            ],
        ),
        200.0,
        400.0,
    );
    let y = baselines(&laid, 0);
    assert!(close(y[0] - y[1], 20.0), "{y:?}");
}

/// §8.4's initial value is `stretch` and it makes the **lines** taller, which
/// then moves every item inside them.
///
/// The matrix asked for this. Every `align-content` fixture above states a
/// value other than the initial one, so a build that mapped `stretch` onto
/// `flex-start` — which moves no line at all — passed every one of them.
#[test]
fn align_content_stretch_makes_the_lines_taller() {
    let container = |kind| {
        let mut style = flex_container(FlexDirection::Row, FlexWrap::Wrap);
        style.align_content = kind;
        style.align_items = AlignItems::FlexEnd;
        style.height = Size::Length(LengthPercentage::Px(200.0));
        let laid = run(
            &BoxNode::element(
                style,
                vec![
                    flex_item("a", 0.0, 0.0, basis(120.0)),
                    flex_item("b", 0.0, 0.0, basis(120.0)),
                ],
            ),
            200.0,
            400.0,
        );
        baselines(&laid, 0)
    };
    // Two lines of one item each, in a container of 200. Stretched, each line
    // is 100 tall and the items sit at their bottoms; unstretched, each line is
    // its item's height and both are at the top of the container.
    let stretched = container(AlignContent::Stretch);
    let packed = container(AlignContent::FlexStart);
    assert!(
        stretched[0] > packed[0] && stretched[1] > packed[1],
        "stretching the lines moved both items down: {stretched:?} against \
         {packed:?}"
    );
    assert!(
        stretched[1] - stretched[0] > packed[1] - packed[0],
        "and moved them apart: {stretched:?}"
    );
}

/// `box-sizing: border-box` measures `flex-basis` from the **border box**, and
/// every size in §9 is a content one.
///
/// The matrix asked for this. A build that skipped the conversion makes a
/// `flex-basis: 100px` item with 10 points of padding either side 120 wide
/// instead of 100, which is a row that overflows by the padding of every item
/// in it.
#[test]
fn box_sizing_border_box_shrinks_a_flex_basis_by_its_padding() {
    let at = |sizing| {
        let mut item = block();
        item.flex_basis = basis(100.0);
        item.flex_grow = 0.0;
        item.flex_shrink = 0.0;
        item.box_sizing = sizing;
        item.padding = Sides::all(LengthPercentage::Px(10.0));
        let laid = run(
            &BoxNode::element(
                flex_container(FlexDirection::Row, FlexWrap::NoWrap),
                vec![
                    BoxNode::element(item, vec![text("a")]),
                    flex_item("b", 0.0, 0.0, basis(50.0)),
                ],
            ),
            300.0,
            400.0,
        );
        lefts(&laid)
    };
    let content = at(BoxSizing::ContentBox);
    assert!(
        close(content[1], 120.0),
        "a content-box basis of 100 with 10 of padding is 120 wide: {content:?}"
    );
    let border = at(BoxSizing::BorderBox);
    assert!(
        close(border[1], 100.0),
        "and a border-box one is 100: {border:?}"
    );
}

/// §4.5: the automatic minimum main size is *"further clamped by"* the item's
/// own stated size.
///
/// The matrix asked for this. Without the clamp a `width: 40px` item holding
/// one unbreakable eighty-point word cannot be made narrower than the word, so
/// the row overflows — and the author's declaration says it should not.
#[test]
fn the_automatic_minimum_is_clamped_by_a_stated_size() {
    let item = |width: Option<f64>| {
        let mut style = block();
        style.flex_shrink = 1.0;
        style.flex_grow = 0.0;
        if let Some(width) = width {
            style.width = Size::Length(LengthPercentage::Px(width));
        }
        BoxNode::element(style, vec![text("wwwwwwww")])
    };
    let laid = run(
        &BoxNode::element(
            flex_container(FlexDirection::Row, FlexWrap::NoWrap),
            vec![item(Some(40.0)), flex_item("b", 0.0, 0.0, basis(100.0))],
        ),
        100.0,
        400.0,
    );
    let x = lefts(&laid);
    assert!(
        x[1] <= 40.0 + 1e-9,
        "the stated width is the floor and the eighty-point word is not: {x:?}"
    );
    // The control: the same item with no stated width cannot go below its own
    // longest word, which is what says the assertion above is about the clamp.
    let laid = run(
        &BoxNode::element(
            flex_container(FlexDirection::Row, FlexWrap::NoWrap),
            vec![item(None), flex_item("b", 0.0, 0.0, basis(100.0))],
        ),
        100.0,
        400.0,
    );
    let x = lefts(&laid);
    assert!(close(x[1], 80.0), "{x:?}");
}

/// §9.2 step 4: the hypothetical main size is the base size **clamped by the
/// used minimum**, and §9.3 collects the lines from those sizes.
///
/// The matrix asked for this. A build that used the raw base size puts two
/// `flex-basis: 0` items on one line however long their words are, and then
/// discovers at §9.7 that neither can be made that narrow — a line that
/// overflows where the specification wraps.
#[test]
fn the_hypothetical_size_decides_where_a_line_wraps() {
    let item = |body: &str| {
        let mut style = block();
        style.flex_basis = basis(0.0);
        style.flex_grow = 0.0;
        style.flex_shrink = 0.0;
        BoxNode::element(style, vec![text(body)])
    };
    let laid = run(
        &BoxNode::element(
            flex_container(FlexDirection::Row, FlexWrap::Wrap),
            vec![item("wwwwwwwwww"), item("wwwwwwwwww")],
        ),
        150.0,
        400.0,
    );
    let y = baselines(&laid, 0);
    assert!(
        y[1] > y[0],
        "two hundred-point words do not share a hundred-and-fifty-point line: \
         {y:?}"
    );
}

/// §4's white-space exception, asserted where it is **observable**.
///
/// The matrix asked for this: counting the runs cannot see the difference,
/// because an anonymous item holding one newline collapses to no text and
/// therefore to no run. `space-around` can: it divides the free space by the
/// number of items, so a phantom third item moves the two real ones.
#[test]
fn a_whitespace_run_is_not_an_item_and_the_spacing_says_so() {
    let container = |children| {
        let mut style = flex_container(FlexDirection::Row, FlexWrap::NoWrap);
        style.justify_content = JustifyContent::SpaceAround;
        let laid = run(&BoxNode::element(style, children), 200.0, 400.0);
        lefts(&laid)
    };
    let spaced = container(vec![
        flex_item("a", 0.0, 0.0, basis(50.0)),
        text("\n  "),
        flex_item("b", 0.0, 0.0, basis(50.0)),
    ]);
    // Two items in 200 with 100 to spare: a quarter share at each end and a
    // half share between, so 25 and 125. A third, empty, item would make the
    // shares thirds and put them at 16.67 and 133.33.
    assert!(
        close(spaced[0], 25.0) && close(spaced[1], 125.0),
        "{spaced:?}"
    );
    let bare = container(vec![
        flex_item("a", 0.0, 0.0, basis(50.0)),
        flex_item("b", 0.0, 0.0, basis(50.0)),
    ]);
    assert_eq!(spaced, bare, "the white space changed nothing at all");
}

/// §4's blockification, at the one arm of it this build can observe: an
/// `inline-flex` **item** is a flex container whose outside §4 has already made
/// block-level, so it does not raise the warning about being laid out as one.
///
/// The matrix asked for this. The `inline` and `inline-block` arms are
/// unobservable here and are recorded as such where they are written: this
/// build's [`crate::flow`] reads `display` to ask four questions and an inline
/// item answers all four the way a block one does.
#[test]
fn an_inline_flex_item_is_blockified_and_does_not_warn() {
    let mut inner = flex_container(FlexDirection::Row, FlexWrap::NoWrap);
    inner.display = Display::InlineFlex;
    inner.flex_basis = basis(100.0);
    let tree = BoxNode::element(
        flex_container(FlexDirection::Row, FlexWrap::NoWrap),
        vec![
            BoxNode::element(inner, vec![flex_item("a", 0.0, 0.0, basis(40.0))]),
            flex_item("b", 0.0, 0.0, basis(50.0)),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    assert!(
        laid.warnings.is_empty(),
        "an inline-flex item is already block-level: {:?}",
        laid.warnings
    );
    assert_eq!(laid.text(), "ab");
}

/// §9.7 step 2's freeze is **not** an optimisation, and step 4b's
/// factors-below-one clause is what makes the difference visible.
///
/// The injection matrix asked for this twice. Deleting step 2's freeze leaves
/// the answers unchanged in every ordinary arrangement, because step 4's loop
/// clamps by the same minimum and reaches the same fixed point — so the first
/// pass of the matrix reported both halves as survivors and the argument for
/// calling them equivalent mutants was already written down. It is wrong.
/// `initial_free` is computed **once**, in step 3, out of the frozen/unfrozen
/// split as it stood, and step 4b multiplies *that* number by the flex factors
/// when they sum to less than one. An item frozen in step 2 contributes its
/// hypothetical size to it and an unfrozen one contributes its base size, and
/// those differ exactly when a minimum bit.
#[test]
fn step_two_freezes_before_step_three_measures_the_free_space() {
    // Growing. A `flex: 0 0 0` item whose content is fifty wide: its base size
    // is zero, its automatic minimum is fifty, and step 2 freezes it at fifty
    // because its factor is zero. The half-factor item beside it then grows by
    // half of what is left of the *hundred and fifty*, not by half of the two
    // hundred an unfrozen first item would have left.
    let grown = flex::resolve(
        &[
            flex::Item {
                grow: 0.0,
                shrink: 0.0,
                base: 0.0,
                hypothetical: 50.0,
                min: 50.0,
                max: f64::INFINITY,
                extra: 0.0,
            },
            flex::Item {
                grow: 0.5,
                shrink: 1.0,
                base: 0.0,
                hypothetical: 0.0,
                min: 0.0,
                max: f64::INFINITY,
                extra: 0.0,
            },
        ],
        200.0,
    );
    assert!(
        close(grown[0], 50.0) && close(grown[1], 75.0),
        "half of a hundred and fifty, not half of two hundred: {grown:?}"
    );

    // Shrinking, and the other half of step 2: an item whose base size is
    // already **below** its minimum is on the wrong side of its hypothetical
    // size and takes no part in the sums.
    let shrunk = flex::resolve(
        &[
            flex::Item {
                grow: 0.0,
                shrink: 0.25,
                base: 50.0,
                hypothetical: 90.0,
                min: 90.0,
                max: f64::INFINITY,
                extra: 0.0,
            },
            flex::Item {
                grow: 0.0,
                shrink: 0.25,
                base: 100.0,
                hypothetical: 100.0,
                min: 0.0,
                max: f64::INFINITY,
                extra: 0.0,
            },
        ],
        100.0,
    );
    assert!(
        close(shrunk[0], 90.0) && close(shrunk[1], 77.5),
        "a quarter of the ninety-point deficit, not of the fifty-point one: \
         {shrunk:?}"
    );
}

/// **`P*` and `S*` together, from the vendored categories** — CommonMark
/// 0.31's punctuation, which the facade's Markdown reader asks of the
/// characters beside an emphasis delimiter. One of each of the twelve
/// categories, a letter, a digit, a mark and a space that are none of them,
/// and `Pi`/`Pf` agreeing with the line breaker's own two sets.
#[test]
fn punctuation_or_symbol_is_every_p_and_s_category() {
    use crate::unicode::{is_final_punctuation, is_initial_punctuation, is_punctuation_or_symbol};
    for (c, category) in [
        ('_', "Pc"),
        ('\u{2014}', "Pd"),
        ('(', "Ps"),
        (')', "Pe"),
        ('\u{AB}', "Pi"),
        ('\u{BB}', "Pf"),
        ('\u{066A}', "Po"),
        ('+', "Sm"),
        ('\u{A3}', "Sc"),
        ('^', "Sk"),
        ('\u{A9}', "So"),
        ('\u{20AC}', "Sc"),
    ] {
        assert!(is_punctuation_or_symbol(c), "{c:?} is {category}");
    }
    for c in ['a', '\u{0416}', '7', '\u{0301}', ' ', '\u{A0}'] {
        assert!(!is_punctuation_or_symbol(c), "{c:?} is neither");
    }
    for c in ['\u{AB}', '\u{BB}', '\u{201C}', '\u{201D}'] {
        assert!(is_initial_punctuation(c) || is_final_punctuation(c));
        assert!(is_punctuation_or_symbol(c));
    }
}

// ---- `css-overflow-3` ---------------------------------------------------------

/// The text a page **paints**: what [`page_text`] reads, less the runs laid
/// out and not painted.
fn painted_text(laid: &Layout, page: usize) -> String {
    laid.pages[page]
        .runs
        .iter()
        .filter(|run| run.painted && !run.generated)
        .map(|run| run.text.as_str())
        .collect()
}

/// A block box with `overflow` set on both axes.
fn overflowing(value: tinker_pdf_css::property::Overflow) -> ComputedStyle {
    let mut style = block();
    style.overflow_x = value;
    style.overflow_y = value;
    style
}

/// **A scroll container does not collapse its margin with its first child's**
/// (CSS 2.2 §8.3.1, *"margins of elements that establish new block formatting
/// contexts ... do not collapse with their in-flow children"*), and
/// `overflow: clip`, which §3.1 says establishes no formatting context, still
/// does.
#[test]
fn a_scroll_container_keeps_its_first_childs_margin_inside_it() {
    use tinker_pdf_css::property::Overflow;
    let tree = |value: Overflow| {
        let mut parent = overflowing(value);
        parent.margin.top = px(20.0);
        let mut child = block();
        child.margin.top = px(30.0);
        BoxNode::element(
            block(),
            vec![BoxNode::element(
                parent,
                vec![BoxNode::element(child, vec![text("a")])],
            )],
        )
    };
    // 20 of the container's margin, then 30 of the child's inside it.
    assert_eq!(
        baselines(&run(&tree(Overflow::Hidden), 200.0, 400.0), 0),
        vec![59.0]
    );
    assert_eq!(
        baselines(&run(&tree(Overflow::Auto), 200.0, 400.0), 0),
        vec![59.0]
    );
    // max(20, 30), as `margins_collapse_between_a_parent_and_its_first_child`.
    assert_eq!(
        baselines(&run(&tree(Overflow::Clip), 200.0, 400.0), 0),
        vec![39.0]
    );
    assert_eq!(
        baselines(&run(&tree(Overflow::Visible), 200.0, 400.0), 0),
        vec![39.0]
    );
}

/// **A scroll container grows to contain its floats** (§10.6.7), which is what
/// a book's `overflow: hidden` round a floated picture is for: the paragraph
/// after it starts below the picture and not beside it.
#[test]
fn a_scroll_container_grows_to_contain_its_floats() {
    use tinker_pdf_css::property::Overflow;
    let tree = |value: Overflow| {
        BoxNode::element(
            block(),
            vec![
                BoxNode::element(
                    overflowing(value),
                    vec![float_box(Float::Left, 40.0, "aaaa bbbb cccc"), text("x")],
                ),
                para("after"),
            ],
        )
    };
    let laid = run(&tree(Overflow::Hidden), 100.0, 400.0);
    // Three lines of float, thirty-six points, and the next block below them.
    assert_eq!(placed(&laid, "after"), (0.0, 36.0));
    conserved(&tree(Overflow::Hidden), &laid);
    // The control: an ordinary block is one line tall and the next one flows
    // round the float it did not contain.
    assert_eq!(
        placed(&run(&tree(Overflow::Visible), 100.0, 400.0), "after"),
        (40.0, 12.0)
    );

    // **Its own floats and nobody else's**: a right float beside a narrow
    // scroll container — not overlapping it, so not cleared — is in the
    // formatting context outside it, and the container is one line tall.
    let mut narrow = overflowing(Overflow::Hidden);
    narrow.width = Size::Length(LengthPercentage::Px(50.0));
    let beside = BoxNode::element(
        block(),
        vec![
            float_box(Float::Right, 40.0, "aaaa bbbb cccc"),
            BoxNode::element(narrow, vec![text("x")]),
            para("after"),
        ],
    );
    assert_eq!(placed(&run(&beside, 100.0, 400.0), "after"), (0.0, 12.0));
}

/// **A scroll container beside a float is cleared below it** — §9.5's *"should
/// clear the said element by placing it below any preceding floats"* — where an
/// ordinary block's lines would be shortened beside it.
#[test]
fn a_scroll_container_beside_a_float_is_cleared_below_it() {
    use tinker_pdf_css::property::Overflow;
    let tree = |value: Overflow| {
        BoxNode::element(
            block(),
            vec![
                float_box(Float::Left, 40.0, "aaaa bbbb cccc"),
                BoxNode::element(overflowing(value), vec![text("x")]),
            ],
        )
    };
    assert_eq!(
        placed(&run(&tree(Overflow::Hidden), 100.0, 400.0), "x"),
        (0.0, 36.0)
    );
    assert_eq!(
        placed(&run(&tree(Overflow::Visible), 100.0, 400.0), "x"),
        (40.0, 0.0)
    );
}

/// §9.5: neither may the border box of a table, of a block-level picture, of a flex
/// container or of a multi-column one overlap a float beside it: each is under the float,
/// where an ordinary block's lines would stand beside it.
#[test]
fn a_box_that_floats_may_not_stand_in_is_cleared_below_them() {
    let flex = BoxNode::element(styled(Display::Flex), vec![para("x")]);
    let mut columns = block();
    columns.column_count = ColumnCount::Count(2);
    let columns = BoxNode::element(columns, vec![para("x")]);
    let table = table_of(vec![row_of(vec![cell_of("x")])]);
    for (kind, body) in [("table", table), ("flex", flex), ("columns", columns)] {
        let float = float_box(Float::Left, 40.0, "aaaa bbbb cccc");
        let laid = run(&BoxNode::element(block(), vec![float, body]), 100.0, 400.0);
        assert_eq!(placed(&laid, "x"), (0.0, 36.0), "{kind}");
    }
    let mut picture = picture(WIDE);
    picture.style.width = basis(40.0);
    for (side, y) in [(Float::Left, 36.0), (Float::Right, 0.0)] {
        let float = float_box(side, 40.0, "aaaa bbbb cccc");
        let tree = BoxNode::element(block(), vec![float, picture.clone()]);
        let laid = run(&tree, 100.0, 400.0);
        assert_eq!(
            (only_replaced(&laid, 0).x, only_replaced(&laid, 0).y),
            (0.0, y)
        );
    }
}

/// A table is as wide as its columns (§17.5.2.2), wherever its margins have it stand, and
/// goes under the floats only where that is over one of them.
#[test]
fn a_table_that_is_clear_of_the_floats_stays_beside_them() {
    let beside = |body: &str, state: &dyn Fn(&mut ComputedStyle)| {
        let mut table = table_of(vec![row_of(vec![cell_of(body)])]);
        state(&mut table.style);
        let floats = [Float::Left, Float::Right].map(|side| float_box(side, 40.0, "ii jj kk"));
        let tree = BoxNode::element(block(), floats.into_iter().chain([table]).collect());
        placed(&run(&tree, 200.0, 400.0), body.split(' ').next().unwrap())
    };
    let auto = MarginValue::Auto;
    let centred = |style: &mut ComputedStyle| {
        (style.margin.left, style.margin.right) = (auto, auto);
    };
    // Each of the floats is a line of five letters high, "ii jj" being too wide.
    assert_eq!(beside("x", &|_| {}), (0.0, 36.0));
    assert_eq!(beside("x", &centred), (95.0, 0.0));
    assert_eq!(beside("0123456789ab", &centred), (40.0, 0.0));
    assert_eq!(beside("0123456789abc", &centred), (35.0, 36.0));
    // A stated width is the least that a table has.
    let stated = |width: f64| {
        move |style: &mut ComputedStyle| {
            style.margin.left = px(40.0);
            style.width = basis(width);
        }
    };
    assert_eq!(beside("x", &stated(120.0)), (40.0, 0.0));
    assert_eq!(beside("x", &stated(121.0)), (40.0, 36.0));
    assert_eq!(beside("0123456789ab", &stated(10.0)), (40.0, 0.0));
    assert_eq!(beside("0123456789abc", &stated(10.0)), (40.0, 36.0));
}

/// **A block-axis clip drops what is past the used height, and the next box
/// follows the height** — `height` and `max-height` alike, which is what makes
/// `max-height` implementable on a clipping box and lets
/// `Warning::MaxHeightAsAuto` stay silent for it.
#[test]
fn a_block_axis_clip_drops_the_content_past_the_used_height() {
    use tinker_pdf_css::property::Overflow;
    for max in [false, true] {
        let mut style = overflowing(Overflow::Hidden);
        style.width = Size::Length(LengthPercentage::Px(40.0));
        if max {
            style.max_height = MaxSize::Length(LengthPercentage::Px(24.0));
        } else {
            style.height = Size::Length(LengthPercentage::Px(24.0));
        }
        let tree = BoxNode::element(
            block(),
            vec![
                BoxNode::element(style, vec![text("aaaa bbbb cccc dddd")]).with_anchor(7),
                para("after"),
            ],
        );
        let laid = run(&tree, 100.0, 400.0);
        assert_eq!(painted_text(&laid, 0), "aaaabbbbafter", "max-height: {max}");
        // Hidden, not lost: the two lines past the clip are laid out and not
        // painted, so the book's text is all still the layout's.
        conserved(&tree, &laid);
        assert_eq!(placed(&laid, "after"), (0.0, 24.0), "max-height: {max}");
        assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);
        let clips = &laid.pages[0].clips;
        assert_eq!(clips.len(), 1, "{clips:?}");
        assert_eq!(
            (clips[0].x, clips[0].y, clips[0].width, clips[0].height),
            (0.0, 0.0, 40.0, 24.0)
        );
    }

    // **The clip is the padding box, so a bottom padding shows what reaches
    // into it**: the third line begins at the content edge, inside the six
    // points of padding, and is kept and cut there; the fourth begins below
    // the padding edge and is not. The box is still thirty points tall.
    let mut padded = overflowing(Overflow::Hidden);
    padded.width = Size::Length(LengthPercentage::Px(40.0));
    padded.height = Size::Length(LengthPercentage::Px(24.0));
    padded.padding.bottom = LengthPercentage::Px(6.0);
    let tree = BoxNode::element(
        block(),
        vec![
            BoxNode::element(padded, vec![text("aaaa bbbb cccc dddd")]).with_anchor(7),
            para("after"),
        ],
    );
    let laid = run(&tree, 100.0, 400.0);
    assert_eq!(painted_text(&laid, 0), "aaaabbbbccccafter");
    conserved(&tree, &laid);
    assert_eq!(placed(&laid, "after"), (0.0, 30.0));
    let clips = &laid.pages[0].clips;
    assert_eq!((clips[0].y, clips[0].height), (0.0, 30.0), "{clips:?}");
}

/// **A clip inside a clip hides its text in document order.** The inner box
/// keeps three of five lines and hides the last two; the outer box, one line
/// tall, then hides the two the inner box kept below it. Both hidden tails
/// end up at the outer box's padding edge and all five lines are one text
/// node, so they share one reading-order stamp and nothing but the order the
/// tails are drawn in says which reads first: the outer box's tail, which
/// was cut from earlier in the text, comes before the inner one's.
///
/// The `layout` fuzz target's conservation assertion found it (the inner
/// tail read first, `aaaa dddd eeee bbbb cccc`), in a tree of nested
/// `overflow: hidden` boxes over a paragraph of one-character lines.
#[test]
fn a_clip_inside_a_clip_hides_its_text_in_document_order() {
    use tinker_pdf_css::property::Overflow;
    let clipped = |height: f64| {
        let mut style = overflowing(Overflow::Hidden);
        style.width = Size::Length(LengthPercentage::Px(40.0));
        style.height = Size::Length(LengthPercentage::Px(height));
        style
    };
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            clipped(12.0),
            vec![BoxNode::element(
                clipped(36.0),
                vec![text("aaaa bbbb cccc dddd eeee")],
            )],
        )],
    );
    let laid = run(&tree, 100.0, 400.0);
    assert_eq!(painted_text(&laid, 0), "aaaa");
    conserved(&tree, &laid);
}

/// The index of the page a run reading `body` is on.
fn page_of(laid: &Layout, body: &str) -> usize {
    laid.pages
        .iter()
        .position(|page| page.runs.iter().any(|run| run.text == body))
        .unwrap_or_else(|| panic!("no run reads {body:?}"))
}

/// **A hidden tail inside a float is broken over pages with the float**, and
/// so is one inside an absolutely positioned box.
///
/// The box keeps three of five lines and hides the last two. The float is
/// thirty-six points tall on twenty-point pages, so it is broken after each
/// line and each continuation starts at the top of the next page. The hidden
/// tail is the same text node's last two lines under the same reading-order
/// stamp, so it reads after `cccc` only if it is drawn on `cccc`'s page or a
/// later one. Drawn as a record of its own at its column height, it was drawn
/// with `aaaa` and `bbbb`, a line a page, and read `aaaa dddd bbbb eeee cccc`
/// (at thirty points, `aaaa bbbb dddd cccc eeee`). And on that page and not
/// a later one: the float's next paragraph is a page further down, and a tail
/// folded at the end of the float would be drawn with it.
///
/// The `layout` fuzz target's conservation assertion found it, in floats
/// around `overflow: hidden` boxes of a stated height on twenty- and
/// sixty-point pages.
#[test]
fn a_hidden_tail_is_broken_over_pages_with_the_float_it_is_in() {
    use tinker_pdf_css::property::Overflow;
    let mut clipped = overflowing(Overflow::Hidden);
    clipped.height = Size::Length(LengthPercentage::Px(36.0));
    let tree = |outer: ComputedStyle| {
        BoxNode::element(
            block(),
            vec![BoxNode::element(
                outer,
                vec![
                    BoxNode::element(clipped.clone(), vec![text("aaaa bbbb cccc dddd eeee")]),
                    para("ffff"),
                ],
            )],
        )
    };
    let mut absolute = placed_at(Position::Absolute, None, None, None);
    absolute.width = Size::Length(LengthPercentage::Px(40.0));
    for outer in [floated(Float::Right, 40.0), absolute] {
        let tree = tree(outer);
        for height in [20.0, 30.0, 400.0] {
            let laid = run(&tree, 100.0, height);
            conserved(&tree, &laid);
            assert_eq!(page_of(&laid, "dddd"), page_of(&laid, "cccc"), "{height}");
            assert_eq!(page_of(&laid, "eeee"), page_of(&laid, "cccc"), "{height}");
        }
        // A line a page, and no page past the box's last line: a hidden
        // record of no height is not what makes a page.
        let laid = run(&tree, 100.0, 20.0);
        assert_eq!(laid.pages.len(), 4);
        for (at, line) in ["aaaa", "bbbb", "cccc", "ffff"].into_iter().enumerate() {
            assert_eq!(painted_text(&laid, at), line);
        }
    }
}

/// **A clip measures its height from where its content starts**, which is
/// below the top margin that collapses into it.
///
/// `overflow: clip` opens no formatting context (`css-overflow-3` §3.1), so
/// the four points of top margin collapse with the paragraph's above it and
/// are committed by the box's first line, outside its border box. Counting
/// them as content put the cut four points above the box's own top edge: a
/// box of `height: 6px` drew its first line under a clip two points tall, and
/// with `height: 0` the tail was hidden at sixteen points above a first line
/// kept at twenty, the column's `y` went back up, and a two-point page read
/// `xybbbbccccaaaa`.
///
/// The visible half is asserted at a page that holds everything: the clip is
/// the padding box at the box's border-box top, six points tall, and the kept
/// line begins inside it.
#[test]
fn a_clip_measures_its_height_from_where_its_content_starts() {
    use tinker_pdf_css::property::Overflow;
    let tree = |height: f64| {
        let mut clipped = overflowing(Overflow::Clip);
        clipped.width = Size::Length(LengthPercentage::Px(40.0));
        clipped.height = Size::Length(LengthPercentage::Px(height));
        clipped.margin.top = px(4.0);
        BoxNode::element(
            block(),
            vec![
                para("x y"),
                BoxNode::element(clipped, vec![text("aaaa bbbb cccc")]).with_anchor(7),
                para("after"),
            ],
        )
    };
    for height in [0.0, 6.0] {
        for page in [2.0, 13.0, 20.0, 400.0] {
            let tree = tree(height);
            conserved(&tree, &run(&tree, 100.0, page));
        }
    }
    let laid = run(&tree(6.0), 100.0, 400.0);
    assert_eq!(painted_text(&laid, 0), "x yaaaaafter");
    // The paragraph's line, the collapsed margin, then the box.
    assert_eq!(placed(&laid, "aaaa"), (0.0, 16.0));
    let clips = &laid.pages[0].clips;
    assert_eq!(clips.len(), 1, "{clips:?}");
    assert_eq!((clips[0].y, clips[0].height), (16.0, 6.0));
    // The next box follows the used height and not the content.
    assert_eq!(placed(&laid, "after"), (0.0, 22.0));
}

/// **Every box's `height` is measured below the margin that collapses into
/// it**, and not only a clipping one's: CSS 2.2 §10.6.3's height is the
/// content box's, and §8.3.1 puts the collapsed margin outside the border box.
/// A box of `height: 20px` after a paragraph, with a four-point top margin and
/// one twelve-point line, ends twenty points below where it begins, so the
/// paragraph after it starts at 12 + 4 + 20. Counting the margin as content
/// made the box sixteen points tall and put that paragraph at thirty-two.
#[test]
fn a_stated_height_is_measured_below_the_margin_that_collapses_into_the_box() {
    let mut sized = block();
    sized.height = Size::Length(LengthPercentage::Px(20.0));
    sized.margin.top = px(4.0);
    let tree = |style: ComputedStyle| {
        BoxNode::element(
            block(),
            vec![
                para("x y"),
                BoxNode::element(style, vec![text("aaaa")]),
                para("after"),
            ],
        )
    };
    let laid = run(&tree(sized.clone()), 100.0, 400.0);
    assert_eq!(placed(&laid, "aaaa"), (0.0, 16.0));
    assert_eq!(placed(&laid, "after"), (0.0, 36.0));
    conserved(&tree(sized.clone()), &laid);

    // The other place a box's content starts: below its own top border and
    // padding, which open its border box and keep the margin out. They are
    // not content either, so the box is seven points of them and twenty of
    // content, and the paragraph after it starts at 16 + 7 + 20.
    let mut bordered = sized;
    bordered.padding.top = LengthPercentage::Px(5.0);
    bordered.border_width.top = 2.0;
    bordered.border_style.top = BorderStyle::Solid;
    let laid = run(&tree(bordered), 100.0, 400.0);
    assert_eq!(placed(&laid, "aaaa"), (0.0, 23.0));
    assert_eq!(placed(&laid, "after"), (0.0, 43.0));
}

/// **The margin under a box's last child adds nothing to a height that the box states**
/// (CSS 2.2 §10.6.3), and is under the box as well only where §8.3.1 has it be: where the
/// box's `height` is `auto`, whatever its `min-height` is, and it has no lower edge.
#[test]
fn a_last_childs_margin_is_no_part_of_a_stated_height() {
    // The box's ground, and where the paragraph after it begins: the box holds a line of
    // twelve points with ten of margin under it.
    let laid = |set: &dyn Fn(&mut ComputedStyle)| {
        let mut style = tinted(block());
        set(&mut style);
        let mut child = para("aaaa");
        child.style.margin.bottom = px(10.0);
        let tree = BoxNode::element(
            block(),
            vec![BoxNode::element(style, vec![child]), para("z")],
        );
        let laid = run(&tree, 100.0, 400.0);
        conserved(&tree, &laid);
        (painted_grounds(&laid, 0)[0].3, placed(&laid, "z").1)
    };
    let high = |height: f64| move |style: &mut ComputedStyle| style.height = basis(height);
    let least = |height: f64| move |style: &mut ComputedStyle| style.min_height = min_px(height);
    let most = |height: f64| move |style: &mut ComputedStyle| style.max_height = max_px(height);
    let edged = |style: &mut ComputedStyle| style.padding.bottom = LengthPercentage::Px(2.0);

    assert_eq!(laid(&|_| {}), (12.0, 22.0));
    for height in [12.0, 15.0, 22.0, 50.0] {
        assert_eq!(laid(&high(height)), (height, height));
    }
    // §10.7: a least or a greatest height leaves the computed one `auto`.
    assert_eq!(laid(&least(50.0)), (50.0, 60.0));
    assert_eq!(laid(&most(50.0)), (12.0, 22.0));

    let with_an_edge = |set: &dyn Fn(&mut ComputedStyle)| {
        laid(&|style| {
            set(style);
            edged(style);
        })
    };
    assert_eq!(with_an_edge(&|_| {}), (24.0, 24.0));
    for height in [12.0, 15.0, 22.0, 50.0] {
        let whole = height + 2.0;
        assert_eq!(with_an_edge(&high(height)), (whole, whole));
    }
    assert_eq!(with_an_edge(&least(50.0)), (52.0, 52.0));
    assert_eq!(with_an_edge(&most(15.0)), (17.0, 17.0));
    assert_eq!(with_an_edge(&most(12.0)), (14.0, 14.0));

    // In a box that nothing is in, the margins that stand are those over it.
    for with_a_child in [false, true] {
        let mut style = tinted(block());
        style.margin = Sides::all(px(10.0));
        style.height = basis(40.0);
        let mut child = BoxNode::element(block(), Vec::new());
        child.style.margin.bottom = px(15.0);
        let children = Vec::from_iter(with_a_child.then_some(child));
        let tree = BoxNode::element(
            block(),
            vec![para("a"), BoxNode::element(style, children), para("z")],
        );
        let laid = run(&tree, 100.0, 400.0);
        let over = if with_a_child { 15.0 } else { 10.0 };
        let ground = painted_grounds(&laid, 0)[0];
        assert_eq!(ground, (10.0, 12.0 + over, 80.0, 40.0));
        assert_eq!(placed(&laid, "z").1, 12.0 + over + 50.0);
    }
}

/// **A cell's `height` is the least that it has** (CSS 2.2 §17.5.3: *"the height of a cell box
/// is the minimum height required by the content"*): it is as high as its text and as the
/// float in it, and a clip cuts nothing off below, whose edge is the cell's own.
#[test]
fn a_cell_is_as_high_as_what_it_holds_whatever_height_it_states() {
    for (overflow, float) in [
        (Overflow::Visible, true),
        (Overflow::Hidden, true),
        (Overflow::Hidden, false),
    ] {
        let mut style = tinted(styled(Display::TableCell));
        style.height = basis(10.0);
        style.overflow_x = overflow;
        style.overflow_y = overflow;
        let held = match float {
            true => vec![float_box(Float::Left, 10.0, "a b c"), text("t")],
            false => vec![text("aaaa bbbb cccc")],
        };
        let cell = BoxNode::element(style, held).with_anchor(3);
        let mut table = table_of(vec![row_of(vec![cell]), row_of(vec![cell_of("z")])]);
        table.style.width = basis(40.0);
        let laid = laid_on_a_page(vec![table]);
        assert_eq!(painted_grounds(&laid, 0)[0].3, 36.0, "{overflow:?}");
        assert_eq!(placed(&laid, "z").1, 36.0, "{overflow:?}");
        assert_eq!(laid.pages[0].clips, [], "{overflow:?}");
        assert!(laid.pages[0].runs.iter().all(|run| run.painted));
    }
}

/// **A hidden tail in the column is drawn on the page of the line it
/// follows**, and not on the page its height falls on — the two disagree
/// once a negative margin takes the column's `y` back up.
///
/// The outer box is a scroll container, so the inner box's `-20px` margin is
/// inside it and takes the inner box from fourteen points up to minus six.
/// The page breaks in the outer box's ten-point margin, above its four-point
/// top edge, so the next page's column begins at ten. The inner box, six
/// points tall, keeps `aaaa` at minus six, on that next page, and hides
/// `bbbb` at its padding edge, zero, which is above ten: placed by height,
/// the tail was drawn on the first page and read `bbbbaaaa`.
///
/// The `layout` fuzz target's conservation assertion found it, with a
/// `-14.25px` first-child margin inside an `overflow: hidden` box on a
/// twenty-point page.
#[test]
fn a_hidden_tail_is_drawn_on_the_page_of_the_line_it_follows() {
    use tinker_pdf_css::property::Overflow;
    let mut outer = overflowing(Overflow::Hidden);
    outer.margin.top = px(10.0);
    outer.padding.top = LengthPercentage::Px(4.0);
    let mut inner = overflowing(Overflow::Hidden);
    inner.margin.top = px(-20.0);
    inner.width = Size::Length(LengthPercentage::Px(40.0));
    inner.height = Size::Length(LengthPercentage::Px(6.0));
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            outer,
            vec![BoxNode::element(inner, vec![text("aaaa bbbb")])],
        )],
    );
    let laid = run(&tree, 100.0, 12.0);
    conserved(&tree, &laid);
    assert_eq!(page_of(&laid, "aaaa"), 1);
    assert_eq!(page_of(&laid, "bbbb"), 1);
    for page in [11.0, 14.0, 20.0, 400.0] {
        conserved(&tree, &run(&tree, 100.0, page));
    }

    // **A tail the outer cut took away follows the outer box's line.** The
    // inner box hides `dddd eeee` after `cccc`; the outer box, one line tall,
    // then takes `bbbb cccc` out of the column too, and `cccc` with them. Both
    // tails follow `aaaa` now and are drawn on its page, and not with the
    // paragraphs that came after, a line a page.
    let clipped = |height: f64| {
        let mut style = overflowing(Overflow::Hidden);
        style.width = Size::Length(LengthPercentage::Px(40.0));
        style.height = Size::Length(LengthPercentage::Px(height));
        style
    };
    let tree = BoxNode::element(
        block(),
        vec![
            BoxNode::element(
                clipped(12.0),
                vec![BoxNode::element(
                    clipped(36.0),
                    vec![text("aaaa bbbb cccc dddd eeee")],
                )],
            ),
            para("after"),
            para("again"),
        ],
    );
    let laid = run(&tree, 100.0, 12.0);
    conserved(&tree, &laid);
    for line in ["aaaa", "bbbb", "cccc", "dddd", "eeee"] {
        assert_eq!(page_of(&laid, line), 0, "{line}");
    }
    assert_eq!(page_of(&laid, "after"), 1);
}

/// **A hidden tail in a column set is drawn in the column of the line it
/// follows**, and not in the column its height falls in.
///
/// A column set lays its content out as one sub-flow and cuts that into
/// columns, and each of the sub-flow's records beside the column goes into
/// one of them, after the column's own items. A float goes where its top
/// falls. A tail went there too, and its height is the clip box's padding
/// edge, which a negative margin can put above the top of the column that
/// holds the box's kept line. Here the clip box's `-14.25px` margin takes it
/// above the paragraph before it, `height: 0` hides all but its first line,
/// and on a page of ten points or more the tail fell in an earlier column
/// than `aaaa` and was drawn before it: `mnbbbbccccaaaaop`. It now goes in
/// the column whose items hold the item it follows (`FloatRecord::follows`),
/// and a float still goes where its top falls, which the second half holds:
/// no test had put a float in a multi-column container before.
///
/// The review of 9865459 found it: `Builder::content_start` put the clip's
/// cut at the box's first line, which is where the tail then fell.
#[test]
fn a_hidden_tail_in_a_column_set_is_drawn_in_the_column_of_its_line() {
    let mut clipped = narrow_clip();
    clipped.height = Size::Length(LengthPercentage::Px(0.0));
    clipped.margin.top = px(-14.25);
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            multicol(Some(2), None, Some(10.0)),
            vec![
                para("m n"),
                BoxNode::element(clipped, vec![text("aaaa bbbb cccc")]),
                para("o p"),
            ],
        )],
    );
    let laid = run(&tree, 100.0, 400.0);
    conserved(&tree, &laid);
    // The hidden lines are in the kept line's column, and nothing is painted
    // that the clip hides.
    let (column, _) = placed(&laid, "aaaa");
    for hidden in ["bbbb", "cccc"] {
        assert_eq!(placed(&laid, hidden).0, column, "{hidden}");
    }
    assert_eq!(painted_text(&laid, 0), "m naaaao p");
    for page in [2.0, 10.0, 13.0, 20.0, 60.0] {
        let laid = run(&tree, 100.0, page);
        assert_eq!(
            conservable(&laid.text()),
            conservable(&tree.source_text()),
            "{page}"
        );
    }

    // **A float still goes in the column its top falls in.** Four lines
    // balance two and two, and the float met before `c` is at the second
    // column's top, so it is drawn there, forty-five points and a ten-point
    // gap from the left, and not over `a` in the first.
    let tree = BoxNode::element(
        block(),
        vec![BoxNode::element(
            multicol(Some(2), None, Some(10.0)),
            vec![
                para("a"),
                para("b"),
                float_box(Float::Left, 20.0, "f"),
                para("c"),
                para("d"),
            ],
        )],
    );
    let laid = run(&tree, 100.0, 400.0);
    conserved(&tree, &laid);
    assert_eq!(placed(&laid, "f"), (55.0, 0.0));
}

/// **A band cut over pages draws what a negative margin pulled above its
/// top**: a column set's column, a table row's cell and a flex line's item.
///
/// A band taller than the page is cut into slices, and each page draws the
/// items whose tops its slice holds ([`crate::fragment`]). The slices began
/// at the band's own top, band-local zero, so an item a negative margin had
/// pulled above that was in none of them. It was drawn on no page, and it was
/// missing from the text. A band drawn whole was never cut and drew it. The
/// first slice now begins where a whole band's does, at minus infinity.
///
/// The column set is the review's. The clip box's margin and its child's
/// collapse to `-9.25px`, and on a one- or two-point page each column is an
/// item or two. The collapsed margin begins one, and the clip box's six-point
/// line `aaaa` is above that margin's top, in the same column. That kept,
/// painted line was lost. The table cell holds the other case the review
/// named: an `overflow: hidden; height: 0` box under a `-14.25px` margin lost
/// all its text, kept line and hidden tail both. The flex item's paragraph is
/// pulled up out of a box that clips nothing, and its first lines were lost
/// on every page short enough to cut the line.
///
/// Every case is checked at every page height from one point to forty, and
/// conservation is the ordered comparison, so the hidden tails in the cell
/// and in the flex item are read after the lines they follow wherever the
/// band is cut.
#[test]
fn a_band_cut_over_pages_draws_what_a_negative_margin_pulled_above_it() {
    use tinker_pdf_css::property::Overflow;
    let column_set = |margin: f64, child: f64| {
        let mut clipped = narrow_clip();
        clipped.height = Size::Length(LengthPercentage::Px(6.0));
        clipped.margin.top = px(margin);
        let mut first = block();
        first.margin.top = px(child);
        BoxNode::element(
            block(),
            vec![BoxNode::element(
                multicol(Some(2), None, Some(10.0)),
                vec![
                    para("m n"),
                    BoxNode::element(
                        clipped,
                        vec![BoxNode::element(first, vec![text("aaaa bbbb cccc")])],
                    ),
                    para("o p"),
                ],
            )],
        )
    };
    for (margin, child, page) in [(-14.25, 5.0, 1.0), (-14.25, 5.0, 2.0), (4.0, -14.25, 1.0)] {
        let tree = column_set(margin, child);
        let laid = run(&tree, 100.0, page);
        let painted: String = (0..laid.pages.len())
            .map(|at| painted_text(&laid, at))
            .collect();
        assert_eq!(painted, "m naaaao p", "{margin} {child} {page}");
        conserved(&tree, &laid);
    }

    let mut hidden = overflowing(Overflow::Hidden);
    hidden.width = Size::Length(LengthPercentage::Px(40.0));
    hidden.height = Size::Length(LengthPercentage::Px(0.0));
    hidden.margin.top = px(-14.25);
    let cell = BoxNode::element(
        block(),
        vec![
            para("x y"),
            table_of(vec![row_of(vec![
                BoxNode::element(
                    styled(Display::TableCell),
                    vec![BoxNode::element(hidden, vec![text("aaaa bbbb cccc")])],
                ),
                cell_of("qq"),
            ])]),
            para("after"),
        ],
    );

    let mut sized = overflowing(Overflow::Hidden);
    sized.width = Size::Length(LengthPercentage::Px(40.0));
    sized.height = Size::Length(LengthPercentage::Px(13.0));
    let mut pulled = block();
    pulled.margin.top = px(-14.25);
    let flex = BoxNode::element(
        block(),
        vec![
            para("x y"),
            BoxNode::element(
                flex_container(FlexDirection::Row, FlexWrap::NoWrap),
                vec![
                    BoxNode::element(
                        block(),
                        vec![BoxNode::element(
                            sized,
                            vec![
                                BoxNode::element(pulled, vec![text("aaaa bbbb cccc")]),
                                para("dddd"),
                            ],
                        )],
                    ),
                    flex_item("qq", 0.0, 1.0, Size::Auto),
                ],
            ),
            para("after"),
        ],
    );

    for (name, tree) in [("cell", &cell), ("flex", &flex)] {
        for page in (1..=40).map(f64::from) {
            let laid = run(tree, 100.0, page);
            assert_eq!(
                conservable(&laid.text()),
                conservable(&tree.source_text()),
                "{name} {page}"
            );
        }
    }
}

/// **A stretched flex item keeps its place in reading order.** §9.4 step 11
/// lays a stretched item out a second time, and that second layout numbered
/// its text after every item laid out before it, so the item after it was read
/// first: `a` beside a taller `bbbb cccc dddd` read `bbbb cccc dddd a`. It
/// became reachable through a clip once 9865459 measured a clip box from where
/// its content starts, which makes the first item the shorter one (the review
/// of the clip-tail lane's second round); the re-layout now reuses the stamps
/// its first layout began at.
#[test]
fn a_stretched_flex_item_keeps_its_place_in_reading_order() {
    use tinker_pdf_css::property::Overflow;
    // The plain shape: a short item beside a tall one is the one stretched.
    let plain = BoxNode::element(
        block(),
        vec![BoxNode::element(
            flex_container(FlexDirection::Row, FlexWrap::NoWrap),
            vec![
                flex_item("a", 0.0, 1.0, Size::Auto),
                flex_item("bbbb cccc dddd", 0.0, 1.0, basis(40.0)),
            ],
        )],
    );
    // The review's shape: the clip box's height is measured below its own
    // negative margin, so the first item is shorter than `qq`'s line.
    let mut clip = overflowing(Overflow::Clip);
    clip.width = Size::Length(LengthPercentage::Px(40.0));
    clip.height = Size::Length(LengthPercentage::Px(13.0));
    clip.margin.top = px(-14.25);
    let clipped = BoxNode::element(
        block(),
        vec![
            para("x y"),
            BoxNode::element(
                flex_container(FlexDirection::Row, FlexWrap::NoWrap),
                vec![
                    BoxNode::element(
                        block(),
                        vec![BoxNode::element(
                            clip,
                            vec![
                                BoxNode::element(block(), vec![text("aaaa bbbb cccc dddd eeee")]),
                                para("ffff gggg"),
                            ],
                        )],
                    ),
                    flex_item("qq", 0.0, 1.0, Size::Auto),
                ],
            ),
            para("zzzz yyyy"),
        ],
    );
    for (name, tree) in [("plain", &plain), ("clipped", &clipped)] {
        let laid = run(tree, 100.0, 400.0);
        assert_eq!(
            conservable(&laid.text()),
            conservable(&tree.source_text()),
            "{name}"
        );
    }
}

/// **A band is drawn once when the next band is cut on the same page.** A page
/// that began partway through one table row, with the rest of that row fitting,
/// cut the next row — taller than a page — on that page too; the page was told
/// about the second row's slice only, so the first row was drawn whole again
/// and its part on the page before appeared twice (`a0a0a1a1a2a2…`). The later
/// band now waits for a page of its own when the page began inside a band.
#[test]
fn a_band_is_drawn_once_when_the_next_band_is_cut_on_the_same_page() {
    let rows = |prefix: &str| {
        row_of(vec![BoxNode::element(
            styled(Display::TableCell),
            (0..5).map(|n| para(&format!("{prefix}{n}"))).collect(),
        )])
    };
    let tree = BoxNode::element(block(), vec![table_of(vec![rows("a"), rows("b")])]);
    for page in [50.0, 55.0] {
        let laid = run(&tree, 100.0, page);
        assert_eq!(
            conservable(&laid.text()),
            conservable(&tree.source_text()),
            "page {page}"
        );
        let painted: String = (0..laid.pages.len())
            .map(|at| painted_text(&laid, at))
            .collect();
        assert_eq!(
            painted.split_whitespace().collect::<String>(),
            "a0a1a2a3a4b0b1b2b3b4",
            "page {page}: every row's text is drawn once"
        );
    }
}

/// **A clip is written only where the content reaches past the padding box**,
/// and an axis the box does not clip is unbounded.
#[test]
fn a_clip_is_written_only_where_the_content_overflows() {
    use tinker_pdf_css::property::Overflow;
    let tree = |style: ComputedStyle, body: &str| {
        // Anchored: a clip is reported against the element whose descendants it
        // cuts, and a box nobody anchored has none a caller could find.
        BoxNode::element(
            block(),
            vec![BoxNode::element(style, vec![text(body)]).with_anchor(7)],
        )
    };
    let mut narrow = overflowing(Overflow::Hidden);
    narrow.width = Size::Length(LengthPercentage::Px(40.0));
    narrow.padding.left = LengthPercentage::Px(5.0);
    narrow.border_width.left = 2.0;
    narrow.border_style.left = BorderStyle::Solid;
    // Four characters fit the forty points; eight do not, and an unbreakable
    // word under `overflow-wrap: normal` overflows rather than breaking.
    assert!(run(&tree(narrow.clone(), "aaaa"), 200.0, 400.0).pages[0]
        .clips
        .is_empty());
    let laid = run(&tree(narrow, "aaaaaaaa"), 200.0, 400.0);
    let clips = &laid.pages[0].clips;
    assert_eq!(clips.len(), 1, "{clips:?}");
    // The padding box: the border box less the two-point border on the left.
    assert_eq!((clips[0].x, clips[0].width), (2.0, 45.0));

    let mut sideways = narrow_clip();
    sideways.overflow_y = Overflow::Visible;
    let laid = run(&tree(sideways, "aaaaaaaa"), 200.0, 400.0);
    let clips = &laid.pages[0].clips;
    assert_eq!(clips.len(), 1, "{clips:?}");
    assert_eq!((clips[0].x, clips[0].width), (0.0, 40.0));
    assert_eq!(
        (clips[0].y, clips[0].height),
        (f64::NEG_INFINITY, f64::INFINITY)
    );
}

/// A forty-point box that clips both axes and establishes no formatting
/// context.
fn narrow_clip() -> ComputedStyle {
    let mut style = overflowing(tinker_pdf_css::property::Overflow::Clip);
    style.width = Size::Length(LengthPercentage::Px(40.0));
    style
}

/// **A flex item that is a scroll container has no content-based minimum**,
/// `css-flexbox-1` §4.5: *"for scroll containers the automatic minimum size is
/// zero"*, so it shrinks below its longest word and clips it.
#[test]
fn a_scroll_container_flex_item_shrinks_below_its_content() {
    use tinker_pdf_css::property::Overflow;
    let width_of = |value: Overflow| {
        let mut container = flex_container(FlexDirection::Row, FlexWrap::NoWrap);
        container.width = Size::Length(LengthPercentage::Px(50.0));
        let mut item = overflowing(value);
        item.background_color = Color {
            r: 1,
            g: 2,
            b: 3,
            a: 255,
        };
        let tree = BoxNode::element(
            block(),
            vec![BoxNode::element(
                container,
                vec![BoxNode::element(item, vec![text("aaaaaaaa")])],
            )],
        );
        run(&tree, 200.0, 400.0).pages[0].boxes[0].width
    };
    assert_eq!(width_of(Overflow::Hidden), 50.0);
    assert_eq!(width_of(Overflow::Visible), 80.0);
}

/// **§9.2.1.1 splits every inline ancestor of the block**, not only its
/// parent: `a <i>b <b>c <div>d</div> e</b> f</i> g` is the line `a b c`, the
/// block `d`, and the line `e f g`, with nothing warned about — and a block
/// inside nested inline boxes past the depth cap is refused by name rather
/// than searched for without end.
#[test]
fn a_block_inside_nested_inlines_splits_every_level() {
    let inline = |children: Vec<BoxNode>| BoxNode::element(base(), children);
    let tree = BoxNode::element(
        block(),
        vec![
            text("a "),
            inline(vec![
                text("b "),
                inline(vec![
                    text("c "),
                    BoxNode::element(block(), vec![text("d")]),
                    text(" e"),
                ]),
                text(" f"),
            ]),
            text(" g"),
        ],
    );
    let laid = run(&tree, 200.0, 400.0);
    let y = baselines(&laid, 0);
    let lines: Vec<&str> = laid.pages[0].runs.iter().map(|r| r.text.trim()).collect();
    assert_eq!(lines, ["a", "b", "c", "d", "e", "f", "g"], "{lines:?}");
    assert!(close(y[0], y[2]), "a b c on one line: {y:?}");
    assert!(y[3] > y[2] && y[4] > y[3], "then d, then the rest: {y:?}");
    assert!(close(y[4], y[6]), "e f g on one line: {y:?}");
    assert!(laid.warnings.is_empty(), "{:?}", laid.warnings);

    let mut deep = BoxNode::element(block(), vec![text("x")]);
    for _ in 0..(Limits::DEFAULT.max_depth + 2) {
        deep = inline(vec![deep]);
    }
    let refusal = layout(
        &BoxNode::element(block(), vec![deep]),
        &METRICS,
        &Options::new(200.0, 400.0),
        &Limits::DEFAULT,
    )
    .expect_err("past the depth cap");
    assert!(matches!(refusal, Refusal::TooDeep { .. }));
}

// ---- where the boxes of a page are ------------------------------------------

/// `tree` laid out with its frames told of, and each frame's whose, whether it
/// is a line's, and its left, top, width and height: of all that is a box's or
/// a line's.
#[allow(clippy::type_complexity)]
fn framed(tree: &BoxNode, options: Options) -> Vec<Vec<(Option<u32>, bool, (f64, f64, f64, f64))>> {
    let laid =
        |options| layout(tree, &METRICS, &options, &Limits::DEFAULT).expect("under the caps");
    let (plain, told) = (laid(options), laid(options.framed()));
    assert_eq!(plain.pages.len(), told.pages.len());
    for (plain, told) in plain.pages.iter().zip(&told.pages) {
        assert!(plain.frames.is_none(), "nobody asked for them");
        assert_eq!(plain.boxes, told.boxes);
        assert_eq!(plain.runs, told.runs);
        assert_eq!(plain.replaced, told.replaced);
        assert_eq!(plain.clips, told.clips);
    }
    let pages = told.pages.iter().map(|page| {
        let frames = page.frames.iter().flatten();
        let boxes = frames.filter(|frame| frame.kind != FrameKind::Drawing);
        let of = boxes.map(|frame| {
            let place = (frame.x, frame.y, frame.width, frame.height);
            (frame.anchor, frame.kind == FrameKind::Line, place)
        });
        of.collect()
    });
    pages.collect()
}

/// **A page that is asked says where every box of it is, painted or not, and
/// where every line is**: a box by its border box, moved as `position: relative`
/// moves it, and a line by how far what is on it reaches; and no box is
/// elsewhere, or painted otherwise, for being asked.
#[test]
fn a_page_says_where_its_boxes_and_its_lines_are() {
    let mut padded = block();
    padded.margin.top = px(10.0);
    padded.padding = Sides::all(LengthPercentage::Px(5.0));
    let mut moved = block();
    moved.position = Position::Relative;
    moved.inset.top = Inset::Length(LengthPercentage::Px(3.0));
    moved.inset.left = Inset::Length(LengthPercentage::Px(4.0));
    let mut tall = block();
    tall.height = Size::Length(LengthPercentage::Px(7.0));
    let tree = BoxNode::element(
        block(),
        vec![
            BoxNode::element(padded, vec![text("aaaaa bbbbb ccccc ddddd")]).with_anchor(1),
            BoxNode::element(moved, vec![text("x")]).with_anchor(2),
            BoxNode::element(tall, Vec::new()).with_anchor(3),
        ],
    )
    .with_anchor(0);
    let boxes = [
        (Some(0), false, (0.0, 10.0, 200.0, 53.0)),
        (Some(1), false, (0.0, 10.0, 200.0, 34.0)),
        (Some(2), false, (4.0, 47.0, 200.0, 12.0)),
        (Some(3), false, (0.0, 56.0, 200.0, 7.0)),
    ];
    let lines = [
        (Some(1), true, (5.0, 15.0, 170.0, 12.0)),
        (Some(1), true, (5.0, 27.0, 50.0, 12.0)),
        (Some(2), true, (4.0, 47.0, 10.0, 12.0)),
    ];
    let whole = framed(&tree, Options::new(200.0, 400.0));
    assert_eq!(whole, [[&boxes[..], &lines[..]].concat()]);

    // One that is cut has a part on each page.
    let cut = framed(&tree, Options::new(200.0, 30.0));
    let of = |page: usize, whose: u32| {
        let frames = cut[page].iter();
        let of = frames.filter(|(anchor, line, _)| *anchor == Some(whose) && !line);
        of.map(|(_, _, place)| (place.1, place.3))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        (of(0, 1), of(1, 1)),
        (vec![(10.0, 17.0)], vec![(0.0, 17.0)])
    );
}

/// What is beside the column, in a band or on a line as one box is told of as
/// what is in the column is, and what a clip hides whole is told of nowhere.
#[test]
fn what_is_out_of_the_column_is_told_of_as_well() {
    let anchored = |style: ComputedStyle, body: &str, anchor: u32| {
        BoxNode::element(style, vec![text(body)]).with_anchor(anchor)
    };
    let mut float = block();
    float.float = Float::Left;
    float.width = Size::Length(LengthPercentage::Px(50.0));
    let mut atomic = base();
    atomic.display = Display::InlineBlock;
    let item = block();
    let mut hidden = overflowing(tinker_pdf_css::property::Overflow::Hidden);
    hidden.height = Size::Length(LengthPercentage::Px(12.0));
    let lines = BoxNode::element(
        hidden,
        vec![
            para("one").with_anchor(7),
            para("two and more").with_anchor(8),
        ],
    );
    let tree = BoxNode::element(
        block(),
        vec![
            anchored(float, "f", 1),
            BoxNode::element(block(), vec![text("c"), anchored(atomic, "yy", 3)]).with_anchor(2),
            BoxNode::element(
                flex_container(FlexDirection::Row, FlexWrap::NoWrap),
                vec![anchored(item.clone(), "g", 5), anchored(item, "h", 6)],
            )
            .with_anchor(4),
            lines,
            table_of(vec![row_of(vec![cell_of("k").with_anchor(9)])]),
        ],
    );
    let pages = framed(&tree, Options::new(200.0, 400.0));
    let of = |whose: u32| {
        let frames = pages[0].iter();
        let of = frames.filter(|(anchor, ..)| *anchor == Some(whose));
        of.map(|(_, line, place)| (*line, *place))
            .collect::<Vec<_>>()
    };
    let both = |place| vec![(false, place), (true, place)];
    let float = [
        (false, (0.0, 0.0, 50.0, 12.0)),
        (true, (0.0, 0.0, 10.0, 12.0)),
    ];
    assert_eq!(of(1), float);
    // Beside the float: a character, and a box of two.
    let line = [
        (false, (0.0, 0.0, 200.0, 12.0)),
        (true, (50.0, 0.0, 30.0, 12.0)),
    ];
    assert_eq!(of(2), line);
    assert_eq!(of(3), both((60.0, 0.0, 20.0, 12.0)));
    assert_eq!(of(5), both((0.0, 12.0, 10.0, 12.0)));
    assert_eq!(of(6), both((10.0, 12.0, 10.0, 12.0)));
    let first = [
        (false, (0.0, 24.0, 200.0, 12.0)),
        (true, (0.0, 24.0, 30.0, 12.0)),
    ];
    assert_eq!(of(7), first);
    assert!(of(8).is_empty());
    assert_eq!(of(9), both((0.0, 36.0, 10.0, 12.0)));
}

/// **Every part of one box has one stamp, and a box in it a later one**: over the
/// columns it is cut into, and where a caller has one anchor for both. A row and a
/// group of rows are boxes, painted or not, and a rule between two columns and a
/// column's background are none.
#[test]
fn a_box_is_told_from_what_is_in_it_and_what_is_drawn_for_it() {
    let mut inner = block();
    inner.margin.top = px(3.0);
    let mut columns = multicol(Some(2), None, Some(20.0));
    columns.column_rule_width = 1.0;
    columns.column_rule_style = BorderStyle::Solid;
    columns.column_rule_color.a = 255;
    let lines = |count: usize| vec![text(&vec!["aaaa"; count].join(" "))];
    let mut narrow = block();
    narrow.width = Size::Length(LengthPercentage::Px(40.0));
    let tree = BoxNode::element(
        columns,
        vec![BoxNode::element(
            narrow,
            [
                lines(2),
                vec![BoxNode::element(inner, lines(2)).with_anchor(1)],
                lines(2),
            ]
            .concat(),
        )
        .with_anchor(1)],
    )
    .with_anchor(0);
    let options = Options::new(200.0, 400.0).framed();
    let laid = layout(&tree, &METRICS, &options, &Limits::DEFAULT).expect("under the caps");
    let frames = laid.pages[0]
        .frames
        .as_deref()
        .expect("they were asked for");
    let of = |whose: u32| {
        let own = frames.iter().filter(|frame| frame.anchor == Some(whose));
        let orders = own.filter_map(|frame| match frame.kind {
            FrameKind::Box { order } => Some(order),
            FrameKind::Line | FrameKind::Drawing => None,
        });
        orders.collect::<Vec<_>>()
    };
    let (outer, both) = (of(0), of(1));
    assert_eq!(outer.len(), 1);
    let own = both
        .iter()
        .filter(|order| Some(*order) == both.iter().min());
    assert_eq!(own.count(), 2, "a part in each column: {both:?}");
    assert!(both.len() > 2, "and the box in it: {both:?}");
    assert!(both.iter().all(|order| *order > outer[0]));
    let drawn = |frame: &&FrameFragment| frame.kind == FrameKind::Drawing;
    assert_eq!(frames.iter().filter(drawn).count(), 1, "the rule");
}
