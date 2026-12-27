//! What of a line's two ends is past the edges of its column
//! ([`Options::optical_margins`]).
//!
//! A character is ten points wide each in a font of ten points and a line is twelve high, so
//! a sixteenth of one is 0.625. The box that the text is in begins at zero.

use super::*;

/// Laid out in a page `width` wide with so much margin, by a provider that knows which way a
/// Hebrew letter goes and which a Latin one.
fn optical(tree: &BoxNode, width: f64, margin: f64) -> Layout {
    let mut options = Options::new(width, 4_000.0);
    options.optical_margins = Some(margin);
    let metrics = FirstStrongCounted {
        looked: std::cell::Cell::new(0),
    };
    let laid = layout(tree, &metrics, &options, &Limits::DEFAULT).expect("it is laid out");
    conserved(tree, &laid);
    laid
}

/// Each line of the first page, which is one run: what it says and where it begins and ends.
fn lines_of(laid: &Layout) -> Vec<(String, f64, f64)> {
    let runs = laid.pages[0].runs.iter();
    runs.map(|run| (run.text.clone(), run.x, run.x + run.width))
        .collect()
}

/// Where the first line begins and ends of a paragraph of a style, on a page `width` wide.
fn first_of(style: ComputedStyle, body: &str, width: f64) -> (f64, f64) {
    let tree = BoxNode::element(style, vec![text(body)]);
    let (_, from, to) = lines_of(&optical(&tree, width, 40.0))[0];
    (from, to)
}

fn aligned(align: TextAlign) -> ComputedStyle {
    let mut style = block();
    style.text_align = align;
    style
}

fn is_near(one: (f64, f64), other: (f64, f64)) -> bool {
    close(one.0, other.0) && close(one.1, other.1)
}

/// The sixteenths that `docs/design/epub-layout.md` gives a character at the beginning of a
/// line and at its end.
const TABLE: [(&str, u32, u32); 15] = [
    (".,\u{60c}\u{6d4}", 0, 12),
    ("'\"\u{2018}\u{2019}\u{201c}\u{201d}\u{5f3}\u{5f4}", 8, 8),
    ("\u{201a}\u{201e}", 8, 0),
    ("-\u{2010}\u{5be}", 8, 8),
    (":;\u{b7}\u{61b}", 0, 8),
    ("\u{2013}\u{2026}\u{ab}\u{bb}\u{2039}\u{203a}", 4, 4),
    ("\u{2014}\u{2015}", 2, 2),
    ("([{\u{a1}\u{bf}", 2, 0),
    (")]}!?\u{61f}", 0, 2),
    (
        "\u{3001}\u{3002}\u{ff0c}\u{ff0e}\u{300d}\u{300f}\u{3011}\u{ff09}",
        0,
        8,
    ),
    (
        "\u{300c}\u{300e}\u{3010}\u{3008}\u{300a}\u{ff08}\u{ff3b}",
        8,
        0,
    ),
    ("ATVWYvwy\u{391}\u{3a4}\u{410}\u{422}\u{423}", 1, 1),
    ("J", 1, 0),
    ("FLPr\u{393}\u{413}\u{433}", 0, 1),
    ("BCHMNOabcdhmno08*/\u{4e00}", 0, 0),
];

/// **Each character is past the edge by what the table has of it**, at the beginning of a
/// line that is flush there and at the end of one that is flush there, and a centred line has
/// the middle of what is not past an edge in the middle of its measure.
#[test]
fn a_character_is_past_the_edge_by_its_share() {
    for (characters, before, after) in TABLE {
        for ch in characters.chars() {
            // Five characters on a line of a hundred points, which the next word has no
            // room on.
            let first = format!("{ch}b bb bbbbbbbb");
            let by = 10.0 * f64::from(before) / 16.0;
            for (align, expected) in [
                (TextAlign::Justify, (-by, 100.0)),
                (TextAlign::Left, (-by, 50.0 - by)),
                (TextAlign::Right, (50.0, 100.0)),
                (TextAlign::Center, (25.0 - by / 2.0, 75.0 - by / 2.0)),
            ] {
                let line = first_of(aligned(align), &first, 100.0);
                assert!(is_near(line, expected), "{first:?} {align:?}: {line:?}");
            }
            // No line ends in a bracket that opens.
            if after == 0 && before > 1 {
                continue;
            }
            let last = format!("bb b{ch} bbbbbbbb");
            let by = 10.0 * f64::from(after) / 16.0;
            for (align, expected) in [
                (TextAlign::Justify, (0.0, 100.0 + by)),
                (TextAlign::Left, (0.0, 50.0)),
                (TextAlign::Right, (50.0 + by, 100.0 + by)),
                (TextAlign::Center, (25.0 + by / 2.0, 75.0 + by / 2.0)),
            ] {
                let line = first_of(aligned(align), &last, 100.0);
                assert!(is_near(line, expected), "{last:?} {align:?}: {line:?}");
            }
        }
    }
}

/// A line that reads from the right begins there: a quotation mark is past that edge, and a
/// full stop past the left one.
#[test]
fn a_line_from_the_right_begins_at_that_edge() {
    let mut style = aligned(TextAlign::Justify);
    style.direction = Direction::Rtl;
    let body = "\u{201d}\u{5d0}\u{5d1} \u{5d2}\u{5d3}. \u{5d0}\u{5d1}\u{5d2}\u{5d3}\u{5d4}";
    let line = first_of(style, body, 90.0);
    assert!(is_near(line, (-7.5, 95.0)), "{line:?}");
}

/// What is past an edge takes no room on the line, so a word is on it whose full stop has no
/// other; and a break that puts a hyphen there has half of that past the edge.
#[test]
fn a_word_has_room_where_its_mark_is_past_the_edge() {
    let lines = |body: &str, width: f64| {
        let tree = para(body);
        let lines = lines_of(&optical(&tree, width, 40.0));
        lines.into_iter().map(|(text, ..)| text).collect::<Vec<_>>()
    };
    assert_eq!(lines("aaaa bbb. c", 82.5), ["aaaa bbb.", "c"]);
    assert_eq!(lines("aaaa bbb. c", 82.4), ["aaaa", "bbb. c"]);
    assert_eq!(lines("\"aaaa bbb.\" c", 100.0), ["\"aaaa bbb.\"", "c"]);
    assert_eq!(lines("\"aaaa bbb.\" c", 99.9), ["\"aaaa", "bbb.\" c"]);
    assert_eq!(lines("aaaa bb\u{ad}cccc", 75.0), ["aaaa bb\u{ad}", "cccc"]);
    assert_eq!(lines("aaaa bb\u{ad}cccc", 74.9), ["aaaa", "bb\u{ad}cccc"]);
    // One character is past one edge alone.
    let alone = first_of(block(), "\u{201c}", 100.0);
    assert!(is_near(alone, (-5.0, 5.0)), "{alone:?}");
}

/// **There is nothing past an edge that something is at**: a float, a border, a background, a
/// clip, the edge of a cell or of the page; and only as much as is blank before that. Nor is
/// the beginning of an indented line an edge, and a line that has text of the other direction
/// has no end that is known.
#[test]
fn nothing_is_past_an_edge_that_something_is_at() {
    let body = "\"aa bb. ccccccccc";
    let set = |children: Vec<BoxNode>, margin: f64| {
        let tree = BoxNode::element(block(), children);
        let lines = lines_of(&optical(&tree, 100.0, margin));
        let line = lines.into_iter().find(|line| line.0.contains("aa bb"));
        let (_, from, to) = line.expect("the line is there");
        (from, to)
    };
    let own = |change: &dyn Fn(&mut ComputedStyle)| {
        let mut style = aligned(TextAlign::Justify);
        change(&mut style);
        BoxNode::element(style, vec![text(body)])
    };
    let held = |change: &dyn Fn(&mut ComputedStyle)| {
        let mut style = block();
        change(&mut style);
        BoxNode::element(style, vec![own(&|_| {})])
    };
    let whole = (-5.0, 107.5);
    let bordered = |style: &mut ComputedStyle, padding: f64| {
        let side = |width| (width, BorderStyle::Solid);
        (
            (style.border_width.left, style.border_style.left),
            (style.border_width.right, style.border_style.right),
        ) = (side(4.0), side(4.0));
        style.padding = Sides::all(LengthPercentage::Px(padding));
    };
    type Change = Box<dyn Fn(&mut ComputedStyle)>;
    let cases: Vec<(&str, Change, (f64, f64))> = vec![
        ("nothing", Box::new(|_| {}), whole),
        (
            "margins",
            Box::new(|style| (style.margin.left, style.margin.right) = (px(10.0), px(20.0))),
            (10.0 - 5.0, 80.0 + 7.5),
        ),
        (
            "a border",
            Box::new(move |style| bordered(style, 0.0)),
            (4.0, 96.0),
        ),
        (
            "a border with a little room",
            Box::new(move |style| bordered(style, 6.0)),
            (10.0 - 5.0, 90.0 + 6.0),
        ),
        (
            "a background",
            Box::new(|style| {
                style.background_color = Color {
                    r: 0,
                    g: 0,
                    b: 0,
                    a: 9,
                };
                style.padding = Sides::all(LengthPercentage::Px(1.0));
            }),
            (0.0, 100.0),
        ),
        (
            "a clip",
            Box::new(|style| {
                (style.overflow_x, style.overflow_y) = (Overflow::Hidden, Overflow::Hidden)
            }),
            (0.0, 100.0),
        ),
    ];
    for (what, change, expected) in &cases {
        for (how, tree) in [("own", own(change)), ("around it", held(change))] {
            let line = set(vec![tree], 40.0);
            assert!(is_near(line, *expected), "{what}, {how}: {line:?}");
        }
    }
    assert!(is_near(set(vec![own(&|_| {})], 3.0), (-3.0, 103.0)));

    let indented = own(&|style| style.text_indent = LengthPercentage::Px(5.0));
    let line = set(vec![indented], 40.0);
    assert!(is_near(line, (5.0, 107.5)), "{line:?}");
    for (side, expected) in [(Float::Left, (20.0, 107.5)), (Float::Right, (-5.0, 80.0))] {
        let line = set(vec![float_box(side, 20.0, "f"), own(&|_| {})], 40.0);
        assert!(is_near(line, expected), "{side:?}: {line:?}");
    }
    let mut style = styled(Display::TableCell);
    style.padding = Sides::all(LengthPercentage::Px(2.0));
    style.width = basis(100.0);
    style.box_sizing = tinker_pdf_css::property::BoxSizing::BorderBox;
    let cell = BoxNode::element(style, vec![own(&|_| {})]);
    let line = set(vec![table_of(vec![row_of(vec![cell])])], 40.0);
    assert!(is_near(line, (0.0, 100.0)), "a cell: {line:?}");

    let mixed = "\"aa \u{5d0}. ccccccccc";
    let line = first_of(aligned(TextAlign::Justify), mixed, 100.0);
    assert!(is_near(line, (0.0, 100.0)), "{line:?}");
}

/// The text of a column goes as far as half of the gap beside it, or to the rule in that.
#[test]
fn a_column_has_half_of_the_gap_beside_it() {
    let set = |gap: f64, rule: f64| {
        let mut style = multicol(Some(2), None, Some(gap));
        style.column_rule_width = rule;
        style.column_rule_style = BorderStyle::Solid;
        style.text_align = TextAlign::Justify;
        let mut own = block();
        own.text_align = TextAlign::Justify;
        let inside = BoxNode::element(own, vec![text("\"aa bb. ccccccccc")]);
        let tree = BoxNode::element(style, vec![inside]);
        let lines = lines_of(&optical(&tree, 200.0 + gap, 40.0));
        (lines[0].1, lines[0].2)
    };
    let line = set(20.0, 0.0);
    assert!(is_near(line, (-5.0, 107.5)), "{line:?}");
    let line = set(8.0, 0.0);
    assert!(is_near(line, (-4.0, 104.0)), "{line:?}");
    let line = set(8.0, 2.0);
    assert!(is_near(line, (-3.0, 103.0)), "{line:?}");
}

/// A box that is as wide as what it holds is as wide as it is without this.
#[test]
fn how_wide_a_text_is_has_nothing_past_an_edge() {
    let mut float = float_box(Float::Left, 40.0, "\"aa.\"");
    float.style.width = Size::Auto;
    let tree = BoxNode::element(block(), vec![float, text("\"b.\"")]);
    let lines = lines_of(&optical(&tree, 200.0, 40.0));
    let places: Vec<(f64, f64)> = lines.iter().map(|(_, from, to)| (*from, *to)).collect();
    assert_eq!(places, [(0.0, 50.0), (50.0, 90.0)]);
}
