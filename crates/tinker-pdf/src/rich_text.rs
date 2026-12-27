//! Rich text: the text of a markup annotation or of a form field with its styles
//! (ISO 32000-1 12.7.3.4).
//!
//! Feature documentation: `docs/features/editing.md`, *Rich text*.
//!
//! A rich text is XHTML, whose elements say with a few properties of CSS what they look
//! like: an annotation has one as its `/RC` and a field as its `/RV`, and what neither says
//! of its looks is in a default style, `/DS`. [`RichTextTree`] is one that is read, by the
//! reader of markup, the cascade and the values that an EPUB's chapter is read by, so what
//! those know beyond the elements and the properties that 12.7.3.4 has is known of a rich
//! text as well.
//!
//! ```
//! use tinker_pdf::rich_text::RichTextTree;
//!
//! # fn main() -> Result<(), tinker_pdf::rich_text::RichTextError> {
//! let text = RichTextTree::read(
//!     "<body xmlns='http://www.w3.org/1999/xhtml'><p>Pay by <b>Friday</b></p></body>",
//!     Some("font: 18pt Arial"),
//! )?;
//! let paragraph = text.children(text.root()).next().expect("a paragraph");
//! let day = text.children(paragraph).last().expect("the day");
//! let style = text.style(day).expect("how the day looks");
//! assert_eq!((style.families[0].as_str(), style.weight), ("Arial", 700));
//! # Ok(())
//! # }
//! ```

mod declared;
mod form_fonts;
pub(crate) mod set;

use core::fmt;

use tinker_pdf_css::cascade::ComputedStyle;
use tinker_pdf_css::property::{
    Direction, Display, Float, FontFamily, FontStyle, LengthPercentage, LineHeight, Position,
    TextAlign, TextDecoration, VerticalAlign,
};
use tinker_pdf_layout::flow::{SUB_DROP, SUPER_RISE};
use tinker_pdf_xml::Limits as XmlLimits;

use crate::epub::read::{NoResources, Reading, PX_TO_PT};
use crate::epub::xhtml::{self, Child, Dom, MarkupDefect};
use crate::epub::{self, BookLayout, Limits, Sheet};
use crate::layout_api::Align;
use crate::typography::Typography;
use crate::Color;
use declared::{Declared, Stretched};

/// What a rich text looks like where nothing says how: a paragraph has no room round it,
/// and one with nothing in it is a line.
const STYLESHEET: &str = "body, p { margin: 0 }
    p:empty::before { content: '\\A'; white-space: pre }";

/// The name that a rich text goes by where a document has a path.
const NAME: &str = "rich-text";

/// A rich text as a tree of elements and text, each with the style that comes of all that
/// is said of it.
///
/// What a rich text says, and which of it is slanted:
///
/// ```
/// # use tinker_pdf::rich_text::{RichTextNode, RichTextTree};
/// fn slanted(tree: &RichTextTree, node: RichTextNode, out: &mut Vec<String>) {
///     if let (Some(text), Some(parent)) = (tree.text(node), tree.parent(node)) {
///         if tree.style(node).is_some_and(|style| style.italic) {
///             out.push(format!("{text} ({})", tree.name(parent).unwrap_or_default()));
///         }
///     }
///     for child in tree.children(node) {
///         slanted(tree, child, out);
///     }
/// }
/// let text = "<body><p>Not <i>one</i>, <span style='font-style:italic'>two</span>.</p></body>";
/// let tree = RichTextTree::read(text, None)?;
/// let mut out = Vec::new();
/// slanted(&tree, tree.root(), &mut out);
/// assert_eq!(out, ["one (i)", "two (span)"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct RichTextTree {
    dom: Dom,
    /// The style of each element of the tree.
    styles: Vec<RichTextStyle>,
    root: usize,
    warnings: Vec<RichTextWarning>,
}

/// An element or a text of a [`RichTextTree`], which is the one tree it means anything to,
/// with its copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RichTextNode {
    element: usize,
    /// Where the text is among the children of the element, for one that is a text.
    text: Option<usize>,
}

/// How a rich text looks.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct RichTextStyle {
    /// The families of fonts that are asked for, the first of them that has the characters
    /// before the others. One of the kinds that CSS has a word for, such as `sans-serif`,
    /// is that word.
    pub families: Vec<String>,
    /// The size, in points.
    pub size: f64,
    /// The weight, of which 400 is a regular one and 700 is a bold one.
    pub weight: u16,
    /// Whether the letters slope.
    pub italic: bool,
    /// How wide the letters are, of a family that has more than one width.
    pub stretch: FontStretch,
    /// The colour, in sRGB.
    pub colour: Color,
    /// Which edge the lines of the paragraph are set to.
    pub align: Align,
    /// How far above the line that the paragraph stands on, in points: less than nothing for
    /// what is below it. One that only the line or the face can tell, such as `top`, is none
    /// here.
    pub rise: f64,
    /// Whether there is a line under the text.
    pub underline: bool,
    /// Whether there is a line over the text.
    pub overline: bool,
    /// Whether there is a line through the text.
    pub line_through: bool,
}

/// How wide the letters of a face are among those of its family, the narrowest first.
///
/// ```
/// # use tinker_pdf::rich_text::{FontStretch, RichTextTree};
/// let text = "<body><p style='font-stretch: condensed'>Terms</p></body>";
/// let tree = RichTextTree::read(text, None)?;
/// let terms = tree.children(tree.root()).next().and_then(|terms| tree.style(terms));
/// let stretch = terms.map(|style| style.stretch).ok_or("no paragraph")?;
/// assert_eq!(stretch, FontStretch::Condensed);
/// // Whether a face that is a little wider than that is still narrower than a regular one.
/// assert!((FontStretch::Condensed..FontStretch::Normal).contains(&FontStretch::SemiCondensed));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FontStretch {
    /// `ultra-condensed`, the narrowest.
    UltraCondensed,
    /// `extra-condensed`.
    ExtraCondensed,
    /// `condensed`.
    Condensed,
    /// `semi-condensed`.
    SemiCondensed,
    /// `normal`.
    #[default]
    Normal,
    /// `semi-expanded`.
    SemiExpanded,
    /// `expanded`.
    Expanded,
    /// `extra-expanded`.
    ExtraExpanded,
    /// `ultra-expanded`, the widest.
    UltraExpanded,
}

/// Something of a rich text that is not as its author has it.
///
/// ```
/// # use tinker_pdf::rich_text::{RichTextTree, RichTextWarning};
/// let text = "<body><p style='text-shadow: 1pt 1pt red'>Paid</p></body>";
/// for warning in RichTextTree::read(text, None)?.warnings() {
///     match warning {
///         RichTextWarning::PropertyUnsupported { property, declarations } => {
///             assert_eq!((property.as_str(), *declarations), ("text-shadow", 1));
///         }
///         other => return Err(other.to_string().into()),
///     }
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RichTextWarning {
    /// The text is not well-formed XML, and is read as HTML, whose rules give every text a
    /// tree.
    ///
    /// Remedy: none is needed where the text looks as it should. Otherwise
    /// write it as XHTML that is well formed (12.7.3.4).
    NotXml,
    /// The text goes on, or is nested deeper, past what is read of one.
    ///
    /// Remedy: write a shorter text, or one that is not nested so deep.
    Truncated,
    /// A property that is not honoured, or not at the value that it has.
    ///
    /// Remedy: keep to the properties that 12.7.3.4 has.
    PropertyUnsupported {
        /// The property, as CSS or the text has it.
        property: String,
        /// How many times it is declared, the default style's among them.
        declarations: usize,
    },
    /// A declaration that cannot be read.
    ///
    /// Remedy: write the declaration as `property: value`.
    DeclarationUnreadable {
        /// Its property, or what is there of it where it has none.
        property: String,
        /// How many times it is declared, the default style's among them.
        declarations: usize,
    },
}

impl fmt::Display for RichTextWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let times = |f: &mut fmt::Formatter<'_>, declarations| match declarations {
            1 => Ok(()),
            _ => write!(f, ", {declarations} times"),
        };
        match self {
            RichTextWarning::NotXml => {
                f.write_str("the rich text is not well-formed XML, and is read as HTML")
            }
            RichTextWarning::Truncated => {
                f.write_str("the rich text goes on past what is read of one")
            }
            RichTextWarning::PropertyUnsupported {
                property,
                declarations,
            } => {
                write!(f, "{property} is not honoured")?;
                times(f, *declarations)
            }
            RichTextWarning::DeclarationUnreadable {
                property,
                declarations,
            } => {
                write!(f, "a declaration of {property} cannot be read")?;
                times(f, *declarations)
            }
        }
    }
}

/// Why a rich text was not read.
///
/// ```
/// # use tinker_pdf::rich_text::{RichTextError, RichTextTree};
/// assert_eq!(RichTextTree::read("", None).err(), Some(RichTextError::Empty));
/// assert!(RichTextTree::read("<body/>", None).is_ok(), "a body, and nothing in it");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RichTextError {
    /// There is nothing in it.
    ///
    /// Remedy: give a text that says something.
    Empty,
    /// Its elements or their styles are more than are read of one text.
    ///
    /// Remedy: write the text with fewer elements and styles.
    TooLarge,
}

impl fmt::Display for RichTextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RichTextError::Empty => "the rich text is empty",
            RichTextError::TooLarge => "the rich text has more in it than is read of one",
        })
    }
}

impl std::error::Error for RichTextError {}

impl FontStretch {
    /// Each width, and the word that CSS has for it.
    const KEYWORDS: [(FontStretch, &'static str); 9] = [
        (FontStretch::UltraCondensed, "ultra-condensed"),
        (FontStretch::ExtraCondensed, "extra-condensed"),
        (FontStretch::Condensed, "condensed"),
        (FontStretch::SemiCondensed, "semi-condensed"),
        (FontStretch::Normal, "normal"),
        (FontStretch::SemiExpanded, "semi-expanded"),
        (FontStretch::Expanded, "expanded"),
        (FontStretch::ExtraExpanded, "extra-expanded"),
        (FontStretch::UltraExpanded, "ultra-expanded"),
    ];

    /// The width that the descriptor of a font has `name` for (9.8.1 Table 122): the words of
    /// CSS as one, as in `UltraCondensed`.
    fn from_name(name: &str) -> Option<FontStretch> {
        let name = name.to_ascii_lowercase();
        let mut keywords = Self::KEYWORDS.into_iter();
        keywords
            .find_map(|(stretch, keyword)| (keyword.replace('-', "") == name).then_some(stretch))
    }

    /// The width that CSS has `word`, in small letters, for.
    fn from_keyword(word: &str) -> Option<FontStretch> {
        let mut keywords = Self::KEYWORDS.into_iter();
        keywords.find_map(|(stretch, keyword)| (keyword == word).then_some(stretch))
    }
}

impl RichTextTree {
    /// Reads `rich`, an annotation's `/RC` or a field's `/RV`, over `default_style`, the
    /// `/DS` beside it. What neither says is as CSS has it: twelve points of black serif
    /// letters, set to the start of the line.
    ///
    /// Its root is `<body>`, by 12.7.3.4. A text whose root is another element is read as
    /// well, one with `<html>` round its `<body>` among them. Nothing that it names is
    /// fetched.
    ///
    /// # Errors
    ///
    /// [`RichTextError::Empty`] for a text with nothing in it, and
    /// [`RichTextError::TooLarge`] for one with more than is read.
    pub fn read(rich: &str, default_style: Option<&str>) -> Result<RichTextTree, RichTextError> {
        let limits = Limits::DEFAULT;
        let Readied {
            dom,
            root,
            stretches,
            mut warnings,
            counted,
        } = Readied::of(rich, default_style.unwrap_or_default(), &limits)?;
        let sheet = Sheet {
            author: STYLESHEET,
            layout: BookLayout::default(),
            typography: Typography::default(),
            margin: 0.0,
            paginated: false,
        };
        let reading = epub::styled(&mut NoResources, NAME, dom, &sheet, &limits);
        let reading = reading.map_err(|_| RichTextError::TooLarge)?;
        warn_of_sheets(&reading, &counted, &mut warnings);
        Ok(RichTextTree {
            styles: styles_of(&reading, &stretches),
            dom: reading.dom,
            root,
            warnings,
        })
    }

    /// The element that everything of the text is in: its `<body>`, as a rule.
    #[must_use]
    pub fn root(&self) -> RichTextNode {
        RichTextNode {
            element: self.root,
            text: None,
        }
    }

    /// What is in an element, its elements and the texts between them in their order; and
    /// nothing for a text.
    pub fn children(
        &self,
        node: RichTextNode,
    ) -> impl DoubleEndedIterator<Item = RichTextNode> + '_ {
        let inside = self.dom.nodes.get(node.element);
        let inside = inside.filter(|_| node.text.is_none());
        let children = inside.map_or(&[][..], |inside| &inside.children[..]);
        children
            .iter()
            .enumerate()
            .map(move |(at, child)| match child {
                Child::Element(element) => RichTextNode {
                    element: *element,
                    text: None,
                },
                Child::Text(_) => RichTextNode {
                    element: node.element,
                    text: Some(at),
                },
            })
    }

    /// The element that `node` is in; `None` for the one that everything is in.
    #[must_use]
    pub fn parent(&self, node: RichTextNode) -> Option<RichTextNode> {
        let element = match node.text {
            Some(_) => node.element,
            None if node.element == self.root => return None,
            None => self.dom.nodes.get(node.element)?.parent?,
        };
        Some(RichTextNode {
            element,
            text: None,
        })
    }

    /// The name of an element, as `p` or `span`; `None` for a text.
    #[must_use]
    pub fn name(&self, node: RichTextNode) -> Option<&str> {
        let element = self.dom.nodes.get(node.element);
        element
            .filter(|_| node.text.is_none())
            .map(|element| element.name.as_str())
    }

    /// The characters of a text, with the white space that its lines are broken and
    /// indented by; `None` for an element.
    #[must_use]
    pub fn text(&self, node: RichTextNode) -> Option<&str> {
        match self.dom.nodes.get(node.element)?.children.get(node.text?)? {
            Child::Text(text) => Some(text),
            Child::Element(_) => None,
        }
    }

    /// An attribute of an element by the name that the text has it under, as `style` or
    /// `xfa:APIVersion`; `None` for one that it does not have, and for a text.
    ///
    /// ```
    /// # use tinker_pdf::rich_text::RichTextTree;
    /// // Which program wrote a rich text, which the element round it all says.
    /// let text = "<body xmlns:xfa='http://www.xfa.org/schema/xfa-data/1.0/' \
    ///             xfa:APIVersion='Notebook:4.0'><p>Paid</p></body>";
    /// let tree = RichTextTree::read(text, None)?;
    /// assert_eq!(tree.attribute(tree.root(), "xfa:APIVersion"), Some("Notebook:4.0"));
    /// assert_eq!(tree.attribute(tree.root(), "style"), None);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn attribute(&self, node: RichTextNode, name: &str) -> Option<&str> {
        let element = self.dom.nodes.get(node.element);
        element
            .filter(|_| node.text.is_none())
            .and_then(|element| element.attr(name))
    }

    /// How an element or a text looks. A text looks as the element that it is in.
    #[must_use]
    pub fn style(&self, node: RichTextNode) -> Option<&RichTextStyle> {
        self.styles.get(node.element)
    }

    /// What of the text is not as its author has it.
    ///
    /// ```
    /// # use tinker_pdf::rich_text::{RichTextTree, RichTextWarning};
    /// // A paragraph that is not closed, and a declaration without a value.
    /// let tree = RichTextTree::read("<body><p style='color'>Paid<br></body>", None)?;
    /// let warnings = tree.warnings();
    /// assert!(warnings.contains(&RichTextWarning::NotXml));
    /// assert!(warnings.iter().any(|warning| {
    ///     matches!(warning, RichTextWarning::DeclarationUnreadable { .. })
    /// }));
    /// assert!(tree.children(tree.root()).next().is_some(), "it is read all the same");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn warnings(&self) -> &[RichTextWarning] {
        &self.warnings
    }
}

/// A rich text as it is handed to the readers of an EPUB's chapter: inside one more element,
/// whose style is the default style, and each style in the words that the cascade knows.
struct Readied {
    dom: Dom,
    /// Where the text's own document element is in the tree.
    root: usize,
    /// How wide a face each element asks for.
    stretches: Vec<FontStretch>,
    warnings: Vec<RichTextWarning>,
    /// The property of each declaration of a style that the cascade counts as one that it
    /// does not honour.
    counted: Vec<String>,
}

impl Readied {
    fn of(rich: &str, default_style: &str, limits: &Limits) -> Result<Readied, RichTextError> {
        let markup = markup_of(rich);
        if markup.is_empty() {
            return Err(RichTextError::Empty);
        }
        let read = xhtml::read_markup_or_html(markup.as_bytes(), &limits.xml).taken_as_xhtml();
        let document = read.root.and_then(|root| read.nodes.get(root));
        let document = document.ok_or(RichTextError::Empty)?;
        // The default style is the style of one more element round all of them, which is
        // how it is under every other: what the text has no `<body>` for is in one too.
        let around: &[&str] = match document.name.as_str() {
            "html" | "body" => &["html"],
            _ => &["html", "body"],
        };
        let mut warnings = Vec::new();
        for defect in &read.defects {
            let warning = match defect {
                MarkupDefect::NotXml => RichTextWarning::NotXml,
                MarkupDefect::Truncated | MarkupDefect::TooDeep => RichTextWarning::Truncated,
                _ => continue,
            };
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
        let root = read.root.unwrap_or_default() + around.len();
        let mut dom = read.inside(around);
        if let Some(outermost) = dom.nodes.first_mut() {
            outermost.style = Some(default_style.to_owned());
        }
        let mut stretches: Vec<FontStretch> = Vec::with_capacity(dom.nodes.len());
        let mut counted = Vec::new();
        for node in &mut dom.nodes {
            let around = node
                .parent
                .and_then(|parent| stretches.get(parent).copied());
            let around = around.unwrap_or_default();
            let Some(style) = &mut node.style else {
                stretches.push(around);
                continue;
            };
            let declared = Declared::of(style);
            stretches.push(match declared.stretch {
                Some(Stretched::To(stretch)) => stretch,
                Some(Stretched::Inherited) | None => around,
            });
            *style = declared.ahead + style;
            for property in declared.unsupported {
                note_unsupported(&mut warnings, property, 1);
            }
            for property in declared.unreadable {
                note_unreadable(&mut warnings, property);
            }
            counted.extend(declared.counted);
        }
        Ok(Readied {
            dom,
            root,
            stretches,
            warnings,
            counted,
        })
    }
}

/// The markup of a rich text, whose characters are known already: without a byte order mark
/// or white space before it, and without the XML declaration, which says what the characters
/// of a file are written in.
fn markup_of(rich: &str) -> &str {
    let blank = |c: char| c == '\u{FEFF}' || c.is_ascii_whitespace();
    let markup = rich.trim_matches(blank);
    let declaration = markup
        .strip_prefix("<?xml")
        .filter(|rest| rest.starts_with(|c: char| c.is_ascii_whitespace()));
    match declaration.and_then(|rest| rest.split_once("?>")) {
        Some((_, rest)) => rest.trim_start_matches(blank),
        None => markup,
    }
}

fn note_unsupported(warnings: &mut Vec<RichTextWarning>, name: String, more: usize) {
    for warning in warnings.iter_mut() {
        if let RichTextWarning::PropertyUnsupported {
            property,
            declarations,
        } = warning
        {
            if *property == name {
                *declarations += more;
                return;
            }
        }
    }
    warnings.push(RichTextWarning::PropertyUnsupported {
        property: name,
        declarations: more,
    });
}

fn note_unreadable(warnings: &mut Vec<RichTextWarning>, name: String) {
    for warning in warnings.iter_mut() {
        if let RichTextWarning::DeclarationUnreadable {
            property,
            declarations,
        } = warning
        {
            if *property == name {
                *declarations += 1;
                return;
            }
        }
    }
    warnings.push(RichTextWarning::DeclarationUnreadable {
        property: name,
        declarations: 1,
    });
}

/// Warns of what the cascade counted beyond `counted`, which is of the styles: what the rules
/// of a `<style>` in the text say.
fn warn_of_sheets(reading: &Reading, counted: &[String], warnings: &mut Vec<RichTextWarning>) {
    let census = &reading.census;
    let known = census.unsupported.iter();
    let known = known.map(|(property, count)| (*property, *count));
    let unknown = census.unknown.iter();
    let unknown = unknown.map(|(property, count)| (property.as_str(), *count));
    for (property, count) in known.chain(unknown) {
        let of_styles = counted.iter().filter(|name| *name == property).count();
        if count > of_styles {
            note_unsupported(warnings, property.to_owned(), count - of_styles);
        }
    }
}

/// How each element of a text looks.
fn styles_of(reading: &Reading, stretches: &[FontStretch]) -> Vec<RichTextStyle> {
    let mut out: Vec<RichTextStyle> = Vec::with_capacity(reading.dom.nodes.len());
    for (at, node) in reading.dom.nodes.iter().enumerate() {
        let initial;
        let style = match reading.styles.styles.get(at) {
            Some(style) => style,
            None => {
                initial = ComputedStyle::initial();
                &initial
            }
        };
        let around = node.parent.and_then(|parent| {
            let computed = reading.styles.styles.get(parent)?;
            Some((computed, out.get(parent)?))
        });
        out.push(RichTextStyle::of(
            style,
            stretches.get(at).copied().unwrap_or_default(),
            around,
        ));
    }
    out
}

impl RichTextStyle {
    /// The style of an element that is computed as `style`, inside one of the style `around`.
    fn of(
        style: &ComputedStyle,
        stretch: FontStretch,
        around: Option<(&ComputedStyle, &RichTextStyle)>,
    ) -> RichTextStyle {
        let in_line = |display: Display| matches!(display, Display::Inline | Display::InlineBlock);
        // CSS 2.2 10.8.1: an inline box is so far from the line of the one that it is in.
        let rise = match around {
            Some((outer, around)) if in_line(style.display) => {
                let around_it = if in_line(outer.display) {
                    around.rise
                } else {
                    0.0
                };
                around_it + rise_of(style, outer)
            }
            _ => 0.0,
        };
        // 16.3.1: the lines of an element go on through what is in it, but for what is out
        // of the flow and what is set as one box.
        let goes_on = style.float == Float::None
            && !matches!(style.position, Position::Absolute | Position::Fixed)
            && !matches!(style.display, Display::InlineBlock);
        let lines = around.map(|(_, around)| around).filter(|_| goes_on);
        let has = |line| style.text_decoration == line;
        RichTextStyle {
            families: style
                .font_family
                .iter()
                .map(|family| match family {
                    FontFamily::Named(name) => name.clone(),
                    generic => keyword_of(generic).to_owned(),
                })
                .collect(),
            size: style.font_size * PX_TO_PT,
            weight: style.font_weight,
            italic: style.font_style != FontStyle::Normal,
            stretch,
            colour: Color {
                r: style.color.r,
                g: style.color.g,
                b: style.color.b,
                a: style.color.a,
            },
            align: match style.text_align {
                TextAlign::Left => Align::Left,
                TextAlign::Right => Align::Right,
                TextAlign::Center => Align::Center,
                TextAlign::Justify => Align::Justify,
                TextAlign::Start if style.direction == Direction::Rtl => Align::Right,
                TextAlign::Start => Align::Left,
                TextAlign::End if style.direction == Direction::Rtl => Align::Left,
                TextAlign::End => Align::Right,
            },
            rise,
            underline: has(TextDecoration::Underline) || lines.is_some_and(|it| it.underline),
            overline: has(TextDecoration::Overline) || lines.is_some_and(|it| it.overline),
            line_through: has(TextDecoration::LineThrough)
                || lines.is_some_and(|it| it.line_through),
        }
    }
}

/// How far an inline box of `style` is above the line of the box of `outer` that it is in, in
/// points.
fn rise_of(style: &ComputedStyle, outer: &ComputedStyle) -> f64 {
    let px = match style.vertical_align {
        VerticalAlign::Super => SUPER_RISE * outer.font_size,
        VerticalAlign::Sub => -SUB_DROP * outer.font_size,
        VerticalAlign::Length(LengthPercentage::Px(px)) => px,
        VerticalAlign::Length(LengthPercentage::Percent(percent)) => {
            let line = match style.line_height {
                LineHeight::Px(px) => px,
                LineHeight::Number(factor) => factor * style.font_size,
                LineHeight::Normal => 0.0,
            };
            line * percent / 100.0
        }
        VerticalAlign::Baseline
        | VerticalAlign::Top
        | VerticalAlign::Middle
        | VerticalAlign::Bottom
        | VerticalAlign::TextTop
        | VerticalAlign::TextBottom => 0.0,
    };
    px * PX_TO_PT
}

/// The elements whose end ends a line of rich text: XHTML's blocks and its
/// line break.
const BLOCKS: [&str; 13] = [
    "p", "div", "li", "br", "h1", "h2", "h3", "h4", "h5", "h6", "tr", "dt", "dd",
];

/// The text of a rich text: the character data of its XHTML (Table 170), each end of a
/// block element or a line break a line's end; text that does not parse as
/// XML, as it stands.
pub(crate) fn plain_text(markup: &str, limits: &XmlLimits) -> String {
    let Ok(source) = tinker_pdf_xml::Source::new(markup.as_bytes()) else {
        return markup.to_string();
    };
    let mut out = String::new();
    for event in source.reader(limits) {
        match event {
            Ok(tinker_pdf_xml::Event::Text(text) | tinker_pdf_xml::Event::Cdata(text)) => {
                out.push_str(&text);
            }
            Ok(tinker_pdf_xml::Event::End(name)) if BLOCKS.contains(&name.local()) => {
                out.push('\n');
            }
            Ok(_) => {}
            Err(_) => return markup.to_string(),
        }
    }
    out
}

/// The words that a rich text says: its characters, with a line feed where a paragraph or a line
/// ends, and nothing of what is in a `<style>`. One that is not well-formed is read as HTML, as
/// [`RichTextTree`] reads it.
pub(crate) fn words(markup: &str, limits: &XmlLimits) -> String {
    const NO_WORDS: [&str; 4] = ["head", "script", "style", "title"];
    let markup = markup_of(markup).as_bytes();
    let read = xhtml::read_markup_or_html(markup, limits).taken_as_xhtml();
    let mut out = String::new();
    // Each element that is open, and which of what is in it is next.
    let mut open: Vec<(usize, usize)> = read.root.map(|root| (root, 0)).into_iter().collect();
    while let Some((element, next)) = open.pop() {
        let Some(node) = read.nodes.get(element) else {
            continue;
        };
        match node.children.get(next) {
            None if BLOCKS.contains(&node.name.as_str()) => out.push('\n'),
            None => {}
            Some(child) => {
                open.push((element, next + 1));
                match child {
                    Child::Text(text) => out.push_str(text),
                    Child::Element(inner) => {
                        let name = read.nodes.get(*inner).map_or("", |node| node.name.as_str());
                        if !NO_WORDS.contains(&name) {
                            open.push((*inner, 0));
                        }
                    }
                }
            }
        }
    }
    out
}

/// The word that CSS has for a kind of family.
fn keyword_of(family: &FontFamily) -> &'static str {
    match family {
        FontFamily::SansSerif => "sans-serif",
        FontFamily::Monospace => "monospace",
        FontFamily::Cursive => "cursive",
        FontFamily::Fantasy => "fantasy",
        FontFamily::Math => "math",
        FontFamily::Serif | FontFamily::Named(_) => "serif",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text of `markup`, read under the engine's own limits.
    fn plain_text(markup: &str) -> String {
        super::plain_text(markup, &XmlLimits::DEFAULT)
    }

    /// The words of `markup`, read under the engine's own limits.
    fn words(markup: &str) -> String {
        super::words(markup, &XmlLimits::DEFAULT)
    }

    /// A rich text's text is its character data, a block or a line break a line's
    /// end, references resolved; text that is not XML is read as it stands.
    #[test]
    fn a_rich_text_has_its_character_data_a_block_a_line() {
        assert_eq!(
            plain_text("<body><p>One <b>two</b></p><p>three</p></body>"),
            "One two\nthree\n"
        );
        assert_eq!(plain_text("<body>a<br/>b</body>"), "a\nb");
        assert_eq!(plain_text("<p>fish &amp; chips</p>"), "fish & chips\n");
        assert_eq!(plain_text("not <xml"), "not <xml");
        assert_eq!(plain_text("<p>unclosed"), "<p>unclosed");
    }

    /// The words of a rich text are what is read of it by a person: in their order, whatever
    /// elements they are in, one that is a style or the title of a page has none, and one that
    /// is not well-formed has them all the same.
    #[test]
    fn a_rich_text_says_the_words_that_are_shown_of_it() {
        for (markup, said) in [
            ("", ""),
            ("plain", "plain"),
            (
                "<body><p>One <b>tw</b>o</p><p>three</p></body>",
                "One two\nthree\n",
            ),
            ("<?xml version=\"1.0\"?><body>a<br/>b</body>", "a\nb"),
            ("<p>fish &amp; chips</p>", "fish & chips\n"),
            (
                "<html><head><title>No</title><style>p { color: red }</style></head>\
                 <body><style>b {}</style><p>shown</p></body></html>",
                "shown\n",
            ),
            ("<p>unclosed & <b>loose", "unclosed & loose\n"),
        ] {
            assert_eq!(words(markup), said, "{markup:?}");
        }
        // Elements in elements, as deep as they are read, are gone through and not into.
        let deep = "<i>".repeat(10_000) + "x" + &"</i>".repeat(10_000);
        assert!(words(&deep).len() <= deep.len());
    }
}
