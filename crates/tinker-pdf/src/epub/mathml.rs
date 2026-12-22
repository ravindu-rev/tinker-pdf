//! MathML in a content document: what its elements are styled by beside the
//! document's sheets, and the tree a formula is laid out from
//! (`docs/design/mathml.md`).
//!
//! **The user agent's rules** are MathML Core's Appendix A. Nearly every one
//! has a subject only its parent names, `mfrac > *` among them, or none at all,
//! so none is in `ua.css`, where each would be tried on every element of every
//! book: [`attach_rules`] finds the ones an element has once, as the tree is
//! read, and [`super::xhtml::Node`] hands them to the cascade
//! ([`tinker_pdf_css::Element::user_agent`]). **The presentational hints** are
//! 2.1.4 to 2.1.6's ([`hints`]).
//!
//! **The tree** ([`push_formula`]) is the element tree again: a MathML element
//! whose computed `display` is a math one is a [`MathNode`], and anything else
//! under one, the HTML inside an `mtext` or an element an author gave another
//! `display`, is a box the flow lays out.

use tinker_pdf_css::cascade::ComputedStyle;
use tinker_pdf_css::property::{Display, FontFamily};
use tinker_pdf_css::selector::PseudoElement;
use tinker_pdf_layout::math::letters::Variant;
use tinker_pdf_layout::math::{self, MathChild, MathElement, MathLength, MathNode};
use tinker_pdf_layout::BoxNode;

use super::read::{build_into, inline_box, pseudo_box, Build};
use super::xhtml::{Child, Node};

// ---- Appendix A -------------------------------------------------------------

/// `*`, but for `writing-mode`, which this build has one of.
const UNIVERSAL: &str = "font-size: math; display: block math";

/// `math`.
const MATH: &str = "direction: ltr; text-indent: 0; letter-spacing: normal; line-height: normal; \
                    word-spacing: normal; font-family: math; font-size: inherit; \
                    font-style: normal; font-weight: normal; display: inline math; \
                    math-shift: normal; math-style: compact; math-depth: 0";

const HIDDEN: &str = "display: none";
const COMPACT_SHIFT: &str = "math-shift: compact";
/// A script: `msub > :not(:first-child)` and the six rules like it.
const SCRIPT: &str = "math-depth: add(1); math-style: compact";

/// The rule whose subject is an element of this name alone. `merror`'s
/// `lightYellow` is by its value.
fn of_type(name: &str) -> Option<&'static str> {
    Some(match name {
        "math" => MATH,
        "merror" => "border: 1px solid red; background-color: #ffffe0",
        "mphantom" => "visibility: hidden",
        "mi" => "text-transform: math-auto",
        "mfrac" => "padding-left: 1px; padding-right: 1px",
        "mroot" | "msqrt" => COMPACT_SHIFT,
        _ => return None,
    })
}

/// Where an element stands among its parent's children.
#[derive(Clone, Copy)]
struct Place {
    /// How many element siblings come before it.
    before: usize,
    /// Whether one of them is an `mprescripts`.
    after_prescripts: bool,
}

/// The rules whose subject is a child of `parent`, in the order the cascade
/// takes them: each later one is as specific or more so.
fn of_place(parent: &Node, place: Place, mut rule: impl FnMut(&'static str)) {
    let first = place.before == 0;
    // `:nth-child(even)`, which counts from one.
    let even = place.before % 2 == 1;
    let is_true = |name: &str| math::boolean(parent.attr(name)) == Some(true);
    match parent.name.as_str() {
        "semantics" | "maction" if !first => rule(HIDDEN),
        "mfrac" => {
            rule("math-depth: auto-add; math-style: compact");
            if place.before == 1 {
                rule(COMPACT_SHIFT);
            }
        }
        "mroot" if !first => rule("math-depth: add(2); math-style: compact"),
        "msub" | "msup" | "msubsup" | "munder" | "mover" | "munderover" => {
            if !first {
                rule(SCRIPT);
            }
            let (under, over) = match parent.name.as_str() {
                "munder" => (Some(1), None),
                "mover" => (None, Some(1)),
                "munderover" => (Some(1), Some(2)),
                _ => (None, None),
            };
            let accented = is_true("accent") && over.is_some();
            if (is_true("accentunder") && under == Some(place.before))
                || (accented && over == Some(place.before))
            {
                rule("font-size: inherit");
            }
            let subscript = place.before == 1 && matches!(parent.name.as_str(), "msub" | "msubsup");
            if subscript || (accented && first) {
                rule(COMPACT_SHIFT);
            }
        }
        "mmultiscripts" => {
            if !first {
                rule(SCRIPT);
            }
            if even != place.after_prescripts {
                rule(COMPACT_SHIFT);
            }
        }
        _ => {}
    }
}

/// Gives each MathML element of a tree the rules of Appendix A that apply to
/// it where it stands ([`Node::user_agent`]), one of least specificity first.
pub(super) fn attach_rules(nodes: &mut [Node]) {
    if !nodes.iter().any(Node::is_mathml) {
        return;
    }
    let mut places: Vec<Place> = Vec::with_capacity(nodes.len());
    // The `mathvariant` an `mstyle` or the `math` states for what is in it
    // (MathML 3, 3.3.4): `Some(true)` where it is `normal`.
    let mut upright: Vec<bool> = Vec::with_capacity(nodes.len());
    for at in 0..nodes.len() {
        // A sibling before it and its parent are both nodes before it.
        let place = nodes[at].previous.map_or(
            Place {
                before: 0,
                after_prescripts: false,
            },
            |previous| Place {
                before: places[previous].before + 1,
                after_prescripts: places[previous].after_prescripts
                    || (nodes[previous].name == "mprescripts" && nodes[previous].is_mathml()),
            },
        );
        places.push(place);
        let node = &nodes[at];
        let inherited = node.parent.is_some_and(|parent| upright[parent]);
        upright.push(match node.attr("mathvariant").map(str::trim) {
            Some(value) if node.is_mathml() && matches!(node.name.as_str(), "mstyle" | "math") => {
                value.eq_ignore_ascii_case("normal")
                    || (inherited && Variant::from_name(value).is_none())
            }
            _ => inherited,
        });
        if !node.is_mathml() {
            continue;
        }
        let mut rules = vec![UNIVERSAL];
        rules.extend(of_type(&node.name));
        if let Some(parent) = node.parent.map(|parent| &nodes[parent]) {
            if parent.is_mathml() {
                of_place(parent, place, |rule| rules.push(rule));
            }
        }
        if node.name == "math" {
            match node.attr("display").map(str::trim) {
                Some(value) if value.eq_ignore_ascii_case("block") => {
                    rules.push("display: block math; math-style: normal");
                }
                Some(value) if value.eq_ignore_ascii_case("inline") => {
                    rules.push("display: inline math; math-style: compact");
                }
                _ => {}
            }
        }
        if node.name == "mi" && inherited {
            rules.push(UPRIGHT);
        }
        nodes[at].user_agent = rules;
    }
}

/// `mathvariant="normal"` on an `mi` (3.2.2).
const UPRIGHT: &str = "text-transform: none";

// ---- 2.1.4 to 2.1.6 ---------------------------------------------------------

/// A MathML element's presentational hints: `dir`, `mathcolor`,
/// `mathbackground`, `mathsize`, `displaystyle`, `scriptlevel` and an `mi`'s
/// `mathvariant`.
///
/// `mathsize` takes MathML 3's values beside Core's length: `small` and `big`,
/// which are CSS's `smaller` and `larger`, and a bare number of times the size
/// around it.
pub(super) fn hints(node: &Node) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    let value = |name: &str| node.attr(name).map(str::trim);
    match value("dir") {
        Some(dir) if dir.eq_ignore_ascii_case("ltr") => out.push("direction: ltr".to_owned()),
        Some(dir) if dir.eq_ignore_ascii_case("rtl") => out.push("direction: rtl".to_owned()),
        _ => {}
    }
    for (attribute, property) in [
        ("mathcolor", "color"),
        ("mathbackground", "background-color"),
    ] {
        // Its value is one colour, so nothing that could end the declaration
        // and begin another.
        if let Some(colour) = value(attribute).filter(|value| {
            !value.is_empty()
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || " #(),.%+-/".contains(c))
        }) {
            out.push(format!("{property}: {colour}"));
        }
    }
    if let Some(size) = value("mathsize").and_then(math_size) {
        out.push(format!("font-size: {size}"));
    }
    match math::boolean(value("displaystyle")) {
        Some(true) => out.push("math-style: normal".to_owned()),
        Some(false) => out.push("math-style: compact".to_owned()),
        None => {}
    }
    if let Some(level) = value("scriptlevel") {
        let digits = level.strip_prefix(['+', '-']).unwrap_or(level);
        // An `<integer>` past what one holds is held to it.
        let number = digits.bytes().try_fold(0i32, |sum, digit| {
            digit.is_ascii_digit().then(|| {
                sum.saturating_mul(10)
                    .saturating_add(i32::from(digit - b'0'))
            })
        });
        if let Some(number) = number.filter(|_| !digits.is_empty()) {
            out.push(match level.as_bytes().first() {
                Some(b'+') => format!("math-depth: add({number})"),
                Some(b'-') => format!("math-depth: add(-{number})"),
                _ => format!("math-depth: {number}"),
            });
        }
    }
    if node.name == "mi" {
        if let Some(variant) = value("mathvariant") {
            if variant.eq_ignore_ascii_case("normal") {
                out.push(UPRIGHT.to_owned());
            }
        }
    }
    (!out.is_empty()).then(|| out.join("; "))
}

/// `mathsize`, as a `font-size`.
fn math_size(value: &str) -> Option<String> {
    match value.to_ascii_lowercase().as_str() {
        "small" => return Some("smaller".to_owned()),
        "normal" => return Some("100%".to_owned()),
        "big" => return Some("larger".to_owned()),
        _ => {}
    }
    match MathLength::read(value) {
        Some(MathLength::Px(px)) => (px >= 0.0).then(|| format!("{px}px")),
        Some(MathLength::Em(em)) => (em >= 0.0).then(|| format!("{em}em")),
        Some(MathLength::Percent(percent)) => (percent >= 0.0).then(|| format!("{percent}%")),
        None => {
            let digits = value.bytes().all(|b| b.is_ascii_digit() || b == b'.');
            let times: f64 = value.parse().ok().filter(|_| digits)?;
            Some(format!("{times}em"))
        }
    }
}

// ---- the tree ---------------------------------------------------------------

/// The box of the MathML element `at`, whose computed `display` is a math one:
/// the formula it is the root of.
#[inline(never)]
pub(super) fn push_formula(
    out: &mut Vec<BoxNode>,
    build: &mut Build<'_>,
    at: usize,
    style: &ComputedStyle,
) {
    let mut roots = Vec::with_capacity(1);
    push_node(&mut roots, build, at, style, None);
    for root in roots {
        if let MathChild::Math(root) = root {
            out.push(BoxNode::math(*root));
        }
    }
}

/// One element of a formula, pushed onto `out`: the recursion of the tree,
/// whose frame is kept small for [`build_into`]'s reason. `variant` is the
/// `mathvariant` it inherits.
fn push_node(
    out: &mut Vec<MathChild>,
    build: &mut Build<'_>,
    at: usize,
    style: &ComputedStyle,
    variant: Option<Variant>,
) {
    let Some(node) = build.dom.nodes.get(at) else {
        return;
    };
    let token = MathElement::is_token(&node.name);
    let mut children = Vec::new();
    if token {
        let plain = node
            .children
            .iter()
            .all(|child| matches!(child, Child::Text(_)));
        let generated = [PseudoElement::Before, PseudoElement::After]
            .into_iter()
            .any(|which| build.styles.pseudo(at, which).is_some());
        if !plain || generated {
            push_token_content(&mut children, build, at, style);
        }
    } else if node.name != "mspace" {
        let inherited = match node.name.as_str() {
            "mstyle" | "math" => math::stated_variant(node.attr("mathvariant"), variant),
            _ => variant,
        };
        push_generated(&mut children, build, at, PseudoElement::Before);
        for child in &node.children {
            match child {
                Child::Text(text) => push_stray(&mut children, style, text, at),
                Child::Element(index) => push_child(&mut children, build, *index, inherited),
            }
        }
        push_generated(&mut children, build, at, PseudoElement::After);
    }
    let text = if token && children.is_empty() {
        text_of(node)
    } else {
        String::new()
    };
    push_element(out, node, style, children, &text, variant, anchor(at));
}

/// A child of an element of a formula: an element of the formula, or a box.
fn push_child(
    out: &mut Vec<MathChild>,
    build: &mut Build<'_>,
    at: usize,
    variant: Option<Variant>,
) {
    let styles = build.styles;
    let Some(style) = styles.styles.get(at) else {
        return;
    };
    let mathml = build.dom.nodes.get(at).is_some_and(Node::is_mathml);
    if style.display == Display::None {
        return;
    }
    if mathml && style.display.is_math() {
        push_node(out, build, at, style, variant);
        return;
    }
    let mut boxes = Vec::with_capacity(1);
    build_into(&mut boxes, build, at);
    out.extend(boxes.into_iter().map(boxed));
}

/// An element's own node round its children.
#[inline(never)]
fn push_element(
    out: &mut Vec<MathChild>,
    node: &Node,
    style: &ComputedStyle,
    children: Vec<MathChild>,
    text: &str,
    variant: Option<Variant>,
    anchor: u32,
) {
    let mut style = style.clone();
    name_mathematics(&mut style.font_family);
    let made = if node.name == "mfenced" {
        let fences = (
            node.attr("open").unwrap_or("("),
            node.attr("close").unwrap_or(")"),
            node.attr("separators").unwrap_or(","),
        );
        MathNode::fenced(style, children, fences, Some(anchor))
    } else {
        let element = MathElement::read(&node.name, |name| node.attr(name), text, variant);
        MathNode::new(element, style, children)
    };
    out.push(made.with_anchor(anchor).into());
}

/// `math` after every family of a formula whose name ends in `Math`, as
/// `Cambria Math`'s and `STIX Two Math`'s do: only a mathematics face is called
/// one, so a book that names one and does not bring it has asked for one.
fn name_mathematics(families: &mut Vec<FontFamily>) {
    let is_one = |family: &FontFamily| match family {
        FontFamily::Named(name) => {
            let end = name.len().checked_sub(4).and_then(|at| name.get(at..));
            end.is_some_and(|end| end.eq_ignore_ascii_case("math"))
        }
        _ => false,
    };
    if families.contains(&FontFamily::Math) {
        return;
    }
    if let Some(last) = families.iter().rposition(is_one) {
        families.insert(last + 1, FontFamily::Math);
    }
}

/// What a token holds that is more than text: one box of it, set as a line of
/// ordinary text (3.2.1.1).
#[inline(never)]
fn push_token_content(
    out: &mut Vec<MathChild>,
    build: &mut Build<'_>,
    at: usize,
    style: &ComputedStyle,
) {
    let Some(node) = build.dom.nodes.get(at) else {
        return;
    };
    let mut content = Vec::with_capacity(node.children.len() + 2);
    if let Some(generated) = build.styles.pseudo(at, PseudoElement::Before) {
        content.push(pseudo_box(generated, anchor(at)));
    }
    for child in &node.children {
        match child {
            Child::Element(index) => build_into(&mut content, build, *index),
            Child::Text(text) => {
                content.push(BoxNode::text(inline_box(style), text.clone()).with_anchor(anchor(at)))
            }
        }
    }
    if let Some(generated) = build.styles.pseudo(at, PseudoElement::After) {
        content.push(pseudo_box(generated, anchor(at)));
    }
    let mut block = ComputedStyle::inherit_from(style);
    block.display = Display::Block;
    out.push(boxed(BoxNode::element(block, content)));
}

/// The box a `::before` or `::after` of an element of a formula makes in it.
#[inline(never)]
fn push_generated(out: &mut Vec<MathChild>, build: &Build<'_>, at: usize, which: PseudoElement) {
    if let Some(generated) = build.styles.pseudo(at, which) {
        out.push(boxed(pseudo_box(generated, anchor(at))));
    }
}

/// Text written straight into an element that holds elements, which MathML has
/// no meaning for: the white space between them is nothing, and any other is
/// drawn as a token's, so that no character of the document is lost.
#[inline(never)]
fn push_stray(out: &mut Vec<MathChild>, style: &ComputedStyle, text: &str, at: usize) {
    if text
        .chars()
        .all(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{000C}'))
    {
        return;
    }
    let element = MathElement::Token {
        text: text.to_owned(),
        space_like: false,
    };
    let node = MathNode::new(element, math::anonymous(style), Vec::new());
    out.push(node.with_anchor(anchor(at)).into());
}

fn boxed(node: BoxNode) -> MathChild {
    MathChild::Box {
        node: Box::new(node),
        space_like: false,
    }
}

/// A token's characters.
fn text_of(node: &Node) -> String {
    node.children
        .iter()
        .filter_map(|child| match child {
            Child::Text(text) => Some(text.as_str()),
            Child::Element(_) => None,
        })
        .collect()
}

fn anchor(at: usize) -> u32 {
    u32::try_from(at).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use tinker_pdf_css::media::MediaContext;
    use tinker_pdf_css::property::{Color, MathShift, MathStyle, TextTransform, Visibility};
    use tinker_pdf_css::{parser, Budget, NoImports};
    use tinker_pdf_layout::Content;

    use super::super::read::{read_dom, Context, NoResources, Reading, UA_STYLESHEET};
    use super::super::{xhtml, Limits};
    use super::*;

    /// `body` read, in a document with `sheet`.
    #[track_caller]
    fn read(sheet: &str, body: &str) -> Reading {
        let markup = format!(
            "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>t</title>\
             <style>{sheet}</style></head><body>{body}</body></html>"
        );
        let dom = xhtml::read(markup.as_bytes(), &tinker_pdf_xml::Limits::DEFAULT).expect("markup");
        let limits = Limits::DEFAULT;
        let media = MediaContext::screen(400.0, 600.0);
        let mut budget = Budget::new(&limits.css);
        let ua = parser::parse(
            UA_STYLESHEET.as_bytes(),
            None,
            &NoImports,
            &media,
            &limits.css,
            &mut budget,
        )
        .expect("the committed sheet");
        let mut initial = ComputedStyle::initial();
        initial.font_size = 100.0;
        let context = Context {
            ua: &[ua],
            author: &[],
            limits: &limits,
            css_limits: &limits.css,
            media: &media,
            pre_paginated: false,
            initial: &initial,
        };
        read_dom(&mut NoResources, "t.xhtml", dom, &context, &mut budget).expect("a cascade")
    }

    /// An opaque colour.
    fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }

    /// `<math>` round `formula`, read.
    #[track_caller]
    fn formula(formula: &str) -> Reading {
        read(
            "",
            &format!("<math xmlns=\"http://www.w3.org/1998/Math/MathML\">{formula}</math>"),
        )
    }

    /// The computed style of the element whose `id` is `id`.
    #[track_caller]
    fn style<'r>(reading: &'r Reading, id: &str) -> &'r ComputedStyle {
        let at = reading
            .dom
            .nodes
            .iter()
            .position(|node| node.id.as_deref() == Some(id))
            .unwrap_or_else(|| panic!("no #{id}"));
        &reading.styles.styles[at]
    }

    /// Appendix A's rules for scripts, limits, fractions and roots, each
    /// expectation read off its selectors: how much deeper a child is than its
    /// parent, and whether superscripts sink in it.
    #[test]
    fn each_child_is_styled_by_its_parent_and_its_place() {
        use MathShift::{Compact as Low, Normal as High};
        for (parent, children) in [
            ("msub", &[(0, High), (1, Low)][..]),
            ("msup", &[(0, High), (1, High)]),
            ("msubsup", &[(0, High), (1, Low), (1, High)]),
            ("munder", &[(0, High), (1, High)]),
            ("mover", &[(0, High), (1, High)]),
            ("mover accent=\"true\"", &[(0, Low), (1, High)]),
            ("munderover", &[(0, High), (1, High), (1, High)]),
            ("mfrac", &[(1, High), (1, Low)]),
            ("mroot", &[(0, Low), (2, Low)]),
            ("mrow", &[(0, High), (0, High)]),
            (
                "mmultiscripts",
                &[(0, High), (1, Low), (1, High), (1, Low), (1, High)],
            ),
        ] {
            let name = parent.split(' ').next().expect("a name");
            let cells: String = (0..children.len())
                .map(|at| format!("<mn id=\"c{at}\">1</mn>"))
                .collect();
            let reading = formula(&format!("<{parent}>{cells}</{name}>"));
            for (at, (deeper, shift)) in children.iter().enumerate() {
                let found = style(&reading, &format!("c{at}"));
                assert_eq!(found.math_depth, *deeper, "{parent} {at}");
                assert_eq!(found.math_shift, *shift, "{parent} {at}");
                assert_eq!(found.math_style, MathStyle::Compact, "{parent} {at}");
            }
        }
        // Past an `mprescripts` the even children are the superscripts, the
        // separator itself being one of them.
        let reading = formula(
            "<mmultiscripts><mi>x</mi><mn id=\"sub\">1</mn><mn id=\"sup\">1</mn><mprescripts/>\
             <mn id=\"presub\">1</mn><mn id=\"presup\">1</mn></mmultiscripts>",
        );
        for (id, shift) in [
            ("sub", Low),
            ("sup", High),
            ("presub", Low),
            ("presup", High),
        ] {
            assert_eq!(style(&reading, id).math_shift, shift, "{id}");
        }
    }

    /// An accent is as large as its base, a displayed fraction's parts are
    /// not smaller, and a formula in a block is displayed.
    #[test]
    fn an_accent_and_a_displayed_fraction_keep_their_size() {
        let reading = formula(
            "<mover accent=\"TRUE\"><mi>x</mi><mo id=\"over\">^</mo></mover>\
             <munder accentunder=\"true\"><mi>x</mi><mo id=\"under\">_</mo></munder>\
             <munderover accent=\"true\"><mi>x</mi><mo id=\"below\">_</mo>\
             <mo id=\"above\">^</mo></munderover>\
             <mstyle displaystyle=\"true\"><mfrac><mn id=\"large\">1</mn><mn>2</mn></mfrac>\
             </mstyle><mfrac><mn id=\"small\">1</mn><mn>2</mn></mfrac>",
        );
        for (id, size) in [
            ("over", 100.0),
            ("under", 100.0),
            ("below", 71.0),
            ("above", 100.0),
            ("large", 100.0),
            ("small", 71.0),
        ] {
            let found = style(&reading, id).font_size;
            assert!((found - size).abs() < 1e-9, "{id}: {found}");
        }
        for (display, shown, math) in [
            ("block", Display::Math, MathStyle::Normal),
            ("inline", Display::InlineMath, MathStyle::Compact),
            ("sideways", Display::InlineMath, MathStyle::Compact),
        ] {
            let reading = read(
                "",
                &format!(
                    "<math id=\"m\" display=\"{display}\" \
                     xmlns=\"http://www.w3.org/1998/Math/MathML\"/>"
                ),
            );
            let found = style(&reading, "m");
            assert_eq!((found.display, found.math_style), (shown, math));
        }
    }

    /// The rules of one element, and that they are the user agent's: an
    /// author's declaration of any specificity stands over them.
    #[test]
    fn an_elements_own_rules_give_way_to_an_authors() {
        let markup = "<math xmlns=\"http://www.w3.org/1998/Math/MathML\">\
                      <mphantom id=\"phantom\"><mn>1</mn></mphantom>\
                      <merror id=\"error\"><mn>1</mn></merror>\
                      <semantics><mn>1</mn><annotation id=\"note\">1</annotation></semantics>\
                      <maction id=\"action\"><mn>1</mn><mn id=\"second\">1</mn></maction>\
                      <mi id=\"letter\">x</mi><mfrac id=\"half\"><mn>1</mn><mn>2</mn></mfrac>\
                      </math>";
        let reading = read("", markup);
        assert_eq!(style(&reading, "phantom").visibility, Visibility::Hidden);
        assert_eq!(style(&reading, "note").display, Display::None);
        assert_eq!(style(&reading, "second").display, Display::None);
        assert_eq!(
            style(&reading, "error").background_color,
            rgb(0xFF, 0xFF, 0xE0)
        );
        assert_eq!(
            style(&reading, "letter").text_transform,
            TextTransform::MathAuto
        );
        let reading = read(
            "* { visibility: visible } merror { background-color: blue } \
             annotation { display: inline } mi { text-transform: none }",
            markup,
        );
        assert_eq!(style(&reading, "phantom").visibility, Visibility::Visible);
        assert_eq!(style(&reading, "note").display, Display::Inline);
        assert_eq!(style(&reading, "error").background_color, rgb(0, 0, 0xFF));
        assert_eq!(
            style(&reading, "letter").text_transform,
            TextTransform::None
        );
        // A document with no formula has no such rule on any element.
        let reading = read("", "<p>x</p>");
        assert!(reading
            .dom
            .nodes
            .iter()
            .all(|node| node.user_agent.is_empty()));
    }

    /// 2.1.4 to 2.1.6, with the values MathML 3 had beside Core's; and what is
    /// not a value is nothing.
    #[test]
    fn an_elements_attributes_are_its_presentational_hints() {
        let hinted = |attributes: &str| -> Option<String> {
            let source =
                format!("<mi xmlns=\"http://www.w3.org/1998/Math/MathML\" {attributes}>x</mi>");
            let dom =
                xhtml::read(source.as_bytes(), &tinker_pdf_xml::Limits::DEFAULT).expect("reads");
            hints(&dom.nodes[0])
        };
        for (attributes, expected) in [
            ("dir=\"RTL\"", Some("direction: rtl")),
            ("dir=\"up\"", None),
            ("mathcolor=\"#102030\"", Some("color: #102030")),
            (
                "mathbackground=\"rgb(1, 2, 3)\"",
                Some("background-color: rgb(1, 2, 3)"),
            ),
            ("mathcolor=\"red; display: none\"", None),
            ("mathsize=\"150%\"", Some("font-size: 150%")),
            ("mathsize=\"2em\"", Some("font-size: 2em")),
            ("mathsize=\"12pt\"", Some("font-size: 16px")),
            ("mathsize=\"big\"", Some("font-size: larger")),
            ("mathsize=\"small\"", Some("font-size: smaller")),
            ("mathsize=\"1.5\"", Some("font-size: 1.5em")),
            ("mathsize=\"-1em\"", None),
            ("displaystyle=\"True\"", Some("math-style: normal")),
            ("displaystyle=\"false\"", Some("math-style: compact")),
            ("displaystyle=\"\"", None),
            ("scriptlevel=\"2\"", Some("math-depth: 2")),
            ("scriptlevel=\"+1\"", Some("math-depth: add(1)")),
            ("scriptlevel=\"-1\"", Some("math-depth: add(-1)")),
            ("scriptlevel=\"one\"", None),
            ("scriptlevel=\"+\"", None),
            (
                "scriptlevel=\"99999999999\"",
                Some("math-depth: 2147483647"),
            ),
            ("mathvariant=\"normal\"", Some("text-transform: none")),
            ("mathvariant=\"bold\"", None),
        ] {
            assert_eq!(hinted(attributes).as_deref(), expected, "{attributes}");
        }
    }

    /// `mathvariant` is inherited from an `mstyle` or the `math`, as MathML 3
    /// had it: an upright one leaves an identifier's letter as it is.
    #[test]
    fn a_variant_is_inherited_from_a_style_round_the_token() {
        let reading = formula(
            "<mstyle mathvariant=\"normal\"><mi id=\"plain\">x</mi>\
             <mstyle mathvariant=\"bold\"><mi id=\"bold\">x</mi></mstyle></mstyle>\
             <mi id=\"after\">x</mi>",
        );
        let transform = |id: &str| style(&reading, id).text_transform;
        assert_eq!(transform("plain"), TextTransform::None);
        assert_eq!(transform("after"), TextTransform::MathAuto);
        assert_eq!(
            tokens(&reading),
            ["x", "\u{1D431}", "\u{1D465}"],
            "upright, bold and italic"
        );
    }

    /// The text of every token of the one formula of a document, in order.
    #[track_caller]
    fn tokens(reading: &Reading) -> Vec<String> {
        fn walk(node: &MathNode, out: &mut Vec<String>) {
            match node.element() {
                // One that holds a box has no text of its own.
                MathElement::Token { .. } if !node.children().is_empty() => {}
                MathElement::Token { text, .. } => out.push(text.clone()),
                MathElement::Operator(operator) => out.push(operator.text.clone()),
                _ => {}
            }
            for child in node.children() {
                match child {
                    MathChild::Math(child) => walk(child, out),
                    MathChild::Box { .. } => out.push("box".to_owned()),
                }
            }
        }
        fn find(node: &BoxNode) -> Option<&MathNode> {
            match &node.content {
                Content::Math(formula) => Some(formula),
                Content::Children(children) => children.iter().find_map(find),
                _ => None,
            }
        }
        let mut out = Vec::new();
        walk(find(&reading.tree).expect("a formula"), &mut out);
        out
    }

    /// Every character of a formula is in the tree: a token with an element in
    /// it is a box of ordinary text, text where MathML has none is a token's,
    /// an element an author displays otherwise is a box, and a fenced list is
    /// written out.
    #[test]
    fn no_character_of_a_formula_is_lost() {
        let markup = |inside: &str| {
            format!("<math xmlns=\"http://www.w3.org/1998/Math/MathML\">{inside}</math>")
        };
        for (sheet, inside, expected) in [
            ("", "<mi> x </mi>\n<mo>+</mo>", &["\u{1D465}", "+"][..]),
            (
                "",
                "<mtext>a <b xmlns=\"http://www.w3.org/1999/xhtml\">b</b></mtext><mn>1</mn>",
                &["box", "1"],
            ),
            ("", "<mrow>stray<mn>1</mn></mrow>", &["stray", "1"]),
            (
                "mrow { display: inline-block }",
                "<mrow><mn>1</mn></mrow><mn>2</mn>",
                &["box", "2"],
            ),
            (
                "mi::after { content: '!' }",
                "<mi>x</mi><mn>2</mn>",
                &["box", "2"],
            ),
            (
                "",
                "<mfenced open=\"[\" separators=\"|;\"><mn>1</mn><mn>2</mn><mn>3</mn>\
                 <mn>4</mn></mfenced>",
                &["[", "1", "|", "2", ";", "3", ";", "4", ")"],
            ),
            (
                "",
                "<ms>q</ms><ms lquote=\"&#xAB;\" rquote=\"&#xBB;\"> q </ms>\
                 <ms rquote=\"\">q</ms><unknown><mn>1</mn></unknown>",
                &["q", "\u{AB}q\u{BB}", "\"q", "1"],
            ),
        ] {
            assert_eq!(tokens(&read(sheet, &markup(inside))), expected, "{inside}");
        }
    }

    /// Only a mathematics face is called one, so a family so named asks for
    /// one: the book's own first, and then the one there is.
    #[test]
    fn a_family_named_math_asks_for_a_mathematics_face() {
        let named = |name: &str| FontFamily::Named(name.to_owned());
        for (written, expected) in [
            (
                vec![named("Cambria Math"), named("Georgia"), FontFamily::Serif],
                vec![
                    named("Cambria Math"),
                    FontFamily::Math,
                    named("Georgia"),
                    FontFamily::Serif,
                ],
            ),
            (vec![FontFamily::Math], vec![FontFamily::Math]),
            (
                vec![named("STIXTwoMath")],
                vec![named("STIXTwoMath"), FontFamily::Math],
            ),
            (vec![named("Math Sans")], vec![named("Math Sans")]),
            (vec![named("Georgia")], vec![named("Georgia")]),
        ] {
            let mut families = written;
            name_mathematics(&mut families);
            assert_eq!(families, expected);
        }
    }
}
