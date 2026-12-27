//! Formulas laid out over a face whose figures are round, so that every
//! position below is arithmetic: a character is as wide as its font size, and
//! at eighteen pixels one eighteenth of an em, which the operator dictionary
//! counts in, is a pixel.

mod notations;
mod operators;
mod tables;

use tinker_pdf_css::cascade::ComputedStyle;
use tinker_pdf_css::property::{
    BorderStyle, CaseTransform, Color, Direction, Display, Float, Inset, LengthPercentage,
    MarginValue, MaxSize, MinSize, Position, Side, Sides, Size, TextAlign, TextTransform,
};

use super::*;
use crate::metrics::{
    Assembly, AssemblyPart, Construction, FontRequest, Growth, MathConstants, MathGlyph, MathInk,
    MathMetrics, Metrics, StretchAxis, Vertical,
};
use crate::{
    layout_with, BoxNode, Budget, Content, Layout, Limits, MathRun, Options, Refusal, TextRun,
    Warning,
};

/// A character is one em wide. A letter's ink is half an em tall and a digit's
/// seven tenths; `g` and `y` reach a fifth below the baseline; `+` stands from
/// a tenth of an em to six, and an arrow to four; a large operator's reaches
/// eight tenths up and three down, and a radical's nine and three. An italic
/// letter leans a tenth, and an integral a fifth. A parenthesis is evenly about
/// the axis, an em tall.
///
/// Its constants are no two alike where a layout could take one for the other,
/// and each a number of eighteenths of an em, as [`GLYPHS`] are.
///
/// It grows as [`Face::growth`] has it: as a mathematics face states it for some
/// characters, and as a face with no word on it for a few.
struct Face;

/// The glyphs no character has, by number: how wide each is, how far its ink
/// reaches above the baseline and below, and how far it leans.
const GLYPHS: [(u16, [f64; 4]); 14] = [
    // A parenthesis at two larger sizes, and one that closes.
    (2, [20.0, 17.0, 7.0, 0.0]),
    (3, [22.0, 20.0, 10.0, 0.0]),
    (7, [21.0, 17.0, 7.0, 0.0]),
    // The foot, the bar and the head of anything tall.
    (4, [19.0, 8.0, 2.0, 0.0]),
    (5, [19.0, 6.0, 2.0, 0.0]),
    (6, [19.0, 9.0, 1.0, 0.0]),
    // An arrow's shaft and its head.
    (11, [8.0, 5.0, -3.0, 0.0]),
    (12, [10.0, 7.0, -1.0, 0.0]),
    // A sum as tall as a displayed one is asked to be, and one taller, and an
    // integral that is not.
    (21, [24.0, 17.0, 8.0, 0.0]),
    (22, [40.0, 30.0, 10.0, 0.0]),
    (23, [20.0, 15.0, 8.0, 6.0]),
    // A radical and a brace over a row, a size up, and a sum that faces left.
    (31, [20.0, 28.0, 2.0, 0.0]),
    (32, [30.0, 4.0, 0.0, 0.0]),
    (33, [17.0, 16.0, 6.0, 0.0]),
];

impl Metrics for Face {
    fn advance(&self, _: char, font: &FontRequest<'_>) -> f64 {
        font.size
    }

    fn vertical(&self, font: &FontRequest<'_>) -> Vertical {
        Vertical {
            ascent: 0.8 * font.size,
            descent: 0.2 * font.size,
        }
    }

    fn math(&self) -> Option<&dyn MathMetrics> {
        Some(self)
    }
}

impl MathMetrics for Face {
    fn width(&self, text: &str, font: &FontRequest<'_>) -> f64 {
        text.chars().count() as f64 * font.size
    }

    fn constants(&self, font: &FontRequest<'_>) -> MathConstants {
        let of = |eighteenths: f64| eighteenths * font.size / 18.0;
        MathConstants {
            display_operator_min_height: of(24.0),
            axis_height: of(4.0),
            accent_base_height: of(10.0),
            subscript_shift_down: of(3.0),
            subscript_top_max: of(8.0),
            subscript_baseline_drop_min: of(2.0),
            superscript_shift_up: of(7.0),
            superscript_shift_up_cramped: of(5.0),
            superscript_bottom_min: of(2.0),
            superscript_baseline_drop_max: of(6.0),
            sub_superscript_gap_min: of(3.0),
            superscript_bottom_max_with_subscript: of(8.0),
            space_after_script: of(1.0),
            upper_limit_gap_min: of(2.0),
            upper_limit_baseline_rise_min: of(3.0),
            lower_limit_gap_min: of(2.0),
            lower_limit_baseline_drop_min: of(14.0),
            stack_top_shift_up: of(8.0),
            stack_top_display_style_shift_up: of(11.0),
            stack_bottom_shift_down: of(6.0),
            stack_bottom_display_style_shift_down: of(9.0),
            stack_gap_min: of(5.0),
            stack_display_style_gap_min: of(9.0),
            stretch_stack_top_shift_up: of(4.0),
            stretch_stack_bottom_shift_down: of(15.0),
            stretch_stack_gap_above_min: of(2.5),
            stretch_stack_gap_below_min: of(1.5),
            fraction_numerator_shift_up: of(8.0),
            fraction_numerator_display_style_shift_up: of(12.0),
            fraction_denominator_shift_down: of(7.0),
            fraction_denominator_display_style_shift_down: of(10.0),
            fraction_numerator_gap_min: of(1.0),
            fraction_num_display_style_gap_min: of(3.0),
            fraction_rule_thickness: of(1.0),
            fraction_denominator_gap_min: of(1.5),
            fraction_denom_display_style_gap_min: of(3.5),
            overbar_vertical_gap: of(3.0),
            overbar_extra_ascender: of(1.0),
            underbar_vertical_gap: of(2.0),
            underbar_extra_descender: of(1.5),
            radical_vertical_gap: of(1.0),
            radical_display_style_vertical_gap: of(2.0),
            radical_rule_thickness: of(1.0),
            radical_extra_ascender: of(1.25),
            radical_kern_before_degree: of(5.0),
            radical_kern_after_degree: of(-8.0),
            radical_degree_bottom_raise_percent: 0.6,
        }
    }

    fn ink(&self, text: &str, font: &FontRequest<'_>) -> MathInk {
        let ink = |c: char| match c {
            '0'..='9' => (0.7, 0.0),
            '+' => (0.6, -0.1),
            'g' | 'y' => (0.5, 0.2),
            '\u{2192}' => (0.4, -0.1),
            '\u{2211}' | '\u{222B}' => (0.8, 0.3),
            '\u{221A}' => (0.9, 0.3),
            '(' | ')' => (13.0 / 18.0, 5.0 / 18.0),
            _ => (0.5, 0.0),
        };
        let mut out = MathInk {
            ascent: f64::NEG_INFINITY,
            descent: f64::NEG_INFINITY,
            ..MathInk::default()
        };
        for (ascent, descent) in text.chars().map(ink) {
            out.ascent = out.ascent.max(ascent * font.size);
            out.descent = out.descent.max(descent * font.size);
        }
        let mut chars = text.chars();
        if let (Some(only), None) = (chars.next(), chars.next()) {
            (out.italic, out.accent) = match only {
                '\u{1D434}'..='\u{1D467}' => (0.1 * font.size, None),
                '\u{222B}' => (0.2 * font.size, None),
                '\u{302}' => (0.0, Some(5.0 * font.size / 18.0)),
                _ => (0.0, None),
            };
        }
        out
    }

    fn glyph(&self, glyph: MathGlyph, font: &FontRequest<'_>) -> (f64, MathInk) {
        let id = match glyph {
            MathGlyph::Char(c) => {
                let text = c.to_string();
                return (self.width(&text, font), self.ink(&text, font));
            }
            MathGlyph::Glyph { id, .. } => id,
        };
        let (_, measures) = GLYPHS
            .into_iter()
            .find(|(known, _)| *known == id)
            .expect("a glyph a construction names");
        let [advance, ascent, descent, italic] = measures.map(|of| of * font.size / 18.0);
        let ink = MathInk {
            ascent,
            descent,
            italic,
            accent: None,
        };
        (advance, ink)
    }

    fn growth(&self, glyph: MathGlyph, axis: StretchAxis, font: &FontRequest<'_>) -> Growth {
        let MathGlyph::Char(of) = glyph else {
            return Growth::Fixed;
        };
        let units = |eighteenths: f64| eighteenths * font.size / 18.0;
        let assembly = |parts: &[(u16, f64, (f64, f64), bool)]| Assembly {
            parts: parts
                .iter()
                .map(|&(id, measure, (start, end), extender)| AssemblyPart {
                    glyph: MathGlyph::Glyph { of, id },
                    measure: units(measure),
                    start: units(start),
                    end: units(end),
                    extender,
                })
                .collect(),
            min_overlap: units(1.0),
            italic: 0.0,
        };
        // Ends of ten and a bar of eight, that overlap by four at the most.
        let tall = || {
            assembly(&[
                (4, 10.0, (0.0, 4.0), false),
                (5, 8.0, (6.0, 6.0), true),
                (6, 10.0, (4.0, 0.0), false),
            ])
        };
        // The sizes, nought for the glyph itself.
        let (along, sizes, assembly): (_, &[(u16, f64)], _) = match of {
            '(' => (
                StretchAxis::Block,
                &[(0, 18.0), (2, 24.0), (3, 30.0)],
                Some(tall()),
            ),
            ')' => (StretchAxis::Block, &[(7, 24.0)], None),
            '\u{221A}' => (StretchAxis::Block, &[(31, 30.0)], Some(tall())),
            '\u{2211}' => (
                StretchAxis::Block,
                &[(0, 19.8), (21, 25.0), (22, 40.0)],
                None,
            ),
            '\u{222B}' => (StretchAxis::Block, &[(23, 23.0)], None),
            '\u{2192}' => {
                let parts = [(11, 8.0, (0.0, 6.0), true), (12, 10.0, (4.0, 0.0), false)];
                (StretchAxis::Inline, &[], Some(assembly(&parts)))
            }
            '\u{23DE}' => (StretchAxis::Inline, &[(0, 18.0), (32, 30.0)], None),
            '[' | '\u{27E8}' | '\u{2190}' | '\u{21D0}' => return Growth::Unstated,
            _ => return Growth::Fixed,
        };
        if axis != along {
            return Growth::Fixed;
        }
        let size = |&(id, measure): &(u16, f64)| match id {
            0 => (glyph, units(measure)),
            id => (MathGlyph::Glyph { of, id }, units(measure)),
        };
        Growth::Stated(Construction {
            sizes: sizes.iter().map(size).collect(),
            assembly,
        })
    }

    fn covers(&self, ch: char, _: &FontRequest<'_>) -> bool {
        matches!(ch, '\u{23A1}'..='\u{23A3}' | '\u{2190}' | '\u{23AF}')
    }

    fn mirrored(&self, ch: char, _: &FontRequest<'_>) -> MathGlyph {
        match ch {
            '(' => MathGlyph::Char(')'),
            '\u{2211}' => MathGlyph::Glyph { of: ch, id: 33 },
            ch => MathGlyph::Char(ch),
        }
    }
}

fn style() -> ComputedStyle {
    let mut style = ComputedStyle::initial();
    style.font_size = 18.0;
    style.display = Display::Math;
    style
}

fn read(name: &str, attributes: &[(&str, &str)], text: &str) -> MathElement {
    MathElement::read(
        name,
        |asked| {
            attributes
                .iter()
                .find(|(known, _)| *known == asked)
                .map(|(_, value)| *value)
        },
        text,
        None,
    )
}

/// A token in the style its name has by default.
fn token(name: &str, attributes: &[(&str, &str)], text: &str) -> MathNode {
    let mut style = style();
    if name == "mi" {
        style.text_transform = TextTransform::casing(CaseTransform::MathAuto);
    }
    MathNode::new(read(name, attributes, text), style, Vec::new())
}

fn group(name: &str, attributes: &[(&str, &str)], children: Vec<MathNode>) -> MathNode {
    styled(style(), name, attributes, children)
}

fn styled(
    style: ComputedStyle,
    name: &str,
    attributes: &[(&str, &str)],
    children: Vec<MathNode>,
) -> MathNode {
    MathNode::new(
        read(name, attributes, ""),
        style,
        children.into_iter().map(MathChild::from).collect(),
    )
}

fn px(value: f64) -> LengthPercentage {
    LengthPercentage::Px(value)
}

const WHITE: Color = Color {
    r: 255,
    g: 255,
    b: 255,
    a: 255,
};

/// A formula in a line of its own, set in a style that aligns nothing.
fn inline(children: Vec<MathNode>) -> BoxNode {
    let mut style = style();
    style.display = Display::InlineMath;
    BoxNode::math(styled(style, "math", &[], children))
}

fn laid(tree: &BoxNode) -> Layout {
    let mut budget = Budget::new(&Limits::DEFAULT);
    layout_with(
        tree,
        &Face,
        &Options::new(400.0, 600.0),
        &Limits::DEFAULT,
        &mut budget,
    )
    .expect("the tree lays out")
}

/// A formula's runs, as text, left edge and baseline.
fn runs(layout: &Layout) -> Vec<(&str, f64, f64)> {
    layout.pages[0]
        .runs
        .iter()
        .map(|run| (run.text.as_str(), run.x, run.y))
        .collect()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[track_caller]
fn assert_runs(layout: &Layout, expected: &[(&str, f64, f64)]) {
    let found = runs(layout);
    let same = found.len() == expected.len()
        && found
            .iter()
            .zip(expected)
            .all(|(a, b)| a.0 == b.0 && near(a.1, b.1) && near(a.2, b.2));
    assert!(same, "found {found:?}\nexpected {expected:?}");
}

/// The box of an element with a background, as left edge, top, width and
/// height.
fn boxes(layout: &Layout) -> Vec<(f64, f64, f64, f64)> {
    layout.pages[0]
        .boxes
        .iter()
        .map(|b| (b.x, b.y, b.width, b.height))
        .collect()
}

#[track_caller]
fn assert_boxes(layout: &Layout, expected: &[(f64, f64, f64, f64)]) {
    let found = boxes(layout);
    let same = found.len() == expected.len()
        && found
            .iter()
            .zip(expected)
            .all(|(a, b)| near(a.0, b.0) && near(a.1, b.1) && near(a.2, b.2) && near(a.3, b.3));
    assert!(same, "found {found:?}\nexpected {expected:?}");
}

/// `x + 2` and `x f 2`: four eighteenths either side of the plus, which the
/// slanted letter before it does not lean into; and the lean cleared before an
/// upright digit, but not between two slanted letters.
#[test]
fn a_row_spaces_its_operators_and_clears_a_slanted_letter() {
    let sum = inline(vec![
        token("mi", &[], "x"),
        token("mo", &[], "+"),
        token("mn", &[], "2"),
    ]);
    // The digit is the tallest, at 12.6: the baseline is that far down.
    let base = 0.7 * 18.0;
    assert_runs(
        &laid(&sum),
        &[
            ("\u{1D465}", 0.0, base),
            ("+", 18.0 + 1.8 + 4.0, base),
            ("2", 36.0 + 1.8 + 8.0, base),
        ],
    );
    let beside = inline(vec![
        token("mi", &[], "x"),
        token("mi", &[], "f"),
        token("mn", &[], "2"),
    ]);
    assert_runs(
        &laid(&beside),
        &[
            ("\u{1D465}", 0.0, base),
            ("\u{1D453}", 18.0, base),
            ("2", 36.0 + 1.8, base),
        ],
    );
}

/// A sign before an operand is a prefix and one after it a postfix, spaced by
/// nought; the only operator of a `math` keeps its infix spaces, and an
/// `mrow` that is one gives them to the row it is in.
#[test]
fn an_operator_is_spaced_by_where_it_stands() {
    let minus = |attributes: &[(&str, &str)]| token("mo", attributes, "+");
    let digit = || token("mn", &[], "2");
    let base = 12.6;
    assert_runs(
        &laid(&inline(vec![minus(&[]), digit()])),
        &[("+", 0.0, base), ("2", 18.0, base)],
    );
    assert_runs(
        &laid(&inline(vec![minus(&[("form", "infix")]), digit()])),
        &[("+", 4.0, base), ("2", 26.0, base)],
    );
    assert_runs(&laid(&inline(vec![minus(&[])])), &[("+", 4.0, 0.6 * 18.0)]);
    // An embellished operator between two digits: infix, as its core would be.
    let wrapped = group(
        "mrow",
        &[],
        vec![token("mspace", &[("width", "3px")], ""), minus(&[])],
    );
    assert_runs(
        &laid(&inline(vec![digit(), wrapped, digit()])),
        &[
            ("2", 0.0, base),
            ("+", 18.0 + 4.0 + 3.0, base),
            ("2", 47.0, base),
        ],
    );
    // Its own spaces, a length and a percentage of the dictionary's.
    let stated = minus(&[("lspace", "1em"), ("rspace", "50%")]);
    assert_runs(
        &laid(&inline(vec![digit(), stated, digit()])),
        &[("2", 0.0, base), ("+", 36.0, base), ("2", 56.0, base)],
    );
}

/// `mspace` is its width, height and depth, none below nought, a percentage
/// none at all; `mpadded` puts its content in a box of the size it asks for.
#[test]
fn a_space_and_a_padded_row_are_as_large_as_they_say() {
    let painted = |name: &str, attributes: &[(&str, &str)], children: Vec<MathNode>| {
        let mut style = style();
        style.background_color = WHITE;
        styled(style, name, attributes, children)
    };
    let sizes = [("width", "2em"), ("height", "10px"), ("depth", "1ex")];
    assert_boxes(
        &laid(&inline(vec![painted("mspace", &sizes, vec![])])),
        &[(0.0, 0.0, 36.0, 19.0)],
    );
    let odd = [("width", "-1em"), ("height", "50%"), ("depth", "4px")];
    assert_boxes(
        &laid(&inline(vec![painted("mspace", &odd, vec![])])),
        &[(0.0, 0.0, 0.0, 4.0)],
    );

    let digit = || token("mn", &[], "2");
    let padding = [
        ("width", "50px"),
        ("height", "20px"),
        ("depth", "6px"),
        ("lspace", "5px"),
        ("voffset", "3px"),
    ];
    let shown = laid(&inline(vec![
        painted("mpadded", &padding, vec![digit()]),
        digit(),
    ]));
    assert_boxes(&shown, &[(0.0, 0.0, 50.0, 26.0)]);
    assert_runs(&shown, &[("2", 5.0, 17.0), ("2", 50.0, 20.0)]);
    // With no attribute it is its content's own row, depth and all.
    assert_boxes(
        &laid(&inline(vec![painted(
            "mpadded",
            &[],
            vec![token("mtext", &[], "g")],
        )])),
        &[(0.0, 0.0, 18.0, 0.7 * 18.0)],
    );
}

/// A token whose text has a break in it is a line of text, as tall as one;
/// one that has none is as tall as its ink.
#[test]
fn a_token_is_its_ink_or_its_line() {
    let painted = |text: &str| {
        let mut style = style();
        style.background_color = WHITE;
        let element = read("mtext", &[], text);
        inline(vec![MathNode::new(element, style, Vec::new())])
    };
    assert_boxes(&laid(&painted(" ab \n")), &[(0.0, 0.0, 36.0, 9.0)]);
    // `line-height: normal` is 1.2, and the face's own line is one em.
    assert_boxes(&laid(&painted("a\n b")), &[(0.0, 0.0, 54.0, 21.6)]);
    assert_runs(&laid(&painted("a\n b")), &[("a b", 0.0, 0.8 * 18.0 + 1.8)]);
}

/// 3.1.2's boxes round an element's content, and the border that becomes its
/// ink.
#[test]
fn an_elements_edges_are_round_its_content() {
    let mut style = style();
    style.background_color = WHITE;
    for (side, width) in [
        (Side::Top, 1.0),
        (Side::Right, 2.0),
        (Side::Bottom, 3.0),
        (Side::Left, 4.0),
    ] {
        style.border_width.set(side, width);
        style.border_style.set(side, BorderStyle::Solid);
        style.padding.set(side, px(10.0 * width));
        style
            .margin
            .set(side, MarginValue::Length(px(100.0 + width)));
    }
    let boxed = MathNode::new(read("mn", &[], "2"), style, Vec::new());
    let shown = laid(&inline(vec![boxed, token("mn", &[], "3")]));
    assert_boxes(
        &shown,
        &[(
            104.0,
            101.0,
            4.0 + 40.0 + 18.0 + 20.0 + 2.0,
            1.0 + 10.0 + 12.6 + 30.0 + 3.0,
        )],
    );
    let base = 101.0 + 1.0 + 10.0 + 12.6;
    assert_runs(
        &shown,
        &[
            ("2", 104.0 + 4.0 + 40.0, base),
            ("3", 104.0 + 84.0 + 102.0, base),
        ],
    );
}

/// A size its style states is the content box's: what is in it keeps its
/// inline-start edge, and `box-sizing: border-box` counts its border in.
#[test]
fn a_stated_size_is_the_content_boxs() {
    let sized = |direction: Direction, sizing: tinker_pdf_css::property::BoxSizing| {
        let mut style = style();
        style.background_color = WHITE;
        style.direction = direction;
        style.box_sizing = sizing;
        style.width = Size::Length(px(60.0));
        style.height = Size::Length(px(30.0));
        style.padding.set(Side::Left, px(6.0));
        laid(&inline(vec![styled(
            style,
            "mrow",
            &[],
            vec![token("mn", &[], "2")],
        )]))
    };
    use tinker_pdf_css::property::BoxSizing::{BorderBox, ContentBox};
    let shown = sized(Direction::Ltr, ContentBox);
    assert_boxes(&shown, &[(0.0, 0.0, 66.0, 30.0)]);
    assert_runs(&shown, &[("2", 6.0, 12.6)]);
    let shown = sized(Direction::Rtl, BorderBox);
    assert_boxes(&shown, &[(0.0, 0.0, 60.0, 30.0)]);
    assert_runs(&shown, &[("2", 60.0 - 18.0, 12.6)]);
}

/// A row that reads right to left is the same row turned round, and drawn in
/// its document's order.
#[test]
fn a_row_reads_right_to_left() {
    let mut rtl = style();
    rtl.direction = Direction::Rtl;
    let sum = |style: ComputedStyle, name: &str| {
        let children = vec![
            token("mn", &[], "1"),
            token("mo", &[], "+"),
            token("mn", &[], "2"),
        ];
        styled(style, name, &[], children)
    };
    assert_runs(
        &laid(&inline(vec![sum(rtl.clone(), "mrow")])),
        &[("1", 44.0, 12.6), ("+", 22.0, 12.6), ("2", 0.0, 12.6)],
    );
    // Its box starts at the right of the room it has.
    rtl.display = Display::InlineMath;
    assert_runs(
        &laid(&BoxNode::math(sum(rtl, "math"))),
        &[("1", 382.0, 12.6), ("+", 360.0, 12.6), ("2", 338.0, 12.6)],
    );
}

/// An invisible operator is in the text and takes no room; a hidden one takes
/// its room; a relatively positioned one is moved and nothing else is.
#[test]
fn what_is_not_drawn_is_still_there() {
    let digit = || token("mn", &[], "2");
    let mut hidden = style();
    hidden.visibility = tinker_pdf_css::property::Visibility::Hidden;
    let mut lifted = style();
    lifted.position = Position::Relative;
    lifted.inset.set(Side::Top, Inset::Length(px(-3.0)));
    lifted.inset.set(Side::Left, Inset::Length(px(1.0)));
    let shown = laid(&inline(vec![
        digit(),
        token("mo", &[], "\u{2062}"),
        MathNode::new(read("mn", &[], "3"), hidden, Vec::new()),
        MathNode::new(read("mn", &[], "4"), lifted, Vec::new()),
        digit(),
    ]));
    assert_runs(
        &shown,
        &[
            ("2", 0.0, 12.6),
            ("\u{2062}", 18.0, 12.6),
            ("3", 18.0, 12.6),
            ("4", 37.0, 9.6),
            ("2", 54.0, 12.6),
        ],
    );
    let painted: Vec<bool> = shown.pages[0].runs.iter().map(|run| run.painted).collect();
    assert_eq!(painted, [true, false, false, true, true]);
    assert!(shown.pages[0]
        .runs
        .iter()
        .all(|run| run.math.is_some() && run.paragraph == 0));
}

/// A child that `display: none` hides is no child: not of a row, nor of what
/// the layout counts the children of.
#[test]
fn what_is_not_displayed_is_not_there() {
    let digit = |display: Display, text: &str| {
        let mut style = style();
        style.display = display;
        MathNode::new(read("mn", &[], text), style, Vec::new())
    };
    let mut hidden = ComputedStyle::initial();
    hidden.display = Display::None;
    let row = MathNode::new(
        MathElement::Row,
        style(),
        vec![
            digit(Display::Math, "1").into(),
            digit(Display::None, "2").into(),
            MathChild::Box {
                node: Box::new(BoxNode::text(hidden, "3")),
                space_like: false,
                centred: false,
            },
            digit(Display::Math, "4").into(),
        ],
    );
    assert_eq!(row.children().len(), 2);
    assert_runs(
        &laid(&inline(vec![row])),
        &[("1", 0.0, 12.6), ("4", 18.0, 12.6)],
    );
}

/// `mfenced` is its fences, its separators, the last of them again where there
/// are too few, and its content in a row of its own where it is more than one.
#[test]
fn a_fenced_list_is_the_row_it_stands_for() {
    let digit = |d: &str| MathChild::from(token("mn", &[], d));
    let list = MathNode::fenced(
        style(),
        vec![digit("1"), digit("2"), digit("3"), digit("4")],
        ("[", ")", " ; , "),
        Some(7),
    );
    let text: Vec<String> = laid(&inline(vec![list])).pages[0]
        .runs
        .iter()
        .map(|run| run.text.clone())
        .collect();
    assert_eq!(text.concat(), "[1;2,3,4)");
    let bare = MathNode::fenced(style(), vec![digit("1")], ("", "", ","), None);
    assert_eq!(bare.children().len(), 1);
}

/// A box that is not laid out as mathematics stands on its own baseline, its
/// text among the formula's in the order it was written.
#[test]
fn a_box_in_a_formula_is_placed_by_its_baseline() {
    let mut inner = ComputedStyle::initial();
    inner.font_size = 10.0;
    let mut outer = inner.clone();
    outer.display = Display::InlineBlock;
    outer.margin.set(Side::Left, MarginValue::Length(px(2.0)));
    outer.width = Size::Length(LengthPercentage::Percent(50.0));
    let node = BoxNode::element(outer, vec![BoxNode::text(inner, "if x")]).with_anchor(9);
    let root = {
        let mut style = style();
        style.display = Display::InlineMath;
        MathNode::new(
            MathElement::Math,
            style,
            vec![
                token("mn", &[], "2").into(),
                MathChild::Box {
                    node: Box::new(node),
                    space_like: true,
                    centred: false,
                },
                token("mn", &[], "3").into(),
            ],
        )
    };
    let shown = laid(&BoxNode::math(root));
    // Its line is twelve tall with its baseline nine down, and the digits
    // twelve and six tenths.
    assert_runs(
        &shown,
        &[("2", 0.0, 12.6), ("if x", 20.0, 12.6), ("3", 60.0, 12.6)],
    );
    assert_eq!(shown.text(), "2if x3");
    assert!(
        shown.pages[0].atomics.is_empty(),
        "nothing on a line but it"
    );
}

/// A block formula is centred where a `math` is, and otherwise as its block's
/// text is; it goes below a float it has no room beside, and one wider than
/// its room is counted and starts at its left.
#[test]
fn a_formula_on_its_own_line_is_centred() {
    let digits = |count: usize| token("mn", &[], &"2".repeat(count));
    let block = |children: Vec<BoxNode>| {
        let mut style = ComputedStyle::initial();
        style.display = Display::Block;
        style.font_size = 10.0;
        BoxNode::element(style, children)
    };
    let display = |count: usize| BoxNode::math(group("math", &[], vec![digits(count)]));
    assert_runs(&laid(&block(vec![display(2)])), &[("22", 182.0, 12.6)]);

    let mut aligned = style();
    aligned.text_align = TextAlign::Right;
    let row = BoxNode::math(styled(aligned, "mrow", &[], vec![digits(2)]));
    assert_runs(&laid(&block(vec![row])), &[("22", 364.0, 12.6)]);

    let float = |width: f64| {
        let mut style = ComputedStyle::initial();
        style.display = Display::Block;
        style.float = Float::Left;
        style.width = Size::Length(px(width));
        style.height = Size::Length(px(40.0));
        BoxNode::element(style, vec![])
    };
    assert_runs(
        &laid(&block(vec![float(100.0), display(2)])),
        &[("22", 232.0, 12.6)],
    );
    assert_runs(
        &laid(&block(vec![float(390.0), display(2)])),
        &[("22", 182.0, 52.6)],
    );

    let wide = laid(&block(vec![display(23)]));
    assert_runs(&wide, &[(&"2".repeat(23), 0.0, 12.6)]);
    assert_eq!(wide.warnings, vec![(Warning::LineOverflowed, 1)]);
}

/// A notation MathML Core has no layout for is a row of its characters, and is
/// said; an element nobody defines is the row it is defined to be.
#[test]
fn a_notation_core_leaves_out_is_a_row_and_is_counted() {
    let digits = |count: usize| token("mn", &[], &"2".repeat(count));
    let shown = laid(&inline(vec![
        group("menclose", &[("notation", "circle")], vec![digits(2)]),
        group("mstack", &[], vec![digits(1), token("msline", &[], "")]),
        group("mystery", &[], vec![digits(1)]),
    ]));
    assert_runs(
        &shown,
        &[("22", 0.0, 12.6), ("2", 36.0, 12.6), ("2", 54.0, 12.6)],
    );
    assert_eq!(shown.warnings, vec![(Warning::NotationNotDrawn, 3)]);
}

/// A formula in a line sits on the line's baseline, one place in it to the
/// line breaker, and its text is where it was written.
#[test]
fn a_formula_in_a_line_is_one_thing_on_its_baseline() {
    let mut words = ComputedStyle::initial();
    words.font_size = 10.0;
    let mut style = words.clone();
    style.display = Display::Block;
    let paragraph = BoxNode::element(
        style,
        vec![
            BoxNode::text(words.clone(), "as "),
            inline(vec![token("mn", &[], "2"), token("mn", &[], "3")]).with_anchor(4),
            BoxNode::text(words, " so"),
        ],
    );
    let shown = laid(&paragraph);
    // The formula reaches 12.6 above the baseline and the line's strut nine.
    let base = 12.6;
    assert_runs(
        &shown,
        &[
            ("as ", 0.0, base),
            ("2", 30.0, base),
            ("3", 48.0, base),
            (" so", 66.0, base),
        ],
    );
    let atomics = &shown.pages[0].atomics;
    assert_eq!(atomics.len(), 1);
    assert_eq!(atomics[0].anchor, Some(4));
    assert!(near(atomics[0].width, 36.0) && near(atomics[0].x, 30.0));
}

/// A box round a formula shrinks to all of it, a trailing space included; and
/// each formula of a table's cells is laid out once, however often its cell
/// is.
#[test]
fn a_formula_is_as_wide_as_it_is_wherever_it_stands() {
    let formula = || {
        let mut style = style();
        style.display = Display::InlineMath;
        styled(
            style,
            "math",
            &[],
            vec![
                token("mn", &[], "2"),
                token("mspace", &[("width", "10px")], ""),
            ],
        )
    };
    let with = |display: Display, children: Vec<BoxNode>| {
        let mut style = ComputedStyle::initial();
        style.font_size = 10.0;
        style.display = display;
        BoxNode::element(style, children)
    };
    let mut float = with(Display::Block, vec![BoxNode::math(formula())]);
    float.style.float = Float::Left;
    float.style.background_color = WHITE;
    // The strut's three below the baseline, and the digit's twelve and six
    // tenths above it.
    assert_boxes(
        &laid(&with(Display::Block, vec![float])),
        &[(0.0, 0.0, 28.0, 12.6 + 3.0)],
    );

    let cell = || with(Display::TableCell, vec![BoxNode::math(formula())]);
    let count = |cells: usize| {
        let table = with(
            Display::Table,
            vec![with(
                Display::TableRow,
                (0..cells).map(|_| cell()).collect(),
            )],
        );
        let mut budget = Budget::new(&Limits::DEFAULT);
        let shown = layout_with(
            &table,
            &Face,
            &Options::new(400.0, 600.0),
            &Limits::DEFAULT,
            &mut budget,
        )
        .expect("the table lays out");
        assert_eq!(shown.pages[0].runs.len(), cells);
        budget.boxes()
    };
    // Three nodes laid out once, and the line's box in each of three layouts
    // of the cell with the cell's own.
    assert_eq!(count(3) - count(2), count(2) - count(1));
    let per_cell = count(2) - count(1);
    assert!(per_cell < 2 * 3 + 9, "{per_cell} boxes a cell");
}

/// Boxes in a formula hold formulas in turn, and the tree's depth is the box
/// tree's.
#[test]
fn a_formula_too_deep_is_refused_by_name() {
    let nested = |depth: usize| {
        let mut node = token("mn", &[], "2");
        for _ in 0..depth {
            node = group("mrow", &[], vec![node]);
        }
        let mut budget = Budget::new(&Limits::DEFAULT);
        layout_with(
            &inline(vec![node]),
            &Face,
            &Options::new(400.0, 600.0),
            &Limits::DEFAULT,
            &mut budget,
        )
    };
    assert!(nested(crate::limits::MAX_BOX_DEPTH - 4).is_ok());
    assert!(matches!(
        nested(crate::limits::MAX_BOX_DEPTH + 4),
        Err(Refusal::TooDeep { .. })
    ));
}

/// Values MathML's attributes take: lengths, the named spaces of MathML 3, and
/// what is no value.
#[test]
fn an_attribute_is_a_length_or_nothing() {
    let cases = [
        ("12px", Some(MathLength::Px(12.0))),
        (" 1.5em ", Some(MathLength::Em(1.5))),
        ("2ex", Some(MathLength::Em(1.0))),
        ("-.5EM", Some(MathLength::Em(-0.5))),
        ("50%", Some(MathLength::Percent(50.0))),
        ("0", Some(MathLength::Px(0.0))),
        ("72pt", Some(MathLength::Px(96.0))),
        ("1in", Some(MathLength::Px(96.0))),
        ("6pc", Some(MathLength::Px(96.0))),
        ("thickmathspace", Some(MathLength::Em(5.0 / 18.0))),
        ("negativethinmathspace", Some(MathLength::Em(-3.0 / 18.0))),
        ("3", None),
        ("1.px", None),
        ("px", None),
        ("", None),
        ("2rem", None),
        ("1e3px", None),
        ("\u{0661}px", None),
    ];
    for (value, expected) in cases {
        assert_eq!(MathLength::read(value), expected, "{value:?}");
    }
    assert_eq!(boolean(Some(" TRUE ")), Some(true));
    assert_eq!(boolean(Some("yes")), None);
}

/// `mathvariant` is the characters it stands for, inherited until `normal`
/// ends it; `ms` keeps the quotes it states; and a lone letter is italic.
#[test]
fn a_token_is_the_characters_its_attributes_make_it() {
    let text = |name: &str, attributes: &[(&str, &str)], text: &str, variant| {
        let element = MathElement::read(
            name,
            |asked| {
                attributes
                    .iter()
                    .find(|(known, _)| *known == asked)
                    .map(|(_, value)| *value)
            },
            text,
            variant,
        );
        let mut style = style();
        style.text_transform = TextTransform::casing(CaseTransform::MathAuto);
        let node = MathNode::new(element, style, Vec::new());
        let mut out = String::new();
        node.collect_text(&mut out);
        out
    };
    assert_eq!(text("mi", &[], "\n x ", None), "\u{1D465}");
    assert_eq!(text("mi", &[], "sin", None), "sin");
    let bold = [("mathvariant", "bold")];
    assert_eq!(text("mi", &bold, "x", None), "\u{1D431}");
    assert_eq!(text("mn", &[], "2", Some(Variant::Bold)), "\u{1D7D0}");
    let normal = [("mathvariant", "normal")];
    assert_eq!(text("mn", &normal, "2", Some(Variant::Bold)), "2");
    assert_eq!(
        text(
            "ms",
            &[("lquote", "\u{AB}"), ("rquote", "\u{BB}")],
            " a b ",
            None
        ),
        "\u{AB}a b\u{BB}"
    );
}

/// The runs a formula makes carry the element they came from.
#[test]
fn a_run_is_tagged_with_its_token() {
    let shown = laid(&inline(vec![
        token("mn", &[], "2").with_anchor(5),
        group("mrow", &[], vec![token("mn", &[], "3").with_anchor(8)]).with_anchor(7),
    ]));
    let anchors: Vec<Option<u32>> = shown.pages[0]
        .runs
        .iter()
        .map(|run: &TextRun| run.anchor)
        .collect();
    assert_eq!(anchors, [Some(5), Some(8)]);
    assert!(matches!(inline(vec![]).content, Content::Math(_)));
}
