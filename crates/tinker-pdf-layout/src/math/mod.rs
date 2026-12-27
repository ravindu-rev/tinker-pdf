//! Formulas: MathML Core's elements and the boxes its algorithms make of them
//! (W3C Candidate Recommendation Snapshot of 24 June 2025, chapter 3).
//!
//! A caller reads a `<math>` element into a tree of [`MathNode`]s — each
//! element's name and attributes through [`MathElement::read`], its computed
//! style, its children — and puts it in a box ([`crate::Content::Math`]) that
//! the flow sets in a line or on one of its own. `arrange` lays the tree out,
//! placing each element's children by the measures of its face.
//!
//! A child that is not laid out as mathematics — an `mtable`, an author's
//! `display: inline-block`, the HTML inside an `mtext` — is a
//! [`crate::BoxNode`] of its own, which the flow lays out and the formula
//! places by its baseline, or by its middle where it is a table.
//!
//! The design is `docs/design/mathml.md`, which also lists how each sentence
//! of the specification that contradicts another is read.

pub mod letters;
pub mod operators;

mod arrange;

use tinker_pdf_css::cascade::{ComputedStyle, Language};
use tinker_pdf_css::property::{
    Display, LengthPercentage, MarginValue, MaxSize, MinSize, Side, Size,
};

use crate::case::{self, CaseContext, Written};
use crate::text::{self, Collapser};
use crate::BoxNode;
use letters::Variant;
use operators::Form;

pub(crate) use arrange::{lay_out, Boxed, Formula, Host};

/// A `<length-percentage>` a MathML attribute states (MathML Core 2.1.2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MathLength {
    /// An absolute length, in CSS pixels.
    Px(f64),
    /// A multiple of the element's own font size.
    Em(f64),
    /// A percentage, of what each attribute says it is of.
    Percent(f64),
}

/// The largest a number of a formula is read as, which is past what a page
/// could show and keeps every position made of it a number.
const FARTHEST: f64 = 1e9;

impl MathLength {
    /// Reads an attribute's value: a number and a CSS unit or `%`, a bare
    /// zero, or one of the spaces MathML 3 names (2.1.5.2), which books write
    /// where Core has only the length each stands for. `None` for anything
    /// else, which leaves the attribute without effect.
    ///
    /// An `ex` is half an em, as it is to this build's cascade. A unit that
    /// depends on more than the element's own size — `rem`, the viewport's —
    /// is not read.
    #[must_use]
    pub fn read(value: &str) -> Option<MathLength> {
        let value = value.trim();
        const SPACES: [(&str, f64); 7] = [
            ("veryverythinmathspace", 1.0),
            ("verythinmathspace", 2.0),
            ("thinmathspace", 3.0),
            ("mediummathspace", 4.0),
            ("thickmathspace", 5.0),
            ("verythickmathspace", 6.0),
            ("veryverythickmathspace", 7.0),
        ];
        let (name, sign) = match value.strip_prefix("negative") {
            Some(name) => (name, -1.0),
            None => (value, 1.0),
        };
        if let Some((_, eighteenths)) = SPACES.iter().find(|(known, _)| *known == name) {
            return Some(MathLength::Em(sign * eighteenths / 18.0));
        }
        let digits = value
            .char_indices()
            .find(|(at, c)| {
                !(c.is_ascii_digit() || *c == '.' || (*at == 0 && matches!(c, '+' | '-')))
            })
            .map_or(value.len(), |(at, _)| at);
        let (number, unit) = value.split_at(digits);
        // CSS's `<number>`: digits on at least one side of the point, and
        // after it if it is written.
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        if !digit(number.chars().last()) {
            return None;
        }
        let number = number.parse::<f64>().ok()?.clamp(-FARTHEST, FARTHEST);
        let px = |per: f64| Some(MathLength::Px(number * per));
        match unit.to_ascii_lowercase().as_str() {
            "" => (number == 0.0).then_some(MathLength::Px(0.0)),
            "%" => Some(MathLength::Percent(number)),
            "em" => Some(MathLength::Em(number)),
            "ex" => Some(MathLength::Em(number * 0.5)),
            "px" => px(1.0),
            "in" => px(96.0),
            "cm" => px(96.0 / 2.54),
            "mm" => px(96.0 / 25.4),
            "q" => px(96.0 / 101.6),
            "pt" => px(96.0 / 72.0),
            "pc" => px(16.0),
            _ => None,
        }
    }

    /// The length in CSS pixels, for an element whose font size is `em` and an
    /// attribute whose percentages are of `whole`.
    #[must_use]
    pub fn resolve(self, em: f64, whole: f64) -> f64 {
        match self {
            MathLength::Px(px) => px,
            MathLength::Em(ems) => ems * em,
            MathLength::Percent(percent) => whole * percent / 100.0,
        }
    }
}

/// An attribute that is a length, where it is one and not a percentage: how
/// `mspace` and `mpadded` read theirs (3.2.5, 3.3.6.1).
fn length_only(value: Option<&str>) -> Option<MathLength> {
    value
        .and_then(MathLength::read)
        .filter(|length| !matches!(length, MathLength::Percent(_)))
}

/// MathML's booleans (2.1.2): `true` and `false`, ASCII case-insensitively.
#[must_use]
pub fn boolean(value: Option<&str>) -> Option<bool> {
    let value = value?.trim();
    if value.eq_ignore_ascii_case("true") {
        Some(true)
    } else if value.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

/// An `mo`: its characters, and what its attributes say in place of the
/// operator dictionary (3.2.4).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Operator {
    /// The operator's characters.
    pub text: String,
    /// `form`.
    pub form: Option<Form>,
    /// `stretchy`.
    pub stretchy: Option<bool>,
    /// `symmetric`.
    pub symmetric: Option<bool>,
    /// `largeop`.
    pub largeop: Option<bool>,
    /// `movablelimits`.
    pub movablelimits: Option<bool>,
    /// `lspace`.
    pub lspace: Option<MathLength>,
    /// `rspace`.
    pub rspace: Option<MathLength>,
    /// `minsize`.
    pub minsize: Option<MathLength>,
    /// `maxsize`.
    pub maxsize: Option<MathLength>,
}

/// What `mpadded` puts in place of its content's own measures (3.3.6). Each is
/// `None` where the attribute is absent, not a length, or a percentage.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Padding {
    /// `width`.
    pub width: Option<MathLength>,
    /// `height`: above the baseline.
    pub height: Option<MathLength>,
    /// `depth`: below it.
    pub depth: Option<MathLength>,
    /// `lspace`: how far in the content is placed.
    pub lspace: Option<MathLength>,
    /// `voffset`: how far up.
    pub voffset: Option<MathLength>,
}

/// Which notation an element is, with the attributes its layout reads.
#[derive(Clone, Debug, PartialEq)]
pub enum MathElement {
    /// `mi`, `mn`, `mtext`, `ms` and the annotations: text.
    Token {
        /// The characters, white space collapsed.
        text: String,
        /// Whether the element is space-like, which an `mtext` is (3.2.5.1).
        space_like: bool,
    },
    /// `mo`.
    Operator(Operator),
    /// `mspace`: a blank of a stated size.
    Space(Padding),
    /// `mrow`, and every element laid out as one: `mstyle`, `merror`,
    /// `mphantom`, `maction`, `semantics`, `mprescripts` and any element
    /// MathML Core does not define.
    Row,
    /// `menclose` and MathML 3's elementary mathematics, `mstack` and
    /// `mlongdiv` among them, whose lines round their characters MathML Core
    /// leaves out: a row, and [`crate::Warning::NotationNotDrawn`].
    Notation,
    /// `math`: a row that spaces an operator standing alone in it (3.3.1.2).
    Math,
    /// `mpadded`.
    Padded(Padding),
    /// `mfrac`.
    Fraction {
        /// `linethickness`, a percentage of the face's own.
        thickness: Option<MathLength>,
    },
    /// `msqrt`.
    SquareRoot,
    /// `mroot`.
    Root,
    /// `msub`.
    Sub,
    /// `msup`.
    Super,
    /// `msubsup`.
    SubSuper,
    /// `munder`.
    Under {
        /// `accentunder`.
        accent: bool,
    },
    /// `mover`.
    Over {
        /// `accent`.
        accent: bool,
    },
    /// `munderover`.
    UnderOver {
        /// `accentunder`.
        under: bool,
        /// `accent`.
        over: bool,
    },
    /// `mmultiscripts`.
    MultiScripts,
    /// `mprescripts`, which divides an `mmultiscripts` in two and is laid out
    /// as an empty row.
    Prescripts,
}

impl MathElement {
    /// The element `name`, its attributes answered by `attribute` and, for a
    /// token, the characters it holds in `text`.
    ///
    /// Beside what MathML Core defines, `ms`'s `lquote` and `rquote` are the
    /// characters they put round its text, a quotation mark for one where only
    /// the other is stated, and `mathvariant` is the Mathematical Alphanumeric
    /// Symbols it stands for ([`letters`]), as MathML 3 has both. An `ms` that
    /// states neither is as it is written (3.2.6). `variant` is one the element
    /// inherits where it states none.
    #[must_use]
    pub fn read<'a>(
        name: &str,
        attribute: impl Fn(&str) -> Option<&'a str>,
        text: &str,
        variant: Option<Variant>,
    ) -> MathElement {
        let length = |name: &str| attribute(name).and_then(MathLength::read);
        let padding = || Padding {
            width: length_only(attribute("width")),
            height: length_only(attribute("height")),
            depth: length_only(attribute("depth")),
            lspace: length_only(attribute("lspace")),
            voffset: length_only(attribute("voffset")),
        };
        let flag = |name: &str| boolean(attribute(name)) == Some(true);
        let variant = stated_variant(attribute("mathvariant"), variant);
        let styled = |text: &str| match variant {
            Some(variant) => variant.of(text),
            None => text.to_owned(),
        };
        match name {
            "mi" | "mn" | "mtext" | "annotation" | "annotation-xml" => MathElement::Token {
                text: styled(text),
                space_like: name == "mtext",
            },
            "ms" => MathElement::Token {
                text: match (attribute("lquote"), attribute("rquote")) {
                    (None, None) => styled(text),
                    (open, close) => format!(
                        "{}{}{}",
                        open.unwrap_or("\""),
                        styled(text.trim_matches(is_space)),
                        close.unwrap_or("\"")
                    ),
                },
                space_like: false,
            },
            "mo" => MathElement::Operator(Operator {
                text: styled(text),
                form: attribute("form").and_then(Form::from_name),
                stretchy: boolean(attribute("stretchy")),
                symmetric: boolean(attribute("symmetric")),
                largeop: boolean(attribute("largeop")),
                movablelimits: boolean(attribute("movablelimits")),
                lspace: length("lspace"),
                rspace: length("rspace"),
                minsize: length("minsize"),
                maxsize: length("maxsize"),
            }),
            "mspace" => MathElement::Space(padding()),
            "math" => MathElement::Math,
            "mpadded" => MathElement::Padded(padding()),
            "mfrac" => MathElement::Fraction {
                thickness: attribute("linethickness").and_then(line_thickness),
            },
            "msqrt" => MathElement::SquareRoot,
            "mroot" => MathElement::Root,
            "msub" => MathElement::Sub,
            "msup" => MathElement::Super,
            "msubsup" => MathElement::SubSuper,
            "munder" => MathElement::Under {
                accent: flag("accentunder"),
            },
            "mover" => MathElement::Over {
                accent: flag("accent"),
            },
            "munderover" => MathElement::UnderOver {
                under: flag("accentunder"),
                over: flag("accent"),
            },
            "mmultiscripts" => MathElement::MultiScripts,
            "mprescripts" => MathElement::Prescripts,
            "menclose" | "mstack" | "mlongdiv" | "msgroup" | "msrow" | "mscarries" | "mscarry"
            | "msline" => MathElement::Notation,
            _ => MathElement::Row,
        }
    }

    /// Whether `name` is one of the token elements, whose content is text
    /// (3.2).
    #[must_use]
    pub fn is_token(name: &str) -> bool {
        matches!(
            name,
            "mi" | "mn" | "mo" | "mtext" | "ms" | "annotation" | "annotation-xml"
        )
    }
}

/// The `mathvariant` an element's characters take: its own where it states a
/// value of the attribute, `normal` included, which is none; else the one it
/// inherits.
#[must_use]
pub fn stated_variant(attribute: Option<&str>, inherited: Option<Variant>) -> Option<Variant> {
    match attribute.map(str::trim) {
        Some(name) if name.eq_ignore_ascii_case("normal") => None,
        Some(name) => Variant::from_name(name).or(inherited),
        None => inherited,
    }
}

/// `linethickness`: a `<length-percentage>` (3.3.2), and MathML 3's three
/// keywords and its bare number of times the face's own thickness (3.3.2.2).
fn line_thickness(value: &str) -> Option<MathLength> {
    let value = value.trim();
    match value.to_ascii_lowercase().as_str() {
        "thin" => Some(MathLength::Percent(50.0)),
        "medium" => Some(MathLength::Percent(100.0)),
        "thick" => Some(MathLength::Percent(200.0)),
        _ => MathLength::read(value).or_else(|| {
            let digits = value.chars().all(|c| c.is_ascii_digit() || c == '.');
            let times: f64 = value.parse().ok().filter(|_| digits)?;
            Some(MathLength::Percent(times * 100.0))
        }),
    }
}

/// The white space of a document's source: XML's, and the form feed HTML adds.
fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{000C}')
}

/// U+2061 to U+2064: function application, invisible times, invisible
/// separator and invisible plus, which are operators of the formula and no
/// ink on the page.
#[must_use]
pub fn is_invisible_operator(c: char) -> bool {
    matches!(c, '\u{2061}'..='\u{2064}')
}

/// One element of a formula.
#[derive(Clone, Debug)]
pub struct MathNode {
    element: MathElement,
    style: ComputedStyle,
    anchor: Option<u32>,
    children: Vec<MathChild>,
    /// Which operator it is embellished by (3.2.4.1).
    core: Core,
    /// Whether it is space-like (3.2.5.1).
    space_like: bool,
}

/// A child of an element of a formula.
#[derive(Clone, Debug)]
pub enum MathChild {
    /// One laid out as mathematics.
    Math(Box<MathNode>),
    /// One laid out as any other box is: a table, an element an author gave
    /// another `display`, a token holding elements.
    Box {
        /// The box.
        node: Box<BoxNode>,
        /// Whether it is space-like.
        space_like: bool,
        /// Whether its middle is on the math axis, as an `mtable`'s is
        /// (3.5.1), and not its last line's baseline on the formula's.
        centred: bool,
    },
}

impl From<MathNode> for MathChild {
    fn from(node: MathNode) -> Self {
        MathChild::Math(Box::new(node))
    }
}

impl MathChild {
    fn style(&self) -> &ComputedStyle {
        match self {
            MathChild::Math(node) => &node.style,
            MathChild::Box { node, .. } => &node.style,
        }
    }

    fn is_space_like(&self) -> bool {
        match self {
            MathChild::Math(node) => node.space_like,
            MathChild::Box { space_like, .. } => *space_like,
        }
    }
}

/// Where the core operator of an embellished operator is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Core {
    /// The element is not one.
    None,
    /// The element is an `mo`.
    Own,
    /// It is the core of this child.
    Child(usize),
}

impl MathNode {
    /// An element laid out in `style` around `children`, those of them that
    /// are in the flow: one that `display: none` hides is left out. A
    /// percentage on a child that is a box is of nothing, what it would be of
    /// being as wide as what is in it.
    ///
    /// A token's characters go through the style's `white-space` and
    /// `text-transform` here (`css-text-3` §1.3's order), each token a line of
    /// text of its own: what is measured and drawn is what they become.
    #[must_use]
    pub fn new(
        mut element: MathElement,
        style: ComputedStyle,
        mut children: Vec<MathChild>,
    ) -> Self {
        children.retain(|child| child.style().display != Display::None);
        for child in &mut children {
            if let MathChild::Box { node, .. } = child {
                of_nothing(&mut node.style);
            }
        }
        if let MathElement::Token { text, .. } | MathElement::Operator(Operator { text, .. }) =
            &mut element
        {
            let line = Collapser::new().push(text, style.white_space);
            let (start, end) = text::trim_line(&line, style.white_space);
            let written = Written {
                language: style.language.as_ref().map(Language::as_str),
                is_preserved: !text::collapses(style.white_space),
            };
            let of = &mut CaseContext::default();
            *text = case::transform(&line[start..end], style.text_transform, written, of);
        }
        let core = core_of(&element, &children);
        let space_like = match &element {
            MathElement::Token { space_like, .. } => *space_like,
            MathElement::Space(_) => true,
            _ if is_grouping(&element) => children.iter().all(MathChild::is_space_like),
            _ => false,
        };
        MathNode {
            element,
            style,
            anchor: None,
            children,
            core,
            space_like,
        }
    }

    /// MathML 3's `mfenced` (3.3.8), as the row it is defined to be: `open`,
    /// the children with a separator between each two — the last of
    /// `separators` again where there are more — and `close`. An empty string
    /// is no fence and no separators.
    #[must_use]
    pub fn fenced(
        style: ComputedStyle,
        children: Vec<MathChild>,
        (open, close, separators): (&str, &str, &str),
        anchor: Option<u32>,
    ) -> Self {
        let operator = |text: String, form: Form, fence: bool| {
            let mut node = MathNode::new(
                MathElement::Operator(Operator {
                    text,
                    form: Some(form),
                    // `open` and `close` are fences whatever characters they
                    // are, and a separator is one.
                    stretchy: fence.then_some(true),
                    symmetric: fence.then_some(true),
                    lspace: Some(MathLength::Px(0.0)),
                    rspace: fence.then_some(MathLength::Px(0.0)),
                    ..Operator::default()
                }),
                style.clone(),
                Vec::new(),
            );
            node.anchor = anchor;
            MathChild::from(node)
        };
        let separators: Vec<char> = separators.chars().filter(|c| !c.is_whitespace()).collect();
        let mut content = Vec::with_capacity(children.len() * 2);
        for (at, child) in children.into_iter().enumerate() {
            let separator = at
                .checked_sub(1)
                .and_then(|before| separators.get(before).or(separators.last()));
            if let Some(separator) = separator {
                content.push(operator(separator.to_string(), Form::Infix, false));
            }
            content.push(child);
        }
        let (open, close) = [open, close]
            .map(|fence| fence.trim_matches(is_space).to_owned())
            .into();
        let mut row = Vec::with_capacity(3);
        if !open.is_empty() {
            row.push(operator(open, Form::Prefix, true));
        }
        if content.len() > 1 {
            row.push(MathNode::new(MathElement::Row, anonymous(&style), content).into());
        } else {
            row.extend(content);
        }
        if !close.is_empty() {
            row.push(operator(close, Form::Postfix, true));
        }
        MathNode::new(MathElement::Row, style, row)
    }

    /// The same element, tagged: [`BoxNode::anchor`]'s, for what it draws.
    #[must_use]
    pub fn with_anchor(mut self, anchor: u32) -> Self {
        self.anchor = Some(anchor);
        self
    }

    /// What the element is.
    #[must_use]
    pub fn element(&self) -> &MathElement {
        &self.element
    }

    /// Its computed style.
    #[must_use]
    pub fn style(&self) -> &ComputedStyle {
        &self.style
    }

    /// Its tag.
    #[must_use]
    pub fn anchor(&self) -> Option<u32> {
        self.anchor
    }

    /// Its children.
    #[must_use]
    pub fn children(&self) -> &[MathChild] {
        &self.children
    }

    /// The sign the element draws before its children, where it is a radical
    /// (3.3.3): an `msqrt`, or an `mroot` of a base and an index. One of any
    /// other number of children is a row.
    pub(crate) fn sign(&self) -> Option<char> {
        let radical = match self.element {
            MathElement::SquareRoot => true,
            MathElement::Root => self.children.len() == 2,
            _ => false,
        };
        radical.then_some('\u{221A}')
    }

    /// Every character of text under this element, in document order, as
    /// [`BoxNode::source_text`] collects it: its tokens', and the signs its
    /// radicals are written for.
    pub(crate) fn collect_text(&self, out: &mut String) {
        match &self.element {
            MathElement::Token { text, .. } | MathElement::Operator(Operator { text, .. }) => {
                out.push_str(text);
            }
            _ => out.extend(self.sign()),
        }
        for child in &self.children {
            match child {
                MathChild::Math(node) => node.collect_text(out),
                MathChild::Box { node, .. } => out.push_str(&node.source_text()),
            }
        }
    }
}

/// The style of an anonymous box inside an element of `style` (3.1.3): what it
/// inherits, and nothing else.
#[must_use]
pub fn anonymous(style: &ComputedStyle) -> ComputedStyle {
    let mut out = ComputedStyle::inherit_from(style);
    out.display = Display::Math;
    out
}

/// A box's percentages where the block they are of takes its width from the
/// box: no width (CSS 2.2 §10.2), no margin and no padding, as a formula's own
/// are where 3.1.2 leaves them undefined (its issue 76).
fn of_nothing(style: &mut ComputedStyle) {
    let percent = |length: LengthPercentage| matches!(length, LengthPercentage::Percent(_));
    if matches!(style.width, Size::Length(length) if percent(length)) {
        style.width = Size::Auto;
    }
    if matches!(style.min_width, MinSize::Length(length) if percent(length)) {
        style.min_width = MinSize::Auto;
    }
    if matches!(style.max_width, MaxSize::Length(length) if percent(length)) {
        style.max_width = MaxSize::None;
    }
    for side in [Side::Top, Side::Right, Side::Bottom, Side::Left] {
        if percent(style.padding.get(side)) {
            style.padding.set(side, LengthPercentage::ZERO);
        }
        if matches!(style.margin.get(side), MarginValue::Length(length) if percent(length)) {
            let nothing = MarginValue::Length(LengthPercentage::ZERO);
            style.margin.set(side, nothing);
        }
    }
}

/// The grouping elements (2.1), and `mpadded`, which every rule about them
/// names beside them.
fn is_grouping(element: &MathElement) -> bool {
    matches!(
        element,
        MathElement::Row
            | MathElement::Notation
            | MathElement::Math
            | MathElement::Prescripts
            | MathElement::Padded(_)
    )
}

/// 3.2.4.1: an `mo`; a scripted element or an `mfrac` whose first child is an
/// embellished operator; a grouping element holding one and otherwise nothing
/// but space.
fn core_of(element: &MathElement, children: &[MathChild]) -> Core {
    let embellished = |child: &MathChild| match child {
        MathChild::Math(node) => node.core != Core::None,
        MathChild::Box { .. } => false,
    };
    match element {
        MathElement::Operator(_) => Core::Own,
        MathElement::Token { .. }
        | MathElement::Space(_)
        | MathElement::SquareRoot
        | MathElement::Root => Core::None,
        MathElement::Fraction { .. }
        | MathElement::Sub
        | MathElement::Super
        | MathElement::SubSuper
        | MathElement::Under { .. }
        | MathElement::Over { .. }
        | MathElement::UnderOver { .. }
        | MathElement::MultiScripts => match children.first() {
            Some(first) if embellished(first) => Core::Child(0),
            _ => Core::None,
        },
        MathElement::Row
        | MathElement::Notation
        | MathElement::Math
        | MathElement::Prescripts
        | MathElement::Padded(_) => {
            let mut solid = children
                .iter()
                .enumerate()
                .filter(|(_, child)| !child.is_space_like());
            match (solid.next(), solid.next()) {
                (Some((at, only)), None) if embellished(only) => Core::Child(at),
                _ => Core::None,
            }
        }
    }
}

#[cfg(test)]
mod tests;
