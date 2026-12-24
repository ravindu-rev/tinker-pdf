//! What a document says as values: paragraphs, divisions, pictures and breaks that a
//! program makes, laid out into pages, or into a box on a page that is there.
//!
//! Feature documentation: `docs/features/creation.md`, *A layout made in code*; the
//! design is `docs/design/layout-api.md`.
//!
//! An element is a value. It is made, given what is in it and how it looks by methods
//! that return it, and put in another:
//!
//! ```
//! use tinker_pdf::layout_api::{Layout, Paragraph, Span, Style};
//! use tinker_pdf::PageBox;
//!
//! # fn main() -> Result<(), tinker_pdf::layout_api::LayoutError> {
//! let date = Span::new("9 March").style(Style::new().bold());
//! let letter = Layout::new()
//!     .title("A reminder")
//!     .language("en")
//!     .add(Paragraph::heading(1, "A reminder"))
//!     .add(Paragraph::new("It is to be paid by ").add(date).add("."));
//! let (builder, report) = letter.pages(PageBox::new(420.0, 595.0))?;
//! assert_eq!(report.pages(), 1);
//! let pdf = builder.finish();
//! # let document = tinker_pdf::Document::open(pdf).expect("it opens");
//! # let page = document.page(0).expect("it has a page");
//! # assert_eq!(page.text().plain_text().trim(), "A reminder\nIt is to be paid by 9 March.");
//! # Ok(())
//! # }
//! ```
//!
//! Each is an element of HTML to the engine: [`Paragraph::new`] is a `<p>`,
//! [`Division`] a `<div>`. It is written into the tree that markup is read into, and
//! nothing after that asks which of the two it came from. So what CSS says of the
//! element it says of this one, [`Layout::stylesheet`] has rules for it by that name,
//! and a layout is the same pages as the markup that says the same.

use core::fmt;
use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::sync::Arc;

use tinker_pdf_cos::DocumentBuilder;

use crate::epub::read::{NoResources, Resources, Unavailable};
use crate::epub::xhtml::{Dom, MarkupDefect, XHTML_NAMESPACE};
use crate::epub::Limits;
use crate::html::{pages_of, HtmlError, HtmlReport, PageBox};
use crate::html_box::{HtmlBox, HtmlBoxError, LaidHtml};

mod list;
mod style;
mod table;

pub use list::{Item, List, Marker};
pub use style::{Align, Edges, Hyphens, Length, Line, Rule, Side, Style, VerticalAlign};
pub use table::{Cell, Column, Row, RowGroup, Table};

/// What a layout's own pictures and faces are named by in its tree, before the number
/// of each: a scheme that nothing else has.
const OWN: &str = "layout:";

/// Why a layout was not laid out.
#[derive(Debug)]
#[non_exhaustive]
pub enum LayoutError {
    /// A [`Style`] declares what CSS has no such thing as: a property it does not have,
    /// or a value that the property does not take.
    Style {
        /// The property, as it was given.
        property: String,
        /// The value, as it was given.
        value: String,
    },
    /// The cascade or the layout refused it at one of its caps.
    Html(HtmlError),
    /// The box it was to be laid out in is none that anything can be.
    Box(HtmlBoxError),
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LayoutError::Style { property, value } => {
                write!(f, "CSS has no declaration `{property}: {value}`")
            }
            LayoutError::Html(error) => error.fmt(f),
            LayoutError::Box(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for LayoutError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LayoutError::Style { .. } => None,
            LayoutError::Html(error) => Some(error),
            LayoutError::Box(error) => Some(error),
        }
    }
}

impl From<HtmlError> for LayoutError {
    fn from(error: HtmlError) -> LayoutError {
        LayoutError::Html(error)
    }
}

impl From<HtmlBoxError> for LayoutError {
    fn from(error: HtmlBoxError) -> LayoutError {
        match error {
            HtmlBoxError::Html(error) => LayoutError::Html(error),
            error => LayoutError::Box(error),
        }
    }
}

// ---- what an element is written as ------------------------------------------------

/// One step of writing an element: a list of them, and not a tree, so that one that is
/// in ten thousand others is copied and dropped as any other list is.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    /// An element begins.
    Open(Box<Head>),
    /// Text in the one that is open.
    Text(String),
    /// The one that is open ends.
    Close,
}

/// An element of HTML without what is in it.
#[derive(Clone, Debug, PartialEq)]
struct Head {
    name: &'static str,
    attributes: Vec<(&'static str, String)>,
    style: Style,
    /// The file that its `src` names.
    picture: Option<File>,
}

impl Head {
    /// Gives it an attribute, in the place of the one of that name.
    fn set(&mut self, name: &'static str, value: String) {
        let mut attributes = self.attributes.iter_mut();
        match attributes.find(|(stated, _)| *stated == name) {
            Some((_, stated)) => *stated = value,
            None => self.attributes.push((name, value)),
        }
    }
}

/// The bytes of a picture or of a face.
#[derive(Clone, PartialEq, Eq, Hash)]
struct File(Arc<[u8]>);

impl File {
    fn new(bytes: impl Into<Vec<u8>>) -> File {
        File(bytes.into().into())
    }
}

impl fmt::Debug for File {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} bytes", self.0.len())
    }
}

/// An element of HTML and what is in it.
#[derive(Clone, Debug, PartialEq)]
struct Element {
    head: Head,
    inside: Vec<Step>,
}

impl Element {
    fn new(name: &'static str) -> Element {
        Element {
            head: Head {
                name,
                attributes: Vec::new(),
                style: Style::new(),
                picture: None,
            },
            inside: Vec::new(),
        }
    }

    /// What an attribute says, for more to be said in it.
    fn attribute(&mut self, name: &'static str) -> &mut String {
        let mut stated = self.head.attributes.iter();
        let at = stated.position(|(stated, _)| *stated == name);
        let at = at.unwrap_or_else(|| {
            self.head.attributes.push((name, String::new()));
            self.head.attributes.len() - 1
        });
        &mut self.head.attributes[at].1
    }

    /// The steps that write it.
    fn steps(self) -> Vec<Step> {
        let mut steps = Vec::with_capacity(self.inside.len() + 2);
        steps.push(Step::Open(Box::new(self.head)));
        steps.extend(self.inside);
        steps.push(Step::Close);
        steps
    }
}

/// Makes what every element can be told: how it looks, and what it is known by.
macro_rules! elements {
    ($($name:ident)*) => {$(
        impl $name {
            /// How it looks: what `style` declares, over what it has.
            #[must_use]
            pub fn style(mut self, style: Style) -> $name {
                self.element.head.style.join(style);
                self
            }

            /// The name that this one has and no other: a [`Span::link`](crate::layout_api::Span::link) to `#` and the
            /// name goes to it, a style sheet has rules for it as `#` and the name, and
            /// [`LaidHtml::elements`](crate::LaidHtml::elements) tells where it is.
            #[must_use]
            pub fn id(mut self, id: &str) -> $name {
                self.element.head.set("id", id.to_owned());
                self
            }

            /// A class that it is of, with those it is of already: a style sheet has
            /// rules for all of a class as `.` and its name.
            #[must_use]
            pub fn class(mut self, class: &str) -> $name {
                let classes = self.element.attribute("class");
                if !classes.is_empty() {
                    classes.push(' ');
                }
                classes.push_str(class);
                self
            }

            /// The language that it is in, where that is not the one of what it is in: a
            /// BCP 47 tag such as `de-CH`.
            #[must_use]
            pub fn language(mut self, tag: &str) -> $name {
                self.element.head.set("lang", tag.to_owned());
                self
            }
        }
    )*};
}

/// Makes what an element that holds others is given them by.
macro_rules! holders {
    ($($name:ident of $what:ident;)*) => {$(
        impl $name {
            /// The same with `more` after what is in it.
            #[must_use]
            #[allow(clippy::should_implement_trait, reason = "what a box holds is no sum")]
            pub fn add(mut self, more: impl Into<$what>) -> $name {
                self.element.inside.extend(more.into().0);
                self
            }

            /// The same with each of `more` after what is in it.
            #[must_use]
            pub fn add_all<T: Into<$what>>(self, more: impl IntoIterator<Item = T>) -> $name {
                more.into_iter().fold(self, $name::add)
            }
        }
    )*};
}

use {elements, holders};

elements! { Paragraph Span Division Image }

holders! {
    Paragraph of Inline;
    Span of Inline;
    Division of Block;
}

// ---- what is in a line ------------------------------------------------------------

/// What a paragraph holds: text, [`Span`]s, [`Image`]s and line breaks, one after
/// another in its lines.
///
/// Text is itself: a `<` begins nothing, and there are no entities. White space in it
/// is one space however much of it there is, a line break as well, unless its style
/// says that it stands ([`Style::keep_white_space`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Inline(Vec<Step>);

impl Inline {
    /// The end of a line, where the text goes on in the next.
    #[must_use]
    pub fn line_break() -> Inline {
        Inline(Element::new("br").steps())
    }
}

/// Part of a text that has a style, a language or a name of its own, or goes somewhere.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    element: Element,
}

impl Span {
    /// A part of a text.
    #[must_use]
    pub fn new(content: impl Into<Inline>) -> Span {
        let element = Element::new("span");
        Span { element }.add(content)
    }

    /// The same as a link to `target`: a URI, or `#` and the name of an element of the
    /// layout, as its `id` method gives it one.
    #[must_use]
    pub fn link(mut self, target: &str) -> Span {
        self.element.head.name = "a";
        self.element.head.set("href", target.to_owned());
        self
    }
}

/// A picture: in the line it is put in, or a block of its own where it is put among
/// blocks.
///
/// It is as large as its file has it, a sample for each CSS pixel, of which there are 96
/// to an inch, and the way up that its file says it is shown. Where its [`Style`] says a
/// width or a height the other follows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    element: Element,
}

impl Image {
    /// The picture that a JPEG, PNG, GIF or WebP file is. One that is shown many times
    /// is in the document once, however many of these it is.
    ///
    /// What the file is of is said by [`Image::alt`], or that it is of nothing by
    /// [`Image::decorative`].
    #[must_use]
    pub fn new(file: impl Into<Vec<u8>>) -> Image {
        let mut element = Element::new("img");
        element.head.picture = Some(File::new(file));
        Image { element }
    }

    /// What it shows, in words, for who cannot see it.
    #[must_use]
    pub fn alt(mut self, text: &str) -> Image {
        self.element.head.set("alt", text.to_owned());
        self
    }

    /// The same as an ornament, which is not part of what the document says.
    #[must_use]
    pub fn decorative(self) -> Image {
        self.alt("")
    }
}

impl From<&str> for Inline {
    fn from(text: &str) -> Inline {
        text.to_owned().into()
    }
}

impl From<&String> for Inline {
    fn from(text: &String) -> Inline {
        text.clone().into()
    }
}

impl From<String> for Inline {
    fn from(text: String) -> Inline {
        Inline(vec![Step::Text(text)])
    }
}

impl From<Span> for Inline {
    fn from(span: Span) -> Inline {
        Inline(span.element.steps())
    }
}

impl From<Image> for Inline {
    fn from(image: Image) -> Inline {
        Inline(image.element.steps())
    }
}

// ---- blocks -----------------------------------------------------------------------

/// What a layout holds, and a [`Division`]: elements that are one below another. Text
/// and what goes in it are that as well, set in lines where they are beside each other.
#[derive(Clone, Debug, PartialEq)]
pub struct Block(Vec<Step>);

/// A paragraph, or a heading.
#[derive(Clone, Debug, PartialEq)]
pub struct Paragraph {
    element: Element,
}

impl Paragraph {
    /// A paragraph, with as much room above and below it as a line of it is high.
    #[must_use]
    pub fn new(content: impl Into<Inline>) -> Paragraph {
        let element = Element::new("p");
        Paragraph { element }.add(content)
    }

    /// A heading, from the first level, which is the highest, to the sixth: one that is
    /// lower is of the sixth.
    ///
    /// It is larger than the text and bold, as HTML has it, and stays on the page of
    /// what is below it where its [`Style`] says so.
    #[must_use]
    pub fn heading(level: u8, content: impl Into<Inline>) -> Paragraph {
        let element = Element::new(match level {
            0 | 1 => "h1",
            2 => "h2",
            3 => "h3",
            4 => "h4",
            5 => "h5",
            _ => "h6",
        });
        Paragraph { element }.add(content)
    }
}

/// Blocks that are one: with a ground, a border or a style that all of them have.
#[derive(Clone, Debug, PartialEq)]
pub struct Division {
    element: Element,
}

impl Division {
    /// One with nothing in it.
    #[must_use]
    pub fn new() -> Division {
        Division {
            element: Element::new("div"),
        }
    }
}

impl Default for Division {
    fn default() -> Division {
        Division::new()
    }
}

/// Where what is before it ends, whatever room is left there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Break {
    /// The page: what is after it begins on the next. In a box there are no pages, and
    /// it is nothing.
    Page,
}

impl From<&str> for Block {
    fn from(text: &str) -> Block {
        Inline::from(text).into()
    }
}

impl From<&String> for Block {
    fn from(text: &String) -> Block {
        Inline::from(text).into()
    }
}

impl From<String> for Block {
    fn from(text: String) -> Block {
        Inline::from(text).into()
    }
}

impl From<Inline> for Block {
    fn from(inline: Inline) -> Block {
        Block(inline.0)
    }
}

impl From<Span> for Block {
    fn from(span: Span) -> Block {
        Inline::from(span).into()
    }
}

impl From<Paragraph> for Block {
    fn from(paragraph: Paragraph) -> Block {
        Block(paragraph.element.steps())
    }
}

impl From<Division> for Block {
    fn from(division: Division) -> Block {
        Block(division.element.steps())
    }
}

impl From<Image> for Block {
    fn from(image: Image) -> Block {
        let mut element = image.element;
        // Its own style may say otherwise, that it floats or is in a line after all.
        let block = Style::new().with("display", "block");
        element.head.style.over(block);
        Block(element.steps())
    }
}

impl From<Break> for Block {
    fn from(kind: Break) -> Block {
        let mut element = Element::new("div");
        element.head.style = match kind {
            Break::Page => Style::new().with("page-break-before", "always"),
        };
        Block(element.steps())
    }
}

// ---- a layout ---------------------------------------------------------------------

/// A face that text may be set in.
///
/// It is chosen as CSS chooses one (`css-fonts-4` §5.2): by the family that
/// [`Style::font_family`] names, and of those of one family by how bold and whether
/// italic the text is.
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    family: String,
    program: File,
    weights: RangeInclusive<u16>,
    italic: bool,
}

impl Font {
    /// The regular face of the family that text names `family`: a TrueType or OpenType
    /// font, by itself or in a WOFF or WOFF2 file.
    #[must_use]
    pub fn new(family: &str, program: impl Into<Vec<u8>>) -> Font {
        Font {
            family: family.to_owned(),
            program: File::new(program),
            weights: 400..=400,
            italic: false,
        }
    }

    /// The same as the family's bold face.
    #[must_use]
    pub fn bold(self) -> Font {
        self.weights(700..=700)
    }

    /// The same as the family's face for text of these weights ([`Style::weight`]): a
    /// range of them for a variable font.
    #[must_use]
    pub fn weights(mut self, weights: RangeInclusive<u16>) -> Font {
        self.weights = weights;
        self
    }

    /// The same as an italic face of the family.
    #[must_use]
    pub fn italic(mut self) -> Font {
        self.italic = true;
        self
    }

    /// The rule that says it, with its program at `url`.
    fn rule(&self, url: &str) -> String {
        let (least, most) = (self.weights.start(), self.weights.end());
        let style = if self.italic { "italic" } else { "normal" };
        let mut family = String::new();
        for character in self.family.chars() {
            // CSS writes a character that a string has no place for by its number and a
            // space.
            if character.is_control() || matches!(character, '"' | '\\') {
                family.push_str(&format!("\\{:x} ", u32::from(character)));
            } else {
                family.push(character);
            }
        }
        format!(
            "@font-face {{ font-family: \"{family}\"; font-weight: {least} {most}; \
             font-style: {style}; src: url(\"{url}\") }}"
        )
    }
}

/// What a document says and how it looks: blocks one below another, to be laid out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    title: String,
    language: Option<String>,
    style: Style,
    stylesheet: String,
    fonts: Vec<Font>,
    inside: Vec<Step>,
}

impl Layout {
    /// One with nothing in it.
    #[must_use]
    pub fn new() -> Layout {
        Layout::default()
    }

    /// What the document is called, which is its `/Title`.
    #[must_use]
    pub fn title(mut self, title: &str) -> Layout {
        title.clone_into(&mut self.title);
        self
    }

    /// The language that it is in: a BCP 47 tag such as `en` or `de-CH`. Who has it read
    /// aloud needs it, and so do the rules by which its words are broken.
    #[must_use]
    pub fn language(mut self, tag: &str) -> Layout {
        self.language = Some(tag.to_owned());
        self
    }

    /// How all of it looks where nothing in it says otherwise: what `style` declares,
    /// over what it has.
    #[must_use]
    pub fn style(mut self, style: Style) -> Layout {
        self.style.join(style);
        self
    }

    /// The style sheet that the layout is under, an author's as an HTML document has
    /// one: rules by an element's name, its class and its `id`. What the [`Style`] of an
    /// element declares holds over them.
    #[must_use]
    pub fn stylesheet(mut self, css: &str) -> Layout {
        css.clone_into(&mut self.stylesheet);
        self
    }

    /// Adds a face that text may be set in.
    #[must_use]
    pub fn font(mut self, font: Font) -> Layout {
        self.fonts.push(font);
        self
    }

    /// The same with `more` after what is in it.
    #[must_use]
    #[allow(clippy::should_implement_trait, reason = "what a box holds is no sum")]
    pub fn add(mut self, more: impl Into<Block>) -> Layout {
        self.inside.extend(more.into().0);
        self
    }

    /// The same with each of `more` after what is in it.
    #[must_use]
    pub fn add_all<T: Into<Block>>(self, more: impl IntoIterator<Item = T>) -> Layout {
        more.into_iter().fold(self, Layout::add)
    }

    /// Lays it out into the pages of a new document, which begin at the margin of
    /// `page`.
    ///
    /// The builder has every page, and the document is made by
    /// [`DocumentBuilder::finish`]; more may be added first. The report says what was
    /// passed over: a picture that could not be read, a property that this engine does
    /// not have, a character that no face has. A URL that a style names is missing but
    /// for a `data:` one, and [`Layout::pages_with`] is where a caller says what one
    /// means.
    ///
    /// # Errors
    ///
    /// [`LayoutError::Style`] and [`LayoutError::Html`].
    pub fn pages(&self, page: PageBox) -> Result<(DocumentBuilder, HtmlReport), LayoutError> {
        self.pages_with(page, &mut NoResources)
    }

    /// [`Layout::pages`], with `resources` answering for every URL of the styles that is
    /// not a `data:` one, as [`FromHtml::from_html_with`](crate::FromHtml::from_html_with)
    /// says.
    ///
    /// # Errors
    ///
    /// Those of [`Layout::pages`].
    pub fn pages_with<R: Resources>(
        &self,
        page: PageBox,
        resources: &mut R,
    ) -> Result<(DocumentBuilder, HtmlReport), LayoutError> {
        let (tree, files) = self.written()?;
        let mut resources = Beside { files, resources };
        Ok(pages_of(tree, &self.stylesheet, page, &mut resources)?)
    }

    /// Lays it out in a box on a page that is there, as [`HtmlBox::lay_out`] does with
    /// markup: made smaller to fit, where the box allows that, and put on the pages by
    /// [`LaidHtml::place`].
    ///
    /// # Errors
    ///
    /// All of [`LayoutError`]'s.
    pub fn in_box(&self, place: &HtmlBox) -> Result<LaidHtml, LayoutError> {
        self.in_box_with(place, &mut NoResources)
    }

    /// [`Layout::in_box`], with `resources` answering as in [`Layout::pages_with`].
    ///
    /// # Errors
    ///
    /// Those of [`Layout::in_box`].
    pub fn in_box_with<R: Resources>(
        &self,
        place: &HtmlBox,
        resources: &mut R,
    ) -> Result<LaidHtml, LayoutError> {
        let (tree, files) = self.written()?;
        let mut resources = Beside { files, resources };
        Ok(place.laid(tree, &self.stylesheet, &mut resources)?)
    }

    /// The tree that the markup which says the same would be read into, and the files
    /// that it names.
    fn written(&self) -> Result<(Dom, Files), LayoutError> {
        let mut writer = Writer::new();
        let mut document = Element::new("html");
        if let Some(language) = &self.language {
            document.head.set("lang", language.clone());
        }
        writer.open(&document.head)?;

        writer.open(&Element::new("head").head)?;
        writer.open(&Element::new("title").head)?;
        writer.text(&self.title);
        writer.close();
        if !self.fonts.is_empty() {
            writer.open(&Element::new("style").head)?;
            for font in &self.fonts {
                let url = writer.files.name(&font.program);
                writer.text(&font.rule(&url));
            }
            writer.close();
        }
        writer.close();

        // HTML has a margin of eight pixels round a body that says nothing of it. This is
        // how one says that it has none, which a rule of a style sheet holds over.
        let mut body = Element::new("body");
        body.head.set("marginwidth", "0".to_owned());
        body.head.set("marginheight", "0".to_owned());
        body.head.style = self.style.clone();
        writer.open(&body.head)?;
        for step in &self.inside {
            match step {
                Step::Open(head) => writer.open(head)?,
                Step::Text(text) => writer.text(text),
                Step::Close => writer.close(),
            }
        }
        writer.close();
        writer.close();
        Ok(writer.whole())
    }
}

/// A layout's tree while it is written, to the depth that markup is read to.
struct Writer {
    tree: Dom,
    files: Files,
    /// The elements that are open, the innermost last.
    open: Vec<usize>,
    deepest: usize,
    /// How many are open that are too deep to be an element: what is in them is in the
    /// deepest there is, as [`crate::epub::xhtml::from_html`] has it.
    past: usize,
    too_deep: bool,
}

impl Writer {
    fn new() -> Writer {
        Writer {
            tree: Dom::default(),
            files: Files::default(),
            open: Vec::new(),
            deepest: Limits::DEFAULT.xml.max_depth,
            past: 0,
            too_deep: false,
        }
    }

    fn open(&mut self, head: &Head) -> Result<(), LayoutError> {
        let style = head.style.attribute()?;
        if self.open.len() >= self.deepest {
            self.past += 1;
            self.too_deep = true;
            return Ok(());
        }
        let stated = head.attributes.iter();
        let mut attributes: Vec<(String, String)> = stated
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect();
        if let Some(picture) = &head.picture {
            attributes.push(("src".to_owned(), self.files.name(picture)));
        }
        if let Some(style) = style {
            attributes.push(("style".to_owned(), style));
        }
        let parent = self.open.last().copied();
        let (name, namespace) = (head.name.to_owned(), Some(XHTML_NAMESPACE.to_owned()));
        self.open
            .push(self.tree.element(parent, name, namespace, attributes));
        Ok(())
    }

    fn text(&mut self, text: &str) {
        self.tree.text(self.open.last().copied(), text);
    }

    fn close(&mut self) {
        if self.past > 0 {
            self.past -= 1;
        } else {
            self.open.pop();
        }
    }

    fn whole(self) -> (Dom, Files) {
        let mut tree = self.tree.whole();
        if self.too_deep {
            tree.defects.push(MarkupDefect::TooDeep);
        }
        (tree, self.files)
    }
}

/// The files that a layout holds, each of them once: a tree names one by its place here.
#[derive(Default)]
struct Files {
    held: Vec<File>,
    by_bytes: HashMap<File, usize>,
    /// Where each was met, by the address of its bytes: one that many elements share is
    /// read through once.
    by_address: HashMap<usize, usize>,
}

impl Files {
    fn name(&mut self, file: &File) -> String {
        let address = Arc::as_ptr(&file.0).cast::<u8>() as usize;
        let at = match self.by_address.get(&address) {
            Some(at) => *at,
            None => {
                let next = self.held.len();
                let at = *self.by_bytes.entry(file.clone()).or_insert(next);
                if at == next {
                    self.held.push(file.clone());
                }
                self.by_address.insert(address, at);
                at
            }
        };
        format!("{OWN}{at}")
    }

    fn named(&self, reference: &str) -> Option<&File> {
        let at = reference.strip_prefix(OWN)?.parse::<usize>();
        self.held.get(at.ok()?)
    }
}

/// A layout's own files, and beside them what its caller answers for.
struct Beside<'a, R> {
    files: Files,
    resources: &'a mut R,
}

impl<R: Resources> Resources for Beside<'_, R> {
    fn fetch(
        &mut self,
        referring: &str,
        reference: &str,
        limits: &Limits,
    ) -> Result<(String, Vec<u8>), Unavailable> {
        match self.files.named(reference) {
            Some(file) => Ok((reference.to_owned(), file.0.to_vec())),
            None => self.resources.fetch(referring, reference, limits),
        }
    }

    fn rebase(&mut self, href: Option<&str>, limits: &Limits) {
        self.resources.rebase(href, limits);
    }
}
