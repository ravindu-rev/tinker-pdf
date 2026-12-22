//! The state something was drawn in, made again where it is drawn anew
//! (`docs/design/page-objects.md`, "An edit list"): what the place has otherwise
//! than the object, parameter by parameter, and of those only what the object
//! is drawn by.
//!
//! A colour is made again by the operators that set it, a soft mask by its `gs`
//! and a clip by the path it was made of, each under the matrix it ran under;
//! what is a number or a name of its own, by its value; and what only a graphics
//! state sets, by the `gs` that set it, where one set all that is wanted, or by
//! an `/ExtGState` of the entries that did.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use tinker_pdf_content::objects::{
    self, ClipSource, DrawnState, ObjectKind, PathOperators, SetBy, SetOperator, StreamObjects,
};
use tinker_pdf_content::{
    named_resource, resources_named, state_after, write_operation, FontSource, GraphicsState,
    LineCap, LineJoin, Matrix, RenderingIntent, SoftMask, StateParameters, TextRenderMode, Token,
};
use tinker_pdf_cos::{Dict, FontKind, Object, Resolve};

use super::parameters::{adopt, same, taken, Colour, Parameter, Parameters, STATES};
use super::read::Source;
use super::remove::neighbours;
use super::state::{carrying, write_dash};
use super::text::{begins, shown_from};
use super::write::{write_matrix, Scope};
use super::{EditError, ObjectId, Tie};
use crate::resources::PageResources;
use crate::vector::PathSegment;
use crate::{fonts, DocumentEditor};

use Parameter as P;

/// A stream something is drawn by: the page's content, or a form's that an
/// object of the stream before it runs.
#[derive(Clone)]
pub(super) struct Stream<'s> {
    pub(super) read: &'s StreamObjects,
    /// The bytes `read`'s spans are of.
    pub(super) bytes: Cow<'s, [u8]>,
    /// What its names stand for.
    pub(super) names: Arc<PageResources>,
    /// The form, among the objects of the stream that runs it; `None` for a
    /// page's content.
    pub(super) run_by: Option<&'s objects::Object>,
    /// The form's `/BBox`, in its own frame.
    bbox: Option<[f64; 4]>,
}

impl<'s> Stream<'s> {
    /// A stream no form's `Do` runs.
    pub(super) fn outermost(
        read: &'s StreamObjects,
        bytes: &'s [u8],
        names: &Arc<PageResources>,
    ) -> Stream<'s> {
        Stream {
            read,
            bytes: Cow::Borrowed(bytes),
            names: Arc::clone(names),
            run_by: None,
            bbox: None,
        }
    }

    /// The bytes written at `span`.
    pub(super) fn written(&self, span: &std::ops::Range<usize>) -> &[u8] {
        self.bytes.get(span.clone()).unwrap_or_default()
    }

    /// The operators that draw `object`, of this stream, and nothing else, under
    /// the names the stream has for things.
    fn draws(&self, object: &objects::Object) -> Vec<u8> {
        let span = match &object.kind {
            ObjectKind::Path(path) => {
                let operators = &path.operators;
                let built = operators.construction.iter().chain([&operators.paint]);
                return built.flat_map(|span| self.written(span)).copied().collect();
            }
            ObjectKind::Text(run) => {
                let own = shown_from(self.written(&run.span), run, None, &begins(run, None));
                return [&b"BT\n"[..], &own, b"\nET"].concat();
            }
            ObjectKind::Image(image) => &image.span,
            ObjectKind::InlineImage { span, .. } | ObjectKind::Shading { span, .. } => span,
            ObjectKind::Form(form) => &form.invoked.span,
        };
        self.written(span).to_vec()
    }

    /// The stream `form`, an object of this one, draws by.
    fn within(&self, form: &'s objects::Object) -> Option<Stream<'s>> {
        let ObjectKind::Form(drawn) = &form.kind else {
            return None;
        };
        let name = &drawn.invoked.name;
        let read = drawn.content.as_deref()?;
        let form_of = FontSource::form(&*self.names, name)?;
        Some(Stream {
            read,
            bytes: Cow::Owned(form_of.content),
            names: scope_in(&self.names, name),
            run_by: Some(form),
            bbox: form_of.bbox.filter(|_| read.bbox.is_some()),
        })
    }

    /// The streams of `source` that draw the object `id` names, the page's
    /// content, which `names` resolves, first; and the object.
    pub(super) fn drawing(
        source: &'s Source,
        names: &Arc<PageResources>,
        id: &ObjectId,
    ) -> Option<(Vec<Stream<'s>>, &'s objects::Object)> {
        let page = Stream::outermost(&source.read.page, &source.content.bytes, names);
        let mut streams = vec![page];
        let (own, forms) = id.path().split_last()?;
        for place in forms {
            let around = streams.last()?;
            let within = around.within(around.read.objects.get(*place)?)?;
            streams.push(within);
        }
        let object = streams.last()?.read.objects.get(*own)?;
        Some((streams, object))
    }
}

/// The scope the form `name` runs in where `names` is the one it is drawn in
/// (8.10.1).
fn scope_in(names: &Arc<PageResources>, name: &[u8]) -> Arc<PageResources> {
    let own = names.form_resources(name);
    own.unwrap_or_else(|| Arc::clone(names))
}

/// What something is drawn in: the streams that draw it, outermost first, and
/// its state in the last of them.
#[derive(Clone, Copy)]
pub(super) struct Drawn<'d, 's> {
    pub(super) streams: &'d [Stream<'s>],
    pub(super) state: &'d DrawnState,
}

impl<'d, 's> Drawn<'d, 's> {
    /// The stream it is written in.
    pub(super) fn stream(&self) -> Option<&'d Stream<'s>> {
        self.streams.last()
    }

    /// The state in the stream at `at`: the one the next stream was run in, or
    /// for the last its own.
    fn state_in(&self, at: usize) -> &'d DrawnState {
        let next = self.streams.get(at + 1).and_then(|next| next.run_by);
        next.map_or(self.state, |form| &form.state)
    }

    /// The operators that set the colour it is stroked with, or filled: the one
    /// that chose the space, and the one that chose a colour in it. Each by the
    /// place of its stream here and its own there; `None` where no stream did.
    fn color_set(&self, stroke: bool) -> [Option<(usize, usize)>; 2] {
        let mut colour = None;
        for at in (0..self.streams.len()).rev() {
            let SetBy {
                fill, stroke: line, ..
            } = self.state_in(at).set_by;
            let by = if stroke { line } else { fill };
            colour = colour.or(by.colour.map(|set| (at, set)));
            if let Some(space) = by.space {
                return [Some((at, space)), colour];
            }
        }
        [None, colour]
    }

    /// The `gs` that last set `parameter`, one only a `gs` sets.
    fn state_set(&self, parameter: Parameter, known: &Known) -> Option<(usize, usize)> {
        for (at, stream) in self.streams.iter().enumerate().rev() {
            let links = known.links(stream);
            if let Some(by) = links.setter(self.state_in(at).set_by.states, parameter) {
                return Some((at, by));
            }
            if stream.read.group.is_some() && Parameters::OF_THE_GROUP.has(parameter) {
                return None;
            }
        }
        None
    }

    /// The `gs` whose group masks it, where one does.
    fn mask(&self, known: &Known) -> Option<(usize, usize)> {
        let masked = self.state.graphics.soft_masked;
        self.state_set(P::SoftMask, known).filter(|_| masked)
    }

    /// The operator at `(at, by)`, as [`Drawn::state_set`] names one.
    fn operator(&self, (at, by): (usize, usize)) -> Option<(&'d Stream<'s>, &'d SetOperator)> {
        let stream = self.streams.get(at)?;
        Some((stream, stream.read.operators.get(by)?))
    }
}

/// Which `gs` in force last set each of [`STATES`], for each `gs` of a stream
/// by its index among the stream's operators.
#[derive(Debug, Default)]
struct Links(BTreeMap<usize, [Option<u32>; STATES.len()]>);

impl Links {
    fn of(read: &StreamObjects, names: &PageResources) -> Links {
        let mut links = BTreeMap::new();
        for (index, set) in read.operators.iter().enumerate() {
            if set.operator != b"gs" {
                continue;
            }
            let before = set.before.and_then(|before| links.get(&before).copied());
            let mut by: [Option<u32>; STATES.len()] = before.unwrap_or_default();
            if let Some(sets) = parameters_of(set, names) {
                for (parameter, by) in STATES.iter().zip(&mut by) {
                    // 9.3.8: a text knockout set inside a text object is
                    // ignored.
                    let ignored = *parameter == P::TextKnockout && in_text(read, set.span.start);
                    if !ignored && sets_parameter(*parameter, &sets) {
                        *by = u32::try_from(index).ok();
                    }
                }
            }
            links.insert(index, by);
        }
        Links(links)
    }

    fn setter(&self, states: Option<usize>, parameter: Parameter) -> Option<usize> {
        let place = STATES.iter().position(|state| *state == parameter)?;
        let by = self.0.get(&states?)?[place];
        by.map(|index| index as usize)
    }
}

/// Whether `at` is between the `BT` and the `ET` of a text object of `read`.
fn in_text(read: &StreamObjects, at: usize) -> bool {
    let begun = read.texts.partition_point(|text| text.begin.start < at);
    let last = begun.checked_sub(1).and_then(|last| read.texts.get(last));
    last.is_some_and(|text| text.end.as_ref().is_none_or(|end| end.start >= at))
}

/// What the graphics state a `gs` names sets, as `names` has it.
fn parameters_of(set: &SetOperator, names: &PageResources) -> Option<Arc<StateParameters>> {
    match set.operands.last() {
        Some(Token::Name(name)) => names.ext_g_state(name),
        _ => None,
    }
}

/// Whether `sets` sets `parameter`, one of [`STATES`].
fn sets_parameter(parameter: Parameter, sets: &StateParameters) -> bool {
    match parameter {
        P::FillAlpha => sets.fill_alpha.is_some(),
        P::StrokeAlpha => sets.stroke_alpha.is_some(),
        P::Blend => sets.blend.is_some(),
        P::SoftMask => sets.soft_mask.is_some(),
        P::AlphaIsShape => sets.alpha_is_shape.is_some(),
        P::TextKnockout => sets.text_knockout.is_some(),
        P::StrokeOverprint => sets.stroke_overprint.is_some(),
        P::FillOverprint => sets.fill_overprint.is_some(),
        P::OverprintMode => sets.overprint_mode.is_some(),
        P::StrokeAdjustment => sets.stroke_adjustment.is_some(),
        P::Smoothness => sets.smoothness.is_some(),
        P::BlackPoint => sets.black_point_compensation.is_some(),
        P::BlackGeneration => sets.black_generation.is_some(),
        P::UndercolorRemoval => sets.undercolor_removal.is_some(),
        P::Transfer => sets.transfer.is_some(),
        P::Halftone => sets.halftone.is_some(),
        P::HalftoneOrigin => sets.halftone_origin.is_some(),
        _ => false,
    }
}

/// The keys of an `/ExtGState` (Table 58) that set `parameter`, one of
/// [`STATES`], and what the first is in the state a page begins with (8.4.1);
/// `None` where a dictionary has no way of saying that.
fn keys_of(parameter: Parameter) -> (&'static [&'static [u8]], Option<Initial>) {
    match parameter {
        P::FillAlpha => (&[b"ca"], Some(Initial::Int(1))),
        P::StrokeAlpha => (&[b"CA"], Some(Initial::Int(1))),
        P::Blend => (&[b"BM"], Some(Initial::Name(b"Normal"))),
        P::SoftMask => (&[b"SMask"], Some(Initial::Name(b"None"))),
        P::AlphaIsShape => (&[b"AIS"], Some(Initial::Bool(false))),
        P::TextKnockout => (&[b"TK"], Some(Initial::Bool(true))),
        P::StrokeOverprint => (&[b"OP"], Some(Initial::Bool(false))),
        P::FillOverprint => (&[b"op"], Some(Initial::Bool(false))),
        P::OverprintMode => (&[b"OPM"], Some(Initial::Int(0))),
        P::StrokeAdjustment => (&[b"SA"], Some(Initial::Bool(false))),
        P::BlackPoint => (&[b"UseBlackPtComp"], Some(Initial::Name(b"Default"))),
        P::BlackGeneration => (&[b"BG2", b"BG"], Some(Initial::Name(b"Default"))),
        P::UndercolorRemoval => (&[b"UCR2", b"UCR"], Some(Initial::Name(b"Default"))),
        P::Transfer => (&[b"TR2", b"TR"], Some(Initial::Name(b"Default"))),
        P::Halftone => (&[b"HT"], Some(Initial::Name(b"Default"))),
        P::Smoothness => (&[b"SM"], None),
        P::HalftoneOrigin => (&[b"HTO"], None),
        _ => (&[], None),
    }
}

/// An initial value, as an `/ExtGState` writes it.
#[derive(Clone, Copy, Debug)]
enum Initial {
    Int(i64),
    Bool(bool),
    Name(&'static [u8]),
}

/// What is worked out once of the streams an edit list takes objects from, by
/// where each thing asked about is: they are kept for as long as this is.
#[derive(Default)]
pub(super) struct Known {
    links: RefCell<HashMap<*const StreamObjects, Rc<Links>>>,
    /// The runs of each text object of a stream, by both's places in it.
    runs: RefCell<HashMap<*const StreamObjects, Rc<Vec<Vec<usize>>>>>,
    /// What each object is drawn by, and the group each `gs` masks with.
    taken: RefCell<HashMap<*const (), Parameters>>,
}

impl Known {
    fn links(&self, stream: &Stream<'_>) -> Rc<Links> {
        let mut links = self.links.borrow_mut();
        let of = links.entry(std::ptr::from_ref(stream.read));
        Rc::clone(of.or_insert_with(|| Rc::new(Links::of(stream.read, &stream.names))))
    }

    fn runs(&self, read: &StreamObjects) -> Rc<Vec<Vec<usize>>> {
        let mut runs = self.runs.borrow_mut();
        let of = runs.entry(std::ptr::from_ref(read)).or_insert_with(|| {
            let mut of = vec![Vec::new(); read.texts.len()];
            for (index, object) in read.objects.iter().enumerate() {
                if let ObjectKind::Text(run) = &object.kind {
                    let text = run.inside.and_then(|text| of.get_mut(text));
                    text.into_iter().for_each(|runs| runs.push(index));
                }
            }
            Rc::new(of)
        });
        Rc::clone(of)
    }

    /// What `object`, of `stream`, is drawn by of the state it is drawn in.
    pub(super) fn shows(&self, stream: &Stream<'_>, object: &objects::Object) -> Parameters {
        let mut taken_by = self.taken.borrow_mut();
        let of = taken_by.entry(std::ptr::from_ref(object).cast());
        let shows = || {
            let state = &object.state.graphics;
            taken(&stream.draws(object), state, &stream.names)
        };
        *of.or_insert_with(shows)
    }

    /// What the group `set`, a `gs` of `stream` run in `state`, masks with is
    /// drawn by of that state.
    fn masks(&self, stream: &Stream<'_>, set: &SetOperator, state: &GraphicsState) -> Parameters {
        let mut taken_by = self.taken.borrow_mut();
        let of = taken_by.entry(std::ptr::from_ref(set).cast());
        *of.or_insert_with(|| taken(stream.written(&set.span), state, &stream.names))
    }
}

/// A clip something is drawn under: the box of the form the stream at `stream`
/// is, or the clip at an index of that stream's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Clipping {
    pub(super) stream: usize,
    pub(super) clip: Option<usize>,
}

impl Drawn<'_, '_> {
    /// The clips from the stream at `from` on, outermost first.
    fn clips(&self, from: usize) -> Vec<Clipping> {
        let mut all = Vec::new();
        for (at, stream) in self.streams.iter().enumerate().skip(from) {
            if stream.read.bbox.is_some() {
                let clip = None;
                all.push(Clipping { stream: at, clip });
            }
            let mut own = Vec::new();
            let mut clip = self.state_in(at).clip;
            while let Some(index) = clip {
                own.push(Clipping { stream: at, clip });
                clip = stream.read.clips.get(index).and_then(|clip| clip.around);
            }
            all.extend(own.into_iter().rev());
        }
        all
    }

    /// The outline of one of its clips and its rule; `None` for one of text, or
    /// one that was not kept.
    pub(super) fn outline(&self, clipping: Clipping) -> Option<(&[PathSegment], bool)> {
        let read = self.streams.get(clipping.stream)?.read;
        let Some(clip) = clipping.clip else {
            return Some((read.bbox.as_deref()?, false));
        };
        match &read.clips.get(clip)?.made_by {
            ClipSource::Path {
                segments, even_odd, ..
            } => Some((segments, *even_odd)),
            ClipSource::Text(_) | ClipSource::Unkept => None,
        }
    }
}

/// How many of the streams of the two are the same, run by the same forms.
fn shared(place: &Drawn<'_, '_>, drawn: &Drawn<'_, '_>) -> usize {
    let same = |(a, b): &(&Stream<'_>, &Stream<'_>)| std::ptr::eq(a.read, b.read);
    let pairs = place.streams.iter().zip(drawn.streams);
    pairs.take_while(same).count()
}

/// The entries of two lists linked by `around`, each to one before it, that the
/// other does not have, outermost first.
pub(super) fn apart(
    mut one: Option<usize>,
    mut other: Option<usize>,
    around: impl Fn(usize) -> Option<usize>,
) -> (Vec<usize>, Vec<usize>) {
    let (mut of_one, mut of_other) = (Vec::new(), Vec::new());
    while one != other {
        // An entry's link is to a lower one, so the higher of the two is in one
        // list alone.
        let (from, into) = if one > other {
            (&mut one, &mut of_one)
        } else {
            (&mut other, &mut of_other)
        };
        let Some(index) = *from else { break };
        into.push(index);
        *from = around(index).filter(|outer| *outer < index);
    }
    of_one.reverse();
    of_other.reverse();
    (of_one, of_other)
}

/// The clips `place` is under and `drawn` is not, and the other way about.
pub(super) fn clips_apart(
    place: &Drawn<'_, '_>,
    drawn: &Drawn<'_, '_>,
) -> (Vec<Clipping>, Vec<Clipping>) {
    if let Some(last) = shared(place, drawn).checked_sub(1) {
        let read = place.streams[last].read;
        let around = |index: usize| read.clips.get(index).and_then(|clip| clip.around);
        let own = [place, drawn].map(|of| of.state_in(last).clip);
        let (one, other) = apart(own[0], own[1], around);
        let named = |clips: Vec<usize>, rest: &Drawn<'_, '_>| {
            let clips = clips.into_iter().map(|clip| Clipping {
                stream: last,
                clip: Some(clip),
            });
            clips.chain(rest.clips(last + 1)).collect()
        };
        return (named(one, place), named(other, drawn));
    }
    // Two readings: a clip of the one is the other's where it is the same
    // outline by the same rule.
    let (mut one, mut other) = (place.clips(0), drawn.clips(0));
    let same = |(a, b): &(&Clipping, &Clipping)| {
        let outline = place.outline(**a);
        outline.is_some() && outline == drawn.outline(**b)
    };
    let both = one.iter().zip(&other).take_while(same).count();
    one.drain(..both);
    other.drain(..both);
    (one, other)
}

/// Operators being written that draw something in another place, and the state
/// they leave there.
pub(super) struct Carry<'c, 's> {
    pub(super) out: Vec<u8>,
    /// Where they are written.
    pub(super) place: Drawn<'c, 's>,
    /// The state in force after them.
    now: GraphicsState,
    /// The CTM after them, from the stream's own frame.
    matrix: Matrix,
    /// What `now` says nothing certain of.
    unknown: Parameters,
    pub(super) editor: &'c DocumentEditor,
    pub(super) scope: &'c mut Scope,
    pub(super) known: &'c Known,
    /// What a refusal names.
    pub(super) object: &'c ObjectId,
}

impl<'c, 's> Carry<'c, 's> {
    pub(super) fn new(
        place: Drawn<'c, 's>,
        editor: &'c DocumentEditor,
        scope: &'c mut Scope,
        known: &'c Known,
        object: &'c ObjectId,
    ) -> Carry<'c, 's> {
        Carry {
            out: Vec::new(),
            now: place.state.graphics.clone(),
            matrix: place.state.matrix,
            place,
            unknown: Parameters::default(),
            editor,
            scope,
            known,
            object,
        }
    }

    pub(super) fn entangled(&self) -> EditError {
        let object = self.object.clone();
        EditError::Entangled { object }
    }

    pub(super) fn tied(&self, by: Tie) -> EditError {
        let object = self.object.clone();
        EditError::TiedToPlace { object, by }
    }

    /// Whether every name stands for the same in `names` as where this is
    /// written.
    pub(super) fn alike(&self, names: &PageResources) -> bool {
        let own = self.place.stream();
        own.is_some_and(|own| own.names.names_alike(names))
    }

    /// The name, where this is written, of what `name` is in `category` of
    /// `names`.
    pub(super) fn named(
        &mut self,
        names: &PageResources,
        category: &[u8],
        name: &[u8],
    ) -> Result<Vec<u8>, EditError> {
        if self.alike(names) {
            return Ok(name.to_vec());
        }
        let editor = self.editor;
        let entry = names.entry(category, name, &|bytes| editor.intern(bytes));
        let entry = entry.ok_or_else(|| EditError::NoSuchResource {
            object: self.object.clone(),
            name: name.to_vec(),
        })?;
        Ok(self.scope.bind(editor, category, name, entry))
    }

    /// Has every name in `content`, which brings no resources of its own, stand
    /// for what it does in `names` here too (8.10.1), and refuses one that
    /// stands for something else.
    pub(super) fn takes_names(
        &mut self,
        content: &[u8],
        names: &PageResources,
    ) -> Result<(), EditError> {
        if self.alike(names) {
            return Ok(());
        }
        let editor = self.editor;
        for (category, name) in resources_named(content, names) {
            let there = names.entry(category, &name, &|bytes| editor.intern(bytes));
            match (there, self.scope.named(editor, category, &name)) {
                (there, here) if there == here => {}
                (Some(there), None) => {
                    self.scope.bind(editor, category, &name, there);
                }
                _ => return Err(self.tied(Tie::Resources)),
            }
        }
        Ok(())
    }

    /// `set`, an operator of a stream whose names are `names`, again.
    fn operator(&mut self, names: &PageResources, set: &SetOperator) -> Result<(), EditError> {
        if !set.complete {
            let object = self.object.clone();
            return Err(EditError::PartlyRead { object });
        }
        let mut operands = set.operands.clone();
        if let Some((category, at)) = named_resource(&set.operator, &operands) {
            if let Some(Token::Name(name)) = operands.get_mut(at) {
                *name = self.named(names, category, name)?;
            }
        }
        write_operation(&mut self.out, &operands, &set.operator);
        Ok(())
    }

    /// Goes on under `matrix`, from the frame of `stream`, which makes the CTM
    /// `ctm`. The `cm` is reckoned in the frame the two streams have in common,
    /// where they have, in which an edit asks for one, and otherwise in the
    /// device's.
    pub(super) fn under(
        &mut self,
        stream: &Stream<'_>,
        matrix: &Matrix,
        ctm: &Matrix,
    ) -> Result<(), EditError> {
        let own = self.place.stream();
        let (from, to) = match own.is_some_and(|own| own.read.frame == stream.read.frame) {
            true => (&self.matrix, matrix),
            false => (&self.now.ctm, ctm),
        };
        if from == to {
            return Ok(());
        }
        let carried = carrying(from, to).ok_or_else(|| {
            let object = self.object.clone();
            EditError::Singular { object }
        })?;
        write_matrix(&mut self.out, &carried, b"cm");
        self.matrix = carried.then(&self.matrix);
        self.now.ctm = carried.then(&self.now.ctm);
        Ok(())
    }

    /// Goes on under the matrix an operator of `stream` ran under.
    fn back_under(&mut self, stream: &Stream<'_>, matrix: &Matrix) -> Result<(), EditError> {
        self.under(stream, matrix, &matrix.then(&stream.read.frame))
    }

    /// The state `set`, a `gs` of a stream whose names are `names`, would leave
    /// here: of a name it takes from them, what they have it stand for.
    fn after(&self, names: &PageResources, set: &SetOperator) -> GraphicsState {
        let mut content = Vec::new();
        write_operation(&mut content, &set.operands, &set.operator);
        let start = (Matrix::IDENTITY, Matrix::IDENTITY);
        state_after(&content, &self.now, start, names).0
    }

    /// Has what `drawn` is drawn in, as far as `shows` says it matters, be in
    /// force: every parameter but the clip, the matrix and a soft mask's group.
    pub(super) fn settle(
        &mut self,
        drawn: &Drawn<'_, '_>,
        shows: Parameters,
    ) -> Result<(), EditError> {
        let want = &drawn.state.graphics;
        let differ = |of: &GraphicsState, p: Parameter| shows.has(p) && !same(p, of, want);
        let states = STATES.into_iter();
        let needed: Vec<Parameter> = states.filter(|p| differ(&self.now, *p)).collect();
        if !needed.is_empty() && !self.by_one(drawn, &needed, shows)? {
            self.composed(drawn, &needed)?;
        }
        let stored = want.stored_parameters();
        let intent = stored.rendering_intent;
        if differ(&self.now, P::Intent) {
            let name: &[u8] = match intent {
                RenderingIntent::AbsoluteColorimetric => b"AbsoluteColorimetric",
                RenderingIntent::Saturation => b"Saturation",
                RenderingIntent::Perceptual => b"Perceptual",
                // 8.6.5.8 has a reader take a name it does not know for it.
                RenderingIntent::RelativeColorimetric | RenderingIntent::Unrecognised => {
                    b"RelativeColorimetric"
                }
            };
            write_operation(&mut self.out, &[Token::Name(name.to_vec())], b"ri");
            self.now.set_stored(|now| now.rendering_intent = intent);
            // 11.7.5.3: the colours in force are resolved again in it.
            self.unknown = self.unknown | Parameters::of(&[P::Fill, P::Stroke]);
        }
        let flatness = stored.flatness;
        if differ(&self.now, P::Flatness) {
            // 10.6.2: zero is the device's own, which a page begins with.
            self.number(flatness.unwrap_or(0.0), b"i");
            self.now.set_stored(|now| now.flatness = flatness);
        }
        if differ(&self.now, P::Line) {
            self.line(want);
        }
        if shows.has(P::Fill) {
            self.color(drawn, false)?;
        }
        if shows.has(P::Stroke) {
            self.color(drawn, true)?;
        }
        if differ(&self.now, P::Leading) {
            self.number(want.text.leading, b"TL");
            self.now.text.leading = want.text.leading;
        }
        if differ(&self.now, P::Text) {
            self.text(want);
        }
        if shows.has(P::Font) {
            self.font(drawn)?;
        }
        Ok(())
    }

    fn number(&mut self, value: f64, operator: &[u8]) {
        write_operation(&mut self.out, &[Token::Number(value)], operator);
    }

    /// The line parameters `want` has.
    fn line(&mut self, want: &GraphicsState) {
        if self.now.line_width != want.line_width {
            self.number(want.line_width, b"w");
        }
        if self.now.line_cap != want.line_cap {
            let cap = match want.line_cap {
                LineCap::Butt => 0.0,
                LineCap::Round => 1.0,
                LineCap::Square => 2.0,
            };
            self.number(cap, b"J");
        }
        if self.now.line_join != want.line_join {
            let join = match want.line_join {
                LineJoin::Miter => 0.0,
                LineJoin::Round => 1.0,
                LineJoin::Bevel => 2.0,
            };
            self.number(join, b"j");
        }
        if self.now.miter_limit != want.miter_limit {
            self.number(want.miter_limit, b"M");
        }
        if self.now.dashes != want.dashes || self.now.dash_phase != want.dash_phase {
            write_dash(&mut self.out, &want.dashes, want.dash_phase);
        }
        let now = &mut self.now;
        now.line_width = want.line_width;
        now.line_cap = want.line_cap;
        now.line_join = want.line_join;
        now.miter_limit = want.miter_limit;
        now.dashes.clone_from(&want.dashes);
        now.dash_phase = want.dash_phase;
    }

    /// The spacings, the scale, the rendering mode and the rise `want` has.
    fn text(&mut self, want: &GraphicsState) {
        let want = &want.text;
        let now = self.now.text.clone();
        if now.char_spacing != want.char_spacing {
            self.number(want.char_spacing, b"Tc");
        }
        if now.word_spacing != want.word_spacing {
            self.number(want.word_spacing, b"Tw");
        }
        if now.horizontal_scale != want.horizontal_scale {
            // `Tz` is a percentage, the one a reader divides to the same scale.
            let scale = want.horizontal_scale;
            let percent = scale * 100.0;
            let exact = neighbours(percent).find(|near| near / 100.0 == scale);
            self.number(exact.unwrap_or(percent), b"Tz");
        }
        if now.render_mode != want.render_mode {
            let mode = (0..8).find(|mode| TextRenderMode::from_i64(*mode) == want.render_mode);
            self.number(mode.unwrap_or_default() as f64, b"Tr");
        }
        if now.rise != want.rise {
            self.number(want.rise, b"Ts");
        }
        let font = (now.font, now.size);
        let leading = now.leading;
        self.now.text = want.clone();
        self.now.text.leading = leading;
        (self.now.text.font, self.now.text.size) = font;
    }

    /// The font `drawn` has, by the name it has here, and its size.
    fn font(&mut self, drawn: &Drawn<'_, '_>) -> Result<(), EditError> {
        let want = &drawn.state.graphics.text;
        let (Some(name), Some(stream)) = (&want.font, drawn.stream()) else {
            // No operator has none be selected again.
            return match self.now.text.font {
                Some(_) => Err(self.tied(Tie::InitialState)),
                None => Ok(()),
            };
        };
        // 8.4.5: a graphics state selects one by reference, for which `Tf`
        // needs a name.
        let name = match fonts::reserved_reference(name) {
            Some(font) => self.scope.font(self.editor, Object::Ref(font)),
            None => self.named(&stream.names, b"Font", name)?,
        };
        let now = &self.now.text;
        let is = now.font.as_ref() == Some(&name) && now.size == want.size;
        if !is || self.unknown.has(P::Font) {
            let operands = [Token::Name(name.clone()), Token::Number(want.size)];
            write_operation(&mut self.out, &operands, b"Tf");
        }
        self.unknown = self.unknown.less(Parameters::of(&[P::Font]));
        self.now.text.font = Some(name);
        self.now.text.size = want.size;
        Ok(())
    }

    /// The colour `drawn` is stroked with, or filled, by the operators that set
    /// it.
    fn color(&mut self, drawn: &Drawn<'_, '_>, stroke: bool) -> Result<(), EditError> {
        let want = &drawn.state.graphics;
        let parameter = if stroke { P::Stroke } else { P::Fill };
        let [now, wanted] = [&self.now, want].map(|state| Colour::of(state, stroke));
        // A name means the same only where both are the same scope's.
        let comparable = !wanted.is_named() || drawn.streams.iter().all(|s| self.alike(&s.names));
        if comparable && !self.unknown.has(parameter) && now == wanted {
            return Ok(());
        }
        // 8.7.2: a pattern is placed by the space its stream begins in.
        if wanted.pattern.is_some() && self.now.pattern_space != want.pattern_space {
            return Err(self.tied(Tie::PatternSpace));
        }
        let [space, colour] = drawn.color_set(stroke);
        match space.and_then(|space| drawn.operator(space)) {
            Some((stream, set)) => self.operator(&stream.names, set)?,
            None => self.black(want, stroke)?,
        }
        if let Some((stream, set)) = colour.and_then(|colour| drawn.operator(colour)) {
            self.operator(&stream.names, set)?;
        }
        self.unknown = self.unknown.less(Parameters::of(&[parameter]));
        Colour::adopt(&mut self.now, want, stroke);
        Ok(())
    }

    /// The colour a page begins with, DeviceGray's black (8.4.1), where a `g`
    /// chooses that one: resources may have DeviceGray stand for another space
    /// (8.6.5.6), and no operator chooses it past them.
    fn black(&mut self, want: &GraphicsState, stroke: bool) -> Result<(), EditError> {
        let mut own = Vec::new();
        let operator: &[u8] = if stroke { b"G" } else { b"g" };
        write_operation(&mut own, &[Token::Number(0.0)], operator);
        let place = self.place.stream();
        let names = place.map(|own| Arc::clone(&own.names));
        if let Some(names) = names.filter(|names| names.device_defaults().gray) {
            let start = (Matrix::IDENTITY, Matrix::IDENTITY);
            let (then, _) = state_after(&own, &self.now, start, &*names);
            let [is, was] = [&then, want].map(|state| Colour::of(state, stroke).wide);
            if is != was {
                return Err(self.tied(Tie::InitialState));
            }
        }
        self.out.extend(own);
        Ok(())
    }

    /// Has the one `gs` that set all of `needed` for `drawn` set it here, where
    /// one did and leaves the rest of what `shows` as it has to be. Says whether
    /// it did.
    fn by_one(
        &mut self,
        drawn: &Drawn<'_, '_>,
        needed: &[Parameter],
        shows: Parameters,
    ) -> Result<bool, EditError> {
        let mut by = needed.iter().map(|p| drawn.state_set(*p, self.known));
        let first = by.next().flatten();
        if first.is_none() || by.any(|other| other != first) {
            return Ok(false);
        }
        let Some((stream, set)) = first.and_then(|first| drawn.operator(first)) else {
            return Ok(false);
        };
        let Some(sets) = parameters_of(set, &stream.names) else {
            return Ok(false);
        };
        // A mask's group is drawn where the `gs` runs, which this one does not
        // run at; and a font's name, and a colour an intent has resolved again,
        // are of one scope.
        let masks = matches!(sets.soft_mask, Some(SoftMask::Group(_)));
        let scoped = sets.font.is_some() || sets.rendering_intent.is_some();
        if masks || !set.complete || (scoped && !self.alike(&stream.names)) {
            return Ok(false);
        }
        let then = self.after(&stream.names, set);
        let want = &drawn.state.graphics;
        let wrong = |p: &Parameter| shows.has(*p) && !same(*p, &then, want);
        if STATES.iter().any(wrong) {
            return Ok(false);
        }
        self.operator(&stream.names, set)?;
        self.now = then;
        Ok(true)
    }

    /// Has a graphics state of `needed` alone set them, each by the entries that
    /// set it for `drawn`.
    fn composed(&mut self, drawn: &Drawn<'_, '_>, needed: &[Parameter]) -> Result<(), EditError> {
        let editor = self.editor;
        let want = &drawn.state.graphics;
        let mut state = Dict::new();
        for parameter in needed {
            let (keys, initial) = keys_of(*parameter);
            let by = drawn.state_set(*parameter, self.known);
            let by = by.and_then(|by| drawn.operator(by));
            if *parameter == P::SoftMask && want.soft_masked {
                return Err(self.tied(Tie::InitialState));
            }
            let Some((stream, set)) = by else {
                let initial = initial.ok_or_else(|| self.tied(Tie::InitialState))?;
                let value = match initial {
                    Initial::Int(value) => Object::Int(value),
                    Initial::Bool(value) => Object::Bool(value),
                    Initial::Name(name) => Object::Name(editor.intern(name)),
                };
                if let Some(key) = keys.first() {
                    state.insert(editor.intern(key), value);
                }
                continue;
            };
            let entry = match set.operands.last() {
                Some(Token::Name(name)) => {
                    let intern = |bytes: &[u8]| editor.intern(bytes);
                    stream.names.entry(b"ExtGState", name, &intern)
                }
                _ => None,
            };
            let entry = entry.map(|entry| Resolve::resolve(editor, &entry));
            let entries = entry.as_ref().and_then(|entry| entry.as_dict());
            let mut any = false;
            for key in keys {
                let key = editor.intern(key);
                if let Some(value) = entries.and_then(|set| set.get(key)) {
                    state.insert(key, value.clone());
                    any = true;
                }
            }
            // Table 58: `/OP` sets both where `/op` is absent.
            let overprint = want.stored_parameters().fill_overprint;
            if *parameter == P::FillOverprint && !any {
                state.insert(editor.intern(b"op"), Object::Bool(overprint));
            } else if !any {
                return Err(self.tied(Tie::InitialState));
            }
            // A halftone is placed by the CTM its `gs` ran under.
            if *parameter == P::HalftoneOrigin {
                self.back_under(stream, &set.matrix)?;
            }
        }
        if needed.contains(&P::StrokeOverprint) && !needed.contains(&P::FillOverprint) {
            let fill = self.now.stored_parameters().fill_overprint;
            state.insert(editor.intern(b"op"), Object::Bool(fill));
        }
        let name = self.scope.state(editor, state);
        write_operation(&mut self.out, &[Token::Name(name)], b"gs");
        for parameter in needed {
            adopt(*parameter, &mut self.now, want);
        }
        Ok(())
    }

    /// Makes `clips`, of the ones `drawn` is under, and the soft mask it is
    /// under where the place is not under it, in the order they were made.
    pub(super) fn surround(
        &mut self,
        drawn: &Drawn<'_, '_>,
        clips: &[Clipping],
    ) -> Result<(), EditError> {
        let mut mask = drawn.mask(self.known);
        let there = self.place.mask(self.known);
        if let (Some(mine), Some(theirs)) = (mask, there) {
            let of = |of: &Drawn<'_, '_>, (at, by): (usize, usize)| {
                (std::ptr::from_ref(of.streams[at].read), by)
            };
            if of(drawn, mine) == of(&self.place, theirs) {
                mask = None;
            }
        }
        let made_at = |clipping: &Clipping| {
            let read = drawn.streams[clipping.stream].read;
            let clip = clipping.clip.and_then(|clip| read.clips.get(clip));
            let at = match clip.map(|clip| &clip.made_by) {
                Some(ClipSource::Path { operators, .. }) => operators.paint.start,
                // 9.3.6: at the `ET`.
                Some(ClipSource::Text(text)) => {
                    let text = read.texts.get(*text);
                    text.and_then(|text| text.end.as_ref())
                        .map_or(0, |end| end.start)
                }
                Some(ClipSource::Unkept) | None => 0,
            };
            (clipping.stream, at)
        };
        for clipping in clips {
            let before = mask.filter(|by| {
                let set = drawn.operator(*by);
                set.is_some_and(|(_, set)| (by.0, set.span.start) < made_at(clipping))
            });
            if let Some(by) = before {
                self.mask(drawn, by)?;
                mask = None;
            }
            self.clip(drawn, *clipping)?;
        }
        match mask {
            Some(by) => self.mask(drawn, by),
            None => Ok(()),
        }
    }

    /// Makes one of the clips `drawn` is under.
    fn clip(&mut self, drawn: &Drawn<'_, '_>, clipping: Clipping) -> Result<(), EditError> {
        let stream = &drawn.streams[clipping.stream];
        let Some(clip) = clipping.clip else {
            // 8.10.2: a form's box is in its own frame.
            let [x0, y0, x1, y1] = stream.bbox.ok_or_else(|| self.entangled())?;
            self.back_under(stream, &Matrix::IDENTITY)?;
            let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
            for (index, (x, y)) in corners.into_iter().enumerate() {
                let operator: &[u8] = if index == 0 { b"m" } else { b"l" };
                write_operation(&mut self.out, &[x, y].map(Token::Number), operator);
            }
            self.out.extend_from_slice(b"h W n\n");
            return Ok(());
        };
        match stream.read.clips.get(clip).map(|clip| &clip.made_by) {
            Some(ClipSource::Path {
                operators,
                even_odd,
                matrix,
                ..
            }) => {
                if !stands_alone(operators) {
                    return Err(self.entangled());
                }
                self.back_under(stream, matrix)?;
                for span in &operators.construction {
                    self.out.extend_from_slice(stream.written(span));
                }
                let marks: &[u8] = if *even_odd { b"\nW* n\n" } else { b"\nW n\n" };
                self.out.extend_from_slice(marks);
                Ok(())
            }
            Some(ClipSource::Text(text)) => self.outlines(drawn, clipping.stream, *text),
            Some(ClipSource::Unkept) | None => Err(self.entangled()),
        }
    }

    /// Clips by the outlines the text object at `text` of a stream of `drawn`'s
    /// clips by (9.3.6), painting none of them.
    fn outlines(&mut self, drawn: &Drawn<'_, '_>, at: usize, text: usize) -> Result<(), EditError> {
        let streams = &drawn.streams[..=at];
        let stream = &streams[at];
        let runs = self.known.runs(stream.read);
        let kept = stream.read.texts.get(text).is_some_and(|text| !text.cut);
        let runs = runs.get(text).filter(|_| kept);
        let mut under = None;
        for index in runs.into_iter().flatten() {
            let object = &stream.read.objects[*index];
            let ObjectKind::Text(run) = &object.kind else {
                continue;
            };
            let mut state = (*object.state).clone();
            let name = state.graphics.text.font.as_deref();
            let font = name.and_then(|name| stream.names.named_font(name));
            // A Type 3 font's glyphs have no outline, and the mode does nothing
            // to them.
            let outlined = font.is_some_and(|(font, _)| font.kind() != FontKind::Type3);
            if !outlined || !state.graphics.text.render_mode.clips() {
                continue;
            }
            if under.is_none() {
                self.under(stream, &state.matrix, &state.graphics.ctm)?;
                self.out.extend_from_slice(b"BT\n");
                under = Some(state.matrix);
            }
            // No operator but a `cm` moves one of them apart from another, and
            // 8.2 admits none there.
            if under != Some(state.matrix) {
                return Err(self.entangled());
            }
            state.graphics.text.render_mode = TextRenderMode::Clip;
            let state = &state;
            let shows = Parameters::of(&[P::Text, P::Font]);
            self.settle(&Drawn { streams, state }, shows)?;
            let own = shown_from(stream.written(&run.span), run, None, &begins(run, None));
            self.out.extend(own);
            self.out.push(b'\n');
        }
        if under.is_none() {
            return Err(self.entangled());
        }
        self.out.extend_from_slice(b"ET\n");
        Ok(())
    }

    /// Has the group of the `gs` that masks `drawn` mask what follows: under the
    /// matrix it ran under, and in the state it ran in as far as the group is
    /// drawn by it (11.6.5.1).
    fn mask(&mut self, drawn: &Drawn<'_, '_>, by: (usize, usize)) -> Result<(), EditError> {
        let Some((stream, set)) = drawn.operator(by) else {
            return Err(self.tied(Tie::InitialState));
        };
        let sets = parameters_of(set, &stream.names);
        let group = sets.as_ref().and_then(|sets| sets.soft_mask.as_ref());
        let (Some(SoftMask::Group(mask)), Some(state)) = (group, set.under.as_deref()) else {
            return Err(self.tied(Tie::InitialState));
        };
        // 11.6.5.2: `/G` is a form, whose names are its own resources' or, of
        // one that brings none, those of whatever runs it.
        if stream.names.mask_scope(mask.form.stream).is_none() {
            self.takes_names(&mask.form.content, &stream.names)?;
        }
        let shows = self.known.masks(stream, set, &state.graphics);
        let streams = &drawn.streams[..=by.0];
        let before = Drawn { streams, state };
        self.settle(&before, shows.less(Parameters::OF_THE_GROUP))?;
        self.back_under(stream, &set.matrix)?;
        let then = self.after(&stream.names, set);
        self.operator(&stream.names, set)?;
        self.now = then;
        if !self.alike(&stream.names) {
            let scoped = [P::Fill, P::Stroke, P::Font];
            self.unknown = self.unknown | Parameters::of(&scoped);
        }
        Ok(())
    }
}

/// Whether a path is built of its own operators alone: it begins at a point of
/// its own, and nothing written inside it does more than set a parameter.
pub(super) fn stands_alone(operators: &PathOperators) -> bool {
    !operators.leans && operators.between.iter().all(|between| between.sets_state)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Of two lists that share what they begin with, each is left what the other
    /// does not have, outermost first; an entry that names one no lower than
    /// itself, which none written here does, ends its list.
    #[test]
    fn two_lists_come_apart_where_they_part() {
        // 0 around 1 around 2, and around 3 around 4; 5 by itself; 6 in a ring.
        let links = [None, Some(0), Some(1), Some(0), Some(3), None, Some(6)];
        let around = |index: usize| links[index];
        for (one, other, of_one, of_other) in [
            (Some(2), Some(4), vec![1, 2], vec![3, 4]),
            (Some(2), Some(1), vec![2], vec![]),
            (Some(2), Some(2), vec![], vec![]),
            (None, Some(2), vec![], vec![0, 1, 2]),
            (Some(5), Some(1), vec![5], vec![0, 1]),
            (Some(6), None, vec![6], vec![]),
            (None, None, vec![], vec![]),
        ] {
            let told = apart(one, other, around);
            assert_eq!(told, (of_one.clone(), of_other.clone()));
            assert_eq!(apart(other, one, around), (of_other, of_one));
        }
    }
}
