//! Drawing annotation appearance streams (12.5.5).
//!
//! An annotation is not drawn by interpreting what it means — a viewer does
//! not decide what a "square" looks like — but by running the form XObject in
//! its `/AP` through the ordinary content pipeline. That is what makes an
//! annotation look the same in every viewer, and it is why the writing side
//! synthesizes appearances rather than leaving them out.
//!
//! The one piece of real work is the algorithm in 12.5.5 that fits the form
//! onto the annotation's rectangle. Getting it wrong shifts every annotation
//! in the file by a little, which is the kind of bug that survives review
//! because each individual page still looks plausible.
//!
//! # The layers it is in
//!
//! An annotation draws where its flags let it and two `/OC` entries do. One is its own:
//! "Before the annotation is drawn, its visibility shall be determined based on this
//! entry as well as the annotation flags" (Table 166). The other is that of the form that
//! is its appearance, which has one as any form may: "Before the form is processed, its
//! visibility shall be determined based on this entry. If it is determined to be
//! invisible, the entire form shall be skipped, as if there were no Do operator to invoke
//! it" (Table 95). That one goes "along with the current visibility state in the context
//! in which the XObject is invoked" (8.11.3.3), which for an appearance is whether its
//! annotation is shown.
//!
//! # What answers another annotation
//!
//! A reply is not drawn by itself, whatever its flags say: "Conforming readers shall not
//! display replies to an annotation individually but together in the form of threaded
//! comments" (Table 170). [`tinker_pdf_cos::answers`] says which markup annotations of a page
//! are replies to others there, and `crate::review` reads their threads. A subordinate of a
//! group (`/RT /Group`), of which the standard says no such thing, is drawn as any annotation
//! is.
//!
//! # The group it is, and the mode it is painted in
//!
//! The appearance is one transparency group, composited with the page and the
//! annotations painted before it. 12.5.5: "If the appearance's stream dictionary does
//! not contain a Group entry, it shall be treated as a non-isolated, non-knockout
//! transparency group. Otherwise, the isolated and knockout values specified in the
//! group dictionary (see 11.6.6) shall be used."
//!
//! The annotation's `/BM`, an entry of ISO 32000-2, is the blend mode the group is
//! composited in. It is read whatever version the document declares. This rests on the
//! PDF Association's errata to 32000-2
//! (`github.com/pdf-association/pdf-issues` at `d9b2519`,
//! `docs/32000-2-2020/clause12.md`): under 12.5.2, issues 23 and 34, which ISO has
//! approved, take `BM` out of the entries a reader ignores when it renders an
//! appearance and leave `CA` and `ca` among them; under 12.5.5, issue 850, which is
//! not marked so, has the group composited "using the value of the BM entry in the
//! annotation dictionary" and a soft mask of `None`. The Arlington model
//! (`github.com/pdf-association/arlington-pdf-model` at `0983c7d`) gives the entry
//! to every annotation since 2.0: a name, never an array of them, and `Normal` where
//! there is none.

use std::sync::Arc;

use tinker_pdf_content::{
    interpret_appearance, replay, AppearanceForm, BlendMode, Composition, Device, Event, Matrix,
};
use tinker_pdf_cos::appearance::{form_space, is_standard_annotation, AppearanceKind};
use tinker_pdf_cos::{
    marks_a_view, pages as cos_pages, CosDocument, Dict, Listed, ObjRef, Object, Rect, Replies,
    Resolve,
};
use tinker_pdf_render::{DisplayRecorder, PixelFrame, RenderWarning, Renderer};

use crate::annotations::AnnotationFlags;
use crate::copies::followed;
use crate::fonts::Faces;
use crate::render_part::NotDrawn;
use crate::resources::{GroupAttributes, Operation, PageResources};
use crate::three_d::on_page::{is_3d, Artworks, Markup, Normal, OnPage, Scenes, Sitting};
use crate::three_d::ArtworkRendering;
use crate::{RenderOptions, Usage};

/// A device an appearance can be drawn through: one that resolves images,
/// shadings and patterns by name in a scope it is handed, because an
/// appearance's names are its own (12.5.5). The renderer, the SVG writer
/// when it draws a page the direct way, and the collector behind
/// `Page::images`, which lists the images an appearance draws.
pub(crate) trait AppearanceDevice: Device {
    /// Resolves names in `scope` until the matching [`pop_scope`].
    ///
    /// [`pop_scope`]: AppearanceDevice::pop_scope
    fn push_scope(&mut self, scope: Arc<PageResources>);
    /// Goes back to the scope in force before the last [`push_scope`].
    ///
    /// [`push_scope`]: AppearanceDevice::push_scope
    fn pop_scope(&mut self);

    /// Told before each annotation [`draw`] hands on, drawn or hidden, its
    /// position in `/Annots` and whether it is a widget: what a command
    /// stream's writer records each appearance with, so a replay draws the
    /// kinds a render asks for, what a page's vector data names each
    /// appearance's scope by, and what a page's image list names each
    /// placement an appearance makes by. Every other device draws what it is
    /// handed, and is told nothing.
    fn annotation(&mut self, _index: usize, _widget: bool) {}

    /// Told before an appearance is drawn that is a transparency group and is
    /// painted element by element, which its group's being neither isolated nor
    /// a knockout group lets it be: what a page's analysis counts beside the
    /// groups the interpreter offers ([`Device::begin_group`]).
    fn appearance_group(&mut self) {}

    /// The pixels it draws, for the artwork of a 3D annotation to be drawn in
    /// (`crate::three_d::on_page`). A device that has none is handed the normal
    /// appearance of every annotation.
    fn pixels(&mut self) -> Option<PixelFrame> {
        None
    }

    /// Told what drawing an artwork met, for the render to report.
    fn report(&mut self, _warning: RenderWarning) {}
}

impl AppearanceDevice for Renderer<'_> {
    fn push_scope(&mut self, scope: Arc<PageResources>) {
        self.push_resources(scope);
    }

    fn pop_scope(&mut self) {
        self.pop_resources();
    }

    fn pixels(&mut self) -> Option<PixelFrame> {
        Some(self.pixel_frame())
    }

    fn report(&mut self, warning: RenderWarning) {
        self.warn(warning);
    }
}

/// An appearance drawn through the render controls' filter
/// (`docs/design/render-controls.md`) resolves its names in the scopes of the
/// device behind it, and is told of as that device is: a scope is no class
/// of content. The appearance is a stream of its own, in no text object that
/// what is drawn before it left open.
impl<D: AppearanceDevice> AppearanceDevice for tinker_pdf_content::Culled<'_, D> {
    fn push_scope(&mut self, scope: Arc<PageResources>) {
        self.begin_apart();
        self.inner_mut().push_scope(scope);
    }

    fn appearance_group(&mut self) {
        self.inner_mut().appearance_group();
    }

    fn pop_scope(&mut self) {
        self.inner_mut().pop_scope();
        self.end_apart();
    }

    fn annotation(&mut self, index: usize, widget: bool) {
        self.inner_mut().annotation(index, widget);
    }

    fn pixels(&mut self) -> Option<PixelFrame> {
        self.inner_mut().pixels()
    }

    fn report(&mut self, warning: RenderWarning) {
        self.inner_mut().report(warning);
    }
}

/// Which annotations a render draws by their kind: widget annotations
/// (12.5.6.19), and every other kind beside them
/// (`crate::RenderOptions::widgets` and `other_annotations`,
/// `docs/design/render-usage.md`); and which it draws of a 3D annotation, its
/// artwork or its normal appearance (`crate::RenderOptions::artwork`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Kinds {
    /// Whether widgets are drawn.
    pub(crate) widgets: bool,
    /// Whether every annotation that is not a widget is drawn.
    pub(crate) others: bool,
    /// Whether the artwork of a 3D annotation is.
    pub(crate) artwork: ArtworkRendering,
}

impl Kinds {
    /// Every kind, by its normal appearance: a page's annotations as whatever
    /// has no pixels draws them.
    pub(crate) const ALL: Kinds = Kinds {
        widgets: true,
        others: true,
        artwork: ArtworkRendering::Never,
    };

    /// The kinds `options` draws: none where `annotations` is off, which
    /// still means no annotation of any kind.
    pub(crate) fn of(options: &RenderOptions) -> Kinds {
        Kinds {
            widgets: options.annotations && options.widgets,
            others: options.annotations && options.other_annotations,
            artwork: options.artwork,
        }
    }

    /// Whether an annotation, a widget or not, is drawn.
    pub(crate) fn draws(self, widget: bool) -> bool {
        if widget {
            self.widgets
        } else {
            self.others
        }
    }
}

/// Draws every annotation of a page of the `kinds` asked for that `op`, the
/// render's operation, draws — by its flags and the layers it is in, under the
/// operation's usage and states ([`prepare`]) — each placed where `placement`
/// puts it, each appearance's scopes read through its decoded streams, so an
/// appearance two annotations share and a font two appearances draw are
/// decoded once, and count into its tally when the render is counting. One
/// that a layer hides is reported as content in that layer is
/// ([`note_hidden`]). A 3D annotation's artwork is drawn in place of its
/// appearance where the `kinds` ask for it and `device` has pixels.
pub(crate) fn draw(
    doc: &Arc<CosDocument>,
    page: &cos_pages::Page,
    provider: Option<&Arc<Faces>>,
    device: &mut impl AppearanceDevice,
    op: &Operation,
    placement: Placement,
    kinds: Kinds,
) {
    let mut sitting = Sitting {
        doc,
        provider,
        op,
        placement,
        asked: kinds.artwork,
        scenes: &mut Scenes::default(),
    };
    each_appearance(doc, page, op, kinds, |index, widget, shown| {
        device.annotation(index, widget);
        let markup = shown.markup;
        if markup.is_some_and(|markup| !markup.is_seen(index, &mut sitting, device)) {
            return;
        }
        let artwork = shown.artwork;
        if artwork.is_some_and(|artwork| artwork.draw(&mut sitting, device)) {
            return;
        }
        if let Some(appearance) = shown.appearance {
            draw_prepared(doc, &appearance, provider, device, op, placement);
        } else if let Some(layer) = shown.hidden {
            note_hidden(device, &layer);
        }
    });
}

/// An annotation a layer hides, told to `device` as the interpreter tells
/// it of content in a layer that is off: an `/OC` scope that hides, holding
/// nothing — so the renderer and the SVG writer report the layer by its label
/// as `RenderWarning::HiddenOptionalContent` (ruling 10), a recorder records
/// the two calls for every replay to report it, and nothing is drawn.
fn note_hidden(device: &mut impl Device, layer: &str) {
    device.begin_marked_content(b"OC", false, Some(layer), None);
    device.end_marked_content();
}

/// One annotation's appearance as a retained page keeps it: what it draws,
/// beside whether it is a widget, so a replay draws only the kinds its render
/// asks for (`crate::RenderOptions::widgets`, `other_annotations`).
pub(crate) struct Recorded {
    /// Its position in the page's `/Annots`.
    pub(crate) index: usize,
    /// Whether it is a widget annotation (12.5.6.19).
    pub(crate) widget: bool,
    /// What it draws, but where [`Self::artwork`] is drawn in its place: no calls
    /// for an annotation that has nothing else.
    pub(crate) kept: Kept,
    /// What a 3D annotation shows, drawn at each replay that asks for it, in the
    /// pixels that has.
    pub(crate) artwork: Option<Arc<OnPage>>,
    /// What a markup made for a view of a 3D annotation is drawn with, or not at
    /// all: each replay finds out which (13.6.6).
    pub(crate) markup: Option<Markup>,
}

impl Recorded {
    /// Whether a render of these kinds draws it, but where it is made for an
    /// artwork that cannot be drawn.
    pub(crate) fn is_drawn(&self, kinds: Kinds) -> bool {
        let markup = self.markup.as_ref();
        kinds.draws(self.widget) && markup.is_none_or(|on| on.is_wanted(kinds.artwork))
    }

    /// What a replay draws that has no pixels, and so no artworks and nothing that
    /// is made for a view of one: what the annotation is without.
    pub(crate) fn plain(&self) -> Option<&Kept> {
        self.markup.is_none().then_some(&self.kept)
    }

    /// Whether what a render of these kinds draws of it takes the artwork of a 3D
    /// annotation: its own, where that is wanted, or the one it is made for a view of.
    pub(crate) fn takes_an_artwork(&self, kinds: Kinds) -> bool {
        let artwork = self.artwork.as_ref();
        artwork.is_some_and(|artwork| artwork.is_wanted(kinds.artwork)) || self.markup.is_some()
    }

    /// What a render of these kinds under `placement` draws of it, where that is its
    /// calls and no more.
    pub(crate) fn calls(&self, kinds: Kinds, placement: Placement) -> Option<&Kept> {
        let is_moved = self.kept.moved(placement).is_some();
        (!is_moved && !self.takes_an_artwork(kinds)).then_some(&self.kept)
    }

    /// Draws it whole on `device`, as a direct render does: a 3D annotation's
    /// artwork, where that is asked for and can be drawn, and otherwise what was
    /// recorded ([`Kept::draw`]).
    pub(crate) fn draw(
        &self,
        sitting: &mut Sitting<'_>,
        resources: &PageResources,
        device: &mut impl AppearanceDevice,
    ) {
        let markup = self.markup.as_ref();
        if markup.is_some_and(|markup| !markup.is_seen(self.index, sitting, device)) {
            return;
        }
        let artwork = self.artwork.as_ref();
        if artwork.is_some_and(|artwork| artwork.draw(sitting, device)) {
            return;
        }
        let (doc, provider, placement) = (sitting.doc, sitting.provider, sitting.placement);
        self.kept.draw(doc, provider, placement, resources, device);
    }
}

/// What a retained page keeps of one annotation's appearance.
pub(crate) struct Kept {
    /// The scope the renderer resolves its names in.
    pub(crate) scope: Arc<PageResources>,
    /// The calls its content makes where nothing moves it.
    pub(crate) events: Vec<Event>,
    /// Whether those are of a transparency group painted element by element
    /// ([`AppearanceDevice::appearance_group`]).
    is_group: bool,
    /// The appearance itself, prepared, where `/NoZoom` or `/NoRotate` places it at
    /// render time: what a render that moves it interprets where that puts it, which
    /// is the render's magnification's to say (`docs/design/render-usage.md`).
    movable: Option<Appearance>,
}

impl Kept {
    /// What moves it under `placement`, or `None` where nothing does.
    pub(crate) fn moved_by(&self, placement: Placement) -> Option<Matrix> {
        self.movable.as_ref()?.moved_by(placement)
    }

    /// The appearance itself, where `placement` moves it: what is drawn is that, and
    /// not the calls.
    pub(crate) fn moved(&self, placement: Placement) -> Option<&Appearance> {
        let movable = self.movable.as_ref();
        movable.filter(|movable| movable.moved_by(placement).is_some())
    }

    /// Draws it on `device`: its calls, its scope bound to the operation `resources`
    /// serve, and where `placement` moves it, its content interpreted there, as a
    /// direct render interprets it.
    pub(crate) fn draw(
        &self,
        doc: &Arc<CosDocument>,
        provider: Option<&Arc<Faces>>,
        placement: Placement,
        resources: &PageResources,
        device: &mut impl AppearanceDevice,
    ) {
        if let Some(appearance) = self.moved(placement) {
            let op = resources.operation();
            return draw_prepared(doc, appearance, provider, device, op, placement);
        }
        device.push_scope(resources.bind(&self.scope));
        if self.is_group {
            device.appearance_group();
        }
        replay(&self.events, device);
        device.pop_scope();
    }
}

/// Every annotation of a page that `op` draws, recorded rather than drawn.
///
/// The same appearances [`draw`] draws, in the same order, through the same
/// [`prepare`] and the same interpretation — only the device differs, and it
/// is the `recorder` the page's content was recorded through, so the answers
/// it gives carry on from where the content left them exactly as a renderer's
/// do when it draws the annotations after the content. The recording is `op`,
/// the operation the page's content was recorded in, so what its usage and
/// states hide is not recorded; one a layer hides is recorded as the two
/// calls that report that layer ([`note_hidden`]) and nothing else.
///
/// One that `/NoZoom` or `/NoRotate` places is kept prepared beside its calls
/// ([`Kept`]), which are those of a render that does not move it: where another
/// draws it is that one's magnification's to say. The answers the recorder gives
/// the annotations after it are the ones a renderer gives them wherever it has
/// drawn it, since they depend on the content and not on where it is placed. What
/// a 3D annotation shows is kept beside its normal appearance
/// ([`Recorded::artwork`]), since which of them is drawn is each render's to say;
/// what it has on top of that is run here too, and its calls dropped, for the same
/// answers.
pub(crate) fn record(
    doc: &Arc<CosDocument>,
    page: &cos_pages::Page,
    provider: Option<&Arc<Faces>>,
    recorder: &mut DisplayRecorder,
    op: &Operation,
) -> Vec<Recorded> {
    let mut out = Vec::new();
    // The calls of what draws nothing: none, or those that report a layer.
    let bare = |events| Kept {
        scope: Arc::new(PageResources::from_dict_in(
            doc,
            Dict::new(),
            provider,
            Operation::none(),
        )),
        events,
        is_group: false,
        movable: None,
    };
    let kinds = Kinds {
        artwork: ArtworkRendering::Always,
        ..Kinds::ALL
    };
    each_appearance(doc, page, op, kinds, |index, widget, shown| {
        let mut push = |kept, artwork, markup| {
            out.push(Recorded {
                index,
                widget,
                kept,
                artwork,
                markup,
            });
        };
        let Shown {
            appearance,
            hidden,
            artwork,
            markup,
        } = shown;
        if let Some(artwork) = &artwork {
            artwork.rehearse(doc, provider, op, recorder);
            drop(recorder.take());
        }
        let Some(appearance) = appearance else {
            if let Some(layer) = hidden {
                note_hidden(recorder, &layer);
            }
            return push(bare(recorder.take()), artwork, markup);
        };
        // Two resource objects over one dictionary, as `draw_prepared` makes
        // them: the interpreter's, used up here in the recording, and the
        // renderer's, kept past it and handed to each replay bound to the
        // replay's operation.
        let resources =
            PageResources::from_dict_in(doc, appearance.resources.clone(), provider, op.clone());
        let scope = Arc::new(PageResources::from_dict_in(
            doc,
            appearance.resources.clone(),
            provider,
            Operation::none(),
        ));
        appearance.interpret(appearance.transform, recorder, &resources, 0);
        let kept = Kept {
            scope,
            events: recorder.take(),
            is_group: appearance.is_group,
            movable: appearance.is_placed().then_some(appearance),
        };
        push(kept, artwork, markup);
    });
    out
}

/// What an annotation shows, as [`each_appearance`] hands it on.
struct Shown {
    /// Its normal appearance, prepared, which only a 3D annotation may lack where no
    /// layer hides it.
    appearance: Option<Appearance>,
    /// The label of the layer that hides that appearance under the operation's states
    /// ([`hidden_by`]), reported as content in the layer is ([`note_hidden`]).
    hidden: Option<String>,
    /// What it shows where it is a 3D annotation and the kinds ask for that.
    artwork: Option<Arc<OnPage>>,
    /// What has to be seen for it to be drawn, where it is made for a view.
    markup: Option<Markup>,
}

/// Every annotation of a page of the `kinds` asked for that `op` draws,
/// prepared, in `/Annots` order, beside its position there and whether it is
/// a widget, each appearance decoded once `op`, the render's operation — and
/// every one a layer hides, by that layer's label. An annotation of a kind not
/// asked for is passed over before anything of it is read, and one made for a view
/// of a 3D annotation where that shows no such view (13.6.6).
fn each_appearance(
    doc: &Arc<CosDocument>,
    page: &cos_pages::Page,
    op: &Operation,
    kinds: Kinds,
    mut each: impl FnMut(usize, bool, Shown),
) {
    let list = annots_of(doc, page);
    let Some(entries) = list.as_array() else {
        return;
    };
    // What the page's artworks are read with, once there is one.
    let mut artworks = None;
    let replies = Replies::among(entries);

    for (index, annotation) in dictionaries(doc, entries) {
        let widget = is_widget(doc, &annotation);
        if !kinds.draws(widget) {
            continue;
        }
        let scope = page.resources.as_ref();
        let listed = Listed {
            dict: &annotation,
            place: index,
            replies: &replies,
        };
        let prepared = prepare(doc, scope, &listed, AppearanceKind::Normal, op);
        let read = || Artworks::of(doc, page, entries);
        let artwork = kinds.artwork != ArtworkRendering::Never && is_3d(doc, &annotation);
        let artwork = artwork.then(|| {
            let artworks = artworks.get_or_insert_with(read);
            artwork_of(doc, &listed, op, &prepared, artworks)
        });
        let artwork = artwork.flatten();
        let markup = prepared.as_ref().ok().and_then(|appearance| {
            if !marks_a_view(&**doc, &annotation) {
                return None;
            }
            let artworks = artworks.get_or_insert_with(read);
            let markup = markup_of(doc, &annotation, appearance, op, kinds.artwork, artworks);
            Some(markup)
        });
        let markup = match markup {
            Some(None) => continue,
            markup => markup.flatten(),
        };
        let (appearance, hidden) = match prepared {
            Ok(appearance) => (Some(appearance), None),
            // Content in a layer that is off is reported, and so is an
            // annotation its layer hides (ruling 10).
            Err(NotDrawn::OptionalContentOff) => {
                let layer = hidden_by(doc, &annotation, AppearanceKind::Normal, op);
                (None, layer)
            }
            // Every other reason `prepare` gives for drawing nothing is a
            // reason a page draws nothing there and says nothing: ruling 2, a
            // page renders what it can. `Page::render_annotation` is the
            // caller that names them.
            Err(_) => (None, None),
        };
        if appearance.is_none() && hidden.is_none() && artwork.is_none() {
            continue;
        }
        let shown = Shown {
            appearance,
            hidden,
            artwork,
            markup,
        };
        each(index, widget, shown);
    }
}

/// A page's `/Annots`, an array where it has annotations.
fn annots_of(doc: &CosDocument, page: &cos_pages::Page) -> Arc<Object> {
    let page = doc.get(page.reference).ok();
    let page = page.as_deref().and_then(Object::as_dict);
    page.map_or_else(
        || Arc::new(Object::Null),
        |page| doc.resolve_key(page, doc.intern(b"Annots")),
    )
}

/// Every annotation dictionary among `entries`, a page's `/Annots`, beside its position
/// there.
fn dictionaries<'a>(
    doc: &'a CosDocument,
    entries: &'a [Object],
) -> impl Iterator<Item = (usize, Dict)> + 'a {
    // Resolved individually so one broken annotation costs its own
    // appearance and not the rest of the page (ruling 2).
    entries.iter().enumerate().filter_map(|(index, entry)| {
        let annotation = match entry {
            Object::Dict(own) => own.clone(),
            apart => doc.resolve(apart).as_dict()?.clone(),
        };
        Some((index, annotation))
    })
}

/// The rectangles of the widget annotations of a page (12.5.6.19), whether each is shown
/// or not: where the page has a field already.
pub(crate) fn widget_rects(doc: &CosDocument, page: &cos_pages::Page) -> Vec<Rect> {
    let list = annots_of(doc, page);
    let entries = list.as_array().unwrap_or_default();
    let widgets = dictionaries(doc, entries).filter(|(_, annotation)| is_widget(doc, annotation));
    widgets
        .filter_map(|(_, widget)| Rect::read(doc, &widget, doc.intern(b"Rect")))
        .collect()
}

/// The annotations of a page that `op`, a render's operation, shows by their normal
/// appearances, by their positions in `/Annots`: every one there is no [`refusal`] of,
/// whether or not it has something to draw, but for a markup made for a view of a 3D
/// annotation (13.6.6), which is not shown over that one's normal appearance.
pub(crate) fn shown(doc: &CosDocument, page: &cos_pages::Page, op: &Operation) -> Vec<usize> {
    let list = annots_of(doc, page);
    let entries = list.as_array().unwrap_or_default();
    let replies = Replies::among(entries);
    dictionaries(doc, entries)
        .filter(|(index, annotation)| {
            let listed = Listed {
                dict: annotation,
                place: *index,
                replies: &replies,
            };
            let refused = refusal(doc, &listed, AppearanceKind::Normal, op);
            refused.is_none() && !marks_a_view(doc, annotation)
        })
        .map(|(index, _)| index)
        .collect()
}

/// The artwork of a 3D annotation, where the annotation draws at all: whatever
/// keeps its normal appearance off the page by the flags, its `/OC` or its
/// `/Rect` keeps the artwork off it too, and whatever is wrong with the
/// appearance alone, or hides that alone, does not.
pub(crate) fn artwork_of(
    doc: &Arc<CosDocument>,
    annotation: &Listed<'_>,
    op: &Operation,
    prepared: &Result<Appearance, NotDrawn>,
    artworks: &mut Artworks<'_>,
) -> Option<Arc<OnPage>> {
    if let Some(known) = artworks.known(annotation.place) {
        return known;
    }
    let normal = match prepared {
        Ok(appearance) if appearance.bbox.is_some() => Normal::Within,
        Ok(_) => Normal::Anywhere,
        Err(_) => Normal::Missing,
    };
    if kept_off(doc, annotation, op).is_some() {
        return None;
    }
    let place = place_of(doc, annotation.dict).ok()?;
    artworks.read(doc, annotation.place, annotation.dict, place, normal)
}

/// A markup made for a view of a 3D annotation ([`marks_a_view`]) as a render that
/// asks for this of artworks draws it, or `None` where none does: that annotation
/// opens with another view, or is not drawn on this page.
pub(crate) fn markup_of(
    doc: &Arc<CosDocument>,
    markup: &Dict,
    appearance: &Appearance,
    op: &Operation,
    asked: ArtworkRendering,
    artworks: &mut Artworks<'_>,
) -> Option<Markup> {
    if asked == ArtworkRendering::Never {
        return None;
    }
    let made_for = artworks.made_for(doc, markup)?;
    let index = made_for.annotation?;
    let artwork = match artworks.known(index) {
        Some(known) => known,
        None => {
            let mut held = None;
            let entries = artworks.entries;
            let listed = Listed {
                dict: followed(&**doc, entries.get(index)?, &mut held).as_dict()?,
                place: index,
                replies: &Replies::among(entries),
            };
            let scope = artworks.resources.as_ref();
            let prepared = prepare(doc, scope, &listed, AppearanceKind::Normal, op);
            artwork_of(doc, &listed, op, &prepared, artworks)
        }
    };
    let within = appearance.bbox.map(|_| appearance.rect);
    made_for.on(
        artwork?,
        within.map(|rect| (rect, flags_of(&**doc, markup))),
    )
}

/// Why the flags keep `annotation` off a render naming `usage`, read from
/// `/F` and `/Subtype` alone (12.5.3 Table 167,
/// `docs/design/render-usage.md`), or `None` where they let it draw:
///
/// - `Hidden` draws in no usage;
/// - `Invisible` on a subtype ISO 32000 does not define, or none, draws in no
///   usage either: the flag "applies only to annotations which do not belong
///   to one of the standard annotation types and for which no annotation
///   handler is available", and this engine draws every annotation by its
///   appearance and has a handler for none;
/// - a print render draws only an annotation whose `Print` is set, `NoView`
///   or not — "The annotation may be printed (depending on the setting of the
///   Print flag)";
/// - every other render — a view, an export, and one naming no usage — hides
///   one whose `NoView` is set, and draws one whose `Print` is clear.
fn flag_refusal(doc: &CosDocument, annotation: &Dict, usage: Option<Usage>) -> Option<NotDrawn> {
    let flags = flags_of(doc, annotation);
    if flags.hidden() {
        return Some(NotDrawn::Hidden);
    }
    if flags.invisible()
        && !subtype(doc, annotation).is_some_and(|name| is_standard_annotation(&name))
    {
        return Some(NotDrawn::Invisible);
    }
    match usage {
        Some(Usage::Print) => (!flags.print()).then_some(NotDrawn::NotPrinted),
        Some(Usage::View | Usage::Export) | None => flags.no_view().then_some(NotDrawn::NoView),
    }
}

/// Whether `annotation` is a widget annotation (12.5.6.19), a form field's
/// appearance on the page: its `/Subtype` is `/Widget`.
fn is_widget(doc: &CosDocument, annotation: &Dict) -> bool {
    subtype(doc, annotation).is_some_and(|name| name.as_ref() == b"Widget")
}

/// The annotation's `/Subtype`, as the name's bytes.
fn subtype<R: Resolve + ?Sized>(doc: &R, annotation: &Dict) -> Option<Arc<[u8]>> {
    let subtype = doc.resolve_key(annotation, doc.intern(b"Subtype"));
    doc.name_bytes(subtype.as_name()?)
}

/// The label of the layer that hides `annotation`, shown by its appearance of `kind`,
/// under `op`'s optional-content states, or `None` where none does: the one its own
/// `/OC` names, which decides before anything of it is drawn (Table 166), and else the one
/// the `/OC` of the form that is that appearance names (Table 95). Both have to let it be
/// seen (8.11.3.3).
fn hidden_by(
    doc: &CosDocument,
    annotation: &Dict,
    kind: AppearanceKind,
    op: &Operation,
) -> Option<String> {
    layer_hiding(doc, annotation, op).or_else(|| {
        let form = doc.get(appearance_stream(doc, annotation, kind)?).ok()?;
        layer_hiding(doc, &form.as_stream()?.dict, op)
    })
}

/// The label of the layer `holder`'s `/OC` hides it by under `op`'s
/// optional-content states, or `None` where it has no `/OC` or its `/OC` shows
/// it. Read by the code that reads a content stream's `/OC`
/// ([`crate::optional::OptionalContent::layer_of`]), its fallbacks visible: a
/// group or a membership dictionary, labelled by its `/Name` or, for want of a
/// resource name, by its reference. Bound only for a `holder` that has an
/// `/OC`, so a page whose annotations and appearances carry none binds nothing
/// for them.
fn layer_hiding(doc: &CosDocument, holder: &Dict, op: &Operation) -> Option<String> {
    let object = holder.get(doc.intern(b"OC"))?;
    let fallback = object
        .as_objref()
        .map_or_else(|| "OC".to_string(), |r| format!("{} {} R", r.num, r.gen));
    let layer = op.optional(doc).layer_of(doc, object, &fallback);
    (!layer.visible).then_some(layer.label)
}

/// Where 12.5.3's two placement flags put an appearance in one render: the
/// magnification `/NoZoom` reads (`crate::RenderOptions::magnification`) and
/// the page's `/Rotate`, which `/NoRotate` reads — the page's frame alone,
/// never a region, so a tile draws the page's pixels (ruling 5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placement {
    /// The render's magnification, 1 where it was not a finite number above
    /// zero.
    magnification: f64,
    /// The page's `/Rotate`: 0, 90, 180 or 270.
    rotation: u16,
}

impl Placement {
    /// A render at `magnification` — read as 1 where it is not a finite
    /// number above zero, as a scale is — of a page whose `/Rotate` is
    /// `rotation`, normalised to a quarter turn.
    pub(crate) fn new(magnification: f64, rotation: u16) -> Placement {
        let magnification = if magnification.is_finite() && magnification > 0.0 {
            magnification
        } else {
            1.0
        };
        Placement {
            magnification,
            rotation: (rotation / 90 % 4) * 90,
        }
    }

    /// What moves an appearance fitted onto `rect`, flagged `no_zoom` and
    /// `no_rotate`, in default user space, or `None` where nothing does (12.5.3,
    /// `docs/design/render-usage.md`): about `P`, `/Rect`'s upper-left corner
    /// in default user space, `(min x, max y)` — "The upper-left corner of the
    /// annotation remains at the same point in default user space; the
    /// annotation pivots around that point" — `/NoZoom` scales by
    /// `1 / magnification`, so the appearance keeps the size it has at
    /// magnification 1, and `/NoRotate` turns counter-clockwise by the page's
    /// `/Rotate`, which the view's clockwise turn of the page undoes, so it
    /// stands as on an unturned page. A quarter turn's cosine and sine are
    /// exact, and so is the reciprocal of the magnification: nothing here is
    /// a transcendental (ruling 4).
    pub(crate) fn matrix(self, rect: Rect, no_zoom: bool, no_rotate: bool) -> Option<Matrix> {
        let zooms = no_zoom && self.magnification != 1.0;
        let turns = no_rotate && self.rotation != 0;
        if !zooms && !turns {
            return None;
        }
        let s = if zooms { 1.0 / self.magnification } else { 1.0 };
        let (cos, sin) = match (turns, self.rotation) {
            (true, 90) => (0.0, 1.0),
            (true, 180) => (-1.0, 0.0),
            (true, 270) => (0.0, -1.0),
            _ => (1.0, 0.0),
        };
        let (px, py) = Placement::pivot(rect);
        let (a, b, c, d) = (s * cos, s * sin, -s * sin, s * cos);
        // `x' = a x + c y + e` and `y' = b x + d y + f` leave `P` where it is.
        Some(Matrix {
            a,
            b,
            c,
            d,
            e: px - (a * px + c * py),
            f: py - (b * px + d * py),
        })
    }

    /// The point [`Placement::matrix`] moves an appearance fitted onto `rect` about,
    /// whatever the magnification and the rotation are: its upper left corner.
    pub(crate) fn pivot(rect: Rect) -> (f64, f64) {
        (rect.x0, rect.y1)
    }

    /// The box, as `(x0, y0, x1, y1)` in default user space, that `rect` is
    /// within once [`Placement::matrix`] has moved it: `rect` itself where
    /// nothing does.
    pub(crate) fn placed(self, rect: Rect, no_zoom: bool, no_rotate: bool) -> (f64, f64, f64, f64) {
        match self.matrix(rect, no_zoom, no_rotate) {
            Some(moved) => bounds_through(&moved, rect),
            None => (rect.x0, rect.y0, rect.x1, rect.y1),
        }
    }
}

/// The axis-aligned box, as `(x0, y0, x1, y1)`, of `rect`'s four corners
/// through `matrix`.
fn bounds_through(matrix: &Matrix, rect: Rect) -> (f64, f64, f64, f64) {
    let corners = [
        matrix.apply(rect.x0, rect.y0),
        matrix.apply(rect.x1, rect.y0),
        matrix.apply(rect.x1, rect.y1),
        matrix.apply(rect.x0, rect.y1),
    ];
    corners.iter().fold(
        (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ),
        |(x0, y0, x1, y1), &(x, y)| (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
    )
}

/// An annotation's appearance, ready to draw: the content and its `/BBox`, where 12.5.5's
/// fit puts it, the resources it resolves names in, the `/Rect` it was fitted onto, whether
/// 12.5.3's `/NoZoom` and `/NoRotate` place it at render time ([`Placement`]), and how it
/// is painted where it is not its elements painted one by one.
///
/// Split out of `draw_one` so that the page and `Page::render_annotation`
/// draw an annotation with one piece of code: the page ignores why a
/// `prepare` failed, and a caller asking for one annotation is told.
pub(crate) struct Appearance {
    rect: Rect,
    content: Arc<Vec<u8>>,
    /// The form's box, which clips what its content draws (8.10.2): one that
    /// paints outside it — which plenty do, because the box is often the
    /// *intended* extent rather than the drawn one — would otherwise spill
    /// across the page, over content that has nothing to do with the
    /// annotation. Where there is one, nothing is drawn outside `rect`.
    bbox: Option<[f64; 4]>,
    transform: Matrix,
    resources: Dict,
    no_zoom: bool,
    no_rotate: bool,
    /// How the group it is (12.5.5) is painted. `None` for one that is neither
    /// isolated nor a knockout group and is painted in `Normal`: its elements painted
    /// one by one are the group.
    composited: Option<Composited>,
    /// Whether that group is one its form states (11.6.6), where it is painted so.
    is_group: bool,
    /// The appearance stream's own reference, packed `num << 16 | gen` as a
    /// form's identity is ([`tinker_pdf_content::Form::stream`]): the stream
    /// a sequence it opens is in (14.7.4.2).
    stream: u64,
}

/// How an appearance is painted that is painted as one object.
struct Composited {
    /// The annotation's `/BM`, `Normal` where it has none.
    blend: BlendMode,
    /// The form's dictionary, whose `/Group` says what group it is.
    form: Dict,
}

impl Appearance {
    /// The rectangle the appearance is drawn within under `placement`:
    /// `/Rect` as [`Placement`] moves it, its axis-aligned box in default user
    /// space, which is `/Rect` itself where nothing moves it.
    pub(crate) fn placed_rect(&self, placement: Placement) -> (f64, f64, f64, f64) {
        placement.placed(self.rect, self.no_zoom, self.no_rotate)
    }

    /// Whether `/NoZoom` or `/NoRotate` places it at render time, so that a
    /// retained page keeps it prepared, and interprets it at each replay that
    /// moves it.
    fn is_placed(&self) -> bool {
        self.no_zoom || self.no_rotate
    }

    /// What moves it under `placement`, after 12.5.5's fit, or `None` where nothing
    /// does.
    fn moved_by(&self, placement: Placement) -> Option<Matrix> {
        placement.matrix(self.rect, self.no_zoom, self.no_rotate)
    }

    /// Runs the appearance through `device`, placed by `transform` and clipped to its
    /// form's box, its names resolved in `resources` and each sequence it opens in
    /// `stream`, or in none where that is 0 (14.7.4.2).
    fn interpret<D: Device>(
        &self,
        transform: Matrix,
        device: &mut D,
        resources: &PageResources,
        stream: u64,
    ) {
        let composition = self.composited.as_ref().map(|composited| Composition {
            // 12.5.5: a stream with no `/Group` is "a non-isolated, non-knockout
            // transparency group".
            group: resources
                .transparency_group(&composited.form)
                .unwrap_or_default(),
            blend: composited.blend,
        });
        let form = AppearanceForm {
            bbox: self.bbox,
            composition,
            stream,
        };
        interpret_appearance(&self.content, transform, &form, device, resources, None);
    }

    /// The transform the appearance is drawn through under `placement`:
    /// 12.5.5's fit, and then whatever [`Placement`] moves it by.
    fn transform_at(&self, placement: Placement) -> Matrix {
        match self.moved_by(placement) {
            Some(moved) => self.transform.then(&moved),
            None => self.transform,
        }
    }
}

/// Why `annotation`, by its appearance of `kind`, is not shown in the render `op` is of,
/// whatever that appearance draws: what keeps the annotation off it ([`kept_off`]), or the
/// layer that appearance is in under those states ([`hidden_by`]).
fn refusal(
    doc: &CosDocument,
    annotation: &Listed<'_>,
    kind: AppearanceKind,
    op: &Operation,
) -> Option<NotDrawn> {
    let hidden = || hidden_by(doc, annotation.dict, kind, op).map(|_| NotDrawn::OptionalContentOff);
    kept_off(doc, annotation, op).or_else(hidden)
}

/// Why `annotation` is not shown in the render `op` is of, whatever shows it: what keeps it
/// off every render of that usage ([`never_shown`]), or the layer its own `/OC` names under
/// those states.
fn kept_off(doc: &CosDocument, annotation: &Listed<'_>, op: &Operation) -> Option<NotDrawn> {
    // 8.11.3.3: "it shall be visible for screen or print only if the flags
    // have the appropriate settings and the group or membership dictionary
    // indicates it shall be visible".
    let hidden = || layer_hiding(doc, annotation.dict, op).map(|_| NotDrawn::OptionalContentOff);
    never_shown(doc, annotation, op.usage()).or_else(hidden)
}

/// Why `annotation` is shown in no render naming `usage`, whatever its layers: its flags
/// ([`flag_refusal`]), that it is a window, or that it is a reply.
fn never_shown(
    doc: &CosDocument,
    annotation: &Listed<'_>,
    usage: Option<Usage>,
) -> Option<NotDrawn> {
    if let Some(why) = flag_refusal(doc, annotation.dict, usage) {
        return Some(why);
    }
    // A pop-up is the window that opens when its parent is clicked, not
    // something drawn on the page.
    if subtype(doc, annotation.dict).is_some_and(|name| name.as_ref() == b"Popup") {
        return Some(NotDrawn::Popup);
    }
    annotation.is_reply(doc).then_some(NotDrawn::Reply)
}

/// Whether `link`, a link annotation, is one that whoever has the page before them under
/// `op`'s states can follow: a reader neither shows a hidden one nor lets it be clicked
/// (12.5.3).
pub(crate) fn is_live(doc: &CosDocument, link: &Dict, op: &Operation) -> bool {
    flag_refusal(doc, link, op.usage()).is_none() && layer_hiding(doc, link, op).is_none()
}

/// Where an annotation is on its page and what its flags say, or that it is nowhere: it
/// has no `/Rect` with an area.
fn place_of(doc: &CosDocument, annotation: &Dict) -> Result<(Rect, AnnotationFlags), NotDrawn> {
    let rect = Rect::read(doc, annotation, doc.intern(b"Rect"))
        .filter(|rect| !rect.is_empty())
        .ok_or(NotDrawn::NoRect)?;
    Ok((rect, flags_of(doc, annotation)))
}

/// Everything `draw_one` decided before drawing the annotation's appearance of `kind`,
/// with each reason it had for drawing nothing named: one decision for a direct render, a
/// display list's recording and `Page::render_annotation`. What `op`, the render's
/// operation, does not show ([`refusal`]) is refused before anything is decoded; the
/// appearance is decoded once `op`, and counted into its tally when the render
/// is counting. One that brings no `/Resources` names things in `scope`, the page's, as a
/// form the page draws does (7.8.3, 8.10.1).
pub(crate) fn prepare(
    doc: &Arc<CosDocument>,
    scope: Option<&Arc<Dict>>,
    annotation: &Listed<'_>,
    kind: AppearanceKind,
    op: &Operation,
) -> Result<Appearance, NotDrawn> {
    if let Some(why) = refusal(doc, annotation, kind, op) {
        return Err(why);
    }
    let annotation = annotation.dict;
    let (rect, flags) = place_of(doc, annotation)?;
    let form = appearance_stream(doc, annotation, kind).ok_or(NotDrawn::NoAppearance)?;
    let content = op
        .decoded(doc, form)
        .map_err(|_| NotDrawn::UnreadableAppearance)?;
    let object = doc.get(form).map_err(|_| NotDrawn::UnreadableAppearance)?;
    let form_dict = object.as_dict().ok_or(NotDrawn::UnreadableAppearance)?;

    let (bbox, matrix) = space_of(doc, form_dict);
    let transform = fit(bbox, matrix, rect).ok_or(NotDrawn::Degenerate)?;
    let bbox = bbox.filter(|bbox| !bbox.is_empty() && bbox.is_finite());

    let own = doc.resolve_key(form_dict, tinker_pdf_cos::Name::RESOURCES);
    let resources = own.as_dict().or(scope.map(Arc::as_ref));
    let resources = resources.cloned().unwrap_or_default();
    let group = GroupAttributes::of(doc, form_dict);
    let composited = composited(doc, annotation, form_dict, group.as_ref());

    Ok(Appearance {
        rect,
        content,
        bbox: bbox.map(|bbox| [bbox.x0, bbox.y0, bbox.x1, bbox.y1]),
        transform,
        resources,
        no_zoom: flags.no_zoom(),
        no_rotate: flags.no_rotate(),
        is_group: group.is_some() && composited.is_none(),
        composited,
        stream: (u64::from(form.num) << 16) | u64::from(form.gen),
    })
}

/// How the appearance `form` of `annotation` is painted where it is as one object: where
/// the annotation's `/BM` is a blend mode other than `Normal`, and where `group`, what the
/// form's `/Group` says, is an isolated or a knockout group.
fn composited(
    doc: &CosDocument,
    annotation: &Dict,
    form: &Dict,
    group: Option<&GroupAttributes>,
) -> Option<Composited> {
    let blend = blend_of(doc, annotation);
    let apart =
        blend != BlendMode::Normal || group.is_some_and(|group| group.isolated || group.knockout);
    apart.then(|| Composited {
        blend,
        form: form.clone(),
    })
}

/// The blend mode `annotation` is painted in, its `/BM`: `/Compatible`, a name that is
/// no mode's and a value that is no name are `Normal`, as none is.
pub(crate) fn blend_of(doc: &CosDocument, annotation: &Dict) -> BlendMode {
    let mode = doc.resolve_key(annotation, doc.intern(b"BM"));
    let name = mode.as_name().and_then(|name| doc.name_bytes(name));
    name.map_or(BlendMode::Normal, |name| BlendMode::from_name(&name))
}

/// `annotation`'s `/F`, every bit clear where it has none, as it is drawn by: a text
/// annotation, which is a sticky note, has `/NoZoom` and `/NoRotate` whatever it states
/// (12.5.6.4).
pub(crate) fn flags_of<R: Resolve + ?Sized>(doc: &R, annotation: &Dict) -> AnnotationFlags {
    let flags = doc.resolve_key(annotation, doc.intern(b"F")).as_int();
    let flags = AnnotationFlags::from_raw(flags.unwrap_or(0));
    let is_note = subtype(doc, annotation).is_some_and(|name| name.as_ref() == b"Text");
    match is_note {
        true => flags.with_no_zoom(true).with_no_rotate(true),
        false => flags,
    }
}

/// Where an annotation draws on its page, as [`draw`] would draw it, read
/// from its dictionary and its appearance's without decoding anything
/// (`docs/design/performance.md`, P-17).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Drawn {
    /// Nowhere: kept off the render's usage by its `/F` (12.5.3), a pop-up or a
    /// reply ([`never_shown`]), no `/Rect` with an area, no normal
    /// appearance, an appearance that is not a form, or one 12.5.5's fit
    /// cannot place — each a reason [`prepare`] gives for drawing nothing.
    Nothing,
    /// Inside its `/Rect`, in default user space: an appearance with a
    /// `/BBox` is fitted onto the rectangle, and the box clips what it draws
    /// (8.10.2), so nothing it paints lands outside.
    Within(Rect),
    /// Wherever its content draws: an appearance with no `/BBox` is drawn
    /// where its own `/Matrix` puts it, unclipped.
    Unbounded,
}

/// [`Drawn`] for `annotation` in a render of `options` and placed as
/// `placement` says: the decisions [`prepare`] takes, but for the decode,
/// which a bounded appearance does not need — one whose content does not
/// decode draws nothing, inside its rectangle as well — and for the `/OC` of
/// the annotation and that of its form, which are not read: under states that
/// hide the annotation, its rectangle is drawn again with nothing new in it,
/// which costs pixels and changes none.
/// The rectangle is `/Rect` where `/NoZoom` and `/NoRotate` move it
/// ([`Appearance::placed_rect`]).
pub(crate) fn drawn(
    doc: &CosDocument,
    annotation: &Listed<'_>,
    options: &RenderOptions,
    placement: Placement,
) -> Drawn {
    if never_shown(doc, annotation, options.usage).is_some() {
        return Drawn::Nothing;
    }
    let annotation = annotation.dict;
    let rect = Rect::read(doc, annotation, doc.intern(b"Rect"));
    let Some(rect) = rect.filter(|rect| !rect.is_empty()) else {
        return Drawn::Nothing;
    };
    let flags = flags_of(doc, annotation);
    let (x0, y0, x1, y1) = placement.placed(rect, flags.no_zoom(), flags.no_rotate());
    let within = Drawn::Within(Rect { x0, y0, x1, y1 });
    // The artwork of a 3D annotation is inside its rectangle, and may be there
    // whatever becomes of the appearance.
    let artwork = options.artwork != ArtworkRendering::Never && is_3d(doc, annotation);
    let otherwise = if artwork { within } else { Drawn::Nothing };

    let Some(form) = appearance_stream(doc, annotation, AppearanceKind::Normal) else {
        return otherwise;
    };
    let Ok(object) = doc.get(form) else {
        return otherwise;
    };
    let Some(form_dict) = object.as_dict() else {
        return otherwise;
    };
    let (bbox, matrix) = space_of(doc, form_dict);
    match bbox {
        None => Drawn::Unbounded,
        // `fit` places a box it can scale onto the rectangle, and then the box
        // is non-empty and finite, which is when `prepare` clips to it.
        Some(bbox) if fit(Some(bbox), matrix, rect).is_some() => within,
        Some(_) => otherwise,
    }
}

/// Draws a prepared appearance through `device`, placed where `placement`
/// puts it, its two scopes serving `op`, the render's operation: one decode
/// between them of each stream they read, counted into its tally when the
/// render is counting.
pub(crate) fn draw_prepared(
    doc: &Arc<CosDocument>,
    appearance: &Appearance,
    provider: Option<&Arc<Faces>>,
    device: &mut impl AppearanceDevice,
    op: &Operation,
    placement: Placement,
) {
    let resources =
        PageResources::from_dict_in(doc, appearance.resources.clone(), provider, op.clone());

    // 12.5.5: the appearance is a form XObject reached by reference, so there
    // is no name for the interpreter to announce and the caller announces it
    // instead. Both seams have to change: the device resolves images,
    // shadings and patterns, and an appearance that names one the page does
    // not define is the ordinary case, not the odd one.
    device.push_scope(Arc::new(PageResources::from_dict_in(
        doc,
        appearance.resources.clone(),
        provider,
        op.clone(),
    )));
    if appearance.is_group {
        device.appearance_group();
    }
    appearance.interpret(appearance.transform_at(placement), device, &resources, 0);
    device.pop_scope();
}

/// What [`draw_prepared`] draws, read by `device`, which resolves no image,
/// shading or pattern and so is handed no scope: the same content, clipped to
/// the same `/BBox`, through the same transform under `placement`, its names
/// resolved in the appearance's own resources and each sequence it opens in
/// the appearance stream (14.7.4.2). Returns the fonts those resources name and
/// could not resolve.
pub(crate) fn read_prepared(
    doc: &Arc<CosDocument>,
    appearance: &Appearance,
    provider: Option<&Arc<Faces>>,
    device: &mut impl Device,
    op: &Operation,
    placement: Placement,
) -> Vec<String> {
    let resources =
        PageResources::from_dict_in(doc, appearance.resources.clone(), provider, op.clone());
    let transform = appearance.transform_at(placement);
    appearance.interpret(transform, device, &resources, appearance.stream);
    resources.missing_fonts()
}

/// The stream of `/AP` that is the appearance of `kind`, following `/AS` when that has
/// states. The normal one is the default of the other two (Table 168): what an annotation
/// that has none of `kind` is shown by, and one that has none for the state it is in.
fn appearance_stream(doc: &CosDocument, annotation: &Dict, kind: AppearanceKind) -> Option<ObjRef> {
    let ap = doc.resolve_key(annotation, doc.intern(b"AP"));
    let ap = ap.as_dict()?;
    let stream = |kind: AppearanceKind| {
        let value = ap.get(doc.intern(kind.key()))?;
        stream_or_state(doc, annotation, value)
    };
    // One that refers to nothing is as one there is not (7.3.10).
    let is_there = |form: &ObjRef| {
        doc.get(*form)
            .is_ok_and(|object| object.as_stream().is_some())
    };
    match kind {
        AppearanceKind::Normal => stream(kind),
        _ => stream(kind)
            .filter(is_there)
            .or_else(|| stream(AppearanceKind::Normal)),
    }
}

/// The stream `value`, an entry of an appearance dictionary, is, or has for the state
/// `annotation` is in.
fn stream_or_state(doc: &CosDocument, annotation: &Dict, value: &Object) -> Option<ObjRef> {
    // Either the stream itself or a dictionary of states, which is how a
    // checkbox carries its on and off appearances.
    //
    // The two are told apart by *being a stream*, not by carrying a `/BBox`:
    // 8.10.2 makes the box required, but a file that omits it has the
    // appearance drawn unclipped, not taken for states it does not have.
    if let Some(form) = doc.stream_named(value) {
        return Some(form);
    }
    state_of(doc, annotation, doc.resolve(value).as_dict()?)
}

/// Picks the substate named by `/AS`, or the only one when there is no choice.
fn state_of(doc: &CosDocument, annotation: &Dict, states: &Dict) -> Option<ObjRef> {
    // One that refers to something else than a stream is an appearance that
    // cannot be read, where one that is not there is none.
    let form = |state: &Object| doc.stream_named(state).or(state.as_objref());
    if let Some(name) = doc.resolve_key(annotation, doc.intern(b"AS")).as_name() {
        // 12.5.5: an /AS naming a state that is not there means nothing is
        // drawn. Falling back to an arbitrary one would show a checkbox
        // ticked when the file says it is not.
        return states.get(name).and_then(form);
    }
    let mut found = states.entries().iter().filter_map(|(_, state)| form(state));
    let only = found.next()?;
    found.next().is_none().then_some(only)
}

/// The `/BBox` of the appearance `form`, where it has one, and its `/Matrix`: what a
/// flattening paints it by and a redaction measures it by too ([`form_space`]).
fn space_of(doc: &CosDocument, form: &Dict) -> (Option<Rect>, Matrix) {
    let (bbox, [a, b, c, d, e, f]) = form_space(doc, form);
    (bbox, Matrix { a, b, c, d, e, f })
}

/// 12.5.5's algorithm: transform the bounding box, fit the result to the
/// rectangle, and compose.
///
/// The form's own `/Matrix` is applied first, its four corners are mapped, and
/// the *axis-aligned box of the result* — not the transformed box, which may
/// be rotated — is what gets scaled onto `/Rect`.
fn fit(bbox: Option<Rect>, matrix: Matrix, rect: Rect) -> Option<Matrix> {
    if rect.is_empty() {
        return None;
    }
    // A form without a bounding box has nothing to fit, so it is drawn where
    // its own matrix puts it. Refusing would lose annotations that render
    // fine everywhere else.
    let Some(bbox) = bbox else {
        return Some(matrix);
    };
    if bbox.is_empty() {
        return None;
    }

    let corners = [
        matrix.apply(bbox.x0, bbox.y0),
        matrix.apply(bbox.x1, bbox.y0),
        matrix.apply(bbox.x1, bbox.y1),
        matrix.apply(bbox.x0, bbox.y1),
    ];
    if corners
        .iter()
        .any(|(x, y)| !x.is_finite() || !y.is_finite())
    {
        return None;
    }

    let (mut x0, mut y0) = corners[0];
    let (mut x1, mut y1) = corners[0];
    for (x, y) in corners {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }

    // A box with no extent in one direction cannot be scaled to fill one, and
    // dividing by it would put an infinity into the transform.
    let (dx, dy) = (x1 - x0, y1 - y0);
    if dx <= f64::EPSILON || dy <= f64::EPSILON {
        return None;
    }

    let sx = (rect.x1 - rect.x0) / dx;
    let sy = (rect.y1 - rect.y0) / dy;
    let a = Matrix {
        a: sx,
        b: 0.0,
        c: 0.0,
        d: sy,
        e: rect.x0 - x0 * sx,
        f: rect.y0 - y0 * sy,
    };

    Some(matrix.then(&a))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotations::AnnotationKind;

    /// 12.5.3 Table 167's flags, as `/F` bits.
    const INVISIBLE: i64 = 1;
    const HIDDEN: i64 = 1 << 1;
    const PRINT: i64 = 1 << 2;
    const NO_VIEW: i64 = 1 << 5;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    /// What `drawn` says for a usage, at the page's own size.
    fn drawn_for(doc: &CosDocument, dict: &Dict, usage: Option<Usage>) -> Drawn {
        let options = RenderOptions {
            usage,
            ..RenderOptions::default()
        };
        listed(dict, |listed| {
            drawn(doc, listed, &options, Placement::new(1.0, 0))
        })
    }

    /// `dict` as the one annotation of its page.
    fn listed<T>(dict: &Dict, read: impl FnOnce(&Listed<'_>) -> T) -> T {
        let entries = [Object::Dict(dict.clone())];
        read(&Listed {
            dict,
            place: 0,
            replies: &Replies::among(&entries),
        })
    }

    /// A reply is shown in no usage (Table 170), after what its flags say of it; a
    /// subordinate of a group and what answers nothing are shown as their flags say.
    #[test]
    fn a_reply_is_shown_in_no_usage() {
        let mut file = String::from("%PDF-1.7\n1 0 obj\n<< /Type /Catalog >>\nendobj\n");
        let answering = [
            ("/F 4", None),
            ("/F 4 /IRT 2 0 R", Some(NotDrawn::Reply)),
            ("/F 4 /IRT 2 0 R /RT /R", Some(NotDrawn::Reply)),
            ("/F 4 /IRT 2 0 R /RT /Group", None),
            ("/F 4 /IRT 9 0 R", None),
            ("/F 6 /IRT 2 0 R", Some(NotDrawn::Hidden)),
        ];
        for (num, (entries, _)) in (2..).zip(&answering) {
            file.push_str(&format!(
                "{num} 0 obj\n<< /Subtype /Square /Rect [0 0 9 9] {entries} >>\nendobj\n"
            ));
        }
        file.push_str("trailer\n<< /Root 1 0 R >>\n%%EOF\n");
        let doc = CosDocument::open(file.into_bytes()).expect("it opens");
        let entries = [2, 3, 4, 5, 6, 7].map(|num| Object::Ref(ObjRef { num, gen: 0 }));
        let replies = Replies::among(&entries);
        for (place, dict) in dictionaries(&doc, &entries) {
            let listed = Listed {
                dict: &dict,
                place,
                replies: &replies,
            };
            let (said, why) = &answering[place];
            for usage in [
                None,
                Some(Usage::View),
                Some(Usage::Print),
                Some(Usage::Export),
            ] {
                assert_eq!(never_shown(&doc, &listed, usage), *why, "{said}, {usage:?}");
            }
        }
    }

    /// **The flags, by usage** (12.5.3 as `docs/design/render-usage.md` reads
    /// it): every combination of the four flags that decide, on a known
    /// subtype, an unknown one and none, under no usage and each of the
    /// three — each refusal the reason it names, and `drawn` agreeing.
    #[test]
    fn the_flags_decide_by_usage() {
        let bytes = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
trailer\n<< /Root 1 0 R >>\n%%EOF\n";
        let doc = CosDocument::open(bytes.to_vec()).expect("it opens");
        let usages = [
            None,
            Some(Usage::View),
            Some(Usage::Print),
            Some(Usage::Export),
        ];
        for subtype in [Some(b"Square".as_slice()), Some(b"Gizmo"), None] {
            for flags in 0..16i64 {
                // Bits 1, 2, 3 and 6 from the four bits of `flags`.
                let f = ((flags & 1) * INVISIBLE)
                    | (((flags >> 1) & 1) * HIDDEN)
                    | (((flags >> 2) & 1) * PRINT)
                    | (((flags >> 3) & 1) * NO_VIEW);
                let mut dict = Dict::new();
                if let Some(name) = subtype {
                    dict.insert(doc.intern(b"Subtype"), Object::Name(doc.intern(name)));
                }
                dict.insert(doc.intern(b"F"), Object::Int(f));
                for usage in usages {
                    let unknown = subtype != Some(b"Square".as_slice());
                    let want = if f & HIDDEN != 0 {
                        Some(NotDrawn::Hidden)
                    } else if f & INVISIBLE != 0 && unknown {
                        Some(NotDrawn::Invisible)
                    } else if usage == Some(Usage::Print) {
                        (f & PRINT == 0).then_some(NotDrawn::NotPrinted)
                    } else {
                        (f & NO_VIEW != 0).then_some(NotDrawn::NoView)
                    };
                    let what = format!("{subtype:?}, /F {f}, {usage:?}");
                    assert_eq!(flag_refusal(&doc, &dict, usage), want, "{what}");
                    if want.is_some() {
                        assert_eq!(drawn_for(&doc, &dict, usage), Drawn::Nothing, "{what}");
                    }
                }
            }
        }
        // No `/F` is every flag clear: drawn on the screen, not printed.
        let mut plain = Dict::new();
        plain.insert(doc.intern(b"Subtype"), Object::Name(doc.intern(b"Square")));
        assert_eq!(flag_refusal(&doc, &plain, None), None);
        assert_eq!(
            flag_refusal(&doc, &plain, Some(Usage::Print)),
            Some(NotDrawn::NotPrinted)
        );
        // Every subtype ISO 32000 defines is known to the Invisible rule, and they are
        // those a listing tells apart.
        for known in [
            "Text",
            "Link",
            "FreeText",
            "Line",
            "Square",
            "Circle",
            "Polygon",
            "PolyLine",
            "Highlight",
            "Underline",
            "Squiggly",
            "StrikeOut",
            "Caret",
            "Stamp",
            "Ink",
            "Popup",
            "FileAttachment",
            "Sound",
            "Movie",
            "Screen",
            "Widget",
            "PrinterMark",
            "TrapNet",
            "Watermark",
            "3D",
            "Redact",
            "Projection",
            "RichMedia",
        ] {
            assert!(is_standard_annotation(known.as_bytes()), "{known}");
            let kind = AnnotationKind::from_name(known.as_bytes());
            assert!(!matches!(kind, AnnotationKind::Other(_)), "{known}");
        }
        for unknown in ["widget", "", "Gizmo", "3d"] {
            assert!(!is_standard_annotation(unknown.as_bytes()), "{unknown}");
            let kind = AnnotationKind::from_name(unknown.as_bytes());
            assert_eq!(kind, AnnotationKind::Other(unknown.into()));
        }
    }

    /// A document of `objects` whose groups are 10, `Notes`, and 12, which has no name,
    /// both off, and 11, `Shown`; 13 is a membership dictionary that shows.
    fn layered(objects: &str) -> CosDocument {
        let bytes = format!(
            "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [10 0 R 11 0 R 12 0 R] \
/D << /OFF [10 0 R 12 0 R] >> >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
10 0 obj\n<< /Type /OCG /Name (Notes) >>\nendobj\n\
11 0 obj\n<< /Type /OCG /Name (Shown) >>\nendobj\n\
12 0 obj\n<< /Type /OCG >>\nendobj\n\
13 0 obj\n<< /Type /OCMD /OCGs [10 0 R 11 0 R] /P /AnyOn >>\nendobj\n\
{objects}trailer\n<< /Root 1 0 R >>\n%%EOF\n"
        );
        CosDocument::open(bytes.into_bytes()).expect("it opens")
    }

    /// **An annotation's `/OC`** is read under the operation's states: a
    /// group off hides it and is named by its `/Name`, or by its reference
    /// where it has none; a group on, a membership dictionary that shows,
    /// something that is no group and a group the configuration never listed
    /// all show it; and an annotation with no `/OC` binds no states at all.
    #[test]
    fn an_annotation_s_optional_content_is_read_under_the_render_s_states() {
        let doc = layered("");
        let normal = AppearanceKind::Normal;
        let with_oc = |oc: Option<Object>| {
            let mut dict = Dict::new();
            if let Some(oc) = oc {
                dict.insert(doc.intern(b"OC"), oc);
            }
            dict
        };
        let reference = |num| Object::Ref(tinker_pdf_cos::ObjRef::new(num, 0));
        for (oc, want) in [
            (Some(reference(10)), Some("Notes".to_string())),
            (Some(reference(12)), Some("12 0 R".to_string())),
            (Some(reference(11)), None),
            (Some(reference(13)), None),
            (Some(reference(99)), None),
            (Some(Object::Int(4)), None),
            (None, None),
        ] {
            let (dict, op) = (with_oc(oc.clone()), Operation::none());
            assert_eq!(hidden_by(&doc, &dict, normal, &op), want, "{oc:?}");
        }
        crate::optional::binds::take();
        let _ = hidden_by(&doc, &with_oc(None), normal, &Operation::none());
        assert_eq!(crate::optional::binds::take(), 0, "no /OC, no states bound");
    }

    /// **The form that is an appearance may be in a layer too** (Table 95): that hides the
    /// annotation as the annotation's own `/OC` does, and is named so where the
    /// annotation's own does not hide it already. It is the form that is drawn that
    /// counts, for the state the annotation is in and of the kind that is asked for, and
    /// one with no `/OC` binds no states either.
    #[test]
    fn the_layer_an_appearance_is_in_is_read_with_its_annotation_s() {
        use AppearanceKind::{Down, Normal, Rollover};
        let form = |num: u32, oc: &str| {
            format!(
                "{num} 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 1 1] {oc} /Length 0 >>\n\
                 stream\n\nendstream\nendobj\n"
            )
        };
        // The forms: in `Notes`, in the group without a name, in `Shown`, in no layer, in
        // the membership dictionary that shows, and one whose `/OC` is no dictionary; and
        // what is no form.
        let mut objects: String = [
            (20, "/OC 10 0 R"),
            (21, "/OC 12 0 R"),
            (22, "/OC 11 0 R"),
            (23, ""),
            (24, "/OC 13 0 R"),
            (25, "/OC 4"),
        ]
        .map(|(num, oc)| form(num, oc))
        .concat();
        objects.push_str("26 0 obj\n<< /OC 10 0 R >>\nendobj\n");
        let states = "/AP << /N << /On 20 0 R /Off 23 0 R >> >>";
        let cases = [
            ("/AP << /N 20 0 R >>", Normal, Some("Notes")),
            ("/AP << /N 21 0 R >>", Normal, Some("12 0 R")),
            ("/AP << /N 22 0 R >>", Normal, None),
            ("/AP << /N 23 0 R >>", Normal, None),
            ("/AP << /N 24 0 R >>", Normal, None),
            ("/AP << /N 25 0 R >>", Normal, None),
            ("/AP << /N 26 0 R >>", Normal, None),
            ("/OC 11 0 R /AP << /N 20 0 R >>", Normal, Some("Notes")),
            ("/OC 10 0 R /AP << /N 22 0 R >>", Normal, Some("Notes")),
            ("/OC 12 0 R /AP << /N 20 0 R >>", Normal, Some("12 0 R")),
            (&format!("/AS /On {states}"), Normal, Some("Notes")),
            (&format!("/AS /Off {states}"), Normal, None),
            (states, Normal, None),
            ("/AP << /N 23 0 R /R 20 0 R >>", Normal, None),
            ("/AP << /N 23 0 R /R 20 0 R >>", Rollover, Some("Notes")),
            ("/AP << /N 23 0 R /R 20 0 R >>", Down, None),
            ("/AP << /N 20 0 R /R 23 0 R >>", Rollover, None),
            ("/AP << /N 20 0 R /R 23 0 R >>", Down, Some("Notes")),
        ];
        for (at, (entries, ..)) in cases.iter().enumerate() {
            objects.push_str(&format!("{} 0 obj\n<< {entries} >>\nendobj\n", 30 + at));
        }
        let doc = layered(&objects);
        for (at, (entries, kind, want)) in cases.into_iter().enumerate() {
            let annotation = doc.get(ObjRef::new(30 + at as u32, 0)).expect("it reads");
            let annotation = annotation.as_dict().expect("a dictionary");
            let named = hidden_by(&doc, annotation, kind, &Operation::none());
            assert_eq!(named.as_deref(), want, "{entries}, {kind:?}");
            let refused = listed(annotation, |annotation| {
                refusal(&doc, annotation, kind, &Operation::none())
            });
            let hidden = want.map(|_| NotDrawn::OptionalContentOff);
            assert_eq!(refused, hidden, "{entries}, {kind:?}");
        }
        crate::optional::binds::take();
        let plain = doc.get(ObjRef::new(33, 0)).expect("it reads");
        let plain = plain.as_dict().expect("a dictionary");
        let _ = hidden_by(&doc, plain, Normal, &Operation::none());
        assert_eq!(crate::optional::binds::take(), 0, "no /OC, no states bound");
    }

    /// **The placement keeps `/Rect`'s upper-left corner fixed** (12.5.3):
    /// `/NoZoom` scales about it by the magnification's reciprocal and
    /// `/NoRotate` turns about it counter-clockwise by the page's `/Rotate`,
    /// worked by hand; where the flags move nothing — no flag, magnification
    /// 1, an unturned page — nothing is placed; a magnification that is not a
    /// finite number above zero is read as 1, and a turn is a quarter turn.
    #[test]
    fn the_placement_keeps_the_upper_left_corner_fixed() {
        let r = rect(10.0, 20.0, 50.0, 40.0);
        for rotation in [0u16, 90, 180, 270] {
            // Powers of two, whose reciprocals are exact, so `P` is exactly
            // itself after the round trip through the matrix.
            for magnification in [0.5, 1.0, 2.0, 4.0] {
                let placement = Placement::new(magnification, rotation);
                for (zoom, turn) in [(true, false), (false, true), (true, true)] {
                    let moves = (zoom && magnification != 1.0) || (turn && rotation != 0);
                    let matrix = placement.matrix(r, zoom, turn);
                    assert_eq!(matrix.is_some(), moves, "{rotation}, {magnification}");
                    if let Some(matrix) = matrix {
                        assert_eq!(matrix.apply(10.0, 40.0), (10.0, 40.0), "P stays");
                    }
                }
                assert_eq!(placement.matrix(r, false, false), None, "no flag");
            }
        }
        // /NoZoom at 2: the far corner (50, 20) comes half the way to P.
        let zoom = Placement::new(2.0, 0)
            .matrix(r, true, false)
            .expect("it moves");
        assert_eq!(zoom.apply(50.0, 20.0), (30.0, 30.0));
        // /NoRotate on a page turned 90: (50, 40), 40 right of P, goes 40 up.
        let turn = Placement::new(1.0, 90)
            .matrix(r, false, true)
            .expect("it moves");
        assert_eq!(turn.apply(50.0, 40.0), (10.0, 80.0));
        assert_eq!(bounds_through(&turn, r), (10.0, 40.0, 30.0, 80.0));
        let half_turn = Placement::new(1.0, 180)
            .matrix(r, false, true)
            .expect("it moves");
        assert_eq!(half_turn.apply(50.0, 20.0), (-30.0, 60.0));
        // Both at once: turned and halved about P.
        let both = Placement::new(2.0, 270)
            .matrix(r, true, true)
            .expect("it moves");
        assert_eq!(both.apply(50.0, 40.0), (10.0, 20.0));
        for unreadable in [0.0, -2.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                Placement::new(unreadable, 0).matrix(r, true, false),
                None,
                "{unreadable} reads as 1"
            );
        }
        assert_eq!(Placement::new(1.0, 450), Placement::new(1.0, 90));
    }

    /// The ordinary case: a form whose box already matches its rectangle is
    /// drawn untouched. This is the shape the synthesizer writes, and it must
    /// not acquire a transform on the way through.
    #[test]
    fn a_matching_box_needs_no_transform() {
        let box_ = rect(10.0, 20.0, 110.0, 60.0);
        let fitted = fit(Some(box_), Matrix::IDENTITY, box_).expect("it fits");
        assert!((fitted.a - 1.0).abs() < 1e-9);
        assert!((fitted.d - 1.0).abs() < 1e-9);
        assert!(fitted.e.abs() < 1e-9 && fitted.f.abs() < 1e-9);
    }

    #[test]
    fn a_form_is_scaled_and_moved_onto_its_rectangle() {
        // A unit box drawn into a 100x40 rectangle at (10, 20).
        let fitted = fit(
            Some(rect(0.0, 0.0, 1.0, 1.0)),
            Matrix::IDENTITY,
            rect(10.0, 20.0, 110.0, 60.0),
        )
        .expect("it fits");

        assert_eq!(fitted.apply(0.0, 0.0), (10.0, 20.0));
        assert_eq!(fitted.apply(1.0, 1.0), (110.0, 60.0));
    }

    /// The transformed box is taken axis-aligned, so a rotated form still
    /// fills its rectangle rather than poking outside it.
    #[test]
    fn a_rotated_form_is_fitted_by_its_upright_bounds() {
        // A quarter turn: (x, y) becomes (-y, x).
        let quarter = Matrix {
            a: 0.0,
            b: 1.0,
            c: -1.0,
            d: 0.0,
            e: 0.0,
            f: 0.0,
        };
        let fitted = fit(
            Some(rect(0.0, 0.0, 2.0, 1.0)),
            quarter,
            rect(0.0, 0.0, 10.0, 10.0),
        )
        .expect("it fits");

        // Every corner of the original box lands inside the rectangle.
        for (x, y) in [(0.0, 0.0), (2.0, 0.0), (2.0, 1.0), (0.0, 1.0)] {
            let (px, py) = fitted.apply(x, y);
            assert!(
                (-1e-9..=10.0 + 1e-9).contains(&px) && (-1e-9..=10.0 + 1e-9).contains(&py),
                "({x}, {y}) mapped to ({px}, {py}), outside the rectangle"
            );
        }
    }

    #[test]
    fn a_degenerate_box_or_rectangle_draws_nothing() {
        assert!(fit(
            Some(rect(0.0, 0.0, 1.0, 1.0)),
            Matrix::IDENTITY,
            rect(5.0, 5.0, 5.0, 5.0)
        )
        .is_none());
        assert!(fit(
            Some(rect(5.0, 5.0, 5.0, 5.0)),
            Matrix::IDENTITY,
            rect(0.0, 0.0, 1.0, 1.0)
        )
        .is_none());
    }

    /// A matrix that collapses the box cannot be inverted into a fit, and
    /// must not produce a transform full of infinities.
    #[test]
    fn a_collapsing_matrix_draws_nothing() {
        let flat = Matrix {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 0.0,
            e: 0.0,
            f: 0.0,
        };
        assert!(fit(
            Some(rect(0.0, 0.0, 1.0, 1.0)),
            flat,
            rect(0.0, 0.0, 10.0, 10.0)
        )
        .is_none());
    }

    #[test]
    fn a_form_without_a_box_keeps_its_own_matrix() {
        let matrix = Matrix::translate(3.0, 4.0);
        let fitted = fit(None, matrix, rect(0.0, 0.0, 10.0, 10.0)).expect("it draws");
        assert_eq!(fitted.apply(0.0, 0.0), (3.0, 4.0));
    }

    /// **Where an annotation draws, read without drawing it** (`drawn`): its
    /// `/Rect` for an appearance with a `/BBox`, which clips it there; no
    /// bound for one without; and nothing for every reason `prepare` gives
    /// for drawing nothing — hidden, `NoView`, a pop-up, no rectangle, an
    /// empty one, no appearance, an `/AS` naming no state, and a box the fit
    /// cannot place.
    #[test]
    fn an_annotation_draws_within_its_rectangle_or_says_why_not() {
        use tinker_pdf_cos::{Name, ObjRef};

        let body = |num: u32, dict: &str| {
            format!("{num} 0 obj\n{dict}\nstream\n0 0 1 rg 0 0 10 10 re f\nendstream\nendobj\n")
        };
        // Each form draws `0 0 1 rg 0 0 10 10 re f`, twenty-three bytes.
        let bytes = format!(
            "%PDF-1.7\n\
             1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
             {}{}{}\
             trailer\n<< /Root 1 0 R >>\n%%EOF\n",
            body(
                5,
                "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Length 23 >>"
            ),
            body(6, "<< /Type /XObject /Subtype /Form /Length 23 >>"),
            body(
                7,
                "<< /Type /XObject /Subtype /Form /BBox [3 3 3 3] /Length 23 >>"
            ),
        );
        let doc = Arc::new(CosDocument::open(bytes.into_bytes()).expect("it opens"));
        let annotation = |form: Option<u32>, edit: &dyn Fn(&mut Dict)| {
            let mut dict = Dict::new();
            dict.insert(Name::SUBTYPE, Object::Name(doc.intern(b"Square")));
            dict.insert(
                doc.intern(b"Rect"),
                Object::Array(
                    [20.0, 30.0, 60.0, 50.0]
                        .into_iter()
                        .map(Object::Real)
                        .collect(),
                ),
            );
            if let Some(form) = form {
                let mut ap = Dict::new();
                ap.insert(Name::N, Object::Ref(ObjRef::new(form, 0)));
                dict.insert(doc.intern(b"AP"), Object::Dict(ap));
            }
            edit(&mut dict);
            dict
        };
        let within = Drawn::Within(rect(20.0, 30.0, 60.0, 50.0));
        assert_eq!(drawn_for(&doc, &annotation(Some(5), &|_| {}), None), within);
        assert_eq!(
            drawn_for(&doc, &annotation(Some(6), &|_| {}), None),
            Drawn::Unbounded,
            "no /BBox, so nothing clips it"
        );
        assert_eq!(
            drawn_for(&doc, &annotation(Some(7), &|_| {}), None),
            Drawn::Nothing,
            "a box with no area is never placed"
        );
        assert_eq!(
            drawn_for(&doc, &annotation(None, &|_| {}), None),
            Drawn::Nothing
        );
        for (what, flags) in [("hidden", HIDDEN), ("NoView", NO_VIEW)] {
            let hidden = annotation(Some(5), &|dict| {
                dict.insert(doc.intern(b"F"), Object::Int(flags | 4));
            });
            assert_eq!(drawn_for(&doc, &hidden, None), Drawn::Nothing, "{what}");
        }
        // In print, NoView with Print set draws; Print clear does not.
        let printed = annotation(Some(5), &|dict| {
            dict.insert(doc.intern(b"F"), Object::Int(NO_VIEW | PRINT));
        });
        assert_eq!(drawn_for(&doc, &printed, Some(Usage::Print)), within);
        assert_eq!(
            drawn_for(&doc, &annotation(Some(5), &|_| {}), Some(Usage::Print)),
            Drawn::Nothing,
            "no Print flag"
        );
        let popup = annotation(Some(5), &|dict| {
            dict.insert(Name::SUBTYPE, Object::Name(doc.intern(b"Popup")));
        });
        assert_eq!(drawn_for(&doc, &popup, None), Drawn::Nothing, "a pop-up");
        let flat = annotation(Some(5), &|dict| {
            dict.insert(doc.intern(b"Rect"), Object::Array(vec![Object::Int(5); 4]));
        });
        assert_eq!(
            drawn_for(&doc, &flat, None),
            Drawn::Nothing,
            "a rectangle of no area"
        );
        let unplaced = annotation(Some(5), &|dict| {
            dict.insert(doc.intern(b"Rect"), Object::Null);
        });
        assert_eq!(
            drawn_for(&doc, &unplaced, None),
            Drawn::Nothing,
            "no rectangle"
        );
        let stateless = annotation(None, &|dict| {
            let mut states = Dict::new();
            states.insert(doc.intern(b"On"), Object::Ref(ObjRef::new(5, 0)));
            let mut ap = Dict::new();
            ap.insert(Name::N, Object::Dict(states));
            dict.insert(doc.intern(b"AP"), Object::Dict(ap));
            dict.insert(doc.intern(b"AS"), Object::Name(doc.intern(b"Off")));
        });
        assert_eq!(
            drawn_for(&doc, &stateless, None),
            Drawn::Nothing,
            "/AS names no state"
        );

        // The rectangle is the one `prepare` fits the appearance onto, and
        // each annotation drawn nowhere is one `prepare` declines.
        let normal = AppearanceKind::Normal;
        let annotated = annotation(Some(5), &|_| {});
        let prepared = |annotation: &Dict| {
            listed(annotation, |annotation| {
                prepare(&doc, None, annotation, normal, &Operation::none())
            })
        };
        let bounded = prepared(&annotated).expect("a bounded appearance is prepared");
        let placed = bounded.placed_rect(Placement::new(1.0, 0));
        assert_eq!(placed, (20.0, 30.0, 60.0, 50.0));
        for nowhere in [
            annotation(Some(7), &|_| {}),
            annotation(None, &|_| {}),
            popup,
            flat,
            unplaced,
            stateless,
        ] {
            assert!(prepared(&nowhere).is_err());
        }
    }

    /// **Which form is drawn** (12.5.5, Table 168), normally, under the pointer and held
    /// down: a dictionary of states has it for the one `/AS` names, and what there is no
    /// rollover or down one of is drawn as it is normally.
    #[test]
    fn a_rollover_or_down_appearance_there_is_none_of_is_the_normal_one() {
        let forms = (5..=7).map(|num| {
            format!(
                "{num} 0 obj\n<< /Subtype /Form /BBox [0 0 9 9] /Length 1 >>\nstream\nn\n\
                 endstream\nendobj\n"
            )
        });
        for (appearances, [normal, rollover, down]) in [
            ("/AP << /N 5 0 R >>", [5, 5, 5]),
            ("/AP << /N 5 0 R /R 6 0 R /D 7 0 R >>", [5, 6, 7]),
            ("/AP << /N 5 0 R /R null /D 99 0 R >>", [5, 5, 5]),
            ("/AP << /R 6 0 R /D 1 0 R >>", [0, 6, 0]),
            (
                "/AS /On /AP << /N << /On 5 0 R /Off 6 0 R >> /D << /On 7 0 R >> >>",
                [5, 5, 7],
            ),
            (
                "/AS /Off /AP << /N << /On 5 0 R /Off 6 0 R >> /D << /On 7 0 R >> >>",
                [6, 6, 6],
            ),
            (
                "/AS /On /AP << /N << /On 5 0 R >> /R << /On 99 0 R >> /D 7 0 R >>",
                [5, 5, 7],
            ),
            (
                "/AS /Off /AP << /N << /On 5 0 R >> /D << /Off 7 0 R >> >>",
                [0, 0, 7],
            ),
            // The only one there is, and one of two that nothing chooses.
            (
                "/AP << /N << /On 5 0 R >> /R << /On 6 0 R /Off 7 0 R >> >>",
                [5, 5, 5],
            ),
        ] {
            let bytes = format!(
                "%PDF-1.7\n\
                 1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
                 2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
                 3 0 obj\n<< /Subtype /Widget /Rect [0 0 9 9] {appearances} >>\nendobj\n\
                 {}trailer\n<< /Root 1 0 R >>\n%%EOF\n",
                forms.clone().collect::<String>()
            );
            let doc = CosDocument::open(bytes.into_bytes()).expect("it opens");
            let annotation = doc.get(ObjRef::new(3, 0)).expect("the annotation");
            let annotation = annotation.as_dict().expect("a dictionary");
            for (kind, want) in [
                (AppearanceKind::Normal, normal),
                (AppearanceKind::Rollover, rollover),
                (AppearanceKind::Down, down),
            ] {
                let form = appearance_stream(&doc, annotation, kind).map_or(0, |form| form.num);
                assert_eq!(form, want, "{appearances}: {kind:?}");
            }
        }
    }

    /// The whole chain in one test: an annotation added through the editor
    /// gets a synthesized appearance, the appearance survives being written
    /// and reopened, and the renderer puts ink on the page where the
    /// annotation is and nowhere else.
    ///
    /// Each half of this passed on its own while the pair was broken, which is
    /// why it is tested end to end rather than by its parts.
    #[test]
    fn an_annotation_added_by_the_editor_renders() {
        use tinker_pdf_cos::{annot, DocumentBuilder, DocumentEditor, WriteMode, WriteOptions};

        let mut builder = DocumentBuilder::new();
        builder.add_page(100.0, 100.0, |_| {});
        let blank = Arc::new(
            CosDocument::open({
                let bytes = builder.finish();
                crate::subset::tests_support::written_support::authored(
                    "an annotation added by the editor renders",
                    &bytes,
                );
                bytes
            })
            .expect("the blank document opens"),
        );

        let mut editor = DocumentEditor::new(Arc::clone(&blank));
        editor
            .add_annotation(
                0,
                annot::square(
                    &blank,
                    rect(20.0, 20.0, 80.0, 80.0),
                    annot::Color {
                        r: 1.0,
                        g: 0.0,
                        b: 0.0,
                    },
                    4.0,
                ),
            )
            .expect("the annotation is added");

        let bytes = editor.save(&WriteOptions {
            mode: WriteMode::Rewrite,
            ..WriteOptions::default()
        });
        crate::subset::tests_support::written_support::rewritten(
            "an annotation added by the editor renders",
            editor.document().bytes(),
            &bytes,
        );
        let doc = crate::Document::open(bytes).expect("it reopens");
        let page = doc.page(0).expect("the page is there");

        let with = page.render(&crate::RenderOptions::default());
        let without = page.render(&crate::RenderOptions {
            annotations: false,
            ..crate::RenderOptions::default()
        });

        // Anything that is not the white background is the annotation: the
        // page itself is empty.
        let ink = |bitmap: &crate::Bitmap| -> usize {
            bitmap
                .data
                .chunks_exact(3)
                .filter(|p| p[0] < 250 || p[1] < 250 || p[2] < 250)
                .count()
        };

        assert_eq!(ink(&without), 0, "the page on its own is blank");
        assert!(
            ink(&with) > 0,
            "the annotation draws something once it is turned on"
        );

        // And it lands inside its rectangle. The page is 100 units tall and
        // rendered at one pixel per unit, so y flips: the annotation occupies
        // rows and columns 20 to 80.
        let stride = with.stride;
        for y in 0..with.height as usize {
            for x in 0..with.width as usize {
                let at = y * stride + x * 3;
                let Some(pixel) = with.data.get(at..at + 3) else {
                    continue;
                };
                if pixel[0] < 250 || pixel[1] < 250 || pixel[2] < 250 {
                    assert!(
                        (18..=82).contains(&x) && (18..=82).contains(&y),
                        "ink at ({x}, {y}) is outside the annotation's rectangle"
                    );
                }
            }
        }
    }

    /// A hidden annotation is one the file asks not to be shown.
    #[test]
    fn a_hidden_annotation_draws_nothing() {
        use tinker_pdf_cos::{
            annot, DocumentBuilder, DocumentEditor, Object as CosObject, WriteMode, WriteOptions,
        };

        let mut builder = DocumentBuilder::new();
        builder.add_page(100.0, 100.0, |_| {});
        let blank = Arc::new(
            CosDocument::open({
                let bytes = builder.finish();
                crate::subset::tests_support::written_support::authored(
                    "a hidden annotation draws nothing",
                    &bytes,
                );
                bytes
            })
            .expect("the document opens"),
        );

        let mut square = annot::square(
            &blank,
            rect(20.0, 20.0, 80.0, 80.0),
            annot::Color {
                r: 1.0,
                g: 0.0,
                b: 0.0,
            },
            4.0,
        );
        // /F bit 2 is Hidden, and it is set alongside the print flag the
        // builder already wrote.
        square.insert(blank.intern(b"F"), CosObject::Int(2 | 4));

        let mut editor = DocumentEditor::new(Arc::clone(&blank));
        editor.add_annotation(0, square).expect("it is added");
        let bytes = editor.save(&WriteOptions {
            mode: WriteMode::Rewrite,
            ..WriteOptions::default()
        });
        crate::subset::tests_support::written_support::rewritten(
            "a hidden annotation draws nothing",
            editor.document().bytes(),
            &bytes,
        );

        let doc = crate::Document::open(bytes).expect("it reopens");
        let bitmap = doc
            .page(0)
            .expect("the page")
            .render(&crate::RenderOptions::default());
        let ink = bitmap
            .data
            .chunks_exact(3)
            .filter(|p| p[0] < 250 || p[1] < 250 || p[2] < 250)
            .count();
        assert_eq!(ink, 0, "a hidden annotation stays hidden");
    }
}
