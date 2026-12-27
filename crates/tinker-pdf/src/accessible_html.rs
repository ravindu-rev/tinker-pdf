//! A tagged document as semantic HTML (`docs/features/writing.md`, "Accessible
//! HTML"): [`Document::accessible_html`].
//!
//! # The structure tree, element for element
//!
//! The structure tree (14.7, 14.8) is walked once, whole, and each element is
//! written as the HTML element that says what its standard structure type does,
//! round what its kids hold, in the tree's order: where the pages draw it plays no
//! part. What they draw is read as [`crate::export`] reads it, so a line's end is a
//! space, or none in a script that sets none, and a word cut at a hyphen is one.
//!
//! # What an HTML reader would take apart
//!
//! An HTML parser closes a `p` before any block, puts what stands in a table and in
//! no cell of it before the table, and ends a link where another begins. So an
//! element that holds blocks is written as one that may ([`plan`]); what is in a table
//! or a list and in no cell or item of it stands beside it; and of links in links the
//! outer one is a link.
//!
//! # A document's text is never markup
//!
//! Every text goes through [`html_escape`], and what is written into an attribute goes
//! through it too, or is a number or a word of this module's own. All of a `style` is
//! such words, but for the values of the properties of CSS that a document states by
//! their own names, which are held to a few properties and characters ([`attributes`]).
//! An address is written only where its scheme is one that a reader follows and does not
//! run ([`is_followed`]). A formula has the names of MathML alone, which its reader sees
//! to ([`crate::math`]). And the document says for itself that nothing is to be fetched or
//! run for it ([`POLICY`]).

mod attributes;
mod fields;
mod pictures;
mod plan;
mod styles;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::rc::Rc;

use tinker_pdf_content::serialize::html_escape;
use tinker_pdf_cos::{ListNumbering, ObjRef, TableScope};
use tinker_pdf_shape::unicode::{bidi_class, BidiClass};

use crate::export::tagged::{Class, Says, Sheets};
use crate::export::text::{Atom, Composer, Drawn, Laid};
use crate::export::{links, ExportImage, ExportWarning, LinkTarget};
use crate::math::{self, MathSource};
use crate::structure::{self, Places, StructElement, StructKid, Within};
use crate::Document;

use attributes::{Attributes, Key};
use fields::{Control, Fields};
use pictures::{Pictures, Spot};
use plan::{is_item, is_list, Holds, Plan, Stand};
use styles::{Inherited, Shape};

/// The style sheet of a document. What it says is what the elements lose that are
/// written another way than a reader of HTML draws them by itself: a list whose items
/// have their labels in their text, quotations that have their marks there, the lines of
/// a program and of a text that is numbered by them, a table whose cells share their
/// borders, and a caption that stands after its table.
const SHEET: &str = "\
ul.labelled,ol.labelled{list-style:none}\n\
.labelled>li>.Lbl{float:inline-start;margin-inline-end:.5em}\n\
q{quotes:none}\n\
code,[aria-multiline]{white-space:pre-wrap}\n\
.Sub{display:block}\n\
table{border-collapse:collapse}\n\
caption.after{caption-side:bottom}\n\
img{max-width:100%;height:auto}\n";

/// What the document lets a reader of it do (Content Security Policy Level 3): draw the
/// pictures it holds and lay it out as it says.
const POLICY: &str = "default-src 'none'; img-src data:; style-src 'unsafe-inline'";

/// How [`Document::accessible_html`] writes a document.
///
/// A page for a site that has a style of its own and no use for where the pages
/// began:
///
/// ```
/// # use tinker_pdf::Tag;
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.tagged_with(&Tag::new(b"H1"), |page| {
/// #         page.text(b"F1", 12.0, 20.0, 170.0, "Rates")
/// #     });
/// #     page.tagged_with(&Tag::new(b"P"), |page| {
/// #         page.text(b"F1", 12.0, 20.0, 140.0, "Water is 31.20.")
/// #     });
/// #     page.tagged_with(&Tag::new(b"H2"), |page| {
/// #         page.text(b"F1", 12.0, 20.0, 110.0, "Appeals")
/// #     });
/// #     page.tagged_with(&Tag::new(b"P"), |page| {
/// #         page.text(b"F1", 12.0, 20.0, 80.0, "Write to the office.")
/// #     });
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::AccessibleHtmlOptions;
///
/// let mut options = AccessibleHtmlOptions::default();
/// options.styles = false;
/// options.page_marks = false;
/// let html = document.accessible_html(&options)?;
/// assert!(!html.markup.contains("doc-pagebreak"));
/// assert!(html.markup.contains("<h1>Rates</h1>"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct AccessibleHtmlOptions {
    /// Whether what an element's layout attributes say (14.8.5.4) is written as its
    /// `style`. On by default.
    pub styles: bool,
    /// Whether the place where each page's content begins is marked, by an empty
    /// element that names the page: `role="doc-pagebreak"`. On by default; a page that
    /// a link goes to is marked either way.
    pub page_marks: bool,
    /// The pixels an inch of the pictures of figures: 150 by default, read as at least
    /// 36 and at most 600. A value that is no number is read as the default.
    pub figure_dpi: f64,
    /// The most bytes that the pictures of the document may have together:
    /// [`MAX_ACCESSIBLE_PICTURE_BYTES`] by default, and never more.
    pub max_picture_bytes: usize,
}

impl Default for AccessibleHtmlOptions {
    fn default() -> Self {
        AccessibleHtmlOptions {
            styles: true,
            page_marks: true,
            figure_dpi: DPI,
            max_picture_bytes: MAX_ACCESSIBLE_PICTURE_BYTES,
        }
    }
}

const DPI: f64 = 150.0;

/// A tagged document as HTML ([`Document::accessible_html`]).
///
/// ```
/// # use tinker_pdf::Tag;
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.tagged_with(&Tag::new(b"H1"), |page| {
/// #         page.text(b"F1", 12.0, 20.0, 170.0, "Rates")
/// #     });
/// #     page.tagged_with(&Tag::new(b"P"), |page| {
/// #         page.text(b"F1", 12.0, 20.0, 140.0, "Water is 31.20.")
/// #     });
/// #     page.tagged_with(&Tag::new(b"H2"), |page| {
/// #         page.text(b"F1", 12.0, 20.0, 110.0, "Appeals")
/// #     });
/// #     page.tagged_with(&Tag::new(b"P"), |page| {
/// #         page.text(b"F1", 12.0, 20.0, 80.0, "Write to the office.")
/// #     });
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{AccessibleHtml, AccessibleHtmlOptions};
///
/// let html: AccessibleHtml = document.accessible_html(&AccessibleHtmlOptions::default())?;
/// assert!(html.markup.starts_with("<!DOCTYPE html>"));
/// // It has all that the document has.
/// assert!(html.warnings.is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct AccessibleHtml {
    /// The document, whole, in UTF-8.
    pub markup: String,
    /// What reading the document had to tolerate, or left out.
    pub warnings: Vec<AccessibleHtmlWarning>,
}

/// What an [`AccessibleHtml`] is without, or was read with a repair (ruling 10).
///
/// A picture that nothing is said of, for whoever is to say it:
///
/// ```
/// # use tinker_pdf::Tag;
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.tagged_with(&Tag::new(b"H1").id(b"rates"), |page| {
/// #         page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
/// #     });
/// #     page.tagged_with(&Tag::new(b"Figure").alt("The seal of the board"), |page| {
/// #         page.fill_rect(20.0, 60.0, 80.0, 80.0, 0.6);
/// #     });
/// #     page.tagged_with(&Tag::new(b"Figure"), |page| {
/// #         page.fill_rect(120.0, 60.0, 80.0, 80.0, 0.6)
/// #     });
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{AccessibleHtmlOptions, AccessibleHtmlWarning};
///
/// let html = document.accessible_html(&AccessibleHtmlOptions::default())?;
/// assert_eq!(html.warnings, [AccessibleHtmlWarning::Undescribed { page: 0 }]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum AccessibleHtmlWarning {
    /// The structure tree claims nothing that this page draws, and nothing marks that
    /// as an artifact: the page is not in the HTML.
    ///
    /// Remedy: tag what the page draws with `structure_edit`, or have the
    /// program that made the document do it.
    UntaggedPage {
        /// The page, from 0.
        page: u32,
    },
    /// The page draws characters or images that are no artifact and that no element
    /// claims, among others that one does. They are left out.
    ///
    /// Remedy: tag what is left out with `structure_edit`, or mark it as an
    /// artifact.
    Unclaimed {
        /// The page, from 0.
        page: u32,
        /// How many characters, white space aside.
        characters: usize,
        /// How many drawings of images.
        images: usize,
    },
    /// A figure that states no box on its page, and that claims nothing drawn there: it
    /// has no picture.
    ///
    /// Remedy: have the figure state its `/BBox`, which says what part of the
    /// page it is.
    FigureUnplaced {
        /// The page, from 0, where the figure names one.
        page: Option<u32>,
    },
    /// A figure or an image that says nothing of what it shows (14.9.3), so that a
    /// reader who does not see it is told that there is one and no more.
    ///
    /// Remedy: say what the figure shows in its `/Alt`.
    Undescribed {
        /// The page, from 0.
        page: u32,
    },
    /// This many figures and images have no picture: with them the pictures would have
    /// more bytes than [`AccessibleHtmlOptions::max_picture_bytes`].
    ///
    /// Remedy: raise `AccessibleHtmlOptions::max_picture_bytes`, or write the
    /// pages a part at a time.
    PicturesLeftOut {
        /// How many.
        count: usize,
    },
    /// A formula that states no MathML could not be read as one, and is written as its
    /// characters.
    ///
    /// Remedy: have the document tag the formula with its MathML.
    FormulaUnread {
        /// The page, from 0.
        page: u32,
    },
    /// A link goes nowhere that is written: it states no destination, or one the
    /// document does not have, or does something other than go to one.
    ///
    /// Remedy: give the link a target with `DocumentEditor::set_link_target`.
    LinkGoesNowhere {
        /// The page, from 0.
        page: u32,
        /// Its place among [`crate::Page::links`].
        index: usize,
    },
    /// A link is round nothing that is written: no element holds it, and what the page
    /// draws where it can be followed is none of the structure tree's.
    ///
    /// Remedy: none is needed for the text: nothing is lost of it.
    LinkHoldsNothing {
        /// The page, from 0.
        page: u32,
        /// Its place among [`crate::Page::links`].
        index: usize,
    },
    /// A page has more links than are read of one.
    ///
    /// Remedy: none in the engine, which reads no more links of one page.
    LinksUnread {
        /// The page, from 0.
        page: u32,
    },
    /// A link to an address whose scheme is none of those that are written
    /// ([`Document::accessible_html`]): a reader would run it, or not know it. Its text
    /// is there, and goes nowhere.
    ///
    /// Remedy: write the link's address as one of the schemes that are written,
    /// as `https`, where it is to be followed.
    AddressLeftOut {
        /// The address.
        address: String,
    },
    /// Elements are more than a hundred deep in one another as they are written in HTML,
    /// and those further in are written as their texts alone: a reader of HTML goes no
    /// deeper than some hundreds.
    ///
    /// Remedy: have the program that made the document tag it with fewer
    /// elements inside each other.
    NestedTooDeep,
    /// Some of what attributes, fields and annotations say was left out: a document states
    /// a text once for all that say it, and with a copy for each there would be more of it
    /// than is written.
    ///
    /// Remedy: write the pages a part at a time.
    TextLeftOut,
}

/// Why a document has no HTML of its own ([`Document::accessible_html`]).
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{AccessibleHtmlError, AccessibleHtmlOptions};
///
/// let refused = document.accessible_html(&AccessibleHtmlOptions::default()).err();
/// assert_eq!(refused, Some(AccessibleHtmlError::NotTagged));
/// // What it says can be had as it is drawn.
/// assert_eq!(document.page(0).ok_or("a page")?.text().plain_text(), "Rates\n");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AccessibleHtmlError {
    /// It has no structure tree: nothing says what its text is, so there is nothing to
    /// write. [`Document::export`] infers what it can of such a document.
    ///
    /// Remedy: export the document by its look (`Document::export`), or have
    /// the program that made it tag it.
    NotTagged,
}

impl core::fmt::Display for AccessibleHtmlError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            AccessibleHtmlError::NotTagged => f.write_str("the document has no structure tree"),
        }
    }
}

impl std::error::Error for AccessibleHtmlError {}

/// The most bytes that the pictures of one document may have together
/// ([`AccessibleHtmlOptions::max_picture_bytes`]).
///
/// A figure states its box, and a file may have as many figures as it likes, each as large
/// as its page, for some bytes of an element: every one of them is a picture of its own. So
/// a picture costs what is written of it, and at least one byte for every four of its
/// pixels, which is what drawing it takes. Past the budget a figure has none, and what it
/// shows is said in words.
///
/// | | Bytes |
/// | --- | --- |
/// | The most that any test here spends | 715 680 |
/// | A page of A4 that is a photograph, half a byte a pixel of a JPEG in base64 | 1 450 800 |
/// | The same page, white: its pixels by four | 544 050 |
/// | A 200-page comic archive, a 200-page fixed document | 0 |
/// | A 300-page reflowable book with two photographs of four inches by three a page | 108 000 000 |
/// | **This cap** | **512 MiB** |
///
/// The comic and the fixed document have no structure tree. The cap is 370 pages that are
/// photographs and 986 that are white, at the default resolution.
///
/// It is what the options have, unless a caller has less room:
///
/// ```
/// # use tinker_pdf::Tag;
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.tagged_with(&Tag::new(b"H1").id(b"rates"), |page| {
/// #         page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
/// #     });
/// #     page.tagged_with(&Tag::new(b"Figure").alt("The seal of the board"), |page| {
/// #         page.fill_rect(20.0, 60.0, 80.0, 80.0, 0.6);
/// #     });
/// #     page.tagged_with(&Tag::new(b"Figure"), |page| {
/// #         page.fill_rect(120.0, 60.0, 80.0, 80.0, 0.6)
/// #     });
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{AccessibleHtmlOptions, AccessibleHtmlWarning, MAX_ACCESSIBLE_PICTURE_BYTES};
///
/// let mut options = AccessibleHtmlOptions::default();
/// assert_eq!(options.max_picture_bytes, MAX_ACCESSIBLE_PICTURE_BYTES);
/// options.max_picture_bytes = MAX_ACCESSIBLE_PICTURE_BYTES >> 24;
/// let html = document.accessible_html(&options)?;
/// assert!(html.warnings.contains(&AccessibleHtmlWarning::PicturesLeftOut { count: 2 }));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const MAX_ACCESSIBLE_PICTURE_BYTES: usize = 512 << 20;

impl Document {
    /// The document as semantic HTML, from its structure tree
    /// (`docs/features/writing.md`, "Accessible HTML"): headings, paragraphs, lists,
    /// tables with their header cells, links, figures with their pictures and what
    /// they show, fields with what is in them, and formulas as MathML, each as the tree
    /// has it and in its order.
    ///
    /// A link is written to an `http`, `https`, `mailto`, `tel` or `ftp` address, to a
    /// relative one and to a page of the document. Nothing in the document is fetched
    /// or run by a reader of it.
    ///
    /// ```
    /// # use tinker_pdf::Tag;
    /// # let mut builder = tinker_pdf::DocumentBuilder::new();
    /// # builder.add_base_font(b"F1", b"Helvetica");
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.tagged_with(&Tag::new(b"H1"), |page| {
    /// #         page.text(b"F1", 12.0, 20.0, 170.0, "Rates")
    /// #     });
    /// #     page.tagged_with(&Tag::new(b"P"), |page| {
    /// #         page.text(b"F1", 12.0, 20.0, 140.0, "Water is 31.20.")
    /// #     });
    /// #     page.tagged_with(&Tag::new(b"H2"), |page| {
    /// #         page.text(b"F1", 12.0, 20.0, 110.0, "Appeals")
    /// #     });
    /// #     page.tagged_with(&Tag::new(b"P"), |page| {
    /// #         page.text(b"F1", 12.0, 20.0, 80.0, "Write to the office.")
    /// #     });
    /// # });
    /// # let document = tinker_pdf::Document::open(builder.finish())?;
    /// use tinker_pdf::AccessibleHtmlOptions;
    ///
    /// let html = document.accessible_html(&AccessibleHtmlOptions::default())?;
    /// let at = |part: &str| html.markup.find(part);
    /// assert!(at("<h1>Rates</h1>") < at("<h2>Appeals</h2>"));
    /// assert!(at("<h2>Appeals</h2>") < at("<p>Write to the office.</p>"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// [`AccessibleHtmlError::NotTagged`] for a document with no structure tree.
    pub fn accessible_html(
        &self,
        options: &AccessibleHtmlOptions,
    ) -> Result<AccessibleHtml, AccessibleHtmlError> {
        let words = self.limits().reading.max_structure_bytes;
        self.accessible_html_within(options, words)
    }

    /// [`Document::accessible_html`], of which `words` bytes may be copies of what
    /// attributes, fields and annotations say.
    fn accessible_html_within(
        &self,
        options: &AccessibleHtmlOptions,
        words: usize,
    ) -> Result<AccessibleHtml, AccessibleHtmlError> {
        let mut attributes = Attributes::of(&self.inner, words);
        let read = &mut |at: usize, element: &_| attributes.read(at, element);
        let tree = structure::bind_reading(&self.inner, None, read);
        let tree = tree.ok_or(AccessibleHtmlError::NotTagged)?;
        let places = tree.places(Within::FORMULAS);
        let pages = 0..self.page_count();
        let sheets = Sheets::of(self, &tree, &places, Says::of(&tree), &pages);
        let plan = Plan::of(&tree, &places, &sheets);
        let is_from_the_right = is_from_the_right(sheets.drawn.characters());
        let language = self.language();
        let dpi = match options.figure_dpi {
            dpi if dpi.is_finite() => dpi.clamp(36.0, 600.0),
            _ => DPI,
        };
        let linked = sheets.drawn.links.pages();
        let objects = plan.objects.clone();
        let mut html = Html {
            document: self,
            options,
            places: &places,
            pictures: Pictures::of(self, &places, objects, dpi),
            sheets,
            plan,
            attributes,
            language: language.as_deref(),
            has_parents: tree.has_parents(),
            pages: pages.end,
            linked,
            elements: 0,
            stated: 0,
            shown: BTreeSet::new(),
            marked: BTreeSet::new(),
            held: BTreeSet::new(),
            images: Vec::new(),
            fields: None,
            units: None,
            title: None,
            out: String::new(),
            run: Run::default(),
            warnings: Vec::new(),
            told: BTreeSet::new(),
        };
        let mut layout = Inherited::default();
        if is_from_the_right {
            layout = layout.read_from_the_right();
        }
        let context = Context {
            within: Within::FORMULAS,
            lang: language.as_deref(),
            layout: Rc::new(layout),
            ..Context::default()
        };
        html.kids(&tree.kids, &context);
        html.end_run();
        Ok(html.finish(is_from_the_right))
    }
}

/// Whether most of the letters of `text` are of scripts that are written from the right.
fn is_from_the_right(text: &str) -> bool {
    let (mut right, mut left) = (0usize, 0usize);
    for c in text.chars() {
        match bidi_class(c) {
            BidiClass::R | BidiClass::AL => right += 1,
            BidiClass::L => left += 1,
            _ => {}
        }
    }
    right > left
}

// ---- the walk -----------------------------------------------------------------------

/// How many HTML elements are written in one another before what is further in is
/// written as its texts alone: a reader of HTML goes no deeper than some hundreds, this
/// engine's own 256, and a formula at the end of them has as many as half of that
/// ([`crate::math::MAX_MATH_DEPTH`]).
const DEEPEST: u16 = 100;

/// Where the walk is.
#[derive(Clone, Debug, Default)]
struct Context<'t> {
    /// How many `Sect` elements enclose it.
    sects: u8,
    /// How many HTML elements do.
    depth: u16,
    /// Whether an element round it is a text, so that all it holds is one: elsewhere
    /// each block of lines that stands in no element of its own is one.
    in_text: bool,
    in_link: bool,
    /// Whether it is a program on lines of its own, where a line's end is one: in a text
    /// it is where the text was broken.
    in_code: bool,
    /// Whether what is here is all that the text round it holds.
    is_only: bool,
    in_contents: bool,
    in_formula: bool,
    /// Whether what is drawn here is in the picture of a figure.
    in_picture: bool,
    /// Whether what is here is no part of the document's text, or is said otherwise.
    left_out: bool,
    within: Within,
    /// The page of the element that holds it, where that names one.
    page: Option<u32>,
    /// The language that the elements round it say it is in.
    lang: Option<&'t str>,
    layout: Rc<Inherited>,
}

/// An element as the walk enters it.
struct Entered<'t> {
    /// Its place in the tree's order.
    at: usize,
    /// What its own stated text says, on the glyphs that this replaces (14.9.4).
    said: Vec<Atom>,
    /// Whether it says or holds nothing of its own: it is replaced, left out, or a part
    /// of a formula.
    is_part: bool,
    inside: Context<'t>,
}

/// How an element is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// As no element of its own: what it holds is.
    Through,
    Table,
    List,
    Figure,
    /// As an element round what it says or holds.
    Text,
}

/// What an element of a list is to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InList {
    /// It groups some of the items.
    Group,
    Caption,
    /// It stands in the list and is no item of it.
    Beside,
    Item,
}

/// What an element of a table is to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InTable {
    /// It groups some of the rows, or the cells, and is no group of rows.
    Group,
    /// A group of rows, by what HTML calls it.
    Rows(&'static str),
    Row,
    Cell,
    Caption,
    /// It stands in the table and in no cell of it.
    Beside,
}

/// An element that is written, but for its end.
struct Begun<'t> {
    /// What it is in HTML, with `open` where it is a block by itself.
    name: &'static str,
    open: Option<Open>,
    /// How many tokens the text had when it began.
    tokens: usize,
    /// Whether it may be what the document is called.
    is_title: bool,
    control: Option<Box<Control>>,
    /// What its kids are walked with.
    inside: Context<'t>,
}

/// The opening of an element that a text stands in.
struct Open {
    /// Where its attributes end.
    at: usize,
    /// What [`Inherited::base`] says in it, until its letters have been asked.
    base: Option<bool>,
}

/// A figure whose picture is written, or is in the text that it stands in.
struct Figure<'t> {
    /// What it is in HTML, where it is a block by itself.
    name: Option<&'static str>,
    /// What its letters are walked with, and what the elements in it that are texts of
    /// their own are.
    letters: Context<'t>,
    others: Context<'t>,
}

/// What a formula has of a text, as its elements are gone through.
#[derive(Default)]
struct Pieces {
    /// Whether any of it is read as a formula.
    is_read: bool,
    /// The page of the first of it.
    page: Option<u32>,
}

impl Pieces {
    fn see(&mut self, drawn: &Drawn, atoms: &[Atom]) {
        for atom in atoms {
            if let Atom::Piece(at) = atom {
                self.is_read |= drawn.formula_of(*at).is_some();
                self.page = self.page.or(drawn.page_of_piece(*at));
            }
        }
    }

    fn of(&mut self, html: &Html<'_>, element: &StructElement) {
        for kid in &element.kids {
            match kid {
                StructKid::Element(inner) => self.of(html, inner),
                kid => self.see(&html.sheets.drawn, html.atoms(kid)),
            }
        }
    }
}

/// A text as it is put together, with the markup that stands in it.
#[derive(Default)]
struct Run {
    composer: Composer,
    tokens: Vec<Token>,
    /// Whether it stands in no element of its own.
    is_loose: bool,
    /// The link and the language of the page's own that are open, round pieces that no
    /// element says are in them.
    link: Option<u32>,
    lang: Option<String>,
    /// The line that the last piece of a program is on.
    line: Option<u32>,
    /// The formulas that are written as such, in [`crate::export::text::Drawn::formulas`].
    formulas: BTreeSet<usize>,
    /// What [`Inherited::base`] says where it stands in no element of its own.
    base: Option<bool>,
}

/// One thing of a [`Run`].
enum Token {
    Open(String),
    Close(&'static str),
    /// The composer's next part, which is text or a formula.
    Part,
    /// The markup that stands for the composer's next part, an image to that.
    Object(String),
    /// Markup that is no part of the text.
    Beside(String),
    /// The next part begins a line, and what sets it apart is that.
    Line,
}

/// A run as it is written.
#[derive(Default)]
struct Written {
    markup: String,
    /// Its characters without any markup.
    text: String,
    /// Whether any part of it is written.
    is_any: bool,
    /// Whether it has letters that are written from the right, and from the left.
    has_right: bool,
    has_left: bool,
}

impl Written {
    /// Whether it has letters of another direction than `base`, the one of what it
    /// stands in: a reader is to find its own from its letters then. Where the document
    /// states one, that is it.
    fn is_turned(&self, base: Option<bool>) -> bool {
        base.is_some_and(|right| if right { self.has_left } else { self.has_right })
    }
}

/// How an element is written.
#[derive(Clone, Debug)]
struct Tag {
    name: &'static str,
    /// Its attributes, each with the blank before it.
    attributes: String,
}

impl Tag {
    fn new(name: &'static str) -> Tag {
        Tag {
            name,
            attributes: String::new(),
        }
    }

    /// One whose class is the structure type `kind`, for which HTML has no element.
    fn of_type(name: &'static str, kind: &str) -> Tag {
        Tag::new(name).with("class", kind)
    }

    fn with(mut self, name: &str, value: &str) -> Tag {
        self.set(name, value);
        self
    }

    fn set(&mut self, name: &str, value: &str) {
        let _ = write!(self.attributes, " {name}=\"");
        html_escape(&mut self.attributes, value);
        self.attributes.push('"');
    }

    fn opening(&self) -> String {
        format!("<{}{}>", self.name, self.attributes)
    }
}

/// What stands in the markup where something is put once all of it is there: no text
/// has it, for `<` is written as itself in none.
const HOLE: &str = "<\u{1}";

/// A figure or an image, whose picture is drawn when the markup is written.
struct Image {
    /// Its picture, among those that were asked for, and how large that is.
    picture: Option<(usize, u32, u32)>,
    /// What it shows, in words.
    alt: Option<String>,
    /// Its other attributes.
    attributes: String,
}

/// The rows of a table as they are written.
#[derive(Default)]
struct Rows {
    /// Whether a group of rows and a row are open, and whether each is one that the
    /// document states or one that HTML wants.
    group: Option<Asked>,
    row: Option<Asked>,
    caption: Option<String>,
    met_a_row: bool,
    /// What stands in the table and in no cell of it.
    beside: String,
}

/// Who asks for an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    ByTheDocument,
    ByHtml,
}

/// The items of a list as they are written.
#[derive(Default)]
struct Items {
    /// What stands before the list and after it, as a caption does.
    before: String,
    after: String,
    out: String,
    /// Whether the last item is open still: what stands in the list and in no item goes on
    /// with it.
    is_open: bool,
    /// Each label a term, and its item what describes it.
    is_described: bool,
    /// The identifier of the caption, which is what the list is called.
    named: Option<String>,
}

impl Items {
    /// Where what stands in no item goes.
    fn beside(&mut self) -> &mut String {
        if self.is_open {
            &mut self.out
        } else {
            &mut self.before
        }
    }

    /// Puts what `element` number `number` is written as, `own`, where it is to be.
    fn put(&mut self, way: InList, own: &str, number: usize) {
        match way {
            InList::Item => {
                self.close();
                self.out.push_str(own);
                self.is_open = true;
            }
            InList::Caption => {
                let beside = match self.out.is_empty() {
                    true => &mut self.before,
                    false => &mut self.after,
                };
                beside.push_str(own);
                self.named.get_or_insert_with(|| named(number));
            }
            InList::Group | InList::Beside => self.beside().push_str(own),
        }
    }

    fn close(&mut self) {
        if std::mem::take(&mut self.is_open) {
            let name = if self.is_described { "div" } else { "li" };
            let _ = writeln!(self.out, "</{name}>");
        }
    }
}

/// What the element number `number` is called that is the caption of a list.
fn named(number: usize) -> String {
    format!("caption-{number}")
}

fn caption_of_list(number: usize) -> Tag {
    Tag::of_type("div", "Caption").with("id", &named(number))
}

/// What `element` is in `item` where it is its label or its body.
fn part_of_item(item: &StructElement, element: &StructElement, is_described: bool) -> Option<Tag> {
    if item.actual_text.is_some() {
        return None;
    }
    match (element.standard_type.as_str(), is_described) {
        ("Lbl", true) => Some(Tag::new("dt")),
        ("Lbl", false) => Some(Tag::of_type("span", "Lbl")),
        ("LBody", true) => Some(Tag::new("dd")),
        ("LBody", false) => Some(Tag::of_type("div", "LBody")),
        _ => None,
    }
}

/// What the kids of `element` are walked with, which is written as none of its own.
fn through<'t>(
    element: &StructElement,
    entered: &Entered<'t>,
    context: &Context<'t>,
) -> Context<'t> {
    let class = Class::of(&element.standard_type, context.sects);
    Context {
        left_out: context.left_out || class == Class::LeftOut,
        ..entered.inside.clone()
    }
}

struct Html<'a> {
    document: &'a Document,
    options: &'a AccessibleHtmlOptions,
    places: &'a Places,
    sheets: Sheets<'a>,
    plan: Plan,
    attributes: Attributes<'a>,
    pictures: Pictures<'a>,
    /// The language of the document, and whether a page knows which elements its text is
    /// of. Where it does not, a text that says no language itself is said to be in the
    /// document's, whatever its element says.
    language: Option<&'a str>,
    has_parents: bool,
    /// How many pages there are, and those that some link goes to.
    pages: u32,
    linked: BTreeSet<u32>,
    /// How many elements and stated texts the walk has met.
    elements: usize,
    stated: usize,
    /// The drawings of images that some element has.
    shown: BTreeSet<usize>,
    /// The pages whose beginning is marked.
    marked: BTreeSet<u32>,
    /// The annotations of the `Link` elements that hold any of what is written.
    held: BTreeSet<ObjRef>,
    images: Vec<Image>,
    /// The fields of the form, once an element holds one.
    fields: Option<Fields>,
    /// The page last asked for the unit of its space, and that.
    units: Option<(u32, f64)>,
    /// The first heading, for a document that says no title.
    title: Option<String>,
    out: String,
    run: Run,
    warnings: Vec<AccessibleHtmlWarning>,
    /// Those there are, for each is said once.
    told: BTreeSet<AccessibleHtmlWarning>,
}

impl<'a> Html<'a> {
    /// Counts `element`, and says what it is walked with. Every element is entered
    /// once, in the tree's order, which is what finds its stated text and its attributes.
    fn enter(&mut self, element: &'a StructElement, context: &Context<'a>) -> Entered<'a> {
        let at = self.elements;
        self.elements += 1;
        let within = context.within.of(element);
        let kind = element.standard_type.as_str();
        let mut said = Vec::new();
        if element.actual_text.is_some() && !within.stated {
            let own = self.places.stated.get(self.stated).map(|own| own.at);
            let atoms = own.and_then(|own| self.sheets.drawn.at.remove(&own));
            said = atoms.unwrap_or_default();
            self.stated += 1;
        }
        Entered {
            at,
            said,
            is_part: context.left_out || within.stated || within.in_formula(),
            inside: Context {
                sects: context.sects.saturating_add(u8::from(kind == "Sect")),
                in_formula: context.in_formula || kind == "Formula",
                within: within.inside(element),
                page: element.page.or(context.page),
                ..context.clone()
            },
        }
    }

    // What is on the way down the tree has little of its own on the stack: a tree may be
    // some hundreds deep. What an element is written by is worked out before, and ended
    // after, in calls that have come back when the walk goes on.

    fn kids(&mut self, kids: &'a [StructKid], context: &Context<'a>) {
        for kid in kids {
            match kid {
                StructKid::Element(element) => self.element(element, context),
                kid => self.leaf(kid, context),
            }
        }
    }

    fn element(&mut self, element: &'a StructElement, context: &Context<'a>) {
        let entered = self.enter(element, context);
        match self.way(element, &entered, context) {
            Way::Through => {
                let inside = through(element, &entered, context);
                self.whole(element, &entered, &inside);
            }
            Way::Table => self.table(element, &entered),
            Way::List => self.list(element, &entered, context),
            Way::Figure => self.figure(element, &entered, context),
            Way::Text => {
                let begun = self.begin(element, &entered, context);
                self.whole(element, &entered, &begun.inside);
                self.end(element, begun);
            }
        }
    }

    /// How `element` is written.
    fn way(
        &mut self,
        element: &StructElement,
        entered: &Entered<'a>,
        context: &Context<'a>,
    ) -> Way {
        let kind = element.standard_type.as_str();
        let class = Class::of(kind, context.sects);
        let is_whole = element.actual_text.is_none();
        if context.depth >= DEEPEST && !entered.is_part {
            self.warn(AccessibleHtmlWarning::NestedTooDeep);
            return Way::Through;
        }
        // The base of a ruby is its text (HTML 4.5.10).
        let is_none = matches!(class, Class::LeftOut | Class::Through) || kind == "RB";
        match kind {
            _ if entered.is_part || is_none => Way::Through,
            "Table" if is_whole => Way::Table,
            _ if is_list(kind) && is_whole => Way::List,
            "Figure" => Way::Figure,
            "Formula" if self.is_drawn(element, entered) => Way::Figure,
            _ => Way::Text,
        }
    }

    /// Adds what `element` says: its stated text, or what its kids hold.
    fn whole(&mut self, element: &'a StructElement, entered: &Entered<'a>, inside: &Context<'a>) {
        self.stated_text(entered, inside);
        self.kids(&element.kids, inside);
    }

    /// Adds the text that an element states, which stands for all that it draws, an image
    /// too.
    fn stated_text(&mut self, entered: &Entered<'a>, inside: &Context<'a>) {
        if !entered.said.is_empty() {
            let inside = Context {
                in_picture: true,
                ..inside.clone()
            };
            self.say(&entered.said, None, &inside);
        }
    }

    // ---- what the pages draw ---------------------------------------------------------

    /// Says what a kid that is no element claims.
    fn leaf(&mut self, kid: &StructKid, context: &Context<'a>) {
        match kid {
            StructKid::Element(_) => {}
            StructKid::Content { .. } => self.content(kid, context),
            StructKid::Object(reference) => {
                let page = context.page.or(self.places.unpaged());
                let drawings = self.sheets.objects.take(*reference, page);
                let drawings: Vec<Atom> = drawings.into_iter().map(Atom::Image).collect();
                self.say(&drawings, None, context);
            }
        }
    }

    /// Says what the sequence draws that `kid` names, in what its property list says of
    /// it (14.9).
    fn content(&mut self, kid: &StructKid, context: &Context<'a>) {
        let Some(place) = self.places.at(kid) else {
            return;
        };
        let atoms = self.sheets.drawn.at.remove(&place.at).unwrap_or_default();
        let says = self.sheets.sequences.get(&place.at).cloned();
        let says = says.unwrap_or_default();
        let is_text = atoms.iter().any(|atom| matches!(atom, Atom::Piece(_)));
        let short = says.expansion.filter(|_| is_text && !context.left_out);
        if let Some(expansion) = &short {
            self.go_on(context, self.block_of(&atoms));
            let tag = Tag::new("abbr").with("title", expansion);
            self.token(Token::Open(tag.opening()));
        }
        self.say(&atoms, says.alt, context);
        if short.is_some() {
            self.token(Token::Close("abbr"));
        }
    }

    /// Adds what the pages draw to the text that is being put together, `alt` being what
    /// is said of an image among it.
    fn say(&mut self, atoms: &[Atom], alt: Option<String>, context: &Context<'a>) {
        for atom in atoms.iter().filter(|_| !context.left_out) {
            match *atom {
                Atom::Piece(at) => self.piece(at, context),
                Atom::Image(at) => {
                    if self.shown.insert(at) && !context.in_picture {
                        self.drawing(at, alt.clone(), context);
                    }
                }
            }
        }
    }

    fn piece(&mut self, at: usize, context: &Context<'a>) {
        let drawn = &self.sheets.drawn;
        let Some(piece) = drawn.pieces.get(at) else {
            return;
        };
        let (block, page) = (piece.block, drawn.page_of_piece(at));
        // A formula is written as one where the tree states it, or says that there is one
        // here that it doesn't state.
        let formula = drawn.formula_of(at).map(|(number, _)| number);
        let formula = formula.filter(|number| {
            let own = drawn.formulas.get(*number);
            let is_stated = |zone: &math::MathZone| zone.source == MathSource::Stated;
            context.in_formula || own.is_some_and(|own| is_stated(&own.formula.zone))
        });
        let link = drawn.link_of(at).filter(|_| !context.in_link);
        let is_other =
            |own: &str, round: Option<&str>| !own.eq_ignore_ascii_case(round.unwrap_or_default());
        let lang = drawn.language_of(at).filter(|own| {
            is_other(own, context.lang) && (self.has_parents || is_other(own, self.language))
        });
        let lang = lang.map(|own| own.to_string());
        let line = drawn.line_of_piece(at).filter(|_| context.in_code);
        self.go_on(context, Some(block));
        if let Some(page) = page {
            self.mark(page);
        }
        self.turn_to(link, lang, page);
        if line.is_some() && self.run.line.is_some() && line != self.run.line {
            self.run.composer.apart();
            self.run.tokens.push(Token::Line);
        }
        self.run.line = line;
        self.run.formulas.extend(formula);
        self.run.composer.plain(&self.sheets.drawn, at);
        self.run.tokens.push(Token::Part);
    }

    /// Adds the image drawn as `at`, which stands in no figure.
    fn drawing(&mut self, at: usize, alt: Option<String>, context: &Context<'a>) {
        let drawn = &self.sheets.drawn;
        let Some((page, link)) = drawn.images.get(at).map(|own| (own.at.page, own.link)) else {
            return;
        };
        let rect = drawn.bounds(Atom::Image(at));
        let spot = rect.map(|(x0, y0, x1, y1)| Spot {
            page,
            rect: [x0, y0, x1, y1],
            annotated: false,
        });
        self.go_on(context, None);
        self.mark(page);
        let link = link.filter(|_| !context.in_link);
        let goes = link.and_then(|link| self.sheets.drawn.links.goes(link, Some(page)));
        let round = goes.and_then(|goes| self.link_to(goes));
        let image = self.image(spot, alt, String::new());
        let markup = match round {
            Some(tag) => format!("{}{image}</{}>", tag.opening(), tag.name),
            None => image,
        };
        self.object(markup, &[at]);
    }

    /// An image of what is drawn at `spot`, which shows what `alt` says: a hole that its
    /// picture is put in when the markup is written.
    fn image(&mut self, spot: Option<Spot>, alt: Option<String>, attributes: String) -> String {
        let alt = alt.filter(|alt| !alt.trim().is_empty());
        let picture = spot.and_then(|spot| self.pictures.want(spot));
        if let (Some(spot), None) = (spot, &alt) {
            self.warn(AccessibleHtmlWarning::Undescribed { page: spot.page });
        }
        self.images.push(Image {
            picture,
            alt,
            attributes,
        });
        format!("{HOLE}I{}>", self.images.len() - 1)
    }

    /// Marks where the first of what page `page` draws begins.
    fn mark(&mut self, page: u32) {
        let is_asked = self.options.page_marks || self.linked.contains(&page);
        if is_asked && self.marked.insert(page) {
            let mark = Token::Beside(format!("{HOLE}P{page}>"));
            self.run.tokens.push(mark);
        }
    }

    // ---- a text ----------------------------------------------------------------------

    /// Makes room for more of a text at `context`: where it stands in no element of
    /// its own, what is in another block of lines than `block` is another text.
    fn go_on(&mut self, context: &Context<'a>, block: Option<u32>) {
        if context.in_text {
            return;
        }
        let last = self.run.composer.block;
        if block.is_some_and(|block| last.is_some_and(|last| last != block)) {
            self.end_run();
        }
        if self.run.tokens.is_empty() {
            self.run.is_loose = true;
            self.run.base = context.layout.base();
        }
    }

    /// Puts what comes next in the link `link` and in the language `lang`, which the page
    /// says of it and no element does.
    fn turn_to(&mut self, link: Option<u32>, lang: Option<String>, page: Option<u32>) {
        if (self.run.link, &self.run.lang) == (link, &lang) {
            return;
        }
        if self.run.lang.is_some() {
            self.run.tokens.push(Token::Close("span"));
        }
        if self.run.link != link {
            if self.run.link.is_some() {
                self.run.tokens.push(Token::Close("a"));
            }
            let goes = link.and_then(|link| self.sheets.drawn.links.goes(link, page));
            let tag = goes.and_then(|goes| self.link_to(goes));
            self.run.link = link.filter(|_| tag.is_some());
            let open = tag.map(|tag| Token::Open(tag.opening()));
            self.run.tokens.extend(open);
        }
        if let Some(lang) = &lang {
            let tag = Tag::new("span").with("lang", lang);
            self.run.tokens.push(Token::Open(tag.opening()));
        }
        self.run.lang = lang;
    }

    /// Adds markup to the text, in none of what the page says of its pieces.
    fn token(&mut self, token: Token) {
        self.turn_to(None, None, None);
        self.run.tokens.push(token);
    }

    /// Adds `markup`, which stands in the text as a word by itself: it is drawn as
    /// `drawings`, where it is an image.
    fn object(&mut self, markup: String, drawings: &[usize]) {
        self.turn_to(None, None, None);
        let image = ExportImage::default();
        self.run.composer.image(image, drawings, None);
        self.run.tokens.push(Token::Object(markup));
    }

    /// Adds `words`, which are the document's and which no page draws.
    fn words(&mut self, words: &str) {
        let mut markup = String::with_capacity(words.len());
        html_escape(&mut markup, words);
        self.object(markup, &[]);
    }

    /// Ends the text that is being put together and writes it, one that stands in no
    /// element of its own as a block; and hands back what was written of any other.
    fn end_run(&mut self) -> Written {
        self.turn_to(None, None, None);
        let run = std::mem::take(&mut self.run);
        let (is_loose, base) = (run.is_loose, run.base);
        let written = self.written(run);
        if !is_loose || !written.is_any {
            self.out.push_str(&written.markup);
            return written;
        }
        let dir = if written.is_turned(base) { AUTO } else { "" };
        let _ = writeln!(self.out, "<div{dir}>{}</div>", written.markup);
        Written::default()
    }

    /// A text with its markup. The space that joins two parts stands after what ends
    /// between them and before what begins there.
    fn written(&mut self, run: Run) -> Written {
        let reads = |number: usize| run.formulas.contains(&number);
        let laid = run.composer.laid(&self.sheets.drawn, &reads);
        let mut laid = laid.into_iter();
        let mut out = Written::default();
        // Where a space goes that the next part has before it: after the last tag that
        // ends since the last part, and before the first that begins.
        let mut joint = 0;
        let (mut is_opened, mut is_line) = (false, false);
        for token in run.tokens {
            let object = match token {
                Token::Open(markup) | Token::Beside(markup) => {
                    if !is_opened {
                        (joint, is_opened) = (out.markup.len(), true);
                    }
                    out.markup.push_str(&markup);
                    continue;
                }
                Token::Close(name) => {
                    let _ = write!(out.markup, "</{name}>");
                    if !is_opened {
                        joint = out.markup.len();
                    }
                    continue;
                }
                Token::Line => {
                    is_line = true;
                    continue;
                }
                Token::Part => String::new(),
                Token::Object(markup) => markup,
            };
            let (space, markup) = match laid.next() {
                None | Some(Laid::Nothing) => continue,
                Some(Laid::Text { space, text }) => {
                    let mut own = String::with_capacity(text.len());
                    html_escape(&mut own, &text);
                    out.text.push_str(if space { " " } else { "" });
                    out.text.push_str(&text);
                    (space, own)
                }
                Some(Laid::Formula { space, number }) => {
                    let formula = self.sheets.drawn.formulas.get(number);
                    let mathml = formula.and_then(|own| own.formula.zone.mathml());
                    (space, mathml.unwrap_or_default())
                }
                Some(Laid::Image { space }) => (space, object),
            };
            if space {
                let apart = if std::mem::take(&mut is_line) {
                    '\n'
                } else {
                    ' '
                };
                out.markup.insert(joint.min(out.markup.len()), apart);
            }
            out.markup.push_str(&markup);
            out.is_any = true;
            (joint, is_opened) = (out.markup.len(), false);
        }
        for c in out.text.chars() {
            match bidi_class(c) {
                BidiClass::R | BidiClass::AL => out.has_right = true,
                BidiClass::L => out.has_left = true,
                _ => {}
            }
        }
        out
    }

    /// Writes the opening of `tag`, in which a text stands as [`Inherited::base`] says.
    fn open(&mut self, tag: &Tag, layout: &Inherited) -> Open {
        self.end_run();
        self.out.push_str(&tag.opening());
        Open {
            at: self.out.len() - 1,
            base: layout.base(),
        }
    }

    /// Ends the text of the element that was opened as `open`, and has its direction be
    /// told by its letters where it is to be.
    fn settle(&mut self, open: &mut Open) -> Written {
        let written = self.end_run();
        if written.is_turned(open.base) {
            self.out.insert_str(open.at, AUTO);
            // It is said once.
            open.base = None;
        }
        written
    }

    /// Begins markup that goes somewhere else than after what there is, which is handed
    /// back until [`Html::end_apart`].
    fn begin_apart(&mut self) -> String {
        self.end_run();
        std::mem::take(&mut self.out)
    }

    /// Ends it, and hands it over.
    fn end_apart(&mut self, outer: String) -> String {
        self.end_run();
        std::mem::replace(&mut self.out, outer)
    }

    // ---- texts and what groups them ----------------------------------------------------

    /// Writes the opening of `element`, by which it is a block by itself or a part of the
    /// text that it stands in.
    fn begin(
        &mut self,
        element: &'a StructElement,
        entered: &Entered<'a>,
        context: &Context<'a>,
    ) -> Begun<'a> {
        let kind = element.standard_type.as_str();
        let class = Class::of(kind, context.sects);
        let holds = self.plan.holds(entered.at, Holds::BLOCKS);
        let is_alone = !context.in_text && (holds || Stand::of(kind) != Stand::Line);
        let is_bare = matches!(kind, "Annot" | "Link") && self.is_bare(element, &entered.said);
        if kind == "Link" && !is_bare {
            self.held.extend(links::objects(element));
        }
        let control = (kind == "Form")
            .then(|| self.control(element, entered))
            .flatten();
        let tag = match (&control, kind) {
            (Some(control), _) => {
                let mut tag = Tag::of_type(if is_alone { "div" } else { "span" }, kind);
                control.dress(&mut tag);
                tag
            }
            (None, "Link") => self.link(element, is_alone, context),
            _ => tag_of(kind, class, holds, is_alone),
        };
        let shape = if is_alone { Shape::Block } else { Shape::Line };
        let (tag, inside) = self.dressed(element, entered, tag, (shape, is_bare));
        // What groups texts is none, whatever it holds of its own.
        let is_group = is_alone && class == Class::Group && element.actual_text.is_none();
        let is_program = kind == "Code" && (context.is_only || !context.in_text);
        let inside = Context {
            in_text: !(holds || is_group),
            in_link: context.in_link || tag.name == "a",
            in_code: context.in_code || is_program,
            is_only: (is_alone || context.is_only) && element.kids.len() == 1,
            depth: context.depth + 1,
            ..inside
        };
        let open = if is_alone {
            Some(self.open(&tag, &inside.layout))
        } else {
            self.go_on(context, self.first_block(element, &entered.said));
            self.token(Token::Open(tag.opening()));
            None
        };
        if is_program && !context.in_code {
            self.run.line = None;
        }
        Begun {
            name: tag.name,
            open,
            tokens: self.run.tokens.len(),
            is_title: matches!(class, Class::Heading(_)) || kind == "Title",
            control,
            inside,
        }
    }

    /// Ends what was begun, with what `element` says that nothing drawn does.
    fn end(&mut self, element: &'a StructElement, begun: Begun<'a>) {
        let is_any = |token: &Token| matches!(token, Token::Part | Token::Object(_));
        let after = self.run.tokens.get(begun.tokens..).unwrap_or_default();
        let is_empty = begun.open.is_none() && !after.iter().any(is_any);
        match &begun.control {
            Some(control) => {
                if let Some(shows) = control.shows.as_deref() {
                    // One that shows nothing is what it is said to be.
                    let alt = element.alt.as_deref().unwrap_or_default();
                    let shows = if shows.is_empty() { alt } else { shows };
                    if !shows.is_empty() {
                        self.words(shows);
                    }
                }
            }
            None if is_empty => self.worded(element),
            None => {}
        }
        let Some(mut open) = begun.open else {
            return self.token(Token::Close(begun.name));
        };
        let written = self.settle(&mut open);
        if begun.is_title && self.title.is_none() {
            self.title = Some(written.text).filter(|title| !title.trim().is_empty());
        }
        let _ = writeln!(self.out, "</{}>", begun.name);
    }

    /// Adds the words for an element that nothing is drawn of: what it is said to show, or
    /// what its annotation says (14.9.3).
    fn worded(&mut self, element: &StructElement) {
        let words = element.alt.clone().or_else(|| self.contents(element));
        if let Some(words) = words.filter(|words| !words.trim().is_empty()) {
            self.words(&words);
            self.held.extend(links::objects(element));
        }
    }

    /// What the annotations that `element` holds say in words, the first that says any.
    fn contents(&mut self, element: &StructElement) -> Option<String> {
        if !matches!(element.standard_type.as_str(), "Annot" | "Link") {
            return None;
        }
        let (document, copies) = (self.document, &mut self.attributes.copies);
        links::objects(element).find_map(|own| fields::contents(document, own, copies))
    }

    /// Whether nothing is drawn of `element`, but for what an annotation it holds is.
    fn is_bare(&self, element: &StructElement, said: &[Atom]) -> bool {
        said.is_empty()
            && element.kids.iter().all(|kid| match kid {
                StructKid::Element(inner) => {
                    inner.actual_text.is_none() && self.is_bare(inner, &[])
                }
                kid => self.atoms(kid).is_empty(),
            })
    }

    /// The block of lines of the first text that `element` holds or `said` says.
    fn first_block(&self, element: &StructElement, said: &[Atom]) -> Option<u32> {
        self.block_of(said).or_else(|| {
            element.kids.iter().find_map(|kid| match kid {
                StructKid::Element(inner) => self.first_block(inner, &[]),
                kid => self.block_of(self.atoms(kid)),
            })
        })
    }

    fn block_of(&self, atoms: &[Atom]) -> Option<u32> {
        atoms.iter().find_map(|atom| match atom {
            Atom::Piece(at) => self.sheets.drawn.pieces.get(*at).map(|piece| piece.block),
            Atom::Image(_) => None,
        })
    }

    /// What the sequence draws that `kid` names, where nothing has said it yet.
    fn atoms(&self, kid: &StructKid) -> &[Atom] {
        let place = self.places.at(kid);
        let atoms = place.and_then(|place| self.sheets.drawn.at.get(&place.at));
        atoms.map_or(&[], Vec::as_slice)
    }

    /// Whether a formula is a picture: it states no MathML, and has no text. One that has
    /// a text which cannot be read as a formula is said to be so.
    fn is_drawn(&mut self, element: &StructElement, entered: &Entered<'_>) -> bool {
        if math::math_of(element).is_some() {
            return false;
        }
        let mut pieces = Pieces::default();
        pieces.see(&self.sheets.drawn, &entered.said);
        pieces.of(self, element);
        if let (false, Some(page)) = (pieces.is_read, pieces.page) {
            self.warn(AccessibleHtmlWarning::FormulaUnread { page });
        }
        pieces.page.is_none() && entered.said.is_empty()
    }

    /// `tag` with what `element` says of itself beside what it is: its language
    /// (14.9.2), what it shows (14.9.3), what it is short for (14.9.5), what a cell names
    /// it by, and how it is laid out (14.8.5.4), which is as `shape`; and what it is
    /// walked with. One that is `bare` is told in the words that are for it.
    fn dressed(
        &mut self,
        element: &'a StructElement,
        entered: &Entered<'a>,
        mut tag: Tag,
        (shape, is_bare): (Shape, bool),
    ) -> (Tag, Context<'a>) {
        let kind = element.standard_type.as_str();
        let summary = element
            .table
            .as_ref()
            .and_then(|own| own.summary.as_deref());
        let summary = summary.filter(|_| kind == "Table");
        let alt = element.alt.as_deref();
        let alt = alt.filter(|alt| !alt.trim().is_empty() && !is_bare);
        let mut title = element.expansion.clone();
        if title.is_some() && tag.name == "span" {
            tag.name = "abbr";
        }
        match kind {
            // One with its MathML is read by that.
            "Formula" if math::math_of(element).is_some() => {}
            "Formula" => {
                tag.set("role", "math");
                alt.into_iter().for_each(|alt| tag.set("aria-label", alt));
            }
            _ if tag.name == "a" || kind == "Table" => {
                alt.into_iter().for_each(|alt| tag.set("aria-label", alt));
            }
            _ => title = title.or_else(|| alt.map(str::to_owned)),
        }
        title = title.or_else(|| summary.map(str::to_owned));
        if title.is_none() && alt.is_none() && !is_bare {
            title = self.contents(element);
        }
        if let Some(title) = title.filter(|title| !title.trim().is_empty()) {
            tag.set("title", &title);
        }
        let named = element.id.as_ref().and_then(|id| self.plan.named.get(id));
        if named == Some(&entered.at) {
            tag.set("id", &format!("cell-{}", entered.at));
        }
        self.laid_out(element, entered, tag, shape)
    }

    /// `tag` with the language of `element` and how that is laid out, as `shape`, and what
    /// it is walked with.
    fn laid_out(
        &mut self,
        element: &'a StructElement,
        entered: &Entered<'a>,
        mut tag: Tag,
        shape: Shape,
    ) -> (Tag, Context<'a>) {
        let mut inside = entered.inside.clone();
        if let Some(lang) = element.lang.as_deref() {
            tag.set("lang", lang);
            inside.lang = Some(lang);
        }
        let unit = self.unit(inside.page);
        let stated = self.attributes.at(entered.at);
        let style = styles::of(stated, shape, unit, &inside.layout);
        if style.inside != *inside.layout {
            inside.layout = Rc::new(style.inside);
        }
        if let Some(dir) = style.dir {
            tag.set("dir", dir);
        }
        if self.options.styles && !style.css.is_empty() {
            tag.set("style", &style.css);
        }
        (tag, inside)
    }

    /// How many points a unit of the default user space of `page` is (8.3.2.3).
    fn unit(&mut self, page: Option<u32>) -> f64 {
        let Some(page) = page else {
            return 1.0;
        };
        match self.units {
            Some((known, unit)) if known == page => unit,
            _ => {
                let own = self.document.page(page);
                let unit = own.map_or(1.0, |own| own.user_unit());
                self.units = Some((page, unit));
                unit
            }
        }
    }

    /// A link as an `a` with its address, where it has one that is written and stands
    /// in no other link.
    fn link(&mut self, element: &StructElement, is_alone: bool, context: &Context<'a>) -> Tag {
        let links = &self.sheets.drawn.links;
        let link = links.of_element(element).filter(|_| !context.in_link);
        let goes = link.and_then(|link| links.goes(link, element.page.or(context.page)));
        let tag = goes.and_then(|goes| self.link_to(goes));
        tag.unwrap_or_else(|| Tag::of_type(if is_alone { "div" } else { "span" }, "Link"))
    }

    /// An `a` that goes to `target`, where its address is one that is written.
    fn link_to(&mut self, target: LinkTarget) -> Option<Tag> {
        let address = match target {
            LinkTarget::Page { page, .. } => format!("#page-{}", u64::from(page) + 1),
            LinkTarget::Uri(address) => address,
            // 12.6.4.3: another file, by its name or its path from this one's, and where
            // in it (RFC 8118 3).
            LinkTarget::Remote { file, page, named } => match (page, named) {
                (Some(page), _) => format!("{file}#page={}", u64::from(page) + 1),
                (None, Some(name)) => format!("{file}#nameddest={name}"),
                (None, None) => file,
            },
        };
        if is_followed(&address) {
            return Some(Tag::new("a").with("href", &address));
        }
        self.warn(AccessibleHtmlWarning::AddressLeftOut { address });
        None
    }

    /// A field of a form: what the attributes of one that is printed say of it
    /// (14.8.5.6), or what the form says of the one whose widget the element holds.
    fn control(&mut self, element: &StructElement, entered: &Entered<'_>) -> Option<Box<Control>> {
        let (stated, copies) = self.attributes.with_copies(entered.at);
        let printed = Control::printed(stated, copies);
        let control = printed.or_else(|| {
            let document = self.document;
            let fields = self.fields.get_or_insert_with(|| Fields::of(document));
            links::objects(element).find_map(|own| fields.control(document, own, copies))
        });
        control.map(Box::new)
    }

    /// Writes `element`, which is a part of something that knows its place, as `tag`.
    fn part(&mut self, element: &'a StructElement, tag: Tag, context: &Context<'a>) {
        let entered = self.enter(element, context);
        match self.begin_part(element, &entered, tag) {
            None => self.whole(element, &entered, &entered.inside),
            Some((open, name, inside)) => {
                self.whole(element, &entered, &inside);
                self.end_part(open, name);
            }
        }
    }

    fn begin_part(
        &mut self,
        element: &'a StructElement,
        entered: &Entered<'a>,
        tag: Tag,
    ) -> Option<(Open, &'static str, Context<'a>)> {
        if entered.is_part {
            return None;
        }
        let shape = match tag.name {
            "td" | "th" => Shape::Cell,
            "span" => Shape::Line,
            _ => Shape::Block,
        };
        let holds = self.plan.holds(entered.at, Holds::BLOCKS);
        let (mut tag, inside) = self.dressed(element, entered, tag, (shape, false));
        if holds && tag.name == "span" {
            tag.name = "div";
        }
        let inside = Context {
            in_text: !holds,
            is_only: element.kids.len() == 1,
            depth: inside.depth + 1,
            ..inside
        };
        Some((self.open(&tag, &inside.layout), tag.name, inside))
    }

    fn end_part(&mut self, mut open: Open, name: &'static str) {
        self.settle(&mut open);
        let _ = writeln!(self.out, "</{name}>");
    }

    // ---- figures ------------------------------------------------------------------

    /// A figure is its picture, with what the tree says that it shows (14.9.3). What
    /// else it holds is in the picture: its letters are written beside it only where
    /// nothing says what that shows. An element in it that is a text of its own, a
    /// caption first of all, is written in either case.
    fn figure(&mut self, element: &'a StructElement, entered: &Entered<'a>, context: &Context<'a>) {
        let begun = self.begin_figure(element, entered, context);
        let mut is_captioned = begun.name.is_none();
        for kid in &element.kids {
            match kid {
                StructKid::Element(own) if !is_captioned && own.standard_type == "Caption" => {
                    is_captioned = true;
                    self.part(own, Tag::new("figcaption"), &begun.others);
                }
                StructKid::Element(own) if begun.name.is_some() && self.is_own(own) => {
                    self.end_run();
                    self.element(own, &begun.others);
                }
                StructKid::Element(own) => self.element(own, &begun.letters),
                kid => self.leaf(kid, &begun.letters),
            }
        }
        if let Some(name) = begun.name {
            self.end_run();
            let _ = writeln!(self.out, "</{name}>");
        }
    }

    /// Whether `element`, the next to be entered, is a text of its own in the figure that
    /// holds it, or a figure in that.
    fn is_own(&self, element: &StructElement) -> bool {
        let kind = element.standard_type.as_str();
        kind == "Figure"
            || Stand::of(kind) == Stand::Block
            || self.plan.holds(self.elements, Holds::BLOCKS)
            || self.plan.holds(self.elements, Holds::FIGURES)
    }

    fn begin_figure(
        &mut self,
        element: &'a StructElement,
        entered: &Entered<'a>,
        context: &Context<'a>,
    ) -> Figure<'a> {
        let at = entered.at;
        let alt = element.alt.clone().or_else(|| self.sequence_alt(element));
        let alt = alt.or_else(|| element.actual_text.clone());
        let alt = alt.filter(|alt| !alt.trim().is_empty());
        // One that says nothing of itself and holds figures is a group of them.
        let is_group = alt.is_none() && self.plan.holds(at, Holds::FIGURES);
        let spot = if is_group {
            None
        } else {
            self.spot(element, entered)
        };
        let is_alone = !context.in_text || self.plan.holds(at, Holds::BLOCKS);
        let kind = element.standard_type.as_str();
        let (tag, shape) = match kind {
            _ if !is_alone => (Tag::new("img"), Shape::Line),
            "Figure" => (Tag::new("figure"), Shape::Block),
            _ => (Tag::of_type("div", kind), Shape::Block),
        };
        let (mut tag, inside) = self.laid_out(element, entered, tag, shape);
        if let Some(expansion) = &element.expansion {
            tag.set("title", expansion);
        }
        let others = Context {
            in_text: !is_alone,
            is_only: false,
            in_picture: context.in_picture || spot.is_some(),
            depth: context.depth + 1,
            ..inside
        };
        let letters = Context {
            left_out: context.left_out || (alt.is_some() && spot.is_some()),
            ..others.clone()
        };
        let is_shown = spot.is_some() || alt.is_some();
        if is_alone {
            self.open(&tag, &others.layout);
        } else {
            self.go_on(context, None);
        }
        if let Some(spot) = spot {
            self.mark(spot.page);
        }
        if is_alone {
            self.end_run();
            if is_shown {
                let image = self.image(spot, alt, String::new());
                self.out.push_str(&image);
            }
        } else if is_shown {
            let drawings = self.drawings(element);
            let image = self.image(spot, alt, tag.attributes);
            self.object(image, &drawings);
        }
        self.stated_text(entered, &letters);
        Figure {
            name: is_alone.then_some(tag.name),
            letters,
            others,
        }
    }

    /// Where a figure is: on the box that it states on its page, or where what it holds is
    /// drawn.
    fn spot(&mut self, element: &StructElement, entered: &Entered<'a>) -> Option<Spot> {
        let page = entered.inside.page;
        let on = page.or_else(|| first_page(element, self.places));
        let stated = self.attributes.at(entered.at);
        let stated = stated.and_then(|own| own.rectangle(Key::BBox)).zip(on);
        let spot = stated.and_then(|(stated, on)| self.pictures.stated(stated, on));
        let spot = spot.or_else(|| self.pictures.drawn(element, page, &self.sheets));
        if spot.is_none() {
            self.warn(AccessibleHtmlWarning::FigureUnplaced { page: on });
        }
        spot
    }

    /// What the property list of a sequence that `element` holds says of what it shows,
    /// the first that says anything.
    fn sequence_alt(&self, element: &StructElement) -> Option<String> {
        element.kids.iter().find_map(|kid| match kid {
            StructKid::Element(own) if own.standard_type == "Figure" => None,
            StructKid::Element(own) => self.sequence_alt(own),
            kid => {
                let place = self.places.at(kid)?;
                self.sheets.sequences.get(&place.at)?.alt.clone()
            }
        })
    }

    /// The drawings of images that `element` holds.
    fn drawings(&self, element: &StructElement) -> Vec<usize> {
        let mut out = Vec::new();
        let mut left = vec![element];
        while let Some(element) = left.pop() {
            for kid in &element.kids {
                match kid {
                    StructKid::Element(own) => left.push(own),
                    StructKid::Object(own) => {
                        let page = element.page.or(self.places.unpaged());
                        out.extend(self.sheets.objects.of(*own, page));
                    }
                    kid => out.extend(self.atoms(kid).iter().filter_map(|atom| match atom {
                        Atom::Image(at) => Some(*at),
                        Atom::Piece(_) => None,
                    })),
                }
            }
        }
        out
    }

    // ---- lists --------------------------------------------------------------------

    /// A list (14.8.4.3.3) or a table of contents. Items that the document labels have
    /// their labels as it does; a reader of the HTML numbers only those of a list that has
    /// none.
    fn list(&mut self, element: &'a StructElement, entered: &Entered<'a>, context: &Context<'a>) {
        let (tag, inside) = self.begin_list(element, entered);
        let mut items = Box::new(Items {
            is_described: tag.name == "dl",
            ..Items::default()
        });
        self.items(&element.kids, &inside, &mut items);
        let is_outermost = inside.in_contents && !context.in_contents;
        self.end_list(tag, *items, is_outermost);
    }

    fn begin_list(
        &mut self,
        element: &'a StructElement,
        entered: &Entered<'a>,
    ) -> (Tag, Context<'a>) {
        let is_contents = element.standard_type == "TOC";
        let numbering = element.list.and_then(|list| list.numbering);
        let mut tag = Tag::new(match numbering {
            _ if is_contents => "ul",
            Some(ListNumbering::Description) => "dl",
            Some(numbering) if numbering.is_ordered() => "ol",
            _ => "ul",
        });
        let is_labelled = self.plan.holds(entered.at, Holds::LABELS) && tag.name != "dl";
        match (is_contents, is_labelled) {
            (true, true) => tag.set("class", "TOC labelled"),
            (true, false) => tag.set("class", "TOC"),
            (false, true) => tag.set("class", "labelled"),
            (false, false) => {}
        }
        if is_labelled {
            // One that is drawn with no markers of its own is no list to some readers, but
            // where it says that it is.
            tag.set("role", "list");
        } else {
            match numbering {
                Some(ListNumbering::UpperRoman) => tag.set("type", "I"),
                Some(ListNumbering::LowerRoman) => tag.set("type", "i"),
                Some(ListNumbering::UpperAlpha) => tag.set("type", "A"),
                Some(ListNumbering::LowerAlpha) => tag.set("type", "a"),
                _ => {}
            }
        }
        let start = element.list.and_then(|list| list.start);
        if let Some(start) = start.filter(|_| tag.name == "ol") {
            tag.set("start", &start.to_string());
        }
        let (tag, inside) = self.dressed(element, entered, tag, (Shape::Block, false));
        self.end_run();
        let inside = Context {
            in_text: false,
            in_contents: inside.in_contents || is_contents,
            depth: inside.depth + 1 + u16::from(is_contents && !inside.in_contents),
            ..inside
        };
        (tag, inside)
    }

    fn end_list(&mut self, mut tag: Tag, mut items: Items, is_outermost: bool) {
        items.close();
        if let Some(named) = &items.named {
            tag.set("aria-labelledby", named);
        }
        self.out.push_str(&items.before);
        if is_outermost {
            self.out.push_str("<nav role=\"doc-toc\">\n");
        }
        let _ = writeln!(self.out, "{}", tag.opening());
        self.out.push_str(&items.out);
        let _ = writeln!(self.out, "</{}>", tag.name);
        if is_outermost {
            self.out.push_str("</nav>\n");
        }
        self.out.push_str(&items.after);
    }

    /// Writes the kids of a list, or of what groups some of its items.
    fn items(&mut self, kids: &'a [StructKid], context: &Context<'a>, items: &mut Items) {
        for kid in kids {
            let StructKid::Element(element) = kid else {
                let outer = self.begin_apart();
                self.leaf(kid, context);
                items.beside().push_str(&self.end_apart(outer));
                continue;
            };
            let way = self.way_in_list(element, context, items);
            if way == InList::Group {
                let entered = self.enter(element, context);
                self.items(&element.kids, &entered.inside, items);
                continue;
            }
            let number = self.elements;
            let outer = self.begin_apart();
            match way {
                InList::Group => {}
                InList::Caption => self.part(element, caption_of_list(number), context),
                InList::Beside => self.element(element, context),
                InList::Item => self.item(element, items.is_described, context),
            }
            let own = self.end_apart(outer);
            items.put(way, &own, number);
        }
    }

    /// What `element`, the next to be entered, is in a list.
    fn way_in_list(&self, element: &StructElement, context: &Context<'a>, items: &Items) -> InList {
        let kind = element.standard_type.as_str();
        let class = Class::of(kind, context.sects);
        let is_group = matches!(class, Class::Group | Class::Through | Class::Unknown);
        let is_whole = element.actual_text.is_none();
        if is_group && is_whole && !is_list(kind) && self.plan.holds(self.elements, Holds::ITEMS) {
            InList::Group
        } else if kind == "Caption" {
            InList::Caption
        } else if (is_list(kind) && items.is_open) || class == Class::LeftOut {
            // One in a list and in no item of that is of the item before it.
            InList::Beside
        } else {
            InList::Item
        }
    }

    /// Writes an item, but for its end: `element`, or one that holds that where it is no
    /// item of a list by its type.
    fn item(&mut self, element: &'a StructElement, is_described: bool, context: &Context<'a>) {
        let name = if is_described { "div" } else { "li" };
        if !is_item(&element.standard_type) {
            self.out.push_str(&Tag::new(name).opening());
            let inside = Context {
                depth: context.depth + 1,
                ..context.clone()
            };
            return self.element(element, &inside);
        }
        let entered = self.enter(element, context);
        let (mut open, inside) = self.begin_item(element, &entered, name);
        self.stated_text(&entered, &inside);
        for kid in &element.kids {
            match kid {
                StructKid::Element(own) => match part_of_item(element, own, is_described) {
                    Some(tag) => {
                        self.settle(&mut open);
                        self.part(own, tag, &inside);
                    }
                    None => self.element(own, &inside),
                },
                kid => self.leaf(kid, &inside),
            }
        }
        self.settle(&mut open);
    }

    fn begin_item(
        &mut self,
        element: &'a StructElement,
        entered: &Entered<'a>,
        name: &'static str,
    ) -> (Open, Context<'a>) {
        let mut tag = Tag::new(name);
        let value = element.list.and_then(|list| list.value);
        if let Some(value) = value.filter(|_| name == "li") {
            tag.set("value", &value.to_string());
        }
        let holds = self.plan.holds(entered.at, Holds::BLOCKS);
        let (tag, inside) = self.dressed(element, entered, tag, (Shape::Block, false));
        let inside = Context {
            in_text: !holds,
            is_only: element.kids.len() == 1,
            depth: inside.depth + 1,
            ..inside
        };
        (self.open(&tag, &inside.layout), inside)
    }

    // ---- tables -------------------------------------------------------------------

    /// A table (14.8.4.3.4): its caption, its groups of rows, its rows and its cells,
    /// each with what it heads or is headed by. What stands in it and in no cell of it
    /// is after it.
    fn table(&mut self, element: &'a StructElement, entered: &Entered<'a>) {
        let tag = Tag::new("table");
        let (tag, inside) = self.dressed(element, entered, tag, (Shape::Table, false));
        let inside = Context {
            in_text: false,
            depth: inside.depth + 3,
            ..inside
        };
        let mut rows = Box::<Rows>::default();
        let outer = self.begin_apart();
        self.rows(&element.kids, &inside, &mut rows);
        self.end_group(&mut rows);
        let body = self.end_apart(outer);
        let caption = rows.caption.as_deref().unwrap_or_default();
        let _ = writeln!(self.out, "{}\n{caption}{body}</table>", tag.opening());
        self.out.push_str(&rows.beside);
    }

    /// Writes the kids of a table, or of what groups some of its rows or cells.
    fn rows(&mut self, kids: &'a [StructKid], context: &Context<'a>, rows: &mut Rows) {
        for kid in kids {
            let StructKid::Element(element) = kid else {
                let outer = self.begin_apart();
                self.leaf(kid, context);
                rows.beside.push_str(&self.end_apart(outer));
                continue;
            };
            match self.way_in_table(element, context, rows) {
                InTable::Group => {
                    let entered = self.enter(element, context);
                    self.rows(&element.kids, &entered.inside, rows);
                }
                InTable::Rows(name) => {
                    self.end_group(rows);
                    let inside = self.begin_rows(element, name, context);
                    rows.group = Some(Asked::ByTheDocument);
                    self.rows(&element.kids, &inside, rows);
                    self.end_row(rows);
                    rows.group = None;
                    let _ = writeln!(self.out, "</{name}>");
                }
                InTable::Row => {
                    self.end_row(rows);
                    self.begin_group(rows);
                    let inside = self.begin_rows(element, "tr", context);
                    (rows.row, rows.met_a_row) = (Some(Asked::ByTheDocument), true);
                    self.rows(&element.kids, &inside, rows);
                    rows.row = None;
                    self.out.push_str("</tr>\n");
                }
                InTable::Cell => {
                    self.begin_row(rows);
                    let tag = self.cell(element);
                    self.part(element, tag, context);
                }
                InTable::Caption => {
                    let mut tag = Tag::new("caption");
                    if rows.met_a_row {
                        tag.set("class", "after");
                    }
                    let outer = self.begin_apart();
                    self.part(element, tag, context);
                    rows.caption = Some(self.end_apart(outer));
                }
                InTable::Beside => {
                    let outer = self.begin_apart();
                    self.element(element, context);
                    rows.beside.push_str(&self.end_apart(outer));
                }
            }
        }
    }

    /// What `element`, the next to be entered, is in a table.
    fn way_in_table(&self, element: &StructElement, context: &Context<'a>, rows: &Rows) -> InTable {
        let kind = element.standard_type.as_str();
        let class = Class::of(kind, context.sects);
        let is_group = matches!(
            class,
            Class::Group | Class::Through | Class::Unknown | Class::Rows
        );
        let is_whole = element.actual_text.is_none();
        let may_group = is_whole && rows.group != Some(Asked::ByTheDocument) && rows.row.is_none();
        let may_be_a_row = is_whole && rows.row != Some(Asked::ByTheDocument);
        match kind {
            "THead" if may_group => InTable::Rows("thead"),
            "TBody" if may_group => InTable::Rows("tbody"),
            "TFoot" if may_group => InTable::Rows("tfoot"),
            "TR" if may_be_a_row => InTable::Row,
            "TH" | "TD" => InTable::Cell,
            "Caption" if rows.caption.is_none() => InTable::Caption,
            _ if is_group && is_whole && self.plan.holds(self.elements, Holds::ROWS) => {
                InTable::Group
            }
            _ => InTable::Beside,
        }
    }

    /// Writes the opening of a group of rows or of a row, and says what is walked in it.
    fn begin_rows(
        &mut self,
        element: &'a StructElement,
        name: &'static str,
        context: &Context<'a>,
    ) -> Context<'a> {
        let entered = self.enter(element, context);
        let tag = Tag::new(name);
        let (tag, inside) = self.dressed(element, &entered, tag, (Shape::Rows, false));
        self.out.push_str(&tag.opening());
        if name != "tr" {
            self.out.push('\n');
        }
        inside
    }

    fn begin_group(&mut self, rows: &mut Rows) {
        if rows.group.is_none() {
            rows.group = Some(Asked::ByHtml);
            self.out.push_str("<tbody>\n");
        }
    }

    /// Begins a row that only HTML wants, where a cell is in none.
    fn begin_row(&mut self, rows: &mut Rows) {
        if rows.row.is_none() {
            self.begin_group(rows);
            self.out.push_str("<tr>");
            (rows.row, rows.met_a_row) = (Some(Asked::ByHtml), true);
        }
    }

    /// Ends a row that only HTML wants.
    fn end_row(&mut self, rows: &mut Rows) {
        if rows.row == Some(Asked::ByHtml) {
            rows.row = None;
            self.out.push_str("</tr>\n");
        }
    }

    /// Ends the row and the group of rows that only HTML wants.
    fn end_group(&mut self, rows: &mut Rows) {
        self.end_row(rows);
        if rows.group == Some(Asked::ByHtml) {
            rows.group = None;
            self.out.push_str("</tbody>\n");
        }
    }

    /// The next element to be entered as a cell, with its spans, what it heads and what
    /// heads it (14.8.5.7).
    fn cell(&mut self, element: &StructElement) -> Tag {
        let is_header = element.standard_type == "TH";
        let mut tag = Tag::new(if is_header { "th" } else { "td" });
        let (stated, copies) = self.attributes.with_copies(self.elements);
        let short = stated.and_then(|own| own.text(Key::Short));
        let short = short.filter(|_| is_header);
        if let Some(short) = short.filter(|short| copies.charge(short.len())) {
            tag.set("abbr", short);
        }
        let Some(own) = &element.table else {
            return tag;
        };
        match own.scope.filter(|_| is_header) {
            Some(TableScope::Row) => tag.set("scope", "row"),
            Some(TableScope::Column) => tag.set("scope", "col"),
            // HTML has no word for both, and finds out by where the cell stands.
            Some(TableScope::Both) | None => {}
        }
        // The most that HTML reads of either.
        for (name, span, most) in [
            ("colspan", own.col_span, 1_000),
            ("rowspan", own.row_span, 65_534),
        ] {
            if let Some(span) = span.filter(|span| *span > 1) {
                tag.set(name, &span.min(most).to_string());
            }
        }
        let heads = own.headers.iter().filter_map(|id| self.plan.named.get(id));
        let heads: Vec<String> = heads.map(|at| format!("cell-{at}")).collect();
        if !heads.is_empty() {
            tag.set("headers", &heads.join(" "));
        }
        tag
    }

    // ---- the end --------------------------------------------------------------------

    fn warn(&mut self, warning: AccessibleHtmlWarning) {
        if self.told.insert(warning.clone()) {
            self.warnings.push(warning);
        }
    }

    fn finish(mut self, is_from_the_right: bool) -> AccessibleHtml {
        let mut warnings: Vec<AccessibleHtmlWarning> = Vec::new();
        let read = std::mem::take(&mut self.sheets.warnings);
        warnings.extend(read.into_iter().filter_map(said_of));
        self.sheets.drawn.links.hold(&self.held);
        let links = self.sheets.drawn.links.warnings(|_| true);
        warnings.extend(links.into_iter().filter_map(said_of));
        warnings.append(&mut self.warnings);
        if self.attributes.copies.refused() > 0 {
            warnings.push(AccessibleHtmlWarning::TextLeftOut);
        }
        let most = self
            .options
            .max_picture_bytes
            .min(MAX_ACCESSIBLE_PICTURE_BYTES);
        let mut pictures = self.pictures.written(most);
        let count = pictures.iter().filter(|picture| picture.is_none()).count();
        if count > 0 {
            warnings.push(AccessibleHtmlWarning::PicturesLeftOut { count });
        }

        let mut title = self.document.metadata().title.unwrap_or_default();
        if title.trim().is_empty() {
            title = self.title.unwrap_or_default();
        }
        // The pages that are to be marked and that nothing is written of, by the next one
        // that is: each is marked before that, or at the end.
        let mut bare: BTreeMap<Option<u32>, Vec<u32>> = BTreeMap::new();
        for page in 0..self.pages {
            let is_asked = self.options.page_marks || self.linked.contains(&page);
            if is_asked && !self.marked.contains(&page) {
                let next = self.marked.range(page..).next().copied();
                bare.entry(next).or_default().push(page);
            }
        }
        let labels = self.document.page_labels();

        let bytes: usize = pictures.iter().flatten().map(String::len).sum();
        let mut markup = String::with_capacity(self.out.len() + bytes + 1_024);
        markup.push_str("<!DOCTYPE html>\n");
        let mut root = Tag::new("html");
        if let Some(language) = self.language {
            root.set("lang", language);
        }
        if is_from_the_right {
            root.set("dir", "rtl");
        }
        markup.push_str(&root.opening());
        markup.push_str("\n<head>\n<meta charset=\"utf-8\">\n");
        let _ = write!(
            markup,
            "<meta http-equiv=\"Content-Security-Policy\" content=\"{POLICY}\">\n<title>"
        );
        html_escape(&mut markup, title.trim());
        let _ = write!(
            markup,
            "</title>\n<style>\n{SHEET}</style>\n</head>\n<body>\n"
        );
        let mut rest = self.out.as_str();
        while let Some((before, hole)) = rest.split_once(HOLE) {
            markup.push_str(before);
            let (name, after) = hole.split_once('>').unwrap_or((hole, ""));
            rest = after;
            if let Some(page) = name.strip_prefix('P').and_then(|page| page.parse().ok()) {
                for page in bare.remove(&Some(page)).into_iter().flatten().chain([page]) {
                    page_mark(&mut markup, page, &labels);
                }
            } else if let Some(at) = name
                .strip_prefix('I')
                .and_then(|at| at.parse::<usize>().ok())
            {
                if let Some(image) = self.images.get(at) {
                    let picture = image.picture.and_then(|(at, width, height)| {
                        Some((pictures.get_mut(at)?.take()?, width, height))
                    });
                    image.write(&mut markup, picture);
                }
            }
        }
        markup.push_str(rest);
        for page in bare.into_values().flatten() {
            page_mark(&mut markup, page, &labels);
        }
        markup.push_str("</body>\n</html>\n");
        AccessibleHtml { markup, warnings }
    }
}

impl Image {
    /// Writes it with its `picture`, or in words where it has none.
    fn write(&self, out: &mut String, picture: Option<(String, u32, u32)>) {
        let Some((source, width, height)) = picture else {
            if let Some(alt) = &self.alt {
                let tag = Tag::new("span").with("role", "img").with("aria-label", alt);
                let _ = write!(out, "<span{}{}>", tag.attributes, self.attributes);
                html_escape(out, alt);
                out.push_str("</span>");
            }
            return;
        };
        out.push_str("<img");
        // One that has none is a part of the content that nothing is said of, which is
        // what leaving it out says; an empty one would say that it is none (HTML
        // 4.8.4.4).
        if let Some(alt) = &self.alt {
            out.push_str(" alt=\"");
            html_escape(out, alt);
            out.push('"');
        }
        let _ = write!(
            out,
            " width=\"{width}\" height=\"{height}\"{} src=\"{source}\">",
            self.attributes
        );
    }
}

/// What a text says whose direction is to be told by its letters.
const AUTO: &str = " dir=\"auto\"";

/// Marks the beginning of `page`, by what the document calls it (12.4.2).
fn page_mark(out: &mut String, page: u32, labels: &[String]) {
    let number = u64::from(page) + 1;
    let label = labels.get(page as usize).filter(|label| !label.is_empty());
    let label = label.cloned().unwrap_or_else(|| number.to_string());
    let mark = Tag::new("span")
        .with("id", &format!("page-{number}"))
        .with("role", "doc-pagebreak")
        .with("aria-label", &label);
    let _ = write!(out, "{}</span>", mark.opening());
}

/// The page of the first content that `element` holds.
fn first_page(element: &StructElement, places: &Places) -> Option<u32> {
    element.kids.iter().find_map(|kid| match kid {
        StructKid::Element(inner) => first_page(inner, places),
        StructKid::Content { page, .. } => page.or(places.unpaged()),
        StructKid::Object(_) => places.unpaged(),
    })
}

/// What the reading of the pages warns of, as this does.
fn said_of(warning: ExportWarning) -> Option<AccessibleHtmlWarning> {
    Some(match warning {
        ExportWarning::Untagged { page } => AccessibleHtmlWarning::UntaggedPage { page },
        ExportWarning::Unclaimed {
            page,
            characters,
            images,
        } => AccessibleHtmlWarning::Unclaimed {
            page,
            characters,
            images,
        },
        ExportWarning::LinkGoesNowhere { page, index } => {
            AccessibleHtmlWarning::LinkGoesNowhere { page, index }
        }
        ExportWarning::LinkHoldsNoText { page, index } => {
            AccessibleHtmlWarning::LinkHoldsNothing { page, index }
        }
        ExportWarning::LinksUnread { page } => AccessibleHtmlWarning::LinksUnread { page },
        // Of an inferred order, of a table's grid, of what looks like a formula in no
        // element of one, and of a figure among an export's images: nothing here.
        _ => return None,
    })
}

/// The HTML element that an element of the standard type `kind` is (14.8.4), which
/// `holds` blocks or not and stands on lines of its own where it `is_alone`.
fn tag_of(kind: &str, class: Class, holds: bool, is_alone: bool) -> Tag {
    let either = if is_alone { "div" } else { "span" };
    match (kind, holds) {
        ("Document" | "DocumentFragment" | "Part" | "Div", _) => Tag::new("div"),
        ("Art", _) => Tag::new("article"),
        ("Sect", _) => Tag::new("section"),
        ("Aside", _) => Tag::new("aside"),
        ("BlockQuote", _) | ("Quote", true) => Tag::new("blockquote"),
        ("Index", _) => Tag::new("section").with("role", "doc-index"),
        ("P", false) => Tag::new("p"),
        ("P", true) => Tag::new("div").with("role", "paragraph"),
        ("Title", false) => Tag::of_type("p", kind),
        ("Quote", false) => Tag::new("q"),
        ("Span", false) => Tag::new("span"),
        ("Code", false) => Tag::new("code"),
        ("Em", false) => Tag::new("em"),
        ("Strong", false) => Tag::new("strong"),
        ("Ruby", false) => Tag::new("ruby"),
        ("RT", false) => Tag::new("rt"),
        ("RP", false) => Tag::new("rp"),
        ("Note", _) => Tag::of_type(either, kind).with("role", "note"),
        ("FENote", _) => Tag::of_type(either, kind).with("role", "doc-footnote"),
        _ => match class {
            Class::Heading(level) => heading(kind, level, holds),
            _ => Tag::of_type(either, kind),
        },
    }
}

/// A heading of `level`, or of the one that the name of its type has past the six of
/// HTML (ISO 32000-2 14.8.4.4).
fn heading(kind: &str, level: u8, holds: bool) -> Tag {
    let stated = structure::heading_level(kind.as_bytes()).unwrap_or(level);
    if holds {
        return Tag::new("div")
            .with("role", "heading")
            .with("aria-level", &stated.to_string());
    }
    let tag = Tag::new(match level {
        1 => "h1",
        2 => "h2",
        3 => "h3",
        4 => "h4",
        5 => "h5",
        _ => "h6",
    });
    match stated > 6 {
        true => tag.with("aria-level", &stated.to_string()),
        false => tag,
    }
}

/// Whether an address is written as one that a link goes to: relative, or of a scheme
/// that a reader goes to and does not run. A browser drops control characters and white
/// space from an address before it reads the scheme, so they are none here either.
fn is_followed(address: &str) -> bool {
    let shown: String = address
        .chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .collect();
    let end = shown.find(['/', '?', '#']).unwrap_or(shown.len());
    let Some((scheme, _)) = shown.get(..end).and_then(|own| own.split_once(':')) else {
        return !shown.is_empty();
    };
    ["http", "https", "mailto", "tel", "ftp"]
        .iter()
        .any(|known| scheme.eq_ignore_ascii_case(known))
}
