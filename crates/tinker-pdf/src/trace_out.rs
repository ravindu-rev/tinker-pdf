//! A page's device calls as XML (FO-16; `docs/features/rendering.md`, "The
//! device trace"): [`Page::trace`], [`DisplayList::trace`] and [`TraceWriter`].
//!
//! # A flat list of calls
//!
//! The trace is written by a [`Device`] fed as the renderer and the SVG writer
//! are: the display list's calls replayed, each annotation's appearance after
//! them. Every call is one element, in the order it is made, and nothing nests:
//! `q` and `Q` cross `BMC` and `EMC` in streams that producers write, so a
//! bracket is an element where it opens and another where it closes, as
//! `tinker_pdf_content::record` keeps them.
//!
//! # Every parameter
//!
//! A call's element has what the device was handed. The graphics state is one of
//! those, and is written in a `state` element before the first call that is made
//! in it, and holds until the next one. It states what isn't at its initial value
//! (8.4.1, Table 52). What a state refers to — functions, halftones, the
//! parameters a `gs` stores, colorants — is written in it as the command
//! stream's codec has it ([`EventWriter`]), record for record.
//!
//! # Where a call lands
//!
//! `bounds` is what [`crate::analysis`] reads of the call: the box of its marks
//! in default user space, inside the clip, the soft mask and the crop box in
//! force. So the boxes of a page's calls come together to the box its analysis
//! has of its marks.
//!
//! # What is held
//!
//! The element being written, and the state written last. Each element goes to the
//! writer before the next call is taken.
//!
//! # What isn't in it
//!
//! [`Device::show_type3_glyph`] and [`Device::operation`], which a display list
//! doesn't keep either: what a Type 3 glyph stands for and where an operator was
//! written are no part of the drawing.

use std::fmt::Write as _;
use std::io::{self, Write};
use std::sync::Arc;

use tinker_pdf_content::commands::{CommandKind, EventWriter, Field, Record};
use tinker_pdf_content::{
    interpret, replay, BlendMode, ColorFamily, Device, Form, Glyph, GraphicsState, Group,
    GroupSpace, ImageRef, LineCap, LineJoin, MarkedProps, MaskGroup, Matrix, PathSegment, Rgb,
    Rgb16, TextRenderMode, TextState,
};
use tinker_pdf_cos::pages as cos_pages;
use tinker_pdf_render::GlyphSource;

use crate::analysis::Analyser;
use crate::annots::{self, AppearanceDevice};
use crate::resources::PageResources;
use crate::{DisplayList, Page};

/// The version of the trace's format, which moves when an element or an
/// attribute changes its meaning or goes away.
///
/// A program that keeps traces to compare them reads those of its own version alone:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, TraceOptions};
/// use tinker_pdf::TRACE_FORMAT_VERSION;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let kept = page.trace(&TraceOptions::default());
/// let version = ["version=\"", &TRACE_FORMAT_VERSION.to_string(), "\""].concat();
/// assert!(kept.contains(&version));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const TRACE_FORMAT_VERSION: u32 = 1;

/// What the trace of a page has ([`Page::trace`]).
///
/// A log of what a page draws, and all that is behind each of its lines:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::TraceOptions;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"1 0 0 rg 20 20 60 60 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let mut log = TraceOptions::default();
/// log.parameters = false;
/// log.bounds = false;
/// assert!(page.trace(&log).len() < page.trace(&TraceOptions::default()).len());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TraceOptions {
    /// Whether every call is there, with all that it was handed and the state it
    /// was made in. On by default; without it the trace is a log of what is drawn:
    /// the calls that paint and those that clip, each with its name, what names
    /// what it draws, and what the two switches below add.
    pub parameters: bool,
    /// Whether a call that paints has the box of what it paints, and one that clips
    /// the box of what it leaves to paint in. On by default.
    pub bounds: bool,
    /// Whether a glyph has the place of its shape in its font's program and the
    /// outline it is drawn by. Off by default.
    pub glyphs: bool,
    /// Whether the appearances of the page's annotations are traced after its
    /// content, as [`crate::SvgOptions::annotations`] has them written. On by
    /// default.
    pub annotations: bool,
}

impl Default for TraceOptions {
    fn default() -> Self {
        TraceOptions {
            parameters: true,
            bounds: true,
            glyphs: false,
            annotations: true,
        }
    }
}

impl Page {
    /// The page's device calls as an XML document
    /// (`docs/features/rendering.md`, "The device trace").
    ///
    /// The calls a [`Page::display_list`] of the page holds, from the page's
    /// content as it is read: none is recorded.
    ///
    /// Why two pages that look alike are not alike:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, TraceOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 30 re 20 50 60 30 re f"));
    /// # let document = Document::open(builder.finish())?;
    /// let traces = document.pages().into_iter().map(|page| page.trace(&TraceOptions::default()));
    /// let traces: Vec<String> = traces.collect();
    /// let (one, other) = (traces[0].lines(), traces[1].lines());
    /// assert!(one.zip(other).any(|(one, other)| one != other), "one of them draws two halves");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn trace(&self, options: &TraceOptions) -> String {
        in_memory(options, |writer| writer.page(self))
    }
}

impl DisplayList {
    /// The recorded device calls as an XML document. See [`Page::trace`].
    ///
    /// A list that is not retained ([`DisplayList::is_retained`]) holds no call, so
    /// the page is interpreted for the usage and the layers the list was asked for.
    ///
    /// A recording draws what its page does, and says so in the same words:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, TraceOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let options = TraceOptions::default();
    /// assert_eq!(page.display_list().trace(&options), page.trace(&options));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn trace(&self, options: &TraceOptions) -> String {
        in_memory(options, |writer| writer.list(self))
    }
}

/// A trace that is wanted whole.
fn in_memory(
    options: &TraceOptions,
    put: impl FnOnce(&mut TraceWriter<Vec<u8>>) -> io::Result<()>,
) -> String {
    let mut writer = TraceWriter::new(options.clone(), Vec::new());
    // A vector takes all that it is handed, and is handed text alone.
    let written = put(&mut writer).and_then(|()| writer.finish());
    String::from_utf8(written.unwrap_or_default()).unwrap_or_default()
}

/// **The traces of pages, one after another, as one XML document** written into
/// `W`, each call as it is made: what is held in memory is one of them and the
/// state it was made in. What it ends as is [`Page::trace`]'s for one page.
///
/// All pages of a document in one file, each written as it is read:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::{TraceOptions, TraceWriter};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"90 20 60 60 re f"));
/// # let document = Document::open(builder.finish())?;
/// let mut writer = TraceWriter::new(TraceOptions::default(), Vec::new());
/// for page in document.pages() {
///     writer.page(&page)?;
/// }
/// // A page that has been recorded is not read again.
/// writer.list(&document.page(0).ok_or("no page")?.display_list())?;
/// let file = String::from_utf8(writer.finish()?)?;
/// assert_eq!(file.matches("<page ").count(), 3);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct TraceWriter<W: Write> {
    options: TraceOptions,
    out: W,
    is_begun: bool,
}

impl TraceWriter<Vec<u8>> {
    /// What was written since this was last asked, for whoever hands a trace on as it is
    /// made. The rest is what [`TraceWriter::finish`] hands back.
    pub(crate) fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.out)
    }
}

impl<W: Write> TraceWriter<W> {
    /// A writer that has written nothing yet.
    pub fn new(options: TraceOptions, out: W) -> TraceWriter<W> {
        TraceWriter {
            options,
            out,
            is_begun: false,
        }
    }

    /// Traces a page, from its content as it is read.
    ///
    /// # Errors
    /// The first the writer gives, which ends the trace there.
    pub fn page(&mut self, page: &Page) -> io::Result<()> {
        let resources = PageResources::new(&page.doc, &page.inner, page.fonts.as_ref());
        self.element(page, |options, out| {
            interpreted(page, &resources, options, out)
        })
    }

    /// Traces a page from its recording.
    ///
    /// # Errors
    /// As [`TraceWriter::page`].
    pub fn list(&mut self, list: &DisplayList) -> io::Result<()> {
        self.element(list.page(), |options, out| {
            if list.is_retained() {
                replayed(list, options, out)
            } else {
                interpreted(list.page(), &list.resources_anew(), options, out)
            }
        })
    }

    /// Ends the document and hands back what it was written into.
    ///
    /// # Errors
    /// What the writer gives.
    pub fn finish(mut self) -> io::Result<W> {
        self.begin()?;
        self.out.write_all(b"</trace>\n")?;
        self.out.flush()?;
        Ok(self.out)
    }

    fn begin(&mut self) -> io::Result<()> {
        if self.is_begun {
            return Ok(());
        }
        self.is_begun = true;
        write!(
            self.out,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <trace format=\"tinker-pdf/trace\" version=\"{TRACE_FORMAT_VERSION}\">\n"
        )
    }

    /// Writes the element of a page round what `put` writes.
    fn element(
        &mut self,
        page: &Page,
        put: impl FnOnce(&TraceOptions, &mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        self.begin()?;
        let (x0, y0, x1, y1) = page.crop_box();
        let mut opening = String::from("<page");
        attribute(&mut opening, "index", page.index());
        numbers(&mut opening, "box", &[x0, y0, x1, y1]);
        attribute(&mut opening, "rotation", page.rotation());
        if page.user_unit() != 1.0 {
            number(&mut opening, "user-unit", page.user_unit());
        }
        opening.push_str(">\n");
        self.out.write_all(opening.as_bytes())?;
        put(&self.options, &mut self.out)?;
        self.out.write_all(b"</page>\n")
    }
}

impl<W: Write> core::fmt::Debug for TraceWriter<W> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TraceWriter")
            .field("options", &self.options)
            .field("is_begun", &self.is_begun)
            .finish_non_exhaustive()
    }
}

/// Traces the calls that a list holds.
fn replayed(list: &DisplayList, options: &TraceOptions, out: &mut dyn Write) -> io::Result<()> {
    let page = list.page();
    // Resources of this trace's own over the list's caches, as each render has.
    let resources = list.resources().for_one_render();
    let mut tracer = Tracer::new(&resources, page, options, out);
    replay(list.content(), &mut tracer);
    let traced = |_: &&annots::Recorded| options.annotations;
    for annotation in list.annotation_layers().iter().filter(traced) {
        tracer.annotation(annotation.index, annotation.widget);
        if let Some(kept) = annotation.plain() {
            let (faces, placement) = (page.fonts.as_ref(), list.placement(1.0));
            kept.draw(&page.doc, faces, placement, &resources, &mut tracer);
        }
    }
    tracer.failed.map_or(Ok(()), Err)
}

/// Traces the calls that a page's content makes.
fn interpreted(
    page: &Page,
    resources: &PageResources,
    options: &TraceOptions,
    out: &mut dyn Write,
) -> io::Result<()> {
    let mut tracer = Tracer::new(resources, page, options, out);
    let content = cos_pages::content_bytes(&page.doc, &page.inner);
    interpret(&content, Matrix::IDENTITY, &mut tracer, resources);
    if options.annotations {
        annots::draw(
            &page.doc,
            &page.inner,
            page.fonts.as_ref(),
            &mut tracer,
            resources.operation(),
            annots::Placement::new(1.0, page.inner.rotation),
            annots::Kinds::ALL,
        );
    }
    tracer.failed.map_or(Ok(()), Err)
}

// ---- the device ---------------------------------------------------------------

struct Tracer<'r, 'w> {
    options: &'w TraceOptions,
    out: &'w mut dyn Write,
    /// What the writer gave, after which nothing more is handed to it and the
    /// replay is told to stop.
    failed: Option<io::Error>,
    /// The element being written.
    element: String,
    /// What knows where a call lands, and in which scope names are resolved. Its
    /// answers are the renderer's, and so the trace's.
    lands: Analyser<'r>,
    /// The state the last `state` element says.
    state: GraphicsState,
}

impl<'r, 'w> Tracer<'r, 'w> {
    fn new(
        resources: &'r PageResources,
        page: &Page,
        options: &'w TraceOptions,
        out: &'w mut dyn Write,
    ) -> Tracer<'r, 'w> {
        Tracer {
            options,
            out,
            failed: None,
            element: String::new(),
            lands: Analyser::new(resources, page.crop_box()),
            state: GraphicsState::new(Matrix::IDENTITY),
        }
    }

    /// Begins the element of a call.
    fn open(&mut self, name: &str) {
        self.element.clear();
        self.element.push('<');
        self.element.push_str(name);
    }

    /// Ends an element that holds nothing.
    fn close(&mut self) {
        self.element.push_str("/>\n");
        self.write();
    }

    /// Hands the element to the writer.
    fn write(&mut self) {
        if self.failed.is_none() {
            self.failed = self.out.write_all(self.element.as_bytes()).err();
        }
        self.element.clear();
    }

    /// Writes a call that draws nothing itself, which a log of what is drawn is
    /// without.
    fn says(&mut self, name: &str, put: impl FnOnce(&mut String)) {
        if self.options.parameters {
            self.open(name);
            put(&mut self.element);
            self.close();
        }
    }

    /// Makes a call that paints, and answers the box of what it painted.
    fn landed(&mut self, paint: impl FnOnce(&mut Analyser<'r>)) -> Option<[f64; 4]> {
        paint(&mut self.lands);
        self.lands.take_marks()
    }

    fn bounds(&mut self, bounds: Option<[f64; 4]>) {
        if let Some(bounds) = bounds.filter(|_| self.options.bounds) {
            numbers(&mut self.element, "bounds", &bounds);
        }
    }

    /// Says the state a call is made in, where the last one was made in another.
    fn in_state(&mut self, state: &GraphicsState) {
        if !self.options.parameters || self.state == *state {
            return;
        }
        self.open("state");
        write_state(&mut self.element, state);
        self.write();
        self.state = state.clone();
    }

    fn path(&mut self, path: &[PathSegment]) {
        if self.options.parameters {
            path_data(&mut self.element, "path", path);
        }
    }

    fn rule(&mut self, even_odd: bool) {
        if self.options.parameters {
            let rule = if even_odd { "evenodd" } else { "nonzero" };
            attribute(&mut self.element, "rule", rule);
        }
    }
}

impl AppearanceDevice for Tracer<'_, '_> {
    fn push_scope(&mut self, scope: Arc<PageResources>) {
        self.lands.push_scope(scope);
    }

    fn pop_scope(&mut self) {
        self.lands.pop_scope();
    }

    fn annotation(&mut self, index: usize, widget: bool) {
        self.open("annotation");
        attribute(&mut self.element, "index", index);
        flag(&mut self.element, "widget", widget);
        self.close();
    }
}

impl Device for Tracer<'_, '_> {
    fn show_glyph(&mut self, glyph: &Glyph, state: &GraphicsState) {
        let bounds = self.landed(|lands| lands.show_glyph(glyph, state));
        self.in_state(state);
        self.open("glyph");
        let element = &mut self.element;
        // Every field by its name, so that one more is one that is written.
        let Glyph {
            code,
            text,
            transform,
            baseline,
            advance,
            word_spaced,
            size,
            vertical,
            font_id,
            font_name,
            bold,
            // What a device asks of each glyph, and one that draws does not.
            glyph_id: _,
            outline_match: _,
            extent: _,
            show: _,
        } = glyph;
        attribute(element, "code", code);
        words(element, "text", text.as_bytes());
        if let Some(font) = font_name {
            words(element, "font", font.as_bytes());
        }
        if self.options.parameters {
            attribute(element, "font-id", font_id);
            number(element, "size", *size);
            matrix(element, "transform", transform);
            number(element, "advance", *advance);
            if let Some((x, y)) = baseline {
                numbers(element, "baseline", &[*x, *y]);
            }
            flag(element, "word-spaced", *word_spaced);
            flag(element, "vertical", *vertical);
            flag(element, "bold", *bold);
        }
        self.bounds(bounds);
        if self.options.glyphs {
            let scope = self.lands.scope();
            let (shape, outline) = (
                scope.selection(*font_id, *code),
                scope.outline(*font_id, *code),
            );
            if let Some(shape) = shape {
                attribute(&mut self.element, "glyph-id", shape.glyph);
            }
            if let Some(outline) = outline {
                let path = crate::svg_out::glyph_path(&outline, transform);
                path_data(&mut self.element, "outline", &path);
            }
        }
        self.close();
    }

    fn begin_text(&mut self) {
        self.lands.begin_text();
        self.says("begin-text", |_| {});
    }

    fn end_text(&mut self) {
        self.lands.end_text();
        self.says("end-text", |_| {});
    }

    fn fill_path(&mut self, path: &[PathSegment], state: &GraphicsState, even_odd: bool) {
        let bounds = self.landed(|lands| lands.fill_path(path, state, even_odd));
        self.in_state(state);
        self.open("fill-path");
        self.rule(even_odd);
        self.bounds(bounds);
        self.path(path);
        self.close();
    }

    fn stroke_path(&mut self, path: &[PathSegment], state: &GraphicsState) {
        let bounds = self.landed(|lands| lands.stroke_path(path, state));
        self.in_state(state);
        self.open("stroke-path");
        self.bounds(bounds);
        self.path(path);
        self.close();
    }

    fn clip_path(&mut self, path: &[PathSegment], state: &GraphicsState, even_odd: bool) {
        self.lands.clip_path(path, state, even_odd);
        let left = self.lands.left_to_paint();
        self.in_state(state);
        self.open("clip-path");
        self.rule(even_odd);
        self.bounds(left);
        self.path(path);
        self.close();
    }

    fn save_state(&mut self) {
        self.lands.save_state();
        self.says("save-state", |_| {});
    }

    fn restore_state(&mut self) {
        self.lands.restore_state();
        self.says("restore-state", |_| {});
    }

    fn draw_image(&mut self, image: &ImageRef, state: &GraphicsState) {
        let bounds = self.landed(|lands| lands.draw_image(image, state));
        self.in_state(state);
        self.open("draw-image");
        let ImageRef {
            name,
            inline,
            inline_dict,
            inline_data,
        } = image;
        words(&mut self.element, "name", name);
        flag(&mut self.element, "inline", *inline);
        self.bounds(bounds);
        if self.options.parameters && *inline {
            words(&mut self.element, "dictionary", inline_dict);
            hexadecimal(&mut self.element, "data", inline_data);
        }
        self.close();
    }

    fn draw_shading(&mut self, name: &[u8], state: &GraphicsState) {
        let bounds = self.landed(|lands| lands.draw_shading(name, state));
        self.in_state(state);
        self.open("draw-shading");
        words(&mut self.element, "name", name);
        self.bounds(bounds);
        self.close();
    }

    fn begin_marked_content(
        &mut self,
        tag: &[u8],
        visible: bool,
        hidden_layer: Option<&str>,
        props: Option<&MarkedProps>,
    ) {
        self.lands
            .begin_marked_content(tag, visible, hidden_layer, props);
        self.says("begin-marked-content", |element| {
            words(element, "tag", tag);
            if !visible {
                attribute(element, "visible", visible);
            }
            if let Some(layer) = hidden_layer {
                words(element, "hidden-layer", layer.as_bytes());
            }
            if let Some(props) = props {
                write_props(element, props);
            }
        });
    }

    fn end_marked_content(&mut self) {
        self.lands.end_marked_content();
        self.says("end-marked-content", |_| {});
    }

    fn begin_form(&mut self, id: u64, name: &[u8]) -> bool {
        let is_entered = self.lands.begin_form(id, name);
        self.says("begin-form", |element| {
            attribute(element, "id", id);
            words(element, "name", name);
            attribute(element, "entered", is_entered);
        });
        is_entered
    }

    fn end_form(&mut self, id: u64) {
        self.lands.end_form(id);
        self.says("end-form", |element| attribute(element, "id", id));
    }

    fn begin_type3_glyph(&mut self, font: u64) {
        self.lands.begin_type3_glyph(font);
        self.says("begin-type3-glyph", |element| {
            attribute(element, "font", font);
        });
    }

    fn end_type3_glyph(&mut self) {
        self.lands.end_type3_glyph();
        self.says("end-type3-glyph", |_| {});
    }

    fn begin_group(&mut self, group: Group, state: &GraphicsState) -> bool {
        let is_entered = self.lands.begin_group(group, state);
        self.in_state(state);
        self.says("begin-group", |element| {
            write_group(element, group);
            attribute(element, "entered", is_entered);
        });
        is_entered
    }

    fn end_group(&mut self) {
        self.lands.end_group();
        self.says("end-group", |_| {});
    }

    fn begin_soft_mask(
        &mut self,
        mask: &MaskGroup,
        bbox: &[PathSegment],
        state: &GraphicsState,
    ) -> bool {
        let is_entered = self.lands.begin_soft_mask(mask, bbox, state);
        self.in_state(state);
        if self.options.parameters {
            self.open("begin-soft-mask");
            write_mask(&mut self.element, mask, bbox, is_entered);
            self.write();
        }
        is_entered
    }

    fn end_soft_mask(&mut self) {
        self.lands.end_soft_mask();
        self.says("end-soft-mask", |_| {});
    }

    fn clear_soft_mask(&mut self) {
        self.lands.clear_soft_mask();
        self.says("clear-soft-mask", |_| {});
    }

    fn group_budget_spent(&mut self) {
        self.lands.group_budget_spent();
        self.says("group-budget-spent", |_| {});
    }

    fn recursion_refused(&mut self) {
        self.says("recursion-refused", |_| {});
    }

    fn nested_budget_spent(&mut self) {
        self.says("nested-budget-spent", |_| {});
    }

    fn depth_refused(&mut self) {
        self.says("depth-refused", |_| {});
    }

    /// Yes once the writer took no more.
    fn is_cancelled(&self) -> bool {
        self.failed.is_some()
    }
}

// ---- what a call was handed -----------------------------------------------------

/// The property list of a marked-content scope. `stream` is always there, 0 for a
/// page's own content, so a scope with a list is told from one with none.
fn write_props(out: &mut String, props: &MarkedProps) {
    let MarkedProps {
        mcid,
        actual_text,
        alt,
        lang,
        expansion,
        stream,
        associated_files,
    } = props;
    attribute(out, "stream", stream);
    if let Some(mcid) = mcid {
        attribute(out, "mcid", mcid);
    }
    for (name, text) in [
        ("actual-text", actual_text),
        ("alt", alt),
        ("lang", lang),
        ("expansion", expansion),
    ] {
        if let Some(text) = text {
            words(out, name, text.as_bytes());
        }
    }
    if let Some(files) = associated_files {
        words(out, "associated-files", files);
    }
}

/// The rest of a `begin-soft-mask` element: the mask's own entries, the group its
/// form is, `/TR` as the table it is read by and as its function, and the content
/// that draws it.
fn write_mask(out: &mut String, mask: &MaskGroup, bbox: &[PathSegment], is_entered: bool) {
    let MaskGroup {
        form,
        luminosity,
        backdrop,
        backdrop_ink,
        transfer,
        transfer_function,
    } = mask;
    let Form {
        content,
        matrix: placed,
        bbox: own_box,
        group,
        stream,
    } = form;
    let kind = if *luminosity { "luminosity" } else { "alpha" };
    attribute(out, "kind", kind);
    if let Some(backdrop) = backdrop {
        attribute(out, "backdrop", hex_colour(*backdrop));
    }
    if let Some(ink) = backdrop_ink {
        naturals(out, "backdrop-ink", ink.map(u64::from));
    }
    attribute(out, "stream", stream);
    matrix(out, "matrix", placed);
    if let Some(own_box) = own_box {
        numbers(out, "form-box", own_box);
    }
    path_data(out, "box", bbox);
    attribute(out, "entered", is_entered);
    out.push_str(">\n");
    if let Some(group) = group {
        out.push_str("<group");
        write_group(out, *group);
        out.push_str("/>\n");
    }
    if let Some(table) = transfer {
        out.push_str("<transfer");
        naturals(out, "table", table.iter().map(|value| u64::from(*value)));
        out.push_str("/>\n");
    }
    if let Some(function) = transfer_function {
        let mut writer = EventWriter::new();
        writer.function(function);
        write_definitions(out, &writer.finish().0);
    }
    out.push_str("<content>");
    text(out, content);
    out.push_str("</content>\n</begin-soft-mask>\n");
}

// ---- a state ------------------------------------------------------------------

/// The rest of a `state` element: an attribute for each entry that isn't at its
/// initial value, and what the entries refer to.
fn write_state(out: &mut String, state: &GraphicsState) {
    let initial = GraphicsState::new(Matrix::IDENTITY);
    // Every entry by its name, so that one more is one that is written.
    let GraphicsState {
        ctm,
        pattern_space,
        text,
        fill_alpha,
        stroke_alpha,
        fill_color,
        stroke_color,
        fill_wide,
        stroke_wide,
        fill_ink,
        stroke_ink,
        fill_family,
        stroke_family,
        fill_colorants,
        stroke_colorants,
        line_width,
        line_cap,
        line_join,
        miter_limit,
        dashes,
        dash_phase,
        fill_space,
        stroke_space,
        fill_pattern,
        blend,
        stroke_pattern,
        stored,
        fill_source,
        stroke_source,
        fill_and_stroke,
        soft_masked,
    } = state;
    let TextState {
        size,
        char_spacing,
        word_spacing,
        horizontal_scale,
        leading,
        rise,
        render_mode,
        font,
    } = text;
    for (name, value, first) in [
        ("ctm", ctm, &initial.ctm),
        ("pattern-space", pattern_space, &initial.pattern_space),
    ] {
        if !same_matrix(value, first) {
            matrix(out, name, value);
        }
    }
    let first = &initial.text;
    for (name, value, first) in [
        ("font-size", size, first.size),
        ("char-spacing", char_spacing, first.char_spacing),
        ("word-spacing", word_spacing, first.word_spacing),
        ("horizontal-scale", horizontal_scale, first.horizontal_scale),
        ("leading", leading, first.leading),
        ("rise", rise, first.rise),
        ("fill-alpha", fill_alpha, initial.fill_alpha),
        ("stroke-alpha", stroke_alpha, initial.stroke_alpha),
        ("line-width", line_width, initial.line_width),
        ("miter-limit", miter_limit, initial.miter_limit),
        ("dash-phase", dash_phase, initial.dash_phase),
    ] {
        if value.to_bits() != first.to_bits() {
            number(out, name, *value);
        }
    }
    if *render_mode != first.render_mode {
        attribute(out, "render-mode", render_mode_number(*render_mode));
    }
    for (name, value) in [
        ("font", font),
        ("fill-space", fill_space),
        ("stroke-space", stroke_space),
        ("fill-pattern", fill_pattern),
        ("stroke-pattern", stroke_pattern),
    ] {
        if let Some(value) = value {
            words(out, name, value);
        }
    }
    for (name, value, first) in [
        ("fill-color", fill_color, initial.fill_color),
        ("stroke-color", stroke_color, initial.stroke_color),
    ] {
        if *value != first {
            attribute(out, name, hex_colour(*value));
        }
    }
    for (name, value, own) in [
        ("fill-wide", fill_wide, fill_color),
        ("stroke-wide", stroke_wide, stroke_color),
    ] {
        // The byte colour widened is what a colour that states only bytes has.
        if *value != Rgb16::widen(*own) {
            naturals(out, name, [value.r, value.g, value.b].map(u64::from));
        }
    }
    for (name, value) in [("fill-ink", fill_ink), ("stroke-ink", stroke_ink)] {
        if let Some(ink) = value {
            naturals(out, name, ink.map(u64::from));
        }
    }
    for (name, value) in [
        ("fill-family", fill_family),
        ("stroke-family", stroke_family),
    ] {
        if *value != ColorFamily::Gray {
            attribute(out, name, family_name(*value));
        }
    }
    if *line_cap != initial.line_cap {
        let cap = match line_cap {
            LineCap::Butt => 0,
            LineCap::Round => 1,
            LineCap::Square => 2,
        };
        attribute(out, "line-cap", cap);
    }
    if *line_join != initial.line_join {
        let join = match line_join {
            LineJoin::Miter => 0,
            LineJoin::Round => 1,
            LineJoin::Bevel => 2,
        };
        attribute(out, "line-join", join);
    }
    if !dashes.is_empty() {
        numbers(out, "dashes", dashes);
    }
    if *blend != BlendMode::Normal {
        attribute(out, "blend", crate::svg_out::blend_name(*blend));
    }
    flag(out, "fill-and-stroke", *fill_and_stroke);
    flag(out, "soft-masked", *soft_masked);
    let refers = fill_colorants.is_some()
        || stroke_colorants.is_some()
        || stored.is_some()
        || fill_source.is_some()
        || stroke_source.is_some();
    if !refers {
        out.push_str("/>\n");
        return;
    }
    let mut writer = EventWriter::new();
    writer.state(state);
    let (mut definitions, _) = writer.finish();
    let own = definitions.pop();
    // The state's own record has the place of each definition it refers to.
    for (field, name) in CommandKind::State.fields().iter().zip(0..) {
        let place = own.as_ref().and_then(|record| record.fields.get(name));
        let is_reference = matches!(
            *field,
            "fill colorants" | "stroke colorants" | "stored" | "fill source" | "stroke source"
        );
        if let (true, Some(Field::Unsigned(place))) = (is_reference, place) {
            attribute(out, &field.replace(' ', "-"), place);
        }
    }
    out.push_str(">\n");
    write_definitions(out, &definitions);
    out.push_str("</state>\n");
}

/// The definitions the codec writes, each with its fields by their names and in
/// their places. An `id` is a definition's place among those of its kind here,
/// which is what the others refer to it by.
fn write_definitions(out: &mut String, definitions: &[Record]) {
    let mut met: Vec<(u32, u64)> = Vec::new();
    for record in definitions {
        let at = met.iter().position(|(kind, _)| *kind == record.kind);
        let at = at.unwrap_or_else(|| {
            met.push((record.kind, 0));
            met.len() - 1
        });
        let kind = record.command_kind();
        out.push_str("<definition");
        attribute(out, "kind", kind.map_or("", CommandKind::name));
        if let Some((_, id)) = met.get_mut(at) {
            attribute(out, "id", *id);
            *id += 1;
        }
        out.push_str(">\n");
        let names = kind.map_or(&[][..], CommandKind::fields);
        for (place, field) in record.fields.iter().enumerate() {
            out.push_str("<field");
            words(
                out,
                "name",
                names.get(place).copied().unwrap_or("").as_bytes(),
            );
            match field {
                Field::Nothing => {}
                Field::Unsigned(value) => attribute(out, "unsigned", value),
                Field::Signed(value) => attribute(out, "signed", value),
                Field::Real(value) => number(out, "real", *value),
                Field::Bytes(value) => hexadecimal(out, "bytes", value),
                Field::Reals(values) => numbers(out, "reals", values),
                Field::Naturals(values) => naturals(out, "naturals", values.iter().copied()),
                Field::Strings(values) => {
                    attribute(out, "strings", values.len());
                    out.push('>');
                    for value in values {
                        out.push_str("<string>");
                        text(out, value);
                        out.push_str("</string>");
                    }
                    out.push_str("</field>\n");
                    continue;
                }
            }
            out.push_str("/>\n");
        }
        out.push_str("</definition>\n");
    }
}

fn write_group(out: &mut String, group: Group) {
    let Group {
        isolated,
        knockout,
        space,
    } = group;
    flag(out, "isolated", isolated);
    flag(out, "knockout", knockout);
    if let Some(space) = space {
        let space = match space {
            GroupSpace::Gray => "gray",
            GroupSpace::Rgb => "rgb",
            GroupSpace::Cmyk => "cmyk",
            GroupSpace::Lab => "lab",
        };
        attribute(out, "space", space);
    }
}

fn family_name(family: ColorFamily) -> &'static str {
    match family {
        ColorFamily::Gray => "gray",
        ColorFamily::Rgb => "rgb",
        ColorFamily::Cmyk => "cmyk",
        ColorFamily::Other => "other",
    }
}

/// `Tr`'s operand (Table 104).
fn render_mode_number(mode: TextRenderMode) -> u8 {
    match mode {
        TextRenderMode::Fill => 0,
        TextRenderMode::Stroke => 1,
        TextRenderMode::FillStroke => 2,
        TextRenderMode::Invisible => 3,
        TextRenderMode::FillClip => 4,
        TextRenderMode::StrokeClip => 5,
        TextRenderMode::FillStrokeClip => 6,
        TextRenderMode::Clip => 7,
    }
}

fn hex_colour(colour: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", colour.r, colour.g, colour.b)
}

fn same_matrix(one: &Matrix, other: &Matrix) -> bool {
    let bits = |m: &Matrix| [m.a, m.b, m.c, m.d, m.e, m.f].map(f64::to_bits);
    bits(one) == bits(other)
}

// ---- attributes and text --------------------------------------------------------

/// An attribute whose value XML has nothing to say against: a number, a switch, a
/// name of this format's.
fn attribute(out: &mut String, name: &str, value: impl core::fmt::Display) {
    let _ = write!(out, " {name}=\"{value}\"");
}

/// A switch, where it is on.
fn flag(out: &mut String, name: &str, value: bool) {
    if value {
        attribute(out, name, value);
    }
}

/// A number as the engine has it: the shortest that reads back as the same
/// `f64`, a whole one without a point, and `NaN`, `INF` or `-INF` as XML Schema
/// spells the ones that are none.
fn put_number(out: &mut String, value: f64) {
    if value.is_nan() {
        out.push_str("NaN");
    } else if value.is_infinite() {
        out.push_str(if value < 0.0 { "-INF" } else { "INF" });
    } else {
        let _ = write!(out, "{value:?}");
        if out.ends_with(".0") {
            out.truncate(out.len() - 2);
        }
    }
}

fn number(out: &mut String, name: &str, value: f64) {
    numbers(out, name, &[value]);
}

fn numbers(out: &mut String, name: &str, values: &[f64]) {
    let _ = write!(out, " {name}=\"");
    for (at, value) in values.iter().enumerate() {
        if at > 0 {
            out.push(' ');
        }
        put_number(out, *value);
    }
    out.push('"');
}

fn naturals(out: &mut String, name: &str, values: impl IntoIterator<Item = u64>) {
    let _ = write!(out, " {name}=\"");
    for (at, value) in values.into_iter().enumerate() {
        let _ = write!(out, "{}{value}", if at > 0 { " " } else { "" });
    }
    out.push('"');
}

fn matrix(out: &mut String, name: &str, m: &Matrix) {
    numbers(out, name, &[m.a, m.b, m.c, m.d, m.e, m.f]);
}

/// A path, a letter and its numbers for each segment: `M` for a move, `L` for a
/// line, `C` for a curve and `Z` for a close.
fn path_data(out: &mut String, name: &str, path: &[PathSegment]) {
    let _ = write!(out, " {name}=\"");
    for (at, segment) in path.iter().enumerate() {
        if at > 0 {
            out.push(' ');
        }
        let (letter, values, count) = match *segment {
            PathSegment::MoveTo { x, y } => ('M', [x, y, 0.0, 0.0, 0.0, 0.0], 2),
            PathSegment::LineTo { x, y } => ('L', [x, y, 0.0, 0.0, 0.0, 0.0], 2),
            PathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => ('C', [x1, y1, x2, y2, x3, y3], 6),
            PathSegment::Close => ('Z', [0.0; 6], 0),
        };
        out.push(letter);
        for value in values.iter().take(count) {
            out.push(' ');
            put_number(out, *value);
        }
    }
    out.push('"');
}

/// Bytes that are no text, two digits each.
fn hexadecimal(out: &mut String, name: &str, bytes: &[u8]) {
    let _ = write!(out, " {name}=\"");
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('"');
}

fn words(out: &mut String, name: &str, bytes: &[u8]) {
    let _ = write!(out, " {name}=\"");
    text(out, bytes);
    out.push('"');
}

/// What a document says, as an attribute's value or an element's text: the
/// characters it is of in UTF-8, those that are markup, a quotation mark or space
/// other than a blank as references. A backslash begins what can't be written so:
/// `\\` is one, `\xHH` a byte that is part of no character, and `\u{H}` a
/// character XML 1.0 has no way to hold (§2.2). So whatever bytes a name or a
/// stream has are read back as they were, and none of them is markup.
fn text(out: &mut String, bytes: &[u8]) {
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            match c {
                '\\' => out.push_str("\\\\"),
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\t' => out.push_str("&#9;"),
                '\n' => out.push_str("&#10;"),
                '\r' => out.push_str("&#13;"),
                '\0'..='\x1F' | '\u{FFFE}' | '\u{FFFF}' => {
                    let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
                }
                c => out.push(c),
            }
        }
        for byte in chunk.invalid() {
            let _ = write!(out, "\\x{byte:02x}");
        }
    }
}

#[cfg(test)]
mod tests;
