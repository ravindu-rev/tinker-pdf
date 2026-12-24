//! `css-cascade-5` §6.1's sorting order, a fixture per criterion, and §7.2's
//! inheritance against the quadratic alternative.
//!
//! # The counted injection: `CascadeKey`'s field order **is** the algorithm
//!
//! `Ord` is derived on `cascade::CascadeKey`, so moving a field moves a
//! criterion, and the edit a reader is most likely to make is the tidy one: put
//! `layer` next to `specificity`, because the two look related. It was made —
//! `layer` moved from between `attached` and `specificity` to after
//! `specificity` — and **8 of the 25 assertions in the layer fixtures below
//! fired**, in five of their seven tests.
//!
//! The seventeen that did not are why the number recorded is assertions rather
//! than failing tests: a fixture whose two rules have the **same** specificity
//! cannot tell the two field orders apart at all, and that is what
//! `criterion_four_important_reverses_the_layer_order`,
//! `criterion_four_a_layer_statement_fixes_the_order_before_the_blocks` and the
//! per-origin fixture are made of — they are about the `!important` reversal,
//! first mention, and whose layer table is whose, none of which this injection
//! touches. What the eight say is that every fixture which *is* about the
//! position hands the layered rule the winning specificity and the later source
//! position, so the only thing left that can decide it is where the field sits.

use super::{sheet, tree, Node};
use crate::cascade::{cascade, cascade_from, rank, resolve_lazily, ComputedStyle, Origin};
use crate::property::{
    Color, ColumnCount, Direction, Display, Float, FontStyle, Gap, Inset, LengthPercentage,
    LineHeight, MarginValue, MathShift, MathStyle, MaxSize, MinSize, Position, Side, Size, Spacing,
    TextAlign, UnicodeBidi, VerticalAlign, Visibility, ZIndex,
};
use crate::{Budget, Limits, Refusal, Stylesheet};

/// Cascades one author sheet over a tree.
pub fn styles(source: &str, nodes: &[Node]) -> Vec<ComputedStyle> {
    let parsed = sheet(source);
    let limits = Limits::DEFAULT;
    let mut budget = Budget::new(&limits);
    cascade(&[(Origin::Author, &parsed)], nodes, &limits, &mut budget)
        .expect("the fixture is under every cap")
        .styles
}

/// Cascades several sheets, each at its own origin.
fn styles_from(sheets: &[(Origin, &Stylesheet)], nodes: &[Node]) -> Vec<ComputedStyle> {
    let limits = Limits::DEFAULT;
    let mut budget = Budget::new(&limits);
    cascade(sheets, nodes, &limits, &mut budget)
        .expect("the fixture is under every cap")
        .styles
}

fn one(name: &str) -> Vec<Node> {
    tree(&[(name, None)])
}

fn red() -> Color {
    Color {
        r: 255,
        g: 0,
        b: 0,
        a: 255,
    }
}

fn blue() -> Color {
    Color {
        r: 0,
        g: 0,
        b: 255,
        a: 255,
    }
}

/// §6.1 criterion 1, the ordinary half: author beats user beats UA.
#[test]
fn criterion_one_normal_origins_run_author_user_ua() {
    let ua = sheet("p { color: red }");
    let user = sheet("p { color: blue }");
    let author = sheet("p { color: #00ff00 }");
    let nodes = one("p");
    let green = Color {
        r: 0,
        g: 255,
        b: 0,
        a: 255,
    };
    assert_eq!(
        styles_from(
            &[
                (Origin::UserAgent, &ua),
                (Origin::User, &user),
                (Origin::Author, &author)
            ],
            &nodes
        )[0]
        .color,
        green
    );
    // And with the author's removed, the user's wins over the UA's — which is
    // the half a test that only checked the author would not reach.
    assert_eq!(
        styles_from(&[(Origin::UserAgent, &ua), (Origin::User, &user)], &nodes)[0].color,
        blue()
    );
    // The sheets are given in a deliberately unhelpful order here: origin
    // decides, not the order the caller handed them over in.
    assert_eq!(
        styles_from(
            &[(Origin::Author, &author), (Origin::UserAgent, &ua)],
            &nodes
        )[0]
        .color,
        green
    );
}

/// §6.1 criterion 1, **the reversal**: an `!important` author rule **loses** to
/// an `!important` UA rule.
///
/// This is the clause a first implementation drops, and it is invisible in
/// every ordinary book: the normal case runs author-over-UA and the important
/// case runs UA-over-author, so a build that treated `!important` as extra
/// weight on top of the normal order is right everywhere except here. It is
/// asserted from **both** directions — the important UA winning, and the
/// important author winning once the UA's `!important` is taken away — because
/// one of those alone is also what a build that always prefers the UA does.
#[test]
fn criterion_one_important_reverses_the_origin_order() {
    let nodes = one("p");
    let ua_important = sheet("p { color: red !important }");
    let author_important = sheet("p { color: blue !important }");
    let author_normal = sheet("p { color: blue }");

    assert_eq!(
        styles_from(
            &[
                (Origin::UserAgent, &ua_important),
                (Origin::Author, &author_important)
            ],
            &nodes
        )[0]
        .color,
        red(),
        "important UA beats important author — the reversal"
    );
    assert_eq!(
        styles_from(
            &[
                (Origin::UserAgent, &sheet("p { color: red }")),
                (Origin::Author, &author_important)
            ],
            &nodes
        )[0]
        .color,
        blue(),
        "important author beats normal UA, so this is not 'the UA always wins'"
    );
    assert_eq!(
        styles_from(
            &[
                (Origin::UserAgent, &sheet("p { color: red }")),
                (Origin::Author, &author_normal)
            ],
            &nodes
        )[0]
        .color,
        blue(),
        "normal author beats normal UA, which is the unreversed direction"
    );
    // The user origin sits between them in both halves, and it is the row a
    // three-value implementation drops entirely.
    assert_eq!(
        styles_from(
            &[
                (Origin::User, &sheet("p { color: red !important }")),
                (Origin::Author, &author_important)
            ],
            &nodes
        )[0]
        .color,
        red(),
        "important user beats important author"
    );
    assert_eq!(
        styles_from(
            &[
                (Origin::User, &sheet("p { color: red }")),
                (Origin::Author, &author_normal)
            ],
            &nodes
        )[0]
        .color,
        blue(),
        "normal author beats normal user"
    );
}

/// The ranks themselves, as a table, so the reversal is asserted as an order
/// and not only through six fixtures.
#[test]
fn the_six_reachable_ranks_are_in_the_specifications_order() {
    let ladder = [
        rank(Origin::UserAgent, false),
        rank(Origin::User, false),
        rank(Origin::Author, false),
        rank(Origin::Author, true),
        rank(Origin::User, true),
        rank(Origin::UserAgent, true),
    ];
    for pair in ladder.windows(2) {
        assert!(pair[0] < pair[1], "{ladder:?} is not §6.1's order");
    }
    // The two gaps are deliberate: 4 is animation and 8 is transition, and
    // neither has a source in this engine. Asserting them keeps a later
    // renumbering from quietly closing them up — which is the edit that would
    // move `!important` back the wrong way round.
    assert_eq!(rank(Origin::Author, false), 3);
    assert_eq!(rank(Origin::Author, true), 5);
    assert_eq!(rank(Origin::UserAgent, true), 7);
}

/// §6.1 criterion 3: an element-attached declaration beats every selector at
/// the same origin and importance, however specific.
#[test]
fn criterion_three_an_inline_declaration_beats_every_selector() {
    let mut nodes = one("p");
    nodes[0].id = Some("top".to_string());
    nodes[0].style = Some("color: blue".to_string());
    assert_eq!(styles("#top { color: red }", &nodes)[0].color, blue());
    // And it still loses to an `!important` rule, which is criterion 1 sorting
    // above criterion 3 — the pair that says this is an order and not a
    // special case.
    assert_eq!(
        styles("#top { color: red !important }", &nodes)[0].color,
        red()
    );
    // An `!important` inline declaration wins that back.
    nodes[0].style = Some("color: blue !important".to_string());
    assert_eq!(
        styles("#top { color: red !important }", &nodes)[0].color,
        blue()
    );
}

// ---- §6.1 criterion 4: layers -------------------------------------------
//
// Every fixture here is written so that **the other criteria all point the
// other way**: the rule that must lose is given the higher specificity, or the
// later position, or both. A layered rule that wins on specificity anyway
// proves nothing about the layer.

/// A layered rule **loses to an unlayered one of lower specificity**, which is
/// the sentence criterion 4 exists to make true.
///
/// The unlayered rule here is a type selector written *before* a layered id
/// selector, so it loses on criterion 5 and on criterion 6 and wins on this
/// one. Both twins are asserted: the same pair with neither rule in a layer,
/// and the same pair with **both** in one — because "everything in a layer
/// loses" is a different rule from this one and passes half of it.
#[test]
fn criterion_four_a_layer_loses_to_a_lower_specificity_unlayered_rule() {
    let mut nodes = one("p");
    nodes[0].id = Some("top".to_string());
    assert_eq!(
        styles(
            "p { color: blue } @layer base { #top { color: red } }",
            &nodes
        )[0]
        .color,
        blue(),
        "unlayered styles are §6.4.2's implicit final layer, so they beat every layer"
    );
    assert_eq!(
        styles("p { color: blue } #top { color: red }", &nodes)[0].color,
        red(),
        "with neither in a layer, criterion 5 decides and the id wins"
    );
    assert_eq!(
        styles(
            "@layer base { p { color: blue } #top { color: red } }",
            &nodes
        )[0]
        .color,
        red(),
        "and inside one layer criterion 5 decides again — a layer is not a penalty"
    );
    // Criterion 3 still sorts above criterion 4: a `style=""` attribute beats
    // a layered rule as it beats an unlayered one.
    nodes[0].style = Some("color: #00ff00".to_string());
    assert_eq!(
        styles("@layer base { #top { color: red } }", &nodes)[0].color,
        Color {
            r: 0,
            g: 255,
            b: 0,
            a: 255
        }
    );
}

/// **`!important` reverses the layer order**, and it is the mirror image of the
/// origin reversal one criterion up.
///
/// An important declaration in the **first** layer beats an important one in
/// the last, and an important *unlayered* declaration loses to every layer —
/// the same clause one step further out, and the one a build that reversed only
/// the origins gets exactly backwards. Every claim is asserted in both
/// directions, because "the first layer always wins" passes half of each.
#[test]
fn criterion_four_important_reverses_the_layer_order() {
    let nodes = one("p");
    let normal = "@layer a, b;
         @layer a { p { color: red } }
         @layer b { p { color: blue } }";
    assert_eq!(
        styles(normal, &nodes)[0].color,
        blue(),
        "normally the later layer wins"
    );

    let important = "@layer a, b;
         @layer a { p { color: red !important } }
         @layer b { p { color: blue !important } }";
    assert_eq!(
        styles(important, &nodes)[0].color,
        red(),
        "and with both important the **first** layer wins — the reversal"
    );

    // Only one of them important is criterion 1 deciding, not criterion 4, and
    // it is asserted so that the pair above cannot be passed by a build that
    // sorts important declarations by nothing at all.
    let mixed = "@layer a, b;
         @layer a { p { color: red !important } }
         @layer b { p { color: blue } }";
    assert_eq!(styles(mixed, &nodes)[0].color, red());

    // And the unlayered half of the same reversal.
    assert_eq!(
        styles("p { color: blue } @layer a { p { color: red } }", &nodes)[0].color,
        blue(),
        "normal: unlayered beats every layer"
    );
    assert_eq!(
        styles(
            "p { color: blue !important } @layer a { p { color: red !important } }",
            &nodes
        )[0]
        .color,
        red(),
        "important: unlayered loses to every layer"
    );
}

/// `@layer a, b;` **fixes the order before either block arrives**.
///
/// The two sources below differ by one line — the statement — and give opposite
/// answers, which is what says the statement is read rather than skipped. A
/// build that ordered layers by their blocks passes the second and fails the
/// first, and every stylesheet that declares its order at the top is the shape
/// that finds it.
#[test]
fn criterion_four_a_layer_statement_fixes_the_order_before_the_blocks() {
    let nodes = one("p");
    let declared = "@layer a, b;
         @layer b { p { color: blue } }
         @layer a { p { color: red } }";
    assert_eq!(
        styles(declared, &nodes)[0].color,
        blue(),
        "the statement made `b` the later layer, whatever order the blocks come in"
    );
    let undeclared = "@layer b { p { color: blue } }
         @layer a { p { color: red } }";
    assert_eq!(
        styles(undeclared, &nodes)[0].color,
        red(),
        "without it the blocks declare the order, so `a` is the later layer"
    );
}

/// **A layer re-opened later keeps its first position.**
///
/// The third block below re-opens `a`, is the last rule in the sheet, and is
/// written with an id selector — so it wins on criterion 5 *and* criterion 6.
/// It still loses, because `a` is where its first mention put it. The twin
/// names the third block `c` instead: one character, and the answer flips.
#[test]
fn criterion_four_a_reopened_layer_keeps_its_first_position() {
    let mut nodes = one("p");
    nodes[0].id = Some("top".to_string());
    let reopened = "@layer a { p { color: blue } }
         @layer b { p { color: blue } }
         @layer a { #top { color: red } }";
    assert_eq!(
        styles(reopened, &nodes)[0].color,
        blue(),
        "`a` did not move to the end by being written again"
    );
    let fresh = "@layer a { p { color: blue } }
         @layer b { p { color: blue } }
         @layer c { #top { color: red } }";
    assert_eq!(
        styles(fresh, &nodes)[0].color,
        red(),
        "and a genuinely new layer at the end does win"
    );
}

/// An anonymous layer is **a fresh layer every time and unreachable by name**.
///
/// Three claims and three ways to get it wrong: a build that gave every
/// anonymous block one identity merges the last pair, one that gave it the
/// enclosing name lets `@layer a` reach into it, and one that treated it as
/// unlayered would let it beat every named layer.
#[test]
fn criterion_four_an_anonymous_layer_is_unreachable_by_name() {
    let mut nodes = one("p");
    nodes[0].id = Some("top".to_string());
    assert_eq!(
        styles(
            "@layer { p { color: red } } @layer a { p { color: blue } }",
            &nodes
        )[0]
        .color,
        blue(),
        "the named layer is the later one"
    );
    assert_eq!(
        styles(
            "@layer a { p { color: blue } } @layer { p { color: red } }",
            &nodes
        )[0]
        .color,
        red(),
        "and reversed, the anonymous one is — so they are two layers, not a rule about names"
    );
    assert_eq!(
        styles(
            "@layer { #top { color: red } } @layer { p { color: blue } }",
            &nodes
        )[0]
        .color,
        blue(),
        "two anonymous blocks are two layers: if they were one, the id would decide"
    );
    // And it is unlayered styles, not anonymous layers, that beat every layer.
    assert_eq!(
        styles("p { color: blue } @layer { #top { color: red } }", &nodes)[0].color,
        blue()
    );
}

/// A nested layer **is** its dotted name, and a sub-layer sorts inside its
/// parent rather than where it was written.
///
/// `@layer a { @layer b { … } }` and `@layer a.b { … }` are one layer, so the
/// second re-opens the first and criterion 5 decides between them. And `a.b`
/// stays below `c` however late it is written, because `a` is.
#[test]
fn criterion_four_a_nested_layer_is_its_dotted_name() {
    let mut nodes = one("p");
    nodes[0].id = Some("top".to_string());
    assert_eq!(
        styles(
            "@layer a { @layer b { #top { color: red } } } @layer a.b { p { color: blue } }",
            &nodes
        )[0]
        .color,
        red(),
        "one layer re-opened, so the id wins on criterion 5"
    );
    assert_eq!(
        styles(
            "@layer a { @layer b { #top { color: red } } } @layer a.c { p { color: blue } }",
            &nodes
        )[0]
        .color,
        blue(),
        "and a different sub-layer really is a later layer"
    );
    assert_eq!(
        styles(
            "@layer a, c; @layer c { p { color: blue } } @layer a.b { #top { color: red } }",
            &nodes
        )[0]
        .color,
        blue(),
        "`a.b` sorts inside `a`, which is below `c`, however late it was written"
    );
    // §6.4.2 one level down: a layer's own rules are the implicit final
    // sub-layer of it, exactly as unlayered rules are the implicit final layer
    // of the origin. So `a` beats `a.b` — and a build that walked the tree
    // parent-first would answer the other way round on every nested sheet.
    assert_eq!(
        styles(
            "@layer a { @layer b { #top { color: red } } p { color: blue } }",
            &nodes
        )[0]
        .color,
        blue()
    );
}

/// **Layers are per origin**, and two sheets at one origin share them.
///
/// The first claim is what keeps a book from reordering this engine's own
/// sheet; the second is what makes a layer a property of the origin rather than
/// of the file, which is the whole reason the tree is not built per sheet.
#[test]
fn criterion_four_layers_are_per_origin_and_shared_across_a_sheets_origin() {
    let mut nodes = one("p");
    nodes[0].id = Some("top".to_string());

    // One origin, two sheets: the first orders `a` before `b` and writes `b`;
    // the second writes into `a` with an id selector and still loses. A build
    // with a table per sheet has no number to compare these two with.
    let first = sheet("@layer a, b; @layer b { p { color: blue } }");
    let second = sheet("@layer a { #top { color: red } }");
    assert_eq!(
        styles_from(
            &[(Origin::Author, &first), (Origin::Author, &second)],
            &nodes
        )[0]
        .color,
        blue()
    );
    // The twin: the second sheet writing into `b` instead wins, on order.
    let into_b = sheet("@layer b { #top { color: red } }");
    assert_eq!(
        styles_from(
            &[(Origin::Author, &first), (Origin::Author, &into_b)],
            &nodes
        )[0]
        .color,
        red()
    );

    // **And across origins the name means nothing**, which is asserted with the
    // one fixture that can tell a per-origin table from a global one: the UA
    // sheet mentions `a` first, and the author then declares `b, a`. Per origin
    // the author's order is `b` then `a`, so `a` wins. With one global table the
    // UA's mention would have placed `a` first, `b` would be the later layer,
    // and the answer would flip — the book's own stylesheet reordered by this
    // engine's.
    let ua = sheet("@layer a;");
    let author = sheet("@layer b, a; @layer a { p { color: red } } @layer b { p { color: blue } }");
    assert_eq!(
        styles_from(
            &[(Origin::UserAgent, &ua), (Origin::Author, &author)],
            &nodes
        )[0]
        .color,
        red()
    );
    // The twin: the author alone gives the same answer, so the assertion above
    // is about the UA sheet not interfering rather than about `a` beating `b`.
    assert_eq!(
        styles_from(&[(Origin::Author, &author)], &nodes)[0].color,
        red()
    );
}

/// §6.1 criterion 5: specificity, when origin and attachment tie.
#[test]
fn criterion_five_specificity_decides_a_tie() {
    let mut nodes = one("p");
    nodes[0].classes = vec!["lead".to_string()];
    nodes[0].id = Some("top".to_string());
    // Written weakest-last on purpose, so a build that took the last rule
    // regardless of specificity would fail rather than pass by accident.
    assert_eq!(
        styles("#top { color: red } p { color: blue }", &nodes)[0].color,
        red()
    );
    assert_eq!(
        styles(".lead { color: red } p { color: blue }", &nodes)[0].color,
        red()
    );
    // `:not(.lead)` cannot match, but `:not(.other)` has `.lead`'s specificity
    // — so this pair is decided by order, not by specificity, and a build that
    // gave `:not()` a weight of its own would get it the other way round.
    assert_eq!(
        styles(":not(.other) { color: red } .lead { color: blue }", &nodes)[0].color,
        blue()
    );
}

/// §6.1 criterion 6: order of appearance, when everything else ties — and
/// across sheets, not only within one.
#[test]
fn criterion_six_order_decides_the_last_tie() {
    let nodes = one("p");
    assert_eq!(
        styles("p { color: red } p { color: blue }", &nodes)[0].color,
        blue()
    );
    assert_eq!(
        styles("p { color: blue } p { color: red }", &nodes)[0].color,
        red()
    );
    // Two declarations of one property inside one rule: the later wins, which
    // is the same criterion one level down.
    assert_eq!(
        styles("p { color: red; color: blue }", &nodes)[0].color,
        blue()
    );
    // And across two sheets at the same origin.
    let first = sheet("p { color: red }");
    let second = sheet("p { color: blue }");
    assert_eq!(
        styles_from(
            &[(Origin::Author, &first), (Origin::Author, &second)],
            &nodes
        )[0]
        .color,
        blue()
    );
}

/// §7.2: an inherited property comes from the parent's **computed** value and
/// a non-inherited one goes back to its initial value.
#[test]
fn inheritance_carries_the_computed_value_and_resets_the_rest() {
    let nodes = tree(&[("div", None), ("p", Some(0)), ("em", Some(1))]);
    let styled = styles(
        "div { color: red; margin-top: 5px; font-style: italic; display: block }",
        &nodes,
    );
    assert_eq!(styled[2].color, red(), "colour inherits two levels down");
    assert_eq!(styled[2].font_style, FontStyle::Italic);
    assert_eq!(
        styled[1].margin.top,
        MarginValue::Length(LengthPercentage::Px(0.0)),
        "margin does not inherit"
    );
    assert_eq!(
        styled[1].display,
        Display::Inline,
        "display does not inherit, and its initial value is inline"
    );
    assert_eq!(styled[0].display, Display::Block);
}

/// The single top-down pass and a lazy resolution agree, on a tree deep enough
/// and with enough relative units for them to be able to disagree.
///
/// The lazy one is **quadratic in tree depth** — it recomputes every ancestor
/// for every element, which is what "resolve inheritance on demand" costs once
/// `em` is in play — and that is the whole reason the shipped route is one
/// pass. Its agreeing is what makes the choice a performance decision rather
/// than a correctness one.
#[test]
fn a_lazy_resolution_and_the_single_pass_agree() {
    let mut spec: Vec<(&str, Option<usize>)> = vec![("html", None)];
    for depth in 1..40 {
        spec.push(("div", Some(depth - 1)));
    }
    let nodes = tree(&spec);
    let source = "
        html { font-size: 20px; color: red; line-height: 1.5 }
        div { font-size: 1.1em; margin-top: 0.5em; text-indent: 2rem }
        div div div { color: blue; letter-spacing: normal }
    ";
    let parsed = sheet(source);
    let sheets = [(Origin::Author, &parsed)];
    let single = styles_from(&sheets, &nodes);

    let limits = Limits::DEFAULT;
    for (at, expected) in single.iter().enumerate() {
        let mut budget = Budget::new(&limits);
        let lazy = resolve_lazily(&sheets, &nodes, at, &mut budget).expect("under every cap");
        assert_eq!(&lazy, expected, "element {at}");
    }
    // The font sizes actually compound, so "they agree" is a claim about
    // something rather than about forty copies of the initial value.
    assert!(single[39].font_size > single[0].font_size * 10.0);
}

/// `font-size` is applied before everything that is relative to it, whatever
/// order the cascade sorted the two declarations into.
///
/// A single pass in cascade order resolves `2em` against whatever the parent
/// had whenever `font-size` happens to sort later — right about half the time
/// and silently wrong the rest.
#[test]
fn font_size_is_resolved_before_anything_relative_to_it() {
    let nodes = one("p");
    // `text-indent` is written *first* and at a lower specificity, so it sorts
    // before `font-size` on both criteria a build might use.
    let styled = styles("p { text-indent: 2em } p#x, p { font-size: 40px }", &nodes);
    assert_eq!(styled[0].font_size, 40.0);
    assert_eq!(
        styled[0].text_indent,
        LengthPercentage::Px(80.0),
        "two of this element's ems, not two of its parent's"
    );
}

/// Two `font-size` declarations do not compound: only the winner is applied.
///
/// A cascade that applied every matched declaration in order would resolve
/// `1.5em` and then `2em` against it, and 16px would become 48px instead of
/// 32px — which looks like a font that is merely a bit large.
#[test]
fn only_the_winning_font_size_is_applied() {
    let nodes = one("p");
    assert_eq!(
        styles("p { font-size: 1.5em } p { font-size: 2em }", &nodes)[0].font_size,
        32.0
    );
}

/// A `line-height` **number** inherits as the factor and is re-multiplied by
/// each descendant's own font size; a length inherits already resolved.
#[test]
fn a_line_height_number_inherits_as_a_factor() {
    let nodes = tree(&[("div", None), ("p", Some(0))]);
    let by_number = styles(
        "div { line-height: 1.5; font-size: 10px } p { font-size: 20px }",
        &nodes,
    );
    assert_eq!(by_number[1].line_height, LineHeight::Number(1.5));
    let by_length = styles(
        "div { line-height: 15px; font-size: 10px } p { font-size: 20px }",
        &nodes,
    );
    assert_eq!(by_length[1].line_height, LineHeight::Px(15.0));
    // A percentage computes to a factor of the element that wrote it and then
    // inherits as that length — `css-values-3`'s rule, and the reason the
    // percentage is not kept as one.
    let by_percent = styles("div { line-height: 150%; font-size: 10px }", &nodes);
    assert_eq!(by_percent[0].line_height, LineHeight::Number(1.5));
}

/// `font-weight: bolder` is `css-fonts-4` §2.2's table and not "add 100".
#[test]
fn bolder_and_lighter_follow_the_table() {
    let nodes = tree(&[("div", None), ("p", Some(0))]);
    assert_eq!(
        styles("div { font-weight: 400 } p { font-weight: bolder }", &nodes)[1].font_weight,
        700
    );
    assert_eq!(
        styles("div { font-weight: 700 } p { font-weight: bolder }", &nodes)[1].font_weight,
        900
    );
    assert_eq!(
        styles(
            "div { font-weight: 400 } p { font-weight: lighter }",
            &nodes
        )[1]
        .font_weight,
        100
    );
    assert_eq!(
        styles(
            "div { font-weight: bold } p { font-weight: lighter }",
            &nodes
        )[1]
        .font_weight,
        400
    );
}

/// Every property this build implements reaches a computed style from a
/// stylesheet, which is the end-to-end shape of decision 5's first device.
#[test]
fn every_implemented_property_reaches_the_computed_style() {
    let nodes = one("p");
    let styled = &styles(
        "p {
            color: #112233;
            font-family: Georgia, serif;
            font-size: 20px;
            font-style: italic;
            font-variant: small-caps;
            font-weight: 700;
            line-height: 1.4;
            letter-spacing: 2px;
            word-spacing: 3px;
            text-align: justify;
            text-indent: 1em;
            text-decoration: underline;
            white-space: pre-wrap;
            list-style-type: square;
            visibility: hidden;
            display: inline-block;
            float: right;
            clear: both;
            box-sizing: border-box;
            width: 100px;
            height: 50%;
            margin: 1px 2px 3px 4px;
            padding: 5px;
            border: 2px dashed #445566;
            background-color: #778899;
            page-break-before: always;
            page-break-after: avoid;
            page-break-inside: avoid;
            orphans: 3;
            widows: 4;
            overflow-wrap: break-word;
            line-break: strict;
            word-break: keep-all;
         }",
        &nodes,
    )[0];
    assert_eq!(styled.font_size, 20.0);
    assert_eq!(styled.text_align, TextAlign::Justify);
    assert_eq!(styled.text_indent, LengthPercentage::Px(20.0));
    assert_eq!(styled.visibility, Visibility::Hidden);
    assert_eq!(styled.display, Display::InlineBlock);
    assert_eq!(styled.float, Float::Right);
    assert_eq!(styled.box_sizing, crate::property::BoxSizing::BorderBox);
    assert_eq!(styled.width, Size::Length(LengthPercentage::Px(100.0)));
    assert_eq!(styled.height, Size::Length(LengthPercentage::Percent(50.0)));
    assert_eq!(
        styled.margin.left,
        MarginValue::Length(LengthPercentage::Px(4.0))
    );
    assert_eq!(styled.padding.get(Side::Bottom), LengthPercentage::Px(5.0));
    assert_eq!(styled.border_width.top, 2.0);
    assert_eq!(styled.background_color.r, 0x77);
    assert_eq!(styled.page_break_before, crate::property::PageBreak::Always);
    assert_eq!(styled.page_break_after, crate::property::PageBreak::Avoid);
    assert_eq!(
        styled.page_break_inside,
        crate::property::PageBreakInside::Avoid
    );
    // Three and four rather than two and two: the initial value of both is 2,
    // so a build that ignored the declarations would still answer 2 and a test
    // asserting the initial value would pass without them.
    assert_eq!(styled.orphans, 3);
    assert_eq!(styled.widows, 4);
    assert_eq!(
        styled.overflow_wrap,
        crate::property::OverflowWrap::BreakWord
    );
    assert_eq!(
        styled.line_break,
        crate::property::LineBreakStrictness::Strict
    );
    assert_eq!(styled.word_break, crate::property::WordBreak::KeepAll);
}

/// An `Unsupported` declaration is counted where it **reached an element**,
/// not merely where it was parsed.
///
/// A `float: left` in a rule that matches nothing is not a gap this book
/// noticed, and counting it would inflate the one number the `As built` is
/// judged on.
#[test]
fn the_unsupported_census_counts_elements_reached() {
    let nodes = tree(&[("p", None), ("p", Some(0)), ("p", Some(0))]);
    let parsed = sheet("p { box-shadow: 0 0 2px #000 } span { text-shadow: 1px 1px red }");
    let limits = Limits::DEFAULT;
    let mut budget = Budget::new(&limits);
    let tree_styles = cascade(&[(Origin::Author, &parsed)], &nodes, &limits, &mut budget)
        .expect("under every cap");
    assert_eq!(tree_styles.report.unsupported, vec![("box-shadow", 3)]);
}

/// **An element is one element, however many of its declarations name a
/// property**: a prefixed spelling beside the plain one, a second rule, a
/// `::before` that says it twice of itself.
#[test]
fn the_unsupported_census_counts_an_element_once() {
    let nodes = tree(&[("p", None), ("h1", Some(0))]);
    let parsed = sheet(
        "p, h1 { -webkit-background-clip: text; background-clip: text } \
         h1 { background-clip: padding-box; filter: none } \
         h1::before { content: 'x'; filter: none; filter: blur(2px) }",
    );
    let limits = Limits::DEFAULT;
    let mut budget = Budget::new(&limits);
    let styled = cascade(&[(Origin::Author, &parsed)], &nodes, &limits, &mut budget)
        .expect("under every cap");
    assert_eq!(
        styled.report.unsupported,
        vec![("background-clip", 2), ("filter", 2)],
        "two elements, and an element and its generated box"
    );
}

/// **A clear colour beside a background that is clipped to the text is
/// refused with the clip** (`css-backgrounds-4`, `background-clip: text`):
/// the two ask for one thing, the background through the letters, and text
/// that had the colour alone would be text nobody sees. It has the colour it
/// has without them. Any other colour, and a clear one with no such clip, is
/// what it says.
#[test]
fn clear_text_over_a_background_clipped_to_it_is_refused_with_the_clip() {
    let nodes = tree(&[("div", None), ("p", Some(0))]);
    let clear = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    };
    let colour = |rule: &str| {
        let found = styles(&format!("div {{ color: red }} {rule}"), &nodes);
        found[1].color
    };
    for (rule, expected) in [
        ("p { background-clip: text; color: transparent }", red()),
        ("p { -webkit-background-clip: text; color: #0000 }", red()),
        (
            "p { background: linear-gradient(red, blue) text; color: transparent }",
            red(),
        ),
        (
            "p { color: blue } p { background-clip: border-box, TEXT; color: transparent }",
            blue(),
        ),
        ("p { background-clip: text; color: blue }", blue()),
        ("p { background-clip: text }", red()),
        ("p { color: transparent }", clear),
        (
            "p { background-clip: content-box; color: transparent }",
            clear,
        ),
        // The strongest of them says how it is clipped.
        (
            "p { background-clip: text; background-clip: border-box; color: transparent }",
            clear,
        ),
    ] {
        assert_eq!(colour(rule), expected, "{rule}");
    }
}

/// **`direction` inherits and `unicode-bidi` does not, and a right-to-left
/// element this layout sets left to right is counted against `direction`**
/// (`css-writing-modes-3` §2.1, §2.2).
///
/// An embedding is opened by the box that declares it, so the `span` inside
/// the isolating `div` reads `normal` while it reads `rtl`. The table lays
/// its columns from the left here and the `p` — a definite width, neither
/// margin `auto`, in the right-to-left `div` that is its containing block (the
/// root's is the initial containing block, in the root's direction) — gives
/// up its right margin where CSS 2.2 §10.3.3 gives up its left: two elements.
/// The `div` and the `span` are inline and lose nothing.
#[test]
fn direction_inherits_and_is_counted_where_layout_does_not_turn() {
    let nodes = tree(&[
        ("div", None),
        ("table", Some(0)),
        ("p", Some(0)),
        ("span", Some(2)),
    ]);
    let parsed = sheet(
        "div { direction: rtl; unicode-bidi: isolate } table { display: table } \
         p { display: block; width: 10px }",
    );
    let limits = Limits::DEFAULT;
    let mut budget = Budget::new(&limits);
    let styled = cascade(&[(Origin::Author, &parsed)], &nodes, &limits, &mut budget)
        .expect("under every cap");
    assert_eq!(styled.styles[0].unicode_bidi, UnicodeBidi::Isolate);
    assert_eq!(styled.styles[3].direction, Direction::Rtl, "inherited");
    assert_eq!(
        styled.styles[3].unicode_bidi,
        UnicodeBidi::Normal,
        "not inherited"
    );
    assert_eq!(styled.report.unsupported, vec![("direction", 2)]);
}

/// **`hyphens` is inherited** (`css-text-3` §5.3), so a `<code>` inside a
/// paragraph that says `none` breaks at no soft hyphen either, one inside a
/// paragraph that says `auto` is hyphenated as it is, and its initial value
/// is `manual`.
#[test]
fn hyphens_is_inherited_and_starts_manual() {
    use crate::property::Hyphens;
    let nodes = tree(&[("div", None), ("code", Some(0)), ("p", None)]);
    let styled = styles("div { hyphens: none }", &nodes);
    assert_eq!(styled[1].hyphens, Hyphens::None, "inherited");
    assert_eq!(styled[2].hyphens, Hyphens::Manual, "the initial value");
    let auto = styles("div { hyphens: auto }", &nodes);
    assert_eq!(auto[1].hyphens, Hyphens::Auto, "inherited");
    assert_eq!(auto[2].hyphens, Hyphens::Manual);
}

/// **`image-orientation` is inherited** (`css-images-3` §5.1), and starts at
/// `from-image`.
#[test]
fn image_orientation_is_inherited_and_starts_from_the_image() {
    use crate::property::ImageOrientation;
    let nodes = tree(&[("div", None), ("img", Some(0)), ("img", None)]);
    let styled = styles("div { image-orientation: none }", &nodes);
    assert_eq!(styled[1].image_orientation, ImageOrientation::None);
    assert_eq!(styled[2].image_orientation, ImageOrientation::FromImage);
}

/// **`font-variation-settings` parses, cascades and inherits** (`css-fonts-4`
/// §8.2): each axis once, at the value of its last appearance and where that
/// appearance stands; an element under one inherits its list; `normal`
/// resets to none; and an invalid list is dropped as any invalid declaration
/// is, so the one it would have replaced stands.
#[test]
fn font_variation_settings_parse_cascade_and_inherit() {
    use crate::property::{Declaration, Property, VariationSetting};
    let setting = |tag: &[u8; 4], value: f64| VariationSetting { tag: *tag, value };
    let nodes = tree(&[
        ("div", None),
        ("em", Some(0)),
        ("p", Some(0)),
        ("span", Some(2)),
        ("h1", None),
        ("h2", None),
        ("h3", None),
    ]);
    let styled = styles(
        "div { font-variation-settings: \"wght\" 650, \"wdth\" 87.5, \"wght\" 300, 'XHGT' -0.25 }
         p { font-variation-settings: normal }
         h1 { font-variation-settings: \"opsz\" 12 }
         h1 { font-variation-settings: \"opsz\" }
         h2 { font-variation-settings: \"wght\" 400; font-variation-settings: \"wgh\" 1 }
         h3 { font-variation-settings: \"slnt\" -12, \"GRAD\" 0 }
         h3 { font-variation-settings: \"slnt\" 1em }",
        &nodes,
    );
    assert_eq!(
        styled[0].font_variation_settings,
        vec![
            setting(b"wdth", 87.5),
            setting(b"wght", 300.0),
            setting(b"XHGT", -0.25)
        ],
        "each axis once, the last value winning, where it last appears"
    );
    assert_eq!(
        styled[1].font_variation_settings, styled[0].font_variation_settings,
        "inherited"
    );
    assert!(styled[2].font_variation_settings.is_empty(), "normal");
    assert!(
        styled[3].font_variation_settings.is_empty(),
        "normal, inherited"
    );
    assert_eq!(
        styled[4].font_variation_settings,
        vec![setting(b"opsz", 12.0)],
        "a tag with no number is invalid, so the rule before it stands"
    );
    assert_eq!(
        styled[5].font_variation_settings,
        vec![setting(b"wght", 400.0)],
        "a three-character tag is invalid"
    );
    assert_eq!(
        styled[6].font_variation_settings,
        vec![setting(b"slnt", -12.0), setting(b"GRAD", 0.0)],
        "a dimension is not a number"
    );
    assert!(
        styles("p { color: red }", &one("p"))[0]
            .font_variation_settings
            .is_empty(),
        "the initial value is normal"
    );

    // Each shape outside §8.2's grammar is invalid, not this build's gap,
    // and the declaration after it survives.
    for value in [
        "\"wght\"",
        "\"wght\" 1, ",
        ", \"wght\" 1",
        "normal, \"wght\" 1",
        "\"wght\" 1 2",
        "wght 1",
        "\"wght\" 50%",
        "\"wght\" 1px",
        "\"wght\" calc(1)",
        "\"wghts\" 1",
        "\"\u{e9}tir\" 1",
        "1 \"wght\"",
        "none",
    ] {
        let parsed = sheet(&format!(
            "p {{ font-variation-settings: {value}; float: left }}"
        ));
        let declarations = &parsed.rules[0].declarations;
        assert_eq!(declarations.len(), 1, "`{value}` is dropped");
        assert!(
            matches!(
                declarations[0].declaration,
                Declaration::Known(Property::Float(_))
            ),
            "`{value}`: {:?}",
            declarations[0].declaration
        );
        assert!(
            parsed.report.unsupported.is_empty(),
            "`{value}` is not counted"
        );
    }
    // Case does not matter to `normal`, and a tag is a string either way it
    // is quoted.
    let parsed =
        sheet("p { font-variation-settings: NORMAL } q { font-variation-settings: 'wght' 1 }");
    assert_eq!(
        parsed.rules[0].declarations[0].declaration,
        Declaration::Known(Property::FontVariationSettings(Vec::new()))
    );
    assert_eq!(
        parsed.rules[1].declarations[0].declaration,
        Declaration::Known(Property::FontVariationSettings(vec![setting(b"wght", 1.0)]))
    );
    // §7.1's keywords default it like any inherited property.
    let nodes = tree(&[("div", None), ("p", Some(0))]);
    let styled = styles(
        "div { font-variation-settings: \"wght\" 700 } p { font-variation-settings: initial }",
        &nodes,
    );
    assert!(styled[1].font_variation_settings.is_empty(), "initial");
    let styled = styles(
        "div { font-variation-settings: \"wght\" 700 } p { font-variation-settings: unset }",
        &nodes,
    );
    assert_eq!(
        styled[1].font_variation_settings,
        vec![setting(b"wght", 700.0)],
        "unset inherits an inherited property"
    );
}

/// **`font-optical-sizing` is `auto` unless an element, or one it inherits
/// from, says `none`** (`css-fonts-4` §8.1), and any other word is refused by
/// value as keyword properties are.
#[test]
fn font_optical_sizing_is_auto_unless_none() {
    use crate::property::FontOpticalSizing;
    let nodes = tree(&[
        ("div", None),
        ("em", Some(0)),
        ("p", None),
        ("span", Some(2)),
        ("h1", None),
    ]);
    let styled = styles(
        "div { font-optical-sizing: none } span { font-optical-sizing: AUTO } \
         h1 { font-optical-sizing: none; font-optical-sizing: sideways }",
        &nodes,
    );
    assert_eq!(styled[0].font_optical_sizing, FontOpticalSizing::None);
    assert_eq!(
        styled[1].font_optical_sizing,
        FontOpticalSizing::None,
        "inherited"
    );
    assert_eq!(
        styled[2].font_optical_sizing,
        FontOpticalSizing::Auto,
        "the initial value"
    );
    assert_eq!(styled[3].font_optical_sizing, FontOpticalSizing::Auto);
    assert_eq!(
        styled[4].font_optical_sizing,
        FontOpticalSizing::None,
        "a word outside the two is refused, and the declaration before it stands"
    );
    let parsed = sheet("p { font-optical-sizing: sideways }");
    let limits = Limits::DEFAULT;
    let mut budget = Budget::new(&limits);
    let report = cascade(
        &[(Origin::Author, &parsed)],
        &one("p"),
        &limits,
        &mut budget,
    )
    .expect("under every cap")
    .report;
    assert_eq!(report.unsupported, vec![("font-optical-sizing", 1)]);
}

/// **`text-justify` cascades as `docs/design/shaping.md`'s *Justification*
/// reads it** (`css-text-3` §6.4): inherited, initial `auto`, defaulted like
/// any inherited property; `inter-character` and `distribute`, which
/// computes to it, replace what came before as any value does, and a word
/// the grammar does not have leaves the value it would have replaced and is
/// counted by element.
#[test]
fn text_justify_cascades_as_the_design_reads() {
    use crate::property::TextJustify;
    let nodes = tree(&[
        ("div", None),
        ("em", Some(0)),
        ("p", Some(0)),
        ("span", Some(2)),
        ("h1", None),
        ("h2", None),
        ("q", Some(5)),
    ]);
    let parsed = sheet(
        "div { text-justify: none } p { text-justify: inter-word }          h1 { text-justify: inter-character } h2 { text-justify: none }          h2 { text-justify: distribute } q { text-justify: kashida }",
    );
    let limits = Limits::DEFAULT;
    let mut budget = Budget::new(&limits);
    let cascaded = cascade(&[(Origin::Author, &parsed)], &nodes, &limits, &mut budget)
        .expect("under every cap");
    let styled = &cascaded.styles;
    assert_eq!(styled[0].text_justify, TextJustify::None);
    assert_eq!(styled[1].text_justify, TextJustify::None, "inherited");
    assert_eq!(styled[2].text_justify, TextJustify::InterWord);
    assert_eq!(styled[3].text_justify, TextJustify::InterWord, "inherited");
    assert_eq!(styled[4].text_justify, TextJustify::InterCharacter);
    assert_eq!(
        styled[5].text_justify,
        TextJustify::InterCharacter,
        "distribute, after the none before it"
    );
    assert_eq!(
        styled[6].text_justify,
        TextJustify::InterCharacter,
        "refused, so the inherited value stands"
    );
    // The refused declaration reached its element.
    assert_eq!(cascaded.report.unsupported, vec![("text-justify", 1)]);
    let styled = styles("q { text-justify: initial }", &nodes);
    assert_eq!(styled[6].text_justify, TextJustify::Auto, "initial");
    // `unset` inherits it, and `inherit` takes the parent's.
    let nodes = tree(&[("div", None), ("p", Some(0))]);
    for keyword in ["unset", "inherit"] {
        let styled = styles(
            &format!("div {{ text-justify: none }} p {{ text-justify: {keyword} }}"),
            &nodes,
        );
        assert_eq!(styled[1].text_justify, TextJustify::None, "{keyword}");
    }
    assert_eq!(
        styles("p { color: red }", &one("p"))[0].text_justify,
        TextJustify::Auto,
        "the initial value"
    );
}

/// **A gradient's lengths are computed with its element's font size**: an
/// `em` in a stop, a radius or a centre is pixels once cascaded, and a
/// percentage stays for the box the painter is given.
#[test]
fn a_gradients_lengths_are_computed_with_the_elements_font_size() {
    use crate::property::{Gradient, GradientShape, Image, RadialSize};
    let nodes = tree(&[("div", None)]);
    let styled = styles(
        "div { font-size: 20px; \
         background-image: radial-gradient(2em 50% at 1em 10%, red 1em, blue 50%) }",
        &nodes,
    );
    let Some(Image::Gradient(gradient)) = &styled[0].background_image else {
        panic!("no gradient: {:?}", styled[0].background_image);
    };
    let Gradient { shape, stops } = gradient.as_ref();
    let GradientShape::Radial(radial) = shape else {
        panic!("not radial: {shape:?}");
    };
    assert_eq!(
        radial.size,
        RadialSize::Explicit(LengthPercentage::Px(40.0), LengthPercentage::Percent(50.0))
    );
    assert_eq!(radial.at[0].offset, LengthPercentage::Px(20.0));
    assert_eq!(radial.at[1].offset, LengthPercentage::Percent(10.0));
    assert_eq!(stops[0].position, Some(LengthPercentage::Px(20.0)));
    assert_eq!(stops[1].position, Some(LengthPercentage::Percent(50.0)));
}

/// **A declaration an element carries itself is counted once for it**, as
/// one a sheet sends it is.
///
/// A `style=""` or a presentational hint is parsed when its element is
/// cascaded, and was parsed into the cascade's own report — whose parse
/// counted each refused or unknown declaration, before the walk over the
/// element's matched declarations counted it again. One element, two in the
/// census: `<ol reversed>` was two lists and `<bdo>` two overrides.
#[test]
fn a_declaration_an_element_carries_is_counted_once_for_it() {
    let mut nodes = tree(&[("p", None), ("p", Some(0)), ("p", Some(0))]);
    nodes[1].style = Some("box-shadow: 0 0 2px #000; -x-typo: 1".to_owned());
    nodes[2]
        .attributes
        .push(("hint".into(), "unicode-bidi: bidi-override".into()));
    let parsed = sheet("");
    let limits = Limits::DEFAULT;
    let mut budget = Budget::new(&limits);
    let tree_styles = cascade(&[(Origin::Author, &parsed)], &nodes, &limits, &mut budget)
        .expect("under every cap");
    assert_eq!(
        tree_styles.report.unsupported,
        vec![("box-shadow", 1), ("unicode-bidi", 1)]
    );
    assert_eq!(tree_styles.report.unknown, vec![("-x-typo".to_owned(), 1)]);
}

/// A caller that hands elements out of document order is refused **by name**.
///
/// The alternative is reading a computed style before it was written, which in
/// this shape means reading whatever the previous element left there — a book
/// styled by a neighbour, which looks like a book.
#[test]
fn a_tree_out_of_document_order_is_refused_by_name() {
    let mut nodes = tree(&[("div", None), ("p", Some(0))]);
    nodes[0].parent = Some(1);
    let parsed = sheet("p { color: red }");
    let limits = Limits::DEFAULT;
    let mut budget = Budget::new(&limits);
    assert_eq!(
        cascade(&[(Origin::Author, &parsed)], &nodes, &limits, &mut budget),
        Err(Refusal::NotInDocumentOrder { element: 0 })
    );
}

/// A rule that matches nothing changes nothing, which is the null case the
/// tests above all assume and none of them asserts.
#[test]
fn a_rule_that_matches_nothing_leaves_the_initial_value() {
    let nodes = one("p");
    assert_eq!(
        styles("span { color: red }", &nodes)[0].color,
        ComputedStyle::initial().color
    );
}

/// A property the winning rule does not set keeps its initial value even when
/// a losing rule set it — the cascade picks a winner per **property**, not per
/// rule.
#[test]
fn the_cascade_is_per_property_and_not_per_rule() {
    let mut nodes = one("p");
    nodes[0].id = Some("top".to_string());
    let styled = styles("p { color: red; float: left } #top { color: blue }", &nodes);
    assert_eq!(styled[0].color, blue(), "the id rule wins for colour");
    assert_eq!(
        styled[0].float,
        Float::Left,
        "and the type rule still wins for float, which the id rule never set"
    );
    assert_eq!(
        styled[0].display,
        Display::Inline,
        "and a property neither set is initial"
    );
}

/// **The initial value of `font-size` is the caller's, and `rem` and a root
/// percentage both resolve against it.**
///
/// `css-fonts-4`'s initial value is `medium`, and what `medium` *is* is a
/// reading system's preference rather than a constant of the specification. A
/// build with it as a constant reads `html { font-size: 100% }` — which one of
/// gap 31's two measured producers writes as a CSS reset on every book — as a
/// reset to sixteen pixels, and a host's base font size stops mattering for
/// two thirds of that corpus.
///
/// Three claims, because three different mistakes produce three of them:
///
/// 1. an element that declares nothing inherits the caller's size;
/// 2. `font-size: 100%` on the **root** is the caller's size and not the
///    specification's;
/// 3. `rem` on a descendant is the root's computed size, which is what
///    `cascade_from`'s own `root_font_size` decides — a build that seeded that
///    from the constant instead gets (1) and (2) right and this wrong.
#[test]
fn the_initial_font_size_is_the_callers_and_rem_follows_it() {
    let nodes = tree(&[("html", None), ("div", Some(0)), ("p", Some(1))]);
    let parsed = sheet(
        "html { font-size: 100%; letter-spacing: 2rem }          div { font-size: 2em }          p { text-indent: 3rem }",
    );
    let limits = Limits::DEFAULT;

    let at = |size: f64| -> Vec<ComputedStyle> {
        let mut initial = ComputedStyle::initial();
        initial.font_size = size;
        let mut budget = Budget::new(&limits);
        cascade_from(
            &[(Origin::Author, &parsed)],
            &nodes,
            &limits,
            &mut budget,
            &initial,
        )
        .expect("the fixture is under every cap")
        .styles
    };

    let styled = at(24.0);
    // (2) the root's own percentage.
    assert_eq!(styled[0].font_size, 24.0);
    // And `rem` **on the root itself**, which `css-values-3` §5.1.1 says refers
    // to `font-size`'s *initial* value rather than to the root's computed one —
    // the only place the seed can be observed at all, because every element
    // after the root sees the root's computed size instead. A build that seeded
    // it from the specification's constant gets every other assertion here
    // right and this one wrong.
    assert_eq!(styled[0].letter_spacing, Spacing::Px(48.0));
    // (1) and the `em` under it.
    assert_eq!(styled[1].font_size, 48.0);
    // (3) `rem` is the root's, so three of them is 72 and not 48.
    assert_eq!(styled[2].text_indent, LengthPercentage::Px(72.0));

    // And the whole of it moves with the caller's number rather than being a
    // constant this test happens to agree with.
    let small = at(10.0);
    assert_eq!(small[0].font_size, 10.0);
    assert_eq!(small[0].letter_spacing, Spacing::Px(20.0));
    assert_eq!(small[1].font_size, 20.0);
    assert_eq!(small[2].text_indent, LengthPercentage::Px(30.0));

    // `cascade` is `cascade_from` at the specification's own initial value,
    // which is what keeps the two from drifting apart.
    let mut budget = Budget::new(&limits);
    let default = cascade(&[(Origin::Author, &parsed)], &nodes, &limits, &mut budget)
        .expect("under every cap")
        .styles;
    assert_eq!(default[0].font_size, crate::cascade::INITIAL_FONT_SIZE);
}

/// **None of tier 4's seventeen properties inherits**, and the one to check is
/// `vertical-align`.
///
/// It reads like a text property and is not one: CSS 2.2 §10.8.1's own table
/// says *inherited: no*, because the value aligns **this** box against its
/// parent's baseline. A build that inherited it would apply the offset again at
/// every level, so a `<sup>` inside a `<sup>` would climb off the line and the
/// paragraph would still look like a paragraph. calibre writing
/// `vertical-align: inherit` on four of its five table classes is the same fact
/// from the other side: a producer that wanted inheritance had to ask for it.
///
/// The other sixteen are asserted here too rather than in sixteen tests,
/// because they are one claim — `css-cascade-5` §7.2 is per property and every
/// one of these tables says the same thing — and because a child that kept its
/// parent's `position: absolute` or `column-count: 3` is the same bug wearing a
/// different name.
#[test]
fn none_of_the_tier_four_properties_is_inherited() {
    let nodes = tree(&[("div", None), ("p", Some(0))]);
    let styled = styles(
        "div {
            vertical-align: super;
            min-width: 10px;
            max-width: 20px;
            min-height: 30px;
            max-height: 40px;
            position: absolute;
            top: 5px;
            left: 5px;
            z-index: 7;
            column-count: 3;
            column-width: 20em;
            column-gap: 2em;
            row-gap: 2em;
            column-rule: 2px solid red;
            column-span: all;
            column-fill: auto;
         }",
        &nodes,
    );
    // The element that wrote them has them.
    assert_eq!(styled[0].vertical_align, VerticalAlign::Super);
    assert_eq!(styled[0].position, Position::Absolute);
    assert_eq!(styled[0].column_count, ColumnCount::Count(3));
    assert_eq!(styled[0].column_rule_width, 2.0);

    // Its child has the initial value of every one of them.
    let child = &styled[1];
    let initial = ComputedStyle::initial();
    assert_eq!(child.vertical_align, VerticalAlign::Baseline);
    assert_eq!(child.min_width, MinSize::Auto);
    assert_eq!(child.max_width, MaxSize::None);
    assert_eq!(child.min_height, MinSize::Auto);
    assert_eq!(child.max_height, MaxSize::None);
    assert_eq!(child.position, Position::Static);
    assert_eq!(child.inset.get(Side::Top), Inset::Auto);
    assert_eq!(child.inset.get(Side::Left), Inset::Auto);
    assert_eq!(child.z_index, ZIndex::Auto);
    assert_eq!(child.column_count, ColumnCount::Auto);
    assert_eq!(child.column_width, initial.column_width);
    assert_eq!(child.column_gap, Gap::Normal);
    assert_eq!(child.row_gap, Gap::Normal);
    assert_eq!(child.column_rule_width, initial.column_rule_width);
    assert_eq!(child.column_rule_style, initial.column_rule_style);
    assert_eq!(child.column_rule_color, initial.column_rule_color);
    assert_eq!(child.column_span, initial.column_span);
    assert_eq!(child.column_fill, initial.column_fill);
}

/// A `vertical-align` percentage **survives the cascade as a percentage**.
///
/// §10.8.1: *"percentages refer to the `line-height` of the element itself"*,
/// and the used `line-height` is not a number this crate can produce —
/// `line-height: normal` is a face's answer and ruling 8 keeps every face out
/// of here. So the percentage is computed nowhere and resolved in
/// `tinker_pdf_layout::style::consume`, where the used `line-height` already
/// is. A build that resolved it here would have to invent a font.
///
/// The `em` beside it is the control: **that** one is resolved, against this
/// element's own computed `font-size`, which the cascade does know.
#[test]
fn a_vertical_align_percentage_survives_and_an_em_does_not() {
    let nodes = one("sup");
    let styled = styles("sup { font-size: 20px; vertical-align: 30% }", &nodes);
    assert_eq!(
        styled[0].vertical_align,
        VerticalAlign::Length(LengthPercentage::Percent(30.0))
    );
    let styled = styles("sup { font-size: 20px; vertical-align: 0.5em }", &nodes);
    assert_eq!(
        styled[0].vertical_align,
        VerticalAlign::Length(LengthPercentage::Px(10.0))
    );
}

/// **Two names, one property**: a `break-*` declaration and a `page-break-*`
/// one compete for the same longhand, and the later of two equal ones wins
/// whichever name each was written under (`css-break-3` §3.4,
/// `css-cascade-5` §6.1 criterion 6).
///
/// The shape that two separate properties would get wrong: an author sheet that
/// sets the legacy name and then overrides it with the modern one. Read as two
/// properties, both would be set and the layout would have to pick.
#[test]
fn a_break_alias_and_its_legacy_name_are_one_property_in_the_cascade() {
    use crate::property::{PageBreak, PageBreakInside};
    let nodes = one("p");
    let modern_last = &styles(
        "p { page-break-before: always; break-before: avoid; \
             page-break-inside: avoid; break-inside: auto }",
        &nodes,
    )[0];
    assert_eq!(modern_last.page_break_before, PageBreak::Avoid);
    assert_eq!(modern_last.page_break_inside, PageBreakInside::Auto);
    let legacy_last = &styles("p { break-after: page; page-break-after: avoid }", &nodes)[0];
    assert_eq!(legacy_last.page_break_after, PageBreak::Avoid);
    // And the alias defaults the legacy longhand, which is the same claim
    // through §7.1's door.
    let parent_child = tree(&[("div", None), ("p", Some(0))]);
    let inherited = &styles(
        "div { page-break-after: always } p { break-after: inherit }",
        &parent_child,
    )[1];
    assert_eq!(inherited.page_break_after, PageBreak::Always);
}

/// **`text-transform` inherits, and in Lithuanian, Turkish and Azeri it is
/// counted as unimplemented** (`css-text-3` §2.1).
///
/// §2.1 makes the language-specific mappings mandatory when the element's
/// language is known, and the layout crate that applies the transform, though
/// it is told each run's language, does not apply them. So an element in one
/// of the three with a casing transform is a `text-transform` gap, by element;
/// one in any other language, or with no transform, is not.
#[test]
fn text_transform_inherits_and_is_counted_where_its_language_conditions_it() {
    use crate::property::TextTransform;
    let mut nodes = tree(&[
        ("html", None),
        ("body", Some(0)),
        ("h1", Some(1)),
        ("em", Some(2)),
        ("p", Some(1)),
        ("q", Some(4)),
    ]);
    nodes[0].attributes.push(("lang".into(), "tr".into()));
    nodes[5].attributes.push(("lang".into(), "en-GB".into()));
    let parsed = sheet("h1 { text-transform: uppercase } p { text-transform: lowercase }");
    let limits = Limits::DEFAULT;
    let mut budget = Budget::new(&limits);
    let styled = cascade(&[(Origin::Author, &parsed)], &nodes, &limits, &mut budget)
        .expect("under every cap");
    assert_eq!(
        styled.styles[3].text_transform,
        TextTransform::Uppercase,
        "inherited"
    );
    assert_eq!(styled.styles[1].text_transform, TextTransform::None);
    // `h1`, its `em`, and `p` are Turkish with a transform; `q` is English and
    // `html` and `body` have none.
    assert_eq!(
        styled
            .report
            .unsupported
            .iter()
            .find(|(name, _)| *name == "text-transform")
            .map(|(_, count)| *count),
        Some(3)
    );
}

/// **Each element's content language is computed, and inherited down the
/// tree** (`selectors-4` §6.5.1): the nearest element that declares one
/// gives it, `xml:lang` before `lang` where an element declares both, an
/// empty declaration says the language is not known and gives none to the
/// element and everything under it, and a root that declares nothing gives
/// its tree none.
///
/// The tag is kept as the document wrote it, a generated box speaks its
/// originating element's language, an anonymous box made from a style
/// speaks that style's, no declaration reaches it — `color: inherit` and
/// `hyphens: initial` leave it where it was — and the lazy resolution, which
/// walks the tree for it, agrees with the single pass.
#[test]
fn the_content_language_is_computed_and_inherited() {
    use crate::cascade::Language;
    let mut nodes = tree(&[
        ("html", None),
        ("body", Some(0)),
        ("p", Some(1)),
        ("em", Some(2)),
        ("div", Some(1)),
        ("span", Some(4)),
        ("q", Some(4)),
        ("aside", None),
        ("p", Some(7)),
    ]);
    nodes[0].attributes.push(("lang".into(), "en-GB".into()));
    // `lang` written first, so that the order the attributes come in is not
    // what decides it.
    nodes[2].attributes.push(("lang".into(), "fr".into()));
    nodes[2].attributes.push(("xml:lang".into(), "nl".into()));
    nodes[4].attributes.push(("lang".into(), String::new()));
    nodes[6].attributes.push(("lang".into(), "PT-br".into()));
    let source = "p::before { content: \"-\" } em { color: inherit; hyphens: initial }";
    let parsed = sheet(source);
    let limits = Limits::DEFAULT;
    let mut budget = Budget::new(&limits);
    let styled = cascade(&[(Origin::Author, &parsed)], &nodes, &limits, &mut budget)
        .expect("under every cap");
    let spoken: Vec<Option<&str>> = styled
        .styles
        .iter()
        .map(|style| style.language.as_ref().map(Language::as_str))
        .collect();
    assert_eq!(
        spoken,
        vec![
            Some("en-GB"),
            Some("en-GB"),
            Some("nl"),
            Some("nl"),
            None,
            None,
            Some("PT-br"),
            None,
            None,
        ],
        "html declares, body inherits, p's xml:lang beats its lang, em inherits, \
         div's empty lang is none and span inherits that, q declares its own, and \
         the second root and its child have none"
    );
    let before = |at: usize| {
        styled.generated[at]
            .before
            .as_ref()
            .expect("a ::before")
            .style
            .language
            .clone()
    };
    assert_eq!(before(2), Language::new("nl"), "the generated box's");
    assert_eq!(before(8), None);
    assert_eq!(
        ComputedStyle::inherit_from(&styled.styles[3]).language,
        Language::new("nl"),
        "an anonymous box's"
    );
    assert_eq!(Language::new(""), None, "the empty tag is no language");

    let sheets = [(Origin::Author, &parsed)];
    for (at, expected) in styled.styles.iter().enumerate() {
        let lazy = resolve_lazily(&sheets, &nodes, at, &mut Budget::new(&limits))
            .expect("under every cap");
        assert_eq!(lazy.language, expected.language, "element {at}");
    }
}

/// **Two elements the memo gives one style keep their own languages**, and
/// so do their children and their generated boxes.
///
/// The memo keys a style by its parent's style number, its winners and the
/// root's font size, and a `lang` attribute is none of the three: the two
/// `div`s below share one style, so the two `p`s share one too, and so do
/// their `::after` boxes — in two languages. The count says the memo did
/// share them, so the languages are not right because nothing was shared.
#[test]
fn a_shared_style_keeps_each_elements_own_language() {
    use crate::cascade::{cascade_fresh, Language, STYLES_COMPUTED};
    let mut nodes = tree(&[
        ("body", None),
        ("div", Some(0)),
        ("p", Some(1)),
        ("div", Some(0)),
        ("p", Some(3)),
    ]);
    nodes[1].attributes.push(("lang".into(), "nl".into()));
    nodes[3].attributes.push(("lang".into(), "pt".into()));
    let parsed = sheet("p { color: red } p::after { content: \"x\" }");
    let limits = Limits::DEFAULT;
    STYLES_COMPUTED.with(|n| n.set(0));
    let memoised = cascade(
        &[(Origin::Author, &parsed)],
        &nodes,
        &limits,
        &mut Budget::new(&limits),
    )
    .expect("under every cap");
    assert_eq!(
        STYLES_COMPUTED.with(std::cell::Cell::get),
        4,
        "body, one div, one p and one ::after: the second div, p and ::after shared"
    );
    let language = |at: usize| memoised.styles[at].language.clone();
    assert_eq!(language(2), Language::new("nl"));
    assert_eq!(language(4), Language::new("pt"));
    let after = |at: usize| {
        memoised.generated[at]
            .after
            .as_ref()
            .expect("a ::after")
            .style
            .language
            .clone()
    };
    assert_eq!(after(2), Language::new("nl"));
    assert_eq!(after(4), Language::new("pt"));
    let fresh = cascade_fresh(
        &[(Origin::Author, &parsed)],
        &nodes,
        &limits,
        &mut Budget::new(&limits),
        &ComputedStyle::initial(),
    )
    .expect("under every cap");
    assert_eq!(memoised, fresh, "and a fresh cascade's styles");
}

/// **`overflow-x: auto` alone makes a box that clips in both axes**
/// (`css-overflow-3` §3.1's computed value): `visible` beside a scrolling axis
/// computes to `auto` and `clip` to `hidden`, while two non-scrolling values
/// are left as written. Neither longhand is inherited.
#[test]
fn a_scrolling_axis_turns_the_other_one_from_visible_to_auto() {
    use crate::property::Overflow;
    let nodes = tree(&[
        ("table", None),
        ("div", None),
        ("p", Some(1)),
        ("pre", None),
    ]);
    let styled = styles(
        "table { overflow-x: auto }
         div { overflow-x: clip; overflow-y: scroll }
         pre { overflow: clip visible }",
        &nodes,
    );
    assert_eq!(
        (styled[0].overflow_x, styled[0].overflow_y),
        (Overflow::Auto, Overflow::Auto)
    );
    assert_eq!(
        (styled[1].overflow_x, styled[1].overflow_y),
        (Overflow::Hidden, Overflow::Scroll)
    );
    assert_eq!(
        (styled[2].overflow_x, styled[2].overflow_y),
        (Overflow::Visible, Overflow::Visible),
        "not inherited"
    );
    assert_eq!(
        (styled[3].overflow_x, styled[3].overflow_y),
        (Overflow::Clip, Overflow::Visible),
        "clip beside visible is left alone: neither axis scrolls"
    );
}

/// **`transform` is not inherited, `em` in it is resolved against the element's
/// own font size, and a fixed box under a transformed one is counted** —
/// `css-transforms-1` §2 makes the transformed box its containing block, and
/// the layout places a fixed box against the page.
#[test]
fn transform_is_not_inherited_and_a_fixed_box_under_one_is_counted() {
    use crate::property::{Transform, TransformOrigin};
    let nodes = tree(&[
        ("html", None),
        ("body", Some(0)),
        ("div", Some(1)),
        ("p", Some(2)),
        ("span", Some(3)),
        ("aside", Some(1)),
    ]);
    let parsed = sheet(
        "div { font-size: 10px; transform: translate(2em, 50%); transform-origin: 1em 0 } \
         span { position: fixed } aside { position: fixed }",
    );
    let limits = Limits::DEFAULT;
    let mut budget = Budget::new(&limits);
    let styled = cascade(&[(Origin::Author, &parsed)], &nodes, &limits, &mut budget)
        .expect("under every cap");
    assert_eq!(
        styled.styles[2].transform,
        vec![Transform::Translate(
            LengthPercentage::Px(20.0),
            LengthPercentage::Percent(50.0)
        )]
    );
    assert_eq!(
        styled.styles[2].transform_origin,
        TransformOrigin {
            x: LengthPercentage::Px(10.0),
            y: LengthPercentage::Px(0.0),
        }
    );
    assert!(styled.styles[3].transform.is_empty(), "not inherited");
    assert_eq!(styled.styles[3].transform_origin, TransformOrigin::INITIAL);
    // The `span` is fixed under the `div`; the `aside` is fixed under nothing.
    assert_eq!(
        styled
            .report
            .unsupported
            .iter()
            .find(|(name, _)| *name == "transform")
            .map(|(_, count)| *count),
        Some(1)
    );
}

// ---- The memo: one computation for each style an element is a function of --

/// A body of a thousand sibling paragraphs, every other one `.lead`, and
/// lists nested five deep — three items to a list, the first holding the
/// next — with the indices of the first paragraph and of the first list.
fn paragraphs_and_lists() -> Vec<Node> {
    let mut spec: Vec<(&str, Option<usize>)> = vec![("body", None)];
    for _ in 0..1000 {
        spec.push(("p", Some(0)));
    }
    let mut parent = 0;
    for _ in 0..5 {
        let list = spec.len();
        spec.push(("ul", Some(parent)));
        let first = spec.len();
        for _ in 0..3 {
            spec.push(("li", Some(list)));
        }
        parent = first;
    }
    let mut nodes = tree(&spec);
    for (index, node) in nodes.iter_mut().enumerate().take(1001).skip(1) {
        if index % 2 == 0 {
            node.classes = vec!["lead".to_owned()];
        }
    }
    nodes
}

/// The sheet the memo tests cascade: a rule for the paragraphs, one more for
/// the lead ones, a generated box before each, and a rule each for the lists
/// and their items.
const PARAGRAPHS_AND_LISTS: &str = "p { color: red; margin: 0 }\n\
     .lead { font-weight: bold }\n\
     p::before { content: \"\\00A7\" }\n\
     ul { margin-left: 20px }\n\
     li { list-style-type: square }";

/// **Elements with one parent style and one set of winners compute once**
/// (P-18.2): over a thousand sibling paragraphs and lists nested five deep,
/// the styles computed are the distinct keys and no more — the body; the
/// paragraphs' two, plain and lead, each with its one parent and its own
/// winners; their generated boxes' two, one for each originating style; and
/// each list level's list and its items, ten in all, since every level's
/// parent is a style of its own.
#[test]
fn elements_with_one_parent_style_and_one_set_of_winners_compute_once() {
    use crate::cascade::STYLES_COMPUTED;

    let nodes = paragraphs_and_lists();
    let parsed = sheet(PARAGRAPHS_AND_LISTS);
    let limits = Limits::DEFAULT;
    STYLES_COMPUTED.with(|n| n.set(0));
    let styled = cascade(
        &[(Origin::Author, &parsed)],
        &nodes,
        &limits,
        &mut Budget::new(&limits),
    )
    .expect("under every cap");
    let computed = STYLES_COMPUTED.with(std::cell::Cell::get);
    assert_eq!(computed, 1 + 2 + 2 + 5 * 2, "one for each distinct key");
    assert_eq!(styled.styles.len(), nodes.len());
    assert_eq!(styled.styles[1].color, styled.styles[3].color);
    assert_eq!(styled.styles[2].font_weight, 700, "a lead paragraph");
    assert_eq!(styled.styles[1].font_weight, 400, "a plain one");
    assert!(
        styled.generated[1].before.is_some() && styled.generated[2].before.is_some(),
        "every paragraph's box"
    );

    // Afresh, every element computes its own.
    STYLES_COMPUTED.with(|n| n.set(0));
    let fresh = crate::cascade::cascade_fresh(
        &[(Origin::Author, &parsed)],
        &nodes,
        &limits,
        &mut Budget::new(&limits),
        &ComputedStyle::initial(),
    )
    .expect("under every cap");
    assert_eq!(
        STYLES_COMPUTED.with(std::cell::Cell::get),
        nodes.len() as u64 + 1000,
        "each element and each paragraph's box"
    );
    assert_eq!(styled, fresh, "and the same styles");
}

/// A node named `name` under `parent`, with its classes, attributes and
/// `style=""`; [`tree`] fills its sibling links in.
fn node(
    name: &str,
    parent: Option<usize>,
    classes: &[&str],
    attributes: &[(&str, &str)],
    style: Option<&str>,
) -> Node {
    Node {
        name: name.to_owned(),
        classes: classes.iter().map(|c| (*c).to_owned()).collect(),
        attributes: attributes
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        style: style.map(str::to_owned),
        parent,
        ..Node::default()
    }
}

/// `nodes` with their sibling links filled in, as [`tree`] fills them.
fn linked(mut nodes: Vec<Node>) -> Vec<Node> {
    let spec: Vec<(String, Option<usize>)> =
        nodes.iter().map(|n| (n.name.clone(), n.parent)).collect();
    let spec: Vec<(&str, Option<usize>)> = spec.iter().map(|(n, p)| (n.as_str(), *p)).collect();
    let links = tree(&spec);
    for (node, link) in nodes.iter_mut().zip(links) {
        node.previous = link.previous;
        node.next = link.next;
    }
    nodes
}

/// A document reaching every way a style is made: two origins and two
/// layers, `!important`, `revert` and `inherit`, `em` and `rem`, sibling and
/// structural selectors, a `style=""` and a presentational hint on some of
/// many alike elements, languages, counters and generated boxes of all three
/// kinds — with the user-agent sheet beside its author one.
fn every_way_a_style_is_made() -> (Vec<Node>, Stylesheet, Stylesheet) {
    let user_agent = sheet(
        "p { margin: 1em 0 } em { color: green } h1 { font-size: 2em; font-weight: bold }\n\
         li { display: list-item } ol { counter-reset: list-item }",
    );
    let author = sheet(
        "@layer base, theme;\n\
         @layer base { p { color: blue; font-size: 1.2em } li::before { content: counter(list-item) \". \" } }\n\
         @layer theme { .warn { color: red !important } }\n\
         html { font-size: 20px }\n\
         body { margin: 1rem; line-height: 1.5 }\n\
         p { text-indent: 2em; font-weight: inherit }\n\
         p:nth-child(odd) { background-color: yellow }\n\
         p + p { margin-top: 0 }\n\
         .lead { font-size: 2rem; font-weight: bold }\n\
         em { font-style: italic; color: revert }\n\
         p:lang(fr) { quotes: none }\n\
         h1::first-letter { font-size: 3em }\n\
         h1::after { content: \" \\00B6\" }\n\
         .quiet { color: inherit; font-size: initial }",
    );
    let mut nodes = vec![
        node("html", None, &[], &[("lang", "en")], None),
        node("body", Some(0), &[], &[], None),
        node("h1", Some(1), &[], &[], None),
    ];
    for i in 0..24 {
        let classes: &[&str] = match i % 6 {
            0 => &["lead"],
            1 => &["warn"],
            2 => &["quiet"],
            _ => &[],
        };
        let attributes: &[(&str, &str)] = match i % 7 {
            3 => &[("lang", "fr")],
            5 => &[("hint", "color: purple")],
            _ => &[],
        };
        let style = (i % 9 == 4).then_some("font-size: 7px");
        let at = nodes.len();
        nodes.push(node("p", Some(1), classes, attributes, style));
        if i % 4 == 1 {
            nodes.push(node("em", Some(at), &[], &[], None));
        }
    }
    let list = nodes.len();
    nodes.push(node("ol", Some(1), &[], &[], None));
    for _ in 0..5 {
        nodes.push(node("li", Some(list), &[], &[], None));
    }
    // A second root, which the root's font size is reset for.
    nodes.push(node("aside", None, &["lead"], &[], None));
    nodes.push(node("p", Some(nodes.len() - 1), &[], &[], None));
    (linked(nodes), user_agent, author)
}

/// **Memoised and fresh cascades agree** (P-18.2): over the fixtures here —
/// the thousand paragraphs and the nested lists, a document reaching every
/// way a style is made, and every fixture tree under every sheet of this
/// file's tests that the memo could share a style in — the memoised
/// cascade's styles, generated boxes and report are a fresh cascade's,
/// exactly.
#[test]
fn memoised_and_fresh_cascades_agree() {
    use crate::cascade::cascade_fresh;

    let limits = Limits::DEFAULT;
    let compare = |what: &str, nodes: &[Node], sheets: &[(Origin, &Stylesheet)]| {
        let memoised = cascade(sheets, nodes, &limits, &mut Budget::new(&limits));
        let fresh = cascade_fresh(
            sheets,
            nodes,
            &limits,
            &mut Budget::new(&limits),
            &ComputedStyle::initial(),
        );
        assert_eq!(memoised, fresh, "{what}");
    };

    let nodes = paragraphs_and_lists();
    let parsed = sheet(PARAGRAPHS_AND_LISTS);
    compare("paragraphs and lists", &nodes, &[(Origin::Author, &parsed)]);

    let (nodes, user_agent, author) = every_way_a_style_is_made();
    compare(
        "every way a style is made",
        &nodes,
        &[(Origin::UserAgent, &user_agent), (Origin::Author, &author)],
    );
    // And each sheet alone, and the author's twice over, which doubles its
    // declarations without changing which wins.
    compare("the author's alone", &nodes, &[(Origin::Author, &author)]);
    compare(
        "the user agent's alone",
        &nodes,
        &[(Origin::UserAgent, &user_agent)],
    );
    compare(
        "the author's twice",
        &nodes,
        &[(Origin::Author, &author), (Origin::Author, &author)],
    );

    // From a caller's own initial values, as a host's base font size gives
    // them.
    let mut initial = ComputedStyle::initial();
    initial.font_size = 21.0;
    let memoised = cascade_from(
        &[(Origin::Author, &author)],
        &nodes,
        &limits,
        &mut Budget::new(&limits),
        &initial,
    );
    let fresh = cascade_fresh(
        &[(Origin::Author, &author)],
        &nodes,
        &limits,
        &mut Budget::new(&limits),
        &initial,
    );
    assert_eq!(memoised, fresh, "from the caller's initial values");
}

// ---- MathML Core's properties ------------------------------------------------

/// MathML Core 4.5's scale factor, with the face's two percentages at 0.6 and
/// 0.5, which no power of 0.71 is.
#[test]
fn a_depth_is_scaled_by_the_faces_two_steps_and_then_by_a_power() {
    use crate::property::MathScale;
    let face = MathScale {
        script: 0.6,
        script_script: 0.5,
    };
    for (from, to, scale) in [
        (0, 0, 1.0),
        (3, 3, 1.0),
        // The procedure's three cases, and a depth past them.
        (0, 1, 0.6),
        (0, 2, 0.5),
        (1, 2, 0.5 / 0.6),
        (0, 3, 0.5 * 0.71),
        (1, 3, 0.5 / 0.6 * 0.71),
        (2, 3, 0.71),
        // `A <= 0`, and a depth below nought.
        (-1, 1, 0.6 * 0.71),
        (-2, 0, 0.71 * 0.71),
        (-1, 2, 0.5 * 0.71),
        // Coming back out inverts.
        (1, 0, 1.0 / 0.6),
        (3, 1, 1.0 / (0.5 / 0.6 * 0.71)),
    ] {
        let found = face.between(from, to);
        assert!((found - scale).abs() < 1e-15, "{from} to {to}: {found}");
    }
    let far = MathScale::FALLBACK.between(0, i32::MAX);
    assert!(far > 0.0 && far < 1e-6, "{far}");
    assert!(MathScale::FALLBACK.between(i32::MAX, i32::MIN).is_finite());
}

/// `math-depth` is applied before `font-size`, `font-size` before the rest,
/// whatever order the declarations sort in; `auto-add` asks the inherited
/// `math-style` and not the element's own; and a size computed so is what the
/// element's `em` is.
#[test]
fn a_font_size_of_math_follows_the_depth_it_is_declared_with() {
    let nodes = tree(&[
        ("math", None),
        ("frac", Some(0)),
        ("num", Some(1)),
        ("inner", Some(2)),
        ("up", Some(2)),
        ("plain", Some(3)),
    ]);
    let parsed = sheet(
        "* { font-size: math; padding-left: 1em }\n\
         math { font-size: 20px; math-style: normal }\n\
         frac { math-depth: auto-add; math-style: compact }\n\
         num { math-style: compact; math-depth: auto-add }\n\
         inner { math-depth: add(1); math-shift: compact }\n\
         up { math-depth: 0 }\n\
         plain { math-depth: inherit }",
    );
    let limits = Limits::DEFAULT;
    let mut budget = Budget::new(&limits);
    let mut initial = ComputedStyle::initial();
    initial.math_scale = crate::property::MathScale {
        script: 0.6,
        script_script: 0.5,
    };
    let styled = cascade_from(
        &[(Origin::Author, &parsed)],
        &nodes,
        &limits,
        &mut budget,
        &initial,
    )
    .expect("under every cap");
    let sizes: Vec<(i32, f64)> = styled
        .styles
        .iter()
        .map(|style| (style.math_depth, style.font_size))
        .collect();
    let script = 20.0 * 0.6;
    let deeper = script * (0.5 / 0.6);
    for (found, wanted) in sizes.iter().zip([
        (0, 20.0),
        // The root's style is normal, so the fraction is no deeper; its own
        // compact is what its children inherit.
        (0, 20.0),
        (1, script),
        (2, deeper),
        (0, script * (1.0 / 0.6)),
        (2, deeper),
    ]) {
        assert_eq!(found.0, wanted.0);
        assert!((found.1 - wanted.1).abs() < 1e-12, "{found:?}, {wanted:?}");
    }
    assert_eq!(
        styled.styles[3].padding.get(Side::Left),
        LengthPercentage::Px(sizes[3].1)
    );
    assert_eq!(styled.styles[5].math_shift, MathShift::Compact, "inherited");
}

/// What an element says of its place is the user agent's: over the user
/// agent's universal rule, one block over another in the order stated, under
/// every author rule and hint, what an author's `revert` goes back to — and
/// parsed once, however many elements say it.
#[test]
fn an_elements_own_user_agent_rules_are_the_user_agents() {
    let mut nodes = tree(&[
        ("math", None),
        ("a", Some(0)),
        ("b", Some(0)),
        ("c", Some(0)),
        ("d", Some(0)),
    ]);
    for node in &mut nodes[1..] {
        node.user_agent = vec!["color: green; math-style: compact", "color: blue"];
    }
    nodes[3]
        .attributes
        .push(("hint".into(), "color: yellow".into()));
    let user_agent = sheet("* { color: red; margin-top: 3px }");
    let author = sheet("b { color: black } d { color: black; color: revert }");
    let limits = Limits::DEFAULT;
    let mut budget = Budget::new(&limits);
    let styled = cascade(
        &[(Origin::UserAgent, &user_agent), (Origin::Author, &author)],
        &nodes,
        &limits,
        &mut budget,
    )
    .expect("under every cap");
    // The colours by the one path a sheet reads them by.
    let named =
        |name: &str| styles(&format!("x {{ color: {name} }}"), &tree(&[("x", None)]))[0].color;
    let colours: Vec<Color> = styled.styles.iter().map(|style| style.color).collect();
    assert_eq!(
        colours,
        [
            named("red"),
            named("blue"),
            named("black"),
            named("yellow"),
            named("blue")
        ]
    );
    assert!(styled.styles[1..]
        .iter()
        .all(|style| style.math_style == MathStyle::Compact));
    assert_eq!(styled.styles[0].math_style, MathStyle::Normal);

    let spent = budget.declarations();
    let mut again = Budget::new(&limits);
    let one = cascade(
        &[(Origin::UserAgent, &user_agent), (Origin::Author, &author)],
        &nodes[..2],
        &limits,
        &mut again,
    )
    .expect("under every cap");
    assert_eq!(one.styles[1].color, named("blue"));
    assert_eq!(
        spent - again.declarations(),
        1,
        "three more elements cost their hint's declaration and no other"
    );
}
