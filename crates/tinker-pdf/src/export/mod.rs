//! A document's text with its structure, for a reader that uses it again
//! (`docs/design/markdown-export.md`): headings, paragraphs, nested lists,
//! tables with their spans, images and formulas in reading order, each saying
//! where on which page it is drawn, and where each page starts among them.
//!
//! [`Document::export`] reads a tagged document from its structure tree
//! ([`tagged`]), in one walk of the whole tree, so what a page break cuts is
//! one block. A document with no tree, and a page of a tagged one that the tree
//! claims nothing of, is read from what its pages draw ([`inferred`]): their
//! text in the order FT-30 infers, its paragraphs, headings and lists told by how
//! the document sets them ([`classify`]), their ruled tables and their images
//! where they stand, and no running head, running foot or page number.
//!
//! Every block's text is put together one way ([`text`]): a line's characters
//! as the page's text has them, a space wherever they are set apart, one for a
//! line's end — but none between two characters of a script that sets none —
//! and a word a line's end cuts at a hyphen in one piece, with its emphasis and its
//! links round the parts of it that have some ([`marks`], [`links`]).
//!
//! [`Export::markdown`] writes the blocks as CommonMark ([`markdown`]), and
//! [`Export::chunks`] cuts them into pieces of a size, each written so ([`chunks`]).
//!
//! # A document, block by block
//!
//! ```
//! # let markup = r#"<!DOCTYPE html><html lang="en"><body><h1>Rates</h1>
//! # <p>Water is <b>31.20</b>, by <a href="https://a.example/">the board</a>.</p>
//! # <h2>Appeals</h2><ol><li>Write to the office.</li><li>Wait for an answer.</li></ol>
//! # <table><tr><th>Item</th><th>Rate</th></tr><tr><td>Water</td><td>31.20</td></tr></table>
//! # </body></html>"#;
//! # let document = tinker_pdf::Document::open(markup.as_bytes())?;
//! use tinker_pdf::export::{Export, ExportBlock, ExportOptions, Inline};
//!
//! /// What a block says, without how.
//! fn said(content: &[Inline]) -> String {
//!     let part = |one: &Inline| match one {
//!         Inline::Text(text) => text.clone(),
//!         Inline::Emphasis { content, .. } | Inline::Link { content, .. } => said(content),
//!         _ => String::new(),
//!     };
//!     content.iter().map(part).collect()
//! }
//!
//! let export: Export = document.export(&ExportOptions::default());
//! let headings = export.blocks.iter().filter_map(|block| match block {
//!     ExportBlock::Heading { level, content, .. } => Some((*level, said(content))),
//!     _ => None,
//! });
//! let headings: Vec<(u8, String)> = headings.collect();
//! assert_eq!(headings, [(1, "Rates".to_owned()), (2, "Appeals".to_owned())]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! The addresses that its paragraphs lead to:
//!
//! ```
//! # let markup = r#"<!DOCTYPE html><html lang="en"><body><h1>Rates</h1>
//! # <p>Water is <b>31.20</b>, by <a href="https://a.example/">the board</a>.</p>
//! # <h2>Appeals</h2><ol><li>Write to the office.</li><li>Wait for an answer.</li></ol>
//! # <table><tr><th>Item</th><th>Rate</th></tr><tr><td>Water</td><td>31.20</td></tr></table>
//! # </body></html>"#;
//! # let document = tinker_pdf::Document::open(markup.as_bytes())?;
//! use tinker_pdf::export::{ExportBlock, ExportOptions, Inline, LinkTarget};
//!
//! let export = document.export(&ExportOptions::default());
//! let mut found = Vec::new();
//! for block in &export.blocks {
//!     let ExportBlock::Paragraph { content, .. } = block else { continue };
//!     found.extend(content.iter().filter_map(|one| match one {
//!         Inline::Link { target: LinkTarget::Uri(uri), .. } => Some(uri.as_str()),
//!         _ => None,
//!     }));
//! }
//! assert_eq!(found, ["https://a.example/"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! An item of a list is blocks again, and so is a cell of a table:
//!
//! ```
//! # let markup = r#"<!DOCTYPE html><html lang="en"><body><h1>Rates</h1>
//! # <p>Water is <b>31.20</b>, by <a href="https://a.example/">the board</a>.</p>
//! # <h2>Appeals</h2><ol><li>Write to the office.</li><li>Wait for an answer.</li></ol>
//! # <table><tr><th>Item</th><th>Rate</th></tr><tr><td>Water</td><td>31.20</td></tr></table>
//! # </body></html>"#;
//! # let document = tinker_pdf::Document::open(markup.as_bytes())?;
//! use tinker_pdf::export::{ExportBlock, ExportCell, ExportItem, ExportOptions};
//!
//! let export = document.export(&ExportOptions::default());
//! for block in &export.blocks {
//!     match block {
//!         ExportBlock::List { ordered, start, items, .. } => {
//!             let is_full = |item: &ExportItem| !item.blocks.is_empty();
//!             assert_eq!((*ordered, *start, items.len()), (true, 1, 2));
//!             assert!(items.iter().all(is_full));
//!         }
//!         ExportBlock::Table { cells, rows, columns, .. } => {
//!             let heads = cells.iter().filter(|cell: &&ExportCell| cell.header);
//!             assert_eq!((*rows, *columns, heads.count()), (2, 2, 2));
//!         }
//!         _ => {}
//!     }
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Where each block stands, and whether the document says that it is one or
//! this engine took it to be:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.tagged_with(&tinker_pdf::Tag::new(b"H1"), |page| {
//! #         page.text(b"F1", 20.0, 20.0, 150.0, "Rates");
//! #     });
//! # });
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 12.0, 20.0, 170.0, "Water is 31.20 a year.");
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::export::{ExportBox, ExportOptions, ExportWarning, Provenance};
//!
//! // A document whose first page has tags, and whose second one somebody added without any.
//! let export = document.export(&ExportOptions::default());
//! let known = export.blocks.iter().filter_map(|block| block.provenance());
//! let known: Vec<&Provenance> = known.collect();
//! assert_eq!((known[0].inferred(), known[1].inferred()), (false, true));
//! let boxes: Vec<ExportBox> = known[1].boxes();
//! assert_eq!((boxes.len(), boxes[0].page), (1, 1));
//! assert_eq!(export.warnings, [ExportWarning::Untagged { page: 1 }]);
//! assert_eq!(export.warnings[0].page(), 1);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Its pictures are named by where they are on their pages:
//!
//! ```
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
//! # let picture = std::fs::read(path)?;
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # let file = tinker_pdf::PictureFile::read(&picture)?;
//! # builder.add_image(b"Im", &file.picture(0)?.image());
//! # builder.add_page(300.0, 200.0, |page| {
//! #     let tag = tinker_pdf::Tag::new(b"Figure").alt("The seal of the board");
//! #     page.tagged_with(&tag, |page| page.image(b"Im", 20.0, 20.0, 96.0, 64.0));
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::export::{ExportBlock, ExportImage, ExportOptions, ImagePlacement};
//!
//! let export = document.export(&ExportOptions::default());
//! let images = export.blocks.iter().filter_map(|block| match block {
//!     ExportBlock::Image { image, .. } => Some(image),
//!     _ => None,
//! });
//! let images: Vec<&ExportImage> = images.collect();
//! assert_eq!(images[0].alt.as_deref(), Some("The seal of the board"));
//! let place: &ImagePlacement = &images[0].placements[0];
//! let page = document.page(place.page).ok_or("a page")?;
//! assert!(page.images().get(place.image).is_some());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! And its formulas are what they mean, and not how they look:
//!
//! ```
//! # let markup = r#"<!DOCTYPE html><html lang="en"><body>
//! # <p>Half of it is</p><math display="block"><mi>a</mi><mo>=</mo>
//! # <mfrac><mn>1</mn><mn>2</mn></mfrac></math></body></html>"#;
//! # let document = tinker_pdf::Document::open(markup.as_bytes())?;
//! use tinker_pdf::export::{ExportBlock, ExportFormula, ExportOptions};
//!
//! let export = document.export(&ExportOptions::default());
//! let formula = export.blocks.iter().find_map(|block| match block {
//!     ExportBlock::Formula { formula, .. } => Some(formula.as_ref()),
//!     _ => None,
//! });
//! let formula: &ExportFormula = formula.ok_or("a formula")?;
//! assert_eq!((formula.page, formula.zone.display), (0, true));
//! assert!(formula.zone.latex().ok_or("it is read")?.contains(r"a = \frac{1}{2}"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # In one piece, or in many
//!
//! ```
//! # let markup = r#"<!DOCTYPE html><html lang="en"><body><h1>Rates</h1>
//! # <p>Water is <b>31.20</b>, by <a href="https://a.example/">the board</a>.</p>
//! # <h2>Appeals</h2><ol><li>Write to the office.</li><li>Wait for an answer.</li></ol>
//! # <table><tr><th>Item</th><th>Rate</th></tr><tr><td>Water</td><td>31.20</td></tr></table>
//! # </body></html>"#;
//! # let document = tinker_pdf::Document::open(markup.as_bytes())?;
//! use tinker_pdf::export::ExportOptions;
//!
//! let markdown = document.export(&ExportOptions::default()).markdown();
//! assert!(markdown.contains("# Rates\n"));
//! assert!(markdown.contains("Water is **31.20**, by [the board](<https://a.example/>)."));
//! assert!(markdown.contains("1. Write to the office.\n"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Pieces that are no longer than a caller has room for, each with the headings
//! that it is under:
//!
//! ```
//! # let markup = r#"<!DOCTYPE html><html lang="en"><body><h1>Rates</h1>
//! # <p>Water is <b>31.20</b>, by <a href="https://a.example/">the board</a>.</p>
//! # <h2>Appeals</h2><ol><li>Write to the office.</li><li>Wait for an answer.</li></ol>
//! # <table><tr><th>Item</th><th>Rate</th></tr><tr><td>Water</td><td>31.20</td></tr></table>
//! # </body></html>"#;
//! # let document = tinker_pdf::Document::open(markup.as_bytes())?;
//! use tinker_pdf::export::{Chunk, ChunkOptions, Chunks, ExportOptions, CHUNK_FORMAT_VERSION};
//!
//! let export = document.export(&ExportOptions::default());
//! let pieces: Chunks = export.chunks(&ChunkOptions { budget: 60 });
//! let last: &Chunk = pieces.chunks.last().ok_or("there is something in it")?;
//! let above: Vec<&str> = last.headings.iter().map(|one| one.as_ref()).collect();
//! assert_eq!(above, ["Rates", "Appeals"]);
//! assert!(pieces.chunks.iter().all(|one| one.oversize || one.text.chars().count() <= 60));
//! let version = format!("\"version\":{},", CHUNK_FORMAT_VERSION);
//! assert!(pieces.to_json().contains(&version));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::BTreeSet;
use std::ops::Range;

use tinker_pdf_content::Quad;
use tinker_pdf_cos::ObjRef;

use crate::images::{ImagePath, PageImage};
use crate::math::MathZone;
use crate::reading_order::{DeclineReason, InferenceOptions};
use crate::structure;
use crate::tables::{StatedIndex, TableWarning};
use crate::Document;

mod chunks;
pub(crate) mod classify;
mod inferred;
pub(crate) mod links;
mod markdown;
mod marks;
pub(crate) mod tagged;
pub(crate) mod text;

pub use chunks::{Chunk, ChunkOptions, Chunks, CHUNK_FORMAT_VERSION};

/// How [`Document::export`] reads a document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportOptions {
    /// The pages read, from 0: every page where it is `None`, and only those
    /// the document has.
    pub pages: Option<Range<u32>>,
    /// How a page is read where nothing states its structure, and whether that
    /// is every page ([`InferenceOptions::hide_structure`]): what a tagged
    /// document draws, read as one with no tags is.
    pub inference: InferenceOptions,
}

/// A document's text with its structure ([`Document::export`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Export {
    /// The blocks, in reading order.
    pub blocks: Vec<ExportBlock>,
    /// What reading the document had to tolerate, or left out.
    pub warnings: Vec<ExportWarning>,
}

/// One block of an [`Export`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ExportBlock {
    /// A page starts here: the block after this is the first drawn on it. One
    /// for each page read, in no other place; a page no block starts on has
    /// its own just before the next one's.
    PageStart {
        /// The page, from 0.
        page: u32,
    },
    /// A heading.
    Heading {
        /// Its level, 1 to 6, 1 the outermost.
        level: u8,
        /// What it says.
        content: Vec<Inline>,
        /// Where it is drawn.
        provenance: Provenance,
    },
    /// A paragraph, or any other text that is one of its own.
    Paragraph {
        /// What it says.
        content: Vec<Inline>,
        /// Where it is drawn.
        provenance: Provenance,
    },
    /// A list.
    List {
        /// Whether its items are numbered.
        ordered: bool,
        /// The number of a numbered list's first item; 1 for any other's.
        start: i32,
        /// Its items; never empty.
        items: Vec<ExportItem>,
        /// Whether an inference made it, and no structure tree states it.
        inferred: bool,
    },
    /// A table.
    Table {
        /// Its cells, row by row.
        cells: Vec<ExportCell>,
        /// How many rows it has.
        rows: usize,
        /// How many columns.
        columns: usize,
        /// Whether an inference made it, and no structure tree states it.
        inferred: bool,
    },
    /// An image standing alone.
    Image {
        /// The image.
        image: ExportImage,
        /// Where it is drawn.
        provenance: Provenance,
    },
    /// A formula standing alone.
    Formula {
        /// The formula.
        formula: Box<ExportFormula>,
        /// Where it is drawn.
        provenance: Provenance,
    },
}

impl ExportBlock {
    /// Where what it says stands on the pages, and whether that it is what it
    /// is was inferred. `None` for a page's start and for a list or a table,
    /// whose own blocks each have theirs.
    #[must_use]
    pub fn provenance(&self) -> Option<&Provenance> {
        match self {
            ExportBlock::Heading { provenance, .. }
            | ExportBlock::Paragraph { provenance, .. }
            | ExportBlock::Image { provenance, .. }
            | ExportBlock::Formula { provenance, .. } => Some(provenance),
            ExportBlock::PageStart { .. }
            | ExportBlock::List { .. }
            | ExportBlock::Table { .. } => None,
        }
    }
}

/// A part of what a block says.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Inline {
    /// Text, with one space wherever white space sets two words apart and none
    /// at the block's ends.
    Text(String),
    /// An image among the text.
    Image(ExportImage),
    /// A formula among the text.
    Formula(Box<ExportFormula>),
    /// A part of the text that stands out from the rest: marked so by the
    /// structure tree where that marks any, or else drawn in a bold or an italic
    /// face, or as one is. No white space is at its ends, and an emphasis in
    /// another has the marks of both.
    Emphasis {
        /// Whether it is strong, drawn bold.
        strong: bool,
        /// Whether it is emphasised, drawn in italics. One of the two is `true`.
        emphasis: bool,
        /// What it says.
        content: Vec<Inline>,
    },
    /// A part of the text that a link is round, an image alone among them: one an
    /// element of the structure tree holds the link of, or else whatever the page
    /// draws where the link can be followed.
    Link {
        /// Where the link goes.
        target: LinkTarget,
        /// What it is round, with no white space at its ends.
        content: Vec<Inline>,
    },
}

/// Where a link goes ([`Inline::Link`]).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum LinkTarget {
    /// A URI (12.6.4.7) as the document states it, relative where it is stated so. A
    /// byte of it that is of no character is written as `%` and its two digits.
    Uri(String),
    /// A page of the document.
    Page {
        /// The page, from 0, one of those exported or not.
        page: u32,
        /// The destination's name, for a link that states a name and no page
        /// (12.3.2.3).
        named: Option<String>,
    },
    /// Another file (12.6.4.3).
    Remote {
        /// The file, as the link specifies it.
        file: String,
        /// The page of that file, from 0, where the link states one.
        page: Option<u32>,
        /// The name of a destination in it, where the link states that.
        named: Option<String>,
    },
}

/// One item of a [`ExportBlock::List`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExportItem {
    /// Its label as the page draws it, a bullet or a number, where the page's
    /// text holds one.
    pub label: Option<String>,
    /// Its number, where that is not the one after the item before it: the one
    /// stated for it, or the one its label is.
    pub value: Option<i32>,
    /// What it holds, a list nested in it among them.
    pub blocks: Vec<ExportBlock>,
}

/// One cell of a [`ExportBlock::Table`].
#[derive(Clone, Debug, PartialEq)]
pub struct ExportCell {
    /// The row it starts in, from 0.
    pub row: usize,
    /// The column it starts in, from 0.
    pub column: usize,
    /// How many rows it spans.
    pub row_span: usize,
    /// How many columns.
    pub col_span: usize,
    /// Whether it heads a row or a column.
    pub header: bool,
    /// What it holds.
    pub blocks: Vec<ExportBlock>,
}

/// An image a document shows, by where [`crate::Page::images`] lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportImage {
    /// What it shows, in words: the text its `Figure` states for it.
    pub alt: Option<String>,
    /// Where it is among the images its pages draw, one entry for each drawing
    /// of it that its element claims. Empty for a figure that claims no image,
    /// a chart drawn as paths.
    pub placements: Vec<ImagePlacement>,
}

/// One drawing of an image ([`ExportImage::placements`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImagePlacement {
    /// The page, from 0.
    pub page: u32,
    /// Its place among what [`crate::Page::images`] lists of that page.
    pub image: usize,
    /// Which of that image's [`crate::PageImage::placements`].
    pub placement: usize,
}

/// A formula of a page, as [`crate::Page::math`] reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportFormula {
    /// The page, from 0.
    pub page: u32,
    /// The formula: its elements, its MathML and its LaTeX, and whether it is
    /// displayed. Only one with a [`MathZone::tree`] is a formula of an
    /// export; the characters of any other are its text.
    pub zone: MathZone,
}

/// A box on a page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExportBox {
    /// The page, from 0.
    pub page: u32,
    /// The box, in the page's default user space.
    pub quad: Quad,
}

/// Where what a block says is drawn, and who says it is one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Provenance {
    inferred: bool,
    /// The page its first character is on, where one is drawn at all.
    page: Option<u32>,
    drawn: Vec<text::Stretch>,
}

impl Provenance {
    /// Whether an inference made the block, from where and how its characters
    /// are drawn; `false` for one the structure tree states.
    #[must_use]
    pub fn inferred(&self) -> bool {
        self.inferred
    }

    /// The boxes of what it says: one for each line its characters are on, the
    /// smallest along the line that encloses them, and one for each image and
    /// each formula; two on a line where characters of something else stand
    /// between, as they do where text of two directions is cut. In reading
    /// order, and empty for a text stated of nothing drawn.
    #[must_use]
    pub fn boxes(&self) -> Vec<ExportBox> {
        text::boxes(self.drawn.iter())
    }
}

/// What reading a document had to tolerate, or left out (ruling 10).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExportWarning {
    /// The structure tree claims nothing drawn on this page, which draws text
    /// or an image: it is read as a page of a document with no tree is.
    ///
    /// Remedy: have the program that made the document tag the page. Until then
    /// it is read by its look.
    Untagged {
        /// The page, from 0.
        page: u32,
    },
    /// No reading order was inferred for this page, which nothing states one
    /// of: its text is exported in the order its content draws it, all of it as
    /// paragraphs, and no table of it is found.
    OrderDeclined {
        /// The page, from 0.
        page: u32,
        /// Why none was.
        reason: DeclineReason,
    },
    /// The page draws characters or images that are no artifact and that no
    /// structure element claims, on a page the tree claims others of. They are
    /// left out, as [`crate::StructuredText::orphans`] counts them.
    ///
    /// Remedy: have the program that made the document tag what is left out.
    Unclaimed {
        /// The page, from 0.
        page: u32,
        /// How many characters, white space aside.
        characters: usize,
        /// How many drawings of images.
        images: usize,
    },
    /// What reading the tables had to tolerate: one whose stated cells do not
    /// make a grid, exported as they are stated, or whatever
    /// [`crate::Page::inferred_tables`] names of the ruled tables of a page.
    Table {
        /// The page the table starts on, from 0, or the page read.
        page: u32,
        /// What it was.
        warning: TableWarning,
    },
    /// A figure claims no image drawn on its page, a chart drawn as paths: it
    /// is exported as an image with no placement.
    ///
    /// Remedy: none is needed for the text. To have the drawing, render the
    /// part of the page that it is on.
    FigureUnplaced {
        /// The page, from 0.
        page: u32,
    },
    /// What looks like a formula could not be read as one, or is drawn by what
    /// the document says is of several blocks, and is exported as its
    /// characters.
    ///
    /// Remedy: none is needed for the characters. Have the document tag the
    /// formula with its MathML.
    FormulaUnread {
        /// The page, from 0.
        page: u32,
    },
    /// A link is round nothing the export has: the page draws nothing where it can
    /// be followed, or nothing but what is left out.
    ///
    /// Remedy: none is needed for the text: nothing is lost of it.
    LinkHoldsNoText {
        /// The page, from 0.
        page: u32,
        /// Its place among [`crate::Page::links`].
        index: usize,
    },
    /// A link goes nowhere that a [`LinkTarget`] is: it states no destination, or
    /// one the document does not have, or does something other than go to one, as a
    /// script does. What it is round is not marked.
    ///
    /// Remedy: give the link a target with `DocumentEditor::set_link_target`.
    LinkGoesNowhere {
        /// The page, from 0.
        page: u32,
        /// Its place among [`crate::Page::links`].
        index: usize,
    },
    /// A page has more links than are read of one, or more quadrilaterals or more links
    /// on one another than are read for those; or the places they go to take more to say,
    /// for each part of a text that they are round, than an export has room for. What is
    /// left of them marks nothing.
    ///
    /// Remedy: export the page by itself, or take links out that stand over
    /// each other.
    LinksUnread {
        /// The page, from 0.
        page: u32,
    },
}

impl ExportWarning {
    /// The page it is about, from 0.
    #[must_use]
    pub fn page(&self) -> u32 {
        match self {
            ExportWarning::Untagged { page }
            | ExportWarning::OrderDeclined { page, .. }
            | ExportWarning::Unclaimed { page, .. }
            | ExportWarning::Table { page, .. }
            | ExportWarning::FigureUnplaced { page }
            | ExportWarning::FormulaUnread { page }
            | ExportWarning::LinkHoldsNoText { page, .. }
            | ExportWarning::LinkGoesNowhere { page, .. }
            | ExportWarning::LinksUnread { page } => *page,
        }
    }
}

impl Document {
    /// The document's text with its structure, as `options` ask: headings,
    /// paragraphs, lists, tables, images and formulas, in reading order.
    ///
    /// A tagged document is read from its structure tree. What no structure
    /// element claims on a page the tree describes is left out and counted
    /// ([`ExportWarning::Unclaimed`]), and what the page marks as an artifact,
    /// a running head or a page number, is left out.
    ///
    /// One with no structure tree is read from what its pages draw: the text in
    /// the order [`Page::inferred_order`](crate::Page::inferred_order) gives
    /// it, without what recurs from page to page in the margins, the ruled
    /// tables of [`Document::tables`], and the images where they stand. A
    /// heading is told by the size and the weight of its letters beside the
    /// rest of the document's, a list by the marks its items open with, and
    /// where a paragraph starts by how the document sets its others. Each block
    /// says that it was inferred.
    ///
    /// ```
    /// # let markup = r#"<!DOCTYPE html><html lang="en"><body><h1>Rates</h1>
    /// # <p>Water is <b>31.20</b>, by <a href="https://a.example/">the board</a>.</p>
    /// # <h2>Appeals</h2><ol><li>Write to the office.</li><li>Wait for an answer.</li></ol>
    /// # <table><tr><th>Item</th><th>Rate</th></tr><tr><td>Water</td><td>31.20</td></tr></table>
    /// # </body></html>"#;
    /// # let document = tinker_pdf::Document::open(markup.as_bytes())?;
    /// use tinker_pdf::export::{ExportBlock, ExportOptions};
    ///
    /// let mut levels = Vec::new();
    /// for block in document.export(&ExportOptions::default()).blocks {
    ///     if let ExportBlock::Heading { level, .. } = block {
    ///         levels.push(level);
    ///     }
    /// }
    /// assert_eq!(levels, [1, 2]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn export(&self, options: &ExportOptions) -> Export {
        let pages = self.pages_exported(options);
        let hidden = options.inference.hide_structure;
        let tree = if hidden {
            None
        } else {
            structure::bind(&self.inner)
        };
        let mut out = match tree {
            Some(tree) => tagged::read(self, &StatedIndex::of(tree), &pages),
            None => inferred::read(self, std::slice::from_ref(&pages)).whole(),
        };
        out.blocks = with_page_starts(std::mem::take(&mut out.blocks), pages);
        crate::sort::by_key(&mut out.warnings, |warning| warning.page());
        out
    }

    /// The pages of the document that `options` asks for.
    fn pages_exported(&self, options: &ExportOptions) -> Range<u32> {
        let all = 0..self.page_count();
        match &options.pages {
            None => all,
            Some(asked) => asked.start.min(all.end)..asked.end.min(all.end),
        }
    }
}

/// One drawing of an image that a page's content makes.
struct Picture {
    at: ImagePlacement,
    /// What carries the unit square to where it is drawn (8.9.5.2).
    matrix: [f64; 6],
    /// The marked content it is drawn in ([`PageImage::sequences`]).
    sequence: Option<(u64, u32)>,
    /// The image XObject.
    reference: Option<ObjRef>,
    /// Whether the cell of a pattern draws it, over and over where the pattern
    /// paints (8.7.3), and not the content itself.
    cell: bool,
}

/// The drawings of the images `listed`, which are the page `page`'s, that its
/// content makes and shows: none of an artifact's, none a layer hides or a
/// glyph is drawn with, and neither a soft mask's nor an annotation's.
fn pictures(page: u32, listed: &[PageImage]) -> Vec<Picture> {
    let mut out = Vec::new();
    for (image, entry) in listed.iter().enumerate() {
        let of = |placement: usize| {
            let path = entry.paths.get(placement)?;
            let artifact = entry.artifacts.get(placement).copied();
            let shown = entry.shown.get(placement).copied() == Some(true);
            let cell = matches!(path, ImagePath::TilingCell { .. });
            let drawn = cell || matches!(path, ImagePath::Content);
            (drawn && shown && artifact == Some(false)).then_some(Picture {
                at: ImagePlacement {
                    page,
                    image,
                    placement,
                },
                matrix: *entry.placements.get(placement)?,
                sequence: entry.sequences.get(placement).copied().flatten(),
                reference: entry.reference,
                cell,
            })
        };
        out.extend((0..entry.placements.len()).filter_map(of));
    }
    out
}

/// Gives each of `items` its number of `numbers`, where that is not the one after
/// the item's before it, and gives the first's.
fn number_items(items: &mut [ExportItem], numbers: &[i32]) -> i32 {
    let start = numbers.first().copied().unwrap_or(1);
    let mut next = start;
    for (item, own) in items.iter_mut().zip(numbers) {
        item.value = (*own != next).then_some(*own);
        next = own.saturating_add(1);
    }
    start
}

/// The page a block's first character, image or formula is on.
fn first_page(block: &ExportBlock) -> Option<u32> {
    match block {
        ExportBlock::PageStart { page } => Some(*page),
        ExportBlock::Heading { provenance, .. }
        | ExportBlock::Paragraph { provenance, .. }
        | ExportBlock::Image { provenance, .. }
        | ExportBlock::Formula { provenance, .. } => provenance.page,
        ExportBlock::List { items, .. } => items
            .iter()
            .flat_map(|item| &item.blocks)
            .find_map(first_page),
        ExportBlock::Table { cells, .. } => cells
            .iter()
            .flat_map(|cell| &cell.blocks)
            .find_map(first_page),
    }
}

/// `blocks` with a [`ExportBlock::PageStart`] for each of `pages`: before the
/// first block that starts on it, as far out as that is its first, and for a
/// page none starts on, before the next page's.
fn with_page_starts(blocks: Vec<ExportBlock>, pages: Range<u32>) -> Vec<ExportBlock> {
    let mut starts = BTreeSet::new();
    fn walk(blocks: &[ExportBlock], starts: &mut BTreeSet<u32>) {
        for block in blocks {
            match block {
                ExportBlock::List { items, .. } => {
                    items.iter().for_each(|item| walk(&item.blocks, starts));
                }
                ExportBlock::Table { cells, .. } => {
                    cells.iter().for_each(|cell| walk(&cell.blocks, starts));
                }
                other => starts.extend(first_page(other)),
            }
        }
    }
    walk(&blocks, &mut starts);
    let mut starting = PageStarts {
        left: pages.clone().collect(),
        starts,
    };
    let mut out = starting.put_in(blocks);
    out.extend(
        starting
            .left
            .into_iter()
            .map(|page| ExportBlock::PageStart { page }),
    );
    out
}

/// The page starts [`with_page_starts`] has yet to put in.
struct PageStarts {
    left: BTreeSet<u32>,
    /// The pages some block starts on.
    starts: BTreeSet<u32>,
}

impl PageStarts {
    fn put_in(&mut self, blocks: Vec<ExportBlock>) -> Vec<ExportBlock> {
        let mut out = Vec::with_capacity(blocks.len());
        for mut block in blocks {
            if let Some(page) = first_page(&block).filter(|page| self.left.remove(page)) {
                // The pages just before it that no block starts on.
                let bare = self.left.range(..page).rev();
                let mut bare: Vec<u32> = bare
                    .take_while(|before| !self.starts.contains(before))
                    .copied()
                    .collect();
                bare.reverse();
                for page in &bare {
                    self.left.remove(page);
                }
                bare.push(page);
                out.extend(bare.into_iter().map(|page| ExportBlock::PageStart { page }));
            }
            match &mut block {
                ExportBlock::List { items, .. } => {
                    for item in items {
                        item.blocks = self.put_in(std::mem::take(&mut item.blocks));
                    }
                }
                ExportBlock::Table { cells, .. } => {
                    for cell in cells {
                        cell.blocks = self.put_in(std::mem::take(&mut cell.blocks));
                    }
                }
                _ => {}
            }
            out.push(block);
        }
        out
    }
}
