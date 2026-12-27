//! A filter that is a function: what a [`ContentFilter`] is asked and says, as
//! values, for a caller that has no type of its own to be one.

use std::collections::HashMap;

use tinker_pdf_cos::ObjRef;

use super::{
    Applied, ContentEdits, ContentFilter, ContentOperation, ContentState, FilterError, Pass, Place,
    Token,
};
use crate::page_objects::TextRenderMode;
use crate::vector::{LineState, Paint};
use crate::{BlendMode, DocumentEditor};

/// Content that a filter runs over ([`filter_parts`]).
///
/// A page and what it draws besides, each with its own name in a list of what was changed:
///
/// ```
/// use tinker_pdf::content_filter::FilteredPart;
/// use tinker_pdf::ObjRef;
///
/// let name = |part: FilteredPart| match part {
///     FilteredPart::Page(index) => format!("page {}", index + 1),
///     FilteredPart::Stream(object) => format!("object {}", object.num),
/// };
/// let parts = [FilteredPart::Page(0), FilteredPart::Stream(ObjRef::new(9, 0))];
/// assert_eq!(parts.map(name), ["page 1", "object 9"]);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilteredPart {
    /// What a page draws itself, by the page's place, as [`Pass::page`] has it.
    Page(u32),
    /// A content stream that is no page's own, as [`Pass::stream`] has it.
    Stream(ObjRef),
}

/// An operator of a content stream and its operands by themselves: what a
/// [`ContentOperation`] is.
///
/// How often a page uses each operator:
///
/// ```
/// # use std::collections::BTreeMap;
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::content_filter::{filter_parts, ContentStep, FilteredPart};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 9 9 re f 9 0 9 9 re f 1 w"));
/// let mut editor = Document::open(builder.finish())?.editor();
/// let mut used: BTreeMap<Vec<u8>, usize> = BTreeMap::new();
/// filter_parts(&mut editor, &[FilteredPart::Page(0)], false, |_, step: ContentStep| {
///     if !step.operator.is_empty() {
///         *used.entry(step.operator).or_default() += 1; // It is no more at the end.
///     }
///     Vec::new() // Nothing is changed.
/// });
/// assert_eq!(used.get(&b"re"[..]), Some(&2));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct ContentStep {
    /// Its place among the operations of its part, the first at 0.
    pub number: usize,
    /// [`ContentOperation::operator`]: empty at the end of the content.
    pub operator: Vec<u8>,
    /// [`ContentOperation::operands`].
    pub operands: Vec<Token>,
    /// [`ContentOperation::written`].
    pub written: Vec<u8>,
    /// [`ContentOperation::is_complete`].
    pub is_complete: bool,
    /// [`ContentOperation::state`], where the filter reads it.
    pub state: Option<StepState>,
}

/// The graphics state before an operation, by itself: what a [`ContentState`]
/// answers with.
///
/// The least line that a page draws, as wide as it is on paper:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::content_filter::{filter_parts, FilteredPart, StepState};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.raw(b"1 w 0 0 m 9 9 l S 0.5 0 0 0.5 0 0 cm 0 9 m 9 0 l S")
/// # });
/// let mut editor = Document::open(builder.finish())?.editor();
/// let on_paper = |state: &StepState| state.line.width * state.matrix[0].hypot(state.matrix[1]);
/// let mut least = f64::INFINITY;
/// filter_parts(&mut editor, &[FilteredPart::Page(0)], true, |_, step| {
///     if let (b"S", Some(state)) = (&step.operator[..], &step.state) {
///         least = least.min(on_paper(state));
///     }
///     Vec::new()
/// });
/// assert_eq!(least, 0.5);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct StepState {
    /// [`ContentState::matrix`].
    pub matrix: [f64; 6],
    /// [`ContentState::fill`].
    pub fill: Paint,
    /// [`ContentState::stroke`].
    pub stroke: Paint,
    /// [`ContentState::line`].
    pub line: LineState,
    /// [`ContentState::blend`].
    pub blend: BlendMode,
    /// [`ContentState::is_soft_masked`].
    pub is_soft_masked: bool,
    /// [`ContentState::font`].
    pub font: Option<Vec<u8>>,
    /// [`ContentState::font_size`].
    pub font_size: f64,
    /// [`ContentState::char_spacing`].
    pub char_spacing: f64,
    /// [`ContentState::word_spacing`].
    pub word_spacing: f64,
    /// [`ContentState::horizontal_scale`].
    pub horizontal_scale: f64,
    /// [`ContentState::leading`].
    pub leading: f64,
    /// [`ContentState::rise`].
    pub rise: f64,
    /// [`ContentState::render_mode`].
    pub render_mode: TextRenderMode,
    /// [`ContentState::text_matrix`].
    pub text_matrix: [f64; 6],
    /// [`ContentState::line_matrix`].
    pub line_matrix: [f64; 6],
}

impl StepState {
    fn of(state: ContentState<'_>) -> StepState {
        StepState {
            matrix: state.matrix(),
            fill: state.fill(),
            stroke: state.stroke(),
            line: state.line(),
            blend: state.blend(),
            is_soft_masked: state.is_soft_masked(),
            font: state.font().map(<[u8]>::to_vec),
            font_size: state.font_size(),
            char_spacing: state.char_spacing(),
            word_spacing: state.word_spacing(),
            horizontal_scale: state.horizontal_scale(),
            leading: state.leading(),
            rise: state.rise(),
            render_mode: state.render_mode(),
            text_matrix: state.text_matrix(),
            line_matrix: state.line_matrix(),
        }
    }
}

/// Something that a filter says of the operation at hand: a call of
/// [`ContentEdits`].
///
/// Every line of a page drawn twice as wide, by what a function says of each operation:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::content_filter::{filter_parts, ContentEdit, FilteredPart, Token};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"1.5 w 0 0 m 9 9 l S"));
/// # let document = Document::open(builder.finish())?;
/// let mut editor = document.editor();
/// let done = filter_parts(&mut editor, &[FilteredPart::Page(0)], false, |_, step| {
///     match (&step.operator[..], &step.operands[..]) {
///         (b"w", [Token::Number(width)]) => {
///             let operands = vec![Token::Number(2.0 * width)];
///             vec![ContentEdit::Write { operands, operator: step.operator }]
///         }
///         _ => Vec::new(),
///     }
/// });
/// assert!(done.iter().all(|part| part.is_ok()));
/// let page = editor.page_ref(0).ok_or("no page")?;
/// let content = editor.stream_bytes(editor.page_contents(page)[0]).ok_or("it has none")?;
/// assert!(content.starts_with(b"3 w"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum ContentEdit {
    /// [`ContentEdits::remove`].
    Remove,
    /// [`ContentEdits::keep`].
    Keep,
    /// [`ContentEdits::write`].
    Write {
        /// The operands, in their order.
        operands: Vec<Token>,
        /// The operator after them.
        operator: Vec<u8>,
    },
    /// [`ContentEdits::write_bytes`].
    WriteBytes(Vec<u8>),
    /// [`ContentEdits::write_first`].
    WriteFirst {
        /// The operands, in their order.
        operands: Vec<Token>,
        /// The operator after them.
        operator: Vec<u8>,
    },
    /// [`ContentEdits::place`]: what stands for the operation now may be taken
    /// back later, by its number.
    Mark,
    /// [`ContentEdits::take_back`] of the operation that was marked.
    TakeBack {
        /// The number of that operation. One that was not marked is left.
        number: usize,
        /// Whether what was written for it goes alone, and the operation itself
        /// stands where it stood ([`Place::written`]).
        is_written_alone: bool,
    },
}

/// A function as the filter it is, of one part.
struct Asked<'f> {
    part: usize,
    number: usize,
    reads_state: bool,
    marks: HashMap<usize, Place>,
    ask: &'f mut dyn FnMut(usize, ContentStep) -> Vec<ContentEdit>,
}

impl ContentFilter for Asked<'_> {
    fn reads_state(&self) -> bool {
        self.reads_state
    }

    fn operation(&mut self, operation: &ContentOperation<'_>, edits: &mut ContentEdits<'_>) {
        let number = self.number;
        self.number += 1;
        let step = ContentStep {
            number,
            operator: operation.operator().to_vec(),
            operands: operation.operands().to_vec(),
            written: operation.written().to_vec(),
            is_complete: operation.is_complete(),
            state: operation.state().map(StepState::of),
        };
        for edit in (self.ask)(self.part, step) {
            match edit {
                ContentEdit::Remove => edits.remove(),
                ContentEdit::Keep => edits.keep(),
                ContentEdit::Write { operands, operator } => edits.write(&operands, &operator),
                ContentEdit::WriteBytes(content) => edits.write_bytes(&content),
                ContentEdit::WriteFirst { operands, operator } => {
                    edits.write_first(&operands, &operator);
                }
                ContentEdit::Mark => {
                    self.marks.insert(number, edits.place());
                }
                ContentEdit::TakeBack {
                    number,
                    is_written_alone,
                } => {
                    let marked = self.marks.remove(&number);
                    if let Some(place) = marked {
                        edits.take_back(if is_written_alone {
                            place.written()
                        } else {
                            place
                        });
                    }
                }
            }
        }
    }
}

/// Runs a filter over each of `parts`, in one [`Pass`]: `filter` is called with
/// the place of the part and each operation of its content, and answers with
/// what is to be done of it, one thing after the other. An operation of which it
/// says nothing stays as it is written.
///
/// Where it `reads_state` each operation has the graphics state before it, which
/// costs the content's interpretation ([`ContentFilter::reads_state`]).
///
/// Each part answers for itself, as [`Pass::page`] and [`Pass::stream`] do.
///
/// ```
/// use tinker_pdf::content_filter::{filter_parts, ContentEdit, FilteredPart};
/// use tinker_pdf::{Document, DocumentBuilder};
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(200.0, 100.0, |page| page.raw(b"0 w 1 0 0 rg 10 10 50 50 re f"));
/// let mut editor = Document::open(builder.finish())?.editor();
/// // No line is set to a hairline.
/// let applied = filter_parts(&mut editor, &[FilteredPart::Page(0)], false, |_, step| {
///     match step.operator.as_slice() {
///         b"w" => vec![ContentEdit::Remove],
///         _ => Vec::new(),
///     }
/// });
/// assert_eq!(applied[0].as_ref().map(|applied| applied.written.len()), Ok(1));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn filter_parts(
    editor: &mut DocumentEditor,
    parts: &[FilteredPart],
    reads_state: bool,
    mut filter: impl FnMut(usize, ContentStep) -> Vec<ContentEdit>,
) -> Vec<Result<Applied, FilterError>> {
    let _entry = editor.enter("content_filter::filter_parts");
    let mut pass = Pass::new(editor);
    let run = |(at, part): (usize, &FilteredPart)| {
        let mut own = Asked {
            part: at,
            number: 0,
            reads_state,
            marks: HashMap::new(),
            ask: &mut filter,
        };
        match part {
            FilteredPart::Page(index) => pass.page(*index, &mut own),
            FilteredPart::Stream(stream) => pass.stream(*stream, &mut own),
        }
    };
    parts.iter().enumerate().map(run).collect()
}
