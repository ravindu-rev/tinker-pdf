//! The elements of a formula's Presentation MathML, written as markup, and the
//! canonical form two pieces of markup are compared in
//! (`docs/design/math-extraction.md`, "The canonical form").

use tinker_pdf_unicode::math::letters::{self, Variant};
use tinker_pdf_unicode::math::operators::{axis, entry, lookup, Form};
use tinker_pdf_unicode::math::StretchAxis;
use tinker_pdf_unicode::math::{boolean, is_invisible_operator, MathLength};
use tinker_pdf_xml::{Doctype, Event, Limits, Source};

use super::MAX_MATH_DEPTH;
use crate::form_data::{escape_xml, xml_char};

/// One element of a formula's Presentation MathML: a token, which holds text,
/// or one that holds others.
///
/// The letters that a formula is about, for an index of a book's signs:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, FromHtml, PageBox};
/// use tinker_pdf::math::{MathElement, MathOptions};
///
/// fn letters(element: &MathElement, into: &mut Vec<String>) {
///     if element.name == "mi" {
///         into.push(element.text.clone());
///     }
///     for child in &element.children {
///         letters(child, into);
///     }
/// }
///
/// # let html = "<p><math><mi>y</mi><mo>=</mo><msup><mi>x</mi><mn>2</mn></msup></math></p>";
/// # let (builder, _) = DocumentBuilder::from_html(html, "", PageBox::new(300.0, 200.0))?;
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let formula = page.math(&MathOptions::default()).remove(0);
/// let mut found = Vec::new();
/// letters(&formula.tree.ok_or("it was not read")?, &mut found);
/// assert_eq!(found, ["y", "x"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MathElement {
    /// Its name in the MathML namespace: `mrow`, `mi`.
    pub name: String,
    /// Its attributes, each with its value.
    pub attributes: Vec<(String, String)>,
    /// What a token says; empty for any other element.
    pub text: String,
    /// What it holds; empty for a token.
    pub children: Vec<MathElement>,
}

impl MathElement {
    /// A token.
    pub(super) fn token(name: &str, text: impl Into<String>) -> MathElement {
        MathElement {
            name: name.to_owned(),
            text: text.into(),
            ..MathElement::default()
        }
    }

    /// An element that holds `children`.
    pub(super) fn holding(name: &str, children: Vec<MathElement>) -> MathElement {
        MathElement {
            name: name.to_owned(),
            children,
            ..MathElement::default()
        }
    }

    pub(super) fn with(mut self, attribute: &str, value: &str) -> MathElement {
        self.attributes
            .push((attribute.to_owned(), value.to_owned()));
        self
    }

    /// The value of the attribute `name`, where it is stated.
    pub(super) fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, value)| value.as_str())
    }

    /// Whether it says that the formula it is stands on lines of its own.
    pub(super) fn is_displayed(&self) -> bool {
        self.attribute("display")
            .is_some_and(|display| display.trim().eq_ignore_ascii_case("block"))
    }

    /// Its markup, with the declaration of its namespace where `declared`.
    pub(super) fn write(&self, declared: bool, out: &mut String) {
        out.push('<');
        out.push_str(&self.name);
        let mut attribute = |name: &str, value: &str| {
            out.push(' ');
            out.push_str(name);
            out.push_str("=\"");
            escape_xml(out, &carried(value), true);
            out.push('"');
        };
        if declared {
            attribute("xmlns", crate::MATHML_NAMESPACE);
        }
        for (name, value) in &self.attributes {
            attribute(name, value);
        }
        if self.text.is_empty() && self.children.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        escape_xml(out, &carried(&self.text), false);
        for child in &self.children {
            child.write(false, out);
        }
        out.push_str("</");
        out.push_str(&self.name);
        out.push('>');
    }
}

/// The characters of `text` that XML can carry.
fn carried(text: &str) -> String {
    text.chars().filter(|c| xml_char(*c)).collect()
}

/// Whether an element of this name holds text that is drawn, and no other
/// element (MathML Core 3.2).
pub(super) fn is_token(name: &str) -> bool {
    matches!(name, "mi" | "mn" | "mo" | "mtext" | "ms")
}

/// An element with how deep it nests, itself counted.
#[derive(Clone, Debug, Default)]
pub(super) struct Nested {
    pub(super) element: MathElement,
    pub(super) depth: usize,
}

impl Nested {
    /// `element` round what nests `inside` deep, or, where that is past
    /// `deepest`, [`MAX_MATH_DEPTH`] where nobody set another number, its tokens
    /// side by side; and then `deep` says so.
    pub(super) fn round(
        element: MathElement,
        inside: usize,
        deepest: usize,
        deep: &mut bool,
    ) -> Nested {
        // The formula's own element stands round it.
        if inside + 1 < deepest {
            return Nested {
                element,
                depth: inside + 1,
            };
        }
        *deep = true;
        let mut tokens = Vec::new();
        let mut left = vec![element];
        while let Some(mut next) = left.pop() {
            if is_token(&next.name) {
                tokens.push(next);
            } else {
                next.children.reverse();
                left.append(&mut next.children);
            }
        }
        Nested {
            element: MathElement::holding("mrow", tokens),
            depth: 2,
        }
    }
}

/// `mathml`, one element of MathML and what it holds, in the form in which two
/// formulas that are drawn alike read alike; `None` where it is no well-formed
/// XML, or nests deeper than [`MAX_MATH_DEPTH`].
///
/// Whether two people wrote the same formula, however each of them wrote it down:
///
/// ```
/// use tinker_pdf::math::canonical;
///
/// let one = "<math><mrow><mi>x</mi></mrow><mo>-</mo><mn>1</mn></math>";
/// let other = "<math><mi>x</mi><mspace width='1em'/><mo>−</mo><mn>1</mn></math>";
/// assert_eq!(canonical(one), canonical(other));
/// assert_ne!(canonical(one), canonical("<math><mi>x</mi><mo>+</mo><mn>1</mn></math>"));
/// assert_eq!(canonical("<math><mi>x</math>"), None, "it is no markup");
/// ```
///
/// What the form leaves out is what a page does not say:
///
/// - **grouping**: an `mrow` inside a row is its children, one of a single
///   child is that child, and `mstyle`, `mpadded`, `maction` and `semantics` are
///   what they show;
/// - **what draws nothing**: `mspace`, `mphantom`, annotations, the invisible
///   operators, an empty script, the empty cells after a row's last, a row or a
///   column of a table that holds nothing, the table round one cell, control
///   characters, and the white space between elements and round a token's text;
/// - **spelling**: an `mfenced` is the row of its fences and what they enclose;
///   scripts set one after another on one base are one `mmultiscripts`, those
///   at one height with nothing between them at the other one script, and a
///   single pair of them after it an `msub`, an `msup` or an `msubsup`; limits
///   that MathML moves beside their operator, where the formula is not
///   displayed, are the scripts they are drawn as; what stands in a table
///   outside a row or a cell is one, and a row's label none; `-` in an `mo` is
///   the minus it is drawn as; a letter styled by `mathvariant` is the character
///   that is that style; and one in the italic a lone letter is drawn in is the
///   plain letter;
/// - **attributes**, but for `display="block"`, `linethickness` where it is
///   nothing, `accent` and `accentunder` where they are true,
///   `mathvariant="normal"` on a lone letter that would be drawn italic, and
///   `stretchy` where it says other than the operator dictionary does of the
///   operator where it stands and that shows: where what a delimiter encloses,
///   or the row another operator stands in, is taller than tokens and their
///   scripts are.
#[must_use]
pub fn canonical(mathml: &str) -> Option<String> {
    let outside = Standing {
        form: Form::Infix,
        displayed: false,
        aligned: false,
    };
    let mut out = String::new();
    single(parse(mathml)?, outside).write(false, &mut out);
    Some(out)
}

/// `element` in the form of [`canonical`], but that a table says how its
/// columns are set where they are not centred.
pub(super) fn reduced(element: MathElement) -> MathElement {
    let outside = Standing {
        form: Form::Infix,
        displayed: false,
        aligned: true,
    };
    single(element, outside)
}

/// The element `mathml` is and everything in it.
pub(super) fn parse(mathml: &str) -> Option<MathElement> {
    let source = Source::new(mathml.as_bytes()).ok()?;
    let limits = Limits {
        max_depth: MAX_MATH_DEPTH,
        ..Limits::DEFAULT
    };
    let mut open: Vec<MathElement> = Vec::new();
    let mut root = None;
    for event in source.reader_with(&limits, Doctype::Refuse) {
        match event.ok()? {
            Event::Start(element) => open.push(MathElement {
                name: element.local().to_owned(),
                attributes: element
                    .attributes()
                    .iter()
                    .filter(|attribute| attribute.namespace().is_none())
                    .map(|attribute| (attribute.local().to_owned(), attribute.value().to_owned()))
                    .collect(),
                ..MathElement::default()
            }),
            // An element of another language in a token is the token's text.
            Event::Text(text) | Event::Cdata(text) => {
                let token = open.iter_mut().rev().find(|open| is_token(&open.name));
                if let Some(token) = token {
                    token.text.push_str(&text);
                }
            }
            Event::End(_) => {
                let done = open.pop()?;
                match open.last_mut() {
                    Some(parent) => parent.children.push(done),
                    None => root = Some(done),
                }
            }
            Event::Comment(_) | Event::Instruction { .. } => {}
        }
    }
    root
}

/// What an element is told by where it stands.
#[derive(Clone, Copy, Debug)]
struct Standing {
    /// The form of the operator it is, or is made on (MathML Core 3.2.4.2).
    form: Form,
    /// Whether the formula is displayed there (MathML Core 2.1.7).
    displayed: bool,
    /// Whether a table is to say how its columns are set.
    aligned: bool,
}

impl Standing {
    /// Where child `index` of the element `name` stands, that itself stands
    /// here.
    fn inside(self, name: &str, index: usize) -> Standing {
        let scripts = is_scripted(name);
        Standing {
            form: match index {
                0 if scripts || name == "mfrac" => self.form,
                _ if scripts => Form::Postfix,
                _ => Form::Infix,
            },
            displayed: self.displayed && displays(name, index),
            ..self
        }
    }
}

/// Whether child `index` of the element `name` is displayed where that is
/// (MathML Core, appendix A).
fn displays(name: &str, index: usize) -> bool {
    match name {
        "mfrac" | "mtable" => false,
        "mroot" => index == 0,
        _ => !is_scripted(name) || index == 0,
    }
}

/// Whether the element `name` sets what follows its first child as scripts or
/// limits of it.
pub(super) fn is_scripted(name: &str) -> bool {
    matches!(
        name,
        "msub" | "msup" | "msubsup" | "munder" | "mover" | "munderover" | "mmultiscripts"
    )
}

/// Whether the element `name` has as many of `children` as it is defined for; one
/// that has not is laid out as a row (MathML Core 3.1.5.1).
fn is_whole(name: &str, children: &[MathElement]) -> bool {
    let count = children.len();
    match name {
        "mfrac" | "mroot" | "msub" | "msup" | "munder" | "mover" => count == 2,
        "msubsup" | "munderover" => count == 3,
        // A base, and its scripts two by two on each side.
        "mmultiscripts" => {
            let divides = |child: &MathElement| child.name == "mprescripts";
            match children.iter().position(divides) {
                Some(at) => at % 2 == 1 && (count - at) % 2 == 1,
                None => count % 2 == 1,
            }
        }
        _ => true,
    }
}

/// What `element` amounts to in the row it stands in: nothing, itself, or what
/// it groups.
fn reduce(mut element: MathElement, at: Standing) -> Vec<MathElement> {
    let children = std::mem::take(&mut element.children);
    let name = element.name.as_str();
    let displayed = match name {
        "math" => element.is_displayed(),
        "mtable" => false,
        _ => at.displayed,
    };
    let at = Standing {
        displayed: boolean(element.attribute("displaystyle")).unwrap_or(displayed),
        ..at
    };
    if !is_whole(name, &children) {
        return row(children, at);
    }
    match name {
        "mrow" | "mstyle" | "mpadded" => row(children, at),
        "semantics" | "maction" => match children.into_iter().next() {
            Some(shown) => reduce(shown, at),
            None => Vec::new(),
        },
        "mspace" | "mphantom" | "annotation" | "annotation-xml" | "maligngroup" | "malignmark" => {
            Vec::new()
        }
        "mfenced" => row(fenced(&element, children), at),
        "mtable" => table(&element, children, at),
        name if is_token(name) => token(&element, at.form).into_iter().collect(),
        "math" | "msqrt" | "menclose" | "merror" => {
            let form = Form::Infix;
            let whole = MathElement::holding(name, row(children, Standing { form, ..at }));
            vec![if name == "math" && element.is_displayed() {
                whole.with("display", "block")
            } else {
                whole
            }]
        }
        _ => {
            // Asked of the base as it stands: what it is reduced to does not say.
            let moved = matches!(name, "munder" | "mover" | "munderover")
                && !at.displayed
                && children.first().is_some_and(|base| moves(base, at.form));
            let mut parts = Vec::with_capacity(children.len());
            for (index, child) in children.into_iter().enumerate() {
                parts.push(single(child, at.inside(name, index)));
            }
            vec![built(&element, parts, moved)]
        }
    }
}

/// The element `element` of `parts`, its children in the canonical form, in that
/// form itself; `moved` where its limits are drawn as scripts.
fn built(element: &MathElement, parts: Vec<MathElement>, moved: bool) -> MathElement {
    let name = element.name.as_str();
    let is_true = |name: &str| boolean(element.attribute(name)) == Some(true);
    let nothing = || MathElement::holding("mrow", Vec::new());
    let drawn = |script: MathElement| Some(script).filter(|script| !is_empty(script));
    match name {
        "msub" | "msup" | "msubsup" | "munder" | "mover" | "munderover" => {
            let mut parts = parts.into_iter();
            let base = parts.next().unwrap_or_else(nothing);
            let low = if matches!(name, "msup" | "mover") {
                None
            } else {
                parts.next().and_then(drawn)
            };
            let high = parts.next().and_then(drawn);
            if name.starts_with("ms") || moved {
                return hung(base, vec![(low, high)], Vec::new());
            }
            let (accent, accent_under) = (is_true("accent"), is_true("accentunder"));
            let under = low.map(|limit| (limit, accent_under));
            limited(base, under, high.map(|limit| (limit, accent)))
        }
        "mmultiscripts" => {
            let mut parts = parts.into_iter();
            let base = parts.next().unwrap_or_else(nothing);
            let mut after: Vec<MathElement> = parts.collect();
            let divides = |part: &MathElement| part.name == "mprescripts";
            let divide = after.iter().position(divides).unwrap_or(after.len());
            let before = after.split_off(divide).into_iter().skip(1);
            let after = paired(after.into_iter().map(drawn));
            hung(base, after, paired(before.map(drawn)))
        }
        _ => {
            let is_bare = name == "mfrac"
                && element
                    .attribute("linethickness")
                    .and_then(MathLength::read)
                    .is_some_and(|thickness| thickness.resolve(1.0, 1.0) == 0.0);
            let whole = MathElement::holding(name, parts);
            if is_bare {
                whole.with("linethickness", "0")
            } else {
                whole
            }
        }
    }
}

/// The table `element` of `rows`, its children, in the row it stands in.
fn table(element: &MathElement, rows: Vec<MathElement>, at: Standing) -> Vec<MathElement> {
    let mut found = Vec::with_capacity(rows.len());
    for row in rows {
        found.push(match row.name.as_str() {
            "mtr" => cells(row.children, at),
            "mlabeledtr" => cells(row.children.into_iter().skip(1).collect(), at),
            _ => cells(vec![row], at),
        });
    }
    let align = element.attribute("columnalign").filter(|_| at.aligned);
    grid(found, align.unwrap_or_default())
}

/// The cells of a table's row, of its children: one that is no `mtd` is a cell of
/// its own.
fn cells(row: Vec<MathElement>, at: Standing) -> Vec<Vec<MathElement>> {
    let form = Form::Infix;
    let mut cells = Vec::with_capacity(row.len());
    for cell in row {
        cells.push(match cell.name.as_str() {
            "mtd" => self::row(cell.children, Standing { form, ..at }),
            _ => reduce(cell, Standing { form, ..at }),
        });
    }
    cells
}

/// The table of `rows`, each its cells, without what holds nothing: a row, a
/// column, and the cells after the last of a row; and where one cell is left, what
/// that holds. `align` is how its columns are set, one after another, the last
/// for all after it too (MathML 3 3.5.1.2); a table of centred columns says
/// nothing of it.
fn grid(mut rows: Vec<Vec<Vec<MathElement>>>, align: &str) -> Vec<MathElement> {
    rows.retain(|row| row.iter().any(|cell| !cell.is_empty()));
    let mut holding = rows.iter().flatten().filter(|cell| !cell.is_empty());
    if let (Some(only), None) = (holding.next(), holding.next()) {
        return only.clone();
    }
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    if columns == 0 {
        return Vec::new();
    }
    let mut holds = vec![false; columns];
    for row in &rows {
        for (holds, cell) in holds.iter_mut().zip(row) {
            *holds |= !cell.is_empty();
        }
    }
    let rows = rows.into_iter().map(|row| {
        let cells = row.into_iter().zip(&holds).filter(|(_, holds)| **holds);
        let cells = cells.map(|(cell, _)| MathElement::holding("mtd", cell));
        let mut cells: Vec<MathElement> = cells.collect();
        let last = cells.iter().rposition(|cell| !cell.children.is_empty());
        cells.truncate(last.map_or(0, |last| last + 1));
        MathElement::holding("mtr", cells)
    });
    let table = MathElement::holding("mtable", rows.collect());
    let mut words = align.split_whitespace();
    let mut last = "center";
    let aligned = holds.iter().filter_map(|holds| {
        last = words.next().unwrap_or(last);
        holds.then_some(last)
    });
    let aligned: Vec<&str> = aligned.collect();
    vec![if aligned.iter().all(|align| *align == "center") {
        table
    } else {
        table.with("columnalign", &aligned.join(" "))
    }]
}

/// Scripts, each `None` where its place is empty, two by two: a subscript and
/// the superscript over it. What stands at one height one after another, with
/// nothing at the other, is one row.
fn paired(mut scripts: impl Iterator<Item = Option<MathElement>>) -> Vec<Pair> {
    let mut pairs: Vec<Pair> = Vec::new();
    while let Some(sub) = scripts.next() {
        match (pairs.last_mut(), sub, scripts.next().flatten()) {
            (_, None, None) => {}
            (Some((Some(row), None)), Some(next), None)
            | (Some((None, Some(row))), None, Some(next)) => append(row, next),
            (_, sub, sup) => pairs.push((sub, sup)),
        }
    }
    pairs
}

/// Puts `next`, in the canonical form, after what `row` is.
fn append(row: &mut MathElement, next: MathElement) {
    if row.name != "mrow" {
        let first = std::mem::take(row);
        *row = MathElement::holding("mrow", vec![first]);
    }
    if next.name == "mrow" {
        row.children.extend(next.children);
    } else {
        row.children.push(next);
    }
}

/// `element` where one is wanted: what it amounts to, in an `mrow` where that
/// is nothing or several.
fn single(element: MathElement, at: Standing) -> MathElement {
    let mut found = reduce(element, at);
    match found.pop() {
        Some(only) if found.is_empty() => only,
        last => {
            found.extend(last);
            MathElement::holding("mrow", found)
        }
    }
}

/// The elements side by side in a row that stands at `at`, each operator in
/// the form its place gives it (MathML Core 3.2.4.2): the first of several is
/// before what it is of, the last after it, and any other between its two
/// sides, space not counted. A row of one is what that one is where the row
/// stands.
fn row(children: Vec<MathElement>, at: Standing) -> Vec<MathElement> {
    let solid = |child: &MathElement| !is_space_like(child);
    let first = children.iter().position(solid);
    let last = children.iter().rposition(solid);
    let mut row = Vec::with_capacity(children.len());
    for (index, child) in children.into_iter().enumerate() {
        let form = if first == last {
            at.form
        } else if first == Some(index) {
            Form::Prefix
        } else if last == Some(index) {
            Form::Postfix
        } else {
            Form::Infix
        };
        row.extend(reduce(child, Standing { form, ..at }));
    }
    let idle = idle(&row);
    for at in idle {
        row[at].attributes.retain(|(name, _)| name != "stretchy");
    }
    row
}

/// The operators of a row that would be drawn alike whatever they state of
/// stretching: a delimiter where nothing it encloses is taller than a line,
/// any other operator where nothing in the row is, and one that stretches along
/// the line, which a row asks of nothing.
fn idle(row: &[MathElement]) -> Vec<usize> {
    if !row
        .iter()
        .any(|element| element.attribute("stretchy").is_some())
    {
        return Vec::new();
    }
    // How many of those before each are taller than a line.
    let mut tall = vec![0_usize];
    for element in row {
        tall.push(tall.last().copied().unwrap_or(0) + usize::from(is_tall(element)));
    }
    let level = tall.last() == Some(&0);
    let mut idle = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for (at, element) in row.iter().enumerate() {
        let Some(stated) = element.attribute("stretchy") else {
            continue;
        };
        let fence = |form| entry(&element.text, form).is_some_and(|entry| entry.fence);
        let along = element.text.chars().all(|c| axis(c) == StretchAxis::Inline);
        let partner = open.last().copied().filter(|partner| {
            fence(Form::Postfix) && (!fence(Form::Prefix) || row[*partner].text == element.text)
        });
        match partner.filter(|_| stated == "false") {
            Some(partner) => {
                open.pop();
                if tall[partner + 1] == tall[at] {
                    idle.extend([partner, at]);
                }
            }
            None if level || along => idle.push(at),
            None if stated == "false" && fence(Form::Prefix) => open.push(at),
            None => {}
        }
    }
    idle
}

/// Whether what an element holds is drawn taller than a line of tokens and
/// their scripts.
fn is_tall(element: &MathElement) -> bool {
    match element.name.as_str() {
        "msub" | "msup" | "msubsup" | "mmultiscripts" => {
            element.children.first().is_some_and(is_tall)
        }
        "mrow" => element.children.iter().any(is_tall),
        name => !is_token(name),
    }
}

/// Whether an element is space to the operators beside it (MathML Core
/// 3.2.5.1).
fn is_space_like(element: &MathElement) -> bool {
    match element.name.as_str() {
        "mtext" | "mspace" | "maligngroup" | "malignmark" => true,
        "mrow" | "mstyle" | "mpadded" | "mphantom" | "merror" => {
            element.children.iter().all(is_space_like)
        }
        _ => false,
    }
}

/// Whether an element is a place for a script with none in it.
fn is_empty(element: &MathElement) -> bool {
    matches!(element.name.as_str(), "none" | "mrow") && element.children.is_empty()
}

/// Whether limits on `base` are set as scripts where the formula is not
/// displayed: whether the operator it is, or is made on, says so (MathML Core
/// 3.4.4).
fn moves(base: &MathElement, form: Form) -> bool {
    let first = || base.children.first();
    let on = match base.name.as_str() {
        "mo" => {
            let stated = base.attribute("form").and_then(Form::from_name);
            let text = base.text.trim();
            let entry = lookup(text, stated.unwrap_or(form), stated.is_some());
            return boolean(base.attribute("movablelimits")).unwrap_or(entry.movablelimits);
        }
        "mrow" | "mstyle" | "mpadded" | "mphantom" | "merror" => {
            let mut solid = base.children.iter().filter(|child| !is_space_like(child));
            solid.next().filter(|_| solid.next().is_none())
        }
        "mfrac" | "semantics" | "maction" => first(),
        name if is_scripted(name) => first(),
        _ => None,
    };
    on.is_some_and(|on| moves(on, form))
}

/// A token as it is drawn; `None` where that is nothing.
fn token(element: &MathElement, form: Form) -> Option<MathElement> {
    let drawn = |c: &char| xml_char(*c) && (c.is_whitespace() || !c.is_control());
    let text: String = element.text.chars().filter(drawn).collect();
    let words: Vec<&str> = text.split_whitespace().collect();
    let text = words.join(" ");
    if text.is_empty() {
        return None;
    }
    let variant = element.attribute("mathvariant").map(str::trim);
    let text = match variant.and_then(Variant::from_name) {
        Some(variant) => variant.of(&text),
        None => text,
    };
    let name = element.name.as_str();
    Some(match name {
        "mi" => {
            let normal = variant.is_some_and(|name| name.eq_ignore_ascii_case("normal"));
            let token = MathElement::token(name, plain(&text));
            if normal && letters::automatic(&text).is_some() {
                token.with("mathvariant", "normal")
            } else {
                token
            }
        }
        "mo" if text.chars().all(is_invisible_operator) => return None,
        "mo" => {
            let text = if text == "-" { "\u{2212}" } else { &text };
            let stated = element.attribute("form").and_then(Form::from_name);
            let entry = lookup(text, stated.unwrap_or(form), stated.is_some());
            let stretchy = boolean(element.attribute("stretchy")).unwrap_or(entry.stretchy);
            let token = MathElement::token(name, text);
            if stretchy == entry.stretchy {
                token
            } else {
                token.with("stretchy", if stretchy { "true" } else { "false" })
            }
        }
        name => MathElement::token(name, text),
    })
}

/// The text of an identifier: a lone letter in the italic it is drawn in for
/// being alone as the plain letter, and any other as it is.
pub(super) fn plain(text: &str) -> String {
    let mut chars = text.chars();
    match (chars.next().and_then(letters::plain), chars.next()) {
        (Some((plain, Variant::Italic)), None) => plain.to_string(),
        _ => text.to_owned(),
    }
}

/// The row an `mfenced` is a way of writing (MathML 3 3.3.8.3): its fences
/// round what it holds, and a separator between each two, the last of them
/// again where there are more.
fn fenced(element: &MathElement, children: Vec<MathElement>) -> Vec<MathElement> {
    let stated = |name: &str, default: &str| -> Vec<char> {
        let value = element.attribute(name).unwrap_or(default);
        value.chars().filter(|c| !c.is_whitespace()).collect()
    };
    let fence = |name: &str, default: &str, form: &str| {
        let text: String = stated(name, default).into_iter().collect();
        MathElement::token("mo", text)
            .with("form", form)
            .with("stretchy", "true")
    };
    let separators = stated("separators", ",");
    let mut out = vec![fence("open", "(", "prefix")];
    for (index, child) in children.into_iter().enumerate() {
        let separator = index
            .checked_sub(1)
            .and_then(|before| separators.get(before).or(separators.last()));
        if let Some(separator) = separator {
            out.push(MathElement::token("mo", *separator).with("form", "infix"));
        }
        out.push(child);
    }
    out.push(fence("close", ")", "postfix"));
    out
}

/// A subscript and the superscript over it.
pub(super) type Pair = (Option<MathElement>, Option<MathElement>);

/// `base` with the pairs of scripts `after` it and `before` it, each side from
/// the start of the line.
pub(super) fn scripted(base: MathElement, mut after: Vec<Pair>, before: Vec<Pair>) -> MathElement {
    after.retain(|(sub, sup)| sub.is_some() || sup.is_some());
    if before.is_empty() && after.len() < 2 {
        return match after.pop() {
            Some((Some(sub), Some(sup))) => MathElement::holding("msubsup", vec![base, sub, sup]),
            Some((Some(sub), None)) => MathElement::holding("msub", vec![base, sub]),
            Some((None, Some(sup))) => MathElement::holding("msup", vec![base, sup]),
            _ => base,
        };
    }
    let divide = (!before.is_empty()).then(|| MathElement::holding("mprescripts", Vec::new()));
    let slots = |pairs: Vec<Pair>| {
        let slot =
            |script: Option<MathElement>| script.unwrap_or_else(|| MathElement::token("none", ""));
        pairs
            .into_iter()
            .flat_map(move |(sub, sup)| [slot(sub), slot(sup)])
    };
    let children = std::iter::once(base)
        .chain(slots(after))
        .chain(divide)
        .chain(slots(before));
    MathElement::holding("mmultiscripts", children.collect())
}

/// `base`, in the canonical form, with more pairs of scripts round those it has
/// of its own.
fn hung(mut base: MathElement, after: Vec<Pair>, before: Vec<Pair>) -> MathElement {
    let own = base.name.clone();
    if !matches!(own.as_str(), "msub" | "msup" | "msubsup" | "mmultiscripts") {
        return scripted(base, after, before);
    }
    let mut children = std::mem::take(&mut base.children).into_iter();
    let Some(base) = children.next() else {
        return scripted(base, after, before);
    };
    let (mut inside, mut ahead) = (Vec::new(), Vec::new());
    match own.as_str() {
        "msub" => inside.push((children.next(), None)),
        "msup" => inside.push((None, children.next())),
        _ => {
            let mut divided = false;
            while let Some(sub) = children.next() {
                if sub.name == "mprescripts" {
                    divided = true;
                    continue;
                }
                let filled =
                    |script: Option<MathElement>| script.filter(|script| !is_empty(script));
                let pair = (filled(Some(sub)), filled(children.next()));
                if divided { &mut ahead } else { &mut inside }.push(pair);
            }
        }
    }
    inside.extend(after);
    let mut outside = before;
    outside.extend(ahead);
    scripted(base, inside, outside)
}

/// What stands over or under a base, and whether it is an accent.
type Limit = (MathElement, bool);

/// `base`, in the canonical form, with more under it and over it than it has of
/// its own: the nearest two, one on each side, stand on it, the next two on
/// that, and so on.
fn limited(mut base: MathElement, under: Option<Limit>, over: Option<Limit>) -> MathElement {
    // The furthest first.
    let (mut unders, mut overs) = (Vec::from_iter(under), Vec::from_iter(over));
    while matches!(base.name.as_str(), "munder" | "mover" | "munderover") {
        let [accent, accent_under] = ["accent", "accentunder"].map(|name| {
            let stated = base.attribute(name);
            stated.is_some()
        });
        let mut children = std::mem::take(&mut base.children).into_iter();
        let Some(on) = children.next() else {
            break;
        };
        if base.name != "mover" {
            unders.extend(children.next().map(|limit| (limit, accent_under)));
        }
        if base.name != "munder" {
            overs.extend(children.next().map(|limit| (limit, accent)));
        }
        base = on;
    }
    loop {
        let (under, over) = (unders.pop(), overs.pop());
        let name = match (&under, &over) {
            (Some(_), Some(_)) => "munderover",
            (Some(_), None) => "munder",
            (None, Some(_)) => "mover",
            (None, None) => return base,
        };
        let is_accent = |limit: &Option<Limit>| limit.as_ref().is_some_and(|(_, accent)| *accent);
        let stated = [
            ("accent", is_accent(&over)),
            ("accentunder", is_accent(&under)),
        ];
        let limits = [under, over].into_iter().flatten();
        let limits = limits.map(|(limit, _)| limit);
        base = MathElement::holding(name, std::iter::once(base).chain(limits).collect());
        for (name, _) in stated.into_iter().filter(|(_, stated)| *stated) {
            base = base.with(name, "true");
        }
    }
}

/// The elements of a formula, `displayed` or not, with every operator told so
/// whose limits stand over it and under it where MathML would move them beside
/// it (MathML Core 3.4.4).
pub(super) fn with_limits_held(mut row: Vec<MathElement>, displayed: bool) -> Vec<MathElement> {
    let mut left: Vec<(&mut MathElement, bool)> = Vec::new();
    left.extend(row.iter_mut().map(|element| (element, displayed)));
    while let Some((element, displayed)) = left.pop() {
        let name = element.name.as_str();
        let inside: Vec<bool> = (0..element.children.len())
            .map(|index| displayed && displays(name, index))
            .collect();
        if !displayed && matches!(name, "munder" | "mover" | "munderover") {
            if let Some(base) = element.children.first_mut() {
                if moves(base, Form::Prefix) {
                    hold(base);
                }
            }
        }
        left.extend(element.children.iter_mut().zip(inside));
    }
    row
}

/// Tells the operator that `base` is, or is made on, not to move its limits.
fn hold(mut base: &mut MathElement) {
    while base.name != "mo" {
        let solid = base.children.iter().position(|child| !is_space_like(child));
        match solid.and_then(|solid| base.children.get_mut(solid)) {
            Some(on) => base = on,
            None => return,
        }
    }
    base.attributes
        .push(("movablelimits".to_owned(), "false".to_owned()));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The canonical form of a `math` element that holds `inside`, and of a
    /// displayed one, without the element.
    fn reduced(inside: &str) -> [String; 2] {
        [
            ("<math>", ""),
            ("<math display=\"block\">", " display=\"block\""),
        ]
        .map(|(start, attribute)| {
            let form = canonical(&format!("{start}{inside}</math>")).expect("well formed");
            let whole = form
                .strip_prefix(&format!("<math{attribute}>"))
                .and_then(|rest| rest.strip_suffix("</math>"));
            whole.unwrap_or_else(|| panic!("{form}")).to_owned()
        })
    }

    /// Two ways to write what is drawn alike have one form.
    #[test]
    fn what_is_drawn_alike_reads_alike() {
        for (written, form) in [
            // Grouping, and what draws nothing.
            (
                "<mrow> <mi> x </mi><mrow><mo>+</mo><mstyle><mn>1</mn></mstyle></mrow></mrow>",
                "<mi>x</mi><mo>+</mo><mn>1</mn>",
            ),
            (
                "<msup><mrow><mi>x</mi></mrow><mn>2</mn></msup><mspace width=\"1em\"/>\
                 <mphantom><mi>y</mi></mphantom><mi>f</mi><mo>&#x2061;</mo>",
                "<msup><mi>x</mi><mn>2</mn></msup><mi>f</mi>",
            ),
            (
                "<semantics><mi>x</mi><annotation encoding=\"t\">y</annotation></semantics>",
                "<mi>x</mi>",
            ),
            // An element with too many children, or too few, is a row.
            ("<msup><mi>x</mi></msup><mfrac><mi>a</mi></mfrac>", "<mi>x</mi><mi>a</mi>"),
            // Characters.
            ("<mo>-</mo><mn>1</mn>", "<mo>\u{2212}</mo><mn>1</mn>"),
            (
                "<mi mathvariant=\"bold\">x</mi><mi>\u{1D465}</mi><mi mathvariant=\"normal\">x</mi>\
                 <mi mathvariant=\"normal\">sin</mi><mi mathvariant=\"double-struck\">R</mi>",
                "<mi>\u{1D431}</mi><mi>x</mi><mi mathvariant=\"normal\">x</mi><mi>sin</mi>\
                 <mi>\u{211D}</mi>",
            ),
            // A table without what holds nothing, and what is no row or no cell in
            // it as one.
            (
                "<mtable><mtr><mtd/><mtd><mi>a</mi></mtd><mtd> </mtd></mtr><mtr><mtd/></mtr>\
                 <mtr><mtd><mspace/></mtd><mtd/><mtd><mi>b</mi><mi>c</mi></mtd><mtd/></mtr>\
                 </mtable>",
                "<mtable><mtr><mtd><mi>a</mi></mtd></mtr>\
                 <mtr><mtd/><mtd><mi>b</mi><mi>c</mi></mtd></mtr></mtable>",
            ),
            (
                "<mo>(</mo><mtable><mtr><mtd><mrow><mi>a</mi><mi>b</mi></mrow></mtd></mtr></mtable>\
                 <mo>)</mo><mtable><mtr><mtd/></mtr></mtable>",
                "<mo>(</mo><mi>a</mi><mi>b</mi><mo>)</mo>",
            ),
            (
                "<mtable columnalign=\"left\"><mlabeledtr><mtd><mn>1</mn></mtd><mtd><mi>a</mi></mtd>\
                 </mlabeledtr><mi>b</mi><mtr><mi>c</mi><mtd><mi>d</mi></mtd></mtr></mtable>",
                "<mtable><mtr><mtd><mi>a</mi></mtd></mtr><mtr><mtd><mi>b</mi></mtd></mtr>\
                 <mtr><mtd><mi>c</mi></mtd><mtd><mi>d</mi></mtd></mtr></mtable>",
            ),
            // Scripts on scripts are scripts on one base.
            (
                "<msub><msup><mi>x</mi><mn>2</mn></msup><mi>i</mi></msub>",
                "<mmultiscripts><mi>x</mi><none/><mn>2</mn><mi>i</mi><none/></mmultiscripts>",
            ),
            (
                "<mmultiscripts><mi>x</mi><mi>i</mi><none/><mi>j</mi><none/></mmultiscripts>",
                "<msub><mi>x</mi><mrow><mi>i</mi><mi>j</mi></mrow></msub>",
            ),
            (
                "<mmultiscripts><mi>x</mi><mi>i</mi><none/><none/><mi>j</mi><mi>k</mi><none/>\
                 </mmultiscripts>",
                "<mmultiscripts><mi>x</mi><mi>i</mi><none/><none/><mi>j</mi><mi>k</mi><none/>\
                 </mmultiscripts>",
            ),
            (
                "<msup><mmultiscripts><mi>x</mi><mprescripts/><mi>a</mi><none/></mmultiscripts>\
                 <mi>b</mi></msup><msubsup><mi>y</mi><mrow/><mn>2</mn></msubsup>",
                "<mmultiscripts><mi>x</mi><none/><mi>b</mi><mprescripts/><mi>a</mi><none/>\
                 </mmultiscripts><msup><mi>y</mi><mn>2</mn></msup>",
            ),
            // Limits over limits: the nearest two are one element's.
            (
                "<munder><mover accent=\"true\"><mi>x</mi><mo>\u{AF}</mo></mover><mi>n</mi></munder>",
                "<munderover accent=\"true\"><mi>x</mi><mi>n</mi><mo>\u{AF}</mo></munderover>",
            ),
            (
                "<mover><munder accentunder=\"true\"><munder><mi>x</mi><mi>i</mi></munder>\
                 <mo>_</mo></munder><mi>n</mi></mover>",
                "<munder accentunder=\"true\"><munderover><mi>x</mi><mi>i</mi><mi>n</mi></munderover>\
                 <mo>_</mo></munder>",
            ),
            // Fences, and what they say of stretching where it does not show.
            (
                "<mfenced open=\"[\" close=\")\" separators=\";,\"><mi>a</mi><mi>b</mi><mi>c</mi>\
                 <mi>d</mi></mfenced>",
                "<mo>[</mo><mi>a</mi><mo>;</mo><mi>b</mi><mo>,</mo><mi>c</mi><mo>,</mo>\
                 <mi>d</mi><mo>)</mo>",
            ),
            (
                "<mo stretchy=\"false\">(</mo><msup><mi>a</mi><mn>2</mn></msup>\
                 <mo stretchy=\"false\">)</mo><mo stretchy=\"false\">\u{2192}</mo><mi>b</mi>",
                "<mo>(</mo><msup><mi>a</mi><mn>2</mn></msup><mo>)</mo><mo>\u{2192}</mo><mi>b</mi>",
            ),
            (
                "<mo stretchy=\"false\">(</mo><mfrac><mi>a</mi><mi>b</mi></mfrac>\
                 <mo stretchy=\"false\">)</mo><mo stretchy=\"false\">[</mo><mi>c</mi>\
                 <mo stretchy=\"false\">]</mo>",
                "<mo stretchy=\"false\">(</mo><mfrac><mi>a</mi><mi>b</mi></mfrac>\
                 <mo stretchy=\"false\">)</mo><mo>[</mo><mi>c</mi><mo>]</mo>",
            ),
            // What does show.
            (
                "<mfrac linethickness=\"0px\"><mi>n</mi><mi>k</mi></mfrac>\
                 <mfrac linethickness=\"2px\"><mi>a</mi><mi>b</mi></mfrac>",
                "<mfrac linethickness=\"0\"><mi>n</mi><mi>k</mi></mfrac>\
                 <mfrac><mi>a</mi><mi>b</mi></mfrac>",
            ),
            (
                "<mover accent=\"true\"><mi>v</mi><mo>\u{2192}</mo></mover>\
                 <munder accentunder=\"false\"><mi>w</mi><mo>\u{2192}</mo></munder>",
                "<mover accent=\"true\"><mi>v</mi><mo>\u{2192}</mo></mover>\
                 <munder><mi>w</mi><mo>\u{2192}</mo></munder>",
            ),
        ] {
            let [inline, displayed] = reduced(written);
            assert_eq!(inline, form);
            assert_eq!(displayed, form);
            // The form is its own.
            assert_eq!(reduced(form)[0], form);
        }
    }

    /// Limits on an operator that moves them are its scripts where the formula
    /// is not displayed, and in a fraction or a script of one that is.
    #[test]
    fn limits_that_move_are_scripts() {
        let sum = "<munderover><mo>\u{2211}</mo><mi>i</mi><mi>n</mi></munderover>";
        let scripts = "<msubsup><mo>\u{2211}</mo><mi>i</mi><mi>n</mi></msubsup>";
        assert_eq!(reduced(sum), [scripts, sum]);
        let within = |sum: &str| format!("<mfrac>{sum}<msup><mi>x</mi>{sum}</msup></mfrac>");
        assert_eq!(reduced(&within(sum)), [within(scripts), within(scripts)]);
        let stated = |style: &str, sum: &str| {
            format!("<mstyle displaystyle=\"{style}\">{sum}</mstyle><mi>x</mi>")
        };
        let read = |sum: &str| format!("{sum}<mi>x</mi>");
        assert_eq!(reduced(&stated("true", sum)), [read(sum), read(sum)]);
        assert_eq!(
            reduced(&stated("false", sum)),
            [read(scripts), read(scripts)]
        );
        // `max` holds its own, and so does an operator told to.
        for held in [
            "<munder><mi>max</mi><mi>i</mi></munder>",
            "<munder><mo>\u{222B}</mo><mi>i</mi></munder>",
        ] {
            assert_eq!(reduced(held), [held, held]);
        }
        let told = "<munder><mo movablelimits=\"false\">\u{2211}</mo><mi>i</mi></munder>";
        let read = "<munder><mo>\u{2211}</mo><mi>i</mi></munder>";
        assert_eq!(reduced(told), [read, read]);
    }

    /// An operator that has its limits over it and under it where MathML would
    /// move them beside it is told not to, and no other is.
    #[test]
    fn limits_where_they_would_move_are_held() {
        let token = |name: &str, text: &str| MathElement::token(name, text);
        let under =
            |base: MathElement| MathElement::holding("munder", vec![base, token("mi", "i")]);
        let held = |element: &MathElement, displayed: bool| {
            let mut out = String::new();
            for element in with_limits_held(vec![element.clone()], displayed) {
                element.write(false, &mut out);
            }
            out
        };
        let sum = under(token("mo", "\u{2211}"));
        let plain = "<munder><mo>\u{2211}</mo><mi>i</mi></munder>";
        let told = "<munder><mo movablelimits=\"false\">\u{2211}</mo><mi>i</mi></munder>";
        assert_eq!(
            [true, false].map(|displayed| held(&sum, displayed)),
            [plain, told]
        );
        // The parts of a displayed fraction are not displayed.
        let half = MathElement::holding("mfrac", vec![sum.clone(), token("mn", "2")]);
        assert_eq!(
            held(&half, true),
            format!("<mfrac>{told}<mn>2</mn></mfrac>")
        );
        // The operator that says so may be inside what the limits are on.
        let twice = under(under(token("mo", "\u{2211}")));
        assert_eq!(held(&twice, false).matches("movablelimits").count(), 1);
        // One that does not move them, and a name, are not told.
        for base in [token("mo", "\u{222B}"), token("mi", "lim")] {
            assert!(!held(&under(base), false).contains("movablelimits"));
        }
    }

    /// Markup that is none, and markup deeper than is read, has no form.
    #[test]
    fn what_cannot_be_read_has_no_form() {
        for markup in ["", "x", "<math>", "<math><mi>x</math>", "<math/><math/>"] {
            assert_eq!(canonical(markup), None, "{markup}");
        }
        let nested = |rows: usize| {
            let (start, end) = ("<msqrt>".repeat(rows), "</msqrt>".repeat(rows));
            format!("<math>{start}<mi>x</mi>{end}</math>")
        };
        let deepest = nested(MAX_MATH_DEPTH - 2);
        assert_eq!(canonical(&deepest), Some(deepest));
        assert_eq!(canonical(&nested(MAX_MATH_DEPTH - 1)), None);
    }

    /// What would nest past the cap is its tokens, side by side.
    #[test]
    fn past_the_cap_an_element_is_its_tokens() {
        let mut deep = false;
        let mut nested = Nested {
            element: MathElement::token("mi", "x"),
            depth: 1,
        };
        let round = |nested: Nested, deep: &mut bool| {
            let sibling = MathElement::token("mo", "+");
            let whole = MathElement::holding("msqrt", vec![sibling, nested.element]);
            Nested::round(whole, nested.depth, MAX_MATH_DEPTH, deep)
        };
        for depth in 2..MAX_MATH_DEPTH {
            nested = round(nested, &mut deep);
            assert_eq!((nested.depth, deep), (depth, false));
        }
        nested = round(nested, &mut deep);
        assert_eq!((nested.depth, deep), (2, true));
        assert_eq!(nested.element.name, "mrow");
        assert_eq!(nested.element.children.len(), MAX_MATH_DEPTH);
        let last = nested
            .element
            .children
            .last()
            .map(|last| last.text.as_str());
        assert_eq!(last, Some("x"));
    }

    /// What XML cannot carry is left out of what is written, and what it
    /// escapes is escaped.
    #[test]
    fn markup_is_written_as_xml_carries_it() {
        let token = MathElement::token("mo", "a\u{0}<&\u{FFFF}").with("title", "\"<\u{8}");
        let mut out = String::new();
        MathElement::holding("math", vec![token, MathElement::token("none", "")])
            .write(true, &mut out);
        assert_eq!(
            out,
            "<math xmlns=\"http://www.w3.org/1998/Math/MathML\">\
             <mo title=\"&quot;&lt;\">a&lt;&amp;</mo><none/></math>"
        );
    }
}
