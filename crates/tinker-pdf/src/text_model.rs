//! The richer structured-text model (`docs/design/structured-text.md`,
//! ROADMAP FT-18): a page's text with the vector graphics it paints beside
//! it, as blocks of their own, computed only when the model is asked for.
//!
//! [`Page::text_model`] interprets the page **once, into a tee**
//! (`crate::observe`): the observer hands every call the text device
//! implements to a [`TextDevice`](tinker_pdf_content::TextDevice) reading as
//! [`Page::text_with`] reads with the model's [`TextOptions`], and keeps each
//! path the page fills or strokes ([`Painted`]). The facade's own steps after
//! the device — ruling 14's order, then the held boxes and the character
//! options — read that page as they read `Page::text_with`'s, so the model's
//! text is that page, character for character, but for the underline and
//! strike-out flags its vector blocks give it (below); [`Page::text`]
//! collects no path.
//!
//! # Vector blocks
//!
//! Each path the page fills or strokes is a [`VectorBlock`]: its box, the
//! enclosing rectangle of its points in default user space — control points
//! included, a stroked path's grown by half its device width on every side —
//! cut to the rectangular clip in force, and its [`VectorFlags`]. A fill
//! followed at once by a stroke of the same segments, the interpreter's `B`,
//! `B*`, `b` and `b*` (8.5.3.1), is one block flagged both. A path the clip
//! leaves nothing of is not on the page and is not a block; one painted under
//! a clip that is no rectangle is kept whole and flagged
//! [`VectorFlags::CLIP_UNKNOWN`]. A path in a hidden layer (8.11.3.2) is not
//! kept, and one an `/Artifact` scope (14.8.2.2) paints is kept and flagged
//! [`VectorFlags::ARTIFACT`]. A path painted inside a text object is a Type 3
//! glyph's ink — 8.9.7 and Figure 9 leave painting there to a glyph's
//! procedure — and the glyph is a character, not a block: the observer's rule
//! for the images it keeps.
//!
//! **Rectangles and rules.** A block is a [`VectorFlags::RECTANGLE`] where its
//! one subpath is four straight sides meeting at right angles, to a
//! thousandth of a point, at any turn: its corners a parallelogram whose
//! diagonals are equal, and, where it is only stroked, closed, so the stroke
//! draws all four. It is a [`VectorFlags::RULE`] where it is a straight
//! segment stroked no wider than 2 units of the page's space — points, but on
//! a page with a `/UserUnit` — or a filled rectangle whose shorter side is 2
//! or less: the table inference's `RULE_MAX_WIDTH`, since a rule's weight is
//! set as a length and not in ems. A rule has a centre line and a width: a
//! stroke's segment, lengthened by half its width at each end under a round or
//! a projecting cap (8.4.3.3), and its device width; a rectangle's long axis
//! and its shorter side, a stroke round a filled rectangle growing both by its
//! width.
//!
//! **Abutting rules merge.** Two rules lie on one line where they are parallel
//! to within 0.5 point over the longer one's length (`RULE_SLANT`) and their
//! centre lines are at most half the wider one's width apart across, or a
//! quarter of a point where that is less; they abut where they also meet
//! within 1 point along, overlap included. Rules that a chain of abutting
//! pairs links are one block: its box the union of theirs, its centre line
//! their union along the longest one's direction, and its width the wider. A
//! producer that underlines a word or rules a table cell by cell draws its
//! rules end to end, touching or a hair apart, and 1 point is under the word
//! space of body text, so underlines a space apart stay apart. A pair is
//! measured in its longer rule's frame, and the rules that join are the
//! connected parts of the relation, found by a sweep over the rules' boxes,
//! so the answer does not depend on the order they were drawn in. A merged
//! block is filled, stroked or of unknown clip where a piece of it is, and a
//! rectangle or an artifact where every piece is.
//!
//! **Held back, so no rule splits a line.** Each block records how many glyphs
//! the page had shown when it was painted, the count
//! [`TextChar::glyph`](crate::TextChar::glyph) places glyphs by, and stands
//! after the text block holding the last glyph shown before it —
//! [`VectorBlock::after`], `None` where none was — so a rule drawn between two
//! pieces of one line stands after the block holding the line, never inside
//! it. A merged block stands where its last piece was painted, and
//! [`ModelPage::vectors`] keeps the order painted, so blocks that stand after
//! one text block keep it too.
//!
//! **The cap.** At most [`MAX_VECTOR_BLOCKS`] a page: a page that paints more
//! keeps none and says how many it painted
//! ([`ModelWarning::TooManyVectorBlocks`]), rather than reading a first part
//! of its stream for blocks and saying something false about the rest.
//!
//! # Underline, strike-out and highlight
//!
//! Each vector block is classified against each horizontal line it meets, in
//! the line's **baseline frame**: along the baseline its first character's em
//! box runs on and across it, up as the glyph is, from that character's
//! origin, in ems of the line's size. A block's extent in that frame is that
//! of its corners mapped there — a rectangle's or a rule's own four, any other
//! path's box's — so a rule under a turned line is measured as one under an
//! upright line is. Candidates are found by a sweep over the lines' and the
//! blocks' boxes sorted by their lower edges, so only pairs whose boxes, each
//! grown by an em of the line, meet are compared. The text is read with the em
//! box, before a box option's boxes go in, so a box option moves no flag.
//!
//! - **Underline**: a block at most [`DECORATION_THICKNESS`], 0.15 em, thick
//!   across and longer along than across, whose centre across lies from
//!   −0.35 em to +0.05 em — at the baseline or below it, above the descender's
//!   depth plus the rule's own — and whose extent along lies within the line's
//!   characters it overlaps, past them by at most half an em at either end.
//!   The characters whose em boxes' centres lie within its extent along are
//!   [`CharFlags::UNDERLINE`], and the block [`VectorFlags::UNDERLINE`].
//! - **Strike-out**: the same, its centre across from +0.15 em to +0.45 em,
//!   about the middle of the x-height, where a strike-out is set;
//!   [`CharFlags::STRIKE_OUT`] and [`VectorFlags::STRIKE_OUT`].
//! - **Highlight**: a filled rectangle whose colour is not white, painted
//!   before the first character it covers — the glyphs shown before it no more
//!   than that character's place, so it is behind — its lower edge across from
//!   −0.6 em to +0.1 em and its upper from +0.6 em to +1.4 em, covering the
//!   x-height and at most 0.6 em past the em box, and its ends along within an
//!   em of the characters whose centres it holds. It flags the block,
//!   [`VectorFlags::HIGHLIGHT`], and no character: a highlight is a block of
//!   its own.
//!
//! **The guards.** A rule that runs more than half an em past the text it
//! overlaps on a line — a table's rule under a row, a frame's edge — is not
//! that text's decoration, and a rectangle that is stroked and not filled — a
//! box round a word — is no underline or strike-out, whichever of its edges
//! lies near the text. The 0.15 em is above an underline's weight in any text
//! face, about 0.05 to 0.1 em, and below a highlight's fill. A character must
//! be covered: a block that covers none decorates nothing. A block keeps its
//! other flags, and the characters' two flags are set in the model's own copy
//! of the page, so [`Page::text`] never carries them.
//!
//! # The model of a range of pages, and its walker
//!
//! [`Document::text_model`] builds one value, a [`TextModel`], of a range of
//! pages in document order, each page's model [`Page::text_model`]'s, on the
//! threads the text options' `parallelism` names as
//! [`Document::text_pages`] spends them. [`TextModel::walk`] visits it in
//! order with a [`TextWalker`], which is told of each node as it begins and
//! as it ends: each page; its text blocks, with its vector blocks standing
//! where [`VectorBlock::after`] puts them — before every text block where it
//! is `None`, after the text block it names otherwise, and after the last
//! where it names none of the page's — in the order painted; each block's
//! lines; each line's spans as the writers cut them
//! ([`tinker_pdf_content::serialize::span_ranges`]: a run sharing a font
//! name and a size, or, under [`ModelOptions::unmerged_spans`], also what one
//! showing operator drew); and each span's characters. Each begun call
//! answers with a [`Walk`]: [`Walk::Continue`]; [`Walk::SkipChildren`], which
//! visits none of the node's children and still makes its ended call; or
//! [`Walk::Stop`], after which the walk makes no call, the ended calls of the
//! nodes still open included. A walk makes one begun and one ended call a
//! node it visits, which a `cfg(test)` count holds.
//!
//! # Writing the model
//!
//! **The writers are one walker.** [`TextWriter`] is a [`TextWalker`]: it
//! writes each node as the walk begins and ends it, by the calls
//! [`TextWriter::page_with_images`] writes a page with
//! ([`tinker_pdf_content::serialize::walk`]), and [`TextModel::write`] is
//! that walk. So a page with no vector block and no warning of the model's
//! is written as [`TextWriter::page`] writes its text, to the byte. Its
//! spans are the walk's, cut under [`ModelOptions::unmerged_spans`] whatever
//! the writer's own options say, and it writes no image block, which the
//! model does not hold. Each vector block is written after the page's text
//! blocks, in the order the walk visits it, with its box, its flags by name
//! — `filled`, `stroked`, `rectangle`, `rule`, `underline`, `strike-out`,
//! `highlight`, `artifact` and `clip-unknown`, in that order — and the text
//! block it stands after; a page over [`MAX_VECTOR_BLOCKS`] writes
//! [`ModelWarning::TooManyVectorBlocks`] after its text warnings, as the
//! `too-many-vector-blocks` warning with how many it painted.

use tinker_pdf_content::{
    CharFlags, Clip, GraphicsState, LineCap, PageFrame, PathSegment, TextLine, TextPage,
    WritingMode,
};

use std::ops::Range;
use std::sync::Arc;

use tinker_pdf_content::serialize::{span_ranges, walk};
use tinker_pdf_content::{TextBlock, TextChar, TextFormat, TextWriter, WriterOptions};

use crate::observe::{self, RULE_MAX_WIDTH, RULE_SLANT};
use crate::{Document, Page, Parallelism, TextOptions};

/// How many vector blocks one page keeps (`docs/design/structured-text.md`,
/// "Vector blocks").
///
/// The blocks are kept as the page paints them, and merging abutting rules
/// compares each with those whose boxes meet its own, so what a page's model
/// holds and does grows with the paths it paints. Past this the page keeps no
/// block at all and [`ModelWarning::TooManyVectorBlocks`] says how many it
/// painted; its text is untouched.
///
/// | | Blocks |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 16 384 |
/// | Any other fixture here: a page painting each kind of block | 9 |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 2 000 |
/// | A 300-page reflowable book | 240 |
/// | **This cap** | **16 384** |
///
/// `MAX_TABLE_RULES`' figure, for the table rules' reason: the fixed
/// document is gap 30's yardstick, 2 000 drawable elements a page, each a
/// path; a comic page is one image and paints no path; and the book is the
/// table inference's arithmetic about what the EPUB path draws, a forty-cell
/// table bordered cell by cell, each border four filled rectangles, rounded
/// up — a path a rule. At the cap the merging sweep compares at most 2^27
/// pairs of boxes, a fraction of a second.
///
/// ```
/// # let stars = (0..=tinker_pdf::MAX_VECTOR_BLOCKS).map(|n| (n % 200 * 3, n / 200 * 3));
/// # let stars: String = stars.map(|(x, y)| format!("{x} {y} 1 1 re f ")).collect();
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(600.0, 300.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 270.0, "The sky in March");
/// #     page.raw(stars.as_bytes());
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{ModelOptions, VectorOptions, MAX_VECTOR_BLOCKS};
///
/// // A chart of the sky with a star more than that, each a path of its own.
/// let page = document.page(0).ok_or("a page")?.text_model(&ModelOptions::default());
/// assert_eq!(page.vectors.len(), 0);
/// assert_eq!(page.text.plain_text(), "The sky in March\n");
/// // All of them are there for a caller who asks for the paths themselves.
/// let drawn = document.page(0).ok_or("a page")?.vector_data(&VectorOptions::default());
/// assert_eq!(drawn.items.len(), MAX_VECTOR_BLOCKS + 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const MAX_VECTOR_BLOCKS: usize = 1 << 14;

/// How far along two rules' ends may stand apart and still abut, in points.
pub(crate) const RULE_JOIN: f64 = 1.0;

/// The least distance across two rules' centre lines may be and still lie on
/// one line, in points: what lets two hairlines a hair apart join.
pub(crate) const RULE_ACROSS: f64 = 0.25;

/// How far a corner may stand from where a rectangle puts it, and a point
/// from a straight segment's line, and still be one, in points.
const SHAPE_TOLERANCE: f64 = 0.001;

/// How far the merging sweep grows each rule's box before it compares two:
/// over what two abutting rules' boxes can stand apart, 1 point along and
/// a centre line's tolerance across, at any turn.
const SWEEP_REACH: f64 = 2.0;

/// The thickest a block may be across a line and underline or strike it
/// out, in ems of the line: above an underline's weight in any text face,
/// about 0.05 to 0.1 em, and below a highlight's fill.
const DECORATION_THICKNESS: f64 = 0.15;

/// Where an underline's centre lies across a line, in ems from its baseline:
/// at the baseline or below it, above the descender's depth plus the rule's
/// own.
const UNDERLINE_BAND: (f64, f64) = (-0.35, 0.05);

/// Where a strike-out's centre lies across a line, in ems from its baseline:
/// about the middle of the x-height.
const STRIKE_OUT_BAND: (f64, f64) = (0.15, 0.45);

/// How far past the characters it overlaps a decoration may run at either
/// end, in ems: further, it is a table's rule under a row or a frame's edge,
/// and not the text's.
const DECORATION_OVERRUN: f64 = 0.5;

/// Where a highlight's lower edge lies across a line, in ems from its
/// baseline.
const HIGHLIGHT_LOWER: (f64, f64) = (-0.6, 0.1);

/// Where a highlight's upper edge lies across a line, in ems from its
/// baseline: covering the x-height, and at most 0.6 em past the em box.
const HIGHLIGHT_UPPER: (f64, f64) = (0.6, 1.4);

/// How far a highlight's ends may stand along from the characters whose
/// centres it holds, in ems.
const HIGHLIGHT_ENDS: f64 = 1.0;

/// What [`Page::text_model`] and [`Document::text_model`] read, and how a
/// walk of the model cuts its spans.
///
/// `Default` reads the page's text as [`Page::text`] reads it, and cuts spans
/// as the writers do by default.
///
/// Where one operator drew what another did not, for a text whose font and size
/// are the same:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 160.0, "Total ");
/// #     page.text(b"F1", 12.0, 51.35, 160.0, "31.20");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{ModelOptions, TextSpan};
///
/// // The sum in this line was drawn after the rest, by itself.
/// let spans = |unmerged_spans: bool| {
///     let model =
///         document.text_model(0..1, &ModelOptions { unmerged_spans, ..ModelOptions::default() });
///     let line = &model.pages[0].text.blocks()[0].lines[0];
///     TextSpan::of(line, model.options.unmerged_spans).len()
/// };
/// assert_eq!((spans(false), spans(true)), (1, 2));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelOptions {
    /// How the page's text is read: the model's text is
    /// [`Page::text_with`]'s for these options, to the character, but for the
    /// underline and strike-out flags the model's vector blocks add.
    pub text: TextOptions,
    /// Whether a walk ([`TextModel::walk`]) also cuts a span where the
    /// text-showing operator that drew its characters changes, so a span is
    /// what one operator drew, as [`WriterOptions::unmerged_spans`] cuts the
    /// writers'. `false` cuts a span at a font or a size change alone.
    pub unmerged_spans: bool,
}

/// The model of a range of a document's pages, in document order
/// ([`Document::text_model`]), and what a walk of it reads
/// ([`TextModel::walk`]).
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 20.0, 20.0, 170.0, "Rates");
/// #     page.text(b"F1", 12.0, 20.0, 140.0, "Water is 31.20.");
/// #     page.text(b"F1", 12.0, 20.0, 120.0, "It is due on 9 March.");
/// # });
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 20.0, 20.0, 170.0, "Appeals");
/// #     page.text(b"F1", 12.0, 20.0, 140.0, "Write to the office.");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{ModelOptions, TextFormat, TextModel, TextWalker, Walk};
///
/// /// How many lines there are, counted without a look at what is in one.
/// struct Lines(usize);
///
/// impl TextWalker for Lines {
///     fn begin_line(&mut self, _: &tinker_pdf::TextLine) -> Walk {
///         self.0 += 1;
///         Walk::SkipChildren
///     }
/// }
///
/// let model: TextModel = document.text_model(0..2, &ModelOptions::default());
/// let mut lines = Lines(0);
/// model.walk(&mut lines);
/// assert_eq!(lines.0, 5);
/// // The same is written for a program that is no part of this one.
/// let xml = model.write(TextFormat::Xml);
/// assert_eq!(xml.matches("<line ").count(), 5);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default)]
pub struct TextModel {
    /// Each page's model, [`Page::text_model`]'s, in document order.
    pub pages: Vec<ModelPage>,
    /// What the pages were read with, and how a walk cuts their spans.
    pub options: ModelOptions,
}

/// What a walk does after a node's begun call ([`TextWalker`]).
///
/// A search that ends where it has found something:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 20.0, 20.0, 170.0, "Rates");
/// #     page.text(b"F1", 12.0, 20.0, 140.0, "Water is 31.20.");
/// #     page.text(b"F1", 12.0, 20.0, 120.0, "It is due on 9 March.");
/// # });
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 20.0, 20.0, 170.0, "Appeals");
/// #     page.text(b"F1", 12.0, 20.0, 140.0, "Write to the office.");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{ModelOptions, TextLine, TextWalker, Walk};
///
/// struct Find {
///     looked_at: usize,
///     found: Option<String>,
/// }
///
/// impl TextWalker for Find {
///     fn begin_line(&mut self, line: &TextLine) -> Walk {
///         self.looked_at += 1;
///         if line.text.contains("due") {
///             self.found = Some(line.text.clone());
///             return Walk::Stop;
///         }
///         Walk::SkipChildren
///     }
/// }
///
/// let mut find = Find { looked_at: 0, found: None };
/// document.text_model(0..2, &ModelOptions::default()).walk(&mut find);
/// assert_eq!(find.found.as_deref(), Some("It is due on 9 March."));
/// assert_eq!(find.looked_at, 3);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Walk {
    /// Visits the node's children, then makes its ended call.
    #[default]
    Continue,
    /// Visits none of the node's children, and makes its ended call.
    SkipChildren,
    /// Makes no further call: no child, no ended call of this node or of any
    /// node still open, and no other node.
    Stop,
}

/// A run of a line's characters sharing a font name and a size, as the
/// writers cut a line into spans ([`tinker_pdf_content::serialize::span_ranges`]),
/// handed to a [`TextWalker`], and by [`TextSpan::of`] to whoever goes through
/// a model in loops of its own.
///
/// A line as HTML, with its bold words marked:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_base_font(b"F2", b"Helvetica-Bold");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 160.0, "Pay by ");
/// #     page.text(b"F2", 12.0, 59.35, 160.0, "9 March");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{TextLine, TextSpan};
///
/// fn marked(line: &TextLine) -> String {
///     let part = |span: &TextSpan<'_>| {
///         let text: String = span.chars.iter().map(|c| c.text.as_str()).collect();
///         match span.font.is_some_and(|font| font.contains("Bold")) {
///             true => format!("<b>{text}</b>"),
///             false => text,
///         }
///     };
///     TextSpan::of(line, false).iter().map(part).collect()
/// }
///
/// let text = document.page(0).ok_or("a page")?.text();
/// assert_eq!(marked(&text.blocks()[0].lines[0]), "Pay by <b>9 March</b>");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug)]
pub struct TextSpan<'a> {
    /// The font its characters were shown in, [`TextChar::font`].
    pub font: Option<&'a Arc<str>>,
    /// Their size, [`TextChar::size`].
    pub size: f64,
    /// Its characters, consecutive on their line.
    pub chars: &'a [TextChar],
}

impl<'a> TextSpan<'a> {
    /// The spans of a line, in order, `unmerged` as
    /// [`ModelOptions::unmerged_spans`]: what a walk hands its walker.
    #[must_use]
    pub fn of(line: &'a TextLine, unmerged: bool) -> Vec<TextSpan<'a>> {
        let spans = WriterOptions {
            unmerged_spans: unmerged,
            ..WriterOptions::default()
        };
        spans_of(line, &spans).collect()
    }
}

fn spans_of<'a>(line: &'a TextLine, options: &WriterOptions) -> impl Iterator<Item = TextSpan<'a>> {
    let ranges = span_ranges(line, options).into_iter();
    ranges.filter_map(|range| {
        let chars = line.chars.get(range)?;
        let first = chars.first()?;
        Some(TextSpan {
            font: first.font.as_ref(),
            size: first.size,
            chars,
        })
    })
}

/// A visitor of a [`TextModel`] ([`TextModel::walk`]): told of each page,
/// text block, line, span, character and vector block as it begins and as it
/// ends, in the order the model holds them. Each begun call answers with what
/// the walk does next ([`Walk`]); every call has a default that does nothing
/// and continues, so a walker implements the ones it reads.
///
/// The headings of a document, by how large their letters are:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 20.0, 20.0, 170.0, "Rates");
/// #     page.text(b"F1", 12.0, 20.0, 140.0, "Water is 31.20.");
/// #     page.text(b"F1", 12.0, 20.0, 120.0, "It is due on 9 March.");
/// # });
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 20.0, 20.0, 170.0, "Appeals");
/// #     page.text(b"F1", 12.0, 20.0, 140.0, "Write to the office.");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{ModelOptions, ModelPage, TextLine, TextWalker, Walk};
///
/// /// Each large line with the page that it is on, from 1.
/// #[derive(Default)]
/// struct Headings {
///     page: u32,
///     found: Vec<(u32, String)>,
/// }
///
/// impl TextWalker for Headings {
///     fn begin_page(&mut self, page: &ModelPage) -> Walk {
///         self.page = page.index + 1;
///         Walk::Continue
///     }
///
///     fn begin_line(&mut self, line: &TextLine) -> Walk {
///         if line.chars.iter().any(|c| c.size >= 18.0) {
///             self.found.push((self.page, line.text.clone()));
///         }
///         Walk::SkipChildren
///     }
/// }
///
/// let mut headings = Headings::default();
/// document.text_model(0..2, &ModelOptions::default()).walk(&mut headings);
/// assert_eq!(headings.found, [(1, "Rates".to_owned()), (2, "Appeals".to_owned())]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub trait TextWalker {
    /// A page begins.
    fn begin_page(&mut self, page: &ModelPage) -> Walk {
        let _ = page;
        Walk::Continue
    }

    /// A page ends.
    fn end_page(&mut self, page: &ModelPage) {
        let _ = page;
    }

    /// A text block begins.
    fn begin_block(&mut self, block: &TextBlock) -> Walk {
        let _ = block;
        Walk::Continue
    }

    /// A text block ends.
    fn end_block(&mut self, block: &TextBlock) {
        let _ = block;
    }

    /// A line begins.
    fn begin_line(&mut self, line: &TextLine) -> Walk {
        let _ = line;
        Walk::Continue
    }

    /// A line ends.
    fn end_line(&mut self, line: &TextLine) {
        let _ = line;
    }

    /// A span begins.
    fn begin_span(&mut self, span: &TextSpan<'_>) -> Walk {
        let _ = span;
        Walk::Continue
    }

    /// A span ends.
    fn end_span(&mut self, span: &TextSpan<'_>) {
        let _ = span;
    }

    /// A character begins; it has no children, so
    /// [`Walk::SkipChildren`] is [`Walk::Continue`] here.
    fn begin_char(&mut self, c: &TextChar) -> Walk {
        let _ = c;
        Walk::Continue
    }

    /// A character ends.
    fn end_char(&mut self, c: &TextChar) {
        let _ = c;
    }

    /// A vector block begins; it has no children, so
    /// [`Walk::SkipChildren`] is [`Walk::Continue`] here.
    fn begin_vector(&mut self, vector: &VectorBlock) -> Walk {
        let _ = vector;
        Walk::Continue
    }

    /// A vector block ends.
    fn end_vector(&mut self, vector: &VectorBlock) {
        let _ = vector;
    }
}

/// One page's model (`docs/design/structured-text.md`): its text and the
/// vector graphics it paints, as [`Page::text_model`] builds them.
///
/// What stands over a rule that crosses a page, and what under it:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 160.0, "The rate is 31.20.");
/// #     page.raw(b"0.5 w 20 120 m 280 120 l S");
/// #     page.text(b"F1", 12.0, 20.0, 80.0, "Paid at the office.");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{ModelOptions, ModelPage, VectorFlags};
///
/// let page: ModelPage = document.page(0).ok_or("a page")?.text_model(&ModelOptions::default());
/// let is_rule = |block: &&tinker_pdf::VectorBlock| block.flags.contains(VectorFlags::RULE);
/// let rule = page.vectors.iter().find(is_rule).ok_or("a rule")?;
/// // It was drawn after this block of the text, and before the next one.
/// let over = rule.after.ok_or("text over it")?;
/// let first_line = |block: usize| page.text.blocks()[block].lines[0].text.as_str();
/// assert_eq!(first_line(over), "The rate is 31.20.");
/// assert_eq!(first_line(over + 1), "Paid at the office.");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct ModelPage {
    /// The page's zero-based index in its document.
    pub index: u32,
    /// Where the page's text sits: [`Page::text_frame`].
    pub frame: PageFrame,
    /// The page's text, [`Page::text_with`]'s for the model's text options,
    /// its characters flagged [`CharFlags::UNDERLINE`] and
    /// [`CharFlags::STRIKE_OUT`] where its vector blocks decorate them.
    pub text: TextPage,
    /// Each path the page paints, as a block, abutting rules merged, in the
    /// order painted: at most [`MAX_VECTOR_BLOCKS`], and none on a page that
    /// paints more.
    pub vectors: Vec<VectorBlock>,
    /// What building the model had to tolerate.
    pub warnings: Vec<ModelWarning>,
}

/// One path a page paints, or rules it paints end to end
/// (`docs/design/structured-text.md`, "Vector blocks").
///
/// How high the bars of a chart are:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.raw(b"0.4 g 40 40 30 60 re f 90 40 30 105 re f 140 40 30 85 re f");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{ModelOptions, VectorBlock};
///
/// let page = document.page(0).ok_or("a page")?.text_model(&ModelOptions::default());
/// let height = |bar: &VectorBlock| bar.bbox.3 - bar.bbox.1;
/// let heights: Vec<f64> = page.vectors.iter().map(height).collect();
/// assert_eq!(heights, [60.0, 105.0, 85.0]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VectorBlock {
    /// The enclosing rectangle of the path's points, `(x0, y0, x1, y1)` in
    /// default user space: control points included, a stroked path's grown
    /// by half its device width on every side, and cut to the rectangular
    /// clip in force; for merged rules, the union of theirs.
    pub bbox: (f64, f64, f64, f64),
    /// What the path is and how it was painted.
    pub flags: VectorFlags,
    /// The text block this one stands after, an index into
    /// [`TextPage::blocks`] of [`ModelPage::text`]: the block holding the
    /// last glyph shown before the path was painted, or `None` where none
    /// was, which stands before every text block.
    pub after: Option<usize>,
}

/// What a vector block is and how it was painted, a bit a flag
/// (`docs/design/structured-text.md`, "Vector blocks").
///
/// What a reader of a page's text wants to know of what is drawn round it:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 160.0, "Pay by 9 March");
/// #     page.raw(b"0.6 w 20 158 m 104 158 l S");
/// #     page.text(b"F1", 12.0, 20.0, 130.0, "Not in cash");
/// #     page.raw(b"0.6 w 20 133.6 m 82 133.6 l S");
/// #     page.raw(b"1 1 0 rg 20 97 80 12 re f 0 g");
/// #     page.text(b"F1", 12.0, 20.0, 100.0, "Keep this note");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{ModelOptions, VectorFlags};
///
/// let page = document.page(0).ok_or("a page")?.text_model(&ModelOptions::default());
/// let of =
///     |flag: VectorFlags| page.vectors.iter().filter(|block| block.flags.contains(flag)).count();
/// assert_eq!(of(VectorFlags::UNDERLINE), 1);
/// assert_eq!(of(VectorFlags::STRIKE_OUT), 1);
/// assert_eq!(of(VectorFlags::HIGHLIGHT), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// What of the page's drawing is its own, for a chart that is taken out of it:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.raw(b"40 40 60 60 re f");
/// # });
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.raw(b"2 w 120 40 60 60 re S");
/// # });
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.raw(b"/Artifact BMC 0.5 w 20 20 m 280 20 l S EMC");
/// # });
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.raw(b"q 240 70 m 270 100 l 240 130 l h W n 200 60 80 80 re f Q");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{ModelOptions, VectorFlags};
///
/// // Each page has one of them: a square, the same in outline, the rule over a page's foot, and
/// // a square that shows through a triangle.
/// let flags = document.text_model(0..4, &ModelOptions::default());
/// let flags: Vec<VectorFlags> = flags.pages.iter().map(|page| page.vectors[0].flags).collect();
/// let square = VectorFlags::RECTANGLE;
/// assert_eq!(flags[0], square.union(VectorFlags::FILLED));
/// assert_eq!(flags[1], square.union(VectorFlags::STROKED));
/// assert!(flags[2].contains(VectorFlags::ARTIFACT.union(VectorFlags::RULE)));
/// assert!(flags[3].contains(VectorFlags::CLIP_UNKNOWN));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// They are kept beside a drawing as one number:
///
/// ```
/// use tinker_pdf::VectorFlags;
///
/// let mut wanted = VectorFlags::UNDERLINE;
/// wanted.insert(VectorFlags::HIGHLIGHT);
/// let kept: u16 = wanted.bits();
/// assert_eq!(VectorFlags::from_bits(kept), wanted);
/// assert!(wanted.contains(VectorFlags::UNDERLINE) && !wanted.contains(VectorFlags::STRIKE_OUT));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct VectorFlags(u16);

impl VectorFlags {
    /// Filled (8.5.3.3).
    pub const FILLED: VectorFlags = VectorFlags(1);
    /// Stroked (8.5.3.2).
    pub const STROKED: VectorFlags = VectorFlags(1 << 1);
    /// One subpath of four straight sides meeting at right angles, at any
    /// turn.
    pub const RECTANGLE: VectorFlags = VectorFlags(1 << 2);
    /// A straight segment stroked no wider than 2 units of default user
    /// space, or a filled rectangle whose shorter side is 2 or less; or such
    /// rules painted end to end, merged.
    pub const RULE: VectorFlags = VectorFlags(1 << 3);
    /// Under a line's text, in the band below its baseline: its characters
    /// are [`CharFlags::UNDERLINE`].
    pub const UNDERLINE: VectorFlags = VectorFlags(1 << 4);
    /// Through the middle of a line's text: its characters are
    /// [`CharFlags::STRIKE_OUT`].
    pub const STRIKE_OUT: VectorFlags = VectorFlags(1 << 5);
    /// A filled rectangle behind a line's text, covering its x-height.
    pub const HIGHLIGHT: VectorFlags = VectorFlags(1 << 6);
    /// Painted inside an `/Artifact` scope (14.8.2.2).
    pub const ARTIFACT: VectorFlags = VectorFlags(1 << 7);
    /// Painted under a clip that is no rectangle, which this reading does not
    /// intersect: kept whole, whether all of it shows not known.
    pub const CLIP_UNKNOWN: VectorFlags = VectorFlags(1 << 8);

    /// The flags as one number, a bit a flag: [`VectorFlags::FILLED`] is 1,
    /// and each after it twice the one before.
    #[must_use]
    pub fn bits(self) -> u16 {
        self.0
    }

    /// The flags a number that [`VectorFlags::bits`] gave has. A bit that is
    /// no flag's says nothing.
    #[must_use]
    pub fn from_bits(bits: u16) -> VectorFlags {
        VectorFlags(bits)
    }

    /// Whether every flag of `other` is set here.
    #[must_use]
    pub fn contains(self, other: VectorFlags) -> bool {
        self.0 & other.0 == other.0
    }

    /// Sets every flag of `other`.
    pub fn insert(&mut self, other: VectorFlags) {
        self.0 |= other.0;
    }

    /// The flags of both.
    #[must_use]
    pub fn union(self, other: VectorFlags) -> VectorFlags {
        VectorFlags(self.0 | other.0)
    }

    /// The flags set in both.
    fn both(self, other: VectorFlags) -> VectorFlags {
        VectorFlags(self.0 & other.0)
    }

    /// The names of the flags set here, as the writers write them, in
    /// [`VECTOR_FLAG_NAMES`]' order.
    fn names(self) -> impl Iterator<Item = &'static str> {
        VECTOR_FLAG_NAMES
            .iter()
            .filter(move |(flag, _)| self.contains(*flag))
            .map(|(_, name)| *name)
    }
}

/// The names a vector block's flags are written by, in the order they are
/// written (`docs/design/structured-text.md`, "The format").
const VECTOR_FLAG_NAMES: [(VectorFlags, &str); 9] = [
    (VectorFlags::FILLED, "filled"),
    (VectorFlags::STROKED, "stroked"),
    (VectorFlags::RECTANGLE, "rectangle"),
    (VectorFlags::RULE, "rule"),
    (VectorFlags::UNDERLINE, "underline"),
    (VectorFlags::STRIKE_OUT, "strike-out"),
    (VectorFlags::HIGHLIGHT, "highlight"),
    (VectorFlags::ARTIFACT, "artifact"),
    (VectorFlags::CLIP_UNKNOWN, "clip-unknown"),
];

/// Something building a page's model could not do exactly.
///
/// ```
/// # let stars = (0..=tinker_pdf::MAX_VECTOR_BLOCKS).map(|n| (n % 200 * 3, n / 200 * 3));
/// # let stars: String = stars.map(|(x, y)| format!("{x} {y} 1 1 re f ")).collect();
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(600.0, 300.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 270.0, "The sky in March");
/// #     page.raw(stars.as_bytes());
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{ModelOptions, ModelWarning};
///
/// // A chart of the sky, each star of which is a path of its own.
/// let page = document.page(0).ok_or("a page")?.text_model(&ModelOptions::default());
/// let ModelWarning::TooManyVectorBlocks { drawn } = page.warnings[0];
/// assert_eq!(drawn, 16_385);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// Remedy: raise `reading.max_vector_blocks`, of `OpenOptions::limits`, or read
/// the paths by themselves with `Page::vector_data`. The text is whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelWarning {
    /// The page painted more paths than [`MAX_VECTOR_BLOCKS`], so it keeps no
    /// vector block rather than a first part of them; its text is read as
    /// ever.
    TooManyVectorBlocks {
        /// How many it painted.
        drawn: usize,
    },
}

impl Page {
    /// The page's model (`docs/design/structured-text.md`): its text, read as
    /// [`Page::text_with`] reads it with `options.text`, and each path it
    /// paints as a [`VectorBlock`], abutting rules merged, each standing
    /// after the text block holding the last glyph shown before it, and
    /// classified against the text it meets: an underline or a strike-out
    /// flags the characters it decorates, in the model's text alone.
    ///
    /// The page is interpreted once, into a tee that hands the text device
    /// what it reads and keeps the paths beside it; [`Page::text`] keeps
    /// none.
    ///
    /// The words of a page that are underlined:
    ///
    /// ```
    /// # let mut builder = tinker_pdf::DocumentBuilder::new();
    /// # builder.add_base_font(b"F1", b"Helvetica");
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.text(b"F1", 12.0, 20.0, 160.0, "Pay by 9 March");
    /// #     page.raw(b"0.6 w 20 158 m 104 158 l S");
    /// #     page.text(b"F1", 12.0, 20.0, 130.0, "Not in cash");
    /// #     page.raw(b"0.6 w 20 133.6 m 82 133.6 l S");
    /// #     page.raw(b"1 1 0 rg 20 97 80 12 re f 0 g");
    /// #     page.text(b"F1", 12.0, 20.0, 100.0, "Keep this note");
    /// # });
    /// # let document = tinker_pdf::Document::open(builder.finish())?;
    /// use tinker_pdf::{CharFlags, ModelOptions};
    ///
    /// let page = document.page(0).ok_or("a page")?.text_model(&ModelOptions::default());
    /// let lines = page.text.blocks().iter().flat_map(|block| &block.lines);
    /// let chars = lines.flat_map(|line| &line.chars);
    /// let is_underlined = |c: &&tinker_pdf::TextChar| c.flags.contains(CharFlags::UNDERLINE);
    /// let text: String = chars.filter(is_underlined).map(|c| c.text.as_str()).collect();
    /// assert_eq!(text, "Pay by 9 March");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn text_model(&self, options: &ModelOptions) -> ModelPage {
        let (text, held, painted) = observe::read_model(self, &options.text);
        let mut text = self.text_in_order(text, &options.text);
        let (mut blocks, warnings) = painted.into_drawn();
        // Read with the em box, as every decision is, before a box option's
        // boxes go in.
        decorate(&mut blocks, &mut text);
        let text = self.text_in_boxes(text, held, &options.text);
        let vectors = placed(&blocks, &text);
        ModelPage {
            index: self.index(),
            frame: self.text_frame(),
            text,
            vectors,
            warnings,
        }
    }
}

impl Document {
    /// The model of each page of `pages` that exists, in document order, as
    /// [`Page::text_model`] builds it with `options`: one value
    /// (`docs/design/structured-text.md`, "The model and its walker").
    ///
    /// A range reaching past the document's last page is cut to it. The pages
    /// are read on the threads `options.text.parallelism` names, each on its
    /// thread as it is read alone, as [`Document::text_pages`] reads them, and
    /// handed back in page order, so the model is the serial one.
    ///
    /// ```
    /// # let mut builder = tinker_pdf::DocumentBuilder::new();
    /// # builder.add_base_font(b"F1", b"Helvetica");
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.text(b"F1", 20.0, 20.0, 170.0, "Rates");
    /// #     page.text(b"F1", 12.0, 20.0, 140.0, "Water is 31.20.");
    /// #     page.text(b"F1", 12.0, 20.0, 120.0, "It is due on 9 March.");
    /// # });
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.text(b"F1", 20.0, 20.0, 170.0, "Appeals");
    /// #     page.text(b"F1", 12.0, 20.0, 140.0, "Write to the office.");
    /// # });
    /// # let document = tinker_pdf::Document::open(builder.finish())?;
    /// use tinker_pdf::ModelOptions;
    ///
    /// // What there is of these pages, which is one.
    /// let model = document.text_model(1..10, &ModelOptions::default());
    /// assert_eq!(model.pages.len(), 1);
    /// assert_eq!((model.pages[0].index, model.pages[0].text.lines().len()), (1, 2));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn text_model(&self, pages: Range<u32>, options: &ModelOptions) -> TextModel {
        let end = pages.end.min(self.page_count());
        let page_options = ModelOptions {
            text: TextOptions {
                parallelism: Parallelism::Serial,
                ..options.text
            },
            ..*options
        };
        let mut models = Vec::new();
        self.walk_pages(
            pages.start..end,
            options.text.parallelism,
            |_, page| page.map(|page| page.text_model(&page_options)),
            |_, model| models.extend(model),
        );
        TextModel {
            pages: models,
            options: *options,
        }
    }
}

impl TextModel {
    /// Visits the model with `walker`, in order: each page, its text blocks
    /// with its vector blocks standing where [`VectorBlock::after`] puts
    /// them, each block's lines, each line's spans as the writers cut them
    /// under [`ModelOptions::unmerged_spans`], and each span's characters —
    /// each node with a begun and an ended call, as each begun call's
    /// [`Walk`] allows.
    pub fn walk(&self, walker: &mut impl TextWalker) {
        let spans = WriterOptions {
            unmerged_spans: self.options.unmerged_spans,
            ..WriterOptions::default()
        };
        for page in &self.pages {
            if walk_page(walker, page, &spans) == Flow::Stopped {
                return;
            }
        }
    }

    /// The model written in `format`: one [`TextWriter`] walking it
    /// ([`TextModel::walk`]), each page's text as [`TextWriter::page`]
    /// writes it, its spans cut under [`ModelOptions::unmerged_spans`], and
    /// its vector blocks and the model's warnings beside it
    /// (`docs/design/structured-text.md`, "The format"). A page with no
    /// vector block and no warning of the model's is written as
    /// [`TextWriter::page`] writes its text, to the byte.
    #[must_use]
    pub fn write(&self, format: TextFormat) -> String {
        let mut writer = TextWriter::new(format);
        self.walk(&mut writer);
        writer.finish()
    }
}

/// **The writers are one walker** (`docs/design/structured-text.md`, "The
/// model and its walker"): a writer walking a model writes each node as it
/// begins and ends, by the calls it writes a page with
/// ([`tinker_pdf_content::serialize::walk`]), and goes on into every node.
/// The spans are the walk's, whatever the writer's own
/// [`WriterOptions::unmerged_spans`] says, and no image block is written,
/// since the model holds none. Each vector block is written after its page's
/// text blocks, in the order visited, and the model's warning after the
/// page's text warnings.
impl TextWalker for TextWriter {
    fn begin_page(&mut self, page: &ModelPage) -> Walk {
        walk::begin_page(self, &page.frame);
        Walk::Continue
    }

    fn end_page(&mut self, page: &ModelPage) {
        let drawn = page
            .warnings
            .iter()
            .map(|warning| match warning {
                ModelWarning::TooManyVectorBlocks { drawn } => *drawn,
            })
            .next();
        walk::end_page(self, &page.text.warnings, None, drawn);
    }

    fn begin_block(&mut self, block: &TextBlock) -> Walk {
        walk::begin_block(self, block);
        Walk::Continue
    }

    fn end_block(&mut self, _: &TextBlock) {
        walk::end_block(self);
    }

    fn begin_line(&mut self, line: &TextLine) -> Walk {
        walk::begin_line(self, line);
        Walk::Continue
    }

    fn end_line(&mut self, _: &TextLine) {
        walk::end_line(self);
    }

    fn begin_span(&mut self, span: &TextSpan<'_>) -> Walk {
        walk::begin_span(self, span.chars);
        Walk::Continue
    }

    fn end_span(&mut self, _: &TextSpan<'_>) {
        walk::end_span(self);
    }

    fn begin_char(&mut self, c: &TextChar) -> Walk {
        walk::character(self, c);
        Walk::Continue
    }

    fn begin_vector(&mut self, vector: &VectorBlock) -> Walk {
        walk::vector(self, vector.bbox, vector.flags.names(), vector.after);
        Walk::Continue
    }
}

/// Whether a walk goes on after a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    Going,
    Stopped,
}

#[cfg(test)]
thread_local! {
    /// The calls a walk made to its walker, begun and ended, on this thread.
    static WALK_CALLS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// One call a walk makes to its walker: counted only under `cfg(test)`, where
/// a test holds a walk to one begun and one ended call a node.
#[inline]
fn call() {
    #[cfg(test)]
    WALK_CALLS.with(|calls| calls.set(calls.get().saturating_add(1)));
}

/// Visits one node: its begun call, `begin`; its children, `children`,
/// where that answers [`Walk::Continue`]; and its ended call, `end`, unless
/// the walk stopped.
fn visit<W: TextWalker + ?Sized>(
    walker: &mut W,
    begin: impl FnOnce(&mut W) -> Walk,
    children: impl FnOnce(&mut W) -> Flow,
    end: impl FnOnce(&mut W),
) -> Flow {
    call();
    match begin(walker) {
        Walk::Stop => return Flow::Stopped,
        Walk::SkipChildren => {}
        Walk::Continue => {
            if children(walker) == Flow::Stopped {
                return Flow::Stopped;
            }
        }
    }
    call();
    end(walker);
    Flow::Going
}

fn walk_page<W: TextWalker + ?Sized>(
    walker: &mut W,
    page: &ModelPage,
    spans: &WriterOptions,
) -> Flow {
    visit(
        walker,
        |walker| walker.begin_page(page),
        |walker| {
            let blocks = page.text.blocks();
            // Each vector block's place among the text blocks: before every
            // one, after the one it names, or after the last where it names
            // none of the page's; in the order painted.
            let mut vectors: Vec<(usize, &VectorBlock)> = page
                .vectors
                .iter()
                .map(|vector| {
                    let place = vector
                        .after
                        .map_or(0, |after| after.saturating_add(1).min(blocks.len()));
                    (place, vector)
                })
                .collect();
            vectors.sort_by_key(|(place, _)| *place);
            let mut vectors = vectors.into_iter().peekable();
            for place in 0..=blocks.len() {
                if let Some(block) = place.checked_sub(1).and_then(|at| blocks.get(at)) {
                    if walk_block(walker, block, spans) == Flow::Stopped {
                        return Flow::Stopped;
                    }
                }
                while let Some((_, vector)) = vectors.next_if(|(at, _)| *at == place) {
                    if walk_vector(walker, vector) == Flow::Stopped {
                        return Flow::Stopped;
                    }
                }
            }
            Flow::Going
        },
        |walker| walker.end_page(page),
    )
}

fn walk_block<W: TextWalker + ?Sized>(
    walker: &mut W,
    block: &TextBlock,
    spans: &WriterOptions,
) -> Flow {
    visit(
        walker,
        |walker| walker.begin_block(block),
        |walker| {
            for line in &block.lines {
                if walk_line(walker, line, spans) == Flow::Stopped {
                    return Flow::Stopped;
                }
            }
            Flow::Going
        },
        |walker| walker.end_block(block),
    )
}

fn walk_line<W: TextWalker + ?Sized>(
    walker: &mut W,
    line: &TextLine,
    spans: &WriterOptions,
) -> Flow {
    visit(
        walker,
        |walker| walker.begin_line(line),
        |walker| {
            for span in spans_of(line, spans) {
                if walk_span(walker, &span) == Flow::Stopped {
                    return Flow::Stopped;
                }
            }
            Flow::Going
        },
        |walker| walker.end_line(line),
    )
}

fn walk_span<W: TextWalker + ?Sized>(walker: &mut W, span: &TextSpan<'_>) -> Flow {
    visit(
        walker,
        |walker| walker.begin_span(span),
        |walker| {
            for c in span.chars {
                let flow = visit(
                    walker,
                    |walker| walker.begin_char(c),
                    |_| Flow::Going,
                    |walker| walker.end_char(c),
                );
                if flow == Flow::Stopped {
                    return Flow::Stopped;
                }
            }
            Flow::Going
        },
        |walker| walker.end_span(span),
    )
}

fn walk_vector<W: TextWalker + ?Sized>(walker: &mut W, vector: &VectorBlock) -> Flow {
    visit(
        walker,
        |walker| walker.begin_vector(vector),
        |_| Flow::Going,
        |walker| walker.end_vector(vector),
    )
}

/// What the observer knows of the moment a path is painted.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Paint {
    /// The clip in force, the text device's
    /// ([`tinker_pdf_content::TextDevice::clip`]).
    pub clip: Clip,
    /// How many glyphs the page had shown: the next one's place,
    /// [`TextChar::glyph`](crate::TextChar::glyph).
    pub shown: u32,
    /// Whether an `/Artifact` scope is open.
    pub artifact: bool,
}

/// The paths a page paints, as the observer's tee hands them over for the
/// model, each made a block as it is painted.
#[derive(Debug)]
pub(crate) struct Painted {
    /// The blocks kept, in the order painted: at most `most`.
    blocks: Vec<Drawn>,
    /// How many of them the page's document may have, [`MAX_VECTOR_BLOCKS`]
    /// where nobody set another number.
    most: usize,
    /// How many blocks the page painted, counted past the cap.
    drawn: usize,
    /// A fill not yet made a block, held in case a stroke of the same
    /// segments follows it at once: what it was painted under, and whether
    /// its colour inks — is not white.
    pending: Option<(Paint, bool)>,
    /// The pending fill's path.
    path: Vec<PathSegment>,
}

impl Painted {
    /// A collector of `most` blocks.
    pub(crate) fn within(most: usize) -> Painted {
        Painted {
            blocks: Vec::new(),
            most,
            drawn: 0,
            pending: None,
            path: Vec::new(),
        }
    }

    /// A path filled: held until the next call says whether a stroke of the
    /// same segments follows it at once.
    pub(crate) fn fill(&mut self, path: &[PathSegment], state: &GraphicsState, paint: Paint) {
        self.flush();
        self.path.clear();
        self.path.extend_from_slice(path);
        self.pending = Some((paint, !observe::white(state)));
    }

    /// A path stroked: one block with the fill before it where that filled
    /// the same segments, and a block of its own otherwise.
    pub(crate) fn stroke(&mut self, path: &[PathSegment], state: &GraphicsState, paint: Paint) {
        let stroke = Stroke::of(state);
        match self.pending.take() {
            Some((filled, inked)) if self.path.as_slice() == path => {
                let block = Drawn::of(path, Some(inked), Some(stroke), filled);
                self.keep(block);
            }
            pending => {
                self.pending = pending;
                self.flush();
                let block = Drawn::of(path, None, Some(stroke), paint);
                self.keep(block);
            }
        }
    }

    /// Any other call: a fill held is no fill of a `B`, and is a block of
    /// its own.
    pub(crate) fn flush(&mut self) {
        if let Some((paint, inked)) = self.pending.take() {
            let block = Drawn::of(&self.path, Some(inked), None, paint);
            self.keep(block);
        }
    }

    /// Counts `block`, where the page shows one, and keeps it under the cap.
    fn keep(&mut self, block: Option<Drawn>) {
        if let Some(block) = block {
            self.drawn = self.drawn.saturating_add(1);
            if self.blocks.len() < self.most {
                self.blocks.push(block);
            }
        }
    }

    /// The page's blocks, abutting rules merged, in the order painted; and
    /// what the model had to tolerate. None past the cap.
    fn into_drawn(mut self) -> (Vec<Drawn>, Vec<ModelWarning>) {
        self.flush();
        if self.drawn > self.most {
            return (
                Vec::new(),
                vec![ModelWarning::TooManyVectorBlocks { drawn: self.drawn }],
            );
        }
        (merge_rules(self.blocks), Vec::new())
    }
}

/// `blocks` as the model's vector blocks, each standing after the block of
/// `text` its painting follows.
fn placed(blocks: &[Drawn], text: &TextPage) -> Vec<VectorBlock> {
    let places = glyph_places(text);
    blocks
        .iter()
        .map(|block| VectorBlock {
            bbox: block.bbox,
            flags: block.flags,
            after: standing_after(&places, block.shown),
        })
        .collect()
}

/// Each glyph's place among those the page showed
/// ([`TextChar::glyph`](crate::TextChar::glyph)), with the index of the text
/// block holding its character, in order of place.
fn glyph_places(text: &TextPage) -> Vec<(u32, usize)> {
    let mut places: Vec<(u32, usize)> = text
        .blocks()
        .iter()
        .enumerate()
        .flat_map(|(at, block)| {
            block
                .lines
                .iter()
                .flat_map(|line| line.chars.iter())
                .filter_map(move |c| c.glyph.map(|glyph| (glyph, at)))
        })
        .collect();
    places.sort_unstable();
    places
}

/// The text block a vector block painted when `shown` glyphs had been shown
/// stands after: the one holding the last glyph shown before it, `None`
/// where no glyph a character holds was.
fn standing_after(places: &[(u32, usize)], shown: u32) -> Option<usize> {
    let before = places.partition_point(|(glyph, _)| *glyph < shown);
    before
        .checked_sub(1)
        .and_then(|last| places.get(last))
        .map(|(_, block)| *block)
}

/// How a path was stroked: its width in device space, the line width carried
/// by the CTM's expansion as the observer reads a rule's, and its cap.
#[derive(Clone, Copy, Debug)]
struct Stroke {
    width: f64,
    cap: LineCap,
}

impl Stroke {
    fn of(state: &GraphicsState) -> Stroke {
        Stroke {
            width: state.line_width.abs() * state.ctm.expansion(),
            cap: state.line_cap,
        }
    }
}

/// A painted path as a block, before rules are merged.
#[derive(Clone, Debug)]
struct Drawn {
    /// `(x0, y0, x1, y1)`, cut to the clip.
    bbox: (f64, f64, f64, f64),
    flags: VectorFlags,
    /// Its centre line and width, where it is a rectangle or a stroked
    /// straight segment and the clip left the band one.
    band: Option<Band>,
    /// Whether it is filled in a colour that is not white.
    inked: bool,
    /// How many glyphs the page had shown when it was painted.
    shown: u32,
}

impl Drawn {
    /// The block `path` paints, filled where `fill` says whether its colour
    /// inks, stroked as `stroke` says where it is one, under `paint`: `None`
    /// where the page shows nothing of it — a path of no point, a coordinate
    /// or a width that is no number, or a box the clip leaves empty.
    fn of(
        path: &[PathSegment],
        fill: Option<bool>,
        stroke: Option<Stroke>,
        paint: Paint,
    ) -> Option<Drawn> {
        let filled = fill.is_some();
        let (x0, y0, x1, y1) = points_bounds(path)?;
        let width = match stroke {
            Some(stroke) if !stroke.width.is_finite() => return None,
            Some(stroke) => stroke.width,
            None => 0.0,
        };
        let half = width / 2.0;
        let mut bbox = (x0 - half, y0 - half, x1 + half, y1 + half);
        let mut flags = VectorFlags::default();
        if filled {
            flags.insert(VectorFlags::FILLED);
        }
        if stroke.is_some() {
            flags.insert(VectorFlags::STROKED);
        }
        let mut band = None;
        match shape(path) {
            Shape::Rectangle(corners, closed) if filled || closed => {
                flags.insert(VectorFlags::RECTANGLE);
                if let Some(rectangle) = Band::of_rectangle(&corners) {
                    if filled && rectangle.width <= RULE_MAX_WIDTH {
                        flags.insert(VectorFlags::RULE);
                    }
                    band = Some(rectangle.grown(width));
                }
            }
            Shape::Straight(from, to) => {
                if let Some(stroke) = stroke {
                    let cap = if stroke.cap == LineCap::Butt {
                        0.0
                    } else {
                        half
                    };
                    if let Some(segment) = Band::new(from, to, width) {
                        if width <= RULE_MAX_WIDTH {
                            flags.insert(VectorFlags::RULE);
                        }
                        band = Some(segment.lengthened(cap));
                    }
                }
            }
            _ => {}
        }
        if paint.artifact {
            flags.insert(VectorFlags::ARTIFACT);
        }
        match paint.clip {
            Clip::Open => {}
            Clip::Shaped => flags.insert(VectorFlags::CLIP_UNKNOWN),
            Clip::Rect(cx0, cy0, cx1, cy1) => {
                bbox = (
                    bbox.0.max(cx0),
                    bbox.1.max(cy0),
                    bbox.2.min(cx1),
                    bbox.3.min(cy1),
                );
                // Nothing of it is left on the page; a box with a coordinate
                // that is no number is no box either.
                if !(bbox.0 <= bbox.2 && bbox.1 <= bbox.3) {
                    return None;
                }
                band = band.and_then(|band| band.cut((cx0, cy0, cx1, cy1)));
            }
        }
        Some(Drawn {
            bbox,
            flags,
            band,
            inked: fill == Some(true),
            shown: paint.shown,
        })
    }

    /// Its four corners: its band's where it has one, its box's otherwise.
    fn corners(&self) -> [(f64, f64); 4] {
        match self.band {
            Some(band) => band.corners(),
            None => {
                let (x0, y0, x1, y1) = self.bbox;
                [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
            }
        }
    }
}

/// The enclosing rectangle of every point of `path`, control points
/// included: `None` for a path of no point or with one that is no number.
fn points_bounds(path: &[PathSegment]) -> Option<(f64, f64, f64, f64)> {
    let mut bounds: Option<(f64, f64, f64, f64)> = None;
    for segment in path {
        let points: &[(f64, f64)] = &match *segment {
            PathSegment::MoveTo { x, y } | PathSegment::LineTo { x, y } => [(x, y); 3],
            PathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => [(x1, y1), (x2, y2), (x3, y3)],
            PathSegment::Close => continue,
        };
        for &(x, y) in points {
            if !(x.is_finite() && y.is_finite()) {
                return None;
            }
            bounds = Some(match bounds {
                None => (x, y, x, y),
                Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
            });
        }
    }
    bounds
}

/// What a path's one subpath is, as far as the flags go.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    /// Four straight sides meeting at right angles: the corners in order,
    /// and whether the subpath is closed — a `Close`, or a fourth side back
    /// to its start — so a stroke draws all four.
    Rectangle([(f64, f64); 4], bool),
    /// Straight segments whose points lie on one line: its two ends.
    Straight((f64, f64), (f64, f64)),
    /// Anything else: a curve, a bent line, more than one subpath.
    Other,
}

/// What `path` is: a rectangle at any turn, a straight segment, or neither.
fn shape(path: &[PathSegment]) -> Shape {
    let mut points: Vec<(f64, f64)> = Vec::new();
    let mut closed = false;
    for (at, segment) in path.iter().enumerate() {
        match *segment {
            PathSegment::MoveTo { x, y } if at == 0 => points.push((x, y)),
            // A rectangle has five points at the most and a straight segment
            // any number; past a `Close` a new subpath begins.
            PathSegment::LineTo { x, y } if at > 0 && !closed => points.push((x, y)),
            PathSegment::Close if at > 0 => closed = true,
            _ => return Shape::Other,
        }
    }
    if let Some(corners) = rectangle_corners(&points) {
        let back_to_start = points.len() == 5;
        return Shape::Rectangle(corners, closed || back_to_start);
    }
    straight(&points).map_or(Shape::Other, |(from, to)| Shape::Straight(from, to))
}

/// The four corners of `points` where they are a rectangle's, to
/// [`SHAPE_TOLERANCE`]: four of them, or five with the last back at the
/// first, making a parallelogram whose diagonals are equal, with no side
/// shorter than the tolerance.
fn rectangle_corners(points: &[(f64, f64)]) -> Option<[(f64, f64); 4]> {
    let corners: [(f64, f64); 4] = match points {
        [a, b, c, d] => [*a, *b, *c, *d],
        [a, b, c, d, e] if distance(*a, *e) <= SHAPE_TOLERANCE => [*a, *b, *c, *d],
        _ => return None,
    };
    let [a, b, c, d] = corners;
    // A parallelogram: its diagonals bisect each other.
    let parallelogram = distance((a.0 + c.0, a.1 + c.1), (b.0 + d.0, b.1 + d.1)) <= SHAPE_TOLERANCE;
    // With equal diagonals, its corners are right angles.
    let square_cornered = (distance(a, c) - distance(b, d)).abs() <= SHAPE_TOLERANCE;
    let sides = distance(a, b) > SHAPE_TOLERANCE && distance(b, c) > SHAPE_TOLERANCE;
    (parallelogram && square_cornered && sides).then_some(corners)
}

/// The two ends of `points` where they lie on one line, to
/// [`SHAPE_TOLERANCE`], and span more than it.
fn straight(points: &[(f64, f64)]) -> Option<((f64, f64), (f64, f64))> {
    let first = *points.first()?;
    let far = points
        .iter()
        .copied()
        .max_by(|a, b| distance(first, *a).total_cmp(&distance(first, *b)))?;
    let length = distance(first, far);
    if length.is_nan() || length <= SHAPE_TOLERANCE {
        return None;
    }
    let u = ((far.0 - first.0) / length, (far.1 - first.1) / length);
    let mut low = (0.0f64, first);
    let mut high = (0.0f64, first);
    for &p in points {
        let (dx, dy) = (p.0 - first.0, p.1 - first.1);
        if (dx * u.1 - dy * u.0).abs() > SHAPE_TOLERANCE {
            return None;
        }
        let along = dx * u.0 + dy * u.1;
        if along < low.0 {
            low = (along, p);
        }
        if along > high.0 {
            high = (along, p);
        }
    }
    Some((low.1, high.1))
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn dot(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

/// A rectangle as a centre line and a width, in a frame of its own: what a
/// rule is, and what the merging reads.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Band {
    /// The unit direction along: `x` positive, or `x` zero and `y` positive.
    u: (f64, f64),
    /// The centre line's extent along, from its nearer end to its further.
    lo: f64,
    hi: f64,
    /// The centre line's place across, along `(-u.1, u.0)`.
    at: f64,
    /// Its width across.
    width: f64,
}

impl Band {
    /// The band `width` wide whose centre line runs from `p` to `q`; `None`
    /// where they are one point.
    fn new(p: (f64, f64), q: (f64, f64), width: f64) -> Option<Band> {
        let length = distance(p, q);
        if !(length > 0.0 && length.is_finite()) {
            return None;
        }
        let mut u = ((q.0 - p.0) / length, (q.1 - p.1) / length);
        if u.0 < 0.0 || (u.0 == 0.0 && u.1 < 0.0) {
            u = (-u.0, -u.1);
        }
        let n = (-u.1, u.0);
        let (a, b) = (dot(p, u), dot(q, u));
        Some(Band {
            u,
            lo: a.min(b),
            hi: a.max(b),
            at: dot(p, n),
            width,
        })
    }

    /// A rectangle's band: along its longer sides, as wide as its shorter.
    fn of_rectangle(corners: &[(f64, f64); 4]) -> Option<Band> {
        let [a, b, c, d] = *corners;
        let mid = |p: (f64, f64), q: (f64, f64)| ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
        let (along, across) = (distance(a, b), distance(b, c));
        if along >= across {
            Band::new(mid(a, d), mid(b, c), across)
        } else {
            Band::new(mid(a, b), mid(d, c), along)
        }
    }

    /// Grown by `by` across and by half of it at each end: a stroke `by`
    /// wide round the rectangle it is.
    fn grown(self, by: f64) -> Band {
        Band {
            lo: self.lo - by / 2.0,
            hi: self.hi + by / 2.0,
            width: self.width + by,
            ..self
        }
    }

    /// Lengthened by `by` at each end.
    fn lengthened(self, by: f64) -> Band {
        Band {
            lo: self.lo - by,
            hi: self.hi + by,
            ..self
        }
    }

    /// The unit direction across.
    fn n(&self) -> (f64, f64) {
        (-self.u.1, self.u.0)
    }

    /// The point `s` along and `t` across.
    fn point(&self, s: f64, t: f64) -> (f64, f64) {
        let n = self.n();
        (s * self.u.0 + t * n.0, s * self.u.1 + t * n.1)
    }

    /// The centre line's two ends.
    fn ends(&self) -> ((f64, f64), (f64, f64)) {
        (self.point(self.lo, self.at), self.point(self.hi, self.at))
    }

    /// The centre line's middle.
    fn mid(&self) -> (f64, f64) {
        self.point((self.lo + self.hi) / 2.0, self.at)
    }

    fn length(&self) -> f64 {
        self.hi - self.lo
    }

    /// The four corners.
    fn corners(&self) -> [(f64, f64); 4] {
        let half = self.width / 2.0;
        [
            self.point(self.lo, self.at - half),
            self.point(self.hi, self.at - half),
            self.point(self.hi, self.at + half),
            self.point(self.lo, self.at + half),
        ]
    }

    /// What the rectangular clip `(x0, y0, x1, y1)` leaves of the band: all
    /// of it where every corner is inside, its intersection with the clip
    /// where it runs along an axis, and `None` where nothing is left or a
    /// turned band is cut, which no band describes.
    fn cut(self, (x0, y0, x1, y1): (f64, f64, f64, f64)) -> Option<Band> {
        let inside = |(x, y): (f64, f64)| x0 <= x && x <= x1 && y0 <= y && y <= y1;
        if self.corners().iter().all(|&corner| inside(corner)) {
            return Some(self);
        }
        // An axis-aligned band meets the clip in a rectangle of its own frame.
        if (self.u.0 * self.u.1).abs() > 1e-12 {
            return None;
        }
        let clip = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        let n = self.n();
        let range = |axis: (f64, f64)| {
            clip.iter()
                .map(|&p| dot(p, axis))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                    (lo.min(v), hi.max(v))
                })
        };
        let (along_lo, along_hi) = range(self.u);
        let (across_lo, across_hi) = range(n);
        let half = self.width / 2.0;
        let (lo, hi) = (self.lo.max(along_lo), self.hi.min(along_hi));
        let (low, high) = (
            (self.at - half).max(across_lo),
            (self.at + half).min(across_hi),
        );
        (lo <= hi && low <= high).then_some(Band {
            lo,
            hi,
            at: (low + high) / 2.0,
            width: high - low,
            ..self
        })
    }

    /// A total order of bands by their numbers, which decides between two
    /// rules equally long whose frame a pair is measured in.
    fn key(&self) -> [f64; 6] {
        [self.u.0, self.u.1, self.lo, self.hi, self.at, self.width]
    }

    /// Whether this band is the one a pair with `other` is measured in: the
    /// longer, or of two equally long the first by [`Band::key`].
    fn leads(&self, other: &Band) -> bool {
        match self.length().total_cmp(&other.length()) {
            core::cmp::Ordering::Greater => true,
            core::cmp::Ordering::Less => false,
            core::cmp::Ordering::Equal => self
                .key()
                .iter()
                .zip(other.key().iter())
                .map(|(a, b)| a.total_cmp(b))
                .find(|order| order.is_ne())
                .is_none_or(core::cmp::Ordering::is_lt),
        }
    }
}

/// Whether two rules abut: parallel to within [`RULE_SLANT`] over the
/// longer's length, their centre lines at most half the wider's width apart
/// across or [`RULE_ACROSS`] where that is less, and meeting within
/// [`RULE_JOIN`] along, overlap included; measured in the frame of the one
/// that leads ([`Band::leads`]), so the answer is the same either way round.
fn abut(a: &Band, b: &Band) -> bool {
    let (lead, other) = if a.leads(b) { (a, b) } else { (b, a) };
    let lean = lead.u.0 * other.u.1 - lead.u.1 * other.u.0;
    if lean.abs() * lead.length().max(other.length()) > RULE_SLANT {
        return false;
    }
    let across = dot(other.mid(), lead.n()) - lead.at;
    let reach = (lead.width.max(other.width) / 2.0).max(RULE_ACROSS);
    if across.is_nan() || across.abs() > reach {
        return false;
    }
    let (p, q) = other.ends();
    let (s, t) = (dot(p, lead.u), dot(q, lead.u));
    s.min(t) <= lead.hi + RULE_JOIN && s.max(t) >= lead.lo - RULE_JOIN
}

/// `blocks` with each set of rules a chain of abutting pairs links merged
/// into one block, standing where its last piece was painted; every other
/// block as it was, in the order painted.
fn merge_rules(blocks: Vec<Drawn>) -> Vec<Drawn> {
    // The rules, and each one's band.
    let rules: Vec<(usize, Band)> = blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| block.flags.contains(VectorFlags::RULE))
        .filter_map(|(at, block)| block.band.map(|band| (at, band)))
        .collect();
    if rules.len() < 2 {
        return blocks;
    }
    let grown = |at: usize| {
        let (x0, y0, x1, y1) = blocks.get(at).map_or((0.0, 0.0, 0.0, 0.0), |b| b.bbox);
        (
            x0 - SWEEP_REACH,
            y0 - SWEEP_REACH,
            x1 + SWEEP_REACH,
            y1 + SWEEP_REACH,
        )
    };
    let mut sets = Sets::new(rules.len());
    // A sweep along `x`: each rule is compared with the rules whose grown
    // boxes start before its own ends, and of those with the ones whose boxes
    // meet its own across.
    let mut order: Vec<usize> = (0..rules.len()).collect();
    order.sort_by(|&a, &b| {
        let (left, right) = (
            rules.get(a).map_or(0.0, |(at, _)| grown(*at).0),
            rules.get(b).map_or(0.0, |(at, _)| grown(*at).0),
        );
        left.total_cmp(&right).then(a.cmp(&b))
    });
    for (k, &first) in order.iter().enumerate() {
        let Some(&(at, band)) = rules.get(first) else {
            continue;
        };
        let reach = grown(at);
        for &second in order.get(k + 1..).unwrap_or_default() {
            let Some(&(other_at, other_band)) = rules.get(second) else {
                continue;
            };
            let other = grown(other_at);
            if other.0 > reach.2 {
                break;
            }
            if other.1 > reach.3 || other.3 < reach.1 {
                continue;
            }
            if sets.find(first) != sets.find(second) && abut(&band, &other_band) {
                sets.join(first, second);
            }
        }
    }
    // Each set's members, in the order painted, under the rule that is
    // its root.
    let mut members: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for (rule, (at, _)) in rules.iter().enumerate() {
        members.entry(sets.find(rule)).or_default().push(*at);
    }
    // Where each block goes: a set at its last piece, its other pieces
    // nowhere.
    let mut merged: std::collections::BTreeMap<usize, Drawn> = Default::default();
    let mut gone = vec![false; blocks.len()];
    for pieces in members.values() {
        let Some(&last) = pieces.last() else {
            continue;
        };
        if pieces.len() < 2 {
            continue;
        }
        let drawn: Vec<&Drawn> = pieces.iter().filter_map(|at| blocks.get(*at)).collect();
        if let Some(joined) = joined(&drawn) {
            for at in pieces {
                if let Some(slot) = gone.get_mut(*at) {
                    *slot = true;
                }
            }
            merged.insert(last, joined);
        }
    }
    blocks
        .into_iter()
        .enumerate()
        .filter_map(|(at, block)| match merged.remove(&at) {
            Some(joined) => Some(joined),
            None if gone.get(at).copied().unwrap_or(false) => None,
            None => Some(block),
        })
        .collect()
}

/// Rules that abut, merged into one block: its box the union of theirs, its
/// centre line their union along the leading rule's direction, its width the
/// wider; filled, stroked or of unknown clip where a piece is, a rectangle
/// or an artifact where every piece is; inked where a piece is; and painted
/// when its last piece was.
fn joined(pieces: &[&Drawn]) -> Option<Drawn> {
    let bands: Vec<Band> = pieces.iter().filter_map(|piece| piece.band).collect();
    let lead = *bands
        .iter()
        .reduce(|lead, band| if band.leads(lead) { band } else { lead })?;
    let n = lead.n();
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut low, mut high, mut width) = (f64::INFINITY, f64::NEG_INFINITY, 0.0f64);
    for band in &bands {
        let (p, q) = band.ends();
        for along in [dot(p, lead.u), dot(q, lead.u)] {
            lo = lo.min(along);
            hi = hi.max(along);
        }
        let across = dot(band.mid(), n);
        low = low.min(across - band.width / 2.0);
        high = high.max(across + band.width / 2.0);
        width = width.max(band.width);
    }
    let first = pieces.first()?;
    let mut bbox = first.bbox;
    let mut any = VectorFlags::default();
    let mut every = first.flags;
    let (mut inked, mut shown) = (false, 0u32);
    for piece in pieces {
        bbox = (
            bbox.0.min(piece.bbox.0),
            bbox.1.min(piece.bbox.1),
            bbox.2.max(piece.bbox.2),
            bbox.3.max(piece.bbox.3),
        );
        any.insert(piece.flags);
        every = every.both(piece.flags);
        inked |= piece.inked;
        shown = shown.max(piece.shown);
    }
    let mut flags = VectorFlags::RULE;
    for flag in [
        VectorFlags::FILLED,
        VectorFlags::STROKED,
        VectorFlags::CLIP_UNKNOWN,
    ] {
        if any.contains(flag) {
            flags.insert(flag);
        }
    }
    for flag in [VectorFlags::RECTANGLE, VectorFlags::ARTIFACT] {
        if every.contains(flag) {
            flags.insert(flag);
        }
    }
    Some(Drawn {
        bbox,
        flags,
        band: Some(Band {
            lo,
            hi,
            at: (low + high) / 2.0,
            width,
            ..lead
        }),
        inked,
        shown,
    })
}

/// Disjoint sets of rules, each named by a root, for the merging.
struct Sets {
    parent: Vec<usize>,
}

impl Sets {
    fn new(count: usize) -> Sets {
        Sets {
            parent: (0..count).collect(),
        }
    }

    /// The root of `at`'s set, the path to it halved on the way.
    fn find(&mut self, mut at: usize) -> usize {
        while let Some(&parent) = self.parent.get(at) {
            if parent == at {
                break;
            }
            let grand = self.parent.get(parent).copied().unwrap_or(parent);
            if let Some(slot) = self.parent.get_mut(at) {
                *slot = grand;
            }
            at = grand;
        }
        at
    }

    /// The two sets as one, under the smaller root, so a set's root does not
    /// depend on the order its pairs were joined in.
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        let (root, child) = (a.min(b), a.max(b));
        if let Some(slot) = self.parent.get_mut(child) {
            *slot = root;
        }
    }
}

/// A line's baseline frame: its first character's origin, the unit
/// directions along the baseline its em box runs on and across it, up as the
/// glyph is, and its em, the line's size.
#[derive(Clone, Copy, Debug)]
struct Baseline {
    origin: (f64, f64),
    u: (f64, f64),
    n: (f64, f64),
    em: f64,
}

impl Baseline {
    /// `line`'s frame, where it is horizontal and its first character gives
    /// one: an em box with a baseline, and an origin and a size that are
    /// numbers.
    fn of(line: &TextLine) -> Option<Baseline> {
        if line.wmode != WritingMode::Horizontal {
            return None;
        }
        let first = line.chars.first()?;
        let quad = &first.quad;
        let along = (quad.lr.0 - quad.ll.0, quad.lr.1 - quad.ll.1);
        let length = along.0.hypot(along.1);
        let em = line.size;
        let origin = first.origin;
        if !(length > 0.0
            && length.is_finite()
            && em > 0.0
            && em.is_finite()
            && origin.0.is_finite()
            && origin.1.is_finite())
        {
            return None;
        }
        let u = (along.0 / length, along.1 / length);
        let mut n = (-u.1, u.0);
        if dot(n, (quad.ul.0 - quad.ll.0, quad.ul.1 - quad.ll.1)) < 0.0 {
            n = (-n.0, -n.1);
        }
        Some(Baseline { origin, u, n, em })
    }

    /// The extents along and across of `points`, in points from the origin.
    fn extent(&self, points: &[(f64, f64)]) -> ((f64, f64), (f64, f64)) {
        let mut along = (f64::INFINITY, f64::NEG_INFINITY);
        let mut across = (f64::INFINITY, f64::NEG_INFINITY);
        for &(x, y) in points {
            let d = (x - self.origin.0, y - self.origin.1);
            let (s, t) = (dot(d, self.u), dot(d, self.n));
            along = (along.0.min(s), along.1.max(s));
            across = (across.0.min(t), across.1.max(t));
        }
        (along, across)
    }

    /// Whether `value` lies in `band`, given in ems.
    fn holds(&self, (low, high): (f64, f64), value: f64) -> bool {
        low * self.em <= value && value <= high * self.em
    }
}

/// A character along its line's baseline: where its em box starts and ends,
/// and its glyph's place.
#[derive(Clone, Copy, Debug)]
struct Along {
    start: f64,
    end: f64,
    glyph: Option<u32>,
}

impl Along {
    fn centre(&self) -> f64 {
        (self.start + self.end) / 2.0
    }
}

/// Each character of `line` along `frame`'s baseline.
fn along(line: &TextLine, frame: &Baseline) -> Vec<Along> {
    line.chars
        .iter()
        .map(|c| {
            let q = &c.quad;
            let ((start, end), _) = frame.extent(&[q.ll, q.lr, q.ul, q.ur]);
            Along {
                start,
                end,
                glyph: c.glyph,
            }
        })
        .collect()
}

/// The flags of a mark along `a0..a1` of a line's baseline, from `b0` to `b1` across it,
/// that is under the line's letters or through them, and past those that it meets by no
/// more than `overrun` ems at either end; `None` for any other mark.
fn drawn_with(
    (a0, a1): (f64, f64),
    (b0, b1): (f64, f64),
    frame: &Baseline,
    chars: &[Along],
    overrun: f64,
) -> Option<(VectorFlags, CharFlags)> {
    let thickness = b1 - b0;
    if !(thickness <= DECORATION_THICKNESS * frame.em && a1 - a0 > thickness) {
        return None;
    }
    let centre = (b0 + b1) / 2.0;
    let flags = if frame.holds(UNDERLINE_BAND, centre) {
        (VectorFlags::UNDERLINE, CharFlags::UNDERLINE)
    } else if frame.holds(STRIKE_OUT_BAND, centre) {
        (VectorFlags::STRIKE_OUT, CharFlags::STRIKE_OUT)
    } else {
        return None;
    };
    // The characters it overlaps along, and how far it runs past them.
    let (c0, c1) = chars
        .iter()
        .filter(|c| c.start <= a1 && c.end >= a0)
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(c0, c1), c| {
            (c0.min(c.start), c1.max(c.end))
        });
    let reach = overrun * frame.em;
    (a0 >= c0 - reach && a1 <= c1 + reach).then_some(flags)
}

/// What a block is to a line it meets.
#[derive(Clone, Debug, PartialEq)]
enum Decoration {
    /// An underline or a strike-out, and the characters it covers.
    Rule(VectorFlags, CharFlags, Vec<usize>),
    /// A highlight behind the line's text.
    Highlight,
}

/// What `block` is to the line whose frame is `frame` and whose characters
/// lie along it as `chars` say (`docs/design/structured-text.md`,
/// "Underline, strike-out and highlight"); `None` where it decorates nothing
/// of the line.
fn classify(block: &Drawn, frame: &Baseline, chars: &[Along]) -> Option<Decoration> {
    let ((a0, a1), (b0, b1)) = frame.extent(&block.corners());
    let em = frame.em;
    let (thickness, length) = (b1 - b0, a1 - a0);
    let flags = block.flags;
    let boxed = flags.contains(VectorFlags::RECTANGLE)
        && flags.contains(VectorFlags::STROKED)
        && !flags.contains(VectorFlags::FILLED);
    if thickness <= DECORATION_THICKNESS * em && length > thickness {
        if boxed {
            return None;
        }
        let (block_flag, char_flag) =
            drawn_with((a0, a1), (b0, b1), frame, chars, DECORATION_OVERRUN)?;
        let covered: Vec<usize> = chars
            .iter()
            .enumerate()
            .filter(|(_, c)| a0 <= c.centre() && c.centre() <= a1)
            .map(|(at, _)| at)
            .collect();
        return (!covered.is_empty()).then_some(Decoration::Rule(block_flag, char_flag, covered));
    }
    let filled_rectangle =
        flags.contains(VectorFlags::FILLED) && flags.contains(VectorFlags::RECTANGLE);
    if !(filled_rectangle
        && block.inked
        && frame.holds(HIGHLIGHT_LOWER, b0)
        && frame.holds(HIGHLIGHT_UPPER, b1))
    {
        return None;
    }
    // The characters whose centres it holds, and where they start and end.
    let held: Vec<&Along> = chars
        .iter()
        .filter(|c| a0 <= c.centre() && c.centre() <= a1)
        .collect();
    let (c0, c1) = held
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(c0, c1), c| {
            (c0.min(c.start), c1.max(c.end))
        });
    let ends = HIGHLIGHT_ENDS * em;
    if !((a0 - c0).abs() <= ends && (a1 - c1).abs() <= ends) {
        return None;
    }
    // Behind the text: painted before the first glyph it covers was shown.
    let first = held.iter().filter_map(|c| c.glyph).min()?;
    (block.shown <= first).then_some(Decoration::Highlight)
}

/// Each horizontal line of `text` with a frame: its block, its place in the
/// block, the frame, and its box grown by two of its ems — its own and that
/// of what is drawn beside it grown by one each, for the sweep.
#[allow(clippy::type_complexity)]
fn framed(text: &TextPage) -> (Vec<(usize, usize, Baseline)>, Vec<(f64, f64, f64, f64)>) {
    let mut lines: Vec<(usize, usize, Baseline)> = Vec::new();
    let mut boxes: Vec<(f64, f64, f64, f64)> = Vec::new();
    for (block_at, block) in text.blocks().iter().enumerate() {
        for (line_at, line) in block.lines.iter().enumerate() {
            if let Some(frame) = Baseline::of(line) {
                let (x0, y0, x1, y1) = line.quad.bounds();
                let grow = 2.0 * frame.em;
                lines.push((block_at, line_at, frame));
                boxes.push((x0 - grow, y0 - grow, x1 + grow, y1 + grow));
            }
        }
    }
    (lines, boxes)
}

/// Which of `marks`, each the box `(x0, y0, x1, y1)` of a straight one along
/// an axis, are lines of the text itself: under the letters of one of its
/// lines or through them as an underline and a strike-out are, and past them
/// by no more than `overrun` ems at either end.
pub(crate) fn drawn_with_text(
    marks: &[(f64, f64, f64, f64)],
    text: &TextPage,
    overrun: f64,
) -> Vec<bool> {
    let mut found = vec![false; marks.len()];
    let (lines, line_boxes) = framed(text);
    let mut alongs: Vec<Option<Vec<Along>>> = vec![None; lines.len()];
    for (line, mark) in meeting(&line_boxes, marks) {
        let (Some(&(block_at, line_at, frame)), Some(&(x0, y0, x1, y1)), Some(found)) =
            (lines.get(line), marks.get(mark), found.get_mut(mark))
        else {
            continue;
        };
        let text_line = text.blocks().get(block_at);
        let Some(text_line) = text_line.and_then(|b| b.lines.get(line_at)) else {
            continue;
        };
        let Some(slot) = alongs.get_mut(line).filter(|_| !*found) else {
            continue;
        };
        let chars = slot.get_or_insert_with(|| along(text_line, &frame));
        let (a, b) = frame.extent(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)]);
        *found = drawn_with(a, b, &frame, chars, overrun).is_some();
    }
    found
}

/// Classifies each of `blocks` against each horizontal line of `text` it
/// meets, flagging the blocks underline, strike-out or highlight and the
/// characters an underline or a strike-out covers.
fn decorate(blocks: &mut [Drawn], text: &mut TextPage) {
    let (lines, line_boxes) = framed(text);
    if lines.is_empty() || blocks.is_empty() {
        return;
    }
    let block_boxes: Vec<(f64, f64, f64, f64)> = blocks.iter().map(|b| b.bbox).collect();
    let mut found: Vec<VectorFlags> = vec![VectorFlags::default(); blocks.len()];
    let mut marks: Vec<(usize, usize, usize, CharFlags)> = Vec::new();
    // Each line's characters along it, read the first time a block meets it.
    let mut alongs: Vec<Option<Vec<Along>>> = vec![None; lines.len()];
    for (line, block) in meeting(&line_boxes, &block_boxes) {
        let (Some(&(block_at, line_at, frame)), Some(drawn), Some(slot)) =
            (lines.get(line), blocks.get(block), alongs.get_mut(line))
        else {
            continue;
        };
        let Some(text_line) = text
            .blocks()
            .get(block_at)
            .and_then(|b| b.lines.get(line_at))
        else {
            continue;
        };
        let chars = slot.get_or_insert_with(|| along(text_line, &frame));
        match classify(drawn, &frame, chars) {
            Some(Decoration::Rule(block_flag, char_flag, covered)) => {
                if let Some(flags) = found.get_mut(block) {
                    flags.insert(block_flag);
                }
                marks.extend(
                    covered
                        .into_iter()
                        .map(|c| (block_at, line_at, c, char_flag)),
                );
            }
            Some(Decoration::Highlight) => {
                if let Some(flags) = found.get_mut(block) {
                    flags.insert(VectorFlags::HIGHLIGHT);
                }
            }
            None => {}
        }
    }
    for (block, flags) in blocks.iter_mut().zip(found) {
        block.flags.insert(flags);
    }
    if marks.is_empty() {
        return;
    }
    let text_blocks = text.blocks_mut();
    for (block_at, line_at, c, flag) in marks {
        if let Some(character) = text_blocks
            .get_mut(block_at)
            .and_then(|b| b.lines.get_mut(line_at))
            .and_then(|l| l.chars.get_mut(c))
        {
            character.flags.insert(flag);
        }
    }
}

/// Each pair of a line and a block whose boxes, `lines`' and `blocks'`, meet:
/// a sweep over both sorted by their lower edges, each box compared with the
/// boxes of the other kind still open at its lower edge.
fn meeting(lines: &[(f64, f64, f64, f64)], blocks: &[(f64, f64, f64, f64)]) -> Vec<(usize, usize)> {
    // `(lower, upper, left, right, is a line, index)`.
    let mut items: Vec<(f64, f64, f64, f64, bool, usize)> = lines
        .iter()
        .enumerate()
        .map(|(at, &(x0, y0, x1, y1))| (y0, y1, x0, x1, true, at))
        .chain(
            blocks
                .iter()
                .enumerate()
                .map(|(at, &(x0, y0, x1, y1))| (y0, y1, x0, x1, false, at)),
        )
        .filter(|&(y0, y1, x0, x1, _, _)| y0 <= y1 && x0 <= x1)
        .collect();
    items.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.4.cmp(&b.4)).then(a.5.cmp(&b.5)));
    let mut open_lines: Vec<(f64, f64, f64, usize)> = Vec::new();
    let mut open_blocks: Vec<(f64, f64, f64, usize)> = Vec::new();
    let mut pairs = Vec::new();
    for (lower, upper, left, right, is_line, at) in items {
        let (others, own) = if is_line {
            (&mut open_blocks, &mut open_lines)
        } else {
            (&mut open_lines, &mut open_blocks)
        };
        others.retain(|&(other_upper, _, _, _)| other_upper >= lower);
        for &(_, other_left, other_right, other) in others.iter() {
            if other_left <= right && left <= other_right {
                pairs.push(if is_line { (at, other) } else { (other, at) });
            }
        }
        own.push((upper, left, right, at));
    }
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_pdf_content::Matrix;

    fn paint() -> Paint {
        Paint {
            clip: Clip::Open,
            shown: 0,
            artifact: false,
        }
    }

    fn polygon(points: &[(f64, f64)], close: bool) -> Vec<PathSegment> {
        let mut path: Vec<PathSegment> = points
            .iter()
            .enumerate()
            .map(|(at, &(x, y))| {
                if at == 0 {
                    PathSegment::MoveTo { x, y }
                } else {
                    PathSegment::LineTo { x, y }
                }
            })
            .collect();
        if close {
            path.push(PathSegment::Close);
        }
        path
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Vec<PathSegment> {
        polygon(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)], true)
    }

    fn state(width: f64) -> GraphicsState {
        let mut state = GraphicsState::new(Matrix::IDENTITY);
        state.line_width = width;
        state
    }

    fn blocks(painted: Painted) -> Vec<VectorBlock> {
        let (blocks, warnings) = painted.into_drawn();
        assert!(warnings.is_empty(), "{warnings:?}");
        placed(&blocks, &TextPage::default())
    }

    /// A rectangle is one at any turn and closed or not where it is filled;
    /// stroked, only where it is closed, since an open one draws three
    /// sides; a parallelogram and a trapezoid are none, and neither is a
    /// rectangle with a side shorter than a thousandth of a point.
    #[test]
    fn a_rectangle_at_any_turn_is_one() {
        let (c, s) = (0.6f64, 0.8f64);
        let turned = [
            (100.0, 100.0),
            (100.0 + 50.0 * c, 100.0 + 50.0 * s),
            (100.0 + 50.0 * c - 10.0 * s, 100.0 + 50.0 * s + 10.0 * c),
            (100.0 - 10.0 * s, 100.0 + 10.0 * c),
        ];
        assert!(matches!(
            shape(&polygon(&turned, true)),
            Shape::Rectangle(_, true)
        ));
        assert!(matches!(
            shape(&polygon(&turned, false)),
            Shape::Rectangle(_, false)
        ));
        let mut back = turned.to_vec();
        back.push(turned[0]);
        assert!(matches!(
            shape(&polygon(&back, false)),
            Shape::Rectangle(_, true)
        ));
        let parallelogram = [(0.0, 0.0), (50.0, 0.0), (60.0, 10.0), (10.0, 10.0)];
        assert_eq!(shape(&polygon(&parallelogram, true)), Shape::Other);
        let trapezoid = [(0.0, 0.0), (50.0, 0.0), (40.0, 10.0), (10.0, 10.0)];
        assert_eq!(shape(&polygon(&trapezoid, true)), Shape::Other);
        let flat = [(0.0, 0.0), (50.0, 0.0), (50.0, 0.0005), (0.0, 0.0005)];
        assert!(!matches!(
            shape(&polygon(&flat, true)),
            Shape::Rectangle(..)
        ));

        let filled = Drawn::of(&polygon(&turned, false), Some(true), None, paint());
        let flags = filled.map(|block| block.flags);
        assert_eq!(
            flags,
            Some(VectorFlags::FILLED.union(VectorFlags::RECTANGLE))
        );
        let open = Drawn::of(
            &polygon(&turned, false),
            None,
            Some(Stroke::of(&state(1.0))),
            paint(),
        );
        assert_eq!(open.map(|block| block.flags), Some(VectorFlags::STROKED));
    }

    /// Straight segments on one line are a rule's centre line, back and
    /// forth included, and a bent line or a dot is no straight segment.
    #[test]
    fn a_straight_segment_is_its_two_ends() {
        let there_and_back = polygon(&[(10.0, 10.0), (60.0, 10.0), (30.0, 10.0)], false);
        assert_eq!(
            shape(&there_and_back),
            Shape::Straight((10.0, 10.0), (60.0, 10.0))
        );
        let bent = polygon(&[(10.0, 10.0), (60.0, 10.0), (90.0, 11.0)], false);
        assert_eq!(shape(&bent), Shape::Other);
        let dot = polygon(&[(10.0, 10.0), (10.0, 10.0)], false);
        assert_eq!(shape(&dot), Shape::Other);
    }

    /// A fill followed at once by a stroke of the same segments is one block
    /// flagged both, its box grown by the stroke; a stroke of other segments,
    /// or of the same after another call, is a block of its own.
    #[test]
    fn a_fill_and_a_stroke_of_the_same_segments_are_one_block() {
        let square = rect(10.0, 10.0, 20.0, 20.0);
        let both = VectorFlags::FILLED
            .union(VectorFlags::STROKED)
            .union(VectorFlags::RECTANGLE);

        let mut painted = Painted::within(MAX_VECTOR_BLOCKS);
        painted.fill(&square, &state(2.0), paint());
        painted.stroke(&square, &state(2.0), paint());
        let found = blocks(painted);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].flags, both);
        assert_eq!(found[0].bbox, (9.0, 9.0, 31.0, 31.0));

        let mut painted = Painted::within(MAX_VECTOR_BLOCKS);
        painted.fill(&square, &state(2.0), paint());
        painted.stroke(&rect(10.0, 10.0, 20.0, 21.0), &state(2.0), paint());
        assert_eq!(blocks(painted).len(), 2);

        let mut painted = Painted::within(MAX_VECTOR_BLOCKS);
        painted.fill(&square, &state(2.0), paint());
        painted.flush();
        painted.stroke(&square, &state(2.0), paint());
        let found = blocks(painted);
        assert_eq!(found.len(), 2);
        assert_eq!(
            found[0].flags,
            VectorFlags::FILLED.union(VectorFlags::RECTANGLE)
        );
        assert_eq!(
            found[1].flags,
            VectorFlags::STROKED.union(VectorFlags::RECTANGLE)
        );
    }

    /// A block under a rectangular clip is cut to it, one the clip leaves
    /// nothing of is not kept, and one under a clip that is no rectangle is
    /// kept whole and says so.
    #[test]
    fn a_block_is_cut_to_the_clip_in_force() {
        let mut painted = Painted::within(MAX_VECTOR_BLOCKS);
        let clipped = |clip| Paint { clip, ..paint() };
        // Ten points thick, so no rule, which would merge with the other.
        let path = rect(0.0, 0.0, 100.0, 10.0);
        painted.fill(
            &path,
            &state(1.0),
            clipped(Clip::Rect(50.0, -10.0, 200.0, 20.0)),
        );
        painted.fill(
            &path,
            &state(1.0),
            clipped(Clip::Rect(150.0, -10.0, 200.0, 20.0)),
        );
        painted.fill(&path, &state(1.0), clipped(Clip::Shaped));
        painted.flush();
        let found = blocks(painted);
        let filled = VectorFlags::FILLED.union(VectorFlags::RECTANGLE);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].bbox, (50.0, 0.0, 100.0, 10.0));
        assert_eq!(found[0].flags, filled);
        assert_eq!(found[1].bbox, (0.0, 0.0, 100.0, 10.0));
        assert_eq!(found[1].flags, filled.union(VectorFlags::CLIP_UNKNOWN));
    }

    /// The sweep finds each pair of a line and a block whose boxes meet, and
    /// no other: every pair a comparison of all of them finds, touching edges
    /// included, on boxes scattered over a page and stacked over each other.
    #[test]
    fn the_sweep_finds_every_pair_whose_boxes_meet() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |range: f64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % 10_000) as f64 / 10_000.0 * range
        };
        let mut boxes = |count: usize, size: f64| -> Vec<(f64, f64, f64, f64)> {
            (0..count)
                .map(|_| {
                    let (x, y) = (next(600.0), next(800.0));
                    (x, y, x + next(size), y + next(size / 4.0))
                })
                .collect()
        };
        let mut lines = boxes(120, 300.0);
        let mut blocks = boxes(200, 150.0);
        // Touching edges, and a box on top of another.
        lines.push((10.0, 10.0, 20.0, 20.0));
        blocks.push((20.0, 20.0, 30.0, 30.0));
        blocks.push((10.0, 10.0, 20.0, 20.0));
        let mut swept = meeting(&lines, &blocks);
        swept.sort_unstable();
        let mut all = Vec::new();
        for (l, &(lx0, ly0, lx1, ly1)) in lines.iter().enumerate() {
            for (b, &(bx0, by0, bx1, by1)) in blocks.iter().enumerate() {
                if lx0 <= bx1 && bx0 <= lx1 && ly0 <= by1 && by0 <= ly1 {
                    all.push((l, b));
                }
            }
        }
        assert!(
            all.len() > 100,
            "the boxes meet often enough to say something"
        );
        assert_eq!(swept, all);
    }

    /// A walker answering `skip_blocks` with `SkipChildren` to every text
    /// block and `stop_at_char` with `Stop` to the first character.
    struct Answering {
        skip_blocks: bool,
        stop_at_char: bool,
    }

    impl TextWalker for Answering {
        fn begin_block(&mut self, _: &TextBlock) -> Walk {
            if self.skip_blocks {
                Walk::SkipChildren
            } else {
                Walk::Continue
            }
        }

        fn begin_char(&mut self, _: &TextChar) -> Walk {
            if self.stop_at_char {
                Walk::Stop
            } else {
                Walk::Continue
            }
        }
    }

    /// The calls a walk of `model` by `walker` makes, as the `cfg(test)`
    /// count has them.
    fn calls_of(model: &TextModel, walker: &mut Answering) -> usize {
        WALK_CALLS.with(|calls| calls.set(0));
        model.walk(walker);
        WALK_CALLS.with(core::cell::Cell::get)
    }

    /// **A walk makes one begun and one ended call a node**, by the
    /// `cfg(test)` count of the calls it makes: over pages holding every kind
    /// of node — a rule before the text, blocks of lines of spans in two
    /// fonts, a rule after a block — twice the nodes; skipping every block's
    /// children, twice the pages, the blocks and the vector blocks; and
    /// stopping at the first character, the begun calls down to it, the rule
    /// before it begun and ended, and nothing after.
    #[test]
    fn a_walk_makes_one_begun_and_one_ended_call_a_node() {
        let content = "0.5 w 10 10 m 100 10 l S\n\
             BT /F1 12 Tf 10 100 Td (Ab) Tj /F2 12 Tf (cd) Tj 0 -14 Td (ef) Tj ET\n\
             10 85 m 40 85 l S\n\
             BT /F1 12 Tf 10 30 Td (Gh) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Count 2 /Kids [3 0 R 3 0 R] >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] \
             /Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> /Contents 4 0 R >>"
                .to_string(),
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_string(),
        ];
        let mut pdf = String::from("%PDF-1.7\n");
        for (at, object) in objects.iter().enumerate() {
            pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", at + 1));
        }
        pdf.push_str("trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n");
        let doc = Document::open(pdf.into_bytes()).expect("it opens");
        let model = doc.text_model(0..2, &ModelOptions::default());
        assert_eq!(model.pages.len(), 2);

        let (mut blocks, mut nodes, mut vectors) = (0, 0, 0);
        for page in &model.pages {
            nodes += 1 + page.vectors.len();
            vectors += page.vectors.len();
            for block in page.text.blocks() {
                blocks += 1;
                nodes += 1;
                for line in &block.lines {
                    nodes += 1 + line.chars.len();
                    nodes += span_ranges(line, &WriterOptions::default()).len();
                }
            }
        }
        assert!(
            blocks >= 4 && vectors == 4,
            "{blocks} blocks, {vectors} vectors"
        );

        let every = calls_of(
            &model,
            &mut Answering {
                skip_blocks: false,
                stop_at_char: false,
            },
        );
        assert_eq!(every, 2 * nodes);
        let skipped = calls_of(
            &model,
            &mut Answering {
                skip_blocks: true,
                stop_at_char: false,
            },
        );
        assert_eq!(skipped, 2 * (model.pages.len() + blocks + vectors));
        let stopped = calls_of(
            &model,
            &mut Answering {
                skip_blocks: false,
                stop_at_char: true,
            },
        );
        // The page, the rule painted first begun and ended, the block, the
        // line, the span and the character.
        assert_eq!(stopped, 1 + 2 + 4);

        // The spans of each line are those the walk hands over.
        let mut spans = Spans::default();
        model.walk(&mut spans);
        assert!(spans.walked.iter().any(|spans| spans.len() > 1));
        assert_eq!(spans.walked, spans.asked);
    }

    /// Each line's spans as a walk hands them over, and as
    /// [`TextSpan::of`] says them: a font, a size and a text each.
    #[derive(Default)]
    struct Spans {
        walked: Vec<Vec<(Option<String>, f64, String)>>,
        asked: Vec<Vec<(Option<String>, f64, String)>>,
    }

    fn told(span: &TextSpan<'_>) -> (Option<String>, f64, String) {
        let text = span.chars.iter().map(|one| one.text.as_str()).collect();
        (span.font.map(|font| font.to_string()), span.size, text)
    }

    impl TextWalker for Spans {
        fn begin_line(&mut self, line: &TextLine) -> Walk {
            self.walked.push(Vec::new());
            let spans = TextSpan::of(line, false);
            self.asked.push(spans.iter().map(told).collect());
            Walk::Continue
        }

        fn begin_span(&mut self, span: &TextSpan<'_>) -> Walk {
            let line = self.walked.last_mut().expect("a line has begun");
            line.push(told(span));
            Walk::SkipChildren
        }
    }

    /// The bits of a set of flags are the set, one bit a flag.
    #[test]
    fn a_set_of_flags_is_its_bits() {
        let rule = VectorFlags::RULE.union(VectorFlags::STROKED);
        assert_eq!(rule.bits(), 0b1010);
        assert_eq!(VectorFlags::from_bits(rule.bits()), rule);
        let bold = CharFlags::BOLD.union(CharFlags::FILLED);
        assert_eq!(bold.bits(), 0b101);
        assert_eq!(CharFlags::from_bits(bold.bits()), bold);
        let fixed = crate::FontFlags::FIXED_PITCH;
        assert_eq!(crate::FontFlags::from_bits(fixed.bits()), fixed);
    }

    /// Which rules merge does not depend on the order they were drawn in:
    /// every order of a set of rules — three end to end, one past the reach,
    /// two a point apart across, a turned pair and a long rule leaning a
    /// point over its length — merges into the same blocks.
    #[test]
    fn rules_merge_whatever_order_they_are_drawn_in() {
        let (c, s) = (0.8f64, 0.6f64);
        let turned = |from: f64, to: f64| {
            polygon(
                &[
                    (300.0 + from * c, 300.0 + from * s),
                    (300.0 + to * c, 300.0 + to * s),
                ],
                false,
            )
        };
        let rules: Vec<(Vec<PathSegment>, bool)> = vec![
            (polygon(&[(0.0, 10.0), (50.0, 10.0)], false), true),
            (polygon(&[(50.5, 10.0), (100.0, 10.0)], false), true),
            (rect(101.0, 9.75, 50.0, 0.5), false),
            (polygon(&[(153.0, 10.0), (200.0, 10.0)], false), true),
            (polygon(&[(0.0, 20.0), (50.0, 20.0)], false), true),
            (polygon(&[(0.0, 21.0), (50.0, 21.0)], false), true),
            (turned(0.0, 40.0), true),
            (turned(40.5, 80.0), true),
            (polygon(&[(0.0, 40.0), (100.0, 41.0)], false), true),
            (polygon(&[(100.5, 41.0), (150.0, 41.0)], false), true),
        ];
        let merged = |order: &[usize]| {
            let mut painted = Painted::within(MAX_VECTOR_BLOCKS);
            for &at in order {
                let (path, stroked) = &rules[at];
                if *stroked {
                    painted.stroke(path, &state(0.5), paint());
                } else {
                    painted.fill(path, &state(0.5), paint());
                }
            }
            let mut found: Vec<(u64, u64, u64, u64, VectorFlags)> = blocks(painted)
                .iter()
                .map(|b| {
                    let (x0, y0, x1, y1) = b.bbox;
                    (
                        x0.to_bits(),
                        y0.to_bits(),
                        x1.to_bits(),
                        y1.to_bits(),
                        b.flags,
                    )
                })
                .collect();
            found.sort_by_key(|&(x0, y0, x1, y1, _)| (y0, x0, x1, y1));
            found
        };
        let forward: Vec<usize> = (0..rules.len()).collect();
        let first = merged(&forward);
        // The three end to end are one; the one two points on, the two a
        // point apart across and the leaning pair are their own; the turned
        // pair is one.
        assert_eq!(first.len(), 7, "{first:?}");
        let mut order = forward.clone();
        for round in 0..24 {
            order.rotate_left(round % 5 + 1);
            order.swap(round % rules.len(), (round * 7 + 3) % rules.len());
            assert_eq!(merged(&order), first, "{order:?}");
        }
        let backward: Vec<usize> = (0..rules.len()).rev().collect();
        assert_eq!(merged(&backward), first);
    }
}
