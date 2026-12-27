//! A filter over the operations of a content stream
//! (`docs/design/page-objects.md`, "The filter"): each operation is handed to
//! it in turn, in the order they are written, and it says what stands in its
//! place.
//!
//! Three parts, each of use without the others:
//!
//! - **The reading.** [`run`] takes the operations from the interpreter's own
//!   reports ([`Device::operation`]), with the graphics state before each.
//!   [`read`] takes them from [`Operations`], which reads a stream the way the
//!   interpreter does and runs nothing, for a filter that asks nothing of the
//!   state.
//! - **What is made of them.** [`Edits`] keeps, for each operation, whether it
//!   stands, goes, or gives way to something written through the token writer
//!   ([`crate::emit`]).
//! - **The splice.** What it comes to is a list of [`Replacement`]s, so an
//!   operation nothing was said of is copied as the bytes it was written in.

use core::ops::Range;
use std::borrow::Cow;
use std::collections::BTreeMap;

use tinker_pdf_cos::Work;

use crate::device::{Device, Operation};
use crate::emit::write_operation;
use crate::interpret::{inline_image_end, interpret, interpret_counted, FontSource, MAX_OPERANDS};
use crate::splice::{splice, spliced, Replacement, SpliceError, MAX_REPLACED_BYTES};
use crate::state::{GraphicsState, Matrix};
use crate::tokenizer::{is_delimiter, Token, Tokenizer};

/// What rewrites a content stream, an operation at a time.
///
/// Every operation of the stream is handed over once, in order; the last is the
/// stream's end, an [`Operation`] with no operator ([`Operation::operator`]),
/// where something may be written after all the others.
pub trait Filter {
    /// `content` is about to be read, in the parts that `edits` has it in: for a filter
    /// that has to know of a stream what stands further on in it.
    fn begins(&mut self, content: &[u8], edits: &mut Edits) {
        let _ = (content, edits);
    }

    /// Says with `edits` what stands in the place of `operation`. Where it says
    /// nothing the operation stands as it is written.
    ///
    /// `state` is the graphics state before it, or `None` where the stream is
    /// read without being run ([`read`]).
    fn operation(
        &mut self,
        operation: &Operation<'_>,
        state: Option<&GraphicsState>,
        edits: &mut Edits,
    );
}

/// Hands `filter` each of `operations`, none of them run: a filter that needs
/// no graphics state pays for no more than the reading.
pub fn read(mut operations: Operations<'_>, edits: &mut Edits, filter: &mut dyn Filter) {
    filter.begins(operations.content, edits);
    while let Some(operation) = operations.next_operation() {
        edits.at(&operation);
        filter.operation(&operation, None, edits);
    }
}

/// Hands `filter` each operation of `content` as the interpreter is about to
/// run it, begun in the space `initial` maps to the page's with the names of
/// `fonts`, with the graphics state before it. What the run reads counts into
/// `work`, where there is one, as [`interpret_counted`] counts it.
///
/// The operations are the ones `content` holds. A form it draws, the group of a
/// soft mask it sets and a glyph procedure it runs are streams of their own,
/// and what is drawn there leaves the state here as it was (8.10.1).
pub fn run<F: FontSource>(
    content: &[u8],
    initial: Matrix,
    fonts: &F,
    work: Option<&Work>,
    edits: &mut Edits,
    filter: &mut dyn Filter,
) {
    filter.begins(content, edits);
    let mut device = Hearing { filter, edits };
    match work {
        Some(work) => interpret_counted(content, initial, &mut device, fonts, work),
        None => interpret(content, initial, &mut device, fonts),
    }
}

/// The device [`run`] has the interpreter report to.
struct Hearing<'r> {
    filter: &'r mut dyn Filter,
    edits: &'r mut Edits,
}

impl Device for Hearing<'_> {
    fn reads_operations(&self) -> bool {
        true
    }

    fn operation(&mut self, operation: &Operation<'_>, state: &GraphicsState) {
        // A glyph procedure is run whatever a device says, and its operations
        // are not of this stream.
        if operation.depth == 0 {
            self.edits.at(operation);
            self.filter.operation(operation, Some(state), self.edits);
        }
    }

    fn begin_form(&mut self, _id: u64, _name: &[u8]) -> bool {
        false
    }
}

/// The operations of a content stream as it is written, none of them run.
///
/// The interpreter's reading of the stream: the same operators over the same
/// spans with the same operands, an inline image taken whole through its `EI`
/// (8.9.7), and the stream's end last. What only running it can tell is not
/// told: [`Operation::text_matrix`] and [`Operation::line_matrix`] are the
/// identity.
///
/// ```
/// use tinker_pdf_content::filter::Operations;
///
/// let mut operations = Operations::new(b"1 0 0 rg 0 0 5 5 re f");
/// let mut operators = Vec::new();
/// while let Some(operation) = operations.next_operation() {
///     operators.push(String::from_utf8_lossy(operation.operator).into_owned());
/// }
/// assert_eq!(operators, ["rg", "re", "f", ""]);
/// ```
pub struct Operations<'a> {
    content: &'a [u8],
    tokens: Tokenizer<'a>,
    operands: Vec<Token>,
    operator: Vec<u8>,
    /// How many operands of one operation are kept at least, its latest.
    most: usize,
    /// Where the next operation begins.
    begun: usize,
    /// Whether the stream's end was handed over.
    ended: bool,
}

impl<'a> Operations<'a> {
    /// The operations of `content`, each with the operands the interpreter
    /// reads: where it is written with more than are kept ([`MAX_OPERANDS`]),
    /// its latest, and [`Operation::complete`] false.
    #[must_use]
    pub fn new(content: &'a [u8]) -> Operations<'a> {
        Operations {
            content,
            tokens: Tokenizer::new(content),
            operands: Vec::new(),
            operator: Vec::new(),
            most: MAX_OPERANDS,
            begun: 0,
            ended: false,
        }
    }

    /// The same, each with every operand it is written with, however many: for
    /// a filter that may let nothing pass unread because this interpreter would
    /// not read it, since another reader may.
    #[must_use]
    pub fn whole(content: &'a [u8]) -> Operations<'a> {
        Operations {
            most: usize::MAX,
            ..Operations::new(content)
        }
    }

    /// The next operation, or `None` past the stream's end.
    pub fn next_operation(&mut self) -> Option<Operation<'_>> {
        if self.ended {
            return None;
        }
        self.operands.clear();
        let mut complete = true;
        loop {
            match self.tokens.next_token() {
                Some(Token::Operator(operator)) => {
                    // 8.9.7: an inline image's samples are no tokens.
                    if operator == b"BI" {
                        let rest = self.tokens.rest();
                        let end = inline_image_end(rest);
                        complete &= end.is_some();
                        let taken = end.unwrap_or(rest.len());
                        let to = self.tokens.position().saturating_add(taken);
                        self.tokens.seek(to);
                    }
                    self.operator = operator;
                    break;
                }
                Some(operand) => {
                    self.operands.push(operand);
                    // Cut back where the interpreter cuts its stack back.
                    if self.operands.len() / 2 >= self.most {
                        self.operands.drain(..self.operands.len() - self.most);
                        complete = false;
                    }
                }
                None => {
                    self.ended = true;
                    self.operator.clear();
                    break;
                }
            }
        }
        let end = match self.ended {
            true => self.content.len(),
            false => self.tokens.position(),
        };
        let span = self.begun..end;
        self.begun = end;
        Some(Operation {
            stream: 0,
            depth: 0,
            written: self.content.get(span.clone()).unwrap_or_default(),
            span,
            operator: &self.operator,
            operands: &self.operands,
            complete,
            text_matrix: Matrix::IDENTITY,
            line_matrix: Matrix::IDENTITY,
        })
    }
}

/// What a [`Filter`] makes of a stream: for each operation it was handed, what
/// stands in its place.
///
/// An operation stands as it is written until something is said of it.
/// [`Edits::write`] writes another in its place, as often as it is called and
/// in that order; [`Edits::keep`] has the operation itself stand among those,
/// after what was written before the call; and [`Edits::remove`] has it go with
/// nothing in its place.
///
/// ```
/// use tinker_pdf_content::filter::{self, Edits, Filter, Operations};
/// use tinker_pdf_content::{GraphicsState, Operation, Token};
///
/// /// Draws every line twice as wide.
/// struct Wider;
/// impl Filter for Wider {
///     fn operation(&mut self, operation: &Operation, _: Option<&GraphicsState>, edits: &mut Edits) {
///         if let (b"w", [Token::Number(width)]) = (operation.operator, operation.operands) {
///             edits.write(&[Token::Number(width * 2.0)], b"w");
///         }
///     }
/// }
///
/// let content = b"1.5 w 0 0 m 9 9 l S";
/// let mut edits = Edits::new();
/// filter::read(Operations::new(content), &mut edits, &mut Wider);
/// assert_eq!(&*edits.stream(content)?, b"3 w\n 0 0 m 9 9 l S");
/// # Ok::<(), tinker_pdf_content::splice::SpliceError>(())
/// ```
#[derive(Clone, Debug, Default)]
pub struct Edits {
    /// Where each part of the stream but the first begins, in order.
    joints: Vec<usize>,
    here: Here,
    /// The spans replaced, in order and apart, and what of `written` stands in
    /// the place of each.
    pieces: Vec<Piece>,
    written: Vec<u8>,
    /// What stands before the first operation.
    first: Vec<u8>,
    /// By where the operation begins, and where in `written` what goes of it does.
    taken_back: BTreeMap<(usize, usize), Place>,
    /// Whether no more white space is put than keeps two tokens apart.
    is_tight: bool,
    /// Whether as much may be written as is asked.
    unbounded: bool,
    /// How many places the filter holds itself ([`Edits::hold`]).
    held: usize,
    /// Why no more is held of the stream, where more was asked than may be.
    refused: Option<SpliceError>,
}

/// How many places of a stream are told apart at the most: spans that something else
/// stands in, or nothing; operations that are taken back; and what a filter holds of the
/// stream itself ([`Edits::hold`]).
///
/// What is held of a place is many times as long as the shortest operator, and a stream of
/// millions of those is a file of kilobytes. Past this what is said of the stream is
/// refused ([`SpliceError::TooMany`]) and no more of it is held. Operations beside one
/// another that all give way are one place, so a filter that writes a stream anew
/// may do it to one of any length.
///
/// | | Places |
/// | --- | --- |
/// | The most any fixture in this repository tells apart | 4 194 304 |
/// | A 200-page comic, whose pages draw one image by four operators | 4 |
/// | A dense 200-page fixed document, 2 000 elements and 40 000 segments a page | 80 000 |
/// | A 300-page reflowable book, 2 500 glyphs a page, each by three operators | 30 000 |
/// | **This cap** | **4 194 304** |
///
/// An element is five operators that show text, of each of which four places are held where
/// text becomes outlines, and a segment is one that is taken back. The fixtures' figure is
/// the cap itself: the test that fires it goes to that and past it.
pub const MAX_PLACES: usize = 1 << 22;

/// The operation at hand.
#[derive(Clone, Debug, Default)]
struct Here {
    span: Range<usize>,
    /// Where in the span its own bytes begin: past what ends the part before
    /// it, where it is the first of a part.
    own: usize,
    /// Whether white space stands right before its own bytes, or nothing.
    is_apart: bool,
    /// Whether it ends in white space.
    ends_apart: bool,
    /// The first byte of all it is written in.
    first: Option<u8>,
    /// Where in [`Edits::written`] what stands for it begins.
    from: usize,
    said: Said,
}

/// What was said of the operation at hand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Said {
    #[default]
    Nothing,
    /// What is written stands in its place, which may be nothing.
    Gone,
    /// It stands among what is written.
    Kept,
}

#[derive(Clone, Debug)]
struct Piece {
    span: Range<usize>,
    written: Range<usize>,
    /// Whether white space stands right before it, or nothing.
    is_apart: bool,
    /// Whether it goes on into another part than the one it begins in.
    crosses: bool,
}

/// What stands for one operation in [`Edits`], to take back later
/// ([`Edits::take_back`]).
///
/// ```
/// use tinker_pdf_content::filter::{Edits, Operations, Place};
///
/// // `q 1 w Q` draws nothing, which nothing before its `Q` says.
/// let content = b"q 1 w Q 0 0 5 5 re f";
/// let (mut operations, mut edits) = (Operations::new(content), Edits::new());
/// let mut run: Vec<Place> = Vec::new();
/// while let Some(operation) = operations.next_operation() {
///     edits.at(&operation);
///     run.push(edits.place());
///     if operation.operator == b"Q" {
///         run.drain(..).for_each(|place| edits.take_back(place));
///     }
/// }
/// assert_eq!(edits.stream(content)?.trim_ascii(), b"0 0 5 5 re f");
/// # Ok::<(), tinker_pdf_content::splice::SpliceError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    span: Range<usize>,
    written: Range<usize>,
    stands: bool,
}

impl Place {
    /// What was written for the operation alone: taken back, the operation
    /// itself stands where it stood.
    ///
    /// ```
    /// use tinker_pdf_content::filter::{Edits, Operations};
    ///
    /// let content = b"0 0 5 5 re f";
    /// let (mut operations, mut edits) = (Operations::new(content), Edits::new());
    /// edits.at(&operations.next_operation().ok_or("the rectangle")?);
    /// // A `q` before the rectangle, which itself is kept.
    /// edits.write(&[], b"q");
    /// let saved = edits.place().written();
    /// edits.keep();
    /// // Nothing that follows wants the state back, so the `q` goes again.
    /// edits.take_back(saved);
    /// assert_eq!(&*edits.stream(content)?, content);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn written(mut self) -> Place {
        self.stands = false;
        self
    }

    /// What was written from this on through `later`, which stands after it.
    ///
    /// ```
    /// use tinker_pdf_content::filter::{Edits, Operations};
    /// use tinker_pdf_content::Token;
    ///
    /// // Every width doubled, and of three in a row only the last is wanted.
    /// let content = b"1 w 2 w 3 w";
    /// let (mut operations, mut edits) = (Operations::new(content), Edits::new());
    /// let mut places = Vec::new();
    /// while let Some(operation) = operations.next_operation() {
    ///     edits.at(&operation);
    ///     if let [Token::Number(width)] = operation.operands {
    ///         edits.write(&[Token::Number(2.0 * width)], b"w");
    ///         places.push(edits.place());
    ///     }
    /// }
    /// edits.take_back(places[0].clone().to(&places[1]));
    /// assert_eq!(edits.stream(content)?.trim_ascii(), b"6 w");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn to(self, later: &Place) -> Place {
        Place {
            span: self.span.start..later.span.end.max(self.span.end),
            written: self.written.start..later.written.end.max(self.written.end),
            stands: false,
        }
    }

    /// What was written for the operation since `earlier` was asked, alone.
    ///
    /// ```
    /// use tinker_pdf_content::filter::{Edits, Operations};
    /// use tinker_pdf_content::Token;
    ///
    /// let content = b"1 w 0 0 m 9 9 l S";
    /// let (mut operations, mut edits) = (Operations::new(content), Edits::new());
    /// edits.at(&operations.next_operation().ok_or("the width")?);
    /// edits.write(&[Token::Number(2.0)], b"w");
    /// let wider = edits.place();
    /// // Round ends as well, which go again, and the width stays.
    /// edits.write(&[Token::Number(1.0)], b"J");
    /// edits.take_back(edits.place().since(&wider));
    /// assert_eq!(edits.stream(content)?.trim_ascii(), b"2 w\n 0 0 m 9 9 l S");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn since(self, earlier: &Place) -> Place {
        let from = earlier.written.end.min(self.written.end);
        Place {
            written: from..self.written.end,
            ..self.written()
        }
    }

    /// Takes in `next`, the place of the operation right after, where nothing was
    /// written for either: both are taken back as one. Whether it does.
    ///
    /// ```
    /// use tinker_pdf_content::filter::{Edits, Operations};
    ///
    /// let content = b"q Q 0 0 5 5 re f";
    /// let (mut operations, mut edits) = (Operations::new(content), Edits::new());
    /// edits.at(&operations.next_operation().ok_or("the q")?);
    /// let mut both = edits.place();
    /// edits.at(&operations.next_operation().ok_or("the Q")?);
    /// assert!(both.goes_on(&edits.place()));
    /// edits.take_back(both);
    /// assert_eq!(edits.stream(content)?.trim_ascii(), b"0 0 5 5 re f");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn goes_on(&mut self, next: &Place) -> bool {
        let is_bare = |place: &Place| place.stands && place.written.is_empty();
        let goes_on = self.span.end == next.span.start && is_bare(self) && is_bare(next);
        if goes_on {
            self.span.end = next.span.end;
        }
        goes_on
    }
}

impl Edits {
    /// Of a stream read whole.
    #[must_use]
    pub fn new() -> Edits {
        Edits::default()
    }

    /// Of a stream made of several, joined: `joints` is where each but the first
    /// begins in it, in order.
    ///
    /// A replacement then stands in the part its operation begins in, and what
    /// is done to one part leaves the others as they are: only an operation
    /// written across a joint, which 7.8.2 admits, changes two.
    #[must_use]
    pub fn in_parts(joints: Vec<usize>) -> Edits {
        Edits {
            joints,
            ..Edits::default()
        }
    }

    /// The same, writing as much as is asked in as many places. Otherwise a filter that
    /// writes [`MAX_REPLACED_BYTES`] more than was read, or tells more than
    /// [`MAX_PLACES`] places apart, is refused at the end, and what it goes on to write
    /// is not held.
    #[must_use]
    pub fn unbounded(mut self) -> Edits {
        self.unbounded = true;
        self
    }

    /// From here on puts no more white space between two operations than keeps them
    /// apart (7.2.3): one that is written begins right after the one before it where
    /// that is written too and one of the two bytes that meet is a delimiter.
    pub fn tighten(&mut self) {
        self.is_tight = true;
    }

    /// Whether the operation at hand is the first of a part of the stream, the first
    /// part aside ([`Edits::in_parts`]).
    #[must_use]
    pub fn begins_a_part(&self) -> bool {
        self.joints.binary_search(&self.here.own).is_ok()
    }

    /// Whether the operation at hand begins in one part of the stream and goes on into
    /// another.
    #[must_use]
    pub fn crosses_a_joint(&self) -> bool {
        self.is_parted(&(self.here.own..self.here.span.end))
    }

    /// Whether what stands at `span` is of more than one part of the stream.
    #[must_use]
    pub fn is_parted(&self, span: &Range<usize>) -> bool {
        let next = self.joints.partition_point(|joint| *joint <= span.start);
        let joint = self.joints.get(next);
        joint.is_some_and(|joint| *joint < span.end)
    }

    /// Goes on to `operation`, which follows the one before it in the stream:
    /// what is said from here on is of it.
    pub fn at(&mut self, operation: &Operation<'_>) {
        self.close();
        let first = operation.written.first().copied();
        // Where they are kept no further apart than they have to be, that waits for what
        // is said of it.
        if !self.is_tight && first.is_some_and(|first| !is_space(first)) {
            self.part(operation.span.start, first);
        }
        let follows = self.here.span.end == operation.span.start;
        let after_space = operation.span.start == 0 || (follows && self.here.ends_apart);
        let own = self.own_start(operation);
        self.here = Here {
            // A part ends in the line feed that joins it to the next.
            is_apart: own > operation.span.start || after_space,
            own,
            span: operation.span.clone(),
            ends_apart: match operation.written.last() {
                Some(last) => is_space(*last),
                None => after_space,
            },
            first,
            from: self.written.len(),
            said: Said::Nothing,
        };
    }

    /// Where the bytes of `operation` begin that are of the part its first token
    /// stands in.
    fn own_start(&self, operation: &Operation<'_>) -> usize {
        let Range { start, end } = operation.span;
        let first = self.joints.partition_point(|joint| *joint <= start);
        let within = self.joints.get(first).is_some_and(|joint| *joint <= end);
        if !within {
            return start;
        }
        let token = start.saturating_add(Tokenizer::start_of_first(operation.written));
        let before = self.joints.partition_point(|joint| *joint <= token);
        let last = before.checked_sub(1).and_then(|at| self.joints.get(at));
        last.map_or(start, |joint| start.max(*joint))
    }

    /// Has the operation at hand stand as it is written, after what was written
    /// in its place so far and before what is written next.
    pub fn keep(&mut self) {
        let begins = self.here.own == self.here.span.start;
        self.part(self.here.own, self.here.first.filter(|_| begins));
        self.here.said = Said::Kept;
    }

    /// Has the operation at hand stand as it is written from byte `from` of
    /// [`Operation::written`] on, and what is written before that go: the white
    /// space and the comments that lead it, or operands it does not take.
    pub fn keep_from(&mut self, from: usize) {
        let Range { start, end } = self.here.span;
        let from = start.saturating_add(from).clamp(self.here.own, end);
        if from < end {
            self.part(self.here.own, None);
        }
        self.give_way(from, true);
        if let Some(piece) = self.pieces.last_mut() {
            // Its first token may not run on from the last one before it.
            let runs_on = piece.written.is_empty() && !piece.is_apart;
            if runs_on && self.here.own < from && from < end {
                self.written.push(b'\n');
                piece.written.end = self.written.len();
                piece.is_apart = true;
            }
        }
        self.here.own = from;
        self.here.said = Said::Kept;
    }

    /// Has the operation at hand go. What is written in its place stands.
    pub fn remove(&mut self) {
        if self.here.said == Said::Nothing {
            self.here.said = Said::Gone;
        }
    }

    /// Has the operation at hand go, and with it `before`, which stands for operations
    /// that came before it. Where they are the ones right before it nothing more is held
    /// of them than of the one.
    pub fn remove_with(&mut self, before: Place) {
        let begun = before.span.start;
        let is_bare = before.stands && before.written.is_empty();
        let is_right_before = before.span.end == self.here.own && self.here.said == Said::Nothing;
        let is_free = |piece: &Piece| piece.span.end <= begun;
        if is_bare && is_right_before && self.pieces.last().is_none_or(is_free) {
            self.here.own = begun;
            self.here.span.start = begun;
            self.here.is_apart = false;
        } else {
            self.take_back(before);
        }
        self.remove();
    }

    /// Has the operation at hand go where it was to stand itself too
    /// ([`Edits::keep`]). What was written before it stands, and nothing may have
    /// been written after it yet: what is written next stands in its place.
    pub fn withdraw(&mut self) {
        let end = self.here.span.end;
        let is_before = |piece: &Piece| piece.span.start < end;
        if self.pieces.last().is_none_or(is_before) {
            self.here.said = Said::Gone;
        }
    }

    /// Writes an operation (7.8.2) in the place of the one at hand, after what
    /// was written there before.
    pub fn write(&mut self, operands: &[Token], operator: &[u8]) {
        self.write_with(|out| write_operation(out, operands, operator));
    }

    /// Writes `bytes`, whole operations, in the place of the operation at hand,
    /// after what was written there before.
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        self.write_with(|out| out.extend_from_slice(bytes));
    }

    /// Has `write` add whole operations to what stands in the place of the
    /// operation at hand.
    ///
    /// What it is handed is everything written for the stream so far, which it
    /// only adds to: a filter that writes every operation anew finds in its
    /// length where in the result it stands.
    pub fn write_with(&mut self, write: impl FnOnce(&mut Vec<u8>)) {
        self.write_after(false, write);
    }

    /// The same of what goes on right where something written before it ends, for the
    /// operation at hand or for one before it with nothing that stands between: the two
    /// are whole operations together.
    pub fn write_on(&mut self, write: impl FnOnce(&mut Vec<u8>)) {
        self.write_after(true, write);
    }

    fn write_after(&mut self, goes_on: bool, write: impl FnOnce(&mut Vec<u8>)) {
        self.remove();
        if self.refused.is_some() {
            return;
        }
        let (place, is_apart) = match self.here.said {
            Said::Kept => (self.here.span.end, self.here.ends_apart),
            _ => (self.here.own, self.here.is_apart),
        };
        if !goes_on && !self.is_tight {
            self.part(place, None);
        }
        self.stand_at(place, is_apart);
        let begun = self.written.len();
        write(&mut self.written);
        if !goes_on && self.is_tight {
            self.set_apart(begun);
        }
        if let Some(piece) = self.pieces.last_mut() {
            piece.written.end = self.written.len();
        }
        let beyond = self.written.len().saturating_sub(self.here.span.end);
        if !self.unbounded && beyond > MAX_REPLACED_BYTES {
            self.refused = Some(SpliceError::TooLarge { bytes: beyond });
        }
    }

    /// Says that the filter itself holds `places` more of the stream, to take back
    /// later, and answers whether it may: with those held here they are bounded by
    /// [`MAX_PLACES`], past which the stream is refused at the end.
    pub fn hold(&mut self, places: usize) -> bool {
        self.held = self.held.saturating_add(places);
        self.has_room(0)
    }

    /// Whether `more` places may be told apart.
    fn has_room(&mut self, more: usize) -> bool {
        let made = self.pieces.len() + self.taken_back.len() + more;
        if !self.unbounded && made.saturating_add(self.held) > MAX_PLACES {
            self.refused.get_or_insert(SpliceError::TooMany);
        }
        self.refused.is_none()
    }

    /// Writes an operation before the first of the stream, after what was
    /// written there before.
    pub fn write_first(&mut self, operands: &[Token], operator: &[u8]) {
        write_operation(&mut self.first, operands, operator);
    }

    /// What stands for the operation at hand, as it does now.
    #[must_use]
    pub fn place(&self) -> Place {
        Place {
            span: self.here.own..self.here.span.end,
            written: self.here.from..self.written.len(),
            stands: self.here.said != Said::Gone,
        }
    }

    /// Takes out what stood for an operation when [`Edits::place`] was asked: a
    /// filter often knows only from what follows that an operation does nothing.
    /// Several places of one operation go each.
    pub fn take_back(&mut self, place: Place) {
        if self.has_room(1) {
            let at = (place.span.start, place.written.start);
            self.taken_back.insert(at, place);
        }
    }

    /// Puts white space before what was written from `begun` on, where it would run on
    /// from what is written before it in the same place.
    fn set_apart(&mut self, begun: usize) {
        let runs_on =
            |byte: Option<&u8>| byte.is_some_and(|byte| !is_space(*byte) && !is_delimiter(*byte));
        let begins = self
            .pieces
            .last()
            .map_or(begun, |piece| piece.written.start);
        let before = self.written.get(begins..begun).and_then(<[u8]>::last);
        if runs_on(before) && runs_on(self.written.get(begun)) {
            self.written.insert(begun, b'\n');
        }
    }

    /// Has what was written up to `place` end in white space, so that what follows
    /// it there, which begins with `next` where that is known, stands apart from it.
    fn part(&mut self, place: usize, next: Option<u8>) {
        let is_apart = self.is_tight && next.is_some_and(is_delimiter);
        let Some(piece) = self.pieces.last_mut() else {
            return;
        };
        let runs_on = |last: &u8| !is_apart && !is_space(*last);
        if piece.span.end == place && !piece.written.is_empty() {
            if self.written.last().is_some_and(runs_on) {
                self.written.push(b'\n');
            }
            piece.written.end = self.written.len();
        }
    }

    /// Has the last piece end at `place`: the one that does, or one of nothing.
    fn stand_at(&mut self, place: usize, is_apart: bool) {
        let begins_a_part = self.joints.binary_search(&place).is_ok();
        let last = self.pieces.last().filter(|piece| piece.span.end == place);
        let crosses = last.is_some_and(|piece| piece.crosses);
        let is_written = last.is_some_and(|piece| !piece.written.is_empty());
        // One that was put here for this very operation is gone on with too.
        let own = last.is_some_and(|piece| piece.span.is_empty());
        let is_new = last.is_none() || !(own || !crosses && !begins_a_part);
        if is_new && self.has_room(1) {
            self.pieces.push(Piece {
                span: place..place,
                written: self.written.len()..self.written.len(),
                // What crosses a joint stands before it, all of it.
                is_apart: is_apart || crosses && is_written,
                crosses: false,
            });
        }
    }

    /// Has what was said of the operation at hand stand.
    fn close(&mut self) {
        if self.is_tight && self.here.said == Said::Nothing {
            let first = self.here.first.filter(|first| !is_space(*first));
            if first.is_some() {
                self.part(self.here.span.start, first);
            }
        }
        if self.here.said == Said::Gone {
            let is_anew = self.written.len() > self.here.from;
            self.give_way(self.here.span.end, is_anew);
        }
    }

    /// Has the bytes of the operation at hand up to `end` give way to what was
    /// written there; and `with_lead`, what leads it at the end of the part
    /// before go with them: the white space and the comments there, but for the
    /// line feed that joins the two parts.
    fn give_way(&mut self, end: usize, with_lead: bool) {
        let (own, start) = (self.here.own, self.here.span.start);
        self.stand_at(own, self.here.is_apart);
        let at = self.pieces.len().saturating_sub(1);
        let Some(piece) = self.pieces.get_mut(at) else {
            return;
        };
        piece.span.end = end;
        let begun = piece.span.start;
        let next = self.joints.partition_point(|joint| *joint <= begun);
        piece.crosses = self.joints.get(next).is_some_and(|joint| *joint < end);
        let led = start..own.saturating_sub(1);
        if led.is_empty() || !with_lead {
            return;
        }
        let written = piece.written.start;
        let before = at.checked_sub(1).and_then(|at| self.pieces.get_mut(at));
        match before.filter(|before| before.span.end == start && !before.crosses) {
            Some(before) => before.span.end = led.end,
            None => self.pieces.insert(
                at,
                Piece {
                    span: led,
                    written: written..written,
                    is_apart: false,
                    crosses: false,
                },
            ),
        }
    }

    /// The replacements that make of the stream what was said of its operations.
    ///
    /// # Errors
    ///
    /// [`SpliceError::TooLarge`] where they write more than they may, and
    /// [`SpliceError::TooMany`] where they are of more places.
    pub fn finish(mut self) -> Result<Vec<Replacement>, SpliceError> {
        self.close();
        if let Some(refused) = self.refused {
            return Err(refused);
        }
        let mut made = Vec::with_capacity(self.pieces.len() + self.taken_back.len() + 1);
        if !self.first.is_empty() {
            made.push(replacement(0..0, std::mem::take(&mut self.first)));
        }
        // The one piece of a stream written whole anew is all that was written.
        if let ([piece], true) = (self.pieces.as_slice(), self.taken_back.is_empty()) {
            if piece.is_apart {
                made.push(replacement(piece.span.clone(), self.written));
                return Ok(made);
            }
        }
        let places = self.taken_back.values();
        let mut texts = places.clone().map(|place| &place.written).peekable();
        let gone = places.filter(|place| place.stands);
        let mut gone = gone.map(|place| place.span.clone()).peekable();
        // Where the last span replaced ends, and the last replaced by nothing.
        let (mut to, mut gone_to) = (0, None);
        for piece in &self.pieces {
            while let Some(span) = gone.next_if(|span| span.start < piece.span.start) {
                // What was said of it later may have put it in a piece.
                if span.start >= to {
                    (to, gone_to) = (span.end, Some(span.end));
                    made.push(replacement(span, Vec::new()));
                }
            }
            let mut with = Vec::with_capacity(piece.written.len());
            let mut at = piece.written.start;
            while let Some(text) = texts.peek() {
                if text.start >= piece.written.end {
                    break;
                }
                let until = text.start.max(at);
                with.extend_from_slice(self.written.get(at..until).unwrap_or_default());
                at = at.max(text.end);
                if text.end > piece.written.end {
                    break;
                }
                texts.next();
            }
            let rest = at.min(piece.written.end)..piece.written.end;
            with.extend_from_slice(self.written.get(rest).unwrap_or_default());
            // What is written begins between two tokens, wherever it stands.
            let is_apart = piece.is_apart && gone_to != Some(piece.span.start);
            if self.is_tight && with.len() > 1 && with.first() == Some(&b'\n') {
                // It parts this from what was taken back.
                with.remove(0);
            }
            let needs_none = |first: &u8| is_space(*first) || is_delimiter(*first);
            let is_apart = is_apart || self.is_tight && with.first().is_some_and(needs_none);
            if !is_apart && !with.is_empty() {
                with.insert(0, b'\n');
            }
            to = piece.span.end;
            if with.is_empty() {
                gone_to = Some(to);
            }
            made.push(replacement(piece.span.clone(), with));
        }
        for span in gone.filter(|span| span.start >= to) {
            made.push(replacement(span, Vec::new()));
        }
        Ok(made)
    }

    /// What is made of `content`, the stream whose operations these are of;
    /// borrowed where that is what it was.
    ///
    /// # Errors
    ///
    /// What [`splice`] refuses, and [`SpliceError::TooLarge`] where more is
    /// written than may be.
    pub fn stream(self, content: &[u8]) -> Result<Cow<'_, [u8]>, SpliceError> {
        let unbounded = self.unbounded;
        let mut made = self.finish()?;
        match (made.as_mut_slice(), unbounded) {
            ([whole], true) if whole.span == (0..content.len()) => {
                Ok(Cow::Owned(std::mem::take(&mut whole.with)))
            }
            (made, true) => Ok(spliced(content, made)),
            (made, false) => splice(content, made),
        }
    }
}

fn replacement(span: Range<usize>, with: Vec<u8>) -> Replacement {
    Replacement { span, with }
}

/// White space between tokens (7.2.3).
fn is_space(byte: u8) -> bool {
    byte.is_ascii_whitespace() || byte == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::ImageRef;
    use crate::emit::write_compact_operation;
    use proptest::prelude::*;

    /// The committed seeds of the fuzz targets that read content.
    fn seeds() -> Vec<(String, Vec<u8>)> {
        let mut seeds = Vec::new();
        for target in ["content_tokenizer", "content_stream", "content_objects"] {
            let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fuzz/corpus/");
            for entry in std::fs::read_dir(format!("{directory}{target}")).expect("seeds") {
                let path = entry.expect("an entry").path();
                let bytes = std::fs::read(&path).expect("a seed");
                seeds.push((path.display().to_string(), bytes));
            }
        }
        seeds.sort();
        assert!(!seeds.is_empty());
        seeds
    }

    /// An operation, owned.
    #[derive(Debug, PartialEq)]
    struct Read {
        span: Range<usize>,
        written: Vec<u8>,
        operator: Vec<u8>,
        operands: Vec<Token>,
        complete: bool,
    }

    impl Read {
        fn of(operation: &Operation<'_>) -> Read {
            Read {
                span: operation.span.clone(),
                written: operation.written.to_vec(),
                operator: operation.operator.to_vec(),
                operands: operation.operands.to_vec(),
                complete: operation.complete,
            }
        }
    }

    fn lexically(mut operations: Operations<'_>) -> Vec<Read> {
        let mut read = Vec::new();
        while let Some(operation) = operations.next_operation() {
            read.push(Read::of(&operation));
        }
        read
    }

    struct NoFonts;

    impl FontSource for NoFonts {
        fn decode(&self, _: &[u8], bytes: &[u8]) -> Vec<(u32, String, f64)> {
            let code = |byte: &u8| (u32::from(*byte), String::new(), 500.0);
            bytes.iter().map(code).collect()
        }
        fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
            (0.0, 880.0, -1000.0)
        }
    }

    /// What `run` hands over, with whether each came with a state.
    struct Heard(Vec<Read>);

    impl Filter for Heard {
        fn operation(
            &mut self,
            operation: &Operation<'_>,
            state: Option<&GraphicsState>,
            _: &mut Edits,
        ) {
            assert!(state.is_some());
            self.0.push(Read::of(operation));
        }
    }

    fn running(content: &[u8]) -> Vec<Read> {
        let mut heard = Heard(Vec::new());
        let mut edits = Edits::new();
        let page = Matrix::IDENTITY;
        run(content, page, &NoFonts, None, &mut edits, &mut heard);
        assert_eq!(edits.finish(), Ok(Vec::new()), "nothing was said");
        heard.0
    }

    /// **A stream read as it is written is read as the interpreter reads it**:
    /// the same operations over the same spans, however damaged the stream and
    /// however many operands an operator has.
    #[test]
    fn the_reading_is_the_interpreters() {
        for (name, seed) in seeds() {
            assert_eq!(lexically(Operations::new(&seed)), running(&seed), "{name}");
        }
        let run_on = |count: usize| [b"1 ".repeat(count), b"0.5 w q".to_vec()].concat();
        for (content, complete) in [
            (run_on(MAX_OPERANDS), true),
            (run_on(2 * MAX_OPERANDS - 2), true),
            (run_on(2 * MAX_OPERANDS - 1), false),
            (run_on(5 * MAX_OPERANDS + 7), false),
        ] {
            let read = lexically(Operations::new(&content));
            assert_eq!(read, running(&content));
            assert_eq!(read[0].complete, complete);
            assert_eq!(read[0].operands.last(), Some(&Token::Number(0.5)));
            assert!(read[0].operands.len() < 2 * MAX_OPERANDS);
        }
        for content in [
            &b""[..],
            b"  \n % nothing\n",
            b"BI /W 1 /H 1 ID never ended",
            b"1 2 BI /W 1 /H 1 /BPC 8 /CS /G ID x EI 3 4",
            b"q 1 0 0 rg)}{ f% end",
        ] {
            assert_eq!(lexically(Operations::new(content)), running(content));
        }
    }

    /// **What an inline image is made of is what a device draws it from**, where the stream
    /// ends inside it too; no other operator is made of that.
    #[test]
    fn the_parts_of_an_inline_image_are_what_is_drawn() {
        type Parts = (Vec<u8>, Vec<u8>);
        struct Images(Vec<Parts>, Vec<Parts>);
        impl Device for Images {
            fn reads_operations(&self) -> bool {
                true
            }
            fn operation(&mut self, operation: &Operation<'_>, _: &GraphicsState) {
                let parts = operation.inline_image_parts();
                assert_eq!(parts.is_some(), operation.operator == b"BI");
                let parts = parts.map(|(entries, data)| (entries.to_vec(), data.to_vec()));
                self.0.extend(parts);
            }
            fn draw_image(&mut self, image: &ImageRef, _: &GraphicsState) {
                let parts = (image.inline_dict.clone(), image.inline_data.clone());
                self.1.push(parts);
            }
        }
        let content = b"q BI /W 2 /H 1 /CS /G /BPC 8 ID \x00\x7F\nEI Q /Im Do 1 2 BI /W 3 /ID x";
        let mut images = Images(Vec::new(), Vec::new());
        interpret(content, Matrix::IDENTITY, &mut images, &NoFonts);
        let Images(read, drawn) = images;
        assert_eq!(
            read[0],
            (b" /W 2 /H 1 /CS /G /BPC 8 ".to_vec(), b"\x00\x7F".to_vec())
        );
        let inline = drawn.into_iter().filter(|(entries, _)| !entries.is_empty());
        assert_eq!(read, inline.collect::<Vec<_>>());
    }

    /// Read whole, an operation has every operand it is written with.
    #[test]
    fn a_whole_reading_holds_every_operand() {
        let content = [b"1 ".repeat(3 * MAX_OPERANDS), b"m 2 3 l".to_vec()].concat();
        let read = lexically(Operations::whole(&content));
        assert_eq!(read[0].operands.len(), 3 * MAX_OPERANDS);
        assert_eq!(read[1].operands, [Token::Number(2.0), Token::Number(3.0)]);
        assert!(read.iter().all(|operation| operation.complete));
    }

    /// What is said of each operation, by its place in the stream.
    type Orders<'o> = &'o dyn Fn(usize, &Operation<'_>, &mut Edits);

    struct Ordered<'o>(usize, Orders<'o>);

    impl Filter for Ordered<'_> {
        fn operation(
            &mut self,
            operation: &Operation<'_>,
            _: Option<&GraphicsState>,
            edits: &mut Edits,
        ) {
            (self.1)(self.0, operation, edits);
            self.0 += 1;
        }
    }

    fn filtered(content: &[u8], orders: Orders<'_>) -> Vec<u8> {
        let mut edits = Edits::new();
        read(
            Operations::new(content),
            &mut edits,
            &mut Ordered(0, orders),
        );
        edits.stream(content).expect("it fits").into_owned()
    }

    fn number(value: f64) -> [Token; 1] {
        [Token::Number(value)]
    }

    /// An operation stands, goes or gives way to what is written, and what is
    /// written stands apart from the tokens around it.
    #[test]
    fn what_is_said_of_an_operation_stands_in_its_place() {
        let content = b"q/A gs 1 w(a)Tj Q";
        assert_eq!(filtered(content, &|_, _, _| {}), content);
        let edited = |at: usize, order: &dyn Fn(&mut Edits)| {
            let made = filtered(content, &|index, _, edits| {
                if index == at {
                    order(edits);
                }
            });
            String::from_utf8(made).expect("ASCII")
        };
        assert_eq!(edited(1, &|e| e.keep()), "q/A gs 1 w(a)Tj Q");
        assert_eq!(edited(1, &|e| e.remove()), "q 1 w(a)Tj Q");
        assert_eq!(
            edited(2, &|e| e.write(&number(2.0), b"w")),
            "q/A gs\n2 w\n(a)Tj Q"
        );
        assert_eq!(
            edited(0, &|e| e.write(&number(2.0), b"w")),
            "2 w\n/A gs 1 w(a)Tj Q"
        );
        assert_eq!(
            edited(3, &|e| {
                e.write(&[], b"BT");
                e.keep();
                e.write(&[], b"ET");
                e.write_bytes(b"n");
            }),
            "q/A gs 1 w\nBT\n(a)Tj\nET\nn Q"
        );
        assert_eq!(edited(2, &|e| e.keep_from(1)), "q/A gs\n1 w(a)Tj Q");
        assert_eq!(edited(0, &|e| e.keep_from(0)), "q/A gs 1 w(a)Tj Q");
        assert_eq!(
            edited(2, &|e| {
                e.write(&[], b"n");
                e.keep_from(1);
                e.write(&[], b"n");
            }),
            "q/A gs\nn\n1 w\nn\n(a)Tj Q"
        );
        assert_eq!(
            edited(2, &|e| {
                e.keep_from(1);
                e.take_back(e.place());
            }),
            "q/A gs(a)Tj Q"
        );
        // The stream's end, after everything.
        assert_eq!(edited(5, &|e| e.write(&[], b"Q")), "q/A gs 1 w(a)Tj Q\nQ\n");
        assert_eq!(
            edited(5, &|e| e.write_first(&[], b"q")),
            "q\nq/A gs 1 w(a)Tj Q"
        );
        // What was written stands though the operation is to go, and one kept
        // does not go.
        assert_eq!(
            edited(1, &|e| {
                e.write(&number(3.0), b"w");
                e.remove();
            }),
            "q\n3 w\n 1 w(a)Tj Q"
        );
        assert_eq!(
            edited(1, &|e| {
                e.keep();
                e.remove();
            }),
            "q/A gs 1 w(a)Tj Q"
        );
    }

    /// Tightened, what is written stands apart from what is around it only where the
    /// two would run on into one another, and what goes leaves no white space behind.
    #[test]
    fn what_is_tightened_stands_apart_only_where_two_would_run_on() {
        let content = b"q  1 w  /A gs  2 w  (a) Tj  Q";
        let tight = |orders: Orders<'_>| {
            let made = filtered(content, &|index, operation, edits| {
                edits.tighten();
                orders(index, operation, edits);
            });
            String::from_utf8(made).expect("ASCII")
        };
        let anew = |operation: &Operation<'_>, edits: &mut Edits| {
            edits.write_with(|out| {
                write_compact_operation(out, operation.operands, operation.operator);
            });
        };
        assert_eq!(tight(&|_, _, _| {}).as_bytes(), content);
        assert_eq!(
            tight(&|_, operation, edits| anew(operation, edits)),
            "q\n1 w/A gs\n2 w(a)Tj\nQ"
        );
        // Beside what stands as it is written.
        let some = |of: [usize; 2]| {
            tight(&|index, operation, edits| {
                if of.contains(&index) {
                    anew(operation, edits);
                }
            })
        };
        assert_eq!(some([1, 2]), "q\n1 w/A gs  2 w  (a) Tj  Q");
        assert_eq!(some([0, 4]), "q  1 w  /A gs  2 w(a)Tj  Q");
        let some = |of: usize| {
            tight(&|index, operation, edits| match index {
                index if index == of => edits.keep_from(2),
                _ => anew(operation, edits),
            })
        };
        assert_eq!(some(1), "q\n1 w/A gs\n2 w(a)Tj\nQ");
        // What it begins with then is not known.
        assert_eq!(some(2), "q\n1 w\n/A gs\n2 w(a)Tj\nQ");
        // Without some of it, which goes once what follows is written.
        let without = |from: usize, to: usize| {
            let places = std::cell::RefCell::new(Vec::new());
            tight(&|index, operation, edits| {
                anew(operation, edits);
                places.borrow_mut().push(edits.place());
                if index == to {
                    let places = places.borrow();
                    edits.take_back(places[from].clone().to(&places[to]));
                }
            })
        };
        assert_eq!(without(0, 0), "1 w/A gs\n2 w(a)Tj\nQ");
        assert_eq!(without(0, 1), "/A gs\n2 w(a)Tj\nQ");
        assert_eq!(without(0, 2), "2 w(a)Tj\nQ");
        assert_eq!(without(1, 3), "q(a)Tj\nQ");
        assert_eq!(without(1, 4), "q\nQ");
        // And what goes on where something written before it ends.
        let end = std::cell::RefCell::new(None);
        let gone_on = tight(&|index, operation, edits| match index {
            4 => {
                edits.write_bytes(b"(a");
                let begun = edits.place();
                edits.write_on(|out| out.extend_from_slice(b")Tj"));
                *end.borrow_mut() = Some(edits.place().since(&begun));
            }
            5 => {
                edits.take_back(end.borrow_mut().take().expect("what ends it"));
                edits.write_on(|out| out.extend_from_slice(b"\nb)Tj"));
            }
            _ => anew(operation, edits),
        });
        assert_eq!(gone_on, "q\n1 w/A gs\n2 w(a\nb)Tj");
    }

    /// An operation is known to be the first of a part, and to go on into the next.
    #[test]
    fn an_operation_knows_where_the_parts_of_a_stream_meet() {
        let content = b"1 w\n % one\n2 w 3\nw 4 w";
        let mut edits = Edits::in_parts(vec![4, 11, 17]);
        let mut found = Vec::new();
        let mut operations = Operations::new(content);
        while let Some(operation) = operations.next_operation() {
            edits.at(&operation);
            found.push((edits.begins_a_part(), edits.crosses_a_joint()));
        }
        let (first, across) = ((true, false), (false, true));
        assert_eq!(
            found,
            [
                (false, false),
                first,
                across,
                (false, false),
                (false, false)
            ]
        );
    }

    /// Everything written anew is one replacement of the whole stream, and what
    /// is handed to write to is that.
    #[test]
    fn a_stream_written_whole_anew_is_one_replacement() {
        let content = b"q/A gs 1 w (a)Tj Q % done\n";
        let mut edits = Edits::new();
        let places = std::cell::RefCell::new(Vec::new());
        let orders = |_: usize, operation: &Operation<'_>, edits: &mut Edits| {
            if operation.operator.is_empty() {
                return edits.remove();
            }
            edits.write_with(|out| {
                let from = out.len();
                write_operation(out, operation.operands, operation.operator);
                places.borrow_mut().push(from..out.len());
            });
        };
        read(
            Operations::new(content),
            &mut edits,
            &mut Ordered(0, &orders),
        );
        let made = edits.finish().expect("it fits");
        let [Replacement { span, with }] = made.as_slice() else {
            panic!("one replacement, and not {made:?}");
        };
        assert_eq!(*span, 0..content.len());
        assert_eq!(with, b"q\n/A gs\n1 w\n(a) Tj\nQ\n");
        let places = places.into_inner();
        assert_eq!(&with[places[1].clone()], b"/A gs\n");
        assert_eq!(&with[places[4].clone()], b"Q\n");
    }

    /// An operation is taken back once what follows it is known: one that stood,
    /// one that was written and one with something written round it, with what
    /// follows still apart from what stood before.
    #[test]
    fn an_operation_is_taken_back() {
        let content = b"f/A gs/B gs f";
        let taken = |order: &dyn Fn(&mut Edits)| {
            let place = std::cell::RefCell::new(None);
            let made = filtered(content, &|index, _, edits| match index {
                1 => {
                    order(edits);
                    *place.borrow_mut() = Some(edits.place());
                }
                2 => {
                    edits.write(&number(4.0), b"w");
                    let place: Place = place.borrow_mut().take().expect("the one before");
                    edits.take_back(place.clone());
                    // Twice is once.
                    edits.take_back(place);
                }
                _ => {}
            });
            String::from_utf8(made).expect("ASCII")
        };
        for order in [
            &(|_: &mut Edits| {}) as &dyn Fn(&mut Edits),
            &|e| e.keep(),
            &|e| e.remove(),
            &|e| e.write(&number(1.0), b"w"),
            &|e| {
                e.write(&number(1.0), b"w");
                e.keep();
                e.write(&number(2.0), b"w");
            },
        ] {
            assert_eq!(taken(order), "f\n4 w\n f");
        }
        // Of what is said of one after it was asked, what goes is gone once.
        let made = filtered(content, &|index, _, edits| {
            if index == 1 {
                let place = edits.place();
                edits.remove();
                edits.take_back(place);
            }
        });
        assert_eq!(made, b"f/B gs f");
        // What was written for it goes alone, and it stands.
        for around in [false, true] {
            let made = filtered(content, &|index, _, edits| {
                if index == 1 {
                    if around {
                        edits.write(&number(1.0), b"w");
                    }
                    edits.keep();
                    edits.write(&number(2.0), b"w");
                    edits.take_back(edits.place().written());
                }
            });
            assert_eq!(tokens(&made), tokens(content));
        }
    }

    /// Operations that adjoin go with the one they lead up to as one piece, however many
    /// they are; and each where it stands where something was written for one, where
    /// something stands between two, and where another part of the stream begins there.
    #[test]
    fn operations_go_with_the_one_they_lead_up_to() {
        let content = b"q 1 2 m\n3 4 l 5 6 l f Q";
        let gone = |joints: &[usize], says: &dyn Fn(usize, &mut Edits)| {
            let mut edits = Edits::in_parts(joints.to_vec());
            let mut operations = Operations::new(content);
            let mut held: Vec<Place> = Vec::new();
            let mut index = 0;
            while let Some(operation) = operations.next_operation() {
                edits.at(&operation);
                says(index, &mut edits);
                match operation.operator {
                    b"m" | b"l" => {
                        let place = edits.place();
                        if !held.last_mut().is_some_and(|last| last.goes_on(&place)) {
                            held.push(place);
                        }
                    }
                    b"f" => {
                        let last = held.pop().expect("a path");
                        edits.remove_with(last);
                        held.drain(..).for_each(|place| edits.take_back(place));
                    }
                    _ => {}
                }
                index += 1;
            }
            let made = edits.finish().expect("it fits");
            let whole = splice(content, &made).expect("it fits").into_owned();
            (made.len(), String::from_utf8(whole).expect("ASCII"))
        };
        assert_eq!(gone(&[], &|_, _| {}), (1, "q Q".to_owned()));
        // What was written for the save before them, or after it, stands.
        let written = |index: usize, edits: &mut Edits| {
            if index == 0 {
                edits.keep();
                edits.write(&number(1.0), b"w");
            }
        };
        assert_eq!(gone(&[], &written).1, "q\n1 w\n Q");
        // One that something is written for is not gone on with.
        let written = |index: usize, edits: &mut Edits| {
            if index == 2 {
                edits.write(&number(2.0), b"w");
                edits.keep();
            }
        };
        let (pieces, whole) = gone(&[], &written);
        assert!(pieces > 1);
        assert_eq!(tokens(whole.as_bytes()), tokens(b"q Q"));
        // A part ends in the line feed that joins it to the next, which stands.
        assert_eq!(gone(&[8], &|_, _| {}), (2, "q\n Q".to_owned()));
    }

    /// An operation that was to stand is written as another where it stood: after
    /// what was written before it, and with what was written around it taken out
    /// alone.
    #[test]
    fn an_operation_is_withdrawn_from_where_it_was_to_stand() {
        let content = b"f/A gs/B gs f";
        for (before, is_named, wanted) in [
            (0, true, "f\n/C gs\n/B gs f"),
            (1, true, "f\n1 w\n/C gs\n/B gs f"),
            (2, true, "f\n/C gs\n/B gs f"),
            (3, true, "f\n/C gs\n/B gs f"),
            (4, true, "f\n/C gs\n2 w\n/B gs f"),
            (0, false, "f/B gs f"),
            (1, false, "f\n1 w\n/B gs f"),
        ] {
            let made = filtered(content, &|index, _, edits| {
                if index == 1 {
                    if before > 0 {
                        edits.write(&number(1.0), b"w");
                    }
                    let place = edits.place().written();
                    edits.keep();
                    edits.withdraw();
                    if is_named {
                        edits.write(&[Token::Name(b"C".to_vec())], b"gs");
                    }
                    let named = edits.place();
                    if before > 2 {
                        edits.write(&number(2.0), b"w");
                    }
                    if before == 3 {
                        edits.take_back(edits.place().since(&named));
                    }
                    if before > 1 {
                        edits.take_back(place);
                    }
                }
            });
            assert_eq!(String::from_utf8(made).expect("ASCII"), wanted);
        }
    }

    /// Where a stream is made of parts, an operation is written in the one its
    /// first token stands in and nothing goes from the others but what led it.
    #[test]
    fn an_operation_is_written_in_the_part_it_begins_in() {
        // Three parts: the second is a comment, and the last operation of the
        // first ends in the third.
        let parts: [&[u8]; 4] = [b"1 w  % one\n", b"% two", b"2 w 3", b"w 4 w"];
        let mut content = Vec::new();
        let mut joints = Vec::new();
        for part in parts {
            if !content.is_empty() {
                joints.push(content.len());
            }
            content.extend_from_slice(part);
            content.push(b'\n');
        }
        let made = |orders: Orders<'_>| {
            let mut edits = Edits::in_parts(joints.clone());
            let operations = Operations::new(&content);
            read(operations, &mut edits, &mut Ordered(0, orders));
            let made = edits.finish().expect("it fits");
            made.into_iter()
                .map(|r| (r.span, String::from_utf8(r.with).expect("ASCII")))
                .collect::<Vec<_>>()
        };
        let text = |text: &str| text.to_string();
        let anew = made(&|_, operation, edits| {
            if !operation.operator.is_empty() {
                edits.write(operation.operands, operation.operator);
            }
        });
        let (third, fourth) = (joints[1], joints[2]);
        assert_eq!(
            anew,
            [
                // What led `2 w` ends the parts before the one it stands in.
                (0..third - 1, text("1 w\n")),
                // `3 w` begins in the third part and ends in the fourth.
                (third..fourth + 1, text("2 w\n3 w\n")),
                (fourth + 1..fourth + 5, text("4 w\n")),
            ]
        );
        // Removed, or with something beside it, it leaves the parts before it as
        // they are.
        assert_eq!(
            made(&|index, _, edits| {
                if index == 1 {
                    edits.remove();
                }
            }),
            [(third..third + 3, text(""))]
        );
        assert_eq!(
            made(&|index, _, edits| {
                if index == 1 {
                    edits.write(&[], b"q");
                    edits.keep();
                }
            }),
            [(third..third, text("q\n"))]
        );
        // Kept without what leads it, it takes from them what does.
        assert_eq!(
            made(&|index, _, edits| {
                if index == 1 {
                    edits.keep_from("  % one\n\n% two\n2 ".len());
                }
            }),
            [(3..third - 1, text("")), (third..third + 2, text(""))]
        );
    }

    /// A filter may write a stream of any length anew, and no more than a splice
    /// may add beside; past that it is refused, and what it goes on to write is
    /// not held.
    #[test]
    fn a_filter_that_adds_too_much_is_refused() {
        let content = b"f f f f";
        let much = vec![b' '; MAX_REPLACED_BYTES / 2];
        let writing = |edits: Edits, times: usize| {
            let mut edits = edits;
            let orders = |index: usize, _: &Operation<'_>, edits: &mut Edits| {
                if index < times {
                    edits.write_bytes(&much);
                }
            };
            read(
                Operations::new(content),
                &mut edits,
                &mut Ordered(0, &orders),
            );
            edits
        };
        assert!(writing(Edits::new(), 2).finish().is_ok());
        let over = writing(Edits::new(), 4);
        assert!(over.written.len() <= 3 * much.len(), "no more is held");
        assert!(matches!(over.finish(), Err(SpliceError::TooLarge { .. })));
        let unbounded = writing(Edits::new().unbounded(), 4);
        let made = unbounded.stream(content).expect("as much as is asked");
        assert!(made.len() >= 4 * much.len());
    }

    /// No more places of a stream are told apart than are bounded, whether something is
    /// written there, what stood there is taken back or the filter holds them itself; a
    /// stream that is changed in more is refused, unless as much is written as is asked.
    #[test]
    fn a_filter_that_tells_too_many_places_apart_is_refused() {
        let piece = Piece {
            span: 0..0,
            written: 0..0,
            is_apart: true,
            crosses: false,
        };
        // An edit with room for `room` more, of a stream whose every second operator goes,
        // `goes` of them.
        let edited = |edits: Edits, room: usize, goes: usize| {
            let mut edits = edits;
            edits.pieces = vec![piece.clone(); MAX_PLACES / 2];
            assert!(edits.hold(MAX_PLACES / 2 - room));
            let content = b"f f ".repeat(goes);
            let removes = |index: usize, _: &Operation<'_>, edits: &mut Edits| {
                if index % 2 == 1 {
                    edits.remove();
                }
            };
            read(
                Operations::new(&content),
                &mut edits,
                &mut Ordered(0, &removes),
            );
            edits.close();
            edits
        };
        let within = edited(Edits::new(), 3, 3);
        assert_eq!(within.refused, None);
        assert_eq!(within.pieces.len(), MAX_PLACES / 2 + 3);
        let over = edited(Edits::new(), 3, 5);
        assert_eq!(over.pieces.len(), MAX_PLACES / 2 + 3, "no more is held");
        assert_eq!(over.finish(), Err(SpliceError::TooMany));
        let unbounded = edited(Edits::new().unbounded(), 3, 5);
        assert_eq!(unbounded.pieces.len(), MAX_PLACES / 2 + 5);

        let place = |at: usize| Place {
            span: at..at + 1,
            written: 0..0,
            stands: true,
        };
        let mut edits = Edits::new();
        assert!(edits.hold(MAX_PLACES - 2));
        (0..4).for_each(|at| edits.take_back(place(at)));
        assert_eq!(edits.taken_back.len(), 2);
        assert!(!edits.hold(0));
        assert_eq!(edits.stream(b"f f f f"), Err(SpliceError::TooMany));
    }

    /// What a form or a glyph procedure runs is of another stream, and the state
    /// is the one before each operation.
    #[test]
    fn a_run_hands_over_the_streams_own_operations_and_their_state() {
        struct Widths(Vec<(Vec<u8>, f64)>);
        impl Filter for Widths {
            fn operation(
                &mut self,
                operation: &Operation<'_>,
                state: Option<&GraphicsState>,
                edits: &mut Edits,
            ) {
                let width = state.expect("it is run").line_width;
                self.0.push((operation.operator.to_vec(), width));
                if operation.operator == b"w" {
                    edits.write(&number(width + 1.0), b"w");
                }
            }
        }
        let content = b"2 w q 5 w Q S";
        let mut widths = Widths(Vec::new());
        let mut edits = Edits::new();
        run(
            content,
            Matrix::IDENTITY,
            &NoFonts,
            None,
            &mut edits,
            &mut widths,
        );
        let expected: [(&[u8], f64); 6] = [
            (b"w", 1.0),
            (b"q", 2.0),
            (b"w", 2.0),
            (b"Q", 5.0),
            (b"S", 2.0),
            (b"", 2.0),
        ];
        let expected = expected.map(|(operator, width)| (operator.to_vec(), width));
        assert_eq!(widths.0, expected);
        let made = edits.stream(content).expect("it fits");
        assert_eq!(&*made, b"2 w\n q\n3 w\n Q S");
    }

    /// A lexeme of a stream and what may be said of an operation.
    #[derive(Clone, Copy, Debug)]
    enum Order {
        Nothing,
        Remove,
        Write,
        Keep,
        Around,
        /// As it is, or written, and then taken back at the operation after.
        TakeBack,
        WriteAndTakeBack,
        /// Written round, and only that taken back.
        TakeBackWritten,
    }

    fn order() -> impl Strategy<Value = Order> {
        prop_oneof![
            Just(Order::Nothing),
            Just(Order::Remove),
            Just(Order::Write),
            Just(Order::Keep),
            Just(Order::Around),
            Just(Order::TakeBack),
            Just(Order::WriteAndTakeBack),
            Just(Order::TakeBackWritten),
        ]
    }

    /// A stream's tokens, an inline image's bytes after its `BI`.
    fn tokens(content: &[u8]) -> Vec<Token> {
        let mut out = Vec::new();
        for operation in lexically(Operations::whole(content)) {
            out.extend(operation.operands.iter().cloned());
            if operation.operator == b"BI" {
                let from = Tokenizer::start_of_first(&operation.written);
                out.push(Token::String(operation.written[from..].to_vec()));
            } else if !operation.operator.is_empty() {
                out.push(Token::Operator(operation.operator.clone()));
            }
        }
        out
    }

    proptest! {
        /// **What is made is what was said, token for token**, whatever is said
        /// of each operation, and wherever the parts of the stream meet.
        #[test]
        fn a_filtered_stream_reads_as_what_was_said(
            lexemes in proptest::collection::vec(
                (
                    prop::sample::select(vec![
                        "q", "Q", "f", "1 ", ".5 ", "-3", "/A", "(a b)", "[", "]", "<<", ">>",
                        "<41>", "% note\n", ") ", "{", "\n", "Tj",
                        "BI /W 1 /H 1 /BPC 8 /CS /G ID x EI", "true",
                    ]),
                    any::<bool>(),
                    prop::sample::select(vec![0u8, 0, 0, 0, 1]),
                ),
                0..40,
            ),
            orders in proptest::collection::vec(order(), 41),
        ) {
            let mut content: Vec<u8> = Vec::new();
            let mut joints = Vec::new();
            for (lexeme, spaced, joint) in &lexemes {
                let glued = content.last().is_some_and(|b| !is_space(*b))
                    && lexeme.starts_with(|c: char| c.is_ascii_alphanumeric() || "-.".contains(c));
                if glued || *spaced {
                    content.push(b' ');
                }
                content.extend_from_slice(lexeme.as_bytes());
                if *joint == 1 {
                    content.push(b'\n');
                    joints.push(content.len());
                }
            }
            let mut expected = Vec::new();
            for (operation, order) in lexically(Operations::whole(&content)).iter().zip(&orders) {
                let own = tokens(&operation.written);
                let written = [Token::Number(7.0), Token::Operator(b"w".to_vec())];
                match order {
                    Order::Nothing | Order::Keep | Order::TakeBackWritten => {
                        expected.extend(own);
                    }
                    Order::Remove | Order::TakeBack | Order::WriteAndTakeBack => {}
                    Order::Write => expected.extend(written),
                    Order::Around => {
                        expected.extend(written.clone());
                        expected.extend(own);
                        expected.extend(written);
                    }
                }
            }
            let waiting = std::cell::RefCell::new(None);
            let say = |index: usize, _: &Operation<'_>, edits: &mut Edits| {
                match orders[index] {
                    Order::Nothing | Order::TakeBack => {}
                    Order::Remove => edits.remove(),
                    Order::Write | Order::WriteAndTakeBack => edits.write(&number(7.0), b"w"),
                    Order::Keep => edits.keep(),
                    Order::Around | Order::TakeBackWritten => {
                        edits.write(&number(7.0), b"w");
                        edits.keep();
                        edits.write(&number(7.0), b"w");
                    }
                }
                if let Some(place) = waiting.borrow_mut().take() {
                    edits.take_back(place);
                }
                *waiting.borrow_mut() = match orders[index] {
                    Order::TakeBack | Order::WriteAndTakeBack => Some(edits.place()),
                    Order::TakeBackWritten => Some(edits.place().written()),
                    _ => None,
                };
            };
            let either = |edits: &Edits| [false, true].map(|is_tight| (edits.clone(), is_tight));
            let each = [Edits::new(), Edits::in_parts(joints.clone())];
            for (mut edits, is_tight) in each.iter().flat_map(either) {
                if is_tight {
                    edits.tighten();
                }
                read(Operations::whole(&content), &mut edits, &mut Ordered(0, &say));
                if let Some(place) = waiting.borrow_mut().take() {
                    edits.take_back(place);
                }
                let made = edits.stream(&content).expect("it fits");
                prop_assert_eq!(
                    tokens(&made),
                    expected.clone(),
                    "{:?} from {:?}",
                    String::from_utf8_lossy(&made),
                    String::from_utf8_lossy(&content)
                );
            }
        }
    }
}
