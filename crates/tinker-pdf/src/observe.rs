//! What the geometric inferences read off a page: the text device's page,
//! and the ink drawn beside it, read once.
//!
//! [`crate::reading_order`] and [`crate::tables`] both want the [`TextPage`]
//! that [`crate::Page::text`] builds — one assembler, or an inferred view
//! drifts from search and selection — and the tables want what a text device
//! throws away: the rules a table is drawn with and the fills that shade its
//! cells; the regions want the images the page draws. Interpreting the page
//! twice, once for each, is what the designs costed before a replay existed.
//!
//! What runs instead is **one interpretation into a tee**: [`Observer`] is a
//! [`Device`] that hands every call [`TextDevice`] implements —
//! `begin_marked_content`, `end_marked_content`, `show_glyph`,
//! `show_type3_glyph`, `end_text`, and the clip's `clip_path`, `save_state`,
//! `restore_state`, `begin_form` and `end_form` — to a `TextDevice`
//! unchanged, and keeps paths for itself. It answers the interpreter's three
//! questions (`begin_form`, `begin_group`, `begin_soft_mask`) with
//! `TextDevice`'s own answers — every form, no group, no mask — and asks of
//! each glyph what it asks (`glyph_queries`), so the interpreter does exactly
//! what it does for [`crate::Page::text`] and the page it builds is that
//! page, character for character and flag for flag.
//! `crates/tinker-pdf/tests/reading_order.rs` holds the equality over every
//! committed fixture rather than leaving it to this argument.
//!
//! # The tree hidden
//!
//! [`Observed::read`] with `keep_artifacts` set is the page **as an untagged
//! reader would see it**: the text device keeps what an `/Artifact` scope
//! (14.8.2.2) draws ([`TextDevice::keeping_artifacts`]), so its text is
//! extracted rather than dropped, each character marked as an artifact's.
//! An artifact is part of a file's tagging — the producer saying "this running
//! head is not content" — and an inference measured with the tree hidden has
//! to find the running head without being told, which it cannot do if the
//! head was never extracted. Rules are kept whatever scope draws them: a
//! producer that marks a table's borders `/Artifact` has still drawn them.
//!
//! # Rules
//!
//! A *rule* ([`TableRule`]) is ink a table could be drawn with: a straight
//! segment of a stroked path, axis-aligned to within [`RULE_SLANT`] over its
//! length and no wider than [`RULE_MAX_WIDTH`], or a filled rectangle no
//! thicker than that in one dimension. Every other filled rectangle is a
//! [`Fill`], which is what a shaded header row is. Curves are neither. The
//! thresholds are design/table-reconstruction.md's and are lengths in the
//! page's default user space — points, but on a page with a `/UserUnit`, which
//! reads as it does without — because a rule's weight is a typesetter's choice
//! made in points rather than in ems of the text it rules.
//!
//! The recorder keeps no accumulated clip, and neither does the interpreter's
//! device seam: `q`, `Q`, a form's bracket and each `W` arrive as calls. So
//! the text device accumulates the clip, as a rectangle while every clip path
//! is one ([`tinker_pdf_content::ClipStack`]), which it flags each character
//! against, and the observer hands it those calls and reads the one clip it
//! keeps ([`TextDevice::clip`]): a rule drawn under anything but a rectangle
//! — a clip path that is none, or the glyphs a text object in a clipping mode
//! added at its `ET` — is refused, counted, and named by
//! [`crate::TableWarning::ClipNotRectangular`], rather than read through a
//! clip the observer cannot intersect. A rule in a hidden layer (8.11.3.2) is
//! not on the page and is not kept.
//!
//! # Images
//!
//! Each image the page draws (8.9.5.2) — an XObject or an inline image, inside
//! a form or not — is kept as the bounds of the unit square its transform at
//! the `Do` or the `BI` carries it to, the box [`crate::Page::regions`] makes
//! an image region of. An image in a hidden layer is not on the page and is
//! not kept, as a rule there is not; nor is one drawn inside a text object,
//! which 8.9.7 and Figure 9 leave to a Type 3 glyph's procedure: that image is
//! the glyph's ink, which the text device reads as text. At most
//! `MAX_TABLE_RULES` images are kept, the cap the fills are held to, and none
//! when the page drew more.
//!
//! # The model's paths
//!
//! [`read_model`] is the tee [`crate::Page::text_model`] reads: its text
//! device reads as [`crate::Page::text_with`] reads for the model's text
//! options, and every path the page fills or strokes is handed, with the clip
//! in force, the glyphs shown so far and whether an `/Artifact` scope is open,
//! to the model's collector ([`Painted`]), which makes it a vector block. A
//! path in a hidden layer is not handed over, nor is one painted inside a text
//! object, a Type 3 glyph's ink, as an image there is not kept. Every other
//! call tells the collector that whatever fill it holds was not followed at
//! once by a stroke of the same segments. The tables' and the regions'
//! readings keep no path for the model.
//!
//! # What mathematics reads
//!
//! [`read_inked`] is the tee [`crate::Page::math`] reads:
//! [`crate::Page::text`]'s page with the box of every glyph's outline held
//! beside it, where the file embeds the face, and the rules a formula draws, a
//! fraction's and a radical's bars. A bar's weight is a share of the size it is
//! set at, so one in a large formula is heavier than any rule a table is drawn
//! with, and it is as long as what it divides, which may be one digit of a
//! script. This reading keeps a filled rectangle or a stroke of any weight
//! ([`Observer::thickest`]) and shorter ones than a table's
//! ([`Observer::shortest`]).

use std::sync::Arc;

use tinker_pdf_content::text::rectangles;
use tinker_pdf_content::{
    interpret, CharBoxes, Clip, Device, Glyph, GlyphQueries, GraphicsState, HeldBoxes, ImageRef,
    MarkedProps, Matrix, PathSegment, Rgb, TextDevice, TextPage, TextRenderMode, TextWarning,
};

use crate::stats::{self, Work};
use crate::tables::TableRule;
use crate::text_model::{Paint, Painted};
use crate::{resources, Page, ReadingLimits, TextOptions};

/// The widest a stroke, or the thinnest dimension of a filled rectangle, may
/// be and still be a rule, in points (design/table-reconstruction.md).
pub(crate) const RULE_MAX_WIDTH: f64 = 2.0;

/// The shortest straight segment kept as a rule at all, in points.
///
/// Table reconstruction applies its own minimum in ems of the page's text;
/// this one only keeps a page of dots and dashes from filling the budget.
const RULE_MIN_LENGTH: f64 = 2.0;

/// The same for mathematics ([`read_inked`]): a fraction's bar is as long as a
/// digit of a script, and a page drawn small has it shorter than any table's.
const BAR_MIN_LENGTH: f64 = 1.0;

/// How far a segment may lean and still be axis-aligned, in points over its
/// whole length (design/table-reconstruction.md); and how far two rules may
/// lean apart over their length and still lie on one line, for the model's
/// merging.
pub(crate) const RULE_SLANT: f64 = 0.5;

/// How deep the observer's own stacks of forms and glyph procedures go.
///
/// The interpreter refuses forms past `MAX_FORM_DEPTH`, so a stack this deep
/// is never reached by a real page; it only keeps a bracket imbalance from
/// growing it.
const MAX_OPEN_STREAMS: usize = 1 << 10;

/// A filled rectangle too large to be a rule — a cell's shading, a box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fill {
    /// `(x0, y0, x1, y1)`, ordered.
    pub rect: (f64, f64, f64, f64),
    /// Whether it painted something other than white.
    pub inked: bool,
}

/// What one interpretation of a page left behind.
#[derive(Clone, Debug, Default)]
pub(crate) struct Observed {
    /// The page's text, in logical order (ruling 14) — [`Page::text`]'s,
    /// unless artifacts were kept.
    pub text: TextPage,
    /// What the page's document is held to as it is read.
    pub held: ReadingLimits,
    /// The rules, at most [`ReadingLimits::max_table_rules`] of them; none when
    /// the page drew more.
    pub rules: Vec<TableRule>,
    /// How many rules the page drew, counted past the cap.
    pub rules_drawn: usize,
    /// Rules dropped because the clip in force was not a rectangle.
    pub rules_unclipped: usize,
    /// Filled rectangles that are not rules, at most as many — the cap on
    /// what a page's ink may cost, read the same way: none when the page drew
    /// more.
    pub fills: Vec<Fill>,
    /// How many such rectangles the page filled, counted past the cap.
    pub fills_drawn: usize,
    /// The images the page drew, each the bounds `(x0, y0, x1, y1)` of the
    /// unit square its transform carries it to, in the order drawn: at most as
    /// many again, and none when the page drew more.
    pub images: Vec<(f64, f64, f64, f64)>,
    /// How many images the page drew, counted past the cap.
    pub images_drawn: usize,
    /// The colour each glyph was painted, by its place
    /// ([`tinker_pdf_content::TextChar::glyph`]), where a reading asked for
    /// them ([`Observed::read_counted`]): `None` for one painted with a
    /// pattern, which is of no one colour, or not at all.
    pub colors: Vec<Option<Rgb>>,
}

impl Observed {
    /// Interprets `page` once.
    ///
    /// `keep_artifacts` reads `/Artifact` scopes as content; see the module
    /// documentation.
    pub(crate) fn read(page: &Page, keep_artifacts: bool) -> Observed {
        Observed::read_counted(page, keep_artifacts, false, None)
    }

    /// [`Observed::read`], with the glyphs' colours where `colors` asks for
    /// them, the content's decode and what the page's scope reads counted
    /// into `work` when the operation is counting.
    pub(crate) fn read_counted(
        page: &Page,
        keep_artifacts: bool,
        colors: bool,
        work: Option<&Arc<Work>>,
    ) -> Observed {
        Observed::read_by(page, keep_artifacts, false, colors, work)
    }

    /// [`Observed::read_counted`], artifacts kept and every glyph read as it is drawn,
    /// whatever an `/ActualText` (14.9.4) says in its place: each character of the
    /// page is where a glyph is, and each glyph that says anything is a character.
    pub(crate) fn drawn_counted(page: &Page, work: Option<&Arc<Work>>) -> Observed {
        Observed::read_by(page, true, true, false, work)
    }

    fn read_by(
        page: &Page,
        keep_artifacts: bool,
        as_drawn: bool,
        colors: bool,
        work: Option<&Arc<Work>>,
    ) -> Observed {
        let content = stats::content(&page.doc, &page.inner, work);
        // `Page::text`'s own resources: no glyph outlines are needed, so no
        // provider is consulted. One operation, which decodes each stream
        // its scopes read once.
        let resources = resources::PageResources::new_in(
            &page.doc,
            &page.inner,
            None,
            resources::Operation::new(work.cloned()),
        );
        let held = crate::limits::of(&page.doc).reading;
        let mut observer = Observer::new(keep_artifacts, held);
        // A reading of what the page draws, whatever its structure says, is
        // not told of the cells that states.
        if !keep_artifacts {
            observer.text = page.ending_lines_with_cells(observer.text);
        }
        observer.colors = colors.then(Vec::new);
        interpret(&content, Matrix::IDENTITY, &mut observer, &resources);
        for name in resources.missing_fonts() {
            observer.text.warn(TextWarning::UnknownFont { name });
        }
        let Observer {
            text,
            rules,
            rules_drawn,
            rules_unclipped,
            fills,
            fills_drawn,
            images,
            images_drawn,
            colors,
            ..
        } = observer;
        let mut text = text.finish();
        page.put_in_logical_order_reading(&mut text, as_drawn, !keep_artifacts);
        // Past the cap a page's rules are not read at all, rather than read
        // up to an arbitrary first part of the content stream; and its fills
        // the same way, so a shading the cap happened to keep is not read
        // as a header when the one beside it was dropped.
        let rules = if rules_drawn > held.max_table_rules {
            Vec::new()
        } else {
            rules
        };
        let fills = if fills_drawn > held.max_table_rules {
            Vec::new()
        } else {
            fills
        };
        // And its images: a page of more than the cap is not read for any,
        // rather than for an arbitrary first part of them.
        let images = if images_drawn > held.max_table_rules {
            Vec::new()
        } else {
            images
        };
        Observed {
            text,
            held,
            rules,
            rules_drawn,
            rules_unclipped,
            fills,
            fills_drawn,
            images,
            images_drawn,
            colors: colors.unwrap_or_default(),
        }
    }
}

/// The page interpreted once for its model ([`crate::Page::text_model`]):
/// the text device reading as [`crate::Page::text_with`] reads with
/// `options`, before the facade's own steps, its characters in their em
/// boxes and the boxes a box option asked for held beside it, as
/// [`TextDevice::finish_held`] gives them; and every path the page paints,
/// in the model's collector.
pub(crate) fn read_model(page: &Page, options: &TextOptions) -> (TextPage, HeldBoxes, Painted) {
    let content = stats::content(&page.doc, &page.inner, None);
    // `Page::text_with`'s own resources, as its interpretation makes them.
    let resources = resources::PageResources::new_in(
        &page.doc,
        &page.inner,
        None,
        page.text_operation(options, None),
    );
    let text = TextDevice::with_options(&options.extraction(page.crop_box()));
    let text = page.ending_lines_with_cells(text);
    let held = crate::limits::of(&page.doc).reading;
    let painted = Painted::within(held.max_vector_blocks);
    let mut observer = Observer::with(text, Some(painted), held);
    interpret(&content, Matrix::IDENTITY, &mut observer, &resources);
    for name in resources.missing_fonts() {
        observer.text.warn(TextWarning::UnknownFont { name });
    }
    let painted = observer.painted.take();
    let painted = painted.unwrap_or_else(|| Painted::within(held.max_vector_blocks));
    let (text, held) = observer.text.finish_held();
    (text, held, painted)
}

/// What one interpretation of a page gives a reader of its mathematics
/// ([`read_inked`]).
pub(crate) struct Inked {
    /// The page's text, [`Page::text`]'s character for character.
    pub text: TextPage,
    /// The box of each glyph's outline, beside it, where the file embeds the
    /// face.
    pub boxes: HeldBoxes,
    /// The rules the page draws, of any weight; none when it drew more than
    /// [`ReadingLimits::max_table_rules`].
    pub bars: Vec<TableRule>,
    /// How many rules it draws that `bars` does not hold: every one of them
    /// past the cap, and those under a clip that is no rectangle.
    pub bars_unread: usize,
}

/// The page interpreted once for its mathematics ([`crate::Page::math`]); see
/// the module documentation.
pub(crate) fn read_inked(page: &Page) -> Inked {
    let options = TextOptions {
        boxes: CharBoxes::Outline,
        ..TextOptions::default()
    };
    let content = stats::content(&page.doc, &page.inner, None);
    // `Page::text_with`'s own resources, as its interpretation makes them.
    let resources = resources::PageResources::new_in(
        &page.doc,
        &page.inner,
        None,
        resources::Operation::new(None)
            .reporting_no_glyphs()
            .measuring_own_outlines(),
    );
    let text = TextDevice::with_options(&options.extraction(page.crop_box()));
    let held = crate::limits::of(&page.doc).reading;
    let mut observer = Observer::with(page.ending_lines_with_cells(text), None, held);
    (observer.thickest, observer.shortest) = (f64::INFINITY, BAR_MIN_LENGTH);
    interpret(&content, Matrix::IDENTITY, &mut observer, &resources);
    let Observer {
        text,
        rules,
        rules_drawn,
        rules_unclipped,
        ..
    } = observer;
    let (text, boxes) = text.finish_held();
    let (bars, unread) = if rules_drawn > held.max_table_rules {
        (Vec::new(), rules_drawn)
    } else {
        (rules, 0)
    };
    Inked {
        text: page.text_in_order(text, &options),
        boxes,
        bars,
        bars_unread: unread.saturating_add(rules_unclipped),
    }
}

/// The tee: a [`TextDevice`] and the ink beside it.
struct Observer {
    /// The text device, which keeps the clip both read
    /// ([`TextDevice::clip`]).
    text: TextDevice,
    /// The model's collector, where the model is being built: every path the
    /// page paints goes to it ([`read_model`]).
    painted: Option<Painted>,
    /// The heaviest ink kept as a rule and the shortest: [`RULE_MAX_WIDTH`]
    /// and [`RULE_MIN_LENGTH`], but for mathematics ([`read_inked`]).
    thickest: f64,
    shortest: f64,
    /// What the page's document is held to.
    held: ReadingLimits,
    /// How many glyphs the text device has been handed — the next one's
    /// place, [`tinker_pdf_content::TextChar::glyph`] — counted as it counts
    /// them, every glyph shown and every Type 3 glyph reported.
    shown: u32,
    /// Each open form's entry: how many text objects were open.
    forms: Vec<usize>,
    /// Forms opened past [`MAX_OPEN_STREAMS`], whose ends restore nothing.
    forms_unrecorded: usize,
    /// Each open marked-content scope's own visibility (8.11.3.2) and whether
    /// it is an `/Artifact` (14.8.2.2), so an `EMC` knows whether the scope it
    /// closes was one hiding things, or one marking them as no content.
    scopes: Vec<(bool, bool)>,
    /// How many open scopes hide what they hold.
    hidden: usize,
    /// How many open scopes are `/Artifact`s.
    artifacts: usize,
    rules: Vec<TableRule>,
    rules_drawn: usize,
    rules_unclipped: usize,
    fills: Vec<Fill>,
    fills_drawn: usize,
    /// Text objects open: each `BT` the device was told of and whose `ET` it
    /// was not, a stream's own put back where it ends. A Type 3 glyph's
    /// procedure runs inside the text object that shows it.
    text_objects: usize,
    /// Each open Type 3 glyph procedure's entry, where the device is told of
    /// one: how many text objects were open.
    glyphs: Vec<usize>,
    images: Vec<(f64, f64, f64, f64)>,
    images_drawn: usize,
    /// The colour of each glyph shown so far, where a reading asked for them.
    colors: Option<Vec<Option<Rgb>>>,
}

impl Observer {
    fn new(keep_artifacts: bool, held: ReadingLimits) -> Observer {
        Observer::with(
            if keep_artifacts {
                TextDevice::keeping_artifacts()
            } else {
                TextDevice::new()
            },
            None,
            held,
        )
    }

    /// The tee into `text`, keeping the page's paths in `painted` where it is
    /// one.
    fn with(text: TextDevice, painted: Option<Painted>, held: ReadingLimits) -> Observer {
        Observer {
            text,
            painted,
            thickest: RULE_MAX_WIDTH,
            shortest: RULE_MIN_LENGTH,
            held,
            shown: 0,
            forms: Vec::new(),
            forms_unrecorded: 0,
            scopes: Vec::new(),
            hidden: 0,
            artifacts: 0,
            rules: Vec::new(),
            rules_drawn: 0,
            rules_unclipped: 0,
            fills: Vec::new(),
            fills_drawn: 0,
            text_objects: 0,
            glyphs: Vec::new(),
            images: Vec::new(),
            images_drawn: 0,
            colors: None,
        }
    }

    /// A glyph is handed to the text device, shown under `state`.
    fn glyph(&mut self, state: &GraphicsState) {
        self.interrupt();
        self.shown = self.shown.saturating_add(1);
        if let Some(colors) = &mut self.colors {
            colors.push(glyph_color(state));
        }
    }

    /// Keeps `rule` if the clip lets any of it through, cut to the clip.
    fn rule(&mut self, mut rule: TableRule) {
        if !(rule.at.is_finite() && rule.from.is_finite() && rule.to.is_finite()) {
            return;
        }
        if rule.to - rule.from < self.shortest {
            return;
        }
        match self.text.clip() {
            Clip::Open => {}
            Clip::Shaped => {
                self.rules_unclipped = self.rules_unclipped.saturating_add(1);
                return;
            }
            Clip::Rect(x0, y0, x1, y1) => {
                let (across_lo, across_hi, along_lo, along_hi) = if rule.horizontal {
                    (y0, y1, x0, x1)
                } else {
                    (x0, x1, y0, y1)
                };
                if rule.at < across_lo || rule.at > across_hi {
                    return;
                }
                rule.from = rule.from.max(along_lo);
                rule.to = rule.to.min(along_hi);
                if rule.to - rule.from < self.shortest {
                    return;
                }
            }
        }
        self.rules_drawn = self.rules_drawn.saturating_add(1);
        if self.rules.len() < self.held.max_table_rules {
            self.rules.push(rule);
        }
    }

    /// A call that is no stroke: the fill the model's collector holds, if
    /// any, was not followed at once by a stroke of the same segments.
    fn interrupt(&mut self) {
        if let Some(painted) = &mut self.painted {
            painted.flush();
        }
    }

    /// `path` painted under `state`, stroked where `stroke` says so, handed
    /// to the model's collector where the model is being built and the path
    /// is a vector block: on the page, not in a hidden layer, and not a Type 3
    /// glyph's ink, painted inside a text object (8.9.7, Figure 9).
    fn paint(&mut self, path: &[PathSegment], state: &GraphicsState, stroke: bool) {
        let Some(painted) = &mut self.painted else {
            return;
        };
        if self.hidden > 0 || self.text_objects > 0 {
            painted.flush();
            return;
        }
        let paint = Paint {
            clip: self.text.clip(),
            shown: self.shown,
            artifact: self.artifacts > 0,
        };
        if stroke {
            painted.stroke(path, state, paint);
        } else {
            painted.fill(path, state, paint);
        }
    }

    /// A straight segment from `a` to `b`, kept when it is axis-aligned.
    fn segment(&mut self, a: (f64, f64), b: (f64, f64), width: f64) {
        let (dx, dy) = ((b.0 - a.0).abs(), (b.1 - a.1).abs());
        if dy <= RULE_SLANT && dx > dy {
            self.rule(TableRule {
                horizontal: true,
                at: (a.1 + b.1) / 2.0,
                from: a.0.min(b.0),
                to: a.0.max(b.0),
                width,
            });
        } else if dx <= RULE_SLANT && dy > dx {
            self.rule(TableRule {
                horizontal: false,
                at: (a.0 + b.0) / 2.0,
                from: a.1.min(b.1),
                to: a.1.max(b.1),
                width,
            });
        }
    }
}

/// Whether the fill colour is white, which a fill of it does not ink: a
/// table's shading and the model's highlight are read by it alike.
pub(crate) fn white(state: &GraphicsState) -> bool {
    let c = state.fill_color;
    c.r == 255 && c.g == 255 && c.b == 255
}

/// The colour `state` paints a glyph: the fill's in a render mode that fills,
/// the stroke's in one that only strokes (9.3.6), and none in one that paints
/// nothing, or where a pattern is the colour (8.7.3).
fn glyph_color(state: &GraphicsState) -> Option<Rgb> {
    let (pattern, color) = match state.text.render_mode {
        TextRenderMode::Fill
        | TextRenderMode::FillStroke
        | TextRenderMode::FillClip
        | TextRenderMode::FillStrokeClip => (&state.fill_pattern, state.fill_color),
        TextRenderMode::Stroke | TextRenderMode::StrokeClip => {
            (&state.stroke_pattern, state.stroke_color)
        }
        TextRenderMode::Invisible | TextRenderMode::Clip => return None,
    };
    pattern.is_none().then_some(color)
}

impl Device for Observer {
    fn show_glyph(&mut self, glyph: &Glyph, state: &GraphicsState) {
        self.glyph(state);
        self.text.show_glyph(glyph, state);
    }

    // What the text device asks of each glyph, asked for it, so its
    // characters are `Page::text`'s field for field.
    fn glyph_queries(&self) -> GlyphQueries {
        self.text.glyph_queries()
    }

    fn show_type3_glyph(&mut self, glyph: &Glyph, state: &GraphicsState) {
        self.glyph(state);
        self.text.show_type3_glyph(glyph, state);
    }

    fn begin_text(&mut self) {
        self.interrupt();
        self.text_objects = self.text_objects.saturating_add(1);
        self.text.begin_text();
    }

    fn end_text(&mut self) {
        self.interrupt();
        self.text_objects = self.text_objects.saturating_sub(1);
        self.text.end_text();
    }

    fn draw_shading(&mut self, _name: &[u8], _state: &GraphicsState) {
        self.interrupt();
    }

    // 8.9.5.2: an image is drawn into the unit square of the transform in
    // force, so its box is that square's four corners' bounds.
    fn draw_image(&mut self, _image: &ImageRef, state: &GraphicsState) {
        self.interrupt();
        if self.hidden > 0 || self.text_objects > 0 {
            return;
        }
        let corners =
            [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(x, y)| state.ctm.apply(x, y));
        let mut bounds = (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        );
        for (x, y) in corners {
            bounds = (
                bounds.0.min(x),
                bounds.1.min(y),
                bounds.2.max(x),
                bounds.3.max(y),
            );
        }
        if ![bounds.0, bounds.1, bounds.2, bounds.3]
            .iter()
            .all(|v| v.is_finite())
        {
            return;
        }
        self.images_drawn = self.images_drawn.saturating_add(1);
        if self.images.len() < self.held.max_table_rules {
            self.images.push(bounds);
        }
    }

    fn begin_marked_content(
        &mut self,
        tag: &[u8],
        visible: bool,
        hidden_layer: Option<&str>,
        props: Option<&MarkedProps>,
    ) {
        self.interrupt();
        let artifact = tag == b"Artifact";
        self.scopes.push((visible, artifact));
        if !visible {
            self.hidden += 1;
        }
        if artifact {
            self.artifacts += 1;
        }
        self.text
            .begin_marked_content(tag, visible, hidden_layer, props);
    }

    fn end_marked_content(&mut self) {
        self.interrupt();
        if let Some((visible, artifact)) = self.scopes.pop() {
            if !visible {
                self.hidden = self.hidden.saturating_sub(1);
            }
            if artifact {
                self.artifacts = self.artifacts.saturating_sub(1);
            }
        }
        self.text.end_marked_content();
    }

    // The clip is the text device's, which both read: `q`, `Q`, a form's
    // bracket (8.10.2) and each `W` go to it.
    fn save_state(&mut self) {
        self.interrupt();
        self.text.save_state();
    }

    fn restore_state(&mut self) {
        self.interrupt();
        self.text.restore_state();
    }

    // Entering every form is the trait's default and the text device's
    // answer, which puts the form's clip back as it was where the form ends.
    fn begin_form(&mut self, id: u64, name: &[u8]) -> bool {
        self.interrupt();
        if self.forms.len() < MAX_OPEN_STREAMS {
            self.forms.push(self.text_objects);
        } else {
            self.forms_unrecorded = self.forms_unrecorded.saturating_add(1);
        }
        self.text.begin_form(id, name)
    }

    fn end_form(&mut self, id: u64) {
        self.interrupt();
        if self.forms_unrecorded > 0 {
            self.forms_unrecorded -= 1;
        } else if let Some(text_objects) = self.forms.pop() {
            // A text object the form left open ends with it, as the
            // interpreter ends it.
            self.text_objects = text_objects;
        }
        self.text.end_form(id);
    }

    // A glyph procedure is a stream of its own too: a text object it leaves
    // open ends with it. Told only of a procedure run in its font's own
    // resources; where it is not told, the text object that shows the glyph
    // is open throughout anyway.
    fn begin_type3_glyph(&mut self, _font: u64) {
        self.interrupt();
        if self.glyphs.len() < MAX_OPEN_STREAMS {
            self.glyphs.push(self.text_objects);
        }
    }

    fn end_type3_glyph(&mut self) {
        self.interrupt();
        if let Some(text_objects) = self.glyphs.pop() {
            self.text_objects = text_objects;
        }
    }

    fn clip_path(&mut self, path: &[PathSegment], state: &GraphicsState, even_odd: bool) {
        self.interrupt();
        self.text.clip_path(path, state, even_odd);
    }

    fn fill_path(&mut self, path: &[PathSegment], state: &GraphicsState, _even_odd: bool) {
        self.paint(path, state, false);
        if self.hidden > 0 {
            return;
        }
        let (rects, _) = rectangles(path);
        let inked = !white(state);
        for (x0, y0, x1, y1) in rects {
            let (w, h) = (x1 - x0, y1 - y0);
            if h <= self.thickest && w > h {
                self.rule(TableRule {
                    horizontal: true,
                    at: (y0 + y1) / 2.0,
                    from: x0,
                    to: x1,
                    width: h,
                });
            } else if w <= self.thickest && h > w {
                self.rule(TableRule {
                    horizontal: false,
                    at: (x0 + x1) / 2.0,
                    from: y0,
                    to: y1,
                    width: w,
                });
            } else {
                self.fills_drawn = self.fills_drawn.saturating_add(1);
                if self.fills.len() < self.held.max_table_rules {
                    self.fills.push(Fill {
                        rect: (x0, y0, x1, y1),
                        inked,
                    });
                }
            }
        }
    }

    fn stroke_path(&mut self, path: &[PathSegment], state: &GraphicsState) {
        self.paint(path, state, true);
        if self.hidden > 0 {
            return;
        }
        let width = state.line_width.abs() * state.ctm.expansion();
        if !width.is_finite() || width > self.thickest {
            return;
        }
        let mut start: Option<(f64, f64)> = None;
        let mut pen: Option<(f64, f64)> = None;
        for segment in path {
            match *segment {
                PathSegment::MoveTo { x, y } => {
                    start = Some((x, y));
                    pen = Some((x, y));
                }
                PathSegment::LineTo { x, y } => {
                    if let Some(from) = pen {
                        self.segment(from, (x, y), width);
                    }
                    pen = Some((x, y));
                }
                PathSegment::CurveTo { x3, y3, .. } => pen = Some((x3, y3)),
                PathSegment::Close => {
                    if let (Some(from), Some(to)) = (pen, start) {
                        self.segment(from, to, width);
                    }
                    pen = start;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect_path(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<PathSegment> {
        vec![
            PathSegment::MoveTo { x: x0, y: y0 },
            PathSegment::LineTo { x: x1, y: y0 },
            PathSegment::LineTo { x: x1, y: y1 },
            PathSegment::LineTo { x: x0, y: y1 },
            PathSegment::Close,
        ]
    }

    /// A fraction's bar is as heavy as its formula is large: the reading of
    /// mathematics keeps a rule no table is drawn with, and no other does.
    #[test]
    fn a_bar_of_any_weight_is_kept_for_mathematics() {
        let kept = |thickest: Option<f64>| {
            let mut observer = Observer::new(false, ReadingLimits::DEFAULT);
            if let Some(thickest) = thickest {
                observer.thickest = thickest;
            }
            let mut state = GraphicsState::new(Matrix::IDENTITY);
            observer.fill_path(&rect_path(10.0, 10.0, 210.0, 16.0), &state, false);
            state.line_width = 5.0;
            let line = [
                PathSegment::MoveTo { x: 10.0, y: 50.0 },
                PathSegment::LineTo { x: 90.0, y: 50.0 },
            ];
            observer.stroke_path(&line, &state);
            observer
                .rules
                .iter()
                .map(|rule| (rule.at, rule.width))
                .collect::<Vec<(f64, f64)>>()
        };
        assert_eq!(kept(Some(f64::INFINITY)), [(13.0, 6.0), (50.0, 5.0)]);
        assert_eq!(kept(None), []);
    }

    /// And it is as short as the digit it divides, where a table's rule that
    /// short is a dot or a dash.
    #[test]
    fn a_bar_as_short_as_a_digit_is_kept_for_mathematics() {
        let kept = |shortest: f64| {
            let mut observer = Observer::new(false, ReadingLimits::DEFAULT);
            observer.shortest = shortest;
            let state = GraphicsState::new(Matrix::IDENTITY);
            for (y, to) in [(20.0, 11.5), (30.0, 10.5), (40.0, 13.0)] {
                observer.fill_path(&rect_path(10.0, y, to, y + 0.25), &state, false);
            }
            let ends = observer.rules.iter().map(|rule| rule.to);
            ends.collect::<Vec<f64>>()
        };
        assert_eq!(kept(BAR_MIN_LENGTH), [11.5, 13.0]);
        assert_eq!(kept(RULE_MIN_LENGTH), [13.0]);
    }

    /// A rule under a clip that is no rectangle is refused and counted, and
    /// so is one drawn after a text object in a clipping mode, until the `Q`
    /// that restores the clip: the clip the observer reads is the text
    /// device's.
    #[test]
    fn a_rule_under_a_clip_that_is_no_rectangle_is_refused() {
        let mut observer = Observer::new(false, ReadingLimits::DEFAULT);
        let state = GraphicsState::new(Matrix::IDENTITY);
        observer.save_state();
        observer.clip_path(&rect_path(0.0, 0.0, 200.0, 200.0), &state, false);
        observer.fill_path(&rect_path(10.0, 10.0, 110.0, 10.5), &state, false);
        let triangle = [
            PathSegment::MoveTo { x: 0.0, y: 0.0 },
            PathSegment::LineTo { x: 400.0, y: 0.0 },
            PathSegment::LineTo { x: 0.0, y: 400.0 },
            PathSegment::Close,
        ];
        observer.save_state();
        observer.clip_path(&triangle, &state, false);
        observer.fill_path(&rect_path(10.0, 20.0, 110.0, 20.5), &state, false);
        observer.restore_state();
        let mut clipping = GraphicsState::new(Matrix::IDENTITY);
        clipping.text.render_mode = tinker_pdf_content::TextRenderMode::Clip;
        observer.begin_text();
        observer.show_glyph(
            &Glyph {
                code: 65,
                text: "A".to_string(),
                transform: Matrix {
                    a: 10.0,
                    b: 0.0,
                    c: 0.0,
                    d: 10.0,
                    e: 50.0,
                    f: 50.0,
                },
                baseline: None,
                advance: 5.0,
                word_spaced: false,
                size: 10.0,
                vertical: false,
                font_id: 1,
                font_name: None,
                glyph_id: None,
                outline_match: None,
                extent: None,
                show: None,
                bold: false,
            },
            &clipping,
        );
        observer.end_text();
        observer.fill_path(&rect_path(10.0, 30.0, 110.0, 30.5), &state, false);
        observer.restore_state();
        observer.fill_path(&rect_path(10.0, 40.0, 110.0, 40.5), &state, false);
        let at: Vec<f64> = observer.rules.iter().map(|rule| rule.at).collect();
        assert_eq!(at, [10.25, 40.25]);
        assert_eq!(observer.rules_unclipped, 2);
    }

    #[test]
    fn a_thin_fill_is_a_rule_and_a_thick_one_is_a_fill() {
        let mut observer = Observer::new(false, ReadingLimits::DEFAULT);
        let state = GraphicsState::new(Matrix::IDENTITY);
        observer.fill_path(&rect_path(10.0, 10.0, 110.0, 10.5), &state, false);
        observer.fill_path(&rect_path(10.0, 20.0, 110.0, 40.0), &state, false);
        assert_eq!(observer.rules.len(), 1);
        assert!(observer.rules.iter().all(|r| r.horizontal));
        assert_eq!(observer.fills.len(), 1);
        assert!(observer.fills[0].inked, "black is ink");
    }

    /// An image is kept as the bounds of the unit square its transform
    /// carries it to, turned or not; one in a hidden layer, or drawn inside
    /// a text object — a Type 3 glyph's ink — is not, and a form that leaves
    /// a text object open does not hide what is drawn after it.
    #[test]
    fn an_image_is_kept_as_the_box_its_transform_draws_it_in() {
        let mut observer = Observer::new(false, ReadingLimits::DEFAULT);
        let image = ImageRef {
            name: b"Im0".to_vec(),
            inline: false,
            inline_dict: Vec::new(),
            inline_data: Vec::new(),
        };
        let placed = |a, b, c, d, e, f| GraphicsState::new(Matrix { a, b, c, d, e, f });
        observer.draw_image(&image, &placed(200.0, 0.0, 0.0, 100.0, 72.0, 500.0));
        // A quarter turn: 100 wide along `y`, 50 high leftwards along `x`.
        observer.draw_image(&image, &placed(0.0, 100.0, -50.0, 0.0, 300.0, 400.0));
        observer.begin_marked_content(b"OC", false, Some("draft"), None);
        observer.draw_image(&image, &placed(10.0, 0.0, 0.0, 10.0, 0.0, 0.0));
        observer.end_marked_content();
        observer.begin_text();
        observer.draw_image(&image, &placed(10.0, 0.0, 0.0, 10.0, 0.0, 0.0));
        observer.end_text();
        assert!(observer.begin_form(1, b"Fm0"));
        observer.begin_text();
        observer.end_form(1);
        observer.draw_image(&image, &placed(10.0, 0.0, 0.0, 20.0, 1.0, 2.0));
        assert_eq!(
            observer.images,
            [
                (72.0, 500.0, 272.0, 600.0),
                (250.0, 400.0, 300.0, 500.0),
                (1.0, 2.0, 11.0, 22.0)
            ]
        );
        assert_eq!(observer.images_drawn, 3);
    }

    #[test]
    fn a_rule_in_a_hidden_layer_is_not_on_the_page() {
        let mut observer = Observer::new(false, ReadingLimits::DEFAULT);
        let state = GraphicsState::new(Matrix::IDENTITY);
        observer.begin_marked_content(b"OC", false, Some("draft"), None);
        observer.fill_path(&rect_path(10.0, 10.0, 110.0, 10.5), &state, false);
        observer.end_marked_content();
        observer.fill_path(&rect_path(10.0, 20.0, 110.0, 20.5), &state, false);
        assert_eq!(observer.rules.len(), 1);
        assert_eq!(observer.rules[0].at, 20.25);
    }
}
