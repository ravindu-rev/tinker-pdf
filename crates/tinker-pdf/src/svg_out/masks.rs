//! Soft masks (11.6.5) as SVG's `<mask>` (SVG 1.1 §14.4).
//!
//! # Kept, and written when something is drawn under it
//!
//! A `gs` that sets a soft mask runs its group there and then (11.6.5.2), so
//! its calls arrive in the middle of whatever the page draws. They are kept
//! ([`Keeping`]) and nothing of them is written until an element is drawn under
//! the mask. A `gs` that comes to the calls it came to before has the mask that
//! is there already.
//!
//! # In greys
//!
//! A mask's values are the luminosity of its group over an opaque backdrop of
//! `/BC`, or the group's alpha, taken through `/TR`. What is written has those
//! values as its colours: each colour of the content as the grey of its
//! luminosity through `/TR`, on a rectangle of the backdrop's; and for an alpha
//! mask everything in what `/TR` makes of one, on what it makes of nothing.
//! §14.4 weighs the three channels by other weights than 11.6.5.2 does, and of a
//! grey every weighted sum is that grey. An alpha mask needs no `mask-type`, which
//! SVG 1.1 has not: what is drawn white is as light as it is opaque.
//!
//! That is exact while a pixel's value is a weighted mean of the values that
//! were painted there: with `/TR` a straight line, and no blend mode and no
//! knockout in the group. Where it isn't, the mask is one picture of its values,
//! drawn by the renderer as a render of the page draws them.
//!
//! # What reading it costs
//!
//! A reader draws a mask anew for each element that names it, as it does a
//! `<use>`'s target, and `tinker-pdf-svg` refuses a file that comes to more than
//! its [`tinker_pdf_svg::Limits`]. So elements that lie apart from one another
//! share one reference ([`Run`]), a mask whose content is large is a picture, and
//! so is each reference past half of what the reader would expand for a page.

use std::rc::Rc;
use std::sync::Arc;

use tinker_pdf_content::{
    replay, Answers, BlendMode, Device, Event, GraphicsState, MaskGroup, Matrix, PathSegment,
    RecordingDevice, Rgb, TextObjects,
};
use tinker_pdf_raster::Color;
use tinker_pdf_render::{region_canvas_clear, Renderer};

use super::{
    colour_bytes, inverse, num, path_bounds, png, ClipEntry, Pixels, Scope, SvgWarning, TextClip,
    Writer,
};
use crate::resources::PageResources;
use crate::PixelFormat;

/// The most calls a mask's group may be kept as: past it, it is drawn as it
/// comes, so that one content stream is not held a second time.
const MAX_CALLS: usize = 8_192;

/// The most that the kept calls of all the masks of a page may hold, in the bytes
/// a display list counts: what a list of the page may. A mask past it is drawn as
/// it comes.
const MAX_KEPT_BYTES: usize = tinker_pdf_render::MAX_DISPLAY_LIST_BYTES;

/// The most elements one reference to a mask holds: each is compared with every
/// other to be told apart from it.
const MAX_RUN: usize = 256;

/// What reading something costs a reader of the file: the elements it draws and
/// the segments of their paths and clips.
#[derive(Clone, Copy, Default)]
pub(super) struct Cost {
    nodes: usize,
    segments: usize,
}

impl Cost {
    /// What one page may come to with the masks it names: half of what
    /// `tinker-pdf-svg` draws of a file.
    const PAGE: Cost = Cost {
        nodes: tinker_pdf_svg::Limits::DEFAULT.max_nodes / 2,
        segments: tinker_pdf_svg::Limits::DEFAULT.max_segments / 2,
    };

    /// What one mask of vectors may come to.
    const MASK: Cost = Cost {
        nodes: Cost::PAGE.nodes / 16,
        segments: Cost::PAGE.segments / 16,
    };

    fn plus(self, other: Cost) -> Cost {
        Cost {
            nodes: self.nodes.saturating_add(other.nodes),
            segments: self.segments.saturating_add(other.segments),
        }
    }

    fn is_within(self, most: Cost) -> bool {
        self.nodes <= most.nodes && self.segments <= most.segments
    }
}

/// What a save puts aside: the clips and the soft mask in force.
#[derive(Default)]
pub(super) struct Held {
    clips: Vec<ClipEntry>,
    soft: Option<usize>,
}

/// What is drawn into, with what is in force there: the page, or the content of
/// a soft mask while it is written.
#[derive(Default)]
pub(super) struct Drawing {
    pub(super) body: String,
    pub(super) clips: Vec<ClipEntry>,
    /// The soft mask in force, by its place in the writer's.
    pub(super) soft: Option<usize>,
    saved: Vec<Held>,
    /// What a text object adds to the clip at its `ET` (9.3.6).
    pub(super) text_clips: TextObjects<TextClip>,
    pub(super) marked: Vec<bool>,
    pub(super) hidden: u32,
    /// The soft mask in force at each `<g>` a group opened, which masks the
    /// group and nothing in it.
    pub(super) groups: Vec<Option<usize>>,
    /// The elements drawn under one mask so far, in a `<g>` that names it.
    run: Option<Run>,
    cost: Cost,
    /// What a colour is written as, in the content of a mask.
    pub(super) tone: Option<Tone>,
}

impl Drawing {
    pub(super) fn save(&mut self) {
        self.saved.push(Held {
            clips: self.clips.clone(),
            soft: self.soft,
        });
    }

    pub(super) fn restore(&mut self) {
        if let Some(held) = self.saved.pop() {
            self.clips = held.clips;
            self.soft = held.soft;
        }
    }

    /// Takes what is in force away, for a stream that none of it reaches.
    pub(super) fn put_aside(&mut self) -> Held {
        self.text_clips = TextObjects::default();
        Held {
            clips: std::mem::take(&mut self.clips),
            soft: self.soft.take(),
        }
    }

    pub(super) fn put_back(&mut self, held: Held) {
        self.text_clips = TextObjects::default();
        self.clips = held.clips;
        self.soft = held.soft;
    }

    /// Closes the `<g>` that names a mask, if one is open. Its tag is outside the
    /// budget, as a group's closing one is.
    pub(super) fn close_run(&mut self) {
        if self.run.take().is_some() {
            self.body.push_str("</g>\n");
        }
    }

    /// Closes every `<g>` that is open: a group left so by a stream the
    /// interpreter could not balance is closed, so that the document is
    /// well-formed whatever the page did.
    pub(super) fn close(&mut self) {
        self.close_run();
        for _ in self.groups.drain(..) {
            self.body.push_str("</g>\n");
        }
    }
}

/// The elements in one `<g>` that names a mask. 11.6.4.3 masks each object by
/// itself, and one group of several is that only while no two of them meet.
struct Run {
    mask: usize,
    /// Each one's box, in SVG units.
    held: Vec<[f64; 4]>,
}

impl Run {
    fn takes(&self, mask: usize, bounds: [f64; 4]) -> bool {
        let apart = |held: &[f64; 4]| {
            bounds[2] <= held[0]
                || held[2] <= bounds[0]
                || bounds[3] <= held[1]
                || held[3] <= bounds[1]
        };
        self.mask == mask && self.held.len() < MAX_RUN && self.held.iter().all(apart)
    }
}

/// What a colour in a mask's content is written as.
#[derive(Clone)]
pub(super) struct Tone {
    is_luminosity: bool,
    /// `/TR`, or the identity.
    transfer: [u8; 256],
}

impl Tone {
    /// The tone of a mask; `None` where its `/TR` is no straight line, so that a
    /// mean of what it makes of two values is not what it makes of their mean.
    fn of(mask: &MaskGroup) -> Option<Tone> {
        let transfer = mask
            .transfer
            .unwrap_or_else(|| core::array::from_fn(|value| value as u8));
        let (first, last) = (i32::from(transfer[0]), i32::from(transfer[255]));
        let is_straight = (0..).zip(&transfer).all(|(at, value)| {
            let there = first * 255 + (last - first) * at;
            (i32::from(*value) * 255 - there).abs() <= 255
        });
        is_straight.then_some(Tone {
            is_luminosity: mask.luminosity,
            transfer,
        })
    }

    /// The value a colour comes to in the mask, where it is opaque.
    fn value(&self, (r, g, b): (u8, u8, u8)) -> u8 {
        let raw = if self.is_luminosity {
            Color::rgb(r, g, b).luminosity()
        } else {
            255
        };
        self.transfer[usize::from(raw)]
    }
}

/// A soft mask as its `gs` set it.
struct Source {
    mask: MaskGroup,
    bbox: Vec<PathSegment>,
    /// The state it was set in, which has the transform it is drawn by.
    state: GraphicsState,
    /// The scope it was set in; `None` for the page's own.
    scope: Option<Arc<PageResources>>,
    /// Every call that draws its group.
    calls: Vec<Event>,
}

impl Source {
    /// The value the mask has where its group paints nothing: the backdrop's
    /// luminosity, or no alpha, through `/TR` (11.6.5.2).
    fn ground(&self) -> u8 {
        let raw = if self.mask.luminosity {
            let backdrop = self.mask.backdrop.unwrap_or(Rgb::BLACK);
            Color::rgb(backdrop.r, backdrop.g, backdrop.b).luminosity()
        } else {
            0
        };
        let transfer = self.mask.transfer.as_ref();
        transfer.map_or(raw, |transfer| transfer[usize::from(raw)])
    }

    /// Whether another `gs` came to this very mask.
    fn is_same(&self, other: &Source) -> bool {
        self.mask.form.stream == other.mask.form.stream
            && self.state.ctm == other.state.ctm
            && self.calls.len() == other.calls.len()
            && self.bbox == other.bbox
            && self.mask == other.mask
            && self.calls == other.calls
    }

    /// Whether what the group paints comes to a mean of its paints: no blend mode
    /// takes part in the values, and nothing knocks out what is under it.
    fn is_a_mean(&self) -> bool {
        let blends = |state: &Option<Box<GraphicsState>>| {
            self.mask.luminosity
                && state
                    .as_ref()
                    .is_some_and(|state| state.blend != BlendMode::Normal)
        };
        !self.calls.iter().any(|call| match call {
            Event::BeginGroup { group, state, .. } => group.knockout || blends(state),
            Event::ShowGlyph { state, .. }
            | Event::FillPath { state, .. }
            | Event::StrokePath { state, .. }
            | Event::DrawImage { state, .. }
            | Event::DrawShading { state, .. } => blends(state),
            _ => false,
        })
    }

    /// The group, by its reference: `Form::stream` packs one as `num << 16 | gen`,
    /// and is 0 for a group reached without one.
    fn group(&self) -> Option<crate::ObjRef> {
        let stream = self.mask.form.stream;
        (stream != 0).then(|| crate::ObjRef {
            num: u32::try_from(stream >> 16).unwrap_or(u32::MAX),
            gen: (stream & 0xFFFF) as u16,
        })
    }
}

/// A soft mask that was set, and the `<mask>`s written of it.
pub(super) struct MaskEntry {
    source: Rc<Source>,
    /// Its `<mask>` of vectors with what reading one costs, once it was tried:
    /// `None` within for a mask that vectors don't state.
    vectors: Option<Option<(u32, Cost)>>,
    /// Its `<mask>` of one picture.
    picture: Option<u32>,
}

/// The soft mask whose group is being run.
pub(super) struct Keeping<'a> {
    source: Source,
    device: Kept<'a>,
    /// The masks open inside it.
    depth: usize,
    /// How many of its calls were counted, and the bytes they hold.
    counted: usize,
    bytes: usize,
}

impl Keeping<'_> {
    /// Whether no more of its calls may be kept, beside the `held` bytes of the
    /// masks before it.
    fn is_full(&mut self, held: usize) -> bool {
        let Kept::Calls(calls) = &self.device else {
            return false;
        };
        let events = calls.events();
        let new = events.get(self.counted..).unwrap_or_default();
        let new = new.iter().map(Event::kept_bytes);
        self.bytes = new.fold(self.bytes, usize::saturating_add);
        self.counted = events.len();
        events.len() >= MAX_CALLS || held.saturating_add(self.bytes) >= MAX_KEPT_BYTES
    }
}

/// Where the calls of a mask's group go.
enum Kept<'a> {
    Calls(RecordingDevice),
    /// Once they are more than are kept, what draws them.
    Drawn(Box<Values<'a>>),
}

/// A drawing of the values of a mask, over the pixels it can have any in.
struct Values<'a> {
    renderer: Renderer<'a>,
    /// Those pixels; `None` where the mask has none on the page, and what comes
    /// is drawn nowhere.
    pixels: Option<Pixels>,
    /// Whether the renderer took the mask, whose group it is running.
    is_begun: bool,
}

impl<'a> Writer<'a> {
    /// What takes the calls of a mask's group, where one is being run.
    pub(super) fn kept(&mut self) -> Option<&mut dyn Device> {
        if self.keeping.as_mut()?.is_full(self.kept_bytes) {
            self.draw_what_is_kept();
        }
        match &mut self.keeping.as_mut()?.device {
            Kept::Calls(calls) => Some(calls),
            Kept::Drawn(values) => Some(&mut values.renderer),
        }
    }

    /// Goes on with the mask being kept as a drawing of it.
    fn draw_what_is_kept(&mut self) {
        let Some(mut keeping) = self.keeping.take() else {
            return;
        };
        if let Kept::Calls(calls) = &keeping.device {
            let values = self.values_of(&keeping.source, calls.events());
            keeping.device = Kept::Drawn(Box::new(values));
        }
        self.keeping = Some(keeping);
    }

    /// A `gs` set `mask`: its group's calls follow.
    pub(super) fn begin_mask(
        &mut self,
        mask: &MaskGroup,
        bbox: &[PathSegment],
        state: &GraphicsState,
    ) -> bool {
        if let Some(kept) = self.kept() {
            let is_entered = kept.begin_soft_mask(mask, bbox, state);
            if let Some(keeping) = &mut self.keeping {
                keeping.depth += usize::from(is_entered);
            }
            return is_entered;
        }
        if self.spent {
            return false;
        }
        let scope = match &self.glyphs {
            Scope::Borrowed(_) => None,
            Scope::Owned(scope) => Some(Arc::clone(scope)),
        };
        // Everything in it is entered: a group of its own is a group of its
        // content, and a mask within it one more to keep.
        let calls = RecordingDevice::new().answering(Answers {
            forms: true,
            groups: true,
            soft_masks: true,
            cancelled: false,
        });
        self.keeping = Some(Keeping {
            source: Source {
                mask: mask.clone(),
                bbox: bbox.to_vec(),
                state: state.clone(),
                scope,
                calls: Vec::new(),
            },
            device: Kept::Calls(calls),
            depth: 0,
            counted: 0,
            bytes: 0,
        });
        true
    }

    /// The mask's group has run: the mask is in force.
    pub(super) fn end_mask(&mut self) {
        if let Some(keeping) = self.keeping.as_mut().filter(|keeping| keeping.depth > 0) {
            keeping.depth -= 1;
            if let Some(kept) = self.kept() {
                kept.end_soft_mask();
            }
            return;
        }
        let Some(mut keeping) = self.keeping.take() else {
            return;
        };
        keeping.is_full(self.kept_bytes);
        let Keeping {
            mut source,
            device,
            bytes,
            ..
        } = keeping;
        let (vectors, picture) = match device {
            Kept::Calls(calls) => {
                source.calls = calls.into_events();
                // An entered group is clipped to its box before anything is run
                // in it. One of no call at all is one a recording has as passed
                // over, for a budget that was spent, and a render keeps the mask
                // there was then.
                if source.calls.is_empty() && !source.bbox.is_empty() {
                    return;
                }
                if let Some(held) = self
                    .masks
                    .iter()
                    .position(|held| held.source.is_same(&source))
                {
                    self.now.soft = Some(held);
                    return;
                }
                self.kept_bytes = self.kept_bytes.saturating_add(bytes);
                (None, None)
            }
            Kept::Drawn(values) => (Some(None), self.define_picture(&source, *values)),
        };
        self.masks.push(MaskEntry {
            source: Rc::new(source),
            vectors,
            picture,
        });
        self.now.soft = Some(self.masks.len() - 1);
    }

    /// Writes an element that draws within `bounds`, in SVG units, and has
    /// `segments` of path, under the soft mask in force.
    pub(super) fn draw(&mut self, element: &str, segments: usize, bounds: [f64; 4]) -> bool {
        if self.spent {
            return false;
        }
        match self.now.soft {
            None => self.now.close_run(),
            Some(mask) => {
                let cut = self.clip_bounds();
                let bounds = [
                    bounds[0].max(cut[0]),
                    bounds[1].max(cut[1]),
                    bounds[2].min(cut[2]),
                    bounds[3].min(cut[3]),
                ];
                let run = self.now.run.as_mut();
                if let Some(run) = run.filter(|run| run.takes(mask, bounds)) {
                    run.held.push(bounds);
                } else if !self.begin_run(mask, bounds) {
                    return false;
                }
            }
        }
        let clips = self.now.clips.iter().map(|clip| clip.path.len());
        self.now.cost = self.now.cost.plus(Cost {
            nodes: 1,
            segments: clips.fold(segments, usize::saturating_add),
        });
        self.put(element)
    }

    /// Opens a `<g>` that names the mask.
    fn begin_run(&mut self, mask: usize, bounds: [f64; 4]) -> bool {
        self.now.close_run();
        let Some(id) = self.mask_id(mask) else {
            return false;
        };
        if !self.put(&format!("<g mask=\"url(#m{id})\">\n")) {
            return false;
        }
        self.now.run = Some(Run {
            mask,
            held: vec![bounds],
        });
        true
    }

    /// The `<mask>` that one more element names for the soft mask at `index`,
    /// written if it wasn't yet: of vectors where the mask is stated by them and
    /// a reader still expands what they come to, and otherwise a picture. `None`
    /// once the budget is spent.
    pub(super) fn mask_id(&mut self, index: usize) -> Option<u32> {
        let entry = self.masks.get(index)?;
        let source = Rc::clone(&entry.source);
        let vectors = match entry.vectors {
            Some(vectors) => vectors,
            None => {
                let vectors = self.define_vectors(&source);
                self.masks.get_mut(index)?.vectors = Some(vectors);
                vectors
            }
        };
        if let Some((id, cost)) = vectors {
            let cost = self.now.cost.plus(cost);
            if cost.is_within(Cost::PAGE) {
                self.now.cost = cost;
                return Some(id);
            }
        }
        if self.spent {
            return None;
        }
        let id = match self.masks.get(index)?.picture {
            Some(id) => id,
            None => {
                let values = self.values_of(&source, &source.calls);
                let id = self.define_picture(&source, values)?;
                self.masks.get_mut(index)?.picture = Some(id);
                id
            }
        };
        // The picture, in the region a mask has.
        self.now.cost = self.now.cost.plus(Cost {
            nodes: 1,
            segments: 5,
        });
        Some(id)
    }

    /// Writes the mask as a `<mask>` of its content; `None` where that doesn't
    /// state it, or is too much to be read for each element it masks.
    fn define_vectors(&mut self, source: &Source) -> Option<(u32, Cost)> {
        let tone = Tone::of(&source.mask).filter(|_| source.is_a_mean())?;
        let ground = source.ground();
        // 11.6.5.2 and 8.10.1: the group's names are its own `/Resources`', as a
        // form's are, or those of the scope that set it.
        let set_in = source.scope.as_deref().unwrap_or(self.resources);
        let own = set_in.object_resources(source.mask.form.stream);
        let scope = own.or_else(|| source.scope.clone());
        let scope = scope.map_or(Scope::Borrowed(self.resources), Scope::Owned);
        let glyphs = std::mem::replace(&mut self.glyphs, scope);
        let outer = std::mem::replace(
            &mut self.now,
            Drawing {
                tone: Some(tone),
                ..Drawing::default()
            },
        );
        self.aside = self.aside.saturating_add(outer.body.len());
        if ground > 0 {
            let (w, h) = (num(self.geometry.width), num(self.geometry.height));
            let grey = colour_bytes((ground, ground, ground));
            self.put(&format!("<path d=\"M0 0H{w}V{h}H0Z\" fill=\"{grey}\"/>\n"));
        }
        replay(&source.calls, self);
        self.now.close();
        let drawn = std::mem::replace(&mut self.now, outer);
        self.aside = self.aside.saturating_sub(self.now.body.len());
        self.glyphs = glyphs;
        if self.spent || !drawn.cost.is_within(Cost::MASK) {
            return None;
        }
        let id = self.define_mask(&drawn.body)?;
        Some((id, drawn.cost))
    }

    /// A drawing of the mask's values that has been given `calls` of its group.
    fn values_of(&self, source: &Source, calls: &[Event]) -> Values<'a> {
        // The page where the mask has a value everywhere, and the group's box
        // where it has none outside it.
        let bounds = if source.ground() > 0 || source.bbox.is_empty() {
            [0.0, 0.0, self.geometry.width, self.geometry.height]
        } else {
            path_bounds(&source.bbox, &self.base)
        };
        let pixels = self.pixels_in(bounds);
        let nowhere = tinker_pdf_render::PixelRegion::new(0, 0, 1, 1);
        let (region, base, page) = match &pixels {
            Some(pixels) => (pixels.region, pixels.base, pixels.page),
            None => (nowhere, self.base, (1, 1)),
        };
        let canvas = region_canvas_clear(region, PixelFormat::Rgba8);
        let mut renderer =
            Renderer::new(canvas, base, self.resources).with_page_size(page.0, page.1);
        if let Some(scope) = &source.scope {
            let scope: Arc<PageResources> = Arc::clone(scope);
            renderer.push_resources(scope);
        }
        let is_begun = renderer.begin_soft_mask(&source.mask, &source.bbox, &source.state);
        if is_begun && pixels.is_some() {
            replay(calls, &mut renderer);
        }
        Values {
            renderer,
            pixels,
            is_begun,
        }
    }

    /// Writes the mask as a `<mask>` of one picture: white, as opaque as the mask
    /// has it at each pixel.
    fn define_picture(&mut self, source: &Source, values: Values<'_>) -> Option<u32> {
        let Values {
            mut renderer,
            pixels,
            is_begun,
        } = values;
        let Some(pixels) = pixels else {
            // It has no value on the page, and masks everything away.
            return self.define_mask("");
        };
        if is_begun {
            renderer.end_soft_mask();
        }
        // Painting the page white under the mask leaves each pixel the mask's
        // value for its alpha.
        let (w, h) = (self.geometry.width + 1.0, self.geometry.height + 1.0);
        let back = inverse(&self.base)?;
        let corner = |x: f64, y: f64| back.apply(x, y);
        let line = |(x, y): (f64, f64)| PathSegment::LineTo { x, y };
        let (x, y) = corner(-1.0, -1.0);
        let sheet = [
            PathSegment::MoveTo { x, y },
            line(corner(w, -1.0)),
            line(corner(w, h)),
            line(corner(-1.0, h)),
            PathSegment::Close,
        ];
        let white = GraphicsState {
            fill_color: Rgb {
                r: 255,
                g: 255,
                b: 255,
            },
            ..GraphicsState::new(Matrix::IDENTITY)
        };
        renderer.fill_path(&sheet, &white, false);
        let (canvas, warnings) = renderer.finish();
        for warning in warnings {
            self.warn(SvgWarning::Render(warning));
        }
        let png = png(canvas.width, canvas.height, canvas.stride, &canvas.data)?;
        let mut element = self.picture(&png, None, &pixels.to_page, "")?;
        element.push('\n');
        let id = self.define_mask(&element)?;
        self.warn(SvgWarning::SoftMaskRasterised {
            group: source.group(),
        });
        Some(id)
    }

    /// A colour as it is written: itself on the page, and in a mask's content the
    /// grey of its value.
    pub(super) fn toned(&self, rgb: (u8, u8, u8)) -> (u8, u8, u8) {
        match &self.now.tone {
            None => rgb,
            Some(tone) => {
                let value = tone.value(rgb);
                (value, value, value)
            }
        }
    }

    pub(super) fn colour(&self, rgb: Rgb) -> String {
        colour_bytes(self.toned((rgb.r, rgb.g, rgb.b)))
    }

    /// Writes a `<mask>` over the whole page.
    fn define_mask(&mut self, content: &str) -> Option<u32> {
        let id = self.id();
        let (w, h) = (num(self.geometry.width), num(self.geometry.height));
        self.define(&format!(
            "<mask id=\"m{id}\" maskUnits=\"userSpaceOnUse\" x=\"0\" y=\"0\" \
             width=\"{w}\" height=\"{h}\">\n{content}</mask>\n"
        ))
        .then_some(id)
    }
}
