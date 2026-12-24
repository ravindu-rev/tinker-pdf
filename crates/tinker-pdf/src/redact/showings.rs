//! Where the text of a document shows some glyphs of its Type 3 fonts (9.6.5), and which of
//! some streams it draws: found by a run over everything that its pages draw, which changes
//! nothing.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use tinker_pdf_content::{named_by, GraphicsState, Matrix, Operation};
use tinker_pdf_cos::{Dict, DocumentEditor, Name, ObjRef, Object, Resolve};
use tinker_pdf_crypto::sha2::Sha256;

use super::{appearances_on, MAX_PLACEMENTS};
use crate::content_filter::{CameTo, Drawn, DrawnFilter, Flat, How, Objects, Pass, Running};
use crate::fonts::reserved_reference;
use crate::outline_text::{lets_through, Paint};
use crate::page_objects::scope::spell;
use crate::resources::PageResources;

/// The spaces that stand for the device's where the resources of a stream have them
/// (8.6.5.6): what it draws goes by them though it names none.
const DEFAULT_SPACES: [&[u8]; 3] = [b"DefaultGray", b"DefaultRGB", b"DefaultCMYK"];

/// What a run over everything that is drawn finds ([`look`]).
#[derive(Default)]
pub(super) struct Found {
    /// How each procedure is shown that was looked for, of those that are.
    pub(super) shown: BTreeMap<ObjRef, Shown>,
    /// The fonts that text shows them in, and those whose procedures name things in the
    /// resources of the text that shows them.
    pub(super) fonts: Vec<FontShown>,
    /// The streams that were looked for and are drawn.
    pub(super) drawn: BTreeSet<ObjRef>,
    /// Whether something was not run: there may be more of each.
    pub(super) is_short: bool,
}

/// How text shows a glyph.
#[derive(Default)]
pub(super) struct Shown {
    /// The ways in which what its procedure says may come out as different things.
    pub(super) ways: BTreeMap<(usize, [u8; 32]), Showing>,
    /// Whether there are more than [`MAX_PLACEMENTS`] of them, or it says something that
    /// goes on from where the text around it stands.
    pub(super) is_unclear: bool,
    /// Whether anywhere what is under it shows through what it says.
    pub(super) lets_through: bool,
}

/// One way in which text shows a glyph.
pub(super) struct Showing {
    /// The font it is shown in, by its place in [`Found::fonts`].
    pub(super) font: usize,
    /// What the names of its procedure stand for there.
    pub(super) names: Arc<PageResources>,
    /// The state that the procedure begins in, in its own space.
    pub(super) begins: GraphicsState,
}

/// A Type 3 font that text shows glyphs of.
pub(super) struct FontShown {
    /// `None` of one that is written into the resources that name it.
    pub(super) object: Option<ObjRef>,
    /// The resources it brings, in which its procedures name things.
    own: Option<Dict>,
    /// Of one that brings none, what its procedures name in the resources of the text that
    /// shows them, by category and name.
    named: BTreeMap<(Name, Name), Option<Object>>,
    /// Whether one of those names stands for two things.
    is_split: bool,
}

impl Shown {
    /// Takes in how text shows the same glyph that was met another way.
    fn join(&mut self, other: Shown) {
        self.is_unclear |= other.is_unclear;
        self.lets_through |= other.lets_through;
        for (way, showing) in other.ways {
            self.takes(way, showing);
        }
    }

    fn takes(&mut self, way: (usize, [u8; 32]), showing: Showing) {
        match self.ways.len() < MAX_PLACEMENTS || self.ways.contains_key(&way) {
            true => drop(self.ways.entry(way).or_insert(showing)),
            false => self.is_unclear = true,
        }
    }
}

impl FontShown {
    fn takes(&mut self, entry: (Name, Name), object: Option<Object>) {
        let known = self.named.entry(entry).or_insert_with(|| object.clone());
        self.is_split |= *known != object;
    }

    /// The resources in which its procedures name the same things wherever text shows them;
    /// `None` where there are none such.
    pub(super) fn resources(&self) -> Option<Dict> {
        if self.own.is_some() || self.is_split {
            return self.own.clone();
        }
        let mut categories: BTreeMap<Name, Dict> = BTreeMap::new();
        for ((category, name), object) in &self.named {
            if let Some(object) = object {
                let category = categories.entry(*category).or_default();
                category.insert(*name, object.clone());
            }
        }
        let mut resources = Dict::new();
        for (category, named) in categories {
            resources.insert(category, Object::Dict(named));
        }
        Some(resources)
    }
}

/// Looks through everything that the pages of `editor` draw for the text that shows a glyph
/// by one of `procedures`, and for what draws one of `streams`: a form, the group of a soft
/// mask, the cell of a tiling pattern or an image.
///
/// Drawn, and not named: the procedure of a glyph that no text shows draws nothing, and
/// neither does one of `streams` that nothing draws.
pub(super) fn look(
    editor: &mut DocumentEditor,
    procedures: &BTreeSet<ObjRef>,
    streams: &BTreeSet<ObjRef>,
) -> Found {
    let mut looks = Looks {
        procedures,
        found: Found::default(),
        shown: BTreeMap::new(),
        by_font: BTreeMap::new(),
        named_in: None,
        by_name: HashMap::new(),
        at_hand: None,
        draws: BTreeMap::new(),
    };
    // What brings no resources is run in a copy for each meaning that its names have.
    let saved = editor.checkpoint();
    let ran = Pass::new(editor).filter_drawn(None, &mut looks);
    editor.restore(&saved);
    looks.leaves(false);
    let Looks {
        mut found,
        shown,
        mut draws,
        ..
    } = looks;
    found.is_short |= ran.is_err();
    // What a page has itself is drawn, whatever draws it beside.
    let (mut waiting, mut drawn) = (vec![None], BTreeSet::new());
    for page in editor.page_refs() {
        let shown = appearances_on(editor, page).into_iter().map(|at| at.stream);
        let own = shown.chain(editor.page_contents(page));
        waiting.extend(own.filter(|stream| drawn.insert(*stream)).map(Some));
    }
    while let Some(from) = waiting.pop() {
        let more = draws.remove(&from).unwrap_or_default().into_iter();
        waiting.extend(more.filter(|stream| drawn.insert(*stream)).map(Some));
    }
    for ((from, procedure), shown) in shown {
        if from.is_none_or(|from| drawn.contains(&from)) {
            found.shown.entry(procedure).or_default().join(shown);
        }
    }
    found.drawn = crate::sort::set(streams.intersection(&drawn).copied());
    found
}

/// What is held of a stream while it runs.
#[derive(Default)]
struct Held {
    has_begun: bool,
    /// Of a procedure that has not begun, what the text names things in that shows it.
    shown_in: Option<Arc<PageResources>>,
    /// The font of the procedure it is, or is drawn by, where that names things in the
    /// resources of the text.
    font: Option<usize>,
    /// Whether it is the procedure at hand, or is drawn by it.
    is_inside: bool,
    /// Whether a text object was begun in the procedure at hand: what it shows stands where
    /// it says itself.
    is_placed: bool,
    /// The stream that was run by itself which draws it, or is it: whether anything draws
    /// that is not known then.
    from: Option<ObjRef>,
}

/// A procedure that is looked for while it runs.
struct AtHand {
    procedure: ObjRef,
    /// The stream that was run by itself which shows it, as [`Held::from`] says it.
    from: Option<ObjRef>,
    showing: Showing,
    /// What it shows text in, and what it names.
    says: Sha256,
    is_unclear: bool,
    lets_through: bool,
}

impl AtHand {
    /// It shows text in `state`.
    fn shows(&mut self, state: &GraphicsState) {
        let (text, stored) = (&state.text, state.stored_parameters());
        let paint = Paint::of_text(state);
        let pen = match paint.strokes {
            true => [state.line_width, state.miter_limit],
            false => [0.0; 2],
        };
        let numbers = [
            text.size,
            text.char_spacing,
            text.word_spacing,
            text.horizontal_scale,
            text.leading,
            text.rise,
            stored.flatness.unwrap_or(-1.0),
        ];
        let mut said = vec![b'T', text.render_mode as u8, stored.text_knockout.into()];
        for number in numbers.iter().chain(&pen) {
            said.extend_from_slice(&number.to_bits().to_le_bytes());
        }
        let font = text.font.as_deref().unwrap_or_default();
        said.extend_from_slice(&(font.len() as u64).to_le_bytes());
        said.extend_from_slice(font);
        self.says.update(&said);
        self.lets_through |= lets_through(state, paint);
    }

    /// It names `object`.
    fn names(&mut self, (category, name): (Name, Name), object: Option<&Object>) {
        let mut said = vec![b'N'];
        spell(&mut said, &Object::Name(category));
        spell(&mut said, &Object::Name(name));
        spell(&mut said, object.unwrap_or(&Object::Null));
        self.says.update(&said);
    }
}

/// The run that looks ([`look`]).
struct Looks<'a> {
    procedures: &'a BTreeSet<ObjRef>,
    found: Found,
    /// How each procedure is shown, by the stream that was run by itself and shows it:
    /// nothing does where that is not drawn.
    shown: BTreeMap<(Option<ObjRef>, ObjRef), Shown>,
    /// The place of each font among those found, by what names it: the object it is, or what
    /// it says.
    by_font: BTreeMap<Vec<u8>, usize>,
    /// The resources that text last named a font in, and which font each name was.
    named_in: Option<Arc<PageResources>>,
    by_name: HashMap<Vec<u8>, Option<usize>>,
    at_hand: Option<AtHand>,
    /// Which streams are drawn: by the stream that was run by itself, and `None` where they
    /// are drawn for certain.
    draws: BTreeMap<Option<ObjRef>, BTreeSet<ObjRef>>,
}

impl Looks<'_> {
    /// Something is said of a stream. Where that is not in the procedure at hand
    /// (`is_inside`), the procedure has ended.
    fn leaves(&mut self, is_inside: bool) {
        if is_inside {
            return;
        }
        let Some(at_hand) = self.at_hand.take() else {
            return;
        };
        let shown = self.shown.entry((at_hand.from, at_hand.procedure));
        let shown = shown.or_default();
        shown.is_unclear |= at_hand.is_unclear;
        shown.lets_through |= at_hand.lets_through;
        let way = (at_hand.showing.font, at_hand.says.finish());
        shown.takes(way, at_hand.showing);
    }

    /// The stream `at` begins in `state`.
    fn begins(&mut self, at: &mut Running<Held>, state: &GraphicsState, objects: &Objects<'_>) {
        let Some(stream) = at.stream() else {
            return;
        };
        let Some(shown_in) = at.held.shown_in.take() else {
            let is_alone = at.how() == How::Alone;
            at.held.from = at.held.from.or(is_alone.then_some(stream));
            return;
        };
        self.meets(at.held.from, stream);
        let borrows = !at.has_the_fonts();
        let is_sought = !at.held.is_inside && self.procedures.contains(&stream);
        if !borrows && !is_sought {
            return;
        }
        let name = state.text.font.as_deref().unwrap_or_default();
        let own = (!borrows).then(|| at.names().dictionary());
        let Some(font) = self.font(shown_in, name, own.flatten(), objects) else {
            self.found.is_short = true;
            return;
        };
        if borrows {
            at.held.font = Some(font);
            for name in DEFAULT_SPACES {
                let object = objects.own(at, (b"ColorSpace", name));
                let entry = (Name::COLOR_SPACE, objects.intern(name));
                self.found.fonts[font].takes(entry, object);
            }
        }
        if is_sought {
            at.held.is_inside = true;
            at.held.is_placed = false;
            let begins = GraphicsState {
                ctm: Matrix::IDENTITY,
                pattern_space: Matrix::IDENTITY,
                ..state.clone()
            };
            let names = Arc::clone(at.names());
            self.at_hand = Some(AtHand {
                procedure: stream,
                from: at.held.from,
                showing: Showing {
                    font,
                    names,
                    begins,
                },
                says: Sha256::new(),
                is_unclear: false,
                lets_through: false,
            });
        }
    }

    /// The place of the font that text names `name` in `named_in`, which brings the resources
    /// `own`, where it does.
    fn font(
        &mut self,
        named_in: Arc<PageResources>,
        name: &[u8],
        own: Option<&Dict>,
        objects: &Objects<'_>,
    ) -> Option<usize> {
        let last = self.named_in.as_ref().map(|last| last.scope_id());
        if last != Some(named_in.scope_id()) {
            self.by_name.clear();
        }
        let resources = self.named_in.insert(named_in).dictionary();
        if let Some(font) = self.by_name.get(name) {
            return *font;
        }
        let editor = objects.editor();
        let named = resources.and_then(|scope| {
            let fonts = editor.resolve_key(scope, Name::FONT);
            fonts.as_dict()?.get(editor.intern(name)).cloned()
        });
        // The scope is asked first, as every reader of a text font asks it.
        let found = named.or_else(|| reserved_reference(name).map(Object::Ref));
        let found = found.filter(|font| editor.resolve(font).as_dict().is_some());
        let font = found.map(|font| {
            let mut key = Vec::new();
            spell(&mut key, &font);
            let fonts = &mut self.found.fonts;
            *self.by_font.entry(key).or_insert_with(|| {
                fonts.push(FontShown {
                    object: font.as_objref(),
                    own: own.cloned(),
                    named: BTreeMap::new(),
                    is_split: false,
                });
                fonts.len() - 1
            })
        });
        self.by_name.insert(name.to_vec(), font);
        font
    }

    /// What `operation` of the stream `at` names.
    fn names(&mut self, at: &Running<Held>, operation: &Operation<'_>, objects: &Objects<'_>) {
        let Some((category, name)) = named_by(operation) else {
            return;
        };
        let object = objects.own(at, (category, &name));
        let entry = (objects.intern(category), objects.intern(&name));
        if let Some(object) = &object {
            for stream in drawn_by(objects, category, object) {
                self.meets(at.held.from, stream);
            }
        }
        if let Some(at_hand) = self.at_hand.as_mut().filter(|_| at.held.is_inside) {
            at_hand.names(entry, object.as_ref());
        }
        if let Some(font) = at.held.font.filter(|_| borrows(at)) {
            self.found.fonts[font].takes(entry, object);
        }
    }

    /// `stream` is drawn: by the root `from`, where that was run by itself.
    fn meets(&mut self, from: Option<ObjRef>, stream: ObjRef) {
        self.draws.entry(from).or_default().insert(stream);
    }
}

/// Whether the names of the stream `at` stand in what draws it.
fn borrows(at: &Running<Held>) -> bool {
    at.how() == How::Glyph || !at.brings()
}

/// The streams that an operator draws by naming `object` in `category`: a form, or an image
/// and what masks that (8.9.6.3, 11.6.5.3); the cell of a tiling pattern; and the group of
/// the soft mask that a graphics state sets (11.6.5.2).
fn drawn_by(objects: &Objects<'_>, category: &[u8], object: &Object) -> Vec<ObjRef> {
    let editor = objects.editor();
    let named = |dict: Option<&Dict>, key: &[u8]| dict?.get(editor.intern(key))?.as_objref();
    let drawn = match category {
        b"XObject" => {
            let resolved = objects.resolve(object);
            let dict = resolved.as_dict();
            [
                object.as_objref(),
                named(dict, b"SMask"),
                named(dict, b"Mask"),
            ]
        }
        b"Pattern" => [object.as_objref(), None, None],
        b"ExtGState" => {
            let state = objects.resolve(object);
            let mask = state
                .as_dict()
                .and_then(|state| state.get(editor.intern(b"SMask")));
            let mask = mask.map(|mask| objects.resolve(mask));
            let mask = mask.as_ref().and_then(|mask| mask.as_dict());
            [named(mask, b"G"), None, None]
        }
        _ => [None; 3],
    };
    drawn.into_iter().flatten().collect()
}

impl DrawnFilter for Looks<'_> {
    type Held = Held;

    fn begin(&mut self, how: How, around: Option<&mut Running<Held>>) -> Held {
        self.leaves(around.as_ref().is_some_and(|around| around.held.is_inside));
        let Some(around) = around else {
            return Held::default();
        };
        Held {
            has_begun: false,
            shown_in: (how == How::Glyph).then(|| Arc::clone(around.names())),
            font: around.held.font.filter(|_| borrows(around)),
            is_inside: around.held.is_inside,
            is_placed: around.held.is_placed,
            from: around.held.from,
        }
    }

    fn operation(
        &mut self,
        at: &mut Running<Held>,
        operation: &Operation<'_>,
        state: &GraphicsState,
        objects: &mut Objects<'_>,
    ) {
        self.leaves(at.held.is_inside);
        if !std::mem::replace(&mut at.held.has_begun, true) {
            self.begins(at, state, objects);
        }
        self.names(at, operation, objects);
        match operation.operator {
            b"BT" => at.held.is_placed = true,
            b"Tj" | b"TJ" | b"'" | b"\"" => {
                if let Some(at_hand) = self.at_hand.as_mut().filter(|_| at.held.is_inside) {
                    at_hand.shows(state);
                    at_hand.is_unclear |= !at.held.is_placed;
                }
            }
            _ => {}
        }
    }

    fn enters(&self, _at: &Running<Held>) -> bool {
        true
    }

    fn draws(&mut self, at: &mut Running<Held>, _drawn: Drawn<'_>) {
        self.leaves(at.held.is_inside);
    }

    fn ran(&mut self, at: &mut Running<Held>, _passed_over: bool) {
        self.leaves(at.held.is_inside);
    }

    fn flattened(&mut self, _held: Held, _flat: Flat, around: &mut Running<Held>) {
        self.leaves(around.held.is_inside);
    }

    fn ended(&mut self, _held: Held, came_to: CameTo, around: Option<&mut Running<Held>>) {
        self.leaves(around.is_some_and(|around| around.held.is_inside));
        self.found.is_short |= !matches!(came_to, CameTo::This(_));
    }

    /// One that brings no resources is run over those of each that paints with it.
    fn lends_to_cells(&self) -> bool {
        true
    }
}
