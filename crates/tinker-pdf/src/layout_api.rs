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
//!
//! # How it looks
//!
//! A [`Style`] is declarations of CSS: a method for each that documents use, whose
//! lengths are points where they are numbers, and [`Style::declare`] for any other. A
//! card half as wide as what it is in, and in the middle of it:
//!
//! ```
//! use tinker_pdf::layout_api::{Division, Layout, Length, Style};
//! use tinker_pdf::{Color, HtmlBox};
//!
//! let card = Style::new()
//!     .width(Length::Percent(50.0))
//!     .min_height(48.0)
//!     .centered()
//!     .background(Color::rgb(240, 236, 220))
//!     .rounded(4.0);
//! let laid = Layout::new()
//!     .add(Division::new().style(card).add("Closed on Monday"))
//!     .in_box(&HtmlBox::new([0.0, 0.0, 200.0, 100.0]))?;
//! let placed = laid.placed();
//! let card = placed.iter().find(|one| one.name == "div").ok_or("it is there")?;
//! assert_eq!(card.rects, [[50.0, 52.0, 150.0, 100.0]]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A line is round a box or along one side of it. A quotation has one to its left, and
//! what an invoice comes to has one over it and two under it:
//!
//! ```
//! use tinker_pdf::layout_api::{Align, Edges, Layout, Length, Line, Paragraph, Rule, Style};
//! use tinker_pdf::{Color, HtmlBox};
//!
//! let quotation = Style::new()
//!     .margin(Edges { left: Length::Em(2.0), ..Edges::all(6.0) })
//!     .padding(Edges::sides(0.0, 8.0))
//!     .border_left(Rule::solid(2.0).color(Color::rgb(160, 32, 32)));
//! let total = Style::new()
//!     .width(60.0)
//!     .align(Align::End)
//!     .border_top(Rule::solid(1.0))
//!     .border_bottom(Rule::of(Line::Double, 3.0));
//! let laid = Layout::new()
//!     .style(Style::new().font_size(10.0).line_height(1.5))
//!     .add(Paragraph::new("I paid it in March.").style(quotation))
//!     .add(Paragraph::new("120.00").style(total))
//!     .in_box(&HtmlBox::new([0.0, 0.0, 200.0, 100.0]))?;
//! let placed = laid.placed();
//! let mut paragraphs = placed.iter().filter(|one| one.name == "p").map(|one| one.rects[0]);
//! // Two font sizes from the left, and a line of 15 points under the 6 that are above it.
//! assert_eq!(paragraphs.next(), Some([20.0, 79.0, 194.0, 94.0]));
//! // As wide as it is told to be, and as high as a line of text and those round it.
//! assert_eq!(paragraphs.next(), Some([0.0, 50.0, 60.0, 69.0]));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! The lines of a text end at one of its edges or at both, and a word that is too long
//! for its line is broken where it may be:
//!
//! ```
//! use tinker_pdf::layout_api::{Align, Hyphens, Layout, Length, Paragraph, Style};
//! use tinker_pdf::{Document, PageBox};
//!
//! let text = "A long patience is what the admin\u{ad}is\u{ad}tra\u{ad}tion of a mill asks for.";
//! let set = Style::new().indent(Length::Em(1.0)).align(Align::Justify);
//! for (hyphens, expected) in [
//!     (Hyphens::Manual, "A long patience is what the admin-"),
//!     (Hyphens::None, "A long patience is what the"),
//! ] {
//!     let text = Paragraph::new(text).style(set.clone().hyphens(hyphens));
//!     let (builder, _) = Layout::new().add(text).pages(PageBox::new(252.0, 200.0))?;
//!     let document = Document::open(builder.finish())?;
//!     let read = document.page(0).ok_or("a page")?.text().plain_text();
//!     assert_eq!(read.lines().next(), Some(expected));
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A part of a text may stand lower than the rest of it, as an index does:
//!
//! ```
//! use tinker_pdf::layout_api::{Layout, Length, Paragraph, Span, Style, VerticalAlign};
//! use tinker_pdf::HtmlBox;
//!
//! let index = Style::new().vertical_align(VerticalAlign::Sub).font_size(Length::Em(0.7));
//! let water = Paragraph::new("H").add(Span::new("2").style(index)).add(Span::new("O"));
//! let laid = Layout::new().add(water).in_box(&HtmlBox::new([0.0, 0.0, 200.0, 100.0]))?;
//! let placed = laid.placed();
//! let bottoms = placed.iter().filter(|one| one.name == "span").map(|one| one.rects[0][1]);
//! let bottoms: Vec<f64> = bottoms.collect();
//! assert!(bottoms[0] < bottoms[1]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A box may be at a side, with what comes after it beside it. The last paragraph here is
//! under the picture:
//!
//! ```
//! # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
//! # let mill = std::fs::read(file)?;
//! use tinker_pdf::layout_api::{Image, Layout, Paragraph, Side, Span, Style};
//! use tinker_pdf::HtmlBox;
//!
//! let beside = Style::new().float(Side::Left).width(72.0).margin_right(9.0);
//! let laid = Layout::new()
//!     .stylesheet("p { margin: 0 }")
//!     .add(Image::new(mill).alt("The mill").style(beside))
//!     .add(Paragraph::new(Span::new("It")).add(" stood by the river."))
//!     .add(Paragraph::new("It is gone.").style(Style::new().clear()))
//!     .in_box(&HtmlBox::new([0.0, 0.0, 200.0, 120.0]))?;
//! let placed = laid.placed();
//! let first = placed.iter().find(|one| one.name == "span").ok_or("a word")?;
//! assert_eq!(first.rects[0][0], 81.0);
//! // The picture is half as wide again as it is high: 72 points by 48.
//! let under = placed.last().ok_or("a paragraph")?;
//! assert_eq!(under.rects[0][3], 72.0);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What it is called
//!
//! An element may have a name and classes, for which the style sheet has rules. A ledger
//! whose parts the sheet knows, and where the cell of that name is:
//!
//! ```
//! use tinker_pdf::layout_api::{Cell, Column, Layout, Row, RowGroup, Table};
//! use tinker_pdf::HtmlBox;
//!
//! let march = Row::new(["March", "40.00"]).class("late").id("march");
//! let winter = RowGroup::new([Row::new(["January", "20.00"])]).row(march);
//! let ledger = Table::new()
//!     .id("ledger")
//!     .class("ruled")
//!     .columns([Column::of(60.0), Column::new().id("amounts")])
//!     .group(winter.id("winter").class("paid"))
//!     .row(Row::new([Cell::new("Due"), Cell::new("60.00").id("due").class("sum")]));
//! let laid = Layout::new()
//!     .stylesheet(".ruled { border-spacing: 0 } #amounts { width: 80pt } .late { color: red }")
//!     .add(ledger)
//!     .in_box(&HtmlBox::new([0.0, 0.0, 200.0, 120.0]))?;
//! let placed = laid.placed();
//! let due = placed.iter().find(|one| one.id.as_deref() == Some("due")).ok_or("a cell")?;
//! let [left, _, right, _] = due.rects[0];
//! assert_eq!((left, right), (60.0, 140.0));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What is in another language than what it is in says so, for who has it read aloud:
//!
//! ```
//! use tinker_pdf::layout_api::{Cell, Layout, Row, RowGroup, Table};
//! use tinker_pdf::{Document, PageBox};
//!
//! let words = Table::new()
//!     .language("en")
//!     .row(Row::new(["mill", "wheel"]))
//!     .row(Row::new(["Mühle", "Rad"]).language("de"))
//!     .row(Row::new([Cell::new("moulin").language("fr"), Cell::new("roda").language("pt")]))
//!     .group(RowGroup::new([Row::new(["molen", "wiel"])]).language("nl"));
//! let (builder, _) = Layout::new().add(words).pages(PageBox::new(300.0, 200.0))?;
//! let document = Document::open(builder.finish())?;
//! let tree = document.structure().ok_or("it is tagged")?;
//! let languages = tree.elements().into_iter().filter_map(|element| element.lang.as_deref());
//! assert_eq!(languages.collect::<Vec<_>>(), ["en", "de", "fr", "pt", "nl"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use core::fmt;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::RangeInclusive;
use std::sync::{Arc, OnceLock};

use tinker_pdf_cos::DocumentBuilder;
use tinker_pdf_crypto::sha2::sha256;

use crate::epub::read::{NoResources, Resources, Unavailable};
use crate::epub::xhtml::{Dom, MarkupDefect, XHTML_NAMESPACE};
use crate::epub::Limits;
use crate::html::{pages_of, HtmlError, HtmlReport, PageBox};
use crate::html_box::{HtmlBox, HtmlBoxError, LaidHtml};

mod list;
mod stream;
mod style;
mod table;

pub use list::{Item, List, Marker};
pub use stream::{HeldTableStream, NotStreamed, TableStream};
pub use style::{Align, Edges, Hyphens, Length, Line, Rule, Side, Style, VerticalAlign};
pub use table::{Cell, Column, Row, RowGroup, Table};

/// What a layout's own pictures and faces are named by in its tree, before what tells
/// each from the others: a scheme that nothing else has.
const OWN: &str = "layout:";

/// Why a layout was not laid out.
///
/// A property that CSS does not have is told of, and nothing is laid out
/// without it:
///
/// ```
/// use tinker_pdf::layout_api::{Layout, LayoutError, Style};
/// use tinker_pdf::PageBox;
///
/// let bill = Layout::new().style(Style::new().declare("colour", "red")).add("Overdue");
/// let error = bill.pages(PageBox::default()).err().ok_or("it is laid out")?;
/// assert_eq!(error.to_string(), "CSS has no declaration `colour: red`");
/// assert!(matches!(error, LayoutError::Style { property, .. } if property == "colour"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum LayoutError {
    /// A [`Style`] declares what CSS has no such thing as: a property it does not have,
    /// or a value that the property does not take.
    ///
    /// Remedy: correct the property or the value that is named.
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
    /// A table that is written as its rows come cannot be ([`Layout::stream_table`]).
    Table {
        /// Which of the rows that it was given is the reason, the first being 0, where
        /// one is.
        row: Option<usize>,
        /// The reason.
        why: NotStreamed,
    },
    /// What the document goes to as it is made took no more of it
    /// ([`DocumentBuilder::sink_error`]).
    ///
    /// Remedy: ask the host why its sink took no more
    /// (`DocumentBuilder::sink_error`), as a disk that is full.
    Sink(std::io::ErrorKind),
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LayoutError::Style { property, value } => {
                write!(f, "CSS has no declaration `{property}: {value}`")
            }
            LayoutError::Html(error) => error.fmt(f),
            LayoutError::Box(error) => error.fmt(f),
            LayoutError::Table { row, why } => {
                f.write_str("the table cannot be written as its rows come: ")?;
                match row {
                    Some(row) => write!(f, "{why}, in the row at {row}"),
                    None => why.fmt(f),
                }
            }
            LayoutError::Sink(kind) => {
                write!(f, "what the document goes to took no more of it: {kind}")
            }
        }
    }
}

impl std::error::Error for LayoutError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LayoutError::Style { .. } | LayoutError::Table { .. } | LayoutError::Sink(_) => None,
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
#[derive(Clone)]
struct File(Arc<Bytes>);

struct Bytes {
    all: Vec<u8>,
    /// Their SHA-256, once it is asked for.
    digest: OnceLock<[u8; 32]>,
}

impl File {
    fn new(bytes: impl Into<Vec<u8>>) -> File {
        File(Arc::new(Bytes {
            all: bytes.into(),
            digest: OnceLock::new(),
        }))
    }

    fn bytes(&self) -> &[u8] {
        &self.0.all
    }

    fn digest(&self) -> &[u8; 32] {
        self.0.digest.get_or_init(|| sha256(&self.0.all))
    }
}

impl PartialEq for File {
    fn eq(&self, other: &File) -> bool {
        self.bytes() == other.bytes()
    }
}

impl Eq for File {}

impl Hash for File {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.bytes().hash(state);
    }
}

impl fmt::Debug for File {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} bytes", self.bytes().len())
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
///
/// An address is one paragraph, with a break after each line of it but the last:
///
/// ```
/// use tinker_pdf::layout_api::{Inline, Layout, Paragraph};
/// use tinker_pdf::{Document, PageBox};
///
/// let mut address = Paragraph::new("Marsh & Co");
/// for line in ["4 Mill Lane", "Leeds"] {
///     address = address.add_all([Inline::line_break(), Inline::from(line)]);
/// }
/// let (builder, _) = Layout::new().add(address).pages(PageBox::new(300.0, 200.0))?;
/// let document = Document::open(builder.finish())?;
/// let text = document.page(0).ok_or("a page")?.text().plain_text();
/// assert_eq!(text.trim_end(), "Marsh & Co\n4 Mill Lane\nLeeds");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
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
///
/// A word of another language, and a mark that leads to the note on it:
///
/// ```
/// use tinker_pdf::layout_api::{Break, Layout, Paragraph, Span};
/// use tinker_pdf::{Action, Destination, Document, PageBox};
///
/// let word = Span::new("Feierabend").language("de");
/// let mark = Span::new("*").class("mark").link("#note");
/// let note = Span::new("* ").id("note").add_all(["The evening, ", "after work."]);
/// let (builder, _) = Layout::new()
///     .stylesheet(".mark { vertical-align: super }")
///     .add(Paragraph::new("They call it ").add(Span::new("the ").add(word)).add(mark))
///     .add(Break::Page)
///     .add(Paragraph::new(note))
///     .pages(PageBox::new(300.0, 200.0))?;
/// let document = Document::open(builder.finish())?;
/// let links = document.page(0).ok_or("a page")?.links();
/// let target = links.first().and_then(|link| link.target.as_ref());
/// let Some(Action::GoTo(Destination::Explicit { page_index, .. })) = target else {
///     return Err("it leads to a page".into());
/// };
/// // The note is on the second page.
/// assert_eq!(*page_index, Some(1));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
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
///
/// A mark in a line of text, which says nothing by itself, and a picture that does:
///
/// ```
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
/// # let (mark, mill) = (std::fs::read(file)?, std::fs::read(file)?);
/// use tinker_pdf::layout_api::{Image, Layout, Paragraph, Style};
/// use tinker_pdf::{Document, PageBox};
///
/// let mark = Image::new(mark).decorative().class("mark");
/// let mill = Image::new(mill)
///     .id("mill")
///     .alt("Die Mühle am Bach")
///     .language("de")
///     .style(Style::new().width(90.0));
/// let (builder, _) = Layout::new()
///     .stylesheet(".mark { height: 1em }")
///     .add(Paragraph::new(mark).add(" Marsh & Co"))
///     .add(mill)
///     .pages(PageBox::new(300.0, 200.0))?;
/// let document = Document::open(builder.finish())?;
/// let tree = document.structure().ok_or("it is tagged")?;
/// let elements = tree.elements();
/// let figures = elements.iter().filter(|element| element.standard_type == "Figure");
/// let said: Vec<_> = figures.map(|one| (one.alt.as_deref(), one.lang.as_deref())).collect();
/// assert_eq!(said, [(Some("Die Mühle am Bach"), Some("de"))]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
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
///
/// What a program makes of its data may be blocks of any kind, in one list:
///
/// ```
/// use tinker_pdf::layout_api::{Block, Break, Layout, Paragraph, Row, Table};
/// use tinker_pdf::PageBox;
///
/// let mut blocks: Vec<Block> = Vec::new();
/// for (what, price) in [("Paper", "4.20"), ("Ink", "18.00")] {
///     blocks.push(Paragraph::heading(1, what).into());
///     blocks.push(Table::new().row(Row::new(["Price", price])).into());
///     blocks.push(Break::Page.into());
/// }
/// blocks.push("Prices are without tax.".into());
/// let (_, report) = Layout::new().add_all(blocks).pages(PageBox::new(300.0, 200.0))?;
/// assert_eq!(report.pages(), 3);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Block(Vec<Step>);

/// A paragraph, or a heading.
///
/// A warning in three languages, each known by a name that a link at the top
/// leads to:
///
/// ```
/// use tinker_pdf::layout_api::{Align, Layout, Paragraph, Span, Style};
/// use tinker_pdf::{Document, PageBox};
///
/// let warnings = [("en", "Keep dry."), ("de", "Trocken lagern."), ("fr", "Garder au sec.")];
/// let links = warnings.map(|(tag, _)| Span::new(format!("{tag} ")).link(&format!("#{tag}")));
/// let top = Paragraph::new("").add_all(links).style(Style::new().align(Align::End));
/// let warnings =
///     warnings.map(|(tag, text)| Paragraph::new(text).id(tag).language(tag).class("warning"));
/// let (builder, _) = Layout::new()
///     .stylesheet(".warning { border: 1pt solid; padding: 4pt }")
///     .add(top)
///     .add_all(warnings)
///     .pages(PageBox::new(300.0, 200.0))?;
/// let document = Document::open(builder.finish())?;
/// assert_eq!(document.page(0).ok_or("a page")?.links().len(), 3);
/// let tree = document.structure().ok_or("it is tagged")?;
/// let languages = tree.elements().into_iter().filter_map(|element| element.lang.as_deref());
/// assert_eq!(languages.collect::<Vec<_>>(), ["en", "de", "fr"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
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
///
/// A clause of a contract in a frame, which is on one page as a whole:
///
/// ```
/// use tinker_pdf::layout_api::{Division, Layout, Paragraph, Rule, Style};
/// use tinker_pdf::HtmlBox;
///
/// let clause = Division::new()
///     .id("payment")
///     .class("clause")
///     .language("de")
///     .style(Style::new().padding(6.0).border(Rule::solid(1.0)).keep_together())
///     .add(Paragraph::heading(2, "Zahlung"))
///     .add_all(["Binnen 14 Tagen.", "Ohne Abzug."].map(Paragraph::new));
/// let laid = Layout::new()
///     .stylesheet(".clause * { margin: 0; font-size: 10pt; line-height: 1.5 }")
///     .add(clause)
///     .in_box(&HtmlBox::new([0.0, 0.0, 200.0, 100.0]))?;
/// let placed = laid.placed();
/// let clause = placed.iter().find(|one| one.id.as_deref() == Some("payment"));
/// // Three lines of 15 points, and round them the padding and the border.
/// assert_eq!(clause.ok_or("it is there")?.rects, [[0.0, 41.0, 200.0, 100.0]]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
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
///
/// A title that has the first page for itself:
///
/// ```
/// use tinker_pdf::layout_api::{Break, Layout, Paragraph};
/// use tinker_pdf::PageBox;
///
/// let book = Layout::new()
///     .add(Paragraph::heading(1, "The mill"))
///     .add(Break::Page)
///     .add("It stood by the river.");
/// let (_, report) = book.pages(PageBox::default())?;
/// assert_eq!(report.pages(), 2);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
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
///
/// A text in the four faces of a family, the last of them for its heaviest weights:
///
/// ```
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # // The one letter of the font, wider by half a point at a size of ten in each face.
/// # let face = |wide: u16| -> std::io::Result<Vec<u8>> {
/// #     let mut face = std::fs::read(file)?;
/// #     face[540..542].copy_from_slice(&wide.to_be_bytes());
/// #     Ok(face)
/// # };
/// # let (regular, italic, bold, black) = (face(800)?, face(850)?, face(900)?, face(950)?);
/// use tinker_pdf::layout_api::{Font, Layout, Paragraph, Span, Style};
/// use tinker_pdf::HtmlBox;
///
/// let faces =
///     [Style::new(), Style::new().italic(), Style::new().bold(), Style::new().weight(900)];
/// let laid = Layout::new()
///     .font(Font::new("House", regular))
///     .font(Font::new("House", italic).italic())
///     .font(Font::new("House", bold).bold())
///     .font(Font::new("House", black).weights(800..=900))
///     .style(Style::new().font_family("House").font_size(10.0))
///     .add(Paragraph::new("").add_all(faces.map(|face| Span::new("A").style(face))))
///     .in_box(&HtmlBox::new([0.0, 0.0, 200.0, 100.0]))?;
/// let placed = laid.placed();
/// let letters = placed.iter().filter(|one| one.name == "span").map(|one| one.rects[0]);
/// let widths = letters.map(|[left, _, right, _]| ((right - left) * 100.0).round());
/// // How wide the letter is in each of the faces.
/// assert_eq!(widths.collect::<Vec<_>>(), [800.0, 850.0, 900.0, 950.0]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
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
///
/// A price list in a face of its own, with a rule for what is on offer in it:
///
/// ```
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(file)?;
/// use tinker_pdf::layout_api::{Font, Layout, Paragraph, Style};
/// use tinker_pdf::{Document, PageBox};
///
/// let list = Layout::new()
///     .font(Font::new("House", face))
///     .style(Style::new().font_family("House, serif").line_height(1.5))
///     .stylesheet(".offer { font-weight: bold } .offer::after { content: ' (offer)' }")
///     .add_all(["A saw 12.00", "A ruler 3.50"].map(Paragraph::new))
///     .add(Paragraph::new("A pencil 0.80").class("offer"));
/// let (builder, _) = list.pages(PageBox::new(300.0, 200.0))?;
/// let document = Document::open(builder.finish())?;
/// let text = document.page(0).ok_or("a page")?.text().plain_text();
/// assert_eq!(text.lines().last(), Some("A pencil 0.80 (offer)"));
/// assert!(document.fonts().iter().any(|font| font.is_embedded()));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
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
    /// A sheet of paper that is a file of the host's:
    ///
    /// ```
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
    /// # let paper = std::fs::read(file)?;
    /// use std::sync::Arc;
    /// use tinker_pdf::layout_api::{Layout, Style};
    /// use tinker_pdf::{HostResources, HtmlBox, PageBox, ResourceName};
    ///
    /// let shelf =
    ///     move |name: &ResourceName| (name.as_str() == "paper.png").then(|| paper.clone());
    /// let mut shelf = HostResources::new(Arc::new(shelf));
    /// let paper = Style::new().declare("background-image", "url(paper.png)");
    /// let note = Layout::new().style(paper).add("Paid on 9 March");
    /// let (_, report) = note.pages_with(PageBox::new(300.0, 200.0), &mut shelf)?;
    /// assert!(report.warnings().is_empty());
    /// // The same in a box: it is asked for once.
    /// let laid = note.in_box_with(&HtmlBox::new([0.0, 0.0, 200.0, 100.0]), &mut shelf)?;
    /// assert!(laid.report().warnings().is_empty());
    /// assert_eq!(shelf.tally().answered, 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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
    /// A table on a letter, in the space that it has for one:
    ///
    /// ```
    /// use tinker_pdf::layout_api::{Layout, Row, Table};
    /// use tinker_pdf::{Document, DocumentBuilder, HtmlBox, WriteOptions};
    ///
    /// # let mut letter = DocumentBuilder::new();
    /// # letter.add_page(420.0, 595.0, |_| {});
    /// let letter = Document::open(letter.finish())?;
    /// let paid =
    ///     Table::new().rows([Row::new(["Paid on", "9 March"]), Row::new(["Paid", "120.00"])]);
    /// let laid = Layout::new().add(paid).in_box(&HtmlBox::new([36.0, 36.0, 236.0, 96.0]))?;
    /// let mut editor = letter.editor();
    /// laid.place(&mut editor, &[0])?;
    /// let saved = Document::open(editor.save(&WriteOptions::default()))?;
    /// let text = saved.page(0).ok_or("a page")?.text().plain_text();
    /// assert!(text.contains("9 March") && text.contains("120.00"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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
        Ok(self.begun(Files::default())?.whole())
    }

    /// That tree as far as what is in the layout, whose blocks may have others after them:
    /// `files` says how it names a file.
    fn begun(&self, files: Files) -> Result<Writer, LayoutError> {
        let mut writer = Writer::new(files);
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
        writer.steps(&self.inside)?;
        Ok(writer)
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
    fn new(files: Files) -> Writer {
        Writer {
            tree: Dom::default(),
            files,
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

    fn steps(&mut self, steps: &[Step]) -> Result<(), LayoutError> {
        for step in steps {
            match step {
                Step::Open(head) => self.open(head)?,
                Step::Text(text) => self.text(text),
                Step::Close => self.close(),
            }
        }
        Ok(())
    }

    /// The tree, with the elements closed that are open.
    fn whole(self) -> (Dom, Files) {
        let mut tree = self.tree.whole();
        if self.too_deep {
            tree.defects.push(MarkupDefect::TooDeep);
        }
        (tree, self.files)
    }
}

/// The files that a layout holds, by what its tree names them by.
enum Files {
    /// A tree of all of it names each by its place among them.
    Whole(Held),
    /// A tree of a part of it names each by its digest, which it has in every part.
    Part(HashMap<String, File>),
}

/// The files of a whole layout, each of them once.
#[derive(Default)]
struct Held {
    files: Vec<File>,
    by_bytes: HashMap<File, usize>,
    /// Where each was met, by the address of its bytes: one that many elements share is
    /// read through once.
    by_address: HashMap<usize, usize>,
}

impl Default for Files {
    fn default() -> Files {
        Files::Whole(Held::default())
    }
}

impl Held {
    fn place(&mut self, file: &File) -> usize {
        let address = Arc::as_ptr(&file.0) as usize;
        if let Some(at) = self.by_address.get(&address) {
            return *at;
        }
        let next = self.files.len();
        let at = *self.by_bytes.entry(file.clone()).or_insert(next);
        if at == next {
            self.files.push(file.clone());
        }
        self.by_address.insert(address, at);
        at
    }
}

impl Files {
    fn name(&mut self, file: &File) -> String {
        match self {
            Files::Whole(held) => format!("{OWN}{}", held.place(file)),
            Files::Part(named) => {
                let mut name = OWN.to_owned();
                for byte in file.digest() {
                    name.push_str(&format!("{byte:02x}"));
                }
                if !named.contains_key(&name) {
                    named.insert(name.clone(), file.clone());
                }
                name
            }
        }
    }

    fn named(&self, reference: &str) -> Option<&File> {
        match self {
            Files::Whole(held) => {
                let at = reference.strip_prefix(OWN)?.parse::<usize>();
                held.files.get(at.ok()?)
            }
            Files::Part(named) => named.get(reference),
        }
    }
}

/// A layout's own files, and beside them what its caller answers for.
struct Beside<'a, R: ?Sized> {
    files: Files,
    resources: &'a mut R,
}

impl<R: Resources + ?Sized> Resources for Beside<'_, R> {
    fn fetch(
        &mut self,
        referring: &str,
        reference: &str,
        limits: &Limits,
    ) -> Result<(String, Vec<u8>), Unavailable> {
        match self.files.named(reference) {
            Some(file) => Ok((reference.to_owned(), file.bytes().to_vec())),
            None => self.resources.fetch(referring, reference, limits),
        }
    }

    fn rebase(&mut self, href: Option<&str>, limits: &Limits) {
        self.resources.rebase(href, limits);
    }
}
