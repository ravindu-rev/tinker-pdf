//! Operators grown over the round face, to targets worked out from what stands
//! beside them: MathML Core 3.2.4.3, 3.3.1.1, 3.4.2.2 and 5.3.

use tinker_pdf_css::property::{MathStyle, Spacing, TextDecoration, Visibility};

use super::notations::{digit, operator, painted, rules, set, small};
use super::*;
use crate::limits::MAX_MATH_ASSEMBLY_GLYPHS;
use crate::MathRun;

/// An operator with no spaces round it and these attributes besides.
fn stated(attributes: &[(&str, &str)], text: &str) -> MathNode {
    let mut all = vec![("lspace", "0px"), ("rspace", "0px")];
    all.extend(attributes);
    token("mo", &all, text)
}

/// Something as tall and as deep as it says, and no wider than nought.
fn strut(height: f64, depth: f64) -> MathNode {
    let (height, depth) = (format!("{height}px"), format!("{depth}px"));
    token("mspace", &[("height", &height), ("depth", &depth)], "")
}

fn row(kids: Vec<MathNode>) -> MathNode {
    group("mrow", &[], kids)
}

/// A glyph of a run, `None` for a character that is set as text is, its left
/// edge, and how far its baseline is above the formula's.
type Placed = (Option<MathGlyph>, f64, f64);

fn own(x: f64, up: f64) -> Placed {
    (None, x, up)
}

/// One of [`GLYPHS`], whichever character it is drawn for.
fn glyph(id: u16, x: f64, up: f64) -> Placed {
    (Some(MathGlyph::Glyph { of: ' ', id }), x, up)
}

fn same_glyph(a: Option<MathGlyph>, b: Option<MathGlyph>) -> bool {
    match (a, b) {
        (Some(MathGlyph::Glyph { id: a, .. }), Some(MathGlyph::Glyph { id: b, .. })) => a == b,
        (a, b) => a == b,
    }
}

/// The parts of the tall assembly with this many bars, each a foot over the
/// last, the first's foot `down` below the baseline.
fn tall(bars: usize, overlap: f64, x: f64, down: f64) -> Vec<Placed> {
    let mut parts = vec![(4, 10.0, 2.0)];
    parts.extend(std::iter::repeat_n((5, 8.0, 2.0), bars));
    parts.push((6, 10.0, 1.0));
    let mut foot = -down;
    let mut out = Vec::new();
    for (id, measure, descent) in parts {
        out.push(glyph(id, x, foot + descent));
        foot += measure - overlap;
    }
    out
}

/// What draws each of the formula's characters, its baseline `base` down the
/// page.
fn drawn(layout: &Layout, base: f64) -> Vec<(&str, Vec<Placed>)> {
    let of = |run: &'_ TextRun| match &run.math {
        Some(MathRun::Text) => vec![own(run.x, base - run.y)],
        Some(MathRun::Grown { parts, .. }) => parts
            .iter()
            .map(|part| (Some(part.glyph), run.x + part.x, base - run.y - part.y))
            .collect(),
        other => panic!("{other:?} has no characters"),
    };
    let runs = layout.pages[0].runs.iter();
    runs.filter(|run| !run.text.is_empty())
        .map(|run| (run.text.as_str(), of(run)))
        .collect()
}

/// `node` alone, its box `width` wide, `ascent` over its baseline and `descent`
/// under it, and its characters drawn so.
#[track_caller]
fn assert_drawn(
    node: MathNode,
    (width, ascent, descent): (f64, f64, f64),
    expected: &[(&str, Vec<Placed>)],
) -> Layout {
    let tree = inline(vec![painted(node)]);
    let shown = laid(&tree);
    assert_eq!(shown.text(), tree.source_text(), "each character once");
    assert_boxes(&shown, &[(0.0, 0.0, width, ascent + descent)]);
    let found = drawn(&shown, ascent);
    let same = found.len() == expected.len()
        && found.iter().zip(expected).all(|(a, b)| {
            let same = |(a, b): (&Placed, &Placed)| {
                same_glyph(a.0, b.0) && near(a.1, b.1) && near(a.2, b.2)
            };
            a.0 == b.0 && a.1.len() == b.1.len() && a.1.iter().zip(&b.1).all(same)
        });
    assert!(same, "found {found:?}\nexpected {expected:?}");
    shown
}

/// 3.3.1.1 and 3.2.4.3: a fence covers the ink of its row, as far over the axis
/// as under it, with the first of its glyphs that is tall enough, and then with
/// its parts; and its middle is put where the target's is.
#[test]
fn a_fence_grows_to_its_row() {
    let fenced = |height, depth| row(vec![operator("("), strut(height, depth), operator(")")]);
    // Four over the axis and four under it is less than the glyph is, which is
    // even about it already.
    let shown = assert_drawn(
        fenced(8.0, 0.0),
        (36.0, 13.0, 5.0),
        &[("(", vec![own(0.0, 0.0)]), (")", vec![own(18.0, 0.0)])],
    );
    assert_eq!(shown.warnings, Vec::new());
    // Eleven over and eleven under: the next glyph is 24 tall with its middle
    // at five, one more than the axis.
    for (height, depth) in [(15.0, 3.0), (16.0, 0.0), (3.0, 8.0)] {
        assert_drawn(
            fenced(height, depth),
            (41.0, 16.0, 8.0),
            &[
                ("(", vec![glyph(2, 0.0, -1.0)]),
                (")", vec![glyph(7, 20.0, -1.0)]),
            ],
        );
    }
    // Half a pixel past it, one has another and the other stops there.
    assert_drawn(
        fenced(16.5, 0.0),
        (43.0, 19.0, 11.0),
        &[
            ("(", vec![glyph(3, 0.0, -1.0)]),
            (")", vec![glyph(7, 22.0, -1.0)]),
        ],
    );
    // Twenty-six each way is 52. With five bars the parts overlapped by their
    // least are 54 tall, which is brought back over six joints.
    let shown = assert_drawn(
        fenced(30.0, 10.0),
        (40.0, 30.0, 22.0),
        &[
            ("(", tall(5, 8.0 / 6.0, 0.0, 22.0)),
            (")", vec![glyph(7, 19.0, -1.0)]),
        ],
    );
    let Some(MathRun::Grown {
        parts,
        ascent,
        descent,
    }) = &shown.pages[0].runs[0].math
    else {
        panic!("the fence has grown")
    };
    let own = |part: &crate::MathPart| matches!(part.glyph, MathGlyph::Glyph { of: '(', .. });
    assert!(parts.iter().all(own), "of the face that has the fence");
    assert!(near(*ascent, 52.0) && *descent == 0.0, "from its own foot");
}

/// `symmetric`, `minsize` and `maxsize`, each a length or a share of the
/// glyph's own height, and none of them a target below nought.
#[test]
fn an_operator_is_as_large_as_its_attributes_let_it_be() {
    let beside = |attributes: &[(&str, &str)], height, depth| {
        row(vec![stated(attributes, "("), strut(height, depth)])
    };
    let assert_fence = |node: MathNode, size: (f64, f64, f64), parts: Vec<Placed>| {
        assert_drawn(node, size, &[("(", parts)]);
    };
    // Not about the axis: forty, over four joints of the least there may be.
    assert_fence(
        beside(&[("symmetric", "false")], 30.0, 10.0),
        (19.0, 30.0, 10.0),
        tall(3, 1.0, 0.0, 10.0),
    );
    // Two ems, or twice its own eighteen, sixteen each way in the proportion
    // the target was about the axis in.
    for least in ["2em", "200%", "36px"] {
        assert_fence(
            beside(&[("minsize", least)], 8.0, 0.0),
            (19.0, 22.0, 14.0),
            tall(3, 2.0, 0.0, 14.0),
        );
    }
    // Twelve over it and twelve under of the 26.
    for most in ["24px", "1.3333333333333333em", "133.33333333333333%"] {
        assert_fence(
            beside(&[("maxsize", most)], 30.0, 10.0),
            (20.0, 30.0, 10.0),
            vec![glyph(2, 0.0, -1.0)],
        );
    }
    // A greatest size under the least is the least.
    assert_fence(
        beside(&[("minsize", "30px"), ("maxsize", "10px")], 14.0, 6.0),
        (22.0, 19.0, 11.0),
        vec![glyph(3, 0.0, -1.0)],
    );
    // With no least size the glyph is still its own size, and is put about the
    // middle of what it was asked for: one over the axis, in proportion.
    assert_fence(
        beside(&[("minsize", "-3px"), ("symmetric", "false")], 10.0, 0.0),
        (18.0, 14.0, 4.0),
        vec![own(0.0, 1.0)],
    );
    // Beside nothing at all it is about the axis at its least size.
    assert_fence(
        beside(&[("minsize", "24px"), ("symmetric", "false")], 0.0, 0.0),
        (20.0, 16.0, 8.0),
        vec![glyph(2, 0.0, -1.0)],
    );
}

/// An operator that does not stretch, or that its face says does not grow, is
/// the text it is; and so is one of more than a character.
#[test]
fn an_operator_that_cannot_grow_is_its_text() {
    for node in [
        stated(&[("stretchy", "false")], "("),
        operator("{"),
        operator("|a"),
    ] {
        let shown = laid(&inline(vec![node, strut(30.0, 10.0)]));
        assert_eq!(shown.pages[0].runs[0].math, Some(MathRun::Text));
        assert!(near(shown.pages[0].runs[0].y, 30.0), "on the baseline");
    }
}

/// Fences with nothing between them are as tall as the tallest of them is when
/// asked to cover nothing.
#[test]
fn fences_alone_stretch_to_one_another() {
    let pair = row(vec![stated(&[("minsize", "30px")], "("), operator("(")]);
    assert_drawn(
        pair,
        (44.0, 19.0, 11.0),
        &[
            ("(", vec![glyph(3, 0.0, -1.0)]),
            ("(", vec![glyph(3, 22.0, -1.0)]),
        ],
    );
}

/// What a row asks of an operator is asked of it however it is wrapped, and
/// what wraps it stands about the glyph it became.
#[test]
fn an_embellished_operator_grows_within_what_embellishes_it() {
    let fence = || tall(5, 8.0 / 6.0, 0.0, 22.0);
    let scripted = set(false, "msup", &[], vec![operator("("), small("1")]);
    // A superscript's baseline is no more than six under the top of its base.
    assert_drawn(
        row(vec![scripted, strut(30.0, 10.0)]),
        (19.0 + 9.0 + 1.0, 24.0 + 6.3, 22.0),
        &[("(", fence()), ("1", vec![own(19.0, 24.0)])],
    );
    // Through rows, one padded, and as a numerator, whose fraction is then as
    // tall as it is.
    let padded = group("mpadded", &[("lspace", "3px")], vec![operator("(")]);
    let wrapped = row(vec![token("mspace", &[("width", "2px")], ""), padded]);
    let shifted: Vec<Placed> = fence()
        .into_iter()
        .map(|(id, x, up)| (id, x + 5.0, up))
        .collect();
    assert_drawn(
        row(vec![wrapped, strut(30.0, 10.0)]),
        (21.0, 30.0, 22.0),
        &[("(", shifted)],
    );
    let over = set(false, "mfrac", &[], vec![operator("("), small("1")]);
    let shown = laid(&inline(vec![over, strut(30.0, 10.0)]));
    // The bar is its fraction's, and so first.
    assert!(near(rules(&shown)[0].2, 19.0), "the bar is as wide as it");
    let Some(MathRun::Grown { parts, .. }) = &shown.pages[0].runs[1].math else {
        panic!("the numerator has grown")
    };
    assert_eq!(parts.len(), 7);
}

/// 3.4.2.2: an operator over, under or between is as long as the widest of the
/// rest, and what it reaches past that is centred over them.
#[test]
fn an_arrow_grows_along_the_line() {
    let (arrow, brace) = ("\u{2192}", "\u{23DE}");
    let wide = |width: &str| token("mspace", &[("width", width)], "");
    let digits = |text: &str| token("mn", &[], text);
    let stack = |name: &str, kids: Vec<MathNode>| set(true, name, &[], kids);
    // Its shafts stand end to end, since a shaft's left end has nothing to
    // overlap, and the last goes under the head by no more than they do.
    let shafts = |count: usize, x: f64, up: f64| {
        let mut parts: Vec<Placed> = (0..count)
            .map(|at| glyph(11, x + 8.0 * at as f64, up))
            .collect();
        parts.push(glyph(12, x + 8.0 * count as f64, up));
        parts
    };
    // Its own eighteen reach fourteen, and are three over the base.
    assert_drawn(
        stack("mover", vec![wide("14px"), operator(arrow)]),
        (18.0, 1.2 + 7.2 + 1.0, 0.0),
        &[(arrow, vec![own(0.0, 3.0 - 1.8)])],
    );
    // Six shafts and the head for 54.
    assert_drawn(
        stack("mover", vec![digits("222"), operator(arrow)]),
        (58.0, 14.6 + 7.0 + 1.0, 0.0),
        &[
            ("222", vec![own(2.0, 0.0)]),
            (arrow, shafts(6, 0.0, 12.6 + 3.0 - 1.0)),
        ],
    );
    // Between two, it is as long as the wider and they are its limits.
    assert_drawn(
        stack(
            "munderover",
            vec![operator(arrow), small("12345"), small("3")],
        ),
        (50.0, 7.0 + 4.0 + 6.3, -1.0 + 15.0),
        &[
            (arrow, shafts(5, 0.0, 0.0)),
            ("12345", vec![own(2.5, -14.0)]),
            ("3", vec![own(20.5, 11.0)]),
        ],
    );
    // One that has sizes and no parts stops at the last of them.
    for (base, width, x) in [("24px", 30.0, 0.0), ("54px", 54.0, 12.0)] {
        assert_drawn(
            stack("mover", vec![wide(base), operator(brace)]),
            (width, 3.0 + 4.0 + 1.0, 0.0),
            &[(brace, vec![glyph(32, x, 3.0)])],
        );
    }
    // Asked of a stack, the width is asked of its base; what else in it
    // stretches does to the rest of it, which here is itself.
    for (text, under, asc, x) in [
        ("1", small("1"), 6.3, 24.5),
        (brace, operator(brace), 9.0, 20.0),
    ] {
        let inner = stack("munder", vec![operator(arrow), under]);
        assert!(-1.0 + 2.5 + asc < 14.0, "the shift is more than the gap");
        assert_drawn(
            stack("mover", vec![inner, digits("222")]),
            (58.0, 7.0 + 4.0 + 12.6, 14.0),
            &[
                (arrow, shafts(6, 0.0, 0.0)),
                (text, vec![own(x, -14.0)]),
                ("222", vec![own(2.0, 11.0)]),
            ],
        );
    }
}

/// `largeop` in a displayed formula: the first size as tall as the face asks,
/// or else the largest there is; and no size at all where it is not displayed.
#[test]
fn a_large_operator_is_drawn_at_its_display_size() {
    let shown = |display: bool, node: MathNode| {
        let mut node = node;
        node.style.math_style = if display {
            MathStyle::Normal
        } else {
            MathStyle::Compact
        };
        node
    };
    let sum = "\u{2211}";
    let integral = "\u{222B}";
    assert_drawn(
        shown(true, operator(sum)),
        (24.0, 17.0, 8.0),
        &[(sum, vec![glyph(21, 0.0, 0.0)])],
    );
    assert_drawn(
        shown(true, operator(integral)),
        (20.0, 15.0, 8.0),
        &[(integral, vec![glyph(23, 0.0, 0.0)])],
    );
    for node in [
        shown(false, operator(sum)),
        shown(true, stated(&[("largeop", "false")], sum)),
    ] {
        assert_drawn(node, (18.0, 14.4, 5.4), &[(sum, vec![own(0.0, 0.0)])]);
    }
    // One its face has no larger size of, by its word or by its silence.
    for text in ["{", "["] {
        let node = shown(
            true,
            stated(&[("largeop", "true"), ("stretchy", "false")], text),
        );
        assert_drawn(node, (18.0, 9.0, 0.0), &[(text, vec![own(0.0, 0.0)])]);
    }
    // Its scripts are set by the glyph it is: six in for its lean, and its own
    // foot and top.
    let scripted = |name: &str| {
        let mut style = style();
        style.math_style = MathStyle::Normal;
        styled(
            style,
            name,
            &[],
            vec![shown(true, operator(integral)), small("1"), small("3")],
        )
    };
    assert_drawn(
        scripted("msubsup"),
        (20.0 + 9.0 + 1.0, 15.0 - 6.0 + 6.3, 8.0 + 2.0),
        &[
            (integral, vec![glyph(23, 0.0, 0.0)]),
            ("1", vec![own(14.0, -10.0)]),
            ("3", vec![own(20.0, 9.0)]),
        ],
    );
    assert_drawn(
        scripted("munderover"),
        (20.0, 15.0 + 3.0 + 6.3, 8.0 + 14.0),
        &[
            (integral, vec![glyph(23, 0.0, 0.0)]),
            ("1", vec![own(10.0 - 3.0 - 4.5, -22.0)]),
            ("3", vec![own(10.0 + 3.0 - 4.5, 18.0)]),
        ],
    );
}

/// 3.3.3.2: a radical's sign covers what is under its bar, the gap and the bar
/// itself; and a square root is a row for the fences in it.
#[test]
fn a_radical_grows_to_cover_its_base() {
    let root = |kids: Vec<MathNode>| set(false, "msqrt", &[], kids);
    let sign = "\u{221A}";
    // Twenty-two and six and the two the bar takes: the thirty of the next
    // size, hung from the bar.
    let shown = assert_drawn(
        root(vec![strut(22.0, 6.0)]),
        (20.0, 24.0 + 1.25, 6.0),
        &[(sign, vec![glyph(31, 0.0, 24.0 - 28.0)])],
    );
    assert_eq!(rules(&shown), [], "nothing under the bar is wide");
    // Thirty-eight, which takes three bars and is six deep.
    assert_drawn(
        root(vec![strut(30.0, 6.0), digit("2")]),
        (19.0 + 18.0, 32.0 + 1.25, 6.0),
        &[(sign, tall(3, 1.5, 0.0, 6.0)), ("2", vec![own(19.0, 0.0)])],
    );
    // A fence in it covers the rest of what is.
    assert_drawn(
        root(vec![operator("("), strut(15.0, 3.0)]),
        (20.0 + 20.0, 16.0 + 2.0 + 1.25, 28.0 - 16.0 - 2.0 + 2.0),
        &[
            (sign, vec![glyph(31, 0.0, 18.0 - 28.0)]),
            ("(", vec![glyph(2, 20.0, -1.0)]),
        ],
    );
    // An index stands in the crook of the sign as large as it is.
    let indexed = set(false, "mroot", &[], vec![strut(22.0, 6.0), small("3")]);
    let up = 0.6 * (25.25 + 6.0) - 6.0;
    assert_drawn(
        indexed,
        (6.0 + 20.0, 25.25, 6.0),
        &[
            (sign, vec![glyph(31, 6.0, -4.0)]),
            ("3", vec![own(5.0, up)]),
        ],
    );
}

/// UAX #9's L4: an operator in a row read from the right is drawn as its mirror
/// image, whatever its size, and is still the character it was written as.
#[test]
fn an_operator_faces_the_way_its_row_reads() {
    let rtl = |mut node: MathNode| {
        node.style.direction = Direction::Rtl;
        node
    };
    let beside = |height, depth| rtl(row(vec![rtl(operator("(")), strut(height, depth)]));
    let other = || vec![(Some(MathGlyph::Char(')')), 0.0, 0.0)];
    let grown = assert_drawn(
        beside(15.0, 3.0),
        (21.0, 16.0, 8.0),
        &[("(", vec![glyph(7, 0.0, -1.0)])],
    );
    let Some(MathRun::Grown { parts, .. }) = &grown.pages[0].runs[0].math else {
        panic!("the fence has grown")
    };
    assert_eq!(parts[0].glyph, MathGlyph::Glyph { of: ')', id: 7 });
    let unstretched = rtl(stated(&[("stretchy", "false")], "("));
    for node in [beside(8.0, 0.0), unstretched] {
        assert_drawn(node, (18.0, 13.0, 5.0), &[("(", other())]);
    }
    // One whose mirror image is no character, but a glyph its face has.
    assert_drawn(
        rtl(operator("\u{2211}")),
        (17.0, 16.0, 6.0),
        &[("\u{2211}", vec![glyph(33, 0.0, 0.0)])],
    );
    // And one that has none is itself.
    let plain = laid(&inline(vec![rtl(operator("{"))]));
    assert_eq!(plain.pages[0].runs[0].math, Some(MathRun::Text));
}

/// A face with no word on growing: B.4's characters end to end, or the glyph
/// drawn larger, whichever is nearer the size of the text, and exactly what was
/// asked for either way.
#[test]
fn a_face_that_says_nothing_is_built_from_characters() {
    let beside = |text: &str, height, depth| {
        laid(&inline(vec![painted(row(vec![
            operator(text),
            strut(height, depth),
        ]))]))
    };
    // Six tiles of nine for the 52: 54, set a little smaller.
    let shown = beside("[", 30.0, 10.0);
    let run = &shown.pages[0].runs[0];
    let scale = 52.0 / 54.0;
    assert!(near(run.font_size, 18.0 * scale), "{}", run.font_size);
    let Some(MathRun::Grown { parts, ascent, .. }) = &run.math else {
        panic!("built from its pieces")
    };
    let pieces: Vec<MathGlyph> = parts.iter().map(|part| part.glyph).collect();
    let mut expected = vec![MathGlyph::Char('\u{23A2}'); 6];
    expected[0] = MathGlyph::Char('\u{23A3}');
    expected[5] = MathGlyph::Char('\u{23A1}');
    assert_eq!(pieces, expected);
    for (at, part) in parts.iter().enumerate() {
        assert!(near(part.y, -9.0 * scale * at as f64), "{part:?}");
    }
    assert!(near(*ascent, 52.0) && near(run.y, 30.0 + 22.0));
    assert_boxes(&shown, &[(0.0, 0.0, 18.0 * scale, 52.0)]);

    // For twelve its own glyph is a third larger and two tiles half as large
    // again as they should be; and what has no tiles is drawn larger for any.
    for (text, height, depth, target) in [
        ("[", 10.0, 2.0, 12.0),
        ("[", 4.0, 0.0, 9.0),
        ("\u{27E8}", 30.0, 10.0, 52.0),
    ] {
        let shown = beside(text, height, depth);
        let run = &shown.pages[0].runs[0];
        assert_eq!((run.text.as_str(), &run.math), (text, &Some(MathRun::Text)));
        assert!(near(run.font_size, 2.0 * target), "{}", run.font_size);
        // All of it above its own baseline, and even about the axis.
        let base = (target / 2.0 + 4.0).max(height);
        assert!(near(run.y, base + target / 2.0 - 4.0), "{run:?}");
    }

    // Along the line only its tiles serve, since a glyph that is wider is
    // taller as well.
    let over = |text: &str| {
        let base = token("mspace", &[("width", "50px")], "");
        laid(&inline(vec![set(
            true,
            "mover",
            &[],
            vec![base, operator(text)],
        )]))
    };
    let shown = over("\u{2190}");
    let run = &shown.pages[0].runs[0];
    assert!(near(run.width, 50.0) && near(run.font_size, 18.0 * 50.0 / 54.0));
    let Some(MathRun::Grown { parts, .. }) = &run.math else {
        panic!("built from its pieces")
    };
    let pieces: Vec<MathGlyph> = parts.iter().map(|part| part.glyph).collect();
    let line = MathGlyph::Char('\u{23AF}');
    assert_eq!(pieces, [MathGlyph::Char('\u{2190}'), line, line]);
    let run = &over("\u{21D0}").pages[0].runs[0];
    assert_eq!((run.font_size, &run.math), (18.0, &Some(MathRun::Text)));
}

/// A target past what the cap on an assembly's glyphs can reach is stopped
/// short of and counted, once, and each glyph is charged as a box is.
#[test]
fn an_operator_is_built_from_no_more_than_so_many_glyphs() {
    let tree = |height: f64| inline(vec![operator("("), strut(height, 0.0), digit("2")]);
    let boxes = |tree: &BoxNode, limits: &Limits| {
        let mut budget = Budget::new(limits);
        let options = Options::new(400.0, 600.0);
        layout_with(tree, &Face, &options, limits, &mut budget).map(|shown| (shown, budget.boxes()))
    };
    let (_, few) = boxes(&tree(8.0), &Limits::DEFAULT).expect("lays out");
    let (shown, many) = boxes(&tree(1e6), &Limits::DEFAULT).expect("lays out");
    let runs: Vec<&TextRun> = shown.pages.iter().flat_map(|page| &page.runs).collect();
    let Some(MathRun::Grown { parts, .. }) = &runs[0].math else {
        panic!("the fence has grown")
    };
    assert_eq!(parts.len(), MAX_MATH_ASSEMBLY_GLYPHS);
    assert!(shown.warnings.contains(&(Warning::OperatorPartsCapped, 1)));
    assert_eq!(many - few, MAX_MATH_ASSEMBLY_GLYPHS);
    let limits = Limits {
        max_boxes: many - 1,
        ..Limits::DEFAULT
    };
    assert!(boxes(&tree(1e6), &limits).is_err());
}

/// What has grown is hidden with its element, and no line is drawn by its
/// baseline, which is not the formula's.
#[test]
fn a_grown_operator_is_drawn_as_its_element_is() {
    let mut fence = operator("(");
    fence.style.visibility = Visibility::Hidden;
    fence.style.letter_spacing = Spacing::Px(3.0);
    fence.style.text_decoration = TextDecoration::Underline;
    let tree = inline(vec![fence.with_anchor(5), strut(15.0, 3.0)]);
    let run = &laid(&tree).pages[0].runs[0];
    assert!(!run.painted);
    assert_eq!((run.anchor, run.letter_spacing), (Some(5), 0.0));
    assert_eq!(run.decoration, TextDecoration::None);
    assert!(near(run.width, 20.0));
}
