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
//! under one — a table, the HTML inside an `mtext`, an element an author gave
//! another `display` — is a box the flow lays out. A table's rows and entries
//! are its boxes, and what an entry holds is a formula's row again (3.5).

use std::collections::HashMap;
use std::ops::Range;

use tinker_pdf_css::cascade::ComputedStyle;
use tinker_pdf_css::property::{Display, FontFamily};
use tinker_pdf_css::selector::PseudoElement;
use tinker_pdf_layout::math::letters::Variant;
use tinker_pdf_layout::math::{self, MathChild, MathElement, MathLength, MathNode};
use tinker_pdf_layout::{BoxNode, Content};

use super::read::{build_into, cell_span, inline_box, pseudo_box, Build};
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
/// `lightYellow` is by its value, and `mtable`'s `inline-table` is the `table`
/// it is as a part of a formula, which places it among its other parts. A row
/// with a label, which MathML 3 has and Core does not, is a row.
fn of_type(name: &str) -> Option<&'static str> {
    Some(match name {
        "math" => MATH,
        "merror" => "border: 1px solid red; background-color: #ffffe0",
        "mphantom" => "visibility: hidden",
        "mi" => "text-transform: math-auto",
        "mfrac" => "padding-left: 1px; padding-right: 1px",
        "mroot" | "msqrt" => COMPACT_SHIFT,
        "mtable" => "display: table; math-style: compact",
        "mtr" | "mlabeledtr" => "display: table-row",
        "mtd" => "display: table-cell; text-align: center; padding: 0.5ex 0.4em",
        _ => return None,
    })
}

/// What `display: math` is on a table, a row and an entry (4.1), which CSS lays
/// out and not their own notation.
fn tabular(name: &str) -> Option<Display> {
    Some(match name {
        "mtable" => Display::Table,
        "mtr" | "mlabeledtr" => Display::TableRow,
        "mtd" => Display::TableCell,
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

/// A list of words, one for each column or row, as the declaration each stands
/// for; `None` for one that is none of the attribute's.
type Words = Vec<Option<&'static str>>;

/// The attributes MathML 3 aligns, rules and spaces a table's entries by
/// (3.5.1.2, 3.5.2.2, 3.5.4.2) and Core leaves to CSS, on a table or a row of
/// one.
struct Lists {
    column_align: Words,
    row_align: Words,
    column_lines: Words,
    row_lines: Words,
    /// The space between two columns, half of which each is padded by.
    column_spacing: Vec<Option<String>>,
    row_spacing: Vec<Option<String>>,
    /// The space between a table and its frame, beside it and over and under
    /// it; none where it has no frame.
    frame_spacing: Vec<Option<String>>,
    column_width: Vec<Option<String>>,
    /// How many elements it holds: a table's rows.
    parts: usize,
}

impl Lists {
    fn of(node: &Node) -> Lists {
        let words = |name: &str, read: fn(&str) -> Option<&'static str>| {
            let value = node.attr(name).unwrap_or_default();
            value.split_whitespace().map(read).collect()
        };
        // Each a `part` of a length, whose percentages are of the default the
        // attribute has, in ems.
        let lengths = |name: &str, part: f64, defaults: [Option<f64>; 2]| {
            let value = node.attr(name).unwrap_or_default();
            let lengths = value.split_whitespace().zip(defaults.into_iter().cycle());
            let css = |(value, default)| css_length(MathLength::read(value)?, part, default);
            lengths.map(css).collect()
        };
        Lists {
            column_align: words("columnalign", column_align),
            row_align: words("rowalign", row_align),
            column_lines: words("columnlines", |word| match word {
                "solid" => Some("border-left: 1px solid"),
                "dashed" => Some("border-left: 1px dashed"),
                _ => None,
            }),
            row_lines: words("rowlines", |word| match word {
                "solid" => Some("border-top: 1px solid"),
                "dashed" => Some("border-top: 1px dashed"),
                _ => None,
            }),
            column_spacing: lengths("columnspacing", 0.5, [Some(0.8); 2]),
            row_spacing: lengths("rowspacing", 0.5, [Some(0.5); 2]),
            frame_spacing: match framed(node) {
                Some(_) => lengths("framespacing", 1.0, [Some(0.4), Some(0.25)]),
                None => Vec::new(),
            },
            column_width: lengths("columnwidth", 1.0, [None; 2]),
            parts: node
                .children
                .iter()
                .filter(|child| matches!(child, Child::Element(_)))
                .count(),
        }
    }

    /// The word for the column or the row `at`: the last again where there are
    /// fewer.
    fn at<W>(words: &[Option<W>], at: usize) -> Option<&W> {
        words.get(at).or(words.last())?.as_ref()
    }
}

/// A `part` of a length that is no less than nothing, as CSS writes it, a
/// percentage being of `default` ems and no length where it has none.
fn css_length(length: MathLength, part: f64, default: Option<f64>) -> Option<String> {
    let (number, unit) = match length {
        MathLength::Px(px) => (px, "px"),
        MathLength::Em(em) => (em, "em"),
        MathLength::Percent(percent) => (default? * percent / 100.0, "em"),
    };
    Some(format!("{}{unit}", (number * part).max(0.0)))
}

/// The frame of an `mtable`.
fn framed(node: &Node) -> Option<&'static str> {
    match node.attr("frame").map(str::trim) {
        _ if node.name != "mtable" => None,
        Some("solid") => Some("border: 1px solid"),
        Some("dashed") => Some("border: 1px dashed"),
        _ => None,
    }
}

fn column_align(word: &str) -> Option<&'static str> {
    Some(match word {
        "left" => "text-align: left",
        "center" => "text-align: center",
        "right" => "text-align: right",
        _ => return None,
    })
}

/// `axis` is the baseline, since the entries of a row have one axis over it.
fn row_align(word: &str) -> Option<&'static str> {
    Some(match word {
        "top" => "vertical-align: top",
        "bottom" => "vertical-align: bottom",
        "center" => "vertical-align: middle",
        "baseline" | "axis" => "vertical-align: baseline",
        _ => return None,
    })
}

/// Where an entry stands in its table: the rows and the columns it is over, from
/// one to the one after the last, as its own row counts them. The label of a row
/// that has one is in no column.
struct Entry {
    rows: Range<usize>,
    columns: Option<Range<usize>>,
}

/// What the attributes of an entry, its row and its table say of it, the one
/// nearest it standing for the others.
fn of_entry(
    nodes: &[Node],
    lists: &HashMap<usize, Lists>,
    at: usize,
    entry: &Entry,
    mut rule: impl FnMut(&'static str),
) {
    let own = |name: &str, read: fn(&str) -> Option<&'static str>| {
        nodes[at].attr(name).map(str::trim).and_then(read)
    };
    let row = nodes[at].parent;
    let table = row.and_then(|row| nodes[row].parent);
    let of = |at: Option<usize>| at.and_then(|at| lists.get(&at));
    let (row, table) = (of(row), of(table));
    if let Some(columns) = &entry.columns {
        let aligned = own("columnalign", column_align)
            .or_else(|| Lists::at(&row?.column_align, columns.start).copied())
            .or_else(|| Lists::at(&table?.column_align, columns.start).copied());
        aligned.into_iter().for_each(&mut rule);
        let line = columns.start.checked_sub(1);
        line.and_then(|line| Lists::at(&table?.column_lines, line).copied())
            .into_iter()
            .for_each(&mut rule);
    }
    own("rowalign", row_align)
        .or_else(|| Lists::at(&row?.row_align, 0).copied())
        .or_else(|| Lists::at(&table?.row_align, entry.rows.start).copied())
        .into_iter()
        .for_each(&mut rule);
    let line = entry.rows.start.checked_sub(1);
    line.and_then(|line| Lists::at(&table?.row_lines, line).copied())
        .into_iter()
        .for_each(&mut rule);
}

/// The padding and the width an entry has by the spaces and the widths its table
/// states: half the space on each side of it that another entry is on, the
/// frame's on one along the table's edge.
fn room(nodes: &[Node], lists: &HashMap<usize, Lists>, at: usize, entry: &Entry) -> Option<String> {
    let row = nodes[at].parent?;
    let table = lists.get(&nodes[row].parent?)?;
    let mut out: Vec<String> = Vec::new();
    let mut say = |property: &str, length: Option<&String>| {
        out.extend(length.map(|length| format!("{property}: {length}")));
    };
    let (beside, over) = (
        Lists::at(&table.frame_spacing, 0),
        Lists::at(&table.frame_spacing, 1),
    );
    // The space before one, and the one after it where something is.
    let between = |spaces: &[Option<String>], at: usize| Lists::at(spaces, at).cloned();
    if let Some(columns) = &entry.columns {
        let left = match columns.start.checked_sub(1) {
            Some(space) => between(&table.column_spacing, space),
            None => beside.cloned(),
        };
        let right = match nodes[at].next {
            Some(_) => between(&table.column_spacing, columns.end - 1),
            None => beside.cloned(),
        };
        say("padding-left", left.as_ref());
        say("padding-right", right.as_ref());
        if columns.len() == 1 {
            say("width", Lists::at(&table.column_width, columns.start));
        }
    }
    let top = match entry.rows.start.checked_sub(1) {
        Some(space) => between(&table.row_spacing, space),
        None => over.cloned(),
    };
    let bottom = if entry.rows.end < table.parts {
        between(&table.row_spacing, entry.rows.end - 1)
    } else {
        over.cloned()
    };
    say("padding-top", top.as_ref());
    say("padding-bottom", bottom.as_ref());
    (!out.is_empty()).then(|| out.join("; "))
}

/// Gives each MathML element of a tree the rules of Appendix A that apply to
/// it where it stands ([`Node::user_agent`]), one of least specificity first,
/// and a table's entries what MathML 3's attributes say of them.
pub(super) fn attach_rules(nodes: &mut [Node]) {
    if !nodes.iter().any(Node::is_mathml) {
        return;
    }
    let mut places: Vec<Place> = Vec::with_capacity(nodes.len());
    // The `mathvariant` an `mstyle` or the `math` states for what is in it
    // (MathML 3, 3.3.4): `Some(true)` where it is `normal`.
    let mut upright: Vec<bool> = Vec::with_capacity(nodes.len());
    let mut lists: HashMap<usize, Lists> = HashMap::new();
    // The column after each entry of a row, which the next one is in.
    let mut after: Vec<usize> = vec![0; nodes.len()];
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
        let mut stated = None;
        match tabular(&node.name) {
            Some(Display::TableCell) => {
                let label = node
                    .parent
                    .is_some_and(|row| nodes[row].name == "mlabeledtr");
                let labels = place.before == 0 && label;
                let column = node.previous.map_or(0, |previous| after[previous]);
                let row = node.parent.map_or(0, |row| places[row].before);
                let span = cell_span(node, &Display::TableCell);
                let columns = column..column + span.columns.max(1) as usize;
                after[at] = if labels { 0 } else { columns.end };
                let entry = Entry {
                    // None is every row to the table's last.
                    rows: row..match span.rows {
                        0 => usize::MAX,
                        rows => row + rows as usize,
                    },
                    columns: (!labels).then_some(columns),
                };
                of_entry(nodes, &lists, at, &entry, |rule| rules.push(rule));
                stated = room(nodes, &lists, at, &entry);
            }
            Some(_) => {
                rules.extend(framed(node));
                lists.insert(at, Lists::of(node));
            }
            None => {}
        }
        nodes[at].user_agent = rules;
        nodes[at].entry = stated;
    }
}

/// `mathvariant="normal"` on an `mi` (3.2.2).
const UPRIGHT: &str = "text-transform: none";

// ---- 2.1.4 to 2.1.6 ---------------------------------------------------------

/// A MathML element's presentational hints: `dir`, `mathcolor`,
/// `mathbackground`, `mathsize`, `displaystyle`, `scriptlevel`, an `mi`'s
/// `mathvariant`, an `mtable`'s `width` and what its table states for an entry
/// ([`Node::entry`]).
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
    if node.name == "mtable" {
        let width = value("width").and_then(MathLength::read);
        let width = width.and_then(|width| css_length(width, 1.0, None));
        out.extend(width.map(|width| format!("width: {width}")));
    }
    out.extend(node.entry.clone());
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

/// Whether an element's box is this module's to make: a MathML element's whose
/// computed `display` is a math one, and a table's, a row's or an entry's
/// whatever it is.
pub(super) fn is_formulas(node: &Node, style: &ComputedStyle) -> bool {
    node.is_mathml() && (style.display.is_math() || tabular(&node.name).is_some())
}

/// The box of the element `at`, which is one of [`is_formulas`]'s and no child
/// of a formula's own: the formula it is the root of, or a part of a table.
pub(super) fn push_formula(
    out: &mut Vec<BoxNode>,
    build: &mut Build<'_>,
    at: usize,
    style: &ComputedStyle,
) {
    push_part(out, build, at, style, None);
}

/// [`push_formula`], inside what states a `variant`.
#[inline(never)]
fn push_part(
    out: &mut Vec<BoxNode>,
    build: &mut Build<'_>,
    at: usize,
    style: &ComputedStyle,
    variant: Option<Variant>,
) {
    let part = build.dom.nodes.get(at).and_then(|node| tabular(&node.name));
    if let Some(display) = part {
        push_tabular(out, build, at, style, display, variant);
        return;
    }
    let mut roots = Vec::with_capacity(1);
    push_node(&mut roots, build, at, style, variant);
    for root in roots {
        if let MathChild::Math(root) = root {
            out.push(BoxNode::math(*root));
        }
    }
}

/// A table, a row of one or an entry, whose box is CSS's: `math` on it is
/// `display`, and an entry's content is the anonymous row it generates (3.5.3).
fn push_tabular(
    out: &mut Vec<BoxNode>,
    build: &mut Build<'_>,
    at: usize,
    style: &ComputedStyle,
    display: Display,
    variant: Option<Variant>,
) {
    let Some(node) = build.dom.nodes.get(at) else {
        return;
    };
    let mut content = Vec::new();
    if display == Display::TableCell {
        let mut entry = Vec::with_capacity(node.children.len());
        push_children(&mut entry, build, at, style, variant);
        content.push(BoxNode::math(anonymous_row(style, entry, at)));
    } else {
        push_entries(&mut content, build, at, style, variant);
    }
    push_box(out, node, style, display, content, anchor(at));
}

/// What a table or a row holds. The label of a row that has one, which is its
/// first element, stands after the entries it numbers, as MathML 3 has it on
/// their right.
fn push_entries(
    out: &mut Vec<BoxNode>,
    build: &mut Build<'_>,
    at: usize,
    style: &ComputedStyle,
    variant: Option<Variant>,
) {
    let (dom, styles) = (build.dom, build.styles);
    let Some(node) = dom.nodes.get(at) else {
        return;
    };
    let first = node.children.iter().find_map(|child| match child {
        Child::Element(index) => Some(*index),
        Child::Text(_) => None,
    });
    let label = first.filter(|_| node.name == "mlabeledtr");
    let generated = |out: &mut Vec<BoxNode>, which: PseudoElement| {
        if let Some(generated) = styles.pseudo(at, which) {
            out.push(pseudo_box(generated, anchor(at)));
        }
    };
    generated(out, PseudoElement::Before);
    for child in &node.children {
        match child {
            Child::Text(text) => {
                let mut stray = Vec::new();
                push_stray(&mut stray, style, text, at);
                out.extend(stray.into_iter().filter_map(|stray| match stray {
                    MathChild::Math(stray) => Some(BoxNode::math(*stray)),
                    MathChild::Box { .. } => None,
                }));
            }
            Child::Element(index) if Some(*index) == label => {}
            Child::Element(index) => push_entry(out, build, *index, variant),
        }
    }
    if let Some(label) = label {
        push_entry(out, build, label, variant);
    }
    generated(out, PseudoElement::After);
}

/// A child of a table or of a row.
fn push_entry(out: &mut Vec<BoxNode>, build: &mut Build<'_>, at: usize, variant: Option<Variant>) {
    let (dom, styles) = (build.dom, build.styles);
    match (dom.nodes.get(at), styles.styles.get(at)) {
        (_, Some(style)) if style.display == Display::None => {}
        (Some(node), Some(style)) if is_formulas(node, style) => {
            push_part(out, build, at, style, variant);
        }
        _ => build_into(out, build, at),
    }
}

/// The box of a table, a row or an entry round what it holds.
#[inline(never)]
fn push_box(
    out: &mut Vec<BoxNode>,
    node: &Node,
    style: &ComputedStyle,
    display: Display,
    content: Vec<BoxNode>,
    anchor: u32,
) {
    let mut style = style.clone();
    if style.display.is_math() {
        style.display = display;
    }
    name_mathematics(&mut style.font_family);
    out.push(BoxNode {
        span: cell_span(node, &style.display),
        style,
        content: Content::Children(content),
        anchor: Some(anchor),
        marker: None,
    });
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
        push_children(&mut children, build, at, style, inherited);
    }
    let text = if token && children.is_empty() {
        text_of(node)
    } else {
        String::new()
    };
    push_element(out, node, style, children, &text, variant, anchor(at));
}

/// What an element of a formula that holds elements holds.
fn push_children(
    out: &mut Vec<MathChild>,
    build: &mut Build<'_>,
    at: usize,
    style: &ComputedStyle,
    variant: Option<Variant>,
) {
    let Some(node) = build.dom.nodes.get(at) else {
        return;
    };
    push_generated(out, build, at, PseudoElement::Before);
    for child in &node.children {
        match child {
            Child::Text(text) => push_stray(out, style, text, at),
            Child::Element(index) => push_child(out, build, *index, variant),
        }
    }
    push_generated(out, build, at, PseudoElement::After);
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
    let Some(node) = build.dom.nodes.get(at) else {
        return;
    };
    if style.display == Display::None {
        return;
    }
    let part = tabular(&node.name).filter(|_| node.is_mathml());
    if part.is_none() && node.is_mathml() && style.display.is_math() {
        push_node(out, build, at, style, variant);
        return;
    }
    let mut boxes = Vec::with_capacity(1);
    match part {
        Some(display) => push_tabular(&mut boxes, build, at, style, display, variant),
        None => build_into(&mut boxes, build, at),
    }
    // 3.5.1: one that an author displays otherwise is no table, and stands
    // as any other box does.
    let table = node.is_mathml() && node.name == "mtable";
    out.extend(boxes.into_iter().map(|node| MathChild::Box {
        centred: table && node.style.display == Display::Table,
        node: Box::new(node),
        space_like: false,
    }));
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
    // The token's line goes with its text (CSS 2.2 §16.3.1), which is this box's here.
    block.text_decoration = style.text_decoration;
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
    let node = MathNode::new(element, anonymous(style), Vec::new());
    out.push(node.with_anchor(anchor(at)).into());
}

/// The row an entry generates round what it holds (3.5.3).
#[inline(never)]
fn anonymous_row(style: &ComputedStyle, children: Vec<MathChild>, at: usize) -> MathNode {
    MathNode::new(MathElement::Row, anonymous(style), children).with_anchor(anchor(at))
}

/// The style of what an element of a formula generates (3.1.3).
fn anonymous(style: &ComputedStyle) -> ComputedStyle {
    let mut style = math::anonymous(style);
    name_mathematics(&mut style.font_family);
    style
}

fn boxed(node: BoxNode) -> MathChild {
    MathChild::Box {
        node: Box::new(node),
        space_like: false,
        centred: false,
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
    use tinker_pdf_css::property::{
        BorderStyle, Color, LengthPercentage, MathShift, MathStyle, Side, Size, TextAlign,
        TextTransform, VerticalAlign, Visibility,
    };
    use tinker_pdf_css::{parser, Budget, NoImports};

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

    /// The text of every token under an element of a formula, in order, and a
    /// word for each box.
    fn words(node: &MathNode, out: &mut Vec<String>) {
        match node.element() {
            // One that holds a box has no text of its own.
            MathElement::Token { .. } if !node.children().is_empty() => {}
            MathElement::Token { text, .. } => out.push(text.clone()),
            MathElement::Operator(operator) => out.push(operator.text.clone()),
            _ => {}
        }
        for child in node.children() {
            match child {
                MathChild::Math(child) => words(child, out),
                MathChild::Box { .. } => out.push("box".to_owned()),
            }
        }
    }

    /// The first formula of a document.
    #[track_caller]
    fn root(reading: &Reading) -> &MathNode {
        fn find(node: &BoxNode) -> Option<&MathNode> {
            match &node.content {
                Content::Math(formula) => Some(formula),
                Content::Children(children) => children.iter().find_map(find),
                _ => None,
            }
        }
        find(&reading.tree).expect("a formula")
    }

    /// The text of every token of the one formula of a document, in order.
    #[track_caller]
    fn tokens(reading: &Reading) -> Vec<String> {
        let mut out = Vec::new();
        words(root(reading), &mut out);
        out
    }

    /// 3.5: a table is a box of the flow's whose middle the formula places,
    /// round rows and entries that are, an entry round one row of the formula;
    /// what stands in a row and is no entry is a formula of its own, and a
    /// row's label comes after what it numbers.
    #[test]
    fn a_tables_parts_are_boxes_round_rows_of_the_formula() {
        fn shape(node: &BoxNode) -> String {
            match &node.content {
                Content::Math(formula) => {
                    let mut out = Vec::new();
                    words(formula, &mut out);
                    out.join(" ")
                }
                Content::Children(children) => {
                    let children: Vec<String> = children.iter().map(shape).collect();
                    format!("{:?}[{}]", node.style.display, children.join(", "))
                }
                _ => "text".to_owned(),
            }
        }
        let table = "<mtable>\n<mtr>\n<mtd columnspan=\"2\" rowspan=\"3\" colspan=\"9\">\
                     <mn>1</mn><mo>+</mo></mtd><mi>x</mi>stray</mtr></mtable>";
        let labelled = "<mtable><mlabeledtr><mtd><mtext>(1)</mtext></mtd><mtd><mi>x</mi></mtd>\
                        </mlabeledtr></mtable>";
        let whole = "Table[TableRow[TableCell[1 +], \u{1D465}, stray]]";
        for (sheet, inside, expected, centred) in [
            ("", table, whole, true),
            // 4.1: `math` on them is what they are.
            ("mtable, mtr, mtd { display: math }", table, whole, true),
            (
                "mtable { display: inline-block }",
                table,
                "InlineBlock[TableRow[TableCell[1 +], \u{1D465}, stray]]",
                false,
            ),
            (
                "",
                labelled,
                "Table[TableRow[TableCell[\u{1D465}], TableCell[(1)]]]",
                true,
            ),
            ("", "<mtd><mn>1</mn></mtd>", "TableCell[1]", false),
            // What stands for nothing in it is not there.
            (
                "mi { display: none }",
                "<mtable><mtr><mtd><mi>x</mi></mtd><mi>x</mi></mtr></mtable>",
                "Table[TableRow[TableCell[]]]",
                true,
            ),
        ] {
            let markup =
                format!("<math xmlns=\"http://www.w3.org/1998/Math/MathML\">{inside}</math>");
            let reading = read(sheet, &markup);
            let [MathChild::Box {
                node, centred: is, ..
            }] = root(&reading).children()
            else {
                panic!("{inside} is no box");
            };
            assert_eq!((shape(node).as_str(), *is), (expected, centred), "{sheet}");
        }
        // 3.5.1 to 3.5.3's rules, and an entry's spans by its own names.
        let reading = formula(
            "<mtable id=\"table\"><mtr><mtd id=\"entry\" columnspan=\"2\" rowspan=\"3\"/>\
             </mtr></mtable>",
        );
        assert_eq!(style(&reading, "table").math_style, MathStyle::Compact);
        let entry = style(&reading, "entry");
        assert_eq!(entry.text_align, TextAlign::Center);
        let px = LengthPercentage::Px;
        // The document is set at a hundred pixels, and an `ex` is half an em.
        assert_eq!(
            (entry.padding.top, entry.padding.left),
            (px(25.0), px(40.0))
        );
        assert_eq!(
            (entry.padding.bottom, entry.padding.right),
            (px(25.0), px(40.0))
        );
        let at = reading.dom.nodes.iter().find(|node| node.name == "mtd");
        let span = cell_span(at.expect("the entry"), &Display::TableCell);
        assert_eq!((span.columns, span.rows), (2, 3));
    }

    /// MathML 3's words for a table's entries: a list has one for each column
    /// or row, its last standing for the rest, and what is nearest an entry
    /// says it.
    #[test]
    fn a_tables_attributes_align_and_rule_its_entries() {
        let table = "<mtable id=\"t\" columnalign=\"left right\" rowalign=\"top bottom\" \
                     columnlines=\"none solid\" rowlines=\"dashed\" frame=\"solid\">\
                     <mtr><mtd id=\"a\"/><mtd id=\"b\"/><mtd id=\"c\"/></mtr>\
                     <mtr columnalign=\"right\" rowalign=\"center\"><mtd id=\"d\" columnspan=\"2\"/>\
                     <mtd id=\"e\" columnalign=\"center\" rowalign=\"baseline\"/></mtr>\
                     <mlabeledtr><mtd id=\"label\"/><mtd id=\"f\"/></mlabeledtr></mtable>";
        let reading = formula(table);
        let (none, solid, dashed) = (
            (0.0, BorderStyle::None),
            (1.0, BorderStyle::Solid),
            (1.0, BorderStyle::Dashed),
        );
        for (id, across, down, left, top) in [
            ("a", TextAlign::Left, VerticalAlign::Top, none, none),
            ("b", TextAlign::Right, VerticalAlign::Top, none, none),
            ("c", TextAlign::Right, VerticalAlign::Top, solid, none),
            ("d", TextAlign::Right, VerticalAlign::Middle, none, dashed),
            (
                "e",
                TextAlign::Center,
                VerticalAlign::Baseline,
                solid,
                dashed,
            ),
            (
                "label",
                TextAlign::Center,
                VerticalAlign::Bottom,
                none,
                dashed,
            ),
            ("f", TextAlign::Left, VerticalAlign::Bottom, none, dashed),
        ] {
            let style = style(&reading, id);
            let line = |side: Side| (style.border_width.get(side), style.border_style.get(side));
            assert_eq!(
                (
                    style.text_align,
                    style.vertical_align,
                    line(Side::Left),
                    line(Side::Top)
                ),
                (across, down, left, top),
                "{id}"
            );
            assert_eq!(
                (line(Side::Right), line(Side::Bottom)),
                (none, none),
                "{id}"
            );
        }
        let frame = style(&reading, "t");
        assert_eq!(frame.border_width.bottom, 1.0);
        assert_eq!(frame.border_color.bottom, frame.color);
        // An author's sheet is over them, as it is over the rest.
        let reading = read(
            "mtd { text-align: justify; border: none }",
            &format!("<math xmlns=\"http://www.w3.org/1998/Math/MathML\">{table}</math>"),
        );
        let entry = style(&reading, "e");
        assert_eq!(entry.text_align, TextAlign::Justify);
        assert_eq!(entry.border_style.left, BorderStyle::None);
    }

    /// MathML 3's spaces and widths: half the space between two entries is each
    /// one's padding, the frame's is the padding of those along the edges, which
    /// is Core's own where there is no frame, and a column's width is that of an
    /// entry in it alone.
    #[test]
    fn a_tables_spaces_are_its_entries_padding() {
        let table = |frame: &str| {
            format!(
                "<mtable id=\"t\" columnspacing=\"1em 0\" rowspacing=\"20px\" \
                 framespacing=\"0.1em 200%\" columnwidth=\"auto 3em\" width=\"5in\" {frame}>\
                 <mtr><mtd id=\"a\"/><mtd id=\"b\"/><mtd id=\"c\" rowspan=\"2\"/></mtr>\
                 <mtr><mtd id=\"d\" columnspan=\"2\"/></mtr>\
                 <mlabeledtr><mtd id=\"label\"/><mtd id=\"e\"/><mtd id=\"f\"/></mlabeledtr>\
                 </mtable>"
            )
        };
        // The document is set at a hundred pixels, where Core's padding is
        // forty beside an entry and twenty-five over and under it.
        for (frame, beside, over) in [("frame=\"solid\"", 10.0, 50.0), ("", 40.0, 25.0)] {
            let reading = formula(&table(frame));
            for (id, [top, right, bottom, left], width) in [
                ("a", [over, 50.0, 10.0, beside], None),
                ("b", [over, 0.0, 10.0, 50.0], Some(300.0)),
                ("c", [over, beside, 10.0, 0.0], Some(300.0)),
                ("d", [10.0, beside, 10.0, beside], None),
                ("label", [10.0, 40.0, over, 40.0], None),
                ("e", [10.0, 50.0, over, beside], None),
                ("f", [10.0, beside, over, 50.0], Some(300.0)),
            ] {
                let style = style(&reading, id);
                let sides = [Side::Top, Side::Right, Side::Bottom, Side::Left];
                let expected = [top, right, bottom, left].map(LengthPercentage::Px);
                assert_eq!(sides.map(|side| style.padding.get(side)), expected, "{id}");
                let width = width.map_or(Size::Auto, |px| Size::Length(LengthPercentage::Px(px)));
                assert_eq!(style.width, width, "{id}");
            }
            let whole = Size::Length(LengthPercentage::Px(480.0));
            assert_eq!(style(&reading, "t").width, whole);
        }
        // To the last of the rows an entry is along the edge, a length that is
        // no space is none, and an author's sheet is over them.
        let reading = read(
            "#b { padding: 1px }",
            "<math xmlns=\"http://www.w3.org/1998/Math/MathML\">\
             <mtable rowspacing=\"40px -2em\" columnspacing=\"wide\" width=\"50%\" id=\"t\">\
             <mtr><mtd id=\"a\" rowspan=\"0\"/><mtd id=\"b\"/></mtr>\
             <mtr><mtd id=\"c\"/></mtr><mtr><mtd id=\"d\"/></mtr></mtable></math>",
        );
        let px = LengthPercentage::Px;
        let down = |id: &str| {
            let padding = style(&reading, id).padding;
            (padding.top, padding.bottom)
        };
        assert_eq!(down("a"), (px(25.0), px(25.0)));
        assert_eq!(down("b"), (px(1.0), px(1.0)));
        assert_eq!(down("c"), (px(20.0), px(0.0)));
        assert_eq!(down("d"), (px(0.0), px(25.0)));
        assert_eq!(style(&reading, "a").padding.right, px(40.0));
        assert_eq!(style(&reading, "t").width, Size::Auto);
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
