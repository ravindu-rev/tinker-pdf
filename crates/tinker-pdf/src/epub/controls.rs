//! The controls of a form (HTML §4.10), drawn as they stand in the document (§15.5).
//!
//! **What a control is and the state it is in is read from its element** ([`Control::of`]):
//! what it says, whether it is on, what there is to choose from and what is chosen. Everybody
//! who has the tree has that: the boxes and the marks are made of it here, and whoever makes a
//! field of a control finds it by the same number of the element that the boxes on a page
//! carry ([`tinker_pdf_layout::BoxNode::anchor`]).
//!
//! **A control is boxes like any other.** The cascade has its border, its ground, its padding
//! and its font; the user-agent sheet says what they are where nobody else does. In it is the
//! text that it shows, on a line of its own that is in the middle of its height, and what no
//! text can show is a replaced box: a tick, a dot, a slider. That one is painted by [`draw`],
//! a tick and a dot as the look of a form's own field has them.
//!
//! What the section leaves to the user agent is decided in `docs/features/epub.md`.

use tinker_pdf_cos::build::{PageBuilder, PrintRole};
use tinker_pdf_css::cascade::ComputedStyle;
use tinker_pdf_css::parser::component_values;
use tinker_pdf_css::property::{
    parse_declaration, AlignItems, BorderStyle, BoxSizing, Color, Direction, Display,
    LengthPercentage, LineHeight, MarginValue, MinSize, Parsed, Property, Sides, Size, WhiteSpace,
};
use tinker_pdf_css::tokenizer::tokenize;
use tinker_pdf_layout::metrics::{FontRequest, Metrics};
use tinker_pdf_layout::{BoxNode, Content, Intrinsic, ReplacedFragment};

use super::paint::{rounded_path, Frame};
use super::read::{inline_box, Build, PX_TO_PT};
use super::xhtml::{Child, Dom, Node};

/// A control, and the state that its element says it is in.
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    /// One line that is written in.
    Line {
        kind: LineKind,
        value: String,
        placeholder: String,
        /// How many characters it is wide.
        size: u32,
    },
    /// Several lines that are.
    Area {
        value: String,
        placeholder: String,
        columns: u32,
        rows: u32,
    },
    Check {
        is_on: bool,
        /// Whether it is a switch, whose thumb is at one end or the other.
        is_switch: bool,
    },
    Radio {
        is_on: bool,
    },
    /// A slider, and how much of the way from its least value to its greatest it is.
    Range {
        at: f64,
    },
    Colour(Color),
    /// A button that opens a list of files, with none of them chosen.
    File,
    /// A button that says so much, or that holds what its element does.
    Button(Option<String>),
    /// One of several, of which the chosen one is shown.
    DropDown(Vec<Choice>),
    /// Several under one another, so many of which are shown.
    List {
        choices: Vec<Choice>,
        rows: u32,
    },
}

/// What is written in a control of one line (§4.10.5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Text,
    Search,
    Telephone,
    Url,
    Email,
    Password,
    Number,
    Date,
    Month,
    Week,
    Time,
    LocalDateAndTime,
}

impl LineKind {
    /// What a control shows for what is to be written in it, where that has one form.
    fn pattern(self) -> &'static str {
        match self {
            LineKind::Date => "yyyy-mm-dd",
            LineKind::Month => "yyyy-mm",
            LineKind::Week => "yyyy-Www",
            LineKind::Time => "hh:mm",
            LineKind::LocalDateAndTime => "yyyy-mm-dd hh:mm",
            _ => "",
        }
    }
}

/// One of the options of a `<select>`, or the label of a group of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// The element that it is.
    pub element: usize,
    /// What is shown for it, and what it is when it is sent.
    pub label: String,
    pub value: String,
    pub is_group: bool,
    /// Whether it is in a group.
    pub is_grouped: bool,
    pub is_selected: bool,
    pub is_disabled: bool,
}

/// What sort of field a control is, and whether it is on where it is one that can be: told by
/// its own attributes, for whoever asks it of every run in it.
pub(super) fn sort_of(node: &Node) -> Option<(PrintRole, Option<bool>)> {
    if !node.is_html() {
        return None;
    }
    let role = match node.name.as_str() {
        "button" => PrintRole::Button,
        "textarea" => PrintRole::Text,
        "select" => match rows_of(node) {
            Some(_) => PrintRole::List,
            None => PrintRole::Text,
        },
        "input" => match input(node)? {
            Control::Check { is_on, .. } => return Some((PrintRole::Check, Some(is_on))),
            Control::Radio { is_on } => return Some((PrintRole::Radio, Some(is_on))),
            Control::Button(_) | Control::File => PrintRole::Button,
            _ => PrintRole::Text,
        },
        _ => return None,
    };
    Some((role, None))
}

/// How many characters wide and how many lines high a control is that does not say.
const SIZE: u32 = 20;
const ROWS: u32 = 2;
/// How many rows a list has room for that does not say.
const LISTED: u32 = 4;
/// As many as either is taken to be: what is past that is past any page.
const MOST: u32 = 10_000;

/// The ink of what is not the control's value but is about it, and of a control that is not to
/// be used.
const HINT: Color = Color {
    r: 0x75,
    g: 0x75,
    b: 0x75,
    a: 0xff,
};

const WHITE: Color = Color {
    r: 0xff,
    g: 0xff,
    b: 0xff,
    a: 0xff,
};

impl Control {
    /// The control that an element is, if it is one that is shown.
    #[must_use]
    pub fn of(dom: &Dom, at: usize) -> Option<Control> {
        let node = dom.nodes.get(at).filter(|node| node.is_html())?;
        match node.name.as_str() {
            "input" => input(node),
            "textarea" => {
                let mut value = text_in(dom, at);
                value = value.replace("\r\n", "\n").replace('\r', "\n");
                Some(Control::Area {
                    value,
                    placeholder: node.attr("placeholder").unwrap_or_default().to_owned(),
                    columns: number(node, "cols").unwrap_or(SIZE),
                    rows: number(node, "rows").unwrap_or(ROWS),
                })
            }
            "button" => Some(Control::Button(None)),
            "select" => Some(select(dom, node)),
            _ => None,
        }
    }
}

/// An attribute's number, where it is one of those that are more than nothing.
fn number(node: &Node, name: &str) -> Option<u32> {
    let written = node.attr(name)?.trim_start();
    let digits = written.trim_start_matches('+');
    let end = digits.find(|ch: char| !ch.is_ascii_digit());
    let digits = digits.get(..end.unwrap_or(digits.len()))?;
    // More of them than a number holds are past the most as well.
    let number = digits
        .parse()
        .unwrap_or(if digits.is_empty() { 0 } else { MOST });
    (number > 0).then_some(number.min(MOST))
}

/// The text of an element and of all that is in it.
fn text_in(dom: &Dom, at: usize) -> String {
    let mut text = String::new();
    let mut stack = vec![Child::Element(at)];
    while let Some(next) = stack.pop() {
        match next {
            Child::Text(own) => text.push_str(&own),
            Child::Element(at) => {
                let children = dom.nodes.get(at).map(|node| &node.children);
                stack.extend(children.into_iter().flatten().rev().cloned());
            }
        }
    }
    text
}

/// White space at its ends taken off and in it made one space (§4.10.10).
fn collapsed(text: &str) -> String {
    let words = text.split_ascii_whitespace();
    words.collect::<Vec<_>>().join(" ")
}

/// The control of an `<input>`, by its type.
fn input(node: &Node) -> Option<Control> {
    let kind = node.attr("type").unwrap_or_default().to_ascii_lowercase();
    let value = node.attr("value");
    let line = |kind: LineKind| {
        let value = value.unwrap_or_default().replace(['\r', '\n'], "");
        let value = match kind {
            LineKind::Text | LineKind::Search | LineKind::Telephone | LineKind::Password => value,
            LineKind::Email if node.attr("multiple").is_some() => {
                let each: Vec<&str> = value.split(',').map(str::trim_ascii).collect();
                each.join(",")
            }
            LineKind::Url | LineKind::Email => value.trim_ascii().to_owned(),
            LineKind::Number => match begun(&value) {
                Some((_, true)) => value,
                _ => String::new(),
            },
            _ => {
                let value = value.replacen('T', " ", usize::from(kind.pattern().contains(' ')));
                match is_written_as(&value, kind.pattern()) {
                    true => value,
                    false => String::new(),
                }
            }
        };
        let is_of_text = matches!(
            kind,
            LineKind::Text
                | LineKind::Search
                | LineKind::Telephone
                | LineKind::Url
                | LineKind::Email
                | LineKind::Password
        );
        let placeholder = match kind.pattern() {
            "" => node.attr("placeholder").unwrap_or_default(),
            pattern => pattern,
        };
        let size = match (is_of_text, kind.pattern()) {
            (true, _) => number(node, "size").unwrap_or(SIZE),
            // As wide as what may be written in it.
            (false, "") => number(node, "size").unwrap_or(SIZE / 2),
            (false, pattern) => pattern.len() as u32,
        };
        Some(Control::Line {
            kind,
            value,
            placeholder: placeholder.replace(['\r', '\n'], ""),
            size,
        })
    };
    let is_on = node.attr("checked").is_some();
    match kind.as_str() {
        "hidden" => None,
        // One whose picture there is, is that ([`super::read::Pictures`]).
        "image" => {
            let label = node.attr("alt").unwrap_or("Submit");
            Some(Control::Button(Some(label.to_owned())))
        }
        "search" => line(LineKind::Search),
        "tel" => line(LineKind::Telephone),
        "url" => line(LineKind::Url),
        "email" => line(LineKind::Email),
        "password" => line(LineKind::Password),
        "number" => line(LineKind::Number),
        "date" => line(LineKind::Date),
        "month" => line(LineKind::Month),
        "week" => line(LineKind::Week),
        "time" => line(LineKind::Time),
        "datetime-local" => line(LineKind::LocalDateAndTime),
        "checkbox" => Some(Control::Check {
            is_on,
            is_switch: node.attr("switch").is_some(),
        }),
        "radio" => Some(Control::Radio { is_on }),
        "range" => Some(Control::Range { at: slid(node) }),
        "color" => Some(Control::Colour(colour(value.unwrap_or_default()))),
        "file" => Some(Control::File),
        "submit" => Some(Control::Button(Some(value.unwrap_or("Submit").to_owned()))),
        "reset" => Some(Control::Button(Some(value.unwrap_or("Reset").to_owned()))),
        "button" => Some(Control::Button(Some(value.unwrap_or_default().to_owned()))),
        _ => line(LineKind::Text),
    }
}

/// The number that a text begins with (§2.3.4.3), and whether that is all of it and written as
/// a number is.
fn begun(text: &str) -> Option<(f64, bool)> {
    let own = text.trim_ascii_start();
    let digits = |at: usize| own.bytes().skip(at).take_while(u8::is_ascii_digit).count();
    let is_one_of = |at: usize, of: &[u8]| own.as_bytes().get(at).is_some_and(|ch| of.contains(ch));
    let from = usize::from(is_one_of(0, b"+-"));
    let mut end = from + digits(from);
    let mut is_all = !own.starts_with('+') && own.len() == text.len();
    if is_one_of(end, b".") {
        let part = digits(end + 1);
        if part > 0 || (end > from && is_one_of(end + 1, b"eE")) {
            is_all &= part > 0;
            end += 1 + part;
        }
    }
    if is_one_of(end, b"eE") {
        let part = end + 1 + usize::from(is_one_of(end + 1, b"+-"));
        if digits(part) > 0 {
            end = part + digits(part);
        }
    }
    // One that no number is as large as is none.
    let number = own.get(..end)?.parse::<f64>().ok()?;
    let is_all = is_all && end == own.len();
    number.is_finite().then_some((number, is_all))
}

/// Whether a value is a date, a month, a week, a time or two of them, in the form that
/// `pattern` has (§2.3.5): so many digits for so many letters, and no more of a month, a week,
/// a day or an hour than there is. A year may have more digits, and a time go on with its
/// seconds.
fn is_written_as(value: &str, pattern: &str) -> bool {
    // The last four digits of a year tell all that is asked of it but whether it is one.
    let digits = value.bytes().take_while(u8::is_ascii_digit).count();
    let is_dated = pattern.starts_with("yyyy");
    let (before, value) = value.split_at(if is_dated { digits.max(4) - 4 } else { 0 });
    let mut places = value.bytes().zip(pattern.bytes());
    let is_alike = places.all(|(own, place)| match place.is_ascii_lowercase() {
        true => own.is_ascii_digit(),
        false => own == place,
    });
    let Some(rest) = value.get(pattern.len()..).filter(|_| is_alike) else {
        return false;
    };
    let is_ended = rest.is_empty() || (pattern.ends_with("hh:mm") && is_seconds(rest));
    let number = |letters: &str, after: &str| {
        let at = pattern.find(&format!("{after}{letters}"))? + after.len();
        value.get(at..at + letters.len())?.parse::<u32>().ok()
    };
    let year = number("yyyy", "").unwrap_or(1);
    let is_year = year > 0 || before.bytes().any(|digit| digit != b'0');
    let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match number("mm", "yyyy-") {
        Some(2) => 28 + u32::from(is_leap),
        Some(4 | 6 | 9 | 11) => 30,
        _ => 31,
    };
    // The day of the week that it begins with, from Monday on, which is the same every 400
    // years. One that has 53 weeks begins with a Thursday, or with a Wednesday and is a leap
    // year (§2.3.5.8).
    let gone = year + 399;
    let first = (gone + gone / 4 - gone / 100 + gone / 400) % 7;
    let is_long = first == 3 || (first == 2 && is_leap);
    let mut parts = [
        (number("mm", "yyyy-"), 1, 12),
        (number("dd", "mm-"), 1, days),
        (number("ww", "W"), 1, 52 + u32::from(is_long)),
        (number("hh", ""), 0, 23),
        (number("mm", "hh:"), 0, 59),
    ]
    .into_iter();
    is_ended
        && is_year
        && parts.all(|(own, least, most)| own.is_none_or(|own| (least..=most).contains(&own)))
}

/// Whether a time goes on with its seconds, and with up to three digits of a part of one.
fn is_seconds(rest: &str) -> bool {
    let is_digits = |text: &str| text.bytes().all(|digit| digit.is_ascii_digit());
    let Some(seconds) = rest.strip_prefix(':') else {
        return false;
    };
    let (whole, part) = seconds.split_once('.').unwrap_or((seconds, "0"));
    let is_whole = whole.len() == 2 && is_digits(whole) && whole < "60";
    is_whole && (1..=3).contains(&part.len()) && is_digits(part)
}

/// How much of the way along a slider is (§4.10.5.1.13): between its `min`, 0, and its `max`,
/// 100, in the middle where it does not say, on the nearest of its steps, the later of two.
fn slid(node: &Node) -> f64 {
    let own = |name: &str| begun(node.attr(name)?);
    let of = |name: &str| own(name).map(|(number, _)| number);
    let least = of("min").unwrap_or(0.0);
    let most = of("max").unwrap_or(100.0);
    let whole = most - least;
    if whole <= 0.0 {
        return 0.0;
    }
    let stated = own("value").filter(|(_, is_all)| *is_all);
    let value = stated.map_or(least + whole / 2.0, |(value, _)| value.clamp(least, most));
    let any = |step: &str| step.eq_ignore_ascii_case("any");
    if node.attr("step").is_some_and(any) {
        return ((value - least) / whole).clamp(0.0, 1.0);
    }
    let step = of("step").filter(|step| *step > 0.0).unwrap_or(1.0);
    // The steps are from the least value on where that is stated, and from its own where not.
    let from = of("min").or(of("value")).unwrap_or(0.0);
    let near = from + ((value - from) / step + 0.5).floor() * step;
    let near = match near {
        near if near > most => near - step,
        near if near < least => near + step,
        near => near,
    };
    let is_one = (least..=most).contains(&near);
    let value = if is_one { near } else { value };
    ((value - least) / whole).clamp(0.0, 1.0)
}

/// A colour as the control has one, which is any that CSS has with nothing to be seen through
/// it, and black for what is none (§4.10.5.1.14).
fn colour(value: &str) -> Color {
    let read = parse_declaration("background-color", &component_values(tokenize(value)));
    let colour = match read {
        Parsed::Known(properties) => properties.into_iter().find_map(|property| match property {
            Property::BackgroundColor(colour) => Some(colour),
            _ => None,
        }),
        _ => None,
    };
    Color {
        a: u8::MAX,
        ..colour.unwrap_or(Color::BLACK)
    }
}

/// The control of a `<select>` (§4.10.7), its options in the order of the document.
fn select(dom: &Dom, node: &Node) -> Control {
    let mut choices: Vec<Choice> = Vec::new();
    let is_multiple = node.attr("multiple").is_some();
    // Each element with whether it is in a group, and in one that is disabled.
    let mut stack: Vec<(usize, bool, bool)> = Vec::new();
    let elements = |node: &Node| -> Vec<usize> {
        let children = node.children.iter().rev();
        let elements = children.filter_map(|child| match child {
            Child::Element(at) => Some(*at),
            Child::Text(_) => None,
        });
        elements.collect()
    };
    stack.extend(elements(node).into_iter().map(|at| (at, false, false)));
    while let Some((at, is_grouped, is_off)) = stack.pop() {
        let Some(node) = dom.nodes.get(at) else {
            continue;
        };
        let is_disabled = is_off || node.attr("disabled").is_some();
        let label = node.attr("label").filter(|label| !label.is_empty());
        match node.name.as_str() {
            "option" => {
                let text = collapsed(&text_in(dom, at));
                choices.push(Choice {
                    element: at,
                    label: label.map_or_else(|| text.clone(), str::to_owned),
                    value: node.attr("value").map_or(text, str::to_owned),
                    is_group: false,
                    is_grouped,
                    is_selected: node.attr("selected").is_some(),
                    is_disabled,
                });
            }
            name => {
                let is_group = name == "optgroup";
                if is_group {
                    choices.push(Choice {
                        element: at,
                        label: label.unwrap_or_default().to_owned(),
                        value: String::new(),
                        is_group,
                        is_grouped: false,
                        is_selected: false,
                        is_disabled,
                    });
                }
                let inner = elements(node).into_iter();
                stack.extend(inner.map(|at| (at, is_group || is_grouped, is_disabled)));
            }
        }
    }
    let rows = rows_of(node);
    if !is_multiple {
        // One is chosen: the last that says so, or, where one is always shown, the first
        // that can be.
        let last = choices.iter().rposition(|choice| choice.is_selected);
        let first = choices
            .iter()
            .position(|choice| !choice.is_group && !choice.is_disabled);
        let chosen = last.or(first.filter(|_| rows.is_none()));
        for (at, choice) in choices.iter_mut().enumerate() {
            choice.is_selected = chosen == Some(at);
        }
    }
    match rows {
        Some(rows) => Control::List { choices, rows },
        None => Control::DropDown(choices),
    }
}

/// How many rows a `<select>` shows of what there is to choose from, where it is a list and no
/// drop-down box (§15.5.16): the one with more than one of them, or with more than one chosen.
fn rows_of(node: &Node) -> Option<u32> {
    let is_multiple = node.attr("multiple").is_some();
    let size = number(node, "size").unwrap_or(if is_multiple { LISTED } else { 1 });
    (is_multiple || size > 1).then_some(size)
}

// ---- its boxes -------------------------------------------------------------------

/// The box of the element `at`, where that is a control which is shown, with what is in it;
/// and otherwise nothing, for the element is as any other.
#[inline(never)]
pub(super) fn push_control(
    out: &mut Vec<BoxNode>,
    build: &mut Build<'_>,
    at: usize,
    style: &ComputedStyle,
) -> bool {
    let anchor = u32::try_from(at).unwrap_or(u32::MAX);
    let Some(control) = Control::of(build.dom, at) else {
        return false;
    };
    let mut own = style.clone();
    let (children, is_middle) = match &control {
        Control::Line {
            kind,
            value,
            placeholder,
            ..
        } => {
            let shown = match kind {
                LineKind::Password => value.chars().map(|_| '\u{2022}').collect(),
                _ => value.clone(),
            };
            let line = written(&own, &shown, placeholder, WhiteSpace::Pre, anchor);
            (vec![line], true)
        }
        Control::Area {
            value, placeholder, ..
        } => {
            let lines = written(&own, value, placeholder, own.white_space, anchor);
            (vec![lines], false)
        }
        Control::Check { .. }
        | Control::Radio { .. }
        | Control::Range { .. }
        | Control::Colour(_) => {
            if !matches!(control, Control::Colour(_)) {
                bare(&mut own);
            }
            out.push(BoxNode::replaced(own, intrinsic(&control)).with_anchor(anchor));
            return true;
        }
        Control::File => (file(&own, anchor), true),
        Control::Button(Some(label)) => (
            vec![written(&own, label, "", WhiteSpace::Pre, anchor)],
            true,
        ),
        // [`push_button`]'s.
        Control::Button(None) => return false,
        Control::DropDown(choices) => {
            let shown = choices.iter().find(|choice| choice.is_selected);
            let label = shown.map_or("", |choice| choice.label.as_str());
            let label = written(&own, label, "", WhiteSpace::NoWrap, anchor);
            (vec![label, arrow(&own, anchor)], true)
        }
        Control::List { choices, .. } => {
            let rows = choices.iter().filter_map(|choice| row(build, &own, choice));
            (rows.collect(), false)
        }
    };
    match is_middle {
        true => own.centre(),
        false if own.display == Display::Inline => own.display = Display::InlineBlock,
        false => {}
    }
    out.push(BoxNode::element(own, children).with_anchor(anchor));
    true
}

/// The box of a `<button>`, with what its element holds in the middle of it.
///
/// It is nothing where the element is a flex container or a table, which has what it holds as
/// that has it, or is no box at all; and where it is in another button, which HTML has
/// nowhere (§4.10.6), for a nest of them is no deeper than one of other elements.
#[inline(never)]
pub(super) fn push_button(
    out: &mut Vec<BoxNode>,
    build: &mut Build<'_>,
    at: usize,
    style: &ComputedStyle,
) -> bool {
    let is_block = matches!(
        style.display,
        Display::Inline | Display::InlineBlock | Display::Block
    );
    let is_button = |node: &Node| node.is_html() && node.name == "button";
    let own = |at: usize| build.dom.nodes.get(at);
    let above = |at: &usize| own(*at).and_then(|node| node.parent);
    if !is_block || !own(at).is_some_and(is_button) {
        return false;
    }
    let mut round = std::iter::successors(above(&at), above);
    if round.any(|at| own(at).is_some_and(is_button)) {
        return false;
    }
    let mut children = Vec::new();
    super::read::push_contents(&mut children, build, at, style);
    let anchor = u32::try_from(at).unwrap_or(u32::MAX);
    button_round(out, style.clone(), children, anchor);
    true
}

#[inline(never)]
fn button_round(
    out: &mut Vec<BoxNode>,
    mut own: ComputedStyle,
    children: Vec<BoxNode>,
    anchor: u32,
) {
    let mut inner = held(&own);
    inner.white_space = own.white_space;
    own.centre();
    let inner = BoxNode::element(inner, children).with_anchor(anchor);
    out.push(BoxNode::element(own, vec![inner]).with_anchor(anchor));
}

/// Has a box with one in it have that in the middle of its height, as `align-content: center`
/// has it (§15.3.10).
trait Centre {
    fn centre(&mut self);
}

impl Centre for ComputedStyle {
    fn centre(&mut self) {
        self.align_items = AlignItems::Center;
        self.display = match self.display {
            Display::Inline | Display::InlineBlock | Display::InlineFlex => Display::InlineFlex,
            _ => Display::Flex,
        };
    }
}

/// Has a control that is painted have no edges and no ground, whatever a style sheet says of
/// those of every `<input>`: a box to tick is the user agent's to draw (§15.5.10, a
/// *"non-devolvable widget"*).
fn bare(own: &mut ComputedStyle) {
    own.border_style = Sides::all(BorderStyle::None);
    own.border_width = Sides::all(0.0);
    own.padding = Sides::all(LengthPercentage::Px(0.0));
    own.background_color = Color::TRANSPARENT;
    own.background_image = None;
}

/// The style of a box in a control that is as wide as the control has room for.
fn held(own: &ComputedStyle) -> ComputedStyle {
    let mut style = inline_box(own);
    style.display = Display::Block;
    style.flex_grow = 1.0;
    style.flex_basis = Size::Length(LengthPercentage::Px(0.0));
    style.min_width = MinSize::Length(LengthPercentage::Px(0.0));
    style
}

/// What is written in a control, or what it hints at where nothing is. With neither there is a
/// line all the same, which the control has its height and its baseline of.
fn written(
    own: &ComputedStyle,
    value: &str,
    placeholder: &str,
    white_space: WhiteSpace,
    anchor: u32,
) -> BoxNode {
    let mut style = held(own);
    style.white_space = white_space;
    let mut text = inline_box(&style);
    let shown = match value {
        "" => {
            text.color = HINT;
            placeholder
        }
        value => value,
    };
    let inside = match shown {
        "" => {
            let mut nothing = inline_box(&style);
            nothing.display = Display::InlineBlock;
            BoxNode::element(nothing, Vec::new())
        }
        shown => BoxNode::text(text, shown).with_anchor(anchor),
    };
    BoxNode::element(style, vec![inside]).with_anchor(anchor)
}

/// A button to choose a file with, and what is said where none is (§15.5.11).
fn file(own: &ComputedStyle, anchor: u32) -> Vec<BoxNode> {
    let mut button = inline_box(own);
    button.display = Display::Block;
    button.white_space = WhiteSpace::Pre;
    button.border_width = Sides::all(1.0);
    button.border_style = Sides::all(BorderStyle::Solid);
    button.border_color = Sides::all(HINT);
    button.background_color = Color {
        r: 0xef,
        g: 0xef,
        b: 0xef,
        a: 0xff,
    };
    let px = |value: f64| LengthPercentage::Px(value);
    button.padding.left = px(6.0);
    button.padding.right = px(6.0);
    let label = BoxNode::text(inline_box(&button), "Choose file").with_anchor(anchor);
    let none = written(own, "", " No file chosen", WhiteSpace::Pre, anchor);
    vec![
        BoxNode::element(button, vec![label]).with_anchor(anchor),
        none,
    ]
}

/// The arrow of a drop-down box, two thirds of an em wide and half as high.
fn arrow(own: &ComputedStyle, anchor: u32) -> BoxNode {
    let wide = own.font_size * 2.0 / 3.0;
    let mut style = inline_box(own);
    style.display = Display::Block;
    style.flex_shrink = 0.0;
    let gap = MarginValue::Length(LengthPercentage::Px(own.font_size / 4.0));
    *start_of(&mut style.margin, own.direction) = gap;
    BoxNode::replaced(style, Intrinsic::raster(wide, wide / 2.0)).with_anchor(anchor)
}

/// A row of a list: an option or the label of a group, on a band where it is chosen, which is
/// a quarter of the way from the list's ground to its ink as that of a field's list is.
fn row(build: &Build<'_>, own: &ComputedStyle, choice: &Choice) -> Option<BoxNode> {
    let anchor = u32::try_from(choice.element).unwrap_or(u32::MAX);
    let style = build.styles.styles.get(choice.element);
    let mut style = style.map_or_else(|| inline_box(own), Clone::clone);
    if style.display == Display::None {
        return None;
    }
    style.display = Display::Block;
    if choice.is_grouped {
        let indent = start_of(&mut style.padding, own.direction);
        if let LengthPercentage::Px(already) = indent {
            *indent = LengthPercentage::Px(*already + own.font_size);
        }
    }
    if choice.is_selected {
        let ground = match own.background_color.a {
            0 => WHITE,
            _ => own.background_color,
        };
        let part = |under: u8, ink: u8| ((u32::from(under) * 3 + u32::from(ink)) / 4) as u8;
        style.background_color = Color {
            r: part(ground.r, style.color.r),
            g: part(ground.g, style.color.g),
            b: part(ground.b, style.color.b),
            a: u8::MAX,
        };
    }
    // One with no label is a row all the same.
    let mut line = written(&style, &choice.label, "", WhiteSpace::NoWrap, anchor);
    line.style.flex_grow = 0.0;
    Some(BoxNode::element(style, vec![line]).with_anchor(anchor))
}

/// The side of a box that its lines begin at.
fn start_of<T>(sides: &mut Sides<T>, direction: Direction) -> &mut T {
    match direction {
        Direction::Ltr => &mut sides.left,
        Direction::Rtl => &mut sides.right,
    }
}

/// How large a control is that is painted, where no style says: one that is made wider is as
/// high as it was, for it is no picture with proportions of its own.
fn intrinsic(control: &Control) -> Intrinsic {
    let (width, height) = match control {
        Control::Check {
            is_switch: true, ..
        } => (26.0, 13.0),
        Control::Range { .. } => (129.0, 16.0),
        Control::Colour(_) => (32.0, 17.0),
        _ => (13.0, 13.0),
    };
    Intrinsic {
        width: Some(width),
        height: Some(height),
        ratio: None,
    }
}

// ---- its size by its font ----------------------------------------------------------

/// Has each control that is as large as its font makes it be that, once it is known which face
/// that is (§15.5.6): one of text as wide as so many characters, a list as high as so many
/// rows, a drop-down box as wide as the widest of what is in it.
pub(super) fn size<M: Metrics>(tree: &mut BoxNode, dom: &Dom, metrics: &M) {
    let is_control = |node: &Node| {
        node.is_html() && matches!(node.name.as_str(), "input" | "select" | "textarea")
    };
    if !dom.nodes.iter().any(is_control) {
        return;
    }
    let mut stack = vec![tree];
    while let Some(node) = stack.pop() {
        let element = node.anchor.and_then(|at| dom.nodes.get(at as usize));
        if element.is_some_and(is_control) {
            let at = node.anchor.unwrap_or_default() as usize;
            if let Some(control) = Control::of(dom, at) {
                sized(node, &control, metrics);
            }
            // What is in it is of the same element.
            continue;
        }
        if let Content::Children(children) = &mut node.content {
            stack.extend(children);
        }
    }
}

fn sized<M: Metrics>(node: &mut BoxNode, control: &Control, metrics: &M) {
    let consumed = tinker_pdf_layout::style::consume(&node.style);
    let font = consumed.font();
    let px = |value: f64| Size::Length(LengthPercentage::Px(value));
    let line = match node.style.line_height {
        LineHeight::Normal => metrics.vertical(&font).height(),
        LineHeight::Number(times) => times * node.style.font_size,
        LineHeight::Px(height) => height,
    };
    // What a box is wide and high with its edges, where that is what it states.
    let is_whole = node.style.box_sizing == BoxSizing::BorderBox;
    let edge = |padding: LengthPercentage, border: f64| match (is_whole, padding) {
        (false, _) => 0.0,
        (true, LengthPercentage::Px(padding)) => padding + border,
        (true, LengthPercentage::Percent(_)) => border,
    };
    let (padding, border) = (&node.style.padding, &consumed.border_width);
    let across = edge(padding.left, border.left) + edge(padding.right, border.right);
    let down = edge(padding.top, border.top) + edge(padding.bottom, border.bottom);
    let (mut width, mut height) = (None, None);
    match control {
        Control::Line { size, .. } => {
            let (average, widest) = characters(metrics, &font);
            width = Some(f64::from(size - 1) * average + widest);
        }
        Control::Area { columns, rows, .. } => {
            let (average, _) = characters(metrics, &font);
            width = Some(f64::from(*columns) * average);
            height = Some(f64::from(*rows) * line);
        }
        Control::List { rows, .. } => height = Some(f64::from(*rows) * line),
        Control::DropDown(choices) => {
            let widths = choices.iter().map(|choice| {
                let indent = if choice.is_grouped {
                    node.style.font_size
                } else {
                    0.0
                };
                metrics.measure(&choice.label, &font) + indent
            });
            let widest = widths.fold(0.0, f64::max);
            if let Content::Children(children) = &mut node.content {
                if let Some(label) = children.first_mut() {
                    label.style.min_width = MinSize::Length(LengthPercentage::Px(widest));
                }
            }
        }
        _ => {}
    }
    if let (Size::Auto, Some(width)) = (node.style.width, width) {
        node.style.width = px(width + across);
    }
    if let (Size::Auto, Some(height)) = (node.style.height, height) {
        node.style.height = px(height + down);
    }
}

/// How wide the characters of a font are on the average and how wide the widest is, of those
/// of ASCII that are seen and the space.
fn characters<M: Metrics>(metrics: &M, font: &FontRequest<'_>) -> (f64, f64) {
    let widths: Vec<f64> = (' '..='~').map(|ch| metrics.advance(ch, font)).collect();
    let widest = widths.iter().copied().fold(0.0, f64::max);
    // By how much each is less, so that those that are all as wide are so on the average too.
    let less: f64 = widths.iter().map(|own| widest - own).sum();
    (widest - less / widths.len() as f64, widest)
}

// ---- its mark --------------------------------------------------------------------

/// What is painted of a control in the box that has it, and the ink it is in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mark {
    kind: Marked,
    ink: Color,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Marked {
    Check(bool),
    Switch(bool),
    Radio(bool),
    Range(f64),
    Colour(Color),
    Arrow,
}

impl Mark {
    /// The mark of the element `at`, if it is a control that has one.
    pub(crate) fn of(dom: &Dom, at: usize, style: &ComputedStyle) -> Option<Mark> {
        let kind = match Control::of(dom, at)? {
            Control::Check { is_on, is_switch } => match is_switch {
                true => Marked::Switch(is_on),
                false => Marked::Check(is_on),
            },
            Control::Radio { is_on } => Marked::Radio(is_on),
            Control::Range { at } => Marked::Range(at),
            Control::Colour(colour) => Marked::Colour(colour),
            Control::DropDown(_) => Marked::Arrow,
            _ => return None,
        };
        let ink = style.color;
        Some(Mark { kind, ink })
    }
}

/// Paints a control's mark in its box. A tick is that of the look which a check box has as a
/// field (`tinker_pdf_cos::appearance`), and so is the dot of a radio button.
pub(crate) fn draw(page: &mut PageBuilder, fragment: &ReplacedFragment, frame: &Frame, mark: Mark) {
    let (w, h) = (fragment.width * PX_TO_PT, fragment.height * PX_TO_PT);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let (x, y) = (frame.x(fragment.x), frame.y(fragment.y + fragment.height));
    let operands = [x, y, w, h];
    if !operands.iter().all(|operand| operand.is_finite()) {
        return;
    }
    // A box to tick is a square in the middle of what it has, and a switch two of them.
    let wide = match mark.kind {
        Marked::Check(_) | Marked::Radio(_) => Some(1.0),
        Marked::Switch(_) => Some(2.0),
        _ => None,
    };
    let (x, y, w, h) = match wide {
        Some(wide) if w > wide * h => (x + (w - wide * h) / 2.0, y, wide * h, h),
        Some(wide) => (x, y + (h - w / wide) / 2.0, w, w / wide),
        None => (x, y, w, h),
    };
    let side = w.min(h);
    let of = |part: u8| f64::from(part) / 255.0;
    let ink = mark.ink;
    page.set_fill_rgb(of(ink.r), of(ink.g), of(ink.b));
    page.set_stroke_rgb(of(ink.r), of(ink.g), of(ink.b));
    let border = (side * 0.06).clamp(0.5, 1.5);
    let circle =
        |cx: f64, cy: f64, r: f64| rounded_path((cx - r, cy - r, 2.0 * r, 2.0 * r), [(r, r); 4]);
    // Its line is in its box, so a framed one is half of that in from the edge.
    let framed = |r: Option<f64>| {
        let rect = (x + border / 2.0, y + border / 2.0, w - border, h - border);
        match r {
            Some(r) => rounded_path(rect, [(r, r); 4]),
            None => format!("{} {} {} {} re", rect.0, rect.1, rect.2, rect.3),
        }
    };
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let mut drawn = String::new();
    match mark.kind {
        Marked::Check(is_on) => {
            drawn += &format!("{border} w {} S", framed(None));
            if is_on {
                let at = |across: f64, up: f64| format!("{} {}", x + w * across, y + h * up);
                drawn += &format!(
                    " {} w 1 J 1 j {} m {} l {} l S",
                    (side * 0.12).max(0.5),
                    at(0.22, 0.52),
                    at(0.42, 0.26),
                    at(0.78, 0.76)
                );
            }
        }
        Marked::Radio(is_on) => {
            let r = side / 2.0 - border / 2.0;
            drawn += &format!("{border} w {} S", circle(cx, cy, r));
            if is_on {
                drawn += &format!(" {} f", circle(cx, cy, side / 4.0));
            }
        }
        Marked::Switch(is_on) => {
            drawn += &format!("{border} w {} S", framed(Some(side / 2.0 - border / 2.0)));
            let at = if is_on { x + w - h / 2.0 } else { x + h / 2.0 };
            let painted = if is_on { "f" } else { "S" };
            drawn += &format!(" {} {painted}", circle(at, cy, h / 2.0 - 2.0 * border));
        }
        Marked::Range(at) => {
            let r = side / 2.0;
            let thumb = x + r + (w - 2.0 * r) * at;
            drawn += &format!(
                "{} w 1 J {} {cy} m {} {cy} l S",
                side / 8.0,
                x + r,
                x + w - r
            );
            drawn += &format!(" {} f", circle(thumb, cy, r));
        }
        Marked::Colour(colour) => {
            let [r, g, b] = [colour.r, colour.g, colour.b].map(of);
            drawn += &format!("{r} {g} {b} rg {x} {y} {w} {h} re f");
        }
        Marked::Arrow => {
            let (top, right) = (y + h, x + w);
            drawn += &format!("{x} {top} m {right} {top} l {cx} {y} l h f");
        }
    }
    page.raw(format!("q {drawn} Q").as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epub::xhtml;

    fn read(body: &str) -> Dom {
        let markup = format!(
            "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>T</title></head>\
             <body>{body}</body></html>"
        );
        xhtml::read(markup.as_bytes(), &tinker_pdf_xml::Limits::DEFAULT).expect("it is read")
    }

    /// Each control of a document with its element, in the order of that.
    fn controls(dom: &Dom) -> Vec<(usize, Control)> {
        let all = (0..dom.nodes.len()).filter_map(|at| Some((at, Control::of(dom, at)?)));
        all.collect()
    }

    /// **The state of a control is what its element says**, and is there for whoever has the
    /// tree: here a form with one of each sort of field.
    #[test]
    fn a_control_and_its_state_are_read_from_its_element() {
        let dom = read(
            r##"<form><input name="a" value="x&#10;y"/><input type="checkbox" checked=""/>
            <input type="radio"/><input type="range" min="0" max="8" value="6"/>
            <input type="color" value="#010203"/><input type="hidden" value="h"/>
            <input type="file"/><input type="submit"/><textarea rows="3">t</textarea>
            <button>b</button><select/></form><p>not one</p>"##,
        );
        let line = Control::Line {
            kind: LineKind::Text,
            value: "xy".to_owned(),
            placeholder: String::new(),
            size: 20,
        };
        let area = Control::Area {
            value: "t".to_owned(),
            placeholder: String::new(),
            columns: 20,
            rows: 3,
        };
        let colour = Color {
            r: 1,
            g: 2,
            b: 3,
            a: 0xff,
        };
        let expected = [
            line,
            Control::Check {
                is_on: true,
                is_switch: false,
            },
            Control::Radio { is_on: false },
            Control::Range { at: 0.75 },
            Control::Colour(colour),
            Control::File,
            Control::Button(Some("Submit".to_owned())),
            area,
            Control::Button(None),
            Control::DropDown(Vec::new()),
        ];
        let found = controls(&dom);
        assert_eq!(found.len(), expected.len());
        for ((at, control), expected) in found.iter().zip(&expected) {
            assert_eq!(control, expected, "{:?}", dom.nodes[*at].name);
        }
    }

    /// The options of a `<select>` with what they are sent as, wherever in it they are, and
    /// which of them are chosen: every one that says so where there may be more than one,
    /// and otherwise the last of those, or the first that can be.
    #[test]
    fn the_options_of_a_select_are_those_of_the_document() {
        let of = |attributes: &str, options: &str| {
            let dom = read(&format!("<select {attributes}>{options}</select>"));
            controls(&dom).remove(0).1
        };
        let options = r#"<option value="1"> a  b </option><optgroup label="G" disabled="">
            <option selected="">c</option></optgroup><option label="D" selected="">d</option>"#;
        let choice = |label: &str, value: &str| Choice {
            element: 0,
            label: label.to_owned(),
            value: value.to_owned(),
            is_group: false,
            is_grouped: false,
            is_selected: false,
            is_disabled: false,
        };
        let plain = [
            choice("a b", "1"),
            Choice {
                is_group: true,
                is_disabled: true,
                ..choice("G", "")
            },
            Choice {
                is_grouped: true,
                is_disabled: true,
                ..choice("c", "c")
            },
            choice("D", "d"),
        ];
        let chosen = |which: &[usize]| {
            let mut choices = plain.to_vec();
            for at in which {
                choices[*at].is_selected = true;
            }
            choices
        };
        let without = |choices: Vec<Choice>| -> Vec<Choice> {
            let choices = choices.into_iter();
            choices.map(|own| Choice { element: 0, ..own }).collect()
        };
        let unselected = options.replace(r#" selected="""#, "");
        for (attributes, options, which, is_list, listed) in [
            ("", options, &[3][..], false, 0),
            ("", &unselected, &[0][..], false, 0),
            (r#"size="1""#, options, &[3][..], false, 0),
            (r#"size="5""#, options, &[3][..], true, 5),
            (r#"size="5""#, &unselected, &[][..], true, 5),
            (r#"multiple="""#, options, &[2, 3][..], true, 4),
            (r#"multiple="" size="1""#, options, &[2, 3][..], true, 1),
        ] {
            match of(attributes, options) {
                Control::DropDown(choices) => {
                    assert!(!is_list, "{attributes}");
                    assert_eq!(without(choices), chosen(which), "{attributes}");
                }
                Control::List { choices, rows } => {
                    assert!(is_list, "{attributes}");
                    assert_eq!(rows, listed, "{attributes}");
                    assert_eq!(without(choices), chosen(which), "{attributes}");
                }
                other => panic!("{other:?}"),
            }
        }
        let first_can_be = r#"<option disabled="">a</option><option>b</option>"#;
        let Control::DropDown(choices) = of("", first_can_be) else {
            panic!("it is a drop-down box");
        };
        assert_eq!(choices.iter().position(|own| own.is_selected), Some(1));
    }

    /// **A value that is none of its kind is no value** (§4.10.5): a day that no month has, a
    /// week that no year has, an hour past the last, or a number in words.
    #[test]
    fn a_value_that_is_none_of_its_kind_is_no_value() {
        for (kind, written, expected) in [
            ("date", "2024-02-29", "2024-02-29"),
            ("date", "2023-02-29", ""),
            ("date", "2000-02-29", "2000-02-29"),
            ("date", "1900-02-29", ""),
            ("date", "2026-04-31", ""),
            ("date", "2026-13-01", ""),
            ("date", "2026-1-1", ""),
            ("date", "26-01-01", ""),
            ("date", "2026-01-01T", ""),
            ("date", "\u{e9}026-01-01", ""),
            ("month", "2026-12", "2026-12"),
            ("month", "2026-00", ""),
            ("date", "12026-01-01", "12026-01-01"),
            ("date", "12025-02-29", ""),
            ("date", "10000-02-29", "10000-02-29"),
            ("date", "0000-01-01", ""),
            ("date", "00000-01-01", ""),
            // Its first day is a Thursday, or it is a Wednesday and the year is a leap year.
            ("week", "2026-W53", "2026-W53"),
            ("week", "2020-W53", "2020-W53"),
            ("week", "2025-W53", ""),
            ("week", "2025-W52", "2025-W52"),
            ("week", "2014-W53", ""),
            ("week", "2026-W54", ""),
            ("week", "2026-w05", ""),
            ("time", "23:59", "23:59"),
            ("time", "24:00", ""),
            ("time", "12:60", ""),
            ("time", "12:30:59", "12:30:59"),
            ("time", "12:30:59.125", "12:30:59.125"),
            ("time", "12:30:60", ""),
            ("time", "12:30:5", ""),
            ("time", "12:30:", ""),
            ("datetime-local", "2026-12-31T23:59", "2026-12-31 23:59"),
            (
                "datetime-local",
                "2026-12-31 23:59:01",
                "2026-12-31 23:59:01",
            ),
            ("datetime-local", "2026-12-31", ""),
            ("number", "-1.5e3", "-1.5e3"),
            ("number", ".5", ".5"),
            ("number", "5.", ""),
            ("number", "5.e1", ""),
            ("number", " 5", ""),
            ("number", "5px", ""),
            ("number", "+1", ""),
            ("number", "inf", ""),
            ("number", "NaN", ""),
            ("number", "1e999", ""),
            ("number", "one", ""),
            ("email", " a@b ", "a@b"),
            ("email", " a@b , c@d", "a@b , c@d"),
            ("email\" multiple=\"", " a@b , c@d", "a@b,c@d"),
            ("text", " as it is ", " as it is "),
        ] {
            let dom = read(&format!(r#"<input type="{kind}" value="{written}"/>"#));
            let Control::Line { value, .. } = controls(&dom).remove(0).1 else {
                panic!("{kind} is a line to write in");
            };
            assert_eq!(value, expected, "{kind}: {written:?}");
        }
    }

    /// **A slider is at the nearest of its steps** (§4.10.5.3.8), the later where two are as
    /// near, that is between its least value and its greatest. They are from its least value
    /// on where it states that, and from the value that it states where not. What comes after
    /// a number in an attribute is passed over, but the value has to be one.
    #[test]
    fn a_slider_is_at_the_nearest_of_its_steps() {
        for (attributes, expected) in [
            ("", 0.5),
            (r#"value="2.5""#, 0.025),
            (r#"min="0" value="2.5""#, 0.03),
            (r#"min="0" value="2.4""#, 0.02),
            (r#"value="150.5""#, 0.995),
            (r#"value="-0.5""#, 0.005),
            (r#"min="1" max="4" step="2" value="4""#, 2.0 / 3.0),
            (r#"min="0" max="10px" step="0" value="7""#, 0.7),
            (r#"min=" +1e1" max="2.e1" value="15""#, 0.5),
            (r#"min="0" max="10" value=" 7""#, 0.5),
            (r#"min="0" max="10" step="ANY" value="0.01""#, 0.001),
            (r#"min="0" max="1" step="5" value="0.4""#, 0.0),
            (r#"max="1" step="5" value="7""#, 1.0),
            (r#"min="3" max="3""#, 0.0),
        ] {
            let dom = read(&format!(r#"<input type="range" {attributes}/>"#));
            let Control::Range { at } = controls(&dom).remove(0).1 else {
                panic!("it is a slider");
            };
            assert!((at - expected).abs() < 1e-12, "{attributes}: {at}");
        }
    }

    /// A number is one with digits first, and more than nothing; and one that no number holds
    /// is as many as there may be.
    #[test]
    fn a_number_of_an_attribute_is_more_than_nothing() {
        for (written, expected) in [
            ("7", Some(7)),
            (" +7px", Some(7)),
            ("0", None),
            ("-3", None),
            ("", None),
            ("x7", None),
            ("99999999999999999999", Some(MOST)),
        ] {
            let dom = read(&format!(r#"<input size="{written}"/>"#));
            let node = dom.nodes.iter().find(|node| node.name == "input");
            assert_eq!(
                number(node.expect("it is there"), "size"),
                expected,
                "{written:?}"
            );
        }
    }
}
