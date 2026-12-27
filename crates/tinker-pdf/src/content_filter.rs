//! A filter over the operators of a page's content
//! (`docs/design/page-objects.md`, "The filter"; ROADMAP row ED-04).
//!
//! Feature documentation: `docs/features/editing.md`.
//!
//! A [`ContentFilter`] is handed each operator of a content stream with its
//! operands, in the order they are written, and says what stands in its place;
//! an operator it says nothing of stays as the bytes it was written in. [`page`]
//! runs one over a page of a [`DocumentEditor`] and writes back the streams
//! that change, and a [`Pass`] does it for many pages, or for a stream that is
//! no page's own.
//!
//! The filter runs on the pipeline [`crate::redact`] cuts a page with. Where
//! [`crate::page_objects`] says what a page draws and edits that, this says how
//! it is written: what an operator means is the filter's to know.
//!
//! ```
//! use tinker_pdf::content_filter::{self, ContentEdits, ContentFilter, ContentOperation, Token};
//! use tinker_pdf::{Document, DocumentBuilder};
//!
//! /// Draws every line at least a point wide on the page.
//! struct NoHairlines;
//!
//! impl ContentFilter for NoHairlines {
//!     fn operation(&mut self, operation: &ContentOperation<'_>, edits: &mut ContentEdits<'_>) {
//!         let (b"w", [Token::Number(width)]) = (operation.operator(), operation.operands()) else {
//!             return;
//!         };
//!         let scale = operation.state().map_or(1.0, |state| state.matrix()[0].abs());
//!         if width * scale < 1.0 {
//!             edits.write(&[Token::Number(1.0 / scale)], b"w");
//!         }
//!     }
//! }
//!
//! let mut builder = DocumentBuilder::new();
//! builder.add_page(200.0, 100.0, |page| {
//!     page.raw(b"2 0 0 2 0 0 cm 0.1 w 0 0 m 9 9 l S 3 w 9 0 l S");
//! });
//! let document = Document::open(builder.finish())?;
//! let mut editor = document.editor();
//! content_filter::page(&mut editor, 0, &mut NoHairlines)?;
//! let page = editor.page_ref(0).expect("the page");
//! let content = editor.stream_bytes(editor.page_contents(page)[0]).expect("its content");
//! assert!(content.starts_with(b"2 0 0 2 0 0 cm\n0.5 w\n 0 0 m 9 9 l S 3 w"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use tinker_pdf_content::filter::{self, Edits, Filter, Operations};
use tinker_pdf_content::splice::SpliceError;
use tinker_pdf_content::{interpret, interpret_counted, Device, GraphicsState, Matrix, Operation};
use tinker_pdf_cos::edit::Entered;
use tinker_pdf_cos::pages::{self as cos_pages, Contents};
use tinker_pdf_cos::{CosDocument, Dict, Name, ObjRef, Object, OpenError, Resolve, StreamData};
use tinker_pdf_crypto::sha2::sha256;

/// What stands for one operator in the content being made
/// ([`ContentEdits::place`]): re-exported so a caller can name what it is handed
/// (ruling 11).
pub use tinker_pdf_content::filter::Place;
/// An operand of an operator, or a bracket of one (7.8.2): re-exported so a
/// caller can name what it is handed, and write one (ruling 11).
pub use tinker_pdf_content::Token;

pub use crate::page_objects::{Applied, TextRenderMode};

use crate::page_objects::scope::spelled;
use crate::page_objects::write::{
    is_drawn_too, named_streams, naming, put_part, Copies, PartsWritten,
};
use crate::redact::plain_stream_dict;
use crate::resources::{Operation as Reading, PageResources};
use crate::stats::Work;
use crate::vector::{self, LineState, Paint};
use crate::{BlendMode, DocumentEditor};

mod borrowers;
mod bounds;
mod drawn;
mod glyphs;
mod marks;
mod objects;
mod parts;
mod paths;

pub use drawn::MAX_DRAWN_BYTES;
pub use parts::{filter_parts, ContentEdit, ContentStep, FilteredPart, StepState};

pub(crate) use bounds::{bounds_of, corners, inverse, is_bounded, meet, union, Bounds, EVERYWHERE};
pub(crate) use drawn::{
    without, ByThemselves, CameOut, CameTo, Drawn, DrawnFilter, How, Mark, Marked, Running,
    MAX_OPEN_SAVES,
};
pub(crate) use glyphs::Flat;
pub(crate) use marks::{unknown_box, Through};
pub(crate) use objects::{Another, Objects, Part};
pub(crate) use paths::{constructs, ends_path, paints_path, takes_numbers, Moved};

/// What rewrites content, an operator at a time ([`page`]).
///
/// Every operator of a stream is handed over once, in order, an inline image
/// (8.9.7) as the one operator `BI`; and the stream's end last, as an operation
/// with no operator, where something may be written after all the others.
pub trait ContentFilter {
    /// Whether [`ContentOperation::state`] is asked. Asked once, as a stream is
    /// begun.
    ///
    /// The default has the content interpreted for it. A filter that answers
    /// `false` has it read as it is written and nothing more, which costs a
    /// fraction of that and needs none of the page's resources.
    fn reads_state(&self) -> bool {
        true
    }

    /// Says with `edits` what stands in the place of `operation`. Where it says
    /// nothing the operation stays as it is written.
    fn operation(&mut self, operation: &ContentOperation<'_>, edits: &mut ContentEdits<'_>);
}

/// An operator of a content stream and its operands, as they are written.
///
/// How much of a page's content is remarks, which nobody sees:
///
/// ```
/// use tinker_pdf::content_filter::{self, ContentEdits, ContentFilter, ContentOperation};
/// # use tinker_pdf::{Document, DocumentBuilder};
///
/// struct Remarks(usize);
///
/// impl ContentFilter for Remarks {
///     fn reads_state(&self) -> bool {
///         false // It asks for none, and is run faster.
///     }
///
///     fn operation(&mut self, operation: &ContentOperation<'_>, _: &mut ContentEdits<'_>) {
///         assert!(operation.is_complete());
///         let is_a_remark = |line: &&[u8]| line.starts_with(b"%");
///         let lines = operation.written().split(|&byte| byte == b'\n');
///         self.0 += lines.filter(is_a_remark).map(<[u8]>::len).sum::<usize>();
///     }
/// }
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.raw(b"% a sail\n0 0 9 9 re\nf\n% the sea\n9 0 9 9 re f")
/// # });
/// let mut editor = Document::open(builder.finish())?.editor();
/// let mut remarks = Remarks(0);
/// content_filter::page(&mut editor, 0, &mut remarks)?;
/// assert_eq!((remarks.0, editor.is_dirty()), (17, false));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug)]
pub struct ContentOperation<'a> {
    operation: &'a Operation<'a>,
    state: Option<&'a GraphicsState>,
}

impl<'a> ContentOperation<'a> {
    /// The operator, `BI` for an inline image. Empty at the stream's end.
    #[must_use]
    pub fn operator(&self) -> &'a [u8] {
        self.operation.operator
    }

    /// Its operands, in order; at the stream's end those left over, which belong
    /// to no operator.
    #[must_use]
    pub fn operands(&self) -> &'a [Token] {
        self.operation.operands
    }

    /// The bytes it is written in, with the white space and the comments before
    /// it, through its operator or an inline image's `EI`.
    #[must_use]
    pub fn written(&self) -> &'a [u8] {
        self.operation.written
    }

    /// Whether it is read whole: false where it has more operands than the
    /// interpreter keeps of one, the last of which these are, and for an inline
    /// image the stream ends inside.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.operation.complete
    }

    /// The graphics state it is about to change or draw with; `None` for a
    /// filter that does not ask ([`ContentFilter::reads_state`]).
    #[must_use]
    pub fn state(&self) -> Option<ContentState<'a>> {
        let operation = self.operation;
        self.state.map(|state| ContentState { operation, state })
    }
}

/// The graphics state before an operator (8.4, 9.3).
///
/// How each text of a page is set, for whoever is to set more like it:
///
/// ```
/// use tinker_pdf::content_filter::{self, ContentEdits, ContentFilter, ContentOperation};
/// # use tinker_pdf::{Document, DocumentBuilder};
///
/// struct Settings(Vec<String>);
///
/// impl ContentFilter for Settings {
///     fn operation(&mut self, operation: &ContentOperation<'_>, _: &mut ContentEdits<'_>) {
///         let (b"Tj", Some(state)) = (operation.operator(), operation.state()) else { return };
///         let font = String::from_utf8_lossy(state.font().unwrap_or(b"none"));
///         let spaced = (state.char_spacing(), state.word_spacing());
///         self.0.push(format!("{font} at {} on {}", state.font_size(), state.leading()));
///         self.0.push(format!(
///             "{spaced:?}, {} wide, {} up",
///             state.horizontal_scale(),
///             state.rise()
///         ));
///     }
/// }
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.raw(b"BT /F 12 Tf 14 TL 1 Tc 2 Tw 80 Tz 3 Ts 20 40 Td (Tides) Tj ET");
/// # });
/// let mut editor = Document::open(builder.finish())?.editor();
/// let mut settings = Settings(Vec::new());
/// content_filter::page(&mut editor, 0, &mut settings)?;
/// assert_eq!(settings.0, ["F at 12 on 14", "(1.0, 2.0), 0.8 wide, 3 up"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// Where each line of text begins on the page, and which of them nobody sees:
///
/// ```
/// use tinker_pdf::content_filter::TextRenderMode;
/// use tinker_pdf::content_filter::{self, ContentEdits, ContentFilter, ContentOperation};
/// # use tinker_pdf::{Document, DocumentBuilder};
///
/// struct Lines(Vec<(f64, bool)>);
///
/// impl ContentFilter for Lines {
///     fn operation(&mut self, operation: &ContentOperation<'_>, _: &mut ContentEdits<'_>) {
///         let (b"Tj", Some(state)) = (operation.operator(), operation.state()) else { return };
///         // The pen has not left the start of its line yet.
///         if state.text_matrix() == state.line_matrix() {
///             let y = state.matrix()[5] + state.line_matrix()[5];
///             self.0.push((y, state.render_mode() == TextRenderMode::Invisible));
///         }
///     }
/// }
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.raw(b"BT /F 12 Tf 20 60 Td (High) Tj ( water) Tj 0 -20 Td 3 Tr (04:12) Tj ET");
/// # });
/// let mut editor = Document::open(builder.finish())?.editor();
/// let mut lines = Lines(Vec::new());
/// content_filter::page(&mut editor, 0, &mut lines)?;
/// assert_eq!(lines.0, [(60.0, false), (40.0, true)]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// Whether a page asks more of a printer than one ink, laid on in lines that it can draw:
///
/// ```
/// use tinker_pdf::content_filter::{self, ContentEdits, ContentFilter, ContentOperation};
/// # use tinker_pdf::{BlendMode, Document, DocumentBuilder};
///
/// #[derive(Default)]
/// struct Asks {
///     colour: bool,
///     transparency: bool,
///     thin: bool,
/// }
///
/// impl ContentFilter for Asks {
///     fn operation(&mut self, operation: &ContentOperation<'_>, _: &mut ContentEdits<'_>) {
///         let (b"S" | b"f", Some(state)) = (operation.operator(), operation.state()) else {
///             return;
///         };
///         let is_grey = |light: [u8; 3]| light[0] == light[1] && light[1] == light[2];
///         self.colour |= !is_grey(state.fill().light) || !is_grey(state.stroke().light);
///         self.transparency |= state.blend() != BlendMode::Normal || state.is_soft_masked();
///         self.thin |= operation.operator() == b"S" && state.line().width < 0.25;
///     }
/// }
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.raw(b"0.2 0.3 0.6 rg 0 0 9 9 re f 1 w 0 0 m 9 9 l S")
/// # });
/// let mut editor = Document::open(builder.finish())?.editor();
/// let mut asks = Asks::default();
/// content_filter::page(&mut editor, 0, &mut asks)?;
/// assert!(asks.colour && !asks.transparency && !asks.thin);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug)]
pub struct ContentState<'a> {
    operation: &'a Operation<'a>,
    state: &'a GraphicsState,
}

fn array(m: &Matrix) -> [f64; 6] {
    [m.a, m.b, m.c, m.d, m.e, m.f]
}

impl<'a> ContentState<'a> {
    /// The current transformation matrix, to the page's default user space
    /// (8.3.2).
    #[must_use]
    pub fn matrix(&self) -> [f64; 6] {
        array(&self.state.ctm)
    }

    /// What a fill paints with.
    #[must_use]
    pub fn fill(&self) -> Paint {
        vector::fill_paint(self.state)
    }

    /// What a stroke paints with.
    #[must_use]
    pub fn stroke(&self) -> Paint {
        vector::stroke_paint(self.state)
    }

    /// A stroke's line (8.4.3).
    #[must_use]
    pub fn line(&self) -> LineState {
        vector::line_state(self.state)
    }

    /// The blend mode (11.3.5).
    #[must_use]
    pub fn blend(&self) -> BlendMode {
        vector::blend(self.state.blend)
    }

    /// Whether a soft mask is in force (11.6.5.2).
    #[must_use]
    pub fn is_soft_masked(&self) -> bool {
        self.state.soft_masked
    }

    /// The text font's resource name; `None` before any is selected, and for one
    /// a graphics state selects by reference that the resources do not name.
    #[must_use]
    pub fn font(&self) -> Option<&'a [u8]> {
        let name = self.state.text.font.as_deref();
        name.filter(|name| crate::fonts::reserved_reference(name).is_none())
    }

    /// `Tf`'s size.
    #[must_use]
    pub fn font_size(&self) -> f64 {
        self.state.text.size
    }

    /// `Tc`.
    #[must_use]
    pub fn char_spacing(&self) -> f64 {
        self.state.text.char_spacing
    }

    /// `Tw`.
    #[must_use]
    pub fn word_spacing(&self) -> f64 {
        self.state.text.word_spacing
    }

    /// `Tz`, as a fraction: 1 for the 100 of the operator.
    #[must_use]
    pub fn horizontal_scale(&self) -> f64 {
        self.state.text.horizontal_scale
    }

    /// `TL`.
    #[must_use]
    pub fn leading(&self) -> f64 {
        self.state.text.leading
    }

    /// `Ts`.
    #[must_use]
    pub fn rise(&self) -> f64 {
        self.state.text.rise
    }

    /// `Tr`.
    #[must_use]
    pub fn render_mode(&self) -> TextRenderMode {
        self.state.text.render_mode
    }

    /// The text matrix (9.4.2).
    #[must_use]
    pub fn text_matrix(&self) -> [f64; 6] {
        array(&self.operation.text_matrix)
    }

    /// The text line matrix.
    #[must_use]
    pub fn line_matrix(&self) -> [f64; 6] {
        array(&self.operation.line_matrix)
    }
}

/// What a [`ContentFilter`] makes of the operator it is handed.
///
/// The operator stays as it is written until something is said of it.
/// [`ContentEdits::write`] writes another in its place, as often as it is called
/// and in that order; [`ContentEdits::keep`] has the operator itself stand among
/// those, after what was written before the call; and [`ContentEdits::remove`]
/// has it go with nothing in its place.
///
/// The page numbers that a program printed, taken off a page by the marks round them, so that
/// there is room for others:
///
/// ```
/// use tinker_pdf::content_filter::{self, ContentEdits, ContentFilter, ContentOperation, Token};
/// # use tinker_pdf::{Document, DocumentBuilder};
///
/// struct NoPageNumber {
///     is_in_one: bool,
/// }
///
/// impl ContentFilter for NoPageNumber {
///     fn operation(&mut self, operation: &ContentOperation<'_>, edits: &mut ContentEdits<'_>) {
///         let is_marked = operation.operands().contains(&Token::Name(b"Pagination".to_vec()));
///         self.is_in_one |= operation.operator() == b"BDC" && is_marked;
///         if self.is_in_one {
///             edits.remove();
///             self.is_in_one = operation.operator() != b"EMC";
///         }
///     }
/// }
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.raw(b"0 0 9 9 re f /Artifact << /Type /Pagination >> BDC");
/// #     page.text(b"F", 9.0, 96.0, 10.0, "17");
/// #     page.raw(b"EMC 1 w");
/// # });
/// # let document = Document::open(builder.finish())?;
/// let mut editor = document.editor();
/// content_filter::page(&mut editor, 0, &mut NoPageNumber { is_in_one: false })?;
/// let page = editor.page_ref(0).ok_or("no page")?;
/// let content = editor.stream_bytes(editor.page_contents(page)[0]).ok_or("it has none")?;
/// let words: Vec<_> = content.split(|byte| byte.is_ascii_whitespace()).collect();
/// assert_eq!(words.concat(), b"0099ref1w");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// Each picture of a page in a frame, drawn in one colour that is set once and before all else:
///
/// ```
/// use tinker_pdf::content_filter::{self, ContentEdits, ContentFilter, ContentOperation, Token};
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData};
///
/// struct Frames {
///     are_any: bool,
/// }
///
/// impl ContentFilter for Frames {
///     fn operation(&mut self, operation: &ContentOperation<'_>, edits: &mut ContentEdits<'_>) {
///         if operation.operator() == b"Do" {
///             edits.keep(); // The picture, and then the frame over its edge.
///             edits.write_bytes(b"0.02 w 0 0 1 1 re S");
///             if !std::mem::replace(&mut self.are_any, true) {
///                 edits.write_first(&[0.2, 0.3, 0.6].map(Token::Number), b"RG");
///             }
///         }
///     }
/// }
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"Im", &ImageData::Gray8 { width: 1, height: 1, data: &[90] });
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 60.0));
/// # let document = Document::open(builder.finish())?;
/// let mut editor = document.editor();
/// content_filter::page(&mut editor, 0, &mut Frames { are_any: false })?;
/// let page = editor.page_ref(0).ok_or("no page")?;
/// let content = editor.stream_bytes(editor.page_contents(page)[0]).ok_or("it has none")?;
/// let content = String::from_utf8(content)?;
/// assert!(content.starts_with("0.2 0.3 0.6 RG"));
/// assert!(content.contains("0.02 w 0 0 1 1 re S"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// A path that nothing paints, which shows only when it ends, taken out from its beginning:
///
/// ```
/// use tinker_pdf::content_filter::{self, ContentEdits, ContentFilter, ContentOperation, Place};
/// # use tinker_pdf::{Document, DocumentBuilder};
///
/// #[derive(Default)]
/// struct NoIdlePaths(Vec<Place>);
///
/// impl ContentFilter for NoIdlePaths {
///     fn operation(&mut self, operation: &ContentOperation<'_>, edits: &mut ContentEdits<'_>) {
///         match operation.operator() {
///             b"m" | b"l" | b"c" | b"re" | b"h" => self.0.push(edits.place()),
///             b"n" => {
///                 edits.remove();
///                 self.0.drain(..).for_each(|place| edits.take_back(place));
///             }
///             _ => self.0.clear(),
///         }
///     }
/// }
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 9 9 re f 5 5 m 7 7 l n 1 w"));
/// # let document = Document::open(builder.finish())?;
/// let mut editor = document.editor();
/// content_filter::page(&mut editor, 0, &mut NoIdlePaths::default())?;
/// let page = editor.page_ref(0).ok_or("no page")?;
/// let content = editor.stream_bytes(editor.page_contents(page)[0]).ok_or("it has none")?;
/// let words: Vec<_> = content.split(|byte| byte.is_ascii_whitespace()).collect();
/// assert_eq!(words.concat(), b"0099ref1w");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct ContentEdits<'e>(&'e mut Edits);

impl ContentEdits<'_> {
    /// Has the operator go. What is written in its place stands.
    pub fn remove(&mut self) {
        self.0.remove();
    }

    /// Has the operator stand as it is written, after what was written in its
    /// place so far and before what is written next.
    pub fn keep(&mut self) {
        self.0.keep();
    }

    /// Writes an operator after `operands` in the place of the one at hand,
    /// after what was written there before. Numbers are written so that they
    /// read back as they are, and names and strings escaped as they need.
    pub fn write(&mut self, operands: &[Token], operator: &[u8]) {
        self.0.write(operands, operator);
    }

    /// Writes `content`, whole operators, in the place of the one at hand, after
    /// what was written there before. The filter answers for its being content.
    pub fn write_bytes(&mut self, content: &[u8]) {
        self.0.write_bytes(content);
    }

    /// Writes an operator before the first of the stream, after what was written
    /// there before: what a filter knows only later that the content needs.
    pub fn write_first(&mut self, operands: &[Token], operator: &[u8]) {
        self.0.write_first(operands, operator);
    }

    /// What stands for the operator at hand, as it does now.
    #[must_use]
    pub fn place(&self) -> Place {
        self.0.place()
    }

    /// Takes out what stood for an operator when [`ContentEdits::place`] was
    /// asked: that an operator is not wanted often shows only from what follows
    /// it, as a path's do from the one that paints it.
    pub fn take_back(&mut self, place: Place) {
        self.0.take_back(place);
    }
}

/// Why content was not filtered. Nothing of it was written.
///
/// Pages that somebody asked for by number, and what is wrong with the last of them:
///
/// ```
/// use tinker_pdf::content_filter::{ContentEdits, ContentFilter, ContentOperation};
/// use tinker_pdf::content_filter::{FilterError, Pass};
/// # use tinker_pdf::{Document, DocumentBuilder};
///
/// struct Nothing;
///
/// impl ContentFilter for Nothing {
///     fn operation(&mut self, _: &ContentOperation<'_>, _: &mut ContentEdits<'_>) {}
/// }
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// let mut editor = Document::open(builder.finish())?.editor();
/// let mut pass = Pass::new(&mut editor);
/// assert!(pass.page(0, &mut Nothing)?.written.is_empty());
/// let refused = pass.page(1, &mut Nothing);
/// assert_eq!(refused, Err(FilterError::NoSuchPage { page: 1, pages: 1 }));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FilterError {
    /// The document has no such page.
    ///
    /// Remedy: name a page that the document has. Pages count from 0.
    NoSuchPage {
        /// The page asked for.
        page: u32,
        /// How many there are.
        pages: u32,
    },
    /// The document has no stream there that decodes.
    ///
    /// Remedy: name a stream that the document has. `tpdf objects` lists them.
    NoSuchStream {
        /// The object asked for.
        stream: ObjRef,
    },
    /// The editor's document could not be read back with its edits, which a
    /// filter that asks for the graphics state needs.
    Unreadable(OpenError),
    /// The filter writes more than 64 MiB beyond what it takes the place of
    /// ([`tinker_pdf_content::splice::MAX_REPLACED_BYTES`]), or more than
    /// [`MAX_DRAWN_BYTES`] with what the [`Pass`] wrote before. Or a rewriting of the whole
    /// document would have more than that to copy before it begins, or more than as much
    /// again for what stays as it was to draw what it drew.
    ///
    /// Remedy: have the filter write less, or filter fewer pages at a time.
    TooLarge {
        /// How many bytes that is.
        bytes: usize,
    },
    /// The filter changes one stream in more places than are told apart
    /// ([`tinker_pdf_content::filter::MAX_PLACES`]).
    ///
    /// Remedy: have the filter change fewer places in one stream, or go over it
    /// twice.
    TooMany,
    /// What is to be kept of the pages, or taken out of them, has no area.
    ///
    /// Remedy: give an area that has some.
    NoArea,
}

impl fmt::Display for FilterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FilterError::NoSuchPage { page, pages } => {
                write!(f, "there is no page {page}: the document has {pages}")
            }
            FilterError::NoSuchStream { stream } => {
                write!(f, "object {} is no stream that decodes", stream.num)
            }
            FilterError::Unreadable(why) => {
                write!(f, "the edited document does not read back: {why}")
            }
            FilterError::TooLarge { bytes } => {
                write!(f, "the filter adds {bytes} bytes, more than it may")
            }
            FilterError::TooMany => {
                f.write_str("the filter changes a stream in more places than it may")
            }
            FilterError::NoArea => f.write_str("the part of the pages that is meant has no area"),
        }
    }
}

impl std::error::Error for FilterError {}

/// Runs `filter` over the content of page `index` and writes back the streams
/// of it that change.
///
/// What is filtered is the page's own content: what its forms, its patterns, its
/// glyph procedures and its annotations draw stays as it is, and is reached with
/// [`Pass::stream`].
///
/// **What is written is what changed.** A filter that leaves every operator as
/// it is writes nothing, and leaves an untouched editor untouched. Of the
/// streams `/Contents` names each one whose bytes come out as they were is left
/// alone, and one that another page draws too is copied for this page.
///
/// For several pages take a [`Pass`], which reads what they share once.
///
/// # Errors
///
/// [`FilterError::NoSuchPage`] past the last page, [`FilterError::TooLarge`]
/// where the filter adds more than it may, [`FilterError::TooMany`] where it changes a
/// stream in more places, and [`FilterError::Unreadable`] where
/// it asks for a state and the editor's document does not read back.
pub fn page(
    editor: &mut DocumentEditor,
    index: u32,
    filter: &mut dyn ContentFilter,
) -> Result<Applied, FilterError> {
    let _entry = editor.enter("content_filter::page");
    Pass::new(editor).page(index, filter)
}

/// Filters run over the content of one document, a page or a stream at a time.
///
/// It holds the editor, so nothing else changes the document while it lasts;
/// what it has to know of the whole document — which streams several pages draw,
/// the document as the editor has it — it reads once.
///
/// It writes [`MAX_DRAWN_BYTES`] in all: a page or a stream past that is refused as
/// [`FilterError::TooLarge`] and stays as it was.
///
/// Black in the place of every grey, on all the pages and in the head that they share:
///
/// ```
/// use tinker_pdf::content_filter::{ContentEdits, ContentFilter, ContentOperation, Pass, Token};
/// # use tinker_pdf::{Document, DocumentBuilder, FormXObject, Object};
///
/// struct Black;
///
/// impl ContentFilter for Black {
///     fn operation(&mut self, operation: &ContentOperation<'_>, edits: &mut ContentEdits<'_>) {
///         if operation.operator() == b"g" && operation.operands() != [Token::Number(0.0)] {
///             edits.write(&[Token::Number(0.0)], b"g");
///         }
///     }
/// }
///
/// # let mut builder = DocumentBuilder::new();
/// # let head = FormXObject {
/// #     bbox: [0.0, 80.0, 200.0, 100.0],
/// #     matrix: None,
/// #     group: None,
/// #     content: b"0.5 g 0 80 200 20 re f",
/// # };
/// # builder.add_form(b"Head", &head);
/// # for _ in 0..2 {
/// #     builder.add_page(200.0, 100.0, |page| {
/// #         page.raw(b"0.5 g 20 20 60 40 re f");
/// #         page.form(b"Head");
/// #     });
/// # }
/// # let document = Document::open(builder.finish())?;
/// let mut editor = document.editor();
/// let Object::Ref(head) = editor.entry_at("/Root/Pages/Kids/0/Resources/XObject/Head")? else {
///     return Err("the pages have no such head".into());
/// };
/// let mut pass = Pass::new(&mut editor);
/// for page in 0..document.page_count() {
///     pass.page(page, &mut Black)?;
/// }
/// assert_eq!(pass.stream(head, &mut Black)?.written, [head], "once, for both pages");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct Pass<'e> {
    /// The pass as one entry of the editor's journal, for as long as it lasts.
    _entry: Entered,
    editor: &'e mut DocumentEditor,
    /// How often the pages name each stream, counted when one first changes.
    named: Option<HashMap<u32, usize>>,
    copies: Copies,
    /// The document with the edits made before the pass, read when a state is
    /// first asked for: what the pass writes changes no resource.
    view: Option<Arc<CosDocument>>,
    /// What the pass counts into.
    work: Option<Arc<Work>>,
    /// The streams a filter did not read whole.
    in_part: HashSet<u32>,
    /// How many bytes were written, or are held to be, and how many may be.
    bytes: usize,
    most: usize,
}

impl Pass<'_> {
    /// The pass, which may write `most` bytes.
    #[cfg(test)]
    pub(crate) fn within(mut self, most: usize) -> Self {
        self.most = most;
        self
    }

    /// Whether `more` bytes may be written beside those that were.
    fn has_room(&self, more: usize) -> Result<(), FilterError> {
        let bytes = self.bytes.saturating_add(more);
        match bytes <= self.most {
            true => Ok(()),
            false => Err(FilterError::TooLarge { bytes }),
        }
    }

    /// Counts `more` bytes that are written, or held to be, where they may be.
    pub(crate) fn takes(&mut self, more: usize) -> Result<(), FilterError> {
        self.has_room(more)?;
        self.bytes += more;
        Ok(())
    }

    /// Counts `bytes` no more, which were held and not written.
    pub(crate) fn gives_back(&mut self, bytes: usize) {
        self.bytes = self.bytes.saturating_sub(bytes);
    }

    /// The document as the pass has it.
    pub(crate) fn editor(&self) -> &DocumentEditor {
        self.editor
    }

    /// The same, for what runs the pass to write to.
    pub(crate) fn editor_mut(&mut self) -> &mut DocumentEditor {
        self.editor
    }

    /// Whether what the pass has read of `stream` is all it holds
    /// ([`DocumentEditor::stream_bytes_judged`]): not where it is damaged, or coded as
    /// the engine does not know, and another reader may have more of it.
    pub(crate) fn has_read_whole(&self, stream: ObjRef) -> bool {
        !self.in_part.contains(&stream.num)
    }

    /// What `stream` holds.
    fn read(&mut self, stream: ObjRef) -> Option<Vec<u8>> {
        let work = self.work.as_deref();
        let (data, is_whole) = self.editor.stream_bytes_judged(stream, work)?;
        if !is_whole {
            self.in_part.insert(stream.num);
        }
        Some(data)
    }
}

impl fmt::Debug for Pass<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pass").finish_non_exhaustive()
    }
}

/// A stream several pages draw, and what it comes to for them.
struct Shared {
    stream: ObjRef,
    outcomes: Vec<Outcome>,
    /// Which of them holds the bytes of a hash.
    known: HashMap<Option<[u8; 32]>, usize>,
}

/// One thing a stream comes to.
struct Outcome {
    /// `None` for what it was.
    data: Option<Vec<u8>>,
    /// The pages it does for, and its place among the streams of each.
    pages: Vec<(ObjRef, usize)>,
}

impl Shared {
    /// Notes that the stream comes to `data` where `page` draws it. How many bytes more
    /// are held for that: none where it came to the same before.
    fn comes_to(&mut self, data: Option<Vec<u8>>, page: (ObjRef, usize)) -> usize {
        let hash = data.as_deref().map(sha256);
        let bytes = data.as_ref().map_or(0, Vec::len);
        let (outcomes, known) = (&mut self.outcomes, self.known.len());
        let at = *self.known.entry(hash).or_insert_with(|| {
            let pages = Vec::new();
            outcomes.push(Outcome { data, pages });
            outcomes.len() - 1
        });
        if let Some(outcome) = outcomes.get_mut(at) {
            outcome.pages.push(page);
        }
        match self.known.len() > known {
            true => bytes,
            false => 0,
        }
    }
}

/// What is made of a page's content, to be written.
#[derive(Default)]
struct PageWritten {
    content: Contents,
    parts: PartsWritten,
    /// The page's resources, where something is added to them.
    resources: Option<Dict>,
}

/// The facade's filter as the pipeline runs it.
struct Handed<'f>(&'f mut dyn ContentFilter);

impl Filter for Handed<'_> {
    fn operation(
        &mut self,
        operation: &Operation<'_>,
        state: Option<&GraphicsState>,
        edits: &mut Edits,
    ) {
        let operation = ContentOperation { operation, state };
        self.0.operation(&operation, &mut ContentEdits(edits));
    }
}

fn refused(error: SpliceError) -> FilterError {
    match error {
        SpliceError::TooMany => FilterError::TooMany,
        SpliceError::TooLarge { bytes } => FilterError::TooLarge { bytes },
        // The spans of one reading, in order, are not refused otherwise.
        _ => FilterError::TooLarge { bytes: 0 },
    }
}

impl<'e> Pass<'e> {
    /// A pass over the document as `editor` has it.
    #[must_use]
    pub fn new(editor: &'e mut DocumentEditor) -> Pass<'e> {
        let work = editor.work().cloned();
        Pass::counting(editor, work)
    }

    /// [`Pass::new`], counting into `work`: the tally of an operation that may have one
    /// of its own, over an editor nobody asked to count.
    pub(crate) fn counting(editor: &'e mut DocumentEditor, work: Option<Arc<Work>>) -> Pass<'e> {
        Pass {
            _entry: editor.enter("content_filter::Pass"),
            editor,
            named: None,
            copies: Copies::default(),
            view: None,
            work,
            in_part: HashSet::new(),
            bytes: 0,
            most: MAX_DRAWN_BYTES,
        }
    }

    /// Runs `filter` over the content of page `index`, as [`page`] does. A stream
    /// several pages draw that comes to the same for each is one stream still.
    ///
    /// # Errors
    ///
    /// Those of [`page`].
    pub fn page(
        &mut self,
        index: u32,
        filter: &mut dyn ContentFilter,
    ) -> Result<Applied, FilterError> {
        let reads_state = filter.reads_state();
        self.filter_page(index, reads_state, &mut Handed(filter))
    }

    /// [`Pass::page`] with a filter of the pipeline's own, handed the state where
    /// it `reads_state`.
    pub(crate) fn filter_page(
        &mut self,
        index: u32,
        reads_state: bool,
        filter: &mut dyn Filter,
    ) -> Result<Applied, FilterError> {
        let (page, content, parts) = self.filtered(index, reads_state, filter)?;
        self.has_room(parts.bytes())?;
        let mut applied = Applied::default();
        let written = PageWritten {
            content,
            parts,
            resources: None,
        };
        self.write_page(page, written, &mut applied);
        Ok(applied)
    }

    /// Writes what was made of the content of `page`, each stream of it that
    /// another page draws too in a copy.
    fn write_page(&mut self, page: ObjRef, written: PageWritten, applied: &mut Applied) {
        let PageWritten {
            content,
            parts,
            resources,
        } = written;
        if !parts.is_empty() || resources.is_some() {
            self.bytes += resources.as_ref().map_or(0, |dict| spelled(dict).len());
            let editor = &mut *self.editor;
            let named = self.named.get_or_insert_with(|| named_streams(editor));
            let to = (page, &content);
            self.bytes += parts.write(editor, to, resources, named, &mut self.copies, applied);
        }
    }

    /// Runs over the content of every page the filter `make` gives for it, which
    /// `done` is handed back with whether it was let.
    ///
    /// Where [`Pass::filter_page`] for each page would copy a stream that several
    /// draw, not knowing what the pages after it make of it, this waits for them:
    /// one that comes to the same for all is written where it is, and where it
    /// comes to different things it is one of them, unless a page has it as it
    /// was.
    pub(crate) fn filter_every_page<F: Filter>(
        &mut self,
        reads_state: bool,
        mut make: impl FnMut() -> F,
        mut done: impl FnMut(ObjRef, &F, Result<(), FilterError>),
    ) -> Applied {
        self.every_page(|pass, index, page| {
            let mut filter = make();
            let made = pass.filtered(index, reads_state, &mut filter);
            let made = made.and_then(|made| pass.has_room(made.2.bytes()).map(|()| made));
            let refused = made.as_ref().err().cloned();
            // What a page refused shares is for it what it was.
            let (content, parts) = match made {
                Ok((_, content, parts)) => (content, parts),
                Err(_) => (contents_of(pass.editor, page), PartsWritten::default()),
            };
            done(page, &filter, refused.map_or(Ok(()), Err));
            PageWritten {
                content,
                parts,
                resources: None,
            }
        })
    }

    /// Writes what `make` makes of the content of each page, once a page, as
    /// [`Pass::filter_every_page`] says.
    fn every_page(
        &mut self,
        mut make: impl FnMut(&mut Pass<'e>, u32, ObjRef) -> PageWritten,
    ) -> Applied {
        let mut applied = Applied::default();
        let mut named = named_streams(self.editor);
        let mut shared: BTreeMap<u32, Shared> = BTreeMap::new();
        let mut read = HashSet::new();
        for index in 0..self.editor.page_count() {
            // A page may stand in the document twice.
            let page = self.editor.page_ref(index);
            let Some(page) = page.filter(|page| read.insert(page.num)) else {
                continue;
            };
            let PageWritten {
                content,
                mut parts,
                resources,
            } = make(self, index, page);
            for (place, (stream, _)) in content.parts.iter().enumerate() {
                if named.get(&stream.num).is_some_and(|names| *names > 1) {
                    let of = shared.entry(stream.num).or_insert_with(|| Shared {
                        stream: *stream,
                        outcomes: Vec::new(),
                        known: HashMap::new(),
                    });
                    self.bytes += of.comes_to(parts.take(place), (page, place));
                }
            }
            if !parts.is_empty() || resources.is_some() {
                self.bytes += resources.as_ref().map_or(0, |dict| spelled(dict).len());
                let (editor, copies) = (&mut *self.editor, &mut self.copies);
                self.bytes += parts.write(
                    editor,
                    (page, &content),
                    resources,
                    &mut named,
                    copies,
                    &mut applied,
                );
            }
        }
        let mut named_anew: BTreeMap<u32, (ObjRef, Vec<(usize, ObjRef)>)> = BTreeMap::new();
        for (num, of) in shared {
            let drawn: usize = of.outcomes.iter().map(|outcome| outcome.pages.len()).sum();
            let is_kept = of.outcomes.iter().any(|outcome| outcome.data.is_none())
                || named.get(&num).is_none_or(|names| *names > drawn)
                || is_drawn_too(self.editor, of.stream);
            let changed = of.outcomes.into_iter();
            let changed = changed.filter_map(|outcome| Some((outcome.data?, outcome.pages)));
            for (n, (data, pages)) in changed.enumerate() {
                let put = put_part(self.editor, of.stream, data, n == 0 && !is_kept);
                applied.written.push(put);
                for (page, place) in pages.into_iter().filter(|_| put != of.stream) {
                    let (_, names) = named_anew.entry(page.num).or_insert((page, Vec::new()));
                    names.push((place, put));
                }
            }
        }
        for (page, names) in named_anew.into_values() {
            let mut streams = self.editor.page_contents(page);
            for (place, stream) in names {
                if let Some(named) = streams.get_mut(place) {
                    *named = stream;
                }
            }
            if let Some(Object::Dict(mut dict)) = self.editor.get(page) {
                dict.insert(Name::CONTENTS, naming(&streams));
                self.editor.put_stated(page, Object::Dict(dict));
                applied.written.push(page);
            }
        }
        // What the pages name is not what it was.
        (self.named, self.copies) = (None, Copies::default());
        applied
    }

    /// What `filter` makes of the content of page `index`: the page, its content
    /// and the streams of it that change.
    pub(crate) fn filtered(
        &mut self,
        index: u32,
        reads_state: bool,
        filter: &mut dyn Filter,
    ) -> Result<(ObjRef, Contents, PartsWritten), FilterError> {
        let page = self.page_at(index)?;
        let content = self.content(page);
        // The parts that decode stand apart by the line feed that joins them.
        let begun = content.parts.iter().filter_map(|(_, span)| span.as_ref());
        let joints = begun.skip(1).map(|span| span.start).collect();
        let mut edits = Edits::in_parts(joints);
        if reads_state {
            let names = self.names_on(index)?;
            let (work, space) = (self.work.as_deref(), Matrix::IDENTITY);
            filter::run(&content.bytes, space, &names, work, &mut edits, filter);
        } else {
            filter::read(Operations::new(&content.bytes), &mut edits, filter);
        }
        let replacements = edits.finish().map_err(refused)?;
        let parts = PartsWritten::of(&content, &replacements).map_err(refused)?;
        Ok((page, content, parts))
    }

    /// Has `device` told what the content of page `index` draws, as it stands, and what
    /// the streams that it runs do.
    pub(crate) fn run(&mut self, index: u32, device: &mut impl Device) -> Result<(), FilterError> {
        let page = self.page_at(index)?;
        let names = self.names_on(index)?;
        let content = self.content(page).bytes;
        let space = Matrix::IDENTITY;
        match self.work.as_deref() {
            Some(work) => interpret_counted(&content, space, device, &names, work),
            None => interpret(&content, space, device, &names),
        }
        Ok(())
    }

    fn page_at(&self, index: u32) -> Result<ObjRef, FilterError> {
        let page = self.editor.page_ref(index);
        page.ok_or_else(|| self.no_page(index))
    }

    fn no_page(&self, page: u32) -> FilterError {
        FilterError::NoSuchPage {
            page,
            pages: self.editor.page_count(),
        }
    }

    /// The content of `page`: its streams joined, and where each stands.
    fn content(&mut self, page: ObjRef) -> Contents {
        let doc = self.editor.shared_document();
        let streams = self.editor.page_contents(page);
        Contents::joined(&doc, page, streams, |stream| self.read(stream))
    }

    /// The names of page `index`, as the document has them before the pass writes
    /// anything.
    fn names_on(&mut self, index: u32) -> Result<PageResources, FilterError> {
        let view = self.view()?;
        let page = cos_pages::at_counted(&view, index, self.work.as_deref());
        let reading = Reading::new(self.work.clone()).reporting_no_glyphs();
        let names = page.map(|page| PageResources::new_in(&view, &page, None, reading));
        names.ok_or_else(|| self.no_page(index))
    }

    /// Runs `filter` over a content stream that is no page's own — a form, the
    /// group of a soft mask, a tiling pattern's cell, a glyph procedure of a Type
    /// 3 font or an annotation's appearance — and writes it back where it is,
    /// for everything that draws it.
    ///
    /// The graphics state handed to a filter that asks is the one the stream
    /// makes for itself: begun in the initial state, its names read in its own
    /// `/Resources`. Whatever draws a form hands its own on to it (8.10.1), and
    /// may do so differently each time.
    ///
    /// # Errors
    ///
    /// [`FilterError::NoSuchStream`] where the object is no stream or does not
    /// decode, and those of [`page`] but the first.
    pub fn stream(
        &mut self,
        stream: ObjRef,
        filter: &mut dyn ContentFilter,
    ) -> Result<Applied, FilterError> {
        let reads_state = filter.reads_state();
        self.filter_stream(stream, reads_state, &mut Handed(filter))
    }

    /// [`Pass::stream`] with a filter of the pipeline's own, handed the state
    /// where it `reads_state`.
    pub(crate) fn filter_stream(
        &mut self,
        stream: ObjRef,
        reads_state: bool,
        filter: &mut dyn Filter,
    ) -> Result<Applied, FilterError> {
        let mut applied = Applied::default();
        if let Some(data) = self.filtered_stream(stream, reads_state, filter)? {
            self.takes(data.len())?;
            self.put(stream, data);
            applied.written.push(stream);
        }
        Ok(applied)
    }

    /// What `filter` makes of the content of `stream`; `None` where that is what it was.
    pub(crate) fn filtered_stream(
        &mut self,
        stream: ObjRef,
        reads_state: bool,
        filter: &mut dyn Filter,
    ) -> Result<Option<Vec<u8>>, FilterError> {
        let content = self.read(stream);
        let content = content.ok_or(FilterError::NoSuchStream { stream })?;
        let mut edits = Edits::new();
        if reads_state {
            let view = self.view()?;
            let work = self.work.clone();
            let reading = Reading::new(work.clone()).reporting_no_glyphs();
            let names = PageResources::over(&view, self.brings(stream), None, reading);
            let (work, space) = (work.as_deref(), Matrix::IDENTITY);
            filter::run(&content, space, &names, work, &mut edits, filter);
        } else {
            filter::read(Operations::new(&content), &mut edits, filter);
        }
        let made = edits.stream(&content).map_err(refused)?;
        Ok(match made {
            Cow::Owned(data) => Some(data),
            Cow::Borrowed(_) => None,
        })
    }

    /// The `/Resources` of `stream` itself.
    pub(crate) fn brings(&self, stream: ObjRef) -> Option<Arc<Dict>> {
        let object = self.editor.get(stream)?;
        let own = Resolve::resolve_key(self.editor, object.as_dict()?, Name::RESOURCES);
        own.as_dict().cloned().map(Arc::new)
    }

    /// Puts `data` in the place of the content of `stream`, what its dictionary
    /// states beside it as the file states it.
    fn put(&mut self, stream: ObjRef, data: Vec<u8>) {
        let object = self.editor.get(stream);
        let dict = object.as_ref().and_then(Object::as_dict);
        let dict = plain_stream_dict(self.editor, dict.unwrap_or(&Dict::new()));
        self.editor
            .put_stream_stated(stream, StreamData { dict, data });
    }

    /// The document as the pass has it before it writes anything.
    pub(crate) fn view(&mut self) -> Result<Arc<CosDocument>, FilterError> {
        if let Some(view) = &self.view {
            return Ok(Arc::clone(view));
        }
        let view = match &self.work {
            Some(work) => self.editor.view_counted(work),
            None => self.editor.view(),
        };
        let view = view.map_err(FilterError::Unreadable)?;
        self.view = Some(Arc::clone(&view));
        Ok(view)
    }
}

/// The content of `page` as `editor` has it: its streams joined, and where each
/// stands ([`cos_pages::joined_contents`]).
pub(crate) fn contents_of(editor: &DocumentEditor, page: ObjRef) -> Contents {
    editor.joined_contents(page)
}

/// What the tests of the pipeline and of what runs on it build their documents with.
#[cfg(test)]
pub(crate) mod tests_support {
    use super::*;

    /// The document of `objects`, which are written as they are from 1 on.
    pub(crate) fn stated(objects: &[String]) -> Arc<CosDocument> {
        let mut file = String::from("%PDF-1.7\n");
        for (num, object) in (1..).zip(objects) {
            file += &format!("{num} 0 obj\n{object}\nendobj\n");
        }
        let size = objects.len() + 1;
        file += &format!("trailer\n<< /Size {size} /Root 1 0 R >>\n%%EOF\n");
        Arc::new(CosDocument::open(file.into_bytes()).expect("it opens"))
    }

    /// A document of a page for each of `pages`, which draws those of `streams` it names by
    /// their places, and the objects that they are.
    pub(crate) fn drawing(pages: &[&[usize]], streams: &[&str]) -> (DocumentEditor, Vec<ObjRef>) {
        let first = 3 + pages.len();
        let kids: Vec<String> = (3..first).map(|num| format!("{num} 0 R")).collect();
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            format!(
                "<< /Type /Pages /Count {} /Kids [{}] /MediaBox [0 0 100 100] >>",
                kids.len(),
                kids.join(" ")
            ),
        ];
        for page in pages {
            let named = page.iter().map(|place| format!("{} 0 R", first + place));
            let named: Vec<String> = named.collect();
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /Contents [{}] >>",
                named.join(" ")
            ));
        }
        for content in streams {
            let length = content.len();
            objects.push(format!(
                "<< /Length {length} >>\nstream\n{content}\nendstream"
            ));
        }
        let placed = (first..).take(streams.len());
        let placed = placed.map(|num| ObjRef::new(u32::try_from(num).expect("a number"), 0));
        (DocumentEditor::new(stated(&objects)), placed.collect())
    }
}

#[cfg(test)]
mod tests {
    use super::tests_support::drawing;
    use super::*;

    /// Has as many bytes stand for each `n` as it says.
    struct Grows(usize);

    impl Filter for Grows {
        fn operation(
            &mut self,
            operation: &Operation<'_>,
            _: Option<&GraphicsState>,
            edits: &mut Edits,
        ) {
            if operation.operator == b"n" {
                edits.write_with(|out| out.resize(out.len() + self.0, b' '));
            }
        }
    }

    /// Four pages that draw one stream, each after one of its own.
    const PAGES: [&[usize]; 4] = [&[0, 4], &[1, 4], &[2, 4], &[3, 4]];
    const STREAMS: [&str; 5] = ["0 g", "1 g", "2 g", "3 g", "n"];

    /// **What a run over every page writes in all is bounded** ([`MAX_DRAWN_BYTES`]), and a
    /// page past that stays as it was: a page is a few bytes of a file that has one stream
    /// come to something else for each. What comes to the same for several counts once.
    #[test]
    fn a_run_over_every_page_writes_no_more_than_may_be() {
        let ran = |each: &dyn Fn(usize) -> usize| {
            let (mut editor, streams) = drawing(&PAGES, &STREAMS);
            let mut count = 0;
            let make = || {
                count += 1;
                Grows(each(count))
            };
            let mut stands = Vec::new();
            let done = |_: ObjRef, _: &Grows, let_through: Result<(), FilterError>| {
                stands.push(let_through.is_ok());
            };
            let mut pass = Pass::new(&mut editor).within(2_500);
            let applied = pass.filter_every_page(false, make, done);
            let pages = editor.page_refs();
            let lengths = pages.iter().map(|page| contents_of(&editor, *page).bytes);
            let lengths: Vec<usize> = lengths.map(|bytes| bytes.len()).collect();
            let of_all = applied.written == [streams[4]];
            (stands, lengths, of_all)
        };
        // With its own stream, and a line feed after each.
        let own = "0 g".len() + 2;
        let alike = ran(&|_| 1_000);
        assert_eq!(alike, (vec![true; 4], vec![own + 1_000; 4], true));
        let (stands, lengths, _) = ran(&|count| 1_000 + count);
        assert_eq!(stands, [true, true, false, false]);
        assert_eq!(lengths, [own + 1_001, own + 1_002, own + 1, own + 1]);
    }

    /// So is what a caller's [`Pass`] does, a page or a stream at a time.
    #[test]
    fn a_pass_writes_no_more_than_may_be() {
        let (mut editor, streams) = drawing(&PAGES, &STREAMS);
        let mut pass = Pass::new(&mut editor).within(2_500);
        for page in 0..3 {
            let applied = pass.filter_page(page, false, &mut Grows(1_000));
            assert!(applied.is_ok(), "they come to one copy");
        }
        let refused = |applied: Result<Applied, FilterError>| match applied {
            Err(FilterError::TooLarge { bytes }) => bytes,
            other => panic!("{other:?}"),
        };
        let page = pass.filter_page(3, false, &mut Grows(1_600));
        assert_eq!(refused(page), 2_600);
        let shared = streams[4];
        let stream = pass.filter_stream(shared, false, &mut Grows(1_501));
        assert_eq!(refused(stream), 2_501);
        assert_eq!(
            pass.editor().stream_bytes(shared).as_deref(),
            Some(&b"n"[..])
        );
        let stream = pass.filter_stream(shared, false, &mut Grows(1_500));
        assert_eq!(stream.expect("it fits").written, [shared]);
    }
}
