//! A filter over everything a page draws: its own content, and each stream that
//! draws a part of it, run where it is drawn (`docs/design/page-objects.md`, "The
//! filter").
//!
//! [`Pass::filter_page`] and [`Pass::filter_stream`] run a filter over a stream on
//! its own. But a form takes the graphics state of what draws it (8.10.1), and so
//! does the group of a soft mask (11.6.5.2): what a filter makes of an operator
//! there may turn on the font, the colour or the transformation matrix in force
//! at the `Do`. A [`DrawnFilter`] is handed the operators of a stream in the state
//! it is drawn in, each time it is drawn. Where they come to different things the
//! object holds the first, and each other is a copy of its own, which what draws
//! the stream there is made to name.
//!
//! The procedure of a Type 3 glyph (9.6.5) is run so too for a filter that asks for
//! it, to be drawn by what shows the glyph: no text shows what it comes to. For one
//! that is to reach everything ([`DrawnFilter::reaches_all`]) it runs by itself, and
//! text goes on showing the glyph.
//!
//! What the names of a stream stand for in its resources a filter has at hand
//! ([`Objects`]), and may have them name something else, or an object that is no content
//! be something else where it is drawn.
//!
//! One stream can be run alone too, a procedure in the state that some text shows its glyph
//! in, and be written by who has it run ([`ByThemselves`]).

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use tinker_pdf_content::filter::Edits;
use tinker_pdf_content::splice::{self, splice, Replacement, MAX_REPLACED_BYTES};
use tinker_pdf_content::{
    interpret_from, is_colour_operator, write_operation, Device, DeviceDefaults, FontSource, Glyph,
    GraphicsState, Group, ImageRef, MaskGroup, Matrix, NestedSpending, Operation, PathSegment,
    Token, MAX_SAVED_STATES,
};
use tinker_pdf_cos::pages::{self as cos_pages, Contents};
use tinker_pdf_cos::{
    CosDocument, Dict, EditCheckpoint, Name, ObjRef, Object, Resolve, StreamData,
};
use tinker_pdf_crypto::sha2::sha256;

use super::borrowers::{Borrowers, Lent, ShownAs, What};
use super::bounds::{corners, Bounds};
use super::glyphs::{points_of, Flat, Procedure};
use super::marks::{Marks, Through};
use super::objects::{Another, Objects};
use super::{contents_of, FilterError, PageWritten, Pass};
use crate::drawers::{Drawers, Way};
use crate::fonts::Faces;
use crate::nested::{Nested, Reached, ShownFont};
use crate::page_objects::scope::{spelled, Resources, Scope};
use crate::page_objects::write::PartsWritten;
use crate::page_objects::Applied;
use crate::redact::{plain_stream_dict, show_instead};
use crate::resources::{type3_procedures, Operation as Reading, PageResources};
use crate::DocumentEditor;

/// The most a run over a document may write, in bytes, all its streams together: what a
/// [`Pass`] filters, and what a rewriting makes of everything the document draws.
///
/// One stream may write [`MAX_REPLACED_BYTES`] more than it held, and nothing bounds
/// how many there are but the size of the file: a page is seventy bytes of it where
/// it names the content of another, and is written for itself where its resources
/// are others, or what it draws before that is. Each stream that changes counts whole, and
/// the resources that change with it. A page that would pass this stays as it was with all
/// it draws, and so does a stream that runs by itself; what comes after is written where it
/// fits. The copies of what it draws that keep it so may be as much again.
///
/// | | Bytes written |
/// | --- | --- |
/// | The most any fixture in this repository writes | 29 239 |
/// | A 200-page comic, whose pages show an image and no text | 0 |
/// | A dense 200-page fixed document, 2 000 elements a page, each a glyph drawn as its outline | 256 000 000 |
/// | A 300-page reflowable book, 2 500 glyphs a page, each drawn as its outline | 480 000 000 |
/// | **This cap** | **1 GiB** |
///
/// A glyph's outline is twenty segments, most of them curves of three points, and
/// an operator that places it: 640 bytes. The fixtures' figure is two pages of small
/// squares, each cut to a box of its own; the tests that fire the cap lower it. What is no
/// content, the samples of an image say, is not among it: the filter that has it be
/// something else bounds that.
///
/// Whether all of a document can be written anew in one run, or its pages a part at a time:
///
/// ```
/// use tinker_pdf::content_filter::MAX_DRAWN_BYTES;
///
/// let runs = |content: usize| content.div_ceil(MAX_DRAWN_BYTES);
/// assert_eq!((runs(200 << 20), runs(2 << 30)), (1, 2));
/// ```
pub const MAX_DRAWN_BYTES: usize = 16 * MAX_REPLACED_BYTES;

/// How many saves may be open where one more is written: Annex C, and PDF/A with it,
/// let 28 be.
pub(crate) const MAX_OPEN_SAVES: usize = 27;

/// What rewrites everything that is drawn, a stream at a time and each stream an
/// operator at a time.
///
/// A page, and each stream that runs by itself, is rewritten with all it draws or
/// not at all: past what may be written, or run, it stays as it was. It may be run
/// again from its beginning, and what was held of it is then let go of: what a
/// filter gathers is to be told of a stream only when that has ended which nothing
/// draws.
pub(crate) trait DrawnFilter {
    /// What it holds of one stream while that runs.
    type Held;

    /// A stream is about to run: `around`, where there is one, is the stream whose
    /// operator at hand draws it.
    fn begin(&mut self, how: How, around: Option<&mut Running<Self::Held>>) -> Self::Held;

    /// `operation` is about to run, with `state` the graphics state before it: the
    /// edits of the stream are at it, and stay there until it has run. What is to
    /// stand after an operator that draws a stream is written once it has. `objects` has
    /// what the names of the stream stand for.
    fn operation(
        &mut self,
        at: &mut Running<Self::Held>,
        operation: &Operation<'_>,
        state: &GraphicsState,
        objects: &mut Objects<'_>,
    );

    /// The operator at hand draws `drawn`.
    fn draws(&mut self, at: &mut Running<Self::Held>, drawn: Drawn<'_>);

    /// Whether the procedure of a glyph that the operator at hand shows is run through
    /// this too, and handed to [`DrawnFilter::flattened`]. Otherwise it stays as it is.
    fn enters(&self, at: &Running<Self::Held>) -> bool {
        let _ = at;
        false
    }

    /// The operator at hand has run, with everything it draws; where `passed_over`
    /// it asks for a form that was not run, past what the interpreter runs.
    fn ran(&mut self, at: &mut Running<Self::Held>, passed_over: bool);

    /// Whether a root is to stay as it was with all it draws, whatever was said of
    /// their operators: `held` is what was held of it once it has run. Where it
    /// `repeats`, a stream in it draws itself, which is drawn once (8.10), and
    /// something is drawn by another stream than drew it: a glyph that stays, whose
    /// procedure is not rewritten, may draw the first once more there.
    fn declines(&self, held: &mut Self::Held, repeats: bool) -> bool {
        let _ = (held, repeats);
        false
    }

    /// The stream has ended, and `came_to` is what came of it.
    fn ended(
        &mut self,
        held: Self::Held,
        came_to: CameTo,
        around: Option<&mut Running<Self::Held>>,
    );

    /// A root stays as it was, and with it `objects`, which it draws and which are no
    /// content.
    fn stays(&mut self, objects: &[ObjRef]) {
        let _ = objects;
    }

    /// Whether glyphs stay, of all that were told, whose procedures draw what they drew:
    /// the forms and masks they draw by are not for anything else to be then.
    fn keeps_glyphs(&self) -> bool {
        true
    }

    /// Whether everything is to come out rewritten that a page draws, whatever draws it:
    /// the procedures of Type 3 fonts are run too, each by itself and for each font it is
    /// of; and what runs by itself and brings no resources is run over those of what names
    /// it, for each meaning that its names have there.
    fn reaches_all(&self) -> bool {
        false
    }

    /// Whether what runs by itself stays as it is, a pattern's cell and an appearance: one
    /// that brings no resources is run once then, whatever its names mean on each page.
    fn leaves_alone(&self) -> bool {
        false
    }

    /// Whether a pattern's cell that brings no resources is run over those of what paints
    /// with it. Its names stand for nothing otherwise.
    fn lends_to_cells(&self) -> bool {
        self.reaches_all()
    }

    /// The procedure of a glyph has ended that the operator at hand of `around` shows:
    /// `flat` draws there what it drew.
    fn flattened(&mut self, held: Self::Held, flat: Flat, around: &mut Running<Self::Held>) {
        let _ = (held, flat, around);
    }

    /// `operation` is about to run, which is of no stream that runs through this: it is of
    /// the procedure of a glyph that the operator at hand shows, or of what that draws. A
    /// clip that waits for a path to end (8.5.4) and the current point go on into those, and
    /// come out of them.
    fn passes(&mut self, at: &mut Running<Self::Held>, operation: &Operation<'_>) {
        let _ = (at, operation);
    }

    /// The content of another page is about to run: `page` is what is read of it, where it is.
    fn page(&mut self, page: Option<&cos_pages::Page>) {
        let _ = page;
    }

    /// Whether [`DrawnFilter::marks`] is told anything.
    fn reads_marks(&self) -> bool {
        false
    }

    /// The operator at hand paints something, or shows a glyph that paints nothing. What the
    /// procedure of a glyph paints is told of the text that shows it, where it is not run
    /// through this too.
    fn marks(&mut self, at: &mut Running<Self::Held>, mark: &Mark<'_>) {
        let _ = (at, mark);
    }

    /// Whether a form that has ended is to go with the operator that draws it: nothing is
    /// left in it.
    fn goes(&self, held: &Self::Held) -> bool {
        let _ = held;
        false
    }
}

/// How a stream comes to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum How {
    /// As the content of a page.
    Page,
    /// By itself, in the state a page's content begins in: the cell of a tiling
    /// pattern (8.7.3.1) and an annotation's appearance (12.5.5); and a form or a
    /// mask's group that is named and was drawn nowhere.
    Alone,
    /// So too, as the procedure of a Type 3 glyph that text goes on showing.
    Procedure,
    /// As the form of a `Do` (8.10.1).
    Form,
    /// As the group of the soft mask a `gs` sets (11.6.5.2).
    Mask,
    /// As the procedure of a Type 3 glyph (9.6.5) where that is shown.
    Glyph,
}

/// What an operator draws.
pub(crate) enum Drawn<'a> {
    /// A glyph of a font with a program, in the state it is shown in: the matrix
    /// takes it from its em square to the space of the stream
    /// ([`Device::place_glyph`]).
    Glyph(&'a Glyph, Matrix, &'a GraphicsState),
    /// A glyph of a Type 3 font (9.6.5) whose procedure, and what that draws, is left
    /// as it is: the filter enters none, or it is not run, past what the interpreter
    /// runs.
    Procedure,
    /// One that draws nothing, for its procedure runs already and shows itself.
    Nothing,
}

/// Something that is painted, or a glyph that is shown and paints nothing.
pub(crate) struct Mark<'a> {
    pub(crate) what: Marked,
    /// Its box in the space of the root, the default user space of a page, as far as the
    /// clips in force let it show. No pixel is painted outside that by a render at 72 dots
    /// to the inch, or finer, which draws a line of less than a pixel as wide as one.
    pub(crate) bounds: Bounds,
    /// Whether they do: where they let nothing of it through that is all of its box.
    pub(crate) shows: bool,
    pub(crate) state: &'a GraphicsState,
}

/// How something is painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Marked {
    /// A path is filled, or stroked.
    Filled,
    Stroked,
    /// A glyph is drawn as its rendering mode has it.
    Glyph,
    /// One has been drawn by its procedure (9.6.5), whose paints are told each by itself.
    Procedure,
    Image,
    Shading,
}

/// What came of a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CameTo {
    /// What this page or this stream is, wherever it is that.
    This(ObjRef),
    /// Nothing: this page, or this stream that runs by itself, stays as it was
    /// with all it draws, for the filter declines it, more would be written than may
    /// be, or not all of that would be run.
    Refused(ObjRef),
    /// Nothing: of this page or this stream there is something that does not
    /// decode.
    Unread(ObjRef),
}

/// A stream that is running.
pub(crate) struct Running<H> {
    pub(crate) held: H,
    pub(crate) edits: Edits,
    /// What its names stand for.
    pub(crate) names: Arc<PageResources>,
    how: How,
    /// The object it is, once its first operator is reported, and its bytes as
    /// far as they were: of one that another draws.
    stream: Option<ObjRef>,
    content: Vec<u8>,
    /// What is added to the resources its names stand in: its own where it brings
    /// some, and otherwise those of what draws it.
    pub(super) scope: SharedScope,
    brings: bool,
    begun: bool,
    /// Whether it is clipped to a box of its own (8.10.1), and what is let through where
    /// the operator at hand stands.
    is_boxed: bool,
    through: Through,
    /// The name the operator at hand draws a form or sets a state by.
    drawn: Vec<u8>,
    /// How that operator may run a stream, where it has run none.
    waits: Option<How>,
    /// Whether the filter was handed it.
    is_told: bool,
    /// How many saves were open where the stream began, how many are in it, and how
    /// many were at most.
    begun_saves: usize,
    saves: usize,
    most_saves: usize,
    /// The objects it draws as it comes out.
    pub(super) draws: Vec<ObjRef>,
    /// Of a glyph's procedure, what it is to the stream that shows it.
    procedure: Option<Procedure>,
    /// Whether it gives a shape alone, whose colour is that of the text (9.6.5): a
    /// procedure since its `d1`, and all it draws.
    is_shape: bool,
}

/// What a stream comes to in one drawing.
pub(super) struct Made {
    /// Its bytes, and its resources where something is added to them.
    data: Vec<u8>,
    resources: Option<Dict>,
    /// Whether either is another than it was.
    is_changed: bool,
    /// What is added to the resources, spelled.
    added: Vec<u8>,
}

/// What tells what an object comes to from the rest; `None` is what it was.
pub(super) type Key = Option<[u8; 32]>;

impl Made {
    /// `content` with what `with` puts in it, its names in `scope` where it brings
    /// one; `None` where that is refused.
    fn of(
        editor: &DocumentEditor,
        content: Vec<u8>,
        with: &[Replacement],
        scope: Option<&Scope>,
    ) -> Option<Made> {
        let data = match splice(&content, with).ok()? {
            Cow::Owned(data) => Some(data),
            Cow::Borrowed(_) => None,
        };
        // What it draws may name something new in its scope where it does not
        // change itself.
        let resources = scope.and_then(|scope| scope.changed(editor));
        Some(Made {
            is_changed: data.is_some() || resources.is_some(),
            data: data.unwrap_or(content),
            resources,
            added: scope.map(Scope::what_is_added).unwrap_or_default(),
        })
    }

    /// How many bytes are written of it.
    fn bytes(&self) -> usize {
        let resources = self.resources.as_ref();
        self.data.len() + resources.map_or(0, |resources| spelled(resources).len())
    }

    fn key(&self) -> Key {
        self.is_changed.then(|| {
            let mut spelled = (self.added.len() as u64).to_le_bytes().to_vec();
            spelled.extend_from_slice(&self.added);
            spelled.extend_from_slice(&self.data);
            sha256(&spelled)
        })
    }
}

/// What each stream came to, wherever it was drawn so far.
pub(super) struct Versions {
    /// By the stream and by what it came to, the object that is that. One that is no
    /// content is there by what that turned on too ([`Objects::another`]).
    pub(super) made: HashMap<u32, HashMap<Key, ObjRef>>,
    /// What each Type 3 font came to that is written into the resources that name it, by
    /// what it was, spelled.
    fonts: HashMap<Vec<u8>, Dict>,
    /// The cells that stand for others wherever those are named ([`ByThemselves::stands_for`]).
    cells: HashMap<ObjRef, ObjRef>,
    /// The forms made of glyphs' procedures and the resources they share, and what else is
    /// made of nothing that was there, by what each is.
    pub(super) flat: HashMap<[u8; 32], ObjRef>,
    /// What runs by itself and brings no resources, by the object it is where it is named.
    borrowers: Borrowers,
    /// What the names of each stream, and of each font, stand for as it begins that brings
    /// resources and is drawn.
    scopes: HashMap<u64, Scope>,
    /// The streams that run by themselves, which is what their objects hold.
    alone: HashSet<u32>,
    pub(super) others: Option<Others>,
    /// What was settled and is not written, by the number of its object, and how much
    /// was settled in all.
    waiting: HashMap<u32, Settled>,
    settled: usize,
    /// How often some of it was let go of.
    pub(super) let_go: usize,
    /// How many bytes were settled, how many the roots before this one came to, and how
    /// many may be written in all.
    bytes: usize,
    roots: usize,
    most: usize,
    /// Whether the root that runs stays as it was ([`Versions::keeps`]).
    stays: bool,
    /// How many bytes there would have been where that was more than may be.
    past: Option<usize>,
}

/// What draws the streams that a pass runs beside what it writes.
pub(super) struct Others {
    /// `None` where each is drawn by something else.
    drawers: Option<Drawers>,
    /// The page a pass over one is over.
    page: Option<ObjRef>,
}

impl Others {
    /// Whether `stream` is to stay as it is, for something draws it that the pass does
    /// not write: another page, or the procedure of a glyph, which is what it is for
    /// any text that still shows it.
    fn draw(&mut self, stream: ObjRef) -> bool {
        let is_run = |way| way != Way::Glyph;
        let Some(drawers) = &mut self.drawers else {
            return true;
        };
        let is_drawn = match self.page {
            Some(page) => drawers.elsewhere(stream, page, is_run),
            None => drawers.beyond(stream, is_run),
        };
        is_drawn.unwrap_or(true)
    }
}

/// An object to be written once something that stands draws it.
struct Settled {
    /// Its place among all that were settled.
    at: usize,
    known: Known,
    to: ObjRef,
    /// `None` where the object is what it was.
    put: Option<Put>,
    /// What that draws in its turn.
    draws: Vec<ObjRef>,
}

/// What an object is known by.
pub(super) enum Known {
    /// The object it is what was made of.
    Made(ObjRef),
    /// Itself.
    Flat([u8; 32]),
}

/// What is put in an object.
pub(super) enum Put {
    /// What a stream comes to, beside what its dictionary states.
    Made(Made),
    /// A form, and the procedure it is made of where that is an object.
    Form(StreamData, Option<ObjRef>),
    Resources(Dict),
    /// A stream that is no content, and is made of nothing that was there.
    Stream(StreamData),
    /// The same of an object that is no stream.
    Object(Object),
    /// What one that is no content comes to.
    Another(Another),
}

impl Put {
    /// How many bytes are written of it that count.
    fn bytes(&self) -> usize {
        match self {
            Put::Made(made) => made.bytes(),
            Put::Form(form, _) => spelled(&form.dict).len() + form.data.len(),
            Put::Resources(resources) => spelled(resources).len(),
            Put::Stream(_) | Put::Object(_) | Put::Another(_) => 0,
        }
    }
}

/// A stream that is run for itself.
struct Root<'a> {
    /// The page whose content it is, or the stream it is.
    of: ObjRef,
    how: How,
    content: &'a [u8],
    /// Where each stream it is made of begins, but the first.
    joints: Vec<usize>,
    /// What the interpreter is told it is.
    identity: u64,
    names: Arc<PageResources>,
    /// What its names stand in as it begins.
    scope: Scope,
    /// The state it begins in.
    begins: GraphicsState,
}

/// What the names of a stream that runs by itself stand for ([`Root`]).
struct Named {
    how: How,
    names: Arc<PageResources>,
    scope: Scope,
}

/// A Type 3 font whose procedures are to run.
struct FontAt {
    dict: Dict,
    object: Option<ObjRef>,
    /// The object that is to be what comes of it; `None` of one that is written into the
    /// resources that name it.
    to: Option<ObjRef>,
    /// What the names of its procedures stand in.
    resources: Option<Dict>,
}

/// A root as it ran.
struct Ran<H> {
    held: H,
    /// The objects it draws as it comes out.
    draws: Vec<ObjRef>,
    /// Whether something that draws itself was drawn, and something as another stream.
    repeats: bool,
    /// What replaces what of it; `None` where that is refused.
    made: Option<Vec<Replacement>>,
    scope: SharedScope,
}

/// The scope of a stream, which is that of each stream it draws that brings no
/// resources.
pub(super) type SharedScope = Rc<RefCell<Scope>>;

impl Pass<'_> {
    /// Runs `filter` over everything the document draws, the faces text without a
    /// program is drawn in from `faces`: every page's content and what that draws,
    /// each tiling pattern's cell and each appearance, and each form that is named
    /// and drawn nowhere.
    pub(crate) fn filter_drawn<F: DrawnFilter>(
        self,
        faces: Option<&Arc<Faces>>,
        filter: &mut F,
    ) -> Result<Applied, FilterError> {
        self.filter_drawn_within(MAX_DRAWN_BYTES, faces, filter)
    }

    /// [`Pass::filter_drawn`], which may write `most` bytes.
    fn filter_drawn_within<F: DrawnFilter>(
        mut self,
        most: usize,
        faces: Option<&Arc<Faces>>,
        filter: &mut F,
    ) -> Result<Applied, FilterError> {
        self.most = most;
        let view = self.view()?;
        let before = self.editor.checkpoint();
        let mut applied = Applied::default();
        let mut nested = Nested::default();
        let (mut alone, mut named) = (Vec::new(), Vec::new());
        let mut has_glyphs = false;
        for page in self.editor.page_refs() {
            for reached in nested.reached(self.editor, page) {
                match reached.way {
                    Way::Cell | Way::Appearance => alone.push(reached),
                    Way::Invoked | Way::Masks => named.push(reached),
                    // Of the text that shows it.
                    Way::Glyph => has_glyphs = true,
                }
            }
        }
        let others = (has_glyphs && !filter.reaches_all()).then(|| Others {
            drawers: Some(Drawers::read(self.editor)),
            page: None,
        });
        let mut versions = Versions::new(&view, most, others);
        let pages = self.editor.page_refs();
        let (mut lent, copies) = versions.lend_appearances(self.editor, &pages, filter)?;
        let mut fonts = Vec::new();
        if filter.reaches_all() {
            let (shown, resources) = nested.fonts_and_resources();
            lent.extend(versions.lend(self.editor, &resources)?);
            // What a font names is met after it: the last names no other that is not run.
            for ShownFont { object, dict } in shown.into_iter().rev() {
                let own = Resolve::resolve_key(self.editor, &dict, Name::RESOURCES);
                let resources = own.as_dict().cloned();
                fonts.extend(resources.is_some().then_some(FontAt {
                    dict,
                    object,
                    to: object,
                    resources,
                }));
            }
        }
        let mut streams = Vec::new();
        for Lent {
            what,
            to,
            resources,
        } in lent
        {
            match what {
                What::Stream(stream) => streams.push((stream, to, resources)),
                What::Font(dict, object) => fonts.push(FontAt {
                    dict,
                    object,
                    to: Some(to),
                    resources: Some(resources),
                }),
            }
        }
        // Known before the first of them is run, which may draw another as a form.
        let apart = alone.iter().map(|reached| reached.stream.num);
        versions.alone = apart
            .chain(streams.iter().map(|(stream, ..)| stream.num))
            .collect();
        alone.retain(|reached| !versions.borrowers.has(reached.stream));
        for font in fonts {
            self.drawn_font(&view, font, faces, filter, &mut versions, &mut applied);
        }
        for lent in streams {
            self.drawn_lent(&view, lent, faces, filter, &mut versions, &mut applied);
        }
        self.show_copies(&copies, &mut applied);
        self.each_alone(&view, &alone, faces, filter, &mut versions, &mut applied);
        let pages = self.every_page(|pass, index, page| {
            let at = (&view, index, page);
            pass.drawn_page(at, faces, filter, &mut versions, &mut applied)
        });
        applied.written.extend(pages.written);
        for reached in named {
            let others = versions.others.as_mut();
            let is_let = match others.is_some_and(|others| others.draw(reached.stream)) {
                true => !filter.keeps_glyphs(),
                false => !versions.made.contains_key(&reached.stream.num),
            };
            if is_let {
                self.drawn_alone(&view, &reached, faces, filter, &mut versions, &mut applied);
            }
        }
        self.ended(applied, versions.past, &before)
    }

    /// What was `applied` in a run; or that it wrote more than may be, `past` that, where
    /// something would not draw what it drew then: the document is as it was `before`.
    fn ended(
        self,
        applied: Applied,
        past: Option<usize>,
        before: &EditCheckpoint,
    ) -> Result<Applied, FilterError> {
        let Some(bytes) = past else {
            return Ok(applied);
        };
        self.editor.restore(before);
        Err(FilterError::TooLarge { bytes })
    }

    /// Has the annotations of each page show the copies that were made of their appearances.
    fn show_copies(&mut self, copies: &[ShownAs], applied: &mut Applied) {
        for (page, copies) in copies {
            let shown = show_instead(self.editor, *page, copies);
            applied.written.extend(shown);
        }
    }

    /// [`Pass::filter_drawn`] over page `index` alone and what that draws: what
    /// other pages draw too is copied for it, but for a pattern's cell and an
    /// appearance that brings its resources, which are drawn the same everywhere.
    pub(crate) fn filter_drawn_on<F: DrawnFilter>(
        mut self,
        index: u32,
        faces: Option<&Arc<Faces>>,
        filter: &mut F,
    ) -> Result<Applied, FilterError> {
        let none = FilterError::NoSuchPage {
            page: index,
            pages: self.editor.page_count(),
        };
        let page = self.editor.page_ref(index).ok_or(none)?;
        let view = self.view()?;
        let before = self.editor.checkpoint();
        let mut applied = Applied::default();
        let mut alone = Nested::default().reached(self.editor, page);
        alone.retain(|reached| matches!(reached.way, Way::Cell | Way::Appearance));
        let others = Others {
            drawers: Some(Drawers::read(self.editor)),
            page: Some(page),
        };
        let mut versions = Versions::new(&view, MAX_DRAWN_BYTES, Some(others));
        let (lent, copies) = versions.lend_appearances(self.editor, &[page], filter)?;
        versions.alone = alone.iter().map(|reached| reached.stream.num).collect();
        alone.retain(|reached| !versions.borrowers.has(reached.stream));
        for Lent {
            what,
            to,
            resources,
        } in lent
        {
            if let What::Stream(stream) = what {
                let lent = (stream, to, resources);
                self.drawn_lent(&view, lent, faces, filter, &mut versions, &mut applied);
            }
        }
        self.show_copies(&copies, &mut applied);
        self.each_alone(&view, &alone, faces, filter, &mut versions, &mut applied);
        let at = (&view, index, page);
        let written = self.drawn_page(at, faces, filter, &mut versions, &mut applied);
        self.write_page(page, written, &mut applied);
        self.ended(applied, versions.past, &before)
    }

    /// Runs `filter` over the content of a page and what that draws, and writes
    /// each stream it draws that changes: what the page itself comes to is handed
    /// back.
    fn drawn_page<F: DrawnFilter>(
        &mut self,
        (view, index, page): (&Arc<CosDocument>, u32, ObjRef),
        faces: Option<&Arc<Faces>>,
        filter: &mut F,
        versions: &mut Versions,
        applied: &mut Applied,
    ) -> PageWritten {
        let content = contents_of(self.editor, page);
        let work = self.editor.work().cloned();
        let read = cos_pages::at_counted(view, index, work.as_deref());
        filter.page(read.as_ref());
        if read.is_none() || !content.is_whole() {
            let held = filter.begin(How::Page, None);
            filter.ended(held, CameTo::Unread(page), None);
        }
        let Some(read) = read else {
            return PageWritten {
                content,
                ..PageWritten::default()
            };
        };
        let reading = Reading::new(work).reporting_no_glyphs();
        let names = Arc::new(PageResources::new_in(view, &read, faces, reading));
        let resources = read.resources.map(Arc::unwrap_or_clone);
        let root = Root {
            of: page,
            how: How::Page,
            content: &content.bytes,
            joints: joints(&content),
            identity: 0,
            names,
            scope: versions.scope(self.editor, resources.unwrap_or_default()),
            begins: GraphicsState::new(Matrix::IDENTITY),
        };
        let (with, scope) = self.run_root(view, &root, filter, versions, applied);
        // Where that is refused the run was.
        let parts = PartsWritten::of(&content, &with).unwrap_or_default();
        let resources = scope.borrow().changed(self.editor);
        let resources = resources.filter(|dict| versions.keeps(spelled(dict).len()));
        PageWritten {
            content,
            parts,
            resources,
        }
    }

    /// Runs `filter` over each of `streams` by itself, once, and what it draws,
    /// and writes what changes.
    fn each_alone<F: DrawnFilter>(
        &mut self,
        view: &Arc<CosDocument>,
        streams: &[Reached],
        faces: Option<&Arc<Faces>>,
        filter: &mut F,
        versions: &mut Versions,
        applied: &mut Applied,
    ) {
        let mut run = HashSet::new();
        for reached in streams.iter().filter(|at| run.insert(at.stream.num)) {
            self.drawn_alone(view, reached, faces, filter, versions, applied);
        }
    }

    fn drawn_alone<F: DrawnFilter>(
        &mut self,
        view: &Arc<CosDocument>,
        reached: &Reached,
        faces: Option<&Arc<Faces>>,
        filter: &mut F,
        versions: &mut Versions,
        applied: &mut Applied,
    ) {
        let stream = reached.stream;
        // An appearance has the page's always, as it is drawn in them.
        let has_those = filter.lends_to_cells() || reached.way == Way::Appearance;
        let around = reached.around.as_ref().filter(|_| has_those);
        let around = around.and_then(|around| around.as_dict());
        let resources = self.brings(stream).or_else(|| {
            let around = around.map(|around| versions.borrowers.of_stream(stream, around));
            around.map(Arc::new)
        });
        let named = self.named(view, How::Alone, resources, faces, versions);
        self.run_alone(view, (stream, stream), named, filter, versions, applied);
    }

    /// Runs `filter` over `stream`, which brings no resources, by itself in `resources`, and
    /// what it draws: what it comes to is `to`.
    fn drawn_lent<F: DrawnFilter>(
        &mut self,
        view: &Arc<CosDocument>,
        (stream, to, resources): (ObjRef, ObjRef, Dict),
        faces: Option<&Arc<Faces>>,
        filter: &mut F,
        versions: &mut Versions,
        applied: &mut Applied,
    ) {
        let named = self.named(view, How::Alone, Some(Arc::new(resources)), faces, versions);
        self.run_alone(view, (stream, to), named, filter, versions, applied);
    }

    /// Runs `filter` over each procedure that text in `font` shows, by itself, and what it
    /// draws, and writes what changes. The font names what they came to, and in its
    /// resources what is added there.
    fn drawn_font<F: DrawnFilter>(
        &mut self,
        view: &Arc<CosDocument>,
        font: FontAt,
        faces: Option<&Arc<Faces>>,
        filter: &mut F,
        versions: &mut Versions,
        applied: &mut Applied,
    ) {
        let resources = font.resources.map(Arc::new);
        let mut named = self.named(view, How::Procedure, resources, faces, versions);
        let procedures = Resolve::resolve_key(self.editor, &font.dict, Name::CHAR_PROCS);
        let mut procedures = procedures.as_dict().cloned().unwrap_or_default();
        let mut is_changed = false;
        for (name, procedure) in type3_procedures(view, &font.dict) {
            let of = (procedure, procedure);
            let (to, scope) = self.run_alone(view, of, named, filter, versions, applied);
            named = scope;
            if to != procedure {
                procedures.insert(name, Object::Ref(to));
                is_changed = true;
            }
        }
        let mut dict = font.dict.clone();
        if is_changed {
            dict.insert(Name::CHAR_PROCS, Object::Dict(procedures));
        }
        let added = named.scope.changed(self.editor);
        // What names one that is an object now names that.
        is_changed |= added.is_some() || font.to != font.object;
        if let Some(resources) = added {
            dict.insert(Name::RESOURCES, Object::Dict(resources));
        }
        match font.to {
            _ if !is_changed => {}
            Some(object) if self.keeps(versions, spelled(&dict).len()) => {
                if let Some(of) = font.object {
                    self.editor.record_copy(object, of);
                }
                self.editor.put_dict_stated(object, dict);
                applied.written.push(object);
            }
            Some(_) => {}
            None => {
                versions.fonts.insert(spelled(&font.dict), dict);
                // Some that name it may have been made.
                versions.scopes.clear();
            }
        }
    }

    /// What the names of a stream that runs by itself stand for, in `resources`.
    fn named(
        &self,
        view: &Arc<CosDocument>,
        how: How,
        resources: Option<Arc<Dict>>,
        faces: Option<&Arc<Faces>>,
        versions: &Versions,
    ) -> Named {
        let reading = Reading::new(self.editor.work().cloned()).reporting_no_glyphs();
        let names = PageResources::over(view, resources.clone(), faces, reading);
        let resources = resources.map(Arc::unwrap_or_clone).unwrap_or_default();
        Named {
            how,
            names: Arc::new(names),
            scope: versions.scope(self.editor, resources),
        }
    }

    /// Runs `filter` over `stream` by itself and what it draws, and writes what changes:
    /// the object that holds what it comes to, which is `to` but where a procedure
    /// comes to something else for another font; and what its names stand for then.
    fn run_alone<F: DrawnFilter>(
        &mut self,
        view: &Arc<CosDocument>,
        (stream, to): (ObjRef, ObjRef),
        named: Named,
        filter: &mut F,
        versions: &mut Versions,
        applied: &mut Applied,
    ) -> (ObjRef, Named) {
        // As it was, whatever it came to for another font.
        let work = self.editor.work().map(|work| &**work);
        let Ok(content) = view.stream_decoded_counted(stream, work) else {
            let held = filter.begin(named.how, None);
            filter.ended(held, CameTo::Unread(stream), None);
            return (stream, named);
        };
        versions.alone.insert(stream.num);
        let root = Root {
            of: to,
            how: named.how,
            content: &content,
            joints: Vec::new(),
            identity: packed(stream),
            names: named.names,
            scope: named.scope,
            begins: GraphicsState::new(Matrix::IDENTITY),
        };
        let (with, scope) = self.run_root(view, &root, filter, versions, applied);
        let named = Named {
            how: root.how,
            names: root.names,
            scope: Rc::try_unwrap(scope)
                .map_or_else(|shared| shared.borrow().clone(), RefCell::into_inner),
        };
        // Those of a procedure are its font's.
        let is_procedure = named.how == How::Procedure;
        let own = (!is_procedure).then_some(&named.scope);
        let made = Made::of(self.editor, content, &with, own);
        let known = versions.made.entry(stream.num).or_default();
        let key = made.as_ref().and_then(Made::key);
        let to = match known.get(&key).filter(|_| is_procedure) {
            Some(to) => return (*to, named),
            None if is_procedure && !known.is_empty() => self.editor.allocate(),
            None => to,
        };
        known.insert(key, to);
        let made = made.filter(|made| made.is_changed || to != stream);
        if let Some(made) = made.filter(|made| self.keeps(versions, made.bytes())) {
            put(self.editor, view, stream, to, made);
            applied.written.push(to);
        }
        (to, named)
    }

    /// Counts `more` bytes that are written of what runs by itself, where they may be
    /// ([`Versions::keeps`]).
    fn keeps(&mut self, versions: &mut Versions, more: usize) -> bool {
        versions.roots = self.bytes;
        let is_let = versions.keeps(more);
        if is_let {
            self.bytes = self.bytes.saturating_add(more);
        }
        is_let
    }

    /// Runs `filter` over `root` and what it draws, and writes each stream it
    /// draws that changes; what the root itself comes to is handed back.
    fn run_root<F: DrawnFilter>(
        &mut self,
        view: &Arc<CosDocument>,
        root: &Root<'_>,
        filter: &mut F,
        versions: &mut Versions,
        applied: &mut Applied,
    ) -> (Vec<Replacement>, SharedScope) {
        versions.roots = self.bytes;
        let before = versions.mark();
        let mut ran = self.run_whole(view, root, filter, versions);
        ran.made = ran
            .made
            .filter(|_| !filter.declines(&mut ran.held, ran.repeats));
        let came_to = match &ran.made {
            Some(_) => CameTo::This(root.of),
            None => CameTo::Refused(root.of),
        };
        filter.ended(ran.held, came_to, None);
        let (draws, made, scope) = match ran.made {
            Some(made) => (ran.draws, made, ran.scope),
            None => {
                versions.forget(before);
                // It stays as it was, whatever others have what it draws be.
                let mut nothing = Nothing::default();
                versions.stays = true;
                let ran = self.run_whole(view, root, &mut nothing, versions);
                versions.stays = false;
                filter.stays(&nothing.draws);
                (ran.draws, ran.made.unwrap_or_default(), ran.scope)
            }
        };
        for Settled { known, to, put, .. } in versions.stand(draws) {
            match (known, put) {
                (Known::Made(of), Some(Put::Made(made))) => {
                    self::put(self.editor, view, of, to, made);
                }
                (Known::Made(of), Some(Put::Another(another))) => {
                    let part = another.put(self.editor, view, of, to);
                    applied.written.extend(part);
                }
                (_, Some(Put::Form(form, of))) => {
                    if let Some(of) = of {
                        self.editor.record_copy(to, of);
                    }
                    self.editor.put_stream_stated(to, form);
                }
                (_, Some(Put::Resources(resources))) => {
                    self.editor.put_dict_stated(to, resources);
                }
                (_, Some(Put::Stream(stream))) => self.editor.put_stream_stated(to, stream),
                (_, Some(Put::Object(object))) => self.editor.put_stated(to, object),
                _ => continue,
            }
            applied.written.push(to);
        }
        (made, scope)
    }

    /// Runs `filter` over `root` and what it draws; nothing is written.
    ///
    /// A stream that draws itself is run once (8.10), by the object it is. A copy
    /// is another object, and what it draws by the old name would be run once more:
    /// where both are in one root, that is run again with what draws a stream in
    /// itself taken out, which draws nothing.
    fn run_whole<F: DrawnFilter>(
        &mut self,
        view: &CosDocument,
        root: &Root<'_>,
        filter: &mut F,
        versions: &mut Versions,
    ) -> Ran<F::Held> {
        let before = versions.mark();
        let ran = self.run_drawn(view, root, filter, versions, false);
        if !ran.repeats {
            return ran;
        }
        versions.forget(before);
        self.run_drawn(view, root, filter, versions, true)
    }

    fn run_drawn<F: DrawnFilter>(
        &mut self,
        view: &CosDocument,
        root: &Root<'_>,
        filter: &mut F,
        versions: &mut Versions,
        cuts: bool,
    ) -> Ran<F::Held> {
        let held = filter.begin(root.how, None);
        let (names, scope) = (Arc::clone(&root.names), root.scope.clone());
        let running = Running {
            edits: Edits::in_parts(root.joints.clone()),
            ..Running::new(root.how, held, names, Rc::new(RefCell::new(scope)))
        };
        let work = self.editor.work().cloned();
        let marks = filter.reads_marks().then(Marks::new);
        let mut drawing = Drawing {
            filter,
            view,
            editor: self.editor,
            versions,
            root: running,
            nested: Vec::new(),
            ignored: 0,
            placed: None,
            brought: None,
            spending: NestedSpending::default(),
            marks,
            cuts,
            is_cyclic: false,
            is_copied: false,
            is_over: false,
        };
        let (place, work) = ((Matrix::IDENTITY, Matrix::IDENTITY), work.as_deref());
        let (content, begins, names) = (root.content, &root.begins, &*root.names);
        interpret_from(
            content,
            begins,
            place,
            root.identity,
            &mut drawing,
            names,
            work,
        );
        let Drawing {
            root: running,
            spending,
            is_cyclic,
            is_copied,
            is_over,
            ..
        } = drawing;
        let fits = |made: &Vec<Replacement>| {
            let taken: usize = made.iter().map(|one| one.span.len()).sum();
            let given: usize = made.iter().map(|one| one.with.len()).sum();
            let length = root.content.len().saturating_sub(taken);
            let length = length.saturating_add(given);
            let is_let = splice::check(root.content.len(), made).is_ok();
            // Of what changes all is written.
            let written = if made.is_empty() { 0 } else { length };
            is_let && spending.fits(length) && versions.has_room(written)
        };
        let made = running.edits.finish().ok();
        Ran {
            held: running.held,
            draws: running.draws,
            repeats: is_cyclic && is_copied,
            made: made.filter(|_| !is_over).filter(fits),
            scope: running.scope,
        }
    }
}

/// Runs streams by themselves, one after another, of which it writes none: what each comes
/// to is its caller's to write. What they draw is written as it comes out, each stream that
/// comes to something else in an object of its own, for what else draws it.
pub(crate) struct ByThemselves<'e> {
    pass: Pass<'e>,
    view: Arc<CosDocument>,
    faces: Option<Arc<Faces>>,
    versions: Versions,
    /// What the names in resources stand for by now, by what those were, spelled.
    scopes: HashMap<Vec<u8>, Scope>,
}

/// What a stream comes to that ran by itself.
pub(crate) struct CameOut {
    /// Whether that is another thing than it was.
    pub(crate) is_changed: bool,
    pub(crate) content: Vec<u8>,
    /// Its resources, where they are to be others than they were.
    pub(crate) resources: Option<Dict>,
    scope: Scope,
}

impl<'e> ByThemselves<'e> {
    /// Over the document as `editor` has it, whose text without a program is drawn in
    /// `faces`.
    pub(crate) fn new(
        editor: &'e mut DocumentEditor,
        faces: Option<Arc<Faces>>,
    ) -> Result<ByThemselves<'e>, FilterError> {
        let mut pass = Pass::new(editor);
        let view = pass.view()?;
        let others = Others {
            drawers: None,
            page: None,
        };
        Ok(ByThemselves {
            versions: Versions::new(&view, MAX_DRAWN_BYTES, Some(others)),
            pass,
            view,
            faces,
            scopes: HashMap::new(),
        })
    }

    /// Runs `filter` over `stream`, as `how` says and begun in `begins`, its names standing
    /// in `resources`, and over what it draws: what it comes to, and `None` where it is not
    /// read.
    pub(crate) fn run<F: DrawnFilter>(
        &mut self,
        (stream, how): (ObjRef, How),
        resources: &Dict,
        begins: GraphicsState,
        filter: &mut F,
    ) -> Option<CameOut> {
        let view = Arc::clone(&self.view);
        let work = self.pass.editor.work().cloned();
        let content = view.stream_decoded_counted(stream, work.as_deref()).ok()?;
        let brought = Some(Arc::new(resources.clone()));
        let faces = self.faces.as_ref();
        let named = self.pass.named(&view, how, brought, faces, &self.versions);
        let scope = self.scopes.get(&spelled(resources)).cloned();
        let root = Root {
            of: stream,
            how,
            content: &content,
            joints: Vec::new(),
            identity: packed(stream),
            names: named.names,
            scope: scope.unwrap_or(named.scope),
            begins,
        };
        let (mut applied, versions) = (Applied::default(), &mut self.versions);
        let ran = self
            .pass
            .run_root(&view, &root, filter, versions, &mut applied);
        let (with, scope) = ran;
        let scope = Rc::try_unwrap(scope)
            .map_or_else(|shared| shared.borrow().clone(), RefCell::into_inner);
        let made = Made::of(self.pass.editor, content, &with, Some(&scope))?;
        Some(CameOut {
            is_changed: made.is_changed,
            content: made.data,
            resources: made.resources,
            scope,
        })
    }

    /// Has what is run in `resources` from here on find in them what `came_out` was given.
    pub(crate) fn keeps(&mut self, resources: &Dict, came_out: &CameOut) {
        let scope = came_out.scope.clone();
        self.scopes.insert(spelled(resources), scope);
    }

    /// Writes `content` in `stream`, which is what that comes to.
    pub(crate) fn writes(&mut self, stream: ObjRef, content: Vec<u8>) {
        self.put(stream, stream, content, None);
    }

    /// Writes `content`, what the cell of the tiling pattern `of` comes to, in an object of
    /// its own, which stands for that wherever it is named in what is run from here on: with
    /// `resources`, where those are to be others than its own.
    pub(crate) fn stands_for(&mut self, of: ObjRef, content: Vec<u8>, resources: Option<Dict>) {
        let to = self.pass.editor.allocate();
        self.put(of, to, content, resources);
        self.versions.cells.insert(of, to);
        self.versions.scopes.clear();
    }

    fn put(&mut self, of: ObjRef, to: ObjRef, data: Vec<u8>, resources: Option<Dict>) {
        let made = Made {
            data,
            resources,
            is_changed: true,
            added: Vec::new(),
        };
        put(self.pass.editor, &self.view, of, to, made);
    }

    /// The document as it is written so far.
    pub(crate) fn editor(&mut self) -> &mut DocumentEditor {
        self.pass.editor
    }
}

impl Versions {
    fn new(view: &Arc<CosDocument>, most: usize, others: Option<Others>) -> Versions {
        Versions {
            borrowers: Borrowers::new(view),
            made: HashMap::new(),
            fonts: HashMap::new(),
            cells: HashMap::new(),
            flat: HashMap::new(),
            scopes: HashMap::new(),
            alone: HashSet::new(),
            others,
            waiting: HashMap::new(),
            settled: 0,
            let_go: 0,
            bytes: 0,
            roots: 0,
            most,
            stays: false,
            past: None,
        }
    }

    /// The appearances on `pages` that bring no resources as each is to be run, and the
    /// copies that the annotations of a page are to show then ([`Borrowers::appearances`]):
    /// none where `filter` leaves them as they are. In a pass over one page, one that
    /// something else shows as well is run in a copy.
    fn lend_appearances<F: DrawnFilter>(
        &mut self,
        editor: &mut DocumentEditor,
        pages: &[ObjRef],
        filter: &F,
    ) -> Result<(Vec<Lent>, Vec<ShownAs>), FilterError> {
        if filter.leaves_alone() {
            return Ok((Vec::new(), Vec::new()));
        }
        let mut others = self.others.as_mut().filter(|others| others.page.is_some());
        let is_shared = |stream| others.as_mut().is_some_and(|others| others.draw(stream));
        let lent = self
            .borrowers
            .appearances(editor, pages, self.most, is_shared);
        self.bytes = self.borrowers.copied();
        lent.map_err(|bytes| FilterError::TooLarge { bytes })
    }

    /// What `scopes` name that brings no resources, as it is to be run ([`Borrowers::read`]).
    fn lend(
        &mut self,
        editor: &mut DocumentEditor,
        scopes: &[Arc<Object>],
    ) -> Result<Vec<Lent>, FilterError> {
        let lent = self.borrowers.read(editor, scopes, self.most);
        self.bytes = self.borrowers.copied();
        lent.map_err(|bytes| FilterError::TooLarge { bytes })
    }

    /// How many bytes there are with `more`.
    fn with(&self, more: usize) -> usize {
        self.bytes.saturating_add(self.roots).saturating_add(more)
    }

    /// Whether `more` bytes may be written of the root that runs: where not it is to stay as
    /// it was.
    fn has_room(&mut self, more: usize) -> bool {
        match self.stays {
            true => self.keeps(more),
            false => more == 0 || self.with(more) <= self.most,
        }
    }

    /// Whether `more` bytes may be written of what it takes that something draws what it
    /// drew, once what it names is something else for others: as much again as of the rest.
    /// Past that it would be drawn otherwise, and the run is refused ([`Pass::ended`]).
    fn keeps(&mut self, more: usize) -> bool {
        let bytes = self.with(more);
        let is_let = more == 0 || bytes <= self.most.saturating_mul(2);
        if !is_let {
            self.past.get_or_insert(bytes);
        }
        is_let
    }

    /// What the names of `resources` stand for as they are: a Type 3 font written into
    /// them for what that came to, and what brings no resources for what it is there.
    fn scope(&self, editor: &DocumentEditor, resources: Dict) -> Scope {
        self.over(editor, Rc::new(Resources::new(resources)))
    }

    /// [`Versions::scope`] of what `names` stand in, which the stream or the font `of`
    /// brings: made once, however often that is drawn.
    fn scope_of(&mut self, editor: &DocumentEditor, of: u64, names: &PageResources) -> Scope {
        if let Some(scope) = self.scopes.get(&of) {
            return scope.clone();
        }
        let own = names.dictionary().cloned().unwrap_or_default();
        let scope = self.scope(editor, own);
        // A font that is no object is known by its name in the resources around it.
        if unpacked(of).is_some() {
            self.scopes.insert(of, scope.clone());
        }
        scope
    }

    fn over(&self, editor: &DocumentEditor, resources: Rc<Resources>) -> Scope {
        let mut scope = Scope::new(Rc::clone(&resources));
        self.borrowers
            .stand_in(editor, resources.dict(), &mut scope);
        if !self.fonts.is_empty() {
            let came_to = |font: &Dict| self.fonts.get(&spelled(font)).cloned();
            scope.replace_each(editor, b"Font", |_, font| match font {
                Object::Dict(font) => came_to(font).map(Object::Dict),
                _ => None,
            });
        }
        if !self.cells.is_empty() {
            scope.replace_each(editor, b"Pattern", |_, pattern| {
                let cell = pattern.as_objref().and_then(|of| self.cells.get(&of));
                cell.map(|cell| Object::Ref(*cell))
            });
        }
        scope
    }

    /// How much was settled and how many bytes were written: what
    /// [`Versions::forget`] goes back to.
    fn mark(&self) -> (usize, usize) {
        (self.settled, self.bytes)
    }

    /// Lets go of what was settled since a mark, none of which was written.
    fn forget(&mut self, (settled, bytes): (usize, usize)) {
        self.bytes = bytes;
        self.let_go += 1;
        let since = self.waiting.iter().filter(|(_, one)| one.at >= settled);
        let since: Vec<u32> = since.map(|(object, _)| *object).collect();
        for one in since
            .iter()
            .filter_map(|object| self.waiting.remove(object))
        {
            match one.known {
                Known::Made(of) => {
                    if let Entry::Occupied(mut known) = self.made.entry(of.num) {
                        known.get_mut().retain(|_, to| *to != one.to);
                        if known.get().is_empty() {
                            known.remove();
                        }
                    }
                }
                Known::Flat(key) => {
                    self.flat.remove(&key);
                }
            }
        }
    }

    /// Has `to` be `put`, which draws `draws`, once something that stands draws it.
    /// Whether as much may be written: what is no content does not count, whose filter
    /// bounds it.
    pub(super) fn settle(
        &mut self,
        known: Known,
        to: ObjRef,
        put: Option<Put>,
        draws: Vec<ObjRef>,
    ) -> bool {
        let written = put.as_ref().map_or(0, Put::bytes);
        let is_let = self.has_room(written);
        if is_let {
            self.bytes = self.bytes.saturating_add(written);
        }
        let settled = Settled {
            at: self.settled,
            known,
            to,
            // What may not be written is not held.
            put: put.filter(|_| is_let),
            draws,
        };
        self.settled += 1;
        self.waiting.insert(to.num, settled);
        is_let
    }

    /// What waits of what `draws` names, and of what that draws at any remove, in the
    /// order it was settled.
    fn stand(&mut self, mut draws: Vec<ObjRef>) -> Vec<Settled> {
        let mut stands = Vec::new();
        while let Some(object) = draws.pop() {
            if let Some(settled) = self.waiting.remove(&object.num) {
                draws.extend_from_slice(&settled.draws);
                stands.push(settled);
            }
        }
        crate::sort::by_key(&mut stands, |settled| settled.at);
        stands
    }
}

/// Where each stream of `content` but the first begins, of those that decode.
fn joints(content: &Contents) -> Vec<usize> {
    let begun = content.parts.iter().filter_map(|(_, span)| span.as_ref());
    begun.skip(1).map(|span| span.start).collect()
}

fn packed(stream: ObjRef) -> u64 {
    (u64::from(stream.num) << 16) | u64::from(stream.gen)
}

fn unpacked(stream: u64) -> Option<ObjRef> {
    let num = u32::try_from(stream >> 16).ok().filter(|num| *num != 0)?;
    Some(ObjRef::new(num, (stream & 0xFFFF) as u16))
}

impl<H> Running<H> {
    /// One that brings resources, in which its names stand as `scope` has them.
    fn new(how: How, held: H, names: Arc<PageResources>, scope: SharedScope) -> Running<H> {
        Running {
            held,
            edits: Edits::new(),
            names,
            how,
            stream: None,
            content: Vec::new(),
            scope,
            brings: true,
            begun: false,
            is_boxed: false,
            through: Through::ALL,
            drawn: Vec::new(),
            waits: None,
            is_told: false,
            begun_saves: 0,
            saves: 0,
            most_saves: 0,
            draws: Vec::new(),
            procedure: None,
            is_shape: false,
        }
    }

    /// How many saves are open where the operator at hand stands, those around the
    /// stream too.
    pub(crate) fn saves(&self) -> usize {
        self.begun_saves + self.saves
    }

    pub(crate) fn how(&self) -> How {
        self.how
    }

    /// Whether what it paints is clipped to a box of its own.
    pub(crate) fn is_boxed(&self) -> bool {
        self.is_boxed
    }

    /// What the clips let through that are in force where the operator at hand stands, in the
    /// space of the root. Nothing is known of them where the filter does not ask
    /// ([`DrawnFilter::reads_marks`]).
    pub(crate) fn through(&self) -> &Through {
        &self.through
    }

    /// Whether its names stand in resources of its own, and not in those of what draws
    /// it.
    pub(crate) fn brings(&self) -> bool {
        self.brings
    }

    pub(crate) fn names(&self) -> &Arc<PageResources> {
        &self.names
    }

    /// Of a glyph's procedure, whether its font brings resources, in which its names stand.
    pub(crate) fn has_the_fonts(&self) -> bool {
        self.procedure.as_ref().is_some_and(Procedure::has_own)
    }

    /// The object it is, once its first operator is reported: `None` of a page, and of
    /// what is written into another.
    pub(crate) fn stream(&self) -> Option<ObjRef> {
        self.stream
    }

    /// The stream it is, where something else draws it and it has its resources itself, which
    /// are the same ones each time.
    pub(crate) fn drawn(&self) -> Option<ObjRef> {
        let is_drawn = matches!(self.how, How::Form | How::Mask) && self.brings;
        self.stream.filter(|_| is_drawn)
    }

    /// Has `objects`, which something names that the stream at hand does, be written with it.
    pub(crate) fn takes(&mut self, objects: &[ObjRef]) {
        self.draws.extend_from_slice(objects);
    }

    /// Has what was written stand that draws `form`, which a glyph is drawn by
    /// ([`Flat::form`]): where nothing says so there is no such form.
    pub(crate) fn keeps(&mut self, form: ObjRef) {
        self.scope.borrow_mut().keep(form);
        self.draws.push(form);
    }

    /// Whether `operation`, its next one, is the filter's to say something of: where a
    /// glyph is drawn by what shows it, what says how wide it is goes, and what says a
    /// colour where that is its text's, which did nothing (8.6.8).
    fn tells(&mut self, operation: &Operation<'_>) -> bool {
        if self.procedure.is_some() && matches!(operation.operator, b"d0" | b"d1") {
            self.is_shape |= operation.operator == b"d1";
            return false;
        }
        !(self.is_shape && is_colour_operator(operation.operator))
    }

    /// Counts the save or the restore that `operation` is, once it is told.
    fn counts(&mut self, operation: &Operation<'_>) {
        if let Some(procedure) = &mut self.procedure {
            procedure.reads(operation, self.saves, self.is_told);
        }
        match operation.operator {
            b"q" if self.saves < MAX_SAVED_STATES => {
                self.saves += 1;
                self.most_saves = self.most_saves.max(self.saves);
            }
            b"Q" => self.saves = self.saves.saturating_sub(1),
            _ => {}
        }
    }
}

/// Puts `made`, what `of` comes to, in the object `to`, with what the dictionary
/// of `of` states beside its content.
fn put(editor: &mut DocumentEditor, view: &CosDocument, of: ObjRef, to: ObjRef, made: Made) {
    let object = view.get(of).ok();
    let dict = object.as_deref().and_then(Object::as_dict);
    let mut dict = plain_stream_dict(editor, dict.unwrap_or(&Dict::new()));
    if let Some(resources) = made.resources {
        dict.insert(Name::RESOURCES, Object::Dict(resources));
    }
    if to != of {
        editor.record_copy(to, of);
    }
    let data = made.data;
    editor.put_stream_stated(to, StreamData { dict, data });
}

/// The filter that has a root stay as it was where what it draws has come to
/// something else than it draws.
#[derive(Default)]
struct Nothing {
    /// What it draws that is no content.
    draws: Vec<ObjRef>,
}

impl DrawnFilter for Nothing {
    /// Whether the stream has begun.
    type Held = bool;

    fn begin(&mut self, _how: How, _around: Option<&mut Running<bool>>) -> bool {
        false
    }

    fn operation(
        &mut self,
        at: &mut Running<bool>,
        operation: &Operation<'_>,
        _state: &GraphicsState,
        objects: &mut Objects<'_>,
    ) {
        let has_begun = std::mem::replace(&mut at.held, true);
        if !has_begun && at.brings() {
            objects.keeps_shadings(at);
        }
        self.draws.extend(objects.as_it_was(at, operation));
    }

    fn draws(&mut self, _at: &mut Running<bool>, _drawn: Drawn<'_>) {}

    fn ran(&mut self, _at: &mut Running<bool>, _passed_over: bool) {}

    fn ended(&mut self, _held: bool, _came_to: CameTo, _around: Option<&mut Running<bool>>) {}
}

/// The device a run reports to.
struct Drawing<'r, F: DrawnFilter> {
    filter: &'r mut F,
    view: &'r CosDocument,
    editor: &'r mut DocumentEditor,
    versions: &'r mut Versions,
    /// The stream begun on, and those it draws, each drawn by the one before it.
    root: Running<F::Held>,
    nested: Vec<Running<F::Held>>,
    /// How many streams run inside those that are left as they are: a glyph's
    /// procedure, and what that draws.
    ignored: usize,
    /// Where the glyph stands that is about to be drawn, and the Type 3 font it is of
    /// where that brings resources.
    placed: Option<Matrix>,
    brought: Option<u64>,
    spending: NestedSpending,
    /// Where what is painted shows, where the filter asks for it.
    marks: Option<Marks>,
    /// Whether what draws a stream in itself is taken out ([`Pass::run_whole`]);
    /// whether there was any, and whether something is drawn as another stream.
    cuts: bool,
    is_cyclic: bool,
    is_copied: bool,
    /// Whether more was written than may be, or something could not be: the root
    /// is refused, and nothing more is asked of it.
    is_over: bool,
}

impl<F: DrawnFilter> Drawing<'_, F> {
    /// Has the operator at hand draw `stream` as `how` says, whose names stand in `names`
    /// where it brings some. Whether it is run.
    fn enter(
        &mut self,
        how: How,
        stream: u64,
        names: impl FnOnce(&PageResources) -> Option<Arc<PageResources>>,
    ) -> bool {
        if self.ignored > 0 || self.is_over {
            return !self.is_over;
        }
        let around = self.nested.last_mut().unwrap_or(&mut self.root);
        let names = names(&around.names);
        around.waits = None;
        let held = self.filter.begin(how, Some(&mut *around));
        let running = match names {
            Some(names) => {
                let scope = self.versions.scope_of(self.editor, stream, &names);
                Running::new(how, held, names, Rc::new(RefCell::new(scope)))
            }
            None => {
                let (names, scope) = (Arc::clone(&around.names), Rc::clone(&around.scope));
                Running {
                    brings: false,
                    ..Running::new(how, held, names, scope)
                }
            }
        };
        let running = Running {
            begun_saves: around.saves() + 1,
            // The colours a mask is made of are its own.
            is_shape: around.is_shape && how != How::Mask,
            ..running
        };
        self.spending.begin();
        self.nested.push(running);
        true
    }

    /// Has the operator at hand draw a glyph by its procedure, whose first operator is
    /// about to run in `state`: `to_user` is where it stands. What it adds to its
    /// resources is its own, wherever its names stand.
    fn enter_glyph(&mut self, to_user: Matrix, state: &GraphicsState) {
        let around = self.nested.last_mut().unwrap_or(&mut self.root);
        let brought = self.brought.take();
        let own = brought.and_then(|font| around.names.object_resources(font));
        let resources = brought.filter(|_| own.is_some()).map(|font| {
            let font = unpacked(font).and_then(|font| self.editor.get(font));
            let font = font.as_ref().and_then(Object::as_dict);
            font.and_then(|font| font.get_ref(Name::RESOURCES))
        });
        let scope = match (&own, brought) {
            (Some(own), Some(font)) => self.versions.scope_of(self.editor, font, own),
            _ => {
                let resources = Rc::clone(around.scope.borrow().resources());
                self.versions.over(self.editor, resources)
            }
        };
        let names = own.unwrap_or_else(|| Arc::clone(&around.names));
        let defaults = [&names, &around.names].map(|names| FontSource::device_defaults(&**names));
        let is_alike = resources.is_none() || defaults == [DeviceDefaults::NONE; 2];
        let font = state.text.font.as_deref().unwrap_or_default();
        let units = FontSource::type3_matrix(&*around.names, font);
        let held = self.filter.begin(How::Glyph, Some(&mut *around));
        let procedure = Procedure::new(to_user, units, state, resources, is_alike);
        let running = Running {
            begun_saves: around.saves() + 2,
            is_shape: around.is_shape,
            procedure: Some(procedure),
            ..Running::new(How::Glyph, held, names, Rc::new(RefCell::new(scope)))
        };
        self.spending.begin();
        self.nested.push(running);
    }

    /// The operator at hand has run.
    fn has_run(&mut self) {
        let at = self.nested.last_mut().unwrap_or(&mut self.root);
        if !at.begun || !at.is_told {
            return;
        }
        let waits = at.waits.take();
        let cuts = waits.filter(|_| self.cuts && self.is_cyclic);
        let is_cut = cuts.is_some_and(|how| self.cut(how));
        let at = self.nested.last_mut().unwrap_or(&mut self.root);
        if waits == Some(How::Mask) && !is_cut {
            keep_to_shape(self.editor, at);
        }
        self.filter.ran(at, waits == Some(How::Form) && !is_cut);
    }

    /// The streams that are running.
    fn running(&self) -> Vec<ObjRef> {
        let running = [&self.root].into_iter().chain(&self.nested);
        running.filter_map(|running| running.stream).collect()
    }

    /// Has the operator at hand, which ran nothing, ask for no stream that is
    /// running. Whether it asked for one.
    fn cut(&mut self, how: How) -> bool {
        let running = self.running();
        let is_running = |object: Object| matches!(object, Object::Ref(r) if running.contains(&r));
        let at = self.nested.last_mut().unwrap_or(&mut self.root);
        if how == How::Mask {
            let key = self.editor.intern(b"SMask");
            let mask = |state: &mut Dict| {
                let mask = Resolve::resolve_key(self.editor, state, key);
                let group = mask.as_dict()?.get(self.editor.intern(b"G"))?.clone();
                is_running(group).then(|| *state = without(state, key))
            };
            return state_another(self.editor, at, mask);
        }
        let form = at.scope.borrow().named(self.editor, b"XObject", &at.drawn);
        let is_one = form.is_some_and(is_running);
        if is_one {
            at.edits.withdraw();
        }
        is_one
    }

    /// The stream at hand has ended: what draws it here is made to draw what it
    /// comes to.
    fn leave(&mut self) {
        let Some(mut running) = self.nested.pop() else {
            return;
        };
        if let Some(procedure) = running.procedure.take() {
            return self.leave_glyph(running, procedure);
        }
        if running.how == How::Form && self.filter.goes(&running.held) {
            return self.let_go(running);
        }
        let scope = running.scope.borrow();
        let with = running.edits.finish().ok();
        let made = with.and_then(|with| {
            let scope = running.brings.then_some(&*scope);
            Made::of(self.editor, running.content, &with, scope)
        });
        drop(scope);
        let length = made.as_ref().map_or(0, |made| made.data.len());
        let draws = running.draws;
        let settled = made.zip(running.stream).and_then(|(made, of)| {
            let to = self.settle(of, made, draws)?;
            Some((of, to))
        });
        let Some((of, to)) = settled else {
            self.is_over = true;
            return;
        };
        self.spending.end(packed(to), length);
        self.is_copied |= to != of;
        let around = self.nested.last_mut().unwrap_or(&mut self.root);
        around.draws.push(to);
        let is_named = match running.how {
            _ if to == of => true,
            How::Mask => name_mask(self.editor, around, to),
            _ => name_form(self.editor, around, to),
        };
        self.is_over |= !is_named;
        if to == of && running.how == How::Mask {
            keep_to_shape(self.editor, around);
        }
        let came_to = CameTo::This(to);
        self.filter.ended(running.held, came_to, Some(around));
    }

    /// The form that has ended goes with the `Do` at hand.
    fn let_go(&mut self, running: Running<F::Held>) {
        let Some(form) = running.stream else {
            self.is_over = true;
            return;
        };
        // Neither it is run any more nor what it draws.
        self.spending.withdraw();
        let around = self.nested.last_mut().unwrap_or(&mut self.root);
        around.edits.remove();
        self.filter
            .ended(running.held, CameTo::This(form), Some(around));
    }

    /// The object that is `made`, what `of` comes to in this drawing and draws `draws`:
    /// the first thing `of` comes to it is itself, unless something else than what is
    /// run draws it. `None` where more would be written than may be.
    fn settle(&mut self, of: ObjRef, made: Made, draws: Vec<ObjRef>) -> Option<ObjRef> {
        let versions = &mut *self.versions;
        // Its object holds what it comes to by itself, which may not be known yet.
        let is_alone = versions.alone.contains(&of.num);
        let known = match versions.made.entry(of.num) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(place) => {
                let mut known = HashMap::new();
                let others = versions.others.as_mut();
                if !is_alone && others.is_some_and(|others| others.draw(of)) {
                    known.insert(None, of);
                }
                place.insert(known)
            }
        };
        let key = made.key();
        if let Some(object) = known.get(&key) {
            return Some(*object);
        }
        let to = match known.is_empty() && !is_alone {
            true => of,
            false => self.editor.allocate(),
        };
        known.insert(key, to);
        let made = Some(made).filter(|made| made.is_changed || to != of);
        let is_let = versions.settle(Known::Made(of), to, made.map(Put::Made), draws);
        is_let.then_some(to)
    }

    /// The procedure has ended of a glyph that the operator at hand shows: the filter is
    /// handed what draws it there.
    fn leave_glyph(&mut self, running: Running<F::Held>, procedure: Procedure) {
        let with = running.edits.finish().ok();
        let data = with.and_then(|with| {
            let data = splice(&running.content, &with).ok()?;
            Some(data.into_owned())
        });
        let Some(data) = data else {
            self.is_over = true;
            return;
        };
        let around = self.nested.last_mut().unwrap_or(&mut self.root);
        let saves = around.saves();
        let is_drawn = !data.trim_ascii().is_empty();
        let is_written_out =
            procedure.is_written_out(&data) && saves + running.most_saves <= MAX_OPEN_SAVES;
        if is_drawn && !is_written_out && procedure.is_flat() {
            // The box of a form would clip everything away.
            let stream = running.stream.map_or(0, packed);
            self.spending.end(stream, running.content.len());
            self.filter.draws(around, Drawn::Procedure);
            return;
        }
        self.is_copied |= is_drawn;
        let flat = match (is_drawn, is_written_out) {
            (false, _) => procedure.drawn_by(Vec::new(), None),
            (true, true) => procedure.drawn_by(procedure.placed(&data), None),
            (true, false) => {
                let own = running.scope.borrow().changed(self.editor);
                let mut draws = running.draws;
                let resources = match (own, procedure.resources) {
                    (Some(own), _) => Some(Object::Dict(own)),
                    (None, Some(Some(shared))) => Some(Object::Ref(shared)),
                    (None, Some(None)) => {
                        let stated = running.names.dictionary().cloned();
                        let shared = self.shared(stated.unwrap_or_default());
                        draws.push(shared);
                        Some(Object::Ref(shared))
                    }
                    (None, None) => None,
                };
                // Where no save may be written the form says where it stands.
                let is_saved = saves <= MAX_OPEN_SAVES;
                let mut dict = procedure.form(self.editor, !is_saved);
                if let Some(resources) = resources {
                    dict.insert(Name::RESOURCES, resources);
                }
                let length = data.len();
                let form = StreamData { dict, data };
                let Some(form) = self.settle_flat(running.stream, form, draws) else {
                    self.is_over = true;
                    return;
                };
                self.spending.end(packed(form), length);
                let around = self.nested.last_mut().unwrap_or(&mut self.root);
                let name = around.scope.borrow_mut().reserve(self.editor, form);
                let mut draws = Vec::new();
                write_operation(&mut draws, &[Token::Name(name)], b"Do");
                let content = match is_saved {
                    true => procedure.placed(&draws),
                    false => draws,
                };
                procedure.drawn_by(content, Some(form))
            }
        };
        if flat.form.is_none() {
            // What it draws is drawn by the stream around it, and no stream is run.
            self.spending.withdraw();
        }
        let around = self.nested.last_mut().unwrap_or(&mut self.root);
        self.filter.flattened(running.held, flat, around);
    }

    /// The object that is `form`, made of the procedure `of` and drawing `draws`. `None`
    /// where more would be written than may be.
    fn settle_flat(
        &mut self,
        of: Option<ObjRef>,
        form: StreamData,
        draws: Vec<ObjRef>,
    ) -> Option<ObjRef> {
        let mut key = spelled(&form.dict);
        key.extend_from_slice(&form.data);
        let key = sha256(&key);
        if let Some(form) = self.versions.flat.get(&key) {
            return Some(*form);
        }
        let to = self.editor.allocate();
        self.versions.flat.insert(key, to);
        let form = Some(Put::Form(form, of));
        let is_let = self.versions.settle(Known::Flat(key), to, form, draws);
        is_let.then_some(to)
    }

    /// The object that holds the resources `stated`, which a font states in itself: one
    /// for all the forms made of its procedures.
    fn shared(&mut self, stated: Dict) -> ObjRef {
        let key = sha256(&spelled(&stated));
        if let Some(shared) = self.versions.flat.get(&key) {
            return *shared;
        }
        let to = self.editor.allocate();
        self.versions.flat.insert(key, to);
        let stated = Some(Put::Resources(stated));
        let versions = &mut *self.versions;
        self.is_over |= !versions.settle(Known::Flat(key), to, stated, Vec::new());
        to
    }

    /// Something is painted in `state`, with a pen that reaches `pen` from it: what has
    /// its corners at `points`, or anything where none are given.
    fn paints(
        &mut self,
        points: impl FnOnce() -> Option<Vec<(f64, f64)>>,
        pen: f64,
        state: &GraphicsState,
    ) {
        if self.ignored > 0 || self.is_over {
            return;
        }
        // The group of a mask paints nothing where the mask is set.
        let around = self.nested.iter_mut().rev();
        let around = around.take_while(|at| at.how != How::Mask);
        let mut procedures = around.filter_map(|at| at.procedure.as_mut()).peekable();
        if procedures.peek().is_none() {
            return;
        }
        let points = points();
        for procedure in procedures {
            procedure.paints(points.as_deref(), pen, state);
        }
    }

    /// Has the filter hear, where it asks, that the operator at hand paints `what` in
    /// `state`: in `own`, which is handed what the names of the stream stand for that paints
    /// it, where that is known.
    fn marks(
        &mut self,
        what: Marked,
        state: &GraphicsState,
        own: impl FnOnce(&mut Marks, Option<&PageResources>) -> Option<Bounds>,
    ) {
        let Some(marks) = self.marks.as_mut().filter(|_| !self.is_over) else {
            return;
        };
        let at = self.nested.last_mut().unwrap_or(&mut self.root);
        let names = (self.ignored == 0).then_some(&*at.names);
        let shown = own(marks, names).and_then(|own| marks.shows(own));
        if let Some((bounds, shows)) = shown {
            let mark = Mark {
                what,
                bounds,
                shows,
                state,
            };
            self.filter.marks(at, &mark);
        }
    }

    /// What clips has changed, or what it is saved for.
    fn clipped(&mut self, change: impl FnOnce(&mut Marks)) {
        if let Some(marks) = &mut self.marks {
            change(marks);
        }
    }
}

/// What a graphics state says of how colours are made (8.6.8).
const MAKING_COLOURS: [&[u8]; 7] = [b"TR", b"TR2", b"HT", b"BG", b"BG2", b"UCR", b"UCR2"];

/// Has the `Do` at hand in `around` draw `form`.
fn name_form<H>(editor: &DocumentEditor, around: &mut Running<H>, form: ObjRef) -> bool {
    let mut scope = around.scope.borrow_mut();
    let name = scope.bind(editor, b"XObject", &around.drawn, Object::Ref(form));
    around.edits.withdraw();
    around.edits.write(&[Token::Name(name)], b"Do");
    true
}

/// Has the `gs` at hand in `around` set a state that is the one it names but for
/// the group of its soft mask, which is `group`. Whether it could.
fn name_mask<H>(editor: &DocumentEditor, around: &mut Running<H>, group: ObjRef) -> bool {
    let key = editor.intern(b"SMask");
    state_another(editor, around, |state| {
        let mask = Resolve::resolve_key(editor, state, key);
        let mut mask = mask.as_dict().cloned()?;
        mask.insert(editor.intern(b"G"), Object::Ref(group));
        state.insert(key, Object::Dict(mask));
        Some(())
    })
}

/// Has the `gs` at hand in `around` say nothing of how colours are made where those are
/// given, which did nothing.
fn keep_to_shape<H>(editor: &DocumentEditor, around: &mut Running<H>) {
    if around.is_shape {
        state_another(editor, around, |_| None);
    }
}

/// Has the `gs` at hand in `around` set the state that `change` makes of the one it
/// names, and no way of making colours where those are given (8.6.8). Whether that is
/// another.
fn state_another<H>(
    editor: &DocumentEditor,
    around: &mut Running<H>,
    change: impl FnOnce(&mut Dict) -> Option<()>,
) -> bool {
    let mut scope = around.scope.borrow_mut();
    let state = scope.named(editor, b"ExtGState", &around.drawn);
    let state = state.map(|state| Resolve::resolve(editor, &state));
    let Some(mut state) = state.as_deref().and_then(Object::as_dict).cloned() else {
        return false;
    };
    let mut is_another = change(&mut state).is_some();
    if around.is_shape {
        for key in MAKING_COLOURS.map(|key| editor.intern(key)) {
            is_another |= state.contains_key(key);
            state = without(&state, key);
        }
    }
    if !is_another {
        return false;
    }
    let name = scope.bind(editor, b"ExtGState", &around.drawn, Object::Dict(state));
    around.edits.withdraw();
    around.edits.write(&[Token::Name(name)], b"gs");
    true
}

/// `dict` but for `key`.
pub(crate) fn without(dict: &Dict, key: Name) -> Dict {
    let mut kept = Dict::with_capacity(dict.len());
    for (name, value) in dict.iter().filter(|(name, _)| *name != key) {
        kept.insert(*name, value.clone());
    }
    kept
}

impl<F: DrawnFilter> Device for Drawing<'_, F> {
    fn reads_operations(&self) -> bool {
        true
    }

    fn operation(&mut self, operation: &Operation<'_>, state: &GraphicsState) {
        if self.is_over {
            return;
        }
        let depth = usize::try_from(operation.depth).unwrap_or(usize::MAX);
        let has_ended = operation.operator.is_empty();
        if depth > self.nested.len() + self.ignored {
            // A glyph's procedure begins with no more said of it than where it
            // stands.
            let at = self.nested.last_mut().unwrap_or(&mut self.root);
            let placed = self.placed.take();
            let enters = |to_user: &Matrix| to_user.is_finite() && self.filter.enters(at);
            match placed.filter(enters) {
                Some(to_user) => self.enter_glyph(to_user, state),
                None => {
                    if placed.is_some() {
                        self.filter.draws(at, Drawn::Procedure);
                    }
                    self.ignored += 1;
                    self.spending.begin();
                }
            }
        }
        if self.ignored > 0 {
            let at = self.nested.last_mut().unwrap_or(&mut self.root);
            self.filter.passes(at, operation);
            if has_ended {
                self.ignored -= 1;
                self.spending.end(operation.stream, operation.span.end);
            }
            return;
        }
        self.has_run();
        let is_nested = !self.nested.is_empty();
        let at = self.nested.last_mut().unwrap_or(&mut self.root);
        if !at.begun {
            at.begun = true;
            at.stream = unpacked(operation.stream);
        }
        if is_nested {
            at.content.extend_from_slice(operation.written);
        }
        at.edits.at(operation);
        if let Some(Token::Name(name)) = operation.operands.last() {
            at.waits = match operation.operator {
                b"Do" => Some(How::Form),
                b"gs" => Some(How::Mask),
                _ => None,
            };
            if at.waits.is_some() {
                at.drawn.clone_from(name);
            }
        }
        if let Some(marks) = &self.marks {
            at.through = marks.through();
        }
        at.is_told = at.tells(operation);
        match at.is_told {
            true => {
                let mut objects = Objects {
                    view: self.view,
                    editor: &mut *self.editor,
                    versions: &mut *self.versions,
                };
                self.filter.operation(at, operation, state, &mut objects);
            }
            false => at.edits.remove(),
        }
        at.counts(operation);
        if has_ended {
            self.has_run();
            self.leave();
        }
    }

    fn place_glyph(&mut self, to_user: &Matrix) {
        self.placed = (self.ignored == 0 && !self.is_over).then_some(*to_user);
        self.brought = None;
    }

    fn begin_type3_glyph(&mut self, font: u64) {
        self.brought = self.placed.is_some().then_some(font);
    }

    fn show_glyph(&mut self, glyph: &Glyph, state: &GraphicsState) {
        self.paints(|| None, 0.0, state);
        self.marks(Marked::Glyph, state, |marks, names| {
            marks.glyph(glyph, state, names)
        });
        if let Some(to_user) = self.placed.take() {
            let at = self.nested.last_mut().unwrap_or(&mut self.root);
            let drawn = Drawn::Glyph(glyph, to_user, state);
            self.filter.draws(at, drawn);
        }
    }

    fn show_type3_glyph(&mut self, glyph: &Glyph, state: &GraphicsState) {
        self.marks(Marked::Procedure, state, |_, _| Marks::procedure(glyph));
        // Whose procedure was not run, where nothing was said of it.
        if self.placed.take().is_none() {
            return;
        }
        let at = self.nested.last().unwrap_or(&self.root);
        let font = state.text.font.as_deref().unwrap_or_default();
        let procedure = FontSource::type3_glyph(&*at.names, font, glyph.code);
        let procedure = procedure.and_then(|procedure| unpacked(procedure.stream));
        let drawn = match procedure.is_some_and(|stream| self.running().contains(&stream)) {
            true => Drawn::Nothing,
            false => Drawn::Procedure,
        };
        let at = self.nested.last_mut().unwrap_or(&mut self.root);
        self.filter.draws(at, drawn);
    }

    fn fill_path(&mut self, path: &[PathSegment], state: &GraphicsState, _even_odd: bool) {
        self.paints(|| Some(points_of(path)), 0.0, state);
        self.marks(Marked::Filled, state, |_, _| Marks::filled(path));
    }

    fn stroke_path(&mut self, path: &[PathSegment], state: &GraphicsState) {
        // A join reaches the miter limit's share of the pen, and the corner of a cap
        // the diagonal of half of it (8.4.3).
        let pen = state.line_width.abs() * state.miter_limit.max(1.5) / 2.0;
        self.paints(|| Some(points_of(path)), pen, state);
        self.marks(Marked::Stroked, state, |marks, _| {
            marks.stroked(path, state)
        });
    }

    fn clip_path(&mut self, path: &[PathSegment], _state: &GraphicsState, even_odd: bool) {
        let at = self.nested.last_mut().unwrap_or(&mut self.root);
        // Before any operator of its own.
        at.is_boxed |= self.ignored == 0 && !at.begun;
        self.clipped(|marks| marks.clips(path, even_odd));
    }

    fn save_state(&mut self) {
        self.clipped(Marks::save);
    }

    fn restore_state(&mut self) {
        self.clipped(Marks::restore);
    }

    fn begin_text(&mut self) {
        self.clipped(Marks::begin_text);
    }

    fn end_text(&mut self) {
        self.clipped(Marks::end_text);
    }

    fn draw_shading(&mut self, name: &[u8], state: &GraphicsState) {
        self.paints(|| None, 0.0, state);
        self.marks(Marked::Shading, state, |_, names| {
            Marks::shading(name, state, names)
        });
    }

    fn begin_form(&mut self, form: u64, name: &[u8]) -> bool {
        let is_run = self.enter(How::Form, form, |around| around.form_resources(name));
        if is_run {
            self.clipped(Marks::begin_form);
        }
        is_run
    }

    fn end_form(&mut self, _form: u64) {
        self.clipped(Marks::end_stream);
    }

    fn begin_soft_mask(
        &mut self,
        mask: &MaskGroup,
        _bbox: &[PathSegment],
        _state: &GraphicsState,
    ) -> bool {
        let group = mask.form.stream;
        let is_untold = self.ignored > 0;
        let is_run = self.enter(How::Mask, group, |around| around.object_resources(group));
        if is_run {
            self.clipped(|marks| marks.begin_mask(is_untold));
        }
        is_run
    }

    fn end_soft_mask(&mut self) {
        self.clipped(Marks::end_stream);
    }

    /// Taken, so that the state in it is the one its content is painted in
    /// (11.6.6).
    fn begin_group(&mut self, _group: Group, _state: &GraphicsState) -> bool {
        true
    }

    fn draw_image(&mut self, image: &ImageRef, state: &GraphicsState) {
        self.marks(Marked::Image, state, |_, _| Marks::image(state));
        if self.ignored > 0 {
            return;
        }
        let square = corners([0.0, 0.0, 1.0, 1.0]);
        let square = square.map(|(x, y)| state.ctm.apply(x, y));
        self.paints(|| Some(square.to_vec()), 0.0, state);
        let at = self.nested.last_mut().unwrap_or(&mut self.root);
        at.waits = None;
        if let Some(procedure) = &mut at.procedure {
            let dict = at.names.inline_dict(&image.inline_dict);
            if !dict.is_some_and(|dict| image.inline && at.names.is_stencil(&dict)) {
                procedure.draws_colours();
            }
        }
    }

    fn recursion_refused(&mut self) {
        self.is_cyclic = true;
    }
}

#[cfg(test)]
mod tests {
    use tinker_pdf_content::filter::Operations;

    use super::*;
    use crate::content_filter::tests_support::{drawing, stated};
    use crate::subset::tests_support::written_support::authored;
    use crate::{DocumentBuilder, ImageData};

    /// Has as many bytes stand for each `n` as it says, and each image and each shading by
    /// itself have an entry that says it was seen, and keeps what came of each root and which
    /// images stayed.
    struct Grows(usize, Vec<CameTo>, Vec<ObjRef>);

    impl DrawnFilter for Grows {
        type Held = ();

        fn begin(&mut self, _how: How, _around: Option<&mut Running<()>>) {}

        fn operation(
            &mut self,
            at: &mut Running<()>,
            its: &Operation<'_>,
            _: &GraphicsState,
            objects: &mut Objects<'_>,
        ) {
            match (its.operator, its.operands) {
                (b"n", _) => {
                    let grown = |out: &mut Vec<u8>| out.resize(out.len() + self.0, b' ');
                    at.edits.write_with(grown);
                }
                (b"Do", [Token::Name(name)]) => {
                    let (mut dict, _) = at.names().coloured_image(name).expect("an image");
                    let seen = |editor: &DocumentEditor| {
                        dict.insert(editor.intern(b"Seen"), Object::Bool(true));
                        Some(Another::Dict(dict))
                    };
                    let entry = (&b"XObject"[..], &name[..]);
                    let given = objects.another(at, entry, Some([0; 32]), true, seen);
                    let given = given.expect("a name for it");
                    assert!(given.is_made);
                    at.edits.write(&[Token::Name(given.name)], b"Do");
                }
                (b"sh", [Token::Name(name)]) => {
                    let entry = (&b"Shading"[..], &name[..]);
                    let shading = objects.own(at, entry).expect("a shading");
                    let shading = objects.resolve(&shading);
                    let mut dict = shading.as_dict().cloned().expect("a dictionary");
                    let seen = |editor: &DocumentEditor| {
                        dict.insert(editor.intern(b"Seen"), Object::Bool(true));
                        Some(Another::Dict(dict))
                    };
                    let given = objects.another(at, entry, Some([0; 32]), true, seen);
                    let given = given.expect("a name for it");
                    at.edits.write(&[Token::Name(given.name)], b"sh");
                }
                _ => {}
            }
        }

        fn stays(&mut self, objects: &[ObjRef]) {
            self.2.extend_from_slice(objects);
        }

        fn draws(&mut self, _at: &mut Running<()>, _drawn: Drawn<'_>) {}

        fn ran(&mut self, _at: &mut Running<()>, _passed_over: bool) {}

        fn ended(&mut self, (): (), came_to: CameTo, _around: Option<&mut Running<()>>) {
            self.1.push(came_to);
        }
    }

    /// What comes of a page for each of `contents` where each `n` is `each` bytes and
    /// `most` may be written in all, and how long each content is then.
    fn grown(contents: &[&str], each: usize, most: usize) -> (Vec<bool>, Vec<usize>) {
        let mut builder = DocumentBuilder::new();
        for content in contents {
            builder.add_page(100.0, 100.0, |page| {
                page.raw(content.as_bytes());
            });
        }
        let document = authored("pages to grow", builder.finish());
        let mut editor = document.editor();
        let mut filter = Grows(each, Vec::new(), Vec::new());
        let ran = Pass::new(&mut editor).filter_drawn_within(most, None, &mut filter);
        let written = ran.expect("it runs").written;
        let pages = editor.page_refs();
        let of = |(page, came_to): (&ObjRef, &CameTo)| match came_to {
            CameTo::This(of) if of == page => true,
            CameTo::Refused(of) if of == page => false,
            _ => panic!("{came_to:?} of {page:?}"),
        };
        let stands = pages.iter().zip(&filter.1).map(of).collect();
        let bytes = |page: &ObjRef| contents_of(&editor, *page).bytes;
        let grown = |page: &&ObjRef| bytes(page).len() >= each;
        assert_eq!(written.len(), pages.iter().filter(grown).count());
        let lengths = pages.iter().map(|page| bytes(page).trim_ascii_end().len());
        (stands, lengths.collect())
    }

    /// **What would write more than may be stays as it was** ([`MAX_DRAWN_BYTES`]),
    /// and is said to: of four pages, one that writes nothing among them, the third
    /// does not fit, and the last does again.
    #[test]
    fn a_page_that_would_write_more_than_may_be_stays() {
        let (stands, lengths) = grown(&["n", "0 g", "n n", "n g"], 1000, 2_500);
        assert_eq!(stands, [true, true, false, true]);
        assert_eq!(lengths[1..], [3, 3, 1002]);
    }

    /// What stands for an operator, by how many pages were begun.
    struct By<F>(F, usize);

    impl<F: Fn(usize, &[u8], &mut Edits)> DrawnFilter for By<F> {
        type Held = ();

        fn begin(&mut self, _how: How, _around: Option<&mut Running<()>>) {}

        fn operation(
            &mut self,
            at: &mut Running<()>,
            its: &Operation<'_>,
            _: &GraphicsState,
            _: &mut Objects<'_>,
        ) {
            (self.0)(self.1, its.operator, &mut at.edits);
        }

        fn draws(&mut self, _at: &mut Running<()>, _drawn: Drawn<'_>) {}

        fn ran(&mut self, _at: &mut Running<()>, _passed_over: bool) {}

        fn ended(&mut self, (): (), _came_to: CameTo, _around: Option<&mut Running<()>>) {}

        fn page(&mut self, _page: Option<&cos_pages::Page>) {
            self.1 += 1;
        }
    }

    /// **All of a stream counts that changes in part**, for all of it is written: of four
    /// pages that draw one long stream, which comes to something else for each, two fit.
    #[test]
    fn a_stream_that_changes_in_part_counts_whole() {
        let long = format!("{}n", "0 g ".repeat(300));
        let each: &[usize] = &[0];
        let (mut editor, _) = drawing(&[each; 4], &[&long]);
        let mut filter = By(
            |page: usize, operator: &[u8], edits: &mut Edits| {
                if operator == b"n" {
                    edits.write_with(|out| out.resize(out.len() + page, b' '));
                }
            },
            0,
        );
        let ran = Pass::new(&mut editor).filter_drawn_within(2_500, None, &mut filter);
        ran.expect("it runs");
        let stays = |page: &ObjRef| contents_of(&editor, *page).bytes.ends_with(b"n\n");
        let stay: Vec<bool> = editor.page_refs().iter().map(stays).collect();
        assert_eq!(stay, [false, false, true, true]);
    }

    /// Two pages of `contents`, and `forms` that both name, F, G and so on.
    fn two_pages(contents: [&str; 2], forms: &[&str]) -> DocumentEditor {
        let stream = |entries: &str, content: &str| {
            let length = content.len();
            format!("<< {entries} /Length {length} >>\nstream\n{content}\nendstream")
        };
        let named = ('F'..).zip(7..).take(forms.len());
        let named = named.map(|(name, num)| format!("/{name} {num} 0 R"));
        let named = named.collect::<Vec<_>>().join(" ");
        let page = |content: u32| {
            format!(
                "<< /Type /Page /Parent 2 0 R /Contents {content} 0 R /Resources << /XObject \
                 << {named} >> >> >>"
            )
        };
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".to_owned(),
            page(5),
            page(6),
        ];
        objects.extend(contents.map(|content| stream("", content)));
        let form = "/Subtype /Form /BBox [0 0 9 9]";
        objects.extend(forms.iter().map(|content| stream(form, content)));
        DocumentEditor::new(stated(&objects))
    }

    /// **A page that stays draws its forms as they were too**, though next to nothing more may
    /// be written: what that takes may be as much again.
    #[test]
    fn a_page_past_what_may_be_written_draws_its_forms_as_they_were() {
        let form = format!("{}n", "0 g ".repeat(100));
        let mut editor = two_pages(["/F Do n", "/F Do n"], &[&form]);
        let mut filter = By(
            |_: usize, operator: &[u8], edits: &mut Edits| {
                if operator == b"n" {
                    edits.write_with(|out| out.resize(out.len() + 1_000, b' '));
                }
            },
            0,
        );
        // A little more than what the first page and its form come to.
        let most = 2_000 + form.len() + 200;
        let ran = Pass::new(&mut editor).filter_drawn_within(most, None, &mut filter);
        ran.expect("it runs");
        let pages = editor.page_refs();
        let stays = |page: &ObjRef| contents_of(&editor, *page).bytes.ends_with(b"n\n");
        assert_eq!([stays(&pages[0]), stays(&pages[1])], [false, true]);
        let drawn = |page: &ObjRef| {
            let content = contents_of(&editor, *page).bytes;
            let mut operations = Operations::new(&content);
            let operation = operations.next_operation().expect("it draws the form");
            let [Token::Name(name)] = operation.operands else {
                panic!("{:?}", operation.operands);
            };
            let resources = editor.page_resources(*page).expect("its resources");
            let named = resources.get(Name::XOBJECT).and_then(Object::as_dict);
            let form = named.and_then(|named| named.get_ref(editor.intern(name)));
            editor
                .stream_bytes(form.expect("a form"))
                .expect("its content")
        };
        assert!(drawn(&pages[0]).len() > 1_000);
        assert_eq!(drawn(&pages[1]), form.as_bytes());
    }

    /// Where that takes more yet the run is refused, for a page would draw what a form is for
    /// another; and nothing of it is written.
    #[test]
    fn a_page_that_cannot_stay_is_an_error() {
        let long = "0 g ".repeat(250);
        let forms = [&long[..]; 3];
        let ran = |second: &str| {
            let mut editor = two_pages(["/F Do /G Do /H Do", second], &forms);
            let mut filter = By(
                |_: usize, operator: &[u8], edits: &mut Edits| match operator {
                    b"g" => edits.remove(),
                    b"n" => edits.write_with(|out| out.resize(out.len() + 2_000, b' ')),
                    _ => {}
                },
                0,
            );
            let ran = Pass::new(&mut editor).filter_drawn_within(1_100, None, &mut filter);
            (ran.map(|applied| applied.written.len()), editor.is_dirty())
        };
        assert_eq!(ran("/F Do /G Do /H Do"), (Ok(3), true));
        let (refused, is_dirty) = ran("/F Do /G Do /H Do n");
        assert!(!is_dirty);
        assert!(
            matches!(refused, Err(FilterError::TooLarge { bytes }) if bytes > 2_200),
            "{refused:?}"
        );
    }

    /// **And it draws what it drew** where that is something else for another page: an image
    /// is there as it was in a copy, one for all that have it so, and the filter hears of it.
    #[test]
    fn a_page_that_stays_draws_its_images_as_they_were() {
        let mut builder = DocumentBuilder::new();
        let grey = ImageData::Gray8 {
            width: 2,
            height: 1,
            data: &[0, 200],
        };
        assert!(builder.add_image(b"Im", &grey));
        for content in ["/Im Do", "n n n /Im Do", "/Im Do n n n /Im Do", "/Im Do n"] {
            builder.add_page(100.0, 100.0, |page| {
                page.image(b"Im", 0.0, 0.0, 9.0, 9.0);
                page.raw(content.as_bytes());
            });
        }
        let document = authored("pages of an image", builder.finish());
        let mut editor = document.editor();
        let mut filter = Grows(1_000, Vec::new(), Vec::new());
        let ran = Pass::new(&mut editor).filter_drawn_within(2_500, None, &mut filter);
        ran.expect("it runs");
        let Grows(_, came_to, stayed) = filter;
        let stands = came_to
            .iter()
            .map(|came_to| matches!(came_to, CameTo::This(_)));
        let stands: Vec<bool> = stands.collect();
        assert_eq!(stands, [true, false, false, true]);
        let image = stayed.first().copied().expect("two pages stayed");
        assert_eq!(stayed, [image; 5]);

        let saved = editor.save(&crate::WriteOptions::default());
        let saved = authored("pages of two images", saved);
        let editor = saved.editor();
        let seen = editor.intern(b"Seen");
        let mut images = HashSet::new();
        for (page, stands) in editor.page_refs().into_iter().zip(stands) {
            let resources = editor.page_resources(page).expect("its resources");
            let names = resources.get(Name::XOBJECT).and_then(Object::as_dict);
            let content = contents_of(&editor, page).bytes;
            let mut operations = Operations::new(&content);
            let mut count = 0;
            while let Some(operation) = operations.next_operation() {
                let (b"Do", [Token::Name(name)]) = (operation.operator, operation.operands) else {
                    continue;
                };
                let image = names.and_then(|names| names.get_ref(editor.intern(name)));
                let image = image.expect("it names an image");
                let object = editor.get(image).expect("which is there");
                let dict = object.as_dict().expect("and has a dictionary");
                assert_eq!(dict.contains_key(seen), stands);
                images.insert(image);
                count += 1;
            }
            assert!(count > 1);
        }
        assert_eq!(images.len(), 2);
    }

    /// The same of its shadings, whatever names one: the resources, a pattern that is an
    /// object or is written there, by one that is a dictionary or a stream.
    #[test]
    fn a_page_that_stays_draws_its_shadings_as_they_were() {
        let page = |content: u32| {
            let patterns = "/P 10 0 R /Q << /PatternType 2 /Shading 8 0 R >> /R 11 0 R";
            format!(
                "<< /Type /Page /Parent 2 0 R /Contents {content} 0 R /Resources << /Pattern \
                 << {patterns} >> /Shading << /A 8 0 R /B 9 0 R /C << /ShadingType 2 >> >> >> >>"
            )
        };
        let content = |content: &str| {
            let length = content.len();
            format!("<< /Length {length} >>\nstream\n{content}\nendstream")
        };
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".to_owned(),
            page(5),
            page(6),
            content("/A sh /B sh"),
            content("n n n /A sh /B sh"),
            "null".to_owned(),
            "<< /ShadingType 2 /First true >>".to_owned(),
            "<< /ShadingType 4 /Length 2 >>\nstream\nAB\nendstream".to_owned(),
            "<< /PatternType 2 /Shading 9 0 R >>".to_owned(),
            // One that is not of a shading is what it was.
            "<< /PatternType 1 /Length 0 >>\nstream\n\nendstream".to_owned(),
        ];
        let mut editor = DocumentEditor::new(stated(&objects));
        let mut filter = Grows(1_000, Vec::new(), Vec::new());
        let ran = Pass::new(&mut editor).filter_drawn_within(2_500, None, &mut filter);
        ran.expect("it runs");
        let [.., CameTo::This(_), CameTo::Refused(_)] = filter.1[..] else {
            panic!("{:?}", filter.1);
        };

        let seen = editor.intern(b"Seen");
        let pages = editor.page_refs();
        // By the page, whether what each of its resources paints is as it was.
        let stands = pages.into_iter().map(|page| {
            let resources = editor.page_resources(page).expect("its resources");
            let of = |category: Name, name: &[u8]| {
                let names = resources.get(category).and_then(Object::as_dict);
                let value = names.and_then(|names| names.get(editor.intern(name)));
                let object = editor.resolve(value.expect("a name"));
                object.as_dict().cloned().expect("a dictionary")
            };
            let [first, second] = [&b"A"[..], b"B"].map(|name| of(Name::SHADING, name));
            let through = [&b"P"[..], b"Q"].map(|name| {
                let pattern = of(Name::PATTERN, name);
                let shading = editor.resolve(pattern.get(Name::SHADING).expect("a shading"));
                shading.as_dict().cloned().expect("a dictionary")
            });
            assert_eq!(of(Name::SHADING, b"C").len(), 1);
            assert_eq!(of(Name::PATTERN, b"R").get(seen), None);
            let mut shadings = [first, second].into_iter().chain(through);
            [(); 4].map(|()| shadings.next().is_some_and(|dict| dict.get(seen).is_none()))
        });
        let stands: Vec<[bool; 4]> = stands.collect();
        assert_eq!(stands, [[false; 4], [true; 4]]);
        // The data of the one that is a stream is there twice.
        let data = |num: u32| editor.stream_bytes(ObjRef::new(num, 0));
        let is_copy = |num: &u32| data(*num).is_some_and(|data| data == *b"AB");
        assert_eq!((1..30).filter(is_copy).count(), 2);
    }

    /// Has everything stay that it reaches.
    struct Reaches;

    impl DrawnFilter for Reaches {
        type Held = ();

        fn begin(&mut self, _how: How, _around: Option<&mut Running<()>>) {}

        fn operation(
            &mut self,
            _at: &mut Running<()>,
            _its: &Operation<'_>,
            _: &GraphicsState,
            _: &mut Objects<'_>,
        ) {
        }

        fn draws(&mut self, _at: &mut Running<()>, _drawn: Drawn<'_>) {}

        fn ran(&mut self, _at: &mut Running<()>, _passed_over: bool) {}

        fn ended(&mut self, (): (), _came_to: CameTo, _around: Option<&mut Running<()>>) {}

        fn reaches_all(&self) -> bool {
            true
        }
    }

    /// **What brings no resources is copied within what may be written**, and where all its
    /// copies would come to more nothing is written at all: the cell of a pattern that three
    /// pages name, whose name is the same in two of them.
    #[test]
    fn what_brings_no_resources_is_copied_within_a_bound() {
        let cell = format!("/Own cs {}", "0 0 1 1 re f ".repeat(100));
        let pages = ["/DeviceRGB", "/DeviceCMYK", "/DeviceRGB"].map(|space| {
            format!(
                "<< /Type /Page /Parent 2 0 R /Resources << /ColorSpace << /Own {space} >> \
                 /Pattern << /P 6 0 R >> >> >>"
            )
        });
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] >>".to_owned(),
            pages[0].clone(),
            pages[1].clone(),
            pages[2].clone(),
            format!(
                "<< /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 9 9] /XStep 9 /YStep 9 \
                 /Length {} >>\nstream\n{cell}\nendstream",
                cell.len()
            ),
        ];
        let document = stated(&objects);
        let run = |most: usize| {
            let mut editor = DocumentEditor::new(Arc::clone(&document));
            let ran = Pass::new(&mut editor).filter_drawn_within(most, None, &mut Reaches);
            (ran.map(|applied| applied.written.len()), editor.is_dirty())
        };
        // The copy, and the page that names it.
        assert_eq!(run(2 * cell.len()), (Ok(2), true));
        let (refused, is_dirty) = run(cell.len());
        assert!(!is_dirty);
        assert!(
            matches!(refused, Err(FilterError::TooLarge { bytes }) if bytes > cell.len()),
            "{refused:?}"
        );
    }

    /// And so does one stream that would grow by more than one may.
    #[test]
    fn a_page_that_would_grow_by_more_than_one_may_stays() {
        let each = MAX_REPLACED_BYTES / 2 + 2;
        let (stands, lengths) = grown(&["n g", "n n"], each, MAX_DRAWN_BYTES);
        assert_eq!((stands, lengths), (vec![true, false], vec![each + 2, 3]));
    }
}
