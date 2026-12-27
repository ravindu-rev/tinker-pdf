//! Page objects: a stream's operators grouped into the things it draws
//! (`docs/design/page-objects.md`, "Objects").
//!
//! [`ObjectDevice`] is a [`Device`] that reads operations
//! ([`Device::operation`]) beside the drawing calls. Between two reports of
//! one depth it is told what the first operator did, so nothing here decides
//! what an operator means: a path is what the interpreter filled, stroked or
//! clipped by, a run is what it showed, a form is what it entered, and the
//! state is the one it handed over. What this module adds is only which
//! operators of the stream made each of them.
//!
//! # What is kept
//!
//! One [`StreamObjects`] for the page's content and one for each placement of
//! a form, inside the form's object, since a form drawn twice draws under two
//! states. Each holds its objects in the order drawn; a [`Gap`] before each
//! and one after the last, where another could be drawn; and four tables its
//! objects point into by index — the operators that set the state
//! ([`SetOperator`]), the clips, the marked-content scopes and the text
//! objects.
//!
//! What a Type 3 glyph's procedure draws belongs to the run that shows it, so
//! the operators of a procedure, and of a form a procedure draws, are passed
//! over; their text is the run's, as extraction reads it.
//!
//! # The cap
//!
//! What one interpretation's objects may hold is [`MAX_OBJECT_BYTES`], counted
//! by the constants beside it so that a page is cut at the same object on
//! every target. A form may run its stream thousands of times
//! ([`crate::NESTED_WORK_RATE`]), so a few kilobytes of file could ask for
//! gigabytes. Past the cap an object is counted ([`Objects::drawn`]) and not
//! kept, and neither is any after it; the page's last gap is still its end.

use core::ops::Range;
use std::sync::Arc;

use crate::device::{Device, Glyph, ImageRef, MarkedProps, Operation, PathSegment};
use crate::interpret::{matrix_operand, Group, MaskGroup};
use crate::state::{GraphicsState, Matrix};
use crate::text::{self, Quad};
use crate::tokenizer::Token;

/// The most one interpretation's objects may hold, in bytes as this module
/// counts them.
///
/// An object holds its operators, its state and the gap before it, and work
/// multiplies: a form that invokes a form four times, a few deep, draws its
/// stream thousands of times from a few kilobytes of file. Past the cap an
/// object is counted and not kept, so it cuts and never refuses.
///
/// | | Bytes of objects |
/// | --- | --- |
/// | The most any fixture in this repository holds | 67 108 864 |
/// | A 200-page comic, whose pages draw one image | 2 752 |
/// | A dense 200-page fixed document, 2 000 elements and 40 000 path segments a page | 11 584 000 |
/// | A 300-page reflowable book, a page of 2 500 glyphs | 8 080 000 |
/// | **This cap** | **64 MiB** |
///
/// The display list's own budget (`tinker_pdf_render::MAX_DISPLAY_LIST_BYTES`),
/// which the same page's drawing is recorded under. The fixtures' figure is the
/// cap itself: the test that fires it places a form past it.
///
/// Reachable: `0 0 1 1 re f` is thirteen bytes of content and one object of
/// five segments, so a content stream as long as a decoded stream may be asks
/// for 30 GiB before any form multiplies it.
pub const MAX_OBJECT_BYTES: usize = 64 << 20;

/// What an object costs beside its segments and glyphs, its gap with it.
pub const OBJECT_BYTES: usize = 704;
/// What a state costs beside its names and its dash, once for the objects
/// drawn one after another under it.
pub const STATE_BYTES: usize = 1024;
/// What a segment of a path or a clip costs.
pub const SEGMENT_BYTES: usize = 56;
/// What a glyph costs beside its text.
pub const GLYPH_BYTES: usize = 96;
/// What a state operator, a clip, a scope or a text object costs beside its
/// operands, its segments and its names.
pub const ENTRY_BYTES: usize = 288;
/// What an operand, an operator of a path, or one that moves the pen of a text
/// object costs.
pub const ITEM_BYTES: usize = 32;

/// What one interpretation drew.
#[derive(Clone, Debug, PartialEq)]
pub struct Objects {
    /// The stream the interpretation was started on.
    pub page: StreamObjects,
    /// How many objects were drawn, the children of forms among them.
    pub drawn: usize,
    /// How many of them were kept: fewer only past the cap.
    pub kept: usize,
}

/// What one run of one stream draws: the page's content, or a form's where a
/// `Do` ran it.
#[derive(Clone, Debug, PartialEq)]
pub struct StreamObjects {
    /// The stream, as [`Operation::stream`] names it.
    pub stream: u64,
    /// How many bytes it holds.
    pub length: usize,
    /// The transform its content began under: from its own frame — a form's,
    /// `/Matrix` applied — to the interpretation's space.
    pub frame: Matrix,
    /// A form's `/BBox`, as the clip it makes, in the interpretation's space.
    pub bbox: Option<Vec<PathSegment>>,
    /// The transparency group a form is (11.6.6), whose contents are drawn at
    /// full alpha under `Normal` whatever its `Do` was drawn under.
    pub group: Option<Group>,
    /// What it draws, in order.
    pub objects: Vec<Object>,
    /// Where another object could be drawn: `gaps[i]` before `objects[i]`, and
    /// one more after the last. Always one longer than `objects`.
    pub gaps: Vec<Gap>,
    /// The operators that set what the states hold, in stream order.
    pub operators: Vec<SetOperator>,
    /// The clips, in the order made.
    pub clips: Vec<Clip>,
    /// The marked-content scopes, in the order opened.
    pub scopes: Vec<Scope>,
    /// The text objects, in order.
    pub texts: Vec<TextObject>,
    /// Whether something of this stream did not fit in [`MAX_OBJECT_BYTES`],
    /// which is then the last thing any of these lists could have held: what
    /// comes before it is whole, and the last gap's
    /// [`DrawnState::set_by`] is what was known there.
    pub cut: bool,
}

/// One thing a stream draws.
#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    /// What it is, and the operators that draw it.
    pub kind: ObjectKind,
    /// The state it is drawn with.
    pub state: Arc<DrawnState>,
    /// The innermost marked-content scope it stands in, by its index in
    /// [`StreamObjects::scopes`].
    pub scope: Option<usize>,
    /// How many `q`s are open where it is drawn, of at most
    /// [`MAX_SAVED_STATES`](crate::MAX_SAVED_STATES).
    pub saves: usize,
    /// Whether something drawn later begins at the current point this leaves.
    /// 8.5.2.1 has every path begin with `m` or `re`, so only a stream that
    /// breaks it does.
    pub read_later: bool,
}

/// What an object is.
#[derive(Clone, Debug, PartialEq)]
pub enum ObjectKind {
    /// A path filled, stroked or both (8.5.3), which may clip as well.
    Path(PathObject),
    /// The string or strings one text-showing operator shows (9.4.3).
    Text(Box<TextRun>),
    /// An image XObject (8.9.5), or a `Do` naming nothing the resources hold.
    Image(Invoked),
    /// An inline image (8.9.7).
    InlineImage {
        /// `BI` through `EI`.
        span: Range<usize>,
        /// Whether it has an `EI`: one without runs to the stream's end, and
        /// nothing written after it there is read as anything but its samples.
        ended: bool,
    },
    /// A shading painted over the clip (8.7.4.2).
    Shading {
        /// `sh`, with its operand.
        span: Range<usize>,
        /// The shading's resource name.
        name: Vec<u8>,
    },
    /// A form XObject (8.10).
    Form(FormObject),
}

/// An XObject a `Do` drew.
#[derive(Clone, Debug, PartialEq)]
pub struct Invoked {
    /// The `Do`, with its operand.
    pub span: Range<usize>,
    /// The XObject's resource name.
    pub name: Vec<u8>,
    /// The layer its own `/OC` hides it by (8.11.4.4), where one does.
    pub hidden_by: Option<String>,
}

/// A form, and what it draws.
#[derive(Clone, Debug, PartialEq)]
pub struct FormObject {
    /// The `Do`.
    pub invoked: Invoked,
    /// What the form draws here; `None` where the interpreter passed it over,
    /// for depth, a cycle or a budget (8.10).
    pub content: Option<Box<StreamObjects>>,
    /// Whether it ends with a `W` no painting operator took, which the
    /// stream's next one does.
    pub leaves_clip: bool,
    /// Whether it is drawn inside a path, or where a `W` waits for the next one,
    /// as [`Gap::in_path`] says of a gap: the first path it draws then takes
    /// what was meant for another.
    pub in_path: bool,
    /// Whether a path it draws begins at a point the stream left before it
    /// ([`Object::read_later`]).
    pub leans: bool,
    /// Whether it shows or moves outside any text object of its own, from where
    /// the pen of the stream stands ([`MoveKind::Inherits`]).
    pub reads_pen: bool,
}

/// The operators of one path (8.5), in its stream.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PathOperators {
    /// Its construction operators, each with what leads it.
    pub construction: Vec<Range<usize>>,
    /// Its `W` or `W*`, more than one only in a stream that repeats it, whose
    /// last is the rule it clips by.
    pub marks: Vec<Range<usize>>,
    /// The operator that ends it.
    pub paint: Range<usize>,
    /// The operators written among them that are none of its own. 8.2 admits
    /// none; producers write colour operators there.
    pub between: Vec<Between>,
    /// Whether its first point is one an earlier path left
    /// ([`Object::read_later`]).
    pub leans: bool,
}

/// An operator written inside a path that is none of the path's.
#[derive(Clone, Debug, PartialEq)]
pub struct Between {
    /// Where it was written.
    pub span: Range<usize>,
    /// Whether it only sets a graphics-state, colour or text-state parameter
    /// (Table 51's first, third and fifth categories, less `q`, `Q` and `cm`),
    /// so that it does the same just before the path.
    pub sets_state: bool,
}

/// A path painted.
#[derive(Clone, Debug, PartialEq)]
pub struct PathObject {
    /// Its operators.
    pub operators: PathOperators,
    /// Its segments, in the interpretation's space.
    pub segments: Vec<PathSegment>,
    /// The rule it is filled by, `true` for even-odd, where it is.
    pub fill: Option<bool>,
    /// Whether it is stroked.
    pub stroke: bool,
    /// The rule it clips by, `true` for even-odd, where it does.
    pub clip: Option<bool>,
}

/// Which of 9.4.3's operators shows a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    /// `Tj`.
    Tj,
    /// `TJ`.
    TJ,
    /// `'`: `T*`, then `Tj`.
    Quote,
    /// `"`: `Tw`, `Tc`, then `'`.
    DoubleQuote,
}

/// Where the pen of a text object stands: 9.4.2's two matrices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextPlace {
    /// The text matrix.
    pub text: Matrix,
    /// The text line matrix.
    pub line: Matrix,
}

/// What one text-showing operator shows.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    /// The operator, with its operands.
    pub span: Range<usize>,
    /// Which it is.
    pub show: Show,
    /// Its operands, as tokens.
    pub operands: Vec<Token>,
    /// Whether that is all of them ([`Operation::complete`]).
    pub complete: bool,
    /// The glyphs it shows, in the order shown: none where the font is one
    /// the source does not have.
    pub glyphs: Vec<RunGlyph>,
    /// Its text, as extraction reads it: each glyph's, and what a Type 3
    /// glyph's procedure shows where that is the glyph's.
    pub text: String,
    /// Whether the font writes vertically.
    pub vertical: bool,
    /// The matrices before the operator.
    pub before: TextPlace,
    /// The text matrix its first glyph is placed by: after the line feed of a
    /// `'` or a `"`, and the numbers a `TJ` begins with.
    pub placed: Matrix,
    /// The matrices after it.
    pub after: TextPlace,
    /// The text object it stands in, by its index in [`StreamObjects::texts`];
    /// `None` for one shown outside any, which 8.2 does not admit.
    pub inside: Option<usize>,
}

impl TextRun {
    /// What it shows, parted where its first glyph stands: the numbers a `TJ`
    /// begins with, and then its strings with the numbers between them and after
    /// them.
    #[must_use]
    pub fn shown(&self) -> (&[Token], &[Token]) {
        let shown = shown(self.show, &self.operands);
        let first = shown.iter().position(shows).unwrap_or(shown.len());
        shown.split_at(first)
    }
}

/// What a text-showing operator shows of its operands: its string, or what the
/// array of a `TJ` holds.
fn shown(show: Show, operands: &[Token]) -> &[Token] {
    if show != Show::TJ {
        return &operands[operands.len().saturating_sub(1)..];
    }
    let open = operands.iter().rposition(|t| *t == Token::ArrayOpen);
    let held = open.map_or(operands, |open| &operands[open + 1..]);
    held.strip_suffix(&[Token::ArrayClose]).unwrap_or(held)
}

/// Whether an operand is a string with something to show.
fn shows(operand: &Token) -> bool {
    matches!(operand, Token::String(bytes) if !bytes.is_empty())
}

/// One glyph of a run.
#[derive(Clone, Debug, PartialEq)]
pub struct RunGlyph {
    /// Its character code.
    pub code: u32,
    /// What it stands for; empty where nothing maps it.
    pub text: String,
    /// [`Glyph::transform`]: from the glyph's space, an em to a unit, to the
    /// interpretation's.
    pub transform: Matrix,
    /// [`Glyph::advance`].
    pub advance: f64,
}

impl RunGlyph {
    /// Its em box, as extraction measures it: the advance wide, from 0.2 of an
    /// em below the baseline to 0.8 above, and for a run that writes
    /// vertically an em wide and the advance high. `size` is the run's.
    #[must_use]
    pub fn em_box(&self, size: f64, vertical: bool) -> Quad {
        text::em_box(
            &self.transform,
            text::em_extent(self.advance, size, vertical),
        )
    }
}

/// A text object: `BT` to `ET` (9.4.1).
#[derive(Clone, Debug, PartialEq)]
pub struct TextObject {
    /// Its `BT`.
    pub begin: Range<usize>,
    /// Its `ET`; `None` where the stream ends inside it.
    pub end: Option<Range<usize>>,
    /// Whether a run of it is shown in a mode that clips (9.3.6), so that its
    /// outlines join the clip at `ET`. A Type 3 font's glyphs have none, and the
    /// mode does nothing to them.
    pub clips: bool,
    /// The operators that read or set its matrices, in order: the ones in it,
    /// and the ones between its `ET` and the next `BT`, which 8.2 does not admit
    /// there and which go on from where it left them.
    pub moves: Vec<TextMove>,
    /// Whether [`MAX_OBJECT_BYTES`] cut `moves` short, so that
    /// [`TextObject::reads_after`] cannot say what the last of it reads.
    pub cut: bool,
}

impl TextObject {
    /// Where the first operator at or after `at` that reads the pen begins,
    /// and where the first that reads the line matrix does — each `None` where
    /// the matrix is set, or another text object begins, before anything reads
    /// it. One place for both is one that has to find both as they stand.
    #[must_use]
    pub fn reads_after(&self, at: usize) -> TextReads {
        let first = self.moves.partition_point(|m| m.at < at);
        let Some(first) = self.moves.get(first) else {
            return TextReads::default();
        };
        // `next` skips a run of showing operators, which read and move the
        // pen and leave the line matrix alone.
        let line = match first.kind {
            MoveKind::Shows => self.moves.get(first.next),
            _ => Some(first),
        };
        match line.map(|line| (line.kind, line.at)) {
            Some((MoveKind::Inherits, _)) => TextReads {
                pen: Some(first.at),
                line: Some(first.at),
            },
            line => TextReads {
                pen: (first.kind == MoveKind::Shows).then_some(first.at),
                line: line
                    .filter(|(kind, _)| *kind == MoveKind::Lines)
                    .map(|(_, at)| at),
            },
        }
    }
}

/// What a text object goes on to read of its matrices after a point in it
/// ([`TextObject::reads_after`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextReads {
    /// Where the operator that shows next from the pen as it stands begins.
    pub pen: Option<usize>,
    /// Where the operator that moves next from the line matrix as it stands
    /// begins.
    pub line: Option<usize>,
}

/// An operator that reads or sets a text object's matrices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextMove {
    /// Where its span begins.
    pub at: usize,
    /// What it does with them.
    pub kind: MoveKind,
    /// For one that shows, the index of the next that does not.
    pub next: usize,
}

/// What an operator does with a text object's matrices (9.4.2, 9.4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveKind {
    /// `Tj` and `TJ`: reads the text matrix and advances it.
    Shows,
    /// `Td`, `TD`, `T*`, `'` and `"`: reads the line matrix and sets both.
    Lines,
    /// `Tm`, and a `BT` inside `BT`: sets both and reads neither.
    Sets,
    /// A `Do` whose form shows or moves outside any text object of its own,
    /// from where the stream that draws it stands: reads both, and leaves both
    /// as they are.
    Inherits,
}

/// The state something is drawn with, and the operators that made it.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnState {
    /// The graphics state, as a device that accepts transparency groups is
    /// handed it.
    pub graphics: GraphicsState,
    /// The CTM from the frame of the stream it was written in: what its `cm`s
    /// compose to, exactly as the interpreter composes them.
    pub matrix: Matrix,
    /// The operators that set it.
    pub set_by: SetBy,
    /// The innermost clip in force, by its index in [`StreamObjects::clips`].
    pub clip: Option<usize>,
}

/// Which operator of the stream last set each parameter still in force, by
/// its index in [`StreamObjects::operators`]. `None` where the stream has not
/// set it: it is initial on a page, and in a form the invoking stream's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SetBy {
    /// The non-stroking colour.
    pub fill: ColourSetBy,
    /// The stroking colour.
    pub stroke: ColourSetBy,
    /// `w`.
    pub line_width: Option<usize>,
    /// `J`.
    pub line_cap: Option<usize>,
    /// `j`.
    pub line_join: Option<usize>,
    /// `M`.
    pub miter_limit: Option<usize>,
    /// `d`.
    pub dash: Option<usize>,
    /// `ri`.
    pub intent: Option<usize>,
    /// `i`.
    pub flatness: Option<usize>,
    /// `Tc`, or the `"` that set it.
    pub char_spacing: Option<usize>,
    /// `Tw`, or the `"`.
    pub word_spacing: Option<usize>,
    /// `Tz`.
    pub horizontal_scale: Option<usize>,
    /// `TL`, or the `TD`.
    pub leading: Option<usize>,
    /// `Tf`.
    pub font: Option<usize>,
    /// `Tr`.
    pub render_mode: Option<usize>,
    /// `Ts`.
    pub rise: Option<usize>,
    /// The last `gs`, whatever it set; each links to the one in force before
    /// it ([`SetOperator::before`]). A `gs` may set any parameter above as
    /// well, and is then what set it.
    pub states: Option<usize>,
}

/// The operators a colour was set by (8.6.8): the one that chose its space
/// and the one that chose a colour in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColourSetBy {
    /// `cs`, or the device operator that chose space and colour both.
    pub space: Option<usize>,
    /// `sc` or `scn`, after it.
    pub colour: Option<usize>,
}

/// An operator that set a parameter some state holds.
#[derive(Clone, Debug, PartialEq)]
pub struct SetOperator {
    /// The operator.
    pub operator: Vec<u8>,
    /// Its operands, as tokens.
    pub operands: Vec<Token>,
    /// Whether that is all of them ([`Operation::complete`]).
    pub complete: bool,
    /// Where it was written, with what leads it.
    pub span: Range<usize>,
    /// The CTM in force as it ran, from its stream's frame: what a `gs` draws
    /// a soft mask under (11.6.5.2).
    pub matrix: Matrix,
    /// For a `gs` that left a soft mask in force, the state it ran in, which
    /// the mask's group begins with.
    pub under: Option<Arc<DrawnState>>,
    /// For a `gs`, the one in force before it.
    pub before: Option<usize>,
}

/// A clip in force (8.5.4).
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// The clip it was made inside, by its index in [`StreamObjects::clips`].
    pub around: Option<usize>,
    /// What made it.
    pub made_by: ClipSource,
}

/// What made a clip.
#[derive(Clone, Debug, PartialEq)]
pub enum ClipSource {
    /// A path marked by `W` or `W*`.
    Path {
        /// Its operators.
        operators: PathOperators,
        /// Its segments, in the interpretation's space.
        segments: Vec<PathSegment>,
        /// Its rule, `true` for even-odd.
        even_odd: bool,
        /// The CTM it was built under, from its stream's frame.
        matrix: Matrix,
    },
    /// The outlines a text object showed in a clipping mode, by its index in
    /// [`StreamObjects::texts`].
    Text(usize),
    /// One made past [`MAX_OBJECT_BYTES`]: there is a clip, and nothing kept
    /// says what it is or what it was made inside.
    Unkept,
}

/// A marked-content scope (14.6).
#[derive(Clone, Debug, PartialEq)]
pub struct Scope {
    /// The scope it stands in, by its index in [`StreamObjects::scopes`].
    pub around: Option<usize>,
    /// Its `BMC` or `BDC`.
    pub begin: Range<usize>,
    /// Its `EMC`; `None` where the stream ends inside it.
    pub end: Option<Range<usize>>,
    /// Its tag.
    pub tag: Vec<u8>,
    /// The resource its property list is, where it names one (14.6.2).
    pub named: Option<Vec<u8>>,
    /// What its property list says.
    pub props: Option<MarkedProps>,
    /// The layer that hides it, where one does (8.11.3.2).
    pub hidden_by: Option<String>,
}

/// A place between two objects where another could be drawn
/// (`docs/design/page-objects.md`, "The gaps"): of the boundaries between
/// operations there, the least enclosed.
#[derive(Clone, Debug, PartialEq)]
pub struct Gap {
    /// The boundary: where one operation ends and the next begins.
    pub at: usize,
    /// The state there.
    pub state: Arc<DrawnState>,
    /// The innermost marked-content scope open there, of the ones kept.
    pub scope: Option<usize>,
    /// How many are open there: more than [`Gap::scope`] and the ones around it
    /// where one was opened past [`MAX_OBJECT_BYTES`].
    pub scopes: usize,
    /// How many `q`s are open there.
    pub saves: usize,
    /// The text object open there, where one is.
    pub inside: Option<InText>,
    /// Whether a path is being built there, or a `W` a form left waits for the
    /// next one: only a stream that draws something else inside a path, or a
    /// form that does not end its own, has no better gap.
    pub in_path: bool,
}

/// Where a gap inside a text object stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InText {
    /// The text object, by its index in [`StreamObjects::texts`]; `None` for
    /// one begun past [`MAX_OBJECT_BYTES`].
    pub object: Option<usize>,
    /// Its matrices there.
    pub place: TextPlace,
}

impl Object {
    /// The spans of its operators in its stream, in order, those that touch
    /// joined into one.
    #[must_use]
    pub fn spans(&self) -> Vec<Range<usize>> {
        match &self.kind {
            ObjectKind::Path(path) => path.operators.spans(),
            ObjectKind::Text(run) => vec![run.span.clone()],
            ObjectKind::Image(image) => vec![image.span.clone()],
            ObjectKind::InlineImage { span, .. } | ObjectKind::Shading { span, .. } => {
                vec![span.clone()]
            }
            ObjectKind::Form(form) => vec![form.invoked.span.clone()],
        }
    }
}

impl PathOperators {
    /// The spans of the path's own operators, in order, those that touch
    /// joined into one.
    #[must_use]
    pub fn spans(&self) -> Vec<Range<usize>> {
        let mut joined: Vec<Range<usize>> = Vec::new();
        for span in self.built().chain(core::iter::once(&self.paint)) {
            match joined.last_mut() {
                Some(last) if last.end == span.start => last.end = span.end,
                _ => joined.push(span.clone()),
            }
        }
        joined
    }

    /// The construction operators and the clip marks, in stream order.
    pub fn built(&self) -> impl Iterator<Item = &Range<usize>> {
        let mut construction = self.construction.iter().peekable();
        let mut marks = self.marks.iter().peekable();
        core::iter::from_fn(move || match (construction.peek(), marks.peek()) {
            (Some(built), Some(mark)) if built.start <= mark.start => construction.next(),
            (_, Some(_)) => marks.next(),
            (_, None) => construction.next(),
        })
    }
}

/// What an operator is to a grouping of the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verb {
    /// A path construction operator, and what it does with the current point.
    Build(Point),
    /// `W`, `W*`.
    Mark,
    /// A path-painting operator, `n` among them.
    Paint,
    /// A text-showing operator.
    Shows(Show),
    /// `Td`, `TD`, `T*`.
    Lines,
    /// `Tm`.
    Places,
    /// `BT`.
    BeginText,
    /// `ET`.
    EndText,
    /// `Do`.
    Invoke,
    /// `sh`.
    Shade,
    /// `BI`.
    Image,
    /// `q`.
    Save,
    /// `Q`.
    Restore,
    /// `cm`.
    Concat,
    /// `BMC`, `BDC`.
    BeginScope,
    /// `EMC`.
    EndScope,
    /// An operator that sets a parameter and does nothing else.
    Sets,
    /// Anything else: marked-content points, compatibility brackets, a Type 3
    /// procedure's metrics, and an operator this engine does not know.
    Other,
}

/// What a construction operator does with the current point (8.5.2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Point {
    /// `m`, `re`: begins a subpath, setting the point and the start.
    Begins,
    /// `l`, `c`, `y`: sets the point without reading it.
    Moves,
    /// `v`: reads the point as its first control point, and sets it.
    Reads,
    /// `h`: takes the point back to the subpath's start.
    Closes,
}

fn verb(operator: &[u8]) -> Verb {
    match operator {
        b"m" | b"re" => Verb::Build(Point::Begins),
        b"l" | b"c" | b"y" => Verb::Build(Point::Moves),
        b"v" => Verb::Build(Point::Reads),
        b"h" => Verb::Build(Point::Closes),
        b"W" | b"W*" => Verb::Mark,
        b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"n" => Verb::Paint,
        b"Tj" => Verb::Shows(Show::Tj),
        b"TJ" => Verb::Shows(Show::TJ),
        b"'" => Verb::Shows(Show::Quote),
        b"\"" => Verb::Shows(Show::DoubleQuote),
        b"Td" | b"TD" | b"T*" => Verb::Lines,
        b"Tm" => Verb::Places,
        b"BT" => Verb::BeginText,
        b"ET" => Verb::EndText,
        b"Do" => Verb::Invoke,
        b"sh" => Verb::Shade,
        b"BI" => Verb::Image,
        b"q" => Verb::Save,
        b"Q" => Verb::Restore,
        b"cm" => Verb::Concat,
        b"BMC" | b"BDC" => Verb::BeginScope,
        b"EMC" => Verb::EndScope,
        b"w" | b"J" | b"j" | b"M" | b"d" | b"ri" | b"i" | b"gs" | b"CS" | b"cs" | b"SC"
        | b"SCN" | b"sc" | b"scn" | b"G" | b"g" | b"RG" | b"rg" | b"K" | b"k" | b"Tc" | b"Tw"
        | b"Tz" | b"TL" | b"Tf" | b"Tr" | b"Ts" => Verb::Sets,
        _ => Verb::Other,
    }
}

/// Whether an operator can change the graphics state: the ones that set a
/// parameter, `cm`, and the two that move the pen and set text state on the
/// way (Table 108).
fn changes_state(verb: Verb, operator: &[u8]) -> bool {
    matches!(
        verb,
        Verb::Sets | Verb::Concat | Verb::Shows(Show::DoubleQuote)
    ) || operator == b"TD"
}

/// What a point left by an earlier path is, as a later one that breaks
/// 8.5.2.1 reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Known {
    /// A point the path set itself.
    Own,
    /// The current point as the path before left it.
    LeftPoint,
    /// The subpath's start as the path before left it.
    LeftStart,
}

/// A path being built.
#[derive(Debug)]
struct Building {
    operators: PathOperators,
    /// The CTM its first operator ran under.
    matrix: Matrix,
    point: Known,
    start: Known,
    /// What of the path before it reads.
    reads_point: bool,
    reads_start: bool,
}

impl Building {
    fn new(matrix: Matrix) -> Building {
        Building {
            operators: PathOperators::default(),
            matrix,
            point: Known::LeftPoint,
            start: Known::LeftStart,
            reads_point: false,
            reads_start: false,
        }
    }

    fn build(&mut self, point: Point, span: Range<usize>) {
        match point {
            Point::Begins => {
                self.point = Known::Own;
                self.start = Known::Own;
            }
            Point::Moves => self.point = Known::Own,
            Point::Reads => {
                self.reads_point |= self.point == Known::LeftPoint;
                self.reads_start |= self.point == Known::LeftStart;
                self.point = Known::Own;
            }
            Point::Closes => self.point = self.start,
        }
        self.operators.construction.push(span);
    }
}

/// Who set a point a later path could read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Owner {
    /// Nothing in this stream: the stream that ran it, or nobody.
    #[default]
    Outside,
    /// A path that drew nothing.
    Nobody,
    /// An object, by its index; of a form, by the form's and then its own in
    /// what the form draws, as deep as it goes.
    Object(Vec<usize>),
}

impl Owner {
    /// The object at `index`, where it was kept.
    fn of(index: Option<usize>) -> Owner {
        index.map_or(Owner::Nobody, |index| Owner::Object(vec![index]))
    }

    /// The same, a form, `self` being who set the point inside it.
    fn within(self, index: Option<usize>) -> Owner {
        match (index, self) {
            (Some(index), Owner::Object(inside)) => Owner::Object([&[index], &inside[..]].concat()),
            (index, _) => Owner::of(index),
        }
    }
}

/// Says of the object at `place` of `objects`, and of each form it is in, that
/// a path after it begins at the point it left.
fn read_later(objects: &mut [Object], place: &[usize]) {
    let Some((index, inside)) = place.split_first() else {
        return;
    };
    let Some(object) = objects.get_mut(*index) else {
        return;
    };
    object.read_later = true;
    if let ObjectKind::Form(FormObject {
        content: Some(content),
        ..
    }) = &mut object.kind
    {
        read_later(&mut content.objects, inside);
    }
}

/// What the operator last reported did, gathered from the calls that follow
/// its report.
#[derive(Debug)]
struct Pending {
    verb: Verb,
    operator: Vec<u8>,
    operands: Vec<Token>,
    complete: bool,
    span: Range<usize>,
    place: TextPlace,
    /// The path it painted, and how.
    segments: Vec<PathSegment>,
    fill: Option<bool>,
    stroke: bool,
    clip: Option<(Vec<PathSegment>, bool)>,
    /// Whether it drew an image, or a shading.
    drew: bool,
    /// The form it entered, once it has ended.
    form: Option<Box<Frame>>,
    /// The layer an XObject's own `/OC` hides it by.
    hidden_by: Option<String>,
    /// The scope it opened, and whether it ended one.
    scope: Option<Scope>,
    unscoped: bool,
    saved: bool,
    restored: bool,
    glyphs: Vec<RunGlyph>,
    text: String,
    /// What the two cost, which goes on being counted once they are let go of
    /// for costing more than there is.
    shown: usize,
    /// Whether one of the glyphs is a font program's, which has an outline.
    outlined: bool,
    vertical: bool,
    /// Whether it ran a stream that is none of the objects': a Type 3 glyph's
    /// procedure.
    ran: bool,
}

/// One stream being read.
#[derive(Debug)]
struct Frame {
    /// [`Operation::depth`] of its operators.
    depth: u32,
    out: StreamObjects,
    now: Arc<DrawnState>,
    saved: Vec<Arc<DrawnState>>,
    /// The states the last object kept and the gap before it hold, which are
    /// paid for.
    paid_states: [Option<Arc<DrawnState>>; 2],
    /// The scopes open, innermost last, by index; `None` for one past the cap,
    /// whose `EMC` still closes it and not the one around it.
    open: Vec<Option<usize>>,
    /// The text object open, and whether one is: past the cap one is open that
    /// has no entry.
    text: Option<usize>,
    in_text: bool,
    /// Whether it has shown something in a mode that clips.
    text_clips: bool,
    /// The text object last ended, whose matrices are still the ones in force:
    /// the interpreter resets them where the next begins (9.4.1).
    left: Option<usize>,
    /// Whether the matrices in force are ones this stream set, and whether it
    /// read the ones it was run with.
    own_pen: bool,
    reads_pen: bool,
    path: Option<Building>,
    /// Whether a `W` waits that is not the path's being built: one a form left,
    /// or one that waited where this stream was run.
    waits: bool,
    /// Who set the current point and the subpath's start as they stand, and
    /// whether a path here read one that nothing here had set.
    point: Owner,
    start: Owner,
    read_outside: (bool, bool),
    /// The one entry every clip past the cap shares.
    unkept_clip: Option<usize>,
    pending: Option<Pending>,
    /// The best gap since the last object.
    gap: Option<Gap>,
    /// Whether the form this is was paid for, so that it is kept.
    paid: bool,
    begun: bool,
    ended: bool,
}

/// What the objects read so far hold, and may.
#[derive(Clone, Copy, Debug)]
struct Budget {
    left: usize,
    drawn: usize,
    kept: usize,
    /// Whether something did not fit: nothing after it is kept.
    spent: bool,
}

impl Budget {
    /// Whether `bytes` more fit, spending them where they do.
    fn take(&mut self, bytes: usize) -> bool {
        if self.spent || bytes > self.left {
            self.spent = true;
            return false;
        }
        self.left -= bytes;
        true
    }
}

/// Reads the objects a stream draws, as its interpretation goes.
///
/// It answers the interpreter's questions as the renderer does where the
/// answer changes a state it reports: it enters forms and accepts
/// transparency groups, inside which 11.6.6 resets the alphas and the blend
/// mode. It declines soft masks, whose groups draw no part of the page.
///
/// ```
/// use tinker_pdf_content::objects::{ObjectDevice, ObjectKind};
/// use tinker_pdf_content::{interpret, FontSource, Matrix};
///
/// struct NoFonts;
/// impl FontSource for NoFonts {
///     fn decode(&self, _: &[u8], _: &[u8]) -> Vec<(u32, String, f64)> {
///         Vec::new()
///     }
///     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
///         (0.0, 880.0, -1000.0)
///     }
/// }
///
/// let content = b"1 0 0 rg 10 10 50 50 re f";
/// let mut device = ObjectDevice::new();
/// interpret(content, Matrix::IDENTITY, &mut device, &NoFonts);
/// let page = device.finish().page;
/// let [rectangle] = page.objects.as_slice() else {
///     panic!("one object is drawn");
/// };
/// assert!(matches!(rectangle.kind, ObjectKind::Path(_)));
/// // Its own operators, and not the one that coloured it.
/// assert_eq!(rectangle.spans(), [8..content.len()]);
/// ```
#[derive(Debug)]
pub struct ObjectDevice {
    /// The streams being read, innermost last: the page's and each form's
    /// around it.
    frames: Vec<Frame>,
    /// [`Operation::depth`] of the stream running, which a glyph procedure
    /// makes deeper than the innermost frame.
    running: u32,
    /// How many forms a glyph procedure has entered and not left.
    passing: usize,
    budget: Budget,
}

impl Default for ObjectDevice {
    fn default() -> Self {
        ObjectDevice::new()
    }
}

impl ObjectDevice {
    /// A device that keeps up to [`MAX_OBJECT_BYTES`].
    #[must_use]
    pub fn new() -> ObjectDevice {
        ObjectDevice::keeping(MAX_OBJECT_BYTES)
    }

    /// A device that keeps up to `bytes`, and never more than
    /// [`MAX_OBJECT_BYTES`].
    #[must_use]
    pub fn keeping(bytes: usize) -> ObjectDevice {
        ObjectDevice::within(bytes.min(MAX_OBJECT_BYTES))
    }

    /// A device that keeps up to `bytes`, which a document's opener set in place of
    /// [`MAX_OBJECT_BYTES`].
    #[must_use]
    pub fn within(bytes: usize) -> ObjectDevice {
        ObjectDevice {
            frames: vec![Frame::new(0)],
            running: 0,
            passing: 0,
            budget: Budget {
                left: bytes,
                drawn: 0,
                kept: 0,
                spent: false,
            },
        }
    }

    /// What the interpretation drew, once it has ended.
    #[must_use]
    pub fn finish(mut self) -> Objects {
        // One frame, but for an interpretation cut short inside a form.
        self.frames.truncate(1);
        let page = self.frames.pop().unwrap_or_else(|| Frame::new(0));
        Objects {
            page: page.closed(),
            drawn: self.budget.drawn,
            kept: self.budget.kept,
        }
    }

    /// The operator the call now arriving is the doing of, where it is one of
    /// the innermost frame's own and not of a glyph procedure's.
    fn doing(&mut self) -> Option<&mut Pending> {
        let running = self.running;
        self.frames
            .last_mut()
            .filter(|frame| frame.depth == running && !frame.ended)
            .and_then(|frame| frame.pending.as_mut())
    }

    /// A form entered and not begun: its box and its group are said before
    /// its first operator is.
    fn entered(&mut self) -> Option<&mut Frame> {
        let running = self.running;
        self.frames
            .last_mut()
            .filter(|frame| !frame.begun && frame.depth == running.saturating_add(1))
    }

    /// A glyph is the run's that shows it, whichever stream does: the run's
    /// own, with its place, or one a Type 3 glyph's procedure shows, which is
    /// text the run stands for and no glyph of its font. `outlined` for one that
    /// is no Type 3 glyph.
    fn glyph(&mut self, glyph: &Glyph, outlined: bool) {
        let running = self.running;
        let Some(frame) = self.frames.last_mut().filter(|frame| !frame.ended) else {
            return;
        };
        let own = frame.depth == running;
        let Some(pending) = frame
            .pending
            .as_mut()
            .filter(|pending| matches!(pending.verb, Verb::Shows(_)))
        else {
            return;
        };
        let cost = if own { GLYPH_BYTES } else { 0 };
        pending.shown = pending
            .shown
            .saturating_add(cost)
            .saturating_add(glyph.text.len().saturating_mul(2));
        pending.vertical |= own && glyph.vertical;
        pending.outlined |= own && outlined;
        if self.budget.spent || pending.shown > self.budget.left {
            // More than may be kept, whatever else is: a string as long as its
            // stream is not gathered to be dropped.
            pending.glyphs = Vec::new();
            pending.text = String::new();
            return;
        }
        pending.text.push_str(&glyph.text);
        if own {
            pending.glyphs.push(RunGlyph {
                code: glyph.code,
                text: glyph.text.clone(),
                transform: glyph.transform,
                advance: glyph.advance,
            });
        }
    }
}

impl TextPlace {
    /// Where a text object begins (9.4.1).
    pub const START: TextPlace = TextPlace {
        text: Matrix::IDENTITY,
        line: Matrix::IDENTITY,
    };
}

impl Frame {
    fn new(depth: u32) -> Frame {
        Frame {
            depth,
            out: StreamObjects {
                stream: 0,
                length: 0,
                frame: Matrix::IDENTITY,
                bbox: None,
                group: None,
                objects: Vec::new(),
                gaps: Vec::new(),
                operators: Vec::new(),
                clips: Vec::new(),
                scopes: Vec::new(),
                texts: Vec::new(),
                cut: false,
            },
            now: Arc::new(DrawnState::initial(GraphicsState::new(Matrix::IDENTITY))),
            saved: Vec::new(),
            paid_states: [None, None],
            open: Vec::new(),
            text: None,
            in_text: false,
            text_clips: false,
            left: None,
            own_pen: false,
            reads_pen: false,
            path: None,
            waits: false,
            point: Owner::Outside,
            start: Owner::Outside,
            read_outside: (false, false),
            unkept_clip: None,
            pending: None,
            gap: None,
            paid: false,
            begun: false,
            ended: false,
        }
    }

    /// One operation of this stream, before it runs: what the one before it
    /// did is settled, and the boundary between them weighed as a gap.
    fn report(&mut self, operation: &Operation<'_>, state: &GraphicsState, budget: &mut Budget) {
        let place = TextPlace {
            text: operation.text_matrix,
            line: operation.line_matrix,
        };
        if !self.begun {
            self.begun = true;
            self.out.stream = operation.stream;
            self.out.frame = state.ctm;
            self.now = Arc::new(DrawnState::initial(state.clone()));
        }
        if let Some(did) = self.pending.take() {
            self.settle(did, state, place, budget);
        }
        self.weigh(operation.span.start, place);
        if operation.operator.is_empty() {
            self.end(operation.span.end);
            return;
        }

        let verb = verb(operation.operator);
        if let Some(path) = &mut self.path {
            if !matches!(verb, Verb::Build(_) | Verb::Mark | Verb::Paint) {
                path.operators.between.push(Between {
                    span: operation.span.clone(),
                    sets_state: verb == Verb::Sets,
                });
            }
        }
        // The operands an object or a state keeps, and no others: a path's and
        // a pen move's are read from the stream where they are wanted.
        let keeps = matches!(
            verb,
            Verb::Shows(_)
                | Verb::Invoke
                | Verb::Shade
                | Verb::Sets
                | Verb::Concat
                | Verb::BeginScope
        );
        self.pending = Some(Pending {
            verb,
            operator: operation.operator.to_vec(),
            operands: if keeps {
                operation.operands.to_vec()
            } else {
                Vec::new()
            },
            complete: operation.complete,
            span: operation.span.clone(),
            place,
            segments: Vec::new(),
            fill: None,
            stroke: false,
            clip: None,
            drew: false,
            form: None,
            hidden_by: None,
            scope: None,
            unscoped: false,
            saved: false,
            restored: false,
            glyphs: Vec::new(),
            text: String::new(),
            shown: 0,
            outlined: false,
            vertical: false,
            ran: false,
        });
    }

    /// What was read of the stream. One whose end was never reported — an
    /// interpretation cut short, or never begun — ends where its last operator
    /// did.
    fn closed(mut self) -> StreamObjects {
        if !self.ended {
            let place = self
                .pending
                .as_ref()
                .map_or(TextPlace::START, |did| did.place);
            let at = self.pending.take().map_or(0, |did| did.span.end);
            self.weigh(at, place);
            self.end(at);
        }
        self.out
    }

    /// Closes the stream, `length` bytes long, with its last gap.
    fn end(&mut self, length: usize) {
        self.ended = true;
        self.out.length = length;
        self.out.gaps.extend(self.gap.take());
        self.link_moves();
    }

    /// Weighs the boundary at `at` as the place for an object between the last
    /// one and the next: the least enclosed is kept, and the first of equals —
    /// outside a text object and a path first, then in the fewest scopes, then
    /// under the fewest `q`s.
    fn weigh(&mut self, at: usize, place: TextPlace) {
        let enclosed = |gap: &Gap| (gap.inside.is_some(), gap.in_path, gap.scopes, gap.saves);
        let gap = Gap {
            at,
            state: Arc::clone(&self.now),
            scope: self.scope(),
            scopes: self.open.len(),
            saves: self.saved.len(),
            inside: self.in_text.then_some(InText {
                object: self.text,
                place,
            }),
            in_path: self.in_path(),
        };
        let kept = self.gap.as_ref();
        if kept.is_none_or(|kept| enclosed(&gap) < enclosed(kept)) {
            self.gap = Some(gap);
        }
    }

    /// Whether a path is being built, or waited for.
    fn in_path(&self) -> bool {
        self.path.is_some() || self.waits
    }

    /// Whether a `W` waits for the next painting operator.
    fn clip_waits(&self) -> bool {
        let marked = |path: &Building| !path.operators.marks.is_empty();
        self.waits || self.path.as_ref().is_some_and(marked)
    }

    /// The innermost scope open that has an entry.
    fn scope(&self) -> Option<usize> {
        self.open.iter().rev().find_map(|scope| *scope)
    }

    /// Settles what an operator did, now that the next is reported: `state`
    /// and `after` are what it left.
    fn settle(
        &mut self,
        mut did: Pending,
        state: &GraphicsState,
        after: TextPlace,
        budget: &mut Budget,
    ) {
        if changes_state(did.verb, &did.operator) {
            self.set(&did, state, budget);
        }
        match did.verb {
            Verb::Build(point) => self.building().build(point, did.span),
            Verb::Mark => self.building().operators.marks.push(did.span),
            Verb::Paint => self.painted(did, budget),
            Verb::Shows(show) => self.shown(show, did, after, budget),
            Verb::Lines => self.moved(did.span.start, MoveKind::Lines, budget),
            Verb::Places => self.moved(did.span.start, MoveKind::Sets, budget),
            // 9.4.1: text objects do not nest; a second `BT` sets the matrices
            // of the one open.
            Verb::BeginText if self.in_text => self.moved(did.span.start, MoveKind::Sets, budget),
            Verb::BeginText => {
                self.link_moves();
                self.in_text = true;
                self.text_clips = false;
                self.own_pen = true;
                if self.take(ENTRY_BYTES, budget) {
                    self.text = Some(self.out.texts.len());
                    self.out.texts.push(TextObject {
                        begin: did.span,
                        end: None,
                        clips: false,
                        moves: Vec::new(),
                        cut: false,
                    });
                }
            }
            Verb::EndText => {
                self.in_text = false;
                let closed = self.text.take();
                self.left = closed.or(self.left);
                if let Some(text) = closed.and_then(|closed| self.out.texts.get_mut(closed)) {
                    text.end = Some(did.span);
                }
                // 9.3.6: what it showed in a clipping mode joins the clip here.
                if core::mem::take(&mut self.text_clips) {
                    self.clipped(
                        closed.map_or(ClipSource::Unkept, ClipSource::Text),
                        0,
                        budget,
                    );
                }
            }
            Verb::Invoke => self.invoked(did, budget),
            Verb::Shade => {
                if let (Some(Token::Name(name)), true) = (did.operands.pop(), did.drew) {
                    let bytes = name.len();
                    self.draw(
                        ObjectKind::Shading {
                            span: did.span,
                            name,
                        },
                        bytes,
                        budget,
                    );
                }
            }
            Verb::Image => {
                let image = ObjectKind::InlineImage {
                    span: did.span,
                    ended: did.complete,
                };
                self.draw(image, 0, budget);
            }
            Verb::Save if did.saved => self.saved.push(Arc::clone(&self.now)),
            Verb::Restore if did.restored => {
                if let Some(now) = self.saved.pop() {
                    self.now = now;
                }
            }
            Verb::BeginScope => {
                if let Some(mut scope) = did.scope.take() {
                    scope.named = match did.operands.pop() {
                        Some(Token::Name(name)) if did.operator == b"BDC" => Some(name),
                        _ => None,
                    };
                    let bytes = ENTRY_BYTES
                        .saturating_add(scope.tag.len())
                        .saturating_add(scope.named.as_ref().map_or(0, Vec::len))
                        .saturating_add(scope.props.as_ref().map_or(0, props_bytes));
                    let mut entry = None;
                    if self.take(bytes, budget) {
                        scope.around = self.scope();
                        entry = Some(self.out.scopes.len());
                        self.out.scopes.push(scope);
                    }
                    self.open.push(entry);
                }
            }
            Verb::EndScope if did.unscoped => {
                let ended = self.open.pop().flatten();
                if let Some(scope) = ended.and_then(|ended| self.out.scopes.get_mut(ended)) {
                    scope.end = Some(did.span);
                }
            }
            Verb::Save
            | Verb::Restore
            | Verb::EndScope
            | Verb::Concat
            | Verb::Sets
            | Verb::Other => {}
        }
    }

    /// Spends `bytes` on something this stream holds, where they fit.
    fn take(&mut self, bytes: usize, budget: &mut Budget) -> bool {
        let taken = budget.take(bytes);
        self.out.cut |= !taken;
        taken
    }

    fn building(&mut self) -> &mut Building {
        let matrix = self.now.matrix;
        self.path.get_or_insert_with(|| Building::new(matrix))
    }

    /// Takes the state an operator left, and notes it as the one that set each
    /// parameter it changed.
    fn set(&mut self, did: &Pending, state: &GraphicsState, budget: &mut Budget) {
        let was = Arc::clone(&self.now);
        let matrix = match did.verb {
            // 8.4.4, as the interpreter runs it: six finite numbers, and a
            // product that is finite too.
            Verb::Concat => matrix_operand(&did.operands)
                .filter(|m| m.then(&was.graphics.ctm).is_finite())
                .map_or(was.matrix, |m| m.then(&was.matrix)),
            _ => was.matrix,
        };
        let mut set_by = was.set_by;
        let state_operator =
            did.operator == b"gs" && matches!(did.operands.last(), Some(Token::Name(_)));
        let index = self.out.operators.len();
        let noted = set_by.note(&was.graphics, state, did, index) || state_operator;
        if !noted && matrix == was.matrix && *state == was.graphics {
            return;
        }
        if noted {
            let masked = state_operator && state.soft_masked;
            let bytes = ENTRY_BYTES
                .saturating_add(operand_bytes(&did.operands))
                .saturating_add(if masked {
                    state_bytes(&was.graphics)
                } else {
                    0
                });
            if self.take(bytes, budget) {
                let before = set_by.states.filter(|_| state_operator);
                if state_operator {
                    set_by.states = Some(index);
                }
                self.out.operators.push(SetOperator {
                    operator: did.operator.clone(),
                    operands: did.operands.clone(),
                    complete: did.complete,
                    span: did.span.clone(),
                    matrix: was.matrix,
                    under: masked.then(|| Arc::clone(&was)),
                    before,
                });
            } else {
                set_by = was.set_by;
            }
        }
        self.now = Arc::new(DrawnState {
            graphics: state.clone(),
            matrix,
            set_by,
            clip: was.clip,
        });
    }

    /// What an object drawn now costs beside its own operators: its entry, its
    /// gap's, and each of their two states the last object kept does not hold.
    fn fixed(&self) -> usize {
        let paid = |state: &Arc<DrawnState>| {
            let mut paid = self.paid_states.iter().flatten();
            paid.any(|paid| Arc::ptr_eq(paid, state))
        };
        let gap = self.gap.as_ref().map(|gap| &gap.state);
        gap.filter(|gap| !Arc::ptr_eq(gap, &self.now))
            .into_iter()
            .chain([&self.now])
            .filter(|state| !paid(state))
            .map(|state| state_bytes(&state.graphics))
            .fold(OBJECT_BYTES, usize::saturating_add)
    }

    /// Draws an object that costs `bytes` beside its fixed cost.
    fn draw(&mut self, kind: ObjectKind, bytes: usize, budget: &mut Budget) -> Option<usize> {
        let kept = self.take(self.fixed().saturating_add(bytes), budget);
        self.keep(kind, kept, budget)
    }

    /// Counts an object drawn, and keeps it where it is `paid` for, with the
    /// gap before it; hands back its index. The gap after it is another, kept
    /// or not.
    fn keep(&mut self, kind: ObjectKind, paid: bool, budget: &mut Budget) -> Option<usize> {
        budget.drawn += 1;
        let gap = self.gap.take();
        if !paid {
            return None;
        }
        budget.kept += 1;
        self.paid_states = [
            gap.as_ref().map(|gap| Arc::clone(&gap.state)),
            Some(Arc::clone(&self.now)),
        ];
        self.out.gaps.extend(gap);
        self.out.objects.push(Object {
            kind,
            state: Arc::clone(&self.now),
            scope: self.scope(),
            saves: self.saved.len(),
            read_later: false,
        });
        Some(self.out.objects.len() - 1)
    }

    /// The path a painting operator ended.
    fn painted(&mut self, did: Pending, budget: &mut Budget) {
        let matrix = self.now.matrix;
        let built = self.path.take().unwrap_or_else(|| Building::new(matrix));
        self.waits = false;
        self.read_points(built.reads_point, built.reads_start);
        let mut operators = built.operators;
        operators.paint = did.span;
        operators.leans = built.reads_point || built.reads_start;
        let bytes = |segments: &[PathSegment], operators: &PathOperators| {
            let spans =
                operators.construction.len() + operators.marks.len() + operators.between.len();
            segments
                .len()
                .saturating_mul(SEGMENT_BYTES)
                .saturating_add(spans.saturating_mul(ITEM_BYTES))
        };
        let mut owner = Owner::Nobody;
        if !did.segments.is_empty() && (did.fill.is_some() || did.stroke) {
            let cost = bytes(&did.segments, &operators);
            let drawn = self.draw(
                ObjectKind::Path(PathObject {
                    operators: operators.clone(),
                    segments: did.segments,
                    fill: did.fill,
                    stroke: did.stroke,
                    clip: did.clip.as_ref().map(|(_, even_odd)| *even_odd),
                }),
                cost,
                budget,
            );
            owner = Owner::of(drawn);
        }
        // The current point outlives the path, and a `Q` (8.4.1 has it no part
        // of the state), so who left it is said for a path that begins on it.
        match built.point {
            Known::Own => self.point = owner.clone(),
            Known::LeftStart => self.point = self.start.clone(),
            Known::LeftPoint => {}
        }
        if built.start == Known::Own {
            self.start = owner;
        }
        // 8.5.4: the clip takes effect after the paint.
        if let Some((segments, even_odd)) = did.clip {
            let cost = bytes(&segments, &operators);
            self.clipped(
                ClipSource::Path {
                    operators,
                    segments,
                    even_odd,
                    matrix: built.matrix,
                },
                cost,
                budget,
            );
        }
    }

    /// A path here begins on the current point, or the subpath's start, as
    /// what came before it left them: whoever did is told, and where nothing
    /// here did, the stream that ran this one is.
    fn read_points(&mut self, point: bool, start: bool) {
        for (read, owner) in [(point, &self.point), (start, &self.start)] {
            if let (true, Owner::Object(place)) = (read, owner) {
                read_later(&mut self.out.objects, place);
            }
        }
        self.read_outside.0 |= point && self.point == Owner::Outside;
        self.read_outside.1 |= start && self.start == Owner::Outside;
    }

    /// Adds a clip that costs `bytes` beside its fixed cost to the ones in
    /// force.
    fn clipped(&mut self, made_by: ClipSource, bytes: usize, budget: &mut Budget) {
        let unknown = made_by == ClipSource::Unkept;
        let index = if !unknown && self.take(ENTRY_BYTES.saturating_add(bytes), budget) {
            self.out.clips.push(Clip {
                around: self.now.clip,
                made_by,
            });
            self.out.clips.len() - 1
        } else {
            *self.unkept_clip.get_or_insert_with(|| {
                self.out.clips.push(Clip {
                    around: None,
                    made_by: ClipSource::Unkept,
                });
                self.out.clips.len() - 1
            })
        };
        self.now = Arc::new(DrawnState {
            clip: Some(index),
            ..(*self.now).clone()
        });
    }

    /// The run a text-showing operator showed, and what it did to the pen.
    fn shown(&mut self, show: Show, did: Pending, after: TextPlace, budget: &mut Budget) {
        let quoted = matches!(show, Show::Quote | Show::DoubleQuote);
        self.moved(
            did.span.start,
            if quoted {
                MoveKind::Lines
            } else {
                MoveKind::Shows
            },
            budget,
        );
        // 9.4.3: `TJ`'s operand is what stands after its bracket, and every
        // other operator's the string before it.
        let shown = shown(show, &did.operands);
        if !shown.iter().any(shows) {
            return;
        }
        let text_state = &self.now.graphics.text;
        let mut placed = if quoted {
            text_state.next_line(&did.place.line)
        } else {
            did.place.text
        };
        for token in shown {
            match token {
                Token::Number(adjust) if show == Show::TJ && adjust.is_finite() => {
                    placed = text_state.adjusted(&placed, *adjust, did.vertical);
                }
                token if shows(token) => break,
                _ => {}
            }
        }
        if text_state.render_mode.clips() && did.outlined {
            self.text_clips = self.in_text;
            if let Some(text) = self.text.and_then(|open| self.out.texts.get_mut(open)) {
                text.clips = true;
            }
        }
        let bytes = did.shown.saturating_add(operand_bytes(&did.operands));
        let run = TextRun {
            span: did.span,
            show,
            operands: did.operands,
            complete: did.complete,
            glyphs: did.glyphs,
            text: did.text,
            vertical: did.vertical,
            before: did.place,
            placed,
            after,
            inside: self.text,
        };
        let drawn = self.draw(ObjectKind::Text(Box::new(run)), bytes, budget);
        // A procedure's paths leave a current point as any do, and nothing
        // here read them: whatever it is, the run left it.
        if did.ran {
            self.point = Owner::of(drawn);
            self.start = Owner::of(drawn);
        }
    }

    /// Notes an operator that reads or sets the matrices of the text object
    /// open, or of the one last ended.
    fn moved(&mut self, at: usize, kind: MoveKind, budget: &mut Budget) {
        let Some(open) = self.text.or(self.left) else {
            self.reads_pen |= !self.own_pen && kind != MoveKind::Sets;
            self.own_pen |= kind == MoveKind::Sets;
            return;
        };
        let taken = self.take(ITEM_BYTES, budget);
        if let Some(text) = self.out.texts.get_mut(open) {
            if taken {
                text.moves.push(TextMove { at, kind, next: 0 });
            } else {
                text.cut = true;
            }
        }
    }

    /// Says of each operator that shows in the text object open, or the one
    /// last ended, which after it is the first that does not: nothing after
    /// this reads its matrices.
    fn link_moves(&mut self) {
        let last = self.text.take().or(self.left.take());
        let Some(text) = last.and_then(|last| self.out.texts.get_mut(last)) else {
            return;
        };
        let mut next = text.moves.len();
        for (index, entry) in text.moves.iter_mut().enumerate().rev() {
            entry.next = next;
            if entry.kind != MoveKind::Shows {
                next = index;
            }
        }
    }

    /// The XObject a `Do` drew: an image, or a form, entered or not.
    fn invoked(&mut self, mut did: Pending, budget: &mut Budget) {
        let Some(Token::Name(name)) = did.operands.pop() else {
            return;
        };
        let bytes = name
            .len()
            .saturating_add(did.hidden_by.as_ref().map_or(0, String::len));
        let invoked = Invoked {
            span: did.span,
            name,
            hidden_by: did.hidden_by,
        };
        if did.drew {
            self.draw(ObjectKind::Image(invoked), bytes, budget);
            return;
        }
        let Some(form) = did.form.filter(|form| form.begun) else {
            // Passed over: for depth, a cycle or a budget (8.10).
            let passed = FormObject {
                invoked,
                content: None,
                leaves_clip: false,
                in_path: self.in_path(),
                leans: false,
                reads_pen: false,
            };
            self.draw(ObjectKind::Form(passed), bytes, budget);
            return;
        };
        let form = *form;
        // What its paths read of the point, and its text of the pen, is read
        // here, before it.
        self.read_points(form.read_outside.0, form.read_outside.1);
        if form.reads_pen {
            self.moved(invoked.span.start, MoveKind::Inherits, budget);
        }
        let leaves_clip = form.clip_waits();
        let leans = form.read_outside.0 || form.read_outside.1;
        let reads_pen = form.reads_pen;
        let paid = form.paid;
        let (point, start) = (form.point.clone(), form.start.clone());
        let entered = FormObject {
            invoked,
            content: Some(Box::new(form.closed())),
            leaves_clip,
            in_path: self.in_path(),
            leans,
            reads_pen,
        };
        self.waits = leaves_clip;
        let drawn = self.keep(ObjectKind::Form(entered), paid, budget);
        if point != Owner::Outside {
            self.point = point.within(drawn);
        }
        if start != Owner::Outside {
            self.start = start.within(drawn);
        }
    }
}

impl DrawnState {
    /// The state a stream begins in, which none of its own operators set.
    fn initial(graphics: GraphicsState) -> DrawnState {
        DrawnState {
            graphics,
            matrix: Matrix::IDENTITY,
            set_by: SetBy::default(),
            clip: None,
        }
    }
}

impl SetBy {
    /// Notes `did`, the operator at `index`, as what set each parameter that
    /// `was` and `is` differ in, and says whether any does.
    ///
    /// Read off the state rather than decided from the operator, so an operator
    /// the interpreter skipped, for want of an operand or with one it cannot
    /// use, set nothing; and one that set what was already in force changed
    /// nothing, and what set it before still answers for it.
    fn note(
        &mut self,
        was: &GraphicsState,
        is: &GraphicsState,
        did: &Pending,
        index: usize,
    ) -> bool {
        // 8.6.8: a colour is chosen in a space, and two operators may stand
        // for it: the one that chose the space, resetting the colour, and the
        // `sc` after it. An intent that changes what a colour resolves to
        // (11.7.5.3) set neither.
        //
        // In a space the source cannot resolve, the state holds the space and
        // no colour, whatever `sc` says; what it says is still the colour the
        // stream chose, which a reader that has the space paints with.
        let operator = did.operator.as_slice();
        let fills = matches!(operator, b"cs" | b"sc" | b"scn" | b"g" | b"rg" | b"k");
        let strokes = matches!(operator, b"CS" | b"SC" | b"SCN" | b"G" | b"RG" | b"K");
        let within = matches!(operator, b"sc" | b"scn" | b"SC" | b"SCN");
        let (slot, space, source) = if fills {
            (&mut self.fill, &is.fill_space, &is.fill_source)
        } else {
            (&mut self.stroke, &is.stroke_space, &is.stroke_source)
        };
        let unread = within && !did.operands.is_empty() && space.is_some() && source.is_none();
        let mut noted = (fills || strokes) && (unread || !same_colours(was, is));
        if noted && within {
            slot.colour = Some(index);
        } else if noted {
            *slot = ColourSetBy {
                space: Some(index),
                colour: None,
            };
        }
        let (stored_was, stored_is) = (was.stored_parameters(), is.stored_parameters());
        for (changed, by) in [
            (was.line_width != is.line_width, &mut self.line_width),
            (was.line_cap != is.line_cap, &mut self.line_cap),
            (was.line_join != is.line_join, &mut self.line_join),
            (was.miter_limit != is.miter_limit, &mut self.miter_limit),
            (
                was.dashes != is.dashes || was.dash_phase != is.dash_phase,
                &mut self.dash,
            ),
            (
                stored_was.rendering_intent != stored_is.rendering_intent,
                &mut self.intent,
            ),
            (
                stored_was.flatness != stored_is.flatness,
                &mut self.flatness,
            ),
            (
                was.text.char_spacing != is.text.char_spacing,
                &mut self.char_spacing,
            ),
            (
                was.text.word_spacing != is.text.word_spacing,
                &mut self.word_spacing,
            ),
            (
                was.text.horizontal_scale != is.text.horizontal_scale,
                &mut self.horizontal_scale,
            ),
            (was.text.leading != is.text.leading, &mut self.leading),
            (
                was.text.font != is.text.font || was.text.size != is.text.size,
                &mut self.font,
            ),
            (
                was.text.render_mode != is.text.render_mode,
                &mut self.render_mode,
            ),
            (was.text.rise != is.text.rise, &mut self.rise),
        ] {
            if changed {
                *by = Some(index);
                noted = true;
            }
        }
        noted
    }
}

/// Whether two states fill in one colour, chosen in one space, and stroke in
/// one.
fn same_colours(a: &GraphicsState, b: &GraphicsState) -> bool {
    a.fill_color == b.fill_color
        && a.fill_wide == b.fill_wide
        && a.fill_ink == b.fill_ink
        && a.fill_family == b.fill_family
        && a.fill_space == b.fill_space
        && a.fill_pattern == b.fill_pattern
        && a.fill_source == b.fill_source
        && a.stroke_color == b.stroke_color
        && a.stroke_wide == b.stroke_wide
        && a.stroke_ink == b.stroke_ink
        && a.stroke_family == b.stroke_family
        && a.stroke_space == b.stroke_space
        && a.stroke_pattern == b.stroke_pattern
        && a.stroke_source == b.stroke_source
}

/// What a state costs: a fixed amount, its names and its dash.
fn state_bytes(state: &GraphicsState) -> usize {
    [
        &state.text.font,
        &state.fill_space,
        &state.stroke_space,
        &state.fill_pattern,
        &state.stroke_pattern,
    ]
    .into_iter()
    .flatten()
    .map(Vec::len)
    .chain([state.dashes.len().saturating_mul(8)])
    .fold(STATE_BYTES, usize::saturating_add)
}

/// What an operand list costs: a token each, and its bytes.
fn operand_bytes(operands: &[Token]) -> usize {
    operands
        .iter()
        .map(|token| match token {
            Token::String(bytes) | Token::Name(bytes) | Token::Operator(bytes) => bytes.len(),
            _ => 0,
        })
        .map(|bytes| bytes.saturating_add(ITEM_BYTES))
        .fold(0, usize::saturating_add)
}

/// What a property list's strings cost.
fn props_bytes(props: &MarkedProps) -> usize {
    [
        &props.actual_text,
        &props.alt,
        &props.lang,
        &props.expansion,
    ]
    .into_iter()
    .flatten()
    .map(String::len)
    .fold(0, usize::saturating_add)
    .saturating_add(props.associated_files.as_ref().map_or(0, Vec::len))
}

impl Device for ObjectDevice {
    fn reads_operations(&self) -> bool {
        true
    }

    fn operation(&mut self, operation: &Operation<'_>, state: &GraphicsState) {
        self.running = if operation.operator.is_empty() {
            operation.depth.saturating_sub(1)
        } else {
            operation.depth
        };
        let Some(frame) = self.frames.last_mut().filter(|frame| !frame.ended) else {
            return;
        };
        if frame.depth == operation.depth {
            frame.report(operation, state, &mut self.budget);
        } else if let Some(pending) = &mut frame.pending {
            // A glyph procedure's, or a form's one draws.
            pending.ran = true;
        }
    }

    fn show_glyph(&mut self, glyph: &Glyph, _state: &GraphicsState) {
        self.glyph(glyph, true);
    }

    fn show_type3_glyph(&mut self, glyph: &Glyph, _state: &GraphicsState) {
        self.glyph(glyph, false);
    }

    fn fill_path(&mut self, path: &[PathSegment], _state: &GraphicsState, even_odd: bool) {
        if let Some(pending) = self.doing() {
            pending.segments = path.to_vec();
            pending.fill = Some(even_odd);
        }
    }

    fn stroke_path(&mut self, path: &[PathSegment], _state: &GraphicsState) {
        if let Some(pending) = self.doing() {
            // The stroke of a `B` is of the path it filled.
            if pending.fill.is_none() {
                pending.segments = path.to_vec();
            }
            pending.stroke = true;
        }
    }

    fn clip_path(&mut self, path: &[PathSegment], _state: &GraphicsState, even_odd: bool) {
        if let Some(form) = self.entered() {
            // 8.10.2: a form's box, before its first operator.
            form.out.bbox = Some(path.to_vec());
        } else if let Some(pending) = self.doing() {
            pending.clip = Some((path.to_vec(), even_odd));
        }
    }

    fn save_state(&mut self) {
        if let Some(pending) = self.doing() {
            pending.saved = true;
        }
    }

    fn restore_state(&mut self) {
        if let Some(pending) = self.doing() {
            pending.restored = true;
        }
    }

    fn draw_image(&mut self, _image: &ImageRef, _state: &GraphicsState) {
        if let Some(pending) = self.doing() {
            pending.drew = true;
        }
    }

    fn draw_shading(&mut self, _name: &[u8], _state: &GraphicsState) {
        if let Some(pending) = self.doing() {
            pending.drew = true;
        }
    }

    fn begin_marked_content(
        &mut self,
        tag: &[u8],
        _visible: bool,
        hidden_layer: Option<&str>,
        props: Option<&MarkedProps>,
    ) {
        let Some(pending) = self.doing() else {
            return;
        };
        let hidden_by = hidden_layer.map(str::to_string);
        if pending.verb == Verb::Invoke {
            // 8.11.4.4: the XObject's own `/OC`, which the interpreter says as
            // a scope around its `Do`.
            pending.hidden_by = hidden_by;
        } else {
            pending.scope = Some(Scope {
                around: None,
                begin: pending.span.clone(),
                end: None,
                tag: tag.to_vec(),
                named: None,
                props: props.cloned(),
                hidden_by,
            });
        }
    }

    fn end_marked_content(&mut self) {
        if let Some(pending) = self.doing() {
            pending.unscoped = true;
        }
    }

    fn begin_form(&mut self, _id: u64, _name: &[u8]) -> bool {
        let running = self.running;
        let own = self.frames.last_mut();
        if let Some(frame) = own.filter(|frame| frame.depth == running && !frame.ended) {
            let mut form = Frame::new(running.saturating_add(1));
            form.waits = frame.clip_waits();
            // Paid for before what it draws is, so that a form the cap falls
            // inside is kept with what fits of it: its object, and the lists
            // and the state it begins with.
            let bytes = frame.fixed().saturating_add(OBJECT_BYTES + STATE_BYTES);
            form.paid = frame.take(bytes, &mut self.budget);
            self.frames.push(form);
        } else {
            self.passing += 1;
        }
        true
    }

    fn end_form(&mut self, _id: u64) {
        if self.passing > 0 {
            self.passing -= 1;
            return;
        }
        if self.frames.len() < 2 {
            return;
        }
        let form = self.frames.pop();
        if let Some(pending) = self.doing() {
            pending.form = form.map(Box::new);
        }
    }

    fn begin_group(&mut self, group: Group, _state: &GraphicsState) -> bool {
        if let Some(form) = self.entered() {
            form.out.group = Some(group);
        }
        true
    }

    fn begin_soft_mask(
        &mut self,
        _mask: &MaskGroup,
        _bbox: &[PathSegment],
        _state: &GraphicsState,
    ) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interpret::{
        interpret, state_after, FontSource, Form, SoftMask, StateParameters, Type3Glyph,
    };
    use crate::record::{Answers, Event, RecordingDevice};
    use crate::state::{BlendMode, RenderingIntent, Rgb};
    use crate::tokenizer::Tokenizer;
    use proptest::prelude::*;

    /// What every test here draws from: `/F1`, an ordinary font of half-em
    /// glyphs; `/V1`, one that writes vertically; `/T3`, a Type 3 font whose
    /// `p` paints and whose `s` shows a glyph of `/F1`; the forms below;
    /// `/Cs1`, a space of one component; and `/GS1`, `/Wide`, `/Mask` and
    /// `/Clear`, graphics states. Every other XObject is an image.
    struct Source;

    /// The forms, by name: their streams, their matrices and whether each is
    /// a transparency group.
    fn form(name: &[u8]) -> Option<(u64, &'static [u8], Matrix, bool)> {
        let shifted = Matrix::translate(100.0, 0.0);
        Some(match name {
            b"Fm" => (7, b"1 g 2 0 0 2 0 0 cm 0 0 3 3 re f", shifted, false),
            b"Gp" => (8, b"0 0 4 4 re f", Matrix::IDENTITY, true),
            b"Outer" => (9, b"/Fm Do 0 0 1 1 re f /Fm Do", shifted, false),
            b"Self" => (10, b"/Self Do 0 0 1 1 re f", Matrix::IDENTITY, false),
            b"Open" => (11, b"q 5 w /P BMC 0 0 1 1 re W", Matrix::IDENTITY, false),
            b"Lean" => (12, b"1 1 2 2 v S 7 7 l S", Matrix::IDENTITY, false),
            b"Stray" => (13, b"0 0 1 1 re f (z) Tj", Matrix::IDENTITY, false),
            b"Placed" => (14, b"1 0 0 1 0 0 Tm (z) Tj", Matrix::IDENTITY, false),
            _ => return None,
        })
    }

    impl FontSource for Source {
        fn decode(&self, _font: &[u8], bytes: &[u8]) -> Vec<(u32, String, f64)> {
            bytes
                .iter()
                .map(|&b| (u32::from(b), char::from(b).to_string(), 500.0))
                .collect()
        }
        fn is_vertical(&self, font: &[u8]) -> bool {
            font == b"V1"
        }
        fn vertical_metrics(&self, _font: &[u8], _code: u32) -> (f64, f64, f64) {
            (0.0, 880.0, -1000.0)
        }
        fn resolve_color(
            &self,
            space: &[u8],
            components: &[f64],
            _intent: RenderingIntent,
        ) -> Option<Rgb> {
            let [tint] = components else { return None };
            (space == b"Cs1").then(|| Rgb {
                r: (tint * 255.0) as u8,
                g: 0,
                b: 0,
            })
        }
        fn color_components(&self, space: &[u8]) -> Option<usize> {
            (space == b"Cs1").then_some(1)
        }
        fn form(&self, name: &[u8]) -> Option<Form> {
            let (stream, content, matrix, group) = form(name)?;
            Some(Form {
                content: content.to_vec(),
                matrix,
                bbox: Some([0.0, 0.0, 50.0, 50.0]),
                group: group.then(Group::default),
                stream,
            })
        }
        fn ext_g_state(&self, name: &[u8]) -> Option<Arc<StateParameters>> {
            let set = match name {
                b"GS1" => StateParameters {
                    fill_alpha: Some(0.5),
                    stroke_alpha: Some(0.25),
                    blend: Some(BlendMode::Multiply),
                    ..StateParameters::default()
                },
                b"Wide" => StateParameters {
                    line_width: Some(9.0),
                    ..StateParameters::default()
                },
                b"Mask" => StateParameters {
                    soft_mask: Some(SoftMask::Group(Box::new(MaskGroup {
                        form: self.form(b"Gp")?,
                        luminosity: true,
                        backdrop: None,
                        backdrop_ink: None,
                        transfer: None,
                        transfer_function: None,
                    }))),
                    ..StateParameters::default()
                },
                b"Clear" => StateParameters {
                    soft_mask: Some(SoftMask::None),
                    ..StateParameters::default()
                },
                _ => return None,
            };
            Some(Arc::new(set))
        }
        fn type3_glyph(&self, font: &[u8], code: u32) -> Option<Type3Glyph> {
            let content: &[u8] = match u8::try_from(code) {
                Ok(b'p') => b"500 0 d0 0 0 500 500 re f /Fm Do",
                Ok(b's') => b"500 0 d0 BT /F1 1000 Tf (s) Tj ET",
                _ => b"",
            };
            (font == b"T3").then(|| Type3Glyph {
                content: content.to_vec(),
                matrix: Matrix::scale(0.001, 0.001),
                stream: 20 + u64::from(code),
                font: 0,
            })
        }
    }

    fn read(content: &[u8]) -> Objects {
        read_keeping(content, MAX_OBJECT_BYTES)
    }

    fn read_keeping(content: &[u8], bytes: usize) -> Objects {
        let mut device = ObjectDevice::keeping(bytes);
        interpret(content, Matrix::IDENTITY, &mut device, &Source);
        let objects = device.finish();
        holds(&objects.page, content.len());
        objects
    }

    /// What every reading is, whatever was read: a gap round each object; each
    /// span inside the stream, not empty, and after the one before it; every
    /// gap at a boundary, in order; and every index inside its table.
    fn holds(read: &StreamObjects, length: usize) {
        assert_eq!(read.length, length);
        assert_eq!(read.gaps.len(), read.objects.len() + 1);
        assert!(read.gaps.windows(2).all(|pair| pair[0].at <= pair[1].at));
        let clip = |clip: Option<usize>| assert!(clip.is_none_or(|c| c < read.clips.len()));
        let scope = |scope: Option<usize>| assert!(scope.is_none_or(|s| s < read.scopes.len()));
        for gap in &read.gaps {
            assert!(gap.at <= length);
            clip(gap.state.clip);
            scope(gap.scope);
            let inside = gap.inside.and_then(|inside| inside.object);
            assert!(inside.is_none_or(|text| text < read.texts.len()));
        }
        for (index, object) in read.objects.iter().enumerate() {
            let mut last = 0;
            for span in object.spans() {
                assert!(span.start >= last && span.end > span.start && span.end <= length);
                last = span.end;
            }
            clip(object.state.clip);
            scope(object.scope);
            let first = object.spans().first().map_or(0, |span| span.start);
            assert!(
                read.gaps[index].at <= first || read.gaps[index].in_path,
                "the gap before an object is before it"
            );
            assert!(read.gaps[index + 1].at >= last, "and the one after, after");
            if let ObjectKind::Form(FormObject {
                content: Some(content),
                ..
            }) = &object.kind
            {
                holds(content, content.length);
            }
        }
    }

    /// The operators an object's spans hold, and nothing else in them.
    fn operators(content: &[u8], object: &Object) -> Vec<String> {
        object
            .spans()
            .into_iter()
            .flat_map(|span| {
                let mut tokens = Tokenizer::new(&content[span]);
                let mut found = Vec::new();
                while let Some(token) = tokens.next_token() {
                    if let Token::Operator(operator) = token {
                        found.push(String::from_utf8_lossy(&operator).into_owned());
                    }
                }
                found
            })
            .collect()
    }

    fn path(object: &Object) -> &PathObject {
        match &object.kind {
            ObjectKind::Path(path) => path,
            other => panic!("not a path: {other:?}"),
        }
    }

    fn run(object: &Object) -> &TextRun {
        match &object.kind {
            ObjectKind::Text(run) => run,
            other => panic!("not a run: {other:?}"),
        }
    }

    fn inside(object: &Object) -> &StreamObjects {
        match &object.kind {
            ObjectKind::Form(FormObject {
                content: Some(content),
                ..
            }) => content,
            other => panic!("not a form entered: {other:?}"),
        }
    }

    /// One object of each kind, each under a state of its own, with the
    /// operators that set those states, a clip, and white space and comments
    /// between them.
    const EACH: &[u8] = b"% a page\n0 0 1 rg 3 w\n\
        1 1 10 10 re 2 2 m 8 8 l h B % the path\n\
        q 5 5 20 20 re W n\n\
        BT /F1 12 Tf 0.5 Tc 1 0 0 1 30 40 Tm (ab) Tj 0 -14 Td [-500 (c) 20 (d)] TJ ET Q\n\
        /GS1 gs [4 2] 1 d\n\
        q 20 0 0 30 7 8 cm /Im Do Q\n\
        /Sh sh q 3 0 0 3 0 0 cm /Fm Do Q\n\
        q 9 0 0 9 1 1 cm BI /W 1 /H 1 /BPC 8 /CS /G ID Q EI Q";

    /// **One object of each kind, in the order drawn, each with its own
    /// operators' spans and no others** (`docs/design/page-objects.md`,
    /// "Objects"): the state, the clip, the text object and the comments
    /// between them are nobody's.
    #[test]
    fn every_kind_is_enumerated_with_its_spans() {
        let read = read(EACH);
        let expected: [(&str, &[&str]); 7] = [
            ("path", &["re", "m", "l", "h", "B"]),
            ("text", &["Tj"]),
            ("text", &["TJ"]),
            ("image", &["Do"]),
            ("shading", &["sh"]),
            ("form", &["Do"]),
            // An inline image is one operator to the interpreter, whose own
            // samples spell a `Q` here.
            ("inline", &["BI", "ID", "Q", "EI"]),
        ];
        let found: Vec<(&str, Vec<String>)> = read
            .page
            .objects
            .iter()
            .map(|object| {
                let kind = match &object.kind {
                    ObjectKind::Path(_) => "path",
                    ObjectKind::Text(_) => "text",
                    ObjectKind::Image(_) => "image",
                    ObjectKind::InlineImage { .. } => "inline",
                    ObjectKind::Shading { .. } => "shading",
                    ObjectKind::Form(_) => "form",
                };
                (kind, operators(EACH, object))
            })
            .collect();
        assert_eq!(found.len(), expected.len());
        for ((kind, operators), (wanted, own)) in found.iter().zip(expected) {
            assert_eq!(*kind, wanted);
            assert_eq!(operators, own, "{kind}");
        }
        // The form's one child is counted with the page's own.
        assert_eq!((read.drawn, read.kept), (8, 8));
        assert_eq!(inside(&read.page.objects[5]).objects.len(), 1);
        let names: Vec<&[u8]> = read
            .page
            .objects
            .iter()
            .filter_map(|object| match &object.kind {
                ObjectKind::Image(invoked) => Some(invoked.name.as_slice()),
                ObjectKind::Form(form) => Some(form.invoked.name.as_slice()),
                ObjectKind::Shading { name, .. } => Some(name.as_slice()),
                _ => None,
            })
            .collect();
        assert_eq!(names, [b"Im".as_slice(), b"Sh", b"Fm"]);
    }

    /// **An object's state is the one a recorder is handed at its drawing
    /// call**: the whole graphics state, the path as drawn and by which rule,
    /// and each glyph where the recorder has it, the first of them placed by
    /// the run's text matrix — on a page, inside a form and inside a
    /// transparency group, whose contents 11.6.6 draws at full alpha.
    #[test]
    fn an_objects_state_is_the_state_it_was_drawn_with() {
        let mut content = EACH.to_vec();
        content.extend_from_slice(
            b" /GS1 gs /Gp Do BT /V1 10 Tf 3 TL 5 700 Td (vw) Tj (x) ' 2 1 (y) \" ET \
              BT 2 Tr /T3 1 Tf 4 Ts (p) Tj ET 0 0 m 1 0 0 0 0 1 c b* /Outer Do",
        );
        let read = read(&content);

        let mut recorder = RecordingDevice::new().answering(Answers {
            groups: true,
            ..Answers::default()
        });
        interpret(&content, Matrix::IDENTITY, &mut recorder, &Source);
        let mut events = recorder.events().iter().filter(|event| {
            matches!(
                event,
                Event::FillPath { .. }
                    | Event::StrokePath { .. }
                    | Event::ShowGlyph { .. }
                    | Event::DrawImage { .. }
                    | Event::DrawShading { .. }
            )
        });
        let mut compared = 0;
        // Depth first, in drawing order, which is the order of the calls.
        fn each<'o>(stream: &'o StreamObjects, out: &mut Vec<(&'o StreamObjects, &'o Object)>) {
            for object in &stream.objects {
                out.push((stream, object));
                if let ObjectKind::Form(FormObject {
                    content: Some(content),
                    ..
                }) = &object.kind
                {
                    each(content, out);
                }
            }
        }
        let mut objects = Vec::new();
        each(&read.page, &mut objects);
        for (stream, object) in objects {
            // The renderer's flag for a fill and stroke as one (11.7.4.4) is
            // on the state of the paint alone.
            let same = |state: &Option<Box<GraphicsState>>| {
                let mut state = (**state.as_ref().expect("captured")).clone();
                state.fill_and_stroke = false;
                assert_eq!(state, object.state.graphics);
                assert_eq!(
                    object.state.matrix.then(&stream.frame),
                    object.state.graphics.ctm,
                    "the matrix is the CTM from the stream's own frame"
                );
            };
            match &object.kind {
                ObjectKind::Path(path) => {
                    if let Some(rule) = path.fill {
                        let Some(Event::FillPath {
                            path: filled,
                            even_odd,
                            state,
                        }) = events.next()
                        else {
                            panic!("a fill");
                        };
                        assert_eq!((filled, *even_odd), (&path.segments, rule));
                        same(state);
                    }
                    if path.stroke {
                        let Some(Event::StrokePath {
                            path: stroked,
                            state,
                        }) = events.next()
                        else {
                            panic!("a stroke");
                        };
                        assert_eq!(stroked, &path.segments);
                        same(state);
                    }
                }
                ObjectKind::Text(run)
                    if object.state.graphics.text.font.as_deref() == Some(b"T3") =>
                {
                    // The procedure's own two fills, the form's among them,
                    // are the run's and no objects.
                    assert_eq!(run.text, "p");
                    for _ in 0..2 {
                        assert!(matches!(events.next(), Some(Event::FillPath { .. })));
                    }
                }
                ObjectKind::Text(run) => {
                    let state_text = &object.state.graphics.text;
                    for (at, glyph) in run.glyphs.iter().enumerate() {
                        let Some(Event::ShowGlyph {
                            glyph: shown,
                            state,
                        }) = events.next()
                        else {
                            panic!("a glyph");
                        };
                        assert_eq!(
                            (glyph.code, &glyph.text, glyph.transform, glyph.advance),
                            (shown.code, &shown.text, shown.transform, shown.advance)
                        );
                        same(state);
                        if at == 0 {
                            // 9.4.4: the size, the scaling and the rise, then
                            // the text matrix, then the CTM.
                            let own = Matrix {
                                a: state_text.size * state_text.horizontal_scale,
                                d: state_text.size,
                                f: state_text.rise,
                                ..Matrix::IDENTITY
                            };
                            let own = if run.vertical {
                                Matrix::translate(0.0, -0.88).then(&own)
                            } else {
                                own
                            };
                            assert_eq!(
                                own.then(&run.placed).then(&object.state.graphics.ctm),
                                shown.transform,
                                "{:?} is placed by its text matrix",
                                run.text
                            );
                        }
                    }
                }
                ObjectKind::Image(_) | ObjectKind::InlineImage { .. } => {
                    let Some(Event::DrawImage { state, .. }) = events.next() else {
                        panic!("an image");
                    };
                    same(state);
                }
                ObjectKind::Shading { .. } => {
                    let Some(Event::DrawShading { state, .. }) = events.next() else {
                        panic!("a shading");
                    };
                    same(state);
                }
                ObjectKind::Form(_) => {}
            }
            compared += 1;
        }
        assert!(
            events.next().is_none(),
            "every drawing call was an object's"
        );
        assert_eq!(compared, 21);

        // Inside the group the alphas are the content's own; at its `Do`, the
        // group's.
        let group = read
            .page
            .objects
            .iter()
            .find(|object| matches!(&object.kind, ObjectKind::Form(form) if form.invoked.name == b"Gp"))
            .expect("the group");
        assert_eq!(group.state.graphics.fill_alpha, 0.5);
        assert_eq!(inside(group).group, Some(Group::default()));
        let filled = &inside(group).objects[0].state.graphics;
        assert_eq!((filled.fill_alpha, filled.blend), (1.0, BlendMode::Normal));
    }

    /// The pen before a run and after it are the matrices the interpreter had,
    /// and a run's own first glyph stands where the line feed of a `'` or the
    /// numbers a `TJ` opens with put it.
    #[test]
    fn a_run_knows_where_the_pen_stood() {
        let read = read(
            b"BT /F1 10 Tf 20 TL 5 100 Td (ab) Tj [100 () -300 (c) 50] TJ (d) ' 1 2 (e) \" ET",
        );
        let at = |x: f64, y: f64| Matrix::translate(x, y);
        let runs: Vec<&TextRun> = read.page.objects.iter().map(run).collect();
        let shown: Vec<(Show, &str)> = runs.iter().map(|r| (r.show, r.text.as_str())).collect();
        assert_eq!(
            shown,
            [
                (Show::Tj, "ab"),
                (Show::TJ, "c"),
                (Show::Quote, "d"),
                (Show::DoubleQuote, "e")
            ]
        );
        assert_eq!(runs[0].placed, at(5.0, 100.0));
        assert_eq!(runs[0].after.text, at(15.0, 100.0));
        assert_eq!(runs[0].after.line, at(5.0, 100.0));
        // One back and three on, past a string that shows nothing.
        assert_eq!(runs[1].before.text, at(15.0, 100.0));
        assert_eq!(runs[1].placed, at(17.0, 100.0));
        assert_eq!(runs[1].after.text, at(21.5, 100.0));
        assert_eq!(runs[2].before.line, at(5.0, 100.0));
        assert_eq!(runs[2].placed, at(5.0, 80.0));
        assert_eq!(runs[2].after.line, at(5.0, 80.0));
        // `"` shows with the spacings it sets.
        assert_eq!(runs[3].placed, at(5.0, 60.0));
        assert_eq!(runs[3].after.text, at(12.0, 60.0));
        let last = &read.page.objects[3].state.graphics.text;
        assert_eq!((last.word_spacing, last.char_spacing), (1.0, 2.0));
        assert_eq!(read.page.objects[2].state.graphics.text.char_spacing, 0.0);
    }

    /// An operator run by itself from the state and the place it was run in
    /// leaves the pen where the stream had it: with every parameter an advance
    /// is made of, in a vertical font, a Type 3 one and one nothing holds.
    #[test]
    fn a_pen_is_left_where_the_stream_leaves_it() {
        let content: &[u8] = b"q 1.5 0.1 0 1.5 7 7 cm BT /F1 9.3 Tf 0.7 Tc 2 Tw 88 Tz 3 Ts 13 TL \
            1 0.2 0 1 30.1 40.7 Tm (a b) Tj [(c ) -33.3 (d) 7] TJ (e f) ' 1 2 (g) \" \
            /V1 11 Tf (vw) Tj [5 (x)] TJ /T3 8 Tf (ps) Tj /Gone 9 Tf (y) Tj ET Q";
        let read = read(content);
        let mut quoted = 0;
        for object in &read.page.objects {
            let run = run(object);
            let operator = &content[run.span.clone()];
            let before = (run.before.text, run.before.line);
            let (_, after) = state_after(operator, &object.state.graphics, before, &Source, None);
            assert_eq!(after, (run.after.text, run.after.line), "{:?}", run.text);
            quoted += usize::from(run.show != Show::Tj && run.show != Show::TJ);
        }
        assert_eq!((read.page.objects.len(), quoted), (8, 2));
    }

    /// What a text object reads of its matrices after a point in it: the pen
    /// where an operator shows from it, the line matrix where one moves from
    /// it, and neither past a `Tm` or the end.
    #[test]
    fn a_text_object_says_what_it_reads_next() {
        let content: &[u8] = b"BT (a) Tj (b) Tj 2 Tr [(c)] TJ 0 -5 Td (d) Tj \
            1 0 0 1 0 0 Tm (e) Tj (f) ' T* ET BT (g) Tj";
        let read = read(content);
        let place = |needle: &[u8]| {
            content
                .windows(needle.len())
                .position(|window| window == needle)
                .expect("written")
        };
        let runs: Vec<&TextRun> = read.page.objects.iter().map(run).collect();
        let reads = |index: usize| {
            let run = runs[index];
            read.page.texts[run.inside.expect("in a text object")].reads_after(run.span.end)
        };
        // Each span begins where the operation before it ends.
        let after = |needle: &[u8]| Some(place(needle) + needle.len());
        let td = after(b"[(c)] TJ");
        assert_eq!(
            reads(0),
            TextReads {
                pen: after(b"(a) Tj"),
                line: td
            }
        );
        assert_eq!(
            reads(1),
            TextReads {
                pen: after(b"2 Tr"),
                line: td
            }
        );
        assert_eq!(
            reads(2),
            TextReads {
                pen: None,
                line: td
            }
        );
        assert_eq!(reads(3), TextReads::default(), "a `Tm` reads neither");
        let quote = after(b"(e) Tj");
        assert_eq!(
            reads(4),
            TextReads {
                pen: None,
                line: quote
            }
        );
        assert_eq!(
            reads(5),
            TextReads {
                pen: None,
                line: after(b"(f) '")
            }
        );
        assert_eq!(reads(6), TextReads::default());
        assert_eq!(read.page.texts.len(), 2);
        assert!(
            read.page.texts[1].end.is_none(),
            "the stream ends inside it"
        );
        assert_eq!(runs[6].inside, Some(1));
    }

    /// The matrices a text object leaves are in force until the next begins, so
    /// what 8.2 admits nowhere — text shown outside any, by the stream or by a
    /// form it draws — reads them there, and a form that does reads both and
    /// moves neither.
    #[test]
    fn a_text_objects_matrices_outlast_it() {
        let after = |content: &[u8]| {
            let read = read(content);
            read.page.texts[0].reads_after(run(&read.page.objects[0]).span.end)
        };
        let both = |at: usize| TextReads {
            pen: Some(at),
            line: Some(at),
        };
        assert_eq!(
            after(b"BT (a) Tj ET 2 w (b) Tj (c) Tj T* (d) Tj"),
            TextReads {
                pen: Some(16),
                line: Some(30)
            }
        );
        assert_eq!(after(b"BT (a) Tj ET BT (b) Tj ET"), TextReads::default());
        assert_eq!(after(b"BT (a) Tj ET /Stray Do (b) Tj"), both(12));
        assert_eq!(after(b"BT (a) Tj (b) Tj /Stray Do ET"), both(9));
        assert_eq!(
            after(b"BT (a) Tj /Placed Do (b) Tj ET"),
            TextReads {
                pen: Some(20),
                line: None
            }
        );
        // Shown before any text object, it stands in none and goes on from
        // nothing that does.
        let unbegun = read(b"(a) Tj BT (b) Tj ET");
        assert_eq!(run(&unbegun.page.objects[0]).inside, None);
        assert_eq!(unbegun.page.texts[0].moves.len(), 1);
        // A form says whether it is one that does, whatever came before it.
        let read = read(b"/Stray Do /Placed Do /Fm Do");
        let reads = |object: &Object| match &object.kind {
            ObjectKind::Form(form) => form.reads_pen,
            _ => panic!("a form"),
        };
        let reads: Vec<bool> = read.page.objects.iter().map(reads).collect();
        assert_eq!(reads, [true, false, false]);
    }

    /// A state knows the operators that made it: the last to set each
    /// parameter, put back by a `Q` with the parameter; the space a colour was
    /// chosen in beside the colour; each `gs` linked to the one before it; and
    /// none for an operator the interpreter skipped.
    #[test]
    fn a_state_knows_the_operators_that_set_it() {
        let content: &[u8] = b"/Cs1 cs 0.5 scn 2 w /Wide gs 1 0 0 RG \
            q 3 w 0 1 0 rg /GS1 gs x w 0 0 1 1 re f Q 0 0 1 1 re f \
            /F1 9 Tf 80 Tz BT (a) Tj ET";
        let read = read(content);
        let written = |index: Option<usize>| {
            let operator = &read.page.operators[index.expect("set by this stream")];
            let bytes = &content[operator.span.clone()];
            String::from_utf8_lossy(bytes).trim().to_string()
        };
        let inner = &read.page.objects[0].state;
        assert_eq!(written(inner.set_by.fill.space), "0 1 0 rg");
        assert_eq!(inner.set_by.fill.colour, None, "a device colour is one");
        assert_eq!(written(inner.set_by.line_width), "3 w", "`x w` set nothing");
        assert_eq!(written(inner.set_by.states), "/GS1 gs");
        let state = &read.page.operators[inner.set_by.states.expect("a `gs`")];
        assert_eq!(written(state.before), "/Wide gs");

        let outer = &read.page.objects[1].state;
        assert_eq!(written(outer.set_by.fill.space), "/Cs1 cs");
        assert_eq!(written(outer.set_by.fill.colour), "0.5 scn");
        assert_eq!(written(outer.set_by.stroke.space), "1 0 0 RG");
        assert_eq!(written(outer.set_by.line_width), "/Wide gs");
        assert_eq!(written(outer.set_by.states), "/Wide gs");
        assert_eq!(outer.set_by.font, None);

        let shown = &read.page.objects[2].state;
        assert_eq!(written(shown.set_by.font), "/F1 9 Tf");
        assert_eq!(written(shown.set_by.horizontal_scale), "80 Tz");
        assert_eq!(shown.set_by.dash, None, "nothing here set it");
    }

    /// A soft mask's group begins with the state its `gs` ran in, so a `gs` that
    /// leaves a mask in force keeps that state, and one that leaves none does
    /// not.
    #[test]
    fn a_soft_mask_knows_the_state_its_gs_ran_in() {
        let read = read(
            b"/GS1 gs 1 0 0 rg 2 0 0 2 0 0 cm /Mask gs 0 1 0 rg 5 w /Wide gs \
              0 0 1 1 re f /Clear gs 0 0 1 1 re f",
        );
        let [masked, bare] = read.page.objects.as_slice() else {
            panic!("two rectangles");
        };
        assert!(masked.state.graphics.soft_masked && !bare.state.graphics.soft_masked);
        let chain = |mut at: Option<usize>| {
            let mut under = Vec::new();
            while let Some(state) = at.map(|at| &read.page.operators[at]) {
                let ran = state.under.as_ref();
                under.push(ran.map(|ran| (ran.graphics.fill_color.g, ran.graphics.line_width)));
                at = state.before;
            }
            under
        };
        // Newest first: `/Wide` ran after the mask was set, in what was in force.
        let masked = chain(masked.state.set_by.states);
        assert_eq!(masked, [Some((255, 5.0)), Some((0, 1.0)), None]);
        assert_eq!(chain(bare.state.set_by.states)[0], None);
    }

    /// A colour in a space the resources do not resolve is what the stream
    /// says it is, though the state here holds none: a reader that has the
    /// space paints with it. An `sc` with nothing to set sets nothing.
    #[test]
    fn a_colour_nothing_resolves_is_still_the_one_set() {
        let read = read(b"/Gone cs 0.25 sc sc 0 0 1 1 re f /Pattern CS /P1 SCN 0 0 1 1 re S");
        let spans = |by: ColourSetBy| {
            [by.space, by.colour].map(|index| {
                let operator = &read.page.operators[index.expect("set")];
                (operator.operator.clone(), operator.operands.len())
            })
        };
        let filled = &read.page.objects[0].state;
        assert_eq!(filled.graphics.fill_color, Rgb::BLACK);
        assert_eq!(
            spans(filled.set_by.fill),
            [(b"cs".to_vec(), 1), (b"sc".to_vec(), 1)]
        );
        let stroked = &read.page.objects[1].state;
        assert_eq!(stroked.graphics.stroke_pattern.as_deref(), Some(&b"P1"[..]));
        assert_eq!(
            spans(stroked.set_by.stroke),
            [(b"CS".to_vec(), 1), (b"SCN".to_vec(), 1)]
        );
    }

    /// What is counted is at least what is held (ruling 1): each constant
    /// covers the entry it stands for, on a target whose pointers are widest.
    #[test]
    fn the_costs_cover_what_is_kept() {
        use core::mem::size_of;
        let held = size_of::<Object>() + size_of::<Gap>() + size_of::<TextRun>();
        assert!(held <= OBJECT_BYTES, "a run and its gap are {held}");
        // Two counts beside the value an `Arc` shares.
        let held = size_of::<DrawnState>() + 2 * size_of::<usize>();
        assert!(held <= STATE_BYTES, "a state is {held}");
        assert_eq!(size_of::<PathSegment>(), SEGMENT_BYTES);
        assert!(size_of::<RunGlyph>() <= GLYPH_BYTES);
        for held in [
            size_of::<SetOperator>(),
            size_of::<Clip>(),
            size_of::<Scope>(),
            size_of::<TextObject>(),
        ] {
            assert!(held <= ENTRY_BYTES, "an entry is {held}");
        }
        for held in [
            size_of::<Token>(),
            size_of::<Between>(),
            size_of::<TextMove>(),
        ] {
            assert!(held <= ITEM_BYTES, "an item is {held}");
        }
        // A form is paid for as an object, its gap and one more of each.
        assert!(size_of::<StreamObjects>() <= OBJECT_BYTES);
    }

    /// A `gs` draws a soft mask under the CTM it runs at, so the operator that
    /// set a state keeps the matrix it ran under; and a `cm` the interpreter
    /// ignores moves nothing.
    #[test]
    fn matrices_compose_as_the_interpreter_composes_them() {
        let read = read(
            b"0.1 0 0 0.3 7 0 cm 3 0 0 0.7 0.1 0.2 cm /GS1 gs 1 0 0 1 5 5 cm 0 0 1 1 re f \
              1 0 cm 1e308 0 0 1e308 0 0 cm 1e308 0 0 1 0 0 cm 0 0 1 1 re f",
        );
        let [first, second] = read.page.objects.as_slice() else {
            panic!("two rectangles");
        };
        assert_eq!(first.state.matrix, first.state.graphics.ctm);
        let state = &read.page.operators[first.state.set_by.states.expect("a `gs`")];
        assert_eq!(
            Matrix::translate(5.0, 5.0).then(&state.matrix),
            first.state.matrix
        );
        assert_eq!(second.state.matrix, second.state.graphics.ctm);
        assert!(second.state.matrix.is_finite());
    }

    /// A clip is no object: it is what the objects after it are drawn under,
    /// innermost last, until a `Q` takes it back. A path that paints and clips
    /// is an object drawn before its own clip (8.5.4), and a text object that
    /// clips does so at its `ET` (9.3.6).
    #[test]
    fn a_clip_is_kept_beside_what_it_clips() {
        let content: &[u8] = b"0 0 9 9 re W n 0 0 1 1 re f q 1 1 7 7 re W* f 0 0 2 2 re f Q \
            BT /F1 9 Tf 7 Tr (a) Tj 0 0 3 3 re f ET 0 0 4 4 re f 5 5 re n";
        let read = read(content);
        let [first, painted, inner, _, in_text, last] = read.page.objects.as_slice() else {
            panic!("five paths and a run: {:?}", read.page.objects);
        };
        let around = |clip: Option<usize>| clip.and_then(|c| read.page.clips[c].around);
        let outermost = first.state.clip;
        assert!(outermost.is_some());
        assert_eq!(around(outermost), None);
        assert_eq!(painted.state.clip, outermost, "drawn before its own clip");
        assert_eq!(path(painted).clip, Some(true), "by the even-odd rule");
        assert_eq!(path(painted).operators.marks.len(), 1);
        assert_eq!(around(inner.state.clip), outermost);
        assert_eq!(in_text.state.clip, outermost, "`Q` took the inner one back");
        let ClipSource::Text(text) = read.page.clips[last.state.clip.expect("a clip")].made_by
        else {
            panic!("the text's outlines");
        };
        assert!(read.page.texts[text].clips);
        let ClipSource::Path {
            segments, matrix, ..
        } = &read.page.clips[outermost.expect("a clip")].made_by
        else {
            panic!("a path");
        };
        assert_eq!((segments.len(), *matrix), (5, Matrix::IDENTITY));
    }

    /// The glyphs of a Type 3 font are procedures with no outlines, so a mode
    /// that clips does nothing to them (9.3.6): a text object of them clips
    /// nothing, and one that shows another font's as well clips by those. Nor
    /// does one with no font at all, which shows no glyph.
    #[test]
    fn a_type_3_run_clips_nothing() {
        let clips = |shown: &str| {
            let read = read(format!("BT 7 Tr {shown} ET 0 0 1 1 re f").as_bytes());
            let last = read.page.objects.last().expect("the rectangle");
            assert_eq!(read.page.texts[0].clips, last.state.clip.is_some());
            read.page.texts[0].clips
        };
        assert!(clips("/F1 9 Tf (a) Tj"));
        assert!(!clips("(a) Tj"));
        // One that paints, and one whose procedure shows a glyph of `/F1`.
        assert!(!clips("/T3 9 Tf (ps) Tj"));
        assert!(clips("/T3 9 Tf (p) Tj /F1 9 Tf (a) Tj /T3 9 Tf (p) Tj"));
    }

    /// Operators written inside a path are not the path's: its spans pass over
    /// them, and it says of each whether it only sets a parameter, which could
    /// as well be set before the path.
    #[test]
    fn operators_inside_a_path_are_not_the_paths() {
        let content: &[u8] = b"0 0 5 5 re 1 0 0 rg 6 6 m /Im Do 2 0 0 2 0 0 cm 7 7 l W 3 w f";
        let read = read(content);
        let [image, drawn] = read.page.objects.as_slice() else {
            panic!("the image, drawn first, and the path");
        };
        assert!(matches!(image.kind, ObjectKind::Image(_)));
        assert_eq!(operators(content, drawn), ["re", "m", "l", "W", "f"]);
        assert_eq!(drawn.spans().len(), 4);
        let between = |b: &Between| {
            let operator = operators_in(&content[b.span.clone()]);
            (operator, b.sets_state)
        };
        let path = path(drawn);
        let found: Vec<(String, bool)> = path.operators.between.iter().map(between).collect();
        let wanted = [("rg", true), ("Do", false), ("cm", false), ("w", true)];
        assert_eq!(found, wanted.map(|(o, sets)| (o.to_string(), sets)));
        // The state is the one it is painted with, whenever it was set.
        let state = &drawn.state.graphics;
        assert_eq!(state.fill_color, Rgb { r: 255, g: 0, b: 0 });
        assert_eq!(state.line_width, 3.0);
        assert_eq!(path.segments.len(), 7);
        assert!(read.page.gaps[1].in_path, "nothing better between the two");
        assert!(!read.page.gaps[2].in_path);
    }

    fn operators_in(bytes: &[u8]) -> String {
        let mut tokens = Tokenizer::new(bytes);
        let mut last = String::new();
        while let Some(token) = tokens.next_token() {
            if let Token::Operator(operator) = token {
                last = String::from_utf8_lossy(&operator).into_owned();
            }
        }
        last
    }

    /// What paints nothing is no object: a painting operator over no path, a
    /// path ended by `n`, a string that shows nothing, a `Do` with no name.
    #[test]
    fn what_paints_nothing_is_no_object() {
        for content in [
            b"f S B".as_slice(),
            b"0 0 1 1 re n",
            b"BT () Tj [-20] TJ [()] TJ Tj 4 Tj ET",
            b"Do sh 3 Do",
            b"1 g q Q % f",
            b"",
        ] {
            let read = read(content);
            assert_eq!(read.drawn, 0, "{}", String::from_utf8_lossy(content));
            assert_eq!(read.page.gaps.len(), 1);
        }
    }

    /// The gap between two objects is the least enclosed boundary between
    /// them, and the first of equals: outside the text object, the
    /// marked-content scope and the `q`s one of them stands in.
    #[test]
    fn a_gap_is_the_least_enclosed_boundary() {
        let content: &[u8] = b"q /P BMC 0 0 1 1 re f EMC /P BMC BT (a) Tj (b) Tj ET EMC Q 5 w \
            0 0 2 2 re f 1 1 1 rg";
        let read = read(content);
        let after = |needle: &[u8]| {
            let at = content.windows(needle.len()).position(|w| w == needle);
            at.expect("written") + needle.len()
        };
        let gaps: Vec<usize> = read.page.gaps.iter().map(|gap| gap.at).collect();
        assert_eq!(
            gaps,
            [
                0,
                after(b"f EMC"),
                after(b"(a) Tj"),
                after(b"EMC Q"),
                after(b"2 2 re f")
            ]
        );
        assert_eq!(read.page.gaps[1].saves, 1);
        let saves: Vec<usize> = read.page.objects.iter().map(|o| o.saves).collect();
        assert_eq!(saves, [1, 1, 1, 0]);
        assert_eq!(read.page.gaps[1].scope, None);
        let within = read.page.gaps[2].inside.expect("nothing outside `BT`");
        assert_eq!(within.object, Some(0));
        assert_eq!(read.page.gaps[2].scope, Some(1));
        let scopes: Vec<usize> = read.page.gaps.iter().map(|gap| gap.scopes).collect();
        assert_eq!(scopes, [0, 0, 1, 0, 0]);
        // The width set before the last rectangle is past its gap, and what is
        // set after the last object is past the last.
        assert_eq!(read.page.gaps[3].state.graphics.line_width, 1.0);
        assert_eq!(read.page.objects[3].state.graphics.line_width, 5.0);
        assert_eq!(read.page.gaps[4].state.graphics.line_width, 5.0);
        assert_eq!(read.page.gaps[4].state.graphics.fill_color, Rgb::BLACK);
    }

    /// A form's objects are its own, in its own frame under the state at its
    /// `Do`, at each placement; a form in a form is read the same way; and one
    /// that draws itself is passed over the second time and says so.
    #[test]
    fn a_forms_objects_are_read_at_each_placement() {
        let read = read(b"2 0 0 2 0 0 cm 3 w /Outer Do 1 0 0 rg /Outer Do /Self Do");
        let [first, second, itself] = read.page.objects.as_slice() else {
            panic!("three forms");
        };
        assert_eq!(read.drawn, 3 + 2 * 5 + 2);
        for (outer, colour) in [(first, Rgb::BLACK), (second, Rgb { r: 255, g: 0, b: 0 })] {
            let outer = inside(outer);
            assert_eq!(outer.stream, 9);
            // The form's `/Matrix`, then the page's.
            let frame = Matrix::translate(100.0, 0.0).then(&Matrix::scale(2.0, 2.0));
            assert_eq!(outer.frame, frame);
            assert_eq!(outer.objects.len(), 3);
            assert!(outer.bbox.is_some());
            let own = &outer.objects[1].state;
            assert_eq!(own.matrix, Matrix::IDENTITY);
            assert_eq!(own.graphics.fill_color, colour, "inherited at the `Do`");
            assert_eq!(own.graphics.line_width, 3.0);
            assert_eq!(own.set_by, SetBy::default(), "which nothing in it set");
            for nested in [&outer.objects[0], &outer.objects[2]] {
                let nested = inside(nested);
                assert_eq!(nested.stream, 7);
                let filled = &nested.objects[0].state;
                assert_eq!(filled.matrix, Matrix::scale(2.0, 2.0));
                assert_eq!(filled.matrix.then(&nested.frame), filled.graphics.ctm);
                assert!(filled.set_by.fill.space.is_some());
            }
        }
        let itself = inside(itself);
        assert_eq!(itself.objects.len(), 2);
        assert!(
            matches!(
                &itself.objects[0].kind,
                ObjectKind::Form(FormObject { content: None, .. })
            ),
            "8.10: it is not run inside itself"
        );
    }

    /// What a form leaves open is the form's: its `q`, its scope and its state
    /// end with it; and a `W` no path took is left for the page's next, which
    /// the form says.
    #[test]
    fn what_a_form_leaves_open_ends_with_it() {
        let read = read(b"/Open Do 0 0 5 5 re f 0 0 6 6 re f");
        let [open, clipping, after] = read.page.objects.as_slice() else {
            panic!("the form and two rectangles");
        };
        let ObjectKind::Form(form) = &open.kind else {
            panic!("a form");
        };
        assert!(form.leaves_clip);
        assert_eq!(inside(open).scopes.len(), 1);
        assert!(inside(open).scopes[0].end.is_none());
        assert_eq!(clipping.state.graphics.line_width, 1.0);
        assert_eq!(clipping.scope, None);
        assert_eq!(path(clipping).clip, Some(false), "the form's `W` took it");
        assert!(path(clipping).operators.marks.is_empty(), "it wrote none");
        assert!(after.state.clip.is_some());
    }

    /// A `W` waits for the next painting operator, whichever stream runs it and
    /// however many forms are drawn before it: each gap until then says a path
    /// is waited for, each form drawn there says so and whether it still does
    /// after it, and one that begins inside a path says so too.
    #[test]
    fn what_waits_for_a_path_is_said_until_it_comes() {
        let waits = |content: &[u8]| -> (Vec<bool>, Vec<Option<(bool, bool)>>) {
            let read = read(content);
            let forms = read.page.objects.iter().map(|object| match &object.kind {
                ObjectKind::Form(form) => Some((form.in_path, form.leaves_clip)),
                _ => None,
            });
            let forms = forms.collect();
            (
                read.page.gaps.iter().map(|gap| gap.in_path).collect(),
                forms,
            )
        };
        // `/Placed` paints no path, and the first of `/Fm`'s takes it.
        assert_eq!(
            waits(b"/Open Do /Placed Do /Im Do /Fm Do /Fm Do"),
            (
                vec![false, true, true, true, false, false],
                vec![
                    Some((false, true)),
                    Some((true, true)),
                    None,
                    Some((true, false)),
                    Some((false, false)),
                ]
            )
        );
        let taken = read(b"/Open Do /Fm Do");
        let taken = inside(&taken.page.objects[1]);
        assert_eq!(path(&taken.objects[0]).clip, Some(false));
        assert!(taken.gaps[0].in_path && !taken.gaps[1].in_path);
        // One in the middle of a path, whose `W` has been written or has not.
        for content in [&b"0 0 m W /Fm Do 1 1 l S"[..], b"0 0 m /Fm Do 1 1 l W S"] {
            let (gaps, forms) = waits(content);
            assert_eq!(gaps, [false, true, false]);
            assert_eq!(forms, [Some((true, false)), None]);
        }
    }

    /// A Type 3 glyph's procedure draws the run that shows it: neither its
    /// paints nor a form it draws are objects, and what it shows as text is
    /// the run's text and no glyph of the run's font.
    #[test]
    fn a_glyph_procedure_draws_no_objects() {
        let read = read(b"BT /T3 10 Tf (ps) Tj ET 0 0 1 1 re f");
        let [shown, _] = read.page.objects.as_slice() else {
            panic!("the run and the rectangle: {:?}", read.page.objects);
        };
        let shown = run(shown);
        assert_eq!(shown.text, "ps");
        let codes: Vec<u32> = shown.glyphs.iter().map(|glyph| glyph.code).collect();
        assert_eq!(codes, [u32::from(b'p')], "the other's text stood for it");
        assert_eq!(read.drawn, 2);
        assert_eq!(shown.after.text, Matrix::translate(10.0, 0.0));
    }

    /// Marked-content scopes nest, each with its tag and its brackets, and an
    /// object knows the innermost it stands in.
    #[test]
    fn objects_stand_in_their_marked_content() {
        let content: &[u8] = b"/P <</MCID 4>> BDC 0 0 1 1 re f /Span BMC 0 0 2 2 re f EMC \
            0 0 3 3 re f EMC EMC 0 0 4 4 re f /Q /MC0 BDC";
        let read = read(content);
        let scopes: Vec<Option<usize>> = read.page.objects.iter().map(|o| o.scope).collect();
        assert_eq!(scopes, [Some(0), Some(1), Some(0), None]);
        let [paragraph, span, open] = read.page.scopes.as_slice() else {
            panic!("three scopes");
        };
        assert_eq!(paragraph.tag, b"P");
        assert_eq!(paragraph.props.as_ref().and_then(|p| p.mcid), Some(4));
        assert_eq!((paragraph.around, span.around), (None, Some(0)));
        assert_eq!(operators_in(&content[paragraph.begin.clone()]), "BDC");
        let ended = span.end.clone().expect("it ends");
        assert_eq!(operators_in(&content[ended]), "EMC");
        assert!(open.end.is_none());
        // Its property list by name, and neither one written out nor a tag.
        assert_eq!(open.named.as_deref(), Some(&b"MC0"[..]));
        assert_eq!((&paragraph.named, &span.named), (&None, &None));
    }

    /// An inline image says whether the stream ends inside it, its samples
    /// taking in whatever is written after them.
    #[test]
    fn an_inline_image_says_whether_it_ends() {
        let ends = |content: &[u8]| -> Vec<bool> {
            let read = read(content);
            let ended = |object: &Object| match object.kind {
                ObjectKind::InlineImage { ended, .. } => ended,
                _ => panic!("an inline image"),
            };
            read.page.objects.iter().map(ended).collect()
        };
        let whole = b"BI /W 1 /H 1 /BPC 8 /CS /G ID x EI";
        assert_eq!(ends(whole), [true]);
        assert_eq!(
            ends(&[whole, &b" "[..], &whole[..33]].concat()),
            [true, false]
        );
    }

    /// 8.5.2.1 has a path begin with `m` or `re`. One that begins with `v`
    /// takes the current point the path before left, which says so, whichever
    /// stream left it and whichever reads it; one that begins with `l` takes
    /// nothing.
    #[test]
    fn a_path_that_leans_on_the_one_before_is_said() {
        let leaned = |content: &[u8]| -> Vec<(bool, bool)> {
            read(content)
                .page
                .objects
                .iter()
                .map(|object| match &object.kind {
                    ObjectKind::Path(path) => (path.operators.leans, object.read_later),
                    _ => (false, object.read_later),
                })
                .collect()
        };
        assert_eq!(
            leaned(b"1 1 m 2 2 l S 3 3 4 4 v S 5 5 m 6 6 l S"),
            [(false, true), (true, false), (false, false)]
        );
        assert_eq!(
            leaned(b"1 1 m 2 2 l S 3 3 l 4 4 5 5 v S"),
            [(false, false), (false, false)],
            "`l` sets the point `v` reads"
        );
        // `h` goes back to a start this path never set.
        assert_eq!(
            leaned(b"1 1 5 5 re f 3 3 l h 4 4 5 5 v S"),
            [(false, true), (true, false)]
        );
        // A path that draws nothing left it, which nobody can take away.
        assert_eq!(
            leaned(b"1 1 5 5 re f 9 9 m n 4 4 5 5 v S"),
            [(false, false), (true, false)]
        );
        // Out of a form, and into one.
        assert_eq!(
            leaned(b"0 0 1 1 re f /Fm Do 4 4 5 5 v S"),
            [(false, false), (false, true), (true, false)]
        );
        // Out of forms inside one another it is said of each, and of what the
        // innermost drew last.
        let nested = read(b"/Outer Do 4 4 5 5 v S").page.objects;
        let outer = &inside(&nested[0]).objects;
        let said: Vec<bool> = outer.iter().map(|object| object.read_later).collect();
        assert_eq!(said, [false, false, true]);
        let innermost = |form: &Object| inside(form).objects[0].read_later;
        assert_eq!([&outer[0], &outer[2]].map(innermost), [false, true]);
        let lean = b"0 0 1 1 re f /Lean Do 4 4 5 5 v S /Fm Do";
        assert_eq!(
            leaned(lean),
            [(false, true), (false, true), (true, false), (false, false)]
        );
        let forms = read(lean).page.objects.into_iter();
        let leans = forms.filter_map(|object| match object.kind {
            ObjectKind::Form(form) => Some(form.leans),
            _ => None,
        });
        assert_eq!(
            leans.collect::<Vec<_>>(),
            [true, false],
            "and the form says so"
        );
        // A glyph procedure's paths leave one too.
        assert_eq!(
            leaned(b"BT /T3 1 Tf (p) Tj ET 4 4 5 5 v S"),
            [(false, true), (true, false)]
        );
    }

    /// **Past the cap an object is counted and not kept** ([`MAX_OBJECT_BYTES`],
    /// ruling 1), and neither is any after it, so what is kept is the first of
    /// the page; its last gap is still the end of the page, under the state
    /// and the clip there.
    #[test]
    fn a_stream_past_the_cap_is_counted_and_not_kept() {
        let mut content = Vec::new();
        for at in 0..50 {
            content.extend_from_slice(format!("{at} 0 1 1 re f\n").as_bytes());
        }
        content.extend_from_slice(b"/Fm Do 0 0 7 7 re W n 4 w BT (a) Tj ET /P BMC 0 0 1 1 re f");
        let whole = read(&content);
        assert_eq!((whole.drawn, whole.kept), (54, 54));

        // Ten rectangles under one state: five segments and a row a span each.
        let each = OBJECT_BYTES + 5 * SEGMENT_BYTES + 24;
        let cut = read_keeping(&content, STATE_BYTES + 10 * each + each / 2);
        assert_eq!((cut.drawn, cut.kept), (54, 10));
        assert_eq!(cut.page.objects, whole.page.objects[..10]);
        let end = cut.page.gaps.last().expect("the end of the page");
        let at_end = whole.page.gaps.last().expect("the end of the page");
        assert_eq!(end.at, at_end.at);
        assert_eq!(end.state.graphics, at_end.state.graphics);
        assert!(matches!(
            cut.page.clips[end.state.clip.expect("a clip")].made_by,
            ClipSource::Unkept
        ));
        // A scope that did not fit is still one it stands in.
        assert_eq!((end.scope, end.scopes), (None, 1));
        assert_eq!((at_end.scope, at_end.scopes), (Some(0), 1));

        // A form the cap falls inside keeps what fits of it.
        let mut content = b"/Outer Do ".repeat(3);
        content.extend_from_slice(b"0 0 1 1 re f");
        let whole = read(&content);
        assert_eq!(whole.drawn, 3 * 6 + 1);
        let cut = read_keeping(&content, 14 * (OBJECT_BYTES + STATE_BYTES));
        assert_eq!(cut.drawn, whole.drawn);
        assert!(cut.kept < whole.kept);
        assert!(cut.page.objects.len() < 4);
        assert!(read_keeping(&content, 0).page.objects.is_empty());

        // The cap is a ceiling: asking for more keeps no more.
        let device = ObjectDevice::keeping(usize::MAX);
        assert_eq!(device.budget.left, MAX_OBJECT_BYTES);
    }

    /// A page past the cap itself, not one a test lowered: a form drawn often
    /// enough asks for more than [`MAX_OBJECT_BYTES`], and is counted.
    #[test]
    fn a_form_drawn_often_enough_reaches_the_cap() {
        struct Dense;
        impl FontSource for Dense {
            fn decode(&self, _: &[u8], _: &[u8]) -> Vec<(u32, String, f64)> {
                Vec::new()
            }
            fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
                (0.0, 880.0, -1000.0)
            }
            fn form(&self, name: &[u8]) -> Option<Form> {
                (name == b"Fm").then(|| Form {
                    content: b"0 0 1 1 re f ".repeat(500),
                    matrix: Matrix::IDENTITY,
                    bbox: None,
                    group: None,
                    stream: 5,
                })
            }
        }
        let content = b"/Fm Do ".repeat(300);
        let mut device = ObjectDevice::new();
        interpret(&content, Matrix::IDENTITY, &mut device, &Dense);
        let read = device.finish();
        assert_eq!(read.drawn, 300 * 501);
        assert!(read.kept < read.drawn, "the cap was passed");
        holds(&read.page, content.len());
    }

    /// Fragments that make streams of this module's own business: every kind
    /// of operator, whole and damaged.
    fn fragment() -> impl Strategy<Value = &'static [u8]> {
        proptest::sample::select(vec![
            b"q ".as_slice(),
            b"Q ",
            b"BT ",
            b"ET ",
            b"0 0 5 5 re ",
            b"1 1 m ",
            b"2 2 l ",
            b"3 3 4 4 v ",
            b"h ",
            b"W ",
            b"W* n ",
            b"f ",
            b"B* ",
            b"n ",
            b"(ab) Tj ",
            b"[(a) -9 (b)] TJ ",
            b"(c) ' ",
            b"1 2 (d) \" ",
            b"4 5 Td ",
            b"1 TD ",
            b"T* ",
            b"1 0 0 1 3 3 Tm ",
            b"/F1 9 Tf ",
            b"/T3 1 Tf ",
            b"(sp) Tj ",
            b"7 Tr ",
            b"/Im Do ",
            b"/Fm Do ",
            b"/Outer Do ",
            b"/Open Do ",
            b"/Lean Do ",
            b"/Self Do ",
            b"/Gp Do ",
            b"/Sh sh ",
            b"/GS1 gs ",
            b"0.5 g ",
            b"/Cs1 cs 0.2 sc ",
            b"3 w ",
            b"[1 2] 0 d ",
            b"2 0 0 2 1 1 cm ",
            b"0 0 0 0 0 0 cm ",
            b"/P BMC ",
            b"/P <</MCID 1>> BDC ",
            b"EMC ",
            b"BI /W 1 ID x EI ",
            b"BI ID ",
            b"% c\n",
            b"(",
            b"5 ",
            b"{ ",
        ])
    }

    proptest! {
        /// Any stream at all is read, under the cap or past it, and its
        /// reading is one [`holds`] describes.
        #[test]
        fn any_stream_reads_into_objects(
            fragments in proptest::collection::vec(fragment(), 0..40),
            bytes in 0usize..40_000,
        ) {
            let content = fragments.concat();
            let read = read_keeping(&content, bytes);
            let whole = read_keeping(&content, MAX_OBJECT_BYTES);
            prop_assert_eq!(read.drawn, whole.drawn, "the cap changes no count");
            prop_assert!(read.kept <= read.drawn);
        }

        #[test]
        fn arbitrary_bytes_read_without_panicking(
            content in proptest::collection::vec(any::<u8>(), 0..400),
        ) {
            let _ = read_keeping(&content, MAX_OBJECT_BYTES);
        }
    }
}
