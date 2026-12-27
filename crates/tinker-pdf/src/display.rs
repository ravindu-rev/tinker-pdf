//! A retained page: [`Page::display_list`] interprets a page once, and
//! [`DisplayList::render`] draws it at any scale without interpreting it
//! again.
//!
//! # What is kept, and why that is enough
//!
//! The calls the interpreter made — every fill, stroke, clip, glyph, image,
//! shading, `q`, `Q`, form, group, soft mask and marked-content scope, each
//! with the graphics state it saw — recorded by `tinker-pdf-content`'s
//! recording device, in the space the interpreter runs in. The renderer holds
//! the transform to pixels, not the events, which is what makes one recording
//! drawable at any scale: nothing in it is a pixel.
//!
//! And the page's **resources**, kept alive beside it. A replay draws through
//! the same `Renderer` a direct render does, and that renderer resolves
//! glyph outlines, images, shadings, patterns and form scopes by name as it
//! meets them; the resource object it asks is the display list's own, so
//! what it decodes once — an image, an outline, a nested scope — is decoded
//! once for every render the list is asked for.
//!
//! # Why a replay is the direct render, byte for byte
//!
//! Three of the calls are questions the interpreter acts on (`begin_form`,
//! `begin_group`, `begin_soft_mask`), so a recording is only the renderer's
//! picture if it was made with the renderer's answers. It is:
//! `tinker_pdf_render::DisplayRecorder` asks the renderer's own `Admission`,
//! and the renderer's answers depend on nothing but the content stream — no
//! pixel, no scale and no rectangle — since ruling 5's September 2026 change.
//! Everything else is the same code: a replay goes through
//! [`Page::render_layer_with`], which is [`Page::render`]'s pipeline with the
//! interpretation swapped for [`tinker_pdf_content::replay`].
//! `determinism.rs`'s `a_display_list_replays_every_fingerprinted_page_byte_for_byte`
//! holds it over every fingerprinted page at the fingerprints' scale and three
//! others.
//!
//! Annotations are recorded too, each with the resource scope its appearance
//! resolves in, and replayed only when [`RenderOptions::annotations`] asks —
//! after the content, as `Page::render` draws them. What is recorded is what
//! the list's usage draws (12.5.3, `annots::prepare`): an annotation its flags
//! or its `/OC` keep off that usage is not, but for the two calls that report
//! the layer an `/OC` hid it by, which every replay reports again. An
//! annotation `/NoZoom` or `/NoRotate` places is kept prepared beside its calls,
//! and interpreted at each replay whose magnification or whose page's `/Rotate`
//! moves it, where that puts it, as a direct render interprets it. The artwork of a
//! 3D annotation is kept beside the calls of its normal appearance and made ready
//! for the pixels of the render that draws it (`three_d::on_page`), and a page
//! drawing one is drawn whole rather than in bands. The content's calls
//! and each annotation's, beside whether it is a widget, are kept apart, so a
//! replay draws only the parts its render asks for (`RenderOptions::content`,
//! `widgets`, `other_annotations`, `artwork`); the one state a part hands on to
//! the next is the group budget, and a render leaving out a part recorded before
//! one it draws on a page whose recording spent it draws the direct way.
//!
//! # A list draws its own usage
//!
//! The visibility the interpreter decided for each optional-content scope is
//! in the recorded calls, and it is the visibility of the usage the list was
//! recorded for (`docs/design/render-usage.md`): no usage for
//! [`Page::display_list`], the one it names for [`Page::display_list_for`].
//! A render naming the list's usage replays it; one naming another draws the
//! direct way, through [`Page::render`], so its pixels are the direct
//! render's whatever the list holds. Within the usage, the states are also
//! the layer options' and, where a `/Zoom` entry reads it, the
//! magnification's (`docs/design/optional-content-config.md`): a render
//! naming other layer options, or another magnification where the list's
//! states read one, binds its own states once and replays the list only
//! where they are the list's.
//!
//! # Why a replay's warnings are its own
//!
//! The resources a list keeps are also where a render's tolerances are
//! written down — a font no glyph resolved in, an image decoded with damage,
//! what a pattern cell met. A direct render builds its resources fresh, so its
//! warnings are what *it* met. Each replay is given resources of its own over
//! the list's caches (`PageResources::for_one_render`): a cached image or
//! outline brings back what its first decode reported, so a replay that meets
//! it says so as its own decode would, and a replay that does not meet it — a
//! region that misses a patterned fill, a render cancelled before anything was
//! drawn — says nothing about it. The interpretation itself ran once, when the
//! list was recorded, so what *it* could not resolve (a font name the resource
//! dictionary does not define), and the colour spaces it read with a repair, are
//! kept beside the events and reported by every replay that runs to the end. A cancelled replay reports none of it: a
//! cancelled direct render reports what its interpreter reached before it
//! stopped, which depends on when it stopped, so the replay's answer is the
//! one a render cancelled before the first such font would give — less, and
//! never more.
//!
//! # A page in bands
//!
//! With threads asked for, [`DisplayList::render`] draws the page in
//! horizontal bands, each a region of the page in its one frame (ruling 5) on
//! a thread of the engine's pool, into one bitmap
//! (`docs/design/parallelism.md`, "Bands of one page"). The cuts keep each
//! run of image draws — the one decision ruling 5 leaves to a canvas — inside
//! one band ([`DisplayList::image_runs`], [`cuts`]), and the bands' warnings,
//! each stamped with the ordinal of the call it was met at, merge into the
//! page's list ([`merged`]).
//!
//! # A page too large to retain
//!
//! A recording holds every call with its own state and path, so what it costs
//! is the interpreter's work, and work multiplies through forms: ten forms
//! each invoking the next four times are a million calls from two kilobytes.
//! So the recording has a budget, `tinker_pdf_render::MAX_DISPLAY_LIST_BYTES`
//! (64 MiB), and a page that passes it is **not retained**: the list keeps no
//! calls ([`DisplayList::is_retained`] says so), and every render interprets
//! the page again exactly as [`Page::render`] does — the same bitmap and the
//! same warnings, at a direct render's cost and in a direct render's memory.
//! [`DisplayList::to_svg`] interprets it into the SVG writer the same way. A
//! list that cannot be cheaper than the page is the page; it is never a
//! partial picture.

use std::sync::Arc;

use std::sync::{Mutex, OnceLock, PoisonError};

pub(crate) mod banded;

use tinker_pdf_content::{
    interpret, replay, Device, Event, Glyph, GraphicsState, Group, ImageRef, MarkedProps,
    MaskGroup, Matrix, PathSegment,
};
use tinker_pdf_cos::{pages as cos_pages, ReadSince};
use tinker_pdf_pool::{on_worker, Executor, MAX_THREADS};
use tinker_pdf_raster::image::{image_bounds_in, Transform};
use tinker_pdf_render::{DisplayRecorder, PixelFrame, Renderer};

use crate::annots::{self, AppearanceDevice, Kinds, Placement, Recorded};
use crate::cache::may_keep;
use crate::optional::OptionalContent;
use crate::resources::PageResources;
use crate::stats::Counter;
use crate::three_d::on_page::{Scenes, Sitting};
use crate::vector::{VectorDevice, VectorOptions, VectorPage};
use crate::{
    handed_back, Bitmap, LayerOptions, Met, Page, Parallelism, PixelRegion, RenderOptions,
    RenderWarning, SoftProof, Usage, View,
};

/// A page interpreted once, to be drawn as often and at as many scales as a
/// caller likes. See [`Page::display_list`].
///
/// Holds the page (which shares the document), the calls its content made,
/// its annotations' appearances, and the resources a replay resolves names
/// in — so it is as large as the page's drawing, not as large as a bitmap of
/// it, and it does not borrow the [`crate::Document`].
///
/// A page that is drawn anew at each turn of a wheel, and interpreted once for all of them:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::{DisplayList, RenderOptions};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0.2 0.3 0.6 rg 20 20 60 60 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let list: DisplayList = page.display_list();
/// for dpi in [72.0, 96.0, 144.0] {
///     let options = RenderOptions::at_dpi(dpi);
///     assert_eq!(list.render(&options).data, page.render(&options).data);
/// }
/// assert!(list.is_retained() && !list.is_empty());
/// assert_eq!((list.page_index(), list.len()), (0, 1), "it fills one path");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct DisplayList {
    page: Page,
    resources: PageResources,
    /// The content's calls, shared with every progressive render of the list.
    content: Arc<[Event]>,
    /// The annotations' appearances, shared as the content's calls are.
    annotations: Arc<[Recorded]>,
    /// Font names the recording's interpretation could not resolve — what a
    /// direct render's interpreter reports, met once rather than per render.
    interpreted_missing: Vec<String>,
    /// Colour spaces the recording's interpretation read with a repair — a
    /// `cs` resolves its space while the content is interpreted, which a
    /// replay does not do again.
    interpreted_repairs: Vec<(String, String)>,
    /// Whether the calls are kept: false when recording them passed
    /// `MAX_DISPLAY_LIST_BYTES`.
    retained: bool,
    /// What has been read of the document since the recording began. The calls
    /// and what is kept of the resources they draw with serve only while all of
    /// it was here ([`may_keep`]).
    read: Option<ReadSince>,
    /// The usage the list was recorded for, whose optional-content states
    /// the recorded calls carry; a render naming another draws the direct
    /// way.
    usage: Option<Usage>,
    /// Whether the recording spent its group budget (`Admission`): the one
    /// state the content's calls hand on to the annotations recorded after
    /// them, and each annotation's to the next, so a render that leaves out
    /// a part recorded before a part it draws draws the direct way.
    budget_spent: bool,
    /// The layer options the list was recorded under: the configuration
    /// whose states the recorded calls carry.
    layers: LayerOptions,
    /// Those states, bound by the recording: a render of another
    /// configuration whose states are these replays the list, and any other
    /// draws the direct way (`docs/design/optional-content-config.md`).
    states: Arc<OnceLock<OptionalContent>>,
    /// The magnification those states were bound at: 1 for the recordings a
    /// caller asks for, the render's own for the one [`Page::render`] draws
    /// in bands and the one [`Page::analysis`] reads. A render at another
    /// magnification is held to the states where they read a `/Zoom` entry.
    magnification: f64,
    /// Whether the recorded states carry what each colour paints by colorant
    /// (`GraphicsState::fill_colorants`), which a render simulating overprint
    /// draws by ([`RenderOptions::simulate_overprint`]): so for the recording
    /// [`Page::render`] draws such a render in bands from, and for
    /// [`DisplayList::inked`]'s; not for the recordings a caller asks for,
    /// which pay nothing for a switch they may never set.
    colorants: bool,
    /// The page recorded again with its colours' colorants, for a render of
    /// this list simulating overprint where the list carries none: made the
    /// first time one asks, and kept for the next.
    inked: OnceLock<Box<DisplayList>>,
    /// The soft proof the recorded calls' colours were resolved through
    /// ([`RenderOptions::proof`]): what a colour is on its device, which
    /// only a render through the same proof replays. `None` for every list a
    /// caller asks for.
    proof: Option<SoftProof>,
    /// The page recorded through the soft proof — or through none — of the
    /// last render of this list that asked for another than the list's: made
    /// when one asks, and kept until a render asks for yet another.
    proofed: Mutex<Option<Arc<DisplayList>>>,
}

impl Page {
    /// Interprets the page once and keeps what it drew.
    ///
    /// The returned [`DisplayList`] renders with [`DisplayList::render`] to
    /// the same bitmap [`Page::render`] returns for the same options — the
    /// same pixels, the same size and the same warnings — at any scale,
    /// without tokenizing the content stream again. Worth it for a caller that
    /// draws one page more than once: a viewer zooming, a tiler asking for
    /// many regions, a thumbnail and a full view of the same page.
    ///
    /// The warnings are each render's own, not the list's history: see the
    /// module documentation, which also says the one place a cancelled
    /// replay's can be fewer than a cancelled direct render's.
    ///
    /// Annotations are recorded whatever a later render asks, and drawn only
    /// by a render that asks for them.
    ///
    /// A page whose recording would hold more than
    /// `tinker_pdf_render::MAX_DISPLAY_LIST_BYTES` is not retained: the list
    /// keeps nothing and every render of it is a direct one, which is the
    /// same bitmap ([`DisplayList::is_retained`]).
    ///
    /// The list is recorded for no usage: it replays a render naming none
    /// ([`RenderOptions::usage`]), and draws one naming a usage the direct
    /// way. [`Page::display_list_for`] records for a usage.
    ///
    /// A page drawn at two sizes, and interpreted once:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let list = page.display_list();
    /// let small = list.render(&RenderOptions::at_dpi(36.0));
    /// let large = list.render(&RenderOptions::at_dpi(144.0));
    /// assert_eq!((small.width, large.width), (100, 400));
    /// assert_eq!(large.data, page.render(&RenderOptions::at_dpi(144.0)).data);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn display_list(&self) -> DisplayList {
        self.display_list_for(None)
    }

    /// [`Page::display_list`], recorded for `usage`: the calls carry the
    /// optional-content states that usage gives (ISO 32000-2 8.11.4.4), so
    /// the list replays a render naming `usage` and draws one naming any
    /// other the direct way. [`Page::to_svg`]'s states are no usage's, so a
    /// list recorded for one writes SVG by interpreting the page again.
    #[must_use]
    pub fn display_list_for(&self, usage: Option<Usage>) -> DisplayList {
        self.display_list_with(usage, &LayerOptions::default())
    }

    /// [`Page::display_list_for`], recorded under the layer options `layers`
    /// names (8.11.4.3, `docs/design/optional-content-config.md`): the calls
    /// carry the states its configuration and its overrides give for
    /// `usage`, so a viewer that keeps one set of layers keeps replaying. A render naming `usage` replays the
    /// list where the states its own layer options give are the list's —
    /// those options themselves, or another configuration that comes to the
    /// same states — and draws the direct way otherwise; [`Page::to_svg`]
    /// draws `/D`'s, so a list recorded under another writes SVG by
    /// interpreting the page again.
    ///
    /// A viewer that keeps the layers as its reader has set them, and a print that has them all:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::{LayerOptions, Usage};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # let notes = builder.add_layer("Notes", true).ok_or("no layers")?;
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.optional(notes, |page| page.raw(b"20 20 60 60 re f"));
    /// # });
    /// # let document = Document::open(builder.finish())?;
    /// # let page = document.page(0).ok_or("no page")?;
    /// let notes = document.layers()[0].reference;
    /// let layers = LayerOptions { overrides: vec![(notes, false)], ..LayerOptions::default() };
    /// let shown = page.display_list_with(Some(Usage::View), &layers);
    /// assert_eq!((shown.usage(), shown.layers()), (Some(Usage::View), &layers));
    ///
    /// let printed = page.display_list_for(Some(Usage::Print));
    /// assert_eq!(printed.usage(), Some(Usage::Print));
    /// assert_eq!(printed.layers(), page.display_list().layers(), "as the document has them");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn display_list_with(&self, usage: Option<Usage>, layers: &LayerOptions) -> DisplayList {
        self.display_list_at(usage, layers, 1.0, false, None)
    }

    /// [`Page::display_list_with`], its states bound at `magnification`, which
    /// a `/Zoom` auto-state reads (8.11.4.4): the recording a render at that
    /// magnification draws in bands, and the one its analysis reads. With
    /// `colorants`, each recorded state carries what its colours paint by
    /// colorant, as a render simulating overprint draws by; with `proof`,
    /// each colour is the proof device's, as a render through it draws them.
    pub(crate) fn display_list_at(
        &self,
        usage: Option<Usage>,
        layers: &LayerOptions,
        magnification: f64,
        colorants: bool,
        proof: Option<&SoftProof>,
    ) -> DisplayList {
        self.display_list_in(usage, layers, magnification, colorants, proof, false)
    }

    /// [`Page::display_list_at`], recorded under the no-cache hint where
    /// `uncached` is true (`crate::RenderOptions::no_cache`): what a render
    /// carrying the hint draws in bands from, its recording reading and
    /// filling none of the caches the hint covers.
    pub(crate) fn display_list_in(
        &self,
        usage: Option<Usage>,
        layers: &LayerOptions,
        magnification: f64,
        colorants: bool,
        proof: Option<&SoftProof>,
        uncached: bool,
    ) -> DisplayList {
        let read = self.read_from_now();
        let content = cos_pages::content_bytes(&self.doc, &self.inner);
        // The recording is an operation of its own, binding the usage's
        // states and keeping what it computes in the document's cache where
        // the document has one — a form's drawing among it; the resources it
        // reads through are kept past it, and serve none afterwards.
        let resources = PageResources::new_in(
            &self.doc,
            &self.inner,
            self.fonts.as_ref(),
            self.operation(None, usage, layers, magnification)
                .proofing(proof)
                .uncached(uncached),
        );
        let mut recorder = DisplayRecorder::new()
            .within(crate::limits::of(&self.doc).drawing.max_display_list_bytes)
            .recording_colorants(colorants);
        interpret(&content, Matrix::IDENTITY, &mut recorder, &resources);
        // Nothing has been drawn through these resources yet, so everything
        // they list is the interpretation's.
        let interpreted_missing = resources.missing_fonts();
        let interpreted_repairs = resources.repaired_spaces();
        let content = recorder.take();
        let annotations = if recorder.overflowed() {
            Vec::new()
        } else {
            annots::record(
                &self.doc,
                &self.inner,
                self.fonts.as_ref(),
                &mut recorder,
                resources.operation(),
            )
        };
        let budget_spent = recorder.admission().budget_spent();
        // The states the calls were recorded under, bound now where nothing
        // asked, so a render of another configuration can be held to them.
        let states = resources.operation().states(&self.doc);
        let resources = resources.kept();
        if recorder.overflowed() {
            // Everything recorded is dropped here, the content's calls too:
            // a list that kept part of a page would replay part of a page.
            return DisplayList {
                page: self.clone(),
                resources,
                content: Arc::from(Vec::new()),
                annotations: Arc::from(Vec::new()),
                interpreted_missing: Vec::new(),
                interpreted_repairs: Vec::new(),
                retained: false,
                read,
                usage,
                budget_spent,
                layers: layers.clone(),
                states,
                magnification: crate::optional::magnification(magnification),
                colorants,
                inked: OnceLock::new(),
                proof: proof.cloned(),
                proofed: Mutex::new(None),
            };
        }
        DisplayList {
            page: self.clone(),
            resources,
            content: Arc::from(content),
            annotations: Arc::from(annotations),
            interpreted_missing,
            interpreted_repairs,
            retained: true,
            read,
            usage,
            budget_spent,
            layers: layers.clone(),
            states,
            magnification: crate::optional::magnification(magnification),
            colorants,
            inked: OnceLock::new(),
            proof: proof.cloned(),
            proofed: Mutex::new(None),
        }
    }
}

impl Page {
    /// The page's drawing as a command stream (`docs/design/command-stream.md`):
    /// its display list's ([`DisplayList::command_stream`]), for no usage.
    ///
    /// A page drawn by a program that has no document, from what one that has it sent:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
    /// use tinker_pdf::CommandStream;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"0.2 0.3 0.6 rg 20 20 60 60 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let sent: Vec<u8> = page.command_stream();
    ///
    /// let received = CommandStream::parse(&sent)?;
    /// let options = RenderOptions::at_dpi(144.0);
    /// assert_eq!(received.render(&options).data, page.render(&options).data);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn command_stream(&self) -> Vec<u8> {
        self.display_list().command_stream()
    }

    /// The page's fills, strokes and clips as data
    /// (`docs/design/vector-data.md`): its display list's
    /// ([`DisplayList::vector_data`]), recorded for no usage.
    ///
    /// How many lines there are on a plan, and how long they are together:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::{ItemKind, PathSegment, VectorOptions};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 m 80 20 l S 20 40 m 60 40 l S"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let mut lengths = Vec::new();
    /// for item in page.vector_data(&VectorOptions::default()).items {
    ///     if item.kind != ItemKind::Stroke {
    ///         continue;
    ///     }
    ///     if let [PathSegment::MoveTo { x, y }, PathSegment::LineTo { x: x1, y: y1 }] =
    ///         item.segments[..]
    ///     {
    ///         lengths.push((x1 - x).hypot(y1 - y));
    ///     }
    /// }
    /// assert_eq!((lengths.len(), lengths.iter().sum::<f64>()), (2, 100.0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn vector_data(&self, options: &VectorOptions) -> VectorPage {
        self.display_list().vector_data(options)
    }
}

/// A list of `page` that keeps none of its calls, as a page past
/// `MAX_DISPLAY_LIST_BYTES` is kept: what the command stream's writer
/// interprets the page into.
#[cfg(test)]
pub(crate) fn not_retained(page: &Page) -> DisplayList {
    let layers = LayerOptions::default();
    let resources = PageResources::new_in(
        &page.doc,
        &page.inner,
        page.fonts.as_ref(),
        page.operation(None, None, &layers, 1.0),
    );
    let states = resources.operation().states(&page.doc);
    DisplayList {
        page: page.clone(),
        resources: resources.kept(),
        content: Arc::from(Vec::new()),
        annotations: Arc::from(Vec::new()),
        interpreted_missing: Vec::new(),
        interpreted_repairs: Vec::new(),
        retained: false,
        read: page.read_from_now(),
        usage: None,
        budget_spent: false,
        layers,
        states,
        magnification: 1.0,
        colorants: false,
        inked: OnceLock::new(),
        proof: None,
        proofed: Mutex::new(None),
    }
}

impl DisplayList {
    /// The page's drawing as a command stream (`docs/design/command-stream.md`):
    /// versioned bytes holding every call this list holds, with its graphics
    /// state, and the answer to every question a render of them asks —
    /// glyph outlines, images decoded at every size a draw can ask for,
    /// shadings, patterns and their cells, form and appearance scopes —
    /// so a host can keep, send and draw the page without the document.
    ///
    /// The stream is of the usage the list was recorded for
    /// ([`DisplayList::usage`]), its annotations' appearances included. A
    /// list that is not retained ([`DisplayList::is_retained`]) interprets the
    /// page into the writer, and writes the same stream.
    #[must_use]
    pub fn command_stream(&self) -> Vec<u8> {
        crate::command_stream::write_list(self).0
    }

    /// The recorded page's fills, strokes and clips as data
    /// (`docs/design/vector-data.md`): a [`crate::PathItem`] for each fill,
    /// stroke and clip, each a copy of the event or events it was made from,
    /// with the clips in force and the scopes around it, read by replaying the
    /// recorded calls. The `vector` module's documentation gives every
    /// decision; [`VectorOptions`] says whether the annotations are read and
    /// how much the items may hold.
    ///
    /// The items are of the usage and the layer options the list was recorded
    /// for, as its calls are. A list that is not retained
    /// ([`DisplayList::is_retained`]) has no recording to replay, so the page
    /// is interpreted directly under those, with the answers its recorder
    /// gives, as [`DisplayList::to_svg`] interprets one: it reads the items a
    /// list that retains the same drawing reads.
    #[must_use]
    pub fn vector_data(&self, options: &VectorOptions) -> VectorPage {
        let page = self.page();
        let mut device = VectorDevice::new(options);
        if self.is_retained() {
            replay(&self.content, &mut device);
            if options.annotations {
                // Resources of this read's own over the list's caches, for an
                // appearance kept prepared, as a write of the list's SVG binds
                // them.
                let resources = self.resources.for_one_render();
                for annotation in self.annotations.iter() {
                    let Some(kept) = annotation.plain() else {
                        continue;
                    };
                    device.annotation(annotation.index, annotation.widget);
                    let (faces, placement) = (page.fonts.as_ref(), self.placement(1.0));
                    kept.draw(&page.doc, faces, placement, &resources, &mut device);
                }
            }
        } else {
            let resources = self.resources_anew();
            let content = cos_pages::content_bytes(&page.doc, &page.inner);
            interpret(&content, Matrix::IDENTITY, &mut device, &resources);
            if options.annotations {
                annots::draw(
                    &page.doc,
                    &page.inner,
                    page.fonts.as_ref(),
                    &mut device,
                    resources.operation(),
                    self.placement(1.0),
                    Kinds::ALL,
                );
            }
        }
        device.finish(page.crop_box())
    }

    /// Draws the page as [`Page::render`] would with the same `options`.
    ///
    /// Every option applies exactly as it does there — the scale and its
    /// clamp, the region, the format, the anti-aliasing, a transparent or
    /// premultiplied page, cancellation, and which parts are drawn: the
    /// content, the widgets and the other annotations — because this is the
    /// same pipeline with the interpretation replaced by a replay of what the
    /// interpretation produced, the parts it leaves out not replayed.
    ///
    /// With [`RenderOptions::parallelism`] asking for two threads or more,
    /// the page is drawn in horizontal bands on that many threads of the
    /// engine's pool (the module documentation): the same bitmap and, for a
    /// render that runs to its end, the same warnings.
    ///
    /// A list that is not retained ([`DisplayList::is_retained`]) draws by
    /// calling [`Page::render`], on the caller, and so does a render naming
    /// a usage other than the one the list was recorded for
    /// ([`DisplayList::usage`]): its calls carry that usage's
    /// optional-content states. So does a render naming layer options whose
    /// states are not the list's ([`DisplayList::layers`]), or a
    /// magnification at which they are not, where they read a `/Zoom` entry
    /// ([`RenderOptions::magnification`]) — the render's states are bound once
    /// to be compared, and that binding is the render's whichever way it
    /// draws. So does a render that leaves
    /// out a part recorded before a part it draws, on a page whose recording
    /// spent its group budget: what the left-out part spent shaped the
    /// answers the later one was recorded with.
    ///
    /// A render simulating overprint ([`RenderOptions::simulate_overprint`])
    /// draws by what each colour paints by colorant, which a list a caller
    /// asks for does not record: the list records the page again with them
    /// the first time such a render asks, keeps that recording, and replays
    /// it — so only a list rendered with the switch on pays for it.
    #[must_use]
    pub fn render(&self, options: &RenderOptions) -> Bitmap {
        self.render_handing(options, None)
    }

    /// [`DisplayList::render`], handing back its composite's grey, or that
    /// grey screened by the document's halftones, where `handing` asks —
    /// what a 1-bit render screens or packs ([`DisplayList::render_bilevel`])
    /// — each way the list draws alike.
    pub(crate) fn render_handing(
        &self,
        options: &RenderOptions,
        handing: Option<crate::bilevel::Handing>,
    ) -> Bitmap {
        let serial = RenderOptions {
            parallelism: Parallelism::Serial,
            ..options.clone()
        };
        let hand = |op: crate::resources::Operation| match handing {
            Some(handing) => handing.on(op),
            None => op,
        };
        if !self.is_retained() || options.usage != self.usage {
            // On the caller: a page asked for in bands asks its list for
            // them, and a list that keeps nothing, or another usage's
            // states, draws it the direct way.
            return match handing {
                Some(handing) => self.page.render_grey(&serial, handing),
                None => self.page.render(&serial),
            };
        }
        // A render through another soft proof than the one the calls' colours
        // were resolved through — or through one, or none, where the list
        // was recorded otherwise — replays the page recorded through its own.
        let proof = self.page.proofed(options).proof;
        let other = proof != self.proof
            || (crate::simulates_overprint(options, proof.as_ref()) && !self.colorants);
        // A render under the no-cache hint that would replay another
        // recording than this one draws the direct way, so the list keeps no
        // recording for it.
        if other && options.no_cache {
            return match handing {
                Some(handing) => self.page.render_grey(&serial, handing),
                None => self.page.render(&serial),
            };
        }
        if proof != self.proof {
            return self
                .through(proof.as_ref())
                .render_handing(options, handing);
        }
        if crate::simulates_overprint(options, proof.as_ref()) && !self.colorants {
            return self.inked().render_handing(options, handing);
        }
        // Another configuration, or another magnification where the list's
        // states read a `/Zoom` entry, replays the list where its states are
        // the list's: bound once here, and handed on to whatever draws.
        let compared =
            (options.layers != self.layers || self.magnification_moves(options)).then(|| {
                let op = self.page.render_operation(&serial, self.usage);
                let alike = self.states.get() == Some(op.optional(&self.page.doc));
                (op, alike)
            });
        let alike = compared.as_ref().is_none_or(|(_, alike)| *alike);
        if !alike || !self.parts_replay_alike(options) {
            return match compared {
                Some((op, _)) => self.page.render_reaching_in(&serial, hand(op)).0,
                None => match handing {
                    Some(handing) => self.page.render_grey(&serial, handing),
                    None => self.page.render(&serial),
                },
            };
        }
        // A render that overrides groups binds its states once however it
        // draws: they hold what its overrides were refused, which every band
        // of it reports alike.
        let shared = compared
            .map(|(op, _)| op.states(&self.page.doc))
            .or_else(|| {
                (!options.layers.overrides.is_empty()).then(|| {
                    self.page
                        .render_operation(&serial, self.usage)
                        .states(&self.page.doc)
                })
            });
        if handing.is_none() {
            if let Some(bitmap) = self.render_in_bands(options, shared.as_ref()) {
                return bitmap;
            }
        }
        // An operation of its own, keeping what it computes in the document's
        // cache where the document has one, as a direct render does; drawn
        // whole on the caller, its decodes may spend the threads the options
        // name, which no band took.
        let mut op = hand(self.page.render_operation(options, self.usage));
        if let Some(states) = shared {
            op = op.sharing(states);
        }
        let resources = self.resources.for_operation(op);
        self.page
            .render_layer_with(options, None, &resources, |renderer, resources| {
                self.replay_onto(options, renderer, resources);
            })
    }

    /// The page recorded with its colours' colorants, the usage, layers and
    /// magnification this list was recorded for: what a render of the list
    /// simulating overprint replays ([`DisplayList::render`]), made the first
    /// time one asks and kept.
    fn inked(&self) -> &DisplayList {
        self.inked.get_or_init(|| {
            Box::new(self.page.display_list_at(
                self.usage,
                &self.layers,
                self.magnification,
                true,
                self.proof.as_ref(),
            ))
        })
    }

    /// The page recorded through `proof`, or through none, the usage, layers,
    /// magnification and colorants this list was recorded for: what a render
    /// of the list through another proof than its own replays
    /// ([`DisplayList::render`]), kept until a render asks for yet another.
    fn through(&self, proof: Option<&SoftProof>) -> Arc<DisplayList> {
        let mut kept = self
            .proofed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(list) = kept.as_ref().filter(|list| list.proof.as_ref() == proof) {
            return Arc::clone(list);
        }
        let list = Arc::new(self.page.display_list_at(
            self.usage,
            &self.layers,
            self.magnification,
            self.colorants,
            proof,
        ));
        *kept = Some(Arc::clone(&list));
        list
    }

    /// The list's calls onto `target`: the content, what its interpretation
    /// could not resolve noted by a replay that ran to the end, and the
    /// annotations after them where `options` draws them, each in the scope
    /// its appearance resolves in. See the module documentation for why a
    /// cancelled replay notes none of what the interpretation met.
    ///
    /// The content and the annotations are each replayed through the render
    /// controls' filter where `options` asks for one, as [`Page::render`]
    /// draws them: the list records unfiltered, so one list serves every
    /// control (`docs/design/render-controls.md`).
    fn replay_onto(
        &self,
        options: &RenderOptions,
        target: &mut impl Target,
        resources: &PageResources,
    ) {
        // The content's calls and what their interpretation met, where the
        // render draws the content.
        if options.content {
            through_controls!(options.cull, options.black, &mut *target, |device| {
                let replayed = replay(&self.content, device);
                if !replayed.cancelled {
                    resources.note_missing_fonts(&self.interpreted_missing);
                    resources.note_repaired_spaces(&self.interpreted_repairs);
                }
            });
        }
        target.settle();
        let kinds = Kinds::of(options);
        let mut sitting = Sitting {
            doc: &self.page.doc,
            provider: self.page.fonts.as_ref(),
            op: resources.operation(),
            placement: self.placement(options.magnification),
            asked: kinds.artwork,
            scenes: &mut Scenes::default(),
        };
        through_controls!(options.cull, options.black, target, |device| {
            for annotation in self.annotations.iter() {
                if annotation.is_drawn(kinds) {
                    annotation.draw(&mut sitting, resources, device);
                }
            }
        });
    }

    /// Where 12.5.3's `/NoZoom` and `/NoRotate` place an annotation in a
    /// render of the list at `magnification`: the page's frame alone.
    pub(crate) fn placement(&self, magnification: f64) -> Placement {
        Placement::new(magnification, self.page.inner.rotation)
    }

    /// Whether the list keeps an annotation of the `kinds` drawn that takes an
    /// artwork, which only a render makes: a 3D annotation whose artwork is drawn, or a
    /// markup made for a view of that.
    fn takes_an_artwork(&self, kinds: Kinds) -> bool {
        self.annotations
            .iter()
            .any(|annotation| annotation.is_drawn(kinds) && annotation.takes_an_artwork(kinds))
    }

    /// Whether a render at `options`' magnification may bind other states
    /// than the list's: it names another magnification than the one they
    /// were bound at, and they read a `/Zoom` entry (8.11.4.4), the one
    /// category the magnification decides. States that read none are the
    /// same at every magnification.
    pub(crate) fn magnification_moves(&self, options: &RenderOptions) -> bool {
        crate::optional::magnification(options.magnification) != self.magnification
            && self
                .states
                .get()
                .is_some_and(OptionalContent::reads_magnification)
    }

    /// Whether every part `options` draws was recorded with the answers a
    /// render drawing only those parts gives it (`docs/design/render-usage.md`,
    /// "What a display list records"). The parts are recorded in order — the
    /// content, then each annotation in `/Annots` order — and the one state a
    /// part hands on to the next is the group budget, so the answers hold
    /// unless the recording spent the budget and a part left out was recorded
    /// before a part drawn. Of a 3D annotation one part always is: its normal
    /// appearance is recorded, and so is the form over its artwork. A markup made
    /// for a view of one is, where the artwork cannot be drawn. A list where they do
    /// not hold draws the direct way.
    pub(crate) fn parts_replay_alike(&self, options: &RenderOptions) -> bool {
        if !self.budget_spent {
            return true;
        }
        let kinds = Kinds::of(options);
        let mut left_out = !options.content;
        for annotation in self.annotations.iter() {
            let drawn = annotation.is_drawn(kinds);
            let either = annotation.artwork.is_some() || annotation.markup.is_some();
            if drawn && (left_out || either) {
                return false;
            }
            left_out |= !drawn || either;
        }
        true
    }

    /// The list drawn in horizontal bands on the threads
    /// `options.parallelism` names (`docs/design/parallelism.md`, "Bands of
    /// one page"), or `None` where it is drawn whole: asked for no threads, or
    /// for one, a view of fewer than two rows, a page whose runs of images
    /// leave no row to cut at, or one drawing the artwork of a 3D annotation.
    ///
    /// Each band is the view's own rows drawn as a region of the page in its
    /// one frame (ruling 5), so it is byte-equal to those rows of the page
    /// drawn whole; the cuts keep each run of images inside one band
    /// ([`DisplayList::image_runs`], [`cuts`]), which is the decision ruling 5
    /// leaves to the canvas. Every band replays the whole list over the list's
    /// caches, which fill once however many bands miss a key at once, and
    /// writes its rows into one bitmap sized to the view. What the bands met
    /// is merged into the list the page drawn whole reports ([`merged`]). On
    /// the pool's workers where they start, and on the caller where none does
    /// — wasm32, a host at its thread limit — with the same output; each band
    /// counts where it ran into the render's one tally, and the first band
    /// alone counts the calls it drew, which every band draws alike, so the
    /// page's statistics of what it drew are the page's drawn whole.
    fn render_in_bands(
        &self,
        options: &RenderOptions,
        shared: Option<&Arc<OnceLock<OptionalContent>>>,
    ) -> Option<Bitmap> {
        let threads = match options.parallelism {
            Parallelism::Threads(threads) if threads >= 2 => threads.min(MAX_THREADS),
            _ => return None,
        };
        // The threads draw the picture an artwork is, which costs more than all
        // else, so the page is drawn whole: the same bitmap, on the caller.
        if self.takes_an_artwork(Kinds::of(options)) {
            return None;
        }
        let page = &self.page;
        let View {
            scale,
            applied,
            full_width,
            full_height,
            view,
            asked,
        } = page.view(options, None);
        if view.width == 0 || view.height < 2 {
            return None;
        }
        let base = page.base_at(applied);
        let runs = self.image_runs(options, &base, (full_width, full_height));
        let count = threads.min(usize::try_from(view.height).unwrap_or(usize::MAX));
        let bands = bands_of(view, &cuts(&runs, view, count));
        if bands.len() < 2 {
            return None;
        }

        let work = crate::stats::tally(options.stats);
        let format = handed_back(options, self.proof.as_ref());
        let stride = (view.width as usize).saturating_mul(format.pixel_bytes());
        let mut data = vec![0u8; stride.saturating_mul(view.height as usize)];
        // Each band's rows of the one bitmap, its own to write.
        let mut slots: Vec<Mutex<&mut [u8]>> = Vec::with_capacity(bands.len());
        let mut rest = data.as_mut_slice();
        for band in &bands {
            let (rows, after) = rest.split_at_mut(stride.saturating_mul(band.height as usize));
            slots.push(Mutex::new(rows));
            rest = after;
        }
        let parts: Vec<Mutex<Option<BandMet>>> = bands.iter().map(|_| Mutex::new(None)).collect();
        let premultiplied = Mutex::new(false);
        // One simulation of overprint for every band, made once: the page's
        // plates and its spots' colours, whatever rows a band draws.
        let simulation = page.simulation_for(options);
        options.parallelism.run(bands.len(), &|index| {
            let (Some(band), Some(slot), Some(part)) =
                (bands.get(index), slots.get(index), parts.get(index))
            else {
                return;
            };
            if let Some(work) = &work {
                let place = if on_worker() {
                    Counter::PoolItemsOnWorkers
                } else {
                    Counter::PoolItemsOnCaller
                };
                work.add(place, 1);
            }
            // Each band's operation keeps what it computes in the document's
            // cache, as the whole list's render does.
            let mut op = self
                .page
                .operation(
                    work.clone(),
                    self.usage,
                    &options.layers,
                    options.magnification,
                )
                .uncached(options.no_cache)
                .sharp(options.no_interpolation);
            if let Some(states) = shared {
                op = op.sharing(Arc::clone(states));
            }
            let resources = self.resources.for_operation(op);
            let band_options = RenderOptions {
                region: Some(*band),
                parallelism: Parallelism::Serial,
                ..options.clone()
            };
            let mut stamps = Stamps::default();
            // Every band replays the same calls and answers them alike, so
            // the first band's draws are the page's, counted once.
            let draws = if index == 0 {
                crate::stats::Draws::Counted
            } else {
                crate::stats::Draws::Elsewhere
            };
            let layer = page.draw_layer(
                &band_options,
                None,
                &resources,
                draws,
                simulation.clone(),
                |renderer, resources| {
                    let mut stamping = Stamping {
                        renderer,
                        resources,
                        ordinal: 0,
                        stamps: Stamps::default(),
                    };
                    self.replay_onto(options, &mut stamping, resources);
                    stamps = stamping.stamps;
                },
            );
            let mut rows = slot.lock().unwrap_or_else(PoisonError::into_inner);
            let rows: &mut [u8] = &mut rows;
            let length = rows.len().min(layer.pixels.data.len());
            if let (Some(to), Some(from)) =
                (rows.get_mut(..length), layer.pixels.data.get(..length))
            {
                to.copy_from_slice(from);
            }
            *premultiplied.lock().unwrap_or_else(PoisonError::into_inner) =
                layer.pixels.premultiplied;
            *part.lock().unwrap_or_else(PoisonError::into_inner) = Some(BandMet {
                met: layer.met,
                stamps,
            });
        });

        let parts: Vec<BandMet> = parts
            .into_iter()
            .filter_map(|part| part.into_inner().unwrap_or_else(PoisonError::into_inner))
            .collect();
        let warnings = merged(
            &parts,
            (applied < scale).then_some((scale, applied)),
            asked
                .filter(|requested| *requested != view)
                .map(|requested| (requested, view)),
        );
        drop(slots);
        Some(Bitmap {
            width: view.width,
            height: view.height,
            format,
            stride,
            data,
            warnings,
            premultiplied: premultiplied
                .into_inner()
                .unwrap_or_else(PoisonError::into_inner),
            stats: work.as_ref().map(|work| work.stats()),
            space: match &options.destination {
                Some(destination) => crate::BitmapSpace::Device {
                    data_space: destination.data_space(),
                    profile: destination.shared_profile(),
                },
                None => crate::BitmapSpace::of_format(format),
            },
        })
    }

    /// The rows of the page each run of image draws covers, at the render's
    /// scale: each maximal sequence of two image draws or more with no call
    /// between them the renderer ends a run on
    /// ([`tinker_pdf_render::ends_image_run`]) — in the content, its forms,
    /// groups and soft masks, and the annotations after it where `options`
    /// draws them, in the order a replay delivers them — as the rows of the
    /// page its draws' unit squares reach (`image_bounds_in`'s rectangle,
    /// under each draw's transform, what moves its annotation in the render and
    /// the page's `base`).
    ///
    /// A superset of the runs the renderer holds: a draw a hidden layer hides,
    /// or that a change of state or an overlap makes the renderer start a run
    /// of its own at, is counted into the sequence it stands in, and only
    /// costs a cut a row it could have had. A single draw is a run of one and
    /// constrains nothing. A tiling cell is drawn on a canvas of its own,
    /// the same in a band as on the page, so its runs are not here.
    fn image_runs(
        &self,
        options: &RenderOptions,
        base: &Matrix,
        page: (u32, u32),
    ) -> Vec<(u32, u32)> {
        let kinds = Kinds::of(options);
        let placement = self.placement(options.magnification);
        let content: &[Event] = if options.content { &self.content } else { &[] };
        let content = content.iter().map(|event| (event, None));
        let annotations = self
            .annotations
            .iter()
            .filter(|annotation| annotation.is_drawn(kinds))
            .flat_map(|annotation| {
                let moved = annotation.kept.moved_by(placement);
                annotation
                    .kept
                    .events
                    .iter()
                    .map(move |event| (event, moved))
            });
        let mut runs = Vec::new();
        // The open sequence's first row, its row past the last, and its draws.
        let mut open: Option<(u32, u32, usize)> = None;
        let close = |open: &mut Option<(u32, u32, usize)>, runs: &mut Vec<(u32, u32)>| {
            if let Some((top, bottom, draws)) = open.take() {
                if draws >= 2 && top < bottom {
                    runs.push((top, bottom));
                }
            }
        };
        for (event, moved) in content.chain(annotations) {
            match event {
                Event::DrawImage { state, .. } => {
                    // A call recorded with no state is replayed in the
                    // initial one, and its square is placed by that.
                    let ctm = state.as_deref().map_or(Matrix::IDENTITY, |state| state.ctm);
                    let ctm = moved.map_or(ctm, |moved| ctm.then(&moved));
                    // The render that moves it takes the same products in another
                    // order, which may round to a row more.
                    let more = u32::from(moved.is_some());
                    let sequence = open.get_or_insert((u32::MAX, 0, 0));
                    if let Some((top, bottom)) = rows_of(&ctm.then(base), page) {
                        sequence.0 = sequence.0.min(top.saturating_sub(more));
                        sequence.1 = sequence.1.max((bottom + more).min(page.1));
                    }
                    sequence.2 += 1;
                }
                other if tinker_pdf_render::ends_image_run(other.kind()) => {
                    close(&mut open, &mut runs);
                }
                _ => {}
            }
        }
        close(&mut open, &mut runs);
        runs
    }

    /// What the page draws, read from the list's events without drawing them
    /// (`docs/design/page-analysis.md`): the bounding box of its marks and
    /// whether it uses transparency, as [`Page::analysis`] answers — which is
    /// this list's answer.
    ///
    /// The events are replayed into one analysis device that answers the
    /// interpreter's questions as the renderer does, so it walks the brackets
    /// a render walks. A list that is not retained ([`DisplayList::is_retained`])
    /// interprets the page into the same device instead, and answers alike.
    /// Options naming a usage other than the list's ([`DisplayList::usage`])
    /// are answered by the page's list for that usage, whose
    /// optional-content states hide what that usage hides, as
    /// [`DisplayList::render`] draws them the direct way.
    ///
    /// What is asked of one recording beside its picture: where its marks are, its shapes, and the
    /// bytes of it for another program:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions, VectorOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let list = page.display_list();
    /// let analysis = list.analysis(&RenderOptions::default());
    /// assert_eq!(analysis.marks.map(|marks| marks.points), Some((20.0, 20.0, 80.0, 80.0)));
    /// assert_eq!(list.vector_data(&VectorOptions::default()).items.len(), 1);
    /// assert_eq!(list.command_stream(), page.command_stream());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn analysis(&self, options: &RenderOptions) -> crate::PageAnalysis {
        crate::analysis::analyse(self, options)
    }

    /// The page the list was recorded from.
    pub(crate) fn page(&self) -> &Page {
        &self.page
    }

    /// The usage the list was recorded for ([`Page::display_list_for`]),
    /// `None` for [`Page::display_list`]'s. A render naming it replays the
    /// list; one naming another draws the direct way.
    #[must_use]
    pub fn usage(&self) -> Option<Usage> {
        self.usage
    }

    /// The layer options the list was recorded under
    /// ([`Page::display_list_with`]), the default for
    /// [`Page::display_list`]'s and [`Page::display_list_for`]'s: the
    /// configuration and overrides whose states its calls carry.
    ///
    /// Whether a recording is of what is asked for now, or the page is to be recorded again:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::{LayerOptions, Usage};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let mut list = page.display_list_for(Some(Usage::View));
    /// let usage = Some(Usage::View);
    /// let layers = LayerOptions { language: Some("de".to_string()), ..LayerOptions::default() };
    /// if (list.usage(), list.layers()) != (usage, &layers) {
    ///     list = page.display_list_with(usage, &layers);
    /// }
    /// assert_eq!(list.layers().language.as_deref(), Some("de"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn layers(&self) -> &LayerOptions {
        &self.layers
    }

    /// The magnification the list's states were bound at: 1 for the lists a
    /// caller asks for.
    pub(crate) fn magnification(&self) -> f64 {
        self.magnification
    }

    /// The resources a replay resolves names in.
    pub(crate) fn resources(&self) -> &PageResources {
        &self.resources
    }

    /// The page's resources read anew for what the list was recorded for: what a
    /// list that is not retained interprets the page with.
    pub(crate) fn resources_anew(&self) -> PageResources {
        let page = &self.page;
        let op = page
            .operation(None, self.usage, &self.layers, self.magnification)
            .proofing(self.proof.as_ref());
        PageResources::new_in(&page.doc, &page.inner, page.fonts.as_ref(), op)
    }

    /// What the recording's interpretation could not resolve.
    pub(crate) fn interpreted_missing(&self) -> &[String] {
        &self.interpreted_missing
    }

    /// The colour spaces the recording's interpretation read with a repair.
    pub(crate) fn interpreted_repairs(&self) -> &[(String, String)] {
        &self.interpreted_repairs
    }

    /// The page's own calls.
    pub(crate) fn content(&self) -> &[Event] {
        &self.content
    }

    /// Each annotation as the list keeps it, in `/Annots` order: its resource
    /// scope and calls, or its appearance prepared for each render to place.
    pub(crate) fn annotation_layers(&self) -> &[Recorded] {
        &self.annotations
    }

    /// Which page of its document this is.
    #[must_use]
    pub fn page_index(&self) -> u32 {
        self.page.index()
    }

    /// How many of the page's content's calls the list holds, not counting
    /// its annotations — all of them, or none for a list that is not
    /// retained.
    ///
    /// A measure of what the list holds rather than of what it draws: a glyph
    /// is one call and so is a full-page image.
    #[must_use]
    pub fn len(&self) -> usize {
        match self.is_retained() {
            true => self.content.len(),
            false => 0,
        }
    }

    /// Whether the list holds no calls: a page whose content made none, or a
    /// list that is not retained.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether the list holds the page's calls. False when recording them
    /// would have held more than `tinker_pdf_render::MAX_DISPLAY_LIST_BYTES`
    /// (64 MiB) — a page whose forms fan out into millions of calls — in
    /// which case it holds none, and every [`DisplayList::render`] and
    /// [`DisplayList::to_svg`] interprets the page again, exactly as
    /// [`Page::render`] and [`Page::to_svg`] do: the same output, at a direct
    /// render's cost.
    ///
    /// False too from the first time that bytes a streamed document was asked
    /// for since the recording began had not arrived: what the list holds may
    /// lack what was in them, and a list recorded once they have come does not.
    #[must_use]
    pub fn is_retained(&self) -> bool {
        self.retained && may_keep(self.read.as_ref())
    }
}

/// The rows of a page `page` pixels in size an image's unit square reaches
/// under `to_device`, as its first row and the row past its last; `None` for
/// a square that reaches none.
fn rows_of(to_device: &Matrix, page: (u32, u32)) -> Option<(u32, u32)> {
    let t = Transform {
        a: to_device.a,
        b: to_device.b,
        c: to_device.c,
        d: to_device.d,
        e: to_device.e,
        f: to_device.f,
    };
    let (_, y, _, height) = image_bounds_in(&t, (0, 0, page.0, page.1))?;
    // Clamped into the page, so inside `0..page.1`.
    let top = u32::try_from(y).ok()?;
    Some((top, top.saturating_add(height)))
}

/// Where `count` bands of `view` are cut: the page rows
/// `view.y + round(k × height ÷ count)` for `k` from 1, each moved to the
/// nearest row no run of `runs` has rows on both sides of — the lower of two
/// as near — and kept between the cut before it and the next cut's own row;
/// a cut with no such row is dropped, and the view is drawn in fewer bands
/// (`docs/design/parallelism.md`, "Bands of one page"). A cut is the first
/// row of the band below it.
fn cuts(runs: &[(u32, u32)], view: PixelRegion, count: usize) -> Vec<u32> {
    // The rows no cut may be, as inclusive ranges, merged where they meet:
    // every row strictly inside a run.
    let mut blocked: Vec<(u32, u32)> = runs
        .iter()
        .filter(|(top, bottom)| bottom.saturating_sub(*top) >= 2)
        .map(|&(top, bottom)| (top + 1, bottom - 1))
        .collect();
    crate::sort::ascending(&mut blocked);
    let mut merged: Vec<(u32, u32)> = Vec::with_capacity(blocked.len());
    for (from, to) in blocked {
        match merged.last_mut() {
            Some(last) if from <= last.1.saturating_add(1) => last.1 = last.1.max(to),
            _ => merged.push((from, to)),
        }
    }
    let inside = |row: u32| {
        let at = merged.partition_point(|&(from, _)| from <= row);
        at.checked_sub(1)
            .and_then(|at| merged.get(at))
            .filter(|&&(_, to)| row <= to)
            .copied()
    };
    let (top, height) = (u64::from(view.y), u64::from(view.height));
    let n = u64::try_from(count).unwrap_or(u64::MAX).max(1);
    // round(k × height ÷ n), half up, in integers.
    let ideal = |k: u64| {
        let offset = (2 * k * height + n) / (2 * n);
        u32::try_from(top + offset).unwrap_or(u32::MAX)
    };
    let end = u32::try_from(top + height).unwrap_or(u32::MAX);
    let mut placed: Vec<u32> = Vec::new();
    for k in 1..n {
        let lower = placed.last().copied().unwrap_or(view.y);
        let upper = if k + 1 < n { ideal(k + 1) } else { end };
        let want = ideal(k);
        let candidates = match inside(want) {
            None => [Some(want), None],
            Some((from, to)) => {
                let (below, above) = (from.checked_sub(1), to.checked_add(1));
                let near = |row: Option<u32>| row.map_or(u32::MAX, |row| row.abs_diff(want));
                if near(above) < near(below) {
                    [above, below]
                } else {
                    [below, above]
                }
            }
        };
        if let Some(cut) = candidates
            .into_iter()
            .flatten()
            .find(|&row| lower < row && row < upper)
        {
            placed.push(cut);
        }
    }
    placed
}

/// The bands of `view` its `cuts` make, top to bottom, the whole width each.
fn bands_of(view: PixelRegion, cuts: &[u32]) -> Vec<PixelRegion> {
    let end = view.y.saturating_add(view.height);
    let mut edges = Vec::with_capacity(cuts.len() + 2);
    edges.push(view.y);
    edges.extend_from_slice(cuts);
    edges.push(end);
    edges
        .windows(2)
        .filter_map(|pair| match pair {
            [from, to] if from < to => Some(PixelRegion::new(view.x, *from, view.width, to - from)),
            _ => None,
        })
        .collect()
}

/// The ordinal of the call a warning was first met at among the calls a
/// replay delivers, and the warning's place among those that call met.
type Stamp = (u64, u32);

/// The stamps of what one band's render met: one for each warning of the
/// renderer's list met during the calls, each damaged image, each repaired
/// space and each image drawn reduced of the resources', in their orders.
#[derive(Default)]
struct Stamps {
    met: Vec<Stamp>,
    damaged: Vec<Stamp>,
    repaired: Vec<Stamp>,
    reduced: Vec<Stamp>,
}

/// Stamps the entries a list has gained since `stamps` last saw it, `now` long
/// after the call `ordinal`.
fn stamp(stamps: &mut Vec<Stamp>, now: usize, ordinal: u64) {
    for place in 0..now.saturating_sub(stamps.len()) {
        stamps.push((ordinal, u32::try_from(place).unwrap_or(u32::MAX)));
    }
}

/// One band's render: what it met and the calls it met each at.
struct BandMet {
    met: Met,
    stamps: Stamps,
}

/// The warnings of a page drawn in bands, as the page drawn whole reports
/// them (`docs/design/parallelism.md`, "Warnings equal the serial render's").
///
/// Every band replays the same calls, so a call's ordinal is the same in
/// each, and the page met a warning first at the first call that produced it
/// on its canvas — a call some band's canvas holds. So each warning the
/// renderer met during the calls is kept once, at the least stamp any band
/// met it at, and ordered by that; then what the renderers added at the end,
/// in the fixed order a render adds it; then the facade's, each damaged image
/// and repaired space at its least stamp likewise; the page scaled down and
/// the caller's region clamped, which belong to the whole. A band lies inside
/// the page, so none is clamped itself.
fn merged(
    parts: &[BandMet],
    scaled_down: Option<(f64, f64)>,
    clamped: Option<(PixelRegion, PixelRegion)>,
) -> Vec<RenderWarning> {
    let mut calls: Vec<(Stamp, RenderWarning)> = Vec::new();
    let mut ending: Vec<RenderWarning> = Vec::new();
    for part in parts {
        for (index, warning) in part.met.renderer.iter().enumerate() {
            match part.stamps.met.get(index) {
                Some(&stamp) => keep_least(&mut calls, stamp, warning.clone()),
                None => {
                    if !ending.contains(warning) {
                        ending.push(warning.clone());
                    }
                }
            }
        }
    }
    crate::sort::by_key(&mut calls, |call| call.0);
    // `Renderer::finish`'s order; a sort that keeps the order of the rest.
    crate::sort::by_key(&mut ending, |warning| match warning {
        RenderWarning::UnreadableFont => 0,
        RenderWarning::GroupBudgetSpent { .. } => 1,
        RenderWarning::RecursiveContent => 2,
        RenderWarning::NestedBudgetSpent => 3,
        RenderWarning::NestedTooDeep => 4,
        RenderWarning::Cancelled => 5,
        _ => 6,
    });
    let mut renderer: Vec<RenderWarning> = calls.into_iter().map(|(_, warning)| warning).collect();
    renderer.extend(ending);
    let damaged = listed(parts, |part| {
        (part.met.damaged.as_slice(), part.stamps.damaged.as_slice())
    });
    let repaired = listed(parts, |part| {
        (
            part.met.repaired.as_slice(),
            part.stamps.repaired.as_slice(),
        )
    });
    let reduced = listed(parts, |part| {
        (part.met.reduced.as_slice(), part.stamps.reduced.as_slice())
    });
    Met {
        renderer,
        missing_fonts: parts.iter().any(|part| part.met.missing_fonts),
        // Every band's, each once: `Met::warnings` puts them in one order.
        refused: parts
            .iter()
            .flat_map(|part| part.met.refused.iter().cloned())
            .collect(),
        damaged,
        repaired,
        reduced,
        scaled_down,
        clamped,
        // Every band names the one configuration, and reads the one binding
        // of its overrides.
        unreadable_configuration: parts
            .iter()
            .find_map(|part| part.met.unreadable_configuration),
        locked: parts
            .first()
            .map(|part| part.met.locked.clone())
            .unwrap_or_default(),
        // Every band draws by the render's one simulation.
        plates_capped: parts.iter().find_map(|part| part.met.plates_capped),
        proof_unavailable: parts
            .iter()
            .find_map(|part| part.met.proof_unavailable.clone()),
    }
    .warnings()
}

/// One of the facade's lists of what the bands met, as the page drawn whole
/// lists it: each entry once, at the least stamp any band met it at, ordered
/// by that, and held to the cap a render's own list keeps (`PageResources`).
fn listed<T: Clone + PartialEq>(
    parts: &[BandMet],
    pick: impl Fn(&BandMet) -> (&[T], &[Stamp]),
) -> Vec<T> {
    let mut least: Vec<(Stamp, T)> = Vec::new();
    for part in parts {
        let (entries, stamps) = pick(part);
        for (index, entry) in entries.iter().enumerate() {
            let stamp = stamps
                .get(index)
                .copied()
                .unwrap_or((u64::MAX, u32::try_from(index).unwrap_or(u32::MAX)));
            keep_least(&mut least, stamp, entry.clone());
        }
    }
    crate::sort::by_key(&mut least, |entry| entry.0);
    least.truncate(64);
    least.into_iter().map(|(_, entry)| entry).collect()
}

/// Keeps `value` in `kept` once, at the least `stamp` it has been met at.
fn keep_least<T: PartialEq>(kept: &mut Vec<(Stamp, T)>, stamp: Stamp, value: T) {
    match kept.iter_mut().find(|(_, held)| *held == value) {
        Some(held) => held.0 = held.0.min(stamp),
        None => kept.push((stamp, value)),
    }
}

/// Where a list's calls are replayed: the renderer, or the renderer behind a
/// [`Stamping`].
trait Target: AppearanceDevice {
    /// Marks the end of the content's calls, after what the recording's
    /// interpretation met is noted.
    fn settle(&mut self) {}
}

impl Target for Renderer<'_> {}

/// A renderer handed each recorded call in turn, stamping what each call made
/// the render meet — the renderer's warnings and the resources' damaged
/// images, repaired spaces and images drawn reduced — with the call's
/// ordinal, for [`merged`].
struct Stamping<'a, 'g> {
    renderer: &'a mut Renderer<'g>,
    resources: &'a PageResources,
    ordinal: u64,
    stamps: Stamps,
}

impl Stamping<'_, '_> {
    /// Stamps what the call just delivered made the render meet, and counts
    /// the call.
    fn after(&mut self) {
        let ordinal = self.ordinal;
        stamp(&mut self.stamps.met, self.renderer.met().len(), ordinal);
        let tolerated = self.resources.tolerated();
        stamp(&mut self.stamps.damaged, tolerated.damaged, ordinal);
        stamp(&mut self.stamps.repaired, tolerated.repaired, ordinal);
        stamp(&mut self.stamps.reduced, tolerated.reduced, ordinal);
        self.ordinal = self.ordinal.saturating_add(1);
    }
}

impl Target for Stamping<'_, '_> {
    fn settle(&mut self) {
        self.after();
    }
}

/// An appearance placed at render time is interpreted onto the stamping
/// renderer as a direct render interprets it onto its own.
impl AppearanceDevice for Stamping<'_, '_> {
    fn push_scope(&mut self, scope: Arc<PageResources>) {
        self.renderer.push_resources(scope);
    }

    fn pop_scope(&mut self) {
        self.renderer.pop_resources();
    }

    fn pixels(&mut self) -> Option<PixelFrame> {
        self.renderer.pixels()
    }

    fn report(&mut self, warning: RenderWarning) {
        self.renderer.report(warning);
        let met = self.renderer.met().len();
        stamp(&mut self.stamps.met, met, self.ordinal);
    }
}

impl Device for Stamping<'_, '_> {
    fn show_glyph(&mut self, glyph: &Glyph, state: &GraphicsState) {
        self.renderer.show_glyph(glyph, state);
        self.after();
    }

    fn begin_text(&mut self) {
        self.renderer.begin_text();
        self.after();
    }

    fn end_text(&mut self) {
        self.renderer.end_text();
        self.after();
    }

    fn fill_path(&mut self, path: &[PathSegment], state: &GraphicsState, even_odd: bool) {
        self.renderer.fill_path(path, state, even_odd);
        self.after();
    }

    fn stroke_path(&mut self, path: &[PathSegment], state: &GraphicsState) {
        self.renderer.stroke_path(path, state);
        self.after();
    }

    fn clip_path(&mut self, path: &[PathSegment], state: &GraphicsState, even_odd: bool) {
        self.renderer.clip_path(path, state, even_odd);
        self.after();
    }

    fn save_state(&mut self) {
        self.renderer.save_state();
        self.after();
    }

    fn restore_state(&mut self) {
        self.renderer.restore_state();
        self.after();
    }

    fn draw_image(&mut self, image: &ImageRef, state: &GraphicsState) {
        self.renderer.draw_image(image, state);
        self.after();
    }

    fn draw_shading(&mut self, name: &[u8], state: &GraphicsState) {
        self.renderer.draw_shading(name, state);
        self.after();
    }

    fn begin_marked_content(
        &mut self,
        tag: &[u8],
        visible: bool,
        hidden_layer: Option<&str>,
        props: Option<&MarkedProps>,
    ) {
        self.renderer
            .begin_marked_content(tag, visible, hidden_layer, props);
        self.after();
    }

    fn end_marked_content(&mut self) {
        self.renderer.end_marked_content();
        self.after();
    }

    fn begin_form(&mut self, id: u64, name: &[u8]) -> bool {
        let entered = self.renderer.begin_form(id, name);
        self.after();
        entered
    }

    fn end_form(&mut self, id: u64) {
        self.renderer.end_form(id);
        self.after();
    }

    fn begin_type3_glyph(&mut self, font: u64) {
        self.renderer.begin_type3_glyph(font);
        self.after();
    }

    fn end_type3_glyph(&mut self) {
        self.renderer.end_type3_glyph();
        self.after();
    }

    fn begin_group(&mut self, group: Group, state: &GraphicsState) -> bool {
        let entered = self.renderer.begin_group(group, state);
        self.after();
        entered
    }

    fn end_group(&mut self) {
        self.renderer.end_group();
        self.after();
    }

    fn begin_soft_mask(
        &mut self,
        mask: &MaskGroup,
        bbox: &[PathSegment],
        state: &GraphicsState,
    ) -> bool {
        let entered = self.renderer.begin_soft_mask(mask, bbox, state);
        self.after();
        entered
    }

    fn end_soft_mask(&mut self) {
        self.renderer.end_soft_mask();
        self.after();
    }

    fn clear_soft_mask(&mut self) {
        self.renderer.clear_soft_mask();
        self.after();
    }

    fn group_budget_spent(&mut self) {
        self.renderer.group_budget_spent();
        self.after();
    }

    fn recursion_refused(&mut self) {
        self.renderer.recursion_refused();
        self.after();
    }

    fn nested_budget_spent(&mut self) {
        self.renderer.nested_budget_spent();
        self.after();
    }

    fn depth_refused(&mut self) {
        self.renderer.depth_refused();
        self.after();
    }

    fn is_cancelled(&self) -> bool {
        self.renderer.is_cancelled()
    }
}

impl core::fmt::Debug for DisplayList {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DisplayList")
            .field("page", &self.page.index())
            .field("retained", &self.is_retained())
            .field("usage", &self.usage)
            .field("calls", &self.content.len())
            .field("annotations", &self.annotations.len())
            .finish()
    }
}

/// How far a progressive render has come ([`ProgressiveRender::progress`]):
/// the events of its display list drawn or passed, of all it draws.
///
/// The events are the list's content's calls and its annotations' — each
/// annotation `/NoZoom` or `/NoRotate` moves in the render one — of the
/// parts the options draw; a list that is not retained, or a render the
/// list draws the direct way, counts one, the page.
///
/// A bar that fills as a page is drawn:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
/// use tinker_pdf::Progress;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(&b"20 20 60 60 re f\n".repeat(100)));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let percent = |progress: Progress| progress.done * 100 / progress.total.max(1);
/// let mut render = page.render_progressively(&RenderOptions::default());
/// let mut bar = vec![percent(render.progress())];
/// while !render.is_finished() {
///     bar.push(percent(render.step(25)));
/// }
/// assert_eq!(bar, [0, 25, 50, 75, 100]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Progress {
    /// The events drawn or passed so far.
    pub done: usize,
    /// The events the render draws in all.
    pub total: usize,
}

/// A render of a page drawn a budget of events at a time
/// (`docs/design/progressive-render.md`): [`DisplayList::render_progressively`]
/// starts one, [`ProgressiveRender::step`] draws at most a budget of the
/// list's events, [`ProgressiveRender::partial`] hands back the page so far,
/// and [`ProgressiveRender::finish`] draws what is left and ends as
/// [`DisplayList::render`] ends — the same bitmap and the same warnings, byte
/// for byte, however the steps were budgeted.
///
/// It owns what it draws through — the list's calls, which it shares with
/// the list, resources of its own over the list's, the page and a renderer —
/// so it borrows nothing, can be kept between a viewer's frames, and is
/// dropped like any value. A host that stops wanting the page stops stepping
/// and drops it; [`RenderOptions::cancel`] stops it as it stops a direct
/// render.
///
/// A page that takes long, shown as far as it is between one key and the next:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::{ProgressiveRender, RenderOptions};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(&b"20 20 60 60 re f\n".repeat(100)));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let options = RenderOptions::default();
/// let mut render: ProgressiveRender = page.render_progressively(&options);
/// let mut shown = Vec::new();
/// while !render.is_finished() {
///     let progress = render.step(40);
///     assert_eq!(progress, render.progress());
///     shown.push(render.partial());
/// }
/// assert_eq!(shown.len(), 3);
/// // It ends as the page is that is drawn at once.
/// assert_eq!(render.finish().data, page.render(&options).data);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct ProgressiveRender {
    state: Progressive,
}

/// What a progressive render draws.
enum Progressive {
    /// A list that keeps its calls, drawn from them.
    Stepped(Box<Stepping>),
    /// A page drawn whole at the first step: a list that keeps no calls, or
    /// a render the list draws the direct way.
    Whole(Box<Whole>),
}

/// A page a progressive render draws whole at its first step.
struct Whole {
    page: Page,
    options: RenderOptions,
    drawn: Option<Bitmap>,
}

/// Which of a list's streams a stepped render is walking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// The content's calls.
    Content,
    /// The annotation of this index's.
    Annotation(usize),
    /// None: the walk is done.
    Done,
}

/// A stepped render: the one pipeline's beginning, made, and the walk over
/// the list's calls where it stands.
struct Stepping {
    page: Page,
    options: RenderOptions,
    resources: Arc<PageResources>,
    renderer: Renderer<'static>,
    opened: crate::Opened,
    colours: Arc<[tinker_pdf_raster::SpotColour]>,
    capped: Option<(usize, usize)>,
    proof: Option<SoftProof>,
    proof_unavailable: Option<RenderWarning>,
    grey: bool,
    unreadable: Option<usize>,
    locked: Vec<String>,
    content: Arc<[Event]>,
    annotations: Arc<[Recorded]>,
    interpreted_missing: Vec<String>,
    interpreted_repairs: Vec<(String, String)>,
    placement: Placement,
    kinds: Kinds,
    /// What the artworks of the page's 3D annotations are read from.
    scenes: Scenes,
    part: Part,
    cursor: tinker_pdf_content::Cursor,
    /// The render controls' filter where it stands in the stream walked.
    filter: tinker_pdf_content::CullState,
    /// Whether the annotation walked now has its scope pushed.
    pushed: bool,
    done: usize,
    total: usize,
}

impl DisplayList {
    /// Starts a render of the page as [`DisplayList::render`] would draw it
    /// with the same `options`, to be drawn a budget of events at a time
    /// ([`ProgressiveRender`]). Drawn whole on the caller, whatever
    /// `options.parallelism` asks.
    ///
    /// A render the list draws the direct way — a list that is not retained,
    /// another usage, layer options whose states are not the list's — is one
    /// event, the page, which the first step draws as [`Page::render`] does.
    /// One through another soft proof than the list's, or simulating
    /// overprint where the list records no colorants, is stepped over the
    /// recording [`DisplayList::render`] replays for it, or under the
    /// no-cache hint drawn whole.
    ///
    /// A second look at a page that has been recorded, begun and given up as the reader goes on:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(&b"20 20 60 60 re f\n".repeat(100)));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let list = page.display_list();
    /// let mut nearer = list.render_progressively(&RenderOptions::at_dpi(288.0));
    /// let progress = nearer.step(10);
    /// assert!(progress.done < progress.total);
    /// drop(nearer);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn render_progressively(&self, options: &RenderOptions) -> ProgressiveRender {
        let serial = RenderOptions {
            parallelism: Parallelism::Serial,
            ..options.clone()
        };
        let whole = || ProgressiveRender {
            state: Progressive::Whole(Box::new(Whole {
                page: self.page.clone(),
                options: serial.clone(),
                drawn: None,
            })),
        };
        if !self.is_retained() || options.usage != self.usage {
            return whole();
        }
        let proof = self.page.proofed(options).proof;
        let inked = crate::simulates_overprint(options, proof.as_ref()) && !self.colorants;
        if (proof != self.proof || inked) && options.no_cache {
            return whole();
        }
        if proof != self.proof {
            return self.through(proof.as_ref()).render_progressively(options);
        }
        if inked {
            return self.inked().render_progressively(options);
        }
        let compared =
            (options.layers != self.layers || self.magnification_moves(options)).then(|| {
                let op = self.page.render_operation(&serial, self.usage);
                let alike = self.states.get() == Some(op.optional(&self.page.doc));
                (op, alike)
            });
        if !compared.as_ref().is_none_or(|(_, alike)| *alike) || !self.parts_replay_alike(options) {
            return whole();
        }
        let shared = compared
            .map(|(op, _)| op.states(&self.page.doc))
            .or_else(|| {
                (!options.layers.overrides.is_empty()).then(|| {
                    self.page
                        .render_operation(&serial, self.usage)
                        .states(&self.page.doc)
                })
            });
        let mut op = self.page.render_operation(&serial, self.usage);
        if let Some(states) = shared {
            op = op.sharing(states);
        }
        let resources = Arc::new(self.resources.for_operation(op));
        ProgressiveRender {
            state: Progressive::Stepped(Box::new(Stepping::begin(self, serial, resources))),
        }
    }
}

impl Page {
    /// Records the page's display list as [`Page::render`] would draw it with
    /// `options` and starts a progressive render of it
    /// ([`DisplayList::render_progressively`]): the same render.
    ///
    /// A page drawn between other work, and stopped as soon as it is wanted no more:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::{CancelToken, RenderOptions};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(&b"20 20 60 60 re f\n".repeat(100)));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let stop = CancelToken::new();
    /// let options = RenderOptions { cancel: Some(stop.clone()), ..RenderOptions::default() };
    /// let mut render = page.render_progressively(&options);
    /// render.step(10);
    /// stop.cancel();
    /// let _ = render.step(10);
    /// assert!(render.is_finished());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn render_progressively(&self, options: &RenderOptions) -> ProgressiveRender {
        let proofed = self.proofed(options);
        let colorants = crate::simulates_overprint(options, proofed.proof.as_ref());
        self.display_list_in(
            options.usage,
            &options.layers,
            options.magnification,
            colorants,
            proofed.proof.as_ref(),
            options.no_cache,
        )
        .render_progressively(options)
    }
}

impl ProgressiveRender {
    /// Draws at most `budget` events and hands back the progress after them;
    /// a step after the last event draws nothing. A cancelled render's next
    /// step draws nothing, counts every event left passed and ends the walk.
    pub fn step(&mut self, budget: usize) -> Progress {
        match &mut self.state {
            Progressive::Stepped(stepping) => stepping.step(budget),
            Progressive::Whole(whole) => {
                if budget > 0 && whole.drawn.is_none() {
                    whole.drawn = Some(whole.page.render(&whole.options));
                }
                self.progress()
            }
        }
    }

    /// How far the render has come.
    #[must_use]
    pub fn progress(&self) -> Progress {
        match &self.state {
            Progressive::Stepped(stepping) => Progress {
                done: stepping.done,
                total: stepping.total,
            },
            Progressive::Whole(whole) => Progress {
                done: usize::from(whole.drawn.is_some()),
                total: 1,
            },
        }
    }

    /// Whether every event is drawn or passed.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        let progress = self.progress();
        progress.done >= progress.total
    }

    /// The page drawn so far, taken through the end a finished render takes
    /// — its format, size and premultiplication — with the warnings met so
    /// far: the renderer's snapshot (`Renderer::snapshot`), a run of images
    /// held back composited onto a copy and every open group closed onto
    /// one. A page drawn whole is its background until the step that draws
    /// it.
    #[must_use]
    pub fn partial(&self) -> Bitmap {
        match &self.state {
            Progressive::Stepped(stepping) => stepping.partial(),
            Progressive::Whole(whole) => whole.drawn.clone().unwrap_or_else(|| {
                whole.page.render(&RenderOptions {
                    content: false,
                    annotations: false,
                    ..whole.options.clone()
                })
            }),
        }
    }

    /// Draws whatever is left and ends exactly as a direct render ends: the
    /// bitmap and warnings [`DisplayList::render`] hands back for the same
    /// options, and so [`Page::render`]'s.
    #[must_use]
    pub fn finish(mut self) -> Bitmap {
        self.step(usize::MAX);
        match self.state {
            Progressive::Stepped(stepping) => stepping.finish(),
            Progressive::Whole(whole) => {
                let Whole {
                    page,
                    options,
                    drawn,
                } = *whole;
                drawn.unwrap_or_else(|| page.render(&options))
            }
        }
    }
}

impl Stepping {
    /// The one pipeline's beginning for `list` at `options`, over
    /// `resources`, and a walk before the first event.
    fn begin(
        list: &DisplayList,
        options: RenderOptions,
        resources: Arc<PageResources>,
    ) -> Stepping {
        let page = list.page.clone();
        let simulation = page.simulation_for(&options);
        let proofed = page.proofed(&options);
        let (inks, colours, capped) = crate::sheet_inks(simulation, proofed.proof.as_ref());
        let grey = resources.operation().hands_back_grey();
        let unreadable = page.unreadable_configuration(&options);
        let locked = page.locked_layers(&options, &resources);
        let shared: Arc<dyn tinker_pdf_render::GlyphSource> = Arc::clone(&resources) as _;
        let (renderer, opened) = crate::open_canvas(
            page.sheet(),
            resources.page_group_space(&page.inner),
            &options,
            None,
            &*resources,
            &inks,
            proofed.proof.as_ref(),
            |canvas, base| Renderer::new_owned(canvas, base, shared),
        );
        let kinds = Kinds::of(&options);
        let placement = list.placement(options.magnification);
        let content: usize = if options.content {
            list.content.len()
        } else {
            0
        };
        let annotations: usize = list
            .annotations
            .iter()
            .filter(|annotation| annotation.is_drawn(kinds))
            .map(|annotation| {
                let calls = annotation.calls(kinds, placement);
                calls.map_or(1, |kept| kept.events.len())
            })
            .sum();
        Stepping {
            page,
            resources,
            renderer,
            opened,
            colours,
            capped,
            proof: proofed.proof,
            proof_unavailable: proofed.unavailable,
            grey,
            unreadable,
            locked,
            content: Arc::clone(&list.content),
            annotations: Arc::clone(&list.annotations),
            interpreted_missing: list.interpreted_missing.clone(),
            interpreted_repairs: list.interpreted_repairs.clone(),
            placement,
            kinds,
            scenes: Scenes::default(),
            part: if options.content {
                Part::Content
            } else {
                Part::Annotation(0)
            },
            options,
            cursor: tinker_pdf_content::Cursor::new(),
            filter: tinker_pdf_content::CullState::default(),
            pushed: false,
            done: 0,
            total: content + annotations,
        }
    }

    /// Walks at most `budget` events, through the render controls' filter
    /// where the options set one, as [`DisplayList::render`]'s replay walks
    /// them: the content's through a filter of its own, then the
    /// annotations' through one, each annotation in its scope.
    fn step(&mut self, budget: usize) -> Progress {
        let mut left = budget;
        while left > 0 {
            let annotation = match self.part {
                Part::Done => break,
                Part::Content => None,
                Part::Annotation(index) => match self.annotations.get(index) {
                    None => {
                        self.part = Part::Done;
                        break;
                    }
                    Some(annotation) if !annotation.is_drawn(self.kinds) => {
                        self.part = Part::Annotation(index + 1);
                        continue;
                    }
                    Some(_) => Some(index),
                },
            };
            let events: &[Event] = match annotation {
                None => &self.content,
                Some(index) => match self.annotations[index].calls(self.kinds, self.placement) {
                    Some(kept) => {
                        if !self.pushed {
                            let scope = self.resources.bind(&kept.scope);
                            self.renderer.push_resources(scope);
                            self.pushed = true;
                        }
                        &kept.events
                    }
                    None => {
                        // One event: its calls are this render's to make.
                        let (cull, black) = (self.options.cull, self.options.black);
                        let mut filter = tinker_pdf_content::Culled::resume(
                            &mut self.renderer,
                            cull,
                            black,
                            std::mem::take(&mut self.filter),
                        );
                        let mut sitting = Sitting {
                            doc: &self.page.doc,
                            provider: self.page.fonts.as_ref(),
                            op: self.resources.operation(),
                            placement: self.placement,
                            asked: self.kinds.artwork,
                            scenes: &mut self.scenes,
                        };
                        let whole = &self.annotations[index];
                        whole.draw(&mut sitting, &self.resources, &mut filter);
                        self.filter = filter.pause();
                        self.done += 1;
                        left -= 1;
                        self.part = Part::Annotation(annotation.unwrap_or(0) + 1);
                        continue;
                    }
                },
            };
            let (cull, black) = (self.options.cull, self.options.black);
            let replayed = if cull.is_none() && black.is_none() {
                self.cursor.step(events, &mut self.renderer, left)
            } else {
                let mut filter = tinker_pdf_content::Culled::resume(
                    &mut self.renderer,
                    cull,
                    black,
                    std::mem::take(&mut self.filter),
                );
                let replayed = self.cursor.step(events, &mut filter, left);
                self.filter = filter.pause();
                replayed
            };
            let walked = replayed.delivered + replayed.skipped;
            self.done += walked;
            left = left.saturating_sub(walked);
            if replayed.cancelled {
                // Nothing more is drawn: the rest is passed, and the walk is
                // done, as a cancelled replay's is.
                if self.pushed {
                    self.renderer.pop_resources();
                    self.pushed = false;
                }
                self.done = self.total;
                self.part = Part::Done;
                break;
            }
            if self.cursor.is_finished(events) {
                match annotation {
                    None => {
                        // What the recording's interpretation met, noted by a
                        // walk of the content that ran to its end.
                        self.resources.note_missing_fonts(&self.interpreted_missing);
                        self.resources
                            .note_repaired_spaces(&self.interpreted_repairs);
                        self.filter = tinker_pdf_content::CullState::default();
                        self.part = Part::Annotation(0);
                    }
                    Some(index) => {
                        if self.pushed {
                            self.renderer.pop_resources();
                            self.pushed = false;
                        }
                        self.filter = tinker_pdf_content::CullState::default();
                        self.part = Part::Annotation(index + 1);
                    }
                }
                self.cursor = tinker_pdf_content::Cursor::new();
            }
        }
        Progress {
            done: self.done,
            total: self.total,
        }
    }

    /// The page drawn so far, through the one pipeline's end.
    fn partial(&self) -> Bitmap {
        let (canvas, warnings, parameters) = self.renderer.snapshot_with_parameters();
        let mut sheeted = crate::sheeted(
            canvas,
            warnings,
            parameters,
            self.opened,
            &*self.resources,
            self.unreadable,
            self.locked.clone(),
        );
        sheeted.met.plates_capped = self.capped;
        let mut layer = crate::end_sheet(
            sheeted,
            &self.options,
            &*self.resources,
            self.proof.as_ref(),
            self.grey,
            Arc::clone(&self.colours),
        );
        layer.met.proof_unavailable = self.proof_unavailable.clone();
        layer.into_bitmap()
    }

    /// The render ended through the one pipeline's end.
    fn finish(self) -> Bitmap {
        let Stepping {
            options,
            resources,
            mut renderer,
            opened,
            colours,
            capped,
            proof,
            proof_unavailable,
            grey,
            unreadable,
            locked,
            pushed,
            ..
        } = self;
        if pushed {
            renderer.pop_resources();
        }
        let mut sheeted = crate::close_canvas(
            renderer,
            opened,
            &*resources,
            crate::stats::Draws::Counted,
            unreadable,
            locked,
        );
        sheeted.met.plates_capped = capped;
        let mut layer = crate::end_sheet(
            sheeted,
            &options,
            &*resources,
            proof.as_ref(),
            grey,
            colours,
        );
        layer.met.proof_unavailable = proof_unavailable;
        layer.into_bitmap()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tinker_pdf_color::Function;
    use tinker_pdf_content::{
        BlackPointCompensation, BlendMode, Event, GraphicsState, Halftone, RenderingIntent,
        SpotFunction, StoredParameters, Transfer,
    };

    use crate::Document;

    /// A document whose pages share one indirect `/Resources` (object 3)
    /// holding `states` as its `/ExtGState`, and a transparency group form
    /// (object 4) a soft mask can name. Page `i` is 40 x 40 and draws
    /// `contents[i]`.
    fn document(states: &str, extra: &[String], contents: &[&str]) -> Vec<u8> {
        document_in(&format!("<< /ExtGState << {states} >> >>"), extra, contents)
    }

    /// [`document`], with `resources` as object 3 as written.
    fn document_in(resources: &str, extra: &[String], contents: &[&str]) -> Vec<u8> {
        let first = 5 + extra.len();
        let kids: Vec<String> = (0..contents.len())
            .map(|i| format!("{} 0 R", first + 2 * i))
            .collect();
        let mask = "1 g 0 0 20 40 re f";
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            format!(
                "<< /Type /Pages /Count {} /Kids [{}] >>",
                contents.len(),
                kids.join(" ")
            ),
            resources.to_string(),
            format!(
                "<< /Type /XObject /Subtype /Form /BBox [0 0 40 40] \
                 /Group << /S /Transparency /CS /DeviceGray >> /Length {} >>\n\
                 stream\n{mask}\nendstream",
                mask.len()
            ),
        ];
        objects.extend(extra.iter().cloned());
        for (i, content) in contents.iter().enumerate() {
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources 3 0 R \
                 /Contents {} 0 R >>",
                first + 1 + 2 * i
            ));
            objects.push(format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ));
        }
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (i, object) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    /// Each page's recording.
    fn recordings(states: &str, contents: &[&str]) -> Vec<Vec<Event>> {
        recordings_with(states, &[], contents)
    }

    /// Each page's recording, with `extra` as objects 5 onwards.
    fn recordings_with(states: &str, extra: &[String], contents: &[&str]) -> Vec<Vec<Event>> {
        recordings_of(document(states, extra, contents))
    }

    /// Each page's recording of `bytes`.
    fn recordings_of(bytes: Vec<u8>) -> Vec<Vec<Event>> {
        let doc = Document::open(bytes).expect("the document opens");
        (0..doc.page_count())
            .map(|i| {
                let list = doc.page(i).expect("a page").display_list();
                assert!(list.is_retained(), "page {i} is retained");
                list.content().to_vec()
            })
            .collect()
    }

    /// Where two recordings part, with both events, or `None` when they are
    /// equal.
    fn parting(a: &[Event], b: &[Event]) -> Option<String> {
        if a == b {
            return None;
        }
        let at = a
            .iter()
            .zip(b)
            .position(|(x, y)| x != y)
            .unwrap_or(a.len().min(b.len()));
        Some(format!(
            "they part at event {at} of {} and {}: {:?} against {:?}",
            a.len(),
            b.len(),
            a.get(at),
            b.get(at)
        ))
    }

    /// The states of the painting events, in order.
    fn painted(events: &[Event]) -> Vec<&GraphicsState> {
        events
            .iter()
            .filter_map(|event| match event {
                Event::FillPath { state, .. } | Event::StrokePath { state, .. } => state.as_deref(),
                _ => None,
            })
            .collect()
    }

    /// **A `gs` and its operator twin record the same events**, on two pages
    /// of one document sharing one `/Resources`; `/CA`, `/ca`, `/BM` and
    /// `/SMask` record their pinned values; and each stored key's recorded
    /// value is the dictionary's, kept through a later `gs` that omits it and
    /// restored by `Q`.
    #[test]
    fn gs_twins_record_the_same_events() {
        let twins = [
            ("/LW 3", "3 w"),
            ("/LW -1", "-1 w"),
            ("/LC 1", "1 J"),
            ("/LC 7", "7 J"),
            ("/LJ 2", "2 j"),
            ("/ML 1", "1 M"),
            ("/ML 0.5", "0.5 M"),
            ("/D [[3 2] 1]", "[3 2] 1 d"),
            ("/D [[0 0] 0]", "[0 0] 0 d"),
            ("/D [[-1 2] 0]", "[-1 2] 0 d"),
            ("/RI /Perceptual", "/Perceptual ri"),
            ("/RI /Vivid", "/Vivid ri"),
            ("/FL 5", "5 i"),
        ];
        let stroke = "0 0 1 RG 6 6 m 20 34 l 34 6 l S";
        let mut states = String::new();
        let mut pages = Vec::new();
        for (index, (entry, operator)) in twins.iter().enumerate() {
            states.push_str(&format!("/S{index} << {entry} >> "));
            pages.push(format!("q /S{index} gs {stroke} Q {stroke}"));
            pages.push(format!("q {operator} {stroke} Q {stroke}"));
        }
        // Table 58: an absent `/op` takes `/OP`'s value.
        states.push_str("/OPOnly << /OP true >> /OPBoth << /OP true /op true >> ");
        pages.push(format!("/OPOnly gs {stroke}"));
        pages.push(format!("/OPBoth gs {stroke}"));
        let contents: Vec<&str> = pages.iter().map(String::as_str).collect();
        let recorded = recordings(&states, &contents);
        for (index, pair) in recorded.chunks(2).enumerate() {
            let label = twins.get(index).map_or("/OP alone", |(entry, _)| entry);
            assert!(
                parting(&pair[0], &pair[1]).is_none(),
                "{label}: {}",
                parting(&pair[0], &pair[1]).unwrap_or_default()
            );
        }

        // A font set by `gs` records the events its `Tf` twin records: the
        // state gives the object the name `/Font` binds it to, so every glyph
        // carries the same id and every state the same name. A page whose
        // `/Font` does not name the object differs in exactly those two: its
        // glyphs carry the reserved name's id and its states that name.
        let helvetica = ["<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string()];
        let show = "5 5 Td (Hi) Tj ET";
        let named = recordings_of(document_in(
            "<< /Font << /F1 5 0 R >> /ExtGState << /G << /Font [5 0 R 12] >> >> >>",
            &helvetica,
            &[&format!("BT /F1 12 Tf {show}"), &format!("/G gs BT {show}")],
        ));
        assert!(
            parting(&named[0], &named[1]).is_none(),
            "/Font: {}",
            parting(&named[0], &named[1]).unwrap_or_default()
        );
        let glyphs = |events: &[Event]| -> Vec<(u64, Option<Vec<u8>>, f64)> {
            events
                .iter()
                .filter_map(|event| match event {
                    Event::ShowGlyph { glyph, state } => state
                        .as_deref()
                        .map(|state| (glyph.font_id, state.text.font.clone(), state.text.size)),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(glyphs(&named[1]).len(), 2, "both glyphs are shown");
        let unnamed = recordings_of(document_in(
            "<< /ExtGState << /G << /Font [5 0 R 12] >> >> >>",
            &helvetica,
            &[&format!("/G gs BT {show}")],
        ));
        let reserved = 1u64 << 63 | 5 << 16;
        assert_eq!(
            glyphs(&unnamed[0]),
            vec![(reserved, Some(b"\x005 0".to_vec()), 12.0); 2],
            "the reserved name and its id"
        );
        let normalise = |events: &[Event]| -> Vec<Event> {
            events
                .iter()
                .cloned()
                .map(|mut event| {
                    if let Event::ShowGlyph { glyph, state } = &mut event {
                        glyph.font_id = 0;
                        if let Some(state) = state.as_deref_mut() {
                            state.text.font = None;
                        }
                    }
                    event
                })
                .collect()
        };
        assert_eq!(
            normalise(&unnamed[0]),
            normalise(&named[0]),
            "the reserved name's page differs from its twin in the id and the name alone"
        );

        // The four keys with no operator, against their pins.
        let states = "/StrokeHalf << /CA 0.5 >> /FillHalf << /ca 0.5 >> \
                      /Multiply << /BM /Multiply >> \
                      /Mask << /SMask << /S /Luminosity /G 4 0 R >> >> /Unmask << /SMask /None >>";
        let pages = [
            "/StrokeHalf gs 0 0 1 RG 5 20 m 35 20 l S",
            "/FillHalf gs 0 0 1 rg 10 10 20 20 re f",
            "/Multiply gs 0.5 g 10 10 20 20 re f",
            "/Mask gs 0 0 1 rg 0 0 40 40 re f /Unmask gs 0 0 40 40 re f",
        ];
        let recorded = recordings(states, &pages);
        let stroked = painted(&recorded[0]);
        assert_eq!((stroked[0].stroke_alpha, stroked[0].fill_alpha), (0.5, 1.0));
        let filled = painted(&recorded[1]);
        assert_eq!((filled[0].fill_alpha, filled[0].stroke_alpha), (0.5, 1.0));
        assert_eq!(painted(&recorded[2])[0].blend, BlendMode::Multiply);
        let masked = &recorded[3];
        let mask = masked.iter().find_map(|event| match event {
            Event::BeginSoftMask { mask, entered, .. } => Some((mask, *entered)),
            _ => None,
        });
        let (mask, entered) = mask.expect("the `gs` offered its mask group");
        assert!(entered && mask.luminosity);
        assert_eq!((mask.backdrop, mask.transfer), (None, None));
        assert_eq!(mask.form.bbox, Some([0.0, 0.0, 40.0, 40.0]));
        assert_eq!(mask.form.stream, 4 << 16, "`/G` is object 4");
        assert!(
            masked
                .iter()
                .any(|event| matches!(event, Event::ClearSoftMask)),
            "`/SMask /None` clears the mask"
        );

        // Every stored key, kept through a `gs` that omits it and restored by
        // `Q`.
        let states = "/Stored << /SM 0.5 /SA true /OP true /OPM 1 /AIS true /TK false \
                      /UseBlackPtComp /ON /RI /Saturation /FL 3 >> /Width << /LW 2 >>";
        let fill = "0 0 1 1 re f";
        let page = format!("q /Stored gs {fill} /Width gs {fill} Q {fill}");
        let recorded = recordings(states, &[&page]);
        let fills = painted(&recorded[0]);
        let expected = StoredParameters {
            rendering_intent: RenderingIntent::Saturation,
            black_point_compensation: BlackPointCompensation::On,
            stroke_overprint: true,
            fill_overprint: true,
            overprint_mode: 1,
            alpha_is_shape: true,
            text_knockout: false,
            flatness: Some(3.0),
            smoothness: Some(0.5),
            stroke_adjustment: Some(true),
            ..StoredParameters::INITIAL
        };
        assert_eq!(fills[0].stored_parameters(), &expected);
        assert_eq!(
            fills[1].stored_parameters(),
            &expected,
            "a `gs` that omits a key leaves it"
        );
        assert_eq!(fills[1].line_width, 2.0);
        assert!(fills[2].stored.is_none(), "`Q` restores the initial values");
        assert_eq!(fills[2].stored_parameters(), &StoredParameters::INITIAL);
    }

    /// **Every function key is stored as the dictionary writes it**: each
    /// recorded function evaluates as the test evaluates the dictionary's, a
    /// sampled one included; the second spelling wins when both are written;
    /// `/Default` restores the initial value; a key the table does not admit
    /// is absent; and a `gs` that omits a key and a `Q` behave as for the
    /// scalar keys. Four references to one function share one reading.
    #[test]
    fn every_function_key_is_stored() {
        // Object 5 samples a curve through 0, 64 and 255; object 6 is
        // `1 - x` as a calculator.
        let samples = "0040FF>";
        let calculator = "{ 1 exch sub }";
        let extra = [
            format!(
                "<< /FunctionType 0 /Domain [0 1] /Range [0 1] /Size [3] /BitsPerSample 8 \
                 /Filter /ASCIIHexDecode /Length {} >>\nstream\n{samples}\nendstream",
                samples.len()
            ),
            format!(
                "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Length {} >>\n\
                 stream\n{calculator}\nendstream",
                calculator.len()
            ),
        ];
        let squared = "<< /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 2 >>";
        let cubed = "<< /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 3 >>";
        let states = format!(
            "/TR << /TR 5 0 R >> /TRFour << /TR [6 0 R 6 0 R 6 0 R 6 0 R] >> \
             /TRIdentity << /TR /Identity >> /TRBoth << /TR 6 0 R /TR2 5 0 R >> \
             /TR2Default << /TR2 /Default >> /TRWrong << /TR /Default >> \
             /BG << /BG {squared} >> /BGBoth << /BG {squared} /BG2 {cubed} >> \
             /BG2Default << /BG2 /Default >> /UCR << /UCR 6 0 R >> \
             /UCRBoth << /UCR 6 0 R /UCR2 5 0 R >> /UCR2Default << /UCR2 /Default >> \
             /Width << /LW 2 >>"
        );
        let f = "0 0 1 1 re f";
        let page = format!(
            "q /TR gs /BG gs /UCR gs {f} /Width gs {f} /TRWrong gs {f} Q {f} \
             /TRFour gs {f} /TRIdentity gs {f} /TRBoth gs /BGBoth gs /UCRBoth gs {f} \
             /TR2Default gs /BG2Default gs /UCR2Default gs {f}"
        );
        let recorded = recordings_with(&states, &extra, &[&page]);
        let fills = painted(&recorded[0]);
        assert_eq!(fills.len(), 8);

        // The dictionary's functions, as the test evaluates them.
        let at = [0.0, 0.25, 0.5, 0.75, 1.0];
        let sampled = |x: f64| {
            let s = [0.0, 64.0, 255.0];
            let e = x * 2.0;
            let i = (e.floor() as usize).min(1);
            (s[i] + (e - i as f64) * (s[i + 1] - s[i])) / 255.0
        };
        let holds = |function: &Function, expected: &dyn Fn(f64) -> f64| {
            at.iter().all(|&x| {
                let got = function.eval(&[x]).first().copied().unwrap_or(f64::NAN);
                (got - expected(x)).abs() < 1e-9
            })
        };
        let one = |transfer: &Option<Transfer>| match transfer {
            Some(Transfer::One(function)) => Arc::clone(function),
            other => panic!("one transfer function was written, and {other:?} recorded"),
        };

        let set = fills[0].stored_parameters();
        assert!(holds(&one(&set.transfer), &sampled), "/TR, sampled");
        let generation = set.black_generation.as_deref().expect("/BG is stored");
        assert!(holds(generation, &|x| x * x), "/BG");
        let removal = set.undercolor_removal.as_deref().expect("/UCR is stored");
        assert!(holds(removal, &|x| 1.0 - x), "/UCR, a calculator");
        assert_eq!(fills[1].stored_parameters(), set, "a `gs` that omits them");
        assert_eq!(
            fills[2].stored_parameters(),
            set,
            "`/TR /Default` is not a value `/TR` admits, so it is absent"
        );
        assert!(fills[3].stored.is_none(), "`Q` restores the initial values");

        match &fills[4].stored_parameters().transfer {
            Some(Transfer::Four(four)) => {
                assert!(holds(&four[0], &|x| 1.0 - x));
                assert!(
                    four.iter().all(|function| Arc::ptr_eq(function, &four[0])),
                    "one object, read once"
                );
            }
            other => panic!("four functions were written, and {other:?} recorded"),
        }
        assert_eq!(
            fills[5].stored_parameters().transfer,
            Some(Transfer::Identity)
        );

        let both = fills[6].stored_parameters();
        assert!(holds(&one(&both.transfer), &sampled), "/TR2 over /TR");
        let generation = both.black_generation.as_deref().expect("/BG2 is stored");
        assert!(holds(generation, &|x| x * x * x), "/BG2 over /BG");
        let removal = both.undercolor_removal.as_deref().expect("/UCR2 is stored");
        assert!(holds(removal, &sampled), "/UCR2 over /UCR");

        assert_eq!(
            fills[7].stored_parameters(),
            &StoredParameters::INITIAL,
            "`/Default` restores each"
        );
    }

    /// **Every halftone key is stored as the dictionary or stream writes it**:
    /// a halftone of each type records its type and parameters, a threshold
    /// array by its stream, a type 5's entries per colorant; a halftone of the
    /// wrong shape is absent; `/Default` restores the initial value; `/HTO`
    /// records its origin; and a `gs` that omits a key and a `Q` behave as
    /// for the scalar keys.
    #[test]
    fn every_halftone_key_is_stored() {
        let stream = |dict: &str, data: &str| {
            format!(
                "<< {dict} /Filter /ASCIIHexDecode /Length {} >>\nstream\n{data}\nendstream",
                data.len()
            )
        };
        // Objects 5 to 9: a type 6, a type 10 and a type 16 halftone, a
        // transfer function and a spot function.
        let extra = [
            stream("/HalftoneType 6 /Width 2 /Height 2", "004080C0>"),
            stream("/HalftoneType 10 /Xsquare 1 /Ysquare 1", "0080>"),
            stream(
                "/HalftoneType 16 /Width 1 /Height 1 /Width2 1 /Height2 1 /TransferFunction 8 0 R",
                "00008000>",
            ),
            "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Length 14 >>\n\
             stream\n{ 1 exch sub }\nendstream"
                .to_string(),
            "<< /FunctionType 4 /Domain [-1 1 -1 1] /Range [-1 1] /Length 39 >>\n\
             stream\n{ dup mul exch dup mul add 1 exch sub }\nendstream"
                .to_string(),
        ];
        let screen = "<< /HalftoneType 1 /Frequency 60 /Angle 45 /SpotFunction /Round >>";
        let states = format!(
            "/Screen << /HT {screen} >> \
             /SpotFunction << /HT << /HalftoneType 1 /Frequency 85 /Angle 15 \
               /SpotFunction 9 0 R /AccurateScreens true /TransferFunction /Identity >> >> \
             /SpotNames << /HT << /HalftoneType 1 /Frequency 60 /Angle 0 \
               /SpotFunction [/Vivid /Ellipse] >> >> \
             /Type6 << /HT 5 0 R >> /Type10 << /HT 6 0 R >> /Type16 << /HT 7 0 R >> \
             /Type5 << /HT << /HalftoneType 5 /Default {screen} /Cyan 5 0 R >> >> \
             /NoDefault << /HT << /HalftoneType 5 /Cyan 5 0 R >> >> \
             /Nested << /HT << /HalftoneType 5 /Default << /HalftoneType 5 /Default {screen} >> >> >> \
             /NoFrequency << /HT << /HalftoneType 1 /Angle 45 /SpotFunction /Round >> >> \
             /Default << /HT /Default >> /Origin << /HTO [3 4] >> /Width << /LW 2 >>"
        );
        let f = "0 0 1 1 re f";
        let page = format!(
            "q /Screen gs /Origin gs {f} /Width gs {f} /NoFrequency gs {f} /NoDefault gs {f} \
             /Nested gs {f} Q {f} /SpotFunction gs {f} /SpotNames gs {f} /Type6 gs {f} \
             /Type10 gs {f} /Type16 gs {f} /Type5 gs {f} /Default gs {f}"
        );
        let recorded = recordings_with(&states, &extra, &[&page]);
        let fills = painted(&recorded[0]);
        assert_eq!(fills.len(), 13);
        let halftone = |at: usize| fills[at].stored_parameters().halftone.clone();
        let round = Halftone::Screen {
            frequency: 60.0,
            angle: 45.0,
            spot: SpotFunction::Names(vec![b"Round".to_vec()]),
            accurate: false,
            transfer: None,
        };

        assert_eq!(halftone(0).as_deref(), Some(&round), "type 1, by name");
        assert_eq!(
            fills[0].stored_parameters().halftone_origin,
            Some([3.0, 4.0])
        );
        for (at, what) in [
            (1, "a `gs` that omits it"),
            (2, "a type 1 with no /Frequency, absent"),
            (3, "a type 5 with no /Default, absent"),
            (4, "a type 5 inside a type 5, absent"),
        ] {
            assert_eq!(
                fills[at].stored_parameters(),
                fills[0].stored_parameters(),
                "{what}"
            );
        }
        assert!(fills[5].stored.is_none(), "`Q` restores the initial values");

        match halftone(6).as_deref() {
            Some(Halftone::Screen {
                frequency,
                angle,
                spot: SpotFunction::Function(spot),
                accurate,
                transfer,
            }) => {
                assert_eq!((*frequency, *angle, *accurate), (85.0, 15.0, true));
                assert_eq!(transfer, &Some(Transfer::Identity));
                assert_eq!(spot.eval(&[0.5, 0.5]), vec![0.5], "1 - x^2 - y^2");
            }
            other => panic!("a type 1 with a spot function, and {other:?} recorded"),
        }
        assert_eq!(
            halftone(7).as_deref(),
            Some(&Halftone::Screen {
                frequency: 60.0,
                angle: 0.0,
                spot: SpotFunction::Names(vec![b"Vivid".to_vec(), b"Ellipse".to_vec()]),
                accurate: false,
                transfer: None,
            }),
            "names in order of preference, as written"
        );
        assert_eq!(
            halftone(8).as_deref(),
            Some(&Halftone::Threshold {
                width: 2,
                height: 2,
                thresholds: 5 << 16,
                transfer: None,
            })
        );
        assert_eq!(
            halftone(9).as_deref(),
            Some(&Halftone::Squares {
                xsquare: 1,
                ysquare: 1,
                thresholds: 6 << 16,
                transfer: None,
            })
        );
        match halftone(10).as_deref() {
            Some(Halftone::Threshold16 {
                width: 1,
                height: 1,
                second: Some((1, 1)),
                thresholds,
                transfer: Some(Transfer::One(transfer)),
            }) => {
                assert_eq!(*thresholds, 7 << 16);
                assert_eq!(transfer.eval(&[0.25]), vec![0.75]);
            }
            other => panic!("a type 16 of two rectangles, and {other:?} recorded"),
        }
        assert_eq!(
            halftone(11).as_deref(),
            Some(&Halftone::Colorants(vec![
                (b"Default".to_vec(), round.clone()),
                (
                    b"Cyan".to_vec(),
                    Halftone::Threshold {
                        width: 2,
                        height: 2,
                        thresholds: 5 << 16,
                        transfer: None,
                    }
                ),
            ]))
        );
        assert_eq!(
            fills[12].stored_parameters(),
            &StoredParameters::INITIAL,
            "`/HT /Default` restores the initial value"
        );
    }
}

#[cfg(test)]
mod band_tests {
    use super::*;
    use crate::Document;

    /// A view of `height` rows at row `y`, 50 wide.
    fn view(y: u32, height: u32) -> PixelRegion {
        PixelRegion::new(0, y, 50, height)
    }

    /// With no run anywhere, the cuts are the even rows `round(k × height ÷ n)`
    /// from the view's top, half up, and a run of one row, which no cut can
    /// fall strictly inside, moves none of them.
    #[test]
    fn cuts_fall_evenly_where_no_run_stands() {
        assert_eq!(cuts(&[], view(0, 100), 4), vec![25, 50, 75]);
        // round(10 / 3) and round(20 / 3), from row 7.
        assert_eq!(cuts(&[], view(7, 10), 3), vec![10, 14]);
        // round(5 / 2) is 3, half up.
        assert_eq!(cuts(&[], view(0, 5), 2), vec![3]);
        assert_eq!(cuts(&[], view(0, 4), 4), vec![1, 2, 3], "a band a row");
        assert!(cuts(&[], view(0, 9), 1).is_empty(), "one band, no cut");
        // Row 24 alone holds no cut inside it; rows 50 and 51 hold only 51.
        assert_eq!(
            cuts(&[(24, 25), (50, 52)], view(0, 100), 4),
            vec![25, 50, 75]
        );
    }

    /// A cut that would fall strictly inside a run moves to the nearer of the
    /// rows just outside it — the run's first row, or the row past its last —
    /// the lower of two as near; the others stay where they were.
    #[test]
    fn a_cut_moves_to_the_nearest_row_no_run_spans() {
        // Rows 20 to 29: 25 is inside, 20 and 30 are five away each.
        assert_eq!(cuts(&[(20, 30)], view(0, 100), 4), vec![20, 50, 75]);
        // Rows 22 to 29: 22 is three away, 30 five.
        assert_eq!(cuts(&[(22, 30)], view(0, 100), 4), vec![22, 50, 75]);
        // Rows 18 to 27: 28 is three away, 18 seven.
        assert_eq!(cuts(&[(18, 28)], view(0, 100), 4), vec![28, 50, 75]);
        // A view starting below the page's top: its rows are the page's.
        assert_eq!(cuts(&[(60, 70)], view(40, 40), 2), vec![60]);
    }

    /// Runs that overlap or abut block their rows as one; a cut keeps between
    /// the cut before it and the next cut's own row, taking the farther free
    /// row where the nearer is outside them, and is dropped where both are;
    /// and a run over every row leaves no cut at all — the view drawn whole.
    #[test]
    fn a_cut_keeps_between_its_neighbours_or_is_dropped() {
        // Rows 10 to 39 and 39 to 69 block 11 to 68 as one: 25 moves to 10,
        // 50 to 70, and 75 is free.
        assert_eq!(
            cuts(&[(10, 40), (39, 70)], view(0, 100), 4),
            vec![10, 70, 75]
        );
        // 50 inside rows 45 to 79 moves to 45, the nearer; 75 inside them
        // moves to 80, the nearer, which is past 45.
        assert_eq!(cuts(&[(45, 80)], view(0, 100), 4), vec![25, 45, 80]);
        // 25 inside rows 20 to 79 moves to 20; 50 has 20, not past the cut
        // before it, and 80, past 75, its neighbour: dropped; 75 moves to 80.
        assert_eq!(cuts(&[(20, 80)], view(0, 100), 4), vec![20, 80]);
        assert_eq!(
            bands_of(view(0, 100), &[20, 80]),
            vec![view(0, 20), view(20, 60), view(80, 20)],
            "the run in a band of its own"
        );
        // A run over every row: each cut's free rows are the view's own
        // edges, which no cut may be.
        assert!(cuts(&[(0, 100)], view(0, 100), 4).is_empty());
        assert_eq!(bands_of(view(0, 100), &[]), vec![view(0, 100)]);
    }

    /// The bands of a view tile it, top to bottom, the whole width each.
    #[test]
    fn the_bands_tile_the_view() {
        let region = PixelRegion::new(13, 40, 21, 60);
        let bands = bands_of(region, &[55, 61, 99]);
        assert_eq!(
            bands,
            vec![
                PixelRegion::new(13, 40, 21, 15),
                PixelRegion::new(13, 55, 21, 6),
                PixelRegion::new(13, 61, 21, 38),
                PixelRegion::new(13, 99, 21, 1),
            ]
        );
        let rows: u32 = bands.iter().map(|band| band.height).sum();
        assert_eq!(rows, region.height);
    }

    /// A document of one 100 by 100 page drawing `content`, whose `/Im` is a
    /// one-sample grey image.
    fn page_drawing(content: &str) -> Vec<u8> {
        format!(
            "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100]\n\
   /Resources << /XObject << /Im 5 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray \
   /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length 3 >>\nstream\n40>\nendstream\nendobj\n\
trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
            content.len()
        )
        .into_bytes()
    }

    /// The runs a list's planner reads: image draws one after another, a `q`
    /// and a `Q` between them, are one sequence over their rows; a fill ends
    /// one; a single draw is no run; and the rows are the page's at the
    /// render's scale.
    #[test]
    fn the_runs_are_what_the_renderer_holds() {
        let content = "q 20 0 0 10 0 80 cm /Im Do Q q 20 0 0 10 30 60 cm /Im Do Q \
                       0 0 1 1 re f \
                       q 20 0 0 10 0 30 cm /Im Do Q \
                       0 0 1 1 re f \
                       q 20 0 0 5 0 10 cm /Im Do Q q 20 0 0 5 30 0 cm /Im Do Q \
                       q 20 0 0 5 60 20 cm /Im Do Q";
        let document = Document::open(page_drawing(content)).expect("it opens");
        let page = document.page(0).expect("a page");
        let list = page.display_list();
        let runs = |scale: f64| {
            let options = RenderOptions {
                scale,
                ..RenderOptions::default()
            };
            let View {
                applied,
                full_width,
                full_height,
                ..
            } = page.view(&options, None);
            list.image_runs(&options, &page.base_at(applied), (full_width, full_height))
        };
        // Rows from the top: the first two images over rows 10 to 39, the
        // lone one none, the last three over rows 75 to 99.
        assert_eq!(runs(1.0), vec![(10, 40), (75, 100)]);
        assert_eq!(runs(2.0), vec![(20, 80), (150, 200)]);
    }

    /// The runs of an annotation's images are where the render draws them: that has
    /// them by their calls where nothing moves the annotation, and where `/NoZoom` or
    /// `/NoRotate` does, about its upper left corner, there and a row more on either
    /// side. The calls are events one by one in the first, and one event in the other.
    #[test]
    fn the_runs_of_an_annotation_are_where_it_is_placed() {
        // Two images, one under the other, from 10 to 30 below the corner at (20, 80).
        let look = "q 40 0 0 10 0 20 cm /Im Do Q q 40 0 0 10 0 10 cm /Im Do Q";
        let page = |rotation: u16| {
            format!(
                "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Rotate {rotation}\n\
   /Annots [4 0 R] >>\nendobj\n\
4 0 obj\n<< /Type /Annot /Subtype /Square /F 28 /Rect [20 40 60 80] /AP << /N 5 0 R >> >>\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 40 40]\n\
   /Resources << /XObject << /Im 6 0 R >> >> /Length {} >>\nstream\n{look}\nendstream\nendobj\n\
6 0 obj\n<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray \
   /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length 3 >>\nstream\n40>\nendstream\nendobj\n\
trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n",
                look.len()
            )
            .into_bytes()
        };
        for (rotation, magnification, run) in [
            (0, 1.0, (30, 50)),
            (0, 2.0, (24, 36)),
            (0, 0.5, (39, 81)),
            (90, 1.0, (29, 51)),
            (90, 2.0, (24, 36)),
        ] {
            let document = Document::open(page(rotation)).expect("it opens");
            let page = document.page(0).expect("a page");
            let list = page.display_list();
            let options = RenderOptions {
                magnification,
                ..RenderOptions::default()
            };
            let view = page.view(&options, None);
            let base = page.base_at(view.applied);
            let runs = list.image_runs(&options, &base, (view.full_width, view.full_height));
            let what = format!("/Rotate {rotation} at {magnification}");
            assert_eq!(runs, vec![run], "{what}");
            let calls = list.annotation_layers()[0].kept.events.len();
            let is_moved = (rotation, magnification) != (0, 1.0);
            let render = list.render_progressively(&options);
            let events = if is_moved { 1 } else { calls };
            assert_eq!(render.progress().total, events, "{what}: {calls} calls");
        }
    }

    /// A band's render met with its stamps, for the merge.
    fn band(
        renderer: Vec<RenderWarning>,
        met: Vec<Stamp>,
        damaged: Vec<((&str, &str), Stamp)>,
    ) -> BandMet {
        BandMet {
            met: Met {
                renderer,
                missing_fonts: false,
                refused: Vec::new(),
                damaged: damaged
                    .iter()
                    .map(|((name, reason), _)| (name.to_string(), reason.to_string()))
                    .collect(),
                repaired: Vec::new(),
                reduced: Vec::new(),
                scaled_down: None,
                clamped: None,
                unreadable_configuration: None,
                locked: Vec::new(),
                plates_capped: None,
                proof_unavailable: None,
            },
            stamps: Stamps {
                met,
                damaged: damaged.iter().map(|(_, stamp)| *stamp).collect(),
                repaired: Vec::new(),
                reduced: Vec::new(),
            },
        }
    }

    fn unsupported(codec: &str) -> RenderWarning {
        RenderWarning::UnsupportedImage {
            codec: codec.to_string(),
        }
    }

    /// **The bands' warnings are the page's.** A warning two bands met is
    /// kept once, at the earlier call, and the warnings are ordered by the
    /// call each was first met at — so a band below that met the page's first
    /// warning, and a band above that met only its second, merge into the
    /// page's order; what the renderers added at the end follows, in the
    /// order a render adds it, each once; then the facade's, by the same
    /// rule, and the page's own scale and region.
    #[test]
    fn warnings_merge_in_the_order_the_page_met_them() {
        let top = band(
            vec![unsupported("NotJpeg"), RenderWarning::RecursiveContent],
            vec![(9, 0)],
            vec![(("HeadCut", "truncated"), (9, 0))],
        );
        let bottom = band(
            vec![
                unsupported("JBIG2Decode"),
                unsupported("NotJpeg"),
                RenderWarning::UnreadableFont,
                RenderWarning::RecursiveContent,
            ],
            vec![(4, 0), (9, 0)],
            vec![
                (("FootCut", "truncated"), (4, 0)),
                (("HeadCut", "truncated"), (9, 0)),
            ],
        );
        let region = PixelRegion::new(0, 0, 500, 500);
        let applied = PixelRegion::new(0, 0, 100, 120);
        let warnings = merged(&[top, bottom], Some((8.0, 4.0)), Some((region, applied)));
        assert_eq!(
            warnings,
            vec![
                unsupported("JBIG2Decode"),
                unsupported("NotJpeg"),
                RenderWarning::UnreadableFont,
                RenderWarning::RecursiveContent,
                RenderWarning::DamagedImage {
                    name: "FootCut".to_string(),
                    reason: "truncated".to_string(),
                },
                RenderWarning::DamagedImage {
                    name: "HeadCut".to_string(),
                    reason: "truncated".to_string(),
                },
                RenderWarning::PageScaledDown {
                    requested: 8.0,
                    applied: 4.0,
                },
                RenderWarning::RegionClamped {
                    requested: region,
                    applied,
                },
            ]
        );

        // Two warnings one call met keep that call's order; one a band met at
        // an earlier call keeps the earlier; and a font the resources missed,
        // said by one band, is said once where no renderer said it.
        let one = band(
            vec![unsupported("a"), unsupported("b")],
            vec![(3, 0), (3, 1)],
            vec![],
        );
        let mut other = band(
            vec![unsupported("a"), unsupported("b")],
            vec![(1, 0), (3, 0)],
            vec![],
        );
        other.met.missing_fonts = true;
        assert_eq!(
            merged(&[one, other], None, None),
            vec![
                unsupported("a"),
                unsupported("b"),
                RenderWarning::UnreadableFont
            ]
        );
    }

    /// **The images the bands drew reduced are the page's, each once**: an
    /// image two bands drew from a decode the budget reduced is said once,
    /// at the earlier call either met it at, and the reduced images follow
    /// the damaged ones, in the order the page met them.
    #[test]
    fn reduced_images_merge_in_the_order_the_page_met_them() {
        let reduced = |entries: Vec<((&str, u32), Stamp)>, damaged| {
            let mut part = band(Vec::new(), Vec::new(), damaged);
            part.met.reduced = entries
                .iter()
                .map(|((name, factor), _)| (name.to_string(), *factor))
                .collect();
            part.stamps.reduced = entries.iter().map(|(_, stamp)| *stamp).collect();
            part
        };
        let top = reduced(
            vec![(("Photo", 2), (7, 0))],
            vec![(("Scan", "truncated"), (9, 0))],
        );
        let bottom = reduced(vec![(("Map", 8), (2, 0)), (("Photo", 2), (5, 0))], vec![]);
        let said = |name: &str, factor| RenderWarning::ReducedImage {
            name: name.to_string(),
            factor,
        };
        assert_eq!(
            merged(&[top, bottom], None, None),
            vec![
                RenderWarning::DamagedImage {
                    name: "Scan".to_string(),
                    reason: "truncated".to_string(),
                },
                said("Map", 8),
                said("Photo", 2),
            ]
        );
    }

    // ---- the render controls on every door (RC-12.3) ------------------------

    use tinker_pdf_content::{Answers, Black, Cull, Culled, RecordingDevice};

    /// Liberation Serif, the face [`controls_page`]'s text is embedded in.
    const SERIF: &[u8] =
        include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSerif-Regular.ttf");

    /// A stream object of `dict` holding `data`.
    fn controls_stream(dict: &str, data: &[u8]) -> Vec<u8> {
        let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
        out.extend_from_slice(data);
        out.extend_from_slice(b"\nendstream");
        out
    }

    /// A file of `objects`, numbered from 1, the first the catalog.
    fn controls_file(objects: &[Vec<u8>]) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::with_capacity(objects.len());
        for (index, object) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            out.extend_from_slice(object);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    /// One piece of [`CELL`]: an operator that draws nothing, a call of a
    /// class, or the colour a class's calls are painted in.
    enum Piece {
        Op(&'static str),
        Call(tinker_pdf_content::cull::Class, &'static str),
        Colour(tinker_pdf_content::cull::Class, &'static str),
    }

    /// The tiling cell of [`controls_page`], 20 points square: a glyph, a
    /// fill, an image under a clip and a shading under another.
    const CELL: &[Piece] = {
        use tinker_pdf_content::cull::Class;
        &[
            Piece::Colour(Class::Text, "0.9 0.2 0.2 rg"),
            Piece::Call(Class::Text, "BT /FP 9 Tf 1 11 Td (k) Tj ET"),
            Piece::Colour(Class::Paths, "0 0 1 rg"),
            Piece::Call(Class::Paths, "11 11 8 8 re f"),
            Piece::Op("q"),
            Piece::Call(Class::Clips, "0 0 10 10 re W n"),
            Piece::Call(Class::Images, "20 0 0 20 -5 -5 cm /ImP Do"),
            Piece::Op("Q"),
            Piece::Op("q"),
            Piece::Call(Class::Clips, "10 0 10 10 re W n"),
            Piece::Call(Class::Shadings, "/ShP sh"),
            Piece::Op("Q"),
        ]
    };

    /// [`CELL`]'s content as written, less the calls `cull` drops, each class
    /// `black` forces painted in `0 g`: what the cell draws under those
    /// controls, written into the cell itself.
    fn cell(cull: Cull, black: Black) -> String {
        CELL.iter()
            .filter_map(|piece| match piece {
                Piece::Op(op) => Some(*op),
                Piece::Call(class, call) => (!cull.drops(*class)).then_some(*call),
                Piece::Colour(class, colour) => {
                    Some(if black.forces(*class) { "0 g" } else { *colour })
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The page every control is put to, 200 points square, its tiling
    /// pattern's cell drawing `cell`: text in an embedded face and in a Type 3
    /// font whose glyph fills, strokes, clips and draws an image and a
    /// shading; four pairs of abutting images, a call of one class between
    /// each pair's two — a fill, a glyph, a clip and a shading; a shading
    /// under a clip; a fill and text painted with the tiling pattern, whose
    /// cell, with resources of its own, holds every class ([`CELL`]); a last
    /// text object the content never ends; and an annotation whose
    /// appearance fills, clips, shows text and draws an image, drawn as
    /// everything but text whatever the content left open.
    fn controls_page(cell: &str) -> Vec<u8> {
        let widths: Vec<String> = (32..=126).map(|_| "500".to_string()).collect();
        let content = "q 0.8 0.1 0.1 rg BT /F0 18 Tf 10 175 Td (Hello) Tj ET Q\n\
             BT /T3 24 Tf 120 165 Td (gg) Tj ET\n\
             q 20 0 0 20 10.5 130.5 cm /Im0 Do Q\n\
             q 0 0 1 rg 10 120 6 6 re f Q\n\
             q 20 0 0 20 30.5 130.5 cm /Im0 Do Q\n\
             q 20 0 0 20 55.5 130.5 cm /Im0 Do Q\n\
             BT /F0 8 Tf 55 120 Td (t) Tj ET\n\
             q 20 0 0 20 75.5 130.5 cm /Im0 Do Q\n\
             q 20 0 0 20 100.5 130.5 cm /Im0 Do Q\n\
             q 0 0 200 145 re W n\n\
             q 20 0 0 20 120.5 130.5 cm /Im0 Do Q\n\
             Q\n\
             q 145 112 50 42 re W n\n\
             q 20 0 0 20 145.5 130.5 cm /Im0 Do Q\n\
             /Sh0 sh\n\
             q 20 0 0 20 165.5 130.5 cm /Im0 Do Q\n\
             Q\n\
             q 10 65 80 40 re W n /Sh0 sh Q\n\
             q /Pattern cs /P0 scn 100 65 90 40 re f Q\n\
             q /Pattern cs /P0 scn BT /F0 30 Tf 10 15 Td (Pat) Tj ET Q\n\
             BT /F0 8 Tf 150 100 Td (open) Tj\n";
        let image: Vec<u8> = (0..16u32)
            .flat_map(|i| {
                let (x, y) = (i % 4, i / 4);
                [(x * 60) as u8, (y * 60) as u8, (255 - (x + y) * 25) as u8]
            })
            .collect();
        let axial = |coords: &str, c0: &str, c1: &str| {
            format!(
                "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [{coords}] \
                 /Function << /FunctionType 2 /Domain [0 1] /C0 [{c0}] /C1 [{c1}] /N 1 >> \
                 /Extend [true true] >>"
            )
            .into_bytes()
        };
        let objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources 4 0 R \
              /Contents 5 0 R /Annots [17 0 R] >>"
                .to_vec(),
            b"<< /Font << /F0 6 0 R /T3 9 0 R >> /XObject << /Im0 11 0 R >> \
              /Shading << /Sh0 12 0 R >> /Pattern << /P0 13 0 R >> >>"
                .to_vec(),
            controls_stream("", content.as_bytes()),
            format!(
                "<< /Type /Font /Subtype /TrueType /BaseFont /LiberationSerif /FirstChar 32 \
                 /LastChar 126 /Widths [{}] /FontDescriptor 7 0 R /Encoding /WinAnsiEncoding >>",
                widths.join(" ")
            )
            .into_bytes(),
            b"<< /Type /FontDescriptor /FontName /LiberationSerif /Flags 32 \
              /FontBBox [-200 -300 1200 1000] /ItalicAngle 0 /Ascent 900 /Descent -200 \
              /CapHeight 700 /StemV 80 /FontFile2 8 0 R >>"
                .to_vec(),
            controls_stream(&format!("/Length1 {}", SERIF.len()), SERIF),
            b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] \
              /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /g 10 0 R >> \
              /Encoding << /Type /Encoding /Differences [103 /g] >> /FirstChar 103 \
              /LastChar 103 /Widths [1000] \
              /Resources << /XObject << /ImT 11 0 R >> /Shading << /ShT 15 0 R >> >> >>"
                .to_vec(),
            controls_stream(
                "",
                b"1000 0 d0 0 0.5 0 rg 0 0 300 800 re f 0 0 1 RG 60 w 350 0 m 650 800 l S \
                  q 700 0 300 400 re W n 600 0 0 800 700 0 cm /ImT Do Q \
                  q 700 400 300 400 re W n /ShT sh Q",
            ),
            controls_stream(
                "/Type /XObject /Subtype /Image /Width 4 /Height 4 /ColorSpace /DeviceRGB \
                 /BitsPerComponent 8",
                &image,
            ),
            axial("10 0 90 0", "1 0 0", "0 0 1"),
            controls_stream(
                "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 20 20] /XStep 20 \
                 /YStep 20 /Resources << /Font << /FP 6 0 R >> /XObject << /ImP 11 0 R >> \
                 /Shading << /ShP 14 0 R >> >>",
                cell.as_bytes(),
            ),
            axial("0 0 20 0", "0 1 0", "1 0 1"),
            axial("700 0 1000 0", "1 1 0", "0 1 1"),
            controls_stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 90 40] \
                 /Resources << /Font << /FA 6 0 R >> /XObject << /ImA 11 0 R >> >>",
                b"0.2 0.6 0.2 rg 5 5 25 25 re f q 35 5 28 30 re W n 0.1 0.1 0.6 rg \
                  BT /FA 14 Tf 35 15 Td (An) Tj ET Q q 20 0 0 20 65 10 cm /ImA Do Q",
            ),
            b"<< /Type /Annot /Subtype /Square /Rect [100 5 190 45] /F 4 \
              /AP << /N 16 0 R >> >>"
                .to_vec(),
        ];
        controls_file(&objects)
    }

    /// Every control RC-12.3 puts on a render, by name: each class culled,
    /// the two presets, and each class forced black.
    fn controls() -> Vec<(&'static str, Cull, Black)> {
        let culled = |name, set: fn(&mut Cull)| {
            let mut cull = Cull::NONE;
            set(&mut cull);
            (name, cull, Black::NONE)
        };
        vec![
            culled("text culled", |cull| cull.text = true),
            culled("paths culled", |cull| cull.paths = true),
            culled("clips culled", |cull| cull.clips = true),
            culled("images culled", |cull| cull.images = true),
            culled("shadings culled", |cull| cull.shadings = true),
            ("text only", Cull::TEXT_ONLY, Black::NONE),
            ("no text", Cull::NO_TEXT, Black::NONE),
            (
                "text black",
                Cull::NONE,
                Black {
                    text: true,
                    paths: false,
                },
            ),
            (
                "paths black",
                Cull::NONE,
                Black {
                    text: false,
                    paths: true,
                },
            ),
        ]
    }

    /// `events`, a stream's calls — a page's content's or an annotation's —
    /// as RC-12.2's filter hands them on under `cull` and `black`: replayed
    /// through a filter of their own into a recorder that enters every
    /// bracket the recording entered.
    fn filtered(events: &[Event], cull: Cull, black: Black) -> Vec<Event> {
        let mut recorder = RecordingDevice::new().answering(Answers {
            forms: true,
            groups: true,
            soft_masks: true,
            cancelled: false,
        });
        let replayed = replay(events, &mut Culled::new(&mut recorder, cull, black));
        assert_eq!(replayed.disagreed, 0, "the recording is the page's own");
        recorder.into_events()
    }

    /// **A culled render is the display list without that class** (RC-12.3,
    /// `docs/design/render-controls.md`): for each class culled, each preset
    /// and each class forced black, the page — text in an embedded face and
    /// in a Type 3 font, abutting image pairs each with a call of a class
    /// between its two, a clip, `sh`, a tiling cell holding every class and an
    /// annotation — renders byte for byte as its display list's events
    /// filtered as RC-12.2 filters them, replayed through `render_layer_with`;
    /// through [`Page::render`], [`DisplayList::render`] and its command
    /// stream's render alike. The tiling cell is drawn by a renderer of its
    /// own, so it is held a second way: the page renders under each control
    /// as the page whose cell is written already culled and blackened does.
    #[test]
    fn a_culled_render_is_the_display_list_without_that_class() {
        let whole = cell(Cull::NONE, Black::NONE);
        let document = Document::open(controls_page(&whole)).expect("it opens");
        let page = document.page(0).expect("a page");
        let list = page.display_list();
        assert!(list.is_retained());
        let annotations: Vec<(&Arc<PageResources>, &[Event])> = list
            .annotations
            .iter()
            .map(|annotation| (&annotation.kept.scope, annotation.kept.events.as_slice()))
            .collect();
        assert_eq!(annotations.len(), 1, "the page's one annotation is kept");
        let stream = crate::CommandStream::parse(&list.command_stream()).expect("it reads");
        let plain = page.render(&RenderOptions {
            scale: 1.5,
            ..RenderOptions::default()
        });
        assert!(plain.warnings.is_empty(), "{:?}", plain.warnings);
        for (name, cull, black) in controls() {
            let options = RenderOptions {
                scale: 1.5,
                cull,
                black,
                ..RenderOptions::default()
            };
            let content = filtered(&list.content, cull, black);
            let resources = list
                .resources
                .for_operation(page.render_operation(&options, None));
            let expected =
                page.render_layer_with(&options, None, &resources, |renderer, resources| {
                    replay(&content, renderer);
                    for (scope, events) in &annotations {
                        renderer.push_resources(resources.bind(scope));
                        replay(&filtered(events, cull, black), renderer);
                        renderer.pop_resources();
                    }
                });
            assert_ne!(
                expected.data, plain.data,
                "{name}: the control changes the page"
            );
            let direct = page.render(&options);
            assert_eq!(direct.width, expected.width, "{name}");
            assert_eq!(direct.height, expected.height, "{name}");
            assert!(direct.data == expected.data, "{name}: Page::render");
            assert!(direct.warnings.is_empty(), "{name}: {:?}", direct.warnings);
            assert!(
                list.render(&options).data == expected.data,
                "{name}: DisplayList::render"
            );
            assert!(
                stream.render(&options).data == expected.data,
                "{name}: CommandStream::render"
            );
            let written = Document::open(controls_page(&cell(cull, black))).expect("it opens");
            let written = written.page(0).expect("a page").render(&options);
            assert!(
                written.data == expected.data,
                "{name}: the tiling cell is drawn as the cell written under the control"
            );
        }
    }

    /// The page a tiling cell inside a tiling cell is put to, 60 points
    /// square: a fill painted with `/P0`, whose cell fills with `/P1`, whose
    /// cell draws `inner` with resources of its own.
    fn nested_cells_page(inner: &str) -> Vec<u8> {
        let widths: Vec<String> = (32..=126).map(|_| "500".to_string()).collect();
        let objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 60] \
              /Resources << /Pattern << /P0 5 0 R >> >> /Contents 4 0 R >>"
                .to_vec(),
            controls_stream("", b"/Pattern cs /P0 scn 0 0 60 60 re f"),
            controls_stream(
                "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 30 30] /XStep 30 \
                 /YStep 30 /Resources << /Pattern << /P1 6 0 R >> >>",
                b"/Pattern cs /P1 scn 0 0 30 30 re f",
            ),
            controls_stream(
                "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 15 15] /XStep 15 \
                 /YStep 15 /Resources << /Font << /FP 7 0 R >> >>",
                inner.as_bytes(),
            ),
            format!(
                "<< /Type /Font /Subtype /TrueType /BaseFont /LiberationSerif /FirstChar 32 \
                 /LastChar 126 /Widths [{}] /FontDescriptor 8 0 R /Encoding /WinAnsiEncoding >>",
                widths.join(" ")
            )
            .into_bytes(),
            b"<< /Type /FontDescriptor /FontName /LiberationSerif /Flags 32 \
              /FontBBox [-200 -300 1200 1000] /ItalicAngle 0 /Ascent 900 /Descent -200 \
              /CapHeight 700 /StemV 80 /FontFile2 9 0 R >>"
                .to_vec(),
            controls_stream(&format!("/Length1 {}", SERIF.len()), SERIF),
        ];
        controls_file(&objects)
    }

    /// **A cell inside a cell keeps the controls** (RC-12.3): a tiling cell's
    /// renderer hands the render controls on to the cells it draws, so text
    /// in a cell two patterns deep is culled and blackened as the page's is —
    /// the page renders under *no text* and under text forced black as the
    /// page whose innermost cell is written already culled and blackened
    /// does, and unlike the page under no control.
    #[test]
    fn a_cell_inside_a_cell_keeps_the_controls() {
        let inner = |cull: Cull, black: Black| {
            let text = if black.text { "0 g" } else { "0.9 0.2 0.2 rg" };
            let shown = if cull.text {
                ""
            } else {
                "BT /FP 9 Tf 1 4 Td (k) Tj ET"
            };
            format!("{text} {shown} 0 0 1 rg 9 9 5 5 re f")
        };
        let render = |cull: Cull, black: Black, options: &RenderOptions| {
            Document::open(nested_cells_page(&inner(cull, black)))
                .expect("it opens")
                .page(0)
                .expect("a page")
                .render(options)
        };
        let plain = render(Cull::NONE, Black::NONE, &RenderOptions::default());
        assert!(plain.warnings.is_empty(), "{:?}", plain.warnings);
        let black_text = Black {
            text: true,
            paths: false,
        };
        for (name, cull, black) in [
            ("no text", Cull::NO_TEXT, Black::NONE),
            ("text black", Cull::NONE, black_text),
        ] {
            let options = RenderOptions {
                cull,
                black,
                ..RenderOptions::default()
            };
            let drawn = render(Cull::NONE, Black::NONE, &options);
            assert!(
                drawn.data != plain.data,
                "{name}: the control reaches the cell"
            );
            assert!(
                drawn.data == render(cull, black, &options).data,
                "{name}: the innermost cell is drawn as the cell written under the control"
            );
        }
    }
}
