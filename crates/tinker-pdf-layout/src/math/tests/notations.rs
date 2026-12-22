//! Fractions, radicals, scripts and limits over the round face, each position
//! worked out from its constants by the rule of the section a test names.

use tinker_pdf_css::property::{MathShift, MathStyle, Visibility};

use super::*;
use crate::MathRun;

/// A digit, at eighteen pixels eighteen wide and 12.6 tall.
pub(super) fn digit(text: &str) -> MathNode {
    token("mn", &[], text)
}

/// A token at half the size, as wide and as tall as that makes it.
pub(super) fn small(text: &str) -> MathNode {
    let mut style = style();
    style.font_size = 9.0;
    MathNode::new(read("mn", &[], text), style, Vec::new())
}

/// An operator with no spaces round it, as small as it is in a line of text.
pub(super) fn operator(text: &str) -> MathNode {
    let mut node = token("mo", &[("lspace", "0px"), ("rspace", "0px")], text);
    node.style.math_style = MathStyle::Compact;
    node
}

/// `name` over `children` in a displayed formula, or in one that is not.
pub(super) fn set(
    display: bool,
    name: &str,
    attributes: &[(&str, &str)],
    kids: Vec<MathNode>,
) -> MathNode {
    let mut style = style();
    if display {
        style.math_style = MathStyle::Normal;
    } else {
        style.math_style = MathStyle::Compact;
    }
    styled(style, name, attributes, kids)
}

/// The formula's rules, as left edge, top, width and height.
pub(super) fn rules(layout: &Layout) -> Vec<(f64, f64, f64, f64)> {
    layout.pages[0]
        .runs
        .iter()
        .filter_map(|run| match &run.math {
            Some(MathRun::Rule { height }) => {
                assert_eq!(run.text, "", "a rule has no text");
                Some((run.x, run.y - height, run.width, *height))
            }
            _ => None,
        })
        .collect()
}

/// The runs that are not rules.
pub(super) fn characters(layout: &Layout) -> Vec<(&str, f64, f64)> {
    layout.pages[0]
        .runs
        .iter()
        .filter(|run| run.math == Some(MathRun::Text))
        .map(|run| (run.text.as_str(), run.x, run.y))
        .collect()
}

/// `node` alone, its characters at `text` and its rules at `bars`, its box
/// `width` wide, reaching `ascent` over its baseline and `descent` under it,
/// and every place given from its left edge and its baseline, upwards.
#[track_caller]
fn assert_set(
    node: MathNode,
    (width, ascent, descent): (f64, f64, f64),
    text: &[(&str, f64, f64)],
    bars: &[(f64, f64, f64, f64)],
) {
    let tree = inline(vec![painted(node)]);
    let shown = laid(&tree);
    assert_eq!(
        shown.text(),
        tree.source_text(),
        "each character is drawn once"
    );
    // The box's top is the formula's, which stands alone on its line: its
    // baseline is as far down as it reaches up.
    assert_boxes(&shown, &[(0.0, 0.0, width, ascent + descent)]);
    let found = characters(&shown);
    let same = found.len() == text.len()
        && found
            .iter()
            .zip(text)
            .all(|(a, b)| a.0 == b.0 && near(a.1, b.1) && near(ascent - a.2, b.2));
    assert!(same, "found {found:?} under {ascent}\nexpected {text:?}");
    let found = rules(&shown);
    let same = found.len() == bars.len()
        && found.iter().zip(bars).all(|(a, b)| {
            near(a.0, b.0) && near(ascent - a.1, b.1) && near(a.2, b.2) && near(a.3, b.3)
        });
    assert!(same, "found {found:?} under {ascent}\nexpected {bars:?}");
}

/// The element with a background, whose box is then on the page.
pub(super) fn painted(mut node: MathNode) -> MathNode {
    node.style.background_color = WHITE;
    node
}

/// 3.3.2.1: the bar on the axis, four up, and each part as far from the
/// baseline as its shift or as clears the bar by its gap.
#[test]
fn a_fraction_is_placed_about_its_bar() {
    let over = |numerator: MathNode, denominator: MathNode| vec![numerator, denominator];
    // Up eight, which is past the axis, half the bar, the gap of one and no
    // descent; down half the bar, a gap of one and a half and the digits, less
    // the axis.
    assert_set(
        set(false, "mfrac", &[], over(digit("1"), digit("23"))),
        (36.0, 8.0 + 12.6, 0.5 + 1.5 + 12.6 - 4.0),
        &[("1", 9.0, 8.0), ("23", 0.0, -10.6)],
        &[(0.0, 4.5, 36.0, 1.0)],
    );
    // Displayed, the shift is twelve and the gaps three and three and a half.
    assert_set(
        set(true, "mfrac", &[], over(digit("12"), digit("3"))),
        (36.0, 12.0 + 12.6, 0.5 + 3.5 + 12.6 - 4.0),
        &[("12", 0.0, 12.0), ("3", 9.0, -12.6)],
        &[(0.0, 4.5, 36.0, 1.0)],
    );
    // A numerator that reaches down is lifted clear, and small parts are no
    // nearer than the shifts.
    let deep = token("mtext", &[], "g");
    assert_set(
        set(false, "mfrac", &[], over(deep, small("3"))),
        (18.0, 4.0 + 0.5 + 1.0 + 3.6 + 9.0, 7.0),
        &[("g", 0.0, 9.1), ("3", 4.5, -7.0)],
        &[(0.0, 4.5, 18.0, 1.0)],
    );
    // Of a stated thickness: a share of the face's own, or a length.
    assert_set(
        set(
            false,
            "mfrac",
            &[("linethickness", "200%")],
            over(digit("1"), digit("2")),
        ),
        (18.0, 8.0 + 12.6, 1.0 + 1.5 + 12.6 - 4.0),
        &[("1", 0.0, 8.0), ("2", 0.0, -11.1)],
        &[(0.0, 5.0, 18.0, 2.0)],
    );
    assert_set(
        set(
            false,
            "mfrac",
            &[("linethickness", "6px")],
            over(small("1"), small("2")),
        ),
        (9.0, 8.0 + 6.3, 7.0),
        &[("1", 0.0, 8.0), ("2", 0.0, -7.0)],
        &[(0.0, 7.0, 9.0, 6.0)],
    );
}

/// 3.3.2.2: a fraction of no thickness is a stack, whose two shifts take half
/// each of what the gap between its parts is short of.
#[test]
fn a_fraction_with_no_bar_is_a_stack() {
    for none in ["0", "0px", "0%", "-2px"] {
        let stack = |display: bool| {
            let kids = vec![digit("1"), digit("2")];
            set(display, "mfrac", &[("linethickness", none)], kids)
        };
        // Up eight and down six leaves 1.4 between them where five is asked.
        let half = (5.0 - (8.0 + 6.0 - 12.6)) / 2.0;
        assert_set(
            stack(false),
            (18.0, 8.0 + half + 12.6, 6.0 + half),
            &[("1", 0.0, 8.0 + half), ("2", 0.0, -(6.0 + half))],
            &[],
        );
        let half = (9.0 - (11.0 + 9.0 - 12.6)) / 2.0;
        assert_set(
            stack(true),
            (18.0, 11.0 + half + 12.6, 9.0 + half),
            &[("1", 0.0, 11.0 + half), ("2", 0.0, -(9.0 + half))],
            &[],
        );
    }
    // Two small parts are further apart than they need be.
    assert_set(
        set(
            false,
            "mfrac",
            &[("linethickness", "0")],
            vec![small("1"), small("2")],
        ),
        (9.0, 8.0 + 6.3, 6.0),
        &[("1", 0.0, 8.0), ("2", 0.0, -6.0)],
        &[],
    );
}

/// 3.3.3.2: the bar a gap over the ink of what the sign covers, the sign hung
/// from the bar, and a little left above.
#[test]
fn a_radical_covers_its_base() {
    // The sign is 16.2 over its baseline and 5.4 under.
    let tall = 16.2 + 5.4;
    for (display, gap) in [(false, 1.0), (true, 2.0)] {
        let ascent = 12.6 + gap + 1.0 + 1.25;
        let root = set(display, "msqrt", &[], vec![digit("2"), digit("3")]);
        assert_set(
            root,
            (18.0 + 36.0, ascent, tall + 1.25 - ascent),
            &[
                ("\u{221A}", 0.0, ascent - 1.25 - 16.2),
                ("2", 18.0, 0.0),
                ("3", 36.0, 0.0),
            ],
            &[(18.0, ascent - 1.25, 36.0, 1.0)],
        );
    }
    // Right to left the sign is at the right, over what it covers no less.
    let mut style = style();
    style.direction = Direction::Rtl;
    style.math_style = MathStyle::Compact;
    let ascent = 12.6 + 1.0 + 1.0 + 1.25;
    assert_set(
        styled(style, "msqrt", &[], vec![digit("2"), digit("3")]),
        (54.0, ascent, tall + 1.25 - ascent),
        &[
            ("\u{221A}", 36.0, ascent - 1.25 - 16.2),
            ("2", 18.0, 0.0),
            ("3", 0.0, 0.0),
        ],
        &[(0.0, ascent - 1.25, 36.0, 1.0)],
    );
}

/// 3.3.3.3: a radical's index between its two kerns, six tenths of the radical
/// up from its foot, over the crook of the sign.
#[test]
fn an_index_stands_in_the_crook_of_its_radical() {
    let ascent = 12.6 + 1.0 + 1.0 + 1.25;
    let descent = 16.2 + 5.4 + 1.25 - ascent;
    let raised = 0.6 * (ascent + descent) - descent;
    let set_with = |index: MathNode, direction: Direction| {
        let mut style = style();
        style.math_style = MathStyle::Compact;
        style.direction = direction;
        styled(style, "mroot", &[], vec![digit("2"), index])
    };
    // Five before it, its nine, and back by eight.
    assert_set(
        set_with(small("3"), Direction::Ltr),
        (6.0 + 36.0, ascent, descent),
        &[
            ("\u{221A}", 6.0, ascent - 1.25 - 16.2),
            ("2", 24.0, 0.0),
            ("3", 5.0, raised),
        ],
        &[(24.0, ascent - 1.25, 18.0, 1.0)],
    );
    assert_set(
        set_with(small("3"), Direction::Rtl),
        (6.0 + 36.0, ascent, descent),
        &[
            ("\u{221A}", 18.0, ascent - 1.25 - 16.2),
            ("2", 0.0, 0.0),
            ("3", 42.0 - 5.0 - 9.0, raised),
        ],
        &[(0.0, ascent - 1.25, 18.0, 1.0)],
    );
    // An index narrower than the kern after it is taken back by its own width,
    // and one that reaches past the radical makes it taller.
    let mut thin = small("3");
    thin.style.font_size = 6.0;
    assert_set(
        set_with(thin, Direction::Ltr),
        (5.0 + 36.0, ascent, descent),
        &[
            ("\u{221A}", 5.0, ascent - 1.25 - 16.2),
            ("2", 23.0, 0.0),
            ("3", 5.0, raised),
        ],
        &[(23.0, ascent - 1.25, 18.0, 1.0)],
    );
    let mut large = small("3");
    large.style.font_size = 20.0;
    assert_set(
        set_with(large, Direction::Ltr),
        (5.0 + 20.0 - 8.0 + 36.0, raised + 14.0, descent),
        &[
            ("\u{221A}", 17.0, ascent - 1.25 - 16.2),
            ("2", 35.0, 0.0),
            ("3", 5.0, raised),
        ],
        &[(35.0, ascent - 1.25, 18.0, 1.0)],
    );
}

/// 3.4.1.2 and 3.4.1.3: one script beside its base, no nearer the baseline
/// than its shift, its own ink or the base's asks.
#[test]
fn a_script_is_shifted_by_the_most_it_is_asked_for() {
    let sub = |base: MathNode, script: MathNode| set(false, "msub", &[], vec![base, script]);
    assert_set(
        sub(digit("2"), small("1")),
        (18.0 + 9.0 + 1.0, 12.6, 3.0),
        &[("2", 0.0, 0.0), ("1", 18.0, -3.0)],
        &[],
    );
    // Eight is as high as its ink may reach.
    assert_set(
        sub(digit("2"), digit("1")),
        (18.0 + 18.0 + 1.0, 12.6, 4.6),
        &[("2", 0.0, 0.0), ("1", 18.0, -4.6)],
        &[],
    );
    // Two below the foot of its base.
    assert_set(
        sub(token("mtext", &[], "g"), small("1")),
        (28.0, 9.0, 5.6),
        &[("g", 0.0, 0.0), ("1", 18.0, -5.6)],
        &[],
    );

    let sup = |shift: MathShift, base: MathNode, script: MathNode| {
        let mut style = style();
        style.math_shift = shift;
        styled(style, "msup", &[], vec![base, script])
    };
    assert_set(
        sup(MathShift::Normal, digit("2"), small("1")),
        (28.0, 7.0 + 6.3, 0.0),
        &[("2", 0.0, 0.0), ("1", 18.0, 7.0)],
        &[],
    );
    // Cramped it is five, and so no more than six under the top of its base.
    assert_set(
        sup(MathShift::Compact, digit("2"), small("1")),
        (28.0, 6.6 + 6.3, 0.0),
        &[("2", 0.0, 0.0), ("1", 18.0, 6.6)],
        &[],
    );
    assert_set(
        sup(MathShift::Compact, token("mtext", &[], "x"), small("1")),
        (28.0, 5.0 + 6.3, 0.0),
        &[("x", 0.0, 0.0), ("1", 18.0, 5.0)],
        &[],
    );
    // The foot of a script stays two over the baseline.
    let mut deep = small("g");
    deep.style.font_size = 36.0;
    assert_set(
        sup(MathShift::Compact, digit("2"), deep),
        (18.0 + 36.0 + 1.0, 9.2 + 18.0, 0.0),
        &[("2", 0.0, 0.0), ("g", 18.0, 9.2)],
        &[],
    );
}

/// 3.4.1.4: the gap between a pair of scripts is opened by raising the
/// superscript as far as its foot may go, and then by lowering the subscript.
#[test]
fn a_pair_of_scripts_is_opened_to_its_gap() {
    let pair =
        |sub: MathNode, sup: MathNode| set(false, "msubsup", &[], vec![digit("2"), sub, sup]);
    // Wide enough apart already.
    assert_set(
        pair(small("1"), small("3")),
        (28.0, 13.3, 3.0),
        &[("2", 0.0, 0.0), ("1", 18.0, -3.0), ("3", 18.0, 7.0)],
        &[],
    );
    // The subscript's top is eight up, one over the foot of the other: raised
    // by the one there is, and the other lowered by three.
    assert_set(
        pair(digit("1"), small("3")),
        (37.0, 8.0 + 6.3, 4.6 + 3.0),
        &[("2", 0.0, 0.0), ("1", 18.0, -7.6), ("3", 18.0, 8.0)],
        &[],
    );
    // One short of the gap, which raising it alone makes up.
    let mut sub = small("1");
    sub.style.font_size = 10.0;
    let mut sup = small("g");
    sup.style.font_size = 5.0;
    // The subscript is seven tall and three down; the foot of the other is a
    // pixel under its baseline.
    assert_set(
        pair(sub, sup),
        (29.0, 12.6, 3.0),
        &[("2", 0.0, 0.0), ("1", 18.0, -3.0), ("g", 18.0, 8.0)],
        &[],
    );
}

/// 3.4.1: a slanted base's superscript is moved past its lean, and a large
/// operator's subscript is brought back under its own.
#[test]
fn a_script_clears_the_lean_of_its_base() {
    let slanted = || token("mi", &[], "x");
    let x = "\u{1D465}";
    assert_set(
        set(
            false,
            "msubsup",
            &[],
            vec![slanted(), small("1"), small("3")],
        ),
        (18.0 + 1.8 + 9.0 + 1.0, 13.3, 3.0),
        &[(x, 0.0, 0.0), ("1", 18.0, -3.0), ("3", 19.8, 7.0)],
        &[],
    );
    let integral = || operator("\u{222B}");
    assert_set(
        set(
            false,
            "msubsup",
            &[],
            vec![integral(), small("1"), small("3")],
        ),
        (18.0 + 9.0 + 1.0, 14.4 - 6.0 + 6.3, 5.4 + 2.0),
        &[
            ("\u{222B}", 0.0, 0.0),
            ("1", 18.0 - 3.6, -7.4),
            ("3", 18.0, 8.4),
        ],
        &[],
    );
    assert_set(
        set(false, "msub", &[], vec![integral(), small("1")]),
        (18.0 - 3.6 + 9.0 + 1.0, 14.4, 7.4),
        &[("\u{222B}", 0.0, 0.0), ("1", 14.4, -7.4)],
        &[],
    );
    // Both are of the operator, however it is wrapped.
    let wrapped = group("mrow", &[], vec![integral()]);
    assert_set(
        set(false, "msub", &[], vec![wrapped, small("1")]),
        (24.4, 14.4, 7.4),
        &[("\u{222B}", 0.0, 0.0), ("1", 14.4, -7.4)],
        &[],
    );
}

/// 3.4.2.3 to 3.4.2.5, the third case: a script a gap under or over the ink of
/// its base, and an accent as low as the face lets one stand.
#[test]
fn a_script_under_or_over_is_centred_a_gap_away() {
    assert_set(
        set(true, "munder", &[], vec![digit("2"), small("1")]),
        (18.0, 12.6, 2.0 + 6.3 + 1.5),
        &[("2", 0.0, 0.0), ("1", 4.5, -8.3)],
        &[],
    );
    assert_set(
        set(true, "mover", &[], vec![digit("2"), digit("13")]),
        (36.0, 12.6 + 3.0 + 12.6 + 1.0, 0.0),
        &[("2", 9.0, 0.0), ("13", 0.0, 15.6)],
        &[],
    );
    assert_set(
        set(
            true,
            "munderover",
            &[("accentunder", "true")],
            vec![token("mtext", &[], "g"), small("1"), small("3")],
        ),
        (18.0, 9.0 + 3.0 + 6.3 + 1.0, 3.6 + 6.3 + 1.5),
        &[("g", 0.0, 0.0), ("1", 4.5, -9.9), ("3", 4.5, 12.0)],
        &[],
    );
    // An accent is on a tall base, and where a low one's top would be.
    let accented =
        |base: MathNode| set(true, "mover", &[("accent", "true")], vec![base, small("1")]);
    assert_set(
        accented(digit("2")),
        (18.0, 12.6 + 6.3 + 1.0, 0.0),
        &[("2", 0.0, 0.0), ("1", 4.5, 12.6)],
        &[],
    );
    assert_set(
        accented(token("mtext", &[], "x")),
        (18.0, 10.0 + 6.3 + 1.0, 0.0),
        &[("x", 0.0, 0.0), ("1", 4.5, 10.0)],
        &[],
    );
    // One with a place of its own is put by it: five from its left, over the
    // middle of the base; and from its right where the row reads so.
    let hat = |direction: Direction| {
        let mut style = style();
        style.direction = direction;
        let mut accent = token("mo", &[("lspace", "0px"), ("rspace", "0px")], "\u{302}");
        accent.style.direction = direction;
        styled(
            style,
            "mover",
            &[("accent", "true")],
            vec![digit("2"), accent],
        )
    };
    assert_set(
        hat(Direction::Ltr),
        (22.0, 12.6 + 9.0 + 1.0, 0.0),
        &[("2", 0.0, 0.0), ("\u{302}", 4.0, 12.6)],
        &[],
    );
    assert_set(
        hat(Direction::Rtl),
        (22.0, 12.6 + 9.0 + 1.0, 0.0),
        &[("2", 0.0, 0.0), ("\u{302}", 4.0, 12.6)],
        &[],
    );
}

/// The first two cases: the limits of a large operator, moved by half its lean
/// each way, and what stands under and over an arrow.
#[test]
fn limits_stand_off_an_operator() {
    let limits = |base: MathNode| set(true, "munderover", &[], vec![base, small("1"), small("3")]);
    // Fourteen and three from the ink, which is more than the scripts and
    // their gaps are tall.
    assert_set(
        limits(operator("\u{2211}")),
        (18.0, 14.4 + 3.0 + 6.3, 5.4 + 14.0),
        &[("\u{2211}", 0.0, 0.0), ("1", 4.5, -19.4), ("3", 4.5, 17.4)],
        &[],
    );
    assert_set(
        limits(operator("\u{222B}")),
        (18.0, 14.4 + 3.0 + 6.3, 5.4 + 14.0),
        &[("\u{222B}", 0.0, 0.0), ("1", 2.7, -19.4), ("3", 6.3, 17.4)],
        &[],
    );
    // A tall limit clears its operator by the gap.
    assert_set(
        set(true, "munder", &[], vec![operator("\u{2211}"), digit("1")]),
        (18.0, 14.4, 5.4 + 2.0 + 12.6),
        &[("\u{2211}", 0.0, 0.0), ("1", 0.0, -20.0)],
        &[],
    );
    assert_set(
        set(
            true,
            "mover",
            &[],
            vec![operator("\u{2211}"), token("mtext", &[], "g")],
        ),
        (18.0, 14.4 + 2.0 + 3.6 + 9.0, 5.4),
        &[("\u{2211}", 0.0, 0.0), ("g", 0.0, 20.0)],
        &[],
    );
    // An arrow, whose ink is between 1.8 and 7.2 up.
    assert_set(
        limits(operator("\u{2192}")),
        (18.0, 7.2 + 4.0 + 6.3, -1.8 + 15.0),
        &[("\u{2192}", 0.0, 0.0), ("1", 4.5, -13.2), ("3", 4.5, 11.2)],
        &[],
    );
}

/// 3.4.2.1: an operator whose limits move has them beside it where the formula
/// is not displayed, and one that says it does not has them where they were.
#[test]
fn limits_move_beside_an_operator_in_a_line() {
    let kids = |base: MathNode| vec![base, small("1"), small("3")];
    let beside = [("\u{2211}", 0.0, 0.0), ("1", 18.0, -7.4), ("3", 18.0, 8.4)];
    let size = (28.0, 14.4 - 6.0 + 6.3, 7.4);
    assert_set(
        set(false, "munderover", &[], kids(operator("\u{2211}"))),
        size,
        &beside,
        &[],
    );
    assert_set(
        set(false, "msubsup", &[], kids(operator("\u{2211}"))),
        size,
        &beside,
        &[],
    );
    let mut fixed = operator("\u{2211}");
    fixed.element = read(
        "mo",
        &[
            ("lspace", "0px"),
            ("rspace", "0px"),
            ("movablelimits", "false"),
        ],
        "\u{2211}",
    );
    assert_set(
        set(false, "munderover", &[], kids(fixed)),
        (18.0, 14.4 + 3.0 + 6.3, 5.4 + 14.0),
        &[("\u{2211}", 0.0, 0.0), ("1", 4.5, -19.4), ("3", 4.5, 17.4)],
        &[],
    );
}

/// 3.4.3: pairs before a base are flush with it and pairs after it begin at
/// it, all at the shifts of the pair that asks for most.
#[test]
fn prescripts_are_flush_with_their_base() {
    let none = || group("mrow", &[], Vec::new());
    let divider = || group("mprescripts", &[], Vec::new());
    let tensor = |direction: Direction| {
        let mut style = style();
        style.direction = direction;
        styled(
            style,
            "mmultiscripts",
            &[],
            vec![
                digit("2"),
                small("1"),
                none(),
                none(),
                small("33"),
                divider(),
                small("44"),
                small("5"),
            ],
        )
    };
    // A space and the wider of the two, then the base, then two pairs with a
    // space after each. The subscripts that are there are 6.3 tall, and the
    // foot of every superscript seven up.
    let (height, depth) = (7.0 + 6.3, 3.0);
    assert_set(
        tensor(Direction::Ltr),
        (19.0 + 18.0 + 10.0 + 19.0, height, depth),
        &[
            ("2", 19.0, 0.0),
            ("1", 37.0, -3.0),
            ("33", 47.0, 7.0),
            ("44", 1.0, -3.0),
            ("5", 10.0, 7.0),
        ],
        &[],
    );
    assert_set(
        tensor(Direction::Rtl),
        (66.0, height, depth),
        &[
            ("2", 66.0 - 19.0 - 18.0, 0.0),
            ("1", 66.0 - 37.0 - 9.0, -3.0),
            ("33", 0.0 + 1.0, 7.0),
            ("44", 66.0 - 1.0 - 18.0, -3.0),
            ("5", 66.0 - 10.0 - 9.0, 7.0),
        ],
        &[],
    );
    // One pair after the base is an `msubsup`.
    let kids = || vec![digit("2"), digit("1"), small("3")];
    let one = |name: &str| laid(&inline(vec![painted(set(false, name, &[], kids()))]));
    assert_eq!(
        characters(&one("mmultiscripts")),
        characters(&one("msubsup"))
    );
    assert_eq!(boxes(&one("mmultiscripts")), boxes(&one("msubsup")));
}

/// An element with more children than its notation has, or fewer, is a row of
/// them, and so is an `mmultiscripts` whose scripts are not in pairs.
#[test]
fn a_notation_with_the_wrong_children_is_a_row() {
    let digits = |count: usize| (0..count).map(|_| digit("2")).collect::<Vec<_>>();
    let divider = || group("mprescripts", &[], Vec::new());
    let mut twice = digits(1);
    twice.extend([divider(), divider()]);
    let mut odd = digits(1);
    odd.push(divider());
    odd.extend(digits(1));
    let mut leading = vec![divider()];
    leading.extend(digits(2));
    for (name, kids) in [
        ("mfrac", digits(1)),
        ("mfrac", digits(3)),
        ("mroot", digits(1)),
        ("mroot", digits(3)),
        ("msub", digits(1)),
        ("msup", digits(3)),
        ("msubsup", digits(2)),
        ("munder", digits(3)),
        ("mover", digits(1)),
        ("munderover", digits(2)),
        ("mmultiscripts", digits(2)),
        ("mmultiscripts", twice),
        ("mmultiscripts", odd),
        ("mmultiscripts", leading),
    ] {
        let count = kids
            .iter()
            .filter(|kid| *kid.element() != MathElement::Prescripts)
            .count();
        let across: Vec<(&str, f64, f64)> =
            (0..count).map(|at| ("2", 18.0 * at as f64, 0.0)).collect();
        assert_set(
            group(name, &[], kids),
            (18.0 * count as f64, 12.6, 0.0),
            &across,
            &[],
        );
    }
    // A square root's children are its base however many, and none is an empty
    // one.
    let ascent = 1.0 + 1.0 + 1.25;
    assert_set(
        set(false, "msqrt", &[], Vec::new()),
        (18.0, ascent, 21.6 + 1.25 - ascent),
        &[("\u{221A}", 0.0, ascent - 1.25 - 16.2)],
        &[],
    );
}

/// A width a style states is the content box's: a fraction and a stack of
/// limits keep their middle in it, the bar as wide as it is, and a radical and
/// scripts their start.
#[test]
fn a_stated_width_keeps_the_middle_or_the_start() {
    let wide = |display: bool, name: &str, kids: Vec<MathNode>| {
        let mut node = set(display, name, &[], kids);
        node.style.width = Size::Length(px(60.0));
        node
    };
    let two = || vec![digit("1"), digit("2")];
    assert_set(
        wide(false, "mfrac", two()),
        (60.0, 20.6, 10.6),
        &[("1", 21.0, 8.0), ("2", 21.0, -10.6)],
        &[(0.0, 4.5, 60.0, 1.0)],
    );
    assert_set(
        wide(true, "mover", two()),
        (60.0, 12.6 + 3.0 + 12.6 + 1.0, 0.0),
        &[("1", 21.0, 0.0), ("2", 21.0, 15.6)],
        &[],
    );
    assert_set(
        wide(false, "msub", two()),
        (60.0, 12.6, 4.6),
        &[("1", 0.0, 0.0), ("2", 18.0, -4.6)],
        &[],
    );
    // Beside the operator, as scripts are.
    assert_set(
        wide(false, "munder", vec![operator("\u{2211}"), small("1")]),
        (60.0, 14.4, 7.4),
        &[("\u{2211}", 0.0, 0.0), ("1", 18.0, -7.4)],
        &[],
    );
}

/// A rule is its element's: in its colour, hidden with it, tagged by it, and
/// drawn after what comes before it and before its children.
#[test]
fn a_rule_is_drawn_as_its_element_is() {
    let red = Color {
        r: 255,
        g: 0,
        b: 0,
        a: 255,
    };
    let fraction = |change: &dyn Fn(&mut ComputedStyle)| {
        let mut style = style();
        change(&mut style);
        let mut node = styled(style, "mfrac", &[], vec![digit("1"), digit("2")]);
        node.anchor = Some(7);
        laid(&inline(vec![digit("3"), node]))
    };
    let shown = fraction(&|style| style.color = red);
    let runs = &shown.pages[0].runs;
    let text: Vec<&str> = runs.iter().map(|run| run.text.as_str()).collect();
    assert_eq!(text, ["3", "", "1", "2"]);
    assert!(runs.windows(2).all(|pair| pair[0].order < pair[1].order));
    assert_eq!((runs[1].color, runs[1].anchor), (red, Some(7)));
    assert!(runs.iter().all(|run| run.painted));
    assert_eq!(shown.text(), "312");

    let hidden = fraction(&|style| style.visibility = Visibility::Hidden);
    let painted: Vec<bool> = hidden.pages[0].runs.iter().map(|run| run.painted).collect();
    assert_eq!(painted, [true, false, true, true]);
}
