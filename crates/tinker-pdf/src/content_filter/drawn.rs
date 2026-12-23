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

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use tinker_pdf_content::filter::Edits;
use tinker_pdf_content::splice::{self, splice, Replacement, MAX_REPLACED_BYTES};
use tinker_pdf_content::{
    interpret_appearance, AppearanceForm, Device, Glyph, GraphicsState, Group, ImageRef, MaskGroup,
    Matrix, NestedSpending, Operation, PathSegment, Token,
};
use tinker_pdf_cos::pages::{self as cos_pages, Contents};
use tinker_pdf_cos::{CosDocument, Dict, Name, ObjRef, Object, Resolve, StreamData};
use tinker_pdf_crypto::sha2::sha256;

use super::{contents_of, FilterError, PageWritten, Pass};
use crate::drawers::{Drawers, Way};
use crate::fonts::Faces;
use crate::nested::Nested;
use crate::page_objects::scope::{Resources, Scope};
use crate::page_objects::write::PartsWritten;
use crate::page_objects::Applied;
use crate::redact::plain_stream_dict;
use crate::resources::{Operation as Reading, PageResources};
use crate::DocumentEditor;

/// The most a run over everything a document draws may write, in bytes, all its
/// streams together.
///
/// One stream may write [`MAX_REPLACED_BYTES`] more than it held, and nothing bounds
/// how many there are but the size of the file: a page is seventy bytes of it where
/// it names the content of another, and is written for itself where its resources
/// are others. A page that would pass this stays as it was with all it draws, and
/// so does a stream that runs by itself; what comes after is written where it fits.
///
/// | | Bytes written |
/// | --- | --- |
/// | The most any fixture in this repository writes | 12 432 |
/// | A 200-page comic, whose pages show an image and no text | 0 |
/// | A dense 200-page fixed document, 2 000 elements a page, each a glyph drawn as its outline | 256 000 000 |
/// | A 300-page reflowable book, 2 500 glyphs a page, each drawn as its outline | 480 000 000 |
/// | **This cap** | **1 GiB** |
///
/// A glyph's outline is twenty segments, most of them curves of three points, and
/// an operator that places it: 640 bytes. The fixtures' figure is three fonts' text
/// in three rendering modes; the test that fires the cap lowers it.
pub const MAX_DRAWN_BYTES: usize = 16 * MAX_REPLACED_BYTES;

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
    /// stand after an operator that draws a stream is written once it has.
    fn operation(
        &mut self,
        at: &mut Running<Self::Held>,
        operation: &Operation<'_>,
        state: &GraphicsState,
    );

    /// The operator at hand draws `drawn`.
    fn draws(&mut self, at: &mut Running<Self::Held>, drawn: Drawn<'_>);

    /// The operator at hand has run, with everything it draws; where `passed_over`
    /// it asks for a form that was not run, past what the interpreter runs.
    fn ran(&mut self, at: &mut Running<Self::Held>, passed_over: bool);

    /// Whether a root is to stay as it was with all it draws, whatever was said of
    /// their operators: `held` is what was held of it once it has run.
    fn declines(&self, held: &Self::Held) -> bool {
        let _ = held;
        false
    }

    /// The stream has ended, and `came_to` is what came of it.
    fn ended(
        &mut self,
        held: Self::Held,
        came_to: CameTo,
        around: Option<&mut Running<Self::Held>>,
    );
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
    /// As the form of a `Do` (8.10.1).
    Form,
    /// As the group of the soft mask a `gs` sets (11.6.5.2).
    Mask,
}

/// What an operator draws.
pub(crate) enum Drawn<'a> {
    /// A glyph of a font with a program, in the state it is shown in: the matrix
    /// takes it from its em square to the space of the stream
    /// ([`Device::place_glyph`]).
    Glyph(&'a Glyph, Matrix, &'a GraphicsState),
    /// A glyph of a Type 3 font (9.6.5). Its procedure, and what that draws, is
    /// left as it is.
    Procedure,
}

/// What came of a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CameTo {
    /// Something it came to nowhere before. It is this page or this stream.
    New(ObjRef),
    /// What it came to where it was drawn before.
    Known,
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
    scope: SharedScope,
    brings: bool,
    begun: bool,
    /// The name the operator at hand draws a form or sets a state by.
    drawn: Vec<u8>,
    /// How that operator may run a stream, where it has run none.
    waits: Option<How>,
}

/// What a stream comes to in one drawing.
struct Made {
    /// Its bytes, and its resources where something is added to them.
    data: Vec<u8>,
    resources: Option<Dict>,
    /// Whether either is another than it was.
    is_changed: bool,
    /// What is added to the resources, spelled.
    added: Vec<u8>,
}

/// What tells what a stream comes to from the rest; `None` is what it was.
type Key = Option<[u8; 32]>;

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
struct Versions {
    /// By the stream and by what it came to, the object that is that.
    made: HashMap<u32, HashMap<Key, ObjRef>>,
    /// The streams that run by themselves, which is what their objects hold.
    alone: HashSet<u32>,
    /// For the pass over one page: that page, and what draws each form.
    only: Option<(ObjRef, Drawers)>,
    /// How many bytes were written, and how many may be.
    bytes: usize,
    most: usize,
}

/// One thing a stream came to, to be written once what draws it is known to be.
struct Settled {
    of: ObjRef,
    key: Key,
    to: ObjRef,
    /// `None` where the object is what it was.
    made: Option<Made>,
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
    resources: Dict,
}

/// A root as it ran.
struct Ran<H> {
    held: H,
    settled: Vec<Settled>,
    /// Whether something that draws itself was drawn, and something as a copy.
    is_loose: bool,
    /// What replaces what of it; `None` where that is refused.
    made: Option<Vec<Replacement>>,
    scope: SharedScope,
}

/// The scope of a stream, which is that of each stream it draws that brings no
/// resources.
type SharedScope = Rc<RefCell<Scope>>;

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
        let view = self.view()?;
        let mut applied = Applied::default();
        let mut nested = Nested::default();
        let (mut alone, mut named) = (Vec::new(), Vec::new());
        for page in self.editor.page_refs() {
            for (way, stream) in nested.reached(self.editor, page) {
                match way {
                    Way::Cell | Way::Appearance => alone.push(stream),
                    Way::Invoked | Way::Masks => named.push(stream),
                    // Of the text that shows it.
                    Way::Glyph => {}
                }
            }
        }
        let mut versions = Versions::new(most, None);
        self.each_alone(&view, &alone, faces, filter, &mut versions, &mut applied);
        let pages = self.every_page(|pass, index, page| {
            let at = (&view, index, page);
            pass.drawn_page(at, faces, filter, &mut versions, &mut applied)
        });
        applied.written.extend(pages.written);
        for stream in named {
            if !versions.made.contains_key(&stream.num) {
                self.drawn_alone(&view, stream, faces, filter, &mut versions, &mut applied);
            }
        }
        Ok(applied)
    }

    /// [`Pass::filter_drawn`] over page `index` alone and what that draws: what
    /// other pages draw too is copied for it, but for a pattern's cell and an
    /// appearance, which are drawn the same everywhere.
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
        let mut applied = Applied::default();
        let reached = Nested::default().reached(self.editor, page).into_iter();
        let alone = reached.filter(|(way, _)| matches!(way, Way::Cell | Way::Appearance));
        let alone: Vec<ObjRef> = alone.map(|(_, stream)| stream).collect();
        let only = Some((page, Drawers::read(self.editor)));
        let mut versions = Versions::new(MAX_DRAWN_BYTES, only);
        self.each_alone(&view, &alone, faces, filter, &mut versions, &mut applied);
        let at = (&view, index, page);
        let written = self.drawn_page(at, faces, filter, &mut versions, &mut applied);
        self.write_page(page, written, &mut applied);
        Ok(applied)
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
        if read.is_none() || content.parts.iter().any(|(_, span)| span.is_none()) {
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
        let root = Root {
            of: page,
            how: How::Page,
            content: &content.bytes,
            joints: joints(&content),
            identity: 0,
            names: Arc::new(PageResources::new_in(view, &read, faces, reading)),
            resources: read.resources.unwrap_or_default(),
        };
        let (with, scope) = self.run_root(view, &root, filter, versions, applied);
        // Where that is refused the run was.
        let parts = PartsWritten::of(&content, &with).unwrap_or_default();
        let resources = scope.borrow().changed(self.editor);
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
        streams: &[ObjRef],
        faces: Option<&Arc<Faces>>,
        filter: &mut F,
        versions: &mut Versions,
        applied: &mut Applied,
    ) {
        // Known before the first is run, which may draw another as a form.
        versions.alone = streams.iter().map(|stream| stream.num).collect();
        let mut run = HashSet::new();
        for stream in streams.iter().filter(|stream| run.insert(stream.num)) {
            self.drawn_alone(view, *stream, faces, filter, versions, applied);
        }
    }

    fn drawn_alone<F: DrawnFilter>(
        &mut self,
        view: &Arc<CosDocument>,
        stream: ObjRef,
        faces: Option<&Arc<Faces>>,
        filter: &mut F,
        versions: &mut Versions,
        applied: &mut Applied,
    ) {
        let Some(content) = self.editor.stream_bytes(stream) else {
            let held = filter.begin(How::Alone, None);
            filter.ended(held, CameTo::Unread(stream), None);
            return;
        };
        versions.alone.insert(stream.num);
        let resources = self.brings(stream);
        let reading = Reading::new(self.editor.work().cloned()).reporting_no_glyphs();
        let root = Root {
            of: stream,
            how: How::Alone,
            content: &content,
            joints: Vec::new(),
            identity: packed(stream),
            names: Arc::new(PageResources::over(view, resources.clone(), faces, reading)),
            resources: resources.map(Arc::unwrap_or_clone).unwrap_or_default(),
        };
        let (with, scope) = self.run_root(view, &root, filter, versions, applied);
        let made = Made::of(self.editor, content, &with, Some(&scope.borrow()));
        let made = made.filter(|made| made.is_changed);
        let of = versions.made.entry(stream.num).or_default();
        of.insert(made.as_ref().and_then(Made::key), stream);
        if let Some(made) = made {
            put(self.editor, view, (stream, stream), made);
            applied.written.push(stream);
        }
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
        let before = versions.bytes;
        let mut ran = self.run_whole(root, filter, versions);
        ran.made = ran.made.filter(|_| !filter.declines(&ran.held));
        let came_to = match &ran.made {
            Some(_) => CameTo::New(root.of),
            None => CameTo::Refused(root.of),
        };
        filter.ended(ran.held, came_to, None);
        let (settled, made, scope) = match ran.made {
            Some(made) => (ran.settled, made, ran.scope),
            None => {
                versions.forget(&ran.settled);
                versions.bytes = before;
                // It stays as it was, whatever others have what it draws be.
                let ran = self.run_whole(root, &mut Nothing, versions);
                (ran.settled, ran.made.unwrap_or_default(), ran.scope)
            }
        };
        for Settled { of, to, made, .. } in settled {
            if let Some(made) = made {
                put(self.editor, view, (of, to), made);
                applied.written.push(to);
            }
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
        root: &Root<'_>,
        filter: &mut F,
        versions: &mut Versions,
    ) -> Ran<F::Held> {
        let before = versions.bytes;
        let ran = self.run_drawn(root, filter, versions, false);
        if !ran.is_loose {
            return ran;
        }
        versions.forget(&ran.settled);
        versions.bytes = before;
        self.run_drawn(root, filter, versions, true)
    }

    fn run_drawn<F: DrawnFilter>(
        &mut self,
        root: &Root<'_>,
        filter: &mut F,
        versions: &mut Versions,
        cuts: bool,
    ) -> Ran<F::Held> {
        let held = filter.begin(root.how, None);
        let (names, resources) = (Arc::clone(&root.names), root.resources.clone());
        let mut running = Running::new(root.how, held, names, resources);
        running.edits = Edits::in_parts(root.joints.clone());
        let work = self.editor.work().cloned();
        let mut drawing = Drawing {
            filter,
            editor: self.editor,
            versions,
            root: running,
            nested: Vec::new(),
            ignored: 0,
            placed: None,
            spending: NestedSpending::default(),
            settled: Vec::new(),
            cuts,
            is_cyclic: false,
            is_copied: false,
            is_over: false,
        };
        let form = AppearanceForm {
            stream: root.identity,
            ..AppearanceForm::default()
        };
        let (space, work) = (Matrix::IDENTITY, work.as_deref());
        interpret_appearance(root.content, space, &form, &mut drawing, &*root.names, work);
        let Drawing {
            root: running,
            spending,
            settled,
            is_cyclic,
            is_copied,
            is_over,
            ..
        } = drawing;
        let fits = |made: &Vec<Replacement>| {
            let taken: usize = made.iter().map(|one| one.span.len()).sum();
            let given: usize = made.iter().map(|one| one.with.len()).sum();
            versions.bytes = versions.bytes.saturating_add(given);
            let length = root.content.len().saturating_sub(taken);
            let is_let = splice::check(root.content.len(), made).is_ok();
            let is_run = spending.fits(length.saturating_add(given));
            is_let && is_run && versions.bytes <= versions.most
        };
        let made = running.edits.finish().ok();
        Ran {
            held: running.held,
            settled,
            is_loose: is_cyclic && is_copied && !cuts,
            made: made.filter(|_| !is_over).filter(fits),
            scope: running.scope,
        }
    }
}

impl Versions {
    fn new(most: usize, only: Option<(ObjRef, Drawers)>) -> Versions {
        Versions {
            made: HashMap::new(),
            alone: HashSet::new(),
            only,
            bytes: 0,
            most,
        }
    }

    /// Lets go of what is in `settled`, none of which was written.
    fn forget(&mut self, settled: &[Settled]) {
        for Settled { of, key, .. } in settled {
            if let Entry::Occupied(mut known) = self.made.entry(of.num) {
                known.get_mut().remove(key);
                if known.get().is_empty() {
                    known.remove();
                }
            }
        }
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
    fn new(how: How, held: H, names: Arc<PageResources>, resources: Dict) -> Running<H> {
        let scope = Scope::new(Rc::new(Resources::new(resources)));
        Running {
            held,
            edits: Edits::new(),
            names,
            how,
            stream: None,
            content: Vec::new(),
            scope: Rc::new(RefCell::new(scope)),
            brings: true,
            begun: false,
            drawn: Vec::new(),
            waits: None,
        }
    }
}

/// Puts `made`, what `of` comes to, in the object `to`, with what the dictionary
/// of `of` states beside its content.
fn put(editor: &mut DocumentEditor, view: &CosDocument, (of, to): (ObjRef, ObjRef), made: Made) {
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
struct Nothing;

impl DrawnFilter for Nothing {
    type Held = ();

    fn begin(&mut self, _how: How, _around: Option<&mut Running<()>>) {}

    fn operation(&mut self, _: &mut Running<()>, _: &Operation<'_>, _: &GraphicsState) {}

    fn draws(&mut self, _at: &mut Running<()>, _drawn: Drawn<'_>) {}

    fn ran(&mut self, _at: &mut Running<()>, _passed_over: bool) {}

    fn ended(&mut self, (): (), _came_to: CameTo, _around: Option<&mut Running<()>>) {}
}

/// The device a run reports to.
struct Drawing<'r, F: DrawnFilter> {
    filter: &'r mut F,
    editor: &'r mut DocumentEditor,
    versions: &'r mut Versions,
    /// The stream begun on, and those it draws, each drawn by the one before it.
    root: Running<F::Held>,
    nested: Vec<Running<F::Held>>,
    /// How many streams run inside those that are left as they are: a glyph's
    /// procedure, and what that draws.
    ignored: usize,
    /// Where the glyph stands that is about to be drawn.
    placed: Option<Matrix>,
    spending: NestedSpending,
    settled: Vec<Settled>,
    /// Whether what draws a stream in itself is taken out ([`Pass::run_whole`]);
    /// whether there was any, and whether something is drawn as a copy.
    cuts: bool,
    is_cyclic: bool,
    is_copied: bool,
    /// Whether more was written than may be, or something could not be: the root
    /// is refused, and nothing more is asked of it.
    is_over: bool,
}

impl<F: DrawnFilter> Drawing<'_, F> {
    /// Has the operator at hand draw a stream `how`, whose names stand in `names`
    /// where it brings some. Whether it is run.
    fn enter(
        &mut self,
        how: How,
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
                let own = names.dictionary().cloned().unwrap_or_default();
                Running::new(how, held, names, own)
            }
            None => Running {
                scope: Rc::clone(&around.scope),
                brings: false,
                ..Running::new(how, held, Arc::clone(&around.names), Dict::new())
            },
        };
        self.spending.begin();
        self.nested.push(running);
        true
    }

    /// The operator at hand has run.
    fn has_run(&mut self) {
        let at = self.nested.last_mut().unwrap_or(&mut self.root);
        if !at.begun {
            return;
        }
        let waits = at.waits.take();
        if let Some(how) = waits.filter(|_| self.cuts && self.is_cyclic) {
            self.cut(how);
        }
        let at = self.nested.last_mut().unwrap_or(&mut self.root);
        self.filter.ran(at, waits == Some(How::Form));
    }

    /// Has the operator at hand, which ran nothing, ask for no stream that is
    /// running.
    fn cut(&mut self, how: How) {
        let running = [&self.root].into_iter().chain(&self.nested);
        let running: Vec<ObjRef> = running.filter_map(|running| running.stream).collect();
        let is_running = |object: Object| matches!(object, Object::Ref(r) if running.contains(&r));
        let at = self.nested.last_mut().unwrap_or(&mut self.root);
        if how == How::Mask {
            let key = self.editor.intern(b"SMask");
            let mask = |state: &mut Dict| {
                let mask = Resolve::resolve_key(self.editor, state, key);
                let group = mask.as_dict()?.get(self.editor.intern(b"G"))?.clone();
                is_running(group).then(|| *state = without(state, key))
            };
            state_another(self.editor, at, mask);
            return;
        }
        let form = at.scope.borrow().named(self.editor, b"XObject", &at.drawn);
        if form.is_some_and(is_running) {
            at.edits.withdraw();
        }
    }

    /// A glyph was drawn that is a procedure.
    fn has_drawn_a_procedure(&mut self) {
        if self.placed.take().is_some() {
            let at = self.nested.last_mut().unwrap_or(&mut self.root);
            self.filter.draws(at, Drawn::Procedure);
        }
    }

    /// The stream at hand has ended: what draws it here is made to draw what it
    /// comes to.
    fn leave(&mut self) {
        let Some(running) = self.nested.pop() else {
            return;
        };
        let scope = running.scope.borrow();
        let with = running.edits.finish().ok();
        let made = with.and_then(|with| {
            let scope = running.brings.then_some(&*scope);
            Made::of(self.editor, running.content, &with, scope)
        });
        drop(scope);
        let length = made.as_ref().map_or(0, |made| made.data.len());
        let settled = made.and_then(|made| match running.stream {
            Some(of) => self.settle(of, made).map(|(to, is_new)| (of, to, is_new)),
            None => None,
        });
        let Some((of, to, is_new)) = settled else {
            self.is_over = true;
            return;
        };
        self.spending.end(packed(to), length);
        self.is_copied |= to != of;
        let around = self.nested.last_mut().unwrap_or(&mut self.root);
        let is_named = to == of
            || match running.how {
                How::Mask => name_mask(self.editor, around, to),
                _ => name_form(self.editor, around, to),
            };
        self.is_over |= !is_named;
        let came_to = match is_new {
            true => CameTo::New(to),
            false => CameTo::Known,
        };
        self.filter.ended(running.held, came_to, Some(around));
    }

    /// The object that is `made`, what `of` comes to in this drawing, and whether
    /// that is new: the first thing `of` comes to it is itself, unless something
    /// else than what is run draws it. `None` where more would be written than may
    /// be.
    fn settle(&mut self, of: ObjRef, made: Made) -> Option<(ObjRef, bool)> {
        let versions = &mut *self.versions;
        // Its object holds what it comes to by itself, which may not be known yet.
        let is_alone = versions.alone.contains(&of.num);
        let known = match versions.made.entry(of.num) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(place) => {
                let elsewhere = versions.only.as_mut().is_some_and(|(page, drawers)| {
                    let is_run = |way| way != Way::Glyph;
                    drawers.elsewhere(of, *page, is_run).unwrap_or(true)
                });
                let mut known = HashMap::new();
                if elsewhere && !is_alone {
                    known.insert(None, of);
                }
                place.insert(known)
            }
        };
        let key = made.key();
        if let Some(object) = known.get(&key) {
            return Some((*object, false));
        }
        let to = match known.is_empty() && !is_alone {
            true => of,
            false => self.editor.allocate(),
        };
        known.insert(key, to);
        let made = Some(made).filter(|made| made.is_changed || to != of);
        let written = made.as_ref().map_or(0, |made| made.data.len());
        versions.bytes = versions.bytes.saturating_add(written);
        self.settled.push(Settled { of, key, to, made });
        (versions.bytes <= versions.most).then_some((to, true))
    }
}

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

/// Has the `gs` at hand in `around` set the state that `change` makes of the one it
/// names. Whether that made one.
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
    if change(&mut state).is_none() {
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
            self.has_drawn_a_procedure();
            self.ignored += 1;
            self.spending.begin();
        }
        if self.ignored > 0 {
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
        self.filter.operation(at, operation, state);
        if has_ended {
            self.has_run();
            self.leave();
        }
    }

    fn place_glyph(&mut self, to_user: &Matrix) {
        self.placed = (self.ignored == 0 && !self.is_over).then_some(*to_user);
    }

    fn show_glyph(&mut self, glyph: &Glyph, state: &GraphicsState) {
        if let Some(to_user) = self.placed.take() {
            let at = self.nested.last_mut().unwrap_or(&mut self.root);
            let drawn = Drawn::Glyph(glyph, to_user, state);
            self.filter.draws(at, drawn);
        }
    }

    fn show_type3_glyph(&mut self, _glyph: &Glyph, _state: &GraphicsState) {
        // Whose procedure was not run, where nothing was said of it.
        self.has_drawn_a_procedure();
    }

    fn begin_form(&mut self, _id: u64, name: &[u8]) -> bool {
        self.enter(How::Form, |around| around.form_resources(name))
    }

    fn begin_soft_mask(
        &mut self,
        mask: &MaskGroup,
        _bbox: &[PathSegment],
        _state: &GraphicsState,
    ) -> bool {
        let group = mask.form.stream;
        self.enter(How::Mask, |around| around.object_resources(group))
    }

    /// Taken, so that the state in it is the one its content is painted in
    /// (11.6.6).
    fn begin_group(&mut self, _group: Group, _state: &GraphicsState) -> bool {
        true
    }

    fn draw_image(&mut self, _image: &ImageRef, _state: &GraphicsState) {
        if self.ignored == 0 {
            let at = self.nested.last_mut().unwrap_or(&mut self.root);
            at.waits = None;
        }
    }

    fn recursion_refused(&mut self) {
        self.is_cyclic = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subset::tests_support::written_support::authored;
    use crate::DocumentBuilder;

    /// Has as many bytes stand for each `n` as it says, and keeps what came of each
    /// root.
    struct Grows(usize, Vec<CameTo>);

    impl DrawnFilter for Grows {
        type Held = ();

        fn begin(&mut self, _how: How, _around: Option<&mut Running<()>>) {}

        fn operation(&mut self, at: &mut Running<()>, its: &Operation<'_>, _: &GraphicsState) {
            if its.operator == b"n" {
                at.edits
                    .write_with(|out| out.resize(out.len() + self.0, b' '));
            }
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
        let mut filter = Grows(each, Vec::new());
        let ran = Pass::new(&mut editor).filter_drawn_within(most, None, &mut filter);
        let written = ran.expect("it runs").written;
        let pages = editor.page_refs();
        let of = |(page, came_to): (&ObjRef, &CameTo)| match came_to {
            CameTo::New(of) if of == page => true,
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

    /// And so does one stream that would grow by more than one may.
    #[test]
    fn a_page_that_would_grow_by_more_than_one_may_stays() {
        let each = MAX_REPLACED_BYTES / 2 + 2;
        let (stands, lengths) = grown(&["n g", "n n"], each, MAX_DRAWN_BYTES);
        assert_eq!((stands, lengths), (vec![true, false], vec![each + 2, 3]));
    }
}
